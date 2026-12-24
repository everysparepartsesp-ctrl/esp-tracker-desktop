//! When a main-page load on the app host fails because the connection itself failed (for example
//! the server or something on the way closed it) while the PC is online, our own Retry page is
//! shown instead of the web view's error page. The decision lives here, as plain functions, so
//! the unit tests run on every platform.
//!
//! Rules (Security, desktop 0.2.5):
//! - Act only on a failed top-level load whose target was the app host over https. Frames,
//!   cancelled loads, downloads, the Cloudflare sign-in host and local pages never count.
//! - Only when NO HTTP answer arrived (the HTTP status code of the load is 0, and it was readable).
//!   The web view reports `IsSuccess = false` for 4xx answers and `connection_aborted` for a page
//!   stopped after a 200, so the failure kind alone is not enough: any answer (403, 419, 429, 5xx,
//!   200 ...) keeps the web view's own page. Only then the failure kind must be a connection kind;
//!   certificate errors stay with the web view.
//! - A navigation that became a download (an export) is never replaced.
//! - While a Log out is pending, nothing is done.
//! - Nothing is retried here. The Retry page opens the fixed start address with a plain GET only
//!   when staff click it. The automatic return of the recovery loop is switched off while this
//!   page is showing.
//! - Only a fixed name is ever logged. The session file is not touched by anything in this file.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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

/// `Some(fixed name)` when our Retry page should replace the failed page. `http_status` is the HTTP
/// status code of the load: `Some(0)` means no HTTP answer arrived; `None` means it could not be
/// read (then nothing is done).
pub fn decide(
    load_ok: bool,
    target_is_app_host: bool,
    status: i32,
    http_status: Option<i32>,
    logout_pending: bool,
) -> Option<&'static str> {
    if load_ok || !target_is_app_host || logout_pending || http_status != Some(0) {
        return None;
    }
    connection_failure(status)
}

/// Fixed word for the trace: whether an HTTP answer arrived.
pub fn answer_word(http_status: Option<i32>) -> &'static str {
    match http_status {
        Some(0) => "no_answer",
        Some(_) => "answered",
        None => "unreadable",
    }
}

// The target of the latest top-level navigation was the app host (https). Set at navigation start,
// which also raises the navigation counter.
static TARGET_APP: AtomicBool = AtomicBool::new(false);
static NAV: AtomicU64 = AtomicU64::new(1);
// The navigation (counter value) during which a download started; 0 = none.
static DOWNLOAD_NAV: AtomicU64 = AtomicU64::new(0);

pub fn set_target(uri: &str) {
    TARGET_APP.store(crate::session::is_on_app_host(uri), Ordering::Relaxed);
    NAV.fetch_add(1, Ordering::Relaxed);
}
pub fn nav_count() -> u64 {
    NAV.load(Ordering::Relaxed)
}
/// A download started (the export is a form POST that becomes a file). Not a failed page.
pub fn note_download() {
    DOWNLOAD_NAV.store(nav_count(), Ordering::Relaxed);
}
/// Still right to replace the page? No newer navigation has started since the failure, and that
/// navigation did not turn into a download. Checked again just before the page is replaced.
pub fn still_current(failed_nav: u64) -> bool {
    nav_count() == failed_nav && DOWNLOAD_NAV.load(Ordering::Relaxed) != failed_nav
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
    use std::sync::{Mutex, MutexGuard};

    // Tests that touch the shared statics (NAV, TARGET_APP, DOWNLOAD_NAV, SHOWN) hold this, so
    // they cannot race when cargo runs tests in parallel.
    static STATE: Mutex<()> = Mutex::new(());
    fn state() -> MutexGuard<'static, ()> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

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
    fn a_failed_main_load_with_no_http_answer_shows_retry() {
        assert_eq!(decide(false, true, 9, Some(0), false), Some("connection_aborted"));
        assert_eq!(decide(false, true, 10, Some(0), false), Some("connection_reset"));
        for s in 6..=13 {
            assert!(decide(false, true, s, Some(0), false).is_some(), "status {s}");
        }
    }

    #[test]
    fn any_http_answer_keeps_the_web_views_own_page() {
        // IsSuccess is false for a 4xx answer, and connection_aborted is also reported for a page
        // stopped after a 200: only "no HTTP answer" may act.
        for code in [200, 403, 404, 419, 429, 500, 503] {
            for s in 0..=18 {
                assert_eq!(decide(false, true, s, Some(code), false), None, "http {code} kind {s}");
            }
        }
    }

    #[test]
    fn an_unreadable_http_status_does_nothing() {
        for s in 0..=18 {
            assert_eq!(decide(false, true, s, None, false), None);
        }
    }

    #[test]
    fn a_successful_load_is_never_touched() {
        for s in 0..=18 {
            assert_eq!(decide(true, true, s, Some(0), false), None);
        }
    }

    #[test]
    fn other_hosts_and_local_pages_are_ignored() {
        assert_eq!(decide(false, false, 9, Some(0), false), None);
    }

    #[test]
    fn certificate_errors_and_cancelled_loads_are_not_acted_on() {
        for s in [1, 2, 3, 4, 5, 14] {
            assert_eq!(decide(false, true, s, Some(0), false), None);
        }
    }

    #[test]
    fn nothing_is_done_while_log_out_is_pending() {
        assert_eq!(decide(false, true, 9, Some(0), true), None);
    }

    #[test]
    fn answer_words_are_fixed() {
        assert_eq!(answer_word(Some(0)), "no_answer");
        assert_eq!(answer_word(Some(403)), "answered");
        assert_eq!(answer_word(None), "unreadable");
    }

    #[test]
    fn target_and_shown_flags() {
        let _g = state();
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

    #[test]
    fn a_newer_navigation_or_a_download_cancels_the_retry_page() {
        let _g = state();
        set_target("https://ops.everyspareparts.com/quotes");
        let failed = nav_count();
        assert!(still_current(failed));
        // staff moved on (or a link was clicked) before the check finished
        set_target("https://ops.everyspareparts.com/other");
        assert!(!still_current(failed));
        // an export: a download started during the failed navigation
        let export = nav_count();
        assert!(still_current(export));
        note_download();
        assert!(!still_current(export));
        // the next navigation is judged on its own
        set_target("https://ops.everyspareparts.com/quotes");
        assert!(still_current(nav_count()));
    }
}
