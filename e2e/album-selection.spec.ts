import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/** Ctrl+click marks several albums in Navegar, and a marked cover shows hover. */
test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const albums = ['Album A', 'Album B', 'Album C'];
    const tracks = albums.flatMap((album, index) =>
      [1, 2].map((n) => ({
        path: `/m/${index}-${n}.flac`,
        title: `${album} T${n}`,
        artist: 'EA TRAX',
        album_artist: 'EA TRAX',
        album,
        duration: 200,
        year: 2006,
        genre: 'Soundtrack',
        disc: 1,
        track: n,
      })),
    );
    (window as unknown as Record<string, unknown>)['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'start_scan') return null;
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 6, bytes: 1, duration_secs: 1200 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') return { rows: tracks.map((t) => ({ track: t, rating: 0, group: null })), total: 3 };
        return null;
      },
    };
  });
  await page.goto('/local?view=artists&artist=EA%20TRAX');
});

test('ctrl+click marks several albums and the marked card answers hover', async ({ page }) => {
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  // Ctrl on both: a plain click also opens the album (MusicBee's contract),
  // so marking several is the Ctrl gesture.
  await cards.nth(0).click({ modifiers: ['Control'] });
  await cards.nth(1).click({ modifiers: ['Control'] });
  await expect(page.locator('.cover-card.on')).toHaveCount(2);

  await cards.nth(1).hover();
  const shadow = await cards.nth(1).evaluate((node) => getComputedStyle(node).boxShadow);
  expect(shadow).toContain('2px');
});

test('the album-artist rail is wide enough to read the names', async ({ page }) => {
  await page.goto('/local?view=albumTracks');
  const { width, expected } = await page.locator('.at-artists').evaluate((node) => ({
    width: node.getBoundingClientRect().width,
    expected: 22 * parseFloat(getComputedStyle(document.documentElement).fontSize),
  }));
  expect(Math.abs(width - expected)).toBeLessThan(2);
});

/**
 * The user's report: with one album's expander open in the covers panel,
 * Ctrl+A said "18685 selected" — the whole library — instead of the tracks
 * actually on screen, the open album's. Ctrl+A marks the rows the current
 * surface shows, and the covers grid shows no track rows unless an expander
 * is open.
 */
test('ctrl+A marks the tracks of the open expander, not the whole library', async ({ page }) => {
  await page.goto('/local?view=albumTracks&display=covers');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  // Open the first album's expander: its two tracks are the only track rows
  // on screen.
  cards.nth(0).locator('.cover-open').click();
  const expander = page.locator('.cover-expander');
  await expect(expander).toBeVisible();
  const expanderRows = expander.locator('.at-track');
  await expect(expanderRows).toHaveCount(2);

  await page.keyboard.press('Control+a');

  // The bulk bar counts the open album's tracks, not the library.
  await expect(page.locator('.bulk-bar')).toContainText('2');
  // And every marked row is one of the expander's own.
  const marked = expander.locator('.at-track.selected');
  await expect(marked).toHaveCount(2);

  // Escape clears the selection; the expander stays open (it is navigation,
  // not a selection gesture).
  await page.keyboard.press('Escape');
  await expect(marked).toHaveCount(0);
  await expect(expander).toBeVisible();
});
