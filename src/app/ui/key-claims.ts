/**
 * Key claims: focused controls own their keys before the global hotkey map.
 *
 * A surface that handles a key locally marks a container with
 * `data-claims-arrow-keys`; when the focused element sits inside it, the
 * global handler steps aside for that key instead of double-firing (rows
 * walked with arrows also skipping the track, the seek slider also
 * skipping). `claimsActivationKey` keeps Space on real buttons/links native
 * so a focused control answers to its own label, not to play/pause.
 */
export function claimsArrowKeys(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest('[data-claims-arrow-keys]') !== null;
}

export function claimsActivationKey(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest('button, a') !== null;
}

export const ARROW_KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight']);
