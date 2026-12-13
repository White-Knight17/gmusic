import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';
/**
 * A plain click selects its row; Ctrl+click adds. It used to clear instead of
 * selecting, so the first clicked row never entered the set: pick three, see
 * two.
 */
test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  // The local panel boots in Album and Tracks: these specs assert the table.
  await page.addInitScript(() => localStorage.setItem('gm.viewMode', 'list'));
  await page.addInitScript(() => {
    const tracks = Array.from({ length: 10 }, (_, i) => ({
      path: `/m/t${i + 1}.flac`, title: `T${i + 1}`, artist: 'Ado', album_artist: 'Ado',
      album: 'Best', duration: 200, year: 2025, genre: 'J-Pop', disc: 1, track: i + 1,
    }));
    (window as unknown as Record<string, unknown>)['__TAURI_INTERNALS__'] = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      transformCallback: () => 1, convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'start_scan') return null;
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: 10, bytes: 1, duration_secs: 2000 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') {
          return { rows: tracks.map((t) => ({ track: t, rating: 0, group: null })), total: tracks.length };
        }
        return null;
      },
    };
  });
});

test('the rows you click are the rows selected', async ({ page }) => {
  await page.goto('/local?view=artists&artist=Ado&album=Best');
  const rows = page.locator('.album-track');
  await expect(rows.first()).toBeVisible();
  console.log('row count:', await rows.count());

  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(7).click({ modifiers: ['Control'], delay: 120 });

  await settles(async () => {
    const selected = await page.locator('.album-track.selected').allInnerTexts();
    return selected.map((text) => text.split('\n')[0].trim());
  }).toEqual(['1', '3', '8']);
  await expect(page.locator('.bulk-bar')).toContainText('3 selected');
});

test('a plain row answers the pointer with a visible edge', async ({ page }) => {
  await page.goto('/local?view=artists&artist=Ado&album=Best');
  const row = page.locator('.album-track').nth(4);
  await expect(row).toBeVisible();
  await row.hover();
  const shadow = await row.evaluate((node) => getComputedStyle(node).boxShadow);
  expect(shadow).toContain('1px');
});

const albumTitles = (page: import('@playwright/test').Page) =>
  page.locator('.album-track.selected').allInnerTexts().then((rows) =>
    rows.map((text) => text.split('\n')[0].trim()),
  );

/** Shift+click replaces the selection with [anchor..clicked]; Ctrl+Shift adds
    the range; a repeated Shift recalculates from the same anchor. */
test('shift gestures follow the anchor contract', async ({ page }) => {
  await page.goto('/local?view=artists&artist=Ado&album=Best');
  const rows = page.locator('.album-track');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await rows.nth(4).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(2).click({ modifiers: ['Shift'], delay: 120 });
  await settles(() => albumTitles(page)).toEqual(['3', '4', '5']);

  // Gestures one after another need air between them: WebKit coalesces a
  // rapid burst into a dblclick and the second modifier click never lands
  // as its own gesture (the flake these waits remove).
  await page.waitForTimeout(400);
  await rows.nth(6).click({ modifiers: ['Control', 'Shift'], delay: 120 });
  await settles(() => albumTitles(page)).toEqual(['3', '4', '5', '6', '7']);

  await page.waitForTimeout(400);
  await rows.nth(1).click({ modifiers: ['Shift'], delay: 120 });
  await settles(() => albumTitles(page)).toEqual(['2', '3', '4', '5']);
});

/** Right click on an unselected row selects it alone; on a selected one it
    keeps the whole selection and opens the menu over it. */
test('right click respects and builds the selection', async ({ page }) => {
  await page.goto('/local?view=artists&artist=Ado&album=Best');
  const rows = page.locator('.album-track');
  await expect(rows.first()).toBeVisible();

  await rows.nth(7).click({ button: 'right' });
  await settles(() => albumTitles(page)).toEqual(['8']);
  await expect(page.locator('.ctx-menu .tm-head')).toBeVisible();

  await page.keyboard.press('Escape');
  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(0).click({ button: 'right' });
  await settles(() => albumTitles(page)).toEqual(['1', '3']);
});

/** The flat table follows the same anchor contract. */
test('shift+click replaces the range in the flat table', async ({ page }) => {
  await page.goto('/local?view=list');
  const rows = page.locator('.grid tbody tr');
  await expect(rows.first()).toBeVisible();

  await rows.nth(0).click();
  await rows.nth(4).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(2).click({ modifiers: ['Shift'], delay: 120 });
  await expect(page.locator('.grid tbody tr.selected')).toHaveCount(3);
});

/** Esc cancels the pending thing and never navigates: with a selection and
    in-app navigation behind it, Esc must clear the selection and stay put. */
test('escape clears the selection and stays put', async ({ page }) => {
  await page.goto('/local?view=list');
  const rows = page.locator('.grid tbody tr');
  await expect(rows.first()).toBeVisible();
  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await expect(page.locator('.grid tbody tr.selected')).toHaveCount(2);

  // In-app navigation so the app stack has a step behind the view.
  await page.locator('button[data-view="albumTracks"]').click();
  await page.waitForURL(/view=albumTracks/);
  await page.keyboard.press('Escape');
  await expect(page.locator('.at-track.selected')).toHaveCount(0);
  expect(new URL(page.url()).searchParams.get('view')).toBe('albumTracks');
});

test('selected rows stay marked in Album and Tracks when the pointer leaves', async ({ page }) => {
  await page.goto('/local?view=albumTracks');
  await page.addStyleTag({
    content: '*, *::before, *::after { transition: none !important; animation: none !important; }',
  });
  const row = page.locator('.at-track').nth(2);
  await expect(row).toBeVisible();
  await row.click({ modifiers: ['Control'], delay: 120 });
  await page.mouse.click(1, 1);

  const selectedRow = page.locator('.at-track.selected');
  await expect(selectedRow).toHaveCount(1);
  await expect(selectedRow).not.toBeFocused();
  const style = await selectedRow.evaluate((node) => {
    const computed = getComputedStyle(node);
    return {
      hovered: node.matches(':hover'),
      background: computed.backgroundColor,
      shadow: computed.boxShadow,
    };
  });
  expect(style.hovered).toBe(false);
  expect(style.background).not.toBe('rgba(0, 0, 0, 0)');
  expect(style.shadow).toContain('2px 0px 0px 0px inset');

  await selectedRow.hover();
  const hoverShadow = await selectedRow.evaluate((node) => getComputedStyle(node).boxShadow);
  expect(hoverShadow).toContain('2px 0px 0px 0px inset');
  expect(hoverShadow).toContain('0px 0px 0px 2px inset');
});

/**
 * The selection panel exists to act on SEVERAL rows: with one row it used to
 * cover the list showing "1 selected", and every single-track action already
 * lives in the row menu.
 */
test('the selection bar waits for a second row', async ({ page }) => {
  await page.goto('/local');
  const rows = page.locator('.grid tbody tr');
  await rows.first().waitFor();

  await rows.nth(0).click();
  await expect(page.locator('.grid tbody tr.selected')).toHaveCount(1);
  await expect(page.locator('.bulk-bar')).toHaveCount(0);

  await rows.nth(1).click({ modifiers: ['Control'] });
  await expect(page.locator('.bulk-bar')).toContainText('2 selected');
});

/**
 * The SERVER album page (`/album/:id`) answers the same extended contract as the
 * local table. It used to have no app-level selection at all: Ctrl+A only
 * painted the browser's native text highlight and the row menu acted on the
 * single right-clicked song, so "play the selection" played nothing of it.
 *
 * The fixture is deliberately out of payload order: the page shows disc, then
 * track, and every range in these specs is expressed in that visible order.
 */
/** Adds the server commands the album page needs on top of the file's mock. */
async function installServerAlbum(page: import('@playwright/test').Page): Promise<void> {
  await page.addInitScript(() => {
    type Payload = { id: string; title: string; track: number; disc_number: number };
    // Disc 1: s1..s3, disc 2: s4..s6, delivered shuffled.
    const payload: Payload[] = [
      { id: 's5', title: 'Song 5', track: 2, disc_number: 2 },
      { id: 's1', title: 'Song 1', track: 1, disc_number: 1 },
      { id: 's6', title: 'Song 6', track: 3, disc_number: 2 },
      { id: 's3', title: 'Song 3', track: 3, disc_number: 1 },
      { id: 's2', title: 'Song 2', track: 2, disc_number: 1 },
      { id: 's4', title: 'Song 4', track: 1, disc_number: 2 },
    ];
    const songs = payload.map((song) => ({
      ...song,
      artist: 'Various',
      album: 'Bloodstained 2',
      duration: 120,
    }));
    const w = window as unknown as Record<string, unknown> & {
      __invoked?: Array<[string, unknown]>;
      __TAURI_INTERNALS__: { invoke: (cmd: string, args?: unknown) => Promise<unknown> };
    };
    w.__invoked = [];
    const inner = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: unknown) => {
      w.__invoked?.push([cmd, args]);
      if (cmd === 'get_album') {
        return {
          id: (args as { id?: string })?.id,
          title: 'Bloodstained 2',
          artist: 'Various',
          cover_art: null,
          songs,
        };
      }
      if (cmd === 'get_playlists') {
        return [{ id: 'pl-1', name: 'Coins', song_count: 0, duration: 0 }];
      }
      return inner(cmd, args);
    };
  });
}

const serverInvoked = (page: import('@playwright/test').Page) =>
  page.evaluate(
    () => (window as unknown as { __invoked: Array<[string, Record<string, unknown>]> }).__invoked ?? [],
  );

/** Visible titles of the marked rows, in table order. */
/**
 * Angular's change detection is scheduled, not synchronous: a DOM read taken
 * right after a click races the repaint (observed on the loaded development
 * host: the selection lands, the `.selected` class arrives frames later). The
 * post-action asserts poll until the read settles instead of snapshotting.
 */
const settles = <T>(read: () => Promise<T>) =>
  expect.poll(read, { timeout: 2_000 });

const selectedTitles = (page: import('@playwright/test').Page) =>
  page.locator(`.album .tracks > li.selected .name`).allInnerTexts();

const serverRows = (page: import('@playwright/test').Page) => page.locator('.album .tracks > li');

async function openServerAlbum(page: import('@playwright/test').Page): Promise<void> {
  await installServerAlbum(page);
  await page.goto('/album/al-1');
  await expect(serverRows(page).first()).toBeVisible();
}

const menuItem = (page: import('@playwright/test').Page, name: string) =>
  page.locator('.ctx-menu').getByRole('menuitem', { name, exact: true });

/**
 * The queue panel is windowed (it only renders the rows around the viewport),
 * so the queue LENGTH is read from the status bar, which shows the whole queue.
 */
async function expectQueueSize(page: import('@playwright/test').Page, size: number): Promise<void> {
  // The queue count's own span: the whole footer concatenates the library
  // stats, the now-playing title (whose trailing digits made a footer-wide
  // regex grab the wrong number under load) and the update chip.
  // Polled for the same reason every post-action read here is: the repaint
  // is scheduled, and a single snapshot races it.
  await expect
    .poll(
      async () => {
        const text = await page
          .locator('.status span', { hasText: /en cola|in queue/ })
          .first()
          .innerText();
        const match = /(\d+) (?:en cola|in queue)/.exec(text);
        return match?.[1] ?? '';
      },
      { timeout: 2_000 },
    )
    .toBe(String(size));
}

/** Titles of the queue rows the panel renders, in queue order. */
const queueTitles = (page: import('@playwright/test').Page) =>
  page.locator('.upnext .row .name').allInnerTexts();


/** S1/S2/S4: Ctrl+A marks the whole loaded album and the menu plays all of it,
    starting at the FIRST row in visible order. */
test('ctrl+A marks the server album and the menu plays the whole selection', async ({ page }) => {
  await openServerAlbum(page);
  // The page renders disc → track, not payload order.
  expect(await serverRows(page).locator('.name').allInnerTexts()).toEqual([
    'Song 1', 'Song 2', 'Song 3', 'Song 4', 'Song 5', 'Song 6',
  ]);

  await page.keyboard.press('Control+a');
  await expect(page.locator('.album .tracks > li.selected')).toHaveCount(6);

  await serverRows(page).first().click({ button: 'right' });
  await menuItem(page, 'Reproducir').click();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('s1');

  // The queue is the whole selection, in visible order, and playback starts at
  // its first row: the panel's up-next tail begins with the second one.
  await expectQueueSize(page, 6);
  await settles(async () => (await queueTitles(page)).slice(0, 3)).toEqual(['Song 2', 'Song 3', 'Song 4']);
});

/** S2: Ctrl+click toggles one row and moves the anchor there. */
test('ctrl+click toggles a server album row', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await settles(() => selectedTitles(page)).toEqual(['Song 1', 'Song 3']);

  // Two ctrl+clicks on the SAME row, but not within one double-click window:
  // WebKit coalesces a same-row burst into a dblclick and the toggle lands
  // once (the flake this wait removes).
  await page.waitForTimeout(400);
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await settles(() => selectedTitles(page)).toEqual(['Song 1']);

  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(5).click({ modifiers: ['Control'], delay: 120 });
  await settles(() => selectedTitles(page)).toEqual(['Song 1', 'Song 3', 'Song 6']);
});

/** S2: a Shift range runs over the visible order, which crosses disc groups —
    the rows are one list per disc, but the order the user sees is disc → track. */
test('shift range follows the visible server album order across discs', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(0).click();
  await rows.nth(4).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(2).click({ modifiers: ['Shift'], delay: 120 });
  await settles(() => selectedTitles(page)).toEqual(['Song 3', 'Song 4', 'Song 5']);

  // Same anchor, a second Shift recalculates from it.
  await rows.nth(1).click({ modifiers: ['Shift'], delay: 120 });
  await settles(() => selectedTitles(page)).toEqual(['Song 2', 'Song 3', 'Song 4', 'Song 5']);

  // Across the disc boundary: last of disc 1 to first of disc 2.
  await rows.nth(2).click();
  await rows.nth(3).click({ modifiers: ['Shift'], delay: 120 });
  await settles(() => selectedTitles(page)).toEqual(['Song 3', 'Song 4']);
});

/** S3: right click keeps the selection when the row belongs to it and replaces
    it when it does not. */
test('right click respects and builds the server album selection', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(1).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  // Same-row burst (select then right-click): air between them, same reason.
  await page.waitForTimeout(400);
  await rows.nth(1).click({ button: 'right' });
  await settles(() => selectedTitles(page)).toEqual(['Song 2', 'Song 4']);
  await expect(page.locator('.ctx-menu')).toBeVisible();

  await page.keyboard.press('Escape');
  await page.waitForTimeout(400);
  await rows.nth(5).click({ button: 'right' });
  await settles(() => selectedTitles(page)).toEqual(['Song 6']);
  await expect(page.locator('.ctx-menu')).toBeVisible();
});

/** S2: Escape clears the selection (after closing an open menu). */
test('escape clears the server album selection', async ({ page }) => {
  await openServerAlbum(page);
  await page.keyboard.press('Control+a');
  await expect(page.locator('.album .tracks > li.selected')).toHaveCount(6);

  await page.keyboard.press('Escape');
  await expect(page.locator('.album .tracks > li.selected')).toHaveCount(0);
  expect(new URL(page.url()).pathname).toBe('/album/al-1');
});

/** S4: with ONE row every action is what it was before: the whole album is the
    queue and playback starts at the clicked song. */
test('one clicked row keeps the server album play path', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(1).click();
  await rows.nth(1).click({ button: 'right' });
  await menuItem(page, 'Reproducir').click();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('s2');

  // Today's path, unchanged: the queue is the whole album and playback starts
  // at the clicked song (Song 2, so its up-next tail starts at Song 3).
  await expectQueueSize(page, 6);
  await settles(async () => (await queueTitles(page)).slice(0, 3)).toEqual(['Song 3', 'Song 4', 'Song 5']);
});

/** S4: play next inserts the WHOLE selection after the current track, keeping
    the display order (not reversed by the repeated insert). */
test('play next inserts the whole server selection in order', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(0).click();
  await rows.nth(0).click({ button: 'right' });
  await menuItem(page, 'Reproducir').click();
  await expectQueueSize(page, 6);

  await rows.nth(4).click();
  await rows.nth(5).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(5).click({ button: 'right' });
  await menuItem(page, 'Reproducir siguiente').click();

  // Right after the playing Song 1 and before the rest of the album: the two
  // marked rows, in display order (a repeated insert must not reverse them).
  await expectQueueSize(page, 8);
  await settles(async () => (await queueTitles(page)).slice(0, 3)).toEqual(['Song 5', 'Song 6', 'Song 2']);
});

/** S4: add to queue appends the whole selection, in order. */
test('add to queue appends the whole server selection in order', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(1).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(3).click({ button: 'right' });
  await menuItem(page, 'Agregar a la cola').click();

  await expectQueueSize(page, 2);
  await settles(() => queueTitles(page)).toEqual(['Song 2', 'Song 4']);
});

/** S4: favorite and "add to the chosen playlist" act on every marked row. */
test('favorite and playlist act on every marked server row', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(1).click({ button: 'right' });
  await menuItem(page, 'Favorito').click();

  let calls = await serverInvoked(page);
  const starred = calls.filter(([cmd]) => cmd === 'star_song');
  expect(starred.map(([, args]) => args['id'])).toEqual(['s1', 's2']);
  expect(starred.every(([, args]) => args['starred'] === true)).toBe(true);

  await page.locator('.album-actions select').selectOption('pl-1');
  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(0).click({ button: 'right' });
  await menuItem(page, 'Agregar a la lista elegida').click();

  calls = await serverInvoked(page);
  const added = calls.filter(([cmd]) => cmd === 'add_tracks_to_playlist');
  expect(added).toHaveLength(1);
  expect(added[0]?.[1]?.['songIds']).toEqual(['s1', 's2']);
});

/** PRESERVE: the row's own ＋P button is a single-track action, unchanged: it
    adds that one song to the chosen playlist and nothing else. */
test('the row playlist button still adds only its own track', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);
  await page.locator('.album-actions select').selectOption('pl-1');
  await rows.nth(2).locator('button.mini').first().click();

  const calls = await serverInvoked(page);
  const added = calls.filter(([cmd]) => cmd === 'add_tracks_to_playlist');
  expect(added).toHaveLength(1);
  expect(added[0]?.[1]?.['songIds']).toEqual(['s3']);
});

/** The row buttons are actions, not row clicks: playing one keeps the marked
    set (a click on the row itself is what rewrites it). */
test('a row action button does not rewrite the selection', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(3).locator('button.play').click();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('s4');
  await settles(() => selectedTitles(page)).toEqual(['Song 1', 'Song 2']);
});

/** S5: the marked row is painted with the shared selection token, and the row
    area no longer answers with the browser's native text selection. */
test('the server album paints --bg-selected and drops native text selection', async ({ page }) => {
  await openServerAlbum(page);
  const rows = serverRows(page);

  await rows.nth(2).click();
  const selected = page.locator('.album .tracks > li.selected');
  await expect(selected).toHaveCount(1);

  const expected = await page.evaluate(() => {
    const probe = document.createElement('div');
    probe.style.background = 'var(--bg-selected)';
    document.body.appendChild(probe);
    const color = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return color;
  });
  const painted = await selected.evaluate((node) => getComputedStyle(node).backgroundColor);
  expect(painted).toBe(expected);

  // The row area opts out of the native highlight, so Ctrl+A marks rows only.
  const userSelect = await rows.first().evaluate((node) => getComputedStyle(node).userSelect);
  expect(userSelect).toBe('none');
  await page.keyboard.press('Control+a');
  expect(await page.evaluate(() => window.getSelection()?.toString() ?? '')).toBe('');
});

/**
 * The SERVER favorites list (`/favorites`) answers the same extended contract
 * (`odd/tasks/server-selection-family.md` S2.2). It used to be a wall of
 * buttons with no app-level selection at all: Ctrl+A painted nothing and there
 * was no row menu, so there was no way to act on more than the row you clicked.
 */
async function installServerFavorites(page: import('@playwright/test').Page): Promise<void> {
  await page.addInitScript(() => {
    const songs = [1, 2, 3, 4, 5].map((n) => ({
      id: `f${n}`,
      title: `Fav ${n}`,
      artist: 'Ado',
      album: 'Best',
      duration: 120,
    }));
    const w = window as unknown as Record<string, unknown> & {
      __invoked?: Array<[string, unknown]>;
      __TAURI_INTERNALS__: { invoke: (cmd: string, args?: unknown) => Promise<unknown> };
    };
    w.__invoked = [];
    const inner = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: unknown) => {
      w.__invoked?.push([cmd, args]);
      if (cmd === 'get_starred') {
        return songs;
      }
      if (cmd === 'star_song' && (args as { id?: string } | undefined)?.id === 'f3') {
        throw new Error('star_failed_f3');
      }
      if (cmd === 'get_playlists') {
        return [{ id: 'pl-1', name: 'Coins', song_count: 0, duration: 0 }];
      }
      return inner(cmd, args);
    };
  });
}

const favRows = (page: import('@playwright/test').Page) =>
  page.locator('.favs .rows > .row');

const favSelectedTitles = (page: import('@playwright/test').Page) =>
  page.locator('.favs .rows > .row.selected .name').allInnerTexts();

async function openFavorites(page: import('@playwright/test').Page): Promise<void> {
  await installServerFavorites(page);
  await page.goto('/favorites');
  await expect(favRows(page).first()).toBeVisible();
}

/** S2: Ctrl+A marks the favorites list the page shows, and the menu acts on it. */
test('ctrl+A marks the server favorites list', async ({ page }) => {
  await openFavorites(page);
  expect(await favRows(page).locator('.name').allInnerTexts()).toEqual([
    'Fav 1', 'Fav 2', 'Fav 3', 'Fav 4', 'Fav 5',
  ]);

  await page.keyboard.press('Control+a');
  await expect(page.locator('.favs .rows > .row.selected')).toHaveCount(5);
  // Ctrl+A marks rows, it never paints the browser's text highlight.
  expect(await page.evaluate(() => window.getSelection()?.toString() ?? '')).toBe('');
});

/** S2: Ctrl+click toggles one row and moves the anchor there. */
test('ctrl+click toggles a server favorite row', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await settles(() => favSelectedTitles(page)).toEqual(['Fav 1', 'Fav 3']);

  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await settles(() => favSelectedTitles(page)).toEqual(['Fav 1']);
});

/** S2: a Shift range runs over the visible order of the list. */
test('shift range follows the visible favorites order', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await rows.nth(0).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(1).click({ modifiers: ['Shift'], delay: 120 });
  await settles(() => favSelectedTitles(page)).toEqual(['Fav 2', 'Fav 3', 'Fav 4']);
});

/** S3: right click keeps the selection when the row belongs to it, replaces it
    when it does not, and opens the menu over the selection. */
test('right click keeps and builds the server favorites selection', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await rows.nth(1).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(1).click({ button: 'right' });
  await settles(() => favSelectedTitles(page)).toEqual(['Fav 2', 'Fav 4']);
  await expect(page.locator('.ctx-menu')).toBeVisible();

  await page.keyboard.press('Escape');
  await rows.nth(4).click({ button: 'right' });
  await settles(() => favSelectedTitles(page)).toEqual(['Fav 5']);
});

/** S2: Escape clears the selection and stays on the view. */
test('escape clears the server favorites selection', async ({ page }) => {
  await openFavorites(page);
  await page.keyboard.press('Control+a');
  await expect(page.locator('.favs .rows > .row.selected')).toHaveCount(5);

  await page.keyboard.press('Escape');
  await expect(page.locator('.favs .rows > .row.selected')).toHaveCount(0);
  expect(new URL(page.url()).pathname).toBe('/favorites');
});

/** S4: the row menu acts on the whole selection, in the order the list shows. */
test('the favorites menu plays and queues the whole selection', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await page.keyboard.press('Control+a');
  await rows.nth(0).click({ button: 'right' });
  await menuItem(page, 'Reproducir').click();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('f1');
  await expectQueueSize(page, 5);
  await settles(async () => (await queueTitles(page)).slice(0, 3)).toEqual(['Fav 2', 'Fav 3', 'Fav 4']);

  await rows.nth(1).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(3).click({ button: 'right' });
  await menuItem(page, 'Agregar a la cola').click();

  await expectQueueSize(page, 7);
  // Up-next starts after the playing Fav 1: the two queued rows land last.
  await settles(async () => (await queueTitles(page)).slice(4, 6)).toEqual(['Fav 2', 'Fav 4']);
});

/** PRESERVE: one clicked row is what the list did before it carried a
    selection: the whole ★ list is the queue and playback starts at that row. */
test('one favorites row keeps the whole-list play path', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await rows.nth(2).click();
  await rows.nth(2).click({ button: 'right' });
  await menuItem(page, 'Reproducir').click();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('f3');
  await expectQueueSize(page, 5);
  await settles(async () => (await queueTitles(page)).slice(0, 2)).toEqual(['Fav 4', 'Fav 5']);
});

/** S4: the row menu also unstars what it acts on — the selection leaves the
    ★ list, and the backend is told once per song (starred: false). */
test('the favorites menu removes the selection from favorites', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await rows.nth(0).click();
  await rows.nth(1).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(0).click({ button: 'right' });
  await menuItem(page, 'Sacar de favoritos').click();

  const calls = await serverInvoked(page);
  const unstarred = calls.filter(([cmd]) => cmd === 'star_song');
  expect(unstarred).toEqual([
    ['star_song', { id: 'f1', starred: false }],
    ['star_song', { id: 'f2', starred: false }],
  ]);
  expect(await page.locator('.favs .rows > .row').allInnerTexts()).toEqual([
    'Fav 3\nAdo\n2:00',
    'Fav 4\nAdo\n2:00',
    'Fav 5\nAdo\n2:00',
  ]);
  await expect(page.locator('.favs .rows > .row.selected')).toHaveCount(0);
});

/** R3-001: a partial unstar failure keeps the UI honest — the rows the
    backend did confirm leave the list, the failed one stays (marked) and
    the error is surfaced instead of silently diverging. */
test('a partial remove-from-favorites failure keeps the confirmed rows', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(0).click({ button: 'right' });
  await menuItem(page, 'Sacar de favoritos').click();

  // f1 left (the backend confirmed it); f3 stays and keeps its mark.
  expect(await page.locator('.favs .rows > .row').allInnerTexts()).toEqual([
    'Fav 2\nAdo\n2:00',
    'Fav 3\nAdo\n2:00',
    'Fav 4\nAdo\n2:00',
    'Fav 5\nAdo\n2:00',
  ]);
  await expect(page.locator('.favs .rows > .row.selected')).toHaveCount(1);
  await expect(page.locator('.favs .problem')).toContainText('star_failed_f3');
});

/** PRESERVE: the row's old play gesture survives as the double click the rest
    of the app already uses (a plain click is the selection now). */
test('double clicking a favorite row still plays from there', async ({ page }) => {
  await openFavorites(page);
  const rows = favRows(page);

  await rows.nth(1).dblclick();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('f2');
  await expectQueueSize(page, 5);
  // The double click also leaves that row marked, like every other track list.
  await settles(() => favSelectedTitles(page)).toEqual(['Fav 2']);
});

/**
 * The SERVER library's search results (`/library?q=…`) answer the same contract
 * (`odd/tasks/server-selection-family.md` S2.3): its song rows used to be inert
 * labels — no selection, no row menu — so nothing could be played or queued
 * from them at all.
 */
async function installServerSearch(page: import('@playwright/test').Page): Promise<void> {
  await page.addInitScript(() => {
    const songs = [1, 2, 3, 4].map((n) => ({
      id: `q${n}`,
      title: `Find ${n}`,
      artist: 'Ado',
      album: 'Best',
      duration: 100,
    }));
    const w = window as unknown as Record<string, unknown> & {
      __invoked?: Array<[string, unknown]>;
      __TAURI_INTERNALS__: { invoke: (cmd: string, args?: unknown) => Promise<unknown> };
    };
    w.__invoked = [];
    const inner = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: unknown) => {
      w.__invoked?.push([cmd, args]);
      if (cmd === 'search3') {
        return {
          artist: [{ id: 'ar1', name: 'Ado' }],
          album: [{ id: 'al1', title: 'Best', artist: 'Ado' }],
          song: songs,
        };
      }
      if (cmd === 'get_artists') {
        return [];
      }
      if (cmd === 'list_server_albums') {
        return [];
      }
      if (cmd === 'get_music_folders') {
        return [];
      }
      return inner(cmd, args);
    };
  });
}

/** Song rows of the results (the artist and album rows are navigation, not songs). */
const searchSongRows = (page: import('@playwright/test').Page) =>
  page.locator('.library .results > .row.song');

const searchSelectedTitles = (page: import('@playwright/test').Page) =>
  page.locator('.library .results > .row.song.selected .name').allInnerTexts();

async function openServerSearch(page: import('@playwright/test').Page): Promise<void> {
  await installServerSearch(page);
  await page.goto('/library?q=ado');
  // The results section is up; the song rows' own markup is what the pins test.
  await expect(page.locator('.library .results > .row').first()).toBeVisible();
}

/** S2: Ctrl+A marks the song rows the results show — the artist and album rows
    are navigation targets and carry no selection. */
test('ctrl+A marks the server search song rows only', async ({ page }) => {
  await openServerSearch(page);
  expect(await searchSongRows(page).locator('.name').allInnerTexts()).toEqual([
    'Find 1', 'Find 2', 'Find 3', 'Find 4',
  ]);

  await page.keyboard.press('Control+a');
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(4);
  await expect(page.locator('.library .results > .row.selected')).toHaveCount(4);
  expect(await page.evaluate(() => window.getSelection()?.toString() ?? '')).toBe('');
});

/** S2: Ctrl+click toggles one song row and moves the anchor there. */
test('ctrl+click toggles a server search song row', async ({ page }) => {
  await openServerSearch(page);
  const rows = searchSongRows(page);

  await rows.nth(0).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await settles(() => searchSelectedTitles(page)).toEqual(['Find 1', 'Find 3']);

  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await settles(() => searchSelectedTitles(page)).toEqual(['Find 1']);
});

/** S2: a Shift range runs over the visible order of the results. */
test('shift range follows the visible search order', async ({ page }) => {
  await openServerSearch(page);
  const rows = searchSongRows(page);

  await rows.nth(0).click();
  await rows.nth(3).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(1).click({ modifiers: ['Shift'], delay: 120 });
  await settles(() => searchSelectedTitles(page)).toEqual(['Find 2', 'Find 3', 'Find 4']);
});

/** S3: right click keeps the selection when the row belongs to it, replaces it
    when it does not, and opens the menu over the selection. */
test('right click keeps and builds the server search selection', async ({ page }) => {
  await openServerSearch(page);
  const rows = searchSongRows(page);

  await rows.nth(1).click();
  await rows.nth(2).click({ modifiers: ['Control'], delay: 120 });
  await rows.nth(1).click({ button: 'right' });
  await settles(() => searchSelectedTitles(page)).toEqual(['Find 2', 'Find 3']);
  await expect(page.locator('.ctx-menu')).toBeVisible();

  await page.keyboard.press('Escape');
  await rows.nth(3).click({ button: 'right' });
  await settles(() => searchSelectedTitles(page)).toEqual(['Find 4']);
});

/** S2: Escape clears the selection; the results stay on screen. */
test('escape clears the server search selection', async ({ page }) => {
  await openServerSearch(page);
  await page.keyboard.press('Control+a');
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(4);

  await page.keyboard.press('Escape');
  await expect(page.locator('.library .results > .row.song.selected')).toHaveCount(0);
  expect(new URL(page.url()).pathname).toBe('/library');
});

/** S4: the row menu acts on the whole selection, in the order shown. */
test('the search menu plays and queues the whole selection', async ({ page }) => {
  await openServerSearch(page);

  await page.keyboard.press('Control+a');
  await searchSongRows(page).first().click({ button: 'right' });
  await menuItem(page, 'Reproducir').click();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('q1');
  await expectQueueSize(page, 4);
  await settles(async () => (await queueTitles(page)).slice(0, 2)).toEqual(['Find 2', 'Find 3']);

  await searchSongRows(page).nth(2).click();
  await searchSongRows(page).nth(3).click({ modifiers: ['Control'], delay: 120 });
  await searchSongRows(page).nth(3).click({ button: 'right' });
  await menuItem(page, 'Agregar a la cola').click();

  await expectQueueSize(page, 6);
  await settles(async () => (await queueTitles(page)).slice(3, 5)).toEqual(['Find 3', 'Find 4']);
});

/** PRESERVE: the artist and album rows of the results are navigation, exactly
    as before; the selection never swallowed them. */
test('the artist and album search rows still navigate', async ({ page }) => {
  await openServerSearch(page);

  await page.locator('.library .results > .row', { hasText: 'Best' }).first().click();
  await page.waitForURL(/\/album\/al1/);
  expect(new URL(page.url()).pathname).toBe('/album/al1');
});

/** The search rows' play gesture is the app's usual double click: the results
    are the queue and playback starts at that row. */
test('double clicking a search song row plays from there', async ({ page }) => {
  await openServerSearch(page);

  await searchSongRows(page).nth(1).dblclick();

  const calls = await serverInvoked(page);
  const played = calls.filter(([cmd]) => cmd === 'play_song');
  expect(played).toHaveLength(1);
  expect(played[0]?.[1]?.['songId']).toBe('q2');
  await expectQueueSize(page, 4);
  await settles(async () => (await queueTitles(page)).slice(0, 2)).toEqual(['Find 3', 'Find 4']);
  await settles(() => searchSelectedTitles(page)).toEqual(['Find 2']);
});
