//! Play statistics (MusicBee's "Statistics"): plays per track and a recent list.
//!
//! Stored app-side in `stats.json` with 0600 permissions. Keyed by the track
//! path, so nothing depends on the server and no audio file or tag is touched.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const RECENT_LIMIT: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TrackStat {
    pub plays: u32,
    /// Unix milliseconds of the last play.
    pub last_played: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RecentPlay {
    pub path: String,
    pub title: String,
    pub artist: String,
    /// Unix milliseconds.
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct HistoryFile {
    #[serde(default)]
    tracks: BTreeMap<String, TrackStat>,
    #[serde(default)]
    recent: Vec<RecentPlay>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathStat {
    pub path: String,
    pub plays: u32,
    pub last_played: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StatsSummary {
    pub total_plays: u32,
    /// Most played first (ties: most recent first).
    pub tracks: Vec<PathStat>,
    /// Newest first.
    pub recent: Vec<RecentPlay>,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn read(path: &Path) -> HistoryFile {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<HistoryFile>(&text).ok())
        .unwrap_or_default()
}

/// Count one play of `track_path` and remember it in the recent list.
pub fn record(path: &Path, track_path: &str, title: &str, artist: &str) -> Result<(), String> {
    let track_path = track_path.trim();
    if track_path.is_empty() {
        return Err("track path is empty".into());
    }
    let mut file = read(path);
    let at = now_millis();
    let stat = file.tracks.entry(track_path.to_owned()).or_default();
    stat.plays = stat.plays.saturating_add(1);
    stat.last_played = at;
    file.recent.push(RecentPlay {
        path: track_path.to_owned(),
        title: title.trim().to_owned(),
        artist: artist.trim().to_owned(),
        at,
    });
    if file.recent.len() > RECENT_LIMIT {
        let drop = file.recent.len() - RECENT_LIMIT;
        file.recent.drain(0..drop);
    }
    write(path, &file)
}

pub fn summary(path: &Path) -> StatsSummary {
    let file = read(path);
    let mut tracks: Vec<PathStat> = file
        .tracks
        .iter()
        .map(|(path, stat)| PathStat {
            path: path.clone(),
            plays: stat.plays,
            last_played: stat.last_played,
        })
        .collect();
    tracks.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| b.last_played.cmp(&a.last_played)));
    let total_plays = tracks.iter().map(|t| t.plays).sum();
    let mut recent = file.recent;
    recent.reverse();
    StatsSummary {
        total_plays,
        tracks,
        recent,
    }
}

/// Wipe the statistics (MusicBee's "reset statistics").
pub fn clear(path: &Path) -> Result<(), String> {
    if path.exists() {
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn write(path: &Path, file: &HistoryFile) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "stats path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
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

    #[test]
    fn counts_plays_and_sorts_by_most_played() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.json");
        assert_eq!(summary(&path).total_plays, 0);

        record(&path, "/m/a.mp3", "A", "Artist").unwrap();
        record(&path, "/m/b.mp3", "B", "Artist").unwrap();
        record(&path, "/m/a.mp3", "A", "Artist").unwrap();

        let summary = summary(&path);
        assert_eq!(summary.total_plays, 3);
        assert_eq!(summary.tracks[0].path, "/m/a.mp3");
        assert_eq!(summary.tracks[0].plays, 2);
        assert_eq!(summary.tracks[1].plays, 1);
        assert_eq!(summary.recent.len(), 3);
        assert_eq!(summary.recent[0].title, "A", "newest first");
    }

    #[test]
    fn recent_list_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.json");
        for i in 0..(RECENT_LIMIT + 5) {
            record(&path, &format!("/m/{i}.mp3"), "t", "a").unwrap();
        }
        let summary = summary(&path);
        assert_eq!(summary.recent.len(), RECENT_LIMIT);
        assert_eq!(summary.recent[0].path, format!("/m/{}.mp3", RECENT_LIMIT + 4));
    }

    #[test]
    fn stores_with_0600_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.json");
        record(&path, "/m/a.mp3", "A", "x").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        clear(&path).unwrap();
        assert_eq!(summary(&path).total_plays, 0);
        // clearing again is a no-op
        clear(&path).unwrap();
    }

    #[test]
    fn rejects_an_empty_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.json");
        assert!(record(&path, "  ", "t", "a").is_err());
        assert_eq!(summary(&path).total_plays, 0);
    }
}
