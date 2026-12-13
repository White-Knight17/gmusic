//! Lyrics for local tracks and the optional online provider.
//!
//! Contract (matches how MusicBee behaves):
//! - a `.lrc` sidecar next to the track wins, and keeps its timestamps so the
//!   UI can highlight the current line;
//! - otherwise the tag's lyrics are used as plain text;
//! - online search is **user initiated**, cached in the app cache directory
//!   and never written into the audio file or its tags. Saving a `.lrc` writes
//!   a **new sidecar file**, nothing else.

use lofty::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Lyrics {
    /// Full text. For synced lyrics this still carries `[mm:ss.xx]` marks.
    pub text: String,
    /// True when `text` has timestamps the UI can follow.
    pub synced: bool,
    /// `file` | `tag` | `online`
    pub source: String,
}

impl Lyrics {
    fn new(text: String, synced: bool, source: &str) -> Option<Self> {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return None;
        }
        Some(Self {
            text,
            synced,
            source: source.to_owned(),
        })
    }
}

/// True when the text carries at least one `[mm:ss]` / `[mm:ss.xx]` mark.
pub fn is_synced(text: &str) -> bool {
    text.lines().any(|line| timestamp_ms(line.trim_start()).is_some())
}

/// Milliseconds of a leading `[mm:ss.xx]` mark, if the line starts with one.
pub fn timestamp_ms(line: &str) -> Option<u64> {
    let rest = line.strip_prefix('[')?;
    let end = rest.find(']')?;
    let stamp = &rest[..end];
    let (minutes, seconds) = stamp.split_once(':')?;
    let minutes: u64 = minutes.parse().ok()?;
    let (secs, millis) = match seconds.split_once('.') {
        Some((s, frac)) => {
            let secs: u64 = s.parse().ok()?;
            let frac = format!("{:0<3}", frac);
            let millis: u64 = frac[..3].parse().ok()?;
            (secs, millis)
        }
        None => (seconds.parse().ok()?, 0),
    };
    Some(minutes * 60_000 + secs * 1_000 + millis)
}

/// Lyrics stored next to (or inside) a local track.
pub fn local(path: &Path) -> Option<Lyrics> {
    let lrc = path.with_extension("lrc");
    if let Ok(text) = std::fs::read_to_string(&lrc) {
        let synced = is_synced(&text);
        if let Some(lyrics) = Lyrics::new(strip_metadata(&text), synced, "file") {
            return Some(lyrics);
        }
    }
    let file = lofty::read_from_path(path).ok()?;
    let tag = file.primary_tag().or_else(|| file.first_tag())?;
    let text = tag.get_string(&lofty::tag::ItemKey::Lyrics)?;
    Lyrics::new(text.to_owned(), false, "tag")
}

/// Drop `[ar: …]` style metadata lines but keep the timed ones.
fn strip_metadata(text: &str) -> String {
    text.lines()
        .filter(|line| {
            let rest = line.trim_start();
            match rest.strip_prefix('[').and_then(|r| r.find(']').map(|i| &r[..i])) {
                Some(inside) => inside
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false),
                None => true,
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Write `<stem>.lrc` next to the track. Refuses empty text and refuses to
/// touch the audio file itself.
pub fn save_sidecar(path: &Path, text: &str) -> Result<PathBuf, String> {
    if text.trim().is_empty() {
        return Err("no lyrics to save".into());
    }
    if !path.is_file() {
        return Err("track not found".into());
    }
    let target = path.with_extension("lrc");
    std::fs::write(&target, text.trim_end()).map_err(|e| e.to_string())?;
    Ok(target)
}

fn cache_key(artist: &str, title: &str, album: &str, duration: u64) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let seed = format!(
        "{}|{}|{}|{duration}",
        artist.trim().to_lowercase(),
        title.trim().to_lowercase(),
        album.trim().to_lowercase()
    );
    for byte in seed.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn cache_file(dir: &Path, key: &str) -> Option<PathBuf> {
    for ext in ["lrc", "txt"] {
        let candidate = dir.join(format!("{key}.{ext}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Cached online lyrics for this track, without touching the network.
pub fn cached(dir: &Path, artist: &str, title: &str, album: &str, duration: u64) -> Option<Lyrics> {
    let path = cache_file(dir, &cache_key(artist, title, album, duration))?;
    let synced = path.extension().and_then(|e| e.to_str()) == Some("lrc");
    let text = std::fs::read_to_string(path).ok()?;
    Lyrics::new(text, synced, "online")
}

/// Look the track up on LRCLIB (free, no API key). Results are cached.
pub async fn fetch_online(
    dir: &Path,
    artist: &str,
    title: &str,
    album: &str,
    duration: u64,
) -> Result<Option<Lyrics>, String> {
    if let Some(lyrics) = cached(dir, artist, title, album, duration) {
        return Ok(Some(lyrics));
    }
    if artist.trim().is_empty() || title.trim().is_empty() {
        return Ok(None);
    }

    let client = reqwest::Client::builder()
        .user_agent("G-Music/1.0 (local music player)")
        .build()
        .map_err(|e| e.to_string())?;

    let mut url = reqwest::Url::parse("https://lrclib.net/api/get").map_err(|e| e.to_string())?;
    url.query_pairs_mut()
        .append_pair("artist_name", artist.trim())
        .append_pair("track_name", title.trim());
    if !album.trim().is_empty() {
        url.query_pairs_mut().append_pair("album_name", album.trim());
    }
    if duration > 0 {
        url.query_pairs_mut().append_pair("duration", &duration.to_string());
    }

    let response = client.get(url).send().await.map_err(|e| e.to_string())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("LRCLIB HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;

    let synced_text = json["syncedLyrics"]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty() && is_synced(t));
    let (text, synced) = match synced_text {
        Some(text) => (text.to_owned(), true),
        None => match json["plainLyrics"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
            Some(text) => (text.to_owned(), false),
            None => return Ok(None),
        },
    };

    let key = cache_key(artist, title, album, duration);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let ext = if synced { "lrc" } else { "txt" };
    std::fs::write(dir.join(format!("{key}.{ext}")), &text).map_err(|e| e.to_string())?;

    Ok(Lyrics::new(text, synced, "online"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_parses_timestamps() {
        let text = "[ar:Some Artist]\n[00:12.50]First line\n[01:02.25]Second line";
        assert!(is_synced(text));
        assert_eq!(timestamp_ms("[00:12.50]First line"), Some(12_500));
        assert_eq!(timestamp_ms("[01:02.25]Second line"), Some(62_250));
        assert_eq!(timestamp_ms("[00:05]No fraction"), Some(5_000));
        assert_eq!(timestamp_ms("plain line"), None);

        let stripped = strip_metadata(text);
        assert!(!stripped.contains("[ar:"));
        assert!(stripped.contains("[00:12.50]First line"));
    }

    #[test]
    fn plain_text_is_not_synced() {
        assert!(!is_synced("just words\nno times"));
    }

    #[test]
    fn reads_the_lrc_sidecar_before_the_tag() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("song.flac");
        std::fs::write(&audio, b"not really audio").unwrap();
        assert!(local(&audio).is_none());

        std::fs::write(dir.path().join("song.lrc"), "[ti:Song]\n[00:01.00]Hello\n").unwrap();
        let lyrics = local(&audio).unwrap();
        assert_eq!(lyrics.source, "file");
        assert!(lyrics.synced);
        assert!(lyrics.text.contains("[00:01.00]Hello"));
        assert!(!lyrics.text.contains("[ti:"));
    }

    #[test]
    fn falls_back_to_the_tagged_lyrics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();
        assert!(local(&path).is_none());

        let mut file = lofty::read_from_path(&path).unwrap();
        if file.primary_tag().is_none() && file.first_tag().is_none() {
            file.insert_tag(lofty::tag::Tag::new(lofty::tag::TagType::Id3v2));
        }
        let tag = if file.primary_tag_mut().is_some() {
            file.primary_tag_mut().unwrap()
        } else {
            file.first_tag_mut().unwrap()
        };
        assert!(tag.insert_text(ItemKey::Lyrics, "Tagged lyric".to_string()));
        file.save_to_path(&path, lofty::config::WriteOptions::default())
            .unwrap();

        let lyrics = local(&path).unwrap();
        assert_eq!(lyrics.text, "Tagged lyric");
        assert_eq!(lyrics.source, "tag");
        assert!(!lyrics.synced);
    }

    #[test]
    fn saves_a_sidecar_and_never_touches_the_track() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("song.flac");
        std::fs::write(&audio, b"original bytes").unwrap();

        let written = save_sidecar(&audio, "[00:01.00]Hello").unwrap();
        assert_eq!(written, dir.path().join("song.lrc"));
        assert_eq!(std::fs::read(&audio).unwrap(), b"original bytes");
        assert!(save_sidecar(&audio, "   ").is_err());
        assert!(save_sidecar(&dir.path().join("missing.flac"), "x").is_err());
    }

    #[test]
    fn cache_key_is_stable_and_track_specific() {
        let a = cache_key("Artist", "Title", "Album", 200);
        assert_eq!(a, cache_key(" Artist ", " Title ", " Album ", 200));
        assert_ne!(a, cache_key("Artist", "Title", "Album", 201));
        assert_ne!(a, cache_key("Artist", "Other", "Album", 200));
    }
}
