//! Engine diagnostics. Reproduces exactly the Player flow (clear, play,
//! spawn thread, open file, decode, append, poll) and contrasts it with
//! an in-thread append so any difference attributes to the right layer.
//!
//! Optional real-file reproduction: MBB_TEST_FLAC=/path/track.flac

mod common;

use rodio::Sink;
use std::sync::Arc;
use std::time::Duration;

fn fixture_path() -> String {
    std::env::var("MBB_TEST_FLAC")
        .ok()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")))
}

fn build_sink() -> Arc<Sink> {
    let stream_handle = rodio::OutputStreamBuilder::open_default_stream()
        .expect("default audio output stream");
    // Keep the stream alive for the whole test; forget leaks it deliberately.
    let mixer = stream_handle.mixer();
    let sink = Arc::new(Sink::connect_new(mixer));
    std::mem::forget(stream_handle);
    sink
}

fn decode_file(path: &str) -> rodio::Decoder<std::io::BufReader<std::fs::File>> {
    let file = std::fs::File::open(path).expect("fixture open");
    let len = file.metadata().expect("metadata").len();
    rodio::Decoder::builder()
        .with_data(std::io::BufReader::new(file))
        .with_seekable(true)
        .with_byte_len(len)
        .build()
        .expect("decode")
}

#[test]
fn spawned_thread_append_mirrors_player_flow() {
    let _guard = common::AUDIO_MUTEX.lock().expect("audio mutex poisoned");
    let sink = build_sink();
    let path = fixture_path();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let sink_for_thread = Arc::clone(&sink);
    std::thread::spawn(move || {
        sink_for_thread.clear();
        sink_for_thread.play();
        sink_for_thread.append(decode_file(&path));
        std::thread::sleep(Duration::from_millis(50));
        eprintln!(
            "[spawned] after append — len={}, paused={}, volume={}",
            sink_for_thread.len(),
            sink_for_thread.is_paused(),
            sink_for_thread.volume()
        );
        let started = std::time::Instant::now();
        loop {
            if sink_for_thread.empty() {
                tx.send(format!("drained after {:?}", started.elapsed())).unwrap();
                return;
            }
            if started.elapsed() > Duration::from_millis(2000) {
                let pos = sink_for_thread.get_pos();
                tx.send(format!(
                    "stalled: len={} paused={} pos={pos:?}",
                    sink_for_thread.len(),
                    sink_for_thread.is_paused()
                ))
                .unwrap();
                return;
            }
            if sink_for_thread.is_paused() {
                tx.send(format!(
                    "paused during playback: len={}",
                    sink_for_thread.len()
                ))
                .unwrap();
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });

    let outcome = rx
        .recv_timeout(Duration::from_secs(6))
        .unwrap_or_else(|_| "timeout".into());
    eprintln!("spawned-thread outcome: {outcome}");
    let stalled = outcome.starts_with("stalled") || outcome == "timeout";
    assert!(!stalled, "spawned-thread append reproduces user stall: {outcome}");
    assert!(
        !outcome.starts_with("paused"),
        "sink got paused during playback: {outcome}"
    );
}
