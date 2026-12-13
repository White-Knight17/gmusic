import { describe, expect, it } from 'vitest';
import { activeLyricIndex, parseLrc } from './lyrics';

describe('parseLrc', () => {
  it('parses timed lines and drops metadata', () => {
    const text = ['[ar:Artist]', '[ti:Song]', '[00:12.50]First', '[01:02.25]Second'].join('\n');
    expect(parseLrc(text)).toEqual([
      { ms: 12_500, text: 'First' },
      { ms: 62_250, text: 'Second' },
    ]);
  });

  it('expands repeated stamps on one line', () => {
    const text = '[00:10.00][00:20.00]chorus';
    expect(parseLrc(text)).toEqual([
      { ms: 10_000, text: 'chorus' },
      { ms: 20_000, text: 'chorus' },
    ]);
  });

  it('accepts whole-second stamps and sorts by time', () => {
    const text = ['[00:30]later', '[00:05]earlier'].join('\n');
    expect(parseLrc(text)).toEqual([
      { ms: 5_000, text: 'earlier' },
      { ms: 30_000, text: 'later' },
    ]);
  });

  it('ignores plain lines and empty timed lines', () => {
    expect(parseLrc('just words\n[00:01.00]')).toEqual([{ ms: 1_000, text: '' }]);
  });

  it('returns nothing for plain lyrics', () => {
    expect(parseLrc('no timestamps here\nat all')).toEqual([]);
  });
});

describe('activeLyricIndex', () => {
  const lines = parseLrc(['[00:10.00]a', '[00:20.00]b', '[00:30.00]c'].join('\n'));

  it('is -1 before the first line', () => {
    expect(activeLyricIndex(lines, 0)).toBe(-1);
    expect(activeLyricIndex(lines, 9_999)).toBe(-1);
  });

  it('advances with the position, including between lines', () => {
    expect(activeLyricIndex(lines, 10_000)).toBe(0);
    expect(activeLyricIndex(lines, 25_000)).toBe(1);
    expect(activeLyricIndex(lines, 30_000)).toBe(2);
    expect(activeLyricIndex(lines, 999_999)).toBe(2);
  });

  it('handles an empty list', () => {
    expect(activeLyricIndex([], 5_000)).toBe(-1);
  });
});
