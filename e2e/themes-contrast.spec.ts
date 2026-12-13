import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = [
  { path: '/m/a1.flac', title: 'Melissa', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal Alchemist', duration: 240, year: 2012, genre: 'Anime', disc: 1, track: 1 },
];

/** Rough luminance so a light-on-light menu is caught. */
function luminance(rgb: string): number {
  const [r, g, b] = rgb.match(/\d+/g)!.slice(0, 3).map(Number);
  return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
}

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 1, bytes: 1, duration_secs: 240 };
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

test('the row menu follows the theme in light and dark themes', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr').first().waitFor();

  for (const theme of ['famicon-jp', 'gruvbox-light', 'milk-tea', 'sakura', 'night', 'kanagawa', 'dark-chocolate']) {
    await page.evaluate((id) => document.documentElement.setAttribute('data-theme', id), theme);
    await page.locator('.grid tbody tr').first().click({ button: 'right' });
    const menu = page.locator('.ctx-menu');
    await expect(menu).toBeVisible();

    const colors = await menu.evaluate((el) => {
      const style = getComputedStyle(el);
      const item = el.querySelector('button') as HTMLElement;
      return {
        background: style.backgroundColor,
        text: getComputedStyle(item).color,
      };
    });

    // Text and background must sit on opposite ends of the scale.
    const gap = Math.abs(luminance(colors.background) - luminance(colors.text));
    expect(gap, `${theme} contrast`).toBeGreaterThan(0.3);

    await page.keyboard.press('Escape');
    await expect(page.locator('.ctx-menu')).toHaveCount(0);
  }
});

test('light themes tell native widgets to use the light scheme', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Apariencia|Appearance/ }).click();

  await page.locator('.theme-picker select').selectOption('famicon-jp');
  expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe('light');

  await page.locator('.theme-picker select').selectOption('night');
  expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe('dark');
});

test('the café and sakura themes pick the matching native scheme', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Apariencia|Appearance/ }).click();

  for (const [id, scheme] of [
    ['dark-chocolate', 'dark'],
    ['aloewood', 'dark'],
    ['milk-tea', 'light'],
    ['sakura', 'light'],
  ] as const) {
    await page.locator('.theme-picker select').selectOption(id);
    expect(await page.evaluate(() => document.documentElement.style.colorScheme), id).toBe(scheme);
  }
});
