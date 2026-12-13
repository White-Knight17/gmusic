/**
 * Auto-DJ: pick what plays next when the queue runs out.
 *
 * Mirrors MusicBee's choices minus the Last.fm similarity service (we have no
 * external similarity data): random by track/album/artist, higher rated, or a
 * "different ↔ same artist" bias, with a gap before an artist can repeat.
 *
 * Pure and deterministic with an injected RNG so it can be tested.
 */

export interface DjTrack {
  path: string;
  title: string;
  artist?: string | null;
  album?: string | null;
  genre?: string | null;
  duration?: number;
}

export type DjSelection =
  | 'random-track'
  | 'random-album'
  | 'random-artist'
  | 'higher-rated'
  | 'artist-mix';

export interface DjState {
  /** Artists of the tracks that just played, oldest first. */
  recentArtists: string[];
  /** Genres of the tracks that just played, oldest first. */
  recentGenres: string[];
  /** Paths that played recently: never picked again. */
  recentPaths: string[];
}

export interface DjOptions {
  /** Tracks an artist must wait before it can repeat (0 = no restriction). */
  separation?: number;
  selection?: DjSelection;
  /**
   * `artist-mix` bias: -100 wants a different artist, +100 wants the same one,
   * 0 is a coin flip. Ignored by the other modes.
   */
  artistMix?: number;
  /** Path → stars (0-5) used by `higher-rated`. */
  ratings?: Record<string, number>;
}

function artistOf(track: DjTrack): string {
  return (track.artist ?? '').trim().toLowerCase();
}

function genreOf(track: DjTrack): string {
  return (track.genre ?? '').trim().toLowerCase();
}

function pickFrom<T>(list: T[], random: () => number): T | null {
  if (!list.length) {
    return null;
  }
  const index = Math.min(list.length - 1, Math.floor(random() * list.length));
  return list[Math.max(0, index)];
}

/** Pick the next track, or `null` when there is nothing left to play. */
export function pickNextTrack(
  candidates: DjTrack[],
  state: DjState,
  options: DjOptions = {},
  random: () => number = Math.random,
): DjTrack | null {
  if (!candidates.length) {
    return null;
  }
  const played = new Set(state.recentPaths);
  const pool = candidates.filter((track) => !played.has(track.path));
  if (!pool.length) {
    return null;
  }

  const separation = Math.max(0, options.separation ?? 0);
  const selection = options.selection ?? 'random-track';
  // Separation covers the tracks BEFORE the one that just finished: the artist
  // that is playing right now is the one a bias would want to repeat.
  const previousArtists = state.recentArtists.slice(0, -1);
  const avoided = new Set(
    (separation > 0 ? previousArtists.slice(-separation) : [])
      .map((artist) => artist.trim().toLowerCase())
      .filter(Boolean),
  );

  const allowed = pool.filter((track) => !avoided.has(artistOf(track)));
  // Never stop the music because every artist is inside the gap.
  const usable = allowed.length ? allowed : pool;
  const lastArtist = (state.recentArtists.at(-1) ?? '').trim().toLowerCase();

  const sameArtist = usable.filter((track) => lastArtist && artistOf(track) === lastArtist);
  const otherArtist = usable.filter((track) => artistOf(track) !== lastArtist);

  switch (selection) {
    case 'random-album': {
      const albums = new Map<string, DjTrack[]>();
      for (const track of usable) {
        const key = `${artistOf(track)}||${(track.album ?? '').trim().toLowerCase()}`;
        const list = albums.get(key) ?? [];
        list.push(track);
        albums.set(key, list);
      }
      const album = pickFrom([...albums.values()], random);
      return album ? pickFrom(album, random) : pickFrom(usable, random);
    }
    case 'random-artist': {
      const artists = new Map<string, DjTrack[]>();
      for (const track of usable) {
        const list = artists.get(artistOf(track)) ?? [];
        list.push(track);
        artists.set(artistOf(track), list);
      }
      const group = pickFrom([...artists.values()], random);
      return group ? pickFrom(group, random) : pickFrom(usable, random);
    }
    case 'higher-rated': {
      const ratings = options.ratings ?? {};
      const stars = (track: DjTrack) => ratings[track.path] ?? 0;
      const best = Math.max(...usable.map(stars));
      if (best <= 0) {
        return pickFrom(usable, random);
      }
      const top = usable.filter((track) => stars(track) === best);
      return pickFrom(top, random);
    }
    case 'artist-mix': {
      // -100 → always a different artist, +100 → always the same one.
      const sameBias = (Math.max(-100, Math.min(100, options.artistMix ?? 0)) + 100) / 200;
      const wantSame = random() < sameBias;
      const first = wantSame ? sameArtist : otherArtist;
      const second = wantSame ? otherArtist : sameArtist;
      return pickFrom(first, random) ?? pickFrom(second, random) ?? pickFrom(usable, random);
    }
    case 'random-track':
    default:
      return pickFrom(usable, random);
  }
}

/** Keep the rolling history bounded. */
export function pushRecent(list: string[], value: string, limit: number): string[] {
  const next = [...list, value];
  return next.length > limit ? next.slice(next.length - limit) : next;
}
