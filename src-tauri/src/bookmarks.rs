//! Bookmarks: saved positions inside tracks (audiobooks, podcasts, long mixes).
//!
//! Stored app-side in `bookmarks.json` with 0600 permissions; the audio files
//! and their tags are never touched. One bookmark per track: saving again moves
//! the position instead of piling duplicates.

use serde::{Deserialize, Serialize};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Bookmark {
    pub id: String,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub position_ms: u64,
    pub note: String,
    /// Unix milliseconds; newest first in the list.
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct BookmarksFile {
    #[serde(default)]
    bookmarks: Vec<Bookmark>,
}

/// Stable id for a track path (saving twice updates the same entry).
fn bookmark_id(track: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in track.trim().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn list(path: &Path) -> Vec<Bookmark> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut bookmarks = serde_json::from_str::<BookmarksFile>(&text)
        .map(|file| file.bookmarks)
        .unwrap_or_default();
    bookmarks.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.title.cmp(&b.title)));
    bookmarks
}

/// Save (or move) the bookmark of one track.
pub fn upsert(
    path: &Path,
    track: &str,
    title: &str,
    artist: &str,
    position_ms: u64,
    note: &str,
) -> Result<Bookmark, String> {
    let track = track.trim();
    if track.is_empty() {
        return Err("track path is empty".into());
    }
    if position_ms == 0 {
        return Err("bookmark position must be greater than zero".into());
    }
    let id = bookmark_id(track);
    let mut bookmarks = list(path);
    // Strictly increasing so two saves in the same millisecond still order.
    let updated_at = bookmarks
        .iter()
        .map(|bookmark| bookmark.updated_at)
        .max()
        .map_or_else(now_millis, |newest| now_millis().max(newest + 1));
    let entry = Bookmark {
        id: id.clone(),
        path: track.to_owned(),
        title: title.trim().to_owned(),
        artist: artist.trim().to_owned(),
        position_ms,
        note: note.trim().to_owned(),
        updated_at,
    };
    bookmarks.retain(|bookmark| bookmark.id != id);
    bookmarks.push(entry.clone());
    write(path, &bookmarks)?;
    Ok(entry)
}

pub fn remove(path: &Path, id: &str) -> Result<(), String> {
    let mut bookmarks = list(path);
    let before = bookmarks.len();
    bookmarks.retain(|bookmark| bookmark.id != id);
    if bookmarks.len() == before {
        return Ok(());
    }
    write(path, &bookmarks)
}

fn write(path: &Path, bookmarks: &[Bookmark]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "bookmarks path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&BookmarksFile {
        bookmarks: bookmarks.to_vec(),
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
    fn saving_twice_moves_one_bookmark_instead_of_duplicating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookmarks.json");
        assert!(list(&path).is_empty());

        let first = upsert(&path, "/m/book.mp3", "Chapter 1", "Author", 65_000, "").unwrap();
        assert_eq!(list(&path).len(), 1);

        let moved = upsert(&path, " /m/book.mp3 ", "Chapter 1", "Author", 120_000, "mid").unwrap();
        assert_eq!(moved.id, first.id);
        let stored = list(&path);
        assert_eq!(stored.len(), 1, "one bookmark per track");
        assert_eq!(stored[0].position_ms, 120_000);
        assert_eq!(stored[0].note, "mid");
    }

    #[test]
    fn rejects_empty_paths_and_zero_positions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookmarks.json");
        assert!(upsert(&path, "", "t", "a", 1_000, "").is_err());
        assert!(upsert(&path, "/m/x.mp3", "t", "a", 0, "").is_err());
        assert!(list(&path).is_empty());
    }

    #[test]
    fn newest_first_roundtrip_with_0600() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookmarks.json");
        let older = upsert(&path, "/m/a.mp3", "A", "x", 1_000, "").unwrap();
        let newer = upsert(&path, "/m/b.mp3", "B", "x", 2_000, "").unwrap();

        let stored = list(&path);
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].id, newer.id);
        assert_eq!(stored[1].id, older.id);

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        remove(&path, &older.id).unwrap();
        assert_eq!(list(&path).len(), 1);
        remove(&path, "missing").unwrap();
        assert_eq!(list(&path).len(), 1);
    }

    #[test]
    fn ids_are_stable_and_path_specific() {
        assert_eq!(bookmark_id("/m/a.mp3"), bookmark_id(" /m/a.mp3 "));
        assert_ne!(bookmark_id("/m/a.mp3"), bookmark_id("/m/b.mp3"));
    }
}
