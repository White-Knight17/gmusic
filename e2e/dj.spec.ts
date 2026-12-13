import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * The DJ surface (`/dj`): two platters on one crossfader.
 *
 * The engine lives behind the Tauri IPC, so the double below replays its
 * contract: every `deck_*` command is recorded, and the ones that change a
 * platter answer with the `deck-state` event the engine would have emitted.
 * That is what the view draws from — it keeps no copy of "what I loaded" —
 * which is also how a load that fails, or a deck the engine drops when the
 * output device is reopened, still reaches the screen.
 */

interface Call {
  cmd: string;
  args: Record<string, unknown>;
}

const TRACK = (name: string, title: string, artist: string, duration: number) => ({
  path: `/music/${name}.flac`,
  title,
  artist,
  album: 'Kyougen',
  duration,
  track: 1,
  disc: 1,
  year: 2020,
  genre: 'J-Pop',
  album_artist: artist,
});

const TRACKS = [
  TRACK('ado-usseewa', 'Usseewa', 'Ado', 213),
  TRACK('ado-gira', 'Gira Gira', 'Ado', 205),
  TRACK('milet-flare', 'Flare', 'milet', 240),
];

/**
 * Saved device playlists (`list_local_playlists`).
 *
 * `p2` holds a track the library mock does not know on purpose: it is how the
 * spec proves a track came from the deck list and not from the library, since a
 * library roll over three known tracks can never produce that path.
 */
const PLAYLISTS = [
  {
    id: 'p1',
    name: 'Warm up',
    mode: 'Local',
    tracks: [
      { id: '/music/ado-gira.flac', title: 'Gira Gira', artist: 'Ado', duration: 205 },
      { id: '/music/milet-flare.flac', title: 'Flare', artist: 'milet', duration: 240 },
    ],
  },
  {
    id: 'p2',
    name: 'Set opener',
    mode: 'Local',
    tracks: [
      { id: '/music/dj-only.flac', title: 'Only in the list', artist: 'Ado', duration: 210 },
    ],
  },
];

/**
 * Mock the Tauri surface the shell and the DJ view touch at boot, plus the
 * deck commands. `lang` pins the dictionary (the app defaults to Spanish).
 */
async function mockIpc(page: Page, lang: 'en' | 'es' = 'en'): Promise<void> {
  await installPageQuery(page);
  await page.addInitScript(
    ({ tracks, playlists, language }) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: Call[] = [];
      w['__calls'] = calls;

      type Deck = {
        id: string;
        meta: { song_id: string; title: string; artist?: string | null } | null;
        position_ms: number;
        paused: boolean;
        gain: number;
        /** 0 dB is a hard bypass; the view reads it back to keep its cache honest. */
        bass_cut_db?: number;
        crossfader: number;
        effective_gain: number;
        error: string | null;
      };
      const board: Record<string, Deck> = {
        A: { id: 'A', meta: null, position_ms: 0, paused: true, gain: 1, crossfader: 0.5, effective_gain: 0, error: null },
        B: { id: 'B', meta: null, position_ms: 0, paused: true, gain: 1, crossfader: 0.5, effective_gain: 0, error: null },
      };

      // Tauri hands the webview a callback id; the event plugin remembers which
      // id belongs to which event, and emitting is calling that callback.
      const callbacks = new Map<number, (message: unknown) => void>();
      const handlers: Record<string, number> = {};
      let nextId = 1;

      const emitDeck = (payload: Deck) => {
        board[payload.id] = payload;
        const callback = callbacks.get(handlers['deck-state']);
        callback?.({ event: 'deck-state', id: 1, payload });
      };
      const emitBoth = () => {
        emitDeck({ ...board['A'] });
        emitDeck({ ...board['B'] });
      };
      // The spec can push an event the engine would have sent on its own.
      w['__emitDeck'] = (payload: Deck) => emitDeck(payload);
      // Which events the view is actually listening to: a `deck-state` emitted
      // before `listen` resolved is dropped, so the spec waits on this.
      w['__eventHandlers'] = handlers;

      const A = (args: Record<string, unknown>) => board[String(args['deck'])];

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
              return tracks;
            case 'get_local_ratings':
              return {};
            case 'local_cover':
              return null;
            // The engine's envelope (S6). One track answers with peaks, the other
            // with nothing at all: the second is the stream / no-decoder case,
            // and the strip has to fall back to the plain bar instead of
            // painting an empty box.
            case 'track_waveform': {
              const path = String((args ?? {})['path'] ?? '');
              if (!path.includes('ussee')) {
                return null;
              }
              return {
                peaks: Array.from({ length: 64 }, (_, index) => 0.1 + (index % 8) / 8),
                duration_ms: 213000,
                sample_rate: 44100,
                channels: 2,
              };
            }
            case 'deck_load': {
              const deck = A(args ?? {});
              emitDeck({
                ...deck,
                meta: ((args ?? {})['meta'] ?? null) as Deck['meta'],
                position_ms: Number((args ?? {})['startMs'] ?? 0),
                paused: true,
                error: null,
              });
              return null;
            }
            case 'deck_play':
              emitDeck({ ...A(args ?? {}), paused: false });
              return null;
            case 'deck_pause':
              emitDeck({ ...A(args ?? {}), paused: true });
              return null;
            case 'deck_seek':
              emitDeck({ ...A(args ?? {}), position_ms: Number((args ?? {})['positionMs'] ?? 0) });
              return null;
            case 'deck_bass_cut':
              // Instantaneous on the engine side: no interpolation, the caller
              // sweeps. The echo reports the value in force, as the real one does.
              emitDeck({ ...A(args ?? {}), bass_cut_db: Number((args ?? {})['db'] ?? 0) });
              return null;
            case 'deck_crossfader': {
              const position = Number((args ?? {})['position'] ?? 0.5);
              board['A'] = { ...board['A'], crossfader: position };
              board['B'] = { ...board['B'], crossfader: position };
              emitBoth();
              return null;
            }
            case 'deck_leave':
              board['A'] = { id: 'A', meta: null, position_ms: 0, paused: true, gain: 1, crossfader: 0.5, effective_gain: 0, error: null };
              board['B'] = { ...board['A'], id: 'B' };
              emitBoth();
              return null;
            case 'list_local_playlists':
              // A fresh copy per call: the view keeps what it is given.
              return JSON.parse(JSON.stringify(playlists));
            case 'library_stats':
              return { files: tracks.length, bytes: 0, duration_secs: 0 };
            default:
              return null;
          }
        },
      };
      localStorage.setItem('gm.lang', language);
    },
    { tracks: TRACKS, playlists: PLAYLISTS, language: lang },
  );
}

const callsOf = (page: Page, cmd: string): Promise<Call[]> =>
  page.evaluate(
    (name) =>
      (window as unknown as { __calls: Call[] }).__calls.filter((call) => call.cmd === name),
    cmd,
  );

const platter = (page: Page, deck: 'A' | 'B') => page.locator(`.platter[data-deck="${deck}"]`);

/**
 * The view subscribes through the event plugin, which answers asynchronously:
 * until it has, an emitted event has no callback and vanishes. Everything that
 * pushes a `deck-state` from the spec waits for that first.
 */
const listening = (page: Page) =>
  page.waitForFunction(() => {
    const handlers = (window as unknown as { __eventHandlers: Record<string, number> })
      .__eventHandlers;
    return handlers['deck-state'] !== undefined;
  });

test.beforeEach(async ({ page }) => {
  await mockIpc(page);
});

test('draws one platter per deck and the crossfader between them', async ({ page }) => {
  await page.goto('/dj');

  await expect(page.locator('.platter')).toHaveCount(2);
  await expect(platter(page, 'A')).toBeVisible();
  await expect(platter(page, 'B')).toBeVisible();
  await expect(platter(page, 'A')).toContainText('Deck A');
  await expect(platter(page, 'B')).toContainText('Deck B');
  // An empty platter says so instead of showing a dead one.
  await expect(platter(page, 'A')).toContainText('No track');

  const fader = page.locator('.crossfader');
  await expect(fader).toHaveAttribute('min', '0');
  await expect(fader).toHaveAttribute('max', '1');
  await expect(fader).toHaveJSProperty('value', '0.5');

  // Both dictionaries carry the surface's strings: the Spanish one is what the
  // app boots with, so it is the one that must not fall back to a raw key.
  await page.addInitScript(() => localStorage.setItem('gm.lang', 'es'));
  await page.reload();
  await expect(platter(page, 'A')).toContainText('Plato A');
  await expect(platter(page, 'A')).toContainText('Sin tema');
});

test('loading a track into deck A shows it and calls deck_load', async ({ page }) => {
  await page.goto('/dj');

  await platter(page, 'A').locator('input[type="search"]').fill('Usseewa');
  await platter(page, 'A').locator('.rows button').first().click();

  await expect(platter(page, 'A').locator('.title')).toHaveText('Usseewa');
  await expect(platter(page, 'A').locator('.artist')).toHaveText('Ado');

  const loads = await callsOf(page, 'deck_load');
  expect(loads).toHaveLength(1);
  expect(loads[0].args).toEqual({
    deck: 'A',
    source: '/music/ado-usseewa.flac',
    meta: { song_id: '/music/ado-usseewa.flac', title: 'Usseewa', artist: 'Ado' },
    startMs: 0,
  });
});

test('the crossfader sends a 0..1 position', async ({ page }) => {
  await page.goto('/dj');

  await page.locator('.crossfader').fill('0.85');

  const calls = await callsOf(page, 'deck_crossfader');
  expect(calls).toHaveLength(1);
  const position = calls[0].args['position'] as number;
  expect(position).toBeCloseTo(0.85, 5);
  expect(position).toBeGreaterThanOrEqual(0);
  expect(position).toBeLessThanOrEqual(1);
});

test('"transition now" travels the fader to the other end and stops', async ({ page }) => {
  await page.goto('/dj');

  await page.locator('.length input[type="number"]').fill('1');
  await page.locator('.transition button').click();

  // 0.5 is the centre, so the transition goes to deck A's end.
  await page.waitForFunction(() => {
    const calls = (window as unknown as { __calls: Call[] }).__calls;
    const last = [...calls].reverse().find((call) => call.cmd === 'deck_crossfader');
    return last !== undefined && (last.args['position'] as number) === 0;
  });
  // The button is back to its idle label: the timer finished, it did not stick.
  await expect(page.locator('.transition button')).toHaveText('Transition now');
});

test('leaving the view stops both decks', async ({ page }) => {
  await page.goto('/dj');
  await expect(page.locator('.platter')).toHaveCount(2);

  // In-app navigation (the shell's search), not a reload: only the router
  // destroys the view, and a reload skips `ngOnDestroy` entirely.
  await page.locator('.global-search input').fill('ado');
  await page.locator('.global-search input').press('Enter');

  await expect(page.locator('.platter')).toHaveCount(0);
  expect(await callsOf(page, 'deck_leave')).toHaveLength(1);
});

test('a platter that failed to load says why', async ({ page }) => {
  await page.goto('/dj');
  await listening(page);

  await page.evaluate(() => {
    (window as unknown as { __emitDeck: (payload: unknown) => void }).__emitDeck({
      id: 'B',
      meta: null,
      position_ms: 0,
      paused: true,
      gain: 1,
      crossfader: 0.5,
      effective_gain: 0,
      error: 'deck B: /music/broken.flac could not be decoded: unrecognized format',
    });
  });

  const problem = platter(page, 'B').locator('.problem');
  await expect(problem).toBeVisible();
  await expect(problem).toContainText('could not be decoded');
  await expect(platter(page, 'B').locator('.title')).toHaveText('No track');
});

test('a platter the engine empties stops showing a track', async ({ page }) => {
  await page.goto('/dj');

  await platter(page, 'A').locator('input[type="search"]').fill('Flare');
  await platter(page, 'A').locator('.rows button').first().click();
  await expect(platter(page, 'A').locator('.title')).toHaveText('Flare');
  await listening(page);

  // Reopening the output device (or enabling exclusive mode) drops both decks:
  // the view must follow the empty state instead of drawing a dead platter.
  await page.evaluate(() => {
    (window as unknown as { __emitDeck: (payload: unknown) => void }).__emitDeck({
      id: 'A',
      meta: null,
      position_ms: 0,
      paused: true,
      gain: 1,
      crossfader: 0.5,
      effective_gain: 0,
      error: null,
    });
  });

  await expect(platter(page, 'A').locator('.title')).toHaveText('No track');
  await expect(platter(page, 'A').locator('.problem')).toHaveCount(0);
});

/**
 * The state the engine reports a few seconds before the end of `Usseewa`
 * (213 s): inside the pilot's window (transition + margin), still running.
 */
const nearTheEnd = async (page: Page, positionMs = 209_000): Promise<void> => {
  await listening(page);
  await page.evaluate((position) => {
    (window as unknown as { __emitDeck: (payload: unknown) => void }).__emitDeck({
      id: 'A',
      meta: { song_id: '/music/ado-usseewa.flac', title: 'Usseewa', artist: 'Ado' },
      position_ms: position,
      paused: false,
      gain: 1,
      crossfader: 0.5,
      effective_gain: 1,
      error: null,
    });
  }, positionMs);
};

/** Put a known-length track on deck A and start it, as the user would. */
async function playOnDeckA(page: Page): Promise<void> {
  await platter(page, 'A').locator('input[type="search"]').fill('Usseewa');
  await platter(page, 'A').locator('.rows button').first().click();
  await platter(page, 'A').locator('.transport button.main').click();
  await expect(platter(page, 'A')).toContainText('Playing');
}

/**
 * A baseline of the deck commands already issued: the manual load and play of
 * the setup are not the pilot's doing, so the assertions count from here.
 */
async function deckCalls(page: Page): Promise<Record<string, number>> {
  const counts: Record<string, number> = {};
  for (const cmd of ['deck_load', 'deck_play', 'deck_crossfader', 'deck_bass_cut', 'play_local_track']) {
    counts[cmd] = (await callsOf(page, cmd)).length;
  }
  return counts;
}

const since = async (page: Page, cmd: string, from: number): Promise<Call[]> =>
  (await callsOf(page, cmd)).slice(from);

test('the auto pilot is off by default and leaves the platters alone', async ({ page }) => {
  await page.goto('/dj');

  const toggle = page.locator('.mixer input[type="checkbox"]');
  await expect(toggle).not.toBeChecked();

  await playOnDeckA(page);
  await nearTheEnd(page);
  const before = await deckCalls(page);

  // Two pilot ticks would have been enough to act; it is off, so nothing moved.
  await page.waitForTimeout(700);

  expect(await since(page, 'deck_load', before['deck_load'])).toHaveLength(0);
  expect(await since(page, 'deck_crossfader', before['deck_crossfader'])).toHaveLength(0);
  expect(await since(page, 'deck_bass_cut', before['deck_bass_cut'])).toHaveLength(0);
});

test('the pilot loads the idle platter and crosses when the track is ending', async ({ page }) => {
  await page.goto('/dj');
  await playOnDeckA(page);
  await nearTheEnd(page);
  const before = await deckCalls(page);

  await page.locator('.mixer input[type="checkbox"]').check();

  // It chose a track of its own — never the one already on a platter — and it
  // put it on the platter nobody is hearing (B, with the fader at the centre).
  await expect
    .poll(async () => (await callsOf(page, 'deck_load')).length - before['deck_load'])
    .toBeGreaterThan(0);
  const load = (await since(page, 'deck_load', before['deck_load']))[0];
  expect(load.args['deck']).toBe('B');
  expect(load.args['startMs']).toBe(0);
  expect(['/music/ado-gira.flac', '/music/milet-flare.flac']).toContain(load.args['source']);
  const meta = load.args['meta'] as { song_id: string; title: string };

  // A load lands paused by design, so the pilot starts the platter itself.
  await expect
    .poll(async () => (await callsOf(page, 'deck_play')).length - before['deck_play'])
    .toBeGreaterThan(0);
  expect((await since(page, 'deck_play', before['deck_play']))[0].args).toEqual({ deck: 'B' });
  // ... and waits: a platter that has not played a millisecond is not running.
  expect(await since(page, 'deck_crossfader', before['deck_crossfader'])).toHaveLength(0);

  // Only now does the engine report a running clock on B.
  await listening(page);
  await page.evaluate((loaded) => {
    (window as unknown as { __emitDeck: (payload: unknown) => void }).__emitDeck({
      id: 'B',
      meta: loaded,
      position_ms: 900,
      paused: false,
      gain: 1,
      crossfader: 0.5,
      effective_gain: 0.1,
      error: null,
    });
  }, meta);

  // The fader travels toward B, and the bass swap rides along from the start:
  // B is fully cut the moment the cross begins.
  await expect
    .poll(async () => (await callsOf(page, 'deck_crossfader')).length - before['deck_crossfader'])
    .toBeGreaterThan(0);
  const positions = (await since(page, 'deck_crossfader', before['deck_crossfader'])).map(
    (call) => call.args['position'] as number,
  );
  expect(Math.max(...positions)).toBeGreaterThan(0.5);
  expect((await since(page, 'deck_bass_cut', before['deck_bass_cut']))[0].args).toEqual({
    deck: 'B',
    db: -24,
  });

  // S2: the pilot writes to a platter, never to the user's queue.
  expect(await since(page, 'play_local_track', before['play_local_track'])).toHaveLength(0);

  // Grabbing the fader mid-cross stops the travel and leaves both decks flat:
  // the engine holds an instantaneous cut and never un-cuts a deck by itself.
  await page.locator('.crossfader').fill('0.9');
  await expect
    .poll(async () => (await callsOf(page, 'deck_bass_cut')).at(-1)?.args['db'])
    .toBe(0);
});

/**
 * The vinyl: both platters are records made of the loaded cover, and a record
 * only turns while it is playing. `animation-play-state` is what the view
 * switches, so a paused platter freezes at the angle it had instead of jumping
 * back to the top of the turn.
 */
test('the disc turns only while its deck plays', async ({ page }) => {
  await page.goto('/dj');

  const discA = platter(page, 'A').locator('.disc');
  await expect(discA).toBeVisible();
  // 33⅓ rpm: one turn every 1.8 s, and it is a transform, never a layout.
  await expect(discA).toHaveCSS('animation-duration', '1.8s');
  // Angular scopes a component's keyframes, so only the suffix is stable.
  await expect(discA).toHaveCSS('animation-name', /dj-disc-spin$/);
  // Nothing loaded: a still record.
  await expect(discA).toHaveCSS('animation-play-state', 'paused');

  await platter(page, 'A').locator('input[type="search"]').fill('Usseewa');
  await platter(page, 'A').locator('.rows button').first().click();
  // A load lands paused, so the record is still until the user starts it.
  await expect(discA).toHaveCSS('animation-play-state', 'paused');

  await platter(page, 'A').locator('.transport button.main').click();
  await expect(discA).toHaveCSS('animation-play-state', 'running');
  // The other platter has nothing on it and must not turn with it.
  await expect(platter(page, 'B').locator('.disc')).toHaveCSS('animation-play-state', 'paused');

  await platter(page, 'A').locator('.transport button.main').click();
  await expect(discA).toHaveCSS('animation-play-state', 'paused');
});

test('a saved playlist fills that deck list, and rows can go', async ({ page }) => {
  await page.goto('/dj');

  const list = platter(page, 'A').locator('.deck-list');
  await expect(list.locator('.queue li')).toHaveCount(0);
  await expect(list).toContainText('The list is empty');

  await list.locator('select').selectOption('p1');

  await expect(list.locator('.queue li')).toHaveCount(2);
  await expect(list.locator('.queue')).toContainText('Gira Gira');
  await expect(list.locator('.queue')).toContainText('Flare');
  // The prompt goes back to the top: adding again must not look like a state.
  await expect(list.locator('select')).toHaveValue('');

  // A row is loadable into its own platter, and the loaded one is marked.
  await list.locator('.queue li').first().locator('.queue-load').click();
  await expect(platter(page, 'A').locator('.title')).toHaveText('Gira Gira');
  await expect(list.locator('.queue li.loaded')).toHaveCount(1);
  await expect(list.locator('.queue li.loaded')).toContainText('On deck');
  expect((await callsOf(page, 'deck_load')).at(-1)?.args['source']).toBe('/music/ado-gira.flac');

  // Persisted, so switching tabs does not lose the set the user built.
  expect(await page.evaluate(() => localStorage.getItem('gm.djDeckA'))).toContain(
    '/music/ado-gira.flac',
  );

  await list.locator('.queue li').first().locator('.queue-remove').click();
  await expect(list.locator('.queue li')).toHaveCount(1);
  await list.locator('.clear-list').click();
  await expect(list.locator('.queue li')).toHaveCount(0);
  expect(await page.evaluate(() => localStorage.getItem('gm.djDeckA'))).toBe('[]');
});

/**
 * The pilot draws from the deck list before it rolls the library: what the user
 * queued by hand is the running order they asked for.
 */
test('the pilot plays the deck list instead of rolling the library', async ({ page }) => {
  await page.goto('/dj');

  // 'p2' holds a path the library mock does not know, so a library roll can
  // never produce it: this assertion cannot pass by coincidence.
  await platter(page, 'A').locator('.deck-list select').selectOption('p2');
  await expect(platter(page, 'A').locator('.queue li')).toHaveCount(1);

  await playOnDeckA(page);
  await nearTheEnd(page);
  const before = await deckCalls(page);

  await page.locator('.mixer input[type="checkbox"]').check();

  await expect
    .poll(async () => (await callsOf(page, 'deck_load')).length - before['deck_load'])
    .toBeGreaterThan(0);
  const load = (await since(page, 'deck_load', before['deck_load']))[0];
  expect(load.args['deck']).toBe('B');
  expect(load.args['source']).toBe('/music/dj-only.flac');
  expect((load.args['meta'] as { title: string }).title).toBe('Only in the list');

  // Still S2: the deck list is the pilot's source, never the user's queue.
  expect(await since(page, 'play_local_track', before['play_local_track'])).toHaveLength(0);
});

/**
 * Painted pixels of a platter's strip.
 *
 * The canvas *is* the waveform's only observable effect, so the spec reads it
 * back instead of trusting that the component mounted. `-1` means the canvas
 * has no box yet, which fails both assertions loudly rather than passing a
 * "nothing painted" check that was really "nothing measured".
 */
async function paintedPixels(page: Page, deck: 'A' | 'B'): Promise<number> {
  return platter(page, deck)
    .locator('app-waveform canvas')
    .evaluate((node) => {
      const canvas = node as HTMLCanvasElement;
      if (canvas.width < 2 || canvas.height < 2) {
        return -1;
      }
      const context = canvas.getContext('2d');
      if (!context) {
        return -1;
      }
      const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
      let painted = 0;
      for (let index = 3; index < data.length; index += 4) {
        if (data[index] > 0) {
          painted += 1;
        }
      }
      return painted;
    });
}

test('a platter paints the envelope the engine sends (S6)', async ({ page }) => {
  await page.goto('/dj');
  await listening(page);

  await platter(page, 'A').locator('input[type="search"]').fill('Usseewa');
  await platter(page, 'A').locator('.rows button').first().click();
  await expect(platter(page, 'A').locator('.title')).toHaveText('Usseewa');

  const asks = await callsOf(page, 'track_waveform');
  expect(asks).toHaveLength(1);
  expect(asks[0].args).toEqual({ path: '/music/ado-usseewa.flac', buckets: 512 });

  // At position zero nothing has played, so every painted pixel is the
  // envelope itself: a strip with no peaks would be 0 here.
  await expect.poll(() => paintedPixels(page, 'A')).toBeGreaterThan(0);
});

test('without an envelope a platter keeps the plain bar and still seeks (S6)', async ({ page }) => {
  await page.goto('/dj');
  await listening(page);

  await platter(page, 'A').locator('input[type="search"]').fill('Flare');
  await platter(page, 'A').locator('.rows button').first().click();
  await expect(platter(page, 'A').locator('.title')).toHaveText('Flare');

  // The engine answered nothing for this track: at position zero a plain bar
  // has nothing to paint, which is precisely how it differs from an envelope.
  await expect.poll(() => paintedPixels(page, 'A')).toBe(0);

  const strip = platter(page, 'A').locator('.seekbar');
  const box = await strip.boundingBox();
  expect(box, 'the strip has a box').not.toBeNull();
  await strip.click({
    position: { x: Math.round((box?.width ?? 0) / 2), y: Math.round((box?.height ?? 0) / 2) },
  });

  // Half of a 240 s track, from a click on the taller strip: the gesture and
  // the hit target survived the change.
  const seeks = await callsOf(page, 'deck_seek');
  expect(seeks).toHaveLength(1);
  const target = Number(seeks[0].args['positionMs']);
  expect(target).toBeGreaterThan(110_000);
  expect(target).toBeLessThan(130_000);

  // The position the engine echoes back fills the bar.
  await expect.poll(() => paintedPixels(page, 'A')).toBeGreaterThan(0);
});
