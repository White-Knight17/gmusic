import { Component, computed, effect, inject, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { PlayerService } from '../../api/player';
import { LocalRatingsApi } from '../../api/local';
import { LocalLibrary } from '../../api/local-library';
import { LocalFavoritesApi } from '../../api/favorites';
import type { LocalTrack } from '../../api/local';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { UiState } from '../../ui/ui-state';
import { WaveformComponent } from '../../ui/waveform.component';
import { formatMs } from '../../ui/format';
import { clampSeek } from '../../api/seek';

/**
 * Buckets asked of the engine for the transport's envelope (S9). The bar is
 * about 200 columns wide, so this is more resolution than the screen has: the
 * strip folds it down instead of asking again on every resize.
 */
const WAVE_BUCKETS = 512;

/** How long the "bookmark saved" confirmation stays in the bar. */
const BOOKMARK_NOTE_MS = 4_000;

/**
 * An envelope the strip can trust: numbers, in `0..=1`.
 *
 * The engine normalizes, but a wire is not a promise: `null`, a string or a
 * `NaN` would otherwise paint a flat line and pass it off as the track's shape.
 * Nothing usable means no envelope at all, and the bar falls back to the plain
 * one. The DJ platters keep the same guard in `dj-view.component.ts`.
 */
function cleanPeaks(value: unknown): readonly number[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value
    .filter((sample): sample is number => typeof sample === 'number' && Number.isFinite(sample))
    .map((sample) => Math.min(1, Math.max(0, sample)));
}

@Component({
  selector: 'app-now-playing',
  imports: [Icon, WaveformComponent],
  templateUrl: './now-playing.component.html',
  styleUrl: './now-playing.component.scss',
})
export class NowPlayingBar {
  readonly i18n = inject(I18n);
  readonly #ui = inject(UiState);
  readonly #ratings = inject(LocalRatingsApi);
  readonly #library = inject(LocalLibrary);
  readonly #favorites = inject(LocalFavoritesApi);
  readonly ratings = signal<Record<string, number>>({});
  readonly stars = [1, 2, 3, 4, 5];
  readonly player = inject(PlayerService);

  /** Bar fill as a 0..1 scale: the CSS transition animates `transform`, not
   * `width`, so the bar never triggers layout on the audio timeline updates. */
  readonly progressScale = computed(() => Math.min(1, Math.max(0, this.progressPct() / 100)));

  /**
   * The playing track's shape, empty when there is none to paint (S9).
   *
   * Empty is the honest default and the fallback: a stream, a radio, a podcast
   * or a file nothing decodes has no envelope, and the bar is then exactly the
   * plain one it always was. An invented waveform would be worse than none.
   */
  readonly wavePeaks = signal<readonly number[]>([]);
  /** Answers per path for the session: a seek or a re-render never re-decodes. */
  readonly #waves = new Map<string, readonly number[]>();
  /** The last path an envelope was asked for, so a tick asks once. */
  #waveAsked: string | null = null;
  /** Invalidates an answer that arrives after the track changed. */
  #waveTicket = 0;

  readonly progressPct = computed(() => {
    const total = this.player.durationMs();
    if (total <= 0) {
      return 0;
    }
    return Math.min(100, (this.player.posMs() / total) * 100);
  });

  /** One click from the transport to the equalizer (Preferences > Audio). */
  openEqualizer(): void {
    this.#ui.openPrefs('audio');
  }

  /**
   * Keyboard seek. The element already announces itself as a slider
   * (`role="slider"`), so it has to answer arrows: 5 s, 30 s with Shift, and
   * Home/End for the extremes. Without this the role promises an interaction
   * that does not exist.
   */
  onSeekKey(event: KeyboardEvent): void {
    const total = this.player.durationMs();
    const step = event.shiftKey ? 30_000 : 5_000;
    switch (event.key) {
      case 'ArrowRight':
        this.player.seek(clampSeek(this.player.posMs(), step, total));
        break;
      case 'ArrowLeft':
        this.player.seek(clampSeek(this.player.posMs(), -step, total));
        break;
      case 'Home':
        this.player.seek(0);
        break;
      case 'End':
        this.player.seek(total);
        break;
      default:
        return;
    }
    event.preventDefault();
  }

  seekFromEvent(event: MouseEvent): void {
    const bar = event.currentTarget as HTMLElement;
    const rect = bar.getBoundingClientRect();
    const ratio = (event.clientX - rect.left) / rect.width;
    this.player.seek(ratio * this.player.durationMs());
  }

  fmt(ms: number): string {
    return formatMs(ms);
  }

  constructor() {
    void this.#library.start();
    // The ♥ answers from the shared cache, read once per run: the row menu and
    // the bar agree without a second read after every write.
    void this.#favorites.ensureLoaded().catch(() => undefined);
    this.#ratings
      .all()
      .then((map) => this.ratings.set(map ?? {}))
      .catch(() => undefined);
    // The shape of the bar follows three things: the preference (S1), whether
    // the track is a local file, and whether the engine answered an envelope.
    effect(() => {
      const on = this.player.waveBar();
      const current = this.player.current();
      // A server track, a radio or a podcast is an id or a URL, not a file: the
      // engine can only read the envelope of a path it can open. `mode` alone is
      // not enough, because a radio keeps whatever mode was last set.
      const path =
        on && this.player.mode() === 'local' && current?.song_id.startsWith('/')
          ? current.song_id
          : null;
      if (!path) {
        // Plain bar by choice (or nothing to decode): forget the last ask so
        // switching the preference back on paints without another decode.
        this.#waveAsked = null;
        this.wavePeaks.set([]);
        return;
      }
      if (path === this.#waveAsked) {
        return;
      }
      this.#waveAsked = path;
      const cached = this.#waves.get(path);
      if (cached !== undefined) {
        this.wavePeaks.set(cached);
        return;
      }
      // The previous track's shape must not stay under a new one while the
      // answer travels: the plain bar is honest, the wrong wave is not.
      this.wavePeaks.set([]);
      const ticket = ++this.#waveTicket;
      invoke<{ peaks?: number[] } | null>('track_waveform', { path, buckets: WAVE_BUCKETS }).then(
        (wave) => {
          if (this.#waveTicket === ticket) {
            this.#rememberWave(path, cleanPeaks(wave?.peaks));
          }
        },
        () => {
          // The engine refused (a live stream, an unknown length, a format
          // nothing decodes): plain bar, and one try per path per session.
          if (this.#waveTicket === ticket) {
            this.#rememberWave(path, []);
          }
        },
      );
    });
    // The bookmarks the engine holds: the button reflects the track on air and
    // any save/remove made anywhere in the app.
    effect(() => {
      this.#ui.bookmarksVersion();
      this.#loadBookmarks();
    });
    // Ctrl+B (or whatever the binding is) asks the transport bar to bookmark.
    effect(() => {
      const request = this.#ui.bookmarkRequest();
      if (request > 0) {
        void this.saveBookmark();
      }
    });
  }

  /** Keep one path's answer so revisiting it paints without a new decode. */
  #rememberWave(path: string, peaks: readonly number[]): void {
    this.#waves.set(path, peaks);
    this.wavePeaks.set(peaks);
  }

  /** MusicBee shows the current track's rating right in the player bar. */
  /** Does the track on air carry a saved position? */
  isBookmarked(songId: string | undefined): boolean {
    return !!songId && this.bookmarkedIds().has(songId);
  }

  ratingFor(songId: string): number {
    // Local files live in the shared library store, so a rating set anywhere
    // (hotkey, table, album page) shows up here immediately.
    if (songId.startsWith('/')) {
      return this.#library.ratings()[songId] ?? 0;
    }
    return this.ratings()[songId] ?? 0;
  }

  /**
   * The file path in course, or null. A server song, a radio or a podcast is
   * an id or a URL, not a path — the ♥ is the app's own mark on local files,
   * so it does not appear for those (same check the waveform uses).
   */
  readonly favoritePath = computed(() => {
    const current = this.player.current();
    if (this.player.mode() !== 'local' || !current?.song_id.startsWith('/')) {
      return null;
    }
    return current.song_id;
  });

  readonly isFavorite = computed(() => {
    const path = this.favoritePath();
    return path !== null && this.#favorites.has(path);
  });

  /** The stored state, inverted: the command sets a value, it never flips. */
  async toggleFavorite(): Promise<void> {
    const path = this.favoritePath();
    if (!path) {
      return;
    }
    try {
      await this.#favorites.set(path, !this.#favorites.has(path));
    } catch (err) {
      this.player.lastError.set(String(err));
    }
  }

  readonly savingBookmark = signal(false);
  /**
   * Tracks that already carry a bookmark, so the button says so instead of
   * looking identical before and after saving (`bookmark.saved` existed in
   * both dictionaries and was never rendered).
   */
  readonly bookmarkedIds = signal<ReadonlySet<string>>(new Set());
  /** Transient confirmation of a save, next to the artist in the bar. */
  readonly bookmarkNote = signal<string | null>(null);
  #bookmarkNoteTimer: ReturnType<typeof setTimeout> | null = null;

  #loadBookmarks(): void {
    invoke<{ path?: string }[]>('list_bookmarks')
      .then((rows) => {
        const paths = new Set<string>();
        for (const row of rows ?? []) {
          if (typeof row?.path === 'string') {
            paths.add(row.path);
          }
        }
        this.bookmarkedIds.set(paths);
      })
      .catch(() => undefined);
  }

  /** Save the current position so it can be resumed later (bookmarks). */
  async saveBookmark(): Promise<void> {
    const current = this.player.current();
    if (!current || this.player.mode() !== 'local' || this.savingBookmark()) {
      return;
    }
    this.savingBookmark.set(true);
    try {
      const position = Math.max(1, Math.round(this.player.posMs()));
      await (invoke('save_bookmark', {
        path: current.song_id,
        title: current.title,
        artist: current.artist ?? null,
        positionMs: position,
        note: null,
      }) as Promise<unknown>);
      this.#ui.bumpBookmarks();
      this.bookmarkedIds.update((ids) => new Set(ids).add(current.song_id));
      this.#noteSaved(position);
    } catch (err) {
      this.player.lastError.set(String(err));
    } finally {
      this.savingBookmark.set(false);
    }
  }

  #noteSaved(positionMs: number): void {
    if (this.#bookmarkNoteTimer !== null) {
      clearTimeout(this.#bookmarkNoteTimer);
    }
    this.bookmarkNote.set(`${this.i18n.t('bookmark.saved')} · ${this.fmt(positionMs)}`);
    this.#bookmarkNoteTimer = setTimeout(() => {
      this.bookmarkNote.set(null);
      this.#bookmarkNoteTimer = null;
    }, BOOKMARK_NOTE_MS);
  }

  async setRating(star: number): Promise<void> {
    const current = this.player.current();
    if (!current || this.player.mode() !== 'local') {
      return;
    }
    if (current.song_id.startsWith('/')) {
      // Shared store: same toggle semantics, one source of truth.
      await this.#library.setRating({ path: current.song_id } as LocalTrack, star);
      return;
    }
    const next = this.ratingFor(current.song_id) === star ? 0 : star;
    this.ratings.update((map) => ({ ...map, [current.song_id]: next }));
    try {
      await this.#ratings.set(current.song_id, next);
    } catch {
      // Rating write failures are non-fatal for playback.
    }
  }
}
