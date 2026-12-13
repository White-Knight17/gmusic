import { Component, HostListener, computed, inject, signal } from '@angular/core';
import { Router } from '@angular/router';
import { InboxEntry, LocalFilesApi, LocalPlaylistsApi, LocalRatingsApi, LocalTrack } from '../../api/local';
import { PlayerService } from '../../api/player';
import { LocalFavoritesApi } from '../../api/favorites';
import { I18n } from '../../i18n/i18n.service';
import { TrackMenu } from '../../ui/track-menu.component';
import { UiState } from '../../ui/ui-state';
import { PlaylistPickerComponent, type PickerPlaylist } from '../../ui/playlist-picker.component';
import {
  TrackTable,
  type TrackColumnFilters,
  type TrackRow,
  type TrackRowAction,
  type TrackSortKey,
  type TrackTableConfig,
} from '../../ui/collection/track-table.component';

const NO_FILTERS: TrackColumnFilters = {
  title: '',
  artist: '',
  album: '',
  genre: '',
  year: '',
  rating: '',
};

/**
 * MusicBee's Inbox: the files that just arrived, with the ones the user already
 * dealt with out of the way.
 *
 * The backend owns the bookkeeping (`inbox.json` holds processed paths, the
 * catalog answers "newest first"), so marking something processed never moves,
 * renames, retags or deletes the file — it only leaves this list.
 */
@Component({
  selector: 'app-inbox-view',
  imports: [TrackTable, TrackMenu, PlaylistPickerComponent],
  templateUrl: './inbox-view.component.html',
  styleUrl: './inbox-view.component.scss',
})
export class InboxView {
  readonly i18n = inject(I18n);
  readonly #files = inject(LocalFilesApi);
  readonly #playlists = inject(LocalPlaylistsApi);
  readonly #ratings = inject(LocalRatingsApi);
  readonly #favorites = inject(LocalFavoritesApi);
  readonly #player = inject(PlayerService);
  readonly ui = inject(UiState);
  readonly #router = inject(Router);

  readonly entries = signal<InboxEntry[]>([]);
  readonly loading = signal(false);
  readonly problem = signal<string | null>(null);
  readonly note = signal<string | null>(null);
  readonly showProcessed = signal(false);
  readonly ratings = signal<Record<string, number>>({});

  readonly selected = signal<Set<string>>(new Set());
  readonly activeRow = signal('');
  readonly menu = signal<{ x: number; y: number; track: LocalTrack } | null>(null);

  /** The list starts in "newest first"; a header click sorts by that column. */
  readonly sortKey = signal<TrackSortKey | null>(null);
  readonly sortAsc = signal(true);

  readonly picker = signal(false);
  readonly pickerLists = signal<PickerPlaylist[]>([]);
  readonly pending = signal<{ id: string; title: string; artist?: string | null; duration: number }[]>([]);

  readonly tracks = computed(() => this.entries().map((entry) => entry.track));
  readonly flagged = computed(
    () => new Set(this.entries().filter((entry) => entry.processed).map((entry) => entry.track.path)),
  );
  readonly bulkCount = computed(() => this.selected().size);
  readonly selectionPaths = computed(() => [...this.selected()]);
  readonly pendingCount = computed(() => this.pending().length);

  readonly rows = computed<TrackRow[]>(() => {
    const entries = [...this.entries()];
    const key = this.sortKey();
    if (key) {
      const direction = this.sortAsc() ? 1 : -1;
      entries.sort((a, b) => {
        const left = this.#sortValue(a.track, key);
        const right = this.#sortValue(b.track, key);
        if (left === right) {
          return a.track.title.localeCompare(b.track.title) * direction;
        }
        return (left < right ? -1 : 1) * direction;
      });
    }
    return entries.map((entry, index) => ({
      kind: 'track' as const,
      key: entry.track.path,
      track: entry.track,
      index: index + 1,
    }));
  });

  readonly rowAction = computed<TrackRowAction>(() => ({
    id: 'mark-processed',
    icon: 'check',
    label: this.i18n.t('inbox.markProcessed'),
  }));

  readonly tableConfig = computed<TrackTableConfig>(() => ({
    columns: { art: false, file: false, year: false, genre: false, filters: false },
    density: 'compact',
    sortKey: this.sortKey(),
    sortAsc: this.sortAsc(),
    colFilters: NO_FILTERS,
    playingPath: this.#player.current()?.song_id ?? '',
    selected: this.selected(),
    activePath: this.activeRow(),
    ratings: this.ratings(),
    // The Inbox has no artwork column; the covers stay in the library views.
    cover: () => null,
    flagged: this.flagged(),
  }));

  readonly menuHasSelection = computed(() => {
    const track = this.menu()?.track;
    return !!track && this.selected().has(track.path) && this.selected().size > 1;
  });

  readonly menuExtras = computed(() => {
    const track = this.menu()?.track;
    const processed = !!track && this.flagged().has(track.path);
    return [
      processed
        ? { id: 'restore', label: this.i18n.t('inbox.restoreBack'), icon: 'check' as const }
        : { id: 'mark-processed', label: this.i18n.t('inbox.markProcessed'), icon: 'check' as const },
      { id: 'trash', label: this.i18n.t('inbox.deleteSelected'), icon: 'trash' as const },
    ];
  });

  constructor() {
    void this.reload();
    void this.loadRatings();
  }

  async reload(): Promise<void> {
    this.loading.set(true);
    this.problem.set(null);
    try {
      const entries = await this.#files.inbox(100, this.showProcessed());
      this.entries.set(entries ?? []);
      // Processed rows that are no longer listed cannot stay selected.
      const visible = new Set((entries ?? []).map((entry) => entry.track.path));
      this.selected.update((set) => new Set([...set].filter((path) => visible.has(path))));
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.loading.set(false);
    }
  }

  async loadRatings(): Promise<void> {
    try {
      this.ratings.set((await this.#ratings.all()) ?? {});
    } catch {
      // Ratings are decoration here: a failure must not blank the Inbox.
      this.ratings.set({});
    }
  }

  async toggleShowProcessed(): Promise<void> {
    this.showProcessed.update((value) => !value);
    await this.reload();
  }

  /** Hide entries: the files stay exactly where they are. */
  async markProcessed(paths: string[]): Promise<void> {
    if (!paths.length) {
      return;
    }
    this.problem.set(null);
    try {
      const marked = await this.#files.markProcessed(paths);
      this.selected.set(new Set());
      this.#flash(this.i18n.t('inbox.marked', { n: marked ?? paths.length }));
      await this.reload();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Bring every processed entry back (an empty list means "all of them"). */
  async restoreAll(): Promise<void> {
    this.problem.set(null);
    try {
      const restored = await this.#files.restoreProcessed([]);
      this.#flash(this.i18n.t('inbox.restored', { n: restored }));
      await this.reload();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async restore(paths: string[]): Promise<void> {
    this.problem.set(null);
    try {
      const restored = await this.#files.restoreProcessed(paths);
      this.#flash(this.i18n.t('inbox.restored', { n: restored }));
      await this.reload();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Delete for real: the system trash, behind a confirmation. */
  async trash(paths: string[]): Promise<void> {
    if (!paths.length) {
      return;
    }
    if (!window.confirm(this.i18n.t('inbox.confirmDelete', { n: paths.length }))) {
      return;
    }
    this.problem.set(null);
    try {
      const [moved, failures] = await this.#files.trash(paths);
      this.selected.set(new Set());
      if (failures?.length) {
        this.problem.set(failures.join('\n'));
      }
      if (moved) {
        this.#flash(this.i18n.t('inbox.deleted', { n: moved }));
      }
      await this.reload();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  // ---- selection (the contract every list shares) ----

  activateRow(path: string): void {
    this.selected.set(new Set([path]));
    this.activeRow.set(path);
  }

  toggleSelect(path: string): void {
    this.activeRow.set(path);
    this.selected.update((set) => {
      const next = new Set(set);
      if (next.has(path)) {
        next.delete(path);
      } else {
        next.add(path);
      }
      return next;
    });
  }

  /** Shift+click (or Ctrl+Shift): the range between the anchor and the row. */
  selectRange(path: string, additive = false): void {
    const list = this.rows().flatMap((row) => (row.kind === 'track' ? [row.track.path] : []));
    const anchor = this.activeRow();
    const end = list.indexOf(path);
    if (end < 0) {
      return;
    }
    const from = anchor ? list.indexOf(anchor) : end;
    const start = from < 0 ? end : Math.min(from, end);
    const stop = from < 0 ? end : Math.max(from, end);
    const range = list.slice(start, stop + 1);
    this.selected.set(new Set(additive ? [...this.selected(), ...range] : range));
    this.activeRow.set(path);
  }

  clearSelection(): void {
    this.selected.set(new Set());
  }

  selectAll(): void {
    this.selected.set(new Set(this.tracks().map((track) => track.path)));
  }

  // ---- playback ----

  playTrack(track: LocalTrack): void {
    const list = this.tracks();
    const index = list.findIndex((candidate) => candidate.path === track.path);
    if (index >= 0) {
      this.#play(list, index);
    }
  }

  playAll(): void {
    if (this.tracks().length) {
      this.#play(this.tracks(), 0);
    }
  }

  // ---- row menu ----

  openMenuAt(x: number, y: number, track: LocalTrack): void {
    // An unselected row becomes the selection; a selected row keeps it.
    if (!this.selected().has(track.path)) {
      this.activateRow(track.path);
    }
    // The ♥ entry reads its label from the shared cache: make sure it exists.
    void this.#favorites.ensureLoaded().catch(() => undefined);
    this.menu.set({ x, y, track });
  }

  closeMenu(): void {
    this.menu.set(null);
  }

  /** Any click outside the menu closes it, like every other surface. */
  @HostListener('document:click')
  @HostListener('document:keydown.escape')
  dismissMenu(): void {
    this.closeMenu();
  }

  ratingOf(track: LocalTrack): number {
    return this.ratings()[track.path] ?? 0;
  }

  async setRating(track: LocalTrack, stars: number): Promise<void> {
    if (!track.path) {
      return;
    }
    try {
      await this.#ratings.set(track.path, stars);
      this.ratings.update((map) => ({ ...map, [track.path]: stars }));
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Tag editing lives in the library view, which owns the dialog. */
  editTags(track: LocalTrack): void {
    void this.#router.navigateByUrl('/local').then(() => this.ui.requestEditTags(track.path));
  }

  reveal(track: LocalTrack): void {
    void this.#files.reveal(track.path);
  }

  /** The rows a menu action applies to: the whole selection when it is one. */
  #menuTargets(): string[] {
    const track = this.menu()?.track;
    if (!track) {
      return [];
    }
    return this.selected().has(track.path) && this.selected().size > 1
      ? [...this.selected()]
      : [track.path];
  }

  /** The label state of the ♥ entry: any path of the scope already marked. */
  readonly menuAnyFavorited = computed(() =>
    this.#menuTargets().some((path) => this.#favorites.has(path)),
  );

  /**
   * Mark or unmark the whole scope with one decision, never a per-row flip:
   * any path already favourite clears every selected path, none marked sets
   * every one. A mixed selection converges instead of splitting in half.
   */
  async menuFavorite(): Promise<void> {
    const paths = this.#menuTargets();
    const value = !this.menuAnyFavorited();
    this.closeMenu();
    if (!paths.length) {
      return;
    }
    this.problem.set(null);
    try {
      await this.#favorites.setAll(paths, value);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  menuPlay(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.playTrack(track);
    }
  }

  menuPlaySelection(): void {
    const targets = this.#menuTargets();
    this.closeMenu();
    const list = this.tracks().filter((candidate) => targets.includes(candidate.path));
    if (list.length) {
      this.#play(list, 0);
    }
  }

  menuPlayNext(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.#player.playNext(this.#asRef(track));
    }
  }

  menuEnqueue(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.#player.enqueue(this.#asRef(track));
    }
  }

  menuExtra(id: string): void {
    const targets = this.#menuTargets();
    this.closeMenu();
    if (id === 'mark-processed') {
      void this.markProcessed(targets);
    } else if (id === 'restore') {
      void this.restore(targets);
    } else if (id === 'trash') {
      void this.trash(targets);
    }
  }

  menuReveal(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.reveal(track);
    }
  }

  menuEdit(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.editTags(track);
    }
  }

  menuSearch(field: 'artist' | 'album'): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (!track) {
      return;
    }
    const value = field === 'artist' ? track.artist : track.album;
    if (value) {
      void this.#router.navigate(['/local'], { queryParams: { filter: `${field}:${value}` } });
    }
  }

  // ---- add to a playlist ----

  async openPlaylistPicker(): Promise<void> {
    const targets = this.selected().size
      ? this.tracks().filter((track) => this.selected().has(track.path))
      : this.menu()?.track
        ? [this.menu()!.track]
        : [];
    if (!targets.length) {
      return;
    }
    this.pending.set(targets.map((track) => this.#asRef(track)));
    try {
      const lists = await this.#playlists.list();
      this.pickerLists.set((lists ?? []).map((list) => ({ id: list.id, name: list.name })));
      this.picker.set(true);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  menuAddToPlaylist(): void {
    this.closeMenu();
    void this.openPlaylistPicker();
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

  // ---- helpers ----

  #play(list: LocalTrack[], index: number): void {
    this.#player.play(
      list.map((track) => this.#asRef(track)),
      index,
      list[index]?.artist ?? '',
      'local',
    );
  }

  #asRef(track: LocalTrack): { id: string; title: string; artist?: string | null; duration: number } {
    return { id: track.path, title: track.title, artist: track.artist, duration: track.duration };
  }

  #sortValue(track: LocalTrack, key: TrackSortKey): string | number {
    switch (key) {
      case 'artist':
        return (track.artist ?? '').toLowerCase();
      case 'album':
        return (track.album ?? '').toLowerCase();
      case 'duration':
        return track.duration;
      case 'rating':
        return this.ratings()[track.path] ?? 0;
      default:
        return track.title.toLowerCase();
    }
  }

  #flash(message: string): void {
    this.note.set(message);
    setTimeout(() => this.note.set(null), 2500);
  }
}
