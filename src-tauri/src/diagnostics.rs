//! A bound on `stderr`, not a logging framework.
//!
//! An error callback or a retry loop has no natural end. CPAL calls its error
//! callback once per failed poll, so a dead output device wrote 4 million
//! lines — 350 MB of `stderr` in ninety seconds — and starved the process
//! until it aborted. Every such path needs a bound, and the cheapest honest
//! one is "say it once": the line names the cause, and the repetition adds
//! nothing a reader can use.
//!
//! The unit is the **call site**, not the call: `eprintln_once!("key", ..)`
//! writes one line per process however many times that callback fires. A
//! future second output (the crossfade deck) passes its own key, so its first
//! failure is not swallowed by the first one's. `scripts/error-path-audit.sh`
//! lists the sites that still have no bound.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// The keys already written in this process. One registry for the whole app:
/// a per-call-site counter would let a thousand call sites each print a
/// thousand times, which is the bug, not the fix.
fn written() -> &'static Mutex<HashSet<&'static str>> {
    static WRITTEN: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    WRITTEN.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Whether `key` is being seen for the first time in this process.
///
/// `true` exactly once per key; `false` forever after. A poisoned registry is
/// recovered instead of panicking: the caller is an error path, and panicking
/// there turns one failing thread into a dead process.
pub fn log_once(key: &'static str) -> bool {
    let mut keys = written()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    keys.insert(key)
}

/// Write through `eprintln!` only when `key` is news.
///
/// ```ignore
/// eprintln_once!("player.shared-output-failed", "audio output failed: {error}");
/// ```
///
/// Pass a key that names the *site* (`player.shared-output-failed`), never a
/// value that changes per call: a key built from an error message or a device
/// name would defeat the bound. `&'static str` is the compiler enforcing that
/// for us — a runtime value would have to be leaked to become a key.
#[macro_export]
macro_rules! eprintln_once {
    ($key:expr, $($arg:tt)*) => {
        if $crate::diagnostics::log_once($key) {
            eprintln!($($arg)*);
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second call from the same process is the flood this exists to stop.
    #[test]
    fn the_same_key_reports_exactly_once() {
        assert!(log_once("diagnostics.test.once"));
        for _ in 0..1_000 {
            assert!(!log_once("diagnostics.test.once"));
        }
    }

    /// Independent keys do not silence each other.
    #[test]
    fn different_keys_are_independent() {
        assert!(log_once("diagnostics.test.first"));
        assert!(log_once("diagnostics.test.second"));
        assert!(!log_once("diagnostics.test.first"));
        assert!(!log_once("diagnostics.test.second"));
    }

    /// The registry belongs to the process, not to the caller: another
    /// function asking for the same key is the same key.
    #[test]
    fn the_registry_is_process_wide() {
        fn ask_elsewhere() -> bool {
            log_once("diagnostics.test.shared")
        }

        assert!(log_once("diagnostics.test.shared"));
        assert!(!ask_elsewhere(), "another call site is the same process");
    }

    /// Concurrent callbacks are the real shape: exactly one of them may win.
    #[test]
    fn concurrent_calls_report_once_and_never_panic() {
        let winners = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let winners = std::sync::Arc::clone(&winners);
                std::thread::spawn(move || {
                    for _ in 0..250 {
                        if log_once("diagnostics.test.concurrent") {
                            winners.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("the registry never poisons a thread");
        }
        assert_eq!(winners.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// The macro is the shape the call sites use: it consumes the key once, so
    /// only its first expansion reaches `eprintln!`.
    #[test]
    fn the_macro_consumes_its_key_once() {
        crate::eprintln_once!("diagnostics.test.macro", "first: {}", 1);
        crate::eprintln_once!("diagnostics.test.macro", "second: {}", 2);
        assert!(
            !log_once("diagnostics.test.macro"),
            "both expansions went through log_once, so the key is already spent"
        );
    }
}
