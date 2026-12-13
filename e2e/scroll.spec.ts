import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = Array.from({ length: 60 }, (_, i) => ({
  path: `/music/a/${i}.flac`,
  title: `Track ${String(i + 1).padStart(2, '0')}`,
  artist: 'Ado',
  album: `Local Album ${String(i + 1).padStart(2, '0')}`,
  duration: 200,
  year: 2022,
  genre: 'J-Pop',
  disc: 1,
  track: i + 1,
}));

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    const albums = Array.from({ length: 120 }, (_, i) => ({
      id: `al-${i}`,
      title: `Album ${String(i + 1).padStart(3, '0')}`,
      artist: `Artist ${(i % 7) + 1}`,
      cover_art: '',
    }));
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'list_server_albums') return albums;
        if (cmd === 'get_artists') return [];
        if (cmd === 'get_music_folders') return [];
        if (cmd === 'cover_art_url') return '';
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 8000 };
        if (cmd === 'system_status')
          return {
            version: '1',
            config_dir: '/tmp',
            server_url: null,
            server_user: null,
            local_folder: '/music',
            ffmpeg_available: true,
          };
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, TRACKS);
});

/** Scrolls the cover grid and returns how far it actually moved. */
async function scrollGrid(page: import('@playwright/test').Page, root: string) {
  await page.locator(root).evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  await page.waitForTimeout(150);
  return page.locator(root).evaluate((el) => el.scrollTop);
}

test('the server cover grid scrolls past the first screen', async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await page.goto('/library');
  await page.locator('.library .cover-card').first().waitFor();
  expect(await scrollGrid(page, '.library .cover-grid')).toBeGreaterThan(300);
});

test('the local cover grid scrolls too', async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-display button', { hasText: /Portadas|Covers/ }).click();
  await page.locator('.at-body .cover-card').first().waitFor();
  expect(await scrollGrid(page, '.at-body .cover-grid')).toBeGreaterThan(100);
});

test('hover feedback is instant, not animated', async ({ page }) => {
  await page.goto('/library');
  await page.locator('.library .cover-card').first().waitFor();

  const card = await page
    .locator('.library .cover-card')
    .first()
    .evaluate((el) => ({
      duration: getComputedStyle(el).transitionDuration,
      transform: getComputedStyle(el).transform,
    }));
  // No fade and no pixel shift under the pointer.
  expect(card.duration).toBe('0s');
  expect(card.transform).toBe('none');
});
