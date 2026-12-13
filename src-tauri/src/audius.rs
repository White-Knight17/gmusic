//! Optional Audius search and trending (no account, no credentials).
//!
//! Audius is the replacement for the old Deezer card: it serves **full
//! tracks**, not 30-second previews, and its public API needs no token and no
//! cookie. The only thing this module ever sends is `app_name=G-Music`.
//!
//! Nothing is downloaded or cached: `stream_url` builds the URL of the full
//! stream, which answers `302` to a signed creator-node URL and is handed to the
//! player exactly like a radio stream (`commands::play_radio`).

use serde::{Deserialize, Serialize};

const API: &str = "https://api.audius.co";
const APP_NAME: &str = "G-Music";
const USER_AGENT: &str = "G-Music/1.0 (local music player)";

/// One playable row, trimmed to what the UI needs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AudiusTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_secs: u64,
    /// `artwork["480x480"]`, falling back to `150x150`; absent when neither is sent.
    pub artwork_url: Option<String>,
    /// Audius' `is_streamable`. A track it will not serve is shown disabled.
    pub streamable: bool,
}

/// Parse a `/v1/tracks/{trending,search}` body into usable rows.
///
/// Every field Audius may omit degrades to a sane value instead of dropping the
/// row; only a row without an id or a title is unusable.
pub fn parse_tracks(body: &str) -> Vec<AudiusTrack> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(items) = json["data"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = item["id"].as_str()?.trim();
            let title = item["title"].as_str()?.trim();
            if id.is_empty() || title.is_empty() {
                return None;
            }
            Some(AudiusTrack {
                id: id.to_owned(),
                title: title.to_owned(),
                artist: item["user"]["name"].as_str().unwrap_or_default().trim().to_owned(),
                duration_secs: track_duration(item),
                artwork_url: artwork(item),
                // Audius always sends `is_streamable`; a missing flag is not a
                // reason to disable a row the API listed as playable.
                streamable: item["is_streamable"].as_bool().unwrap_or(true),
            })
        })
        .collect()
}

/// `480x480` is the cover the lists use; the small one is the fallback.
fn artwork(item: &serde_json::Value) -> Option<String> {
    ["480x480", "150x150"]
        .iter()
        .find_map(|size| item["artwork"][size].as_str())
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
}

/// Seconds, rounded down: the field is a float on some nodes.
fn track_duration(item: &serde_json::Value) -> u64 {
    if let Some(seconds) = item["duration"].as_u64() {
        return seconds;
    }
    item["duration"].as_f64().filter(|s| *s > 0.0).map(|s| s as u64).unwrap_or(0)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())
}

/// The query string every request carries: `app_name` and nothing else. There
/// is no token, no key and no user credential anywhere in this module.
fn with_query(path: &str) -> reqwest::Url {
    // `API` is a constant literal, so parsing it cannot fail.
    let mut url = reqwest::Url::parse(API).expect("the Audius base URL is valid");
    url.set_path(path);
    url
}

fn clamped(limit: u32) -> String {
    limit.clamp(1, 50).to_string()
}

/// `/v1/tracks/trending` URL (weekly trending).
pub fn url_for_trending(limit: u32) -> String {
    let mut url = with_query("/v1/tracks/trending");
    url.query_pairs_mut()
        .append_pair("app_name", APP_NAME)
        .append_pair("limit", &clamped(limit))
        .append_pair("time", "week");
    url.to_string()
}

/// `/v1/tracks/search` URL for `query`.
pub fn url_for_search(query: &str, limit: u32) -> String {
    let mut url = with_query("/v1/tracks/search");
    url.query_pairs_mut()
        .append_pair("query", query.trim())
        .append_pair("app_name", APP_NAME)
        .append_pair("limit", &clamped(limit));
    url.to_string()
}

/// `/v1/tracks/{id}/stream` URL. The id must be alphanumeric.
pub fn url_for_stream(id: &str) -> Result<String, String> {
    let id = id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!("invalid Audius track id: {id:?}"));
    }
    let mut url = with_query(&format!("/v1/tracks/{id}/stream"));
    url.query_pairs_mut().append_pair("app_name", APP_NAME);
    Ok(url.to_string())
}

/// Playback entry point: the URL of the full stream for `id`.
///
/// The node answers `302` to a signed creator-node URL; the player's HTTP path
/// (reqwest) follows that redirect itself, so the URL is never rewritten here.
pub fn stream_url(id: &str) -> Result<String, String> {
    url_for_stream(id)
}

/// `GET url` and parse it. Every failure is a `Result` error, never a panic.
async fn fetch_tracks(url: &str) -> Result<Vec<AudiusTrack>, String> {
    let response = client()?
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Audius request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Audius HTTP {}", response.status()));
    }
    let body = response
        .text()
        .await
        .map_err(|e| format!("Audius response unreadable: {e}"))?;
    Ok(parse_tracks(&body))
}

/// Weekly trending tracks.
pub async fn trending(limit: u32) -> Result<Vec<AudiusTrack>, String> {
    fetch_tracks(&url_for_trending(limit)).await
}

/// Search tracks by free text. An empty query is an empty list, never a request.
pub async fn search(query: &str, limit: u32) -> Result<Vec<AudiusTrack>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    fetch_tracks(&url_for_search(query, limit)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two real-shaped rows: the first with `480x480` artwork, the second with
    /// only `150x150`.
    const FIXTURE: &str = r#"{"data":[
      {"artwork":{"150x150":"https://creatornode.audius.co/a/150x150.jpg",
                  "480x480":"https://creatornode.audius.co/a/480x480.jpg",
                  "1000x1000":"https://creatornode.audius.co/a/1000x1000.jpg"},
       "duration":298,
       "id":"mRqz49r",
       "is_streamable":true,
       "title":"Drunken Banana",
       "user":{"name":"Fer Bronckers","handle":"ferbronckers"}},
      {"artwork":{"150x150":"https://creatornode.audius.co/b/150x150.jpg"},
       "duration":184,
       "id":"9Ebz3Kw",
       "is_streamable":false,
       "title":"Night Drive",
       "user":{"name":"Someone","handle":"someone"}}
    ]}"#;

    #[test]
    fn maps_the_fields_the_ui_shows() {
        let tracks = parse_tracks(FIXTURE);
        assert_eq!(tracks.len(), 2);

        assert_eq!(tracks[0].id, "mRqz49r");
        assert_eq!(tracks[0].title, "Drunken Banana");
        assert_eq!(tracks[0].artist, "Fer Bronckers");
        assert_eq!(tracks[0].duration_secs, 298);
        assert_eq!(
            tracks[0].artwork_url.as_deref(),
            Some("https://creatornode.audius.co/a/480x480.jpg")
        );
        assert!(tracks[0].streamable);

        // No `480x480`: the smaller cover is the fallback, not an empty row.
        assert_eq!(
            tracks[1].artwork_url.as_deref(),
            Some("https://creatornode.audius.co/b/150x150.jpg")
        );
        assert_eq!(tracks[1].duration_secs, 184);
        assert!(!tracks[1].streamable);
    }

    #[test]
    fn a_track_without_artwork_still_maps() {
        let body = r#"{"data":[{"id":"abc123","title":"No cover","duration":12,
          "is_streamable":true,"user":{"name":"Nobody"}}]}"#;
        let tracks = parse_tracks(body);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].artwork_url, None);
    }

    #[test]
    fn a_missing_user_leaves_the_artist_empty() {
        let body = r#"{"data":[{"id":"abc123","title":"Nobody wrote this","duration":12,
          "is_streamable":true}]}"#;
        let tracks = parse_tracks(body);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].artist, "");
        assert_eq!(tracks[0].title, "Nobody wrote this");
    }

    #[test]
    fn rows_without_an_id_or_title_are_dropped() {
        let body = r#"{"data":[{"title":"No id"},{"id":"x1"},{"id":" ","title":" "},
          {"id":"ok1","title":"Keeps"}]}"#;
        let tracks = parse_tracks(body);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "ok1");
    }

    #[test]
    fn bad_payloads_degrade_to_empty() {
        assert!(parse_tracks("not json").is_empty());
        assert!(parse_tracks("{}").is_empty());
        assert!(parse_tracks("").is_empty());
        assert!(parse_tracks(r#"{"data":[]}"#).is_empty());
        assert!(parse_tracks(r#"{"data":"nope"}"#).is_empty());
        assert!(parse_tracks(r#"{"data":[1,2,3]}"#).is_empty());
    }

    #[test]
    fn the_trending_url_carries_the_app_name_and_never_a_token() {
        let url = url_for_trending(20);
        assert_eq!(
            url,
            "https://api.audius.co/v1/tracks/trending?app_name=G-Music&limit=20&time=week"
        );
        assert!(!url.contains("token"));
        assert!(!url.contains("api_key"));
        assert!(!url.contains("client_id"));
    }

    #[test]
    fn the_search_url_encodes_the_query_and_carries_the_app_name() {
        let url = url_for_search("fer bronckers & co", 10);
        assert!(url.starts_with("https://api.audius.co/v1/tracks/search?query="));
        assert!(url.contains("app_name=G-Music"));
        assert!(url.contains("limit=10"));
        // `url`'s query encoder is form-style: the space becomes `+` and the `&`
        // is escaped, so the query stays a single parameter.
        assert!(url.contains("fer+bronckers+%26+co"), "{url}");
        assert!(!url.contains(' '));
        assert!(!url.contains("token"));
        // Trimming happens before encoding: no leading separator survives.
        assert!(url_for_search("  lofi  ", 10).contains("query=lofi&"));
    }

    #[test]
    fn limits_are_clamped_to_something_audius_accepts() {
        assert!(url_for_trending(0).contains("limit=1"));
        assert!(url_for_trending(u32::MAX).contains("limit=50"));
        assert!(url_for_search("x", 0).contains("limit=1"));
        assert!(url_for_search("x", u32::MAX).contains("limit=50"));
    }

    #[test]
    fn the_stream_url_is_the_one_that_redirects_to_the_signed_node() {
        let url = url_for_stream("mRqz49r").unwrap();
        assert_eq!(
            url,
            "https://api.audius.co/v1/tracks/mRqz49r/stream?app_name=G-Music"
        );
        assert!(!url.contains("token"));
        assert_eq!(stream_url("mRqz49r").unwrap(), url);
    }

    #[test]
    fn a_non_alphanumeric_id_never_becomes_a_url() {
        for bad in ["", " ", "../../etc/passwd", "a/b", "mRqz49r?x=1", "id&token=1"] {
            assert!(url_for_stream(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[tokio::test]
    async fn an_empty_query_never_hits_the_network() {
        assert!(search("   ", 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_dead_host_is_an_error_not_a_panic() {
        // `127.0.0.1:1` refuses the connection: no network needed.
        let result =
            fetch_tracks("http://127.0.0.1:1/v1/tracks/trending?app_name=G-Music").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn a_non_2xx_answer_is_an_error() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/boom"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        assert!(fetch_tracks(&format!("{}/boom", server.uri())).await.is_err());
    }
}
