import {
  ChangeDetectionStrategy,
  Component,
  ElementRef,
  effect,
  inject,
  input,
  viewChild,
} from '@angular/core';
import { COLUMN_PITCH, columnCount, playedColumns, resamplePeaks } from './waveform';

/**
 * The record's shape, painted under the transport's progress (S6).
 *
 * Purely presentational on purpose: it is `aria-hidden` and `pointer-events:
 * none`, so the element that owns the gesture — the `.seekbar` with its
 * `role="slider"`, arrow keys and claims — keeps them untouched. Nothing here
 * decides a position; it only draws the one it is given.
 *
 * When the engine has no envelope for the track (a stream, a format nothing
 * decodes, an IPC that answered nothing) the strip falls back to the plain
 * solid bar this replaced: an invented waveform would be worse than none.
 */
@Component({
  selector: 'app-waveform',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: '<canvas #canvas aria-hidden="true"></canvas>',
  styles: `
    :host {
      position: absolute;
      inset: 0;
      display: block;
      pointer-events: none;
    }

    canvas {
      display: block;
      width: 100%;
      height: 100%;
    }
  `,
})
export class WaveformComponent {
  /** Peak amplitude per bucket, `0..=1`, normalized by the engine. */
  readonly peaks = input<readonly number[]>([]);
  /** How much of the track is behind the playhead, `0..1`. */
  readonly progress = input(0);

  // Angular does not accept an ES-private field for a query, so this one is
  // `private` only by convention: nothing outside this component reads it.
  readonly canvas = viewChild<ElementRef<HTMLCanvasElement>>('canvas');
  readonly #host = inject(ElementRef<HTMLElement>);

  #width = 0;
  #height = 0;
  #dpr = 1;
  /** What the last paint drew, so a tick that moves nothing costs nothing. */
  #paintedPeaks: readonly number[] = [];
  #paintedColumns = -1;

  constructor() {
    // The strip follows its own box: the platters are in a two-column grid, so
    // the widths differ per deck and change with the window.
    effect((onCleanup) => {
      const canvas = this.canvas()?.nativeElement;
      if (!canvas) {
        return;
      }
      const observer = new ResizeObserver((entries) => {
        const box = entries[0]?.contentRect;
        if (!box || box.width < 1 || box.height < 1) {
          return;
        }
        this.#width = box.width;
        this.#height = box.height;
        this.#dpr = Math.max(1, Math.min(2, window.devicePixelRatio || 1));
        canvas.width = Math.round(box.width * this.#dpr);
        canvas.height = Math.round(box.height * this.#dpr);
        this.#paintedColumns = -1;
        this.#paint();
      });
      observer.observe(this.#host.nativeElement);
      onCleanup(() => observer.disconnect());
    });

    effect(() => {
      // Both inputs are read here so a change in either repaints.
      this.peaks();
      this.progress();
      this.#paint();
    });
  }

  #paint(): void {
    const canvas = this.canvas()?.nativeElement;
    if (!canvas || this.#width < 1 || this.#height < 1) {
      return;
    }
    const columns = columnCount(this.#width);
    const peaks = this.peaks();
    const progress = this.progress();
    const played = playedColumns(progress, columns);
    // A quarter of the strip changing is what a repaint is for; the position
    // ticks four times a second and most of them fall inside the same column.
    if (this.#paintedColumns === played && this.#paintedPeaks === peaks) {
      return;
    }
    // jsdom (unit tests) and a webview that refused a context both land here:
    // drawing nothing is the correct behaviour, throwing is not.
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      return;
    }
    this.#paintedColumns = played;
    this.#paintedPeaks = peaks;

    const { accent, muted } = this.#colors();
    const width = this.#width;
    const height = this.#height;
    ctx.setTransform(this.#dpr, 0, 0, this.#dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    if (peaks.length === 0) {
      // No envelope: the plain bar, exactly the one the old `.fill` was.
      ctx.fillStyle = accent;
      ctx.fillRect(0, 0, Math.min(width, Math.max(0, progress) * width), height);
      return;
    }

    const bars = resamplePeaks(peaks, columns);
    const middle = height / 2;
    for (let column = 0; column < columns; column += 1) {
      const barHeight = Math.max(1, Math.round(bars[column] * (height - 2)));
      ctx.fillStyle = column < played ? accent : muted;
      ctx.fillRect(column * COLUMN_PITCH, Math.round(middle - barHeight / 2), 1, barHeight);
    }
  }

  /** The two colours the strip paints with, read from the theme tokens. */
  #colors(): { accent: string; muted: string } {
    const host = this.#host.nativeElement;
    const style = getComputedStyle(host);
    const fallback = style.color || '#8a8a8a';
    return {
      accent: style.getPropertyValue('--accent').trim() || fallback,
      muted: style.getPropertyValue('--text-muted').trim() || fallback,
    };
  }
}
