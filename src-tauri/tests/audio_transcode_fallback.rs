//! Integration: an Opus fixture plays end to end through the native decoder
//! (opus-pure), without the ffmpeg transcoder. Requires the audio device —
//! dev-box test (CI runs `--lib` only).

use g_music_lib::player::{Player, Playing};
use std::time::Duration;

#[test]
fn audio_opus_fixture_plays_natively() {
    let path = format!("{}/tests/fixtures/sine.opus", env!("CARGO_MANIFEST_DIR"));
    let player = Player::try_new().expect("audio device init");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    player.play_local(
        path.clone(),
        Playing { song_id: path, title: "opus-native".into(), artist: None },
        None,
        {
            let tx = tx.clone();
            move || {
                let _ = tx.send("finished".into());
            }
        },
        move |e| {
            let _ = tx.send(format!("error: {e}"));
        },
        move |_pos_ms: u64| {},
    );

    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(msg) => assert_eq!(msg, "finished", "opus must play natively, got: {msg}"),
        Err(_) => panic!("timeout waiting for native opus playback"),
    }
}
