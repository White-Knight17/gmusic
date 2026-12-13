//! Configuration backup / restore (MusicBee's "Backup library").
//!
//! One JSON bundle with the app-side state files plus the browser settings.
//! **Credentials are never included**: `config.json` (Navidrome password) and
//! `soundcloud.json` (client id) are excluded on purpose.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Files that are safe to export and restore.
pub const ALLOWED: &[&str] = &[
    "playlists.json",
    "smart_playlists.json",
    "ratings.json",
    "eq.json",
    "podcasts.json",
    "podcast_progress.json",
    "podcast_cache.json",
    "inbox.json",
    "bookmarks.json",
    "stats.json",
    "skips.json",
    "favorites.json",
    "radio_favorites.json",
    "organize_last.json",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Bundle {
    pub version: u32,
    pub created_at: u64,
    /// File name → parsed JSON content.
    #[serde(default)]
    pub files: BTreeMap<String, serde_json::Value>,
    /// `mbb.*` settings from the webview.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// Track path → stars, the `ratings` table of `library.db` (the command
    /// fills it; `apply()` never writes it).
    #[serde(default)]
    pub ratings: BTreeMap<String, u8>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Read the state files into a bundle (missing files are simply skipped).
pub fn collect(dir: &Path, settings: BTreeMap<String, String>) -> Bundle {
    let mut files = BTreeMap::new();
    for name in ALLOWED {
        let path = dir.join(name);
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
        {
            files.insert((*name).to_owned(), value);
        }
    }
    Bundle {
        version: 1,
        created_at: now_secs(),
        files,
        settings,
        ratings: BTreeMap::new(),
    }
}

/// Write the bundle to `destination` and return the path written.
pub fn write_bundle(destination: &Path, bundle: &Bundle) -> Result<PathBuf, String> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(bundle).map_err(|e| e.to_string())?;
    std::fs::write(destination, json).map_err(|e| e.to_string())?;
    Ok(destination.to_path_buf())
}

pub fn read_bundle(source: &Path) -> Result<Bundle, String> {
    let text = std::fs::read_to_string(source).map_err(|e| e.to_string())?;
    let bundle: Bundle = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if bundle.version != 1 {
        return Err(format!("unsupported backup version {}", bundle.version));
    }
    Ok(bundle)
}

/// Restore the allow-listed files into `dir`; returns how many were written.
pub fn apply(dir: &Path, bundle: &Bundle) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut written = 0;
    for (name, value) in &bundle.files {
        if !ALLOWED.contains(&name.as_str()) {
            continue;
        }
        let json = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        let handle = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| e.to_string())?;
        handle
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| e.to_string())?;
        written += 1;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_allowed_files_and_skips_credentials() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ratings.json"), r#"{"ratings":{"/m/a":5}}"#).unwrap();
        std::fs::write(dir.path().join("stats.json"), r#"{"tracks":{}}"#).unwrap();
        // must never be exported
        std::fs::write(dir.path().join("config.json"), r#"{"password":"secret"}"#).unwrap();
        std::fs::write(dir.path().join("soundcloud.json"), r#"{"client_id":"x"}"#).unwrap();

        let mut settings = BTreeMap::new();
        settings.insert("mbb.theme".to_owned(), "gruvbox-dark".to_owned());
        let bundle = collect(dir.path(), settings);
        assert_eq!(bundle.files.len(), 2);
        assert!(!bundle.files.contains_key("config.json"));
        assert!(!bundle.files.contains_key("soundcloud.json"));

        let out = dir.path().join("backup.json");
        write_bundle(&out, &bundle).unwrap();
        let read = read_bundle(&out).unwrap();
        assert_eq!(read.settings.get("mbb.theme").map(String::as_str), Some("gruvbox-dark"));

        // Restore into a fresh directory.
        let target = tempfile::tempdir().unwrap();
        assert_eq!(apply(target.path(), &read).unwrap(), 2);
        let restored = std::fs::read_to_string(target.path().join("ratings.json")).unwrap();
        assert!(restored.contains("/m/a"));
        let mode = std::fs::metadata(target.path().join("ratings.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_bundle_carries_the_stars_and_restores_them() {
        let source = tempfile::tempdir().unwrap();
        let source_db = source.path().join("library.db");
        crate::ratings::set_rating(&source_db, "/m/a.flac", 5).unwrap();
        crate::ratings::set_rating(&source_db, "/m/b.flac", 3).unwrap();

        // What `backup_write` does: collect, then attach the stars.
        let mut bundle = collect(source.path(), BTreeMap::new());
        bundle.ratings = crate::ratings::load(&source_db);
        assert_eq!(bundle.ratings.len(), 2);

        let path = source.path().join("backup.json");
        write_bundle(&path, &bundle).unwrap();
        let read = read_bundle(&path).unwrap();
        assert_eq!(read.version, 1, "the field grows, the bundle version does not");
        assert_eq!(read.ratings.get("/m/a.flac"), Some(&5));

        // A fresh config dir where a third star was set *after* the backup: it
        // is not in the bundle, so the merge must leave it alone.
        let target = tempfile::tempdir().unwrap();
        let target_db = target.path().join("library.db");
        crate::ratings::set_rating(&target_db, "/m/later.flac", 4).unwrap();

        // What `backup_restore` does: apply the files, then merge the stars.
        apply(target.path(), &read).unwrap();
        let applied = crate::ratings::merge_from_bundle(&target_db, &read.ratings).unwrap();
        assert_eq!(applied, 2);

        let restored = crate::ratings::load(&target_db);
        assert_eq!(restored.get("/m/a.flac"), Some(&5));
        assert_eq!(restored.get("/m/b.flac"), Some(&3));
        assert_eq!(
            restored.get("/m/later.flac"),
            Some(&4),
            "a star rated after the backup survives the restore"
        );
        assert_eq!(restored.len(), 3);

        // `cargo test --nocapture` shows the observed state of the roundtrip.
        println!(
            "bundle: {}",
            std::fs::read_to_string(&path).unwrap_or_default()
        );
        println!("source ratings: {:?}", crate::ratings::load(&source_db));
        println!("target ratings after restore: {restored:?}");
    }

    #[test]
    fn an_older_bundle_without_stars_still_opens_and_changes_no_rating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.json");
        std::fs::write(&path, r#"{"version":1,"created_at":0,"files":{},"settings":{}}"#)
            .unwrap();

        let bundle = read_bundle(&path).unwrap();
        assert!(bundle.ratings.is_empty(), "a bundle without the field carries no stars");

        let target = tempfile::tempdir().unwrap();
        let db = target.path().join("library.db");
        crate::ratings::set_rating(&db, "/m/kept.flac", 4).unwrap();

        apply(target.path(), &bundle).unwrap();
        assert_eq!(crate::ratings::merge_from_bundle(&db, &bundle.ratings).unwrap(), 0);

        let after = crate::ratings::load(&db);
        assert_eq!(after.len(), 1);
        assert_eq!(after.get("/m/kept.flac"), Some(&4));
    }

    #[test]
    fn ignores_unknown_files_and_bad_versions() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = BTreeMap::new();
        files.insert("evil.json".to_owned(), serde_json::json!({"x": 1}));
        let bundle = Bundle {
            version: 1,
            created_at: 0,
            files,
            settings: BTreeMap::new(),
            ratings: BTreeMap::new(),
        };
        assert_eq!(apply(dir.path(), &bundle).unwrap(), 0);
        assert!(!dir.path().join("evil.json").exists());

        let path = dir.path().join("b.json");
        let mut bad = bundle.clone();
        bad.version = 99;
        write_bundle(&path, &bad).unwrap();
        assert!(read_bundle(&path).is_err());
    }

    #[test]
    fn a_missing_backup_reports_an_error() {
        assert!(read_bundle(Path::new("/nonexistent/backup.json")).is_err());
    }

    /// The ♥ is user data like a playlist: a backup that dropped it would repeat
    /// the mistake the stars used to have.
    #[test]
    fn a_bundle_carries_the_local_favorites() {
        let source = tempfile::tempdir().unwrap();
        let favorites = source.path().join("favorites.json");
        crate::favorites::set(&favorites, "/m/a.flac", true).unwrap();
        crate::favorites::set(&favorites, "/m/b.flac", true).unwrap();

        let bundle = collect(source.path(), BTreeMap::new());
        assert!(
            bundle.files.contains_key("favorites.json"),
            "the sidecar is allow-listed"
        );

        let path = source.path().join("backup.json");
        write_bundle(&path, &bundle).unwrap();
        let read = read_bundle(&path).unwrap();

        let target = tempfile::tempdir().unwrap();
        apply(target.path(), &read).unwrap();
        let restored = crate::favorites::load(&target.path().join("favorites.json"));
        assert_eq!(restored.len(), 2);
        assert!(restored.contains("/m/a.flac"));
        assert!(restored.contains("/m/b.flac"));
    }
}
