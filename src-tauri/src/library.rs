//! Local music library scan (MusicBee-style local-first playback).
//!
//! Scans a folder tree for audio files and extracts tags. Tags are a bonus —
//! filename is the fallback, so files without metadata still appear.

use lofty::prelude::*;
use lofty::tag::TagType;
use serde::{Deserialize, Serialize};
use crate::library_db::{CatalogEntry, LibraryDb, RecordedDir, RecordedRoot, Stamp};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Audio extensions accepted in folder scans. Symphonia covers all except
/// opus-like containers we list anyway so decode failures surface per-file
/// (graceful) instead of hiding the track.
const SUPPORTED_EXTENSIONS: [&str; 20] = [
    "mp3", "flac", "wav", "ogg", "oga", "opus", "m4a", "m4b", "aac", "aiff", "aif", "alac",
    "caf", "mka", "wma", "ape", "ofr", "tta", "spx", "mpc",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalTrack {
    pub path: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Seconds; 0 when unknown.
    pub duration: u32,
    #[serde(default)]
    pub track: Option<u32>,
    #[serde(default)]
    pub year: Option<u32>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub album_artist: Option<String>,
    /// ReplayGain track gain in dB when tagged (e.g. -7.53).
    #[serde(default)]
    pub replay_gain: Option<f32>,
    /// ReplayGain album gain in dB (album mode uses this for every track).
    #[serde(default)]
    pub album_replay_gain: Option<f32>,
    /// Disc number for multi-disc albums.
    #[serde(default)]
    pub disc: Option<u32>,
    #[serde(default)]
    pub track_total: Option<u32>,
    #[serde(default)]
    pub disc_total: Option<u32>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub composer: Option<String>,
    #[serde(default)]
    pub conductor: Option<String>,
    #[serde(default)]
    pub comments: Option<String>,
    #[serde(default)]
    pub grouping: Option<String>,
}

/// The three sort tags a file can carry (S8), as [`read_tags`] reads them.
///
/// They are the file's own answer to "sort this artist as …" — the values the
/// dialog's Orden tab writes under the file's sort keys (`TITLESORT` on Vorbis,
/// `TSOT` on ID3v2, `sonm` on MP4) — and the catalog honours them instead of the
/// key it derives from the displayed value.
///
/// They travel beside [`LocalTrack`] and not inside it on purpose: the sort tags
/// are an input to the ordering columns only, never a column of their own, and
/// every other `LocalTrack` producer (organize, device sync, playlists) has no
/// answer for them. An empty field means "derive the key from the value", which
/// is the rule that leaves the ordering of every file without them untouched.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortTags {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
}

/// True when the file name starts with `.`.
///
/// The cover writer stages its work as a hidden sibling (`.song.gmusic-*.mp3`
/// next to `song.mp3`), so a crash can leave one behind. A hidden name is
/// never a library track: indexing it would put a phantom copy of the song in
/// the library and let the next scan play the stale tag.
fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}

pub(crate) fn is_supported(path: &Path) -> bool {
    if is_hidden(path) {
        return false;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Title from tags first, filename fallback (stem without extension).
fn fallback_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned()
}

fn read_tags(path: &Path) -> LocalTrack {
    read_tags_with_sort(path).0
}

/// The three sort values one file carries (S8), for the dialog's Orden tab.
///
/// The tab has to show the override the file already carries: a value it cannot
/// see is one the user can neither recognise nor remove, and a blank box that
/// means "leave it alone" turns an invisible override into one that can only be
/// deleted by typing something and erasing it. So the dialog asks this file's
/// own tags and seeds the three boxes with the answer.
///
/// Only [`SortTags`] is answered — the very values [`read_tags_with_sort`] feeds
/// the catalog — and the derived keys (`sort_title`/`sort_artist`/`sort_album`)
/// are deliberately **not** included: "absent" is what tells the dialog the file
/// has no override and the catalog keeps deriving the key from the visible
/// value. A file whose tag cannot be read answers the default, exactly as the
/// scan sees it, so one unreadable tag never turns opening the dialog into an
/// error; a path that is not a file is refused, because an empty answer must
/// mean "no override here", never "this dialog lost its file".
pub fn sort_tags(path: &Path) -> Result<SortTags, String> {
    if !path.is_file() {
        return Err(format!("'{}' is not a file", path.display()));
    }
    Ok(read_tags_with_sort(path).1)
}

/// Read one file's tags: the catalog row plus the sort tags it carries.
///
/// The two answers come from the same read on purpose — a second parse per file
/// would double the cost of a scan for values only the catalog needs.
fn read_tags_with_sort(path: &Path) -> (LocalTrack, SortTags) {
    let path_str = path.to_string_lossy().to_string();
    let mut track = LocalTrack {
        path: path_str.clone(),
        title: fallback_title(path),
        artist: None,
        album: None,
        duration: 0,
        track: None,
        year: None,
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
    let mut sort = SortTags::default();

    match lofty::read_from_path(path) {
        Ok(file) => {
            let tag = file.primary_tag().or_else(|| file.first_tag());
            if let Some(tag) = tag {
                if let Some(title) = tag.title()
                    && !title.trim().is_empty() {
                        track.title = title.trim().to_owned();
                    }
                track.artist = tag.artist().as_deref().map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned);
                track.album = tag.album().as_deref().map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned);
                track.genre = tag.genre().as_deref().map(str::trim).filter(|g| !g.is_empty()).map(str::to_owned);
                track.album_artist = tag
                    .get_string(&ItemKey::AlbumArtist)
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .map(str::to_owned);
                track.track = tag.track();
                track.year = tag.year();
                track.replay_gain = tag
                    .get_string(&ItemKey::ReplayGainTrackGain)
                    .and_then(parse_replay_gain_db);
                track.track_total = tag.track_total();
                track.disc_total = tag.disk_total();
                let text = |key: ItemKey| {
                    tag.get_string(&key)
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                };
                // The sello: `PUBLISHER` on Vorbis, and on ID3v2 the editor
                // writes `ItemKey::Publisher`, which lofty stores in the `TPUB`
                // frame and answers back as `ItemKey::Label`. Reading only
                // `Publisher` showed the field empty right after the dialog
                // saved it, so the value could not be seen or cleared.
                //
                // That `Label` fallback is ID3v2's alias alone — the same
                // per-format reasoning as `tags_editor::is_fixed_item`. On
                // Vorbis the sello is `PUBLISHER` and `LABEL` is a different
                // item the Etiquetas tab edits; MP4 has no publisher mapping
                // at all. Answering `Label` there made the read and the clear
                // disagree: a FLAC with a `LABEL` item read as the sello, a
                // clear reported success without removing anything, and the
                // old value came back on the next read.
                let label_is_the_sello = tag.tag_type() == TagType::Id3v2;
                track.publisher = text(ItemKey::Publisher).or_else(|| {
                    if label_is_the_sello {
                        text(ItemKey::Label)
                    } else {
                        None
                    }
                });
                track.composer = text(ItemKey::Composer);
                track.conductor = text(ItemKey::Conductor);
                track.comments = text(ItemKey::Comment);
                track.grouping = text(ItemKey::ContentGroup);
                // The Orden values (S8): a blank tag is read as "no override",
                // so the derived key is what the catalog keeps using.
                sort.title = text(ItemKey::TrackTitleSortOrder);
                sort.artist = text(ItemKey::TrackArtistSortOrder);
                sort.album = text(ItemKey::AlbumTitleSortOrder);
                track.album_replay_gain = tag
                    .get_string(&ItemKey::ReplayGainAlbumGain)
                    .and_then(parse_replay_gain_db);
                track.disc = tag.disk();
            }
            track.duration = file.properties().duration().as_secs() as u32;
        }
        Err(_) => {
            // Untagged/corrupt metadata: keep the filename fallback entry.
        }
    }
    (track, sort)
}

/// Snapshot of a running scan, shared with the UI over IPC.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanProgress {
    pub running: bool,
    pub scanned: usize,
    pub total: usize,
    /// True while the walk is still finding files: `total` is a running count,
    /// not the final one, and `scanned` is still zero.
    pub counting: bool,
    /// Unreadable directories skipped during the walk (never whole-scan fatal).
    pub failed: usize,
    /// Files whose tags came from the on-disk cache instead of being read.
    pub reused: usize,
    /// File currently being read, for the "Scaning…" banner.
    pub current: String,
    pub finished: bool,
}


/// One-time bridge from the old JSON cache to the database: importing it means
/// the first start after the switch does not re-read every tag. The JSON file
/// is renamed, not deleted, so a bad import is recoverable by hand.
fn migrate_legacy_json(db_path: &Path) {
    let Some(dir) = db_path.parent() else {
        return;
    };
    let legacy = dir.join("library_cache.json");
    if !legacy.is_file() || db_path.exists() {
        return;
    }
    let Some(cache) = load_cache(&legacy) else {
        return;
    };
    let Ok(mut db) = LibraryDb::open(db_path) else {
        return;
    };
    if db.import_legacy(&cache.entries).is_ok() {
        let _ = std::fs::rename(&legacy, dir.join("library_cache.json.migrated"));
    }
}

/// What a scan pass decided to do.
///
/// The distinction is the whole point of the startup quick check: `Unchanged`
/// means the tree was compared directory by directory and the rows already in
/// the database are the answer; `Full` means the disk was walked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanOutcome {
    /// Nothing changed since the last full scan: the walk was skipped and the
    /// catalog served the rows it already had.
    Unchanged { tracks: usize },
    /// The disk was walked; `read` files had their tags read, `reused` were
    /// answered by the catalog.
    Full {
        tracks: usize,
        read: usize,
        reused: usize,
    },
}

/// Whether a pass may answer from the recorded directory set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    /// App start: the quick check may skip the walk (S1).
    Startup,
    /// A scan the user asked for: always walk (S3). Rewriting or re-tagging a
    /// file in place keeps its directory's mtime, so nothing but a full pass
    /// picks that up.
    Full,
}

impl ScanMode {
    /// Only an explicitly requested pass may delete rows (S4 / V3).
    ///
    /// Deleting is the one write that cannot be undone by another scan, so it
    /// is not decided by what the walk looks like — a start that met every
    /// condition would still be deleting a library nobody asked it to touch.
    /// [`prune_rows`] is the only caller of `remove_missing` and it asks this.
    fn may_delete(self) -> bool {
        matches!(self, ScanMode::Full)
    }
}

/// The canonical **spelling** of a configured root: the same folder the user
/// configured, minus what is provably the same spelling.
///
/// Every path comparison in the scan uses this form: the walk's starting point,
/// the `dirs`/`roots` keys, the guard's per-directory device check and
/// `count_under`. A doubled separator, a `.` segment or a `..` segment name the
/// same folder, so they have to become the same key: otherwise one file is
/// walked twice (two rows, one file) and the recorded identity belongs to a
/// spelling the disk never had.
///
/// It is deliberately **lexical**: a music folder configured through a symlink
/// keeps the path it was configured with. `std::fs::canonicalize` would resolve
/// the link, and this key is what `tracks` and `ratings` are keyed by, so
/// renaming it under an existing library orphans the user's stars — the one
/// thing no rescan can rebuild (`docs/DB-MIGRATIONS.md`). Identity does not need
/// the resolution: a mount is recognised by its recorded `dev`.
///
/// One extra separator is not cosmetic — `count_under(".../disk/")` builds the
/// prefix `.../disk//`, which matches no row, so the guard reads "the folder is
/// empty and the catalog knows nothing about it" and lets the prune run while
/// the disk is merely unmounted. `config.json` can be hand-edited, so the form
/// is established on the way in (`add_local_folder`) and again on every read.
pub(crate) fn normalize_root(root: &str) -> String {
    let trimmed = root.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let absolute = trimmed.starts_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in trimmed.split('/') {
        match segment {
            // A doubled separator, and the `.` that names this same folder.
            "" | "." => {}
            // `..` goes back one segment; above the root an absolute path stays
            // at the root, which is what the kernel does with it.
            ".." => {
                if segments.last().is_some_and(|last| *last != "..") {
                    segments.pop();
                } else if !absolute {
                    segments.push("..");
                }
            }
            other => segments.push(other),
        }
    }
    let joined = segments.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_owned()
    } else {
        joined
    }
}

/// [`normalize_root`] over a configured root list, with empty entries dropped
/// and duplicates collapsed: the same folder spelled two ways is one root.
fn normalize_roots(roots: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(roots.len());
    for root in roots {
        let root = normalize_root(root);
        if root.is_empty() || out.contains(&root) {
            continue;
        }
        out.push(root);
    }
    out
}

/// Identity of a directory as the quick check sees it: when its entries were
/// last listed, and which filesystem they are on.
///
/// `None` when the path is missing, is no longer a directory, or carries no
/// usable mtime. The quick check reads that as "cannot answer, walk instead".
fn dir_state(path: &Path) -> Option<RecordedDir> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_dir() {
        return None;
    }
    let nanos = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(RecordedDir {
        mtime_ns: i64::try_from(nanos).ok()?,
        dev: meta.dev(),
    })
}

/// `mtime` of a directory in nanoseconds since the epoch. Tests only: the scan
/// itself compares the whole [`RecordedDir`] identity, device included.
#[cfg(test)]
fn dir_mtime_ns(path: &Path) -> Option<i64> {
    dir_state(path).map(|state| state.mtime_ns)
}

/// The live scan state: the worker writes progress and the finished tracks;
/// the UI reads a cheap snapshot without blocking the worker.
pub struct ScanControl {
    pub progress: Mutex<ScanProgress>,
    pub tracks: Mutex<Option<Arc<Vec<LocalTrack>>>>,
    pub cancel: AtomicBool,
    /// How many times this control actually walked the disk. The startup quick
    /// check has to answer a scan *without* one, and this is what makes that
    /// observable instead of inferred from timing.
    pub walks: AtomicUsize,
    /// True while a claimed pass is still deciding whether the recorded
    /// folders can answer it: the window in which a forced request upgrades
    /// the pending walk instead of spawning a second one.
    quick_window: AtomicBool,
    /// A scan the user asked for arrived during [`Self::quick_window`].
    force_wanted: AtomicBool,
}

impl ScanControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            progress: Mutex::new(ScanProgress::default()),
            tracks: Mutex::new(None),
            cancel: AtomicBool::new(false),
            walks: AtomicUsize::new(0),
            quick_window: AtomicBool::new(false),
            force_wanted: AtomicBool::new(false),
        })
    }

    pub fn snapshot(&self) -> ScanProgress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Decide one scan request against the live state: attach to the running
    /// pass, or claim the scan and walk with the caller's intent. The claim
    /// snapshot rides along so the caller reports *its* pass, not whatever the
    /// worker wrote after.
    ///
    /// The check and the claim are one lock acquisition on purpose: with a
    /// gap between them, two overlapping `start_scan` calls (the startup pass
    /// and the watcher) both saw an idle control, both claimed it, and the
    /// first finisher marked `running:false` while the other still walked —
    /// every reader took that live walk for a quick-check hit (the banner
    /// lied mid-scan and the user's forced scan was swallowed).
    pub fn begin(&self, force: bool) -> ScanBegin {
        let mut guard = self
            .progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.running {
            drop(guard);
            if force && self.quick_window.load(Ordering::SeqCst) {
                // A scan the user asked for while a startup pass is still
                // deciding: the walk must not be swallowed by a cache hit.
                self.force_wanted.store(true, Ordering::SeqCst);
            }
            return ScanBegin::Attach(self.snapshot());
        }
        // A forced request left pending by an earlier window is still the
        // user's assertion: it upgrades this claim instead of going unserved.
        let forced = force || self.force_wanted.swap(false, Ordering::SeqCst);
        let claimed = ScanProgress {
            running: true,
            ..Default::default()
        };
        *guard = claimed.clone();
        drop(guard);
        if forced {
            ScanBegin::Walk(ScanMode::Full, claimed)
        } else {
            self.quick_window.store(true, Ordering::SeqCst);
            ScanBegin::Walk(ScanMode::Startup, claimed)
        }
    }

    /// The startup owner asks this before it may answer from the recorded
    /// folders: a rescan requested during the check is the user's assertion
    /// (S3) and is never satisfied by a cache hit. Consumes the request.
    pub fn take_force_request(&self) -> bool {
        self.force_wanted.swap(false, Ordering::SeqCst)
    }

    /// Re-claim a scan the quick check already marked finished, for the one
    /// owner whose cache answer a forced request refused (R3-001): a walk may
    /// never run on an idle claim, or the next `begin` would hand a second
    /// caller the slot while this pass is mid-tree. Returns whether the
    /// claim was this caller's to take — `false` means another pass already
    /// owns the control and this one must not spawn.
    pub fn reclaim(&self) -> bool {
        let mut guard = self
            .progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.running {
            return false;
        }
        *guard = ScanProgress {
            running: true,
            ..Default::default()
        };
        true
    }

    /// Close the quick-check window: from here the tree is being walked (or
    /// the pass is over), so a later attach is served by the walk itself.
    pub fn close_quick_window(&self) {
        self.quick_window.store(false, Ordering::SeqCst);
    }
}

/// What [`ScanControl::begin`] decided about one scan request.
pub enum ScanBegin {
    /// A pass is already walking (or answering): report its snapshot and
    /// spawn nothing.
    Attach(ScanProgress),
    /// This caller owns the scan: walk with this mode and report the claim.
    Walk(ScanMode, ScanProgress),
}

/// The startup quick check: answer a scan from the rows already in the
/// database without touching the tree (S1).
///
/// It reads the recorded `dirs` set and `stat`s each recorded directory: no
/// `read_dir`, no per-file `stat`, no `read_tags`. It answers
/// `Some(ScanOutcome::Unchanged)` only when
///
/// - the set is non-empty (a database with no history must walk),
/// - every configured root is part of it (a folder the user just added has no
///   history, so it cannot be skipped),
/// - every recorded directory still lies under a configured root (a folder the
///   user removed from the configuration has to be pruned, and only a walk
///   prunes),
/// - every recorded directory still has the identical `mtime_ns` **and** sits
///   on the identical device.
///
/// The roots are normalized first ([`normalize_root`]), so a hand-edited
/// `.../disk/` matches the `.../disk` key the walk recorded.
///
/// The device is what catches an unmounted external disk: the mountpoint is
/// still there (empty) and its mtime can even match, but it now lives on the
/// parent's filesystem, so the tree behind that path is not the one recorded.
///
/// Accepted limitation (S3): rewriting or re-tagging a file **in place** keeps
/// its directory's mtime, so it is not detected here. The manual scan forces
/// the walk and fixes it; do not "fix" this by walking at startup.
///
/// On success the cached tracks and the finished progress are written too, so
/// the caller only has to return the outcome.
pub fn quick_check(
    roots: &[String],
    control: &Arc<ScanControl>,
    db_path: Option<&Path>,
) -> Option<ScanOutcome> {
    let roots = normalize_roots(roots);
    if roots.is_empty() {
        return None;
    }
    let db = LibraryDb::open(db_path?).ok()?;
    let recorded = db.dirs().ok()?;
    if recorded.is_empty() || roots.iter().any(|root| !recorded.contains_key(root)) {
        return None;
    }
    let root_paths: Vec<&Path> = roots.iter().map(Path::new).collect();
    for path in recorded.keys() {
        if !root_paths.iter().any(|root| Path::new(path).starts_with(root)) {
            eprintln!(
                "library scan: recorded directory is no longer in the configured folders, walking: {path}"
            );
            return None;
        }
    }
    for (path, recorded_state) in &recorded {
        if dir_state(Path::new(path)) != Some(*recorded_state) {
            return None;
        }
    }
    let tracks = db.all().ok()?;
    let count = tracks.len();
    *control.tracks.lock().ok()? = Some(Arc::new(tracks));
    finish_without_walk(control, count).ok()?;
    eprintln!("library scan: nothing changed, {count} tracks served from the database");
    Some(ScanOutcome::Unchanged { tracks: count })
}

/// Leave the control in the state a finished scan has, without ever answering
/// progress with `counting`: the walk never started, so the banner never shows.
fn finish_without_walk(control: &Arc<ScanControl>, tracks: usize) -> Result<(), String> {
    let mut progress = control.progress.lock().map_err(|_| "scan lock poisoned")?;
    progress.running = false;
    progress.counting = false;
    progress.finished = true;
    progress.total = tracks;
    progress.scanned = tracks;
    progress.reused = tracks;
    progress.current.clear();
    Ok(())
}

/// Walk every folder counting files first, then read tags one by one, updating
/// `control` as it goes. Unreadable directories and corrupt files are skipped
/// (counted as `failed`) instead of aborting the whole scan, so a single bad
/// file in a 15k library does not take the player down.
///
/// The walk reports what it found while it walks: on an external drive with a
/// large tree, counting alone takes long enough that a silent banner is
/// indistinguishable from a hang (reported on the 18k-track library).
///
/// `mode` is the caller's intent: [`ScanMode::Startup`] lets the recorded
/// directory set answer the pass without walking, [`ScanMode::Full`] always
/// walks (that is what a manual scan asks for).
pub fn scan_all_with_progress(
    roots: &[String],
    control: &Arc<ScanControl>,
    db_path: Option<&Path>,
    mode: ScanMode,
) -> Result<ScanOutcome, String> {
    {
        let mut progress = control.progress.lock().map_err(|_| "scan lock poisoned")?;
        progress.running = true;
        progress.counting = true;
        progress.total = 0;
        progress.scanned = 0;
        progress.failed = 0;
        progress.reused = 0;
        progress.finished = false;
    }

    if mode == ScanMode::Startup
        && let Some(outcome) = quick_check(roots, control, db_path)
    {
        return Ok(outcome);
    }

    // One canonical spelling for everything below: the walk, the `dirs` and
    // `roots` keys, the guard's prefix check and `count_under`.
    let roots = normalize_roots(roots);
    let walk = collect_audio_paths(&roots, control, |found| {
        // Cheap enough at this rate, and frequent enough to look alive.
        if found % 200 == 0
            && let Ok(mut progress) = control.progress.lock()
        {
            progress.total = found;
        }
    });
    if control.cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }

    let total = walk.paths.len();
    {
        let mut progress = control.progress.lock().map_err(|_| "scan lock poisoned")?;
        progress.total = total;
        progress.failed = walk.failed;
        progress.counting = false;
    }
    let Walk {
        paths,
        dirs: walked_dirs,
        failed,
    } = walk;

    // Tags are the expensive part on a large library (18k files on an external
    // drive meant minutes on every start). The database knows the mtime and
    // size of every row it holds, so a file that did not change is skipped
    // entirely — the same "this one moved" check MusicBee does.
    let mut db = db_path.and_then(|path| {
        migrate_legacy_json(path);
        LibraryDb::open(path).ok()
    });
    let stamps = db
        .as_ref()
        .and_then(|db| db.stamps().ok())
        .unwrap_or_default();

    let mut changed: Vec<CatalogEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::with_capacity(total);
    let mut reused = 0usize;

    for (index, path) in paths.iter().enumerate() {
        if control.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let shown = path.to_string_lossy().into_owned();
        {
            let mut progress = control.progress.lock().map_err(|_| "scan lock poisoned")?;
            progress.scanned = index;
            progress.current = shown.clone();
            progress.reused = reused;
        }
        seen.insert(shown.clone());

        let stamp = file_stamp(path).map(|(mtime_ns, size)| Stamp {
            mtime_ns: mtime_ns as u64,
            size,
        });
        if let (Some(stamp), Some(known)) = (&stamp, stamps.get(&shown))
            && known == stamp
        {
            reused += 1;
            continue;
        }

        let (track, sort) = read_tags_with_sort(path);
        if let Some(stamp) = stamp {
            changed.push(CatalogEntry { stamp, track, sort });
        }
    }

    if let Some(db) = db.as_mut() {
        if let Err(error) = db.upsert(&changed) {
            // Writing the catalog must never fail the scan: the tracks are read
            // and the UI still gets them.
            eprintln!("library db write failed: {error}");
        }
        // The root identity the last **complete, unblocked** walk recorded:
        // `dirs` is the walk cache and the authority for the device each
        // directory sits on; `roots` is the identity of the configured roots,
        // which an automatic pass may only fill in, never rewrite.
        let recorded_dirs = db.dirs();
        let previous_roots = db.roots();
        // A cache that cannot be read is "no recorded devices", not "nothing
        // changed": the empty-root condition below is what covers a root that
        // found nothing, and a stale `dirs` shape (an older build writing it
        // under the same marker) must not stop the catalog following the disk.
        let recorded_dirs = recorded_dirs.unwrap_or_else(|error| {
            eprintln!("library scan: cannot read the recorded directories: {error}");
            HashMap::new()
        });
        let identity_known = previous_roots.is_ok();
        let previous_roots = previous_roots.unwrap_or_else(|error| {
            eprintln!("library scan: cannot read the recorded root identity: {error}");
            HashMap::new()
        });
        // S4 / V3: what a complete walk on the recorded disks looks like. Every
        // condition below makes `remove_missing` read "the user deleted the
        // library" where the truth is "the library is not reachable right now".
        let blocker = prune_blocker(&roots, &paths, failed, &recorded_dirs, &walked_dirs, db);
        // The write rules, one per pass outcome. Nothing is replaced unless the
        // walk was complete and its identity matched the recorded one:
        //
        // - `failed > 0`: the walk never saw every directory, so the cache must
        //   not answer "unchanged" next start (drop `dirs`); `roots` keeps the
        //   identity of the last pass that did see everything.
        // - blocked: neither table is touched. Writing the cache here is what
        //   defeated the guard one start later (N1).
        // - complete and unblocked: replace `dirs`, then the identity, and —
        //   only on an explicitly requested pass — delete the rows the walk no
        //   longer saw.
        if failed > 0 {
            eprintln!(
                "library scan: incomplete walk, no prune; dropping the walk cache, keeping the root identity"
            );
            if let Err(error) = db.clear_dirs() {
                eprintln!("library db directory reset failed: {error}");
            }
        } else {
            match &blocker {
                Some(reason) => {
                    eprintln!(
                        "library scan: not pruning, keeping every row and the recorded identity: {reason}"
                    );
                }
                None => {
                    prune_rows(mode, db, &seen);
                    if let Err(error) = db.replace_dirs(&walked_dirs) {
                        eprintln!("library db directory write failed: {error}");
                    }
                    let records = root_records(
                        mode,
                        &roots,
                        &paths,
                        &walked_dirs,
                        &previous_roots,
                    );
                    // Without the previous set an automatic pass cannot tell a
                    // root it has never seen from one it would overwrite, so it
                    // records nothing: "unknown" is not "no record yet".
                    if (mode.may_delete() || identity_known)
                        && let Err(error) = db.replace_roots(&records)
                    {
                        eprintln!("library db root identity write failed: {error}");
                    }
                }
            }
        }
    }

    let read_count = changed.len();
    let tracks = match db.as_ref().and_then(|db| db.all().ok()) {
        Some(rows) => rows,
        None => {
            let mut fallback: Vec<LocalTrack> = changed
                .iter()
                .map(|entry| entry.track.clone())
                .collect();
            fallback.sort_by_key(|track| track.title.to_lowercase());
            fallback
        }
    };
    let track_count = tracks.len();

    {
        let mut cache = control.tracks.lock().map_err(|_| "scan lock poisoned")?;
        *cache = Some(Arc::new(tracks));
    }
    // Visible in the dev terminal: proof that the second scan is doing nothing.
    eprintln!(
        "library scan: {total} files, {reused} reused from the database, {read_count} read"
    );
    let mut progress = control.progress.lock().map_err(|_| "scan lock poisoned")?;
    progress.scanned = total;
    progress.reused = reused;
    progress.current.clear();
    progress.finished = true;
    Ok(ScanOutcome::Full {
        tracks: track_count,
        read: read_count,
        reused,
    })
}

/// Shape of the on-disk library cache. Bumped when the fields change, so an
/// old file is ignored instead of mis-parsed.
pub const CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedTrack {
    /// Modification time in nanoseconds since the epoch.
    pub mtime_ns: u64,
    pub size: u64,
    pub track: LocalTrack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryCache {
    pub version: u32,
    pub entries: Vec<CachedTrack>,
}

/// Read the cache; a missing, unreadable or stale-version file is simply "no
/// cache" (the scan then reads every tag, which is correct but slower).
pub fn load_cache(path: &Path) -> Option<LibraryCache> {
    let bytes = std::fs::read(path).ok()?;
    let cache: LibraryCache = serde_json::from_slice(&bytes).ok()?;
    if cache.version != CACHE_VERSION {
        return None;
    }
    Some(cache)
}

/// What one walk of the tree produced.
struct Walk {
    /// The audio files the walk found.
    paths: Vec<PathBuf>,
    /// Every directory whose entries were listed, with the identity it had
    /// **before** they were read (see [`collect_audio_paths`]).
    dirs: Vec<(String, RecordedDir)>,
    /// Directories that could not be listed.
    failed: usize,
}

/// Why a pass must not prune, if it must not (S4 / V3).
///
/// Pruning is destructive and irreversible, so it only runs from a walk that is
/// **complete** and provably on the same tree as the recorded one. Every
/// condition below makes the prune read "the user deleted the library" where the
/// truth is "the library is not reachable right now".
///
/// The conditions cover the whole pass, not one root: disabling them per root
/// would still prune the files of a root that is merely half visible.
///
/// `recorded` is the per-directory device cache the last complete pass wrote;
/// `walked` is what this pass listed. The roots are already normalized by
/// [`normalize_roots`].
fn prune_blocker(
    roots: &[String],
    found: &[PathBuf],
    failed: usize,
    recorded: &HashMap<String, RecordedDir>,
    walked: &[(String, RecordedDir)],
    db: &LibraryDb,
) -> Option<String> {
    // (a) The walk is incomplete: an unlistable directory (EACCES, I/O error),
    // or a subtree it could not enter at all (a dangling symlink), has files we
    // never saw, and they would be deleted as "gone".
    if failed > 0 {
        return Some(format!("{failed} directories could not be listed"));
    }
    // (b) Every recorded directory that belongs to a configured root is still
    // the same tree, on the same device. This is the authority for a nested
    // mount: a recorded `dev` that changed means the subtree behind that path is
    // not the one recorded, so its rows are not "deleted", they are away.
    for (path, previous) in recorded {
        if !roots.iter().any(|root| Path::new(path).starts_with(root)) {
            // A folder the user removed from the configuration: its rows are
            // exactly what a complete walk is meant to prune.
            continue;
        }
        let Some(current) = dir_state(Path::new(path)) else {
            // A configured root that is not there: the disk is unplugged, or the
            // folder was renamed. Named before the generic case so the log line
            // says which one it is.
            if roots.iter().any(|root| root == path) {
                return Some(format!("root unavailable: {path}"));
            }
            // Gone. That is a real deletion when the walk listed the parent and
            // the entry is not there any more; without that listing we cannot
            // tell "deleted" from "could not be seen".
            let listed = Path::new(path)
                .parent()
                .map(|parent| {
                    let parent = parent.to_string_lossy();
                    walked.iter().any(|(seen, _)| seen.as_str() == parent)
                })
                .unwrap_or(false);
            if listed {
                continue;
            }
            return Some(format!(
                "recorded directory is gone and its parent was not listed: {path}"
            ));
        };
        if current.dev == previous.dev {
            continue;
        }
        // A recorded directory on another device is not "gone", it is a
        // different tree behind the same path: the disk was unplugged (the empty
        // mountpoint then sits on the parent's device) or replaced. No pass
        // deletes from it, not even the manual one — a stray file dropped into
        // an unplugged mountpoint would otherwise wipe that disk's rows. The way
        // to re-learn a genuinely new disk is to remove the folder from the
        // configuration and add it back, which drops the recorded identity.
        return Some(format!(
            "recorded directory is on another filesystem (device {} → {}): {path}",
            previous.dev, current.dev
        ));
    }
    // (c) The root's own identity: a different device behind the same path is a
    // different tree. The walk cache above carries a per-directory check, but it
    // is cleared whenever a pass is incomplete, so the identity has to come from
    // `roots` — which only a complete, unblocked pass writes. Without this read
    // an incomplete pass left no device check at all and a stray file in an
    // unplugged mountpoint could prune that disk's rows (R3-003).
    let identities = db.roots().ok();
    for root in roots {
        // (c1) The root is not there at all: external disk unmounted, pendrive
        // unplugged, or the folder was renamed.
        if !Path::new(root).is_dir() {
            return Some(format!("root unavailable: {root}"));
        }
        // (c2) It is there, but on another device: the disk is out (the
        // mountpoint sits on the parent's device) or it was replaced. Removing
        // the folder from the configuration and adding it back drops the
        // identity and is the way to accept a genuinely new disk.
        if let Some(identities) = &identities
            && let Some(recorded) = identities.get(root)
            && let Some(current) = dir_state(Path::new(root))
            && current.dev != recorded.dev
        {
            return Some(format!(
                "root moved to another filesystem (device {} → {}): {root}",
                recorded.dev, current.dev
            ));
        }
        // (d) The root yielded nothing while the catalog still holds rows under
        // it: a genuinely emptied folder is rare, an unmounted disk is not, and
        // being wrong here costs the whole library of that folder.
        if found.iter().any(|path| path.starts_with(Path::new(root))) {
            continue;
        }
        match db.count_under(root) {
            Ok(0) => {}
            Ok(rows) => {
                return Some(format!(
                    "root found no files while the catalog holds {rows} rows under it: {root}"
                ));
            }
            Err(error) => return Some(format!("cannot count the rows of {root}: {error}")),
        }
    }
    None
}

/// The one place the catalog loses rows (S4 / V3).
///
/// The first thing it does is refuse an automatic pass, whatever the walk and
/// the conditions above say: a start that deletes is a data-loss surface we do
/// not need, and the manual scan is the user asserting "this is my library
/// now". `0` is the honest answer here, not a silent skip — the caller logs the
/// pass that deferred and why.
fn prune_rows(mode: ScanMode, db: &mut LibraryDb, keep: &HashSet<String>) -> usize {
    if !mode.may_delete() {
        eprintln!(
            "library scan: automatic start, the manual scan is the only pass that deletes rows"
        );
        return 0;
    }
    match db.remove_missing(keep) {
        Ok(removed) => removed,
        Err(error) => {
            eprintln!("library db prune failed: {error}");
            0
        }
    }
}

/// The `roots` rows after this pass: for each configured root, the identity the
/// walk saw and how many files it found under it.
///
/// The identity comes from the walk itself, not from a fresh `stat`: it is the
/// value the guard must compare against next time, so it is the one captured
/// **before** the entries were listed.
///
/// Write rules (V3):
///
/// - an explicitly requested pass replaces the set — the user is asserting "this
///   is my library now", including a disk that came back on another device id;
/// - an automatic pass only fills a gap: it records a root that has **no**
///   record yet and that discovered files, and never rewrites one. The recorded
///   device may be the only trace of a disk that is not here right now, so a
///   start overwriting it would erase the comparison the next pass needs.
fn root_records(
    mode: ScanMode,
    roots: &[String],
    found: &[PathBuf],
    dirs: &[(String, RecordedDir)],
    previous: &HashMap<String, RecordedRoot>,
) -> Vec<(String, RecordedRoot)> {
    let mut out = Vec::with_capacity(roots.len());
    for root in roots {
        if !mode.may_delete()
            && let Some(recorded) = previous.get(root)
        {
            out.push((root.clone(), *recorded));
            continue;
        }
        let Some(state) = dirs
            .iter()
            .find(|(path, _)| path == root)
            .map(|(_, state)| *state)
        else {
            // The root was not listed, so the walk was incomplete and this
            // helper is not reached. Skipping keeps it total anyway.
            continue;
        };
        let files = found
            .iter()
            .filter(|path| path.starts_with(Path::new(root)))
            .count();
        // An automatic pass does not record a root it saw empty: that is the
        // mountpoint of a disk that is not there, not the identity of one.
        if !mode.may_delete() && files == 0 {
            continue;
        }
        out.push((
            root.clone(),
            RecordedRoot {
                dev: state.dev,
                mtime_ns: state.mtime_ns,
                files,
            },
        ));
    }
    out
}

/// Recursively collect supported audio files from a folder.
///
/// `on_found` is called with the running count as the walk discovers files, so
/// the caller can report progress while still counting; `failed` counts the
/// directories that could not be read **or entered** (a dangling symlink is a
/// subtree the walk cannot see). The directories that were actually
/// listed travel with the result, because they are what the startup quick check
/// compares next time instead of walking again.
///
/// `roots` must already be in the [`normalize_root`] form: the walk records the
/// path it started from, and that path is a `dirs` key.
fn collect_audio_paths(
    roots: &[String],
    control: &Arc<ScanControl>,
    mut on_found: impl FnMut(usize),
) -> Walk {
    control.walks.fetch_add(1, Ordering::Relaxed);
    let mut walk = Walk {
        paths: Vec::new(),
        dirs: Vec::new(),
        failed: 0,
    };
    for root in roots {
        let root_path = PathBuf::from(root);
        if !root_path.is_dir() {
            continue;
        }
        let mut stack = vec![root_path];
        while let Some(dir) = stack.pop() {
            if control.cancel.load(Ordering::Relaxed) {
                break;
            }
            // Snapshot the mtime *before* listing the entries: a file added
            // while we read them leaves the recorded value older than the disk,
            // which makes the next start walk instead of wrongly answering
            // "unchanged".
            let state = dir_state(&dir);
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) => {
                    walk.failed += 1;
                    continue;
                }
            };
            if let Some(state) = state {
                walk.dirs.push((dir.to_string_lossy().into_owned(), state));
            }
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if is_supported(&path) {
                    walk.paths.push(path);
                    on_found(walk.paths.len());
                } else if entry.file_type().map(|kind| kind.is_symlink()).unwrap_or(false)
                    && std::fs::metadata(&path).is_err()
                {
                    // A **dangling** symlink: its disk is unplugged or its target
                    // moved. `is_dir()` follows the link and answers false, so the
                    // subtree behind it was skipped **silently** and the prune
                    // deleted its rows (`failed = 0`, the verifier's
                    // reproduction). A subtree the walk cannot see makes the pass
                    // incomplete, exactly like a directory it cannot list.
                    //
                    // A link to a real file is not a subtree: a cover art symlink
                    // next to the tracks is skipped like any other non-audio
                    // entry, and counting it would clear `dirs` on every pass and
                    // disable the quick check (R3-004 / R4-002).
                    walk.failed += 1;
                }
            }
        }
    }
    walk
}

/// Scan every configured folder. Overlapping trees are deduplicated by path so
/// adding a parent and a child folder does not list a file twice.
pub fn scan_local_folders(roots: &[String]) -> Result<Vec<LocalTrack>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut tracks = Vec::new();
    for root in roots {
        if !PathBuf::from(root).is_dir() {
            continue;
        }
        for track in scan_local_folder(root)? {
            if seen.insert(track.path.clone()) {
                tracks.push(track);
            }
        }
    }
    Ok(tracks)
}

pub fn scan_local_folder(root: &str) -> Result<Vec<LocalTrack>, String> {
    let root_path = PathBuf::from(root);
    if !root_path.is_dir() {
        return Err(format!("'{}' is not a folder", root));
    }
    let mut tracks = Vec::new();
    let mut stack = vec![root_path];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("reading {:?}: {e}", dir))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if is_supported(&path) {
                tracks.push(read_tags(&path));
            }
        }
    }
    tracks.sort_by_key(|a| a.title.to_lowercase());
    Ok(tracks)
}

/// Parse a ReplayGain string like "-7.53 dB" (or "-7.53dB") into dB.
pub fn parse_replay_gain_db(raw: &str) -> Option<f32> {
    raw.trim()
        .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ')
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|g| g.is_finite() && (-60.0..=60.0).contains(g))
}

/// Convert a dB gain into a linear amplitude factor.
pub fn gain_db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Recently added tracks (file mtime desc), for the Inbox view.
/// Group tracks that share (title, artist) case-insensitively.
/// Returns only groups with more than one entry; group order is stable.
pub fn find_duplicates(tracks: &[LocalTrack]) -> Vec<Vec<LocalTrack>> {
    use std::collections::BTreeMap;
    let mut groups: BTreeMap<(String, String), Vec<LocalTrack>> = BTreeMap::new();
    for track in tracks {
        let key = (
            track.title.trim().to_lowercase(),
            track.artist.clone().unwrap_or_default().trim().to_lowercase(),
        );
        groups.entry(key).or_default().push(track.clone());
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

/// Embedded artwork inlined as a data URI (the transport the webview paints).
///
/// The UI asks for this, and the same LRU answers it: a card paints the picture
/// inline because an `asset:` file URL does not decode in this app's WebKitGTK
/// (measured in the window: `fetch` on the URL answered 200 and every cover
/// painted nothing; the data URI paints).
///
/// Only the first picture is used and oversized blobs are skipped: artwork
/// travels over IPC, so a 20 MB scan would freeze the UI for no benefit.
///
/// This is the default-size form ([`THUMB_DEFAULT`]); a caller that knows the
/// pixels it paints asks for that size with [`embedded_cover_sized`].
pub fn embedded_cover(path: &Path, thumbs_dir: &Path) -> Result<Option<String>, String> {
    embedded_cover_sized(path, thumbs_dir, THUMB_DEFAULT)
}

/// The cached thumbnail file of `path` at `size` px, generated when missing.
///
/// This is the file half of the cache: [`embedded_cover_sized`] encodes these
/// bytes for the webview, and the name carries the image's real extension so
/// the bytes on disk never disagree with their type (a PNG stored verbatim is
/// `…-160.png`, which is also what the sweep retires).
///
/// `None` when the file has no embedded picture. `size` is clamped to 64..=512;
/// the `(path, size)` pair is the cache key, and a cache file deleted behind our
/// back (the sweep, or a user cleaning the cache) is regenerated instead of
/// answering with a path that no longer exists.
pub fn thumb_file(path: &Path, thumbs_dir: &Path, size: u32) -> Result<Option<PathBuf>, String> {
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    let size = clamp_thumb_size(size);
    let cache = COVER_CACHE
        .get_or_init(|| Mutex::new(CoverCache::new(COVER_CACHE_ENTRIES, COVER_CACHE_BYTES)));
    cache_or_load(cache, path, size, |path| render_thumb(path, thumbs_dir, size))
}

/// Artwork as a data URI, thumbnailed to `size` px on its longest side.
///
/// This is the one transport the UI paints (see [`embedded_cover`] for why the
/// inline form is the one that works here). `size` is clamped to 64..=512.
/// Asking for the size a surface actually paints is what keeps the webview from
/// rescaling a 300 px bitmap down to a 140 px card on every Skia raster
/// (`bilerp_clamp_8888`).
pub fn embedded_cover_sized(
    path: &Path,
    thumbs_dir: &Path,
    size: u32,
) -> Result<Option<String>, String> {
    let Some(file) = thumb_file(path, thumbs_dir, size)? else {
        return Ok(None);
    };
    let bytes =
        std::fs::read(&file).map_err(|error| format!("reading {}: {error}", file.display()))?;
    Ok(Some(data_uri(image_mime(&bytes), &bytes)))
}

static COVER_CACHE: OnceLock<Mutex<CoverCache<PathBuf>>> = OnceLock::new();

/// Enough covers for a full album grid plus the recent history, plus a hard
/// byte ceiling for whatever the entries hold. The count is divided among the
/// sizes in use: one 160 px and one 300 px variant of the same artwork are two
/// entries, so a grid asking for both fits ~100 albums. The byte budget bounds
/// the payload (it bounded multi-megabyte data URIs before; the payload is a
/// thumb path now, so the count is the binding limit) and the `thumbs` folder
/// itself is bounded by [`sweep_thumbs`].
const COVER_CACHE_ENTRIES: usize = 200;
const COVER_CACHE_BYTES: usize = 24 * 1024 * 1024;

/// One cached artwork answer. The size is part of the key: the same file at
/// 160 px and at 300 px are two different answers and must not collide.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CoverKey {
    path: PathBuf,
    size: u32,
}

impl CoverKey {
    fn new(path: &Path, size: u32) -> Self {
        Self {
            path: path.to_path_buf(),
            size: clamp_thumb_size(size),
        }
    }
}

struct CoverEntry<V> {
    value: Option<V>,
    tick: u64,
    /// mtime (ns) + length of the file the cover was read from: when a tagger
    /// rewrites the artwork behind our back, the entry stops matching.
    stamp: (u128, u64),
}

/// A payload the LRU can hold, and how to know it still answers.
///
/// Two payloads exist: the thumb path production caches, and the data URI older
/// entry shapes use. `alive` is what stops a swept file from being served as a
/// path the webview can no longer load.
pub(crate) trait Weighed {
    fn weight(&self) -> usize;
    fn alive(&self) -> bool {
        true
    }
}

impl Weighed for String {
    fn weight(&self) -> usize {
        self.len()
    }
}

impl Weighed for PathBuf {
    fn weight(&self) -> usize {
        self.as_os_str().len()
    }

    fn alive(&self) -> bool {
        self.exists()
    }
}

fn file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let nanos = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((nanos, meta.len()))
}

/// Tiny LRU of artwork answers keyed by `(file path, thumbnail size)`.
///
/// Missing artwork is cached as `None` too: in a large library the "no picture"
/// answer is the common case and the most expensive one to rediscover.
pub struct CoverCache<V> {
    entries: HashMap<CoverKey, CoverEntry<V>>,
    capacity: usize,
    byte_budget: usize,
    bytes: usize,
    tick: u64,
}

impl<V: Weighed + Clone> CoverCache<V> {
    pub fn new(capacity: usize, byte_budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            capacity,
            byte_budget,
            bytes: 0,
            tick: 0,
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Cached value for `path` at `size`; touching it keeps it away from
    /// eviction.
    ///
    /// The double `Option` distinguishes "not cached" from "cached: no cover".
    /// An entry whose file changed on disk (mtime or size) is dropped, so an
    /// external tagger can add artwork without restarting the app.
    pub fn get(&mut self, path: &Path, size: u32) -> Option<Option<V>> {
        let stamp = file_stamp(path)?;
        let key = CoverKey::new(path, size);
        self.tick += 1;
        let tick = self.tick;

        match self.entries.get(&key) {
            Some(entry) if entry.stamp == stamp => {}
            Some(_) => {
                if let Some(stale) = self.entries.remove(&key) {
                    self.bytes -= size_of(&stale.value);
                }
                return None;
            }
            None => return None,
        }

        let entry = self.entries.get_mut(&key)?;
        entry.tick = tick;
        Some(entry.value.clone())
    }

    pub fn insert(&mut self, path: PathBuf, size: u32, value: Option<V>) {
        // A file we cannot stat is not worth caching: it may be gone.
        let Some(stamp) = file_stamp(&path) else {
            return;
        };
        let key = CoverKey::new(&path, size);
        self.tick += 1;
        let tick = self.tick;
        if let Some(previous) = self.entries.remove(&key) {
            self.bytes -= size_of(&previous.value);
        }
        self.bytes += size_of(&value);
        self.entries.insert(
            key,
            CoverEntry {
                value,
                tick,
                stamp,
            },
        );

        while !self.entries.is_empty()
            && (self.entries.len() > self.capacity || self.bytes > self.byte_budget)
        {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.tick)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => {
                    if let Some(entry) = self.entries.remove(&key) {
                        self.bytes -= size_of(&entry.value);
                    }
                }
                None => break,
            }
        }
    }
}

fn size_of<V: Weighed>(value: &Option<V>) -> usize {
    value.as_ref().map_or(0, Weighed::weight)
}

/// Serve `path` at `size` from `cache` or load it once and store the result.
///
/// The lock is never held while loading: artwork decoding opens a file and must
/// not serialize the other callers behind it.
fn cache_or_load<V: Weighed + Clone>(
    cache: &Mutex<CoverCache<V>>,
    path: &Path,
    size: u32,
    load: impl FnOnce(&Path) -> Result<Option<V>, String>,
) -> Result<Option<V>, String> {
    // A hit whose payload no longer exists (the sweep retired the thumb, or the
    // user cleaned the cache) is not an answer: rebuild it below.
    if let Ok(mut guard) = cache.lock()
        && let Some(hit) = guard.get(path, size)
        && hit.as_ref().is_none_or(Weighed::alive)
    {
        return Ok(hit);
    }
    // A load that failed is transient (the file could not be read): it is
    // answered to the caller but never cached, so the next ask reads again
    // instead of memorising the failure.
    let value = load(path)?;
    if let Ok(mut guard) = cache.lock() {
        guard.insert(path.to_path_buf(), size, value.clone());
    }
    Ok(value)
}

/// Thumbnail size used when the caller does not name one.
///
/// Matches what MusicBee keeps on disk (its `Artist Pictures/Thumb` cache is
/// 300x300 JPEG): big enough for every surface we paint — the album header is
/// 144 px, the now-playing panel 200 px — and 22x lighter than the 1416x1404
/// originals these files carry.
pub const THUMB_DEFAULT: u32 = 300;
/// Smallest accepted thumbnail side: below this the JPEG stops being cheaper
/// than the original picture.
const THUMB_MIN: u32 = 64;
/// Largest accepted thumbnail side: anything bigger is the original-size path
/// we were replacing (skia rescales on paint).
const THUMB_MAX: u32 = 512;
const THUMB_QUALITY: u8 = 80;

/// Clamp a caller-requested thumbnail size into the range we produce.
fn clamp_thumb_size(size: u32) -> u32 {
    size.clamp(THUMB_MIN, THUMB_MAX)
}

/// First embedded picture of `path`, as raw bytes.
///
/// The two "no cover" causes are told apart because they are not the same
/// answer: the file that could not be read (the drive was unmounted or
/// asleep) is transient and the caller may retry, while a file that parsed
/// fine and simply carries no artwork is a stable negative. An empty or
/// oversized picture is refused as a stable negative too: re-reading it
/// later cannot change its bytes.
fn read_embedded_picture(path: &Path) -> Result<Option<Vec<u8>>, String> {
    const MAX_BYTES: usize = 4 * 1024 * 1024;

    let file = lofty::read_from_path(path)
        .map_err(|error| format!("reading {}: {error}", path.display()))?;
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
        return Ok(None);
    };
    let Some(picture) = tag.pictures().first() else {
        return Ok(None);
    };
    let data = picture.data();
    if data.is_empty() || data.len() > MAX_BYTES {
        return Ok(None);
    }
    Ok(Some(data.to_vec()))
}

fn data_uri(mime: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:{mime};base64,{encoded}")
}

/// Content hash, so identical artwork shares one file and a changed picture
/// gets a new one instead of hitting a stale cache entry.
fn picture_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

/// Downscale `data` to a JPEG thumbnail of at most `size` px per side.
///
/// `None` means "leave the original alone": the picture is already small
/// enough to be its own thumbnail.
fn thumb_jpeg(data: &[u8], size: u32) -> Option<Vec<u8>> {
    let size = clamp_thumb_size(size);
    let image = image::load_from_memory(data).ok()?;
    if image.width() <= size && image.height() <= size {
        return None;
    }
    let resized = image.thumbnail(size, size).to_rgb8();
    let mut out = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, THUMB_QUALITY);
    encoder
        .encode(
            resized.as_raw(),
            resized.width(),
            resized.height(),
            image::ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(out)
}

/// MIME type of an image, from its signature.
///
/// A picture smaller than the requested size is stored verbatim (PNG/WebP), and
/// the cache file is named from this type, so the name never contradicts the
/// bytes it holds: a stored PNG used to sit behind a fixed `.jpg` name, which
/// made it undecodable wherever the extension declared the content type.
fn image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.starts_with(&[0x42, 0x4d]) {
        "image/bmp"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

/// Extensions the thumb cache writes: one per type [`image_mime`] can report.
///
/// The extension is part of the cache name and must match the bytes: the size
/// in the name is not decoration either, and a fixed `.jpg` name made a stored
/// PNG undecodable wherever the extension is taken as the content type.
const THUMB_EXTENSIONS: [&str; 5] = ["jpg", "png", "webp", "gif", "bmp"];

/// File extension for a sniffed image type: the default is the JPEG the
/// thumbnailer writes.
fn thumb_ext(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        _ => "jpg",
    }
}

/// The cache file already written for `<hash>-<size>.`, whatever extension.
fn find_thumb(thumbs_dir: &Path, hash: &str, size: u32) -> Option<PathBuf> {
    THUMB_EXTENSIONS.iter().find_map(|ext| {
        let file = thumbs_dir.join(format!("{hash}-{size}.{ext}"));
        file.is_file().then_some(file)
    })
}

/// The on-disk half of the cache: `<content hash>-<size>.<ext>` under
/// `thumbs_dir`, written once per (picture, size).
fn write_thumb(data: &[u8], thumbs_dir: &Path, size: u32) -> Option<PathBuf> {
    let size = clamp_thumb_size(size);
    let hash = picture_hash(data);
    if let Some(cached) = find_thumb(thumbs_dir, &hash, size) {
        return Some(cached);
    }
    // Nothing to resize (the picture is already its own thumbnail): keep it
    // verbatim, under the extension of what it actually is.
    let bytes = thumb_jpeg(data, size).unwrap_or_else(|| data.to_vec());
    let file = thumbs_dir.join(format!("{hash}-{size}.{}", thumb_ext(image_mime(&bytes))));
    std::fs::create_dir_all(thumbs_dir).ok()?;
    std::fs::write(&file, &bytes).ok()?;
    Some(file)
}

fn render_thumb(path: &Path, thumbs_dir: &Path, size: u32) -> Result<Option<PathBuf>, String> {
    match read_embedded_picture(path)? {
        Some(data) => Ok(write_thumb(&data, thumbs_dir, size)),
        None => Ok(None),
    }
}

/// Age after which a thumbnail in the cache is retired.
///
/// A thumb is named by content hash, so it never goes stale logically — what
/// accumulates is *orphans*: artwork of an album that left the library, and the
/// pre-size-suffix files nothing reads anymore. A month is long enough that a
/// library opened once a month regenerates nothing.
pub const THUMB_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Delete thumbnail files of `thumbs_dir` older than `max_age`; returns how
/// many went.
///
/// Every extension [`THUMB_EXTENSIONS`] lists is retirable: a kept PNG is as
/// much cache as a re-encoded JPEG. This folder is a cache, not data: whatever
/// a surface still paints is regenerated on its next request. A missing
/// directory (a fresh install, or a cache the user cleaned) is an empty sweep,
/// not an error.
pub fn sweep_thumbs(thumbs_dir: &Path, max_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(thumbs_dir) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let is_thumb = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| THUMB_EXTENSIONS.iter().any(|known| ext.eq_ignore_ascii_case(known)));
        if !is_thumb {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) else {
            continue;
        };
        let age = now.duration_since(modified).unwrap_or_default();
        if age > max_age && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}
/// Copy dropped files/folders into `<root>/Imported` (never overwriting, and
/// skipping anything already inside the library). Returns (copied, errors).
pub fn import_files(root: &str, paths: &[String]) -> (usize, Vec<String>) {
    let root_path = PathBuf::from(root);
    let dest_dir = root_path.join("Imported");
    let mut sources: Vec<PathBuf> = Vec::new();
    let mut errors = Vec::new();

    for raw in paths {
        let path = Path::new(raw);
        if path.is_dir() {
            collect_audio_files(path, &mut sources, &mut errors);
        } else if path.is_file() {
            sources.push(path.to_path_buf());
        } else {
            errors.push(format!("{raw}: not found"));
        }
    }

    let root_canon = root_path.canonicalize().ok();
    let mut copied = 0usize;
    for src in sources {
        if !is_supported(&src) {
            errors.push(format!("{}: unsupported format", src.display()));
            continue;
        }
        if let (Some(root_canon), Ok(src_canon)) = (&root_canon, src.canonicalize())
            && src_canon.starts_with(root_canon) {
                // Already part of the library: dropping it is a no-op.
                continue;
            }
        let file_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("track")
            .to_owned();
        let dest = unique_destination(&dest_dir, &file_name);
        let result =
            std::fs::create_dir_all(&dest_dir).and_then(|_| std::fs::copy(&src, &dest));
        match result {
            Ok(_) => copied += 1,
            Err(e) => errors.push(format!("{}: {e}", src.display())),
        }
    }
    (copied, errors)
}

fn collect_audio_files(dir: &Path, out: &mut Vec<PathBuf>, errors: &mut Vec<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            errors.push(format!("{}: {e}", dir.display()));
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_audio_files(&path, out, errors);
        } else if is_supported(&path) {
            out.push(path);
        }
    }
}

/// `song.mp3` -> `song (2).mp3` when the name is taken.
fn unique_destination(dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(file_name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    for n in 2u32.. {
        let name = if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let next = dir.join(name);
        if !next.exists() {
            return next;
        }
    }
    unreachable!("a free file name always exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same tiny WAV helper as player tests (kept local to decouple modules).
    fn tiny_wav() -> Vec<u8> {
        let mut b = vec![];
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&36u32.to_le_bytes());
        b.extend_from_slice(b"WAVE");
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&44100u32.to_le_bytes());
        b.extend_from_slice(&44100u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&8u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&[1u8, 42, 200, 128]);
        b
    }

    #[test]
    fn import_copies_dropped_files_into_imported_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(&root).unwrap();
        let drop_dir = dir.path().join("downloads");
        std::fs::create_dir_all(drop_dir.join("album")).unwrap();
        std::fs::write(drop_dir.join("a.mp3"), b"mp3").unwrap();
        std::fs::write(drop_dir.join("album/b.flac"), b"flac").unwrap();
        std::fs::write(drop_dir.join("notes.txt"), b"nope").unwrap();

        let (copied, errors) = import_files(
            root.to_str().unwrap(),
            &[
                drop_dir.join("a.mp3").to_string_lossy().to_string(),
                drop_dir.join("album").to_string_lossy().to_string(),
            ],
        );
        assert_eq!(copied, 2, "errors: {errors:?}");
        assert!(root.join("Imported/a.mp3").exists());
        assert!(root.join("Imported/b.flac").exists());
        // the originals stay where they were
        assert!(drop_dir.join("a.mp3").exists());
        assert!(drop_dir.join("album/b.flac").exists());
    }

    #[test]
    fn import_never_overwrites_and_skips_files_already_in_library() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(root.join("Imported")).unwrap();
        std::fs::write(root.join("Imported/song.mp3"), b"first").unwrap();

        let outside = dir.path().join("song.mp3");
        std::fs::write(&outside, b"second").unwrap();
        let (copied, errors) = import_files(
            root.to_str().unwrap(),
            &[outside.to_string_lossy().to_string()],
        );
        assert_eq!(copied, 1, "errors: {errors:?}");
        assert_eq!(
            std::fs::read(root.join("Imported/song.mp3")).unwrap(),
            b"first"
        );
        assert_eq!(
            std::fs::read(root.join("Imported/song (2).mp3")).unwrap(),
            b"second"
        );

        // dropping a file that already lives in the library is a no-op
        let inside = root.join("Imported/song.mp3");
        let (copied_again, errors_again) = import_files(
            root.to_str().unwrap(),
            &[inside.to_string_lossy().to_string()],
        );
        assert_eq!(copied_again, 0);
        assert!(errors_again.is_empty());
    }

    #[test]
    fn import_same_name_batch_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(&root).unwrap();
        let (d1, d2) = (dir.path().join("one"), dir.path().join("two"));
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        std::fs::write(d1.join("song.mp3"), b"one").unwrap();
        std::fs::write(d2.join("song.mp3"), b"two").unwrap();

        let (copied, errors) = import_files(
            root.to_str().unwrap(),
            &[
                d1.join("song.mp3").to_string_lossy().to_string(),
                d2.join("song.mp3").to_string_lossy().to_string(),
            ],
        );
        assert_eq!(copied, 2, "errors: {errors:?}");
        assert_eq!(std::fs::read(root.join("Imported/song.mp3")).unwrap(), b"one");
        assert_eq!(
            std::fs::read(root.join("Imported/song (2).mp3")).unwrap(),
            b"two"
        );
    }

    #[test]
    fn reads_embedded_cover_as_data_uri() {
        use lofty::prelude::*;
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let path = dir.path().join("art.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();

        // No artwork yet.
        assert!(embedded_cover(&path, &thumbs).expect("readable").is_none());

        let mut file = lofty::read_from_path(&path).unwrap();
        if file.primary_tag().is_none() && file.first_tag().is_none() {
            file.insert_tag(lofty::tag::Tag::new(lofty::tag::TagType::Id3v2));
        }
        let tag = if file.primary_tag_mut().is_some() {
            file.primary_tag_mut().unwrap()
        } else {
            file.first_tag_mut().unwrap()
        };
        tag.push_picture(lofty::picture::Picture::new_unchecked(
            lofty::picture::PictureType::CoverFront,
            Some(lofty::picture::MimeType::Jpeg),
            None,
            b"\xFF\xD8fakejpeg".to_vec(),
        ));
        file.save_to_path(&path, lofty::config::WriteOptions::default())
            .unwrap();

        let cover = embedded_cover(&path, &thumbs)
            .expect("readable")
            .expect("cover extracted");
        assert!(cover.starts_with("data:image/jpeg;base64,"), "{cover}");
    }

    #[test]
    fn reads_track_and_album_replay_gain_tags() {
        use lofty::prelude::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gain.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();

        let mut file = lofty::read_from_path(&path).unwrap();
        if file.primary_tag().is_none() && file.first_tag().is_none() {
            file.insert_tag(lofty::tag::Tag::new(lofty::tag::TagType::Id3v2));
        }
        let tag = if file.primary_tag_mut().is_some() {
            file.primary_tag_mut().unwrap()
        } else {
            file.first_tag_mut().unwrap()
        };
        assert!(tag.insert_text(ItemKey::ReplayGainTrackGain, "-7.53 dB".to_string()));
        assert!(tag.insert_text(ItemKey::ReplayGainAlbumGain, "-6.5 dB".to_string()));
        file.save_to_path(&path, lofty::config::WriteOptions::default())
            .unwrap();

        let scanned = read_tags(&path);
        assert_eq!(scanned.replay_gain, Some(-7.53));
        assert_eq!(scanned.album_replay_gain, Some(-6.5));
    }

    #[test]
    fn duplicates_group_by_title_and_artist() {
        let mk = |path: &str, title: &str, artist: &str| LocalTrack {
            path: path.into(),
            title: title.into(),
            artist: Some(artist.into()),
            album: None,
            duration: 100,
            track: None,
            year: None,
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
        let tracks = vec![
            mk("/a/x.flac", "Song", "Artist"),
            mk("/b/x copy.flac", "song", "artist"),
            mk("/c/y.flac", "Other", "Artist"),
        ];
        let dups = find_duplicates(&tracks);
        assert_eq!(dups.len(), 1);
        assert_eq!(dups[0].len(), 2);
    }

    #[test]
    fn replay_gain_parses_and_converts() {
        assert_eq!(parse_replay_gain_db("-7.53 dB"), Some(-7.53));
        assert_eq!(parse_replay_gain_db("+3.00dB"), Some(3.0));
        assert_eq!(parse_replay_gain_db("garbage"), None);
        assert_eq!(parse_replay_gain_db("120 dB"), None, "out of sane range");
        let linear = gain_db_to_linear(-6.0);
        assert!((linear - 0.5012).abs() < 0.01, "≈ -6dB -> 0.5 linear");
    }

    #[test]
    fn scan_finds_files_and_reports_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("song.wav"), tiny_wav()).unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("other.mp3"), b"JUNK").unwrap();

        let list = scan_local_folder(dir.path().to_str().unwrap()).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|t| t.artist.is_none()));
        assert_eq!(list[0].title, "other");
        assert_eq!(list[1].title, "song");

        let err = scan_local_folder("/definitely/not/a/dir-xyz").unwrap_err();
        assert!(err.contains("is not a folder"));
    }

    /// The sello the dialog writes on an MP3 lives in `TPUB`; lofty's own
    /// reader answers that frame as `ItemKey::Label`, so a read that only asks
    /// for `Publisher` showed the field empty right after saving it.
    #[test]
    fn the_mp3_sello_is_readable_after_the_dialog_writes_it() {
        use crate::tags_editor::{edit_tags, TagPatch};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();

        edit_tags(&path, TagPatch {
            title: None,
            artist: None,
            album: None,
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: Some("Sello Original".into()),
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: None,
        })
        .expect("the sello must be written");

        // The file itself carries it under `Label`, not under `Publisher`.
        let file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag().or_else(|| file.first_tag()).expect("tag");
        assert_eq!(tag.get_string(&ItemKey::Publisher), None, "the write key is not the read key");
        assert_eq!(
            tag.get_string(&ItemKey::Label).map(str::trim),
            Some("Sello Original")
        );

        // And the library reads it back, so the dialog can show and clear it.
        assert_eq!(read_tags(&path).publisher.as_deref(), Some("Sello Original"));
    }

    /// Clearing the sello through the dialog's patch must also reach the
    /// library read, which is what paints the field on every surface.
    ///
    /// On an MP3 the sello is written as `Publisher` and answered as `Label`
    /// (one `TPUB` frame), so a clear that only removed the write key would
    /// leave `read_tags` answering the old value and the dialog would show a
    /// sello the user just emptied.
    #[test]
    fn clearing_the_sello_through_the_patch_removes_it_from_the_library_read() {
        use crate::tags_editor::{edit_tags, TagPatch};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();

        edit_tags(&path, TagPatch {
            title: Some("Punchline".into()),
            artist: None,
            album: None,
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: Some("Sello Original".into()),
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: None,
        })
        .expect("the sello must be written");
        assert_eq!(read_tags(&path).publisher.as_deref(), Some("Sello Original"));

        edit_tags(&path, TagPatch {
            title: None,
            artist: None,
            album: None,
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            clear: Some(vec!["publisher".into()]),
            custom: None,
            custom_remove: None,
        })
        .expect("the sello must be cleared");

        assert_eq!(read_tags(&path).publisher, None, "the library still shows the old sello");
        let file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag().or_else(|| file.first_tag()).expect("tag");
        assert_eq!(tag.get_string(&ItemKey::Publisher), None);
        assert_eq!(tag.get_string(&ItemKey::Label), None, "TPUB is answered as Label");
        // The control: the field that was not cleared is untouched.
        assert_eq!(read_tags(&path).title, "Punchline");
    }

    // ---- the Orden tab's values reach the catalog (S8) ----

    /// A patch that touches nothing, so a test can carry the one field it is
    /// about: the shape the dialog sends for a single edit.
    fn empty_patch() -> crate::tags_editor::TagPatch {
        use crate::tags_editor::TagPatch;
        TagPatch {
            title: None,
            artist: None,
            album: None,
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: None,
        }
    }

    /// A sort tag written by the Orden tab is what the library reads and orders
    /// by — through the file, the scan and the catalog, not from a side table —
    /// and clearing it puts the derived key back exactly as it was.
    #[test]
    fn a_sort_tag_written_through_the_patch_is_what_the_library_orders_by() {
        use crate::library_db::{LibraryDb, PageQuery, SortKey};
        use crate::tags_editor::edit_tags;

        let dir = tempfile::tempdir().unwrap();
        let zebra = dir.path().join("zebra.mp3");
        let aaa = dir.path().join("aaa.mp3");
        for path in [&zebra, &aaa] {
            std::fs::copy(
                format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
                path,
            )
            .unwrap();
        }

        // "Zebra" sorts first only when its own sort tag is in charge.
        let mut with_sort = empty_patch();
        with_sort.title = Some("Zebra".into());
        with_sort.title_sort = Some("Aaa".into());
        edit_tags(&zebra, with_sort).expect("the sort tag must be written");
        let mut plain = empty_patch();
        plain.title = Some("Aaa".into());
        edit_tags(&aaa, plain).expect("the visible title must be written");
        assert_eq!(read_tags_with_sort(&zebra).1.title.as_deref(), Some("Aaa"));

        let mut db = LibraryDb::open(&dir.path().join("library.db")).unwrap();
        let order = |db: &mut LibraryDb| -> Vec<String> {
            let entries: Vec<CatalogEntry> = [&zebra, &aaa]
                .iter()
                .map(|path| {
                    let (track, sort) = read_tags_with_sort(path);
                    CatalogEntry {
                        stamp: Stamp { mtime_ns: 1, size: 1 },
                        track,
                        sort,
                    }
                })
                .collect();
            db.upsert(&entries).unwrap();
            db.page(&PageQuery {
                sort: Some(SortKey::Title),
                asc: true,
                limit: 10,
                ..Default::default()
            })
            .unwrap()
            .rows
            .into_iter()
            .map(|row| row.track.title)
            .collect()
        };
        assert_eq!(order(&mut db), ["Zebra", "Aaa"], "the file's sort tag orders first");

        // Emptying the box in the dialog is how the override goes away.
        let mut cleared = empty_patch();
        cleared.clear = Some(vec!["titleSort".into()]);
        edit_tags(&zebra, cleared).expect("the sort tag must be cleared");
        assert_eq!(read_tags_with_sort(&zebra).1.title, None);
        assert_eq!(
            order(&mut db),
            ["Aaa", "Zebra"],
            "clearing the sort tag restores the derived key"
        );

        // The control: the file that never carried one keeps answering nothing.
        assert_eq!(read_tags_with_sort(&aaa).1, SortTags::default());
    }

    /// The dialog's own read of the Orden values (S8).
    ///
    /// The tab prefills from the file, so this is the answer it seeds the three
    /// boxes with: exactly what the file carries, nothing for a file without an
    /// override, and never a key the catalog derived. A missing file is refused
    /// instead of answered as "no override", so a stale dialog path cannot look
    /// like a file that simply has no sort tags.
    #[test]
    fn sort_tags_answers_the_overrides_a_file_carries_and_nothing_else() {
        use crate::tags_editor::edit_tags;

        let dir = tempfile::tempdir().unwrap();
        let with_sort = dir.path().join("with.mp3");
        let without = dir.path().join("without.mp3");
        for path in [&with_sort, &without] {
            std::fs::copy(
                format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
                path,
            )
            .unwrap();
        }

        let mut patch = empty_patch();
        patch.title = Some("Zebra".into());
        patch.title_sort = Some("Aaa".into());
        patch.artist_sort = Some("Bee".into());
        patch.album_sort = Some("Cee".into());
        edit_tags(&with_sort, patch).expect("the three sort tags must be written");

        assert_eq!(
            sort_tags(&with_sort).expect("the file must answer its sort tags"),
            SortTags {
                title: Some("Aaa".into()),
                artist: Some("Bee".into()),
                album: Some("Cee".into()),
            }
        );
        // A file that never carried them answers nothing, not the derived key
        // (`Zebra` would be the title a scan would sort by).
        assert_eq!(sort_tags(&without).unwrap(), SortTags::default());

        // A path that is not a file is refused: an empty answer has to mean
        // "this file has no override", never "this dialog lost its file".
        assert!(sort_tags(&dir.path().join("missing.mp3")).is_err());

        // Emptying one box removes that one override, and the read stops
        // answering it while the other two stay visible in the dialog.
        let mut cleared = empty_patch();
        cleared.clear = Some(vec!["titleSort".into()]);
        edit_tags(&with_sort, cleared).expect("the title sort must be cleared");
        assert_eq!(
            sort_tags(&with_sort).unwrap(),
            SortTags {
                title: None,
                artist: Some("Bee".into()),
                album: Some("Cee".into()),
            }
        );
    }

    /// A patch that only carries the sello (a value, or the clear of it): the
    /// shape the dialog sends when the user touched that one field.
    fn sello_patch(value: Option<&str>) -> crate::tags_editor::TagPatch {
        use crate::tags_editor::TagPatch;
        TagPatch {
            title: None,
            artist: None,
            album: None,
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: value.map(str::to_owned),
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: value
                .is_none()
                .then(|| vec!["publisher".to_string()]),
        }
    }

    /// The file's own tag, as it is stored now.
    fn tag_of(path: &Path) -> lofty::tag::Tag {
        let file = lofty::read_from_path(path).unwrap();
        file.primary_tag().or_else(|| file.first_tag()).expect("tag").clone()
    }

    /// A raw text item under a name of its own, the way another tagger writes
    /// one — a Vorbis `LABEL` or an MP4 `----:mean:name`.
    fn put_free_item(path: &Path, name: &str, value: &str) {
        use lofty::tag::{ItemValue, TagItem};
        let mut file = lofty::read_from_path(path).unwrap();
        {
            let tag = if let Some(tag) = file.primary_tag_mut() {
                tag
            } else {
                file.first_tag_mut().expect("tag")
            };
            tag.insert_unchecked(TagItem::new(
                ItemKey::Unknown(name.to_string()),
                ItemValue::Text(value.to_string()),
            ));
        }
        file.save_to_path(path, lofty::config::WriteOptions::default())
            .expect("the free item must be written");
    }

    /// What a clear removes must be what the read answers, on **every** format
    /// the dialog writes.
    ///
    /// `read_tags` used to fall back to `ItemKey::Label` for the sello on every
    /// format while `clear_fixed_field` removed that key only on ID3v2: a FLAC
    /// carrying a `LABEL` item was read as the sello, clearing it reported
    /// success, the file was even byte-identical, and the next read answered
    /// the old value again. `Label` is ID3v2's alias for its one `TPUB` frame;
    /// on Vorbis the sello is `PUBLISHER` and `LABEL` is an item of its own
    /// (the Etiquetas tab edits it), and MP4 has no publisher mapping at all.
    /// That per-format rule is also why a clear must never remove those items:
    /// they are somebody's real tag, not the sello.
    #[test]
    fn clearing_the_sello_clears_what_the_library_reads_on_every_format() {
        use crate::tags_editor::{edit_tags, tag_items};

        // --- ID3v2: the sello is one `TPUB` frame, written as `Publisher` and
        // answered as `Label`.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();
        edit_tags(&path, sello_patch(Some("Sello Original"))).expect("the sello must be written");
        assert_eq!(
            read_tags(&path).publisher.as_deref(),
            Some("Sello Original"),
            "mp3: the read must see the sello the dialog wrote"
        );
        edit_tags(&path, sello_patch(None)).expect("the sello must be cleared");
        assert_eq!(
            read_tags(&path).publisher,
            None,
            "mp3: the clear must reach the key the read answers"
        );
        assert_eq!(tag_of(&path).get_string(&ItemKey::Label), None, "mp3: TPUB is answered as Label");

        // --- Vorbis: the sello is `PUBLISHER`, and `LABEL` is a different item
        // the read must not answer for it.
        let path = dir.path().join("song.flac");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.flac", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();
        edit_tags(&path, sello_patch(Some("Sello Original"))).expect("the sello must be written");
        put_free_item(&path, "LABEL", "Subsello");
        assert_eq!(
            read_tags(&path).publisher.as_deref(),
            Some("Sello Original"),
            "flac: the sello is PUBLISHER, not the LABEL item next to it"
        );
        edit_tags(&path, sello_patch(None)).expect("the sello must be cleared");
        assert_eq!(
            read_tags(&path).publisher,
            None,
            "flac: the clear must reach the key the read answers"
        );
        assert!(
            tag_items(&path)
                .expect("the items must be listed")
                .iter()
                .any(|item| item.name == "LABEL" && item.value == "Subsello"),
            "flac: LABEL is somebody's real tag, so clearing the sello must leave it"
        );

        // A FLAC whose only sello-looking item is that `LABEL`: the read must
        // not invent a sello for it, which is what made the clear a lie.
        let path = dir.path().join("label-only.flac");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.flac", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();
        put_free_item(&path, "LABEL", "Subsello");
        assert_eq!(
            read_tags(&path).publisher,
            None,
            "flac: a LABEL item alone is not the sello"
        );
        edit_tags(&path, sello_patch(None)).expect("clearing a sello that is not there is a save");
        assert_eq!(read_tags(&path).publisher, None, "flac: nothing may come back");

        // --- MP4: lofty maps no publisher there, so the sello field can
        // neither write nor clear — a documented limit, not a mapping to
        // invent. Its `LABEL` free-form item is a real tag and stays.
        const MP4_LABEL: &str = "----:com.apple.iTunes:LABEL";
        let path = dir.path().join("song.m4a");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.m4a", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();
        put_free_item(&path, MP4_LABEL, "Sello MP4");
        assert_eq!(
            read_tags(&path).publisher,
            None,
            "m4a: the LABEL item is not the sello"
        );
        edit_tags(&path, sello_patch(Some("Sello Original"))).expect("the write reports success");
        assert_eq!(
            read_tags(&path).publisher,
            None,
            "m4a: with no publisher mapping there is nothing to read back"
        );
        edit_tags(&path, sello_patch(None)).expect("the clear reports success");
        assert_eq!(read_tags(&path).publisher, None, "m4a: the sello was never there");
        assert!(
            tag_items(&path)
                .expect("the items must be listed")
                .iter()
                .any(|item| item.name == MP4_LABEL && item.value == "Sello MP4"),
            "m4a: the LABEL item is somebody's real tag, so the clear must leave it"
        );
    }

    /// Every fixed field the dialog writes must come back through the library
    /// read. The sello is the one whose key changes on the way (see above);
    /// this pins the other fourteen so a future key change cannot go unnoticed.
    #[test]
    fn the_fifteen_fixed_fields_round_trip_through_the_library_read() {
        use crate::tags_editor::{edit_tags, TagPatch};
        for fixture in ["sine.mp3", "sine.flac"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(fixture);
            std::fs::copy(
                format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR")),
                &path,
            )
            .unwrap();

            edit_tags(&path, TagPatch {
                title: Some("Punchline".into()),
                artist: Some("Ai Higuchi".into()),
                album: Some("Attack on Titan".into()),
                genre: Some("Anime".into()),
                album_artist: Some("Ai Higuchi".into()),
                year: Some(2022),
                track: Some(7),
                disc: Some(1),
                track_total: Some(12),
                disc_total: Some(2),
                publisher: Some("Sello Original".into()),
                composer: Some("Compositor".into()),
                conductor: Some("Director".into()),
                comments: Some("Comentario".into()),
                grouping: Some("Agrupación".into()),
                title_sort: None,
                artist_sort: None,
                album_sort: None,
                custom: None,
                custom_remove: None,
                clear: None,
            })
            .expect("the fixed fields must be written");

            let track = read_tags(&path);
            assert_eq!(track.title, "Punchline", "{fixture}: title");
            assert_eq!(track.artist.as_deref(), Some("Ai Higuchi"), "{fixture}: artist");
            assert_eq!(track.album.as_deref(), Some("Attack on Titan"), "{fixture}: album");
            assert_eq!(track.genre.as_deref(), Some("Anime"), "{fixture}: genre");
            assert_eq!(track.album_artist.as_deref(), Some("Ai Higuchi"), "{fixture}: album_artist");
            assert_eq!(track.year, Some(2022), "{fixture}: year");
            assert_eq!(track.track, Some(7), "{fixture}: track");
            assert_eq!(track.disc, Some(1), "{fixture}: disc");
            assert_eq!(track.track_total, Some(12), "{fixture}: track_total");
            assert_eq!(track.disc_total, Some(2), "{fixture}: disc_total");
            assert_eq!(track.publisher.as_deref(), Some("Sello Original"), "{fixture}: publisher");
            assert_eq!(track.composer.as_deref(), Some("Compositor"), "{fixture}: composer");
            assert_eq!(track.conductor.as_deref(), Some("Director"), "{fixture}: conductor");
            assert_eq!(track.comments.as_deref(), Some("Comentario"), "{fixture}: comments");
            assert_eq!(track.grouping.as_deref(), Some("Agrupación"), "{fixture}: grouping");
        }
    }
}

#[cfg(test)]
mod tree_tests {
    use super::*;

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// Bytes behind a `data:` URI, so a test can decode what the webview gets.
    fn decode_data_uri(uri: &str) -> Vec<u8> {
        use base64::Engine;
        let encoded = uri.split_once("base64,").expect("a base64 data URI").1;
        base64::engine::general_purpose::STANDARD.decode(encoded).unwrap()
    }

    /// Copy the silent fixture and embed `artwork` in it (a real file whose
    /// `(mtime, size)` stamp the cover cache can watch).
    fn track_with_artwork(dir: &Path, name: &str, artwork: &[u8]) -> PathBuf {
        use lofty::prelude::*;
        let path = dir.join(name);
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();

        let mut file = lofty::read_from_path(&path).unwrap();
        if file.primary_tag().is_none() && file.first_tag().is_none() {
            file.insert_tag(lofty::tag::Tag::new(lofty::tag::TagType::Id3v2));
        }
        let tag = if file.primary_tag_mut().is_some() {
            file.primary_tag_mut().unwrap()
        } else {
            file.first_tag_mut().unwrap()
        };
        tag.remove_picture_type(lofty::picture::PictureType::CoverFront);
        tag.push_picture(lofty::picture::Picture::new_unchecked(
            lofty::picture::PictureType::CoverFront,
            Some(lofty::picture::MimeType::Png),
            None,
            artwork.to_vec(),
        ));
        file.save_to_path(&path, lofty::config::WriteOptions::default())
            .unwrap();
        path
    }

    fn width_of(uri: &str) -> u32 {
        image::load_from_memory(&decode_data_uri(uri)).unwrap().width()
    }

    #[test]
    fn serves_a_thumb_at_the_size_the_grid_paints() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let path = track_with_artwork(dir.path(), "grid.mp3", &png_bytes(1416, 1404));

        let cover = embedded_cover_sized(&path, &thumbs, 160).expect("readable").expect("cover extracted");

        assert!(cover.starts_with("data:image/jpeg;base64,"), "re-encoded: {cover}");
        assert!(
            width_of(&cover) <= 160,
            "the webview must not rescale a 1416px picture: {}",
            width_of(&cover)
        );
    }

    #[test]
    fn keeps_a_picture_that_is_already_small() {
        assert!(
            thumb_jpeg(&png_bytes(120, 120), THUMB_DEFAULT).is_none(),
            "no need to re-encode"
        );
    }

    #[test]
    fn serves_a_picture_smaller_than_the_request_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let source = png_bytes(120, 120);
        let path = track_with_artwork(dir.path(), "small.mp3", &source);

        let uri = embedded_cover_sized(&path, &thumbs, 160).unwrap().unwrap();

        assert!(uri.starts_with("data:image/png;base64,"), "original kept: {uri}");
        assert_eq!(decode_data_uri(&uri), source);
        // The picture is already its own thumbnail: it is only stored (one
        // file, so the asset protocol has something to serve), never re-encoded.
        let files: Vec<_> = std::fs::read_dir(&thumbs).unwrap().flatten().collect();
        assert_eq!(files.len(), 1, "one cache file for the picture");
        assert_eq!(std::fs::read(files[0].path()).unwrap(), source);
    }

    #[test]
    fn serves_a_thumb_file_at_a_stable_absolute_path() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let path = track_with_artwork(dir.path(), "url.mp3", &png_bytes(800, 600));

        let file = thumb_file(&path, &thumbs, 160).expect("readable").expect("cover extracted");

        assert!(file.is_absolute(), "the asset protocol needs an absolute path: {file:?}");
        assert_eq!(file.parent(), Some(thumbs.as_path()), "it lives in the thumbs cache");
        assert!(file.to_string_lossy().ends_with("-160.jpg"), "{file:?}");
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            image::load_from_memory(&bytes).unwrap().width() <= 160,
            "the file itself is the thumbnail"
        );

        // The same request answers with the same file, so every painted copy
        // of that album is one URL WebKit decodes once.
        assert_eq!(
            thumb_file(&path, &thumbs, 160).expect("readable"),
            Some(file.clone())
        );
        // Sizes stay apart: the grid asks 160, the big art 300.
        assert_ne!(
            thumb_file(&path, &thumbs, 300).expect("readable").unwrap(),
            file
        );
    }

    #[test]
    fn thumb_file_is_none_without_a_picture() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let path = dir.path().join("no-art.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();

        assert!(thumb_file(&path, &thumbs, 160).expect("readable").is_none());
        assert!(
            thumb_file(Path::new(""), &thumbs, 160)
                .expect("empty path is Ok(None), not an error")
                .is_none()
        );
    }

    #[test]
    fn regenerates_a_thumb_the_cache_lost() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let path = track_with_artwork(dir.path(), "swept.mp3", &png_bytes(800, 600));

        let file = thumb_file(&path, &thumbs, 160).unwrap().unwrap();
        std::fs::remove_file(&file).unwrap();

        // The sweep (or the user) deleted it: a cache hit must not hand the
        // webview a path that no longer exists.
        let again = thumb_file(&path, &thumbs, 160)
            .expect("readable")
            .expect("regenerated");
        assert!(again.exists());
        assert_eq!(again, file, "same picture, same cache file");
    }

    /// Backdate a file so the sweep reads it as retired.
    fn age_by(path: &Path, days: u64) {
        let old = std::time::SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }

    #[test]
    fn names_a_kept_picture_with_its_own_extension() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let source = png_bytes(120, 120);
        let path = track_with_artwork(dir.path(), "kept.mp3", &source);

        let file = thumb_file(&path, &thumbs, 160).expect("readable").expect("cover extracted");

        // The name must describe the bytes: it used to be a fixed `.jpg` even
        // when the stored picture was a PNG, which is a false content type for
        // anything that reads the extension.
        assert!(file.to_string_lossy().ends_with("-160.png"), "{file:?}");
        assert_eq!(std::fs::read(&file).unwrap(), source, "stored verbatim");
        // The inlined form still reports the true type.
        let uri = embedded_cover_sized(&path, &thumbs, 160).unwrap().unwrap();
        assert!(uri.starts_with("data:image/png;base64,"), "{uri}");
    }

    #[test]
    fn finds_a_cached_thumb_by_prefix() {
        let dir = tempfile::tempdir().unwrap();
        // Kept verbatim, so this one is a `.png` and not the `.jpg` default.
        let source = png_bytes(120, 120);

        let file = write_thumb(&source, dir.path(), 160).unwrap();
        assert!(file.to_string_lossy().ends_with("-160.png"), "{file:?}");

        // A second call finds what it already wrote, whatever the extension.
        std::fs::write(&file, b"cached-bytes").unwrap();
        let again = write_thumb(&source, dir.path(), 160).unwrap();

        assert_eq!(again, file, "same picture, same file");
        assert_eq!(std::fs::read(&again).unwrap(), b"cached-bytes");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no variant added");
    }

    #[test]
    fn sweep_retires_every_thumb_extension() {
        let dir = tempfile::tempdir().unwrap();
        let stale_png = dir.path().join("aaaaaa-160.png");
        let fresh_png = dir.path().join("bbbbbb-160.png");
        let fresh_webp = dir.path().join("cccccc-300.webp");
        for file in [&stale_png, &fresh_png, &fresh_webp] {
            std::fs::write(file, b"img").unwrap();
        }
        age_by(&stale_png, 40);

        let removed = sweep_thumbs(dir.path(), THUMB_MAX_AGE);

        assert_eq!(removed, 1, "only the retired thumbnail went");
        assert!(!stale_png.exists(), "an old PNG thumb is cache, not data");
        assert!(fresh_png.exists(), "a thumb still painted survives");
        assert!(fresh_webp.exists(), "every written extension is kept when fresh");
    }

    #[test]
    fn sweep_retires_stale_thumbs_and_keeps_live_ones() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("aaaaaa-160.jpg");
        let fresh = dir.path().join("bbbbbb-160.jpg");
        let other = dir.path().join("notes.txt");
        for file in [&stale, &fresh, &other] {
            std::fs::write(file, b"jpg").unwrap();
        }
        age_by(&stale, 40);
        age_by(&other, 40);

        let removed = sweep_thumbs(dir.path(), THUMB_MAX_AGE);

        assert_eq!(removed, 1, "only the retired thumbnail went");
        assert!(!stale.exists(), "an old thumbnail is a cache entry, not data");
        assert!(fresh.exists(), "a thumbnail the grid still paints survives");
        assert!(other.exists(), "the sweep only owns thumbnail files");
    }

    #[test]
    fn sweep_of_a_missing_dir_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(
            sweep_thumbs(&dir.path().join("no-thumbs-yet"), THUMB_MAX_AGE),
            0,
            "a fresh install has no cache to sweep"
        );
        assert_eq!(sweep_thumbs(dir.path(), THUMB_MAX_AGE), 0, "an empty cache is fine");
    }

    #[test]
    fn clamps_the_requested_size_to_a_sane_range() {
        assert_eq!(clamp_thumb_size(9999), THUMB_MAX);
        assert_eq!(clamp_thumb_size(1), THUMB_MIN);
        assert_eq!(clamp_thumb_size(160), 160);

        // The clamped value is what actually gets encoded, not just a number.
        let source = png_bytes(800, 600);
        let huge = thumb_jpeg(&source, 9999).unwrap();
        assert_eq!(huge, thumb_jpeg(&source, THUMB_MAX).unwrap(), "9999 == 512");
        let tiny = thumb_jpeg(&source, 1).unwrap();
        assert_eq!(tiny, thumb_jpeg(&source, THUMB_MIN).unwrap(), "1 == 64");
        assert!(image::load_from_memory(&tiny).unwrap().width() <= THUMB_MIN);
    }

    #[test]
    fn each_requested_size_gets_its_own_cache_file() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let path = track_with_artwork(dir.path(), "sizes.mp3", &png_bytes(800, 600));

        let small = thumb_file(&path, &thumbs, 160).unwrap().unwrap();
        let big = thumb_file(&path, &thumbs, 300).unwrap().unwrap();

        let written: Vec<_> = std::fs::read_dir(&thumbs)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(written.len(), 2, "one file per (picture, size): {written:?}");
        assert_ne!(small, big);
        let small_width = image::load_from_memory(&std::fs::read(&small).unwrap()).unwrap().width();
        let big_width = image::load_from_memory(&std::fs::read(&big).unwrap()).unwrap().width();
        assert!(small_width <= 160);
        assert!(big_width > 160 && big_width <= 300);
    }

    #[test]
    fn sized_cover_notices_artwork_changed_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        let path = track_with_artwork(dir.path(), "changed.mp3", &png_bytes(400, 400));

        let first = embedded_cover_sized(&path, &thumbs, 160).unwrap().unwrap();
        // Same path, new artwork (a tagger rewrote the file behind our back).
        let path = track_with_artwork(dir.path(), "changed.mp3", &png_bytes(320, 200));
        let second = embedded_cover_sized(&path, &thumbs, 160).unwrap().unwrap();

        assert_ne!(first, second, "a rewritten file must not answer from the cache");
    }

    #[test]
    fn thumbs_a_large_picture_down_to_the_musicbee_size() {
        let source = png_bytes(800, 600);

        let thumb = thumb_jpeg(&source, THUMB_DEFAULT).expect("large pictures are resized");

        let decoded = image::load_from_memory(&thumb).unwrap();
        assert!(decoded.width() <= THUMB_DEFAULT && decoded.height() <= THUMB_DEFAULT);
        // 4:3 source keeps its shape.
        assert!((decoded.width() as f32 / decoded.height() as f32 - 4.0 / 3.0).abs() < 0.1);
        // What matters is the decoded bitmap the webview holds, not the file
        // bytes: 800x600 is 1.9 MP, the thumbnail is at most 0.09 MP.
        let pixels = (decoded.width() * decoded.height()) as f32;
        assert!(pixels <= (THUMB_DEFAULT * THUMB_DEFAULT) as f32);
        assert!(
            thumb.len() < 60_000,
            "a 300px JPEG stays small: {} bytes",
            thumb.len()
        );
    }

    #[test]
    fn caches_the_thumb_by_content_hash() {
        let dir = tempfile::tempdir().unwrap();
        let source = png_bytes(800, 600);

        let first = write_thumb(&source, dir.path(), THUMB_DEFAULT).unwrap();
        let written: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
        assert_eq!(written.len(), 1, "one file per distinct picture");

        // Replace the cached file: a second call must reuse it instead of
        // re-encoding, which is what keeps repeated grids cheap.
        std::fs::write(&first, b"cached-bytes").unwrap();
        let second = write_thumb(&source, dir.path(), THUMB_DEFAULT).unwrap();

        assert_eq!(second, first, "same picture, same file");
        assert_eq!(std::fs::read(&second).unwrap(), b"cached-bytes");
    }

    #[test]
    fn hash_depends_on_the_picture_not_the_path() {
        let a = png_bytes(400, 400);
        let b = png_bytes(401, 400);

        assert_eq!(picture_hash(&a), picture_hash(&a));
        assert_ne!(picture_hash(&a), picture_hash(&b));
        assert_eq!(picture_hash(&a).len(), 32);
    }

    #[test]
    fn cover_cache_reads_the_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("01.flac");
        std::fs::write(&path, b"x").unwrap();

        let cache = Mutex::new(CoverCache::new(8, 1 << 20));
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let load = |_: &Path| {
            reads.fetch_add(1, Ordering::SeqCst);
            Ok::<_, String>(Some("data:image/png;base64,AAAA".to_string()))
        };

        let first = cache_or_load(&cache, &path, THUMB_DEFAULT, load).expect("load ok");
        let second = cache_or_load(&cache, &path, THUMB_DEFAULT, load).expect("load ok");

        assert_eq!(first.as_deref(), Some("data:image/png;base64,AAAA"));
        assert_eq!(second, first, "cache must answer with the same URI");
        assert_eq!(reads.load(Ordering::SeqCst), 1, "the file is read only once");
    }

    #[test]
    fn cover_cache_reads_the_source_once_per_requested_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("04.flac");
        std::fs::write(&path, b"x").unwrap();

        let cache = Mutex::new(CoverCache::new(8, 1 << 20));
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let load = |_: &Path| {
            reads.fetch_add(1, Ordering::SeqCst);
            Ok::<_, String>(Some("data:image/png;base64,AAAA".to_string()))
        };

        let a = cache_or_load(&cache, &path, 160, load).expect("load ok");
        let b = cache_or_load(&cache, &path, 160, load).expect("load ok");
        assert_eq!(b, a, "same size answers from memory");
        assert_eq!(reads.load(Ordering::SeqCst), 1, "one read for the repeated size");

        // A second size is a second variant, not a hit on the 160 entry.
        let c = cache_or_load(&cache, &path, THUMB_DEFAULT, load).expect("load ok");
        assert_eq!(c, a, "the loader is size-agnostic in this test");
        assert_eq!(reads.load(Ordering::SeqCst), 2, "the new size loads once");
    }

    #[test]
    fn cover_cache_remembers_missing_artwork() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("02.flac");
        std::fs::write(&path, b"x").unwrap();

        // Annotated: a loader that only answers `None` gives inference nothing.
        let cache = Mutex::new(CoverCache::<String>::new(8, 1 << 20));
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let load = |_: &Path| {
            reads.fetch_add(1, Ordering::SeqCst);
            Ok::<_, String>(None)
        };

        assert!(cache_or_load(&cache, &path, THUMB_DEFAULT, load)
            .expect("load ok")
            .is_none());
        assert!(cache_or_load(&cache, &path, THUMB_DEFAULT, load)
            .expect("load ok")
            .is_none());

        assert_eq!(reads.load(Ordering::SeqCst), 1, "no-artwork is cached too");
    }

    #[test]
    fn cover_cache_notices_artwork_changed_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("03.flac");
        std::fs::write(&path, b"x").unwrap();

        let cache = Mutex::new(CoverCache::new(8, 1 << 20));
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let load = |_: &Path| {
            reads.fetch_add(1, Ordering::SeqCst);
            Ok::<_, String>(Some(format!(
                "data:image/jpeg;base64,{}",
                "A".repeat(reads.load(Ordering::SeqCst))
            )))
        };

        let first = cache_or_load(&cache, &path, THUMB_DEFAULT, load).unwrap().unwrap();
        // An external tagger adds artwork: same path, different file.
        std::fs::write(&path, b"xxxx").unwrap();
        let second = cache_or_load(&cache, &path, THUMB_DEFAULT, load).unwrap().unwrap();

        assert_ne!(first, second, "a rewritten file must not answer from the cache");
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn cover_cache_evicts_the_least_recently_used() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (dir.path().join("a"), dir.path().join("b"), dir.path().join("c"));
        for file in [&a, &b, &c] {
            std::fs::write(file, b"x").unwrap();
        }

        let mut cache = CoverCache::new(2, 1 << 20);
        cache.insert(a.clone(), THUMB_DEFAULT, Some("a".to_string()));
        cache.insert(b.clone(), THUMB_DEFAULT, Some("b".to_string()));

        // Touch `a` so `b` becomes the oldest entry.
        assert!(cache.get(&a, THUMB_DEFAULT).is_some());

        cache.insert(c.clone(), THUMB_DEFAULT, Some("c".to_string()));

        assert_eq!(cache.len(), 2, "capacity is respected");
        assert!(cache.get(&a, THUMB_DEFAULT).is_some(), "touched entry survives");
        assert!(cache.get(&c, THUMB_DEFAULT).is_some(), "new entry is present");
        assert!(cache.get(&b, THUMB_DEFAULT).is_none(), "oldest entry is evicted");
    }

    #[test]
    fn cover_cache_respects_the_byte_budget() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();

        let mut cache = CoverCache::new(100, 32);
        cache.insert(a.clone(), THUMB_DEFAULT, Some("x".repeat(20)));
        cache.insert(b.clone(), THUMB_DEFAULT, Some("y".repeat(20)));

        assert_eq!(cache.len(), 1, "older cover goes to stay under the budget");
        assert!(cache.get(&b, THUMB_DEFAULT).is_some());
        assert!(cache.get(&a, THUMB_DEFAULT).is_none());
    }

    /// A file that cannot be read (the drive was unmounted, the file is
    /// gone) is `Err`, the transient answer the panel retries — never a
    /// "no artwork" negative.
    #[test]
    fn an_unreadable_file_is_an_error_not_a_negative() {
        let thumbs = tempfile::tempdir().unwrap().path().join("thumbs");
        let missing = std::path::Path::new("/nonexistent-drive-gmusic/01.flac");
        assert!(embedded_cover_sized(missing, &thumbs, 160).is_err());
    }

    /// A failed read is answered but never cached: the next ask reads again
    /// (the drive may have woken up), while a stable negative is cached.
    #[test]
    fn a_failed_read_is_not_memorised_by_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("05.flac");
        std::fs::write(&path, b"x").unwrap();

        let cache = Mutex::new(CoverCache::<String>::new(8, 1 << 20));
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let load = |_: &Path| {
            reads.fetch_add(1, Ordering::SeqCst);
            Err("not readable yet".to_owned())
        };

        assert!(cache_or_load(&cache, &path, 160, load).is_err());
        assert!(cache_or_load(&cache, &path, 160, load).is_err());
        assert_eq!(
            reads.load(Ordering::SeqCst),
            2,
            "a transient failure never becomes a cached negative"
        );
    }

    #[test]
    fn cover_cache_ignores_an_empty_path() {
        assert!(
            embedded_cover(Path::new(""), &tempfile::tempdir().unwrap().path().join("thumbs"))
                .expect("empty path is Ok(None), not an error")
                .is_none()
        );
    }

    #[test]
    fn walk_reports_every_file_it_finds() {
        let dir = tempfile::tempdir().unwrap();
        let album = dir.path().join("Album");
        std::fs::create_dir(&album).unwrap();
        for name in ["a.mp3", "b.flac", "c.ogg"] {
            std::fs::write(album.join(name), b"x").unwrap();
        }
        std::fs::write(album.join("notes.txt"), b"x").unwrap();

        let control = ScanControl::new();
        let mut counts = Vec::new();
        let walk = collect_audio_paths(
            &[dir.path().to_string_lossy().into_owned()],
            &control,
            |found| counts.push(found),
        );

        assert_eq!(walk.failed, 0);
        assert_eq!(walk.paths.len(), 3);
        assert_eq!(walk.dirs.len(), 2, "the root and its only subdirectory");
        counts.sort_unstable();
        assert_eq!(counts, vec![1, 2, 3], "the walk reports its running count");
    }

    #[test]
    fn walk_skips_hidden_files_so_a_leftover_temp_copy_is_never_indexed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("album.mp3"), b"x").unwrap();
        // The cover writer stages a hidden sibling in the same folder; a crash
        // leaves it behind and it must never become a phantom library track.
        std::fs::write(dir.path().join(".album.gmusic-1.mp3"), b"x").unwrap();
        assert!(is_supported(&dir.path().join("album.mp3")));
        assert!(!is_supported(&dir.path().join(".album.gmusic-1.mp3")));

        let control = ScanControl::new();
        let walk = collect_audio_paths(
            &[dir.path().to_string_lossy().into_owned()],
            &control,
            |_| {},
        );

        assert_eq!(walk.failed, 0);
        assert_eq!(walk.paths, vec![dir.path().join("album.mp3")]);
    }

    #[test]
    fn walk_stops_when_the_scan_is_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.mp3"), b"x").unwrap();

        let control = ScanControl::new();
        control.cancel.store(true, Ordering::Relaxed);
        let walk = collect_audio_paths(
            &[dir.path().to_string_lossy().into_owned()],
            &control,
            |_| {},
        );

        assert!(walk.paths.is_empty(), "a cancelled walk collects nothing");
    }

    fn cache_dir_with_two_tracks() -> (tempfile::TempDir, String, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.mp3", "b.mp3"] {
            std::fs::copy(
                format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
                dir.path().join(name),
            )
            .unwrap();
        }
        let cache = dir.path().join("library.db");
        let root = dir.path().to_string_lossy().into_owned();
        (dir, root, cache)
    }

    #[test]
    fn second_scan_reuses_the_stored_rows() {
        let (dir, root, cache_path) = cache_dir_with_two_tracks();

        let first = ScanControl::new();
        scan_all_with_progress(std::slice::from_ref(&root), &first, Some(&cache_path), ScanMode::Full).unwrap();
        assert_eq!(first.snapshot().reused, 0, "nothing stored on the first scan");

        let second = ScanControl::new();
        scan_all_with_progress(std::slice::from_ref(&root), &second, Some(&cache_path), ScanMode::Full).unwrap();

        let progress = second.snapshot();
        assert_eq!(progress.reused, 2, "unchanged files must not be re-read");
        assert_eq!(progress.total, 2);
        assert_eq!(second.tracks.lock().unwrap().as_ref().map(|tracks| tracks.len()), Some(2));
        drop(dir);
    }

    #[test]
    fn changed_files_are_read_again() {
        let (dir, root, cache_path) = cache_dir_with_two_tracks();
        let first = ScanControl::new();
        scan_all_with_progress(std::slice::from_ref(&root), &first, Some(&cache_path), ScanMode::Full).unwrap();

        // Rewriting the file (new size and mtime) must invalidate its entry.
        std::fs::write(dir.path().join("a.mp3"), b"different").unwrap();

        let second = ScanControl::new();
        scan_all_with_progress(std::slice::from_ref(&root), &second, Some(&cache_path), ScanMode::Full).unwrap();

        assert_eq!(second.snapshot().reused, 1, "only the untouched file is reused");
    }

    #[test]
    fn a_corrupt_database_is_ignored_instead_of_failing_the_scan() {
        let (dir, root, cache_path) = cache_dir_with_two_tracks();
        std::fs::write(&cache_path, b"{ not json").unwrap();

        let control = ScanControl::new();
        scan_all_with_progress(&[root], &control, Some(&cache_path), ScanMode::Full).unwrap();

        assert_eq!(control.snapshot().total, 2);
        assert_eq!(control.snapshot().reused, 0);
        drop(dir);
    }

    #[test]
    fn scan_reports_counting_then_finishes_with_the_real_total() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.mp3", "b.mp3"] {
            std::fs::copy(
                format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
                dir.path().join(name),
            )
            .unwrap();
        }

        let control = ScanControl::new();
        scan_all_with_progress(
            &[dir.path().to_string_lossy().into_owned()],
            &control,
            None,
            ScanMode::Full,
        )
        .unwrap();

        let progress = control.snapshot();
        assert!(!progress.counting, "counting ends before tags are read");
        assert!(progress.finished);
        assert_eq!(progress.total, 2);
        assert_eq!(progress.scanned, 2);
        assert_eq!(control.tracks.lock().unwrap().as_ref().map(|tracks| tracks.len()), Some(2));
    }
}

/// The startup quick check (T1): what a start does when nothing changed, and
/// what it does when something did.
///
/// Everything here is filesystem-only (a temp directory and the fixture mp3):
/// no hardware, no network, no timing assertions. "Did it walk?" is answered by
/// [`ScanControl::walks`], never by a clock.
#[cfg(test)]
mod scan_quick_check_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// An mp3 carrying a real ID3 title, so "the tags were read" is observable
    /// in the catalog and not just in the file name.
    fn tagged_mp3(path: &Path, title: &str) {
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            path,
        )
        .unwrap();
        let mut file = lofty::read_from_path(path).unwrap();
        if file.primary_tag().is_none() && file.first_tag().is_none() {
            file.insert_tag(lofty::tag::Tag::new(TagType::Id3v2));
        }
        let tag = if file.primary_tag_mut().is_some() {
            file.primary_tag_mut().unwrap()
        } else {
            file.first_tag_mut().unwrap()
        };
        tag.set_title(title.to_string());
        file.save_to_path(path, lofty::config::WriteOptions::default())
            .unwrap();
    }

    /// Set a directory's mtime to an exact value, so a test can say "this
    /// directory did not change" — or "it changed" — without waiting on the
    /// filesystem's timestamp granularity.
    fn set_dir_mtime(dir: &Path, nanos: i64) {
        let file = std::fs::File::open(dir).unwrap();
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(nanos as u64);
        file.set_times(std::fs::FileTimes::new().set_modified(when))
            .unwrap();
    }

    /// Move a directory's mtime one hour forward.
    ///
    /// Creating or deleting an entry inside it already changes the mtime; this
    /// only removes the filesystem's granularity from the equation, so the test
    /// is about the comparison and not about the clock.
    fn bump_dir_mtime(dir: &Path) {
        let recorded = dir_mtime_ns(dir).expect("directory mtime");
        set_dir_mtime(dir, recorded + 3_600_000_000_000);
    }

    /// Set a directory's permission bits (`0o000` = the walk cannot list it).
    fn set_dir_mode(dir: &Path, mode: u32) {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// A library root, its database, and the configured roots list.
    struct Fixture {
        /// Owns the tree: dropping it removes the whole fixture directory.
        _dir: tempfile::TempDir,
        root: PathBuf,
        db_path: PathBuf,
        roots: Vec<String>,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("music");
            std::fs::create_dir_all(&root).unwrap();
            let db_path = dir.path().join("library.db");
            // The form the configuration stores (`config.json` is written
            // through `normalize_root` too), so a test never compares a
            // spelling the scan would canonicalize away.
            let roots = vec![normalize_root(&root.to_string_lossy())];
            Self {
                _dir: dir,
                root,
                db_path,
                roots,
            }
        }

        /// One pass with its own control: a fresh scan state is what a fresh app
        /// start looks like.
        fn scan(&self, mode: ScanMode) -> (ScanOutcome, Arc<ScanControl>) {
            let control = ScanControl::new();
            let outcome =
                scan_all_with_progress(&self.roots, &control, Some(&self.db_path), mode).unwrap();
            (outcome, control)
        }

        fn db(&self) -> LibraryDb {
            LibraryDb::open(&self.db_path).unwrap()
        }

        fn rows(&self) -> Vec<String> {
            self.db().all().unwrap().into_iter().map(|track| track.path).collect()
        }

        fn titles(&self) -> Vec<String> {
            let mut titles: Vec<String> = self
                .db()
                .all()
                .unwrap()
                .into_iter()
                .map(|track| track.title)
                .collect();
            titles.sort();
            titles
        }

        fn recorded_dirs(&self) -> HashMap<String, RecordedDir> {
            self.db().dirs().unwrap()
        }

        /// A second root inside the same fixture directory, configured too.
        fn add_root(&mut self, name: &str) -> PathBuf {
            let path = self.root.parent().unwrap().join(name);
            std::fs::create_dir_all(&path).unwrap();
            self.roots.push(normalize_root(&path.to_string_lossy()));
            path
        }

        /// What the configuration says now: a folder the user removed here is a
        /// folder the next start has to prune.
        fn set_roots(&mut self, roots: Vec<String>) {
            self.roots = roots;
        }

        fn path_of(&self, path: &Path) -> String {
            normalize_root(&path.to_string_lossy())
        }
    }

    /// S1: the second start of an untouched library serves the catalog and does
    /// not walk the tree at all.
    ///
    /// The first pass records every directory it walked; the second compares
    /// those `mtime_ns` values and stops there — no `read_dir`, no per-file
    /// `stat`, no tag read (`walks` stays at zero on the second control).
    #[test]
    fn an_unchanged_start_answers_from_the_database_without_walking() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");

        let (first, first_control) = lib.scan(ScanMode::Startup);
        assert_eq!(
            first,
            ScanOutcome::Full {
                tracks: 2,
                read: 2,
                reused: 0
            },
            "a database with no recorded directories must walk"
        );
        assert_eq!(first_control.walks.load(Ordering::Relaxed), 1);
        assert_eq!(lib.recorded_dirs().keys().collect::<Vec<_>>(), vec![&lib.roots[0]]);

        let (second, second_control) = lib.scan(ScanMode::Startup);

        assert_eq!(second, ScanOutcome::Unchanged { tracks: 2 });
        assert_eq!(
            second_control.walks.load(Ordering::Relaxed),
            0,
            "the quick check must never walk the tree"
        );
        let progress = second_control.snapshot();
        assert!(!progress.running, "the pass is over");
        assert!(!progress.counting, "nothing was counted: the walk never ran");
        assert!(progress.finished);
        assert_eq!(progress.total, 2);
        let served = second_control.tracks.lock().unwrap();
        let served = served.as_ref().expect("the unchanged pass still serves the rows");
        let mut titles: Vec<String> = served.iter().map(|track| track.title.clone()).collect();
        titles.sort();
        assert_eq!(titles, vec!["First", "Second"]);

        // Nothing to compare against, so nothing is pruned either: a file that
        // disappeared while its directory's mtime is the recorded one survives
        // (the same accepted limitation as the in-place re-tag test below).
        let recorded = dir_mtime_ns(&lib.root).unwrap();
        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        set_dir_mtime(&lib.root, recorded);

        let (still_unchanged, _) = lib.scan(ScanMode::Startup);
        assert_eq!(still_unchanged, ScanOutcome::Unchanged { tracks: 2 });
        assert_eq!(lib.rows().len(), 2, "an unchanged start must not prune");
    }

    /// S2: a new file in a directory the catalog already knows changes that
    /// directory's `mtime_ns`, so the start falls back to the full pass and the
    /// new track arrives with its tags read.
    #[test]
    fn a_new_file_in_a_known_directory_takes_the_full_pass() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        lib.scan(ScanMode::Startup);

        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        bump_dir_mtime(&lib.root);

        let (outcome, control) = lib.scan(ScanMode::Startup);

        assert_eq!(
            outcome,
            ScanOutcome::Full {
                tracks: 2,
                read: 1,
                reused: 1
            },
            "only the new file is read"
        );
        assert_eq!(control.walks.load(Ordering::Relaxed), 1);
        assert_eq!(lib.titles(), vec!["First", "Second"], "the new file's tags were read");
    }

    /// S2: a new **subdirectory** is a new entry in its parent, so it also
    /// forces the full pass (the recorded set does not know it yet).
    #[test]
    fn a_new_subdirectory_takes_the_full_pass() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        lib.scan(ScanMode::Startup);

        let album = lib.root.join("album");
        std::fs::create_dir(&album).unwrap();
        tagged_mp3(&album.join("b.mp3"), "Second");
        bump_dir_mtime(&lib.root);

        let (outcome, _) = lib.scan(ScanMode::Startup);

        assert_eq!(
            outcome,
            ScanOutcome::Full {
                tracks: 2,
                read: 1,
                reused: 1
            }
        );
        assert_eq!(lib.titles(), vec!["First", "Second"]);
        assert!(
            lib.recorded_dirs().contains_key(&album.to_string_lossy().into_owned()),
            "the walk records the new subdirectory too"
        );
    }

    /// S2 / V3: a file deleted while the app was closed leaves the catalog on
    /// the manual scan. The automatic start that walks because of it keeps the
    /// row: deleting is the manual pass's job.
    #[test]
    fn a_file_deleted_between_scans_leaves_the_catalog_on_the_manual_scan() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Startup);

        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);

        let (manual, _) = lib.scan(ScanMode::Full);

        assert!(matches!(manual, ScanOutcome::Full { tracks: 1, .. }), "{manual:?}");
        assert_eq!(
            lib.rows(),
            vec![lib.root.join("a.mp3").to_string_lossy().into_owned()]
        );
    }

    /// S4: a root that is not available cannot prune.
    ///
    /// An unplugged disk leaves the configured root pointing at nothing, so the
    /// walk finds no files for it. Pruning then would read "the user deleted
    /// their whole library" and wipe the rows; the pass must keep them and say
    /// which root was missing.
    #[test]
    fn a_missing_root_keeps_its_rows() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "OnTheDisk");
        let (first, _) = lib.scan(ScanMode::Startup);
        assert_eq!(first, ScanOutcome::Full { tracks: 1, read: 1, reused: 0 });
        let known = lib.rows();
        assert_eq!(known.len(), 1);

        // The external disk is unplugged: the root simply is not there.
        std::fs::remove_dir_all(&lib.root).unwrap();

        // The quick check cannot answer (a recorded directory is gone), so this
        // runs the full pass — the dangerous one before the guard existed.
        let (second, _) = lib.scan(ScanMode::Startup);
        assert!(matches!(second, ScanOutcome::Full { tracks: 1, .. }), "{second:?}");
        assert_eq!(lib.rows(), known, "rows of an unavailable root must survive");

        // Still true on the next start, and on a manual scan.
        lib.scan(ScanMode::Startup);
        lib.scan(ScanMode::Full);
        assert_eq!(lib.rows(), known);
    }

    /// S3: an in-place re-tag keeps its directory's mtime, so the quick check
    /// cannot see it. This is the accepted limitation, pinned: do not "fix" it
    /// by walking at startup — the manual scan is the answer.
    #[test]
    fn an_in_place_retag_is_not_seen_by_the_quick_check_and_the_manual_scan_fixes_it() {
        let lib = Fixture::new();
        let track = lib.root.join("a.mp3");
        tagged_mp3(&track, "First");
        lib.scan(ScanMode::Startup);
        let recorded = dir_mtime_ns(&lib.root).unwrap();

        tagged_mp3(&track, "Second");
        // Rewriting the file in place does not touch its directory; pinning the
        // recorded value makes the test independent of how the tagger writes.
        set_dir_mtime(&lib.root, recorded);

        let (quick, control) = lib.scan(ScanMode::Startup);
        assert_eq!(quick, ScanOutcome::Unchanged { tracks: 1 });
        assert_eq!(control.walks.load(Ordering::Relaxed), 0);
        assert_eq!(lib.titles(), vec!["First"], "the quick check cannot see it");

        // The manual scan is the answer, and it does pick the new tag up.
        let (manual, _) = lib.scan(ScanMode::Full);
        assert_eq!(manual, ScanOutcome::Full { tracks: 1, read: 1, reused: 0 });
        assert_eq!(lib.titles(), vec!["Second"]);
    }

    /// The manual path and the startup path are two different intents: `Full`
    /// never consults the recorded directories, even when they would answer
    /// "unchanged".
    #[test]
    fn a_manual_scan_never_takes_the_quick_check() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        lib.scan(ScanMode::Startup);

        let (outcome, control) = lib.scan(ScanMode::Full);

        assert_eq!(
            outcome,
            ScanOutcome::Full {
                tracks: 1,
                read: 0,
                reused: 1
            },
            "it walks, and the catalog answers the stamp check"
        );
        assert_eq!(control.walks.load(Ordering::Relaxed), 1);
    }

    /// S4: the guard is about **identity**, not about the path existing.
    ///
    /// An external disk that was unmounted leaves its mountpoint behind: an
    /// existing, empty directory. `is_dir()` passes, the walk finds nothing
    /// there, and `remove_missing` would delete every row of that root — the
    /// reported failure (scan → 2 rows, unplug, start → 0 tracks). The pass has
    /// to keep the rows and let the next start compare the device again.
    #[test]
    fn an_empty_mountpoint_keeps_its_rows() {
        let mut lib = Fixture::new();
        let mount = lib.add_root("media-label");
        tagged_mp3(&mount.join("a.mp3"), "First");
        tagged_mp3(&mount.join("b.mp3"), "Second");
        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 2, read: 2, reused: 0 });
        assert_eq!(lib.rows().len(), 2, "precondition");

        // The disk is gone: the mountpoint directory stays, empty.
        std::fs::remove_file(mount.join("a.mp3")).unwrap();
        std::fs::remove_file(mount.join("b.mp3")).unwrap();
        bump_dir_mtime(&mount);

        let (second, control) = lib.scan(ScanMode::Startup);

        assert!(
            matches!(second, ScanOutcome::Full { .. }),
            "an empty root cannot be answered by the quick check: {second:?}"
        );
        assert_eq!(control.walks.load(Ordering::Relaxed), 1);
        assert_eq!(
            lib.rows().len(),
            2,
            "S4: the rows of an existing but empty root must survive"
        );
    }

    /// S4: a subdirectory the walk cannot list (EACCES) hides files from this
    /// pass, so pruning would delete them. And because the walk never recorded
    /// that directory, the next start must not answer "unchanged" from a set
    /// that never saw it: correctness over speed.
    #[test]
    fn an_unlistable_subdirectory_keeps_its_rows_and_the_next_start_walks() {
        let lib = Fixture::new();
        let album = lib.root.join("album");
        std::fs::create_dir_all(&album).unwrap();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&album.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        assert_eq!(lib.rows().len(), 2, "precondition");

        set_dir_mode(&album, 0o000);
        let (manual, control) = lib.scan(ScanMode::Full);
        let after_manual = lib.rows();
        set_dir_mode(&album, 0o755);

        assert_eq!(control.snapshot().failed, 1, "the walk could not list it");
        assert!(matches!(manual, ScanOutcome::Full { .. }), "{manual:?}");
        assert_eq!(
            after_manual.len(),
            2,
            "a directory the walk could not list must not prune its files"
        );

        // Permissions are back: the next start must walk, not serve the set the
        // incomplete pass would have written.
        let (next, next_control) = lib.scan(ScanMode::Startup);

        assert_eq!(
            next_control.walks.load(Ordering::Relaxed),
            1,
            "an incomplete walk must leave no directory set to trust"
        );
        assert!(matches!(next, ScanOutcome::Full { .. }), "{next:?}");
        assert_eq!(lib.rows().len(), 2, "the file is readable again and still listed");
    }

    /// S1: a folder removed from the configuration is no longer configured, so
    /// the start has to walk — and the walk is still a start, so the rows wait
    /// for the manual scan. The quick check must reject a recorded directory
    /// that no longer sits under any configured root.
    #[test]
    fn a_root_removed_from_the_configuration_takes_the_full_pass() {
        let mut lib = Fixture::new();
        let second = lib.add_root("second");
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&second.join("b.mp3"), "Second");
        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 2, read: 2, reused: 0 });

        let kept = lib.path_of(&lib.root);
        lib.set_roots(vec![kept.clone()]);

        let (walked, control) = lib.scan(ScanMode::Startup);

        assert_eq!(
            control.walks.load(Ordering::Relaxed),
            1,
            "a recorded directory outside the configuration must not be served"
        );
        assert_eq!(
            walked,
            ScanOutcome::Full { tracks: 2, read: 0, reused: 1 },
            "an automatic pass keeps the rows of the folder it no longer walks"
        );

        let (manual, _) = lib.scan(ScanMode::Full);
        assert_eq!(
            manual,
            ScanOutcome::Full { tracks: 1, read: 0, reused: 1 },
            "the removed folder's rows are pruned by the manual scan"
        );
        assert_eq!(lib.rows(), vec![lib.root.join("a.mp3").to_string_lossy().into_owned()]);
    }

    /// S1: a root added to the configuration has no history, so the start walks
    /// instead of answering from the folders it already knows.
    #[test]
    fn a_root_added_to_the_configuration_walks() {
        let mut lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        lib.scan(ScanMode::Startup);

        let added = lib.add_root("added");
        tagged_mp3(&added.join("b.mp3"), "Second");

        let (outcome, _) = lib.scan(ScanMode::Startup);

        assert_eq!(outcome, ScanOutcome::Full { tracks: 2, read: 1, reused: 1 });
    }

    /// S1: a recorded subdirectory that disappeared forces the walk even when
    /// its parent's mtime was pinned back to the recorded value.
    #[test]
    fn a_deleted_recorded_directory_takes_the_full_pass() {
        let lib = Fixture::new();
        let album = lib.root.join("album");
        std::fs::create_dir_all(&album).unwrap();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&album.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        let recorded = dir_mtime_ns(&lib.root).unwrap();

        std::fs::remove_dir_all(&album).unwrap();
        set_dir_mtime(&lib.root, recorded);

        let (outcome, _) = lib.scan(ScanMode::Startup);

        assert_eq!(
            outcome,
            ScanOutcome::Full { tracks: 2, read: 0, reused: 1 },
            "a start walks but keeps the row of the folder that left"
        );
        assert_eq!(
            lib.recorded_dirs().keys().collect::<Vec<_>>(),
            vec![&lib.roots[0]],
            "the deleted directory is not recorded again"
        );

        let (manual, _) = lib.scan(ScanMode::Full);
        assert_eq!(
            manual,
            ScanOutcome::Full { tracks: 1, read: 0, reused: 1 },
            "the manual scan applies the deletion"
        );
    }

    /// S5: a database whose `dirs` table is empty (fresh, or just upgraded from
    /// v2) has no history to compare, so the first start walks.
    #[test]
    fn an_empty_recorded_directory_set_walks() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute("DELETE FROM dirs", [])
            .unwrap();

        let (outcome, control) = lib.scan(ScanMode::Startup);

        assert_eq!(control.walks.load(Ordering::Relaxed), 1);
        assert_eq!(outcome, ScanOutcome::Full { tracks: 2, read: 0, reused: 2 });
    }

    /// S2: a symlinked subfolder is walked through its target, so a file added
    /// behind the link changes the mtime the quick check compares.
    #[test]
    fn a_file_added_behind_a_symlinked_folder_takes_the_full_pass() {
        let lib = Fixture::new();
        let outside = lib.root.parent().unwrap().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&outside.join("c.mp3"), "LinkedOne");
        std::os::unix::fs::symlink(&outside, lib.root.join("linked")).unwrap();
        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 2, read: 2, reused: 0 });

        tagged_mp3(&outside.join("d.mp3"), "LinkedTwo");
        bump_dir_mtime(&outside);

        let (outcome, _) = lib.scan(ScanMode::Startup);

        assert_eq!(outcome, ScanOutcome::Full { tracks: 3, read: 1, reused: 2 });
    }

    /// The device is part of a directory's identity. A recorded `dev` that no
    /// longer matches what the path is on cannot answer "unchanged": it is
    /// exactly what an unmounted disk looks like from the quick check's side. A
    /// second device is not available in a test, so the wrong value is written
    /// straight into the walk cache.
    #[test]
    fn a_directory_recorded_on_another_device_takes_the_full_pass() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        assert_eq!(lib.rows().len(), 2, "precondition");

        let root = lib.path_of(&lib.root);
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute("UPDATE dirs SET dev = dev + 1 WHERE path = ?1", [&root])
            .unwrap();

        let (outcome, control) = lib.scan(ScanMode::Startup);

        assert_eq!(
            control.walks.load(Ordering::Relaxed),
            1,
            "another device is not the recorded tree"
        );
        assert!(matches!(outcome, ScanOutcome::Full { .. }), "{outcome:?}");
        assert_eq!(
            lib.rows().len(), 2,
            "the walk that answers it still sees both files"
        );
    }

    /// S4: the guard is about the **pass**, not about one root. One root that
    /// found nothing blocks the deletions a healthy root would allow: deferring
    /// a deletion one start is the cheap mistake, deleting a library is not.
    #[test]
    fn one_empty_root_defers_the_deletions_of_a_healthy_root() {
        let mut lib = Fixture::new();
        let empty = lib.add_root("empty");
        tagged_mp3(&lib.root.join("x.mp3"), "X");
        tagged_mp3(&lib.root.join("y.mp3"), "Y");
        tagged_mp3(&empty.join("z.mp3"), "Z");
        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 3, read: 3, reused: 0 });

        // The healthy root loses one file, the other root loses its only one.
        std::fs::remove_file(lib.root.join("y.mp3")).unwrap();
        std::fs::remove_file(empty.join("z.mp3")).unwrap();
        bump_dir_mtime(&lib.root);
        bump_dir_mtime(&empty);

        let (second, _) = lib.scan(ScanMode::Full);

        assert!(matches!(second, ScanOutcome::Full { .. }), "{second:?}");
        assert_eq!(
            lib.rows().len(),
            3,
            "the empty root must defer the healthy root's deletion too"
        );
    }

    /// S4: guard (d) asks whether **this** root still has files, so its prefix
    /// has to stop at the separator. `music` emptied while `music2` still holds
    /// its file is not "the root is fine".
    #[test]
    fn an_emptied_root_blocks_the_pass_even_with_rows_in_a_sibling_root() {
        let mut lib = Fixture::new();
        let sibling = lib.add_root("music2");
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&sibling.join("b.mp3"), "Sibling");
        lib.scan(ScanMode::Full);

        std::fs::remove_file(lib.root.join("a.mp3")).unwrap();
        bump_dir_mtime(&lib.root);

        let (outcome, _) = lib.scan(ScanMode::Full);

        assert!(matches!(outcome, ScanOutcome::Full { .. }), "{outcome:?}");
        assert_eq!(
            lib.rows().len(),
            2,
            "a sibling root's rows do not stand in for the emptied one"
        );
    }


    /// R3-004 / R4-002: only a **dangling** link means a subtree the walk could
    /// not see. A symlink to a real non-audio file (cover art next to the
    /// tracks) used to count as `failed`, which cleared `dirs` on every pass and
    /// disabled the quick check for a perfectly valid library.
    #[test]
    fn a_cover_symlink_does_not_make_the_walk_incomplete() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        std::fs::write(lib.root.join("cover.jpg"), b"jpeg-bytes").unwrap();
        std::os::unix::fs::symlink(
            lib.root.join("cover.jpg"),
            lib.root.join("cover-link.jpg"),
        )
        .unwrap();

        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 1, read: 1, reused: 0 });
        assert_eq!(lib.rows().len(), 1);

        let (second, control) = lib.scan(ScanMode::Startup);

        assert_eq!(
            second,
            ScanOutcome::Unchanged { tracks: 1 },
            "a link to a real file is not a subtree the walk lost"
        );
        assert_eq!(control.walks.load(Ordering::Relaxed), 0, "no walk on the hit");
    }

    /// R3-003: the guard claimed to read the root identity but only iterated the
    /// walk cache, which an incomplete pass clears. With `dirs` gone and `roots`
    /// recording another device, a manual pass with the disk out used to prune
    /// that disk's rows as long as some file made the root look non-empty.
    #[test]
    fn a_cleared_walk_cache_still_blocks_a_root_on_another_device() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        assert_eq!(lib.rows().len(), 2, "precondition");

        // The disk is out: its mountpoint sits on the parent's device and holds
        // a stray file, and an earlier incomplete pass left no walk cache.
        let conn = rusqlite::Connection::open(&lib.db_path).unwrap();
        conn.execute_batch("UPDATE roots SET dev = dev + 1; DELETE FROM dirs;")
            .unwrap();
        // The disk is away: its files are not visible, only the mountpoint is,
        // and a stray file landed in it so the root does not look empty.
        std::fs::remove_file(lib.root.join("a.mp3")).unwrap();
        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        std::fs::write(lib.root.join("stray.mp3"), b"not audio").unwrap();
        bump_dir_mtime(&lib.root);

        let (outcome, _) = lib.scan(ScanMode::Full);

        assert!(matches!(outcome, ScanOutcome::Full { .. }), "{outcome:?}");
        let rows = lib.rows();
        assert!(
            rows.contains(&lib.path_of(&lib.root.join("a.mp3")))
                && rows.contains(&lib.path_of(&lib.root.join("b.mp3"))),
            "the recorded device, not the walk cache, keeps the rows: {rows:?}"
        );
    }

    /// R3-001 / R4-001: the root's spelling is the key `tracks` and `ratings`
    /// are stored under, so normalizing must never resolve a symlink. A library
    /// configured through a link keeps its link keys after the upgrade; resolving
    /// them to the target would make the next manual pass prune rows that exist
    /// and orphan the user's stars (docs/DB-MIGRATIONS.md: a rescan cannot
    /// rebuild them).
    #[test]
    fn a_root_configured_through_a_symlink_keeps_its_spelling() {
        let outside = tempfile::tempdir().unwrap();
        let real = outside.path().join("real-music");
        std::fs::create_dir_all(&real).unwrap();
        tagged_mp3(&real.join("a.mp3"), "First");

        let lib = Fixture::new();
        let link = lib.root.join("music-link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let configured = lib.path_of(&link);
        let mut lib = lib;
        lib.set_roots(vec![configured.clone()]);

        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 1, read: 1, reused: 0 });

        // The key is the link, not the target: that is what the row and the star
        // are stored under, and what a later pass must keep pruning against.
        let rows = lib.rows();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(
            rows[0].starts_with(&configured),
            "the row keeps the configured spelling: {rows:?}"
        );
        assert!(
            !rows[0].starts_with(real.to_string_lossy().as_ref()),
            "the resolved target must not become the key: {rows:?}"
        );
        assert_eq!(
            super::normalize_root(&configured),
            configured,
            "normalizing an existing symlinked root must not resolve it"
        );
        assert_eq!(
            super::normalize_root(&format!("{configured}//./")),
            configured,
            "a doubled separator and a `.` segment are the same spelling"
        );
        assert_eq!(
            super::normalize_root(&format!("{configured}/sub/..")),
            configured,
            "`..` is resolved lexically, without touching the filesystem"
        );
    }

    /// S4 / N2: guard (d) compares the catalog's rows against the configured
    /// root, so the root has to be in one canonical form. A hand-edited
    /// `config.json` can carry `.../disk/`; the extra separator built the prefix
    /// `.../disk//`, which matches no row, so the guard read "the folder is
    /// empty and the catalog says nothing about it" and pruned the whole root.
    #[test]
    fn a_root_with_a_trailing_separator_still_blocks_the_prune() {
        let mut lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        let slashed = format!("{}/", lib.path_of(&lib.root));
        lib.set_roots(vec![slashed]);
        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 2, read: 2, reused: 0 });

        // The disk is gone: the mountpoint stays, empty.
        std::fs::remove_file(lib.root.join("a.mp3")).unwrap();
        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);
        // No recorded identity left, so only the empty-root condition can block
        // the prune.
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute("DELETE FROM roots", [])
            .unwrap();

        let (outcome, _) = lib.scan(ScanMode::Full);

        assert!(matches!(outcome, ScanOutcome::Full { .. }), "{outcome:?}");
        assert_eq!(
            lib.rows().len(),
            2,
            "an empty root must block the prune however it is spelled"
        );
    }

    /// The control of the trailing-separator case: written the usual way, the
    /// same empty root with no recorded identity is blocked by guard (d), and
    /// normalizing the root must keep it that way.
    #[test]
    fn an_empty_root_without_a_record_still_blocks_the_prune() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);

        std::fs::remove_file(lib.root.join("a.mp3")).unwrap();
        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute("DELETE FROM roots", [])
            .unwrap();

        let (outcome, _) = lib.scan(ScanMode::Full);

        assert!(matches!(outcome, ScanOutcome::Full { .. }), "{outcome:?}");
        assert_eq!(lib.rows().len(), 2, "the empty root blocks an explicit pass too");
    }

    /// S4 / N3: a subfolder that is a symlink to an unplugged disk. `is_dir()`
    /// is false for a dangling link, so the walk skipped the subtree without
    /// counting it as failed, and the prune deleted its rows silently (2 rows
    /// → 1, `failed = 0`). A subtree the walk cannot see has to make the pass
    /// incomplete, exactly like a directory it cannot list.
    #[test]
    fn a_dangling_symlinked_folder_keeps_its_rows() {
        let lib = Fixture::new();
        let disk = lib.root.parent().unwrap().join("disk-album");
        std::fs::create_dir_all(&disk).unwrap();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&disk.join("c.mp3"), "OnTheLink");
        std::os::unix::fs::symlink(&disk, lib.root.join("link")).unwrap();
        let (first, _) = lib.scan(ScanMode::Full);
        assert_eq!(first, ScanOutcome::Full { tracks: 2, read: 2, reused: 0 });

        // The disk behind the link is unplugged: the link now points at nothing.
        std::fs::rename(&disk, lib.root.parent().unwrap().join("disk-album.unplugged"))
            .unwrap();

        let (outcome, control) = lib.scan(ScanMode::Full);

        assert_eq!(
            control.snapshot().failed,
            1,
            "a subtree the walk cannot see is a failed directory"
        );
        assert!(matches!(outcome, ScanOutcome::Full { .. }), "{outcome:?}");
        assert_eq!(
            lib.rows().len(),
            2,
            "a subtree behind a dangling link must not be pruned"
        );
    }

    /// S4 / N1: the recorded root identity has to survive a **blocked** pass.
    ///
    /// The pass that finds the mountpoint empty is blocked but is otherwise
    /// complete, and it used to rewrite the recorded identity with the device it
    /// saw — the parent's. One start later a stray file in the mountpoint
    /// defeated the empty-root condition, the device matched what had just been
    /// written, and the disk's rows were pruned (2 → 1). Under the V3 policy the
    /// automatic start deletes nothing at all, and a record is only ever added
    /// by a start; the identity assertion below is what still has to hold.
    ///
    /// A real unmount is not available in a test, so the recorded identity is
    /// moved to another device straight in the database: that is exactly the
    /// state the pass after the unplug finds.
    #[test]
    fn a_blocked_pass_keeps_the_recorded_root_identity() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        let root = lib.path_of(&lib.root);
        let connection = rusqlite::Connection::open(&lib.db_path).unwrap();
        let mounted: i64 = connection
            .query_row("SELECT dev FROM roots WHERE path = ?1", [&root], |row| row.get(0))
            .unwrap();
        let unmounted = mounted + 1;
        connection
            .execute(
                "UPDATE roots SET dev = ?2 WHERE path = ?1",
                rusqlite::params![&root, unmounted],
            )
            .unwrap();

        // The disk is gone and its mountpoint is empty.
        std::fs::remove_file(lib.root.join("a.mp3")).unwrap();
        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);

        let (blocked, _) = lib.scan(ScanMode::Full);

        assert!(matches!(blocked, ScanOutcome::Full { .. }), "{blocked:?}");
        assert_eq!(lib.rows().len(), 2, "the empty mountpoint blocked the prune");
        let stored: i64 = connection
            .query_row("SELECT dev FROM roots WHERE path = ?1", [&root], |row| row.get(0))
            .unwrap();
        assert_eq!(
            stored, unmounted,
            "a blocked pass must not rewrite the recorded identity"
        );

        // One start later the user drops a file into the empty mountpoint: the
        // root is no longer empty, so the empty-root condition cannot save the
        // rows any more. The identity does, because an automatic start never
        // deletes rows (V3) and never rewrites the recorded device.
        tagged_mp3(&lib.root.join("stray.mp3"), "Stray");
        bump_dir_mtime(&lib.root);

        let (next, _) = lib.scan(ScanMode::Startup);

        assert!(matches!(next, ScanOutcome::Full { .. }), "{next:?}");
        let rows = lib.rows();
        for name in ["a.mp3", "b.mp3"] {
            let path = lib.path_of(&lib.root.join(name));
            assert!(rows.contains(&path), "the disk's rows survive: {rows:?}");
        }
        let stored: i64 = connection
            .query_row("SELECT dev FROM roots WHERE path = ?1", [&root], |row| row.get(0))
            .unwrap();
        assert_eq!(
            stored, unmounted,
            "the recorded identity still belongs to the pass that wrote it"
        );
    }

    /// S4 / N4: a database written by the previous build carried the same
    /// `user_version` with a different `dirs` shape, so every pass failed to
    /// read it (`no such column: dev`) and a deletion never propagated: nothing
    /// was lost, but the catalog stopped following the disk. Both tables are a
    /// rebuildable cache, so the upgrade rebuilds them.
    #[test]
    fn a_database_written_by_the_previous_build_still_propagates_deletions() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        // The earlier build recorded paths and mtimes only, on the same marker.
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute_batch(
                "DROP TABLE dirs;
                 CREATE TABLE dirs (path TEXT PRIMARY KEY, mtime_ns INTEGER NOT NULL);
                 INSERT INTO dirs VALUES ('placeholder', 1);",
            )
            .unwrap();

        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);

        let (outcome, _) = lib.scan(ScanMode::Full);

        assert!(matches!(outcome, ScanOutcome::Full { tracks: 1, .. }), "{outcome:?}");
        assert_eq!(
            lib.rows(),
            vec![lib.root.join("a.mp3").to_string_lossy().into_owned()],
            "a deletion has to reach the catalog again"
        );
    }

    /// V3 (i): deleting rows is only allowed on an explicitly requested pass.
    ///
    /// An automatic start adds and updates rows and never deletes, even when
    /// every condition of the explicit pass would hold: complete walk, present
    /// roots, matching devices, files found. The deletion waits for the manual
    /// scan, which is the user saying "this is my library now".
    #[test]
    fn an_automatic_start_never_deletes() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Startup);

        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);

        let (outcome, _) = lib.scan(ScanMode::Startup);

        assert!(
            matches!(outcome, ScanOutcome::Full { tracks: 2, .. }),
            "an automatic start keeps the row it did not see: {outcome:?}"
        );
        assert_eq!(lib.rows().len(), 2, "an automatic start never deletes");

        // The manual scan is the pass that applies the deletion.
        let (manual, _) = lib.scan(ScanMode::Full);
        assert!(matches!(manual, ScanOutcome::Full { tracks: 1, .. }), "{manual:?}");
        assert_eq!(lib.rows(), vec![lib.path_of(&lib.root.join("a.mp3"))]);
    }

    /// V3 (iii) / rule 5: the recorded per-directory `dev` in `dirs` is the
    /// authority for a nested mount. A recorded directory whose device changed
    /// is not the same tree, so an explicit pass keeps its rows and says why.
    ///
    /// A test cannot unmount anything, so the recorded device moves instead:
    /// that is exactly the state the pass finds after the nested mount goes
    /// away.
    #[test]
    fn a_nested_directory_on_another_device_blocks_the_manual_prune() {
        let lib = Fixture::new();
        let album = lib.root.join("album");
        std::fs::create_dir_all(&album).unwrap();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&album.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        assert_eq!(lib.rows().len(), 2, "precondition");

        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute(
                "UPDATE dirs SET dev = dev + 1 WHERE path = ?1",
                [lib.path_of(&album)],
            )
            .unwrap();
        std::fs::remove_file(album.join("b.mp3")).unwrap();
        bump_dir_mtime(&album);

        let (outcome, _) = lib.scan(ScanMode::Full);

        assert!(matches!(outcome, ScanOutcome::Full { .. }), "{outcome:?}");
        assert_eq!(
            lib.rows().len(),
            2,
            "a subtree that is not on its recorded filesystem is not gone"
        );

        // The pass logs the reason and the gate is where it comes from.
        let db = lib.db();
        let reason = prune_blocker(
            &lib.roots,
            &[lib.root.join("a.mp3")],
            0,
            &db.dirs().unwrap(),
            &[],
            &db,
        )
        .expect("the gate blocks the prune");
        assert!(reason.contains("another filesystem"), "{reason}");
        assert!(reason.contains(&lib.path_of(&album)), "{reason}");
    }

    /// V3 (v): the first start after the upgrade. The migration leaves `dirs`
    /// and `roots` empty, so the pass has no identity to compare: it walks, it
    /// keeps every row, and it records the identity of a root that has files.
    #[test]
    fn the_first_start_after_the_upgrade_records_the_identity_and_deletes_nothing() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        // Exactly what the 3 → 4 migration leaves behind.
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute_batch("DELETE FROM dirs; DELETE FROM roots;")
            .unwrap();

        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);

        let (outcome, _) = lib.scan(ScanMode::Startup);

        assert_eq!(
            outcome,
            ScanOutcome::Full { tracks: 2, read: 0, reused: 1 },
            "a start with no identity walks and keeps the rows"
        );
        assert_eq!(lib.rows().len(), 2, "no deletion on the first start");
        let recorded = lib.db().roots().unwrap();
        assert_eq!(
            recorded.get(&lib.roots[0]).map(|record| record.files),
            Some(1),
            "the complete walk records the identity of the root that has files"
        );
    }

    /// V3 (vi) / rule 3: a disk that comes back on another device id. The
    /// automatic start keeps the rows and the recorded device; the manual scan
    /// re-learns the identity and applies the deletion.
    ///
    /// A test cannot unplug anything, so both recorded devices move instead:
    /// that is exactly the state the passes after the replug find.
    #[test]
    fn a_replug_on_another_device_id_blocks_every_pass_until_the_identity_is_dropped() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&lib.root.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);
        let root = lib.roots[0].clone();
        let mounted = lib.db().roots().unwrap().get(&root).unwrap().dev;
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute_batch("UPDATE roots SET dev = dev + 1; UPDATE dirs SET dev = dev + 1;")
            .unwrap();
        std::fs::remove_file(lib.root.join("b.mp3")).unwrap();
        bump_dir_mtime(&lib.root);

        let (startup, _) = lib.scan(ScanMode::Startup);

        assert_eq!(startup, ScanOutcome::Full { tracks: 2, read: 0, reused: 1 });
        assert_eq!(lib.rows().len(), 2, "an automatic start never deletes");
        assert_eq!(
            lib.db().roots().unwrap().get(&root).unwrap().dev,
            mounted + 1,
            "and it never rewrites the recorded device"
        );

        // V4: the manual pass does not re-learn either. A stray file in an
        // unplugged mountpoint has the mountpoint on the parent's device, and
        // trusting that identity is how a disk's rows die. Dropping the identity
        // (remove the folder from the configuration, add it back) is the way out.
        let (manual, _) = lib.scan(ScanMode::Full);

        assert_eq!(
            manual,
            ScanOutcome::Full { tracks: 2, read: 0, reused: 1 },
            "the manual pass refuses to prune a tree on another device"
        );
        assert_eq!(lib.rows().len(), 2, "the deletion stays pending");
        assert_eq!(
            lib.db().roots().unwrap().get(&root).unwrap().dev,
            mounted + 1,
            "the manual pass keeps the record it cannot trust either"
        );
    }

    /// V3 (ii): an explicit pass with a complete walk on the recorded devices
    /// prunes. This is the pass the policy keeps, and it has to actually work.
    #[test]
    fn a_manual_pass_prunes_when_the_walk_is_complete_and_the_devices_match() {
        let lib = Fixture::new();
        let album = lib.root.join("album");
        std::fs::create_dir_all(&album).unwrap();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        tagged_mp3(&album.join("b.mp3"), "Second");
        lib.scan(ScanMode::Full);

        std::fs::remove_file(album.join("b.mp3")).unwrap();
        bump_dir_mtime(&album);

        let (manual, control) = lib.scan(ScanMode::Full);

        assert_eq!(control.snapshot().failed, 0, "the walk was complete");
        assert_eq!(manual, ScanOutcome::Full { tracks: 1, read: 0, reused: 1 });
        assert_eq!(lib.rows(), vec![lib.path_of(&lib.root.join("a.mp3"))]);
    }

    /// Rule 1 of the policy: the deletion entry point itself refuses an
    /// automatic pass, even with a keep-set that would delete everything and a
    /// walk that met every condition. "The startup path cannot reach
    /// `remove_missing`" is a property of this function, not of the conditions
    /// above it: no pass shape can talk it into deleting.
    #[test]
    fn the_automatic_pass_cannot_delete_even_with_every_condition_met() {
        let lib = Fixture::new();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        lib.scan(ScanMode::Full);
        let mut db = lib.db();

        let removed = prune_rows(ScanMode::Startup, &mut db, &HashSet::new());

        assert_eq!(removed, 0, "an automatic pass deletes nothing");
        assert_eq!(db.all().unwrap().len(), 1, "the row is still there");
    }

    /// V3 (iv) / rule 4: every respelling of the same folder is one key.
    ///
    /// `//` and a `..` hop used to stay distinct keys, so one file became two
    /// rows and the recorded identity belonged to a spelling the disk never
    /// had. The automatic pass still refuses to overwrite a recorded identity.
    #[test]
    fn a_respelled_root_is_one_key_and_the_automatic_pass_keeps_the_identity() {
        let mut lib = Fixture::new();
        let album = lib.root.join("album");
        std::fs::create_dir_all(&album).unwrap();
        tagged_mp3(&lib.root.join("a.mp3"), "First");
        let root = lib.path_of(&lib.root);
        lib.set_roots(vec![
            root.clone(),
            format!("{root}//"),
            format!("{root}/album/.."),
        ]);

        let (first, _) = lib.scan(ScanMode::Full);

        assert_eq!(
            first,
            ScanOutcome::Full { tracks: 1, read: 1, reused: 0 },
            "one file is one row however the root is spelled"
        );
        let mut keys: Vec<String> = lib.recorded_dirs().into_keys().collect();
        keys.sort();
        let mut expected = vec![root.clone(), format!("{root}/album")];
        expected.sort();
        assert_eq!(keys, expected, "one canonical key per directory");

        // The recorded identity belongs to the pass that wrote it: an automatic
        // start adds the roots it has never seen and never rewrites one. The
        // devices move like a replug moves them, so the start has to walk.
        let recorded_dev = lib.db().roots().unwrap().get(&root).unwrap().dev;
        rusqlite::Connection::open(&lib.db_path)
            .unwrap()
            .execute_batch("UPDATE roots SET dev = dev + 1; UPDATE dirs SET dev = dev + 1;")
            .unwrap();

        let (second, _) = lib.scan(ScanMode::Startup);

        assert!(matches!(second, ScanOutcome::Full { .. }), "{second:?}");
        let stored = lib.db().roots().unwrap();
        assert_eq!(stored.len(), 1, "one root, one identity");
        assert_eq!(
            stored.get(&root).unwrap().dev,
            recorded_dev + 1,
            "an automatic pass must not overwrite the recorded identity"
        );
    }
}

#[cfg(test)]
mod scan_begin_tests {
    use super::{ScanBegin, ScanControl, ScanMode};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// The banner contract rests on one fact: at most one pass ever owns the
    /// scan. Two owners would mean the first finisher marks `running:false`
    /// while the second still walks, and every reader — the frontend first —
    /// takes that for a quick-check hit. Measured RED before the claim was
    /// made atomic (the window in `begin` was widened with the sleep that
    /// stood for the lock gap): both threads walked.
    #[test]
    fn two_concurrent_begins_hand_out_exactly_one_walk() {
        for round in 0..50 {
            let control = ScanControl::new();
            let walks = Arc::new(AtomicUsize::new(0));
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let handles: Vec<_> = (0..2)
                .map(|_| {
                    let control = Arc::clone(&control);
                    let walks = Arc::clone(&walks);
                    let barrier = Arc::clone(&barrier);
                    std::thread::spawn(move || {
                        barrier.wait();
                        if let ScanBegin::Walk(..) = control.begin(false) {
                            walks.fetch_add(1, Ordering::SeqCst);
                        }
                    })
                })
                .collect();
            for handle in handles {
                handle.join().unwrap();
            }
            assert_eq!(
                walks.load(Ordering::SeqCst),
                1,
                "round {round}: a second caller may not claim a scan that is already claimed"
            );
        }
    }

    /// The startup pass claims; every later request attaches to it while it
    /// decides, and the claim snapshot is what its own caller reports.
    #[test]
    fn the_first_begin_claims_and_later_callers_attach_to_the_live_pass() {
        let control = ScanControl::new();
        let ScanBegin::Walk(mode, claim) = control.begin(false) else {
            panic!("a free control must hand out a walk");
        };
        assert!(matches!(mode, ScanMode::Startup));
        assert!(claim.running);
        let late = control.begin(false);
        let ScanBegin::Attach(snapshot) = late else {
            panic!("a claimed scan must not be walked twice");
        };
        assert!(snapshot.running);
    }

    /// The recorded debt (R3-002/R4-003): a rescan the user asked for must
    /// never be swallowed by a startup quick-check hit that races it. While
    /// the startup pass is still deciding, a forced request lands on it.
    #[test]
    fn a_forced_request_during_the_quick_check_window_is_not_swallowed() {
        let control = ScanControl::new();
        assert!(matches!(control.begin(false), ScanBegin::Walk(..)));
        let ScanBegin::Attach(_) = control.begin(true) else {
            panic!("a running pass is attached to, not claimed again");
        };
        assert!(
            control.take_force_request(),
            "the startup pass owes the user a walk, not a cache answer"
        );
        assert!(!control.take_force_request(), "the request is served once");

        // Once the window is closed the tree is being walked: the walk itself
        // is the answer, so an attach must not leave a stale request behind.
        control.close_quick_window();
        let ScanBegin::Attach(_) = control.begin(true) else {
            panic!("a running walk is attached to");
        };
        assert!(!control.take_force_request());
    }

    /// The forced upgrade never runs the walk on the finished claim the
    /// quick check left behind (review finding R3-001): `reclaim` re-owns
    /// the control first, so no second `begin` can slip in while the walk
    /// runs, and a claim that was already taken elsewhere stops this spawn
    /// instead of double-scanning.
    #[test]
    fn a_reclaim_takes_back_a_finished_claim_and_refuses_a_live_one() {
        let control = ScanControl::new();
        let ScanBegin::Walk(_, _) = control.begin(false) else {
            panic!("the startup pass claims");
        };
        // What the quick check does on a hit: finished, not running.
        {
            let mut guard = control.progress.lock().unwrap();
            guard.running = false;
            guard.finished = true;
        }
        assert!(control.reclaim(), "the owner may take back its own idle claim");
        let snapshot = control.snapshot();
        assert!(snapshot.running && !snapshot.finished);
        // While the reclaim lives, a new caller only attaches.
        let ScanBegin::Attach(_) = control.begin(false) else {
            panic!("a reclaimed claim is live again");
        };
        // A second reclaim of a live claim is refused: two spawns would mean
        // the same double-walk the finding described.
        assert!(!control.reclaim());
    }

    /// A forced request that no running pass could absorb (it arrived as the
    /// owner was closing the window) is not lost: the next claim walks full.
    #[test]
    fn a_pending_force_request_upgrades_the_next_claim() {
        let control = ScanControl::new();
        control.force_wanted.store(true, Ordering::SeqCst);
        let ScanBegin::Walk(mode, _) = control.begin(false) else {
            panic!("the claim is still free");
        };
        assert!(matches!(mode, ScanMode::Full));
        assert!(!control.force_wanted.load(Ordering::SeqCst));
    }
}
