//! Manual skip counter (MusicBee's "Skip Track" rules).
//!
//! When the user presses Next shortly after a track starts, the count for that
//! track grows; after N skips the track becomes one to avoid. Stored app-side in
//! `skips.json` (0600) and keyed by path, so nothing touches the audio files.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SkipsFile {
    #[serde(default)]
    skips: BTreeMap<String, u32>,
}

pub fn load(path: &Path) -> BTreeMap<String, u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<SkipsFile>(&text).ok())
        .map(|file| file.skips)
        .unwrap_or_default()
}

/// Count one manual skip of `track_path` and return the new total.
pub fn bump(path: &Path, track_path: &str) -> Result<u32, String> {
    let track_path = track_path.trim();
    if track_path.is_empty() {
        return Err("track path is empty".into());
    }
    let mut skips = load(path);
    let count = skips
        .get(track_path)
        .copied()
        .unwrap_or(0)
        .saturating_add(1);
    skips.insert(track_path.to_owned(), count);
    write(path, &skips)?;
    Ok(count)
}

fn write(path: &Path, skips: &BTreeMap<String, u32>) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "skips path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&SkipsFile {
        skips: skips.clone(),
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

    #[test]
    fn bumps_and_persists_with_0600() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("skips.json");
        assert!(load(&path).is_empty());

        assert_eq!(bump(&path, "/m/a.mp3").unwrap(), 1);
        assert_eq!(bump(&path, " /m/a.mp3 ").unwrap(), 2);
        assert_eq!(load(&path).get("/m/a.mp3"), Some(&2));

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn rejects_an_empty_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("skips.json");
        assert!(bump(&path, "   ").is_err());
    }
}
