import { describe, expect, it } from 'vitest';
import { Hotkeys, comboFromEvent, matchesCombo } from './hotkeys';

const key = (
  k: string,
  mods: Partial<{ ctrl: boolean; alt: boolean; shift: boolean; meta: boolean }> = {},
) => ({
  key: k,
  ctrlKey: mods.ctrl ?? false,
  altKey: mods.alt ?? false,
  shiftKey: mods.shift ?? false,
  metaKey: mods.meta ?? false,
});

describe('comboFromEvent', () => {
  it('names special keys and normalizes letters', () => {
    expect(comboFromEvent(key(' '))).toBe('Space');
    expect(comboFromEvent(key('s'))).toBe('S');
    expect(comboFromEvent(key('ArrowLeft'))).toBe('ArrowLeft');
    expect(comboFromEvent(key('?'))).toBe('?');
  });

  it('keeps modifiers in a stable order', () => {
    expect(comboFromEvent(key('k', { ctrl: true, shift: true }))).toBe('Ctrl+Shift+K');
    expect(comboFromEvent(key('j', { alt: true }))).toBe('Alt+J');
    expect(comboFromEvent(key('o', { ctrl: true }))).toBe('Ctrl+O');
  });

  it('ignores a press that is only a modifier', () => {
    expect(comboFromEvent(key('Control', { ctrl: true }))).toBeNull();
    expect(comboFromEvent(key('Shift', { shift: true }))).toBeNull();
  });

  it('matches through the helper', () => {
    expect(matchesCombo('Ctrl+O', key('o', { ctrl: true }))).toBe(true);
    expect(matchesCombo('Ctrl+O', key('o'))).toBe(false);
  });
});

describe('Hotkeys', () => {
  it('starts on the MusicBee defaults', () => {
    localStorage.clear();
    const hotkeys = new Hotkeys();
    expect(hotkeys.bindings().playPause).toEqual(['Space', 'Ctrl+P']);
    expect(hotkeys.bindings().next).toEqual(['ArrowRight', 'J']);
    expect(hotkeys.actionFor(key('j'))).toBe('next');
  });

  it('rebinds one action and persists it', () => {
    localStorage.clear();
    const hotkeys = new Hotkeys();
    hotkeys.rebind('playPause', 'P');

    expect(hotkeys.actionFor(key('p'))).toBe('playPause');
    expect(hotkeys.actionFor(key(' '))).toBeNull();
    expect(JSON.parse(localStorage.getItem('gm.hotkeys') ?? '{}').playPause).toEqual(['P']);

    // A new instance reads the stored bindings.
    expect(new Hotkeys().bindings().playPause).toEqual(['P']);
  });

  it('restores defaults per action and globally', () => {
    localStorage.clear();
    const hotkeys = new Hotkeys();
    hotkeys.rebind('next', 'N');
    expect(hotkeys.isDefault('next')).toBe(false);

    hotkeys.reset('next');
    expect(hotkeys.bindings().next).toEqual(['ArrowRight', 'J']);
    expect(hotkeys.isDefault('next')).toBe(true);

    hotkeys.rebind('shuffle', 'X');
    hotkeys.reset();
    expect(hotkeys.bindings().shuffle).toEqual(['S']);
  });

  it('labels the combinations for the UI', () => {
    localStorage.clear();
    const hotkeys = new Hotkeys();
    expect(hotkeys.label('next')).toBe('→ · J');
  });
});
