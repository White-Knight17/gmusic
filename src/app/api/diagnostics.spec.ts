import { afterEach, describe, expect, it, vi } from 'vitest';
import { logOnce } from './diagnostics';

/**
 * `logOnce` is the renderer's bound: the same error path may fire as often as
 * it likes, and the console hears it once. Every test uses its own key because
 * the registry belongs to the session, not to the test.
 */
describe('logOnce', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('writes the first line for a key and reports it', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    expect(logOnce('test.first', 'boom')).toBe(true);
    expect(error).toHaveBeenCalledTimes(1);
  });

  it('is silent for a repeated key', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    logOnce('test.repeat', 'boom');
    for (let i = 0; i < 100; i += 1) {
      expect(logOnce('test.repeat', 'boom')).toBe(false);
    }
    expect(error).toHaveBeenCalledTimes(1);
  });

  it('does not silence a different key', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    logOnce('test.independent.one', 'first');
    expect(logOnce('test.independent.two', 'second')).toBe(true);
    expect(error).toHaveBeenCalledTimes(2);
    expect(error).toHaveBeenNthCalledWith(2, 'second');
  });

  it('forwards the arguments untouched', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const detail = { command: 'play_local_track', reason: 'no device' };
    logOnce('test.args', 'playback failed', detail, 503);
    expect(error).toHaveBeenCalledWith('playback failed', detail, 503);
  });
});
