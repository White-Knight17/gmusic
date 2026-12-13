import { Component, computed, inject, input, output } from '@angular/core';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../icon.component';
import type { NameCoverResolver } from './models';

/** Gestures the local owner applies to its artist-id selection set. */
export interface ArtistRailGesture {
  name: string;
  ctrl: boolean;
  shift: boolean;
  /** Ctrl+arrow moves focus without changing the selection. */
  focusOnly?: boolean;
  /** Escape or the All artists row clears the selection. */
  clear?: boolean;
}

/** One row of the Album Artist rail. */
export interface RailArtist {
  name: string;
  albumCount: number;
  /** Cover of one of the artist's albums, used as the thumbnail. */
  cover?: string | null;
}

/**
 * MusicBee's Album Artist rail: the left column of the Album and Tracks panel.
 *
 * Shared by both libraries — the local one builds the list from its tracks, the
 * server one from the album list; the rail only paints it.
 */
@Component({
  selector: 'app-artist-rail',
  imports: [Icon],
  template: `
    <aside class="at-artists" [attr.data-claims-arrow-keys]="multiSelect() ? '' : null"
      [attr.aria-label]="i18n.t('at.albumArtist')">
      <div class="at-side-title">{{ i18n.t('at.albumArtist') }}</div>
      @if (multiSelect() && selectedCount() > 0) {
        <button type="button" class="at-play-selected-artists" (click)="playSelected.emit()">
          <app-icon name="play" [size]="12" [fill]="true" />
          {{ i18n.t('at.playSelectedArtists', { count: selectedCount() }) }}
        </button>
      }
      <div class="at-artist-list" [attr.role]="multiSelect() ? 'listbox' : null"
        [attr.aria-multiselectable]="multiSelect() ? 'true' : null"
        [attr.aria-label]="i18n.t('at.albumArtist')">
      <button type="button" class="at-artist" [class.on]="isAllSelected()"
        [attr.data-artist]="''" [attr.role]="multiSelect() ? 'option' : null"
        [attr.aria-selected]="multiSelect() ? isAllSelected() : null"
        (click)="selectAll($event)" (keydown)="onArtistKeydown($event, '')"
        (contextmenu)="menu.emit({ artist: '*', x: $event.clientX, y: $event.clientY })">
        <span class="at-artist-cover placeholder" aria-hidden="true">
          <app-icon name="music" [size]="13" />
        </span>
        <span class="at-artist-meta">
          <span class="at-artist-name">{{ i18n.t('at.allArtists') }}</span>
          <span class="at-artist-count">{{ artists().length }}</span>
        </span>
      </button>
      @for (artist of artists(); track artist.name) {
        <button
          type="button"
          class="at-artist"
          [class.on]="isSelected(artist.name)"
          [attr.data-artist]="artist.name"
          [attr.role]="multiSelect() ? 'option' : null"
          [attr.aria-selected]="multiSelect() ? isSelected(artist.name) : null"
          (click)="selectArtist($event, artist.name)"
          (keydown)="onArtistKeydown($event, artist.name)"
          (contextmenu)="menu.emit({ artist: artist.name, x: $event.clientX, y: $event.clientY })">
          @if (cover(artist); as art) {
            <!-- Deliberately eager: the route reuse strategy detaches this view
                 instead of destroying it, and WebKitGTK never re-evaluates a
                 deferred image for a subtree that comes back. Deferring a 32px
                 thumbnail buys nothing anyway. -->
            <img class="at-artist-cover" [src]="art" alt="" />
          } @else {
            <span class="at-artist-cover placeholder" aria-hidden="true">
              <app-icon name="music" [size]="13" />
            </span>
          }
          <span class="at-artist-meta">
            <span class="at-artist-name">{{ artist.name }}</span>
            <span class="at-artist-count">{{ artist.albumCount }}</span>
          </span>
        </button>
      }
      </div>
    </aside>
  `,
  styles: `
    :host {
      display: contents;
    }

    .at-artists {
      width: 22rem;
      flex: none;
      min-height: 0;
      overflow-y: auto;
      padding: 0.35rem;
      border-right: 1px solid var(--border);
      background: var(--bg-panel);
    }

    .at-side-title {
      padding: 0.15rem 0.4rem 0.3rem;
      font-size: 10px;
      font-weight: 600;
      text-transform: uppercase;
      letter-spacing: 0.07em;
      color: var(--text-muted);
    }

    .at-play-selected-artists {
      display: flex;
      align-items: center;
      justify-content: center;
      gap: 0.35rem;
      width: 100%;
      min-height: 30px;
      margin: 0 0 0.35rem;
      padding: 0 0.5rem;
      border: 1px solid var(--accent-line);
      border-radius: var(--radius);
      background: var(--accent-soft);
      color: var(--accent-strong);
      font-size: 11px;
      font-weight: 600;
    }

    .at-play-selected-artists:hover {
      background: var(--bg-active);
    }

    .at-artist-list {
      display: flex;
      flex-direction: column;
      min-height: 0;
    }

    .at-artist {
      display: flex;
      align-items: center;
      gap: 0.45rem;
      width: 100%;
      height: 52px;
      padding: 0 0.35rem;
      border: 0;
      border-radius: var(--radius);
      background: transparent;
      color: var(--text-dim);
      text-align: left;
    }

    .at-artist:hover {
      background: var(--bg-hover);
      color: var(--text);
    }

    .at-artist.on {
      background: var(--accent-soft);
      color: var(--accent-strong);
    }

    .at-artist:focus-visible {
      outline: 2px solid var(--accent);
      outline-offset: -2px;
    }

    .at-artist-cover {
      width: 42px;
      height: 42px;
      flex: none;
      object-fit: cover;
      border-radius: 2px;
      border: 1px solid var(--border);
      background: var(--bg-chrome);
    }

    .at-artist-cover.placeholder {
      display: grid;
      place-items: center;
      color: var(--text-muted);
      font-size: 12px;
    }

    .at-artist-meta {
      display: flex;
      flex-direction: column;
      min-width: 0;
    }

    .at-artist-name {
      font-size: 14px;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .at-artist-count {
      font-size: 12px;
      color: var(--text-muted);
    }
  `,
})
export class ArtistRail {
  /** Right-click: opens the artist actions menu ('*' = all artists). */
  readonly menu = output<{ artist: string; x: number; y: number }>();
  readonly i18n = inject(I18n);

  readonly artists = input.required<RailArtist[]>();
  readonly selected = input('');
  /** Only LocalView enables extended selection; server navigation stays single-select. */
  readonly multiSelect = input(false);
  readonly selectedArtists = input<ReadonlySet<string>>(new Set<string>());
  readonly selectedCount = input(0);
  readonly playSelected = output<void>();
  readonly artistGesture = output<ArtistRailGesture>();
  /**
   * Artwork by artist name, read per row: when the caller passes one (the local
   * library does), this row subscribes to that artist's own signal and a cover
   * arriving repaints one thumbnail. Sources that resolve covers themselves
   * (the server library) leave it empty and keep painting `RailArtist.cover`.
   */
  readonly coverOf = input<NameCoverResolver | null>(null);

  /** Covers resolved by the source before the rows were built. */
  readonly #resolved = computed(() => {
    const map = new Map<string, string>();
    for (const artist of this.artists()) {
      if (artist.cover) {
        map.set(artist.name, artist.cover);
      }
    }
    return map;
  });

  /** Artwork of one rail row. */
  cover(artist: RailArtist): string | null {
    const resolve = this.coverOf();
    return resolve ? resolve(artist.name) : (this.#resolved().get(artist.name) ?? null);
  }

  readonly select = output<string>();

  isSelected(name: string): boolean {
    return this.multiSelect() ? this.selectedArtists().has(name) : this.selected() === name;
  }

  isAllSelected(): boolean {
    return this.multiSelect() ? this.selectedArtists().size === 0 : !this.selected();
  }

  selectAll(event: MouseEvent): void {
    if (!this.multiSelect()) {
      this.select.emit('');
      return;
    }
    this.artistGesture.emit({ name: '', ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey, clear: true });
  }

  selectArtist(event: MouseEvent, name: string): void {
    if (!this.multiSelect()) {
      this.select.emit(name);
      return;
    }
    this.artistGesture.emit({ name, ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey });
  }

  onArtistKeydown(event: KeyboardEvent, name: string): void {
    if (!this.multiSelect()) {
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      this.artistGesture.emit({ name: '', ctrl: false, shift: false, clear: true });
      return;
    }
    if (event.ctrlKey && event.key === ' ') {
      event.preventDefault();
      if (name) {
        this.artistGesture.emit({ name, ctrl: true, shift: false });
      }
      return;
    }
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
      return;
    }
    const rail = (event.currentTarget as HTMLElement).closest('.at-artists');
    const rows = Array.from(rail?.querySelectorAll<HTMLButtonElement>('.at-artist-list > .at-artist[data-artist]') ?? []);
    const current = rows.indexOf(event.currentTarget as HTMLButtonElement);
    const next = event.key === 'Home'
      ? 0
      : event.key === 'End'
        ? rows.length - 1
        : Math.max(0, Math.min(rows.length - 1, current + (event.key === 'ArrowDown' ? 1 : -1)));
    const target = rows[next];
    if (!target) {
      return;
    }
    event.preventDefault();
    target.focus();
    const targetName = target.dataset['artist'] ?? '';
    if (!targetName) {
      this.artistGesture.emit({ name: '', ctrl: false, shift: false, clear: true });
      return;
    }
    this.artistGesture.emit({
      name: targetName,
      ctrl: event.ctrlKey,
      shift: event.shiftKey,
      focusOnly: event.ctrlKey && !event.shiftKey,
    });
  }
}
