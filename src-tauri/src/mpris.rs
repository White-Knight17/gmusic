//! MPRIS: the player announces itself on the desktop session bus (S1-S5).
//!
//! The desktop reads this service and the media keys drive it, but the controls
//! are **not** performed here: `Play`, `Pause`, `Stop`, `Next`, `Previous`,
//! `Seek`, `SetPosition` and the `Volume` setter only emit the tauri event
//! `mpris-request` with the frozen payload of S2, and the window
//! (`PlayerService`) stays the only owner of the queue, of the local/server
//! mode and of Auto-DJ. Reproducing that logic in Rust would be a second owner
//! of playback (L2).
//!
//! What this module does own is the **read** side (S3): the engine is sampled
//! every 500 ms and `PropertiesChanged` is emitted only when the sampled
//! properties actually differ from the previous sample. There is no hook into
//! the audio worker: that callback would pay a lock per buffer for a value the
//! desktop reads twice a second (L3).
//!
//! Degradation is silent by contract (S4): no session bus, or a name another
//! player already owns, means the service simply is not there — one bounded log
//! line, no retry loop, and the app is untouched. The name is **not** stolen
//! from another instance (T6b): a stale `gmusic` that still owns
//! `org.mpris.MediaPlayer2.gmusic` makes this instance run without a desktop
//! service until the old one is closed.
//!
//! T5 (not in this unit, L6): `mpris:length` and `xesam:album` need `Playing` to
//! carry a duration and an album. Until then they are omitted — an unknown
//! property is honest, a zero length is not.
//!
//! S6 (T7/T8) is the conformance pass the runtime introspection asked for:
//! `Seek` takes the spec's `i`, the required members the interface was missing
//! (`Rate`, `MinimumRate`, `MaximumRate`, `SetRate`, `OpenUri`, `Raise`,
//! `Shuffle`, `LoopStatus`) exist and tell the truth — the engine has no rate
//! control and this app does not open arbitrary URIs, so those answer
//! `InvalidArgs` instead of pretending — and `Shuffle`/`LoopStatus` mirror the
//! values the window reports, because the frontend owns shuffle and repeat just
//! as it owns the queue.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value as Json;
use tauri::{AppHandle, Emitter, Manager};
use zbus::fdo::{Properties, RequestNameFlags, RequestNameReply};
use zbus::names::InterfaceName;
use zbus::zvariant::{OwnedObjectPath, Value};

use crate::player::Playing;

/// The name the desktop looks for (S1).
pub const BUS_NAME: &str = "org.mpris.MediaPlayer2.gmusic";
/// The single object both interfaces live on.
pub const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_INTERFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";
/// Per-track object paths hang off the player's own namespace.
const TRACK_PATH_PREFIX: &str = "/org/mpris/MediaPlayer2/Track/";
/// The event every control travels on (S2). The frontend listener is T3.
pub const REQUEST_EVENT: &str = "mpris-request";
/// Sampling period of the read side (S3, L3).
const POLL: std::time::Duration = std::time::Duration::from_millis(500);

// ---- the write side: S2's frozen payload -----------------------------------

/// Every control the desktop can ask for (S2), plus the two the S6.4 mirror adds
/// (`set-shuffle`, `set-repeat` — additive, the eight frozen ones are unchanged).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek,
    SetPosition,
    Volume,
    SetShuffle,
    SetRepeat,
}

impl Action {
    /// The exact spelling the window switches on.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Stop => "stop",
            Self::Next => "next",
            Self::Previous => "previous",
            Self::Seek => "seek",
            Self::SetPosition => "set-position",
            Self::Volume => "volume",
            Self::SetShuffle => "set-shuffle",
            Self::SetRepeat => "set-repeat",
        }
    }
}

/// The payload of [`REQUEST_EVENT`], frozen by S2:
/// `{"action": <action>, "value": <number|null>}` — µs for `seek` and
/// `set-position`, 0..1 for `volume`, `null` for everything else.
///
/// Nothing else may ride along: the window receives a control, not a second
/// opinion about the queue.
pub fn request_payload(action: Action, value: Option<Json>) -> Json {
    serde_json::json!({
        "action": action.as_str(),
        "value": value.unwrap_or(Json::Null),
    })
}

// ---- the read side: pure mappings (S1/S3) ----------------------------------

/// `PlaybackStatus` as the desktop understands it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
}

impl PlaybackStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "Playing",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
        }
    }
}

/// What the engine answers, as a status.
///
/// A track on air that is not paused is `Playing`; a paused one is `Paused`;
/// everything else is `Stopped` — no track at all, and equally a track whose
/// output never opened (`is_paused` is `None` there), because announcing
/// `Playing` for something nobody can hear would be a lie the desktop shows.
pub fn playback_status(has_track: bool, paused: Option<bool>) -> PlaybackStatus {
    match (has_track, paused) {
        (true, Some(false)) => PlaybackStatus::Playing,
        (true, Some(true)) => PlaybackStatus::Paused,
        (false, _) | (true, None) => PlaybackStatus::Stopped,
    }
}

/// What one sample reports, from a **single** read of `current` plus the pause
/// state the engine answers afterwards (T6a/R3-003).
///
/// The second element says whether the sample still describes a track. The
/// engine's `is_paused()` answers `None` when nothing is loaded, so a track
/// cleared between the two reads must not be paired with the newer, empty
/// engine: the newer state wins, and the sample reports `Stopped` **without**
/// metadata. That is what keeps `PlaybackStatus` and `Metadata` describing the
/// same moment instead of pairing an old track with a new status.
pub fn sample_decision(has_track: bool, paused: Option<bool>) -> (PlaybackStatus, bool) {
    let carries_track = has_track && paused.is_some();
    (playback_status(has_track, paused), carries_track)
}

/// The track on air, shaped for the `Metadata` property.
///
/// `xesam:artist` and `xesam:url` are optional because the engine does not
/// always know them (radio has no artist, a Navidrome song id is not a
/// location); `xesam:album` and `mpris:length` are T5 (L6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackMeta {
    /// `mpris:trackid`: one stable object path per song, so a client can tell a
    /// new track from a re-read of the same one without comparing titles.
    pub track_id: OwnedObjectPath,
    pub title: String,
    pub artist: Option<String>,
    pub url: Option<String>,
}

/// Build the metadata of the track the engine has on air.
pub fn track_meta(playing: &Playing) -> TrackMeta {
    TrackMeta {
        track_id: track_identity(&playing.song_id),
        title: playing.title.clone(),
        artist: playing
            .artist
            .clone()
            .filter(|artist| !artist.trim().is_empty()),
        url: track_url(&playing.song_id),
    }
}

/// The `mpris:trackid` of a song id or path: a stable hash, so the same song
/// keeps its identity across a re-play and two songs never share one.
pub fn track_identity(song_id: &str) -> OwnedObjectPath {
    let hash = md5_hex(song_id);
    OwnedObjectPath::try_from(format!("{TRACK_PATH_PREFIX}{hash}").as_str()).unwrap_or_default()
}

fn md5_hex(text: &str) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

/// `xesam:url` only when the engine's id already is a location: an http(s)
/// stream (radio, podcast, Audius, SoundCloud) or an absolute local path. A
/// Navidrome song id is neither, and a made-up URL is worse than none.
pub fn track_url(song_id: &str) -> Option<String> {
    if song_id.starts_with("http://") || song_id.starts_with("https://") {
        return Some(song_id.to_string());
    }
    if std::path::Path::new(song_id).is_absolute() {
        return Some(file_url(song_id));
    }
    None
}

/// A `file://` URL for a path, percent-encoding everything outside the
/// unreserved set so a space or a `#` cannot truncate what a client reads.
pub fn file_url(path: &str) -> String {
    let mut url = String::from("file://");
    for byte in path.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/');
        if keep {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// The `Metadata` property, as the `a{sv}` dict zbus serializes.
///
/// Absent keys are information, not a gap: a client that finds no
/// `xesam:album` shows nothing instead of an empty album.
pub fn metadata_map(meta: &TrackMeta) -> HashMap<String, Value<'static>> {
    let mut map = HashMap::new();
    map.insert(
        "mpris:trackid".to_string(),
        Value::from(meta.track_id.clone()),
    );
    map.insert("xesam:title".to_string(), Value::from(meta.title.clone()));
    if let Some(artist) = &meta.artist {
        // MPRIS types `xesam:artist` as an array of strings, never a string.
        map.insert(
            "xesam:artist".to_string(),
            Value::from(vec![artist.clone()]),
        );
    }
    if let Some(url) = &meta.url {
        map.insert("xesam:url".to_string(), Value::from(url.clone()));
    }
    map
}

/// The engine's volume as the `Volume` property.
///
/// The engine stores `f32`, and `0.4f32` widened to `f64` is
/// 0.4000000059604645 — a number no desktop should have to round. Three
/// decimals are below any volume step the window offers.
pub fn volume_property(engine: f32) -> f64 {
    let level = f64::from(engine).clamp(0.0, 1.0);
    (level * 1000.0).round() / 1000.0
}

/// The request a `Set` on `Volume` sends (T6c/R1).
///
/// `None` is NaN — not a number, no direction, and answering `Ok` for it would
/// claim a change that never happened, so the setter rejects it with a D-Bus
/// error. `±inf` does have a direction: it clamps like any other out-of-range
/// number, and the clamped value is what the window receives.
pub fn volume_request(level: f64) -> Option<Json> {
    if level.is_nan() {
        return None;
    }
    Some(request_payload(
        Action::Volume,
        Some(Json::from(level.clamp(0.0, 1.0))),
    ))
}

/// The request `SetPosition` sends: absolute, in µs.
///
/// MPRIS types the position as a signed value and a negative position is not a
/// position, so it becomes 0 here — in the pure path, where a test can pin it
/// (T6e-iii) — instead of in the interface method.
pub fn set_position_payload(position_us: i64) -> Json {
    request_payload(
        Action::SetPosition,
        Some(Json::from(position_us.max(0) as u64)),
    )
}

/// The `Position` property: µs, clamped to what the MPRIS `x` signature can
/// carry (T6d/R1). 2^63 µs is ~292,000 years of audio, so the clamp exists only
/// so the cast is explicit instead of a wrap nobody would ever see.
pub fn position_us(ms: u64) -> i64 {
    ms.saturating_mul(1000).min(i64::MAX as u64) as i64
}

// ---- S6.1-S6.3: conformance (T7) -------------------------------------------

/// The offset a `Seek` carries, in µs, on the pure path so a test can pin it.
///
/// S6.1: the D-Bus signature is `i` (int32), which is what every MPRIS client
/// can send; the payload keeps the µs the window already divides by 1000, so
/// the value is the i32 widened into i64. Nothing is lost or saturated in that
/// widening — `i32` is a subset of `i64` — and the `x`-typed payload of S2 is
/// unchanged.
pub fn seek_payload(offset_us: i32) -> Json {
    request_payload(Action::Seek, Some(Json::from(i64::from(offset_us))))
}

/// The only playback rate this player has (S6.2): the engine has no rate
/// control, so `Rate`/`MinimumRate`/`MaximumRate` all answer this.
pub const RATE: f64 = 1.0;

/// What `SetRate` answers (S6.2).
pub const RATE_ERROR: &str = "G-Music has no playback-rate control: the rate is fixed at 1.0";

/// What `OpenUri` answers (S6.2): opening arbitrary URIs is not this app's
/// surface — the library is folders, plus the app's own internet sources.
pub const OPEN_URI_ERROR: &str = "G-Music does not open arbitrary URIs: add the folder to the \
     library, or use the app's own sources";

/// The `SetRate` error, built where a test can read it without a window.
pub fn rate_error() -> zbus::fdo::Error {
    zbus::fdo::Error::InvalidArgs(RATE_ERROR.to_string())
}

/// The `OpenUri` error, same reason.
pub fn open_uri_error() -> zbus::fdo::Error {
    zbus::fdo::Error::InvalidArgs(OPEN_URI_ERROR.to_string())
}

/// Why a `LoopStatus` spelling was refused.
pub fn loop_status_error(spelling: &str) -> String {
    format!("'{spelling}' is not a loop status: expected None, Track or Playlist")
}

// ---- S6.4: the shuffle/repeat mirror (T8) ----------------------------------

/// The three modes MPRIS spells in `LoopStatus`.
///
/// The D-Bus spelling and the window's `set-repeat` spelling are different on
/// purpose: the property speaks the spec (`None`/`Track`/`Playlist`) and the
/// action speaks the app's own vocabulary (`off`/`one`/`all`), which is what
/// `PlaybackSettings.repeat` already stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoopStatus {
    #[default]
    None,
    Track,
    Playlist,
}

impl LoopStatus {
    /// The `LoopStatus` property spelling, exactly as the spec writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Track => "Track",
            Self::Playlist => "Playlist",
        }
    }

    /// Parse the D-Bus spelling. Case matters: only these three are loop
    /// statuses, and anything else is refused rather than guessed.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "None" => Some(Self::None),
            "Track" => Some(Self::Track),
            "Playlist" => Some(Self::Playlist),
            _ => None,
        }
    }

    /// The `set-repeat` value the window consumes.
    pub fn repeat_action(self) -> &'static str {
        match self {
            Self::None => "off",
            Self::Track => "one",
            Self::Playlist => "all",
        }
    }
}

/// The state the window reports, and the properties read.
///
/// Shuffle and repeat are the frontend's (`PlaybackSettings`); this is a mirror,
/// never a second owner (L2). `shuffle` is one atomic flag and `loop_status` one
/// lock, so a read is a snapshot and never half of a change.
#[derive(Debug, Default)]
struct ReportedState {
    /// One lock for the PAIR (review advisory R3-002): the poll must be able
    /// to announce shuffle and repeat from one snapshot, never new-shuffle
    /// with old-repeat.
    pair: std::sync::Mutex<(bool, LoopStatus)>,
}

impl ReportedState {
    fn set(&self, shuffle: bool, loop_status: LoopStatus) {
        *self
            .pair
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = (shuffle, loop_status);
    }

    fn read(&self) -> (bool, LoopStatus) {
        *self
            .pair
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn reported_state() -> &'static ReportedState {
    static STATE: OnceLock<ReportedState> = OnceLock::new();
    STATE.get_or_init(ReportedState::default)
}

/// Store what the window reports (`set_mpris_state`, S6.4).
///
/// The spelling is validated here: anything that is not the D-Bus spelling of a
/// loop status is an `Err` and changes nothing. With no desktop service on the
/// bus this still stores the values — it just has nobody to tell (S4).
pub fn report_state(shuffle: bool, loop_status: &str) -> Result<(), String> {
    let Some(loop_status) = LoopStatus::parse(loop_status) else {
        return Err(loop_status_error(loop_status));
    };
    reported_state().set(shuffle, loop_status);
    Ok(())
}

/// The `Shuffle` setter's payload: the exact boolean the desktop asked for.
pub fn set_shuffle_payload(on: bool) -> Json {
    request_payload(Action::SetShuffle, Some(Json::from(on)))
}

/// The `LoopStatus` setter's payload: the app's own repeat spelling.
pub fn set_repeat_payload(loop_status: LoopStatus) -> Json {
    request_payload(
        Action::SetRepeat,
        Some(Json::from(loop_status.repeat_action())),
    )
}

/// One reading of the engine: the input of both the properties and the diff.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub status: PlaybackStatus,
    pub track: Option<TrackMeta>,
    pub volume: f64,
    /// Mirrored from the window (`report_state`), never owned here (S6.4).
    pub shuffle: bool,
    pub loop_status: LoopStatus,
}

impl Snapshot {
    /// The properties that changed between two readings.
    ///
    /// `Position` is read on demand and deliberately not part of this: it moves
    /// on every tick and MPRIS clients poll it, so putting it here would be two
    /// `PropertiesChanged` per second announcing what the client already asks
    /// for — exactly the phantom signals S3 rules out.
    pub fn changes(&self, next: &Snapshot) -> Vec<&'static str> {
        let mut changed = Vec::new();
        if self.status != next.status {
            changed.push("PlaybackStatus");
        }
        if self.track != next.track {
            changed.push("Metadata");
        }
        if self.volume != next.volume {
            changed.push("Volume");
        }
        if self.shuffle != next.shuffle {
            changed.push("Shuffle");
        }
        if self.loop_status != next.loop_status {
            changed.push("LoopStatus");
        }
        changed
    }

    /// Those properties with their new values, ready for the signal.
    pub fn changed_values(&self, names: &[&'static str]) -> HashMap<&'static str, Value<'static>> {
        let mut values = HashMap::new();
        for name in names {
            let value = match *name {
                "PlaybackStatus" => Value::from(self.status.as_str()),
                "Metadata" => Value::from(
                    self.track
                        .as_ref()
                        .map(metadata_map)
                        .unwrap_or_default(),
                ),
                "Volume" => Value::from(self.volume),
                "Shuffle" => Value::from(self.shuffle),
                "LoopStatus" => Value::from(self.loop_status.as_str()),
                _ => continue,
            };
            values.insert(*name, value);
        }
        values
    }
}

/// Sample the engine for an interface method or the poll loop: one code path,
/// so a property and a change can never disagree. Each lock is taken for one
/// field and released before the next; nothing here awaits.
fn sample_of(player: &crate::player::Player) -> Snapshot {
    // ONE read of `current` (T6a/R3-003): the track this sample describes comes
    // from here and nowhere else. `is_paused()` re-reads `current` to answer
    // "is anything loaded" — a `None` there means the track went away between
    // the two reads, and `sample_decision` then drops the metadata instead of
    // pairing an old track with the newer, empty engine.
    let playing = player
        .current
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let paused = player.is_paused();
    let (status, carries_track) = sample_decision(playing.is_some(), paused);
    // S6.4: shuffle and repeat come from the window's report, one read for the
    // pair so a change cannot be announced half-applied.
    let (shuffle, loop_status) = reported_state().read();
    Snapshot {
        status,
        track: if carries_track {
            playing.as_ref().map(track_meta)
        } else {
            None
        },
        volume: volume_property(player.volume()),
        shuffle,
        loop_status,
    }
}

// ---- the interfaces (S1) ---------------------------------------------------

/// `org.mpris.MediaPlayer2`: who this is, and the one way to close it.
pub struct Root {
    app: AppHandle,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    #[zbus(property)]
    fn identity(&self) -> &str {
        "G-Music"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<&'static str> {
        vec!["file", "http", "https"]
    }

    #[zbus(property)]
    fn supported_media_types(&self) -> Vec<&'static str> {
        vec!["audio/*"]
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    /// S6.2: bring the window back. It calls the same helper the tray icon and
    /// the tray's *Show* item use (`lib.rs`), so there is one way to surface the
    /// app and not two that could drift.
    fn raise(&self) {
        crate::show_main_window(&self.app);
    }

    /// S5: the exact exit the tray's *Quit* uses (`lib.rs`, `"quit" =>
    /// app.exit(0)`), not a second way to close the app.
    fn quit(&self) {
        self.app.exit(0);
    }
}

/// `org.mpris.MediaPlayer2.Player`: the controls and the live properties.
pub struct MediaPlayer {
    app: AppHandle,
}

impl MediaPlayer {
    fn player(&self) -> tauri::State<'_, crate::player::Player> {
        self.app.state()
    }

    /// Hand one control to the window (S2). Everything the desktop can *do*
    /// ends here: this module never calls the engine.
    fn request(&self, action: Action, value: Option<Json>) {
        let _ = self.app.emit(REQUEST_EVENT, request_payload(action, value));
    }

    fn sampled(&self) -> Snapshot {
        let player = self.player();
        sample_of(&player)
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl MediaPlayer {
    fn play(&self) {
        self.request(Action::Play, None);
    }

    fn pause(&self) {
        self.request(Action::Pause, None);
    }

    fn stop(&self) {
        self.request(Action::Stop, None);
    }

    fn next(&self) {
        self.request(Action::Next, None);
    }

    fn previous(&self) {
        self.request(Action::Previous, None);
    }

    /// `Seek` is an offset in µs — that is the MPRIS meaning — so a negative
    /// value is legal and the window adds it to its own position. S6.1: the
    /// D-Bus type is `i` (int32), the spec's own; the payload is widened on the
    /// pure path ([`seek_payload`]).
    fn seek(&self, offset: i32) {
        let _ = self.app.emit(REQUEST_EVENT, seek_payload(offset));
    }

    /// `SetPosition` is absolute, in µs. The negative clamp lives in
    /// [`set_position_payload`], on the pure path a test can pin. The track id is
    /// not forwarded: which track is on air is the window's business, and the
    /// payload of S2 is frozen.
    fn set_position(&self, _track_id: OwnedObjectPath, position: i64) {
        let _ = self.app.emit(REQUEST_EVENT, set_position_payload(position));
    }

    #[zbus(property)]
    fn playback_status(&self) -> &'static str {
        self.sampled().status.as_str()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, Value<'static>> {
        self.sampled()
            .track
            .as_ref()
            .map(metadata_map)
            .unwrap_or_default()
    }

    /// µs, as MPRIS wants it; the engine answers in ms.
    ///
    /// S6.3: no `emits-change` annotation, on purpose. Clients poll `Position`
    /// and the poll loop never announces it (a property that moves every tick
    /// would be a signal per tick); advertising the flag would tell the progress
    /// bar to wait for something that is never sent.
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        position_us(self.player().position_millis())
    }

    /// The engine's own level, read-only here: the *write* is the setter below,
    /// which sends a request instead of touching the sinks.
    ///
    /// S6.3: `Volume` **must** advertise `emits-change` (it does change, from the
    /// poll loop's point of view, and the setter is a real write). The default of
    /// the macro is `true`, so the annotation is deliberately absent.
    #[zbus(property)]
    fn volume(&self) -> f64 {
        volume_property(self.player().volume())
    }

    /// A `Set` on `Volume` becomes a `volume` request; the engine follows when
    /// the window applies it, and the poll loop then announces that change.
    ///
    /// NaN is refused with a D-Bus error instead of a silent `Ok` (T6c/R1): the
    /// caller learns that nothing happened. `±inf` clamps, because it says which
    /// way it is out of range.
    #[zbus(property)]
    fn set_volume(&self, level: f64) -> Result<(), zbus::fdo::Error> {
        let Some(payload) = volume_request(level) else {
            return Err(zbus::fdo::Error::InvalidArgs(
                "Volume must be a number between 0 and 1, not NaN".to_string(),
            ));
        };
        let _ = self.app.emit(REQUEST_EVENT, payload);
        Ok(())
    }

    /// S6.2: the engine has no rate control, so the rate is 1.0 and says so.
    #[zbus(property)]
    fn rate(&self) -> f64 {
        RATE
    }

    /// S6.2: the only rate available is [`RATE`].
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        RATE
    }

    /// S6.2: the only rate available is [`RATE`].
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        RATE
    }

    /// S6.2: required by the interface, and the honest answer is a refusal —
    /// there is no rate control to set, so pretending to accept would leave the
    /// desktop showing a rate that never happened.
    fn set_rate(&self, _rate: f64) -> Result<(), zbus::fdo::Error> {
        Err(rate_error())
    }

    /// S6.2: required by the interface. The library is folders and the app's own
    /// sources; an arbitrary URI is not something this player can open, and
    /// guessing would be worse than saying so.
    fn open_uri(&self, _uri: String) -> Result<(), zbus::fdo::Error> {
        Err(open_uri_error())
    }

    /// S6.4: the window owns shuffle; this mirrors it. `invalidates` is the
    /// honest annotation (review advisory R3-003): the service DOES signal
    /// these, from the 500 ms poll when the window applies the change — but
    /// a `Set` must not announce the unapplied value, and `invalidates` on
    /// the Set path tells clients to re-fetch instead, which is exactly what
    /// a desktop wants after asking for a change.
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn shuffle(&self) -> bool {
        self.sampled().shuffle
    }

    /// A `Set` on `Shuffle` sends the exact boolean; the window applies it only
    /// if it disagrees (`toggleShuffle` is the only writer there).
    #[zbus(property)]
    fn set_shuffle(&self, on: bool) {
        let _ = self.app.emit(REQUEST_EVENT, set_shuffle_payload(on));
    }

    /// S6.4: the repeated thing, in the spec's spelling.
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn loop_status(&self) -> String {
        self.sampled().loop_status.as_str().to_string()
    }

    /// A `Set` on `LoopStatus` sends the window's own repeat spelling. Only the
    /// three statuses MPRIS defines are accepted; anything else is `InvalidArgs`
    /// and nothing is sent.
    #[zbus(property)]
    fn set_loop_status(&self, status: String) -> Result<(), zbus::fdo::Error> {
        let Some(loop_status) = LoopStatus::parse(&status) else {
            return Err(zbus::fdo::Error::InvalidArgs(loop_status_error(&status)));
        };
        let _ = self.app.emit(REQUEST_EVENT, set_repeat_payload(loop_status));
        Ok(())
    }

    // L4: no conditional capabilities. Whether there is a queue is the window's
    // question, and every method here already tolerates an empty one.
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_set_volume(&self) -> bool {
        true
    }
}

// ---- the service and its degradation (S4) ----------------------------------

/// What claiming the bus name decided (S4/T6b): only ownership lets the service
/// run, and a name somebody else owns is **not** stolen from them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameClaim {
    /// This process is the owner (freshly, or it already was: a restart in the
    /// same session).
    Owned,
    /// Another player has the name. S4's degradation: terminal, no steal.
    Taken,
}

/// Classify what the bus answered when asked for the name.
///
/// The request is made with `DoNotQueue` and **without** `ReplaceExisting`
/// (T6b/R3-002): S4 says a taken name means this instance has no desktop
/// service, and replacing the current owner would quietly contradict that. Only
/// `PrimaryOwner`/`AlreadyOwner` is ownership; every other reply — including a
/// queued one, which `DoNotQueue` already rules out — is terminal.
pub fn name_claim(reply: &RequestNameReply) -> NameClaim {
    match reply {
        RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => NameClaim::Owned,
        _ => NameClaim::Taken,
    }
}

impl NameClaim {
    /// Whether the service keeps running after this answer. Nothing retries
    /// when this is false (S4).
    pub fn keeps_running(self) -> bool {
        matches!(self, Self::Owned)
    }
}

/// Start the service on its own thread, with its own runtime, once.
///
/// A dedicated thread is what the codebase's tokio setup supports cleanly: the
/// session-bus client then needs neither Tauri's runtime to be io-enabled nor a
/// worker of its own, and a bus that is not there takes nothing down with it
/// (S4). It is started after `app.manage(player)`, which is where the engine it
/// reads comes from.
pub fn spawn(app: AppHandle) {
    let thread = std::thread::Builder::new()
        .name("mpris".to_string())
        .spawn(move || {
            let runtime =
                match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        crate::eprintln_once!(
                            "mpris.runtime",
                            "[mpris] unavailable: no async runtime ({error})"
                        );
                        return;
                    }
                };
            runtime.block_on(serve(app));
        });
    if let Err(error) = thread {
        crate::eprintln_once!(
            "mpris.thread",
            "[mpris] unavailable: the service thread did not start ({error})"
        );
    }
}

/// Bring the interfaces up, own the name, then keep the properties fresh.
///
/// Every failure returns: the line names the reason once, nothing retries, and
/// the app keeps playing without a desktop service (S4).
async fn serve(app: AppHandle) {
    let connection = match zbus::Connection::session().await {
        Ok(connection) => connection,
        Err(error) => {
            crate::eprintln_once!(
                "mpris.session-bus",
                "[mpris] unavailable: no session bus ({error})"
            );
            return;
        }
    };

    let server = connection.object_server();
    if let Err(error) = server
        .at(OBJECT_PATH, Root { app: app.clone() })
        .await
    {
        crate::eprintln_once!(
            "mpris.register-root",
            "[mpris] unavailable: cannot register {ROOT_INTERFACE} ({error})"
        );
        return;
    }
    if let Err(error) = server
        .at(OBJECT_PATH, MediaPlayer { app: app.clone() })
        .await
    {
        crate::eprintln_once!(
            "mpris.register-player",
            "[mpris] unavailable: cannot register {PLAYER_INTERFACE} ({error})"
        );
        return;
    }

    // `DoNotQueue` and no `ReplaceExisting` (T6b/R3-002): a name another player
    // owns is not taken away from it — S4's literal reading is that this
    // instance then runs without a desktop service until the user closes that
    // player. The interfaces are registered first so no method call is lost.
    match connection
        .request_name_with_flags(BUS_NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(reply) => {
            if !name_claim(&reply).keeps_running() {
                crate::eprintln_once!(
                    "mpris.name-taken",
                    "[mpris] unavailable: {BUS_NAME} is already owned by another player ({reply}); \
                     close that instance to get a desktop service here"
                );
                return;
            }
        }
        Err(error) => {
            crate::eprintln_once!(
                "mpris.name-request",
                "[mpris] unavailable: cannot own {BUS_NAME} ({error})"
            );
            return;
        }
    }

    let player_interface = match server.interface::<_, MediaPlayer>(OBJECT_PATH).await {
        Ok(interface) => interface,
        Err(error) => {
            crate::eprintln_once!(
                "mpris.interface",
                "[mpris] unavailable: {PLAYER_INTERFACE} is not on the bus ({error})"
            );
            return;
        }
    };
    let emitter = player_interface.signal_emitter();

    // The first sample is the baseline: nothing changed since nobody read it.
    let mut previous = sample_of(&app.state::<crate::player::Player>());
    // error-path-audit: bounded — this is a 500 ms sampler, not a retry loop:
    // one sleep per pass (S3/L3) and the bus error below ends the task (S4).
    loop {
        tokio::time::sleep(POLL).await;
        let next = sample_of(&app.state::<crate::player::Player>());
        let changed = previous.changes(&next);
        if changed.is_empty() {
            continue;
        }
        let emitted = Properties::properties_changed(
            emitter,
            InterfaceName::from_static_str_unchecked(PLAYER_INTERFACE),
            next.changed_values(&changed),
            Cow::Borrowed(&[]),
        )
        .await;
        if let Err(error) = emitted {
            // The bus went away under us. Nothing to announce and nobody to
            // announce it to: stop the task instead of retrying in a loop (S4).
            crate::eprintln_once!(
                "mpris.properties-changed",
                "[mpris] stopped: cannot announce the new properties ({error})"
            );
            return;
        }
        previous = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Type as _;

    fn text(value: &Value<'_>) -> String {
        String::try_from(value).expect("a string value")
    }

    fn strings(value: &Value<'_>) -> Vec<String> {
        match value {
            Value::Array(array) => array.inner().iter().map(text).collect(),
            other => panic!("not an array: {other}"),
        }
    }

    fn object_path(value: &Value<'_>) -> String {
        match value {
            Value::ObjectPath(path) => path.as_str().to_string(),
            other => panic!("not an object path: {other}"),
        }
    }

    fn playing(song_id: &str, title: &str, artist: Option<&str>) -> Playing {
        Playing {
            song_id: song_id.to_string(),
            title: title.to_string(),
            artist: artist.map(str::to_string),
        }
    }

    // ---- (a) meta -> Metadata ------------------------------------------

    #[test]
    fn a_local_track_carries_id_title_artist_and_a_file_url() {
        let meta = track_meta(&playing("/home/me/Music/a b/song.flac", "a title", Some("an artist")));
        let map = metadata_map(&meta);

        assert_eq!(
            object_path(map.get("mpris:trackid").expect("trackid")),
            format!(
                "/org/mpris/MediaPlayer2/Track/{}",
                md5_hex("/home/me/Music/a b/song.flac")
            )
        );
        assert_eq!(text(map.get("xesam:title").expect("title")), "a title");
        assert_eq!(
            strings(map.get("xesam:artist").expect("artist")),
            vec!["an artist".to_string()]
        );
        assert_eq!(
            text(map.get("xesam:url").expect("url")),
            "file:///home/me/Music/a%20b/song.flac"
        );
    }

    #[test]
    fn a_radio_track_keeps_its_stream_url() {
        let meta = track_meta(&playing("https://radio.example/live.mp3", "live", None));
        let map = metadata_map(&meta);

        assert_eq!(
            text(map.get("xesam:url").expect("url")),
            "https://radio.example/live.mp3"
        );
        assert!(
            !map.contains_key("xesam:artist"),
            "no artist is no artist"
        );
    }

    /// L6/T5: they are omitted, not reported empty or zero.
    #[test]
    fn album_and_length_are_omitted_not_invented() {
        let meta = track_meta(&playing("/music/x.flac", "x", Some("y")));
        let map = metadata_map(&meta);

        assert!(!map.contains_key("xesam:album"), "album is T5 (L6)");
        assert!(!map.contains_key("mpris:length"), "length is T5 (L6)");
    }

    #[test]
    fn a_server_song_id_gets_no_url_because_it_is_not_one() {
        let meta = track_meta(&playing("5inK9Rk0XkQ4dXyZ", "server track", Some("artist")));

        assert!(meta.url.is_none());
        assert!(!metadata_map(&meta).contains_key("xesam:url"));
    }

    #[test]
    fn a_blank_artist_is_no_artist() {
        let meta = track_meta(&playing("/music/x.flac", "x", Some("   ")));

        assert_eq!(meta.artist, None);
        assert!(!metadata_map(&meta).contains_key("xesam:artist"));
    }

    #[test]
    fn the_track_id_is_stable_per_song_and_different_across_songs() {
        assert_eq!(track_identity("/music/a.flac"), track_identity("/music/a.flac"));
        assert_ne!(track_identity("/music/a.flac"), track_identity("/music/b.flac"));
    }

    #[test]
    fn the_metadata_is_an_a_sv_dict() {
        assert_eq!(
            HashMap::<String, Value<'static>>::SIGNATURE.to_string(),
            "a{sv}"
        );
    }

    // ---- (d) position and volume conversions ---------------------------

    #[test]
    fn the_volume_follows_the_engine_and_drops_the_f32_tail() {
        assert_eq!(volume_property(1.0), 1.0);
        assert_eq!(volume_property(0.4), 0.4, "0.4f32 widened is not 0.4");
        assert_eq!(volume_property(0.0), 0.0);
        assert_eq!(volume_property(-1.0), 0.0, "below the range clamps");
        assert_eq!(volume_property(2.0), 1.0, "above the range clamps");
    }

    // ---- (b) status ----------------------------------------------------

    #[test]
    fn the_status_follows_the_track_and_the_pause_state() {
        assert_eq!(playback_status(true, Some(false)), PlaybackStatus::Playing);
        assert_eq!(playback_status(true, Some(true)), PlaybackStatus::Paused);
        assert_eq!(playback_status(false, None), PlaybackStatus::Stopped);
        assert_eq!(
            playback_status(false, Some(true)),
            PlaybackStatus::Stopped,
            "a pause with nothing loaded is not a paused track"
        );
        assert_eq!(
            playback_status(true, None),
            PlaybackStatus::Stopped,
            "a track no output can play is not playing"
        );
    }

    #[test]
    fn the_status_spellings_are_the_ones_mpris_defines() {
        assert_eq!(PlaybackStatus::Playing.as_str(), "Playing");
        assert_eq!(PlaybackStatus::Paused.as_str(), "Paused");
        assert_eq!(PlaybackStatus::Stopped.as_str(), "Stopped");
    }

    // ---- (c) the frozen payload of S2 ----------------------------------

    #[test]
    fn every_action_sends_its_exact_payload() {
        let cases = [
            (Action::Play, None, r#"{"action":"play","value":null}"#),
            (Action::Pause, None, r#"{"action":"pause","value":null}"#),
            (Action::Stop, None, r#"{"action":"stop","value":null}"#),
            (Action::Next, None, r#"{"action":"next","value":null}"#),
            (
                Action::Previous,
                None,
                r#"{"action":"previous","value":null}"#,
            ),
            (
                Action::Seek,
                Some(Json::from(-2_500_000_i64)),
                r#"{"action":"seek","value":-2500000}"#,
            ),
            (
                Action::SetPosition,
                Some(Json::from(42_000_000_u64)),
                r#"{"action":"set-position","value":42000000}"#,
            ),
            (
                Action::Volume,
                Some(Json::from(0.5_f64)),
                r#"{"action":"volume","value":0.5}"#,
            ),
        ];

        for (action, value, expected) in cases {
            assert_eq!(
                request_payload(action, value).to_string(),
                expected,
                "the payload of S2 is frozen: {}",
                action.as_str()
            );
        }
    }

    // ---- the diff that decides PropertiesChanged -----------------------

    fn snapshot(status: PlaybackStatus, artist: Option<&str>, volume: f64) -> Snapshot {
        Snapshot {
            status,
            track: Some(track_meta(&playing("/music/a.flac", "a", artist))),
            volume,
            shuffle: false,
            loop_status: LoopStatus::None,
        }
    }

    #[test]
    fn an_unchanged_reading_announces_nothing() {
        let before = snapshot(PlaybackStatus::Playing, Some("x"), 0.5);
        let after = before.clone();

        assert!(before.changes(&after).is_empty(), "no phantom signals");
        assert!(after.changed_values(&[]).is_empty());
    }

    #[test]
    fn only_what_changed_is_announced() {
        let before = snapshot(PlaybackStatus::Playing, Some("x"), 0.5);

        let paused = Snapshot {
            status: PlaybackStatus::Paused,
            ..before.clone()
        };
        assert_eq!(before.changes(&paused), vec!["PlaybackStatus"]);

        let quieter = Snapshot {
            volume: 0.25,
            ..before.clone()
        };
        assert_eq!(before.changes(&quieter), vec!["Volume"]);

        let other_artist = snapshot(PlaybackStatus::Playing, Some("y"), 0.5);
        assert_eq!(before.changes(&other_artist), vec!["Metadata"]);

        let everything = snapshot(PlaybackStatus::Stopped, None, 0.0);
        assert_eq!(
            before.changes(&everything),
            vec!["PlaybackStatus", "Metadata", "Volume"]
        );
    }

    #[test]
    fn the_changed_values_are_what_the_property_would_answer() {
        let before = snapshot(PlaybackStatus::Playing, Some("x"), 0.5);
        let after = snapshot(PlaybackStatus::Paused, Some("x"), 0.5);

        let values = after.changed_values(&before.changes(&after));

        assert_eq!(values.len(), 1);
        assert_eq!(
            text(values.get("PlaybackStatus").expect("the changed status")),
            "Paused"
        );
        assert!(
            !values.contains_key("Volume"),
            "an unchanged volume is not announced"
        );
    }

    /// `Position` is polled by clients, never announced: it moves every tick.
    #[test]
    fn the_position_is_not_part_of_the_announced_properties() {
        let before = snapshot(PlaybackStatus::Playing, Some("x"), 0.5);
        let after = snapshot(PlaybackStatus::Playing, Some("x"), 0.5);

        assert!(
            !before.changes(&after).contains(&"Position"),
            "a property that moves every tick would be a phantom signal"
        );
    }

    // ---- T6e: the advisories the native review left open ----------------

    /// T6e-i: the S4 door. Only ownership keeps the service; a name another
    /// player owns ends it, and the flag set no longer steals it (T6b).
    #[test]
    fn a_taken_name_ends_the_service_and_is_never_stolen() {
        assert_eq!(
            name_claim(&RequestNameReply::PrimaryOwner),
            NameClaim::Owned
        );
        assert_eq!(
            name_claim(&RequestNameReply::AlreadyOwner),
            NameClaim::Owned,
            "a restart in the same session still owns the name"
        );
        assert!(
            name_claim(&RequestNameReply::PrimaryOwner).keeps_running(),
            "the owner is the only claim that keeps running"
        );

        // Another player has it — the branch S4 calls "el servicio no existe".
        assert_eq!(name_claim(&RequestNameReply::Exists), NameClaim::Taken);
        assert!(
            !name_claim(&RequestNameReply::Exists).keeps_running(),
            "a taken name is terminal: one log line and the task ends"
        );
        // `DoNotQueue` should make this impossible, and it is still terminal.
        assert_eq!(name_claim(&RequestNameReply::InQueue), NameClaim::Taken);
        assert!(!name_claim(&RequestNameReply::InQueue).keeps_running());
    }

    /// T6a: a track the engine lost between the two reads is not described, so
    /// `Metadata` and `PlaybackStatus` never pair an old track with a new state.
    #[test]
    fn a_track_that_vanished_between_the_two_reads_is_not_described() {
        assert_eq!(
            sample_decision(true, None),
            (PlaybackStatus::Stopped, false),
            "the newer, empty engine wins over the track we just read"
        );
        assert_eq!(sample_decision(true, Some(true)), (PlaybackStatus::Paused, true));
        assert_eq!(sample_decision(true, Some(false)), (PlaybackStatus::Playing, true));
        assert_eq!(
            sample_decision(false, Some(true)),
            (PlaybackStatus::Stopped, false),
            "no track is not a paused track, and nothing to describe"
        );
        assert_eq!(sample_decision(false, None), (PlaybackStatus::Stopped, false));
    }

    /// T6e-ii: stopping clears `Metadata` — an empty dict, not the old track.
    #[test]
    fn stopping_clears_the_metadata_in_the_diff_and_in_the_values() {
        let playing = snapshot(PlaybackStatus::Playing, Some("x"), 0.5);
        let stopped = Snapshot {
            status: PlaybackStatus::Stopped,
            track: None,
            ..playing.clone()
        };

        let changed = playing.changes(&stopped);
        assert!(changed.contains(&"Metadata"), "the track is part of the diff");
        assert!(changed.contains(&"PlaybackStatus"));

        let values = stopped.changed_values(&changed);
        assert_eq!(
            values.get("Metadata"),
            Some(&Value::from(HashMap::<String, Value<'static>>::new())),
            "a stopped player has no metadata, and certainly not the last track"
        );
    }

    /// T6e-iii: the negative clamp lives on the pure path the interface uses.
    #[test]
    fn a_negative_set_position_is_sent_as_zero() {
        assert_eq!(
            set_position_payload(-1).to_string(),
            r#"{"action":"set-position","value":0}"#
        );
        assert_eq!(
            set_position_payload(i64::MIN).to_string(),
            r#"{"action":"set-position","value":0}"#
        );
        assert_eq!(
            set_position_payload(42_000_000).to_string(),
            r#"{"action":"set-position","value":42000000}"#
        );
    }

    /// T6c: NaN is refused, ±inf clamps, and the payload the window receives is
    /// the one this helper returns.
    #[test]
    fn a_volume_set_is_refused_for_nan_and_clamped_for_the_infinities() {
        assert_eq!(volume_request(f64::NAN), None, "NaN is not a level");
        assert_eq!(
            volume_request(f64::INFINITY).map(|payload| payload.to_string()),
            Some(r#"{"action":"volume","value":1.0}"#.to_string())
        );
        assert_eq!(
            volume_request(f64::NEG_INFINITY).map(|payload| payload.to_string()),
            Some(r#"{"action":"volume","value":0.0}"#.to_string())
        );
        assert_eq!(
            volume_request(0.4).map(|payload| payload.to_string()),
            Some(r#"{"action":"volume","value":0.4}"#.to_string())
        );
    }

    /// T6d: the `Position` cast is clamped, never wrapped.
    #[test]
    fn the_position_property_cannot_wrap() {
        assert_eq!(position_us(0), 0);
        assert_eq!(position_us(1), 1_000);
        assert_eq!(position_us(3_600_000), 3_600_000_000);
        assert_eq!(
            position_us(u64::MAX),
            i64::MAX,
            "the biggest u64 still fits the MPRIS x signature"
        );
    }

    // ---- S6.1-S6.3: conformance (T7) -----------------------------------

    /// S6.1: `Seek` is the spec's `i` on the wire and the payload keeps the µs
    /// the window divides by 1000. i32 widens into i64 losslessly, so even the
    /// extremes arrive intact.
    #[test]
    fn a_seek_offset_is_the_spec_int32_in_microseconds() {
        assert_eq!(
            seek_payload(1_000_000).to_string(),
            r#"{"action":"seek","value":1000000}"#
        );
        assert_eq!(
            seek_payload(0).to_string(),
            r#"{"action":"seek","value":0}"#
        );
        // A backward jump is legal: `Seek` is an offset, not a position.
        assert_eq!(
            seek_payload(-2_500_000).to_string(),
            r#"{"action":"seek","value":-2500000}"#
        );
        // The int32 extremes (the largest offsets any client can send).
        assert_eq!(
            seek_payload(i32::MIN).to_string(),
            format!(r#"{{"action":"seek","value":{}}}"#, i32::MIN)
        );
        assert_eq!(
            seek_payload(i32::MAX).to_string(),
            format!(r#"{{"action":"seek","value":{}}}"#, i32::MAX)
        );
    }

    /// S6.2: the rate is 1.0 and `SetRate` refuses instead of pretending.
    #[test]
    fn the_rate_is_fixed_and_set_rate_says_so() {
        assert_eq!(RATE, 1.0);
        match rate_error() {
            zbus::fdo::Error::InvalidArgs(message) => assert_eq!(message, RATE_ERROR),
            other => panic!("SetRate must answer InvalidArgs, not {other:?}"),
        }
    }

    /// S6.2: `OpenUri` is refused with a reason a human can act on.
    #[test]
    fn opening_an_arbitrary_uri_is_refused_with_a_reason() {
        match open_uri_error() {
            zbus::fdo::Error::InvalidArgs(message) => {
                assert_eq!(message, OPEN_URI_ERROR);
                assert!(
                    message.contains("add the folder"),
                    "the refusal says what to do instead: {message}"
                );
            }
            other => panic!("OpenUri must answer InvalidArgs, not {other:?}"),
        }
    }

    // ---- S6.4: the shuffle/repeat mirror (T8) --------------------------

    #[test]
    fn a_loop_status_speaks_the_spec_and_the_app_vocabulary() {
        assert_eq!(LoopStatus::None.as_str(), "None");
        assert_eq!(LoopStatus::Track.as_str(), "Track");
        assert_eq!(LoopStatus::Playlist.as_str(), "Playlist");

        // The window's own vocabulary, which `set-repeat` carries.
        assert_eq!(LoopStatus::None.repeat_action(), "off");
        assert_eq!(LoopStatus::Track.repeat_action(), "one");
        assert_eq!(LoopStatus::Playlist.repeat_action(), "all");

        assert_eq!(LoopStatus::parse("None"), Some(LoopStatus::None));
        assert_eq!(LoopStatus::parse("Track"), Some(LoopStatus::Track));
        assert_eq!(LoopStatus::parse("Playlist"), Some(LoopStatus::Playlist));
        // Only the three spellings are statuses: the app's word is not one.
        assert_eq!(LoopStatus::parse("all"), None);
        assert_eq!(LoopStatus::parse("off"), None);
        assert_eq!(LoopStatus::parse(""), None);
    }

    /// The two new requests carry exactly what the window's own writers expect.
    #[test]
    fn the_shuffle_and_repeat_requests_carry_the_exact_values() {
        assert_eq!(
            set_shuffle_payload(true).to_string(),
            r#"{"action":"set-shuffle","value":true}"#
        );
        assert_eq!(
            set_shuffle_payload(false).to_string(),
            r#"{"action":"set-shuffle","value":false}"#
        );
        assert_eq!(
            set_repeat_payload(LoopStatus::None).to_string(),
            r#"{"action":"set-repeat","value":"off"}"#
        );
        assert_eq!(
            set_repeat_payload(LoopStatus::Track).to_string(),
            r#"{"action":"set-repeat","value":"one"}"#
        );
        assert_eq!(
            set_repeat_payload(LoopStatus::Playlist).to_string(),
            r#"{"action":"set-repeat","value":"all"}"#
        );
    }

    /// The mirror itself: what the window reports is what the sample reads, and
    /// an unknown spelling changes nothing.
    #[test]
    fn the_mirror_stores_what_the_window_reports_and_refuses_other_spellings() {
        // A local instance first, so the ordering of this test does not depend on
        // the process-wide one the command writes.
        let local = ReportedState::default();
        assert_eq!(local.read(), (false, LoopStatus::None), "off by default");
        local.set(true, LoopStatus::Playlist);
        assert_eq!(local.read(), (true, LoopStatus::Playlist));

        // Then the gate the command calls.
        assert_eq!(report_state(true, "Track"), Ok(()));
        assert_eq!(reported_state().read(), (true, LoopStatus::Track));

        let refused = report_state(false, "one").expect_err("not a D-Bus spelling");
        assert!(refused.contains("'one'"), "{refused}");
        assert!(refused.contains("None, Track or Playlist"), "{refused}");
        assert_eq!(
            reported_state().read(),
            (true, LoopStatus::Track),
            "a refused report must not change the mirror"
        );

        // Leave the process-wide mirror as the app starts it.
        assert_eq!(report_state(false, "None"), Ok(()));
        assert_eq!(reported_state().read(), (false, LoopStatus::None));
    }

    /// A change of either mirrored value is announced with the new value.
    #[test]
    fn a_change_of_shuffle_or_loop_is_announced() {
        let before = snapshot(PlaybackStatus::Playing, Some("x"), 0.5);
        let after = Snapshot {
            shuffle: true,
            loop_status: LoopStatus::Playlist,
            ..before.clone()
        };

        let changed = before.changes(&after);
        assert_eq!(changed, vec!["Shuffle", "LoopStatus"]);

        let values = after.changed_values(&changed);
        assert_eq!(
            values.get("Shuffle"),
            Some(&Value::from(true)),
            "Shuffle is a boolean on the wire"
        );
        assert_eq!(
            text(values.get("LoopStatus").expect("the changed loop status")),
            "Playlist"
        );
    }
}
