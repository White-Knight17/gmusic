//! Filesystem actions exposed to the UI (duplicates panel).
//!
//! Deletion is deliberately recoverable: files go to the desktop trash via
//! `gio trash`, never `unlink`. Anything outside the configured library
//! folder is refused before the command is even attempted.

use std::path::{Component, Path, PathBuf};

/// True only when `candidate` resolves to a path inside `root`.
pub fn is_within(root: &Path, candidate: &Path) -> bool {
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let Ok(candidate) = candidate.canonicalize() else {
        return false;
    };
    candidate.starts_with(&root) && candidate != root
}

/// Lexically resolve `.`/`..` without touching the filesystem.
fn normalize(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

/// Like `is_within`, but the candidate may not exist yet (organize targets).
pub fn is_within_allow_missing(root: &Path, candidate: &Path) -> bool {
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let Some(normalized) = normalize(candidate) else {
        return false;
    };
    if normalized == root {
        return false;
    }
    let mut existing = normalized.as_path();
    while !existing.exists() {
        match existing.parent() {
            Some(parent) => existing = parent,
            None => return false,
        }
    }
    let Ok(existing) = existing.canonicalize() else {
        return false;
    };
    existing.starts_with(&root)
}

/// Move library files to the desktop trash. Returns (moved, failures).
pub fn trash_paths(root: &Path, paths: &[String]) -> (usize, Vec<String>) {
    let mut moved = 0usize;
    let mut failures = Vec::new();
    for raw in paths {
        let path = Path::new(raw);
        if !is_within(root, path) {
            failures.push(format!("{raw}: outside the library folder"));
            continue;
        }
        match std::process::Command::new("gio")
            .args(["trash", "--"])
            .arg(path)
            .status()
        {
            Ok(status) if status.success() => moved += 1,
            Ok(status) => failures.push(format!("{raw}: gio trash exited with {status}")),
            Err(err) => failures.push(format!("{raw}: gio trash unavailable ({err})")),
        }
    }
    (moved, failures)
}

/// Open a URL in the system browser. Only https is accepted, so a crafted
/// string can never become a local command.
pub fn open_external(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("invalid url ({e})"))?;
    if parsed.scheme() != "https" {
        return Err("only https urls are allowed".into());
    }
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("xdg-open unavailable ({e})"))
}

/// Open the containing folder in the desktop file manager. Non-blocking.
pub fn reveal(path: &str) -> Result<(), String> {
    let parent = Path::new(path)
        .parent()
        .ok_or_else(|| "path has no parent folder".to_string())?;
    std::process::Command::new("xdg-open")
        .arg(parent)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("xdg-open unavailable ({e})"))
}

/// Directory that holds `path`, or the path itself when it has no parent.
#[allow(dead_code)]
pub fn parent_dir(path: &str) -> PathBuf {
    Path::new(path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_within_only_accepts_real_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let inner = root.join("album/song.flac");
        std::fs::create_dir_all(inner.parent().unwrap()).unwrap();
        std::fs::write(&inner, b"x").unwrap();

        assert!(is_within(root, &inner));
        assert!(!is_within(root, root), "the root itself is not a track");
        assert!(!is_within(root, &root.join("missing.flac")));
        assert!(!is_within(root, Path::new("/etc/passwd")));

        // sibling directory sharing the root's name prefix must not pass
        let sibling = dir.path().with_file_name("root-sibling");
        std::fs::create_dir_all(&sibling).unwrap();
        let evil = sibling.join("song.flac");
        std::fs::write(&evil, b"x").unwrap();
        assert!(!is_within(root, &evil));
    }

    #[test]
    fn trash_refuses_paths_outside_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(&root).unwrap();
        let outside = dir.path().join("outside.flac");
        std::fs::write(&outside, b"x").unwrap();

        let (moved, failures) = trash_paths(&root, &[outside.to_string_lossy().to_string()]);
        assert_eq!(moved, 0);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("outside the library folder"));
        // the file is untouched
        assert!(outside.exists());
    }

    #[test]
    fn trash_with_no_paths_is_a_noop() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(trash_paths(dir.path(), &[]), (0, Vec::new()));
    }

    #[test]
    fn parent_dir_returns_the_containing_folder() {
        assert_eq!(parent_dir("/m/album/song.flac"), Path::new("/m/album"));
    }
}
