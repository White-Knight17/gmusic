import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Splash } from './splash';

/**
 * `Splash` counts its minimum and its safety ceiling from **module load** — the
 * overlay is already on screen when the bundle runs — so every case imports a
 * fresh copy of the module with the fake clock installed first: the load
 * timestamp is then the clock's zero and every boundary is exact.
 */
async function boot(): Promise<Splash> {
  vi.resetModules();
  const { Splash: Fresh } = await import('./splash');
  return new Fresh();
}

/** The overlay `index.html` paints: present in the DOM, hidden with `display`. */
const overlay = (): HTMLElement | null => document.getElementById('gm-splash');

const shown = (): boolean => overlay()?.style.display !== 'none';

describe('Splash', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = '<div id="gm-splash"></div>';
  });

  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = '';
  });

  it('keeps the overlay up for the minimum even when startup is instant', async () => {
    const splash = await boot();
    // The shell answered in the same tick the module loaded.
    splash.ready();

    vi.advanceTimersByTime(399);
    expect(splash.done()).toBe(false);
    expect(shown()).toBe(true);

    vi.advanceTimersByTime(1);
    expect(splash.done()).toBe(true);
    expect(overlay()?.style.display).toBe('none');
  });

  it('hides right at the minimum when ready() came early', async () => {
    const splash = await boot();
    // Startup took 100 ms: the floor still owns the remaining 300.
    vi.advanceTimersByTime(100);
    splash.ready();

    vi.advanceTimersByTime(299);
    expect(splash.done()).toBe(false);

    vi.advanceTimersByTime(1);
    expect(splash.done()).toBe(true);
    expect(overlay()?.style.display).toBe('none');
  });

  it('hides at once when ready() arrives after the minimum', async () => {
    const splash = await boot();
    vi.advanceTimersByTime(1000);
    expect(splash.done()).toBe(false);

    splash.ready();
    expect(splash.done()).toBe(true);
    expect(overlay()?.style.display).toBe('none');
  });

  it('hides at the 4 s ceiling even if startup never resolves', async () => {
    const splash = await boot();

    vi.advanceTimersByTime(3999);
    expect(splash.done()).toBe(false);
    expect(shown()).toBe(true);

    vi.advanceTimersByTime(1);
    expect(splash.done()).toBe(true);
    expect(overlay()?.style.display).toBe('none');
  });

  it('hides once: a late ready() or a late ceiling changes nothing', async () => {
    const splash = await boot();
    splash.ready();
    vi.advanceTimersByTime(400);
    expect(splash.done()).toBe(true);

    // A node put back after the first hide proves the hide is not repeated:
    // only the overlay that was on screen at that moment was taken away.
    document.body.innerHTML = '<div id="gm-splash"></div>';
    splash.ready();
    vi.advanceTimersByTime(10_000);

    expect(splash.done()).toBe(true);
    expect(shown()).toBe(true);
  });
});
