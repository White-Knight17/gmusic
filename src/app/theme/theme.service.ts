import { Injectable, signal } from '@angular/core';

export type ThemeId =
  | 'night'
  | 'gruvbox-dark'
  | 'gruvbox-light'
  | 'tokyonight'
  | 'nord'
  | 'famicon-jp'
  | 'famicon-eu'
  | 'c64'
  | 'neogeo'
  | 'forest'
  | 'midnight'
  | 'kanagawa'
  | 'retro'
  | 'cyberpunk'
  | 'miami-vice'
  | 'minimal'
  | 'blade-runner'
  | 'dark-chocolate'
  | 'aloewood'
  | 'milk-tea'
  | 'sakura'
  | 'black-sakura'
  | 'moonscape'
  | 'azure-sky'
  | 'sun-drenched'
  | 'vanilla-cream'
  | 'kiwi-colada';

export interface ThemeOption {
  id: ThemeId;
  label: string;
  light: boolean;
}

const STORAGE_KEY = 'gm.theme';

export const THEMES: ThemeOption[] = [
  { id: 'night', label: 'Night', light: false },
  { id: 'gruvbox-dark', label: 'Gruvbox Dark', light: false },
  { id: 'gruvbox-light', label: 'Gruvbox Light', light: true },
  { id: 'tokyonight', label: 'Tokyo Night', light: false },
  { id: 'nord', label: 'Nord', light: false },
  // Classic consoles
  { id: 'famicon-jp', label: 'Famicom JP', light: true },
  { id: 'famicon-eu', label: 'Famicom EU', light: true },
  { id: 'c64', label: 'Commodore 64', light: false },
  { id: 'neogeo', label: 'Neo Geo MVS', light: false },
  // Linux moods
  { id: 'forest', label: 'Forest', light: false },
  { id: 'midnight', label: 'Midnight', light: false },
  { id: 'kanagawa', label: 'Kanagawa', light: false },
  { id: 'retro', label: 'Retro', light: false },
  { id: 'cyberpunk', label: 'Cyberpunk', light: false },
  { id: 'miami-vice', label: 'Miami Vice', light: false },
  { id: 'minimal', label: 'Minimal', light: false },
  { id: 'blade-runner', label: 'Blade Runner', light: false },
  // Café & sakura
  { id: 'dark-chocolate', label: 'Dark Chocolate', light: false },
  { id: 'aloewood', label: 'Aloewood', light: false },
  { id: 'milk-tea', label: 'Milk Tea', light: true },
  { id: 'sakura', label: 'Sakura', light: true },
  // Winter blossom (the user's dark-facade swatches)
  { id: 'black-sakura', label: 'Black Sakura', light: false },
  { id: 'moonscape', label: 'Moonscape', light: false },
  // Temple sky (the user's blues)
  { id: 'azure-sky', label: 'Azure Sky', light: true },
  { id: 'sun-drenched', label: 'Sun Drenched', light: true },
  // Dessert bar (the user's cake-board swatches)
  { id: 'vanilla-cream', label: 'Vanilla Cream', light: true },
  { id: 'kiwi-colada', label: 'Kiwi Colada', light: true },
];

/**
 * Applies a token theme by setting `data-theme` on <html>. Every component
 * consumes CSS variables, so switching is a single attribute change.
 */
@Injectable({ providedIn: 'root' })
export class ThemeService {
  readonly themes = THEMES;

  readonly theme = signal<ThemeId>(this.initial());

  constructor() {
    this.apply(this.theme());
  }

  set(id: ThemeId): void {
    this.theme.set(id);
    localStorage.setItem(STORAGE_KEY, id);
    this.apply(id);
  }

  private initial(): ThemeId {
    const saved = localStorage.getItem(STORAGE_KEY) as ThemeId | null;
    return THEMES.some((t) => t.id === saved) ? (saved as ThemeId) : 'night';
  }

  private apply(id: ThemeId): void {
    const root = document.documentElement;
    root.setAttribute('data-theme', id);
    // Native widgets (the <select> popup, scrollbars) follow this property,
    // not our CSS variables: without it a light theme gets a dark dropdown.
    const theme = THEMES.find((entry) => entry.id === id);
    root.style.colorScheme = theme?.light ? 'light' : 'dark';
  }
}
