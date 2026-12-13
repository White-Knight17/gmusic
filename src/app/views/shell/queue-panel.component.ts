import { Component, ElementRef, computed, effect, inject, signal, viewChild } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { logOnce } from '../../api/diagnostics';
import { PlayerService } from '../../api/player';
import { I18n } from '../../i18n/i18n.service';
import { formatMs, formatTime } from '../../ui/format';
import type { Song } from '../../api/subsonic';
import { Lyrics, LyricLine, activeLyricIndex, parseLrc } from '../../api/lyrics';
import { Icon } from '../../ui/icon.component';
import { UiState } from '../../ui/ui-state';

type PanelTab = 'queue' | 'info' | 'lyrics' | 'cover' | 'bookmarks';

/**
 * How long a confirmation stays on screen (S2). Four seconds is the user's own
 * "3 o 4 segundos": long enough to read a path, short enough not to linger.
 */
const NOTE_TTL_MS = 4_000;

/**
 * Row pitch in pixels: `.upnext .row` is 28px tall in the stylesheet and the
 * global `box-sizing: border-box` makes that the full box, separator border
 * included. The window reserves the rows it does not paint as spacer height at
 * exactly this step, so no row is ever measured (S1).
 */
const ROW_PITCH = 28;

/**
 * Rows painted beyond the viewport. A fast scroll must not show a blank band,
 * and the count stays a band around the screen instead of the queue length.
 */
const OVERSCAN_ROWS = 8;

/**
 * MusicBee-style right panel: queue, track info, lyrics and artwork as tabs.
 * Always visible; content sections handle the "nothing playing" case.
 */
@Component({
  selector: 'app-queue-panel',
  imports: [Icon],
  templateUrl: './queue-panel.component.html',
  styleUrl: './queue-panel.component.scss',
})
export class QueuePanel {
  readonly player = inject(PlayerService);
  readonly i18n = inject(I18n);
  readonly #ui = inject(UiState);

  readonly tab = signal<PanelTab>(
    (localStorage.getItem('gm.rightTab') as PanelTab) || 'queue',
  );
  readonly cover = signal<string | null>(null);
  readonly coverLoading = signal(false);
  readonly lyrics = signal<Lyrics | null>(null);
  readonly lyricsLoading = signal(false);
  /** Online lookup / sidecar save in flight. */
  readonly lyricsBusy = signal(false);
  readonly lyricsNote = signal<string | null>(null);
  /** Pending dismissal of a confirmation; errors stay until the next action. */
  #noteTimer: ReturnType<typeof setTimeout> | null = null;
  readonly lyricBox = viewChild<ElementRef<HTMLElement>>('lyricBox');

  readonly lyricLines = computed<LyricLine[]>(() => {
    const lyrics = this.lyrics();
    return lyrics?.synced ? parseLrc(lyrics.text) : [];
  });

  readonly activeLine = computed(() => activeLyricIndex(this.lyricLines(), this.player.posMs()));
  readonly fetchingCover = signal(false);

  /** Saved positions (audiobooks, podcasts, mixes). */
  readonly bookmarks = signal<
    { id: string; path: string; title: string; artist: string; position_ms: number; updated_at: number }[]
  >([]);

  async reloadBookmarks(): Promise<void> {
    try {
      this.bookmarks.set(
        await (invoke('list_bookmarks') as Promise<
          { id: string; path: string; title: string; artist: string; position_ms: number; updated_at: number }[]
        >),
      );
    } catch {
      this.bookmarks.set([]);
    }
  }

  resumeBookmark(bookmark: { path: string; title: string; artist: string; position_ms: number }): void {
    void this.player.resumeLocal(
      bookmark.path,
      bookmark.title,
      bookmark.artist || null,
      bookmark.position_ms,
    );
  }

  async removeBookmark(id: string): Promise<void> {
    try {
      await (invoke('remove_bookmark', { id }) as Promise<void>);
      this.bookmarks.update((list) => list.filter((bookmark) => bookmark.id !== id));
      this.#ui.bumpBookmarks();
    } catch {
      // Nothing to do: the row stays and can be retried.
    }
  }

  fmtPosition(ms: number): string {
    return formatMs(ms);
  }

  /** Look up the playing album's artwork online (cached, files untouched). */
  async fetchCover(): Promise<void> {
    const current = this.player.current();
    if (!current?.album || !current.artist || this.fetchingCover()) {
      return;
    }
    this.fetchingCover.set(true);
    try {
      const uri = await (invoke('download_cover', {
        artist: current.artist,
        album: current.album,
      }) as Promise<string | null>);
      if (uri) {
        this.cover.set(uri);
      }
    } catch {
      // Network/MusicBrainz failures are non-fatal: keep the placeholder.
    } finally {
      this.fetchingCover.set(false);
    }
  }
  /** Album thumbnails for the queue rows, cached by album name. */
  readonly thumbs = signal<Record<string, string>>({});
  #thumbRequests = new Set<string>();

  thumbFor(song: { album?: string | null; id: string }): string | null {
    const key = song.album ?? song.id;
    return this.thumbs()[key] ?? null;
  }

  /**
   * Covers of the first track of each album, for the rows the user can see:
   * the current track and what comes next — never the history, even though the
   * local panel now keeps it on screen. Slicing the whole queue blindly
   * prefetched played rows and left the visible ones as placeholders (native
   * review R2-001/R3-001/R4-001).
   */
  #loadThumbs(): void {
    const local = this.player.mode() === 'local';
    const seen = new Set<string>();
    for (const { song } of this.queueRows().filter((row) => row.state !== 'played').slice(0, 12)) {
      const key = song.album ?? song.id;
      if (seen.has(key) || this.#thumbRequests.has(key)) {
        continue;
      }
      // The server hands a cover id per song; local files read their own art.
      const request = local
        ? invoke<string | null>('local_cover', { path: song.id })
        : song.cover_art
          ? invoke<string | null>('cover_art_url', { id: song.cover_art })
          : null;
      if (!request) {
        continue;
      }
      seen.add(key);
      this.#thumbRequests.add(key);
      request
        .then((uri) => {
          if (uri) {
            this.thumbs.update((map) => ({ ...map, [key]: uri }));
          }
        })
        .catch((err) => logOnce('queue.thumb-failed', err));
    }
  }

  readonly sortKey = signal<'queue' | 'title' | 'artist' | 'album' | 'duration'>('queue');
  readonly sortAsc = signal(true);

  /**
   * Row numbering: `absolute` shows the real position in the queue (it does
   * not move as playback advances), `relative` counts 1..N from the next track.
   */
  readonly numbering = signal<'absolute' | 'relative'>(
    (localStorage.getItem('gm.queueNumbering') as 'absolute' | 'relative') || 'absolute',
  );

  toggleNumbering(): void {
    const next = this.numbering() === 'absolute' ? 'relative' : 'absolute';
    this.numbering.set(next);
    localStorage.setItem('gm.queueNumbering', next);
  }

  sortQueue(key: 'queue' | 'title' | 'artist' | 'album' | 'duration'): void {
    this.sortKey.set(key);
    this.player.sortQueue(key, this.sortAsc());
  }

  toggleSortDirection(): void {
    this.sortAsc.update((v) => !v);
    this.player.sortQueue(this.sortKey(), this.sortAsc());
  }

  /** Last highlighted line, so the panel only scrolls when it actually moves. */
  #lastLine = -1;

  /**
   * The queue list: its own scroll container, and the offset that decides which
   * rows exist in the DOM (S1).
   */
  readonly queueList = viewChild<ElementRef<HTMLElement>>('queueList');
  readonly queueScroll = signal(0);
  /** Visible height of the list; enough for ~11 rows before the first measure. */
  readonly queueViewport = signal(ROW_PITCH * 11);

  /** The window follows the offset: rows are never measured. */
  onQueueScroll(event: Event): void {
    this.queueScroll.set((event.target as HTMLElement).scrollTop);
  }

  constructor() {
    // The list is the only view of the queue, so the playhead must stay on
    // screen: when the track (or the queue under it) changes, bring the current
    // row into view with a fixed-pitch offset — no row is measured, and a row
    // that is already visible is left alone so a manual scroll is not undone.
    effect(() => {
      const list = this.queueList()?.nativeElement;
      const mode = this.player.mode();
      const index = this.player.index();
      // A reordered or refilled queue moves the rows under the playhead.
      this.player.queue();
      // And the reveal waits for the panel to have a real height.
      this.queueViewport();
      if (!list || mode !== 'local' || index < 0 || list.clientHeight <= 0) {
        return;
      }
      const top = index * ROW_PITCH;
      const viewport = list.clientHeight;
      if (top >= list.scrollTop && top + ROW_PITCH <= list.scrollTop + viewport) {
        return;
      }
      const context = Math.max(0, Math.floor(Math.floor(viewport / ROW_PITCH) / 2) - 1);
      list.scrollTop = Math.max(0, top - context * ROW_PITCH);
      this.queueScroll.set(list.scrollTop);
    });
    // How many rows fit decides how many exist: measured once the panel has a
    // layout, and again on every resize.
    effect((onCleanup) => {
      const list = this.queueList()?.nativeElement;
      if (!list) {
        return;
      }
      const measure = () => this.queueViewport.set(list.clientHeight);
      const observer = new ResizeObserver(measure);
      observer.observe(list);
      measure();
      onCleanup(() => observer.disconnect());
    });
    effect(() => {
      const index = this.activeLine();
      if (index === this.#lastLine) {
        return;
      }
      this.#lastLine = index;
      const box = this.lyricBox()?.nativeElement;
      const line = box?.querySelector(`[data-idx="${index}"]`) as HTMLElement | null;
      line?.scrollIntoView({ block: 'center', behavior: 'smooth' });
    });
    effect(() => {
      // A bookmark saved from the transport bar refreshes this list.
      this.#ui.bookmarksVersion();
      void this.reloadBookmarks();
    });
    effect(() => {
      // Re-run whenever the queue changes so new albums get their covers.
      this.queueRows();
      this.player.mode();
      this.#loadThumbs();
    });
    effect(() => {
      const current = this.player.current();
      const mode = this.player.mode();
      this.lyrics.set(null);
      this.#lastLine = -1;
      if (!current) {
        this.cover.set(null);
        this.coverLoading.set(false);
        return;
      }
      if (mode === 'server' && current.song_id) {
        const art = this.#currentSong()?.cover_art ?? null;
        if (!art) {
          this.cover.set(null);
          this.coverLoading.set(false);
          return;
        }
        this.coverLoading.set(true);
        const requested = art;
        invoke<string | null>('cover_art_url', { id: art })
          .then((url) => {
            if (this.#currentSong()?.cover_art === requested) {
              this.cover.set(url);
            }
          })
          .catch((err) => logOnce('panel.cover-art-failed', err))
          .finally(() => {
            if (this.#currentSong()?.cover_art === requested) {
              this.coverLoading.set(false);
            }
          });
        if (this.tab() === 'lyrics') {
          this.#loadLyrics(current.song_id);
        }
      } else if (mode === 'local' && current.song_id) {
        // Keep the artwork that is already visible while the new one loads.
        this.coverLoading.set(true);
        const requested = current.song_id;
        invoke<string | null>('local_cover', { path: requested })
          .then((uri) => {
            if (this.player.current()?.song_id === requested) {
              this.cover.set(uri);
            }
          })
          .catch((err) => logOnce('panel.local-cover-failed', err))
          .finally(() => {
            if (this.player.current()?.song_id === requested) {
              this.coverLoading.set(false);
            }
          });
        if (this.tab() === 'lyrics') {
          this.#loadLyrics(current.song_id);
        }
      } else {
        this.cover.set(null);
        this.coverLoading.set(false);
      }
    });
  }

  setTab(tab: PanelTab): void {
    this.tab.set(tab);
    localStorage.setItem('gm.rightTab', tab);
    if (tab === 'lyrics') {
      const current = this.player.current();
      if (current && this.player.mode() === 'local') {
        this.#loadLyrics(current.song_id);
      }
    }
  }

  /**
   * The note under the lyrics. A confirmation retires on its own (S2) so the
   * panel does not keep a stale "Guardado en …" wrapped under the text; a
   * failure or "not found" has to stay until the next try.
   */
  #setNote(note: string | null, autoClear = false): void {
    if (this.#noteTimer !== null) {
      clearTimeout(this.#noteTimer);
      this.#noteTimer = null;
    }
    this.lyricsNote.set(note);
    if (autoClear && note) {
      this.#noteTimer = setTimeout(() => {
        this.lyricsNote.set(null);
        this.#noteTimer = null;
      }, NOTE_TTL_MS);
    }
  }

  #loadLyrics(path: string): void {
    this.lyricsLoading.set(true);
    this.#setNote(null);
    invoke<Lyrics | null>('local_lyrics', { path })
      .then((lyrics) => this.lyrics.set(lyrics))
      .catch(() => this.lyrics.set(null))
      .finally(() => this.lyricsLoading.set(false));
  }

  /** LRCLIB lookup for the current track (cached by the backend). */
  async fetchOnline(): Promise<void> {
    const current = this.player.current();
    if (!current || this.lyricsBusy()) {
      return;
    }
    this.lyricsBusy.set(true);
    this.#setNote(null);
    try {
      const lyrics = await (invoke('fetch_lyrics', {
        artist: current.artist ?? '',
        title: current.title,
        album: current.album ?? '',
        duration: Math.round((this.player.durationMs() || 0) / 1000),
      }) as Promise<Lyrics | null>);
      if (lyrics) {
        this.lyrics.set(lyrics);
      } else {
        this.#setNote(this.i18n.t('lyrics.notFound'));
      }
    } catch (err) {
      this.#setNote(String(err));
    } finally {
      this.lyricsBusy.set(false);
    }
  }

  /** Write the lyrics as a `.lrc` sidecar (new file; the audio is untouched). */
  async saveLyrics(): Promise<void> {
    const current = this.player.current();
    const lyrics = this.lyrics();
    if (!current || !lyrics || this.lyricsBusy() || this.player.mode() !== 'local') {
      return;
    }
    this.lyricsBusy.set(true);
    this.#setNote(null);
    try {
      const written = (await (invoke('save_lyrics', {
        path: current.song_id,
        text: lyrics.text,
      }) as Promise<string>));
      this.#setNote(`${this.i18n.t('lyrics.saved')} ${written}`, true);
    } catch (err) {
      this.#setNote(String(err));
    } finally {
      this.lyricsBusy.set(false);
    }
  }

  /** Click a row in "Up next" to jump to that track (MusicBee behaviour). */
  playQueued(song: Song): void {
    const index = this.player.queue().findIndex((item) => item.id === song.id);
    if (index >= 0) {
      this.player.play(this.player.queue(), index, this.player.artist(), this.player.mode());
    }
  }

  /** Clicking a synced line seeks there, like a lyrics player. */
  seekToLine(ms: number): void {
    this.player.seek(ms);
  }

  fmtDur(seconds: number): string {
    return formatTime(seconds);
  }

  /** The queue entry on air: the only place that knows the server cover id. */
  readonly #currentSong = computed(() => {
    const queue = this.player.queue();
    const index = this.player.index();
    return index >= 0 ? (queue[index] ?? null) : null;
  });

  /**
   * The whole queue, not only the tail after the playhead (S2). Played rows
   * stay visible and dim; the current row marks where playback is, and upcoming
   * rows remain in the exact order `PlayerService.next()` walks. The list is its
   * own scroll container, so a long queue cannot grow the panel.
   */
  readonly queueRows = computed(() => {
    const queue = this.player.queue();
    const index = this.player.index();
    // S2 is a local-library refinement. Keep Navidrome's existing upcoming-only
    // behavior until the user takes that view in scope too.
    if (this.player.mode() !== 'local') {
      const upcoming = index < 0
        ? queue.map((song, i) => ({ song, position: i + 1, relativePosition: i + 1, state: 'upcoming' as const }))
        : queue.slice(index + 1).map((song, i) => ({
            song,
            position: index + i + 2,
            relativePosition: i + 1,
            state: 'upcoming' as const,
          }));
      return upcoming;
    }
    return queue.map((song, i) => {
      const state = index < 0 || i > index ? 'upcoming' : i < index ? 'played' : 'current';
      return {
        song,
        position: i + 1,
        relativePosition: state === 'upcoming' && index >= 0 ? i - index : i + 1,
        state,
      } as const;
    });
  });

  /**
   * The band of rows that must exist in the DOM (S1). A 3.000-track queue used
   * to be 3.000 live rows; now it is what fits on screen plus `OVERSCAN_ROWS`,
   * and the rows left out are reserved as spacer height from the stylesheet's
   * fixed pitch — so the scrollbar still spans the whole queue and every row
   * keeps its absolute offset. Follows `grid-window.ts`: the pitch is fixed and
   * the slice is pure arithmetic, never a measurement of a painted row.
   */
  readonly queueWindow = computed(() => {
    const rows = this.queueRows();
    const total = rows.length;
    if (!total) {
      return { rows, padTop: 0, padBottom: 0 };
    }
    const viewport = Math.max(0, this.queueViewport());
    const visibleRows = Math.max(1, Math.ceil(viewport / ROW_PITCH));
    // A scroll offset can outlive the list it belonged to: clearing or
    // reordering the queue leaves `scrollTop` past the new end, so the first
    // visible row is clamped to the rows that actually exist.
    const firstVisible = Math.min(
      total - 1,
      Math.max(0, Math.floor(Math.max(0, this.queueScroll()) / ROW_PITCH)),
    );
    const first = Math.max(0, firstVisible - OVERSCAN_ROWS);
    const last = Math.min(total, Math.max(first + 1, firstVisible + visibleRows + OVERSCAN_ROWS));
    return {
      rows: rows.slice(first, last),
      padTop: first * ROW_PITCH,
      padBottom: (total - last) * ROW_PITCH,
    };
  });
}
