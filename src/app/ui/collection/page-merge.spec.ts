import { describe, expect, it } from 'vitest';
import { mergePage } from './page-merge';
import type { LocalTrack } from '../../api/local';

const track = (path: string): LocalTrack => ({ path, title: path, duration: 1 });

describe('mergePage', () => {
  it('appends new rows', () => {
    const merged = mergePage([track('/a')], { rows: [track('/b')], total: 2 }, 2);

    expect(merged.rows.map((t) => t.path)).toEqual(['/a', '/b']);
    expect(merged.reset).toBe(false);
  });

  it('drops a repeated row without throwing the list away', () => {
    // Same total, but the window overlapped: dedupe keeps both pages.
    const merged = mergePage(
      [track('/a'), track('/b')],
      { rows: [track('/b'), track('/c')], total: 3 },
      3,
    );

    expect(merged.reset).toBe(false);
    expect(merged.rows.map((t) => t.path)).toEqual(['/a', '/b', '/c']);
  });

  it('keeps the painted list when the same page arrives twice', () => {
    const merged = mergePage([track('/a')], { rows: [track('/a')], total: 3 }, 3);

    expect(merged.reset).toBe(false);
    expect(merged.rows.map((t) => t.path)).toEqual(['/a']);
  });

  it('starts over when the server total changed', () => {
    const merged = mergePage([track('/a')], { rows: [track('/z')], total: 9 }, 3);

    expect(merged.reset).toBe(true);
    expect(merged.rows.map((t) => t.path)).toEqual(['/z']);
  });

  it('does not consider a first load a drift', () => {
    const merged = mergePage([], { rows: [track('/a')], total: 1 }, 0);

    expect(merged.reset).toBe(false);
  });
});
