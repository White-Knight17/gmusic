import { Component, HostListener, OnDestroy, computed, effect, inject, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import { PlayerService } from '../../api/player';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { CtxClamp } from '../../ui/ctx-clamp';
import { DoubleClick } from '../../ui/list-nav';
import { UiState } from '../../ui/ui-state';
import { formatTime } from '../../ui/format';

interface Feed {
  id: string;
  name: string;
  url: string;
}

interface Episode {
  feed_name: string;
  title: string;
  url: string;
  image?: string | null;
}

/** The camelCase shape `import_podcasts_opml` answers with (S3). */
interface PodcastImportSummary {
  added: number;
  skippedExisting: number;
  ignored: number;
}

/** Local podcast RSS reader (Navidrome has no podcast API). */
@Component({
  selector: 'app-podcasts-view',
  imports: [Icon, CtxClamp],
  templateUrl: './podcasts-view.component.html',
  styleUrl: './podcasts-view.component.scss',
})
export class PodcastsView implements OnDestroy {
  readonly i18n = inject(I18n);
  readonly #player = inject(PlayerService);
  readonly #ui = inject(UiState);

  readonly feeds = signal<Feed[]>([]);
  readonly episodes = signal<Episode[]>([]);
  readonly newName = signal('');
  readonly newUrl = signal('');
  readonly busy = signal(false);
  readonly problem = signal<string | null>(null);
  readonly note = signal<string | null>(null);
  /** OPML import/export runs on its own flag: a file action must not
   * disable refresh (the playlists view uses the same split). */
  readonly fileBusy = signal(false);

  /** url -> seconds listened (Rust-side persisted). */
  readonly progress = signal<Record<string, number>>({});
  /** url -> cached file path. */
  readonly cached = signal<Record<string, string>>({});

  readonly #timer: ReturnType<typeof setInterval>;

  /** Marked episode urls: the extended-selection contract, keyed by the
   * stable episode url (never a row index). */
  readonly selected = signal<Set<string>>(new Set());
  /** Anchor for Shift+click: the last row the user touched. */
  #anchor = '';
  /** The visible order: what the list paints, top to bottom. */
  readonly orderedEpisodes = computed(() => this.episodes());
  /** Right-click menu over an episode row. */
  readonly menu = signal<{ x: number; y: number; ep: Episode } | null>(null);
  /** Manual double click: WebKit does not always deliver `dblclick` on rows. */
  readonly #double = new DoubleClick();
  #ignoreNextClick = false;

  constructor() {
    // Ctrl+A marks every episode the view shows (the global hotkey already
    // swallows the browser's text highlight).
    let lastSelectAll = this.#ui.selectAllRequest();
    effect(() => {
      const request = this.#ui.selectAllRequest();
      if (request === lastSelectAll) {
        return;
      }
      lastSelectAll = request;
      this.selected.set(new Set(this.orderedEpisodes().map((ep) => ep.url)));
    });
    this.reloadFeeds();
    this.loadState();
    // Positions are written by the playback thread; refresh the badges.
    this.#timer = setInterval(() => this.loadProgress(), 15_000);
  }

  ngOnDestroy(): void {
    clearInterval(this.#timer);
  }

  async loadState(): Promise<void> {
    await Promise.all([this.loadProgress(), this.loadCached()]);
  }

  async loadProgress(): Promise<void> {
    try {
      this.progress.set(
        await (invoke('get_podcast_progress') as Promise<Record<string, number>>),
      );
    } catch {
      // Non-fatal: resume badges are a convenience.
    }
  }

  async loadCached(): Promise<void> {
    try {
      this.cached.set(
        await (invoke('get_cached_episodes') as Promise<Record<string, string>>),
      );
    } catch {
      this.cached.set({});
    }
  }

  async reloadFeeds(): Promise<void> {
    try {
      this.feeds.set(await (invoke('list_podcast_feeds') as Promise<Feed[]>));
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async addFeed(): Promise<void> {
    this.busy.set(true);
    this.problem.set(null);
    try {
      await invoke('add_podcast_feed', { name: this.newName(), url: this.newUrl() });
      this.newName.set('');
      this.newUrl.set('');
      await this.reloadFeeds();
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.busy.set(false);
    }
  }

  async removeFeed(id: string): Promise<void> {
    try {
      await invoke('remove_podcast_feed', { id });
      await this.reloadFeeds();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Import an OPML file (gPodder, AntennaPod, Podcast Addict): additive,
   * the note carries the three numbers of the summary (S3). A canceled
   * dialog is not a failure: nothing happens. */
  async importOpml(): Promise<void> {
    if (this.fileBusy()) {
      return;
    }
    this.problem.set(null);
    this.note.set(null);
    const source = await open({
      title: this.i18n.t('podcasts.importOpmlTitle'),
      multiple: false,
      filters: [{ name: 'OPML', extensions: ['opml', 'xml'] }],
    }).catch((err) => {
      this.problem.set(String(err));
      return null;
    });
    if (!source || typeof source !== 'string') {
      return;
    }
    this.fileBusy.set(true);
    try {
      const summary = (await invoke('import_podcasts_opml', {
        source,
      })) as PodcastImportSummary;
      this.note.set(
        this.i18n.t('podcasts.importResult', {
          added: summary.added,
          skipped: summary.skippedExisting,
          ignored: summary.ignored,
        }),
      );
      if (summary.added > 0) {
        await this.reloadFeeds();
      }
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.fileBusy.set(false);
    }
  }

  /** Write the current feeds out as a standard OPML 2.0 file; the note
   * shows where it landed. */
  async exportOpml(): Promise<void> {
    if (this.fileBusy()) {
      return;
    }
    this.problem.set(null);
    this.note.set(null);
    const destination = await save({
      title: this.i18n.t('podcasts.exportOpmlTitle'),
      defaultPath: 'podcasts.opml',
      filters: [{ name: 'OPML', extensions: ['opml'] }],
    }).catch((err) => {
      this.problem.set(String(err));
      return null;
    });
    if (!destination) {
      return;
    }
    this.fileBusy.set(true);
    try {
      const path = (await invoke('export_podcasts_opml', { destination })) as string;
      this.note.set(this.i18n.t('podcasts.exportResult', { path }));
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.fileBusy.set(false);
    }
  }

  async refresh(): Promise<void> {
    this.busy.set(true);
    this.problem.set(null);
    try {
      this.episodes.set(await (invoke('refresh_podcasts') as Promise<Episode[]>));
      await this.loadState();
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.busy.set(false);
    }
  }

  /** Play an episode (resumes where it stopped). */
  play(ep: Episode): void {
    const startMs = (this.progress()[ep.url] ?? 0) * 1000;
    this.#player.playPodcast(ep.url, `${ep.feed_name} — ${ep.title}`, startMs);
  }

  /** Play the downloaded copy (offline). */
  playCached(ep: Episode): void {
    const path = this.cached()[ep.url];
    if (path) {
      this.#player.playFile(path, `${ep.feed_name} — ${ep.title}`, ep.feed_name);
    }
  }

  async cache(ep: Episode): Promise<void> {
    this.problem.set(null);
    this.note.set(`Downloading “${ep.title}”…`);
    try {
      const path = (await invoke('cache_podcast_episode', {
        url: ep.url,
      })) as string;
      this.cached.update((map) => ({ ...map, [ep.url]: path }));
      this.note.set(`Cached “${ep.title}”`);
      setTimeout(() => this.note.set(null), 3000);
    } catch (err) {
      this.note.set(null);
      this.problem.set(String(err));
    }
  }

  /** Click (and a right click outside the selection): this row alone. */
  selectOnly(url: string): void {
    this.#anchor = url;
    this.selected.set(new Set([url]));
  }

  /** Ctrl+click: this row joins or leaves the selection, and becomes the anchor. */
  toggleSelect(url: string): void {
    this.#anchor = url;
    this.selected.update((set) => {
      const next = new Set(set);
      if (next.has(url)) {
        next.delete(url);
      } else {
        next.add(url);
      }
      return next;
    });
  }

  /** Shift range `[anchor..row]`: replaces (Ctrl+Shift unions) and never
   * moves the anchor; without an anchor the range starts at the first row. */
  #rangeSelect(toUrl: string, additive = false): void {
    const urls = this.orderedEpisodes().map((ep) => ep.url);
    const to = urls.indexOf(toUrl);
    if (to < 0) {
      return;
    }
    const from = urls.indexOf(this.#anchor);
    const start = from < 0 ? 0 : Math.min(from, to);
    const end = from < 0 ? to : Math.max(from, to);
    const range = urls.slice(start, end + 1);
    this.selected.set(additive ? new Set([...this.selected(), ...range]) : new Set(range));
  }

  /** Row gesture: click selects, Ctrl toggles, Shift ranges, double plays. */
  onRowClick(event: MouseEvent, ep: Episode): void {
    // WebKit fires a plain click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over (the
    // guard is consumed by the document-level closer, which keeps the menu).
    if (this.#ignoreNextClick) {
      return;
    }
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      if (event.shiftKey) {
        this.#rangeSelect(ep.url, true);
      } else {
        this.toggleSelect(ep.url);
      }
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
      this.#rangeSelect(ep.url);
      return;
    }
    if (this.#double.isDouble(ep.url)) {
      this.selectOnly(ep.url);
      this.play(ep);
      return;
    }
    this.selectOnly(ep.url);
  }

  openMenu(event: MouseEvent, ep: Episode): void {
    event.preventDefault();
    // Context-menu contract: a row outside the selection is selected alone;
    // a selected row keeps the whole selection under the menu.
    if (!this.selected().has(ep.url)) {
      this.selectOnly(ep.url);
    }
    // WebKit can dispatch a click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over.
    this.#ignoreNextClick = true;
    setTimeout(() => (this.#ignoreNextClick = false), 0);
    this.menu.set({ x: event.clientX, y: event.clientY, ep });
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

  /** What the open menu acts on: the selection that holds the clicked row. */
  #menuEpisodes(): Episode[] {
    const marked = new Set(this.selected());
    const clicked = this.menu()?.ep;
    if (clicked && marked.has(clicked.url)) {
      return this.orderedEpisodes().filter((ep) => marked.has(ep.url));
    }
    return clicked ? [clicked] : [];
  }

  menuPlay(): void {
    const clicked = this.menu()?.ep;
    this.closeMenu();
    if (clicked) {
      this.play(clicked);
    }
  }

  menuPlayCached(): void {
    const clicked = this.menu()?.ep;
    this.closeMenu();
    if (clicked && this.cached()[clicked.url]) {
      this.playCached(clicked);
    }
  }

  /** Download every episode the menu acts on that is not cached yet.
   * Bounded: the loop stops at the first failure and surfaces it. */
  async menuDownloadSelection(): Promise<void> {
    const episodes = this.#menuEpisodes().filter((ep) => !this.cached()[ep.url]);
    this.closeMenu();
    if (!episodes.length) {
      return;
    }
    this.problem.set(null);
    this.note.set(`Downloading “${episodes[0].title}”…`);
    for (const ep of episodes) {
      try {
        const path = (await invoke('cache_podcast_episode', { url: ep.url })) as string;
        this.cached.update((map) => ({ ...map, [ep.url]: path }));
      } catch (err) {
        this.note.set(null);
        this.problem.set(String(err));
        return;
      }
    }
    this.note.set(`Cached “${episodes[episodes.length - 1].title}”`);
    setTimeout(() => this.note.set(null), 3000);
  }

  /** Human-readable resume position. */
  resumeLabel(ep: Episode): string | null {
    const seconds = this.progress()[ep.url] ?? 0;
    if (seconds < 10) {
      return null;
    }
    return formatTime(seconds);
  }
}
