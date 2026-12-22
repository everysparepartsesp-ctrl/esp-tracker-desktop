//! Device email: validation, storage and the single IPC command.
//! The address is kept in its own file in the per-user config folder (%APPDATA% on Windows),
//! never in the per-launch profile folder. It is never logged or echoed.

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{AppHandle, Manager, Url, Webview};

/// Name of the request header. One constant, one-line change if the web side renames it.
pub const HEADER_NAME: &str = "X-ESP-Device-Email";
const FILE_NAME: &str = "device-email.txt";

static EMAIL: Mutex<Option<String>> = Mutex::new(None);

/// A single ASCII address, at most 254 characters, dot-atom form, a domain with at least one dot
/// (the same shape PHP's FILTER_VALIDATE_EMAIL accepts). No spaces, quotes or control characters.
pub fn valid_email(s: &str) -> bool {
    if s.is_empty() || s.len() > 254 || !s.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return false;
    }
    let mut parts = s.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if local.is_empty() || local.len() > 64 || local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return false;
    }
    let local_ok = local
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b));
    if !local_ok || domain.len() > 253 || !domain.contains('.') {
        return false;
    }
    domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// The saved address, if any.
pub fn current() -> Option<String> {
    EMAIL.lock().ok().and_then(|g| g.clone())
}

fn file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .config_dir()
        .ok()
        .map(|d| d.join(&app.config().identifier).join(FILE_NAME))
}

/// Read the saved address at start-up. A missing or invalid file means "ask again".
pub fn load(app: &AppHandle) {
    let saved = file_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| valid_email(s));
    if let Ok(mut g) = EMAIL.lock() {
        *g = saved;
    }
}

fn write_file(app: &AppHandle, email: &str) -> std::io::Result<()> {
    let path = file_path(app).ok_or_else(|| std::io::Error::other("no config folder"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, email)?;
    std::fs::rename(&tmp, &path)
}

/// True for a document-load GET of exactly https://<APP_HOST>/login (any query), nothing else.
pub fn is_login_get(method: &str, uri: &str) -> bool {
    if !method.eq_ignore_ascii_case("GET") {
        return false;
    }
    let Ok(u) = Url::parse(uri) else {
        return false;
    };
    u.scheme() == "https"
        && u.host_str().map(|h| h.eq_ignore_ascii_case(crate::APP_HOST)).unwrap_or(false)
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
        && u.path() == "/login"
}

/// A redirected navigation to /login that has no device header yet must be replayed once as a
/// GET that carries it. Only the exact app-host /login qualifies; nothing else is ever replayed.
pub fn needs_login_replay(is_redirected: bool, uri: &str, has_header: bool) -> bool {
    is_redirected && !has_header && is_login_get("GET", uri)
}

/// Loop guard: at most one replay in any 5 seconds.
pub fn replay_allowed(last: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    last.map_or(true, |t| now.saturating_duration_since(t) >= std::time::Duration::from_secs(5))
}

/// Called by the first-run page only. Validated here; the answer never contains the address.
#[tauri::command]
pub fn save_device_email(app: AppHandle, webview: Webview, email: String) -> Result<(), String> {
    // Defence in depth on top of the capability: bundled pages only.
    let local = webview.url().map(|u| crate::is_local_page(&u)).unwrap_or(false);
    if !local {
        return Err("not allowed".into());
    }
    let email = email.trim().to_string();
    if !valid_email(&email) {
        return Err("invalid".into());
    }
    if write_file(&app, &email).is_err() {
        eprintln!("email file not saved");
        return Err("not saved".into());
    }
    if let Ok(mut g) = EMAIL.lock() {
        *g = Some(email);
    }
    crate::after_email_saved(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_rules() {
        assert!(valid_email("a.b+c@example.co.in"));
        for bad in ["", "a", "a@b", "a@@b.com", "a b@x.com", "a@x.com\r\nX: y", "\"a\"@x.com", ".a@x.com", "a..b@x.com", "a@-x.com", "a@x_y.com", "a@x.com,b@x.com", "é@x.com"] {
            assert!(!valid_email(bad), "{bad:?}");
        }
        assert!(!valid_email(&format!("{}@x.com", "a".repeat(65))));
        assert!(!valid_email(&format!("a@{}.com", "b".repeat(250))));
    }

    #[test]
    fn redirect_to_login_is_replayed_once() {
        let login = "https://ops.everyspareparts.com/login";
        // The fresh-start chain ends in a redirect to /login with no header: replay it.
        assert!(needs_login_replay(true, login, false));
        // Not a redirect (the header hook already handles it), or the header is already there.
        assert!(!needs_login_replay(false, login, false));
        assert!(!needs_login_replay(true, login, true));
        // Never the Access host, another path, another scheme or port, or the plain site root.
        for other in [
            "https://access.example.com/login",
            "https://ops.everyspareparts.com/",
            "https://ops.everyspareparts.com/login/x",
            "http://ops.everyspareparts.com/login",
            "https://ops.everyspareparts.com:8443/login",
        ] {
            assert!(!needs_login_replay(true, other, false), "{other}");
        }
        // Loop guard.
        let t0 = std::time::Instant::now();
        assert!(replay_allowed(None, t0));
        assert!(!replay_allowed(Some(t0), t0));
        assert!(!replay_allowed(Some(t0), t0 + std::time::Duration::from_secs(4)));
        assert!(replay_allowed(Some(t0), t0 + std::time::Duration::from_secs(5)));
    }

    #[test]
    fn login_get_only() {
        assert!(is_login_get("GET", "https://ops.everyspareparts.com/login"));
        assert!(is_login_get("get", "https://ops.everyspareparts.com/login?next=%2F"));
        assert!(!is_login_get("POST", "https://ops.everyspareparts.com/login"));
        assert!(!is_login_get("GET", "https://ops.everyspareparts.com/login/x"));
        assert!(!is_login_get("GET", "https://ops.everyspareparts.com/loginx"));
        assert!(!is_login_get("GET", "http://ops.everyspareparts.com/login"));
        assert!(!is_login_get("GET", "https://access.example.com/login"));
        assert!(!is_login_get("GET", "https://ops.everyspareparts.com.evil.test/login"));
        assert!(!is_login_get("GET", "https://ops.everyspareparts.com:8443/login"));
    }
}
