import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = [
  { path: '/m/a.flac', title: 'A Track', artist: 'Artist A', album_artist: 'Artist A', album: 'Album A', duration: 61, disc: 1, track: 1 },
  { path: '/m/b.flac', title: 'B Track', artist: 'Artist B', album_artist: 'Artist B', album: 'Album B', duration: 62, disc: 1, track: 1 },
  { path: '/m/c.flac', title: 'C Track', artist: 'Artist C', album_artist: 'Artist C', album: 'Album C', duration: 63, disc: 1, track: 1 },
];

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, any>;
    const calls: Array<[string, unknown]> = [];
    w.__calls = calls;
    w.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: unknown) => {
        calls.push([cmd, args]);
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 186 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'list_local_playlists') return [];
        if (cmd === 'list_smart_playlists') return [];
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
    localStorage.setItem('gm.atDisplay', 'blocks');
    localStorage.setItem('gm.crossfade', '0');
  }, TRACKS);
});

const artist = (page: import('@playwright/test').Page, name: string) =>
  page.locator('.at-artists .at-artist').filter({ hasText: name });

test('the local rail extended-selects artists and plays all selected artists albums', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();

  const a = artist(page, 'Artist A');
  const b = artist(page, 'Artist B');
  const c = artist(page, 'Artist C');
  await expect(a).toBeVisible();
  await expect(b).toBeVisible();
  await expect(c).toBeVisible();

  // Click replaces, Ctrl toggles; selection is over the artist IDs, not DOM indices.
  await a.click();
  await b.click({ modifiers: ['Control'] });
  await expect(a).toHaveClass(/on/);
  await expect(b).toHaveClass(/on/);
  await expect(c).not.toHaveClass(/on/);

  // Shift recalculates the anchored range; Ctrl+Shift unions a range.
  await c.click({ modifiers: ['Shift'] });
  await expect(a).not.toHaveClass(/on/);
  await expect(b).toHaveClass(/on/);
  await expect(c).toHaveClass(/on/);
  await a.click({ modifiers: ['Control', 'Shift'] });
  await expect(a).toHaveClass(/on/);
  await expect(b).toHaveClass(/on/);
  await expect(c).toHaveClass(/on/);

  // Esc clears the artist selection and the rail returns to the all-artists view.
  await page.keyboard.press('Escape');
  await expect(a).not.toHaveClass(/on/);
  await expect(b).not.toHaveClass(/on/);
  await expect(c).not.toHaveClass(/on/);

  // Keyboard focus is distinct from selection: arrows select, Ctrl+arrows move
  // focus only, Ctrl+Space toggles the focused artist, and Escape clears.
  await a.focus();
  await page.keyboard.press('ArrowDown');
  await expect(b).toHaveClass(/on/);
  await expect(a).not.toHaveClass(/on/);
  await page.keyboard.press('Control+ArrowDown');
  await expect(c).not.toHaveClass(/on/);
  await expect(page.locator(':focus')).toHaveAttribute('data-artist', 'Artist C');
  await page.keyboard.press('Control+Space');
  await expect(b).toHaveClass(/on/);
  await expect(c).toHaveClass(/on/);
  await page.keyboard.press('Escape');
  await expect(b).not.toHaveClass(/on/);
  await expect(c).not.toHaveClass(/on/);

  // Pick two artists and use the explicit action to queue their discographies.
  await a.click();
  await b.click({ modifiers: ['Control'] });
  const playSelected = page.locator('.at-play-selected-artists');
  await expect(playSelected).toBeVisible();
  await expect(playSelected).toContainText('2');
  await playSelected.click();

  await expect(page.locator('footer.bar .meta .title')).toHaveText('A Track');
  const queue = page.locator('.upnext-list .row .name');
  await expect(queue).toHaveCount(2);
  await expect(queue.allTextContents()).resolves.toEqual(['A Track', 'B Track']);
  const forbidden = await page.evaluate(() => (window as unknown as { __calls: Array<[string, { path?: string }]> }).__calls
    .filter(([cmd]) => cmd === 'play_local_track')
    .some(([, args]) => args?.path === '/m/c.flac'));
  expect(forbidden).toBe(false);
});
