import { pickNextTrack, type DjOptions, type DjState, type DjTrack } from './autodj';
import type { DeckId, DeckMeta } from './decks';

/**
 * The auto pilot (S2: "que sientan que hay un dj de fondo y uno no toca nada de
 * su playlist"): decide when the DJ surface should serve the next track by
 * itself, so the music never stops on its own.
 *
 * Three rules shape everything below:
 *
 * 1. **It never touches the queue or the user's playlist.** The pilot reads the
 *    library picker (`autodj.ts`, the same selection rules Auto-DJ uses) and the
 *    two platters; it writes only to a platter. `PlayerService`'s queue belongs
 *    to the user, and a background crossfade that rewrote it would be exactly
 *    the thing S2 promises not to do.
 * 2. **It decides, it does not act.** The view owns the engine, so a load and
 *    the fader travel are returned as a decision and reported back on the next
 *    call (`pending` while a load is in flight, `settled` once the pilot is done
 *    with a track). That keeps the rules pure and testable without a sound card.
 * 3. **It never guesses.** `deck-state` carries no duration, so a platter whose
 *    length this view did not record keeps the pilot idle instead of crossing
 *    into an unknown amount of music.
 */

/** Where the toggle lives; the same `gm.*` family as every other preference. */
export const PILOT_KEY = 'gm.djPilot';

/**
 * How early the pilot starts, on top of the transition length: the load plus
 * the `deck_play` round trip has to fit before the outgoing track ends.
 */
export const PILOT_MARGIN_MS = 1_500;

/** Shorter than this is a jump, not a cross (the view steps the fader at 40 ms). */
export const MIN_RAMP_MS = 400;

/**
 * Deepest bass cut a transition uses, matching the engine's own floor
 * (`MAX_BASS_CUT_DB` in `player/deck.rs`). `0` dB is a hard bypass.
 */
export const BASS_CUT_DB = 24;

export function readPilotEnabled(): boolean {
  return localStorage.getItem(PILOT_KEY) === '1';
}

export function writePilotEnabled(on: boolean): void {
  localStorage.setItem(PILOT_KEY, on ? '1' : '0');
}

/**
 * The part of a `deck-state` the decision reads. A full `DeckState` fits, but a
 * test does not have to build one.
 */
export interface PilotPlatter {
  /** What the platter holds; `null` when nothing is on it. */
  meta: DeckMeta | null;
  /** Position in ms; it freezes while paused. */
  position_ms: number;
  paused: boolean;
  /** Why the last load failed; the pilot stays put instead of retrying. */
  error?: string | null;
}

/** A load the pilot issued that the incoming platter has not confirmed yet. */
export interface PilotPending {
  /** The platter the load went to. */
  deck: DeckId;
  /** The path it was asked to play: the only load allowed on that platter. */
  path: string;
}

export interface PilotInput {
  /** The toggle. Off means no timer, no decisions. */
  enabled: boolean;
  /** Both platters, exactly as the last `deck-state` reported them. */
  decks: Record<DeckId, PilotPlatter>;
  /** How long the view remembers each platter's track to be (0 = unknown). */
  durations: Record<DeckId, number>;
  /** 0 = only deck A is heard, 1 = only deck B, as the fader was left. */
  fader: number;
  /** True while the user holds the fader: the pilot does not move it. */
  dragging: boolean;
  /** Configured transition length in ms. */
  transitionMs: number;
  /** The load in flight, if any (see `PilotPending`). */
  pending: PilotPending | null;
  /** Paths the pilot is already done with: no second load, no second ramp. */
  settled: readonly string[];
  /** What it may choose from (the local library). */
  candidates: DjTrack[];
  /**
   * Each platter's own list, in the order the user built it ("agregar
   * canciones o listas hechas"). Optional: a caller that has no lists behaves
   * exactly as it did before they existed.
   */
  lists?: Partial<Record<DeckId, readonly DjTrack[]>>;
  /** What played, so the pick does not loop the last hour. */
  history: DjState;
  /** The Auto-DJ rules: selection, artist gap, mix bias, ratings. */
  options?: DjOptions;
  /** Injected so the decision is deterministic under test. */
  random?: () => number;
}

export type PilotIdleReason =
  /** The toggle is off. */
  | 'off'
  /** The user has the fader in their hand. */
  | 'dragging'
  /** Neither platter holds a track. */
  | 'no-active-track'
  /** The playing track's length was never recorded: never guess it. */
  | 'unknown-duration'
  /** This track already triggered its cross (or failed): leave it alone. */
  | 'settled'
  /** The platter is paused: the user is listening to something else. */
  | 'paused'
  /** Playing, but not close enough to its end yet. */
  | 'not-near-end'
  /** The next track is loading or not yet really playing. */
  | 'waiting-incoming'
  /** The incoming load failed; the platter carries the engine's error. */
  | 'load-failed'
  /** Nothing left to choose from. */
  | 'no-candidates';

export type PilotAction =
  | { kind: 'idle'; reason: PilotIdleReason }
  /** Fill this platter with this track (`deck_load` + `deck_play`). */
  | { kind: 'load-next'; deck: DeckId; track: DjTrack }
  /** Travel the fader to `incoming` over `lengthMs`, from `from` to `to`. */
  | { kind: 'ramp'; incoming: DeckId; from: number; to: number; lengthMs: number };

/** The platter on the other side of the fader. */
export function otherDeck(deck: DeckId): DeckId {
  return deck === 'A' ? 'B' : 'A';
}

/**
 * Both sides, in the order a decision reads them.
 *
 * Deliberately not imported from `decks.ts`: this module is pure policy and
 * must stay loadable without the Angular/Tauri client (see the unit spec).
 */
const SIDES: readonly DeckId[] = ['A', 'B'];

function clampFader(value: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0.5;
}

function remainingMs(input: PilotInput, deck: DeckId): number {
  const durationMs = Math.max(0, input.durations[deck] ?? 0);
  const position = Math.max(0, input.decks[deck]?.position_ms ?? 0);
  return Math.max(0, durationMs - position);
}

/**
 * The next row of the deck lists the mix has not used yet.
 *
 * The user's own running order ("agregar canciones o listas hechas") wins over
 * a random library pick: what they wrote down is a better answer to "what plays
 * next" than a reel of the library. The search walks the **outgoing** deck's
 * list first and then the other one, because both lists are queues for the same
 * booth — a playlist dropped on A keeps flowing after the mix moved to B.
 *
 * A row is skipped when it already played, when the pilot already handled it, or
 * when it is (or is about to be) on a platter: the point of a list is that every
 * row plays once, not that a row can be loaded twice.
 */
function nextFromLists(input: PilotInput, order: readonly DeckId[]): DjTrack | null {
  const lists = input.lists ?? {};
  const taken = new Set<string>(input.settled);
  for (const path of input.history.recentPaths) {
    taken.add(path);
  }
  for (const deck of SIDES) {
    const path = input.decks[deck]?.meta?.song_id;
    if (path) {
      taken.add(path);
    }
  }
  if (input.pending) {
    taken.add(input.pending.path);
  }
  for (const deck of order) {
    for (const track of lists[deck] ?? []) {
      if (track?.path && !taken.has(track.path)) {
        return track;
      }
    }
  }
  return null;
}

/**
 * Why this platter is not the one running out, or `null` when it is.
 *
 * The checks are ordered by how final they are: no track at all, a track whose
 * length nobody recorded, a track the pilot already handled, a paused track —
 * only then the interesting one, "close enough to the end to start the next".
 */
function ending(
  input: PilotInput,
  deck: DeckId,
  transitionMs: number,
): PilotIdleReason | null {
  const platter = input.decks[deck];
  const path = platter?.meta?.song_id ?? '';
  if (!path) {
    return 'no-active-track';
  }
  if (!(Math.max(0, input.durations[deck] ?? 0) > 0)) {
    return 'unknown-duration';
  }
  if (input.settled.includes(path)) {
    return 'settled';
  }
  if (platter.paused) {
    return 'paused';
  }
  return remainingMs(input, deck) <= transitionMs + PILOT_MARGIN_MS ? null : 'not-near-end';
}

/**
 * Is this platter really playing, or does it only say it holds a track?
 *
 * A load arrives paused and its clock starts only once `deck_play` took effect,
 * so `!paused && position_ms > 0` is the engine's own "audio is running" state.
 * A known length must still have something left on it, otherwise the platter ran
 * out and crossing to it would fade into silence.
 */
function advancing(
  platter: PilotPlatter | undefined,
  path: string | null,
  durationMs: number,
): boolean {
  if (!platter?.meta) {
    return false;
  }
  if (path !== null && platter.meta.song_id !== path) {
    return false;
  }
  if (platter.paused || !(platter.position_ms > 0)) {
    return false;
  }
  return !(durationMs > 0) || durationMs - platter.position_ms > MIN_RAMP_MS;
}

/** Decide what the pilot should do next. Pure: no IPC, no timers, no clock. */
export function pilotDecision(input: PilotInput): PilotAction {
  if (!input.enabled) {
    return { kind: 'idle', reason: 'off' };
  }
  // The fader is the user's while they hold it. The next tick picks the job up
  // again if the transition is still due.
  if (input.dragging) {
    return { kind: 'idle', reason: 'dragging' };
  }

  const transitionMs = Math.max(MIN_RAMP_MS, Math.round(input.transitionMs || 0));
  // What the room hears comes first. A fader left dead centre (a freshly opened
  // surface) still lets an ending platter decide, which is how the pilot starts
  // without the user touching the knob.
  const order: DeckId[] = input.fader >= 0.5 ? ['B', 'A'] : ['A', 'B'];

  // Keep the verdict of the side the room hears, so an idle pilot says
  // something useful ("no duration") instead of the other platter's state.
  let reason: PilotIdleReason = 'no-active-track';
  let outgoing: DeckId | null = null;
  for (const deck of order) {
    const verdict = ending(input, deck, transitionMs);
    if (verdict === null) {
      outgoing = deck;
      break;
    }
    if (deck === order[0]) {
      reason = verdict;
    }
  }
  if (!outgoing) {
    return { kind: 'idle', reason };
  }

  const incomingId = otherDeck(outgoing);
  const incoming = input.decks[incomingId];
  // A stale pending (the fader moved to the other side) is not this load's.
  const pending = input.pending?.deck === incomingId ? input.pending : null;

  // The engine refused the load: stay on the current deck. The platter already
  // shows the engine's error, and retrying every tick would bury it.
  if (pending && incoming?.error) {
    return { kind: 'idle', reason: 'load-failed' };
  }

  if (pending) {
    if (!advancing(incoming, pending.path, input.durations[incomingId] ?? 0)) {
      return { kind: 'idle', reason: 'waiting-incoming' };
    }
  } else if (
    !advancing(incoming, null, input.durations[incomingId] ?? 0)
  ) {
    // The user's lists first, the library only when they are done: a deck with
    // nothing queued must keep behaving like the plain Auto-DJ picker.
    const track =
      nextFromLists(input, [outgoing, incomingId]) ??
      pickNextTrack(input.candidates, input.history, input.options ?? {}, input.random);
    if (!track) {
      return { kind: 'idle', reason: 'no-candidates' };
    }
    return { kind: 'load-next', deck: incomingId, track };
  }

  // Cross before the outgoing track ends, not after it went quiet: a remaining
  // time shorter than the configured length shortens the travel, never skips it.
  const left = remainingMs(input, outgoing);
  return {
    kind: 'ramp',
    incoming: incomingId,
    from: clampFader(input.fader),
    to: incomingId === 'B' ? 1 : 0,
    lengthMs: Math.min(transitionMs, Math.max(MIN_RAMP_MS, left)),
  };
}

/**
 * The fader's position `elapsedMs` into a travel from `from` to `to` over
 * `lengthMs`.
 *
 * The clock is a parameter, not `Date.now()`: the caller owns time, so the
 * travel is testable and two ramps can never disagree about what "now" is.
 */
export function faderAt(from: number, to: number, elapsedMs: number, lengthMs: number): number {
  const start = clampFader(from);
  const target = clampFader(to);
  const progress = lengthMs > 0 ? Math.min(1, Math.max(0, elapsedMs / lengthMs)) : 1;
  return start + (target - start) * progress;
}

/**
 * The bass cut a deck carries `progress` of the way through a cross, where the
 * deck in question is the one handing the low end over.
 *
 * Two rules, both from S4 (a crossfade that sounds like a DJ, no FX chain):
 *
 * - The outgoing record loses its lows over the **first half** and the incoming
 *   one (which the view feeds `bassCutAt(1 - progress)`) gets them back over the
 *   **second half**. The handover therefore lands on the midpoint: at no point
 *   do two kicks fight for the same low end, and the bass never simply vanishes
 *   for the length of the transition.
 * - Both ends are exactly `0` dB, so this curve on its own can never leave a
 *   deck cut. Anything that aborts a ramp still restores `0` explicitly: the
 *   engine holds an instantaneous value and will not un-cut a deck by itself.
 */
export function bassCutAt(progress: number, maxDb: number = BASS_CUT_DB): number {
  const p = Number.isFinite(progress) ? Math.min(1, Math.max(0, progress)) : 0;
  const cut = -Math.abs(maxDb) * Math.min(1, p * 2);
  // `-0` would read as "moved" against a cached `0` and burn an IPC call.
  return cut === 0 ? 0 : cut;
}
