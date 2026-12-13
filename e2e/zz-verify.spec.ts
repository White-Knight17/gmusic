import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/** Verifier probes for odd/tasks/server-selection-family.md S2.2/S2.3. */
async function installServer(page: import('@playwright/test').Page): Promise<void> {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const favs = [1, 2, 3, 4, 5].map((n) => ({ id: `f${n}`, title: `Fav ${n}`, artist: 'Ado', album: 'Best', duration: 120 }));
    const finds = [1, 2, 3, 4].map((n) => ({ id: `q${n}`, title: `Find ${n}`, artist: 'Ado', album: 'Best', duration: 100 }));
    const base = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1, convertFileSrc: (pp: string) => pp,
      invoke: async () => null,
    };
    const w0 = window as unknown as Record<string, unknown>;
    w0['__TAURI_INTERNALS__'] = base;
    const w = window as unknown as Record<string, unknown> & {
      __invoked?: Array<[string, unknown]>;
      __TAURI_INTERNALS__: { invoke: (cmd: string, args?: unknown) => Promise<unknown> };
    };
    w.__invoked = [];
    const inner = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: unknown) => {
      w.__invoked?.push([cmd, args]);
      if (cmd === 'get_starred') return favs;
      if (cmd === 'search3') return { artist: [{ id: 'ar1', name: 'Ado' }], album: [{ id: 'al1', title: 'Best', artist: 'Ado' }], song: finds };
      if (cmd === 'get_artists') return [];
      if (cmd === 'list_server_albums') return [];
      if (cmd === 'get_music_folders') return [];
      return inner(cmd, args);
    };
  });
}

const inv = (page: import('@playwright/test').Page) =>
  page.evaluate(() => (window as unknown as { __invoked: Array<[string, Record<string, unknown>]> }).__invoked ?? []);

/** S4 (favorites): a PARTIAL multi-row selection plays ONLY the selection. */
test('favorites: partial selection plays only the selection', async ({ page }) => {
  await installServer(page);
  await page.goto('/favorites');
  const rows = page.locator('.favs .rows > .row');
  await expect(rows.first()).toBeVisible();

  await rows.nth(1).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(1).click({ button: 'right' });
  await page.locator('.ctx-menu').getByRole('menuitem', { name: 'Reproducir', exact: true }).click();

  const played = (await inv(page)).filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('f2'); // starts at Fav 2, NOT the list head
  const text = await page.locator('.status span', { hasText: /en cola|in queue/ }).first().innerText();
  expect(/(\d+) (?:en cola|in queue)/.exec(text)?.[1]).toBe('2'); // queue = the selection, not the 5-row list
  expect(await page.locator('.upnext .row .name').allInnerTexts()).toEqual(['Fav 4']);
});

/** S2 (library): Esc cancels the open menu first and keeps the selection; the
    second Esc clears it. */
test('library: escape closes the menu first, the selection after', async ({ page }) => {
  await installServer(page);
  await page.goto('/library?q=ado');
  const rows = page.locator('.library .results > .row.song');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(0).click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();

  await page.keyboard.press('Escape');
  await expect(page.locator('.ctx-menu')).toHaveCount(0);
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(2);

  await page.keyboard.press('Escape');
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(0);
});

/** S2 hygiene: a re-run search (or Limpiar) drops the stale selection. */
test('library: a new search starts unmarked', async ({ page }) => {
  await installServer(page);
  await page.goto('/library?q=ado');
  const rows = page.locator('.library .results > .row.song');
  await expect(rows.first()).toBeVisible();

  await rows.nth(1).click();
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(1);

  await page.locator('.pm-btn').click();
  await page.locator('.pm-chip', { hasText: 'Buscar' }).click();
  await expect(rows.first()).toBeVisible();
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(0);

  await rows.nth(1).click();
  await page.locator('.pm-btn').click();
  await page.locator('.pm-chip', { hasText: 'Limpiar' }).click();
  await expect(page.locator('.library .results')).toHaveCount(0);
  await expect(page.locator('.library .row.song.selected')).toHaveCount(0);
});

/** Ctrl+A ownership: each surface answers with its OWN rows; switching views
    destroys the component, so no stale cross-surface marks survive. */
test('ctrl+A never crosses surfaces', async ({ page }) => {
  await installServer(page);
  await page.goto('/library?q=ado');
  await expect(page.locator('.library .results > .row.song').first()).toBeVisible();

  await page.keyboard.press('Control+a');
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(4);

  await page.locator('.tab-add').click();
  await page.getByRole('menuitem', { name: 'Favoritos' }).click();
  await expect(page.locator('.favs .rows > .row').first()).toBeVisible();
  await page.keyboard.press('Control+a');
  await expect(page.locator('.favs .rows > .row.selected')).toHaveCount(5);
  await expect(page.locator('.library')).toHaveCount(0);

  await page.getByRole('tab', { name: 'Servidor Navidrome' }).click();
  await expect(page.locator('.library .results > .row.song').first()).toBeVisible();
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(0);
});
