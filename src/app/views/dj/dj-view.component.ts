import {
  Component,
  HostListener,
  OnDestroy,
  type WritableSignal,
  computed,
  effect,
  inject,
  signal,
} from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { logOnce } from '../../api/diagnostics';
import { DECK_IDS, Decks, type DeckId, type DeckState } from '../../api/decks';
import { pushRecent, type DjState, type DjTrack } from '../../api/autodj';
import {
  BASS_CUT_DB,
  bassCutAt,
  faderAt,
  otherDeck,
  pilotDecision,
  readPilotEnabled,
  writePilotEnabled,
  type PilotAction,
  type PilotIdleReason,
  type PilotPending,
} from '../../api/dj-pilot';
import { LocalApi, LocalPlaylistsApi, type LocalPlaylist, type LocalTrack } from '../../api/local';
import { sharedLibraryCache } from '../../api/local-library-cache';
import { PlayerService } from '../../api/player';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { formatMs } from '../../ui/format';
import { WaveformComponent } from '../../ui/waveform.component';

/** Transition length, remembered between sessions like every other preference. */
const TRANSITION_KEY = 'gm.djTransition';
const TRANSITION_MIN = 1;
const TRANSITION_MAX = 20;
const TRANSITION_DEFAULT = 6;
/** The fader ramp: 40 ms keeps the travel smooth without flooding IPC. */
const RAMP_MS = 40;
/** Keystrokes are cheap, the paged query is not. */
const SEARCH_DEBOUNCE_MS = 180;
/** Results per picker: these are small loaders, not library browsers. */
const SEARCH_LIMIT = 8;
/**
 * Artwork keeps its thumbnail size: the disc paints at 156 CSS px, so a 192 px
 * cover is never upscaled and the loss the user saw on a full-size panel cover
 * cannot show up on the record.
 */
const PLATTER_PX = 192;
/**
 * Buckets asked of the engine for a platter's envelope (S6). The strip has about
 * 200 columns at the booth's width, so this is more resolution than the screen
 * has: the frontend folds it down instead of asking again on every resize.
 */
const WAVE_BUCKETS = 512;
/** The pilot looks at the decks four times a second (`deck-state` runs at ~4 Hz). */
const PILOT_TICK_MS = 250;
/** A key repeat on the fader has no release event: the hold lapses instead. */
const FADER_LAPSE_MS = 700;
/** How many tracks the pilot remembers as "already played". */
const PILOT_HISTORY = 60;
const PILOT_ARTIST_HISTORY = 20;

/**
 * Bass cuts travel in 0.1 dB steps: fine enough to hear as a sweep, coarse
 * enough that a 6 s cross does not flood the IPC.
 */
function roundDb(db: number): number {
  const value = Math.min(0, Math.max(-BASS_CUT_DB, db));
  return Math.round(value * 10) / 10;
}

/** One platter's loader: what was typed, what it found, why it failed. */
interface PickerState {
  text: string;
  rows: LocalTrack[];
  busy: boolean;
  error: string | null;
}

/**
 * One row of a platter's own list: what the user queued by hand (a song from
 * the picker or a whole saved playlist). Enough to show it and to load it, and
 * nothing else is stored, so a corrupt or old entry cannot break the surface.
 */
interface DeckRow {
  path: string;
  title: string;
  artist: string;
  /** Seconds, like `LocalTrack.duration`. */
  duration: number;
}

/** Each platter keeps its list across visits: a set is not built in one tab. */
const DECK_LIST_KEY: Record<DeckId, string> = { A: 'gm.djDeckA', B: 'gm.djDeckB' };

const EMPTY_PICKER: PickerState = { text: '', rows: [], busy: false, error: null };

function rowOf(track: LocalTrack): DeckRow {
  return {
    path: track.path,
    title: track.title,
    artist: track.artist ?? '',
    duration: Math.max(0, Math.round(Number(track.duration) || 0)),
  };
}

/**
 * Read a stored list, dropping anything that could not be loaded or drawn.
 * A hand-edited or half-written value must empty the list, not the surface.
 */
function readDeckList(deck: DeckId): DeckRow[] {
  try {
    const raw = localStorage.getItem(DECK_LIST_KEY[deck]);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    if (!Array.isArray(parsed)) {
      return [];
    }
    return parsed.flatMap((entry: unknown) => {
      const row = entry as Partial<DeckRow> | null;
      if (!row || typeof row.path !== 'string' || !row.path) {
        return [];
      }
      return [
        {
          path: row.path,
          title: typeof row.title === 'string' && row.title ? row.title : row.path,
          artist: typeof row.artist === 'string' ? row.artist : '',
          duration: Number.isFinite(row.duration) ? Math.max(0, Number(row.duration)) : 0,
        },
      ];
    });
  } catch {
    return [];
  }
}

function clampTransition(value: number): number {
  return Math.min(TRANSITION_MAX, Math.max(TRANSITION_MIN, Math.round(value)));
}

/**
 * An envelope the strip can trust: numbers, in `0..=1`.
 *
 * The engine normalizes, but a wire is not a promise: `null`, a string or a
 * `NaN` from an older build would otherwise paint nothing at all (and `NaN`
 * into `fillRect` silently drops the whole column).
 */
function cleanPeaks(value: unknown): readonly number[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value
    .filter((sample): sample is number => typeof sample === 'number' && Number.isFinite(sample))
    .map((sample) => Math.min(1, Math.max(0, sample)));
}

function storedTransition(): number {
  const saved = Number(localStorage.getItem(TRANSITION_KEY));
  return Number.isFinite(saved) && saved > 0 ? clampTransition(saved) : TRANSITION_DEFAULT;
}

/**
 * The DJ surface: two platters and one crossfader between them.
 *
 * Everything a platter shows comes from the engine's `deck-state` event (see
 * `api/decks.ts`), so the view needs no "is it still loaded?" bookkeeping: when
 * the output device is reopened or exclusive mode takes the mixer away, the
 * engine drops both decks and the platters empty themselves.
 *
 * Leaving the view is the only thing that stops the decks — the queue path
 * never touches them — so `ngOnDestroy` calls `leave`.
 *
 * The auto pilot lives here as well, because it is glue and not policy: the
 * rules are `api/dj-pilot.ts` (pure), the engine is `Decks`, and this class is
 * the only thing allowed to act. It chooses its own tracks and writes only to a
 * platter: `PlayerService`'s queue is the user's, and S2 promises the pilot
 * never touches it.
 */
@Component({
  selector: 'app-dj-view',
  imports: [Icon, WaveformComponent],
  templateUrl: './dj-view.component.html',
  styleUrl: './dj-view.component.scss',
})
export class DjView implements OnDestroy {
  readonly i18n = inject(I18n);
  readonly decks = inject(Decks);
  /** Read-only here: the Auto-DJ rules (selection, gap, mix) come from it. */
  readonly player = inject(PlayerService);
  readonly #local = inject(LocalApi);
  /** The saved device playlists: the "listas hechas" a platter can adopt. */
  readonly #playlistsApi = inject(LocalPlaylistsApi);

  /**
   * Crossfader position: 0 hears only deck A, 1 only deck B. The engine echoes
   * it on every state event, but the knob is the user's, so it lives here.
   */
  readonly fader = signal(0.5);
  /** Length of "transition now", in seconds. */
  readonly transitionSecs = signal(storedTransition());
  /** A transition is travelling the fader right now. */
  readonly ramping = signal(false);

  /** The auto pilot is on (persisted like every other preference). */
  readonly pilotOn = signal(readPilotEnabled());
  /** Why the pilot is doing nothing, when it is worth telling the user. */
  readonly pilotNote = signal<PilotIdleReason | null>(null);
  /** The user has the fader in their hand: the pilot does not move it. */
  readonly faderHeld = signal(false);
  /** A `deck_bass_cut` the engine refused (a dead mixer); shown, not swallowed. */
  readonly faderProblem = signal<string | null>(null);

  /** The pilot's note, translated; empty when there is nothing to say. */
  readonly pilotText = computed(() => {
    switch (this.pilotNote()) {
      case 'waiting-incoming':
        return this.i18n.t('dj.pilotWaiting');
      case 'no-candidates':
        return this.i18n.t('dj.pilotNothing');
      case 'load-failed':
        return this.i18n.t('dj.pilotFailed');
      default:
        return '';
    }
  });

  readonly covers = signal<Record<DeckId, string | null>>({ A: null, B: null });
  readonly durations = signal<Record<DeckId, number>>({ A: 0, B: 0 });
  /**
   * The envelope of what each platter holds (S6). Empty means "no waveform": a
   * stream, a format without a decoder, or an engine that answered nothing —
   * the strip then paints the plain bar instead of inventing peaks.
   */
  readonly waves = signal<Record<DeckId, readonly number[]>>({ A: [], B: [] });
  readonly pickers = signal<Record<DeckId, PickerState>>({ A: EMPTY_PICKER, B: EMPTY_PICKER });

  /**
   * Each platter's own running order, in the order the user built it.
   * It is a queue for the booth, so the pilot reads it before it rolls the
   * library (see `nextFromLists` in `api/dj-pilot.ts`).
   */
  readonly deckLists = signal<Record<DeckId, DeckRow[]>>({
    A: readDeckList('A'),
    B: readDeckList('B'),
  });
  /** The saved local playlists, read once when the surface opens. */
  readonly playlists = signal<LocalPlaylist[]>([]);
  /** Reading the playlists failed; the picker still works. */
  readonly playlistsProblem = signal<string | null>(null);

  /** What the template loops over: one entry per platter. */
  readonly lanes = computed(() =>
    DECK_IDS.map((id) => {
      const state = this.decks.state(id)();
      // The engine reports a position but no length (`DeckStatus` has no
      // duration), so the bar's end is the library row we loaded.
      const durationMs = state.meta ? (this.durations()[id] ?? 0) : 0;
      const list = this.deckLists()[id];
      return {
        id,
        state,
        durationMs,
        progress: durationMs > 0 ? Math.min(1, state.position_ms / durationMs) : 0,
        cover: this.covers()[id],
        wave: this.waves()[id],
        picker: this.pickers()[id],
        list,
        loadedPath: state.meta?.song_id ?? null,
        // A record turns only while the platter really plays: paused, empty and
        // errored decks stand still, like a hand off the vinyl.
        spinning: !!state.meta && !state.paused && !state.error,
      };
    }),
  );

  #ramp: ReturnType<typeof setInterval> | null = null;
  /** The pilot's own timer: only armed while the toggle is on. */
  #pilotTimer: ReturnType<typeof setInterval> | null = null;
  /** A fader hold taken from a key repeat, which lapses on its own. */
  #holdLapse: ReturnType<typeof setTimeout> | null = null;
  /** The load the pilot issued and the engine has not confirmed yet. */
  #pilotPending: PilotPending | null = null;
  /** Track paths the pilot is done with: no second load, no second cross. */
  readonly #pilotSettled = new Set<string>();
  /** Invalidates a load whose answer arrived after the pilot was switched off. */
  #pilotTicket = 0;
  /** The library and the ratings, read once per session (null = still loading). */
  #pilotCandidates: DjTrack[] | null = null;
  #pilotRatings: Record<string, number> = {};
  /** What the pilot already put on a platter, so it does not loop them. */
  #pilotHistory: DjState = { recentArtists: [], recentGenres: [], recentPaths: [] };
  /** The last bass cut sent per deck, so an unchanged value costs no IPC. */
  #bassSent: Record<DeckId, number> = { A: 0, B: 0 };
  readonly #searches = new Map<DeckId, ReturnType<typeof setTimeout>>();
  readonly #tickets: Record<DeckId, number> = { A: 0, B: 0 };

  /** The last path each platter asked an envelope for, so a tick asks once. */
  readonly #waveAsked: Record<DeckId, string | null> = { A: null, B: null };
  /** Invalidates an envelope whose answer arrived after the platter changed. */
  readonly #waveTickets: Record<DeckId, number> = { A: 0, B: 0 };

  constructor() {
    this.decks.start();
    void this.#loadPlaylists();
    // The engine owns the bass cut: a load and a leave reset it to 0 dB by
    // themselves, so this cache follows what `deck-state` reports instead of
    // trusting what was last sent.
    effect(() => {
      for (const id of DECK_IDS) {
        // The engine is the truth about the cut; a deck it reset (a load, a
        // leave, a reopened device) must not keep a stale value here.
        const reported = this.decks.state(id)().bass_cut_db;
        if (typeof reported === 'number' && Number.isFinite(reported)) {
          this.#bassSent[id] = roundDb(reported);
        }
      }
    });
    // A session that left the pilot on gets it back without another click.
    if (this.pilotOn()) {
      this.#startPilot();
    }
    for (const id of DECK_IDS) {
      // Artwork follows whatever the platter reports, so a deck the engine
      // emptied drops its cover with it and a URL deck asks for none.
      effect(() => {
        const songId = this.decks.state(id)().meta?.song_id ?? null;
        const path = songId && !/^https?:/i.test(songId) ? songId : null;
        if (!path) {
          this.#put(this.covers, id, null);
          return;
        }
        invoke<string | null>('local_cover', { path, size: PLATTER_PX })
          .then((uri) => {
            // A faster second load must not be overwritten by the first one.
            if (this.#songOf(id) === path) {
              this.#put(this.covers, id, uri ?? null);
            }
          })
          .catch((err) => logOnce('dj.platter-cover-failed', err));
      });

      // The shape of the record follows the same rule as its artwork: the
      // platter the engine reports decides, and a deck holding a stream has no
      // envelope to show (the strip falls back to the plain bar).
      effect(() => {
        const songId = this.decks.state(id)().meta?.song_id ?? null;
        const path = songId && !/^https?:/i.test(songId) ? songId : null;
        if (path === this.#waveAsked[id]) {
          return;
        }
        this.#waveAsked[id] = path;
        const ticket = ++this.#waveTickets[id];
        if (!path) {
          this.#put(this.waves, id, []);
          return;
        }
        invoke<{ peaks?: number[] } | null>('track_waveform', { path, buckets: WAVE_BUCKETS })
          .then((wave) => {
            // A slower answer must not paint over the platter that replaced it.
            if (this.#waveTickets[id] === ticket) {
              this.#put(this.waves, id, cleanPeaks(wave?.peaks));
            }
          })
          .catch(() => {
            if (this.#waveTickets[id] === ticket) {
              this.#put(this.waves, id, []);
            }
          });
      });
    }
  }

  ngOnDestroy(): void {
    // The timer must not outlive the view, and leaving the surface is the only
    // thing that stops the platters (the queue path never does).
    this.#stopRamp();
    this.#stopPilot();
    this.#clearHoldLapse();
    for (const timer of this.#searches.values()) {
      clearTimeout(timer);
    }
    this.#searches.clear();
    void this.decks.leave();
  }

  fmt(positionMs: number): string {
    return formatMs(positionMs);
  }

  // ---- transport -------------------------------------------------------

  /** Play or pause the platter; a deck with nothing on it does nothing. */
  toggle(deck: DeckId): void {
    const state = this.decks.state(deck)();
    if (!state.meta) {
      return;
    }
    void (state.paused ? this.decks.play(deck) : this.decks.pause(deck));
  }

  /** Cue: back to the start of the track. */
  cue(deck: DeckId): void {
    if (!this.decks.state(deck)().meta) {
      return;
    }
    void this.decks.seek(deck, 0);
  }

  /** Click on the bar: proportional jump, clamped to the track's length. */
  seekFrom(deck: DeckId, event: MouseEvent): void {
    const lane = this.lanes().find((entry) => entry.id === deck);
    if (!lane || !lane.durationMs) {
      return;
    }
    const bar = event.currentTarget as HTMLElement | null;
    const box = bar?.getBoundingClientRect();
    if (!box || box.width <= 0) {
      return;
    }
    const ratio = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    void this.decks.seek(deck, Math.round(ratio * lane.durationMs));
  }

  /** Arrows step five seconds, Home/End jump to the ends (transport parity). */
  seekKey(deck: DeckId, event: KeyboardEvent): void {
    const lane = this.lanes().find((entry) => entry.id === deck);
    if (!lane || !lane.durationMs) {
      return;
    }
    const position = lane.state.position_ms;
    let target: number;
    switch (event.key) {
      case 'ArrowLeft':
      case 'ArrowDown':
        target = position - 5_000;
        break;
      case 'ArrowRight':
      case 'ArrowUp':
        target = position + 5_000;
        break;
      case 'Home':
        target = 0;
        break;
      case 'End':
        target = lane.durationMs;
        break;
      default:
        return;
    }
    event.preventDefault();
    void this.decks.seek(deck, Math.min(lane.durationMs, Math.max(0, target)));
  }

  // ---- crossfader ------------------------------------------------------

  /** The knob itself: the user takes over from any transition in flight. */
  onFader(event: Event): void {
    const value = (event.target as HTMLInputElement).valueAsNumber;
    if (!Number.isFinite(value)) {
      return;
    }
    // The knob moving at all means the user has it, so the pilot backs off.
    this.holdFader();
    this.#stopRamp();
    this.moveFader(value);
  }

  moveFader(position: number): void {
    const value = Math.min(1, Math.max(0, position));
    this.fader.set(value);
    void this.decks.crossfader(value);
  }

  /** Cross the fader to the quieter side over the configured length. */
  transitionNow(): void {
    const from = this.fader();
    // On an end: cross to the other one. In the middle: go to the quieter
    // side, which is the audible answer to "what is this button for".
    const target = from >= 0.5 ? 0 : 1;
    // The deck that ends up under the fader is the one handing the low end over.
    const outgoing: DeckId = target === 0 ? 'B' : 'A';
    this.#travel(from, target, Math.max(TRANSITION_MIN, this.transitionSecs()) * 1000, outgoing);
  }

  /**
   * Travel the fader from `from` to `to` over `lengthMs`, swapping the low end
   * from `outgoing` to the other platter on the way.
   *
   * The engine knows positions, not transitions: this timer is the only thing
   * that turns a position into a crossfade. It is shared by the button and the
   * pilot so the two can never disagree about what a transition is, and it also
   * drives the bass cut because the engine does not interpolate that either —
   * a sweep has to arrive as small steps.
   */
  #travel(from: number, to: number, lengthMs: number, outgoing: DeckId): void {
    this.#stopRamp();
    const started = Date.now();
    const length = Math.max(1, Math.round(lengthMs));
    this.ramping.set(true);
    // Progress 0 is a state too: the deck being left keeps its lows and the
    // incoming one starts fully cut, instead of inheriting whatever was left.
    this.#sweepBass(outgoing, 0);
    this.#ramp = setInterval(() => {
      const elapsed = Date.now() - started;
      const progress = Math.min(1, elapsed / length);
      this.moveFader(faderAt(from, to, elapsed, length));
      this.#sweepBass(outgoing, progress);
      if (elapsed >= length) {
        this.#stopRamp();
      }
    }, RAMP_MS);
  }

  setTransition(event: Event): void {
    const value = (event.target as HTMLInputElement).valueAsNumber;
    const seconds = Number.isFinite(value) ? clampTransition(value) : this.transitionSecs();
    this.transitionSecs.set(seconds);
    localStorage.setItem(TRANSITION_KEY, String(seconds));
  }

  #stopRamp(): void {
    if (this.#ramp !== null) {
      clearInterval(this.#ramp);
      this.#ramp = null;
      // A cross that finished — or that the user took over — leaves the low end
      // where it belongs: the engine holds an instantaneous value and never
      // un-cuts a deck by itself.
      this.#restoreBass();
    }
    this.ramping.set(false);
  }

  /**
   * One step of the bass swap: the outgoing deck loses the low end over the
   * first half, the incoming one (`bassCutAt(1 - progress)`) gets it back over
   * the second.
   */
  #sweepBass(outgoing: DeckId, progress: number): void {
    this.#sendBass(outgoing, bassCutAt(progress));
    this.#sendBass(otherDeck(outgoing), bassCutAt(1 - progress));
  }

  /** Flat on both decks: the only state a transition may end in. */
  #restoreBass(): void {
    for (const deck of DECK_IDS) {
      this.#sendBass(deck, 0);
    }
  }

  /**
   * Send a deck's bass cut, skipping values the engine already has.
   *
   * A refused command says so instead of silently leaving a deck cut.
   */
  #sendBass(deck: DeckId, db: number): void {
    const value = roundDb(db);
    if (this.#bassSent[deck] === value) {
      return;
    }
    this.#bassSent[deck] = value;
    this.faderProblem.set(null);
    void this.decks.bassCut(deck, value).catch((error) => {
      // Nothing changed on the engine, so the cache must not claim it did.
      this.#bassSent[deck] = 0;
      this.faderProblem.set(error instanceof Error ? error.message : String(error));
    });
  }

  // ---- auto pilot ------------------------------------------------------

  /**
   * The pilot toggle. Turning it on reads the library once and arms a tick;
   * turning it off disarms everything the pilot could still be doing (its own
   * timer, a load in flight, a note) while leaving the sound alone.
   */
  setPilot(event: Event): void {
    const on = (event.target as HTMLInputElement).checked;
    this.pilotOn.set(on);
    writePilotEnabled(on);
    if (on) {
      this.#startPilot();
    } else {
      this.#stopPilot();
    }
  }

  /**
   * The user grabbed the fader (pointer, or a key repeat that lapses): the
   * pilot refuses to move it until the hold ends. `onFader` calls this too, so
   * a slow drag keeps the hold alive.
   */
  holdFader(): void {
    this.faderHeld.set(true);
    this.#clearHoldLapse();
    this.#holdLapse = setTimeout(() => {
      this.#holdLapse = null;
      this.faderHeld.set(false);
    }, FADER_LAPSE_MS);
  }

  /** The pointer went up, possibly outside the knob: the fader is free again. */
  @HostListener('document:pointerup')
  @HostListener('document:pointercancel')
  releaseFader(): void {
    this.#clearHoldLapse();
    this.faderHeld.set(false);
  }

  #clearHoldLapse(): void {
    if (this.#holdLapse !== null) {
      clearTimeout(this.#holdLapse);
      this.#holdLapse = null;
    }
  }

  #startPilot(): void {
    if (this.#pilotTimer !== null) {
      return;
    }
    // A new arm invalidates any load the previous one still had in flight.
    this.#pilotTicket += 1;
    this.#pilotTimer = setInterval(() => this.#pilotTick(), PILOT_TICK_MS);
    if (this.#pilotCandidates === null) {
      void this.#primePilot();
    }
    this.#pilotTick();
  }

  #stopPilot(): void {
    if (this.#pilotTimer !== null) {
      clearInterval(this.#pilotTimer);
      this.#pilotTimer = null;
    }
    this.#pilotTicket += 1;
    this.#pilotPending = null;
    this.pilotNote.set(null);
  }

  /** The picker's own inputs: the library and the ratings, once. */
  async #primePilot(): Promise<void> {
    const cache = sharedLibraryCache();
    const [tracks, ratings] = await Promise.all([cache.tracks(), cache.ratings()]);
    this.#pilotCandidates = tracks;
    this.#pilotRatings = ratings;
  }

  /**
   * One decision, applied. Synchronous on purpose: the library is already in
   * memory, so two ticks can never decide on the same deck at the same time.
   */
  #pilotTick(): void {
    const candidates = this.#pilotCandidates;
    if (!this.pilotOn() || candidates === null) {
      return;
    }
    this.#apply(
      pilotDecision({
        enabled: true,
        decks: { A: this.decks.a(), B: this.decks.b() },
        durations: this.durations(),
        fader: this.fader(),
        dragging: this.faderHeld(),
        transitionMs: this.transitionSecs() * 1000,
        pending: this.#pilotPending,
        settled: [...this.#pilotSettled],
        candidates,
        // The user's own running order wins over the library (see the pure
        // rules: the outgoing platter's list first, then the other one).
        lists: { A: this.deckLists().A, B: this.deckLists().B },
        history: this.#pilotState(),
        // The same rules Auto-DJ uses, read from the one place that owns them.
        options: {
          separation: this.player.autoDjSeparation(),
          selection: this.player.autoDjSelection(),
          artistMix: this.player.autoDjMix(),
          ratings: this.#pilotRatings,
        },
      }),
    );
  }

  #apply(decision: PilotAction): void {
    switch (decision.kind) {
      case 'load-next':
        this.#loadForPilot(decision.deck, decision.track);
        return;
      case 'ramp':
        // Settle before travelling: the cross takes seconds, and every tick in
        // between must see "this track is already handled".
        this.#settle(otherDeck(decision.incoming));
        this.#pilotPending = null;
        this.pilotNote.set(null);
        this.#travel(
          decision.from,
          decision.to,
          decision.lengthMs,
          otherDeck(decision.incoming),
        );
        return;
      case 'idle':
        if (decision.reason === 'load-failed') {
          // Stay on the platter that is playing; the failed one already shows
          // the engine's error, and retrying would bury it.
          const failed = this.#pilotPending;
          this.#pilotPending = null;
          if (failed) {
            this.#settle(otherDeck(failed.deck));
          }
        }
        this.pilotNote.set(decision.reason);
    }
  }

  /**
   * Load one pilot pick into a platter.
   *
   * Two things the engine cannot know: the length (`deck-state` carries none,
   * so the row we picked is the only source) and the fact that the pilot wants
   * it playing — a load waits for `deck_play` by design. The confirmation is the
   * tick's job: it waits for a running clock before crossing.
   */
  #loadForPilot(deck: DeckId, track: DjTrack): void {
    const ticket = this.#pilotTicket;
    this.#put(this.durations, deck, Math.max(0, Math.round((track.duration ?? 0) * 1000)));
    this.#put(this.pickers, deck, EMPTY_PICKER);
    this.#pilotPending = { deck, path: track.path };
    this.#rememberPilot(track);
    void (async () => {
      await this.decks.load(
        deck,
        track.path,
        { song_id: track.path, title: track.title, artist: track.artist ?? null },
        0,
      );
      // Switched off, or the surface left, while the decode was on its way.
      if (ticket !== this.#pilotTicket) {
        return;
      }
      await this.decks.play(deck);
    })();
  }

  /**
   * What the picker is allowed to know.
   *
   * The platters' own tracks are added to the history: a pick must never be the
   * file that is already on a platter, and the one the room hears goes last so
   * the artist gap and the artist-mix bias read it as "playing now".
   */
  #pilotState(): DjState {
    const heard: DeckId = this.fader() >= 0.5 ? 'B' : 'A';
    const order: DeckId[] = [otherDeck(heard), heard];
    const paths: string[] = [];
    const artists: string[] = [];
    for (const id of order) {
      const meta = this.decks.state(id)().meta;
      if (!meta) {
        continue;
      }
      paths.push(meta.song_id);
      artists.push((meta.artist ?? '').trim());
    }
    return {
      recentArtists: [...this.#pilotHistory.recentArtists, ...artists],
      recentGenres: [...this.#pilotHistory.recentGenres],
      recentPaths: [...this.#pilotHistory.recentPaths, ...paths],
    };
  }

  #rememberPilot(track: DjTrack): void {
    this.#pilotHistory = {
      recentArtists: pushRecent(
        this.#pilotHistory.recentArtists,
        (track.artist ?? '').trim(),
        PILOT_ARTIST_HISTORY,
      ),
      recentGenres: pushRecent(
        this.#pilotHistory.recentGenres,
        (track.genre ?? '').trim(),
        PILOT_ARTIST_HISTORY,
      ),
      recentPaths: pushRecent(this.#pilotHistory.recentPaths, track.path, PILOT_HISTORY),
    };
  }

  /** Mark the track on `deck` as handled: no second load, no second cross. */
  #settle(deck: DeckId): void {
    const path = this.decks.state(deck)().meta?.song_id;
    if (path) {
      this.#pilotSettled.add(path);
    }
  }

  // ---- loading a track into a platter ----------------------------------

  /** Type in a platter's loader; the trailing keystroke is what queries. */
  search(deck: DeckId, event: Event): void {
    const text = (event.target as HTMLInputElement).value;
    this.#put(this.pickers, deck, { ...this.pickers()[deck], text, busy: true, error: null });
    const ticket = ++this.#tickets[deck];
    this.#cancelSearch(deck);
    this.#searches.set(
      deck,
      setTimeout(() => void this.#query(deck, text, ticket), SEARCH_DEBOUNCE_MS),
    );
  }

  /** Put one library row on a platter: paused at 0, waiting for `play`. */
  load(deck: DeckId, track: LocalTrack): void {
    this.#cancelSearch(deck);
    this.#tickets[deck] += 1;
    this.#put(this.durations, deck, Math.max(0, Math.round((track.duration ?? 0) * 1000)));
    this.#put(this.pickers, deck, EMPTY_PICKER);
    void this.decks.load(
      deck,
      track.path,
      { song_id: track.path, title: track.title, artist: track.artist ?? null },
      0,
    );
  }

  async #query(deck: DeckId, text: string, ticket: number): Promise<void> {
    const needle = text.trim();
    if (!needle) {
      if (ticket === this.#tickets[deck]) {
        this.#put(this.pickers, deck, { ...this.pickers()[deck], rows: [], busy: false });
      }
      return;
    }
    try {
      const page = await this.#local.page({
        text: needle,
        sort: 'title',
        asc: true,
        limit: SEARCH_LIMIT,
      });
      // A later keystroke — or a load — already won this race.
      if (ticket !== this.#tickets[deck]) {
        return;
      }
      this.#put(this.pickers, deck, {
        ...this.pickers()[deck],
        rows: page.rows.map((row) => row.track),
        busy: false,
        error: null,
      });
    } catch (error) {
      if (ticket !== this.#tickets[deck]) {
        return;
      }
      // A failing query says so instead of looking like "no results".
      const reason = error instanceof Error ? error.message : String(error);
      this.#put(this.pickers, deck, { ...this.pickers()[deck], rows: [], busy: false, error: reason });
    }
  }

  #cancelSearch(deck: DeckId): void {
    const pending = this.#searches.get(deck);
    if (pending) {
      clearTimeout(pending);
      this.#searches.delete(deck);
    }
  }

  // ---- a platter's own list ("un listado de A y B") ---------------------

  /**
   * Read the saved device playlists once: a platter list can adopt a whole
   * playlist, and these are the lists the user already curates.
   *
   * A refusal is shown, not swallowed — but it only disables the playlist
   * prompt; queuing songs by hand keeps working, so the surface stays usable.
   */
  async #loadPlaylists(): Promise<void> {
    try {
      const list = await this.#playlistsApi.list();
      this.playlists.set(
        Array.isArray(list) ? list.filter((entry) => entry && Array.isArray(entry.tracks)) : [],
      );
      this.playlistsProblem.set(null);
    } catch (error) {
      this.playlists.set([]);
      this.playlistsProblem.set(error instanceof Error ? error.message : String(error));
    }
  }

  /** Append one library row to a platter's list (the picker's "+"). */
  addTrack(deck: DeckId, track: LocalTrack): void {
    // The picker served its purpose: the row is in the list now, which is the
    // confirmation. Keeping the results open would cover the list it went to.
    this.#cancelSearch(deck);
    this.#tickets[deck] += 1;
    this.#put(this.pickers, deck, EMPTY_PICKER);
    this.#commit(deck, [...this.deckLists()[deck], rowOf(track)]);
  }

  /** Append a saved playlist to a platter's list; the prompt returns to the top. */
  addPlaylist(deck: DeckId, event: Event): void {
    const select = event.target as HTMLSelectElement | null;
    const id = select?.value ?? '';
    if (select) {
      // The first option is the prompt, never a choice: leaving the id selected
      // would make the control look like a mode instead of an action.
      select.value = '';
    }
    const playlist = this.playlists().find((entry) => entry.id === id);
    if (!playlist) {
      return;
    }
    const rows: DeckRow[] = playlist.tracks.flatMap((ref) => {
      if (!ref?.id) {
        return [];
      }
      return [
        {
          path: ref.id,
          title: ref.title || ref.id,
          artist: ref.artist ?? '',
          duration: Math.max(0, Math.round(Number(ref.duration) || 0)),
        },
      ];
    });
    if (rows.length) {
      this.#commit(deck, [...this.deckLists()[deck], ...rows]);
    }
  }

  /** Load one row of a platter's list into that same platter. */
  loadRow(deck: DeckId, row: DeckRow): void {
    this.load(deck, row);
  }

  removeRow(deck: DeckId, index: number): void {
    this.#commit(
      deck,
      this.deckLists()[deck].filter((_, position) => position !== index),
    );
  }

  clearList(deck: DeckId): void {
    this.#commit(deck, []);
  }

  /**
   * Replace a platter's list and persist it.
   *
   * The write is best-effort: a full quota or a locked-down profile must not
   * cost the user the list they are building in this session.
   */
  #commit(deck: DeckId, rows: DeckRow[]): void {
    this.deckLists.update((map) => ({ ...map, [deck]: rows }));
    try {
      localStorage.setItem(DECK_LIST_KEY[deck], JSON.stringify(rows));
    } catch {
      // No storage: the list still works until the surface is left.
    }
  }

  #songOf(deck: DeckId): string | null {
    return this.decks.state(deck)().meta?.song_id ?? null;
  }

  #put<T>(target: WritableSignal<Record<DeckId, T>>, deck: DeckId, value: T): void {
    target.update((map) => ({ ...map, [deck]: value }));
  }
}
