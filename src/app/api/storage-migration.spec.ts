import { beforeEach, describe, expect, it } from 'vitest';
import { migrateStoragePrefix, modernKey } from './storage-migration';

describe('migrateStoragePrefix', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('moves legacy keys to the new prefix and removes the old ones', () => {
    localStorage.setItem('mbb.theme', 'nord');
    localStorage.setItem('mbb.lang', 'es');

    migrateStoragePrefix();

    expect(localStorage.getItem('gm.theme')).toBe('nord');
    expect(localStorage.getItem('gm.lang')).toBe('es');
    expect(localStorage.getItem('mbb.theme')).toBeNull();
    expect(localStorage.getItem('mbb.lang')).toBeNull();
  });

  it('never overwrites a value the new version already wrote', () => {
    localStorage.setItem('mbb.theme', 'gruvbox-dark');
    localStorage.setItem('gm.theme', 'tokyonight');

    migrateStoragePrefix();

    expect(localStorage.getItem('gm.theme')).toBe('tokyonight');
    expect(localStorage.getItem('mbb.theme')).toBeNull();
  });

  it('leaves unrelated keys alone', () => {
    localStorage.setItem('other', 'value');
    migrateStoragePrefix();
    expect(localStorage.getItem('other')).toBe('value');
  });

  it('is a no-op on an already migrated install', () => {
    localStorage.setItem('gm.theme', 'nord');
    migrateStoragePrefix();
    expect(localStorage.getItem('gm.theme')).toBe('nord');
  });
});

describe('modernKey', () => {
  it('translates keys that come from a 1.x backup', () => {
    expect(modernKey('mbb.queueState')).toBe('gm.queueState');
    expect(modernKey('gm.queueState')).toBe('gm.queueState');
  });
});
