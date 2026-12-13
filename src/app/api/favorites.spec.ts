import { beforeEach, describe, expect, it, vi } from 'vitest';
import { LocalFavoritesApi } from './favorites';

/**
 * Local favourites IPC contract (Rust: `commands/local.rs`, `favorites.rs`).
 *
 * The commands take an explicit value, never a flip, so what the app must
 * guarantee is what travels on the wire and what the cache shows after the
 * answer: camelCase args, the stored state and total from the returned tuple,
 * and an error that reaches the caller instead of a silent pretend-success.
 * No server is involved anywhere: these calls work on a machine that never
 * configured one (S4).
 */
const { invoke } = vi.hoisted(() => ({
  invoke: vi.fn((..._args: unknown[]) => Promise.resolve(undefined as unknown)),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke }));

beforeEach(() => {
  invoke.mockClear();
});

describe('LocalFavoritesApi', () => {
  it('reads the whole set with no arguments and caches it', async () => {
    invoke.mockResolvedValueOnce(['/music/a.flac', '/music/b.mp3']);
    const api = new LocalFavoritesApi();
    await api.refresh();
    expect(invoke).toHaveBeenCalledWith('local_favorites');
    expect(api.has('/music/a.flac')).toBe(true);
    expect(api.has('/music/other.mp3')).toBe(false);
    expect(api.total()).toBe(2);
  });

  it('marks with the explicit value in camelCase arguments', async () => {
    invoke.mockResolvedValueOnce([true, 1]);
    const api = new LocalFavoritesApi();
    const result = await api.set('/music/a.flac', true);
    expect(invoke).toHaveBeenCalledWith('set_local_favorite', {
      path: '/music/a.flac',
      favorite: true,
    });
    expect(result).toEqual({ favorite: true, total: 1 });
    expect(api.has('/music/a.flac')).toBe(true);
  });

  it('marking twice leaves one favourite', async () => {
    invoke.mockResolvedValue([true, 1]);
    const api = new LocalFavoritesApi();
    await api.set('/music/a.flac', true);
    await api.set('/music/a.flac', true);
    expect(api.paths().size).toBe(1);
    expect(api.total()).toBe(1);
  });

  it('unmarking a path that was never marked is not an error', async () => {
    invoke.mockResolvedValueOnce([false, 3]);
    const api = new LocalFavoritesApi();
    const result = await api.set('/music/gone.mp3', false);
    expect(result).toEqual({ favorite: false, total: 3 });
    expect(api.has('/music/gone.mp3')).toBe(false);
  });

  it('takes the total from the tuple, not from its own set', async () => {
    // The cache knows one path; the backend (a concurrent write elsewhere, a
    // set loaded before) answers four. The reported number is the file's.
    invoke.mockResolvedValueOnce(['/music/a.flac']);
    invoke.mockResolvedValueOnce([true, 4]);
    const api = new LocalFavoritesApi();
    await api.refresh();
    const result = await api.set('/music/b.mp3', true);
    expect(result.total).toBe(4);
    expect(api.total()).toBe(4);
  });

  it('surfaces a failing write and leaves the cache as it was', async () => {
    invoke.mockResolvedValueOnce([true, 1]);
    invoke.mockRejectedValueOnce('cannot write favorites.json');
    const api = new LocalFavoritesApi();
    await api.set('/music/a.flac', true);
    await expect(api.set('/music/a.flac', false)).rejects.toBe('cannot write favorites.json');
    // The failed unmark must not pretend: the path stays marked.
    expect(api.has('/music/a.flac')).toBe(true);
    expect(api.total()).toBe(1);
  });

  it('surfaces a failing read instead of answering "no favourites"', async () => {
    invoke.mockRejectedValueOnce('bad json');
    const api = new LocalFavoritesApi();
    await expect(api.refresh()).rejects.toBe('bad json');
    expect(api.total()).toBe(0);
    expect(api.has('/music/a.flac')).toBe(false);
  });

  it('loads once for every caller of ensureLoaded', async () => {
    invoke.mockResolvedValueOnce(['/music/a.flac']);
    const api = new LocalFavoritesApi();
    await Promise.all([api.ensureLoaded(), api.ensureLoaded()]);
    await api.ensureLoaded();
    const reads = invoke.mock.calls.filter((call) => call[0] === 'local_favorites');
    expect(reads).toHaveLength(1);
    expect(api.has('/music/a.flac')).toBe(true);
  });

  it('retries ensureLoaded after a failed read instead of staying empty forever', async () => {
    invoke.mockRejectedValueOnce('no rpc');
    invoke.mockResolvedValueOnce(['/music/a.flac']);
    const api = new LocalFavoritesApi();
    await expect(api.ensureLoaded()).rejects.toBe('no rpc');
    await api.ensureLoaded();
    expect(api.has('/music/a.flac')).toBe(true);
  });

  it('setAll writes one explicit value over the whole selection, in order', async () => {
    invoke.mockResolvedValueOnce([true, 1]);
    invoke.mockResolvedValueOnce([true, 2]);
    invoke.mockResolvedValueOnce([true, 3]);
    const api = new LocalFavoritesApi();
    const last = await api.setAll(['/a', '/b', '/c'], true);
    // Sequential, never parallel: each call read-modify-writes the same file.
    expect(invoke.mock.calls.map((call) => call[1])).toEqual([
      { path: '/a', favorite: true },
      { path: '/b', favorite: true },
      { path: '/c', favorite: true },
    ]);
    expect(last).toEqual({ favorite: true, total: 3 });
    expect(api.paths().size).toBe(3);
  });

  it('setAll keeps the paths it already applied when a later write fails', async () => {
    invoke.mockResolvedValueOnce([true, 1]);
    invoke.mockRejectedValueOnce('disk gone');
    const api = new LocalFavoritesApi();
    await expect(api.setAll(['/a', '/b'], true)).rejects.toBe('disk gone');
    expect(api.has('/a')).toBe(true);
    expect(api.has('/b')).toBe(false);
  });
});
