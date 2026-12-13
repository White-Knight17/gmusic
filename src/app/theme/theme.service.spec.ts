import { beforeEach, describe, expect, it } from 'vitest';
import { THEMES, ThemeService } from './theme.service';

/** The five swatches the user supplied with the palette image. */
const NEW_THEMES = [
  { id: 'dark-chocolate', label: 'Dark Chocolate', light: false },
  { id: 'aloewood', label: 'Aloewood', light: false },
  { id: 'milk-tea', label: 'Milk Tea', light: true },
  { id: 'sakura', label: 'Sakura', light: true },
] as const;

describe('café & sakura themes', () => {
  beforeEach(() => localStorage.clear());

  it('is offered by the list, labelled, right after Blade Runner', () => {
    const ids = THEMES.map((theme) => theme.id);
    const entries = NEW_THEMES.map(({ id }) => THEMES.find((theme) => theme.id === id));

    expect(entries.map((entry) => entry?.label)).toEqual(NEW_THEMES.map(({ label }) => label));
    expect(ids.slice(ids.indexOf('blade-runner') + 1, ids.indexOf('blade-runner') + 5)).toEqual(
      NEW_THEMES.map(({ id }) => id),
    );
  });

  it('tells the light and dark swatches apart', () => {
    for (const { id, light } of NEW_THEMES) {
      expect(THEMES.find((theme) => theme.id === id)?.light, id).toBe(light);
    }
  });

  it('applies each one and hands the matching scheme to native widgets', () => {
    const service = new ThemeService();
    for (const { id, light } of NEW_THEMES) {
      service.set(id);
      expect(service.theme()).toBe(id);
      expect(document.documentElement.getAttribute('data-theme')).toBe(id);
      expect(document.documentElement.style.colorScheme, id).toBe(light ? 'light' : 'dark');
      expect(localStorage.getItem('gm.theme')).toBe(id);
    }
  });
});
