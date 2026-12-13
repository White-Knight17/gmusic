import { Injectable, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';

/** What one write answered: the stored state of the path and the new total. */
export interface FavoriteResult {
  favorite: boolean;
  total: number;
}

/**
 * Local favourites (♥ app-side, Rust: `favorites.rs`).
 *
 * The set is cached in a signal so the transport bar and the row menu agree
 * without a second read: every write applies the value the backend stored, and
 * `refresh()` replaces the whole set from the command. Nothing here needs a
 * server — the sidecar `favorites.json` works on a machine that never
 * configured one (S4).
 */
@Injectable({ providedIn: 'root' })
export class LocalFavoritesApi {
  /** The favourite paths of this machine, mirrored from the last read/write. */
  readonly paths = signal<ReadonlySet<string>>(new Set());
  /** Total favourites, straight from the backend's answer. */
  readonly total = signal(0);

  /** The in-flight or finished first read, so bar and views share one. */
  #loading: Promise<void> | null = null;

  /** Read the stored set once per run; every caller awaits the same answer. */
  ensureLoaded(): Promise<void> {
    this.#loading ??= this.refresh().catch((err) => {
      // A failed read is retried by the next caller, not kept as "no favourites".
      this.#loading = null;
      throw err;
    });
    return this.#loading;
  }

  /** Read the stored set so later `has()` answers are true without a second round trip. */
  async refresh(): Promise<void> {
    const rows = (await invoke<string[]>('local_favorites')) ?? [];
    this.paths.set(new Set(rows));
    this.total.set(rows.length);
  }

  /** Is this path a favourite right now, per the cache? */
  has(path: string): boolean {
    return this.paths().has(path);
  }

  /**
   * Mark or unmark one path with an explicit value (never a flip, S7).
   *
   * The cache only moves when the backend confirms: a rejected write surfaces
   * the error and leaves the state the user can see untouched.
   */
  async set(path: string, favorite: boolean): Promise<FavoriteResult> {
    const [stored, count] = await invoke<[boolean, number]>('set_local_favorite', {
      path,
      favorite,
    });
    this.#apply(path, stored);
    this.total.set(count);
    return { favorite: stored, total: count };
  }

  #apply(path: string, favorite: boolean): void {
    const next = new Set(this.paths());
    if (favorite) {
      next.add(path);
    } else {
      next.delete(path);
    }
    this.paths.set(next);
  }

  /**
   * Write one explicit value over a whole selection (S8): the row menu marks
   * or unmarks every path with a single decision, never a per-row flip.
   *
   * Sequential on purpose: `favorites.json` is one sidecar the engine
   * read-modify-writes per call, so parallel writes would lose updates. A
   * failing write propagates; the cache keeps exactly what was applied.
   */
  async setAll(paths: string[], favorite: boolean): Promise<FavoriteResult | null> {
    let last: FavoriteResult | null = null;
    for (const path of paths) {
      last = await this.set(path, favorite);
    }
    return last;
  }
}
