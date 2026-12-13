import { Directive, ElementRef, OnInit, inject, input } from '@angular/core';

/**
 * Context menus open at the cursor, which puts them off-screen when the user
 * right-clicks a row near the bottom or right edge (the Album and Tracks sheet
 * is exactly that case). This clamps the already-positioned menu inside the
 * viewport: it flips up when there is no room below and never crosses an edge.
 */
@Directive({
  selector: '[appCtxClamp]',
})
export class CtxClamp implements OnInit {
  readonly anchor = input.required<{ x: number; y: number }>();
  readonly #host = inject(ElementRef<HTMLElement>);

  ngOnInit(): void {
    const el = this.#host.nativeElement as HTMLElement;
    // Two frames: the menu has to be laid out before its size is known.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        const rect = el.getBoundingClientRect();
        if (!rect.width) {
          return;
        }
        const anchor = this.anchor();
        const margin = 8;
        let x = anchor.x;
        let y = anchor.y;
        if (x + rect.width > window.innerWidth - margin) {
          x = Math.max(margin, window.innerWidth - rect.width - margin);
        }
        if (y + rect.height > window.innerHeight - margin) {
          y = Math.max(margin, anchor.y - rect.height - 4);
        }
        el.style.left = `${Math.round(x)}px`;
        el.style.top = `${Math.round(y)}px`;
      }),
    );
  }
}
