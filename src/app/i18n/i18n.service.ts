import { Injectable, computed, signal } from '@angular/core';
import type { Dict } from './dict';
import { EN } from './en';
import { ES } from './es';

export type Lang = 'es' | 'en';


/**
 * Tiny runtime i18n: signal-based, no build-time locale wiring.
 *
 * Views migrate incrementally: an untranslated string keeps its literal text,
 * and a missing key falls back to the English dictionary, then to the key
 * itself (so nothing ever renders blank).
 */
@Injectable({ providedIn: 'root' })
export class I18n {
  readonly lang = signal<Lang>((localStorage.getItem('gm.lang') as Lang) || 'es');

  readonly dict = computed<Dict>(() => (this.lang() === 'es' ? ES : EN));

  setLang(lang: Lang): void {
    this.lang.set(lang);
    localStorage.setItem('gm.lang', lang);
  }

  /**
   * Translate a key (falls back to English, then to the key itself) and
   * replace `{name}` placeholders when params are given.
   *
   * Both `{name}` and `{{name}}` are accepted: the dictionary has 14 keys
   * written with double braces, which used to render literally as `{3}`.
   */
  t(key: string, params?: Record<string, string | number>): string {
    let text = this.dict()[key] ?? EN[key] ?? key;
    if (params) {
      for (const [name, value] of Object.entries(params)) {
        // Double braces first: replacing the single form would leave a stray
        // pair behind (`{{count}}` → `{3}`).
        text = text.replaceAll(`{{${name}}}`, String(value));
        text = text.replaceAll(`{${name}}`, String(value));
      }
    }
    return text;
  }
}
