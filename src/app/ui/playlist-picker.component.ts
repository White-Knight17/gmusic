import { Component, inject, input, output, signal } from '@angular/core';
import { I18n } from '../i18n/i18n.service';

export interface PickerPlaylist {
  id: string;
  name: string;
}

/**
 * "Add to playlist": pick an existing list or type a new name.
 *
 * Used from the local library's selection bar, so a playlist can be built from
 * the music the user picked instead of only from the current queue.
 */
@Component({
  selector: 'app-playlist-picker',
  template: `
    <div class="backdrop" (click)="cancel.emit()"></div>
    <div class="card" role="dialog" aria-modal="true" [attr.aria-label]="i18n.t('playlists.addTo')">
      <h2>{{ i18n.t('playlists.addTo') }}</h2>
      <p class="message">{{ i18n.t('playlists.addToHint', { count: count() }) }}</p>

      @if (playlists().length) {
        <select
          class="field"
          [value]="choice()"
          (change)="choice.set($any($event.target).value)"
          [attr.aria-label]="i18n.t('playlists.title')">
          <option value="">{{ i18n.t('playlists.new') }}…</option>
          @for (p of playlists(); track p.id) {
            <option [value]="p.id">{{ p.name }}</option>
          }
        </select>
      }

      @if (!choice()) {
        <input
          type="text"
          class="field"
          [value]="name()"
          (input)="name.set($any($event.target).value)"
          (keydown.enter)="submit()"
          (keydown.escape)="cancel.emit()"
          [placeholder]="i18n.t('playlists.namePlaceholder')"
          [attr.aria-label]="i18n.t('playlists.new')" />
      }

      <div class="actions">
        <button type="button" class="ghost" (click)="cancel.emit()">{{ i18n.t('common.cancel') }}</button>
        <button type="button" class="primary" (click)="submit()" [disabled]="!valid()">
          {{ choice() ? i18n.t('common.add') : i18n.t('common.create') }}
        </button>
      </div>
    </div>
  `,
  styles: `
    :host {
      position: fixed;
      inset: 0;
      z-index: 60;
      display: grid;
      place-items: center;
    }

    .backdrop {
      position: absolute;
      inset: 0;
      background: rgb(0 0 0 / 55%);
      animation: fade-in var(--dur-fast) var(--ease);
    }

    .card {
      animation: dialog-in var(--dur-med) var(--ease);
      position: relative;
      width: min(24rem, calc(100vw - 2rem));
      padding: 0.9rem 1rem 0.8rem;
      border: 1px solid var(--border-strong);
      border-radius: var(--radius-lg);
      background: var(--bg-panel);
      box-shadow: var(--shadow);
    }

    h2 {
      margin: 0 0 0.35rem;
      font-size: 0.95rem;
      font-weight: 600;
    }

    .message {
      margin: 0 0 0.6rem;
      font-size: 12.5px;
      color: var(--text-dim);
    }

    .field {
      width: 100%;
      margin-bottom: 0.55rem;
    }

    .actions {
      display: flex;
      justify-content: flex-end;
      gap: 0.4rem;
    }

    .ghost {
      background: transparent;
    }

    .primary {
      border-color: var(--accent-line);
      background: var(--accent-soft);
      color: var(--accent-strong);
    }
  `,
})
export class PlaylistPickerComponent {
  readonly i18n = inject(I18n);

  readonly playlists = input<PickerPlaylist[]>([]);
  readonly count = input(0);

  /** `id` of the chosen playlist, or null when the user is naming a new one. */
  readonly choose = output<string>();
  readonly create = output<string>();
  readonly cancel = output<void>();

  readonly choice = signal('');
  readonly name = signal('');

  valid(): boolean {
    return this.choice() ? true : this.name().trim().length > 0;
  }

  submit(): void {
    if (!this.valid()) {
      return;
    }
    if (this.choice()) {
      this.choose.emit(this.choice());
    } else {
      this.create.emit(this.name().trim());
    }
  }
}
