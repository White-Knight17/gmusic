import { Component, ElementRef, HostListener, effect, inject, viewChild } from '@angular/core';
import { CdRip, DiscTrack, RipFormat } from '../../api/cdrip';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { UiState } from '../../ui/ui-state';
import { formatMs } from '../../ui/format';

/** The three formats the backend encodes, in the order the picker shows them. */
const FORMATS: { value: RipFormat; label: string }[] = [
  { value: 'flac', label: 'FLAC' },
  { value: 'mp3', label: 'MP3' },
  { value: 'wav', label: 'WAV' },
];

/**
 * The CD rip panel (`odd/tasks/cd-rip.md`, S2 - T6): the inserted disc, its
 * MusicBrainz releases, the tracks to rip, the format and the destination
 * folder, with the run's progress and its cancel.
 *
 * It is a shell panel, not a view: the drive is a device, not a section of the
 * library, so it opens over what the user was doing and closes back to it. The
 * dialog contract is the app's own (backdrop and Escape close it, `dialog-in`
 * for the motion, which `prefers-reduced-motion` already turns off).
 *
 * Two things it never does: it never invents metadata (a pressing MusicBrainz
 * does not know offers no track to tick, and says so), and it never hides the
 * backend's wording — `CD_PARANOIA_MISSING`/`FFMPEG_MISSING` are shown exactly
 * as they arrived, because the cause is named there.
 */
@Component({
  selector: 'app-rip-panel',
  imports: [Icon],
  templateUrl: './rip-panel.component.html',
  styleUrl: './rip-panel.component.scss',
})
export class RipPanel {
  readonly i18n = inject(I18n);
  readonly rip = inject(CdRip);
  readonly formats = FORMATS;
  readonly #ui = inject(UiState);

  /** The first thing focus lands on when the panel opens. */
  readonly first = viewChild<ElementRef<HTMLElement>>('first');

  constructor() {
    effect((onCleanup) => {
      if (!this.rip.open()) {
        return;
      }
      // While it is on screen it is a modal: Escape closes it here instead of
      // navigating (the shell's own handler steps aside).
      this.#ui.pushModal();
      onCleanup(() => this.#ui.popModal());
      setTimeout(() => this.first()?.nativeElement.focus(), 0);
    });
  }

  /** Escape closes the panel. A running rip keeps running (the backend owns
   * it), and reopening the panel shows it where it is. */
  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.rip.open()) {
      this.rip.close();
    }
  }

  close(): void {
    this.rip.close();
  }

  /** The checkbox of one track (S2: pista por pista). */
  toggle(number: number): void {
    this.rip.toggleTrack(number);
  }

  setFormat(value: string): void {
    this.rip.format.set((value as RipFormat) ?? 'flac');
  }

  pickRelease(index: number): void {
    this.rip.pickRelease(Number(index));
  }

  async pickFolder(): Promise<void> {
    await this.rip.pickFolder();
  }

  async start(): Promise<void> {
    await this.rip.start();
  }

  async cancel(): Promise<void> {
    await this.rip.cancel();
  }

  async rescan(): Promise<void> {
    await this.rip.scan();
  }

  /** A track's length, or nothing when the release does not carry it. */
  duration(track: DiscTrack): string {
    return track.length_ms ? formatMs(track.length_ms) : '';
  }

  /** A bar's painted share, as the `scaleX` the stylesheet transforms. */
  fill(fraction: number | null): string {
    const share = fraction === null ? 0 : Math.min(1, Math.max(0, fraction));
    return `scaleX(${share.toFixed(4)})`;
  }

  /** The whole disc's share, in the same shape as `fill`. */
  totalFill(): string {
    return this.fill(this.rip.totalFraction());
  }
}
