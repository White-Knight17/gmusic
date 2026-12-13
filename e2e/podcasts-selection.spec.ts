import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * The podcast episode list answers the extended-selection contract
 * (`odd/tasks/selection-remaining-views.md` S1): click replaces, Ctrl toggles,
 * Shift ranges from the anchor, Ctrl+A marks the surface, Escape clears, and
 * the right-click menu acts on the whole marked set — with the actions that
 * exist today (play the clicked row, its cached copy, bulk download).
 */

const EPISODES = [1, 2, 3, 4, 5].map((n) => ({
  feed_name: 'The Show',
  title: `Episode ${n}`,
  url: `http://feed.example/ep${n}.mp3`,
  image: null,
}));

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((episodes) => {
    const w = window as unknown as Record<string, unknown>;
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__calls'] = calls;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'list_podcast_feeds') return [];
        if (cmd === 'refresh_podcasts') return episodes;
        if (cmd === 'get_podcast_progress') return {};
        if (cmd === 'get_cached_episodes') return {};
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, EPISODES);
});

const callsOf = (page: import('@playwright/test').Page, cmd: string) =>
  page.evaluate(
    (name) =>
      ((window as unknown as Record<string, unknown>)['__calls'] as Array<{
        cmd: string;
        args: Record<string, unknown>;
      }>).filter((call) => call.cmd === name),
    cmd,
  );

async function openPodcasts(page: import('@playwright/test').Page): Promise<void> {
  await page.goto('/podcasts');
  await page.locator('button', { hasText: /Actualizar|Refresh/ }).first().click();
  await expect(page.locator('.row.episode').first()).toBeVisible();
}

test('episode rows follow the selection contract', async ({ page }) => {
  await openPodcasts(page);
  const rows = page.locator('.row.episode');

  await rows.nth(0).click();
  await expect(page.locator('.row.episode.selected')).toHaveCount(1);

  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.row.episode.selected')).toHaveCount(2);

  // Shift builds the [anchor..row] range in painted order: the Ctrl+click
  // moved the anchor to row 2, so the range is rows 2..4.
  await rows.nth(4).click({ modifiers: ['Shift'], delay: 120 });
  await expect(page.locator('.row.episode.selected')).toHaveCount(3);

  // Ctrl+A marks every episode the view shows.
  await page.keyboard.press('Control+a');
  await expect(page.locator('.row.episode.selected')).toHaveCount(5);

  // Escape clears; Ctrl+A never paints the browser highlight.
  expect(await page.evaluate(() => window.getSelection()?.toString() ?? '')).toBe('');
  await page.keyboard.press('Escape');
  await expect(page.locator('.row.episode.selected')).toHaveCount(0);
});

test('the episode menu plays the clicked row and downloads the set', async ({ page }) => {
  await openPodcasts(page);
  const rows = page.locator('.row.episode');

  await rows.nth(1).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(1).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();

  await page.locator('.ctx-menu [role="menuitem"]', { hasText: /Reproducir|Play/ }).first().click();
  const played = await callsOf(page, 'play_podcast');
  expect(played).toHaveLength(1);
  expect(played[0]?.args.url).toBe(EPISODES[1].url);

  // Bulk download: one cache call per selected episode, in painted order.
  await rows.nth(1).click({ button: 'right' });
  await page.locator('.ctx-menu [role="menuitem"]', { hasText: /Descargar|Download/ }).first().click();
  const cached = await callsOf(page, 'cache_podcast_episode');
  expect(cached.map((call) => call.args.url)).toEqual([EPISODES[1].url, EPISODES[3].url]);
});

test('a right click outside the selection selects that row alone', async ({ page }) => {
  await openPodcasts(page);
  const rows = page.locator('.row.episode');

  await rows.nth(0).click();
  await rows.nth(2).click({ button: 'right' });
  await expect(page.locator('.row.episode.selected')).toHaveCount(1);
});

test('double clicking an episode still plays it', async ({ page }) => {
  await openPodcasts(page);

  await page.locator('.row.episode').nth(2).dblclick();
  const played = await callsOf(page, 'play_podcast');
  expect(played).toHaveLength(1);
  expect(played[0]?.args.url).toBe(EPISODES[2].url);
});
