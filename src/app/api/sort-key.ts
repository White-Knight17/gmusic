/**
 * The ordering key used everywhere, mirroring the one the database stores in
 * `sort_title` / `sort_artist` / `sort_album`.
 *
 * Why it exists: the paged list paints rows ordered by SQLite while playback
 * still built its "next track" from the in-memory list sorted with
 * `localeCompare`. Those disagree on accents and on Japanese, so the row below
 * the one you double-clicked was not necessarily the next track. One key on
 * both sides removes the whole class.
 */
export function sortKey(value: string | null | undefined): string {
  return (value ?? '')
    .toLowerCase()
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '');
}

/** Compare two values by their ordering key (accent- and case-insensitive). */
export function compareByKey(a: string | null | undefined, b: string | null | undefined): number {
  const left = sortKey(a);
  const right = sortKey(b);
  return left < right ? -1 : left > right ? 1 : 0;
}
