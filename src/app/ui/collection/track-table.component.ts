import { Component, ElementRef, computed, effect, inject, input, output, signal, viewChild } from '@angular/core';
import type { LocalTrack } from '../../api/local';
import { I18n } from '../../i18n/i18n.service';
import { TabState } from '../tab-state';
import { Icon } from '../icon.component';
import type { IconName } from '../icon.component';
import { trackRowView, type TrackRowView } from './models';

export interface TrackRowAction {
  /** Stable id, exposed as `data-act` so a test can name the action. */
  id: string;
  icon: IconName;
  /** Tooltip and accessible name of the button. */
  label: string;
}

export type TrackSortKey = 'title' | 'artist' | 'album' | 'rating' | 'duration';

/** For a view that resolves its own rows: the fallback never selects anything. */
const NOTHING_SELECTED: ReadonlySet<string> = new Set<string>();

export interface TrackColumnFilters {
  title: string;
  artist: string;
  album: string;
  genre: string;
  year: string;
  rating: string;
}

export interface TrackTableColumns {
  art: boolean;
  file: boolean;
  year: boolean;
  genre: boolean;
  filters: boolean;
}

export type TrackRow =
  | { kind: 'group'; key: string; header: string; artist: string; count: number }
  | {
      kind: 'track';
      key: string;
      track: LocalTrack;
      index: number;
      /**
       * Paint-ready fields, resolved by the owner once per page. A row that
       * arrives without one is resolved on paint (see `resolve`); the library's
       * rows never take that path.
       */
      view?: TrackRowView;
    };

export interface TrackTableConfig {
  columns: TrackTableColumns;
  density: 'compact' | 'comfortable';
  /** `null` when the list is ordered by something the headers cannot show. */
  sortKey: TrackSortKey | null;
  sortAsc: boolean;
  colFilters: TrackColumnFilters;
  /**
   * Per-row state, read only by `resolve`.
   *
   * A view that resolves its rows at the source (the local library hands every
   * row a `TrackRowView`) leaves these out: the config then carries nothing
   * that a ★ or a click changes, so the cells' column reads stay valid.
   */
  /** Path of the track on air. */
  playingPath?: string;
  /** Path of the row the user just clicked (marked, not playing). */
  activePath?: string;
  selected?: ReadonlySet<string>;
  ratings?: Record<string, number>;
  /** Album → cover data URI, asked for only by the rows that are painted. */
  cover?: (album: string, path: string) => string | null;
  /** Paths the parent flags on the row itself (the Inbox's processed files). */
  flagged?: ReadonlySet<string>;
}

/**
 * MusicBee's track table: sortable headers, optional column filters, group
 * separators and windowed rows.
 *
 * Presentation only. The parent decides which rows exist; this component owns
 * the scroll window, the column headers and the row interactions.
 */
@Component({
  selector: 'app-track-table',
  imports: [Icon],
  templateUrl: './track-table.component.html',
  styleUrl: './track-table.component.scss',
})
export class TrackTable {
  readonly i18n = inject(I18n);

  readonly rows = input.required<TrackRow[]>();
  readonly config = input.required<TrackTableConfig>();
  /**
   * One action the parent adds to every row's hover affordances, next to the
   * pencil and the row menu. The Inbox uses it to mark a file processed.
   */
  readonly rowAction = input<TrackRowAction | null>(null);
  /** Tab identity for the per-tab scroll memory; empty means "don't track". */
  readonly scrollKey = input<string>('');
  readonly #state = inject(TabState);

  /** The saved offset is applied once, after the first batch of rows lands. */
  #scrollRestored = false;

  readonly play = output<LocalTrack>();
  /** Shift+click: extend the selection from the last row instead of playing. */
  readonly shiftClick = output<string>();
  /** Ctrl+Shift: add the [anchor..row] range to the current selection. */
  readonly addRange = output<string>();
  /** Plain click: mark the row active without starting playback. */
  readonly activate = output<string>();
  /** Ctrl/Cmd+click: add or remove one row from the selection. */
  readonly toggleRow = output<string>();

  /** Open the row menu. Coordinates are viewport-based. */
  readonly menu = output<{ track: LocalTrack; x: number; y: number }>();
  readonly rowActionFire = output<LocalTrack>();
  readonly edit = output<LocalTrack>();
  readonly rate = output<{ track: LocalTrack; stars: number }>();
  readonly select = output<string>();
  readonly sort = output<TrackSortKey>();
  readonly colFilter = output<{ field: keyof TrackColumnFilters; value: string }>();
  /** Fired when the user scrolls within a page of the last rendered row. */
  readonly nearEnd = output<void>();

  readonly stars = [1, 2, 3, 4, 5];

  readonly scroller = viewChild<ElementRef<HTMLElement>>('listScroll');
  readonly head = viewChild<ElementRef<HTMLElement>>('listHead');
  readonly scrollTop = signal(0);
  readonly viewport = signal(520);
  readonly headHeight = signal(26);

  readonly rowHeight = computed(() => (this.config().density === 'comfortable' ? 32 : 26));

  constructor() {
    // Measure once per layout change: density, column filters and window size all
    // move the window boundaries.
    effect((onCleanup) => {
      const element = this.scroller()?.nativeElement;
      if (!element) {
        return;
      }
      const observer = new ResizeObserver(() => this.viewport.set(element.clientHeight));
      observer.observe(element);
      this.viewport.set(element.clientHeight);
      onCleanup(() => observer.disconnect());
    });

    effect((onCleanup) => {
      const element = this.head()?.nativeElement;
      if (!element) {
        return;
      }
      const observer = new ResizeObserver(() => this.headHeight.set(element.offsetHeight));
      observer.observe(element);
      this.headHeight.set(element.offsetHeight);
      onCleanup(() => observer.disconnect());
    });

    // Restore the tab's saved scroll once the first batch of rows is rendered;
    // later data changes must not yank the user to the old offset.
    effect(() => {
      const element = this.scroller()?.nativeElement;
      if (!element || !this.scrollKey() || !this.rows().length || this.#scrollRestored) {
        return;
      }
      const saved = this.#state.scrollFor(this.scrollKey());
      this.#scrollRestored = true;
      if (saved > 0 && saved <= element.scrollHeight) {
        element.scrollTop = saved;
        this.scrollTop.set(element.scrollTop);
      }
    });
  }

  readonly columnCount = computed(() => {
    const columns = this.config().columns;
    return (
      6 +
      (columns.art ? 1 : 0) +
      (columns.file ? 1 : 0) +
      (columns.year ? 1 : 0) +
      (columns.genre ? 1 : 0)
    );
  });

  /** Only the rows around the viewport are rendered. */
  readonly visible = computed(() => {
    const rows = this.rows();
    const height = this.rowHeight();
    const overscan = 10;
    const bodyTop = Math.max(0, this.scrollTop() - this.headHeight());
    const first = Math.max(0, Math.floor(bodyTop / height) - overscan);
    const last = Math.min(rows.length, Math.ceil((bodyTop + this.viewport()) / height) + overscan);
    return { first, rows: rows.slice(first, Math.max(first, last)) };
  });

  readonly padTop = computed(() => this.visible().first * this.rowHeight());
  readonly padBottom = computed(() => {
    const total = this.rows().length;
    const shown = this.visible();
    return Math.max(0, (total - shown.first - shown.rows.length) * this.rowHeight());
  });

  /**
   * File-manager/MusicBee contract: click marks, double click plays, Shift
   * extends, Ctrl/Cmd toggles. Playing on a single click made every other
   * gesture (range selection, context menu) start the music by accident.
   */
  /** Manual double-click: WebKit does not always deliver `dblclick` on rows. */
  #lastClick = { path: '', at: 0 };

  onRowClick(event: MouseEvent, track: LocalTrack): void {
    if (event.shiftKey) {
      event.preventDefault();
      if (event.ctrlKey || event.metaKey) {
        this.addRange.emit(track.path);
      } else {
        this.shiftClick.emit(track.path);
      }
      return;
    }
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      this.toggleRow.emit(track.path);
      return;
    }
    const now = Date.now();
    if (this.#lastClick.path === track.path && now - this.#lastClick.at < 450) {
      this.#lastClick = { path: '', at: 0 };
      this.play.emit(track);
      return;
    }
    this.#lastClick = { path: track.path, at: now };
    this.activate.emit(track.path);
  }

  /** Arrow keys walk the rendered rows, like every other list. */
  moveFocus(event: Event, delta: number): void {
    event.preventDefault();
    const row = (event.target as HTMLElement).closest('tr');
    let sibling = delta > 0 ? row?.nextElementSibling : row?.previousElementSibling;
    while (sibling && !(sibling instanceof HTMLTableRowElement && sibling.tabIndex === 0)) {
      sibling = delta > 0 ? sibling.nextElementSibling : sibling.previousElementSibling;
    }
    if (sibling instanceof HTMLElement) {
      sibling.focus();
    }
  }

  /** Right click on a row: own the event so no native menu leaks through. */
  openRowMenu(event: MouseEvent, track: LocalTrack): void {
    event.preventDefault();
    event.stopPropagation();
    this.menu.emit({ track, x: event.clientX, y: event.clientY });
  }

  /** The "⋯" affordance: same menu, anchored under the button. */
  openRowMenuFromButton(event: MouseEvent, track: LocalTrack): void {
    event.preventDefault();
    event.stopPropagation();
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    this.menu.emit({ track, x: rect.left, y: rect.bottom });
  }

  onScroll(event: Event): void {
    const element = event.target as HTMLElement;
    const value = element.scrollTop;
    this.scrollTop.set(value);
    // Ask for the next page before the bottom is reached, so the list keeps
    // scrolling instead of stopping dead.
    const remaining = element.scrollHeight - value - element.clientHeight;
    if (remaining < this.rowHeight() * 20) {
      this.nearEnd.emit();
    }
    if (this.scrollKey()) {
      this.#state.setScroll(this.scrollKey(), value);
    }
  }

  /** Jump to the first row whose letter matches (used by the A-Z strip). */
  jumpTo(letter: string, matches: (track: LocalTrack) => string): void {
    const index = this.rows().findIndex(
      (row) => row.kind === 'track' && matches(row.track) === letter,
    );
    if (index < 0) {
      return;
    }
    const element = this.scroller()?.nativeElement;
    if (!element) {
      return;
    }
    element.scrollTop = index * this.rowHeight() + this.headHeight();
    this.scrollTop.set(element.scrollTop);
  }

  /**
   * Resolve a row that arrived without its view.
   *
   * The local library hands over rows already resolved once per page, so its
   * cells are field reads. A thin caller (the Inbox) can keep handing over bare
   * rows; they cost one resolution per row per pass instead of one per cell.
   */
  resolve(row: Extract<TrackRow, { kind: 'track' }>): TrackRowView {
    const config = this.config();
    return trackRowView(row.track, {
      ratings: config.ratings ?? {},
      selected: config.selected ?? NOTHING_SELECTED,
      playingPath: config.playingPath ?? '',
      activePath: config.activePath ?? '',
      flagged: config.flagged,
      cover: config.cover,
    });
  }

  ariaSort(key: TrackSortKey): 'ascending' | 'descending' | 'none' {
    const config = this.config();
    return config.sortKey === key ? (config.sortAsc ? 'ascending' : 'descending') : 'none';
  }

  arrow(key: TrackSortKey): string {
    const config = this.config();
    return config.sortKey === key ? (config.sortAsc ? '↑' : '↓') : '';
  }
}
