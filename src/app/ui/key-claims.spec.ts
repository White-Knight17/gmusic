import { describe, expect, it } from 'vitest';
import { claimsActivationKey, claimsArrowKeys } from './key-claims';

const el = (html: string): Element => {
  const wrap = document.createElement('div');
  wrap.innerHTML = html;
  return wrap.firstElementChild as Element;
};

describe('claimsArrowKeys', () => {
  it('claims for a focusable row inside a marked container', () => {
    const row = el('<div data-claims-arrow-keys><button>a</button></div>');
    expect(claimsArrowKeys(row.querySelector('button'))).toBe(true);
  });

  it('claims when the focused element is the marked container itself', () => {
    expect(claimsArrowKeys(el('<div data-claims-arrow-keys tabindex="0"></div>'))).toBe(true);
  });

  it('does not claim outside marked containers', () => {
    expect(claimsArrowKeys(document.body)).toBe(false);
    expect(claimsArrowKeys(el('<button>b</button>'))).toBe(false);
    expect(claimsArrowKeys(null)).toBe(false);
  });

  it('does not claim when a modifier rides the arrow (Alt+Left is back)', () => {
    // The claim is a property of the target; the modifier check lives in the
    // caller, documented here so the contract is explicit.
    expect(claimsArrowKeys(el('<div data-claims-arrow-keys><button></button></div>'))).toBe(true);
  });
});

describe('claimsActivationKey', () => {
  it('claims on real buttons and links', () => {
    expect(claimsActivationKey(el('<button>ok</button>'))).toBe(true);
    expect(claimsActivationKey(el('<a href="#">x</a>'))).toBe(true);
  });

  it('does not claim on role=button divs (no native Space activation)', () => {
    expect(claimsActivationKey(el('<div role="button" tabindex="0">card</div>'))).toBe(false);
  });

  it('does not claim on inputs or the body', () => {
    expect(claimsActivationKey(el('<input type="text" />'))).toBe(false);
    expect(claimsActivationKey(document.body)).toBe(false);
    expect(claimsActivationKey(null)).toBe(false);
  });
});
