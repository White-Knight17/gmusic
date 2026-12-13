import { Injectable, inject, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { LibraryStats, LocalApi, LocalPlaylistsApi, LocalRatingsApi, LocalTrack, ScanProgress } from './local';
import { logOnce } from './diagnostics';
import { sharedLibraryCache } from './local-library-cache';

/**
 * Local library state: the chosen folder, the scanned tracks, the ratings and
 * the folder watcher.
 *
 * Extracted from `LocalView` so the view only owns presentation (filters, sort,
 * selection). Scanning is coalesced here: one scan at a time with a single
 * queued follow-up, which is what keeps the inotify loop from restarting itself.
 */
@Injectable({ providedIn: 'root' })
export class LocalLibrary {
  readonly #api = inject(LocalApi);
  readonly #ratings = inject(LocalRatingsApi);
  readonly #playlists = inject(LocalPlaylistsApi);

  readonly folder = signal<string | null>(null);
  /** Every scanned folder; the first one doubles as the legacy `folder`. */
  readonly folders = signal<string[]>([]);
  readonly tracks = signal<LocalTrack[]>([]);
  readonly stats = signal<LibraryStats | null>(null);
  readonly ratings = signal<Record<string, number>>({});
  readonly loading = signal(false);
  /** Live snapshot while a background scan runs (null when idle). */
  readonly scanProgress = signal<ScanProgress | null>(null);
  readonly problem = signal<string | null>(null);

  #scanQueued = false;
  #started = false;

  /** Read the saved folder, stats and ratings; start the folder watcher. */
  async start(): Promise<void> {
    if (this.#started) {
      return;
    }
    this.#started = true;
    void this.#api.getStats().then((stats) => this.stats.set(stats)).catch(() => undefined);
    void this.#ratings
      .all()
      .then((map) => this.ratings.set(map ?? {}))
      .catch(() => undefined);

    const folders = (await this.#api.listFolders().catch(() => [] as string[])) ?? [];
    // An unreadable folder is not an empty library: the second one looks like a
    // successful start with nothing in it, so the failure has to be said.
    const legacy = folders.length
      ? null
      : await this.#api.getFolder().catch((err) => {
          this.problem.set(String(err));
          return null;
        });
    const resolved = folders.length > 0 ? folders : legacy ? [legacy] : [];
    this.folders.set(resolved);
    this.folder.set(resolved[0] ?? null);
    if (resolved.length) {
      // Startup is the only pass that may answer from the recorded folders: the
      // backend compares their mtimes and skips the walk when nothing changed.
      void this.#scan(false);
      void this.#playlists
        .watchLibrary()
        .catch((err) => logOnce('library.watch-failed', err));
    }

    await listen<null>('library-changed', () => {
      if (this.loading()) {
        this.#scanQueued = true;
        return;
      }
      void this.scan();
    }).catch((err) => logOnce('library.events-listen-failed', err));
  }

  /** Ask the user for another music folder and rescan everything. */
  async chooseFolder(): Promise<void> {
    this.problem.set(null);
    let picked: string | null;
    try {
      picked = await this.#api.pickFolder();
    } catch (err) {
      this.problem.set(String(err));
      return;
    }
    if (!picked) {
      return;
    }
    this.loading.set(true);
    try {
      const folders = (await this.#api.addFolder(picked)) ?? [];
      this.folders.set(folders);
      this.folder.set(folders[0] ?? null);
      await this.scan();
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.loading.set(false);
    }
  }

  /** Stop scanning one folder (the files stay on disk, untouched). */
  async removeFolder(folder: string): Promise<void> {
    try {
      const folders = (await this.#api.removeFolder(folder)) ?? [];
      this.folders.set(folders);
      this.folder.set(folders[0] ?? null);
      if (folders.length) {
        await this.scan();
      } else {
        this.tracks.set([]);
        this.stats.set(null);
      }
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /**
   * Rescan the folder; a request during a scan queues one follow-up.
   *
   * A scan triggered from the app (the panel menu, the watcher, a folder
   * change, a tag edit, a file moved to the trash) always takes the full pass:
   * rewriting a file in place keeps its directory's mtime, so only the walk
   * can see it.
   */
  async scan(): Promise<void> {
    return this.#scan(true);
  }

  /**
   * One scan pass. `force` is the intent, and the backend reads it as such:
   * `true` = walk the tree, `false` = the startup quick check may answer from
   * the folders it already recorded.
   */
  async #scan(force: boolean): Promise<void> {
    if (!this.folder()) {
      return;
    }
    this.problem.set(null);
    // Background scan with progress. Older backends / test mocks answer null,
    // in which case the synchronous read is the fallback: a resolved null is
    // "no background scan", not a failure, so only a rejection is an error.
    const started = force
      ? await invoke<ScanProgress | null>('start_scan', { force: true }).catch((err) => {
          this.problem.set(String(err));
          return null;
        })
      : await this.#api.startScan().catch(() => null);
    if (!started) {
      await this.#readTracks();
      return;
    }
    // A scan that is already over when the call returns is the quick check
    // answering "nothing changed": there is no banner to paint, just the rows.
    if (!started.running) {
      this.scanProgress.set(null);
      await this.#readTracks();
      return;
    }
    this.scanProgress.set(started);
    this.#pollScan();
  }

  /** Re-scan on demand (the panel menu button). */
  rescan(): Promise<void> {
    return this.scan();
  }

  cancelScan(): void {
    void this.#api.cancelScan();
  }

  async #readTracks(): Promise<void> {
    this.loading.set(true);
    try {
      // Read through the shared cache: the array every consumer sees is this
      // one, not a second copy of the whole library.
      const cache = sharedLibraryCache();
      cache.invalidateTracks();
      this.tracks.set(await cache.tracks());
      void this.#api.getStats().then((stats) => this.stats.set(stats)).catch(() => undefined);
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.loading.set(false);
    }
  }

  #pollTimer: ReturnType<typeof setInterval> | null = null;

  #pollScan(): void {
    if (this.#pollTimer) {
      return;
    }
    this.#pollTimer = setInterval(async () => {
      const progress = await this.#api
        .scanProgress()
        .catch((err) => {
          logOnce('library.scan-progress-poll-failed', err);
          return null;
        });
      if (!progress) {
        this.#stopPolling();
        return;
      }
      if (!progress.running) {
        this.#stopPolling();
        this.scanProgress.set(null);
        if (progress.finished) {
          await this.#readTracks();
        }
        return;
      }
      this.scanProgress.set(progress);
    }, 250);
  }

  #stopPolling(): void {
    if (this.#pollTimer) {
      clearInterval(this.#pollTimer);
      this.#pollTimer = null;
    }
  }

  rating(path: string): number {
    return this.ratings()[path] ?? 0;
  }

  /** Set (1-5) or clear (0) the stars of one track. */
  /** Rate the playing track by path (hotkeys only know the song id). */
  async ratePath(path: string, stars: number): Promise<void> {
    if (this.rating(path) === stars) {
      return;
    }
    await this.setRating({ path } as LocalTrack, stars);
  }

  async setRating(track: LocalTrack, stars: number): Promise<void> {
    const next = this.rating(track.path) === stars ? 0 : stars;
    const before = this.ratings();
    this.ratings.set({ ...before, [track.path]: next });
    try {
      await this.#ratings.set(track.path, next);
    } catch {
      this.ratings.set(before);
    }
  }
}
