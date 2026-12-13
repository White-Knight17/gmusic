import {
  Component,
  ElementRef,
  HostListener,
  computed,
  effect,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, Router } from '@angular/router';
import { map } from 'rxjs';
import { listen } from '@tauri-apps/api/event';
import { invoke } from '@tauri-apps/api/core';
import {
  LocalApi,
  LocalFilesApi,
  LocalPlaylistsApi,
  LocalTrack,
  LocalTrackRef,
  TagEditorApi,
  TagItemPair,
  TagPatchDto,
} from '../../api/local';
import { TagFields, TAG_FIELD_KEYS, TAG_SORT_KEYS } from '../../api/tag-fields';
import { readSyncTemplate } from '../../api/sync-settings';
import type { TagField, TagSortField } from '../../api/tag-fields';
import { PlayerService } from '../../api/player';
import { I18n } from '../../i18n/i18n.service';
import { formatLongTime, formatTime } from '../../ui/format';
import { DoubleClick, focusSiblingRow } from '../../ui/list-nav';
import { TabState } from '../../ui/tab-state';
import { CtxClamp } from '../../ui/ctx-clamp';
import { TrackMenu, type TrackMenuExtra } from '../../ui/track-menu.component';
import { Icon } from '../../ui/icon.component';
import { AlbumTracksPanel } from '../../ui/collection/album-tracks-panel.component';
import type { ArtistRailGesture, RailArtist } from '../../ui/collection/artist-rail.component';
import { CollectionHeader } from '../../ui/collection/collection-header.component';
import { CoverGrid } from '../../ui/collection/cover-grid.component';
import {
  PlaylistPickerComponent,
  type PickerPlaylist,
} from '../../ui/playlist-picker.component';
import { discGroups, averageRating, filterNarrows, trackRowView, type CollectionAlbum, type CollectionTrack, type TrackRowState } from '../../ui/collection/models';
import { CoverStore, THUMB_PX_SMALL } from '../../ui/collection/cover-store';
import { mergePage } from '../../ui/collection/page-merge';
import {
  TrackTable,
  type TrackColumnFilters,
  type TrackRow,
  type TrackSortKey,
  type TrackTableConfig,
} from '../../ui/collection/track-table.component';
import { UiState } from '../../ui/ui-state';
import { expandGenre, groupingLabel, loadGroups, matchesHierarchy, type GenreGroups } from '../../api/tag-hierarchy';
import { open } from '@tauri-apps/plugin-dialog';
import { parseFilter, splitFilter, type FilterFields } from '../../api/filter';
import { compareByKey, sortKey } from '../../api/sort-key';
import { LocalLibrary } from '../../api/local-library';
import { LocalFavoritesApi } from '../../api/favorites';

/** Single source for the sortable keys: the table component owns the type. */
type SortKey = TrackSortKey;

/**
 * A row of the dialog's Etiquetas tab: one raw tag item of the file, or a pair
 * the user is adding. An existing item's name is the tag's own (`MOOD`) and is
 * shown as text — renaming is a delete plus an add, so the engine always knows
 * which item is being removed.
 */
interface TagItemRow extends TagItemPair {
  /** A pair being added: its name is typed; the file's items have fixed names. */
  fresh: boolean;
}

/** Per-file answer of the converter (`converter::Converted`). */
interface ConvertedFile {
  input: string;
  output: string | null;
  error: string | null;
}

/** One planned copy (`device_sync::SyncOp`). */
interface SyncCopy {
  from: string;
  to: string;
  bytes: number;
}

/** What the device sync would copy (`device_sync::SyncPlan`). */
interface SyncPlanDto {
  copies: SyncCopy[];
  skipped: number;
  total_bytes: number;
}

const EMPTY_COL_FILTERS = {
  title: '',
  artist: '',
  album: '',
  genre: '',
  year: '',
  rating: '',
};

type ViewMode = 'list' | 'artists' | 'albumTracks';

/**
 * The rating pane's rows: nothing (Todas), the configured threshold and up,
 * exactly five stars, or the unrated tracks. The value is the pane's state, the
 * filter it means is built by `#ratingTerm`.
 */
type BrowserRating = '' | 'top' | '5' | '0';

/**
 * The identity of the album a track belongs to: the only thing the grouping
 * needs from the track itself. Measured once per library (see `#albumOf`) so a
 * filter keystroke or a cover sort never derives it again.
 */
interface AlbumIdentity {
  key: string;
  album: string;
  artist: string;
}

/**
 * One album of the Album and Tracks panel.
 *
 * The shape the shared panel and blocks consume: `year`, `genre` and `path` are
 * the first values of the *matched* tracks, so they are part of the group and
 * not of the track → album index.
 */
interface AlbumGroup extends AlbumIdentity {
  path: string;
  year: number | null;
  genre: string | null;
  tracks: LocalTrack[];
}

/** The album a track belongs to, from its own tags. */
function albumIdentity(track: LocalTrack): AlbumIdentity {
  const artist = (track.album_artist || track.artist || 'Unknown Artist').trim();
  const album = (track.album || 'Unknown Album').trim();
  return { key: `${artist}||${album}`, album, artist };
}

/** Disc → track → title: MusicBee's running order inside an album. */
function byAlbumOrder(a: LocalTrack, b: LocalTrack): number {
  const discCmp = (a.disc ?? 1) - (b.disc ?? 1);
  if (discCmp !== 0) {
    return discCmp;
  }
  const trackCmp = (a.track ?? 0) - (b.track ?? 0);
  if (trackCmp !== 0) {
    return trackCmp;
  }
  return a.title.localeCompare(b.title);
}

/** Named views: the whole list configuration, saved and reapplied. */
interface SavedView {
  name: string;
  filter: string;
  sortKey: SortKey;
  sortAsc: boolean;
  groupBy: 'none' | 'artist' | 'album' | 'genre' | 'letter';
  viewMode: ViewMode;
  density: 'compact' | 'comfortable';
  showFile: boolean;
  showYear: boolean;
  showGenre: boolean;
  colFilters: {
    title: string;
    artist: string;
    album: string;
    genre: string;
    year: string;
    rating: string;
  };
  browser: boolean;
  browserGenre: string;
  browserArtist: string;
  browserAlbum: string;
  browserYear: string;
  browserRating: BrowserRating;
}

@Component({
  selector: 'app-local-view',
  imports: [Icon, AlbumTracksPanel, CollectionHeader, CoverGrid, PlaylistPickerComponent, TrackTable, CtxClamp, TrackMenu],
  templateUrl: './local-view.component.html',
  styleUrl: './local-view.component.scss',
})
export class LocalView {
  readonly #api = inject(LocalApi);
  readonly #tags = inject(TagEditorApi);
  readonly #playlists = inject(LocalPlaylistsApi);
  readonly #files = inject(LocalFilesApi);
  readonly #player = inject(PlayerService);
  readonly #route = inject(ActivatedRoute);
  readonly #router = inject(Router);
  readonly #library = inject(LocalLibrary);
  readonly #favorites = inject(LocalFavoritesApi);
  /** Public alias so the template can show the scan banner. */
  readonly library = this.#library;
  readonly #ui = inject(UiState);
  readonly #tabState = inject(TabState);
  readonly i18n = inject(I18n);

  /**
   * This component serves two tabs (`/local` and any `/view/<name>` opened as
   * its own tab). The identity keys the per-tab memory: a saved view keeps its
   * own filter instead of inheriting the flat library's search.
   */
  readonly tabKey =
    this.#route.snapshot.paramMap.get('name') !== null
      ? `view:${this.#route.snapshot.paramMap.get('name')}`
      : 'local';

  /** Save-current-filter-as-smart-playlist UI (multi-rule builder). */
  readonly smartName = signal('');
  readonly smartSaved = signal(false);
  readonly draftRules = signal<{ field: string; op: string; value: string }[]>([]);
  /** Non-null while editing an existing smart playlist (update instead of save). */
  readonly editingSmartId = signal<string | null>(null);

  /** Duplicate report (same title+artist groups), read-only. */
  /** Library state lives in LocalLibrary; aliased so the template is unchanged. */
  readonly stats = this.#library.stats;

  /**
   * Artwork, owned by a single store: each surface asks for the cover of the
   * album it is about to paint, so "rendered" and "requested" can never drift
   * apart (that drift already produced two bugs: the rail and the grid).
   */
  readonly #covers = new CoverStore(
    (command, args) => invoke(command, args),
    () => localStorage.getItem('gm.autoCovers') !== '0',
  );

  /** Manual online lookup is in flight for this album. */
  readonly fetchingCover = signal<string | null>(null);

  /** Artwork of a row's album (may still be loading). */
  art(track: LocalTrack): string | null {
    return this.#covers.cover((track.album ?? '').trim() || 'Unknown', track.path, track.album_artist || track.artist || '');
  }

  /**
   * Where each album's artwork can be read from (one file of it), memoised:
   * the resolver below runs on every paint of every card, so it must not walk
   * the album groups again. Depends on the library, never on artwork.
   */
  readonly #albumSources = computed(() => {
    const map = new Map<string, { path: string; artist: string }>();
    for (const entry of this.albumGroups()) {
      if (!map.has(entry.album)) {
        map.set(entry.album, { path: entry.path, artist: entry.artist });
      }
    }
    return map;
  });

  /** One representative album per artist, for the rail and the artist list. */
  readonly #artistSources = computed(() => {
    const map = new Map<string, { album: string; path: string }>();
    for (const entry of this.albumGroups()) {
      if (!map.has(entry.artist)) {
        map.set(entry.artist, { album: entry.album, path: entry.path });
      }
    }
    return map;
  });

  /**
   * Artwork resolver handed to the shared panels (grid, blocks, album header).
   *
   * The template calls it per node, so that binding subscribes to one album's
   * signal in the store: a cover arriving repaints that card. Resolving the
   * cover inside the album model instead made every arrival rebuild the whole
   * list — the repaint that pegged the software rasterizer.
   */
  readonly albumCover = (album: CollectionAlbum): string | null =>
    this.coverOfAlbum(album.title, THUMB_PX_SMALL);

  /** Same contract for the artist rail and the artist list rows. */
  readonly artistCover = (name: string): string | null => {
    const source = this.#artistSources().get(name);
    return source ? this.#covers.cover(source.album, source.path, name, THUMB_PX_SMALL) : null;
  };

  /** User-initiated lookup (MusicBrainz + Cover Art Archive); cache only. */
  async fetchCover(header: string, rows: LocalTrack[]): Promise<string | null> {
    const artist = rows[0]?.artist ?? '';
    if (!artist || this.fetchingCover()) {
      return null;
    }
    this.fetchingCover.set(header);
    this.problem.set(null);
    try {
      const uri = await (invoke('download_cover', { artist, album: header }) as Promise<
        string | null
      >);
      this.#covers.remember(header, uri);
      // Returned so the same lookup can feed the "write it into the files"
      // action: one client, one cache, two outcomes.
      return uri;
    } catch (err) {
      this.problem.set(String(err));
      return null;
    } finally {
      this.fetchingCover.set(null);
    }
  }

  /** Album whose cover is being written into its files (disables the action). */
  readonly writingCover = signal<string | null>(null);

  /** Inline answer of the last cover write: what really happened, per file. */
  readonly coverNote = signal<{ text: string; failed: string[] } | null>(null);

  /** Embedded-artwork answers, one per album key (each album is asked once). */
  readonly #embeddedCover = signal<Record<string, boolean>>({});
  readonly #embeddedAsked = new Set<string>();

  /**
   * True only when this album's files carry no embedded artwork, so the
   * "write the cover into the files" action is offered exactly where it has
   * something to do. While the answer is unknown the album counts as "has
   * artwork": the action is never offered on a guess.
   */
  hasEmbeddedCover(album: CollectionAlbum): boolean {
    const known = this.#embeddedCover()[album.key];
    if (known !== undefined) {
      return known;
    }
    const path = (album.tracks?.[0] as LocalTrack | undefined)?.path;
    if (path && !this.#embeddedAsked.has(album.key)) {
      this.#embeddedAsked.add(album.key);
      // The same embedded-artwork read the display path already asks for
      // (`local_cover`, answered from the Rust cache): no second lookup.
      void (invoke('local_cover', { path, size: THUMB_PX_SMALL }) as Promise<string | null>)
        .then((uri) => this.#embeddedCover.update((map) => ({ ...map, [album.key]: !!uri })))
        .catch(() => undefined);
    }
    return true;
  }

  /**
   * Write this album's artwork into its files (user-initiated, never automatic).
   *
   * Order matters: the cover is looked up with the helper the display path
   * already uses, so "no cover found" is reported instead of asking to confirm
   * a no-op; the number of files to be modified is then disclosed in the
   * confirmation; only after that is the Rust command called and its per-file
   * summary reported inline.
   */
  async writeAlbumCover(album: CollectionAlbum): Promise<void> {
    const rows = (album.tracks ?? []) as LocalTrack[];
    if (!rows.length || this.writingCover()) {
      return;
    }
    // Busy from the first step: a second click must not start a second lookup
    // (and must never turn into a "no cover found" report).
    this.writingCover.set(album.key);
    this.coverNote.set(null);
    try {
      const image = await this.fetchCover(album.title, rows);
      if (!image) {
        this.coverNote.set({
          text: this.i18n.t('cover.writeNoCover', { album: album.title }),
          failed: [],
        });
        return;
      }
      const proceed = window.confirm(
        this.i18n.t('cover.writeConfirm', { count: rows.length, album: album.title }),
      );
      if (!proceed) {
        return;
      }
      const summary = await this.#tags.writeAlbumCover(
        rows.map((row) => row.path),
        image,
      );
      this.coverNote.set({
        text: this.i18n.t('cover.writeSummary', {
          album: album.title,
          written: summary.written,
          skipped: summary.skipped,
          failed: summary.failed.length,
        }),
        failed: summary.failed,
      });
      // Written means written: the action has nothing left to do for it.
      if (summary.written > 0) {
        this.#embeddedCover.update((map) => ({ ...map, [album.key]: true }));
      }
    } catch (err) {
      this.coverNote.set({ text: String(err), failed: [] });
    } finally {
      this.writingCover.set(null);
    }
  }

  readonly savedViews = signal<SavedView[]>(this.#loadViews());
  readonly activeView = signal('');

  #loadViews(): SavedView[] {
    try {
      return JSON.parse(localStorage.getItem('gm.views') ?? '[]') as SavedView[];
    } catch {
      return [];
    }
  }

  saveView(): void {
    const name = window.prompt(this.i18n.t('views.name'));
    if (!name?.trim()) {
      return;
    }
    const view: SavedView = {
      name: name.trim(),
      filter: this.filter(),
      sortKey: this.sortKey(),
      sortAsc: this.sortAsc(),
      groupBy: this.groupBy(),
      viewMode: this.viewMode(),
      density: this.density(),
      showFile: this.showFile(),
      showYear: this.showYear(),
      showGenre: this.showGenre(),
      colFilters: this.colFilters(),
      browser: this.browser(),
      browserGenre: this.browserGenre(),
      browserArtist: this.browserArtist(),
      browserAlbum: this.browserAlbum(),
      browserYear: this.browserYear(),
      browserRating: this.browserRating(),
    };
    const views = [...this.savedViews().filter((v) => v.name !== view.name), view];
    this.savedViews.set(views);
    this.activeView.set(view.name);
    localStorage.setItem('gm.views', JSON.stringify(views));
  }

  applyView(name: string): void {
    const view = this.savedViews().find((v) => v.name === name);
    this.activeView.set(name);
    if (!view) {
      return;
    }
    this.setFilter(view.filter);
    this.sortKey.set(view.sortKey);
    this.sortAsc.set(view.sortAsc);
    this.setGroupBy(view.groupBy);
    this.setViewMode(view.viewMode);
    this.setDensity(view.density);
    this.showFile.set(view.showFile);
    this.showYear.set(view.showYear);
    this.showGenre.set(view.showGenre);
    this.colFilters.set({ ...EMPTY_COL_FILTERS, ...view.colFilters });
    this.browser.set(view.browser);
    this.browserGenre.set(view.browserGenre);
    this.browserArtist.set(view.browserArtist);
    this.browserAlbum.set(view.browserAlbum);
    this.browserYear.set(view.browserYear ?? '');
    this.browserRating.set(view.browserRating ?? '');
  }

  deleteView(): void {
    const name = this.activeView();
    if (!name) {
      return;
    }
    const views = this.savedViews().filter((v) => v.name !== name);
    this.savedViews.set(views);
    this.activeView.set('');
    localStorage.setItem('gm.views', JSON.stringify(views));
  }

  /** A-Z jump strip, built from the current sort field. */
  readonly jumpKeys = computed(() => {
    const keys = new Set<string>();
    for (const group of this.grouped()) {
      for (const track of group.rows) {
        keys.add(this.#jumpLetterFor(track));
      }
    }
    return [...keys].sort((a, b) => (a === '#' ? 1 : b === '#' ? -1 : a.localeCompare(b)));
  });

  #jumpLetterFor(track: LocalTrack): string {
    const key = this.sortKey() === 'artist' ? track.artist : track.title;
    const raw = (key ?? '').trim();
    if (!raw) {
      return '#';
    }
    const letter = raw
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .charAt(0)
      .toUpperCase();
    return /[A-Z]/.test(letter) ? letter : '#';
  }

  jumpLetter(track: LocalTrack): string {
    return this.#jumpLetterFor(track);
  }

  jumpTo(letter: string): void {
    this.table()?.jumpTo(letter, (track) => this.jumpLetter(track));
  }

  /**
   * The row the in-memory matcher sees for one track.
   *
   * `rating:` cannot read the stars from the track: they live in their own
   * store, never in the tags, so they have to be handed in — and only here, so
   * no caller can forget and disagree with the SQL path.
   */
  #filterFields(track: LocalTrack): FilterFields {
    return { ...track, extra: track.path, rating: this.ratings()[track.path] ?? 0 };
  }

  /**
   * Everything an in-memory filter result is computed from.
   *
   * Single job: be the freshness token of `#filterRows`. A cached row list is
   * only served while this computed returns the same object, so a rescanned
   * library or an edited ★ map invalidates the whole cache with no hook of its
   * own. The ★ map belongs here because `#filterFields` hands the stars to the
   * `rating:` rule — the walk this replaces read it for every track anyway.
   */
  readonly #filterInputs = computed(() => ({ tracks: this.tracks(), ratings: this.ratings() }));

  /**
   * Rows already selected by a filter text, per text.
   *
   * The single writer is `#rowsMatching`: it drops every entry built from a
   * different `#filterInputs` object before serving anything, and an entry only
   * ever serves as the *candidate set* of a text it is a narrowing of. So a
   * stale entry can never answer a question it was not computed for.
   */
  #filterRows = new Map<string, { inputs: object; rows: LocalTrack[] }>();

  /** How many texts the chain remembers: one per keystroke, oldest dropped. */
  readonly #filterRowsCap = 24;

  /**
   * The rows a filter text matches — the one place the library is walked.
   *
   * Read-only for the callers: the result can be the library array itself or a
   * cached list, so sorting it in place is a compile error rather than a
   * corrupted library. Two things hang off this: the flat list (`sorted`) and
   * the album grouping, which used to filter the same rows twice per keystroke.
   * And a keystroke narrows the previous result instead of re-reading the
   * library: typing on from `genre:rock` only tests the rows that term already
   * left, because `filterNarrows` proves the new text cannot match anything
   * else.
   */
  #rowsMatching(text: string): readonly LocalTrack[] {
    const inputs = this.#filterInputs();
    for (const [key, entry] of this.#filterRows) {
      if (entry.inputs !== inputs) {
        this.#filterRows.delete(key);
      }
    }
    const cached = this.#filterRows.get(text);
    if (cached) {
      return cached.rows;
    }
    const matcher = parseFilter(text);
    let rows: LocalTrack[];
    if (!matcher.active) {
      // No term: every row matches. Answered with the library itself (read-only
      // for the callers, which copy before sorting), so an empty box costs
      // nothing.
      rows = this.tracks();
    } else {
      let parentRows: readonly LocalTrack[] | null = null;
      let parentLength = -1;
      for (const [key, entry] of this.#filterRows) {
        if (key.length > parentLength && key.length <= text.length && filterNarrows(key, text)) {
          parentRows = entry.rows;
          parentLength = key.length;
        }
      }
      const candidates = parentRows ?? this.tracks();
      rows = candidates.filter((track) => matcher.matches(this.#filterFields(track)));
    }
    this.#filterRows.set(text, { inputs, rows });
    if (this.#filterRows.size > this.#filterRowsCap) {
      // The oldest entry is the widest one (the chain narrows as text grows),
      // so dropping it costs the least and keeps the memory bounded.
      const oldest = this.#filterRows.keys().next().value;
      if (oldest !== undefined && oldest !== text) {
        this.#filterRows.delete(oldest);
      }
    }
    return rows;
  }

  /**
   * MusicBee "Album and Tracks": the album artist list on the left and, on the
   * right, every album of the selection as a block — header (art, name, artist,
   * year) followed by its tracks in two columns. There is no disc subdivision:
   * MusicBee prints one running order per album.
   */
  /** Selected album artists use stable names, independent of rail row positions. */
  readonly selectedArtists = signal<ReadonlySet<string>>(new Set<string>());
  readonly #artistAnchor = signal<string | null>(null);
  readonly focusedArtist = signal('');
  /** Keep the shared panel's single-select input meaningful for server mode. */
  readonly atArtist = computed(() => {
    const selected = [...this.selectedArtists()];
    return selected.length === 1 ? selected[0] : '';
  });

  /**
   * Rail rows come from the *filtered* album groups: an artist with no
   * matching music must not be offered, or choosing it would empty the panel.
   *
   * No cover here on purpose: the rows are a model, and a cover arriving must
   * not rebuild it. The rail asks `artistCover()` for the one row it paints.
   */
  readonly atArtists = computed<RailArtist[]>(() => this.#albumBuckets().artists);

  /**
   * The album each track belongs to, measured once per library.
   *
   * This is the track → album index: `albumGroups` reads it instead of deriving
   * artist, album and key from every track on every filter keystroke, and a
   * change that only reorders or regroups never comes near it. Keyed by the
   * track object, so a library read answered from a stale path is impossible.
   *
   * Single writer: this computed. Its only input is `tracks()`.
   */
  readonly #albumOf = computed(() => {
    const index = new WeakMap<LocalTrack, AlbumIdentity>();
    for (const track of this.tracks()) {
      index.set(track, albumIdentity(track));
    }
    return index;
  });

  /**
   * The album buckets of the rows the current filter matches, plus the artist
   * counts measured in the same pass.
   *
   * This is the O(rows) half of the grouping — and only that half: the ordering
   * the user picks (album, artist or year) happens in `albumGroups`, over the
   * buckets it returns, so a cover sort never rebuilds a bucket nor reads a
   * track. Inputs: the filter text and the library/★ map through
   * `#rowsMatching`. The rail selection is not an input (it narrows in
   * `atAlbums`), and neither is `coverSort`.
   */
  readonly #albumBuckets = computed<{ groups: AlbumGroup[]; artists: RailArtist[] }>(() => {
    const index = this.#albumOf();
    const buckets = new Map<string, AlbumGroup>();
    const artistCounts = new Map<string, number>();
    for (const track of this.#rowsMatching(this.filter())) {
      const identity = index.get(track) ?? albumIdentity(track);
      const bucket = buckets.get(identity.key);
      if (bucket) {
        bucket.tracks.push(track);
        if (bucket.year == null && track.year != null) {
          bucket.year = track.year;
        }
        if (!bucket.genre && track.genre) {
          bucket.genre = track.genre;
        }
        continue;
      }
      buckets.set(identity.key, {
        key: identity.key,
        album: identity.album,
        artist: identity.artist,
        path: track.path,
        year: track.year ?? null,
        genre: track.genre ?? null,
        tracks: [track],
      });
      artistCounts.set(identity.artist, (artistCounts.get(identity.artist) ?? 0) + 1);
    }
    for (const bucket of buckets.values()) {
      bucket.tracks.sort(byAlbumOrder);
    }
    return {
      groups: [...buckets.values()],
      artists: [...artistCounts.entries()]
        .map(([name, albumCount]) => ({ name, albumCount }))
        .sort((a, b) => a.name.localeCompare(b.name)),
    };
  });

  /**
   * All album groups, already narrowed by the search box (the count in the
   * filter note and the panel used to disagree), before the Album Artist rail.
   */
  readonly albumGroups = computed<AlbumGroup[]>(() => {
    const groups = this.#albumBuckets().groups;
    const sort = this.coverSort();
    // Ordering only: the buckets and their track lists are shared, so choosing
    // a cover sort re-orders an array of albums and touches no track.
    return [...groups].sort((a, b) => {
      // MusicBee's cover sorts: "Sort Album Artist" / "Sort Album" / year.
      if (sort === 'artist') {
        return compareByKey(a.artist, b.artist) || compareByKey(a.album, b.album);
      }
      if (sort === 'year') {
        return (a.year ?? 0) - (b.year ?? 0) || compareByKey(a.album, b.album);
      }
      return compareByKey(a.album, b.album);
    });
  });

  /** Album and Tracks panel: the rail narrows the same groups. */
  readonly atAlbums = computed(() => {
    const selected = this.selectedArtists();
    const all = this.albumGroups();
    return selected.size ? all.filter((album) => selected.has(album.artist)) : all;
  });

  /** Rendering guard: "All artists" on a huge library would build too much DOM. */
  readonly atCap = 60;
  readonly atVisibleAlbums = computed(() => this.atAlbums().slice(0, this.atCap));
  readonly atTruncated = computed(() => this.atAlbums().length > this.atCap);

  /**
   * Two balanced columns per album, like MusicBee's panel. A multi-disc album
   * keeps one grid per disc (each with its own "Disc N" header); single-disc
   * albums show a single grid with no heading.
   */
  atDiscGroups(album: { tracks: LocalTrack[] }): {
    disc: number;
    multi: boolean;
    left: LocalTrack[];
    right: LocalTrack[];
  }[] {
    const discs = new Map<number, LocalTrack[]>();
    for (const track of album.tracks) {
      const disc = track.disc ?? 1;
      const list = discs.get(disc) ?? [];
      list.push(track);
      discs.set(disc, list);
    }
    const multi = discs.size > 1;
    return [...discs.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([disc, list]) => {
        const half = Math.ceil(list.length / 2);
        return { disc, multi, left: list.slice(0, half), right: list.slice(half) };
      });
  }

  albumDuration(album: { tracks: LocalTrack[] }): number {
    return album.tracks.reduce((sum, track) => sum + track.duration, 0);
  }

  /** Plain click on All Artists clears; plain artist click replaces selection. */
  selectArtist(name: string): void {
    if (!name) {
      this.selectedArtists.set(new Set());
      this.#artistAnchor.set(null);
      this.focusedArtist.set('');
      return;
    }
    this.selectedArtists.set(new Set([name]));
    this.#artistAnchor.set(name);
    this.focusedArtist.set(name);
  }

  /**
   * ArtistRail is presentational: all selection semantics live here, like track
   * rows. Ctrl toggles, Shift replaces from the stable-name anchor, Ctrl+Shift
   * adds a range, Ctrl+arrow moves focus only, and Escape clears (selection skill).
   */
  onArtistGesture(gesture: ArtistRailGesture): void {
    if (gesture.clear) {
      this.selectArtist('');
      return;
    }
    if (!gesture.name) {
      return;
    }
    this.focusedArtist.set(gesture.name);
    if (gesture.focusOnly) {
      return;
    }
    const current = new Set(this.selectedArtists());
    if (gesture.shift) {
      const names = this.atArtists().map((artist) => artist.name);
      const anchor = this.#artistAnchor() ?? names[0] ?? gesture.name;
      const from = names.indexOf(anchor);
      const to = names.indexOf(gesture.name);
      if (from < 0 || to < 0) {
        this.selectedArtists.set(gesture.ctrl ? new Set([...current, gesture.name]) : new Set([gesture.name]));
        if (!this.#artistAnchor()) {
          this.#artistAnchor.set(gesture.name);
        }
        return;
      }
      const range = names.slice(Math.min(from, to), Math.max(from, to) + 1);
      this.selectedArtists.set(gesture.ctrl ? new Set([...current, ...range]) : new Set(range));
      if (!this.#artistAnchor()) {
        this.#artistAnchor.set(anchor);
      }
      return;
    }
    if (gesture.ctrl) {
      if (current.has(gesture.name)) {
        current.delete(gesture.name);
      } else {
        current.add(gesture.name);
      }
      this.selectedArtists.set(current);
    } else {
      this.selectedArtists.set(new Set([gesture.name]));
    }
    // Ctrl-click fixes the range anchor too, as in the canonical contract.
    this.#artistAnchor.set(gesture.name);
  }

  /** Queue every album of the selected local artists, then start that queue. */
  playSelectedArtistAlbums(): void {
    if (!this.selectedArtists().size) {
      return;
    }
    const tracks = this.atAlbums().flatMap((album) => album.tracks);
    if (tracks.length) {
      this.#playList(tracks, 0);
    }
  }

  /** A file of the album, for surfaces that only know its name. */
  #albumSource(album: string): { path: string; artist: string } | null {
    return this.#albumSources().get(album) ?? null;
  }

  coverOfAlbum(name: string, size?: number): string | null {
    const source = this.#albumSource(name);
    return this.#covers.cover(name, source?.path, source?.artist, size);
  }

  /**
   * Everything the table needs to paint, minus the rows themselves.
   *
   * No per-row state here: `tableRows` resolves every painted field of the
   * page, so a ★ or a selection change no longer invalidates the config — and
   * with it the column reads of every cell.
   */
  readonly tableConfig = computed<TrackTableConfig>(() => ({
    columns: {
      art: this.showArt(),
      file: this.showFile(),
      year: this.showYear(),
      genre: this.showGenre(),
      filters: this.showFilters(),
    },
    density: this.density(),
    sortKey: this.sortKey(),
    sortAsc: this.sortAsc(),
    colFilters: this.colFilters(),
  }));

  readonly table = viewChild(TrackTable);

  /** Path of the track on air, so the shared blocks can highlight it. */
  readonly playingPath = computed(() => this.#player.current()?.song_id ?? '');

  /** Same albums, shaped for the shared presentation components. */
  readonly collectionAlbums = computed<CollectionAlbum[]>(() =>
    this.atVisibleAlbums().map((album) => ({
      key: album.key,
      title: album.album,
      artist: album.artist,
      year: album.year,
      genre: album.genre,
      tracks: album.tracks,
      // Ratings are keyed by file path and live app-side: the album carries
      // its tracks, the average is measured here so no template computes it.
      rating: averageRating(album.tracks, this.ratings()),
    })),
  );

  playCollectionAlbum(album: CollectionAlbum): void {
    const tracks = (album.tracks ?? []) as LocalTrack[];
    if (tracks.length) {
      this.#playList(tracks, 0);
    }
  }

  enqueueCollectionAlbum(album: CollectionAlbum): void {
    for (const track of (album.tracks ?? []) as LocalTrack[]) {
      this.#player.enqueue(this.#asSong(track));
    }
  }

  playCollectionTrack(event: { album: CollectionAlbum; track: { path: string } }): void {
    const tracks = (event.album.tracks ?? []) as LocalTrack[];
    const index = tracks.findIndex((item) => item.path === event.track.path);
    if (index >= 0) {
      this.#playList(tracks, index);
    }
  }

  /** First album label of an artist, used for its thumbnail. */
  /** MusicBee-style column browser (genre → artist → album). */
  readonly browser = signal((localStorage.getItem('gm.browser') ?? '1') === '1');
  readonly browserGenre = signal('');
  readonly browserArtist = signal('');
  readonly browserAlbum = signal('');
  readonly browserYear = signal('');
  readonly browserGenres = computed(() =>
    this.#browserValues('genre', [
      ['artist', this.browserArtist()],
      ['album', this.browserAlbum()],
      ['year', this.browserYear()],
    ]),
  );
  readonly browserArtists = computed(() =>
    this.#browserValues('artist', [
      ['genre', this.browserGenre()],
      ['album', this.browserAlbum()],
      ['year', this.browserYear()],
    ]),
  );
  readonly browserAlbums = computed(() =>
    this.#browserValues('album', [
      ['genre', this.browserGenre()],
      ['artist', this.browserArtist()],
      ['year', this.browserYear()],
    ]),
  );
  readonly browserYears = computed(() =>
    this.#browserValues('year', [
      ['genre', this.browserGenre()],
      ['artist', this.browserArtist()],
      ['album', this.browserAlbum()],
    ]),
  );

  /** The ★ threshold of the "Mejor valorados" row (Ajustes → Biblioteca, S2). */
  readonly topRatedStars = this.#player.topRatedStars;

  /** The selected rating row: `''` is Todas, then `top`, `5` and `0`. */
  readonly browserRating = signal<BrowserRating>('');

  /**
   * The pane's term in the filter language `api/filter.ts` already implements.
   *
   * The pane never filters on its own: it contributes `rating:>=N`, `rating:5`
   * or `rating:0` to the text the list queries with, so the SQL pager and the
   * in-memory matcher answer the same question and the `rating:` rule keeps a
   * single implementation.
   */
  readonly #ratingTerm = computed(() => {
    switch (this.browserRating()) {
      case 'top':
        return `rating:>=${this.topRatedStars()}`;
      case '5':
        return 'rating:5';
      case '0':
        return 'rating:0';
      default:
        return '';
    }
  });

  /**
   * What the list asks for: the text the user typed plus the pane's term.
   *
   * Only the query uses it. The filter box keeps showing the typed text alone —
   * the pane's choice is read from its highlighted row, so a term the user did
   * not write never appears in the input.
   */
  readonly effectiveFilter = computed(() => {
    const typed = this.filter().trim();
    const term = this.#ratingTerm();
    if (!term) {
      return typed;
    }
    return typed ? `${typed} ${term}` : term;
  });

  /**
   * Counts of the rating rows, narrowed by the other panes but never by the
   * rating row itself (picking one must not hide the alternatives). They come
   * from the loaded library, so they are honest while the paged list shows a
   * window of it.
   */
  readonly browserRatingCounts = computed(() => {
    const threshold = this.topRatedStars();
    const counts = { top: 0, five: 0, unrated: 0 };
    const otherPanes: Array<['genre' | 'artist' | 'album' | 'year', string]> = [
      ['genre', this.browserGenre()],
      ['artist', this.browserArtist()],
      ['album', this.browserAlbum()],
      ['year', this.browserYear()],
    ];
    for (const track of this.tracks()) {
      if (!this.#browserPasses(track, otherPanes)) {
        continue;
      }
      const stars = this.ratings()[track.path] ?? 0;
      if (stars >= threshold) counts.top++;
      if (stars === 5) counts.five++;
      if (stars === 0) counts.unrated++;
    }
    return counts;
  });

  /** The rating rows toggle like the other panes' rows; Todas is the empty one. */
  setBrowserRating(value: BrowserRating): void {
    this.browserRating.set(this.browserRating() === value ? '' : value);
  }

  toggleBrowser(): void {
    const next = !this.browser();
    this.browser.set(next);
    localStorage.setItem('gm.browser', next ? '1' : '0');
  }

  setBrowserField(field: 'genre' | 'artist' | 'album' | 'year', value: string): void {
    const signalFor = {
      genre: this.browserGenre,
      artist: this.browserArtist,
      album: this.browserAlbum,
      year: this.browserYear,
    }[field];
    signalFor.set(signalFor() === value ? '' : value);
  }

  resetBrowser(): void {
    this.browserGenre.set('');
    this.browserArtist.set('');
    this.browserAlbum.set('');
    this.browserYear.set('');
    this.browserRating.set('');
  }

  /** True when the track passes every pane listed in `filters`. */
  #browserPasses(
    track: LocalTrack,
    filters: Array<['genre' | 'artist' | 'album' | 'year', string]>,
  ): boolean {
    return filters.every(([key, value]) => !value || this.#fieldValue(track, key) === value);
  }

  #fieldValue(track: LocalTrack, field: 'genre' | 'artist' | 'album' | 'year'): string {
    if (field === 'year') {
      return track.year ? String(track.year) : '';
    }
    const raw =
      field === 'genre' ? track.genre : field === 'artist' ? track.artist : track.album;
    return (raw ?? '').trim();
  }

  #browserValues(
    field: 'genre' | 'artist' | 'album' | 'year',
    filters: Array<['genre' | 'artist' | 'album' | 'year', string]>,
  ): Array<{ value: string; count: number }> {
    const counts = new Map<string, number>();
    for (const track of this.tracks()) {
      if (!this.#browserPasses(track, filters)) {
        continue;
      }
      const value = this.#fieldValue(track, field);
      if (!value) {
        continue;
      }
      counts.set(value, (counts.get(value) ?? 0) + 1);
    }
    return [...counts.entries()]
      .sort((a, b) => a[0].localeCompare(b[0]))
      .map(([value, count]) => ({ value, count }));
  }

  /** Last mode the user chose, for URLs that do not carry one (bare `/local`). */
  readonly #storedMode = signal<ViewMode>(
    (() => {
      const saved = localStorage.getItem('gm.viewMode');
      if (saved === 'list' || saved === 'artists') {
        return saved;
      }
      if (saved === 'covers') {
        // 'covers' migrated into Album and Tracks as a display option.
        localStorage.setItem('gm.atDisplay', 'covers');
      }
      return 'albumTracks';
    })(),
  );
  readonly #storedDisplay = signal<'blocks' | 'covers'>(
    localStorage.getItem('gm.atDisplay') === 'covers' ? 'covers' : 'blocks',
  );

  /**
   * The view lives in the URL (`?view=…&display=…`), like the artist stack:
   * that is what lets the back/forward strip undo a trip into an album and
   * land on the panel exactly as it was left (MusicBee's navigation model).
   */
  /** Optimistic values: switching a view must feel instant, the URL follows. */
  readonly #pendingMode = signal<ViewMode | null>(null);
  readonly #pendingDisplay = signal<'blocks' | 'covers' | null>(null);

  readonly viewMode = computed<ViewMode>(() => {
    const pending = this.#pendingMode();
    if (pending) {
      return pending;
    }
    const fromUrl = this.#urlView();
    if (fromUrl === 'list' || fromUrl === 'artists' || fromUrl === 'albumTracks') {
      return fromUrl;
    }
    // Arriving with an artist in the URL means the artists stack is open.
    if (this.stackArtist()) {
      return 'artists';
    }
    return this.#storedMode();
  });

  readonly atDisplay = computed<'blocks' | 'covers'>(() => {
    const pending = this.#pendingDisplay();
    if (pending) {
      return pending;
    }
    const fromUrl = this.#urlDisplay();
    if (fromUrl === 'covers' || fromUrl === 'blocks') {
      return fromUrl;
    }
    return this.#storedDisplay();
  });

  setAtDisplay(display: 'blocks' | 'covers'): void {
    this.#pendingDisplay.set(display);
    this.#storedDisplay.set(display);
    // Switching the display unmounts the expander; a stale state would
    // resurrect it on the way back to covers.
    this.expandedPanelAlbum.set(null);
    localStorage.setItem('gm.atDisplay', display);
    void this.#router.navigate([], {
      relativeTo: this.#route,
      queryParams: { display },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  /** Cover click contract: MusicBee's extracted default is "play album only",
      but the user's design marks covers for bulk actions. Both exist in
      MusicBee too (nowPlayingPlayAlbumOnly is a preference). */
  readonly coverClick = signal<'mark' | 'play'>(
    (localStorage.getItem('gm.coverClick') as 'mark' | 'play') || 'mark',
  );

  setCoverClick(value: 'mark' | 'play'): void {
    this.coverClick.set(value);
    localStorage.setItem('gm.coverClick', value);
  }

  /** MusicBee's cover sort options ("Sort Album Artist" / "Sort Album"). */
  readonly coverSort = signal<'album' | 'artist' | 'year'>(
    (localStorage.getItem('gm.coverSort') as 'album' | 'artist' | 'year') || 'album',
  );

  setCoverSort(value: 'album' | 'artist' | 'year'): void {
    this.coverSort.set(value);
    localStorage.setItem('gm.coverSort', value);
  }

  /** A cover in the panel opens that album inline: the expander state. */
  readonly expandedPanelAlbum = signal<CollectionAlbum | null>(null);

  /** Artists-mode covers: a plain click follows the coverClick setting —
      marking (and, like MusicBee, showing that album's tracks) or playing it
      now. Ctrl only marks, so several albums can be picked without leaving. */
  pickArtistCover(event: { album: CollectionAlbum; additive: boolean }): void {
    if (event.additive) {
      this.markAlbum(event.album, true);
      return;
    }
    if (this.coverClick() === 'play') {
      this.playCollectionAlbum(event.album);
      return;
    }
    this.markAlbum(event.album, false);
    this.openArtistAlbum(event.album);
  }

  /** Panel covers contract (MusicBee): a plain click PLAYS that album only
      and closes any open expander; Ctrl marks — and once more than one album
      is marked the expander closes, because a set is not one open album. */
  pickAtPanel(event: { album: CollectionAlbum; additive: boolean }): void {
    if (event.additive) {
      this.markAlbum(event.album, true);
      if (this.markedAlbums().length > 1) {
        this.expandedPanelAlbum.set(null);
      }
      return;
    }
    if (this.coverClick() === 'play') {
      this.expandedPanelAlbum.set(null);
      this.playCollectionAlbum(event.album);
      return;
    }
    const same = this.expandedPanelAlbum()?.key === event.album.key;
    this.markAlbum(event.album, false);
    this.expandedPanelAlbum.set(same ? null : event.album);
  }

  /** The info button expands the album's tracks inline (the user's accordion,
      kept on the hover affordance MusicBee does not have). Expansion is a
      preview: marking covers stays on Ctrl, like MusicBee. */
  expandPanelAlbum(album: CollectionAlbum): void {
    this.expandedPanelAlbum.set(album);
  }

  /** The expander is fused with its cover: a click anywhere that is not a
      card, the expander itself or a menu closes it. */
  @HostListener('document:click', ['$event'])
  closeExpanderOutside(event: MouseEvent): void {
    if (!this.expandedPanelAlbum()) {
      return;
    }
    const target = event.target as HTMLElement | null;
    if (target?.closest('.cover-card, .cover-expander, .ctx-menu')) {
      return;
    }
    this.expandedPanelAlbum.set(null);
  }

  /** Cover picked in the Album Covers grid (double click plays it). */
  readonly density = signal<'compact' | 'comfortable'>(
    (localStorage.getItem('gm.density') as 'compact' | 'comfortable') || 'compact',
  );
  readonly showFilters = signal(localStorage.getItem('gm.colFilters') === '1');

  /** Open the active saved view as its own tab (MusicBee "Custom View"). */
  openViewInTab(): void {
    const name = this.activeView();
    if (!name) {
      return;
    }
    this.panelMenu.set(false);
    this.#router
      .navigateByUrl(`/view/${encodeURIComponent(name)}`)
      .catch(() => undefined);
  }

  /** Bulk file converter (MusicBee "File Converters"). */
  readonly convertFormat = signal<'mp3' | 'ogg' | 'opus' | 'flac' | 'm4a'>('mp3');
  readonly converting = signal(false);
  readonly convertNote = signal<string | null>(null);
  readonly convertFormats = ['mp3', 'ogg', 'opus', 'flac', 'm4a'] as const;

  async convertSelection(): Promise<void> {
    await this.#convertCopies([...this.selected()], (note) => this.convertNote.set(note));
  }

  /**
   * The converter, reachable with any path list: the bulk bar passes the
   * selection with its own note, the row menu the clicked row's scope.
   */
  async #convertCopies(
    paths: string[],
    setNote: (note: string | null) => void,
  ): Promise<void> {
    if (this.converting() || !paths.length) {
      return;
    }
    const destination = await open({ directory: true, multiple: false });
    if (!destination || typeof destination !== 'string') {
      return;
    }
    this.converting.set(true);
    setNote(null);
    try {
      const results = (await (invoke('convert_files', {
        paths,
        format: this.convertFormat(),
        destination,
        bitrate: 192,
      }) as Promise<ConvertedFile[]>));
      const failed = results.filter((item) => !item.output).length;
      setNote(
        failed
          ? this.i18n.t('convert.doneFailed', { done: results.length - failed, failed })
          : this.i18n.t('convert.done', { done: results.length }),
      );
    } catch (err) {
      setNote(String(err));
    } finally {
      this.converting.set(false);
    }
  }

  /** Genre hierarchy (MusicBee "Tag Hierarchy"): parent label per genre. */
  readonly genreGroups = signal<GenreGroups>(loadGroups());

  reloadGenreGroups(): void {
    this.genreGroups.set(loadGroups());
  }

  /** MusicBee panel menu (`⋮`): views, grouping, columns and cover size. */
  readonly panelMenu = signal(false);

  togglePanelMenu(): void {
    this.panelMenu.update((open) => !open);
  }

  /** MusicBee's "Sort By" menu: the sortable fields, exposed in the panel. */
  readonly sortKeys: SortKey[] = ['title', 'artist', 'album', 'duration', 'rating'];

  readonly groupOptions = [
    { value: 'none' as const, key: 'local.group.none' },
    { value: 'artist' as const, key: 'local.group.artist' },
    { value: 'album' as const, key: 'local.group.album' },
    { value: 'genre' as const, key: 'local.group.genre' },
    { value: 'letter' as const, key: 'local.group.letter' },
  ];

  readonly artSizes = ['small', 'medium', 'large'] as const;
  readonly artSize = signal<'small' | 'medium' | 'large'>(
    (localStorage.getItem('gm.artSize') as 'small' | 'medium' | 'large') || 'medium',
  );

  setArtSize(size: 'small' | 'medium' | 'large'): void {
    this.artSize.set(size);
    localStorage.setItem('gm.artSize', size);
  }
  /** Per-column text filters (persisted). */
  readonly colFilters = signal<{
    title: string;
    artist: string;
    album: string;
    genre: string;
    year: string;
    rating: string;
  }>({
    ...EMPTY_COL_FILTERS,
    ...(() => {
      try {
        return JSON.parse(localStorage.getItem('gm.colFilters.v') ?? '{}');
      } catch {
        return {};
      }
    })(),
  });

  setViewMode(mode: ViewMode): void {
    const leavingStack = mode !== 'artists';
    this.#pendingMode.set(mode);
    this.#storedMode.set(mode);
    localStorage.setItem('gm.viewMode', mode);
    void this.#router.navigate([], {
      relativeTo: this.#route,
      queryParams: {
        view: mode,
        // The artist stack belongs to the artists mode: leaving it drops the
        // params, or the URL would keep implying artists.
        ...(leavingStack ? { artist: null, album: null } : {}),
      },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
    this.panelMenu.set(false);
  }

  setDensity(mode: 'compact' | 'comfortable'): void {
    this.density.set(mode);
    localStorage.setItem('gm.density', mode);
  }

  toggleFilters(): void {
    this.showFilters.update((v) => !v);
    localStorage.setItem('gm.colFilters', this.showFilters() ? '1' : '0');
  }

  setColFilter(field: keyof TrackColumnFilters, value: string): void {
    const next = { ...this.colFilters(), [field]: value };
    this.colFilters.set(next);
    localStorage.setItem('gm.colFilters.v', JSON.stringify(next));
  }

  /**
   * Artist list for the "Artists" mode: same navigation as the server library
   * (pick an artist, then see their albums) instead of a flat wall of tracks.
   */
  readonly artistRows = computed(() => this.atArtists());

  /**
   * The Artists mode is a stack (list -> albums -> album), like the server
   * library. It never switches the view mode: entering an artist used to jump
   * to Album and Tracks, which read as a different section.
   */
  /**
   * The Artists stack lives in the URL (`?artist=…&album=…`), so the history
   * arrows in the title bar walk it like any other view — and the same state
   * survives a reload or a tab restore.
   */
  readonly stackArtist = toSignal(
    this.#route.queryParamMap.pipe(map((params) => params.get('artist') ?? '')),
    { initialValue: '' },
  );
  readonly stackAlbum = toSignal(
    this.#route.queryParamMap.pipe(map((params) => params.get('album') ?? '')),
    { initialValue: '' },
  );
  /** `view` and `display` ride in the URL so history restores the panel. */
  readonly #urlView = toSignal(
    this.#route.queryParamMap.pipe(map((params) => params.get('view'))),
    { initialValue: null as string | null },
  );
  readonly #urlDisplay = toSignal(
    this.#route.queryParamMap.pipe(map((params) => params.get('display'))),
    { initialValue: null as string | null },
  );
  /** `*` in the URL means "every artist", like MusicBee's rail row. */
  readonly allArtists = computed(() => this.stackArtist() === '*');
  readonly artistTitle = computed(() =>
    this.allArtists() ? this.i18n.t('at.allArtists') : this.stackArtist(),
  );

  readonly artistLevel = computed<'list' | 'albums' | 'album'>(() => {
    if (!this.stackArtist()) {
      return 'list';
    }
    return this.stackAlbum() ? 'album' : 'albums';
  });
  readonly artistAlbum = computed(() => this.stackAlbum() || null);

  /** Albums of the selected artist, in the shared grid shape. */
  readonly artistAlbums = computed<CollectionAlbum[]>(() =>
    this.albumGroups()
      .filter((album) => this.allArtists() || album.artist === this.stackArtist())
      .map((album) => ({
      key: album.key,
      title: album.album,
      artist: album.artist,
      year: album.year,
      genre: album.genre,
      tracks: album.tracks,
      rating: averageRating(album.tracks, this.ratings()),
    })),
  );

  /** The one album opened inside the artist, with its tracks. */
  readonly artistAlbumBlocks = computed<CollectionAlbum[]>(() => {
    const title = this.artistAlbum();
    return title ? this.artistAlbums().filter((album) => album.title === title) : [];
  });

  openAllArtists(): void {
    void this.#router.navigate([], {
      relativeTo: this.#route,
      queryParams: { artist: '*', album: null },
    });
  }

  openArtist(name: string): void {
    void this.#router.navigate([], {
      relativeTo: this.#route,
      queryParams: { artist: name, album: null },
    });
  }

  /**
   * Albums marked in the cover grid. Ctrl/Cmd adds to the set, a plain click
   * replaces it, and clicking the only marked album clears it — the same
   * contract the track lists use.
   */
  readonly markedAlbums = signal<CollectionAlbum[]>([]);
  readonly markedAlbumKeys = computed(() => new Set(this.markedAlbums().map((a) => a.key)));
  readonly markedTracks = computed<LocalTrack[]>(() =>
    this.markedAlbums().flatMap((album) => (album.tracks ?? []) as LocalTrack[]),
  );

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

  clearMarkedAlbum(): void {
    this.markedAlbums.set([]);
  }

  /** Right-click menu over covers: the marked set if the card belongs to it,
      that album alone otherwise — the same contract as the track rows. */
  readonly albumMenu = signal<{ x: number; y: number; albums: CollectionAlbum[]; clicked: CollectionAlbum } | null>(
    null,
  );

  openAlbumMenu(event: { album: CollectionAlbum; x: number; y: number }): void {
    const marked = this.markedAlbums();
    const albums =
      marked.length > 1 && marked.some((item) => item.key === event.album.key) ? marked : [event.album];
    this.albumMenu.set({ x: event.x, y: event.y, albums, clicked: event.album });
  }

  closeAlbumMenu(): void {
    this.albumMenu.set(null);
  }

  #albumMenuTracks(): LocalTrack[] {
    const menu = this.albumMenu();
    if (!menu) {
      return [];
    }
    return menu.albums.length > 1
      ? menu.albums.flatMap((album) => (album.tracks ?? []) as LocalTrack[])
      : ((menu.clicked.tracks ?? []) as LocalTrack[]);
  }

  albumMenuPlay(): void {
    const tracks = this.#albumMenuTracks();
    this.closeAlbumMenu();
    if (tracks.length) {
      this.#playList(tracks, 0);
    }
  }

  /** MusicBee's "Queue Album Random" for a set: the tracks appended shuffled
      (the marked set keeps its albums, the order inside is random). */
  albumMenuShuffle(): void {
    const tracks = [...this.#albumMenuTracks()];
    this.closeAlbumMenu();
    for (let i = tracks.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [tracks[i], tracks[j]] = [tracks[j], tracks[i]];
    }
    for (const track of tracks) {
      this.#player.enqueue(this.#asSong(track));
    }
  }

  albumMenuPlayNext(): void {
    const tracks = this.#albumMenuTracks();
    this.closeAlbumMenu();
    // "Play next" inserts after the current track: insert backwards to keep order.
    for (const track of [...tracks].reverse()) {
      this.#player.playNext(this.#asSong(track));
    }
  }

  albumMenuEnqueue(): void {
    const tracks = this.#albumMenuTracks();
    this.closeAlbumMenu();
    for (const track of tracks) {
      this.#player.enqueue(this.#asSong(track));
    }
  }

  albumMenuAddToPlaylist(): void {
    const tracks = this.#albumMenuTracks();
    this.closeAlbumMenu();
    if (tracks.length) {
      void this.openPlaylistPicker(tracks);
    }
  }

  albumMenuOpen(): void {
    const clicked = this.albumMenu()?.clicked;
    this.closeAlbumMenu();
    if (clicked) {
      this.openArtistAlbum(clicked);
    }
  }

  /** Context-menu entry for the album action (reachable from the shared panel
      and the cover grid, where the view owns no button of its own). */
  albumMenuWriteCover(): void {
    const clicked = this.albumMenu()?.clicked;
    this.closeAlbumMenu();
    if (clicked) {
      void this.writeAlbumCover(clicked);
    }
  }

  openArtistAlbum(album: CollectionAlbum): void {
    void this.#router.navigate([], {
      relativeTo: this.#route,
      // The album carries its artist: the menu works from any surface (the
      // panel has no artist in the URL).
      queryParams: { artist: album.artist, album: album.title, view: 'artists' },
    });
  }

  /** Play one album in random order. */
  shuffleAlbum(album: CollectionAlbum): void {
    const tracks = [...(album.tracks ?? [])];
    for (let i = tracks.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [tracks[i], tracks[j]] = [tracks[j], tracks[i]];
    }
    if (tracks.length) {
      this.#playList(tracks as LocalTrack[], 0);
    }
  }

  /** Same as the row menu, for the compact buttons in the album list. */
  playNextTrack(track: { path: string }): void {
    const local = this.tracks().find((row) => row.path === track.path);
    if (local) {
      this.#player.playNext(this.#asSong(local));
    }
  }

  /** One group per disc, in disc order; `multi` drives the separator header. */
  albumDiscs(tracks: CollectionTrack[]): { disc: number; multi: boolean; tracks: CollectionTrack[] }[] {
    const byDisc = new Map<number, CollectionTrack[]>();
    for (const track of tracks) {
      const disc = track.disc || 1;
      const list = byDisc.get(disc) ?? [];
      list.push(track);
      byDisc.set(disc, list);
    }
    const multi = byDisc.size > 1;
    return [...byDisc.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([disc, list]) => ({ disc, multi, tracks: list }));
  }

  readonly #albumDouble = new DoubleClick();
  /** When the gesture already played, ignore the native dblclick that follows. */
  #playedAt = 0;

  /** Album rows: one click marks, two clicks play. */
  onAlbumTrackClick(
    event: MouseEvent,
    album: CollectionAlbum,
    track: CollectionTrack,
    play: () => void,
  ): void {
    this.#trackRowClick(event, album, track, play, this.#albumDouble);
  }

  /**
   * Same gestures as the flat list, but the range is the album itself:
   * Ctrl toggles, Shift extends from the anchor, a plain click marks and a
   * second one within 450 ms plays.
   */
  #trackRowClick(
    event: MouseEvent,
    album: CollectionAlbum,
    track: CollectionTrack,
    play: () => void,
    double: DoubleClick,
  ): void {
    const rows = album.tracks ?? [];
    if (event.ctrlKey || event.metaKey) {
      if (event.shiftKey) {
        event.preventDefault();
        this.#rangeSelect(rows, track.path, true);
      } else {
        event.preventDefault();
        this.toggleSelect(track.path);
      }
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
      this.#rangeSelect(rows, track.path);
      return;
    }
    if (double.isDouble(track.path)) {
      this.#playedAt = Date.now();
      play();
      return;
    }
    this.activateRow(track.path);
  }

  /** Native dblclick fallback (WebKit is inconsistent): deduped against the counter. */
  playAlbumRow(album: CollectionAlbum, track: CollectionTrack): void {
    if (Date.now() - this.#playedAt < 400) {
      return;
    }
    this.#playedAt = Date.now();
    this.playCollectionTrack({ album, track });
  }

  /**
   * Shift range `[anchor..to]`. The range REPLACES the selection and the
   * anchor does not move; `additive` (Ctrl+Shift) unions it with the current
   * selection. Without an anchor the range starts at the first row.
   */
  #rangeSelect(rows: { path: string }[], toPath: string, additive = false): void {
    const to = rows.findIndex((row) => row.path === toPath);
    if (to < 0) {
      return;
    }
    const from = rows.findIndex((row) => row.path === this.#lastRow);
    const start = from < 0 ? 0 : Math.min(from, to);
    const end = from < 0 ? to : Math.max(from, to);
    if (additive) {
      const next = new Set(this.selected());
      for (let i = start; i <= end; i++) {
        next.add(rows[i].path);
      }
      this.selected.set(next);
    } else {
      this.selected.set(new Set(rows.slice(start, end + 1).map((row) => row.path)));
    }
  }

  /** Selection gestures for the Album and Tracks blocks: Ctrl toggles, Shift
      extends within the album, and the anchor is the same one the flat list
      and the album page share. */
  onBlockRowSelect(event: {
    album: CollectionAlbum;
    track: { path: string };
    gesture: 'toggle' | 'range' | 'addRange' | 'select';
  }): void {
    const rows = event.album.tracks ?? [];
    if (event.gesture === 'toggle') {
      this.toggleSelect(event.track.path);
      this.#lastRow = event.track.path;
      return;
    }
    if (event.gesture === 'select') {
      this.activateRow(event.track.path);
      return;
    }
    this.#rangeSelect(rows, event.track.path, event.gesture === 'addRange');
  }

  /** Arrow keys walk the album rows. */
  moveRow(event: Event, delta: number): void {
    focusSiblingRow(event, delta, '.album-track');
  }

  fmtLong(seconds: number): string {
    return formatLongTime(seconds);
  }

  fmt(seconds?: number): string {
    return seconds ? formatTime(seconds) : '';
  }

  collectionRating(track: { path: string }): number {
    const local = this.tracks().find((row) => row.path === track.path);
    return local ? this.rating(local) : 0;
  }

  /** Rate the row with exactly N stars (clicking the same one clears it). */
  setCollectionRating(track: { path: string }, stars: number): void {
    const local = this.tracks().find((row) => row.path === track.path);
    if (local) {
      void this.setRating(local, stars);
    }
  }

  /** "＋P": add one song to a playlist from the album list. */
  addTrackToPlaylist(track: { path: string }): void {
    const local = this.tracks().find((row) => row.path === track.path);
    if (local) {
      void this.openPlaylistPicker([local]);
    }
  }

  enqueueTrack(track: { path: string }): void {
    const local = this.tracks().find((row) => row.path === track.path);
    if (local) {
      this.#player.enqueue(this.#asSong(local));
    }
  }

  /** Tracks of one album artist, in album → disc → track order. */
  #artistTracks(name: string): LocalTrack[] {
    if (name === '*') {
      return [...this.tracks()].sort((a, b) => {
        const artist = (a.album_artist || a.artist || '').localeCompare(b.album_artist || b.artist || '');
        if (artist !== 0) {
          return artist;
        }
        const album = (a.album ?? '').localeCompare(b.album ?? '');
        if (album !== 0) {
          return album;
        }
        const disc = (a.disc ?? 1) - (b.disc ?? 1);
        return disc !== 0 ? disc : (a.track ?? 0) - (b.track ?? 0);
      });
    }
    return this.tracks()
      .filter((track) => (track.album_artist || track.artist || 'Unknown Artist').trim() === name)
      .sort((a, b) => {
        const album = (a.album ?? '').localeCompare(b.album ?? '');
        if (album !== 0) {
          return album;
        }
        const disc = (a.disc ?? 1) - (b.disc ?? 1);
        return disc !== 0 ? disc : (a.track ?? 0) - (b.track ?? 0);
      });
  }

  /** Right click over an artist: the whole discography in one gesture. */
  readonly artistMenu = signal<{ x: number; y: number; artist: string } | null>(null);

  openArtistMenu(x: number, y: number, artist: string): void {
    this.artistMenu.set({ x, y, artist });
  }

  closeArtistMenu(): void {
    this.artistMenu.set(null);
  }

  artistPlay(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    const list = menu ? this.#artistTracks(menu.artist) : [];
    if (list.length) {
      this.#playList(list, 0);
    }
  }

  artistShuffle(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    if (!menu) {
      return;
    }
    // One artist: his albums in random order, songs in order inside each one
    // (MusicBee's shuffle-albums). "All artists": every song shuffled.
    const list =
      menu.artist === '*' ? [...this.#artistTracks('*')] : this.#shuffleArtistAlbums(menu.artist);
    if (list.length) {
      this.#playList(list, 0);
    }
  }

  #shuffleArtistAlbums(name: string): LocalTrack[] {
    const groups = this.albumGroups().filter((group) => group.artist === name);
    for (let i = groups.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [groups[i], groups[j]] = [groups[j], groups[i]];
    }
    return groups.flatMap((group) => group.tracks);
  }

  artistPlayNext(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    const list = menu ? this.#artistTracks(menu.artist) : [];
    // "Play next" inserts after the current track: insert backwards to keep order.
    for (const track of [...list].reverse()) {
      this.#player.playNext(this.#asSong(track));
    }
  }

  artistEnqueue(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    const list = menu ? this.#artistTracks(menu.artist) : [];
    for (const track of list) {
      this.#player.enqueue(this.#asSong(track));
    }
  }

  artistAddToPlaylist(): void {
    const menu = this.artistMenu();
    this.closeArtistMenu();
    const list = menu ? this.#artistTracks(menu.artist) : [];
    if (list.length) {
      void this.openPlaylistPicker(list);
    }
  }

  clearArtistStack(): void {
    void this.#router.navigate([], { relativeTo: this.#route, queryParams: {} });
  }

  /** MusicBee-style right-click menu over a track row. */
  readonly menu = signal<{ x: number; y: number; track: LocalTrack } | null>(null);

  /** Star ratings keyed by absolute path (app-side JSON, not file tags). */
  readonly ratings = this.#library.ratings;

  rating(track: LocalTrack): number {
    return this.#library.rating(track.path);
  }

  /** Clicking the same star twice clears the rating. */
  setRating(track: LocalTrack, star: number): Promise<void> {
    return this.#library.setRating(track, star);
  }

  /**
   * S3: `0`..`5` rate the selection from the list itself.
   *
   * Not a global hotkey: the binding lives on the track table, so the shell's
   * map never learns these keys and nothing fires from another view. Digits
   * typed into a field (the filter box, the column filters, the tag editor)
   * stay text. The write goes through `setRating`, the same door the ★ column
   * uses, and it sets the value instead of toggling it — pressing 5 on a 5★
   * row leaves it at 5; only `0` clears.
   */
  onRatingKey(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) {
      return;
    }
    if (!/^[0-5]$/.test(event.key)) {
      return;
    }
    if (this.#isTyping(event)) {
      return;
    }
    const selected = this.selected();
    const rows = this.tracks().filter((track) => selected.has(track.path));
    if (!rows.length) {
      return;
    }
    event.preventDefault();
    const stars = Number(event.key);
    for (const track of rows) {
      if (this.rating(track) === stars) {
        continue;
      }
      void this.setRating(track, stars);
    }
  }

  /** The keydown happened in a field the user is typing into. */
  #isTyping(event: Event): boolean {
    const target = event.target as HTMLElement | null;
    if (!target) {
      return false;
    }
    if (['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) {
      return true;
    }
    return target.isContentEditable;
  }

  openMenu(event: MouseEvent, track: LocalTrack): void {
    event.preventDefault();
    event.stopPropagation();
    this.openMenuAt(event.clientX, event.clientY, track);
  }

  /** Open the row menu at explicit coordinates (button or right click). */
  /** A track inside the Album and Tracks panel, mapped back to its library row. */
  openCollectionTrackMenu(event: { track: { path: string }; x: number; y: number }): void {
    const track = this.tracks().find((row) => row.path === event.track.path);
    if (track) {
      this.openMenuAt(event.x, event.y, track);
    }
  }

  openMenuAt(x: number, y: number, track: LocalTrack): void {
    // Context-menu contract: an unselected row is selected alone (the rest
    // drop); a selected row keeps the whole selection under the menu.
    if (!this.selected().has(track.path)) {
      this.activateRow(track.path);
    }
    // WebKit can dispatch a click right after the contextmenu gesture; that
    // click must not close the menu the same gesture just opened.
    this.#ignoreNextClick = true;
    setTimeout(() => (this.#ignoreNextClick = false), 0);
    // The ♥ entry reads its label from the shared cache: make sure it exists.
    void this.#favorites.ensureLoaded().catch(() => undefined);
    this.menu.set({ x, y, track });
  }

  #ignoreNextClick = false;

  /** Escape cancels: dialogs and popovers close, the app does not navigate. */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.editing() || this.bulkEditing()) {
      this.cancelEdit();
      return;
    }
    if (this.playlistPicker()) {
      this.playlistPicker.set(false);
      return;
    }
    if (this.panelMenu()) {
      this.panelMenu.set(false);
      return;
    }
    if (this.menu() || this.artistMenu()) {
      this.closeMenu();
      return;
    }
    // A selection is the last thing Escape undoes: "select all" then changing
    // your mind is the case people actually hit.
    if (this.selected().size > 0) {
      this.selected.set(new Set());
      return;
    }
    this.closeMenu();
  }

  /** Close the context menu (document click / action). */
  @HostListener('document:click')
  closeMenu(): void {
    this.closeArtistMenu();
    this.closeAlbumMenu();
    if (this.#ignoreNextClick) {
      this.#ignoreNextClick = false;
      return;
    }
    if (this.menu()) {
      this.menu.set(null);
    }
  }

  menuPlay(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.playTrack(track);
    }
  }

  menuPlayNext(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.#player.playNext(this.#asSong(track));
    }
  }

  menuEnqueue(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.#player.enqueue(this.#asSong(track));
    }
  }

  /** "Add to playlist" from the row menu: the selection if the row is in it. */
  /** The clicked row belongs to a multi-selection: play all of it. */
  readonly menuHasSelection = computed(() => {
    const track = this.menu()?.track;
    return !!track && this.selected().has(track.path) && this.selected().size > 1;
  });

  menuPlaySelection(): void {
    this.closeMenu();
    const list = this.sorted().filter((track) => this.selected().has(track.path));
    if (list.length) {
      this.#playList(list, 0);
    }
  }

  /**
   * The paths the ♥ acts on: the whole selection when the clicked row belongs
   * to it, the clicked row alone otherwise — the same scope the other bulk
   * menu actions use (S8).
   */
  #menuFavoritePaths(): string[] {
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
    this.#menuFavoritePaths().some((path) => this.#favorites.has(path)),
  );

  /**
   * Mark or unmark the whole scope with one decision, never a per-row flip:
   * any path already favourite clears every selected path, none marked sets
   * every one. A mixed selection converges instead of splitting in half.
   */
  async menuFavorite(): Promise<void> {
    const paths = this.#menuFavoritePaths();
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

  /** Jump to everything from this track's artist/album using the filter. */
  menuSearchBy(kind: 'artist' | 'album'): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (!track) {
      return;
    }
    const value = (kind === 'artist' ? track.artist : track.album)?.trim();
    if (!value) {
      return;
    }
    this.setFilter(`${kind}:${value}`);
  }

  menuAddToPlaylist(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (!track) {
      return;
    }
    const tracks = this.selected().has(track.path) ? this.#selectedTracks() : [track];
    void this.openPlaylistPicker(tracks);
  }

  menuReveal(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      void this.revealTrack(track);
    }
  }

  menuEdit(): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (track) {
      this.startEdit(track);
    }
  }

  /**
   * MusicBee's `Send To:` in the row menu: the two engines the view already
   * owns (converter, device sync). Nothing runs until one of them is clicked.
   */
  readonly menuExtras = computed<TrackMenuExtra[]>(() => [
    // The destination format is chosen in the bulk bar, so the label names it:
    // a single row must not be converted to MP3 behind the user's back.
    {
      id: 'convert',
      label: this.i18n.t('local.sendConvert', { format: this.convertFormat().toUpperCase() }),
      icon: 'disc',
    },
    { id: 'device', label: this.i18n.t('local.sendDevice'), icon: 'download' },
  ]);

  /** Result of the last `Send To:` action; the bulk bar keeps its own note. */
  readonly sendNote = signal<string | null>(null);

  /**
   * A `Send To:` entry. The scope is the clicked row, or the whole selection
   * when the row belongs to it — the same rule as "Play selection".
   */
  menuExtra(id: string): void {
    const track = this.menu()?.track;
    this.closeMenu();
    if (!track) {
      return;
    }
    const paths = (this.selected().has(track.path) ? this.#selectedTracks() : [track]).map(
      (row) => row.path,
    );
    if (id === 'convert') {
      void this.#convertCopies(paths, (note) => this.sendNote.set(note));
    } else if (id === 'device') {
      void this.#sendToDevice(paths);
    }
  }

  /**
   * Copies the given files into a device folder with the Preferences template.
   * The engine plans the whole library, so the plan is narrowed to the row's
   * scope before anything is copied; the source is only read.
   */
  async #sendToDevice(paths: string[]): Promise<void> {
    if (!paths.length) {
      return;
    }
    // Without a template there is no folder layout to plan: say it instead of
    // dropping the whole library flat into the device root.
    const template = readSyncTemplate().trim();
    if (!template) {
      this.sendNote.set(this.i18n.t('local.sendNoTemplate'));
      return;
    }
    const destination = await open({
      directory: true,
      multiple: false,
      title: this.i18n.t('sync.pickFolder'),
    }).catch((err) => {
      this.sendNote.set(String(err));
      return null;
    });
    if (!destination || typeof destination !== 'string') {
      return;
    }
    this.sendNote.set(null);
    try {
      const plan = (await (invoke('plan_device_sync', {
        destination,
        template,
      }) as Promise<SyncPlanDto>));
      const wanted = new Set(paths);
      const copies = (plan.copies ?? []).filter((op) => wanted.has(op.from));
      if (!copies.length) {
        // Nothing to do for this scope: the files are already there (or gone),
        // which the user must hear instead of a silent no-op.
        this.sendNote.set(this.i18n.t('sync.upToDate', { skipped: paths.length }));
        return;
      }
      const [copied, errors] = (await (invoke('apply_device_sync', { copies }) as Promise<
        [number, string[]]
      >));
      this.sendNote.set(
        this.i18n.t('sync.done', {
          copied,
          skipped: paths.length - copies.length,
          failed: errors.length,
        }),
      );
    } catch (err) {
      this.sendNote.set(String(err));
    }
  }

  /** Local tracks are addressed by path; queue entries use `id`. */
  #asSong(track: LocalTrack) {
    return {
      id: track.path,
      title: track.title,
      artist: track.artist,
      album: track.album,
      genre: track.genre,
      year: track.year,
      duration: track.duration,
      replay_gain: track.replay_gain,
      album_replay_gain: track.album_replay_gain,
    };
  }

  readonly duplicates = signal<LocalTrack[][] | null>(null);
  readonly findingDuplicates = signal(false);

  async findDuplicates(): Promise<void> {
    this.findingDuplicates.set(true);
    this.problem.set(null);
    try {
      this.duplicates.set(await this.#playlists.findDuplicates());
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.findingDuplicates.set(false);
    }
  }

  /** Show the file in the desktop file manager. */
  async revealTrack(track: LocalTrack): Promise<void> {
    this.problem.set(null);
    try {
      await this.#files.reveal(track.path);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Move one duplicate to the desktop trash (recoverable) and refresh. */
  async trashTrack(track: LocalTrack): Promise<void> {
    const confirmed = window.confirm(
      `Move this file to the desktop trash?\n\n${track.path}\n\nIt stays recoverable from the trash.`,
    );
    if (!confirmed) {
      return;
    }
    this.problem.set(null);
    try {
      const [moved, failures] = await this.#files.trash([track.path]);
      if (failures.length) {
        this.problem.set(failures.join(' · '));
      }
      if (moved > 0) {
        this.duplicates.set(
          (this.duplicates() ?? [])
            .map((group) => group.filter((t) => t.path !== track.path))
            .filter((group) => group.length > 1),
        );
        await this.scan();
      }
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  addRule(): void {
    this.draftRules.update((rules) => [...rules, { field: 'genre', op: 'contains', value: '' }]);
  }

  removeRule(index: number): void {
    this.draftRules.update((rules) => rules.filter((_, i) => i !== index));
  }

  updateRule(index: number, patch: Partial<{ field: string; op: string; value: string }>): void {
    this.draftRules.update((rules) =>
      rules.map((rule, i) => (i === index ? { ...rule, ...patch } : rule)),
    );
  }

  readonly folder = this.#library.folder;
  readonly tracks = this.#library.tracks;
  readonly loading = this.#library.loading;
  readonly problem = this.#library.problem;

  /** Column sorting, MusicBee-style clickable headers (persisted). */
  readonly sortKey = signal<SortKey>(
    (localStorage.getItem('gm.sortKey') as SortKey) || 'title',
  );
  readonly sortAsc = signal(localStorage.getItem('gm.sortAsc') !== '0');

  /** Column visibility (persisted). */
  readonly showFile = signal(localStorage.getItem('gm.col.file') !== '0');
  readonly showYear = signal(localStorage.getItem('gm.col.year') !== '0');
  readonly showGenre = signal(localStorage.getItem('gm.col.genre') !== '0');
  readonly showArt = signal(localStorage.getItem('gm.col.art') === '1');

  toggleColumn(column: 'file' | 'year' | 'genre' | 'art'): void {
    const map = {
      file: [this.showFile, 'gm.col.file'],
      year: [this.showYear, 'gm.col.year'],
      genre: [this.showGenre, 'gm.col.genre'],
      art: [this.showArt, 'gm.col.art'],
    } as const;
    const [sig, key] = map[column];
    sig.update((v) => !v);
    localStorage.setItem(key, sig() ? '1' : '0');
  }

  /** Instant filter across every visible column (persisted). */
  readonly filter = signal(this.#tabState.filterFor(this.tabKey));

  /** MusicBee-style "Group by" over the visible rows (persisted). */
  readonly groupBy = signal<'none' | 'artist' | 'album' | 'genre' | 'letter'>(
    (localStorage.getItem('gm.groupBy') as 'none' | 'artist' | 'album' | 'genre' | 'letter') || 'none',
  );

  readonly grouped = computed(() => {
    const rows = this.sorted();
    const key = this.groupBy();
    if (key === 'none') {
      return [{ header: null as string | null, rows }];
    }
    const groups = new Map<string, typeof rows>();
    for (const track of rows) {
      let label: string;
      if (key === 'letter') {
        // MusicBee's "Group By First Letter": the A-Z contact-list grouping.
        const first = sortKey(track.title).charAt(0).toUpperCase();
        label = /[A-Z]/.test(first) ? first : '#';
      } else {
        const raw = key === 'artist' ? track.artist : key === 'album' ? track.album : track.genre;
        label =
          key === 'genre'
            ? groupingLabel(this.genreGroups(), track.genre).trim() || 'Unknown'
            : (raw ?? '').trim() || 'Unknown';
      }
      const list = groups.get(label) ?? [];
      list.push(track);
      groups.set(label, list);
    }
    // MusicBee orders tracks by disc/track inside each group, never by the
    // alphabetical sort applied to the flat list.
    const byTrack = (a: LocalTrack, b: LocalTrack) => {
      const albumCmp = compareByKey(a.album, b.album);
      if (albumCmp !== 0) {
        return albumCmp;
      }
      const discCmp = (a.disc ?? 1) - (b.disc ?? 1);
      if (discCmp !== 0) {
        return discCmp;
      }
      const trackCmp = (a.track ?? 0) - (b.track ?? 0);
      if (trackCmp !== 0) {
        return trackCmp;
      }
      return compareByKey(a.title, b.title);
    };
    return [...groups.entries()]
      .sort((a, b) => compareByKey(a[0], b[0]))
      .map(([header, list]) => ({ header, rows: [...list].sort(byTrack) }));
  });

  /** Flattened list rows: group separators and tracks share one height. */
  /**
   * Paged mode: the flat list asks SQLite for what it paints instead of
   * filtering and sorting 18k objects in the webview.
   *
   * Genre grouping stays out — its label comes from the editable hierarchy
   * that only this side knows — and so do the album/artist modes, which
   * aggregate the whole library by design.
   */
  readonly #pageRows = signal<LocalTrack[]>([]);
  readonly #pageGroups = signal<Record<string, { label: string; isStart: boolean; count: number }>>({});
  readonly #pageTotal = signal(0);
  readonly #pageLoading = signal(false);
  readonly #pageToken = { value: 0 };
  readonly #pageLoaded = signal(0);

  // Letter and genre grouping run the flat renderer: the SQL pager only
  // knows the artist/album groupings.
  readonly paged = computed(
    () => this.viewMode() === 'list' && this.groupBy() !== 'genre' && this.groupBy() !== 'letter',
  );

  /** Rows the table paints: pages when paging, the whole sorted list otherwise. */
  readonly #rows = computed(() => (this.paged() ? this.#pagedRows() : this.flatRows()));

  /**
   * The page's rows with every painted field already resolved.
   *
   * The table used to call `rating()`, `fmt()`, `fileName()`, `cover()` and the
   * selection checks from its template: each of those reads the per-row state
   * record, so on a 200-row page a single ★ invalidated every cell binding and
   * re-resolved them on the next pass. The page is resolved once here — per
   * page, filter, sort or state change — and the table paints fields.
   */
  readonly tableRows = computed<TrackRow[]>(() => {
    const state: TrackRowState = {
      ratings: this.ratings(),
      selected: this.selected(),
      playingPath: this.playingPath(),
      activePath: this.activeRow(),
      // The art column is off by default, and resolving covers is what makes
      // the page depend on the artwork store: only do it when it is painted.
      cover: this.showArt() ? this.#rowCover : null,
    };
    return this.#rows().map<TrackRow>((row) =>
      row.kind === 'track' ? { ...row, view: trackRowView(row.track, state) } : row,
    );
  });

  readonly #rowCover = (album: string, path: string): string | null =>
    this.#covers.cover(album, path, undefined, THUMB_PX_SMALL);

  #pagedRows = computed<
    (
      | { kind: 'group'; key: string; header: string; artist: string; count: number }
      | { kind: 'track'; key: string; track: LocalTrack; index: number }
    )[]
  >(() => {
    const groups = this.#pageGroups();
    const rows: (
      | { kind: 'group'; key: string; header: string; artist: string; count: number }
      | { kind: 'track'; key: string; track: LocalTrack; index: number }
    )[] = [];
    this.#pageRows().forEach((track, index) => {
      const group = groups[track.path];
      if (group?.isStart) {
        rows.push({
          kind: 'group',
          key: `g:${group.label}`,
          header: group.label,
          artist: track.album_artist || track.artist || '',
          count: group.count,
        });
      }
      rows.push({ kind: 'track', key: track.path, track, index: index + 1 });
    });
    return rows;
  });

  /** Ask for the next page once the table gets close to the bottom. */
  loadMore(): void {
    if (!this.paged() || this.#pageLoading()) {
      return;
    }
    if (this.#pageLoaded() >= this.#pageTotal()) {
      return;
    }
    void this.#loadPage(this.#pageLoaded(), false);
  }

  /** (Re)load a page; `reset` starts again from the first row. */
  async #loadPage(offset: number, reset: boolean): Promise<void> {
    const token = ++this.#pageToken.value;
    this.#pageLoading.set(true);
    // Same text the in-memory matcher uses: the typed filter plus the rating
    // pane's term, so both paths select the rows the pane promises.
    const parts = splitFilter(this.effectiveFilter());
    const groupBy = this.groupBy();
    const group = groupBy === 'artist' || groupBy === 'album' ? groupBy : undefined;
    try {
      const page = await this.#api.page({
        text: parts.text,
        title: parts.title,
        artist: parts.artist,
        album: parts.album,
        year: parts.year,
        rating: parts.rating,
        genres: expandGenre(this.genreGroups(), parts.genre),
        sort: this.sortKey() === 'rating' ? 'rating' : this.sortKey(),
        asc: this.sortAsc(),
        group,
        offset,
        limit: 200,
      });
      if (token !== this.#pageToken.value) {
        return;
      }
      const tracks = page.rows.map((row) => row.track);
      const groups: Record<string, { label: string; isStart: boolean; count: number }> = {};
      for (const row of page.rows) {
        if (row.group) {
          groups[row.track.path] = {
            label: row.group.label,
            isStart: row.group.is_start,
            count: row.group.count,
          };
        }
      }
      // Offset paging can repeat a row or skip one when the set changes under
      // the scroll: mergePage dedupes and reports drift.
      const merged = reset
        ? { rows: tracks, reset: false }
        : mergePage(this.#pageRows(), { rows: tracks, total: page.total }, this.#pageTotal());
      if (merged.reset) {
        this.#pageRows.set([]);
        this.#pageGroups.set({});
        this.#pageTotal.set(0);
        this.#pageLoaded.set(0);
        void this.#loadPage(0, true);
        return;
      }
      this.#pageTotal.set(page.total);
      this.#pageLoaded.set(merged.rows.length);
      this.#pageRows.set(merged.rows);
      this.#pageGroups.update((map) => (reset ? groups : { ...map, ...groups }));
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      if (token === this.#pageToken.value) {
        this.#pageLoading.set(false);
      }
    }
  }

  readonly flatRows = computed<
    (
      | { kind: 'group'; key: string; header: string; artist: string; count: number }
      | { kind: 'track'; key: string; track: LocalTrack; index: number }
    )[]
  >(() => {
    const rows: (
      | { kind: 'group'; key: string; header: string; artist: string; count: number }
      | { kind: 'track'; key: string; track: LocalTrack; index: number }
    )[] = [];
    for (const group of this.grouped()) {
      if (group.header) {
        rows.push({
          kind: 'group',
          key: `g:${group.header}`,
          header: group.header,
          artist: group.rows[0]?.artist ?? '',
          count: group.rows.length,
        });
      }
      group.rows.forEach((track, index) => {
        rows.push({ kind: 'track', key: track.path, track, index: index + 1 });
      });
    }
    return rows;
  });

  /** Rows of the album group that contains `track`, in disc/track order. */
  #albumRows(track: LocalTrack): LocalTrack[] {
    const group = this.grouped().find((g) => g.rows.includes(track));
    const rows = group ? [...group.rows] : [...this.sorted()];
    return rows.sort((a, b) => {
      const oa = (a.disc ?? 1) * 1000 + (a.track ?? 0);
      const ob = (b.disc ?? 1) * 1000 + (b.track ?? 0);
      return oa - ob || a.title.localeCompare(b.title);
    });
  }

  /** A click plays the album group in disc/track order, like MusicBee. */
  playTrack(track: LocalTrack): void {
    this.#lastRow = track.path;
    const albumContext = this.groupBy() === 'album';
    const list = albumContext ? this.#albumRows(track) : this.sorted();
    const index = list.indexOf(track);
    if (index >= 0) {
      this.#playList(list, index);
    }
  }

  readonly sorted = computed(() => {
    const key = this.sortKey();
    const dir = this.sortAsc() ? 1 : -1;
    const cols = this.colFilters();
    const colNeedle = (value: string) => value.trim().toLowerCase();
    // The filter text is resolved by the shared walk (`#rowsMatching`), so the
    // flat list and the album grouping never filter the library twice for the
    // same keystroke; what stays here are the extra narrowings this list owns
    // (columns, the column browser) and the sort.
    const rows: LocalTrack[] = [];
    for (const t of this.#rowsMatching(this.effectiveFilter())) {
      if (cols.title && !t.title.toLowerCase().includes(colNeedle(cols.title))) continue;
      if (cols.artist && !(t.artist ?? '').toLowerCase().includes(colNeedle(cols.artist))) continue;
      if (cols.album && !(t.album ?? '').toLowerCase().includes(colNeedle(cols.album))) continue;
      if (
        cols.genre &&
        !(t.genre ?? '').toLowerCase().includes(colNeedle(cols.genre)) &&
        !matchesHierarchy(this.genreGroups(), t.genre, cols.genre)
      ) {
        continue;
      }
      if (cols.year && !String(t.year ?? '').includes(cols.year.trim())) continue;
      if (cols.rating) {
        const min = Number(cols.rating);
        const value = this.ratings()[t.path] ?? 0;
        if (value < min) continue;
      }
      if (
        this.browserGenre() &&
        !matchesHierarchy(this.genreGroups(), t.genre, this.browserGenre())
      ) {
        continue;
      }
      if (this.browserArtist() && (t.artist ?? '').trim() !== this.browserArtist()) continue;
      if (this.browserAlbum() && (t.album ?? '').trim() !== this.browserAlbum()) continue;
      if (this.browserYear() && String(t.year ?? '') !== this.browserYear()) continue;
      rows.push(t);
    }
    return rows.sort((a, b) => {
      const va = this.cell(a, key);
      const vb = this.cell(b, key);
      if (typeof va === 'number' && typeof vb === 'number') {
        return (va - vb) * dir;
      }
      return compareByKey(String(va), String(vb)) * dir;
    });
  });

  private cell(track: LocalTrack, key: SortKey): string | number {
    switch (key) {
      case 'title':
        return track.title;
      case 'artist':
        return track.artist ?? '';
      case 'album':
        return track.album ?? '';
      case 'duration':
        return track.duration;
      case 'rating':
        return this.ratings()[track.path] ?? 0;
    }
  }

  sort(key: SortKey): void {
    if (this.sortKey() === key) {
      this.sortAsc.update((v) => !v);
    } else {
      this.sortKey.set(key);
      this.sortAsc.set(true);
    }
    localStorage.setItem('gm.sortKey', this.sortKey());
    localStorage.setItem('gm.sortAsc', this.sortAsc() ? '1' : '0');
  }

  /** Persist filter/group changes (called from template setters). */
  setFilter(value: string): void {
    this.filter.set(value);
    this.#tabState.setFilter(this.tabKey, value);
  }

  setGroupBy(value: 'none' | 'artist' | 'album' | 'genre' | 'letter'): void {
    this.groupBy.set(value);
    localStorage.setItem('gm.groupBy', value);
  }

  /**
   * Tabs destroy this view, so the artwork goes with it: memory follows what
   * is on screen instead of everywhere the user has been. The Rust cache makes
   * the next visit cheap.
   */
  ngOnDestroy(): void {
    this.#covers.clear();
  }

  constructor() {
    // Ctrl+A marks the rows the SURFACE ON SCREEN shows — the user's rule,
    // verified on a live 18685-track library: with an album's expander open in
    // the covers panel, "everything" was those tracks, not the library.
    let lastSelectAll = this.#ui.selectAllRequest();
    effect(() => {
      const request = this.#ui.selectAllRequest();
      if (request === lastSelectAll) {
        return;
      }
      lastSelectAll = request;
      this.selected.set(new Set(this.#selectableOnScreen().map((t) => t.path)));
    });

    // Dialogs hold the modal flag so Escape cancels them instead of navigating.
    effect((onCleanup) => {
      if (!this.editing() && !this.bulkEditing() && !this.playlistPicker()) {
        return;
      }
      this.#ui.pushModal();
      onCleanup(() => this.#ui.popModal());
    });

    // Once the router lands on the URL that carries the choice, the optimistic
    // value is no longer needed and the URL becomes the single source again.
    effect(() => {
      const view = this.#urlView();
      const pending = this.#pendingMode();
      if (pending && (view === pending || view === null)) {
        this.#pendingMode.set(null);
      }
      const display = this.#urlDisplay();
      const pendingDisplay = this.#pendingDisplay();
      if (pendingDisplay && (display === pendingDisplay || display === null)) {
        this.#pendingDisplay.set(null);
      }
    });

    // Paged list: any change of criteria reloads from the first row. The
    // signals read here are the inputs of the query — the effective filter
    // carries the typed text and the rating pane's term — so the effect re-runs
    // exactly when the page would be stale.
    effect(() => {
      if (!this.paged()) {
        return;
      }
      this.effectiveFilter();
      this.sortKey();
      this.sortAsc();
      this.groupBy();
      void this.#loadPage(0, true);
    });

    // Editing the genre hierarchy in Preferences refreshes the grouping here.
    effect(() => {
      this.#ui.genreGroupsVersion();
      this.reloadGenreGroups();
    });

    // Apply smart-playlist query params (filter + sort) when navigated to.
    const viewName = this.#route.snapshot.paramMap.get('name');
    if (viewName) {
      this.applyView(decodeURIComponent(viewName));
    }
    const params = this.#route.snapshot.queryParamMap;
    const filterParam = params.get('filter');
    if (filterParam) {
      this.filter.set(filterParam);
    }
    const sortParam = params.get('sort');
    if (sortParam === 'title' || sortParam === 'artist' || sortParam === 'album' || sortParam === 'duration') {
      this.sortKey.set(sortParam);
    }
    const ascParam = params.get('asc');
    if (ascParam !== null) {
      this.sortAsc.set(ascParam === '1');
    }

    // Smart-playlist deep link: evaluate rules server-side and show results.
    const smartParam = params.get('smart');
    if (smartParam) {
      this.loading.set(true);
      this.#playlists
        .runSmart(smartParam)
        .then((list) => this.tracks.set(list))
        .catch((err) => this.problem.set(String(err)))
        .finally(() => this.loading.set(false));

      // ?edit=1 loads the saved definition into the builder for updating.
      if (params.get('edit') === '1') {
        this.#playlists
          .listSmart()
          .then((all) => {
            const def = all.find((p) => p.id === smartParam);
            if (!def) {
              return;
            }
            this.editingSmartId.set(def.id);
            this.setFilter(def.filter);
            if (
              def.sort_key === 'title' ||
              def.sort_key === 'artist' ||
              def.sort_key === 'album' ||
              def.sort_key === 'duration'
            ) {
              this.sortKey.set(def.sort_key);
            }
            this.sortAsc.set(def.sort_asc);
            this.smartName.set(def.name);
            this.draftRules.set(def.rules.map((r) => ({ ...r })));
          })
          .catch((err) => this.problem.set(String(err)));
      }
    }

    // Alt+Enter anywhere in the app: open this file's tag dialog once the view
    // has the track in its library.
    effect(() => {
      const requested = this.#ui.editTagsRequest();
      if (!requested) {
        return;
      }
      const track = this.tracks().find((row) => row.path === requested);
      this.#ui.editTagsRequest.set(null);
      if (track) {
        this.startEdit(track);
      }
    });

    // Folder, scan, ratings and the folder watcher live in LocalLibrary now.
    void this.#library.start();
  }

  async saveSmartPlaylist(): Promise<void> {
    const name = this.smartName().trim();
    if (!name) {
      this.problem.set(this.i18n.t('local.smartNameRequired'));
      return;
    }
    const rules = this.draftRules().filter((r) => r.value.trim().length > 0);
    try {
      const editing = this.editingSmartId();
      if (editing) {
        await this.#playlists.updateSmart(
          editing,
          name,
          this.filter(),
          this.sortKey(),
          this.sortAsc(),
          rules,
        );
        this.editingSmartId.set(null);
        this.#router.navigate(['/local'], { queryParams: {} });
      } else {
        await this.#playlists.saveSmart(name, this.filter(), this.sortKey(), this.sortAsc(), rules);
      }
      this.smartName.set('');
      this.draftRules.set([]);
      this.smartSaved.set(true);
      setTimeout(() => this.smartSaved.set(false), 2500);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Leave edit mode without touching the saved smart playlist. */
  cancelSmartEdit(): void {
    this.editingSmartId.set(null);
    this.smartName.set('');
    this.draftRules.set([]);
    this.#router.navigate(['/local'], { queryParams: {} });
  }

  chooseFolder(): Promise<void> {
    return this.#library.chooseFolder();
  }

  scan(): Promise<void> {
    return this.#library.scan();
  }

  /** Manual re-scan (the panel menu button). */
  rescan(): Promise<void> {
    return this.#library.rescan();
  }

  /** Queue the folder starting at the clicked track (local playback mode). */
  playAt(index: number): void {
    this.#playList(this.sorted(), index);
  }

  #playList(list: LocalTrack[], index: number): void {
    if (!list[index]) {
      return;
    }
    this.#player.play(
      list.map((t) => ({
        id: t.path,
        title: t.title,
        // The queue must carry each track's own artist: the player falls back
        // to the queue context only when this is missing.
        artist: t.artist ?? null,
        duration: t.duration || undefined,
        replay_gain: t.replay_gain ?? null,
        album_replay_gain: t.album_replay_gain ?? null,
        album: t.album ?? null,
        genre: t.genre ?? null,
        year: t.year ?? null,
      })),
      index,
      list[index].artist ?? '',
      'local',
    );
  }

  /** Inline tag editing state (MusicBee-style quick edit). */
  readonly editing = signal<LocalTrack | null>(null);
  readonly editTitle = signal('');
  readonly editArtist = signal('');
  readonly editAlbum = signal('');
  readonly editGenre = signal('');
  readonly editAlbumArtist = signal('');
  readonly editYear = signal<number | null>(null);
  readonly editTrack = signal<number | null>(null);
  readonly editDisc = signal<number | null>(null);
  readonly editTrackTotal = signal<number | null>(null);
  readonly editDiscTotal = signal<number | null>(null);
  readonly editPublisher = signal('');
  readonly editComposer = signal('');
  readonly editConductor = signal('');
  readonly editComments = signal('');
  readonly editGrouping = signal('');
  readonly savingTags = signal(false);
  readonly stars = [1, 2, 3, 4, 5];

  /** Album art for the editor's left column, if the album has one. */
  readonly editCover = computed(() => {
    const album = this.editing()?.album;
    return album ? this.coverOfAlbum(album) : null;
  });

  /** Editor tab actually filled: every one of the five is a real surface. */
  readonly tagTab = signal<'properties' | 'tags' | 'sorting' | 'artwork' | 'settings'>('properties');

  /**
   * The Orden tab's three values (S8), seeded from the file by `#loadSorts`.
   *
   * The boxes open on what the file already carries, so an override written
   * earlier is visible — and emptying a box is how it is removed. Prefilling
   * never marks a field as touched (see `#touchedSorts`): a value the tab shows
   * but the user did not edit still goes out as silence, never as a clear.
   */
  readonly editTitleSort = signal('');
  readonly editArtistSort = signal('');
  readonly editAlbumSort = signal('');

  /**
   * Orden boxes the user actually typed into.
   *
   * Only these go into the patch: a value when the box has text, a `clear` name
   * when it was emptied. A box nobody touched is left out entirely, so a
   * prefilled value survives a save and a track whose sort tags could not be
   * read is never wiped by opening the tab.
   */
  readonly #touchedSorts = new Set<TagSortField>();

  /** Type into an Orden box: the field is now the user's to write or clear. */
  setSortField(field: TagSortField, value: string): void {
    this.#touchedSorts.add(field);
    if (field === 'titleSort') {
      this.editTitleSort.set(value);
    } else if (field === 'artistSort') {
      this.editArtistSort.set(value);
    } else {
      this.editAlbumSort.set(value);
    }
  }

  /** What one Orden box holds, by patch key (the template loops the three). */
  sortValue(field: TagSortField): string {
    if (field === 'titleSort') {
      return this.editTitleSort();
    }
    return field === 'artistSort' ? this.editArtistSort() : this.editAlbumSort();
  }

  /** Orden rows, in dialog order: patch key, label and the box's name. */
  readonly tagSortList: { field: TagSortField; label: string; input: string }[] = [
    { field: 'titleSort', label: 'tags.sortTitle', input: 'edit-title-sort' },
    { field: 'artistSort', label: 'tags.sortArtist', input: 'edit-artist-sort' },
    { field: 'albumSort', label: 'tags.sortAlbum', input: 'edit-album-sort' },
  ];

  /** The placeholder of an Orden box: the value the derived key comes from. */
  sortHint(field: TagSortField): string {
    const track = this.editing();
    if (!track) {
      return '';
    }
    return field === 'titleSort'
      ? (track.title ?? '')
      : field === 'artistSort'
        ? (track.album_artist ?? track.artist ?? '')
        : (track.album ?? '');
  }

  /**
   * Seed the three Orden boxes with the sort tags the file already carries.
   *
   * Without this the tab opened empty even for a file with an override, so a
   * value written earlier was invisible and could only be removed by typing
   * something and erasing it. The answer never marks a field as touched: the
   * value is shown, and saving without editing it still leaves the tag alone.
   *
   * A box the user already typed into keeps the user's word, and an answer that
   * lands after the dialog moved to another track is dropped — the same guard
   * as the artwork tab, so a late read can never paint on the new track.
   */
  async #loadSorts(path: string): Promise<void> {
    try {
      const sorts = await this.#tags.tagSorts(path);
      if (this.editing()?.path !== path) {
        return;
      }
      if (!this.#touchedSorts.has('titleSort')) {
        this.editTitleSort.set(sorts?.title ?? '');
      }
      if (!this.#touchedSorts.has('artistSort')) {
        this.editArtistSort.set(sorts?.artist ?? '');
      }
      if (!this.#touchedSorts.has('albumSort')) {
        this.editAlbumSort.set(sorts?.album ?? '');
      }
    } catch {
      // A file whose sort tags cannot be read keeps empty, untouched boxes: an
      // untouched box sends nothing, so opening the tab writes nothing.
    }
  }

  /**
   * Which fields the dialog shows (S6), a preference like every other: a plain
   * `TagFields` over `localStorage`, read when the view is built.
   */
  readonly tagFields = new TagFields();

  /** Label of each configurable field, in dialog order (i18n keys, not text). */
  readonly tagFieldList: { field: TagField; label: string }[] = [
    { field: 'title', label: 'tags.title' },
    { field: 'artist', label: 'tags.artist' },
    { field: 'albumArtist', label: 'tags.albumArtist' },
    { field: 'album', label: 'tags.album' },
    { field: 'year', label: 'tags.year' },
    { field: 'grouping', label: 'tags.grouping' },
    { field: 'track', label: 'tags.track' },
    { field: 'trackTotal', label: 'tags.trackTotal' },
    { field: 'disc', label: 'tags.disc' },
    { field: 'discTotal', label: 'tags.discTotal' },
    { field: 'publisher', label: 'tags.publisher' },
    { field: 'composer', label: 'tags.composer' },
    { field: 'conductor', label: 'tags.conductor' },
    { field: 'genre', label: 'tags.genre' },
    { field: 'comments', label: 'tags.comments' },
  ];

  /**
   * Embedded cover of the edited track, read from that file with
   * `local_cover`. Separate from `editCover` (the album answer the shared
   * store paints) because the artwork tab acts on one file: a track without a
   * picture must say so even when its album has one. It is re-read after every
   * write or removal, so the tab never shows a picture the file lost.
   */
  readonly editArtwork = signal<string | null>(null);

  /**
   * Rows of the Etiquetas tab (S7): the file's own tag items plus the pairs the
   * user is adding. Read once per opened track and kept in the component, so
   * switching tabs never loses an unsaved value.
   */
  readonly tagItems = signal<TagItemRow[]>([]);

  /** Why the items could not be read, or why a save was refused. */
  readonly tagItemsNote = signal<string | null>(null);

  /** Names the user removed from the list; sent as `customRemove` on save. */
  #removedTags: string[] = [];

  /** Ask one file for the tag items the fifteen fixed fields do not own. */
  async #loadTagItems(path: string): Promise<void> {
    try {
      const items = (await this.#tags.tagItems(path)) ?? [];
      // A newer edit (or a closed dialog) landed while this one was in flight.
      if (this.editing()?.path === path) {
        this.tagItems.set(items.map((item) => ({ ...item, fresh: false })));
      }
    } catch (err) {
      if (this.editing()?.path === path) {
        this.tagItems.set([]);
        this.tagItemsNote.set(String(err));
      }
    }
  }

  setTagItem(index: number, field: 'name' | 'value', text: string): void {
    this.tagItems.update((rows) =>
      rows.map((row, i) => (i === index ? { ...row, [field]: text } : row)),
    );
  }

  /** A new pair: name and value both typed, unlike the file's own items. */
  addTagItem(): void {
    this.tagItemsNote.set(null);
    this.tagItems.update((rows) => [...rows, { name: '', value: '', fresh: true }]);
  }

  /** Drop the row; an item that came from the file is remembered for removal. */
  removeTagItem(index: number): void {
    const row = this.tagItems()[index];
    if (!row) {
      return;
    }
    const name = row.name.trim();
    if (name && !row.fresh) {
      this.#removedTags.push(name);
    }
    this.tagItems.update((rows) => rows.filter((_, i) => i !== index));
  }

  /**
   * The custom half of the patch, or `null` when the save must stop.
   *
   * A blank row the user never filled is dropped silently; a value with no name
   * is refused (a nameless tag cannot be read back, so writing it would lose
   * the value), and the tab says why.
   */
  #customPatch(): Pick<TagPatchDto, 'custom' | 'customRemove'> | null {
    const rows = this.tagItems().filter((row) => row.name.trim() || row.value.trim());
    if (rows.some((row) => !row.name.trim())) {
      this.tagItemsNote.set(this.i18n.t('tags.nameRequired'));
      return null;
    }
    const custom = rows.map((row) => ({ name: row.name.trim(), value: row.value }));
    const kept = new Set(custom.map((item) => item.name));
    // A name that is both re-added and deleted stays, with the value the tab
    // shows: the engine applies removals before writes for the same reason, so
    // the row the user retyped is what the file keeps.
    const customRemove = [...new Set(this.#removedTags)].filter((name) => !kept.has(name));
    const patch: Pick<TagPatchDto, 'custom' | 'customRemove'> = {};
    if (custom.length) {
      patch.custom = custom;
    }
    if (customRemove.length) {
      patch.customRemove = customRemove;
    }
    return patch;
  }

  /** Online match or picked file, shown before anything is written. */
  readonly coverCandidate = signal<string | null>(null);

  /** A write or removal is in flight: the cover actions wait for it. */
  readonly savingCover = signal(false);

  /** What the artwork tab paints: the candidate while it exists, else the file's own. */
  readonly artworkPreview = computed(() => this.coverCandidate() ?? this.editArtwork());

  /** Ask one file for its embedded picture (the command the panels already use). */
  async #loadArtwork(path: string): Promise<void> {
    try {
      const uri = (await invoke('local_cover', { path })) as string | null;
      // A newer edit (or a closed dialog) landed while this one was in flight.
      if (this.editing()?.path === path) {
        this.editArtwork.set(uri ?? null);
      }
    } catch {
      if (this.editing()?.path === path) {
        this.editArtwork.set(null);
      }
    }
  }

  /**
   * Search the online lookup and preview what it found.
   *
   * Reuses `fetchCover` (one client, one disk cache, the same report on
   * failure). The edited fields win over the file's tags: the user is fixing
   * a wrong album name and expects the search to follow it.
   */
  async searchCover(): Promise<void> {
    const track = this.editing();
    if (!track) {
      return;
    }
    const album = this.editAlbum().trim() || (track.album ?? '').trim();
    const rows = [{ ...track, artist: this.editArtist().trim() || (track.artist ?? null) }];
    this.coverNote.set(null);
    const image = await this.fetchCover(album, rows);
    if (!image) {
      // Nothing found (or the lookup failed and reported itself): say that a
      // second click is not needed instead of leaving the tab silent.
      this.coverNote.set({
        text: this.i18n.t('cover.writeNoCover', { album }),
        failed: [],
      });
      return;
    }
    this.coverCandidate.set(image);
  }

  /** Pick a picture from disk and preview it, before it is written anywhere. */
  async pickCoverFile(): Promise<void> {
    if (this.savingCover()) {
      return;
    }
    this.coverNote.set(null);
    try {
      const picked = (await open({
        multiple: false,
        filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'gif'] }],
      })) as string | null;
      if (!picked) {
        return;
      }
      // Read only: the type is sniffed from the bytes, and nothing is written
      // until the user says where.
      this.coverCandidate.set(await this.#tags.readCoverFile(picked));
    } catch (err) {
      this.coverNote.set({ text: String(err), failed: [] });
    }
  }

  /**
   * Every file of the edited track's album, from the whole library (the list
   * may be filtered or page-limited, and "the album" is not what is painted).
   * Grouped the same way the panels group it, so the count matches the album.
   */
  #albumPaths(track: LocalTrack): string[] {
    const album = (track.album || 'Unknown Album').trim();
    const artist = (track.album_artist || track.artist || 'Unknown Artist').trim();
    const paths = this.tracks()
      .filter(
        (row) =>
          (row.album || 'Unknown Album').trim() === album &&
          (row.album_artist || row.artist || 'Unknown Artist').trim() === artist,
      )
      .map((row) => row.path);
    return paths.includes(track.path) ? paths : [track.path, ...paths];
  }

  /**
   * Write the previewed picture into this file or into the whole album.
   *
   * `replace: true`: choosing a picture is the user saying "this is the cover
   * now", so a file that already carries artwork is overwritten instead of
   * skipped. What the file really got is then re-read from disk.
   */
  async writeCover(scope: 'track' | 'album'): Promise<void> {
    const track = this.editing();
    const image = this.coverCandidate();
    if (!track || !image || this.savingCover()) {
      return;
    }
    const paths = scope === 'album' ? this.#albumPaths(track) : [track.path];
    const album = (track.album || 'Unknown Album').trim();
    this.savingCover.set(true);
    this.coverNote.set(null);
    try {
      const summary = await this.#tags.writeCovers(paths, image, true);
      this.coverNote.set({
        text: this.i18n.t('cover.writeSummary', {
          album,
          written: summary.written,
          skipped: summary.skipped,
          failed: summary.failed.length,
        }),
        failed: summary.failed,
      });
      if (summary.written > 0) {
        // Every surface of this album paints the picture that was just written.
        this.#covers.remember(track.album ?? '', image);
        // Per-file truth: an album write can fail on this very track.
        await this.#loadArtwork(track.path);
      }
    } catch (err) {
      this.coverNote.set({ text: String(err), failed: [] });
    } finally {
      this.savingCover.set(false);
    }
  }

  /** Remove the embedded picture from this file or from the whole album. */
  async removeCover(scope: 'track' | 'album'): Promise<void> {
    const track = this.editing();
    if (!track || this.savingCover()) {
      return;
    }
    const album = (track.album || 'Unknown Album').trim();
    const paths = scope === 'album' ? this.#albumPaths(track) : [track.path];
    // Irreversible write into the files: name what changes and how many.
    const question =
      scope === 'album'
        ? this.i18n.t('cover.removeConfirmAlbum', { count: paths.length, album })
        : this.i18n.t('cover.removeConfirmOne', { title: track.title });
    this.coverNote.set(null);
    if (!window.confirm(question)) {
      return;
    }
    this.savingCover.set(true);
    try {
      const summary = await this.#tags.removeCovers(paths);
      this.coverNote.set({
        text: this.i18n.t('cover.removeSummary', {
          album,
          written: summary.written,
          skipped: summary.skipped,
          failed: summary.failed.length,
        }),
        failed: summary.failed,
      });
      if (summary.written > 0) {
        this.coverCandidate.set(null);
        // Re-read instead of assuming: a batch can remove some and fail others.
        await this.#loadArtwork(track.path);
        // The album cards paint what the store holds, so an album-wide removal
        // that failed nowhere must leave the album without artwork. Clearing a
        // single track of twelve proves nothing about the other eleven, which
        // is why only the album scope touches the store. `forget` invalidates
        // instead of remembering "no artwork": after this external change the
        // files are the truth, so the cards ask again on the next render.
        if (scope === 'album' && summary.failed.length === 0) {
          // Same album spelling the cards key on (trimmed, with the same
          // fallback): a mismatch here would forget nothing at all.
          this.#covers.forget(album);
        }
      }
    } catch (err) {
      this.coverNote.set({ text: String(err), failed: [] });
    } finally {
      this.savingCover.set(false);
    }
  }

  /** Position of the edited track inside the visible list, for ← →. */
  readonly editPosition = computed(() => {
    const track = this.editing();
    if (!track) {
      return { index: -1, total: 0 };
    }
    const list = this.sorted();
    return { index: list.findIndex((row) => row.path === track.path), total: list.length };
  });

  stepEdit(delta: number): void {
    const { index } = this.editPosition();
    const list = this.sorted();
    const next = index + delta;
    if (index < 0 || next < 0 || next >= list.length) {
      return;
    }
    this.startEdit(list[next]);
  }

  /** Multi-selection for bulk tag editing. */
  readonly selected = signal<Set<string>>(new Set());
  readonly bulkEditing = signal(false);
  readonly bulkCount = computed(() => this.selected().size);

  /** Anchor for Shift+click: the last row the user touched. */
  #lastRow = '';

  /** Row the user clicked: marked, not playing (double click plays). */
  readonly activeRow = signal('');

  activateRow(path: string): void {
    this.activeRow.set(path);
    this.#lastRow = path;
    // A plain click selects that row and drops the rest, like a file manager.
    // It used to clear the selection instead of selecting the clicked row, so
    // the first click never entered the set and Ctrl+click started from the
    // second one — the user picked three rows and saw two.
    this.selected.set(new Set([path]));
  }

  /** Shift+click selects the `[anchor..path]` range, replacing the selection
      (the anchor does not move); Ctrl+Shift unions the range instead. */
  selectRange(path: string, additive = false): void {
    const list = this.sorted();
    const to = list.findIndex((track) => track.path === path);
    if (to < 0) {
      return;
    }
    const rows = list.map((track) => ({ path: track.path }));
    this.#rangeSelect(rows, path, additive);
  }

  toggleSelect(path: string): void {
    this.#lastRow = path;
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

  /** The bulk bar's own button: same rule as Ctrl+A, one truth. */
  selectAllVisible(): void {
    this.selected.set(new Set(this.#selectableOnScreen().map((t) => t.path)));
  }

  /** The tracks Ctrl+A may honestly claim: what the view on screen lists.
   *
   * The flat table shows the filtered library; the Album and Tracks panel
   * shows the open expander's tracks; the artists stack shows the opened
   * album's rows. Everywhere else the rows on screen are covers, not
   * tracks, and Ctrl+A selects nothing rather than the whole library.
   */
  #selectableOnScreen(): LocalTrack[] {
    if (this.viewMode() === 'list') {
      return this.sorted();
    }
    if (this.viewMode() === 'albumTracks') {
      return (this.expandedPanelAlbum()?.tracks ?? []) as LocalTrack[];
    }
    // Artists stack: the open album's rows, or nothing (covers are not
    // selectable tracks).
    const open = this.stackAlbum();
    if (this.viewMode() === 'artists' && open) {
      const album = this.collectionAlbums().find(
        (a) => a.key === open || a.title === open,
      );
      return (album?.tracks ?? []) as LocalTrack[];
    }
    return [];
  }

  clearSelection(): void {
    this.selected.set(new Set());
    this.bulkEditing.set(false);
  }

  // ---- playlists from the current selection ----

  readonly playlistPicker = signal(false);
  readonly pickerLists = signal<PickerPlaylist[]>([]);
  readonly playlistNote = signal<string | null>(null);
  /** Tracks the picker will act on (selection or a single row). */
  readonly pendingRefs = signal<LocalTrackRef[]>([]);

  /** Tracks currently checked, in the order they appear in the list. */
  #selectedTracks(): LocalTrack[] {
    const paths = this.selected();
    return this.sorted().filter((track) => paths.has(track.path));
  }

  #refOf(track: LocalTrack): LocalTrackRef {
    return {
      id: track.path,
      title: track.title,
      artist: track.artist ?? null,
      duration: track.duration ?? 0,
    };
  }


  /** `tracks` lets the row menu act on one song even with nothing selected. */
  async openPlaylistPicker(tracks?: LocalTrack[]): Promise<void> {
    const chosen = tracks ?? this.#selectedTracks();
    if (!chosen.length) {
      return;
    }
    this.pendingRefs.set(chosen.map((track) => this.#refOf(track)));
    this.playlistNote.set(null);
    try {
      const lists = (await this.#playlists.list()) ?? [];
      this.pickerLists.set(lists.map((p) => ({ id: p.id, name: p.name })));
      this.playlistPicker.set(true);
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async addSelectionToPlaylist(id: string): Promise<void> {
    const refs = this.pendingRefs();
    if (!refs.length) {
      return;
    }
    this.playlistPicker.set(false);
    try {
      // Tracks already in the playlist are skipped silently; the note reports
      // how many were actually added.
      const existing = (await this.#playlists.list()).find((p) => p.id === id);
      const have = new Set((existing?.tracks ?? []).map((t) => t.id));
      const fresh = refs.filter((ref) => !have.has(ref.id));
      if (!fresh.length) {
        this.playlistNote.set(
          this.i18n.t('playlists.added', { count: 0, name: existing?.name ?? '' }),
        );
        return;
      }
      const playlist = await this.#playlists.append(id, fresh);
      this.playlistNote.set(
        this.i18n.t('playlists.added', { count: fresh.length, name: playlist.name }),
      );
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async createPlaylistFromSelection(name: string): Promise<void> {
    const refs = this.pendingRefs();
    if (!refs.length) {
      return;
    }
    this.playlistPicker.set(false);
    try {
      const playlist = await this.#playlists.save(name, 'Local', refs);
      this.playlistNote.set(this.i18n.t('playlists.added', { count: refs.length, name: playlist.name }));
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  startBulkEdit(): void {
    if (this.bulkCount() === 0) {
      return;
    }
    this.editing.set(null);
    this.bulkEditing.set(true);
    // Bulk editing has no tabs: never open on a panel that is not rendered.
    this.tagTab.set('properties');
    this.editTitle.set('');
    this.editArtist.set('');
    this.editAlbum.set('');
    this.editGenre.set('');
    this.editAlbumArtist.set('');
    this.editYear.set(null);
    this.editTrack.set(null);
    this.editDisc.set(null);
    this.editTrackTotal.set(null);
    this.editDiscTotal.set(null);
    this.editPublisher.set('');
    this.editComposer.set('');
    this.editConductor.set('');
    this.editComments.set('');
    this.editGrouping.set('');
    // Bulk editing has no tabs, so it sends no custom list: an absent list is
    // "leave the file's own items alone".
    this.tagItems.set([]);
    this.tagItemsNote.set(null);
    this.#removedTags = [];
    // Orden is a tab of its own, so bulk mode (which has none) sends nothing.
    this.editTitleSort.set('');
    this.editArtistSort.set('');
    this.editAlbumSort.set('');
    this.#touchedSorts.clear();
  }

  startEdit(track: LocalTrack): void {
    this.bulkEditing.set(false);
    this.editing.set(track);
    this.tagTab.set('properties');
    this.coverNote.set(null);
    this.coverCandidate.set(null);
    // The album answer the shared store already holds, then this file's own
    // answer: a track without artwork must say so even if its album has one.
    this.editArtwork.set(this.editCover());
    void this.#loadArtwork(track.path);
    this.editTitle.set(track.title);
    this.editArtist.set(track.artist ?? '');
    this.editAlbum.set(track.album ?? '');
    this.editGenre.set(track.genre ?? '');
    this.editAlbumArtist.set(track.album_artist ?? '');
    this.editYear.set(track.year ?? null);
    this.editTrack.set(track.track ?? null);
    this.editDisc.set(track.disc ?? null);
    this.editTrackTotal.set(track.track_total ?? null);
    this.editDiscTotal.set(track.disc_total ?? null);
    this.editPublisher.set(track.publisher ?? '');
    this.editComposer.set(track.composer ?? '');
    this.editConductor.set(track.conductor ?? '');
    this.editComments.set(track.comments ?? '');
    this.editGrouping.set(track.grouping ?? '');
    // The tab's rows belong to the track that was just opened: read them from
    // this file, never from the previous one.
    this.tagItems.set([]);
    this.tagItemsNote.set(null);
    this.#removedTags = [];
    // Orden's boxes too: the sort tags belong to this file as well, and the
    // file's own answer seeds them so an existing override is visible and can
    // be emptied by name.
    this.editTitleSort.set('');
    this.editArtistSort.set('');
    this.editAlbumSort.set('');
    this.#touchedSorts.clear();
    void this.#loadTagItems(track.path);
    void this.#loadSorts(track.path);
  }

  cancelEdit(): void {
    this.editing.set(null);
    this.bulkEditing.set(false);
    this.tagItems.set([]);
    this.tagItemsNote.set(null);
    this.#removedTags = [];
    this.#touchedSorts.clear();
  }

  async saveEdit(): Promise<void> {
    this.savingTags.set(true);
    this.problem.set(null);
    try {
      // Only the fields the dialog shows go into the patch (S6): an absent key
      // means "leave that tag alone" on the engine side, so a hidden field is
      // never written back — and an empty one can never clear a tag the user
      // cannot see.
      const values: Record<TagField, string | number | null> = {
        title: this.editTitle().trim() || null,
        artist: this.editArtist().trim() || null,
        albumArtist: this.editAlbumArtist().trim() || null,
        album: this.editAlbum().trim() || null,
        year: this.editYear() ?? null,
        grouping: this.editGrouping().trim() || null,
        track: this.editTrack() ?? null,
        trackTotal: this.editTrackTotal() ?? null,
        disc: this.editDisc() ?? null,
        discTotal: this.editDiscTotal() ?? null,
        publisher: this.editPublisher().trim() || null,
        composer: this.editComposer().trim() || null,
        conductor: this.editConductor().trim() || null,
        genre: this.editGenre().trim() || null,
        comments: this.editComments().trim() || null,
      };
      // A field is written when it has a value and cleared **by name** when it
      // is empty (T5b): over IPC an explicit `null` and an absent key both
      // arrive as `None`, so sending `null` for an emptied field asked the
      // engine to leave the old tag alone and the save changed nothing.
      const sent: Record<string, string | number> = {};
      const clear: (TagField | TagSortField)[] = [];
      const bulk = this.bulkEditing();
      for (const field of TAG_FIELD_KEYS) {
        if (!this.tagFields.visible(field)) {
          continue;
        }
        const value = values[field];
        if (value === null) {
          // Bulk mode has no per-file prefill: there an empty box is the only
          // way to say "do not change this field", so it never clears — doing
          // otherwise would wipe every tag the user did not fill on every
          // selected file. The single-track dialog prefills from the library
          // row the scan read, so there an empty box really is the user
          // emptying it.
          if (!bulk) {
            clear.push(field);
          }
          continue;
        }
        sent[field] = value;
      }
      // The Orden tab (S8) writes the file's own sort tags. Only the boxes the
      // user typed into are sent: a prefilled box the user left alone is still
      // "leave it alone", and one they emptied is a clear — which is the only
      // way to remove an override the tab now shows.
      if (!bulk) {
        for (const field of TAG_SORT_KEYS) {
          if (!this.#touchedSorts.has(field)) {
            continue;
          }
          const value = this.sortValue(field).trim();
          if (value) {
            sent[field] = value;
          } else {
            clear.push(field);
          }
        }
      }
      const patch = sent as TagPatchDto;
      if (clear.length) {
        patch.clear = clear;
      }
      // The Etiquetas tab rides the same patch and the same command (S7). Its
      // rows are empty in bulk mode, so an absent list means "leave alone".
      if (!bulk) {
        const custom = this.#customPatch();
        if (!custom) {
          // Refused (a value with no name): stay on the tab that explains it.
          this.tagTab.set('tags');
          return;
        }
        Object.assign(patch, custom);
      }
      if (bulk) {
        const paths = [...this.selected()];
        const [updated, errors] = await this.#tags.editMany(paths, patch);
        if (errors.length) {
          this.problem.set(`${updated} updated, ${errors.length} failed — ${errors[0]}`);
        }
        this.clearSelection();
      } else {
        const track = this.editing();
        if (!track) {
          return;
        }
        await this.#tags.edit(track.path, patch);
        this.cancelEdit();
      }
      await this.scan(); // rescan picks the new tags
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.savingTags.set(false);
    }
  }

  fmtSize(bytes: number): string {
    const mb = bytes / (1024 * 1024);
    return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
  }


}
