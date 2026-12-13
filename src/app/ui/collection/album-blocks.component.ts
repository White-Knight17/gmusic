import {
  Component,
  DestroyRef,
  Directive,
  ElementRef,
  OnInit,
  OnDestroy,
  effect,
  inject,
  input,
  output,
  signal,
  untracked,
  viewChild,
} from '@angular/core';
import { ArtSize, CollectionAlbum, CollectionTrack, albumCoverOf, discGroups, totalDuration, type AlbumCoverResolver } from './models';
import { Icon } from '../icon.component';
import { I18n } from '../../i18n/i18n.service';
import { formatLongTime, formatTime } from '../format';
import { DoubleClick } from '../list-nav';
import { trackRowClick, type RowGesture } from './row-gesture';

/**
 * How much room one album block paints, in the units the stylesheet uses.
 *
 * The stylesheet needs it twice, from the same numbers: as the stand-in of a
 * block the browser is skipping (`contain-intrinsic-size`) and as the height a
 * block holds while its rows are not mounted yet (`.pending`). A block's height
 * is its header plus one row per painted row, one grid per disc and the
 * headings of a multi-disc album (see the `--at-*` geometry in the stylesheet).
 */
interface BlockShape {
  /** Rows of track buttons: each disc splits its tracks into two columns. */
  rows: number;
  /** Grids: one per disc, so a single-disc album has exactly one. */
  discs: number;
  /** Disc headings: every disc of a multi-disc album, none otherwise. */
  heads: number;
}

/** A block with no tracks yet (the server albums still loading). */
const NO_TRACKS: BlockShape = { rows: 0, discs: 1, heads: 0 };

/**
 * How far outside the scroller a block still mounts its rows.
 *
 * A block is ~670px tall (40 tracks in two columns) and the panel shows about
 * one of them, so one scroller height of slack above and below is a full block
 * of runway: a block is already mounted before it enters the box, and a user
 * scrolling down never meets a block whose rows have not been created yet.
 */
const MOUNT_MARGIN = '100% 0px 100% 0px';

/**
 * Marks one album block for windowing.
 *
 * The block announces itself as Angular paints it and says goodbye when it is
 * removed, so the panel always knows which sections are in the DOM without
 * scanning for them after a change detection pass (an effect can run before the
 * loop that creates them, which was measured).
 */
@Directive({ selector: 'section[atBlock]' })
export class AlbumBlockAnchor implements OnInit, OnDestroy {
  readonly #panel = inject(AlbumBlocks);
  readonly #host = inject<ElementRef<HTMLElement>>(ElementRef);
  /** The album's key: the identity the panel mounts its rows by. */
  readonly key = input.required<string>({ alias: 'atBlock' });

  ngOnInit(): void {
    this.#panel.anchor(this.#host.nativeElement, this.key());
  }

  ngOnDestroy(): void {
    this.#panel.release(this.#host.nativeElement);
  }
}

/**
 * MusicBee's "Album and Tracks": each album as a block with its header and the
 * tracks in two columns, one grid per disc when the album has several.
 *
 * Presentation only; both libraries feed it the same shape.
 */
@Component({
  selector: 'app-album-blocks',
  imports: [Icon, AlbumBlockAnchor],
  templateUrl: './album-blocks.component.html',
  styleUrl: './album-blocks.component.scss',
})
export class AlbumBlocks {
  readonly i18n = inject(I18n);
  readonly albums = input.required<CollectionAlbum[]>();
  /**
   * Artwork per album block, read in this template: one signal per album, so a
   * cover arriving repaints that block's header instead of the whole panel.
   */
  readonly coverOf = input<AlbumCoverResolver>(albumCoverOf);
  readonly artSize = input<ArtSize>('medium');
  readonly emptyText = input('');
  /** Track currently playing, so its row can be highlighted. */
  readonly playingPath = input('');

  readonly play = output<CollectionAlbum>();
  readonly enqueue = output<CollectionAlbum>();
  readonly playTrack = output<{ album: CollectionAlbum; track: CollectionTrack }>();
  readonly shuffle = output<CollectionAlbum>();
  readonly addTo = output<CollectionAlbum>();

  /** The panel's scroller: the box a block has to come near to mount its rows. */
  readonly scroller = viewChild<ElementRef<HTMLElement>>('atCenter');
  /**
   * Album keys whose track rows are in the DOM.
   *
   * Mounting is **one-way**: a block that has been near the viewport keeps its
   * rows, so scrolling up and down never re-creates them (no thrash) and the
   * list does not change height under the pointer. The cost is memory for the
   * blocks a user has actually walked past; `content-visibility` still keeps
   * those out of layout and paint while they are off screen.
   */
  readonly mountedKeys = signal<ReadonlySet<string>>(new Set<string>());
  readonly #destroy = inject(DestroyRef);
  /** The block sections in the DOM, by node, with the key they mount by. */
  readonly #anchors = new Map<HTMLElement, string>();
  #observer: IntersectionObserver | null = null;

  /** One click marks a row, two clicks play it (same contract everywhere). */
  readonly #rowDouble = new DoubleClick();
  /** Painted size per track list, so a repaint never re-groups the panel. */
  readonly #shapes = new WeakMap<CollectionTrack[], BlockShape>();
  readonly activePath = signal('');
  /** Which rows are selected (owned by the parent view). */
  readonly selectedKeys = input<Set<string>>(new Set<string>());
  /** Ctrl toggles a row, Shift extends within the album, plain marks it. */
  readonly rowSelect = output<{
    album: CollectionAlbum;
    track: CollectionTrack;
    gesture: RowGesture;
  }>();
  /** Right click on a track row: coordinates are viewport-based. */
  readonly trackMenu = output<{ track: CollectionTrack; x: number; y: number }>();

  constructor() {
    // Mount a block's rows when it comes near the scroller, not when the list is
    // built: choosing the heaviest artist of the real library created 1.763
    // rows in one pass, and that is the wait the user reports. The scroller is
    // the observer's root and the browser does the maths, so scrolling costs no
    // measurement here.
    effect(() => {
      const scroller = this.scroller()?.nativeElement;
      const keys = this.albums().map((album) => album.key);
      if (!scroller) {
        return;
      }
      // A new list releases the keys it no longer carries (another artist, a
      // filter): every selection starts windowed, and nothing is inherited.
      untracked(() => this.#prune(new Set(keys)));
      if (typeof IntersectionObserver === 'undefined') {
        // No observer (a test DOM, an old engine): paint the panel as before.
        untracked(() => this.mountedKeys.set(new Set(keys)));
        return;
      }
      untracked(() => this.#watch(scroller));
    });
    this.#destroy.onDestroy(() => this.#observer?.disconnect());
  }

  /**
   * A block offering itself for windowing, as Angular paints it.
   *
   * Called by the anchor directive rather than discovered later: an effect can
   * run before the loop that creates the blocks (measured), and looking for the
   * sections again after every change is both later and blind to a list that
   * arrives with the same node count.
   */
  anchor(node: HTMLElement, key: string): void {
    this.#anchors.set(node, key);
    if (this.#observer && !this.mountedKeys().has(key)) {
      this.#observer.observe(node);
    }
  }

  /** The block is going away (another artist, a filter): stop watching it. */
  release(node: HTMLElement): void {
    this.#anchors.delete(node);
    this.#observer?.unobserve(node);
  }

  onTrackClick(album: CollectionAlbum, track: CollectionTrack, event?: MouseEvent): void {
    trackRowClick(this.#rowDouble, album, track, event, (gesture) => {
      if (gesture === 'select') {
        // A plain click enters the selection, like every other list.
        this.activePath.set(track.path);
      }
      this.rowSelect.emit({ album, track, gesture });
    }, () => this.playTrack.emit({ album, track }));
  }

  /** Forget the mounted keys the current album list does not carry. */
  #prune(live: ReadonlySet<string>): void {
    const mounted = this.mountedKeys();
    const kept = new Set([...mounted].filter((key) => live.has(key)));
    if (kept.size !== mounted.size) {
      this.mountedKeys.set(kept);
    }
  }

  /** Point the observer at every block already registered without one. */
  #watch(scroller: HTMLElement): void {
    const observer = this.#observerFor(scroller);
    const mounted = this.mountedKeys();
    for (const [node, key] of this.#anchors) {
      if (!mounted.has(key)) {
        observer.observe(node);
      }
    }
  }

  /**
   * The panel's one observer: a block that comes near the scroller mounts its
   * rows and stops being watched (mounting is one-way), so the callback runs
   * once per block and never on a scroll that only moves mounted ones.
   */
  #observerFor(scroller: HTMLElement): IntersectionObserver {
    if (this.#observer) {
      return this.#observer;
    }
    this.#observer = new IntersectionObserver(
      (entries) => {
        const arriving: string[] = [];
        for (const entry of entries) {
          if (!entry.isIntersecting) {
            continue;
          }
          this.#observer?.unobserve(entry.target);
          const key = this.#anchors.get(entry.target as HTMLElement) ?? '';
          if (key && !this.mountedKeys().has(key)) {
            arriving.push(key);
          }
        }
        if (arriving.length) {
          this.mountedKeys.set(new Set([...this.mountedKeys(), ...arriving]));
        }
      },
      { root: scroller, rootMargin: MOUNT_MARGIN },
    );
    return this.#observer;
  }

  openTrackMenu(event: MouseEvent, track: CollectionTrack): void {
    event.preventDefault();
    event.stopPropagation();
    this.trackMenu.emit({ track, x: event.clientX, y: event.clientY });
  }

  groups(album: CollectionAlbum): ReturnType<typeof discGroups> {
    return discGroups(album.tracks ?? []);
  }

  /**
   * The block's painted size, measured once per track list.
   *
   * Why it exists: off-screen blocks are skipped by `content-visibility`, and
   * the browser stands them in with `contain-intrinsic-size`, which needs to
   * know how many rows and grids the block has before it has ever painted it.
   * Wrong numbers show up as a scrollbar that jumps while scrolling.
   *
   * Cached by the track array so a playing mark or a selection change repaints
   * the panel without re-grouping it: this is the same measurement the template
   * makes per disc, so it is not repeated on every change detection pass.
   */
  blockShape(album: CollectionAlbum): BlockShape {
    const tracks = album.tracks ?? [];
    if (!tracks.length) {
      return NO_TRACKS;
    }
    const cached = this.#shapes.get(tracks);
    if (cached) {
      return cached;
    }
    const groups = discGroups(tracks);
    let rows = 0;
    for (const group of groups) {
      rows += Math.max(group.left.length, group.right.length);
    }
    const shape = {
      rows,
      discs: Math.max(1, groups.length),
      heads: groups.length > 1 ? groups.length : 0,
    };
    this.#shapes.set(tracks, shape);
    return shape;
  }

  duration(album: CollectionAlbum): number {
    return totalDuration(album.tracks ?? []);
  }

  fmtTotal(seconds: number): string {
    return formatLongTime(seconds);
  }

  fmt(seconds: number): string {
    return formatTime(seconds);
  }
}
