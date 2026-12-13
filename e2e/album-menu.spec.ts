import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * The cover hierarchy: hover affordances, click marks, and right-click opens
 * the full album menu — over the marked set when the card belongs to it,
 * over that album alone otherwise. The menu actions really act (play invokes
 * the backend with the album's first track).
 */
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
      invoke: async (cmd: string, args?: unknown) => {
        const w = window as unknown as { __invoked: Array<[string, unknown]> };
        w.__invoked ??= [];
        w.__invoked.push([cmd, args]);
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'start_scan') return null;
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 6, bytes: 1, duration_secs: 1200 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') {
          return { rows: tracks.map((t) => ({ track: t, rating: 0, group: null })), total: tracks.length };
        }
        return null;
      },
    };
  });
});

const invoked = (page: import('@playwright/test').Page) =>
  page.evaluate(() => (window as unknown as { __invoked: Array<[string, { path?: string }]> }).__invoked ?? []);

test('right click on a cover opens the album menu and play acts on it', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('gm.coverClick', 'play'));
  await page.goto('/local?view=artists&artist=EA%20TRAX');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(0).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  // Six actions plus writing a looked-up cover into the files.
  await expect(page.locator('.ctx-menu [role="menuitem"]')).toHaveCount(7);
  await expect(page.locator('.ctx-menu')).toContainText(/Escribir carátula|Write cover/);

  await page.locator('.ctx-menu [role="menuitem"]').first().click();
  await expect(page.locator('.ctx-menu')).toHaveCount(0);
  const calls = await invoked(page);
  expect(calls.some(([cmd, args]) => cmd === 'play_local_track' && args?.path === '/m/0-1.flac')).toBe(true);
});

test('right click on a marked cover plays the whole marked set', async ({ page }) => {
  await page.goto('/local?view=artists&artist=EA%20TRAX');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(0).click({ modifiers: ['Control'], delay: 120 });
  await cards.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await cards.nth(1).click({ button: 'right' });

  await expect(page.locator('.ctx-menu .ctx-title')).toBeVisible();
  await page.locator('.ctx-menu [role="menuitem"]').first().click();
  const calls = await invoked(page);
  const played = calls.filter(([cmd, args]) => cmd === 'play_local_track' && typeof args?.path === 'string');
  // The queue starts at the first track of the first marked album; the rest
  // of the marked set follows inside the queue (the queue store is in-memory,
  // so the truth is the queue panel, not the backend calls).
  expect(played[0]?.[1]?.path).toBe('/m/0-1.flac');
  const queueRows = page.locator('.upnext .row');
  await expect(queueRows).toHaveCount(4);
  await expect(queueRows.first()).toHaveClass(/playing/);
  await expect(queueRows.filter({ hasText: 'Album B' })).toHaveCount(2);
});
