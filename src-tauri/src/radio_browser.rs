//! Internet radio directory (Radio Browser) + the user's own station list.
//!
//! Radio Browser is a free, open-source community directory
//! (<https://www.radio-browser.info>) with no API key. Their etiquette expects
//! a descriptive User-Agent and that clicks are reported through `/json/url`,
//! which is why `click` exists. Favorite stations are stored **app-side** in
//! `radio_favorites.json`, so they work with or without a Navidrome server.

use serde::{Deserialize, Serialize};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const MIRROR: &str = "https://de1.api.radio-browser.info";
const USER_AGENT: &str = "G-Music/1.0 (local music player)";

/// One directory hit, trimmed to what the UI shows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StationHit {
    /// Radio Browser station UUID (used to report the click).
    pub id: String,
    pub name: String,
    pub url: String,
    pub country: String,
    pub tags: String,
    pub codec: String,
    pub bitrate: u32,
    pub homepage: String,
}

/// Station saved by the user (works offline).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Favorite {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct FavoritesFile {
    #[serde(default)]
    stations: Vec<Favorite>,
}

fn favorites_path_key(name: &str, url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in format!("{}|{}", name.trim().to_lowercase(), url.trim().to_lowercase()).as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Stations are picked from a JSON array: skip entries without a stream and
/// prefer the resolved URL (the directory's `url` can be a playlist redirect).
pub fn parse_stations(body: &str) -> Vec<StationHit> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(items) = json.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = item["name"].as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let url = ["url_resolved", "url"]
                .iter()
                .filter_map(|key| item[*key].as_str())
                .map(str::trim)
                .find(|value| value.starts_with("http"))?;
            if !url.starts_with("http") {
                return None;
            }
            Some(StationHit {
                id: item["stationuuid"].as_str().unwrap_or_default().to_owned(),
                name: name.to_owned(),
                url: url.to_owned(),
                country: item["country"].as_str().unwrap_or_default().trim().to_owned(),
                tags: item["tags"].as_str().unwrap_or_default().trim().to_owned(),
                codec: item["codec"].as_str().unwrap_or_default().trim().to_owned(),
                bitrate: item["bitrate"].as_u64().unwrap_or(0) as u32,
                homepage: item["homepage"].as_str().unwrap_or_default().trim().to_owned(),
            })
        })
        .collect()
}

/// Parse `/json/countries` into `(name, station count)`, most stations first.
pub fn parse_countries(body: &str) -> Vec<(String, u32)> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(items) = json.as_array() else {
        return Vec::new();
    };
    let mut list: Vec<(String, u32)> = items
        .iter()
        .filter_map(|item| {
            let name = item["name"].as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            Some((name.to_owned(), item["stationcount"].as_u64().unwrap_or(0) as u32))
        })
        .collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list
}

fn search_url(query: &str, country: &str, limit: u32) -> String {
    let mut url = format!("{MIRROR}/json/stations/search?hidebroken=true&order=clickcount&reverse=true");
    url.push_str(&format!("&limit={}", limit.clamp(1, 100)));
    let query = query.trim();
    if !query.is_empty() {
        url.push_str(&format!("&name={}", urlencode(query)));
    }
    let country = country.trim();
    if !country.is_empty() {
        url.push_str(&format!("&country={}", urlencode(country)));
    }
    url
}

fn urlencode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            b' ' => "+".to_owned(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())
}

/// Search the open directory.
pub async fn search(query: &str, country: &str, limit: u32) -> Result<Vec<StationHit>, String> {
    let response = client()?
        .get(search_url(query, country, limit))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Radio Browser HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    Ok(parse_stations(&body))
}

/// Country list for the directory filter.
pub async fn countries() -> Result<Vec<(String, u32)>, String> {
    let response = client()?
        .get(format!("{MIRROR}/json/countries"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Radio Browser HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    Ok(parse_countries(&body))
}

/// Report a played station (directory etiquette). Best-effort.
pub async fn click(station_id: &str) {
    let id = station_id.trim();
    if id.is_empty() {
        return;
    }
    let Ok(client) = client() else { return };
    let _ = client
        .get(format!("{MIRROR}/json/url/{id}"))
        .send()
        .await;
}

// ---- local favorites ----

pub fn load_favorites(path: &Path) -> Vec<Favorite> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<FavoritesFile>(&text)
        .map(|file| file.stations)
        .unwrap_or_default()
}

pub fn add_favorite(path: &Path, name: &str, url: &str) -> Result<Favorite, String> {
    let name = name.trim();
    let url = url.trim();
    if name.is_empty() || !url.starts_with("http") {
        return Err("station needs a name and an http(s) stream URL".into());
    }
    let mut stations = load_favorites(path);
    let id = favorites_path_key(name, url);
    if let Some(existing) = stations.iter().find(|s| s.id == id) {
        return Ok(existing.clone());
    }
    let station = Favorite {
        id,
        name: name.to_owned(),
        url: url.to_owned(),
    };
    stations.push(station.clone());
    write_favorites(path, &stations)?;
    Ok(station)
}

pub fn remove_favorite(path: &Path, id: &str) -> Result<(), String> {
    let mut stations = load_favorites(path);
    let before = stations.len();
    stations.retain(|station| station.id != id);
    if stations.len() == before {
        return Ok(());
    }
    write_favorites(path, &stations)
}

fn write_favorites(path: &Path, stations: &[Favorite]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "radio favorites path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&FavoritesFile {
        stations: stations.to_vec(),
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

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH_FIXTURE: &str = r#"[
      {"stationuuid":"abc","name":"Radio Uno","url":"http://a/stream","url_resolved":"https://a/stream",
       "country":"Argentina","tags":"rock,pop","codec":"MP3","bitrate":128,"homepage":"https://a"},
      {"stationuuid":"def","name":"  ","url":"https://b/stream","url_resolved":"https://b/stream"},
      {"stationuuid":"ghi","name":"No Stream","url":"not-a-url","url_resolved":""},
      {"stationuuid":"jkl","name":"Radio Dos","url":"https://c/stream","url_resolved":"","bitrate":0}
    ]"#;

    #[test]
    fn keeps_only_playable_stations_and_prefers_resolved_urls() {
        let stations = parse_stations(SEARCH_FIXTURE);
        assert_eq!(stations.len(), 2);
        assert_eq!(stations[0].name, "Radio Uno");
        assert_eq!(stations[0].url, "https://a/stream");
        assert_eq!(stations[0].bitrate, 128);
        // Falls back to `url` when `url_resolved` is empty.
        assert_eq!(stations[1].name, "Radio Dos");
        assert_eq!(stations[1].url, "https://c/stream");
    }

    #[test]
    fn bad_payloads_degrade_to_empty() {
        assert!(parse_stations("not json").is_empty());
        assert!(parse_stations("{}").is_empty());
        assert!(parse_countries("[]").is_empty());
    }

    #[test]
    fn countries_are_sorted_by_station_count() {
        let body = r#"[{"name":"Chile","stationcount":90},{"name":"Argentina","stationcount":200},
                       {"name":"","stationcount":5}]"#;
        assert_eq!(
            parse_countries(body),
            vec![("Argentina".to_owned(), 200), ("Chile".to_owned(), 90)]
        );
    }

    #[test]
    fn search_url_encodes_filters_and_clamps_the_limit() {
        let url = search_url("Radio del Sol", "Costa Rica", 500);
        assert!(url.contains("name=Radio+del+Sol"), "{url}");
        assert!(url.contains("country=Costa+Rica"), "{url}");
        assert!(url.contains("limit=100"), "{url}");
        assert!(url.contains("hidebroken=true"), "{url}");
        assert!(search_url("", "", 0).contains("limit=1"));
    }

    #[test]
    fn favorites_roundtrip_with_0600_and_dedupe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("radio_favorites.json");
        assert!(load_favorites(&path).is_empty());

        let station = add_favorite(&path, "Radio Uno", "https://a/stream").unwrap();
        assert_eq!(load_favorites(&path), vec![station.clone()]);

        // Re-adding the same station (any casing) keeps a single entry.
        add_favorite(&path, "  RADIO UNO ", "https://a/stream").unwrap();
        assert_eq!(load_favorites(&path).len(), 1);

        add_favorite(&path, "Radio Dos", "https://b/stream").unwrap();
        assert_eq!(load_favorites(&path).len(), 2);

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        remove_favorite(&path, &station.id).unwrap();
        assert_eq!(load_favorites(&path).len(), 1);
        // unknown ids are a no-op
        remove_favorite(&path, "missing").unwrap();
    }

    #[test]
    fn rejects_stations_without_name_or_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("radio_favorites.json");
        assert!(add_favorite(&path, "", "https://a").is_err());
        assert!(add_favorite(&path, "Name", "ftp://a").is_err());
        assert!(load_favorites(&path).is_empty());
    }
}
