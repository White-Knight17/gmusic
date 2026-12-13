/**
 * Arrow-key navigation between rows of any list.
 *
 * The flat table has its own handler (its rows are focusable `<tr>`); the
 * album page wraps each row in an `<li>` around its buttons, while the server
 * library's rows ARE buttons. Both shapes have to work: a row that is itself
 * focusable is its own landing spot, and only a row that merely contains
 * controls delegates to the first of them.
 */
export function focusableIn(row: Element): HTMLElement | null {
  if (row.matches('button, a, [tabindex]')) {
    return row as HTMLElement;
  }
  return row.querySelector<HTMLElement>('button, a, [tabindex]');
}

export function focusSiblingRow(event: Event, delta: number, rowSelector: string): void {
  event.preventDefault();
  const current = (event.target as HTMLElement).closest(rowSelector);
  if (!current) {
    return;
  }
  let sibling: Element | null =
    delta > 0 ? current.nextElementSibling : current.previousElementSibling;
  while (sibling && !focusableIn(sibling)) {
    sibling = delta > 0 ? sibling.nextElementSibling : sibling.previousElementSibling;
  }
  if (sibling) {
    focusableIn(sibling)?.focus();
  }
}

/**
 * Where an arrow key lands inside a CSS grid of cards.
 *
 * Left/Right walk one card; Up/Down walk a whole row, so the caller has to say
 * how many cards fit in a row. The count is measured from the live layout
 * (`countColumns`) because every grid in the app uses `auto-fill` and changes
 * with the window. Nothing wraps: the last card of a row stays put on ArrowRight,
 * which is what Up/Down are for.
 *
 * Pure on purpose: the caller owns the DOM, this owns the arithmetic.
 */
export function gridTarget(index: number, key: string, columns: number, total: number): number {
  const span = Math.max(1, Math.floor(columns) || 1);
  const delta =
    key === 'ArrowLeft'
      ? -1
      : key === 'ArrowRight'
        ? 1
        : key === 'ArrowUp'
          ? -span
          : key === 'ArrowDown'
            ? span
            : 0;
  if (!delta) {
    return index;
  }
  const next = index + delta;
  return next >= 0 && next < total ? next : index;
}

/**
 * How many cards share the first row of a grid.
 *
 * Counting offsets instead of parsing `grid-template-columns` keeps this honest
 * with `auto-fill`, `minmax()` and DPR scaling: whatever the browser did, the
 * first row is the set of cards whose `offsetTop` matches the first card's.
 */
export function countColumns(cards: ArrayLike<{ offsetTop: number }>): number {
  if (!cards.length) {
    return 1;
  }
  const top = cards[0].offsetTop;
  let columns = 0;
  for (let i = 0; i < cards.length; i++) {
    if (cards[i].offsetTop === top) {
      columns++;
    }
  }
  return Math.max(1, columns);
}

/**
 * Arrow keys walk a grid of cards (covers, artist tiles).
 *
 * The grid renders only the visible band (`gridWindow`), so at the edge of that
 * band there is no sibling to focus: the card is scrolled into view and the
 * scroll handler re-renders, which is why nothing here forces a re-render.
 */
export function moveGridFocus(
  event: Event,
  key: string,
  cardSelector: string,
  gridSelector: string,
): void {
  event.preventDefault();
  const card = (event.target as HTMLElement).closest(cardSelector);
  const grid = card?.closest(gridSelector);
  if (!card || !grid) {
    return;
  }
  const cards = Array.from(grid.querySelectorAll<HTMLElement>(cardSelector));
  const target = cards[gridTarget(cards.indexOf(card as HTMLElement), key, countColumns(cards), cards.length)];
  if (!target) {
    return;
  }
  target.focus();
  target.scrollIntoView({ block: 'nearest' });
}
/**
 * Double-click detector that does not depend on the `dblclick` event.
 *
 * WebKitGTK does not always deliver it on table rows, and every list in the app
 * shares the same contract (one click marks, two clicks play). Keeping the
 * timing here means each list only has to call `isDouble(key)`.
 */
export class DoubleClick {
  #key = '';
  #at = 0;

  isDouble(key: string, windowMs = 450): boolean {
    const now = Date.now();
    if (this.#key === key && now - this.#at < windowMs) {
      this.#key = '';
      return true;
    }
    this.#key = key;
    this.#at = now;
    return false;
  }
}
