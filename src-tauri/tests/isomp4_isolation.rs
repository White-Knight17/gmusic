//! Isolation integration test: probe an M4A fixture with symphonia directly,
//! no rodio, to attribute "Unrecognized format" to the right layer.

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

#[test]
fn symphonia_probe_hintless_matches_rodio_auto_decode() {
    let file = std::fs::File::open(format!(
        "{}/tests/fixtures/sine.m4a",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("fixture open");
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let hint = Hint::new();

    let result = symphonia::default::get_probe().format(
        &hint,
        mss,
        &Default::default(),
        &MetadataOptions::default(),
    );
    if let Err(e) = result {
        panic!("hintless probe failed: {e}");
    }
}

#[test]
fn symphonia_probe_mime_only_matches_rodio_behavior() {
    let file = std::fs::File::open(format!(
        "{}/tests/fixtures/sine.m4a",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("fixture open");
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.mime_type("audio/mp4");

    let result = symphonia::default::get_probe().format(
        &hint,
        mss,
        &Default::default(),
        &MetadataOptions::default(),
    );
    if let Err(e) = result {
        panic!("mime-only probe failed (matches rodio's new_mp4 path?): {e}");
    }
}

#[test]
fn symphonia_probe_knows_m4a() {
    let file = std::fs::File::open(format!(
        "{}/tests/fixtures/sine.m4a",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("fixture open");
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.mime_type("audio/mp4");
    hint.with_extension("m4a");

    let mut probed = symphonia::default::get_probe()
        .format(&hint, mss, &Default::default(), &MetadataOptions::default())
        .expect("symphonia must recognize an m4a container");

    let track = probed
        .format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .cloned()
        .expect("no audio track with_CODEC_TYPE_NULL");
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .expect("unsupported codec");

    let mut samples: u64 = 0;
    loop {
        let packet = match probed.format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(_)) => break, // end of stream
            Err(e) => panic!("unexpected format error: {e}"),
        };
        if packet.track_id() != track.id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let mut buf = SampleBuffer::<i16>::new(2048, *decoded.spec());
                buf.copy_interleaved_ref(decoded);
                samples += buf.samples().len() as u64;
            }
            Err(_) => continue, // skip bad packets
        }
    }
    assert!(samples > 0, "expected decoded samples from m4a");
}
