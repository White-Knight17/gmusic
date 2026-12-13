import { Injectable, computed, signal } from '@angular/core';

export type PrefSection =
  | 'general'
  | 'player'
  | 'hotkeys'
  | 'audio'
  | 'library'
  | 'internet'
  | 'appearance';

const SECTIONS = new Set<PrefSection>([
  'general', 'player', 'hotkeys', 'audio', 'library', 'internet', 'appearance',
]);

/**
 * Small shared UI state: the Preferences dialog and the notifications that
 * other views need (so a saved setting shows up without reloading the app).
 *
 * Kept deliberately tiny — only cross-component signals live here.
 */
@Injectable({ providedIn: 'root' })
export class UiState {
  readonly prefs = signal(false);
  readonly prefsSection = signal<PrefSection>('general');

  /** Narrow an unknown value back to the union (storage reads). */
  isPrefSection(value: unknown): value is PrefSection {
    return typeof value === 'string' && SECTIONS.has(value as PrefSection);
  }

  /** Bumped when the SoundCloud client id changes. */
  readonly soundcloudVersion = signal(0);

  /** Bumped when the genre hierarchy is edited. */
  readonly genreGroupsVersion = signal(0);

  bumpGenreGroups(): void {
    this.genreGroupsVersion.update((value) => value + 1);
  }

  /** Bumped when a bookmark is saved or removed. */
  readonly bookmarksVersion = signal(0);

  /** MusicBee's Now Playing Assistant (Alt+J). */
  readonly assistant = signal(false);

  /** Dialogs currently on screen: Escape cancels them instead of navigating. */
  readonly #modals = signal(0);
  readonly modalOpen = computed(() => this.#modals() > 0);

  pushModal(): void {
    this.#modals.update((count) => count + 1);
  }

  popModal(): void {
    this.#modals.update((count) => Math.max(0, count - 1));
  }

  /** Bumped when Ctrl+A asks the library to select every visible track. */
  readonly selectAllRequest = signal(0);

  requestSelectAll(): void {
    this.selectAllRequest.update((value) => value + 1);
  }

  /** Bumped when a hotkey asks the transport bar to save a bookmark. */
  readonly bookmarkRequest = signal(0);

  requestBookmark(): void {
    this.bookmarkRequest.update((value) => value + 1);
  }

  /** A hotkey asked to edit the tags of this file (Alt+Enter). */
  readonly editTagsRequest = signal<string | null>(null);

  requestEditTags(path: string): void {
    this.editTagsRequest.set(path);
  }

  openPrefs(section: PrefSection = 'general'): void {
    this.prefsSection.set(section);
    this.prefs.set(true);
  }

  closePrefs(): void {
    this.prefs.set(false);
  }

  togglePrefs(): void {
    this.prefs.update((open) => !open);
  }

  bumpSoundcloud(): void {
    this.soundcloudVersion.update((value) => value + 1);
  }

  bumpBookmarks(): void {
    this.bookmarksVersion.update((value) => value + 1);
  }

  toggleAssistant(): void {
    this.assistant.update((open) => !open);
  }
}
