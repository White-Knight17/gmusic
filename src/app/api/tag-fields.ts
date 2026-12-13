import { signal } from '@angular/core';

/**
 * The fifteen fields of a tag patch (S6), in the order the dialog lists them.
 *
 * The keys are the dialog's own names (`TagPatchDto` in `api/local.ts`), so the
 * settings tab can describe a field, the properties tab can hide it, and the
 * patch builder can leave it out of the command: one list, three uses.
 */
export const TAG_FIELD_KEYS = [
  'title',
  'artist',
  'albumArtist',
  'album',
  'year',
  'grouping',
  'track',
  'trackTotal',
  'disc',
  'discTotal',
  'publisher',
  'composer',
  'conductor',
  'genre',
  'comments',
] as const;

export type TagField = (typeof TAG_FIELD_KEYS)[number];

/**
 * The three fields of the Orden tab (S8), in dialog order.
 *
 * They are *not* part of [`TAG_FIELD_KEYS`]: the Ajustes tab's visibility
 * switch is about the fifteen Propiedades fields, and Orden is its own tab. The
 * values still ride the same patch, because the file's sort tags are written by
 * the same command.
 */
export const TAG_SORT_KEYS = ['titleSort', 'artistSort', 'albumSort'] as const;

export type TagSortField = (typeof TAG_SORT_KEYS)[number];

/**
 * A patch as the dialog builds it: a value per field that is being written, and
 * a name in `clear` per field that is being emptied.
 *
 * `null` does not mean "clear this tag": over IPC an explicit `null` and an
 * absent argument both arrive as `None`, so a null-valued field would silently
 * leave the old tag in the file. An absent key means "leave this tag alone",
 * and only a name in `clear` removes it.
 *
 * The two custom lists (S7, the Etiquetas tab) ride in the same patch: unlike
 * the fifteen fields they are whole lists, so an absent list keeps every item
 * of the file and a present one is the new state of the tab.
 *
 * Structurally the same shape as `TagPatchDto` in `api/local.ts`, so the dialog
 * can hand its patch to either without a conversion.
 */
export type TagFieldPatch = Partial<Record<TagField | TagSortField, string | number | null>> & {
  /**
   * Fixed fields to remove from the tag, by name. A field with a value here is
   * written (the value wins over a clear for the same field); one with an empty
   * box in the dialog is cleared through this list.
   */
  clear?: (TagField | TagSortField)[] | null;
  /** Arbitrary `(name, value)` tags to write. */
  custom?: { name: string; value: string }[] | null;
  /** Names to delete. */
  customRemove?: string[] | null;
};

/**
 * The invoke args of a tag-edit command: the target (`path`/`paths`) plus only
 * the patch keys that are actually present.
 *
 * Filling the gaps with `?? null` erased the difference between "leave this tag
 * alone" (the engine takes `Option<_>` and applies each field with `if let
 * Some`) and "clear it", and sent fields the dialog never showed (S6: a hidden
 * field is not sent at all). `clear` rides the same rule as every other key: it
 * is forwarded when present and left out when absent (T5b).
 * The command names and the target stay in `api/local.ts`; this is only the
 * field half of the payload.
 */
export const tagEditArgs = (
  target: { path: string } | { paths: string[] },
  patch: TagFieldPatch,
): Record<string, unknown> => {
  const args: Record<string, unknown> = { ...target };
  for (const [key, value] of Object.entries(patch)) {
    if (value !== undefined) {
      args[key] = value;
    }
  }
  return args;
};

/** Fields the tag dialog hides, as a JSON array in `localStorage`. */
const STORE_KEY = 'gm.tagHidden';

const known = (value: unknown): value is TagField =>
  typeof value === 'string' && (TAG_FIELD_KEYS as readonly string[]).includes(value);

/**
 * The stored hidden set.
 *
 * Absent or unreadable storage means "nothing hidden" — the dialog MusicBee
 * shows by default — so a damaged key can never leave the properties tab empty
 * with no obvious way back.
 */
const readHidden = (): TagField[] => {
  const raw = localStorage.getItem(STORE_KEY);
  if (!raw) {
    return [];
  }
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed) || !parsed.every(known)) {
      return [];
    }
    // Dialog order, whatever order the value was written in.
    return TAG_FIELD_KEYS.filter((field) => (parsed as string[]).includes(field));
  } catch {
    return [];
  }
};

/**
 * Which fields the tag dialog shows (S6), persisted like every other
 * preference (`api/playback-settings.ts`): a plain class over `localStorage`,
 * constructed directly so the tests need no TestBed.
 *
 * The default is "nothing hidden", so an existing user opens the dialog exactly
 * as before. Hiding is half the rule only: `saveEdit()` also leaves a hidden
 * field out of the patch, so the dialog never writes back a value it does not
 * show.
 */
export class TagFields {
  /** Fields the dialog leaves out. Empty = every field visible. */
  readonly hidden = signal<TagField[]>(readHidden());

  visible(field: TagField): boolean {
    return !this.hidden().includes(field);
  }

  setVisible(field: TagField, visible: boolean): void {
    const hidden = this.hidden().filter((entry) => entry !== field);
    if (!visible) {
      hidden.push(field);
    }
    this.#write(TAG_FIELD_KEYS.filter((entry) => hidden.includes(entry)));
  }

  /** Every field visible again (the settings tab's "show all"). */
  showAll(): void {
    this.#write([]);
  }

  #write(hidden: TagField[]): void {
    this.hidden.set(hidden);
    localStorage.setItem(STORE_KEY, JSON.stringify(hidden));
  }
}
