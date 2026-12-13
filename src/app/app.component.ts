import { Component, HostListener, computed, inject, resource, signal } from "@angular/core";
import { NavigationEnd, Router } from "@angular/router";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow, PhysicalSize } from "@tauri-apps/api/window";
import { PlayerService } from "./api/player";
import { I18n, Lang } from "./i18n/i18n.service";
import { ThemeService } from "./theme/theme.service";
import { RouterOutlet } from "@angular/router";
import { NowPlayingBar } from "./views/player/now-playing.component";
import { QueuePanel } from "./views/shell/queue-panel.component";
import { StatusBar } from "./views/shell/status-bar.component";
import { WhatsNewDialog } from "./views/shell/whats-new-dialog.component";
import { RipPanel } from "./views/shell/rip-panel.component";
import { SettingsView } from "./views/settings/settings-view.component";
import { Icon, IconName } from "./ui/icon.component";
import { ARROW_KEYS, claimsActivationKey, claimsArrowKeys } from "./ui/key-claims";
import { UiState } from "./ui/ui-state";
import { HotkeyAction, Hotkeys, HOTKEY_ACTIONS } from "./ui/hotkeys";
import { LocalLibrary } from "./api/local-library";
import { Splash } from "./api/splash";
import { WhatsNew } from "./api/whats-new";
import { CdRip } from "./api/cdrip";
import { Assistant } from "./views/assistant/assistant.component";
import { SavedConfig, ServerApi } from "./api/subsonic";

/** Remembered across launches so the app reopens on the last section. */
const LAST_TAB = "gm.lastTab";

/** Top-level views that can live in a tab, with their translation key. */
const VIEW_KEYS: Record<string, string> = {
  "/library": "nav.server",
  "/local": "nav.local",
  "/inbox": "nav.inbox",
  "/playlists": "nav.playlists",
  "/favorites": "nav.favorites",
  "/radio": "nav.radio",
  "/internet": "nav.internet",
  "/dj": "nav.dj",
  "/statistics": "nav.statistics",
  "/podcasts": "nav.podcasts",
  "/settings": "nav.settings",
  "/": "nav.connect",
};

/** Detail routes belong to a top-level tab. */
const DETAIL_PARENT: Record<string, string> = {
  artist: "/library",
  album: "/library",
};

@Component({
  selector: "app-root",
  imports: [
    RouterOutlet,
    QueuePanel,
    StatusBar,
    NowPlayingBar,
    SettingsView,
    Icon,
    Assistant,
    WhatsNewDialog,
    RipPanel,
  ],
  templateUrl: "./app.component.html",
  styleUrl: "./app.component.scss",
})
export class AppComponent {
  readonly #api = inject(ServerApi);
  readonly #router = inject(Router);
  readonly #player = inject(PlayerService);
  readonly i18n = inject(I18n);
  readonly theme = inject(ThemeService);

  readonly searchText = signal("");

  /** Keyboard shortcut overlay (`?`). */
  readonly showHelp = signal(false);

  /** MusicBee Preferences dialog (Ctrl+O / Cmd+,), shared with other views. */
  readonly ui = inject(UiState);
  readonly hotkeys = inject(Hotkeys);
  readonly library = inject(LocalLibrary);
  readonly splash = inject(Splash);
  /** The changelog popup of the running version (`gm.whatsNewSeen`). */
  readonly whatsNew = inject(WhatsNew);
  /** The rip panel's state: `show()` opens it and `check()` only probes. */
  readonly rip = inject(CdRip);
  readonly prefs = this.ui.prefs;

  /** Shortcut overlay rows, read from the (editable) bindings. */
  readonly shortcuts = computed(() =>
    HOTKEY_ACTIONS.map((action) => ({
      action,
      keys: this.hotkeys.label(action),
      label: `hotkey.${action}`,
    })),
  );

  /** Where the side panel lives: docked right, docked left or hidden. */
  readonly dock = signal<'right' | 'left' | 'hidden'>(
    (localStorage.getItem('gm.dock') as 'right' | 'left' | 'hidden') || 'right',
  );

  cycleDock(): void {
    const next = this.dock() === 'right' ? 'left' : this.dock() === 'left' ? 'hidden' : 'right';
    this.dock.set(next);
    localStorage.setItem('gm.dock', next);
  }

  dockIcon(): "panel-right" | "panel-left" | "square" {
    return this.dock() === 'right' ? 'panel-right' : this.dock() === 'left' ? 'panel-left' : 'square';
  }

  /** MusicBee top menu bar: File · Edit · View · Controls · Tools · Help. */
  readonly openMenu = signal<string | null>(null);

  readonly menus: {
    id: string;
    key: string;
    items: (
      | { type: 'sep' }
      | { type: 'item'; key: string; icon?: IconName; shortcut?: string; action: () => void; on?: () => boolean }
    )[];
  }[] = [
    {
      id: 'file',
      key: 'menu.file',
      items: [
        { type: 'item', key: 'menu.file.addFiles', icon: 'plus', action: () => this.#go('/local') },
        { type: 'item', key: 'menu.file.openFolder', icon: 'folder', action: () => this.#go('/local') },
        { type: 'sep' },
        { type: 'item', key: 'menu.file.preferences', icon: 'sliders', shortcut: 'Ctrl+O', action: () => this.ui.openPrefs() },
        { type: 'sep' },
        { type: 'item', key: 'menu.file.exit', icon: 'x', shortcut: 'Ctrl+Q', action: () => this.#closeWindow() },
      ],
    },
    {
      id: 'edit',
      key: 'menu.edit',
      items: [
        { type: 'item', key: 'menu.edit.search', icon: 'search', shortcut: '/', action: () => this.#focus('.global-search input') },
        { type: 'item', key: 'menu.edit.filter', icon: 'list', shortcut: 'f', action: () => { this.#go('/local'); } },
        { type: 'sep' },
        { type: 'item', key: 'menu.edit.preferences', icon: 'sliders', shortcut: 'Ctrl+O', action: () => this.ui.openPrefs() },
      ],
    },
    {
      id: 'view',
      key: 'menu.view',
      items: [
        { type: 'item', key: 'menu.view.dockRight', icon: 'panel-right', action: () => this.#setDock('right') },
        { type: 'item', key: 'menu.view.dockLeft', icon: 'panel-left', action: () => this.#setDock('left') },
        { type: 'item', key: 'menu.view.dockHidden', icon: 'square', action: () => this.#setDock('hidden') },
        { type: 'sep' },
        { type: 'item', key: 'menu.view.compact', icon: 'maximize', action: () => { void this.toggleCompact(); } },
        { type: 'sep' },
        { type: 'item', key: 'menu.view.assistant', icon: 'search', shortcut: 'Alt+J', action: () => this.ui.toggleAssistant() },
      ],
    },
    {
      id: 'controls',
      key: 'menu.controls',
      items: [
        { type: 'item', key: 'menu.controls.playPause', icon: 'play', shortcut: 'Space', action: () => this.#player.toggle() },
        { type: 'item', key: 'menu.controls.next', icon: 'skip-forward', action: () => this.#player.next() },
        { type: 'item', key: 'menu.controls.previous', icon: 'skip-back', action: () => this.#player.prev() },
        { type: 'item', key: 'menu.controls.stop', icon: 'stop', action: () => this.#player.stop() },
        { type: 'sep' },
        { type: 'item', key: 'menu.controls.shuffle', icon: 'shuffle', shortcut: 's', action: () => this.#player.toggleShuffle(), on: () => this.#player.shuffle() },
        { type: 'item', key: 'menu.controls.repeat', icon: 'repeat', shortcut: 'r', action: () => this.#player.cycleRepeat(), on: () => this.#player.repeat() !== 'off' },
        { type: 'item', key: 'menu.controls.autodj', icon: 'disc', action: () => this.#player.toggleAutoDj(), on: () => this.#player.autoDj() },
        { type: 'sep' },
        { type: 'item', key: 'menu.controls.volumeUp', icon: 'volume', action: () => this.#player.setVolume(Math.min(1, this.#player.volume() + 0.05)) },
        { type: 'item', key: 'menu.controls.volumeDown', icon: 'volume-off', action: () => this.#player.setVolume(Math.max(0, this.#player.volume() - 0.05)) },
      ],
    },
    {
      id: 'tools',
      key: 'menu.tools',
      items: [
        { type: 'item', key: 'menu.tools.organize', icon: 'folder', action: () => this.#prefsSection('library') },
        { type: 'item', key: 'menu.tools.equalizer', icon: 'sliders', action: () => this.#prefsSection('audio') },
        { type: 'sep' },
        { type: 'item', key: 'menu.tools.theme', icon: 'image', action: () => this.#prefsSection('appearance') },
      ],
    },
    {
      id: 'help',
      key: 'menu.help',
      items: [
        { type: 'item', key: 'menu.help.shortcuts', icon: 'info', shortcut: '?', action: () => this.showHelp.set(true) },
      ],
    },
  ];

  toggleMenu(id: string): void {
    this.openMenu.update((open) => (open === id ? null : id));
  }

  runMenuItem(action: () => void): void {
    this.openMenu.set(null);
    action();
  }

  #go(url: string): void {
    this.#router.navigateByUrl(url).catch(() => undefined);
  }

  #focus(selector: string): void {
    (document.querySelector(selector) as HTMLInputElement | null)?.focus();
  }

  #setDock(side: 'right' | 'left' | 'hidden'): void {
    this.dock.set(side);
    localStorage.setItem('gm.dock', side);
  }

  /** Open Preferences directly on a category. */
  #prefsSection(section: 'general' | 'player' | 'audio' | 'library' | 'internet' | 'appearance'): void {
    this.ui.openPrefs(section);
  }

  #closeWindow(): void {
    getCurrentWindow().close().catch(() => undefined);
  }

  /** MusicBee-style open-view tabs (persisted). */
  readonly openTabs = signal<string[]>(this.#restoreTabs());
  readonly activeTab = signal<string>("/local");

  /**
   * One navigation stack per tab: the ← → strip acts on the ACTIVE tab, so a
   * step taken in one panel never leaks into another. The stack key comes from
   * `#normalizeTab`, which is the same mapping the tab strip uses.
   */
  readonly #stacks = new Map<string, { urls: string[]; index: number }>();
  readonly canBack = signal(false);
  readonly canForward = signal(false);

  #stackOf(tab: string): { urls: string[]; index: number } {
    let stack = this.#stacks.get(tab);
    if (!stack) {
      stack = { urls: [], index: -1 };
      this.#stacks.set(tab, stack);
    }
    return stack;
  }

  #syncStrip(): void {
    const { index, urls } = this.#stackOf(this.activeTab());
    this.canBack.set(index > 0);
    this.canForward.set(index < urls.length - 1);
  }

  /** `+` menu: views that are not open as tabs yet. */
  readonly addMenu = signal(false);

  toggleAddMenu(): void {
    this.addMenu.update((open) => !open);
  }

  /** Ctrl+T: open the "+" menu and put the keyboard on it. */
  openAddMenu(): void {
    this.addMenu.set(true);
    // The menu is rendered on the next change-detection pass.
    setTimeout(() => {
      const first = document.querySelector('.tab-add-menu button') as HTMLElement | null;
      first?.focus();
    }, 0);
  }

  /** Arrow keys and Enter while the "+" menu is open. */
  @HostListener('document:keydown', ['$event'])
  onAddMenuKeydown(event: KeyboardEvent): void {
    if (!this.addMenu()) {
      return;
    }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp' && event.key !== 'Enter') {
      return;
    }
    const items = [...document.querySelectorAll<HTMLElement>('.tab-add-menu button')];
    if (!items.length) {
      return;
    }
    event.preventDefault();
    const current = items.indexOf(document.activeElement as HTMLElement);
    if (event.key === 'Enter') {
      (items[current] ?? items[0]).click();
      return;
    }
    const delta = event.key === 'ArrowDown' ? 1 : -1;
    const next = (current + delta + items.length) % items.length;
    items[next].focus();
  }

  /** Views that are not currently open (the `+` menu shows these). */
  closedTabs(): { key: string; link: string }[] {
    const open = this.openTabs();
    return this.tabs.filter((tab) => !open.includes(tab.link));
  }

  openTab(link: string): void {
    this.addMenu.set(false);
    if (!this.openTabs().includes(link)) {
      this.openTabs.update((list) => [...list, link]);
      this.#persistTabs();
    }
    this.goTab(link);
  }

  goBack(): void {
    const stack = this.#stackOf(this.activeTab());
    if (stack.index > 0) {
      stack.index -= 1;
      this.#navigateSilently(stack.urls[stack.index]);
    }
  }

  goForward(): void {
    const stack = this.#stackOf(this.activeTab());
    if (stack.index < stack.urls.length - 1) {
      stack.index += 1;
      this.#navigateSilently(stack.urls[stack.index]);
    }
  }

  #navigateSilently(url: string): void {
    this.#router.navigateByUrl(url).catch(() => undefined);
  }

  #rememberVisit(url: string): void {
    const tab = this.#normalizeTab(url) ?? this.activeTab();
    const stack = this.#stackOf(tab);
    if (stack.urls[stack.index] === url) {
      this.#syncStrip();
      return;
    }
    stack.urls = stack.urls.slice(0, stack.index + 1);
    stack.urls.push(url);
    stack.index = stack.urls.length - 1;
    this.#syncStrip();
  }

  #restoreTabs(): string[] {
    try {
      const saved = JSON.parse(localStorage.getItem("gm.openTabs") ?? "[]") as string[];
      const valid = saved.filter((url) => VIEW_KEYS[url] || url.startsWith("/view/"));
      return valid.length ? valid : ["/local", "/library"];
    } catch {
      return ["/local", "/library"];
    }
  }

  #persistTabs(): void {
    localStorage.setItem("gm.openTabs", JSON.stringify(this.openTabs()));
  }

  #normalizeTab(url: string): string | null {
    const path = url.split("?")[0];
    // A custom view is its own tab, labelled with the view name.
    if (path.startsWith("/view/")) {
      return path;
    }
    if (VIEW_KEYS[path]) {
      return path;
    }
    const segment = path.split("/")[1] ?? "";
    return DETAIL_PARENT[segment] ?? null;
  }

  #syncTabs(url: string): void {
    const normalized = this.#normalizeTab(url);
    if (!normalized) {
      return;
    }
    if (!this.openTabs().includes(normalized)) {
      this.openTabs.update((list) => [...list, normalized]);
      this.#persistTabs();
    }
    this.activeTab.set(normalized);
  }

  keyForTab(url: string): string {
    if (url.startsWith("/view/")) {
      // Raw label: a saved view name is user data, not a translation key.
      return `@${decodeURIComponent(url.slice("/view/".length))}`;
    }
    return VIEW_KEYS[url] ?? "nav.local";
  }

  /** Tab label: `@name` means "use the name verbatim" (custom views). */
  tabLabel(url: string): string {
    const key = this.keyForTab(url);
    return key.startsWith("@") ? key.slice(1) : this.i18n.t(key);
  }

  goTab(url: string): void {
    // Switching tabs returns to THAT tab's position, like MusicBee: a panel
    // remembers where its user was instead of resetting to its root.
    const stack = this.#stacks.get(url);
    const target = stack && stack.index >= 0 ? stack.urls[stack.index] : url;
    this.#router.navigateByUrl(target).catch(() => undefined);
  }

  closeTab(url: string, event: Event): void {
    event.stopPropagation();
    this.closeTabById(url);
  }

  /** Shared by the tab button and Ctrl+W. */
  closeTabById(url: string): void {
    let list = this.openTabs().filter((tab) => tab !== url);
    if (!list.length) {
      list = ["/local"];
    }
    this.openTabs.set(list);
    this.#persistTabs();
    this.#stacks.delete(url);
    if (this.activeTab() === url) {
      this.#router.navigateByUrl(list[list.length - 1]).catch(() => undefined);
    }
  }

  /** Top navigation, translated by key. */
  readonly tabs = [
    { key: "nav.server", link: "/library" },
    { key: "nav.local", link: "/local" },
    { key: "nav.inbox", link: "/inbox" },
    { key: "nav.playlists", link: "/playlists" },
    { key: "nav.favorites", link: "/favorites" },
    { key: "nav.radio", link: "/radio" },
    { key: "nav.internet", link: "/internet" },
    { key: "nav.podcasts", link: "/podcasts" },
    { key: "nav.dj", link: "/dj" },
    { key: "nav.statistics", link: "/statistics" },
    // Settings is a dialog (Ctrl+O), like MusicBee's Preferences: it does not
    // need an entry in the "+" menu.
  ];

  toggleLang(): void {
    this.i18n.setLang(this.i18n.lang() === "es" ? "en" : "es");
  }

  langLabel(): string {
    const next: Lang = this.i18n.lang() === "es" ? "en" : "es";
    return next.toUpperCase();
  }

  /** Mini-player layout: hides sidebar/queue and shrinks the window. */
  readonly compact = signal(localStorage.getItem("gm.compact") === "1");

  /** Result of the last OS drop (files copied into <library>/Imported). */
  readonly dropNote = signal<string | null>(null);

  /** OS drag & drop -> copy audio files into <music folder>/Imported. */
  private listenDrops(): void {
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type !== "drop") {
          return;
        }
        const paths = event.payload.paths ?? [];
        if (!paths.length) {
          return;
        }
        invoke<[number, string[]]>("import_local_files", { paths })
          .then(([copied, errors]) => {
            const failed = errors.length ? `, ${errors.length} failed` : "";
            this.dropNote.set(
              copied
                ? `Imported ${copied} file(s) into the music folder${failed}`
                : `Nothing imported${failed}`,
            );
            setTimeout(() => this.dropNote.set(null), 4000);
          })
          .catch((err) => this.dropNote.set(String(err)));
      })
      .catch(() => undefined);
  }

  async toggleCompact(): Promise<void> {
    const next = !this.compact();
    this.compact.set(next);
    localStorage.setItem("gm.compact", next ? "1" : "0");
    try {
      const win = getCurrentWindow();
      if (next) {
        const size = await win.innerSize();
        localStorage.setItem("gm.compact.prev", JSON.stringify({ w: size.width, h: size.height }));
        await win.setSize(new PhysicalSize(620, 260));
      } else {
        const raw = localStorage.getItem("gm.compact.prev");
        const saved = raw ? (JSON.parse(raw) as { w: number; h: number }) : null;
        if (saved) {
          await win.setSize(new PhysicalSize(saved.w, saved.h));
        }
      }
    } catch {
      // Window API unavailable: keep the layout-only compact mode.
    }
  }

  constructor() {
    // Reopen the last section (the app always boots at the connect route).
    const last = localStorage.getItem(LAST_TAB);
    this.#router.events.subscribe((event) => {
      if (event instanceof NavigationEnd) {
        if (event.urlAfterRedirects !== "/" && event.urlAfterRedirects !== "") {
          localStorage.setItem(LAST_TAB, event.urlAfterRedirects);
        }
        this.#syncTabs(event.urlAfterRedirects);
        this.#rememberVisit(event.urlAfterRedirects);
      }
    });
    if (last) {
      // Let the first navigation settle before overriding it.
      setTimeout(() => {
        if (this.#router.url === "/") {
          this.#router.navigateByUrl(last).catch(() => undefined);
        }
      });
    }
    this.listenDrops();
    // The boot overlay (index.html) waits for the shell, not for a clock: the
    // library startup resolves, one animation frame paints the first real rows,
    // and only then is the overlay taken away. `Splash` keeps the floor and the
    // safety ceiling; `LocalLibrary.start()` is idempotent, so the views that
    // also start it stay correct. What's new waits for that same moment, so the
    // popup never fights the overlay: the notes come from the binary (no
    // network) and it only opens for a version the user has not acknowledged.
    void this.library
      .start()
      .catch(() => undefined)
      .then(() =>
        requestAnimationFrame(() => {
          this.splash.ready();
          void this.whatsNew.start();
          void this.rip.check();
        }),
      );
  }

  globalSearch(): void {
    const text = this.searchText().trim();
    if (!text) {
      return;
    }
    if (this.connection.value()) {
      this.#router.navigate(["/library"], { queryParams: { q: text } });
    } else {
      this.#router.navigate(["/local"], { queryParams: { filter: text } });
    }
  }

  @HostListener("document:keydown", ["$event"])
  onKeydown(event: KeyboardEvent): void {
    const target = event.target as HTMLElement | null;
    // Overlays close from anywhere, including a focused search box.
    if (event.key === "Escape") {
      // A view dialog is open: it cancels itself, the app does not navigate.
      if (this.ui.modalOpen()) {
        event.preventDefault();
        return;
      }
      if (this.ui.assistant()) {
        event.preventDefault();
        this.ui.assistant.set(false);
        return;
      }
      if (this.prefs()) {
        event.preventDefault();
        this.ui.closePrefs();
        return;
      }
      if (this.showHelp()) {
        event.preventDefault();
        this.showHelp.set(false);
        return;
      }
      if (this.addMenu()) {
        event.preventDefault();
        this.addMenu.set(false);
        return;
      }
      // Esc cancels the pending thing and nothing else: navigation back has
      // its own key (Alt+Left) and button, so Esc never moves the view.
    }
    // Back one step on the browser-standard combo (Esc no longer navigates).
    if (event.altKey && event.key === "ArrowLeft" && !this.hotkeys.capturing() && this.canBack()) {
      event.preventDefault();
      this.goBack();
      return;
    }
    if (target && ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName)) {
      return;
    }
    // While Preferences is capturing a new combination, ignore global keys.
    if (this.hotkeys.capturing()) {
      return;
    }
    // Surface claims: a focused control owns its keys. Bare arrows inside a
    // marked list/slider and Space on a real button stay local; the global
    // map steps aside instead of double-firing.
    if (!event.altKey && !event.ctrlKey && !event.metaKey) {
      if (ARROW_KEYS.has(event.key) && claimsArrowKeys(target)) {
        return;
      }
      if (event.key === " " && claimsActivationKey(target)) {
        return;
      }
    }
    const action = this.hotkeys.actionFor(event);
    if (!action) {
      return;
    }
    event.preventDefault();
    this.runHotkey(action);
  }

  /** Runs one keyboard action (also used by the shortcut overlay labels). */
  runHotkey(action: HotkeyAction): void {
    switch (action) {
      case "playPause":
        this.#player.toggle();
        break;
      case "next":
        this.#player.next();
        break;
      case "prev":
        this.#player.prev();
        break;
      case "volumeUp":
        this.#player.setVolume(Math.min(1, this.#player.volume() + 0.05));
        break;
      case "volumeDown":
        this.#player.setVolume(Math.max(0, this.#player.volume() - 0.05));
        break;
      case "shuffle":
        this.#player.toggleShuffle();
        break;
      case "repeat":
        this.#player.cycleRepeat();
        break;
      case "search":
        (document.querySelector(".global-search input") as HTMLInputElement | null)?.focus();
        break;
      case "filter": {
        const input = document.querySelector("input.filter") as HTMLInputElement | null;
        if (input) {
          input.focus();
        } else {
          this.#router.navigateByUrl("/local").catch(() => undefined);
        }
        break;
      }
      case "assistant":
        this.ui.toggleAssistant();
        break;
      case "prefs":
        this.ui.togglePrefs();
        break;
      case "bookmark":
        this.ui.requestBookmark();
        break;
      case "help":
        this.showHelp.update((open) => !open);
        break;
      case "quit":
        this.#closeWindow();
        break;
      case "newTab":
        this.openAddMenu();
        break;
      case "closeTab":
        this.closeTabById(this.activeTab());
        break;
      case "selectAll":
        this.ui.requestSelectAll();
        break;
      case "editTags": {
        const path = this.#player.current()?.song_id;
        if (path?.startsWith('/')) {
          this.#go('/local');
          this.ui.requestEditTags(path);
        }
        break;
      }
      case "rate1":
      case "rate2":
      case "rate3":
      case "rate4":
      case "rate5": {
        const stars = Number(action.slice(-1));
        const path = this.#player.current()?.song_id;
        // Ratings are app-side for local files: a server id has no local row.
        if (path?.startsWith('/')) {
          void this.library.ratePath(path, stars);
        }
        break;
      }
    }
  }

  /** On-disk connection status, read once at startup. */
  readonly connection = resource({
    // inject() inside a resource loader runs OUTSIDE an injection context
    // (NG0203) and threw during change detection, breaking the whole root;
    // the dependency is captured here instead.
    loader: () => this.#api.loadSavedConfig() as Promise<SavedConfig | null>,
  }).asReadonly();
}
