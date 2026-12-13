//! Native Opus decoding (Ogg, RFC 7845) via the pure-Rust `opus-pure` crate.
//!
//! Symphonia has no Opus decoder, so `.opus` files used to go through the
//! system ffmpeg transcoder. This source removes that runtime dependency:
//! packets are decoded in-process and exposed as a regular rodio `Source`.

use opus_pure::{OggOpusReader, OpusDecoder};
use rodio::{ChannelCount, SampleRate, Source};
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::time::Duration;

/// 120 ms at 48 kHz: the codec's maximum frame, used as the decode budget.
const MAX_FRAME: usize = 5_760;

pub struct OpusSource<R: Read + Seek> {
    reader: OggOpusReader<R>,
    decoder: OpusDecoder,
    channels: usize,
    gain: f32,
    /// Interleaved samples pending to be yielded.
    buffer: Vec<f32>,
    cursor: usize,
    /// Samples per channel still to discard (encoder pre-skip).
    pre_skip: usize,
    stream_pre_skip: usize,
}

impl OpusSource<BufReader<File>> {
    /// Open a `.opus` file from disk.
    pub fn open(path: &str) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("cannot open file: {e}"))?;
        Self::new(BufReader::new(file))
    }
}

impl<R: Read + Seek> OpusSource<R> {
    pub fn new(source: R) -> Result<Self, String> {
        let reader = OggOpusReader::new(source).map_err(|e| format!("opus: {e}"))?;
        let head = reader.head().clone();
        let channels = head.channel_count as usize;
        let decoder = head.decoder(48_000).map_err(|e| format!("opus: {e}"))?;
        let gain = 10f32.powf(head.output_gain_db() / 20.0);
        let pre_skip = head.pre_skip as usize;
        Ok(Self {
            reader,
            decoder,
            channels,
            gain,
            buffer: Vec::new(),
            cursor: 0,
            pre_skip,
            stream_pre_skip: pre_skip,
        })
    }

    /// Decode the next packet into `buffer`. False means end of stream.
    fn fill(&mut self) -> Result<bool, String> {
        loop {
            let Some(packet) = self
                .reader
                .read_packet()
                .map_err(|e| format!("opus: {e}"))?
            else {
                return Ok(false);
            };
            let mut pcm = vec![0f32; MAX_FRAME * self.channels];
            let frames = self
                .decoder
                .decode(&packet.data, MAX_FRAME, &mut pcm)
                .map_err(|e| format!("opus: {e}"))?;
            if frames == 0 {
                continue;
            }
            pcm.truncate(frames * self.channels);
            if self.pre_skip > 0 {
                let drop = (self.pre_skip * self.channels).min(pcm.len());
                pcm.drain(0..drop);
                self.pre_skip -= drop / self.channels;
            }
            if (self.gain - 1.0).abs() > f32::EPSILON && self.gain > 0.0 {
                for sample in pcm.iter_mut() {
                    *sample *= self.gain;
                }
            }
            if pcm.is_empty() {
                continue;
            }
            self.buffer = pcm;
            self.cursor = 0;
            return Ok(true);
        }
    }

    fn seek_error(message: String) -> rodio::source::SeekError {
        rodio::source::SeekError::Other(Box::new(std::io::Error::other(message)))
    }
}

impl<R: Read + Seek> Iterator for OpusSource<R> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.cursor >= self.buffer.len() && !self.fill().unwrap_or(false) {
            return None;
        }
        let value = self.buffer[self.cursor];
        self.cursor += 1;
        Some(value)
    }
}

impl<R: Read + Seek> Source for OpusSource<R> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        self.channels as u16
    }

    fn sample_rate(&self) -> SampleRate {
        48_000
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.reader
            .rewind()
            .map_err(|e| Self::seek_error(format!("opus seek: {e}")))?;
        self.decoder
            .reset_state()
            .map_err(|e| Self::seek_error(format!("opus seek: {e}")))?;
        self.buffer.clear();
        self.cursor = 0;
        self.pre_skip = self.stream_pre_skip;

        // Coarse seek: decode and discard up to the requested position.
        let mut remaining = (pos.as_secs_f64() * 48_000.0) as usize;
        while remaining > 0 {
            if !self
                .fill()
                .map_err(Self::seek_error)?
            {
                break;
            }
            let frames = self.buffer.len() / self.channels;
            if frames <= remaining {
                remaining -= frames;
                self.buffer.clear();
                self.cursor = 0;
            } else {
                self.cursor = remaining * self.channels;
                remaining = 0;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        format!("{}/tests/fixtures/sine.opus", env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn decodes_the_opus_fixture_natively() {
        let mut source = OpusSource::open(&fixture()).unwrap();
        assert_eq!(source.channels(), 1);
        assert_eq!(source.sample_rate(), 48_000);

        let mut samples = Vec::new();
        for sample in source.by_ref().take(20_000) {
            samples.push(sample);
        }
        assert!(
            samples.len() > 10_000,
            "expected ~0.32 s of audio, got {} samples",
            samples.len()
        );
        let peak = samples.iter().fold(0f32, |max, v| max.max(v.abs()));
        assert!(peak > 0.05 && peak <= 1.1, "unexpected peak {peak}");
    }

    #[test]
    fn seek_repositions_and_keeps_decoding() {
        let mut source = OpusSource::open(&fixture()).unwrap();
        source
            .try_seek(Duration::from_millis(200))
            .expect("seek within the fixture");

        let next: Vec<f32> = (0..200).filter_map(|_| source.next()).collect();
        assert_eq!(next.len(), 200, "seek left the stream undecodable");
        assert!(next.iter().all(|v| v.is_finite()));
    }
}
