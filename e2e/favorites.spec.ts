import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * Favoritos locales (♥) — `odd/tasks/local-favorites.md` T2.
 *
 * S4: the ♥ needs no server. The transport bar's button and the row-menu entry
 * only speak `local_favorites` / `set_local_favorite`, the heart renders for a
 * local file in course and for nothing else, and the row menu acts on the
 * whole marked set (S8) with ONE explicit value: a mixed selection converges
 * to unmark instead of splitting half-in / half-out (L5 — the reason the API
 * is a set and never a per-row flip).
 *
 * The assertions read what the UI actually SENT: the IPC double records every
 * invoke (command name + payload, per the `docs/IPC.md` §1 rules — the Rust
 * function name, the lowerCamelCase keys), so these pins observe behaviour
 * instead of trusting component internals.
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

const TRACKS: Track[] = [
  { path: '/m/alpha.flac', title: 'Alpha Track', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 200, year: 2025, genre: 'J-Pop', disc: 1, track: 1 },
  { path: '/m/beta.flac', title: 'Beta Track', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 210, year: 2025, genre: 'J-Pop', disc: 1, track: 2 },
  { path: '/m/odo.flac', title: 'Odo Track', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 220, year: 2025, genre: 'J-Pop', disc: 1, track: 3 },
  { path: '/m/refused.flac', title: 'Refused Track', artist: 'Ado', album_artist: 'Ado', album: 'Best', duration: 230, year: 2025, genre: 'J-Pop', disc: 1, track: 4 },
];

type Call = { cmd: string; args: Record<string, unknown> };

type FavoritesInit = {
  /** The paths the sidecar `favorites.json` already stores (read at startup). */
  favorites: string[];
  /** Paths whose write the backend refuses: the answer disagrees with the ask. */
  refused?: string[];
};

/**
 * The IPC double. `local_favorites` answers the stored paths (a `Vec<String>`),
 * and `set_local_favorite` answers `[stored, total]` exactly like the Rust
 * command (`src-tauri/src/commands/local.rs`): the state returned is the one
 * the backend kept, so a refused path proves the button follows the answer
 * instead of guessing it. Every invoke is recorded in `window.__calls`.
 */
async function installFavoritesIpc(page: Page, init: FavoritesInit): Promise<void> {
  // Order matters: `installPageQuery` defines `__TAURI_INTERNALS__` with a
  // setter that wraps whatever `invoke` the mock below installs.
  await installPageQuery(page);
  await page.addInitScript(() => {
    localStorage.setItem('gm.viewMode', 'list');
  });
  await page.addInitScript(
    (data: { tracks: Track[]; init: FavoritesInit }) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: Call[] = [];
      w['__calls'] = calls;
      const favs = new Set(data.init.favorites);
      const refused = new Set(data.init.refused ?? []);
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
          if (cmd === 'list_local_tracks') return data.tracks;
          if (cmd === 'library_stats') {
            return { files: data.tracks.length, bytes: 1, duration_secs: 860 };
          }
          if (cmd === 'get_local_ratings') return {};
          if (cmd === 'list_local_playlists') return [];
          if (cmd === 'list_smart_playlists') return [];
          if (cmd === 'local_cover') return null;
          if (cmd === 'plugin:event|listen') return 1;
          if (cmd === 'local_favorites') return [...favs];
          if (cmd === 'set_local_favorite') {
            const path = String(args?.['path'] ?? '');
            const favorite = Boolean(args?.['favorite']);
            if (!refused.has(path)) {
              if (favorite) {
                favs.add(path);
              } else {
                favs.delete(path);
              }
            }
            return [favs.has(path), favs.size];
          }
          if (cmd === 'library_page') {
            return {
              total: data.tracks.length,
              rows: data.tracks.map((track) => ({ track, rating: 0, group: null })),
            };
          }
          return null;
        },
      };
    },
    { tracks: TRACKS, init },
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

const favoriteCalls = async (page: Page) =>
  (await callsOf(page, 'set_local_favorite')).map((call) => call.args);

/** Track rows only: group separators and the padding row carry no aria-label. */
const listRows = (page: Page) => page.locator('.grid tbody tr[aria-label]');
const rowOf = (page: Page, title: string) => listRows(page).filter({ hasText: title });
const menu = (page: Page) => page.locator('.ctx-menu.track-menu');
/** The two labels of the ♥ entry: what it reads says what it will do (L5). */
const markEntry = (page: Page) =>
  menu(page).locator('[role="menuitem"]', { hasText: /Agregar a favoritos|Add to favorites/ });
const unmarkEntry = (page: Page) =>
  menu(page).locator('[role="menuitem"]', { hasText: /Quitar de favoritos|Remove from favorites/ });
/** The transport bar's ♥: labelled by `favorites.heart` (es/en). */
const heart = (page: Page) =>
  page.locator(
    'footer.bar .controls button[aria-label="Favorito"], footer.bar .controls button[aria-label="Favorite"]',
  );

test.describe('the transport bar ♥ (S4)', () => {
  test('renders only for a local track in course, and marks it with explicit sets', async ({
    page,
  }) => {
    await installFavoritesIpc(page, { favorites: [] });
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(4);

    // Nothing in course: no ♥.
    await expect(heart(page)).toHaveCount(0);

    // The ♥ appears once a LOCAL file is the track in course.
    await rowOf(page, 'Alpha Track').dblclick();
    await expect(page.locator('footer.bar .meta .title')).toHaveText('Alpha Track');
    await expect(heart(page)).toHaveCount(1);
    await expect(heart(page)).toHaveAttribute('aria-pressed', 'false');
    await expect(heart(page)).not.toHaveClass(/\bon\b/);

    // The first click ASKS for the mark: `set_local_favorite` with the file
    // path and an explicit `favorite: true` (never a flip, never the server's
    // `set_starred`).
    await heart(page).click();
    await expect.poll(() => favoriteCalls(page)).toEqual([
      { path: '/m/alpha.flac', favorite: true },
    ]);
    // The pressed state follows the backend's answer ([true, 1]), not the ask:
    // it appears only after the write landed.
    await expect(heart(page)).toHaveAttribute('aria-pressed', 'true');
    await expect(heart(page)).toHaveClass(/\bon\b/);

    // The second click asks for the other explicit value.
    await heart(page).click();
    await expect.poll(() => favoriteCalls(page)).toEqual([
      { path: '/m/alpha.flac', favorite: true },
      { path: '/m/alpha.flac', favorite: false },
    ]);
    await expect(heart(page)).toHaveAttribute('aria-pressed', 'false');
    await expect(heart(page)).not.toHaveClass(/\bon\b/);
  });

  test('the pressed state follows the backend answer, never an optimistic guess', async ({
    page,
  }) => {
    // The double refuses the write for this path: it answers `stored: false`
    // to a `favorite: true` ask, like the command that kept nothing.
    await installFavoritesIpc(page, { favorites: [], refused: ['/m/refused.flac'] });
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(4);

    await rowOf(page, 'Refused Track').dblclick();
    await expect(heart(page)).toHaveCount(1);

    await heart(page).click();
    await expect.poll(() => favoriteCalls(page)).toEqual([
      { path: '/m/refused.flac', favorite: true },
    ]);
    // The write landed and the backend said "not stored": the button must not
    // claim a mark the backend refused.
    await page.waitForTimeout(150);
    await expect(heart(page)).toHaveAttribute('aria-pressed', 'false');
    await expect(heart(page)).not.toHaveClass(/\bon\b/);

    // The decisive pin: the next click asks for `true` AGAIN. A UI that had
    // guessed the press from its own click would send `favorite: false` here.
    await heart(page).click();
    await expect.poll(() => favoriteCalls(page)).toEqual([
      { path: '/m/refused.flac', favorite: true },
      { path: '/m/refused.flac', favorite: true },
    ]);
  });
});

/**
 * S4's other half: the ♥ is the app's own mark on LOCAL files. A server song
 * in course — a Subsonic id, not a path — gets no heart even while the bar
 * shows it playing.
 */
test.describe('no ♥ for a non-local source (S4)', () => {
  test('a server song in course gets no ♥', async ({ page }) => {
    // The favourite set is not empty: absence cannot be blamed on the data.
    await installFavoritesIpc(page, { favorites: ['/m/alpha.flac'] });
    await page.addInitScript(() => {
      const w = window as unknown as Record<string, any>;
      const base = w.__TAURI_INTERNALS__.invoke as (
        cmd: string,
        args?: unknown,
      ) => Promise<unknown>;
      const songs = [1, 2].map((n) => ({
        id: `al-1-s${n}`,
        title: `Song ${n}`,
        artist: 'Artist One',
        album: 'Server Album',
        duration: 180,
        track: n,
        disc_number: 1,
      }));
      w.__TAURI_INTERNALS__.invoke = async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === 'get_album') {
          return {
            id: 'al-1',
            title: 'Server Album',
            artist: 'Artist One',
            cover_art: null,
            songs,
          };
        }
        if (cmd === 'get_playlists') return [];
        return base(cmd, args);
      };
    });

    await page.goto('/album/al-1');
    const rows = page.locator('.album .tracks > li');
    await expect(rows).toHaveCount(2);

    await rows.first().locator('button.play').click();
    // The song is really in course: the bar shows it and the server command ran.
    await expect(page.locator('footer.bar .meta .title')).toHaveText('Song 1');
    expect((await callsOf(page, 'play_song')).length).toBeGreaterThan(0);

    // In course, server mode, non-path id: no ♥ to click.
    await expect(heart(page)).toHaveCount(0);
  });
});

test.describe('the row-menu ♥ acts on the marked set (S8, L5)', () => {
  test('one entry marks BOTH selected paths with the same value', async ({ page }) => {
    await installFavoritesIpc(page, { favorites: [] });
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(4);

    // The selection contract: a click replaces, Ctrl+click adds.
    await rowOf(page, 'Alpha Track').click();
    await rowOf(page, 'Beta Track').click({ modifiers: ['Control'] });
    await expect(page.locator('.grid tbody tr.selected')).toHaveCount(2);

    // Right-click over one of the marked rows: the menu keeps the whole set
    // (the contract the other bulk actions already follow).
    await rowOf(page, 'Alpha Track').click({ button: 'right' });
    await expect(menu(page)).toBeVisible();
    await expect(page.locator('.grid tbody tr.selected')).toHaveCount(2);

    // Neither path is a favourite: the entry reads as the mark.
    await expect(markEntry(page)).toHaveCount(1);
    await expect(unmarkEntry(page)).toHaveCount(0);

    await markEntry(page).click();

    // S8 with ONE value: both paths, both `favorite: true`, in mark order.
    await expect.poll(() => favoriteCalls(page)).toEqual([
      { path: '/m/alpha.flac', favorite: true },
      { path: '/m/beta.flac', favorite: true },
    ]);
    // The row that was never marked is not touched, and no flip slipped in.
    const writes = await favoriteCalls(page);
    expect(writes.some((args) => args['path'] === '/m/odo.flac')).toBe(false);
    expect(writes.some((args) => args['favorite'] === false)).toBe(false);
  });

  test('a mixed selection converges to unmark, never splits', async ({ page }) => {
    // One of the two selected paths is already a favourite (read at startup).
    await installFavoritesIpc(page, { favorites: ['/m/alpha.flac'] });
    await page.goto('/local');
    await expect(listRows(page)).toHaveCount(4);

    await rowOf(page, 'Alpha Track').click();
    await rowOf(page, 'Beta Track').click({ modifiers: ['Control'] });
    await expect(page.locator('.grid tbody tr.selected')).toHaveCount(2);

    await rowOf(page, 'Beta Track').click({ button: 'right' });
    await expect(menu(page)).toBeVisible();

    // L5: any marked path in the scope and the entry reads as the UNMARK — a
    // per-row flip would have marked Beta and unmarked Alpha in one gesture.
    await expect(unmarkEntry(page)).toHaveCount(1);
    await expect(markEntry(page)).toHaveCount(0);

    await unmarkEntry(page).click();

    await expect.poll(() => favoriteCalls(page)).toEqual([
      { path: '/m/alpha.flac', favorite: false },
      { path: '/m/beta.flac', favorite: false },
    ]);
    // The whole point, pinned: never one true and one false.
    const writes = await favoriteCalls(page);
    expect(writes.every((args) => args['favorite'] === false)).toBe(true);

    // The cache kept what the backend stored: reopened, the entry reads as the
    // mark again — nothing of the set is favourite now.
    await rowOf(page, 'Beta Track').click({ button: 'right' });
    await expect(menu(page)).toBeVisible();
    await expect(markEntry(page)).toHaveCount(1);
  });
});
