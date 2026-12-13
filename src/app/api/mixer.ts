import type { LocalTrack } from './local';

/**
 * Playlist Mixer: build a playlist from the library with spread rules.
 *
 * MusicBee's mixer spreads artists/genres instead of playing five tracks from
 * the same album in a row. These rules are the useful subset we can honour
 * without an external similarity service:
 * - never the same track twice;
 * - at most `maxPerArtist` tracks per artist;
 * - afterwards, spread the list so consecutive tracks differ in artist when
 *   possible.
 *
 * Pure and deterministic with an injected RNG, so it can be tested.
 */

export interface MixOptions {
  count: number;
  /** 0 = no limit. */
  maxPerArtist: number;
  /** Optional text: keeps only tracks whose artist/genre/album matches. */
  seed?: string;
}

const artistOf = (track: LocalTrack): string =>
  (track.album_artist || track.artist || '').trim().toLowerCase();

function shuffle<T>(list: T[], random: () => number): T[] {
  const copy = [...list];
  for (let i = copy.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [copy[i], copy[j]] = [copy[j], copy[i]];
  }
  return copy;
}

/** Spread the list so two neighbours rarely share an artist. */
function spread(list: LocalTrack[], random: () => number): LocalTrack[] {
  const pending = [...list];
  const out: LocalTrack[] = [];
  let last = '';
  while (pending.length) {
    const candidates = pending.filter((track) => artistOf(track) !== last);
    const pool = candidates.length ? candidates : pending;
    const index = Math.floor(random() * pool.length);
    const [next] = pool.splice(Math.min(index, pool.length - 1), 1);
    out.push(next);
    pending.splice(pending.indexOf(next), 1);
    last = artistOf(next);
  }
  return out;
}

export function buildMix(
  tracks: LocalTrack[],
  options: MixOptions,
  random: () => number = Math.random,
): LocalTrack[] {
  const count = Math.max(1, Math.round(options.count));
  const cap = Math.max(0, Math.round(options.maxPerArtist));
  const seed = (options.seed ?? '').trim().toLowerCase();

  const pool = tracks.filter((track) => {
    if (!seed) {
      return true;
    }
    const haystack = [track.artist, track.album_artist, track.album, track.genre, track.title]
      .filter((part): part is string => !!part)
      .join(' ')
      .toLowerCase();
    return haystack.includes(seed);
  });

  const seen = new Set<string>();
  const perArtist = new Map<string, number>();
  const picked: LocalTrack[] = [];
  for (const track of shuffle(pool, random)) {
    if (picked.length >= count) {
      break;
    }
    if (seen.has(track.path)) {
      continue;
    }
    const artist = artistOf(track);
    const used = perArtist.get(artist) ?? 0;
    if (cap > 0 && artist && used >= cap) {
      continue;
    }
    seen.add(track.path);
    perArtist.set(artist, used + 1);
    picked.push(track);
  }

  return spread(picked, random);
}
