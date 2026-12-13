/**
 * The filter language shared by both libraries.
 *
 * Rules (kept identical to what the local view has always done):
 * - a term is a whitespace-separated token;
 * - `field:value` filters one field (`title:`, `artist:`, `album:`, `genre:`,
 *   `year:`, `rating:`); the value is a single word, so multi-word phrases go
 *   as free text;
 * - everything else is free text matched against title, artist, album and any
 *   extra haystack the caller provides (the local view passes the file path);
 * - matching is case-insensitive substring, `year` compares as text;
 * - `rating` is the one numeric field: `rating:4` is exactly four stars and
 *   `rating:>=4`, `rating:>4`, `rating:<=4`, `rating:<4` compare the stored
 *   stars. Unrated is zero stars, and a value that is not a number matches
 *   nothing — the SQL side (`library_db::PageQuery`) applies the same rule.
 *
 * Ratings are not tags: they live in their own table and reach this function
 * through `FilterFields.rating`, so a caller that wants `rating:` must hand
 * the stars in (the local view does, from its ratings map).
 *
 * Library and Local had two different parsers before this file existed; this is
 * the single source of truth.
 */

export interface FilterFields {
  title?: string | null;
  artist?: string | null;
  album?: string | null;
  genre?: string | null;
  year?: number | null;
  /** Stars 0-5 from the app-side ratings store; absent and null are 0. */
  rating?: number | null;
  /** Extra text for free terms (e.g. the file path). */
  extra?: string | null;
}

export interface ParsedFilter {
  /** False when the text is empty: callers can skip the work. */
  active: boolean;
  matches: (fields: FilterFields) => boolean;
}

const FIELD_PATTERN = /^(title|artist|album|genre|year|rating):(.+)$/;

/** The `rating:` comparison grammar, mirrored by `library_db::rating_filter`. */
const RATING_PATTERN = /^(>=|<=|>|<|=)?(\d+)$/;

/** `expression` is what follows `rating:`; unrated counts as zero stars. */
function matchesRating(rating: number | null | undefined, expression: string): boolean {
  const match = RATING_PATTERN.exec(expression.trim());
  if (!match) {
    // Not a number: matches nothing, exactly like the `1 = 0` on the SQL side.
    return false;
  }
  const stars = rating ?? 0;
  const want = Number(match[2]);
  switch (match[1] ?? '=') {
    case '>=':
      return stars >= want;
    case '>':
      return stars > want;
    case '<=':
      return stars <= want;
    case '<':
      return stars < want;
    default:
      return stars === want;
  }
}

/**
 * The same filter text, split into the parts a SQL query needs.
 *
 * `parseFilter` answers "does this row match"; the paged list needs "what was
 * asked", and both must agree: same tokens, same field names, same
 * case-insensitive substring rule.
 */
export interface FilterParts {
  text: string;
  title?: string;
  artist?: string;
  album?: string;
  genre?: string;
  year?: string;
  /**
   * The comparisons after `rating:` — one per occurrence, separated by spaces
   * when there is more than one (`>=3 <5`); every one of them must hold.
   */
  rating?: string;
}

export function splitFilter(text: string): FilterParts {
  const raw = (text ?? '').trim().toLowerCase();
  const parts: FilterParts = { text: '' };
  const free: string[] = [];
  // `rating:` can appear more than once (`rating:>=3 rating:<5`, or a term the
  // user typed plus the browser pane's): the matcher ANDs them all, so the SQL
  // side has to receive all of them too. Keeping the last one would make the
  // two paths answer different questions.
  const rating: string[] = [];
  for (const token of raw.split(/\s+/)) {
    if (!token) {
      continue;
    }
    const match = FIELD_PATTERN.exec(token);
    if (match) {
      if (match[1] === 'rating') {
        rating.push(match[2]);
      } else {
        parts[match[1] as keyof Omit<FilterParts, 'text'>] = match[2];
      }
    } else {
      free.push(token);
    }
  }
  if (rating.length) {
    parts.rating = rating.join(' ');
  }
  parts.text = free.join(' ');
  return parts;
}

export function parseFilter(text: string): ParsedFilter {
  const raw = (text ?? '').trim().toLowerCase();
  const fieldFilters: Array<[string, string]> = [];
  const ratingFilters: string[] = [];
  const free: string[] = [];
  for (const token of raw.split(/\s+/)) {
    if (!token) {
      continue;
    }
    const match = FIELD_PATTERN.exec(token);
    if (match) {
      if (match[1] === 'rating') {
        ratingFilters.push(match[2]);
      } else {
        fieldFilters.push([match[1], match[2]]);
      }
    } else {
      free.push(token);
    }
  }

  const valueOf = (fields: FilterFields, field: string): string => {
    switch (field) {
      case 'artist':
        return fields.artist ?? '';
      case 'album':
        return fields.album ?? '';
      case 'genre':
        return fields.genre ?? '';
      case 'year':
        return fields.year == null ? '' : String(fields.year);
      default:
        return fields.title ?? '';
    }
  };

  return {
    active: !!raw,
    matches: (fields: FilterFields): boolean => {
      if (free.length) {
        const hay = [fields.title ?? '', fields.artist ?? '', fields.album ?? '', fields.extra ?? '']
          .join(' ')
          .toLowerCase();
        // Every free token must appear, in any order: the paged list is filtered
        // by SQLite with one LIKE per token, and both paths must select the same
        // rows. Requiring the contiguous phrase here made them disagree.
        if (!free.every((token) => hay.includes(token))) {
          return false;
        }
      }
      for (const expression of ratingFilters) {
        if (!matchesRating(fields.rating, expression)) {
          return false;
        }
      }
      for (const [field, value] of fieldFilters) {
        if (!valueOf(fields, field).toLowerCase().includes(value)) {
          return false;
        }
      }
      return true;
    },
  };
}
