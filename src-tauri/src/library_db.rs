//! The library database.
//!
//! Why it exists: the library lived in a JSON file that was rewritten whole on
//! every scan and parsed whole on every start. That meant a 12 MB write per
//! scan, a 12 MB parse per start (and its garbage), no indexes, and every sort
//! and filter walking 18k objects in the webview.
//!
//! SQLite answers all of it with one change: rows are updated only when the
//! file's mtime or size changed ("this one moved"), sorting and filtering use
//! indexes, and the UI can ask for a page instead of the whole library. This is
//! the same shape MusicBee uses — a real DB behind the catalog — with a
//! standard engine instead of a private format.

use crate::library::{LocalTrack, SortTags};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The track columns every reader shares, in the order [`track_from_row`]
/// reads them. `page` appends its own columns after these.
const TRACK_COLUMNS: &str = "path, title, artist, album, duration, track_no, year, genre,
     album_artist, replay_gain, album_replay_gain, disc_no, track_total,
     disc_total, publisher, composer, conductor, comments, grouping";

/// The shared columns qualified with the `t.` alias `page` queries under.
fn qualified_track_columns() -> String {
    TRACK_COLUMNS
        .split(',')
        .map(|column| format!("t.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The join that brings the stars in. Ratings live in their own table (never in
/// the tags), so every query that filters, sorts or reads them joins here.
const RATINGS_JOIN: &str = "LEFT JOIN ratings r ON r.path = t.path";

/// One catalog row as the rest of the app knows it.
fn track_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalTrack> {
    Ok(LocalTrack {
        path: row.get(0)?,
        title: row.get(1)?,
        artist: row.get(2)?,
        album: row.get(3)?,
        duration: row.get::<_, i64>(4)? as u32,
        track: row.get::<_, Option<i64>>(5)?.map(|v| v as u32),
        year: row.get::<_, Option<i64>>(6)?.map(|v| v as u32),
        genre: row.get(7)?,
        album_artist: row.get(8)?,
        replay_gain: row.get(9)?,
        album_replay_gain: row.get(10)?,
        disc: row.get::<_, Option<i64>>(11)?.map(|v| v as u32),
        track_total: row.get::<_, Option<i64>>(12)?.map(|v| v as u32),
        disc_total: row.get::<_, Option<i64>>(13)?.map(|v| v as u32),
        publisher: row.get(14)?,
        composer: row.get(15)?,
        conductor: row.get(16)?,
        comments: row.get(17)?,
        grouping: row.get(18)?,
    })
}

/// One row: what the file looked like when its tags were read.
#[derive(Debug, Clone, PartialEq)]
pub struct Stamp {
    pub mtime_ns: u64,
    pub size: u64,
}

/// One file to write into the catalog: the row its tags produced, the stamp of
/// the version that produced it, and the sort tags the file carries.
///
/// The sort tags travel **beside** the row instead of inside [`LocalTrack`]: they
/// are an input to the ordering columns ([`sort_columns`]), never a column of
/// their own, and every other `LocalTrack` producer (organize, device sync,
/// playlists) would otherwise have to invent values it has no answer for.
#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub stamp: Stamp,
    pub track: LocalTrack,
    /// Empty fields mean "derive the key from the value itself" (S8).
    pub sort: SortTags,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tracks (
    path             TEXT PRIMARY KEY,
    mtime_ns         INTEGER NOT NULL,
    size             INTEGER NOT NULL,
    title            TEXT NOT NULL,
    -- Precomputed ordering keys: lowercase, accents stripped, so the database
    -- orders like the UI expects instead of by raw bytes.
    sort_title       TEXT NOT NULL DEFAULT '',
    sort_artist      TEXT NOT NULL DEFAULT '',
    sort_album       TEXT NOT NULL DEFAULT '',
    artist           TEXT,
    album            TEXT,
    album_artist     TEXT,
    genre            TEXT,
    duration         INTEGER NOT NULL DEFAULT 0,
    track_no         INTEGER,
    track_total      INTEGER,
    disc_no          INTEGER,
    disc_total       INTEGER,
    year             INTEGER,
    replay_gain      REAL,
    album_replay_gain REAL,
    publisher        TEXT,
    composer         TEXT,
    conductor        TEXT,
    comments         TEXT,
    grouping         TEXT
);
-- Raw columns stay indexed for the album/artist panels, which look them up.
CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_tracks_album_artist ON tracks(album_artist COLLATE NOCASE);
-- Owned by `ratings`, declared here too so a page can LEFT JOIN it on any
-- opened database (both CREATEs are IF NOT EXISTS).
CREATE TABLE IF NOT EXISTS ratings (
    path  TEXT PRIMARY KEY,
    stars INTEGER NOT NULL
);
";

/// Ordering key for text: lowercase with the diacritics removed.
///
/// SQLite compares bytes by default (`NOCASE` only folds ASCII), which would
/// order "Ñandú" after "Zorro" and put "Ámbar" last. The key is precomputed on
/// write so the query stays a plain index scan.
pub fn sort_key(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.to_lowercase()
        .nfd()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .collect()
}

/// The three ordering keys of one row: the file's own sort tag when it carries
/// one, the value itself otherwise.
///
/// The tag replaces the *input* of [`sort_key`], never the normalization: the
/// column is compared by SQLite, so it stays lowercase with the diacritics
/// removed either way. A file without sort tags takes the exact same path it
/// took before the Orden tab existed — same input, same key, byte for byte.
fn sort_columns(track: &LocalTrack, sort: &SortTags) -> (String, String, String) {
    let by_artist = track.album_artist.as_deref().or(track.artist.as_deref()).unwrap_or("");
    (
        sort_key(sort.title.as_deref().unwrap_or(&track.title)),
        sort_key(sort.artist.as_deref().unwrap_or(by_artist)),
        sort.album
            .as_deref()
            .or(track.album.as_deref())
            .map(sort_key)
            .unwrap_or_default(),
    )
}

/// The recorded directory set behind the startup quick check (schema v3).
///
/// One row per directory the last scan walked, with the `mtime_ns` that
/// directory had when its entries were listed and the device (`st_dev`) it
/// lives on. It is a cache, never user data: a full scan rebuilds it, and an
/// empty table only costs one walk.
///
/// `dev` is what tells a mounted disk from an **empty mountpoint**: an external
/// drive that was unmounted leaves the path behind, on the parent's device, so
/// the path alone (and even its mtime) cannot say "this is not the same tree".
const DIRS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS dirs (
    path     TEXT PRIMARY KEY,
    mtime_ns INTEGER NOT NULL,
    dev      INTEGER NOT NULL
);
";

/// The configured roots as the last **complete, unblocked** walk saw them
/// (schema v4).
///
/// This is the prune guard's identity, and it is written by nothing else. The
/// `dirs` cache above answers the startup quick check, but it is a *walk*
/// artifact: a pass that lists every directory yet must not prune (an empty
/// mountpoint, a root on another device) still walked, so writing `dirs` from
/// it is correct — and exactly why the guard cannot read its identity from
/// there. Holding the identity apart means a blocked pass or a `clear_dirs`
/// cannot destroy what the guard compares against.
const ROOTS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS roots (
    path     TEXT PRIMARY KEY,
    dev      INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    files    INTEGER NOT NULL
);
";

/// One directory as the last full scan recorded it: when its entries were last
/// listed, and which filesystem they were on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedDir {
    /// Directory modification time, nanoseconds since the epoch, read **before**
    /// the entries were listed.
    pub mtime_ns: i64,
    /// `MetadataExt::dev` of the directory: the identity of the filesystem it
    /// sits on.
    pub dev: u64,
}

/// One configured root as the last complete, unblocked walk recorded it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedRoot {
    /// The root's modification time, read before its entries were listed.
    pub mtime_ns: i64,
    /// `MetadataExt::dev` of the root: the disk it was on. The prune guard
    /// compares this against the device the path is on now.
    pub dev: u64,
    /// Audio files that walk found under the root.
    pub files: usize,
}

/// Current schema marker, written to `PRAGMA user_version`.
pub const SCHEMA_VERSION: i64 = 4;

/// Ordering indexes. Separate from the schema because an older database only
/// gains the sort columns during `migrate`, which runs after the tables exist.
const SORT_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS idx_tracks_sort_title ON tracks(sort_title);
CREATE INDEX IF NOT EXISTS idx_tracks_sort_artist
    ON tracks(sort_artist, sort_album, disc_no, track_no, sort_title);
CREATE INDEX IF NOT EXISTS idx_tracks_sort_album
    ON tracks(sort_album, disc_no, track_no, sort_title);
";

/// One row read back during the ordering-key backfill.
type BackfillRow = (String, String, Option<String>, Option<String>, Option<String>);

pub struct LibraryDb {
    conn: Connection,
}

impl LibraryDb {
    /// Open (or create) the library database at `path`.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("library dir: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("library db: {e}"))?;
        // WAL keeps a scan from blocking reads (the UI lists the library while
        // the scan writes) and survives a crash without losing the catalog.
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("library db wal: {e}"))?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| format!("library db sync: {e}"))?;
        conn.execute_batch(SCHEMA)
            .map_err(|e| format!("library schema: {e}"))?;
        let db = Self { conn };
        db.migrate()?;
        db.conn
            .execute_batch(SORT_INDEXES)
            .map_err(|e| format!("library indexes: {e}"))?;
        Ok(db)
    }


    /// Bring an older database up to the current shape.
    ///
    /// `PRAGMA user_version` is the marker. Each step owns its work and writes
    /// its own version at the end, so a database that already carries a version
    /// is left untouched (a second open of a current file does nothing at all).
    fn migrate(&self) -> Result<(), String> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap_or(0);
        if version < 2 {
            self.migrate_to_v2()?;
        }
        if version < 3 {
            self.migrate_to_v3()?;
        }
        if version < 4 {
            self.migrate_to_v4()?;
        }
        Ok(())
    }

    /// v1 → v2: the ordering keys, added and filled in one pass, so the order is
    /// correct on the first query instead of after a rescan.
    fn migrate_to_v2(&self) -> Result<(), String> {
        let has_column = |name: &str| -> bool {
            let mut stmt = match self
                .conn
                .prepare("SELECT name FROM pragma_table_info('tracks')")
            {
                Ok(stmt) => stmt,
                Err(_) => return false,
            };
            let names: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default();
            names.iter().any(|column| column == name)
        };
        for column in ["sort_title", "sort_artist", "sort_album"] {
            if !has_column(column) {
                self.conn
                    .execute(&format!("ALTER TABLE tracks ADD COLUMN {column} TEXT NOT NULL DEFAULT ''"), [])
                    .map_err(|e| format!("library schema upgrade: {e}"))?;
            }
        }
        // v2 recomputes the artist key too: it follows `album_artist` when the
        // tag has one, which is exactly what the group label shows.
        // path, title, artist, album_artist, album: one row of the backfill.
        let mut rows: Vec<BackfillRow> = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT path, title, artist, album_artist, album FROM tracks")
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
                })
                .map_err(|e| e.to_string())?;
            for row in mapped.flatten() {
                rows.push(row);
            }
        }
        if !rows.is_empty() {
            let tx = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
            {
                let mut stmt = tx
                    .prepare("UPDATE tracks SET sort_title = ?2, sort_artist = ?3, sort_album = ?4 WHERE path = ?1")
                    .map_err(|e| e.to_string())?;
                for (path, title, artist, album_artist, album) in &rows {
                    let by_artist = album_artist.as_deref().or(artist.as_deref()).unwrap_or("");
                    stmt.execute(rusqlite::params![
                        path,
                        sort_key(title),
                        sort_key(by_artist),
                        album.as_deref().map(sort_key).unwrap_or_default(),
                    ])
                    .map_err(|e| e.to_string())?;
                }
            }
            tx.commit().map_err(|e| e.to_string())?;
        }
        self.conn
            .pragma_update(None, "user_version", 2)
            .map_err(|e| e.to_string())
    }

    /// v2 → v3: the recorded directory set behind the startup quick check.
    ///
    /// An **additive** change per `docs/DB-MIGRATIONS.md`: the table is created
    /// and the marker written in one transaction, existing rows (and therefore
    /// the stars) are untouched, a v2 binary simply ignores the table, and
    /// because the table starts empty the first start after the upgrade takes
    /// the full walk that fills it.
    fn migrate_to_v3(&self) -> Result<(), String> {
        let tx = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(DIRS_TABLE)
            .map_err(|e| format!("library schema upgrade: {e}"))?;
        tx.pragma_update(None, "user_version", 3)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// v3 → v4: the root identity behind the prune guard.
    ///
    /// `dirs` is **dropped and recreated** instead of altered. The v3 marker was
    /// written by a build whose `dirs` had no `dev` column, so a v3 file cannot
    /// be told from a current one by the marker: reading such a table fails
    /// (`no such column: dev`) on every pass, which leaves the guard permanently
    /// blocked and the catalog no longer following the disk. `dirs` is a
    /// rebuildable cache (one full walk refills it), so rebuilding it is the
    /// whole fix; `roots` is created empty for the next complete walk. The
    /// tracks and the stars are untouched, which keeps the change non-breaking.
    fn migrate_to_v4(&self) -> Result<(), String> {
        let tx = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch("DROP TABLE IF EXISTS dirs;")
            .map_err(|e| format!("library schema upgrade: {e}"))?;
        tx.execute_batch(DIRS_TABLE)
            .map_err(|e| format!("library schema upgrade: {e}"))?;
        tx.execute_batch(ROOTS_TABLE)
            .map_err(|e| format!("library schema upgrade: {e}"))?;
        // `roots` starts empty, so the first start after the upgrade cannot
        // compare devices: guard (d) still covers an empty root, and the first
        // complete unblocked walk writes the identity.
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// The directories the last full scan walked, with the `mtime_ns` and the
    /// `dev` each one had when its entries were listed.
    ///
    /// Empty means "no history": a fresh database, or the first start after the
    /// v3 upgrade. The quick check reads that as "walk, do not answer from here".
    pub fn dirs(&self) -> Result<HashMap<String, RecordedDir>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, mtime_ns, dev FROM dirs")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    RecordedDir {
                        mtime_ns: row.get::<_, i64>(1)?,
                        dev: row.get::<_, i64>(2)? as u64,
                    },
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        for row in rows {
            let (path, dir) = row.map_err(|e| e.to_string())?;
            out.insert(path, dir);
        }
        Ok(out)
    }

    /// Replace the recorded directory set with what a full scan actually walked.
    ///
    /// Whole-set replacement, never a merge: the quick check asks whether every
    /// recorded directory is still the same, so a directory that disappeared has
    /// to leave the table or the next start would never take the full walk
    /// again. One transaction, so a half-written set can never be read as
    /// "unchanged".
    pub fn replace_dirs(&mut self, dirs: &[(String, RecordedDir)]) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM dirs", []).map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare("INSERT OR REPLACE INTO dirs (path, mtime_ns, dev) VALUES (?1, ?2, ?3)")
                .map_err(|e| e.to_string())?;
            for (path, dir) in dirs {
                stmt.execute(params![path, dir.mtime_ns, dir.dev as i64])
                    .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Forget the recorded directories.
    ///
    /// Called after a walk that could not list every directory: a set that never
    /// saw those subtrees must not become the answer the next start trusts, or
    /// the catalog it serves stays short even after the directories come back.
    /// The next start then pays one full walk, which rebuilds the set.
    pub fn clear_dirs(&mut self) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM dirs", [])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// The configured roots as the last complete, unblocked walk recorded them.
    ///
    /// Empty means "no identity yet" (a fresh database, or the first start
    /// after the v4 upgrade). The guard then has only its other conditions; a
    /// complete unblocked walk fills it.
    pub fn roots(&self) -> Result<HashMap<String, RecordedRoot>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, dev, mtime_ns, files FROM roots")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    RecordedRoot {
                        dev: row.get::<_, i64>(1)? as u64,
                        mtime_ns: row.get::<_, i64>(2)?,
                        files: row.get::<_, i64>(3)? as usize,
                    },
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        for row in rows {
            let (path, root) = row.map_err(|e| e.to_string())?;
            out.insert(path, root);
        }
        Ok(out)
    }

    /// Replace the recorded root identity with what a complete, unblocked walk
    /// saw.
    ///
    /// Whole-set replacement in one transaction, for the same reason as
    /// [`Self::replace_dirs`]: a root that left the configuration has to leave
    /// the table, and a half-written set must never be read as an identity.
    pub fn replace_roots(&mut self, roots: &[(String, RecordedRoot)]) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM roots", []).map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO roots (path, dev, mtime_ns, files) VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(|e| e.to_string())?;
            for (path, root) in roots {
                stmt.execute(params![path, root.dev as i64, root.mtime_ns, root.files as i64])
                    .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// How many catalog rows sit under a directory path prefix (itself
    /// included).
    ///
    /// The prune guard asks it about a root that suddenly holds no files: rows
    /// under it are what an unmounted disk would lose, so their existence is
    /// the difference between "empty folder" and "the disk is not here".
    ///
    /// The separator is appended here, once, and never doubled: a prefix that
    /// already ends with one (the filesystem root) would otherwise build `//`,
    /// which matches no path and reads as "the catalog knows nothing about this
    /// root" — the way a trailing slash in the configuration defeated the guard.
    pub fn count_under(&self, prefix: &str) -> Result<usize, String> {
        let dir_prefix = if prefix.ends_with('/') {
            prefix.to_owned()
        } else {
            format!("{prefix}/")
        };
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM tracks
                 WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2",
                params![prefix, dir_prefix],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count as usize)
            .map_err(|e| e.to_string())
    }

    /// Every known file with the stamp of the version whose tags we hold.
    pub fn stamps(&self) -> Result<HashMap<String, Stamp>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, mtime_ns, size FROM tracks")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Stamp {
                        mtime_ns: row.get::<_, i64>(1)? as u64,
                        size: row.get::<_, i64>(2)? as u64,
                    },
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        for row in rows {
            let (path, stamp) = row.map_err(|e| e.to_string())?;
            out.insert(path, stamp);
        }
        Ok(out)
    }

    /// Write the tracks whose tags were (re)read, in one transaction.
    pub fn upsert(&mut self, entries: &[CatalogEntry]) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO tracks (path, mtime_ns, size, title, artist, album, album_artist,
                        genre, duration, track_no, track_total, disc_no, disc_total, year,
                        replay_gain, album_replay_gain, publisher, composer, conductor, comments, grouping,
                        sort_title, sort_artist, sort_album)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21,
                        ?22, ?23, ?24)
                     ON CONFLICT(path) DO UPDATE SET
                        mtime_ns = excluded.mtime_ns, size = excluded.size, title = excluded.title,
                        artist = excluded.artist, album = excluded.album,
                        album_artist = excluded.album_artist, genre = excluded.genre,
                        duration = excluded.duration, track_no = excluded.track_no,
                        track_total = excluded.track_total, disc_no = excluded.disc_no,
                        disc_total = excluded.disc_total, year = excluded.year,
                        replay_gain = excluded.replay_gain,
                        album_replay_gain = excluded.album_replay_gain,
                        publisher = excluded.publisher, composer = excluded.composer,
                        conductor = excluded.conductor, comments = excluded.comments,
                        grouping = excluded.grouping, sort_title = excluded.sort_title,
                        sort_artist = excluded.sort_artist, sort_album = excluded.sort_album",
                )
                .map_err(|e| e.to_string())?;
            for entry in entries {
                let (stamp, track) = (&entry.stamp, &entry.track);
                let (sort_title, sort_artist, sort_album) = sort_columns(track, &entry.sort);
                stmt.execute(params![
                    track.path,
                    stamp.mtime_ns as i64,
                    stamp.size as i64,
                    track.title,
                    track.artist,
                    track.album,
                    track.album_artist,
                    track.genre,
                    track.duration as i64,
                    track.track.map(|v| v as i64),
                    track.track_total.map(|v| v as i64),
                    track.disc.map(|v| v as i64),
                    track.disc_total.map(|v| v as i64),
                    track.year.map(|v| v as i64),
                    track.replay_gain,
                    track.album_replay_gain,
                    track.publisher,
                    track.composer,
                    track.conductor,
                    track.comments,
                    track.grouping,
                    sort_title,
                    sort_artist,
                    sort_album,
                ])
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Forget files that are no longer on disk.
    pub fn remove_missing(&mut self, keep: &HashSet<String>) -> Result<usize, String> {
        let known: Vec<String> = self
            .stamps()?
            .into_keys()
            .filter(|path| !keep.contains(path))
            .collect();
        if known.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare("DELETE FROM tracks WHERE path = ?1")
                .map_err(|e| e.to_string())?;
            for path in &known {
                stmt.execute([path]).map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(known.len())
    }

    /// The whole library, ordered for the flat list.
    pub fn all(&self) -> Result<Vec<LocalTrack>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {TRACK_COLUMNS} FROM tracks ORDER BY title COLLATE NOCASE"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], track_from_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// The newest files in the catalog, first newest.
    ///
    /// The Inbox reads the catalog instead of walking the disk: the scan
    /// already stores each file's mtime, and a folder walk per view open would
    /// re-tag 18k files to answer a question the database already knows.
    /// `hidden` are the paths the user marked as processed (SQL `NOT IN`, so a
    /// list of already-seen files cannot crowd out the fresh ones).
    pub fn recent(&self, hidden: &[String], limit: usize) -> Result<Vec<LocalTrack>, String> {
        let (filter, params) = if hidden.is_empty() {
            (String::new(), Vec::new())
        } else {
            let marks = vec!["?"; hidden.len()].join(", ");
            (
                format!("WHERE path NOT IN ({marks})"),
                hidden.to_vec(),
            )
        };
        let sql = format!(
            "SELECT {TRACK_COLUMNS} FROM tracks {filter}
             ORDER BY mtime_ns DESC, sort_title LIMIT ?"
        );
        let mut all: Vec<String> = params;
        all.push(limit.to_string());
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(all.iter()), track_from_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    #[cfg(test)]
    pub fn count(&self) -> Result<usize, String> {
        self.conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get::<_, i64>(0))
            .map(|n| n as usize)
            .map_err(|e| e.to_string())
    }

    /// Adopt the legacy JSON cache once, so the first run after the switch does
    /// not have to read every tag again.
    pub fn import_legacy(&mut self, entries: &[crate::library::CachedTrack]) -> Result<usize, String> {
        // The legacy cache only ever carried the catalog row: no sort tags to
        // carry over, so every key is derived exactly as it was then.
        let pending: Vec<CatalogEntry> = entries
            .iter()
            .map(|entry| CatalogEntry {
                stamp: Stamp {
                    mtime_ns: entry.mtime_ns,
                    size: entry.size,
                },
                track: entry.track.clone(),
                sort: SortTags::default(),
            })
            .collect();
        let count = pending.len();
        self.upsert(&pending)?;
        Ok(count)
    }
}


/// Sort order for a page of the flat list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Title,
    Artist,
    Album,
    Duration,
    Rating,
}

impl SortKey {
    /// Column expression; unrated tracks sort as zero stars, like the UI does.
    fn expression(self) -> &'static str {
        match self {
            SortKey::Title => "t.sort_title",
            SortKey::Artist => "t.sort_artist",
            SortKey::Album => "t.sort_album",
            SortKey::Duration => "t.duration",
            SortKey::Rating => "COALESCE(r.stars, 0)",
        }
    }
}

/// What the flat list asks for. Every field mirrors `parseFilter` in the
/// frontend: substring, case-insensitive, `year` compared as text.
/// Grouping the flat list asks SQL for. Genre is deliberately absent: its
/// label comes from the editable hierarchy that only the frontend knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    Artist,
    Album,
}

impl GroupBy {
    /// Text shown in the separator.
    fn label(self) -> &'static str {
        match self {
            GroupBy::Artist => "COALESCE(t.album_artist, t.artist, '')",
            GroupBy::Album => "COALESCE(t.album, '')",
        }
    }

    /// Normalized key the separator is ordered by.
    fn sort(self) -> &'static str {
        match self {
            GroupBy::Artist => "t.sort_artist",
            GroupBy::Album => "t.sort_album",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PageQuery {
    /// Free text, matched against title, artist, album and the file path.
    pub text: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Already expanded through the genre hierarchy by the caller, so a parent
    /// genre also matches its children.
    pub genres: Vec<String>,
    pub year: Option<String>,
    /// The comparison after `rating:` (`4`, `>=4`, …), as `splitFilter` in the
    /// frontend hands it over. Parsed by [`rating_filter`], which mirrors
    /// `api/filter.ts` so both paths select the same rows.
    pub rating: Option<String>,
    pub sort: Option<SortKey>,
    pub asc: bool,
    /// Group the page like the table's separators do.
    pub group: Option<GroupBy>,
    pub offset: usize,
    pub limit: usize,
}

/// The comparison a `rating:` filter asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatingOp {
    Equals,
    AtLeast,
    Above,
    AtMost,
    Below,
    /// The value was not a number: matches nothing, on both paths.
    Never,
}

impl RatingOp {
    /// SQL operator; `Never` never reaches [`RatingFilter::clause`].
    fn operator(self) -> &'static str {
        match self {
            RatingOp::Equals | RatingOp::Never => "=",
            RatingOp::AtLeast => ">=",
            RatingOp::Above => ">",
            RatingOp::AtMost => "<=",
            RatingOp::Below => "<",
        }
    }
}

/// A parsed `rating:` token: the operator and the stars it compares against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatingFilter {
    pub op: RatingOp,
    pub stars: i64,
}

impl RatingFilter {
    /// The SQL clause and the value it binds, or `None` for the value an
    /// unparsable token produces (`1 = 0` stands alone, it binds nothing).
    fn clause(self) -> (&'static str, Option<i64>) {
        match self.op {
            RatingOp::Never => ("1 = 0", None),
            op => (op.operator(), Some(self.stars)),
        }
    }
}

/// Parse what follows `rating:` in the filter box.
///
/// The grammar is the one `matchesRating` in `api/filter.ts` implements, and it
/// has to stay that way: `rating:4` is exactly four stars, `rating:>=4`,
/// `rating:>4`, `rating:<=4` and `rating:<4` compare numerically. Unrated is
/// zero stars on both sides (`COALESCE(r.stars, 0)` here, `rating ?? 0` there)
/// and a value that is not a number matches nothing on both sides, so the flat
/// list and the in-memory views cannot disagree.
pub fn rating_filter(expression: &str) -> RatingFilter {
    let trimmed = expression.trim();
    let (op, digits) = [
        (">=", RatingOp::AtLeast),
        ("<=", RatingOp::AtMost),
        (">", RatingOp::Above),
        ("<", RatingOp::Below),
        ("=", RatingOp::Equals),
    ]
    .iter()
    .find_map(|(prefix, op)| trimmed.strip_prefix(prefix).map(|rest| (*op, rest)))
    .unwrap_or((RatingOp::Equals, trimmed));
    match digits.parse::<i64>() {
        Ok(stars) => RatingFilter { op, stars },
        Err(_) => RatingFilter {
            op: RatingOp::Never,
            stars: 0,
        },
    }
}

/// Group a row belongs to, as the separator needs it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PageGroup {
    pub label: String,
    /// True when this row starts the group: computed with `LAG` over the full
    /// ordering, so a page that begins mid-group does not repeat the header.
    pub is_start: bool,
    /// Rows in the whole group, not just in this page.
    pub count: usize,
}

/// One row of a page, with the stars that live in their own table.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PageRow {
    pub track: LocalTrack,
    pub rating: u8,
    pub group: Option<PageGroup>,
}

/// A page plus the total matching rows, so the caller can size its scrollbar
/// without asking for everything.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Page {
    pub rows: Vec<PageRow>,
    pub total: usize,
}

impl LibraryDb {
    /// One page of the flat list, filtered and ordered in SQL.
    ///
    /// This is what keeps 18k rows out of the webview: the caller asks for what
    /// it paints, and the database uses its indexes instead of the JS heap.
    pub fn page(&self, query: &PageQuery) -> Result<Page, String> {
        let mut clauses: Vec<String> = Vec::new();
        let mut params: Vec<rusqlite::types::Value> = Vec::new();

        for token in query.text.split_whitespace() {
            let needle = format!("%{}%", token.to_lowercase());
            clauses.push(
                "(lower(t.title) LIKE ? OR COALESCE(lower(t.artist), '') LIKE ?
                  OR COALESCE(lower(t.album), '') LIKE ? OR lower(t.path) LIKE ?)"
                    .into(),
            );
            for _ in 0..4 {
                params.push(needle.clone().into());
            }
        }
        let mut field = |column: &str, value: &Option<String>| {
            if let Some(value) = value {
                clauses.push(format!("COALESCE(lower({column}), '') LIKE ?"));
                params.push(format!("%{}%", value.to_lowercase()).into());
            }
        };
        field("t.title", &query.title);
        field("t.artist", &query.artist);
        field("t.album", &query.album);
        field("CAST(t.year AS TEXT)", &query.year);

        if let Some(expressions) = &query.rating {
            // Numeric, never `LIKE %text%`: the stars come from the join. One
            // clause per occurrence, all of them ANDed, exactly like
            // `parseFilter` does with every `rating:` token in the text.
            for expression in expressions.split_whitespace() {
                let (clause, stars) = rating_filter(expression).clause();
                match stars {
                    Some(stars) => {
                        clauses.push(format!("COALESCE(r.stars, 0) {clause} ?"));
                        params.push(stars.into());
                    }
                    None => clauses.push(clause.into()),
                }
            }
        }

        if !query.genres.is_empty() {
            // Exact match against the expanded set, not `LIKE %genre%`: the
            // hierarchy matches a genre or its parent, so `Rock` must not pull
            // `Rockabilly` in. This mirrors `matchesHierarchy` on the other side.
            let placeholders = vec!["lower(COALESCE(t.genre, '')) = ?"; query.genres.len()]
                .join(" OR ");
            clauses.push(format!("({placeholders})"));
            for genre in &query.genres {
                params.push(genre.trim().to_lowercase().into());
            }
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };

        let total: usize = self
            .conn
            .query_row(
                // The join is the same one the page reads: a `rating:` clause
                // mentions `r.stars`, so the count cannot skip it. A LEFT JOIN
                // on the ratings primary key cannot duplicate a row.
                &format!("SELECT COUNT(*) FROM tracks t {RATINGS_JOIN} {where_sql}"),
                rusqlite::params_from_iter(params.iter()),
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count as usize)
            .map_err(|e| e.to_string())?;

        let order = match (query.group, query.sort) {
            // Inside a group MusicBee orders by disc and track, never by the
            // flat list's sort.
            (Some(group), _) => format!(
                "ORDER BY {}, t.sort_album, t.disc_no, t.track_no, t.sort_title",
                group.sort()
            ),
            (None, Some(key)) => format!(
                "ORDER BY {} {}, t.sort_title",
                key.expression(),
                if query.asc { "ASC" } else { "DESC" }
            ),
            (None, None) => "ORDER BY t.sort_title".to_string(),
        };

        // Window functions run over the whole result set before LIMIT, so the
        // first row of a page still knows whether it opens its group and how
        // big that group is.
        let (group_columns, group_select) = match query.group {
            Some(group) => (
                format!(
                    ", {} AS group_label,
                       LAG({}) OVER ({order}) AS prev_label,
                       COUNT(*) OVER (PARTITION BY {}) AS group_count",
                    group.label(),
                    group.label(),
                    group.label()
                ),
                true,
            ),
            None => (String::new(), false),
        };

        let sql = format!(
            "SELECT {columns}, COALESCE(r.stars, 0){group_columns}
             FROM tracks t {RATINGS_JOIN}
             {where_sql} {order} LIMIT ? OFFSET ?",
            columns = qualified_track_columns(),
        );

        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let mut all: Vec<rusqlite::types::Value> = params;
        all.push((query.limit as i64).into());
        all.push((query.offset as i64).into());
        let rows = stmt
            .query_map(rusqlite::params_from_iter(all.iter()), |row| {
                let group = if group_select {
                    let label: String = row.get(20)?;
                    let previous: Option<String> = row.get(21)?;
                    let count: i64 = row.get(22)?;
                    Some(PageGroup {
                        is_start: previous.as_deref() != Some(label.as_str()),
                        label,
                        count: count as usize,
                    })
                } else {
                    None
                };
                Ok(PageRow {
                    group,
                    rating: row.get::<_, i64>(19)? as u8,
                    track: track_from_row(row)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(Page { rows: out, total })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, artist: &str, album: &str, title: &str) -> LocalTrack {
        LocalTrack {
            path: path.into(),
            title: title.into(),
            artist: Some(artist.into()),
            album: Some(album.into()),
            duration: 200,
            track: Some(1),
            year: Some(2020),
            genre: Some("J-Pop".into()),
            album_artist: Some(artist.into()),
            replay_gain: Some(-7.5),
            album_replay_gain: None,
            disc: Some(1),
            track_total: Some(12),
            disc_total: Some(2),
            publisher: Some("Aniplex".into()),
            composer: None,
            conductor: None,
            comments: Some("live".into()),
            grouping: None,
        }
    }

    fn db() -> (tempfile::TempDir, LibraryDb) {
        let dir = tempfile::tempdir().unwrap();
        let db = LibraryDb::open(&dir.path().join("library.db")).unwrap();
        (dir, db)
    }

    /// One catalog entry with no sort tags: every ordering key is derived from
    /// the row, which is what every file without sort tags must keep doing.
    fn row(stamp: Stamp, track: LocalTrack) -> CatalogEntry {
        CatalogEntry {
            stamp,
            track,
            sort: SortTags::default(),
        }
    }

    /// The three ordering keys the catalog holds for one path.
    fn keys(db: &LibraryDb, path: &str) -> (String, String, String) {
        db.conn
            .query_row(
                "SELECT sort_title, sort_artist, sort_album FROM tracks WHERE path = ?1",
                [path],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
    }


    fn seed(db: &mut LibraryDb) {
        let stamp = Stamp { mtime_ns: 1, size: 1 };
        let rows = [
            ("/m/1.flac", "Ado", "Best", "Usseewa", 200, Some("J-Pop"), Some(2020)),
            ("/m/2.flac", "Ado", "Best", "Gira Gira", 190, Some("J-Pop"), Some(2020)),
            ("/m/3.flac", "AC/DC", "High Voltage", "TNT", 210, Some("Rock"), Some(1975)),
            ("/m/4.flac", "AC/DC", "Dirty Deeds", "Jailbreak", 220, Some("Rock"), Some(1976)),
            ("/m/5.flac", "Aniplex", "Fullmetal", "Melissa", 260, Some("Anime"), Some(2012)),
        ];
        let entries: Vec<CatalogEntry> = rows
            .iter()
            .map(|(path, artist, album, title, duration, genre, year)| {
                let mut track = track(path, artist, album, title);
                track.duration = *duration;
                track.genre = genre.map(|g| g.to_string());
                track.year = *year;
                row(stamp.clone(), track)
            })
            .collect();
        db.upsert(&entries).unwrap();
    }


    /// The schema marker of an open database.
    fn version(db: &LibraryDb) -> i64 {
        db.conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    fn has_table(db: &LibraryDb, name: &str) -> bool {
        db.conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [name],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
            > 0
    }

    /// S5 / F: a v2 database is upgraded in place.
    ///
    /// It is built with the v2 schema (sort columns already there, no `dirs`),
    /// carrying a real track and a real rating, because the whole point of a
    /// non-breaking add is that the rows the user cannot regenerate survive it.
    #[test]
    fn a_version_two_database_gains_the_directory_table_and_keeps_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE tracks (
                    path TEXT PRIMARY KEY, mtime_ns INTEGER NOT NULL, size INTEGER NOT NULL,
                    title TEXT NOT NULL, sort_title TEXT NOT NULL DEFAULT '',
                    sort_artist TEXT NOT NULL DEFAULT '', sort_album TEXT NOT NULL DEFAULT '',
                    artist TEXT, album TEXT, album_artist TEXT, genre TEXT,
                    duration INTEGER NOT NULL DEFAULT 0, track_no INTEGER, track_total INTEGER,
                    disc_no INTEGER, disc_total INTEGER, year INTEGER, replay_gain REAL,
                    album_replay_gain REAL, publisher TEXT, composer TEXT, conductor TEXT,
                    comments TEXT, grouping TEXT);
                 CREATE TABLE ratings (path TEXT PRIMARY KEY, stars INTEGER NOT NULL);
                 INSERT INTO tracks (path, mtime_ns, size, title, artist, album, sort_title)
                 VALUES ('/m/n.flac', 1, 1, 'Ñandú', 'Ado', 'Best', 'nandu');
                 INSERT INTO ratings (path, stars) VALUES ('/m/n.flac', 4);
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        }

        let db = LibraryDb::open(&path).unwrap();

        assert_eq!(version(&db), 4, "the marker moves to 4");
        assert!(has_table(&db, "dirs"), "the walk cache is created");
        assert!(has_table(&db, "roots"), "the root identity is created");
        assert_eq!(db.count().unwrap(), 1, "the track survives");
        assert_eq!(db.all().unwrap()[0].title, "Ñandú");
        let stars: i64 = db
            .conn
            .query_row("SELECT stars FROM ratings WHERE path = '/m/n.flac'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stars, 4, "the stars are untouched");
        assert!(db.dirs().unwrap().is_empty(), "it starts empty: the next start walks");
        assert!(db.roots().unwrap().is_empty(), "the first walk records the identity");
    }

    /// The shape the previous v3 build wrote: `dirs` without `dev`, on the same
    /// marker the new build used. A v3 file cannot be told from a current one by
    /// the marker, so the upgrade rebuilds `dirs` (it is a cache) instead of
    /// trusting a shape it cannot know.
    #[test]
    fn a_version_three_database_without_the_device_column_is_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE tracks (
                    path TEXT PRIMARY KEY, mtime_ns INTEGER NOT NULL, size INTEGER NOT NULL,
                    title TEXT NOT NULL, sort_title TEXT NOT NULL DEFAULT '',
                    sort_artist TEXT NOT NULL DEFAULT '', sort_album TEXT NOT NULL DEFAULT '',
                    artist TEXT, album TEXT, album_artist TEXT, genre TEXT,
                    duration INTEGER NOT NULL DEFAULT 0, track_no INTEGER, track_total INTEGER,
                    disc_no INTEGER, disc_total INTEGER, year INTEGER, replay_gain REAL,
                    album_replay_gain REAL, publisher TEXT, composer TEXT, conductor TEXT,
                    comments TEXT, grouping TEXT);
                 CREATE TABLE ratings (path TEXT PRIMARY KEY, stars INTEGER NOT NULL);
                 CREATE TABLE dirs (path TEXT PRIMARY KEY, mtime_ns INTEGER NOT NULL);
                 INSERT INTO tracks (path, mtime_ns, size, title, artist, album, sort_title)
                 VALUES ('/m/n.flac', 1, 1, 'Ñandú', 'Ado', 'Best', 'nandu');
                 INSERT INTO ratings (path, stars) VALUES ('/m/n.flac', 4);
                 INSERT INTO dirs VALUES ('/m', 1);
                 PRAGMA user_version = 3;",
            )
            .unwrap();
        }

        let db = LibraryDb::open(&path).unwrap();

        assert_eq!(version(&db), 4);
        assert!(
            db.dirs().unwrap().is_empty(),
            "the stale cache is rebuilt, so reading it works and starts empty"
        );
        assert!(db.roots().unwrap().is_empty(), "the identity starts empty too");
        assert_eq!(db.count().unwrap(), 1, "the track survives");
        let stars: i64 = db
            .conn
            .query_row("SELECT stars FROM ratings WHERE path = '/m/n.flac'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stars, 4, "the stars are untouched");
    }

    #[test]
    fn a_current_version_database_opens_without_migrating_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let mut db = LibraryDb::open(&path).unwrap();
            assert_eq!(version(&db), 4);
            db.replace_dirs(&[("/m".to_string(), RecordedDir { mtime_ns: 42, dev: 7 })])
                .unwrap();
            db.replace_roots(&[(
                "/m".to_string(),
                RecordedRoot { dev: 7, mtime_ns: 42, files: 3 },
            )])
            .unwrap();
        }

        let db = LibraryDb::open(&path).unwrap();

        assert_eq!(
            db.dirs().unwrap(),
            HashMap::from([("/m".to_string(), RecordedDir { mtime_ns: 42, dev: 7 })]),
            "the recorded directory survives the reopen"
        );
        assert_eq!(
            db.roots().unwrap(),
            HashMap::from([(
                "/m".to_string(),
                RecordedRoot { dev: 7, mtime_ns: 42, files: 3 }
            )]),
            "the recorded root identity survives the reopen"
        );
        assert_eq!(version(&db), 4);
    }

    #[test]
    fn replacing_the_recorded_directories_drops_the_ones_no_longer_walked() {
        let (_dir, mut db) = db();
        let first = RecordedDir { mtime_ns: 1, dev: 5 };
        let second = RecordedDir { mtime_ns: 2, dev: 5 };
        db.replace_dirs(&[("/m".to_string(), first), ("/m/album".to_string(), second)])
            .unwrap();
        let root = RecordedRoot { dev: 5, mtime_ns: 1, files: 2 };
        db.replace_roots(&[("/m".to_string(), root)]).unwrap();
        assert_eq!(db.dirs().unwrap().len(), 2);

        let walked_again = RecordedDir { mtime_ns: 3, dev: 5 };
        db.replace_dirs(&[("/m".to_string(), walked_again)]).unwrap();
        db.replace_roots(&[("/other".to_string(), root)]).unwrap();

        assert_eq!(
            db.dirs().unwrap(),
            HashMap::from([("/m".to_string(), walked_again)])
        );
        assert_eq!(
            db.roots().unwrap(),
            HashMap::from([("/other".to_string(), root)]),
            "a root that left the configuration leaves the identity"
        );
    }

    /// The two questions the prune guard asks the catalog: which rows sit under
    /// a directory prefix, and how to forget the recorded directories without
    /// losing the root identity.
    #[test]
    fn the_catalog_counts_rows_under_a_prefix_and_forgets_only_the_walk_cache() {
        let (_dir, mut db) = db();
        seed(&mut db);
        db.replace_dirs(&[("/m".to_string(), RecordedDir { mtime_ns: 1, dev: 5 })])
            .unwrap();
        let root = RecordedRoot { dev: 5, mtime_ns: 1, files: 5 };
        db.replace_roots(&[("/m".to_string(), root)]).unwrap();

        assert_eq!(db.count_under("/m").unwrap(), 5, "every row sits under the root");
        assert_eq!(db.count_under("/m/1.flac").unwrap(), 1, "the file itself counts");
        assert_eq!(db.count_under("/music").unwrap(), 0, "a sibling prefix does not");
        assert_eq!(
            db.count_under("/m/").unwrap(),
            5,
            "a prefix that already ends with a separator must not build //"
        );
        assert_eq!(
            db.count_under("/").unwrap(),
            5,
            "the filesystem root is a prefix like any other"
        );

        db.clear_dirs().unwrap();

        assert!(db.dirs().unwrap().is_empty(), "the next start has to walk");
        assert_eq!(
            db.roots().unwrap(),
            HashMap::from([("/m".to_string(), root)]),
            "forgetting the walk cache must not forget the identity"
        );
        assert_eq!(db.count().unwrap(), 5, "forgetting the directories keeps the rows");
    }

    #[test]
    fn an_old_database_gets_its_sort_keys_backfilled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            // A database written before the ordering keys existed.
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE tracks (
                    path TEXT PRIMARY KEY, mtime_ns INTEGER NOT NULL, size INTEGER NOT NULL,
                    title TEXT NOT NULL, artist TEXT, album TEXT, album_artist TEXT, genre TEXT,
                    duration INTEGER NOT NULL DEFAULT 0, track_no INTEGER, track_total INTEGER,
                    disc_no INTEGER, disc_total INTEGER, year INTEGER, replay_gain REAL,
                    album_replay_gain REAL, publisher TEXT, composer TEXT, conductor TEXT,
                    comments TEXT, grouping TEXT);
                 INSERT INTO tracks (path, mtime_ns, size, title, artist, album)
                 VALUES ('/m/n.flac', 1, 1, 'Ñandú', 'Ado', 'Best');",
            )
            .unwrap();
        }

        let db = LibraryDb::open(&path).unwrap();
        let page = db.page(&PageQuery { limit: 10, ..Default::default() }).unwrap();

        assert_eq!(page.total, 1);
        let key: String = db
            .conn
            .query_row("SELECT sort_title FROM tracks WHERE path = '/m/n.flac'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(key, "nandu", "the migration fills the ordering key");
        assert_eq!(version(&db), 4, "a v1 file walks through every migration");
    }

    #[test]
    fn recent_returns_the_newest_files_first_and_hides_processed_ones() {
        let (_dir, mut db) = db();
        let entry = |path: &str, mtime: u64| {
            row(Stamp { mtime_ns: mtime, size: 1 }, track(path, "Ado", "Best", path))
        };
        db.upsert(&[
            entry("/m/old.flac", 100),
            entry("/m/mid.flac", 200),
            entry("/m/new.flac", 300),
        ])
        .unwrap();

        let recent = db.recent(&[], 10).unwrap();
        assert_eq!(
            recent.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(),
            vec!["/m/new.flac", "/m/mid.flac", "/m/old.flac"]
        );

        // A processed file leaves the list without taking a slot from a fresh
        // one, and the limit still caps what comes back.
        let hidden = vec!["/m/new.flac".to_string()];
        let without = db.recent(&hidden, 10).unwrap();
        assert_eq!(
            without.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(),
            vec!["/m/mid.flac", "/m/old.flac"]
        );
        assert_eq!(db.recent(&[], 1).unwrap().len(), 1);
    }

    #[test]
    fn recent_keeps_every_tag_it_read() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 7, size: 1 };
        db.upsert(&[row(stamp, track("/m/1.flac", "Ado", "Best", "Usseewa"))]).unwrap();

        let [only] = db.recent(&[], 10).unwrap().try_into().unwrap();
        assert_eq!(only.title, "Usseewa");
        assert_eq!(only.artist.as_deref(), Some("Ado"));
        assert_eq!(only.album.as_deref(), Some("Best"));
        assert_eq!(only.duration, 200);
        assert_eq!(only.genre.as_deref(), Some("J-Pop"));
        assert_eq!(only.year, Some(2020));
        assert_eq!(only.replay_gain, Some(-7.5));
        assert_eq!(only.publisher.as_deref(), Some("Aniplex"));
        assert_eq!(only.comments.as_deref(), Some("live"));
    }

    #[test]
    fn sort_key_strips_case_and_accents() {
        assert_eq!(sort_key("Ámbar"), "ambar");
        assert_eq!(sort_key("ÑANDÚ"), "nandu");
        assert_eq!(sort_key("  Ado  "), "  ado  ");
        assert_eq!(sort_key("マキシマム"), "マキシマム", "CJK keeps its code points");
    }

    /// S8: a file's own sort tag is the input of its ordering key.
    ///
    /// The tag replaces the *value* the key is built from, not the shape of the
    /// key: the column is still lowercase with the diacritics stripped, so the
    /// SQLite comparison keeps working while the library orders by what the user
    /// asked for. The displayed title stays untouched.
    #[test]
    fn a_sort_tag_is_what_the_ordering_key_is_built_from() {
        let (_dir, mut db) = db();
        let mut sort = SortTags {
            title: Some("Ámbar".into()),
            artist: Some("Ñandú".into()),
            album: Some("Álbum".into()),
        };
        db.upsert(&[CatalogEntry {
            stamp: Stamp { mtime_ns: 1, size: 1 },
            track: track("/m/1.flac", "Ado", "Best", "Usseewa"),
            sort: sort.clone(),
        }])
        .unwrap();

        assert_eq!(keys(&db, "/m/1.flac"), ("ambar".into(), "nandu".into(), "album".into()));

        // The row keeps the values it displays; only the ordering inputs changed.
        let [only] = db.all().unwrap().try_into().unwrap();
        assert_eq!(only.title, "Usseewa");
        assert_eq!(only.artist.as_deref(), Some("Ado"));
        assert_eq!(only.album.as_deref(), Some("Best"));

        // No sort tag at all (the file answered nothing, or the dialog cleared
        // it): the derived key comes back.
        sort.title = None;
        sort.artist = None;
        sort.album = None;
        db.upsert(&[CatalogEntry {
            stamp: Stamp { mtime_ns: 1, size: 1 },
            track: track("/m/1.flac", "Ado", "Best", "Usseewa"),
            sort,
        }])
        .unwrap();
        assert_eq!(
            keys(&db, "/m/1.flac"),
            (sort_key("Usseewa"), sort_key("Ado"), sort_key("Best"))
        );
    }

    /// PRESERVE: a file without sort tags keeps exactly the key it had before
    /// the Orden tab existed — same input, same [`sort_key`], byte for byte,
    /// including the album-artist fallback and the empty album.
    #[test]
    fn a_file_without_sort_tags_keeps_the_derived_keys() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 1, size: 1 };

        let mut no_album_artist = track("/m/1.flac", "Ado", "Best", "  Ámbar  ");
        no_album_artist.album_artist = None;
        let mut no_album = track("/m/2.flac", "Ñandú", "", "Zorro");
        no_album.album = None;

        db.upsert(&[row(stamp.clone(), no_album_artist), row(stamp, no_album)]).unwrap();

        assert_eq!(
            keys(&db, "/m/1.flac"),
            (sort_key("  Ámbar  "), sort_key("Ado"), sort_key("Best"))
        );
        assert_eq!(
            keys(&db, "/m/2.flac"),
            (sort_key("Zorro"), sort_key("Ñandú"), String::new())
        );
    }

    #[test]
    fn orders_accented_titles_like_a_reader_expects() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 1, size: 1 };
        db.upsert(&[
            row(stamp.clone(), track("/m/z.flac", "A", "X", "Zorro")),
            row(stamp.clone(), track("/m/n.flac", "A", "X", "Ñandú")),
            row(stamp.clone(), track("/m/a.flac", "A", "X", "Ámbar")),
        ])
        .unwrap();

        let page = db
            .page(&PageQuery {
                limit: 10,
                ..Default::default()
            })
            .unwrap();

        // Byte order would put "Ámbar" and "Ñandú" after "Zorro".
        let titles: Vec<&str> = page.rows.iter().map(|row| row.track.title.as_str()).collect();
        assert_eq!(titles, vec!["Ámbar", "Ñandú", "Zorro"]);
    }

    #[test]
    fn grouped_page_starts_and_counts_groups_across_pages() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let first = db
            .page(&PageQuery {
                group: Some(GroupBy::Artist),
                limit: 2,
                ..Default::default()
            })
            .unwrap();
        let second = db
            .page(&PageQuery {
                group: Some(GroupBy::Artist),
                offset: 2,
                limit: 2,
                ..Default::default()
            })
            .unwrap();

        let groups: Vec<&PageGroup> = first.rows.iter().filter_map(|row| row.group.as_ref()).collect();
        assert_eq!(groups[0].label, "AC/DC");
        assert!(groups[0].is_start);
        assert_eq!(groups[0].count, 2);
        assert_eq!(groups[1].label, "AC/DC");
        assert!(!groups[1].is_start, "same group, no second separator");

        // The page boundary falls inside "Ado": it must not look like a start.
        let next = second.rows[0].group.as_ref().expect("group info");
        assert_eq!(next.label, "Ado");
        assert!(next.is_start, "first row of the whole Ado group");
        assert_eq!(next.count, 2);
    }

    #[test]
    fn grouped_rows_follow_disc_and_track_order() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 1, size: 1 };
        let mut b_side = track("/m/b.flac", "Ado", "Best", "Second");
        b_side.disc = Some(1);
        b_side.track = Some(2);
        let mut a_side = track("/m/a.flac", "Ado", "Best", "First");
        a_side.disc = Some(1);
        a_side.track = Some(1);
        db.upsert(&[row(stamp.clone(), b_side), row(stamp, a_side)]).unwrap();

        let page = db
            .page(&PageQuery {
                group: Some(GroupBy::Album),
                limit: 10,
                ..Default::default()
            })
            .unwrap();

        let titles: Vec<&str> = page.rows.iter().map(|row| row.track.title.as_str()).collect();
        assert_eq!(titles, vec!["First", "Second"]);
    }

    #[test]
    fn page_returns_a_slice_with_the_total() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let first = db
            .page(&PageQuery {
                limit: 2,
                ..Default::default()
            })
            .unwrap();
        let last = db
            .page(&PageQuery {
                offset: 4,
                limit: 2,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(first.rows.len(), 2);
        assert_eq!(first.total, 5, "the total is the whole filtered set");
        assert_eq!(last.rows.len(), 1);
        assert_eq!(last.total, 5);
    }

    #[test]
    fn page_filters_free_text_across_title_artist_album_and_path() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let by_artist = db
            .page(&PageQuery {
                text: "ado".into(),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        let by_path = db
            .page(&PageQuery {
                text: "3.flac".into(),
                limit: 50,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(by_artist.total, 2, "two Ado tracks");
        assert_eq!(by_path.total, 1);
        assert_eq!(by_path.rows[0].track.title, "TNT");
    }

    #[test]
    fn page_filters_one_field_only() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let page = db
            .page(&PageQuery {
                album: Some("dirty".into()),
                limit: 50,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(page.total, 1);
        assert_eq!(page.rows[0].track.title, "Jailbreak");
    }

    #[test]
    fn page_filters_a_genre_hierarchy_expanded_by_the_caller() {
        let (_dir, mut db) = db();
        seed(&mut db);

        // The frontend expands "Rock" to its children before asking.
        let page = db
            .page(&PageQuery {
                genres: vec!["Rock".into(), "Anime".into()],
                limit: 50,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(page.total, 3, "two Rock tracks plus one Anime");
    }

    #[test]
    fn genre_filter_is_exact_not_substring() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 1, size: 1 };
        let mut rockabilly = track("/m/r.flac", "A", "X", "Rockabilly Song");
        rockabilly.genre = Some("Rockabilly".into());
        db.upsert(&[
            row(stamp.clone(), track("/m/a.flac", "A", "X", "Punk Song")),
            row(stamp, rockabilly),
        ])
        .unwrap();
        // seed() puts "Rock" on two rows through track(); replace them.
        db.upsert(&[]).unwrap();

        // The hierarchy expands "Rock" to itself plus its children; a LIKE
        // would also drag "Rockabilly" in.
        let page = db
            .page(&PageQuery {
                genres: vec!["Rock".into()],
                limit: 50,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(page.total, 0, "no exact Rock track here");
    }

    #[test]
    fn page_orders_by_the_requested_column() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let by_duration = db
            .page(&PageQuery {
                sort: Some(SortKey::Duration),
                asc: false,
                limit: 2,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(by_duration.rows[0].track.title, "Melissa", "longest first");
        assert_eq!(by_duration.rows[1].track.title, "Jailbreak");
    }

    #[test]
    fn page_sorts_by_rating_from_its_own_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let mut db = LibraryDb::open(&path).unwrap();
        seed(&mut db);
        crate::ratings::set_rating(&path, "/m/3.flac", 5).unwrap();
        crate::ratings::set_rating(&path, "/m/1.flac", 3).unwrap();

        let page = db
            .page(&PageQuery {
                sort: Some(SortKey::Rating),
                asc: false,
                limit: 3,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(page.rows[0].track.title, "TNT", "five stars first");
        assert_eq!(page.rows[0].rating, 5);
        assert_eq!(page.rows[1].track.title, "Usseewa");
        assert_eq!(page.rows[2].rating, 0, "unrated tracks come last");
    }

    /// S1: `rating:` reads the stars from their own table through the join.
    ///
    /// Stars are 5 / unrated / 3 / unrated / 1 on the fixture tracks, and the
    /// page comes back in title order, so each comparison has one exact
    /// expected set. Unrated counts as 0 stars on both paths (the same rule the
    /// rating sort uses), which is why `<=` and `<` include the unrated rows.
    fn rated_library() -> (tempfile::TempDir, LibraryDb) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let mut db = LibraryDb::open(&path).unwrap();
        seed(&mut db);
        crate::ratings::set_rating(&path, "/m/1.flac", 5).unwrap();
        crate::ratings::set_rating(&path, "/m/3.flac", 3).unwrap();
        crate::ratings::set_rating(&path, "/m/5.flac", 1).unwrap();
        (dir, db)
    }

    fn titles_for(db: &LibraryDb, expression: &str) -> Vec<String> {
        db.page(&PageQuery {
            rating: Some(expression.into()),
            limit: 50,
            ..Default::default()
        })
        .unwrap()
        .rows
        .into_iter()
        .map(|row| row.track.title)
        .collect()
    }

    /// The rule `src/app/api/filter.ts` applies in the webview, written once
    /// here so a test can hold the SQL answer against it on the same filter
    /// text instead of trusting the clauses.
    fn in_memory_rating_matches(rating: u8, expression: &str) -> bool {
        // `filter.ts` ANDs every `rating:` term, and `splitFilter` hands them
        // over separated by spaces: this oracle has to do the same.
        expression
            .split_whitespace()
            .all(|one| in_memory_single_rating_matches(rating, one))
    }

    fn in_memory_single_rating_matches(rating: u8, expression: &str) -> bool {
        let (op, digits) = [">=", "<=", ">", "<", "="]
            .iter()
            .find_map(|op| expression.strip_prefix(op).map(|rest| (*op, rest)))
            .unwrap_or(("=", expression));
        let Ok(want) = digits.parse::<i64>() else {
            return false;
        };
        let have = rating as i64;
        match op {
            ">=" => have >= want,
            "<=" => have <= want,
            ">" => have > want,
            "<" => have < want,
            _ => have == want,
        }
    }

    #[test]
    fn a_rating_filter_keeps_the_tracks_at_or_above_the_stars() {
        let (_dir, db) = rated_library();
        assert_eq!(titles_for(&db, ">=3"), vec!["TNT", "Usseewa"]);
    }

    #[test]
    fn a_rating_filter_keeps_the_tracks_above_the_stars() {
        let (_dir, db) = rated_library();
        assert_eq!(titles_for(&db, ">3"), vec!["Usseewa"]);
    }

    #[test]
    fn a_rating_filter_keeps_the_tracks_at_or_below_the_stars() {
        let (_dir, db) = rated_library();
        // 1 star plus the two unrated tracks, which count as zero.
        assert_eq!(
            titles_for(&db, "<=3"),
            vec!["Gira Gira", "Jailbreak", "Melissa", "TNT"]
        );
    }

    #[test]
    fn a_rating_filter_keeps_the_tracks_below_the_stars() {
        let (_dir, db) = rated_library();
        assert_eq!(
            titles_for(&db, "<3"),
            vec!["Gira Gira", "Jailbreak", "Melissa"]
        );
    }

    #[test]
    fn a_rating_filter_equals_is_exactly_those_stars() {
        let (_dir, db) = rated_library();
        assert_eq!(titles_for(&db, "3"), vec!["TNT"]);
        assert_eq!(titles_for(&db, "=3"), vec!["TNT"]);
    }

    #[test]
    fn an_unrated_track_does_not_match_a_positive_rating_filter() {
        let (_dir, db) = rated_library();
        // Gira Gira and Jailbreak have no row in the ratings table at all.
        assert_eq!(titles_for(&db, ">=1"), vec!["Melissa", "TNT", "Usseewa"]);
        assert_eq!(titles_for(&db, "4"), Vec::<String>::new());
    }

    #[test]
    fn a_rating_filter_can_be_asked_twice_and_both_terms_hold() {
        let (_dir, db) = rated_library();
        // The shape `splitFilter` sends when the text carries two terms: the
        // user's own `rating:` plus the browser pane's.
        assert_eq!(titles_for(&db, ">=3 <5"), vec!["TNT"]);
        // Terms that cannot both hold select nothing instead of the last one.
        assert_eq!(titles_for(&db, "5 <3"), Vec::<String>::new());
    }

    #[test]
    fn the_sql_rating_filter_agrees_with_the_in_memory_one() {
        let (_dir, db) = rated_library();
        let all = db
            .page(&PageQuery {
                limit: 50,
                ..Default::default()
            })
            .unwrap();

        for expression in ["3", "=3", ">=3", ">3", "<=3", "<3", "0", "abc", ">=3 <5", "5 <3"] {
            let expected: Vec<String> = all
                .rows
                .iter()
                .filter(|row| in_memory_rating_matches(row.rating, expression))
                .map(|row| row.track.title.clone())
                .collect();
            assert_eq!(
                titles_for(&db, expression),
                expected,
                "the SQL clause and filter.ts must select the same rows for rating:{expression}"
            );
        }
    }

    #[test]
    fn page_orders_by_title_and_album() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let by_title = db
            .page(&PageQuery {
                sort: Some(SortKey::Title),
                asc: true,
                limit: 2,
                ..Default::default()
            })
            .unwrap();
        let by_album = db
            .page(&PageQuery {
                sort: Some(SortKey::Album),
                asc: false,
                limit: 1,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(by_title.rows[0].track.title, "Gira Gira");
        assert_eq!(by_album.rows[0].track.album.as_deref(), Some("High Voltage"));
    }

    #[test]
    fn page_keeps_a_stable_tiebreak() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let page = db
            .page(&PageQuery {
                sort: Some(SortKey::Artist),
                asc: true,
                limit: 50,
                ..Default::default()
            })
            .unwrap();

        // AC/DC < Ado < Aniplex, and inside an artist the title breaks the tie.
        let titles: Vec<&str> = page.rows.iter().map(|row| row.track.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["Jailbreak", "TNT", "Gira Gira", "Usseewa", "Melissa"]
        );
    }

    #[test]
    fn page_with_an_empty_filter_returns_everything() {
        let (_dir, mut db) = db();
        seed(&mut db);

        let page = db
            .page(&PageQuery {
                limit: 100,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(page.total, 5);
        assert_eq!(page.rows.len(), 5);
    }

    #[test]
    fn round_trips_every_field() {
        let (_dir, mut db) = db();
        let original = track("/m/a.flac", "Ado", "Best", "Usseewa");
        db.upsert(&[row(
            Stamp {
                mtime_ns: 1_700_000_000_000_000_000,
                size: 42,
            },
            original.clone(),
        )])
        .unwrap();

        let all = db.all().unwrap();

        assert_eq!(all, vec![original]);
        assert_eq!(db.count().unwrap(), 1);
    }

    #[test]
    fn upsert_replaces_instead_of_duplicating() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 1, size: 10 };
        db.upsert(&[row(stamp.clone(), track("/m/a.flac", "Ado", "Best", "One"))]).unwrap();
        db.upsert(&[row(stamp, track("/m/a.flac", "Ado", "Best", "Renamed"))]).unwrap();

        let all = db.all().unwrap();

        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "Renamed");
    }

    #[test]
    fn stamps_are_what_change_detection_compares() {
        let (_dir, mut db) = db();
        db.upsert(&[row(
            Stamp { mtime_ns: 111, size: 222 },
            track("/m/a.flac", "Ado", "Best", "One"),
        )])
        .unwrap();

        let stamps = db.stamps().unwrap();

        let stamp = stamps.get("/m/a.flac").expect("row present");
        assert_eq!(stamp.mtime_ns, 111);
        assert_eq!(stamp.size, 222);
    }

    #[test]
    fn removes_files_that_are_gone() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 1, size: 1 };
        db.upsert(&[
            row(stamp.clone(), track("/m/a.flac", "Ado", "Best", "One")),
            row(stamp, track("/m/b.flac", "Ado", "Best", "Two")),
        ])
        .unwrap();

        let keep: HashSet<String> = ["/m/a.flac".to_string()].into_iter().collect();
        let removed = db.remove_missing(&keep).unwrap();

        assert_eq!(removed, 1);
        assert_eq!(db.count().unwrap(), 1);
        assert_eq!(db.all().unwrap()[0].path, "/m/a.flac");
    }

    #[test]
    fn orders_by_title_case_insensitively() {
        let (_dir, mut db) = db();
        let stamp = Stamp { mtime_ns: 1, size: 1 };
        db.upsert(&[
            row(stamp.clone(), track("/m/c.flac", "A", "X", "banana")),
            row(stamp.clone(), track("/m/a.flac", "A", "X", "Apple")),
            row(stamp, track("/m/b.flac", "A", "X", "Cherry")),
        ])
        .unwrap();

        let titles: Vec<String> = db.all().unwrap().into_iter().map(|t| t.title).collect();

        assert_eq!(titles, vec!["Apple", "banana", "Cherry"]);
    }

    #[test]
    fn importing_the_legacy_cache_keeps_its_rows() {
        let (_dir, mut db) = db();
        let legacy = vec![crate::library::CachedTrack {
            mtime_ns: 5,
            size: 6,
            track: track("/m/a.flac", "Ado", "Best", "Legacy"),
        }];

        let imported = db.import_legacy(&legacy).unwrap();

        assert_eq!(imported, 1);
        assert_eq!(db.all().unwrap()[0].title, "Legacy");
    }
}
