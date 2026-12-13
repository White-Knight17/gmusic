/// A failed open must keep a working stream, and only replace a dead state.
///
/// The verifier caught this commit regressing the baseline: asking for a device
/// that then wedges threw away an `Open` output and silenced playback that was
/// fine. The review's R3-002 added the other half: an `Open` whose stream has
/// already failed is not a stream worth keeping either.
#[test]
fn a_failed_open_only_replaces_a_state_that_was_already_dead() {
    let closed = super::OutputState::Closed {
        reason: "no device".to_string(),
    };
    assert!(
        super::replaces_output_on_failure(&closed, false),
        "a closed state takes the new reason"
    );

    let live = super::OutputState::Open(Box::new(super::Output::detached()));
    assert!(
        !super::replaces_output_on_failure(&live, false),
        "a working stream survives a failed reopen"
    );
    assert!(
        super::replaces_output_on_failure(&live, true),
        "a stream that already reported a failure is not worth keeping"
    );
}

use std::io::Cursor;

use crate::player::decode::*;
use super::*;
use rodio::Source;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Minimal PCM WAV, one channel, 4 samples, built by hand.
pub fn tiny_wav() -> Vec<u8> {
    // RIFF header: "WAVE", fmt chunk (PCM, mono, u8, 8-bit samples), data chunk.
    let mut b = vec![];
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&36u32.to_le_bytes()); // size of the rest (36 bytes)
    b.extend_from_slice(b"WAVE");
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&44100u32.to_le_bytes()); // sample rate
    b.extend_from_slice(&44100u32.to_le_bytes()); // byte rate
    b.extend_from_slice(&1u16.to_le_bytes()); // block align
    b.extend_from_slice(&8u16.to_le_bytes()); // bits
    b.extend_from_slice(b"data");
    b.extend_from_slice(&4u32.to_le_bytes()); // data chunk size
    b.extend_from_slice(&[1u8, 42, 200, 128]); // 4 samples
    b
}

#[test]
fn transcodable_extension_matrix() {
    for ext in ["wma", "ape", "ofr", "tta", "spx", "mpc", "ac3", "dts"] {
        assert!(is_transcodable(&format!("track.{ext}")), "{ext} must transcode");
    }
    for ext in ["mp3", "flac", "wav", "ogg", "m4a", "aac", "aiff", "opus"] {
        assert!(!is_transcodable(&format!("track.{ext}")), "{ext} decodes natively");
    }
    assert!(is_opus("track.opus"));
    assert!(is_opus("TRACK.OPUS"));
    assert!(!is_opus("track.ogg"));
}

#[test]
fn decode_wav_counts_every_sample() {
    let bytes = tiny_wav();
    let sample_count = decode_wav_sample_count(&Cursor::new(bytes)).unwrap();
    assert_eq!(sample_count, 4);
}

#[test]
fn decode_all_supported_format_fixtures() {
    // Real decoders against real files — pins the core playback path
    // (local library scans these). No audio output needed.
    for name in [
        "sine.mp3",
        "sine.flac",
        "sine.ogg",
        "sine.m4a",
        "sine.aiff",
        "sine-alac.m4a",
    ] {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let samples = decode_local_path_sample_count(&path)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(samples > 0, "{name}: expected audio samples");
    }
}

#[test]
fn opus_is_decoded_natively_with_opus_pure() {
    // Symphonia has no Opus decoder, so `.opus` goes through our own
    // source backed by opus-pure (no system ffmpeg needed).
    let path = format!("{}/tests/fixtures/sine.opus", env!("CARGO_MANIFEST_DIR"));
    let (source, temp) = prepare_local(&path).expect("native opus decode");
    assert!(temp.is_none(), "opus must not go through the transcoder");
    let samples = source.count();
    assert!(samples > 10_000, "expected audio samples, got {samples}");
}

#[test]
fn decode_each_format_independently() {
    for name in ["sine.mp3", "sine.flac", "sine.ogg", "sine.m4a", "sine.wav-missing-ok"] {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let result = decode_local_path_sample_count(&path);
        let ok = matches!(result, Ok(n) if n > 0);
        println!("decode {name}: {}", if ok { "OK" } else { "FAIL" });
        if let Some(e) = result.err() { println!("   detail: {e}") }
    }
}

fn decode_local_path_sample_count(path: &str) -> Result<u64, String> {
    decode_rodio_testfile(std::fs::File::open(path).map_err(|e| e.to_string())?)
}

fn decode_rodio_testfile(file: std::fs::File) -> Result<u64, String> {
    let len = file
        .metadata()
        .map_err(|e| e.to_string())?
        .len();
    // Local files are seekable AND known length: rodio's defaults are
    // streaming, and the MP4 sniffer requires both.
    let source = rodio::Decoder::builder()
        .with_data(std::io::BufReader::new(file))
        .with_seekable(true)
        .with_byte_len(len)
                    .with_gapless(true)
        .build()
        .map_err(|e| format!("decode failed: {e}"))?;
    Ok(source.count() as u64)
}

#[test]
fn truncated_body_is_retried_once_and_transport_errors_are_not() {
    // One body failure then success: exactly two attempts, data returned.
    let mut attempts = 0;
    let recovered = fetch_with_retry(|| {
        attempts += 1;
        if attempts == 1 {
            Err(StreamFetchError::Body("stream body failed: reset".into()))
        } else {
            Ok(Cursor::new(b"OK".to_vec()))
        }
    });
    assert_eq!(recovered.unwrap().get_ref().as_slice(), b"OK");
    assert_eq!(attempts, 2);

    // Two body failures: both causes are reported.
    let mut attempts = 0;
    let failed = fetch_with_retry(|| {
        attempts += 1;
        Err(StreamFetchError::Body(format!("body {attempts}")))
    });
    let message = failed.unwrap_err();
    assert!(message.contains("body 1") && message.contains("body 2"), "{message}");
    assert_eq!(attempts, 2);

    // HTTP status errors are reported immediately, never retried.
    let mut attempts = 0;
    let status = fetch_with_retry(|| {
        attempts += 1;
        Err(StreamFetchError::Transport("stream fetch failed: HTTP 500".into()))
    });
    assert_eq!(status.unwrap_err(), "stream fetch failed: HTTP 500");
    assert_eq!(attempts, 1);
}

#[tokio::test]
async fn streams_mp3_without_buffering_and_reports_no_seek() {
    let server = MockServer::start().await;
    let bytes = include_bytes!("../../tests/fixtures/sine.mp3").to_vec();
    Mock::given(method("GET"))
        .and(path("/rest/stream"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(&server)
        .await;

    let url = format!("{}/rest/stream?id=1", server.uri());
    let (samples, seek_refused) = std::thread::spawn(move || {
        let mut source = decode_stream(&url).expect("mp3 streams without buffering");
        let samples = (&mut source).take(20_000).count();
        let seek_refused = source
            .try_seek(std::time::Duration::from_secs(1))
            .is_err();
        (samples, seek_refused)
    })
    .join()
    .unwrap();

    assert!(samples > 0, "the stream produced no audio");
    assert!(seek_refused, "a streaming source must not claim to seek");
}

#[tokio::test]
async fn fetch_stream_downloads_the_body() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rest/stream"))
        .respond_with(ResponseTemplate::new(200).set_body_string("MP3DATABYTES"))
        .mount(&server)
        .await;

    // reqwest::blocking manages its own runtime; run it on an OS thread
    // (as production will) so the tokio test runtime is untouched.
    let url = format!("{}/rest/stream?id=1", server.uri());
    let handle = std::thread::spawn(move || fetch_stream_blocking(&url).unwrap());
    let cursor = handle.join().unwrap();
    let bytes = cursor.get_ref().clone();
    assert_eq!(bytes, b"MP3DATABYTES");
}

/// Decode the cursor and return the number of interleaved audio samples.
/// Test-only: WAV so tests can handcraft valid audio without fixtures.
fn decode_wav_sample_count(cursor: &Cursor<Vec<u8>>) -> Result<u64, String> {
    let source =
        rodio::Decoder::new_wav(cursor.clone()).map_err(|e| format!("decode failed: {e}"))?;
    Ok(source.count() as u64)
}

// ---- T14 / S11: multichannel, downmix, channel map, passthrough ----

/// −3 dB, the downmix gain both standards use (1/√2). Spelled out here instead
/// of copying the engine's constant, so the test fails if the gain changes.
fn surround() -> f32 {
    0.5f32.sqrt()
}

/// A 5.1 frame in the order every supported container uses (FL FR FC LFE BL BR),
/// which is also ALSA's standard 6-channel order.
fn frame_51(fl: f32, fr: f32, fc: f32, lfe: f32, bl: f32, br: f32) -> [f32; 6] {
    [fl, fr, fc, lfe, bl, br]
}

#[test]
fn the_mixing_decision_follows_the_output_channel_count() {
    use crate::player::decode::mixing_for;
    // A device that takes the file's channels gets them, untouched.
    assert_eq!(mixing_for(6, 6), Mixing::Direct);
    assert_eq!(mixing_for(8, 8), Mixing::Direct);
    assert_eq!(mixing_for(2, 2), Mixing::Direct);
    // More channels than the output: the documented downmix, never a truncation.
    assert_eq!(mixing_for(6, 2), Mixing::Downmix);
    assert_eq!(mixing_for(8, 2), Mixing::Downmix);
    // A stereo-only device and a 6-channel device both keep 8-channel files
    // honest: nothing is dropped, so 7.1 goes through the same downmix.
    assert_eq!(mixing_for(8, 6), Mixing::Downmix);
    // Mono into stereo is a duplication, not a downmix (same sample in both).
    assert_eq!(mixing_for(1, 2), Mixing::Direct);
    assert_eq!(mixing_for(0, 2), Mixing::Direct);
}

#[test]
fn the_layout_name_is_the_standard_one() {
    use crate::player::decode::layout_name;
    assert_eq!(layout_name(1), "mono");
    assert_eq!(layout_name(2), "stereo");
    assert_eq!(layout_name(3), "3.0");
    assert_eq!(layout_name(4), "4.0");
    assert_eq!(layout_name(5), "5.0");
    assert_eq!(layout_name(6), "5.1");
    assert_eq!(layout_name(7), "6.1");
    assert_eq!(layout_name(8), "7.1");
    assert_eq!(layout_name(0), "unknown");
}

#[test]
fn front_left_and_right_keep_unity_and_the_centre_is_audible_in_both() {
    use crate::player::decode::downmix_frame;

    // Stereo content is the front pair, at full level.
    let mut out = [0.0f32; 2];
    downmix_frame(&frame_51(0.5, 0.25, 0.0, 0.0, 0.0, 0.0), &mut out);
    assert_eq!(out, [0.5, 0.25]);

    // A centre-only signal reaches BOTH channels: -3 dB is the standard gain,
    // and a silent drop (the bug this replaces) would give [0.0, 0.0].
    let mut centre = [0.0f32; 2];
    downmix_frame(&frame_51(0.0, 0.0, 1.0, 0.0, 0.0, 0.0), &mut centre);
    assert!((centre[0] - surround()).abs() < 1e-6, "{centre:?}");
    assert!((centre[1] - surround()).abs() < 1e-6, "{centre:?}");
    assert!(centre[0] > 0.0 && centre[1] > 0.0, "centre must be audible in both");
}

#[test]
fn surrounds_go_to_their_own_side_and_lfe_is_attenuated_into_both() {
    use crate::player::decode::downmix_frame;
    let mut out = [0.0f32; 2];

    // Back left only: -3 dB into the left channel, nothing into the right.
    downmix_frame(&frame_51(0.0, 0.0, 0.0, 0.0, 1.0, 0.0), &mut out);
    assert!((out[0] - surround()).abs() < 1e-6, "{out:?}");
    assert!(out[1].abs() < 1e-6, "back left must not leak into the right: {out:?}");

    // Back right only, mirrored.
    downmix_frame(&frame_51(0.0, 0.0, 0.0, 0.0, 0.0, 1.0), &mut out);
    assert!(out[0].abs() < 1e-6, "{out:?}");
    assert!((out[1] - surround()).abs() < 1e-6, "{out:?}");

    // LFE is attenuated (-6 dB, 0.5) and present in both, never dropped silently.
    downmix_frame(&frame_51(0.0, 0.0, 0.0, 1.0, 0.0, 0.0), &mut out);
    assert!((out[0] - 0.5).abs() < 1e-6, "{out:?}");
    assert!((out[1] - 0.5).abs() < 1e-6, "{out:?}");
}

#[test]
fn three_five_and_eight_channel_layouts_use_the_same_rule() {
    use crate::player::decode::downmix_frame;
    let mut out = [0.0f32; 2];

    // 3.0: FL FR FC.
    downmix_frame(&[0.5, 0.25, 0.25], &mut out);
    assert!((out[0] - (0.5 + 0.25 * surround())).abs() < 1e-6, "{out:?}");
    assert!((out[1] - (0.25 + 0.25 * surround())).abs() < 1e-6, "{out:?}");

    // 5.0 (no LFE): FL FR FC BL BR.
    downmix_frame(&[0.5, 0.25, 0.0, 0.5, 0.25], &mut out);
    assert!((out[0] - (0.5 + 0.5 * surround())).abs() < 1e-6, "{out:?}");
    assert!((out[1] - (0.25 + 0.25 * surround())).abs() < 1e-6, "{out:?}");

    // 7.1: FL FR FC LFE BL BR SL SR — both surround pairs on their own side.
    downmix_frame(&[0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.5, 0.0], &mut out);
    assert!((out[0] - surround()).abs() < 1e-6, "two left surrounds at -3 dB: {out:?}");
    assert!(out[1].abs() < 1e-6, "{out:?}");

    // An unknown channel count is still summed as L/R pairs, never silently
    // reduced to the first two samples.
    downmix_frame(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0], &mut out);
    assert!(out[0].abs() < 1e-6, "{out:?}");
    assert!((out[1] - surround()).abs() < 1e-6, "the 8th channel is the right surround: {out:?}");
}

#[test]
fn a_full_scale_sum_is_clamped_instead_of_wrapping() {
    use crate::player::decode::downmix_frame;
    let mut out = [0.0f32; 2];
    downmix_frame(&frame_51(1.0, 1.0, 1.0, 1.0, 1.0, 1.0), &mut out);
    assert_eq!(out, [1.0, 1.0]);
    downmix_frame(&frame_51(-1.0, -1.0, -1.0, -1.0, -1.0, -1.0), &mut out);
    assert_eq!(out, [-1.0, -1.0]);
}

#[test]
fn the_downmix_source_feeds_two_channels_and_keeps_the_frame_timing() {
    use crate::player::decode::StereoDownmix;
    // Two 5.1 frames, centre only.
    let mut flat = Vec::new();
    for _ in 0..2 {
        flat.extend_from_slice(&frame_51(0.0, 0.0, 1.0, 0.0, 0.0, 0.0));
    }
    let source = rodio::buffer::SamplesBuffer::new(6, 48_000, flat);
    let mut downmix = StereoDownmix::new(source);
    assert_eq!(rodio::Source::channels(&downmix), 2, "the sink sees stereo");
    assert_eq!(rodio::Source::sample_rate(&downmix), 48_000);
    let samples: Vec<f32> = (&mut downmix).collect();
    assert_eq!(samples.len(), 4, "2 frames x 2 channels");
    assert!(samples.iter().all(|sample| *sample > 0.7), "{samples:?}");
}

#[test]
fn stereo_passes_through_the_downmix_source_untouched() {
    use crate::player::decode::StereoDownmix;
    let source = rodio::buffer::SamplesBuffer::new(2, 44_100, vec![0.1, -0.2, 0.3, -0.4]);
    let mut stereo = StereoDownmix::new(source);
    let samples: Vec<f32> = (&mut stereo).collect();
    assert_eq!(samples, vec![0.1, -0.2, 0.3, -0.4]);
}

#[test]
fn rodios_shared_mixer_truncates_channels_so_the_engine_must_downmix_first() {
    // This is the exact path `Sink::append` takes: mixer(device channels) ->
    // UniformSourceIterator. With 6-channel input it keeps the first two
    // samples of each frame and discards the rest, which is why the engine
    // wraps the source instead of handing it over.
    let mut samples = Vec::new();
    for _ in 0..4 {
        samples.extend_from_slice(&frame_51(1.0, 2.0, 3.0, 4.0, 5.0, 6.0));
    }
    let source = rodio::buffer::SamplesBuffer::new(6, 48_000, samples);
    let (mixer, mixer_out) = rodio::mixer::mixer(2, 48_000);
    mixer.add(source);
    let converted: Vec<f32> = mixer_out.take(8).collect();
    assert_eq!(
        converted,
        vec![1.0, 2.0, 1.0, 2.0, 1.0, 2.0, 1.0, 2.0],
        "rodio drops everything past FL/FR: the engine cannot rely on it"
    );
}

// ---- S11c: AC-3 / DTS passthrough framing (unverified on hardware) ----

#[test]
fn ac3_frames_are_sized_from_their_own_header() {
    use crate::player::decode::passthrough::{Codec, sniff, frame};
    // 0x0B77, CRC, then fscod=0 (48 kHz) | frmsizecod=10 -> 192 kbit/s.
    let header = [0x0B, 0x77, 0x00, 0x00, 0b00_001010, 0x00];
    assert_eq!(sniff(&header), Some(Codec::Ac3));
    let parsed = frame(&header, Codec::Ac3).expect("a valid AC-3 header");
    assert_eq!(parsed.sample_rate, 48_000);
    assert_eq!(parsed.samples, 1536, "one AC-3 frame is 6 blocks of 256 samples");
    assert_eq!(parsed.bytes, 320, "80 kbit/s at 48 kHz is 160 words");

    // 32 kHz: the same bit rate occupies half again as many words.
    let header_32k = [0x0B, 0x77, 0x00, 0x00, 0b10_001010, 0x00];
    let frame_32k = frame(&header_32k, Codec::Ac3).expect("32 kHz AC-3");
    assert_eq!(frame_32k.sample_rate, 32_000);
    assert_eq!(frame_32k.bytes, 480);

    // 44.1 kHz: frmsizecod bit 0 selects the odd word of the pair.
    let header_44k = [0x0B, 0x77, 0x00, 0x00, 0b01_001010, 0x00];
    assert_eq!(frame(&header_44k, Codec::Ac3).unwrap().bytes, 348);
    let header_44k_odd = [0x0B, 0x77, 0x00, 0x00, 0b01_001011, 0x00];
    assert_eq!(frame(&header_44k_odd, Codec::Ac3).unwrap().bytes, 350);

    // A frame smaller than the minimum or with a reserved sample rate is refused.
    assert!(frame(&[0x0B, 0x77, 0, 0, 0b11_000000, 0], Codec::Ac3).is_none());
}

#[test]
fn dts_frames_are_sized_from_their_own_header() {
    use crate::player::decode::passthrough::{Codec, frame, sniff};
    // Big-endian DTS core sync, then the bit fields the header carries.
    // 0x7FFE8001 | frame_type=1 | deficit=0 | crc=0 | nblks=15 | fsize=255
    //            | amode=9 | sfreq=13 (48 kHz) | rate=24
    let mut bits: u64 = 0;
    let push = |value: u64, width: u32, bits: &mut u64| {
        *bits = (*bits << width) | value;
    };
    push(1, 1, &mut bits);     // frame_type
    push(0, 5, &mut bits);     // deficit
    push(0, 1, &mut bits);     // crc_present
    push(15, 7, &mut bits);    // nblks
    push(255, 14, &mut bits);  // frame_size - 1
    push(9, 6, &mut bits);     // amode
    push(13, 4, &mut bits);    // sfreq: 48000 Hz
    push(24, 5, &mut bits);    // rate: 1509 kbit/s
    let mut header = vec![0x7F, 0xFE, 0x80, 0x01];
    // 43 fields pushed: left-align them in the 64-bit word.
    header.extend_from_slice(&(bits << (64 - 43)).to_be_bytes());
    assert_eq!(sniff(&header), Some(Codec::Dts));
    let parsed = frame(&header, Codec::Dts).expect("a valid DTS header");
    assert_eq!(parsed.bytes, 256, "frame_size field is size - 1");
    assert_eq!(parsed.sample_rate, 48_000);
    assert_eq!(parsed.samples, 512, "16 PCM blocks of 32 samples");

    // A reserved sample-rate index is a false sync, not a stream to send.
    let mut damaged = header.clone();
    damaged[8] = 0x10; // sfreq = 0b0100 (reserved)
    damaged[9] = 0x00;
    assert!(frame(&damaged, Codec::Dts).is_none(), "a reserved rate is refused");
}

#[test]
fn passthrough_needs_the_device_to_advertise_iec958() {
    use crate::player::decode::passthrough::{Codec, PassthroughInfo, decision};
    // The same rule as S10: never claim a path the device does not offer.
    assert_eq!(
        decision(Codec::Ac3, false),
        PassthroughInfo { codec: "ac3".to_string(), active: false }
    );
    assert_eq!(
        decision(Codec::Ac3, true),
        PassthroughInfo { codec: "ac3".to_string(), active: true }
    );
    assert_eq!(
        decision(Codec::Dts, true),
        PassthroughInfo { codec: "dts".to_string(), active: true }
    );
}

#[test]
fn iec958_subframes_carry_preambles_data_and_even_parity() {
    use crate::player::decode::passthrough::{Codec, Frame, iec958_words};
    // One AC-3 frame of 8 payload bytes: a short synthetic burst.
    let payload: Vec<u8> = (0..8).collect();
    let words = iec958_words(&payload, Frame { bytes: 8, sample_rate: 48_000, samples: 8 }, Codec::Ac3);
    assert_eq!(words.len(), 8 * 2, "one period of 8 samples = 8 frames x 2 subframes");

    // IEC 60958 subframe: preamble in bits 0..3, the 16-bit word in bits 12..27.
    let data = |word: u32| ((word >> 12) & 0xFFFF) as u16;
    assert_eq!(data(words[0]), 0xF872, "Pa");
    assert_eq!(data(words[1]), 0x4E1F, "Pb");
    assert_eq!(data(words[2]), 8 * 8, "Pc is the payload length in bits");
    assert_eq!(data(words[3]), 1, "Pd data type 1 = AC-3");
    // Payload words follow (the coded stream's own byte order), then padding.
    assert_eq!(data(words[4]), 0x0001);
    assert_eq!(data(words[5]), 0x0203);
    assert_eq!(data(words[6]), 0x0405);
    assert_eq!(data(words[7]), 0x0607);
    assert_eq!(data(words[8]), 0);

    // Subframe 0 of every 192-frame block starts with preamble B (0x8); the
    // other left subframes use M (0x4) and every right subframe uses W (0x2).
    assert_eq!(words[0] & 0xF, 0x8, "block start preamble");
    assert_eq!(words[2] & 0xF, 0x4, "left mid-block preamble");
    assert_eq!(words[1] & 0xF, 0x2, "right preamble");

    // Even parity over bits 4..=31 (IEC 60958: the parity bit makes the count
    // of ones in bits 4..30 even).
    for word in &words {
        assert_eq!(
            (word & 0xFFFF_FFF0).count_ones() % 2,
            0,
            "odd parity in {word:#010x}"
        );
    }
    // The non-audio flag (channel-status bit 1) is only carried by subframe 1
    // of each 192-frame block, so a receiver knows this is not PCM.
    assert_eq!(words[1] >> 30 & 1, 1, "non-audio channel status");
    assert_eq!(words[3] >> 30 & 1, 0, "only one bit of the block per frame");
}

#[test]
fn a_passthrough_stream_is_detected_from_its_magic_bytes() {
    use crate::player::decode::passthrough::{Codec, sniff};
    assert_eq!(sniff(&[0x0B, 0x77, 0, 0, 0x0A, 0]), Some(Codec::Ac3));
    assert_eq!(sniff(&[0x7F, 0xFE, 0x80, 0x01, 0, 0, 0, 0]), Some(Codec::Dts));
    // PCM containers are never mistaken for a bitstream.
    assert_eq!(sniff(b"fLaC\0\0\0\x22"), None);
    assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), None);
    assert_eq!(sniff(b"ID3\x04"), None);
    assert_eq!(sniff(&[]), None);
}

/// Field measurement for S11, gated like the other hardware tests: it needs a
/// real multichannel file (the user's 5.1 FLACs) and an output device.
///
/// ```text
/// GM_TEST_MULTICHANNEL_FILE='/path/to/5.1.flac' \
/// GM_TEST_EXCLUSIVE_DEVICE='hw:CARD=NVidia,DEV=7' \
///   cargo test --lib multichannel_field -- --nocapture
/// ```
#[test]
fn multichannel_field() {
    let Ok(path) = std::env::var("GM_TEST_MULTICHANNEL_FILE") else {
        eprintln!("skipped: set GM_TEST_MULTICHANNEL_FILE to a 5.1/7.1 file");
        return;
    };
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    // What the file is, and that its channels actually carry signal.
    let (mut source, _temp) = prepare_local(&path).expect("decode");
    let channels = source.channels();
    let rate = source.sample_rate();
    assert!(channels > 2, "the field file must be multichannel, got {channels}");
    let frames = rate as usize;
    let mut energy = vec![0f64; usize::from(channels)];
    for _ in 0..frames {
        for total in energy.iter_mut() {
            let sample = source.next().expect("a full second of audio");
            *total += f64::from(sample) * f64::from(sample);
        }
    }
    let rms: Vec<f64> = energy
        .iter()
        .map(|total| (total / frames as f64).sqrt())
        .collect();
    eprintln!(
        "[field] {path}\n[field] decoded: {channels} ch ({}) · {rate} Hz · rms per channel {rms:?}",
        crate::player::decode::layout_name(channels)
    );
    assert!(
        rms.iter().any(|value| *value > 1e-4),
        "the file must contain audio"
    );

    let playing = |player: &Player, path: &str| {
        let errors = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&errors);
        let ticks = Arc::new(Mutex::new(Vec::<u64>::new()));
        let tick_sink = Arc::clone(&ticks);
        player.play_local(
            path.to_string(),
            Playing {
                song_id: "field".into(),
                title: "field".into(),
                artist: None,
            },
            None,
            || {},
            move |error: String| {
                sink.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(error)
            },
            move |position| {
                tick_sink
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(position)
            },
        );
        (errors, ticks)
    };
    let wait = |player: &Player, millis: u64| {
        let deadline = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        player
            .stream_format()
            .expect("the field run needs a shared output")
    };

    // Shared output: the device has two channels, so the file is folded down.
    let player = Player::with_defaults();
    let (errors, ticks) = playing(&player, &path);
    let format = wait(&player, 1200);
    eprintln!("[field] shared: {format:?}");
    eprintln!(
        "[field] shared ticks: {:?}",
        ticks.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    );
    let captured = errors.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    eprintln!("[field] shared errors: {captured:?}");
    assert!(captured.is_empty(), "shared playback must not error: {captured:?}");
    assert!(!format.exclusive, "shared mode must not open a hardware stream");
    assert_eq!(format.source_channels, Some(channels));
    assert_eq!(format.mixing, Some(Mixing::Downmix), "{format:?}");
    assert_eq!(
        format.source_layout.as_deref(),
        Some(crate::player::decode::layout_name(channels))
    );
    assert_eq!(format.channels, 2, "the device keeps its stereo stream");
    player.stop();

    // PRESERVE: a file with no extra channels is never folded down — mono is
    // duplicated into the pair (the same samples), not run through the matrix.
    let mono = format!(
        "{}/tests/fixtures/sine.flac",
        env!("CARGO_MANIFEST_DIR")
    );
    let (errors, ticks) = playing(&player, &mono);
    let format = wait(&player, 800);
    eprintln!("[field] mono preserve: {format:?}");
    assert_eq!(format.source_channels, Some(1), "{format:?}");
    assert_eq!(format.mixing, Some(Mixing::Direct), "mono is not a downmix");
    assert_eq!(format.channels, 2, "the device still gets its stereo pair");
    assert!(
        !ticks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty(),
        "the mono track must still report positions"
    );
    let captured = errors.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    assert!(captured.is_empty(), "mono playback must not error: {captured:?}");
    player.stop();

    // Exclusive output, when the machine names one: the device's own channel
    // capability decides between native multichannel and the downmix (S11b).
    if let Ok(device) = std::env::var("GM_TEST_EXCLUSIVE_DEVICE") {
        let exclusive = Player::with_defaults();
        exclusive.set_audio_output(AudioOutputSettings {
            device: Some(device.clone()),
            native_rate: true,
            exclusive: true,
        });
        // S11c: what this PCM advertises for a bitstream, asked *before* the
        // stream is ours. On this machine no reachable PCM offers IEC 958, so
        // the gate answers "no" — a passthrough is never claimed without it.
        if let Some(target) = super::exclusive::Topology::read().target(Some(&device)) {
            let offered = super::exclusive::iec958_offered(&target);
            eprintln!("[field] IEC 958 offered by {}: {offered:?}", target.pcm);
            if let Ok(false) = offered {
                eprintln!(
                    "[field] passthrough: refused — the device does not advertise IEC 958, so a coded stream is decoded to PCM"
                );
            }
        }
        let (errors, ticks) = playing(&exclusive, &path);
        let format = wait(&exclusive, 1200);
        eprintln!("[field] exclusive ({device}): {format:?}");
        eprintln!(
            "[field] exclusive ticks: {:?}",
            ticks.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        );
        let captured = errors
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        eprintln!("[field] exclusive errors: {captured:?}");
        assert!(captured.is_empty(), "exclusive playback must not error: {captured:?}");
        assert!(format.exclusive, "the hardware stream must be open: {format:?}");
        assert_eq!(format.source_channels, Some(channels));
        assert_eq!(format.sample_rate, rate, "the file's own rate, no resampling");
        match format.mixing {
            Some(Mixing::Direct) => {
                assert_eq!(format.channels, channels, "the device took every channel");
                eprintln!("[field] outcome: {} canales directos", format.channels);
            }
            Some(Mixing::Downmix) => {
                assert_eq!(format.channels, 2, "the documented downmix");
                eprintln!("[field] outcome: {} ch downmix a estereo", channels);
            }
            None => panic!("the status must say what happened: {format:?}"),
        }
        // The hardware stream has to be closed before the device can be asked
        // anything else (a second open while it runs is EBUSY).
        exclusive.stop();
    }
}

/// Field check for S11c's refusal half, gated like the other hardware tests:
/// a raw AC-3/DTS stream on a device that does not advertise IEC 958 must be
/// decoded to PCM, with the status saying so.
///
/// ```text
/// GM_TEST_BITSTREAM_FILE='/tmp/tone.ac3' GM_TEST_EXCLUSIVE_DEVICE='hw:CARD=NVidia,DEV=7' \
///   cargo test --lib passthrough_field -- --nocapture
/// ```
#[test]
fn passthrough_field() {
    let Ok(path) = std::env::var("GM_TEST_BITSTREAM_FILE") else {
        eprintln!("skipped: set GM_TEST_BITSTREAM_FILE to a raw AC-3/DTS stream");
        return;
    };
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    let (codec, frame) = crate::player::decode::passthrough::inspect(&path)
        .expect("the field file must be a raw AC-3/DTS stream");
    eprintln!("[field] {path}: {} frame {frame:?}", codec.name());

    let player = Player::with_defaults();
    player.set_audio_output(AudioOutputSettings {
        device: std::env::var("GM_TEST_EXCLUSIVE_DEVICE").ok(),
        native_rate: true,
        exclusive: true,
    });
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&errors);
    let ticks = Arc::new(Mutex::new(Vec::<u64>::new()));
    let tick_sink = Arc::clone(&ticks);
    player.play_local(
        path,
        Playing {
            song_id: "field".into(),
            title: "field".into(),
            artist: None,
        },
        None,
        || {},
        move |error: String| {
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(error)
        },
        move |position| {
            tick_sink
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(position)
        },
    );
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let format = player
        .stream_format()
        .expect("the field run needs a shared output");
    let captured = errors
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    eprintln!("[field] status: {format:?}");
    eprintln!(
        "[field] ticks: {:?}",
        ticks.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    );
    eprintln!("[field] errors: {captured:?}");
    assert!(captured.is_empty(), "it must still play as PCM: {captured:?}");
    assert_eq!(
        format.passthrough,
        Some(crate::player::decode::passthrough::PassthroughInfo {
            codec: codec.name().to_string(),
            active: false,
        }),
        "the status must say the bitstream was refused"
    );
    assert!(
        !format.exclusive,
        "with no IEC 958 it is decoded to PCM on the shared output: {format:?}"
    );
    player.stop();
}

/// The end of an automatic crossfade must not steal the output back from a
/// track the user chose while the ramp was running.
///
/// `play_local` starts on `current_sink()` — the same sink the fade is ramping
/// down as "outgoing" — and bumps the generation. Without this check the fade
/// finishes by clearing that sink, the chosen track's poller sees it empty and
/// emits `player-finished`, so the queue skips the track the user picked. The
/// report matches: only with the overlap pending (last ~12 s) and only after
/// choosing a track by hand.
#[test]
fn a_fade_that_lost_the_output_does_not_take_it_back() {
    assert_eq!(fade_outcome(7, 7), FadeOutcome::HandOver);
    // A manual play since then: it owns the sink, the fade must let go.
    assert_eq!(fade_outcome(8, 7), FadeOutcome::Abandon);
}

/// The position poller of one track must die when the next track takes the
/// sink. Both loops share the same `Arc<Sink>` (via `reset_sink`), so
/// `!sink.empty()` alone kept the previous poller emitting the new track's
/// position: leaving Navidrome for a local file left two emitters 250 ms apart
/// and the transport bar flickered.
#[test]
fn a_stale_poller_stops_emitting() {
    // Owns the sink, track still playing: keep ticking.
    assert!(Player::keep_polling(true, false));
    // The track ended: nothing to report.
    assert!(!Player::keep_polling(true, true));
    // Another track bumped the generation and refilled the shared sink: this
    // poller must go quiet even though the sink is not empty.
    assert!(!Player::keep_polling(false, false));
    assert!(!Player::keep_polling(false, true));
}

/// CPAL reports a failed poll as often as it fails: on a dead device that is a
/// tight loop. Only the first failure may be logged, but every one of them has
/// to leave the flag set — that flag is what the engine reports to the UI.
#[test]
fn a_dead_output_is_logged_once_and_never_ignored() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let failed = AtomicBool::new(false);

    assert!(super::note_audio_failure(&failed), "the first failure is news");
    assert!(failed.load(Ordering::SeqCst), "and it marks the output dead");

    for _ in 0..1_000 {
        assert!(
            !super::note_audio_failure(&failed),
            "every later poll of the same dead device stays quiet"
        );
    }
    assert!(failed.load(Ordering::SeqCst), "the flag never goes back");
}

/// The passthrough writer asks the pending seek once per period, so a seek it
/// cannot honour comes back as often as the listener asks: only the first
/// refusal may write a line, and a poll with nothing pending never spends the
/// key.
#[test]
fn an_ignored_passthrough_seek_is_reported_once() {
    assert!(
        !super::note_ignored_seek(None),
        "a poll with no seek pending writes nothing"
    );
    assert!(
        super::note_ignored_seek(Some(90_000)),
        "the first refused seek is news"
    );
    for _ in 0..1_000 {
        assert!(
            !super::note_ignored_seek(Some(120_000)),
            "every later refusal stays quiet, whatever position it names"
        );
    }
    assert!(
        !crate::diagnostics::log_once("player.passthrough-seek-ignored"),
        "the writer already spent the key: it is bounded by log_once"
    );
}

/// The callback CPAL actually calls: it marks the output dead and spends its
/// `stderr` key exactly once, so a dead device can never refill the terminal.
/// The write itself is not observed here (fd 2 is the whole process and the
/// test binary runs in parallel): what is pinned is that the callback goes
/// through `log_once` — it spends `player.test-output-failed` — and that its
/// flag survives every poll.
#[test]
fn the_audio_error_callback_spends_its_log_key_once() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let failed = std::sync::Arc::new(AtomicBool::new(false));
    let mut callback = super::audio_failure_callback(
        std::sync::Arc::clone(&failed),
        "player.test-output-failed",
    );

    for _ in 0..1_000 {
        callback(rodio::cpal::StreamError::DeviceNotAvailable);
    }

    assert!(
        failed.load(Ordering::SeqCst),
        "the UI still hears that the output is dead"
    );
    assert!(
        !crate::diagnostics::log_once("player.test-output-failed"),
        "the callback already spent the key: it is bounded by log_once"
    );
}

// ---- an output device that never answers (audio-open-nonblocking) ----
//
// None of these tests touches a device: `Opener` is the seam that decides what
// "open" answers, which is the only way to pin what a wedged or missing device
// does on a machine that may have no audio hardware at all.

/// The file a device-less play attempt names: the engine refuses the start
/// before it ever decodes it.
fn output_fixture() -> String {
    format!("{}/tests/fixtures/sine.flac", env!("CARGO_MANIFEST_DIR"))
}

/// A player whose open is answered by `answer`: `Ok` attaches a stream with no
/// device behind it, `Err` is the reason the window reads.
fn player_with_open(
    answer: impl Fn() -> Result<Output, String> + Send + Sync + 'static,
    deadline: std::time::Duration,
) -> Player {
    let opener: Opener = std::sync::Arc::new(move |_device, _rate, _failed| answer());
    Player::with_opener(AudioOutputSettings::from_config(None), opener, deadline)
}

/// What a start reported, as the transport bar receives it: the errors and the
/// position ticks.
type StartReport = (
    std::sync::Arc<Mutex<Vec<String>>>,
    std::sync::Arc<Mutex<Vec<u64>>>,
);

/// Start the fixture on `player` and collect what the transport bar would hear.
fn play_through_the_output(player: &Player) -> StartReport {
    let errors = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
    let error_sink = std::sync::Arc::clone(&errors);
    let ticks = std::sync::Arc::new(Mutex::new(Vec::<u64>::new()));
    let tick_sink = std::sync::Arc::clone(&ticks);
    player.play_local(
        output_fixture(),
        Playing {
            song_id: "no-audio".into(),
            title: "no audio".into(),
            artist: None,
        },
        None,
        || {},
        move |error: String| {
            error_sink
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(error)
        },
        move |position| {
            tick_sink
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(position)
        },
    );
    (errors, ticks)
}

fn reported(messages: &std::sync::Arc<Mutex<Vec<String>>>) -> Vec<String> {
    messages
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// A device that never answers must not keep the caller: the opener parks in the
/// driver (`open_default_stream()` sits in `snd_pcm_open`/`poll` when ALSA is
/// wedged) and the deadline is what the window is allowed to wait.
#[test]
fn a_bounded_open_answers_when_the_opener_never_does() {
    let (release_the_opener, parked) = std::sync::mpsc::channel::<()>();
    let started = std::time::Instant::now();
    let outcome = open_with_deadline(std::time::Duration::from_millis(50), move || {
        // The opener that never answers: it waits for a message the test sends
        // only after the assertion, like a driver parked in `poll()`.
        let _ = parked.recv();
        Ok("a stream".to_string())
    });
    let waited = started.elapsed();
    assert!(
        matches!(outcome, OpenOutcome::TimedOut),
        "the deadline must answer instead of the device: {outcome:?}"
    );
    assert!(
        waited < std::time::Duration::from_secs(1),
        "the caller waited {waited:?} for a deadline of 50 ms"
    );
    // Lets the worker finish instead of leaving it blocked for the rest of the
    // run; the answer it then sends has nobody left to read it.
    drop(release_the_opener);
}

/// The deadline is not a coin toss: an opener that answers in time is reported
/// with its answer, including the reason of a device that refused to open.
#[test]
fn a_bounded_open_returns_what_the_opener_answered() {
    let ready = open_with_deadline(std::time::Duration::from_secs(5), || Ok(7u8));
    assert!(matches!(ready, OpenOutcome::Ready(7)), "{ready:?}");
    let refused: OpenOutcome<u8> = open_with_deadline(std::time::Duration::from_secs(5), || {
        Err("audio output unavailable: no output device".to_string())
    });
    assert!(
        matches!(
            &refused,
            OpenOutcome::Failed(reason) if reason == "audio output unavailable: no output device"
        ),
        "{refused:?}"
    );
}

/// The regression the unit exists for: `with_config` runs in Tauri's `setup`,
/// on the thread the window waits on, so a hanging opener froze the app before
/// it was interactive. It must answer inside the deadline and leave a usable
/// engine behind.
#[test]
fn the_engine_starts_within_the_deadline_when_the_opener_hangs() {
    let deadline = std::time::Duration::from_millis(100);
    let (release_the_opener, parked) = std::sync::mpsc::channel::<()>();
    let parked = std::sync::Arc::new(Mutex::new(parked));
    let opener: Opener = std::sync::Arc::new(move |_device, _rate, _failed| {
        // A driver parked in `poll()`: it only returns once the test releases
        // it, which happens after the constructor has been timed.
        let _ = parked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .recv();
        Err("audio output unavailable: no output device".to_string())
    });
    let started = std::time::Instant::now();
    let player = Player::with_opener(AudioOutputSettings::from_config(None), opener, deadline);
    let waited = started.elapsed();
    assert!(
        waited < std::time::Duration::from_secs(1),
        "the constructor waited {waited:?} on a device that never answers"
    );
    assert!(
        player.stream_format().is_none(),
        "nothing was opened, so there is no stream to describe"
    );
    // The app is up and the reason is the timeout, not silence.
    let (errors, _ticks) = play_through_the_output(&player);
    let captured = reported(&errors);
    assert_eq!(captured.len(), 1, "{captured:?}");
    assert!(
        captured[0].contains("did not answer within"),
        "the window must be told the device timed out: {}",
        captured[0]
    );
    // The opener is still parked, exactly as it would be on a wedged driver:
    // the point is that nothing above waited for it.
    drop(release_the_opener);
}

/// Starting without audio is a supported state; playing is not. The refusal
/// names the reason, and nothing is left marked as playing.
#[test]
fn a_player_without_audio_refuses_playback_with_the_reason() {
    let player = player_with_open(
        || Err("audio output unavailable: no output device".to_string()),
        std::time::Duration::from_secs(1),
    );
    assert!(player.stream_format().is_none(), "nothing is open");
    let (errors, _ticks) = play_through_the_output(&player);
    let captured = reported(&errors);
    assert_eq!(captured.len(), 1, "one error per refused start: {captured:?}");
    assert!(
        captured[0].starts_with("audio output unavailable:"),
        "the message must name the cause: {}",
        captured[0]
    );
    assert!(
        player
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_none(),
        "a refused start must not leave a track marked as playing"
    );
}

/// The device comes back: one reopen on demand is enough. No restart, and the
/// track reaches the sink again.
#[test]
fn a_reopen_after_the_device_comes_back_makes_playback_work_again() {
    let back = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let answer = std::sync::Arc::clone(&back);
    let player = player_with_open(
        move || {
            if answer.load(std::sync::atomic::Ordering::SeqCst) {
                Ok(Output::detached())
            } else {
                Err("audio output unavailable: no output device".to_string())
            }
        },
        std::time::Duration::from_secs(1),
    );
    let (errors, _ticks) = play_through_the_output(&player);
    assert_eq!(reported(&errors).len(), 1, "the device is away");
    assert!(player.stream_format().is_none());

    // The card is back and the window asks for it (the command's own path).
    back.store(true, std::sync::atomic::Ordering::SeqCst);
    let format = player.reopen_output().expect("the device answers now");
    assert_eq!(format.channels, 2, "the stream is the one that was opened");
    assert!(player.stream_format().is_some());

    // Playback works again: no error, and the track reached the sink (its poller
    // reports a position).
    let (errors, ticks) = play_through_the_output(&player);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ticks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_empty()
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        reported(&errors).is_empty(),
        "playback must not report an error once the device is back: {:?}",
        reported(&errors)
    );
    assert!(
        !ticks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty(),
        "the track must reach the sink"
    );
    // No `stop()` here on purpose: the detached mixer has no consumer, so
    // `Sink::clear()` (which `stop` runs into) waits for a drain that never
    // happens. A real stream pulls, so the engine does not care.
}

/// PRESERVE: a stream that still matches the preferences is kept. Reopening was
/// always decided by the device and the rate, and the song on air is never cut
/// by an open that had nothing to do.
#[test]
fn a_matching_stream_is_not_opened_again() {
    let opens = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&opens);
    let player = player_with_open(
        move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Output::detached())
        },
        std::time::Duration::from_secs(1),
    );
    assert_eq!(opens.load(std::sync::atomic::Ordering::SeqCst), 1, "the startup open");
    player
        .reopen_output()
        .expect("an open stream is not an error");
    assert_eq!(
        opens.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "a healthy output must not be reopened"
    );
    player.stop();
}
