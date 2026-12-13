import { expect, test } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const REQUIRED_TOKENS = [
  '--bg-app', '--bg-chrome', '--bg-chrome-hi', '--bg-panel', '--bg-content',
  '--bg-row', '--bg-row-alt', '--bg-hover', '--bg-active', '--bg-selected',
  '--selected-line', '--bg-input', '--border', '--border-strong', '--text',
  '--text-dim', '--text-muted', '--accent', '--accent-strong', '--accent-soft',
  '--accent-line', '--danger', '--star', '--star-dim', '--warn', '--warn-soft',
  '--track',
];

function read(relative: string): string {
  return readFileSync(join(process.cwd(), relative), 'utf8');
}

/** Theme ids declared by the service. */
function serviceIds(): string[] {
  return [...read('src/app/theme/theme.service.ts').matchAll(/id: '([a-z0-9-]+)'/g)].map(
    (m) => m[1],
  );
}

/**
 * The themes are a Sass map now (`$themes`), emitted with `@each`, so there is
 * no literal `:root[data-theme=...]` block per theme in the source anymore.
 * What still has to hold: every theme the picker offers exists in the map and
 * carries the full token set (the emitter guarantees the block itself).
 */
function themeBlocks(scss: string): Map<string, string> {
  const blocks = new Map<string, string>();
  const start = scss.indexOf('$themes: (');
  if (start < 0) {
    return blocks;
  }
  const entry = /\n {2}"([a-z0-9-]+)": \(([\s\S]*?)\n {2}\)/g;
  for (const match of scss.slice(start).matchAll(entry)) {
    blocks.set(match[1], match[2]);
  }
  return blocks;
}

test('every theme the picker offers has a complete CSS block', () => {
  const scss = read('src/styles.scss');
  const ids = serviceIds();
  expect(ids.length).toBeGreaterThan(5);

  const blocks = themeBlocks(scss);
  const problems: string[] = [];
  for (const id of ids) {
    if (id === 'night') {
      continue; // the base :root block is the night theme
    }
    const body = blocks.get(id);
    if (!body) {
      problems.push(`${id}: not in $themes`);
      continue;
    }
    if (!body.includes('"color-scheme"')) {
      problems.push(`${id}: no color-scheme`);
    }
    const missing = REQUIRED_TOKENS.filter((token) => !body.includes(`"${token}"`));
    if (missing.length) {
      problems.push(`${id}: missing ${missing.join(', ')}`);
    }
  }
  expect(problems).toEqual([]);
});
