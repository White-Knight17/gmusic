import { Injectable, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';

/**
 * The version whose notes the user has already read. Written only by the
 * dialog's own acknowledgement (`odd/tasks/whats-new.md`, S1/S2).
 */
export const SEEN_KEY = 'gm.whatsNewSeen';

/** One `#### Heading` of the release, with the items under it. */
export interface WhatsNewGroup {
  heading: string;
  items: string[];
}

/** The notes of the running release, as `whats_new` reports them. */
export interface WhatsNewNotes {
  version: string;
  sections: WhatsNewGroup[];
}

/** The last version whose notes were acknowledged, or `''`. */
export function seenVersion(): string {
  return (localStorage.getItem(SEEN_KEY) ?? '').trim();
}

/**
 * Whether these notes are news for `seen`.
 *
 * `null` is the backend's silence — the release has no changelog section, so
 * there is nothing to say and no popup (S3). Empty notes are the same silence:
 * a dialog with no items is worse than no dialog. A version the user has
 * already acknowledged never comes back on its own (S1/S2).
 */
export function shouldAnnounce(notes: WhatsNewNotes | null, seen: string): boolean {
  if (!notes) {
    return false;
  }
  const version = notes.version.trim();
  if (!version || notes.sections.length === 0) {
    return false;
  }
  return version !== seen.trim();
}

/**
 * The "what's new" popup: the changelog section of the running version, read
 * from the binary through `whats_new` — **no network** at all (S3).
 *
 * It opens once per version: at startup when the running version differs from
 * the one in `gm.whatsNewSeen`, and on request from the About card (S2).
 *
 * It explains the release and stops there: there is no link to the project's
 * own instance, which is personal (`odd/tasks/no-forgejo-visits.md`).
 */
@Injectable({ providedIn: 'root' })
export class WhatsNew {
  /** The notes on screen, or null when the release has none. */
  readonly notes = signal<WhatsNewNotes | null>(null);
  /** Whether the dialog is on screen. */
  readonly open = signal(false);

  /** One startup decision per run, however many callers ask for it. */
  #started = false;
  /** `whats_new` answers once: the changelog is welded into the binary. */
  #loaded: WhatsNewNotes | null = null;
  #hasLoaded = false;

  /**
   * Startup: decide once whether the popup has something new to say.
   *
   * Silent by contract: a backend that answers nothing (or fails) leaves no
   * notes and no dialog, with no error and no retry.
   */
  async start(): Promise<void> {
    if (this.#started) {
      return;
    }
    this.#started = true;
    const notes = await this.#load();
    if (shouldAnnounce(notes, seenVersion())) {
      this.open.set(true);
    }
  }

  /**
   * The About card's **Ver novedades**: show the running version's notes
   * again, whether or not they were acknowledged.
   */
  async show(): Promise<void> {
    const notes = await this.#load();
    this.open.set(notes !== null && notes.sections.length > 0);
  }

  close(): void {
    this.open.set(false);
  }

  /** Acknowledge the notes: this version never opens on its own again (S2). */
  markSeen(): void {
    const version = this.notes()?.version?.trim();
    if (version) {
      localStorage.setItem(SEEN_KEY, version);
    }
  }

  async #load(): Promise<WhatsNewNotes | null> {
    if (this.#hasLoaded) {
      return this.#loaded;
    }
    this.#hasLoaded = true;
    try {
      const notes = await invoke<WhatsNewNotes | null>('whats_new');
      this.#loaded = notes ?? null;
    } catch {
      // Offline does not apply — the notes are inside the binary — but a
      // backend that refuses must not turn into a dialog or an error.
      this.#loaded = null;
    }
    this.notes.set(this.#loaded);
    return this.#loaded;
  }
}
