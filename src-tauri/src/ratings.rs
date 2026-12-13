//! Local track ratings (0-5 stars), stored app-side.
//!
//! Deliberately NOT written into audio tags: ratings stay in the library
//! database so nothing touches the user's files and any format can be rated the
//! same way. Ratings are keyed by absolute file path and live in their own
//! table, so a rescan never wipes them and a paged query can sort by stars with
//! a plain `LEFT JOIN`.
//!
//! The old `ratings.json` is imported once at startup and renamed (see
//! `migrate_legacy_json`).
//!
//! **Backup merge** (`merge_from_bundle`): restoring a backup is an upsert, not
//! a replacement. The `ratings` field of the bundle is applied entry by entry
//! in one transaction, so a star the user set *after* the backup was taken is
//! not in the bundle and survives, and an entry present on both sides takes the
//! bundle's value. Restoring **never deletes** a rating: the bundle only ever
//! exports `stars > 0`, so a hand-edited `0` is an invalid entry, not a delete.
//! Every invalid entry (stars outside 1..=5, empty or blank path) is skipped
//! and counted, never a reason to abort the whole restore.

use rusqlite::{params, Connection};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub const MAX_RATING: u8 = 5;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ratings (
    path  TEXT PRIMARY KEY,
    stars INTEGER NOT NULL
);
";

/// Open the library database for rating work, creating the table when needed.
fn open(db: &Path) -> Result<Connection, String> {
    let conn = Connection::open(db).map_err(|e| format!("ratings db: {e}"))?;
    conn.execute_batch(SCHEMA)
        .map_err(|e| format!("ratings schema: {e}"))?;
    Ok(conn)
}

/// Every rated track, path → stars. Unrated tracks are absent, which is what
/// the UI map expects.
pub fn load(db: &Path) -> BTreeMap<String, u8> {
    let Ok(conn) = open(db) else {
        return BTreeMap::new();
    };
    let Ok(mut stmt) = conn.prepare("SELECT path, stars FROM ratings WHERE stars > 0") else {
        return BTreeMap::new();
    };
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u8))
    });
    let Ok(rows) = rows else {
        return BTreeMap::new();
    };
    rows.flatten().collect()
}

/// The one statement that stores a star. `set_rating` and the backup merge
/// must not diverge, so the upsert lives here and nowhere else.
const UPSERT: &str = "INSERT INTO ratings (path, stars) VALUES (?1, ?2)
     ON CONFLICT(path) DO UPDATE SET stars = excluded.stars";

/// Store `stars` (1..=5) for `path` — upsert, never a delete.
fn upsert(conn: &Connection, path: &str, stars: u8) -> Result<(), String> {
    conn.execute(UPSERT, params![path, stars as i64])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Set (1-5) or clear (0) one rating. Returns the stored value.
pub fn set_rating(db: &Path, track_path: &str, rating: u8) -> Result<u8, String> {
    if rating > MAX_RATING {
        return Err(format!("rating must be between 0 and {MAX_RATING}"));
    }
    let trimmed = track_path.trim();
    if trimmed.is_empty() {
        return Err("track path is empty".into());
    }
    let conn = open(db)?;
    if rating == 0 {
        conn.execute("DELETE FROM ratings WHERE path = ?1", [trimmed])
            .map_err(|e| e.to_string())?;
    } else {
        upsert(&conn, trimmed, rating)?;
    }
    Ok(rating)
}

/// Apply the `ratings` field of a backup bundle and return how many entries
/// were applied.
///
/// One transaction, one upsert per valid entry — the same statement
/// `set_rating` uses — and **never a delete**: a star that is not in the bundle
/// is left exactly as it is. Invalid entries are skipped and counted, never
/// fatal: stars outside `1..=MAX_RATING` (a hand-edited `0` included, because
/// the bundle only exports `stars > 0`) and an empty or blank path. An empty
/// map opens nothing, so an older bundle without the field touches no database.
pub fn merge_from_bundle(db: &Path, ratings: &BTreeMap<String, u8>) -> Result<usize, String> {
    if ratings.is_empty() {
        return Ok(0);
    }
    let mut conn = open(db)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut applied = 0usize;
    let mut skipped = 0usize;
    for (path, stars) in ratings {
        let trimmed = path.trim();
        if trimmed.is_empty() || !(1..=MAX_RATING).contains(stars) {
            skipped += 1;
            continue;
        }
        upsert(&tx, trimmed, *stars)?;
        applied += 1;
    }
    tx.commit().map_err(|e| e.to_string())?;
    if skipped > 0 {
        crate::eprintln_once!(
            "ratings.merge-skipped",
            "backup: {skipped} invalid rating entries skipped"
        );
    }
    Ok(applied)
}

/// Move rating entries when files move (organize/undo keep the stars).
pub fn rename_paths(db: &Path, moves: &[(String, String)]) -> Result<(), String> {
    if moves.is_empty() {
        return Ok(());
    }
    let mut conn = open(db)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for (from, to) in moves {
        tx.execute(
            "UPDATE OR REPLACE ratings SET path = ?1 WHERE path = ?2",
            params![to, from],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

/// The database file is private app state, like the JSON file it replaces.
pub fn tighten_permissions(db: &Path) {
    if let Ok(meta) = std::fs::metadata(db)
        && meta.permissions().mode() & 0o777 != 0o600
    {
        let _ = std::fs::set_permissions(db, std::fs::Permissions::from_mode(0o600));
    }
}

/// Adopt the pre-database `ratings.json` once, so no star is lost in the switch.
pub fn migrate_legacy_json(db: &Path, legacy: &Path) {
    if !legacy.is_file() {
        return;
    }
    let Ok(text) = std::fs::read_to_string(legacy) else {
        return;
    };
    let Ok(parsed) = serde_json::from_str::<LegacyRatings>(&text) else {
        return;
    };
    if parsed.ratings.is_empty() {
        let _ = std::fs::rename(legacy, legacy.with_extension("json.migrated"));
        return;
    }
    let mut imported = true;
    for (path, stars) in &parsed.ratings {
        if set_rating(db, path, *stars).is_err() {
            imported = false;
            break;
        }
    }
    if imported {
        let _ = std::fs::rename(legacy, legacy.with_extension("json.migrated"));
    }
}

#[derive(serde::Deserialize)]
struct LegacyRatings {
    #[serde(default)]
    ratings: BTreeMap<String, u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        (dir, path)
    }

    #[test]
    fn set_and_clear_roundtrip() {
        let (_dir, db) = db();

        assert_eq!(set_rating(&db, "/m/a.flac", 4).unwrap(), 4);
        assert_eq!(set_rating(&db, "/m/b.flac", 5).unwrap(), 5);
        assert_eq!(load(&db).get("/m/a.flac"), Some(&4));

        // overwriting is fine and idempotent
        assert_eq!(set_rating(&db, "/m/a.flac", 2).unwrap(), 2);
        assert_eq!(load(&db).get("/m/a.flac"), Some(&2));

        // 0 clears the entry entirely
        assert_eq!(set_rating(&db, "/m/a.flac", 0).unwrap(), 0);
        assert!(!load(&db).contains_key("/m/a.flac"));
        assert_eq!(load(&db).len(), 1);
    }

    #[test]
    fn rejects_out_of_range_and_empty_input() {
        let (_dir, db) = db();
        assert!(set_rating(&db, "/m/a.flac", 6).is_err());
        assert!(set_rating(&db, "", 3).is_err());
        assert!(load(&db).is_empty());
    }

    #[test]
    fn missing_database_loads_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(&dir.path().join("none.db")).is_empty());
    }

    #[test]
    fn ratings_follow_moved_files() {
        let (_dir, db) = db();
        set_rating(&db, "/m/loose/a.flac", 5).unwrap();
        set_rating(&db, "/m/loose/b.flac", 3).unwrap();

        rename_paths(
            &db,
            &[("/m/loose/a.flac".to_string(), "/m/Art/Alb/a.flac".to_string())],
        )
        .unwrap();

        let ratings = load(&db);
        assert_eq!(ratings.get("/m/Art/Alb/a.flac"), Some(&5));
        assert!(!ratings.contains_key("/m/loose/a.flac"));
        assert_eq!(ratings.get("/m/loose/b.flac"), Some(&3));
    }

    #[test]
    fn merge_from_bundle_only_touches_what_the_bundle_carries() {
        let (_dir, db) = db();
        // Rated after the backup: not in the bundle, so it must survive.
        set_rating(&db, "/m/later.flac", 5).unwrap();
        set_rating(&db, "/m/both.flac", 1).unwrap();

        let mut bundle = BTreeMap::new();
        bundle.insert("/m/both.flac".to_string(), 4);
        bundle.insert("/m/new.flac".to_string(), 2);

        assert_eq!(merge_from_bundle(&db, &bundle).unwrap(), 2);

        let after = load(&db);
        assert_eq!(
            after.get("/m/later.flac"),
            Some(&5),
            "a star outside the bundle must survive the restore"
        );
        assert_eq!(after.get("/m/both.flac"), Some(&4), "the bundle value wins");
        assert_eq!(after.get("/m/new.flac"), Some(&2));
        assert_eq!(after.len(), 3);
    }

    #[test]
    fn merge_from_bundle_skips_invalid_entries_and_counts_them() {
        let (_dir, db) = db();
        // A hand-edited `0` is invalid, never a delete.
        set_rating(&db, "/m/zero.flac", 4).unwrap();

        let mut bundle = BTreeMap::new();
        bundle.insert("/m/zero.flac".to_string(), 0);
        bundle.insert("/m/six.flac".to_string(), 6);
        bundle.insert(String::new(), 3);
        bundle.insert("   ".to_string(), 4);
        bundle.insert("/m/ok.flac".to_string(), 5);

        assert_eq!(merge_from_bundle(&db, &bundle).unwrap(), 1);

        let after = load(&db);
        assert_eq!(after.get("/m/zero.flac"), Some(&4), "0 is invalid, not a delete");
        assert_eq!(after.get("/m/ok.flac"), Some(&5));
        assert_eq!(after.len(), 2);
    }

    #[test]
    fn merging_an_empty_bundle_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("library.db");

        assert_eq!(merge_from_bundle(&db, &BTreeMap::new()).unwrap(), 0);
        assert!(!db.exists(), "a bundle without stars touches no database");
    }

    #[test]
    fn imports_the_legacy_json_once_and_renames_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("library.db");
        let legacy = dir.path().join("ratings.json");
        std::fs::write(
            &legacy,
            r#"{"ratings":{"/m/old/a.flac":5,"/m/old/b.flac":2}}"#,
        )
        .unwrap();

        migrate_legacy_json(&db, &legacy);

        assert_eq!(load(&db).get("/m/old/a.flac"), Some(&5));
        assert!(!legacy.exists(), "the legacy file is renamed, not kept in place");
        assert!(dir.path().join("ratings.json.migrated").exists());
    }

    #[test]
    fn sets_private_permissions_on_the_database() {
        let (_dir, db) = db();
        set_rating(&db, "/m/a.flac", 3).unwrap();

        tighten_permissions(&db);

        let mode = std::fs::metadata(&db).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    /// A restore that dies half way must not leave half the stars written: the
    /// merge is one transaction, so the rows before the failure are rolled back.
    /// Without this pin an `?` inside the loop could ship a partial restore that
    /// silently looks applied.
    #[test]
    fn a_failure_half_way_through_a_merge_writes_nothing() {
        let (_dir, db) = db();
        set_rating(&db, "/m/keep.flac", 5).unwrap();
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TRIGGER boom BEFORE INSERT ON ratings
                 WHEN NEW.path = '/m/bad.flac' BEGIN SELECT RAISE(ABORT, 'x'); END;",
            )
            .unwrap();
        }

        let mut bundle = BTreeMap::new();
        bundle.insert("/m/good.flac".to_owned(), 2u8);
        bundle.insert("/m/bad.flac".to_owned(), 4u8);

        assert!(merge_from_bundle(&db, &bundle).is_err());

        let after = load(&db);
        assert!(
            !after.contains_key("/m/good.flac"),
            "the row written before the failure is rolled back"
        );
        assert_eq!(after.get("/m/keep.flac"), Some(&5), "the old star survives");
    }
}
