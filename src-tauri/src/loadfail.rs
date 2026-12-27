//! When a main-page load on the app host fails because the connection itself failed (for example
//! the server or something on the way closed it) while the PC is online, our own Retry page is
//! shown instead of the web view's error page. The decision lives here, as plain functions, so
//! the unit tests run on every platform.
//!
//! Rules (Security, desktop 0.2.5):
//! (The "unknown" kind counts as a connection kind only together with "no HTTP answer".)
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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Fixed names of the WebView2 failure kinds that count as "the connection failed".
/// "unknown" is listed too, but `decide` acts on it only when no HTTP answer arrived. Everything
/// else (certificates, cancelled, redirect failed, unexpected, credentials required, anything new)
/// is not acted on.
pub fn connection_failure(status: i32) -> Option<&'static str> {
    match status {
        // 0 (unknown) counts only because `decide` also requires that no HTTP answer arrived.
        0 => Some("unknown"),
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

/// What is known about one top-level navigation, by WebView2's own navigation id. Everything is
/// tied to the id of the navigation itself, so a later page change (for example our own Retry page
/// opened by the older offline check) cannot change the verdict on an earlier failed load.
struct Nav {
    id: u64,
    app: bool,
    download: bool,
}

pub struct Navs {
    list: Vec<Nav>,
}

const KEEP: usize = 32;

impl Navs {
    pub const fn new() -> Self {
        Navs { list: Vec::new() }
    }
    /// A top-level navigation started (also for a redirect: same id).
    pub fn start(&mut self, id: u64, uri: &str) {
        let app = crate::session::is_on_app_host(uri);
        if let Some(n) = self.list.iter_mut().find(|n| n.id == id) {
            n.app = app;
            return;
        }
        if self.list.len() >= KEEP {
            self.list.remove(0);
        }
        self.list.push(Nav { id, app, download: false });
    }
    /// A download started; it belongs to the newest navigation (the event carries no id).
    pub fn note_download(&mut self) {
        if let Some(n) = self.list.last_mut() {
            n.download = true;
        }
    }
    /// Was this navigation aimed at the app host over https? `None` = not known (then nothing is done).
    pub fn target_is_app(&self, id: u64) -> Option<bool> {
        self.list.iter().find(|n| n.id == id).map(|n| n.app)
    }
    /// Still right to replace the page? This is the newest navigation and it did not become a
    /// download. Checked again just before the page is replaced.
    pub fn still_current(&self, id: u64) -> bool {
        self.list.last().map(|n| n.id == id && !n.download).unwrap_or(false)
    }
}

static NAVS: Mutex<Navs> = Mutex::new(Navs::new());

pub fn start_nav(id: u64, uri: &str) {
    if let Ok(mut n) = NAVS.lock() {
        n.start(id, uri);
    }
}
pub fn nav_target_is_app(id: u64) -> Option<bool> {
    NAVS.lock().ok().and_then(|n| n.target_is_app(id))
}
/// A download started (the export is a form POST that becomes a file). Not a failed page.
pub fn note_download() {
    if let Ok(mut n) = NAVS.lock() {
        n.note_download();
    }
}
pub fn still_current(id: u64) -> bool {
    NAVS.lock().map(|n| n.still_current(id)).unwrap_or(false)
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

    // Tests that touch the shared statics (NAVS, SHOWN) hold this, so
    // they cannot race when cargo runs tests in parallel.
    static STATE: Mutex<()> = Mutex::new(());
    fn state() -> MutexGuard<'static, ()> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn only_connection_failures_count() {
        // unknown (0, only together with "no HTTP answer", see decide) and the connection kinds 6..=13
        for s in std::iter::once(0).chain(6..=13) {
            assert!(connection_failure(s).is_some(), "status {s}");
        }
        // certificates (1..=5), cancelled, redirect failed, unexpected, credentials, new
        for s in [1, 2, 3, 4, 5, 14, 15, 16, 17, 18, 19, 99, -1] {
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
        for s in std::iter::once(0).chain(6..=13) {
            let n = connection_failure(s).unwrap();
            assert!(n.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        }
    }

    #[test]
    fn a_failed_main_load_with_no_http_answer_shows_retry() {
        assert_eq!(decide(false, true, 9, Some(0), false), Some("connection_aborted"));
        assert_eq!(decide(false, true, 10, Some(0), false), Some("connection_reset"));
        for s in std::iter::once(0).chain(6..=13) {
            assert!(decide(false, true, s, Some(0), false).is_some(), "status {s}");
        }
    }

    #[test]
    fn unknown_acts_only_with_no_http_answer() {
        assert_eq!(decide(false, true, 0, Some(0), false), Some("unknown"));
        assert_eq!(decide(false, true, 0, None, false), None);
        for code in [200, 403, 419, 429, 503] {
            assert_eq!(decide(false, true, 0, Some(code), false), None);
        }
        assert_eq!(decide(false, false, 0, Some(0), false), None);
        assert_eq!(decide(false, true, 0, Some(0), true), None);
    }

    #[test]
    fn unexpected_cancelled_redirect_credential_and_certificate_kinds_stay_out() {
        for s in [1, 2, 3, 4, 5, 14, 15, 16, 17, 18] {
            assert_eq!(decide(false, true, s, Some(0), false), None, "kind {s}");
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
    fn shown_flag() {
        let _g = state();
        clear();
        assert!(!is_shown());
        mark_shown();
        assert!(is_shown());
        clear();
        assert!(!is_shown());
    }

    #[test]
    fn the_target_belongs_to_the_navigation_itself() {
        let mut n = Navs::new();
        assert_eq!(n.target_is_app(1), None); // unknown id: nothing is done
        n.start(1, "https://ops.everyspareparts.com/quotes");
        n.start(2, "https://access.example.com/cdn-cgi/access/login");
        n.start(3, "http://ops.everyspareparts.com/");
        n.start(4, "http://tauri.localhost/offline.html");
        n.start(5, "not a url");
        assert_eq!(n.target_is_app(1), Some(true));
        for id in 2..=5 {
            assert_eq!(n.target_is_app(id), Some(false), "id {id}");
        }
    }

    #[test]
    fn our_own_retry_page_does_not_hide_an_earlier_failed_load() {
        let mut n = Navs::new();
        n.start(10, "https://ops.everyspareparts.com/quotes");
        // the older offline check opens the Retry page before the failure is handled
        n.start(11, "http://tauri.localhost/offline.html");
        assert_eq!(n.target_is_app(10), Some(true));
        assert_eq!(decide(false, n.target_is_app(10).unwrap(), 9, Some(0), false), Some("connection_aborted"));
        // but the Retry page is already showing, so the page is not replaced again
        assert!(!n.still_current(10));
    }

    #[test]
    fn a_newer_navigation_or_a_download_cancels_the_retry_page() {
        let mut n = Navs::new();
        n.start(1, "https://ops.everyspareparts.com/quotes");
        assert!(n.still_current(1));
        n.start(2, "https://ops.everyspareparts.com/other"); // staff moved on
        assert!(!n.still_current(1));
        assert!(n.still_current(2));
        n.note_download(); // an export: the newest navigation became a file
        assert!(!n.still_current(2));
        n.start(3, "https://ops.everyspareparts.com/quotes");
        assert!(n.still_current(3));
        // a redirect keeps the id and updates the target
        n.start(3, "https://access.example.com/x");
        assert_eq!(n.target_is_app(3), Some(false));
    }

    #[test]
    fn only_the_newest_navigations_are_kept() {
        let mut n = Navs::new();
        for id in 1..=(KEEP as u64 + 5) {
            n.start(id, "https://ops.everyspareparts.com/");
        }
        assert_eq!(n.target_is_app(1), None);
        assert_eq!(n.target_is_app(KEEP as u64 + 5), Some(true));
    }

    #[test]
    fn the_shared_wrappers_work() {
        let _g = state();
        start_nav(900_001, "https://ops.everyspareparts.com/quotes");
        assert_eq!(nav_target_is_app(900_001), Some(true));
        assert!(still_current(900_001));
        note_download();
        assert!(!still_current(900_001));
    }
}
