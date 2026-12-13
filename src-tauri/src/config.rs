//! Persisted server configuration (the app config dir, `config.json`).
//!
//! The file holds the credentials required by the legacy Subsonic auth
//! protocol (the password is needed to compute the request token), never
//! leaves the machine, and is written with mode 0600.

use crate::renderer::RendererPreference;
use serde::{Deserialize, Serialize};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerConfig {
    pub server_url: String,
    pub user: String,
    pub password: String,
    /// Local music folder (local-first library, MusicBee style).
    #[serde(default)]
    pub local_folder: Option<String>,
    /// Music folders in use. The single `local_folder` above is the legacy
    /// field: `folders()` migrates it on the fly.
    #[serde(default)]
    pub local_folders: Vec<String>,
    /// Output device (the exact cpal name, e.g. `sysdefault:CARD=PCH`).
    /// `None` is the system default, which also takes over when the stored
    /// device disappears.
    #[serde(default)]
    pub audio_device: Option<String>,
    /// Ask the device for the file's own sample rate instead of its default
    /// (shared transport, S9a). `serde(default)` keeps it opt-out for files
    /// written before this setting existed.
    #[serde(default = "default_true")]
    pub audio_native_rate: bool,
    /// Exclusive (bit-perfect) output (S10): open the ALSA `hw:` PCM with the
    /// file's own rate and depth instead of going through the shared mixer.
    #[serde(default)]
    pub audio_exclusive: bool,
    /// How the webview paints (T8). It has to live here and not in the webview:
    /// `renderer::apply()` reads it before WebKit exists. `serde(default)` keeps
    /// every 3.0 config loading, and an unknown value deserialises to
    /// `Automatic` instead of failing the whole file.
    #[serde(default)]
    pub renderer: RendererPreference,
}

fn default_true() -> bool {
    true
}

impl ServerConfig {
    /// Every folder the library scans, legacy field included.
    pub fn folders(&self) -> Vec<String> {
        if !self.local_folders.is_empty() {
            return self.local_folders.clone();
        }
        self.local_folder.iter().cloned().collect()
    }
}

pub fn save_config(path: &Path, cfg: &ServerConfig) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "config path has no parent directory".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| format!("creating config dir: {e}"))?;

    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("opening config file: {e}"))?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("setting config file mode: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("writing config file: {e}"))?;
    Ok(())
}

pub fn load_config(path: &Path) -> Option<ServerConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn sample() -> ServerConfig {
        ServerConfig {
            server_url: "https://navidrome.example.com".into(),
            user: "demo".into(),
            password: "s3cret".into(),
            local_folder: None,
            local_folders: vec![],
            audio_device: Some("sysdefault:CARD=PCH".into()),
            audio_native_rate: false,
            audio_exclusive: true,
            renderer: RendererPreference::Automatic,
        }
    }

    #[test]
    fn save_then_load_roundtrip_with_0600_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        save_config(&path, &sample()).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "config must not be group/other readable");

        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded, sample());
    }

    #[test]
    fn load_missing_file_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_config(&dir.path().join("missing.json")).is_none());
    }

    #[test]
    fn old_config_without_audio_fields_loads_with_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        // Exactly what an existing install wrote before the audio settings.
        std::fs::write(
            &path,
            r#"{"server_url":"https://navidrome.example.com","user":"demo","password":"s3cret","local_folder":"/music"}"#,
        )
        .unwrap();

        let loaded = load_config(&path).expect("an old config must keep loading");
        assert_eq!(loaded.audio_device, None, "no device means the system default");
        assert!(loaded.audio_native_rate, "follow the file's rate by default");
        assert!(
            !loaded.audio_exclusive,
            "shared mode is the default: exclusive is opt-in"
        );
        assert_eq!(loaded.folders(), vec!["/music".to_string()]);
    }

    #[test]
    fn audio_output_settings_survive_a_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        save_config(&path, &sample()).unwrap();

        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.audio_device.as_deref(), Some("sysdefault:CARD=PCH"));
        assert!(!loaded.audio_native_rate, "an opt-out must persist as well");
        assert!(loaded.audio_exclusive, "exclusive mode must survive a save");
    }

    #[test]
    fn a_config_without_the_painting_preference_is_automatic() {
        // Every 3.0 install has a `config.json` without this key: loading it
        // must keep working and mean "automatic" (T8).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(
            &path,
            r#"{"server_url":"https://navidrome.example.com","user":"demo","password":"s3cret"}"#,
        )
        .unwrap();

        let loaded = load_config(&path).expect("a 3.0 config must keep loading");
        assert_eq!(loaded.renderer, RendererPreference::Automatic);
    }

    #[test]
    fn the_painting_preference_survives_a_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = sample();
        cfg.renderer = RendererPreference::Software;
        save_config(&path, &cfg).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "config must not be group/other readable");
        assert_eq!(
            load_config(&path).unwrap().renderer,
            RendererPreference::Software,
            "the painting preference must survive a save"
        );
    }

    #[test]
    fn an_unknown_painting_preference_means_automatic() {
        // A hand-edited or future value must never keep the app from starting.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(
            &path,
            r#"{"server_url":"http://h:4533","user":"u","password":"p","renderer":"vulkan"}"#,
        )
        .unwrap();

        let loaded = load_config(&path).expect("an unknown value must not break loading");
        assert_eq!(loaded.renderer, RendererPreference::Automatic);
    }
}
