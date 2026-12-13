//! Optional SoundCloud search (opt-in).
//!
//! SoundCloud has no public search API for third parties: the user has to
//! register their own app and paste its `client_id`. That id is stored app-side
//! with 0600 permissions, sent only to SoundCloud, and never leaves the machine
//! anywhere else.
//!
//! Limits we honour (and the UI shows):
//! - without an authenticated session some tracks are **short previews**; those
//!   are flagged, never silently played as if they were full tracks;
//! - a track SoundCloud only serves over **HLS** plays in full through the
//!   player's ffmpeg fallback (`player::decode::is_hls`) — it is not a preview;
//! - nothing is downloaded or cached: audio streams straight into the player.

use serde::{Deserialize, Serialize};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const API: &str = "https://api-v2.soundcloud.com";
const USER_AGENT: &str = "G-Music/1.0 (local music player)";

/// One search result, trimmed to what the UI needs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SoundTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_secs: u64,
    pub artwork: String,
    pub permalink: String,
    /// True when only a preview can be streamed without a user session.
    pub preview: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct ConfigFile {
    #[serde(default)]
    client_id: String,
}

/// Stored client id (empty when the user never configured it).
pub fn load_client_id(path: &Path) -> String {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<ConfigFile>(&text).ok())
        .map(|config| config.client_id)
        .unwrap_or_default()
}

/// Save (or clear, with an empty value) the client id.
pub fn save_client_id(path: &Path, client_id: &str) -> Result<(), String> {
    let id = client_id.trim();
    if id.is_empty() {
        // Clearing is allowed: remove the file so no secret lingers.
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(&ConfigFile {
        client_id: id.to_owned(),
    })
    .map_err(|e| e.to_string())?;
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

fn is_preview(track: &serde_json::Value) -> bool {
    // `streamable=false` or a snipped policy means the public stream is cut.
    if track["streamable"].as_bool() == Some(false) {
        return true;
    }
    matches!(
        track["policy"].as_str().unwrap_or_default(),
        "SNIP" | "BLOCK"
    ) || track["access"].as_str().unwrap_or_default() == "preview"
}

/// Parse `/search/tracks` into usable rows: no id/url, no entry.
pub fn parse_search(body: &str) -> Vec<SoundTrack> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(items) = json["collection"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = item["id"].as_u64()?;
            let title = item["title"].as_str()?.trim();
            if title.is_empty() {
                return None;
            }
            Some(SoundTrack {
                id: id.to_string(),
                title: title.to_owned(),
                artist: item["user"]["username"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                duration_secs: item["duration"].as_u64().unwrap_or(0) / 1000,
                artwork: item["artwork_url"].as_str().unwrap_or_default().to_owned(),
                permalink: item["permalink_url"].as_str().unwrap_or_default().to_owned(),
                preview: is_preview(item),
            })
        })
        .collect()
}

/// The protocol a picked transcoding uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Plain HTTP: rodio decodes it live (the light path).
    Progressive,
    /// An HLS playlist: rodio has no HLS demuxer, so the player decodes it
    /// through the ffmpeg fallback (the same one wma/ape/tta use).
    Hls,
}

impl Protocol {
    /// Wire name; also what the frontend receives.
    pub fn name(self) -> &'static str {
        match self {
            Self::Progressive => "progressive",
            Self::Hls => "hls",
        }
    }
}

/// One transcoding chosen from a track's `/media` body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcoding {
    /// How the media is served.
    pub protocol: Protocol,
    /// The transcoding URL; resolving it yields the media URL (`{"url": …}`).
    pub url: String,
    /// True only when SoundCloud hands out the snipped excerpt instead of the
    /// whole track. A full track served over HLS is **not** a preview.
    pub preview: bool,
}

/// The stream the player should open.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SoundStream {
    pub url: String,
    /// `progressive` or `hls` (`hls` plays through the ffmpeg fallback).
    pub protocol: String,
    /// True only for a real snipped preview, so the row can say so.
    pub preview: bool,
}

/// Choose the transcoding to play: `progressive` first (the light path), `hls`
/// second (decoded through the ffmpeg fallback). `None` means there is nothing
/// to play at all.
///
/// The protocol only describes **how** the bytes arrive: a track with
/// `policy: SNIP` is the excerpt whichever protocol serves it, and a track that
/// only offers `hls` is still the whole song. That is what `preview` reports.
pub fn pick_transcoding(body: &str) -> Option<Transcoding> {
    let json: serde_json::Value = serde_json::from_str(body).ok()?;
    let list = json["media"]["transcodings"].as_array()?;
    let (protocol, url) = match pick_of(list, "progressive") {
        Some(url) => (Protocol::Progressive, url),
        None => (Protocol::Hls, pick_of(list, "hls")?),
    };
    Some(Transcoding {
        protocol,
        url,
        preview: is_preview(&json),
    })
}

/// The URL of the first usable transcoding for `protocol`: a non-legacy one
/// when the API offers it, otherwise the legacy fallback (which is all a
/// snipped track gets).
fn pick_of(list: &[serde_json::Value], protocol: &str) -> Option<String> {
    let usable = |item: &&serde_json::Value| {
        item["format"]["protocol"].as_str() == Some(protocol)
            && item["is_legacy_transcoding"].as_bool() != Some(true)
    };
    list.iter()
        .find(usable)
        .or_else(|| {
            list.iter().find(|item| {
                item["format"]["protocol"].as_str() == Some(protocol)
            })
        })
        .and_then(|item| item["url"].as_str())
        .map(str::to_owned)
}

/// Final stream URL inside a transcoding response.
pub fn parse_stream_url(body: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(body).ok()?;
    json["url"].as_str().map(str::to_owned)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())
}

fn require_id(client_id: &str) -> Result<&str, String> {
    let id = client_id.trim();
    if id.is_empty() {
        return Err("SoundCloud is not configured: paste your client_id in Preferences → Internet.".into());
    }
    Ok(id)
}

/// Search tracks. `client_id` must be the user's own app id.
pub async fn search(client_id: &str, query: &str, limit: u32) -> Result<Vec<SoundTrack>, String> {
    let id = require_id(client_id)?;
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let mut url = reqwest::Url::parse(&format!("{API}/search/tracks")).map_err(|e| e.to_string())?;
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("client_id", id)
        .append_pair("limit", &limit.clamp(1, 50).to_string())
        .append_pair("linked_partitioning", "0");
    let response = client()?.get(url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("SoundCloud HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    Ok(parse_search(&body))
}

/// Resolve the stream URL for one track, with the path it must play through.
pub async fn stream(client_id: &str, track_id: &str) -> Result<SoundStream, String> {
    let id = require_id(client_id)?;
    let track_id = track_id.trim();
    if track_id.is_empty() || !track_id.chars().all(|c| c.is_ascii_digit()) {
        return Err("invalid track id".into());
    }
    let http = client()?;
    let track_url = format!("{API}/tracks/{track_id}?client_id={id}");
    let track = http.get(track_url).send().await.map_err(|e| e.to_string())?;
    if !track.status().is_success() {
        return Err(format!("SoundCloud HTTP {}", track.status()));
    }
    let body = track.text().await.map_err(|e| e.to_string())?;
    let chosen = pick_transcoding(&body)
        .ok_or_else(|| "SoundCloud offered no playable stream for this track".to_string())?;

    let mut url = reqwest::Url::parse(&chosen.url).map_err(|e| e.to_string())?;
    url.query_pairs_mut().append_pair("client_id", id);
    let response = http.get(url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("SoundCloud HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    let url =
        parse_stream_url(&body).ok_or_else(|| "SoundCloud returned no stream URL".to_string())?;
    Ok(SoundStream {
        url,
        protocol: chosen.protocol.name().to_owned(),
        preview: chosen.preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = r#"{"collection":[
      {"id":101,"title":"Full Track","duration":215000,"streamable":true,
       "policy":"ALLOW","user":{"username":" Artist One "},
       "artwork_url":"https://i/1.jpg","permalink_url":"https://soundcloud.com/a/1"},
      {"id":102,"title":"Snippet","duration":30000,"streamable":true,"policy":"SNIP",
       "user":{"username":"Artist Two"}},
      {"id":103,"title":"Blocked","streamable":false,"user":{"username":"Artist Three"}},
      {"title":"No id"}
    ]}"#;

    #[test]
    fn parses_search_and_flags_previews() {
        let tracks = parse_search(SEARCH);
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0].id, "101");
        assert_eq!(tracks[0].artist, "Artist One");
        assert_eq!(tracks[0].duration_secs, 215);
        assert!(!tracks[0].preview);
        assert!(tracks[1].preview, "snipped policy must be marked");
        assert!(tracks[2].preview, "unstreamable tracks must be marked");
    }

    /// A full track offering both protocols (the everyday SoundCloud shape).
    const FULL_BOTH: &str = r#"{"id":101,"title":"Full","duration":215000,
      "policy":"ALLOW","streamable":true,"media":{"transcodings":[
      {"url":"https://api-v2/media/101/hash/stream/hls","preset":"hls_mp3_128k",
       "format":{"protocol":"hls","mime_type":"audio/mpeg"},"quality":"sq"},
      {"url":"https://api-v2/media/101/hash/stream/progressive","preset":"mp3_0_0",
       "format":{"protocol":"progressive","mime_type":"audio/mpeg"},"quality":"sq"}
    ]}}"#;

    /// A full track served **only** over HLS (the case that was refused).
    const FULL_HLS_ONLY: &str = r#"{"id":102,"title":"Hls only","duration":248000,
      "policy":"ALLOW","streamable":true,"media":{"transcodings":[
      {"url":"https://api-v2/media/102/hash/stream/hls","preset":"hls_aac_160k",
       "format":{"protocol":"hls","mime_type":"audio/mp4"},"quality":"hq"}
    ]}}"#;

    /// A snipped track: the only transcoding is the legacy 30 s excerpt.
    const SNIPPED: &str = r#"{"id":103,"title":"Snippet","duration":30000,
      "policy":"SNIP","streamable":true,"media":{"transcodings":[
      {"url":"https://api-v2/media/103/hash/stream/progressive","preset":"mp3_0_1",
       "format":{"protocol":"progressive","mime_type":"audio/mpeg"},"quality":"sq",
       "is_legacy_transcoding":true}
    ]}}"#;

    #[test]
    fn bad_payloads_degrade_to_empty() {
        assert!(parse_search("nope").is_empty());
        assert!(parse_search("{}").is_empty());
        assert!(pick_transcoding("{}").is_none());
        assert!(parse_stream_url("{}").is_none());
    }

    #[test]
    fn a_body_with_both_protocols_keeps_the_progressive_path() {
        let picked = pick_transcoding(FULL_BOTH).expect("a transcoding");
        assert_eq!(picked.protocol, Protocol::Progressive);
        assert_eq!(picked.url, "https://api-v2/media/101/hash/stream/progressive");
        assert!(!picked.preview);
    }

    #[test]
    fn an_hls_only_full_track_is_not_a_preview() {
        let picked = pick_transcoding(FULL_HLS_ONLY).expect("a transcoding");
        assert_eq!(picked.protocol, Protocol::Hls);
        assert_eq!(picked.url, "https://api-v2/media/102/hash/stream/hls");
        assert!(
            !picked.preview,
            "a full track served over HLS must never be reported as a preview"
        );
    }

    #[test]
    fn a_snipped_track_is_reported_as_the_preview() {
        let picked = pick_transcoding(SNIPPED).expect("the snippet");
        assert!(picked.preview, "a SNIP policy is the real preview case");
        assert_eq!(picked.protocol, Protocol::Progressive);
        assert_eq!(picked.url, "https://api-v2/media/103/hash/stream/progressive");
    }

    #[test]
    fn an_empty_transcoding_list_offers_nothing() {
        assert!(pick_transcoding(r#"{"media":{"transcodings":[]}}"#).is_none());
        assert!(pick_transcoding(r#"{"media":{}}"#).is_none());
    }

    #[test]
    fn protocols_are_named_for_the_frontend() {
        assert_eq!(Protocol::Progressive.name(), "progressive");
        assert_eq!(Protocol::Hls.name(), "hls");
    }

    #[test]
    fn the_chosen_transcoding_url_still_resolves_to_a_media_url() {
        // The transcoding URL answers `{"url": …}`: same parse as before.
        assert_eq!(
            parse_stream_url(r#"{"url":"https://cdn/stream.mp3"}"#),
            Some("https://cdn/stream.mp3".to_owned())
        );
        assert_eq!(
            pick_transcoding(FULL_HLS_ONLY).map(|_chosen| parse_stream_url(
                r#"{"url":"https://cf-media/101/hash/playlist.m3u8?Policy=x"}"#
            )),
            Some(Some("https://cf-media/101/hash/playlist.m3u8?Policy=x".to_owned()))
        );
    }

    #[test]
    fn client_id_is_stored_0600_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("soundcloud.json");
        assert_eq!(load_client_id(&path), "");

        save_client_id(&path, "  abc123 ").unwrap();
        assert_eq!(load_client_id(&path), "abc123");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        save_client_id(&path, "   ").unwrap();
        assert_eq!(load_client_id(&path), "");
        assert!(!path.exists(), "clearing removes the stored secret");
    }

    #[test]
    fn requests_without_a_client_id_fail_with_a_helpful_message() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime.block_on(search("", "anything", 10)).unwrap_err();
        assert!(error.contains("Preferences"), "{error}");
        let error = runtime.block_on(stream("  ", "101")).unwrap_err();
        assert!(error.contains("Preferences"), "{error}");
    }

    #[test]
    fn rejects_non_numeric_track_ids_before_any_request() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime.block_on(stream("abc", "101/../x")).unwrap_err();
        assert_eq!(error, "invalid track id");
    }
}
