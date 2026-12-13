import { Component, HostListener, computed, effect, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import {
  LocalPlaylistsApi,
  LocalPlaylist,
  LocalPlaylistMode,
  LocalTrackRef,
  SmartPlaylist,
} from '../../api/local';
import { Playlist, PlaylistSummary, ServerApi, Song } from '../../api/subsonic';
import { PlayerService } from '../../api/player';
import { invoke } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import type { LocalTrack } from '../../api/local';
import { I18n } from '../../i18n/i18n.service';
import { UiState } from '../../ui/ui-state';
import { buildMix } from '../../api/mixer';
import { Icon } from '../../ui/icon.component';
import { PromptDialog } from '../../ui/prompt-dialog.component';
import { formatTime } from '../../ui/format';
import { DoubleClick, focusSiblingRow } from '../../ui/list-nav';
import { sharedLibraryCache } from '../../api/local-library-cache';

type ViewPlaylist = {
  id: string;
  name: string;
  mode: 'local' | 'server';
  entries: Song[];
  trackCount: number;
};

@Component({
  selector: 'app-playlists-view',
  imports: [Icon, PromptDialog],
  templateUrl: './playlists-view.component.html',
  styleUrl: './playlists-view.component.scss',
})
export class PlaylistsView {
  readonly i18n = inject(I18n);
  readonly #api = inject(ServerApi);
  readonly #localApi = inject(LocalPlaylistsApi);
  readonly #player = inject(PlayerService);
  readonly #router = inject(Router);
  readonly #ui = inject(UiState);
  readonly #route = inject(ActivatedRoute);

  /** Which async open is current: a newer one wins, older replies are dropped. */
  #openToken = 0;


  readonly serverLists = signal<PlaylistSummary[] | null>(null);
  readonly localLists = signal<LocalPlaylist[] | null>(null);
  readonly smartLists = signal<SmartPlaylist[] | null>(null);
  readonly selected = signal<ViewPlaylist | null>(null);
  readonly loading = signal(false);
  readonly problem = signal<string | null>(null);

  readonly newName = signal('');


  /** Open modal: rename, create or confirm a delete. */
  readonly dialog = signal<{
    mode: 'text' | 'confirm';
    title: string;
    message: string;
    value: string;
    confirmLabel: string;
    danger: boolean;
    action:
      | 'create-local'
      | 'rename-local'
      | 'rename-server'
      | 'delete-local'
      | 'delete-server'
      | 'delete-smart';
    id: string;
  } | null>(null);

  /** Playlist whose "⋯" menu is open. */
  readonly cardMenu = signal<string | null>(null);

  toggleCardMenu(id: string, event: MouseEvent): void {
    event.stopPropagation();
    this.cardMenu.set(this.cardMenu() === id ? null : id);
  }

  closeCardMenu(): void {
    this.cardMenu.set(null);
  }

  /** Deterministic gradient so every playlist gets its own square. */
  gradient(name: string): string {
    let hash = 0;
    for (const char of name) {
      hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
    }
    const hue = hash % 360;
    return `linear-gradient(135deg, hsl(${hue} 42% 30%), hsl(${(hue + 38) % 360} 48% 17%))`;
  }

  initial(name: string): string {
    return (name.trim()[0] ?? '?').toUpperCase();
  }

  /** Playlist Mixer: build a spread playlist out of the local library. */
  readonly mixCount = signal(20);
  readonly mixPerArtist = signal(2);
  readonly mixSeed = signal('');
  readonly mixing = signal(false);
  readonly mixNote = signal<string | null>(null);
  /** The mixer is a tool, not the main content: hidden until asked for. */
  readonly mixerOpen = signal(false);

  toggleMixer(): void {
    this.mixerOpen.update((open) => !open);
  }

  askDeleteSmart(p: SmartPlaylist): void {
    this.cardMenu.set(null);
    this.dialog.set({
      mode: 'confirm',
      title: this.i18n.t('common.delete'),
      message: this.i18n.t('playlists.deleteConfirm', { name: p.name }),
      value: '',
      confirmLabel: this.i18n.t('common.delete'),
      danger: true,
      action: 'delete-smart',
      id: p.id,
    });
  }

  async createMix(): Promise<void> {
    if (this.mixing()) {
      return;
    }
    this.mixing.set(true);
    this.mixNote.set(null);
    this.problem.set(null);
    try {
      const library = await sharedLibraryCache().tracks();
      const mix = buildMix(library, {
        count: this.mixCount(),
        maxPerArtist: this.mixPerArtist(),
        seed: this.mixSeed(),
      });
      if (!mix.length) {
        this.mixNote.set(this.i18n.t('mixer.empty'));
        return;
      }
      const name = `${this.i18n.t('mixer.name')} ${new Date().toLocaleDateString(this.i18n.lang())}`;
      await this.#localApi.save(
        name,
        'Local',
        mix.map((track) => ({
          id: track.path,
          title: track.title,
          artist: track.artist ?? null,
          duration: track.duration,
        })),
      );
      this.mixNote.set(this.i18n.t('mixer.created', { count: mix.length, name }));
      await this.reload();
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.mixing.set(false);
    }
  }

  /** M3U8 export/import feedback: a file is a copy, the playlists are not touched. */
  readonly fileNote = signal<string | null>(null);
  readonly fileBusy = signal(false);

  /** Write one local playlist out as an M3U8 document (absolute paths). */
  async exportM3u(p: LocalPlaylist): Promise<void> {
    if (this.fileBusy()) {
      return;
    }
    this.cardMenu.set(null);
    this.fileNote.set(null);
    this.problem.set(null);
    const destination = await save({
      title: this.i18n.t('playlists.exportTitle'),
      defaultPath: `${p.name}.m3u8`,
      filters: [{ name: 'M3U8', extensions: ['m3u8'] }],
    }).catch((err) => {
      this.problem.set(String(err));
      return null;
    });
    // The dialog resolving null is a cancel, not a failure: nothing happens.
    if (!destination) {
      return;
    }
    this.fileBusy.set(true);
    try {
      const count = await this.#localApi.exportM3u(p.id, destination);
      this.fileNote.set(this.i18n.t('playlists.exported', { count }));
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.fileBusy.set(false);
    }
  }

  /** Create a new local playlist out of an M3U/M3U8 file; never merges. */
  async importM3u(): Promise<void> {
    if (this.fileBusy()) {
      return;
    }
    this.fileNote.set(null);
    this.problem.set(null);
    const source = await open({
      title: this.i18n.t('playlists.importTitle'),
      multiple: false,
      filters: [{ name: 'M3U', extensions: ['m3u', 'm3u8'] }],
    }).catch((err) => {
      this.problem.set(String(err));
      return null;
    });
    if (!source || typeof source !== 'string') {
      return;
    }
    this.fileBusy.set(true);
    try {
      const result = await this.#localApi.importM3u(source);
      const created = result.playlist;
      this.fileNote.set(
        created
          ? this.i18n.t('playlists.imported', {
              name: created.name,
              count: created.tracks.length,
              dropped: result.dropped,
            })
          : this.i18n.t('playlists.importEmpty'),
      );
      if (created) {
        await this.reload();
      }
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.fileBusy.set(false);
    }
  }

  readonly canSaveQueue = computed(
    () => this.#player.mode() === 'server' && this.#player.queue().length > 0,
  );
  readonly canSaveLocally = computed(() => this.#player.queue().length > 0);

  constructor() {
    this.reload();
    // The naming dialog holds the modal flag: Escape cancels it.
    effect((onCleanup) => {
      if (!this.dialog()) {
        return;
      }
      this.#ui.pushModal();
      onCleanup(() => this.#ui.popModal());
    });
    // The open detail lives in the URL (?open=<id>&src=...): the app's back and
    // forward strip drives it like any other view, and a reload restores it.
    this.#route.queryParamMap.subscribe((params) => {
      const id = params.get('open');
      if (!id) {
        if (this.selected()) {
          this.selected.set(null);
        }
        return;
      }
      if (this.selected()?.id === id) {
        return;
      }
      void this.#openById(id, params.get('src') === 'local' ? 'local' : 'server');
    });
  }

  async reload(): Promise<void> {
    this.loading.set(true);
    this.problem.set(null);
    try {
      const [server, local, smart] = await Promise.all([
        this.#api.getPlaylists().catch(() => [] as PlaylistSummary[]),
        this.#localApi.list(),
        this.#localApi.listSmart(),
      ]);
      this.serverLists.set(server);
      this.localLists.set(local);
      this.smartLists.set(smart);
    } catch (err) {
      this.problem.set(String(err));
      this.serverLists.set([]);
      this.localLists.set([]);
      this.smartLists.set([]);
    } finally {
      this.loading.set(false);
    }
  }

  /** Open a smart playlist: evaluate its rules against the local library. */
  openSmart(p: SmartPlaylist): void {
    this.#router.navigate(['/local'], { queryParams: { smart: p.id } });
  }

  /** Edit a smart playlist in the Local view's rule builder. */
  editSmart(p: SmartPlaylist): void {
    this.#router.navigate(['/local'], { queryParams: { smart: p.id, edit: '1' } });
  }

  async deleteSmart(id: string): Promise<void> {
    try {
      await this.#localApi.removeSmart(id);
      this.smartLists.set((this.smartLists() ?? []).filter((p) => p.id !== id));
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async openServer(id: string): Promise<void> {
    this.#writeOpen(id, 'server');
  }

  openLocal(found: LocalPlaylist): void {
    this.#writeOpen(found.id, 'local');
  }

  /** Opening a detail is a navigation: the strip and a reload both restore it. */
  #writeOpen(id: string, src: 'local' | 'server'): void {
    void this.#router.navigate([], { queryParams: { open: id, src } });
  }

  /** Close the detail without leaving a history entry for it. */
  #close(): void {
    this.selected.set(null);
    void this.#router.navigate([], { queryParams: {}, replaceUrl: true });
  }

  /** Fetch and show the playlist the URL asks for. A newer request wins. */
  async #openById(id: string, src: 'local' | 'server'): Promise<void> {
    const token = ++this.#openToken;
    try {
      if (src === 'server') {
        const pl = await this.#api.getPlaylist(id);
        if (token !== this.#openToken) {
          return;
        }
        this.selected.set({
          id: pl.id,
          name: pl.name,
          mode: 'server',
          entries: pl.entries ?? [],
          trackCount: (pl.entries ?? []).length,
        });
        return;
      }
      const found = (await this.#localApi.list()).find((p) => p.id === id);
      if (token !== this.#openToken) {
        return;
      }
      if (!found) {
        this.problem.set(this.i18n.t('playlists.missing'));
        void this.#router.navigate([], { queryParams: {}, replaceUrl: true });
        return;
      }
      this.selected.set({
        id: found.id,
        name: found.name,
        mode: found.mode === 'Server' ? 'server' : 'local',
        entries: found.tracks.map((t) => ({ id: t.id, title: t.title, artist: t.artist, duration: t.duration })),
        trackCount: found.tracks.length,
      });
    } catch (err) {
      if (token === this.#openToken) {
        this.problem.set(String(err));
      }
    }
  }

  askCreate(): void {
    this.cardMenu.set(null);
    this.dialog.set({
      mode: 'text',
      title: this.i18n.t('playlists.new'),
      message: this.i18n.t('playlists.newHint'),
      value: '',
      confirmLabel: this.i18n.t('common.create'),
      danger: false,
      action: 'create-local',
      id: '',
    });
  }

  askRenameLocal(p: LocalPlaylist): void {
    this.cardMenu.set(null);
    this.dialog.set({
      mode: 'text',
      title: this.i18n.t('common.rename'),
      message: '',
      value: p.name,
      confirmLabel: this.i18n.t('common.rename'),
      danger: false,
      action: 'rename-local',
      id: p.id,
    });
  }

  askRenameServer(p: PlaylistSummary): void {
    this.cardMenu.set(null);
    this.dialog.set({
      mode: 'text',
      title: this.i18n.t('common.rename'),
      message: '',
      value: p.name,
      confirmLabel: this.i18n.t('common.rename'),
      danger: false,
      action: 'rename-server',
      id: p.id,
    });
  }

  askDeleteLocal(p: LocalPlaylist): void {
    this.cardMenu.set(null);
    this.dialog.set({
      mode: 'confirm',
      title: this.i18n.t('common.delete'),
      message: this.i18n.t('playlists.deleteConfirm', { name: p.name }),
      value: '',
      confirmLabel: this.i18n.t('common.delete'),
      danger: true,
      action: 'delete-local',
      id: p.id,
    });
  }

  askDeleteServer(p: PlaylistSummary): void {
    this.cardMenu.set(null);
    this.dialog.set({
      mode: 'confirm',
      title: this.i18n.t('common.delete'),
      message: this.i18n.t('playlists.deleteConfirm', { name: p.name }),
      value: '',
      confirmLabel: this.i18n.t('common.delete'),
      danger: true,
      action: 'delete-server',
      id: p.id,
    });
  }

  cancelDialog(): void {
    this.dialog.set(null);
  }

  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.dialog()) {
      this.cancelDialog();
    }
  }

  /** Run whichever action the open dialog was collecting input for. */
  async confirmDialog(value: string): Promise<void> {
    const pending = this.dialog();
    this.dialog.set(null);
    if (!pending) {
      return;
    }
    this.problem.set(null);
    try {
      switch (pending.action) {
        case 'create-local': {
          await this.#localApi.save(value, 'Local', []);
          break;
        }
        case 'rename-local': {
          await invoke('rename_local_playlist', { id: pending.id, name: value });
          break;
        }
        case 'rename-server': {
          await invoke('rename_server_playlist', { id: pending.id, name: value });
          break;
        }
        case 'delete-local': {
          await this.#localApi.remove(pending.id);
          if (this.selected()?.id === pending.id) {
            this.#close();
          }
          break;
        }
        case 'delete-server': {
          await invoke('delete_server_playlist', { id: pending.id });
          if (this.selected()?.id === pending.id) {
            this.#close();
          }
          break;
        }
        case 'delete-smart': {
          await this.#localApi.removeSmart(pending.id);
          break;
        }
      }
      await this.reload();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async removeLocalTrack(index: number): Promise<void> {
    const selected = this.selected();
    if (!selected || selected.mode !== 'local') {
      return;
    }
    try {
      await this.#localApi.removeTrack(selected.id, index);
      const entries = selected.entries.filter((_, i) => i !== index);
      this.selected.set({ ...selected, entries, trackCount: entries.length });
      this.localLists.set(
        (this.localLists() ?? []).map((p) =>
          p.id === selected.id
            ? { ...p, tracks: p.tracks.filter((_, i) => i !== index) }
            : p,
        ),
      );
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async removeServerTrack(index: number): Promise<void> {
    const selected = this.selected();
    if (!selected || selected.mode !== 'server') {
      return;
    }
    try {
      await this.#api.removeTrackFromPlaylist(selected.id, index);
      const entries = selected.entries.filter((_, i) => i !== index);
      this.selected.set({ ...selected, entries, trackCount: entries.length });
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Row tools: the same two gestures as the album and library lists. */
  playNextTrack(track: Song): void {
    this.#player.playNext(track);
  }

  enqueueTrack(track: Song): void {
    this.#player.enqueue(track);
  }

  /** Row the user clicked (marked, not playing). */
  readonly activeTrack = signal('');
  readonly #rowDouble = new DoubleClick();

  activateTrack(id: string): void {
    this.activeTrack.set(id);
  }

  /** Playlist rows: one click marks, two clicks play. */
  onTrackClick(track: Song, index: number, entries: Song[]): void {
    if (this.#rowDouble.isDouble(track.id)) {
      this.playAt(entries, index);
      return;
    }
    this.activateTrack(track.id);
  }

  /** Arrow keys walk the playlist rows. */
  moveRow(event: Event, delta: number): void {
    focusSiblingRow(event, delta, '.track');
  }

  playAt(entries: Song[], index: number): void {
    const mode = this.selected()?.mode ?? 'server';
    this.#player.play(
      entries,
      index,
      (entries[index]?.artist as string) ?? '',
      mode,
    );
  }

  /** Save the current queue where it belongs: server or device. */
  async saveQueue(where: 'server' | 'local'): Promise<void> {
    const name = this.newName().trim();
    if (!name) {
      this.problem.set('Give the playlist a name first.');
      return;
    }
    const queue = this.#player.queue();
    const ids: string[] = queue.map((s) => s.id);
    const refs: LocalTrackRef[] = queue.map((s) => ({
      id: s.id,
      title: s.title,
      artist: s.artist ?? null,
      duration: s.duration ?? 0,
    }));
    this.loading.set(true);
    this.problem.set(null);
    try {
      if (where === 'server') {
        await this.#api.saveQueueAsPlaylist(name, ids);
      } else {
        const mode: LocalPlaylistMode = this.#player.mode() === 'local' ? 'Local' : 'Server';
        await this.#localApi.save(name, mode, refs);
      }
      this.newName.set('');
      this.#close();
      await this.reload();
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.loading.set(false);
    }
  }



  fmt(seconds?: number): string {
    return seconds ? formatTime(seconds) : '—';
  }
}
