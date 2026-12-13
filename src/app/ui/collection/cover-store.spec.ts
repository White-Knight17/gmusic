import { computed } from '@angular/core';
import { describe, expect, it } from 'vitest';
import { CoverStore, THUMB_PX_SMALL } from './cover-store';

/** Fake Tauri invoker: records calls and answers from a table. */
function fakeInvoke(answers: Record<string, unknown> = {}) {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const invoke = (command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
    return Promise.resolve(answers[command] ?? null);
  };
  return { invoke, calls, of: (command: string) => calls.filter((call) => call.command === command) };
}

/** Let the pending microtasks settle. */
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('CoverStore', () => {
  it('asks once and paints on the next read', async () => {
    const fake = fakeInvoke({ local_cover: 'data:image/png;base64,AA' });
    const store = new CoverStore(fake.invoke);

    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    await flush();

    expect(store.cover('Best', '/m/01.flac')).toBe('data:image/png;base64,AA');
    expect(fake.of('local_cover')).toHaveLength(1);
  });

  it('never asks twice for the same album while the answer is in flight', () => {
    const fake = fakeInvoke();
    const store = new CoverStore(fake.invoke);

    store.cover('Best', '/m/01.flac');
    store.cover('Best', '/m/02.flac');
    store.cover('Best', '/m/03.flac');

    expect(fake.of('local_cover')).toHaveLength(1);
  });

  it('falls back to the online lookup when the file has no artwork', async () => {
    const fake = fakeInvoke({ local_cover: null, download_cover: 'data:image/jpeg;base64,BB' });
    const store = new CoverStore(fake.invoke);

    store.cover('Best', '/m/01.flac', 'Ado');
    await flush();
    await flush();

    expect(fake.of('download_cover')).toHaveLength(1);
    expect(fake.of('download_cover')[0].args).toEqual({ artist: 'Ado', album: 'Best' });
    expect(store.cover('Best', '/m/01.flac')).toBe('data:image/jpeg;base64,BB');
  });

  it('does not go online when the preference is off', async () => {
    const fake = fakeInvoke({ local_cover: null });
    const store = new CoverStore(fake.invoke, () => false);

    store.cover('Best', '/m/01.flac', 'Ado');
    await flush();

    expect(fake.of('download_cover')).toHaveLength(0);
  });

  it('caches "no artwork" so the file is not read again', async () => {
    const fake = fakeInvoke({ local_cover: null });
    const store = new CoverStore(fake.invoke, () => false);

    store.cover('Best', '/m/01.flac');
    await flush();
    store.cover('Best', '/m/01.flac');

    expect(fake.of('local_cover')).toHaveLength(1);
    expect(store.cover('Best', '/m/01.flac')).toBeNull();
  });

  it('retries a rejected read a bounded number of times, then gives up', async () => {
    const calls: string[] = [];
    const store = new CoverStore(() => {
      calls.push('local_cover');
      return Promise.reject(new Error('the drive is asleep'));
    });
    store.retryDelayMs = 0;

    store.cover('Best', '/m/01.flac');
    await flush();
    // 1 ask + MAX_RETRIES retries, then the stable negative: bounded, never a loop.
    for (let i = 0; i <= CoverStore.MAX_RETRIES; i++) {
      await flush();
    }

    expect(calls).toHaveLength(1 + CoverStore.MAX_RETRIES);
    // The negative is sticky now: re-reading the same album asks nothing.
    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    await flush();
    expect(calls).toHaveLength(1 + CoverStore.MAX_RETRIES);
  });

  it('paints a cover that only answers after a transient failure', async () => {
    // The drive was unmounted when the first ask landed (the backend answers
    // `Err`), and it woke up before the retry.
    let calls = 0;
    const store = new CoverStore(() => {
      calls += 1;
      return calls === 1
        ? Promise.reject(new Error('not readable'))
        : Promise.resolve('data:image/png;base64,AA');
    });
    store.retryDelayMs = 0;

    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    await flush();
    await flush();
    expect(store.cover('Best', '/m/01.flac')).toBe('data:image/png;base64,AA');
    expect(calls).toBe(2);
  });

  it('does not retry a null answer: no artwork is stable, not transient', async () => {
    const fake = fakeInvoke({ local_cover: null });
    const store = new CoverStore(fake.invoke);
    store.retryDelayMs = 0;

    store.cover('Best', '/m/01.flac');
    for (let i = 0; i <= CoverStore.MAX_RETRIES + 1; i++) {
      await flush();
    }

    expect(fake.of('local_cover')).toHaveLength(1);
  });

  it('cancels a scheduled retry when the view is torn down', async () => {
    let calls = 0;
    const store = new CoverStore(() => {
      calls += 1;
      return Promise.reject(new Error('not readable'));
    });
    store.retryDelayMs = 0;

    store.cover('Best', '/m/01.flac');
    await flush();
    store.clear();
    for (let i = 0; i <= CoverStore.MAX_RETRIES + 1; i++) {
      await flush();
    }
    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    // The ask that ran after the clear is the re-read the new paint asked for:
    // the cancelled timer never fired a stale retry.
    expect(calls).toBe(2);
  });

  it('asks again after clear, and ignores answers from before it', async () => {
    const fake = fakeInvoke({ local_cover: 'data:image/png;base64,OLD' });
    const store = new CoverStore(fake.invoke);

    store.cover('Best', '/m/01.flac');
    store.clear();
    await flush();

    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    expect(store.size).toBe(0);
    expect(fake.of('local_cover')).toHaveLength(2);
  });

  it('needs a file path to ask for anything', () => {
    const fake = fakeInvoke();
    const store = new CoverStore(fake.invoke);

    expect(store.cover('Best')).toBeNull();
    expect(fake.of('local_cover')).toHaveLength(0);
  });

  /**
   * The tag editor removes the artwork of a whole album from the files, which
   * the store cannot see. Remembering "no artwork" is not an option (`remember`
   * returns early on a null answer), so an external removal invalidates: every
   * key of that album leaves the bookkeeping and the next paint asks the files
   * again, because after that external change the files are the truth.
   */
  it('forgets every held size of an album and asks again on the next paint', async () => {
    const fake = fakeInvoke({ local_cover: 'data:image/png;base64,AFTER' });
    const store = new CoverStore(fake.invoke, () => false);
    const large = store.coverOf('Album X');
    const small = store.coverOf('Album X', THUMB_PX_SMALL);
    const other = store.coverOf('Other');

    store.remember('Album X', 'data:image/png;base64,REMOVED');
    store.remember('Other', 'data:image/png;base64,OTHER');
    expect(large()).toBe('data:image/png;base64,REMOVED');
    expect(small()).toBe('data:image/png;base64,REMOVED');
    expect(store.size).toBe(3);

    store.forget('Album X');

    // Every variant of that album is gone, and no other album is touched.
    expect(large()).toBeNull();
    expect(small()).toBeNull();
    expect(store.coverOf('Album X')()).toBeNull();
    expect(other()).toBe('data:image/png;base64,OTHER');
    expect(store.size).toBe(1);

    // The store must not answer from the dropped entry: the invoker is asked
    // again, and the fresh answer is what the surface paints.
    expect(store.cover('Album X', '/m/0.flac', 'Artist')).toBeNull();
    expect(fake.of('local_cover')).toHaveLength(1);
    await flush();

    expect(store.coverOf('Album X')()).toBe('data:image/png;base64,AFTER');
    expect(fake.of('local_cover')).toHaveLength(1);
  });

  it('ignores an answer that arrives after the album was forgotten', async () => {
    const answers: ((uri: string | null) => void)[] = [];
    const store = new CoverStore(() => new Promise<string | null>((resolve) => answers.push(resolve)));

    store.cover('Album X', '/m/0.flac');
    store.forget('Album X');
    answers[0]('data:image/png;base64,STALE');
    await flush();

    // The picture was dropped on purpose: a read from before the removal must
    // not put it back on screen.
    expect(store.coverOf('Album X')()).toBeNull();
    expect(store.size).toBe(0);
  });
});

/**
 * Granularity contract: artwork is one signal per album key, so the node that
 * paints an album depends on that key alone. This is the difference between a
 * cover repainting one card and a cover rebuilding the whole album model —
 * measured on the dev box as ~85% of a core inside Skia's software raster.
 */
describe('CoverStore granularity', () => {
  it('never invalidates another key when a cover arrives', async () => {
    const fake = fakeInvoke({ local_cover: 'data:image/png;base64,AAA' });
    const store = new CoverStore(fake.invoke);
    let evaluations = 0;
    const b = computed(() => {
      evaluations += 1;
      return store.coverOf('B')();
    });

    expect(b()).toBeNull();
    expect(evaluations).toBe(1);

    store.cover('A', '/m/a.flac');
    await flush();

    expect(store.coverOf('A')()).toBe('data:image/png;base64,AAA');
    expect(b()).toBeNull();
    // A arriving did not even dirty B: the counter never re-ran.
    expect(evaluations).toBe(1);
  });

  it('writes one key without touching the others', () => {
    const fake = fakeInvoke();
    const store = new CoverStore(fake.invoke);
    const a = store.coverOf('A');
    const b = store.coverOf('B');

    expect(store.coverOf('A')).toBe(a);
    expect(a()).toBeNull();
    expect(b()).toBeNull();

    store.remember('A', 'data:image/png;base64,AA');
    expect(a()).toBe('data:image/png;base64,AA');
    expect(b()).toBeNull();

    store.remember('B', 'data:image/png;base64,BB');
    expect(a()).toBe('data:image/png;base64,AA');
    expect(b()).toBe('data:image/png;base64,BB');
    // The whole-map view still answers both (compatibility surface).
    expect(store.covers()).toEqual({
      A: 'data:image/png;base64,AA',
      B: 'data:image/png;base64,BB',
    });
  });

  it('drops every key on clear and discards the previous generation', async () => {
    const fake = fakeInvoke({ local_cover: 'data:image/png;base64,OLD' });
    const store = new CoverStore(fake.invoke);
    const stale = store.coverOf('Best');

    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    store.clear();
    await flush();

    expect(stale()).toBeNull();
    expect(store.size).toBe(0);
    expect(store.covers()).toEqual({});
    expect(fake.of('local_cover')).toHaveLength(1);
    // The next generation knows nothing about the key that was dropped.
    expect(store.coverOf('Best')()).toBeNull();

    // A visible consumer asks again, and the store answers from scratch.
    store.cover('Best', '/m/01.flac');
    expect(fake.of('local_cover')).toHaveLength(2);
  });

  it('caches the negative answer per key and asks only once', async () => {
    const fake = fakeInvoke({ local_cover: null });
    const store = new CoverStore(fake.invoke, () => false);
    const signal = store.coverOf('Best');

    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    await flush();

    expect(signal()).toBeNull();
    expect(store.cover('Best', '/m/01.flac')).toBeNull();
    expect(store.cover('Best', '/m/02.flac')).toBeNull();
    expect(fake.of('local_cover')).toHaveLength(1);
  });

  it('asks for the size the surface paints and keeps it apart from the default', async () => {
    const fake = fakeInvoke({ local_cover: 'data:image/png;base64,AA' });
    const store = new CoverStore(fake.invoke);

    store.cover('Best', '/m/01.flac', undefined, THUMB_PX_SMALL);
    await flush();

    expect(fake.of('local_cover')[0].args).toEqual({ path: '/m/01.flac', size: THUMB_PX_SMALL });
    // The small answer does not satisfy the large signal: they are two keys.
    expect(store.coverOf('Best', THUMB_PX_SMALL)()).toBe('data:image/png;base64,AA');
    expect(store.coverOf('Best')()).toBeNull();
    expect(store.size).toBe(1);
  });

  it('leaves the backend default alone when no size is asked', async () => {
    const fake = fakeInvoke({ local_cover: 'data:image/png;base64,AA' });
    const store = new CoverStore(fake.invoke);

    store.cover('Best', '/m/01.flac');
    await flush();

    expect(fake.of('local_cover')[0].args).toEqual({ path: '/m/01.flac' });
    expect(store.coverOf('Best')()).toBe('data:image/png;base64,AA');
  });

  it('spreads a manual online answer over every held size of that album', async () => {
    const fake = fakeInvoke();
    const store = new CoverStore(fake.invoke);
    const large = store.coverOf('Best');
    const small = store.coverOf('Best', THUMB_PX_SMALL);
    const other = store.coverOf('Other');

    store.remember('Best', 'data:image/png;base64,CC');

    expect(large()).toBe('data:image/png;base64,CC');
    expect(small()).toBe('data:image/png;base64,CC');
    expect(other()).toBeNull();
  });

  it('asks the online lookup once for an album, not once per size', async () => {
    const fake = fakeInvoke({ local_cover: null });
    const store = new CoverStore(fake.invoke, () => true);

    store.cover('Best', '/m/01.flac', 'Ado', THUMB_PX_SMALL);
    await flush();
    store.cover('Best', '/m/01.flac', 'Ado');
    await flush();
    await flush();

    expect(fake.of('download_cover')).toHaveLength(1);
  });

  it('reads a key without asking for anything', () => {
    const fake = fakeInvoke();
    const store = new CoverStore(fake.invoke);

    expect(store.coverOf('Best')()).toBeNull();
    expect(fake.of('local_cover')).toHaveLength(0);
  });
});
