import { test, expect } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * Performance baseline with a large library.
 *
 * Not a micro-benchmark: it records what the user feels (first paint of rows,
 * rows in the DOM, cost of a full scroll) so phase 3 has numbers to compare.
 */
test('10k tracks: windowed list stays cheap', async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const tracks = Array.from({ length: 10_000 }, (_, i) => ({
      path: `/music/${i}.flac`,
      title: `Track ${String(i + 1).padStart(5, '0')}`,
      artist: `Artist ${i % 300}`,
      album_artist: `Artist ${i % 300}`,
      album: `Album ${i % 900}`,
      duration: 200,
      track: (i % 20) + 1,
      disc: 1,
      genre: 'Rock',
    }));
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'local_cover') return null;
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'list_bookmarks') return [];
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
    localStorage.setItem('gm.viewMode', 'list');
    localStorage.setItem('gm.groupBy', 'none');
  });

  const started = Date.now();
  await page.goto('/local');
  await page.locator('.grid tbody tr').first().waitFor();
  const firstRows = Date.now() - started;

  const stats = await page.evaluate(() => {
    const body = document.querySelector('.grid tbody') as HTMLElement;
    return {
      rows: body.querySelectorAll('tr:not(.pad-row)').length,
      nodes: body.querySelectorAll('*').length,
      height: body.scrollHeight,
    };
  });

  const scrollStart = Date.now();
  // The list pages as it scrolls, so reaching the last row takes repeated
  // jumps; each one must stay cheap (the window never renders the whole list).
  for (let step = 0; step < 60; step += 1) {
    if (await page.locator('.grid tbody').getByText('Track 10000').count()) {
      break;
    }
    await page.locator('.table-scroll').evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await page.waitForTimeout(30);
  }
  await page.locator('.grid tbody').getByText('Track 10000').waitFor();
  const scroll = Date.now() - scrollStart;

  const afterScroll = await page.evaluate(
    () => (document.querySelector('.grid tbody') as HTMLElement).querySelectorAll('tr:not(.pad-row)').length,
  );

  console.log(
    `PERF first-rows=${firstRows}ms rendered-rows=${stats.rows} nodes=${stats.nodes} ` +
      `virtual-height=${stats.height}px scroll-to-end=${scroll}ms rows-after-scroll=${afterScroll}`,
  );

  // Bounds that would catch a regression of the windowing.
  expect(stats.rows).toBeLessThan(200);
  expect(afterScroll).toBeLessThan(200);
  expect(firstRows).toBeLessThan(5000);
});
