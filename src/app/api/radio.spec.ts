import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  addFavorite,
  createServerStation,
  deleteServerStation,
  listFavorites,
  listServerStations,
  removeFavorite,
  updateServerStation,
} from './radio';

/**
 * Radio IPC contract: one assertion per command name and argument shape.
 *
 * This is the test the feature was missing: the server CRUD commands were
 * registered in Rust and never invoked from the app, and nothing noticed. A
 * rename of a command or of a `snake_case` parameter now fails here instead of
 * surfacing as a strict-invocation error at runtime.
 */
const { invoke } = vi.hoisted(() => ({
  invoke: vi.fn((..._args: unknown[]) => Promise.resolve(undefined)),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke }));

beforeEach(() => {
  invoke.mockClear();
});

describe('radio server stations', () => {
  it('lists the stations stored on the server', async () => {
    await listServerStations();
    expect(invoke).toHaveBeenCalledWith('get_radio_stations');
  });

  it('creates a station with camelCase arguments', async () => {
    await createServerStation('Jazz FM', 'http://stream.example/jazz');
    expect(invoke).toHaveBeenCalledWith('create_radio_station', {
      name: 'Jazz FM',
      streamUrl: 'http://stream.example/jazz',
    });
  });

  it('updates a station by id', async () => {
    await updateServerStation('r1', 'Jazz FM 2', 'http://stream.example/jazz2');
    expect(invoke).toHaveBeenCalledWith('update_radio_station', {
      id: 'r1',
      name: 'Jazz FM 2',
      streamUrl: 'http://stream.example/jazz2',
    });
  });

  it('deletes a station by id', async () => {
    await deleteServerStation('r1');
    expect(invoke).toHaveBeenCalledWith('delete_radio_station', { id: 'r1' });
  });
});

describe('local radio favourites', () => {
  it('list, add and remove use their own commands', async () => {
    await listFavorites();
    await addFavorite('Jazz FM', 'http://stream.example/jazz');
    await removeFavorite('f1');

    expect(invoke).toHaveBeenNthCalledWith(1, 'list_radio_favorites');
    expect(invoke).toHaveBeenNthCalledWith(2, 'add_radio_favorite', {
      name: 'Jazz FM',
      url: 'http://stream.example/jazz',
    });
    expect(invoke).toHaveBeenNthCalledWith(3, 'remove_radio_favorite', { id: 'f1' });
  });
});
