import { describe, expect, it } from 'vitest';
import {
  applyOrder,
  nextIndexForCrossfade,
  restoreTail,
  sequentialOrder,
  shuffleTail,
} from './queue';
import type { Song } from './subsonic';

const song = (id: string): Song => ({ id, title: id });

describe('sequentialOrder', () => {
  it('is the identity permutation', () => {
    expect(sequentialOrder(0)).toEqual([]);
    expect(sequentialOrder(3)).toEqual([0, 1, 2]);
  });
});

describe('shuffleTail', () => {
  it('leaves the playing track and what already played in place', () => {
    const queue = ['a', 'b', 'c', 'd', 'e'].map(song);
    for (let round = 0; round < 20; round++) {
      const shuffled = shuffleTail(queue, 2);
      expect(shuffled.slice(0, 3).map((s) => s.id)).toEqual(['a', 'b', 'c']);
      expect(shuffled.map((s) => s.id).sort()).toEqual(['a', 'b', 'c', 'd', 'e']);
    }
  });

  it('shuffles everything when nothing is playing and never mutates the input', () => {
    const queue = ['a', 'b', 'c', 'd'].map(song);
    const shuffled = shuffleTail(queue, -1);
    expect(shuffled.map((s) => s.id).sort()).toEqual(['a', 'b', 'c', 'd']);
    expect(queue.map((s) => s.id)).toEqual(['a', 'b', 'c', 'd']);
  });

  it('is a no-op for a tail of one or none', () => {
    expect(shuffleTail(['a', 'b'].map(song), 0).map((s) => s.id)).toEqual(['a', 'b']);
    expect(shuffleTail([], 0)).toEqual([]);
  });
});

describe('restoreTail', () => {
  it('puts the not-yet-played entries back in the queued order', () => {
    const tail = ['e', 'c', 'd'].map(song);
    const snapshot = ['c', 'd', 'e'].map(song);
    expect(restoreTail(tail, snapshot).map((s) => s.id)).toEqual(['c', 'd', 'e']);
  });

  it('keeps entries the snapshot never saw at the end', () => {
    const tail = ['e', 'new', 'c', 'd'].map(song);
    const snapshot = ['c', 'd', 'e'].map(song);
    expect(restoreTail(tail, snapshot).map((s) => s.id)).toEqual(['c', 'd', 'e', 'new']);
  });

  it('matches repeated entries one by one', () => {
    const tail = ['x', 'y', 'x'].map(song);
    const snapshot = ['x', 'y', 'x'].map(song);
    expect(restoreTail(tail, snapshot).map((s) => s.id)).toEqual(['x', 'y', 'x']);
  });
});

describe('applyOrder', () => {
  const queue = ['a', 'b', 'c'].map(song);

  it('reorders a queue by a stored permutation', () => {
    expect(applyOrder(queue, [2, 0, 1]).map((s) => s.id)).toEqual(['c', 'a', 'b']);
  });

  it('ignores an unusable stored order instead of losing entries', () => {
    expect(applyOrder(queue, [0, 1]).map((s) => s.id)).toEqual(['a', 'b', 'c']);
    expect(applyOrder(queue, [0, 0, 2]).map((s) => s.id)).toEqual(['a', 'b', 'c']);
    expect(applyOrder(queue, [0, 1, 7]).map((s) => s.id)).toEqual(['a', 'b', 'c']);
  });
});

describe('crossfade target', () => {
  it('crossfades to the next entry, wrapping only with repeat all', () => {
    expect(nextIndexForCrossfade([0, 1, 2], 0, 'off')).toBe(1);
    expect(nextIndexForCrossfade([0, 1, 2], 2, 'off')).toBe(-1);
    expect(nextIndexForCrossfade([0, 1, 2], 2, 'all')).toBe(0);
    expect(nextIndexForCrossfade([0, 1, 2], 1, 'one')).toBe(1);
  });
});
