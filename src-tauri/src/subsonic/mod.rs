//! Subsonic / OpenSubsonic client (Navidrome-compatible local servers).
//!
//! Auth: Subsonic token protocol — `t = md5(password + salt)`, sent as
//! `u`, `t`, `s` with `v` (API version), `c` (client) and `f=json`.
//! Works against any spec-compliant local server, not Navidrome only.

mod dto;
#[cfg(test)]
mod tests;

pub use dto::*;

use std::fmt;

pub const API_VERSION: &str = "1.16.1";
pub const CLIENT_NAME: &str = "g-music";

#[derive(Debug, Clone)]
pub struct Auth {
    pub user: String,
    pub password: String,
}

#[derive(Debug)]
pub enum SubsonicError {
    /// Server replied with a `failed` status and an error payload.
    Server { code: u32, message: String },
    /// Network / transport level failure.
    Transport(String),
    /// The response body was not a valid Subsonic envelope.
    Malformed(String),
}

impl fmt::Display for SubsonicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubsonicError::Server { code, message } => {
                write!(f, "subsonic error {code}: {message}")
            }
            SubsonicError::Transport(e) => write!(f, "transport error: {e}"),
            SubsonicError::Malformed(e) => write!(f, "malformed response: {e}"),
        }
    }
}

impl std::error::Error for SubsonicError {}

/// Token per the Subsonic auth protocol: lower-case hex md5 of
/// `password ++ salt` — NOT md5(password).
pub fn auth_token(auth: &Auth, salt: &str) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(auth.password.as_bytes());
    hasher.update(salt.as_bytes());
    hex::encode(hasher.finalize())
}

/// Random 8-byte salt, lowercase hex — fresh per request.
fn random_salt() -> String {
    hex::encode(rand::random::<[u8; 8]>())
}

pub struct Client {
    /// Always ends without a trailing slash.
    base_url: String,
    auth: Auth,
    /// Fixed salt for deterministic requests (tests); `None` = random per request.
    salt: Option<String>,
    http: reqwest::Client,
}

impl Client {
    pub fn new(base_url: &str, auth: Auth) -> Result<Self, SubsonicError> {
        Self::build(base_url, auth, None)
    }

    #[cfg(test)]
    pub fn new_fixed(base_url: &str, auth: Auth, salt: &str) -> Self {
        // Fixed salt is a test seam; a wrong base URL here is a programmer
        // error, so panicking keeps the public surface Result-free.
        Self::build(base_url, auth, Some(salt.to_owned())).expect("valid base_url")
    }

    fn build(url: &str, auth: Auth, salt: Option<String>) -> Result<Self, SubsonicError> {
        // Validate + normalize: scheme + host required, no trailing slash.
        let trimmed = url.trim_end_matches('/');
        let parsed = reqwest::Url::parse(trimmed)
            .map_err(|e| SubsonicError::Malformed(format!("invalid server URL: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(SubsonicError::Malformed(format!(
                "server URL scheme must be http(s), got '{}'",
                parsed.scheme()
            )));
        }
        if parsed.host_str().is_none() {
            return Err(SubsonicError::Malformed("server URL has no host".into()));
        }
        let http = reqwest::ClientBuilder::new()
            .user_agent(format!("{CLIENT_NAME}/0.1"))
            .build()
            .map_err(|e| SubsonicError::Transport(e.to_string()))?;
        Ok(Self {
            base_url: trimmed.to_owned(),
            auth,
            salt,
            http,
        })
    }

    /// Signed query params for a request: u, t, s, v, c, f=json.
    fn signed_params(&self, salt: &str) -> [(&'static str, String); 6] {
        [
            ("u", self.auth.user.clone()),
            ("t", auth_token(&self.auth, salt)),
            ("s", salt.to_owned()),
            ("v", API_VERSION.into()),
            ("c", CLIENT_NAME.into()),
            ("f", "json".into()),
        ]
    }

    /// GET `{base}/rest/{endpoint}` with signed params. Returns the whole
    /// `subsonic-response` map, mapping a `failed` status to a typed error.
    async fn get(&self, endpoint: &str, extra: &[(&'static str, String)]) -> Result<serde_json::Value, SubsonicError> {
        let salt = self.salt.clone().unwrap_or_else(random_salt);
        let url = reqwest::Url::parse(&format!(
            "{}/rest/{endpoint}",
            self.base_url
        ))
        .map_err(|e| SubsonicError::Malformed(format!("invalid endpoint URL: {e}")))?;
        let response = self
            .http
            .get(url)
            .query(&self.signed_params(&salt))
            .query(extra)
            .send()
            .await
            .map_err(|e| SubsonicError::Transport(e.to_string()))?;

        let status = response.status();
        let body = response.text().await.map_err(|e| SubsonicError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(SubsonicError::Transport(format!(
                "HTTP {status} from /rest/{endpoint}"
            )));
        }

        let root: serde_json::Value = serde_json::from_str(&body)
            .map_err(|e| SubsonicError::Malformed(format!("not JSON: {e}")))?;
        let node = root
            .get("subsonic-response")
            .ok_or_else(|| SubsonicError::Malformed("missing subsonic-response envelope".into()))?;
        match node.get("status").and_then(|s| s.as_str()) {
            Some("ok") => Ok(node.clone()),
            Some("failed") => {
                let err = node.get("error");
                let code = err.and_then(|e| e.get("code")).and_then(|c| c.as_u64()).unwrap_or(0) as u32;
                let message = err
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .unwrap_or("server reported failure")
                    .to_owned();
                Err(SubsonicError::Server { code, message })
            }
            _ => Err(SubsonicError::Malformed("status missing or empty".into())),
        }
    }

    pub async fn ping(&self) -> Result<String, SubsonicError> {
        let node = self.get("ping", &[]).await?;
        node.get("version")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| SubsonicError::Malformed("missing version".into()))
    }

    #[allow(dead_code)] // convenience wrapper; commands use get_artists_in
    pub async fn get_artists(&self) -> Result<ArtistsResponse, SubsonicError> {
        self.get_artists_in(None).await
    }

    /// Artists, optionally scoped to one server music folder.
    pub async fn get_artists_in(
        &self,
        music_folder_id: Option<&str>,
    ) -> Result<ArtistsResponse, SubsonicError> {
        let mut extra: Vec<(&'static str, String)> = Vec::new();
        if let Some(id) = music_folder_id {
            extra.push(("musicFolderId", id.to_owned()));
        }
        let node = self.get("getArtists", &extra).await?;
        let artists = node["artists"]["index"]
            .as_array()
            .map(|index| {
                index
                    .iter()
                    .flat_map(|entry| entry["artist"].as_array().into_iter().flatten())
                    .filter_map(|a| serde_json::from_value::<Artist>(a.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        Ok(ArtistsResponse { artists })
    }

    /// Server-side libraries ("music folders") exposed to clients.
    pub async fn get_music_folders(&self) -> Result<Vec<MusicFolder>, SubsonicError> {
        let node = self.get("getMusicFolders", &[]).await?;
        let folders = node["musicFolders"]["musicFolder"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|f| serde_json::from_value::<MusicFolder>(f.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        Ok(folders)
    }

    /// Albums for the library grid (`getAlbumList2`, ID3 tags). Navidrome
    /// caps `size` at 500 per request; callers page with `offset`.
    pub async fn get_album_list2(
        &self,
        size: u32,
        offset: u32,
    ) -> Result<Vec<Album>, SubsonicError> {
        let node = self
            .get(
                "getAlbumList2",
                &[
                    ("type", "alphabeticalByName".to_owned()),
                    ("size", size.clamp(1, 500).to_string()),
                    ("offset", offset.to_string()),
                ],
            )
            .await?;
        Ok(node["albumList2"]["album"]
            .as_array()
            .map(|list| list.iter().filter_map(|a| parse_album(a.clone())).collect())
            .unwrap_or_default())
    }

    pub async fn get_album(&self, id: &str) -> Result<Album, SubsonicError> {
        let node = self.get("getAlbum", &[("id", id.to_owned())]).await?;
        let raw = node["album"].clone();
        parse_album(raw).ok_or_else(|| SubsonicError::Malformed("album missing 'id'".into()))
    }

    /// Albums of one artist: `artist.album` (singular key), flattened to the
    /// shared `Album` model (no `songs`).
    pub async fn get_artist(&self, id: &str) -> Result<Vec<Album>, SubsonicError> {
        let node = self.get("getArtist", &[("id", id.to_owned())]).await?;
        let albums = node["artist"]["album"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|a| parse_album(a.clone()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(albums)
    }

    // ---- playlists ----

    /// List playlists visible to the authenticated user.
    pub async fn get_playlists(&self) -> Result<Vec<PlaylistSummary>, SubsonicError> {
        let node = self.get("getPlaylists", &[]).await?;
        let playlists = node["playlists"]["playlist"]
            .as_array()
            .map(|list| {
                list.iter().filter_map(|p| {
                    serde_json::from_value::<PlaylistSummary>(p.clone()).ok()
                }).collect()
            })
            .unwrap_or_default();
        Ok(playlists)
    }

    /// Entries of one playlist (songs in playlist order).
    pub async fn get_playlist(&self, id: &str) -> Result<Playlist, SubsonicError> {
        let node = self.get("getPlaylist", &[("id", id.to_owned())]).await?;
        serde_json::from_value(node["playlist"].clone())
            .map_err(|e| SubsonicError::Malformed(e.to_string()))
    }

    /// Create (or overwrite by name) a playlist from ordered song ids.
    /// Subsonic accepts repeated `songId` params on the GET form.
    pub async fn create_playlist(
        &self,
        name: &str,
        song_ids: &[String],
    ) -> Result<(), SubsonicError> {
        let mut extra: Vec<(&'static str, String)> = vec![("name", name.to_owned())];
        extra.extend(song_ids.iter().map(|id| ("songId", id.clone())));
        self.get("createPlaylist", &extra).await?;
        Ok(())
    }

    /// Append tracks to a playlist (updatePlaylist songIdToAdd).
    pub async fn playlist_add_tracks(
        &self,
        id: &str,
        song_ids: &[String],
    ) -> Result<(), SubsonicError> {
        let mut extra: Vec<(&'static str, String)> = vec![("playlistId", id.to_owned())];
        extra.extend(song_ids.iter().map(|s| ("songIdToAdd", s.clone())));
        self.get("updatePlaylist", &extra).await?;
        Ok(())
    }

    /// Remove one entry by its index (updatePlaylist songIndexToRemove).
    pub async fn playlist_remove_index(
        &self,
        id: &str,
        index: u32,
    ) -> Result<(), SubsonicError> {
        self.get(
            "updatePlaylist",
            &[
                ("playlistId", id.to_owned()),
                ("songIndexToRemove", index.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    /// Delete a playlist (deletePlaylist).
    pub async fn delete_playlist(&self, id: &str) -> Result<(), SubsonicError> {
        self.get("deletePlaylist", &[("id", id.to_owned())]).await?;
        Ok(())
    }

    /// Rename a playlist (updatePlaylist).
    pub async fn rename_playlist(&self, id: &str, name: &str) -> Result<(), SubsonicError> {
        self.get(
            "updatePlaylist",
            &[("playlistId", id.to_owned()), ("name", name.to_owned())],
        )
        .await?;
        Ok(())
    }

    /// Starred (favorite) songs from the server.
    pub async fn get_starred(&self) -> Result<Vec<Song>, SubsonicError> {
        let node = self.get("getStarred2", &[]).await?;
        let songs = node["starred2"]["song"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|s| serde_json::from_value::<Song>(s.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        Ok(songs)
    }

    /// Internet radio stations configured on the server.
    pub async fn get_radio_stations(&self) -> Result<Vec<InternetRadioStation>, SubsonicError> {
        let node = self.get("getInternetRadioStations", &[]).await?;
        let stations = node["internetRadioStations"]["internetRadioStation"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|s| serde_json::from_value::<InternetRadioStation>(s.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        Ok(stations)
    }

    /// Create an internet radio station on the server.
    pub async fn create_radio_station(
        &self,
        name: &str,
        stream_url: &str,
    ) -> Result<(), SubsonicError> {
        self.get(
            "createInternetRadioStation",
            &[
                ("name", name.to_owned()),
                ("streamUrl", stream_url.to_owned()),
            ],
        )
        .await?;
        Ok(())
    }

    /// Update an existing internet radio station.
    pub async fn update_radio_station(
        &self,
        id: &str,
        name: &str,
        stream_url: &str,
    ) -> Result<(), SubsonicError> {
        self.get(
            "updateInternetRadioStation",
            &[
                ("id", id.to_owned()),
                ("name", name.to_owned()),
                ("streamUrl", stream_url.to_owned()),
            ],
        )
        .await?;
        Ok(())
    }

    /// Delete an internet radio station.
    pub async fn delete_radio_station(&self, id: &str) -> Result<(), SubsonicError> {
        self.get("deleteInternetRadioStation", &[("id", id.to_owned())])
            .await?;
        Ok(())
    }

    /// Star or unstar a song (Navidrome favorites).
    pub async fn set_starred(&self, song_id: &str, starred: bool) -> Result<(), SubsonicError> {
        let endpoint = if starred { "star" } else { "unstar" };
        self.get(endpoint, &[("id", song_id.to_owned())]).await?;
        Ok(())
    }

    /// Scrobble: submission=false = "now playing", true = played.
    pub async fn scrobble(&self, song_id: &str, submission: bool) -> Result<(), SubsonicError> {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        self.get(
            "scrobble",
            &[
                ("id", song_id.to_owned()),
                ("submission", submission.to_string()),
                ("time", now_ms.to_string()),
            ],
        )
        .await?;
        Ok(())
    }

    #[allow(dead_code)] // convenience wrapper; commands use search3_in
    pub async fn search3(&self, query: &str) -> Result<SearchResult3, SubsonicError> {
        self.search3_in(query, None).await
    }

    /// Search, optionally scoped to one server music folder.
    pub async fn search3_in(
        &self,
        query: &str,
        music_folder_id: Option<&str>,
    ) -> Result<SearchResult3, SubsonicError> {
        let mut extra: Vec<(&'static str, String)> = vec![
            ("query", query.to_owned()),
            ("artistCount", "20".into()),
            ("albumCount", "20".into()),
            ("songCount", "20".into()),
        ];
        if let Some(id) = music_folder_id {
            extra.push(("musicFolderId", id.to_owned()));
        }
        let node = self.get("search3", &extra).await?;
        let sr = node["searchResult3"].clone();
        // Album items go through the tolerant parser (title:null quirk).
        let albums = sr["album"]
            .as_array()
            .map(|list| list.iter().filter_map(|a| parse_album(a.clone())).collect())
            .unwrap_or_default();
        let artists = sr["artist"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|a| serde_json::from_value::<Artist>(a.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        let songs = sr["song"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|s| serde_json::from_value::<Song>(s.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        Ok(SearchResult3 { artist: artists, album: albums, song: songs })
    }

    /// Direct playback URL for a song, transcoding requested server-side.
    pub fn stream_url(&self, song_id: &str) -> Result<String, SubsonicError> {
        // Transcode to mp3 server-side: mp3 is universal, symphonia decodes it,
        // and the server falls back transparently when no transcoder exists.
        self.media_url("stream", song_id, Some(("format", "mp3")))
    }

    /// Cover art URL for an image id, sized for UI thumbnails.
    /// Stream URL starting `seconds` into the track (`timeOffset`), used to
    /// seek while keeping true streaming.
    pub fn stream_url_at(&self, song_id: &str, seconds: u64) -> Result<String, SubsonicError> {
        let url = self.stream_url(song_id)?;
        if seconds == 0 {
            return Ok(url);
        }
        let mut parsed = reqwest::Url::parse(&url)
            .map_err(|e| SubsonicError::Malformed(format!("invalid stream URL: {e}")))?;
        parsed
            .query_pairs_mut()
            .append_pair("timeOffset", &seconds.to_string());
        Ok(parsed.to_string())
    }

    /// Raw media URL (no transcoding). Fallback when a server's transcoded
    /// stream fails for one particular track.
    pub fn stream_url_raw(&self, song_id: &str) -> Result<String, SubsonicError> {
        self.media_url("stream", song_id, None)
    }

    pub fn cover_url(&self, image_id: &str) -> Result<String, SubsonicError> {
        self.media_url("getCoverArt", image_id, Some(("size", "512")))
    }

    fn media_url(&self, endpoint: &str, id: &str, extra: Option<(&str, &str)>) -> Result<String, SubsonicError> {
        let salt = self.salt.clone().unwrap_or_else(random_salt);
        let mut url = reqwest::Url::parse(&format!("{base}/rest/{endpoint}", base = self.base_url))
            .map_err(|e| SubsonicError::Malformed(format!("invalid endpoint URL: {e}")))?;
        for (k, v) in self.signed_params(&salt) {
            url.query_pairs_mut().append_pair(k, &v);
        }
        url.query_pairs_mut().append_pair("id", id);
        if let Some((k, v)) = extra {
            url.query_pairs_mut().append_pair(k, v);
        }
        Ok(url.to_string())
    }
}
