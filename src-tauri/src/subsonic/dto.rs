//! Serde models and conversions for the Subsonic / OpenSubsonic API.

use serde::{Deserialize, Serialize};

// ---- serde models (MVP subset) ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicFolder {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InternetRadioStation {
    pub id: String,
    pub name: String,
    #[serde(rename = "streamUrl")]
    pub stream_url: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub id: String,
    pub name: String,
    #[serde(rename = "songCount", default)]
    pub song_count: u32,
    #[serde(default)]
    pub duration: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    /// Subsonic spells the array singular: `entry`.
    #[serde(rename = "entry", default)]
    pub entries: Vec<Song>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ArtistsResponse {
    #[serde(default)]
    pub artists: Vec<Artist>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Artist {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    /// Some servers send explicit `"title": null` with the display name in
    /// `name`. Parsing goes through `parse_album` (Value-level) so the null
    /// is tolerated; `title` falls back to `name`.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: Option<String>,
    /// Wire key is `coverArt`; IPC responses use the snake_case DTO below.
    #[serde(rename = "coverArt", default)]
    pub cover_art: Option<String>,
    /// Subsonic spells the array singular: `song`, not `songs`.
    #[serde(rename = "song", default)]
    pub songs: Vec<Song>,
}

/// Tolerant album parse at item scope: the field-level deserializer cannot
/// see sibling keys (title:null must fall back to name).
pub fn parse_album(value: serde_json::Value) -> Option<Album> {
    Some(Album {
        id: value.get("id")?.as_str()?.to_owned(),
        title: value
            .get("title")
            .and_then(|t| t.as_str())
            .or_else(|| value.get("name").and_then(|n| n.as_str()))
            .unwrap_or_default()
            .to_owned(),
        artist: value
            .get("artist")
            .and_then(|a| a.as_str())
            .map(|a| a.to_owned()),
        cover_art: value
            .get("coverArt")
            .and_then(|c| c.as_str())
            .map(|c| c.to_owned()),
        songs: value
            .get("song")
            .and_then(|s| s.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|s| serde_json::from_value::<Song>(s.clone()).ok())
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// IPC surface: snake_case keys the Angular side expects. Wire renames must
/// NOT leak into this direction (they broke the album view: `song`/`coverArt`
/// vs the frontend's `songs`/`cover_art`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumDto {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub cover_art: Option<String>,
    pub songs: Vec<Song>,
}

impl From<Album> for AlbumDto {
    fn from(a: Album) -> Self {
        AlbumDto {
            id: a.id,
            title: a.title,
            artist: a.artist,
            cover_art: a.cover_art,
            songs: a.songs,
        }
    }
}

/// Playlist summaries the same way (wire `songCount` -> IPC `song_count`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistSummaryDto {
    pub id: String,
    pub name: String,
    pub song_count: u32,
    pub duration: u32,
}

impl From<PlaylistSummary> for PlaylistSummaryDto {
    fn from(p: PlaylistSummary) -> Self {
        PlaylistSummaryDto {
            id: p.id,
            name: p.name,
            song_count: p.song_count,
            duration: p.duration,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistDto {
    pub id: String,
    pub name: String,
    pub entries: Vec<Song>,
}

impl From<Playlist> for PlaylistDto {
    fn from(p: Playlist) -> Self {
        PlaylistDto {
            id: p.id,
            name: p.name,
            entries: p.entries,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub year: Option<u32>,
    /// Server cover id: the UI resolves it to a signed URL when it paints.
    #[serde(rename = "coverArt", default)]
    pub cover_art: Option<String>,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub track: Option<u32>,
    #[serde(rename = "discNumber", default)]
    pub disc_number: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SearchResult3 {
    #[serde(default)]
    pub artist: Vec<Artist>,
    #[serde(default)]
    pub album: Vec<Album>,
    #[serde(default)]
    pub song: Vec<Song>,
}
