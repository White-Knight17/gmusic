/**
 * Play queue state: the queue itself, the current index and the (identity)
 * playback order.
 *
 * The queue **is** the play order (S3): aleatorio reorders it, so every edit
 * here is plain array surgery and `order` stays the identity the transport
 * walks. This is a plain class on purpose (no `@Injectable`, no `inject`): the
 * unit tests construct `PlayerService` directly, without booting an injector.
 * It never paints, starts or stops playback: the caller owns the audio side
 * effects.
 */

import { signal, type Signal } from '@angular/core';
import type { Song } from './subsonic';
import { QUEUE_KEY, applyOrder, sequentialOrder, type PersistedQueue } from './queue';

export type QueueSortKey = 'queue' | 'title' | 'artist' | 'album' | 'duration';

/**
 * Result of removing one entry:
 * - `empty` the queue is now empty and playback has to stop;
 * - `playing` the removed entry was the one on air, so the caller must start
 *   whatever now sits in its slot;
 * - `shifted` a non-playing entry went away (or nothing changed), the caller
 *   only has to persist the new state.
 */
export type RemoveOutcome = 'empty' | 'playing' | 'shifted';

export class QueueStore {
  readonly #queue = signal<Song[]>([]);
  readonly #index = signal(-1);
  readonly #order = signal<number[]>([]);

  readonly queue: Signal<Song[]> = this.#queue;
  readonly index: Signal<number> = this.#index;
  readonly order: Signal<number[]> = this.#order;

  /** Queue snapshot taken before the first sort, so "queue order" can undo it. */
  #queueBackup: { queue: Song[]; index: number } | null = null;

  /** Set the whole queue at once (play, restore, single-file playback). */
  replace(queue: Song[], index: number, order: number[]): void {
    this.#queue.set(queue);
    this.#index.set(index);
    this.#order.set(order);
  }

  /** Append to the end of the queue (MusicBee 'Add to queue'). */
  enqueue(song: Song): void {
    this.#queueBackup = null;
    const queue = [...this.#queue(), song];
    this.#queue.set(queue);
    this.#order.set(sequentialOrder(queue.length));
  }

  /** Insert right after the current track (MusicBee 'Play next'). */
  playNext(song: Song): void {
    this.#queueBackup = null;
    const queue = [...this.#queue()];
    const insertAt = Math.min(Math.max(this.#index() + 1, 0), queue.length);
    queue.splice(insertAt, 0, song);
    this.#queue.set(queue);
    this.#order.set(sequentialOrder(queue.length));
  }

  /** Move one queue entry (MusicBee-style reorder buttons). */
  move(from: number, to: number): void {
    const queue = [...this.#queue()];
    if (from < 0 || to < 0 || from >= queue.length || to >= queue.length || from === to) {
      return;
    }
    const [item] = queue.splice(from, 1);
    queue.splice(to, 0, item);
    const current = this.#index();
    let newIndex = current;
    if (current === from) {
      newIndex = to;
    } else if (from < current && to >= current) {
      newIndex = current - 1;
    } else if (from > current && to <= current) {
      newIndex = current + 1;
    }
    this.#queue.set(queue);
    this.#index.set(newIndex);
    this.#order.set(sequentialOrder(queue.length));
  }

  /**
   * Sort the queue (MusicBee "sort queue"): the playing track stays first and
   * everything after it is reordered. Sorting implies sequential playback.
   */
  sort(key: QueueSortKey, asc: boolean): void {
    if (key === 'queue') {
      // Back to the order the user queued: restore the pre-sort snapshot.
      const backup = this.#queueBackup;
      if (backup && backup.queue.length === this.#queue().length) {
        this.#queue.set(backup.queue);
        this.#index.set(backup.index);
        this.#order.set(sequentialOrder(backup.queue.length));
      }
      this.#queueBackup = null;
      return;
    }
    const queue = this.#queue();
    if (queue.length < 2) {
      return;
    }
    if (!this.#queueBackup) {
      this.#queueBackup = { queue: [...queue], index: this.#index() };
    }
    const currentIndex = this.#index();
    const current = currentIndex >= 0 ? queue[currentIndex] : undefined;
    const rest = queue.filter((_, i) => i !== currentIndex);
    const dir = asc ? 1 : -1;
    const value = (song: Song) => {
      switch (key) {
        case 'artist':
          return (song.artist ?? '').toLowerCase();
        case 'album':
          return (song.album ?? '').toLowerCase();
        case 'duration':
          return song.duration ?? 0;
        default:
          return song.title.toLowerCase();
      }
    };
    rest.sort((a, b) => {
      const va = value(a);
      const vb = value(b);
      if (typeof va === 'number' && typeof vb === 'number') {
        return (va - vb) * dir;
      }
      return String(va).localeCompare(String(vb)) * dir;
    });
    const sorted = current ? [current, ...rest] : rest;
    this.#queue.set(sorted);
    this.#index.set(current ? 0 : -1);
    this.#order.set(sequentialOrder(sorted.length));
  }

  /**
   * Remove one entry from the queue, keeping the current index coherent.
   * Pure: it mutates the queue, order and index, but starts/stops nothing.
   */
  remove(at: number): RemoveOutcome {
    this.#queueBackup = null;
    const queue = [...this.#queue()];
    if (at < 0 || at >= queue.length) {
      return 'shifted';
    }
    queue.splice(at, 1);
    this.#queue.set(queue);
    this.#order.set(sequentialOrder(queue.length));
    if (queue.length === 0) {
      return 'empty';
    }
    if (at < this.#index()) {
      this.#index.set(this.#index() - 1);
    } else if (at === this.#index()) {
      // Removed the playing track: the caller starts the new slot occupant.
      return 'playing';
    }
    return 'shifted';
  }

  /** Drop the queue and the current index (user stop). Leaves `order` as-is. */
  clear(): void {
    this.#queueBackup = null;
    this.#queue.set([]);
    this.#index.set(-1);
  }

  /** Snapshot queue/index/order/mode/artist so the next launch restores it. */
  persist(mode: 'local' | 'server', artist: string): void {
    const queue = this.#queue();
    if (!queue.length) {
      localStorage.removeItem(QUEUE_KEY);
      return;
    }
    const state: PersistedQueue = {
      queue: queue.slice(0, 500),
      index: this.#index(),
      mode,
      artist,
      order: this.#order(),
    };
    try {
      localStorage.setItem(QUEUE_KEY, JSON.stringify(state));
    } catch {
      // Quota exceeded: keep playing, just skip persistence.
    }
  }

  /**
   * Restore the previous session's queue without auto-playing it. Returns the
   * mode/artist the player must adopt, or `null` when there is nothing to
   * restore.
   *
   * An `order` saved by an older build (when shuffle was a hidden permutation)
   * is applied to the queue once, so the session resumes in the sequence it was
   * heard; from then on the queue is the order.
   */
  restore(): { mode: 'local' | 'server'; artist: string } | null {
    const raw = localStorage.getItem(QUEUE_KEY);
    if (!raw) {
      return null;
    }
    try {
      const state = JSON.parse(raw) as PersistedQueue;
      if (!Array.isArray(state.queue) || state.queue.length === 0) {
        localStorage.removeItem(QUEUE_KEY);
        return null;
      }
      const index = Number.isInteger(state.index) ? state.index : 0;
      if (!Array.isArray(state.order)) {
        this.replace(state.queue, index, sequentialOrder(state.queue.length));
        return { mode: state.mode, artist: state.artist ?? '' };
      }
      const playing = state.queue[index];
      const queue = applyOrder(state.queue, state.order);
      // The index followed the entries it pointed at, not the slot number.
      const at = playing ? queue.indexOf(playing) : index;
      this.replace(queue, at >= 0 ? at : index, sequentialOrder(queue.length));
      return { mode: state.mode === 'local' ? 'local' : 'server', artist: state.artist ?? '' };
    } catch {
      localStorage.removeItem(QUEUE_KEY);
      return null;
    }
  }
}
