//! 10-band graphic equalizer built as a rodio `Source`.
//!
//! Each band is a peaking biquad (RBJ cookbook) applied per channel. Settings
//! are shared behind an `Arc` so the UI can change gains while audio plays:
//! the source checks a version counter per sample and rebuilds coefficients
//! only when they actually changed.

use rodio::{ChannelCount, Sample, SampleRate, Source};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Centre frequencies (Hz) of the bands.
pub const BANDS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];

/// One-octave-ish bandwidth.
const Q: f32 = 1.4;
pub const MAX_BOOST_DB: f32 = 12.0;
pub const MIN_BOOST_DB: f32 = -12.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqSettings {
    pub enabled: bool,
    /// Pre-amp in dB (negative values keep boosted material from clipping).
    pub preamp_db: f32,
    /// One gain per band, in dB.
    pub gains_db: Vec<f32>,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preamp_db: 0.0,
            gains_db: vec![0.0; BANDS.len()],
        }
    }
}

impl EqSettings {
    /// Clamp everything into the supported range (used by IPC input).
    pub fn sanitized(mut self) -> Self {
        self.preamp_db = self.preamp_db.clamp(-24.0, 12.0);
        let mut gains: Vec<f32> = self
            .gains_db
            .into_iter()
            .map(|g| g.clamp(MIN_BOOST_DB, MAX_BOOST_DB))
            .collect();
        gains.resize(BANDS.len(), 0.0);
        self.gains_db = gains;
        self
    }
}

/// Named presets shared with the UI (gains in dB, low → high).
pub fn preset(name: &str) -> Option<Vec<f32>> {
    let gains: [f32; 10] = match name {
        "flat" => [0.0; 10],
        "rock" => [5.0, 4.0, 3.0, 1.0, -1.0, -1.5, 0.0, 2.0, 3.5, 4.5],
        "pop" => [-1.0, 0.0, 1.5, 3.0, 3.5, 2.5, 0.0, -1.0, -1.5, -1.0],
        "jazz" => [3.0, 2.5, 1.5, 0.0, -1.0, -1.0, 0.0, 1.5, 2.5, 3.0],
        "classical" => [4.0, 3.0, 1.5, 0.0, -0.5, -0.5, 0.0, 2.0, 3.0, 3.5],
        "bass" => [9.0, 8.0, 6.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        "vocal" => [-2.0, -1.5, 0.0, 2.0, 4.0, 4.5, 3.0, 1.0, 0.0, -1.0],
        "treble" => [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 4.0, 6.0, 8.0],
        "electronic" => [5.5, 4.5, 1.5, 0.0, -2.0, 1.0, 2.0, 1.0, 3.0, 4.5],
        "hiphop" => [7.0, 5.5, 2.0, 0.0, -1.5, -1.0, 1.0, 2.5, 0.0, 1.5],
        "acoustic" => [4.0, 3.0, 1.5, 1.0, 1.5, 1.0, 2.5, 3.0, 3.5, 3.0],
        "jpop" => [-1.0, 0.0, 1.0, 2.5, 3.5, 3.0, 2.0, 1.0, 2.0, 1.0],
        "loudness" => [6.5, 5.0, 0.0, -2.5, -3.5, -2.5, 0.0, 3.5, 5.5, 7.0],
        _ => return None,
    };
    Some(gains.to_vec())
}

pub fn preset_names() -> Vec<&'static str> {
    vec![
        "flat",
        "rock",
        "pop",
        "jpop",
        "jazz",
        "classical",
        "electronic",
        "hiphop",
        "acoustic",
        "bass",
        "vocal",
        "treble",
        "loudness",
    ]
}

/// Shared handle handed to the player and updated from the UI.
#[derive(Debug)]
pub struct EqControl {
    settings: RwLock<EqSettings>,
    version: AtomicU64,
}

impl Default for EqControl {
    fn default() -> Self {
        Self {
            settings: RwLock::new(EqSettings::default()),
            version: AtomicU64::new(1),
        }
    }
}

impl EqControl {
    pub fn new(settings: EqSettings) -> Self {
        Self {
            settings: RwLock::new(settings.sanitized()),
            version: AtomicU64::new(1),
        }
    }

    pub fn settings(&self) -> EqSettings {
        self.settings.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    pub fn set(&self, settings: EqSettings) {
        *self.settings.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = settings.sanitized();
        self.version.fetch_add(1, Ordering::SeqCst);
    }

    fn snapshot(&self) -> (u64, EqSettings) {
        let version = self.version.load(Ordering::SeqCst);
        (version, self.settings.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone())
    }
}

/// One peaking biquad (transposed direct form II).
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn peaking(sample_rate: f32, freq: f32, gain_db: f32, q: f32) -> Self {
        if gain_db.abs() < f32::EPSILON {
            // Identity: b0 = 1 keeps the signal untouched.
            return Self {
                b0: 1.0,
                ..Self::default()
            };
        }
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * (freq / sample_rate).clamp(0.0001, 0.49);
        let alpha = w0.sin() / (2.0 * q);
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// A rodio source that applies the shared EQ to every sample.
pub struct EqSource<S: Source> {
    inner: S,
    control: Arc<EqControl>,
    channels: ChannelCount,
    sample_rate: SampleRate,
    /// `filters[channel][band]`
    filters: Vec<Vec<Biquad>>,
    enabled: bool,
    preamp: f32,
    version: u64,
    channel: usize,
}

impl<S: Source> EqSource<S> {
    pub fn new(inner: S, control: Arc<EqControl>) -> Self {
        let mut source = Self {
            channels: inner.channels(),
            sample_rate: inner.sample_rate(),
            inner,
            control,
            filters: Vec::new(),
            enabled: false,
            preamp: 1.0,
            version: 0,
            channel: 0,
        };
        source.refresh(true);
        source
    }

    fn refresh(&mut self, force: bool) {
        let (version, settings) = self.control.snapshot();
        if !force && version == self.version {
            return;
        }
        self.version = version;
        self.enabled = settings.enabled;
        self.preamp = 10f32.powf(settings.preamp_db / 20.0);
        let channels = usize::from(self.channels.max(1));
        self.filters = (0..channels)
            .map(|_| {
                BANDS
                    .iter()
                    .zip(settings.gains_db.iter())
                    .map(|(freq, gain)| {
                        Biquad::peaking(self.sample_rate as f32, *freq, *gain, Q)
                    })
                    .collect()
            })
            .collect();
    }
}

impl<S: Source> Iterator for EqSource<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        // Cheap check: only take the settings lock when they changed.
        if self.control.version.load(Ordering::SeqCst) != self.version {
            self.refresh(false);
        }
        if !self.enabled {
            self.channel = (self.channel + 1) % usize::from(self.channels.max(1));
            return Some(sample);
        }
        let channel = self.channel;
        self.channel = (self.channel + 1) % usize::from(self.channels.max(1));
        let mut out = sample * self.preamp;
        if let Some(bands) = self.filters.get_mut(channel) {
            for filter in bands.iter_mut() {
                out = filter.process(out);
            }
        }
        Some(out.clamp(-1.0, 1.0))
    }
}

impl<S: Source> Source for EqSource<S> {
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
        // Filter memory belongs to the old position: drop it after seeking.
        for channel in self.filters.iter_mut() {
            for filter in channel.iter_mut() {
                filter.reset();
            }
        }
        self.inner.try_seek(pos)
    }
}

/// Load persisted settings; missing/corrupt file falls back to flat.
pub fn load_settings(path: &std::path::Path) -> EqSettings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return EqSettings::default();
    };
    serde_json::from_str::<EqSettings>(&text)
        .map(EqSettings::sanitized)
        .unwrap_or_default()
}

/// Persist settings with the same 0600 hygiene as the rest of the app state.
pub fn save_settings(path: &std::path::Path, settings: &EqSettings) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let parent = path
        .parent()
        .ok_or_else(|| "eq path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&settings.clone().sanitized())
        .map_err(|e| e.to_string())?;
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

    /// Deterministic sine source (`f32`) for DSP assertions.
    /// Low amplitude on purpose: a +12 dB boost must not hit the clipper.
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
        fn channels(&self) -> u16 {
            self.channels
        }
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    fn rms(values: &[f32]) -> f32 {
        (values.iter().map(|v| v * v).sum::<f32>() / values.len() as f32).sqrt()
    }

    fn control(settings: EqSettings) -> Arc<EqControl> {
        Arc::new(EqControl::new(settings))
    }

    #[test]
    fn flat_and_disabled_are_bit_identical() {
        for enabled in [false, true] {
            let settings = EqSettings {
                enabled,
                preamp_db: 0.0,
                gains_db: vec![0.0; BANDS.len()],
            };
            let source = Sine::mono(1_000.0);
            let mut eq = EqSource::new(source, control(settings));
            let out: Vec<f32> = (&mut eq).take(2_000).collect();

            let mut reference = Sine::mono(1_000.0);
            for (i, value) in out.iter().enumerate() {
                assert_eq!(*value, reference.next().unwrap(), "sample {i} changed");
            }
        }
    }

    #[test]
    fn a_band_boosts_its_centre_frequency() {
        let mut gains = vec![0.0; BANDS.len()];
        gains[5] = 12.0; // 1 kHz
        let settings = EqSettings { enabled: true, preamp_db: 0.0, gains_db: gains };
        let source = Sine::mono(1_000.0);
        let mut eq = EqSource::new(source, control(settings));

        // Skip the filter's settling time, then measure.
        for _ in 0..4_800 {
            eq.next();
        }
        let out: Vec<f32> = (&mut eq).take(9_600).collect();
        let boosted = rms(&out);
        let reference = rms(
            &(Sine::mono(1_000.0))
                .skip(4_800)
                .take(9_600)
                .collect::<Vec<f32>>(),
        );

        let gain_db = 20.0 * (boosted / reference).log10();
        assert!(
            (gain_db - 12.0).abs() < 2.0,
            "expected ~+12 dB at the band centre, got {gain_db:.2} dB"
        );
    }

    #[test]
    fn preamp_scales_the_output() {
        let settings = EqSettings { enabled: true, preamp_db: -6.0, gains_db: vec![0.0; BANDS.len()] };
        let mut eq = EqSource::new(
            Sine::mono(440.0),
            control(settings),
        );
        let out: Vec<f32> = (&mut eq).take(1_000).collect();
        let reference: Vec<f32> = (Sine::mono(440.0))
            .take(1_000)
            .collect();
        let ratio = rms(&out) / rms(&reference);
        let gain_db = 20.0 * ratio.log10();
        assert!((gain_db + 6.0).abs() < 0.5, "expected -6 dB, got {gain_db:.2} dB");
    }

    #[test]
    fn live_changes_rebuild_coefficients() {
        let control = control(EqSettings::default());
        let mut eq = EqSource::new(
            Sine::mono(1_000.0),
            Arc::clone(&control),
        );
        let quiet: Vec<f32> = (&mut eq).take(2_000).collect();
        assert!(rms(&quiet) > 0.0);

        let mut gains = vec![0.0; BANDS.len()];
        gains[5] = 12.0;
        control.set(EqSettings { enabled: true, preamp_db: 0.0, gains_db: gains });
        for _ in 0..4_800 {
            eq.next();
        }
        let loud: Vec<f32> = (&mut eq).take(4_800).collect();
        assert!(
            rms(&loud) > rms(&quiet) * 2.0,
            "live gain change did not take effect"
        );
    }

    #[test]
    fn stereo_channels_are_filtered_independently() {
        struct Stereo {
            pos: u64,
            rate: u32,
        }
        impl Iterator for Stereo {
            type Item = f32;
            fn next(&mut self) -> Option<f32> {
                // Interleaved: two samples per frame, so the waveform advances
                // once per frame (otherwise the per-channel rate doubles).
                let t = (self.pos / 2) as f32 / self.rate as f32;
                self.pos += 1;
                Some((2.0 * std::f32::consts::PI * 1_000.0 * t).sin() * AMP)
            }
        }
        impl Source for Stereo {
            fn current_span_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> u16 {
                2
            }
            fn sample_rate(&self) -> u32 {
                self.rate
            }
            fn total_duration(&self) -> Option<Duration> {
                None
            }
        }

        let mut gains = vec![0.0; BANDS.len()];
        gains[5] = 9.0;
        let settings = EqSettings { enabled: true, preamp_db: 0.0, gains_db: gains };
        let mut eq = EqSource::new(Stereo { pos: 0, rate: 48_000 }, control(settings));
        let samples: Vec<f32> = (&mut eq).take(20_000).collect();
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        let right: Vec<f32> = samples.iter().skip(1).step_by(2).copied().collect();
        // Both channels must carry the same boosted energy.
        assert!(rms(&left) > 0.15 && rms(&right) > 0.15);
        assert!((rms(&left) - rms(&right)).abs() < 0.02);
    }

    #[test]
    fn settings_roundtrip_with_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("eq.json");
        assert_eq!(load_settings(&path), EqSettings::default());

        let mut gains = vec![0.0; BANDS.len()];
        gains[0] = 6.5;
        let settings = EqSettings { enabled: true, preamp_db: -3.0, gains_db: gains };
        save_settings(&path, &settings).unwrap();
        assert_eq!(load_settings(&path), settings);

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn settings_are_clamped_and_presets_exist() {
        let sanitized = EqSettings {
            enabled: true,
            preamp_db: 99.0,
            gains_db: vec![99.0, -99.0],
        }
        .sanitized();
        assert_eq!(sanitized.preamp_db, 12.0);
        assert_eq!(sanitized.gains_db.len(), BANDS.len());
        assert_eq!(sanitized.gains_db[0], MAX_BOOST_DB);
        assert_eq!(sanitized.gains_db[1], MIN_BOOST_DB);
        assert_eq!(sanitized.gains_db[2], 0.0);

        for name in preset_names() {
            let gains = preset(name).unwrap();
            assert_eq!(gains.len(), BANDS.len(), "preset {name}");
            assert!(gains.iter().all(|g| (MIN_BOOST_DB..=MAX_BOOST_DB).contains(g)));
        }
        assert!(preset("nope").is_none());
    }
}
