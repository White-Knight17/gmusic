//! Local favourites (♥), stored app-side.
//!
//! Deliberately NOT written into audio tags and NOT kept in `library.db`: the
//! heart lives in `favorites.json` (0600) next to the other app state, so a
//! rescan cannot wipe it and a schema migration cannot touch it. Same shape and
//! same write discipline as [`crate::skips`] (`skips.json`).
//!
//! The operation is an explicit **set**, not a flip: marking twice leaves one
//! favourite and unmarking twice leaves none. A flip would be wrong for a
//! selection — half the marked tracks would gain the heart and the other half
//! would lose it — so the caller decides the value and this module makes it
//! idempotent.
//!
//! On disk: `{"favorites": ["/music/a.flac", …]}`, always sorted, so the same
//! set always produces the same bytes (a backup diff does not dance).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct FavoritesFile {
    #[serde(default)]
    favorites: BTreeSet<String>,
}

/// Every favourite path, sorted. A missing, empty or unreadable file means "no
/// favourites", never an error: the same tolerance `skips::load` has.
pub fn load(path: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<FavoritesFile>(&text).ok())
        .map(|file| file.favorites)
        .unwrap_or_default()
}

/// Mark (`true`) or unmark (`false`) one track and return the stored state.
/// Idempotent: setting the value it already has leaves the file's contents
/// alone. An empty path is refused before anything is written.
pub fn set(path: &Path, track_path: &str, favorite: bool) -> Result<bool, String> {
    let track_path = track_path.trim();
    if track_path.is_empty() {
        return Err("track path is empty".into());
    }
    let mut favorites = load(path);
    let changed = if favorite {
        favorites.insert(track_path.to_owned())
    } else {
        favorites.remove(track_path)
    };
    // Nothing to do: do not rewrite the file (and do not create it just to
    // unmark something that was never marked).
    if changed {
        write(path, &favorites)?;
    }
    Ok(favorite)
}

fn write(path: &Path, favorites: &BTreeSet<String>) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "favorites path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&FavoritesFile {
        favorites: favorites.clone(),
    })
    .map_err(|e| e.to_string())?;
    let handle = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    handle
        .set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites.json");
        (dir, path)
    }

    /// S7: marking twice leaves one favourite, and the second call reports the
    /// same state instead of flipping it back.
    #[test]
    fn marking_twice_leaves_one_favorite() {
        let (_dir, path) = file();

        assert!(set(&path, "/m/a.flac", true).unwrap());
        assert!(set(&path, "/m/a.flac", true).unwrap(), "still a favourite");

        let stored = load(&path);
        assert_eq!(stored.len(), 1);
        assert!(stored.contains("/m/a.flac"));
    }

    /// S7: unmarking twice leaves none, and unmarking something that was never
    /// marked is not an error.
    #[test]
    fn unmarking_twice_leaves_none() {
        let (_dir, path) = file();

        set(&path, "/m/a.flac", true).unwrap();
        assert!(!set(&path, "/m/a.flac", false).unwrap());
        assert!(!set(&path, "/m/a.flac", false).unwrap(), "still absent");
        assert!(!set(&path, "/m/never.flac", false).unwrap());

        assert!(load(&path).is_empty());
    }

    /// S6: no file, an empty file and a corrupt file all read as "no
    /// favourites" — a broken sidecar must not break the app.
    #[test]
    fn a_missing_empty_or_corrupt_file_reads_as_no_favorites() {
        let (dir, path) = file();
        assert!(load(&path).is_empty(), "missing file");

        std::fs::write(&path, "").unwrap();
        assert!(load(&path).is_empty(), "empty file");

        std::fs::write(&path, "{not json at all").unwrap();
        assert!(load(&path).is_empty(), "corrupt file");

        // And a corrupt file does not stop a later write from working.
        let _ = dir.path();
        assert!(set(&path, "/m/a.flac", true).unwrap());
        assert!(load(&path).contains("/m/a.flac"));
    }

    /// The sidecar is private app state, like the file it sits next to.
    #[test]
    fn the_file_is_private_and_stays_private() {
        let (_dir, path) = file();

        set(&path, "/m/a.flac", true).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "created 0600");

        set(&path, "/m/b.flac", true).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "still 0600 after a second write");
    }

    /// S7: the same set always produces the same bytes, whatever order the
    /// paths were marked in.
    #[test]
    fn the_same_set_is_written_the_same_way() {
        let (_one, first) = file();
        let (_two, second) = file();

        set(&first, "/m/z.flac", true).unwrap();
        set(&first, "/m/a.flac", true).unwrap();
        set(&second, "/m/a.flac", true).unwrap();
        set(&second, "/m/z.flac", true).unwrap();

        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            std::fs::read_to_string(&second).unwrap(),
            "insertion order must not change the file"
        );
    }

    /// An empty or blank path is refused, and the refusal writes nothing.
    #[test]
    fn an_empty_path_is_refused_without_touching_the_file() {
        let (_dir, path) = file();
        set(&path, "/m/a.flac", true).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        assert!(set(&path, "", true).is_err());
        assert!(set(&path, "   ", true).is_err());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }

    /// Marking one track leaves the others exactly as they were.
    #[test]
    fn marking_one_track_leaves_the_others_alone() {
        let (_dir, path) = file();
        set(&path, "/m/a.flac", true).unwrap();
        set(&path, "/m/b.flac", true).unwrap();

        set(&path, "/m/c.flac", true).unwrap();
        let stored = load(&path);
        assert_eq!(stored.len(), 3);

        set(&path, "/m/b.flac", false).unwrap();
        let stored = load(&path);
        assert_eq!(stored.len(), 2);
        assert!(stored.contains("/m/a.flac"));
        assert!(stored.contains("/m/c.flac"));
        assert!(!stored.contains("/m/b.flac"));
    }
}