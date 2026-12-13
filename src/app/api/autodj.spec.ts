import { describe, expect, it } from 'vitest';
import { DjState, DjOptions, DjTrack, pickNextTrack, pushRecent } from './autodj';

const track = (path: string, artist: string, album = 'Record', genre = 'Rock'): DjTrack => ({
  path,
  title: path,
  artist,
  album,
  genre,
  duration: 60,
});

const state = (
  recentArtists: string[],
  recentPaths: string[] = [],
  recentGenres: string[] = [],
): DjState => ({ recentArtists, recentGenres, recentPaths });

/** Deterministic RNG: always the first element of the chosen tier. */
const first = () => 0;

const pick = (candidates: DjTrack[], st: DjState, opts: DjOptions = {}, rng = first) =>
  pickNextTrack(candidates, st, opts, rng);

describe('pickNextTrack', () => {
  it('returns null when there is nothing to play', () => {
    expect(pick([], state([]))).toBeNull();
  });

  it('never replays a track that already played', () => {
    const candidates = [track('a', 'A'), track('b', 'B')];
    expect(pick(candidates, state([], ['a']))?.path).toBe('b');
    expect(pick(candidates, state([], ['a', 'b']))).toBeNull();
  });

  it('respects the gap before an artist can repeat', () => {
    const candidates = [track('a2', 'A'), track('c', 'C')];
    // A played, then B is playing: with gap 2 the pick cannot be A.
    expect(pick(candidates, state(['A', 'B']), { separation: 2 })?.path).toBe('c');
  });

  it('relaxes the gap instead of stopping the music', () => {
    expect(pick([track('a2', 'A')], state(['A', 'B']), { separation: 3 })?.path).toBe('a2');
  });

  it('picks a whole album at a time when asked by album', () => {
    const candidates = [
      track('a1', 'A', 'One'),
      track('a2', 'A', 'One'),
      track('b1', 'B', 'Two'),
    ];
    const chosen = pick(candidates, state([]), { selection: 'random-album' }, () => 0.99);
    const album = candidates.filter((c) => c.album === chosen?.album);
    expect(album.map((c) => c.path)).toContain(chosen?.path);
    expect(chosen?.album).toBe('Two');
  });

  it('picks by artist when asked by artist', () => {
    const candidates = [track('a1', 'A'), track('a2', 'A'), track('b1', 'B')];
    const chosen = pick(candidates, state([]), { selection: 'random-artist' }, () => 0.99);
    expect(chosen?.artist).toBe('B');
  });

  it('prefers the highest rated tracks', () => {
    const candidates = [track('low', 'A'), track('high', 'B')];
    const ratings = { low: 1, high: 5 };
    expect(pick(candidates, state([]), { selection: 'higher-rated', ratings })?.path).toBe('high');
  });

  it('falls back to random when nothing is rated', () => {
    const candidates = [track('one', 'A'), track('two', 'B')];
    expect(pick(candidates, state([]), { selection: 'higher-rated', ratings: {} })?.path).toBe(
      'one',
    );
  });

  it('honours the different/same artist bias', () => {
    const candidates = [track('a2', 'A'), track('b1', 'B')];
    // +100 = always the same artist that is playing.
    expect(pick(candidates, state(['A']), { selection: 'artist-mix', artistMix: 100 })?.path).toBe(
      'a2',
    );
    // -100 = always a different one.
    expect(pick(candidates, state(['A']), { selection: 'artist-mix', artistMix: -100 })?.path).toBe(
      'b1',
    );
  });

  it('is deterministic for a fixed rng', () => {
    const candidates = [track('a', 'A'), track('b', 'B'), track('c', 'C')];
    const half = () => 0.5;
    expect(pick(candidates, state([]), {}, half)?.path).toBe(
      pick(candidates, state([]), {}, half)?.path,
    );
  });
});

describe('pushRecent', () => {
  it('keeps only the newest entries', () => {
    expect(pushRecent(['a', 'b'], 'c', 2)).toEqual(['b', 'c']);
    expect(pushRecent([], 'a', 2)).toEqual(['a']);
  });
});
