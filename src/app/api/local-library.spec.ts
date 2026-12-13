import { Injector, runInInjectionContext } from '@angular/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { LocalApi, LocalPlaylistsApi, LocalRatingsApi, type LocalTrack } from './local';
import { LocalLibrary } from './local-library';
import { sharedLibraryCache } from './local-library-cache';

/**
 * `LocalLibrary` tests: the error paths T4 names. Tauri IPC is mocked and the
 * service is built in an injection context over the real `LocalApi` classes,
 * so every assertion goes through the command the backend would answer.
 */
const { invoke, listeners } = vi.hoisted(() => ({
  invoke: vi.fn((..._args: unknown[]) => Promise.resolve(undefined as unknown)),
  listeners: new Map<string, ((event: { payload: unknown }) => void)[]>(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: (event: string, handler: (e: { payload: unknown }) => void) => {
    listeners.set(event, [...(listeners.get(event) ?? []), handler]);
    return Promise.resolve(() => undefined);
  },
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), save: vi.fn() }));

type Handler = (args?: unknown) => unknown;

/** Answer the IPC commands by name; anything unlisted resolves `undefined`. */
function backend(handlers: Record<string, Handler>): void {
  invoke.mockImplementation((command: unknown, args?: unknown) =>
    Promise.resolve(handlers[String(command)]?.(args)),
  );
}

/** The service as the app builds it: same classes, an injector underneath. */
function makeLibrary(): LocalLibrary {
  const injector = Injector.create({
    providers: [
      { provide: LocalApi, useValue: new LocalApi() },
      { provide: LocalRatingsApi, useValue: new LocalRatingsApi() },
      { provide: LocalPlaylistsApi, useValue: new LocalPlaylistsApi() },
    ],
  });
  return runInInjectionContext(injector, () => new LocalLibrary());
}

function track(path: string): LocalTrack {
  return { path, title: path, duration: 120 };
}

/** How many times one command reached the backend. */
function calls(command: string): number {
  return invoke.mock.calls.filter(([name]) => name === command).length;
}

/** Let every promise the start pass left in flight settle. */
const flush = (): Promise<void> => new Promise<void>((resolve) => setTimeout(resolve, 0));

const running = (overrides: Record<string, unknown> = {}) => ({
  running: true,
  scanned: 0,
  total: 4,
  failed: 0,
  current: '',
  finished: false,
  ...overrides,
});

beforeEach(() => {
  invoke.mockClear();
  listeners.clear();
  sharedLibraryCache().invalidate();
});

describe('LocalLibrary', () => {
  it('says so when the forced rescan is refused, and still reads the rows', async () => {
    backend({
      list_local_folders: () => ['/music'],
      library_stats: () => ({ files: 2, bytes: 64, duration_secs: 240 }),
      get_local_ratings: () => ({}),
      // The startup pass answers null (nothing to do); the forced one is refused.
      start_scan: (args) =>
        (args as { force?: boolean } | undefined)?.force
          ? Promise.reject(new Error('catalog locked'))
          : null,
      list_local_tracks: () => [track('/music/a.mp3'), track('/music/b.mp3')],
    });
    const library = makeLibrary();
    await library.start();
    await flush();
    expect(library.problem()).toBeNull();
    const reads = calls('list_local_tracks');

    await library.scan();

    // The refusal is the user's answer, not silence...
    expect(library.problem()).toContain('catalog locked');
    // ...and the synchronous read fallback still ran once more.
    expect(calls('list_local_tracks')).toBe(reads + 1);
    expect(library.tracks()).toHaveLength(2);
  });

  it('a forced scan that resolves null stays silent', async () => {
    backend({
      list_local_folders: () => ['/music'],
      library_stats: () => ({ files: 1, bytes: 32, duration_secs: 120 }),
      get_local_ratings: () => ({}),
      start_scan: () => null,
      list_local_tracks: () => [track('/music/a.mp3')],
    });
    const library = makeLibrary();
    await library.start();
    await flush();

    await library.scan();

    // Older backends and the test mocks answer null: not an error.
    expect(library.problem()).toBeNull();
    expect(library.tracks()).toHaveLength(1);
  });

  it('reports a folder read that failed at startup instead of an empty library', async () => {
    backend({
      list_local_folders: () => [],
      get_local_folder: () => Promise.reject(new Error('config unreadable')),
      library_stats: () => ({ files: 0, bytes: 0, duration_secs: 0 }),
      get_local_ratings: () => ({}),
    });
    const library = makeLibrary();

    await library.start();

    expect(library.problem()).toContain('config unreadable');
    expect(library.folders()).toEqual([]);
  });

  it('logs a failing scan-progress poll once, however many polls fail', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    // Only the interval is faked: the awaits of the test stay on real timers.
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      backend({
        list_local_folders: () => ['/music'],
        library_stats: () => ({ files: 1, bytes: 32, duration_secs: 120 }),
        get_local_ratings: () => ({}),
        start_scan: () => running(),
        scan_progress: () => Promise.reject(new Error('poll died')),
        list_local_tracks: () => [track('/music/a.mp3')],
      });
      const library = makeLibrary();
      await library.start();
      await flush();

      await vi.advanceTimersByTimeAsync(250);
      expect(error).toHaveBeenCalledTimes(1);

      // A second scan starts a second poll, and that one fails too. The
      // counts below are what prove it: without them, an early-returning
      // scan() would satisfy the console assertion without polling again.
      const pollsBefore = calls('scan_progress');
      await library.scan();
      await vi.advanceTimersByTimeAsync(250);

      expect(calls('scan_progress')).toBeGreaterThan(pollsBefore);
      expect(error).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
      error.mockRestore();
    }
  });
});
