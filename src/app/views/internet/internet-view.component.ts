import { Component, HostListener, effect, inject, signal, computed } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { PlayerService } from '../../api/player';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { DoubleClick } from '../../ui/list-nav';
import { UiState } from '../../ui/ui-state';
import { formatTime } from '../../ui/format';

/** One Audius row as `audius_trending` / `audius_search` return it. */
interface AudiusTrack {
  id: string;
  title: string;
  artist: string;
  duration_secs: number;
  artwork_url: string | null;
  streamable: boolean;
}

interface SoundTrack {
  id: string;
  title: string;
  artist: string;
  duration_secs: number;
  artwork: string;
  permalink: string;
  preview: boolean;
}

/** What `soundcloud_stream` resolved: the URL, how it is served and whether it
    is the snipped excerpt instead of the whole track. */
interface SoundStream {
  url: string;
  /** `progressive` (plain HTTP) or `hls` (decoded through the ffmpeg fallback). */
  protocol: 'progressive' | 'hls';
  preview: boolean;
}

const SOURCE_KEY = 'gm.internetSource';

/** The panel's sources. An older stored `deezer` (or anything unknown) reads as
    `audius`, the source that took its place. */
function readSource(): 'audius' | 'soundcloud' {
  return localStorage.getItem(SOURCE_KEY) === 'soundcloud' ? 'soundcloud' : 'audius';
}

/**
 * Internet view: Audius (no account, no credentials) and optional SoundCloud
 * search.
 *
 * Audius needs nothing configured and plays **full tracks**: the stream URL is
 * handed to `play_radio`, the radio path, so nothing is downloaded or cached.
 * SoundCloud is opt-in by design — nothing happens until the user pastes their
 * own `client_id` (Preferences → Internet); a snipped track there is labelled
 * as a preview, never passed off as the whole song.
 */
@Component({
  selector: 'app-internet-view',
  imports: [Icon],
  templateUrl: './internet-view.component.html',
  styleUrl: './internet-view.component.scss',
})
export class InternetView {
  readonly i18n = inject(I18n);
  readonly #player = inject(PlayerService);
  readonly #ui = inject(UiState);

  /** Which catalogue is being browsed. Audius needs no configuration. */
  readonly source = signal<'audius' | 'soundcloud'>(readSource());

  readonly audiusTracks = signal<AudiusTrack[]>([]);
  /** True when the last Audius request failed: the list is empty and says why. */
  readonly audiusFailed = signal(false);

  readonly configured = signal(false);
  readonly query = signal('');
  readonly results = signal<SoundTrack[]>([]);
  readonly searching = signal(false);
  readonly opening = signal<string | null>(null);
  readonly problem = signal<string | null>(null);

  /** Marked track ids of the visible list (its stable identity).
   * The gestures are the extended-selection contract; only one list is
   * visible at a time (Audius or SoundCloud), so one set serves both. */
  readonly selected = signal<Set<string>>(new Set());
  /** Anchor for Shift+click: the last row the user touched. */
  #anchor = '';
  /** The visible list, in the order it paints. */
  readonly #rows = computed<{ key: string; track: AudiusTrack | SoundTrack }[]>(() =>
    this.source() === 'audius'
      ? this.audiusTracks().map((t) => ({ key: t.id, track: t }))
      : this.results().map((t) => ({ key: t.id, track: t })),
  );
  readonly menu = signal<{ x: number; y: number; id: string } | null>(null);
  /** Manual double click: WebKit does not always deliver `dblclick`. */
  readonly #double = new DoubleClick();
  #ignoreNextClick = false;

  constructor() {
    // Ctrl+A marks every row of the visible list (the global hotkey already
    // swallows the browser's text highlight).
    let lastSelectAll = this.#ui.selectAllRequest();
    effect(() => {
      const request = this.#ui.selectAllRequest();
      if (request === lastSelectAll) {
        return;
      }
      lastSelectAll = request;
      this.selected.set(new Set(this.#rows().map((row) => row.key)));
    });
    void this.refreshConfig();
    // Saving the client id in Preferences enables search without a reload.
    effect(() => {
      this.#ui.soundcloudVersion();
      void this.refreshConfig();
    });
    // The panel opens with Trending already listed, like the album grids do.
    void this.loadAudius();
  }

  async refreshConfig(): Promise<void> {
    try {
      this.configured.set(await (invoke('soundcloud_client_id') as Promise<boolean>));
    } catch {
      this.configured.set(false);
    }
  }

  setSource(source: 'audius' | 'soundcloud'): void {
    this.source.set(source);
    localStorage.setItem(SOURCE_KEY, source);
    this.problem.set(null);
    if (source === 'audius') {
      void this.loadAudius();
    }
  }

  placeholder(): string {
    return this.i18n.t(
      this.source() === 'audius' ? 'internet.audiusPlaceholder' : 'internet.placeholder',
    );
  }

  /** Heading of the Audius list: Trending only while the query is empty. */
  trendingHeading(): string | null {
    return this.query().trim() ? null : this.i18n.t('internet.trending');
  }

  /**
   * Load the Audius list for the current query: Trending when it is empty,
   * search results otherwise. A failure empties the list and sets the flag —
   * the panel shows its empty state, never a broken view.
   */
  async loadAudius(): Promise<void> {
    if (this.source() !== 'audius' || this.searching()) {
      return;
    }
    const query = this.query().trim();
    this.searching.set(true);
    this.problem.set(null);
    this.audiusFailed.set(false);
    try {
      const rows = query
        ? await (invoke('audius_search', { query, limit: 25 }) as Promise<AudiusTrack[]>)
        : await (invoke('audius_trending', { limit: 25 }) as Promise<AudiusTrack[]>);
      this.audiusTracks.set(rows);
    } catch {
      this.audiusTracks.set([]);
      this.audiusFailed.set(true);
    } finally {
      this.searching.set(false);
    }
  }

  async search(): Promise<void> {
    if (this.searching()) {
      return;
    }
    if (this.source() === 'audius') {
      await this.loadAudius();
      return;
    }
    const query = this.query().trim();
    if (!query) {
      return;
    }
    this.searching.set(true);
    this.problem.set(null);
    try {
      this.results.set(
        await (invoke('soundcloud_search', { query, limit: 25 }) as Promise<SoundTrack[]>),
      );
    } catch (err) {
      this.problem.set(String(err));
      this.results.set([]);
    } finally {
      this.searching.set(false);
    }
  }

  /** ---- Extended-selection contract ---- */

  selectOnly(id: string): void {
    this.#anchor = id;
    this.selected.set(new Set([id]));
  }

  toggleSelect(id: string): void {
    this.#anchor = id;
    this.selected.update((set) => {
      const next = new Set(set);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  }

  /** Shift range `[anchor..row]`: replaces (Ctrl+Shift unions), never moves
   * the anchor; without an anchor the range starts at the first row. */
  #rangeSelect(toId: string, additive = false): void {
    const keys = this.#rows().map((row) => row.key);
    const to = keys.indexOf(toId);
    if (to < 0) {
      return;
    }
    const from = keys.indexOf(this.#anchor);
    const start = from < 0 ? 0 : Math.min(from, to);
    const end = from < 0 ? to : Math.max(from, to);
    const range = keys.slice(start, end + 1);
    this.selected.set(additive ? new Set([...this.selected(), ...range]) : new Set(range));
  }

  /** Row gesture: click selects, Ctrl toggles, Shift ranges, double plays. */
  onRowClick(event: MouseEvent, id: string): void {
    // WebKit fires a plain click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over (the
    // guard is consumed by the document-level closer, which keeps the menu).
    if (this.#ignoreNextClick) {
      return;
    }
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      if (event.shiftKey) {
        this.#rangeSelect(id, true);
      } else {
        this.toggleSelect(id);
      }
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
      this.#rangeSelect(id);
      return;
    }
    if (this.#double.isDouble(id)) {
      this.selectOnly(id);
      void this.#playById(id);
      return;
    }
    this.selectOnly(id);
  }

  /** The only action these rows have: play the row the user named. */
  async #playById(id: string): Promise<void> {
    const row = this.#rows().find((item) => item.key === id);
    if (!row) {
      return;
    }
    if (this.source() === 'audius') {
      await this.playAudius(row.track as AudiusTrack);
    } else {
      await this.play(row.track as SoundTrack);
    }
  }

  openMenu(event: MouseEvent, id: string): void {
    event.preventDefault();
    if (!this.selected().has(id)) {
      this.selectOnly(id);
    }
    // WebKit can dispatch a click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over.
    this.#ignoreNextClick = true;
    setTimeout(() => (this.#ignoreNextClick = false), 0);
    this.menu.set({ x: event.clientX, y: event.clientY, id });
  }

  @HostListener('document:click')
  closeMenu(): void {
    if (this.#ignoreNextClick) {
      this.#ignoreNextClick = false;
      return;
    }
    if (this.menu()) {
      this.menu.set(null);
    }
  }

  /** Escape cancels: the menu first, the selection after it. */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.menu()) {
      this.menu.set(null);
      return;
    }
    if (this.selected().size) {
      this.selected.set(new Set());
    }
  }

  menuPlay(): void {
    const id = this.menu()?.id;
    this.menu.set(null);
    if (id) {
      void this.#playById(id);
    }
  }

  /** Audius serves the full track: the URL goes straight to the radio path. */
  async playAudius(track: AudiusTrack): Promise<void> {
    if (!track.streamable || this.opening()) {
      return;
    }
    this.opening.set(track.id);
    this.problem.set(null);
    try {
      const url = await (invoke('audius_stream', { trackId: track.id }) as Promise<string>);
      this.#player.playRadio(url, `${track.title} — ${track.artist}`);
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.opening.set(null);
    }
  }

  /** One click to the SoundCloud app-registration page (the client_id is the
      user's own credential; the public one died). */
  async openSoundcloudSignup(): Promise<void> {
    try {
      await invoke('open_external_url', { url: 'https://soundcloud.com/you/apps' });
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Resolve the stream and hand it to the player (nothing is downloaded). */
  async play(track: SoundTrack): Promise<void> {
    if (this.opening()) {
      return;
    }
    this.opening.set(track.id);
    this.problem.set(null);
    try {
      const stream = await (invoke('soundcloud_stream', {
        trackId: track.id,
      }) as Promise<SoundStream>);
      if (stream.preview) {
        // Only a real snipped excerpt wears the badge. A full track that arrives
        // as HLS (`protocol: 'hls'`) is the whole song and stays unmarked.
        this.results.update((rows) =>
          rows.map((row) => (row.id === track.id ? { ...row, preview: true } : row)),
        );
      }
      this.#player.playRadio(stream.url, `${track.title} — ${track.artist}`);
    } catch (err) {
      // Nothing could be played at all: the message names the real cause.
      this.problem.set(String(err));
    } finally {
      this.opening.set(null);
    }
  }

  openPreferences(): void {
    // The Preferences dialog is owned by the shell: the menu shortcut is the
    // documented entry point, so the hint points there instead of duplicating it.
    this.problem.set(this.i18n.t('internet.openPrefs'));
  }

  fmt(seconds: number): string {
    return formatTime(seconds);
  }
}
