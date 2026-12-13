import { describe, expect, it } from 'vitest';
import { clampSeek } from './seek';

describe('clampSeek', () => {
  it('moves by the delta', () => {
    expect(clampSeek(10_000, 5_000, 200_000)).toBe(15_000);
    expect(clampSeek(10_000, -5_000, 200_000)).toBe(5_000);
  });

  it('pins at both ends instead of going out of range', () => {
    expect(clampSeek(1_000, -5_000, 200_000)).toBe(0);
    expect(clampSeek(199_000, 5_000, 200_000)).toBe(200_000);
  });

  it('returns zero when nothing is loaded', () => {
    expect(clampSeek(3_000, 5_000, 0)).toBe(0);
  });
});
