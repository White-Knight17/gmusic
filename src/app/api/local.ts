import { Injectable } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { tagEditArgs } from './tag-fields';
import type { TagField, TagSortField } from './tag-fields';

/** Snapshot of a background library scan. */
export interface ScanProgress {
  running: boolean;
  scanned: number;
  total: number;
  /** Walk still finding files: `total` grows and `scanned` is still zero. */
  counting?: boolean;
  failed: number;
  current: string;
  finished: boolean;
}

export interface LocalTrack {
  path: string;
  title: string;
  artist?: string | null;
  album?: string | null;
  duration: number;
  track?: number | null;
  year?: number | null;
  genre?: string | null;
  album_artist?: string | null;
  replay_gain?: number | null;
  album_replay_gain?: number | null;
  disc?: number | null;
  track_total?: number | null;
  disc_total?: number | null;
  publisher?: string | null;
  composer?: string | null;
  conductor?: string | null;
  comments?: string | null;
  grouping?: string | null;
}

/** One Inbox row: the file and whether it was already processed. */
export interface InboxEntry {
  track: LocalTrack;
  processed: boolean;
}

export interface LocalTrackRef {
  id: string;
  title: string;
  artist?: string | null;
  duration: number;
}

export interface LibraryStats {
  files: number;
  bytes: number;
  duration_secs: number;
}

export type LocalPlaylistMode = 'Local' | 'Server';

export interface LocalPlaylist {
  id: string;
  name: string;
  mode: LocalPlaylistMode;
  tracks: LocalTrackRef[];
}

/**
 * What an M3U/M3U8 import produced.
 *
 * `playlist` is null when no entry of the file still exists on disk: nothing is
 * created and the view explains it. `dropped` counts the entries that pointed
 * at a file the backend could not find.
 */
export interface ImportedM3u {
  playlist: LocalPlaylist | null;
  dropped: number;
}

export interface SmartRule {
  field: string;
  op: string;
  value: string;
}

export interface SmartPlaylist {
  id: string;
  name: string;
  filter: string;
  sort_key: string;
  sort_asc: boolean;
  rules: SmartRule[];
}

/** Local (device-side) playlists persisted by Rust in playlists.json. */
@Injectable({ providedIn: 'root' })
export class LocalPlaylistsApi {
  list(): Promise<LocalPlaylist[]> {
    return invoke('list_local_playlists');
  }

  save(name: string, mode: LocalPlaylistMode, tracks: LocalTrackRef[]): Promise<LocalPlaylist> {
    return invoke('save_local_playlist', { name, mode, tracks });
  }

  remove(id: string): Promise<boolean> {
    return invoke('delete_local_playlist', { id });
  }

  /** Append tracks to an existing playlist (MusicBee "add to playlist"). */
  append(id: string, tracks: LocalTrackRef[]): Promise<LocalPlaylist> {
    return invoke('append_local_playlist_tracks', { id, tracks });
  }

  removeTrack(id: string, index: number): Promise<void> {
    return invoke('remove_local_playlist_track', { id, index });
  }

  /**
   * Write one local playlist as an M3U8 file (absolute paths, `#EXTINF`), and
   * resolve to how many tracks it lists. Nothing else is written.
   */
  exportM3u(id: string, destination: string): Promise<number> {
    return invoke('export_playlist_m3u', { playlistId: id, destination });
  }

  /**
   * Create a new local playlist out of an M3U/M3U8 file. Entries whose file is
   * gone are dropped and counted; an existing playlist is never touched.
   */
  importM3u(source: string): Promise<ImportedM3u> {
    return invoke('import_playlist_m3u', { source });
  }

  listSmart(): Promise<SmartPlaylist[]> {
    return invoke('list_smart_playlists');
  }

  saveSmart(
    name: string,
    filter: string,
    sortKey: string,
    sortAsc: boolean,
    rules: SmartRule[] = [],
  ): Promise<SmartPlaylist> {
    return invoke('save_smart_playlist', { name, filter, sortKey, sortAsc, rules });
  }

  removeSmart(id: string): Promise<boolean> {
    return invoke('delete_smart_playlist', { id });
  }

  /** Update an existing smart playlist in place (id preserved). */
  updateSmart(
    id: string,
    name: string,
    filter: string,
    sortKey: string,
    sortAsc: boolean,
    rules: SmartRule[] = [],
  ): Promise<SmartPlaylist> {
    return invoke('update_smart_playlist', { id, name, filter, sortKey, sortAsc, rules });
  }

  /** Evaluate a smart playlist against the current local library. */
  runSmart(id: string): Promise<LocalTrack[]> {
    return invoke('run_smart_playlist', { id });
  }

  findDuplicates(): Promise<LocalTrack[][]> {
    return invoke('find_local_duplicates');
  }

  /** Start the folder watcher (idempotent from the Rust side). */
  watchLibrary(): Promise<void> {
    return invoke('watch_library');
  }
}

/** One row of a library page: the track, its stars and its group, if grouped. */
export interface PageRow {
  track: LocalTrack;
  rating: number;
  group: { label: string; is_start: boolean; count: number } | null;
}

export interface Page {
  rows: PageRow[];
  /** Matching rows in the whole library, not just this page. */
  total: number;
}

/**
 * A page request. Filters mirror `parseFilter`; `genres` arrives already
 * expanded through the genre hierarchy, and `group` is only `artist`/`album`
 * (genre labels depend on the hierarchy that lives in the frontend).
 */
export interface PageQuery {
  text?: string;
  title?: string;
  artist?: string;
  album?: string;
  genres?: string[];
  year?: string;
  /** The comparison after `rating:` (`4`, `>=4`, …). */
  rating?: string;
  sort?: 'title' | 'artist' | 'album' | 'duration' | 'rating';
  asc?: boolean;
  group?: 'artist' | 'album';
  offset?: number;
  limit?: number;
}

/** Local track ratings (Rust: ratings.rs, app-side JSON). */
@Injectable({ providedIn: 'root' })
export class LocalRatingsApi {
  all(): Promise<Record<string, number>> {
    return invoke('get_local_ratings');
  }

  /** 1-5 sets, 0 clears. */
  set(path: string, rating: number): Promise<number> {
    return invoke('set_local_rating', { path, rating });
  }
}

/** Filesystem actions on library files (Rust: file_ops.rs). */
@Injectable({ providedIn: 'root' })
export class LocalFilesApi {
  /** Open the containing folder in the desktop file manager. */
  reveal(path: string): Promise<void> {
    return invoke('reveal_local_track', { path });
  }

  /** Move files to the desktop trash. Returns (moved, failures). */
  trash(paths: string[]): Promise<[number, string[]]> {
    return invoke('trash_local_tracks', { paths });
  }

  /** Inbox: mark entries as processed (hidden from the list). */
  markProcessed(paths: string[]): Promise<number> {
    return invoke('mark_inbox_processed', { paths });
  }

  /** Inbox: put entries back; an empty list restores everything. */
  restoreProcessed(paths: string[] = []): Promise<number> {
    return invoke('restore_inbox_processed', { paths });
  }

  /** Inbox: the newest files in the library; processed ones only when asked. */
  inbox(limit = 50, includeProcessed = false): Promise<InboxEntry[]> {
    return invoke('inbox_entries', { limit, includeProcessed });
  }
}

/** One arbitrary tag item of a file: the tag's own name and its text value. */
export interface TagItemPair {
  name: string;
  value: string;
}

/**
 * The sort value a file already carries (Rust: `library::SortTags`).
 *
 * Answers the three Orden boxes' prefill. A field is absent when the file has
 * no override for it, so the catalog keeps deriving that key from the visible
 * value; the derived keys themselves are never answered.
 */
export interface TagSortValues {
  title?: string | null;
  artist?: string | null;
  album?: string | null;
}

/**
 * Tag editing on local files (Rust: tags_editor.rs).
 *
 * A field with a value is written. Every other field is left alone — **`null`
 * does not clear a tag**: Tauri turns both `null` and an absent argument into
 * `None`, which the engine reads as "do not touch this tag", so emptying a
 * field is expressed by naming it in `clear` instead.
 */
export interface TagPatchDto {
  title?: string | null;
  artist?: string | null;
  album?: string | null;
  genre?: string | null;
  albumArtist?: string | null;
  year?: number | null;
  track?: number | null;
  disc?: number | null;
  trackTotal?: number | null;
  discTotal?: number | null;
  publisher?: string | null;
  composer?: string | null;
  conductor?: string | null;
  comments?: string | null;
  grouping?: string | null;
  /**
   * The Orden values (S8). They are written into the file's own sort tags
   * (`TITLESORT`/`ARTISTSORT`/`ALBUMSORT`), and the library prefers them over
   * the key it derives from the displayed value. Absent means "leave the tag
   * alone"; emptying one goes through `clear` like every other field.
   */
  titleSort?: string | null;
  artistSort?: string | null;
  albumSort?: string | null;
  /**
   * Names of fixed fields to remove from the tag (T5b). Absent or empty removes
   * nothing; an unknown name is refused by the engine, never ignored. A field
   * sent both as a value and here keeps the value.
   */
  clear?: (TagField | TagSortField)[] | null;
  /**
   * Arbitrary tags to write (S7), as the Etiquetas tab lists them. Absent or
   * empty means "leave the file's own items alone"; a name one of the fifteen
   * fields owns is refused by the engine instead of written.
   */
  custom?: TagItemPair[] | null;
  /** Names to delete; absent or empty deletes nothing. */
  customRemove?: string[] | null;
}

/** Per-file summary of writing one cover into an album (Rust: tags_editor.rs). */
export interface CoverWriteSummary {
  /** Files the picture was written into. */
  written: number;
  /** Files that already carried artwork and were left untouched. */
  skipped: number;
  /** One `path: reason` line per file that could not be written. */
  failed: string[];
}

@Injectable({ providedIn: 'root' })
export class TagEditorApi {
  /** Write a patch into one file; see `tagEditArgs` for what is sent. */
  edit(path: string, patch: TagPatchDto): Promise<void> {
    return invoke('edit_local_track', tagEditArgs({ path }, patch));
  }

  /** Bulk variant: the same rule, one patch across many files. */
  editMany(paths: string[], patch: TagPatchDto): Promise<[number, string[]]> {
    return invoke('edit_local_tracks', tagEditArgs({ paths }, patch));
  }

  /**
   * The file's tag items the fifteen fixed fields do not own (S7).
   *
   * The Etiquetas tab lists exactly this answer and writes it back as `custom`,
   * so the names the dialog shows are the names the engine accepts.
   */
  tagItems(path: string): Promise<TagItemPair[]> {
    return invoke('local_tag_items', { path });
  }

  /**
   * The three sort values this file already carries (S8).
   *
   * The Orden tab seeds its boxes from this answer, so an override written
   * earlier is visible and emptying its box removes it by name. Absent means
   * the file has no override and the library keeps using its derived key.
   */
  tagSorts(path: string): Promise<TagSortValues> {
    return invoke('local_sort_tags', { path });
  }

  /**
   * Write one cover into every track of an album (user-initiated).
   *
   * `image` is the data URI the existing cover lookup (`download_cover`)
   * answers, so the view reuses that helper instead of adding a second client.
   * Rust refuses any path outside the configured music folders and reports,
   * per file, what was written, skipped (already had artwork) or failed.
   */
  writeAlbumCover(paths: string[], image: string): Promise<CoverWriteSummary> {
    return invoke('write_album_cover', { paths, image });
  }

  /**
   * Write one cover into these files; `replace` says "this is the cover now".
   *
   * Same all-or-nothing folder check and per-file summary as above, but the
   * caller decides the scope (one track or the whole album) and whether a file
   * that already has artwork is overwritten instead of skipped.
   */
  writeCovers(paths: string[], image: string, replace: boolean): Promise<CoverWriteSummary> {
    return invoke('write_covers', { paths, image, replace });
  }

  /** Remove the embedded picture; files without one count as skipped. */
  removeCovers(paths: string[]): Promise<CoverWriteSummary> {
    return invoke('remove_covers', { paths });
  }

  /**
   * Turn a picture the user picked in the file dialog into the data URI the
   * write commands take. Read only, and the type is sniffed from the bytes.
   */
  readCoverFile(path: string): Promise<string> {
    return invoke('read_cover_file', { path });
  }
}

/** Local-first library IPC commands (Rust side: commands.rs). */
@Injectable({ providedIn: 'root' })

export class LocalApi {
  async pickFolder(): Promise<string | null> {
    return (await open({ directory: true, multiple: false })) as string | null;
  }

  setFolder(folder: string): Promise<void> {
    return invoke('set_local_folder', { folder });
  }

  getFolder(): Promise<string | null> {
    return invoke('get_local_folder');
  }

  /** Every music folder (the legacy single folder is the fallback). */
  listFolders(): Promise<string[]> {
    return invoke('list_local_folders');
  }

  addFolder(folder: string): Promise<string[]> {
    return invoke('add_local_folder', { folder });
  }

  /** Start a background scan and return its initial progress (or null in mocks). */
  startScan(): Promise<ScanProgress | null> {
    return invoke('start_scan');
  }

  scanProgress(): Promise<ScanProgress | null> {
    return invoke('scan_progress');
  }

  cancelScan(): Promise<void> {
    return invoke('cancel_scan');
  }

  removeFolder(folder: string): Promise<string[]> {
    return invoke('remove_local_folder', { folder });
  }

  getStats(): Promise<LibraryStats> {
    return invoke('library_stats');
  }

  listTracks(): Promise<LocalTrack[]> {
    return invoke('list_local_tracks');
  }

  /** One page of the flat list, filtered/ordered/grouped by SQLite. */
  page(query: PageQuery): Promise<Page> {
    return invoke('library_page', { query });
  }

  playTrack(path: string, title: string, artist?: string): Promise<void> {
    return invoke('play_local_track', { path, title, artist: artist ?? null });
  }
}
