import { Component, HostListener, computed, effect, inject, input, signal, untracked } from '@angular/core';
import { Album, PlaylistSummary, ServerApi, Song } from '../../api/subsonic';
import { PlayerService } from '../../api/player';
import { logOnce } from '../../api/diagnostics';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { formatTime } from '../../ui/format';
import { focusSiblingRow } from '../../ui/list-nav';
import { UiState } from '../../ui/ui-state';

@Component({
  selector: 'app-album-view',
  imports: [Icon],
  templateUrl: './album-view.component.html',
  styleUrl: './album-view.component.scss',
})
export class AlbumView {
  readonly i18n = inject(I18n);
  readonly #api = inject(ServerApi);
  readonly #player = inject(PlayerService);
  readonly #ui = inject(UiState);

  /** Bound by withComponentInputBinding from the /album/:id route. */
  readonly id = input.required<string>();

  readonly album = signal<Album | null>(null);
  readonly loading = signal(false);
  readonly problem = signal<string | null>(null);

  readonly artistName = signal('');
  readonly coverUrl = signal('');
  readonly totalDuration = signal('');

  constructor() {
    this.#api
      .getPlaylists()
      .then((list) => this.playlists.set(list))
      .catch((err) => logOnce('album.playlists-load-failed', err));
    // Route-param driven load; new id reloads, stale responses are dropped.
    effect(() => {
      const albumId = this.id();
      let alive = true;
      untracked(() => {
        this.album.set(null);
        this.coverUrl.set('');
        // Song ids are the selection keys: a different album starts unmarked.
        this.selected.set(new Set());
        this.#anchor = '';
        this.loading.set(true);
        this.problem.set(null);
        this.#api
          .getAlbum(albumId)
          .then((a) => {
            if (!alive) {
              return;
            }
            this.album.set(a);
            this.artistName.set(a.artist ?? '');
            // Navidrome may omit the `song` array in album payloads; guard it.
            const duration = (a.songs ?? []).reduce((sum, s) => sum + (s.duration ?? 0), 0);
            this.totalDuration.set(formatSeconds(duration));
            if (a.cover_art) {
              const coverId = a.cover_art;
              this.#api
                .coverUrl(coverId)
                .then((url) => {
                  if (alive) {
                    this.coverUrl.set(url);
                  }
                })
                .catch(() => undefined);
            }
          })
          .catch((err) => {
            if (alive) {
              this.problem.set(String(err));
            }
          })
          .finally(() => {
            if (alive) {
              this.loading.set(false);
            }
          });
      });
      return () => {
        alive = false;
      };
    });
    // Ctrl+A (the global hotkey already calls preventDefault, so the browser
    // never paints its text highlight): every track of the loaded album.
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

  /**
   * Marked song ids (`song.id`: stable server identity, never a row index).
   * The gestures are the shared extended-selection contract; the range follows
   * the visible order, which is `orderedSongs()` — disc, then track.
   */
  readonly selected = signal<Set<string>>(new Set());

  /** Anchor for Shift+click: the last row the user touched. */
  #anchor = '';

  /** Songs grouped by disc number (MusicBee-style Disc 1/2 sections). */
  /**
   * Tracks in MusicBee order: disc, then track. Navidrome sends `discNumber: 0`
   * for singles, which must behave like disc 1 or the heading never appears.
   */
  readonly orderedSongs = computed(() => {
    const songs = this.album()?.songs ?? [];
    return [...songs].sort(
      (a, b) =>
        (a.disc_number || 1) - (b.disc_number || 1) ||
        (a.track ?? 0) - (b.track ?? 0) ||
        a.title.localeCompare(b.title),
    );
  });

  /** One group per disc; the heading only shows when the album has several. */
  readonly discs = computed(() => {
    const byDisc = new Map<number, Song[]>();
    for (const song of this.orderedSongs()) {
      const disc = song.disc_number || 1;
      const list = byDisc.get(disc) ?? [];
      list.push(song);
      byDisc.set(disc, list);
    }
    return [...byDisc.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([disc, list]) => ({
        disc,
        songs: list,
        duration: list.reduce((sum, song) => sum + (song.duration ?? 0), 0),
      }));
  });

  /** Server playlists for the 'Add to playlist' control. */
  readonly playlists = signal<PlaylistSummary[]>([]);
  readonly chosenPlaylist = signal('');
  readonly addNote = signal<string | null>(null);

  async addAlbumToPlaylist(): Promise<void> {
    const playlistId = this.chosenPlaylist();
    const album = this.album();
    if (!playlistId || !album?.songs?.length) {
      return;
    }
    try {
      if (playlistId === '__new') {
        const name = window.prompt('New playlist name:');
        if (!name?.trim()) {
          return;
        }
        await this.#api.saveQueueAsPlaylist(name.trim(), album.songs.map((s) => s.id));
        this.addNote.set(`Playlist “${name.trim()}” created ✓`);
        this.playlists.set(await this.#api.getPlaylists());
      } else {
        await this.#api.addTracksToPlaylist(playlistId, album.songs.map((s) => s.id));
        this.addNote.set(`Added ${album.songs.length} tracks ✓`);
      }
      this.chosenPlaylist.set('');
      setTimeout(() => this.addNote.set(null), 2500);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async addSongToPlaylist(song: Song): Promise<void> {
    await this.#addToChosenPlaylist([song]);
  }

  /** One song and a whole selection take the same path; only the ids differ. */
  async #addToChosenPlaylist(songs: Song[]): Promise<void> {
    const playlistId = this.chosenPlaylist();
    if (!playlistId) {
      this.problem.set('Pick a playlist in the selector first (or ＋ New playlist…).');
      return;
    }
    const ids = songs.map((song) => song.id);
    try {
      if (playlistId === '__new') {
        const name = window.prompt('New playlist name:');
        if (!name?.trim()) {
          return;
        }
        await this.#api.saveQueueAsPlaylist(name.trim(), ids);
        this.playlists.set(await this.#api.getPlaylists());
      } else {
        await this.#api.addTracksToPlaylist(playlistId, ids);
      }
      this.addNote.set(songs.length > 1 ? `${songs.length} tracks added ✓` : 'Track added ✓');
      setTimeout(() => this.addNote.set(null), 2000);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  playNextSong(song: Song): void {
    this.#player.playNext({ id: song.id, title: song.title, artist: song.artist, duration: song.duration });
  }

  enqueueSong(song: Song): void {
    this.#player.enqueue({ id: song.id, title: song.title, artist: song.artist, duration: song.duration });
  }

  /** Starred song ids toggled from this view (server favorites). */
  readonly starred = signal<Set<string>>(new Set());

  toggleStar(songId: string): void {
    const next = new Set(this.starred());
    const starred = !next.has(songId);
    if (starred) {
      next.add(songId);
    } else {
      next.delete(songId);
    }
    this.starred.set(next);
    this.#api.starSong(songId, starred).catch((e) => this.problem.set(String(e)));
  }

  fmt(seconds?: number): string {
    return seconds != null ? formatSeconds(seconds) : '—';
  }

  /** Queue the album starting at `index`; the backend owns decoding/output. */
  /** Play the whole album in disc/track order. */
  fmtDiscDuration(seconds: number): string {
    const total = Math.round(seconds);
    const h = Math.floor(total / 3600);
    const m = Math.floor((total % 3600) / 60);
    return h ? `${h}:${String(m).padStart(2, '0')} h` : `${m} min`;
  }

  playAll(): void {
    const songs = this.orderedSongs();
    if (!songs.length) {
      return;
    }
    this.#player.play(songs, 0, this.artistName(), 'server');
  }

  /** Play the album with shuffle on, starting anywhere. */
  shuffleAll(): void {
    const album = this.album();
    if (!album?.songs?.length) {
      return;
    }
    if (!this.#player.shuffle()) {
      this.#player.toggleShuffle();
    }
    const start = Math.floor(Math.random() * album.songs.length);
    this.#player.play(album.songs, start, this.artistName(), 'server');
  }

  /** Right-click menu over a track row (MusicBee-style). */
  readonly menu = signal<{ x: number; y: number; song: Song } | null>(null);

  /**
   * Row gesture: click replaces the selection and leaves the anchor, Ctrl
   * toggles (and moves the anchor), Shift replaces with the `[anchor..row]`
   * range, Ctrl+Shift unions it. Same rules as the local table; the range runs
   * over the visible order (`orderedSongs()`), which is what the page paints
   * across its disc groups.
   */
  onRowClick(event: MouseEvent, song: Song): void {
    // The row's own buttons (play, ★, ＋P, ⏭+, +Q) keep acting on their row:
    // clicking an action is not a row click and must not rewrite the selection.
    if ((event.target as HTMLElement | null)?.closest('button')) {
      return;
    }
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      if (event.shiftKey) {
        this.#rangeSelect(song.id, true);
      } else {
        this.toggleSelect(song.id);
      }
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
      this.#rangeSelect(song.id);
      return;
    }
    this.selectOnly(song.id);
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
   * Shift range `[anchor..toId]`: replaces the selection (`additive` unions it,
   * for Ctrl+Shift) and never moves the anchor. Without an anchor the range
   * starts at the first row, like the shared contract.
   */
  #rangeSelect(toId: string, additive = false): void {
    const ids = this.orderedSongs().map((song) => song.id);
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

  /** Ctrl+A marks every track of the loaded album (the whole visible list). */
  selectAll(): void {
    this.selected.set(new Set(this.orderedSongs().map((song) => song.id)));
  }

  /** The marked songs in the order the album paints them. */
  readonly selectedSongs = computed(() => {
    const marked = this.selected();
    return this.orderedSongs().filter((song) => marked.has(song.id));
  });

  /** What the open menu acts on: the selection that holds the clicked row. */
  #menuSongs(): Song[] {
    const rows = this.selectedSongs();
    const clicked = this.menu()?.song;
    if (clicked && rows.some((song) => song.id === clicked.id)) {
      return rows;
    }
    return clicked ? [clicked] : [];
  }

  openMenu(event: MouseEvent, song: Song): void {
    event.preventDefault();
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
  }

  /** Escape cancels: the menu first, the selection after it. */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.menu()) {
      this.menu.set(null);
      return;
    }
    if (this.selected().size) {
      this.selected.set(new Set());
    }
  }

  menuPlay(): void {
    const songs = this.#menuSongs();
    this.closeMenu();
    const album = this.album();
    if (!songs.length || !album) {
      return;
    }
    // One row is today's path: the album is the queue and playback starts
    // there. Several rows queue exactly the selection, in visible order,
    // starting at its first row.
    if (songs.length === 1) {
      this.playTrack(album, songs[0]);
      return;
    }
    this.#player.play(songs, 0, this.artistName(), 'server');
  }

  menuPlayNext(): void {
    const songs = this.#menuSongs();
    this.closeMenu();
    // Inserting right after the current track puts each song first, so the
    // selection goes in backwards to land in display order.
    for (const song of [...songs].reverse()) {
      this.playNextSong(song);
    }
  }

  menuEnqueue(): void {
    const songs = this.#menuSongs();
    this.closeMenu();
    for (const song of songs) {
      this.enqueueSong(song);
    }
  }

  menuStar(): void {
    const clicked = this.menu()?.song;
    const songs = this.#menuSongs();
    this.closeMenu();
    if (!songs.length) {
      return;
    }
    // The clicked row decides the direction: the whole selection follows it, so
    // a mixed selection ends up consistently marked (or consistently clear)
    // instead of each row flipping its own state.
    const wanted = !this.starred().has((clicked ?? songs[0]).id);
    for (const song of songs) {
      if (this.starred().has(song.id) !== wanted) {
        this.toggleStar(song.id);
      }
    }
  }

  menuAddToPlaylist(): void {
    const songs = this.#menuSongs();
    this.closeMenu();
    if (songs.length) {
      void this.#addToChosenPlaylist(songs);
    }
  }

  playTrack(_album: Album, song: Song): void {
    const songs = this.orderedSongs();
    const index = songs.findIndex((item) => item.id === song.id);
    this.#player.play(songs, Math.max(0, index), this.artistName(), 'server');
  }

  /** Arrow keys walk the track rows, like every other list in the app. */
  moveRow(event: Event, delta: number): void {
    focusSiblingRow(event, delta, '.tracks li');
  }
}

function formatSeconds(total: number): string {
  if (!total) {
    return '';
  }
  return formatTime(total);
}
