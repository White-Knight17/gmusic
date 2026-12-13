//! Multi-server profiles.
//!
//! `config.json` remains the ACTIVE profile so every existing command keeps
//! working untouched; `servers.json` (also 0600) holds the list of saved
//! profiles. Passwords never leave the Rust side: the frontend only ever
//! receives summaries.

use crate::config::ServerConfig;
use serde::{Deserialize, Serialize};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ServerProfile {
    pub id: String,
    /// User-facing label (defaults to `user@host`).
    pub name: String,
    pub server_url: String,
    pub user: String,
    pub password: String,
}

/// What the frontend is allowed to see (no password).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProfileSummary {
    pub id: String,
    pub name: String,
    pub server_url: String,
    pub user: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
struct ProfilesFile {
    #[serde(default)]
    active: String,
    #[serde(default)]
    profiles: Vec<ServerProfile>,
}

pub fn profiles_path_for(config_path: &Path) -> std::path::PathBuf {
    config_path.with_file_name("servers.json")
}

fn load(path: &Path) -> ProfilesFile {
    let Ok(text) = std::fs::read_to_string(path) else {
        return ProfilesFile::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn write(path: &Path, file: &ProfilesFile) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "profiles path has no parent".to_string())?;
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

fn label_for(cfg: &ServerConfig) -> String {
    let host = cfg
        .server_url
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    format!("{}@{host}", cfg.user)
}

fn new_id() -> String {
    use rand::Rng;
    hex::encode(rand::rng().random::<[u8; 6]>())
}

/// Save or refresh the profile for these credentials and mark it active.
pub fn upsert(path: &Path, cfg: &ServerConfig) -> Result<ProfileSummary, String> {
    let mut file = load(path);
    let existing = file
        .profiles
        .iter_mut()
        .find(|p| p.server_url == cfg.server_url && p.user == cfg.user);
    let profile = match existing {
        Some(profile) => {
            profile.password = cfg.password.clone();
            if profile.name.trim().is_empty() {
                profile.name = label_for(cfg);
            }
            profile.clone()
        }
        None => {
            let profile = ServerProfile {
                id: new_id(),
                name: label_for(cfg),
                server_url: cfg.server_url.clone(),
                user: cfg.user.clone(),
                password: cfg.password.clone(),
            };
            file.profiles.push(profile.clone());
            profile
        }
    };
    file.active = profile.id.clone();
    write(path, &file)?;
    Ok(summary(&profile, true))
}

fn summary(profile: &ServerProfile, active: bool) -> ProfileSummary {
    ProfileSummary {
        id: profile.id.clone(),
        name: profile.name.clone(),
        server_url: profile.server_url.clone(),
        user: profile.user.clone(),
        active,
    }
}

/// Profiles without secrets, plus which one is active.
pub fn list(path: &Path) -> (String, Vec<ProfileSummary>) {
    let file = load(path);
    let list = file
        .profiles
        .iter()
        .map(|p| summary(p, p.id == file.active))
        .collect();
    (file.active, list)
}

/// Make `id` the active profile: writes `config.json` and remembers the choice.
/// The local music folder is preserved from the current config.
pub fn switch(path: &Path, config_path: &Path, id: &str) -> Result<ServerConfig, String> {
    let mut file = load(path);
    let Some(profile) = file.profiles.iter().find(|p| p.id == id).cloned() else {
        return Err("server profile not found".into());
    };
    let (local_folder, local_folders, audio_device, audio_native_rate, audio_exclusive, renderer) =
        match crate::config::load_config(config_path) {
            Some(c) => {
                let folders = c.folders();
                (
                    c.local_folder,
                    folders,
                    c.audio_device,
                    c.audio_native_rate,
                    c.audio_exclusive,
                    c.renderer,
                )
            }
            None => (
                None,
                Vec::new(),
                None,
                true,
                false,
                crate::renderer::RendererPreference::default(),
            ),
        };
    let cfg = ServerConfig {
        server_url: profile.server_url.clone(),
        user: profile.user.clone(),
        password: profile.password.clone(),
        local_folder,
        local_folders,
        // Machine-local, like the music folders: switching server keeps them.
        audio_device,
        audio_native_rate,
        audio_exclusive,
        renderer,
    };
    crate::config::save_config(config_path, &cfg)?;
    file.active = profile.id;
    write(path, &file)?;
    Ok(cfg)
}

/// Remove a profile. When it was active, `config.json` is left untouched (the
/// user keeps a working connection until they switch or reconnect).
pub fn delete(path: &Path, id: &str) -> Result<bool, String> {
    let mut file = load(path);
    let before = file.profiles.len();
    file.profiles.retain(|p| p.id != id);
    if file.profiles.len() == before {
        return Ok(false);
    }
    if file.active == id {
        file.active.clear();
    }
    write(path, &file)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(url: &str, user: &str, password: &str, folder: Option<&str>) -> ServerConfig {
        ServerConfig {
            server_url: url.into(),
            user: user.into(),
            password: password.into(),
            local_folder: folder.map(str::to_owned),
            local_folders: vec![],
            audio_device: None,
            audio_native_rate: true,
            audio_exclusive: false,
            renderer: crate::renderer::RendererPreference::Automatic,
        }
    }

    #[test]
    fn upsert_dedupes_and_lists_without_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.json");

        let first = upsert(&path, &cfg("https://navidrome.example.com", "demo", "s3cret", None)).unwrap();
        assert_eq!(first.name, "demo@navidrome.example.com");
        assert!(first.active);

        // reconnecting to the same server updates the password, no duplicate
        upsert(&path, &cfg("https://navidrome.example.com", "demo", "newpass", None)).unwrap();
        let (first_active, first_list) = list(&path);
        assert_eq!(first_list.len(), 1);
        assert_eq!(first_active, first.id);
        assert!(first_list[0].active);

        upsert(&path, &cfg("http://other:4533", "someone", "pw", None)).unwrap();
        let (active, summaries) = list(&path);
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries.iter().filter(|p| p.active).count(), 1);
        assert!(summaries.iter().any(|p| p.id == active));
        // the serialized summary has no password field at all
        let json = serde_json::to_string(&summaries).unwrap();
        assert!(!json.contains("password"));
        assert!(!json.contains("newpass"));

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn switch_writes_the_active_config_and_keeps_the_local_folder() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.json");
        let profiles = dir.path().join("servers.json");

        crate::config::save_config(&config_path, &cfg("http://a:1", "u1", "p1", Some("/music")))
            .unwrap();
        let a = upsert(&profiles, &cfg("http://a:1", "u1", "p1", Some("/music"))).unwrap();
        let b = upsert(&profiles, &cfg("http://b:2", "u2", "p2", None)).unwrap();

        let active = switch(&profiles, &config_path, &a.id).unwrap();
        assert_eq!(active.server_url, "http://a:1");
        assert_eq!(active.local_folder.as_deref(), Some("/music"));
        let (active_id, _) = list(&profiles);
        assert_eq!(active_id, a.id);

        // the local folder survives even though profile b had none
        let active = switch(&profiles, &config_path, &b.id).unwrap();
        assert_eq!(active.user, "u2");
        assert_eq!(active.local_folder.as_deref(), Some("/music"));
        assert_eq!(crate::config::load_config(&config_path).unwrap().user, "u2");

        assert!(switch(&profiles, &config_path, "missing").is_err());
    }

    #[test]
    fn delete_removes_and_clears_active_only_when_needed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.json");
        let a = upsert(&path, &cfg("http://a:1", "u1", "p1", None)).unwrap();
        let b = upsert(&path, &cfg("http://b:2", "u2", "p2", None)).unwrap();

        assert!(delete(&path, &b.id).unwrap());
        assert!(!delete(&path, &b.id).unwrap());
        let (active, list) = list(&path);
        assert!(active.is_empty(), "deleting the active profile clears it");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, a.id);
        assert!(!list[0].active);
    }

    #[test]
    fn missing_file_lists_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (active, list) = list(&dir.path().join("none.json"));
        assert!(active.is_empty());
        assert!(list.is_empty());
    }
}
