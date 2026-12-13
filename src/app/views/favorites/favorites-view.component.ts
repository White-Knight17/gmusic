import { Component, HostListener, computed, effect, inject, signal } from '@angular/core';
import { Router } from '@angular/router';
import { Song } from '../../api/subsonic';
import { ServerApi } from '../../api/subsonic';
import { PlayerService } from '../../api/player';
import { invoke } from '@tauri-apps/api/core';
import { LocalFilesApi, LocalPlaylistsApi, LocalTrack, LocalTrackRef } from '../../api/local';
import { LocalFavoritesApi } from '../../api/favorites';
import { LocalLibrary } from '../../api/local-library';
import { I18n } from '../../i18n/i18n.service';
import { CtxClamp } from '../../ui/ctx-clamp';
import { Icon } from '../../ui/icon.component';
import { DoubleClick } from '../../ui/list-nav';
import { TrackMenu, type TrackMenuTarget } from '../../ui/track-menu.component';
import { PlaylistPickerComponent, type PickerPlaylist } from '../../ui/playlist-picker.component';
import { UiState } from '../../ui/ui-state';
import { formatTime } from '../../ui/format';

/**
 * Favorites: the app's own ♥ of this machine and the server's ★ (Navidrome),
 * as the two groups their shapes demand (S5). The server rows are `Song` with
 * a Subsonic id; the local rows are file paths resolved against the library.
 * Each group keeps its own table and its own actions, a group without entries
 * is not drawn, and with a single origin the view looks the way it always did.
 */
@Component({
  selector: 'app-favorites-view',
  imports: [Icon, CtxClamp, TrackMenu, PlaylistPickerComponent],
  templateUrl: './favorites-view.component.html',
  styleUrl: './favorites-view.component.scss',
})
export class FavoritesView {
  readonly i18n = inject(I18n);
  readonly #player = inject(PlayerService);
  readonly #ui = inject(UiState);
  readonly #api = inject(ServerApi);
  readonly #favorites = inject(LocalFavoritesApi);
  readonly #library = inject(LocalLibrary);
  readonly #playlists = inject(LocalPlaylistsApi);
  readonly #files = inject(LocalFilesApi);
  readonly #router = inject(Router);
  readonly songs = signal<Song[]>([]);
  readonly loading = signal(false);
  readonly problem = signal<string | null>(null);
  readonly note = signal<string | null>(null);

  constructor() {
    this.reload();
    // Ctrl+A (the global hotkey already calls preventDefault, so the browser
    // never paints its text highlight): every starred song this list shows.
    let lastSelectAll = this.#ui.selectAllRequest();
    effect(() => {
      const request = this.#ui.selectAllRequest();
      if (request === lastSelectAll) {
        return;
      }
      lastSelectAll = request;
      this.selectAll();
    });
  }

  async reload(): Promise<void> {
    this.loading.set(true);
    this.problem.set(null);
    // The two origins answer on their own (S4/S5): the local ♥ set reads and
    // renders without a server, and a server failure never takes the local
    // group with it (nor the other way round).
    const local = this.#favorites.refresh().catch((err) => {
      this.problem.set(String(err));
    });
    try {
      this.songs.set((await (invoke('get_starred') as Promise<Song[]>)) ?? []);
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.loading.set(false);
    }
    await local;
  }

  /**
   * The local ♥ resolved against the local library, so the rows carry the
   * real titles and artists. The library lives in `LocalLibrary` (the same
   * signal the transport bar reads), so a rescan re-resolves the rows without
   * a second fetch here.
   *
   * A favourite whose file is no longer in the library keeps its row with its
   * full path as the title: silently dropping it would hide a mark the user
   * made and leave it unremovable from this view, and the path is the honest
   * thing the app still knows about the file.
   */
  readonly localRows = computed<LocalTrack[]>(() => {
    const byPath = new Map(this.#library.tracks().map((track) => [track.path, track]));
    return [...this.#favorites.paths()].map(
      (path) =>
        byPath.get(path) ?? { path, title: path, artist: null, album: null, duration: 0 },
    );
  });

  /** S5: the headings exist only when BOTH groups have entries; with a single
      origin nothing is drawn for the empty one and the view looks like today. */
  readonly showGroups = computed(
    () => this.localRows().length > 0 && this.songs().length > 0,
  );

  playAt(index: number): void {
    const list = this.songs();
    this.#player.play(list, index, list[index]?.artist ?? '', 'server');
  }

  /** The local group plays as a local queue: the row `id` is the file path. */
  playLocalAt(index: number): void {
    const list = this.localRows();
    this.#player.play(
      list.map((track) => this.#asSong(track)),
      index,
      list[index]?.artist ?? '',
      'local',
    );
  }

  /** Local tracks are addressed by path; queue entries use `id` (the library
      view's mapper, so the queue carries the same fields it already shows). */
  #asSong(track: LocalTrack): Song {
    return {
      id: track.path,
      title: track.title,
      artist: track.artist ?? null,
      album: track.album ?? null,
      genre: track.genre ?? null,
      year: track.year ?? null,
      duration: track.duration,
    };
  }

  fmt(seconds?: number): string {
    return seconds ? formatTime(seconds) : '—';
  }

  /**
   * Marked song ids (`song.id`: stable server identity, never a row index).
   * The gestures are the shared extended-selection contract
   * (`odd/tasks/server-album-selection.md` S2-S5); the range follows the
   * visible order, which is the order the server sent the ★ list in.
   */
  readonly selected = signal<Set<string>>(new Set());

  /** Anchor for Shift+click: the last row the user touched. */
  #anchor = '';

  /** The visible order: what the list paints, top to bottom. */
  readonly orderedSongs = computed(() => this.songs());

  /** The marked songs in the order the list paints them. */
  readonly selectedSongs = computed(() => {
    const marked = this.selected();
    return this.orderedSongs().filter((song) => marked.has(song.id));
  });

  /** Manual double click: WebKit does not always deliver `dblclick` on rows. */
  readonly #double = new DoubleClick();

  /** The local group's visible order, by file path (stable identity, S3). */
  readonly orderedLocalPaths = computed(() => this.localRows().map((track) => track.path));

  /** The marked local rows in the order the group paints them. */
  readonly selectedLocal = computed(() => {
    const marked = this.selected();
    return this.localRows().filter((track) => marked.has(track.path));
  });

  /**
   * Row gesture, shared by both groups: click replaces the selection and
   * leaves the anchor, Ctrl toggles (and moves the anchor), Shift replaces
   * with the `[anchor..row]` range inside that group's visible order,
   * Ctrl+Shift unions it, and a double click plays from that row (the gesture
   * the row had before it carried a selection). One selection set spans both
   * groups — its keys are the stable identities (Subsonic id / file path) —
   * exactly like the shared contract spans albums.
   */
  #rowClick(
    event: MouseEvent,
    key: string,
    orderedKeys: () => string[],
    onDouble: (key: string) => void,
  ): void {
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      if (event.shiftKey) {
        this.#rangeSelect(key, orderedKeys(), true);
      } else {
        this.toggleSelect(key);
      }
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
      this.#rangeSelect(key, orderedKeys());
      return;
    }
    if (this.#double.isDouble(key)) {
      this.selectOnly(key);
      onDouble(key);
      return;
    }
    this.selectOnly(key);
  }

  onRowClick(event: MouseEvent, song: Song): void {
    this.#rowClick(event, song.id, () => this.orderedSongs().map((item) => item.id), (id) => {
      const index = this.orderedSongs().findIndex((item) => item.id === id);
      if (index >= 0) {
        this.playAt(index);
      }
    });
  }

  onLocalRowClick(event: MouseEvent, track: LocalTrack): void {
    this.#rowClick(event, track.path, () => this.orderedLocalPaths(), (path) => {
      const index = this.orderedLocalPaths().indexOf(path);
      if (index >= 0) {
        this.playLocalAt(index);
      }
    });
  }

  /** Click (and a right click outside the selection): this row alone. */
  selectOnly(songId: string): void {
    this.#anchor = songId;
    this.selected.set(new Set([songId]));
  }

  /** Ctrl+click: this row joins or leaves the selection, and becomes the anchor. */
  toggleSelect(songId: string): void {
    this.#anchor = songId;
    this.selected.update((set) => {
      const next = new Set(set);
      if (next.has(songId)) {
        next.delete(songId);
      } else {
        next.add(songId);
      }
      return next;
    });
  }

  /**
   * Shift range `[anchor..toId]` inside one group's visible order: replaces the
   * selection (`additive` unions it, for Ctrl+Shift) and never moves the
   * anchor. Without an anchor in this group the range starts at its first row,
   * like the shared contract.
   */
  #rangeSelect(toId: string, ids: string[], additive = false): void {
    const to = ids.indexOf(toId);
    if (to < 0) {
      return;
    }
    const from = ids.indexOf(this.#anchor);
    const start = from < 0 ? 0 : Math.min(from, to);
    const end = from < 0 ? to : Math.max(from, to);
    const range = ids.slice(start, end + 1);
    this.selected.set(additive ? new Set([...this.selected(), ...range]) : new Set(range));
  }

  /** Ctrl+A marks every row of the surface the page shows: both groups. */
  selectAll(): void {
    this.selected.set(
      new Set([...this.orderedSongs().map((song) => song.id), ...this.orderedLocalPaths()]),
    );
  }

  /** Right-click menu over a ★ row (same hierarchy as the server album). */
  readonly menu = signal<{ x: number; y: number; song: Song } | null>(null);

  openMenu(event: MouseEvent, song: Song): void {
    event.preventDefault();
    this.localMenu.set(null);
    // Context-menu contract: a row outside the selection is selected alone (the
    // rest drop); a selected row keeps the whole selection under the menu.
    if (!this.selected().has(song.id)) {
      this.selectOnly(song.id);
    }
    // WebKit can dispatch a click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over.
    this.#ignoreNextClick = true;
    setTimeout(() => (this.#ignoreNextClick = false), 0);
    this.menu.set({ x: event.clientX, y: event.clientY, song });
  }

  #ignoreNextClick = false;

  @HostListener('document:click')
  closeMenu(): void {
    if (this.#ignoreNextClick) {
      this.#ignoreNextClick = false;
      return;
    }
    if (this.menu()) {
      this.menu.set(null);
    }
    if (this.localMenu()) {
      this.localMenu.set(null);
    }
  }

  /** The picker's own Escape (from its input) closes it, not the surface. */
  #skipNextEscape = false;

  /** Escape cancels: a menu first, the selection after it. */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.#skipNextEscape) {
      this.#skipNextEscape = false;
      return;
    }
    if (this.menu() || this.localMenu()) {
      this.menu.set(null);
      this.localMenu.set(null);
      return;
    }
    if (this.selected().size) {
      this.selected.set(new Set());
    }
  }

  /** What the open menu acts on: the selection that holds the clicked row. */
  #menuSongs(): Song[] {
    const rows = this.selectedSongs();
    const clicked = this.menu()?.song;
    if (clicked && rows.some((song) => song.id === clicked.id)) {
      return rows;
    }
    return clicked ? [clicked] : [];
  }

  menuPlay(): void {
    const songs = this.#menuSongs();
    this.closeMenu();
    if (!songs.length) {
      return;
    }
    // One row is today's path: the whole ★ list is the queue and playback
    // starts at that row. Several rows queue exactly the selection, in the
    // order the list shows, starting at its first row.
    if (songs.length === 1) {
      const index = this.orderedSongs().findIndex((song) => song.id === songs[0].id);
      this.playAt(Math.max(0, index));
      return;
    }
    this.#player.play(songs, 0, songs[0].artist ?? '', 'server');
  }

  menuPlayNext(): void {
    const songs = this.#menuSongs();
    this.closeMenu();
    // Inserting right after the current track puts each song first, so the
    // selection goes in backwards to land in display order.
    for (const song of [...songs].reverse()) {
      this.#player.playNext(song);
    }
  }

  menuEnqueue(): void {
    const songs = this.#menuSongs();
    this.closeMenu();
    for (const song of songs) {
      this.#player.enqueue(song);
    }
  }

  /** Unstar every song the menu acts on, then drop them from the list. */
  async menuRemoveFavorite(): Promise<void> {
    const songs = this.#menuSongs();
    this.closeMenu();
    if (!songs.length) {
      return;
    }
    // Bounded: on a partial failure the rows the backend DID confirm leave the
    // list and the selection (the UI never diverges from the server more than
    // the one failed row), the error surfaces, and there is no retry loop.
    const confirmed = new Set<string>();
    const dropConfirmed = (): void => {
      this.songs.update((list) => list.filter((song) => !confirmed.has(song.id)));
      this.selected.update((set) => {
        const next = new Set(set);
        for (const id of confirmed) {
          next.delete(id);
        }
        return next;
      });
    };
    for (const song of songs) {
      try {
        await this.#api.starSong(song.id, false);
        confirmed.add(song.id);
      } catch (err) {
        this.problem.set(String(err));
        dropConfirmed();
        return;
      }
    }
    dropConfirmed();
  }

  // ---- the local group: the shared row menu, bound like the library hosts ----

  /** The row menu of the local group (T2's ♥ entry lives here, reused). */
  readonly localMenu = signal<TrackMenuTarget | null>(null);

  openLocalMenu(event: MouseEvent, track: LocalTrack): void {
    event.preventDefault();
    this.menu.set(null);
    // Context-menu contract, same as every host: an unselected row becomes the
    // selection; a selected row keeps the whole set under the menu.
    if (!this.selected().has(track.path)) {
      this.selectOnly(track.path);
    }
    // The ♥ entry reads its label from the shared cache: make sure it exists.
    void this.#favorites.ensureLoaded().catch(() => undefined);
    // WebKit can dispatch a click right after the contextmenu gesture.
    this.#ignoreNextClick = true;
    setTimeout(() => (this.#ignoreNextClick = false), 0);
    this.localMenu.set({ x: event.clientX, y: event.clientY, track });
  }

  closeLocalMenu(): void {
    this.localMenu.set(null);
  }

  /** What the local menu acts on: the marked local rows when the clicked row
      belongs to them, the clicked row alone — the scope of every bulk action. */
  #menuLocalTracks(): LocalTrack[] {
    const track = this.localMenu()?.track;
    if (!track) {
      return [];
    }
    const rows = this.selectedLocal();
    return rows.length > 1 && rows.some((row) => row.path === track.path) ? rows : [track];
  }

  /** The label state of the ♥ entry: any path of the scope already marked. */
  readonly localMenuAnyFavorited = computed(() =>
    this.#menuLocalTracks().some((track) => this.#favorites.has(track.path)),
  );

  readonly localMenuHasSelection = computed(() => {
    const track = this.localMenu()?.track;
    const rows = this.selectedLocal();
    return !!track && rows.length > 1 && rows.some((row) => row.path === track.path);
  });

  localMenuPlay(): void {
    const track = this.localMenu()?.track;
    this.closeLocalMenu();
    if (!track) {
      return;
    }
    // One row keeps the group's own play path: the whole local list is the
    // queue and playback starts at that row.
    const index = this.localRows().findIndex((row) => row.path === track.path);
    this.playLocalAt(Math.max(0, index));
  }

  localMenuPlaySelection(): void {
    const tracks = this.#menuLocalTracks();
    this.closeLocalMenu();
    if (tracks.length) {
      this.#player.play(
        tracks.map((track) => this.#asSong(track)),
        0,
        tracks[0].artist ?? '',
        'local',
      );
    }
  }

  localMenuPlayNext(): void {
    const tracks = this.#menuLocalTracks();
    this.closeLocalMenu();
    // Inserting right after the current track puts each song first, so the
    // selection goes in backwards to land in display order.
    for (const track of [...tracks].reverse()) {
      this.#player.playNext(this.#asSong(track));
    }
  }

  localMenuEnqueue(): void {
    const tracks = this.#menuLocalTracks();
    this.closeLocalMenu();
    for (const track of tracks) {
      this.#player.enqueue(this.#asSong(track));
    }
  }

  /**
   * The ♥ on its own list, with T2's rule: one explicit value over the whole
   * scope (never a per-row flip, L5). Every row of this group is a favourite,
   * so from here the entry reads — and acts — as the unmark. Rows the backend
   * confirmed leaving the set disappear as soon as the shared cache updates;
   * a refused write keeps them, because the cache never guesses.
   */
  async localMenuFavorite(): Promise<void> {
    const paths = this.#menuLocalTracks().map((track) => track.path);
    const value = !this.localMenuAnyFavorited();
    this.closeLocalMenu();
    if (!paths.length) {
      return;
    }
    this.problem.set(null);
    try {
      await this.#favorites.setAll(paths, value);
      if (!value) {
        // The unmarked rows are gone from the group: their keys must not
        // linger in a selection the user can no longer see.
        this.selected.update((set) => {
          const next = new Set(set);
          for (const path of paths) {
            next.delete(path);
          }
          return next;
        });
      }
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  // ---- file actions and playlists: the same delegation as the Inbox host ----

  readonly picker = signal(false);
  readonly pickerLists = signal<PickerPlaylist[]>([]);
  readonly pending = signal<LocalTrackRef[]>([]);
  readonly pendingCount = computed(() => this.pending().length);

  async localMenuAddToPlaylist(): Promise<void> {
    const tracks = this.#menuLocalTracks();
    this.closeLocalMenu();
    if (!tracks.length) {
      return;
    }
    this.pending.set(
      tracks.map((track) => ({
        id: track.path,
        title: track.title,
        artist: track.artist ?? null,
        duration: track.duration ?? 0,
      })),
    );
    try {
      const lists = await this.#playlists.list();
      this.pickerLists.set((lists ?? []).map((list) => ({ id: list.id, name: list.name })));
      this.picker.set(true);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  cancelPicker(): void {
    this.picker.set(false);
    // The Escape that closed the picker was the picker's own; it must not also
    // clear the selection underneath it.
    this.#skipNextEscape = true;
  }

  async addToPlaylist(id: string): Promise<void> {
    this.picker.set(false);
    try {
      const existing = (await this.#playlists.list()).find((list) => list.id === id);
      const have = new Set((existing?.tracks ?? []).map((track) => track.id));
      const fresh = this.pending().filter((ref) => !have.has(ref.id));
      const playlist = await this.#playlists.append(id, fresh);
      this.#flash(this.i18n.t('playlists.added', { count: fresh.length, name: playlist.name }));
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async createPlaylist(name: string): Promise<void> {
    this.picker.set(false);
    try {
      const playlist = await this.#playlists.save(name, 'Local', this.pending());
      this.#flash(this.i18n.t('playlists.added', { count: this.pending().length, name: playlist.name }));
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Tag editing lives in the library view, which owns the dialog. */
  localMenuEdit(): void {
    const track = this.localMenu()?.track;
    this.closeLocalMenu();
    if (track) {
      void this.#router.navigateByUrl('/local').then(() => this.#ui.requestEditTags(track.path));
    }
  }

  localMenuReveal(): void {
    const track = this.localMenu()?.track;
    this.closeLocalMenu();
    if (track) {
      void this.#files.reveal(track.path);
    }
  }

  localMenuSearch(field: 'artist' | 'album'): void {
    const track = this.localMenu()?.track;
    this.closeLocalMenu();
    if (!track) {
      return;
    }
    const value = field === 'artist' ? track.artist : track.album;
    if (value) {
      void this.#router.navigate(['/local'], { queryParams: { filter: `${field}:${value}` } });
    }
  }

  #flash(message: string): void {
    this.note.set(message);
    setTimeout(() => this.note.set(null), 2500);
  }
}
