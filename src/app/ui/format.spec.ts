import { describe, expect, it } from 'vitest';
import { formatLongTime, formatMs, formatTime } from './format';

describe('formatTime', () => {
  it('formats minutes and seconds', () => {
    expect(formatTime(0)).toBe('0:00');
    expect(formatTime(65)).toBe('1:05');
    expect(formatTime(3599)).toBe('59:59');
    expect(formatTime(6000)).toBe('100:00');
  });

  it('never shows negatives or fractions', () => {
    expect(formatTime(-5)).toBe('0:00');
    expect(formatTime(59.9)).toBe('0:59');
    expect(formatTime(Number.NaN)).toBe('0:00');
  });
});

describe('formatMs', () => {
  it('drops the milliseconds', () => {
    expect(formatMs(65_900)).toBe('1:05');
    expect(formatMs(0)).toBe('0:00');
  });
});

describe('formatLongTime', () => {
  it('adds the hours only when needed', () => {
    expect(formatLongTime(125)).toBe('2:05');
    expect(formatLongTime(3725)).toBe('1:02:05');
    expect(formatLongTime(0)).toBe('0:00');
  });
});
