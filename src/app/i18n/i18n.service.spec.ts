import { describe, expect, it } from 'vitest';
import { I18n } from './i18n.service';

const i18n = new I18n();

describe('I18n', () => {
  it('translates a key that needs no parameters', () => {
    expect(i18n.t('col.title')).toBeTruthy();
  });

  it('replaces single-brace placeholders', () => {
    i18n.setLang('en');
    expect(i18n.t('status.queue', { count: 4 })).toBe('4 in queue');
    expect(i18n.t('album.disc', { number: 2 })).toBe('Disc 2');
  });

  it('replaces double-brace placeholders without leaving braces behind', () => {
    i18n.setLang('en');
    expect(i18n.t('at.more', { count: 3 })).toBe(
      '3 more albums — pick an artist to narrow the list.',
    );
    expect(i18n.t('sync.confirm', { count: 12 })).toBe('Copy 12 files to the device?');
  });

  it('replaces several placeholders in one string', () => {
    i18n.setLang('en');
    expect(i18n.t('sync.done', { copied: 5, skipped: 2, failed: 1 })).toBe(
      'Copied 5, skipped 2, failed 1.',
    );
  });

  it('falls back to the key itself when it is missing', () => {
    expect(i18n.t('definitely.not.a.key')).toBe('definitely.not.a.key');
  });
});
