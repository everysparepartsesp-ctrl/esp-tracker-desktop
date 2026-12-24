//! When a main-page load on the app host fails because the connection itself failed (for example
//! the server or something on the way closed it) while the PC is online, our own Retry page is
//! shown instead of the web view's error page. The decision lives here, as plain functions, so
//! the unit tests run on every platform.
//!
//! Rules (Security, desktop 0.2.5):
//! - Act only on a failed top-level load whose target was the app host over https. Frames,
//!   cancelled loads, downloads, the Cloudflare sign-in host and local pages never count.
//! - Only connection-level failures count. HTTP error pages (403, 419, 429, 5xx) are successful
//!   loads for the web view and are never touched. Certificate errors stay with the web view.
//! - While a Log out is pending, nothing is done.
//! - Nothing is retried here. The Retry page opens the fixed start address with a plain GET only
//!   when staff click it. The automatic return of the recovery loop is switched off while this
//!   page is showing.
//! - Only a fixed name is ever logged. The session file is not touched by anything in this file.

use std::sync::atomic::{AtomicBool, Ordering};

/// Fixed names of the WebView2 failure kinds that count as "the connection failed".
/// Everything else (certificates, cancelled, redirect failed, unexpected, unknown, credentials
/// required, anything new) is not acted on.
pub fn connection_failure(status: i32) -> Option<&'static str> {
    match status {
        6 => Some("server_unreachable"),
        7 => Some("timeout"),
        8 => Some("invalid_server_response"),
        9 => Some("connection_aborted"),
        10 => Some("connection_reset"),
        11 => Some("disconnected"),
        12 => Some("cannot_connect"),
        13 => Some("host_not_resolved"),
        _ => None,
    }
}

/// Fixed name of any WebView2 failure kind, for the trace line of a failure that is NOT acted on.
/// New or unlisted kinds are "other". Never contains an address or a value.
pub fn status_name(status: i32) -> &'static str {
    if let Some(n) = connection_failure(status) {
        return n;
    }
    match status {
        0 => "unknown",
        1 => "certificate_name_incorrect",
        2 => "certificate_expired",
        3 => "client_certificate_errors",
        4 => "certificate_revoked",
        5 => "certificate_invalid",
        14 => "cancelled",
        15 => "redirect_failed",
        16 => "unexpected",
        17 => "credentials_required",
        18 => "proxy_credentials_required",
        _ => "other",
    }
}

/// `Some(fixed name)` when our Retry page should replace the failed page.
pub fn decide(load_ok: bool, target_is_app_host: bool, status: i32, logout_pending: bool) -> Option<&'static str> {
    if load_ok || !target_is_app_host || logout_pending {
        return None;
    }
    connection_failure(status)
}

// The target of the latest top-level navigation was the app host (https). Set at navigation start.
static TARGET_APP: AtomicBool = AtomicBool::new(false);

pub fn set_target(uri: &str) {
    TARGET_APP.store(crate::session::is_on_app_host(uri), Ordering::Relaxed);
}
pub fn target_is_app() -> bool {
    TARGET_APP.load(Ordering::Relaxed)
}

// Our Retry page is showing because of a failed load: the recovery loop must not leave it by itself.
static SHOWN: AtomicBool = AtomicBool::new(false);

pub fn mark_shown() {
    SHOWN.store(true, Ordering::Relaxed);
}
pub fn clear() {
    SHOWN.store(false, Ordering::Relaxed);
}
pub fn is_shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_connection_failures_count() {
        for s in 6..=13 {
            assert!(connection_failure(s).is_some(), "status {s}");
        }
        // unknown, certificates (1..=5), cancelled, redirect failed, unexpected, credentials, new
        for s in [0, 1, 2, 3, 4, 5, 14, 15, 16, 17, 18, 19, 99, -1] {
            assert!(connection_failure(s).is_none(), "status {s}");
        }
    }

    #[test]
    fn every_kind_has_a_fixed_name_and_new_ones_are_other() {
        for s in 0..=18 {
            let n = status_name(s);
            assert!(n != "other", "status {s}");
            assert!(n.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        }
        assert_eq!(status_name(19), "other");
        assert_eq!(status_name(-1), "other");
        assert_eq!(status_name(0), "unknown");
        assert_eq!(status_name(16), "unexpected");
        assert_eq!(status_name(9), "connection_aborted");
    }

    #[test]
    fn names_are_fixed_words() {
        for s in 6..=13 {
            let n = connection_failure(s).unwrap();
            assert!(n.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        }
    }

    #[test]
    fn a_failed_main_load_on_the_app_host_shows_retry() {
        assert_eq!(decide(false, true, 9, false), Some("connection_aborted"));
        assert_eq!(decide(false, true, 10, false), Some("connection_reset"));
    }

    #[test]
    fn a_successful_load_is_never_touched() {
        // HTTP error pages (403, 419, 429, 5xx) are successful loads for the web view.
        for s in 0..=18 {
            assert_eq!(decide(true, true, s, false), None);
        }
    }

    #[test]
    fn other_hosts_and_local_pages_are_ignored() {
        assert_eq!(decide(false, false, 9, false), None);
    }

    #[test]
    fn certificate_errors_and_cancelled_loads_are_not_acted_on() {
        for s in [1, 2, 3, 4, 5, 14] {
            assert_eq!(decide(false, true, s, false), None);
        }
    }

    #[test]
    fn nothing_is_done_while_log_out_is_pending() {
        assert_eq!(decide(false, true, 9, true), None);
    }

    #[test]
    fn target_and_shown_flags() {
        set_target("https://ops.everyspareparts.com/login");
        assert!(target_is_app());
        set_target("https://access.example.com/cdn-cgi/access/login");
        assert!(!target_is_app());
        set_target("http://ops.everyspareparts.com/");
        assert!(!target_is_app());
        set_target("http://tauri.localhost/offline.html");
        assert!(!target_is_app());
        set_target("not a url");
        assert!(!target_is_app());

        clear();
        assert!(!is_shown());
        mark_shown();
        assert!(is_shown());
        clear();
        assert!(!is_shown());
    }
}
