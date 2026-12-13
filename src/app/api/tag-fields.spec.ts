import { beforeEach, describe, expect, it } from 'vitest';
import { TAG_FIELD_KEYS, TagFields, tagEditArgs } from './tag-fields';

/**
 * Which fields the tag dialog shows, and which it sends.
 *
 * The two halves are one contract (S6) because they share the same list: a
 * field the Ajustes tab hides must not reach `edit_local_track` either. An
 * absent command argument means "leave this tag alone" (Rust takes
 * `Option<_>` and applies each field with `if let Some`), so a hidden field
 * that were still sent as `null` would erase the difference between "clear
 * this tag" and "do not touch it".
 *
 * The args cases live in this file, next to the preference they belong to, and
 * they call the pure builder: neither needs a test double, so this file imports
 * no module that another spec mocks. That matters — the unit-test builder runs
 * vitest with `isolate: false`, so specs share a module registry, and a second
 * spec loading `./local` before `inbox.spec.ts` installs its `invoke` mock makes
 * that spec see zero calls. The e2e records the real payload end to end.
 */
describe('TagFields', () => {
  beforeEach(() => localStorage.clear());

  it('shows every field when nothing was stored', () => {
    const fields = new TagFields();
    expect(TAG_FIELD_KEYS).toHaveLength(15);
    expect(fields.hidden()).toEqual([]);
    for (const field of TAG_FIELD_KEYS) {
      expect(fields.visible(field)).toBe(true);
    }
  });

  it('persists a hidden field and reloads it in the next session', () => {
    const fields = new TagFields();
    fields.setVisible('comments', false);

    expect(fields.visible('comments')).toBe(false);
    expect(fields.visible('title')).toBe(true);
    expect(JSON.parse(localStorage.getItem('gm.tagHidden') ?? 'null')).toEqual(['comments']);

    const nextSession = new TagFields();
    expect(nextSession.visible('comments')).toBe(false);
    expect(nextSession.visible('title')).toBe(true);
  });

  it('shows a field again when it is turned back on', () => {
    const fields = new TagFields();
    fields.setVisible('genre', false);
    fields.setVisible('genre', true);

    expect(fields.visible('genre')).toBe(true);
    expect(new TagFields().hidden()).toEqual([]);
  });

  it('brings every field back with showAll', () => {
    const fields = new TagFields();
    fields.setVisible('year', false);
    fields.setVisible('comments', false);
    expect(fields.hidden()).toHaveLength(2);

    fields.showAll();

    expect(fields.hidden()).toEqual([]);
    expect(new TagFields().hidden()).toEqual([]);
  });

  it('falls back to every field visible when the stored value is corrupt', () => {
    for (const corrupt of ['not json', '{}', 'null', '["comments","nonsense",42]', '7']) {
      localStorage.setItem('gm.tagHidden', corrupt);
      const fields = new TagFields();
      // Never an empty dialog: a value we cannot read means "nothing hidden".
      expect(fields.hidden(), corrupt).toEqual([]);
      expect(fields.visible('comments')).toBe(true);
    }
  });
});

describe('tagEditArgs', () => {
  it('forwards only the keys the patch carries', () => {
    const args = tagEditArgs({ path: '/m/0.flac' }, { title: 'X' });

    expect(args).toHaveProperty('path', '/m/0.flac');
    expect(args).toHaveProperty('title', 'X');
    // The one that matters: a field nobody showed is not sent at all.
    expect(args).not.toHaveProperty('comments');
    expect(args).not.toHaveProperty('genre');
    expect(args).not.toHaveProperty('year');
    expect(Object.keys(args).sort()).toEqual(['path', 'title']);
  });

  // A present key is forwarded whatever its value: the rule this pins is
  // "absent stays absent", which is how a hidden field is kept out of the
  // write (S6). A null no longer means "clear it" (T5b) — it reaches the
  // engine as `None`, exactly like an absent key — so the dialog expresses a
  // clear through the `clear` list instead.
  it('forwards a present key even when its value is null', () => {
    expect(tagEditArgs({ path: '/m/0.flac' }, { comments: null })).toEqual({
      path: '/m/0.flac',
      comments: null,
    });
  });

  it('forwards the clear list and leaves the cleared fields without a value', () => {
    const args = tagEditArgs(
      { path: '/m/0.flac' },
      { title: 'X', clear: ['publisher', 'comments'] },
    );

    expect(args).toEqual({ path: '/m/0.flac', title: 'X', clear: ['publisher', 'comments'] });
    // The names in `clear` are never doubled as null values: over IPC both
    // would arrive as `None`, so only the list can say "empty this tag".
    expect(args).not.toHaveProperty('publisher');
    expect(args).not.toHaveProperty('comments');
  });

  it('carries the bulk target list instead of a path', () => {
    expect(tagEditArgs({ paths: ['/m/0.flac', '/m/1.flac'] }, { title: 'X', year: 1999 })).toEqual({
      paths: ['/m/0.flac', '/m/1.flac'],
      title: 'X',
      year: 1999,
    });
  });

  // Preserve: with every field visible the dialog still sends the fifteen it
  // always sent (same keys, same values, nulls included), so no caller's
  // payload changed — only patches that leave a field out are narrowed.
  it('forwards all fifteen fields of a full patch, nulls included', () => {
    const all = {
      title: 'T',
      artist: 'A',
      albumArtist: 'AA',
      album: 'Al',
      year: 1999,
      grouping: 'Gr',
      track: 1,
      trackTotal: 11,
      disc: 2,
      discTotal: 3,
      publisher: null,
      composer: 'C',
      conductor: null,
      genre: 'G',
      comments: null,
    };

    const args = tagEditArgs({ path: '/m/0.flac' }, all);

    expect(Object.keys(args).sort()).toEqual(['path', ...TAG_FIELD_KEYS].sort());
    expect(args).toEqual({ path: '/m/0.flac', ...all });
  });
});

