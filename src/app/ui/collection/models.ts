/** Shared shapes for the collection views (local library and Navidrome). */

import { formatTime } from '../format';

/** One album as the presentation layer needs it, whatever the source. */
export interface CollectionAlbum {
  /** Stable identity (local: `artist||album`, server: the album id). */
  key: string;
  title: string;
  artist: string;
  year?: number | null;
  genre?: string | null;
  /** Resolved cover URL / data URI, when the source has one. */
  cover?: string | null;
  /** Tracks are only present when the source can list them cheaply. */
  tracks?: CollectionTrack[];
  /** Tracks are still being fetched (server albums load one request at a time). */
  tracksLoading?: boolean;
  /**
   * Average ★ of its tracks, already measured by `averageRating` (one decimal).
   * Absent/null means "nothing rated": the card shows nothing, never a 0.0.
   */
  rating?: string | null;
}

export interface CollectionTrack {
  path: string;
  title: string;
  artist?: string | null;
  album?: string | null;
  disc?: number | null;
  track?: number | null;
  duration: number;
  year?: number | null;
  genre?: string | null;
}

/**
 * One table row resolved for painting.
 *
 * The table used to call a function per cell from its template —
 * `rating(track)`, `fmt(track.duration)`, `fileName(path)`, the cover lookup,
 * `config().selected.has(path)` — and every one of those reads the row state
 * record. On a 200-row page a single ★ invalidated thousands of bindings and
 * re-resolved them on the next pass. The owner of the data resolves this once
 * per page/filter/sort/state change; the table paints fields.
 */
export interface TrackRowView {
  title: string;
  /** File name of `path`, for the optional file column. */
  file: string;
  artist: string;
  album: string;
  /** Painted as-is: '' when the tag has no year. */
  year: string;
  genre: string;
  /** `m:ss`, already formatted ('' when the duration is unknown). */
  duration: string;
  /** 0..5 stars; the ★ column compares `star <= rating`. */
  rating: number;
  cover: string | null;
  selected: boolean;
  playing: boolean;
  /** The row the user just clicked: marked, not playing. */
  active: boolean;
  /** The owner flags this row (the Inbox's processed files). */
  flagged: boolean;
}

/** What one row needs from its owner to be resolved. Captured once, not per cell. */
export interface TrackRowState {
  ratings: Readonly<Record<string, number>>;
  selected: ReadonlySet<string>;
  playingPath: string;
  activePath: string;
  flagged?: ReadonlySet<string> | null;
  /** Artwork of the row's album; `null` when the art column is not painted. */
  cover?: ((album: string, path: string) => string | null) | null;
}

/** Every painted field of one row, resolved from the page's state. */
export function trackRowView(track: CollectionTrack, state: TrackRowState): TrackRowView {
  const album = (track.album ?? '').trim();
  return {
    title: track.title,
    file: track.path.split('/').pop() ?? track.path,
    artist: track.artist ?? '',
    album: track.album ?? '',
    year: track.year == null ? '' : String(track.year),
    genre: track.genre ?? '',
    duration: track.duration ? formatTime(track.duration) : '',
    rating: state.ratings[track.path] ?? 0,
    cover: album && state.cover ? state.cover(album, track.path) : null,
    selected: state.selected.has(track.path),
    playing: state.playingPath === track.path,
    active: state.activePath === track.path,
    flagged: state.flagged?.has(track.path) ?? false,
  };
}

export type ArtSize = 'small' | 'medium' | 'large';

/**
 * Artwork of one album, resolved where it is painted.
 *
 * The shared panels take a resolver instead of a pre-resolved `cover` string:
 * a template calls it per card, so the binding subscribes to that album's own
 * artwork signal and an arriving cover repaints one node instead of rebuilding
 * the album model.
 */
export type AlbumCoverResolver = (album: CollectionAlbum) => string | null;

/** Artwork of one album or artist by name (the rail knows names, not albums). */
export type NameCoverResolver = (name: string) => string | null;

/** Default for sources that resolve the artwork before building the album. */
export const albumCoverOf: AlbumCoverResolver = (album) => album.cover ?? null;

/** Two balanced columns, MusicBee style. */
export function splitColumns(tracks: CollectionTrack[]): {
  left: CollectionTrack[];
  right: CollectionTrack[];
} {
  const half = Math.ceil(tracks.length / 2);
  return { left: tracks.slice(0, half), right: tracks.slice(half) };
}

/** One group per disc, keeping the disc → track order. */
export function discGroups(tracks: CollectionTrack[]): {
  disc: number;
  multi: boolean;
  left: CollectionTrack[];
  right: CollectionTrack[];
}[] {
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
    .map(([disc, list]) => ({ disc, multi, ...splitColumns(list) }));
}

/**
 * True when every row the `narrower` filter text can match is also matched by
 * the `wider` one: `narrower` only added terms, or grew a term's needle.
 *
 * Why the collection layer needs it: a filter box is typed into one key at a
 * time, so a keystroke usually asks a narrower question than the previous one.
 * A view may therefore filter the rows its last text selected instead of the
 * whole library — but only when the new text is *provably* narrower, because a
 * wrong answer here silently drops rows.
 *
 * The rules follow the language `api/filter.ts` owns:
 * - every term is a conjunct (free text, `field:value`, `rating:expr`), so
 *   appending terms never widens a filter;
 * - a term whose needle contains the previous needle narrows it, because both
 *   free text (against the haystack) and a field value are matched with a
 *   case-insensitive `includes`;
 * - `rating:` is the exception: its expression is parsed, not substring-matched
 *   (`>=45` is not a narrowing of `>=4`), so only an identical term is trusted;
 * - a term that is not a recognized `field:value` is free text. Free text and a
 *   field value are matched against different things, so a token growing across
 *   that boundary (`title` → `title:x`) is not trusted either.
 */
export function filterNarrows(wider: string, narrower: string): boolean {
  const before = filterTerms(wider);
  const after = filterTerms(narrower);
  if (after.length < before.length) {
    return false;
  }
  for (let i = 0; i < before.length; i += 1) {
    if (!termContains(before[i], after[i])) {
      return false;
    }
  }
  return true;
}

/** The filter text split into terms the way `parseFilter` does it. */
function filterTerms(text: string): string[] {
  return (text ?? '').trim().toLowerCase().split(/\s+/).filter(Boolean);
}

/** The field names `api/filter.ts` recognizes before a colon. */
const FILTER_FIELDS = ['title', 'artist', 'album', 'genre', 'year', 'rating'];

/** A recognized `field:value` term; free text (and an empty value) is null. */
function fieldTerm(term: string): [string, string] | null {
  const colon = term.indexOf(':');
  if (colon <= 0 || colon === term.length - 1) {
    return null;
  }
  const field = term.slice(0, colon);
  return FILTER_FIELDS.includes(field) ? [field, term.slice(colon + 1)] : null;
}

/** `next` can only match rows `previous` matches, for one term. */
function termContains(previous: string, next: string): boolean {
  if (previous === next) {
    return true;
  }
  if (!next.includes(previous)) {
    return false;
  }
  const before = fieldTerm(previous);
  const after = fieldTerm(next);
  if (!before && !after) {
    // Both free text: the haystack match is a substring one.
    return true;
  }
  if (!before || !after || before[0] !== after[0]) {
    return false;
  }
  return before[0] !== 'rating';
}

/** Total playing time of a track list. */
export function totalDuration(tracks: CollectionTrack[]): number {
  return tracks.reduce((sum, track) => sum + track.duration, 0);
}

/**
 * Average ★ of an album's tracks, formatted with one decimal.
 *
 * Ratings are app-side and keyed by file path, so an album cannot carry them
 * on its tracks. Unrated files contribute nothing (they are not 0★: counting
 * them would understate the disc), and an album with no rated track returns
 * `null` so the caller paints nothing at all.
 */
export function averageRating(
  tracks: readonly CollectionTrack[] | undefined,
  ratings: Readonly<Record<string, number>>,
): string | null {
  let sum = 0;
  let rated = 0;
  for (const track of tracks ?? []) {
    const stars = ratings[track.path];
    // A cleared star can still sit in the in-memory map as 0 until reload.
    if (stars == null || stars <= 0) {
      continue;
    }
    sum += stars;
    rated += 1;
  }
  return rated ? (sum / rated).toFixed(1) : null;
}
