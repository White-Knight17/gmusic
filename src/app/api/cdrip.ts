import { Injectable, computed, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';

/** The disc's table of contents, as `cdrip_scan` reports it (sector offsets). */
export interface CdToc {
  first_track: number;
  track_offsets: number[];
  leadout: number;
}

/** One track of a MusicBrainz release. */
export interface ReleaseTrack {
  title: string;
  /** Milliseconds; a stub or an incomplete entry omits it. */
  length_ms: number | null;
}

/** One release candidate for the inserted disc. */
export interface CdRelease {
  /** MusicBrainz release id: the cover's handle and the tags' source. */
  id: string;
  artist: string;
  title: string;
  date: string | null;
  tracks: ReleaseTrack[];
  has_front_cover: boolean;
}

/** What `cdrip_scan` answers: the disc, its disc id and the releases. */
export interface CdScan {
  toc: CdToc;
  disc_id: string;
  releases: CdRelease[];
}

/** One line of the panel's track list: the CD number and its title. */
export interface DiscTrack {
  number: number;
  title: string;
  length_ms: number | null;
}

/** The formats the backend encodes (`RipFormat` on the Rust side). */
export type RipFormat = 'flac' | 'mp3' | 'wav';

/** One `cdrip-progress` report. */
export interface RipProgress {
  /** The CD track being ripped right now. */
  track: number;
  /** Tracks in this run. */
  total_tracks: number;
  /** Tracks already finished. */
  tracks_done: number;
  /** Microseconds the encoder has written for this track, when it said. */
  bytes_us: number | null;
  /** This track's share (0..=1), from the TOC's own length estimate. */
  fraction: number | null;
}

/** What a finished rip answered (the command's result and `cdrip-done`). */
export interface RipOutcome {
  tracks_done: number;
  cancelled: boolean;
  /** The artwork's own failure: the audio and its tags are whole without it. */
  cover_error: string | null;
}

/** The one request shape `cdrip_start` accepts (snake_case, like the backend). */
export interface RipRequest {
  toc: CdToc;
  device: string | null;
  release_id: string;
  artist: string;
  album: string;
  date: string | null;
  format: RipFormat;
  destination: string;
  tracks: { number: number; title: string }[];
}

/** Events the backend emits while a rip runs (`cdrip_start`'s own report). */
export const PROGRESS_EVENT = 'cdrip-progress';
export const DONE_EVENT = 'cdrip-done';

/**
 * The tracks of a release, numbered as the disc numbers them: a release lists
 * the media's tracks in order, and the TOC's `first_track` is where they start
 * (a disc that starts at 2 keeps its 2..N numbering).
 *
 * A release with no track list (its medium did not carry this disc id) answers
 * an empty list: the panel then has nothing to offer rather than invented
 * titles.
 */
export function discTracks(toc: CdToc | null, release: CdRelease | null): DiscTrack[] {
  if (!toc || !release) {
    return [];
  }
  return release.tracks.map((track, index) => ({
    number: toc.first_track + index,
    title: track.title,
    length_ms: track.length_ms,
  }));
}

/** The whole disc's share, as the total bar paints it (0..=1). */
export function totalFraction(progress: RipProgress | null): number {
  if (!progress || progress.total_tracks <= 0) {
    return 0;
  }
  const done = progress.tracks_done + (progress.fraction ?? 0);
  return Math.min(1, Math.max(0, done / progress.total_tracks));
}

/** The request the signals describe; `null` without a release or a folder. */
export function ripRequest(state: {
  toc: CdToc | null;
  release: CdRelease | null;
  format: RipFormat;
  folder: string | null;
  selected: readonly number[];
  tracks: readonly DiscTrack[];
  device?: string | null;
}): RipRequest | null {
  const { toc, release, folder } = state;
  if (!toc || !release || !folder) {
    return null;
  }
  const picks = state.tracks
    .filter((track) => state.selected.includes(track.number))
    .map((track) => ({ number: track.number, title: track.title }));
  if (picks.length === 0) {
    return null;
  }
  return {
    toc,
    device: state.device ?? null,
    release_id: release.id,
    artist: release.artist,
    album: release.title,
    date: release.date,
    format: state.format,
    destination: folder,
    tracks: picks,
  };
}

/**
 * Ripping the inserted CD (`odd/tasks/cd-rip.md`, T6): the panel's whole state
 * and the four IPC calls behind it.
 *
 * The rules the panel depends on and this service keeps:
 * - the scan is explicit (`scan()`), so opening the panel on an empty drive is
 *   an error message and not a spinner that never ends;
 * - every track of the chosen release is ticked when a scan lands, and a
 *   different release re-ticks its own list (S2: "pista por pista
 *   seleccionable");
 * - one rip at a time: `running` gates `canStart()`, and the backend refuses a
 *   second run on its own (`RIP_BUSY`) — the two agree, none of them guesses;
 * - the backend's error reaches the panel **verbatim** (`CD_PARANOIA_MISSING`,
 *   `FFMPEG_MISSING` included): the cause is named there, and a translation
 *   would only blur it.
 *
 * Nothing here opens a browser, writes a tag or touches a file: the backend
 * owns the drive, the tools and the disk.
 */
@Injectable({ providedIn: 'root' })
export class CdRip {
  /** Whether the panel is on screen. */
  readonly open = signal(false);
  /**
   * Whether the ripper is installed: `true`, `false`, or `null` while unknown
   * (not asked yet, or the check itself failed). Only an explicit `false`
   * disables the surface — an unknown one lets the user in to the real error.
   */
  readonly available = signal<boolean | null>(null);
  readonly scanning = signal(false);
  readonly toc = signal<CdToc | null>(null);
  readonly discId = signal<string>('');
  readonly releases = signal<CdRelease[]>([]);
  readonly releaseIndex = signal(0);
  /** The CD track numbers the user ticked. */
  readonly selected = signal<number[]>([]);
  readonly format = signal<RipFormat>('flac');
  readonly folder = signal<string | null>(null);
  readonly running = signal(false);
  /** The cancel was asked for and the backend has not answered yet. */
  readonly cancelling = signal(false);
  readonly progress = signal<RipProgress | null>(null);
  readonly outcome = signal<RipOutcome | null>(null);
  /** The backend's message, shown as it arrived. */
  readonly error = signal<string | null>(null);

  /** The release the user picked (the first one until they pick another). */
  readonly release = computed<CdRelease | null>(() => {
    const releases = this.releases();
    return releases[this.releaseIndex()] ?? null;
  });

  /** The chosen release's tracks, numbered as the disc numbers them. */
  readonly tracks = computed<DiscTrack[]>(() => discTracks(this.toc(), this.release()));

  /** The whole disc's progress, as the total bar paints it. */
  readonly totalFraction = computed(() => totalFraction(this.progress()));

  /** No track of the chosen release, no release, or no folder: no rip. */
  canStart(): boolean {
    return (
      !this.running() &&
      !this.scanning() &&
      this.available() !== false &&
      this.release() !== null &&
      this.folder() !== null &&
      this.selected().length > 0
    );
  }

  /** Ask the backend once whether `cd-paranoia` is installed. */
  async check(): Promise<void> {
    if (this.available() !== null) {
      return;
    }
    try {
      this.available.set(await invoke<boolean>('cdrip_available'));
    } catch {
      // An unknown ripper is not a missing one: the panel stays reachable and
      // `scan` reports the real cause.
    }
  }

  /**
   * Open the panel and read the drive. Every open re-reads the inserted disc:
   * a TOC left over from the previous one would label the new disc's tracks
   * with the old metadata, so the panel never reuses it (the failed-scan path
   * clears `toc`, and `scan()` is a full reset of the release selection).
   */
  async show(): Promise<void> {
    this.open.set(true);
    await this.check();
    await this.scan();
  }

  close(): void {
    this.open.set(false);
  }

  /**
   * Read the inserted disc and look it up. `device` names the drive on a
   * machine with more than one; `null` lets `cd-paranoia` search.
   */
  async scan(device: string | null = null): Promise<void> {
    if (this.scanning() || this.running()) {
      return;
    }
    this.scanning.set(true);
    this.error.set(null);
    this.outcome.set(null);
    this.progress.set(null);
    try {
      const scan = await invoke<CdScan>('cdrip_scan', { device });
      this.toc.set(scan.toc);
      this.discId.set(scan.disc_id);
      this.releases.set(scan.releases);
      this.pickRelease(0);
    } catch (err) {
      // The drive said something: no disc, no ripper, MusicBrainz unreachable.
      // It is the backend's own wording, which names the cause.
      this.error.set(String(err));
      this.toc.set(null);
      this.discId.set('');
      this.releases.set([]);
      this.selected.set([]);
    } finally {
      this.scanning.set(false);
    }
  }

  /** Choose one of the releases the disc id matched, re-ticking its tracks. */
  pickRelease(index: number): void {
    this.releaseIndex.set(index);
    this.selected.set(this.tracks().map((track) => track.number));
  }

  /** Tick or untick one track (S2: pista por pista). */
  toggleTrack(number: number): void {
    this.selected.update((selected) =>
      selected.includes(number)
        ? selected.filter((n) => n !== number)
        : [...selected, number].sort((a, b) => a - b),
    );
  }

  /** Tick every track of the chosen release. */
  selectAllTracks(): void {
    this.selected.set(this.tracks().map((track) => track.number));
  }

  /** The destination folder, picked with the shell's own dialog. */
  async pickFolder(): Promise<void> {
    try {
      const picked = await open({ directory: true, multiple: false });
      if (typeof picked === 'string' && picked.trim() !== '') {
        this.folder.set(picked);
      }
    } catch (err) {
      this.error.set(String(err));
    }
  }

  /**
   * Rip the ticked tracks. The promise settles when the run is over: the
   * outcome on success (a cancelled run is a success with `cancelled` set), the
   * backend's message otherwise.
   */
  async start(): Promise<void> {
    const request = ripRequest({
      toc: this.toc(),
      release: this.release(),
      format: this.format(),
      folder: this.folder(),
      selected: this.selected(),
      tracks: this.tracks(),
    });
    if (!request || !this.canStart()) {
      return;
    }
    this.running.set(true);
    this.cancelling.set(false);
    this.error.set(null);
    this.outcome.set(null);
    this.progress.set(null);
    const unlistenProgress = await listen<RipProgress>(PROGRESS_EVENT, (event) =>
      this.progress.set(event.payload),
    );
    const unlistenDone = await listen<RipOutcome>(DONE_EVENT, (event) => this.finish(event.payload));
    try {
      const outcome = await invoke<RipOutcome>('cdrip_start', { request });
      this.finish(outcome);
    } catch (err) {
      // `CD_PARANOIA_MISSING`, `FFMPEG_MISSING`, a failing tool's last words:
      // the message names the cause, so it is shown as it came.
      this.error.set(String(err));
    } finally {
      unlistenProgress();
      unlistenDone();
      this.running.set(false);
      this.cancelling.set(false);
    }
  }

  /** Ask the backend to stop the running rip at its next report. */
  async cancel(): Promise<void> {
    if (!this.running()) {
      return;
    }
    this.cancelling.set(true);
    try {
      const had = await invoke<boolean>('cdrip_cancel');
      if (!had) {
        // Nothing was running: the run already ended, and its own result closes
        // the panel's state.
        this.cancelling.set(false);
      }
    } catch (err) {
      this.error.set(String(err));
      this.cancelling.set(false);
    }
  }

  /** Same shape for the event and the command: one outcome, one screen. */
  private finish(outcome: RipOutcome): void {
    this.outcome.set(outcome);
    if (outcome.cover_error) {
      // Not an error: the tracks are whole, only the picture is missing.
      this.error.set(null);
    }
  }
}
