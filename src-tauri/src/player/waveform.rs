//! Waveform peaks for the DJ platters (S6).
//!
//! The envelope is computed by the engine, not by the webview: the file is
//! decoded with the same path playback uses (`decode::prepare_local`, so
//! `.opus` and the ffmpeg-covered formats behave the same), folded into a fixed
//! number of buckets and normalized to the track's own peak.
//!
//! What this deliberately is **not**: a beat grid, a BPM, a cue-point analyzer.
//! It is the shape of the record, which is what a platter needs to look like a
//! platter.

use rodio::Source;

/// Buckets asked for when the caller names none. At a ~400 px strip drawn two
/// pixels per column this is more resolution than the screen has, which is the
/// cheap side to be on: the frontend decimates, it never asks twice.
pub const DEFAULT_BUCKETS: u32 = 512;

/// A strip narrower than this is not a waveform; the caller is clamped up.
pub const MIN_BUCKETS: u32 = 32;

/// Above this the payload grows without adding anything a screen can show.
pub const MAX_BUCKETS: u32 = 4096;

/// One track's envelope, as the platter draws it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Waveform {
    /// Peak amplitude per bucket, normalized to `0..=1` (the tallest is 1.0).
    pub peaks: Vec<f32>,
    /// Length the engine read from the container, in ms. The UI uses it to turn
    /// a click position into a seek target.
    pub duration_ms: u64,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Fold an interleaved sample stream into `buckets` peak values.
///
/// * One bucket covers `frames_per_bucket` frames, where a frame is one sample
///   per channel.
/// * A frame's value is the loudest of its channels, so a signal panned hard to
///   one side still shows (a mean would hide it).
/// * Frames past the end of the strip are ignored: the caller sized the strip,
///   so it also owns where it ends.
/// * Zero or nonsense arguments are treated as 1 instead of panicking.
pub fn bucket_peaks<I>(
    samples: I,
    channels: usize,
    frames_per_bucket: u64,
    buckets: usize,
) -> Vec<f32>
where
    I: Iterator<Item = f32>,
{
    let channels = channels.max(1);
    let frames_per_bucket = frames_per_bucket.max(1);
    let buckets = buckets.max(1);
    let mut peaks = vec![0.0f32; buckets];
    let mut frame: u64 = 0;
    let mut frame_peak = 0.0f32;
    let mut in_frame = 0usize;
    for sample in samples {
        let amplitude = sample.abs();
        if amplitude > frame_peak {
            frame_peak = amplitude;
        }
        in_frame += 1;
        if in_frame < channels {
            continue;
        }
        let bucket = (frame / frames_per_bucket) as usize;
        if bucket >= buckets {
            // The strip is full: the rest of the file has nowhere to go, and
            // decoding it anyway would only burn CPU.
            break;
        }
        if frame_peak > peaks[bucket] {
            peaks[bucket] = frame_peak;
        }
        frame += 1;
        frame_peak = 0.0;
        in_frame = 0;
    }
    peaks
}

/// Scale a strip so its tallest bucket is exactly 1.0.
///
/// Silence stays silence: a track whose peak is zero (or negative silence, or
/// an empty strip) is left alone rather than divided by zero.
pub fn normalize(peaks: &mut [f32]) {
    let loudest = peaks
        .iter()
        .copied()
        .filter(|peak| peak.is_finite())
        .fold(0.0f32, f32::max);
    if loudest <= 0.0 {
        return;
    }
    for peak in peaks.iter_mut() {
        let value = if peak.is_finite() { *peak } else { 0.0 };
        *peak = (value / loudest).clamp(0.0, 1.0);
    }
}

/// Clamp a requested bucket count into what a strip can meaningfully show.
pub fn clamp_buckets(buckets: u32) -> usize {
    buckets.clamp(MIN_BUCKETS, MAX_BUCKETS) as usize
}

/// Read one local file and return its envelope.
///
/// Errors are the same ones playback reports (a missing file, a format nothing
/// decodes) plus "the file does not report its length", which is what makes the
/// bucket size unknowable. Every caller is expected to fall back to a plain
/// progress bar on error instead of showing an empty strip.
pub fn peaks_for(path: &str, buckets: u32) -> Result<Waveform, String> {
    let buckets = clamp_buckets(buckets);
    let (mut source, temporary) = super::decode::prepare_local(path)?;
    let envelope = envelope(
        source.channels().max(1) as usize,
        source.sample_rate(),
        source.total_duration(),
        &mut source,
        buckets,
    );
    // The ffmpeg path decodes through a temp WAV; the sweep belongs to the
    // player for playback, so here it is removed as soon as the peaks are read.
    if let Some(temporary) = temporary {
        let _ = std::fs::remove_file(&temporary);
    }
    envelope
}

/// Turn a decoded stream into the strip: how long the file is decides how many
/// frames each bucket covers, so the buckets stay proportional to time.
///
/// A file that does not report its length is an error rather than a guess: a
/// strip bucketed by an invented length would put the playhead in the wrong
/// column for the whole track.
fn envelope<I>(
    channels: usize,
    sample_rate: u32,
    duration: Option<std::time::Duration>,
    samples: &mut I,
    buckets: usize,
) -> Result<Waveform, String>
where
    I: Iterator<Item = f32>,
{
    let duration = duration.ok_or_else(|| {
        "the file does not report its length, so its strip cannot be bucketed".to_string()
    })?;
    let duration_ms = duration.as_millis() as u64;
    let frames = duration_ms.saturating_mul(sample_rate as u64) / 1000;
    let frames_per_bucket = (frames / buckets as u64).max(1);
    let mut peaks = bucket_peaks(samples, channels, frames_per_bucket, buckets);
    normalize(&mut peaks);
    Ok(Waveform {
        peaks,
        duration_ms,
        sample_rate,
        channels: channels as u16,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peaks(samples: &[f32], channels: usize, frames_per_bucket: u64, buckets: usize) -> Vec<f32> {
        bucket_peaks(samples.iter().copied(), channels, frames_per_bucket, buckets)
    }

    #[test]
    fn a_mono_bucket_keeps_its_loudest_sample() {
        let samples = [0.1, -0.5, 0.2, 0.3, 0.9, -0.1, 0.0, 0.2];
        assert_eq!(peaks(&samples, 1, 4, 2), vec![0.5, 0.9]);
    }

    #[test]
    fn a_stereo_frame_is_as_loud_as_its_louder_channel() {
        // [L, R] = [0.2, -0.7] then [0.9, 0.1]; both in the only bucket.
        let samples = [0.2, -0.7, 0.9, 0.1];
        assert_eq!(peaks(&samples, 2, 2, 1), vec![0.9]);
    }

    #[test]
    fn a_half_frame_at_the_end_is_not_mixed_into_the_next_bucket() {
        // Two complete stereo frames plus one orphan sample.
        let samples = [0.1, 0.1, 1.0, 1.0, 0.3];
        assert_eq!(peaks(&samples, 2, 1, 2), vec![0.1, 1.0]);
    }

    #[test]
    fn frames_past_the_end_of_the_strip_are_ignored() {
        // One frame per bucket, but four frames offered: the strip is two long.
        let samples = [0.2, 0.4, 1.0, 0.9];
        assert_eq!(peaks(&samples, 1, 1, 2), vec![0.2, 0.4]);
    }

    #[test]
    fn nonsense_sizes_are_treated_as_one() {
        assert_eq!(peaks(&[0.5], 1, 0, 0), vec![0.5]);
        assert_eq!(peaks(&[0.5], 0, 0, 0), vec![0.5]);
    }

    #[test]
    fn an_empty_stream_gives_an_empty_envelope() {
        assert_eq!(peaks(&[], 2, 4, 3), vec![0.0, 0.0, 0.0]);
    }

    #[test]
    fn normalize_puts_the_tallest_bucket_at_one() {
        let mut strip = vec![0.1, 0.25, 0.05];
        normalize(&mut strip);
        assert_eq!(strip, vec![0.4, 1.0, 0.2]);
    }

    #[test]
    fn normalize_leaves_silence_alone() {
        let mut strip = vec![0.0, 0.0];
        normalize(&mut strip);
        assert_eq!(strip, vec![0.0, 0.0]);
        let mut empty: Vec<f32> = vec![];
        normalize(&mut empty);
        assert!(empty.is_empty());
    }

    #[test]
    fn requested_bucket_counts_are_clamped_into_range() {
        assert_eq!(clamp_buckets(0), MIN_BUCKETS as usize);
        assert_eq!(clamp_buckets(512), 512);
        assert_eq!(clamp_buckets(999_999), MAX_BUCKETS as usize);
    }

    #[test]
    fn a_missing_file_reports_why() {
        let error = peaks_for("/music/does-not-exist.flac", 64).unwrap_err();
        assert!(error.contains("cannot open file"), "{error}");
    }

    #[test]
    fn a_real_file_gives_a_normalized_envelope() {
        let path = format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR"));
        let wave = peaks_for(&path, 128).expect("fixture decodes");
        assert_eq!(wave.peaks.len(), 128);
        assert!(wave.duration_ms > 0, "duration: {}", wave.duration_ms);
        assert!(wave.sample_rate > 0);
        assert!(wave.channels >= 1);
        assert!(wave.peaks.iter().all(|p| (0.0..=1.0).contains(p)));
        let loudest = wave.peaks.iter().copied().fold(0.0f32, f32::max);
        assert!((loudest - 1.0).abs() < 1e-6, "loudest bucket: {loudest}");
    }
}
