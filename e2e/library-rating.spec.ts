import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * S2: the local library's column browser gains a Calificación pane.
 *
 * The pane is not a second filter: it contributes a `rating:` term to the very
 * text the list already queries with (`api/filter.ts`), so the paged list (SQL)
 * and the in-memory matcher answer the same question. The filter box keeps
 * showing only what the user typed — the pane is read from the highlighted row.
 *
 * These specs assert what the UI does; the `rating:` grammar itself is pinned
 * by `filter.spec.ts` and the Rust tests.
 */

type Track = {
  path: string;
  title: string;
  artist: string;
  album_artist: string;
  album: string;
  duration: number;
  year: number;
  genre: string;
  disc: number;
  track: number;
};

/**
 * One genre on purpose: the paged query carries the filter text, not the panes
 * (a pre-existing gap), so the genre pane is composed on the in-memory path.
 */
const ROCK: Track[] = [
  { path: '/m/five.flac', title: 'Five Stars', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 200, year: 2025, genre: 'Rock', disc: 1, track: 1 },
  { path: '/m/four.flac', title: 'Four Stars', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 210, year: 2025, genre: 'Rock', disc: 1, track: 2 },
  { path: '/m/two.flac', title: 'Two Stars', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 220, year: 2025, genre: 'Rock', disc: 1, track: 3 },
  { path: '/m/none.flac', title: 'Never Rated', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 230, year: 2025, genre: 'Rock', disc: 1, track: 4 },
];
const ROCK_RATINGS: Record<string, number> = {
  '/m/five.flac': 5,
  '/m/four.flac': 4,
  '/m/two.flac': 2,
};

/** Two genres, for the in-memory path where the genre pane also applies. */
const MIXED: Track[] = [
  ...ROCK,
  { path: '/m/jazz.flac', title: 'Jazz Stars', artist: 'Miles', album_artist: 'Miles', album: 'Kind', duration: 240, year: 1959, genre: 'Jazz', disc: 1, track: 1 },
];
const MIXED_RATINGS: Record<string, number> = { ...ROCK_RATINGS, '/m/jazz.flac': 5 };

const ratingPane = (page: Page) => page.locator('.column-browser .browser-pane').last();
/** Track rows only: group separators and the padding row carry no aria-label. */
const listRows = (page: Page) => page.locator('.grid tbody tr[aria-label]');

/**
 * The Tauri IPC double. `library_page` mirrors the Rust contract closely enough
 * for this spec: it honours `query.rating` (the `rating:` comparison), slices
 * the page and reports the total, so "the pane reached the SQL path" is
 * observable instead of assumed.
 */
async function installIpc(
  page: Page,
  tracks: Track[],
  ratings: Record<string, number>,
): Promise<void> {
  // Order matters: `installPageQuery` defines `__TAURI_INTERNALS__` with a
  // setter that wraps whatever `invoke` the mock below installs.
  await installPageQuery(page);
  await page.addInitScript(() => {
    localStorage.setItem('gm.viewMode', 'list');
  });
  await page.addInitScript(
    (data: { tracks: Track[]; ratings: Record<string, number> }) => {
      const w = window as unknown as Record<string, unknown>;
      const stars = (path: string) => data.ratings[path] ?? 0;
      const matchesRating = (value: number, expression: string): boolean => {
        const m = /^(>=|<=|>|<|=)?(\d+)$/.exec(expression ?? '');
        if (!m) {
          return false;
        }
        const want = Number(m[2]);
        switch (m[1] ?? '=') {
          case '>=':
            return value >= want;
          case '>':
            return value > want;
          case '<=':
            return value <= want;
          case '<':
            return value < want;
          default:
            return value === want;
        }
      };
      w['__TAURI_INTERNALS__'] = {
        metadata: {
          currentWindow: { label: 'main' },
          currentWebview: { label: 'main', windowLabel: 'main' },
        },
        transformCallback: () => 1,
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          if (cmd === 'get_local_folder') return '/music';
          if (cmd === 'system_status') {
            return {
              version: '1.0.0',
              config_dir: '/tmp/g-music',
              server_url: null,
              server_user: null,
              local_folder: '/music',
              ffmpeg_available: true,
            };
          }
          if (cmd === 'list_local_folders') return ['/music'];
          if (cmd === 'list_local_tracks') return data.tracks;
          if (cmd === 'library_stats') {
            return { files: data.tracks.length, bytes: 1, duration_secs: 800 };
          }
          if (cmd === 'get_local_ratings') return data.ratings;
          if (cmd === 'list_local_playlists') return [];
          if (cmd === 'list_smart_playlists') return [];
          if (cmd === 'local_cover') return null;
          if (cmd === 'plugin:event|listen') return 1;
          if (cmd === 'library_page') {
            const query = ((args?.['query'] ?? {}) as {
              rating?: string;
              offset?: number;
              limit?: number;
            }) ?? {};
            let rows = data.tracks.slice();
            if (query.rating) {
              rows = rows.filter((track) => matchesRating(stars(track.path), query.rating!));
            }
            const total = rows.length;
            const offset = query.offset ?? 0;
            const limit = query.limit ?? total;
            return {
              total,
              rows: rows.slice(offset, offset + limit).map((track) => ({
                track,
                rating: stars(track.path),
                group: null,
              })),
            };
          }
          return null;
        },
      };
    },
    { tracks, ratings },
  );
}

test.describe('rating pane over the paged list', () => {
  test.beforeEach(async ({ page }) => {
    await installIpc(page, ROCK, ROCK_RATINGS);
  });

  test('the column browser offers the four rating rows', async ({ page }) => {
    await page.goto('/local');

    await expect(page.locator('.column-browser .browser-pane')).toHaveCount(5);
    const pane = ratingPane(page);
    await expect(pane.locator('.pane-title')).toHaveText(/Calificación|Rating/);

    const rows = pane.locator('.pane-row');
    await expect(rows).toHaveCount(4);
    await expect(rows.nth(0)).toHaveText(/Todas|All/);
    await expect(rows.nth(1)).toHaveText(/Mejor valorados \(4★\+\)|Top rated \(4★\+\)/);
    await expect(rows.nth(2)).toHaveText(/5★/);
    await expect(rows.nth(3)).toHaveText(/Sin calificar|Unrated/);

    // Nothing is filtered until a row is chosen; the counts say what each row
    // would keep.
    await expect(rows.nth(0)).toHaveClass(/\bon\b/);
    await expect(rows.nth(0).locator('.pane-count')).toHaveCount(0);
    await expect(rows.nth(1).locator('.pane-count')).toHaveText('2');
    await expect(rows.nth(2).locator('.pane-count')).toHaveText('1');
    await expect(rows.nth(3).locator('.pane-count')).toHaveText('1');
    await expect(listRows(page)).toHaveCount(4);
  });

  test('Mejor valorados hides the tracks below the threshold', async ({ page }) => {
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(4);

    await ratingPane(page).locator('.pane-row').nth(1).click();

    // Four stars and up stay (5★ and 4★), two stars and unrated go.
    await expect(listRows(page)).toHaveCount(2);
    await expect(listRows(page).filter({ hasText: 'Five Stars' })).toHaveCount(1);
    await expect(listRows(page).filter({ hasText: 'Four Stars' })).toHaveCount(1);
    await expect(listRows(page).filter({ hasText: 'Two Stars' })).toHaveCount(0);
    await expect(listRows(page).filter({ hasText: 'Never Rated' })).toHaveCount(0);

    // The pane is read from its highlighted row: the input never grew a term,
    // so the filter note does not claim a search either.
    await expect(page.locator('input.filter')).toHaveValue('');
    await expect(page.locator('.filter-note')).toHaveCount(0);
    await expect(ratingPane(page).locator('.pane-row').nth(1)).toHaveClass(/\bon\b/);

    // Todas clears the pane without touching anything else.
    await ratingPane(page).locator('.pane-row').nth(0).click();
    await expect(listRows(page)).toHaveCount(4);
  });

  test('Sin calificar keeps only the unrated tracks', async ({ page }) => {
    await page.goto('/local');
    await ratingPane(page).locator('.pane-row').nth(3).click();

    await expect(listRows(page)).toHaveCount(1);
    await expect(listRows(page).first()).toContainText('Never Rated');
  });

  test('the threshold in Ajustes → Biblioteca changes what Mejor valorados keeps', async ({
    page,
  }) => {
    await page.goto('/local');
    await ratingPane(page).locator('.pane-row').nth(1).click();
    // Default threshold is 4: the 4★ track is kept.
    await expect(listRows(page)).toHaveCount(2);
    await expect(listRows(page).filter({ hasText: 'Four Stars' })).toHaveCount(1);

    // Preferences open over the view (MusicBee's Ctrl+O), so the pane stays
    // selected while the preference changes.
    await page.keyboard.press('Control+o');
    const prefs = page.locator('.prefs-dialog');
    await expect(prefs).toBeVisible();
    await prefs.locator('.pref-cat', { hasText: /Biblioteca|Library/ }).click();
    const threshold = prefs.locator('input[aria-label="Top rated threshold"]');
    await expect(threshold).toHaveValue('4');
    await threshold.fill('5');
    await threshold.press('Tab');
    expect(await page.evaluate(() => localStorage.getItem('gm.topRatedStars'))).toBe('5');
    await prefs.locator('.prefs-close').click();
    await expect(prefs).toHaveCount(0);

    // The row's label reads the same preference the filter does.
    await expect(ratingPane(page).locator('.pane-row').nth(1)).toHaveText(
      /Mejor valorados \(5★\+\)|Top rated \(5★\+\)/,
    );

    // Moved from 4 to 5: the 4★ track no longer qualifies.
    await expect(listRows(page)).toHaveCount(1);
    await expect(listRows(page).first()).toContainText('Five Stars');
    await expect(listRows(page).filter({ hasText: 'Four Stars' })).toHaveCount(0);
  });

  test('a saved view remembers the rating row', async ({ page }) => {
    // The rating row is view state like the other browser fields: a saved view
    // reopens with it and its term reaches the query.
    await page.addInitScript(() => {
      localStorage.setItem(
        'gm.views',
        JSON.stringify([
          {
            name: 'Rated',
            filter: '',
            sortKey: 'title',
            sortAsc: true,
            groupBy: 'none',
            viewMode: 'list',
            density: 'compact',
            showFile: false,
            showYear: true,
            showGenre: true,
            colFilters: { title: '', artist: '', album: '', genre: '', year: '', rating: '' },
            browser: true,
            browserGenre: '',
            browserArtist: '',
            browserAlbum: '',
            browserYear: '',
            browserRating: 'top',
          },
        ]),
      );
    });

    await page.goto('/view/Rated');
    await expect(ratingPane(page).locator('.pane-row').nth(1)).toHaveClass(/\bon\b/);
    await expect(listRows(page)).toHaveCount(2);
  });
});

/**
 * Letter grouping runs the in-memory matcher instead of the SQL pager, which is
 * the only path where the genre pane currently applies. There the rating pane
 * must compose with it (not replace it).
 */
test.describe('rating pane composed with the genre pane', () => {
  test.beforeEach(async ({ page }) => {
    await installIpc(page, MIXED, MIXED_RATINGS);
    await page.addInitScript(() => localStorage.setItem('gm.groupBy', 'letter'));
  });

  test('a genre selection keeps composing with Mejor valorados', async ({ page }) => {
    await page.goto('/local');
    const genrePane = page.locator('.column-browser .browser-pane').first();
    await genrePane.locator('.pane-row', { hasText: 'Rock' }).click();
    // All four Rock tracks, including the unrated one.
    await expect(listRows(page)).toHaveCount(4);

    await ratingPane(page).locator('.pane-row').nth(1).click();

    // Rating alone would keep Jazz Stars; genre alone would keep Two Stars.
    await expect(listRows(page)).toHaveCount(2);
    await expect(listRows(page).filter({ hasText: 'Five Stars' })).toHaveCount(1);
    await expect(listRows(page).filter({ hasText: 'Four Stars' })).toHaveCount(1);
    await expect(listRows(page).filter({ hasText: 'Jazz Stars' })).toHaveCount(0);
    await expect(listRows(page).filter({ hasText: 'Two Stars' })).toHaveCount(0);

    // The browser reset clears the rating pane too.
    await page.locator('.browser-reset').click();
    await expect(listRows(page)).toHaveCount(5);
    await expect(ratingPane(page).locator('.pane-row').nth(0)).toHaveClass(/\bon\b/);
  });
});

