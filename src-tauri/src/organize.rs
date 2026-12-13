//! File organization (MusicBee-style "Organize files"): plan + apply moves
//! into `<artist>/<album>/<NN - title>.<ext>` under the library root.
//! Dry-run first: nothing touches the disk until `apply_moves`.

use crate::library::LocalTrack;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MoveOp {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct OrganizePlan {
    pub moves: Vec<MoveOp>,
    /// Files that already sit at their target (or were skipped).
    pub skipped: Vec<String>,
}

fn sanitize(part: &str) -> String {
    let cleaned: String = part
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    cleaned.trim().trim_matches('.').to_owned()
}

/// Default MusicBee-style layout.
pub const DEFAULT_TEMPLATE: &str = "{artist}/{album}/{track} - {title}.{ext}";

/// A template must at least name the file and keep its extension.
fn validate_template(template: &str) -> Result<&str, String> {
    let tpl = template.trim();
    if tpl.is_empty() {
        return Err("organize template is empty".into());
    }
    if !tpl.contains("{title}") || !tpl.contains("{ext}") {
        return Err("organize template must contain {title} and {ext}".into());
    }
    Ok(tpl)
}

fn extension_for(track: &LocalTrack) -> String {
    Path::new(&track.path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp3")
        .to_lowercase()
}

/// Compute the destination path for one track under `root` using a template.
///
/// Placeholders: `{artist}`, `{album_artist}`, `{album}`, `{title}`, `{track}`,
/// `{disc}`, `{year}`, `{genre}`, `{ext}`. Missing values collapse cleanly:
/// empty segments are dropped and leftover separators trimmed.
pub fn target_for_with(root: &Path, track: &LocalTrack, template: &str) -> Result<PathBuf, String> {
    let tpl = validate_template(template)?;
    let artist = track.artist.clone().unwrap_or_else(|| "Unknown Artist".into());
    let album = track.album.clone().unwrap_or_else(|| "Unknown Album".into());
    let album_artist = track.album_artist.clone().unwrap_or_else(|| artist.clone());
    let ext = extension_for(track);
    let segments: Vec<&str> = tpl.split('/').collect();
    let last = segments.len().saturating_sub(1);

    let mut out = root.to_path_buf();
    for (index, raw) in segments.iter().enumerate() {
        let rendered = raw
            .replace("{album_artist}", &album_artist)
            .replace("{artist}", &artist)
            .replace("{album}", &album)
            .replace("{title}", &track.title)
            .replace("{year}", &track.year.map(|y| y.to_string()).unwrap_or_default())
            .replace("{track}", &track.track.map(|t| format!("{t:02}")).unwrap_or_default())
            .replace("{disc}", &track.disc.map(|d| d.to_string()).unwrap_or_default())
            .replace("{genre}", track.genre.as_deref().unwrap_or(""))
            .replace("{ext}", &ext);
        let cleaned = sanitize(&rendered)
            .trim_matches(|c: char| c == '-' || c == '_' || c.is_whitespace())
            .trim()
            .to_owned();
        if cleaned.is_empty() {
            if index == last {
                return Err("organize template produced an empty file name".into());
            }
            continue;
        }
        out.push(cleaned);
    }
    Ok(out)
}

/// Build the move plan for the whole library with a custom template.
pub fn plan_organize_with(
    root: &str,
    tracks: &[LocalTrack],
    template: &str,
) -> Result<OrganizePlan, String> {
    validate_template(template)?;
    let root_path = PathBuf::from(root);
    let mut plan = OrganizePlan::default();
    let mut planned: std::collections::HashSet<String> = std::collections::HashSet::new();
    for track in tracks {
        let target = target_for_with(&root_path, track, template)?;
        let from = PathBuf::from(&track.path);
        if target == from {
            plan.skipped.push(track.path.clone());
            continue;
        }
        if target.exists() {
            plan.skipped.push(format!("{} (target exists)", track.path));
            continue;
        }
        // Two tracks with identical tags map to the same file name; renaming
        // the second one would silently overwrite the first.
        let target_key = target.to_string_lossy().to_string();
        if !planned.insert(target_key.clone()) {
            plan.skipped.push(format!("{} (duplicate target {target_key})", track.path));
            continue;
        }
        plan.moves.push(MoveOp {
            from: track.path.clone(),
            to: target_key,
        });
    }
    Ok(plan)
}

/// Build the move plan for the whole library (default template, no disk writes).
#[cfg(test)]
pub fn plan_organize(root: &str, tracks: &[LocalTrack]) -> OrganizePlan {
    plan_organize_with(root, tracks, DEFAULT_TEMPLATE).unwrap_or_default()
}

/// Execute a plan, reporting the moves that actually happened.
pub fn apply_moves_tracked(moves: &[MoveOp]) -> (Vec<MoveOp>, Vec<String>) {
    let mut applied = Vec::new();
    let mut errors = Vec::new();
    for op in moves {
        let from = Path::new(&op.from);
        let to = Path::new(&op.to);
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(from, to)
        })();
        match result {
            Ok(()) => applied.push(op.clone()),
            Err(e) => errors.push(format!("{}: {e}", op.from)),
        }
    }
    (applied, errors)
}

/// Execute a plan. Returns (moved, errors); one failure never aborts the rest.
#[cfg(test)]
pub fn apply_moves(moves: &[MoveOp]) -> (usize, Vec<String>) {
    let (applied, errors) = apply_moves_tracked(moves);
    (applied.len(), errors)
}

/// Execute a plan, refusing paths outside the library root first.
pub fn apply_moves_within(root: &Path, moves: &[MoveOp]) -> (Vec<MoveOp>, Vec<String>) {
    let mut allowed = Vec::new();
    let mut errors = Vec::new();
    for op in moves {
        if !crate::file_ops::is_within(root, Path::new(&op.from)) {
            errors.push(format!("{}: outside the library folder", op.from));
            continue;
        }
        if !crate::file_ops::is_within_allow_missing(root, Path::new(&op.to)) {
            errors.push(format!("{}: destination outside the library folder", op.to));
            continue;
        }
        allowed.push(op.clone());
    }
    let (applied, move_errors) = apply_moves_tracked(&allowed);
    errors.extend(move_errors);
    (applied, errors)
}

/// Reverse applied moves (target -> original path). Existing files are kept.
pub fn undo_moves(moves: &[MoveOp]) -> (usize, Vec<String>) {
    let mut restored = 0usize;
    let mut errors = Vec::new();
    for op in moves {
        let original = Path::new(&op.from);
        let current = Path::new(&op.to);
        if original.exists() {
            errors.push(format!("{}: original path already exists", op.from));
            continue;
        }
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = original.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(current, original)
        })();
        match result {
            Ok(()) => restored += 1,
            Err(e) => errors.push(format!("{}: {e}", op.to)),
        }
    }
    (restored, errors)
}

/// Moves that could not be undone (their target still exists).
pub fn remaining_after_undo(moves: &[MoveOp]) -> Vec<MoveOp> {
    moves
        .iter()
        .filter(|op| Path::new(&op.to).exists())
        .cloned()
        .collect()
}

/// Remember the last applied plan so "Undo last organize" works across restarts.
pub fn save_last_plan(path: &Path, moves: &[MoveOp]) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let parent = path
        .parent()
        .ok_or_else(|| "organize plan path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(moves).map_err(|e| e.to_string())?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

pub fn load_last_plan(path: &Path) -> Vec<MoveOp> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn clear_last_plan(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, title: &str, artist: Option<&str>, album: Option<&str>, track_no: Option<u32>) -> LocalTrack {
        LocalTrack {
            path: path.into(),
            title: title.into(),
            artist: artist.map(str::to_owned),
            album: album.map(str::to_owned),
            duration: 100,
            track: track_no,
            year: None,
            genre: None,
            album_artist: None,
            replay_gain: None,
            album_replay_gain: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
        }
    }

    #[test]
    fn plan_and_apply_move_into_artist_album_tree() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        // Real playable file copied under a messy name.
        let messy = dir.path().join("messy name.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &messy,
        )
        .unwrap();

        let tracks = vec![track(
            messy.to_str().unwrap(),
            "My Song: Remix?",
            Some("Some Artist"),
            Some("Some Album"),
            Some(3),
        )];
        let plan = plan_organize(root, &tracks);
        assert_eq!(plan.moves.len(), 1);
        let expected = dir
            .path()
            .join("Some Artist")
            .join("Some Album")
            .join("03 - My Song_ Remix_.mp3");
        assert_eq!(PathBuf::from(&plan.moves[0].to), expected);

        let (moved, errors) = apply_moves(&plan.moves);
        assert_eq!(moved, 1, "errors: {errors:?}");
        assert!(expected.exists());
        assert!(!messy.exists());
        drop(dir);
    }

    #[test]
    fn plan_skips_files_already_at_target() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let target = dir.path().join("A").join("B").join("01 - T.mp3");
        let tracks = vec![track(target.to_str().unwrap(), "T", Some("A"), Some("B"), Some(1))];
        let plan = plan_organize(root, &tracks);
        assert!(plan.moves.is_empty());
        assert_eq!(plan.skipped.len(), 1);
        drop(dir);
    }

    #[test]
    fn template_renders_placeholders_sanitizes_and_validates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let t = track("/m/x.mp3", "My/Song", Some("Art"), Some("Alb"), Some(7));

        let p = target_for_with(root, &t, "{artist}/{album}/{track} - {title}.{ext}").unwrap();
        assert_eq!(p, root.join("Art").join("Alb").join("07 - My_Song.mp3"));

        // album_artist falls back to artist; an empty year segment is dropped
        let p2 = target_for_with(root, &t, "{album_artist}/{year}/{title}.{ext}").unwrap();
        assert_eq!(p2, root.join("Art").join("My_Song.mp3"));

        // artist/album fall back to Unknown *
        let anon = track("/m/y.flac", "T", None, None, None);
        let p3 = target_for_with(root, &anon, "{artist}/{album}/{title}.{ext}").unwrap();
        assert_eq!(
            p3,
            root.join("Unknown Artist").join("Unknown Album").join("T.flac")
        );

        // validation: template must carry a filename and extension
        assert!(target_for_with(root, &t, "").is_err());
        assert!(target_for_with(root, &t, "{artist}/{album}").is_err());
        assert!(target_for_with(root, &t, "{title}").is_err());
    }

    #[test]
    fn apply_tracked_then_undo_restores_original_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let messy = dir.path().join("messy.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &messy,
        )
        .unwrap();

        let tracks = vec![track(
            messy.to_str().unwrap(),
            "Song",
            Some("Artist"),
            Some("Album"),
            Some(1),
        )];
        let plan = plan_organize_with(root, &tracks, "{artist}/{album}/{track} - {title}.{ext}")
            .unwrap();
        let (applied, errors) = apply_moves_tracked(&plan.moves);
        assert_eq!(applied.len(), 1, "errors: {errors:?}");
        let moved_to = PathBuf::from(&applied[0].to);
        assert!(moved_to.exists());
        assert!(!messy.exists());

        let (undone, undo_errors) = undo_moves(&applied);
        assert_eq!(undone, 1, "errors: {undo_errors:?}");
        assert!(messy.exists());
        assert!(!moved_to.exists());
    }

    #[test]
    fn apply_refuses_files_outside_the_library_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(&root).unwrap();
        let outside = dir.path().join("outside.mp3");
        std::fs::write(&outside, b"x").unwrap();

        let moves = vec![MoveOp {
            from: outside.to_string_lossy().to_string(),
            to: root.join("x.mp3").to_string_lossy().to_string(),
        }];
        let (applied, errors) = apply_moves_within(&root, &moves);
        assert!(applied.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("outside the library folder"));
        assert!(outside.exists(), "the outside file must stay untouched");
    }

    #[test]
    fn undo_refuses_to_overwrite_an_existing_original() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("orig.mp3");
        std::fs::write(&original, b"original").unwrap();
        let moved = dir.path().join("moved.mp3");
        std::fs::write(&moved, b"moved").unwrap();
        let moves = vec![MoveOp {
            from: original.to_string_lossy().to_string(),
            to: moved.to_string_lossy().to_string(),
        }];
        let (restored, errors) = undo_moves(&moves);
        assert_eq!((restored, errors.len()), (0, 1));
        assert!(errors[0].contains("original path already exists"));
        assert_eq!(std::fs::read(&original).unwrap(), b"original");
        assert_eq!(std::fs::read(&moved).unwrap(), b"moved");
        // the plan stays available for a retry
        assert_eq!(remaining_after_undo(&moves).len(), 1);
    }

    #[test]
    fn last_plan_file_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("organize_last.json");
        save_last_plan(
            &path,
            &[MoveOp {
                from: "/m/a.mp3".into(),
                to: "/m/b.mp3".into(),
            }],
        )
        .unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn plan_never_targets_the_same_destination_twice() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let make = |name: &str| {
            let path = dir.path().join(name);
            std::fs::copy(
                format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
                &path,
            )
            .unwrap();
            path.to_string_lossy().to_string()
        };
        let a = make("a.mp3");
        let b = make("b.mp3");
        let tracks = vec![
            track(&a, "Song", Some("Artist"), Some("Album"), Some(1)),
            track(&b, "Song", Some("Artist"), Some("Album"), Some(1)),
        ];
        let plan = plan_organize(root, &tracks);
        let mut targets: Vec<&str> = plan.moves.iter().map(|m| m.to.as_str()).collect();
        targets.sort_unstable();
        targets.dedup();
        assert_eq!(targets.len(), plan.moves.len(), "duplicate destinations overwrite a file");
        assert_eq!(plan.moves.len(), 1);
        assert_eq!(plan.skipped.len(), 1);
    }

    #[test]
    fn apply_refuses_a_destination_outside_the_library_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(&root).unwrap();
        let inside = root.join("song.mp3");
        std::fs::write(&inside, b"data").unwrap();
        let outside = dir.path().join("precious.txt");
        std::fs::write(&outside, b"keep").unwrap();

        let moves = vec![MoveOp {
            from: inside.to_string_lossy().to_string(),
            to: outside.to_string_lossy().to_string(),
        }];
        let (applied, errors) = apply_moves_within(&root, &moves);
        assert!(applied.is_empty());
        assert_eq!(errors.len(), 1);
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
        assert!(inside.exists());
    }

    #[test]
    fn last_plan_roundtrip_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("organize_last.json");
        let moves = vec![MoveOp {
            from: "/m/a.mp3".into(),
            to: "/m/A/b.mp3".into(),
        }];
        save_last_plan(&path, &moves).unwrap();
        assert_eq!(load_last_plan(&path), moves);
        clear_last_plan(&path).unwrap();
        assert!(load_last_plan(&path).is_empty());
        // clearing twice is a clean no-op
        clear_last_plan(&path).unwrap();
    }
}
