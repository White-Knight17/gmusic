import { Component, input, output } from '@angular/core';
import { FilterBox } from './filter-box.component';

/**
 * The toolbar both libraries share: title, instant filter and then whatever
 * actions the view needs (layout switch, panel menu, folder picker…).
 *
 * The layout used to be copied in `local-view` and `library-view` with two
 * different class names (`.head` / `.bar`) and two copies of the same rules.
 * Content is projected so each library keeps its own controls without cloning
 * the bar itself.
 */
@Component({
  selector: 'app-collection-header',
  imports: [FilterBox],
  template: `
    <header class="head">
      <h1>{{ title() }}</h1>
      <div class="head-actions">
        <app-filter-box
          [value]="filter()"
          [placeholder]="placeholder()"
          (changed)="filterChange.emit($event)"
          (clear)="clear.emit()" />
        <ng-content />
      </div>
    </header>
  `,
  styles: `
    /* The panel band is a flex item of the view column: without this it
       shrinks below its own toolbar when the space is tight (narrow window,
       tall content), the head overflows and the title slides under the tab
       bar. The band must never give up height; the list below scrolls. */
    :host {
      display: block;
      flex: none;
    }

    /* Dense MusicBee-style toolbar above the panel. */
    .head {
      display: flex;
      align-items: center;
      gap: 0.4rem;
      flex-wrap: wrap;
      min-height: var(--toolbar-h);
      padding: 0.2rem 0.6rem;
      border-bottom: 1px solid var(--border);
      background: linear-gradient(180deg, var(--bg-chrome-hi), var(--bg-chrome));
    }

    h1 {
      margin: 0;
      padding-right: 0.4rem;
      border-right: 1px solid var(--border);
      font-size: var(--fs-small);
      font-weight: 600;
      text-transform: uppercase;
      letter-spacing: 0.07em;
      color: var(--text-dim);
    }

    .head-actions {
      display: flex;
      align-items: center;
      gap: 0.3rem;
      flex: 1;
      min-width: 0;
    }
  `,
})
export class CollectionHeader {
  readonly title = input.required<string>();
  readonly filter = input('');
  readonly placeholder = input('');

  readonly filterChange = output<string>();
  readonly clear = output<void>();
}
