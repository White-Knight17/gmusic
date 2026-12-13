import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * S3: the rating is reachable without hitting a 14 px star.
 *
 * Two entrances, one destination: the row menu's Calificación section and the
 * keys `0`..`5` over the current selection. Both end in
 * `LocalLibrary.setRating(path, stars)` — the same call the ★ column makes —
 * so the menu, the keys, the column and the transport bar cannot disagree.
 *
 * `0` clears. Pressing the number a track already has is a no-op, not a
 * toggle: the digits state a value, while the ★ column keeps its own
 * click-the-same-star-to-clear gesture.
 */

type Track = {
  path: string;
  title: string;
  artist: string;
  album_artist: string;
  album: string;
  duration: number;
  year: number;
  genre: string;
  disc: number;
  track: number;
};

const TRACKS: Track[] = [
  { path: '/m/new-genesis.flac', title: 'New Genesis', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 231, year: 2025, genre: 'J-Pop', disc: 1, track: 1 },
  { path: '/m/utakata.flac', title: 'Utakata', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 210, year: 2025, genre: 'J-Pop', disc: 1, track: 2 },
  { path: '/m/odo.flac', title: 'Odo', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 220, year: 2025, genre: 'J-Pop', disc: 1, track: 3 },
];

/** Two rated rows and one unrated: the list must paint what it has. */
const RATINGS: Record<string, number> = {
  '/m/new-genesis.flac': 4,
  '/m/utakata.flac': 2,
};

type Call = { cmd: string; args: Record<string, unknown> };

/**
 * The local library double: the paged query, the ratings map and the one
 * command the two new entrances share. Every invoke is recorded so "it
 * persisted" is observed instead of assumed.
 */
async function installLocalIpc(page: Page): Promise<void> {
  // Order matters: `installPageQuery` defines `__TAURI_INTERNALS__` with a
  // setter that wraps whatever `invoke` the mock below installs.
  await installPageQuery(page);
  await page.addInitScript(() => {
    localStorage.setItem('gm.viewMode', 'list');
  });
  await page.addInitScript(
    (data: { tracks: Track[]; ratings: Record<string, number> }) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: Call[] = [];
      w['__calls'] = calls;
      const stars = { ...data.ratings };
      w['__TAURI_INTERNALS__'] = {
        metadata: {
          currentWindow: { label: 'main' },
          currentWebview: { label: 'main', windowLabel: 'main' },
        },
        transformCallback: () => 1,
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          calls.push({ cmd, args: args ?? {} });
          if (cmd === 'get_local_folder') return '/music';
          if (cmd === 'list_local_folders') return ['/music'];
          if (cmd === 'start_scan') return null;
          if (cmd === 'list_local_tracks') return data.tracks;
          if (cmd === 'library_stats') {
            return { files: data.tracks.length, bytes: 1, duration_secs: 661 };
          }
          if (cmd === 'get_local_ratings') return { ...stars };
          if (cmd === 'set_local_rating') {
            const path = String(args?.['path'] ?? '');
            const rating = Number(args?.['rating'] ?? 0);
            stars[path] = rating;
            return rating;
          }
          if (cmd === 'list_local_playlists') return [];
          if (cmd === 'list_smart_playlists') return [];
          if (cmd === 'local_cover') return null;
          if (cmd === 'plugin:event|listen') return 1;
          if (cmd === 'library_page') {
            return {
              total: data.tracks.length,
              rows: data.tracks.map((track) => ({
                track,
                rating: stars[track.path] ?? 0,
                group: null,
              })),
            };
          }
          return null;
        },
      };
    },
    { tracks: TRACKS, ratings: RATINGS },
  );
}

const callsOf = (page: Page, cmd: string) =>
  page.evaluate(
    (name) =>
      ((window as unknown as Record<string, unknown>)['__calls'] as Call[]).filter(
        (call) => call.cmd === name,
      ),
    cmd,
  );

/** Track rows only: group separators and the padding row carry no aria-label. */
const listRows = (page: Page) => page.locator('.grid tbody tr[aria-label]');
const menu = (page: Page) => page.locator('.ctx-menu.track-menu');
const filledStars = (page: Page, row: number) =>
  listRows(page).nth(row).locator('.star.on');

test.describe('the row menu rates a row', () => {
  test.beforeEach(async ({ page }) => {
    await installLocalIpc(page);
  });

  test('Calificación offers five stars and clicking the third persists 3', async ({ page }) => {
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(3);
    // The list paints the ratings it was given.
    await expect(filledStars(page, 0)).toHaveCount(4);
    await expect(filledStars(page, 1)).toHaveCount(2);

    // The second row carries two stars: the menu states it before writing.
    await listRows(page).nth(1).click({ button: 'right' });
    await expect(menu(page)).toBeVisible();
    await expect(menu(page).locator('.tm-rate-title')).toHaveText(/Calificación|Rating/);
    await expect(menu(page).locator('.tm-star')).toHaveCount(5);
    await expect(menu(page).locator('.tm-star.on')).toHaveCount(2);
    // 0 clears, and it says what it does instead of being an unlabelled dot.
    await expect(menu(page).locator('.tm-rate-clear')).toHaveAccessibleName(
      /Sin calificación|No rating/,
    );

    await menu(page).locator('.tm-star').nth(2).click();

    const rated = await callsOf(page, 'set_local_rating');
    expect(rated).toHaveLength(1);
    expect(rated[0].args).toEqual({ path: '/m/utakata.flac', rating: 3 });
    // Same destination as the ★ column: the row's stars follow the write.
    await expect(filledStars(page, 1)).toHaveCount(3);
    // The row it did not act on keeps what it had, and the open menu agrees.
    await expect(filledStars(page, 0)).toHaveCount(4);
    await expect(menu(page).locator('.tm-star.on')).toHaveCount(3);
  });
});

test.describe('keys 0-5 rate the selection on the list', () => {
  test.beforeEach(async ({ page }) => {
    await installLocalIpc(page);
  });

  test('0 clears every selected row', async ({ page }) => {
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(3);

    await listRows(page).nth(0).click();
    await listRows(page).nth(1).click({ modifiers: ['Control'] });
    await expect(page.locator('.grid tbody tr.selected')).toHaveCount(2);

    await page.keyboard.press('0');

    await expect
      .poll(async () => (await callsOf(page, 'set_local_rating')).length)
      .toBe(2);
    const cleared = (await callsOf(page, 'set_local_rating')).map((call) => call.args);
    expect(cleared).toEqual([
      { path: '/m/new-genesis.flac', rating: 0 },
      { path: '/m/utakata.flac', rating: 0 },
    ]);
    await expect(filledStars(page, 0)).toHaveCount(0);
    await expect(filledStars(page, 1)).toHaveCount(0);
  });

  test('5 applies to a multi-row selection', async ({ page }) => {
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(3);

    await listRows(page).nth(0).click();
    await listRows(page).nth(1).click({ modifiers: ['Control'] });

    await page.keyboard.press('5');

    await expect
      .poll(async () => (await callsOf(page, 'set_local_rating')).length)
      .toBe(2);
    const rated = (await callsOf(page, 'set_local_rating')).map((call) => call.args);
    expect(rated).toEqual([
      { path: '/m/new-genesis.flac', rating: 5 },
      { path: '/m/utakata.flac', rating: 5 },
    ]);
    await expect(filledStars(page, 0)).toHaveCount(5);
    await expect(filledStars(page, 1)).toHaveCount(5);
    // Nobody asked for the unselected row.
    expect(rated.some((args) => args['path'] === '/m/odo.flac')).toBe(false);
  });

  test('digits typed in the filter box are text, not a rating', async ({ page }) => {
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(3);
    await listRows(page).nth(0).click();
    await expect(page.locator('.grid tbody tr.selected')).toHaveCount(1);

    const filter = page.locator('input.filter');
    await filter.click();
    await page.keyboard.press('3');

    await expect(filter).toHaveValue('3');
    expect(await callsOf(page, 'set_local_rating')).toHaveLength(0);
    // The row kept the four stars it had.
    await expect(filledStars(page, 0)).toHaveCount(4);
  });

  test('digits typed in a column filter are text, not a rating', async ({ page }) => {
    // The column filter row lives inside the list, so its fields are the one
    // typing surface the list's own key handler can reach.
    await page.addInitScript(() => localStorage.setItem('gm.colFilters', '1'));
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(3);
    await listRows(page).nth(0).click();

    const column = page.locator('.grid .col-filters input').first();
    await column.click();
    await page.keyboard.press('4');

    await expect(column).toHaveValue('4');
    expect(await callsOf(page, 'set_local_rating')).toHaveLength(0);
  });

  test('the keys the list already had still work', async ({ page }) => {
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(3);

    // Arrows still walk the rows, and walking is not a rating.
    await listRows(page).nth(0).click();
    await page.keyboard.press('ArrowDown');
    const focused = await page.evaluate(
      () => (document.activeElement as HTMLElement | null)?.closest('tr')?.textContent ?? '',
    );
    expect(focused).toContain('Utakata');
    // Space still plays/pauses instead of being swallowed by the list.
    await page.keyboard.press(' ');
    await page.waitForTimeout(50);
    expect(await callsOf(page, 'set_local_rating')).toHaveLength(0);
  });
});

/**
 * The menu is shared by the local library, the Inbox and the server views. The
 * rating section is opt-in: only the view that owns the ratings map passes it.
 */
test('the Inbox row menu offers no Calificación', async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string) => {
        if (cmd === 'inbox_entries') {
          return [
            {
              track: {
                path: '/music/newest.flac',
                title: 'Usseewa',
                artist: 'Ado',
                album: 'Best',
                duration: 200,
                track: 1,
                year: 2020,
                genre: 'J-Pop',
                album_artist: 'Ado',
                disc: 1,
              },
              processed: false,
            },
          ];
        }
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });

  await page.goto('/inbox');
  await page.locator('.inbox .grid tbody tr').first().click({ button: 'right' });

  const inboxMenu = page.locator('.ctx-menu.track-menu');
  await expect(inboxMenu).toBeVisible();
  await expect(inboxMenu).toContainText(/Reproducir|Play/);
  await expect(inboxMenu.locator('.tm-rate')).toHaveCount(0);
  await expect(inboxMenu.locator('.tm-star')).toHaveCount(0);
  await expect(inboxMenu).not.toContainText(/Calificación|Rating/);
});
