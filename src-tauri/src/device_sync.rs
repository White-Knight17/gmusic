//! Sync the library to a mounted device (MusicBee's "Device Synchronisation").
//!
//! Copies files into a target folder (a phone, an SD card, a USB stick) using
//! the same template language as "Organize". The **source is only read**: this
//! module never moves or deletes anything in the library.

use crate::library::LocalTrack;
use crate::organize::target_for_with;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SyncOp {
    pub from: String,
    pub to: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SyncPlan {
    pub copies: Vec<SyncOp>,
    /// Already present with the same size.
    pub skipped: usize,
    pub total_bytes: u64,
}

/// Compute what would be copied. Files already on the device with the same size
/// are skipped, so a second run is cheap.
pub fn plan(root: &Path, tracks: &[LocalTrack], template: &str) -> SyncPlan {
    let mut plan = SyncPlan::default();
    for track in tracks {
        let Ok(target) = target_for_with(root, track, template) else {
            continue;
        };
        let source = Path::new(&track.path);
        let Ok(meta) = std::fs::metadata(source) else {
            continue;
        };
        if let Ok(existing) = std::fs::metadata(&target)
            && existing.len() == meta.len()
        {
            plan.skipped += 1;
            continue;
        }
        plan.total_bytes += meta.len();
        plan.copies.push(SyncOp {
            from: track.path.clone(),
            to: target.to_string_lossy().into_owned(),
            bytes: meta.len(),
        });
    }
    plan
}

/// Copy the planned files, creating folders as needed.
pub fn apply(copies: &[SyncOp]) -> (usize, Vec<String>) {
    let mut done = 0;
    let mut errors = Vec::new();
    for op in copies {
        let target = PathBuf::from(&op.to);
        if let Some(parent) = target.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            errors.push(format!("{}: {e}", op.to));
            continue;
        }
        match std::fs::copy(&op.from, &target) {
            Ok(_) => done += 1,
            Err(e) => errors.push(format!("{}: {e}", op.to)),
        }
    }
    (done, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(dir: &Path, name: &str, bytes: &[u8]) -> LocalTrack {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        LocalTrack {
            path: path.to_string_lossy().into_owned(),
            title: "Song".into(),
            artist: Some("Artist".into()),
            album: Some("Album".into()),
            duration: 1,
            track: Some(1),
            year: Some(2020),
            genre: Some("Rock".into()),
            album_artist: Some("Artist".into()),
            replay_gain: None,
            album_replay_gain: None,
            disc: Some(1),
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
    fn plans_with_the_template_and_skips_identical_files() {
        let lib = tempfile::tempdir().unwrap();
        let device = tempfile::tempdir().unwrap();
        let t = track(lib.path(), "a.mp3", b"hello");

        let template = "{album_artist}/{album}/{track} - {title}.{ext}";
        let first = plan(device.path(), std::slice::from_ref(&t), template);
        assert_eq!(first.copies.len(), 1);
        assert_eq!(first.skipped, 0);
        assert!(first.copies[0].to.ends_with("Artist/Album/01 - Song.mp3"));

        let (done, errors) = apply(&first.copies);
        assert_eq!(done, 1);
        assert!(errors.is_empty());
        assert!(Path::new(&first.copies[0].to).exists());

        // Second run: same size on the device → skipped, nothing copied.
        let second = plan(device.path(), std::slice::from_ref(&t), template);
        assert_eq!(second.copies.len(), 0);
        assert_eq!(second.skipped, 1);

        // The library file was never touched.
        assert_eq!(std::fs::read(&t.path).unwrap(), b"hello");
    }

    #[test]
    fn copies_again_when_the_device_file_differs() {
        let lib = tempfile::tempdir().unwrap();
        let device = tempfile::tempdir().unwrap();
        let t = track(lib.path(), "b.mp3", b"new-content");
        let template = "{title}.{ext}";
        let target = device.path().join("Song.mp3");
        std::fs::write(&target, b"old").unwrap();

        let plan = plan(device.path(), std::slice::from_ref(&t), template);
        assert_eq!(plan.copies.len(), 1);
        let (done, _) = apply(&plan.copies);
        assert_eq!(done, 1);
        assert_eq!(std::fs::read(&target).unwrap(), b"new-content");
    }

    #[test]
    fn ignores_missing_sources_and_bad_templates() {
        let device = tempfile::tempdir().unwrap();
        let missing = LocalTrack {
            path: "/nonexistent/x.mp3".into(),
            title: "x".into(),
            artist: None,
            album: None,
            duration: 1,
            track: None,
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
        };
        assert_eq!(plan(device.path(), &[missing], "{title}.{ext}").copies.len(), 0);
    }
}
