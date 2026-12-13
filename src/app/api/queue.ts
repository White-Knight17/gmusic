/**
 * Queue algebra: the pure part of the play queue.
 *
 * The queue itself is the play order (S3): aleatorio reorders it instead of
 * keeping a hidden permutation of indices, so what the panel lists is what will
 * play and every edit (insert, remove, move, sort) is plain array surgery.
 * `order` survives only as the identity projection `next()`/`prev()` walk.
 * These functions are pure so they can be tested on their own;
 * `PlayerService` owns the signals and the audio.
 */

import type { Song } from './subsonic';

/** Identity order for a queue of `len` entries. */
export function sequentialOrder(len: number): number[] {
  return Array.from({ length: len }, (_, i) => i);
}

/**
 * The shuffled queue (S3). Aleatorio reorders the queue itself, so the panel
 * that lists it shows the real play order; `order` can stay the identity and a
 * queue edit never needs a hidden permutation kept coherent.
 *
 * The entries up to and including `index` keep their place — the track on air
 * and what already played never jump — and the rest is permuted. `index < 0`
 * shuffles everything (nothing is playing yet).
 */
export function shuffleTail<T>(items: readonly T[], index: number): T[] {
  const head = items.slice(0, Math.max(0, index + 1));
  const tail = items.slice(head.length);
  for (let i = tail.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [tail[i], tail[j]] = [tail[j], tail[i]];
  }
  return [...head, ...tail];
}

/**
 * Put the not-yet-played entries back in the order the user queued them.
 *
 * `tail` is what is left after the playing track and `snapshotTail` is the same
 * slice of the queue as it was before the shuffle. Entries the snapshot never
 * saw (queued while aleatorio was on) keep their relative place at the end, so
 * a restore can reorder but never lose or duplicate a track.
 */
export function restoreTail(tail: readonly Song[], snapshotTail: readonly Song[]): Song[] {
  const pending = new Map<string, number[]>();
  snapshotTail.forEach((song, at) => {
    const positions = pending.get(song.id);
    if (positions) {
      positions.push(at);
    } else {
      pending.set(song.id, [at]);
    }
  });
  const placed: { song: Song; at: number }[] = [];
  const extra: Song[] = [];
  for (const song of tail) {
    const at = pending.get(song.id)?.shift();
    if (at === undefined) {
      extra.push(song);
    } else {
      placed.push({ song, at });
    }
  }
  placed.sort((a, b) => a.at - b.at);
  return [...placed.map((entry) => entry.song), ...extra];
}

/**
 * Reorder a queue by a stored permutation — the `order` older sessions saved
 * when shuffle was a hidden permutation of indices. An order that is not a
 * permutation of these entries is ignored whole: a partial reorder would lose
 * a track.
 */
export function applyOrder<T>(items: readonly T[], order: readonly number[]): T[] {
  if (order.length !== items.length) {
    return [...items];
  }
  const seen = new Set<number>();
  const reordered: T[] = [];
  for (const at of order) {
    if (!Number.isInteger(at) || at < 0 || at >= items.length || seen.has(at)) {
      return [...items];
    }
    seen.add(at);
    reordered.push(items[at]);
  }
  return reordered;
}

/** Which queue index a crossfade should move to (-1 = let the track end). */
export function nextIndexForCrossfade(
  order: number[],
  index: number,
  repeat: 'off' | 'all' | 'one',
): number {
  if (repeat === 'one') {
    return index;
  }
  const pos = order.indexOf(index);
  if (pos >= 0 && pos + 1 < order.length) {
    return order[pos + 1];
  }
  if (repeat === 'all' && order.length > 0) {
    return order[0];
  }
  return -1;
}

/** Queue snapshot kept across launches (MusicBee restores the playlist). */
export const QUEUE_KEY = 'gm.queueState';

export interface PersistedQueue {
  queue: Song[];
  index: number;
  mode: 'local' | 'server';
  artist: string;
  order: number[];
}
