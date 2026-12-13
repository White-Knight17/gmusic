import { describe, expect, it } from 'vitest';
import { compareByKey, sortKey } from './sort-key';

describe('sortKey', () => {
  it('folds case and strips diacritics, like the database key', () => {
    expect(sortKey('Ámbar')).toBe('ambar');
    expect(sortKey('ÑANDÚ')).toBe('nandu');
  });

  it('keeps Japanese code points untouched', () => {
    expect(sortKey('マキシマム')).toBe('マキシマム');
  });

  it('treats missing values as empty', () => {
    expect(sortKey(null)).toBe('');
    expect(sortKey(undefined)).toBe('');
  });
});

describe('compareByKey', () => {
  it('orders accented titles the way a reader expects', () => {
    // Byte order would put both after "Zorro".
    const titles = ['Zorro', 'Ñandú', 'Ámbar'];
    expect([...titles].sort(compareByKey)).toEqual(['Ámbar', 'Ñandú', 'Zorro']);
  });

  it('is stable for equal keys', () => {
    expect(compareByKey('Ado', 'ado')).toBe(0);
  });
});
