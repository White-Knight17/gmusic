import { describe, expect, it } from 'vitest';
import { gridWindow } from './grid-window';

describe('gridWindow', () => {
  it('renders the first band and reserves the rest below', () => {
    const window = gridWindow(1000, 5, 200, 0, 600, 2);

    expect(window.first).toBe(0);
    expect(window.count).toBe(25); // rows 0..5 (5 visible + 2 overscan, capped by viewport)
    expect(window.padTop).toBe(0);
    expect(window.padBottom).toBe((200 - 5) * 200);
  });

  it('follows the scroll and reserves above as well', () => {
    const window = gridWindow(1000, 5, 200, 4000, 600, 2);

    expect(window.padTop).toBe(18 * 200); // scroll row minus overscan
    expect(window.first).toBe(90);
    expect(window.count).toBe(35);
    expect(window.padBottom).toBe((200 - 25) * 200);
  });

  it('never renders past the end of the list', () => {
    const window = gridWindow(12, 5, 200, 0, 600, 2);

    expect(window.first).toBe(0);
    expect(window.count).toBe(12);
    expect(window.padBottom).toBe(0);
  });

  it('clamps a broken column count instead of dividing by zero', () => {
    expect(gridWindow(10, 0, 200, 0, 600).columns).toBe(1);
    expect(gridWindow(10, Number.NaN, 200, 0, 600).columns).toBe(1);
  });

  it('keeps the paddings non-negative at the very end', () => {
    const window = gridWindow(1000, 5, 200, 999_999, 600, 2);

    expect(window.padTop).toBeGreaterThan(0);
    expect(window.padBottom).toBe(0);
    expect(window.first + window.count).toBe(1000);
  });

  it('still renders when the list shrinks under a stale scroll offset', () => {
    // Scrolled deep into a big library, then filtered down to two albums: the
    // browser keeps the offset because the padding holds the height, so the
    // window has to come back with something visible.
    const window = gridWindow(2, 5, 200, 9000, 600, 2);

    expect(window.count).toBeGreaterThan(0);
    expect(window.first).toBe(0);
  });

  it('renders nothing for an empty grid', () => {
    const window = gridWindow(0, 4, 200, 0, 600);

    expect(window.count).toBe(0);
    expect(window.padTop).toBe(0);
    expect(window.padBottom).toBe(0);
  });
});
