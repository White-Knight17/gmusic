import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * The Favorites view with its two groups — `odd/tasks/local-favorites.md` T3 (S5).
 *
 * S5 is the binding constraint: the server rows are `Song` with a Subsonic id
 * and the local rows are file paths, so the view never fuses them into one
 * list. Both origins render under their own heading when both have entries;
 * with a single origin the other group is not drawn (no empty header) and the
 * view looks the way it always did. The local group resolves its paths against
 * the local library, a favourite whose file left the library keeps a row that
 * shows its path (the user's mark is never silently hidden), and unmarking
 * through the shared row menu removes the row once the backend confirms.
 *
 * The IPC double extends `e2e/favorites.spec.ts`: `local_favorites` answers the
 * stored paths, `set_local_favorite` answers `[stored, total]` like the Rust
 * command, and `get_starred` answers, empties or fails per the origin under
 * test. Every invoke is recorded so the assertions read what the UI SENT.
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

/** The local library the favourites are resolved against. */
const TRACKS: Track[] = [
  { path: '/m/alpha.flac', title: 'Alpha Track', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 200, year: 2025, genre: 'J-Pop', disc: 1, track: 1 },
  { path: '/m/beta.flac', title: 'Beta Track', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 210, year: 2025, genre: 'J-Pop', disc: 1, track: 2 },
];

/** The server's ★ list: Subsonic ids, never paths. */
const SONGS = [
  { id: 'srv-1', title: 'Server Fav 1', artist: 'Ado', album: 'Best', duration: 150 },
  { id: 'srv-2', title: 'Server Fav 2', artist: 'Ado', album: 'Best', duration: 160 },
];

type Call = { cmd: string; args: Record<string, unknown> };

type FavoritesViewInit = {
  /** The paths `favorites.json` stores for this machine. */
  favorites: string[];
  /** What the server answers to `get_starred`: rows, nothing, or a failure. */
  starred: 'songs' | 'empty' | 'error';
};

async function installFavoritesViewIpc(page: Page, init: FavoritesViewInit): Promise<void> {
  // Order matters: `installPageQuery` defines `__TAURI_INTERNALS__` with a
  // setter that wraps whatever `invoke` the mock below installs.
  await installPageQuery(page);
  await page.addInitScript(
    (data: { tracks: Track[]; songs: typeof SONGS; init: FavoritesViewInit }) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: Call[] = [];
      w['__calls'] = calls;
      const favs = new Set(data.init.favorites);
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
          if (cmd === 'list_local_folders') return ['/music'];
          if (cmd === 'start_scan') return null;
          if (cmd === 'list_local_tracks') return data.tracks;
          if (cmd === 'library_stats') {
            return { files: data.tracks.length, bytes: 1, duration_secs: 410 };
          }
          if (cmd === 'get_local_ratings') return {};
          if (cmd === 'list_local_playlists') return [];
          if (cmd === 'list_smart_playlists') return [];
          if (cmd === 'local_cover') return null;
          if (cmd === 'plugin:event|listen') return 1;
          if (cmd === 'get_starred') {
            if (data.init.starred === 'error') {
              throw new Error('no server configured');
            }
            return data.init.starred === 'songs' ? data.songs : [];
          }
          if (cmd === 'local_favorites') return [...favs];
          if (cmd === 'set_local_favorite') {
            const path = String(args?.['path'] ?? '');
            const favorite = Boolean(args?.['favorite']);
            if (favorite) {
              favs.add(path);
            } else {
              favs.delete(path);
            }
            return [favs.has(path), favs.size];
          }
          return null;
        },
      };
    },
    { tracks: TRACKS, songs: SONGS, init },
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

const favoriteWrites = async (page: Page) =>
  (await callsOf(page, 'set_local_favorite')).map((call) => call.args);

/** Every favorite row of either group; the headings are not rows. */
const favRows = (page: Page) => page.locator('.favs .rows > .row');
const rowOf = (page: Page, text: string) => favRows(page).filter({ hasText: text });
const groupHeads = (page: Page) => page.locator('.favs .group');
const menu = (page: Page) => page.locator('.ctx-menu.track-menu');
const unmarkEntry = (page: Page) =>
  menu(page).locator('[role="menuitem"]', { hasText: /Quitar de favoritos|Remove from favorites/ });

test('both origins render as two groups, each under its own heading (S5)', async ({
  page,
}) => {
  await installFavoritesViewIpc(page, {
    favorites: ['/m/alpha.flac', '/m/beta.flac'],
    starred: 'songs',
  });
  await page.goto('/favorites');
  await expect(favRows(page)).toHaveCount(4);

  // Two headings, local first, and each group carries its own rows: the local
  // rows resolve against the library (real titles), the server rows keep their
  // Subsonic titles — never one fused list.
  await expect(groupHeads(page)).toHaveCount(2);
  await expect(groupHeads(page).nth(0)).toHaveText(/De este equipo|From this device/);
  await expect(groupHeads(page).nth(1)).toHaveText(/Del servidor|From the server/);
  await expect(rowOf(page, 'Alpha Track')).toHaveCount(1);
  await expect(rowOf(page, 'Server Fav 1')).toHaveCount(1);
});

test('no local favourites: only the server group is drawn (S5)', async ({ page }) => {
  await installFavoritesViewIpc(page, { favorites: [], starred: 'songs' });
  await page.goto('/favorites');
  await expect(favRows(page)).toHaveCount(2);

  // A group without entries is not drawn, and neither is its header: the view
  // looks exactly the way it did before the local ♥ existed.
  await expect(groupHeads(page)).toHaveCount(0);
  await expect(rowOf(page, 'Server Fav 1')).toBeVisible();
});

test('no server: the local group still renders on its own (S4, S5)', async ({ page }) => {
  await installFavoritesViewIpc(page, {
    favorites: ['/m/alpha.flac'],
    starred: 'error',
  });
  await page.goto('/favorites');
  await expect(rowOf(page, 'Alpha Track')).toBeVisible();

  // The server failure says so, but it neither erases the local group nor
  // brings its header in (there are no server rows to group).
  await expect(page.locator('.favs .problem')).toBeVisible();
  await expect(groupHeads(page)).toHaveCount(0);
});

test('neither origin has anything: the empty state shows', async ({ page }) => {
  await installFavoritesViewIpc(page, { favorites: [], starred: 'empty' });
  await page.goto('/favorites');
  await expect(favRows(page)).toHaveCount(0);
  await expect(groupHeads(page)).toHaveCount(0);
  await expect(
    page.locator('.favs .muted', { hasText: /Todavía no hay favoritos|No favorites yet/ }),
  ).toBeVisible();
});

test('unmarking a local row removes it from the group (S5, S7)', async ({ page }) => {
  await installFavoritesViewIpc(page, {
    favorites: ['/m/alpha.flac', '/m/beta.flac'],
    starred: 'empty',
  });
  await page.goto('/favorites');
  await expect(favRows(page)).toHaveCount(2);

  await rowOf(page, 'Alpha Track').click({ button: 'right' });
  await expect(menu(page)).toBeVisible();
  // Every row of this group is already a favourite: the entry reads as the
  // unmark (the label state comes from the shared cache, T2).
  await expect(unmarkEntry(page)).toHaveCount(1);

  await unmarkEntry(page).click();
  await expect.poll(() => favoriteWrites(page)).toEqual([
    { path: '/m/alpha.flac', favorite: false },
  ]);
  // The backend confirmed: the row leaves the list, the other one stays.
  await expect(rowOf(page, 'Alpha Track')).toHaveCount(0);
  await expect(rowOf(page, 'Beta Track')).toHaveCount(1);
});

test('a favourite whose file left the library shows its path, not a crash', async ({
  page,
}) => {
  await installFavoritesViewIpc(page, {
    favorites: ['/m/alpha.flac', '/m/gone.flac'],
    starred: 'empty',
  });
  await page.goto('/favorites');

  // The vanished file keeps its row (the mark is the user's, hiding it would
  // lose data) and says so honestly: its full path is the title.
  await expect(favRows(page)).toHaveCount(2);
  await expect(rowOf(page, '/m/gone.flac')).toBeVisible();
  await expect(rowOf(page, 'Alpha Track')).toBeVisible();

  // And it is still unmarkable through the same menu.
  await rowOf(page, '/m/gone.flac').click({ button: 'right' });
  await expect(menu(page)).toBeVisible();
  await unmarkEntry(page).click();
  await expect.poll(() => favoriteWrites(page)).toEqual([
    { path: '/m/gone.flac', favorite: false },
  ]);
  await expect(rowOf(page, '/m/gone.flac')).toHaveCount(0);
});
