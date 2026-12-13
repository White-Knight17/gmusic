//! The crossfade's two in-flight races, driven against the real engine.
//!
//! The reported skip: the crossfade command fires while the track it was asked
//! to fade out still has `overlap` seconds left, but the track ENDS before the
//! engine processes the command — the natural finish advances the queue, and
//! the late fade then treats the freshly started track as its "outgoing",
//! cutting it after the overlap. Two rules close the class, both decided by
//! the engine from what is on air when the command lands:
//!
//! - a crossfade whose declared outgoing track is not the one on air is
//!   **stale**: refused without touching any sink or the generation, so the
//!   track the queue just started keeps playing;
//! - a crossfade whose outgoing sink is already empty (the track ended and the
//!   finish was suppressed by the crossfade-in-flight guard) starts the next
//!   track plainly instead of ramping silence for `overlap` seconds.

use g_music_lib::player::Playing;
use std::io::Write as _;
use std::sync::mpsc;
use std::time::Duration;

use g_music_lib::player::Player;

mod common;

/// A handcrafted mono 8-bit WAV of `seconds` length, written to `dir` under a
/// unique name (the engine keys nothing by path, but two tracks need two
/// files so their ids differ).
fn wav_file(dir: &std::path::Path, name: &str, seconds: f32) -> String {
    let samples = (44_100.0 * seconds) as usize;
    let mut b = Vec::with_capacity(44 + samples);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + samples as u32).to_le_bytes());
    b.extend_from_slice(b"WAVE");
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&44100u32.to_le_bytes());
    b.extend_from_slice(&44100u32.to_le_bytes()); // byte rate
    b.extend_from_slice(&1u16.to_le_bytes()); // block align
    b.extend_from_slice(&8u16.to_le_bytes()); // bits
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(samples as u32).to_le_bytes());
    for index in 0..samples {
        // A quiet ramped wave: audible to the ear, cheap to build.
        let value = (index * 7 % 120) as u8;
        b.push(value);
    }
    let path = dir.join(name);
    std::fs::File::create(&path)
        .and_then(|mut file| file.write_all(&b))
        .expect("write the wav fixture");
    path.to_string_lossy().into_owned()
}

fn meta(path: &str, title: &str) -> Playing {
    Playing {
        song_id: path.to_owned(),
        title: title.to_owned(),
        artist: None,
    }
}

/// A crossfade whose declared outgoing track is not the one on air must not
/// touch the engine: the track the queue just started keeps playing and
/// finishes on its own (the reported skip had the late fade kill it).
#[test]
fn a_stale_crossfade_is_refused_without_touching_the_engine() {
    let _guard = common::AUDIO_MUTEX.lock().expect("audio mutex poisoned");
    let player = Player::try_new().expect("audio device init");
    let dir = tempfile::tempdir().expect("tempdir");

    let a = wav_file(dir.path(), "a.wav", 2.0);
    let b = wav_file(dir.path(), "b.wav", 0.3);

    let (finished, rx) = mpsc::channel::<()>();
    player.play_local(
        a.clone(),
        meta(&a, "a"),
        None,
        move || finished.send(()).expect("finish"),
        move |e| panic!("playback errored: {e}"),
        move |_pos: u64| {},
    );

    // The engine is on air with `a`; this command claims to fade OUT
    // something else, so it is stale no matter what the sinks hold.
    player.crossfade_to_local(
        b.clone(),
        meta(&b, "b"),
        None,
        9.0,
        // The claim names a track that is not on air: stale by definition.
        Some("not-the-track-on-air".to_owned()),
        move || panic!("the stale crossfade must never start its target"),
        move |e| panic!("the refusal must be silent, not an error: {e}"),
        move |_pos: u64| {},
    );

    // `a` keeps the output and finishes on its own.
    rx.recv_timeout(Duration::from_secs(5))
        .expect("a must finish on its own: the stale fade must not have taken the output");
}

/// A crossfade that lands after its outgoing track already ended (the finish
/// was suppressed by the crossfade-in-flight guard) starts the next track
/// plainly: no `overlap` seconds of ramping silence before it is audible.
#[test]
fn a_crossfade_onto_an_ended_track_starts_the_next_one_plain() {
    let _guard = common::AUDIO_MUTEX.lock().expect("audio mutex poisoned");
    let player = Player::try_new().expect("audio device init");
    let dir = tempfile::tempdir().expect("tempdir");

    // Short first track: it ends before the second command lands.
    let a = wav_file(dir.path(), "short-a.wav", 0.3);
    let b = wav_file(dir.path(), "short-b.wav", 0.3);

    let (a_done, rx_a) = mpsc::channel::<()>();
    player.play_local(
        a.clone(),
        meta(&a, "a"),
        None,
        move || a_done.send(()).expect("finish a"),
        move |e| panic!("playback errored: {e}"),
        move |_pos: u64| {},
    );
    rx_a.recv_timeout(Duration::from_secs(5))
        .expect("a finishes on its own");

    // Now the sink of `a` is empty. A crossfade that names `a` as its
    // outgoing must start `b` at once, not ramp silence for 9 seconds.
    let (b_done, rx_b) = mpsc::channel::<()>();
    player.crossfade_to_local(
        b.clone(),
        meta(&b, "b"),
        None,
        9.0,
        // The claim is honest: `a` is what the engine last started. Its
        // sink is empty, so the next track must start plainly.
        Some(a.clone()),
        move || b_done.send(()).expect("finish b"),
        move |e| panic!("playback errored: {e}"),
        move |_pos: u64| {},
    );
    rx_b
        .recv_timeout(Duration::from_secs(4))
        .expect("b must start plainly: the ramp of an empty outgoing is silence");
}

/// The reported skip (2026-12): with the crossfade enabled, the incoming
/// track was audible only for the ramp and then the queue advanced — the
/// fade's poller saw its sink `empty()` right after the hand-over, so the
/// incoming source had drained during the ramp. The contract this pins: the
/// track the fade starts keeps the output for its whole length, never just
/// for the overlap.
#[test]
fn the_crossfaded_track_outlives_the_ramp() {
    let _guard = common::AUDIO_MUTEX.lock().expect("audio mutex poisoned");
    let player = Player::try_new().expect("audio device init");
    let dir = tempfile::tempdir().expect("tempdir");

    // The outgoing still has plenty to play, like the user's album track.
    let a = wav_file(dir.path(), "long-a.wav", 6.0);
    // Long incoming: a healthy fade leaves it on air for ~12 s after the
    // spawn, far past the 2 s ramp.
    let b = wav_file(dir.path(), "long-b.wav", 12.0);

    let (a_done, _rx_a) = mpsc::channel::<()>();
    player.play_local(
        a.clone(),
        meta(&a, "a"),
        None,
        move || a_done.send(()).expect("finish a"),
        move |e| panic!("playback errored: {e}"),
        move |_pos: u64| {},
    );
    // Let `a` be comfortably on air before the fade claims it.
    std::thread::sleep(Duration::from_millis(600));

    let (b_done, rx_b) = mpsc::channel::<()>();
    player.crossfade_to_local(
        b.clone(),
        meta(&b, "b"),
        None,
        2.0,
        Some(a.clone()),
        move || b_done.send(()).expect("finish b"),
        move |e| panic!("playback errored: {e}"),
        move |_pos: u64| {},
    );

    // The ramp is 2 s; a 12 s track must still be on air well past it.
    rx_b
        .recv_timeout(Duration::from_secs(5))
        .expect_err("the incoming drained within the ramp: the fade skipped the track");
    // And it finishes on its own, owning the output the fade handed it.
    rx_b
        .recv_timeout(Duration::from_secs(20))
        .expect("b must finish after its full length, not lose the output at the hand-over");
}
