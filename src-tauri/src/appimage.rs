//! Desktop integration for the AppImage build: `--install` / `--uninstall`.
//!
//! An AppImage is not installed. The `.desktop` Tauri puts inside the image
//! only appears after `--appimage-extract` (or an integration tool), and the
//! static `G-Music.desktop` that used to ride in the release pointed at
//! `g-music` on the PATH — right only after copying files by hand.
//!
//! The AppImage runtime exports `APPIMAGE` with the absolute path of the file
//! the user just made executable, so that is the source of truth for the
//! desktop entry. `--install` copies that file into `~/.local/bin/g-music`,
//! writes the entry pointing at the copy and writes the icons from the PNGs
//! embedded in the binary, then asks the desktop caches to refresh. Nothing
//! here opens GTK: `run()` returns before Tauri exists, and an exit code of
//! `Some(_)` means the process must not start the window at all.
//!
//! Every function takes its base paths as parameters (`home`, `appimage`), so
//! the whole filesystem behaviour is exercised in a temp dir by the tests.
//! Only `lib.rs::run()` reads `$HOME` / `$APPIMAGE` from the environment.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The audio MIME types the entry claims, so "Open with G-Music" works from a
/// file manager. Same list the rpm/deb packaging template carries.
pub const MIME: &str = "audio/mpeg;audio/x-mpeg;audio/flac;audio/x-flac;audio/ogg;audio/opus;audio/x-opus+ogg;audio/mp4;audio/x-m4a;audio/aac;audio/wav;audio/x-wav;audio/aiff;audio/x-aiff;audio/x-ms-wma;audio/x-ape;audio/x-musepack;audio/x-tta;audio/x-speex;";

/// Every PNG that exists in `src-tauri/icons/`, mapped to the hicolor size
/// directory it belongs to. Sizes with no file are skipped on purpose: this
/// never resizes an image, and Tauri's `@2x` asset is the 256 px source while
/// `icon.png` is the 512 px one.
const ICONS: &[(&str, &[u8])] = &[
    ("32x32", include_bytes!("../icons/32x32.png")),
    ("64x64", include_bytes!("../icons/64x64.png")),
    ("128x128", include_bytes!("../icons/128x128.png")),
    ("256x256", include_bytes!("../icons/128x128@2x.png")),
    ("512x512", include_bytes!("../icons/icon.png")),
];

const BIN_NAME: &str = "g-music";
const ENTRY_NAME: &str = "g-music.desktop";

/// What `--install` wrote, in the order it wrote it, so the command line can
/// print it back (S3 step 6).
#[derive(Debug)]
pub struct Installed {
    pub binary: PathBuf,
    pub desktop: PathBuf,
    pub icons: Vec<PathBuf>,
}

fn bin_dir(home: &Path) -> PathBuf {
    home.join(".local/bin")
}

fn apps_dir(home: &Path) -> PathBuf {
    home.join(".local/share/applications")
}

fn icons_root(home: &Path) -> PathBuf {
    home.join(".local/share/icons/hicolor")
}

fn installed_path(home: &Path) -> PathBuf {
    bin_dir(home).join(BIN_NAME)
}

fn entry_path(home: &Path) -> PathBuf {
    apps_dir(home).join(ENTRY_NAME)
}

fn icon_path(home: &Path, size: &str) -> PathBuf {
    icons_root(home)
        .join(size)
        .join("apps")
        .join(format!("{BIN_NAME}.png"))
}

/// `--install`: copy the AppImage, write the entry and the icons, refresh the
/// caches. Safe to run again: it overwrites the same three locations instead of
/// adding a second menu entry.
pub fn install(home: &Path, appimage: Option<&Path>) -> Result<Installed, String> {
    let Some(appimage) = appimage else {
        return Err(
            "APPIMAGE is not set: run --install from the AppImage itself. \
             The rpm/deb packages install their own desktop entry"
                .to_string(),
        );
    };

    let binary = installed_path(home);
    // `--install` run from the copy the menu now launches would copy a file
    // onto itself, and `fs::copy` truncates the destination before reading it:
    // that would wipe the AppImage. Same file means "already installed".
    if !same_file(appimage, &binary) {
        if let Some(parent) = binary.parent() {
            create_dir(parent)?;
        }
        fs::copy(appimage, &binary)
            .map_err(|e| format!("{} -> {}: {e}", appimage.display(), binary.display()))?;
    }
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", binary.display()))?;

    let desktop = entry_path(home);
    write_file(&desktop, desktop_entry(&binary).as_bytes())?;

    let mut icons = Vec::with_capacity(ICONS.len());
    for (size, bytes) in ICONS {
        let path = icon_path(home, size);
        write_file(&path, bytes)?;
        icons.push(path);
    }

    refresh_caches(home);
    Ok(Installed {
        binary,
        desktop,
        icons,
    })
}

/// `--uninstall`: remove exactly the three things `--install` owns and nothing
/// else in those directories. Missing files are not an error, so a second (or
/// first) run exits 0.
pub fn uninstall(home: &Path) -> Result<Vec<PathBuf>, String> {
    let mut owned = vec![installed_path(home), entry_path(home)];
    owned.extend(ICONS.iter().map(|(size, _)| icon_path(home, size)));

    let mut removed = Vec::new();
    for path in owned {
        match fs::remove_file(&path) {
            Ok(()) => removed.push(path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }

    if !removed.is_empty() {
        refresh_caches(home);
    }
    Ok(removed)
}

/// Resolve the command line before Tauri exists. `Some(code)` means the process
/// must exit with that code and never open a window; `None` leaves the launch
/// to the player.
///
/// `args`, `appimage` and `home` are injected (the environment is read only in
/// `lib.rs::run()`), so the decision is testable.
pub fn run(args: &[String], appimage: Option<&Path>, home: Option<&Path>) -> Option<i32> {
    let action = match args.first().map(String::as_str) {
        Some("--install") => Action::Install,
        Some("--uninstall") => Action::Uninstall,
        Some("--help" | "-h") => {
            print!("{}", help());
            return Some(0);
        }
        // Any other argument (a file from `%U`, Tauri's own) is the player's.
        _ => return None,
    };

    let Some(home) = home else {
        eprintln!("g-music: HOME is not set; cannot locate ~/.local");
        return Some(1);
    };

    match action {
        Action::Install => match install(home, appimage) {
            Ok(installed) => {
                println!("installed {}", installed.binary.display());
                println!("installed {}", installed.desktop.display());
                for icon in &installed.icons {
                    println!("installed {}", icon.display());
                }
                Some(0)
            }
            Err(message) => {
                eprintln!("g-music: {message}");
                Some(1)
            }
        },
        Action::Uninstall => match uninstall(home) {
            Ok(removed) if removed.is_empty() => {
                println!(
                    "nothing to remove: G-Music is not installed in {}",
                    home.join(".local").display()
                );
                Some(0)
            }
            Ok(removed) => {
                for path in removed {
                    println!("removed {}", path.display());
                }
                Some(0)
            }
            Err(message) => {
                eprintln!("g-music: {message}");
                Some(1)
            }
        },
    }
}

enum Action {
    Install,
    Uninstall,
}

fn help() -> String {
    format!(
        "\
G-Music {}

Usage: g-music [--install | --uninstall | --help]

  --install    copy this AppImage to ~/.local/bin/g-music, write the desktop
               entry and the icons, and refresh the desktop cache
  --uninstall  remove that copy, the desktop entry and the icons
  --help       print this help

With no flag the player starts normally.
",
        env!("CARGO_PKG_VERSION")
    )
}

/// The menu entry, built for the installed copy: `%U` lets the file manager
/// pass a file to open, and `Exec` is quoted when the path carries a space.
/// Escape one path for a desktop-entry `Exec=` value.
///
/// The spec has two rules that a plain path can break: inside a quoted
/// argument `"`, `` ` ``, `$` and `\` must be backslash-escaped, and a literal
/// `%` must be doubled everywhere or it is read as a field code (`%o` is invalid
/// and makes the whole entry unusable). A home directory with a `$` or a `%` is
/// rare but legal, and the entry has to keep working there.
fn escape_exec(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len());
    for ch in path.chars() {
        match ch {
            '%' => escaped.push_str("%%"),
            '"' => escaped.push_str("\\\""),
            '`' => escaped.push_str("\\`"),
            '$' => escaped.push_str("\\$"),
            '\\' => escaped.push_str("\\\\"),
            other => escaped.push(other),
        }
    }
    // Quote whenever it can be ambiguous; the spec allows quoting always, but
    // an unquoted simple path stays readable in the file.
    if escaped.contains([' ', '"', '`', '$', '\\']) {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

fn desktop_entry(exec: &Path) -> String {
    let exec = escape_exec(&exec.display().to_string());
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=G-Music\n\
         GenericName=Music Player\n\
         Comment=Native Linux music player with local library and Navidrome access\n\
         Exec={exec} %U\n\
         Icon=g-music\n\
         Categories=AudioVideo;Audio;Music;\n\
         Keywords=music;player;audio;library;album;playlist;\n\
         MimeType={MIME}\n\
         StartupWMClass=g-music\n\
         Terminal=false\n"
    )
}

fn same_file(source: &Path, dest: &Path) -> bool {
    match (fs::canonicalize(source), fs::canonicalize(dest)) {
        (Ok(source), Ok(dest)) => source == dest,
        _ => false,
    }
}

fn create_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        create_dir(parent)?;
    }
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Ask the desktop to notice the new entry and icons. Both tools are optional
/// (`desktop-file-utils` and `gtk-update-icon-cache`): a missing tool is a
/// `Command` error that gets ignored, because the files are already in place.
fn refresh_caches(home: &Path) {
    let _ = Command::new("update-desktop-database")
        .arg(apps_dir(home))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("gtk-update-icon-cache")
        // -q quiet, -f overwrite, -t do not require an `index.theme` in the
        // per-user hicolor directory (it usually has none).
        .args(["-q", "-f", "-t"])
        .arg(icons_root(home))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    /// A pretend AppImage: only its bytes matter, for the copy comparison.
    fn appimage(dir: &Path) -> PathBuf {
        let path = dir.join("G-Music_3.0.0_amd64.AppImage");
        std::fs::write(&path, b"#!/bin/sh\necho appimage\n").expect("fake AppImage");
        path
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn install_copies_the_appimage_with_mode_0755() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let source = appimage(tmp.path());

        install(tmp.path(), Some(&source)).expect("install");

        let installed = tmp.path().join(".local/bin/g-music");
        assert!(installed.is_file(), "--install must copy the AppImage");
        assert_eq!(
            std::fs::read(&installed).expect("installed copy"),
            std::fs::read(&source).expect("source"),
        );
        assert_eq!(mode(&installed), 0o755, "the copy has to stay executable");
    }

    #[test]
    fn install_writes_a_desktop_entry_pointing_at_the_installed_copy() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let source = appimage(tmp.path());

        // A home directory with a space: the case that needs a quoted `Exec`.
        let spaced = tmp.path().join("home with space");
        std::fs::create_dir(&spaced).expect("home");
        install(&spaced, Some(&source)).expect("install");

        let entry = read(&spaced.join(".local/share/applications/g-music.desktop"));
        let exec = format!("Exec=\"{}\" %U\n", spaced.join(".local/bin/g-music").display());
        assert!(entry.contains(&exec), "missing {exec:?} in:\n{entry}");
        assert!(entry.contains("\nIcon=g-music\n"), "icon key:\n{entry}");
        assert!(
            entry.contains("\nStartupWMClass=g-music\n"),
            "StartupWMClass:\n{entry}"
        );
        assert!(entry.contains("\nTerminal=false\n"), "Terminal:\n{entry}");
        assert!(
            entry.contains(&format!("\nMimeType={MIME}\n")),
            "audio MIME types:\n{entry}"
        );
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nType=Application\n"));
        assert_eq!(entry.matches("Exec=").count(), 1, "one Exec line:\n{entry}");

        // Without spaces the path stays bare (the `Exec=g-music %U` shape).
        let plain = tmp.path().join("plain");
        std::fs::create_dir(&plain).expect("home");
        install(&plain, Some(&source)).expect("install");
        let entry = read(&plain.join(".local/share/applications/g-music.desktop"));
        let exec = format!("Exec={} %U\n", plain.join(".local/bin/g-music").display());
        assert!(entry.contains(&exec), "missing {exec:?} in:\n{entry}");
    }

    #[test]
    fn install_writes_the_icons_embedded_in_the_binary() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let source = appimage(tmp.path());

        install(tmp.path(), Some(&source)).expect("install");

        for (size, bytes) in ICONS {
            let path = tmp
                .path()
                .join(format!(".local/share/icons/hicolor/{size}/apps/g-music.png"));
            let written = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(
                written.as_slice(),
                *bytes,
                "{size} must be the PNG embedded in the binary"
            );
        }

        // Only the sizes that exist in `src-tauri/icons/` are installed:
        // nothing is resized and no empty size directory is invented.
        let hicolor = tmp.path().join(".local/share/icons/hicolor");
        let sizes: BTreeSet<String> = std::fs::read_dir(&hicolor)
            .expect("hicolor dir")
            .map(|e| e.expect("entry"))
            .filter(|e| e.file_type().expect("file type").is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let expected: BTreeSet<String> = ["32x32", "64x64", "128x128", "256x256", "512x512"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(sizes, expected);
    }

    #[test]
    fn install_is_idempotent() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let source = appimage(tmp.path());
        let installed = tmp.path().join(".local/bin/g-music");

        install(tmp.path(), Some(&source)).expect("first install");
        let first = read(&tmp.path().join(".local/share/applications/g-music.desktop"));

        // The plausible second run: from the copy the menu now launches. The
        // copy must survive it byte for byte (a copy onto itself truncates).
        install(tmp.path(), Some(&installed)).expect("second install");
        install(tmp.path(), Some(&source)).expect("third install");

        let entries: Vec<PathBuf> = std::fs::read_dir(tmp.path().join(".local/share/applications"))
            .expect("applications dir")
            .map(|e| e.expect("entry").path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "desktop"))
            .collect();
        assert_eq!(entries.len(), 1, "one menu entry, not one per run");
        assert_eq!(
            read(&tmp.path().join(".local/share/applications/g-music.desktop")),
            first
        );
        assert_eq!(
            std::fs::read(&installed).expect("installed copy"),
            std::fs::read(&source).expect("source"),
            "a reinstall must not truncate the installed copy"
        );
        assert_eq!(mode(&installed), 0o755);
        for (size, _) in ICONS {
            let path = tmp
                .path()
                .join(format!(".local/share/icons/hicolor/{size}/apps/g-music.png"));
            assert!(path.is_file(), "{} must still exist", path.display());
        }
    }

    #[test]
    fn install_refuses_without_appimage() {
        let tmp = tempfile::tempdir().expect("temp dir");

        let error = install(tmp.path(), None).expect_err("install must need APPIMAGE");
        assert!(
            error.contains("APPIMAGE"),
            "the message must name APPIMAGE: {error}"
        );

        // Nothing is written when the runtime did not tell us what to copy.
        assert!(!tmp.path().join(".local/bin/g-music").exists());
        assert!(!tmp.path().join(".local/share/applications/g-music.desktop").exists());
        assert!(!tmp.path().join(".local/share/icons/hicolor").exists());

        // And the command line turns that into a failing exit code.
        assert_eq!(
            run(&["--install".to_string()], None, Some(tmp.path())),
            Some(1)
        );
    }

    #[test]
    fn the_exec_escapes_the_characters_the_spec_reserves() {
        // `$` and a backtick are special inside a quoted argument, and a `%`
        // is a field code everywhere in `Exec=`: a home directory like
        // `/home/a$b%c` used to produce an entry `desktop-file-validate`
        // rejects ("reserved character '$'", "invalid field code '%o'").
        assert_eq!(escape_exec("/home/plain/bin"), "/home/plain/bin");
        assert_eq!(escape_exec("/home/with space/bin"), "\"/home/with space/bin\"");
        assert_eq!(escape_exec("/home/a$b/bin"), "\"/home/a\\$b/bin\"");
        assert_eq!(escape_exec("/home/a%b/bin"), "/home/a%%b/bin");
        assert_eq!(escape_exec("/home/a`b/bin"), "\"/home/a\\`b/bin\"");
        // Already-escaped separators survive, and nothing else is touched.
        assert_eq!(escape_exec("/home/ñandú/bin"), "/home/ñandú/bin");
    }

    #[test]
    fn install_quotes_an_exec_with_spaces_and_non_ascii() {
        // The verifier's own probe: spaces and non-ASCII must keep a valid,
        // launchable Exec.
        let tmp = tempfile::tempdir().expect("temp dir");
        let source = appimage(tmp.path());
        let home = tmp.path().join("home de Música");
        std::fs::create_dir(&home).expect("home");
        install(&home, Some(&source)).expect("install");
        let entry = read(&home.join(".local/share/applications/g-music.desktop"));
        assert!(entry.contains(&format!(
            "Exec=\"{}\" %U\n",
            home.join(".local/bin/g-music").display()
        )));
        // `%U` stays the only field code in the line (`%%` would be a literal).
        let exec_line = entry.lines().find(|l| l.starts_with("Exec=")).expect("Exec");
        assert_eq!(exec_line.matches('%').count(), 1);
    }

    #[test]
    fn run_without_home_exits_one() {
        // `--install`/`--uninstall` both need a home; `--help` does not.
        assert_eq!(run(&["--install".to_string()], None, None), Some(1));
        assert_eq!(run(&["--uninstall".to_string()], None, None), Some(1));
        assert_eq!(run(&["--help".to_string()], None, None), Some(0));
    }

    #[test]
    fn install_with_a_missing_appimage_writes_nothing() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let missing = tmp.path().join("gone.AppImage");
        assert_eq!(
            run(&["--install".to_string()], Some(&missing), Some(tmp.path())),
            Some(1)
        );
        assert!(!tmp.path().join(".local/share/applications/g-music.desktop").exists());
        assert!(!tmp.path().join(".local/share/icons/hicolor").exists());
        assert!(!tmp.path().join(".local/bin/g-music").exists());
    }

    #[test]
    fn a_normal_launch_is_left_alone() {
        // No argument (or a file from `%U`) belongs to the player, so `run`
        // must return `None` and let Tauri start the window.
        assert_eq!(run(&[], None, None), None);
        assert_eq!(
            run(&["/home/someone/song.flac".to_string()], None, None),
            None
        );
    }

    #[test]
    fn uninstall_removes_the_copy_the_entry_and_the_icons_only() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let source = appimage(tmp.path());
        let home = tmp.path();

        install(home, Some(&source)).expect("install");
        // Neighbours in the same three directories: `--uninstall` owns three
        // names, never the directories.
        let unrelated = [
            home.join(".local/bin/other-tool"),
            home.join(".local/share/applications/other.desktop"),
            home.join(".local/share/icons/hicolor/32x32/apps/other.png"),
        ];
        for path in &unrelated {
            std::fs::write(path, b"keep me").expect("unrelated file");
        }

        let removed = uninstall(home).expect("uninstall");

        assert!(!removed.is_empty());
        assert!(!home.join(".local/bin/g-music").exists());
        assert!(!home.join(".local/share/applications/g-music.desktop").exists());
        for (size, _) in ICONS {
            let icon = home.join(format!(
                ".local/share/icons/hicolor/{size}/apps/g-music.png"
            ));
            assert!(!icon.exists(), "{} must be removed", icon.display());
        }
        for path in &unrelated {
            assert_eq!(
                std::fs::read(path).expect("unrelated file"),
                b"keep me",
                "{} must survive --uninstall",
                path.display()
            );
        }
    }

    #[test]
    fn uninstall_succeeds_when_nothing_is_installed() {
        let tmp = tempfile::tempdir().expect("temp dir");

        let removed = uninstall(tmp.path()).expect("uninstall must not fail");
        assert!(removed.is_empty(), "nothing was there to remove");

        // Same through the command line, and without APPIMAGE: uninstalling
        // from a leftover copy must keep working.
        assert_eq!(
            run(&["--uninstall".to_string()], None, Some(tmp.path())),
            Some(0)
        );
    }
}
