import { Injectable, signal } from '@angular/core';

/** Everything the app can trigger from the keyboard. */
export type HotkeyAction =
  | 'playPause'
  | 'next'
  | 'prev'
  | 'volumeUp'
  | 'volumeDown'
  | 'shuffle'
  | 'repeat'
  | 'search'
  | 'filter'
  | 'assistant'
  | 'prefs'
  | 'bookmark'
  | 'help'
  | 'quit'
  | 'newTab'
  | 'closeTab'
  | 'selectAll'
  | 'editTags'
  | 'rate1'
  | 'rate2'
  | 'rate3'
  | 'rate4'
  | 'rate5';

export const HOTKEY_ACTIONS: HotkeyAction[] = [
  'playPause',
  'next',
  'prev',
  'volumeUp',
  'volumeDown',
  'shuffle',
  'repeat',
  'search',
  'filter',
  'assistant',
  'prefs',
  'bookmark',
  'help',
  'quit',
  'newTab',
  'closeTab',
  'selectAll',
  'editTags',
  'rate1',
  'rate2',
  'rate3',
  'rate4',
  'rate5',
];

/**
 * MusicBee-style defaults. An action can hold several combinations (the app
 * has always accepted both arrows and j/k for next/prev).
 */
export const DEFAULT_HOTKEYS: Record<HotkeyAction, string[]> = {
  playPause: ['Space', 'Ctrl+P'],
  next: ['ArrowRight', 'J'],
  prev: ['ArrowLeft', 'K'],
  volumeUp: ['=', '+'],
  volumeDown: ['-'],
  shuffle: ['S'],
  repeat: ['R'],
  search: ['/'],
  filter: ['F'],
  assistant: ['Alt+J'],
  prefs: ['Ctrl+O'],
  bookmark: ['Ctrl+B'],
  help: ['?'],
  quit: ['Ctrl+Q'],
  newTab: ['Ctrl+T'],
  closeTab: ['Ctrl+W'],
  selectAll: ['Ctrl+A'],
  editTags: ['Alt+Enter'],
  rate1: ['Alt+1'],
  rate2: ['Alt+2'],
  rate3: ['Alt+3'],
  rate4: ['Alt+4'],
  rate5: ['Alt+5'],
};

const STORAGE_KEY = 'gm.hotkeys';

/** Pretty names for the UI only: the stored combo uses `event.key` names. */
const DISPLAY: Record<string, string> = {
  ArrowLeft: '←',
  ArrowRight: '→',
  ArrowUp: '↑',
  ArrowDown: '↓',
  Escape: 'Esc',
};

/**
 * Combination string for a keydown, e.g. `Ctrl+Shift+K`, `Space`, `?`.
 *
 * Rules that keep it unambiguous:
 * - letters are upper-cased (`KeyS` arrives as `s`, the combo is `S`);
 * - `Shift` is dropped for bare letters and for symbols that already need it
 *   (`?`, `+`), because `event.key` already encodes the shift;
 * - `Shift` is kept when another modifier is present (`Ctrl+Shift+K` is not
 *   `Ctrl+K`).
 */
export function comboFromEvent(event: {
  key: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}): string | null {
  const key = event.key;
  if (['Control', 'Alt', 'Shift', 'Meta'].includes(key)) {
    return null;
  }
  const ctrl = event.ctrlKey || event.metaKey;
  const base = key === ' ' ? 'Space' : key.length === 1 ? key.toUpperCase() : key;
  const letter = /^[A-Z]$/.test(base);
  const symbol = base.length === 1 && !/[A-Z0-9]/.test(base);
  const shiftMatters = event.shiftKey && !symbol && !(letter && !ctrl && !event.altKey);

  const parts: string[] = [];
  if (ctrl) {
    parts.push('Ctrl');
  }
  if (event.altKey) {
    parts.push('Alt');
  }
  if (shiftMatters) {
    parts.push('Shift');
  }
  parts.push(base);
  return parts.join('+');
}

/** Combination ready to display (`Ctrl+ArrowRight` → `Ctrl+→`). */
export function displayCombo(combo: string): string {
  return combo
    .split('+')
    .map((part) => DISPLAY[part] ?? part)
    .join('+');
}

/** True when the event matches a stored combination. */
export function matchesCombo(
  combo: string,
  event: { key: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean },
): boolean {
  return comboFromEvent(event) === combo;
}

function loadBindings(): Record<HotkeyAction, string[]> {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}') as Partial<
      Record<HotkeyAction, string[]>
    >;
    const bindings = { ...DEFAULT_HOTKEYS };
    for (const action of HOTKEY_ACTIONS) {
      const value = raw[action];
      if (Array.isArray(value) && value.every((item) => typeof item === 'string')) {
        bindings[action] = value;
      }
    }
    return bindings;
  } catch {
    return { ...DEFAULT_HOTKEYS };
  }
}

/** Keyboard bindings, editable from Preferences → Hotkeys. */
@Injectable({ providedIn: 'root' })
export class Hotkeys {
  readonly bindings = signal<Record<HotkeyAction, string[]>>(loadBindings());

  /** Action waiting for a key press (the global handler stays quiet). */
  readonly capturing = signal<HotkeyAction | null>(null);

  startCapture(action: HotkeyAction): void {
    this.capturing.set(action);
  }

  cancelCapture(): void {
    this.capturing.set(null);
  }

  /** Store the captured combination and leave capture mode. */
  finishCapture(combo: string): void {
    const action = this.capturing();
    if (!action) {
      return;
    }
    this.rebind(action, combo);
    this.capturing.set(null);
  }

  /** Replace an action's combinations with the captured one. */
  rebind(action: HotkeyAction, combo: string): void {
    this.#commit({ ...this.bindings(), [action]: [combo] });
  }

  /** Restore one action (or everything when no action is given). */
  reset(action?: HotkeyAction): void {
    this.#commit(
      action
        ? { ...this.bindings(), [action]: [...DEFAULT_HOTKEYS[action]] }
        : { ...DEFAULT_HOTKEYS },
    );
  }

  isDefault(action: HotkeyAction): boolean {
    const current = this.bindings()[action] ?? [];
    const defaults = DEFAULT_HOTKEYS[action];
    return current.length === defaults.length && current.every((c, i) => c === defaults[i]);
  }

  /** Action triggered by this keydown, if any. */
  actionFor(event: {
    key: string;
    ctrlKey: boolean;
    altKey: boolean;
    shiftKey: boolean;
    metaKey: boolean;
  }): HotkeyAction | null {
    const combo = comboFromEvent(event);
    if (!combo) {
      return null;
    }
    const bindings = this.bindings();
    for (const action of HOTKEY_ACTIONS) {
      if ((bindings[action] ?? []).includes(combo)) {
        return action;
      }
    }
    return null;
  }

  label(action: HotkeyAction): string {
    return (this.bindings()[action] ?? []).map(displayCombo).join(' · ');
  }

  #commit(next: Record<HotkeyAction, string[]>): void {
    this.bindings.set(next);
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  }
}
