import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * OPML import/export on the Podcasts tab — `odd/tasks/podcasts-opml.md` T2.
 *
 * S3 is the binding rule: an import is ADDITIVE. The OPML's feeds are appended
 * to the ones already stored, nothing is ever wiped — not even by an OPML that
 * contains no usable feed. The import answers the three numbers (added,
 * already-existing, ignored-for-no-URL) and the note says exactly those; the
 * export writes through the save dialog and names the path it landed on (S5:
 * both are explicit user actions with the file dialog, like the converter and
 * the backup).
 *
 * The IPC double mirrors the Rust contract, not its internals: it keeps the
 * feed store like `podcasts.json`, and `import_podcasts_opml` dedups by URL
 * and counts outlines without `xmlUrl` as ignored exactly like
 * `crate::podcasts::import_opml` (`src-tauri/src/podcasts.rs`). Playwright
 * cannot drive the native dialog, so the double answers
 * `plugin:dialog|open` / `plugin:dialog|save` with the path the user would
 * have picked (or `null` for cancel), the same way `e2e/context-menu.spec.ts`
 * handles the folder pickers. Every invoke is recorded in `window.__calls`,
 * so these pins read what the UI actually SENT.
 */

type Call = { cmd: string; args: Record<string, unknown> };

type Feed = { id: string; name: string; url: string };

/** One `<outline>` of the parsed fixture: `{}` without a URL is an ignored folder. */
type OpmlEntry = { title?: string; url?: string };

/** The path the open dialog resolves to (the user's picked file). */
const SOURCE = '/home/user/subscriptions.opml';
/** The path the save dialog resolves to (where the export lands). */
const DESTINATION = '/home/user/export/podcasts.opml';

/** The seeded subscriber: the import must never evict this one. */
const EXISTING: Feed = {
  id: 'feed-old',
  name: 'Old Show',
  url: 'https://feeds.example/old-show.xml',
};

/** The two-feed OPML: two real feeds plus one outline with no `xmlUrl`. */
const OPML_TWO_FEEDS: OpmlEntry[] = [
  { title: 'Science Vs', url: 'https://feeds.example/science-vs.xml' },
  { title: 'The Appendix', url: 'https://feeds.example/appendix.xml' },
  { title: 'A folder with no feed' },
];

type PodcastsInit = {
  /** The feeds `podcasts.json` stores at startup. */
  feeds: Feed[];
  /** The fake OPML files the dialogs resolve to: path -> parsed outlines. */
  files: Record<string, OpmlEntry[]>;
  /** What `plugin:dialog|open` answers: the picked path, or null (cancel). */
  picked?: string | null;
  /** What `plugin:dialog|save` answers: the destination, or null (cancel). */
  saved?: string | null;
};

async function installPodcastsIpc(page: Page, init: PodcastsInit): Promise<void> {
  // Order matters: `installPageQuery` defines `__TAURI_INTERNALS__` with a
  // setter that wraps whatever `invoke` the mock below installs.
  await installPageQuery(page);
  await page.addInitScript(
    (data: PodcastsInit) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: Call[] = [];
      w['__calls'] = calls;
      // The stored subscriptions: `list_podcast_feeds` answers THIS, and an
      // import appends to it, so the list the view reloads afterwards really
      // reflects what the import wrote.
      const feeds: Feed[] = data.feeds.map((feed) => ({ ...feed }));
      w['__TAURI_INTERNALS__'] = {
        metadata: {
          currentWindow: { label: 'main' },
          currentWebview: { label: 'main', windowLabel: 'main' },
        },
        transformCallback: () => 1,
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          calls.push({ cmd, args: args ?? {} });
          if (cmd === 'list_podcast_feeds') return feeds.map((feed) => ({ ...feed }));
          if (cmd === 'get_podcast_progress') return {};
          if (cmd === 'get_cached_episodes') return {};
          if (cmd === 'refresh_podcasts') return [];
          // The file dialogs answer like the native picker would: a resolved
          // path, or null when the user cancels.
          if (cmd === 'plugin:dialog|open') return data.picked ?? null;
          if (cmd === 'plugin:dialog|save') return data.saved ?? null;
          if (cmd === 'import_podcasts_opml') {
            // Mirrors `crate::podcasts::import_opml` (S3): additive, dedup by
            // URL, outlines without a URL counted as ignored. The camelCase
            // keys are `PodcastImportSummaryDto` (`commands/local.rs`).
            const entries = data.files[String(args?.['source'] ?? '')] ?? [];
            const known = new Set(feeds.map((feed) => feed.url));
            let added = 0;
            let skippedExisting = 0;
            let ignored = 0;
            for (const entry of entries) {
              if (!entry.url) {
                ignored += 1;
              } else if (known.has(entry.url)) {
                skippedExisting += 1;
              } else {
                known.add(entry.url);
                feeds.push({ id: `opml-${entry.url}`, name: entry.title ?? entry.url, url: entry.url });
                added += 1;
              }
            }
            return { added, skippedExisting, ignored };
          }
          if (cmd === 'export_podcasts_opml') {
            // The Rust command answers with the path it wrote (S4/S5).
            return String(args?.['destination'] ?? '');
          }
          if (cmd === 'plugin:event|listen') return 1;
          return null;
        },
      };
    },
    init,
  );
}

const callsOf = (page: Page, cmd: string) =>
  page.evaluate(
    (name) =>
      ((window as unknown as Record<string, unknown>)['__calls'] as Call[]).filter(
        (call) => call.cmd === name,
      ),
    cmd,
  );

/** The two OPML entries of the header, labelled by `podcasts.importOpml` / `podcasts.exportOpml`. */
const importButton = (page: Page) =>
  page.locator('.podcasts header button', { hasText: /Importar OPML|Import OPML/ });
const exportButton = (page: Page) =>
  page.locator('.podcasts header button', { hasText: /Exportar OPML|Export OPML/ });

/** Subscription rows only (episode rows carry `.episode`). */
const feedRows = (page: Page) => page.locator('.podcasts .row.feed');
const feedRow = (page: Page, name: string) => feedRows(page).filter({ hasText: name });
const note = (page: Page) => page.locator('.podcasts .saved-note');

/** The note of `podcasts.importResult`, with the three numbers of the summary. */
const importNote = (added: number, skipped: number, ignored: number) =>
  new RegExp(
    `^OPML: ${added} (agregados|added), ${skipped} (ya existían|already there), ` +
      `${ignored} (ignorados \\(sin URL\\)|ignored \\(no URL\\))$`,
  );

test.describe('OPML import (S3, S5)', () => {
  test('a two-feed OPML lists both feeds and the note carries the three numbers', async ({
    page,
  }) => {
    await installPodcastsIpc(page, {
      feeds: [],
      files: { [SOURCE]: OPML_TWO_FEEDS },
      picked: SOURCE,
    });
    await page.goto('/podcasts');
    await expect(feedRows(page)).toHaveCount(0);

    await importButton(page).click();

    // The command received exactly the path the open dialog resolved to.
    await expect.poll(async () => (await callsOf(page, 'import_podcasts_opml')).length).toBe(1);
    expect((await callsOf(page, 'import_podcasts_opml'))[0].args).toEqual({ source: SOURCE });

    // 2 agregados, 0 ya existían, 1 ignorado: the outline without xmlUrl is
    // reported, never guessed at.
    await expect(note(page)).toHaveText(importNote(2, 0, 1));

    // The list shows the two feeds of the OPML — and the URL-less outline
    // became no row.
    await expect(feedRows(page)).toHaveCount(2);
    await expect(feedRow(page, 'Science Vs')).toBeVisible();
    await expect(feedRow(page, 'The Appendix')).toBeVisible();
    await expect(feedRow(page, 'A folder with no feed')).toHaveCount(0);
  });

  test('the import is additive: the pre-existing feed survives it', async ({ page }) => {
    await installPodcastsIpc(page, {
      feeds: [EXISTING],
      files: { [SOURCE]: OPML_TWO_FEEDS },
      picked: SOURCE,
    });
    await page.goto('/podcasts');
    await expect(feedRows(page)).toHaveCount(1);
    await expect(feedRow(page, 'Old Show')).toBeVisible();

    await importButton(page).click();
    await expect(note(page)).toHaveText(importNote(2, 0, 1));

    // After the list refresh both the old and the new are there: an import
    // appends, it never replaces the subscription store.
    await expect(feedRows(page)).toHaveCount(3);
    await expect(feedRow(page, 'Old Show')).toBeVisible();
    await expect(feedRow(page, 'Science Vs')).toBeVisible();
    await expect(feedRow(page, 'The Appendix')).toBeVisible();
  });

  test('an OPML with no usable feeds touches nothing', async ({ page }) => {
    await installPodcastsIpc(page, {
      feeds: [EXISTING],
      files: { [SOURCE]: [] },
      picked: SOURCE,
    });
    await page.goto('/podcasts');
    await expect(feedRows(page)).toHaveCount(1);

    await importButton(page).click();

    // The zero summary is still said (S3: the three numbers, even all zero).
    await expect(note(page)).toHaveText(importNote(0, 0, 0));

    // And the list holds exactly the pre-existing feed: nothing was wiped and
    // nothing was invented.
    await expect(feedRows(page)).toHaveCount(1);
    await expect(feedRow(page, 'Old Show')).toBeVisible();
  });
});

test.describe('OPML export and cancel (S4, S5)', () => {
  test('export runs the command with the path the save dialog resolved to', async ({
    page,
  }) => {
    await installPodcastsIpc(page, {
      feeds: [EXISTING],
      files: {},
      saved: DESTINATION,
    });
    await page.goto('/podcasts');

    await exportButton(page).click();

    // The dialog was asked first, for a .opml destination named podcasts.opml.
    const saves = await callsOf(page, 'plugin:dialog|save');
    expect(saves).toHaveLength(1);
    expect((saves[0].args['options'] as Record<string, unknown>)['defaultPath']).toBe(
      'podcasts.opml',
    );

    // The command received exactly that destination — the file is written by
    // the backend to the path the user chose.
    const writes = await callsOf(page, 'export_podcasts_opml');
    expect(writes).toHaveLength(1);
    expect(writes[0].args).toEqual({ destination: DESTINATION });

    // The note names where the file landed.
    await expect(note(page)).toHaveText(
      /^OPML (escrito en|written to) \/home\/user\/export\/podcasts\.opml$/,
    );
  });

  test('cancelling either dialog is a no-op', async ({ page }) => {
    await installPodcastsIpc(page, {
      feeds: [EXISTING],
      files: { [SOURCE]: OPML_TWO_FEEDS },
      picked: null,
      saved: null,
    });
    await page.goto('/podcasts');
    await expect(feedRows(page)).toHaveCount(1);

    // Import: the dialog opened, the user canceled, no command ran, nothing
    // was said and the list stayed.
    await importButton(page).click();
    await expect.poll(async () => (await callsOf(page, 'plugin:dialog|open')).length).toBe(1);
    await page.waitForTimeout(150);
    expect(await callsOf(page, 'import_podcasts_opml')).toHaveLength(0);
    await expect(note(page)).toHaveCount(0);
    await expect(page.locator('.podcasts .problem')).toHaveCount(0);
    await expect(feedRows(page)).toHaveCount(1);

    // Export: the same, on the save side.
    await exportButton(page).click();
    await expect.poll(async () => (await callsOf(page, 'plugin:dialog|save')).length).toBe(1);
    await page.waitForTimeout(150);
    expect(await callsOf(page, 'export_podcasts_opml')).toHaveLength(0);
    await expect(note(page)).toHaveCount(0);
    await expect(page.locator('.podcasts .problem')).toHaveCount(0);
    await expect(feedRows(page)).toHaveCount(1);
  });
});
