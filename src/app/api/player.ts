import { Injectable, signal } from '@angular/core';
import { PlaybackSettings } from './playback-settings';
import { LocalLibraryCache, sharedLibraryCache } from './local-library-cache';
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import { Song } from './subsonic';
import type { LocalTrack } from './local';
import { DjSelection, DjState, DjTrack, pickNextTrack, pushRecent } from './autodj';
import { QueueStore } from './queue-store';
import { logOnce } from './diagnostics';
import { QUEUE_KEY, nextIndexForCrossfade, restoreTail, sequentialOrder, shuffleTail } from './queue';
export interface NowPlaying {
  song_id: string;
  title: string;
  artist?: string | null;
  album?: string | null;
  genre?: string | null;
  year?: number | null;
  duration_secs?: number | null;
}

/**
 * Manual **Next** with crossfade on transitions into the next track instead of
 * cutting it. Capped: a 12-second fade is meant for automatic transitions.
 */
const MANUAL_CROSSFADE_MAX_S = 3;

/**
 * Two manual skips closer than this mean the user is playing with Next/Prev:
 * the second one is a hard cut, so a burst cannot stack overlapping streams.
 */
const MANUAL_SKIP_BURST_MS = 2_000;

/** Engine event: the output device died while `song_id` was at `position_ms`. */
export interface OutputLost {
  song_id: string;
  position_ms: number;
}

export type ReplayGainMode = 'off' | 'track' | 'album';

/** Effective ReplayGain for a track under the chosen mode and pre-amp. */
export function effectiveReplayGain(
  song: { replay_gain?: number | null; album_replay_gain?: number | null },
  mode: ReplayGainMode,
  preampDb: number,
): number | null {
  if (mode === 'off') {
    return null;
  }
  const base =
    mode === 'album'
      ? (song.album_replay_gain ?? song.replay_gain ?? null)
      : (song.replay_gain ?? null);
  if (base == null) {
    return null;
  }
  return Math.round((base + preampDb) * 100) / 100;
}

function toDjTrack(row: {
  path: string;
  title: string;
  artist?: string | null;
  album?: string | null;
  genre?: string | null;
  duration: number;
}): DjTrack {
  return {
    path: row.path,
    title: row.title,
    artist: row.artist ?? null,
    album: row.album ?? null,
    genre: row.genre ?? null,
    duration: row.duration,
  };
}

/**
 * Frontend facade of the Rust playback engine. Queue state lives in
 * `QueueStore`; the engine plays one url at a time and `player-finished`
 * advances the queue.
 */
/**
 * The frozen S2 payload of a desktop (MPRIS) control request, plus the two
 * additive ones the shuffle/repeat mirror sends (S6.4): `set-shuffle` carries a
 * boolean, `set-repeat` one of the app's own repeat modes.
 */
interface MprisRequest {
  action:
    | 'play'
    | 'pause'
    | 'stop'
    | 'next'
    | 'previous'
    | 'seek'
    | 'set-position'
    | 'volume'
    | 'set-shuffle'
    | 'set-repeat';
  value: number | boolean | string | null;
}

@Injectable({ providedIn: 'root' })
export class PlayerService {
  // Plain instances (no DI) so the service can be constructed directly in the
  // unit tests, which do not boot an injector.
  readonly #settings = new PlaybackSettings();
  readonly #cache: LocalLibraryCache = sharedLibraryCache();
  /** The queue lives in its own store; this service only owns playback. */
  readonly #store = new QueueStore();

  readonly current = signal<NowPlaying | null>(null);
  readonly queue = this.#store.queue;
  readonly index = this.#store.index;
  readonly paused = signal(false);
  /**
   * Preferences live in `PlaybackSettings`; they are aliased here by reference so
   * every view keeps calling `player.autoDj()`, `player.rgMode()` and friends.
   */
  readonly volume = this.#settings.volume;
  /**
   * Exclusive mode has no software volume stage (S10b): the transport slider
   * shows that rather than moving a control the engine ignores.
   */
  readonly exclusive = this.#settings.exclusive;
  readonly mode = signal<'local' | 'server'>('server');
  readonly shuffle = this.#settings.shuffle;
  readonly repeat = this.#settings.repeat;
  readonly autoDj = this.#settings.autoDj;
  readonly autoDjSeparation = this.#settings.autoDjSeparation;
  readonly autoDjSelection = this.#settings.autoDjSelection;
  readonly autoDjMix = this.#settings.autoDjMix;
  readonly autoDjInitial = this.#settings.autoDjInitial;
  readonly autoDjMaintain = this.#settings.autoDjMaintain;
  readonly shutdownMode = this.#settings.shutdownMode;
  readonly shutdownMinutes = this.#settings.shutdownMinutes;
  readonly skipShortSecs = this.#settings.skipShortSecs;
  readonly skipAfterSkips = this.#settings.skipAfterSkips;
  readonly rgMode = this.#settings.rgMode;
  readonly rgPreamp = this.#settings.rgPreamp;
  readonly crossfadeSecs = this.#settings.crossfadeSecs;
  /** Transport seek bar shape (Apariencia): wave or plain (S1). */
  readonly waveBar = this.#settings.waveBar;

  /** The ★ threshold of the library's "Mejor valorados" pane (S2). */
  readonly topRatedStars = this.#settings.topRatedStars;

  /**
   * Playback order over queue indices. Since aleatorio reorders the queue
   * itself (S3) this is the identity; `next()`/`prev()`/crossfade still walk it.
   */
  readonly order = this.#store.order;
  /** Paths that reached the skip limit: Auto-DJ avoids them. */
  readonly skipped = signal<Set<string>>(new Set());
  #autoSkipsInARow = 0;
  #listenedMs = 0;

  /** Run the auto-shutdown action: stop the sound or close the app. */
  async #runShutdown(): Promise<void> {
    const mode = this.shutdownMode();
    if (mode === 'off') {
      return;
    }
    this.#listenedMs = 0;
    if (mode === 'stop') {
      this.stop();
      return;
    }
    try {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      await getCurrentWindow().close();
    } catch {
      this.stop();
    }
  }

  /** Rolling history Auto-DJ uses to avoid immediate repeats. */
  #recentPaths: string[] = [];
  #recentArtists: string[] = [];
  #recentGenres: string[] = [];
  readonly artist = signal('');

  /** Last engine-side playback error, shown in the transport bar. */
  readonly lastError = signal<string | null>(null);

  /** The track's own artist wins over the queue-level context. */
  #artistOf(song: Song, fallback: string): string {
    return (song.artist ?? '').trim() || fallback.trim();
  }

  #gainFor(song: Song): number | null {
    return effectiveReplayGain(song, this.rgMode(), this.rgPreamp());
  }

  /** True while the incoming track of a crossfade is being started. */
  #crossfading = false;
  /** When the user last pressed Next/Prev, to detect a burst of presses. */
  #lastManualSkip = 0;
  /** Previously played queue indices (Prev walks back through them). */
  #history: number[] = [];
  /**
   * The queue as the user queued it, taken when aleatorio went on: turning it
   * off puts the tracks that have not played yet back in that order (S3).
   */
  #preShuffle: { queue: Song[]; index: number } | null = null;
  /** When the current track started; guards against duplicate finish events. */
  #startedAt = 0;
  /**
   * Which command started the track on air: after an output loss the same
   * source has to be relaunched (`play_local_track`, `play_song`, the radio or
   * the podcast command). `mode` only separates local from server.
   */
  #source: 'local' | 'server' | 'radio' | 'podcast' = 'server';
  /** One relaunch per output loss: a burst of reports must not restart twice. */
  #restarting = false;

  /** Playback position (ms) as emitted by the engine, ~4 Hz. */
  readonly posMs = signal<number>(0);

  /** Duration of the current song in ms (0 = unknown). */
  readonly durationMs = signal<number>(0);

  #unlisten: UnlistenFn[] = [];

  constructor() {
    this.restoreQueue();
    // The desktop service must not wait for the first change to learn what the
    // stored settings already say (S6.4 startup mirror).
    this.#pushMprisState();
    // The slider remembers its value in localStorage, but the audio engine
    // starts at 1.0: without this, the first "play" after a restart blasted at
    // full volume while the bar showed the stored level.
    void invoke('set_volume', { volume: this.volume() }).catch((err) =>
      logOnce('player.volume-restore-failed', err),
    );
    listen<null>('player-finished', () => this.advance()).then((fn) => this.#unlisten.push(fn));
    listen<string>('player-error', (e) => this.lastError.set(String(e.payload))).then((fn) =>
      this.#unlisten.push(fn),
    );
    listen<number>('player-position', (e) => {
      const pos = Number(e.payload);
      this.posMs.set(pos);
      // Auto-Shutdown by listening time: count only while audio advances.
      if (pos > 0 && !this.paused()) {
        this.#listenedMs += 500;
        const limit = this.shutdownMinutes() * 60_000;
        if (limit > 0 && this.#listenedMs >= limit) {
          void this.#runShutdown();
        }
      }
      // The incoming track starts at 0: allow the next crossfade again. A
      // track started by a fade first ticks at pos ≈ overlap (it was already
      // on air during the ramp), so its re-arm is tied to playback progress,
      // not to a wall-clock timer that a pause or a replaced fade leaves
      // running (R3-001): reaching the overlap means the hand-over happened,
      // and a paused ramp freezes the position with it.
      if (pos < 600 || (this.#crossfading && pos >= this.crossfadeSecs() * 1000)) {
        this.#crossfading = false;
      }
      this.#maybeCrossfade();
    }).then((fn) => this.#unlisten.push(fn));
    // Tray menu can toggle playback outside the webview.
    listen<boolean>('player-paused', (e) => this.paused.set(Boolean(e.payload))).then((fn) =>
      this.#unlisten.push(fn),
    );
    // The output device died: the engine reports which track was on air and the
    // position it had reached. The relaunch comes from here because only this
    // layer knows how the track was started (file, server song, radio, podcast).
    listen<OutputLost>('player-output-lost', (e) =>
      this.#resumeAfterOutputLoss(e.payload),
    ).then((fn) => this.#unlisten.push(fn));
    // MPRIS (and any desktop controller behind it) asks; this layer decides.
    // PlayerService is the only owner of queue, mode and Auto-DJ, so the
    // D-Bus side stays a thin voice of these same methods
    // (odd/tasks/mpris-media-keys.md S2).
    listen<MprisRequest>('mpris-request', (e) => this.#mprisRequest(e.payload)).then((fn) =>
      this.#unlisten.push(fn),
    );
  }

  /** Dispatch one desktop control request; unknown actions say so once. */
  #mprisRequest(request: MprisRequest | null): void {
    switch (request?.action) {
      case 'play':
        // Play from the desktop: resume when paused, start the restored
        // queue when idle — and a no-op when audio is already on air.
        if (this.paused() || (!this.current() && this.queue().length)) {
          this.toggle();
        }
        break;
      case 'pause':
        if (this.current() && !this.paused()) {
          this.toggle();
        }
        break;
      case 'stop':
        this.stop();
        break;
      case 'next':
        this.next();
        break;
      case 'previous':
        this.prev();
        break;
      case 'seek': {
        // MPRIS Seek is an offset in microseconds from the current position.
        const us = Number(request.value ?? NaN);
        if (Number.isFinite(us)) {
          this.seek(this.posMs() + us / 1000);
        }
        break;
      }
      case 'set-position': {
        const us = Number(request.value ?? NaN);
        if (Number.isFinite(us)) {
          this.seek(us / 1000);
        }
        break;
      }
      case 'volume': {
        const v = Number(request.value ?? NaN);
        if (Number.isFinite(v)) {
          this.setVolume(v);
        }
        break;
      }
      case 'set-shuffle': {
        // The desktop asked for a specific state, not for a flip: apply it only
        // when it disagrees with what the app already has. A payload that is
        // not a boolean is refused (review advisory R1-001): treating it as
        // "off" could silently turn shuffle off.
        if (typeof request.value === 'boolean') {
          if (this.shuffle() !== request.value) {
            this.toggleShuffle();
          }
        }
        break;
      }
      case 'set-repeat': {
        // A specific mode, never `cycleRepeat` (which rotates).
        const mode = request.value;
        if (mode === 'off' || mode === 'one' || mode === 'all') {
          this.#setRepeat(mode);
        } else {
          logOnce('player.mpris-request-unknown', String(mode));
        }
        break;
      }
      default:
        logOnce('player.mpris-request-unknown', String(request?.action));
    }
  }

  /**
   * Fix the repeat mode (the desktop names it; the bar's cycle rotates) and
   * mirror it. One writer, so both entry points persist and report the same
   * thing.
   */
  #setRepeat(mode: 'off' | 'all' | 'one'): void {
    if (this.repeat() === mode) {
      return;
    }
    this.repeat.set(mode);
    localStorage.setItem('gm.repeat', mode);
    this.#pushMprisState();
  }

  /**
   * Mirror shuffle/repeat to the desktop service (S6.4). The frontend owns both,
   * so the MPRIS properties reflect what was applied here; a failure only says
   * so once, since the app keeps working without a desktop service (S4).
   */
  #pushMprisState(): void {
    const loopStatus =
      this.repeat() === 'one' ? 'Track' : this.repeat() === 'all' ? 'Playlist' : 'None';
    invoke('set_mpris_state', { shuffle: this.shuffle(), loopStatus }).catch((e) =>
      logOnce('player.mpris-state-push-failed', String(e)),
    );
  }

  /** Remember where the track on air came from; a fresh start re-arms the
   * output-loss relaunch. */
  #startedFrom(source: 'local' | 'server' | 'radio' | 'podcast'): void {
    this.#source = source;
    this.#restarting = false;
  }

  /**
   * Reopen a dead output by restarting the track that was on air: same track,
   * same source, at the position it had. Without it the track went silent until
   * the user pressed play or next.
   */
  #resumeAfterOutputLoss(lost: OutputLost): void {
    const current = this.current();
    // Nothing to resume: stopped, between tracks, paused (starting sound would
    // undo the pause), a queue that is already gone, or a report for the track
    // that just ended (it crossed the start of the one on air now). The guard
    // also keeps a burst of reports from relaunching the same track twice.
    if (
      !current ||
      current.song_id !== lost.song_id ||
      this.paused() ||
      this.#restarting
    ) {
      return;
    }
    if ((this.#source === 'local' || this.#source === 'server') && !this.queue().length) {
      return;
    }
    this.#restarting = true;
    const target = Math.max(0, Math.floor(Number(lost.position_ms) || 0));
    // The bar keeps showing the restored position while the device reopens.
    this.posMs.set(target);
    if (this.#source === 'radio') {
      // A live stream has no position to restore.
      this.posMs.set(0);
      invoke('play_radio', { url: current.song_id, title: current.title })
        .catch((e) => this.lastError.set(String(e)))
        .finally(() => {
          this.#restarting = false;
        });
      return;
    }
    if (this.#source === 'podcast') {
      // The podcast command already starts at a position.
      invoke('play_podcast', { url: current.song_id, title: current.title, startMs: target })
        .catch((e) => this.lastError.set(String(e)))
        .finally(() => {
          this.#restarting = false;
        });
      return;
    }
    if (this.#source === 'server') {
      // A server stream cannot seek in place: the seek command reopens it at
      // the offset, and reopens the dead device on the way in.
      invoke('seek_song', {
        songId: current.song_id,
        title: current.title,
        artist: current.artist ?? null,
        positionMs: target,
      })
        .catch((e) => this.lastError.set(String(e)))
        .finally(() => {
          this.#restarting = false;
        });
      return;
    }
    // Local file: reopen it, then seek once the sink can take the position.
    // ReplayGain is re-applied from the queue entry that owns this track.
    const entry = this.queue()[this.index()];
    const gain = entry && entry.id === current.song_id ? this.#gainFor(entry) : null;
    invoke('play_local_track', {
      path: current.song_id,
      title: current.title,
      artist: current.artist ?? null,
      replayGain: gain,
    })
      .then(() => this.#seekRestored(current.song_id, target))
      .catch((e) => {
        this.lastError.set(String(e));
        this.#restarting = false;
      });
  }

  /** Seek a reopened local sink, retrying while it is still opening. */
  #seekRestored(songId: string, target: number, attempt = 0): void {
    setTimeout(
      () => {
        // Stopped or moved on while the device was reopening.
        if (this.current()?.song_id !== songId) {
          this.#restarting = false;
          return;
        }
        invoke('seek_to', { posMs: target })
          .then(() => {
            this.posMs.set(target);
            this.#restarting = false;
          })
          .catch((e) => {
            if (attempt < 8) {
              this.#seekRestored(songId, target, attempt + 1);
              return;
            }
            this.lastError.set(String(e));
            this.#restarting = false;
          });
      },
      attempt === 0 ? 320 : 180,
    );
  }

  /** Start (or restart) the queue at `index`. For local mode, each song id is a file path. */
  play(
    queue: Song[],
    index: number,
    artist = '',
    mode: 'local' | 'server' = 'server',
    pushHistory = true,
  ): void {
    const song = queue[index];
    if (!song) {
      return;
    }
    if (pushHistory && this.index() >= 0 && this.index() !== index) {
      this.#history.push(this.index());
      if (this.#history.length > 200) {
        this.#history.shift();
      }
    }
    this.#startedAt = Date.now();
    this.#crossfading = false;
    // A brand-new list started while aleatorio is on is shuffled before it
    // becomes the queue (S3), so the panel shows what will actually play.
    // Continuing the queue (`next()`, `prev()`, crossfade) passes the very array
    // the store holds, and must never be reordered.
    const binding =
      queue === this.queue() || !this.shuffle() ? queue : shuffleTail(queue, index);
    if (binding !== this.queue()) {
      // The queued order of a previous list is no longer "what is left" here.
      this.#preShuffle = null;
    }
    this.#store.replace(binding, index, sequentialOrder(binding.length));
    this.mode.set(mode);
    this.#startedFrom(mode);
    // Metadata comes from the track itself: the queue artist is only a fallback
    // for entries that carry no artist (mixed playlists used to show the first
    // album's artist forever).
    const trackArtist = this.#artistOf(song, artist);
    this.artist.set(trackArtist);
    this.paused.set(false);
    this.lastError.set(null);
    this.posMs.set(0);
    this.durationMs.set(((song.duration ?? 0) as number) * 1000);
    this.current.set({
      song_id: song.id,
      title: song.title,
      artist: trackArtist || null,
      album: song.album ?? null,
      genre: song.genre ?? null,
      year: song.year ?? null,
      duration_secs: song.duration ?? null,
    });

    if (mode === 'local') {
      this.#rememberPlayed(song, artist);
      void this.#maintainUpcoming();
      // MusicBee's "skip tracks shorter than N seconds".
      const shortEnough = this.skipShortSecs() > 0 && (song.duration ?? 0) < this.skipShortSecs();
      if (shortEnough && this.#autoSkipsInARow < 20) {
        this.#autoSkipsInARow += 1;
        setTimeout(() => this.next(false), 200);
      } else {
        this.#autoSkipsInARow = 0;
      }
    }
    // Navidrome "now playing" scrobble for server playback (spec: submission=false).
    if (mode === 'server' && localStorage.getItem('gm.scrobbling') !== '0') {
      invoke('scrobble_song', { id: song.id, submission: false }).catch(() => undefined);
    }
    // Param names differ per command on the Rust side.
    const args =
      mode === 'local'
        ? {
            path: song.id,
            title: song.title,
            artist: trackArtist,
            replayGain: this.#gainFor(song),
          }
        : { songId: song.id, title: song.title, artist };
    invoke(mode === 'local' ? 'play_local_track' : 'play_song', args).catch((e) =>
      this.lastError.set(String(e)),
    );
    this.#persistQueue();
  }

  toggle(): void {
    if (!this.current()) {
      // Nothing loaded yet (e.g. restored queue after a restart): start there.
      const queue = this.queue();
      if (queue.length) {
        this.play(queue, Math.max(this.index(), 0), this.artist(), this.mode());
      }
      return;
    }
    if (this.paused()) {
      invoke('resume_playback').then(() => this.paused.set(false));
    } else {
      invoke('pause_playback').then(() => this.paused.set(true));
    }
  }

  /**
   * Advance the queue. `manual` is the Next button: repeat-one only applies to
   * automatic advancement (a finished track), never to an explicit Next.
   */
  next(manual = true): void {
    this.#scrobbleIfPlayed();
    this.#recordLocalPlay();
    if (manual) {
      this.#countManualSkip();
    }
    if (!manual && this.repeat() === 'one') {
      this.play(this.queue(), this.index(), this.artist(), this.mode());
      return;
    }
    const order = this.order();
    const pos = order.indexOf(this.index());
    if (pos >= 0 && pos + 1 < order.length) {
      this.#advanceManually(manual, order[pos + 1]);
    } else if (this.repeat() === 'all' && order.length > 0) {
      this.play(this.queue(), order[0], this.artist(), this.mode());
    } else if (!manual && this.autoDj() && this.mode() === 'local') {
      // Auto-DJ: queue another track from the library instead of stopping.
      void this.#appendPicks(1, true);
    } else {
      // End of the queue: stop the sound but KEEP the queue (MusicBee does).
      this.#halt();
      void this.#runShutdown();
    }
  }

  prev(): void {
    // MusicBee returns to what actually played before (also with shuffle on).
    const previous = this.#history.pop();
    if (previous !== undefined && this.queue()[previous]) {
      this.play(this.queue(), previous, this.artist(), this.mode(), false);
      return;
    }
    const order = this.order();
    const pos = order.indexOf(this.index());
    if (pos > 0) {
      this.play(this.queue(), order[pos - 1], this.artist(), this.mode(), false);
    } else if (this.repeat() === 'all' && order.length > 0) {
      this.play(this.queue(), order[order.length - 1], this.artist(), this.mode(), false);
    } else if (this.current()) {
      // First track: restart it instead of wiping the queue.
      this.play(this.queue(), this.index(), this.artist(), this.mode(), false);
    }
  }

  /** Stop the engine but keep queue/index (end of playlist, not user stop). */
  #halt(): void {
    invoke('stop_playback').catch(() => undefined);
    this.#crossfading = false;
    this.#restarting = false;
    this.paused.set(false);
    this.current.set(null);
    this.posMs.set(0);
    this.lastError.set(null);
    this.#persistQueue();
  }

  /** Count a local play once the track passed the "played" threshold. */
  #recordLocalPlay(): void {
    const finished = this.current();
    if (this.mode() !== 'local' || !finished?.song_id) {
      return;
    }
    const ms = (finished.duration_secs ?? 0) * 1000 || this.durationMs();
    if (!ms || this.posMs() < Math.min(ms * 0.5, 240_000)) {
      return;
    }
    invoke('record_play', {
      path: finished.song_id,
      title: finished.title,
      artist: finished.artist ?? null,
    }).catch((err) => logOnce('player.record-play-failed', err));
  }

  /** A manual Next in the first quarter of a track counts as a skip. */
  #countManualSkip(): void {
    const finished = this.current();
    if (this.mode() !== 'local' || !finished?.song_id) {
      return;
    }
    const ms = (finished.duration_secs ?? 0) * 1000 || this.durationMs();
    const limit = this.skipAfterSkips();
    if (!ms || this.posMs() >= ms * 0.25 || limit <= 0) {
      return;
    }
    const path = finished.song_id;
    invoke<number>('bump_track_skip', { path })
      .then((count) => {
        if (count >= limit) {
          this.skipped.update((set) => new Set(set).add(path));
        }
      })
      .catch((err) => logOnce('player.skip-count-failed', err));
  }

  #scrobbleIfPlayed(): void {
    const finished = this.current();
    if (
      this.mode() !== 'server' ||
      !finished?.song_id ||
      localStorage.getItem('gm.scrobbling') === '0'
    ) {
      return;
    }
    // Subsonic rule: count as played after half the track or 4 minutes.
    const halfMs = this.durationMs() * 0.5;
    if (this.posMs() >= Math.min(halfMs, 240_000)) {
      invoke('scrobble_song', { id: finished.song_id, submission: true }).catch(() => undefined);
    }
  }

  toggleAutoDj(): void {
    if (this.autoDj()) {
      this.stopDj();
    } else {
      void this.startDj();
    }
  }

  setAutoDjSeparation(value: number): void {
    this.#settings.setAutoDjSeparation(value);
  }

  setAutoDjSelection(selection: DjSelection): void {
    this.#settings.setAutoDjSelection(selection);
  }

  setAutoDjMix(value: number): void {
    this.#settings.setAutoDjMix(value);
  }

  setAutoDjInitial(value: number): void {
    this.#settings.setAutoDjInitial(value);
  }

  setAutoDjMaintain(value: number): void {
    this.#settings.setAutoDjMaintain(value);
  }

  setSkipShortSecs(value: number): void {
    this.#settings.setSkipShortSecs(value);
  }

  setSkipAfterSkips(value: number): void {
    this.#settings.setSkipAfterSkips(value);
    void this.reloadSkipped();
  }

  setShutdownMode(mode: 'off' | 'stop' | 'quit'): void {
    this.#settings.setShutdownMode(mode);
    this.#listenedMs = 0;
  }

  setShutdownMinutes(value: number): void {
    this.#settings.setShutdownMinutes(value);
    this.#listenedMs = 0;
  }

  setReplayGainMode(mode: ReplayGainMode): void {
    this.#settings.setReplayGainMode(mode);
  }

  setReplayGainPreamp(db: number): void {
    this.#settings.setReplayGainPreamp(db);
  }

  setCrossfade(seconds: number): void {
    this.#settings.setCrossfade(seconds);
  }

  setWaveBar(on: boolean): void {
    this.#settings.setWaveBar(on);
  }

  /** Ajustes → Biblioteca: the "Mejor valorados" threshold (S2). */
  setTopRatedStars(value: number): void {
    this.#settings.setTopRatedStars(value);
  }

  /** Load the skip counts once so Auto-DJ can avoid the worst offenders. */
  async reloadSkipped(): Promise<void> {
    const limit = this.skipAfterSkips();
    if (limit <= 0) {
      this.skipped.set(new Set());
      return;
    }
    try {
      const counts = (await invoke('track_skips')) as Record<string, number>;
      this.skipped.set(
        new Set(Object.entries(counts).filter(([, n]) => n >= limit).map(([path]) => path)),
      );
    } catch {
      this.skipped.set(new Set());
    }
  }

  /** MusicBee's "Start DJ": fill the queue and keep it topped up. */
  async startDj(): Promise<void> {
    this.autoDj.set(true);
    localStorage.setItem('gm.autoDj', '1');
    const added = await this.#appendPicks(this.autoDjInitial(), false);
    if (!this.current() && added) {
      const queue = this.queue();
      this.play(queue, queue.length - added, '', 'local');
    }
  }

  /** MusicBee's "Stop DJ": stop refilling, keep what is already queued. */
  stopDj(): void {
    this.autoDj.set(false);
    localStorage.setItem('gm.autoDj', '0');
  }

  /** Remember what played, so Auto-DJ can avoid immediate repeats. */
  #rememberPlayed(song: Song, artist: string): void {
    this.#recentPaths = pushRecent(this.#recentPaths, song.id, 60);
    this.#recentArtists = pushRecent(this.#recentArtists, artist.trim(), 20);
    this.#recentGenres = pushRecent(this.#recentGenres, (song.genre ?? '').trim(), 20);
  }

  /** Local library for Auto-DJ (cached by `LocalLibraryCache`). */
  #library(): Promise<LocalTrack[]> {
    return this.#cache.tracks();
  }

  #ratingsMap(): Promise<Record<string, number>> {
    return this.#cache.ratings();
  }

  /** Append `count` Auto-DJ picks; returns how many were actually queued. */
  async #appendPicks(count: number, playFirst: boolean): Promise<number> {
    if (count <= 0) {
      return 0;
    }
    try {
      const library = (await this.#library()).filter((row) => !this.skipped().has(row.path));
      if (!library.length) {
        return 0;
      }
      const ratings = await this.#ratingsMap();
      const state: DjState = {
        recentArtists: this.#recentArtists,
        recentGenres: this.#recentGenres,
        recentPaths: this.#recentPaths,
      };
      const queue = [...this.queue()];
      let added = 0;
      for (let i = 0; i < count; i++) {
        const picked = pickNextTrack(library.map(toDjTrack), state, {
          separation: this.autoDjSeparation(),
          selection: this.autoDjSelection(),
          artistMix: this.autoDjMix(),
          ratings,
        });
        if (!picked) {
          break;
        }
        queue.push({
          id: picked.path,
          title: picked.title,
          artist: picked.artist ?? null,
          album: picked.album ?? null,
          genre: picked.genre ?? null,
          duration: picked.duration ?? 0,
        });
        state.recentPaths.push(picked.path);
        state.recentArtists.push(picked.artist ?? '');
        state.recentGenres.push(picked.genre ?? '');
        added += 1;
      }
      if (!added) {
        return 0;
      }
      this.#store.replace(queue, this.index(), sequentialOrder(queue.length));
      this.#persistQueue();
      if (playFirst) {
        this.play(queue, queue.length - added, '', 'local');
      }
      return added;
    } catch {
      return 0;
    }
  }

  /** Keep the requested number of upcoming tracks queued while DJ runs. */
  async #maintainUpcoming(): Promise<void> {
    if (!this.autoDj() || this.mode() !== 'local') {
      return;
    }
    const keep = this.autoDjMaintain();
    if (keep <= 0) {
      return;
    }
    const order = this.order();
    const pos = order.indexOf(this.index());
    const upcoming = pos >= 0 ? order.length - pos - 1 : 0;
    if (upcoming >= keep) {
      return;
    }
    await this.#appendPicks(keep - upcoming, false);
  }

  /**
   * Aleatorio (S3). MusicBee does not make you lose the track you started, so
   * the entries up to and including it stay put and only what has not played is
   * reordered — in the queue itself, because the queue is what the panel lists.
   * Turning it off restores the queued order of what is left, not of what
   * already played.
   */
  toggleShuffle(): void {
    const on = !this.shuffle();
    this.shuffle.set(on);
    localStorage.setItem('gm.shuffle', on ? '1' : '0');
    // Shuffle changed even when there is no queue to reorder.
    this.#pushMprisState();
    const queue = this.queue();
    if (!queue.length) {
      return;
    }
    const index = this.index();
    if (on) {
      this.#preShuffle = { queue, index };
      this.#applyQueue(shuffleTail(queue, index), index);
      return;
    }
    const snapshot = this.#preShuffle;
    this.#preShuffle = null;
    const played = index + 1;
    // The snapshot's tail is what had not played *when the shuffle happened*;
    // the entries already played since then keep their place at the front.
    const restored = snapshot
      ? [
          ...queue.slice(0, played),
          ...restoreTail(queue.slice(played), snapshot.queue.slice(snapshot.index + 1)),
        ]
      : queue;
    this.#applyQueue(restored, index);
  }

  /** Rebind the queue (already in play order) and persist it. */
  #applyQueue(queue: Song[], index: number): void {
    this.#store.replace(queue, index, sequentialOrder(queue.length));
    this.#persistQueue();
  }

  cycleRepeat(): void {
    const nextMode = this.repeat() === 'off' ? 'all' : this.repeat() === 'all' ? 'one' : 'off';
    this.#setRepeat(nextMode);
  }

  /** Insert right after the current track (MusicBee 'Play next'). */
  playNext(song: Song): void {
    this.#store.playNext(song);
    this.#persistQueue();
  }

  /** Append to the end of the queue (MusicBee 'Add to queue'). */
  enqueue(song: Song): void {
    this.#store.enqueue(song);
    this.#persistQueue();
  }

  /** Move one queue entry (MusicBee-style reorder buttons). */
  moveInQueue(from: number, to: number): void {
    const before = this.queue();
    this.#store.move(from, to);
    // An out-of-range move is a no-op and must not touch persistence.
    if (this.queue() !== before) {
      this.#persistQueue();
    }
  }

  /**
   * Sort the queue (MusicBee "sort queue"): the playing track stays first and
   * everything after it is reordered. Sorting implies sequential playback.
   */
  sortQueue(key: 'queue' | 'title' | 'artist' | 'album' | 'duration', asc = true): void {
    const before = this.queue();
    const beforeIndex = this.index();
    this.#store.sort(key, asc);
    // Only persist when the sort actually changed something (same moments as
    // before: a no-op sort and an empty "queue order" restore write nothing).
    if (this.queue() !== before || this.index() !== beforeIndex) {
      this.#persistQueue();
    }
  }

  /** Remove one entry from the queue, keeping the current index coherent. */
  removeAt(index: number): void {
    const before = this.queue().length;
    const outcome = this.#store.remove(index);
    if (outcome === 'empty') {
      this.stop();
      return;
    }
    if (outcome === 'playing') {
      // Removed the playing track: start whatever now sits in its slot.
      this.play(
        this.queue(),
        Math.min(index, this.queue().length - 1),
        this.artist(),
        this.mode(),
      );
      return;
    }
    // An out-of-range index is a no-op and must not touch persistence.
    if (this.queue().length < before) {
      this.#persistQueue();
    }
  }

  advance(): void {
    // A sink cleared by a freshly started track can emit a late finish; only
    // a track that actually played for a moment may advance the queue.
    if (Date.now() - this.#startedAt < 700) {
      return;
    }
    this.next(false);
  }

  stop(): void {
    invoke('stop_playback').catch((err) => this.lastError.set(String(err)));
    this.#store.clear();
    this.paused.set(false);
    this.#restarting = false;
    this.current.set(null);
    this.lastError.set(null);
    this.#history = [];
    this.#startedAt = 0;
    localStorage.removeItem(QUEUE_KEY);
  }

  /** Snapshot queue/index/mode so the next launch restores the playlist. */
  #persistQueue(): void {
    this.#store.persist(this.mode(), this.artist());
  }

  /** Restore the previous session's queue without auto-playing it. */
  private restoreQueue(): void {
    const state = this.#store.restore();
    if (!state) {
      return;
    }
    this.mode.set(state.mode);
    this.artist.set(state.artist);
  }

  setVolume(v: number): void {
    this.#settings.setVolume(v);
    // The slider already moved: if the engine refuses, say so instead of
    // leaving a control that lies about the current level.
    invoke('set_volume', { volume: this.volume() }).catch((err) =>
      this.lastError.set(String(err)),
    );
  }

  /** Play a raw stream URL (radio). */
  playRadio(url: string, title: string): void {
    this.paused.set(false);
    this.#startedFrom('radio');
    this.lastError.set(null);
    this.posMs.set(0);
    this.durationMs.set(0);
    this.current.set({ song_id: url, title, artist: null });
    invoke('play_radio', { url, title }).catch((e) => this.lastError.set(String(e)));
  }

  /** Play a podcast episode, resuming at `startMs` when known. */
  playPodcast(url: string, title: string, startMs = 0): void {
    this.paused.set(false);
    this.#startedFrom('podcast');
    this.lastError.set(null);
    this.posMs.set(startMs);
    this.durationMs.set(0);
    this.current.set({ song_id: url, title, artist: null });
    invoke('play_podcast', { url, title, startMs }).catch((e) =>
      this.lastError.set(String(e)),
    );
  }

  /**
   * Resume a local file at a saved position (bookmarks).
   *
   * The engine needs a moment before it can seek, so the seek is retried a few
   * times instead of firing once into a sink that is still opening.
   */
  async resumeLocal(
    path: string,
    title: string,
    artist: string | null,
    positionMs: number,
    attempt = 0,
  ): Promise<void> {
    if (attempt === 0) {
      this.playFile(path, title, artist);
    }
    await new Promise((resolve) => setTimeout(resolve, attempt === 0 ? 320 : 180));
    try {
      const target = Math.max(0, Math.floor(positionMs));
      await invoke('seek_to', { posMs: target });
      this.posMs.set(target);
    } catch {
      if (attempt < 8) {
        await this.resumeLocal(path, title, artist, positionMs, attempt + 1);
      }
    }
  }

  /** Play a single local file outside the library queue (cached episode). */
  playFile(path: string, title: string, artist?: string | null): void {
    this.#store.replace([{ id: path, title, artist: artist ?? null }], 0, [0]);
    this.mode.set('local');
    this.#startedFrom('local');
    this.artist.set(artist ?? '');
    this.paused.set(false);
    this.lastError.set(null);
    this.posMs.set(0);
    this.durationMs.set(0);
    this.current.set({ song_id: path, title, artist: artist ?? null });
    invoke('play_local_track', {
      path,
      title,
      artist: artist ?? null,
      replayGain: null,
    }).catch((e) => this.lastError.set(String(e)));
  }

  /**
   * Start `index` because the user asked for it.
   *
   * With crossfade on, a manual Next fades (capped at
   * `MANUAL_CROSSFADE_MAX_S`); a burst of presses — or a fade already in flight
   * — falls back to a hard cut. Prev never fades: going back is a return, not a
   * transition. The saved preference is never touched: the suppression is for
   * this skip only, so the user does not find their crossfade "broken" later.
   */
  #advanceManually(manual: boolean, index: number): void {
    const overlap = this.crossfadeSecs();
    if (!manual || overlap <= 0) {
      this.play(this.queue(), index, this.artist(), this.mode());
      return;
    }
    const now = Date.now();
    const burst = now - this.#lastManualSkip < MANUAL_SKIP_BURST_MS;
    this.#lastManualSkip = now;
    const song = this.queue()[index];
    if (!song || burst || this.#crossfading || this.paused()) {
      this.play(this.queue(), index, this.artist(), this.mode());
      return;
    }
    this.#crossfading = true;
    this.#beginCrossfade(song, index, Math.min(overlap, MANUAL_CROSSFADE_MAX_S), this.current()?.song_id ?? null);
  }

  /** Start the next track early so it overlaps the current one. */
  #maybeCrossfade(): void {
    if (this.#crossfading || this.paused()) {
      return;
    }
    const overlap = this.crossfadeSecs();
    if (overlap <= 0 || !this.current()) {
      return;
    }
    const duration = this.durationMs();
    // A track that cannot outlive its own fade never arms one: a short
    // interlude (or a long file with a broken VBR duration) satisfied the
    // window on its first tick, so it faded out from birth — the reported skip.
    if (duration <= 0 || duration <= overlap * 1000 || duration - this.posMs() > overlap * 1000) {
      return;
    }
    const nextIndex = this.#nextIndexForCrossfade();
    if (nextIndex < 0 || nextIndex === this.index()) {
      return;
    }
    const song = this.queue()[nextIndex];
    if (!song) {
      return;
    }
    this.#crossfading = true;
    this.#beginCrossfade(song, nextIndex, overlap, this.current()?.song_id ?? null);
  }

  /** Mirrors next() but returns -1 when the queue is truly over. */
  #nextIndexForCrossfade(): number {
    return nextIndexForCrossfade(this.order(), this.index(), this.repeat());
  }

  #beginCrossfade(song: Song, index: number, seconds: number, outgoingId: string | null): void {
    const mode = this.mode();
    const artist = this.artist();
    if (this.index() >= 0 && this.index() !== index) {
      this.#history.push(this.index());
      if (this.#history.length > 200) {
        this.#history.shift();
      }
    }
    this.#startedAt = Date.now();
    // The outgoing track counts as played when it passed the threshold.
    const finished = this.current();
    if (mode === 'server' && finished?.song_id && localStorage.getItem('gm.scrobbling') !== '0') {
      const halfMs = this.durationMs() * 0.5;
      if (this.posMs() >= Math.min(halfMs, 240_000)) {
        invoke('scrobble_song', { id: finished.song_id, submission: true }).catch(() => undefined);
      }
    }

    this.#store.replace(this.queue(), index, this.order());
    this.#startedFrom(mode);
    this.paused.set(false);
    this.lastError.set(null);
    this.posMs.set(0);
    this.durationMs.set(((song.duration ?? 0) as number) * 1000);
    const crossArtist = this.#artistOf(song, artist);
    this.current.set({
      song_id: song.id,
      title: song.title,
      artist: crossArtist || null,
      album: song.album ?? null,
      genre: song.genre ?? null,
      year: song.year ?? null,
      duration_secs: song.duration ?? null,
    });

    if (mode === 'server' && localStorage.getItem('gm.scrobbling') !== '0') {
      invoke('scrobble_song', { id: song.id, submission: false }).catch(() => undefined);
    }
    // The engine is told which track this fade claims to fade OUT: if the
    // track ended and the queue moved on while the command was in flight,
    // the engine refuses the stale fade instead of cutting the track the
    // queue just started (the reported skip).
    const args =
      mode === 'local'
        ? {
            path: song.id,
            title: song.title,
            artist,
            replayGain: this.#gainFor(song),
            seconds,
            outgoingId,
          }
        : { songId: song.id, title: song.title, artist, seconds, outgoingId };
    invoke(mode === 'local' ? 'crossfade_local' : 'crossfade_song', args).catch((e) =>
      this.lastError.set(String(e)),
    );
    this.#persistQueue();
  }

  seek(posMs: number): void {
    const current = this.current();
    if (!current) {
      return;
    }
    const target = Math.max(0, Math.floor(posMs));
    this.posMs.set(target);
    // Server tracks stream live: reopening at timeOffset keeps seeking usable.
    if (this.mode() === 'server') {
      invoke('seek_song', {
        songId: current.song_id,
        title: current.title,
        artist: current.artist ?? null,
        positionMs: target,
      }).catch((e) => this.lastError.set(String(e)));
      return;
    }
    invoke('seek_to', { posMs: target }).catch((e) => this.lastError.set(String(e)));
  }
}
