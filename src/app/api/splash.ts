import { Injectable, signal } from '@angular/core';

/** Minimum time the boot overlay stays on screen, from module load (S2). */
export const SPLASH_MIN_MS = 400;

/** Safety ceiling: a hung backend never traps the user behind the overlay. */
export const SPLASH_CEILING_MS = 4000;

/** Id of the overlay `index.html` paints before Angular exists. */
export const SPLASH_ID = 'gm-splash';

/**
 * When this bundle started running. The overlay is already painted (it is
 * inline HTML), so its clock starts here and not when a service is created:
 * the module load *is* the moment it appeared.
 */
const LOADED_AT = Date.now();

/** Take the overlay off screen, once. Safe when it is already gone. */
export function hideSplash(): void {
  const overlay = document.getElementById(SPLASH_ID);
  if (overlay) {
    // `display: none`, not opacity: a hidden overlay must not take clicks.
    overlay.style.display = 'none';
  }
}

/**
 * The boot overlay's controller (S2): the shell answers when the library
 * startup resolved, a wall clock guards both ends.
 *
 * Two rules, no percentages and no invented progress:
 * - a **floor** of `SPLASH_MIN_MS`, so an instant boot does not flash;
 * - a **ceiling** of `SPLASH_CEILING_MS`, so a hang does not hold the user.
 *
 * Hiding happens once; every later `ready()` is a no-op.
 */
@Injectable({ providedIn: 'root' })
export class Splash {
  /** True once the overlay is off screen. */
  readonly done = signal(false);

  /** How long the overlay had already been up when this service was created. */
  #shown = Math.max(0, Date.now() - LOADED_AT);
  #ready = false;
  #minimumElapsed = false;
  #hidden = false;
  #timers: ReturnType<typeof setTimeout>[] = [];

  constructor() {
    this.#timers.push(
      setTimeout(
        () => {
          this.#minimumElapsed = true;
          this.#hideIfReady();
        },
        Math.max(0, SPLASH_MIN_MS - this.#shown),
      ),
      setTimeout(() => this.#hide(), Math.max(0, SPLASH_CEILING_MS - this.#shown)),
    );
  }

  /** The startup path resolved: hide now, or as soon as the floor allows. */
  ready(): void {
    if (this.#hidden || this.#ready) {
      return;
    }
    this.#ready = true;
    this.#hideIfReady();
  }

  #hideIfReady(): void {
    if (this.#ready && this.#minimumElapsed) {
      this.#hide();
    }
  }

  #hide(): void {
    if (this.#hidden) {
      return;
    }
    this.#hidden = true;
    for (const timer of this.#timers) {
      clearTimeout(timer);
    }
    this.#timers = [];
    hideSplash();
    this.done.set(true);
  }
}
