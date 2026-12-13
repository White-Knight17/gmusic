//! End-to-end audio smoke test: engine -> cpal -> system output.
//! Requires an actual audio device on the runner/host (dev box has one).
//! Runs a real 0.3s fixture through Player::play_local and asserts that
//! playback completed (on_finish fires) within a bounded time.

use g_music_lib::player::Playing;
use std::sync::mpsc;
use std::time::Duration;

use g_music_lib::player::Player;

mod common;

#[test]
fn audio_smoke_play_local_fixture_till_end() {
    let _guard = common::AUDIO_MUTEX.lock().expect("audio mutex poisoned");
    let player = Player::try_new().expect("audio device init");
    let (tx, rx) = mpsc::channel::<()>();

    // One real fixture that exercises the mp3 bundle path.
    let fixture = format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR"));
    let meta = Playing {
        song_id: fixture.clone(),
        title: "smoke-sine".into(),
        artist: None,
    };
    player.play_local(
        fixture,
        meta,
        None,
        move || tx.send(()).unwrap(),
        move |e| panic!("playback errored: {e}"),
        move |_pos_ms: u64| {},
    );

    // 0.3s of audio; 5s bound for machine slack.
    rx.recv_timeout(Duration::from_secs(5))
        .expect("on_finish should fire after the track ends");
}
