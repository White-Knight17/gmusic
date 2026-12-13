import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const LOCAL = [
  {
    id: 'l1',
    name: 'Road trip',
    mode: 'Local',
    tracks: [
      { id: '/music/a.flac', title: 'Alpha', artist: 'Ado', duration: 200 },
      { id: '/music/b.flac', title: 'Beta', artist: 'Aimer', duration: 180 },
    ],
  },
  {
    id: 'l2',
    name: 'Focus',
    mode: 'Local',
    tracks: [],
  },
];

const SERVER = [
  { id: 's1', name: 'DeadLock', song_count: 28, duration: 4000 },
  { id: 's2', name: 'Night drive', song_count: 12, duration: 2000 },
];

/** Every invoke the view makes, so the test can assert the right one ran. */
type Calls = Array<{ cmd: string; args: Record<string, unknown> }>;

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(
    ({ local, server }) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: Calls = [];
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
          if (cmd === 'list_local_playlists') return local;
          if (cmd === 'get_playlists') return server;
          if (cmd === 'list_smart_playlists') return [];
          if (cmd === 'get_local_folder') return '/music';
          if (cmd === 'list_local_tracks') return [];
          if (cmd === 'library_stats') return { files: 0, bytes: 0, duration_secs: 0 };
          if (cmd === 'plugin:event|listen') return 1;
          return null;
        },
      };
    },
    { local: LOCAL, server: SERVER },
  );
});

const callsOf = (page: import('@playwright/test').Page, cmd: string) =>
  page.evaluate(
    (name) =>
      ((window as unknown as Record<string, any>)['__calls'] as Calls).filter((c) => c.cmd === name),
    cmd,
  );

test('playlists are square cards with a name, a rename and a delete, in both libraries', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await page.goto('/playlists');
  await expect(page.locator('.pl-card')).toHaveCount(4);

  // Square: the card art must be as tall as it is wide.
  const box = await page.locator('.pl-card .art').first().boundingBox();
  expect(box).not.toBeNull();
  expect(Math.abs((box?.width ?? 0) - (box?.height ?? 0))).toBeLessThanOrEqual(1);

  // Names and counts.
  await expect(page.locator('.pl-card', { hasText: 'Road trip' })).toContainText('2 temas');
  await expect(page.locator('.pl-card', { hasText: 'DeadLock' })).toContainText('28 temas');

  // Rename a local playlist through the in-app dialog (no window.prompt).
  await page.locator('.pl-card', { hasText: 'Road trip' }).locator('.more').click();
  await page.locator('.card-menu button', { hasText: /Renombrar|Rename/ }).click();
  const dialog = page.locator('app-prompt-dialog');
  await expect(dialog).toBeVisible();
  await dialog.locator('input.field').fill('Road trip 2026');
  await dialog.locator('button', { hasText: /Renombrar|Rename/ }).click();
  expect(await callsOf(page, 'rename_local_playlist')).toEqual([
    { cmd: 'rename_local_playlist', args: { id: 'l1', name: 'Road trip 2026' } },
  ]);

  // Opening a card shows its tracks, and the detail lives in the URL now:
  // the app's back strip closes it and forward re-opens it.
  await page.locator('.pl-card', { hasText: 'Road trip' }).locator('.art').click();
  await expect(page.locator('.detail-title h2')).toHaveText('Road trip');
  await expect(page.locator('.track')).toHaveCount(2);
  await expect(page.locator('.detail-head .back')).toHaveCount(0);
  await expect(page).toHaveURL(/open=l1/);

  await page.locator('.tab-nav').first().click();
  await expect(page.locator('.pl-card')).toHaveCount(4);
  await expect(page).toHaveURL(/\/playlists$/);

  await page.locator('.tab-nav').nth(1).click();
  await expect(page.locator('.detail-title h2')).toHaveText('Road trip');
});

test('a new playlist can be created and a server playlist deleted', async ({ page }) => {
  await page.goto('/playlists');

  await page.locator('button', { hasText: /Nueva lista|New playlist/ }).click();
  const dialog = page.locator('app-prompt-dialog');
  await dialog.locator('input.field').fill('Mi lista');
  await dialog.locator('button', { hasText: /Crear|Create/ }).click();

  const saved = await callsOf(page, 'save_local_playlist');
  expect(saved[0]?.args).toMatchObject({ name: 'Mi lista', tracks: [] });

  // The dialog has to be gone AND the reload finished before the next click:
  // a card rebuilt mid-click would swallow it.
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(async () => (await callsOf(page, 'list_local_playlists')).length)
    .toBeGreaterThanOrEqual(2);
  await expect(page.locator('.pl-card')).toHaveCount(4);

  // Server delete goes through the new backend command.
  await page.locator('.pl-card', { hasText: 'DeadLock' }).locator('.more').click();
  await page.locator('.card-menu button', { hasText: /Borrar|Eliminar|Delete/ }).click();
  await expect(dialog).toBeVisible();
  await dialog.locator('button.danger').click();

  expect(await callsOf(page, 'delete_server_playlist')).toEqual([
    { cmd: 'delete_server_playlist', args: { id: 's1' } },
  ]);
});
