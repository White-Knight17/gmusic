import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * The Audius and SoundCloud lists answer the extended-selection contract
 * (`odd/tasks/selection-remaining-views.md` S3): click replaces, Ctrl toggles,
 * Shift ranges from the anchor, Ctrl+A marks the list, Escape clears, and
 * the right-click menu plays the clicked row (the only action these rows
 * have today: every track is a single resolved stream).
 */

const AUDIUS = [1, 2, 3, 4, 5].map((n) => ({
  id: `a${n}`,
  title: `Trending ${n}`,
  artist: 'Artist',
  duration_secs: 200 + n,
  streamable: true,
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
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'audius_trending') return tracks;
        if (cmd === 'audius_stream') return 'http://creator.example/stream.mp3';
        if (cmd === 'soundcloud_client_id') return true;
        if (cmd === 'soundcloud_search') {
          return [1, 2, 3].map((n) => ({
            id: `s${n}`,
            title: `Found ${n}`,
            artist: 'SC Artist',
            duration_secs: 100 + n,
            preview: false,
          }));
        }
        if (cmd === 'soundcloud_stream') return { url: 'http://sc.example/stream.m3u8', protocol: 'hls', preview: false };
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, AUDIUS);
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

test('audius rows follow the selection contract', async ({ page }) => {
  await page.goto('/internet');
  const rows = page.locator('.row.aud-row');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await expect(page.locator('.row.aud-row.selected')).toHaveCount(1);

  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.row.aud-row.selected')).toHaveCount(2);

  // Shift from the Ctrl-moved anchor: the range is rows 2..3.
  await rows.nth(3).click({ modifiers: ['Shift'], delay: 120 });
  await expect(page.locator('.row.aud-row.selected')).toHaveCount(2);

  await page.keyboard.press('Control+a');
  await expect(page.locator('.row.aud-row.selected')).toHaveCount(5);
  expect(await page.evaluate(() => window.getSelection()?.toString() ?? '')).toBe('');

  await page.keyboard.press('Escape');
  await expect(page.locator('.row.aud-row.selected')).toHaveCount(0);
});

test('the audius menu plays the clicked row of the selection', async ({ page }) => {
  await page.goto('/internet');
  const rows = page.locator('.row.aud-row');

  await rows.nth(0).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(3).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await page.locator('.ctx-menu [role="menuitem"]', { hasText: /Reproducir|Play/ }).click();

  const streams = await callsOf(page, 'audius_stream');
  expect(streams.map((call) => call.args.trackId)).toEqual(['a4']);
});

test('soundcloud rows answer the same contract and menu', async ({ page }) => {
  await page.goto('/internet');
  await page.locator('button[data-source="soundcloud"]').click();
  await expect(page.locator('form.search-bar')).toBeVisible();
  await page.locator('form.search-bar input[type="search"]').fill('found');
  await page.locator('form.search-bar button[type="submit"]').click();
  const rows = page.locator('.row.sc-row');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.row.sc-row.selected')).toHaveCount(2);

  await rows.nth(2).click({ button: 'right' });
  await page.locator('.ctx-menu [role="menuitem"]', { hasText: /Reproducir|Play/ }).click();
  const streams = await callsOf(page, 'soundcloud_stream');
  expect(streams.map((call) => call.args.trackId)).toEqual(['s3']);
});

test('double clicking an audius row still plays it', async ({ page }) => {
  await page.goto('/internet');

  await page.locator('.row.aud-row').nth(1).dblclick();
  const streams = await callsOf(page, 'audius_stream');
  expect(streams.map((call) => call.args.trackId)).toEqual(['a2']);
});
