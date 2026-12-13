import { describe, expect, it } from 'vitest';
import { EN } from './en';
import { ES } from './es';

/** Placeholder names used by a string, in the order they appear. */
function placeholders(text: string): string[] {
  return [...text.matchAll(/\{\{?([a-zA-Z0-9_]+)\}?\}/g)].map((m) => m[1]).sort();
}

describe('translation dictionaries', () => {
  it('have exactly the same keys', () => {
    const en = Object.keys(EN).sort();
    const es = Object.keys(ES).sort();
    expect(en.filter((key) => !(key in ES))).toEqual([]);
    expect(es.filter((key) => !(key in EN))).toEqual([]);
  });

  it('never ship an empty string', () => {
    const empty = [...Object.entries(EN), ...Object.entries(ES)]
      .filter(([, value]) => !value.trim())
      .map(([key]) => key);
    expect(empty).toEqual([]);
  });

  it('use the same placeholders in both languages', () => {
    const mismatched = Object.keys(EN).filter(
      (key) => JSON.stringify(placeholders(EN[key])) !== JSON.stringify(placeholders(ES[key])),
    );
    expect(mismatched).toEqual([]);
  });

  it('use braces the service can interpolate', () => {
    // `{name}` and `{{name}}` are both supported; anything else would render raw.
    const weird = [...Object.entries(EN), ...Object.entries(ES)]
      .filter(([, value]) => /\{[^}]*\{[^{]*\}[^}]*\}/.test(value.replace(/\{\{[a-zA-Z0-9_]+\}\}/g, '')))
      .map(([key]) => key);
    expect(weird).toEqual([]);
  });
});
