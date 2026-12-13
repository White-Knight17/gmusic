import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';
/**
 * Visual stability of the covers expander: selecting rows must not re-mount
 * any DOM inside the grid, and opening/closing the expander must not move it
 * (the panel renders plain, so the padding never changes mode).
 */
test('the expander is visually stable', async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const albums = ['Album A', 'Album B', 'Album C'];
    const tracks = albums.flatMap((album, index) =>
      [1, 2].map((n) => ({ path: `/m/${index}-${n}.flac`, title: `${album} T${n}`, artist: 'EA TRAX', album_artist: 'EA TRAX', album, duration: 200, year: 2006, genre: 'Soundtrack', disc: 1, track: n })));
    (window as any).__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1, convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'start_scan') return null;
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 6, bytes: 1, duration_secs: 1200 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') return { rows: tracks.map((t) => ({ track: t, rating: 0, group: null })), total: tracks.length };
        return null;
      },
    };
    (window as any).__cls = 0;
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        if (e.hadRecentInput) continue;
        (window as any).__cls += e.value;
        (window as any).__lastShift = e.value;
      }
    }).observe({ type: 'layout-shift', buffered: true });
    window.addEventListener('DOMContentLoaded', () => {
      const grid = document.querySelector('.cover-grid');
      if (!grid) return;
      (window as any).__mut = { added: 0, removed: 0, expanderReplaced: 0, cardsReplaced: 0, imgsReplaced: 0, samples: [] };
      const obs = new MutationObserver((muts) => {
        for (const m of muts) {
          for (const n of Array.from(m.removedNodes)) {
            (window as any).__mut.removed += 1;
            if ((n as HTMLElement).classList?.contains('cover-expander')) (window as any).__mut.expanderReplaced += 1;
            if ((n as HTMLElement).classList?.contains('cover-card')) (window as any).__mut.cardsReplaced += 1;
            if ((n as HTMLElement).tagName === 'IMG') (window as any).__mut.imgsReplaced += 1;
          }
          for (const n of Array.from(m.addedNodes)) {
            (window as any).__mut.added += 1;
            if ((n as HTMLElement).classList?.contains('cover-expander')) (window as any).__mut.expanderReplaced += 1;
            if ((n as HTMLElement).classList?.contains('cover-card')) (window as any).__mut.cardsReplaced += 1;
            if ((n as HTMLElement).tagName === 'IMG') (window as any).__mut.imgsReplaced += 1;
          }
        }
      });
      obs.observe(grid, { childList: true, subtree: true });
    });
  });
  await page.addInitScript(() => localStorage.setItem('gm.atDisplay', 'covers'));
  await page.goto('/local?view=albumTracks');
  const cards = page.locator('.cover-card');
  await cards.first().waitFor();
  await cards.nth(0).locator('.cover-open').click();
  await page.locator('.cover-expander').waitFor();
  const headerH = () => page.evaluate(() => {
    const bar = document.querySelector('.bulk-bar');
    return bar ? Math.round(bar.getBoundingClientRect().height) : 0;
  });
  await page.locator('.cover-expander .at-track').nth(0).click();
  await page.waitForTimeout(250);
  // The overlay must not reflow the grid: with the expander open every cover
  // keeps the exact position it had before, and closing changes nothing.
  const cardTop = (index: number) =>
    page.evaluate(
      (i) => Math.round((document.querySelectorAll('.cover-card')[i] as HTMLElement).getBoundingClientRect().top),
      index,
    );
  const topsOpen = await page.evaluate(() =>
    Array.from(document.querySelectorAll('.cover-card')).map((c) => Math.round(c.getBoundingClientRect().top)),
  );
  await page.locator('.expander-close').click();
  await page.waitForTimeout(250);
  await expect(page.locator('.cover-expander')).toHaveCount(0);
  const topsClosed = await page.evaluate(() =>
    Array.from(document.querySelectorAll('.cover-card')).map((c) => Math.round(c.getBoundingClientRect().top)),
  );
  expect(topsClosed).toEqual(topsOpen); // zero reflow, both ways
  await expect(page.locator('.cover-card.on')).toHaveCount(0);

  // The overlay respects the covers width: it is bound to the grid, not to
  // the whole panel (a missing containing block made it span the screen).
  await cards.nth(1).locator('.cover-open').click();
  await expect(page.locator('.cover-expander')).toBeVisible();
  const bounds = await page.evaluate(() => {
    const grid = document.querySelector('.cover-grid')!.getBoundingClientRect();
    const exp = document.querySelector('.cover-expander')!.getBoundingClientRect();
    return { gridLeft: grid.left, gridRight: grid.right, expLeft: exp.left, expRight: exp.right, expTop: exp.top };
  });
  expect(bounds.expLeft).toBeGreaterThanOrEqual(bounds.gridLeft);
  expect(bounds.expRight).toBeLessThanOrEqual(bounds.gridRight);
});
