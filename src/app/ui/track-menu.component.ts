import { Component, inject, input, output, signal } from '@angular/core';
import type { LocalTrack } from '../api/local';
import { I18n } from '../i18n/i18n.service';
import { CtxClamp } from './ctx-clamp';
import { Icon } from './icon.component';
import type { IconName } from './icon.component';

export interface TrackMenuTarget {
  x: number;
  y: number;
  track: LocalTrack;
}

/** One extra action a view adds to the shared row menu (the Inbox's own). */
export interface TrackMenuExtra {
  id: string;
  label: string;
  icon?: IconName;
}

/**
 * The one row menu: a header that says what it acts on, the three primary
 * actions, the rating as direct manipulation, then what belongs to the file
 * and to finding it again. The view owns the actions (it knows the queue and
 * the selection); this component only presents them.
 */
@Component({
  selector: 'app-track-menu',
  imports: [CtxClamp, Icon],
  template: `
    <div
      class="ctx-menu track-menu"
      role="menu"
      appCtxClamp
      [anchor]="target()"
      [style.left.px]="target().x"
      [style.top.px]="target().y"
      (click)="$event.stopPropagation()"
    >
      <header class="tm-head">
        <span class="tm-title">{{ target().track.title }}</span>
        <span class="tm-sub">
          {{ target().track.artist || '—' }}@if (target().track.album) { · {{ target().track.album }} }
        </span>
      </header>

      <div class="tm-sep"></div>

      @if (hasSelection()) {
        <button type="button" role="menuitem" (click)="playSelection.emit()">
          <app-icon name="play" [size]="12" [fill]="true" /> {{ i18n.t('local.playSelection') }}
        </button>
      }
      <button type="button" role="menuitem" (click)="play.emit()">
        <app-icon name="play" [size]="12" [fill]="true" /> {{ i18n.t('local.play') }}
        <kbd>Enter</kbd>
      </button>
      <button type="button" role="menuitem" (click)="playNext.emit()">
        <app-icon name="skip-forward" [size]="12" /> {{ i18n.t('local.playNext') }}
      </button>
      <button type="button" role="menuitem" (click)="enqueue.emit()">
        <app-icon name="plus" [size]="12" /> {{ i18n.t('local.enqueue') }}
      </button>

      @if (canFavorite()) {
        <div class="tm-sep"></div>
        <button type="button" role="menuitem" (click)="favorite.emit()">
          <app-icon name="heart" [size]="12" [fill]="anyFavorited()" />
          {{ anyFavorited() ? i18n.t('favorites.remove_selected') : i18n.t('favorites.add') }}
        </button>
      }

      @if (canRate()) {
        <div class="tm-sep"></div>

        <div class="tm-rate" role="group" [attr.aria-label]="i18n.t('rating.title')">
          <span class="tm-rate-title">{{ i18n.t('rating.title') }}</span>
          <div class="tm-stars">
            @for (star of stars; track star) {
              <button
                type="button"
                class="tm-star"
                [class.on]="rating() >= star"
                (click)="rate.emit(star)"
                [attr.title]="i18n.t('rating.set', { stars: star })"
                [attr.aria-label]="i18n.t('rating.set', { stars: star })"
              ><app-icon name="star" [size]="13" [fill]="rating() >= star" /></button>
            }
            <button
              type="button"
              class="tm-rate-clear"
              (click)="rate.emit(0)"
              [attr.title]="i18n.t('rating.clear')"
              [attr.aria-label]="i18n.t('rating.clear')"
            ><app-icon name="x" [size]="11" /></button>
          </div>
        </div>

        <div class="tm-sep"></div>
      }

      <button type="button" role="menuitem" (click)="addToPlaylist.emit()">
        <app-icon name="list" [size]="12" /> {{ i18n.t('playlists.addTo') }}…
      </button>
      @if (canEdit()) {
        <button type="button" role="menuitem" (click)="edit.emit()">
          <app-icon name="pencil" [size]="12" /> {{ i18n.t('local.editTags') }}
        </button>
      }
      @if (canReveal()) {
        <button type="button" role="menuitem" (click)="reveal.emit()">
          <app-icon name="folder" [size]="12" /> {{ i18n.t('local.reveal') }}
        </button>
      }

      @if (extras().length) {
        <div class="tm-sep"></div>
        @for (extra of extras(); track extra.id) {
          <button type="button" role="menuitem" [attr.data-extra]="extra.id" (click)="extraAction.emit(extra.id)">
            @if (extra.icon) {
              <app-icon [name]="extra.icon" [size]="12" />
            }
            {{ extra.label }}
          </button>
        }
      }

      <div class="tm-sep"></div>

      <div class="tm-sub-wrap">
        <button type="button" role="menuitem" aria-haspopup="menu" [attr.aria-expanded]="submenu() === 'search'"
          (click)="submenu.set(submenu() === 'search' ? null : 'search')">
          <app-icon name="search" [size]="12" /> {{ i18n.t('menu.search') }}
          <span class="tm-caret">›</span>
        </button>
        @if (submenu() === 'search') {
          <div class="tm-submenu" role="menu">
            <button type="button" role="menuitem" (click)="search.emit('artist')">{{ i18n.t('menu.searchArtist') }}</button>
            <button type="button" role="menuitem" (click)="search.emit('album')">{{ i18n.t('menu.searchAlbum') }}</button>
          </div>
        }
      </div>
    </div>
  `,
  styles: `
    .track-menu {
      min-width: 15rem;
    }

    .tm-head {
      display: flex;
      flex-direction: column;
      gap: 1px;
      padding: 0.35rem 0.6rem 0.4rem;
    }

    .tm-title {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
      font-weight: 600;
      color: var(--text);
    }

    .tm-sub {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
      font-size: var(--fs-small);
      color: var(--text-muted);
    }

    .tm-sep {
      height: 1px;
      margin: 0.25rem 0.4rem;
      background: var(--border);
    }

    kbd {
      margin-left: auto;
      font: inherit;
      font-size: 10.5px;
      color: var(--text-muted);
    }

    .tm-rate {
      display: flex;
      flex-direction: column;
      gap: 1px;
      padding: 0.15rem 0.6rem 0.2rem;
    }

    .tm-rate-title {
      font-size: var(--fs-small);
      color: var(--text-muted);
    }

    .tm-stars {
      display: flex;
      align-items: center;
      gap: 2px;
    }

    .tm-star {
      width: 24px;
      height: 24px;
      padding: 0;
      border: 0;
      background: transparent;
      color: var(--border-strong);
      font-size: 15px;
      line-height: 1;
    }

    .tm-star:hover,
    .tm-star.on {
      color: var(--accent);
    }

    /* 0 clears: the value the five stars cannot express. */
    .tm-rate-clear {
      width: 22px;
      height: 22px;
      margin-left: 4px;
      padding: 0;
      border: 0;
      border-radius: var(--radius);
      background: transparent;
      color: var(--text-muted);
    }

    .tm-rate-clear:hover {
      color: var(--accent);
      background: var(--bg-hover);
    }

    .tm-sub-wrap {
      position: relative;
    }

    .tm-caret {
      margin-left: auto;
      color: var(--text-muted);
    }

    .tm-submenu {
      position: absolute;
      top: 0;
      left: calc(100% - 4px);
      min-width: 12rem;
      display: flex;
      flex-direction: column;
      padding: 0.25rem;
      border: 1px solid var(--border-strong);
      border-radius: var(--radius-lg);
      background: var(--bg-panel);
      box-shadow: 0 8px 24px rgb(0 0 0 / 55%);
    }
  `,
})
export class TrackMenu {
  readonly i18n = inject(I18n);
  readonly target = input.required<TrackMenuTarget>();
  readonly rating = input(0);
  /**
   * Rating is opt-in: only the view that owns the ratings map (the local
   * library) passes it. The Inbox and the server rows share this menu and must
   * not show a control that would write nothing.
   */
  readonly canRate = input(false);
  readonly hasSelection = input(false);
  readonly canEdit = input(true);
  readonly canReveal = input(true);
  /**
   * The ♥ entry is opt-in like the rating: only a view that binds the action
   * (and owns the selection it applies to) shows it, so no host renders an
   * entry that would write nothing.
   */
  readonly canFavorite = input(false);
  /**
   * Whether any path of the action's scope is already a favourite. The view
   * answers it from the shared `LocalFavoritesApi` cache — the scope is the
   * selection or the clicked row, and only the view knows which; this
   * component only picks the label with it.
   */
  readonly anyFavorited = input(false);
  /**
   * Actions owned by the view, rendered after the file actions (Inbox: mark
   * processed, restore; local library: MusicBee's `Send To:`). They stay out
   * of the component's own knowledge: it only shows the labels it is given.
   */
  readonly extras = input<TrackMenuExtra[]>([]);

  readonly play = output<void>();
  readonly playSelection = output<void>();
  readonly playNext = output<void>();
  readonly enqueue = output<void>();
  readonly addToPlaylist = output<void>();
  readonly edit = output<void>();
  readonly reveal = output<void>();
  /**
   * Mark or unmark the whole scope with one explicit value (never a per-row
   * flip, so a mixed selection converges instead of splitting); the view
   * applies it to every selected path, as it does for the rating.
   */
  readonly favorite = output<void>();
  readonly search = output<'artist' | 'album'>();
  readonly rate = output<number>();
  readonly extraAction = output<string>();

  readonly submenu = signal<'search' | null>(null);
  readonly stars = [1, 2, 3, 4, 5];
}
