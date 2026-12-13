import type { Page } from '@playwright/test';

/**
 * Browser-side double for the paged list query (`library_page`).
 *
 * Why this exists: the local panel no longer receives every track. It asks the
 * backend for a page of rows, because filtering, sorting and grouping moved
 * into SQL over the library database. A spec whose IPC mock only knows
 * `list_local_tracks` therefore answers `null` to `library_page`, and the table
 * renders empty — which is how the whole suite went red after that change.
 *
 * The canonical rules live in Rust (`src-tauri/src/library_db.rs`) and are
 * pinned by its tests. This double mirrors the *contract* — request fields and
 * the `Page` shape — closely enough for the UI specs to have rows to click on.
 * Specs that assert the rules themselves belong in the Rust suite; the ones
 * here assert what the UI does with the answer.
 *
 * The function runs inside the page, so it must stay dependency-free.
 */
function pageQuery(tracks: unknown[], query?: unknown) {
  type Track = {
    title?: string;
    artist?: string;
    album?: string;
    path?: string;
    year?: number | string;
    disc?: number;
    track?: number;
    duration?: number;
    genre?: string;
  };
  const list = tracks as Track[];
  const q = (query ?? {}) as {
    text?: string;
    title?: string;
    artist?: string;
    album?: string;
    year?: string;
    genres?: string[];
    sort?: string;
    asc?: boolean;
    group?: string;
    offset?: number;
    limit?: number;
  };
  const norm = (value: unknown) => String(value ?? '').toLowerCase();
  const has = (value: unknown, needle: string) => norm(value).includes(norm(needle));

  // 1. Filter — free text over title/artist/album/path, field prefixes, and the
  //    genre list the view already expanded through the hierarchy.
  let rows = list.slice();
  const text = norm(q.text).trim();
  if (text) {
    rows = rows.filter((track) =>
      text
        .split(/\s+/)
        .filter(Boolean)
        .every((token) => {
          const prefixed = /^(title|artist|album|year):(.*)$/.exec(token);
          if (prefixed) {
            const [, field, needle] = prefixed;
            if (!needle) return true;
            return has(field === 'year' ? track.year : track[field as 'title'], needle);
          }
          return (
            has(track.title, token) ||
            has(track.artist, token) ||
            has(track.album, token) ||
            has(track.path, token)
          );
        }),
    );
  }
  for (const field of ['title', 'artist', 'album', 'year'] as const) {
    const needle = q[field];
    if (needle) {
      rows = rows.filter((track) => has(field === 'year' ? track.year : track[field], needle));
    }
  }
  if (Array.isArray(q.genres) && q.genres.length) {
    const wanted = q.genres.map((genre) => norm(genre));
    rows = rows.filter((track) => wanted.includes(norm(track.genre)));
  }

  // 2. Sort — grouped lists run group, album, disc, track, title; the flat list
  //    runs the requested column with a title tiebreak.
  const byTitle = (a: Track, b: Track) => norm(a.title).localeCompare(norm(b.title));
  if (q.group) {
    const groupField = q.group === 'album' ? 'album' : 'artist';
    rows.sort(
      (a, b) =>
        norm(a[groupField]).localeCompare(norm(b[groupField])) ||
        norm(a.album).localeCompare(norm(b.album)) ||
        (a.disc ?? 0) - (b.disc ?? 0) ||
        (a.track ?? 0) - (b.track ?? 0) ||
        byTitle(a, b),
    );
  } else {
    const key = (q.sort ?? 'title') as keyof Track;
    const dir = q.asc === false ? -1 : 1;
    rows.sort((a, b) => {
      const left = a[key];
      const right = b[key];
      const cmp =
        typeof left === 'number' && typeof right === 'number'
          ? left - right
          : norm(left).localeCompare(norm(right));
      return (cmp || byTitle(a, b)) * dir;
    });
  }

  // 3. Slice, then label groups against the whole sorted set so a page that
  //    starts mid-group does not repeat the header.
  const total = rows.length;
  const offset = q.offset ?? 0;
  const limit = q.limit ?? total;
  const label = (track: Track) => String((q.group === 'album' ? track.album : track.artist) ?? '');
  const counts: Record<string, number> = {};
  if (q.group) {
    for (const track of rows) counts[label(track)] = (counts[label(track)] ?? 0) + 1;
  }

  return {
    total,
    rows: rows.slice(offset, offset + limit).map((track, index) => {
      const absolute = offset + index;
      const group = q.group
        ? {
            label: label(track),
            is_start: absolute === 0 || label(rows[absolute - 1]) !== label(track),
            count: counts[label(track)] ?? 0,
          }
        : null;
      return { track, rating: 0, group };
    }),
  };
}

/**
 * Installs the double without touching any spec's mock.
 *
 * It patches the `__TAURI_INTERNALS__` property with a setter, so it can wrap
 * whatever `invoke` a spec installs, in any order. Only the gap is filled:
 *
 * - a spec that answers `library_page` itself keeps its answer;
 * - a spec that does not gets a page derived from its own `list_local_tracks`
 *   rows, through the currently installed `invoke` (so patch-style mocks work).
 */
export async function installPageQuery(page: Page): Promise<void> {
  const source = `
(function () {
  var pageQuery = ${pageQuery.toString()};
  var state = null;
  function install() {
    if (!state || typeof state.invoke !== 'function' || state.invoke.__gmPageShim) return;
    var inner = state.invoke;
    var wrapped = async function (cmd, args) {
      if (cmd === 'library_page') {
        var own = await inner(cmd, args);
        if (own !== null && own !== undefined) return own;
        var list = await state.invoke('list_local_tracks', args);
        return pageQuery(Array.isArray(list) ? list : [], args && args.query);
      }
      return inner(cmd, args);
    };
    wrapped.__gmPageShim = true;
    state.invoke = wrapped;
  }
  Object.defineProperty(window, '__TAURI_INTERNALS__', {
    configurable: true,
    get: function () { return state; },
    set: function (value) {
      state = value;
      install();
    },
  });
})();
`;
  await page.addInitScript({ content: source });
}
