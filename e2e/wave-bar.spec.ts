import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * The wave bar of the transport (`<footer class="bar">`), spec S9.
 *
 * MusicBee paints the playing track's shape in the player bar instead of a flat
 * line. G-Music reuses the engine's `track_waveform` command, which normalizes
 * the peaks to the track's own loudest bucket — and which the transport may only
 * ask for when the track is a local file. A stream, a radio, a podcast or a
 * refused IPC has no envelope, and the bar must then be exactly the plain bar it
 * always was: an invented waveform would be worse than none.
 *
 * What is asserted here is what the screen shows and what the engine is asked,
 * through the mocked IPC the DJ spec also uses (`track_waveform` included).
 */

interface Call {
  cmd: string;
  args: Record<string, unknown>;
}

const USSEEWA = '/music/ado-usseewa.flac';
const GIRA = '/music/ado-gira.flac';

/** The engine's answer: buckets in `0..=1`, already normalized. */
const PEAKS = Array.from({ length: 64 }, (_, index) => 0.1 + (index % 8) / 8);

const TRACKS = [
  { path: USSEEWA, title: 'Usseewa' },
  { path: GIRA, title: 'Gira Gira' },
];

/**
 * Mock the Tauri surface the shell and the transport touch at boot, and seed the
 * queue the previous session left behind.
 *
 * `mode` is the whole point of the double: the same shell restores a `local`
 * queue (file paths, an envelope is possible) or a `server` one (Navidrome ids,
 * a stream, no envelope). `wave` decides what the engine answers when it is
 * asked — peaks, or the `Err` a format nothing decodes produces.
 */
async function mockIpc(
  page: Page,
  mode: 'local' | 'server',
  wave: 'peaks' | 'error' = 'peaks',
): Promise<void> {
  await installPageQuery(page);
  await page.addInitScript(
    ({ tracks, queueMode, peaks, waveAnswer }) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: Call[] = [];
      w['__calls'] = calls;

      const idOf = (path: string, index: number) =>
        queueMode === 'local' ? path : `srv-${index}`;
      const rows = tracks.map((track, index) => ({
        id: idOf(track.path, index),
        path: track.path,
        title: track.title,
        artist: 'Ado',
        album: 'Kyougen',
        album_artist: 'Ado',
        duration: 213,
        track: index + 1,
        disc: 1,
        year: 2020,
        genre: 'J-Pop',
      }));

      localStorage.setItem('gm.lang', 'en');
      // Nothing is playing until the transport's play button is pressed, which
      // is what makes the bar ask for the envelope of the track it restored.
      localStorage.setItem(
        'gm.queueState',
        JSON.stringify({
          queue: rows.map((row) => ({
            id: row.id,
            title: row.title,
            artist: row.artist,
            album: row.album,
            duration: row.duration,
          })),
          index: 0,
          mode: queueMode,
          artist: 'Ado',
          order: tracks.map((_, index) => index),
        }),
      );

      // Tauri hands the webview a callback id per listener; emitting an event is
      // calling the callback that id belongs to.
      const callbacks = new Map<number, (message: unknown) => void>();
      const handlers: Record<string, number> = {};
      let nextId = 1;
      w['__eventHandlers'] = handlers;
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
          calls.push({ cmd, args: args ?? {} });
          switch (cmd) {
            case 'plugin:event|listen':
              handlers[String((args ?? {})['event'])] = Number((args ?? {})['handler']);
              return 1;
            case 'list_local_tracks':
              return rows;
            case 'get_local_folder':
              return '/music';
            case 'get_local_ratings':
              return {};
            case 'local_cover':
              return null;
            case 'library_stats':
              return { files: rows.length, bytes: 0, duration_secs: 0 };
            // The engine's answer for a local file: what the transport must get
            // right is *whether* it asks, not what comes back.
            case 'track_waveform':
              // …unless the file is one nothing decodes: that is the `Err` the
              // engine sends, and the transport may not care why.
              if (waveAnswer === 'error') {
                throw new Error('track_waveform: /music/ado-usseewa.flac: unrecognized format');
              }
              return { peaks };
            // The preferences page is gated on this: without it it says
            // "Loading…" forever and the Appearance card never renders.
            case 'system_status':
              return {
                version: 'test',
                config_dir: '/tmp',
                server_url: null,
                server_user: null,
                local_folder: '/music',
                ffmpeg_available: true,
              };
            default:
              return null;
          }
        },
      };
    },
    { tracks: TRACKS, queueMode: mode, peaks: PEAKS, waveAnswer: wave },
  );
}

const callsOf = (page: Page, cmd: string): Promise<Call[]> =>
  page.evaluate(
    (name) =>
      (window as unknown as { __calls: Call[] }).__calls.filter((call) => call.cmd === name),
    cmd,
  );

const emit = (page: Page, event: string, payload: unknown): Promise<void> =>
  page.evaluate(
    ([name, value]) =>
      (window as unknown as { __emit: (event: string, payload: unknown) => void }).__emit(
        name,
        value,
      ),
    [event, payload] as [string, unknown],
  );

/** The transport's slider: the element that owns the gesture, canvas or not. */
const slider = (page: Page) => page.locator('footer.bar .seek .progress');
const waveCanvas = (page: Page) => page.locator('footer.bar .seek .progress app-waveform canvas');
const plainFill = (page: Page) => page.locator('footer.bar .seek .progress .fill');

/** Start the restored queue, as the user would: one click on play. */
async function play(page: Page): Promise<void> {
  await page.locator('footer.bar .controls button.primary').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText('Usseewa');
}

test('a local track asks for its envelope once and paints it', async ({ page }) => {
  await mockIpc(page, 'local');
  await page.goto('/local');
  await play(page);

  // The canvas is the sense of "the bar draws the track's shape"; the plain
  // fill is what it replaced, so it must be gone while the envelope exists.
  await expect(waveCanvas(page)).toBeVisible();
  await expect(plainFill(page)).toHaveCount(0);

  const asked = await callsOf(page, 'track_waveform');
  expect(asked).toHaveLength(1);
  expect(asked[0].args['path']).toBe(USSEEWA);

  // A position tick repaints the played part: it must not re-ask the engine.
  await emit(page, 'player-position', 60_000);
  await expect(slider(page)).toHaveAttribute('aria-valuenow', '60000');
  expect(await callsOf(page, 'track_waveform')).toHaveLength(1);

  // Seeking does not re-decode either.
  await slider(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect.poll(async () => (await callsOf(page, 'seek_to')).length).toBeGreaterThan(0);
  expect(await callsOf(page, 'track_waveform')).toHaveLength(1);

  // A different track asks again…
  await page.locator('footer.bar .controls button[aria-label="Next"]').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText('Gira Gira');
  await expect.poll(async () => (await callsOf(page, 'track_waveform')).length).toBe(2);
  // …and coming back is served from the session cache, not from the file.
  await page.locator('footer.bar .controls button[aria-label="Previous"]').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText('Usseewa');
  await expect(waveCanvas(page)).toBeVisible();
  expect(await callsOf(page, 'track_waveform')).toHaveLength(2);
});

test('a streamed track asks for nothing and keeps the plain bar', async ({ page }) => {
  await mockIpc(page, 'server');
  await page.goto('/local');
  await play(page);

  // The plain bar is the one that always existed: it is still what is painted.
  await expect(plainFill(page)).toHaveCount(1);
  await expect(waveCanvas(page)).toHaveCount(0);

  // Not at play time, not on a position tick, not on a seek.
  await emit(page, 'player-position', 60_000);
  await expect(slider(page)).toHaveAttribute('aria-valuenow', '60000');
  await slider(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect.poll(async () => (await callsOf(page, 'seek_song')).length).toBeGreaterThan(0);
  expect(await callsOf(page, 'track_waveform')).toEqual([]);
});

test('an envelope the engine refuses leaves the plain bar and the transport alive', async ({
  page,
}) => {
  await mockIpc(page, 'local', 'error');
  await page.goto('/local');
  await play(page);

  // The ask happened and failed: degrade to the bar that always existed, and
  // never let the refusal reach the user as a transport error.
  await expect.poll(async () => (await callsOf(page, 'track_waveform')).length).toBe(1);
  await expect(plainFill(page)).toHaveCount(1);
  await expect(waveCanvas(page)).toHaveCount(0);
  await expect(page.locator('footer.bar .meta .error')).toHaveCount(0);

  // Still a working slider, and the refusal is remembered (one try per path).
  await slider(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect
    .poll(async () => (await callsOf(page, 'seek_to')).at(-1)?.args['posMs'])
    .toBe(5_000);
  await page.locator('footer.bar .controls button[aria-label="Next"]').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText('Gira Gira');
  await expect.poll(async () => (await callsOf(page, 'track_waveform')).length).toBe(2);
  await page.locator('footer.bar .controls button[aria-label="Previous"]').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText('Usseewa');
  expect(await callsOf(page, 'track_waveform')).toHaveLength(2);
});

test('the slider keeps its role, its keys and its hit area under the canvas', async ({
  page,
}) => {
  await mockIpc(page, 'local');
  await page.goto('/local');
  await play(page);
  await expect(waveCanvas(page)).toBeVisible();

  // The canvas is paint only: the element that owns the gesture is untouched.
  await expect(slider(page)).toHaveAttribute('role', 'slider');
  await expect(slider(page)).toHaveAttribute('tabindex', '0');
  await expect(slider(page)).toHaveAttribute('aria-label', 'Playback position');
  expect(await slider(page).evaluate((el) => el.hasAttribute('data-claims-arrow-keys'))).toBe(
    true,
  );
  // The strip never steals a click from the bar it sits in.
  expect(await waveCanvas(page).evaluate((el) => getComputedStyle(el).pointerEvents)).toBe('none');

  await slider(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect
    .poll(async () => (await callsOf(page, 'seek_to')).at(-1)?.args['posMs'])
    .toBe(5_000);

  // A click lands on the slider, not on the canvas: half the bar ≈ half the track.
  const box = await slider(page).boundingBox();
  expect(box).not.toBeNull();
  if (!box) {
    return;
  }
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await expect
    .poll(async () => (await callsOf(page, 'seek_to')).at(-1)?.args['posMs'] as number)
    .toBeGreaterThan(90_000);
});

test('Appearance chooses the wave or the plain bar, live', async ({ page }) => {
  // S1: the envelope is a preference, not a law — and switching it must not
  // re-decode the file (the session cache already has its peaks).
  await mockIpc(page, 'local');
  await page.goto('/local');
  await play(page);
  await expect(waveCanvas(page)).toBeVisible();
  expect(await callsOf(page, 'track_waveform')).toHaveLength(1);

  await page.locator('.menu-root', { hasText: /File|Archivo/ }).click();
  await page.locator('.menu-item', { hasText: /Preferences|Preferencias/ }).click();
  const prefs = page.locator('.prefs-dialog');
  await expect(prefs).toBeVisible();
  await prefs.locator('.pref-cat', { hasText: /Appearance|Apariencia/ }).click();

  const shape = prefs.locator('select[aria-label="Playback bar"]');
  await expect(shape).toHaveValue('wave');
  await shape.selectOption('plain');

  // The transport falls back to the bar that always existed…
  await expect(plainFill(page)).toHaveCount(1);
  await expect(waveCanvas(page)).toHaveCount(0);
  expect(await page.evaluate(() => localStorage.getItem('gm.waveBar'))).toBe('0');

  // …and coming back paints the cached envelope without asking again.
  await shape.selectOption('wave');
  await expect(waveCanvas(page)).toBeVisible();
  await expect(plainFill(page)).toHaveCount(0);
  expect(await callsOf(page, 'track_waveform')).toHaveLength(1);
});
