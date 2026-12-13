import { mkdirSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * README captures — `odd/tasks/public-debut.md` T4 (S1).
 *
 * The debut needs the app to be *seen*, and the shots must come from the real
 * UI, not from a mock-up: so these specs boot the same shell the rest of the
 * e2e suite boots, over the same IPC double (`e2e/ipc-page.ts` + the per-view
 * mocks of `favorites-view.spec.ts` / `wave-bar.spec.ts`), with one seeded
 * library that stays identical run to run — same artists, same ratings, same
 * waveform. Deterministic data is what makes a retake cheap.
 *
 * The PNGs land in `docs/screenshots/` and are tracked files: the README
 * embeds them. Each test asserts the view actually rendered (rows, groups, the
 * canvas) before it screenshots, so a broken UI fails the spec instead of
 * shipping a blank picture.
 */

// Playwright runs the specs with the config root as cwd, and the e2e folder is
// not an ES module, so `import.meta` is off-limits here.
const OUT_DIR = `${process.cwd()}/docs/screenshots`;

/** The viewport of every capture: a realistic desktop window, small enough for
 * a README to load fast (each PNG stays well under 500 kB at this size). */
test.use({ viewport: { width: 1280, height: 800 } });

// The dev server cold-starts the Angular app on the first navigation; the
// generous budget is for that first test, the rest reuse the server.
test.setTimeout(120_000);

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
 * The seeded library: 15 tracks, six artists, two decades, four genres — the
 * spread a real collection has, so the A-Z rail, the column browser panes and
 * the filter note all show something believable.
 */
const TRACKS: Track[] = [
  { path: '/music/Ado/Kyougen/01 - Usseewa.flac', title: 'Usseewa', artist: 'Ado', album_artist: 'Ado', album: 'Kyougen', duration: 151, year: 2022, genre: 'J-Pop', disc: 1, track: 1 },
  { path: '/music/Ado/Kyougen/02 - Gira Gira.flac', title: 'Gira Gira', artist: 'Ado', album_artist: 'Ado', album: 'Kyougen', duration: 203, year: 2022, genre: 'J-Pop', disc: 1, track: 2 },
  { path: '/music/Ado/Kyougen/03 - Odo.flac', title: 'Odo', artist: 'Ado', album_artist: 'Ado', album: 'Kyougen', duration: 194, year: 2022, genre: 'J-Pop', disc: 1, track: 3 },
  { path: '/music/YOASOBI/The Book/01 - Yume Chou.flac', title: 'Yume Chou', artist: 'YOASOBI', album_artist: 'YOASOBI', album: 'The Book', duration: 252, year: 2021, genre: 'J-Pop', disc: 1, track: 1 },
  { path: '/music/YOASOBI/The Book/02 - Tabibito.flac', title: 'Tabibito', artist: 'YOASOBI', album_artist: 'YOASOBI', album: 'The Book', duration: 313, year: 2021, genre: 'J-Pop', disc: 1, track: 2 },
  { path: '/music/YOASOBI/The Book/03 - Encore.mp3', title: 'Encore', artist: 'YOASOBI', album_artist: 'YOASOBI', album: 'The Book', duration: 359, year: 2021, genre: 'J-Pop', disc: 1, track: 3 },
  { path: '/music/King GNU/CEREMONY/01 - Teenager Forever.flac', title: 'Teenager Forever', artist: 'King GNU', album_artist: 'King GNU', album: 'CEREMONY', duration: 264, year: 2020, genre: 'Rock', disc: 1, track: 1 },
  { path: '/music/King GNU/CEREMONY/02 - Prayer X.mp3', title: 'Prayer X', artist: 'King GNU', album_artist: 'King GNU', album: 'CEREMONY', duration: 251, year: 2020, genre: 'Rock', disc: 1, track: 2 },
  { path: '/music/Aimer/Night Visions/01 - Katata.flac', title: 'Katata', artist: 'Aimer', album_artist: 'Aimer', album: 'Night Visions', duration: 314, year: 2021, genre: 'J-Pop', disc: 1, track: 1 },
  { path: '/music/Aimer/Night Visions/02 - Brave Shine.flac', title: 'Brave Shine', artist: 'Aimer', album_artist: 'Aimer', album: 'Night Visions', duration: 235, year: 2021, genre: 'J-Pop', disc: 1, track: 2 },
  { path: '/music/Aimer/Night Visions/03 - Renge.flac', title: 'Renge', artist: 'Aimer', album_artist: 'Aimer', album: 'Night Visions', duration: 307, year: 2021, genre: 'J-Pop', disc: 1, track: 3 },
  { path: '/music/Miles Davis/Kind of Blue/01 - So What.flac', title: 'So What', artist: 'Miles Davis', album_artist: 'Miles Davis', album: 'Kind of Blue', duration: 544, year: 1959, genre: 'Jazz', disc: 1, track: 1 },
  { path: '/music/Miles Davis/Kind of Blue/02 - Blue in Green.flac', title: 'Blue in Green', artist: 'Miles Davis', album_artist: 'Miles Davis', album: 'Kind of Blue', duration: 337, year: 1959, genre: 'Jazz', disc: 1, track: 2 },
  { path: '/music/Radiohead/OK Computer/01 - Paranoid Android.flac', title: 'Paranoid Android', artist: 'Radiohead', album_artist: 'Radiohead', album: 'OK Computer', duration: 373, year: 1997, genre: 'Rock', disc: 1, track: 1 },
  { path: '/music/Radiohead/OK Computer/02 - No Surprises.flac', title: 'No Surprises', artist: 'Radiohead', album_artist: 'Radiohead', album: 'OK Computer', duration: 168, year: 1997, genre: 'Rock', disc: 1, track: 2 },
];

/** The stars, in their own table (never in the tags): five rated tracks. */
const RATINGS: Record<string, number> = {
  '/music/Ado/Kyougen/01 - Usseewa.flac': 5,
  '/music/YOASOBI/The Book/02 - Tabibito.flac': 4,
  '/music/King GNU/CEREMONY/02 - Prayer X.mp3': 3,
  '/music/Aimer/Night Visions/01 - Katata.flac': 5,
  '/music/Radiohead/OK Computer/01 - Paranoid Android.flac': 4,
};

/** The ♥ the device stores: two of the rated ones. */
const FAVORITES = ['/music/Ado/Kyougen/01 - Usseewa.flac', '/music/Aimer/Night Visions/01 - Katata.flac'];

/** The server's ★ list (Subsonic ids, never paths — S5 of the favorites spec). */
const STARRED = [
  { id: 'srv-1', title: 'Blinding Lights', artist: 'The Weeknd', album: 'After Hours', duration: 200 },
  { id: 'srv-2', title: 'Redbone', artist: 'Childish Gambino', album: 'Awaken, My Love!', duration: 326 },
  { id: 'srv-3', title: 'Midnight City', artist: 'M83', album: 'Hurry Up, We\'re Dreaming', duration: 243 },
];

/** The subscriptions and the episodes a refresh would answer. */
const FEEDS = [
  { id: 'f1', name: '99% Invisible', url: 'https://feeds.example.com/99pi.xml' },
  { id: 'f2', name: 'The Memory Palace', url: 'https://feeds.example.com/memory-palace.xml' },
  { id: 'f3', name: 'Cocina de Campo', url: 'https://feeds.example.com/cocina-campo.xml' },
];
const EPISODES = [
  { feed_name: '99% Invisible', title: 'El sonido de las ciudades', url: 'https://cdn.example.com/99pi/1621.mp3' },
  { feed_name: '99% Invisible', title: 'La forma de un rascacielos', url: 'https://cdn.example.com/99pi/1602.mp3' },
  { feed_name: 'The Memory Palace', title: 'Bread', url: 'https://cdn.example.com/tmp/412.mp3' },
  { feed_name: 'The Memory Palace', title: 'The Unbreakable Bottle', url: 'https://cdn.example.com/tmp/389.mp3' },
  { feed_name: 'Cocina de Campo', title: 'Fermentos de invierno', url: 'https://cdn.example.com/cc/088.mp3' },
  { feed_name: 'Cocina de Campo', title: 'Fuego lento', url: 'https://cdn.example.com/cc/087.mp3' },
];
/** One episode mid-listening (resume badge) and one downloaded (cache badge). */
const PODCAST_PROGRESS: Record<string, number> = { 'https://cdn.example.com/tmp/412.mp3': 412 };
const PODCAST_CACHED: Record<string, string> = { 'https://cdn.example.com/cc/088.mp3': '/music/Podcasts/Fermentos.mp3' };

/**
 * The envelope of the playing track: peaks in `0..=1` exactly like
 * `track_waveform` answers, generated by a fixed formula so every retake of
 * the transport shot draws the same hills.
 */
const PEAKS = Array.from({ length: 128 }, (_, i) => {
  const envelope = Math.min(1, 0.18 + 0.55 * Math.abs(Math.sin(i * 0.19)));
  const texture = 0.72 + 0.28 * Math.abs(Math.sin(i * 1.31 + 0.7));
  return Number((envelope * texture).toFixed(4));
});

type Shot = {
  /** The queue the previous session left behind (transport shot only). */
  queue?: boolean;
};

/**
 * The one IPC double for every shot. It is the union of what the shell, the
 * local panel, the favorites view, the podcasts view and the preferences page
 * ask at boot, shaped like the Rust commands answer (`library_page` through
 * `installPageQuery`, `set_local_favorite` as `[stored, total]`,
 * `track_waveform` as `{ peaks }`). Unknown commands answer null, which is
 * what the other suite doubles do.
 */
async function installIpc(page: Page, shot: Shot = {}): Promise<void> {
  // Order matters: `installPageQuery` defines `__TAURI_INTERNALS__` with a
  // setter that wraps whatever `invoke` the mock below installs.
  await installPageQuery(page);
  await page.addInitScript(
    (data: {
      queue: boolean;
      tracks: Track[];
      ratings: Record<string, number>;
      favorites: string[];
      starred: { id: string; title: string; artist: string; album: string; duration: number }[];
      feeds: { id: string; name: string; url: string }[];
      episodes: { feed_name: string; title: string; url: string }[];
      progress: Record<string, number>;
      cached: Record<string, string>;
      peaks: number[];
    }) => {
      const w = window as unknown as Record<string, unknown>;

      if (data.queue) {
        // The queue the transport restores at boot: the whole library, the
        // first track cued, `local` mode so the bar may ask for its envelope.
        localStorage.setItem(
          'gm.queueState',
          JSON.stringify({
            queue: data.tracks.map((track) => ({
              id: track.path,
              title: track.title,
              artist: track.artist,
              album: track.album,
              duration: track.duration,
            })),
            index: 0,
            mode: 'local',
            artist: null,
            order: data.tracks.map((_, index) => index),
          }),
        );
      }
      // The ♥ store is the double's own state, like `favorites.json`.
      const favorites = new Set(data.favorites);

      // Tauri hands the webview a callback id per listener; emitting an event
      // is calling the callback that id belongs to (same mechanism the
      // wave-bar spec drives).
      const callbacks = new Map<number, (message: unknown) => void>();
      const handlers: Record<string, number> = {};
      let nextId = 1;
      w['__emit'] = (event: string, payload: unknown) => {
        callbacks.get(handlers[event])?.({ event, id: 1, payload });
      };

      w['__TAURI_EVENT_PLUGIN_INTERNALS__'] = { unregisterListener: () => undefined };
      w['__TAURI_INTERNALS__'] = {
        metadata: {
          currentWindow: { label: 'main' },
          currentWebview: { label: 'main', windowLabel: 'main' },
        },
        transformCallback: (callback: (message: unknown) => void) => {
          const id = nextId++;
          callbacks.set(id, callback);
          return id;
        },
        convertFileSrc: (path: string) => path,
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          switch (cmd) {
            case 'plugin:event|listen':
              handlers[String((args ?? {})['event'])] = Number((args ?? {})['handler']);
              return 1;
            case 'get_local_folder':
              return '/music';
            case 'list_local_folders':
              return ['/music'];
            case 'start_scan':
              return null;
            case 'list_local_tracks':
              return data.tracks;
            case 'library_stats':
              return { files: data.tracks.length, bytes: 2_147_483_648, duration_secs: 4311 };
            case 'get_local_ratings':
              return data.ratings;
            case 'list_local_playlists':
              return [
                { id: 'pl-1', name: 'Viernes', tracks: 12 },
                { id: 'pl-2', name: 'Foco', tracks: 8 },
              ];
            case 'list_smart_playlists':
              return [];
            case 'local_cover':
              return null;
            case 'track_waveform':
              return { peaks: data.peaks };
            case 'system_status':
              return {
                version: '4.0.0',
                config_dir: '/home/user/.config/com.github.whiteknight17.gmusic',
                server_url: 'http://192.0.2.10:4533',
                server_user: 'user',
                local_folder: '/music',
                ffmpeg_available: true,
              };
            // Favorites: the device ♥ and the server ★.
            case 'local_favorites':
              return [...favorites];
            case 'set_local_favorite': {
              const path = String(args?.['path'] ?? '');
              const favorite = Boolean(args?.['favorite']);
              if (favorite) {
                favorites.add(path);
              } else {
                favorites.delete(path);
              }
              return [favorite, favorites.size];
            }
            case 'get_starred':
              return data.starred;
            // Podcasts: subscriptions, episodes, and the two badges.
            case 'list_podcast_feeds':
              return data.feeds;
            case 'refresh_podcasts':
              return data.episodes;
            case 'get_podcast_progress':
              return data.progress;
            case 'get_cached_episodes':
              return data.cached;
            default:
              return null;
          }
        },
      };
    },
    {
      queue: shot.queue === true,
      tracks: TRACKS,
      ratings: RATINGS,
      favorites: FAVORITES,
      starred: STARRED,
      feeds: FEEDS,
      episodes: EPISODES,
      progress: PODCAST_PROGRESS,
      cached: PODCAST_CACHED,
      peaks: PEAKS,
    },
  );
}

/** One settle beat so view transitions (`fade-slide-in`) have finished. */
const settle = (page: Page) => page.waitForTimeout(600);

async function shoot(page: Page, name: string): Promise<void> {
  mkdirSync(OUT_DIR, { recursive: true });
  await page.screenshot({ path: `${OUT_DIR}/${name}` });
}

test('01 — local library table: column browser, filled filter, ratings', async ({ page }) => {
  await installIpc(page);
  await page.addInitScript(() => localStorage.setItem('gm.viewMode', 'list'));
  await page.goto('/local');

  // The table and its browser rendered before the filter was typed.
  const listRows = page.locator('.grid tbody tr[aria-label]');
  await expect(listRows).toHaveCount(TRACKS.length);
  await expect(page.locator('.column-browser .browser-pane')).toHaveCount(5);

  // A field-prefix filter, exactly the grammar the panel documents: the note
  // must read the narrowing, the ten 20xx-year tracks over the whole.
  await page.locator('input.filter').fill('year:20');
  await expect(listRows).toHaveCount(11);
  await expect(page.locator('.filter-note')).toContainText('11');

  await settle(page);
  await shoot(page, '01-biblioteca-tabla.png');
});

test('02 — favorites view with its two groups', async ({ page }) => {
  await installIpc(page);
  await page.goto('/favorites');

  // S5 of the favorites spec: device ♥ and server ★ never fuse; each group
  // carries its own heading, and both headings show here.
  await expect(page.locator('.favs .group')).toHaveCount(2);
  await expect(page.locator('.favs .rows > .row')).toHaveCount(FAVORITES.length + STARRED.length);

  await settle(page);
  await shoot(page, '02-favoritos.png');
});

test('03 — transport bar playing a local track with its waveform', async ({ page }) => {
  await installIpc(page, { queue: true });
  await page.goto('/local');

  // The restored queue cued the first track; play asks for its envelope.
  await page.locator('footer.bar .controls button.primary').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText('Usseewa');
  await expect(page.locator('footer.bar .seek .progress app-waveform canvas')).toBeVisible();

  // A position tick so the played part of the envelope is painted.
  await page.evaluate(
    () =>
      (window as unknown as { __emit: (event: string, payload: unknown) => void }).__emit(
        'player-position',
        84_000,
      ),
  );
  await expect(page.locator('footer.bar .seek .progress')).toHaveAttribute('aria-valuenow', '84000');

  await settle(page);
  await shoot(page, '03-transporte.png');
});

test('04 — podcasts view with feeds and a refreshed episode list', async ({ page }) => {
  await installIpc(page);
  await page.goto('/podcasts');

  await expect(page.locator('.podcasts .row.feed')).toHaveCount(FEEDS.length);
  await page.locator('.podcasts .head button', { hasText: /Actualizar/ }).click();
  await expect(page.locator('.podcasts .row.episode')).toHaveCount(EPISODES.length);

  // The badges the shot must carry: one episode resumes, one is offline.
  await expect(page.locator('.podcasts .resume')).toHaveCount(1);
  await expect(page.locator('.podcasts .offline')).toHaveCount(1);

  await settle(page);
  await shoot(page, '04-podcasts.png');
});

test('05 — preferences on the playback page', async ({ page }) => {
  await installIpc(page);
  await page.addInitScript(() => localStorage.setItem('gm.prefsSection', 'player'));
  await page.goto('/settings');

  // The MusicBee-shaped page: category rail on the left, the page on the
  // right, open on Reproductor (crossfade, ReplayGain, Auto-DJ rules).
  await expect(page.locator('.pref-cat.on')).toContainText(/Reproductor/);
  await expect(page.locator('select[aria-label="ReplayGain mode"]')).toBeVisible();

  await settle(page);
  await shoot(page, '05-ajustes.png');
});
