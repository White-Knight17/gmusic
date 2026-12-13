import { Injectable } from '@angular/core';

/**
 * Per-tab memory for the pieces of a panel that should survive switching tabs:
 * the search filter and the list scroll position. Navigation history lives in
 * AppComponent; this is the rest.
 *
 * Tabs are keyed by view identity: `local` for the flat library, `view:<name>`
 * for a saved view opened as its own tab. The same component serves both, so a
 * saved view keeping its own filter is what makes the two feel independent.
 */
@Injectable({ providedIn: 'root' })
export class TabState {
  readonly #filters = new Map<string, string>();
  readonly #scrolls = new Map<string, number>();
  #loaded = false;

  #load(): void {
    if (this.#loaded) {
      return;
    }
    this.#loaded = true;
    try {
      const saved = JSON.parse(
        localStorage.getItem('gm.tabFilters') ?? 'null',
      ) as Record<string, string> | null;
      if (saved) {
        for (const [tab, value] of Object.entries(saved)) {
          this.#filters.set(tab, value);
        }
      } else {
        // One-time migration from the single global filter key.
        const legacy = localStorage.getItem('gm.filter');
        if (legacy) {
          this.#filters.set('local', legacy);
        }
      }
    } catch {
      // Corrupt state is not worth blocking the panel over.
    }
  }

  filterFor(tab: string): string {
    this.#load();
    return this.#filters.get(tab) ?? '';
  }

  setFilter(tab: string, value: string): void {
    this.#load();
    if (value) {
      this.#filters.set(tab, value);
    } else {
      this.#filters.delete(tab);
    }
    try {
      localStorage.setItem('gm.tabFilters', JSON.stringify(Object.fromEntries(this.#filters)));
    } catch {
      // Quota errors here must not break typing in the filter box.
    }
  }

  scrollFor(tab: string): number {
    return this.#scrolls.get(tab) ?? 0;
  }

  setScroll(tab: string, value: number): void {
    if (value > 0) {
      this.#scrolls.set(tab, value);
    }
  }
}
