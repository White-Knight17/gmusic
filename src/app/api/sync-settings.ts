/**
 * The device-sync folder template, owned in one place.
 *
 * Preferences edits it and the row menu's "Enviar al dispositivo" reads it, so
 * the two entry points must agree on both the storage key and the default: a
 * copy of either in a second file drifts the first time one of them changes.
 */
export const SYNC_TEMPLATE_KEY = 'gm.syncTemplate';

/** MusicBee-style layout used until the user writes their own. */
export const DEFAULT_SYNC_TEMPLATE = '{album_artist}/{album}/{track} - {title}.{ext}';

/** The template the user configured, or the default when there is none yet. */
export const readSyncTemplate = (): string =>
  localStorage.getItem(SYNC_TEMPLATE_KEY) ?? DEFAULT_SYNC_TEMPLATE;

export const writeSyncTemplate = (value: string): void => {
  localStorage.setItem(SYNC_TEMPLATE_KEY, value);
};
