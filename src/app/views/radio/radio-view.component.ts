import { Component, HostListener, computed, effect, inject, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { PlayerService } from '../../api/player';
import {
  addFavorite as addLocalFavorite,
  createServerStation,
  deleteServerStation,
  listFavorites,
  listServerStations,
  removeFavorite as removeLocalFavorite,
  updateServerStation,
  type RadioFavorite as Favorite,
  type ServerStation as RadioStation,
} from '../../api/radio';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { DoubleClick } from '../../ui/list-nav';
import { UiState } from '../../ui/ui-state';

/** One Radio Browser result. */
interface StationHit {
  id: string;
  name: string;
  url: string;
  country: string;
  tags: string;
  codec: string;
  bitrate: number;
  homepage: string;
}

/** Country entry from the directory. */
interface Country {
  name: string;
  count: number;
}

/** The three selectable radio lists. */
type RadioSurface = 'fav' | 'srv' | 'dir';

/**
 * Radio: the open Radio Browser directory plus the user's own stations.
 *
 * Favorites live in the app (`radio_favorites.json`); stations created on
 * Navidrome are listed separately and only when a server is connected.
 */
@Component({
  selector: 'app-radio-view',
  imports: [Icon],
  templateUrl: './radio-view.component.html',
  styleUrl: './radio-view.component.scss',
})
export class RadioView {
  readonly i18n = inject(I18n);
  readonly #player = inject(PlayerService);
  readonly #ui = inject(UiState);

  /** The three selectable lists, each keyed by its stable row identity
   * (favorite id, server station id, directory url). */
  readonly selected = signal<Record<RadioSurface, ReadonlySet<string>>>({
    fav: new Set(),
    srv: new Set(),
    dir: new Set(),
  });
  /** Anchor per surface: the last row the user touched there. */
  #anchors: Record<RadioSurface, string> = { fav: '', srv: '', dir: '' };
  /** The surface Ctrl+A marks: the one the user last touched. */
  #lastSurface: RadioSurface = 'fav';
  /** Manual double click: WebKit does not always deliver `dblclick`. */
  readonly #double = new DoubleClick();
  #ignoreNextClick = false;
  /** The rows of one surface, in the order the list paints them. */
  readonly #surfaceRows = computed<Record<RadioSurface, { key: string; label: string }[]>>(() => ({
    fav: this.favorites().map((f) => ({ key: f.id, label: f.name })),
    srv: this.serverStations().map((st) => ({ key: st.id, label: st.name })),
    dir: this.results().map((hit) => ({ key: hit.url, label: hit.name })),
  }));

  constructor() {
    // Ctrl+A marks every row of the surface the user last touched (the
    // global hotkey already swallows the browser's text highlight).
    let lastSelectAll = this.#ui.selectAllRequest();
    effect(() => {
      const request = this.#ui.selectAllRequest();
      if (request === lastSelectAll) {
        return;
      }
      lastSelectAll = request;
      this.selected.update((sets) => ({
        ...sets,
        [this.#lastSurface]: new Set(this.#surfaceRows()[this.#lastSurface].map((r) => r.key)),
      }));
    });
    void this.reloadFavorites();
    void this.loadCountries();
    void this.loadServerStations();
  }

  /** Directory or the user's own stations. */
  readonly mode = signal<'directory' | 'favorites'>('favorites');

  readonly favorites = signal<Favorite[]>([]);
  readonly countries = signal<Country[]>([]);
  readonly results = signal<StationHit[]>([]);
  readonly searching = signal(false);
  readonly saving = signal(false);
  readonly problem = signal<string | null>(null);
  readonly note = signal<string | null>(null);

  readonly query = signal('');
  readonly country = signal('');

  /** Navidrome stations (empty when there is no server). */
  readonly serverStations = signal<RadioStation[]>([]);
  readonly serverError = signal<string | null>(null);

  /** Manual station form. */
  readonly formName = signal('');
  readonly formUrl = signal('');
  /** Where a new station goes: this device, or the connected server. */
  readonly target = signal<'local' | 'server'>('local');
  /** Server station being edited; null means the form creates a new one. */
  readonly editingId = signal<string | null>(null);
  /** Right-click menu on a server station. */
  readonly menu = signal<{ station: RadioStation; x: number; y: number } | null>(null);
  /** True once the server answered, so the destination switch is not a guess. */
  readonly serverReady = signal(false);

  setMode(mode: 'directory' | 'favorites'): void {
    this.mode.set(mode);
    this.problem.set(null);
  }

  async reloadFavorites(): Promise<void> {
    try {
      this.favorites.set(await listFavorites());
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  async loadCountries(): Promise<void> {
    try {
      const list = await (invoke('radio_directory_countries') as Promise<[string, number][]>);
      this.countries.set(list.map(([name, count]) => ({ name, count })));
    } catch {
      // Directory offline: the country filter simply stays empty.
    }
  }

  async loadServerStations(): Promise<void> {
    try {
      this.serverStations.set(await listServerStations());
      this.serverError.set(null);
      this.serverReady.set(true);
    } catch (err) {
      this.serverStations.set([]);
      this.serverError.set(String(err));
      this.serverReady.set(false);
    }
  }

  /** Directory search (explicit: no request per keystroke). */
  async search(): Promise<void> {
    if (this.searching()) {
      return;
    }
    this.searching.set(true);
    this.problem.set(null);
    this.note.set(null);
    try {
      const hits = await (invoke('search_radio_directory', {
        query: this.query(),
        country: this.country(),
        limit: 40,
      }) as Promise<StationHit[]>);
      this.results.set(hits);
    } catch (err) {
      this.problem.set(String(err));
      this.results.set([]);
    } finally {
      this.searching.set(false);
    }
  }

  playDirectory(hit: StationHit): void {
    this.#player.playRadio(hit.url, hit.name);
    if (hit.id) {
      invoke('radio_directory_click', { id: hit.id }).catch(() => undefined);
    }
  }

  playFavorite(station: Favorite): void {
    this.#player.playRadio(station.url, station.name);
  }

  playServer(station: RadioStation): void {
    this.#player.playRadio(station.stream_url, station.name);
  }

  async saveFavorite(hit: StationHit): Promise<void> {
    if (this.saving()) {
      return;
    }
    this.saving.set(true);
    this.problem.set(null);
    try {
      await addLocalFavorite(hit.name, hit.url);
      this.note.set(this.i18n.t('radio.saved'));
      await this.reloadFavorites();
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.saving.set(false);
    }
  }

  /**
   * One submit for both homes: creates on the chosen target, or updates the
   * server station that is loaded in the form.
   */
  async submitStation(): Promise<void> {
    const name = this.formName().trim();
    const url = this.formUrl().trim();
    if (!name || !url) {
      this.problem.set(this.i18n.t('radio.needNameUrl'));
      return;
    }
    this.problem.set(null);
    this.note.set(null);
    try {
      if (this.target() === 'server') {
        const id = this.editingId();
        if (id) {
          await updateServerStation(id, name, url);
          this.note.set(this.i18n.t('radio.updatedServer'));
        } else {
          await createServerStation(name, url);
          this.note.set(this.i18n.t('radio.createdServer'));
        }
        await this.loadServerStations();
      } else {
        await addLocalFavorite(name, url);
        this.note.set(this.i18n.t('radio.saved'));
        await this.reloadFavorites();
      }
      this.cancelEdit();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** Loads a server station into the form; the submit becomes an update. */
  editServerStation(station: RadioStation): void {
    this.menu.set(null);
    this.target.set('server');
    this.editingId.set(station.id);
    this.formName.set(station.name);
    this.formUrl.set(station.stream_url);
    this.note.set(null);
    this.problem.set(null);
  }

  cancelEdit(): void {
    this.editingId.set(null);
    this.formName.set('');
    this.formUrl.set('');
  }

  async removeServerStation(station: RadioStation): Promise<void> {
    this.menu.set(null);
    if (!window.confirm(this.i18n.t('radio.confirmRemoveServer', { name: station.name }))) {
      return;
    }
    try {
      await deleteServerStation(station.id);
      if (this.editingId() === station.id) {
        this.cancelEdit();
      }
      this.note.set(this.i18n.t('radio.deletedServer'));
      await this.loadServerStations();
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  openServerMenu(event: MouseEvent, station: RadioStation): void {
    event.preventDefault();
    this.menu.set({ station, x: event.clientX, y: event.clientY });
  }

  /** Any click outside the menus closes them, like every other surface. */
  @HostListener('document:click')
  closeMenus(): void {
    if (this.#ignoreNextClick) {
      this.#ignoreNextClick = false;
      return;
    }
    this.menu.set(null);
    this.favMenu.set(null);
    this.dirMenu.set(null);
  }

  /** Escape cancels: the menus first, the selections after them. */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.menu() || this.favMenu() || this.dirMenu()) {
      this.menu.set(null);
      this.favMenu.set(null);
      this.dirMenu.set(null);
      return;
    }
    this.selected.set({ fav: new Set(), srv: new Set(), dir: new Set() });
  }

  async removeFavorite(station: Favorite): Promise<void> {
    if (!window.confirm(this.i18n.t('radio.confirmRemove', { name: station.name }))) {
      return;
    }
    try {
      await removeLocalFavorite(station.id);
      this.favorites.set(this.favorites().filter((s) => s.id !== station.id));
    } catch (err) {
      this.problem.set(String(err));
    }
  }

  /** ---- Extended-selection contract (one generic handler, three lists) ---- */

  selectOnly(surface: RadioSurface, key: string): void {
    this.#anchors[surface] = key;
    this.#lastSurface = surface;
    this.selected.update((sets) => ({ ...sets, [surface]: new Set([key]) }));
  }

  toggleSelect(surface: RadioSurface, key: string): void {
    this.#anchors[surface] = key;
    this.#lastSurface = surface;
    this.selected.update((sets) => {
      const next = new Set(sets[surface]);
      if (next.has(key)) {
        next.delete(key);
      } else {
        next.add(key);
      }
      return { ...sets, [surface]: next };
    });
  }

  /** Shift range `[anchor..row]`: replaces (Ctrl+Shift unions), never moves
   * the anchor; without an anchor the range starts at the first row. */
  #rangeSelect(surface: RadioSurface, toKey: string, additive = false): void {
    const keys = this.#surfaceRows()[surface].map((row) => row.key);
    const to = keys.indexOf(toKey);
    if (to < 0) {
      return;
    }
    const from = keys.indexOf(this.#anchors[surface]);
    const start = from < 0 ? 0 : Math.min(from, to);
    const end = from < 0 ? to : Math.max(from, to);
    const range = keys.slice(start, end + 1);
    this.selected.update((sets) => ({
      ...sets,
      [surface]: additive ? new Set([...sets[surface], ...range]) : new Set(range),
    }));
  }

  /** Row gesture: click selects, Ctrl toggles, Shift ranges, double plays. */
  rowClick(surface: RadioSurface, event: MouseEvent, key: string, play: () => void): void {
    // WebKit fires a plain click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over (the
    // guard is consumed by the document-level closer, which keeps the menu).
    if (this.#ignoreNextClick) {
      return;
    }
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      if (event.shiftKey) {
        this.#rangeSelect(surface, key, true);
      } else {
        this.toggleSelect(surface, key);
      }
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
      this.#rangeSelect(surface, key);
      return;
    }
    if (this.#double.isDouble(`${surface}:${key}`)) {
      this.selectOnly(surface, key);
      play();
      return;
    }
    this.selectOnly(surface, key);
  }

  #armClickGuard(): void {
    // WebKit can dispatch a click right after the contextmenu gesture; that
    // click must not collapse the selection the menu was opened over.
    this.#ignoreNextClick = true;
    setTimeout(() => (this.#ignoreNextClick = false), 0);
  }

  /** Rows of a surface the menu acts on: the selection holding the clicked
   * row, or that row alone when it is not marked. */
  #menuKeys(surface: RadioSurface, clicked: string): string[] {
    const marked = new Set(this.selected()[surface]);
    if (marked.has(clicked)) {
      return this.#surfaceRows()[surface].map((row) => row.key).filter((key) => marked.has(key));
    }
    return [clicked];
  }

  /** ---- Favorites row menu ---- */
  readonly favMenu = signal<{ x: number; y: number; station: Favorite } | null>(null);

  openFavMenu(event: MouseEvent, station: Favorite): void {
    event.preventDefault();
    if (!this.selected().fav.has(station.id)) {
      this.selectOnly('fav', station.id);
    }
    this.#armClickGuard();
    this.favMenu.set({ x: event.clientX, y: event.clientY, station });
  }

  menuFavPlay(): void {
    const station = this.favMenu()?.station;
    this.favMenu.set(null);
    if (station) {
      this.playFavorite(station);
    }
  }

  /** Remove the marked favorites, one confirm for the whole set.
   * Bounded: the loop stops at the first failure and surfaces it. */
  async menuFavRemove(): Promise<void> {
    const clicked = this.favMenu()?.station;
    this.favMenu.set(null);
    if (!clicked) {
      return;
    }
    const ids = new Set(this.#menuKeys('fav', clicked.id));
    const stations = this.favorites().filter((f) => ids.has(f.id));
    const single = stations.length === 1 ? stations[0] : null;
    if (!window.confirm(this.i18n.t(single ? 'radio.confirmRemove' : 'radio.confirmRemoveMany', {
      name: single?.name ?? '',
      count: stations.length,
    }))) {
      return;
    }
    for (const station of stations) {
      try {
        await removeLocalFavorite(station.id);
      } catch (err) {
        this.problem.set(String(err));
        await this.reloadFavorites();
        return;
      }
    }
    this.favorites.set(this.favorites().filter((f) => !ids.has(f.id)));
    this.selected.update((sets) => ({ ...sets, fav: new Set() }));
  }

  /** ---- Directory row menu ---- */
  readonly dirMenu = signal<{ x: number; y: number; hit: StationHit } | null>(null);

  openDirMenu(event: MouseEvent, hit: StationHit): void {
    event.preventDefault();
    if (!this.selected().dir.has(hit.url)) {
      this.selectOnly('dir', hit.url);
    }
    this.#armClickGuard();
    this.dirMenu.set({ x: event.clientX, y: event.clientY, hit });
  }

  menuDirPlay(): void {
    const hit = this.dirMenu()?.hit;
    this.dirMenu.set(null);
    if (hit) {
      this.playDirectory(hit);
    }
  }

  /** Save the marked directory rows that are not saved yet.
   * Bounded: the loop stops at the first failure and surfaces it. */
  async menuDirSave(): Promise<void> {
    const clicked = this.dirMenu()?.hit;
    this.dirMenu.set(null);
    if (!clicked) {
      return;
    }
    const urls = new Set(this.#menuKeys('dir', clicked.url));
    const hits = this.results().filter((hit) => urls.has(hit.url) && !this.isSaved(hit));
    for (const hit of hits) {
      try {
        await addLocalFavorite(hit.name, hit.url);
      } catch (err) {
        this.problem.set(String(err));
        await this.reloadFavorites();
        return;
      }
    }
    if (hits.length) {
      this.note.set(this.i18n.t('radio.saved'));
      await this.reloadFavorites();
      this.selected.update((sets) => ({ ...sets, dir: new Set() }));
    }
  }

  /** Server menu: delete now acts on the marked set (one confirm). */
  async menuSrvDelete(): Promise<void> {
    const clicked = this.menu()?.station;
    this.menu.set(null);
    if (!clicked) {
      return;
    }
    const ids = new Set(this.#menuKeys('srv', clicked.id));
    const stations = this.serverStations().filter((st) => ids.has(st.id));
    const single = stations.length === 1 ? stations[0] : null;
    if (!window.confirm(this.i18n.t(single ? 'radio.confirmRemoveServer' : 'radio.confirmRemoveMany', {
      name: single?.name ?? '',
      count: stations.length,
    }))) {
      return;
    }
    for (const station of stations) {
      if (this.editingId() === station.id) {
        this.cancelEdit();
      }
      try {
        await deleteServerStation(station.id);
      } catch (err) {
        this.problem.set(String(err));
        await this.loadServerStations();
        return;
      }
    }
    this.note.set(this.i18n.t('radio.deletedServer'));
    await this.loadServerStations();
    this.selected.update((sets) => ({ ...sets, srv: new Set() }));
  }

  isSaved(hit: StationHit): boolean {
    return this.favorites().some((f) => f.url === hit.url);
  }

  detail(hit: StationHit): string {
    return [hit.country, hit.codec, hit.bitrate ? `${hit.bitrate} kbps` : '']
      .filter((part) => !!part)
      .join(' · ');
  }
}
