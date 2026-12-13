//! Tauri commands for the connect flow.
//!
//! `connect_impl` is kept testable without a Tauri runtime: the command
//! macro wrappers are thin glue over these concrete functions.

use crate::config::{load_config, save_config, ServerConfig};
use crate::subsonic::{Auth, Client};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::Manager;

/// Registered app state: where the persisted config lives.
pub struct AppState {
    pub config_path: PathBuf,
    /// Library catalog (SQLite): rows + mtime/size for change detection.
    pub library_db_path: PathBuf,
    pub playlists_path: PathBuf,
    pub smart_playlists_path: PathBuf,
    pub podcasts_path: PathBuf,
    pub inbox_path: PathBuf,
    pub organize_last_path: PathBuf,
    pub eq_path: PathBuf,
    pub podcasts_progress_path: PathBuf,
    pub podcast_cache_map_path: PathBuf,
    pub podcast_cache_dir: PathBuf,
    pub covers_dir: PathBuf,
    pub lyrics_dir: PathBuf,
    pub radio_favorites_path: PathBuf,
    pub soundcloud_path: PathBuf,
    pub bookmarks_path: PathBuf,
    pub stats_path: PathBuf,
    pub skips_path: PathBuf,
    pub favorites_path: PathBuf,
}

/// Validate the server, persist the credentials, and report progress.
pub async fn connect_impl(
    url: &str,
    user: &str,
    password: &str,
    config_path: &Path,
) -> Result<(), String> {
    // Ping first: credentials are persisted only for a server that accepted
    // them, so a failed connect leaves the previous config untouched.
    let trimmed = url.trim().trim_end_matches('/');
    // Bare host[:port] like "navidrome.example.com:4533" is accepted as http.
    let normalized = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else if trimmed.is_empty() {
        return Err("server URL is empty".into());
    } else {
        format!("http://{trimmed}")
    };
    let client = Client::new(
        &normalized,
        Auth {
            user: user.trim().to_owned(),
            password: password.to_owned(),
        },
    )
    .map_err(|e| e.to_string())?;
    client.ping().await.map_err(|e| e.to_string())?;

    // Reconnects must not wipe the local music folders, the audio output
    // preferences or the painting mode: they belong to this machine, not to the
    // server.
    let previous = load_config(config_path);
    save_config(
        config_path,
        &ServerConfig {
            server_url: normalized.clone(),
            user: user.trim().to_owned(),
            password: password.to_owned(),
            local_folder: previous.as_ref().and_then(|c| c.local_folder.clone()),
            local_folders: previous.as_ref().map(|c| c.folders()).unwrap_or_default(),
            audio_device: previous.as_ref().and_then(|c| c.audio_device.clone()),
            audio_native_rate: previous.as_ref().is_none_or(|c| c.audio_native_rate),
            audio_exclusive: previous.as_ref().is_some_and(|c| c.audio_exclusive),
            renderer: previous.as_ref().map(|c| c.renderer).unwrap_or_default(),
        },
    )?;
    // Best-effort: remember this server in the profile list (multi-server UI).
    if let Some(cfg) = load_config(config_path) {
        let profiles = crate::profiles::profiles_path_for(config_path);
        let _ = crate::profiles::upsert(&profiles, &cfg);
    }
    Ok(())
}

#[tauri::command]
pub async fn connect_server(
    state: tauri::State<'_, AppState>,
    url: String,
    user: String,
    password: String,
) -> Result<(), String> {
    let path = state.config_path.clone();
    connect_impl(&url, &user, &password, &path).await
}

#[derive(Debug, Serialize)]
pub struct SavedConfig {
    pub server_url: String,
    pub user: String,
}

#[tauri::command]
pub async fn play_song(
    player: tauri::State<'_, crate::player::Player>,
    app: tauri::AppHandle,
    song_id: String,
    title: String,
    artist: Option<String>,
) -> Result<(), String> {
    let client = client_from_config(&player_state_path(&app)).await?;
    let url = client.stream_url(&song_id).map_err(|e| e.to_string())?;
    // If the server's mp3 transcode breaks for this track, retry raw media.
    let raw = client
        .stream_url_raw(&song_id)
        .unwrap_or_else(|_| url.clone());
    let meta = crate::player::Playing { song_id, title, artist };
    player.play_with_fallback(
        url,
        raw,
        meta,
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
pub fn pause_playback(player: tauri::State<'_, crate::player::Player>) {
    player.pause();
}

#[tauri::command]
pub fn resume_playback(player: tauri::State<'_, crate::player::Player>) {
    player.resume();
}

#[tauri::command]
pub fn stop_playback(player: tauri::State<'_, crate::player::Player>) {
    player.stop();
}

/// Hand the engine the emitter for a lost audio output.
///
/// The engine detects the failure on its own — the stream's error callback sets
/// its flag and the sink loop that stops advancing notices it — and it knows
/// the position the track reached, but reaching the window needs an app handle.
/// It is installed once at startup (`lib.rs` setup), not from a command: a
/// per-command install would only cover the commands that happen to run, and
/// missing one would silence the report for a whole playback mode.
pub(crate) fn install_output_events(player: &crate::player::Player, app: &tauri::AppHandle) {
    let app = app.clone();
    player.set_output_lost_handler(std::sync::Arc::new(
        move |lost: crate::player::OutputLost| {
            use tauri::Emitter;
            // The track id lets the UI ignore a report that crossed the start
            // of another track; the position is where playback stopped.
            let _ = app.emit("player-output-lost", lost);
        },
    ));
}

#[tauri::command]
pub fn set_volume(player: tauri::State<'_, crate::player::Player>, volume: f32) {
    player.set_volume(volume);
}

#[tauri::command]
pub fn seek_to(player: tauri::State<'_, crate::player::Player>, pos_ms: u64) -> Result<(), String> {
    player.seek(pos_ms)
}

pub(crate) fn player_state_path(app: &tauri::AppHandle) -> PathBuf {
    app.state::<AppState>().config_path.clone()
}

// ---- DJ decks (S1/S4) ----

/// Hand the engine the emitter for the deck states, installed once at startup
/// (`lib.rs` setup) like the output-lost reporter: the engine has no app
/// handle, and a per-command install would miss the polls of the other deck.
///
/// One event per deck, on the engine's ~4 Hz tick (and immediately on every
/// deck command), so the UI can draw a real position on each platter.
pub(crate) fn install_deck_events(player: &crate::player::Player, app: &tauri::AppHandle) {
    let app = app.clone();
    player.set_deck_state_handler(std::sync::Arc::new(
        move |state: crate::player::DeckStatus| {
            use tauri::Emitter;
            let _ = app.emit("deck-state", state);
        },
    ));
}

/// Load a deck. `meta` is the track's identity for the UI (`song_id`, `title`,
/// `artist`), `source` a local path or an http(s) URL and `startMs` the offset
/// to start from. A load waits for `deck_play`.
///
/// Async like the crossfades: a dead output is reopened here, and that must not
/// happen on the main thread.
#[tauri::command]
pub async fn deck_load(
    player: tauri::State<'_, crate::player::Player>,
    deck: String,
    source: String,
    meta: crate::player::Playing,
    start_ms: Option<u64>,
) -> Result<(), String> {
    player.deck_load(&deck, &source, meta, start_ms.unwrap_or(0))
}

/// A deck argument is always `"A"` or `"B"`.
#[tauri::command]
pub fn deck_play(
    player: tauri::State<'_, crate::player::Player>,
    deck: String,
) -> Result<(), String> {
    player.deck_play(&deck)
}

#[tauri::command]
pub fn deck_pause(
    player: tauri::State<'_, crate::player::Player>,
    deck: String,
) -> Result<(), String> {
    player.deck_pause(&deck)
}

#[tauri::command]
pub fn deck_seek(
    player: tauri::State<'_, crate::player::Player>,
    deck: String,
    position_ms: u64,
) -> Result<(), String> {
    player.deck_seek(&deck, position_ms)
}

#[tauri::command]
pub fn deck_gain(
    player: tauri::State<'_, crate::player::Player>,
    deck: String,
    gain: f32,
) -> Result<(), String> {
    player.deck_gain(&deck, gain)
}

/// Bass cut of a deck in dB: `0` is flat (the shelf is bypassed), negative cuts
/// the low end of that deck only, and anything outside `-24..0` is clamped.
/// It applies to the running source, so a transition can drop the outgoing
/// record's bass without a reload and without a gap.
#[tauri::command]
pub fn deck_bass_cut(
    player: tauri::State<'_, crate::player::Player>,
    deck: String,
    db: f32,
) -> Result<(), String> {
    player.deck_bass_cut(&deck, db)
}

/// Crossfader position in `0..=1`: 0 hears only deck A, 1 only deck B, and the
/// equal-power curve keeps the middle from dipping. A transition is the caller
/// interpolating this position over its duration.
#[tauri::command]
pub fn deck_crossfader(
    player: tauri::State<'_, crate::player::Player>,
    position: f32,
) -> Result<(), String> {
    player.deck_crossfader(position)
}

/// Leave the DJ surface: both decks stop and give their sinks back.
#[tauri::command]
pub fn deck_leave(player: tauri::State<'_, crate::player::Player>) {
    player.deck_leave();
}

/// The envelope of one local file, for a platter's strip (S6).
///
/// It decodes the file off the UI thread with the same path playback uses, so a
/// long record costs a background thread and nothing else. `buckets` defaults
/// to [`crate::player::DEFAULT_BUCKETS`] and is clamped; the peaks come back
/// normalized to the track's own loudest bucket.
///
/// A stream, an unknown length or a format nothing decodes is an `Err`: the UI
/// draws its plain bar instead of a made-up waveform.
#[tauri::command]
pub async fn track_waveform(
    path: String,
    buckets: Option<u32>,
) -> Result<crate::player::Waveform, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::player::peaks_for(&path, buckets.unwrap_or(crate::player::DEFAULT_BUCKETS))
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- crossfade ----

#[tauri::command]
pub async fn crossfade_song(
    player: tauri::State<'_, crate::player::Player>,
    app: tauri::AppHandle,
    song_id: String,
    title: String,
    artist: Option<String>,
    seconds: f32,
    outgoing_id: Option<String>,
) -> Result<(), String> {
    let client = client_from_config(&player_state_path(&app)).await?;
    let url = client.stream_url(&song_id).map_err(|e| e.to_string())?;
    let raw = client.stream_url_raw(&song_id).ok();
    let meta = crate::player::Playing { song_id, title, artist };
    player.crossfade_to_url(
        url,
        raw,
        meta,
        seconds,
        outgoing_id,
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
#[allow(clippy::too_many_arguments)] // path + title + artist + gain + overlap + the outgoing claim + 3 emitters
pub async fn crossfade_local(
    player: tauri::State<'_, crate::player::Player>,
    app: tauri::AppHandle,
    path: String,
    title: String,
    artist: Option<String>,
    replay_gain: Option<f32>,
    seconds: f32,
    outgoing_id: Option<String>,
) -> Result<(), String> {
    let meta = crate::player::Playing {
        song_id: path.clone(),
        title,
        artist,
    };
    player.crossfade_to_local(
        path,
        meta,
        replay_gain,
        seconds,
        outgoing_id,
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
pub async fn play_radio(
    player: tauri::State<'_, crate::player::Player>,
    app: tauri::AppHandle,
    url: String,
    title: String,
) -> Result<(), String> {
    let meta = crate::player::Playing { song_id: url.clone(), title, artist: None };
    player.play(
        url,
        meta,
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

/// Client built from the saved config, or a `not connected` error path.
async fn client_from_config(config_path: &Path) -> Result<Client, String> {
    let cfg = load_config(config_path)
        .ok_or_else(|| "not connected: save a server config first".to_string())?;
    Client::new(
        &cfg.server_url,
        Auth {
            user: cfg.user,
            password: cfg.password,
        },
    )
    .map_err(|e| e.to_string())
}

pub async fn get_album_impl(album_id: &str, config_path: &Path) -> Result<crate::subsonic::AlbumDto, String> {
    client_from_config(config_path)
        .await?
        .get_album(album_id)
        .await
        .map(Into::into)
        .map_err(|e| e.to_string())
}

/// Album grid for the server library (`getAlbumList2`, alphabetical).
#[tauri::command]
pub async fn list_server_albums(
    state: tauri::State<'_, AppState>,
    size: Option<u32>,
    offset: Option<u32>,
) -> Result<Vec<crate::subsonic::AlbumDto>, String> {
    let path = state.config_path.clone();
    let albums = client_from_config(&path)
        .await?
        .get_album_list2(size.unwrap_or(500), offset.unwrap_or(0))
        .await
        .map_err(|e| e.to_string())?;
    Ok(albums.into_iter().map(Into::into).collect())
}

#[tauri::command]
pub async fn get_album(state: tauri::State<'_, AppState>, id: String) -> Result<crate::subsonic::AlbumDto, String> {
    let path = state.config_path.clone();
    get_album_impl(&id, &path).await
}

// The remaining commands are one-liners over client_from_config + one client
// method each; the client methods carry their own tests.

#[tauri::command]
pub async fn get_artists(
    state: tauri::State<'_, AppState>,
    music_folder_id: Option<String>,
) -> Result<Vec<crate::subsonic::Artist>, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .get_artists_in(music_folder_id.as_deref())
        .await
        .map(|resp| resp.artists)
        .map_err(|e| e.to_string())
}

/// Server music folders (Subsonic "libraries").
#[tauri::command]
pub async fn get_music_folders(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::subsonic::MusicFolder>, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .get_music_folders()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_artist(state: tauri::State<'_, AppState>, id: String) -> Result<Vec<crate::subsonic::AlbumDto>, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .get_artist(&id)
        .await
        .map(|albums| albums.into_iter().map(Into::into).collect())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search3(
    state: tauri::State<'_, AppState>,
    query: String,
    music_folder_id: Option<String>,
) -> Result<crate::subsonic::SearchResult3, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .search3_in(&query, music_folder_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

/// Signed cover-art URL for an image id; the webview loads it directly.
#[tauri::command]
pub fn cover_art_url(state: tauri::State<'_, AppState>, id: String) -> Result<String, String> {
    crate::config::load_config(&state.config_path)
        .ok_or_else(|| "not connected: save a server config first".to_string())
        .and_then(|cfg| {
            crate::subsonic::Client::new(&cfg.server_url,
                crate::subsonic::Auth { user: cfg.user, password: cfg.password })
                .and_then(|client| client.cover_url(&id))
                .map_err(|e| e.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::load_config;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn watcher_ignores_access_events_and_non_audio_paths() {
        use notify::event::{AccessKind, AccessMode, CreateKind, DataChange, ModifyKind};
        use notify::EventKind;
        use std::path::PathBuf;

        let mp3 = vec![PathBuf::from("/music/a.mp3")];
        let txt = vec![PathBuf::from("/music/notes.txt")];

        // The rescan itself opens files: that must never count as a change.
        assert!(!is_relevant_library_event(
            &EventKind::Access(AccessKind::Open(AccessMode::Read)),
            &mp3
        ));
        assert!(!is_relevant_library_event(
            &EventKind::Access(AccessKind::Close(AccessMode::Read)),
            &mp3
        ));
        // Real content changes do.
        assert!(is_relevant_library_event(
            &EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &mp3
        ));
        assert!(is_relevant_library_event(
            &EventKind::Create(CreateKind::File),
            &mp3
        ));
        // Metadata-only churn (atime, permissions) is noise too.
        assert!(!is_relevant_library_event(
            &EventKind::Modify(ModifyKind::Metadata(notify::event::MetadataKind::Any)),
            &mp3
        ));
        // Non-audio files never trigger a rescan.
        assert!(!is_relevant_library_event(
            &EventKind::Create(CreateKind::File),
            &txt
        ));
    }

    async fn ok_ping_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/ping"))
            .and(query_param("u", "boss"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn connect_impl_persists_after_ok_ping_and_normalizes_url() {
        let server = ok_ping_server().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");

        connect_impl(&format!("{}/", server.uri()), "boss", "pw", &path)
            .await
            .unwrap();

        let cfg = load_config(&path).expect("config should be persisted");
        assert_eq!(cfg.server_url, server.uri(), "trailing slash stripped");
        assert_eq!(cfg.user, "boss");
    }

    #[tokio::test]
    async fn reconnect_keeps_the_audio_output_preferences() {
        let server = ok_ping_server().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        save_config(
            &path,
            &ServerConfig {
                server_url: "http://old-host:4533".into(),
                user: "boss".into(),
                password: "old-pw".into(),
                local_folder: Some("/music".into()),
                local_folders: vec!["/music".into()],
                audio_device: Some("sysdefault:CARD=PCH".into()),
                audio_native_rate: false,
                audio_exclusive: false,
                renderer: crate::renderer::RendererPreference::Software,
            },
        )
        .unwrap();

        connect_impl(&server.uri(), "boss", "pw", &path)
            .await
            .unwrap();

        let cfg = load_config(&path).unwrap();
        assert_eq!(
            cfg.audio_device.as_deref(),
            Some("sysdefault:CARD=PCH"),
            "reconnecting to another server must not forget the output device"
        );
        assert!(!cfg.audio_native_rate, "the sample-rate choice survives a reconnect");
        assert_eq!(
            cfg.renderer,
            crate::renderer::RendererPreference::Software,
            "the painting mode is machine-local too"
        );
        assert_eq!(cfg.folders(), vec!["/music".to_string()]);
    }

    #[tokio::test]
    async fn get_album_impl_uses_saved_config_and_returns_tracks() {
        // Precondition: a saved, valid config (connect first).
        let server = ok_ping_server().await;
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.json");
        connect_impl(&server.uri(), "boss", "pw", &cfg).await.unwrap();

        // getAlbum served for the saved credentials.
        Mock::given(method("GET"))
            .and(path("/rest/getAlbum"))
            .and(query_param("id", "al-1"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al-1","title":"Anthology","song":[{"id":"30","title":"Bei mir","track":1,"duration":230}]}}}"#,
            ))
            .mount(&server)
            .await;

        let album = get_album_impl("al-1", &cfg).await.unwrap();
        assert_eq!(album.title, "Anthology");
        assert_eq!(album.songs.len(), 1);
    }

    #[tokio::test]
    async fn get_album_impl_without_saved_config_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("absent.json");
        let err = get_album_impl("al-1", &path).await.expect_err("no config -> error");
        assert!(err.contains("not connected"), "expected not-connected hint, got: {err}");
    }

    #[tokio::test]
    async fn connect_impl_propagates_failure_and_leaves_no_config() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/ping"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"failed","error":{"code":40,"message":"Wrong username or password."}}}"#,
            ))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");

        let err = connect_impl(&server.uri(), "boss", "wrong-pw", &path)
            .await
            .expect_err("bad creds must not persist");

        assert!(err.contains("Wrong username"), "error text reaches the UI: {err}");
        assert!(!path.exists(), "failed connect must not write config");
    }
}

pub mod local;
pub mod radio;
pub mod server;
pub mod settings;

// Re-exported so `lib.rs` keeps registering `commands::<name>`.
pub use local::*;
pub use radio::*;
pub use server::*;
pub use settings::*;
