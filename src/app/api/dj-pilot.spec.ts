import { beforeEach, describe, expect, it } from 'vitest';
import type { DjTrack } from './autodj';
import {
  BASS_CUT_DB,
  MIN_RAMP_MS,
  PILOT_MARGIN_MS,
  bassCutAt,
  faderAt,
  pilotDecision,
  readPilotEnabled,
  writePilotEnabled,
  type PilotInput,
  type PilotPending,
  type PilotPlatter,
} from './dj-pilot';

/**
 * The auto pilot decides; it never acts. Every case below is one of the rules
 * the feature promised: trigger at the end of the track, never load twice,
 * never cross before the incoming platter really plays, never guess a length,
 * never touch the fader the user is holding.
 */

const track = (path: string, artist = 'Ado', album = 'Kyougen'): DjTrack => ({
  path,
  title: path,
  artist,
  album,
  genre: 'J-Pop',
  duration: 200,
});

const empty = (): PilotPlatter => ({
  meta: null,
  position_ms: 0,
  paused: true,
  error: null,
});

/** A platter holding `path`, playing, with its clock at `positionMs`. */
const playing = (path: string, positionMs: number, artist = 'Ado'): PilotPlatter => ({
  meta: { song_id: path, title: path, artist },
  position_ms: positionMs,
  paused: false,
  error: null,
});

const DURATION = 200_000;
const TRANSITION = 6_000;
/** Position at which the deck is exactly inside the trigger window. */
const TRIGGER_AT = DURATION - TRANSITION - PILOT_MARGIN_MS;

const base = (over: Partial<PilotInput> = {}): PilotInput => ({
  enabled: true,
  decks: { A: empty(), B: empty() },
  durations: { A: DURATION, B: 0 },
  fader: 0,
  dragging: false,
  transitionMs: TRANSITION,
  pending: null,
  settled: [],
  candidates: [track('/next')],
  history: { recentArtists: [], recentGenres: [], recentPaths: [] },
  options: {},
  random: () => 0,
  ...over,
});

beforeEach(() => localStorage.clear());

describe('pilotDecision', () => {
  it('does nothing while the pilot is off', () => {
    const decision = pilotDecision(
      base({ enabled: false, decks: { A: playing('/a', TRIGGER_AT), B: empty() } }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'off' });
  });

  it('triggers as soon as the active deck enters the last transition plus margin', () => {
    const decision = pilotDecision(
      base({ decks: { A: playing('/a', TRIGGER_AT), B: empty() } }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/next') });
  });

  it('stays idle a millisecond before that window', () => {
    const decision = pilotDecision(
      base({ decks: { A: playing('/a', TRIGGER_AT - 1), B: empty() } }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'not-near-end' });
  });

  it('fills the platter the room is NOT hearing', () => {
    // The fader sits on B, so B is the one running out and A gets the next track.
    const decision = pilotDecision(
      base({
        fader: 1,
        decks: { A: empty(), B: playing('/b', TRIGGER_AT) },
        durations: { A: 0, B: DURATION },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'A', track: track('/next') });
  });

  it('stays idle without a known duration instead of guessing', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', DURATION - 1_000), B: empty() },
        durations: { A: 0, B: 0 },
      }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'unknown-duration' });
  });

  it('stays idle while the active deck is paused', () => {
    const decision = pilotDecision(
      base({ decks: { A: { ...playing('/a', TRIGGER_AT), paused: true }, B: empty() } }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'paused' });
  });

  it('never loads a second track while the first one is on its way', () => {
    const near = playing('/a', TRIGGER_AT);
    const first = pilotDecision(base({ decks: { A: near, B: empty() } }));
    expect(first).toEqual({ kind: 'load-next', deck: 'B', track: track('/next') });

    // The view recorded the load it issued; the engine has not echoed it yet.
    const pending: PilotPending = { deck: 'B', path: '/next' };
    expect(pilotDecision(base({ decks: { A: near, B: empty() }, pending }))).toEqual({
      kind: 'idle',
      reason: 'waiting-incoming',
    });

    // The load landed, but a load is paused: still nothing to do.
    const landed = { ...empty(), meta: { song_id: '/next', title: '/next', artist: 'Ado' } };
    expect(pilotDecision(base({ decks: { A: near, B: landed }, pending }))).toEqual({
      kind: 'idle',
      reason: 'waiting-incoming',
    });
  });

  it('waits for the incoming platter to be really playing before crossing', () => {
    const near = playing('/a', TRIGGER_AT);
    const pending: PilotPending = { deck: 'B', path: '/next' };

    // `deck_play` was issued but the clock has not moved yet.
    expect(
      pilotDecision(base({ decks: { A: near, B: playing('/next', 0) }, pending })),
    ).toEqual({ kind: 'idle', reason: 'waiting-incoming' });

    // A running clock is the proof, and then the cross is ready.
    expect(
      pilotDecision(base({ decks: { A: near, B: playing('/next', 400) }, pending })),
    ).toEqual({ kind: 'ramp', incoming: 'B', from: 0, to: 1, lengthMs: TRANSITION });
  });

  it('crosses to a track the user already cued, without loading anything', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: playing('/b', 1_000) },
        durations: { A: DURATION, B: 180_000 },
        candidates: [],
      }),
    );
    expect(decision).toEqual({ kind: 'ramp', incoming: 'B', from: 0, to: 1, lengthMs: TRANSITION });
  });

  it('never ramps while the user has the fader in their hand', () => {
    const decision = pilotDecision(
      base({
        dragging: true,
        decks: { A: playing('/a', TRIGGER_AT), B: playing('/b', 900) },
        durations: { A: DURATION, B: 180_000 },
      }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'dragging' });
  });

  it('stays on the current deck when the incoming track failed to load', () => {
    const pending: PilotPending = { deck: 'B', path: '/broken' };
    const decision = pilotDecision(
      base({
        decks: {
          A: playing('/a', TRIGGER_AT),
          B: { ...empty(), error: 'deck B: /broken could not be decoded: unrecognized format' },
        },
        pending,
      }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'load-failed' });
  });

  it('does not act twice for a track it already settled', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: playing('/b', 900) },
        durations: { A: DURATION, B: 180_000 },
        settled: ['/a'],
      }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'settled' });
  });

  it('does not cross to a platter that already ran out', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: playing('/b', 180_000) },
        durations: { A: DURATION, B: 180_000 },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/next') });
  });

  it('says so when the library has nothing left to offer', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: empty() },
        candidates: [track('/played')],
        history: { recentArtists: [], recentGenres: [], recentPaths: ['/played'] },
      }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'no-candidates' });
  });

  it('picks with the Auto-DJ rules instead of a second picker', () => {
    // Gap 2: the artist that played before the current one cannot come back yet.
    const decision = pilotDecision(
      base({
        decks: { A: playing('/m', TRIGGER_AT, 'milet'), B: empty() },
        candidates: [track('/ado2', 'Ado'), track('/kami', 'Kami')],
        history: { recentArtists: ['Ado', 'milet'], recentGenres: [], recentPaths: ['/ado1', '/m'] },
        options: { separation: 2 },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/kami', 'Kami') });
  });

  it('honours the higher-rated mode', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: empty() },
        candidates: [track('/meh'), track('/star')],
        history: { recentArtists: [], recentGenres: [], recentPaths: ['/a'] },
        options: { selection: 'higher-rated', ratings: { '/meh': 1, '/star': 5 } },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/star') });
  });

  it('shortens the cross to what the outgoing track has left', () => {
    const left = 2_000;
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', DURATION - left), B: playing('/b', 900) },
        durations: { A: DURATION, B: 180_000 },
      }),
    );
    expect(decision).toMatchObject({ kind: 'ramp', lengthMs: left });
  });

  it('never turns the last instant into a jump', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', DURATION - 100), B: playing('/b', 900) },
        durations: { A: DURATION, B: 180_000 },
      }),
    );
    expect(decision).toMatchObject({ kind: 'ramp', lengthMs: MIN_RAMP_MS });
  });
});

describe('the deck lists come before the library', () => {
  // The user builds a running order per platter ("agregar canciones o listas
  // hechas"). A list the user wrote is a better answer to "what plays next"
  // than a random pick, so it wins while it still has an unplayed row.

  it('loads the next unplayed row of the outgoing deck list', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: empty() },
        candidates: [track('/library')],
        // `/a` is on a platter, so the first row the pilot may use is the next one.
        lists: { A: [track('/a'), track('/a2')], B: [] },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/a2') });
  });

  it('reads the list of the deck the room actually hears', () => {
    const decision = pilotDecision(
      base({
        fader: 1,
        decks: { A: empty(), B: playing('/b', TRIGGER_AT) },
        durations: { A: 0, B: DURATION },
        candidates: [track('/library')],
        lists: { A: [track('/a2')], B: [track('/b2')] },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'A', track: track('/b2') });
  });

  it('skips rows that already played or that the pilot already handled', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: empty() },
        lists: { A: [track('/old'), track('/handled'), track('/fresh')] },
        history: {
          recentArtists: [],
          recentGenres: [],
          recentPaths: ['/a', '/old'],
        },
        settled: ['/handled'],
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/fresh') });
  });

  it('continues with the other deck list once the outgoing one runs out', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: empty() },
        candidates: [track('/library')],
        // Only the row already playing is left on A, so B hands over its own.
        lists: { A: [track('/a')], B: [track('/b2')] },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/b2') });
  });

  it('falls back to the library when both lists are exhausted', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: empty() },
        candidates: [track('/library')],
        lists: { A: [], B: [] },
      }),
    );
    expect(decision).toEqual({ kind: 'load-next', deck: 'B', track: track('/library') });
  });

  it('still says so when the lists and the library are both empty', () => {
    const decision = pilotDecision(
      base({
        decks: { A: playing('/a', TRIGGER_AT), B: empty() },
        candidates: [],
        lists: { A: [track('/a')], B: [] },
      }),
    );
    expect(decision).toEqual({ kind: 'idle', reason: 'no-candidates' });
  });
});

describe('faderAt', () => {
  it('travels between the two ends on the injected clock', () => {
    expect(faderAt(0, 1, 0, 1_000)).toBe(0);
    expect(faderAt(0, 1, 500, 1_000)).toBeCloseTo(0.5, 6);
    // Past the end it stops at the destination instead of overshooting.
    expect(faderAt(0, 1, 1_500, 1_000)).toBe(1);
    expect(faderAt(1, 0, 250, 1_000)).toBeCloseTo(0.75, 6);
    // A clock before the start is still the start.
    expect(faderAt(0, 1, -50, 1_000)).toBe(0);
    // No length at all is a jump, not a division by zero.
    expect(faderAt(0, 1, 500, 0)).toBe(1);
  });
});

describe('bassCutAt', () => {
  it('leaves the low end alone when the deck owns it', () => {
    expect(bassCutAt(0)).toBe(0);
  });

  it('sweeps the outgoing lows out in a straight line through the first half', () => {
    expect(bassCutAt(0.125)).toBeCloseTo(-BASS_CUT_DB * 0.25, 6);
    expect(bassCutAt(0.25)).toBeCloseTo(-BASS_CUT_DB / 2, 6);
  });

  it('has taken the bass from the outgoing record by the handover', () => {
    // The swap lands on the midpoint: from there the outgoing has no bass to
    // fight the incoming one with.
    expect(bassCutAt(0.5)).toBe(-BASS_CUT_DB);
    expect(bassCutAt(0.75)).toBe(-BASS_CUT_DB);
    expect(bassCutAt(1)).toBe(-BASS_CUT_DB);
  });

  it('gives the incoming platter the mirror image', () => {
    // The view reads `bassCutAt(1 - progress)` for the deck taking over: fully
    // cut while the fader is still on the other side, flat when it owns the mix.
    expect(bassCutAt(1)).toBe(-BASS_CUT_DB);
    expect(bassCutAt(1 - 0.25)).toBe(-BASS_CUT_DB);
    expect(bassCutAt(1 - 0.75)).toBeCloseTo(-BASS_CUT_DB / 2, 6);
    expect(bassCutAt(1 - 1)).toBe(0);
  });

  it('clamps, never boosts, and always ends flat', () => {
    expect(bassCutAt(-1)).toBe(0);
    expect(bassCutAt(4)).toBe(-BASS_CUT_DB);
    expect(bassCutAt(Number.NaN)).toBe(0);
    // Neither end of the curve is a boost, and a zero range stays zero.
    expect(bassCutAt(0.5, 0)).toBe(0);
    expect(bassCutAt(0.5, 6)).toBe(-6);
  });
});

describe('the pilot toggle', () => {
  it('is off until the user turns it on, and remembers that', () => {
    expect(readPilotEnabled()).toBe(false);

    writePilotEnabled(true);
    expect(localStorage.getItem('gm.djPilot')).toBe('1');
    expect(readPilotEnabled()).toBe(true);

    writePilotEnabled(false);
    expect(localStorage.getItem('gm.djPilot')).toBe('0');
    expect(readPilotEnabled()).toBe(false);
  });
});
