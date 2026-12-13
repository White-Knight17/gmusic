import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/** Extracted from MusicBee.exe: the panel menu offers "Sort By" (with
    ascending/descending) and "Group By First Letter" for the track list. */
const TRACKS = [
  { path: '/m/1.flac', title: 'Ángel', artist: 'Banda X', album_artist: 'Banda X', album: 'Uno', duration: 100, year: 2020, genre: 'Rock', disc: 1, track: 1 },
  { path: '/m/2.flac', title: 'Bridge', artist: 'Banda X', album_artist: 'Banda X', album: 'Uno', duration: 120, year: 2020, genre: 'Rock', disc: 1, track: 2 },
  { path: '/m/3.flac', title: 'Чай', artist: 'Cyrillic Duo', album_artist: 'Cyrillic Duo', album: 'Dos', duration: 140, year: 2021, genre: 'Jazz', disc: 1, track: 1 },
];

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  // The local panel boots in Album and Tracks: these specs assert the table.
  await page.addInitScript(() => localStorage.setItem('gm.viewMode', 'list'));
  await page.addInitScript((tracks) => {
    (window as unknown as Record<string, unknown>)['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string, args?: unknown) => {
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'start_scan') return null;
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 3, bytes: 1, duration_secs: 360 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') {
          (window as unknown as { __lp: number }).__lp = ((window as unknown as { __lp?: number }).__lp ?? 0) + 1;
          // Honor the sort like SQLite does, so panel-menu actions are
          // observable in the mock.
          const query = (args as { query?: { sort?: string; asc?: boolean } })?.query ?? {};
          const rows = [...tracks];
          if (query.sort) {
            const field = query.sort as keyof (typeof tracks)[number];
            rows.sort((a, b) => String(a[field]).localeCompare(String(b[field])));
            if (query.asc === false) rows.reverse();
          }
          return { rows: rows.map((t) => ({ track: t, rating: 0, group: null })), total: rows.length };
        }
        return null;
      },
    };
  }, TRACKS);
});

test('the panel menu offers Sort By with a direction toggle', async ({ page }) => {
  await page.goto('/local?view=list');
  await expect(page.locator('.grid tbody tr').first()).toBeVisible({ timeout: 10_000 });

  await page.locator('.pick.pm-btn').click();

  const menu = page.locator('.panel-menu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('.pm-title', { hasText: 'Ordenar por' })).toBeVisible();

  // Pick "Álbum" as the sort key: the first row must come from album "Dos"
  // when descending, or "Uno" when ascending.
  const sortByGroup = menu.locator('.pm-group', { hasText: 'Ordenar por' });
  await page.evaluate(() => ((window as unknown as { __lp?: number }).__lp = 0));
  await sortByGroup.locator('.pm-chip', { hasText: 'Álbum' }).first().click();
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __lp?: number }).__lp ?? 0))
    .toBeGreaterThan(0);
  await expect(page.locator('.grid tbody tr').first()).toContainText('Dos'); // ascending by album
  // The menu stays open: flip the direction right there.
  await page.locator('.panel-menu .pm-chip[title="Invertir orden"]').click();
  await expect(page.locator('.grid tbody tr').first()).toContainText('Uno'); // descending
});

test('Group By First Letter groups by the normalized first letter', async ({ page }) => {
  await page.goto('/local?view=list');
  await page.locator('.pick.pm-btn').click();

  await page.locator('.panel-menu .pm-chip', { hasText: 'letra inicial' }).click();
  // Ángel normalizes to A; the Cyrillic title is not A-Z, so it lands in "#".
  const groups = page.locator('.grid tbody tr[class*=group], .grid tbody .group-row, .grid tbody td[colspan]');
  const headers = page.locator('.grid tbody tr');
  await expect(headers.filter({ hasText: 'A' }).first()).toBeVisible();
  await expect(headers.filter({ hasText: '#' }).first()).toBeVisible();
});
