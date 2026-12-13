import { Component, ElementRef, computed, effect, inject, input, output, signal, viewChild } from '@angular/core';
import { CollectionAlbum, ArtSize, CollectionTrack, albumCoverOf, discGroups, splitColumns, type AlbumCoverResolver } from './models';
import { Icon } from '../icon.component';
import { I18n } from '../../i18n/i18n.service';
import { gridWindow } from './grid-window';
import { DoubleClick, focusSiblingRow, moveGridFocus } from '../list-nav';
import { formatTime } from '../format';
import { trackRowClick, type RowGesture } from './row-gesture';

/**
 * MusicBee's "Album Covers": a responsive grid of covers.
 *
 * Presentation only — the caller owns selection, playback and the source of
 * the albums, so the local library and Navidrome share the exact same view.
 *
 * The grid windows its own rows: a thousand albums used to mean a thousand
 * cards with a decoded cover each, which is what inflated the webview by
 * hundreds of megabytes. Row pitch and column count are measured from the real
 * layout (the CSS uses `auto-fill`, so neither can be assumed).
 */
@Component({
  selector: 'app-cover-grid',
  imports: [Icon],
  templateUrl: './cover-grid.component.html',
  styleUrl: './cover-grid.component.scss',
})
export class CoverGrid {
  readonly i18n = inject(I18n);

  fmtTime(seconds: number): string {
    return formatTime(seconds);
  }

  /**
   * Arrow keys walk the grid (left/right one card, up/down a full row) and the
   * expanded album's track list, which shares the same claim on the keys.
   */
  onCardKey(event: KeyboardEvent): void {
    if (!event.key.startsWith('Arrow')) {
      return;
    }
    moveGridFocus(event, event.key, '.cover-card', '.cover-grid');
  }

  onTrackKey(event: KeyboardEvent): void {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') {
      return;
    }
    focusSiblingRow(event, event.key === 'ArrowDown' ? 1 : -1, '.at-list li');
  }
  readonly albums = input.required<CollectionAlbum[]>();
  /**
   * Artwork per card, read in this template: the binding subscribes to one
   * album's signal, so a cover arriving repaints that card and nothing else.
   * Sources that already resolved the artwork keep the default.
   */
  readonly coverOf = input<AlbumCoverResolver>(albumCoverOf);
  readonly artSize = input<ArtSize>('medium');
  readonly selectedKey = input<string>('');
  /** Albums marked as selected (Ctrl+click builds this set). */
  readonly selectedKeys = input<ReadonlySet<string>>(new Set<string>());
  /** Show the "open album" affordance (server library does, local doesn't). */
  readonly showOpen = input(false);
  /** The artist view shows plain covers: no artist/count line, no play badge. */
  readonly showMeta = input(true);
  readonly showPlay = input(true);
  /** Extra albums left out by a cap, shown as a note. */
  readonly hiddenCount = input(0);
  readonly emptyText = input('');

  /** The album expanded inline under its own cover — as an overlay: the grid
      never reflows, covers keep their exact positions. */
  readonly expandedAlbum = input<CollectionAlbum | null>(null);
  /** Local-library-only summary/actions; Navidrome keeps the existing expander. */
  readonly showExpanderHeader = input(false);
  readonly addToPlaylist = output<CollectionAlbum>();

  expanderDuration(album: CollectionAlbum): number {
    return (album.tracks ?? []).reduce((sum, track) => sum + track.duration, 0);
  }
  readonly expandedKey = computed(() => this.expandedAlbum()?.key ?? '');
  /** Track selection + now-playing for the inline expander rows. */
  readonly rowSelectedKeys = input<ReadonlySet<string>>(new Set<string>());
  readonly playingPath = input('');

  /**
   * Single click. `additive` is true when the click carried Ctrl/Cmd, so the
   * caller can add the album to a multi-selection instead of replacing it;
   * `shift` is true when it carried Shift, for callers that build ranges.
   */
  readonly pick = output<{ album: CollectionAlbum; additive: boolean; shift: boolean }>();
  /** Right click on a card: coordinates are viewport-based. */
  readonly contextMenu = output<{ album: CollectionAlbum; x: number; y: number }>();
  /** Double click / Enter / play button. */
  readonly play = output<CollectionAlbum>();
  readonly open = output<CollectionAlbum>();
  /** Expander row gestures, play and context menu (same contract as the
      album blocks: click selects, Ctrl toggles, Shift ranges). */
  readonly rowSelect = output<{ album: CollectionAlbum; track: CollectionTrack; gesture: RowGesture }>();
  readonly playTrack = output<{ album: CollectionAlbum; track: CollectionTrack }>();
  readonly rowMenu = output<{ track: CollectionTrack; x: number; y: number }>();
  /** The expander must close (close button, or a click outside any card). */
  readonly collapse = output<void>();

  /** The row contract lives in one place (the blocks use the same helper). */
  readonly #rowDouble = new DoubleClick();
  readonly activeRow = signal('');

  onRowClick(album: CollectionAlbum, track: CollectionTrack, event: MouseEvent): void {
    trackRowClick(this.#rowDouble, album, track, event, (gesture) => {
      if (gesture === 'select') {
        this.activeRow.set(track.path);
      }
      this.rowSelect.emit({ album, track, gesture });
    }, () => this.playTrack.emit({ album, track }));
  }

  openRowMenu(event: MouseEvent, track: CollectionTrack): void {
    event.preventDefault();
    event.stopPropagation();
    this.rowMenu.emit({ track, x: event.clientX, y: event.clientY });
  }

  /** A click on anything that is not a card or the expander closes it: the
      expander belongs to its cover, not to the whole page. */
  onBackgroundClick(event: MouseEvent): void {
    const target = event.target as HTMLElement | null;
    if (target?.closest('.cover-card, .cover-expander')) {
      return;
    }
    if (this.expandedKey()) {
      this.collapse.emit();
    }
  }

  /** Rows of the expanded album: disc order, split in two balanced columns. */
  expanderLists(album: CollectionAlbum): CollectionTrack[][] {
    const flat = discGroups(album.tracks ?? []).flatMap((group) => [...group.left, ...group.right]);
    const { left, right } = splitColumns(flat);
    return [left, right];
  }

  /** Base paddings from the stylesheet, kept in the reserved heights. */
  readonly #baseTop = 13;
  readonly #baseBottom = 26;
  /** Cards rendered before the layout is measured (enough for two rows). */
  readonly #probe = 60;

  readonly grid = viewChild<ElementRef<HTMLElement>>('grid');
  readonly scrollTop = signal(0);
  readonly viewport = signal(640);
  readonly width = signal(0);
  readonly columns = signal(1);
  /** Row pitch in pixels; 0 means "layout not measured yet". */
  readonly pitch = signal(0);
  readonly rowGap = signal(0);
  /** Overlay anchor: top of the expander, just below its own cover. */
  readonly expanderTop = signal(0);

  #measureTimer: ReturnType<typeof setTimeout> | null = null;
  /** Previous album count, to notice the list shrinking under the scroll. */
  #lastTotal = -1;

  readonly window = computed(() => {
    const pitch = this.pitch();
    if (!pitch) {
      return null;
    }
    return gridWindow(this.albums().length, this.columns(), pitch, this.scrollTop(), this.viewport());
  });

  /** Windowing only pays for big lists (the server grid, 500 albums). The
      panel is capped at 60: rendering it plain keeps the layout constant, so
      opening/closing the expander never re-mounts cards or shifts the grid. */
  #plain(): boolean {
    return this.albums().length <= 72;
  }

  /** Albums that must exist in the DOM right now. */
  readonly shown = computed(() => {
    if (this.#plain() || this.expandedKey()) {
      return this.albums();
    }
    const albums = this.albums();
    const window = this.window();
    if (!window) {
      return albums.slice(0, this.#probe);
    }
    return albums.slice(window.first, window.first + window.count);
  });

  readonly padTop = computed(() =>
    this.#plain() || this.expandedKey() ? this.#baseTop : this.#baseTop + (this.window()?.padTop ?? 0),
  );
  readonly padBottom = computed(() => {
    const base = this.#plain() || this.expandedKey() ? this.#baseBottom : this.#baseBottom + (this.window()?.padBottom ?? 0);
    return base + this.#expanderScrollRoom();
  });

  constructor() {
    // Anchor the overlay whenever its album or the layout changes.
    effect(() => {
      this.expandedAlbum();
      this.columns();
      this.pitch();
      setTimeout(() => this.#anchorExpander(), 0);
    });
    // The container size decides how many albums fit in the window.
    effect((onCleanup) => {
      const grid = this.grid()?.nativeElement;
      if (!grid) {
        return;
      }
      // The grid is the scroll container, so its clientHeight is the visible
      // box — but only when its ancestors give it a bounded height. When they
      // do not, clientHeight reports the content height, the window expands to
      // fit it, the taller content reports more height, and the pair loops:
      // measured 720 → 5331 → 720 on every pass, re-rendering the grid forever.
      // Taking the smallest of grid/host/window keeps the window tied to what
      // is on screen no matter how the host is laid out.
      const measure = () => {
        const host = grid.parentElement;
        const visible = Math.min(
          grid.clientHeight || Number.POSITIVE_INFINITY,
          host?.clientHeight || Number.POSITIVE_INFINITY,
          window.innerHeight || Number.POSITIVE_INFINITY,
        );
        this.viewport.set(Number.isFinite(visible) ? visible : grid.clientHeight);
        this.width.set(grid.clientWidth);
      };
      const observer = new ResizeObserver(measure);
      observer.observe(grid);
      if (grid.parentElement) {
        observer.observe(grid.parentElement);
      }
      measure();
      onCleanup(() => observer.disconnect());
    });

    // A filter that leaves fewer albums must not strand the user in the middle
    // of a list that no longer exists: the reserved padding keeps their old
    // offset technically valid, so the grid would look empty.
    effect(() => {
      const total = this.albums().length;
      if (this.#lastTotal >= 0 && total < this.#lastTotal && this.scrollTop() > 0) {
        const grid = this.grid()?.nativeElement;
        if (grid) {
          grid.scrollTop = 0;
          this.scrollTop.set(0);
        }
      }
      this.#lastTotal = total;
    });

    // Re-measure after the layout settles: size change, art size, new albums.
    effect(() => {
      this.artSize();
      this.width();
      this.albums().length;
      if (this.#measureTimer) {
        clearTimeout(this.#measureTimer);
      }
      this.#measureTimer = setTimeout(() => this.#measure(), 0);
    });
  }

  /** Read the real layout: how many cards fit per row and how tall a row is. */
  #measure(): void {
    const grid = this.grid()?.nativeElement;
    if (!grid) {
      return;
    }
    const cards = Array.from(grid.querySelectorAll<HTMLElement>('.cover-card'));
    if (!cards.length) {
      this.pitch.set(0);
      return;
    }
    const firstTop = cards[0].offsetTop;
    let sameRow = 0;
    let secondRow: HTMLElement | undefined;
    for (const card of cards) {
      if (card.offsetTop === firstTop) {
        sameRow += 1;
      } else if (!secondRow && card.offsetTop > firstTop) {
        secondRow = card;
      }
    }
    const gap = Number.parseFloat(getComputedStyle(grid).rowGap) || 0;
    const pitch = secondRow ? secondRow.offsetTop - firstTop : cards[0].offsetHeight + gap;
    this.columns.set(Math.max(1, sameRow));
    this.rowGap.set(gap);
    if (pitch > 0) {
      this.pitch.set(pitch);
    }
    // The overlay anchors to its own cover: re-anchor after any re-measure.
    this.#anchorExpander();
  }

  /** Where the expander overlay sits: just below its own cover. */
  #anchorExpander(): void {
    const album = this.expandedAlbum();
    if (!album) {
      return;
    }
    const card = this.grid()?.nativeElement?.querySelector<HTMLElement>(
      `.cover-card[data-key="${CSS.escape(album.key)}"]`,
    );
    if (card) {
      this.expanderTop.set(card.offsetTop + card.offsetHeight + 4);
    }
  }

  /** Scroll room for the overlay: absolute elements do not extend the scroll
      area, so the grid reserves space below when the expander hangs off the
      last row. Cards never move: only the reachable scroll end does. */
  #expanderScrollRoom(): number {
    const album = this.expandedAlbum();
    if (!album) {
      return 0;
    }
    const rows = Math.ceil((album.tracks?.length ?? 1) / 2);
    return rows * 22 + 64;
  }

  onScroll(event: Event): void {
    this.scrollTop.set((event.target as HTMLElement).scrollTop);
  }
}
