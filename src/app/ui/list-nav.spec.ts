import { describe, expect, it } from 'vitest';
import { countColumns, focusableIn, gridTarget } from './list-nav';

/**
 * Arrow navigation inside a CSS grid (album covers, artist cards).
 *
 * The card count per row is measured from the live layout, so the maths is
 * pure and testable: left/right walk one card, up/down walk a whole row, and
 * the grid never wraps — jumping from the last card of a row to the first of
 * the next one is what Up/Down are for.
 */
describe('gridTarget', () => {
  it('walks one card with left and right', () => {
    expect(gridTarget(4, 'ArrowRight', 3, 12)).toBe(5);
    expect(gridTarget(4, 'ArrowLeft', 3, 12)).toBe(3);
  });

  it('walks a full row with up and down', () => {
    expect(gridTarget(4, 'ArrowDown', 3, 12)).toBe(7);
    expect(gridTarget(4, 'ArrowUp', 3, 12)).toBe(1);
  });

  it('does not wrap at the edges', () => {
    expect(gridTarget(0, 'ArrowLeft', 3, 12)).toBe(0);
    expect(gridTarget(2, 'ArrowRight', 3, 12)).toBe(3);
    expect(gridTarget(1, 'ArrowUp', 3, 12)).toBe(1);
    expect(gridTarget(10, 'ArrowDown', 3, 12)).toBe(10);
  });

  it('treats an unmeasured or unknown layout as a single column', () => {
    expect(gridTarget(2, 'ArrowDown', 0, 5)).toBe(3);
    expect(gridTarget(2, 'ArrowDown', Number.NaN, 5)).toBe(3);
    expect(gridTarget(2, 'Enter', 3, 5)).toBe(2);
  });
});

describe('focusableIn', () => {
  /** The two row shapes the lists use: a row that IS a button, and a row that wraps one. */
  const wrap = (html: string) => {
    const host = document.createElement('div');
    host.innerHTML = html;
    return host.firstElementChild as HTMLElement;
  };

  it('lands on a row that is itself focusable', () => {
    const row = wrap('<button class="artist-row">Aniplex</button>');
    expect(focusableIn(row)).toBe(row);
  });

  it('lands on the first control of a row that only wraps buttons', () => {
    const row = wrap('<li><button class="play">play</button><button class="star">★</button></li>');
    expect(focusableIn(row)).toBe(row.querySelector('button'));
  });

  it('accepts a tabindex card, which is neither button nor link', () => {
    const row = wrap('<div tabindex="0" class="cover-card"></div>');
    expect(focusableIn(row)).toBe(row);
  });

  it('reports nothing for a row with no landing spot', () => {
    expect(focusableIn(wrap('<div>text only</div>'))).toBeNull();
  });
});

describe('countColumns', () => {
  const card = (top: number) => ({ offsetTop: top }) as unknown as HTMLElement;

  it('counts the cards that share the first row', () => {
    expect(countColumns([card(0), card(0), card(0), card(120), card(120)])).toBe(3);
  });

  it('is one column without cards', () => {
    expect(countColumns([])).toBe(1);
  });
});
