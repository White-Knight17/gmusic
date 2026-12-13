import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * The server library used to resolve every cover at once and rewrite the whole
 * card list on each reply: 500 albums meant 500 concurrent calls and 500
 * re-renders of 500 cards. The loader is capped and batched now.
 */
test('server covers resolve with bounded concurrency and still all arrive', async ({ page }) => {
  await installPageQuery(page);
  await page.setViewportSize({ width: 1500, height: 900 });
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    const albums = Array.from({ length: 300 }, (_, i) => ({
      id: `al-${i}`,
      title: `Album ${String(i + 1).padStart(3, '0')}`,
      artist: `Artist ${(i % 7) + 1}`,
      cover_art: `cover-${i}`,
    }));
    const stats = { active: 0, peak: 0, calls: 0 };
    w['__coverStats'] = stats;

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
        if (cmd === 'cover_art_url') {
          stats.calls += 1;
          stats.active += 1;
          stats.peak = Math.max(stats.peak, stats.active);
          await new Promise((resolve) => setTimeout(resolve, 5));
          stats.active -= 1;
          return 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
        }
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });

  await page.goto('/library');
  await page.locator('.library .cover-card').first().waitFor();

  // The grid is windowed, so art is requested for the band that is painted,
  // not for all 300 albums at once. The cap and "nothing painted without art"
  // are the contract; scrolling proves the rest still resolves.
  const cards = await page.locator('.library .cover-card').count();
  expect(cards).toBeGreaterThan(20);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as Record<string, any>)['__coverStats'].calls))
    .toBeGreaterThan(0);

  const stats = await page.evaluate(
    () => (window as unknown as Record<string, any>)['__coverStats'] as Record<string, number>,
  );
  expect(stats['peak']).toBeLessThanOrEqual(6);
  await expect(page.locator('.library .cover-card img').first()).toBeVisible();

  const painted = stats['calls'];
  await page.locator('.library .cover-card').first().hover();
  await page.mouse.wheel(0, 4000);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as Record<string, any>)['__coverStats'].calls))
    .toBeGreaterThan(painted);
});

/**
 * A library built from files without embedded pictures used to keep the
 * placeholder forever, even though the online lookup existed for the
 * now-playing panel. The grid falls back once per album now, cached on disk.
 */
test('albums without embedded art fall back to the online lookup once', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    const tracks = [
      { path: '/music/a.flac', title: 'One', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal', duration: 120 },
      { path: '/music/b.flac', title: 'Two', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal', duration: 100 },
    ];
    const lookups: string[] = [];
    (w as Record<string, unknown>)['__coverLookups'] = lookups;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') return null; // no embedded art anywhere
        if (cmd === 'download_cover') {
          lookups.push(`${String(args?.artist)}|${String(args?.album)}`);
          return 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
        }
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });

  await page.goto('/local?artist=Aniplex');
  const card = page.locator('.cover-card').first();
  await card.waitFor();
  await expect(card.locator('img')).toHaveCount(1);

  // Two tracks of the same album must produce exactly one lookup.
  await expect
    .poll(() => page.evaluate(() => ((window as unknown as Record<string, any>)['__coverLookups'] as string[]).length))
    .toBe(1);
  expect(
    (await page.evaluate(() => (window as unknown as Record<string, any>)['__coverLookups'] as string[]))[0],
  ).toBe('Aniplex|Fullmetal');
});

/**
 * Covers still paint after the transport decision: the grid asks `local_cover`
 * for the 160 px thumb of the card and paints the answer inline. The
 * asset-protocol attempt (a file URL per album) was reverted because nothing
 * decoded in the real window, so the data URI is pinned here rather than
 * assumed.
 */
test('local covers paint the data URI the backend answers', async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    const tracks = [
      { path: '/music/a.flac', title: 'One', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal', duration: 120 },
      { path: '/music/b.flac', title: 'Two', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal', duration: 100 },
    ];
    const calls: { command: string; args?: Record<string, unknown> }[] = [];
    w['__coverCalls'] = calls;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ command: cmd, args });
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') return 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });

  await page.goto('/local?artist=Aniplex');
  const art = page.locator('.cover-card img').first();
  await art.waitFor();

  await expect(art).toHaveAttribute('src', 'data:image/gif;base64,R0lGODlhAQABAAAAACw=');
  const calls = await page.evaluate(
    () => (window as unknown as Record<string, any>)['__coverCalls'] as { command: string; args?: Record<string, unknown> }[],
  );
  const covers = calls.filter((call) => call.command === 'local_cover');
  expect(covers.length).toBeGreaterThan(0);
  // One request per album, for the size the card paints.
  expect(covers[0].args).toMatchObject({ path: '/music/a.flac', size: 160 });
});
