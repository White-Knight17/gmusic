//! Shared guard for tests that open the real audio device.
//! CPAL/ALSA don't tolerate several OutputStreams contending for the
//! default device in one process; audio tests must serialize.

use std::sync::Mutex;

#[allow(non_upper_case_globals)]
pub static AUDIO_MUTEX: Mutex<()> = Mutex::new(());
