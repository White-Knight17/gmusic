import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = Array.from({ length: 5 }, (_, i) => ({
  path: `/m/${i}.flac`,
  title: `Song ${i + 1}`,
  artist: 'Aniplex',
  album_artist: 'Aniplex',
  album: 'Fullmetal',
  duration: 240,
  year: 2012,
  genre: 'Anime',
  disc: 1,
  track: i + 1,
}));

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__calls'] = calls;
    w['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 1200 };
        if (cmd === 'set_local_rating') return args?.['rating'] ?? 0;
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, TRACKS);
});

/** Index of the focused node among the nodes matching `selector`, or -1. */
const focusedIndex = (page: import('@playwright/test').Page, selector: string) =>
  page.evaluate((sel) => {
    const nodes = [...document.querySelectorAll<HTMLElement>(sel)];
    const active = document.activeElement as HTMLElement | null;
    return active ? nodes.indexOf(active) : -1;
  }, selector);

const callsOf = (page: import('@playwright/test').Page, cmd: string) =>
  page.evaluate(
    (name) =>
      ((window as unknown as Record<string, any>)['__calls'] as Array<{ cmd: string; args: unknown }>)
        .filter((c) => c.cmd === name),
    cmd,
  );

test('Ctrl+T opens the view menu and arrows plus Enter work', async ({ page }) => {
  await page.goto('/local');
  await page.keyboard.press('Control+t');
  const menu = page.locator('.tab-add-menu');
  await expect(menu).toBeVisible();

  await page.keyboard.press('ArrowDown');
  const focused = await page.evaluate(() => document.activeElement?.textContent?.trim());
  expect(focused).toBeTruthy();

  const label = await page.evaluate(() => document.activeElement?.textContent?.trim() ?? '');
  await page.keyboard.press('Enter');
  await expect(menu).toHaveCount(0);
  await expect(page.locator('.view-tab', { hasText: new RegExp(label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')) })).toHaveCount(1);
});

test('Ctrl+P plays and pauses, like MusicBee', async ({ page }) => {
  // MusicBee's play/pause is Ctrl+P; `Space` keeps working (both are defaults).
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const rows = page.locator('.grid tbody tr');
  await rows.first().waitFor();
  // Play once with the mouse so there is a queue to toggle.
  await rows.first().dblclick();

  const title = page.locator('footer.bar .meta .title');
  await expect(title).toHaveText('Song 1');
  const primary = page.locator('footer.bar .controls button.primary');
  await expect(primary).toHaveAttribute('aria-label', /Pausa|Pause/);

  await page.keyboard.press('Control+p');
  await expect(primary).toHaveAttribute('aria-label', /Reproducir|Play/);

  await page.keyboard.press('Control+p');
  await expect(primary).toHaveAttribute('aria-label', /Pausa|Pause/);
  // The track did not change: it was a pause, not a skip.
  await expect(title).toHaveText('Song 1');
});

test('Escape closes the menu before going back', async ({ page }) => {
  await page.goto('/local');
  await page.keyboard.press('Control+t');
  await expect(page.locator('.tab-add-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.tab-add-menu')).toHaveCount(0);
});

test('Shift+click selects a range and the menu offers playing it', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const rows = page.locator('.grid tbody tr');
  await rows.first().waitFor();

  await rows.nth(1).click();
  // The anchor is set by the click that marks the row.
  await expect(rows.nth(1)).toHaveClass(/active/);
  await rows.nth(3).click({ modifiers: ['Shift'] });

  // Rows 1..3 must be checked.
  // Polled: the repaint is scheduled, a snapshot count races it.
  await expect
    .poll(async () => await page.locator('.grid tbody input[type="checkbox"]:checked').count(), { timeout: 2_000 })
    .toBe(3);

  await rows.nth(2).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toContainText(/Reproducir seleccionados|Play selection/);
});

test('Alt+1..5 rates the playing track', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr').first().dblclick();
  await page.keyboard.press('Alt+3');
  await expect
    .poll(async () => (await callsOf(page, 'set_local_rating')).length)
    .toBeGreaterThan(0);
  const [call] = await callsOf(page, 'set_local_rating');
  expect((call?.args as { rating: number }).rating).toBe(3);
});

test('a single click marks the row and a double click plays it', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const row = page.locator('.grid tbody tr').first();
  await row.waitFor();

  await row.click();
  await expect(row).toHaveClass(/active/);
  // Nothing started playing.
  expect(await callsOf(page, 'play_local_track')).toHaveLength(0);

  await row.dblclick();
  await expect
    .poll(async () => (await callsOf(page, 'play_local_track')).length)
    .toBeGreaterThan(0);
});

test('the album page follows the same click contract', async ({ page }) => {
  await page.goto('/local?artist=Aniplex&album=Fullmetal');
  await page.locator('.album-track').first().waitFor();
  const row = page.locator('.album-track').first();

  await row.click();
  await expect(row).toHaveClass(/active/);
  expect(await callsOf(page, 'play_local_track')).toHaveLength(0);

  await row.click();
  await expect
    .poll(async () => (await callsOf(page, 'play_local_track')).length)
    .toBeGreaterThan(0);
});

test('Ctrl+click adds and removes single rows from the selection', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const rows = page.locator('.grid tbody tr');
  await rows.first().waitFor();

  // The list is ungrouped by default (gm.groupBy = 'none'), so every row is a
  // track: 1 → 3 → 2. Grouped lists add header rows; that lives in shell.spec.
  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'] });
  await rows.nth(4).click({ modifiers: ['Control'] });
  // Polled: the repaint is scheduled, a snapshot count races it.
  await expect.poll(async () => await page.locator('.grid tbody input[type="checkbox"]:checked').count(), { timeout: 2_000 }).toBe(3);

  await rows.nth(2).click({ modifiers: ['Control'] });
  // Polled: the repaint is scheduled, a snapshot count races it.
  await expect.poll(async () => await page.locator('.grid tbody input[type="checkbox"]:checked').count(), { timeout: 2_000 }).toBe(2);
});

test('the transport bar shows the rating set by Alt+N', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr').first().dblclick();
  await page.keyboard.press('Alt+4');
  await expect(page.locator('footer.bar .rate-star.on')).toHaveCount(4);
});

test('Ctrl+click selects rows inside the album page too', async ({ page }) => {
  await page.goto('/local?artist=Aniplex&album=Fullmetal');
  const rows = page.locator('.album-track');
  await rows.first().waitFor();

  await rows.nth(0).click({ modifiers: ['Control'] });
  await rows.nth(2).click({ modifiers: ['Control'] });

  await expect(page.locator('.album-track.selected')).toHaveCount(2);
  await expect(page.locator('.bulk-bar')).toContainText('2 selected');
});

test('the panel band keeps its height in a short window', async ({ page }) => {
  // Regression: the band is a flex item of the view column, and without
  // flex: none it shrinks below its own toolbar when the space is tight, so
  // the title slides under the tab bar.
  await page.setViewportSize({ width: 1100, height: 560 });
  await page.goto('/local');
  const host = page.locator('app-collection-header');
  await host.waitFor();
  const band = (await host.boundingBox())!;
  expect(band.height).toBeGreaterThanOrEqual(36);

  // WebKit does shrink it here; Chromium does not, so the geometry check above
  // cannot guard the regression. Pin the rule that prevents the shrink instead.
  expect(await host.evaluate((el) => getComputedStyle(el).flexShrink)).toBe('0');

  const title = (await page.locator('app-collection-header h1').boundingBox())!;
  expect(title.y).toBeGreaterThanOrEqual(band.y);
  expect(title.y + title.height).toBeLessThanOrEqual(band.y + band.height);
});

test('the back and forward strip is per tab and tabs keep their position', async ({ page }) => {
  // Two positions inside the Local tab: the artist level, then an album.
  // (One single load: a second goto would let the "reopen last tab" logic
  // override the query params.)
  await page.goto('/local?view=artists');
  await page.locator('.artist-row', { hasText: 'Aniplex' }).first().click();
  await expect(page).toHaveURL(/artist=Aniplex/);

  // Switch to the server tab: a fresh tab has a single position, so back must
  // be disabled instead of leaking the Local history.
  await page.locator('.view-tab', { hasText: 'Servidor Navidrome' }).click();
  await expect(page).toHaveURL(/\/library/);
  await expect(page.locator('.tab-nav').first()).toBeDisabled();

  // Returning to Local restores its own position, not the root.
  await page.locator('.view-tab', { hasText: 'Archivos locales' }).click();
  await expect(page).toHaveURL(/artist=Aniplex/);
  await expect(page.locator('.tab-nav').first()).toBeEnabled();
});

/**
 * The local Artist stack renders the shared cover grid. Arrow keys walk it:
 * left/right one card, up/down a whole row, with the column count measured
 * from the live layout (`auto-fill`) instead of assumed.
 */
test('arrow keys walk the cover grid by one card and by one row', async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    // One track per album: 24 albums of the same artist are 24 cards, which is
    // more than one row at this viewport whatever `auto-fill` decides.
    const tracks = Array.from({ length: 24 }, (_, i) => ({
      path: `/m/album-${i}/01.flac`,
      title: `Track ${i + 1}`,
      artist: 'Aniplex',
      album_artist: 'Aniplex',
      album: `Album ${String(i + 1).padStart(2, '0')}`,
      duration: 200,
      year: 2012,
      genre: 'Anime',
      disc: 1,
      track: 1,
    }));
    const baseInvoke = w.__TAURI_INTERNALS__.invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'list_local_tracks') return tracks;
      // Inline art, so no album falls back to the online lookup.
      if (cmd === 'local_cover') return 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
      if (cmd === 'get_local_ratings') return {};
      return baseInvoke(cmd, args);
    };
  });

  await page.goto('/local?artist=Aniplex');
  const cards = page.locator('.cover-grid .cover-card');
  await expect(cards).toHaveCount(24);

  // Measure the row the browser actually built: the grid uses `auto-fill`.
  const layout = await page.evaluate(() => {
    const list = [...document.querySelectorAll<HTMLElement>('.cover-grid .cover-card')];
    const firstTop = list[0]?.offsetTop ?? 0;
    return {
      columns: list.filter((card) => card.offsetTop === firstTop).length,
      rows: new Set(list.map((card) => card.offsetTop)).size,
    };
  });
  expect(layout.columns).toBeGreaterThan(1);
  expect(layout.rows).toBeGreaterThan(1);

  await cards.first().focus();
  await expect(cards.first()).toBeFocused();

  await page.keyboard.press('ArrowRight');
  expect(await focusedIndex(page, '.cover-grid .cover-card')).toBe(1);

  await page.keyboard.press('ArrowDown');
  expect(await focusedIndex(page, '.cover-grid .cover-card')).toBe(1 + layout.columns);
});

/** The server album page: arrows move between track rows, not inside a row. */
test('arrows walk the server album track rows', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const baseInvoke = w.__TAURI_INTERNALS__.invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    const songs = [1, 2].map((n) => ({
      id: `s${n}`,
      title: `Song ${n}`,
      artist: 'Artist One',
      album: 'Server Album',
      duration: 180,
      track: n,
      disc_number: 1,
    }));
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_album')
        return {
          id: args?.['id'],
          title: 'Server Album',
          artist: 'Artist One',
          cover_art: null,
          songs,
        };
      if (cmd === 'get_playlists') return [];
      return baseInvoke(cmd, args);
    };
  });

  await page.goto('/album/al-1');
  const rows = page.locator('.album .tracks > li');
  await expect(rows).toHaveCount(2);

  const focusedRow = () =>
    page.evaluate(() => {
      const list = [...document.querySelectorAll<HTMLElement>('.album .tracks > li')];
      const row = (document.activeElement as HTMLElement | null)?.closest('li') as HTMLElement | null;
      return row ? list.indexOf(row) : -1;
    });

  await rows.nth(0).locator('button.play').focus();
  await page.keyboard.press('ArrowDown');
  expect(await focusedRow()).toBe(1);

  await page.keyboard.press('ArrowUp');
  expect(await focusedRow()).toBe(0);
});

/** The server library artist list walks its rows the same way. */
test('arrows walk the server artist rows', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const baseInvoke = w.__TAURI_INTERNALS__.invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_artists')
        return [
          { id: 'a1', name: 'Artist One' },
          { id: 'a2', name: 'Artist Two' },
        ];
      if (cmd === 'list_server_albums') return [];
      if (cmd === 'get_music_folders') return [];
      if (cmd === 'get_playlists') return [];
      return baseInvoke(cmd, args);
    };
  });

  await page.goto('/library');
  await page.locator('.view-toggle button[data-mode="artists"]').click();
  const rows = page.locator('.library .artist-row');
  await expect(rows).toHaveCount(2);

  await rows.first().focus();
  await expect(rows.first()).toBeFocused();

  await page.keyboard.press('ArrowDown');
  expect(await focusedIndex(page, '.library .artist-row')).toBe(1);

  await page.keyboard.press('ArrowUp');
  expect(await focusedIndex(page, '.library .artist-row')).toBe(0);
});
