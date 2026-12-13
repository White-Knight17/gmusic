/**
 * Tag Hierarchy for genres (MusicBee's "Tag Hierarchy").
 *
 * A group maps a parent name to its children: `Rock → [Punk, Hardcore]`. The
 * hierarchy never rewrites tags; it only decides how the library groups and
 * filters them, so the files stay untouched.
 */

export type GenreGroups = Record<string, string[]>;

const STORAGE_KEY = 'gm.genreGroups';

/** Normalize for comparisons: trim + lowercase + collapse spaces. */
export function norm(value: string): string {
  return value.trim().toLowerCase().replace(/\s+/g, ' ');
}

export function loadGroups(): GenreGroups {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}') as unknown;
    if (!raw || typeof raw !== 'object') {
      return {};
    }
    const groups: GenreGroups = {};
    for (const [parent, children] of Object.entries(raw as Record<string, unknown>)) {
      if (typeof parent !== 'string' || !Array.isArray(children)) {
        continue;
      }
      const list = children.filter((c): c is string => typeof c === 'string' && c.trim() !== '');
      if (list.length) {
        groups[parent.trim()] = list.map((c) => c.trim());
      }
    }
    return groups;
  } catch {
    return {};
  }
}

export function saveGroups(groups: GenreGroups): void {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(groups));
}

/**
 * Parent label for a genre, or `null` when it is not in any group.
 * Matching ignores case and the order of the groups.
 */
export function parentOf(groups: GenreGroups, genre: string | null | undefined): string | null {
  const target = norm(genre ?? '');
  if (!target) {
    return null;
  }
  for (const [parent, children] of Object.entries(groups)) {
    if (children.some((child) => norm(child) === target) || norm(parent) === target) {
      return parent;
    }
  }
  return null;
}

/** Grouping label: the parent when there is one, the genre otherwise. */
export function groupingLabel(groups: GenreGroups, genre: string | null | undefined): string {
  const raw = (genre ?? '').trim();
  return parentOf(groups, raw) ?? raw;
}

/** True when a genre matches a filter that may be a parent or a child. */
export function matchesHierarchy(
  groups: GenreGroups,
  genre: string | null | undefined,
  filter: string,
): boolean {
  const target = norm(filter);
  if (!target) {
    return true;
  }
  const value = norm(genre ?? '');
  if (value === target) {
    return true;
  }
  const parent = parentOf(groups, genre);
  if (!parent) {
    return false;
  }
  if (norm(parent) === target) {
    return true;
  }
  // Filtering by a sibling child should not match, only the parent or the value.
  return false;
}

/**
 * The genre filter as the list of values SQL should match: the parent itself
 * plus its children when one exists, so `genre:Rock` keeps matching Punk.
 */
export function expandGenre(
  groups: GenreGroups,
  filter: string | null | undefined,
): string[] {
  const target = norm(filter ?? '');
  if (!target) {
    return [];
  }
  const parent = Object.keys(groups).find((name) => norm(name) === target);
  if (!parent) {
    return [filter!.trim()];
  }
  return [parent, ...groups[parent]];
}

/** Parse the editor syntax: `Rock: Punk, Hardcore` per line. */
export function parseGroups(text: string): GenreGroups {
  const groups: GenreGroups = {};
  for (const line of text.split(/\r?\n/)) {
    const [parent, rest] = line.split(':');
    if (!parent?.trim() || !rest?.trim()) {
      continue;
    }
    const children = rest
      .split(',')
      .map((child) => child.trim())
      .filter(Boolean);
    if (children.length) {
      groups[parent.trim()] = children;
    }
  }
  return groups;
}

/** Render the groups back to the editor syntax. */
export function formatGroups(groups: GenreGroups): string {
  return Object.entries(groups)
    .map(([parent, children]) => `${parent}: ${children.join(', ')}`)
    .join('\n');
}
