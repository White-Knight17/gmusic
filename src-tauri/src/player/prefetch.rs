//! Pre-roll for decoded sources.
//!
//! rodio decodes inside the audio callback. The first callbacks after
//! `Sink::append` pay the codec's cold start (table setup, cold page cache,
//! first-pass branch mispredictions) and that shows up as a burst of ALSA
//! underruns — audible as micro-cuts at the beginning of a track, which then
//! disappear once the decoder is warm.
//!
//! `Prefetch` pulls the first samples on the thread that starts playback, so
//! the callback only reads from memory until the decoder has settled.
//!
//! The prefetched window belongs to the position it was decoded at, so
//! `try_seek` drops it before forwarding the seek.

use std::collections::VecDeque;
use std::time::Duration;

use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};

/// Samples kept ready ahead of the audio callback.
const PREROLL: Duration = Duration::from_millis(800);

/// A source whose first `PREROLL` worth of samples was decoded eagerly.
pub struct Prefetch<S: Source> {
    inner: S,
    head: VecDeque<Sample>,
}

impl<S: Source> Prefetch<S> {
    /// Decode the head of `inner` right now, on the calling thread.
    ///
    /// `inner` keeps its own state, so after the head drains playback resumes
    /// exactly where the pre-roll stopped.
    pub fn new(mut inner: S) -> Self {
        let rate = inner.sample_rate() as usize;
        let channels = usize::from(inner.channels().max(1));
        let wanted = (rate * channels * PREROLL.as_millis() as usize) / 1000;
        let mut head = VecDeque::with_capacity(wanted.min(1 << 20));
        for _ in 0..wanted {
            match inner.next() {
                Some(sample) => head.push_back(sample),
                None => break,
            }
        }
        Self { inner, head }
    }
}

impl<S: Source> Iterator for Prefetch<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Self::Item> {
        match self.head.pop_front() {
            Some(sample) => Some(sample),
            None => self.inner.next(),
        }
    }
}

impl<S: Source> Source for Prefetch<S> {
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

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        // The head was decoded for the old position: play nothing stale.
        self.head.clear();
        self.inner.try_seek(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts what was pulled and can pretend to seek.
    struct Counting {
        produced: usize,
        total: usize,
        position: usize,
    }

    impl Iterator for Counting {
        type Item = Sample;

        fn next(&mut self) -> Option<Self::Item> {
            if self.position >= self.total {
                return None;
            }
            self.position += 1;
            self.produced += 1;
            Some(self.position as f32)
        }
    }

    impl Source for Counting {
        fn current_span_len(&self) -> Option<usize> {
            None
        }

        fn channels(&self) -> ChannelCount {
            1
        }

        fn sample_rate(&self) -> SampleRate {
            8_000
        }

        fn total_duration(&self) -> Option<Duration> {
            Some(Duration::from_secs(self.total as u64))
        }

        fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
            // 8 kHz: eight samples per millisecond.
            self.position = ((pos.as_millis() as usize) * 8).min(self.total);
            Ok(())
        }
    }

    fn source() -> Counting {
        Counting { produced: 0, total: 100_000, position: 0 }
    }

    #[test]
    fn decodes_the_head_on_construction() {
        let inner = source();
        let prefetch = Prefetch::new(inner);
        // 800 ms at 8 kHz mono.
        assert_eq!(prefetch.head.len(), 6_400);
        assert_eq!(prefetch.inner.produced, 6_400);
    }

    #[test]
    fn yields_the_prefetched_samples_in_order_then_continues() {
        let mut prefetch = Prefetch::new(source());
        for expected in 1..=6_400 {
            assert_eq!(prefetch.next(), Some(expected as f32));
        }
        // The next sample is the one right after the pre-rolled window.
        assert_eq!(prefetch.next(), Some(6_401.0));
    }

    #[test]
    fn a_short_source_ends_without_padding() {
        let inner = Counting { produced: 0, total: 10, position: 0 };
        let mut prefetch = Prefetch::new(inner);
        for expected in 1..=10 {
            assert_eq!(prefetch.next(), Some(expected as f32));
        }
        assert_eq!(prefetch.next(), None);
    }

    #[test]
    fn seeking_drops_the_stale_head() {
        let mut prefetch = Prefetch::new(source());
        prefetch.try_seek(Duration::from_secs(5)).unwrap();
        // Without clearing, this would replay the samples decoded at 0.
        assert_eq!(prefetch.next(), Some(40_001.0));
    }
}
