import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = [
  { path: '/m/a.flac', title: 'Alpha', artist: 'Ado', album: 'One', duration: 200, year: 2022, genre: 'J-Pop', disc: 1, track: 1 },
  { path: '/m/b.flac', title: 'Beta', artist: 'Ado', album: 'One', duration: 210, year: 2022, genre: 'J-Pop', disc: 1, track: 2 },
  { path: '/m/c.flac', title: 'Gamma', artist: 'Aimer', album: 'Two', duration: 220, year: 2019, genre: 'Anime', disc: 1, track: 1 },
];

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__calls'] = calls;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 630 };
        if (cmd === 'list_local_playlists')
          return [{ id: 'l1', name: 'Road trip', mode: 'Local', tracks: [] }];
        if (cmd === 'append_local_playlist_tracks')
          return { id: 'l1', name: 'Road trip', mode: 'Local', tracks: [] };
        if (cmd === 'save_local_playlist')
          return { id: 'l2', name: String(args?.['name']), mode: 'Local', tracks: [] };
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, TRACKS);
});

const callsOf = (page: import('@playwright/test').Page, cmd: string) =>
  page.evaluate(
    (name) =>
      ((window as unknown as Record<string, any>)['__calls'] as Array<{ cmd: string; args: unknown }>)
        .filter((c) => c.cmd === name),
    cmd,
  );

async function selectFirstTwo(page: import('@playwright/test').Page): Promise<void> {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const boxes = page.locator('.grid tbody tr input[type="checkbox"]');
  await boxes.nth(0).click();
  await boxes.nth(1).click();
}

test('the selection can be appended to an existing playlist', async ({ page }) => {
  await selectFirstTwo(page);
  await page.locator('.bulk-bar button', { hasText: /Agregar a una lista|Add to playlist/ }).click();

  const picker = page.locator('app-playlist-picker');
  await expect(picker).toBeVisible();
  await picker.locator('select').selectOption('l1');
  await picker.locator('button', { hasText: /Agregar|Add/ }).click();

  const appended = await callsOf(page, 'append_local_playlist_tracks');
  expect(appended).toHaveLength(1);
  const args = appended[0]?.args as { id: string; tracks: Array<{ id: string }> };
  expect(args.id).toBe('l1');
  expect(args.tracks.map((t) => t.id)).toEqual(['/m/a.flac', '/m/b.flac']);
});

test('the selection can become a new playlist with a given name', async ({ page }) => {
  await selectFirstTwo(page);
  await page.locator('.bulk-bar button', { hasText: /Agregar a una lista|Add to playlist/ }).click();

  const picker = page.locator('app-playlist-picker');
  await picker.locator('input.field').fill('Nueva del usuario');
  await picker.locator('button', { hasText: /Crear|Create/ }).click();

  const saved = await callsOf(page, 'save_local_playlist');
  const args = saved[0]?.args as { name: string; mode: string; tracks: Array<{ id: string }> };
  expect(args.name).toBe('Nueva del usuario');
  expect(args.mode).toBe('Local');
  expect(args.tracks).toHaveLength(2);
});

/**
 * Tracks already in the playlist are skipped silently: the append carries only
 * the new ones and the note reports the real count. (MusicBee asks before
 * allowing duplicates; we chose silence — odd/tasks/g-music-mvp.md L166.)
 */
test('tracks already in the playlist are skipped silently', async ({ page }) => {
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__calls'] = calls;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 630 };
        if (cmd === 'list_local_playlists')
          return [
            {
              id: 'l1',
              name: 'Road trip',
              mode: 'Local',
              tracks: [{ id: '/m/a.flac', title: 'Alpha', artist: 'Ado', duration: 200 }],
            },
          ];
        if (cmd === 'append_local_playlist_tracks')
          return { id: 'l1', name: 'Road trip', mode: 'Local', tracks: [] };
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, TRACKS);

  await selectFirstTwo(page);
  await page.locator('.bulk-bar button', { hasText: /Agregar a una lista|Add to playlist/ }).click();
  const picker = page.locator('app-playlist-picker');
  await expect(picker).toBeVisible();
  await picker.locator('select').selectOption('l1');
  await picker.locator('button', { hasText: /Agregar|Add/ }).click();

  const appended = await callsOf(page, 'append_local_playlist_tracks');
  expect(appended).toHaveLength(1);
  const args = appended[0]?.args as { id: string; tracks: Array<{ id: string }> };
  expect(args.id).toBe('l1');
  expect(args.tracks.map((t) => t.id)).toEqual(['/m/b.flac']);
  await expect(page.locator('.saved-note')).toContainText('1');
});
