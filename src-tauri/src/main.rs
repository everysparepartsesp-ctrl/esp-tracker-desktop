// ESP Tracker desktop wrapper (Windows). Opens only the ESP Tracker site.
// No address bar, no tabs. Other links go to the default browser.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod device;
#[cfg_attr(not(windows), allow(dead_code))]
mod loadfail;
#[cfg(windows)]
mod winhooks;
#[cfg(windows)]
mod winsession;
mod session;

use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;

// The ONLY hosts the window may show. Keep this list tight.
const APP_HOST: &str = "ops.everyspareparts.com";
// Cloudflare Access team host, taken from the login redirect of the live site.
const ACCESS_HOST: &str = "little-violet-db8b.cloudflareaccess.com";
const APP_URL: &str = "https://ops.everyspareparts.com/";
// The window opens the sign-in page directly, so that after the Access step the user lands on a
// direct document load of /login (the only place the device header is sent).
const START_URL: &str = "https://ops.everyspareparts.com/login";
const TITLE: &str = "ESP Tracker - Every Spare Parts";
const SPLASH_MS: u64 = 2500;

// True once the site has been opened in this run (shared by the start-up loop and the email page).
static OPENED: AtomicBool = AtomicBool::new(false);
// How often the splash re-checks the connection while the network is down.
const RECHECK_MS: u64 = 3000;
// This launch's throwaway WebView2 profile folder (deleted on exit).
static RUN_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Delete every old `run-*` profile folder and the legacy `EBWebView` folder.
/// Returns false if anything could not be deleted. Never logs paths.
fn sweep(root: &Path) -> bool {
    let mut ok = true;
    if let Ok(entries) = std::fs::read_dir(root) {
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if (name.starts_with("run-") || name == "EBWebView")
                && std::fs::remove_dir_all(e.path()).is_err()
            {
                ok = false;
            }
        }
    }
    ok
}

/// Unique folder name per launch (process id + clock; not a secret).
fn run_folder_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("run-{}-{:x}", std::process::id(), nanos)
}

/// On exit: remove this launch's profile folder. WebView2 may release its lock a moment
/// late, so retry briefly. The next launch sweeps anything left behind.
fn cleanup_run_dir() {
    if let Some(dir) = RUN_DIR.get() {
        for _ in 0..15 {
            if !dir.exists() || std::fs::remove_dir_all(dir).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        eprintln!("cleanup failed");
    }
}

fn is_remote_allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .map(|h| h.eq_ignore_ascii_case(APP_HOST) || h.eq_ignore_ascii_case(ACCESS_HOST))
            .unwrap_or(false)
}

fn is_local_page(url: &Url) -> bool {
    // Bundled splash/offline pages: http(s)://tauri.localhost on Windows, tauri:// elsewhere.
    (matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost"))
        || url.scheme() == "tauri"
}

/// Pages worth a connectivity check after loading: everything except our own local pages
/// and the about:/blob: pages a quote PDF may use (those must not be replaced when offline).
fn needs_offline_check(url: &Url) -> bool {
    !is_local_page(url) && !matches!(url.scheme(), "about" | "blob")
}

fn is_allowed(url: &Url) -> bool {
    if is_remote_allowed(url) || is_local_page(url) {
        return true;
    }
    // about:blank, and blob: URLs created by our own site (e.g. a generated PDF).
    match url.scheme() {
        "about" => url.as_str() == "about:blank",
        "blob" => url.path().starts_with(APP_URL),
        _ => false,
    }
}

/// Send a link to the default browser. https only; file:, data:, javascript:, http: are dropped.
fn open_external(app: &tauri::AppHandle, url: &Url) {
    if url.scheme() == "https" {
        let _ = app.opener().open_url(url.as_str(), None::<&str>);
    }
}

// Result of the latest connectivity check; lets the navigation hook decide without blocking.
static LAST_ONLINE: AtomicBool = AtomicBool::new(true);

/// Quick check that the site host can be reached on port 443. Remembers the result.
fn online() -> bool {
    let r = probe();
    LAST_ONLINE.store(r, Ordering::Relaxed);
    r
}

fn probe() -> bool {
    let Ok(addrs) = (APP_HOST, 443u16).to_socket_addrs() else {
        return false;
    };
    addrs
        .into_iter()
        .any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
}

/// Fixed address of a bundled page (matches `is_local_page`).
/// Windows serves bundled pages from http://tauri.localhost, other systems from tauri://localhost.
fn local_url(windows: bool, path_and_query: &str) -> Url {
    let base = if windows {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    Url::parse(&format!("{base}/{path_and_query}")).expect("fixed local url")
}

fn offline_url(windows: bool) -> Url {
    local_url(windows, "offline.html")
}

/// The email page. `change` shows a Cancel button (opened with the shortcut, not first run).
fn firstrun_url(windows: bool, change: bool) -> Url {
    local_url(windows, if change { "firstrun.html?change=1" } else { "firstrun.html" })
}

fn is_on_local_page(win: &tauri::WebviewWindow, path: &str) -> bool {
    win.url()
        .map(|u| is_local_page(&u) && u.path() == path)
        .unwrap_or(false)
}

fn is_on_offline_page(win: &tauri::WebviewWindow) -> bool {
    is_on_local_page(win, "/offline.html")
}

/// Show the Retry page. Never silent: the address is a fixed value, and a failure is logged.
fn go_offline(win: &tauri::WebviewWindow, who: &str) {
    // Fixed word naming the caller: hook_start, hook_end, loop, email, load_failed, load_failed_offline.
    eprintln!("retry page: {who}");
    if let Err(e) = win.navigate(offline_url(cfg!(windows))) {
        eprintln!("retry page failed: {e}");
    }
}

/// Open the email page (first run, or "change email" from the shortcut).
fn open_email_page(app: &AppHandle, change: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window("main") {
            if let Err(e) = w.navigate(firstrun_url(cfg!(windows), change)) {
                eprintln!("email page failed: {e}");
            }
        }
    });
}

/// After the address is saved: back to the site (or the Retry page when offline).
pub(crate) fn after_email_saved(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window("main") {
            if online() {
                if let Ok(u) = Url::parse(START_URL) {
                    if w.navigate(u).is_ok() {
                        OPENED.store(true, Ordering::Relaxed);
                    }
                }
            } else {
                go_offline(&w, "email");
            }
        }
    });
}

/// A main-page load on the app host failed with no HTTP answer (decided in `loadfail.rs`).
/// After the network check, and only if no newer navigation started and no download began in the
/// meantime, show our Retry page. When the host still answers on port 443 the PC is online: staff
/// click Retry and the recovery loop stays off. When it does not answer, the normal offline path
/// applies (the loop may return by itself).
#[cfg(windows)]
pub(crate) fn show_load_failed(app: &AppHandle, failed_nav: u64) {
    let app = app.clone();
    std::thread::spawn(move || {
        let up = online();
        if !loadfail::still_current(failed_nav) {
            return;
        }
        if let Some(w) = app.get_webview_window("main") {
            if up {
                loadfail::mark_shown();
            }
            go_offline(&w, if up { "load_failed" } else { "load_failed_offline" });
        }
    });
}

async fn check_update(app: tauri::AppHandle) -> tauri_plugin_updater::Result<()> {
    if let Some(update) = app.updater()?.check().await? {
        // Signature is verified against the public key in tauri.conf.json.
        update.download_and_install(|_, _| {}, || {}).await?;
        app.restart();
    }
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![device::save_device_email])
        .setup(|app| {
            // Updater is optional: a bad or missing key/endpoint must never stop the app.
            if let Err(e) = app
                .handle()
                .plugin(
                    tauri_plugin_updater::Builder::new()
                        // Never install a downgrade or the same version.
                        .default_version_comparator(|current, update| update.version > current)
                        .build(),
                )
            {
                eprintln!("updater disabled: {e}");
            } else {
                let h = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = check_update(h).await {
                        eprintln!("update check failed: {e}");
                    }
                });
            }

            // Saved device email (if any) is read before the window exists.
            device::load(app.handle());

            // Crash-safe sweep before the window exists, then a fresh profile for this launch.
            let data_dir = app
                .path()
                .local_data_dir()
                .ok()
                .map(|p| p.join(&app.config().identifier));
            // Fail closed: without a private per-launch profile folder the window is never built,
            // so nothing can be written to a shared or default WebView2 profile.
            let Some(root) = data_dir else {
                eprintln!("profile folder unavailable");
                return Err("profile folder unavailable".into());
            };
            if !sweep(&root) {
                eprintln!("cleanup failed");
            }
            let run_dir = root.join(run_folder_name());
            if std::fs::create_dir_all(&run_dir).is_err() {
                eprintln!("profile folder unavailable");
                return Err("profile folder unavailable".into());
            }
            let _ = RUN_DIR.set(run_dir.clone());

            let h_nav = app.handle().clone();
            let h_new = app.handle().clone();
            let h_dl = app.handle().clone();

            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .data_directory(run_dir)
                .title(TITLE)
                .inner_size(1360.0, 860.0)
                .min_inner_size(960.0, 600.0)
                .center()
                // Release build: no devtools (and no remote-debugging port is ever set).
                .devtools(false)
                // Nothing stays on the PC: no cookies, cache or profile on disk. Staff sign in at every launch.
                .incognito(true)
                .on_navigation(move |url| {
                    // Retry clicked while the last check said offline: stay on the Retry page.
                    // Starting a load that must fail (and then switching pages under it) leaves
                    // the window blank.
                    if is_remote_allowed(url) && !LAST_ONLINE.load(Ordering::Relaxed) {
                        if let Some(w) = h_nav.get_webview_window("main") {
                            if is_on_offline_page(&w) {
                                return false;
                            }
                        }
                    }
                    if is_allowed(url) {
                        // Staff went back to the site (Retry or a link): the failed-load Retry page is over.
                        if is_remote_allowed(url) {
                            loadfail::clear();
                        }
                        true
                    } else {
                        open_external(&h_nav, url);
                        false
                    }
                })
                // window.open / target=_blank
                .on_new_window(move |url, _features| {
                    if is_remote_allowed(&url) {
                        // Our own pages (for example a quote PDF): show in this window.
                        if let Some(w) = h_new.get_webview_window("main") {
                            let _ = w.navigate(url);
                        }
                    } else {
                        open_external(&h_new, &url);
                    }
                    NewWindowResponse::Deny
                })
                // Downloads from our own site only; PDFs open in the default PDF viewer
                // so the staff member can print them. Nothing else is auto-opened.
                .on_download(move |_wv, event| match event {
                    DownloadEvent::Requested { url, .. } => {
                        let ok = is_remote_allowed(&url);
                        if ok {
                            // An export is a form POST that becomes a file: not a failed page.
                            loadfail::note_download();
                        }
                        ok
                    }
                    DownloadEvent::Finished { path, success, .. } => {
                        if success {
                            if let Some(p) = path {
                                let is_pdf = p
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .map(|e| e.eq_ignore_ascii_case("pdf"))
                                    .unwrap_or(false);
                                if is_pdf {
                                    let _ = h_dl.opener().open_path(p.to_string_lossy(), None::<&str>);
                                }
                            }
                        }
                        true
                    }
                    _ => true,
                })
                // Show our own Retry screen instead of the WebView2 error page.
                // A failed load may report either the site URL or the browser's error-page URL,
                // and on some failures no "Finished" event at all, so check at both Started and
                // Finished for any page that is not one of our own local pages.
                .on_page_load(|win, payload| {
                    let url = payload.url();
                    let (check, who) = match payload.event() {
                        PageLoadEvent::Started => (is_remote_allowed(url), "hook_start"),
                        PageLoadEvent::Finished => (needs_offline_check(url), "hook_end"),
                    };
                    if check {
                        let w = win.clone();
                        std::thread::spawn(move || {
                            if !online() {
                                go_offline(&w, who);
                            }
                        });
                    }
                })
                .build()?;

            // Native WebView2 hooks (login header, right-click menu filter, change-email shortcut).
            #[cfg(windows)]
            {
                let h = app.handle().clone();
                // Without a saved email the shortcut opens the plain first-run page (no Cancel).
                winhooks::attach(
                    &win,
                    std::sync::Arc::new(move || open_email_page(&h, device::current().is_some())),
                );
            }

            // Recovery lives here for the whole run. After the splash, open the site as soon as it
            // answers. Whenever the window is on the Retry page and the site answers again, go back
            // to the site. It never navigates away from a normal site page. Checked every few seconds.
            let w = win.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(SPLASH_MS));
                loop {
                    // No saved email yet: ask for it before the site is ever opened.
                    if device::current().is_none() {
                        if !is_on_local_page(&w, "/firstrun.html") {
                            let _ = w.navigate(firstrun_url(cfg!(windows), false));
                        }
                        std::thread::sleep(Duration::from_millis(RECHECK_MS));
                        continue;
                    }
                    let on_retry = is_on_offline_page(&w);
                    if !OPENED.load(Ordering::Relaxed) {
                        if online() {
                            if let Ok(u) = Url::parse(START_URL) {
                                if w.navigate(u).is_ok() {
                                    OPENED.store(true, Ordering::Relaxed);
                                }
                            }
                        } else if !on_retry {
                            go_offline(&w, "loop");
                        }
                    } else if on_retry && online() && !loadfail::is_shown() {
                        // Not while the Retry page is showing because a load failed with the network up:
                        // then only a click on Retry goes back (no automatic loop).
                        if let Ok(u) = Url::parse(START_URL) {
                            let _ = w.navigate(u);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(RECHECK_MS));
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building ESP Tracker")
        .run(|_app, event| {
            if let RunEvent::Exit = event {
                cleanup_run_dir();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_url_is_fixed_and_local() {
        let win = offline_url(true);
        assert_eq!(win.as_str(), "http://tauri.localhost/offline.html");
        assert!(is_local_page(&win) && is_allowed(&win));
        let other = offline_url(false);
        assert_eq!(other.as_str(), "tauri://localhost/offline.html");
        assert!(is_local_page(&other) && is_allowed(&other));
        assert_eq!(other.path(), "/offline.html");
    }

    #[test]
    fn start_url_is_the_login_page() {
        let u = Url::parse(START_URL).unwrap();
        assert!(is_allowed(&u));
        assert!(device::is_login_get("GET", START_URL));
        assert!(START_URL.starts_with(APP_URL));
    }

    #[test]
    fn email_page_urls_are_local() {
        for w in [true, false] {
            for change in [true, false] {
                let u = firstrun_url(w, change);
                assert!(is_local_page(&u) && is_allowed(&u));
                assert_eq!(u.path(), "/firstrun.html");
                assert_eq!(u.query().is_some(), change);
            }
        }
    }
}
