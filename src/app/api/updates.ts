import { Injectable, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

/** One downloadable file of a release (name, link and size in bytes). */
export interface ReleaseAsset {
  name: string;
  url: string;
  size: number;
}

/** A release newer than this build, as `check_app_update` reports it. */
export interface LatestRelease {
  /** Tag without its leading `v` (`v3.2.1` → `3.2.1`). */
  version: string;
  published_at: string | null;
  assets: ReleaseAsset[];
}

/*
 * The release's own page (`html_url` in the API body) is deliberately absent:
 * the project's instance is personal, and nothing in the app opens it
 * (`odd/tasks/no-forgejo-visits.md`). The backend still carries the field
 * because it is part of the wire shape it parses.
 */

/**
 * How this copy was installed (`update_install_action`): an AppImage updates
 * itself, a package gets the command for its manager, and `unknown` offers no
 * install path at all.
 */
export type InstallKind = 'appimage' | 'apt' | 'dnf' | 'unknown';

/** What the chip may offer for a newer release. */
export interface UpdateAction {
  kind: InstallKind;
  /** The line against the release's own package file, e.g.
   * `sudo dnf upgrade ./G-Music_9.9.9_amd64.rpm`. */
  command: string | null;
  /** Only an AppImage with a public key configured can install in-app. */
  can_install: boolean;
}

/** Payload of the `update-progress` event. */
export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

/** Where the install flow is, as the chip renders it. */
export type InstallState = 'idle' | 'downloading' | 'installing' | 'done' | 'failed';

/** Event the backend emits while the archive downloads, and when it is in. */
export const PROGRESS_EVENT = 'update-progress';
export const INSTALLED_EVENT = 'update-installed';

/**
 * Preferences key for the startup check. **On by default**: only an explicit
 * `0` turns it off, so a fresh install (and an old one) checks once.
 */
export const UPDATE_CHECK_KEY = 'gm.updateCheck';

/** The stored preference, defaulting to ON. */
export function updateCheckEnabled(): boolean {
  return localStorage.getItem(UPDATE_CHECK_KEY) !== '0';
}

/**
 * Whole percentage downloaded, or `null` while the size is unknown.
 *
 * Clamped on both ends: a server that announces a smaller size than it sends
 * must not paint `143%`.
 */
export function downloadPercent(progress: UpdateProgress | null): number | null {
  if (!progress || !progress.total || progress.total <= 0) {
    return null;
  }
  const percent = Math.round((progress.downloaded / progress.total) * 100);
  return Math.min(100, Math.max(0, percent));
}

/**
 * The project's public release notice: one anonymous check per run, shown as a
 * chip in the status bar.
 *
 * Silent by contract (S2 in `odd/tasks/app-update-check.md`): a failure is
 * `null` from the backend and the chip simply never appears — no error, no
 * dialog, no retry and no polling. With the preference off, no request is made
 * at all (S3).
 *
 * Installing is its own flow (`odd/tasks/auto-update.md`): only an AppImage
 * with a configured public key downloads and installs; every other install
 * gets the command its package manager wants, and the app never runs it.
 *
 * Nothing here opens a browser: the release page belongs to the project's own,
 * personal instance and the app never sends anyone there
 * (`odd/tasks/no-forgejo-visits.md`).
 */
@Injectable({ providedIn: 'root' })
export class AppUpdates {
  /** The newer release, or null: the status bar reads this. */
  readonly available = signal<LatestRelease | null>(null);
  readonly enabled = signal(updateCheckEnabled());
  /** How this copy was installed and what it may offer. */
  readonly action = signal<UpdateAction | null>(null);
  readonly state = signal<InstallState>('idle');
  readonly progress = signal<UpdateProgress | null>(null);
  /** The backend's message when an install was refused or failed. */
  readonly error = signal<string | null>(null);
  /**
   * The relaunch's own failure, kept apart from `error` (R4-003): by the time
   * `restart_app` runs the AppImage is already replaced.
   */
  readonly restartError = signal<string | null>(null);
  /** True for a moment after the command was copied. */
  readonly copied = signal(false);
  /** A manual check is in flight (the About card's own progress). */
  readonly checking = signal(false);
  /** The backend answered "nothing newer" to a manual check. */
  readonly checkedUpToDate = signal(false);
  /**
   * A manual check failed. Kept apart from `error`, which belongs to the
   * install: the startup path stays silent by contract, but a check the user
   * asked for has to answer.
   */
  readonly checkError = signal<string | null>(null);
  /** One check per run, however many callers ask for it. */
  #started = false;
  /** One manual check at a time. */
  #checking = false;

  /** Check once, if the preference allows it. Repeated calls are free. */
  start(): void {
    if (this.#started || !this.enabled()) {
      return;
    }
    this.#started = true;
    void this.check();
  }

  toggle(on: boolean): void {
    this.enabled.set(on);
    localStorage.setItem(UPDATE_CHECK_KEY, on ? '1' : '0');
    if (!on) {
      // Turning it off stops the check and takes the chip away with it.
      this.available.set(null);
      return;
    }
    // Enabling it is a request to know: check now, once.
    this.#started = false;
    this.start();
  }

  /**
   * A download or install is in flight, or just finished: the chip shows its
   * progress and must never offer a second run.
   */
  busy(): boolean {
    return (
      this.state() === 'downloading' ||
      this.state() === 'installing' ||
      this.state() === 'done'
    );
  }

  /**
   * The manual path (About card): the same request as the startup check, but
   * observable — `checking` while it runs, `checkedUpToDate` when nothing is
   * newer, and `checkError` when it could not ask.
   *
   * One at a time, and never while an install owns the card: a second request
   * could only race the one already in flight.
   */
  async checkNow(): Promise<void> {
    if (this.#checking || this.busy()) {
      return;
    }
    this.#checking = true;
    this.checking.set(true);
    this.checkedUpToDate.set(false);
    this.checkError.set(null);
    try {
      const release = await invoke<LatestRelease | null>('check_app_update');
      // The command names the release's own package file, so the version has
      // to be known before the action is asked for — and without a release
      // there is no chip, so no action to fetch either.
      const action = release
        ? await invoke<UpdateAction>('update_install_action', { version: release.version })
        : null;
      this.action.set(action);
      // A `null` release is the backend's "nothing newer": it also clears a
      // notice a previous check may have left behind.
      this.available.set(release);
      this.checkedUpToDate.set(release === null);
    } catch (err) {
      // The user asked, so silence would look like a dead button.
      this.checkError.set(String(err));
    } finally {
      this.#checking = false;
      this.checking.set(false);
    }
  }

  /** Whether the chip offers the in-app update instead of a command. */
  canInstall(): boolean {
    return this.action()?.can_install === true && !this.busy();
  }

  /** The command for a package install, or null when there is none. */
  command(): string | null {
    return this.action()?.command ?? null;
  }

  /**
   * Download, verify and install the update, then relaunch (S1).
   *
   * The backend refuses on its own (fail-closed key, not an AppImage, bad
   * signature, manifest disagreeing with the archive), so the message it
   * returns is shown verbatim; nothing on disk has changed in that case.
   */
  async install(): Promise<void> {
    const release = this.available();
    if (!release || !this.canInstall()) {
      return;
    }
    this.error.set(null);
    this.restartError.set(null);
    this.copied.set(false);
    this.progress.set(null);
    this.state.set('downloading');
    const unlisten = await listen<UpdateProgress>(PROGRESS_EVENT, (event) =>
      this.progress.set(event.payload),
    );
    const unlistenInstalled = await listen(INSTALLED_EVENT, () => this.state.set('installing'));
    try {
      await invoke('install_app_update', { version: release.version });
    } catch (err) {
      // The install outcome owns `state`: nothing on disk was replaced, so the
      // backend's refusal is the whole story.
      this.error.set(String(err));
      this.state.set('failed');
      return;
    } finally {
      unlisten();
      unlistenInstalled();
    }
    // The AppImage is already replaced at this point.
    this.state.set('done');
    // The relaunch is its own concern (R4-003): this process still runs the old
    // file, so it goes through the one command that already owns that
    // (`restart_app`). A relaunch that fails leaves the new file in place —
    // reporting that as a failed *install* would make the user download a file
    // that is already updated, so it gets its own signal instead.
    try {
      await invoke('restart_app');
    } catch (err) {
      this.restartError.set(String(err));
    }
  }

  /** Copy the package-manager command; the app never runs it. */
  async copyCommand(): Promise<void> {
    const command = this.command();
    if (!command) {
      return;
    }
    try {
      await navigator.clipboard.writeText(command);
      this.copied.set(true);
      setTimeout(() => this.copied.set(false), 1500);
    } catch {
      // A clipboard the browser refuses simply leaves the text selectable.
    }
  }

  private async check(): Promise<void> {
    try {
      const release = await invoke<LatestRelease | null>('check_app_update');
      // Same shape as `checkNow`: the command needs the release's version.
      const action = release
        ? await invoke<UpdateAction>('update_install_action', { version: release.version })
        : null;
      this.action.set(action);
      if (release) {
        this.available.set(release);
      }
    } catch {
      // Offline, host down or malformed answer: no notice, no error.
    }
  }
}
