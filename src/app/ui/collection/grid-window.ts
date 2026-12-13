export interface GridWindow {
  /** Index of the first album to render. */
  first: number;
  /** How many albums to render. */
  count: number;
  /** Height to reserve above the rendered rows. */
  padTop: number;
  /** Height to reserve below them. */
  padBottom: number;
  columns: number;
  rows: number;
}

/**
 * Which slice of an album grid must exist in the DOM.
 *
 * A library with a thousand albums rendered a thousand cards, each holding a
 * decoded cover: that is where the webview's hundreds of megabytes came from,
 * not from the track list (which windows itself already). Rendering a band of
 * rows around the viewport keeps the DOM proportional to the screen, and the
 * `CoverStore` then only holds artwork for what is painted.
 *
 * Pure on purpose: the caller measures the layout, this decides the slice.
 */
export function gridWindow(
  total: number,
  columns: number,
  pitch: number,
  scrollTop: number,
  viewportHeight: number,
  overscanRows = 2,
): GridWindow {
  const cols = Math.max(1, Math.floor(columns) || 1);
  const rowPitch = pitch > 0 ? pitch : 1;
  const rows = Math.max(1, Math.ceil(Math.max(0, total) / cols));

  const top = Math.max(0, scrollTop);
  const viewport = Math.max(0, viewportHeight);
  // A scrolled position can outlive the list it belonged to: filtering a big
  // library down to a few albums left `firstRow` past the end, so nothing was
  // rendered while the reserved padding kept the scroll offset valid.
  const firstRow = Math.min(
    Math.max(0, rows - 1),
    Math.max(0, Math.floor(top / rowPitch) - Math.max(0, overscanRows)),
  );
  const lastRow = Math.min(
    rows,
    Math.max(firstRow + 1, Math.ceil((top + viewport) / rowPitch) + Math.max(0, overscanRows)),
  );

  const first = Math.min(Math.max(0, total), firstRow * cols);
  const end = Math.min(Math.max(0, total), lastRow * cols);

  return {
    first,
    count: Math.max(0, end - first),
    padTop: firstRow * rowPitch,
    padBottom: Math.max(0, (rows - lastRow) * rowPitch),
    columns: cols,
    rows,
  };
}
