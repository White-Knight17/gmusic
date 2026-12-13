//! Inbox bookkeeping: files the user already processed.
//!
//! MusicBee's Inbox is a staging area. Rather than moving files around (and
//! risking the user's library layout), we persist the set of paths marked as
//! processed and hide them from the Inbox listing. Restoring is just removing
//! the path from that set.

use serde::{Deserialize, Serialize};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct InboxFile {
    processed: Vec<String>,
}

fn load(path: &Path) -> InboxFile {
    let Ok(text) = std::fs::read_to_string(path) else {
        return InboxFile { processed: Vec::new() };
    };
    serde_json::from_str(&text).unwrap_or(InboxFile { processed: Vec::new() })
}

fn write(path: &Path, file: &InboxFile) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "inbox path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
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

/// Every path currently marked as processed.
pub fn load_processed(path: &Path) -> Vec<String> {
    load(path).processed
}

/// Mark paths as processed. Idempotent: returns how many were new.
pub fn mark_processed(path: &Path, paths: &[String]) -> Result<usize, String> {
    let mut file = load(path);
    let before = file.processed.len();
    for candidate in paths {
        let trimmed = candidate.trim();
        if trimmed.is_empty() || file.processed.iter().any(|p| p == trimmed) {
            continue;
        }
        file.processed.push(trimmed.to_owned());
    }
    let added = file.processed.len() - before;
    if added > 0 {
        write(path, &file)?;
    }
    Ok(added)
}

/// Remove paths from the processed set (an empty list clears it). Returns how
/// many entries were actually removed.
pub fn restore(path: &Path, paths: &[String]) -> Result<usize, String> {
    let mut file = load(path);
    let before = file.processed.len();
    if paths.is_empty() {
        file.processed.clear();
    } else {
        file.processed.retain(|p| !paths.iter().any(|x| x.trim() == p));
    }
    let removed = before - file.processed.len();
    if removed > 0 {
        write(path, &file)?;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_is_idempotent_and_persists_with_0600() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.json");
        assert_eq!(
            mark_processed(&path, &["/m/a.flac".into(), "/m/b.flac".into()]).unwrap(),
            2
        );
        // marking the same paths again adds nothing
        assert_eq!(mark_processed(&path, &["/m/a.flac".into()]).unwrap(), 0);
        assert_eq!(load_processed(&path), vec!["/m/a.flac", "/m/b.flac"]);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn restore_removes_selected_or_clears_all() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.json");
        mark_processed(&path, &["/m/a.flac".into(), "/m/b.flac".into()]).unwrap();
        assert_eq!(restore(&path, &["/m/a.flac".into()]).unwrap(), 1);
        assert_eq!(load_processed(&path), vec!["/m/b.flac"]);
        assert_eq!(restore(&path, &[]).unwrap(), 1);
        assert!(load_processed(&path).is_empty());
        // restoring when nothing matches is a clean no-op
        assert_eq!(restore(&path, &["/m/zzz.flac".into()]).unwrap(), 0);
    }

    #[test]
    fn load_missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_processed(&dir.path().join("none.json")).is_empty());
    }
}
