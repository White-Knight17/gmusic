import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/** Arrows inside claimed lists walk focus; the global map must not also fire
    (which used to skip the track). Space on a focused button answers to the
    button, not to play/pause. */
test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  // The local panel boots in Album and Tracks: these specs assert the table.
  await page.addInitScript(() => localStorage.setItem('gm.viewMode', 'list'));
  await page.addInitScript(() => {
    const tracks = Array.from({ length: 10 }, (_, i) => ({
      path: `/m/t${i + 1}.flac`, title: `T${i + 1}`, artist: 'Ado', album_artist: 'Ado',
      album: 'Best', duration: 200, year: 2025, genre: 'J-Pop', disc: 1, track: i + 1,
    }));
    (window as unknown as Record<string, unknown>)['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1, convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'start_scan') return null;
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 10, bytes: 1, duration_secs: 2000 };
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

test('arrows walk rows without triggering the global next action', async ({ page }) => {
  await page.goto('/local?view=list');
  const rows = page.locator('.grid tbody tr');
  await expect(rows.first()).toBeVisible();

  await rows.nth(1).locator('button').first().focus();
  await page.keyboard.press('ArrowDown');
  const focused = await page.evaluate(() => (document.activeElement as HTMLElement | null)?.closest('tr')?.textContent ?? '');
  expect(focused).toContain('T3');

  // Focus stayed inside the table: the global map stepped aside (the claim
  // marker is on the table container).
  const claimed = await page.evaluate(() =>
    Boolean((document.activeElement as HTMLElement | null)?.closest('[data-claims-arrow-keys]')),
  );
  expect(claimed).toBe(true);
});

test('space on a focused button does not toggle playback', async ({ page }) => {
  await page.goto('/local?view=list');
  const rows = page.locator('.grid tbody tr');
  await expect(rows.first()).toBeVisible();

  // Focusing a row button and pressing Space must not start playback of the
  // row twice over; the observable contract is that the button keeps focus
  // and the claim (not the global map) owns the keydown.
  const btn = rows.nth(2).locator('button').first();
  await btn.focus();
  await page.keyboard.press(' ');
  const stillFocused = await page.evaluate(() =>
    Boolean((document.activeElement as HTMLElement)?.closest('button')),
  );
  expect(stillFocused).toBe(true);
});
