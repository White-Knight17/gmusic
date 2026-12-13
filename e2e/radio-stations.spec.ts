import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * Server radio stations: the CRUD the UI never called.
 *
 * The commands existed and were tested at the client level (wiremock in
 * `src-tauri/src/subsonic/tests.rs`) while no screen invoked them. These tests
 * pin the UI end: the destination switch, create, edit, delete and the
 * right-click menu.
 */
const STATIONS = [
  { id: 's1', name: 'Jazz FM', stream_url: 'http://stream.example/jazz' },
  { id: 's2', name: 'Blues FM', stream_url: 'http://stream.example/blues' },
];

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((stations) => {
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
        if (cmd === 'get_radio_stations') return stations;
        if (cmd === 'list_radio_favorites') return [];
        if (cmd === 'radio_directory_countries') return [];
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, STATIONS);
});

/** S2 (odd/tasks/selection-remaining-views.md): every radio list answers
 * the extended-selection contract and its menu acts on the marked set. */
const FAVORITES = [
  { id: 'f1', name: 'Fav One', url: 'http://stream.example/one' },
  { id: 'f2', name: 'Fav Two', url: 'http://stream.example/two' },
  { id: 'f3', name: 'Fav Three', url: 'http://stream.example/three' },
];

test('favorite rows follow the selection contract', async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((favorites) => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string) => {
        if (cmd === 'list_radio_favorites') return favorites;
        if (cmd === 'get_radio_stations') return [];
        if (cmd === 'radio_directory_countries') return [];
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, FAVORITES);
  await page.goto('/radio');
  const rows = page.locator('.rows .row.fav-row');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await expect(page.locator('.rows .row.fav-row.selected')).toHaveCount(1);

  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.rows .row.fav-row.selected')).toHaveCount(2);

  // Shift from the Ctrl-moved anchor: the range is rows 1..2.
  await rows.nth(1).click({ modifiers: ['Shift'], delay: 120 });
  await expect(page.locator('.rows .row.fav-row.selected')).toHaveCount(2);

  await page.keyboard.press('Escape');
  await expect(page.locator('.rows .row.fav-row.selected')).toHaveCount(0);
});

test('the favorites menu removes the marked set', async ({ page }) => {
  page.on('dialog', (dialog) => void dialog.accept());
  await installPageQuery(page);
  await page.addInitScript((favorites) => {
    const w = window as unknown as Record<string, unknown>;
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__calls'] = calls;
    w['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'list_radio_favorites') return favorites;
        if (cmd === 'get_radio_stations') return [];
        if (cmd === 'radio_directory_countries') return [];
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, FAVORITES);
  await page.goto('/radio');
  const rows = page.locator('.rows .row.fav-row');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(0).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await page.locator('.ctx-menu [role="menuitem"]', { hasText: /Quitar|Remove/ }).click();

  const removed = await callsOf(page, 'remove_radio_favorite');
  expect(removed.map((call) => call.args.id)).toEqual(['f1', 'f2']);
  await expect(page.locator('.rows .row.fav-row')).toHaveCount(1);
});

test('the server menu deletes the marked set', async ({ page }) => {
  page.on('dialog', (dialog) => void dialog.accept());
  await page.goto('/radio');
  const rows = page.locator('.rows .row.srv-row');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(0).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await page.locator('.ctx-menu [role="menuitem"]', { hasText: /Borrar|Delete/ }).click();

  const removed = await callsOf(page, 'delete_radio_station');
  expect(removed.map((call) => call.args.id).sort()).toEqual(['s1', 's2']);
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

test('the destination switch only appears when the server answers', async ({ page }) => {
  await page.goto('/radio');
  const toggle = page.locator('.station-form .view-toggle');
  await expect(toggle).toBeVisible();
  await expect(toggle.locator('button[data-target="server"]')).toContainText(/Servidor|Server/);
});

test('a new station goes to the server when that target is chosen', async ({ page }) => {
  await page.goto('/radio');
  await page.locator('.station-form button[data-target="server"]').click();
  await page.fill('input[name="station-name"]', 'Soul FM');
  await page.fill('input[name="station-url"]', 'http://stream.example/soul');
  await page.locator('.station-form button[type="submit"]').click();

  const created = await callsOf(page, 'create_radio_station');
  expect(created).toHaveLength(1);
  expect(created[0].args).toEqual({ name: 'Soul FM', streamUrl: 'http://stream.example/soul' });
  // The list is re-read, so the new row can appear without a manual refresh.
  expect((await callsOf(page, 'get_radio_stations')).length).toBeGreaterThan(1);
});

test('editing a server station becomes an update of the same id', async ({ page }) => {
  await page.goto('/radio');
  const row = page.locator('.rows .row', { hasText: 'Jazz FM' });
  await row.locator('[data-act="edit"]').click();

  await expect(page.locator('input[name="station-name"]')).toHaveValue('Jazz FM');
  await expect(page.locator('.station-form button[type="submit"]')).toContainText(/Actualizar|Update/);

  await page.fill('input[name="station-name"]', 'Jazz FM 2');
  await page.locator('.station-form button[type="submit"]').click();

  const updated = await callsOf(page, 'update_radio_station');
  expect(updated).toHaveLength(1);
  expect(updated[0].args).toEqual({
    id: 's1',
    name: 'Jazz FM 2',
    streamUrl: 'http://stream.example/jazz',
  });
  expect(await callsOf(page, 'create_radio_station')).toHaveLength(0);
});

test('deleting a server station asks first and then calls the command', async ({ page }) => {
  page.on('dialog', (dialog) => void dialog.accept());
  await page.goto('/radio');
  const row = page.locator('.rows .row', { hasText: 'Blues FM' });
  await row.locator('[data-act="delete"]').click();

  const removed = await callsOf(page, 'delete_radio_station');
  expect(removed).toHaveLength(1);
  expect(removed[0].args).toEqual({ id: 's2' });
});

test('right click on a server station offers play, edit and delete', async ({ page }) => {
  await page.goto('/radio');
  await page.locator('.rows .row', { hasText: 'Jazz FM' }).click({ button: 'right' });

  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('button[role="menuitem"]')).toHaveCount(3);
  await expect(menu).toContainText(/Reproducir|Play/);
  await expect(menu).toContainText(/Editar|Edit/);
  await expect(menu).toContainText(/Borrar|Delete/);
});
