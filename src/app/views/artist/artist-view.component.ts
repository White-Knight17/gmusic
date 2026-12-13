import { Component, HostListener, computed, effect, inject, input, signal, untracked } from '@angular/core';
import { Router } from '@angular/router';
import { Album, ServerApi, Song } from '../../api/subsonic';
import { PlayerService } from '../../api/player';
import { logOnce } from '../../api/diagnostics';
import { CollectionAlbum } from '../../ui/collection/models';
import { CoverGrid } from '../../ui/collection/cover-grid.component';
import { CtxClamp } from '../../ui/ctx-clamp';
import { Icon } from '../../ui/icon.component';
import { I18n } from '../../i18n/i18n.service';
import { UiState } from '../../ui/ui-state';

@Component({
  selector: 'app-artist-view',
  imports: [CoverGrid, CtxClamp, Icon],
  templateUrl: './artist-view.component.html',
  styleUrl: './artist-view.component.scss',
})
export class ArtistView {
  readonly i18n = inject(I18n);
  readonly #api = inject(ServerApi);
  readonly #ui = inject(UiState);
  readonly #router = inject(Router);

  /** Bound by withComponentInputBinding from the /artist/:id route. */
  readonly id = input.required<string>();

  readonly albums = signal<Album[]>([]);
  readonly loading = signal(false);
  readonly problem = signal<string | null>(null);

  /** cover id -> signed URL, filled as promises settle. */
  readonly covers = signal<Record<string, string>>({});

  /** Albums in the shape the shared cover grid expects. */
  readonly albumCards = computed<CollectionAlbum[]>(() =>
    this.albums().map((a) => ({
      key: a.id,
      title: a.title,
      artist: a.artist ?? '',
      cover: this.cover(a),
    })),
  );

  constructor() {
    // Ctrl+A marks every cover the grid shows (the global hotkey already
    // swallows the browser's text highlight).
    let lastSelectAll = this.#ui.selectAllRequest();
    effect(() => {
      const request = this.#ui.selectAllRequest();
      if (request === lastSelectAll) {
        return;
      }
      lastSelectAll = request;
      this.markedAlbums.set(this.albumCards());
    });
    effect(() => {
      const artistId = this.id();
      let alive = true;
      untracked(() => {
        this.albums.set([]);
        this.covers.set({});
        this.loading.set(true);
        this.problem.set(null);
        this.#api
          .getArtist(artistId)
          .then((list) => {
            if (!alive) {
              return;
            }
            this.albums.set(list);
            for (const album of list) {
              const coverId = album.cover_art;
              if (!coverId || this.covers()[coverId]) {
                continue;
              }
              this.#api
                .coverUrl(coverId)
                .then((url) => {
                  if (alive) {
                    this.covers.update((m) => ({ ...m, [coverId]: url }));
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
  }

  title(): string {
    return this.albums()[0]?.artist ?? 'Artist';
  }

  openAlbum(id: string): void {
    this.#router.navigate(['/album', id]).catch(() => undefined);
  }

  cover(album: Album): string | undefined {
    return album.cover_art ? this.covers()[album.cover_art] || undefined : undefined;
  }

  /** Double click plays the album: its songs are resolved on demand. */
  async playAlbum(album: CollectionAlbum): Promise<void> {
    const songs = await this.#ensureSongs(album);
    if (songs.length) {
      this.#player.play(songs, 0, album.artist ?? '', 'server');
    }
  }

  readonly #player = inject(PlayerService);

  /** Songs per album id, fetched lazily and cached for the menu. */
  readonly #songs = new Map<string, Song[]>();
  async #ensureSongs(album: CollectionAlbum): Promise<Song[]> {
    const cached = this.#songs.get(album.key);
    if (cached?.length) {
      return cached;
    }
    try {
      const full = await this.#api.getAlbum(album.key);
      const songs = full.songs ?? [];
      this.#songs.set(album.key, songs);
      return songs;
    } catch (err) {
      // A double click that plays nothing has to say why.
      logOnce('artist.album-songs-failed', err);
      this.problem.set(String(err));
      return [];
    }
  }

  /** Albums marked in the cover grid: the same contract the local Álbumes
   * grid uses — a plain click replaces the set, Ctrl toggles, and clicking
   * the only marked cover clears it. */
  readonly markedAlbums = signal<CollectionAlbum[]>([]);
  readonly markedAlbumKeys = computed(() => new Set(this.markedAlbums().map((a) => a.key)));

  markAlbum(album: CollectionAlbum, additive = false): void {
    const marked = this.markedAlbums();
    const exists = marked.some((item) => item.key === album.key);
    if (!additive) {
      this.markedAlbums.set(exists && marked.length === 1 ? [] : [album]);
      return;
    }
    this.markedAlbums.set(
      exists ? marked.filter((item) => item.key !== album.key) : [...marked, album],
    );
  }

  /** Anchor for Shift+click ranges: the last cover the user touched. */
  #anchor = '';

  /** The visible order: what the grid paints, top to bottom. */
  readonly #orderedKeys = computed(() => this.albumCards().map((a) => a.key));

  /** Plain click marks the cover; opening the album stays on its explicit
   * affordances (the title button and the info corner). Shift builds the
   * `[anchor..cover]` range over the painted order (Ctrl+Shift unions it),
   * the same contract the track lists use. */
  pickCover(event: { album: CollectionAlbum; additive: boolean; shift: boolean }): void {
    if (event.shift) {
      const keys = this.#orderedKeys();
      const to = keys.indexOf(event.album.key);
      if (to < 0) {
        return;
      }
      const from = keys.indexOf(this.#anchor);
      const range = keys.slice(from < 0 ? 0 : Math.min(from, to), from < 0 ? to : Math.max(from, to) + 1);
      const byKey = new Map(this.albumCards().map((a) => [a.key, a]));
      const marked = range.map((key) => byKey.get(key)).filter((a): a is CollectionAlbum => !!a);
      this.markedAlbums.set(
        event.additive ? [...this.markedAlbums(), ...marked.filter((m) => !this.markedAlbums().some((x) => x.key === m.key))] : marked,
      );
      return;
    }
    this.#anchor = event.album.key;
    this.markAlbum(event.album, event.additive);
  }

  /** Right-click menu over the artist's albums: the marked set when the
   * clicked cover belongs to it, that album alone otherwise. */
  readonly albumMenu = signal<{ x: number; y: number; albums: CollectionAlbum[]; clicked: CollectionAlbum } | null>(null);

  openAlbumMenu(event: { album: CollectionAlbum; x: number; y: number }): void {
    const marked = this.markedAlbums();
    const albums =
      marked.length > 1 && marked.some((item) => item.key === event.album.key) ? marked : [event.album];
    this.albumMenu.set({ x: event.x, y: event.y, albums, clicked: event.album });
  }

  closeAlbumMenu(): void {
    this.albumMenu.set(null);
  }

  /** Outside click closes the menu; Esc cancels it first and clears the
   * cover marks after it (the menu cancels first, the selection after it). */
  @HostListener('document:click')
  closeMenus(): void {
    this.closeAlbumMenu();
  }

  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.albumMenu()) {
      this.closeAlbumMenu();
      return;
    }
    this.markedAlbums.set([]);
  }

  /** Songs of every album the menu acts on, in the order the grid paints.
   * The menu is captured by the caller BEFORE any await: closing or replacing
   * it while the songs load must not change what playback acts on. */
  async #menuSongs(menu: { albums: CollectionAlbum[] }): Promise<Song[]> {
    const songs: Song[] = [];
    for (const album of menu.albums) {
      songs.push(...(await this.#ensureSongs(album)));
    }
    return songs;
  }

  async albumMenuPlay(): Promise<void> {
    const menu = this.albumMenu();
    const songs = menu ? await this.#menuSongs(menu) : [];
    this.closeAlbumMenu();
    if (songs.length && menu) {
      this.#player.play(songs, 0, menu.clicked.artist ?? '', 'server');
    }
  }

  async albumMenuShuffle(): Promise<void> {
    const menu = this.albumMenu();
    const songs = menu ? await this.#menuSongs(menu) : [];
    this.closeAlbumMenu();
    for (let i = songs.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [songs[i], songs[j]] = [songs[j], songs[i]];
    }
    if (songs.length && menu) {
      this.#player.play(songs, 0, menu.clicked.artist ?? '', 'server');
    }
  }

  async albumMenuPlayNext(): Promise<void> {
    const menu = this.albumMenu();
    const songs = menu ? await this.#menuSongs(menu) : [];
    this.closeAlbumMenu();
    // "Play next" inserts after the current track: insert backwards to keep order.
    for (const song of [...songs].reverse()) {
      this.#player.playNext(song);
    }
  }

  async albumMenuEnqueue(): Promise<void> {
    const menu = this.albumMenu();
    const songs = menu ? await this.#menuSongs(menu) : [];
    this.closeAlbumMenu();
    for (const song of songs) {
      this.#player.enqueue(song);
    }
  }

  albumMenuOpen(): void {
    // Opening is one album at a time: a set has no single destination.
    const album = this.albumMenu()?.clicked;
    this.closeAlbumMenu();
    if (album) {
      this.openAlbum(album.key);
    }
  }
}
