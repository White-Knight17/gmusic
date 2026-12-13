//! WebKitGTK renderer flags: what the user chose, what this machine is, and the
//! one place the two become environment variables.
//!
//! Three modes, all measured on the hardware that failed, never guessed:
//!
//! - **Fast** — WebKit's own defaults (accelerated DMABUF + compositing: both
//!   painting and compositing on the GPU).
//! - **Cpu** — paint with Skia on the CPU and keep GPU composition
//!   (`WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`). One variable, nothing else: the
//!   compositor still runs on the GPU, only the paint moves off it.
//! - **Safe** — DMABUF and accelerated compositing both off
//!   (`WEBKIT_DISABLE_DMABUF_RENDERER=1` + `WEBKIT_DISABLE_COMPOSITING_MODE=1`):
//!   slower, the escape hatch for a driver that misbehaves.
//!
//! **Why the middle mode exists.** With the **NVIDIA proprietary** driver on
//! Wayland, the accelerated path leaks one `anon_inode:sync_file` descriptor per
//! painted frame inside `WebKitWebProcess`; when a paint waits on those fences
//! for longer than ten seconds inside the driver, WebKit aborts the web process
//! (`crashAfter10Seconds`, stack through `SkiaGPUAtlas::uploadImages` and the
//! `libnvidia-glsi` mutex). The window survives and the view stays dead.
//!
//! Measured under normal use on that machine (webkit2gtk 2.54.2, driver
//! 580.196.07), counter `ls -l /proc/<WebKitWebProcess>/fd | grep -c sync_file`:
//!
//! - full GPU (no variables): ~150-490 fences/minute — `217 → 4160` in five
//!   minutes, and `0 → 2487` in two and a half minutes on a second run;
//! - `WEBKIT_DISABLE_DMABUF_ATLAS=1`: no effect (`1457 → 3378` in five minutes);
//! - `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`: **worse**, ~490-1000/minute. An
//!   earlier `157 → 157` reading looked flat but came from an **idle** run and
//!   does not survive use;
//! - `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` (GPU composition kept): `5` fences,
//!   flat over 18 samples in about two minutes, one transient `6`;
//! - **Safe** (both disable variables): `0`, flat — but visibly slower to use.
//!
//! So the fences come from GPU *painting*, not from the buffer transport to the
//! compositor: moving that transport to shared memory makes it worse, while
//! painting on the CPU and composing on the GPU holds flat. The descriptors are
//! created by the web process, never by our code.
//!
//! **Why not the software path there.** The older workaround (DMABUF and
//! compositing off) was applied on **every** Linux host "just in case". It is
//! not harmless: on AMD/Intel (Mesa) it removes the accelerated path and the
//! whole UI feels laggy — same CPU, much worse input latency. So the choice is
//! narrow: only NVIDIA *proprietary* **and** a Wayland session lands on `Cpu`,
//! everything else keeps full acceleration, and `Software` stays the escape
//! hatch when a GPU paints badly.
//!
//! Precedence, resolved once before WebKit exists:
//!   1. `GM_RENDERER` (`fast` / `cpu` / `safe`): support's override, no restart
//!      needed. Anything else falls through, so a typo cannot keep the app from
//!      launching.
//!   2. the stored preference (`config.json`, read before Tauri starts)
//!   3. `Automatic` = full acceleration, except the family above
//!
//! A changed preference is stored, not applied: the flags are read before the
//! window exists, so it takes effect at the next start (`Preferences →
//! Apariencia → Pintado` says so). `GM_RENDERER=safe` is the one-run escape.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

/// Tauri's app config directory, spelled the way `tauri.conf.json` names it.
/// `apply()` runs before Tauri exists, so the path is derived here; a test
/// keeps this constant equal to the bundle identifier.
const APP_DIR: &str = "io.github.whiteknight17.gmusic";

/// The vendor id of the family whose dma-buf path leaks fences (see the module
/// comment: `/sys/class/drm/cardN/device/vendor`).
const NVIDIA_VENDOR: &str = "0x10de";

/// What the user chose in Preferences → Apariencia → Pintado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RendererPreference {
    /// Full acceleration on every driver family, except the one whose GPU
    /// painting leaks fences (there Skia paints on the CPU).
    #[default]
    Automatic,
    /// Keep the accelerated path, stated explicitly — even on that family.
    Gpu,
    /// Disable DMABUF and compositing: slower, the escape hatch for a driver
    /// that misbehaves.
    Software,
}

impl<'de> Deserialize<'de> for RendererPreference {
    /// A hand-edited or future value must not cost the whole `config.json` —
    /// the server credentials live in the same file — so anything unknown,
    /// missing or `null` means `Automatic`.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = Option::<String>::deserialize(deserializer)?;
        let value = raw.as_deref().map(|text| text.trim().to_ascii_lowercase());
        Ok(match value.as_deref() {
            Some("gpu") => RendererPreference::Gpu,
            Some("software") => RendererPreference::Software,
            _ => RendererPreference::Automatic,
        })
    }
}

/// What the renderer does, as a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RendererMode {
    /// Keep the accelerated path.
    Fast,
    /// Paint with Skia on the CPU and compose on the GPU (the proprietary NVIDIA
    /// fence leak, see the module comment).
    Cpu,
    /// Disable DMABUF and accelerated compositing.
    Safe,
}

impl RendererMode {
    /// Stored in the atomic below; kept stable on purpose.
    fn code(self) -> u8 {
        match self {
            RendererMode::Fast => 1,
            RendererMode::Cpu => 3,
            RendererMode::Safe => 2,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(RendererMode::Fast),
            2 => Some(RendererMode::Safe),
            3 => Some(RendererMode::Cpu),
            _ => None,
        }
    }
}

/// The environment variables a mode is allowed to set.
///
/// One list in one place: `apply()` iterates it, and a test pins each mode to
/// exactly its own set, so no mode can quietly grow a variable.
pub fn env_for(mode: RendererMode) -> &'static [&'static str] {
    match mode {
        RendererMode::Fast => &[],
        RendererMode::Cpu => &["WEBKIT_SKIA_ENABLE_CPU_RENDERING"],
        RendererMode::Safe => &[
            "WEBKIT_DISABLE_DMABUF_RENDERER",
            "WEBKIT_DISABLE_COMPOSITING_MODE",
        ],
    }
}

/// What this machine looks like.
///
/// Reported to Preferences so support has a story ("this is what we see, this
/// is what is painting"). Only `wayland` + `proprietary` + `vendor_id` take part
/// in the decision, and only for `Automatic`; everything here is still reported.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Detection {
    /// Vendor id of the boot GPU (`0x10de` NVIDIA, `0x1002` AMD, `0x8086` Intel).
    pub vendor_id: Option<String>,
    /// Whether the NVIDIA *proprietary* module is loaded.
    pub proprietary: bool,
    /// Its version, when the module reports one (`580.95.05`).
    pub driver_version: Option<String>,
    /// Whether this session has a Wayland compositor (`WAYLAND_DISPLAY` is
    /// set and not empty). Reporting only: it does not reach `RendererStatus`.
    pub wayland: bool,
}

/// The whole story for the preferences page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RendererStatus {
    /// What is stored in `config.json` (what the next start will use).
    pub preference: RendererPreference,
    /// What this process decided at startup; `apply()` is what changes it.
    pub active: RendererMode,
    /// `true` when the stored preference and the running mode disagree.
    pub restart_required: bool,
    pub vendor_id: Option<String>,
    pub proprietary: bool,
    pub driver_version: Option<String>,
    /// The `GM_RENDERER` value, when the environment overrides the choice.
    pub forced: Option<String>,
}

/// The mode this process applied (`None` when `apply()` never ran: a test, or a
/// platform where it is not called).
static ACTIVE: AtomicU8 = AtomicU8::new(0);

/// Pure decision: the environment wins over the stored preference, and
/// `Automatic` is the only value that consults the machine.
///
/// `forced` is the `GM_RENDERER` value. Anything that is not exactly `fast`,
/// `cpu` or `safe` falls through to the preference, so a typo can never make
/// the app unlaunchable.
pub fn decide(
    preference: RendererPreference,
    forced: Option<&str>,
    detection: &Detection,
) -> RendererMode {
    match forced {
        Some("fast") => return RendererMode::Fast,
        Some("cpu") => return RendererMode::Cpu,
        Some("safe") => return RendererMode::Safe,
        _ => {}
    }
    match preference {
        // Complete acceleration, on every driver: an explicit choice outranks
        // the measurement behind `Automatic`.
        RendererPreference::Gpu => RendererMode::Fast,
        RendererPreference::Software => RendererMode::Safe,
        RendererPreference::Automatic => {
            if cpu_painting_keeps_the_fences_flat(detection) {
                RendererMode::Cpu
            } else {
                RendererMode::Fast
            }
        }
    }
}

/// The one family that gets the middle mode: the **NVIDIA proprietary** driver
/// driving an NVIDIA card on a Wayland session. Measured there: the accelerated
/// path leaks a `sync_file` per frame and kills the web process, while painting
/// with Skia on the CPU and keeping GPU composition leaves the counter flat
/// (module comment).
fn cpu_painting_keeps_the_fences_flat(detection: &Detection) -> bool {
    detection.wayland
        && detection.proprietary
        && detection.vendor_id.as_deref() == Some(NVIDIA_VENDOR)
}

/// The stored preference, read from the same `config.json` Tauri will use.
pub fn stored_preference() -> RendererPreference {
    config_path()
        .and_then(|path| crate::config::load_config(&path))
        .map(|config| config.renderer)
        .unwrap_or_default()
}

/// Tauri's `app_config_dir()/config.json`, derived before Tauri exists.
///
/// The same resolution Tauri's `dirs`-based path uses: `$XDG_CONFIG_HOME` when
/// it is absolute, `~/.config` otherwise.
fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })?;
    Some(base.join(APP_DIR).join("config.json"))
}

/// The `GM_RENDERER` value, when it is set at all.
fn forced_override() -> Option<String> {
    std::env::var("GM_RENDERER").ok()
}

/// What is on this machine (only `Automatic` reads it, everything is reported).
pub fn detect() -> Detection {
    let proprietary = Path::new("/proc/driver/nvidia/version").exists();
    Detection {
        vendor_id: primary_vendor(),
        proprietary,
        driver_version: if proprietary { nvidia_version() } else { None },
        wayland: wayland_session(),
    }
}

/// Whether this process is talking to a Wayland compositor.
///
/// The same test `$XDG_SESSION_TYPE` answers on a login session, but it is the
/// display connection WebKit actually uses, so it also holds under nested
/// compositors. XWayland sessions have no `WAYLAND_DISPLAY` and keep `Fast`.
fn wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
}

/// Vendor of the boot GPU: card0 when it exists, otherwise the first card.
fn primary_vendor() -> Option<String> {
    let mut cards: Vec<_> = std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("card") && !name.contains('-')
        })
        .collect();
    cards.sort_by_key(|entry| entry.file_name());
    for card in cards {
        if let Ok(vendor) = std::fs::read_to_string(card.path().join("device/vendor")) {
            return Some(vendor.trim().to_lowercase());
        }
    }
    None
}

/// The module version, e.g. `NVRM version: NVIDIA UNIX x86_64 Kernel Module
/// 580.95.05 <build date>` → `580.95.05`.
fn nvidia_version() -> Option<String> {
    let text = std::fs::read_to_string("/proc/driver/nvidia/version").ok()?;
    text.split_whitespace()
        .find(|token| token.starts_with(|c: char| c.is_ascii_digit()) && token.contains('.'))
        .map(str::to_owned)
}

/// Apply the decision to this process. Must run before WebKit initialises.
pub fn apply() {
    let forced = forced_override();
    let mode = decide(stored_preference(), forced.as_deref(), &detect());
    ACTIVE.store(mode.code(), Ordering::Relaxed);
    for key in env_for(mode) {
        set(key);
    }
}

/// The mode this process applied, or what the current settings would give when
/// `apply()` never ran (nothing has been applied, so there is no stale value).
fn active_mode() -> Option<RendererMode> {
    RendererMode::from_code(ACTIVE.load(Ordering::Relaxed))
}

/// What is stored, what is painting and what the machine reports.
pub fn status() -> RendererStatus {
    let preference = stored_preference();
    let forced = forced_override();
    let detection = detect();
    let active =
        active_mode().unwrap_or_else(|| decide(preference, forced.as_deref(), &detection));
    status_from(preference, forced, detection, active)
}

/// The pure half of [`status`]: no files, no environment, so it can be tested.
fn status_from(
    preference: RendererPreference,
    forced: Option<String>,
    detection: Detection,
    active: RendererMode,
) -> RendererStatus {
    // Same detection on both sides: `Automatic` is a function of the machine,
    // so a restart is pending exactly when the two decisions differ.
    let expected = decide(preference, forced.as_deref(), &detection);
    RendererStatus {
        preference,
        active,
        restart_required: active != expected,
        vendor_id: detection.vendor_id,
        proprietary: detection.proprietary,
        driver_version: detection.driver_version,
        forced,
    }
}

fn set(key: &str) {
    // Safe: runs before any thread starts and before WebKit reads the env.
    if std::env::var_os(key).is_none() {
        unsafe {
            std::env::set_var(key, "1");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The vendor id this app was measured on (`/sys/class/drm/cardN/device/vendor`).
    const NVIDIA: &str = "0x10de";

    /// The one machine that leaks dma-buf fences: proprietary NVIDIA on Wayland.
    fn nvidia_proprietary_wayland() -> Detection {
        Detection {
            vendor_id: Some(NVIDIA.into()),
            proprietary: true,
            driver_version: Some("580.95.05".into()),
            wayland: true,
        }
    }

    fn detection(vendor_id: &str, proprietary: bool, wayland: bool) -> Detection {
        Detection {
            vendor_id: Some(vendor_id.into()),
            proprietary,
            driver_version: None,
            wayland,
        }
    }

    #[test]
    fn automatic_paints_on_the_cpu_on_the_nvidia_proprietary_driver_under_wayland() {
        // Measured under normal use (see the module comment): full GPU leaks
        // ~150-490 `anon_inode:sync_file` per minute there until WebKit aborts
        // the web process; `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` keeps the
        // counter flat (5, flat over 18 samples in ~2 minutes) while GPU
        // composition stays on. This replaces the old
        // `automatic_keeps_the_gpu_on_the_nvidia_proprietary_driver` pin, which
        // encoded exactly the path that leaked.
        assert_eq!(
            decide(
                RendererPreference::Automatic,
                None,
                &nvidia_proprietary_wayland()
            ),
            RendererMode::Cpu,
            "automatic must not use the GPU path that leaks fences"
        );
    }

    #[test]
    fn automatic_keeps_the_accelerated_path_on_every_other_family() {
        // The fix is narrow: every driver/session combination that never leaked
        // keeps full acceleration, with no `WEBKIT_*` variable set.
        for case in [
            ("0x1002", false, true),  // AMD on Wayland
            ("0x8086", false, true),  // Intel on Wayland
            (NVIDIA, false, true),    // nouveau
            ("0x1002", true, false),  // proprietary-looking driver on X11
            ("0x8086", false, false), // Intel on X11
        ] {
            assert_eq!(
                decide(RendererPreference::Automatic, None, &detection(case.0, case.1, case.2)),
                RendererMode::Fast,
                "automatic must keep the GPU for {case:?}"
            );
        }
        // Proprietary but not NVIDIA (a vendor id we have never seen) and
        // NVIDIA proprietary on X11 both stay accelerated: the leak is the
        // NVIDIA dma-buf path *under Wayland*.
        assert_eq!(
            decide(
                RendererPreference::Automatic,
                None,
                &detection("0x1002", true, true)
            ),
            RendererMode::Fast
        );
        assert_eq!(
            decide(
                RendererPreference::Automatic,
                None,
                &detection(NVIDIA, true, false)
            ),
            RendererMode::Fast,
            "no Wayland session means no dma-buf compositor and no leak"
        );
        assert_eq!(
            decide(RendererPreference::Automatic, None, &Detection::default()),
            RendererMode::Fast,
            "an undetectable machine must not lose acceleration"
        );
    }

    #[test]
    fn the_explicit_gpu_option_stays_accelerated_even_on_nvidia_wayland() {
        // The card offers it, so it has to mean what it says: a user who read
        // the support story can pin the accelerated path on any driver.
        assert_eq!(
            decide(
                RendererPreference::Gpu,
                None,
                &nvidia_proprietary_wayland()
            ),
            RendererMode::Fast
        );
    }

    #[test]
    fn the_software_option_is_the_way_out() {
        // The user-facing escape hatch: stored in `config.json`, applied by the
        // next start. It must not need the environment.
        assert_eq!(
            decide(
                RendererPreference::Software,
                None,
                &nvidia_proprietary_wayland()
            ),
            RendererMode::Safe
        );
        assert_eq!(
            decide(RendererPreference::Software, None, &Detection::default()),
            RendererMode::Safe
        );
    }

    #[test]
    fn the_environment_can_force_every_mode() {
        // `GM_RENDERER` wins over the preference, which is what support needs
        // when a driver we have never seen misbehaves.
        let nvidia = nvidia_proprietary_wayland();
        assert_eq!(
            decide(RendererPreference::Automatic, Some("safe"), &nvidia),
            RendererMode::Safe
        );
        assert_eq!(
            decide(RendererPreference::Software, Some("fast"), &nvidia),
            RendererMode::Fast
        );
        // `cpu` exists for support: the middle mode without walking the user
        // through the card.
        assert_eq!(
            decide(RendererPreference::Software, Some("cpu"), &Detection::default()),
            RendererMode::Cpu
        );
        assert_eq!(
            decide(RendererPreference::Gpu, Some("safe"), &nvidia),
            RendererMode::Safe
        );
    }

    #[test]
    fn a_misspelled_override_falls_back_to_the_preference() {
        // A wrong value must never make the app unlaunchable, and the fallback
        // is the preference's own decision (here: `Automatic` on the leaking
        // family, i.e. `Cpu`, not the mode the typo was aiming at).
        let nvidia = nvidia_proprietary_wayland();
        assert_eq!(
            decide(RendererPreference::Software, Some("SAFE!"), &nvidia),
            RendererMode::Safe
        );
        assert_eq!(
            decide(RendererPreference::Automatic, Some("SAFE!"), &nvidia),
            RendererMode::Cpu
        );
        assert_eq!(
            decide(RendererPreference::Gpu, Some("auto"), &nvidia),
            RendererMode::Fast
        );
        // The old `auto` value is not a mode: it falls through to the stored
        // preference like any other unknown value.
        assert_eq!(
            decide(RendererPreference::Software, Some("auto"), &nvidia),
            RendererMode::Safe
        );
    }

    #[test]
    fn every_mode_sets_exactly_its_own_variables() {
        // One place decides the variables: a mode can never quietly grow one,
        // and `Fast` must set nothing at all.
        assert!(env_for(RendererMode::Fast).is_empty());
        assert_eq!(
            env_for(RendererMode::Cpu),
            ["WEBKIT_SKIA_ENABLE_CPU_RENDERING"]
        );
        assert_eq!(
            env_for(RendererMode::Safe),
            [
                "WEBKIT_DISABLE_DMABUF_RENDERER",
                "WEBKIT_DISABLE_COMPOSITING_MODE"
            ]
        );
    }

    #[test]
    fn a_changed_preference_asks_for_a_restart_and_an_applied_one_does_not() {
        // `active` is what this process applied: the card's restart note is
        // exactly the difference between that and what is stored now, both
        // decided with the same detection.
        let nvidia = nvidia_proprietary_wayland();
        let running_cpu = status_from(
            RendererPreference::Automatic,
            None,
            nvidia.clone(),
            RendererMode::Cpu,
        );
        assert!(
            !running_cpu.restart_required,
            "automatic already ran as CPU painting"
        );
        assert_eq!(running_cpu.vendor_id.as_deref(), Some(NVIDIA));

        // Switching the stored value away from what is painting is pending…
        let changed = status_from(
            RendererPreference::Software,
            None,
            nvidia.clone(),
            RendererMode::Cpu,
        );
        assert!(changed.restart_required, "software is stored but not painting yet");

        // …and so is pinning the GPU while the CPU paints.
        let pinned = status_from(
            RendererPreference::Gpu,
            None,
            nvidia.clone(),
            RendererMode::Cpu,
        );
        assert!(
            pinned.restart_required,
            "GPU is stored but CPU painting is running"
        );

        let applied = status_from(
            RendererPreference::Gpu,
            None,
            nvidia,
            RendererMode::Fast,
        );
        assert!(!applied.restart_required, "after the restart there is nothing pending");
    }

    #[test]
    fn the_environment_override_reports_no_restart() {
        // A forced mode is already the running mode: nothing to restart for.
        let forced = status_from(
            RendererPreference::Software,
            Some("fast".into()),
            Detection::default(),
            RendererMode::Fast,
        );
        assert!(!forced.restart_required);
        assert_eq!(forced.forced.as_deref(), Some("fast"));
        assert_eq!(forced.active, RendererMode::Fast);
    }

    #[test]
    fn the_pre_tauri_config_path_matches_the_bundle_identifier() {
        // `apply()` runs before Tauri exists, so it derives the config directory
        // by hand. If the identifier in `tauri.conf.json` changes, the Software
        // option would silently stop being read at startup.
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(
            conf["identifier"].as_str(),
            Some(APP_DIR),
            "APP_DIR must stay the bundle identifier"
        );
    }
}
