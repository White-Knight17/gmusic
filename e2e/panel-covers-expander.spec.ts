import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * Panel covers expand in place: a plain click marks the cover and opens the
 * album's tracks as an inline expander inside the same panel — no navigation
 * to the artists stack anymore. Ctrl+click marks covers without expanding,
 * and the right-click menu acts on the marked set.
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
        if (cmd === 'list_local_playlists') return [];
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') {
          return { rows: tracks.map((t) => ({ track: t, rating: 0, group: null })), total: tracks.length };
        }
        return null;
      },
    };
  });
  await page.addInitScript(() => localStorage.setItem('gm.atDisplay', 'covers'));
  await page.addInitScript(() => localStorage.setItem('gm.coverClick', 'play'));
});

const invoked = (page: import('@playwright/test').Page) =>
  page.evaluate(() => (window as unknown as { __invoked: Array<[string, { path?: string }]> }).__invoked ?? []);

/** MusicBee contract (extracted from MusicBee.exe): a single click on a cover
    plays that album only ("except when clicking album covers - play album
    only"); the info button expands its tracks inline; Ctrl marks covers. */
test('a cover click plays the album; the info button expands it inline', async ({ page }) => {
  await page.goto('/local?view=albumTracks');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(0).click();
  const calls = await invoked(page);
  expect(calls.some(([cmd, args]) => cmd === 'play_local_track' && args?.path === '/m/0-1.flac')).toBe(true);
  // Playing, not navigating and not expanding: no expander from a click.
  await expect(page.locator('.cover-expander')).toHaveCount(0);
  expect(new URL(page.url()).searchParams.get('album')).toBeNull();

  await cards.nth(0).locator('.cover-open').click();
  await expect(page.locator('.cover-expander')).toBeVisible();
  await expect(page.locator('.cover-expander .at-track')).toHaveCount(2);
  await expect(page.locator('.cover-expander .at-track .at-title').first()).toContainText('Album A T1');
});

test('ctrl marks covers and closes the expander; outside click closes it', async ({ page }) => {
  await page.goto('/local?view=albumTracks');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(0).locator('.cover-open').click();
  await expect(page.locator('.cover-expander .at-track .at-title').first()).toContainText('Album A T1');

  // Expansion is a preview: marking covers stays on Ctrl, and once MORE than
  // one album is marked the expander closes (a set is not one open album).
  await cards.nth(0).click({ modifiers: ['Control'], delay: 120 });
  await expect(cards.nth(0)).toHaveClass(/on/);
  await expect(page.locator('.cover-expander')).toBeVisible();
  await cards.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await expect(cards.nth(1)).toHaveClass(/on/);
  await expect(page.locator('.cover-expander')).toHaveCount(0);

  // A plain click on another cover plays that album and keeps the expander
  // closed.
  await cards.nth(2).click();
  const calls = await invoked(page);
  expect(calls.some(([cmd, args]) => cmd === 'play_local_track' && args?.path === '/m/2-1.flac')).toBe(true);
  await expect(page.locator('.cover-expander')).toHaveCount(0);

  // The close affordance collapses too.
  await cards.nth(0).locator('.cover-open').click();
  await expect(page.locator('.cover-expander')).toBeVisible();
  await page.locator('.expander-close').click();
  await expect(page.locator('.cover-expander')).toHaveCount(0);

  // A click outside any card or the expander closes it: the expander is
  // fused with its cover, not a floating panel.
  await cards.nth(1).locator('.cover-open').click();
  await expect(page.locator('.cover-expander')).toBeVisible();
  await page.locator('.cover-grid').click({ position: { x: 700, y: 400 } });
  await expect(page.locator('.cover-expander')).toHaveCount(0);
});

test('the local expander has an album header, totals, add-to-playlist and a close button', async ({ page }) => {
  await page.goto('/local?view=albumTracks');
  const card = page.locator('.cover-card').first();
  await expect(card).toBeVisible();
  await card.locator('.cover-open').click();

  const header = page.locator('.cover-expander .expander-header');
  await expect(header).toBeVisible();
  await expect(header.locator('.expander-title')).toHaveText('Album A');
  await expect(header.locator('.expander-duration')).toHaveText(/Duración: 6:40|Length: 6:40/);
  await expect(header.locator('.expander-track-count')).toContainText('2');

  const close = header.locator('.expander-close');
  await expect(close).toBeVisible();
  await expect(close).toHaveAttribute('aria-label', /Cerrar|Close/);

  await header.locator('.expander-add-to-playlist').click();
  const picker = page.locator('app-playlist-picker [role="dialog"]');
  await expect(picker).toBeVisible();
  await expect(picker.locator('.message')).toContainText('2');
  await picker.getByRole('button', { name: /Cancelar|Cancel/ }).click();

  await close.click();
  await expect(page.locator('.cover-expander')).toHaveCount(0);
});

test('rows inside the expander follow the selection contract', async ({ page }) => {
  await page.goto('/local?view=albumTracks');
  const cards = page.locator('.cover-card');
  await expect(cards.first()).toBeVisible();

  await cards.nth(0).locator('.cover-open').click();
  const rows = page.locator('.cover-expander .at-track');
  await expect(rows).toHaveCount(2);

  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await expect(rows.nth(0)).toHaveClass(/selected/);
  await expect(rows.nth(1)).toHaveClass(/selected/);
  await expect(page.locator('.bulk-bar')).toContainText('2 selected');
});

