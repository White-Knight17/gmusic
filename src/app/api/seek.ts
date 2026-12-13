/**
 * Where a keyboard seek lands.
 *
 * Pure so the clamp is testable: seeking past either end must pin to the
 * boundary instead of producing a negative or beyond-duration position, which
 * the engine would then have to reject.
 */
export function clampSeek(positionMs: number, deltaMs: number, durationMs: number): number {
  if (durationMs <= 0) {
    return 0;
  }
  return Math.min(durationMs, Math.max(0, positionMs + deltaMs));
}
