import {
  Component,
  ElementRef,
  HostListener,
  effect,
  inject,
  viewChild,
} from '@angular/core';
import { WhatsNew } from '../../api/whats-new';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { UiState } from '../../ui/ui-state';

/**
 * The "what's new" popup (`odd/tasks/whats-new.md`, S1-S5): the changelog
 * section of the running version, rendered as headings and lists — plain text
 * only, never `innerHTML` (S4).
 *
 * It follows the app's dialog contract (S5): the backdrop and Escape close it,
 * the acknowledgement button holds the focus when it opens, and the animation
 * is the shared `dialog-in`, which the reduced-motion override already turns
 * off.
 *
 * The footer's only action is the acknowledgement: the notes explain the
 * release and never link to the project's instance
 * (`odd/tasks/no-forgejo-visits.md`).
 */
@Component({
  selector: 'app-whats-new-dialog',
  imports: [Icon],
  templateUrl: './whats-new-dialog.component.html',
  styleUrl: './whats-new-dialog.component.scss',
})
export class WhatsNewDialog {
  readonly i18n = inject(I18n);
  readonly notes = inject(WhatsNew);
  readonly #ui = inject(UiState);

  /** The acknowledgement button: the first thing focus lands on. */
  readonly acknowledge = viewChild<ElementRef<HTMLButtonElement>>('acknowledge');

  constructor() {
    effect((onCleanup) => {
      if (!this.notes.open()) {
        return;
      }
      // While it is on screen it is a modal: Escape cancels it here instead of
      // navigating (the shell's own handler steps aside).
      this.#ui.pushModal();
      onCleanup(() => this.#ui.popModal());
      // Focus lands on "Entendido" once the dialog exists (S5).
      setTimeout(() => this.acknowledge()?.nativeElement.focus(), 0);
    });
  }

  /**
   * Escape closes the popup. It never marks the version as seen: only an
   * acknowledgement does (S2), so a hasty Escape sees the notes again next
   * launch instead of losing them silently.
   */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.notes.open()) {
      this.notes.close();
    }
  }

  /** S2: acknowledge this version and close, once and for all. */
  done(): void {
    this.notes.markSeen();
    this.notes.close();
  }
}
