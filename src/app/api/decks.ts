import { Injectable, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/**
 * The DJ decks' IPC surface (Rust: `player/deck.rs` plus the `deck_*`
 * commands).
 *
 * The engine, not this client, owns the truth: a platter is drawn from the
 * last `deck-state` it reported, never from a copy kept here. That matters
 * beyond tidiness — the engine drops both decks when the output device is
 * reopened or exclusive mode is enabled, and only the event can tell the view
 * that a track it loaded a second ago is gone. A rejected command (a missing
 * file, exclusive output) has no event to announce it, so it lands in the same
 * `error` field: a platter never fails silently.
 */

/** Which platter. The engine names them `"A"` and `"B"` (`Deck::parse`). */
export type DeckId = 'A' | 'B';

/** Both platters, in the order the DJ surface draws them. */
export const DECK_IDS: readonly DeckId[] = ['A', 'B'];

/** The Rust `Playing` payload: the track's identity for the platter. */
export interface DeckMeta {
  /** For a local deck this is the file path (`play_local_track` does the same). */
  song_id: string;
  title: string;
  artist?: string | null;
}

/**
 * One `deck-state` event, exactly as `DeckStatus` serializes it.
 *
 * The struct carries no serde rename, so these keys stay snake_case on the
 * wire — they are not the camelCase arguments the commands take.
 */
export interface DeckState {
  id: DeckId;
  /** What the platter holds; `null` after a leave or a failed load. */
  meta: DeckMeta | null;
  /** Position in ms; it freezes while paused. */
  position_ms: number;
  paused: boolean;
  /** The platter's own fader, before the crossfader and the master volume. */
  gain: number;
  /** The position both decks are mixed with (0 = A, 1 = B). */
  crossfader: number;
  /** What the platter contributes right now: fader × curve × master. */
  effective_gain: number;
  /** Why the last load failed; cleared by the next load and by leaving. */
  error: string | null;
  /** Low-shelf attenuation on this platter: 0 dB is a hard bypass. */
  bass_cut_db: number;
}

/** An empty platter: nothing loaded, silent, no error. */
export function idleDeck(id: DeckId, crossfader = 0.5): DeckState {
  return {
    id,
    meta: null,
    position_ms: 0,
    paused: true,
    gain: 1,
    crossfader,
    effective_gain: 0,
    error: null,
    bass_cut_db: 0,
  };
}

/** A Tauri rejection is a plain string; a thrown `Error` is not. */
function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** A fader value in `0..=1`; anything else is the neutral centre. */
function faderValue(value: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0.5;
}

@Injectable({ providedIn: 'root' })
export class Decks {
  /** The last state deck A reported (engine tick, ~4 Hz). */
  readonly a = signal<DeckState>(idleDeck('A'));
  /** The last state deck B reported. */
  readonly b = signal<DeckState>(idleDeck('B'));
  /** A command that belongs to no single platter failed (the fader, leaving). */
  readonly problem = signal<string | null>(null);

  #unlisten: UnlistenFn[] = [];
  #subscribed: Promise<void> | null = null;
  #disposed = false;

  /** The signal of one platter. */
  state(deck: DeckId) {
    return deck === 'A' ? this.a : this.b;
  }

  /**
   * Start listening for `deck-state` (idempotent). The view calls this on
   * entry; leaving the surface tears it down so a closed panel keeps no
   * listener alive.
   */
  start(): void {
    if (this.#subscribed) {
      return;
    }
    // A message from a previous visit is not this visit's problem.
    this.problem.set(null);
    this.#disposed = false;
    this.#subscribed = listen<DeckState>('deck-state', (event) => this.#apply(event.payload))
      .then((off) => {
        // Leaving before `listen` resolved: unsubscribe instead of leaking.
        if (this.#disposed) {
          void off();
          return;
        }
        this.#unlisten.push(off);
      })
      .catch((error) => this.problem.set(message(error)));
  }

  /** Drop the listener; the engine keeps whatever is loaded. */
  stop(): void {
    this.#disposed = true;
    this.#subscribed = null;
    for (const off of this.#unlisten.splice(0)) {
      void off();
    }
  }

  /**
   * Load (replace) what a platter plays. The deck stays paused until `play`,
   * and decoding happens off-thread: a decoder failure arrives on this deck's
   * state with `error` set.
   */
  async load(deck: DeckId, source: string, meta: DeckMeta, startMs = 0): Promise<void> {
    this.problem.set(null);
    try {
      await invoke('deck_load', { deck, source, meta, startMs: Math.max(0, startMs) });
    } catch (error) {
      // Nothing is loaded when the command is refused, so the platter empties.
      this.#failed(deck, error, true);
    }
  }

  async play(deck: DeckId): Promise<void> {
    await this.#command('deck_play', deck, { deck });
  }

  async pause(deck: DeckId): Promise<void> {
    await this.#command('deck_pause', deck, { deck });
  }

  async seek(deck: DeckId, positionMs: number): Promise<void> {
    const position = Math.max(0, Math.round(Number.isFinite(positionMs) ? positionMs : 0));
    await this.#command('deck_seek', deck, { deck, positionMs: position });
  }

  async gain(deck: DeckId, gain: number): Promise<void> {
    await this.#command('deck_gain', deck, { deck, gain: faderValue(gain) });
  }

  /**
   * Low-shelf attenuation for this platter, `-24..=0` dB (0 = bypass).
   *
   * The engine sets the value it is given; a *sweep* is the caller moving it in
   * small steps over time, which is what the transition does.
   */
  async bassCut(deck: DeckId, db: number): Promise<void> {
    const value = Number.isFinite(db) ? Math.min(0, Math.max(-24, db)) : 0;
    await this.#command('deck_bass_cut', deck, { deck, db: value });
  }

  /**
   * Crossfader position in `0..=1`: 0 hears only deck A, 1 only deck B. It is a
   * position, not a transition — a transition is the caller moving it.
   */
  async crossfader(position: number): Promise<void> {
    try {
      await invoke('deck_crossfader', { position: faderValue(position) });
    } catch (error) {
      this.problem.set(message(error));
    }
  }

  /**
   * Leave the DJ surface: both decks stop and give their sinks back. The queue
   * path does not stop them, so this is the only thing that does.
   */
  async leave(): Promise<void> {
    // Stop drawing first: the engine's echo of the leave is not needed, and a
    // late event must not resurrect a platter on a destroyed view.
    this.stop();
    try {
      await invoke('deck_leave');
    } catch (error) {
      this.problem.set(message(error));
    }
    this.a.set(idleDeck('A'));
    this.b.set(idleDeck('B'));
  }

  async #command(cmd: string, deck: DeckId, args: Record<string, unknown>): Promise<void> {
    try {
      await invoke(cmd, args);
    } catch (error) {
      this.#failed(deck, error, false);
    }
  }

  /** Record why a command failed on the platter that owns it. */
  #failed(deck: DeckId, error: unknown, emptied: boolean): void {
    const reason = message(error);
    this.state(deck).update((state) =>
      emptied
        ? {
            ...state,
            meta: null,
            position_ms: 0,
            paused: true,
            effective_gain: 0,
            error: reason,
          }
        : { ...state, error: reason },
    );
  }

  #apply(state: DeckState): void {
    if (this.#disposed || (state?.id !== 'A' && state?.id !== 'B')) {
      return;
    }
    // A serde `Option<String>` arrives as `null`; anything else is a shape we
    // do not know, so keep the field's type instead of trusting it.
    this.state(state.id).set({ ...state, error: state.error ?? null });
  }
}
