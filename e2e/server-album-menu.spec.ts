import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * Server covers get the same hierarchy as the local ones: hover affordances
 * come from the shared grid, and right-click opens the album menu. The grid
 * cards carry no songs, so the menu resolves them on demand — Play and
 * Enqueue must really act against the backend / the queue.
 */
test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown> & { __invoked?: Array<[string, unknown]> };
    const albums = [
      { id: 'al-0', title: 'Server A', artist: 'Artist One', cover_art: null },
      { id: 'al-1', title: 'Server B', artist: 'Artist One', cover_art: null },
    ];
    const songs = (albumId: string) =>
      [1, 2].map((n) => ({
        id: `${albumId}-s${n}`,
        title: `Song ${n}`,
        artist: 'Artist One',
        album: albumId === 'al-0' ? 'Server A' : 'Server B',
        duration: 180,
        track: n,
        disc_number: 1,
      }));
    w.__invoked = [];
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string, args?: unknown) => {
        w.__invoked?.push([cmd, args]);
        if (cmd === 'list_server_albums') return albums;
        if (cmd === 'get_artists') return [];
        if (cmd === 'get_artist') return albums.map((a) => ({ ...a, artist: 'Artist One' }));
        if (cmd === 'get_album') return { ...albums.find((a) => a.id === args?.id), songs: songs(String(args?.id)) };
        if (cmd === 'get_music_folders') return [];
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });
});

const invoked = (page: import('@playwright/test').Page) =>
  page.evaluate(() => (window as unknown as { __invoked: Array<[string, { songId?: string }]> }).__invoked ?? []);

test('library covers: right click opens the album menu and play resolves the songs', async ({ page }) => {
  await page.goto('/library');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(0).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await expect(page.locator('.ctx-menu [role="menuitem"]')).toHaveCount(5);

  await page.locator('.ctx-menu [role="menuitem"]').first().click();
  const calls = await invoked(page);
  expect(calls.some(([cmd, args]) => cmd === 'play_song' && args?.songId === 'al-0-s1')).toBe(true);
  await expect(page.locator('.upnext .row')).toHaveCount(1);
});

test('artist view: the shared grid answers right click with the same menu', async ({ page }) => {
  await page.goto('/artist/ar-1');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(1).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();

  await page.locator('.ctx-menu [role="menuitem"]').nth(3).click(); // enqueue
  const calls = await invoked(page);
  expect(calls.some(([cmd, args]) => cmd === 'get_album' && args?.id === 'al-1')).toBe(true);
  const upnext = page.locator('.upnext .row');
  await expect(upnext).toHaveCount(2);
});

/** The artist's covers carry the multi-mark contract the local Álbumes grid
    already uses: a click marks, Ctrl toggles, the menu acts on the whole
    marked set, Escape clears, and Ctrl+A marks every cover. */
test('artist view: covers multi-mark and the menu acts on the set', async ({ page }) => {
  await page.goto('/artist/ar-1');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(0).click();
  await expect(page.locator('.cover-card.on')).toHaveCount(1);

  await cards.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.cover-card.on')).toHaveCount(2);

  // Clicking the only marked cover again clears it.
  await cards.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.cover-card.on')).toHaveCount(1);

  // Mark the second cover again, then right click over the set.
  await cards.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.cover-card.on')).toHaveCount(2);
  await cards.nth(0).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await page.locator('.ctx-menu [role="menuitem"]').nth(3).click(); // enqueue

  const calls = await invoked(page);
  expect(calls.some(([cmd, args]) => cmd === 'get_album' && args?.id === 'al-0')).toBe(true);
  expect(calls.some(([cmd, args]) => cmd === 'get_album' && args?.id === 'al-1')).toBe(true);
  await expect(page.locator('.upnext .row')).toHaveCount(4);

  // Escape clears the marks.
  await page.keyboard.press('Escape');
  await expect(page.locator('.cover-card.on')).toHaveCount(0);

  // Ctrl+A marks every cover the view shows.
  await page.keyboard.press('Control+a');
  await expect(page.locator('.cover-card.on')).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(page.locator('.cover-card.on')).toHaveCount(0);

  // Shift builds the [anchor..cover] range in the order the grid paints.
  await cards.nth(0).click();
  await cards.nth(1).click({ modifiers: ['Shift'], delay: 120 });
  await expect(page.locator('.cover-card.on')).toHaveCount(2);
});
