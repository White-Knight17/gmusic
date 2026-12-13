import { describe, expect, it } from 'vitest';
import type { LocalTrack } from './local';
import { buildMix } from './mixer';

const track = (path: string, artist: string, genre = 'Rock'): LocalTrack => ({
  path,
  title: path,
  artist,
  album_artist: artist,
  album: 'Album',
  genre,
  duration: 100,
});

/** Deterministic RNG (always the first element of the shuffled pool). */
const first = () => 0;

describe('buildMix', () => {
  it('returns the requested number of tracks without duplicates', () => {
    const library = Array.from({ length: 10 }, (_, i) => track(`t${i}`, `Artist ${i}`));
    const mix = buildMix(library, { count: 5, maxPerArtist: 0 }, first);
    expect(mix).toHaveLength(5);
    expect(new Set(mix.map((t) => t.path)).size).toBe(5);
  });

  it('respects the per-artist cap', () => {
    const library = [
      track('a1', 'A'),
      track('a2', 'A'),
      track('a3', 'A'),
      track('b1', 'B'),
      track('c1', 'C'),
    ];
    const mix = buildMix(library, { count: 10, maxPerArtist: 1 }, first);
    const artists = mix.map((t) => t.artist);
    expect(artists.filter((a) => a === 'A')).toHaveLength(1);
    expect(mix).toHaveLength(3);
  });

  it('filters by the seed text', () => {
    const library = [track('a', 'Daft Punk', 'Electronic'), track('b', 'Ado', 'Jazz')];
    const mix = buildMix(library, { count: 5, maxPerArtist: 0, seed: 'electronic' }, first);
    expect(mix.map((t) => t.path)).toEqual(['a']);
  });

  it('spreads artists so neighbours differ when possible', () => {
    const library = [
      track('a1', 'A'),
      track('a2', 'A'),
      track('b1', 'B'),
      track('b2', 'B'),
    ];
    const mix = buildMix(library, { count: 4, maxPerArtist: 0 }, first);
    for (let i = 1; i < mix.length; i++) {
      expect(mix[i].artist).not.toBe(mix[i - 1].artist);
    }
  });

  it('handles an empty library and a zero count', () => {
    expect(buildMix([], { count: 5, maxPerArtist: 2 }, first)).toEqual([]);
    expect(buildMix([track('a', 'A')], { count: 0, maxPerArtist: 2 }, first)).toHaveLength(1);
  });
});
