/**
 * localStorage key migration for 2.0.
 *
 * The prefix used to be `mbb.` (the project's old internal name); it is now
 * `gm.`. Values are copied once and the old key removed, so the theme, sort
 * order, open tabs, queue and every other preference survive the upgrade.
 *
 * An already-present `gm.` value always wins: a user who already ran 2.0 must
 * not have it overwritten by leftover keys from the previous version.
 */

const LEGACY_PREFIX = 'mbb.';
const PREFIX = 'gm.';

/** Move every legacy key to the new prefix. Safe to call on every start. */
export function migrateStoragePrefix(): void {
  try {
    const legacy: Array<[string, string]> = [];
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (key?.startsWith(LEGACY_PREFIX)) {
        legacy.push([key, localStorage.getItem(key) ?? '']);
      }
    }
    for (const [key, value] of legacy) {
      const next = PREFIX + key.slice(LEGACY_PREFIX.length);
      if (localStorage.getItem(next) === null) {
        localStorage.setItem(next, value);
      }
      localStorage.removeItem(key);
    }
  } catch {
    // Storage unavailable (private mode): there is nothing to migrate.
  }
}

/** Translate a key coming from an old backup bundle to the current prefix. */
export function modernKey(key: string): string {
  return key.startsWith(LEGACY_PREFIX) ? PREFIX + key.slice(LEGACY_PREFIX.length) : key;
}
