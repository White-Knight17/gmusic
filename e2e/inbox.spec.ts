import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * MusicBee's Inbox: the newest files in the library, with what the user already
 * processed hidden until asked for.
 *
 * The backend (inbox.json + the catalog query) predates the view: it shipped
 * without a screen in 2.4, so every command here was unreachable. These tests
 * pin the UI end — the list, the processed marker, the gestures every list
 * shares, and the actions the view owns.
 */
const TRACK = (name: string, title: string) => ({
  path: `/music/${name}.flac`,
  title,
  artist: 'Ado',
  album: 'Best',
  duration: 200,
  track: 1,
  year: 2020,
  genre: 'J-Pop',
  album_artist: 'Ado',
  disc: 1,
});

const NEWEST = [
  { track: TRACK('newest', 'Usseewa'), processed: false },
  { track: TRACK('second', 'Gira Gira'), processed: false },
  { track: TRACK('third', 'Odo'), processed: true },
];

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((entries) => {
    const w = window as unknown as Record<string, unknown>;
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__calls'] = calls;
    // The mock tracks what was marked, so the reload the view does afterwards
    // sees the same state the backend would have persisted.
    const marked = new Set<string>();
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'inbox_entries') {
          const all = Boolean((args ?? {})['includeProcessed']);
          return (entries as Array<{ track: { path: string }; processed: boolean }>)
            .map((entry) => ({ ...entry, processed: entry.processed || marked.has(entry.track.path) }))
            .filter((entry) => all || !entry.processed);
        }
        if (cmd === 'mark_inbox_processed') {
          const paths = (args ?? {})['paths'] as string[];
          paths.forEach((path) => marked.add(path));
          return paths.length;
        }
        if (cmd === 'restore_inbox_processed') {
          const paths = (args ?? {})['paths'] as string[];
          const before = marked.size;
          if (!paths.length) {
            marked.clear();
          } else {
            paths.forEach((path) => marked.delete(path));
          }
          return before - marked.size;
        }
        if (cmd === 'set_local_rating') return 0;
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, NEWEST);
});

const callsOf = (page: import('@playwright/test').Page, cmd: string) =>
  page.evaluate(
    (name) =>
      (
        (window as unknown as Record<string, unknown>)['__calls'] as Array<{
          cmd: string;
          args: Record<string, unknown>;
        }>
      ).filter((call) => call.cmd === name),
    cmd,
  );

const rows = (page: import('@playwright/test').Page) => page.locator('.inbox .grid tbody tr');

test('the inbox lists the newest files and hides the processed ones', async ({ page }) => {
  await page.goto('/inbox');

  await expect(rows(page)).toHaveCount(2);
  await expect(page.locator('.inbox')).toContainText('Usseewa');
  await expect(page.locator('.inbox')).not.toContainText('Odo');

  const asked = await callsOf(page, 'inbox_entries');
  expect(asked).toHaveLength(1);
  expect(asked[0].args['includeProcessed']).toBe(false);
});

test('showing processed entries re-reads the list and marks them', async ({ page }) => {
  await page.goto('/inbox');
  await page.locator('.inbox .show-processed').check();

  await expect(rows(page)).toHaveCount(3);
  await expect(page.locator('.inbox tr.is-processed')).toHaveCount(1);
  const asked = await callsOf(page, 'inbox_entries');
  expect(asked[asked.length - 1].args['includeProcessed']).toBe(true);
});

test('one click marks the row and two clicks play it', async ({ page }) => {
  await page.goto('/inbox');

  await rows(page).first().click();
  expect(await callsOf(page, 'play_local_track')).toHaveLength(0);
  await expect(rows(page).first()).toHaveClass(/active/);

  await rows(page).first().click();
  const played = await callsOf(page, 'play_local_track');
  expect(played).toHaveLength(1);
  expect(played[0].args['path']).toBe('/music/newest.flac');
});

test('Ctrl+click builds a selection the bulk bar can act on', async ({ page }) => {
  await page.goto('/inbox');

  await rows(page).nth(0).click();
  await rows(page).nth(1).click({ modifiers: ['Control'] });

  await expect(page.locator('.inbox tr.selected')).toHaveCount(2);
  await expect(page.locator('.inbox .bulk-bar')).toContainText(/2/);
});

test('marking a row processed calls the command and drops it from the list', async ({ page }) => {
  await page.goto('/inbox');

  // The row's own hover action, not the bulk bar: this is the per-row path.
  const row = rows(page).first();
  await row.hover();
  await row.locator('[data-act="mark-processed"]').click();

  const marked = await callsOf(page, 'mark_inbox_processed');
  expect(marked).toHaveLength(1);
  expect(marked[0].args).toEqual({ paths: ['/music/newest.flac'] });
  await expect(page.locator('.inbox')).not.toContainText('Usseewa');
});

test('Shift+click extends the range from the last row touched', async ({ page }) => {
  await page.goto('/inbox');

  await rows(page).nth(0).click();
  await rows(page).nth(1).click({ modifiers: ['Shift'] });

  await expect(page.locator('.inbox tr.selected')).toHaveCount(2);
});

test('the bulk bar can mark the whole selection at once', async ({ page }) => {
  await page.goto('/inbox');
  await rows(page).nth(0).click();
  await rows(page).nth(1).click({ modifiers: ['Control'] });

  await page.locator('.inbox .bulk-bar [data-act="mark-processed"]').click();

  const marked = await callsOf(page, 'mark_inbox_processed');
  expect(marked).toHaveLength(1);
  expect(marked[0].args).toEqual({
    paths: ['/music/newest.flac', '/music/second.flac'],
  });
});

test('restore all sends an empty list, which the backend reads as everything', async ({ page }) => {
  await page.goto('/inbox');
  await page.locator('.inbox .show-processed').check();
  await page.locator('.inbox .restore-all').click();

  const restored = await callsOf(page, 'restore_inbox_processed');
  expect(restored).toHaveLength(1);
  expect(restored[0].args).toEqual({ paths: [] });
});

test('the row menu carries the inbox actions on top of the shared ones', async ({ page }) => {
  await page.goto('/inbox');
  await rows(page).first().click({ button: 'right' });

  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  await expect(menu).toContainText(/Reproducir|Play/);
  await expect(menu).toContainText(/procesad|processed/i);
  await expect(menu).toContainText(/carpeta|folder/i);
});
