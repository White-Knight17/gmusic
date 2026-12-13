import { beforeEach, describe, expect, it } from 'vitest';
import { installContextMenuGuard } from './context-menu-guard';

function rightClick(target: HTMLElement): boolean {
  const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
  // dispatchEvent returns false when the default was prevented.
  return !target.dispatchEvent(event);
}

describe('installContextMenuGuard', () => {
  beforeEach(() => {
    document.body.innerHTML = '<div id="surface"><span id="child">row</span></div><input id="field" />';
  });

  it('suppresses the WebView menu on ordinary surfaces', () => {
    installContextMenuGuard();
    const surface = document.getElementById('surface') as HTMLElement;
    expect(rightClick(surface)).toBe(true);
    expect(rightClick(document.getElementById('child') as HTMLElement)).toBe(true);
  });

  it('keeps the native menu on editable fields', () => {
    installContextMenuGuard();
    expect(rightClick(document.getElementById('field') as HTMLInputElement)).toBe(false);
  });
});
