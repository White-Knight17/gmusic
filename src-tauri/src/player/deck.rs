//! The DJ decks (S1, S4): two independent players on the shared mixer.
//!
//! Queue playback never enters this module (S5): a deck owns its own `Sink`,
//! created from the live stream's mixer when the deck loads and dropped when
//! the DJ surface is left, so the queue sinks, the existing crossfade and the
//! EQ keep behaving exactly as they did.
//!
//! The state machine (`Board`) is pure — no rodio, no device — so the
//! transitions are testable without a sound card; only `Decks` touches audio.

use super::Playing;
use super::decode::{self, AdaptedSource};
use super::prefetch::Prefetch;
use rodio::{ChannelCount, Sample, SampleRate, Source};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

/// How often a loaded deck reports its position: the engine's ~4 Hz tick.
const DECK_TICK: Duration = Duration::from_millis(250);

/// The stderr key of a deck that lost the shared output.
///
/// One key for both platters, like the failure keys in `player`: the line names
/// the site, and the deck that paused is named in the message. `eprintln_once!`
/// is the terminal's bound (once per process); the UI's report is bounded
/// per device loss by the deck's own claim.
const DECK_OUTPUT_LOST: &str = "player.deck-output-lost";

/// A deck of the DJ surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deck {
    A,
    B,
}

impl Deck {
    pub const ALL: [Deck; 2] = [Deck::A, Deck::B];

    pub fn id(self) -> &'static str {
        match self {
            Deck::A => "A",
            Deck::B => "B",
        }
    }

    /// A deck named from the IPC surface (`"A"`, `"a"`, `"B"`).
    pub fn parse(value: &str) -> Result<Self, String> {
        let trimmed = value.trim();
        match trimmed.to_ascii_uppercase().as_str() {
            "A" => Ok(Deck::A),
            "B" => Ok(Deck::B),
            _ => Err(format!("unknown deck {trimmed:?}: use \"A\" or \"B\"")),
        }
    }

    fn index(self) -> usize {
        match self {
            Deck::A => 0,
            Deck::B => 1,
        }
    }
}

/// Equal-power crossfader gains for a position in `0..=1`.
///
/// Deck A is `cos(x·π/2)`, deck B is `sin(x·π/2)`: their squares add up to one,
/// so the middle of the fader keeps the loudness instead of dipping the way a
/// linear fader does. A transition is the caller interpolating the position;
/// this is stateless, and the deck's own fader and the master volume multiply
/// on top of it.
pub fn crossfader_gains(position: f32) -> (f32, f32) {
    // A NaN would poison every volume downstream: the centre is the safe answer.
    let x = if position.is_finite() {
        position.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let angle = x * std::f32::consts::FRAC_PI_2;
    (angle.cos(), angle.sin())
}

/// A fader value in `0..=1`, or `None` when it is not a number.
fn clean_fader(value: f32) -> Option<f32> {
    value.is_finite().then(|| value.clamp(0.0, 1.0))
}

/// What a deck plays: a local file or an http(s) URL (S4: Navidrome later
/// without touching the engine).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeckSource {
    Local(String),
    Url(String),
}

impl DeckSource {
    /// Accept a filesystem path or an http(s) URL, and refuse everything else
    /// before a decoder is opened.
    pub fn parse(source: &str) -> Result<Self, String> {
        let trimmed = source.trim();
        if trimmed.is_empty() {
            return Err("no source given: a deck takes a file path or an http(s) URL".into());
        }
        let lowered = trimmed.to_ascii_lowercase();
        if lowered.starts_with("http://") || lowered.starts_with("https://") {
            return Ok(DeckSource::Url(trimmed.to_owned()));
        }
        if let Some((scheme, _)) = trimmed.split_once("://") {
            return Err(format!(
                "unsupported source URL {scheme:?}: a deck takes a file path or an http(s) URL"
            ));
        }
        let path = Path::new(trimmed);
        if path.is_dir() {
            return Err(format!(
                "{trimmed} is not a file: a deck plays audio files, not folders"
            ));
        }
        if !path.exists() {
            return Err(format!("cannot open {trimmed}: no such file"));
        }
        Ok(DeckSource::Local(trimmed.to_owned()))
    }

    fn label(&self) -> &str {
        match self {
            DeckSource::Local(path) => path,
            DeckSource::Url(url) => url,
        }
    }
}

/// Why the decks cannot run: they mix on the shared stream, and exclusive mode
/// hands the device to a `hw:` PCM that bypasses rodio entirely (S10b), so
/// their sinks would produce silence instead of music.
const EXCLUSIVE_REFUSED: &str = "the DJ decks need the shared mixer, and exclusive (bit-perfect) \
     output bypasses it: turn exclusive output off in Preferences › Audio, then load the deck again";

/// Refuse to fake a deck on a path that bypasses the mixer.
pub(super) fn shared_mixer_gate(exclusive: bool, hardware_session: bool) -> Result<(), String> {
    if exclusive || hardware_session {
        return Err(EXCLUSIVE_REFUSED.to_owned());
    }
    Ok(())
}

// ---- the bass cut (S4) ----
//
// The one trick that makes a transition sound like a mix instead of two songs
// at the same loudness: drop the low end of the record that is leaving. It is a
// shelf, not an effect chain (S4 says no reverb, no FX), and it reuses the
// discipline of `crate::eq`: an RBJ biquad per channel in transposed direct form
// II, a version counter so the audio thread never takes a lock to read a knob,
// and a rodio `Source` wrapper. The queue's own equalizer is a different
// control and is not involved (S5).

/// Where the shelf bends down. Above the kick's energy and below the vocal
/// presence, so a 60 Hz sine takes the whole commanded cut while 1 kHz keeps
/// its level — both pinned in the tests below.
const BASS_CUT_HZ: f32 = 200.0;

/// RBJ shelf slope `S`: `1` is the maximally flat shelf — monotonic, without
/// overshoot past the commanded cut and without a bump above the corner.
const BASS_CUT_SLOPE: f32 = 1.0;

/// The strongest cut a deck takes. Past this the record loses its body instead
/// of its low end, which is a different (and worse) trick.
pub const MAX_BASS_CUT_DB: f32 = -24.0;

/// Flat: the shelf is bypassed and the samples pass through untouched.
pub const BASS_CUT_OFF_DB: f32 = 0.0;

/// A bass cut in dB, clamped to what the shelf supports; `None` when it is not
/// a number (a refused value keeps the previous cut, like the faders).
fn clean_bass_cut(db: f32) -> Option<f32> {
    db.is_finite()
        .then(|| db.clamp(MAX_BASS_CUT_DB, BASS_CUT_OFF_DB))
}

/// Live bass cut of one deck, shared with that deck's own source.
///
/// Same discipline as `crate::eq::EqControl`: the audio thread compares an
/// `AtomicU64` per sample and only takes the `RwLock` when the knob moved, so a
/// sweep retunes the running filters in place — no reload, no gap, no click.
#[derive(Debug)]
pub struct BassCut {
    db: RwLock<f32>,
    version: AtomicU64,
}

impl Default for BassCut {
    fn default() -> Self {
        Self {
            db: RwLock::new(BASS_CUT_OFF_DB),
            version: AtomicU64::new(1),
        }
    }
}

impl BassCut {
    /// The cut in dB (`0` = flat).
    pub fn db(&self) -> f32 {
        *self
            .db
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Move the cut, clamped into range, and return the value in force. A
    /// non-number or a no-op keeps the current value and its version, so an
    /// idle knob never wakes the audio thread.
    pub fn set(&self, db: f32) -> f32 {
        let Some(db) = clean_bass_cut(db) else {
            return self.db();
        };
        {
            let mut current = self
                .db
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if (*current - db).abs() < f32::EPSILON {
                return db;
            }
            *current = db;
        }
        self.version.fetch_add(1, Ordering::SeqCst);
        db
    }

    fn snapshot(&self) -> (u64, f32) {
        let version = self.version.load(Ordering::SeqCst);
        (version, self.db())
    }
}

/// One RBJ low-shelf biquad (transposed direct form II): the same maths and
/// state layout as `crate::eq`'s peaking filter, with the shelf coefficient
/// set instead of the peak one.
#[derive(Debug, Clone, Copy, Default)]
struct LowShelf {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl LowShelf {
    fn new(sample_rate: f32, freq: f32, db: f32, slope: f32) -> Self {
        if db.abs() < f32::EPSILON {
            // Identity: b0 = 1 and no state keeps the signal untouched.
            return Self {
                b0: 1.0,
                ..Self::default()
            };
        }
        let a = 10f32.powf(db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * (freq / sample_rate).clamp(0.0001, 0.49);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / 2.0
            * ((a + 1.0 / a) * (1.0 / slope - 1.0) + 2.0)
                .max(0.0)
                .sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha) / a0,
            b1: 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0) / a0,
            b2: a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
            a1: -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0) / a0,
            a2: ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Move to new coefficients keeping the filter memory: a knob sweep bends
    /// the response instead of clicking at every step.
    fn retune(&mut self, sample_rate: f32, freq: f32, db: f32, slope: f32) {
        let designed = Self::new(sample_rate, freq, db, slope);
        self.b0 = designed.b0;
        self.b1 = designed.b1;
        self.b2 = designed.b2;
        self.a1 = designed.a1;
        self.a2 = designed.a2;
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// A rodio source that applies one deck's live bass cut.
///
/// Only a deck wraps its source with this: the queue's playback path is left
/// exactly as it was (S5).
pub struct BassCutSource<S: Source> {
    inner: S,
    control: Arc<BassCut>,
    channels: ChannelCount,
    sample_rate: SampleRate,
    /// One shelf per channel, so stereo keeps two separate memories.
    filters: Vec<LowShelf>,
    db: f32,
    version: u64,
    channel: usize,
}

impl<S: Source> BassCutSource<S> {
    pub fn new(inner: S, control: Arc<BassCut>) -> Self {
        let mut source = Self {
            channels: inner.channels(),
            sample_rate: inner.sample_rate(),
            inner,
            control,
            filters: Vec::new(),
            db: BASS_CUT_OFF_DB,
            version: 0,
            channel: 0,
        };
        source.refresh(true);
        source
    }

    fn refresh(&mut self, force: bool) {
        let (version, db) = self.control.snapshot();
        if !force && version == self.version {
            return;
        }
        self.version = version;
        self.db = db;
        let rate = self.sample_rate as f32;
        let channels = usize::from(self.channels.max(1));
        if self.filters.len() != channels {
            self.filters = (0..channels)
                .map(|_| LowShelf::new(rate, BASS_CUT_HZ, db, BASS_CUT_SLOPE))
                .collect();
            return;
        }
        for filter in &mut self.filters {
            if db.abs() < f32::EPSILON {
                // Flat again: forget the shelf's tail, so the next cut starts
                // from a clean state instead of replaying an old transient.
                *filter = LowShelf::new(rate, BASS_CUT_HZ, db, BASS_CUT_SLOPE);
            } else {
                filter.retune(rate, BASS_CUT_HZ, db, BASS_CUT_SLOPE);
            }
        }
    }
}

impl<S: Source> Iterator for BassCutSource<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        // Cheap check: the settings lock is taken only when the knob moved.
        if self.control.version.load(Ordering::SeqCst) != self.version {
            self.refresh(false);
        }
        let channels = usize::from(self.channels.max(1));
        let channel = self.channel;
        self.channel = (self.channel + 1) % channels;
        if self.db.abs() < f32::EPSILON {
            // Flat is bypass: nothing is touched, not even by an identity
            // biquad, so a deck at 0 dB is bit-identical to no filter at all.
            return Some(sample);
        }
        match self.filters.get_mut(channel) {
            Some(filter) => Some(filter.process(sample)),
            None => Some(sample),
        }
    }
}

impl<S: Source> Source for BassCutSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        // The shelf's memory belongs to the old position: drop it, exactly like
        // the equalizer does, or the first samples after a seek carry old tail.
        for filter in &mut self.filters {
            *filter = LowShelf::new(self.sample_rate as f32, BASS_CUT_HZ, self.db, BASS_CUT_SLOPE);
        }
        self.inner.try_seek(pos)
    }
}

/// One deck as the UI draws it: id, meta, position, pause, gain and the
/// deck's own bass cut.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeckStatus {
    /// `"A"` or `"B"`.
    pub id: String,
    /// What the deck plays; `None` after a leave or a failed load.
    pub meta: Option<Playing>,
    /// Position in ms. It freezes while paused and never rewinds by itself.
    pub position_ms: u64,
    pub paused: bool,
    /// The deck's own fader, before the crossfader and the master volume.
    pub gain: f32,
    /// The deck's bass cut in dB: `0` is flat (the shelf is bypassed) and
    /// `-24` takes the low end out of the record.
    pub bass_cut_db: f32,
    /// The crossfader position both decks are mixed with (0 = A, 1 = B).
    pub crossfader: f32,
    /// What the deck contributes right now: fader × curve × master.
    pub effective_gain: f32,
    /// Why the last load failed; cleared by the next load and by leaving.
    pub error: Option<String>,
}

#[derive(Debug)]
struct Slot {
    meta: Option<Playing>,
    position_ms: u64,
    paused: bool,
    gain: f32,
    /// Bass cut in dB, mirrored into this deck's live filter by `Decks`.
    bass_cut_db: f32,
    /// Bumped whenever the load is replaced or dropped: a poll thread whose
    /// token is stale stops instead of moving the new track.
    token: u64,
    /// True once the decoder handed its samples to the sink: tells "still
    /// decoding" apart from "the source ended".
    appended: bool,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            meta: None,
            position_ms: 0,
            paused: true,
            gain: 1.0,
            bass_cut_db: BASS_CUT_OFF_DB,
            token: 0,
            appended: false,
        }
    }
}

/// The decks' logical state: what is loaded, where it is, how it is mixed.
#[derive(Debug)]
struct Board {
    slots: [Slot; 2],
    crossfader: f32,
    errors: [Option<String>; 2],
    /// The engine volume; it multiplies every deck gain.
    master: f32,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            // Centred: a fresh session mixes both decks equally.
            crossfader: 0.5,
            errors: Default::default(),
            master: 1.0,
        }
    }
}

impl Board {
    /// Replace what a deck plays and return the token its poll thread owns.
    ///
    /// A new source always starts flat: the previous track's bass cut is never
    /// inherited by the next one.
    fn load(&mut self, deck: Deck, meta: Playing, start_ms: u64) -> u64 {
        let slot = &mut self.slots[deck.index()];
        slot.meta = Some(meta);
        slot.position_ms = start_ms;
        slot.paused = true;
        slot.appended = false;
        slot.bass_cut_db = BASS_CUT_OFF_DB;
        slot.token += 1;
        self.errors[deck.index()] = None;
        slot.token
    }

    fn loaded(&self, deck: Deck) -> Option<&Playing> {
        self.slots[deck.index()].meta.as_ref()
    }

    fn token(&self, deck: Deck) -> u64 {
        self.slots[deck.index()].token
    }

    fn is_current(&self, deck: Deck, token: u64) -> bool {
        self.slots[deck.index()].token == token
    }

    fn position_ms(&self, deck: Deck) -> u64 {
        self.slots[deck.index()].position_ms
    }

    fn paused(&self, deck: Deck) -> bool {
        self.slots[deck.index()].paused
    }

    fn appended(&self, deck: Deck) -> bool {
        self.slots[deck.index()].appended
    }

    fn mark_appended(&mut self, deck: Deck, token: u64) {
        if self.is_current(deck, token) {
            self.slots[deck.index()].appended = true;
        }
    }

    /// A position observed by the deck's poll thread.
    fn observe_position(&mut self, deck: Deck, token: u64, position_ms: u64) {
        if self.is_current(deck, token) {
            self.slots[deck.index()].position_ms = position_ms;
        }
    }

    /// The load failed: the deck is emptied and the reason kept for the UI.
    fn fail(&mut self, deck: Deck, token: u64, message: String) {
        if !self.is_current(deck, token) {
            return;
        }
        let slot = &mut self.slots[deck.index()];
        slot.meta = None;
        slot.position_ms = 0;
        slot.paused = true;
        slot.appended = false;
        self.errors[deck.index()] = Some(message);
    }

    fn error(&self, deck: Deck) -> Option<&str> {
        self.errors[deck.index()].as_deref()
    }

    fn require_loaded(&self, deck: Deck) -> Result<(), String> {
        if self.loaded(deck).is_none() {
            return Err(format!("deck {}: nothing loaded", deck.id()));
        }
        Ok(())
    }

    fn pause(&mut self, deck: Deck) -> Result<(), String> {
        self.require_loaded(deck)?;
        self.slots[deck.index()].paused = true;
        Ok(())
    }

    fn play(&mut self, deck: Deck) -> Result<(), String> {
        self.require_loaded(deck)?;
        self.slots[deck.index()].paused = false;
        Ok(())
    }

    fn seek(&mut self, deck: Deck, position_ms: u64) -> Result<(), String> {
        self.require_loaded(deck)?;
        self.slots[deck.index()].position_ms = position_ms;
        Ok(())
    }

    fn set_gain(&mut self, deck: Deck, gain: f32) -> Result<f32, String> {
        let gain = clean_fader(gain).ok_or_else(|| {
            format!(
                "deck {}: gain must be a number between 0 and 1",
                deck.id()
            )
        })?;
        self.slots[deck.index()].gain = gain;
        Ok(gain)
    }

    fn set_crossfader(&mut self, position: f32) -> Result<f32, String> {
        let position = clean_fader(position)
            .ok_or_else(|| "crossfader position must be a number between 0 and 1".to_owned())?;
        self.crossfader = position;
        Ok(position)
    }

    /// Set one deck's bass cut and return the dB in force (clamped). It is a
    /// per-deck value: the other deck and the queue never see it.
    fn set_bass_cut(&mut self, deck: Deck, db: f32) -> Result<f32, String> {
        let db = clean_bass_cut(db).ok_or_else(|| {
            format!(
                "deck {}: bass cut must be a number between {MAX_BASS_CUT_DB} and \
                 {BASS_CUT_OFF_DB} dB",
                deck.id()
            )
        })?;
        self.slots[deck.index()].bass_cut_db = db;
        Ok(db)
    }

    fn bass_cut_db(&self, deck: Deck) -> f32 {
        self.slots[deck.index()].bass_cut_db
    }

    fn crossfader(&self) -> f32 {
        self.crossfader
    }

    /// The engine volume. Garbage keeps the previous value instead of muting
    /// every deck with a NaN.
    fn set_master(&mut self, volume: f32) {
        if let Some(volume) = clean_fader(volume) {
            self.master = volume;
        }
    }

    fn curve(&self, deck: Deck) -> f32 {
        let (a, b) = crossfader_gains(self.crossfader);
        match deck {
            Deck::A => a,
            Deck::B => b,
        }
    }

    /// What the deck actually contributes: an empty deck is silent whatever
    /// its fader says, otherwise fader × equal-power curve × master volume.
    fn effective_gain(&self, deck: Deck) -> f32 {
        if self.loaded(deck).is_none() {
            return 0.0;
        }
        (self.slots[deck.index()].gain * self.curve(deck) * self.master).clamp(0.0, 1.0)
    }

    fn status(&self, deck: Deck) -> DeckStatus {
        DeckStatus {
            id: deck.id().to_owned(),
            meta: self.loaded(deck).cloned(),
            position_ms: self.position_ms(deck),
            paused: self.paused(deck),
            gain: self.slots[deck.index()].gain,
            bass_cut_db: self.bass_cut_db(deck),
            crossfader: self.crossfader(),
            effective_gain: self.effective_gain(deck),
            error: self.error(deck).map(str::to_owned),
        }
    }

    fn statuses(&self) -> [DeckStatus; 2] {
        Deck::ALL.map(|deck| self.status(deck))
    }

    /// Leaving the DJ surface: both decks gone and the fader centred. The
    /// master volume belongs to the engine and stays where it is.
    ///
    /// Returns whether there was anything to drop, so a leave that changes
    /// nothing stays silent instead of flooding the window.
    fn leave(&mut self) -> bool {
        let had = self.slots.iter().any(|slot| slot.meta.is_some())
            || self.errors.iter().any(|error| error.is_some());
        for slot in &mut self.slots {
            slot.meta = None;
            slot.position_ms = 0;
            slot.paused = true;
            slot.gain = 1.0;
            slot.bass_cut_db = BASS_CUT_OFF_DB;
            slot.appended = false;
            slot.token += 1;
        }
        self.errors = [None, None];
        self.crossfader = 0.5;
        had
    }
}

/// Installed by the command layer: the engine has no app handle.
pub type DeckStateHandler = Arc<dyn Fn(DeckStatus) + Send + Sync>;

struct Inner {
    board: Mutex<Board>,
    sinks: Mutex<[Option<Arc<rodio::Sink>>; 2]>,
    /// The live bass cut of each deck, shared with the source that deck's sink
    /// is playing. It outlives a load: the source reads it, it is not copied.
    bass: [Arc<BassCut>; 2],
    on_state: Mutex<Option<DeckStateHandler>>,
    /// Health of the stream the deck sinks play into, installed by the engine
    /// (`watch_output`). The decks mix on the queue's stream, so its death is
    /// theirs, but a platter has no queue entry to relaunch — without this the
    /// poll kept ticking over a frozen position and told nobody. `None` while
    /// nothing wired it (a bare `Decks` in a test): the poll then has no
    /// device to observe and behaves as it always did.
    watch: RwLock<Option<Arc<AtomicBool>>>,
    /// One report per deck and dead output: claimed by the poll tick that sees
    /// the stream dead, cleared when that deck loads again.
    lost_claimed: [AtomicBool; 2],
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            board: Mutex::new(Board::default()),
            sinks: Mutex::new([None, None]),
            bass: std::array::from_fn(|_| Arc::new(BassCut::default())),
            on_state: Mutex::new(None),
            watch: RwLock::new(None),
            lost_claimed: std::array::from_fn(|_| AtomicBool::new(false)),
        }
    }
}

/// A decoded deck source: a local file (symphonia, native Opus, the ffmpeg
/// fallback) or an http(s) stream. One enum so a deck sink takes either
/// without a second playback path (S4).
#[allow(clippy::large_enum_variant)] // one decoded source per deck, short-lived
enum DeckStream {
    Local(decode::LocalSource),
    Remote(decode::RemoteSource),
}

impl Iterator for DeckStream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        match self {
            DeckStream::Local(source) => source.next(),
            DeckStream::Remote(source) => source.next(),
        }
    }
}

impl rodio::Source for DeckStream {
    fn current_span_len(&self) -> Option<usize> {
        match self {
            DeckStream::Local(source) => source.current_span_len(),
            DeckStream::Remote(source) => source.current_span_len(),
        }
    }

    fn channels(&self) -> rodio::ChannelCount {
        match self {
            DeckStream::Local(source) => source.channels(),
            DeckStream::Remote(source) => source.channels(),
        }
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        match self {
            DeckStream::Local(source) => source.sample_rate(),
            DeckStream::Remote(source) => source.sample_rate(),
        }
    }

    fn total_duration(&self) -> Option<Duration> {
        match self {
            DeckStream::Local(source) => source.total_duration(),
            DeckStream::Remote(source) => source.total_duration(),
        }
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        match self {
            DeckStream::Local(source) => source.try_seek(pos),
            DeckStream::Remote(source) => source.try_seek(pos),
        }
    }
}

/// What one deck poll tick does about the shared output device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputPoll {
    /// The device is alive: the tick goes on as before.
    Live,
    /// The device is dead and this is the tick that reports it.
    Report,
    /// The device is dead and this loss was already reported: park the poll.
    Park,
}

/// The deck's bound on a dead shared output.
///
/// `claimed` is the per-deck witness of "this loss was told": the first tick
/// that sees `failed` claims it ([`OutputPoll::Report`]) and every later tick
/// parks, so a dead device costs one report and no further ticks. The flag is
/// cleared by the next load, because a deck that is loaded again is a new
/// playback that can lose a device of its own.
///
/// Pure on purpose: the rule is testable without a sound card, like the rest of
/// the deck's decisions.
fn output_poll(failed: &AtomicBool, claimed: &AtomicBool) -> OutputPoll {
    if !failed.load(Ordering::SeqCst) {
        return OutputPoll::Live;
    }
    if claimed.swap(true, Ordering::SeqCst) {
        OutputPoll::Park
    } else {
        OutputPoll::Report
    }
}

/// The two decks of the DJ surface.
#[derive(Clone, Default)]
pub struct Decks {
    inner: Arc<Inner>,
}

impl Decks {
    pub fn set_state_handler(&self, handler: DeckStateHandler) {
        *self
            .inner
            .on_state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handler);
    }

    /// Hand the deck surface the shared output's health (`Player::audio_failed`).
    ///
    /// The deck sinks play into that same stream (S1), so a device that dies
    /// silences them too. Installed once by the engine, like the state handler.
    pub(super) fn watch_output(&self, failed: Arc<AtomicBool>) {
        *self
            .inner
            .watch
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(failed);
    }

    /// What this deck's poll does about the shared output right now.
    fn output_poll(&self, deck: Deck) -> OutputPoll {
        let failed = self
            .inner
            .watch
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        match failed {
            Some(failed) => output_poll(failed.as_ref(), &self.inner.lost_claimed[deck.index()]),
            // Nothing wired: no device to observe, so the tick is unchanged.
            None => OutputPoll::Live,
        }
    }

    fn board(&self) -> MutexGuard<'_, Board> {
        self.inner
            .board
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn sinks(&self) -> MutexGuard<'_, [Option<Arc<rodio::Sink>>; 2]> {
        self.inner
            .sinks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn sink(&self, deck: Deck) -> Result<Arc<rodio::Sink>, String> {
        self.sinks()[deck.index()]
            .as_ref()
            .map(Arc::clone)
            .ok_or_else(|| format!("deck {}: nothing loaded", deck.id()))
    }

    fn bass_cut(&self, deck: Deck) -> Arc<BassCut> {
        Arc::clone(&self.inner.bass[deck.index()])
    }

    /// The deck's current bass cut in dB (`0` = flat). The live filter is the
    /// source of truth; the reported status is its mirror.
    #[cfg(test)]
    pub fn bass_cut_db(&self, deck: Deck) -> f32 {
        self.bass_cut(deck).db()
    }

    /// Set one deck's bass cut. Live: the running source picks the new
    /// coefficients up on its next sample, with no reload, no gap and no effect
    /// on the other deck or on the queue (S5).
    pub fn set_bass_cut(&self, deck: Deck, db: f32) -> Result<(), String> {
        let db = self.board().set_bass_cut(deck, db)?;
        self.bass_cut(deck).set(db);
        self.emit_current(deck);
        Ok(())
    }

    fn emit(&self, state: DeckStatus) {
        let handler = self
            .inner
            .on_state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(handler) = handler {
            handler(state);
        }
    }

    fn emit_current(&self, deck: Deck) {
        let state = self.board().status(deck);
        self.emit(state);
    }

    fn emit_all(&self) {
        for state in self.board().statuses() {
            self.emit(state);
        }
    }

    /// Push the computed gains onto the deck sinks: the deck's fader times the
    /// equal-power curve times the master volume (S4).
    fn apply_gains(&self) {
        let gains = {
            let board = self.board();
            [board.effective_gain(Deck::A), board.effective_gain(Deck::B)]
        };
        for (sink, gain) in self.sinks().iter().zip(gains) {
            if let Some(sink) = sink {
                sink.set_volume(gain);
            }
        }
    }

    /// Load (replace) what a deck plays.
    ///
    /// The deck gets a fresh sink, so the previous source is stopped and its
    /// sink leaves the mixer without `Sink::clear()` — that one blocks on the
    /// mixer and would freeze the caller. Decoding happens off-thread, like
    /// every other playback; a failure reaches the UI on this deck's state.
    pub fn load(
        &self,
        deck: Deck,
        source: DeckSource,
        meta: Playing,
        start_ms: u64,
        mixer: &rodio::mixer::Mixer,
        output_channels: u16,
    ) -> Result<(), String> {
        let token = self.board().load(deck, meta, start_ms);
        // A new playback can lose a device of its own: the previous load's
        // report does not silence this one.
        self.inner.lost_claimed[deck.index()].store(false, Ordering::SeqCst);
        // A fresh source starts flat: the shelf of the track that left must not
        // stay cut on the one arriving.
        self.bass_cut(deck).set(BASS_CUT_OFF_DB);
        let fresh = Arc::new(rodio::Sink::connect_new(mixer));
        // A load waits for `deck_play`: nothing starts just because it is on a
        // platter.
        fresh.pause();
        let previous = self.sinks()[deck.index()].replace(Arc::clone(&fresh));
        if let Some(previous) = previous {
            // Non-blocking: the audio thread ends the old source on its next
            // tick, and dropping the sink takes it out of the mixer.
            previous.stop();
        }
        self.apply_gains();
        self.emit_current(deck);

        let decks = self.clone();
        std::thread::spawn(move || {
            decks.drive(deck, token, source, start_ms, fresh, output_channels);
        });
        Ok(())
    }

    /// The load's own thread: decode, hand the samples to the sink, and report
    /// the position at the engine's tick until the source ends or the load is
    /// replaced.
    fn drive(
        self,
        deck: Deck,
        token: u64,
        source: DeckSource,
        start_ms: u64,
        sink: Arc<rodio::Sink>,
        output_channels: u16,
    ) {
        let decoded: Result<(DeckStream, Option<PathBuf>), String> = match &source {
            DeckSource::Local(path) => decode::prepare_local(path)
                .map(|(stream, temp)| (DeckStream::Local(stream), temp)),
            DeckSource::Url(url) => {
                decode::open_remote_source(url, None).map(|stream| (DeckStream::Remote(stream), None))
            }
        };
        let (stream, temp) = match decoded {
            Ok(prepared) => prepared,
            Err(error) => {
                self.fail(
                    deck,
                    token,
                    format!(
                        "deck {}: {} could not be decoded: {error}",
                        deck.id(),
                        source.label()
                    ),
                );
                return;
            }
        };

        // S11a: the deck mixes into the same device as the queue, so a file
        // with more channels than the device is folded down first.
        let channels = stream.channels();
        let mixing = decode::mixing_for(channels, output_channels);
        if mixing == decode::Mixing::Downmix {
            eprintln!(
                "[deck] downmix: {channels} ch ({}) -> {output_channels} ch stereo",
                decode::layout_name(channels)
            );
        }
        // This deck's own bass cut, outermost so every sample the sink pulls is
        // filtered (S4). The queue's sources never pass through here (S5).
        sink.append(BassCutSource::new(
            Prefetch::new(AdaptedSource::new(stream, mixing)),
            self.bass_cut(deck),
        ));
        {
            let mut board = self.board();
            board.mark_appended(deck, token);
        }
        if start_ms > 0 {
            // Give the sink a beat to register the source's length, exactly
            // like the queue's resume path; a live stream cannot seek and says
            // so instead of pretending it started there.
            std::thread::sleep(Duration::from_millis(60));
            if let Err(error) = sink.try_seek(Duration::from_millis(start_ms)) {
                eprintln!(
                    "[deck] deck {} cannot start at {start_ms} ms: {error}",
                    deck.id()
                );
            }
        }

        // error-path-audit: bounded — a position poll, not a retry: it ends
        // when the load is replaced (`is_current`), when the source drains, and
        // when the shared output dies (`output_poll` claims the one report and
        // the poll parks instead of ticking over a dead device); it sleeps
        // `DECK_TICK` between iterations instead of spinning, and the only
        // message it can write is that claim.
        loop {
            if !self.board().is_current(deck, token) {
                break;
            }
            let position_ms = sink.get_pos().as_millis() as u64;
            self.observe(deck, token, position_ms);
            match self.output_poll(deck) {
                OutputPoll::Live => {}
                OutputPoll::Report => {
                    self.lose_output(deck, token, position_ms);
                    break;
                }
                // Already reported: the device stays dead only until the queue
                // reopens it, so there is nothing left to watch here.
                OutputPoll::Park => break,
            }
            if sink.empty() {
                self.finish(deck, token);
                break;
            }
            std::thread::sleep(DECK_TICK);
        }
        if let Some(temp) = temp {
            // Remove the transcoded intermediate once this load is over.
            std::fs::remove_file(&temp).ok();
        }
    }

    /// Report a position from the deck's poll thread.
    fn observe(&self, deck: Deck, token: u64, position_ms: u64) {
        let state = {
            let mut board = self.board();
            board.observe_position(deck, token, position_ms);
            board.status(deck)
        };
        self.emit(state);
    }

    /// The source ended on its own: the deck stops where it finished.
    fn finish(&self, deck: Deck, token: u64) {
        let state = {
            let mut board = self.board();
            if !board.is_current(deck, token) {
                return;
            }
            board.pause(deck).ok();
            board.status(deck)
        };
        self.emit(state);
    }

    /// The shared output died: say so once on this deck and leave the poll.
    ///
    /// The report rides the deck's own state, which the DJ surface already
    /// draws, and not `OutputLost`: that one is the window's order to relaunch
    /// the **queue** track by `song_id`, and a platter has no queue entry — its
    /// own guard would drop the report and the user would still see nothing.
    /// The deck is emptied like a failed load because the stream that carried
    /// it is gone; loading it again reopens the device (`ensure_output_for`).
    fn lose_output(&self, deck: Deck, token: u64, position_ms: u64) {
        crate::eprintln_once!(
            DECK_OUTPUT_LOST,
            "[deck] audio output lost at {position_ms} ms; deck {} parked",
            deck.id()
        );
        self.fail(
            deck,
            token,
            format!(
                "deck {}: the audio output was lost at {position_ms} ms — load the deck again",
                deck.id()
            ),
        );
    }

    /// The load failed: empty the deck, drop its silent sink and tell the UI
    /// why.
    fn fail(&self, deck: Deck, token: u64, message: String) {
        let state = {
            let mut board = self.board();
            board.fail(deck, token, message);
            if !board.is_current(deck, token) {
                return;
            }
            board.status(deck)
        };
        if let Some(sink) = self.sinks()[deck.index()].take() {
            sink.stop();
        }
        self.emit(state);
    }

    pub fn play(&self, deck: Deck) -> Result<(), String> {
        let sink = self.sink(deck)?;
        {
            let board = self.board();
            board.require_loaded(deck)?;
            // Still decoding is not "ended": the samples will arrive and play.
            if board.appended(deck) && sink.empty() {
                return Err(format!(
                    "deck {}: the source has ended — load it again",
                    deck.id()
                ));
            }
        }
        sink.play();
        self.board().play(deck)?;
        self.emit_current(deck);
        Ok(())
    }

    pub fn pause(&self, deck: Deck) -> Result<(), String> {
        let sink = self.sink(deck)?;
        sink.pause();
        {
            let position_ms = sink.get_pos().as_millis() as u64;
            let appended = !sink.empty();
            let mut board = self.board();
            // Pausing freezes the clock where it is; it never rewinds.
            board.pause(deck)?;
            if appended {
                // Only a sink that actually holds the source has a position:
                // a pause during the decode would otherwise report 0 ms.
                let token = board.token(deck);
                board.observe_position(deck, token, position_ms);
            }
        }
        self.emit_current(deck);
        Ok(())
    }

    pub fn seek(&self, deck: Deck, position_ms: u64) -> Result<(), String> {
        let sink = self.sink(deck)?;
        self.board().require_loaded(deck)?;
        sink.try_seek(Duration::from_millis(position_ms))
            .map_err(|error| {
                format!(
                    "deck {}: cannot seek to {position_ms} ms: {error}",
                    deck.id()
                )
            })?;
        self.board().seek(deck, position_ms)?;
        self.emit_current(deck);
        Ok(())
    }

    pub fn set_gain(&self, deck: Deck, gain: f32) -> Result<(), String> {
        self.board().set_gain(deck, gain)?;
        self.apply_gains();
        self.emit_current(deck);
        Ok(())
    }

    /// The crossfader is a position, not a one-shot transition: the caller
    /// interpolates it and both decks follow.
    pub fn set_crossfader(&self, position: f32) -> Result<(), String> {
        self.board().set_crossfader(position)?;
        self.apply_gains();
        self.emit_all();
        Ok(())
    }

    /// The engine volume changed: every deck gain is multiplied by it.
    pub fn set_master(&self, volume: f32) {
        let loaded = {
            let mut board = self.board();
            board.set_master(volume);
            board.loaded(Deck::A).is_some() || board.loaded(Deck::B).is_some()
        };
        if !loaded {
            return;
        }
        self.apply_gains();
        self.emit_all();
    }

    /// Leave the DJ surface: both decks stop and their sinks leave the mixer,
    /// so the shared output is left with exactly the sinks the queue had (S5).
    pub fn leave(&self) {
        let had_state = self.board().leave();
        // Both shelves go flat: no silent bass cut is left behind for the next
        // session (a device reopen drops the decks through this same path).
        for deck in Deck::ALL {
            self.bass_cut(deck).set(BASS_CUT_OFF_DB);
        }
        let mut dropped = false;
        for slot in self.sinks().iter_mut() {
            if let Some(sink) = slot.take() {
                sink.stop();
                dropped = true;
            }
        }
        if had_state || dropped {
            self.emit_all();
        }
    }

    #[cfg(test)]
    fn connected_sinks(&self) -> usize {
        self.sinks().iter().filter(|sink| sink.is_some()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::{ChannelCount, SampleRate, Source};

    /// Deterministic sine source (`f32`) for DSP assertions, low amplitude so
    /// nothing here ever touches a clipper.
    const AMP: f32 = 0.1;

    struct Sine {
        freq: f32,
        rate: u32,
        channels: u16,
        pos: u64,
    }

    impl Sine {
        fn mono(freq: f32) -> Self {
            Self { freq, rate: 48_000, channels: 1, pos: 0 }
        }
    }

    impl Iterator for Sine {
        type Item = f32;

        fn next(&mut self) -> Option<f32> {
            let t = self.pos as f32 / self.rate as f32;
            self.pos += 1;
            Some((2.0 * std::f32::consts::PI * self.freq * t).sin() * AMP)
        }
    }

    impl Source for Sine {
        fn current_span_len(&self) -> Option<usize> {
            None
        }

        fn channels(&self) -> ChannelCount {
            self.channels
        }

        fn sample_rate(&self) -> SampleRate {
            self.rate
        }

        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    fn rms(values: &[f32]) -> f32 {
        (values.iter().map(|v| v * v).sum::<f32>() / values.len() as f32).sqrt()
    }

    /// The deck's shelf measured at `freq` for a commanded cut, with the same
    /// window the EQ tests use: skip the settling time, then compare RMS.
    fn measured_db(freq: f32, command_db: f32) -> f32 {
        let control = Arc::new(BassCut::default());
        control.set(command_db);
        let mut filtered = BassCutSource::new(Sine::mono(freq), control);
        for _ in 0..4_800 {
            filtered.next();
        }
        let out: Vec<f32> = (&mut filtered).take(9_600).collect();
        let reference = rms(
            &Sine::mono(freq)
                .skip(4_800)
                .take(9_600)
                .collect::<Vec<f32>>(),
        );
        20.0 * (rms(&out) / reference).log10()
    }

    fn meta(id: &str) -> Playing {
        Playing {
            song_id: id.to_owned(),
            title: format!("title {id}"),
            artist: None,
        }
    }

    fn fixture(name: &str) -> String {
        format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    // ---- the curve ----

    #[test]
    fn the_crossfader_ends_are_solo_and_the_middle_is_equal_power() {
        let (a, b) = crossfader_gains(0.0);
        assert!((a - 1.0).abs() < 1e-6, "A full at 0, got {a}");
        assert!(b.abs() < 1e-6, "B muted at 0, got {b}");
        let (a, b) = crossfader_gains(1.0);
        assert!(a.abs() < 1e-6, "A muted at 1, got {a}");
        assert!((b - 1.0).abs() < 1e-6, "B full at 1, got {b}");
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let (a, b) = crossfader_gains(0.5);
        assert!((a - half).abs() < 1e-5, "A at the middle, got {a}");
        assert!((b - half).abs() < 1e-5, "B at the middle, got {b}");
        // Equal power across the whole travel: a transition does not dip.
        for step in 0..=20 {
            let x = step as f32 / 20.0;
            let (a, b) = crossfader_gains(x);
            assert!(
                (a * a + b * b - 1.0).abs() < 1e-4,
                "position {x}: {a}^2 + {b}^2 must stay 1"
            );
        }
    }

    #[test]
    fn a_crossfader_position_outside_the_range_is_clamped() {
        assert_eq!(crossfader_gains(-3.0), crossfader_gains(0.0));
        assert_eq!(crossfader_gains(9.0), crossfader_gains(1.0));
        // A NaN would poison every volume downstream: the centre is the safe answer.
        assert_eq!(crossfader_gains(f32::NAN), crossfader_gains(0.5));
    }

    // ---- what a deck can play ----

    #[test]
    fn a_deck_is_named_a_or_b() {
        assert_eq!(Deck::parse(" a ").unwrap(), Deck::A);
        assert_eq!(Deck::parse("B").unwrap(), Deck::B);
        assert_eq!(Deck::parse("a").unwrap(), Deck::A);
        let error = Deck::parse("C").unwrap_err();
        assert!(
            error.contains("C") && error.contains("\"A\""),
            "the error names the value and the valid decks: {error}"
        );
    }

    #[test]
    fn the_deck_meta_keeps_the_queue_payload_shape() {
        // `Playing` is also what the queue sends to the window: the deck's
        // `meta` is deserialized from it, and its keys cannot drift.
        let payload = Playing {
            song_id: "s".into(),
            title: "t".into(),
            artist: None,
        };
        assert_eq!(
            serde_json::to_value(&payload).unwrap(),
            serde_json::json!({ "song_id": "s", "title": "t", "artist": null })
        );
        let meta: Playing =
            serde_json::from_value(serde_json::json!({ "song_id": "s", "title": "t" }))
                .unwrap();
        assert_eq!(meta.song_id, "s");
        assert_eq!(meta.artist, None, "an omitted artist is not an error");
    }

    #[test]
    fn a_deck_takes_a_local_file_or_an_http_url() {
        assert_eq!(
            DeckSource::parse("http://nav:4533/rest/stream?id=1").unwrap(),
            DeckSource::Url("http://nav:4533/rest/stream?id=1".into())
        );
        assert_eq!(
            DeckSource::parse("https://nav.example/t.mp3").unwrap(),
            DeckSource::Url("https://nav.example/t.mp3".into())
        );

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp3");
        std::fs::write(&file, b"not really audio").unwrap();
        let path = file.to_string_lossy().into_owned();
        assert_eq!(DeckSource::parse(&path).unwrap(), DeckSource::Local(path));

        let missing = dir.path().join("nope.mp3");
        let error = DeckSource::parse(&missing.to_string_lossy()).unwrap_err();
        assert!(error.contains("nope.mp3"), "the error names the file: {error}");

        let blank = DeckSource::parse("   ").unwrap_err();
        assert!(blank.contains("source"), "a blank source is refused: {blank}");

        let scheme = DeckSource::parse("ftp://host/t.mp3").unwrap_err();
        assert!(scheme.contains("http"), "only http(s) URLs are accepted: {scheme}");

        let directory = DeckSource::parse(&dir.path().to_string_lossy()).unwrap_err();
        assert!(
            directory.contains("not a file"),
            "a folder is not a track: {directory}"
        );
    }

    #[test]
    fn the_decks_refuse_to_play_on_a_bypassed_mixer() {
        assert!(shared_mixer_gate(false, false).is_ok());
        let exclusive = shared_mixer_gate(true, false).unwrap_err();
        assert!(
            exclusive.contains("exclusive") && exclusive.contains("Preferences"),
            "the error explains what to turn off: {exclusive}"
        );
        assert!(shared_mixer_gate(false, true).is_err());
    }

    // ---- the state machine ----

    #[test]
    fn loading_a_deck_replaces_what_it_was_playing() {
        let mut board = Board::default();
        let first = board.load(Deck::A, meta("first"), 0);
        assert_eq!(board.loaded(Deck::A).unwrap().song_id, "first");
        let second = board.load(Deck::A, meta("second"), 4_000);
        assert_ne!(
            first, second,
            "a replaced load must invalidate the previous poll thread"
        );
        assert_eq!(
            board.loaded(Deck::A).unwrap().song_id,
            "second",
            "the deck plays what was loaded last"
        );
        assert_eq!(board.position_ms(Deck::A), 4_000, "a load starts where asked");
        assert!(board.paused(Deck::A), "loading does not start the deck by itself");
        assert!(board.loaded(Deck::B).is_none(), "the other deck is untouched");
    }

    #[test]
    fn a_failed_load_empties_the_deck_and_keeps_the_reason() {
        let mut board = Board::default();
        let token = board.load(Deck::B, meta("broken"), 0);
        board.fail(Deck::B, token, "decode failed".into());
        assert!(
            board.loaded(Deck::B).is_none(),
            "a deck that failed must not claim a track"
        );
        assert_eq!(board.error(Deck::B), Some("decode failed"));

        // A late failure from a replaced load cannot empty the new one.
        let fresh = board.load(Deck::B, meta("good"), 0);
        board.fail(Deck::B, token, "old failure".into());
        assert_eq!(board.loaded(Deck::B).unwrap().song_id, "good");
        assert_eq!(board.error(Deck::B), None);
        assert_ne!(fresh, token);
    }

    #[test]
    fn pausing_a_deck_keeps_its_position() {
        let mut board = Board::default();
        let token = board.load(Deck::A, meta("t"), 0);
        board.observe_position(Deck::A, token, 12_000);
        board.pause(Deck::A).unwrap();
        assert!(board.paused(Deck::A));
        assert_eq!(
            board.position_ms(Deck::A),
            12_000,
            "a pause freezes the position, it does not rewind"
        );
        board.pause(Deck::A).unwrap();
        assert_eq!(board.position_ms(Deck::A), 12_000);
        board.play(Deck::A).unwrap();
        assert!(!board.paused(Deck::A));
        assert_eq!(
            board.position_ms(Deck::A),
            12_000,
            "resuming continues from the pause point"
        );
    }

    #[test]
    fn a_position_from_a_replaced_load_is_ignored() {
        let mut board = Board::default();
        let stale = board.load(Deck::A, meta("gone"), 0);
        board.load(Deck::A, meta("now"), 0);
        board.observe_position(Deck::A, stale, 99_000);
        assert_eq!(
            board.position_ms(Deck::A),
            0,
            "the old poll thread must not move the new track"
        );
    }

    #[test]
    fn a_deck_with_nothing_loaded_refuses_transport() {
        let mut board = Board::default();
        let play = board.play(Deck::A).unwrap_err();
        assert!(play.contains("deck A") && play.contains("nothing"), "{play}");
        let pause = board.pause(Deck::B).unwrap_err();
        assert!(pause.contains("deck B"), "{pause}");
        let seek = board.seek(Deck::A, 1_000).unwrap_err();
        assert!(seek.contains("nothing"), "{seek}");
    }

    #[test]
    fn seeking_moves_the_deck_and_keeps_it_paused() {
        let mut board = Board::default();
        board.load(Deck::A, meta("t"), 0);
        board.pause(Deck::A).unwrap();
        board.seek(Deck::A, 33_000).unwrap();
        assert_eq!(board.position_ms(Deck::A), 33_000);
        assert!(board.paused(Deck::A), "a seek is not a play");
    }

    // ---- the fader maths ----

    #[test]
    fn the_master_volume_and_the_deck_fader_multiply_the_curve() {
        let mut board = Board::default();
        board.set_master(0.5);
        board.load(Deck::A, meta("a"), 0);
        board.load(Deck::B, meta("b"), 0);
        board.set_gain(Deck::A, 0.8).unwrap();
        board.set_gain(Deck::B, 0.5).unwrap();

        board.set_crossfader(0.0).unwrap();
        assert!((board.effective_gain(Deck::A) - 0.4).abs() < 1e-5);
        assert!(board.effective_gain(Deck::B).abs() < 1e-5, "B is faded out");

        let half = std::f32::consts::FRAC_1_SQRT_2;
        board.set_crossfader(0.5).unwrap();
        assert!((board.effective_gain(Deck::A) - 0.8 * half * 0.5).abs() < 1e-5);
        assert!((board.effective_gain(Deck::B) - 0.5 * half * 0.5).abs() < 1e-5);

        board.set_crossfader(1.0).unwrap();
        assert!(board.effective_gain(Deck::A).abs() < 1e-5, "A is faded out");
        assert!((board.effective_gain(Deck::B) - 0.25).abs() < 1e-5);
    }

    #[test]
    fn an_empty_deck_contributes_nothing() {
        let mut board = Board::default();
        board.set_gain(Deck::A, 1.0).unwrap();
        board.set_crossfader(0.0).unwrap();
        assert_eq!(
            board.effective_gain(Deck::A),
            0.0,
            "a deck with nothing loaded is silent, whatever its fader says"
        );
    }

    #[test]
    fn deck_gain_and_crossfader_are_clamped_and_refuse_non_numbers() {
        let mut board = Board::default();
        board.load(Deck::A, meta("a"), 0);
        assert_eq!(board.set_gain(Deck::A, 4.0).unwrap(), 1.0);
        assert_eq!(board.set_gain(Deck::A, -1.0).unwrap(), 0.0);
        let kept = board.status(Deck::A).gain;
        assert!(board.set_gain(Deck::A, f32::NAN).is_err());
        assert!(
            (board.status(Deck::A).gain - kept).abs() < 1e-6,
            "a refused gain keeps the previous value"
        );
        assert!(board.set_crossfader(f32::NAN).is_err());
        assert!((board.crossfader() - 0.5).abs() < 1e-6);
        assert_eq!(board.set_crossfader(2.0).unwrap(), 1.0);
        assert_eq!(board.set_crossfader(-2.0).unwrap(), 0.0);
    }

    // ---- leaving the DJ surface ----

    #[test]
    fn leaving_the_dj_surface_drops_both_decks() {
        let mut board = Board::default();
        let a = board.load(Deck::A, meta("a"), 1_000);
        let b = board.load(Deck::B, meta("b"), 2_000);
        board.set_crossfader(1.0).unwrap();
        board.set_gain(Deck::B, 0.3).unwrap();
        board.set_master(0.7);
        assert!(board.leave(), "there was something to drop");
        for deck in Deck::ALL {
            assert!(board.loaded(deck).is_none(), "deck {} must be empty", deck.id());
            assert_eq!(board.position_ms(deck), 0);
            assert!(board.paused(deck));
            assert_eq!(board.effective_gain(deck), 0.0);
        }
        assert!(
            (board.crossfader() - 0.5).abs() < 1e-6,
            "the next session starts with the fader centred"
        );
        assert!(
            (board.effective_gain(Deck::A) - 0.0).abs() < 1e-6,
            "the master volume is the engine's, not the DJ surface's"
        );
        assert_ne!(board.token(Deck::A), a, "the old poll threads must stop");
        assert_ne!(board.token(Deck::B), b);
        assert!(!board.leave(), "leaving again is a no-op");
    }

    // ---- the engine around the board, on a mixer with no sound card ----

    fn record(decks: &Decks) -> Arc<Mutex<Vec<DeckStatus>>> {
        let states = Arc::new(Mutex::new(Vec::<DeckStatus>::new()));
        let sink = Arc::clone(&states);
        decks.set_state_handler(Arc::new(move |status: DeckStatus| {
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(status);
        }));
        states
    }

    /// The last state a deck reported.
    fn last(states: &Mutex<Vec<DeckStatus>>, deck: Deck) -> Option<DeckStatus> {
        states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .rev()
            .find(|state| state.id == deck.id())
            .cloned()
    }

    fn wait_for(
        states: &Mutex<Vec<DeckStatus>>,
        deck: Deck,
        mut ready: impl FnMut(&DeckStatus) -> bool,
    ) -> DeckStatus {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(state) = last(states, deck)
                && ready(&state)
            {
                return state;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "deck {} never reported the expected state; saw {:?}",
                deck.id(),
                last(states, deck)
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn a_deck_load_replaces_the_source_and_leaving_drops_both_decks() {
        // A mixer with nobody pulling on it: no sound card, but the deck's
        // sink, its state machine and the events are all exercised.
        let (mixer, _output) = rodio::mixer::mixer(2, 48_000);
        let decks = Decks::default();
        let states = record(&decks);

        decks
            .load(
                Deck::A,
                DeckSource::Local(fixture("sine.mp3")),
                meta("first"),
                0,
                &mixer,
                2,
            )
            .unwrap();
        let first = wait_for(&states, Deck::A, |state| {
            state.meta.as_ref().is_some_and(|meta| meta.song_id == "first")
        });
        assert!(first.error.is_none(), "a good source loads: {first:?}");
        assert!(first.paused, "a load waits for deck_play");
        assert_eq!(decks.connected_sinks(), 1);

        decks
            .load(
                Deck::A,
                DeckSource::Local(fixture("sine.flac")),
                meta("second"),
                0,
                &mixer,
                2,
            )
            .unwrap();
        let second = wait_for(&states, Deck::A, |state| {
            state.meta.as_ref().is_some_and(|meta| meta.song_id == "second")
        });
        assert!(second.error.is_none(), "{second:?}");
        assert_eq!(
            decks.connected_sinks(),
            1,
            "a replacement load reuses the deck, it does not stack sinks"
        );

        decks
            .load(
                Deck::B,
                DeckSource::Local(fixture("sine.ogg")),
                meta("other"),
                0,
                &mixer,
                2,
            )
            .unwrap();
        wait_for(&states, Deck::B, |state| state.meta.is_some());

        decks.leave();
        for deck in Deck::ALL {
            let state = last(&states, deck).expect("the leave is reported");
            assert!(state.meta.is_none(), "deck {} was not dropped: {state:?}", deck.id());
            assert!(state.paused);
        }
        assert_eq!(
            decks.connected_sinks(),
            0,
            "leaving the DJ surface must drop both deck sinks"
        );
    }

    #[test]
    fn a_source_that_cannot_be_decoded_reports_the_reason() {
        let (mixer, _output) = rodio::mixer::mixer(2, 48_000);
        let decks = Decks::default();
        let states = record(&decks);

        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken.mp3");
        std::fs::write(&broken, b"definitely not an mp3").unwrap();

        decks
            .load(
                Deck::B,
                DeckSource::Local(broken.to_string_lossy().into_owned()),
                meta("broken"),
                0,
                &mixer,
                2,
            )
            .unwrap();

        let state = wait_for(&states, Deck::B, |state| state.error.is_some());
        let error = state.error.clone().unwrap();
        assert!(
            error.contains("deck B") && error.contains("broken.mp3"),
            "the failure names the deck and the source: {error}"
        );
        assert!(
            state.meta.is_none(),
            "a failed deck is empty, it must not keep the title: {state:?}"
        );
        decks.leave();
    }

    // ---- the bass cut (S4) ----

    #[test]
    fn a_flat_deck_is_bit_identical_to_no_filter() {
        let control = Arc::new(BassCut::default());
        let mut deck = BassCutSource::new(Sine::mono(60.0), Arc::clone(&control));
        let mut reference = Sine::mono(60.0);

        for i in 0..4_800 {
            assert_eq!(
                deck.next().unwrap(),
                reference.next().unwrap(),
                "flat: sample {i} must pass through untouched"
            );
        }

        // A cut, then back to flat: the tail is the raw sine again, not a
        // quieter copy and not a stale filter tail.
        control.set(-12.0);
        for _ in 0..2_048 {
            deck.next();
            reference.next();
        }
        control.set(0.0);
        for _ in 0..2 {
            deck.next();
            reference.next();
        }
        for i in 0..4_800 {
            assert_eq!(
                deck.next().unwrap(),
                reference.next().unwrap(),
                "back to flat: sample {i} must pass through untouched"
            );
        }
    }

    #[test]
    fn the_bass_cut_takes_the_commanded_db_at_60_hz_and_leaves_1_khz_alone() {
        for command in [-6.0, -12.0, -24.0] {
            // The kick and the bass line live here: the whole commanded cut.
            let low = measured_db(60.0, command);
            assert!(
                (low - command).abs() < 1.5,
                "60 Hz with a {command} dB cut measured {low:.2} dB"
            );
            // A vocal or a guitar must survive the transition untouched.
            let high = measured_db(1_000.0, command);
            assert!(
                high.abs() < 0.5,
                "1 kHz must stay within 0.5 dB of untouched, measured {high:.2} dB for a {command} dB cut"
            );
        }
    }

    #[test]
    fn the_cut_can_be_turned_while_the_deck_plays() {
        let control = Arc::new(BassCut::default());
        let mut deck = BassCutSource::new(Sine::mono(60.0), Arc::clone(&control));
        let flat: Vec<f32> = (&mut deck).take(9_600).collect();

        // No reload, no gap: the running source follows the knob.
        control.set(-12.0);
        for _ in 0..4_800 {
            deck.next();
        }
        let cut: Vec<f32> = (&mut deck).take(9_600).collect();

        let drop_db = 20.0 * (rms(&cut) / rms(&flat)).log10();
        assert!(
            (drop_db + 12.0).abs() < 1.5,
            "a live knob move must take ~12 dB off 60 Hz, measured {drop_db:.2} dB"
        );
    }

    #[test]
    fn the_live_cut_clamps_and_ignores_non_numbers() {
        let cut = BassCut::default();
        assert_eq!(cut.db(), BASS_CUT_OFF_DB, "a deck starts flat");
        assert_eq!(cut.set(-99.0), MAX_BASS_CUT_DB);
        assert_eq!(cut.db(), MAX_BASS_CUT_DB);
        assert_eq!(cut.set(6.0), BASS_CUT_OFF_DB, "a boost is not a cut");
        assert_eq!(
            cut.set(f32::NAN),
            BASS_CUT_OFF_DB,
            "a non-number never moves the cut"
        );
        assert_eq!(cut.db(), BASS_CUT_OFF_DB);
    }

    #[test]
    fn a_bass_cut_outside_the_range_is_clamped_and_a_non_number_is_refused() {
        let mut board = Board::default();
        board.load(Deck::A, meta("a"), 0);
        board.load(Deck::B, meta("b"), 0);

        assert_eq!(board.set_bass_cut(Deck::A, -99.0).unwrap(), MAX_BASS_CUT_DB);
        assert_eq!(board.bass_cut_db(Deck::A), MAX_BASS_CUT_DB);
        assert_eq!(board.set_bass_cut(Deck::A, 6.0).unwrap(), BASS_CUT_OFF_DB);
        board.set_bass_cut(Deck::A, -9.0).unwrap();

        let error = board.set_bass_cut(Deck::A, f32::NAN).unwrap_err();
        assert!(
            error.contains("deck A") && error.contains("dB"),
            "the error names the deck and the unit: {error}"
        );
        assert_eq!(
            board.bass_cut_db(Deck::A),
            -9.0,
            "a refused value keeps the previous cut"
        );
        assert_eq!(
            board.bass_cut_db(Deck::B),
            BASS_CUT_OFF_DB,
            "a cut is per deck"
        );
        assert_eq!(board.status(Deck::A).bass_cut_db, -9.0);
    }

    #[test]
    fn a_cut_on_one_deck_leaves_the_other_alone() {
        let (mixer, _output) = rodio::mixer::mixer(2, 48_000);
        let decks = Decks::default();
        let states = record(&decks);
        for (deck, name) in [(Deck::A, "a.mp3"), (Deck::B, "b.mp3")] {
            decks
                .load(deck, DeckSource::Local(fixture(name)), meta("t"), 0, &mixer, 2)
                .unwrap();
        }
        wait_for(&states, Deck::B, |state| state.meta.is_some());

        decks.set_bass_cut(Deck::A, -12.0).unwrap();
        assert_eq!(decks.bass_cut_db(Deck::A), -12.0);
        assert_eq!(
            decks.bass_cut_db(Deck::B),
            BASS_CUT_OFF_DB,
            "deck B's source must not be filtered by deck A's knob"
        );
        assert_eq!(
            last(&states, Deck::B).unwrap().bass_cut_db,
            BASS_CUT_OFF_DB,
            "and it must not be reported as cut either"
        );
        decks.leave();
    }

    #[test]
    fn a_new_load_returns_the_deck_to_flat() {
        let (mixer, _output) = rodio::mixer::mixer(2, 48_000);
        let decks = Decks::default();
        let states = record(&decks);

        decks
            .load(
                Deck::A,
                DeckSource::Local(fixture("sine.mp3")),
                meta("first"),
                0,
                &mixer,
                2,
            )
            .unwrap();
        wait_for(&states, Deck::A, |state| {
            state.meta.as_ref().is_some_and(|meta| meta.song_id == "first")
        });
        decks.set_bass_cut(Deck::A, -18.0).unwrap();
        let cut = wait_for(&states, Deck::A, |state| state.bass_cut_db < -0.5);
        assert!((cut.bass_cut_db + 18.0).abs() < 1e-5, "{cut:?}");

        // A different track on the same platter must start with its bass.
        decks
            .load(
                Deck::A,
                DeckSource::Local(fixture("sine.flac")),
                meta("second"),
                0,
                &mixer,
                2,
            )
            .unwrap();
        let fresh = wait_for(&states, Deck::A, |state| {
            state.meta.as_ref().is_some_and(|meta| meta.song_id == "second")
        });
        assert_eq!(
            fresh.bass_cut_db, BASS_CUT_OFF_DB,
            "a new source must not inherit the previous cut"
        );
        assert_eq!(
            decks.bass_cut_db(Deck::A),
            BASS_CUT_OFF_DB,
            "the new source's shelf must be bypassed"
        );
        decks.leave();
    }

    // ---- a dead shared output ----

    #[test]
    fn the_deck_poll_parks_once_when_the_shared_output_dies() {
        let failed = AtomicBool::new(false);
        let claimed = AtomicBool::new(false);

        // A live device keeps the 250 ms tick and claims nothing.
        for _ in 0..1_000 {
            assert_eq!(output_poll(&failed, &claimed), OutputPoll::Live);
        }
        assert!(
            !claimed.load(Ordering::SeqCst),
            "a healthy device claims no report"
        );

        // The device dies: one tick reports it, every later tick parks.
        failed.store(true, Ordering::SeqCst);
        let mut reports = 0;
        for _ in 0..1_000 {
            match output_poll(&failed, &claimed) {
                OutputPoll::Report => reports += 1,
                OutputPoll::Park => {}
                OutputPoll::Live => panic!("a dead device is never live"),
            }
        }
        assert_eq!(reports, 1, "one report per device loss, not one per tick");
    }

    #[test]
    fn a_deck_on_a_dead_output_says_so_once_and_stops_ticking() {
        let (mixer, _output) = rodio::mixer::mixer(2, 48_000);
        let decks = Decks::default();
        let failed = Arc::new(AtomicBool::new(false));
        decks.watch_output(Arc::clone(&failed));
        let states = record(&decks);

        decks
            .load(
                Deck::A,
                DeckSource::Local(fixture("sine.mp3")),
                meta("t"),
                0,
                &mixer,
                2,
            )
            .unwrap();
        wait_for(&states, Deck::A, |state| state.meta.is_some());

        // The stream the platter plays into dies under it.
        failed.store(true, Ordering::SeqCst);
        let lost = wait_for(&states, Deck::A, |state| state.error.is_some());
        let reason = lost.error.as_deref().unwrap_or_default().to_owned();
        assert!(
            reason.contains("audio output was lost"),
            "the platter names what happened: {reason}"
        );
        assert!(
            lost.meta.is_none(),
            "a dead stream leaves nothing loaded: {lost:?}"
        );

        // Parked: the poll ticks 4 times a second, so silence proves it stopped.
        let seen = states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len();
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(
            states
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .len(),
            seen,
            "the poll must park instead of ticking over a dead device"
        );
        decks.leave();
    }

    #[test]
    fn leaving_the_dj_surface_returns_the_decks_to_flat() {
        let (mixer, _output) = rodio::mixer::mixer(2, 48_000);
        let decks = Decks::default();
        let states = record(&decks);
        for (deck, name) in [(Deck::A, "sine.mp3"), (Deck::B, "sine.flac")] {
            decks
                .load(deck, DeckSource::Local(fixture(name)), meta("t"), 0, &mixer, 2)
                .unwrap();
        }
        wait_for(&states, Deck::B, |state| state.meta.is_some());
        decks.set_bass_cut(Deck::A, -12.0).unwrap();
        decks.set_bass_cut(Deck::B, -24.0).unwrap();

        decks.leave();
        for deck in Deck::ALL {
            assert_eq!(
                decks.bass_cut_db(deck),
                BASS_CUT_OFF_DB,
                "deck {} must not leave a silent cut behind",
                deck.id()
            );
            assert_eq!(
                last(&states, deck).unwrap().bass_cut_db,
                BASS_CUT_OFF_DB,
                "the reported state of deck {} is flat again",
                deck.id()
            );
        }
    }
}
