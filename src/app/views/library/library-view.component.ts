import { Component, HostListener, computed, effect, inject, resource, signal, untracked } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { Album, Artist, MusicFolder, SearchResult3, ServerApi, Song } from '../../api/subsonic';
import { PlayerService } from '../../api/player';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { CtxClamp } from '../../ui/ctx-clamp';
import { CoverGrid } from '../../ui/collection/cover-grid.component';
import { AlbumTracksPanel } from '../../ui/collection/album-tracks-panel.component';
import type { RailArtist } from '../../ui/collection/artist-rail.component';
import { CollectionHeader } from '../../ui/collection/collection-header.component';
import type { CollectionAlbum, CollectionTrack } from '../../ui/collection/models';
import { parseFilter } from '../../api/filter';
import { logOnce } from '../../api/diagnostics';
import { DoubleClick, focusSiblingRow } from '../../ui/list-nav';
import { UiState } from '../../ui/ui-state';

interface AlbumCard extends Album {
  cover?: string | null;
}

type LibraryMode = 'covers' | 'artists' | 'albumTracks';

/** One server song in the shape the shared collection views consume. */
function toCollectionTrack(song: Song): CollectionTrack {
  return {
    path: song.id,
    title: song.title,
    artist: song.artist ?? null,
    album: song.album ?? null,
    disc: song.disc_number ?? 1,
    track: song.track ?? null,
    duration: song.duration ?? 0,
    year: song.year ?? null,
    genre: song.genre ?? null,
  };
}

/**
 * Navidrome library, with the same information architecture as the local one:
 * a cover grid (or the artist list) instead of a flat wall of names.
 */
@Component({
  selector: 'app-library-view',
  imports: [Icon, AlbumTracksPanel, CollectionHeader, CoverGrid, CtxClamp],
  templateUrl: './library-view.component.html',
  styleUrl: './library-view.component.scss',
})
export class LibraryView {
  readonly #api = inject(ServerApi);
  readonly #router = inject(Router);
  readonly #route = inject(ActivatedRoute);
  readonly #player = inject(PlayerService);
  readonly #ui = inject(UiState);
  readonly i18n = inject(I18n);

  /**
   * `covers` mirrors MusicBee's Album Covers, `albumTracks` its Album and
   * Tracks panel, `artists` keeps the old list.
   */
  readonly mode = signal<LibraryMode>(
    (localStorage.getItem('gm.libraryMode') as LibraryMode) || 'covers',
  );

  /** MusicBee's panel display toggle inside Album and Tracks. */
  readonly atDisplay = signal<'blocks' | 'covers'>(
    localStorage.getItem('gm.atDisplay') === 'covers' ? 'covers' : 'blocks',
  );

  setAtDisplay(display: 'blocks' | 'covers'): void {
    this.atDisplay.set(display);
    localStorage.setItem('gm.atDisplay', display);
  }

  readonly panelMenu = signal(false);

  togglePanelMenu(): void {
    this.panelMenu.update((open) => !open);
  }

  /** Reload both the cover grid and the artist list. */
  refresh(): void {
    this.artists.reload();
    void this.#loadCovers();
    this.panelMenu.set(false);
  }

  readonly albums = resource({ loader: () => this.#api.listAlbums() });
  readonly artists = resource({
    loader: () => this.#api.getArtists(this.selectedFolder() || undefined),
  });

  readonly cards = signal<AlbumCard[]>([]);
  /** Guards against overlapping cover loads (refresh while one is running). */
  #loadingCovers = false;
  readonly opening = signal<string | null>(null);

  readonly folders = signal<MusicFolder[]>([]);
  readonly selectedFolder = signal<string>(localStorage.getItem('gm.musicFolder') ?? '');

  readonly query = signal('');
  /** Prefix-filtered view of what is already loaded (same syntax as Local). */
  readonly filter = signal('');

  readonly filteredAlbums = computed(() => {
    const spec = parseFilter(this.filter());
    // `title:` and `album:` both address the album name on the server side.
    return this.collectionAlbums().filter((album) =>
      spec.matches({ title: album.title, album: album.title, artist: album.artist }),
    );
  });

  readonly filteredArtists = computed(() => {
    const spec = parseFilter(this.filter());
    return (this.artists.hasValue() ? this.artists.value() : []).filter((artist) =>
      spec.matches({ title: artist.name, album: artist.name, artist: artist.name }),
    );
  });

  readonly searching = signal(false);
  readonly searchError = signal<string | null>(null);
  readonly results = signal<SearchResult3 | null>(null);

  get hasResults(): boolean {
    return !!this.results();
  }

  constructor() {
    const q = this.#route.snapshot.queryParamMap.get('q');
    if (q) {
      this.query.set(q);
      void this.search();
    }
    // Ctrl+A (the global hotkey already calls preventDefault, so the browser
    // never paints its text highlight): the song rows the results show.
    let lastSelectAll = this.#ui.selectAllRequest();
    effect(() => {
      const request = this.#ui.selectAllRequest();
      if (request === lastSelectAll) {
        return;
      }
      lastSelectAll = request;
      this.selectAll();
    });
    // Tracks follow the visible, capped album list, and only in that mode.
    effect(() => {
      if (this.mode() !== 'albumTracks') {
        return;
      }
      const ids = this.atAlbums()
        .slice(0, this.atCap)
        .map((album) => album.key);
      untracked(() => this.#ensureTracks(ids));
    });
    void this.#loadCovers();
    this.#api
      .getMusicFolders()
      .then((folders) => {
        this.folders.set(folders);
        if (this.selectedFolder() && !folders.some((f) => f.id === this.selectedFolder())) {
          this.setFolder('');
        }
      })
      .catch(() => this.folders.set([]));
  }

  /** Album grid in the shape the shared cover component expects. */
  readonly collectionAlbums = computed<CollectionAlbum[]>(() =>
    this.cards().map((card) => ({
      key: card.id,
      title: card.title,
      artist: card.artist ?? '',
      cover: card.cover ?? null,
    })),
  );

  /**
   * MusicBee caps "Album and Tracks" (same 60 as the local view): a huge
   * library would otherwise build an unbounded amount of DOM and requests.
   */
  readonly atCap = 60;
  /** Album artist picked in the rail ('' = all of them). */
  readonly atArtist = signal('');

  /** Right-click menu for an artist (server library mirrors the local one). */
  readonly artistMenu = signal<{ x: number; y: number; artist: string } | null>(null);

  openArtistMenu(x: number, y: number, artist: string): void {
    this.artistMenu.set({ x, y, artist });
  }

  closeArtistMenu(): void {
    this.artistMenu.set(null);
  }

  /** Songs of one artist (or all) that the panel already loaded. */
  #artistSongs(name: string): Song[] {
    return this.albumTrackAlbums()
      .filter((album) => name === '*' || album.artist === name)
      .flatMap((album) => this.#songs.get(album.key) ?? []);
  }

  artistPlay(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    const songs = menu ? this.#artistSongs(menu.artist) : [];
    if (songs.length) {
      this.#player.play(songs, 0, menu?.artist === '*' ? '' : (menu?.artist ?? ''), 'server');
    }
  }

  artistShuffle(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    const songs = menu ? [...this.#artistSongs(menu.artist)] : [];
    if (!songs.length) {
      return;
    }
    for (let i = songs.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [songs[i], songs[j]] = [songs[j], songs[i]];
    }
    this.#player.play(songs, 0, menu?.artist === '*' ? '' : (menu?.artist ?? ''), 'server');
  }

  artistPlayNext(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    const songs = menu ? this.#artistSongs(menu.artist) : [];
    for (const song of [...songs].reverse()) {
      this.#player.playNext(song);
    }
  }

  artistEnqueue(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    for (const song of menu ? this.#artistSongs(menu.artist) : []) {
      this.#player.enqueue(song);
    }
  }

  /** Albums that survive the rail, before the cap. */
  readonly atAlbums = computed(() => {
    const artist = this.atArtist();
    return artist
      ? this.filteredAlbums().filter((album) => album.artist === artist)
      : this.filteredAlbums();
  });
  readonly atTruncated = computed(() => this.atAlbums().length > this.atCap);

  /** Rail rows: one per album artist, with a cover borrowed from an album. */
  readonly atArtists = computed<RailArtist[]>(() => {
    const map = new Map<string, { name: string; albumCount: number; cover?: string | null }>();
    for (const album of this.filteredAlbums()) {
      const name = (album.artist || '').trim() || 'Unknown Artist';
      const entry = map.get(name) ?? { name, albumCount: 0, cover: album.cover ?? null };
      entry.albumCount += 1;
      entry.cover = entry.cover ?? album.cover ?? null;
      map.set(name, entry);
    }
    return [...map.values()].sort((a, b) => a.name.localeCompare(b.name));
  });

  /** Albums of the panel, with tracks as they arrive. */
  readonly albumTrackAlbums = computed<CollectionAlbum[]>(() =>
    this.atAlbums()
      .slice(0, this.atCap)
      .map((album) => {
        const tracks = this.#tracks().get(album.key);
        return {
          ...album,
          tracks,
          tracksLoading: !tracks && !this.#failed().has(album.key),
        };
      }),
  );

  /** Tracks already fetched, keyed by album id (also the render source). */
  readonly #tracks = signal<Map<string, CollectionTrack[]>>(new Map());
  /** Albums whose single `getAlbum` failed: no spinner and no retry loop. */
  readonly #failed = signal<Set<string>>(new Set());
  /** Playback payloads (the queue wants `Song`, the views want tracks). */
  readonly #songs = new Map<string, Song[]>();
  readonly #loadingIds = new Set<string>();
  #pending: string[] = [];
  #activeLoads = 0;

  playCollectionAlbum(album: CollectionAlbum): void {
    void this.playAlbum(album);
  }

  /** Track on air, so the shared blocks can highlight it. */
  readonly playingPath = computed(() => this.#player.current()?.song_id ?? '');

  selectArtist(name: string): void {
    this.atArtist.set(name);
  }

  setMode(mode: LibraryMode): void {
    this.mode.set(mode);
    localStorage.setItem('gm.libraryMode', mode);
    this.panelMenu.set(false);
  }

  /** Album list + one cover URL per album (the server only stores the id). */
  /**
   * Resolve one cover URL per album.
   *
   * This used to fire every `cover_art_url` at once and rewrite the whole card
   * list on each reply: with 500 albums that is 500 concurrent calls and
   * 500 re-renders of 500 cards (O(n²)), which is what made the server library
   * feel broken. Now the calls are capped at six in flight and the cards are
   * updated in batches.
   */
  async #loadCovers(): Promise<void> {
    if (this.#loadingCovers) {
      return;
    }
    this.#loadingCovers = true;
    try {
      const albums = await this.#api.listAlbums();
      const cards = albums.map((album) => ({ ...album }) as AlbumCard);
      this.cards.set(cards);

      const queue = cards.filter((card) => card.cover_art);
      const resolved: Array<{ id: string; url: string }> = [];
      let active = 0;

      const flush = (): void => {
        if (!resolved.length) {
          return;
        }
        const byId = new Map(resolved.splice(0).map((entry) => [entry.id, entry.url]));
        this.cards.update((list) =>
          list.map((item) => (byId.has(item.id) ? { ...item, cover: byId.get(item.id) } : item)),
        );
      };

      await new Promise<void>((resolve) => {
        const pump = (): void => {
          while (active < 6 && queue.length) {
            const card = queue.shift() as AlbumCard;
            active += 1;
            this.#api
              .coverUrl(card.cover_art as string)
              .then((url) => {
                resolved.push({ id: card.id, url });
                if (resolved.length >= 16) {
                  flush();
                }
              })
              .catch((err) => logOnce('library.cover-pump-failed', err))
              .finally(() => {
                active -= 1;
                if (queue.length === 0 && active === 0) {
                  flush();
                  resolve();
                } else {
                  pump();
                }
              });
          }
          if (queue.length === 0 && active === 0) {
            resolve();
          }
        };
        pump();
      });
    } catch {
      this.cards.set([]);
    } finally {
      this.#loadingCovers = false;
    }
  }

  setFolder(id: string): void {
    this.selectedFolder.set(id);
    localStorage.setItem('gm.musicFolder', id);
    this.artists.reload();
  }

  /** Deep search on the server (artists/albums/songs beyond the loaded grid). */
  async search(): Promise<void> {
    const q = this.query().trim();
    // Song ids are the selection keys: another search starts unmarked.
    this.#clearSelection();
    if (!q) {
      this.results.set(null);
      return;
    }
    this.searching.set(true);
    this.searchError.set(null);
    try {
      this.results.set(await this.#api.search(q, this.selectedFolder() || undefined));
    } catch (err) {
      this.searchError.set(String(err));
    } finally {
      this.searching.set(false);
    }
  }

  clear(): void {
    this.query.set('');
    this.results.set(null);
    this.searchError.set(null);
    this.#clearSelection();
  }

  openArtist(id: string): void {
    this.#router.navigate(['/artist', id]).catch(() => undefined);
  }

  openAlbum(id: string): void {
    this.#router.navigate(['/album', id]).catch(() => undefined);
  }

  /** Double click on a cover plays the whole album, like the local grid. */
  async playAlbum(album: CollectionAlbum): Promise<void> {
    const cached = this.#songs.get(album.key);
    if (cached) {
      if (cached.length) {
        this.#player.play(cached, 0, album.artist, 'server');
      }
      return;
    }
    if (this.opening()) {
      return;
    }
    this.opening.set(album.key);
    try {
      const full = await this.#api.getAlbum(album.key);
      const songs: Song[] = full.songs ?? [];
      this.#rememberSongs(album.key, songs);
      if (songs.length) {
        this.#player.play(songs, 0, full.artist ?? album.artist ?? '', 'server');
      }
    } catch {
      // A failed album load keeps the grid usable.
    } finally {
      this.opening.set(null);
    }
  }

  /** Right-click menu over server covers: the grid cards carry no songs, so
      every action resolves the album's songs on demand (cached after). */
  readonly albumMenu = signal<{ x: number; y: number; album: CollectionAlbum } | null>(null);

  openAlbumMenu(event: { album: CollectionAlbum; x: number; y: number }): void {
    this.albumMenu.set(event);
  }

  closeAlbumMenu(): void {
    this.albumMenu.set(null);
  }

  /** Outside click / Esc closes the popovers (the artist menu never had an
      outside-close: a stray menu stayed on screen until an action). */
  @HostListener('document:click')
  closeMenus(): void {
    // WebKit can dispatch a click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over.
    if (this.#ignoreNextClick) {
      this.#ignoreNextClick = false;
      return;
    }
    this.#closeAllMenus();
  }

  /** Escape cancels: the open menu first, the song selection after it. */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.songMenu() || this.artistMenu() || this.albumMenu()) {
      this.#closeAllMenus();
      return;
    }
    if (this.selected().size) {
      this.selected.set(new Set());
    }
  }

  #closeAllMenus(): void {
    this.closeArtistMenu();
    this.closeAlbumMenu();
    this.closeSongMenu();
  }

  /** Arrow keys walk the visible rows of the results or the artist list. */
  moveRow(event: Event, delta: number, rowSelector: string): void {
    focusSiblingRow(event, delta, rowSelector);
  }

  async #ensureSongs(album: CollectionAlbum): Promise<Song[]> {
    const cached = this.#songs.get(album.key);
    if (cached?.length) {
      return cached;
    }
    try {
      const full = await this.#api.getAlbum(album.key);
      const songs = full.songs ?? [];
      this.#rememberSongs(album.key, songs);
      return songs;
    } catch {
      return [];
    }
  }

  albumMenuPlay(): void {
    const album = this.albumMenu()?.album;
    this.closeAlbumMenu();
    if (album) {
      void this.playAlbum(album);
    }
  }

  async albumMenuShuffle(): Promise<void> {
    const album = this.albumMenu()?.album;
    this.closeAlbumMenu();
    const songs = album ? await this.#ensureSongs(album) : [];
    if (songs.length) {
      for (let i = songs.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [songs[i], songs[j]] = [songs[j], songs[i]];
      }
      this.#player.play(songs, 0, album?.artist ?? '', 'server');
    }
  }

  async albumMenuPlayNext(): Promise<void> {
    const album = this.albumMenu()?.album;
    this.closeAlbumMenu();
    const songs = album ? await this.#ensureSongs(album) : [];
    // "Play next" inserts after the current track: insert backwards to keep order.
    for (const song of [...songs].reverse()) {
      this.#player.playNext(song);
    }
  }

  async albumMenuEnqueue(): Promise<void> {
    const album = this.albumMenu()?.album;
    this.closeAlbumMenu();
    const songs = album ? await this.#ensureSongs(album) : [];
    for (const song of songs) {
      this.#player.enqueue(song);
    }
  }

  albumMenuOpen(): void {
    const album = this.albumMenu()?.album;
    this.closeAlbumMenu();
    if (album) {
      this.openAlbum(album.key);
    }
  }

  /** Queue a whole album, same semantics as the local view. */
  enqueueCollectionAlbum(album: CollectionAlbum): void {
    for (const song of this.#songs.get(album.key) ?? []) {
      this.#player.enqueue(song);
    }
  }

  /** Play one album track from its position inside that album. */
  playCollectionTrack(event: { album: CollectionAlbum; track: CollectionTrack }): void {
    const songs = this.#songs.get(event.album.key) ?? [];
    const index = songs.findIndex((song) => song.id === event.track.path);
    if (index >= 0) {
      this.#player.play(songs, index, event.album.artist, 'server');
    }
  }

  /**
   * Keep "Album and Tracks" fed. The album list has no tracks, so each album
   * needs its own `getAlbum`; requests are capped (never the whole list at
   * once), deduplicated and only started while that mode is showing.
   */
  #ensureTracks(ids: string[]): void {
    for (const id of ids) {
      if (
        this.#songs.has(id) ||
        this.#loadingIds.has(id) ||
        this.#failed().has(id) ||
        this.#pending.includes(id)
      ) {
        continue;
      }
      this.#pending.push(id);
    }
    this.#pump();
  }

  /** Four album loads in flight at most; the rest wait in `#pending`. */
  #pump(): void {
    while (this.#activeLoads < 4 && this.#pending.length) {
      const id = this.#pending.shift() as string;
      if (this.#songs.has(id) || this.#loadingIds.has(id)) {
        continue;
      }
      this.#loadingIds.add(id);
      this.#activeLoads += 1;
      void this.#api
        .getAlbum(id)
        .then((album) => this.#rememberSongs(id, album.songs ?? []))
        .catch(() => this.#failed.update((failed) => new Set(failed).add(id)))
        .finally(() => {
          this.#loadingIds.delete(id);
          this.#activeLoads -= 1;
          this.#pump();
        });
    }
  }

  #rememberSongs(id: string, songs: Song[]): void {
    this.#songs.set(id, songs);
    const tracks = songs.map(toCollectionTrack);
    this.#tracks.update((map) => new Map(map).set(id, tracks));
  }

  playSong(song: Song, album: Album): void {
    const songs = (album.songs ?? []) as Song[];
    const index = songs.findIndex((item) => item.id === song.id);
    this.#player.play(songs, Math.max(0, index), album.artist ?? '', 'server');
  }

  artistName(artist: Artist): string {
    return artist.name;
  }

  /**
   * Marked song ids of the search results (`song.id`: stable server identity,
   * never a row index). The gestures are the shared extended-selection
   * contract (`odd/tasks/server-album-selection.md` S2-S5); the range follows
   * the visible order, which is the order the server returned the songs in.
   */
  readonly selected = signal<Set<string>>(new Set());

  /** Anchor for Shift+click: the last row the user touched. */
  #anchor = '';

  /** Manual double click: WebKit does not always deliver `dblclick` on rows. */
  readonly #double = new DoubleClick();

  /** The song rows the results show, top to bottom. */
  readonly orderedSongs = computed<Song[]>(() => this.results()?.song ?? []);

  /** The marked songs in the order the results paint them. */
  readonly selectedSongs = computed(() => {
    const marked = this.selected();
    return this.orderedSongs().filter((song) => marked.has(song.id));
  });

  #clearSelection(): void {
    this.#anchor = '';
    if (this.selected().size) {
      this.selected.set(new Set());
    }
  }

  /**
   * Row gesture: click replaces the selection and leaves the anchor, Ctrl
   * toggles (and moves the anchor), Shift replaces with the `[anchor..row]`
   * range, Ctrl+Shift unions it, and a double click plays from that row.
   */
  onSongRowClick(event: MouseEvent, song: Song): void {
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
    if (this.#double.isDouble(song.id)) {
      this.selectOnly(song.id);
      this.playFromSong(song);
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

  /** Ctrl+A marks every song row the results show (the album and artist rows
      are navigation targets, not songs). */
  selectAll(): void {
    this.selected.set(new Set(this.orderedSongs().map((song) => song.id)));
  }

  /** Queues the result songs and starts at `song` (double click path). */
  playFromSong(song: Song): void {
    const songs = this.orderedSongs();
    const index = songs.findIndex((item) => item.id === song.id);
    if (index >= 0) {
      this.#player.play(songs, index, song.artist ?? '', 'server');
    }
  }

  /** Right-click menu over a song row of the results. */
  readonly songMenu = signal<{ x: number; y: number; song: Song } | null>(null);

  openSongMenu(event: MouseEvent, song: Song): void {
    event.preventDefault();
    // Context-menu contract: a row outside the selection is selected alone (the
    // rest drop); a selected row keeps the whole selection under the menu.
    if (!this.selected().has(song.id)) {
      this.selectOnly(song.id);
    }
    this.#ignoreNextClick = true;
    setTimeout(() => (this.#ignoreNextClick = false), 0);
    this.songMenu.set({ x: event.clientX, y: event.clientY, song });
  }

  #ignoreNextClick = false;

  closeSongMenu(): void {
    this.songMenu.set(null);
  }

  /** What the open menu acts on: the selection that holds the clicked row. */
  #menuSongs(): Song[] {
    const rows = this.selectedSongs();
    const clicked = this.songMenu()?.song;
    if (clicked && rows.some((song) => song.id === clicked.id)) {
      return rows;
    }
    return clicked ? [clicked] : [];
  }

  songMenuPlay(): void {
    const songs = this.#menuSongs();
    this.closeSongMenu();
    if (!songs.length) {
      return;
    }
    // One row is the list's own path: the results are the queue and playback
    // starts there. Several rows queue exactly the selection, in the order the
    // results show, starting at its first row.
    if (songs.length === 1) {
      this.playFromSong(songs[0]);
      return;
    }
    this.#player.play(songs, 0, songs[0].artist ?? '', 'server');
  }

  songMenuPlayNext(): void {
    const songs = this.#menuSongs();
    this.closeSongMenu();
    // Inserting right after the current track puts each song first, so the
    // selection goes in backwards to land in display order.
    for (const song of [...songs].reverse()) {
      this.#player.playNext(song);
    }
  }

  songMenuEnqueue(): void {
    const songs = this.#menuSongs();
    this.closeSongMenu();
    for (const song of songs) {
      this.#player.enqueue(song);
    }
  }
}
