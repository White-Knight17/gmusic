import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * S4: a cover shows the average ★ of its tracks with one decimal, and shows
 * nothing at all when none of its tracks is rated — an invented 0.0 would lie
 * about the disc. The number lives in the card's existing text line, so the
 * grid never reflows.
 */
test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const albums = ['Album A', 'Album B'];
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
        if (cmd === 'library_stats') return { files: 4, bytes: 1, duration_secs: 800 };
        // Album A: 5 and 4 stars → 4.5. Album B: no rated track at all.
        if (cmd === 'get_local_ratings') return { '/m/0-1.flac': 5, '/m/0-2.flac': 4 };
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') {
          return {
            rows: tracks.map((t) => ({ track: t, rating: t.path.startsWith('/m/0-') ? 5 : 0, group: null })),
            total: tracks.length,
          };
        }
        return null;
      },
    };
  });
  await page.addInitScript(() => localStorage.setItem('gm.atDisplay', 'covers'));
  await page.goto('/local?view=albumTracks');
});

test('a rated album shows its average with one decimal', async ({ page }) => {
  const rated = page.locator('.cover-card[data-key="EA TRAX||Album A"]');
  await expect(rated).toBeVisible();

  const label = rated.locator('.cover-rating');
  await expect(label).toBeVisible();
  const score = (await label.innerText()).replace('★', '').trim();
  expect(score).toMatch(/^\d\.\d$/);
  expect(score).toBe('4.5');
  // PRESERVE: the title still renders next to it (the name lives in the same
  // line as the average now).
  await expect(rated.locator('.cover-name')).toHaveText('Album A');
});

test('an album with no rated track shows nothing', async ({ page }) => {
  const unrated = page.locator('.cover-card[data-key="EA TRAX||Album B"]');
  await expect(unrated).toBeVisible();
  await expect(unrated.locator('.cover-rating')).toHaveCount(0);
  // Not a 0.0 dressed up as a rating either.
  await expect(unrated).not.toContainText('0.0');
});

test('the average does not grow or reflow the card', async ({ page }) => {
  const rated = page.locator('.cover-card[data-key="EA TRAX||Album A"]');
  const unrated = page.locator('.cover-card[data-key="EA TRAX||Album B"]');
  await expect(rated).toBeVisible();
  await expect(unrated).toBeVisible();
  await expect(rated.locator('.cover-rating')).toBeVisible();

  const [withRating, withoutRating] = await Promise.all([rated.boundingBox(), unrated.boundingBox()]);
  expect(withRating).not.toBeNull();
  expect(withoutRating).not.toBeNull();
  // Same content, same row, one has the average: the box must not grow.
  expect(Math.abs((withRating?.height ?? 0) - (withoutRating?.height ?? 0))).toBeLessThan(1);
});
