//! Audio playback engine.
//!
//! A song is streamed from the subsonic `stream` endpoint and decoded by rodio
//! into the system output; local files are decoded from disk. Decoding details
//! live in `decode.rs`, the sinks/crossfade/queue here.

use crate::config::ServerConfig;
use crate::eq::{EqControl, EqSettings, EqSource};
use decode::passthrough::PassthroughInfo;
use rodio::Source as _;
use std::sync::Mutex;

/// What the window hears when the output device dies: which track was on air
/// and the position (ms) it had reached.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OutputLost {
    pub song_id: String,
    pub position_ms: u64,
}

/// How the UI hears that the output device died. The engine has no app handle,
/// so the command layer installs this reporter (`set_output_lost_handler`).
pub type OutputLostHandler = std::sync::Arc<dyn Fn(OutputLost) + Send + Sync>;

/// Who owns the output when an automatic crossfade reaches its end.
///
/// The fade ramps `outgoing` down and `incoming` up on the shared mixer. A
/// manual `play_local` during that overlap starts on `current_sink()` — the very
/// sink being ramped down — and bumps the generation. A fade that kept going
/// would finish by clearing that sink, so the chosen track's poller would read
/// it empty and emit `player-finished`: the queue skips the track the user
/// picked (reported as "se escucha un poco y pasa a la siguiente", only when the
/// track had the 12-second overlap pending).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FadeOutcome {
    /// Still the track on air: hand the output over as planned.
    HandOver,
    /// Another track owns the sink now: leave the user's choice untouched.
    Abandon,
}

fn fade_outcome(generation: u64, play_gen: u64) -> FadeOutcome {
    if generation == play_gen {
        FadeOutcome::HandOver
    } else {
        FadeOutcome::Abandon
    }
}

/// A failed open replaces the recorded state only when there was no working
/// stream to keep.
///
/// A preference change that asks for a device which then wedges must not
/// silence playback that was fine on the old device — the verifier caught this
/// commit losing the baseline's "keep the old stream" behaviour.
fn replaces_output_on_failure(state: &OutputState, dead: bool) -> bool {
    match state {
        // An `Open` state whose stream already reported a failure is not a
        // stream worth keeping: the review's R3-002 — keeping it left
        // `stream_format()` answering for a corpse and the new reason unrecorded.
        OutputState::Open(_) => dead,
        OutputState::Closed { .. } => true,
    }
}

pub struct Player {
    /// Shared equalizer; sources pick up live changes.
    eq: std::sync::Arc<EqControl>,
    /// The audio device. Behind a lock because a dead device (`ALSA POLLERR`,
    /// PipeWire or the sink changing under us) has to be reopened, and the
    /// stream cannot be replaced in place. `Closed` is a supported state: the
    /// app starts without audio instead of waiting on a wedged driver.
    output: Mutex<OutputState>,
    /// Set by the stream's error callback; `ensure_output_for` clears it by
    /// opening a new stream.
    audio_failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Installed by the command layer: reports a dead output to the UI with the
    /// position the track reached. Behind its own `Arc` because the drain
    /// threads report from off the calling thread.
    output_lost: std::sync::Arc<Mutex<Option<OutputLostHandler>>>,
    /// One report per dead device: claimed by the sink that noticed it, cleared
    /// when `ensure_output_for` opens a fresh output. The recovery is that same
    /// reopen — bounded, and triggered by the next start the window asks for —
    /// so a device that comes back needs no restart.
    output_lost_reported: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Which sink currently holds the audible track.
    using_alt: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Bumped on every new playback; stale drain threads stay silent.
    generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Serializes a generation bump with a fade's final hand-over. Without it
    /// the fade's last ownership check can pass and its `outgoing.clear()` land
    /// after a manual play started on that sink (native review R3-003).
    handover: std::sync::Arc<Mutex<()>>,
    /// Gain factor of the last `apply_replay_gain`, so an abandoned fade can
    /// restore the chosen track's own level instead of leaving it ramped down
    /// (native review R4-002).
    last_gain: std::sync::Arc<Mutex<f32>>,
    pub current: Mutex<Option<Playing>>,
    /// User-set volume (0..1); ReplayGain multiplies on top per track.
    base_volume: Mutex<f32>,
    /// Persisted output preferences. A change is stored here and honoured by
    /// the next playback, so it never cuts the song that is playing.
    audio: Mutex<AudioOutputSettings>,
    /// The open exclusive (bit-perfect) stream, if any (S10). Replaced at track
    /// start only, like the shared output; dropping it closes the `hw:` PCM.
    exclusive: Mutex<Option<exclusive::Session>>,
    /// What the track on air asks of the output (S11): its own channel count,
    /// how those channels reach the device, and the passthrough state of a
    /// coded stream. Display only — the engine never decides anything from it.
    /// Shared with the decode thread, which learns the channel count there.
    track_audio: std::sync::Arc<Mutex<Option<TrackAudio>>>,
    /// AC-3/DTS state of the track on air (S11c). Separate from `track_audio`
    /// because it is decided before the track decodes: a refused bitstream
    /// reports itself and is then decoded to PCM, which is a stereo source.
    passthrough: Mutex<Option<PassthroughInfo>>,
    /// The DJ decks (S1/S4): their own sinks on this stream's mixer, never the
    /// queue's. Empty until a deck loads, and dropped when the DJ surface is
    /// left or the output is reopened.
    decks: deck::Decks,
    /// How the engine gets a stream. Production opens the real device with the
    /// bounded wait ([`open_device_now`]); the tests replace it, which is how a
    /// machine with no audio hardware pins these paths at all.
    opener: Opener,
    /// How long one open may take ([`OPEN_DEADLINE`] in the app, shortened by
    /// the tests so the pin is fast).
    open_deadline: std::time::Duration,
}

/// The per-track answer the status line reports (S11d).
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackAudio {
    /// Channels the file declares (or the decoder reports).
    channels: u16,
    /// What the engine does with them.
    mixing: decode::Mixing,
}

impl TrackAudio {
    fn new(channels: u16, mixing: decode::Mixing) -> Self {
        Self { channels, mixing }
    }
}

/// What the hardware path can do with one file (S11c).
enum ExclusiveGate {
    /// Not a coded stream: the normal bit-perfect PCM path.
    Hardware,
    /// AC-3/DTS and the device advertises IEC 958: send the bitstream.
    Passthrough {
        codec: decode::passthrough::Codec,
        frame: decode::passthrough::Frame,
        target: exclusive::Target,
    },
    /// Coded stream the device cannot pass through: decode it to PCM on the
    /// shared output, with the reason logged.
    Shared(String),
    /// The device could not even be asked.
    Failed(String),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Playing {
    pub song_id: String,
    pub title: String,
    #[serde(default)]
    pub artist: Option<String>,
}

/// Output preferences from `config.json` (S9a: shared device, the file's own
/// rate when the device advertises it; S10: exclusive hardware output).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AudioOutputSettings {
    /// Exact cpal device name; `None` is the system default.
    pub device: Option<String>,
    /// Ask the device for the rate of the file being played.
    pub native_rate: bool,
    /// Open the ALSA `hw:` PCM with the file's own format instead of going
    /// through the shared mixer. While it is on, the volume is pinned at 1.0,
    /// the equalizer is bypassed and crossfades never happen (S10b).
    pub exclusive: bool,
}

impl Default for AudioOutputSettings {
    fn default() -> Self {
        Self {
            device: None,
            native_rate: true,
            exclusive: false,
        }
    }
}

impl AudioOutputSettings {
    /// Read the persisted preferences; a missing or broken config keeps the
    /// defaults (the app must start and play without a server).
    pub fn from_config(config: Option<&ServerConfig>) -> Self {
        match config {
            Some(config) => Self {
                device: Self::clean_device(config.audio_device.clone()),
                native_rate: config.audio_native_rate,
                exclusive: config.audio_exclusive,
            },
            None => Self::default(),
        }
    }

    /// Trimmed device name; blank means "system default" rather than a
    /// device literally named `""`.
    pub fn clean_device(device: Option<String>) -> Option<String> {
        device
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    }
}

/// The open stream told honestly: what it runs at, and the rate it was asked
/// for (the file's, when the device supported it).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StreamFormat {
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub requested_rate: Option<u32>,
    /// True only while a hardware (`hw:`) stream is open: the samples go to the
    /// device with no conversion in our path (S10d).
    pub exclusive: bool,
    /// The depth the file declares, for exclusive streams. `None` in shared
    /// mode, where cpal and the system decide and a depth would be a guess.
    pub bit_depth: Option<u16>,
    /// The ALSA PCM that was actually opened (`hw:CARD=…,DEV=…`); exclusive only.
    pub pcm: Option<String>,
    /// Channels of the track on air, as the file declares them (S11d).
    /// `None` when nothing is loaded or the source has no header (a stream).
    pub source_channels: Option<u16>,
    /// Layout name for those channels (`5.1`, `stereo`, …), for the UI.
    pub source_layout: Option<String>,
    /// What the engine does with them: `direct` or `downmix` (S11a/b).
    pub mixing: Option<decode::Mixing>,
    /// AC-3/DTS passthrough state (S11c); `None` for a PCM track.
    pub passthrough: Option<PassthroughInfo>,
}

/// One output device the preferences page can offer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub sample_rate: u32,
    pub channels: u16,
    /// The `hw:` PCM exclusive mode would open for this device (S10c), so the
    /// preferences page can name the hardware before anything plays.
    pub exclusive_pcm: Option<String>,
}

/// A sample-rate window a device advertises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateRange {
    pub min: u32,
    pub max: u32,
}

impl RateRange {
    pub fn contains(&self, rate: u32) -> bool {
        rate >= self.min && rate <= self.max
    }
}

mod decode;
mod deck;
mod waveform;
mod prefetch;
pub use deck::{DeckStateHandler, DeckStatus};
pub use waveform::{peaks_for, Waveform, DEFAULT_BUCKETS};
use decode::{
    AdaptedSource, Mixing, StereoDownmix, fetch_stream_blocking, mixing_for, open_remote_media,
    prepare_local,
};
use prefetch::Prefetch;
pub use decode::{Mixing as ChannelMixing, is_transcodable, layout_name};

/// One open audio device with the two sinks that hang off it.
struct Output {
    /// The rodio stream, kept alive next to the sinks: dropping it stops the
    /// audio (rodio 0.21 rule 4). `None` only for a sink with no device behind
    /// it, which is how a test drives the playback paths without hardware
    /// ([`Output::detached`]); the app never builds one.
    stream: Option<rodio::OutputStream>,
    /// The mixer those sinks play into: the stream's own, kept beside it so the
    /// decks can join it without borrowing the stream.
    mixer: rodio::mixer::Mixer,
    /// Two sinks so a crossfade can overlap the outgoing and incoming tracks.
    sink: std::sync::Arc<rodio::Sink>,
    alt_sink: std::sync::Arc<rodio::Sink>,
    /// The device that was asked for when this stream was opened (`None` =
    /// system default). Compared against the stored preference to decide
    /// whether the next track needs a reopen.
    requested_device: Option<String>,
    /// What the stream actually is.
    format: StreamFormat,
}

impl Output {
    /// The mixer the queue's sinks and the decks share: the stream's own when
    /// there is a device behind it, the detached one otherwise.
    fn mixer(&self) -> &rodio::mixer::Mixer {
        match &self.stream {
            Some(stream) => stream.mixer(),
            None => &self.mixer,
        }
    }

    /// A stream with no device behind it, for the tests: two sinks on a
    /// detached mixer. Nothing is heard and no clock pulls that mixer, so a test
    /// can pin that playback *starts* without claiming that audio exists.
    #[cfg(test)]
    fn detached() -> Self {
        let (mixer, _output) = rodio::mixer::mixer(2, 48_000);
        let sink = std::sync::Arc::new(rodio::Sink::connect_new(&mixer));
        let alt_sink = std::sync::Arc::new(rodio::Sink::connect_new(&mixer));
        Self {
            stream: None,
            mixer,
            sink,
            alt_sink,
            requested_device: None,
            format: StreamFormat {
                device: "detached".to_string(),
                sample_rate: 48_000,
                channels: 2,
                requested_rate: None,
                exclusive: false,
                bit_depth: None,
                pcm: None,
                source_channels: None,
                source_layout: None,
                mixing: None,
                passthrough: None,
            },
        }
    }
}

/// The shared output: open with its two sinks, or closed with the reason.
///
/// Closed is a supported state, not a failure: a device that never answers is
/// bounded by [`OPEN_DEADLINE`] at startup, the window opens anyway, and every
/// play attempt reports `reason` and retries the open. Without it the boot
/// thread waited on a wedged driver and the window was declared not responding.
enum OutputState {
    /// Boxed so the two states are the same size class: the closed one carries a
    /// message, not a stream.
    Open(Box<Output>),
    Closed { reason: String },
}

impl OutputState {
    /// The open stream, or the reason a playback cannot start.
    fn live(&self) -> Result<&Output, String> {
        match self {
            Self::Open(output) => Ok(output),
            Self::Closed { reason } => Err(reason.clone()),
        }
    }
}

/// What the incoming playback needs from the output device.
enum RateRequest {
    /// Decide from this track's own rate (local file; `None` = unknown).
    Track(Option<u32>),
    /// Keep the open stream's rate: both sinks of a crossfade share one
    /// stream, so reopening for a rate would kill the outgoing track.
    Keep,
}

/// Output devices cpal knows about, without opening any stream.
///
/// A device without a default config cannot be opened, so it is left out of
/// the list instead of failing later at playback.
pub fn list_output_devices() -> Result<Vec<AudioDeviceInfo>, String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let host = rodio::cpal::default_host();
    let default_name = host.default_output_device().and_then(|d| d.name().ok());
    let devices = host
        .output_devices()
        .map_err(|e| format!("listing audio devices: {e}"))?;
    // cpal names the shared device; the hardware PCM ours is the one ALSA's
    // own card list resolves it to.
    let topology = exclusive::Topology::read();
    let mut list: Vec<AudioDeviceInfo> = Vec::new();
    for device in devices {
        let Ok(name) = device.name() else {
            continue;
        };
        if list.iter().any(|known| known.name == name) {
            continue;
        }
        let Ok(config) = device.default_output_config() else {
            continue;
        };
        let exclusive_pcm = topology
            .target(Some(&name))
            .map(|target| target.pcm);
        list.push(AudioDeviceInfo {
            is_default: default_name.as_deref() == Some(name.as_str()),
            name,
            sample_rate: config.sample_rate().0,
            channels: config.channels(),
            exclusive_pcm,
        });
    }
    Ok(list)
}

fn no_output_device() -> String {
    "audio output unavailable: no output device".to_string()
}

/// Exact-name lookup: the preferences store the name cpal reported, and
/// guessing by index would silently pick another card after a replug.
fn named_output_device(host: &rodio::cpal::Host, wanted: &str) -> Option<rodio::cpal::Device> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    host.output_devices()
        .ok()?
        .find(|device| device.name().ok().as_deref() == Some(wanted))
}

fn supported_rates(device: &rodio::cpal::Device) -> Vec<RateRange> {
    use rodio::cpal::traits::DeviceTrait;
    match device.supported_output_configs() {
        Ok(configs) => configs
            .map(|config| RateRange {
                min: config.min_sample_rate().0,
                max: config.max_sample_rate().0,
            })
            .collect(),
        Err(error) => {
            eprintln!("[player] cannot query sample rates: {error}");
            Vec::new()
        }
    }
}

/// Rate windows of the device the next stream would open (stored device, else
/// the system default). Empty when no device is available.
fn rate_ranges_for(device: Option<&str>) -> Vec<RateRange> {
    use rodio::cpal::traits::HostTrait;
    let host = rodio::cpal::default_host();
    let target = match AudioOutputSettings::clean_device(device.map(str::to_owned)) {
        Some(name) => named_output_device(&host, &name).or_else(|| host.default_output_device()),
        None => host.default_output_device(),
    };
    target.map(|device| supported_rates(&device)).unwrap_or_default()
}

/// Sample rate of a local file, read from its header (no playback).
fn file_sample_rate(path: &str) -> Option<u32> {
    use rodio::Source;
    decode::open_symphonia(std::path::Path::new(path))
        .ok()
        .map(|source| source.sample_rate())
}

/// The stderr key of the shared output's failure. The key names the **site**,
/// not the device: a runtime device name cannot be a `&'static str` without
/// leaking, and the UI already carries the device identity through
/// `note_audio_failure`. A future second output (the crossfade deck) passes
/// its own key, so its first failure is not swallowed by this one's.
const SHARED_OUTPUT_FAILED: &str = "player.shared-output-failed";

/// Note a dead output device, once.
///
/// CPAL calls the error callback **once per failed poll**, so a device that
/// stays broken turns it into a tight loop: 4 million lines and 350 MB of
/// `stderr` in ninety seconds, which starves the process until it aborts.
/// The first failure is the one worth telling: it flips the flag the engine
/// reports to the UI, and everything after it is the same error again.
///
/// Two bounds, two jobs: this flag is per stream (reset when the output is
/// reopened) and is what the UI hears; `eprintln_once!` is per process and is
/// what the terminal hears, so no amount of reopening brings the flood back.
fn note_audio_failure(failed: &std::sync::atomic::AtomicBool) -> bool {
    !failed.swap(true, std::sync::atomic::Ordering::SeqCst)
}

/// `failure_key` is the stderr bound of the stream being opened
/// (`eprintln_once!`); passing it in is what lets a second output report its
/// own failure instead of sharing the first one's silence.
fn audio_failure_callback(
    failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    failure_key: &'static str,
) -> impl FnMut(rodio::cpal::StreamError) + Send + 'static {
    move |error| {
        if note_audio_failure(&failed) {
            crate::eprintln_once!(failure_key, "audio output failed: {error}");
        }
    }
}

/// The stderr key of the seek a coded bitstream cannot honour. The key names
/// the **site**, like [`SHARED_OUTPUT_FAILED`]: the position the user asked for
/// changes per attempt and could never be a `&'static str`.
const PASSTHROUGH_SEEK_IGNORED: &str = "player.passthrough-seek-ignored";

/// Whether a pending seek is worth a line.
///
/// The passthrough writer asks `Control::take_seek` once per period, and a
/// seek it cannot honour (a coded bitstream is repositioned by the receiver
/// locking onto the next burst) is asked again by whoever is dragging the seek
/// bar. The first refusal names the rule; the rest are the same sentence with a
/// different number in it. Same bound as [`note_audio_failure`], same registry.
fn note_ignored_seek(pending: Option<u64>) -> bool {
    pending.is_some() && crate::diagnostics::log_once(PASSTHROUGH_SEEK_IGNORED)
}

/// How long one open of the output device may take.
///
/// `OutputStreamBuilder::open_default_stream()` is a synchronous driver call.
/// An ALSA device left wedged by a `POLLERR` never answers it, and the caller is
/// `Player::with_config` inside Tauri's `setup` — the thread the window waits
/// on before it is interactive. Two seconds is room enough for a slow but
/// healthy card and short enough that a broken one costs a hitch, not a freeze.
const OPEN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(2);

/// What one bounded open decided.
#[derive(Debug)]
enum OpenOutcome<T> {
    /// The device answered, within the deadline.
    Ready(T),
    /// The device did not answer before the deadline: it is wedged or busy, and
    /// waiting longer is what froze the window.
    TimedOut,
    /// The device answered with a failure, already worded for the window.
    Failed(String),
}

/// Run `open` on a worker thread and take its answer within `deadline`.
///
/// The worker is left running when the deadline fires: a driver parked in
/// `poll()` cannot be interrupted, and waiting for it is exactly the bug this
/// exists to stop. Whatever it finally returns is dropped on that thread, so a
/// stream it opens after the deadline is closed again without ever playing.
fn open_with_deadline<T, F>(deadline: std::time::Duration, open: F) -> OpenOutcome<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let (answer, answer_here) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // A failed send means the deadline already answered: nobody reads this,
        // and the value (a stream, when it is one) is dropped right here.
        let _ = answer.send(open());
    });
    match answer_here.recv_timeout(deadline) {
        Ok(Ok(value)) => OpenOutcome::Ready(value),
        Ok(Err(reason)) => OpenOutcome::Failed(reason),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => OpenOutcome::TimedOut,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => OpenOutcome::Failed(
            "audio output unavailable: the opener did not answer".to_string(),
        ),
    }
}

/// How the engine obtains a stream: `(device, rate, failed flag) -> outcome`.
///
/// Production is [`open_device_now`]; the tests replace it to decide what "open"
/// answers without hardware, which is what pins the device-less paths. The flag
/// is the one the stream's own error callback sets, so a stream that dies later
/// reaches the same `audio_failed` the engine polls.
type Opener = std::sync::Arc<
    dyn Fn(
            Option<String>,
            Option<u32>,
            std::sync::Arc<std::sync::atomic::AtomicBool>,
        ) -> Result<Output, String>
        + Send
        + Sync,
>;

/// The opener the app runs: the real device with the buffering the engine needs
/// and the error callback that reports a dead stream once. The deadline is the
/// engine's job (`open_bounded`), not this one's: an opener that hangs is exactly
/// what the bound exists for, so the waiting is never inside it.
fn open_device_now(
    device: Option<String>,
    rate: Option<u32>,
    failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<Output, String> {
    open_output_with(failed, device.as_deref(), rate, SHARED_OUTPUT_FAILED)
}

fn default_opener() -> Opener {
    std::sync::Arc::new(open_device_now)
}

/// Open the device through the seam, bounded by `deadline`.
///
/// The opener runs on a worker thread, so a driver that never answers costs the
/// deadline and nothing more. The failure is reported once to the terminal
/// (`eprintln_once!`, one key per outcome) and its wording is what the window
/// shows: the caller returns it untouched.
fn open_bounded(
    opener: &Opener,
    deadline: std::time::Duration,
    failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    device: Option<&str>,
    rate: Option<u32>,
) -> Result<Output, String> {
    let opener = std::sync::Arc::clone(opener);
    let wanted = device.map(str::to_owned);
    match open_with_deadline(deadline, move || opener(wanted, rate, failed)) {
        OpenOutcome::Ready(output) => Ok(output),
        OpenOutcome::Failed(reason) => {
            crate::eprintln_once!(OUTPUT_OPEN_FAILED, "[player] {reason}");
            Err(reason)
        }
        OpenOutcome::TimedOut => {
            let reason = output_open_timed_out(deadline);
            crate::eprintln_once!(OUTPUT_OPEN_TIMED_OUT, "[player] {reason}");
            Err(reason)
        }
    }
}

/// The stderr keys of an open that produced no stream. One per outcome because
/// they say different things; both are spent once per process
/// (`eprintln_once!`), so a device that keeps failing cannot flood the terminal
/// — the same bound the stream's own error callback uses.
const OUTPUT_OPEN_FAILED: &str = "player.output-open-failed";
const OUTPUT_OPEN_TIMED_OUT: &str = "player.output-open-timed-out";

/// What the window reads when the device never answered. Actionable on purpose:
/// the retry (a new play, or the reopen command) and the way out (another
/// device) are both named.
fn output_open_timed_out(deadline: std::time::Duration) -> String {
    format!(
        "audio output unavailable: the device did not answer within {} s — the driver is wedged or another application holds it; retry, or pick another device in the audio preferences",
        deadline.as_secs_f32()
    )
}

/// Open an output device with the buffering this app needs.
///
/// rodio 0.21: the builder hands out the stream handle directly and sinks
/// connect to its mixer. The output asks for a 2048-sample buffer (~43 ms at
/// 48 kHz) instead of whatever the backend hands out: rodio decodes on the
/// audio callback, so a slow disk read empties the default buffer and ALSA
/// logs `underrun occurred` in bursts.
///
/// `device` is an exact cpal name (`None` = system default). A device that
/// disappeared (USB unplugged, PipeWire renamed it) falls back to the system
/// default instead of leaving the app silent (S9d).
///
/// `rate` is requested only when the device advertises it; an unsupported rate
/// would fail or be converted anyway. `None` opens the device's own default
/// configuration and the system does the conversion.
///
/// The error callback records a dead device: ALSA reports `POLLERR` when the
/// sink or PipeWire changes, and the app must reopen instead of playing into a
/// dead stream. `failure_key` is that callback's `stderr` bound.
fn open_output_with(
    failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    device: Option<&str>,
    rate: Option<u32>,
    failure_key: &'static str,
) -> Result<Output, String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let host = rodio::cpal::default_host();
    let wanted = AudioOutputSettings::clean_device(device.map(str::to_owned));
    let (device, requested_device) = match wanted {
        Some(wanted) => match named_output_device(&host, &wanted) {
            Some(found) => (found, Some(wanted)),
            None => {
                eprintln!(
                    "[player] audio device \"{wanted}\" is not available; using the system default"
                );
                (
                    host.default_output_device().ok_or_else(no_output_device)?,
                    None,
                )
            }
        },
        None => (
            host.default_output_device().ok_or_else(no_output_device)?,
            None,
        ),
    };
    let device_name = device.name().unwrap_or_else(|_| "default".to_owned());
    let advertised = supported_rates(&device);
    let mut requested_rate = rate.filter(|rate| advertised.iter().any(|r| r.contains(*rate)));

    let open = |rate: Option<u32>| {
        let builder = rodio::OutputStreamBuilder::from_device(device.clone())?;
        let builder = match rate {
            Some(rate) => builder.with_sample_rate(rate),
            None => builder,
        };
        builder
            .with_buffer_size(rodio::cpal::BufferSize::Fixed(2048))
            .with_error_callback(audio_failure_callback(
                std::sync::Arc::clone(&failed),
                failure_key,
            ))
            .open_stream()
    };

    let stream = match open(requested_rate) {
        Ok(stream) => stream,
        Err(error) => {
            // The rate or the fixed buffer was rejected: retry with the
            // device's own default config, then with the stock default stream
            // (which may land on another device).
            requested_rate = None;
            open(None)
                .or_else(|_| rodio::OutputStreamBuilder::open_default_stream())
                .map_err(|_| format!("audio output unavailable: {error}"))?
        }
    };
    let config = *stream.config();
    let mixer = stream.mixer().clone();
    let format = StreamFormat {
        device: device_name,
        sample_rate: config.sample_rate(),
        channels: config.channel_count(),
        requested_rate,
        // Shared output cannot prove a depth or a lack of conversion: cpal and
        // the system decide, so the status says so instead of guessing.
        exclusive: false,
        bit_depth: None,
        pcm: None,
        // The device's channels are known; the track's are added by
        // `stream_format` once something is decoded.
        source_channels: None,
        source_layout: None,
        mixing: None,
        passthrough: None,
    };
    eprintln!(
        "[player] audio output: {} · {} Hz · {} ch{}",
        format.device,
        format.sample_rate,
        format.channels,
        format
            .requested_rate
            .map(|rate| format!(" (asked {rate} Hz)"))
            .unwrap_or_default()
    );
    let sink = std::sync::Arc::new(rodio::Sink::connect_new(&mixer));
    let alt_sink = std::sync::Arc::new(rodio::Sink::connect_new(&mixer));
    Ok(Output {
        stream: Some(stream),
        mixer,
        sink,
        alt_sink,
        requested_device,
        format,
    })
}

impl Player {
    /// Open the engine with the app defaults (tests, diagnostics).
    pub fn with_defaults() -> Self {
        Self::with_config(None)
    }

    /// Open the engine with the persisted output preferences. The device is
    /// honoured at startup; the per-track rate is decided when a track starts
    /// (nothing is playing yet to interrupt).
    ///
    /// The first open is bounded and never fatal: a device that does not answer
    /// within [`OPEN_DEADLINE`] leaves the app running with no stream, and
    /// playback says why instead of the boot hanging on it.
    pub fn with_config(config: Option<&ServerConfig>) -> Self {
        let audio = AudioOutputSettings::from_config(config);
        Self::with_opener(audio, default_opener(), OPEN_DEADLINE)
    }

    /// The engine with the app defaults, in the shape callers already had.
    ///
    /// `Result` is kept for those callers only: starting without audio is a
    /// supported state now, so nothing here fails. Waiting on the device is what
    /// froze the window, and [`Player::with_defaults`] is that engine without the
    /// wrapper.
    pub fn try_new() -> Result<Self, String> {
        Ok(Self::with_defaults())
    }

    /// Same, with the persisted output preferences.
    pub fn try_new_with(config: Option<&ServerConfig>) -> Result<Self, String> {
        Ok(Self::with_config(config))
    }

    /// The one constructor: the opener and the deadline are injected, so a test
    /// can answer an open without a device and pin the deadline itself.
    ///
    /// The first open is bounded here, and it is the only thing that happens
    /// synchronously: a device that does not answer within `deadline` is not a
    /// failure to start, it is an engine with no stream (see [`OutputState`]).
    fn with_opener(
        audio: AudioOutputSettings,
        opener: Opener,
        deadline: std::time::Duration,
    ) -> Self {
        let audio_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        // The decks mix into this same stream, so its health is theirs: their
        // poll watches the flag the error callback sets instead of ticking over
        // a frozen position with nothing to report.
        let decks = deck::Decks::default();
        decks.watch_output(std::sync::Arc::clone(&audio_failed));
        let output = match open_bounded(
            &opener,
            deadline,
            std::sync::Arc::clone(&audio_failed),
            audio.device.as_deref(),
            None,
        ) {
            Ok(output) => OutputState::Open(Box::new(output)),
            Err(reason) => OutputState::Closed { reason },
        };
        Self {
            eq: std::sync::Arc::new(EqControl::default()),
            output: Mutex::new(output),
            audio_failed,
            output_lost: std::sync::Arc::new(Mutex::new(None)),
            output_lost_reported: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            using_alt: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            handover: std::sync::Arc::new(Mutex::new(())),
            last_gain: std::sync::Arc::new(Mutex::new(1.0)),
            current: Mutex::new(None),
            base_volume: Mutex::new(1.0),
            audio: Mutex::new(audio),
            // The hardware stream is opened by the first track that needs it:
            // at startup there is no file, hence no format to ask for.
            exclusive: Mutex::new(None),
            track_audio: std::sync::Arc::new(Mutex::new(None)),
            passthrough: Mutex::new(None),
            decks,
            opener,
            open_deadline: deadline,
        }
    }

    /// One bounded open of the device this engine's preferences ask for,
    /// reported once to the terminal.
    fn open_device(&self, device: Option<&str>, rate: Option<u32>) -> Result<Output, String> {
        open_bounded(
            &self.opener,
            self.open_deadline,
            std::sync::Arc::clone(&self.audio_failed),
            device,
            rate,
        )
    }

    /// (Re)open the shared output on demand, and report what is open.
    ///
    /// This is the retry the window offers when the app started without audio,
    /// and the same path every playback start takes when it finds no stream: the
    /// device coming back is enough, no restart. Idempotent — a stream that still
    /// matches the preferences is kept and nothing is reopened.
    pub fn reopen_output(&self) -> Result<StreamFormat, String> {
        self.ensure_output_for(RateRequest::Keep)?;
        self.stream_format()
            .ok_or_else(|| "audio output unavailable: no stream is open".to_string())
    }

    /// Persisted output preferences.
    pub fn audio_output(&self) -> AudioOutputSettings {
        self.audio
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Store the preferences; the next playback applies them (never mid-song).
    ///
    /// Enabling exclusive mode pins the volume at 1.0 here, in the engine: no
    /// view can un-pin it and no play path can scale the samples (S10b).
    /// Disabling it gives the hardware PCM back as soon as nothing is playing,
    /// so the song on air is never cut by a preferences change.
    pub fn set_audio_output(&self, settings: AudioOutputSettings) {
        *self
            .audio
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings.clone();
        if settings.exclusive {
            self.pin_volume();
            // The hardware path bypasses the mixer, so a deck left attached
            // would play into a stream nobody hears: drop it here instead of
            // leaving silence on the platters (S10b).
            self.decks.leave();
        }
        let idle = self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_none();
        if !settings.exclusive && idle {
            self.close_exclusive();
        }
    }

    /// Exclusive mode has no software volume stage: 1.0 is the only value, and
    /// the DAC/device volume is the only knob (S10b).
    fn pin_volume(&self) {
        *self
            .base_volume
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = 1.0;
        let output = self.output();
        if let OutputState::Open(output) = &*output {
            output.sink.set_volume(1.0);
            output.alt_sink.set_volume(1.0);
        }
    }

    /// Drop the hardware stream (if any): the writer stops, the PCM closes and
    /// the device goes back to the system.
    fn close_exclusive(&self) {
        let session = self
            .exclusive
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        drop(session);
    }

    /// Controls of the hardware stream, while it is still running.
    fn exclusive_control(&self) -> Option<std::sync::Arc<exclusive::Control>> {
        let sessions = self
            .exclusive
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sessions
            .as_ref()
            .filter(|session| !session.control.is_finished())
            .map(|session| std::sync::Arc::clone(&session.control))
    }

    /// The stream that is actually open: the hardware one while it runs,
    /// otherwise the shared one (S10d), plus what the track on air asks of it
    /// (S11d). `None` while no stream is open at all — the app started without
    /// audio: there is no rate or channel count to describe, and the preferences
    /// page hides the status line instead of being shown zeros.
    pub fn stream_format(&self) -> Option<StreamFormat> {
        let hardware = {
            let sessions = self
                .exclusive
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            sessions
                .as_ref()
                .filter(|session| !session.control.is_finished())
                .map(|session| session.format.clone())
        };
        let mut format = match hardware {
            Some(format) => format,
            None => self.output().live().ok()?.format.clone(),
        };
        if let Some(track) = self
            .track_audio
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            format.source_channels = Some(track.channels);
            format.source_layout = Some(decode::layout_name(track.channels).to_string());
            format.mixing = Some(track.mixing);
        }
        format.passthrough = self
            .passthrough
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        Some(format)
    }

    /// Record the AC-3/DTS state of the track on air (S11c).
    fn set_passthrough(&self, state: Option<PassthroughInfo>) {
        *self
            .passthrough
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = state;
    }

    /// Store what a freshly decoded track asks of the output (S11d). The
    /// generation check keeps a replaced track from overwriting the newer one.
    fn record_track_audio(
        track_audio: &Mutex<Option<TrackAudio>>,
        generation: &std::sync::atomic::AtomicU64,
        play_gen: u64,
        track: TrackAudio,
    ) {
        if generation.load(std::sync::atomic::Ordering::SeqCst) != play_gen {
            return;
        }
        *track_audio
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(track);
    }

    /// Same, from the calling thread (the exclusive path knows the file's
    /// header before it starts).
    fn set_track_audio(&self, track: Option<TrackAudio>) {
        *self
            .track_audio
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = track;
    }

    /// Replace the current song: fetch, decode and append off-thread. When the
    /// source finishes (or it was cleared) `on_end` informs the caller, which
    /// decides whether to advance the queue. On failure `on_error` carries a
    /// human-readable message fur the UI.
    /// True once the output device reported an error: playback cannot continue
    /// until the device is reopened, which the next start does on its own
    /// ([`Player::reopen_output`] is the same path on demand).
    pub fn audio_failed(&self) -> bool {
        self.audio_failed.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Install the reporter for a lost output device.
    ///
    /// The engine detects the failure and knows the position, but reaching the
    /// window needs an app handle, which lives in the command layer. Installing
    /// it again only replaces the emitter (same app, same event).
    pub fn set_output_lost_handler(&self, handler: OutputLostHandler) {
        *self
            .output_lost
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handler);
    }

    /// Notice a dead output from a sink loop and report it once.
    ///
    /// A dead stream never drains, so the poll that advances the position is
    /// also the detector. Returns true when this playback is over: either the
    /// report was claimed here, or another sink already claimed it for this
    /// same failure.
    fn report_output_loss(
        failed: &std::sync::atomic::AtomicBool,
        reported: &std::sync::atomic::AtomicBool,
        handler: &Mutex<Option<OutputLostHandler>>,
        still_current: bool,
        track_id: &str,
        last_pos_ms: u64,
    ) -> bool {
        if !failed.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        // Claimed before reporting: two sinks share one stream during a
        // crossfade, and a burst of errors must not relaunch the track twice.
        // A replaced sink does not claim, so the track that is still on air
        // reports on its own behalf.
        let already_reported =
            still_current && reported.swap(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(position_ms) =
            output_loss_report(true, already_reported, still_current, last_pos_ms)
        {
            eprintln!("[player] audio output lost at {position_ms} ms");
            let lost = OutputLost {
                song_id: track_id.to_owned(),
                position_ms,
            };
            let handler = handler
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some(handler) = handler {
                handler(lost);
            }
        }
        true
    }

    /// Shared EQ handle (the UI mutates it; playing sources pick it up).
    pub fn eq(&self) -> std::sync::Arc<EqControl> {
        std::sync::Arc::clone(&self.eq)
    }

    /// Persist/apply EQ settings. While exclusive mode is on the filter is not
    /// in the playback chain at all (S10b), so the settings are stored but not
    /// heard until shared mode is back.
    pub fn set_eq(&self, settings: EqSettings) {
        self.eq.set(settings);
    }

    pub fn eq_settings(&self) -> EqSettings {
        self.eq.settings()
    }

    /// The output state. A poisoned lock still holds a usable stream, so it is
    /// recovered instead of panicking the audio thread.
    fn output(&self) -> std::sync::MutexGuard<'_, OutputState> {
        self.output.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// What a start needs from the stream: the sink it plays into and the
    /// channel count the mixer will take (S11a). `Err` carries the reason the
    /// window reads when the app is running without audio — the caller reports
    /// it instead of appending into a device that is not there.
    fn start_sink(&self) -> Result<(std::sync::Arc<rodio::Sink>, u16), String> {
        let state = self.output();
        let open = state.live()?;
        let sink = if self.using_alt.load(std::sync::atomic::Ordering::SeqCst) {
            std::sync::Arc::clone(&open.alt_sink)
        } else {
            std::sync::Arc::clone(&open.sink)
        };
        Ok((sink, open.format.channels))
    }

    /// Sink that currently carries the audible track.
    fn current_sink(&self) -> Result<std::sync::Arc<rodio::Sink>, String> {
        self.start_sink().map(|(sink, _channels)| sink)
    }

    /// What a crossfade needs: the two sinks it ramps and the channel count of
    /// the stream they share.
    fn fade_sinks(
        &self,
    ) -> Result<(std::sync::Arc<rodio::Sink>, std::sync::Arc<rodio::Sink>, u16), String> {
        let state = self.output();
        let open = state.live()?;
        let (outgoing, incoming) = if self.using_alt.load(std::sync::atomic::Ordering::SeqCst) {
            (
                std::sync::Arc::clone(&open.alt_sink),
                std::sync::Arc::clone(&open.sink),
            )
        } else {
            (
                std::sync::Arc::clone(&open.sink),
                std::sync::Arc::clone(&open.alt_sink),
            )
        };
        Ok((outgoing, incoming, open.format.channels))
    }

    /// Reopen the device when the stream is dead, or when it no longer matches
    /// the stored preferences (device or the rate this track asks for).
    ///
    /// Runs at the start of every playback, which is what makes a device change
    /// from the preferences page apply from the next track on: the song that is
    /// playing is never cut.
    ///
    /// ALSA answers `POLLERR` when PipeWire restarts or the default sink
    /// changes; from that moment the old stream is dead and every append goes
    /// nowhere. Reopening is the only recovery, and the volume is re-applied
    /// because the new sinks start at 1.0.
    fn ensure_output_for(&self, request: RateRequest) -> Result<(), String> {
        let settings = self.audio_output();
        let desired_rate = match request {
            RateRequest::Keep => None,
            RateRequest::Track(file_rate) => decide_native_rate(
                &rate_ranges_for(settings.device.as_deref()),
                file_rate,
                settings.native_rate,
            ),
        };
        let mut state = self.output();
        let dead = self.audio_failed.load(std::sync::atomic::Ordering::SeqCst);
        let unchanged = !dead
            && match &*state {
                OutputState::Open(output) => {
                    output.requested_device == settings.device
                        && match request {
                            RateRequest::Keep => true,
                            RateRequest::Track(_) => {
                                output.format.requested_rate == desired_rate
                            }
                        }
                }
                // Nothing is open: every playback start is a fresh, bounded try.
                OutputState::Closed { .. } => false,
            };
        if unchanged {
            return Ok(());
        }
        let fresh = match self.open_device(settings.device.as_deref(), desired_rate) {
            Ok(fresh) => fresh,
            Err(reason) => {
                // A failed reopen must not kill a stream that still works: a
                // preference change that asks for a device which then wedges
                // used to keep playing on the old one, and the verifier caught
                // this commit losing that. Only a state that was already dead
                // becomes the recorded reason.
                let dead = self.audio_failed.load(std::sync::atomic::Ordering::SeqCst);
                if replaces_output_on_failure(&state, dead) {
                    *state = OutputState::Closed {
                        reason: reason.clone(),
                    };
                }
                return Err(reason);
            }
        };
        let volume = *self
            .base_volume
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        fresh.sink.set_volume(volume);
        fresh.alt_sink.set_volume(volume);
        // Everything queued on the old sinks belongs to a dead device.
        self.next_generation();
        self.using_alt
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.audio_failed
            .store(false, std::sync::atomic::Ordering::SeqCst);
        // The fresh stream runs: the next death is a new report.
        self.output_lost_reported
            .store(false, std::sync::atomic::Ordering::SeqCst);
        *state = OutputState::Open(Box::new(fresh));
        // The deck sinks belonged to the mixer that just went away.
        drop(state);
        self.decks.leave();
        eprintln!("[player] audio output reopened");
        Ok(())
    }

    fn next_generation(&self) -> u64 {
        // Holding the hand-over lock here is what makes "check ownership, then
        // clear" safe on the fade side: either the bump wins (the fade sees a
        // stale generation and lets go) or the fade finished first and the new
        // track starts on an already-cleared sink.
        let _handover = self
            .handover
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    pub fn play<X, E, T>(&self, url: String, meta: Playing, on_finish: X, on_error: E, on_tick: T)
    where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        self.play_impl(url, None, meta, 0, 0, on_finish, on_error, on_tick);
    }

    /// Play a URL, optionally starting `start_ms` into the media (podcast resume).
    pub fn play_with_start<X, E, T>(
        &self,
        url: String,
        meta: Playing,
        start_ms: u64,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        self.play_impl(url, None, meta, start_ms, 0, on_finish, on_error, on_tick);
    }

    /// Server playback: when the transcoded stream fails (a server reset or a
    /// transcoder hiccup for one track), retry the same song as raw media.
    pub fn play_with_fallback<X, E, T>(
        &self,
        url: String,
        fallback: String,
        meta: Playing,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        self.play_impl(url, Some(fallback), meta, 0, 0, on_finish, on_error, on_tick);
    }

    /// Server playback that starts at `offset_ms` (Subsonic `timeOffset`): the
    /// reported position is already absolute.
    #[allow(clippy::too_many_arguments)]
    pub fn play_with_offset<X, E, T>(
        &self,
        url: String,
        fallback: Option<String>,
        meta: Playing,
        offset_ms: u64,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        self.play_impl(
            url,
            fallback,
            meta,
            0,
            offset_ms,
            on_finish,
            on_error,
            on_tick,
        );
    }

    #[allow(clippy::too_many_arguments)] // url + fallback + meta + 2 positions + 3 callbacks
    fn play_impl<X, E, T>(
        &self,
        url: String,
        fallback: Option<String>,
        meta: Playing,
        start_ms: u64,
        position_offset_ms: u64,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        self.set_passthrough(None);
        self.set_track_audio(None);
        // A dead device is reopened here, before anything is queued into it.
        // A streamed track's own rate is unknown until it is decoded, so the
        // device keeps its default configuration and the system converts.
        // A streamed track cannot be bit-perfect (the server transcodes), so it
        // always takes the shared path — and the hardware stream a previous
        // local track left behind has to go first.
        self.close_exclusive();
        if let Err(error) = self.ensure_output_for(RateRequest::Track(None)) {
            on_error(error);
            return;
        }
        // No stream after all (the app is running without audio): report it
        // before anything is marked as playing.
        let (sink, output_channels) = match self.start_sink() {
            Ok(start) => start,
            Err(reason) => {
                on_error(reason);
                return;
            }
        };
        // Bump first: clearing the sink wakes the outgoing thread, which must
        // already see itself as stale (otherwise it emits a spurious finish).
        let play_gen = self.next_generation();
        self.reset_sink();
        // A streamed track applies no ReplayGain here: the abandon path must not
        // resurrect the previous file's factor (native review R4-002).
        *self
            .last_gain
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = 1.0;
        let track_id = meta.song_id.clone();
        *self.current.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(meta);
        let generation = std::sync::Arc::clone(&self.generation);
        let eq = std::sync::Arc::clone(&self.eq);
        // S10b: exclusive mode bypasses the equalizer. The branch is here, so
        // the filter is never even built — not a hidden unity gain.
        let apply_eq = !self.audio_output().exclusive;
        // S11a: a streamed file's channel count is only known once decoded, so
        // the fold-down decision is made here, before the sink can truncate.
        let track_audio = std::sync::Arc::clone(&self.track_audio);
        let generation_for_track = std::sync::Arc::clone(&self.generation);
        let audio_failed = std::sync::Arc::clone(&self.audio_failed);
        let output_lost = std::sync::Arc::clone(&self.output_lost);
        let output_lost_reported = std::sync::Arc::clone(&self.output_lost_reported);
        std::thread::spawn(move || {
            let result = open_remote_media(&url, fallback.as_deref());
            match result {
                Ok((source, temporary)) => {
                    let source_channels = source.channels();
                    let mixing = mixing_for(source_channels, output_channels);
                    if mixing == Mixing::Downmix {
                        eprintln!(
                            "[player] downmix: {source_channels} ch ({}) -> {output_channels} ch stereo",
                            decode::layout_name(source_channels)
                        );
                    }
                    Self::record_track_audio(
                        &track_audio,
                        &generation_for_track,
                        play_gen,
                        TrackAudio::new(source_channels, mixing),
                    );
                    let source = Prefetch::new(AdaptedSource::new(source, mixing));
                    if apply_eq {
                        sink.append(EqSource::new(source, std::sync::Arc::clone(&eq)));
                    } else {
                        sink.append(source);
                    }
                    if start_ms > 0 {
                        // The source is buffered and seekable; give the sink a
                        // beat to register its length, then resume in place.
                        std::thread::sleep(std::time::Duration::from_millis(60));
                        if let Err(e) = sink
                            .try_seek(std::time::Duration::from_millis(start_ms))
                        {
                            eprintln!("[player] resume seek failed: {e}");
                        }
                    }
                    // Poll until the sink drains: the song ended or was
                    // replaced. A dead device never drains (its callback stops),
                    // so this same poll notices that the output is gone.
                    let mut lost = false;
                    while Self::keep_polling(
                        generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen,
                        sink.empty(),
                    ) {
                        let pos_ms = position_offset_ms + sink.get_pos().as_millis() as u64;
                        on_tick(pos_ms);
                        if Self::report_output_loss(
                            &audio_failed,
                            &output_lost_reported,
                            &output_lost,
                            generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen,
                            &track_id,
                            pos_ms,
                        ) {
                            lost = true;
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                    if let Some(tmp) = temporary {
                        // The HLS fallback's temporary WAV: removed as soon as
                        // the track ends, is replaced or the output dies.
                        std::fs::remove_file(&tmp).ok();
                    }
                    // A crossfade replaced us: the new track owns the queue.
                    if !lost && generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen {
                        on_finish();
                    }
                }
                Err(e) => on_error(e),
            }
        });
    }

    /// Crossfade into a server track: decode `url` on the idle sink and ramp
    /// both sinks over `seconds`. The incoming track then owns the queue.
    #[allow(clippy::too_many_arguments)]
    pub fn crossfade_to_url<X, E, T>(
        &self,
        url: String,
        fallback: Option<String>,
        meta: Playing,
        seconds: f32,
        outgoing_id: Option<String>,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        if self.audio_output().exclusive {
            // S10b: a crossfade is a software volume ramp across two streams —
            // neither exists in exclusive mode, so this becomes a plain start.
            self.play_impl(url, fallback, meta, 0, 0, on_finish, on_error, on_tick);
            return;
        }
        self.crossfade_spawn(
            move || {
                let bytes = fetch_stream_blocking(&url).or_else(|primary| match &fallback {
                    Some(fallback_url) => fetch_stream_blocking(fallback_url)
                        .map_err(|e| format!("{primary}; raw fallback: {e}")),
                    None => Err(primary),
                })?;
                let len = bytes.get_ref().len() as u64;
                let decoder = rodio::Decoder::builder()
                    .with_data(bytes)
                    .with_seekable(true)
                    .with_byte_len(len)
                    .with_gapless(true)
                    .build()
                    .map_err(|e| format!("decode failed: {e}"))?;
                Ok((decoder, None))
            },
            None,
            meta,
            seconds,
            outgoing_id,
            on_finish,
            on_error,
            on_tick,
        );
    }

    /// Crossfade into a local file, keeping that track's ReplayGain.
    #[allow(clippy::too_many_arguments)]
    pub fn crossfade_to_local<X, E, T>(
        &self,
        path: String,
        meta: Playing,
        replay_gain_db: Option<f32>,
        seconds: f32,
        outgoing_id: Option<String>,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        if self.audio_output().exclusive {
            // S10b: no overlap and no volume ramp in exclusive mode; start the
            // track the same way a normal play would.
            self.play_local(path, meta, replay_gain_db, on_finish, on_error, on_tick);
            return;
        }
        self.crossfade_spawn(
            move || prepare_local(&path),
            replay_gain_db,
            meta,
            seconds,
            outgoing_id,
            on_finish,
            on_error,
            on_tick,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn crossfade_spawn<S, F, X, E, T>(
        &self,
        prepare: F,
        replay_gain_db: Option<f32>,
        meta: Playing,
        seconds: f32,
        outgoing_id: Option<String>,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        S: rodio::Source + Send + 'static,
        F: FnOnce() -> Result<(S, Option<std::path::PathBuf>), String> + Send + 'static,
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        self.set_track_audio(None);
        // A crossfade onto a dead device would be inaudible: reopen first.
        // The rate stays as it is: both sinks share this one stream, so a
        // reopen for a rate would cut the outgoing track.
        self.close_exclusive();
        if let Err(error) = self.ensure_output_for(RateRequest::Keep) {
            on_error(error);
            return;
        }
        // The ramp needs both sinks of the stream that is open now; without one
        // the fade is refused like any other start.
        let (outgoing, incoming, output_channels) = match self.fade_sinks() {
            Ok(plan) => plan,
            Err(reason) => {
                on_error(reason);
                return;
            }
        };
        // The command may have been in flight while the track it was asked to
        // fade out ended and the queue moved on: fading now would take the
        // freshly started track as its "outgoing" and cut it after the
        // overlap. The engine's own `current` is the truth about what is on
        // air, and a claim that disagrees is stale — refused without touching
        // a sink or the generation, because the queue already advanced on its
        // own and nothing is waiting on this command.
        if let Some(outgoing_id) = outgoing_id.as_deref() {
            let on_air = self
                .current
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_ref()
                .map(|playing| playing.song_id.clone());
            if on_air.as_deref() != Some(outgoing_id) {
                return;
            }
        }
        let play_gen = self.next_generation();
        let track_id = meta.song_id.clone();
        *self.current.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(meta);

        incoming.clear();
        incoming.play();
        incoming.set_volume(0.0);

        let base = *self.base_volume.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let gain = replay_gain_db
            .map(crate::library::gain_db_to_linear)
            .unwrap_or(1.0)
            .clamp(0.0, 4.0);
        let eq = std::sync::Arc::clone(&self.eq);
        // S10b: the crossfade wrappers refuse to run in exclusive mode; this
        // guard stays so the incoming stream is never filtered either.
        let apply_eq = !self.audio_output().exclusive;
        let generation = std::sync::Arc::clone(&self.generation);
        let using_alt = std::sync::Arc::clone(&self.using_alt);
        let overlap = seconds.clamp(0.5, 15.0);
        // Both sinks share this one stream, so the incoming track is adapted to
        // its channel count exactly like a normal start (S11a). The count comes
        // from `fade_sinks` above.
        let track_audio = std::sync::Arc::clone(&self.track_audio);
        let generation_for_track = std::sync::Arc::clone(&self.generation);
        let audio_failed = std::sync::Arc::clone(&self.audio_failed);
        let output_lost = std::sync::Arc::clone(&self.output_lost);
        let output_lost_reported = std::sync::Arc::clone(&self.output_lost_reported);
        let handover = std::sync::Arc::clone(&self.handover);
        let last_gain = std::sync::Arc::clone(&self.last_gain);
        // An outgoing that is already empty has nothing to fade: the ramp
        // would be `overlap` seconds of silence before the next track is
        // heard — the other half of the race, where the finish was
        // suppressed by the in-flight guard and the queue is waiting on THIS
        // command to start the track.
        let hard_start = outgoing.empty();

        std::thread::spawn(move || {
            let (source, temp_file) = match prepare() {
                Ok(prepared) => prepared,
                Err(e) => {
                    // Keep the outgoing track untouched on failure.
                    incoming.clear();
                    incoming.play();
                    on_error(e);
                    return;
                }
            };
            let source_channels = source.channels();
            let mixing = mixing_for(source_channels, output_channels);
            Self::record_track_audio(
                &track_audio,
                &generation_for_track,
                play_gen,
                TrackAudio::new(source_channels, mixing),
            );
            let source = AdaptedSource::new(source, mixing);
            if apply_eq {
                incoming.append(EqSource::new(source, eq));
            } else {
                incoming.append(source);
            }

            if hard_start {
                // The plain start the fade cannot offer: the next track is
                // heard at once, and the alternation follows it exactly like
                // a hand-over would.
                let handover_guard = handover
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                using_alt.store(
                    !using_alt.load(std::sync::atomic::Ordering::SeqCst),
                    std::sync::atomic::Ordering::SeqCst,
                );
                drop(handover_guard);
                incoming.set_volume((base * gain).clamp(0.0, 1.0));
            } else {
                // 50 ms steps: smooth enough and cheap. Every step asks whether the
                // fade still owns the output: a manual play during the overlap takes
                // `current_sink()` — the sink this fade is ramping down — and bumps
                // the generation, so continuing would fade the user's choice to zero
                // and then clear it.
                let steps = (overlap * 20.0).round().max(1.0) as u32;
                for step in 1..=steps {
                    if fade_outcome(
                        generation.load(std::sync::atomic::Ordering::SeqCst),
                        play_gen,
                    ) == FadeOutcome::Abandon
                    {
                        let current_gain = *last_gain
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        Self::abandon_fade(&incoming, &outgoing, base, current_gain);
                        return;
                    }
                    let t = step as f32 / steps as f32;
                    outgoing.set_volume((base * (1.0 - t)).clamp(0.0, 1.0));
                    incoming.set_volume((base * gain * t).clamp(0.0, 1.0));
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                // The hand-over runs under the same lock `next_generation` takes, so a
                // manual play cannot squeeze between this check and the clear
                // (native review R3-003).
                let handover_guard = handover
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if fade_outcome(
                    generation.load(std::sync::atomic::Ordering::SeqCst),
                    play_gen,
                ) == FadeOutcome::Abandon
                {
                    let current_gain = *last_gain
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    drop(handover_guard);
                    Self::abandon_fade(&incoming, &outgoing, base, current_gain);
                    return;
                }
                outgoing.clear();
                outgoing.play();
                outgoing.set_volume(base);
                incoming.set_volume((base * gain).clamp(0.0, 1.0));
                using_alt.store(
                    !using_alt.load(std::sync::atomic::Ordering::SeqCst),
                    std::sync::atomic::Ordering::SeqCst,
                );
                drop(handover_guard);
            }

            let mut lost = false;
            while Self::keep_polling(
                generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen,
                incoming.empty(),
            ) {
                let pos_ms = incoming.get_pos().as_millis() as u64;
                on_tick(pos_ms);
                if Self::report_output_loss(
                    &audio_failed,
                    &output_lost_reported,
                    &output_lost,
                    generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen,
                    &track_id,
                    pos_ms,
                ) {
                    lost = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            if let Some(temp) = temp_file {
                // Remove the transcoded intermediate after playback.
                std::fs::remove_file(&temp).ok();
            }
            // A dead output ends the track, not the queue entry: no finish.
            let finish = !lost && generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen;
            if finish {
                on_finish();
            }
        });
    }

    /// Play a local file directly from the filesystem.
    pub fn play_local<X, E, T>(
        &self,
        path: String,
        meta: Playing,
        replay_gain_db: Option<f32>,
        on_finish: X,
        on_error: E,
        on_tick: T,
    )
    where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        // Nothing from the previous track describes this one: clear both the
        // bitstream state and the channel layout until this track is decoded.
        self.set_passthrough(None);
        self.set_track_audio(None);
        if self.audio_output().exclusive {
            // S10a: the hardware path decides its own format, per file. No
            // software volume, no EQ, no ReplayGain on the way to the device.
            match self.exclusive_gate(&path) {
                ExclusiveGate::Hardware => {
                    self.play_exclusive_local(path, meta, on_finish, on_error, on_tick);
                    return;
                }
                ExclusiveGate::Passthrough { codec, frame, target } => {
                    self.play_exclusive_passthrough(
                        path, codec, frame, target, meta, on_finish, on_error, on_tick,
                    );
                    return;
                }
                ExclusiveGate::Shared(reason) => {
                    // S11c: the bitstream is not offered by the device, so it is
                    // decoded to PCM. The reason is logged and reaches the UI
                    // through the status; playback must not fail here.
                    eprintln!("[player] {reason}");
                    self.set_passthrough(Some(decode::passthrough::PassthroughInfo {
                        codec: decode::passthrough::inspect(&path)
                            .map(|(codec, _)| codec.name().to_string())
                            .unwrap_or_default(),
                        active: false,
                    }));
                }
                ExclusiveGate::Failed(error) => {
                    on_error(error);
                    return;
                }
            }
        } else if let Some((codec, _)) = decode::passthrough::inspect(&path) {
            // Shared mode has no bitstream path at all; say what happens to a
            // coded file instead of leaving the user guessing.
            self.set_passthrough(Some(decode::passthrough::decision(codec, false)));
        }
        self.play_local_shared(path, meta, replay_gain_db, on_finish, on_error, on_tick);
    }

    /// S11c gate: the device decides whether an AC-3/DTS bitstream is sent or
    /// the track is decoded to PCM. Nothing is claimed that is not happening.
    fn exclusive_gate(&self, path: &str) -> ExclusiveGate {
        let Some((codec, frame)) = decode::passthrough::inspect(path) else {
            return ExclusiveGate::Hardware;
        };
        let Some(target) =
            exclusive::Topology::read().target(self.audio_output().device.as_deref())
        else {
            return ExclusiveGate::Failed(
                "exclusive mode: no ALSA playback device found — is a sound card loaded?"
                    .to_string(),
            );
        };
        match exclusive::iec958_offered(&target) {
            Ok(true) => ExclusiveGate::Passthrough { codec, frame, target },
            Ok(false) => ExclusiveGate::Shared(format!(
                "exclusive mode: {} does not advertise IEC 958, so the {} bitstream cannot be passed through — decoding it to PCM in shared mode",
                target.pcm,
                codec.name()
            )),
            Err(error) => ExclusiveGate::Failed(error),
        }
    }

    /// Shared-mode playback of a local file: device rate, downmix when the file
    /// has more channels than the device, EQ on the stereo result.
    fn play_local_shared<X, E, T>(
        &self,
        path: String,
        meta: Playing,
        replay_gain_db: Option<f32>,
        on_finish: X,
        on_error: E,
        on_tick: T,
    )
    where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        // Shared playback takes the device back from a hardware stream left
        // over by the previous track.
        self.close_exclusive();
        // Same ordering as play_impl: reopen a dead device, then stale
        // generation, then the sink clear. The file's own rate is requested
        // when the device advertises it (S9a); probing the header is a few ms
        // and only happens when the user asked for the file's rate.
        let file_rate = if self.audio_output().native_rate {
            file_sample_rate(&path)
        } else {
            None
        };
        if let Err(error) = self.ensure_output_for(RateRequest::Track(file_rate)) {
            on_error(error);
            return;
        }
        // Same refusal as a streamed start: no device, no track marked as
        // playing.
        let (sink, output_channels) = match self.start_sink() {
            Ok(start) => start,
            Err(reason) => {
                on_error(reason);
                return;
            }
        };
        let play_gen = self.next_generation();
        self.reset_sink();
        self.apply_replay_gain(replay_gain_db);
        let track_id = meta.song_id.clone();
        *self.current.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(meta);
        let generation = std::sync::Arc::clone(&self.generation);
        let eq = std::sync::Arc::clone(&self.eq);
        // S10b: the exclusive branch above already returned, and the guard is
        // still here so no future route can filter a stream it promised to send
        // untouched (and none can hide it behind a unity gain).
        let apply_eq = !self.audio_output().exclusive;
        // S11a: what the device takes. The sink's mixer would silently drop
        // every channel past the device count, so the downmix has to happen
        // before the append.
        let track_audio = std::sync::Arc::clone(&self.track_audio);
        let generation_for_track = std::sync::Arc::clone(&self.generation);
        let audio_failed = std::sync::Arc::clone(&self.audio_failed);
        let output_lost = std::sync::Arc::clone(&self.output_lost);
        let output_lost_reported = std::sync::Arc::clone(&self.output_lost_reported);
        std::thread::spawn(move || {
            let prepared = prepare_local(&path);
            match prepared {
                Ok((source, temp_wav)) => {
                    let source_channels = source.channels();
                    let mixing = mixing_for(source_channels, output_channels);
                    if mixing == Mixing::Downmix {
                        eprintln!(
                            "[player] downmix: {source_channels} ch ({}) -> {output_channels} ch stereo",
                            decode::layout_name(source_channels)
                        );
                    }
                    Self::record_track_audio(
                        &track_audio,
                        &generation_for_track,
                        play_gen,
                        TrackAudio::new(source_channels, mixing),
                    );
                    let source = Prefetch::new(AdaptedSource::new(source, mixing));
                    if apply_eq {
                        sink.append(EqSource::new(source, std::sync::Arc::clone(&eq)));
                    } else {
                        sink.append(source);
                    }
                    let mut lost = false;
                    while Self::keep_polling(
                        generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen,
                        sink.empty(),
                    ) {
                        let pos_ms = sink.get_pos().as_millis() as u64;
                        on_tick(pos_ms);
                        if Self::report_output_loss(
                            &audio_failed,
                            &output_lost_reported,
                            &output_lost,
                            generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen,
                            &track_id,
                            pos_ms,
                        ) {
                            lost = true;
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                    if let Some(tmp) = temp_wav {
                        // Remove the transcoded intermediate file after playback.
                        std::fs::remove_file(&tmp).ok();
                    }
                    // A dead output ends the track, not the queue entry.
                    if !lost && generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen {
                        on_finish();
                    }
                }
                Err(e) => on_error(e),
            }
        });
    }

    /// Exclusive playback of one local file (S10a).
    ///
    /// The format comes from the file's own header, the `hw:` PCM is opened with
    /// it, and only then is anything replaced. A failure therefore leaves the
    /// shared output — and whatever it was playing — exactly as it was, which is
    /// what keeps a busy device from becoming silence (S10c).
    fn play_exclusive_local<X, E, T>(
        &self,
        path: String,
        meta: Playing,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        let Some(target) = exclusive::Topology::read().target(self.audio_output().device.as_deref())
        else {
            on_error(
                "exclusive mode: no ALSA playback device found — is a sound card loaded?"
                    .to_string(),
            );
            return;
        };
        let file = match exclusive::file_format(&path) {
            Ok(file) => file,
            Err(error) => {
                on_error(error);
                return;
            }
        };
        // S11b: ask the device for the file's own channel count when it has
        // more than a stereo pair, and fold down when the device says no —
        // never truncate, never guess.
        let takes_file_channels = if file.channels > exclusive::CHANNELS {
            match exclusive::device_accepts(
                &target,
                file.rate,
                file.sample_format,
                file.channels,
            ) {
                Ok(answer) => answer,
                Err(error) => {
                    on_error(error);
                    return;
                }
            }
        } else {
            false
        };
        let (channels, mixing) = exclusive::channel_plan(file.channels, takes_file_channels);
        // The previous hardware stream still holds the device: let it go, then
        // take the device for this track. Nothing else is touched yet.
        self.close_exclusive();
        let (pcm, sample_rate) =
            match exclusive::open_pcm(&target, file.rate, file.sample_format, channels) {
                Ok(opened) => opened,
                Err(error) if channels > exclusive::CHANNELS => {
                    // Either the channel count or the rate was refused after the
                    // probe: the documented downmix is the way to still play it.
                    eprintln!(
                        "[player] exclusive: {} channels refused ({error}); downmixing to stereo",
                        channels
                    );
                    match exclusive::open_pcm(
                        &target,
                        file.rate,
                        file.sample_format,
                        exclusive::CHANNELS,
                    ) {
                        Ok(opened) => opened,
                        Err(error) => {
                            on_error(error);
                            return;
                        }
                    }
                }
                Err(error) => {
                    on_error(error);
                    return;
                }
            };
        // A device that takes six channels but maps them differently from the
        // file's order would misroute the audio: check the map it reports and
        // fold down instead of sending channels to the wrong speakers.
        let (channels, mixing, pcm, sample_rate) = match exclusive::read_chmap(&pcm)
            .map(|positions| exclusive::channel_map_verdict(&positions, channels))
        {
            None | Some(exclusive::ChannelMap::Standard) => {
                (channels, mixing, pcm, sample_rate)
            }
            Some(exclusive::ChannelMap::Unknown) => {
                eprintln!(
                    "[player] exclusive: the device declares no channel map; writing the standard FL FR FC LFE RL RR order"
                );
                (channels, mixing, pcm, sample_rate)
            }
            Some(exclusive::ChannelMap::Mismatch) => {
                let positions = exclusive::read_chmap(&pcm).unwrap_or_default();
                if channels > exclusive::CHANNELS {
                    eprintln!(
                        "[player] exclusive: the device reports an unexpected channel map {positions:?} for {channels} channels; downmixing to stereo"
                    );
                    drop(pcm);
                    match exclusive::open_pcm(
                        &target,
                        file.rate,
                        file.sample_format,
                        exclusive::CHANNELS,
                    ) {
                        Ok((pcm, sample_rate)) => {
                            (exclusive::CHANNELS, decode::Mixing::Downmix, pcm, sample_rate)
                        }
                        Err(error) => {
                            on_error(error);
                            return;
                        }
                    }
                } else {
                    on_error(format!(
                        "exclusive mode: the device reports an unexpected channel map {positions:?} for {channels} channels"
                    ));
                    return;
                }
            }
        };
        // From here on the hardware stream owns the output: the shared sink must
        // not keep playing into the mixer.
        self.reset_sink();
        let plan = exclusive::Plan {
            pcm: target.pcm.clone(),
            label: target.label.clone(),
            sample_rate,
            bit_depth: file.bit_depth,
            sample_format: file.sample_format,
            channels,
        };
        self.set_track_audio(Some(TrackAudio::new(file.channels, mixing)));
        let format = StreamFormat {
            device: plan.label.clone(),
            sample_rate: plan.sample_rate,
            channels: plan.channels,
            requested_rate: Some(plan.sample_rate),
            exclusive: true,
            bit_depth: Some(plan.bit_depth),
            pcm: Some(plan.pcm.clone()),
            source_channels: None,
            source_layout: None,
            mixing: None,
            passthrough: None,
        };
        eprintln!(
            "[player] exclusive output: {} · {} Hz · {}-bit ({}) · {} channel{} · no conversion",
            format.pcm.as_deref().unwrap_or("hw"),
            format.sample_rate,
            plan.bit_depth,
            plan.sample_format.name(),
            plan.channels,
            if plan.channels == 1 { "" } else { "s" }
        );
        let play_gen = self.next_generation();
        *self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(meta);
        let control = std::sync::Arc::new(exclusive::Control::default());
        let generation = std::sync::Arc::clone(&self.generation);
        let finish = move || {
            if generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen {
                on_finish();
            }
        };
        let writer = exclusive::spawn_writer(
            pcm,
            plan,
            move || prepare_local(&path),
            std::sync::Arc::clone(&control),
            finish,
            on_error,
            on_tick,
        );
        *self
            .exclusive
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) =
            Some(exclusive::Session::new(control, format, writer));
    }

    /// S11c: send the AC-3/DTS bitstream to a device that advertises IEC 958.
    ///
    /// Nothing is decoded and nothing is resampled: the coded frames go out as
    /// IEC 61937 bursts. The gate (`exclusive_gate`) has already proved that the
    /// device offers the format, so this path never claims a receiver that is
    /// not there. **Unverified on hardware**: this machine has no IEC 958 PCM
    /// and no receiver.
    #[allow(clippy::too_many_arguments)] // path + codec + frame + target + meta + 3 callbacks
    fn play_exclusive_passthrough<X, E, T>(
        &self,
        path: String,
        codec: decode::passthrough::Codec,
        frame: decode::passthrough::Frame,
        target: exclusive::Target,
        meta: Playing,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        self.close_exclusive();
        let (pcm, sample_rate) = match exclusive::open_iec958(&target, frame.sample_rate) {
            Ok(opened) => opened,
            Err(error) => {
                on_error(error);
                return;
            }
        };
        self.reset_sink();
        // A bitstream has no PCM layout of its own: the status reports the
        // passthrough and nothing pretends to be a 5.1 PCM stream.
        self.set_track_audio(None);
        let info = decode::passthrough::decision(codec, true);
        self.set_passthrough(Some(info.clone()));
        let format = StreamFormat {
            device: target.label.clone(),
            sample_rate,
            channels: exclusive::CHANNELS,
            requested_rate: Some(sample_rate),
            exclusive: true,
            bit_depth: None,
            pcm: Some(target.pcm.clone()),
            source_channels: None,
            source_layout: None,
            mixing: None,
            passthrough: Some(info),
        };
        eprintln!(
            "[player] exclusive passthrough: {} · {} Hz · {} bitstream · no decoding",
            target.pcm,
            sample_rate,
            codec.name()
        );
        let play_gen = self.next_generation();
        *self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(meta);
        let control = std::sync::Arc::new(exclusive::Control::default());
        let generation = std::sync::Arc::clone(&self.generation);
        let finish = move || {
            if generation.load(std::sync::atomic::Ordering::SeqCst) == play_gen {
                on_finish();
            }
        };
        let writer = exclusive::spawn_passthrough_writer(
            pcm,
            sample_rate,
            path,
            codec,
            std::sync::Arc::clone(&control),
            finish,
            on_error,
            on_tick,
        );
        *self
            .exclusive
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) =
            Some(exclusive::Session::new(control, format, writer));
    }

    /// Robust "stop the current source, keep the sink playable" sequence.
    ///
    /// rodio 0.21 gotcha (evidenced in sink.rs source): `Sink::clear()`
    /// internally ends with `self.pause()`, so a sink that is cleared while
    /// idle/stopped stays PAUSED — appended sources queue but never play and
    /// `empty()` never drains. Always re-arm playback right after clearing.
    fn reset_sink(&self) {
        // No stream is a supported state: there is no sink to arm.
        let Ok(sink) = self.current_sink() else {
            return;
        };
        sink.clear();
        sink.play();
    }

    /// Drop an abandoned fade: the idle sink keeps nothing and the outgoing one
    /// is no longer ours to clear (a manual play is using it).
    ///
    /// The outgoing volume is set to the level of the track that took it, not to
    /// the ramp's last value: the fade may have lowered it before the manual
    /// play applied its own ReplayGain (native review R4-002).
    fn abandon_fade(
        incoming: &std::sync::Arc<rodio::Sink>,
        outgoing: &std::sync::Arc<rodio::Sink>,
        base: f32,
        gain: f32,
    ) {
        incoming.clear();
        incoming.play();
        outgoing.set_volume((base * gain).clamp(0.0, 1.0));
    }

    /// Should a position poller keep emitting?
    ///
    /// The sink is shared: `reset_sink()` empties and refills the **same**
    /// `Arc<Sink>` for the next track, so `!sink.empty()` alone is not enough —
    /// the previous track's poller would wake up, find the sink full again and
    /// report the *new* track's position alongside the new track's own poller.
    /// Two emitters 250 ms apart make the transport bar jump back and forth
    /// (reported: leaving Navidrome for a local file left the bar flickering).
    /// A stale generation means another track owns the sink now.
    fn keep_polling(owns_sink: bool, sink_empty: bool) -> bool {
        owns_sink && !sink_empty
    }

    pub fn seek(&self, pos_ms: u64) -> Result<(), String> {
        if let Some(control) = self.exclusive_control() {
            // The writer owns the decoder; it seeks on its next pass.
            control.seek(pos_ms);
            return Ok(());
        }
        self.current_sink()?
            .try_seek(std::time::Duration::from_millis(pos_ms))
            .map_err(|e| format!("seek failed: {e}"))
    }

    pub fn pause(&self) {
        if let Some(control) = self.exclusive_control() {
            control.pause();
        }
        // During a crossfade both sinks are audible: pause them together.
        let output = self.output();
        if let OutputState::Open(output) = &*output {
            output.sink.pause();
            output.alt_sink.pause();
        }
    }

    pub fn resume(&self) {
        if let Some(control) = self.exclusive_control() {
            control.resume();
        }
        let output = self.output();
        if let OutputState::Open(output) = &*output {
            output.sink.play();
            output.alt_sink.play();
        }
    }

    /// Toggle playback from outside the webview (tray menu). Returns the new
    /// paused state, or None when nothing is loaded.
    pub fn toggle_pause(&self) -> Option<bool> {
        if self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_none()
        {
            return None;
        }
        let paused = match self.exclusive_control() {
            Some(control) => control.is_paused(),
            None => match self.current_sink() {
                Ok(sink) => sink.is_paused(),
                // Nothing is playing on a stream that is not open.
                Err(_) => return None,
            },
        };
        if paused {
            self.resume();
            Some(false)
        } else {
            self.pause();
            Some(true)
        }
    }

    /// Whether the track on air is paused, read-only and visible in release
    /// builds.
    ///
    /// `None` means "nothing is loaded", which is not the same answer as
    /// "playing". This is the check [`Player::toggle_pause`] starts from,
    /// without the toggle: the pause state lives in the sinks (or in the
    /// exclusive writer), so it is asked there instead of being mirrored in a
    /// second field that could disagree.
    pub fn is_paused(&self) -> Option<bool> {
        if self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_none()
        {
            return None;
        }
        match self.exclusive_control() {
            Some(control) => Some(control.is_paused()),
            // Nothing is playing on a stream that is not open: no track is
            // paused, so "not paused" is not a claim this can make either.
            None => self.current_sink().ok().map(|sink| sink.is_paused()),
        }
    }

    pub fn stop(&self) {
        // Cancel any in-flight drain callback, then empty both sinks and give
        // the hardware device back.
        self.next_generation();
        self.close_exclusive();
        self.set_track_audio(None);
        self.set_passthrough(None);
        let output = self.output();
        if let OutputState::Open(output) = &*output {
            for sink in [&output.sink, &output.alt_sink] {
                sink.clear();
                sink.play();
            }
        }
        *self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }

    /// The user volume the engine holds (0..1), read-only.
    ///
    /// The read side of [`Player::set_volume`]: a control outside the window
    /// (the desktop service in `mpris.rs`) reports what the engine has without
    /// changing it. Exclusive mode pins the stored value at 1.0, so the clamp
    /// only guards a value that reached the field by another path.
    pub fn volume(&self) -> f32 {
        self.base_volume
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clamp(0.0, 1.0)
    }

    pub fn set_volume(&self, v: f32) {
        // S10b: while exclusive mode is on the app volume is 1.0 by
        // construction — scaling the samples by software is exactly what
        // breaks bit-perfect, so the clamp lives in the engine, not in a view.
        let v = if self.audio_output().exclusive {
            1.0
        } else {
            v.clamp(0.0, 1.0)
        };
        *self
            .base_volume
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = v;
        let output = self.output();
        if let OutputState::Open(output) = &*output {
            output.sink.set_volume(v);
            output.alt_sink.set_volume(v);
        }
        // S4: the decks are mixed on this same stream, so the master volume
        // multiplies their own fader too.
        drop(output);
        self.decks.set_master(v);
    }

    /// Apply ReplayGain on top of the user volume for one track.
    fn apply_replay_gain(&self, gain_db: Option<f32>) {
        if self.audio_output().exclusive {
            // ReplayGain is a software gain; exclusive tracks leave with the
            // samples the file has (S10b).
            *self
                .last_gain
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = 1.0;
            return;
        }
        let base = *self
            .base_volume
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let factor = gain_db.map(crate::library::gain_db_to_linear).unwrap_or(1.0);
        *self
            .last_gain
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = factor;
        // A volume with no stream behind it is not an error: it is stored, and
        // `ensure_output_for` applies it to the sinks of the next open.
        if let Ok(sink) = self.current_sink() {
            sink.set_volume((base * factor).clamp(0.0, 1.0));
        }
    }

    /// Debug-only playback position in ms (tests and dev tracing). Kept under
    /// its name for the callers that already have it, and answered by
    /// [`Player::position_millis`].
    #[cfg(debug_assertions)]
    pub fn get_pos_millis(&self) -> i64 {
        self.position_millis() as i64
    }

    /// Playback position in ms, release builds included: the read side of the
    /// engine. The desktop service (`mpris.rs`) reports it in µs; a closed
    /// output has no position, and 0 is the honest answer for "nothing is on
    /// air" rather than an error a caller would have to invent a value for.
    pub fn position_millis(&self) -> u64 {
        if let Some(control) = self.exclusive_control() {
            return control.position_ms();
        }
        self.current_sink()
            .map(|sink| sink.get_pos().as_millis() as u64)
            .unwrap_or(0)
    }

    // ---- DJ decks (S1/S4) ----
    //
    // The decks are a separate surface with their own sinks on the same mixer:
    // the queue's play paths, its crossfade and its EQ are not involved (S5).

    /// Install the reporter that forwards each deck's state to the window (the
    /// engine has no app handle; the command layer installs this once).
    pub fn set_deck_state_handler(&self, handler: DeckStateHandler) {
        self.decks.set_state_handler(handler);
    }

    /// The decks mix on the shared stream, so they cannot run while exclusive
    /// mode hands the device to a `hw:` PCM: their sinks would be silent.
    fn require_shared_mixer(&self) -> Result<(), String> {
        deck::shared_mixer_gate(
            self.audio_output().exclusive,
            self.exclusive_control().is_some(),
        )
    }

    /// Load (replace) what a deck plays: a local path or an http(s) URL.
    ///
    /// The source is validated here (a missing file or an unknown deck is an
    /// error the caller sees immediately); decoding happens off-thread like
    /// every other playback, so a decoder or network failure reaches the UI on
    /// that deck's state event with `error` set.
    pub fn deck_load(
        &self,
        deck: &str,
        source: &str,
        meta: Playing,
        start_ms: u64,
    ) -> Result<(), String> {
        let deck = deck::Deck::parse(deck)?;
        self.require_shared_mixer()?;
        let source = deck::DeckSource::parse(source)?;
        // A dead device never drains: reopen it first, exactly like a queue
        // start, and keep the rate both sinks of this stream share.
        self.ensure_output_for(RateRequest::Keep)?;
        let (mixer, channels) = {
            let state = self.output();
            let open = state.live()?;
            (open.mixer().clone(), open.format.channels)
        };
        self.decks
            .load(deck, source, meta, start_ms, &mixer, channels)
    }

    pub fn deck_play(&self, deck: &str) -> Result<(), String> {
        self.require_shared_mixer()?;
        self.decks.play(deck::Deck::parse(deck)?)
    }

    pub fn deck_pause(&self, deck: &str) -> Result<(), String> {
        self.require_shared_mixer()?;
        self.decks.pause(deck::Deck::parse(deck)?)
    }

    pub fn deck_seek(&self, deck: &str, position_ms: u64) -> Result<(), String> {
        self.require_shared_mixer()?;
        self.decks.seek(deck::Deck::parse(deck)?, position_ms)
    }

    pub fn deck_gain(&self, deck: &str, gain: f32) -> Result<(), String> {
        self.require_shared_mixer()?;
        self.decks.set_gain(deck::Deck::parse(deck)?, gain)
    }

    /// Bass cut of one deck in dB (`0` = flat, `-24` = low end gone, clamped).
    /// It is live: the deck's running source follows the knob with no reload and
    /// no gap, and neither the other deck nor the queue is affected (S5).
    pub fn deck_bass_cut(&self, deck: &str, db: f32) -> Result<(), String> {
        self.require_shared_mixer()?;
        self.decks.set_bass_cut(deck::Deck::parse(deck)?, db)
    }

    /// Crossfader position in `0..=1` (0 = deck A only, 1 = deck B only). It is
    /// a position, not a transition: the caller interpolates it over time.
    pub fn deck_crossfader(&self, position: f32) -> Result<(), String> {
        self.require_shared_mixer()?;
        self.decks.set_crossfader(position)
    }

    /// Leave the DJ surface: both decks stop and their sinks leave the mixer,
    /// leaving the shared output with exactly the queue sinks it had (S5).
    pub fn deck_leave(&self) {
        self.decks.leave();
    }
}

/// Which sample rate to request for one track (S9a: shared transport with the
/// file's own rate). `None` keeps the device's default configuration, which is
/// also the honest answer when the device does not advertise the file's rate.
///
/// Pure on purpose: the device windows come from `supported_output_configs()`
/// at the call site, so the decision itself is testable without hardware.
pub fn decide_native_rate(
    ranges: &[RateRange],
    file_rate: Option<u32>,
    follow_file_rate: bool,
) -> Option<u32> {
    if !follow_file_rate {
        return None;
    }
    let rate = file_rate.filter(|rate| *rate > 0)?;
    ranges
        .iter()
        .any(|range| range.contains(rate))
        .then_some(rate)
}

/// Whether a sink loop should report the output as lost, and for which
/// position.
///
/// One report per dead device (`already_reported`), and only for the track that
/// is still on air: a sink replaced by a new track or by a crossfade must not
/// resurrect a song the queue already left. Pure on purpose: the rule is
/// testable without opening a device.
pub fn output_loss_report(
    failed: bool,
    already_reported: bool,
    still_current: bool,
    last_pos_ms: u64,
) -> Option<u64> {
    (failed && !already_reported && still_current).then_some(last_pos_ms)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod audio_output_tests {
    use super::*;

    #[test]
    fn a_file_rate_inside_a_supported_window_is_requested() {
        // The analog HDA card advertises 44100-192000.
        let ranges = [RateRange { min: 44_100, max: 192_000 }];
        assert_eq!(decide_native_rate(&ranges, Some(44_100), true), Some(44_100));
        assert_eq!(decide_native_rate(&ranges, Some(96_000), true), Some(96_000));
    }

    #[test]
    fn a_rate_the_device_does_not_advertise_is_not_requested() {
        // HDMI on this machine stops at 48 kHz.
        let hdmi = [RateRange { min: 32_000, max: 48_000 }];
        assert_eq!(decide_native_rate(&hdmi, Some(88_200), true), None);
        // Between two advertised windows is still unsupported.
        let split = [
            RateRange { min: 32_000, max: 44_100 },
            RateRange { min: 88_200, max: 96_000 },
        ];
        assert_eq!(decide_native_rate(&split, Some(48_000), true), None);
        assert_eq!(decide_native_rate(&[], Some(44_100), true), None);
    }

    #[test]
    fn follow_off_never_requests_a_rate() {
        let ranges = [RateRange { min: 44_100, max: 192_000 }];
        assert_eq!(decide_native_rate(&ranges, Some(44_100), false), None);
    }

    #[test]
    fn unknown_file_rate_keeps_the_device_default() {
        let ranges = [RateRange { min: 44_100, max: 192_000 }];
        assert_eq!(decide_native_rate(&ranges, None, true), None);
        assert_eq!(decide_native_rate(&ranges, Some(0), true), None);
    }

    #[test]
    fn a_dead_output_reports_the_current_track_once() {
        // The sink that noticed the failure reports the position it reached.
        assert_eq!(output_loss_report(true, false, true, 42_500), Some(42_500));
        // A burst (two sinks share one stream during a crossfade) reports once.
        assert_eq!(output_loss_report(true, true, true, 42_500), None);
        // A sink the queue already replaced never reports for it.
        assert_eq!(output_loss_report(true, false, false, 42_500), None);
        // A healthy device is not a report, and the restart never fires.
        assert_eq!(output_loss_report(false, false, true, 42_500), None);
    }

    #[test]
    fn rate_windows_include_their_bounds() {
        let range = RateRange { min: 32_000, max: 48_000 };
        assert!(range.contains(32_000));
        assert!(range.contains(48_000));
        assert!(!range.contains(31_999));
        assert!(!range.contains(48_001));
    }

    #[test]
    fn a_missing_config_means_system_device_and_the_files_rate() {
        let defaults = AudioOutputSettings::from_config(None);
        assert_eq!(defaults.device, None);
        assert!(defaults.native_rate);
        assert_eq!(AudioOutputSettings::clean_device(Some("  ".into())), None);
        assert_eq!(
            AudioOutputSettings::clean_device(Some(" hw:CARD=PCH,DEV=0 ".into())).as_deref(),
            Some("hw:CARD=PCH,DEV=0")
        );
    }
}

/// Exclusive (bit-perfect) output (S10).
///
/// cpal cannot address an ALSA `hw:` PCM: it enumerates `default`/`pipewire`/
/// `pulse`/`jack`/`oss` plus one `plughw:<index>` per card, and `plughw` is the
/// plug layer that converts rate and format under you. Opening the hardware
/// PCM directly — the file's own rate and depth, no plug layer — is the only
/// way to play bit-perfect, so this path talks to libasound itself
/// (`#[link(name = "asound")]`: cpal already links it, no new dependency) and
/// finds the PCMs through `/proc/asound`, the same list `aplay -l` prints.
///
/// Nothing here converts: no resampling, no dithering, no volume stage. A
/// device that cannot do what the file asks gets an error the UI can show, and
/// the shared output keeps playing (S10c).
mod exclusive {
    use rodio::Source;
    use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The stereo pair: the fallback count when the device cannot take the
    /// file's own channels (S9b), and what every non-multichannel file uses.
    pub(super) const CHANNELS: u16 = 2;

    /// `SND_PCM_FORMAT_IEC958_SUBFRAME_LE`: 32-bit IEC 60958 subframes. A device
    /// that accepts this format is the only proof that a coded bitstream can
    /// reach a receiver (S11c).
    pub(super) const IEC958_SUBFRAME_LE: c_int = 18;

    /// Frames per ALSA write (~23 ms at 44.1 kHz): small enough to stop or seek
    /// quickly, large enough not to hammer the device.
    const PERIOD_FRAMES: usize = 1024;

    /// `EBUSY`, the errno libasound reports (negated) when PipeWire or another
    /// player holds the hardware.
    const EBUSY: c_int = 16;

    // ---- libasound ---------------------------------------------------------

    /// The slice of `<alsa/pcm.h>` this path needs. The ALSA handles are opaque
    /// pointers; every call is checked, and every failure is translated to a
    /// message the UI can show (never a silent fallback).
    /// `snd_pcm_chmap_t`: a channel count followed by that many positions
    /// (a flexible array in C, read through the pointer below).
    #[repr(C)]
    pub(super) struct Chmap {
        pub channels: c_uint,
    }

    mod ffi {
        use super::{c_char, c_int, c_long, c_uint, c_ulong, c_void, Chmap, CStr};

        pub(super) const STREAM_PLAYBACK: c_int = 0;
        pub(super) const ACCESS_RW_INTERLEAVED: c_int = 3;
        pub(super) const FORMAT_S16_LE: c_int = 2;
        pub(super) const FORMAT_S32_LE: c_int = 10;

        #[link(name = "asound")]
        unsafe extern "C" {
            pub(super) fn snd_pcm_open(
                pcm: *mut *mut c_void,
                name: *const c_char,
                stream: c_int,
                mode: c_int,
            ) -> c_int;
            pub(super) fn snd_pcm_close(pcm: *mut c_void) -> c_int;
            pub(super) fn snd_pcm_hw_params_malloc(params: *mut *mut c_void) -> c_int;
            pub(super) fn snd_pcm_hw_params_free(params: *mut c_void);
            pub(super) fn snd_pcm_hw_params_any(pcm: *mut c_void, params: *mut c_void) -> c_int;
            pub(super) fn snd_pcm_hw_params_set_access(
                pcm: *mut c_void,
                params: *mut c_void,
                access: c_int,
            ) -> c_int;
            pub(super) fn snd_pcm_hw_params_set_format(
                pcm: *mut c_void,
                params: *mut c_void,
                format: c_int,
            ) -> c_int;
            pub(super) fn snd_pcm_hw_params_set_channels(
                pcm: *mut c_void,
                params: *mut c_void,
                channels: c_uint,
            ) -> c_int;
            pub(super) fn snd_pcm_hw_params_test_channels(
                pcm: *mut c_void,
                params: *mut c_void,
                channels: c_uint,
            ) -> c_int;
            pub(super) fn snd_pcm_hw_params_test_format(
                pcm: *mut c_void,
                params: *mut c_void,
                format: c_int,
            ) -> c_int;
            pub(super) fn snd_pcm_get_chmap(pcm: *mut c_void) -> *mut Chmap;
            pub(super) fn snd_pcm_hw_params_test_rate(
                pcm: *mut c_void,
                params: *mut c_void,
                rate: c_uint,
                dir: c_int,
            ) -> c_int;
            pub(super) fn snd_pcm_hw_params_set_rate(
                pcm: *mut c_void,
                params: *mut c_void,
                rate: c_uint,
                dir: c_int,
            ) -> c_int;
            pub(super) fn snd_pcm_hw_params_get_rate(
                params: *const c_void,
                rate: *mut c_uint,
                dir: *mut c_int,
            ) -> c_int;
            pub(super) fn snd_pcm_hw_params(pcm: *mut c_void, params: *mut c_void) -> c_int;
            pub(super) fn snd_pcm_prepare(pcm: *mut c_void) -> c_int;
            pub(super) fn snd_pcm_drop(pcm: *mut c_void) -> c_int;
            pub(super) fn snd_pcm_drain(pcm: *mut c_void) -> c_int;
            pub(super) fn snd_pcm_writei(pcm: *mut c_void, buffer: *const c_void, frames: c_ulong) -> c_long;
            pub(super) fn snd_pcm_recover(pcm: *mut c_void, err: c_int, silent: c_int) -> c_int;
            pub(super) fn snd_strerror(errnum: c_int) -> *const c_char;
        }

        /// ALSA's own text for an error code.
        pub(super) fn message(code: c_int) -> String {
            // snd_strerror always returns a valid C string for a known code.
            let text = unsafe { CStr::from_ptr(snd_strerror(code)) };
            text.to_string_lossy().into_owned()
        }
    }

    fn check(code: c_int, what: &str) -> Result<(), String> {
        if code < 0 {
            Err(format!("{what}: {}", ffi::message(code)))
        } else {
            Ok(())
        }
    }

    // ---- the format the file asks for --------------------------------------

    /// The bit depth → ALSA container mapping (S10a): 16-bit sources go out as
    /// `s16`, 24-bit ones as `s32` (24-in-32 left-justified, the standard
    /// container for 24-bit PCM). Kept apart from the *declared* depth so the
    /// status line can say "24-bit" while the device runs `s32`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum SampleFormat {
        I16,
        I32,
    }

    impl SampleFormat {
        fn alsa(self) -> c_int {
            match self {
                Self::I16 => ffi::FORMAT_S16_LE,
                Self::I32 => ffi::FORMAT_S32_LE,
            }
        }

        fn bytes_per_sample(self) -> usize {
            match self {
                Self::I16 => 2,
                Self::I32 => 4,
            }
        }

        pub(super) fn name(self) -> &'static str {
            match self {
                Self::I16 => "s16",
                Self::I32 => "s32",
            }
        }
    }

    /// What the file declares, and the container it maps to.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct FileFormat {
        pub rate: u32,
        /// The file's own depth (16/24/20…), for the status line.
        pub bit_depth: u16,
        pub sample_format: SampleFormat,
        /// Channels the file declares (S11b: 6 for a 5.1 FLAC).
        pub channels: u16,
    }

    /// Everything one exclusive stream is opened with.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Plan {
        pub pcm: String,
        pub label: String,
        pub sample_rate: u32,
        pub bit_depth: u16,
        pub sample_format: SampleFormat,
        pub channels: u16,
    }

    /// Map a declared depth to the ALSA container (S10a).
    ///
    /// A float source is refused instead of claimed: writing it as integer
    /// `s32` *is* a conversion, and this mode exists to not have one. Sources
    /// above 24 bits are refused for the same reason — nothing in the header
    /// proves they are integer PCM.
    pub(super) fn sample_format_for_depth(
        depth: Option<u32>,
        float_pcm: bool,
    ) -> Result<SampleFormat, String> {
        if float_pcm {
            return Err("exclusive mode: the file stores float samples; sending them as integer PCM would be a conversion, so it is refused — play it in shared mode".to_string());
        }
        match depth {
            Some(depth) if depth > 24 => Err(format!(
                "exclusive mode: {depth}-bit sources cannot be proven integer PCM, so they are refused instead of converted — play them in shared mode"
            )),
            Some(depth) if depth > 16 => Ok(SampleFormat::I32),
            _ => Ok(SampleFormat::I16),
        }
    }

    /// The exactness gate: a rate the hardware does not advertise is an error,
    /// never a silent resample (S10a).
    pub(super) fn check_rate(advertised: &[u32], rate: u32) -> Result<u32, String> {
        if advertised.contains(&rate) {
            return Ok(rate);
        }
        let offered = if advertised.is_empty() {
            "nothing the device says yes to".to_string()
        } else {
            advertised
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        Err(format!(
            "exclusive mode: the device does not advertise {rate} Hz (it offers: {offered}); exclusive mode does no resampling — play this file in shared mode"
        ))
    }

    /// The file's own format, read from its header (no decoding).
    pub(super) fn file_format(path: &str) -> Result<FileFormat, String> {
        use lofty::prelude::*;
        let file = lofty::read_from_path(path).map_err(|error| {
            format!(
                "exclusive mode: cannot read the file's header ({error}) — play it in shared mode"
            )
        })?;
        let properties = file.properties();
        let rate = properties.sample_rate().filter(|rate| *rate > 0).ok_or_else(|| {
            "exclusive mode: the file does not declare a sample rate — play it in shared mode"
                .to_string()
        })?;
        let depth = properties.bit_depth().map(u32::from);
        let sample_format = sample_format_for_depth(depth, float_pcm(path))?;
        let bit_depth = depth
            .filter(|depth| *depth > 0)
            .map_or(16, |depth| depth.min(24) as u16);
        let channels = u16::from(properties.channels().unwrap_or(CHANNELS as u8));
        Ok(FileFormat {
            rate,
            bit_depth,
            sample_format,
            channels,
        })
    }

    // ---- float detection ---------------------------------------------------
    //
    // The declared depth cannot tell 32-bit float from 32-bit integer, and the
    // formats that can store float say so in their header. Guessing here would
    // break the promise of the mode.

    fn tag_at(bytes: &[u8], offset: usize) -> Option<&[u8]> {
        bytes.get(offset..offset + 4)
    }

    fn is_tag(bytes: &[u8], offset: usize, tag: &[u8; 4]) -> bool {
        tag_at(bytes, offset).is_some_and(|slice| slice == tag.as_slice())
    }

    fn le_u16(bytes: &[u8], offset: usize) -> Option<u16> {
        Some(u16::from_le_bytes(
            bytes.get(offset..offset + 2)?.try_into().ok()?,
        ))
    }

    fn le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
        Some(u32::from_le_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        ))
    }

    fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
        Some(u32::from_be_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        ))
    }

    /// True when the container's own header says "IEEE float samples"
    /// (WAV/AIFF/CAF; every other supported container is integer-only).
    pub(super) fn float_pcm_header(head: &[u8]) -> bool {
        if head.starts_with(b"RIFF") && is_tag(head, 8, b"WAVE") {
            return wav_is_float(head);
        }
        if head.starts_with(b"FORM") && (is_tag(head, 8, b"AIFF") || is_tag(head, 8, b"AIFC")) {
            return aiff_is_float(head);
        }
        if head.starts_with(b"caff") {
            return caff_is_float(head);
        }
        false
    }

    fn wav_is_float(head: &[u8]) -> bool {
        let mut offset = 12;
        while offset + 8 <= head.len() {
            let size = le_u32(head, offset + 4).unwrap_or(0) as usize;
            let body = offset + 8;
            if is_tag(head, offset, b"fmt ") {
                return match le_u16(head, body) {
                    // WAVE_FORMAT_IEEE_FLOAT
                    Some(3) => true,
                    // WAVE_FORMAT_EXTENSIBLE: the sub-format GUID starts at +24.
                    Some(0xFFFE) => le_u16(head, body + 24) == Some(3),
                    _ => false,
                };
            }
            if size == 0 {
                break;
            }
            offset = body + size + (size & 1);
        }
        false
    }

    fn aiff_is_float(head: &[u8]) -> bool {
        // Only AIFF-C carries a compression type; plain AIFF is integer PCM.
        if !is_tag(head, 8, b"AIFC") {
            return false;
        }
        let mut offset = 12;
        while offset + 8 <= head.len() {
            let size = be_u32(head, offset + 4).unwrap_or(0) as usize;
            let body = offset + 8;
            if is_tag(head, offset, b"COMM") {
                // numChannels(2) numSampleFrames(4) sampleSize(2) sampleRate(10)
                // compressionType(4): AIFF-C spells float formats here.
                let Some(compression) = tag_at(head, body + 18) else {
                    return false;
                };
                return matches!(compression, b"fl32" | b"FL32" | b"fl64" | b"FL64");
            }
            offset = body + size + (size & 1);
        }
        false
    }

    fn caff_is_float(head: &[u8]) -> bool {
        let mut offset = 8;
        while offset + 12 <= head.len() {
            let Some(size) = head.get(offset + 4..offset + 12) else {
                return false;
            };
            let Ok(size) = <[u8; 8]>::try_from(size) else {
                return false;
            };
            let size = i64::from_be_bytes(size);
            let body = offset + 12;
            if is_tag(head, offset, b"desc") {
                // mSampleRate(8) mFormatID(4) mFormatFlags(4) …
                if !is_tag(head, body + 8, b"lpcm") {
                    return false;
                }
                // kCAFLinearPCMFormatFlagIsFloat (CAF is big-endian throughout)
                return be_u32(head, body + 12).is_some_and(|flags| flags & 1 == 1);
            }
            if size < 0 {
                return false;
            }
            offset = body + size as usize;
        }
        false
    }

    fn float_pcm(path: &str) -> bool {
        use std::io::Read;
        let Ok(mut file) = std::fs::File::open(path) else {
            return false;
        };
        let mut head = vec![0u8; 8192];
        let Ok(read) = file.read(&mut head) else {
            return false;
        };
        head.truncate(read);
        float_pcm_header(&head)
    }

    // ---- discovery: which `hw:` PCM the selection means ---------------------

    /// One ALSA card, as `/proc/asound/cards` lists it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Card {
        pub index: i32,
        pub id: String,
        pub name: String,
    }

    /// One playback PCM on a card, from `/proc/asound/card<N>/pcm<M>p/info`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct PcmDevice {
        pub card: i32,
        pub device: i32,
        pub name: String,
    }

    /// The hardware PCM a device selection maps to.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Target {
        /// ALSA name, e.g. `hw:CARD=PCH,DEV=0`.
        pub pcm: String,
        /// Human label for the status line.
        pub label: String,
    }

    pub(super) fn parse_cards(text: &str) -> Vec<Card> {
        text.lines().filter_map(parse_card_line).collect()
    }

    fn parse_card_line(line: &str) -> Option<Card> {
        //  0 [PCH            ]: HDA-Intel - HDA Intel PCH
        //                       HDA Intel PCH at 0xdf240000 irq 131
        let (index, rest) = line.trim_start().split_once(' ')?;
        let index: i32 = index.parse().ok()?;
        let (id, rest) = rest.trim_start().strip_prefix('[')?.split_once(']')?;
        let rest = rest.trim_start().strip_prefix(':')?.trim_start();
        let name = rest
            .split_once(" - ")
            .map_or(rest, |(_driver, name)| name)
            .trim();
        Some(Card {
            index,
            id: id.trim().to_string(),
            name: name.to_string(),
        })
    }

    /// `None` for a capture PCM or a file without the expected keys.
    pub(super) fn parse_pcm_info(text: &str) -> Option<PcmDevice> {
        let mut card = None;
        let mut device = None;
        let mut name = None;
        let mut playback = false;
        for line in text.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "card" => card = value.parse::<i32>().ok(),
                "device" => device = value.parse::<i32>().ok(),
                "stream" => playback = value == "PLAYBACK",
                "name" => name = Some(value.to_string()),
                _ => {}
            }
        }
        if !playback {
            return None;
        }
        Some(PcmDevice {
            card: card?,
            device: device?,
            name: name.filter(|name| !name.is_empty())?,
        })
    }

    /// Which `hw:` PCM the stored output device means: exact card name, then
    /// card id, then the first card with a playback PCM (which is ALSA's own
    /// meaning of `hw:`). `None` when there is nothing to open.
    pub(super) fn pick_pcm(
        cards: &[Card],
        pcms: &[PcmDevice],
        wanted: Option<&str>,
    ) -> Option<Target> {
        let wanted = wanted.map(str::trim).filter(|name| !name.is_empty());
        // A PCM named directly (`hw:CARD=NVidia,DEV=7`) is taken as written:
        // that is how a receiver port that is not a card's first PCM is
        // selected. A name that does not open reports ALSA's own error.
        if let Some(name) = wanted.filter(|name| name.starts_with("hw:")) {
            let label = cards
                .iter()
                .find(|card| name.contains(&card.id))
                .map_or_else(|| name.to_string(), |card| format!("{} · {name}", card.name));
            return Some(Target {
                pcm: name.to_string(),
                label,
            });
        }
        let selected = wanted.and_then(|name| find_card(cards, name));
        let order: Vec<&Card> = match selected {
            Some(card) => vec![card],
            None => cards.iter().collect(),
        };
        for card in order {
            let mut mine: Vec<&PcmDevice> = pcms.iter().filter(|pcm| pcm.card == card.index).collect();
            mine.sort_by_key(|pcm| pcm.device);
            if let Some(pcm) = mine.first() {
                return Some(Target {
                    pcm: format!("hw:CARD={},DEV={}", card.id, pcm.device),
                    label: format!("{} · {}", card.name, pcm.name),
                });
            }
        }
        None
    }

    /// cpal names a card by its long name (`HDA Intel PCH`), while ALSA's own
    /// names use the card id (`PCH`); both must land on the same card.
    fn find_card<'a>(cards: &'a [Card], wanted: &str) -> Option<&'a Card> {
        let lower = wanted.to_lowercase();
        cards
            .iter()
            .find(|card| card.name.eq_ignore_ascii_case(wanted))
            .or_else(|| {
                cards
                    .iter()
                    .find(|card| card.id.eq_ignore_ascii_case(wanted))
            })
            .or_else(|| {
                cards.iter().find(|card| {
                    let name = card.name.to_lowercase();
                    name.contains(&lower) || lower.contains(&name)
                })
            })
    }

    /// The ALSA topology, read once per playback (cards + their playback PCMs).
    pub(super) struct Topology {
        cards: Vec<Card>,
        pcms: Vec<PcmDevice>,
    }

    impl Topology {
        pub(super) fn read() -> Self {
            let cards = read_cards();
            let mut pcms = Vec::new();
            for card in &cards {
                pcms.extend(read_pcms(card.index));
            }
            Self { cards, pcms }
        }

        pub(super) fn target(&self, wanted: Option<&str>) -> Option<Target> {
            pick_pcm(&self.cards, &self.pcms, wanted)
        }
    }

    fn read_cards() -> Vec<Card> {
        std::fs::read_to_string("/proc/asound/cards")
            .map(|text| parse_cards(&text))
            .unwrap_or_default()
    }

    /// Playback PCMs of one card. Device numbers are not contiguous (the NVidia
    /// card has 3, 7, 8 and 9), so `/proc` is scanned instead of guessed.
    fn read_pcms(card: i32) -> Vec<PcmDevice> {
        (0..32)
            .filter_map(|device| {
                let path = format!("/proc/asound/card{card}/pcm{device}p/info");
                parse_pcm_info(&std::fs::read_to_string(path).ok()?)
            })
            .collect()
    }

    // ---- the hardware PCM ---------------------------------------------------

    /// An open `hw:` PCM. One thread owns it at a time (opened on the command
    /// thread, moved into the writer), and libasound keeps no thread-bound
    /// state in the handle, so handing it over is sound.
    pub(super) struct Pcm {
        handle: *mut c_void,
    }

    unsafe impl Send for Pcm {}

    impl Drop for Pcm {
        fn drop(&mut self) {
            unsafe { ffi::snd_pcm_close(self.handle) };
        }
    }

    /// The usual music rates we ask a `hw:` device about: ALSA reports rates as
    /// a discrete list, so asking is how we learn what it advertises.
    const PROBE_RATES: [u32; 13] = [
        8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
        352_800, 384_000,
    ];

    fn advertised_rates(pcm: &Pcm, params: *mut c_void) -> Vec<u32> {
        PROBE_RATES
            .into_iter()
            .filter(|rate| unsafe { ffi::snd_pcm_hw_params_test_rate(pcm.handle, params, *rate, 0) } == 0)
            .collect()
    }

    /// Open the device with the file's own rate, depth and channel count,
    /// through no plug layer. The applied rate is read back, so the status line
    /// reports the device and not our intention.
    pub(super) fn open_pcm(
        target: &Target,
        rate: u32,
        format: SampleFormat,
        channels: u16,
    ) -> Result<(Pcm, u32), String> {
        let name = CString::new(target.pcm.as_str())
            .map_err(|_| "exclusive mode: invalid ALSA PCM name".to_string())?;
        let mut handle: *mut c_void = std::ptr::null_mut();
        let code = unsafe { ffi::snd_pcm_open(&mut handle, name.as_ptr(), ffi::STREAM_PLAYBACK, 0) };
        if code < 0 {
            return Err(open_error(&target.pcm, code));
        }
        let pcm = Pcm { handle };
        let mut params: *mut c_void = std::ptr::null_mut();
        check(
            unsafe { ffi::snd_pcm_hw_params_malloc(&mut params) },
            "exclusive mode: allocating the hardware parameters",
        )?;
        let configured = configure(&pcm, params, rate, format, channels);
        unsafe { ffi::snd_pcm_hw_params_free(params) };
        let applied = configured?;
        check(
            unsafe { ffi::snd_pcm_prepare(pcm.handle) },
            "exclusive mode: preparing the device",
        )?;
        Ok((pcm, applied))
    }

    fn configure(
        pcm: &Pcm,
        params: *mut c_void,
        rate: u32,
        format: SampleFormat,
        channels: u16,
    ) -> Result<u32, String> {
        // Order matters in ALSA: access, then format, then channels, then rate.
        check(
            unsafe { ffi::snd_pcm_hw_params_any(pcm.handle, params) },
            "exclusive mode: reading the hardware parameters",
        )?;
        check(
            unsafe {
                ffi::snd_pcm_hw_params_set_access(pcm.handle, params, ffi::ACCESS_RW_INTERLEAVED)
            },
            "exclusive mode: the device does not accept interleaved access",
        )?;
        check(
            unsafe { ffi::snd_pcm_hw_params_set_format(pcm.handle, params, format.alsa()) },
            &format!(
                "exclusive mode: the device does not accept {} samples",
                format.name()
            ),
        )?;
        check(
            unsafe {
                ffi::snd_pcm_hw_params_set_channels(pcm.handle, params, u32::from(channels))
            },
            &format!(
                "exclusive mode: the device does not accept {channels} channel{}",
                if channels == 1 { "" } else { "s" }
            ),
        )?;
        let advertised = advertised_rates(pcm, params);
        check_rate(&advertised, rate)?;
        check(
            unsafe { ffi::snd_pcm_hw_params_set_rate(pcm.handle, params, rate, 0) },
            &format!("exclusive mode: the device refuses {rate} Hz"),
        )?;
        check(
            unsafe { ffi::snd_pcm_hw_params(pcm.handle, params) },
            "exclusive mode: applying the hardware parameters",
        )?;
        let mut applied: c_uint = 0;
        check(
            unsafe { ffi::snd_pcm_hw_params_get_rate(params, &mut applied, std::ptr::null_mut()) },
            "exclusive mode: reading the applied rate",
        )?;
        Ok(applied)
    }

    /// S11b: honour the file's channel count when the device accepts it, and
    /// fold down otherwise. Never a truncation, and never a guess.
    pub(super) fn channel_plan(file_channels: u16, device_takes_them: bool) -> (u16, super::Mixing) {
        if file_channels <= CHANNELS {
            (CHANNELS, super::Mixing::Direct)
        } else if device_takes_them {
            (file_channels, super::Mixing::Direct)
        } else {
            (CHANNELS, super::Mixing::Downmix)
        }
    }

    /// The channel positions ALSA must report for the interleaved order the
    /// files already have: FL FR FC LFE (RL RR | SL SR).
    ///
    /// `SND_CHMAP_FL`=3, `FR`=4, `RL`=5, `RR`=6, `FC`=7, `LFE`=8, `SL`=9,
    /// `SR`=10. Surrounds may be labelled back or side: both are the same two
    /// channels of the stream.
    /// What the device's own channel map says about the standard order (S11b).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum ChannelMap {
        /// The device declares the order the files already have.
        Standard,
        /// The device declares nothing (`SND_CHMAP_UNKNOWN`, which is what an
        /// HDMI PCM without a receiver's ELD reports). The standard order is
        /// then the only documented one, and is the order ALSA defines for
        /// these PCMs.
        Unknown,
        /// The device declares a different order: writing ours would send the
        /// audio to the wrong speakers.
        Mismatch,
    }

    pub(super) fn channel_map_verdict(positions: &[u32], channels: u16) -> ChannelMap {
        if positions.len() < usize::from(channels) {
            return ChannelMap::Unknown;
        }
        let declared = &positions[..usize::from(channels)];
        let unknown = 0; // SND_CHMAP_UNKNOWN
        if declared.iter().all(|position| *position == unknown) {
            return ChannelMap::Unknown;
        }
        if channel_map_matches(positions, channels) {
            ChannelMap::Standard
        } else {
            ChannelMap::Mismatch
        }
    }

    pub(super) fn channel_map_matches(positions: &[u32], channels: u16) -> bool {
        const FL: u32 = 3;
        const FR: u32 = 4;
        const RL: u32 = 5;
        const RR: u32 = 6;
        const FC: u32 = 7;
        const LFE: u32 = 8;
        const SL: u32 = 9;
        const SR: u32 = 10;
        if positions.len() < usize::from(channels) {
            return false;
        }
        match channels {
            1 => matches!(positions[0], 3 | 2),
            2 => positions[..2] == [FL, FR],
            3 => positions[..3] == [FL, FR, FC],
            4 => positions[..2] == [FL, FR] && matches!(positions[2], RL | SL)
                && matches!(positions[3], RR | SR),
            5 => positions[..3] == [FL, FR, FC]
                && matches!(positions[3], RL | SL)
                && matches!(positions[4], RR | SR),
            6 => {
                positions[..4] == [FL, FR, FC, LFE]
                    && matches!(positions[4], RL | SL)
                    && matches!(positions[5], RR | SR)
            }
            8 => {
                positions[..4] == [FL, FR, FC, LFE]
                    && positions[4..8] == [RL, RR, SL, SR]
            }
            _ => false,
        }
    }

    /// The device's own channel map, when it reports one. `None` means ALSA has
    /// no map for this PCM, in which case the standard order is the only
    /// documented one (and is what every file uses).
    pub(super) fn read_chmap(pcm: &Pcm) -> Option<Vec<u32>> {
        let map = unsafe { ffi::snd_pcm_get_chmap(pcm.handle) };
        if map.is_null() {
            return None;
        }
        let channels = unsafe { (*map).channels } as usize;
        // snd_pcm_chmap_t is { unsigned int channels; unsigned int pos[]; }.
        let positions = unsafe {
            std::slice::from_raw_parts((map as *const u32).add(1), channels.min(32))
        };
        Some(positions.to_vec())
    }

    /// Ask the device whether it takes this many channels at this rate and
    /// depth, without applying anything: the hw_params snapshot answers it.
    pub(super) fn device_accepts(
        target: &Target,
        rate: u32,
        format: SampleFormat,
        channels: u16,
    ) -> Result<bool, String> {
        let pcm = open_raw(target)?;
        let mut params: *mut c_void = std::ptr::null_mut();
        check(
            unsafe { ffi::snd_pcm_hw_params_malloc(&mut params) },
            "exclusive mode: allocating the hardware parameters",
        )?;
        let answer = (|| -> Result<bool, String> {
            check(
                unsafe { ffi::snd_pcm_hw_params_any(pcm.handle, params) },
                "exclusive mode: reading the hardware parameters",
            )?;
            check(
                unsafe {
                    ffi::snd_pcm_hw_params_set_access(
                        pcm.handle,
                        params,
                        ffi::ACCESS_RW_INTERLEAVED,
                    )
                },
                "exclusive mode: the device does not accept interleaved access",
            )?;
            if unsafe { ffi::snd_pcm_hw_params_set_format(pcm.handle, params, format.alsa()) } < 0 {
                return Ok(false);
            }
            let takes_channels = unsafe {
                ffi::snd_pcm_hw_params_test_channels(pcm.handle, params, u32::from(channels))
            } == 0;
            let rates = advertised_rates(&pcm, params);
            Ok(takes_channels && rates.contains(&rate))
        })();
        unsafe { ffi::snd_pcm_hw_params_free(params) };
        answer
    }

    /// S11c: does this device advertise IEC 958 subframes? Only then can an
    /// AC-3/DTS bitstream reach a receiver; anything else is decoded to PCM.
    pub(super) fn iec958_offered(target: &Target) -> Result<bool, String> {
        let pcm = open_raw(target)?;
        let mut params: *mut c_void = std::ptr::null_mut();
        check(
            unsafe { ffi::snd_pcm_hw_params_malloc(&mut params) },
            "exclusive mode: allocating the hardware parameters",
        )?;
        let answer = unsafe {
            let any = ffi::snd_pcm_hw_params_any(pcm.handle, params);
            any >= 0
                && ffi::snd_pcm_hw_params_test_format(pcm.handle, params, IEC958_SUBFRAME_LE) == 0
        };
        unsafe { ffi::snd_pcm_hw_params_free(params) };
        Ok(answer)
    }

    /// Open the PCM for a bitstream: IEC 958 subframes, two subframe channels,
    /// the coded stream's own rate. No PCM formatting happens anywhere.
    pub(super) fn open_iec958(target: &Target, rate: u32) -> Result<(Pcm, u32), String> {
        let pcm = open_raw(target)?;
        let mut params: *mut c_void = std::ptr::null_mut();
        check(
            unsafe { ffi::snd_pcm_hw_params_malloc(&mut params) },
            "exclusive mode: allocating the hardware parameters",
        )?;
        let configured = (|| -> Result<u32, String> {
            check(
                unsafe { ffi::snd_pcm_hw_params_any(pcm.handle, params) },
                "exclusive mode: reading the hardware parameters",
            )?;
            check(
                unsafe {
                    ffi::snd_pcm_hw_params_set_access(
                        pcm.handle,
                        params,
                        ffi::ACCESS_RW_INTERLEAVED,
                    )
                },
                "exclusive mode: the device does not accept interleaved access",
            )?;
            check(
                unsafe {
                    ffi::snd_pcm_hw_params_set_format(
                        pcm.handle,
                        params,
                        IEC958_SUBFRAME_LE,
                    )
                },
                "exclusive mode: the device does not accept IEC 958 subframes",
            )?;
            check(
                unsafe {
                    ffi::snd_pcm_hw_params_set_channels(
                        pcm.handle,
                        params,
                        u32::from(CHANNELS),
                    )
                },
                "exclusive mode: the device does not accept 2 channels",
            )?;
            let advertised = advertised_rates(&pcm, params);
            check_rate(&advertised, rate)?;
            check(
                unsafe { ffi::snd_pcm_hw_params_set_rate(pcm.handle, params, rate, 0) },
                &format!("exclusive mode: the device refuses {rate} Hz"),
            )?;
            check(
                unsafe { ffi::snd_pcm_hw_params(pcm.handle, params) },
                "exclusive mode: applying the hardware parameters",
            )?;
            let mut applied: c_uint = 0;
            check(
                unsafe {
                    ffi::snd_pcm_hw_params_get_rate(params, &mut applied, std::ptr::null_mut())
                },
                "exclusive mode: reading the applied rate",
            )?;
            Ok(applied)
        })();
        unsafe { ffi::snd_pcm_hw_params_free(params) };
        let applied = configured?;
        check(
            unsafe { ffi::snd_pcm_prepare(pcm.handle) },
            "exclusive mode: preparing the device",
        )?;
        Ok((pcm, applied))
    }

    /// Open the PCM handle only: the probes above configure a throwaway
    /// hw_params snapshot and never touch what is playing.
    fn open_raw(target: &Target) -> Result<Pcm, String> {
        let name = CString::new(target.pcm.as_str())
            .map_err(|_| "exclusive mode: invalid ALSA PCM name".to_string())?;
        let mut handle: *mut c_void = std::ptr::null_mut();
        let code = unsafe { ffi::snd_pcm_open(&mut handle, name.as_ptr(), ffi::STREAM_PLAYBACK, 0) };
        if code < 0 {
            return Err(open_error(&target.pcm, code));
        }
        Ok(Pcm { handle })
    }

    /// A busy device is the case S10c exists for: the app must say who has it
    /// and how to get back to sound, never leave the user with silence.
    fn open_error(pcm: &str, code: c_int) -> String {
        if code == -EBUSY {
            format!(
                "exclusive mode: {pcm} is busy — PipeWire or another application is holding the device. G-Music does not suspend PipeWire for you; switch exclusive mode off to keep playing in shared mode"
            )
        } else {
            format!("exclusive mode: cannot open {pcm}: {}", ffi::message(code))
        }
    }

    // ---- the writer thread --------------------------------------------------

    /// Live controls for the thread that owns the PCM. Atomics instead of
    /// messages: pause/stop must never block the UI thread behind the audio.
    #[derive(Default)]
    pub(super) struct Control {
        paused: AtomicBool,
        stopping: AtomicBool,
        finished: AtomicBool,
        pos_ms: AtomicU64,
        seek: Mutex<Option<u64>>,
    }

    impl Control {
        pub(super) fn pause(&self) {
            self.paused.store(true, Ordering::SeqCst);
        }

        pub(super) fn resume(&self) {
            self.paused.store(false, Ordering::SeqCst);
        }

        pub(super) fn is_paused(&self) -> bool {
            self.paused.load(Ordering::SeqCst)
        }

        pub(super) fn stop(&self) {
            self.stopping.store(true, Ordering::SeqCst);
        }

        pub(super) fn seek(&self, ms: u64) {
            *self
                .seek
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(ms);
        }

        pub(super) fn position_ms(&self) -> u64 {
            self.pos_ms.load(Ordering::SeqCst)
        }

        /// True once the writer returned: the PCM is closed and the format no
        /// longer describes anything.
        pub(super) fn is_finished(&self) -> bool {
            self.finished.load(Ordering::SeqCst)
        }

        fn set_position(&self, ms: u64) {
            self.pos_ms.store(ms, Ordering::SeqCst);
        }

        fn stopping(&self) -> bool {
            self.stopping.load(Ordering::SeqCst)
        }

        fn take_seek(&self) -> Option<u64> {
            self.seek
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
        }

        fn finish(&self) {
            self.finished.store(true, Ordering::SeqCst);
        }
    }

    /// Signals that the writer returned, so the drop side never waits forever.
    struct ClosedOnDrop(std::sync::mpsc::Sender<()>);

    impl Drop for ClosedOnDrop {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    /// One live exclusive playback. Dropping it stops the writer and closes the
    /// PCM before the next track can try to open the same device.
    pub(super) struct Session {
        pub(super) control: Arc<Control>,
        pub(super) format: super::StreamFormat,
        thread: Option<std::thread::JoinHandle<()>>,
        closed: Option<std::sync::mpsc::Receiver<()>>,
    }

    impl Session {
        pub(super) fn new(
            control: Arc<Control>,
            format: super::StreamFormat,
            (thread, closed): (std::thread::JoinHandle<()>, std::sync::mpsc::Receiver<()>),
        ) -> Self {
            Self {
                control,
                format,
                thread: Some(thread),
                closed: Some(closed),
            }
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.control.stop();
            // Bounded wait: a device that stopped answering (unplugged HDMI,
            // dead driver) must not hang the command that is closing the stream.
            if let Some(closed) = self.closed.take() {
                let _ = closed.recv_timeout(Duration::from_secs(2));
            }
            // The writer returned, so joining cannot block any more.
            if self.control.is_finished()
                && let Some(thread) = self.thread.take()
            {
                let _ = thread.join();
            }
        }
    }

    enum Outcome {
        Finished,
        Stopped,
        Failed(String),
    }

    /// f32 → i16 with the decoder's own scale (÷ 2^15), so a 16-bit source
    /// round-trips to the identical integer. Not a gain stage: no dithering and
    /// no clamp beyond what the format can hold.
    pub(super) fn to_i16(sample: f32) -> i16 {
        (sample.clamp(-1.0, 1.0) * 32_768.0)
            .round()
            .clamp(-32_768.0, 32_767.0) as i16
    }

    /// f32 → i32 for the 24-bit container: 24-bit integers are exact in f32 and
    /// × 2^31 is a power-of-two scale, so the original integers come back out.
    pub(super) fn to_i32(sample: f32) -> i32 {
        (sample.clamp(-1.0, 1.0) * 2_147_483_648.0)
            .round()
            .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32
    }

    /// Fill one period of interleaved output frames from the decoder. Mono is
    /// duplicated (same sample in both channels, nothing scaled); a source with
    /// more channels than the device is refused before we get here.
    pub(super) fn fill<S: Iterator<Item = f32>>(
        source: &mut S,
        out: &mut [f32],
        source_channels: usize,
        out_channels: usize,
    ) -> usize {
        let capacity = out.len() / out_channels;
        let mut frames = 0;
        while frames < capacity {
            let start = frames * out_channels;
            if source_channels == out_channels {
                for index in 0..out_channels {
                    match source.next() {
                        Some(sample) => out[start + index] = sample,
                        // A partial frame is not a frame: drop it, as the
                        // decoder's own padding would.
                        None => return frames,
                    }
                }
            } else {
                match source.next() {
                    Some(sample) => out[start..start + out_channels].fill(sample),
                    None => return frames,
                }
            }
            frames += 1;
        }
        frames
    }

    /// Convert one period and push it into the device, recovering from the
    /// underruns ALSA reports (a pause empties the buffer by design).
    fn write_all(
        pcm: &Pcm,
        samples: &[f32],
        format: SampleFormat,
        channels: u16,
        buffer: &mut Vec<u8>,
    ) -> Result<(), String> {
        buffer.clear();
        match format {
            SampleFormat::I16 => {
                for sample in samples {
                    buffer.extend_from_slice(&to_i16(*sample).to_le_bytes());
                }
            }
            SampleFormat::I32 => {
                for sample in samples {
                    buffer.extend_from_slice(&to_i32(*sample).to_le_bytes());
                }
            }
        }
        let frame_bytes = format.bytes_per_sample() * usize::from(channels.max(1));
        let total = buffer.len() / frame_bytes;
        let mut offset = 0usize;
        let mut recoveries = 0u8;
        while offset < total {
            let remaining = (total - offset) as c_ulong;
            let pointer = unsafe { buffer.as_ptr().add(offset * frame_bytes) } as *const c_void;
            let written = unsafe { ffi::snd_pcm_writei(pcm.handle, pointer, remaining) };
            if written > 0 {
                offset += written as usize;
                continue;
            }
            recoveries += 1;
            let reason = format!(
                "exclusive mode: writing to the device failed: {}",
                ffi::message(written as c_int)
            );
            if recoveries > 3 {
                return Err(reason);
            }
            if unsafe { ffi::snd_pcm_recover(pcm.handle, written as c_int, 1) } < 0 {
                return Err(reason);
            }
        }
        Ok(())
    }

    fn run<S: Source<Item = f32>>(
        pcm: &Pcm,
        plan: &Plan,
        source: &mut S,
        source_channels: usize,
        control: &Control,
        tick: &dyn Fn(u64),
    ) -> Outcome {
        let channels = usize::from(plan.channels.max(1));
        let rate = u64::from(plan.sample_rate.max(1));
        let mut samples = vec![0.0f32; PERIOD_FRAMES * channels];
        let mut bytes: Vec<u8> = Vec::with_capacity(samples.len() * plan.sample_format.bytes_per_sample());
        let mut written: u64 = 0;
        let mut last_tick = Instant::now();
        // error-path-audit: bounded — one period per iteration and the first
        // failed device write returns `Outcome::Failed`, so a dead device ends
        // the loop; `write_all` recovers from at most three underruns.
        loop {
            if control.stopping() {
                unsafe { ffi::snd_pcm_drop(pcm.handle) };
                return Outcome::Stopped;
            }
            if let Some(position) = control.take_seek() {
                if let Err(error) = source.try_seek(Duration::from_millis(position)) {
                    return Outcome::Failed(format!("exclusive mode: seek failed: {error}"));
                }
                // The device still holds audio from the old position.
                unsafe { ffi::snd_pcm_drop(pcm.handle) };
                if let Err(error) = check(
                    unsafe { ffi::snd_pcm_prepare(pcm.handle) },
                    "exclusive mode: preparing the device after a seek",
                ) {
                    return Outcome::Failed(error);
                }
                written = position.saturating_mul(rate) / 1000;
                control.set_position(position);
            }
            if control.is_paused() {
                if last_tick.elapsed() >= Duration::from_millis(250) {
                    tick(control.position_ms());
                    last_tick = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(15));
                continue;
            }
            let frames = fill(source, &mut samples, source_channels, channels);
            if frames == 0 {
                // Everything is written: let the device play its buffer out.
                unsafe { ffi::snd_pcm_drain(pcm.handle) };
                tick(control.position_ms());
                return Outcome::Finished;
            }
            if let Err(error) = write_all(
                pcm,
                &samples[..frames * channels],
                plan.sample_format,
                plan.channels,
                &mut bytes,
            ) {
                return Outcome::Failed(error);
            }
            written += frames as u64;
            control.set_position(written * 1000 / rate);
            if last_tick.elapsed() >= Duration::from_millis(250) {
                tick(control.position_ms());
                last_tick = Instant::now();
            }
        }
    }

    /// Write the prepared source into the hardware PCM until it ends or is
    /// stopped. One thread owns the handle for the whole track: no mixer, no
    /// resampler, no volume stage between the decoder and the device.
    #[allow(clippy::too_many_arguments)] // pcm + plan + prepare + control + 3 callbacks
    pub(super) fn spawn_writer<F, S, X, E, T>(
        pcm: Pcm,
        plan: Plan,
        prepare: F,
        control: Arc<Control>,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) -> (std::thread::JoinHandle<()>, std::sync::mpsc::Receiver<()>)
    where
        F: FnOnce() -> Result<(S, Option<std::path::PathBuf>), String> + Send + 'static,
        S: Source<Item = f32> + Send + 'static,
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        let (closed_tx, closed_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // Every exit path (finish, stop, failure) closes the PCM and then
            // signals, so `Session::drop` can wait with a timeout.
            let _closed = ClosedOnDrop(closed_tx);
            let (mut source, temp) = match prepare() {
                Ok(prepared) => prepared,
                Err(error) => {
                    control.finish();
                    on_error(error);
                    return;
                }
            };
            // The header decided the format; the decoder has the last word. A
            // mismatch is an error, never a silent resample.
            let decoded_rate = source.sample_rate();
            let source_channels = source.channels();
            let plan_channels = plan.channels.max(1);
            let mixing = super::mixing_for(source_channels, plan_channels);
            let outcome = if decoded_rate != plan.sample_rate {
                Outcome::Failed(format!(
                    "exclusive mode: the decoder reports {decoded_rate} Hz but the file declares {} Hz — refusing to resample",
                    plan.sample_rate
                ))
            } else if mixing == super::Mixing::Downmix {
                // S11a: more channels than the device took, so they are folded
                // down here instead of being truncated.
                eprintln!(
                    "[player] downmix: {source_channels} ch ({}) -> {plan_channels} ch stereo",
                    super::decode::layout_name(source_channels)
                );
                let mut adapted = super::AdaptedSource::Downmix(
                    super::StereoDownmix::new(source),
                );
                run(&pcm, &plan, &mut adapted, 2, &control, &on_tick)
            } else if usize::from(source_channels) != usize::from(plan_channels)
                && source_channels != 1
            {
                // The header promised a layout the decoder did not deliver: do
                // not guess a channel map, report it.
                Outcome::Failed(format!(
                    "exclusive mode: the decoder reports {source_channels} channels but the file declares {plan_channels} — refusing to guess the channel map"
                ))
            } else {
                run(
                    &pcm,
                    &plan,
                    &mut source,
                    usize::from(source_channels.max(1)),
                    &control,
                    &on_tick,
                )
            };
            if let Some(temp) = temp {
                // Remove the transcoded intermediate after playback.
                std::fs::remove_file(temp).ok();
            }
            control.finish();
            match outcome {
                Outcome::Finished => on_finish(),
                Outcome::Stopped => {}
                Outcome::Failed(error) => on_error(error),
            }
        });
        (thread, closed_rx)
    }

    /// Push IEC 958 subframes into the device.
    fn write_subframes(pcm: &Pcm, words: &[u32], buffer: &mut Vec<u8>) -> Result<(), String> {
        buffer.clear();
        for word in words {
            buffer.extend_from_slice(&word.to_le_bytes());
        }
        // Two subframes (left, right) are one frame.
        let total = words.len() / 2;
        let frame_bytes = 8usize;
        let mut offset = 0usize;
        let mut recoveries = 0u8;
        while offset < total {
            let remaining = (total - offset) as c_ulong;
            let pointer = unsafe { buffer.as_ptr().add(offset * frame_bytes) } as *const c_void;
            let written = unsafe { ffi::snd_pcm_writei(pcm.handle, pointer, remaining) };
            if written > 0 {
                offset += written as usize;
                continue;
            }
            recoveries += 1;
            let reason = format!(
                "exclusive mode: writing to the device failed: {}",
                ffi::message(written as c_int)
            );
            if recoveries > 3 || unsafe { ffi::snd_pcm_recover(pcm.handle, written as c_int, 1) } < 0
            {
                return Err(reason);
            }
        }
        Ok(())
    }

    /// Read up to a full buffer, stopping at end of file (a partial read at the
    /// end is reported, not padded).
    fn read_some(reader: &mut impl std::io::Read, buffer: &mut [u8]) -> Result<usize, String> {
        let mut filled = 0usize;
        while filled < buffer.len() {
            match reader.read(&mut buffer[filled..]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) => return Err(format!("exclusive mode: cannot read the file: {error}")),
            }
        }
        Ok(filled)
    }

    /// Write a coded bitstream (AC-3/DTS) into an IEC 958 PCM as IEC 61937
    /// bursts: one burst per coded frame, padded to that frame's own period.
    /// No decoder, no resampler, no volume stage — the bytes a receiver sees
    /// are the file's own.
    #[allow(clippy::too_many_arguments)] // pcm + rate + path + codec + control + 3 callbacks
    pub(super) fn spawn_passthrough_writer<X, E, T>(
        pcm: Pcm,
        sample_rate: u32,
        path: String,
        codec: super::decode::passthrough::Codec,
        control: Arc<Control>,
        on_finish: X,
        on_error: E,
        on_tick: T,
    ) -> (std::thread::JoinHandle<()>, std::sync::mpsc::Receiver<()>)
    where
        X: FnOnce() + Send + 'static,
        E: FnOnce(String) + Send + 'static,
        T: Fn(u64) + Send + 'static,
    {
        let (closed_tx, closed_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _closed = ClosedOnDrop(closed_tx);
            let outcome = (|| -> Outcome {
                let file = match std::fs::File::open(&path) {
                    Ok(file) => file,
                    Err(error) => {
                        return Outcome::Failed(format!(
                            "exclusive mode: cannot open the bitstream ({error})"
                        ));
                    }
                };
                let mut reader = std::io::BufReader::new(file);
                let mut buffer: Vec<u8> = Vec::new();
                let mut written: u64 = 0;
                let mut last_tick = Instant::now();
                // error-path-audit: bounded — one burst per iteration, and every
                // failure (read, frame, device write) returns `Outcome::Failed`,
                // so a dead device ends the loop instead of being retried. The
                // seek refusal inside is bounded by `note_ignored_seek`.
                loop {
                    if control.stopping() {
                        unsafe { ffi::snd_pcm_drop(pcm.handle) };
                        return Outcome::Stopped;
                    }
                    // A coded bitstream cannot be repositioned in place: the
                    // receiver locks onto the next burst instead. One line per
                    // process, however often the seek bar is dragged.
                    if super::note_ignored_seek(control.take_seek()) {
                        eprintln!(
                            "[player] passthrough: seek ignored — a coded bitstream cannot be repositioned in place"
                        );
                    }
                    if control.is_paused() {
                        if last_tick.elapsed() >= Duration::from_millis(250) {
                            on_tick(control.position_ms());
                            last_tick = Instant::now();
                        }
                        std::thread::sleep(Duration::from_millis(15));
                        continue;
                    }
                    let mut head = [0u8; 16];
                    let read = match read_some(&mut reader, &mut head) {
                        Ok(read) => read,
                        Err(error) => return Outcome::Failed(error),
                    };
                    if read == 0 {
                        return Outcome::Finished;
                    }
                    if read < 12 {
                        // A trailing fragment is not a frame: stop, do not pad.
                        return Outcome::Finished;
                    }
                    let Some(frame) = super::decode::passthrough::frame(&head[..read], codec)
                    else {
                        return Outcome::Failed(format!(
                            "exclusive mode: unrecognised {} frame in the bitstream",
                            codec.name()
                        ));
                    };
                    if frame.sample_rate != sample_rate {
                        return Outcome::Failed(format!(
                            "exclusive mode: the bitstream is {} Hz but the device was opened at {sample_rate} Hz — refusing to resample",
                            frame.sample_rate
                        ));
                    }
                    if frame.bytes < read {
                        return Outcome::Failed(
                            "exclusive mode: the bitstream frame is shorter than its own header"
                                .to_string(),
                        );
                    }
                    let mut payload = vec![0u8; frame.bytes];
                    payload[..read].copy_from_slice(&head[..read]);
                    let filled = match read_some(&mut reader, &mut payload[read..]) {
                        Ok(filled) => filled,
                        Err(error) => return Outcome::Failed(error),
                    };
                    if filled != frame.bytes - read {
                        // A truncated final frame is not sent to the receiver.
                        return Outcome::Finished;
                    }
                    let words = super::decode::passthrough::iec958_words(&payload, frame, codec);
                    if let Err(error) = write_subframes(&pcm, &words, &mut buffer) {
                        return Outcome::Failed(error);
                    }
                    written += frame.samples as u64;
                    control.set_position(written * 1000 / u64::from(sample_rate.max(1)));
                    if last_tick.elapsed() >= Duration::from_millis(250) {
                        on_tick(control.position_ms());
                        last_tick = Instant::now();
                    }
                }
            })();
            control.finish();
            match outcome {
                Outcome::Finished => {
                    unsafe { ffi::snd_pcm_drain(pcm.handle) };
                    on_finish();
                }
                Outcome::Stopped => {}
                Outcome::Failed(error) => on_error(error),
            }
        });
        (thread, closed_rx)
    }
}

#[cfg(test)]
mod exclusive_tests {
    use super::exclusive::*;

    #[test]
    fn sixteen_bit_goes_out_as_s16_and_twenty_four_bit_as_s32() {
        assert_eq!(sample_format_for_depth(Some(16), false), Ok(SampleFormat::I16));
        assert_eq!(sample_format_for_depth(Some(24), false), Ok(SampleFormat::I32));
        // 20-bit FLAC still needs the 32-bit container.
        assert_eq!(sample_format_for_depth(Some(20), false), Ok(SampleFormat::I32));
        // Lossy sources declare no depth: they decode to 16-bit-equivalent PCM.
        assert_eq!(sample_format_for_depth(None, false), Ok(SampleFormat::I16));
        assert_eq!(sample_format_for_depth(Some(0), false), Ok(SampleFormat::I16));
    }

    #[test]
    fn a_float_source_is_refused_instead_of_claimed_bit_perfect() {
        let error = sample_format_for_depth(Some(32), true)
            .expect_err("32-bit float must be refused");
        assert!(error.contains("float"), "{error}");
        let too_deep = sample_format_for_depth(Some(32), false)
            .expect_err("unproven 32-bit integer PCM is refused too");
        assert!(too_deep.contains("32"), "{too_deep}");
        assert_eq!(sample_format_for_depth(Some(24), true), Err(
            "exclusive mode: the file stores float samples; sending them as integer PCM would be a conversion, so it is refused — play it in shared mode".to_string()
        ));
    }

    #[test]
    fn a_rate_the_hardware_does_not_advertise_is_refused() {
        // The analog HDA card advertises 44100 and 48000; 96 kHz is not there.
        assert_eq!(check_rate(&[44_100, 48_000], 44_100), Ok(44_100));
        assert_eq!(check_rate(&[44_100, 48_000], 48_000), Ok(48_000));

        let error = check_rate(&[44_100, 48_000], 96_000).expect_err("96 kHz must be refused");
        assert!(error.contains("96000"), "the refused rate is named: {error}");
        assert!(error.contains("44100"), "the device's own list is named: {error}");
        assert!(error.contains("no resampling"), "{error}");

        // A device that answers nothing is not a device we assume anything about.
        assert!(check_rate(&[], 44_100).is_err());
    }

    #[test]
    fn parses_the_real_proc_card_list() {
        let text = " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n\
                    \x20                     HDA Intel PCH at 0xdf240000 irq 131\n\
                    \x20 1 [NVidia         ]: HDA-Intel - HDA NVidia\n\
                    \x20                     HDA NVidia at 0xdf080000 irq 17\n";
        assert_eq!(
            parse_cards(text),
            vec![
                Card { index: 0, id: "PCH".into(), name: "HDA Intel PCH".into() },
                Card { index: 1, id: "NVidia".into(), name: "HDA NVidia".into() },
            ]
        );
        assert!(parse_cards("").is_empty());
        // A second line ("HDA Intel PCH at 0x… irq 131") is not a card.
        assert_eq!(parse_cards(text).len(), 2);
    }

    #[test]
    fn parses_a_playback_pcm_and_ignores_capture() {
        let playback = "card: 1\ndevice: 3\nsubdevice: 0\nstream: PLAYBACK\n\
                        id: HDMI 0\nname: HDMI 0\nsubname: subdevice #0\n\
                        subdevices_count: 1\nsubdevices_avail: 1\n";
        assert_eq!(
            parse_pcm_info(playback),
            Some(PcmDevice { card: 1, device: 3, name: "HDMI 0".into() })
        );
        assert_eq!(parse_pcm_info(&playback.replace("PLAYBACK", "CAPTURE")), None);
        assert_eq!(parse_pcm_info("card: 0\n"), None);
    }

    #[test]
    fn integer_samples_round_trip_without_a_gain_stage() {
        assert_eq!(to_i16(0.0), 0);
        assert_eq!(to_i16(0.5), 16_384);
        assert_eq!(to_i16(-0.5), -16_384);
        // The decoder scales i16 by 1/2^15, so the inverse is the same integer
        // (a 16-bit source reaches the device untouched).
        assert_eq!(to_i16(32_767.0 / 32_768.0), 32_767);
        assert_eq!(to_i16(1.0), 32_767, "clamped to what s16 can hold");
        assert_eq!(to_i16(-1.0), -32_768);
        // 24-bit samples live left-justified in s32: × 2^31 is exact in f32.
        assert_eq!(to_i32(0.5), 1_073_741_824);
        assert_eq!(to_i32(-1.0), -2_147_483_648);
        assert_eq!(to_i32(1.0), 2_147_483_647);
    }

    #[test]
    fn mono_is_duplicated_into_stereo_and_a_partial_frame_is_dropped() {
        let mut mono = [0.25f32, 0.5].into_iter();
        let mut out = [0.0f32; 4];
        assert_eq!(fill(&mut mono, &mut out, 1, 2), 2);
        assert_eq!(out, [0.25, 0.25, 0.5, 0.5]);

        // Three and a half frames: the half frame is never written out as zeros.
        let mut stereo = [0.1f32, -0.1, 0.2, -0.2, 0.3].into_iter();
        let mut out = [0.0f32; 4];
        assert_eq!(fill(&mut stereo, &mut out, 2, 2), 2);
        assert_eq!(out, [0.1, -0.1, 0.2, -0.2]);
    }

    fn wav_header(format_tag: u16, extensible_subformat: Option<u16>) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        let size: u32 = if extensible_subformat.is_some() { 40 } else { 16 };
        bytes.extend_from_slice(&size.to_le_bytes());
        bytes.extend_from_slice(&format_tag.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&44_100u32.to_le_bytes());
        bytes.extend_from_slice(&176_400u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        if let Some(subformat) = extensible_subformat {
            bytes.extend_from_slice(&22u16.to_le_bytes()); // cbSize
            bytes.extend_from_slice(&32u16.to_le_bytes()); // wValidBitsPerSample
            bytes.extend_from_slice(&3u32.to_le_bytes()); // dwChannelMask
            bytes.extend_from_slice(&subformat.to_le_bytes()); // SubFormat GUID
            bytes.extend_from_slice(&[0u8; 14]);
        }
        bytes
    }

    #[test]
    fn float_containers_are_recognised_from_their_own_header() {
        // Integer PCM (tag 1) and 32-bit integer are not float.
        assert!(!float_pcm_header(&wav_header(1, None)));
        // IEEE float, plain and inside WAVE_FORMAT_EXTENSIBLE.
        assert!(float_pcm_header(&wav_header(3, None)));
        assert!(float_pcm_header(&wav_header(0xFFFE, Some(3))));
        assert!(!float_pcm_header(&wav_header(0xFFFE, Some(1))));

        // AIFF-C with a float compression type; plain AIFF has no such field.
        let mut aifc = Vec::new();
        aifc.extend_from_slice(b"FORM");
        aifc.extend_from_slice(&0u32.to_be_bytes());
        aifc.extend_from_slice(b"AIFC");
        aifc.extend_from_slice(b"COMM");
        aifc.extend_from_slice(&22u32.to_be_bytes());
        aifc.extend_from_slice(&2u16.to_be_bytes());
        aifc.extend_from_slice(&1_000u32.to_be_bytes());
        aifc.extend_from_slice(&16u16.to_be_bytes());
        aifc.extend_from_slice(&[0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
        aifc.extend_from_slice(b"fl32");
        assert!(float_pcm_header(&aifc));
        let plain = &aifc[..aifc.len() - 4];
        assert!(!float_pcm_header(plain), "plain AIFF is integer PCM");

        // CAF: lpcm plus kCAFLinearPCMFormatFlagIsFloat.
        let caff = |flags: u32| {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(b"caff");
            bytes.extend_from_slice(&1u16.to_be_bytes());
            bytes.extend_from_slice(&0u16.to_be_bytes());
            bytes.extend_from_slice(b"desc");
            bytes.extend_from_slice(&32i64.to_be_bytes());
            bytes.extend_from_slice(&44_100f64.to_be_bytes());
            bytes.extend_from_slice(b"lpcm");
            bytes.extend_from_slice(&flags.to_be_bytes());
            bytes.extend_from_slice(&[0u8; 16]);
            bytes
        };
        assert!(float_pcm_header(&caff(1)));
        assert!(!float_pcm_header(&caff(0)), "signed 16-bit integer lpcm");

        // Containers that cannot store float never claim to.
        assert!(!float_pcm_header(b"fLaC\0\0\0\x22"));
        assert!(!float_pcm_header(b"ID3\x03"));
    }

    fn cards() -> Vec<Card> {
        vec![
            Card { index: 0, id: "PCH".into(), name: "HDA Intel PCH".into() },
            Card { index: 1, id: "NVidia".into(), name: "HDA NVidia".into() },
        ]
    }

    fn pcms() -> Vec<PcmDevice> {
        vec![
            PcmDevice { card: 0, device: 0, name: "ALC887-VD Analog".into() },
            PcmDevice { card: 1, device: 7, name: "HDMI 1".into() },
            PcmDevice { card: 1, device: 3, name: "HDMI 0".into() },
        ]
    }

    #[test]
    fn the_stored_device_selects_its_card_and_the_lowest_pcm_on_it() {
        let target = pick_pcm(&cards(), &pcms(), Some("HDA Intel PCH")).unwrap();
        assert_eq!(target.pcm, "hw:CARD=PCH,DEV=0");
        assert_eq!(target.label, "HDA Intel PCH · ALC887-VD Analog");

        // The HDMI card has no device 0: the first playback PCM it does have wins.
        let hdmi = pick_pcm(&cards(), &pcms(), Some("HDA NVidia")).unwrap();
        assert_eq!(hdmi.pcm, "hw:CARD=NVidia,DEV=3");
        // …and the ALSA card id selects the same card.
        assert_eq!(pick_pcm(&cards(), &pcms(), Some("NVidia")).unwrap(), hdmi);
    }

    #[test]
    fn the_file_channel_count_wins_only_when_the_device_takes_it() {
        use super::Mixing;
        // S11b: six channels when the device accepts them, the documented
        // downmix otherwise — never a truncation and never a mono/stereo guess.
        assert_eq!(channel_plan(6, true), (6, Mixing::Direct));
        assert_eq!(channel_plan(6, false), (2, Mixing::Downmix));
        assert_eq!(channel_plan(8, true), (8, Mixing::Direct));
        assert_eq!(channel_plan(8, false), (2, Mixing::Downmix));
        // A stereo or mono file is a stereo stream whatever the device takes.
        assert_eq!(channel_plan(2, true), (2, Mixing::Direct));
        assert_eq!(channel_plan(2, false), (2, Mixing::Direct));
        assert_eq!(channel_plan(1, false), (2, Mixing::Direct));
    }

    #[test]
    fn native_multichannel_requires_the_standard_channel_order() {
        // The order every file writes and HDMI expects: FL FR FC LFE RL RR.
        assert!(channel_map_matches(&[3, 4, 7, 8, 5, 6], 6));
        // Side surrounds are the same two stream channels with another label.
        assert!(channel_map_matches(&[3, 4, 7, 8, 9, 10], 6));
        // 7.1: FL FR FC LFE RL RR SL SR.
        assert!(channel_map_matches(&[3, 4, 7, 8, 5, 6, 9, 10], 8));
        assert!(channel_map_matches(&[3, 4], 2));
        // A swapped front pair, a centre/LFE swap or a short map would send the
        // audio to the wrong speakers, so they are refused.
        assert!(!channel_map_matches(&[4, 3, 7, 8, 5, 6], 6));
        assert!(!channel_map_matches(&[3, 4, 8, 7, 5, 6], 6));
        assert!(!channel_map_matches(&[3, 4, 7], 6), "a short map proves nothing");
        assert!(!channel_map_matches(&[3, 4, 7, 8, 5, 6], 8), "7.1 needs its surrounds");
    }

    #[test]
    fn an_undeclared_channel_map_is_not_a_mismatch() {
        // An HDMI PCM without a receiver's ELD reports every position UNKNOWN;
        // that is "nothing declared", so the standard order is written.
        assert_eq!(
            channel_map_verdict(&[0, 0, 0, 0, 0, 0], 6),
            ChannelMap::Unknown
        );
        assert_eq!(
            channel_map_verdict(&[3, 4, 7, 8, 5, 6], 6),
            ChannelMap::Standard
        );
        // A declared but different order is the one case we refuse.
        assert_eq!(
            channel_map_verdict(&[3, 4, 8, 7, 5, 6], 6),
            ChannelMap::Mismatch
        );
        // A map shorter than the stream proves nothing either way.
        assert_eq!(channel_map_verdict(&[3, 4, 7], 6), ChannelMap::Unknown);
    }

    #[test]
    fn a_directly_named_hw_pcm_is_taken_as_written() {
        // The receiver port is not a card's first PCM, so the stored selection
        // has to be able to name it.
        let target = pick_pcm(&cards(), &pcms(), Some("hw:CARD=NVidia,DEV=7")).unwrap();
        assert_eq!(target.pcm, "hw:CARD=NVidia,DEV=7");
        assert!(target.label.contains("HDA NVidia"), "{}", target.label);
    }

    #[test]
    fn an_unmappable_selection_falls_back_to_the_first_card() {
        // `default`/`pipewire` are not cards; a stale name is not one either.
        for wanted in [None, Some("default"), Some("pipewire"), Some("sysdefault:CARD=PCH")] {
            assert_eq!(
                pick_pcm(&cards(), &pcms(), wanted).map(|t| t.pcm),
                Some("hw:CARD=PCH,DEV=0".to_string()),
                "{wanted:?}"
            );
        }
        // The first card has no playback PCM: take the first that has one.
        let only_hdmi = vec![PcmDevice { card: 1, device: 3, name: "HDMI 0".into() }];
        assert_eq!(
            pick_pcm(&cards(), &only_hdmi, None).map(|t| t.pcm),
            Some("hw:CARD=NVidia,DEV=3".to_string())
        );
        // Nothing to open.
        assert_eq!(pick_pcm(&[], &[], None), None);
    }
}

/// The hardware proof, gated like the other field tests (`MBB_TEST_FLAC`): it
/// only runs when the machine is asked to, so CI and other boxes skip it.
///
/// ```text
/// GM_TEST_EXCLUSIVE_DEVICE='HDA NVidia' \
/// GM_TEST_EXCLUSIVE_BUSY_DEVICE='HDA Intel PCH' \
///   cargo test --lib exclusive_output_reaches_the_hardware -- --nocapture
/// ```
#[cfg(test)]
mod exclusive_field_tests {
    use super::exclusive::CHANNELS;
    use super::{AudioOutputSettings, Player, Playing};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type Errors = Arc<Mutex<Vec<String>>>;
    type Ticks = Arc<Mutex<Vec<u64>>>;

    fn errors_sink() -> (Errors, impl Fn(String) + Send + 'static) {
        let errors = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&errors);
        (errors, move |error: String| {
            sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(error);
        })
    }

    fn play(player: &Player, path: &std::path::Path) -> (Errors, Ticks, Arc<AtomicBool>) {
        let (errors, on_error) = errors_sink();
        let ticks = Arc::new(Mutex::new(Vec::<u64>::new()));
        let sink = Arc::clone(&ticks);
        let finished = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&finished);
        player.play_local(
            path.to_string_lossy().into_owned(),
            Playing {
                song_id: "field".into(),
                title: "field test".into(),
                artist: None,
            },
            None,
            move || done.store(true, Ordering::SeqCst),
            on_error,
            move |position| {
                sink.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(position);
            },
        );
        (errors, ticks, finished)
    }

    /// The writer pushes the whole file into the device and drains it at its own
    /// pace, so the end of the track is the only deterministic tick.
    fn wait_until_finished(finished: &Arc<AtomicBool>) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !finished.load(Ordering::SeqCst) {
            assert!(
                std::time::Instant::now() < deadline,
                "exclusive playback never finished"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// 3 s of 44.1 kHz / 16-bit stereo, written by the test so it owns the file.
    fn write_stereo_wav(path: &std::path::Path, seconds: u32) {
        let rate = 44_100u32;
        let frames = rate * seconds;
        let data_len = frames * 4;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for frame in 0..frames {
            let phase = (frame as f32 / rate as f32) * 440.0 * std::f32::consts::TAU;
            let value = (phase.sin() * 0.3 * 32_768.0) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        std::fs::write(path, bytes).expect("writing the test wav");
    }

    #[test]
    fn exclusive_output_reaches_the_hardware() {
        let Ok(device) = std::env::var("GM_TEST_EXCLUSIVE_DEVICE") else {
            eprintln!("skipped: set GM_TEST_EXCLUSIVE_DEVICE to an output device name");
            return;
        };
        let player = Player::with_defaults();
        player.set_audio_output(AudioOutputSettings {
            device: Some(device.clone()),
            native_rate: true,
            exclusive: true,
        });

        // The repo fixture: FLAC, 44.1 kHz, 16-bit, mono (duplicated to stereo).
        // The hardware stream is open before `play_local` returns, so reading the
        // status now is not a race.
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sine.flac");
        let (errors, _ticks, finished) = play(&player, &fixture);
        let format = player
            .stream_format()
            .expect("the field run needs a shared output");
        eprintln!("[field] exclusive status: {format:?}");
        assert!(format.exclusive, "the hardware stream must be the open one: {format:?}");
        assert_eq!(format.sample_rate, 44_100, "the file's own rate");
        assert_eq!(format.bit_depth, Some(16), "the file's own depth");
        assert_eq!(format.channels, CHANNELS);
        let pcm = format.pcm.clone().expect("the PCM that was opened");
        assert!(pcm.starts_with("hw:"), "no plug layer: {pcm}");
        assert!(pcm.contains("DEV="), "{pcm}");
        wait_until_finished(&finished);

        // A longer track: the writer keeps pushing and reporting positions.
        let dir = tempfile::tempdir().expect("temp dir");
        let long = dir.path().join("sine-stereo.wav");
        write_stereo_wav(&long, 3);
        let (errors_long, ticks, finished_long) = play(&player, &long);
        let sustained = player
            .stream_format()
            .expect("the field run needs a shared output");
        eprintln!("[field] exclusive status (sustained): {sustained:?}");
        assert!(sustained.exclusive, "{sustained:?}");
        assert_eq!(sustained.sample_rate, 44_100);
        wait_until_finished(&finished_long);
        let advanced = ticks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .last()
            .copied()
            .unwrap_or(0);
        eprintln!("[field] last position tick: {advanced} ms of a 3 s file");
        assert!(advanced > 0, "the writer pushed samples into the device");
        assert!(
            errors.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_empty(),
            "fixture playback must not error: {:?}",
            errors.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        );
        assert!(
            errors_long
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty(),
            "sustained playback must not error"
        );

        // The busy device: a readable error, and the shared output stays open.
        if let Ok(busy) = std::env::var("GM_TEST_EXCLUSIVE_BUSY_DEVICE") {
            player.set_audio_output(AudioOutputSettings {
                device: Some(busy.clone()),
                native_rate: true,
                exclusive: true,
            });
            let (busy_errors, _ticks, _finished) = play(&player, &fixture);
            std::thread::sleep(Duration::from_millis(400));
            let captured = busy_errors
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .first()
                .cloned()
                .expect("a busy device must never fail silently");
            eprintln!("[field] busy device error: {captured}");
            assert!(captured.contains("busy"), "{captured}");
            assert!(captured.contains("hw:CARD="), "the device is named: {captured}");
            assert!(
                captured.contains("shared mode"),
                "the way back is offered: {captured}"
            );
            let after = player
                .stream_format()
                .expect("the field run needs a shared output");
            eprintln!("[field] after the failed open: {after:?}");
            assert!(
                !after.exclusive,
                "the previous (shared) output must still be the open one"
            );
        }

        player.stop();
    }
}

// ---- the three read-only engine accessors the desktop service reads (S3) ----
//
// `position_millis`, `volume` and `is_paused` are what `mpris.rs` samples every
// 500 ms. They must answer on a machine with no audio device and, above all,
// must not change what is playing: a property read that resumes, pauses or
// clears the track would make the desktop service a second owner of playback
// (L2). `Output::detached` is that machine: a mixer with two sinks and no
// device behind it.
#[cfg(test)]
mod accessor_tests {
    use super::*;

    fn headless() -> Player {
        let opener: Opener = std::sync::Arc::new(|_device, _rate, _failed| Ok(Output::detached()));
        Player::with_opener(
            AudioOutputSettings::from_config(None),
            opener,
            std::time::Duration::from_millis(50),
        )
    }

    fn load(player: &Player, song_id: &str) {
        *player
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Playing {
            song_id: song_id.to_string(),
            title: "a title".to_string(),
            artist: None,
        });
    }

    fn has_track(player: &Player) -> bool {
        player
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    /// The volume the engine holds, clamped the same way `set_volume` clamps it.
    #[test]
    fn volume_reads_the_stored_level_within_zero_and_one() {
        let player = headless();
        assert_eq!(player.volume(), 1.0, "the engine starts at full volume");
        player.set_volume(0.4);
        assert!((player.volume() - 0.4).abs() < 1e-6);
        player.set_volume(2.0);
        assert_eq!(player.volume(), 1.0);
        player.set_volume(-0.5);
        assert_eq!(player.volume(), 0.0);
    }

    /// `is_paused` answers about a track, so a loaded track that the sinks call
    /// paused is `Some(true)` and no track at all is `None` — never `false`.
    #[test]
    fn is_paused_is_none_without_a_track_and_follows_the_sinks_with_one() {
        let player = headless();
        assert_eq!(player.is_paused(), None);
        player.pause();
        assert_eq!(
            player.is_paused(),
            None,
            "pausing an empty engine does not invent a paused track"
        );
        // The sinks keep that pause, so undo it before a track exists: the
        // engine is not restarted just because nothing was on air.
        player.resume();

        load(&player, "song-a");
        assert_eq!(player.is_paused(), Some(false));
        player.pause();
        assert_eq!(player.is_paused(), Some(true));
        player.resume();
        assert_eq!(player.is_paused(), Some(false));
    }

    /// Reading is not toggling: unlike `toggle_pause`, asking twice answers the
    /// same, and the track stays where it was.
    #[test]
    fn the_reads_leave_playback_where_it_was() {
        let player = headless();
        load(&player, "song-a");
        player.pause();
        for _ in 0..3 {
            let _ = player.volume();
            let _ = player.position_millis();
            assert_eq!(player.is_paused(), Some(true), "a read must not resume");
        }
        assert!(has_track(&player), "a read must not clear the track");
    }

    /// An idle engine has no position; it is not an error and not a negative
    /// number, and the debug-only spelling answers the same.
    #[test]
    fn position_millis_is_zero_with_nothing_playing() {
        let player = headless();
        assert_eq!(player.position_millis(), 0);
        load(&player, "song-a");
        assert_eq!(player.position_millis(), 0, "a detached sink never advances");
        #[cfg(debug_assertions)]
        assert_eq!(player.get_pos_millis(), 0);
    }
}
