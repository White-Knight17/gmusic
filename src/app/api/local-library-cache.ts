import { invoke } from '@tauri-apps/api/core';
import type { LocalTrack } from './local';

/**
 * Session cache for the local library and the track ratings.
 *
 * Both are read by the Auto-DJ picker and the statistics view; caching them here
 * keeps the player service focused on playback. Nothing is persisted: a restart
 * (or `invalidate()`) re-reads from the backend.
 */
export class LocalLibraryCache {
  #tracks: LocalTrack[] | null = null;
  #ratings: Record<string, number> | null = null;

  /** Local files, read once per session. */
  async tracks(): Promise<LocalTrack[]> {
    if (this.#tracks) {
      return this.#tracks;
    }
    try {
      this.#tracks = (await invoke('list_local_tracks')) as LocalTrack[];
    } catch {
      this.#tracks = [];
    }
    return this.#tracks;
  }

  /** Path → stars (0-5). */
  async ratings(): Promise<Record<string, number>> {
    if (this.#ratings) {
      return this.#ratings;
    }
    try {
      this.#ratings = (await invoke('get_local_ratings')) as Record<string, number>;
    } catch {
      this.#ratings = {};
    }
    return this.#ratings;
  }

  /**
   * Adopt an array that was just read elsewhere, so the app holds ONE copy of
   * the library instead of one per consumer (two full copies of 18k tracks are
   * real memory, and the JSON parse garbage doubles too).
   */
  setTracks(tracks: LocalTrack[]): void {
    this.#tracks = tracks;
  }

  /** Forget the tracks only; ratings have their own invalidation. */
  invalidateTracks(): void {
    this.#tracks = null;
  }

  /** Drop both caches (library rescanned, ratings edited elsewhere). */
  invalidate(): void {
    this.#tracks = null;
    this.#ratings = null;
  }
}

/**
 * The app-wide library cache.
 *
 * A module singleton on purpose: `PlayerService` builds its collaborators
 * without DI so its unit tests can construct it directly, and every other
 * consumer must see the same array anyway.
 */
let shared: LocalLibraryCache | null = null;

export function sharedLibraryCache(): LocalLibraryCache {
  shared ??= new LocalLibraryCache();
  return shared;
}
