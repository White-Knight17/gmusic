import { Component, ElementRef, effect, input, output, signal, viewChild } from '@angular/core';

/**
 * Small modal for naming something (create/rename) or confirming a
 * destructive action, instead of `window.prompt`, which the WebView renders as
 * a system dialog with the app's look nowhere in sight.
 */
@Component({
  selector: 'app-prompt-dialog',
  template: `
    <div class="backdrop" (click)="cancel.emit()"></div>
    <div class="card" role="dialog" aria-modal="true" [attr.aria-label]="title()">
      <h2>{{ title() }}</h2>
      @if (message()) {
        <p class="message">{{ message() }}</p>
      }
      @if (mode() === 'text') {
        <input
          #field
          type="text"
          class="field"
          [value]="draft()"
          (input)="draft.set($any($event.target).value)"
          (keydown.enter)="submit()"
          (keydown.escape)="cancel.emit()"
          [attr.aria-label]="title()" />
      }
      <div class="actions">
        <button type="button" class="ghost" (click)="cancel.emit()">
          {{ cancelLabel() }}
        </button>
        <button type="button" [class.danger]="danger()" (click)="submit()" [disabled]="!valid()">
          {{ confirmLabel() }}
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
      margin: 0 0 0.6rem;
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
      margin-bottom: 0.7rem;
    }

    .actions {
      display: flex;
      justify-content: flex-end;
      gap: 0.4rem;
    }

    button.ghost {
      background: transparent;
    }

    button.danger {
      border-color: var(--danger);
      color: var(--danger);
    }
  `,
})
export class PromptDialog {
  readonly mode = input<'text' | 'confirm'>('text');
  readonly title = input.required<string>();
  readonly message = input('');
  readonly value = input('');
  readonly confirmLabel = input('OK');
  readonly cancelLabel = input('Cancel');
  readonly danger = input(false);

  readonly confirm = output<string>();
  readonly cancel = output<void>();

  readonly draft = signal('');

  readonly field = viewChild<ElementRef<HTMLInputElement>>('field');

  constructor() {
    // Seed the draft from the current value and focus the field once, so
    // renaming starts from the existing name instead of an empty box.
    effect(() => {
      this.draft.set(this.value());
      queueMicrotask(() => this.field()?.nativeElement.focus());
    });
  }

  valid(): boolean {
    return this.mode() === 'confirm' || this.draft().trim().length > 0;
  }

  submit(): void {
    if (!this.valid()) {
      return;
    }
    this.confirm.emit(this.mode() === 'confirm' ? '' : this.draft().trim());
  }
}
