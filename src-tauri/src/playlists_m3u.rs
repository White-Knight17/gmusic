//! M3U/M3U8 playlist files: the portable copy of a device playlist.
//!
//! The written shape is the one MusicBee reads: `#EXTM3U` on the first line
//! and, for every track, `#EXTINF:<seconds>,<Artist - Title>` followed by the
//! **absolute** path of the file on its own line (a playlist travels between
//! machines, so a relative path on export only works by accident). Reading is
//! the tolerant side: comments and blank lines are skipped, a relative entry is
//! resolved against the playlist file's own directory, the text after the
//! `#EXTINF` comma is free, and an entry whose file is gone is dropped rather
//! than stored as a broken row.
//!
//! This module is pure: it never reads or writes `playlists.json` and never
//! touches the music files. The command layer owns the file on disk.

use crate::playlists_local::{LocalPlaylist, LocalTrackRef, PlaylistMode};
use std::path::{Component, Path, PathBuf};

/// One entry parsed out of an M3U/M3U8 file.
#[derive(Debug, Clone, PartialEq)]
pub struct M3uEntry {
    /// Absolute path of the audio file.
    pub path: String,
    /// Length in whole seconds, when the file stated one. `#EXTINF:-1` is how
    /// an unknown length is written, so it lands here as `None`.
    pub duration: Option<i64>,
    /// Free text after the `#EXTINF` comma, when there was one.
    pub title: Option<String>,
}

const HEADER: &str = "#EXTM3U";

/// The refusals that come before any byte is written: a `Server` playlist holds
/// song ids, not files, and an entry without an absolute path has no file on
/// this device to point at.
pub fn check_exportable(playlist: &LocalPlaylist) -> Result<(), String> {
    if playlist.mode != PlaylistMode::Local {
        return Err("only a local playlist can be exported to M3U8".to_string());
    }
    if let Some(track) = playlist
        .tracks
        .iter()
        .find(|track| !Path::new(&track.id).is_absolute())
    {
        return Err(format!(
            "“{}” has no file path on this device, so nothing was written",
            track.title
        ));
    }
    Ok(())
}

/// Render a playlist as an M3U8 document.
///
/// `LocalTrackRef::id` is the file path for a `Local`-mode playlist; the caller
/// is the one that refuses a playlist whose entries carry no path.
pub fn format_m3u8(tracks: &[LocalTrackRef]) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for track in tracks {
        // `-1` is the conventional "length unknown"; a zero duration is the
        // only way a stored ref says it does not know.
        let seconds = if track.duration == 0 {
            -1
        } else {
            i64::from(track.duration)
        };
        let label = match track.artist.as_deref().map(str::trim) {
            Some(artist) if !artist.is_empty() => format!("{artist} - {}", track.title),
            _ => track.title.clone(),
        };
        out.push_str(&format!("#EXTINF:{seconds},{label}\n{}\n", track.id));
    }
    out
}

/// Parse an M3U/M3U8 document into entries, resolving relative paths against
/// `base_dir` (the playlist file's directory). Existence is not checked here.
pub fn parse_m3u8(text: &str, base_dir: &Path) -> Vec<M3uEntry> {
    // A file written by another app may carry a BOM; it is not a path.
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries = Vec::new();
    // An `#EXTINF` describes the next path line, so it waits here.
    let mut pending: Option<(Option<i64>, Option<String>)> = None;
    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            if let Some(rest) = line.strip_prefix("#EXTINF:") {
                pending = Some(parse_extinf(rest));
            }
            continue;
        }
        let (duration, title) = pending.take().unwrap_or((None, None));
        entries.push(M3uEntry {
            path: resolve_entry(line, base_dir),
            duration,
            title,
        });
    }
    entries
}

/// `#EXTINF` payload: `[seconds],<free text>`. Anything unparseable is "unknown",
/// and the text keeps every comma it has (a title may contain them).
pub fn parse_extinf(rest: &str) -> (Option<i64>, Option<String>) {
    let (head, tail) = rest.split_once(',').unwrap_or((rest, ""));
    let duration = head.trim().parse::<i64>().ok().filter(|secs| *secs >= 0);
    let title = tail.trim();
    let title = if title.is_empty() {
        None
    } else {
        Some(title.to_owned())
    };
    (duration, title)
}

/// Absolute entry as written, or relative joined to the playlist's directory.
fn resolve_entry(entry: &str, base_dir: &Path) -> String {
    let candidate = Path::new(entry);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base_dir.join(candidate)
    };
    normalize(&joined).to_string_lossy().into_owned()
}

/// Lexical `.`/`..` removal: the path has to be storeable before it is checked
/// against the disk, and a stored `../` would depend on where the app runs.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !out.has_root() {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Split parsed entries into the files that are on disk and the count of those
/// that are not: an import drops the missing ones instead of storing paths that
/// the library cannot play.
pub fn keep_existing(entries: Vec<M3uEntry>) -> (Vec<M3uEntry>, usize) {
    let mut kept = Vec::new();
    let mut dropped = 0;
    for entry in entries {
        if Path::new(&entry.path).try_exists().unwrap_or(false) {
            kept.push(entry);
        } else {
            dropped += 1;
        }
    }
    (kept, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, title: &str, artist: Option<&str>, duration: u32) -> LocalTrackRef {
        LocalTrackRef {
            id: path.to_owned(),
            title: title.to_owned(),
            artist: artist.map(str::to_owned),
            duration,
        }
    }

    #[test]
    fn a_server_playlist_is_refused_before_anything_is_written() {
        let playlist = LocalPlaylist {
            id: "p1".into(),
            name: "From the server".into(),
            mode: PlaylistMode::Server,
            tracks: vec![track("5inK-song-id", "Song", Some("Artist"), 200)],
        };
        assert!(check_exportable(&playlist).is_err());
    }

    #[test]
    fn a_local_playlist_needs_an_absolute_path_per_track() {
        let broken = LocalPlaylist {
            id: "p2".into(),
            name: "Relative".into(),
            mode: PlaylistMode::Local,
            tracks: vec![track("music/a.mp3", "Song", None, 200)],
        };
        assert!(check_exportable(&broken).is_err());

        let fine = LocalPlaylist {
            id: "p3".into(),
            name: "Local".into(),
            mode: PlaylistMode::Local,
            tracks: vec![track("/music/a.mp3", "Song", None, 200)],
        };
        assert!(check_exportable(&fine).is_ok());
    }

    #[test]
    fn export_of_an_empty_playlist_is_the_header_only() {
        assert_eq!(format_m3u8(&[]), "#EXTM3U\n");
    }

    #[test]
    fn export_writes_duration_artist_title_then_the_absolute_path() {
        let tracks = vec![track("/music/a.mp3", "Song", Some("Artist"), 215)];
        assert_eq!(
            format_m3u8(&tracks),
            "#EXTM3U\n#EXTINF:215,Artist - Song\n/music/a.mp3\n"
        );
    }

    #[test]
    fn export_marks_an_unknown_duration_and_a_missing_artist() {
        let tracks = vec![track("/music/b.flac", "Untitled", None, 0)];
        assert_eq!(
            format_m3u8(&tracks),
            "#EXTM3U\n#EXTINF:-1,Untitled\n/music/b.flac\n"
        );
    }

    #[test]
    fn import_skips_the_header_comments_and_blank_lines() {
        let text = "#EXTM3U\n# a comment\n\n/music/a.mp3\n\n#EXTINF:30,X\n/music/b.mp3\n";
        let entries = parse_m3u8(text, Path::new("/music"));

        assert_eq!(
            entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            vec!["/music/a.mp3", "/music/b.mp3"]
        );
        assert_eq!(entries[0].duration, None);
        assert_eq!(entries[0].title, None);
        assert_eq!(entries[1].duration, Some(30));
        assert_eq!(entries[1].title.as_deref(), Some("X"));
    }

    #[test]
    fn import_resolves_a_relative_entry_against_the_playlist_directory() {
        let entries = parse_m3u8("sub/a.mp3\n", Path::new("/music"));
        assert_eq!(entries[0].path, "/music/sub/a.mp3");

        // `..` is resolved lexically: the entry has to be storeable before any
        // stat happens.
        let entries = parse_m3u8("../other/a.mp3\n", Path::new("/music/rock"));
        assert_eq!(entries[0].path, "/music/other/a.mp3");
    }

    #[test]
    fn import_reads_the_extinf_text_tolerantly() {
        let entries = parse_m3u8(
            "#EXTINF:123,Artist - Song, part 2\n/music/a.mp3\n",
            Path::new("/music"),
        );
        assert_eq!(entries[0].duration, Some(123));
        assert_eq!(entries[0].title.as_deref(), Some("Artist - Song, part 2"));

        // no duration, still a display text
        let entries = parse_m3u8("#EXTINF:no,Just a name\n/music/a.mp3\n", Path::new("/music"));
        assert_eq!(entries[0].duration, None);
        assert_eq!(entries[0].title.as_deref(), Some("Just a name"));

        // `-1` is how an unknown length is written: not a duration
        let entries = parse_m3u8("#EXTINF:-1,Unknown\n/music/a.mp3\n", Path::new("/music"));
        assert_eq!(entries[0].duration, None);
        assert_eq!(entries[0].title.as_deref(), Some("Unknown"));
    }

    #[test]
    fn import_drops_entries_whose_file_is_not_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let present = dir.path().join("here.mp3");
        std::fs::write(&present, b"x").unwrap();

        let text = format!(
            "{}\n{}\n",
            present.display(),
            dir.path().join("gone.mp3").display()
        );
        let (kept, dropped) = keep_existing(parse_m3u8(&text, dir.path()));

        assert_eq!(dropped, 1);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].path, present.to_string_lossy());
    }

    #[test]
    fn round_trip_of_a_written_file_keeps_paths_durations_and_names() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mp3");
        let b = dir.path().join("b flac.flac");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"y").unwrap();

        let tracks = vec![
            track(&a.to_string_lossy(), "Song A", Some("Artist"), 215),
            track(&b.to_string_lossy(), "Song B", None, 0),
        ];
        let file = dir.path().join("list.m3u8");
        std::fs::write(&file, format_m3u8(&tracks)).unwrap();

        let text = std::fs::read_to_string(&file).unwrap();
        let (kept, dropped) = keep_existing(parse_m3u8(&text, dir.path()));

        assert_eq!(dropped, 0);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].path, a.to_string_lossy());
        assert_eq!(kept[0].duration, Some(215));
        assert_eq!(kept[0].title.as_deref(), Some("Artist - Song A"));
        assert_eq!(kept[1].path, b.to_string_lossy());
        assert_eq!(kept[1].duration, None);
    }
}
