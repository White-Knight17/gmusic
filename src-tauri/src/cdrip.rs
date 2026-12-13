//! CD ripping: the disc-facing half.
//!
//! T2 of `odd/tasks/cd-rip.md`: the pure parts first — the MusicBrainz
//! **Disc ID** (a SHA-1 over the TOC, Base64-encoded with MusicBrainz's own
//! alphabet) and the `toc=` query that lets the lookup fall back to a fuzzy
//! search when the disc id is not registered. The algorithm is implemented
//! from MusicBrainz' own documentation
//! (<https://musicbrainz.org/doc/Disc_ID_Calculation>), and the tests pin it
//! against the **two official example discs** published there — including the
//! multi-session one, whose data track must be dropped and whose lead-out is
//! derived from the data session's start minus the session gap.
//!
//! Design decisions (the task doc's `## Decisión técnica (T1)`):
//! - no `libdiscid` and no FFI: this is ~40 lines of pure Rust, testable
//!   without a drive;
//! - the drive is reached only through the `cd-paranoia` binary, the same
//!   "external tool, clear error when missing" pattern as ffmpeg. Its `-Q`
//!   report is the TOC source (`parse_q_output`, pinned by a published
//!   capture; `read_toc` runs the binary and joins stdout+stderr, because the
//!   report goes to stderr).
//!
//! T5 adds the **closing** of the track: the tags and the artwork of the
//! already encoded file ([`tag_track`], [`fetch_cover`],
//! [`embed_cover_track`]). Two decisions are pinned there, and both are pinned
//! by tests:
//! - a **WAV** is tagged and covered through the ID3v2 chunk WAV files carry
//!   (lofty 0.22 writes it and reads the frames and the `APIC` back), because
//!   its own `RIFF INFO` chunk can carry neither a year nor a picture. If a
//!   format ever refuses the picture, [`embed_cover_track`] answers an error
//!   naming it — never a false success — and the rip panel's fallback is a
//!   `cover.jpg` beside the tracks;
//! - the image type is **sniffed from the bytes**, never taken from the label
//!   the caller passes, so a tag can never carry a MIME the picture does not
//!   have.

use base64::engine::general_purpose::GeneralPurpose;
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use lofty::tag::Tag;
use serde::{Deserialize, Serialize};
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use base64::engine::GeneralPurposeConfig;
use base64::Engine;

/// The CD's table of contents, already in the terms the disc id wants:
/// sector offsets **with the 150-sector lead-in applied**, first track number,
/// and the lead-out offset. Only audio tracks — a data session is the
/// caller's business to drop (see the multi-session test).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdToc {
    pub first_track: u8,
    /// One sector offset per audio track, in order.
    pub track_offsets: Vec<u32>,
    /// The lead-out offset, also in +150 terms.
    pub leadout: u32,
}

impl CdToc {
    /// The last track number, or `None` when the TOC carries no track (or a
    /// length the disc id layout cannot hold): the checked arithmetic a raw
    /// `first + len - 1` would quietly underflow on (R3-002).
    pub fn last_track(&self) -> Option<u8> {
        if self.track_offsets.is_empty() {
            return None;
        }
        let len = u8::try_from(self.track_offsets.len()).ok()?;
        self.first_track.checked_add(len)?.checked_sub(1)
    }

    /// The reason this TOC cannot take part in a disc id, or `None` when it
    /// can: no tracks at all, or more than the 99 slots the layout hashes
    /// (R3-001 of the follow-up review: 100..255 lengths passed the old
    /// guard while only the first 99 would be hashed).
    pub fn disc_id_error(&self) -> Option<String> {
        if self.track_offsets.is_empty() {
            return Some("the scanned TOC lists no track".to_owned());
        }
        // A disc's track numbers are 1..99: a 0 would shift every slot in the
        // hashed layout (track 1 would read the second offset), so it is not
        // a rounding matter but somebody else's disc id.
        if self.first_track == 0 {
            return Some("the scanned TOC starts at track 0".to_owned());
        }
        if self.track_offsets.len() > 99 {
            return Some(format!(
                "the scanned TOC lists {} tracks, more than the 99 a disc id hashes",
                self.track_offsets.len()
            ));
        }
        // The count alone is not the bound: a disc that starts late (50 plus
        // 60 tracks) ends past the 99 slots the layout has, and those tracks
        // would be dropped silently from the hash.
        let last = self.last_track().expect("a checked TOC has a last track");
        if last > 99 {
            return Some(format!(
                "the scanned TOC ends at track {}, beyond the 99 a disc id hashes",
                last
            ));
        }
        None
    }
}

// ---- reading the TOC from the drive (the `cd-paranoia` binary) ----

/// Fedora ships the binary with a dash (`libcdio-paranoia` package); the
/// upstream spelling without it is accepted too, so a Debian/older install is
/// not reported as missing. Detection is a PATH lookup only — nothing is
/// spawned to find out whether the tool exists (same shape as the update
/// check's `has_command`).
const CD_PARANOIA_BINARIES: [&str; 2] = ["cd-paranoia", "cdparanoia"];

/// Shown when the ripper is not installed: the real cause, named literally
/// (same rule as `FFMPEG_MISSING`), with the package that provides it.
pub const CD_PARANOIA_MISSING: &str =
    "ripper 'cd-paranoia' not found in PATH — install the libcdio-paranoia package";

/// Shown when the encode step has no system ffmpeg: the real cause, named
/// literally, with the package that provides it (same shape as the player's
/// `FFMPEG_MISSING`, which this module cannot reuse: it is private to
/// `player::decode`).
pub const FFMPEG_MISSING: &str =
    "encoder 'ffmpeg' not found in PATH — install it to rip a CD";

/// The line libcdio's `cd-paranoia` prints when no audio CD is reachable
/// (verified on the development host, which has no reader at all: it is what
/// `cd-paranoia -Q` answers there). Matched as a substring so the message
/// stays recognisable across versions.
const NO_DISC_MARKER: &str = "Unable find or access a CD-ROM drive with an audio CD";

/// The 150-sector lead-in: the table reports LBA (track 1 at 0), the disc id
/// (and `toc=`) wants absolute MSF frames.
const LEAD_IN: u32 = 150;

/// First match in a PATH-style directory list. Split out so a test can hand
/// it a temporary directory instead of the machine's real PATH.
fn binary_in(dirs: impl Iterator<Item = std::path::PathBuf>) -> Option<std::path::PathBuf> {
    for dir in dirs {
        for name in CD_PARANOIA_BINARIES {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// The ripper in this machine's PATH, if it is installed.
fn cd_paranoia_binary() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    binary_in(std::env::split_paths(&path))
}

/// One row of the `-Q` table: `  1.    16500 [03:40.00]        0 [00:00.00]`
/// followed by the `copy pre ch` columns (`no`/`OK`, `no`/`yes`, `2`/`4`).
/// Only the three numbers matter, so the trailing columns are never read: a
/// copy-protected or pre-emphasised disc parses the same. The exact `printf`
/// lives in `display_toc()` in
/// <https://sources.debian.org/data/main/libc/libcdio-paranoia/10.2%2B2.0.2-2/src/cd-paranoia.c>:
/// `"%3d.  %7ld [%02d:%02d.%02d]  %7ld [%02d:%02d.%02d]  %s %s %s"`.
fn parse_toc_row(line: &str) -> Option<(u8, u32, u32)> {
    let mut tokens = line.split_whitespace();
    let track = tokens.next()?.strip_suffix('.')?.parse::<u8>().ok()?;
    let length = tokens.next()?.parse::<u32>().ok()?;
    tokens.next()?.strip_prefix('[')?;
    let begin = tokens.next()?.parse::<u32>().ok()?;
    tokens.next()?.strip_prefix('[')?;
    Some((track, length, begin))
}

/// Parse the combined output of `cd-paranoia [-d device] -Q` into the TOC the
/// disc id consumes: the track rows of `Table of contents (audio tracks
/// only)`, with the lead-in added and the lead-out derived from the last
/// track's begin plus its length.
///
/// `-Q` writes its whole report through the tool's `report()` macro, which is
/// stderr, so a caller may hand over either stream (or both).
///
/// The two failures the caller must be able to tell apart are named
/// separately here: the no-disc line becomes a drive message, a missing table
/// becomes a parse error naming what was seen.
pub fn parse_q_output(output: &str) -> Result<CdToc, String> {
    if let Some(line) = output.lines().find(|line| line.contains(NO_DISC_MARKER)) {
        return Err(format!(
            "no audio CD in the drive — insert an audio CD or name the device ({}).",
            line.trim()
        ));
    }

    let rows: Vec<(u8, u32, u32)> = output.lines().filter_map(parse_toc_row).collect();
    let Some(&(first_track, _, _)) = rows.first() else {
        return Err(format!(
            "cd-paranoia reported no audio tracks: {}",
            last_meaningful_line(output)
        ));
    };

    // `CdToc` holds one offset per track from `first_track` on, so a disc whose
    // audio tracks are not contiguous (a data track in the middle) cannot be
    // expressed: a disc id built from it would be another disc's, silently.
    if let Some((index, row)) = rows
        .iter()
        .enumerate()
        .find(|(index, row)| row.0 != first_track.wrapping_add(*index as u8))
    {
        return Err(format!(
            "cd-paranoia listed audio track {} where track {} was expected — the disc id needs the audio tracks to be contiguous",
            row.0,
            first_track.wrapping_add(index as u8)
        ));
    }

    let track_offsets = rows.iter().map(|(_, _, begin)| begin + LEAD_IN).collect();
    let leadout = rows
        .last()
        .map(|(_, length, begin)| begin + length + LEAD_IN)
        .unwrap_or(LEAD_IN);
    Ok(CdToc {
        first_track,
        track_offsets,
        leadout,
    })
}

/// The last non-empty line, for an error that would otherwise say nothing
/// about what the tool answered.
fn last_meaningful_line(output: &str) -> String {
    output
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no output")
        .to_owned()
}

/// Read the inserted disc's TOC through the `cd-paranoia` binary. `device`
/// names the drive for a machine with more than one (`/dev/sr0`); `None` lets
/// the tool search. A missing binary and an empty drive are reported as the
/// two different causes they are — this is the first thing the rip panel has
/// to say.
pub fn read_toc(device: Option<&str>) -> Result<CdToc, String> {
    let binary = cd_paranoia_binary().ok_or_else(|| CD_PARANOIA_MISSING.to_owned())?;
    let mut command = std::process::Command::new(binary);
    if let Some(device) = device.map(str::trim).filter(|device| !device.is_empty()) {
        command.args(["-d", device]);
    }
    let out = command
        .arg("-Q")
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => CD_PARANOIA_MISSING.to_owned(),
            _ => format!("failed to run cd-paranoia: {error}"),
        })?;
    // The table goes to stderr and the tool's exit status is 1 when there is
    // no disc, so the streams are combined and parsed as one document: which
    // stream carried the rows is not worth a second failure mode.
    let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&out.stderr));
    parse_q_output(&combined)
}

/// MusicBrainz' Base64 alphabet (see the task doc): `.` and `_` instead of
/// `+` and `/`, so the id is safe in a URL path. The **padding** `=` becomes
/// `-` — and 20 SHA-1 bytes always encode into exactly 27 data characters
/// plus one pad, which is why every disc id ends in `-` and is 28 long.
fn brainz_engine() -> GeneralPurpose {
    GeneralPurpose::new(
        &base64::alphabet::Alphabet::new("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._")
            .expect("the MusicBrainz alphabet is 64 unique characters"),
        GeneralPurposeConfig::new().with_encode_padding(false),
    )
}

/// The MusicBrainz Disc ID for this TOC: SHA-1 over the ASCII-hex rendering
/// of first track, last track, lead-out and the 99 track slots (0 for the
/// ones the disc does not have), then Base64 with MusicBrainz' alphabet.
///
/// The order matters and is easy to get wrong: the lead-out comes **before**
/// the 99 offsets in the hashed layout (the C sample stores it in
/// `FrameOffset[0]`), and every value is fed as upper-case hex ASCII, not
/// as binary bytes.
pub fn disc_id(toc: &CdToc) -> Result<String, String> {
    use sha1::{Digest, Sha1};
    // A TOC the layout cannot express is refused here, not panicked on:
    // every caller gets an error it can surface (R1-001 of the follow-up
    // review).
    if let Some(error) = toc.disc_id_error() {
        return Err(error);
    }

    // Every value is fed as upper-case hex ASCII, never as binary: first and
    // last track as two digits, the lead-out and the 99 track slots as
    // eight. The lead-out is the first of the 100 offsets in the hashed
    // layout (the C sample stores it in `FrameOffset[0]`).
    let mut sha = Sha1::new();
    sha.update(format!("{:02X}", toc.first_track));
    sha.update(format!(
        "{:02X}",
        toc.last_track().expect("disc_id_error accepted this TOC")
    ));
    sha.update(format!("{:08X}", toc.leadout));
    for slot in 0..99 {
        // Slot `i` belongs to track number `i + 1` (the C sample hashes
        // `FrameOffset[1..99]` as track numbers 1..99), so a disc that starts
        // at track 2 puts its first offset in slot 1, never in slot 0
        // (R3-001).
        let number = slot as u8 + 1;
        let offset = if number >= toc.first_track {
            let index = usize::from(number - toc.first_track);
            toc.track_offsets.get(index).copied().unwrap_or(0)
        } else {
            0
        };
        sha.update(format!("{:08X}", offset));
    }
    let digest: [u8; 20] = sha.finalize().into();
    // Unpadded: 27 characters, then the pad that MusicBrainz renders as `-`.
    let mut id = brainz_engine().encode(digest);
    id.push('-');
    Ok(id)
}

/// The `toc=` parameter of the discid lookup: `first+last+leadout+off1+off2…`.
/// With this parameter present, MusicBrainz falls back to a fuzzy TOC search
/// when the disc id itself is not registered.
pub fn toc_param(toc: &CdToc) -> Result<String, String> {
    // Same refusal as `disc_id`: the pair builds one lookup, so one TOC
    // check covers both halves (R1-002 of the follow-up review).
    if let Some(error) = toc.disc_id_error() {
        return Err(error);
    }
    let mut parts = Vec::with_capacity(toc.track_offsets.len() + 3);
    parts.push(toc.first_track.to_string());
    parts.push(
        toc.last_track()
            .expect("disc_id_error accepted this TOC")
            .to_string(),
    );
    parts.push(toc.leadout.to_string());
    parts.extend(toc.track_offsets.iter().map(u32::to_string));
    Ok(parts.join("+"))
}

/// One track as the rip panel shows it, from the recording's title (which is
/// the track title when they do not differ, per the MusicBrainz API note).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdTrack {
    pub title: String,
    /// Milliseconds, as the wire reports it; a stub or an incomplete entry
    /// can omit it.
    #[serde(default)]
    pub length_ms: Option<u64>,
}

/// One release candidate for the inserted disc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdRelease {
    /// MusicBrainz release id — the handle for the cover (Cover Art Archive)
    /// and for re-fetching this exact release.
    pub id: String,
    pub artist: String,
    pub title: String,
    pub date: Option<String>,
    pub tracks: Vec<CdTrack>,
    /// `cover-art-archive.front` on the wire: whether CAA has a front image.
    #[serde(default)]
    pub has_front_cover: bool,
}

// ---- the wire DTOs (raw MusicBrainz spelling, parsed by hand into the
// shapes above) ----

#[derive(Deserialize)]
struct WireRelease {
    id: String,
    title: String,
    #[serde(default)]
    date: Option<String>,
    #[serde(default, rename = "artist-credit")]
    artist_credit: Option<Vec<WireArtistCredit>>,
    #[serde(default)]
    media: Vec<WireMedium>,
    #[serde(default, rename = "cover-art-archive")]
    cover: Option<WireCover>,
}

#[derive(Deserialize)]
struct WireArtistCredit {
    #[serde(default)]
    name: String,
    #[serde(default)]
    joinphrase: String,
}

#[derive(Deserialize)]
struct WireMedium {
    #[serde(default)]
    discs: Vec<WireDisc>,
    #[serde(default)]
    tracks: Vec<WireTrack>,
}

#[derive(Deserialize)]
struct WireDisc {
    #[serde(default)]
    id: String,
}

#[derive(Deserialize)]
struct WireTrack {
    /// The wire carries the length at track level (and again inside the
    /// recording); the track's own value wins.
    #[serde(default)]
    length: Option<u64>,
    #[serde(default)]
    recording: Option<WireRecording>,
}

#[derive(Deserialize)]
struct WireRecording {
    #[serde(default)]
    title: String,
    #[serde(default)]
    length: Option<u64>,
}

#[derive(Deserialize)]
struct WireCover {
    #[serde(default)]
    front: bool,
}

/// The raw discid response (`{"id": "...", "releases": [...]}`). Only the
/// fields read are modelled; the rest of the document is ignored by serde.
#[derive(Deserialize)]
struct WireDiscIdResponse {
    #[serde(default)]
    releases: Vec<WireRelease>,
}

/// Turn the `artist-credit` array into one display name, join phrases and
/// all ("A feat. B").
fn artist_display(credits: &[WireArtistCredit]) -> String {
    let mut name = String::new();
    for credit in credits {
        name.push_str(&credit.name);
        name.push_str(&credit.joinphrase);
    }
    name.trim().to_owned()
}

/// Parse a `ws/2/discid` reply into release candidates. The disc id decides
/// which medium's track list can be trusted: a release lists every medium of
/// the edition, and only the one carrying this disc id describes the disc in
/// the drive. A medium that does not match is skipped — its track list would
/// be somebody else's CD.
pub fn parse_discid_response(body: &str, disc_id: &str) -> Result<Vec<CdRelease>, String> {
    let parsed: WireDiscIdResponse = serde_json::from_str(body).map_err(|e| e.to_string())?;
    Ok(parsed
        .releases
        .into_iter()
        .map(|release| {
            let matching = release
                .media
                .iter()
                .find(|medium| medium.discs.iter().any(|disc| disc.id == disc_id));
            let tracks = matching
                .map(|medium| {
                    medium
                        .tracks
                        .iter()
                        .map(|track| CdTrack {
                            title: track
                                .recording
                                .as_ref()
                                .map(|rec| rec.title.trim().to_owned())
                                .unwrap_or_default(),
                            length_ms: track
                                .length
                                .or_else(|| track.recording.as_ref().and_then(|rec| rec.length)),
                        })
                        .collect()
                })
                .unwrap_or_default();
            CdRelease {
                id: release.id,
                artist: artist_display(&release.artist_credit.unwrap_or_default()),
                title: release.title,
                date: release.date,
                tracks,
                has_front_cover: release.cover.as_ref().is_some_and(|cover| cover.front),
            }
        })
        .collect())
}

/// Look the disc up on MusicBrainz: `GET /ws/2/discid/<id>?toc=…` with the
/// `toc` parameter so an unregistered pressing still gets the fuzzy TOC
/// search, and `inc=recordings+artist-credits` so the reply already carries
/// the artist and the track titles. Anonymous, descriptive user agent (same
/// etiquette as `covers.rs`), and the error is the caller's to show.
pub async fn lookup_disc(toc: &CdToc) -> Result<Vec<CdRelease>, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("G-Music/", env!("CARGO_PKG_VERSION"), " (local music player)"))
        .build()
        .map_err(|e| e.to_string())?;
    let disc_id = disc_id(toc)?;
    let toc_param = toc_param(toc)?;
    let url = format!(
        "https://musicbrainz.org/ws/2/discid/{}?toc={}&inc=recordings+artist-credits&fmt=json",
        disc_id, toc_param
    );
    let response = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        // MusicBrainz rate-limits anonymous clients (observed live: HTTP 503
        // "web server is currently busy"): the status is the story.
        return Err(format!("MusicBrainz HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    parse_discid_response(&body, &disc_id)
}

// ---- ripping one track: extraction (`cd-paranoia`) + encoding (ffmpeg) ----

/// The three finished formats the rip panel offers. The encoder is an ffmpeg
/// `-c:a` value because ffmpeg is already in the stack (it is the player's
/// fallback decoder, `player/decode.rs`); the rip adds no dependency.
/// Verified on the development host with `ffmpeg -encoders`: `flac`,
/// `libmp3lame` and `pcm_s16le` are all present (ffmpeg 8.1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RipFormat {
    Flac,
    Mp3,
    Wav,
}

impl RipFormat {
    /// The extension the naming template writes.
    pub fn extension(self) -> &'static str {
        match self {
            RipFormat::Flac => "flac",
            RipFormat::Mp3 => "mp3",
            RipFormat::Wav => "wav",
        }
    }

    /// The container format named to ffmpeg with `-f`: the output can carry a
    /// `.part` suffix while it is being written (see `encode_wav`), so the
    /// format must not depend on the file's extension.
    pub fn container(self) -> &'static str {
        match self {
            RipFormat::Flac => "flac",
            RipFormat::Mp3 => "mp3",
            RipFormat::Wav => "wav",
        }
    }

    /// The ffmpeg encoder that produces it.
    pub fn encoder(self) -> &'static str {
        match self {
            RipFormat::Flac => "flac",
            RipFormat::Mp3 => "libmp3lame",
            RipFormat::Wav => "pcm_s16le",
        }
    }
}

/// One track of the rip: which CD track, the finished file, and its format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RipPlan {
    /// The track number the TOC lists (`CdToc`'s numbering, data tracks
    /// already dropped by the caller).
    pub number: u8,
    /// The finished file: `<destination folder>/<artist>/<album>/<NN - title>`.
    pub destination: PathBuf,
    pub format: RipFormat,
}

/// The characters a path cannot carry become `_` — separators included, which
/// is what keeps a title from turning into a path. The edges lose whitespace
/// and dots, so a segment can never be `.` or `..`.
///
/// This is `organize.rs`'s sanitizer, repeated because that one is private to
/// its module; the two must stay the same rule (a rip lands where "Organize
/// files" would have put it).
fn sanitize_segment(part: &str) -> String {
    let replaced: String = part
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    replaced.trim().trim_matches('.').to_owned()
}

/// One path segment: sanitized, and never empty — the placeholder is the one
/// `organize.rs` writes for the same missing tag, so both surfaces agree on
/// where the file goes.
fn segment_or(raw: &str, fallback: &str) -> String {
    let cleaned = sanitize_segment(raw)
        .trim_matches(|c: char| c == '-' || c == '_' || c.is_whitespace())
        .trim()
        .to_owned();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

/// The finished file name, in the layout `organize.rs` already uses:
/// `<artist>/<album>/<NN - title>.<ext>`, with the track number zero-padded to
/// two digits (music folders sort by name). Relative, so the caller joins it
/// onto the folder the user picked.
pub fn track_filename(artist: &str, album: &str, number: u8, title: &str, ext: &str) -> PathBuf {
    let artist = segment_or(artist, "Unknown Artist");
    let album = segment_or(album, "Unknown Album");
    let track_fallback = format!("Track {number:02}");
    let title = segment_or(title, &track_fallback);
    let ext = sanitize_segment(ext).to_lowercase();
    let file = if ext.is_empty() {
        format!("{number:02} - {title}")
    } else {
        format!("{number:02} - {title}.{ext}")
    };
    Path::new(&artist).join(&album).join(file)
}

/// The argv for one track's extraction, without the binary name:
/// `cd-paranoia [-d <dev>] <span> <outfile>`.
///
/// Verified against the tool's own usage text and source (the same tree
/// `parse_q_output` is pinned to):
/// <https://sources.debian.org/data/main/libc/libcdio-paranoia/10.2%2B2.0.2-2/src/cd-paranoia.c>
///
/// - the usage line is `cd-paranoia [options] <span> [outfile]`, i.e. the span
///   is the first positional (`argv[optind]`) and the outfile the second
///   (`argv[optind+1]`);
/// - `-d`, `--force-cdrom-device <dev>` names the drive and is optional (with
///   none the tool autodetects);
/// - WAV is the default output (`-w --output-wav`, "output as WAV file
///   (default)"), which is why no format flag is passed.
///
/// A span of **one bare number is one track**: `parse_offset` with `begin == -1`
/// answers the track's first sector, and with no hyphen in the span the end is
/// `cdda_track_lastsector` of that same track (a hyphen would make it a range,
/// and a `[mm:ss]` after the number an offset into it).
pub fn cd_paranoia_args(device: Option<&str>, track: u8, output: &Path) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(device) = device.map(str::trim).filter(|device| !device.is_empty()) {
        args.push("-d".to_owned());
        args.push(device.to_owned());
    }
    args.push(track.to_string());
    args.push(output.to_string_lossy().into_owned());
    args
}

/// The argv for the encode, without the binary name:
/// `ffmpeg -nostdin -loglevel error -progress pipe:1 -stats_period 0.5
/// -y -i <wav> -c:a <encoder> <destination>`.
///
/// `-progress pipe:1` is the machine-readable report on stdout (the keys are
/// pinned by `parse_ffmpeg_progress`), `-stats_period 0.5` makes it arrive
/// twice a second instead of every frame budget, `-nostdin` keeps ffmpeg off
/// the terminal it was started from, and `-loglevel error` keeps stderr to the
/// lines a failure actually needs.
pub fn ffmpeg_args(wav: &Path, output: &Path, format: RipFormat) -> Vec<String> {
    [
        "-nostdin",
        "-loglevel",
        "error",
        "-progress",
        "pipe:1",
        "-stats_period",
        "0.5",
        "-y",
        "-i",
        wav.to_string_lossy().as_ref(),
        "-c:a",
        format.encoder(),
        "-f",
        format.container(),
        output.to_string_lossy().as_ref(),
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect()
}

/// How many of a failing tool's own lines the error keeps. One cause line is
/// what a user needs; a whole progress bar is not.
const TAIL_LINES: usize = 6;

/// A single diagnostic line that would not fit an error message is cut here
/// rather than carried whole into the UI.
const MAX_DIAGNOSTIC_CHARS: usize = 300;

/// The last `keep` non-empty lines of a tool's output, joined on one line:
/// the cause is at the end, the banner and the progress bar are not. A tool
/// that said nothing says so. Both `\n` and `\r` end a line — `cd-paranoia`
/// redraws its progress bar with carriage returns and no newline.
fn tail_lines(text: &str, keep: usize) -> String {
    let mut kept: Vec<String> = Vec::new();
    for raw in text.split(['\n', '\r']) {
        let line = raw.trim();
        if line.is_empty() || keep == 0 {
            continue;
        }
        let line: String = line.chars().take(MAX_DIAGNOSTIC_CHARS).collect();
        if kept.len() == keep {
            kept.remove(0);
        }
        kept.push(line);
    }
    if kept.is_empty() {
        "no output".to_owned()
    } else {
        kept.join(" | ")
    }
}

/// The intermediate WAV of one track, in the system temp directory (never
/// inside the library, never inside the worktree).
fn temp_wav_path() -> PathBuf {
    let unique = std::process::id() as u64
        ^ std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64)
            .unwrap_or(0);
    std::env::temp_dir().join(format!("g-music-rip-{unique}.wav"))
}

/// The extracted audio ffmpeg still has to encode. It **never outlives the
/// rip**: the guard removes it when it drops, which is after the encode
/// finished — success or error. A failed rip must not leave a file behind
/// (S3: the library only ever gains finished tracks).
struct TempWav(PathBuf);

impl TempWav {
    fn new() -> Self {
        TempWav(temp_wav_path())
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWav {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

/// `ffmpeg` in this machine's PATH, if it is installed — the same lookup shape
/// as `cd_paranoia_binary`: nothing is spawned to find out whether it exists.
fn ffmpeg_binary() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("ffmpeg"))
        .find(|candidate| candidate.is_file())
}

/// Extract one track to a temp WAV through `cd-paranoia`. A missing binary and
/// a failing rip are the two different causes they are: the first names the
/// package, the second the tool's own last words. The returned guard owns the
/// file, so a failed extraction does not leave its partial WAV behind either.
fn rip_to_wav(device: Option<&str>, track: u8) -> Result<TempWav, String> {
    let wav = TempWav::new();
    let binary = cd_paranoia_binary().ok_or_else(|| CD_PARANOIA_MISSING.to_owned())?;
    let out = std::process::Command::new(binary)
        .args(cd_paranoia_args(device, track, wav.path()))
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => CD_PARANOIA_MISSING.to_owned(),
            _ => format!("failed to run cd-paranoia: {error}"),
        })?;
    if !out.status.success() {
        return Err(format!(
            "cd-paranoia could not rip track {track}: {}",
            tail_lines(&String::from_utf8_lossy(&out.stderr), TAIL_LINES)
        ));
    }
    Ok(wav)
}

/// Keep the tail of a child's stderr on its own thread, so a chatty tool can
/// never fill the pipe (and deadlock the encode) or grow a `String` nobody
/// reads. Only the last lines are kept: that is what a failure needs.
fn drain_tail<R: std::io::Read + Send + 'static>(
    stream: R,
    keep: usize,
) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept: std::collections::VecDeque<String> = std::collections::VecDeque::new();
        for line in std::io::BufReader::new(stream).lines().map_while(Result::ok) {
            for part in line.split('\r') {
                let part = part.trim();
                if part.is_empty() || keep == 0 {
                    continue;
                }
                if kept.len() == keep {
                    kept.pop_front();
                }
                kept.push_back(part.to_owned());
            }
        }
        kept.into_iter().collect::<Vec<_>>().join("\n")
    })
}

/// Encode an extracted WAV into `plan.destination`, reporting the microseconds
/// already encoded through `on_progress`.
///
/// The destination's folders are created here (the template nests
/// `<artist>/<album>`), the report is read from ffmpeg's stdout while it works,
/// and a failing ffmpeg answers with its own last words. This function does not
/// delete `wav`: that belongs to whoever owns the intermediate file.
fn encode_wav<F>(
    wav: &Path,
    plan: &RipPlan,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64),
{
    if let Some(parent) = plan.destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    // ffmpeg writes beside the destination and only a finished encode is
    // moved into place: a failed or interrupted one must not leave a
    // truncated track in the library, nor clobber a file that already lived
    // at the destination (R3-001).
    let mut part_name = plan.destination.as_os_str().to_os_string();
    part_name.push(".part");
    let part = plan.destination.with_file_name(part_name);
    let binary = ffmpeg_binary().ok_or_else(|| FFMPEG_MISSING.to_owned())?;
    let mut child = std::process::Command::new(binary)
        .args(ffmpeg_args(wav, &part, plan.format))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => FFMPEG_MISSING.to_owned(),
            _ => format!("failed to run ffmpeg: {error}"),
        })?;
    let stderr = child.stderr.take().expect("stderr was piped");
    let drain = drain_tail(stderr, TAIL_LINES);

    let stdout = child.stdout.take().expect("stdout was piped");
    for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(microseconds) = parse_ffmpeg_progress(&line) {
            on_progress(microseconds);
        }
        // The encode is the half that can be interrupted mid-track: the flag is
        // asked on every report, the child is killed rather than waited for, and
        // the half-written file goes away — a cancelled rip leaves no partial
        // track behind (S3). The tail thread ends with its pipe.
        if stop_requested(cancel).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            drop(drain);
            std::fs::remove_file(&part).ok();
            return Err(RIP_CANCELLED.to_owned());
        }
    }

    let status = child
        .wait()
        .map_err(|error| format!("failed to wait for ffmpeg: {error}"))?;
    let tail = drain.join().unwrap_or_default();
    if !status.success() {
        // The half-written `.part` goes away: the library only ever gains
        // finished tracks, and whatever was at the destination is untouched.
        std::fs::remove_file(&part).ok();
        return Err(format!(
            "ffmpeg could not encode the rip into {}: {}",
            plan.destination.display(),
            tail_lines(&tail, TAIL_LINES)
        ));
    }
    // Rename is atomic on the same filesystem: a finished track appears in
    // one piece, and the `.part` never stays behind on a failure here either.
    if let Err(error) = std::fs::rename(&part, &plan.destination) {
        std::fs::remove_file(&part).ok();
        return Err(format!(
            "could not move the finished rip into {}: {error}",
            plan.destination.display()
        ));
    }
    Ok(())
}

/// The microseconds of audio already encoded, from one `-progress pipe:1`
/// line — `out_time_us=<microseconds>`. Verified on the development host
/// (ffmpeg 8.1.3): each report block carries `out_time_us`, `out_time_ms`,
/// `out_time`, and ends with `progress=continue` (or `progress=end` on the last
/// one). Only `out_time_us` is read — the whole block is not. Before the first
/// frame the value is `N/A`, and the markers are not a time: both answer
/// `None`.
pub fn parse_ffmpeg_progress(line: &str) -> Option<u64> {
    line.trim().strip_prefix("out_time_us=")?.trim().parse().ok()
}

/// Rip one CD track and encode it into `plan.destination` (T4 of the task doc).
///
/// Extraction and encoding are two child processes, so the whole job runs on a
/// blocking thread (`tauri::async_runtime::spawn_blocking`, the shape the other
/// command-layer jobs use) while the caller's future waits:
///
/// 1. `cd-paranoia [-d <dev>] <track> <temp wav>` extracts the track;
/// 2. `ffmpeg ... -progress pipe:1 <temp wav> -c:a <encoder> <destination>`
///    encodes it, reporting the microseconds of audio already done through
///    `on_progress` while it runs.
///
/// The intermediate WAV is a temp file of the rip: it is removed when the rip
/// ends — encoded, failed, or replaced — never left behind (`TempWav`).
pub async fn rip_track<F>(
    device: Option<&str>,
    plan: &RipPlan,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64) + Send + 'static,
{
    let plan = plan.clone();
    let device = device.map(str::to_owned);
    tauri::async_runtime::spawn_blocking(move || {
        // The guard lives until after the encode returns, so the WAV is gone
        // whether the encode succeeded or not.
        let wav = rip_to_wav(device.as_deref(), plan.number)?;
        // The extraction is one `cd-paranoia` run and cannot be interrupted
        // from here: a cancel asked during it is honoured before the encode
        // starts, which is the first point the rip could stop.
        stop_requested(cancel.as_deref())?;
        encode_wav(wav.path(), &plan, cancel.as_deref(), on_progress)
    })
    .await
    .map_err(|error| format!("the rip task did not finish: {error}"))?
}

// ---- closing the track: tags and embedded artwork (T5) ----

/// Largest cover this half of the rip accepts, in bytes. The online lookup in
/// `covers.rs` caps a download at 6 MiB, so anything bigger is a caller bug,
/// not artwork (`tags_editor.rs` draws the same line at 8 MiB).
const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;

/// The Cover Art Archive's front image for a release, at the 500 px size the
/// panels show. Public, no account, no token: the release id the MusicBrainz
/// lookup already answered is the whole request.
const COVER_ARCHIVE: &str = "https://coverartarchive.org/release";

/// The year a MusicBrainz date carries: `YYYY`, `YYYY-MM` and `YYYY-MM-DD` all
/// answer `YYYY`.
///
/// A date with no four leading digits is **refused**, not skipped: a skipped
/// year would be reported as a tagged track that silently lost a field, which
/// is the one thing this module must never do.
fn year_of(date: &str) -> Result<u32, String> {
    let date = date.trim();
    let digits: String = date.chars().take(4).collect();
    if digits.chars().count() != 4 || !digits.chars().all(|digit| digit.is_ascii_digit()) {
        return Err(format!(
            "'{date}' carries no year to write: expected YYYY, YYYY-MM or YYYY-MM-DD"
        ));
    }
    digits
        .parse()
        .map_err(|_| format!("'{date}' carries no year to write"))
}

/// The image type a tag may carry, read from the **bytes**: PNG, JPEG and GIF
/// are the three a picture item can honestly hold (`tags_editor::image_mime`
/// is the same rule; it is private to its module). Everything else — a WebP,
/// a BMP, a text body — answers `None` and is refused by the callers.
fn sniff_mime(bytes: &[u8]) -> Option<MimeType> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(MimeType::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(MimeType::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(MimeType::Gif)
    } else {
        None
    }
}

/// The type a caller's MIME label names, or a refusal. Only the three types a
/// tag can carry are accepted; `image/jpg` is the short spelling lofty itself
/// reads, so it is accepted as the same type.
fn mime_from_label(mime: &str) -> Result<MimeType, String> {
    let label = mime.trim().to_lowercase();
    match label.as_str() {
        "image/jpeg" | "image/jpg" => Ok(MimeType::Jpeg),
        "image/png" => Ok(MimeType::Png),
        "image/gif" => Ok(MimeType::Gif),
        other => Err(format!(
            "'{other}' is not a cover MIME a tag can carry: PNG, JPEG or GIF"
        )),
    }
}

/// `bytes` as a `data:` URI with the type their header declares — the shape
/// `covers.rs` hands a cover to the frontend — or `None` for bytes no tag
/// could carry.
fn cover_data_uri(bytes: &[u8]) -> Option<String> {
    let mime = sniff_mime(bytes)?;
    Some(format!(
        "data:{};base64,{}",
        mime.as_str(),
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// True when `id` can be a MusicBrainz release id. The id is used as a URL
/// path segment **and** as a cache file name, so anything outside
/// `[A-Za-z0-9-]` is refused before it can be either — the alphanumeric guard
/// `audius.rs` puts in front of its own ids.
fn release_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Where the cover of one release is cached, under the app's cache directory.
fn cover_cache_path(dir: &Path, release_id: &str) -> PathBuf {
    dir.join(format!("{release_id}.img"))
}

/// The cached cover of this release as a data URI, if one was ever downloaded.
/// A cache file that is not an image is not a cover: it answers `None`, so the
/// fetch simply asks the archive again instead of failing forever on it.
fn cached_cover(dir: &Path, release_id: &str) -> Option<String> {
    let bytes = std::fs::read(cover_cache_path(dir, release_id)).ok()?;
    cover_data_uri(&bytes)
}

/// The front cover of one MusicBrainz release, downloaded from the Cover Art
/// Archive and cached under `dir` — the app cache directory, the same place
/// `covers.rs` caches into.
///
/// Why not `covers::fetch`: that one takes an artist and an album, searches
/// MusicBrainz itself and keys its cache on the two names. A rip already has
/// the **release id**, the archive's own handle, so the request is one GET and
/// the cache key is that id — nothing in `covers.rs` is exported to reuse here,
/// and the shared part (a `data:` URI with the sniffed type) is six lines.
///
/// Answers the image as a data URI, `None` when the release has no front image
/// (the archive's `404`: silence, not a failure), and an error when the lookup
/// itself failed. Nothing is embedded here — [`embed_cover_track`] is what a
/// track that cannot take the picture refuses.
pub async fn fetch_cover(release_id: &str, dir: &Path) -> Result<Option<String>, String> {
    if !release_id_ok(release_id) {
        return Err(format!("'{release_id}' is not a MusicBrainz release id"));
    }
    if let Some(uri) = cached_cover(dir, release_id) {
        return Ok(Some(uri));
    }

    let client = reqwest::Client::builder()
        .user_agent(concat!(
            "G-Music/",
            env!("CARGO_PKG_VERSION"),
            " (local music player)"
        ))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(format!("{COVER_ARCHIVE}/{release_id}/front-500"))
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("Cover Art Archive HTTP {}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|error| error.to_string())?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() > MAX_COVER_BYTES {
        return Err(format!(
            "the cover of {release_id} is larger than {MAX_COVER_BYTES} bytes"
        ));
    }
    let Some(uri) = cover_data_uri(&bytes) else {
        return Err(format!(
            "the archive answered {release_id} with something that is not a PNG, JPEG or GIF"
        ));
    };

    let path = cover_cache_path(dir, release_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("creating {}: {error}", parent.display()))?;
    }
    std::fs::write(&path, &bytes)
        .map_err(|error| format!("caching {}: {error}", path.display()))?;
    Ok(Some(uri))
}

/// Write the rip's tags into the **already encoded** track.
///
/// The fixed fields go to the format's **primary** tag — ID3v2 for MP3 and WAV,
/// Vorbis comments for FLAC — attached fresh when the file has none, which is
/// the rule `tags_editor.rs` follows. A WAV's `RIFF INFO` chunk is left alone
/// on purpose: it can carry neither a year nor a picture, so the fields and the
/// artwork land together in the ID3v2 chunk a WAV also supports (verified
/// against lofty 0.22 and pinned by the WAV test). A blank field is not written
/// at all: an empty item is junk no reader displays.
///
/// `number` with `total` becomes the track's `n/total` pair, spelled the way
/// each format reads it back (`TRCK` on ID3v2, `TRACKNUMBER` plus `TRACKTOTAL`
/// on Vorbis comments); without `total` the track keeps `number` alone. `year`
/// is the MusicBrainz date, and only its year is written.
///
/// Honesty (`tags_editor.rs`'s rule of gold): every field is **read back** after
/// the save and the call fails naming the ones the file did not keep, so a
/// silent lofty no-op can never be reported as a tagged track.
pub fn tag_track(
    path: &Path,
    artist: &str,
    album: &str,
    title: &str,
    number: u8,
    total: Option<u8>,
    year: Option<&str>,
) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("'{}' is not a file", path.display()));
    }
    // Resolved before the file is opened: a date that carries no year is a
    // refusal, never a half-tagged track.
    let year = match year.map(str::trim).filter(|date| !date.is_empty()) {
        Some(date) => Some(year_of(date)?),
        None => None,
    };
    let artist = artist.trim();
    let album = album.trim();
    let title = title.trim();

    let mut file = lofty::probe::Probe::open(path)
        .map_err(|error| format!("reading tags: {error}"))?
        .read()
        .map_err(|error| format!("reading tags: {error}"))?;
    let primary = file.primary_tag_type();
    if file.primary_tag().is_none() {
        file.insert_tag(Tag::new(primary));
    }
    {
        let Some(tag) = file.primary_tag_mut() else {
            // Unreachable (the tag was just attached); kept explicit so a write
            // can never be reported without a tag to receive it.
            return Err("the file has no writable tag".to_owned());
        };
        if !title.is_empty() {
            tag.set_title(title.to_owned());
        }
        if !artist.is_empty() {
            tag.set_artist(artist.to_owned());
        }
        if !album.is_empty() {
            tag.set_album(album.to_owned());
        }
        tag.set_track(u32::from(number));
        if let Some(total) = total {
            tag.set_track_total(u32::from(total));
        }
        if let Some(year) = year {
            tag.set_year(year);
        }
    }
    file.save_to_path(path, WriteOptions::default())
        .map_err(|error| format!("saving tags: {error}"))?;

    // Honesty: what the file answers now is the only evidence that counts, and
    // everything that did not survive is named in one error.
    let back = lofty::read_from_path(path).map_err(|error| format!("reading tags: {error}"))?;
    let Some(tag) = back.primary_tag() else {
        return Err(format!(
            "{}: the saved file carries no tag",
            path.display()
        ));
    };
    let mut expected: Vec<(&str, String, Option<String>)> = Vec::new();
    if !title.is_empty() {
        expected.push(("title", title.to_owned(), tag.title().map(|v| v.trim().to_owned())));
    }
    if !artist.is_empty() {
        expected.push(("artist", artist.to_owned(), tag.artist().map(|v| v.trim().to_owned())));
    }
    if !album.is_empty() {
        expected.push(("album", album.to_owned(), tag.album().map(|v| v.trim().to_owned())));
    }
    expected.push(("track number", number.to_string(), tag.track().map(|n| n.to_string())));
    if let Some(total) = total {
        expected.push((
            "track total",
            total.to_string(),
            tag.track_total().map(|n| n.to_string()),
        ));
    }
    if let Some(year) = year {
        expected.push(("year", year.to_string(), tag.year().map(|y| y.to_string())));
    }
    let missing: Vec<String> = expected
        .into_iter()
        .filter(|(_, wanted, read)| read.as_deref() != Some(wanted.as_str()))
        .map(|(field, wanted, read)| match read {
            Some(read) => format!("{field} (wrote {wanted:?}, read back {read:?})"),
            None => format!("{field} (wrote {wanted:?}, the file kept nothing)"),
        })
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} did not keep the tags it was given: {}",
            path.display(),
            missing.join("; ")
        ))
    }
}

/// Embed `image` as the **front cover** of the already tagged track.
///
/// Every format the rip can produce takes it: `flac` and `mp3` in their own
/// picture item, and `wav` in the ID3v2 `APIC` frame of the chunk WAV files
/// carry (verified with lofty 0.22, pinned by a test). If a format ever refuses
/// it, this answers an error naming the cause — never a false success — and the
/// rip panel's honest fallback is a `cover.jpg` written beside the tracks.
///
/// The type comes from the **bytes**; `mime` is the caller's claim and only
/// agrees with them or is refused, so a tag can never carry a lie. Existing
/// pictures in the primary tag are cleared first: writing the cover twice
/// leaves one front cover, not one per run. Other tags and the audio stream are
/// not touched.
///
/// Honesty, same rule as [`tag_track`]: the picture is read back after the save
/// and must be there, whole, as the front cover with the type it was written
/// with.
pub fn embed_cover_track(path: &Path, image: &[u8], mime: &str) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("'{}' is not a file", path.display()));
    }
    let declared = mime_from_label(mime)?;
    if image.is_empty() {
        return Err("the cover image is empty".to_owned());
    }
    if image.len() > MAX_COVER_BYTES {
        return Err(format!(
            "the cover image is larger than {MAX_COVER_BYTES} bytes"
        ));
    }
    let Some(sniffed) = sniff_mime(image) else {
        return Err(format!(
            "the cover is not the {mime} it was declared as: no PNG, JPEG or GIF header"
        ));
    };
    if sniffed != declared {
        return Err(format!(
            "the cover was declared {mime} but its bytes are {}: the tag would carry a lie",
            sniffed.as_str()
        ));
    }

    let mut file = lofty::probe::Probe::open(path)
        .map_err(|error| format!("reading tags: {error}"))?
        .read()
        .map_err(|error| format!("reading tags: {error}"))?;
    let primary = file.primary_tag_type();
    if file.primary_tag().is_none() {
        file.insert_tag(Tag::new(primary));
    }
    {
        let Some(tag) = file.primary_tag_mut() else {
            return Err("the file has no writable tag".to_owned());
        };
        // "This is the cover now", the rule `tags_editor::replace_cover`
        // applies, limited to the tag this writes into.
        while !tag.pictures().is_empty() {
            tag.remove_picture(0);
        }
        tag.push_picture(Picture::new_unchecked(
            PictureType::CoverFront,
            Some(sniffed.clone()),
            None,
            image.to_vec(),
        ));
    }
    file.save_to_path(path, WriteOptions::default())
        .map_err(|error| format!("saving tags: {error}"))?;

    let back = lofty::read_from_path(path).map_err(|error| format!("reading tags: {error}"))?;
    let Some(tag) = back.primary_tag() else {
        return Err(format!(
            "{}: the saved file carries no tag",
            path.display()
        ));
    };
    let pictures = tag.pictures();
    if pictures.len() != 1 {
        return Err(format!(
            "{} kept {} pictures where one front cover was written",
            path.display(),
            pictures.len()
        ));
    }
    let picture = &pictures[0];
    if picture.pic_type() != PictureType::CoverFront {
        return Err(format!(
            "{} kept the cover as {:?}, not as the front cover",
            path.display(),
            picture.pic_type()
        ));
    }
    if picture.mime_type() != Some(&sniffed) {
        return Err(format!(
            "{} kept the cover as {:?}, not as {}",
            path.display(),
            picture.mime_type(),
            sniffed.as_str()
        ));
    }
    if picture.data() != image {
        return Err(format!(
            "{} kept a picture that is not the cover that was written",
            path.display()
        ));
    }
    Ok(())
}

// ---- the orchestrated rip (T6): what the panel asks for ----

/// Shown when a second rip is asked for while one runs. One drive, one
/// ripper: the answer names the reason and the way out instead of queueing a
/// second pair of child processes behind the first.
pub const RIP_BUSY: &str = "a CD rip is already running — wait for it to finish or cancel it";

/// The cancellation's own answer. It is a decision, not a failure: the panel
/// paints it as "cancelled", and what was already ripped stays on disk.
pub const RIP_CANCELLED: &str = "the CD rip was cancelled";

/// One second of CD audio is 75 sectors (the disc's own frame rate), and the
/// TOC's offsets are counted in those sectors.
const SECTORS_PER_SECOND: u64 = 75;

/// Whether this machine can rip at all: `cd-paranoia` is in PATH. A lookup
/// only, nothing is spawned — this is what disables the panel's Rip button
/// with its tooltip, and what [`CD_PARANOIA_MISSING`] names when somebody asks
/// anyway.
pub fn ripper_available() -> bool {
    cd_paranoia_binary().is_some()
}

/// The cancel decision, asked at every point a rip can be interrupted: between
/// two tracks and on every progress line of the encoder. Pure, so the rule is
/// pinned by a test instead of by a drive.
pub fn stop_requested(cancel: Option<&AtomicBool>) -> Result<(), String> {
    match cancel {
        Some(flag) if flag.load(Ordering::SeqCst) => Err(RIP_CANCELLED.to_owned()),
        _ => Ok(()),
    }
}

/// The length of one CD track in microseconds, from the TOC's own offsets: the
/// gap to the next track, or to the lead-out for the last one. `None` when the
/// TOC does not list that track — the panel then paints no share instead of an
/// invented one.
pub fn track_duration_us(toc: &CdToc, number: u8) -> Option<u64> {
    let index = usize::from(number.checked_sub(toc.first_track)?);
    let start = *toc.track_offsets.get(index)?;
    let end = toc
        .track_offsets
        .get(index + 1)
        .copied()
        .unwrap_or(toc.leadout);
    Some(u64::from(end.checked_sub(start)?) * 1_000_000 / SECTORS_PER_SECOND)
}

/// This track's share of the work, clamped to `0..=1`: the microseconds the
/// encoder reported over the length the TOC estimated. `out_time_us` can pass
/// the estimate by a frame or two, hence the clamp; with no estimate there is
/// no share at all, and the panel paints an indeterminate bar.
pub fn track_fraction(encoded_us: u64, duration_us: Option<u64>) -> Option<f64> {
    let duration = duration_us.filter(|duration| *duration > 0)?;
    Some((encoded_us as f64 / duration as f64).clamp(0.0, 1.0))
}

/// One track of the request: the CD number and the title of the release the
/// user chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RipPick {
    pub number: u8,
    pub title: String,
}

/// What `cdrip_start` receives: the disc `cdrip_scan` reported, the release the
/// user picked, the format, the destination folder and the tracks that were
/// ticked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RipRequest {
    /// The TOC the panel scanned: the track lengths the progress wants, and the
    /// disc's total track count for the tags.
    pub toc: CdToc,
    /// The drive, for a machine with more than one (`/dev/sr0`).
    #[serde(default)]
    pub device: Option<String>,
    /// MusicBrainz release id: the cover's handle and the source of the titles.
    pub release_id: String,
    pub artist: String,
    pub album: String,
    /// The MusicBrainz date; only its year is written to the tags.
    #[serde(default)]
    pub date: Option<String>,
    pub format: RipFormat,
    /// The folder the user picked: the template nests `<artist>/<album>` under
    /// it.
    pub destination: String,
    /// The tracks the user ticked, in whatever order the panel sent them.
    pub tracks: Vec<RipPick>,
}

/// The title the request carries for one track number, trimmed; a release that
/// titles nothing answers `""`, which both the naming template and the tag
/// treat as "no title" instead of writing an empty item.
fn pick_title(request: &RipRequest, number: u8) -> String {
    request
        .tracks
        .iter()
        .find(|pick| pick.number == number)
        .map(|pick| pick.title.trim().to_owned())
        .unwrap_or_default()
}

/// The per-track plan of a request, in disc order.
///
/// Everything a rip could get wrong is refused here, before a byte is read from
/// the drive: no destination, a release id that is neither a URL path nor a
/// cache name, an empty selection ("0 tracks ripped" would be a lie), a track
/// number the disc does not have (the wrong sectors), and the same track twice
/// (one path, two rips). Pure: no drive, no ffmpeg, no network.
pub fn plan_request(request: &RipRequest) -> Result<Vec<RipPlan>, String> {
    let destination = request.destination.trim();
    if destination.is_empty() {
        return Err("no destination folder was chosen".to_owned());
    }
    if !release_id_ok(&request.release_id) {
        return Err(format!(
            "'{}' is not a MusicBrainz release id",
            request.release_id
        ));
    }
    if request.tracks.is_empty() {
        return Err("no track was selected".to_owned());
    }
    // A TOC without tracks, or with more than the 99 slots a disc id
    // hashes, cannot be this disc's: refused here, and the same check
    // covers the later lookup (R3-002, and R3-001 of the follow-up review:
    // 100..255 lengths used to pass with only 99 hashed).
    if let Some(error) = request.toc.disc_id_error() {
        return Err(error);
    }
    // The release's date is part of what the tags write, so it is refused
    // here — before a byte is read from the drive — instead of failing the
    // tag step after the rip already happened (R1-001).
    if let Some(date) = request.date.as_deref() {
        year_of(date)?;
    }
    let folder = Path::new(destination);
    let ext = request.format.extension();
    let mut plans: Vec<RipPlan> = Vec::with_capacity(request.tracks.len());
    // Checked above: a TOC that reached here has a last track.
    let last_track = request
        .toc
        .last_track()
        .expect("the TOC was checked for tracks");
    for pick in &request.tracks {
        if pick.number < request.toc.first_track || pick.number > last_track {
            return Err(format!(
                "track {} is not on this disc ({}..{})",
                pick.number,
                request.toc.first_track,
                last_track
            ));
        }
        if plans.iter().any(|plan| plan.number == pick.number) {
            return Err(format!("track {} was selected twice", pick.number));
        }
        plans.push(RipPlan {
            number: pick.number,
            destination: folder.join(track_filename(
                &request.artist,
                &request.album,
                pick.number,
                &pick.title,
                ext,
            )),
            format: request.format,
        });
    }
    plans.sort_by_key(|plan| plan.number);
    Ok(plans)
}

/// The single rip the app may run, and the flag that stops it.
///
/// `None` in the slot **is** the "one rip at a time" rule: a second
/// [`RipState::begin`] is refused with [`RIP_BUSY`] instead of queueing two
/// `cd-paranoia`/`ffmpeg` pairs on one drive. The flag is an `Arc` so the
/// orchestrator keeps the very flag [`RipState::cancel`] sets, and a cancel
/// never outlives the rip it stopped (`finish` drops the slot, the next `begin`
/// starts from a clean flag).
pub struct RipState {
    current: Mutex<Option<Arc<AtomicBool>>>,
}

impl RipState {
    pub const fn new() -> Self {
        RipState {
            current: Mutex::new(None),
        }
    }

    /// Claim the drive for one rip, answering the flag that rip watches.
    pub fn begin(&self) -> Result<Arc<AtomicBool>, String> {
        let mut current = self.lock();
        if current.is_some() {
            return Err(RIP_BUSY.to_owned());
        }
        let flag = Arc::new(AtomicBool::new(false));
        *current = Some(Arc::clone(&flag));
        Ok(flag)
    }

    /// Ask the running rip to stop; answers whether there was one to stop.
    pub fn cancel(&self) -> bool {
        match self.lock().as_ref() {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// Release the drive. Idempotent: the rip calls it whatever it answered.
    pub fn finish(&self) {
        *self.lock() = None;
    }

    pub fn is_running(&self) -> bool {
        self.lock().is_some()
    }

    /// A poisoned lock is not worth a second failure mode here: the state is one
    /// optional flag, and the rip it belonged to is over either way.
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Arc<AtomicBool>>> {
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for RipState {
    fn default() -> Self {
        Self::new()
    }
}

/// The app's ripper. A process-wide static instead of a new `AppState` field, so
/// the rule lives with the module that enforces it and the commands need no
/// extra registration.
pub static RIP: RipState = RipState::new();

/// One `cdrip-progress` report: the panel paints `fraction` as this track's bar
/// and `tracks_done / total_tracks` as the disc's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RipProgress {
    /// The CD track being ripped right now.
    pub track: u8,
    /// Tracks in this request.
    pub total_tracks: usize,
    /// Tracks already finished.
    pub tracks_done: usize,
    /// Microseconds the encoder has written for this track, when it said.
    pub bytes_us: Option<u64>,
    /// This track's share (0..=1), from the TOC's own length estimate.
    pub fraction: Option<f64>,
}

/// What a finished rip answers, and what `cdrip-done` carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RipOutcome {
    /// Tracks that are on disk, tagged and covered.
    pub tracks_done: usize,
    /// The user stopped it: what `tracks_done` counted stays where it is.
    pub cancelled: bool,
    /// The artwork's own failure, kept apart from the rip: the audio and its
    /// tags are whole, only the picture is missing.
    pub cover_error: Option<String>,
}

/// The bytes and the MIME label of a `data:` URI — the pair
/// [`embed_cover_track`] takes — or `None` for a string this module did not
/// build ([`fetch_cover`] is the only producer, and the panel only reads it).
fn data_uri_parts(uri: &str) -> Option<(Vec<u8>, String)> {
    let (label, payload) = uri.strip_prefix("data:")?.split_once(";base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .ok()?;
    Some((bytes, label.to_owned()))
}

/// Run one rip end to end: for every ticked track — extract it, encode it, tag
/// it, embed the cover — in disc order, reporting progress through `report`.
///
/// `cancel` is the flag [`RipState::begin`] handed out. It is asked between two
/// tracks and on every progress line of the encoder, so a cancel is answered
/// within one report instead of waiting for the whole track; the extraction of
/// the track already running cannot be interrupted, and the next point the rip
/// can stop is its encode.
///
/// What happens when something goes wrong, in the order it can happen: a track
/// that fails stops the rip with the tool's own message (what was finished
/// stays on disk); a cancel answers `Ok` with `cancelled` set, because it is a
/// decision and not an error; a cover that cannot be written leaves
/// `cover_error` beside the result and never costs a track.
pub async fn run_rip<F>(
    cancel: Arc<AtomicBool>,
    request: &RipRequest,
    cover_dir: &Path,
    report: F,
) -> Result<RipOutcome, String>
where
    F: FnMut(RipProgress) + Send + 'static,
{
    // Everything that can be refused is refused before the drive is touched.
    let plans = plan_request(request)?;
    let total_tracks = plans.len();
    let total_on_disc = request.toc.track_offsets.len() as u8;
    let report = Arc::new(Mutex::new(report));

    // One cover for the whole disc: every track carries the same front. A lookup
    // that fails is not the rip's failure — it is reported beside it.
    let (cover, mut cover_error) = match fetch_cover(&request.release_id, cover_dir).await {
        Ok(Some(uri)) => (data_uri_parts(&uri), None),
        Ok(None) => (None, None),
        Err(error) => (None, Some(error)),
    };

    let mut tracks_done = 0usize;
    // Bounded by the request's own track list: one pass, no retry, so the loop
    // cannot spin.
    for plan in &plans {
        // Between two tracks: the cheapest place to stop, and where a cancel
        // asked during the previous one lands.
        if stop_requested(Some(&cancel)).is_err() {
            return Ok(RipOutcome {
                tracks_done,
                cancelled: true,
                cover_error,
            });
        }
        let number = plan.number;
        let done = tracks_done;
        let duration = track_duration_us(&request.toc, number);
        let progress = {
            let report = Arc::clone(&report);
            move |microseconds: u64| {
                let snapshot = RipProgress {
                    track: number,
                    total_tracks,
                    tracks_done: done,
                    bytes_us: Some(microseconds),
                    fraction: track_fraction(microseconds, duration),
                };
                if let Ok(mut emit) = report.lock() {
                    emit(snapshot);
                }
            }
        };
        match rip_track(request.device.as_deref(), plan, Some(Arc::clone(&cancel)), progress).await {
            Ok(()) => {}
            Err(error) if error == RIP_CANCELLED => {
                return Ok(RipOutcome {
                    tracks_done,
                    cancelled: true,
                    cover_error,
                });
            }
            Err(error) => return Err(error),
        }

        // The tags and the picture are file IO on the finished track: off the
        // async thread, like the rip itself. A tag the file does not keep is the
        // track's failure (that file is on disk and would be reported as tagged
        // otherwise); the picture is not, and its cause travels in the outcome.
        let path = plan.destination.clone();
        let artist = request.artist.clone();
        let album = request.album.clone();
        let title = pick_title(request, number);
        let date = request.date.clone();
        let image = cover.clone();
        let closed = tauri::async_runtime::spawn_blocking(move || {
            tag_track(
                &path,
                &artist,
                &album,
                &title,
                number,
                Some(total_on_disc),
                date.as_deref(),
            )?;
            Ok::<_, String>(match image {
                Some((bytes, mime)) => embed_cover_track(&path, &bytes, &mime).err(),
                None => None,
            })
        })
        .await
        .map_err(|error| format!("closing track {number} did not finish: {error}"))?;
        match closed {
            Ok(Some(error)) => {
                cover_error = cover_error.or(Some(format!("track {number}: {error}")));
            }
            Ok(None) => {}
            // The track's own path is in the message already; the number is what
            // tells the user which of the disc's tracks it was.
            Err(error) => return Err(format!("track {number}: {error}")),
        }
        tracks_done += 1;
    }

    // A cancel that arrived while the last track was being closed (tags,
    // picture) is still a cancel: the outcome reports it instead of a
    // completed rip (R3-002).
    if stop_requested(Some(&cancel)).is_err() {
        return Ok(RipOutcome {
            tracks_done,
            cancelled: true,
            cover_error,
        });
    }
    Ok(RipOutcome {
        tracks_done,
        cancelled: false,
        cover_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live-captured discid wire shape (2026-12-07), trimmed to the
    /// fields the parser reads: see `parse_reads_the_captured_discid_wire_shape`.
        const FIXTURE_DISCID_BODY: &str = r#"{"releases":[{"id":"d3dc4be9-9749-4959-99e5-133d0cb467fe","title":"Ettella Diamant","date":"2004","country":"SK","status":"Official","cover-art-archive":{"artwork":true,"count":1,"darkened":false,"front":true,"back":false},"artist-credit":[{"name":"Ettella Diamant","joinphrase":""}],"media":[{"position":1,"format":"CD","track-count":6,"track-offset":0,"discs":[{"id":"49HHV7Eb8UKF3aQiNmu1GR8vKTY-"}],"tracks":[{"length":202840,"recording":{"title":"Rysperdal Gstp","id":"9b743096-62a0-493f-9d8a-bdde49ca0669"}},{"length":226013,"recording":{"title":"Nicotine","id":"34c82fdc-463f-4879-b3d1-c30452870ea9"}},{"length":190373,"recording":{"title":"Genius","id":"b51bb757-bac7-4ef5-9b96-aadc0ea7cb89"}},{"length":224293,"recording":{"title":"Twilight","id":"af76f7ba-228e-4c9b-b118-5c686450a037"}},{"length":227666,"recording":{"title":"Dunkelheit","id":"b822f6f9-d3ec-4641-8e2c-d0b22f13056b"}},{"length":199640,"recording":{"title":"Smog","id":"ebc7c849-5192-4a7b-8710-0b22998dee2a"}}]}]}]}"#;


    /// The official audio-CD example from
    /// <https://musicbrainz.org/doc/Disc_ID_Calculation>: 6 tracks, offsets
    /// already in +150 terms.
    fn official_audio_cd() -> CdToc {
        CdToc {
            first_track: 1,
            track_offsets: vec![150, 15363, 32314, 46592, 63414, 80489],
            leadout: 95462,
        }
    }

    /// The official multi-session (CD-Extra) example from the same page: 7
    /// audio tracks, the data track dropped and the lead-out derived from the
    /// data session's start minus the 11400-sector session gap.
    fn official_multisession_cd() -> CdToc {
        CdToc {
            first_track: 1,
            track_offsets: vec![150, 14109, 33586, 53077, 65781, 77892, 99174],
            leadout: 114574,
        }
    }

    /// The page's expected answer for the audio CD.
    #[test]
    fn disc_id_matches_the_official_audio_cd_example() {
        assert_eq!(
        disc_id(&official_audio_cd()).expect("the official example has tracks"),
        "49HHV7Eb8UKF3aQiNmu1GR8vKTY-"
    );
    }

    /// The page's expected answer for the CD-Extra disc: same algorithm, the
    /// base64 alphabet carries a `.` and the disc id still ends in `-`.
    #[test]
    fn disc_id_matches_the_official_multisession_example() {
        assert_eq!(
            disc_id(&official_multisession_cd()).expect("the example has tracks"),
            "BPnh1KU.hea1C.KMYWLGZkHJr0w-"
        );
    }

    /// A disc id is always 28 characters (20 bytes of SHA-1, unpadded base64).
    #[test]
    fn disc_id_is_always_28_characters() {
        for toc in [official_audio_cd(), official_multisession_cd()] {
            assert_eq!(disc_id(&toc).expect("the example has tracks").len(), 28);
        }
    }

    /// The toc parameter is plus-separated and starts `first+last+leadout`.
    #[test]
    fn toc_param_lists_first_last_leadout_then_offsets() {
        assert_eq!(
            toc_param(&official_audio_cd()).expect("the example has tracks"),
            "1+6+95462+150+15363+32314+46592+63414+80489"
        );
    }

    /// A non-1 first track is rendered as-is in both outputs.
    #[test]
    fn a_non_one_first_track_is_kept() {
        let toc = CdToc {
            first_track: 2,
            track_offsets: vec![150, 5000],
            leadout: 9000,
        };
        assert_eq!(toc_param(&toc).expect("two tracks"), "2+3+9000+150+5000");
        assert_eq!(toc.last_track(), Some(3));
    }

    /// An empty TOC cannot answer a last track, and the checked arithmetic
    /// says so instead of underflowing (R3-002).
    #[test]
    fn an_empty_toc_has_no_last_track() {
        let empty = CdToc {
            first_track: 1,
            track_offsets: Vec::new(),
            leadout: 150,
        };
        assert_eq!(empty.last_track(), None);
        // `first_track + 0 - 1` is exactly the case that underflowed.
        let zero_start = CdToc {
            first_track: 0,
            track_offsets: Vec::new(),
            leadout: 150,
        };
        assert_eq!(zero_start.last_track(), None);
        // More offsets than a u8 can count is not a disc either.
        let huge = CdToc {
            first_track: 1,
            track_offsets: vec![150; 256],
            leadout: 150,
        };
        assert_eq!(huge.last_track(), None);
    }

    /// The 99-slot boundary itself: 99 offsets plan, 100 are refused - the
    /// old guard only caught lengths a u8 cannot hold, so 100..255 passed
    /// while just the first 99 would be hashed (R3-001 of the follow-up
    /// review).
    #[test]
    fn the_ninety_nine_slot_boundary_is_where_a_toc_stops_being_a_disc() {
        let ninety_nine = CdToc {
            first_track: 1,
            track_offsets: vec![150; 99],
            leadout: 15_000,
        };
        assert_eq!(ninety_nine.disc_id_error(), None);
        assert!(disc_id(&ninety_nine).is_ok());
        let hundred = CdToc {
            first_track: 1,
            track_offsets: vec![150; 100],
            leadout: 15_000,
        };
        assert_eq!(
            hundred.disc_id_error().as_deref(),
            Some("the scanned TOC lists 100 tracks, more than the 99 a disc id hashes")
        );
        assert!(disc_id(&hundred).is_err());
    }

    /// Track numbers are 1..99: a 0 start would shift every slot in the
    /// hash (track 1 would read the second offset) — refused, not hashed
    /// into somebody else's disc id.
    #[test]
    fn a_toc_starting_at_track_zero_is_refused() {
        let zero = CdToc {
            first_track: 0,
            track_offsets: vec![150, 5000],
            leadout: 9000,
        };
        assert_eq!(zero.disc_id_error().as_deref(), Some("the scanned TOC starts at track 0"));
        assert!(disc_id(&zero).is_err());
        assert!(toc_param(&zero).is_err());
    }

    /// A late start can end past the 99 slots with a length the count check
    /// accepts: 50 + 60 tracks ends at 109, and only 1..99 exist in the
    /// layout — the tail would be dropped silently from the hash.
    #[test]
    fn a_toc_ending_past_track_ninety_nine_is_refused() {
        // The boundary itself: starting at 41 with 59 tracks ends at 99.
        let ending_at_99 = CdToc {
            first_track: 41,
            track_offsets: vec![150; 59],
            leadout: 9000,
        };
        assert_eq!(ending_at_99.disc_id_error(), None);
        assert!(disc_id(&ending_at_99).is_ok());
        // One track further ends at 100: refused in both builders.
        let ending_at_100 = CdToc {
            first_track: 42,
            track_offsets: vec![150; 59],
            leadout: 9000,
        };
        assert_eq!(
            ending_at_100.disc_id_error().as_deref(),
            Some("the scanned TOC ends at track 100, beyond the 99 a disc id hashes")
        );
        assert!(disc_id(&ending_at_100).is_err());
        assert!(toc_param(&ending_at_100).is_err());
    }

    /// The builders refuse the TOC the layout cannot express instead of
    /// panicking on it: `disc_id` and `toc_param` answer the error the
    /// caller can surface (R1-001/R1-002 of the follow-up review).
    #[test]
    fn disc_id_and_toc_param_refuse_an_empty_toc() {
        let empty = CdToc {
            first_track: 1,
            track_offsets: Vec::new(),
            leadout: 150,
        };
        for error in [disc_id(&empty).err(), toc_param(&empty).err()] {
            assert_eq!(error.as_deref(), Some("the scanned TOC lists no track"));
        }
    }

    /// Slot `i` of the 99 belongs to track number `i + 1` (the C sample
    /// hashes `FrameOffset[1..99]` as track numbers 1..99), so a disc that
    /// starts at track 2 puts its first offset in slot 1 and leaves slot 0
    /// zeroed - never the first offset in slot 0 (R3-001). The expected id is
    /// hashed here straight from the MusicBrainz layout, independently of
    /// `disc_id`'s loop.
    #[test]
    fn disc_id_places_a_non_one_first_track_by_track_number() {
        use sha1::{Digest, Sha1};

        let toc = CdToc {
            first_track: 2,
            track_offsets: vec![15_363 + 150, 32_314 + 150],
            leadout: 9000,
        };

        // The layout by hand: 02 03, the lead-out, then 99 slots where track 2
        // lands in slot 1 and track 3 in slot 2 - slot 0 stays 0.
        let mut layout = String::from("0203");
        layout.push_str(&format!("{:08X}", toc.leadout));
        layout.push_str(&format!("{:08X}", 0u32));
        layout.push_str(&format!("{:08X}", toc.track_offsets[0]));
        layout.push_str(&format!("{:08X}", toc.track_offsets[1]));
        for _ in 4..100 {
            layout.push_str("00000000");
        }
        let digest: [u8; 20] = Sha1::digest(layout.as_bytes()).into();
        let mut expected = brainz_engine().encode(digest);
        expected.push('-');

        assert_eq!(disc_id(&toc).expect("two tracks"), expected);
        // And the first offset never leaks into slot 0: the same offsets on a
        // disc that starts at 1 with a leading zero are a different disc.
        let shifted = CdToc {
            first_track: 1,
            track_offsets: vec![0, toc.track_offsets[0], toc.track_offsets[1]],
            leadout: toc.leadout,
        };
        assert_ne!(
            disc_id(&shifted).expect("three tracks"),
            disc_id(&toc).expect("two tracks")
        );
    }

    /// The wire shape captured live from
    /// `GET /ws/2/discid/49HHV7Eb8UKF3aQiNmu1GR8vKTY-?toc=...&inc=recordings+artist-credits&fmt=json`
    /// (2026-12-07), trimmed to the fields the parser reads. The discid
    /// response nests track titles inside `media[].tracks[].recording`, the
    /// artist inside `artist-credit[].name`.
    #[test]
    fn parse_reads_the_captured_discid_wire_shape() {
        let releases = parse_discid_response(FIXTURE_DISCID_BODY, "49HHV7Eb8UKF3aQiNmu1GR8vKTY-").expect("parse");
        assert_eq!(releases.len(), 1);
        let release = &releases[0];
        assert_eq!(release.artist, "Ettella Diamant");
        assert_eq!(release.title, "Ettella Diamant");
        assert_eq!(release.date.as_deref(), Some("2004"));
        assert_eq!(release.tracks.len(), 6);
        assert_eq!(release.tracks[0].title, "Rysperdal Gstp");
        assert_eq!(release.tracks[0].length_ms, Some(202840));
        assert!(release.has_front_cover, "cover-art-archive.front was true");
    }

    /// A medium that does not carry this disc id is skipped; a release with
    /// no matching medium contributes no track list.
    #[test]
    fn a_release_without_the_matching_disc_is_not_parsed_as_tracks() {
        let body = FIXTURE_DISCID_BODY.replace("49HHV7Eb8UKF3aQiNmu1GR8vKTY-", "nZzRqQcWCEpFpTv0tX0zGvtJU5L-");
        let releases = parse_discid_response(&body, "49HHV7Eb8UKF3aQiNmu1GR8vKTY-").expect("parse");
        assert_eq!(releases.len(), 1, "the release is still listed");
        assert!(releases[0].tracks.is_empty(), "but its tracks are not trusted");
    }

    /// Malformed JSON is an error, and a response with no releases is not.
    #[test]
    fn malformed_body_is_an_error_and_empty_is_empty() {
        assert!(parse_discid_response("<html>nope", "x").is_err());
        let empty = parse_discid_response("{}", "x").expect("empty is a valid answer");
        assert!(empty.is_empty());
    }

    // ---- reading the TOC from `cd-paranoia -Q` ----

    /// A **published** `cdparanoia -Q` capture, used as the format fixture:
    /// <https://github.com/brasslock/rubyripper/issues/455> (the GitHub mirror
    /// of `code.google.com/p/rubyripper/issues/detail?id=455`), where the
    /// reporter pasted the output for the disc that troubled Rubyripper —
    /// 30 audio tracks, `TOTAL 331066`.
    ///
    /// Caveat, stated on purpose: this development host has no CD reader, so
    /// the fixture is published evidence and **not** a field capture, and
    /// `read_toc` itself is unvalidated against hardware. What is pinned here
    /// is the parser and the error paths.
    const FIXTURE_Q_PUBLISHED_CAPTURE: &str = r#"cdparanoia III release 10.2 (September 11, 2008)



Table of contents (audio tracks only):
track        length               begin        copy pre ch
===========================================================
  1.     7208 [01:36.08]        0 [00:00.00]    no   no  2
  2.     5764 [01:16.64]     7208 [01:36.08]    no   no  2
  3.    31295 [06:57.20]    12972 [02:52.72]    no   no  2
  4.    14204 [03:09.29]    44267 [09:50.17]    no   no  2
  5.    15272 [03:23.47]    58471 [12:59.46]    no   no  2
  6.    14482 [03:13.07]    73743 [16:23.18]    no   no  2
  7.     9689 [02:09.14]    88225 [19:36.25]    no   no  2
  8.      611 [00:08.11]    97914 [21:45.39]    no   no  2
  9.    24572 [05:27.47]    98525 [21:53.50]    no   no  2
 10.    13260 [02:56.60]   123097 [27:21.22]    no   no  2
 11.     2637 [00:35.12]   136357 [30:18.07]    no   no  2
 12.    13723 [03:02.73]   138994 [30:53.19]    no   no  2
 13.    18195 [04:02.45]   152717 [33:56.17]    no   no  2
 14.      501 [00:06.51]   170912 [37:58.62]    no   no  2
 15.    13595 [03:01.20]   171413 [38:05.38]    no   no  2
 16.    12587 [02:47.62]   185008 [41:06.58]    no   no  2
 17.    10583 [02:21.08]   197595 [43:54.45]    no   no  2
 18.      586 [00:07.61]   208178 [46:15.53]    no   no  2
 19.    12031 [02:40.31]   208764 [46:23.39]    no   no  2
 20.      957 [00:12.57]   220795 [49:03.70]    no   no  2
 21.    15955 [03:32.55]   221752 [49:16.52]    no   no  2
 22.     7070 [01:34.20]   237707 [52:49.32]    no   no  2
 23.    12510 [02:46.60]   244777 [54:23.52]    no   no  2
 24.      667 [00:08.67]   257287 [57:10.37]    no   no  2
 25.    21201 [04:42.51]   257954 [57:19.29]    no   no  2
 26.     2297 [00:30.47]   279155 [62:02.05]    no   no  2
 27.    13120 [02:54.70]   281452 [62:32.52]    no   no  2
 28.    12568 [02:47.43]   294572 [65:27.47]    no   no  2
 29.    13272 [02:56.72]   307140 [68:15.15]    no   no  2
 30.    10654 [02:22.04]   320412 [71:12.12]    no   no  2
TOTAL  331066 [73:34.16]    (audio only)
"#;

    /// A **published** capture from a modern libcdio build
    /// (<https://github.com/whipper-team/whipper/issues/698>): a CD-Extra
    /// whose cdrdao TOC claims track 17 is 16797 sectors long while
    /// libcdio-paranoia reports 15543, cut at the end of the audio session.
    /// That truncation is exactly the lead-out MusicBrainz wants: cdrdao's
    /// data track starts at 302772 and `302772 - 11400 = 291372`, the audio
    /// session's end.
    const FIXTURE_Q_MULTISESSION: &str = r#"cdparanoia III release 10.2 libcdio 2.3.0 x86_64-pc-linux-gnu
(C) 2001 Monty <monty@xiph.org> and Xiphophorus
(C) 2004, 2005, 2008 Rocky Bernstein <rocky@gnu.org>
(C) 2014 Robert Kausch <robert.kausch@freac.org>

Report bugs to bug-libcdio@gnu.org


Table of contents (audio tracks only):
track        length               begin        copy pre ch
===========================================================
  1.    16500 [03:40.00]        0 [00:00.00]    no   no  2
  2.    12156 [02:42.06]    16500 [03:40.00]    no   no  2
  3.    14614 [03:14.64]    28656 [06:22.06]    no   no  2
  4.    17999 [03:59.74]    43270 [09:36.70]    no   no  2
  5.    25762 [05:43.37]    61269 [13:36.69]    no   no  2
  6.    20468 [04:32.68]    87031 [19:20.31]    no   no  2
  7.     7390 [01:38.40]   107499 [23:53.24]    no   no  2
  8.    21223 [04:42.73]   114889 [25:31.64]    no   no  2
  9.    21520 [04:46.70]   136112 [30:14.62]    no   no  2
 10.    18827 [04:11.02]   157632 [35:01.57]    no   no  2
 11.    15715 [03:29.40]   176459 [39:12.59]    no   no  2
 12.    16415 [03:38.65]   192174 [42:42.24]    no   no  2
 13.    16015 [03:33.40]   208589 [46:21.14]    no   no  2
 14.    16313 [03:37.38]   224604 [49:54.54]    no   no  2
 15.    18115 [04:01.40]   240917 [53:32.17]    no   no  2
 16.    16797 [03:43.72]   259032 [57:33.57]    no   no  2
 17.    15543 [03:27.18]   275829 [61:17.54]    no   no  2
TOTAL  291372 [64:44.72]    (audio only)
"#;

    /// The exact output this host's `cd-paranoia -Q` prints with no reader
    /// present (observed with `cdparanoia III release 10.2 libcdio 2.1.0`,
    /// exit status 1): every diagnostic goes to stderr, which is why
    /// `read_toc` parses the combined streams.
    const FIXTURE_Q_NO_DISC: &str = r#"cdparanoia III release 10.2 libcdio 2.1.0
(C) 2001 Monty <monty@xiph.org> and Xiphophorus
(C) 2004, 2005, 2008 Rocky Bernstein <rocky@gnu.org>
(C) 2014 Robert Kausch <robert.kausch@freac.org>

Report bugs to bug-libcdio@gnu.org


Unable find or access a CD-ROM drive with an audio CD in it.

You might try specifying the drive, especially if it has mixed-mode (and non-audio) format tracks
"#;

    /// The published capture parses into the disc id's terms: the table's
    /// `begin` is LBA (track 1 at 0), so the +150 lead-in is applied here, and
    /// the lead-out is the last track's begin plus its length.
    #[test]
    fn parse_reads_the_published_q_capture() {
        let toc = parse_q_output(FIXTURE_Q_PUBLISHED_CAPTURE).expect("parse");
        assert_eq!(toc.first_track, 1);
        assert_eq!(toc.track_offsets.len(), 30);
        assert_eq!(toc.last_track(), Some(30));
        assert_eq!(&toc.track_offsets[..3], &[150, 7358, 13122]);
        assert_eq!(toc.track_offsets.last().copied(), Some(320562));
        assert_eq!(toc.leadout, 331216, "331066 + 150 lead-in");
    }

    /// The CD-Extra capture: 17 audio tracks and the audio session's end as
    /// the lead-out (the same value the disc id algorithm derives from the
    /// data session's start).
    #[test]
    fn parse_uses_the_audio_session_end_of_a_multisession_disc() {
        let toc = parse_q_output(FIXTURE_Q_MULTISESSION).expect("parse");
        assert_eq!(toc.track_offsets.len(), 17);
        assert_eq!(toc.last_track(), Some(17));
        assert_eq!(toc.track_offsets.last().copied(), Some(275979));
        assert_eq!(toc.leadout, 291522, "data track at 302772 minus 11400, +150");
    }

    /// No disc is a different failure from no binary, and the message says
    /// which one it is.
    #[test]
    fn the_no_disc_message_names_the_drive_and_not_the_binary() {
        let error = parse_q_output(FIXTURE_Q_NO_DISC).expect_err("no disc is an error");
        assert!(error.contains("audio CD"), "{error}");
        assert!(error.contains("Unable find or access a CD-ROM drive"), "{error}");
        assert!(!error.contains("install"), "{error}");
        assert_ne!(error.as_str(), CD_PARANOIA_MISSING);
    }

    /// The missing binary names itself and the package that provides it.
    #[test]
    fn the_missing_ripper_message_names_the_binary_and_the_package() {
        assert!(CD_PARANOIA_MISSING.contains("cd-paranoia"));
        assert!(CD_PARANOIA_MISSING.contains("libcdio-paranoia"));
        assert!(CD_PARANOIA_MISSING.contains("install"));
    }

    /// A header with no track rows (and a `TOTAL 0`) is not a TOC.
    #[test]
    fn output_without_a_track_row_is_an_error() {
        let output = "cdparanoia III release 10.2\n\n\
Table of contents (audio tracks only):\n\
track        length               begin        copy pre ch\n\
===========================================================\n\
TOTAL       0 [00:00.00]    (audio only)\n";
        let error = parse_q_output(output).expect_err("no tracks is an error");
        assert!(error.contains("no audio tracks"), "{error}");
    }

    /// Audio track numbers that skip (a data track in the middle) cannot be
    /// expressed by `CdToc`, whose offsets are contiguous from
    /// `first_track`; a disc id built from them would be somebody else's
    /// disc, so the parse refuses instead of guessing.
    #[test]
    fn a_gap_in_the_audio_track_numbers_is_refused() {
        let output = "Table of contents (audio tracks only):\n\
track        length               begin        copy pre ch\n\
===========================================================\n  1.     7208 [01:36.08]        0 [00:00.00]    no   no  2\n\
  2.     5764 [01:16.64]     7208 [01:36.08]    no   no  2\n\
  4.    14204 [03:09.29]    44267 [09:50.17]    no   no  2\n\
TOTAL   27176 [06:02.01]    (audio only)\n";
        let error = parse_q_output(output).expect_err("a gap is an error");
        assert!(error.contains("contiguous"), "{error}");
    }

    /// The `copy` and `pre` columns carry `OK`/`yes` on some discs; the row
    /// grammar (track, length, begin, then the two bracketed times) must not
    /// depend on their spelling.
    #[test]
    fn the_copy_and_preemphasis_columns_do_not_break_a_row() {
        assert_eq!(
            parse_toc_row("  2.    16500 [03:40.00]     7208 [01:36.08]    OK yes  2"),
            Some((2, 16500, 7208))
        );
        assert_eq!(parse_toc_row("TOTAL  331066 [73:34.16]    (audio only)"), None);
    }

    /// The binary is found by name in a PATH-style directory list, under
    /// either spelling, and never spawned to prove it exists.
    #[test]
    fn the_binary_is_found_under_either_spelling() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("g-music-cdrip-{stamp}"));
        std::fs::create_dir_all(&root).expect("temp dir");

        let dashed = root.join("cd-paranoia");
        std::fs::write(&dashed, b"").expect("fake binary");
        assert_eq!(binary_in(std::iter::once(root.clone())), Some(dashed));

        std::fs::remove_file(root.join("cd-paranoia")).expect("cleanup");
        let plain = root.join("cdparanoia");
        std::fs::write(&plain, b"").expect("fake binary");
        assert_eq!(binary_in(std::iter::once(root.clone())), Some(plain));

        assert_eq!(binary_in(std::iter::once(root.join("empty"))), None);
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    // ---- ripping and encoding one track (T4) ----

    /// `cd-paranoia [options] <span> [outfile]`: with no device the span is the
    /// first positional argument and the outfile the second, so the tool
    /// autodetects the drive. Source and usage line cited on `cd_paranoia_args`.
    #[test]
    fn cd_paranoia_args_without_a_device_are_span_then_outfile() {
        assert_eq!(
            cd_paranoia_args(None, 3, std::path::Path::new("/tmp/rip/03.wav")),
            vec!["3".to_owned(), "/tmp/rip/03.wav".to_owned()]
        );
    }

    /// `-d <dev>` names the drive and comes before the positionals.
    #[test]
    fn cd_paranoia_args_name_the_device_first() {
        assert_eq!(
            cd_paranoia_args(Some("/dev/sr0"), 7, std::path::Path::new("/tmp/rip/07.wav")),
            vec![
                "-d".to_owned(),
                "/dev/sr0".to_owned(),
                "7".to_owned(),
                "/tmp/rip/07.wav".to_owned(),
            ]
        );
    }

    /// A blank device means "let the tool search", exactly like `read_toc`.
    #[test]
    fn cd_paranoia_args_ignore_a_blank_device() {
        let args = cd_paranoia_args(Some("   "), 1, std::path::Path::new("/tmp/rip/01.wav"));
        assert_eq!(args, vec!["1".to_owned(), "/tmp/rip/01.wav".to_owned()]);
    }

    /// The template is `organize.rs`'s: artist folder, album folder, then
    /// `NN - title.ext` with the track number zero-padded.
    #[test]
    fn track_filename_uses_the_organize_layout() {
        assert_eq!(
            track_filename("Radiohead", "OK Computer", 3, "Airbag", "flac"),
            std::path::PathBuf::from("Radiohead")
                .join("OK Computer")
                .join("03 - Airbag.flac")
        );
    }

    /// Two digits stay two digits; a two-digit track is not clipped.
    #[test]
    fn track_filename_pads_the_track_number() {
        assert!(track_filename("A", "B", 9, "T", "mp3").ends_with("09 - T.mp3"));
        assert!(track_filename("A", "B", 12, "T", "mp3").ends_with("12 - T.mp3"));
    }

    /// Every segment is sanitized the way `organize.rs` sanitizes: no path
    /// separators, no leftover edge dots or separators.
    #[test]
    fn track_filename_sanitizes_every_segment() {
        let path = track_filename("AC/DC", "Back:In*Black?", 2, "Hells \"Bells\"", "flac");
        assert_eq!(
            path,
            std::path::PathBuf::from("AC_DC")
                .join("Back_In_Black")
                .join("02 - Hells _Bells.flac")
        );
    }

    /// A missing tag never produces an empty segment or a leading separator:
    /// the same placeholders `organize.rs` writes, and a title fallback.
    #[test]
    fn track_filename_never_produces_an_empty_segment() {
        let path = track_filename("", "  ", 5, "", "wav");
        assert_eq!(
            path,
            std::path::PathBuf::from("Unknown Artist")
                .join("Unknown Album")
                .join("05 - Track 05.wav")
        );
        assert!(!path.to_string_lossy().starts_with('/'));
    }

    /// A title cannot walk out of the chosen folder: a segment is never `..`,
    /// and nothing the tags say can add a path component.
    #[test]
    fn track_filename_cannot_escape_the_destination() {
        let path = track_filename("..", "../..", 1, "../../../etc/passwd", "flac");
        assert!(
            path.components()
                .all(|component| component != std::path::Component::ParentDir),
            "{path:?}"
        );
        assert_eq!(path.components().count(), 3, "{path:?}");
    }

    /// Each format answers its extension and the ffmpeg encoder that makes it.
    #[test]
    fn rip_format_maps_to_an_extension_and_an_encoder() {
        assert_eq!(RipFormat::Flac.extension(), "flac");
        assert_eq!(RipFormat::Flac.encoder(), "flac");
        assert_eq!(RipFormat::Mp3.extension(), "mp3");
        assert_eq!(RipFormat::Mp3.encoder(), "libmp3lame");
        assert_eq!(RipFormat::Wav.extension(), "wav");
        assert_eq!(RipFormat::Wav.encoder(), "pcm_s16le");
    }

    /// The encode asks for machine-readable progress on stdout and names the
    /// chosen encoder; `-nostdin` keeps ffmpeg off the terminal.
    #[test]
    fn ffmpeg_args_request_progress_and_the_chosen_encoder() {
        let args = ffmpeg_args(
            std::path::Path::new("/tmp/rip/track.wav"),
            std::path::Path::new("/music/A/B/01 - T.mp3"),
            RipFormat::Mp3,
        );
        for expected in [
            "-nostdin",
            "-loglevel",
            "error",
            "-progress",
            "pipe:1",
            "-stats_period",
            "0.5",
            "-i",
            "/tmp/rip/track.wav",
            "-c:a",
            "libmp3lame",
            "-f",
            "mp3",
            "/music/A/B/01 - T.mp3",
        ] {
            assert!(args.iter().any(|arg| arg == expected), "missing {expected} in {args:?}");
        }
        assert_eq!(args.last().map(String::as_str), Some("/music/A/B/01 - T.mp3"));
    }

    /// Real `-progress pipe:1` lines captured on the development host (ffmpeg
    /// 8.1.3): the key is `out_time_us`, and it carries microseconds.
    #[test]
    fn parse_ffmpeg_progress_reads_out_time_us() {
        assert_eq!(parse_ffmpeg_progress("out_time_us=2000000"), Some(2_000_000));
        assert_eq!(parse_ffmpeg_progress("out_time_us=300000\n"), Some(300_000));
    }

    /// Every other line of the block answers nothing: ffmpeg prints `N/A`
    /// before the first frame, `progress=continue|end` are markers, and
    /// `out_time_ms` is not the key this reads.
    #[test]
    fn parse_ffmpeg_progress_ignores_everything_else() {
        for line in [
            "progress=continue",
            "progress=end",
            "out_time_us=N/A",
            "out_time_ms=2000000",
            "out_time=00:00:02.000000",
            "bitrate= 611.8kbits/s",
            "speed=83.6x",
            "",
        ] {
            assert_eq!(parse_ffmpeg_progress(line), None, "{line:?}");
        }
    }

    /// A failing tool's last words are the cause; the banner and everything
    /// before it are noise, and silence says so. `cd-paranoia` redraws its
    /// progress bar with `\r`, which ends a line just as `\n` does.
    #[test]
    fn tail_lines_keeps_the_last_words() {
        let text = "banner\n\n[FLAC] start\nerror: write failed\nno space left on device\n";
        assert_eq!(tail_lines(text, 1), "no space left on device");
        assert_eq!(
            tail_lines(text, 2),
            "error: write failed | no space left on device"
        );
        assert_eq!(tail_lines("", 4), "no output");
        assert_eq!(tail_lines("only\n", 4), "only");
        assert_eq!(tail_lines("\r\r   \r", 3), "no output");
        assert_eq!(tail_lines("progress 001\rprogress 002\rdone\r", 1), "done");
    }

    /// The rip's intermediate WAV never outlives the rip, whatever the encode
    /// answered: the guard removes it when it drops.
    #[test]
    fn the_intermediate_wav_is_removed_when_the_rip_ends() {
        let path = {
            let wav = TempWav::new();
            std::fs::write(wav.path(), b"RIFF").expect("write");
            assert!(wav.path().is_file(), "the extraction wrote here");
            wav.path().to_path_buf()
        };
        assert!(!path.exists(), "the temporary WAV is gone: {path:?}");
    }

    /// A scratch directory in the system temp directory (never inside the
    /// worktree), unique per run, removed by the test that made it.
    fn fresh_temp_dir(tag: &str) -> std::path::PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("g-music-cdrip-{tag}-{stamp}"));
        std::fs::create_dir_all(&root).expect("temp dir");
        root
    }

    /// The encode half on its own: `tests/fixtures/sine.mp3` stands in for the
    /// extracted WAV (ffmpeg sniffs its input, so what is exercised here is the
    /// encoder, the progress report and the folder creation — never a drive).
    ///
    /// Ignored because it spawns ffmpeg, and because the extraction half needs
    /// a CD reader this development host does not have.
    #[test]
    #[ignore = "spawns ffmpeg; the extraction half needs a CD reader"]
    fn encode_writes_the_chosen_format_and_reports_progress() {
        let root = fresh_temp_dir("encode");
        let source =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sine.mp3");
        let plan = RipPlan {
            number: 1,
            destination: root.join("Radiohead").join("OK Computer").join("01 - Airbag.flac"),
            format: RipFormat::Flac,
        };
        let mut report = Vec::new();
        encode_wav(&source, &plan, None, |microseconds| report.push(microseconds))
            .expect("encode");

        let bytes = std::fs::read(&plan.destination).expect("the encoded file exists");
        assert!(bytes.starts_with(b"fLaC"), "FLAC stream marker");
        assert!(!report.is_empty(), "ffmpeg reported progress");
        assert!(report.iter().any(|&us| us > 0), "{report:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A failed encode is an error that names ffmpeg, and the intermediate WAV
    /// is still gone afterwards (S3: a failed rip leaves nothing behind).
    ///
    /// Ignored because it spawns ffmpeg.
    #[test]
    #[ignore = "spawns ffmpeg"]
    fn a_failed_encode_names_ffmpeg_and_the_wav_does_not_survive() {
        let root = fresh_temp_dir("failed-encode");
        let wav = TempWav::new();
        std::fs::write(wav.path(), b"this is not audio at all").expect("write");
        let intermediate = wav.path().to_path_buf();
        let plan = RipPlan {
            number: 2,
            destination: root.join("Artist").join("Album").join("02 - Track.flac"),
            format: RipFormat::Flac,
        };
        // A finished track already lives at the destination: a failed encode
        // must leave it byte-identical and leave no `.part` behind (R3-001).
        std::fs::create_dir_all(plan.destination.parent().expect("album folder"))
            .expect("create album folder");
        let sentinel = b"the previous rip, byte for byte";
        std::fs::write(&plan.destination, sentinel).expect("write sentinel");
        let error = encode_wav(wav.path(), &plan, None, |_| {}).expect_err("garbage is not audio");
        drop(wav);

        assert!(error.contains("ffmpeg"), "{error}");
        assert!(!intermediate.exists(), "the intermediate WAV is gone");
        let kept = std::fs::read(&plan.destination).expect("the destination survived");
        assert_eq!(kept, sentinel, "and no half track replaced it");
        let part = {
            let mut name = plan.destination.as_os_str().to_os_string();
            name.push(".part");
            plan.destination.with_file_name(name)
        };
        assert!(!part.exists(), "and no .part is left behind");
        std::fs::remove_dir_all(&root).ok();
    }

    // ---- closing the track: tags and artwork (T5) ----

    /// Copy of a committed fixture under `dir` — the fixtures are never
    /// touched, and every test starts from a clean file.
    fn fixture_copy(dir: &Path, fixture: &str, name: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(fixture),
            &path,
        )
        .expect("fixture copy");
        path
    }

    /// The tag the module writes into and reads back.
    fn primary_tag(path: &Path) -> lofty::tag::Tag {
        let file = lofty::read_from_path(path).expect("reading tags");
        file.primary_tag()
            .or_else(|| file.first_tag())
            .cloned()
            .expect("a tag")
    }

    /// Every item of that tag as `key=value`, so a test can assert that a
    /// write kept what another tool had put there.
    fn tag_items(path: &Path) -> Vec<String> {
        primary_tag(path)
            .items()
            .map(|item| format!("{:?}={:?}", item.key(), item.value()))
            .collect()
    }

    /// JPEG payload: the magic bytes and the round trip are what matter here.
    fn jpeg() -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
        bytes.extend_from_slice(b"g-music cover payload");
        bytes
    }

    fn png() -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend_from_slice(b"g-music cover payload");
        bytes
    }

    /// A real WebP header: a shape the Cover Art Archive can answer and no tag
    /// can carry, so it must be refused instead of stored under a false MIME.
    fn webp() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&[0x1A, 0, 0, 0]);
        bytes.extend_from_slice(b"WEBPVP8 ");
        bytes.extend_from_slice(b"g-music cover payload");
        bytes
    }

    /// A minimal `pcm_s16le` WAV — the shape the encode produces — with its
    /// RIFF size field telling the truth: lofty appends the tag after the
    /// declared stream, so a lying size would hide it from the next read.
    fn pcm_wav() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&36u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&[128u8, 129, 130, 131, 132, 133, 134, 135]);
        let size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    /// Payload of a `data:` URI, decoded back to its bytes.
    fn data_uri_bytes(uri: &str) -> Vec<u8> {
        use base64::Engine;
        let (_, payload) = uri.split_once(',').expect("a data URI has a payload");
        base64::engine::general_purpose::STANDARD
            .decode(payload)
            .expect("base64 payload")
    }

    /// The five fields the rip knows, written into the encoded file and read
    /// back from it — the honest half of "the track carries its tags".
    #[test]
    fn tag_track_writes_the_fields_and_they_read_back() {
        let dir = fresh_temp_dir("tag-fields");
        for fixture in ["sine.mp3", "sine.flac"] {
            let path = fixture_copy(&dir, fixture, fixture);
            let before = tag_items(&path);
            tag_track(
                &path,
                "Ai Higuchi",
                "Attack on Titan",
                "Punchline",
                3,
                Some(12),
                Some("2023-05-06"),
            )
            .unwrap_or_else(|error| panic!("{fixture}: {error}"));

            let tag = primary_tag(&path);
            assert_eq!(tag.title().as_deref(), Some("Punchline"), "{fixture}");
            assert_eq!(tag.artist().as_deref(), Some("Ai Higuchi"), "{fixture}");
            assert_eq!(tag.album().as_deref(), Some("Attack on Titan"), "{fixture}");
            assert_eq!(tag.track(), Some(3), "{fixture}");
            assert_eq!(tag.track_total(), Some(12), "{fixture}");
            assert_eq!(tag.year(), Some(2023), "{fixture}");
            let after = tag_items(&path);
            for item in before {
                assert!(after.contains(&item), "{fixture}: the write dropped {item}");
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The track number is written as the `n/total` pair only when a total was
    /// given; the year is written only when the date carries one.
    #[test]
    fn tag_track_omits_the_total_and_the_year_it_was_not_given() {
        let dir = fresh_temp_dir("tag-omitted");
        let path = fixture_copy(&dir, "sine.flac", "loose.flac");
        tag_track(&path, "Artist", "Album", "Title", 7, None, None).expect("tags");

        let tag = primary_tag(&path);
        assert_eq!(tag.track(), Some(7));
        assert_eq!(tag.track_total(), None, "no total was given");
        assert_eq!(tag.year(), None, "no date was given");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A bare year and a full MusicBrainz date both become the tag's year.
    #[test]
    fn a_musicbrainz_date_becomes_its_year() {
        let dir = fresh_temp_dir("tag-year");
        for (name, date) in [("bare.flac", "2004"), ("full.flac", "2004-05-06")] {
            let path = fixture_copy(&dir, "sine.flac", name);
            tag_track(&path, "A", "B", "C", 1, None, Some(date)).expect("tags");
            assert_eq!(primary_tag(&path).year(), Some(2004), "{date}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A date with no year in it is refused before anything is written: a
    /// silent skip would report a tag the file never received.
    #[test]
    fn tag_track_refuses_a_date_that_carries_no_year() {
        let dir = fresh_temp_dir("tag-bad-year");
        let path = fixture_copy(&dir, "sine.mp3", "song.mp3");
        let original = std::fs::read(&path).expect("read");

        let error = tag_track(&path, "A", "B", "C", 1, None, Some("sometime in May"))
            .expect_err("no year in that date");
        assert!(error.contains("year"), "{error}");
        assert_eq!(
            std::fs::read(&path).expect("read"),
            original,
            "a refused write leaves the file untouched"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A WAV is tagged and covered through the **ID3v2 chunk** WAV files carry
    /// (lofty 0.22 writes it, and reads both the frames and the APIC back —
    /// pinned here). The RIFF INFO chunk could not carry the year or a
    /// picture, so the fixed fields never go there.
    #[test]
    fn a_wav_is_tagged_and_covered_through_its_id3v2_chunk() {
        use lofty::tag::TagType;
        let dir = fresh_temp_dir("tag-wav");
        let path = dir.join("song.wav");
        std::fs::write(&path, pcm_wav()).expect("wav");

        tag_track(&path, "Artist", "Album", "Title", 2, Some(9), Some("2004")).expect("tags");
        let tag = primary_tag(&path);
        assert_eq!(tag.tag_type(), TagType::Id3v2, "WAV's primary tag is ID3v2");
        assert_eq!(tag.title().as_deref(), Some("Title"));
        assert_eq!(tag.track(), Some(2));
        assert_eq!(tag.track_total(), Some(9));
        assert_eq!(tag.year(), Some(2004));

        embed_cover_track(&path, &jpeg(), "image/jpeg").expect("the cover lands in the same chunk");
        let picture = primary_tag(&path).pictures().first().cloned().expect("picture");
        assert_eq!(picture.data(), jpeg().as_slice());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The cover is written as the **front** cover with the type its bytes
    /// have, and reading the file back proves it landed.
    #[test]
    fn embed_cover_track_writes_a_front_cover_that_reads_back() {
        use lofty::picture::{MimeType, PictureType};
        let dir = fresh_temp_dir("cover-write");
        for (fixture, mime, bytes, expected) in [
            ("sine.mp3", "image/jpeg", jpeg(), MimeType::Jpeg),
            // A caller may spell the type the short way: the bytes decide.
            ("sine.flac", "image/jpg", jpeg(), MimeType::Jpeg),
            ("sine.flac", "image/png", png(), MimeType::Png),
        ] {
            let path = fixture_copy(&dir, fixture, &format!("cover-{expected:?}-{fixture}"));
            embed_cover_track(&path, &bytes, mime)
                .unwrap_or_else(|error| panic!("{mime}: {error}"));

            let picture = primary_tag(&path).pictures().first().cloned().expect("picture");
            assert_eq!(picture.pic_type(), PictureType::CoverFront, "{mime}");
            assert_eq!(picture.mime_type(), Some(&expected), "{mime}");
            assert_eq!(picture.data(), bytes.as_slice(), "{mime}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Re-running the embed leaves one front cover, not one per run: the flow
    /// can retry a track without stacking artwork.
    #[test]
    fn a_second_cover_write_replaces_the_first_instead_of_stacking() {
        let dir = fresh_temp_dir("cover-twice");
        let path = fixture_copy(&dir, "sine.flac", "twice.flac");
        embed_cover_track(&path, &jpeg(), "image/jpeg").expect("first cover");
        embed_cover_track(&path, &png(), "image/png").expect("second cover");

        let tag = primary_tag(&path);
        assert_eq!(tag.pictures().len(), 1, "exactly one front cover");
        assert_eq!(tag.pictures()[0].data(), png().as_slice());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Bytes that are not a PNG, JPEG or GIF are refused instead of being
    /// stored under a MIME the file does not have, and the file is untouched.
    #[test]
    fn embed_cover_track_refuses_bytes_that_are_not_an_image() {
        let dir = fresh_temp_dir("cover-not-image");
        let path = fixture_copy(&dir, "sine.mp3", "not-image.mp3");
        let original = std::fs::read(&path).expect("read");

        for payload in [webp(), b"just some text".to_vec(), Vec::new()] {
            let error = embed_cover_track(&path, &payload, "image/webp")
                .expect_err("that is not a cover a tag can carry");
            assert!(!error.is_empty(), "the refusal names its cause");
            assert_eq!(
                std::fs::read(&path).expect("read"),
                original,
                "a refused cover leaves the file untouched"
            );
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A MIME that disagrees with the bytes is a lie the tag would carry, so
    /// it is refused before anything is written.
    #[test]
    fn embed_cover_track_refuses_a_mime_the_bytes_do_not_have() {
        let dir = fresh_temp_dir("cover-mime");
        let path = fixture_copy(&dir, "sine.flac", "mime.flac");
        let original = std::fs::read(&path).expect("read");

        let error = embed_cover_track(&path, &png(), "image/jpeg").expect_err("PNG is not JPEG");
        assert!(error.contains("jpeg"), "{error}");
        assert_eq!(std::fs::read(&path).expect("read"), original);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The type comes from the magic bytes, so a WebP (which the archive does
    /// serve) can never be stored as one of the three a tag may carry.
    #[test]
    fn the_image_type_is_sniffed_from_the_bytes() {
        use lofty::picture::MimeType;
        assert_eq!(sniff_mime(&jpeg()), Some(MimeType::Jpeg));
        assert_eq!(sniff_mime(&png()), Some(MimeType::Png));
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(b"g-music cover payload");
        assert_eq!(sniff_mime(&gif), Some(MimeType::Gif));
        assert_eq!(sniff_mime(&webp()), None);
        assert_eq!(sniff_mime(b""), None);
    }

    // ---- the cover (Cover Art Archive, cached under the app dir) ----

    /// The release these tests cache under: the id the discid fixture carries.
    const RELEASE_ID: &str = "d3dc4be9-9749-4959-99e5-133d0cb467fe";

    /// A cover already fetched for this release is answered from the cache:
    /// no request, and the data URI carries the bytes and their real type.
    #[tokio::test]
    async fn fetch_cover_answers_the_cached_image_without_the_network() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(
            cached_cover(dir.path(), RELEASE_ID).is_none(),
            "nothing cached yet"
        );
        std::fs::write(cover_cache_path(dir.path(), RELEASE_ID), jpeg()).expect("cached image");

        let uri = fetch_cover(RELEASE_ID, dir.path())
            .await
            .expect("the cache answers")
            .expect("a cover");
        assert!(uri.starts_with("data:image/jpeg;base64,"), "{uri}");
        assert_eq!(data_uri_bytes(&uri), jpeg());
    }

    /// An id that is not a MusicBrainz release id is refused **before** it
    /// becomes a URL path or a file name.
    #[tokio::test]
    async fn fetch_cover_refuses_an_id_that_is_not_a_release_id() {
        let dir = tempfile::tempdir().expect("temp dir");
        for id in ["", "../etc/passwd", "d3dc4be9 9749", "has/slash"] {
            let error = fetch_cover(id, dir.path())
                .await
                .expect_err("that is not a release id");
            assert!(error.contains("release id"), "{id:?}: {error}");
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).expect("listing").count(),
            0,
            "nothing was written for a refused id"
        );
    }

    // ---- the orchestrated rip (T6): the pure decisions ----

    /// The official example disc as the panel sends it back: six tracks of the
    /// release fixture, a folder and a format.
    fn example_request() -> RipRequest {
        RipRequest {
            toc: official_audio_cd(),
            device: None,
            release_id: RELEASE_ID.to_owned(),
            artist: "Radiohead".to_owned(),
            album: "OK Computer".to_owned(),
            date: Some("1997".to_owned()),
            format: RipFormat::Flac,
            destination: "/music".to_owned(),
            tracks: (1..=6)
                .map(|number| RipPick {
                    number,
                    title: format!("Track {number}"),
                })
                .collect(),
        }
    }

    /// The length of a track is the gap to the next one, in microseconds: the
    /// official example's first track is 15213 sectors, i.e. exactly the
    /// 202840 ms the discid fixture carries.
    #[test]
    fn a_toc_track_length_is_its_gap_to_the_next_track() {
        let toc = official_audio_cd();
        assert_eq!(track_duration_us(&toc, 1), Some(202_840_000));
        assert_eq!(
            track_duration_us(&toc, 2),
            Some((32_314 - 15_363) * 1_000_000 / 75)
        );
    }

    /// The last track is measured against the lead-out, not against a next
    /// offset it does not have (199640 ms in the fixture).
    #[test]
    fn the_last_track_ends_at_the_leadout() {
        assert_eq!(track_duration_us(&official_audio_cd(), 6), Some(199_640_000));
    }

    /// A track the TOC does not list has no estimate — the panel then paints
    /// an indeterminate bar instead of an invented share.
    #[test]
    fn a_track_the_toc_does_not_have_has_no_length() {
        let toc = official_audio_cd();
        assert_eq!(track_duration_us(&toc, 0), None);
        assert_eq!(track_duration_us(&toc, 7), None);
    }

    /// The fraction is the encoder's own report over the TOC's estimate.
    #[test]
    fn the_fraction_is_the_encoded_share_of_the_track() {
        assert_eq!(track_fraction(0, Some(200_000)), Some(0.0));
        assert_eq!(track_fraction(100_000, Some(200_000)), Some(0.5));
        assert_eq!(track_fraction(200_000, Some(200_000)), Some(1.0));
    }

    /// `out_time_us` can pass the estimate by a frame or two: the bar never
    /// runs past its own track.
    #[test]
    fn the_fraction_never_runs_past_its_track() {
        assert_eq!(track_fraction(250_000, Some(200_000)), Some(1.0));
    }

    /// No estimate (a track the TOC does not carry, or a zero length) means no
    /// fraction at all, never a division by zero painted as "done".
    #[test]
    fn a_track_without_an_estimate_has_no_fraction() {
        assert_eq!(track_fraction(1_000, None), None);
        assert_eq!(track_fraction(1_000, Some(0)), None);
    }

    /// One plan entry per ticked track, in disc order however the panel sent
    /// them.
    #[test]
    fn the_plan_is_one_entry_per_picked_track_in_disc_order() {
        let mut request = example_request();
        request.tracks = vec![
            RipPick {
                number: 3,
                title: "Genius".to_owned(),
            },
            RipPick {
                number: 1,
                title: "Rysperdal Gstp".to_owned(),
            },
        ];
        let plans = plan_request(&request).expect("a valid request");
        assert_eq!(
            plans.iter().map(|plan| plan.number).collect::<Vec<_>>(),
            vec![1, 3]
        );
        assert!(plans.iter().all(|plan| plan.format == RipFormat::Flac));
    }

    /// The files land where "Organize files" would have put them.
    #[test]
    fn the_plan_names_the_files_with_the_organize_layout() {
        let plans = plan_request(&example_request()).expect("a valid request");
        assert_eq!(plans.len(), 6);
        assert_eq!(
            plans[0].destination,
            PathBuf::from("/music/Radiohead/OK Computer/01 - Track 1.flac")
        );
    }

    /// Nothing ticked is not a rip: the backend refuses instead of answering
    /// "0 tracks ripped" as if it had worked.
    #[test]
    fn an_empty_selection_is_refused() {
        let mut request = example_request();
        request.tracks.clear();
        let error = plan_request(&request).expect_err("nothing to rip");
        assert!(error.contains("no track was selected"), "{error}");
    }

    /// A number the disc does not have would extract the wrong sectors.
    #[test]
    fn a_track_off_this_disc_is_refused() {
        let mut request = example_request();
        request.tracks = vec![RipPick {
            number: 7,
            title: "Ghost".to_owned(),
        }];
        let error = plan_request(&request).expect_err("track 7 is not on the disc");
        assert!(error.contains("not on this disc"), "{error}");
    }

    /// One track, one file: a duplicate would rip the same sectors twice into
    /// the same path.
    #[test]
    fn the_same_track_twice_is_refused() {
        let mut request = example_request();
        let pick = RipPick {
            number: 2,
            title: "Nicotine".to_owned(),
        };
        request.tracks = vec![pick.clone(), pick];
        let error = plan_request(&request).expect_err("the same track twice");
        assert!(error.contains("selected twice"), "{error}");
    }

    /// No folder is nothing to write into.
    #[test]
    fn a_blank_destination_is_refused() {
        for destination in ["", "   "] {
            let mut request = example_request();
            request.destination = destination.to_owned();
            let error = plan_request(&request).expect_err("no destination");
            assert!(error.contains("destination"), "{destination:?}: {error}");
        }
    }

    /// The release id becomes a URL path and a cache file name, so it is
    /// refused here as well as in `fetch_cover`.
    #[test]
    fn a_release_id_that_is_not_one_is_refused() {
        let mut request = example_request();
        request.release_id = "../etc".to_owned();
        let error = plan_request(&request).expect_err("not a release id");
        assert!(error.contains("release id"), "{error}");
    }

    /// A TOC without tracks is not a disc: refused before the drive is
    /// touched, instead of a last track the arithmetic invented (R3-002).
    #[test]
    fn a_toc_without_tracks_is_refused() {
        let mut request = example_request();
        request.toc = CdToc {
            first_track: 1,
            track_offsets: Vec::new(),
            leadout: 150,
        };
        request.tracks = vec![RipPick {
            number: 1,
            title: "Ghost".to_owned(),
        }];
        let error = plan_request(&request).expect_err("no tracks in the TOC");
        assert!(error.contains("lists no track"), "{error}");
    }

    /// A TOC with more than the 99 slots a disc id hashes is refused in the
    /// plan as well, right at the 100 boundary (follow-up R3-001).
    #[test]
    fn a_toc_with_more_than_ninety_nine_tracks_is_refused() {
        let mut request = example_request();
        request.toc = CdToc {
            first_track: 1,
            track_offsets: vec![150; 100],
            leadout: 15_000,
        };
        request.tracks = vec![RipPick {
            number: 1,
            title: "Ghost".to_owned(),
        }];
        let error = plan_request(&request).expect_err("100 tracks is not a disc");
        assert!(error.contains("more than the 99"), "{error}");
    }

    /// The release's date is refused in the plan, before a byte is read from
    /// the drive - not after the rip, when the tag step would fail (R1-001).
    #[test]
    fn a_release_date_without_a_year_is_refused_in_the_plan() {
        let mut request = example_request();
        request.date = Some("sometime in May".to_owned());
        let error = plan_request(&request).expect_err("that date has no year");
        assert!(error.contains("year"), "{error}");
        // A date that does carry a year still plans.
        request.date = Some("2004-05-06".to_owned());
        assert!(plan_request(&request).is_ok());
    }

    /// The cancel decision itself: asked between tracks and on every progress
    /// line of the encoder.
    #[test]
    fn a_cancel_flag_is_the_decision_that_stops_the_rip() {
        let flag = AtomicBool::new(false);
        assert_eq!(stop_requested(Some(&flag)), Ok(()));
        assert_eq!(stop_requested(None), Ok(()), "no flag, nothing to stop");
        flag.store(true, Ordering::SeqCst);
        assert_eq!(stop_requested(Some(&flag)), Err(RIP_CANCELLED.to_owned()));
    }

    /// One rip at a time: a second claim is refused with its own reason, never
    /// a second pair of child processes on the same drive.
    #[test]
    fn one_rip_at_a_time_is_refused_with_its_own_reason() {
        let state = RipState::new();
        assert!(!state.is_running(), "fresh state has no rip");
        let flag = state.begin().expect("the drive is free");
        assert!(state.is_running());
        assert!(!flag.load(Ordering::SeqCst), "a fresh rip is not cancelled");
        assert_eq!(state.begin().map(|_| ()), Err(RIP_BUSY.to_owned()));
        state.finish();
        assert!(!state.is_running());
        assert!(state.begin().is_ok(), "the drive is free again");
    }

    /// Cancelling reaches the running rip; with nothing running it answers
    /// false instead of pretending.
    #[test]
    fn cancelling_reaches_the_running_rip_and_nothing_else() {
        let state = RipState::new();
        assert!(!state.cancel(), "no rip to cancel");
        let flag = state.begin().expect("the drive is free");
        assert!(state.cancel());
        assert!(flag.load(Ordering::SeqCst), "the running rip sees it");
    }

    /// A cancel belongs to the rip it stopped: the next one starts uncancelled,
    /// and releasing twice is harmless.
    #[test]
    fn a_cancel_does_not_carry_into_the_next_rip() {
        let state = RipState::new();
        let first = state.begin().expect("free");
        assert!(state.cancel());
        assert!(first.load(Ordering::SeqCst));
        state.finish();
        state.finish();
        let second = state.begin().expect("free again");
        assert!(!second.load(Ordering::SeqCst), "the next rip starts clean");
        assert_eq!(stop_requested(Some(&second)), Ok(()));
    }

    /// The cover travels to the panel as a `data:` URI (it has to paint it) and
    /// comes back to the tag as bytes plus their type.
    #[test]
    fn a_data_uri_round_trips_to_the_bytes_and_the_mime() {
        let uri = cover_data_uri(&jpeg()).expect("a jpeg is a cover");
        let (bytes, mime) = data_uri_parts(&uri).expect("the module's own URI parses");
        assert_eq!(bytes, jpeg());
        assert_eq!(mime, "image/jpeg");
        assert_eq!(data_uri_parts("image/jpeg;base64,AAAA"), None);
        assert_eq!(data_uri_parts("data:image/jpeg,not base64"), None);
        assert_eq!(data_uri_parts("data:image/jpeg;base64,!!!"), None);
    }
}

