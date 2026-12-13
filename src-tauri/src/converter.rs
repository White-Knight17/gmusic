//! File converters (MusicBee's "File Converters").
//!
//! Transcodes **copies** with ffmpeg into a folder the user picks: the source
//! files are only read, never replaced, and nothing is written next to them
//! unless that folder is the chosen destination.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Formats we can write. Everything ffmpeg can decode can be the input.
pub const FORMATS: &[(&str, &str)] = &[
    ("mp3", "mp3"),
    ("ogg", "vorbis"),
    ("opus", "libopus"),
    ("flac", "flac"),
    ("m4a", "aac"),
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Converted {
    pub input: String,
    pub output: Option<String>,
    pub error: Option<String>,
}

pub fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn encoder_for(format: &str) -> Option<&'static str> {
    FORMATS
        .iter()
        .find(|(name, _)| *name == format.trim().to_lowercase())
        .map(|(_, encoder)| *encoder)
}

/// `song (2).mp3` when `song.mp3` already exists, so nothing is overwritten.
pub fn unique_output(destination: &Path, stem: &str, extension: &str) -> PathBuf {
    let mut candidate = destination.join(format!("{stem}.{extension}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = destination.join(format!("{stem} ({n}).{extension}"));
        n += 1;
        if n > 999 {
            break;
        }
    }
    candidate
}

/// Convert each path into `destination`, one file at a time.
pub fn convert(
    paths: &[String],
    format: &str,
    destination: &Path,
    bitrate_kbps: Option<u32>,
) -> Result<Vec<Converted>, String> {
    let encoder = encoder_for(format).ok_or_else(|| format!("unsupported format: {format}"))?;
    if !ffmpeg_available() {
        return Err("ffmpeg is not available on this system".into());
    }
    std::fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    let mut results = Vec::new();
    for path in paths {
        let source = Path::new(path);
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("track")
            .to_owned();
        let output = unique_output(destination, &stem, &format.to_lowercase());
        let mut command = Command::new("ffmpeg");
        command
            .arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-y")
            .arg("-i")
            .arg(source);
        if let Some(kbps) = bitrate_kbps.filter(|_| format != "flac") {
            command.arg("-b:a").arg(format!("{kbps}k"));
        }
        command.arg("-c:a").arg(encoder).arg(&output);
        match command.status() {
            Ok(status) if status.success() => results.push(Converted {
                input: path.clone(),
                output: Some(output.to_string_lossy().into_owned()),
                error: None,
            }),
            Ok(status) => results.push(Converted {
                input: path.clone(),
                output: None,
                error: Some(format!("ffmpeg exited with {status}")),
            }),
            Err(e) => results.push(Converted {
                input: path.clone(),
                output: None,
                error: Some(e.to_string()),
            }),
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_supported_formats() {
        assert_eq!(encoder_for("MP3"), Some("mp3"));
        assert_eq!(encoder_for(" flac "), Some("flac"));
        assert_eq!(encoder_for("wma"), None);
    }

    #[test]
    fn never_overwrites_an_existing_output() {
        let dir = tempfile::tempdir().unwrap();
        let first = unique_output(dir.path(), "song", "mp3");
        assert!(first.ends_with("song.mp3"));
        std::fs::write(&first, b"x").unwrap();

        let second = unique_output(dir.path(), "song", "mp3");
        assert!(second.ends_with("song (2).mp3"));
        std::fs::write(&second, b"x").unwrap();
        assert!(unique_output(dir.path(), "song", "mp3").ends_with("song (3).mp3"));
    }

    #[test]
    fn rejects_unknown_formats_without_touching_the_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("out");
        assert!(convert(&["/tmp/x.wav".into()], "wma", &missing, None).is_err());
        assert!(!missing.exists());
    }

    /// Real conversion: only runs when ffmpeg exists (the CI runner may not
    /// have it); the source file must survive untouched.
    #[test]
    fn converts_a_copy_and_keeps_the_source() {
        if !ffmpeg_available() {
            eprintln!("ffmpeg not available: skipping the real conversion test");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("tone.wav");
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("sine=frequency=440:duration=1")
            .arg(&source)
            .status();
        if !status.map(|s| s.success()).unwrap_or(false) {
            eprintln!("could not synthesise the source: skipping");
            return;
        }
        let original = std::fs::read(&source).unwrap();
        let out = dir.path().join("converted");
        let results = convert(
            &[source.to_string_lossy().into_owned()],
            "mp3",
            &out,
            Some(128),
        )
        .unwrap();
        assert_eq!(results.len(), 1);
        assert!(results[0].error.is_none(), "{:?}", results[0]);
        let produced = Path::new(results[0].output.as_ref().unwrap());
        assert!(produced.exists());
        assert!(std::fs::metadata(produced).unwrap().len() > 0);
        assert_eq!(std::fs::read(&source).unwrap(), original, "source untouched");
    }
}
