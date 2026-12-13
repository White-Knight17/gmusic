//! Field reproduction test for a real user library file.
//! Gated by env var so it never runs in CI without a real file:
//!   MBB_TEST_FLAC=/path/track.flac cargo test --test audio_flac_field
//! It only reads the local file: no network, no copying, nothing persisted.

use g_music_lib::player::Playing;
use std::time::Duration;

#[test]
fn audio_flac_field_playback_state_probe() {    let Some(path) = std::env::var("MBB_TEST_FLAC").ok().filter(|p| !p.is_empty()) else {
        println!("MBB_TEST_FLAC not set — nothing to reproduce, skipping by design");
        return;
    };

    let player = g_music_lib::player::Player::try_new().expect("audio device init");
    let (tx, rx) = std::sync::mpsc::channel::<String>();

    let tx_finish = tx.clone();
    let tx_error = tx;
    player.play_local(
        path.clone(),
        Playing { song_id: path, title: "field-probe".into(), artist: None },
        None,
        move || { let _ = tx_finish.send("finished".into()); },
        move |e| { let _ = tx_error.send(format!("error: {e}")); },
        move |_pos_ms: u64| {},
    );

    // Watch position over time: periodic samples tell us playing vs stall.
    let mut last_logged = -1i64;
    for tick in 0..7 {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(msg) => {
                println!("engine reported: {msg}");
                return;
            }
            Err(_) => {
                let elapsed = 500 * (tick + 1);
                let pos = player.get_pos_millis();
                if pos != last_logged {
                    println!("t={elapsed}ms pos={pos}ms — advancing");
                } else {
                    println!("t={elapsed}ms pos={pos}ms — pos NOT advancing");
                }
                last_logged = pos;
            }
        }
    }
    player.stop();
}
