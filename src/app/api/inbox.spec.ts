import { beforeEach, describe, expect, it, vi } from 'vitest';
import { LocalFilesApi } from './local';

/**
 * Inbox IPC contract: one assertion per command name and argument shape.
 *
 * The inbox commands existed for a while with no screen, so nothing checked
 * them. A rename of a command, or a `snake_case` parameter leaking into the
 * invoke payload, now fails here instead of surfacing as a strict-invocation
 * error the first time the view opens.
 */
const { invoke } = vi.hoisted(() => ({
  invoke: vi.fn((..._args: unknown[]) => Promise.resolve(undefined)),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke }));

beforeEach(() => {
  invoke.mockClear();
});

describe('LocalFilesApi inbox', () => {
  it('asks for the newest 50 unprocessed entries by default', async () => {
    await new LocalFilesApi().inbox();
    expect(invoke).toHaveBeenCalledWith('inbox_entries', {
      limit: 50,
      includeProcessed: false,
    });
  });

  it('passes an explicit limit and the processed flag', async () => {
    await new LocalFilesApi().inbox(10, true);
    expect(invoke).toHaveBeenCalledWith('inbox_entries', {
      limit: 10,
      includeProcessed: true,
    });
  });

  it('marks the given paths processed', async () => {
    await new LocalFilesApi().markProcessed(['/a']);
    expect(invoke).toHaveBeenCalledWith('mark_inbox_processed', { paths: ['/a'] });
  });

  it('restores everything by sending an empty path list', async () => {
    await new LocalFilesApi().restoreProcessed();
    expect(invoke).toHaveBeenCalledWith('restore_inbox_processed', { paths: [] });
  });
});
