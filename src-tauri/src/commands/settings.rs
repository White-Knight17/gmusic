//! Settings-side commands: converters, device sync, backup, statistics, skips, bookmarks, SoundCloud and the equalizer.
//!
//! Split out of the former single `commands.rs`; the IPC paths are unchanged
//! because `mod.rs` re-exports every command.

use super::{client_from_config, player_state_path, AppState};
use crate::config::{load_config, save_config};

// ---- file converters and device sync ----

/// Transcode copies into `destination` (the sources are never modified).
#[tauri::command]
pub async fn convert_files(
    paths: Vec<String>,
    format: String,
    destination: String,
    bitrate: Option<u32>,
) -> Result<Vec<crate::converter::Converted>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::converter::convert(
            &paths,
            &format,
            std::path::Path::new(&destination),
            bitrate,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Compute what would be copied to a device (no writes).
#[tauri::command]
pub async fn plan_device_sync(
    state: tauri::State<'_, AppState>,
    destination: String,
    template: String,
) -> Result<crate::device_sync::SyncPlan, String> {
    let root = load_config(&state.config_path)
        .and_then(|config| config.local_folder)
        .ok_or_else(|| "no local folder configured".to_string())?;
    let tracks = crate::library::scan_local_folder(&root)?;
    Ok(crate::device_sync::plan(
        std::path::Path::new(&destination),
        &tracks,
        &template,
    ))
}

/// Copy the planned files to the device.
#[tauri::command]
pub async fn apply_device_sync(
    copies: Vec<crate::device_sync::SyncOp>,
) -> Result<(usize, Vec<String>), String> {
    tauri::async_runtime::spawn_blocking(move || crate::device_sync::apply(&copies))
        .await
        .map_err(|e| e.to_string())
}

// ---- configuration backup / restore (credentials excluded) ----

/// Write a backup bundle: the app state files, the stars from `library.db`
/// and the webview settings.
#[tauri::command]
pub fn backup_write(
    state: tauri::State<'_, AppState>,
    destination: String,
    settings: std::collections::BTreeMap<String, String>,
) -> Result<String, String> {
    let dir = state
        .stats_path
        .parent()
        .ok_or_else(|| "config dir unavailable".to_string())?;
    let mut bundle = crate::backup::collect(dir, settings);
    // The stars live in the library database, which is SQLite and not a file of
    // `ALLOWED`: the module that owns them reads them here (`S3`).
    bundle.ratings = crate::ratings::load(&dir.join("library.db"));
    let path = crate::backup::write_bundle(std::path::Path::new(&destination), &bundle)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Restore a bundle; returns the webview settings so the frontend can apply
/// them, plus how many stars the merge wrote.
///
/// The files are replaced (allow-list only) and the stars are **merged**: an
/// entry that is not in the bundle keeps the value it has today, so a restore
/// never deletes a rating the user set after the backup (`S4`).
#[tauri::command]
pub fn backup_restore(
    state: tauri::State<'_, AppState>,
    source: String,
) -> Result<(usize, std::collections::BTreeMap<String, String>, usize), String> {
    let dir = state
        .stats_path
        .parent()
        .ok_or_else(|| "config dir unavailable".to_string())?;
    let bundle = crate::backup::read_bundle(std::path::Path::new(&source))?;
    let written = crate::backup::apply(dir, &bundle)?;
    let stars = crate::ratings::merge_from_bundle(&dir.join("library.db"), &bundle.ratings)?;
    Ok((written, bundle.settings, stars))
}

// ---- play statistics (MusicBee's Statistics) ----

#[tauri::command]
pub fn record_play(
    state: tauri::State<'_, AppState>,
    path: String,
    title: String,
    artist: Option<String>,
) -> Result<(), String> {
    crate::stats::record(
        &state.stats_path,
        &path,
        &title,
        artist.as_deref().unwrap_or_default(),
    )
}

#[tauri::command]
pub fn play_statistics(state: tauri::State<'_, AppState>) -> crate::stats::StatsSummary {
    crate::stats::summary(&state.stats_path)
}

#[tauri::command]
pub fn clear_statistics(state: tauri::State<'_, AppState>) -> Result<(), String> {
    crate::stats::clear(&state.stats_path)
}

// ---- manual skip counts (Skip Track rules) ----

#[tauri::command]
pub fn track_skips(state: tauri::State<'_, AppState>) -> std::collections::BTreeMap<String, u32> {
    crate::skips::load(&state.skips_path)
}

#[tauri::command]
pub fn bump_track_skip(state: tauri::State<'_, AppState>, path: String) -> Result<u32, String> {
    crate::skips::bump(&state.skips_path, &path)
}

// ---- bookmarks (saved positions; audio files untouched) ----

#[tauri::command]
pub fn list_bookmarks(state: tauri::State<'_, AppState>) -> Vec<crate::bookmarks::Bookmark> {
    crate::bookmarks::list(&state.bookmarks_path)
}

#[tauri::command]
pub fn save_bookmark(
    state: tauri::State<'_, AppState>,
    path: String,
    title: String,
    artist: Option<String>,
    position_ms: u64,
    note: Option<String>,
) -> Result<crate::bookmarks::Bookmark, String> {
    crate::bookmarks::upsert(
        &state.bookmarks_path,
        &path,
        &title,
        artist.as_deref().unwrap_or_default(),
        position_ms,
        note.as_deref().unwrap_or_default(),
    )
}

#[tauri::command]
pub fn remove_bookmark(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    crate::bookmarks::remove(&state.bookmarks_path, &id)
}

// ---- optional SoundCloud (opt-in, user's own client_id) ----

/// Whether SoundCloud is configured (the id itself never reaches the UI).
#[tauri::command]
pub fn soundcloud_client_id(state: tauri::State<'_, AppState>) -> bool {
    !crate::soundcloud::load_client_id(&state.soundcloud_path).is_empty()
}

#[tauri::command]
pub fn set_soundcloud_client_id(
    state: tauri::State<'_, AppState>,
    client_id: String,
) -> Result<bool, String> {
    crate::soundcloud::save_client_id(&state.soundcloud_path, &client_id)?;
    Ok(!client_id.trim().is_empty())
}

// ---- optional Audius (anonymous: no account, no token) ----

/// Trending tracks (weekly). An empty list on failure is never fatal: the panel
/// shows its empty state.
#[tauri::command]
pub async fn audius_trending(limit: Option<u32>) -> Result<Vec<crate::audius::AudiusTrack>, String> {
    crate::audius::trending(limit.unwrap_or(25)).await
}

#[tauri::command]
pub async fn audius_search(
    query: String,
    limit: Option<u32>,
) -> Result<Vec<crate::audius::AudiusTrack>, String> {
    crate::audius::search(&query, limit.unwrap_or(25)).await
}

/// The URL of the full stream. The panel hands it to `play_radio`, the same
/// HTTP path the radio stations use, so nothing is downloaded (the node's `302`
/// to the signed creator-node URL is followed by the player itself).
#[tauri::command]
pub fn audius_stream(track_id: String) -> Result<String, String> {
    crate::audius::stream_url(&track_id)
}

#[tauri::command]
pub async fn soundcloud_search(
    state: tauri::State<'_, AppState>,
    query: String,
    limit: Option<u32>,
) -> Result<Vec<crate::soundcloud::SoundTrack>, String> {
    let id = crate::soundcloud::load_client_id(&state.soundcloud_path);
    crate::soundcloud::search(&id, &query, limit.unwrap_or(25)).await
}

#[tauri::command]
pub async fn soundcloud_stream(
    state: tauri::State<'_, AppState>,
    track_id: String,
) -> Result<crate::soundcloud::SoundStream, String> {
    let id = crate::soundcloud::load_client_id(&state.soundcloud_path);
    crate::soundcloud::stream(&id, &track_id).await
}

/// Open radio directory (Radio Browser, no API key) — search by name/country.
#[tauri::command]
pub async fn search_radio_directory(
    query: String,
    country: String,
    limit: Option<u32>,
) -> Result<Vec<crate::radio_browser::StationHit>, String> {
    crate::radio_browser::search(&query, &country, limit.unwrap_or(40)).await
}

/// Countries available in the directory, with their station counts.
#[tauri::command]
pub async fn radio_directory_countries() -> Result<Vec<(String, u32)>, String> {
    crate::radio_browser::countries().await
}

/// Report a played station to the directory (best-effort etiquette call).
#[tauri::command]
pub async fn radio_directory_click(id: String) -> Result<(), String> {
    crate::radio_browser::click(&id).await;
    Ok(())
}

/// Stations the user saved locally (work without any server).
#[tauri::command]
pub fn list_radio_favorites(
    state: tauri::State<'_, AppState>,
) -> Vec<crate::radio_browser::Favorite> {
    crate::radio_browser::load_favorites(&state.radio_favorites_path)
}

#[tauri::command]
pub fn add_radio_favorite(
    state: tauri::State<'_, AppState>,
    name: String,
    url: String,
) -> Result<crate::radio_browser::Favorite, String> {
    crate::radio_browser::add_favorite(&state.radio_favorites_path, &name, &url)
}

#[tauri::command]
pub fn remove_radio_favorite(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    crate::radio_browser::remove_favorite(&state.radio_favorites_path, &id)
}

/// Play an arbitrary stream URL (radio stations).
/// Seek a server track by reopening the stream at `timeOffset` (true streaming
/// keeps no random access locally).
#[tauri::command]
pub async fn seek_song(
    player: tauri::State<'_, crate::player::Player>,
    app: tauri::AppHandle,
    song_id: String,
    title: String,
    artist: Option<String>,
    position_ms: u64,
) -> Result<(), String> {
    let client = client_from_config(&player_state_path(&app)).await?;
    let url = client
        .stream_url_at(&song_id, position_ms / 1000)
        .map_err(|e| e.to_string())?;
    let raw = client.stream_url_raw(&song_id).ok();
    let meta = crate::player::Playing { song_id, title, artist };
    player.play_with_offset(
        url,
        raw,
        meta,
        position_ms,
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

// ---- audio output (S9a: shared device, the file's own sample rate) ----

/// Output devices the engine can open: name, default rate, channels and which
/// one is the system default. Cheap: cpal is asked for names and default
/// configs only, no stream is opened.
#[tauri::command]
pub fn list_audio_devices() -> Result<Vec<crate::player::AudioDeviceInfo>, String> {
    crate::player::list_output_devices()
}

/// The open stream told honestly: device, rate, channels, and the rate it was
/// asked for (the file's, when the device advertised it).
///
/// An error while no stream is open is the honest answer for an app running
/// without audio (it started on a device that never answered): the preferences
/// page then hides the status line instead of being shown zeros.
#[tauri::command]
pub fn audio_status(
    player: tauri::State<'_, crate::player::Player>,
) -> Result<crate::player::StreamFormat, String> {
    player
        .stream_format()
        .ok_or_else(|| "audio output unavailable: no stream is open".to_string())
}

/// (Re)open the shared output on demand, and report what is open now.
///
/// The retry the window offers when the app started without audio: the same
/// bounded open every playback start uses, and the recovery after a lost
/// device — no restart. Idempotent: a stream that still matches the preferences
/// is kept, so calling it on a healthy output does nothing. Async because the
/// open may wait for the deadline, and the main thread must not.
#[tauri::command]
pub async fn reopen_audio_output(
    player: tauri::State<'_, crate::player::Player>,
) -> Result<crate::player::StreamFormat, String> {
    player.reopen_output()
}

/// The persisted preferences, so the preferences page shows what is stored
/// (not what the current stream happens to use).
#[tauri::command]
pub fn audio_output_settings(
    state: tauri::State<'_, AppState>,
) -> crate::player::AudioOutputSettings {
    crate::player::AudioOutputSettings::from_config(load_config(&state.config_path).as_ref())
}

/// Store the output preferences. They apply from the next track on — the song
/// that is playing is never cut — and reach `config.json` only when one exists
/// (`false` means "this session only", which a local-only install sees).
#[tauri::command]
pub fn set_audio_output(
    state: tauri::State<'_, AppState>,
    player: tauri::State<'_, crate::player::Player>,
    device: Option<String>,
    native_rate: bool,
    exclusive: bool,
) -> Result<bool, String> {
    let settings = crate::player::AudioOutputSettings {
        device: crate::player::AudioOutputSettings::clean_device(device),
        native_rate,
        exclusive,
    };
    player.set_audio_output(settings.clone());
    let path = state.config_path.clone();
    let Some(mut config) = load_config(&path) else {
        return Ok(false);
    };
    config.audio_device = settings.device;
    config.audio_native_rate = settings.native_rate;
    config.audio_exclusive = settings.exclusive;
    save_config(&path, &config)?;
    Ok(true)
}

// ---- how the webview paints (T8: WebKit reads these flags at startup) ----

/// What is stored, what is painting this process, and what the machine reports.
///
/// The whole card (Apariencia → Pintado) reads this: the stored preference is
/// what the next start will use, `active` is what `renderer::apply()` decided
/// before WebKit existed, and the vendor/driver fields are the support story.
#[tauri::command]
pub fn renderer_status() -> crate::renderer::RendererStatus {
    crate::renderer::status()
}

/// Store the painting preference. It reaches `config.json` only when one exists
/// (`false` means a local-only install has nowhere to keep it yet); it applies
/// at the next start because WebKit reads the flags before the window exists.
#[tauri::command]
pub fn set_renderer_preference(
    state: tauri::State<'_, AppState>,
    preference: crate::renderer::RendererPreference,
) -> Result<bool, String> {
    let path = state.config_path.clone();
    let Some(mut config) = load_config(&path) else {
        return Ok(false);
    };
    config.renderer = preference;
    save_config(&path, &config)?;
    Ok(true)
}

/// Restart so the stored painting mode applies: the flags are read once, before
/// the webview (and its renderer) exist. `AppHandle::restart` does not return.
#[tauri::command]
pub fn restart_app(app: tauri::AppHandle) {
    app.restart();
}

// ---- equalizer ----

#[tauri::command]
pub fn get_eq(player: tauri::State<'_, crate::player::Player>) -> crate::eq::EqSettings {
    player.eq_settings()
}

/// Apply and persist EQ settings (sources pick the change up live).
#[tauri::command]
pub fn set_eq(
    player: tauri::State<'_, crate::player::Player>,
    state: tauri::State<'_, AppState>,
    settings: crate::eq::EqSettings,
) -> Result<crate::eq::EqSettings, String> {
    player.set_eq(settings.clone());
    let stored = player.eq_settings();
    crate::eq::save_settings(&state.eq_path, &stored)?;
    Ok(stored)
}

/// Band centre frequencies + available preset names.
#[tauri::command]
pub fn eq_bands() -> (Vec<f32>, Vec<&'static str>) {
    (crate::eq::BANDS.to_vec(), crate::eq::preset_names())
}

#[tauri::command]
pub fn eq_preset(name: String) -> Option<Vec<f32>> {
    crate::eq::preset(&name)
}

/// Look up album artwork online (user-initiated). Cached only: audio files and
/// their tags are never modified.
#[tauri::command]
pub async fn download_cover(
    state: tauri::State<'_, AppState>,
    artist: String,
    album: String,
) -> Result<Option<String>, String> {
    let dir = state.covers_dir.clone();
    crate::covers::fetch(&dir, &artist, &album).await
}

/// Lyrics of a local file: the `.lrc` sidecar (timestamps kept, so the UI can
/// follow along) wins over the tag's plain text.
#[tauri::command]
pub fn local_lyrics(path: String) -> Option<crate::lyrics::Lyrics> {
    crate::lyrics::local(std::path::Path::new(&path))
}

/// Look the track up online (LRCLIB, user initiated). Cached; never writes
/// into the audio file or its tags.
#[tauri::command]
pub async fn fetch_lyrics(
    state: tauri::State<'_, AppState>,
    artist: String,
    title: String,
    album: String,
    duration: u64,
) -> Result<Option<crate::lyrics::Lyrics>, String> {
    let dir = state.lyrics_dir.clone();
    crate::lyrics::fetch_online(&dir, &artist, &title, &album, duration).await
}

/// Save the lyrics as a `.lrc` sidecar next to the track (new file only).
#[tauri::command]
pub fn save_lyrics(path: String, text: String) -> Result<String, String> {
    let written = crate::lyrics::save_sidecar(std::path::Path::new(&path), &text)?;
    Ok(written.to_string_lossy().into_owned())
}

/// Embedded artwork of a local file as a data URI (None when it has none).
///
/// The picture is thumbnailed and cached on disk by content hash before it is
/// encoded: the files carry 1400 px artwork, and a full-size bitmap costs the
/// webview megabytes per cover. `size` is how many pixels the caller is about
/// to paint (the grid asks for its card size); leaving it out keeps the 300 px
/// default, so an existing `invoke('local_cover', { path })` is unchanged.
#[tauri::command]
pub fn local_cover(
    state: tauri::State<'_, AppState>,
    path: String,
    size: Option<u32>,
) -> Result<Option<String>, String> {
    let thumbs = state.covers_dir.join("thumbs");
    let path = std::path::Path::new(&path);
    // `Err` is the transient case (the file itself could not be read: the
    // drive was unmounted or asleep); `Ok(None)` is the stable "no artwork".
    // The panel retries the first and never the second.
    match size {
        Some(px) => crate::library::embedded_cover_sized(path, &thumbs, px),
        None => crate::library::embedded_cover(path, &thumbs),
    }
}

// ---- update notice (the project's public release API, no credentials) ----

/// The project's latest release, when it is newer than this build.
///
/// `None` covers every failure by design — offline, host down, unexpected
/// JSON, 404, timeout — and also "nothing newer", so the UI has nothing to
/// show and nothing to report. The request runs on a blocking thread behind a
/// short timeout: opening the window is never held by the network.
#[tauri::command]
pub async fn check_app_update() -> Option<crate::updates::LatestRelease> {
    tauri::async_runtime::spawn_blocking(|| crate::updates::check(env!("CARGO_PKG_VERSION")))
        .await
        .ok()
        .flatten()
}

// ---- installing the update (S1-S3 of `odd/tasks/auto-update.md`) ----

/// How this copy was installed and what the chip may offer: an in-app update
/// for an AppImage, the exact package-manager command for deb/rpm (naming the
/// new release's own package file, so the version it is for comes along), and
/// nothing at all when no public key is configured (S3, fail-closed).
#[tauri::command]
pub fn update_install_action(version: Option<String>) -> crate::updates::UpdateAction {
    crate::updates::current_update_action(version.as_deref())
}

/// Download, verify and install the AppImage update (S1).
///
/// The public key is checked first (fail-closed), then the release is re-read
/// so the manifest cannot be paired with a stale notice, then the manifest URL
/// is resolved from that release, and only then does the plugin fetch anything.
/// The plugin verifies the minisign signature of the archive and swaps the file
/// `$APPIMAGE` points at; every refusal below happens before that, so a bad
/// signature, a version mismatch or a transport error leaves the running file
/// untouched. The caller relaunches the app (`restart_app`) once this returns.
#[tauri::command]
pub async fn install_app_update(app: tauri::AppHandle, version: String) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;

    if crate::updates::UPDATER_PUBKEY.trim().is_empty() {
        return Err(
            "no update public key is configured: this build cannot install updates in-app"
                .to_string(),
        );
    }
    // The plugin installs over `$APPIMAGE` (Tauri's own env reads the same
    // variable), so this only asks "is this an AppImage at all": a package
    // install never reaches the download, it gets the command instead (S2).
    let is_appimage = std::env::var("APPIMAGE").is_ok_and(|path| !path.trim().is_empty());
    if !is_appimage {
        return Err(
            "this copy is not an AppImage: update it with your package manager".to_string(),
        );
    }

    let release = tauri::async_runtime::spawn_blocking(|| {
        crate::updates::check(env!("CARGO_PKG_VERSION"))
    })
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "there is no newer release to install".to_string())?;
    if release.version != version {
        return Err(format!(
            "the newer release is {}, not {version}: reopen the notice",
            release.version
        ));
    }

    let manifest = crate::updates::manifest_url(&release).ok_or_else(|| {
        format!(
            "release {} publishes no {}: update it with your package manager",
            release.version,
            crate::updates::MANIFEST_ASSET
        )
    })?;
    let endpoint = tauri::Url::parse(&manifest).map_err(|e| format!("update manifest: {e}"))?;
    let updater = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .map_err(|e| format!("update manifest: {e}"))?
        .build()
        .map_err(|e| format!("update manifest: {e}"))?;
    let Some(update) = updater
        .check()
        .await
        .map_err(|e| format!("could not read the update manifest: {e}"))?
    else {
        return Err(format!(
            "the manifest does not offer {} for this build",
            release.version
        ));
    };

    // The gate the request names: manifest version, archive version and the
    // signature all have to agree before a byte is downloaded.
    crate::updates::artifact_gate(
        &release.version,
        &update.version,
        update.download_url.as_str(),
        &update.signature,
    )?;

    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tauri::Emitter;
    let downloaded = Arc::new(AtomicU64::new(0));
    let reported = Arc::new(AtomicU64::new(0));
    let progress_app = app.clone();
    let bytes = update
        .download(
            move |chunk, total| {
                let done = downloaded.fetch_add(chunk as u64, Ordering::Relaxed) + chunk as u64;
                // One event per 64 KiB: a paint per chunk would flood the
                // webview, and the bar only shows whole percentages.
                if done - reported.load(Ordering::Relaxed) >= 64 * 1024
                    || total.is_some_and(|total| done >= total)
                {
                    reported.store(done, Ordering::Relaxed);
                    let _ = progress_app.emit(
                        crate::updates::PROGRESS_EVENT,
                        crate::updates::UpdateProgress {
                            downloaded: done,
                            total,
                        },
                    );
                }
            },
            || {},
        )
        .await
        .map_err(|e| format!("the update could not be downloaded or verified: {e}"))?;

    // `install` verifies the bytes again and then replaces the AppImage in
    // place; nothing outside that file is written.
    update
        .install(bytes)
        .map_err(|e| format!("the update could not be installed: {e}"))?;
    let _ = app.emit(crate::updates::INSTALLED_EVENT, ());
    Ok(())
}

// ---- what's new (the changelog embedded in the binary) ----

/// The changelog section of the running build, or `None` when the release has
/// none: silence is the contract, not an empty dialog (`odd/tasks/whats-new.md`,
/// S3). No network, no Forgejo — the notes ship inside the binary, and they are
/// all the dialog shows: the app never sends anyone to the project's instance
/// (`odd/tasks/no-forgejo-visits.md`).
#[tauri::command]
pub fn whats_new() -> Option<crate::whats_new::WhatsNew> {
    crate::whats_new::for_version(env!("CARGO_PKG_VERSION"))
}
