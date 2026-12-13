/**
 * Time formatting for the whole UI.
 *
 * There used to be 17 copies of this across 13 files, each with its own
 * rounding, so the same track could read 3:20 in one panel and 3:19 in another.
 * Everything now goes through these three functions.
 */

const pad = (value: number): string => String(Math.max(0, Math.floor(value))).padStart(2, '0');

/** `m:ss` — the normal label for a track or a playhead (`65` → `1:05`). */
export function formatTime(totalSeconds: number): string {
  const seconds = Math.max(0, Math.floor(totalSeconds || 0));
  return `${Math.floor(seconds / 60)}:${pad(seconds % 60)}`;
}

/** `m:ss` from a millisecond position. */
export function formatMs(milliseconds: number): string {
  return formatTime(Math.floor((milliseconds || 0) / 1000));
}

/** `h:mm:ss` once there are hours, `m:ss` below (`3725` → `1:02:05`). */
export function formatLongTime(totalSeconds: number): string {
  const seconds = Math.max(0, Math.floor(totalSeconds || 0));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (!hours) {
    return `${minutes}:${pad(seconds % 60)}`;
  }
  return `${hours}:${pad(minutes)}:${pad(seconds % 60)}`;
}
