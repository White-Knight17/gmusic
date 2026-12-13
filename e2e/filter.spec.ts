import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = [
  { path: '/m/a1.flac', title: 'Melissa', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal Alchemist', duration: 240, year: 2012, genre: 'Anime', disc: 1, track: 1 },
  { path: '/m/a2.flac', title: 'Rain', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal Alchemist', duration: 250, year: 2012, genre: 'Anime', disc: 1, track: 2 },
  { path: '/m/b1.flac', title: 'Suzaku', artist: 'Shinseikai', album_artist: 'Shinseikai', album: 'Last Blade', duration: 247, year: 1998, genre: 'Game', disc: 1, track: 1 },
];

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 737 };
        if (cmd === 'list_local_playlists') return [];
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, TRACKS);
});

/**
 * The filter used to narrow only the flat list: the note said "2 of 3 tracks"
 * while Album and Tracks still showed both albums. The smart-playlist bar also
 * showed up in every mode with an untranslated message.
 */
test('the filter also narrows Album and Tracks', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('input.filter').fill('album:Fullmetal');

  await expect(page.locator('.filter-note')).toContainText('2 of 3');
  // The smart-save tools only live in the list mode.
  await expect(page.locator('.smart-save')).toHaveCount(1);

  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await expect(page.locator('.smart-save')).toHaveCount(0);
  await expect(page.locator('.at-album')).toHaveCount(1);
  await expect(page.locator('.at-album')).toContainText('Fullmetal Alchemist');

  // The artist rail must only offer artists that have matching music.
  const rail = page.locator('.at-artists .at-artist');
  await expect(rail).toHaveCount(2); // "All artists" + Aniplex
  await expect(rail.nth(1)).toContainText('Aniplex');
  expect(await rail.allTextContents()).not.toContain('Shinseikai');
});

test('the filter has a clear button that empties it', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const box = page.locator('input.filter');
  await box.fill('album:Fullmetal');
  await expect(page.locator('.filter-box .clear, .head-actions .clear')).toBeVisible();

  await page.locator('button.clear').click();
  await expect(box).toHaveValue('');
  await expect(page.locator('.filter-note')).toHaveCount(0);
});
