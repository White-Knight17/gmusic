//! Local playlists: persisted JSON next to the app config.
//!
//! One playlist records the playback mode it was captured in (local paths vs
//! server song ids) so the frontend can replay it with the right pipeline.

use crate::library::LocalTrack;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalTrackRef {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    #[serde(default)]
    pub duration: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum PlaylistMode {
    Local,
    Server,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalPlaylist {
    pub id: String,
    pub name: String,
    pub mode: PlaylistMode,
    pub tracks: Vec<LocalTrackRef>,
}

/// All persisted local playlists (the whole file is one array).
pub fn load_all(path: &Path) -> Vec<LocalPlaylist> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Append a playlist with a freshly generated unique id.
pub fn save(
    path: &Path,
    name: &str,
    mode: PlaylistMode,
    tracks: Vec<LocalTrackRef>,
) -> Result<LocalPlaylist, String> {
    let trimmed = name.trim().to_owned();
    if trimmed.is_empty() {
        return Err("playlist name is empty".into());
    }
    let mut all = load_all(path);
    let playlist = LocalPlaylist {
        id: new_id(),
        name: trimmed,
        mode,
        tracks,
    };
    all.push(playlist.clone());
    let parent = path
        .parent()
        .ok_or_else(|| "playlists path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())?;
    Ok(playlist)
}

/// Append tracks to an existing playlist (MusicBee "add to playlist").
pub fn append(path: &Path, id: &str, tracks: Vec<LocalTrackRef>) -> Result<LocalPlaylist, String> {
    let mut all = load_all(path);
    let Some(playlist) = all.iter_mut().find(|p| p.id == id) else {
        return Err("playlist not found".into());
    };
    playlist.tracks.extend(tracks);
    let updated = playlist.clone();
    persist(path, &all)?;
    Ok(updated)
}

fn persist(path: &Path, all: &[LocalPlaylist]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(all).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

/// Rename a local playlist by id.
pub fn rename(path: &Path, id: &str, name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("playlist name is empty".into());
    }
    let mut all = load_all(path);
    let Some(pl) = all.iter_mut().find(|p| p.id == id) else {
        return Err("playlist not found".into());
    };
    pl.name = trimmed.to_owned();
    let json = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())?;
    Ok(())
}

/// Remove one track by index from a local playlist.
pub fn remove_track(path: &Path, id: &str, index: usize) -> Result<(), String> {
    let mut all = load_all(path);
    let Some(pl) = all.iter_mut().find(|p| p.id == id) else {
        return Err("playlist not found".into());
    };
    if index >= pl.tracks.len() {
        return Err("track index out of range".into());
    }
    pl.tracks.remove(index);
    let json = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())?;
    Ok(())
}

/// Delete by id; reports true when something was removed.
pub fn delete(path: &Path, id: &str) -> Result<bool, String> {
    let mut all = load_all(path);
    let before = all.len();
    all.retain(|p| p.id != id);
    if all.len() == before {
        return Ok(false);
    }
    let json = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())?;
    Ok(true)
}

fn new_id() -> String {
    hex::encode(rand::rng().random::<[u8; 8]>())
}

/// A tag-condition rule for smart playlists (all rules combine with AND).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SmartRule {
    /// One of: title | artist | album | genre | album_artist | year | track |
    /// rating.
    pub field: String,
    /// One of: contains | equals | gte | lte. `rating` is numeric, so `gte`,
    /// `lte` and `equals` compare stars (an unrated track is 0).
    pub op: String,
    pub value: String,
}

impl SmartRule {
    /// `rating` is the stored stars for this track (0 = unrated). It arrives as
    /// a parameter because ratings live in the `ratings` table, not in the
    /// tags, so a [`LocalTrack`] never carries it.
    pub fn matches(&self, track: &LocalTrack, rating: u8) -> bool {
        let field_value: String = match self.field.as_str() {
            "title" => track.title.clone(),
            "artist" => track.artist.clone().unwrap_or_default(),
            "album" => track.album.clone().unwrap_or_default(),
            "genre" => track.genre.clone().unwrap_or_default(),
            "album_artist" => track.album_artist.clone().unwrap_or_default(),
            "year" => track.year.map(|y| y.to_string()).unwrap_or_default(),
            "track" => track.track.map(|t| t.to_string()).unwrap_or_default(),
            "rating" => rating.to_string(),
            _ => String::new(),
        };
        let needle = self.value.trim().to_lowercase();
        match self.op.as_str() {
            "equals" => field_value.to_lowercase() == needle,
            "gte" => field_value
                .parse::<u32>()
                .ok()
                .zip(needle.parse::<u32>().ok())
                .map(|(a, b)| a >= b)
                .unwrap_or(false),
            "lte" => field_value
                .parse::<u32>()
                .ok()
                .zip(needle.parse::<u32>().ok())
                .map(|(a, b)| a <= b)
                .unwrap_or(false),
            // default: contains
            _ => field_value.to_lowercase().contains(&needle),
        }
    }
}

/// Evaluate rules + free-text filter over a track list, then sort by key.
///
/// `ratings` is the app-side stars keyed by path, already loaded once by the
/// caller (`ratings::load`): the catalog row has no stars of its own, and a
/// query per rule would be the per-track query this exists to avoid.
pub fn evaluate_smart(
    tracks: Vec<LocalTrack>,
    ratings: &BTreeMap<String, u8>,
    filter: &str,
    rules: &[SmartRule],
    sort_key: &str,
    sort_asc: bool,
) -> Vec<LocalTrack> {
    let needle = filter.trim().to_lowercase();
    let mut rows: Vec<LocalTrack> = tracks
        .into_iter()
        .filter(|t| {
            if !needle.is_empty() {
                let hay = format!(
                    "{} {} {} {}",
                    t.title,
                    t.artist.clone().unwrap_or_default(),
                    t.album.clone().unwrap_or_default(),
                    t.path
                )
                .to_lowercase();
                if !hay.contains(&needle) {
                    return false;
                }
            }
            rules
                .iter()
                .all(|rule| rule.matches(t, ratings.get(&t.path).copied().unwrap_or(0)))
        })
        .collect();
    rows.sort_by(|a, b| {
        let key = |t: &LocalTrack| -> String {
            match sort_key {
                "artist" => t.artist.clone().unwrap_or_default(),
                "album" => t.album.clone().unwrap_or_default(),
                "duration" => format!("{:010}", t.duration),
                _ => t.title.clone(),
            }
        };
        let cmp = key(a).to_lowercase().cmp(&key(b).to_lowercase());
        if sort_asc { cmp } else { cmp.reverse() }
    });
    rows
}


#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SmartPlaylist {
    pub id: String,
    pub name: String,
    pub filter: String,
    pub sort_key: String,
    pub sort_asc: bool,
    /// Tag conditions (all AND). Empty = text filter only.
    #[serde(default)]
    pub rules: Vec<SmartRule>,
}

pub fn load_smart(path: &Path) -> Vec<SmartPlaylist> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_smart(
    path: &Path,
    name: &str,
    filter: &str,
    sort_key: &str,
    sort_asc: bool,
    rules: Vec<SmartRule>,
) -> Result<SmartPlaylist, String> {
    let trimmed = name.trim().to_owned();
    if trimmed.is_empty() {
        return Err("smart playlist name is empty".into());
    }
    if filter.trim().is_empty() {
        return Err("smart playlist filter is empty".into());
    }
    let mut all = load_smart(path);
    let smart = SmartPlaylist {
        id: new_id(),
        name: trimmed,
        filter: filter.trim().to_owned(),
        sort_key: sort_key.to_owned(),
        sort_asc,
        rules,
    };
    all.push(smart.clone());
    write_smart(path, &all)?;
    Ok(smart)
}

/// Persist the smart-playlist array with the same 0600 hygiene as config.json.
fn write_smart(path: &Path, all: &[SmartPlaylist]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "smart playlist path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(all).map_err(|e| e.to_string())?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

/// Update an existing smart playlist in place; the id is preserved.
pub fn update_smart(
    path: &Path,
    id: &str,
    name: &str,
    filter: &str,
    sort_key: &str,
    sort_asc: bool,
    rules: Vec<SmartRule>,
) -> Result<SmartPlaylist, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("smart playlist name is empty".into());
    }
    let trimmed_filter = filter.trim();
    if trimmed_filter.is_empty() {
        return Err("smart playlist filter is empty".into());
    }
    let mut all = load_smart(path);
    let Some(pl) = all.iter_mut().find(|p| p.id == id) else {
        return Err("smart playlist not found".into());
    };
    pl.name = trimmed.to_owned();
    pl.filter = trimmed_filter.to_owned();
    pl.sort_key = sort_key.to_owned();
    pl.sort_asc = sort_asc;
    pl.rules = rules;
    let updated = pl.clone();
    write_smart(path, &all)?;
    Ok(updated)
}

pub fn delete_smart(path: &Path, id: &str) -> Result<bool, String> {
    let mut all = load_smart(path);
    let before = all.len();
    all.retain(|p| p.id != id);
    if all.len() == before {
        return Ok(false);
    }
    write_smart(path, &all)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_playlist_roundtrip_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("smart.json");
        let saved = save_smart(&path, "Soundtracks", "soundtrack", "title", true, vec![]).unwrap();
        assert_eq!(saved.filter, "soundtrack");
        let all = load_smart(&path);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].sort_key, "title");
        assert!(delete_smart(&path, &saved.id).unwrap());
        assert!(load_smart(&path).is_empty());
        assert!(!delete_smart(&path, &saved.id).unwrap());
        // validation
        assert!(save_smart(&path, "  ", "x", "title", true, vec![]).is_err());
        assert!(save_smart(&path, "ok", "  ", "title", true, vec![]).is_err());
    }

    #[test]
    fn update_smart_tightens_an_existing_file_to_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("smart.json");
        let saved = save_smart(&path, "N", "rock", "title", true, vec![]).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        update_smart(&path, &saved.id, "N2", "jazz", "title", true, vec![]).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(load_smart(&path).len(), 1);
    }

    #[test]
    fn update_smart_keeps_id_and_replaces_every_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("smart.json");
        let saved = save_smart(&path, "Old name", "rock", "title", true, vec![]).unwrap();

        let rules = vec![SmartRule { field: "genre".into(), op: "equals".into(), value: "Jazz".into() }];
        let updated = update_smart(&path, &saved.id, "  New name  ", " jazz ", "artist", false, rules)
            .unwrap();

        assert_eq!(updated.id, saved.id);
        assert_eq!(updated.name, "New name");
        assert_eq!(updated.filter, "jazz");
        assert_eq!(updated.sort_key, "artist");
        assert!(!updated.sort_asc);
        assert_eq!(updated.rules.len(), 1);

        let all = load_smart(&path);
        assert_eq!(all.len(), 1, "update must not append a copy");
        assert_eq!(all[0], updated);

        // validation + missing id
        assert!(update_smart(&path, "missing", "X", "jazz", "title", true, vec![]).is_err());
        assert!(update_smart(&path, &saved.id, "  ", "jazz", "title", true, vec![]).is_err());
        assert!(update_smart(&path, &saved.id, "X", "  ", "title", true, vec![]).is_err());
    }

    #[test]
    fn smart_rules_evaluate_with_and_semantics() {
        let mk = |title: &str, genre: Option<&str>, year: Option<u32>| LocalTrack {
            path: format!("/m/{title}.flac"),
            title: title.into(),
            artist: Some("A".into()),
            album: Some("Alb".into()),
            duration: 100,
            track: Some(1),
            year,
            genre: genre.map(str::to_owned),
            album_artist: None,
            replay_gain: None,
            album_replay_gain: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
        };
        let tracks = vec![
            mk("One", Some("Soundtrack"), Some(2024)),
            mk("Two", Some("Soundtrack"), Some(2019)),
            mk("Three", Some("Metal"), Some(2024)),
        ];
        let rules = vec![
            SmartRule { field: "genre".into(), op: "equals".into(), value: "Soundtrack".into() },
            SmartRule { field: "year".into(), op: "gte".into(), value: "2020".into() },
        ];
        let out = evaluate_smart(tracks, &BTreeMap::new(), "", &rules, "title", true);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "One");
    }

    /// S1: a rating rule reads the stars the `ratings` table stores for the
    /// path. The map is loaded once for the whole playlist (not per rule and
    /// not per track), which is exactly what `run_smart_playlist` hands in.
    #[test]
    fn a_rating_rule_filters_by_the_stars_stored_for_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("library.db");
        crate::ratings::set_rating(&db, "/m/five.flac", 5).unwrap();
        crate::ratings::set_rating(&db, "/m/three.flac", 3).unwrap();
        let ratings = crate::ratings::load(&db);

        let mk = |path: &str| LocalTrack {
            path: path.into(),
            title: path.into(),
            artist: Some("A".into()),
            album: Some("Alb".into()),
            duration: 100,
            track: Some(1),
            year: Some(2020),
            genre: None,
            album_artist: None,
            replay_gain: None,
            album_replay_gain: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
        };
        let tracks = || {
            vec![
                mk("/m/five.flac"),
                mk("/m/three.flac"),
                mk("/m/unrated.flac"),
            ]
        };
        let rule = |op: &str, value: &str| SmartRule {
            field: "rating".into(),
            op: op.into(),
            value: value.into(),
        };
        let paths = |rules: Vec<SmartRule>| {
            evaluate_smart(tracks(), &ratings, "", &rules, "title", true)
                .into_iter()
                .map(|t| t.path)
                .collect::<Vec<_>>()
        };

        assert_eq!(paths(vec![rule("gte", "4")]), vec!["/m/five.flac"]);
        assert_eq!(paths(vec![rule("equals", "3")]), vec!["/m/three.flac"]);
        // Unrated is 0 stars, so `<=` takes it in and a positive floor leaves
        // it out.
        let below = paths(vec![rule("lte", "3")]);
        assert_eq!(below.len(), 2);
        assert!(below.contains(&"/m/three.flac".to_string()));
        assert!(below.contains(&"/m/unrated.flac".to_string()));
        assert!(!paths(vec![rule("gte", "1")]).contains(&"/m/unrated.flac".to_string()));
    }

    fn sample_track(id: &str) -> LocalTrackRef {
        LocalTrackRef {
            id: id.into(),
            title: format!("Track {id}"),
            artist: Some("Artist".into()),
            duration: 200,
        }
    }

    #[test]
    fn save_then_load_roundtrip_with_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");

        save(&path, "Road", PlaylistMode::Local, vec![sample_track("a.mp3")]).unwrap();
        save(&path, "Nitely", PlaylistMode::Server, vec![sample_track("30")]).unwrap();

        let all = load_all(&path);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "Road");
        assert_eq!(all[0].mode, PlaylistMode::Local);
        assert_eq!(all[1].tracks[0].id, "30");
        // distinct generated ids
        assert_ne!(all[0].id, all[1].id);
        // file mode must hold secrets-level parity with config.json
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn remove_track_by_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        let pl = save(&path, "List", PlaylistMode::Local, vec![sample_track("a"), sample_track("b")]).unwrap();
        remove_track(&path, &pl.id, 0).unwrap();
        let all = load_all(&path);
        assert_eq!(all[0].tracks.len(), 1);
        assert_eq!(all[0].tracks[0].id, "b");
        assert!(remove_track(&path, &pl.id, 5).is_err());
    }

    #[test]
    fn load_missing_file_returns_empty_vec() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_all(&dir.path().join("none.json")).is_empty());
    }

    #[test]
    fn delete_removes_only_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        let keep = save(&path, "Keep", PlaylistMode::Local, vec![sample_track("x")]).unwrap();
        let gone = save(&path, "Gone", PlaylistMode::Local, vec![sample_track("y")]).unwrap();

        let removed = delete(&path, &gone.id).unwrap();
        assert!(removed);
        let all = load_all(&path);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, keep.id);

        // deleting again is a clean no-op
        assert!(!delete(&path, &gone.id).unwrap());
    }
}
