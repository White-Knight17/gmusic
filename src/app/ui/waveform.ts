/**
 * The platter's envelope, as arithmetic (S6).
 *
 * The engine sends buckets (peak per slice of the track); the strip is painted
 * in columns two CSS pixels wide. Everything that can be got wrong in that
 * translation lives here, pure and pinned by tests, so the component is only a
 * loop of `fillRect` calls.
 */

/** One painted bar plus its gap, in CSS pixels. */
export const COLUMN_PITCH = 2;

/** Columns a strip of `width` CSS pixels can paint. Never zero: a strip that
 * exists always shows at least the playhead. */
export function columnCount(width: number): number {
  if (!Number.isFinite(width)) {
    return 1;
  }
  return Math.max(1, Math.floor(width / COLUMN_PITCH));
}

/** A bucket as a paintable amplitude: finite and inside `0..=1`. */
function sane(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  return Math.min(1, Math.max(0, value));
}

/**
 * Fold the engine's buckets into the columns on screen.
 *
 * Max-pooling, not averaging: a column keeps the loudest bucket it covers, so a
 * transient survives the fold instead of being smeared into the neighbours.
 * When the strip is wider than the envelope the buckets are repeated, and a
 * missing, broken or out-of-range bucket reads as silence rather than painting
 * a NaN or a bar taller than the strip.
 */
export function resamplePeaks(peaks: readonly number[], columns: number): number[] {
  const count = Math.max(0, Math.floor(columns));
  if (count === 0) {
    return [];
  }
  if (peaks.length === 0) {
    return new Array<number>(count).fill(0);
  }
  const out: number[] = new Array<number>(count);
  for (let column = 0; column < count; column += 1) {
    const start = Math.floor((column * peaks.length) / count);
    const end = Math.floor(((column + 1) * peaks.length) / count);
    let loudest = 0;
    // A strip wider than the envelope has empty ranges (`end === start`): that
    // column stands for the one bucket it sits on.
    for (let index = start; index < Math.max(end, start + 1); index += 1) {
      loudest = Math.max(loudest, sane(peaks[Math.min(index, peaks.length - 1)]));
    }
    out[column] = loudest;
  }
  return out;
}

/**
 * How many columns the playhead already passed.
 *
 * A column counts as played once the position is inside it, so the strip fills
 * from the left and a finished track is entirely accent.
 */
export function playedColumns(progress: number, columns: number): number {
  const count = Math.max(0, Math.floor(columns));
  const value = Number.isFinite(progress) ? Math.min(1, Math.max(0, progress)) : 0;
  return Math.min(count, Math.floor(value * count));
}
