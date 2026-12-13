/** Lyrics payload returned by the Rust side. */
export interface Lyrics {
  /** Raw text; synced lyrics keep their `[mm:ss.xx]` marks. */
  text: string;
  /** True when `text` has timestamps the player can follow. */
  synced: boolean;
  /** `file` (`.lrc` sidecar), `tag` (USLT) or `online` (LRCLIB, cached). */
  source: 'file' | 'tag' | 'online';
}

export interface LyricLine {
  /** Timestamp in milliseconds. */
  ms: number;
  text: string;
}

const STAMP = /\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/g;

/**
 * Parse LRC text into timed lines.
 *
 * - several stamps on one line (`[00:10.00][00:12.00]same`) expand to one entry
 *   each, which is how LRC marks repeated choruses;
 * - metadata lines (`[ar:]`, `[ti:]`, `[offset:]`) are dropped;
 * - the result is sorted by time, so a messy file still plays in order.
 */
export function parseLrc(text: string): LyricLine[] {
  const lines: LyricLine[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const trimmed = raw.trim();
    if (!trimmed.startsWith('[')) {
      continue;
    }
    STAMP.lastIndex = 0;
    const stamps: number[] = [];
    let match: RegExpExecArray | null;
    let consumed = 0;
    while ((match = STAMP.exec(trimmed)) !== null) {
      if (match.index !== consumed) {
        break;
      }
      const minutes = Number(match[1]);
      const seconds = Number(match[2]);
      const fraction = match[3] ?? '0';
      const millis = Number(fraction.padEnd(3, '0').slice(0, 3));
      stamps.push(minutes * 60_000 + seconds * 1_000 + millis);
      consumed = match.index + match[0].length;
    }
    if (!stamps.length) {
      continue;
    }
    const lyric = trimmed.slice(consumed).trim();
    for (const ms of stamps) {
      lines.push({ ms, text: lyric });
    }
  }
  return lines.sort((a, b) => a.ms - b.ms);
}

/**
 * Index of the line that should be highlighted at `posMs`, or -1 before the
 * first timestamp. Binary search: the player position updates ~10×/s.
 */
export function activeLyricIndex(lines: LyricLine[], posMs: number): number {
  let low = 0;
  let high = lines.length - 1;
  let found = -1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    if (lines[mid].ms <= posMs) {
      found = mid;
      low = mid + 1;
    } else {
      high = mid - 1;
    }
  }
  return found;
}
