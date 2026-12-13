//! Local library, playlists, podcasts, organize, inbox, ratings and CD rip
//! commands.
//!
//! Split out of the former single `commands.rs`; the IPC paths are unchanged
//! because `mod.rs` re-exports every command.

use super::{client_from_config, AppState};
use crate::config::{load_config, save_config};
use std::sync::atomic::Ordering;
use std::sync::Arc;

// ---- local library (MusicBee-style local-first playback) ----

/// Legacy single-folder writer: replaces the whole list.
#[tauri::command]
pub fn set_local_folder(state: tauri::State<'_, AppState>, folder: String) -> Result<(), String> {
    let path = state.config_path.clone();
    let mut cfg = load_config(&path).ok_or("not connected: save a server config first")?;
    let trimmed = folder.trim().to_owned();
    cfg.local_folders = if trimmed.is_empty() { vec![] } else { vec![trimmed] };
    cfg.local_folder = None;
    save_config(&path, &cfg)
}

/// First folder, kept for older frontends (the settings page lists them all).
#[tauri::command]
pub fn get_local_folder(state: tauri::State<'_, AppState>) -> Option<String> {
    load_config(&state.config_path).and_then(|c| c.folders().first().cloned())
}

#[tauri::command]
pub fn list_local_folders(state: tauri::State<'_, AppState>) -> Vec<String> {
    load_config(&state.config_path).map(|c| c.folders()).unwrap_or_default()
}

#[tauri::command]
pub fn add_local_folder(state: tauri::State<'_, AppState>, folder: String) -> Result<Vec<String>, String> {
    let path = state.config_path.clone();
    let mut cfg = load_config(&path).ok_or("not connected: save a server config first")?;
    // One canonical spelling, established where the root enters: without it a
    // hand-edited `.../disk/` reaches the scan's prefix comparisons and defeats
    // the prune guard (see `library::normalize_root`).
    let trimmed = crate::library::normalize_root(&folder);
    if trimmed.is_empty() {
        return Ok(cfg.folders());
    }
    let mut folders = cfg.folders();
    if !folders.iter().any(|f| f == &trimmed) {
        folders.push(trimmed);
    }
    cfg.local_folders = folders;
    cfg.local_folder = None;
    save_config(&path, &cfg)?;
    Ok(cfg.folders())
}

#[tauri::command]
pub fn remove_local_folder(state: tauri::State<'_, AppState>, folder: String) -> Result<Vec<String>, String> {
    let path = state.config_path.clone();
    let mut cfg = load_config(&path).ok_or("not connected: save a server config first")?;
    let folders: Vec<String> = cfg.folders().into_iter().filter(|f| f != &folder).collect();
    cfg.local_folders = folders;
    cfg.local_folder = None;
    save_config(&path, &cfg)?;
    Ok(cfg.folders())
}


/// One page of the flat list, answered by the database.
///
/// This is the IPC the paged table will use: filtering, ordering and grouping
/// happen in SQL, so the webview never holds the whole library to paint a
/// screenful.
#[derive(serde::Deserialize)]
pub struct PageRequest {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub album: Option<String>,
    /// Already expanded through the genre hierarchy by the caller.
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub year: Option<String>,
    /// The comparison after `rating:` (`4`, `>=4`, …), parsed by the database.
    #[serde(default)]
    pub rating: Option<String>,
    /// `title` | `artist` | `album` | `duration` | `rating`.
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub asc: bool,
    /// `artist` | `album`.
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: usize,
}

/// A page larger than this is almost always a caller bug, and shipping it
/// would defeat the point of paging.
const MAX_PAGE: usize = 500;
const DEFAULT_PAGE: usize = 200;

fn parse_sort(value: &Option<String>) -> Option<crate::library_db::SortKey> {
    use crate::library_db::SortKey;
    match value.as_deref()? {
        "title" => Some(SortKey::Title),
        "artist" => Some(SortKey::Artist),
        "album" => Some(SortKey::Album),
        "duration" => Some(SortKey::Duration),
        "rating" => Some(SortKey::Rating),
        _ => None,
    }
}

fn parse_group(value: &Option<String>) -> Option<crate::library_db::GroupBy> {
    use crate::library_db::GroupBy;
    match value.as_deref()? {
        "artist" => Some(GroupBy::Artist),
        "album" => Some(GroupBy::Album),
        _ => None,
    }
}

// Both of these read the catalog, which on an 18k-track library is megabytes of
// SQLite and disk. A synchronous `#[tauri::command]` runs on the window's
// thread, so a scan reading the library over USB froze the UI (`state=D
// wmap=filemap_get_pages` on the main thread). `async` moves them to the async
// runtime; the visible behaviour is identical, the window keeps painting.
#[tauri::command]
pub async fn library_page(
    state: tauri::State<'_, AppState>,
    query: PageRequest,
) -> Result<crate::library_db::Page, String> {
    let db = crate::library_db::LibraryDb::open(&state.library_db_path)?;
    let limit = if query.limit == 0 {
        DEFAULT_PAGE
    } else {
        query.limit.min(MAX_PAGE)
    };
    db.page(&crate::library_db::PageQuery {
        text: query.text,
        title: query.title,
        artist: query.artist,
        album: query.album,
        genres: query.genres,
        year: query.year,
        rating: query.rating,
        sort: parse_sort(&query.sort),
        asc: query.asc,
        group: parse_group(&query.group),
        offset: query.offset,
        limit,
    })
}

#[cfg(test)]
mod page_request_tests {
    use super::*;

    #[test]
    fn unknown_sort_and_group_fall_back_to_default_order() {
        assert!(parse_sort(&Some("nonsense".into())).is_none());
        assert!(parse_group(&Some("nonsense".into())).is_none());
        assert!(parse_sort(&None).is_none());
    }

    #[test]
    fn known_sort_and_group_map_to_the_query_types() {
        use crate::library_db::{GroupBy, SortKey};
        assert_eq!(parse_sort(&Some("rating".into())), Some(SortKey::Rating));
        assert_eq!(parse_sort(&Some("duration".into())), Some(SortKey::Duration));
        assert_eq!(parse_group(&Some("artist".into())), Some(GroupBy::Artist));
    }
}

#[tauri::command]
pub async fn list_local_tracks(
    state: tauri::State<'_, AppState>,
) -> Result<Arc<Vec<crate::library::LocalTrack>>, String> {
    let folders = load_config(&state.config_path)
        .map(|c| c.folders())
        .ok_or_else(|| "not connected: save a server config first".to_string())?;
    if folders.is_empty() {
        return Err("no local folder set".to_string());
    }
    // A finished background scan cached its result: return it instantly. The
    // synchronous path is only a fallback for callers that never started one.
    let control = scan_control();
    // Clone the Arc, not the library: the frontend still deserialises a copy,
    // but the backend no longer duplicates 18k tracks on every call.
    if let Some(tracks) = control
        .tracks
        .lock()
        .map_err(|_| "scan lock poisoned")?
        .as_ref()
        .map(Arc::clone)
    {
        // Serialising from the shared handle means the backend never holds a
        // second copy of the library, not even briefly.
        return Ok(tracks);
    }
    Ok(Arc::new(crate::library::scan_local_folders(&folders)?))
}

// ---- background scan (async, with progress) ----

/// The single scan worker, shared across commands and the frontend.
static SCAN_CONTROL: std::sync::OnceLock<std::sync::Arc<crate::library::ScanControl>> =
    std::sync::OnceLock::new();

fn scan_control() -> std::sync::Arc<crate::library::ScanControl> {
    SCAN_CONTROL
        .get_or_init(crate::library::ScanControl::new)
        .clone()
}

/// Kick off a background scan. Returns immediately; progress arrives via
/// `scan_progress` (polled) and completion via the `scan-finished` event.
///
/// `force` is the caller's intent, not a convention: `Some(true)` is a scan the
/// user asked for (the panel menu's *Scan*, or the view refreshing after it
/// changed files itself) and always walks the tree; absent/`false` is the app
/// start, where the recorded directories may answer the pass without walking
/// (`library::quick_check`, S1/S3).
///
/// `async` on purpose: the quick check `stat`s the recorded directories and, on
/// a hit, loads the rows the UI is about to ask for, so it runs off the main
/// thread instead of blocking the window at start.
#[tauri::command]
pub async fn start_scan(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    force: Option<bool>,
) -> Result<crate::library::ScanProgress, String> {
    use crate::library::ScanMode;

    let folders = load_config(&state.config_path)
        .map(|c| c.folders())
        .ok_or_else(|| "not connected: save a server config first".to_string())?;
    if folders.is_empty() {
        return Err("no local folder set".to_string());
    }
    let control = scan_control();
    // The check and the claim are one decision inside `ScanControl::begin`:
    // with a gap between them two overlapping `start_scan` calls (the startup
    // pass and the watcher) could both claim the scan, and the first worker
    // to finish marked `running:false` while the other still walked — every
    // reader took that live walk for a quick-check hit (the banner lied
    // mid-scan and the user's requested pass was swallowed).
    match control.begin(force.unwrap_or(false)) {
        crate::library::ScanBegin::Attach(progress) => Ok(progress),
        crate::library::ScanBegin::Walk(mut mode, claim) => {
            control.cancel.store(false, Ordering::Relaxed);
            let worker = control.clone();
            let app2 = app.clone();
            let db_path = state.library_db_path.clone();

            // The quick check runs before the worker, for one reason: an
            // unchanged start has to answer "nothing to do" in the very call
            // that asked for the scan, so the UI never receives a `counting`
            // snapshot it would paint as a banner. When it does not answer,
            // the worker walks the tree.
            if mode == ScanMode::Startup {
                let hit = crate::library::quick_check(&folders, &worker, Some(&db_path));
                let forced = control.take_force_request();
                // The window closes either way: a request that raced past it
                // is served by the walk that starts now, or by the next
                // claim (see `a_pending_force_request_upgrades_the_next_claim`).
                control.close_quick_window();
                if let Some(_outcome) = hit {
                    if !forced {
                        use tauri::Emitter;
                        let _ = app2.emit("scan-finished", true);
                        return Ok(control.snapshot());
                    }
                    // A rescan the user asked for arrived while this startup
                    // pass was checking the folders (S3): the cache answer is
                    // theirs to refuse, and a requested pass prunes (S4). The
                    // hit left the control in the finished state, so the walk
                    // re-owns the claim before spawning (review R3-001) — a
                    // walk on an idle claim would let the next `begin` slip a
                    // second pass in mid-tree. If another caller already took
                    // the claim, that pass is the live answer: stop here
                    // rather than double-walk.
                    if !control.reclaim() {
                        return Ok(control.snapshot());
                    }
                    mode = ScanMode::Full;
                } else if forced {
                    // The check missed, so the live claim still belongs to
                    // this pass — but the user's assertion walks full (prunes),
                    // not the startup mode that can only add (R1-001/R3-002).
                    mode = ScanMode::Full;
                }
            }

            std::thread::spawn(move || {
                use tauri::Emitter;
                // The worker keeps the caller's intent: a start that fell
                // through the quick check walks the tree, but it is still a
                // start, and a start never deletes rows (S4 / V3).
                let outcome =
                    crate::library::scan_all_with_progress(&folders, &worker, Some(&db_path), mode);
                {
                    let mut guard =
                        worker.progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.running = false;
                }
                let _ = app2.emit("scan-finished", outcome.is_ok());
            });

            // Report this pass's own claim, not a snapshot the worker may
            // have already rewritten: `running:false` on a returned snapshot
            // then always means the quick check answered, never "the real
            // scan finished before the call returned".
            Ok(claim)
        }
    }
}

/// Current scan progress (polled by the UI while it runs).
#[tauri::command]
pub fn scan_progress() -> crate::library::ScanProgress {
    scan_control().snapshot()
}

/// Ask the running scan to stop at the next file.
#[tauri::command]
pub fn cancel_scan() {
    scan_control().cancel.store(true, Ordering::Relaxed);
}

// ---- local playlists (no server involved) ----

#[tauri::command]
pub fn list_local_playlists(
    state: tauri::State<'_, AppState>,
) -> Vec<crate::playlists_local::LocalPlaylist> {
    crate::playlists_local::load_all(&state.playlists_path)
}

#[tauri::command]
pub fn save_local_playlist(
    state: tauri::State<'_, AppState>,
    name: String,
    mode: String,
    tracks: Vec<crate::playlists_local::LocalTrackRef>,
) -> Result<crate::playlists_local::LocalPlaylist, String> {
    let mode = match mode.as_str() {
        "server" => crate::playlists_local::PlaylistMode::Server,
        _ => crate::playlists_local::PlaylistMode::Local,
    };
    crate::playlists_local::save(&state.playlists_path, &name, mode, tracks)
}

#[tauri::command]
pub fn append_local_playlist_tracks(
    state: tauri::State<'_, AppState>,
    id: String,
    tracks: Vec<crate::playlists_local::LocalTrackRef>,
) -> Result<crate::playlists_local::LocalPlaylist, String> {
    crate::playlists_local::append(&state.playlists_path, &id, tracks)
}

#[tauri::command]
pub fn remove_local_playlist_track(
    state: tauri::State<'_, AppState>,
    id: String,
    index: usize,
) -> Result<(), String> {
    crate::playlists_local::remove_track(&state.playlists_path, &id, index)
}

#[tauri::command]
pub fn rename_local_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
) -> Result<(), String> {
    crate::playlists_local::rename(&state.playlists_path, &id, &name)
}

#[tauri::command]
pub async fn add_tracks_to_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
    song_ids: Vec<String>,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .playlist_add_tracks(&id, &song_ids)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_track_from_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
    index: u32,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .playlist_remove_index(&id, index)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_server_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .delete_playlist(&id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rename_server_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
) -> Result<(), String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .rename_playlist(&id, &name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_local_playlist(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    crate::playlists_local::delete(&state.playlists_path, &id)
}

// ---- M3U/M3U8 (the portable copy of a device playlist) ----

/// Outcome of an import.
///
/// `playlist` is `None` when no entry of the file still exists on disk: the
/// playlist is not created, and the view says so instead of showing an empty
/// one.
#[derive(Debug, serde::Serialize)]
pub struct M3uImport {
    pub playlist: Option<crate::playlists_local::LocalPlaylist>,
    /// Entries that pointed at a file which is no longer on disk.
    pub dropped: usize,
}

/// Write one local playlist as an M3U8 document and answer how many tracks it
/// lists. The playlist and the audio files are only read (S1).
#[tauri::command]
pub fn export_playlist_m3u(
    state: tauri::State<'_, AppState>,
    playlist_id: String,
    destination: String,
) -> Result<usize, String> {
    if destination.trim().is_empty() {
        return Err("no destination file was chosen".to_string());
    }
    let all = crate::playlists_local::load_all(&state.playlists_path);
    let playlist = all
        .iter()
        .find(|p| p.id == playlist_id)
        .ok_or_else(|| "playlist not found".to_string())?;
    crate::playlists_m3u::check_exportable(playlist)?;
    let body = crate::playlists_m3u::format_m3u8(&playlist.tracks);
    // A single write of a document: `playlists.json` is not touched and neither
    // is any music file (S3).
    std::fs::write(&destination, body).map_err(|e| e.to_string())?;
    Ok(playlist.tracks.len())
}

/// Create a new local playlist out of an M3U/M3U8 file (S2).
///
/// The entries are resolved against the file's own directory, the ones whose
/// audio file is gone are dropped and counted, and the playlist always gets a
/// new id: an import never merges into an existing playlist (S3).
#[tauri::command]
pub fn import_playlist_m3u(
    state: tauri::State<'_, AppState>,
    source: String,
) -> Result<M3uImport, String> {
    let path = std::path::Path::new(&source);
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    // Relative entries belong to the file's directory, never to the process'
    // working directory.
    let base = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => std::path::Path::new("."),
    };
    let (kept, dropped) =
        crate::playlists_m3u::keep_existing(crate::playlists_m3u::parse_m3u8(&text, base));
    if kept.is_empty() {
        return Ok(M3uImport {
            playlist: None,
            dropped,
        });
    }
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::trim)
        .filter(|stem| !stem.is_empty())
        .unwrap_or("Imported playlist")
        .to_string();
    let tracks = kept
        .into_iter()
        .map(|entry| crate::playlists_local::LocalTrackRef {
            title: entry
                .title
                .unwrap_or_else(|| m3u_title_from_path(&entry.path)),
            artist: None,
            // An unknown length is stored as 0: that is how a ref spells "no
            // duration", and `-1` never survives the trip.
            duration: entry
                .duration
                .filter(|secs| *secs > 0)
                .map(|secs| secs.min(i64::from(u32::MAX)) as u32)
                .unwrap_or(0),
            id: entry.path,
        })
        .collect();
    let playlist = crate::playlists_local::save(
        &state.playlists_path,
        &name,
        crate::playlists_local::PlaylistMode::Local,
        tracks,
    )?;
    Ok(M3uImport {
        playlist: Some(playlist),
        dropped,
    })
}

/// Title of last resort for an imported entry with no display text: the file's
/// own name.
fn m3u_title_from_path(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(path)
        .to_owned()
}

/// Tag patches from the UI arrive as optional plain values.
///
/// `clear` names the fixed fields to remove from the tag. It cannot be replaced
/// by "send `null`": Tauri turns both an explicit `null` and an absent argument
/// into `None`, so a field emptied in the dialog and a field the dialog never
/// shows are indistinguishable here. `edit_tags` writes a field only when it
/// got a value and removes one only when its name is in `clear`.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // one flat IPC signature per patch field
pub fn edit_local_track(
    path: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    genre: Option<String>,
    album_artist: Option<String>,
    year: Option<u32>,
    track: Option<u32>,
    disc: Option<u32>,
    track_total: Option<u32>,
    disc_total: Option<u32>,
    publisher: Option<String>,
    composer: Option<String>,
    conductor: Option<String>,
    comments: Option<String>,
    grouping: Option<String>,
    title_sort: Option<String>,
    artist_sort: Option<String>,
    album_sort: Option<String>,
    clear: Option<Vec<String>>,
    custom: Option<Vec<crate::tags_editor::TagItemPair>>,
    custom_remove: Option<Vec<String>>,
) -> Result<(), String> {
    crate::tags_editor::edit_tags(
        std::path::Path::new(&path),
        crate::tags_editor::TagPatch {
            title,
            artist,
            album,
            genre,
            album_artist,
            year,
            track,
            disc,
            track_total,
            disc_total,
            publisher,
            composer,
            conductor,
            comments,
            grouping,
            title_sort,
            artist_sort,
            album_sort,
            clear,
            custom,
            custom_remove,
        },
    )
}

/// The file's tag items that the fifteen fixed fields do not own.
///
/// Feeds the dialog's Etiquetas tab: the same data the properties tab shows
/// (title, artist, album, genre, album artist, year, track/disc and their
/// totals, publisher, composer, conductor, comments, grouping) is left out, so
/// no tag appears twice and each one is edited where the user expects it.
#[tauri::command]
pub fn local_tag_items(path: String) -> Result<Vec<crate::tags_editor::TagItemPair>, String> {
    crate::tags_editor::tag_items(std::path::Path::new(&path))
}

/// The three sort values this file already carries (S8), for the Orden tab.
///
/// The dialog prefills its three Orden boxes from this answer, so an override
/// written earlier is visible and emptying its box removes it by name. It is
/// exactly the file's own sort tags (`title`/`artist`/`album`, absent when the
/// file has none): the keys the catalog derives are never sent, so "absent"
/// keeps meaning "follow the visible value" and an untouched box never writes.
#[tauri::command]
pub fn local_sort_tags(path: String) -> Result<crate::library::SortTags, String> {
    crate::library::sort_tags(std::path::Path::new(&path))
}

/// Bulk variant: one patch across many selected files.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // mirrors edit_local_track
pub fn edit_local_tracks(
    paths: Vec<String>,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    genre: Option<String>,
    album_artist: Option<String>,
    year: Option<u32>,
    track: Option<u32>,
    disc: Option<u32>,
    track_total: Option<u32>,
    disc_total: Option<u32>,
    publisher: Option<String>,
    composer: Option<String>,
    conductor: Option<String>,
    comments: Option<String>,
    grouping: Option<String>,
    title_sort: Option<String>,
    artist_sort: Option<String>,
    album_sort: Option<String>,
    clear: Option<Vec<String>>,
    custom: Option<Vec<crate::tags_editor::TagItemPair>>,
    custom_remove: Option<Vec<String>>,
) -> Result<(usize, Vec<String>), String> {
    Ok(crate::tags_editor::edit_many(
        &paths,
        crate::tags_editor::TagPatch {
            title,
            artist,
            album,
            genre,
            album_artist,
            year,
            track,
            disc,
            track_total,
            disc_total,
            publisher,
            composer,
            conductor,
            comments,
            grouping,
            title_sort,
            artist_sort,
            album_sort,
            clear,
            custom,
            custom_remove,
        },
    ))
}

/// Music folders a cover write is allowed to touch.
fn music_roots(state: &tauri::State<'_, AppState>) -> Vec<std::path::PathBuf> {
    load_config(&state.config_path)
        .map(|cfg| cfg.folders())
        .unwrap_or_default()
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect()
}

/// Write one cover into every track of an album (MusicBee's "save artwork to
/// the files").
///
/// One album-level command: the frontend looks the image up with the existing
/// `download_cover` helper, discloses how many files it will change and asks
/// for confirmation before invoking this. `image` is the data URI that lookup
/// answers (raw base64 is accepted too).
///
/// Only files inside the configured music folders may be written — anything
/// outside refuses the whole album before a byte is read; and the summary is
/// honest per file: `skipped` are files that already carried artwork,
/// `failed` names the ones that could not be written.
#[tauri::command]
pub fn write_album_cover(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
    image: String,
) -> Result<crate::tags_editor::CoverWriteSummary, String> {
    let roots = music_roots(&state);
    let bytes = crate::tags_editor::decode_cover_image(&image)?;
    crate::tags_editor::embed_album_cover(&paths, &bytes, &roots)
}

/// Write one cover into one file or into every file of an album.
///
/// `replace` is the difference the tag dialog's Artwork tab needs: `false` fills
/// what is missing (what the album panel asks for), `true` makes the given image
/// the cover and drops the one that was there.
#[tauri::command]
pub fn write_covers(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
    image: String,
    replace: bool,
) -> Result<crate::tags_editor::CoverWriteSummary, String> {
    let roots = music_roots(&state);
    let bytes = crate::tags_editor::decode_cover_image(&image)?;
    crate::tags_editor::embed_covers(&paths, &bytes, &roots, replace)
}

/// Remove the embedded cover from one file or from every file of an album.
#[tauri::command]
pub fn remove_covers(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
) -> Result<crate::tags_editor::CoverWriteSummary, String> {
    let roots = music_roots(&state);
    crate::tags_editor::remove_covers(&paths, &roots)
}

/// Turn an image the user picked in the file dialog into a data URI.
///
/// Read only: the type is sniffed from the bytes, so a JPEG named `.png` is
/// stored as what it really is. The dialog then writes it through `write_covers`.
#[tauri::command]
pub fn read_cover_file(path: String) -> Result<String, String> {
    crate::tags_editor::cover_data_uri(std::path::Path::new(&path))
}

/// System/settings snapshot for the Settings screen.
#[derive(Debug, serde::Serialize)]
pub struct SystemStatus {
    pub version: String,
    pub config_dir: String,
    pub server_url: Option<String>,
    pub server_user: Option<String>,
    pub local_folder: Option<String>,
    pub ffmpeg_available: bool,
}

#[tauri::command]
pub fn system_status(state: tauri::State<'_, AppState>) -> SystemStatus {
    let cfg = load_config(&state.config_path);
    let ffmpeg_available = std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    SystemStatus {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        config_dir: state
            .config_path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        server_url: cfg.as_ref().map(|c| c.server_url.clone()),
        server_user: cfg.as_ref().map(|c| c.user.clone()),
        local_folder: cfg.as_ref().and_then(|c| c.folders().first().cloned()),
        ffmpeg_available,
    }
}

// ---- podcasts (local RSS feeds) ----

/// Play one podcast episode, resuming from the saved position.
///
/// Position is persisted from the playback thread (every ~10 s) and cleared
/// when the episode finishes, so the resume survives restarts.
#[tauri::command]
pub async fn play_podcast(
    player: tauri::State<'_, crate::player::Player>,
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    url: String,
    title: String,
    start_ms: Option<u64>,
) -> Result<(), String> {
    let progress_path = state.podcasts_progress_path.clone();
    let progress_url = url.clone();
    let last_saved = std::sync::Arc::new(std::sync::Mutex::new(0u64));
    let finish_app = app.clone();
    let error_app = app.clone();
    let tick_app = app.clone();
    let finish_path = progress_path.clone();
    let finish_url = progress_url.clone();
    let tick_path = progress_path.clone();
    let tick_url = progress_url.clone();
    let meta = crate::player::Playing {
        song_id: url.clone(),
        title,
        artist: None,
    };
    player.play_with_start(
        url,
        meta,
        start_ms.unwrap_or(0),
        move || {
            let _ = crate::podcasts::save_progress(&finish_path, &finish_url, 0);
            use tauri::Emitter;
            let _ = finish_app.emit("player-finished", ());
        },
        move |message: String| {
            use tauri::Emitter;
            let _ = error_app.emit("player-error", message);
        },
        move |pos_ms: u64| {
            use tauri::Emitter;
            let _ = tick_app.emit("player-position", pos_ms);
            let mut last = last_saved.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if pos_ms >= *last + 10_000 {
                *last = pos_ms;
                let _ = crate::podcasts::save_progress(&tick_path, &tick_url, (pos_ms / 1000) as u32);
            }
        },
    );
    Ok(())
}

#[tauri::command]
pub fn get_podcast_progress(
    state: tauri::State<'_, AppState>,
) -> std::collections::BTreeMap<String, u32> {
    crate::podcasts::load_progress(&state.podcasts_progress_path)
}

#[tauri::command]
pub fn get_cached_episodes(
    state: tauri::State<'_, AppState>,
) -> std::collections::BTreeMap<String, String> {
    crate::podcasts::load_cached(&state.podcast_cache_map_path)
}

/// Download one episode into the app cache and return the local path.
#[tauri::command]
pub async fn cache_podcast_episode(
    state: tauri::State<'_, AppState>,
    url: String,
) -> Result<String, String> {
    let ext = url
        .split('?')
        .next()
        .unwrap_or(&url)
        .rsplit('.')
        .next()
        .filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("mp3")
        .to_lowercase();
    // FNV-1a: stable file name per URL, no extra dependency.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    let dir = state.podcast_cache_dir.clone();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(format!("{hash:016x}.{ext}"));

    let client = reqwest::Client::builder()
        .user_agent("g-music/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    let response = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("download failed: HTTP {}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
    let path = dest.to_string_lossy().to_string();
    crate::podcasts::record_cached(&state.podcast_cache_map_path, &url, &path)?;
    Ok(path)
}

#[tauri::command]
pub fn list_podcast_feeds(state: tauri::State<'_, AppState>) -> Vec<crate::podcasts::PodcastFeed> {
    crate::podcasts::load_feeds(&state.podcasts_path)
}

#[tauri::command]
pub fn add_podcast_feed(
    state: tauri::State<'_, AppState>,
    name: String,
    url: String,
) -> Result<crate::podcasts::PodcastFeed, String> {
    crate::podcasts::add_feed(&state.podcasts_path, &name, &url)
}

#[tauri::command]
pub fn remove_podcast_feed(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    crate::podcasts::remove_feed(&state.podcasts_path, &id)
}

/// The three numbers an OPML import reports to the UI (`S3`), camelCase so
/// the frontend reads them directly.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastImportSummaryDto {
    pub added: usize,
    pub skipped_existing: usize,
    pub ignored: usize,
}

/// Import an OPML file the user picked in the frontend's open dialog (`S5`).
///
/// Additive (`S3`): the file's feeds are appended to the current list with
/// the URLs already subscribed skipped, and nothing is ever removed or
/// rewritten when the file has no feeds. The file is only read.
#[tauri::command]
pub fn import_podcasts_opml(
    state: tauri::State<'_, AppState>,
    source: String,
) -> Result<PodcastImportSummaryDto, String> {
    let existing = crate::podcasts::load_feeds(&state.podcasts_path);
    let summary = crate::podcasts::import_opml(std::path::Path::new(&source), &existing)?;
    if !summary.added.is_empty() {
        let mut feeds = existing;
        feeds.extend(summary.added.iter().cloned());
        crate::podcasts::save_feeds(&state.podcasts_path, &feeds)?;
    }
    Ok(PodcastImportSummaryDto {
        added: summary.added.len(),
        skipped_existing: summary.skipped_existing,
        ignored: summary.ignored,
    })
}

/// Write the current feeds as a standard OPML 2.0 file (`S4`) to the path the
/// user chose in the frontend's save dialog (`S5`), and answer with it.
#[tauri::command]
pub fn export_podcasts_opml(
    state: tauri::State<'_, AppState>,
    destination: String,
) -> Result<String, String> {
    let feeds = crate::podcasts::load_feeds(&state.podcasts_path);
    let path = std::path::Path::new(&destination);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, crate::podcasts::write_opml(&feeds)).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn refresh_podcasts(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::podcasts::PodcastEpisode>, String> {
    let feeds = crate::podcasts::load_feeds(&state.podcasts_path);
    let client = reqwest::Client::builder()
        .user_agent("g-music/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    let mut episodes = Vec::new();
    for feed in feeds {
        let xml = match client.get(&feed.url).send().await {
            Ok(resp) => resp.text().await.unwrap_or_default(),
            Err(_) => continue,
        };
        for episode in crate::podcasts::parse_rss_full(&xml) {
            episodes.push(crate::podcasts::PodcastEpisode {
                feed_name: feed.name.clone(),
                title: episode.title,
                url: episode.url,
                image: episode.image,
            });
        }
    }
    Ok(episodes)
}

// ---- organize files (dry-run + apply) ----

#[tauri::command]
pub fn plan_organize(
    state: tauri::State<'_, AppState>,
    template: Option<String>,
) -> Result<crate::organize::OrganizePlan, String> {
    let folders = load_config(&state.config_path)
        .map(|c| c.folders())
        .ok_or_else(|| "no local folder set".to_string())?;
    if folders.len() > 1 {
        return Err("organize works with a single music folder; remove the extra ones first".into());
    }
    let folder = folders
        .into_iter()
        .next()
        .ok_or_else(|| "no local folder set".to_string())?;
    let tracks = crate::library::scan_local_folder(&folder)?;
    let tpl = template.unwrap_or_else(|| crate::organize::DEFAULT_TEMPLATE.to_owned());
    crate::organize::plan_organize_with(&folder, &tracks, &tpl)
}

#[tauri::command]
pub fn apply_organize(
    state: tauri::State<'_, AppState>,
    moves: Vec<crate::organize::MoveOp>,
) -> Result<(usize, Vec<String>), String> {
    let folder = load_config(&state.config_path)
        .and_then(|c| c.folders().first().cloned())
        .ok_or_else(|| "no local folder set".to_string())?;
    let (applied, errors) =
        crate::organize::apply_moves_within(std::path::Path::new(&folder), &moves);
    if !applied.is_empty() {
        // Ratings are keyed by path: keep them attached to the files.
        let pairs: Vec<(String, String)> = applied
            .iter()
            .map(|op| (op.from.clone(), op.to.clone()))
            .collect();
        crate::ratings::rename_paths(&state.library_db_path, &pairs)?;
        crate::organize::save_last_plan(&state.organize_last_path, &applied)?;
    }
    Ok((applied.len(), errors))
}

/// Reverse the last applied organize plan (paths restored to their originals).
#[tauri::command]
pub fn undo_last_organize(
    state: tauri::State<'_, AppState>,
) -> Result<(usize, Vec<String>), String> {
    let moves = crate::organize::load_last_plan(&state.organize_last_path);
    if moves.is_empty() {
        return Err("nothing to undo".into());
    }
    let (restored, errors) = crate::organize::undo_moves(&moves);
    let remaining = crate::organize::remaining_after_undo(&moves);
    let restored_pairs: Vec<(String, String)> = moves
        .iter()
        .filter(|op| !remaining.iter().any(|r| r.from == op.from && r.to == op.to))
        .map(|op| (op.to.clone(), op.from.clone()))
        .collect();
    if !restored_pairs.is_empty() {
        crate::ratings::rename_paths(&state.library_db_path, &restored_pairs)?;
    }
    if remaining.is_empty() {
        crate::organize::clear_last_plan(&state.organize_last_path)?;
    } else {
        crate::organize::save_last_plan(&state.organize_last_path, &remaining)?;
    }
    Ok((restored, errors))
}

// ---- inbox ----

/// One Inbox row: the track and whether the user already processed it.
#[derive(serde::Serialize)]
pub struct InboxEntry {
    track: crate::library::LocalTrack,
    processed: bool,
}

/// The newest files in the library, for MusicBee's Inbox.
///
/// Processed entries are hidden unless `include_processed` asks for them; the
/// flag travels with every row so the view can restore one entry without
/// keeping a parallel list of what it hid.
#[tauri::command]
pub fn inbox_entries(
    state: tauri::State<'_, AppState>,
    limit: Option<usize>,
    include_processed: Option<bool>,
) -> Result<Vec<InboxEntry>, String> {
    let show_all = include_processed.unwrap_or(false);
    let limit = limit.unwrap_or(50).clamp(1, 500);
    let processed = crate::inbox::load_processed(&state.inbox_path);
    let hidden: Vec<String> = if show_all { Vec::new() } else { processed.clone() };
    let db = crate::library_db::LibraryDb::open(&state.library_db_path)?;
    Ok(db
        .recent(&hidden, limit)?
        .into_iter()
        .map(|track| InboxEntry {
            processed: processed.iter().any(|p| p == &track.path),
            track,
        })
        .collect())
}

/// Mark inbox entries as processed (hidden from the Inbox list).
#[tauri::command]
pub fn mark_inbox_processed(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
) -> Result<usize, String> {
    crate::inbox::mark_processed(&state.inbox_path, &paths)
}

/// Put entries back into the Inbox (an empty list restores everything).
#[tauri::command]
pub fn restore_inbox_processed(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
) -> Result<usize, String> {
    crate::inbox::restore(&state.inbox_path, &paths)
}

#[tauri::command]
pub async fn get_starred(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::subsonic::Song>, String> {
    let path = state.config_path.clone();
    client_from_config(&path)
        .await?
        .get_starred()
        .await
        .map_err(|e| e.to_string())
}

// ---- local ratings (app-side JSON, never written into tags) ----

#[tauri::command]
pub fn get_local_ratings(
    state: tauri::State<'_, AppState>,
) -> std::collections::BTreeMap<String, u8> {
    crate::ratings::load(&state.library_db_path)
}

#[tauri::command]
pub fn set_local_rating(
    state: tauri::State<'_, AppState>,
    path: String,
    rating: u8,
) -> Result<u8, String> {
    crate::ratings::set_rating(&state.library_db_path, &path, rating)
}

// ---- local favourites (♥ app-side, never written into tags) ----

/// Every favourite path of this machine, sorted. Works with no server.
#[tauri::command]
pub fn local_favorites(state: tauri::State<'_, AppState>) -> Vec<String> {
    crate::favorites::load(&state.favorites_path)
        .into_iter()
        .collect()
}

/// Mark (`favorite = true`) or unmark one local track and report the stored
/// state plus the new total, so the caller does not need a second read.
///
/// The value is explicit, not a flip: a selection is marked or unmarked as a
/// whole, and marking twice leaves one favourite.
#[tauri::command]
pub fn set_local_favorite(
    state: tauri::State<'_, AppState>,
    path: String,
    favorite: bool,
) -> Result<(bool, usize), String> {
    let stored = crate::favorites::set(&state.favorites_path, &path, favorite)?;
    let total = crate::favorites::load(&state.favorites_path).len();
    Ok((stored, total))
}

// ---- smart playlists (saved local filters) ----

#[tauri::command]
pub fn list_smart_playlists(state: tauri::State<'_, AppState>) -> Vec<crate::playlists_local::SmartPlaylist> {
    crate::playlists_local::load_smart(&state.smart_playlists_path)
}

#[tauri::command]
pub fn save_smart_playlist(
    state: tauri::State<'_, AppState>,
    name: String,
    filter: String,
    sort_key: String,
    sort_asc: bool,
    rules: Vec<crate::playlists_local::SmartRule>,
) -> Result<crate::playlists_local::SmartPlaylist, String> {
    crate::playlists_local::save_smart(
        &state.smart_playlists_path,
        &name,
        &filter,
        &sort_key,
        sort_asc,
        rules,
    )
}

#[tauri::command]
pub fn update_smart_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
    filter: String,
    sort_key: String,
    sort_asc: bool,
    rules: Vec<crate::playlists_local::SmartRule>,
) -> Result<crate::playlists_local::SmartPlaylist, String> {
    crate::playlists_local::update_smart(
        &state.smart_playlists_path,
        &id,
        &name,
        &filter,
        &sort_key,
        sort_asc,
        rules,
    )
}

/// Evaluate one smart playlist against the current local library.
#[tauri::command]
pub fn run_smart_playlist(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Vec<crate::library::LocalTrack>, String> {
    let smart = crate::playlists_local::load_smart(&state.smart_playlists_path)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "smart playlist not found".to_string())?;
    let folders = load_config(&state.config_path)
        .map(|c| c.folders())
        .ok_or_else(|| "no local folder set".to_string())?;
    let tracks = crate::library::scan_local_folders(&folders)?;
    // One read of the app-side stars, handed to every rule: the catalog row has
    // no rating of its own and this must not become a query per rule.
    let ratings = crate::ratings::load(&state.library_db_path);
    Ok(crate::playlists_local::evaluate_smart(
        tracks,
        &ratings,
        &smart.filter,
        &smart.rules,
        &smart.sort_key,
        smart.sort_asc,
    ))
}

#[tauri::command]
pub fn delete_smart_playlist(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    crate::playlists_local::delete_smart(&state.smart_playlists_path, &id)
}

/// Which filesystem events actually mean "the library changed".
///
/// `notify` subscribes to `IN_OPEN`/`IN_ATTRIB` too, so a plain rescan (which
/// opens every file to read tags) would feed itself: scan → open events →
/// scan → … That loop showed up in the UI as a flashing "Scanning…".
pub(crate) fn is_relevant_library_event(
    kind: &notify::EventKind,
    paths: &[std::path::PathBuf],
) -> bool {
    use notify::event::ModifyKind;
    use notify::EventKind;
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) => {}
        // Content or name changes; metadata churn (atime) and Access are noise.
        EventKind::Modify(ModifyKind::Data(_)) | EventKind::Modify(ModifyKind::Name(_)) => {}
        _ => return false,
    }
    paths
        .iter()
        .any(|path| crate::library::is_supported(path))
}

/// Folders currently watched, so repeated calls (one per view mount) do not
/// stack watcher threads that each emit the same event.
static WATCHED_FOLDERS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Watch the local folder and emit `library-changed` (debounced) so the UI
/// rescans automatically, MusicBee-style monitored folders.
#[tauri::command]
pub fn watch_library(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let folders = load_config(&state.config_path)
        .map(|c| c.folders())
        .ok_or_else(|| "no local folder set".to_string())?;
    {
        let mut watched = WATCHED_FOLDERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *watched == folders {
            return Ok(());
        }
        *watched = folders.clone();
    }
    let app2 = app.clone();
    std::thread::spawn(move || {
        let folders = folders;
        use notify::{RecursiveMode, Watcher};
        let (tx, rx) = std::sync::mpsc::channel();
        let Ok(mut watcher) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                // Ignore open/access noise: only real content changes count.
                if !is_relevant_library_event(&event.kind, &event.paths) {
                    return;
                }
                let _ = tx.send(());
            }
        }) else {
            return;
        };
        for folder in &folders {
            if watcher.watch(std::path::Path::new(folder), RecursiveMode::Recursive).is_err() {
                // A missing folder must not kill the watcher for the others.
                continue;
            }
        }
        // Debounce bursts (tag saves, bulk copies) into one event.
        while rx.recv().is_ok() {
            while rx.recv_timeout(std::time::Duration::from_millis(1500)).is_ok() {}
            use tauri::Emitter;
            let _ = app2.emit("library-changed", ());
        }
        drop(watcher);
    });
    Ok(())
}

/// Mirror the window's shuffle/repeat into the desktop service (S6.4).
///
/// The frontend owns both values (`PlaybackSettings.shuffle/repeat`): this only
/// reports what it already applied, so the MPRIS `Shuffle`/`LoopStatus`
/// properties converge on the desktop instead of becoming a second owner. The
/// spelling is validated in `mpris::report_state`, so anything that is not
/// `None`/`Track`/`Playlist` is an error the caller sees, not a silent no-op.
#[tauri::command]
pub fn set_mpris_state(shuffle: bool, loop_status: String) -> Result<(), String> {
    crate::mpris::report_state(shuffle, &loop_status)
}

// ---- ripping a CD (T6 of `odd/tasks/cd-rip.md`) ----

/// Whether the CD ripper is installed. The panel asks this once to decide
/// between opening and showing its "install libcdio-paranoia" tooltip: a PATH
/// lookup in the backend — nothing spawned, nothing cached.
#[tauri::command]
pub fn cdrip_available() -> bool {
    crate::cdrip::ripper_available()
}

/// What `cdrip_scan` answers: the disc as the drive reports it, its MusicBrainz
/// disc id, and the releases that claim it (`[]` when the database does not know
/// the pressing).
#[derive(serde::Serialize)]
pub struct CdScan {
    pub toc: crate::cdrip::CdToc,
    pub disc_id: String,
    pub releases: Vec<crate::cdrip::CdRelease>,
}

/// Read the inserted disc and look it up: the TOC through `cd-paranoia`, then
/// the disc id, then the releases.
///
/// Sequential on purpose. MusicBrainz allows one anonymous request per second,
/// so the steps are one after another instead of fanned out — the lookup could
/// run beside the drive read, but the second request would only meet their
/// throttle (`HTTP 503`), and both answer one screen anyway.
#[tauri::command]
pub async fn cdrip_scan(device: Option<String>) -> Result<CdScan, String> {
    // Reading the TOC spawns `cd-paranoia`: a blocking child process, so it goes
    // to a blocking thread like the player's own jobs.
    let toc = tauri::async_runtime::spawn_blocking(move || crate::cdrip::read_toc(device.as_deref()))
        .await
        .map_err(|error| format!("reading the disc did not finish: {error}"))??;
    let disc_id = crate::cdrip::disc_id(&toc)?;
    let releases = crate::cdrip::lookup_disc(&toc).await?;
    Ok(CdScan {
        toc,
        disc_id,
        releases,
    })
}

/// The ripper's cover cache: its own folder under the app's covers cache, so a
/// release's front never collides with the thumbnails `covers.rs` keeps there.
fn cdrip_cover_dir(state: &AppState) -> std::path::PathBuf {
    state.covers_dir.join("cdrip")
}

/// Rip the ticked tracks of one disc: each of them is extracted, encoded,
/// tagged and covered, with one `cdrip-progress` event per encoder report and a
/// `cdrip-done` when the run is over.
///
/// **One rip at a time** (S2): the claim is taken before any work, so a second
/// call while one runs answers `RIP_BUSY` instead of putting a second pair of
/// child processes on the same drive. The claim is released whatever the run
/// answered — a failed rip must not lock the drive.
#[tauri::command]
pub async fn cdrip_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: crate::cdrip::RipRequest,
) -> Result<crate::cdrip::RipOutcome, String> {
    let cancel = crate::cdrip::RIP.begin()?;
    let cover_dir = cdrip_cover_dir(&state);
    let emitter = {
        let app = app.clone();
        move |progress: crate::cdrip::RipProgress| {
            use tauri::Emitter;
            let _ = app.emit("cdrip-progress", progress);
        }
    };
    let outcome = crate::cdrip::run_rip(cancel, &request, &cover_dir, emitter).await;
    crate::cdrip::RIP.finish();
    let outcome = outcome?;
    // The command's own answer is the outcome; the event is what closes a panel
    // that was reopened (or never saw the promise) — an error still travels as
    // the rejected command, which is the one owner of the message.
    {
        use tauri::Emitter;
        let _ = app.emit("cdrip-done", &outcome);
    }
    Ok(outcome)
}

/// Ask the running rip to stop. Answers whether there was one to stop: a cancel
/// with nothing running is an already-stopped rip, not an error.
#[tauri::command]
pub fn cdrip_cancel() -> bool {
    crate::cdrip::RIP.cancel()
}
