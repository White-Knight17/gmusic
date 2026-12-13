//! Optional artwork lookup for albums without embedded covers.
//!
//! Safety first: covers are fetched **on user request**, cached in the app
//! cache directory and never written into the audio files or their tags.

use base64::Engine;
use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 6 * 1024 * 1024;

fn cover_key(artist: &str, album: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in format!("{}|{}", artist.trim(), album.trim()).as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn cache_path(dir: &Path, artist: &str, album: &str) -> PathBuf {
    dir.join(format!("{}.img", cover_key(artist, album)))
}

fn as_data_uri(bytes: &[u8]) -> String {
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        "image/jpeg"
    };
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// Cover already downloaded for this album, if any.
pub fn cached(dir: &Path, artist: &str, album: &str) -> Option<String> {
    let bytes = std::fs::read(cache_path(dir, artist, album)).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(as_data_uri(&bytes))
}

/// Look the album up on MusicBrainz and download its front cover from the
/// Cover Art Archive. Returns the data URI (also cached for next time).
pub async fn fetch(dir: &Path, artist: &str, album: &str) -> Result<Option<String>, String> {
    if let Some(uri) = cached(dir, artist, album) {
        return Ok(Some(uri));
    }
    if artist.trim().is_empty() || album.trim().is_empty() {
        return Ok(None);
    }

    let client = reqwest::Client::builder()
        .user_agent("G-Music/1.0 (local music player)")
        .build()
        .map_err(|e| e.to_string())?;

    let mut url = reqwest::Url::parse("https://musicbrainz.org/ws/2/release/")
        .map_err(|e| e.to_string())?;
    url.query_pairs_mut()
        .append_pair("query", &format!("release:\"{album}\" AND artist:\"{artist}\""))
        .append_pair("fmt", "json")
        .append_pair("limit", "1");
    let response = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("MusicBrainz HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let release_id = json["releases"]
        .as_array()
        .and_then(|list| list.first())
        .and_then(|release| release["id"].as_str())
        .map(str::to_owned);
    let Some(release_id) = release_id else {
        return Ok(None);
    };

    let cover_url = format!("https://coverartarchive.org/release/{release_id}/front-500");
    let cover = client.get(&cover_url).send().await.map_err(|e| e.to_string())?;
    if !cover.status().is_success() {
        return Ok(None);
    }
    let bytes = cover.bytes().await.map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Ok(None);
    }

    let path = cache_path(dir, artist, album);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(Some(as_data_uri(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_cover_is_returned_without_network() {
        let dir = tempfile::tempdir().unwrap();
        assert!(cached(dir.path(), "Artist", "Album").is_none());
        assert!(fetch_cached_only(dir.path(), "Artist", "Album").is_none());

        let path = cache_path(dir.path(), "Artist", "Album");
        std::fs::write(&path, [0xFF, 0xD8, 1, 2, 3]).unwrap();
        let uri = cached(dir.path(), "Artist", "Album").unwrap();
        assert!(uri.starts_with("data:image/jpeg;base64,"), "{uri}");
    }

    #[test]
    fn cache_key_is_stable_and_album_specific() {
        let a = cover_key("Artist", "Album");
        assert_eq!(a, cover_key("  Artist ", " Album"));
        assert_ne!(a, cover_key("Artist", "Other"));
    }

    /// Helper mirroring the first step of `fetch` so tests stay offline.
    fn fetch_cached_only(dir: &Path, artist: &str, album: &str) -> Option<String> {
        cached(dir, artist, album)
    }
}
