//! Radio commands (server stations, open directory and local favorites).
//!
//! Split out of the former single `commands.rs`; the IPC paths are unchanged
//! because `mod.rs` re-exports every command.

use super::{client_from_config, AppState};

// ---- radio ----

#[tauri::command]
pub async fn get_radio_stations(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::subsonic::InternetRadioStation>, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .get_radio_stations()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn create_radio_station(
    state: tauri::State<'_, AppState>,
    name: String,
    stream_url: String,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .create_radio_station(&name, &stream_url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_radio_station(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
    stream_url: String,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .update_radio_station(&id, &name, &stream_url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_radio_station(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .delete_radio_station(&id)
        .await
        .map_err(|e| e.to_string())
}
