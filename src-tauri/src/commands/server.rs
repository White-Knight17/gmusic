//! Server commands: favorites, scrobbling, profiles and server playlists.
//!
//! Split out of the former single `commands.rs`; the IPC paths are unchanged
//! because `mod.rs` re-exports every command.

use super::{client_from_config, AppState, SavedConfig};
use crate::config::{load_config, ServerConfig};

// ---- Navidrome favorites & scrobbling ----

#[tauri::command]
pub async fn star_song(
    state: tauri::State<'_, AppState>,
    id: String,
    starred: bool,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .set_starred(&id, starred)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn scrobble_song(
    state: tauri::State<'_, AppState>,
    id: String,
    submission: bool,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .scrobble(&id, submission)
        .await
        .map_err(|e| e.to_string())
}

/// Library totals for the status bar (count, bytes, duration seconds).
#[derive(Debug, serde::Serialize)]
pub struct LibraryStats {
    pub files: usize,
    pub bytes: u64,
    pub duration_secs: u64,
}

#[tauri::command]
pub fn library_stats(state: tauri::State<'_, AppState>) -> Result<LibraryStats, String> {
    let folder = load_config(&state.config_path)
        .and_then(|c| c.local_folder)
        .ok_or_else(|| "no local folder set".to_string())?;
    let tracks = crate::library::scan_local_folder(&folder)?;
    let mut bytes = 0u64;
    let mut duration_secs = 0u64;
    for t in &tracks {
        bytes += std::fs::metadata(&t.path).map(|m| m.len()).unwrap_or(0);
        duration_secs += t.duration as u64;
    }
    Ok(LibraryStats {
        files: tracks.len(),
        bytes,
        duration_secs,
    })
}

/// Import OS-dropped files/folders into `<music folder>/Imported`.
#[tauri::command]
pub fn import_local_files(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
) -> Result<(usize, Vec<String>), String> {
    let folder = load_config(&state.config_path)
        .and_then(|c| c.local_folder)
        .ok_or_else(|| "no local folder set".to_string())?;
    Ok(crate::library::import_files(&folder, &paths))
}

// ---- multi-server profiles ----

#[tauri::command]
pub fn list_server_profiles(
    state: tauri::State<'_, AppState>,
) -> (String, Vec<crate::profiles::ProfileSummary>) {
    crate::profiles::list(&crate::profiles::profiles_path_for(&state.config_path))
}

#[tauri::command]
pub fn switch_server_profile(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    crate::profiles::switch(
        &crate::profiles::profiles_path_for(&state.config_path),
        &state.config_path,
        &id,
    )
    .map(|_| ())
}

#[tauri::command]
pub fn delete_server_profile(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    crate::profiles::delete(
        &crate::profiles::profiles_path_for(&state.config_path),
        &id,
    )
}

/// Local library duplicate groups (same title+artist), read-only report.
#[tauri::command]
pub fn find_local_duplicates(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<Vec<crate::library::LocalTrack>>, String> {
    let folder = load_config(&state.config_path)
        .and_then(|c| c.local_folder)
        .ok_or_else(|| "no local folder set".to_string())?;
    let tracks = crate::library::scan_local_folder(&folder)?;
    Ok(crate::library::find_duplicates(&tracks))
}

/// Open the folder that contains a library track in the file manager.
#[tauri::command]
pub fn reveal_local_track(path: String) -> Result<(), String> {
    crate::file_ops::reveal(&path)
}

/// Open an https URL (the release page of an update, for example) in the system
/// browser.
#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    crate::file_ops::open_external(&url)
}

/// Send library files to the desktop trash (recoverable). Paths outside the
/// configured local folder are refused. Returns (moved, failures).
#[tauri::command]
pub fn trash_local_tracks(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
) -> Result<(usize, Vec<String>), String> {
    let folder = load_config(&state.config_path)
        .and_then(|c| c.local_folder)
        .ok_or_else(|| "no local folder set".to_string())?;
    Ok(crate::file_ops::trash_paths(std::path::Path::new(&folder), &paths))
}

// ---- playlists (server side) ----

#[tauri::command]
pub async fn get_playlists(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::subsonic::PlaylistSummaryDto>, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .get_playlists()
        .await
        .map(|list| list.into_iter().map(Into::into).collect())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<crate::subsonic::PlaylistDto, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .get_playlist(&id)
        .await
        .map(Into::into)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_queue_as_playlist(
    state: tauri::State<'_, AppState>,
    name: String,
    song_ids: Vec<String>,
) -> Result<(), String> {
    let normalized = name.trim().to_owned();
    if normalized.is_empty() {
        return Err("playlist name is empty".into());
    }
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .create_playlist(&normalized, &song_ids)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn play_local_track(
    player: tauri::State<'_, crate::player::Player>,
    app: tauri::AppHandle,
    path: String,
    title: String,
    artist: Option<String>,
    replay_gain: Option<f32>,
) -> Result<(), String> {
    let meta = crate::player::Playing { song_id: path.clone(), title, artist };
    player.play_local(
        path,
        meta,
        replay_gain,
        {
            let app = app.clone();
            move || {
                use tauri::Emitter;
                let _ = app.emit("player-finished", ());
            }
        },
        {
            let app = app.clone();
            move |message: String| {
                use tauri::Emitter;
                let _ = app.emit("player-error", message);
            }
        },
        {
            let app = app.clone();
            move |pos_ms: u64| {
                use tauri::Emitter;
                let _ = app.emit("player-position", pos_ms);
            }
        },
    );
    Ok(())
}

#[tauri::command]
pub fn load_server_config(state: tauri::State<'_, AppState>) -> Option<SavedConfig> {
    // Password intentionally omitted from the frontend response.
    load_config(&state.config_path).map(|c: ServerConfig| SavedConfig {
        server_url: c.server_url,
        user: c.user,
    })
}
