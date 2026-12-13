import { Component, input, output } from '@angular/core';
import { Icon } from '../icon.component';

/**
 * The filter input used by both libraries.
 *
 * Same look and same "filter as you type" behaviour everywhere; the placeholders
 * teach the field prefixes (`artist:`, `album:`, `genre:`…) so the language does
 * not change between the local library and the server one.
 */
@Component({
  selector: 'app-filter-box',
  imports: [Icon],
  template: `
    <input
      type="search"
      class="filter"
      [placeholder]="placeholder()"
      [value]="value()"
      (input)="changed.emit($any($event.target).value)"
      [attr.aria-label]="placeholder()"
      autocomplete="off"
      spellcheck="false"
    />
    @if (value()) {
      <button type="button" class="clear" (click)="clear.emit()" aria-label="Clear filter">
        <app-icon name="x" [size]="12" />
      </button>
    }
  `,
  styles: `
    :host {
      position: relative;
      display: flex;
      flex: 1 1 12rem;
      min-width: 6rem;
      max-width: 32rem;
    }

    .filter {
      width: 100%;
      padding-right: 1.6rem;
    }

    .clear {
      position: absolute;
      right: 0.2rem;
      top: 50%;
      transform: translateY(-50%);
      width: 1.2rem;
      height: 1.2rem;
      padding: 0;
      display: grid;
      place-items: center;
      border: 0;
      border-radius: var(--radius);
      background: transparent;
      color: var(--text-muted);
    }

    .clear:hover {
      background: var(--bg-hover);
      color: var(--text);
    }
  `,
})
export class FilterBox {
  readonly value = input('');
  readonly placeholder = input('');
  readonly changed = output<string>();
  readonly clear = output<void>();
}
