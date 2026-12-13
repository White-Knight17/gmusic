import type { LocalTrack } from '../../api/local';

export interface PageSlice {
  rows: LocalTrack[];
  /** Matching rows in the whole library, as the server counted them. */
  total: number;
}

export interface MergedPage {
  rows: LocalTrack[];
  /** True when the server's set changed and the list must start over. */
  reset: boolean;
}

/**
 * Append a page to the list that is already painted.
 *
 * Two guards, both about the world moving under a scroll:
 *
 * - **Duplicates**: the page is fetched by offset, so a row deleted (or
 *   inserted) between two requests shifts the window and can repeat one. The
 *   path is the identity here, so an already-painted track is dropped.
 * - **Drift**: if the server's total differs from the one that sized the list,
 *   the set changed; appending would mix two different result sets. The caller
 *   reloads from the first row instead, which is honest and cheap.
 */
export function mergePage(
  painted: LocalTrack[],
  incoming: PageSlice,
  previousTotal: number,
): MergedPage {
  if (previousTotal > 0 && incoming.total !== previousTotal) {
    return { rows: incoming.rows, reset: true };
  }
  const seen = new Set(painted.map((track) => track.path));
  const rows = [...painted];
  for (const track of incoming.rows) {
    if (!seen.has(track.path)) {
      seen.add(track.path);
      rows.push(track);
    }
  }
  return { rows, reset: false };
}
