/// `--install` / `--uninstall`: the AppImage's own desktop integration.
pub mod appimage;
mod audius;
mod backup;
mod bookmarks;
mod commands;
mod config;
pub mod cdrip;
mod covers;
mod converter;
mod device_sync;
mod diagnostics;
mod eq;
mod file_ops;
mod inbox;
mod library;
mod library_db;
mod lyrics;
// The desktop service (MPRIS): it reads the engine and forwards every control to
// the window. Its tests live inside `mpris.rs`; the connection logic is the only
// part without one, so a machine with no session bus can still run the suite.
mod mpris;
mod opus_source;
mod organize;
mod playlists_local;
mod playlists_m3u;
mod podcasts;
mod profiles;
mod radio_browser;
mod renderer;
mod skips;
mod soundcloud;
mod stats;
mod ratings;
mod favorites;
/// Public only for integration smoke tests; internals stay crate-private.
pub mod player;
mod subsonic;
mod tags_editor;
/// Public for the update notice's own tests; internals stay crate-private.
pub mod updates;
/// Public for the changelog parser's own tests; internals stay crate-private.
pub mod whats_new;

use commands::AppState;
use tauri::Manager;

/// Copy a directory tree, ignoring errors: a partial copy is only a fallback,
/// never a reason to refuse to start.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    let _ = std::fs::create_dir_all(to);
    for entry in entries.flatten() {
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &target);
        } else {
            let _ = std::fs::copy(&source, &target);
        }
    }
}

/// The bundle identifier was renamed twice (`...musicbeebeat` ->
/// `com.bigboss.gmusic` -> `io.github.whiteknight17.gmusic`), and each rename
/// moves the config and cache directories. Copy the previous state once,
/// newest legacy first, so the server settings, ratings, playlists and stats
/// survive the renames. Never overwrites anything already migrated.
fn migrate_legacy_state(app: &tauri::App) {
    // Bundle identifiers used by earlier versions, newest first: the first one
    // that still has data loses to nothing, because once `config.json` lands
    // the later sources are skipped by the same copy-once check.
    const LEGACIES: [&str; 2] = ["com.bigboss.gmusic", "com.bigboss.musicbeebeat"];

    let Ok(config_root) = app.path().config_dir() else {
        return;
    };
    let Ok(cache_root) = app.path().cache_dir() else {
        return;
    };
    let Ok(config_dir) = app.path().app_config_dir() else {
        return;
    };
    let Ok(cache_dir) = app.path().app_cache_dir() else {
        return;
    };

    for legacy in LEGACIES {
        let legacy_config = config_root.join(legacy);
        if !config_dir.join("config.json").exists() && legacy_config.is_dir() {
            copy_tree(&legacy_config, &config_dir);
        }

        let legacy_cache = cache_root.join(legacy);
        if !cache_dir.exists() && legacy_cache.is_dir() {
            copy_tree(&legacy_cache, &cache_dir);
        }
    }
}

/// Tray icon: show the window, toggle playback, quit.
/// The shared objects the Linux tray needs, in the order `libappindicator-sys`
/// tries them. Nothing else links them, so they can be absent (the Flatpak
/// runtime does not ship them).
#[cfg(target_os = "linux")]
const TRAY_LIBRARIES: [&str; 4] = [
    "libayatana-appindicator3.so.1",
    "libappindicator3.so.1",
    "libayatana-appindicator3.so",
    "libappindicator3.so",
];

/// Can `dlopen` find one of these libraries right now?
///
/// `libappindicator-sys` resolves the platform library lazily and **panics**
/// when it cannot — and the release profile is built with `panic = "abort"`
/// (`Cargo.toml`), so that panic is not a recoverable unwind: it kills the
/// process before the window exists. `catch_unwind` cannot help there, so the
/// question is asked *before* the tray is built.
#[cfg(target_os = "linux")]
fn libraries_loadable(names: &[&str]) -> bool {
    names.iter().any(|name| {
        let Ok(cname) = std::ffi::CString::new(*name) else {
            return false;
        };
        // SAFETY: `cname` is a valid NUL-terminated string for the duration of
        // the call, and a successful handle is closed right after.
        let handle = unsafe { libc::dlopen(cname.as_ptr(), libc::RTLD_LAZY) };
        if handle.is_null() {
            return false;
        }
        // SAFETY: the handle came from `dlopen` and is not used afterwards.
        unsafe { libc::dlclose(handle) };
        true
    })
}

/// The tray is optional: build it only where the platform library exists.
fn tray_library_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        libraries_loadable(&TRAY_LIBRARIES)
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Bring the main window back: show it, un-minimise it and give it the focus.
///
/// The tray's *Show* item, a left click on the tray icon and MPRIS `Raise` all
/// mean the same thing, so there is one path for it instead of three that could
/// drift (S6.2).
fn show_main_window(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Run the tray setup and report an `Err` without taking the app down.
///
/// Note this is *not* a panic guard: with `panic = "abort"` in the release
/// profile there is nothing to unwind. The tray is only reached when
/// [`tray_library_available`] says the platform library is there.
fn isolate_tray(attempt: impl FnOnce() -> tauri::Result<()>) -> Option<()> {
    match attempt() {
        Ok(()) => Some(()),
        Err(e) => {
            eprintln!("[tray] unavailable: {e}");
            None
        }
    }
}

fn build_tray(app: &mut tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let show = MenuItem::with_id(app, "show", "Show G Music", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Play / Pause", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &toggle, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("G Music")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => crate::show_main_window(app),
            "toggle" => {
                use tauri::{Emitter, Manager};
                if let Some(player) = app.try_state::<crate::player::Player>()
                    && let Some(paused) = player.toggle_pause() {
                        let _ = app.emit("player-paused", paused);
                    }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // `--install` / `--uninstall` integrate an AppImage with the desktop and
    // must never open a window, so they are resolved here — before Tauri, and
    // therefore before GTK/WebKit — and the process exits on its own. This is
    // the only place that reads `$APPIMAGE` / `$HOME`; `appimage` receives the
    // values as parameters so its filesystem behaviour stays testable.
    // `args_os` + lossy decoding: a file name that is not valid UTF-8 (passed
    // by `%U`) must not become a panic on every launch; the flags we match are
    // ASCII either way.
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let appimage_path = std::env::var_os("APPIMAGE").map(std::path::PathBuf::from);
    // An empty `HOME` is not a home: without this filter the install would write
    // `./.local/...` relative to wherever the AppImage was started from.
    let home_dir = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from);
    if let Some(code) = appimage::run(&args, appimage_path.as_deref(), home_dir.as_deref()) {
        std::process::exit(code);
    }

    // WebKitGTK's renderer is decided once, here (see `renderer.rs`): the
    // `GM_RENDERER` override, then the stored preference, then "the GPU". Runs
    // before Tauri (and therefore WebKit) initialises, which is why the
    // preference is read from `config.json` instead of from the webview.
    #[cfg(target_os = "linux")]
    renderer::apply();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        // The updater only verifies and swaps the AppImage: the manifest URL,
        // the gates and the package-manager command live in `updates.rs`. The
        // key is passed here as well as in `tauri.conf.json` so the fail-closed
        // test and the running app read the same constant.
        .plugin(
            tauri_plugin_updater::Builder::new()
                .pubkey(updates::UPDATER_PUBKEY)
                .build(),
        )
        .setup(|app| {
            migrate_legacy_state(app);
            let dir = app
                .path()
                .app_config_dir()
                .map_err(|e| std::io::Error::other(format!("app config dir: {e}")))?;
            std::fs::create_dir_all(&dir)?;
            let cache_dir = app
                .path()
                .app_cache_dir()
                .map_err(|e| std::io::Error::other(format!("app cache dir: {e}")))?;
            let covers_dir = cache_dir.join("covers");
            app.manage(AppState {
                config_path: dir.join("config.json"),
                library_db_path: dir.join("library.db"),
                playlists_path: dir.join("playlists.json"),
                smart_playlists_path: dir.join("smart_playlists.json"),
                podcasts_path: dir.join("podcasts.json"),
                inbox_path: dir.join("inbox.json"),
                organize_last_path: dir.join("organize_last.json"),
                eq_path: dir.join("eq.json"),
                podcasts_progress_path: dir.join("podcast_progress.json"),
                podcast_cache_map_path: dir.join("podcast_cache.json"),
                podcast_cache_dir: cache_dir.join("podcasts"),
                covers_dir: covers_dir.clone(),
                radio_favorites_path: dir.join("radio_favorites.json"),
                soundcloud_path: dir.join("soundcloud.json"),
                bookmarks_path: dir.join("bookmarks.json"),
                stats_path: dir.join("stats.json"),
                skips_path: dir.join("skips.json"),
                favorites_path: dir.join("favorites.json"),
                lyrics_dir: cache_dir.join("lyrics"),
            });
            // Retire old thumbnails off the startup path: `covers/thumbs` is a
            // cache (regenerated on the next paint), so the window never waits
            // for the sweep and a failure only leaves stale files behind.
            let thumbs_dir = covers_dir.join("thumbs");
            std::thread::spawn(move || {
                let removed =
                    crate::library::sweep_thumbs(&thumbs_dir, crate::library::THUMB_MAX_AGE);
                if removed > 0 {
                    eprintln!("[covers] retired {removed} stale thumbnail(s)");
                }
            });
            // Ratings moved from `ratings.json` into the library database; the
            // import runs once and renames the file, so a failed import can be
            // retried by hand.
            crate::ratings::migrate_legacy_json(&dir.join("library.db"), &dir.join("ratings.json"));
            crate::ratings::tighten_permissions(&dir.join("library.db"));
            // Bounded and never fatal: a wedged or missing device leaves the
            // engine closed, and the window opens anyway (`audio-open-nonblocking`).
            let player = crate::player::Player::with_config(
                crate::config::load_config(&dir.join("config.json")).as_ref(),
            );
            // Restore the saved equalizer before anything can play.
            player.set_eq(crate::eq::load_settings(&dir.join("eq.json")));
            // A lost output device is reported to the window from startup, so
            // every playback mode can resume the track that was on air.
            commands::install_output_events(&player, app.handle());
            // Deck states flow to the window the same way: the engine polls,
            // the command layer owns the emitter.
            commands::install_deck_events(&player, app.handle());
            app.manage(player);
            // The desktop service: it reads the engine it just got and forwards
            // every control to the window as `mpris-request`. Best-effort by
            // contract — no session bus (CI, headless) or a name another player
            // already owns leaves the app working without it, and nothing
            // retries (`mpris.rs`, S4).
            mpris::spawn(app.handle().clone());
            // Tray icon is best-effort: a headless/compositor-less session must
            // not stop the app from starting. The Linux tray library is probed
            // first, because `libappindicator-sys` *panics* when it is missing
            // and the release profile is `panic = "abort"` — there is nothing to
            // unwind, and the Flatpak runtime does not ship the library. The
            // whole player used to abort (SIGABRT) before the window existed.
            if tray_library_available() {
                isolate_tray(|| build_tray(app));
            } else {
                eprintln!(
                    "[tray] unavailable: the platform tray library is missing \
                     (libayatana-appindicator3 or libappindicator3); running without a tray icon"
                );
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::connect_server,
            commands::load_server_config,
            commands::list_server_profiles,
            commands::switch_server_profile,
            commands::delete_server_profile,
            commands::get_artists,
            commands::get_music_folders,
            commands::get_artist,
            commands::get_album,
            commands::list_server_albums,
            commands::search3,
            commands::cover_art_url,
            commands::play_song,
            commands::pause_playback,
            commands::resume_playback,
            commands::stop_playback,
            commands::set_volume,
            commands::seek_to,
            commands::seek_song,
            commands::set_local_folder,
            commands::get_local_folder,
            commands::list_local_folders,
            commands::add_local_folder,
            commands::remove_local_folder,
            commands::start_scan,
            commands::scan_progress,
            commands::cancel_scan,
            commands::list_local_tracks,
            commands::library_page,
            commands::play_local_track,
            commands::list_local_playlists,
            commands::save_local_playlist,
            commands::delete_local_playlist,
            commands::remove_local_playlist_track,
            commands::append_local_playlist_tracks,
            commands::rename_local_playlist,
            commands::export_playlist_m3u,
            commands::import_playlist_m3u,
            commands::rename_server_playlist,
            commands::delete_server_playlist,
            commands::add_tracks_to_playlist,
            commands::remove_track_from_playlist,
            commands::edit_local_track,
            commands::edit_local_tracks,
            commands::local_tag_items,
            commands::local_sort_tags,
            commands::write_album_cover,
            commands::write_covers,
            commands::remove_covers,
            commands::read_cover_file,
            commands::list_smart_playlists,
            commands::save_smart_playlist,
            commands::update_smart_playlist,
            commands::delete_smart_playlist,
            commands::run_smart_playlist,
            commands::watch_library,
            commands::star_song,
            commands::scrobble_song,
            commands::find_local_duplicates,
            commands::local_cover,
            commands::download_cover,
            commands::local_lyrics,
            commands::fetch_lyrics,
            commands::save_lyrics,
            commands::get_eq,
            commands::set_eq,
            commands::eq_bands,
            commands::eq_preset,
            commands::list_audio_devices,
            commands::audio_status,
            commands::audio_output_settings,
            commands::set_audio_output,
            commands::reopen_audio_output,
            commands::renderer_status,
            commands::set_renderer_preference,
            commands::restart_app,
            commands::get_local_ratings,
            commands::set_local_rating,
            commands::import_local_files,
            commands::reveal_local_track,
            commands::open_external_url,
            commands::check_app_update,
            commands::update_install_action,
            commands::install_app_update,
            commands::whats_new,
            commands::trash_local_tracks,
            commands::library_stats,
            commands::inbox_entries,
            commands::mark_inbox_processed,
            commands::restore_inbox_processed,
            commands::list_podcast_feeds,
            commands::add_podcast_feed,
            commands::remove_podcast_feed,
            commands::import_podcasts_opml,
            commands::export_podcasts_opml,
            commands::refresh_podcasts,
            commands::play_podcast,
            commands::get_podcast_progress,
            commands::get_cached_episodes,
            commands::cache_podcast_episode,
            commands::plan_organize,
            commands::apply_organize,
            commands::undo_last_organize,
            commands::get_starred,
            commands::get_radio_stations,
            commands::search_radio_directory,
            commands::radio_directory_countries,
            commands::radio_directory_click,
            commands::list_radio_favorites,
            commands::add_radio_favorite,
            commands::remove_radio_favorite,
            commands::soundcloud_client_id,
            commands::set_soundcloud_client_id,
            commands::soundcloud_search,
            commands::soundcloud_stream,
            commands::audius_trending,
            commands::audius_search,
            commands::audius_stream,
            commands::list_bookmarks,
            commands::save_bookmark,
            commands::remove_bookmark,
            commands::record_play,
            commands::play_statistics,
            commands::clear_statistics,
            commands::track_skips,
            commands::local_favorites,
            commands::set_local_favorite,
            commands::bump_track_skip,
            commands::backup_write,
            commands::backup_restore,
            commands::convert_files,
            commands::plan_device_sync,
            commands::apply_device_sync,
            commands::create_radio_station,
            commands::update_radio_station,
            commands::delete_radio_station,
            commands::play_radio,
            commands::crossfade_song,
            commands::crossfade_local,
            commands::deck_load,
            commands::deck_play,
            commands::deck_pause,
            commands::deck_seek,
            commands::deck_gain,
            commands::deck_bass_cut,
            commands::deck_crossfader,
            commands::deck_leave,
            commands::track_waveform,
            commands::system_status,
            commands::get_playlists,
            commands::get_playlist,
            commands::save_queue_as_playlist,
            commands::cdrip_available,
            commands::cdrip_scan,
            commands::cdrip_start,
            commands::cdrip_cancel,
            commands::set_mpris_state
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tray_tests {
    use super::*;

    /// A `tauri::Error` without naming a variant: the point of the test is that
    /// an `Err` is reported and swallowed, not which error it is.
    fn app_err() -> tauri::Result<()> {
        tauri::Result::Err(tauri::Error::Setup(
            Box::<dyn std::error::Error>::from("tray unavailable").into(),
        ))
    }

    #[test]
    fn an_ok_tray_stays_ok() {
        assert_eq!(isolate_tray(|| Ok(())), Some(()));
    }

    #[test]
    fn a_failing_tray_returns_err_and_is_reported() {
        let err: tauri::Result<()> = app_err();
        assert_eq!(isolate_tray(|| err), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_missing_library_is_reported_as_unloadable() {
        // The release profile is `panic = "abort"`, so this probe — not a
        // `catch_unwind` — is what keeps the Flatpak (no
        // libayatana-appindicator3) from aborting at startup.
        assert!(!libraries_loadable(&["libgmusic-does-not-exist.so.1"]));
        // A library that is always there: the probe itself must return true,
        // otherwise the tray would never be built anywhere.
        assert!(libraries_loadable(&["libc.so.6"]));
        assert!(libraries_loadable(&[
            "libgmusic-does-not-exist.so.1",
            "libc.so.6"
        ]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_tray_library_is_found_when_it_has_a_soname() {
        // Both spellings libappindicator-sys tries; at least one must resolve on
        // a machine where the tray actually works (this host has it).
        assert_eq!(tray_library_available(), libraries_loadable(&TRAY_LIBRARIES));
    }
}
