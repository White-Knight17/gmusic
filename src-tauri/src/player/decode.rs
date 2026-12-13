//! Decoding: local files (symphonia / native Opus), HTTP streams and the
//! ffmpeg fallback for formats symphonia cannot handle.
//!
//! Split out of the former single `player.rs`; only the engine bit lives next
//! door, but the behaviour is byte-for-byte the same.

use rodio::Source;
use std::io::Cursor;
use std::path::Path;

// ---- S11: channel layout and the documented stereo downmix ----

/// How the engine gets a track's channels to the output device (S11a/b/d).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mixing {
    /// The file's own channel count reaches the output unchanged (stereo on a
    /// stereo device, 5.1 on a device that takes six channels).
    Direct,
    /// More channels than the output has: the documented downmix below. A
    /// truncation is never an option — rodio's own mixer would drop every
    /// channel past FL/FR without a word (S11a).
    Downmix,
}

/// Centre and surround gain of the downmix: −3 dB, `1/√2`.
///
/// This is the coefficient both standards in circulation use — ITU-R BS.775
/// and ATSC A/52 §7.8 ("downmix to two channels") — and what ffmpeg's, VLC's
/// and mpv's matrices apply, so a 5.1 file sounds the way every other player
/// makes it sound.
const SURROUND_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// LFE gain: −6 dB.
///
/// A/52 allows LFE to be dropped from the stereo fold-down; S11a asks for it to
/// be attenuated instead, so it is kept at half level in both channels: the
/// low end survives without letting the LFE channel dominate the sum.
const LFE_GAIN: f32 = 0.5;

/// Where the surround channels start for a given interleaved channel count.
///
/// Every container this app decodes uses the same order (FLAC, WAV/AIFF, MP4):
/// `FL FR [FC [LFE]] surrounds…`, so the first two samples of a frame are the
/// front pair, a third is the centre, and (from six channels on) the fourth is
/// the LFE.
fn surrounds_start(channels: usize) -> usize {
    match channels {
        // 3.0 is FL FR FC: no surround to fold in.
        0..=3 => channels,
        4 => 2,
        5 => 3,
        _ => 4,
    }
}

/// Fold one interleaved frame down to the stereo pair (S11a).
///
/// * FL / FR at unity.
/// * FC at −3 dB into both channels (so a centre-only signal is audible in
///   both — the case a silent channel drop gets wrong).
/// * LFE at −6 dB into both.
/// * Surrounds at −3 dB, alternating left/right from the first surround.
/// * The sum is clamped to the PCM range; the engine has no limiter stage.
///
/// A mono frame is duplicated (the same sample in both channels), a stereo
/// frame is left untouched.
pub fn downmix_frame(frame: &[f32], out: &mut [f32; 2]) {
    let (mut left, mut right) = match frame {
        [] => (0.0, 0.0),
        [mono] => (*mono, *mono),
        [front_left, front_right, ..] => (*front_left, *front_right),
    };
    if frame.len() >= 3 {
        left += frame[2] * SURROUND_GAIN;
        right += frame[2] * SURROUND_GAIN;
    }
    if frame.len() >= 6 {
        left += frame[3] * LFE_GAIN;
        right += frame[3] * LFE_GAIN;
    }
    if frame.len() > 2 {
        let start = surrounds_start(frame.len());
        for (index, sample) in frame[start.min(frame.len())..].iter().enumerate() {
            if index % 2 == 0 {
                left += sample * SURROUND_GAIN;
            } else {
                right += sample * SURROUND_GAIN;
            }
        }
    }
    out[0] = left.clamp(-1.0, 1.0);
    out[1] = right.clamp(-1.0, 1.0);
}

/// The layout name the UI shows for a channel count (S11d).
pub fn layout_name(channels: u16) -> &'static str {
    match channels {
        1 => "mono",
        2 => "stereo",
        3 => "3.0",
        4 => "4.0",
        5 => "5.0",
        6 => "5.1",
        7 => "6.1",
        8 => "7.1",
        _ => "unknown",
    }
}

/// What to do with a source that has `source_channels`, for an output that has
/// `output_channels` (S11a/b).
///
/// Pure, so the decision is testable without hardware: the device either takes
/// the file's channels or the file is folded down with the matrix above.
pub fn mixing_for(source_channels: u16, output_channels: u16) -> Mixing {
    if source_channels > output_channels && source_channels > 2 {
        Mixing::Downmix
    } else {
        Mixing::Direct
    }
}

/// A source adapted to what the output device takes (S11a/b): either the
/// decoder as it is, or the documented stereo fold-down.
pub enum AdaptedSource<S: Source> {
    Direct(S),
    Downmix(StereoDownmix<S>),
}

impl<S: Source> AdaptedSource<S> {
    /// Keep the source untouched when the device takes its channels; fold it
    /// down otherwise. Never hands more channels to the sink than the device
    /// has, because the sink would drop them silently.
    pub fn new(source: S, mixing: Mixing) -> Self {
        match mixing {
            Mixing::Direct => Self::Direct(source),
            Mixing::Downmix => Self::Downmix(StereoDownmix::new(source)),
        }
    }
}

impl<S: Source> Iterator for AdaptedSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        match self {
            Self::Direct(source) => source.next(),
            Self::Downmix(source) => source.next(),
        }
    }
}

impl<S: Source> Source for AdaptedSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        match self {
            Self::Direct(source) => source.current_span_len(),
            Self::Downmix(source) => source.current_span_len(),
        }
    }

    fn channels(&self) -> rodio::ChannelCount {
        match self {
            Self::Direct(source) => source.channels(),
            Self::Downmix(source) => source.channels(),
        }
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        match self {
            Self::Direct(source) => source.sample_rate(),
            Self::Downmix(source) => source.sample_rate(),
        }
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        match self {
            Self::Direct(source) => source.total_duration(),
            Self::Downmix(source) => source.total_duration(),
        }
    }

    fn try_seek(
        &mut self,
        pos: std::time::Duration,
    ) -> Result<(), rodio::source::SeekError> {
        match self {
            Self::Direct(source) => source.try_seek(pos),
            Self::Downmix(source) => source.try_seek(pos),
        }
    }
}

/// A source folded down to stereo on the fly (S11a).
///
/// The shared sink's mixer converts whatever it is given to the output channel
/// count by **dropping** every channel past the first two (proved by
/// `rodios_shared_mixer_truncates_channels_so_the_engine_must_downmix_first`),
/// so a multichannel file must be folded down before it reaches the sink.
pub struct StereoDownmix<S: Source> {
    inner: S,
    /// Channels of the source frame, fixed for the life of the stream.
    source_channels: usize,
    /// Right sample of the frame currently being emitted.
    pending: Option<f32>,
    frame: Vec<f32>,
}

impl<S: Source> StereoDownmix<S> {
    pub fn new(inner: S) -> Self {
        let source_channels = usize::from(inner.channels().max(1));
        Self {
            inner,
            source_channels,
            pending: None,
            frame: vec![0.0; source_channels],
        }
    }

    /// Pull one whole frame; a half frame at the end is dropped (the decoder's
    /// own padding would not have produced one either).
    fn next_frame(&mut self) -> Option<()> {
        for channel in 0..self.source_channels {
            self.frame[channel] = self.inner.next()?;
        }
        Some(())
    }
}

impl<S: Source> Iterator for StereoDownmix<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.pending.take() {
            return Some(right);
        }
        self.next_frame()?;
        let mut out = [0.0f32; 2];
        downmix_frame(&self.frame, &mut out);
        self.pending = Some(out[1]);
        Some(out[0])
    }
}

impl<S: Source> Source for StereoDownmix<S> {
    fn current_span_len(&self) -> Option<usize> {
        // A span boundary would land inside a frame and break the pairing.
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        2
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        self.inner.total_duration()
    }

    fn try_seek(
        &mut self,
        pos: std::time::Duration,
    ) -> Result<(), rodio::source::SeekError> {
        // The pending sample belongs to the old position.
        self.pending = None;
        self.inner.try_seek(pos)
    }
}

/// A locally decoded file: symphonia for the formats it supports, our own
/// Opus source for `.opus` (symphonia has no Opus decoder).
#[allow(clippy::large_enum_variant)] // one boxed decoder per playback, short-lived
pub(super) enum LocalSource {
    Symphonia(rodio::Decoder<std::io::BufReader<std::fs::File>>),
    Opus(crate::opus_source::OpusSource<std::io::BufReader<std::fs::File>>),
}

impl Iterator for LocalSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        match self {
            LocalSource::Symphonia(decoder) => decoder.next(),
            LocalSource::Opus(source) => source.next(),
        }
    }
}

impl Source for LocalSource {
    fn current_span_len(&self) -> Option<usize> {
        match self {
            LocalSource::Symphonia(decoder) => decoder.current_span_len(),
            LocalSource::Opus(source) => source.current_span_len(),
        }
    }

    fn channels(&self) -> rodio::ChannelCount {
        match self {
            LocalSource::Symphonia(decoder) => decoder.channels(),
            LocalSource::Opus(source) => source.channels(),
        }
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        match self {
            LocalSource::Symphonia(decoder) => decoder.sample_rate(),
            LocalSource::Opus(source) => source.sample_rate(),
        }
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        match self {
            LocalSource::Symphonia(decoder) => decoder.total_duration(),
            LocalSource::Opus(source) => source.total_duration(),
        }
    }

    fn try_seek(
        &mut self,
        pos: std::time::Duration,
    ) -> Result<(), rodio::source::SeekError> {
        match self {
            LocalSource::Symphonia(decoder) => decoder.try_seek(pos),
            LocalSource::Opus(source) => source.try_seek(pos),
        }
    }
}

pub(super) fn open_symphonia(path: &Path) -> Result<LocalSource, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("cannot open file: {e}"))?;
    // Local files are seekable with known length; rodio's streaming defaults
    // block the MP4/M4A sniffer which requires both flags.
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let decoder = rodio::Decoder::builder()
        .with_data(std::io::BufReader::new(file))
        .with_seekable(true)
        .with_byte_len(len)
        .with_gapless(true)
        .build()
        .map_err(|e| format!("decode failed: {e}"))?;
    Ok(LocalSource::Symphonia(decoder))
}

pub(super) fn is_opus(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("opus"))
        .unwrap_or(false)
}

/// Decode a local file, transcoding through ffmpeg only for formats that are
/// still unsupported natively. Returns the source and the temp WAV to clean up.
pub(super) fn prepare_local(path: &str) -> Result<(LocalSource, Option<std::path::PathBuf>), String> {
    if is_opus(path) {
        return Ok((LocalSource::Opus(crate::opus_source::OpusSource::open(path)?), None));
    }
    if is_transcodable(path) {
        eprintln!("[player] transcoding via ffmpeg: {path}");
        let tmp = transcode_to_wav(path)?;
        let source = open_symphonia(&tmp)?;
        return Ok((source, Some(tmp)));
    }
    Ok((open_symphonia(Path::new(path))?, None))
}

/// Non-seekable HTTP body used for true streaming playback.
///
/// Symphonia probes mp3/flac fine from a stream; seeking is handled one level
/// above by reopening the server stream with `timeOffset`.
pub(super) struct HttpStream {
    inner: reqwest::blocking::Response,
}

impl std::io::Read for HttpStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl std::io::Seek for HttpStream {
    fn seek(&mut self, _pos: std::io::SeekFrom) -> std::io::Result<u64> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "streaming source is not seekable",
        ))
    }
}

/// A remote track: either a live stream (default) or a fully buffered fallback
/// for containers that need random access (e.g. raw MP4).
pub(super) enum RemoteSource {
    Stream(rodio::Decoder<HttpStream>),
    Buffered(rodio::Decoder<Cursor<Vec<u8>>>),
    /// Decoded from the temporary WAV the ffmpeg fallback produced: an HLS
    /// playlist, which rodio has no demuxer for. Boxed because the symphonia
    /// decoder is by far the largest thing this enum can hold.
    Transcoded(Box<LocalSource>),
}

impl Iterator for RemoteSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        match self {
            RemoteSource::Stream(decoder) => decoder.next(),
            RemoteSource::Buffered(decoder) => decoder.next(),
            RemoteSource::Transcoded(source) => source.next(),
        }
    }
}

impl Source for RemoteSource {
    fn current_span_len(&self) -> Option<usize> {
        match self {
            RemoteSource::Stream(decoder) => decoder.current_span_len(),
            RemoteSource::Buffered(decoder) => decoder.current_span_len(),
            RemoteSource::Transcoded(source) => source.current_span_len(),
        }
    }

    fn channels(&self) -> rodio::ChannelCount {
        match self {
            RemoteSource::Stream(decoder) => decoder.channels(),
            RemoteSource::Buffered(decoder) => decoder.channels(),
            RemoteSource::Transcoded(source) => source.channels(),
        }
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        match self {
            RemoteSource::Stream(decoder) => decoder.sample_rate(),
            RemoteSource::Buffered(decoder) => decoder.sample_rate(),
            RemoteSource::Transcoded(source) => source.sample_rate(),
        }
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        match self {
            RemoteSource::Stream(decoder) => decoder.total_duration(),
            RemoteSource::Buffered(decoder) => decoder.total_duration(),
            RemoteSource::Transcoded(source) => source.total_duration(),
        }
    }

    fn try_seek(
        &mut self,
        pos: std::time::Duration,
    ) -> Result<(), rodio::source::SeekError> {
        match self {
            RemoteSource::Stream(_) => Err(rodio::source::SeekError::NotSupported {
                underlying_source: "streaming",
            }),
            RemoteSource::Buffered(decoder) => decoder.try_seek(pos),
            // The fallback's WAV is a local, seekable file: seeking is free.
            RemoteSource::Transcoded(source) => source.try_seek(pos),
        }
    }
}

/// True when a remote source is an HLS playlist (`.m3u8`).
///
/// rodio's decoder has no HLS/MPEG-TS demuxer, so a playlist URL never opens
/// through `decode_stream`: the ffmpeg fallback decodes it instead, exactly
/// like a local wma/ape/tta file.
pub fn is_hls(source: &str) -> bool {
    let path = source.split(['?', '#']).next().unwrap_or(source);
    path.to_ascii_lowercase().ends_with(".m3u8")
}

fn open_http_stream(url: &str) -> Result<HttpStream, String> {
    let response = reqwest::blocking::get(url)
        .map_err(|e| format!("stream fetch failed: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("stream fetch failed: HTTP {status}"));
    }
    Ok(HttpStream { inner: response })
}

pub(super) fn decode_stream(url: &str) -> Result<RemoteSource, String> {
    let stream = open_http_stream(url)?;
    rodio::Decoder::builder()
        .with_data(stream)
        .with_seekable(false)
        .build()
        .map(RemoteSource::Stream)
        .map_err(|e| format!("stream decode failed: {e}"))
}

pub(super) fn decode_buffered(bytes: Cursor<Vec<u8>>) -> Result<RemoteSource, String> {
    let len = bytes.get_ref().len() as u64;
    rodio::Decoder::builder()
        .with_data(bytes)
        .with_seekable(true)
        .with_byte_len(len)
        .with_gapless(true)
        .build()
        .map(RemoteSource::Buffered)
        .map_err(|e| format!("decode failed: {e}"))
}

/// Prefer a live stream; fall back to the raw stream and finally to a fully
/// buffered download (MP4/containers that need random access).
pub(super) fn open_remote_source(
    primary: &str,
    fallback: Option<&str>,
) -> Result<RemoteSource, String> {
    let mut problems: Vec<String> = Vec::new();
    match decode_stream(primary) {
        Ok(source) => return Ok(source),
        Err(e) => problems.push(e),
    }
    if let Some(fallback_url) = fallback {
        match decode_stream(fallback_url) {
            Ok(source) => return Ok(source),
            Err(e) => problems.push(format!("raw {e}")),
        }
    }
    match fetch_stream_blocking(primary) {
        Ok(bytes) => match decode_buffered(bytes) {
            Ok(source) => return Ok(source),
            Err(e) => problems.push(e),
        },
        Err(e) => problems.push(e),
    }
    if let Some(fallback_url) = fallback
        && let Ok(bytes) = fetch_stream_blocking(fallback_url)
            && let Ok(source) = decode_buffered(bytes) {
                return Ok(source);
            }
    Err(problems.join("; "))
}

/// Open a remote track, choosing the decoding path from the URL itself.
///
/// An HLS playlist never reaches the progressive HTTP decoder: it goes through
/// the **same** ffmpeg fallback the unsupported local formats use, and the
/// temporary WAV that fallback produced comes back with the source so the
/// caller deletes it when playback ends (nothing is written next to the media
/// and no download is kept). Everything else keeps yesterday's path.
pub(super) fn open_remote_media(
    primary: &str,
    fallback: Option<&str>,
) -> Result<(RemoteSource, Option<std::path::PathBuf>), String> {
    if !is_hls(primary) {
        return Ok((open_remote_source(primary, fallback)?, None));
    }
    eprintln!("[player] HLS playlist via ffmpeg: {primary}");
    let temporary = transcode_to_wav(primary)?;
    match open_symphonia(&temporary) {
        Ok(source) => Ok((RemoteSource::Transcoded(Box::new(source)), Some(temporary))),
        Err(error) => {
            std::fs::remove_file(&temporary).ok();
            Err(error)
        }
    }
}

/// Formats symphonia cannot decode natively; the engine routes them through
/// a system ffmpeg (from the current setups with libbroadcast codecs).
///
/// `ac3`/`dts` are here for S11c: a bitstream is only passed through when the
/// device advertises IEC 958, and the PCM path behind that gate decodes it.
const TRANSCODE_EXTENSIONS: [&str; 8] = ["wma", "ape", "ofr", "tta", "spx", "mpc", "ac3", "dts"];

pub fn is_transcodable(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    TRANSCODE_EXTENSIONS.contains(&ext.as_str())
}

/// Shown when a source needs the ffmpeg fallback and there is no system
/// ffmpeg: the real cause, named literally (S3). The machine's package
/// manager installs it, so the message says so instead of blaming the track.
pub const FFMPEG_MISSING: &str =
    "transcoder 'ffmpeg' not found in PATH — install it to play this format";

/// Transcode an unsupported file to a temporary WAV through system ffmpeg.
/// `source` is a local path or a URL ffmpeg can open (an HLS playlist).
/// The caller owns deleting the returned file.
pub(super) fn transcode_to_wav(source: &str) -> Result<std::path::PathBuf, String> {
    let unique = std::process::id() as u64 ^ std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    let target = std::env::temp_dir().join(format!("g-music-{unique}.wav"));
    let out = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-i", source, "-q:a", "6", &target.to_string_lossy()])
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                FFMPEG_MISSING.to_owned()
            } else {
                format!("failed to run ffmpeg: {e}")
            }
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        std::fs::remove_file(&target).ok();
        return Err(format!("ffmpeg could not transcode the file: {}", stderr.trim()));
    }
    Ok(target)
}


/// Why a stream fetch failed. Truncated bodies are retried once; transport
/// and HTTP-status failures are reported immediately.
pub(super) enum StreamFetchError {
    Transport(String),
    Body(String),
}

impl StreamFetchError {
    fn message(self) -> String {
        match self {
            StreamFetchError::Transport(m) | StreamFetchError::Body(m) => m,
        }
    }

    fn retryable(&self) -> bool {
        matches!(self, StreamFetchError::Body(_))
    }
}

pub(super) fn fetch_once(url: &str) -> Result<Cursor<Vec<u8>>, StreamFetchError> {
    let response = reqwest::blocking::get(url)
        .map_err(|e| StreamFetchError::Transport(format!("stream fetch failed: {e}")))?;
    let status = response.status();
    if !status.is_success() {
        return Err(StreamFetchError::Transport(format!(
            "stream fetch failed: HTTP {status}"
        )));
    }
    let bytes = response
        .bytes()
        .map_err(|e| StreamFetchError::Body(format!("stream body failed: {e}")))?;
    Ok(Cursor::new(bytes.to_vec()))
}

/// One retry with a short backoff when the body was cut mid-transfer (servers
/// reset transcodes, flaky Wi-Fi). A second failure is reported with both
/// causes so the transport bar is honest about what happened.
pub(super) fn fetch_with_retry<F>(mut fetch: F) -> Result<Cursor<Vec<u8>>, String>
where
    F: FnMut() -> Result<Cursor<Vec<u8>>, StreamFetchError>,
{
    match fetch() {
        Ok(cursor) => Ok(cursor),
        Err(first) if first.retryable() => {
            let first = first.message();
            std::thread::sleep(std::time::Duration::from_millis(400));
            fetch().map_err(|second| format!("{first} (retry: {})", second.message()))
        }
        Err(error) => Err(error.message()),
    }
}

pub(super) fn fetch_stream_blocking(url: &str) -> Result<Cursor<Vec<u8>>, String> {
    fetch_with_retry(|| fetch_once(url))
}

/// AC-3 / DTS passthrough framing (S11c).
///
/// The bitstream is never decoded here: the coded frames are packed into IEC
/// 61937 bursts and written to an IEC 958 PCM. This is the "when the device
/// offers it" half of S11c; the gate itself lives in `player::exclusive`, which
/// asks the device for `IEC958_SUBFRAME_LE` first. **Unverified on hardware:**
/// there is no receiver on this machine, so nothing here has been heard. The
/// framing math is unit-tested; the wire is not.
pub mod passthrough {
    /// A coded audio stream that can be passed through instead of decoded.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Codec {
        Ac3,
        Dts,
    }

    impl Codec {
        pub fn name(self) -> &'static str {
            match self {
                Self::Ac3 => "ac3",
                Self::Dts => "dts",
            }
        }

        /// IEC 61937 data-type code carried in `Pd`.
        fn data_type(self) -> u16 {
            match self {
                Self::Ac3 => 1,
                Self::Dts => 11,
            }
        }
    }

    /// What the UI is told about a coded track (S11c/d).
    #[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
    pub struct PassthroughInfo {
        /// `ac3` / `dts`.
        pub codec: String,
        /// True only while the bitstream really is going to the device.
        pub active: bool,
    }

    /// One coded frame: how long it is, at what rate it runs, and how many PCM
    /// samples it stands for (the period its burst is padded to).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Frame {
        pub bytes: usize,
        pub sample_rate: u32,
        pub samples: usize,
    }

    /// The AC-3 bit rates, indexed by `frmsizecod >> 1` (A/52 Table 5.18).
    const AC3_BITRATES_KBPS: [u32; 19] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
    ];

    /// DTS core sample-rate table index → Hz (`sfreq`).
    const DTS_SAMPLE_RATES: [u32; 16] = [
        0, 8_000, 16_000, 32_000, 0, 0, 11_025, 22_050, 44_100, 0, 0, 12_000, 24_000, 48_000,
        96_000, 192_000,
    ];

    /// Detect a raw coded stream from its first bytes.
    ///
    /// AC-3 starts with the 0x0B77 syncword; DTS core with 0x7FFE8001. PCM
    /// containers (FLAC, RIFF, ID3) never match, so they keep yesterday's path.
    pub fn sniff(head: &[u8]) -> Option<Codec> {
        if head.len() >= 2 && head[0] == 0x0B && head[1] == 0x77 {
            return Some(Codec::Ac3);
        }
        if head.len() >= 4 && head[0..4] == [0x7F, 0xFE, 0x80, 0x01] {
            return Some(Codec::Dts);
        }
        None
    }

    /// Bytes of the coded frame that starts at `head`, plus its rate/period.
    pub fn frame(head: &[u8], codec: Codec) -> Option<Frame> {
        match codec {
            Codec::Ac3 => ac3_frame(head),
            Codec::Dts => dts_frame(head),
        }
    }

    fn ac3_frame(head: &[u8]) -> Option<Frame> {
        if sniff(head) != Some(Codec::Ac3) {
            return None;
        }
        let fscod = head.get(4)? >> 6;
        let frmsizecod = head.get(4)? & 0x3F;
        if usize::from(frmsizecod) >= AC3_BITRATES_KBPS.len() * 2 {
            return None;
        }
        let sample_rate = match fscod {
            0 => 48_000,
            1 => 44_100,
            2 => 32_000,
            _ => return None,
        };
        let kbps = AC3_BITRATES_KBPS[usize::from(frmsizecod >> 1)];
        // Words (16-bit) per frame for each half of the A/52 table. 48 kHz and
        // 32 kHz are exact; 44.1 kHz has a fractional word count, so the LSB of
        // `frmsizecod` selects the rounding of the pair (69/70, 139/140, …).
        let words = match fscod {
            0 => kbps * 2,
            2 => kbps * 3,
            _ => (kbps * 1_536_000 / 705_600) + u32::from(frmsizecod & 1),
        };
        Some(Frame {
            bytes: usize::try_from(words).ok()? * 2,
            sample_rate,
            // Six blocks of 256 samples, fixed by the AC-3 syntax.
            samples: 1_536,
        })
    }

    fn dts_frame(head: &[u8]) -> Option<Frame> {
        if sniff(head) != Some(Codec::Dts) {
            return None;
        }
        // Bit fields after the 32-bit syncword, big-endian.
        let bits = |offset: usize, width: u32| -> Option<u32> {
            let mut value = 0u32;
            for bit in 0..width {
                let index = offset + bit as usize;
                let byte = *head.get(4 + index / 8)?;
                let set = (byte >> (7 - (index % 8))) & 1;
                value = (value << 1) | u32::from(set);
            }
            Some(value)
        };
        let _frame_type = bits(0, 1)?;
        let _deficit = bits(1, 5)?;
        let _crc_present = bits(6, 1)?;
        let blocks = bits(7, 7)? + 1;
        let bytes = bits(14, 14)? as usize + 1;
        let _amode = bits(28, 6)?;
        let sfreq = bits(34, 4)? as usize;
        let _rate = bits(38, 5)?;
        let sample_rate = *DTS_SAMPLE_RATES.get(sfreq)?;
        // A frame shorter than the 96-byte minimum or longer than the 14-bit
        // field allows is a false sync, not a stream to hand to a receiver.
        if sample_rate == 0 || !(96..=16_384).contains(&bytes) {
            return None;
        }
        Some(Frame {
            bytes,
            sample_rate,
            samples: blocks as usize * 32,
        })
    }

    /// S11c: a coded track is passed through only when the device advertises
    /// IEC 958; otherwise it is decoded to PCM and the UI is told so.
    pub fn decision(codec: Codec, iec958_offered: bool) -> PassthroughInfo {
        PassthroughInfo {
            codec: codec.name().to_string(),
            active: iec958_offered,
        }
    }

    /// Build one IEC 61937 burst as IEC 958 subframe words.
    ///
    /// Layout: 16-bit burst words `Pa Pb Pc Pd` followed by the coded frame,
    /// one word per subframe, right-padded with zeros to the coded frame's own
    /// PCM period (`frame.samples` samples = `samples * 2` subframes).
    ///
    /// IEC 60958 subframe layout, which is what `IEC958_SUBFRAME_LE` expects:
    /// bits 0..3 preamble, 4..7 auxiliary, 12..27 the 16-bit word, 28 validity,
    /// 29 user, 30 channel status, 31 even parity over bits 4..30.
    pub fn iec958_words(payload: &[u8], frame: Frame, codec: Codec) -> Vec<u32> {
        const BLOCK_FRAMES: usize = 192;
        const PA: u16 = 0xF872;
        const PB: u16 = 0x4E1F;

        let mut words16: Vec<u16> = Vec::with_capacity(payload.len() / 2 + 8);
        words16.push(PA);
        words16.push(PB);
        words16.push((payload.len() * 8) as u16);
        words16.push(codec.data_type());
        for pair in payload.chunks(2) {
            let high = u16::from(pair[0]);
            let low = pair.get(1).copied().map(u16::from).unwrap_or(0);
            words16.push((high << 8) | low);
        }

        let subframes = frame.samples * 2;
        let mut out = Vec::with_capacity(subframes);
        for index in 0..subframes {
            let in_block = index % BLOCK_FRAMES;
            // B starts a block, M continues the left channel, W is the right
            // channel: the pattern every S/PDIF transmitter emits.
            let preamble = match in_block {
                0 => 0x8,
                _ if index % 2 == 0 => 0x4,
                _ => 0x2,
            };
            // Channel-status bit 1 is the non-audio flag (IEC 61937); it rides
            // in subframe bit 30 of the second subframe of each block.
            let channel_status = in_block == 1;
            out.push(subframe(preamble, words16.get(index).copied().unwrap_or(0), channel_status));
        }
        out
    }

    /// One IEC 60958 subframe word.
    fn subframe(preamble: u32, data: u16, channel_status: bool) -> u32 {
        let mut word = (preamble & 0xF) | (u32::from(data) << 12);
        if channel_status {
            word |= 1 << 30;
        }
        // Even parity over bits 4..=30.
        if (word & 0x7FFF_FFF0).count_ones() % 2 == 1 {
            word |= 1 << 31;
        }
        word
    }

    /// True when the file behind `path` is a raw AC-3/DTS stream and its first
    /// frame is understood. A file that only looks like one is left to the
    /// normal decoder.
    pub fn inspect(path: &str) -> Option<(Codec, Frame)> {
        use std::io::Read;
        let mut head = [0u8; 4096];
        let read = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
        let head = &head[..read];
        let codec = sniff(head)?;
        let frame = frame(head, codec)?;
        Some((codec, frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The routing decision, pinned: an HLS playlist never goes through the
    /// progressive HTTP decoder.
    #[test]
    fn an_m3u8_url_is_routed_to_the_ffmpeg_fallback() {
        assert!(is_hls("https://cf-media.sndcdn.com/a/101/playlist.m3u8"));
        assert!(is_hls(
            "https://cf-media.sndcdn.com/a/101/playlist.m3u8?Policy=abc&Signature=def"
        ));
        assert!(is_hls("https://example.org/live/stream.M3U8#frag"));
    }

    #[test]
    fn a_progressive_or_plain_url_is_not_hls() {
        assert!(!is_hls("https://cdn/stream.mp3"));
        assert!(!is_hls("https://cdn/stream.mp3?policy=m3u8"));
        assert!(!is_hls("https://stream.example.org/radio"));
        assert!(!is_hls(""));
    }

    /// S3: the missing binary is named as the cause, never "preview only".
    #[test]
    fn the_missing_ffmpeg_message_names_the_binary_and_never_a_preview() {
        assert!(FFMPEG_MISSING.contains("ffmpeg"));
        assert!(FFMPEG_MISSING.contains("install"));
        assert!(!FFMPEG_MISSING.to_lowercase().contains("preview"));
    }
}
