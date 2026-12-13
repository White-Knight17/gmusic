//! Reproduce the app-like call context: tauri commands run play_local from
//! a tokio worker thread. If playback stalls only under this context, the
//! engine is fine but its spawn origin matters.

use g_music_lib::player::{Player, Playing};
use std::time::Duration;

mod common;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::await_holding_lock)]
async fn audio_tokio_context_playback_advances() {
    let _guard = common::AUDIO_MUTEX.lock().expect("audio mutex poisoned");
    let path = std::env::var("MBB_TEST_FLAC")
        .ok()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")));

    let player = std::sync::Arc::new(Player::try_new().expect("audio device init"));
    // Mimic an async command handler: engine call comes from the runtime.
    let player_for_task = std::sync::Arc::clone(&player);
    let handle = tokio::task::spawn_blocking(move || {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let tx_finish = tx.clone();
        player_for_task.play_local(
            path.clone(),
            Playing { song_id: path, title: "tokio-ctx".into(), artist: None },
            None,
            move || { let _ = tx_finish.send("finished".into()); },
            move |e| { let _ = tx.send(format!("error: {e}")); },
            move |_pos_ms: u64| {},
        );
        rx
    });

    let rx = handle.await.unwrap();
    let mut saw_progress = false;
    let mut verdict: Option<String> = None;
    for tick in 0..6 {
        match rx.try_recv() {
            Ok(msg) => {
                println!("engine reported: {msg}");
                if msg.starts_with("error") {
                    panic!("engine errored: {msg}");
                }
                // "finished" is the happy path (short fixtures can drain
                // before the first position sample).
                verdict = Some(msg);
                break;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                let pos = player.get_pos_millis();
                println!("t={}ms pos={pos}ms", 500 * (tick + 1));
                if pos > 0 {
                    saw_progress = true;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => panic!("player dropped without finish"),
        }
    }
    player.stop();
    // Success = engine finished cleanly OR position advanced while playing.
    assert!(
        verdict.is_some() || saw_progress,
        "playback neither advanced nor finished under tokio context"
    );
}
