import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = [
  { path: '/m/0.flac', title: 'READY STEADY GO', artist: "L'Arc~en~Ciel", album_artist: 'Aniplex', album: 'Fullmetal Alchemist The Best', duration: 218, year: 2012, genre: 'Anime Soundtrack', track: 3, disc: 1, track_total: 11, disc_total: 2 },
  { path: '/m/1.flac', title: 'Rain', artist: 'SID', album_artist: 'Aniplex', album: 'Fullmetal Alchemist The Best', duration: 253, year: 2012, genre: 'Anime Soundtrack', track: 14, disc: 2, track_total: 13, disc_total: 2 },
];

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 471 };
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, TRACKS);
});

/**
 * The dialog used `transform: translate(-50%, -50%)` to center itself while
 * `dialog-in` animates `transform` — during the animation the centering was
 * overridden and the dialog showed up at the bottom right, then jumped.
 */
test('the tag editor is centered from the first frame', async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr').first().waitFor();

  // Slow the entry animation so the first frame is measurable.
  await page.evaluate(() => document.documentElement.style.setProperty('--dur-med', '3s'));

  await page.locator('.grid tbody tr').first().click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  // boundingBox waits for the element and for a stable position, so a dialog
  // that is still off-centre mid-animation is caught here.
  const box = await page.locator('.tag-editor').boundingBox();
  const viewport = page.viewportSize();
  expect(box).not.toBeNull();
  expect(box?.width ?? 0).toBeGreaterThan(200);

  const centerX = (box?.x ?? 0) + (box?.width ?? 0) / 2;
  const centerY = (box?.y ?? 0) + (box?.height ?? 0) / 2;
  expect(Math.abs(centerX - (viewport?.width ?? 0) / 2)).toBeLessThan(40);
  expect(Math.abs(centerY - (viewport?.height ?? 0) / 2)).toBeLessThan(40);
});

/**
 * Lyrics are the one MusicBee tab this app will never fill: the user's decision
 * is a `.lrc` sidecar next to the file plus a read-only USLT tag, never lyrics
 * written into the tag. A tab that says "Coming soon" promises work nobody is
 * going to do, so it is gone and the remaining five are the real offer.
 */
test('the editor offers the five remaining tabs and no lyrics tab', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr').first().click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const tabs = page.locator('.tag-editor .te-tabs button');
  await expect(tabs).toHaveCount(5);
  await expect(tabs).toHaveText(['Propiedades', 'Etiquetas', 'Orden', 'Portada', 'Ajustes']);
});

/**
 * Portada: the artwork tab is a real surface now — it shows the cover the file
 * carries, offers the online lookup and the file picker, and writes/removes the
 * picture for one track or the whole album. The double answers `local_cover`
 * with null, so the tab must say "no embedded cover" instead of painting a
 * blank box, and the write actions must stay disabled until a picture exists.
 */
test('the artwork tab shows the cover state and the cover actions', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr').first().waitFor();
  await page.locator('.grid tbody tr').first().click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  // An unsaved edit must survive the tab switch: the fields stay bound to the
  // same signals, so it is the same value when the tab comes back.
  await dialog.locator('input[name="edit-title"]').fill('Editado');

  // A short timeout: the tab used to be a disabled "Coming soon" button.
  await dialog.locator('.te-tabs button', { hasText: 'Portada' }).click({ timeout: 3000 });

  const panel = dialog.locator('.te-artwork');
  await expect(panel).toBeVisible();
  await expect(panel.locator('.te-cover-preview')).toContainText('Sin carátula embebida');

  for (const act of [
    'cover-fetch',
    'cover-pick',
    'cover-write-track',
    'cover-write-album',
    'cover-remove-track',
    'cover-remove-album',
  ]) {
    await expect(panel.locator(`[data-act="${act}"]`)).toBeVisible();
  }
  // Nothing chosen yet: writing would be a no-op, so it is not offered.
  await expect(panel.locator('[data-act="cover-write-track"]')).toBeDisabled();
  await expect(panel.locator('[data-act="cover-write-album"]')).toBeDisabled();

  await dialog.locator('.te-tabs button', { hasText: 'Propiedades' }).click();
  await expect(dialog.locator('input[name="edit-title"]')).toHaveValue('Editado');
});

test('the dialog reads and writes the MusicBee field set', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  // The list is sorted by title, so pick the row explicitly.
  const row = page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' });
  await row.click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  await expect(dialog.locator('input[name="edit-track-total"]')).toHaveValue('11');
  await expect(dialog.locator('input[name="edit-disc-total"]')).toHaveValue('2');
  await expect(dialog.locator('.te-step')).toContainText('2 / 2');

  // ← walks the visible list without closing the dialog.
  await dialog.locator('.te-step button').first().click();
  await expect(dialog.locator('input[name="edit-title"]')).toHaveValue('Rain');
  await expect(dialog.locator('.te-step')).toContainText('1 / 2');
});

/**
 * Removing the artwork of a whole album must reach the album cards.
 *
 * The cards paint whatever `CoverStore` holds. The removal used to call
 * `remember(album, null)`, which is a no-op (`remember` returns early on a null
 * answer), so the key stayed answered and the cards kept painting a picture the
 * files no longer had until the view was torn down. The album scope now forgets
 * the album — the store invalidates and the card asks the backend again on the
 * next render. The single-track case is the control: one file of an album says
 * nothing about the others, so its answer stays and the card keeps painting.
 */
test('removing the album artwork stops the album card painting it', async ({ page }) => {
  const ART = 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
  await page.addInitScript((art) => {
    const w = window as unknown as Record<string, unknown>;
    const tracks = [
      { path: '/m/0.flac', title: 'READY STEADY GO', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal Alchemist The Best', duration: 218, year: 2012, track: 1 },
      { path: '/m/1.flac', title: 'Rain', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Fullmetal Alchemist The Best', duration: 253, year: 2012, track: 2 },
      { path: '/m/2.flac', title: 'Solo Track', artist: 'Aniplex', album_artist: 'Aniplex', album: 'Solo Album', duration: 120, year: 2015, track: 1 },
    ];
    // Per-file artwork, like the backend: a removal changes those files only.
    const withArt = new Set(tracks.map((track) => track.path));
    const thumbs: string[] = [];
    w['__coverThumbs'] = thumbs;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 591 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_cover') {
          const path = String(args?.['path']);
          if (args?.['size']) thumbs.push(path);
          return withArt.has(path) ? art : null;
        }
        if (cmd === 'remove_covers') {
          const paths = (args?.['paths'] as string[]) ?? [];
          for (const path of paths) withArt.delete(path);
          return { written: paths.length, skipped: 0, failed: [] };
        }
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, ART);

  // The covers display paints an album card per album, so the artwork of both
  // albums is on screen (and in the store) before anything is removed.
  await page.goto('/local?view=albumTracks&display=covers');
  const albumCard = page.locator('.cover-card', { hasText: 'Fullmetal Alchemist The Best' });
  const soloCard = page.locator('.cover-card', { hasText: 'Solo Album' });
  await expect(albumCard.locator('img')).toHaveCount(1);
  await expect(soloCard.locator('img')).toHaveCount(1);

  // Album scope: both files of the album lose the picture.
  await page.locator('.view-toggle [data-view="list"]').click();
  await page.locator('.grid tbody tr').first().waitFor();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();
  const dialog = page.locator('.tag-editor');
  await dialog.locator('.te-tabs button', { hasText: 'Portada' }).click();
  // The file's own picture is what the tab acts on.
  await expect(dialog.locator('.te-cover-preview img')).toHaveCount(1);

  page.once('dialog', (confirm) => confirm.accept());
  await dialog.locator('[data-act="cover-remove-album"]').click();
  await expect(dialog.locator('.te-cover-note')).toContainText('2 sin carátula');
  await expect(dialog.locator('.te-cover-preview')).toContainText('Sin carátula embebida');
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Cerrar' }).click();
  await expect(dialog).toHaveCount(0);

  // Track scope: the album's one file loses the picture, but a single file
  // proves nothing about the album, so the store keeps its answer.
  await page.locator('.grid tbody tr', { hasText: 'Solo Track' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();
  await dialog.locator('.te-tabs button', { hasText: 'Portada' }).click();
  page.once('dialog', (confirm) => confirm.accept());
  await dialog.locator('[data-act="cover-remove-track"]').click();
  await expect(dialog.locator('.te-cover-note')).toContainText('1 sin carátula');
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Cerrar' }).click();
  await expect(dialog).toHaveCount(0);

  await page.locator('.view-toggle [data-view="albumTracks"]').click();
  await expect(albumCard).toBeVisible();

  // The album that lost its artwork: the card is back to the placeholder and
  // the backend was asked again for that file (the store did not answer from
  // the dropped entry).
  await expect(albumCard.locator('img')).toHaveCount(0);
  const thumbs = async () =>
    page.evaluate(() => (window as unknown as Record<string, unknown>)['__coverThumbs'] as string[]);
  const albumThumb = (await thumbs()).find((path) => path !== '/m/2.flac');
  expect(albumThumb).toBeTruthy();
  await expect
    .poll(async () => (await thumbs()).filter((path) => path === albumThumb).length)
    .toBe(2);

  // The single-track removal: the card still paints what the store holds.
  await expect(soloCard.locator('img')).toHaveCount(1);
});

/** What `local_sort_tags` answers per path, and the answers held back. */
interface SortAnswers {
  /** Absent path = the file carries no sort override. */
  byPath?: Record<string, { title?: string; artist?: string; album?: string }>;
  /** Paths whose answer waits for the test to release it. */
  held?: string[];
}

/** Records the tag patches the dialog sends, for the custom-tag cases below. */
async function recordTagEdits(
  page: import('@playwright/test').Page,
  tracks: unknown[],
  tagItems: { name: string; value: string }[] = [],
  sorts: SortAnswers = {},
) {
  await page.addInitScript(({ rows, items, answers }) => {
    const w = window as unknown as Record<string, unknown>;
    const sent: Record<string, unknown>[] = [];
    w['__tagEdits'] = sent;
    // One resolver per held answer, so the test decides when the read lands.
    const waiters: (() => void)[] = [];
    w['__sortWaiters'] = waiters;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return rows;
        if (cmd === 'library_stats') return { files: rows.length, bytes: 1, duration_secs: 471 };
        if (cmd === 'get_local_ratings') return {};
        if (cmd === 'local_tag_items') return items;
        if (cmd === 'local_sort_tags') {
          const path = String(args?.['path']);
          if ((answers.held ?? []).includes(path)) {
            await new Promise<void>((resolve) => waiters.push(resolve));
          }
          return answers.byPath?.[path] ?? {};
        }
        if (cmd === 'edit_local_track') {
          sent.push(args ?? {});
          return null;
        }
        if (cmd === 'edit_local_tracks') {
          sent.push(args ?? {});
          return [rows.length, []];
        }
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
  }, { rows: tracks, items: tagItems, answers: sorts });
}

const sentEdits = (page: import('@playwright/test').Page) =>
  page.evaluate(() => (window as unknown as Record<string, unknown>)['__tagEdits'] as Record<string, unknown>[]);

/**
 * Ajustes decides which fields the dialog shows, and hiding one must also stop
 * it reaching the command: an absent argument means "leave this tag alone"
 * (`TagPatch` is `Option<_>` per field), so sending it would be a write the
 * user never saw. `comments` is hidden in this test and must be missing from
 * the recorded `edit_local_track` args while the visible fields still go.
 */
test('a field hidden in Ajustes is not shown and is not sent', async ({ page }) => {
  await recordTagEdits(page, TRACKS);
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  // Default: the whole MusicBee field set is there, comments included.
  await expect(dialog.locator('textarea[name="edit-comments"]')).toHaveCount(1);

  // An unsaved edit must survive the tab switch, like the artwork tab.
  await dialog.locator('input[name="edit-title"]').fill('Editado');

  await dialog.locator('.te-tabs button', { hasText: 'Ajustes' }).click({ timeout: 3000 });
  const settings = dialog.locator('.te-settings');
  await expect(settings.locator('input[data-field]')).toHaveCount(15);
  await settings.locator('input[data-field="comments"]').uncheck();

  await dialog.locator('.te-tabs button', { hasText: 'Propiedades' }).click();
  await expect(dialog.locator('textarea[name="edit-comments"]')).toHaveCount(0);
  await expect(dialog.locator('input[name="edit-title"]')).toHaveValue('Editado');

  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const edits = await sentEdits(page);
  expect(edits).toHaveLength(1);
  expect(edits[0]).not.toHaveProperty('comments');
  // Not even as a clear: the box of a hidden field cannot be the user emptying
  // it, so it never reaches the clear list either (T5b + S6).
  expect(edits[0]['clear']).not.toContain('comments');
  // The fields that are still on screen keep being written.
  expect(edits[0]['path']).toBe('/m/0.flac');
  expect(edits[0]['title']).toBe('Editado');
  expect(edits[0]).toHaveProperty('genre');
});

/**
 * The choice is a preference, not dialog state: it survives closing and
 * reopening the dialog, and "Mostrar todos" is the way back.
 */
test('the hidden field set persists and show all restores it', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  await dialog.locator('.te-tabs button', { hasText: 'Ajustes' }).click({ timeout: 3000 });
  await dialog.locator('.te-settings input[data-field="comments"]').uncheck();
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Cerrar' }).click();
  await expect(dialog).toHaveCount(0);

  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();
  await expect(dialog.locator('textarea[name="edit-comments"]')).toHaveCount(0);

  await dialog.locator('.te-tabs button', { hasText: 'Ajustes' }).click();
  await dialog.locator('.te-settings', { hasText: 'Mostrar todos' }).locator('button').click();
  await dialog.locator('.te-tabs button', { hasText: 'Propiedades' }).click();
  await expect(dialog.locator('textarea[name="edit-comments"]')).toHaveCount(1);
});

/**
 * Etiquetas: the file's own tag items, the ones the fifteen fixed fields do
 * not own. The tab lists what `local_tag_items` answers, lets the user change
 * a value and add a pair, and the save must send the whole list as `custom`
 * while the fixed fields keep going with their own values (adding a custom tag
 * is not a reason to drop the title the dialog is showing).
 */
test('the tags tab lists, edits and saves the file custom items', async ({ page }) => {
  await recordTagEdits(page, TRACKS, [{ name: 'MOOD', value: 'Calm' }]);
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  // The tab used to be a disabled "Coming soon" button.
  await dialog.locator('.te-tabs button', { hasText: 'Etiquetas' }).click({ timeout: 3000 });

  const panel = dialog.locator('.te-tags');
  await expect(panel).toBeVisible();
  // What the file has, with its name shown as text (renaming is a delete plus
  // an add) and its value editable.
  await expect(panel.locator('.te-item-name')).toHaveText(['MOOD']);
  await expect(panel.locator('input[name="tag-value-0"]')).toHaveValue('Calm');
  await panel.locator('input[name="tag-value-0"]').fill('Tranquilo');

  // A new pair: name and value typed, then saved with the rest.
  await panel.locator('[data-act="tag-add"]').click();
  await panel.locator('input[name="tag-name-1"]').fill('MY_RATING');
  await panel.locator('input[name="tag-value-1"]').fill('5');

  // An unsaved edit must survive a tab switch, like the other tabs.
  await dialog.locator('.te-tabs button', { hasText: 'Propiedades' }).click();
  await dialog.locator('.te-tabs button', { hasText: 'Etiquetas' }).click();
  await expect(panel.locator('input[name="tag-value-1"]')).toHaveValue('5');

  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const edits = await sentEdits(page);
  expect(edits).toHaveLength(1);
  expect(edits[0]['custom']).toEqual([
    { name: 'MOOD', value: 'Tranquilo' },
    { name: 'MY_RATING', value: '5' },
  ]);
  // Nothing was removed, so the removal list is not sent at all.
  expect(edits[0]).not.toHaveProperty('customRemove');
  // The fixed fields still go with the values the dialog showed.
  expect(edits[0]['title']).toBe('READY STEADY GO');
  expect(edits[0]['album']).toBe('Fullmetal Alchemist The Best');

  // Deleting is the other half: the removal list carries the name and, with no
  // row left to write, the set list is not sent at all.
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();
  await dialog.locator('.te-tabs button', { hasText: 'Etiquetas' }).click();
  await expect(panel.locator('input[name="tag-value-0"]')).toHaveValue('Calm');
  await panel.locator('[data-act="tag-remove-0"]').click();
  await expect(panel.locator('.te-item-name')).toHaveCount(0);
  await expect(panel.locator('.te-item-empty')).toBeVisible();
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const second = (await sentEdits(page))[1];
  expect(second['customRemove']).toEqual(['MOOD']);
  expect(second).not.toHaveProperty('custom');
});

/**
 * Clearing a field was a silent no-op: the dialog sent `null` for an emptied
 * field, and over IPC `null` and "absent" both arrive as `None`, which the
 * engine reads as "leave this tag alone". The dialog now names the emptied
 * fields in `clear` and omits their value, so the engine can tell "clear this
 * tag" from "do not touch it" — and a field that kept its value is still sent
 * as a value, not as a clear.
 */
test('emptying a field clears that tag instead of leaving it alone', async ({ page }) => {
  // The sello is what the user empties; `publisher` is prefilled from the file.
  await recordTagEdits(page, [
    { ...TRACKS[0], publisher: 'Sello Original' },
    TRACKS[1],
  ]);
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  await expect(dialog.locator('input[name="edit-publisher"]')).toHaveValue('Sello Original');
  await dialog.locator('input[name="edit-publisher"]').fill('');
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const edits = await sentEdits(page);
  expect(edits).toHaveLength(1);
  // The emptied field is a clear, never a value.
  expect(edits[0]['clear']).toContain('publisher');
  expect(edits[0]).not.toHaveProperty('publisher');
  // Every other field the dialog showed empty is cleared by name as well, and
  // none of them is sent as a value.
  expect(edits[0]['clear']).toEqual(['grouping', 'publisher', 'composer', 'conductor', 'comments']);
  for (const empty of ['grouping', 'composer', 'conductor', 'comments']) {
    expect(edits[0]).not.toHaveProperty(empty);
  }
  // The fields that kept their value are still sent as values (the control).
  expect(edits[0]['path']).toBe('/m/0.flac');
  expect(edits[0]['title']).toBe('READY STEADY GO');
  expect(edits[0]['artist']).toBe("L'Arc~en~Ciel");
  expect(edits[0]['genre']).toBe('Anime Soundtrack');
  expect(edits[0]['year']).toBe(2012);
  expect(edits[0]['track']).toBe(3);
  expect(edits[0]['trackTotal']).toBe(11);
  expect(edits[0]['disc']).toBe(1);
  expect(edits[0]['discTotal']).toBe(2);
});

/**
 * Preserve: bulk editing has no per-file prefill, so an empty box there is the
 * only way to say "do not change this field". It writes what was filled and
 * never sends a clear list — the alternative would wipe every tag nobody typed
 * on every selected file.
 */
test('bulk edit writes the filled fields and never clears the empty ones', async ({ page }) => {
  await recordTagEdits(page, TRACKS);
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  const rows = page.locator('.grid tbody tr');
  await rows.first().waitFor();

  await rows.nth(0).click({ modifiers: ['Control'] });
  await rows.nth(1).click({ modifiers: ['Control'] });
  await expect(page.locator('.bulk-bar')).toContainText('2 selected');
  await page.locator('.bulk-bar button', { hasText: 'Bulk edit tags' }).click();

  const dialog = page.locator('.tag-editor');
  await dialog.locator('input[name="edit-album"]').fill('Unified Album');
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const edits = await sentEdits(page);
  expect(edits).toHaveLength(1);
  expect([...(edits[0]['paths'] as string[])].sort()).toEqual(['/m/0.flac', '/m/1.flac']);
  expect(edits[0]['album']).toBe('Unified Album');
  // The boxes nobody filled are absent from the payload — not null, and above
  // all not cleared.
  expect(edits[0]).not.toHaveProperty('clear');
  expect(edits[0]).not.toHaveProperty('publisher');
  expect(edits[0]).not.toHaveProperty('title');
});

/**
 * Orden (S8): the sort values go into the file's own sort tags, so the library
 * orders by what the user asked instead of by the visible value. The tab used
 * to be a disabled "Coming soon" button and now saves through the same patch
 * as every other tab.
 *
 * The boxes start empty: the dialog has no per-file read of the sort tags, so a
 * box nobody typed in is never sent — silence cannot wipe an override the tab
 * cannot show. Deleting what was typed is how the override goes away, and that
 * is a `clear` name like any other emptied field.
 */
test('the sorting tab saves the sort values and clears them by name', async ({ page }) => {
  await recordTagEdits(page, TRACKS);
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  // A short timeout: the tab was a disabled "Coming soon" button.
  await dialog.locator('.te-tabs button', { hasText: 'Orden' }).click({ timeout: 3000 });

  const panel = dialog.locator('.te-sorting');
  await expect(panel).toBeVisible();
  await panel.locator('input[name="edit-artist-sort"]').fill('LArc en Ciel');

  // An unsaved edit must survive the tab switch, like every other tab shows.
  await dialog.locator('.te-tabs button', { hasText: 'Propiedades' }).click();
  await dialog.locator('.te-tabs button', { hasText: 'Orden' }).click();
  await expect(panel.locator('input[name="edit-artist-sort"]')).toHaveValue('LArc en Ciel');

  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const first = (await sentEdits(page))[0];
  expect(first['artistSort']).toBe('LArc en Ciel');
  // Nobody typed in the other two: they are not sent, so they cannot clear a
  // sort tag the tab never showed.
  expect(first).not.toHaveProperty('titleSort');
  expect(first).not.toHaveProperty('albumSort');
  expect(first['clear']).not.toContain('artistSort');

  // Emptying the box removes the tag: the name arrives in `clear` and no value
  // key is sent at all (over IPC `null` and absent both mean "leave alone").
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();
  await dialog.locator('.te-tabs button', { hasText: 'Orden' }).click();
  const box = dialog.locator('input[name="edit-artist-sort"]');
  await box.fill('Temporal');
  await box.fill('');
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const second = (await sentEdits(page))[1];
  expect(second['clear']).toContain('artistSort');
  expect(second).not.toHaveProperty('artistSort');
});

/**
 * Orden prefills: the tab now shows the override the file already carries.
 *
 * Opening the tab on a file with a `TITLESORT` used to show an empty box, so a
 * value written earlier was invisible and the only way to remove it was to type
 * something and erase it. The dialog reads the file's own sort tags
 * (`local_sort_tags`) and seeds the three boxes; emptying a prefilled box is the
 * user removing the override, so it goes out as a `clear` name — while a box
 * nobody touched is still left alone, prefilled or not.
 */
test('the sorting tab prefills what the file carries and clears an emptied box', async ({ page }) => {
  await recordTagEdits(page, TRACKS, [], {
    byPath: {
      '/m/0.flac': { title: 'Ready Steady Go', artist: 'LArc en Ciel', album: 'FMA Best' },
    },
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  await dialog.locator('.te-tabs button', { hasText: 'Orden' }).click({ timeout: 3000 });
  const panel = dialog.locator('.te-sorting');
  const titleSort = panel.locator('input[name="edit-title-sort"]');

  // The three values the file answers are visible, prefilled and untouched.
  await expect(titleSort).toHaveValue('Ready Steady Go');
  await expect(panel.locator('input[name="edit-artist-sort"]')).toHaveValue('LArc en Ciel');
  await expect(panel.locator('input[name="edit-album-sort"]')).toHaveValue('FMA Best');

  // Emptying the visible override is how it goes away; the box then falls back
  // to the value it would sort by (the placeholder).
  await titleSort.fill('');
  await expect(titleSort).toHaveAttribute('placeholder', 'READY STEADY GO');
  await dialog.locator('.te-foot .te-actions button', { hasText: 'Guardar' }).click();
  await expect(dialog).toHaveCount(0);

  const first = (await sentEdits(page))[0];
  expect(first['clear']).toContain('titleSort');
  expect(first).not.toHaveProperty('titleSort');
  // The two boxes the user never typed into keep their file values: prefilled
  // is not touched, so silence still means "leave this tag alone".
  expect(first).not.toHaveProperty('artistSort');
  expect(first).not.toHaveProperty('albumSort');
  expect(first['clear']).not.toContain('artistSort');
  expect(first['clear']).not.toContain('albumSort');
});

/**
 * A prefilled box that lands late must not paint on the track the dialog moved
 * to: the Orden read is guarded like the artwork tab's (`local_cover`). The
 * answer for the first track is held until the dialog is showing the other one,
 * and the visible box keeps the other track's value.
 */
test('a late sort answer does not paint on the track the dialog moved to', async ({ page }) => {
  await recordTagEdits(page, TRACKS, [], {
    byPath: {
      '/m/0.flac': { title: 'Sort of READY' },
      '/m/1.flac': { title: 'Sort of Rain' },
    },
    held: ['/m/0.flac'],
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.grid tbody tr', { hasText: 'READY STEADY GO' }).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Etiquetas|tags/i }).click();

  const dialog = page.locator('.tag-editor');
  await dialog.locator('.te-tabs button', { hasText: 'Orden' }).click({ timeout: 3000 });
  const titleSort = dialog.locator('.te-sorting input[name="edit-title-sort"]');

  // ← walks to the other track while the first answer is still held (and lands
  // on Propiedades, like any other track change).
  await dialog.locator('.te-step button').first().click();
  await dialog.locator('.te-tabs button', { hasText: 'Orden' }).click();
  await expect(titleSort).toHaveValue('Sort of Rain');

  // Release the held answer for the track the dialog left. If the guard did
  // not drop it, the box would switch to the value of the track no longer open.
  await page.evaluate(() =>
    ((window as unknown as Record<string, unknown>)['__sortWaiters'] as (() => void)[]).forEach(
      (release) => release(),
    ),
  );
  await page.waitForTimeout(300);
  await expect(titleSort).toHaveValue('Sort of Rain');
});
