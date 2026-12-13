//! Update notice from the project's **public** release API.
//!
//! One anonymous `GET` against the GitHub REST API of the project's public
//! repository: no token, no account, no cookie (decision recorded in
//! `odd/tasks/app-update-check.md`, S1). `GET /repos/{owner}/{repo}/releases/latest`
//! answers unauthenticated, and this app stores no validator to send back, so
//! every check is a plain GET — one small JSON per check is the whole cost.
//!
//! Everything here is silent by contract (S2): a check that fails in any way
//! returns `None`, and the caller has nothing to show and nothing to report.

use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

/// Public `releases/latest` of the project on GitHub.
pub const RELEASE_API: &str =
    "https://api.github.com/repos/White-Knight17/gmusic/releases/latest";

/// The project's public repository. [`is_release_url`] accepts only its own
/// release-download paths, plus the GitHub asset hosts those downloads
/// redirect to: a release must name its manifest and archive there, and
/// nothing else (`artifact_gate`).
pub const RELEASE_ORIGIN: &str = "https://github.com/White-Knight17/gmusic/";

/// The path under [`RELEASE_ORIGIN`] whose files may be fetched: a release
/// asset lives at `<repo>/releases/download/<tag>/<file>`. A tag page, the
/// API host or any other path on the repo is not a download source.
pub const RELEASE_DOWNLOADS: &str = "releases/download/";

/// GitHub hands the asset bytes over from short-lived, signed CDN hosts that
/// a `releases/download` URL redirects to (the older `objects…` host and the
/// newer `release-assets…` one). They are the only other hosts a release
/// download may end on, and a URL there still passes the version, name and
/// signature checks of [`artifact_gate`].
pub const RELEASE_ASSET_HOSTS: &[&str] = &[
    "https://objects.githubusercontent.com/",
    "https://release-assets.githubusercontent.com/",
];

const USER_AGENT: &str = "G-Music/1.0 (local music player)";

/// Short on purpose: the check happens while the window opens, so a slow or
/// hanging host must cost nothing.
const TIMEOUT: Duration = Duration::from_secs(4);

/// One downloadable file of a release (the UI only needs the names).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A release newer than the running build.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LatestRelease {
    /// Display version: the tag without its leading `v` (`v3.2.1` → `3.2.1`).
    pub version: String,
    /// The release's own page (`html_url`). Part of the wire shape and never
    /// opened: the app announces a release from its own embedded notes, so it
    /// sends nobody to the page (`odd/tasks/no-forgejo-visits.md`).
    pub url: String,
    pub published_at: Option<String>,
    pub assets: Vec<ReleaseAsset>,
}

/// `MAJOR.MINOR.PATCH` of a version or tag, ignoring a leading `v` and any
/// `-pre.release` / `+build` suffix: only the numeric triple is compared.
///
/// Anything that is not exactly three dot-separated numbers is rejected, so a
/// tag this module does not understand can never trigger a notice.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    // Pre-release and build metadata never take part in the comparison.
    let core = trimmed.split(['-', '+']).next().unwrap_or_default();
    let mut parts = core.split('.');
    let mut triple = [0u64; 3];
    for slot in &mut triple {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    // A fourth number (`3.2.1.4`) is not a version this module compares.
    if parts.next().is_some() {
        return None;
    }
    Some((triple[0], triple[1], triple[2]))
}

/// Strictly greater, in the numeric triple. Unparseable input is never newer.
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

/// The fields of the API body this module reads: GitHub's release API
/// (`GET /repos/{owner}/{repo}/releases/latest`), which carries `tag_name`,
/// `html_url`, `published_at` and `assets[]` with `name`,
/// `browser_download_url` and `size` under exactly those names — the field
/// mapping below is unchanged from the previous host for that reason. One
/// GitHub-only fact arrives free: `/latest` never answers with a draft or a
/// prerelease, so no extra filter is needed here.
#[derive(Debug, Deserialize)]
struct ReleaseBody {
    tag_name: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<AssetBody>,
}

#[derive(Debug, Deserialize)]
struct AssetBody {
    name: Option<String>,
    browser_download_url: Option<String>,
    #[serde(default)]
    size: u64,
}

/// Map the API body to a release. Missing `tag_name`/`html_url` or invalid JSON
/// means there is nothing usable to show.
pub fn parse_release(body: &str) -> Option<LatestRelease> {
    let parsed: ReleaseBody = serde_json::from_str(body).ok()?;
    let tag = parsed.tag_name?.trim().to_owned();
    let url = parsed.html_url?.trim().to_owned();
    if tag.is_empty() || url.is_empty() {
        return None;
    }
    // The tag is what the notice shows; the `v` is convention, not version.
    let version = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(&tag)
        .to_owned();
    let assets = parsed
        .assets
        .into_iter()
        .filter_map(|asset| {
            let name = asset.name?.trim().to_owned();
            let url = asset.browser_download_url?.trim().to_owned();
            if name.is_empty() || !url.starts_with("https://") {
                return None;
            }
            Some(ReleaseAsset {
                name,
                url,
                size: asset.size,
            })
        })
        .collect();
    Some(LatestRelease {
        version,
        url,
        published_at: parsed.published_at.filter(|date| !date.trim().is_empty()),
        assets,
    })
}

/// Only the project's own release files may be fetched from: the URL comes
/// from the network, so it is never trusted to name a different site. GitHub
/// release assets live under the exact `releases/download/` path of this repo,
/// and the download redirects to one of [`RELEASE_ASSET_HOSTS`]; the prefix
/// checks are `https://`-only and host-exact, so `github.com.evil.example` or
/// `objects.githubusercontent.com.evil.example` never match, and neither does
/// any other path on the repo or any other repo. This gate guards what the
/// updater *downloads* (manifest and archive); nothing in the app opens a
/// release page in a browser.
pub fn is_release_url(url: &str) -> bool {
    match url.strip_prefix(RELEASE_ORIGIN) {
        Some(path) => path.starts_with(RELEASE_DOWNLOADS),
        None => RELEASE_ASSET_HOSTS.iter().any(|host| url.starts_with(host)),
    }
}

/// `check` with the endpoint as a parameter, so the transport paths are pinned
/// by a local listener instead of the network.
pub fn check_endpoint(endpoint: &str, current: &str) -> Option<LatestRelease> {
    let client = reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
        .ok()?;
    // One GET, no header of our own beyond the user agent: this endpoint needs
    // no authentication and must never receive any.
    let response = client.get(endpoint).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let release = parse_release(&response.text().ok()?)?;
    // The latest release can be an old tag (a hotfix branch, a re-publish):
    // only a strictly greater triple is worth a notice.
    if !is_newer(current, &release.version) {
        return None;
    }
    Some(release)
}

/// The release that is newer than `current`, or `None` — including the case
/// where the latest release is the one already running.
pub fn check(current: &str) -> Option<LatestRelease> {
    check_endpoint(RELEASE_API, current)
}

// ---- installing the update (S1-S3 of `odd/tasks/auto-update.md`) ----

/// The project's minisign **public** key, verbatim from `tauri signer generate`
/// (base64 of the two-line comment+key blob, generated for the public GitHub
/// debut). The release workflow signs with the private half through
/// `TAURI_SIGNING_PRIVATE_KEY`; an empty value here closes the install path
/// completely (S3).
pub const UPDATER_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM1MzJCMkRGNjUwMTg0RjAKUldUd2hBRmwzN0l5eFY5SDExZHk1K3JPV3NBWThtRmxYdnNpdHp5TnQyek91dUdISFJwbnowWUIK";

/// The updater manifest the release workflow publishes next to the artefacts.
pub const MANIFEST_ASSET: &str = "latest.json";

/// Progress and completion events the status bar listens to.
pub const PROGRESS_EVENT: &str = "update-progress";
pub const INSTALLED_EVENT: &str = "update-installed";

/// Payload of [`PROGRESS_EVENT`].
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdateProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// How this copy of the app was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallKind {
    AppImage,
    Apt,
    Dnf,
    Unknown,
}

/// What the status bar may offer for a newer release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateAction {
    pub kind: InstallKind,
    pub command: Option<String>,
    pub can_install: bool,
}

/// Whether a binary of this name is on `PATH`. No process is spawned: the
/// app never runs `dnf`, `apt` or a privilege prompt (S2).
fn has_command(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(name).is_file())
}

/// The package name both databases know this app by (`g-music.spec` makes the
/// RPM, `debian/control` the deb).
const PACKAGE_NAME: &str = "g-music";

/// `$APPIMAGE` counts only when it names something: a shell can export it
/// empty, and that is not an AppImage.
fn appimage_path_is_set(appimage: Option<&str>) -> bool {
    appimage.is_some_and(|path| !path.trim().is_empty())
}

/// What this machine reports about the running copy, observed once and then
/// decided purely (so the decision is testable without touching the system).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstallFacts {
    /// `$APPIMAGE` names the running file.
    pub appimage: bool,
    /// The RPM database owns `g-music` (`rpm -q g-music` succeeds).
    pub rpm_owns: bool,
    /// The dpkg database owns `g-music` (`dpkg -s g-music` succeeds).
    pub dpkg_owns: bool,
    /// `dnf` is on `PATH`.
    pub has_dnf: bool,
    /// `apt` is on `PATH`.
    pub has_apt: bool,
}

/// Which installation the update has to go through.
///
/// The **owner** decides, not the binaries on `PATH` (R4-002): a Debian box
/// can carry `dnf` for cross-building, and answering an apt-installed copy with
/// `sudo dnf upgrade g-music` names a command that cannot update it. So the
/// package database that claims `g-music` wins; only when no database answers
/// is a single manager on `PATH` suggestive, and two of them contradict each
/// other, so the update path stays unknown instead of guessing wrong.
pub fn detect_install_kind(facts: InstallFacts) -> InstallKind {
    // An AppImage is not installed at all: the file the user launched is the
    // installation, and `$APPIMAGE` is where it lives.
    if facts.appimage {
        return InstallKind::AppImage;
    }
    // The database that owns the package owns the update too.
    if facts.rpm_owns {
        return InstallKind::Dnf;
    }
    if facts.dpkg_owns {
        return InstallKind::Apt;
    }
    // Nothing answers (`cargo install`, an unpacked tarball, another package
    // name): one manager on `PATH` is the only hint left, and two contradict
    // each other, so neither is chosen.
    match (facts.has_dnf, facts.has_apt) {
        (true, false) => InstallKind::Dnf,
        (false, true) => InstallKind::Apt,
        _ => InstallKind::Unknown,
    }
}

/// S2: the exact line the user runs, naming the release's own package file.
/// The app never runs it and never asks for root — the command carries its own
/// `sudo`, in the user's terminal. There is no dnf or apt repository (the
/// release assets on the project's GitHub releases are all there is), so a bare
/// `dnf upgrade g-music` has no repo to find the new version in: the line
/// works only against the downloaded file, from the folder the user saved it
/// in. Without a release version there is no file to name, and no command.
pub fn upgrade_command(kind: InstallKind, version: Option<&str>) -> Option<String> {
    let version = version.map(str::trim).filter(|v| !v.is_empty())?;
    match kind {
        InstallKind::Dnf => Some(format!("sudo dnf upgrade ./G-Music-{version}-1.x86_64.rpm")),
        InstallKind::Apt => Some(format!("sudo apt install ./G-Music_{version}_amd64.deb")),
        InstallKind::AppImage | InstallKind::Unknown => None,
    }
}

pub fn update_action(facts: InstallFacts, pubkey: &str, version: Option<&str>) -> UpdateAction {
    let kind = detect_install_kind(facts);
    action_for_kind(kind, pubkey, version)
}

/// The pure half of [`update_action`]: the action for a kind already decided,
/// so the probed kind can be reused without re-probing the machine.
fn action_for_kind(kind: InstallKind, pubkey: &str, version: Option<&str>) -> UpdateAction {
    UpdateAction {
        kind,
        command: upgrade_command(kind, version),
        // S3, fail-closed: the plugin verifies the download against this key,
        // so without it there is no install path to reach.
        can_install: kind == InstallKind::AppImage && !pubkey.trim().is_empty(),
    }
}

/// Whether the database behind `program` owns `g-music`: `rpm -q g-music` /
/// `dpkg -s g-music`, a read-only query. No elevation, no install and no other
/// subcommand (S2), and both read a local database, so neither is a network or
/// privilege gesture.
fn package_database_owns(program: &str, query_flag: &str) -> bool {
    Command::new(program)
        .arg(query_flag)
        .arg(PACKAGE_NAME)
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Observe the machine once per process: the status bar asks on every render
/// pass and a probe spawns a process. Only the install **kind** is cached —
/// the command is formatted per release, because it names that release's own
/// package file.
fn probe_install_kind() -> InstallKind {
    let appimage = std::env::var("APPIMAGE").ok();
    let mut facts = InstallFacts {
        appimage: appimage_path_is_set(appimage.as_deref()),
        ..InstallFacts::default()
    };
    if !facts.appimage {
        facts.rpm_owns = package_database_owns("rpm", "-q");
        // The second database is only asked when the first does not claim it.
        facts.dpkg_owns = !facts.rpm_owns && package_database_owns("dpkg", "-s");
        // The `PATH` hint is only read when no database answered, so it is only
        // observed there: two more directory scans would buy nothing.
        if !facts.rpm_owns && !facts.dpkg_owns {
            facts.has_dnf = has_command("dnf");
            facts.has_apt = has_command("apt");
        }
    }
    detect_install_kind(facts)
}

/// The probed kind, kept for the life of the process: a package installed or
/// removed while the app runs is not worth two more probes.
static PROBED_KIND: OnceLock<InstallKind> = OnceLock::new();

/// The action for this machine, with the new release's version (the command
/// names that release's own package file, so it cannot be cached with the
/// kind).
pub fn current_update_action(version: Option<&str>) -> UpdateAction {
    let kind = *PROBED_KIND.get_or_init(probe_install_kind);
    action_for_kind(kind, UPDATER_PUBKEY, version)
}

/// The updater manifest address for a release, read from the GitHub
/// `/releases/latest` payload parsed by [`parse_release`]: GitHub, like the
/// previous host, publishes no stable "latest asset" URL, so the `latest.json`
/// the release workflow uploads is located through its own entry in `assets[]`
/// (`browser_download_url`) — nothing is guessed from the tag.
pub fn manifest_url(release: &LatestRelease) -> Option<String> {
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == MANIFEST_ASSET)?;
    let url = asset.url.trim().to_owned();
    // The address comes from the network, so it is never followed off the
    // project's own release downloads, and never over plain http.
    if !url.starts_with("https://") || !is_release_url(&url) {
        return None;
    }
    Some(url)
}

pub fn manifest_url_from_body(body: &str) -> Option<String> {
    manifest_url(&parse_release(body)?)
}

pub fn artifact_gate(
    expected: &str,
    announced: &str,
    download_url: &str,
    signature: &str,
) -> Result<(), String> {
    let expected_version = parse_version(expected)
        .ok_or_else(|| format!("the release tag is not a version: {expected}"))?;
    let announced_version = parse_version(announced)
        .ok_or_else(|| format!("the update manifest announces no version: {announced}"))?;
    // The manifest is fetched over TLS but is not itself signed; only the
    // archive is. A manifest that pairs a newer number with an older, validly
    // signed archive would otherwise install a downgrade.
    if expected_version != announced_version {
        return Err(format!(
            "the update manifest announces {announced}, but the release is {expected}"
        ));
    }
    if signature.trim().is_empty() {
        return Err(format!("the update for {expected} carries no signature"));
    }
    if !download_url.starts_with("https://") || !is_release_url(download_url) {
        return Err("the update is not hosted on the project's own releases".to_string());
    }
    let file = download_url.rsplit('/').next().unwrap_or_default();
    if !file.ends_with(".AppImage.tar.gz") {
        return Err(format!(
            "the update does not point at an AppImage archive: {file}"
        ));
    }
    // `G-Music_3.3.0_amd64.AppImage.tar.gz`: the archive has to be the release
    // it claims, not any other signed archive from the project.
    let (major, minor, patch) = expected_version;
    let version = format!("{major}.{minor}.{patch}");
    // Exact equality, not `contains`: the archive name the CLI publishes is
    // `G-Music_<version>_amd64.AppImage.tar.gz`, and a substring test would let
    // `G-Music_13.3.0_…` pass as `3.3.0` (the verifier's finding). The name is
    // also the only thing tying this URL to the version the release announces.
    let wanted = format!("G-Music_{version}_amd64.AppImage.tar.gz");
    if file != wanted {
        return Err(format!(
            "the update archive {file} is not {wanted}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const CURRENT: &str = "3.2.1";

    fn release_body(tag: &str) -> String {
        format!(
            r#"{{"id":45,"tag_name":"{tag}",
                "html_url":"https://github.com/White-Knight17/gmusic/releases/tag/{tag}",
                "published_at":"2026-12-01T21:15:00Z",
                "assets":[
                  {{"name":"g-music-3.2.1-1.x86_64.rpm","browser_download_url":"https://github.com/White-Knight17/gmusic/releases/download/{tag}/g-music.rpm","size":8600000}}
                ]}}"#
        )
    }

    /// A one-shot HTTP server on a random loopback port. The thread returns the
    /// request it received, so a test can prove what was (not) sent.
    fn serve(response: Vec<u8>) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            // Read until the header block is complete, otherwise the client
            // sees a reset before it finishes sending.
            let mut request = Vec::new();
            let mut chunk = [0u8; 512];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&chunk[..read]),
                }
            }
            stream.write_all(&response).expect("write response");
            stream.flush().expect("flush");
            String::from_utf8_lossy(&request).into_owned()
        });
        (
            format!("http://{addr}/repos/White-Knight17/gmusic/releases/latest"),
            handle,
        )
    }

    fn http_response(status: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    // ---- version parsing ----

    #[test]
    fn parses_the_numeric_triple_and_nothing_else() {
        assert_eq!(parse_version("3.2.1"), Some((3, 2, 1)));
        assert_eq!(parse_version("v3.2.1"), Some((3, 2, 1)));
        assert_eq!(parse_version("3.2.1-beta.1"), Some((3, 2, 1)));
        assert_eq!(parse_version("3.2.1+build"), Some((3, 2, 1)));
        assert_eq!(parse_version("0.0.0"), Some((0, 0, 0)));
        assert_eq!(parse_version("3.2"), None);
        assert_eq!(parse_version("3.2.1.4"), None);
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("abc"), None);
        assert_eq!(parse_version("v"), None);
        assert_eq!(parse_version("3.2.x"), None);
        assert_eq!(parse_version("-3.2.1"), None);
    }

    #[test]
    fn is_newer_only_for_a_strictly_greater_triple() {
        assert!(!is_newer("3.2.1", "3.2.1"));
        assert!(!is_newer("3.2.1", "3.2.0"));
        assert!(!is_newer("3.2.1", "3.1.9"));
        assert!(!is_newer("3.2.1", "2.99.99"));
        assert!(is_newer("3.2.1", "3.2.2"));
        assert!(is_newer("3.2.1", "3.3.0"));
        assert!(is_newer("3.2.1", "4.0.0"));
        assert!(is_newer("3.2.1", "v3.2.2"));
        assert!(is_newer("3.2.1", "3.2.2-beta.1"));
        assert!(!is_newer("3.2.1", "garbage"));
        assert!(!is_newer("garbage", "3.2.2"));
        assert!(!is_newer("3.2.1", ""));
    }

    // ---- response mapping ----

    #[test]
    fn maps_tag_url_date_and_assets() {
        let release = parse_release(&release_body("v3.2.1")).expect("release");
        assert_eq!(release.version, "3.2.1");
        assert_eq!(
            release.url,
            "https://github.com/White-Knight17/gmusic/releases/tag/v3.2.1"
        );
        assert_eq!(
            release.published_at.as_deref(),
            Some("2026-12-01T21:15:00Z")
        );
        assert_eq!(
            release.assets,
            vec![ReleaseAsset {
                name: "g-music-3.2.1-1.x86_64.rpm".into(),
                url: "https://github.com/White-Knight17/gmusic/releases/download/v3.2.1/g-music.rpm".into(),
                size: 8_600_000,
            }]
        );
    }

    #[test]
    fn tolerates_a_missing_date_and_assets() {
        let body = r#"{"tag_name":"v3.3.0","html_url":"https://github.com/White-Knight17/gmusic/releases/tag/v3.3.0"}"#;
        let release = parse_release(body).expect("release");
        assert_eq!(release.version, "3.3.0");
        assert_eq!(release.published_at, None);
        assert!(release.assets.is_empty());
    }

    #[test]
    fn rejects_bodies_without_a_tag_or_a_page() {
        assert!(parse_release(r#"{"html_url":"https://github.com/White-Knight17/gmusic/releases/tag/v3.3.0"}"#).is_none());
        assert!(parse_release(r#"{"tag_name":"v3.3.0"}"#).is_none());
        assert!(parse_release(r#"{"tag_name":"v3.3.0","html_url":""}"#).is_none());
        assert!(parse_release("{not json").is_none());
        assert!(parse_release("[]").is_none());
        assert!(parse_release("").is_none());
    }

    // ---- URL gate ----

    #[test]
    fn only_accepts_the_project_release_downloads_and_asset_hosts() {
        // The project's own release assets, and the two GitHub hosts a
        // download may redirect to.
        assert!(is_release_url(
            "https://github.com/White-Knight17/gmusic/releases/download/v3.2.1/G-Music_3.2.1_amd64.AppImage.tar.gz"
        ));
        assert!(is_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/123456/abcdef?foo=bar"
        ));
        assert!(is_release_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/123456/abcdef"
        ));
        // Nothing wider: plain http, a look-alike host on either family,
        // another repo on GitHub, another path on this repo (a tag page is
        // not a download), and a non-GitHub host.
        assert!(!is_release_url(
            "http://github.com/White-Knight17/gmusic/releases/download/v3.2.1/latest.json"
        ));
        assert!(!is_release_url(
            "https://github.com/White-Knight17/gmusic/releases/tag/v3.2.1"
        ));
        assert!(!is_release_url(
            "https://github.com/other-owner/gmusic/releases/download/v3.2.1/latest.json"
        ));
        assert!(!is_release_url(
            "https://github.com.evil.example/White-Knight17/gmusic/releases/download/v3.2.1/latest.json"
        ));
        assert!(!is_release_url(
            "https://objects.githubusercontent.com.evil.example/x"
        ));
        assert!(!is_release_url("https://example.com/releases/download/v3.2.1/latest.json"));
        assert!(!is_release_url("file:///etc/passwd"));
        assert!(!is_release_url(""));
    }

    // ---- transport (a local listener, never the network) ----

    #[test]
    fn reports_a_newer_release_without_credentials() {
        let (endpoint, server) = serve(http_response("200 OK", &release_body("v9.9.9")));
        let release = check_endpoint(&endpoint, CURRENT).expect("newer release");
        assert_eq!(release.version, "9.9.9");

        let request = server.join().expect("server thread");
        let lower = request.to_lowercase();
        assert!(lower.starts_with("get /repos/"), "{request}");
        assert!(!lower.contains("authorization"), "{request}");
        assert!(!lower.contains("cookie"), "{request}");
    }

    #[test]
    fn reports_nothing_when_the_running_build_is_the_latest() {
        let (endpoint, server) = serve(http_response("200 OK", &release_body("v3.2.1")));
        assert!(check_endpoint(&endpoint, CURRENT).is_none());
        server.join().expect("server thread");
    }

    #[test]
    fn reports_nothing_when_the_tag_is_older() {
        let (endpoint, server) = serve(http_response("200 OK", &release_body("v3.1.0")));
        assert!(check_endpoint(&endpoint, CURRENT).is_none());
        server.join().expect("server thread");
    }

    #[test]
    fn reports_nothing_on_404() {
        let (endpoint, server) = serve(http_response("404 Not Found", "not found"));
        assert!(check_endpoint(&endpoint, CURRENT).is_none());
        server.join().expect("server thread");
    }

    #[test]
    fn reports_nothing_on_a_server_error() {
        let (endpoint, server) = serve(http_response("500 Internal Server Error", "boom"));
        assert!(check_endpoint(&endpoint, CURRENT).is_none());
        server.join().expect("server thread");
    }

    #[test]
    fn reports_nothing_on_malformed_json() {
        let (endpoint, server) = serve(http_response("200 OK", "<html>nope</html>"));
        assert!(check_endpoint(&endpoint, CURRENT).is_none());
        server.join().expect("server thread");
    }

    // ---- updater (installing: S1-S5 of `odd/tasks/auto-update.md`) ----

    /// A release payload as the GitHub API answers it, with the updater
    /// manifest and the archive the workflow publishes.
    const UPDATER_RELEASE: &str = r#"{
      "tag_name": "v3.3.0",
      "html_url": "https://github.com/White-Knight17/gmusic/releases/tag/v3.3.0",
      "assets": [
        {"name":"G-Music_3.3.0_amd64.AppImage","browser_download_url":"https://github.com/White-Knight17/gmusic/releases/download/v3.3.0/G-Music_3.3.0_amd64.AppImage","size":9500000},
        {"name":"G-Music_3.3.0_amd64.AppImage.tar.gz","browser_download_url":"https://github.com/White-Knight17/gmusic/releases/download/v3.3.0/G-Music_3.3.0_amd64.AppImage.tar.gz","size":8000000},
        {"name":"latest.json","browser_download_url":"https://github.com/White-Knight17/gmusic/releases/download/v3.3.0/latest.json","size":310}
      ]
    }"#;

    const MANIFEST_URL: &str =
        "https://github.com/White-Knight17/gmusic/releases/download/v3.3.0/latest.json";

    const ARCHIVE_URL: &str = "https://github.com/White-Knight17/gmusic/releases/download/v3.3.0/G-Music_3.3.0_amd64.AppImage.tar.gz";

    /// Shape of a Tauri `.sig` file: base64 of the minisign blob.
    const SIGNATURE: &str =
        "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIEdNdXNpYyBzaWduZXIK";

    #[test]
    fn updater_manifest_url_is_the_asset_the_release_publishes() {
        // GitHub publishes no stable "latest asset" URL either: the manifest
        // hangs off the tag, so its address comes from the release payload.
        assert_eq!(
            manifest_url_from_body(UPDATER_RELEASE).as_deref(),
            Some(MANIFEST_URL)
        );
        // A release without the manifest offers nothing to install, however
        // new it is: the notice stays, the install button does not appear.
        assert_eq!(manifest_url_from_body(&release_body("v3.3.0")), None);
        // The URL arrives from the network, so another origin (or plain http)
        // is refused instead of fetched.
        let foreign = UPDATER_RELEASE.replace(MANIFEST_URL, "https://evil.example/latest.json");
        assert_eq!(manifest_url_from_body(&foreign), None);
        let insecure = UPDATER_RELEASE.replace(
            MANIFEST_URL,
            "http://github.com/White-Knight17/gmusic/releases/download/v3.3.0/latest.json",
        );
        assert_eq!(manifest_url_from_body(&insecure), None);
        assert_eq!(manifest_url_from_body("{not json"), None);
        assert_eq!(manifest_url_from_body(""), None);
    }

    /// The five facts the decision reads, in struct order: `$APPIMAGE` set,
    /// the RPM database owns it, the dpkg database owns it, `dnf` on `PATH`,
    /// `apt` on `PATH`.
    fn facts(
        appimage: bool,
        rpm_owns: bool,
        dpkg_owns: bool,
        has_dnf: bool,
        has_apt: bool,
    ) -> InstallFacts {
        InstallFacts {
            appimage,
            rpm_owns,
            dpkg_owns,
            has_dnf,
            has_apt,
        }
    }

    /// R4-002 (native review): choosing by `PATH` told an apt-installed copy on
    /// a box that also has `dnf` to run `sudo dnf upgrade g-music`, which cannot
    /// update it. The database that owns the package decides.
    #[test]
    fn updater_install_kind_follows_the_database_that_owns_the_package() {
        // Both managers exist; only one database claims `g-music`.
        assert_eq!(
            detect_install_kind(facts(false, true, false, true, true)),
            InstallKind::Dnf
        );
        assert_eq!(
            detect_install_kind(facts(false, false, true, true, true)),
            InstallKind::Apt
        );
        // Nothing owns it and both managers exist: they disagree, so there is
        // no command to offer instead of a wrong one.
        assert_eq!(
            detect_install_kind(facts(false, false, false, true, true)),
            InstallKind::Unknown
        );
        // Nothing owns it and exactly one manager exists: the only hint left.
        assert_eq!(
            detect_install_kind(facts(false, false, false, true, false)),
            InstallKind::Dnf
        );
        assert_eq!(
            detect_install_kind(facts(false, false, false, false, true)),
            InstallKind::Apt
        );
        assert_eq!(
            detect_install_kind(facts(false, false, false, false, false)),
            InstallKind::Unknown
        );
    }

    #[test]
    fn updater_appimage_wins_over_every_database() {
        // `$APPIMAGE` is the installation type: the plugin replaces that file,
        // so no database and no manager takes part.
        assert_eq!(
            detect_install_kind(facts(true, false, false, false, false)),
            InstallKind::AppImage
        );
        assert_eq!(
            detect_install_kind(facts(true, true, true, true, true)),
            InstallKind::AppImage
        );
        // An empty or blank variable is not an AppImage.
        assert!(!appimage_path_is_set(None));
        assert!(!appimage_path_is_set(Some("")));
        assert!(!appimage_path_is_set(Some("  ")));
        assert!(appimage_path_is_set(Some(
            "/home/me/G-Music_3.3.0_amd64.AppImage"
        )));
    }

    #[test]
    fn updater_package_manager_commands_are_exact() {
        // S2: the exact string the user has to run, one per manager. There is
        // no dnf or apt repository (the release assets are all there is), so
        // the line names the release's own package file: a bare `dnf upgrade
        // g-music` has no repo to find the new version in.
        assert_eq!(
            upgrade_command(InstallKind::Dnf, Some("3.4.0")),
            Some("sudo dnf upgrade ./G-Music-3.4.0-1.x86_64.rpm".to_owned())
        );
        assert_eq!(
            upgrade_command(InstallKind::Apt, Some("3.4.0")),
            Some("sudo apt install ./G-Music_3.4.0_amd64.deb".to_owned())
        );
        // Without a release version there is no file to name: no command.
        assert_eq!(upgrade_command(InstallKind::Dnf, None), None);
        assert_eq!(upgrade_command(InstallKind::Apt, None), None);
        // An AppImage updates itself and an unknown install has no command.
        assert_eq!(upgrade_command(InstallKind::AppImage, Some("3.4.0")), None);
        assert_eq!(upgrade_command(InstallKind::Unknown, Some("3.4.0")), None);
    }

    #[test]
    fn updater_only_an_appimage_with_a_key_can_install() {
        let appimage = facts(true, false, false, false, false);
        let action = update_action(appimage, UPDATER_PUBKEY, Some("3.4.0"));
        assert_eq!(action.kind, InstallKind::AppImage);
        assert!(action.can_install, "an AppImage with a key installs itself");
        assert_eq!(action.command, None, "an AppImage has no package command");

        // S3, fail-closed: without a public key nothing can be verified, so
        // nothing is installed — the notice is all that is left.
        let keyless = update_action(appimage, "", Some("3.4.0"));
        assert!(!keyless.can_install, "an empty pubkey closes the install path");
        assert_eq!(keyless.kind, InstallKind::AppImage);
        assert!(!update_action(appimage, "   ", Some("3.4.0")).can_install);

        // A package install never installs itself: it gets the command (S2),
        // naming the release's own rpm.
        let rpm = update_action(facts(false, true, false, true, false), UPDATER_PUBKEY, Some("3.4.0"));
        assert!(!rpm.can_install);
        assert_eq!(
            rpm.command.as_deref(),
            Some("sudo dnf upgrade ./G-Music-3.4.0-1.x86_64.rpm")
        );
        // A Debian box that also carries `dnf`: the dpkg database owns it, so
        // the apt command is the one that can update this copy (R4-002), and
        // it names the release's own deb.
        let deb = update_action(facts(false, false, true, true, true), UPDATER_PUBKEY, Some("3.4.0"));
        assert!(!deb.can_install);
        assert_eq!(
            deb.command.as_deref(),
            Some("sudo apt install ./G-Music_3.4.0_amd64.deb")
        );
        // Unknown install type: no command and no install, only the notice.
        let unknown = update_action(facts(false, false, false, true, true), UPDATER_PUBKEY, Some("3.4.0"));
        assert!(!unknown.can_install);
        assert_eq!(unknown.command, None);
        assert_eq!(unknown.kind, InstallKind::Unknown);
    }

    #[test]
    fn updater_gate_accepts_the_release_artifact() {
        assert_eq!(
            artifact_gate("3.3.0", "3.3.0", ARCHIVE_URL, SIGNATURE),
            Ok(())
        );
    }

    /// Verificador independiente: `file.contains(&version)` dejaba pasar
    /// `G-Music_13.3.0_amd64.AppImage.tar.gz` como si fuera `3.3.0`. El nombre
    /// tiene que coincidir exacto con el que publica el CLI.
    #[test]
    fn updater_gate_rejects_an_archive_whose_name_only_contains_the_version() {
        let url = "https://github.com/White-Knight17/gmusic/releases/download/v3.3.0/G-Music_13.3.0_amd64.AppImage.tar.gz";
        let error = artifact_gate("v3.3.0", "3.3.0", url, "signature-bytes")
            .expect_err("13.3.0 is not 3.3.0");
        assert!(error.contains("G-Music_3.3.0_amd64.AppImage.tar.gz"), "{error}");
    }

    #[test]
    fn updater_gate_rejects_a_manifest_for_another_version() {
        // The manifest is the only unsigned part of the exchange: a version
        // that disagrees with the announced release is refused before the
        // download starts.
        let error = artifact_gate("3.3.0", "3.2.1", ARCHIVE_URL, SIGNATURE)
            .expect_err("a downgrade manifest must be refused");
        assert!(error.contains("3.3.0"), "{error}");
        assert!(error.contains("3.2.1"), "{error}");
        // Same version announced, archive of another release: the signature
        // would verify an older file and silence the mismatch.
        let older = ARCHIVE_URL.replace("3.3.0", "3.2.1");
        let error = artifact_gate("3.3.0", "3.3.0", &older, SIGNATURE)
            .expect_err("an archive of another version must be refused");
        assert!(error.contains("3.2.1"), "{error}");
    }

    #[test]
    fn updater_gate_rejects_a_missing_signature_or_a_foreign_archive() {
        let missing = artifact_gate("3.3.0", "3.3.0", ARCHIVE_URL, "  ").expect_err("no signature");
        assert!(missing.to_lowercase().contains("signature"), "{missing}");
        let foreign = ARCHIVE_URL.replace("github.com", "evil.example");
        let error = artifact_gate("3.3.0", "3.3.0", &foreign, SIGNATURE).expect_err("foreign host");
        assert!(error.contains("hosted"), "{error}");
        let insecure = ARCHIVE_URL.replace("https://", "http://");
        assert!(artifact_gate("3.3.0", "3.3.0", &insecure, SIGNATURE).is_err());
        // Not the updater archive (a bare AppImage, or another format).
        let bare = ARCHIVE_URL.replace(".tar.gz", "");
        assert!(artifact_gate("3.3.0", "3.3.0", &bare, SIGNATURE).is_err());
        // Unreadable versions never pass. A tag like `v3.3` is not a version.
        assert!(artifact_gate("v3.3", "v3.3", ARCHIVE_URL, SIGNATURE).is_err());
    }

    #[test]
    fn updater_public_key_is_the_one_the_config_ships() {
        // One key, two places: the plugin config (which is required to be
        // non-empty for the plugin to deserialize) and the constant the tests
        // and the fail-closed gate read. They must never drift.
        let config = include_str!("../tauri.conf.json");
        assert!(
            config.contains(&format!("\"{UPDATER_PUBKEY}\"")),
            "tauri.conf.json must carry the same pubkey"
        );
        assert!(
            config.contains("\"createUpdaterArtifacts\": true"),
            "the bundle must create updater artefacts"
        );
    }

    #[test]
    fn reports_nothing_when_the_host_is_down() {
        // Bind and drop: the port is free, so the connection is refused.
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            listener.local_addr().expect("local addr").port()
        };
        let endpoint = format!("http://127.0.0.1:{port}/repos/x/releases/latest");
        assert!(check_endpoint(&endpoint, CURRENT).is_none());
    }
}
