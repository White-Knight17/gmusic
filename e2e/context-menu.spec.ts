import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * Right-click belongs to the app. The WebView's own menu (Inspect / Reload) is
 * development noise and must never appear; editable fields are the exception
 * because Cut/Copy/Paste is genuinely useful there.
 */
test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks')
          return [
            {
              path: '/m/a1.flac',
              title: 'New Genesis',
              artist: 'Ado',
              album: 'One Piece Film Red',
              duration: 231,
              year: 2022,
              genre: 'J-Pop',
              disc: 1,
              track: 1,
            },
          ];
        if (cmd === 'library_stats') return { files: 1, bytes: 1, duration_secs: 231 };
        if (cmd === 'library_page') {
          return {
            rows: [
              {
                track: {
                  path: '/m/a1.flac',
                  title: 'New Genesis',
                  artist: 'Ado',
                  album: 'One Piece Film Red',
                  duration: 231,
                  year: 2022,
                  genre: 'J-Pop',
                  disc: 1,
                  track: 1,
                },
                rating: 0,
                group: null,
              },
            ],
            total: 1,
          };
        }
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });
});

/** True when the page cancelled the contextmenu event (native menu suppressed). */
async function suppressed(page: import('@playwright/test').Page, selector: string) {
  return page.evaluate((sel) => {
    const element = document.querySelector(sel) as HTMLElement | null;
    if (!element) return null;
    const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    return !element.dispatchEvent(event);
  }, selector);
}

test('right click never opens the WebView menu, and rows open the app one', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr').first().waitFor();

  for (const surface of ['.grid thead th', '.table-scroll', '.head', 'app-queue-panel']) {
    expect(await suppressed(page, surface)).toBe(true);
  }

  // Track rows keep their own menu: header plus grouped actions.
  await page.locator('.grid tbody tr').first().click({ button: 'right' });
  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('.tm-head')).toContainText('New Genesis');
  await expect(menu.locator('.tm-head')).toContainText('Ado');
  await expect(menu.locator('button', { hasText: /Reproducir|Play/ }).first()).toBeVisible();
  // The rating section is named and says how to clear it: five stars plus 0.
  await expect(menu.locator('.tm-rate-title')).toHaveText(/Calificación|Rating/);
  await expect(menu.locator('.tm-star')).toHaveCount(5);
  await expect(menu.locator('.tm-rate-clear')).toHaveAccessibleName(
    /Sin calificación|No rating/,
  );
  await expect(menu).toContainText(/lista|playlist/i);

  // Esc closes it, like before.
  await page.keyboard.press('Escape');
  await expect(page.locator('.ctx-menu')).toHaveCount(0);

  // Search lives in a submenu now.
  await page.locator('.grid tbody tr').first().click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Buscar|Search/ }).first().click();
  await expect(page.locator('.tm-submenu')).toBeVisible();
  await page.locator('.tm-submenu button', { hasText: /Buscar este artista|Find this artist/ }).click();
  await expect(page.locator('input.filter')).toHaveValue(/artist:/);

  // The same menu is reachable without right click: every row has a "⋯".
  await page.locator('.grid tbody tr .row-menu').first().click();
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.ctx-menu')).toHaveCount(0);
});

test('editable fields keep the native cut/copy/paste menu', async ({ page }) => {
  await page.goto('/local');
  await page.locator('input.filter').waitFor();
  expect(await suppressed(page, 'input.filter')).toBe(false);
});

const sentCalls = (page: import('@playwright/test').Page, cmd: string) =>
  page.evaluate(
    (name) =>
      (
        (window as unknown as Record<string, unknown>)['__sent'] as Array<{
          cmd: string;
          args: Record<string, unknown>;
        }>
      ).filter((call) => call.cmd === name),
    cmd,
  );

/**
 * MusicBee's `Send To:` — the row menu reaches the two engines that already
 * exist (converter and device sync), on the clicked row or on the whole
 * selection, and nothing runs without the click.
 */
test('the row menu sends a copy or the selection to a folder', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    const tracks = ['New Genesis', 'Utakata'].map((title, index) => ({
      path: `/m/a${index + 1}.flac`,
      title,
      artist: 'Ado',
      album: 'One Piece Film Red',
      duration: 231,
      year: 2022,
      genre: 'J-Pop',
      disc: 1,
      track: index + 1,
    }));
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__sent'] = calls;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 2, bytes: 1, duration_secs: 462 };
        if (cmd === 'library_page') {
          return { rows: tracks.map((track) => ({ track, rating: 0, group: null })), total: tracks.length };
        }
        // The folder picker answers like the system dialog would.
        if (cmd === 'plugin:dialog|open') return '/out';
        if (cmd === 'convert_files') {
          const paths = (args ?? {})['paths'] as string[];
          return paths.map((path) => ({ input: path, output: `${path}.mp3`, error: null }));
        }
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });

  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const rows = page.locator('.grid tbody tr');
  await rows.first().waitFor();

  // Both entries are in the row menu, with their labels.
  await rows.first().click({ button: 'right' });
  const menu = page.locator('.ctx-menu');
  await expect(menu.locator('[data-extra="convert"]')).toHaveText(/Convertir copia|Convert copy/);
  await expect(menu.locator('[data-extra="device"]')).toHaveText(/Enviar al dispositivo|Send to device/);

  // Before the click, no engine ran.
  expect(await sentCalls(page, 'convert_files')).toHaveLength(0);

  // One row: the clicked path goes to the converter, with the bulk bar's
  // format and bitrate, and the answer is reported.
  await menu.locator('[data-extra="convert"]').click();
  await expect(page.locator('.send-note')).toContainText(/Se convirti|Converted/);
  const first = await sentCalls(page, 'convert_files');
  expect(first).toHaveLength(1);
  expect(first[0].args['paths']).toEqual(['/m/a1.flac']);
  expect(first[0].args['destination']).toBe('/out');
  expect(first[0].args['format']).toBe('mp3');
  expect(first[0].args['bitrate']).toBe(192);

  // Two rows selected: the same action carries the whole selection.
  // Escape clears what the menu gesture selected, so the checkboxes start empty.
  await page.keyboard.press('Escape');
  await expect(page.locator('.grid tbody tr.selected')).toHaveCount(0);
  const boxes = page.locator('.grid tbody tr input[type="checkbox"]');
  await boxes.nth(0).click();
  await boxes.nth(1).click();
  await expect(page.locator('.grid tbody tr.selected')).toHaveCount(2);
  await rows.first().click({ button: 'right' });
  await page.locator('.ctx-menu [data-extra="convert"]').click();
  await expect
    .poll(async () => (await sentCalls(page, 'convert_files')).length)
    .toBe(2);
  const second = await sentCalls(page, 'convert_files');
  expect(second[1].args['paths']).toEqual(['/m/a1.flac', '/m/a2.flac']);
});

/**
 * `Send To: device` chains the engine Ajustes already uses. Three answers the
 * user must hear: no template configured, nothing left to copy, and the count.
 */
test('Send to device reports a missing template, an empty plan and the copies', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, unknown>;
    // The user cleared the template field in Preferences.
    localStorage.setItem('gm.syncTemplate', '');
    const tracks = ['New Genesis', 'Utakata'].map((title, index) => ({
      path: `/m/a${index + 1}.flac`,
      title,
      artist: 'Ado',
      album: 'One Piece Film Red',
      duration: 231,
      year: 2022,
      genre: 'J-Pop',
      disc: 1,
      track: index + 1,
    }));
    const calls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    w['__sent'] = calls;
    // `empty` plans copies outside the selection; `full` plans them all.
    w['__planMode'] = 'empty';
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 2, bytes: 1, duration_secs: 462 };
        if (cmd === 'library_page') {
          return { rows: tracks.map((track) => ({ track, rating: 0, group: null })), total: tracks.length };
        }
        if (cmd === 'plugin:dialog|open') return '/device';
        if (cmd === 'plan_device_sync') {
          const mode = (window as unknown as { __planMode: string }).__planMode;
          const copies = tracks.map((track) => ({
            from: mode === 'empty' ? `/music/${track.title}.flac` : track.path,
            to: `/device/${track.title}.flac`,
            bytes: 1,
          }));
          return { copies, skipped: 0, total_bytes: copies.length };
        }
        if (cmd === 'apply_device_sync') {
          return [(args?.['copies'] as unknown[]).length, []];
        }
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  });

  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const rows = page.locator('.grid tbody tr');
  await rows.first().waitFor();

  // No template: the action says so and stops before the folder dialog.
  await rows.first().click({ button: 'right' });
  await page.locator('.ctx-menu [data-extra="device"]').click();
  await expect(page.locator('.send-note')).toContainText(/plantilla|template/i);
  expect(await sentCalls(page, 'plan_device_sync')).toHaveLength(0);
  expect(await sentCalls(page, 'plugin:dialog|open')).toHaveLength(0);

  // With the template from Preferences, an empty plan for the scope is said.
  await page.evaluate(() =>
    localStorage.setItem('gm.syncTemplate', '{album_artist}/{album}/{track} - {title}.{ext}'),
  );
  await rows.first().click({ button: 'right' });
  await page.locator('.ctx-menu [data-extra="device"]').click();
  await expect(page.locator('.send-note')).toContainText(/al día|up to date/i);
  expect(await sentCalls(page, 'apply_device_sync')).toHaveLength(0);
  const planned = await sentCalls(page, 'plan_device_sync');
  expect(planned).toHaveLength(1);
  expect(planned[0].args['destination']).toBe('/device');
  expect(planned[0].args['template']).toBe('{album_artist}/{album}/{track} - {title}.{ext}');

  // A plan that matches copies both selected rows and reports the count.
  await page.evaluate(() => ((window as unknown as { __planMode: string }).__planMode = 'full'));
  await page.keyboard.press('Escape');
  const boxes = page.locator('.grid tbody tr input[type="checkbox"]');
  await boxes.nth(0).click();
  await boxes.nth(1).click();
  await expect(page.locator('.grid tbody tr.selected')).toHaveCount(2);
  await rows.first().click({ button: 'right' });
  await page.locator('.ctx-menu [data-extra="device"]').click();
  await expect(page.locator('.send-note')).toContainText(/Copiados|Copied/);
  const applied = await sentCalls(page, 'apply_device_sync');
  expect(applied).toHaveLength(1);
  const copies = applied[0].args['copies'] as Array<{ from: string }>;
  expect(copies.map((op) => op.from)).toEqual(['/m/a1.flac', '/m/a2.flac']);
});

test('Album and Tracks rows open the same menu', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-album').first().waitFor();

  await page.locator('.at-track').first().click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await expect(page.locator('.ctx-menu .tm-head')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.ctx-menu')).toHaveCount(0);
});
