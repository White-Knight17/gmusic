import { describe, expect, it } from 'vitest';
import { COLUMN_PITCH, columnCount, playedColumns, resamplePeaks } from './waveform';

describe('waveform strip math', () => {
  it('gives one column every two CSS pixels, and never zero columns', () => {
    expect(COLUMN_PITCH).toBe(2);
    expect(columnCount(400)).toBe(200);
    expect(columnCount(401)).toBe(200);
    expect(columnCount(1)).toBe(1);
    expect(columnCount(0)).toBe(1);
    expect(columnCount(Number.NaN)).toBe(1);
  });

  it('keeps the loudest bucket of every column it folds down', () => {
    // Three buckets per column: the transient in the middle must survive.
    expect(resamplePeaks([0.1, 0.9, 0.2, 0.3, 0.2, 0.1], 2)).toEqual([0.9, 0.3]);
    expect(resamplePeaks([0.1, 0.2, 0.3, 0.4], 4)).toEqual([0.1, 0.2, 0.3, 0.4]);
  });

  it('repeats buckets when the strip is wider than the envelope', () => {
    expect(resamplePeaks([0.25, 0.5], 4)).toEqual([0.25, 0.25, 0.5, 0.5]);
    expect(resamplePeaks([0.5], 3)).toEqual([0.5, 0.5, 0.5]);
  });

  it('draws nothing without an envelope and zero columns', () => {
    expect(resamplePeaks([], 4)).toEqual([0, 0, 0, 0]);
    expect(resamplePeaks([0.5, 0.5], 0)).toEqual([]);
  });

  it('treats a broken bucket as silence instead of painting NaN', () => {
    const strip = resamplePeaks([Number.NaN, Number.POSITIVE_INFINITY, -0.2, 2], 4);
    expect(strip).toEqual([0, 0, 0, 1]);
  });

  it('marks the columns the playhead already passed, and all of them at the end', () => {
    expect(playedColumns(0, 10)).toBe(0);
    expect(playedColumns(0.5, 10)).toBe(5);
    expect(playedColumns(1, 10)).toBe(10);
    expect(playedColumns(2, 10)).toBe(10);
    expect(playedColumns(-1, 10)).toBe(0);
    expect(playedColumns(Number.NaN, 10)).toBe(0);
  });
});
