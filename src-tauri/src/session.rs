//! Keeps ONE cookie across launches: the Cloudflare Access session cookie `CF_Authorization` of
//! exactly the app host, so the PIN is not asked on every launch.
//!
//! Rules (all enforced here, and unit tested):
//! - Allowlist of one: that cookie name, exactly the app host, path "/", Secure, not a session cookie.
//!   The Laravel session, XSRF and remember cookies, and anything of the Access team host, are never kept.
//! - Stored encrypted with DPAPI (current Windows user) in the user's app-data folder, in its own file.
//!   Never logged, never echoed. A file that cannot be decrypted or parsed is deleted.
//! - Never extended: it is restored only while it has not expired, with its original expiry.
//! - Log out deletes it. A per-machine switch file turns the whole feature off (default on).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Manager, Url};

pub const COOKIE_NAME: &str = "CF_Authorization";
/// The app's own logout route (one constant): POST /logout answers 200 with the Signed out page.
pub const LOGOUT_PATH: &str = "/logout";
/// Cloudflare Access logout, on the app host.
pub const ACCESS_LOGOUT_PATH: &str = "/cdn-cgi/access/logout";
const FILE_NAME: &str = "access-session.bin";
/// A machine-wide off switch: if this file exists in %ProgramData%\<identifier>\, nothing is kept.
const OFF_SWITCH: &str = "keep-session.off";
const MAX_VALUE: usize = 8192;

/// The kept cookie. No `Debug`/`Display` on purpose: it must never end up in a log.
#[derive(Clone, PartialEq)]
pub struct Kept {
    pub value: String,
    /// Original expiry, seconds since the Unix epoch.
    pub expires: f64,
    pub http_only: bool,
    /// WebView2 SameSite kind as stored (0 = none, 1 = lax, 2 = strict).
    pub same_site: i32,
}

static STORED: Mutex<Option<Kept>> = Mutex::new(None);
/// Value of the cookie that was live when Log out started; it is never saved again.
static REVOKED: Mutex<Option<String>> = Mutex::new(None);

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn valid_value(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= MAX_VALUE
        && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~+/=".contains(&b))
}

/// The allowlist. Returns the cookie to keep, or None for anything else (including expired).
#[allow(clippy::too_many_arguments)]
pub fn keep_candidate(
    name: &str,
    domain: &str,
    path: &str,
    secure: bool,
    is_session: bool,
    value: &str,
    expires: f64,
    http_only: bool,
    same_site: i32,
    now: f64,
) -> Option<Kept> {
    let host = crate::APP_HOST;
    let domain_ok = domain.eq_ignore_ascii_case(host)
        || domain.strip_prefix('.').map(|d| d.eq_ignore_ascii_case(host)).unwrap_or(false);
    if name != COOKIE_NAME
        || !domain_ok
        || path != "/"
        || !secure
        || is_session
        || !valid_value(value)
        || !expires.is_finite()
        || expires <= now
        || !(0..=2).contains(&same_site)
    {
        return None;
    }
    Some(Kept { value: value.to_string(), expires, http_only, same_site })
}

pub fn encode(k: &Kept) -> Vec<u8> {
    format!("v1\n{}\n{}\n{}\n{}", k.value, k.expires, k.http_only as u8, k.same_site).into_bytes()
}

/// Strict parser; anything unexpected is None (and the file is then deleted).
pub fn decode(bytes: &[u8]) -> Option<Kept> {
    let s = std::str::from_utf8(bytes).ok()?;
    let mut it = s.split('\n');
    let (v, value, exp, ho, ss) = (it.next()?, it.next()?, it.next()?, it.next()?, it.next()?);
    if v != "v1" || it.next().is_some() || !valid_value(value) {
        return None;
    }
    let expires: f64 = exp.parse().ok()?;
    let http_only = match ho {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let same_site: i32 = ss.parse().ok()?;
    if !expires.is_finite() || !(0..=2).contains(&same_site) {
        return None;
    }
    Some(Kept { value: value.to_string(), expires, http_only, same_site })
}

/// True while the cookie has not expired.
pub fn usable(k: &Kept, now: f64) -> bool {
    k.expires.is_finite() && k.expires > now
}

/// True for a navigation to exactly the app host's logout route.
pub fn is_logout_start(uri: &str) -> bool {
    let Ok(u) = Url::parse(uri) else {
        return false;
    };
    u.scheme() == "https"
        && u.host_str().map(|h| h.eq_ignore_ascii_case(crate::APP_HOST)).unwrap_or(false)
        && u.port().is_none()
        && u.path() == LOGOUT_PATH
}

/// Log out is a POST to /logout; a GET never logs out and never triggers anything here.
pub fn is_logout_post(method: &str, uri: &str) -> bool {
    method.eq_ignore_ascii_case("POST") && is_logout_start(uri)
}

pub fn access_logout_url() -> String {
    format!("https://{}{}", crate::APP_HOST, ACCESS_LOGOUT_PATH)
}

/// True for an https URL on exactly the app host.
pub fn is_on_app_host(uri: &str) -> bool {
    Url::parse(uri)
        .map(|u| {
            u.scheme() == "https"
                && u.host_str().map(|h| h.eq_ignore_ascii_case(crate::APP_HOST)).unwrap_or(false)
        })
        .unwrap_or(false)
}

// ---- files -------------------------------------------------------------------------------------

fn file_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().config_dir().ok().map(|d| d.join(&app.config().identifier).join(FILE_NAME))
}

fn off_switch_path(app: &AppHandle) -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join(&app.config().identifier).join(OFF_SWITCH))
}

/// The feature is on unless the off-switch file exists.
fn enabled_at(off_switch: Option<&Path>) -> bool {
    !off_switch.map(|p| p.exists()).unwrap_or(false)
}

/// The feature is on unless an administrator created the off-switch file on this PC.
pub fn enabled(app: &AppHandle) -> bool {
    enabled_at(off_switch_path(app).as_deref())
}

fn delete_at(file: &Path) {
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_file(file.with_extension("tmp"));
}

fn delete_files(app: &AppHandle) {
    if let Some(p) = file_path(app) {
        delete_at(&p);
    }
}

/// How long the one logout slot may live.
pub const SLOT_TTL_SECS: f64 = 30.0;

/// One in-memory slot that carries the live cookie from the logout POST to the Access logout
/// (the page's Clear-Site-Data wipes the cookie in between). Memory only: never written to a file,
/// never logged. One value at most; it is dropped on use, after the TTL, or when the window closes.
pub struct Slot(Option<(Kept, f64)>);

impl Slot {
    pub const fn new() -> Self {
        Slot(None)
    }
    /// Replaces whatever was there.
    pub fn put(&mut self, k: Kept, now: f64) {
        self.0 = Some((k, now));
    }
    /// Always empties the slot. Returns the value only within the TTL and before its expiry.
    pub fn take(&mut self, now: f64) -> Option<Kept> {
        let (k, at) = self.0.take()?;
        (now >= at && now - at <= SLOT_TTL_SECS && usable(&k, now)).then_some(k)
    }
    pub fn drop_it(&mut self) {
        self.0 = None;
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

static SLOT: Mutex<Slot> = Mutex::new(Slot::new());

/// Logout POST: keep the live cookie for the Access logout (single slot).
pub fn slot_put(k: Kept) {
    if let Ok(mut g) = SLOT.lock() {
        g.put(k, now());
    }
}
/// Takes the value out (the slot is empty afterwards, whatever the result).
pub fn slot_take() -> Option<Kept> {
    SLOT.lock().ok().and_then(|mut g| g.take(now()))
}
pub fn slot_drop() {
    if let Ok(mut g) = SLOT.lock() {
        g.drop_it();
    }
}

/// What a finished top-level load was, for the restore check.
#[derive(Clone, Copy, PartialEq)]
pub enum Seen {
    App,
    Access,
    Other,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Outcome {
    Accepted,
    Refused,
    Nothing,
}

/// After a restore, the first load that is on the app host means Cloudflare accepted the cookie; the
/// first load on the Access (PIN) host means it was refused. Bundled pages and others are ignored.
pub struct Watch(bool);

impl Watch {
    pub const fn new() -> Self {
        Watch(false)
    }
    pub fn arm(&mut self) {
        self.0 = true;
    }
    pub fn on_load(&mut self, seen: Seen) -> Outcome {
        if !self.0 {
            return Outcome::Nothing;
        }
        match seen {
            Seen::App => {
                self.0 = false;
                Outcome::Accepted
            }
            Seen::Access => {
                self.0 = false;
                Outcome::Refused
            }
            Seen::Other => Outcome::Nothing,
        }
    }
}

static WATCH: Mutex<Watch> = Mutex::new(Watch::new());

pub fn watch_arm() {
    if let Ok(mut w) = WATCH.lock() {
        w.arm();
    }
}
pub fn watch_on_load(seen: Seen) -> Outcome {
    WATCH.lock().map(|mut w| w.on_load(seen)).unwrap_or(Outcome::Nothing)
}

pub fn classify(uri: &str) -> Seen {
    if is_on_app_host(uri) {
        return Seen::App;
    }
    let on_access = Url::parse(uri)
        .map(|u| u.scheme() == "https" && u.host_str().map(|h| h.eq_ignore_ascii_case(crate::ACCESS_HOST)).unwrap_or(false))
        .unwrap_or(false);
    if on_access {
        Seen::Access
    } else {
        Seen::Other
    }
}

/// A value may be saved unless Log out revoked it or it is already what is stored.
fn may_save(revoked: Option<&str>, stored: Option<&Kept>, k: &Kept) -> bool {
    revoked != Some(k.value.as_str()) && stored != Some(k)
}

/// Forget everything: the file and the in-memory copy. The live value (if any) is never saved again.
pub fn forget(app: &AppHandle) {
    delete_files(app);
    let old = STORED.lock().ok().and_then(|mut g| g.take());
    if let Some(k) = old {
        if let Ok(mut r) = REVOKED.lock() {
            *r = Some(k.value);
        }
    }
}

/// Log out: this value (the live cookie) is never saved again; also drops anything saved meanwhile.
pub fn revoke(app: &AppHandle, value: &str) {
    if let Ok(mut r) = REVOKED.lock() {
        *r = Some(value.to_string());
    }
    delete_files(app);
    if let Ok(mut g) = STORED.lock() {
        *g = None;
    }
}

type Crypt = fn(&[u8]) -> Option<Vec<u8>>;

/// Restore step on a given file: the cookie, if the feature is on, the file decrypts and parses, and
/// it has not expired. Anything else deletes the file and returns None. (Testable: no app handle.)
fn load_at(file: &Path, enabled: bool, now: f64, unprotect: Crypt) -> Option<Kept> {
    if !enabled {
        delete_at(file);
        return None;
    }
    let Ok(blob) = std::fs::read(file) else {
        return None; // no file: nothing to do
    };
    let kept = unprotect(&blob).and_then(|plain| decode(&plain)).filter(|k| usable(k, now));
    if kept.is_none() {
        delete_at(file);
    }
    kept
}

#[derive(Clone, Copy, PartialEq)]
enum Saved {
    Written,
    Skipped,
    Failed,
}

/// Save step on a given file. Off: deletes the file, writes nothing. Revoked or unchanged: skipped.
fn save_at(
    file: &Path,
    enabled: bool,
    revoked: Option<&str>,
    stored: Option<&Kept>,
    k: &Kept,
    protect: Crypt,
) -> Saved {
    if !enabled {
        delete_at(file);
        return Saved::Skipped;
    }
    if !may_save(revoked, stored, k) {
        return Saved::Skipped;
    }
    let Some(blob) = protect(&encode(k)) else {
        return Saved::Failed;
    };
    if let Some(dir) = file.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return Saved::Failed;
        }
    }
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, &blob).and_then(|_| std::fs::rename(&tmp, file)).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return Saved::Failed;
    }
    Saved::Written
}

/// At start-up: the stored cookie, if the feature is on, the file decrypts and parses, and it has not
/// expired. Anything else deletes the file and returns None.
pub fn load_valid(app: &AppHandle) -> Option<Kept> {
    let path = file_path(app)?;
    let kept = load_at(&path, enabled(app), now(), unprotect)?;
    if let Ok(mut g) = STORED.lock() {
        *g = Some(kept.clone());
    }
    Some(kept)
}

/// Save a cookie seen in the live profile. No-op when off, unchanged, or revoked by Log out.
pub fn remember(app: &AppHandle, k: &Kept) {
    let Some(path) = file_path(app) else {
        return;
    };
    let revoked = REVOKED.lock().ok().and_then(|g| g.clone());
    let Ok(stored) = STORED.lock().map(|g| g.clone()) else {
        return;
    };
    match save_at(&path, enabled(app), revoked.as_deref(), stored.as_ref(), k, protect) {
        Saved::Written => {
            if let Ok(mut g) = STORED.lock() {
                *g = Some(k.clone());
            }
            eprintln!("session saved");
        }
        Saved::Failed => eprintln!("session not kept"),
        Saved::Skipped => {}
    }
}

// ---- DPAPI (current Windows user) ----------------------------------------------------------------

#[cfg(windows)]
fn protect(plain: &[u8]) -> Option<Vec<u8>> {
    dpapi::protect(plain)
}
#[cfg(windows)]
fn unprotect(blob: &[u8]) -> Option<Vec<u8>> {
    dpapi::unprotect(blob)
}
// Without DPAPI nothing is stored at all (never in clear text).
#[cfg(not(windows))]
fn protect(_plain: &[u8]) -> Option<Vec<u8>> {
    None
}
#[cfg(not(windows))]
fn unprotect(_blob: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
mod dpapi {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    /// Binds the blob to this app; part of the DPAPI call, not a secret.
    const ENTROPY: &[u8] = b"esp-tracker-desktop/access-session/v1";

    fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 }
    }

    /// Copy the output out and free the system buffer.
    unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        unsafe {
            let v = if out.pbData.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec()
            };
            if !out.pbData.is_null() {
                let _ = LocalFree(Some(HLOCAL(out.pbData as *mut core::ffi::c_void)));
            }
            v
        }
    }

    /// Scope: the current Windows user only (no machine flag).
    pub fn protect(plain: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = blob(plain);
            let entropy = blob(ENTROPY);
            let mut out = CRYPT_INTEGER_BLOB::default();
            CryptProtectData(&input, PCWSTR::null(), Some(&entropy as *const _), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
                .ok()?;
            Some(take(out))
        }
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = blob(data);
            let entropy = blob(ENTROPY);
            let mut out = CRYPT_INTEGER_BLOB::default();
            CryptUnprotectData(&input, None, Some(&entropy as *const _), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
                .ok()?;
            Some(take(out))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_000_000.0;
    const HOST: &str = crate::APP_HOST;

    fn ok(name: &str, domain: &str) -> Option<Kept> {
        keep_candidate(name, domain, "/", true, false, "abc.def_ghi-1", NOW + 3600.0, true, 1, NOW)
    }

    #[test]
    fn only_the_access_cookie_of_the_app_host_is_kept() {
        assert!(ok("CF_Authorization", HOST).is_some());
        assert!(ok("CF_Authorization", &format!(".{HOST}")).is_some());
        for (n, d) in [
            ("laravel_session", HOST),
            ("XSRF-TOKEN", HOST),
            ("remember_web_abc", HOST),
            ("cf_authorization", HOST),
            ("CF_Authorization", "access.example.com"),
            ("CF_Authorization", "everyspareparts.com"),
            ("CF_Authorization", &format!("x.{HOST}")),
            ("CF_Authorization", &format!("{HOST}.evil.test")),
        ] {
            assert!(ok(n, d).is_none(), "{n} {d}");
        }
    }

    #[test]
    fn cookie_shape_rules() {
        let k = |path: &str, secure: bool, sess: bool, val: &str, exp: f64, ss: i32| {
            keep_candidate("CF_Authorization", HOST, path, secure, sess, val, exp, true, ss, NOW)
        };
        assert!(k("/", true, false, "a.b-c", NOW + 1.0, 0).is_some());
        assert!(k("/x", true, false, "a.b-c", NOW + 1.0, 0).is_none()); // other path
        assert!(k("/", false, false, "a.b-c", NOW + 1.0, 0).is_none()); // not Secure
        assert!(k("/", true, true, "a.b-c", NOW + 1.0, 0).is_none()); // session cookie: no expiry to honour
        assert!(k("/", true, false, "a b", NOW + 1.0, 0).is_none()); // bad characters
        assert!(k("/", true, false, "a;b", NOW + 1.0, 0).is_none());
        assert!(k("/", true, false, "", NOW + 1.0, 0).is_none());
        assert!(k("/", true, false, &"a".repeat(MAX_VALUE + 1), NOW + 1.0, 0).is_none());
        assert!(k("/", true, false, "a.b", NOW, 0).is_none()); // expired
        assert!(k("/", true, false, "a.b", f64::NAN, 0).is_none());
        assert!(k("/", true, false, "a.b", NOW + 1.0, 7).is_none());
    }

    #[test]
    fn file_round_trip_keeps_the_original_expiry() {
        let k = ok("CF_Authorization", HOST).unwrap();
        let back = decode(&encode(&k)).unwrap();
        assert!(back == k);
        assert!(back.expires == k.expires); // never extended
        assert!(usable(&back, NOW));
        assert!(!usable(&back, NOW + 3600.0)); // expired: not restored
        assert!(!usable(&back, NOW + 7200.0));
    }

    #[test]
    fn malformed_files_are_rejected() {
        for bad in [
            &b""[..],
            b"v2\nabc\n10.000\n1\n1",
            b"v1\nabc\n10.000\n1",
            b"v1\nabc\n10.000\n1\n1\nextra",
            b"v1\na b\n10.000\n1\n1",
            b"v1\nabc\nnan\n1\n1",
            b"v1\nabc\ninf\n1\n1",
            b"v1\nabc\n10.000\n2\n1",
            b"v1\nabc\n10.000\n1\n9",
            b"\xff\xfe",
        ] {
            assert!(decode(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn logout_slot_is_single_use_and_expires() {
        let k = ok("CF_Authorization", HOST).unwrap(); // expires NOW + 3600
        // use: first take returns it, the second finds nothing
        let mut s = Slot::new();
        s.put(k.clone(), NOW);
        assert!(s.take(NOW + 1.0).is_some());
        assert!(s.is_empty() && s.take(NOW + 1.0).is_none());
        // TTL: still there at 30 s, gone after; an expired take also empties it
        s.put(k.clone(), NOW);
        assert!(s.take(NOW + SLOT_TTL_SECS).is_some());
        s.put(k.clone(), NOW);
        assert!(s.take(NOW + SLOT_TTL_SECS + 0.5).is_none());
        assert!(s.is_empty());
        // the cookie itself expired: never handed back
        s.put(k.clone(), NOW + 3500.0);
        assert!(s.take(NOW + 3601.0).is_none());
        // one slot: a new value replaces the old one
        let mut k2 = k.clone();
        k2.value = "other.value".to_string();
        s.put(k.clone(), NOW);
        s.put(k2.clone(), NOW);
        assert!(s.take(NOW + 1.0).map(|x| x.value == "other.value").unwrap_or(false));
        // window close
        s.put(k, NOW);
        s.drop_it();
        assert!(s.is_empty() && s.take(NOW + 1.0).is_none());
    }

    #[test]
    fn a_revoked_value_is_never_saved_after_logout() {
        let k = ok("CF_Authorization", HOST).unwrap();
        // normal: not revoked, not stored -> saved (so access-session.bin may be created)
        assert!(may_save(None, None, &k));
        // after Log out the live value is revoked: refused, even when nothing is stored
        assert!(!may_save(Some(k.value.as_str()), None, &k));
        // the cookie put back for the Access logout is that same value: still refused
        assert!(!may_save(Some(k.value.as_str()), Some(&k), &k));
        // a new PIN login gives a new value: saved again
        let mut fresh = k.clone();
        fresh.value = "new.session".to_string();
        assert!(may_save(Some(k.value.as_str()), None, &fresh));
        // unchanged value is not rewritten
        assert!(!may_save(None, Some(&k), &k));
    }

    // ---- restore path: save, reopen, restore (fake reversible "encryption", real files) ----------

    fn fake_protect(plain: &[u8]) -> Option<Vec<u8>> {
        let mut v = b"FAKE".to_vec();
        v.extend(plain.iter().map(|b| b ^ 0x5a));
        Some(v)
    }
    fn fake_unprotect(blob: &[u8]) -> Option<Vec<u8>> {
        blob.strip_prefix(b"FAKE").map(|r| r.iter().map(|b| b ^ 0x5a).collect())
    }
    fn failing_protect(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// A fresh folder per test, removed at the end.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let d = std::env::temp_dir().join(format!("esp-session-test-{}-{name}-{t}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn file(&self) -> PathBuf {
            self.0.join("sub").join(FILE_NAME)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn save_then_reopen_restores_the_same_cookie_with_its_original_expiry() {
        let d = Dir::new("roundtrip");
        let k = ok("CF_Authorization", HOST).unwrap();
        assert!(save_at(&d.file(), true, None, None, &k, fake_protect) == Saved::Written);
        // the file is not readable text
        let raw = std::fs::read(d.file()).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains(&k.value));
        // "reopen": a fresh load, any time before the expiry
        let back = load_at(&d.file(), true, NOW + 60.0, fake_unprotect).expect("restored");
        assert!(back == k);
        assert!(back.expires == k.expires);
        // the file is kept for the next launch too
        assert!(d.file().exists());
        // an unchanged cookie is not rewritten
        assert!(save_at(&d.file(), true, None, Some(&k), &k, fake_protect) == Saved::Skipped);
    }

    #[test]
    fn expired_garbage_or_foreign_files_are_not_restored_and_are_removed() {
        let d = Dir::new("bad");
        let k = ok("CF_Authorization", HOST).unwrap();
        // expired
        assert!(save_at(&d.file(), true, None, None, &k, fake_protect) == Saved::Written);
        assert!(load_at(&d.file(), true, NOW + 3600.0, fake_unprotect).is_none());
        assert!(!d.file().exists());
        // not decryptable (another user, or damaged)
        std::fs::create_dir_all(d.file().parent().unwrap()).unwrap();
        std::fs::write(d.file(), b"not encrypted at all").unwrap();
        assert!(load_at(&d.file(), true, NOW, fake_unprotect).is_none());
        assert!(!d.file().exists());
        // decrypts but is not a valid payload
        std::fs::write(d.file(), fake_protect(b"v1\nbad value\n1\n1\n1").unwrap()).unwrap();
        assert!(load_at(&d.file(), true, NOW, fake_unprotect).is_none());
        assert!(!d.file().exists());
        // no file at all: nothing to restore, nothing created
        assert!(load_at(&d.file(), true, NOW, fake_unprotect).is_none());
        assert!(!d.file().exists());
    }

    #[test]
    fn a_refused_old_copy_is_removed_and_its_value_is_never_saved_again() {
        let d = Dir::new("refused");
        let old = ok("CF_Authorization", HOST).unwrap();
        assert!(save_at(&d.file(), true, None, None, &old, fake_protect) == Saved::Written);
        // start: the old copy is restored (and would be injected) ...
        assert!(load_at(&d.file(), true, NOW, fake_unprotect).is_some());
        // ... Cloudflare shows the PIN page: refused. The file goes, the value is revoked.
        delete_at(&d.file());
        assert!(!d.file().exists());
        assert!(save_at(&d.file(), true, Some(old.value.as_str()), None, &old, fake_protect) == Saved::Skipped);
        assert!(!d.file().exists()); // not created again
        // the new PIN sign-in gives a new value: saved, and restored on the next launch
        let mut fresh = old.clone();
        fresh.value = "fresh.after.pin".to_string();
        fresh.expires = NOW + 7200.0;
        assert!(save_at(&d.file(), true, Some(old.value.as_str()), None, &fresh, fake_protect) == Saved::Written);
        let back = load_at(&d.file(), true, NOW + 60.0, fake_unprotect).unwrap();
        assert!(back == fresh);
    }

    #[test]
    fn the_off_switch_stops_both_save_and_restore() {
        let d = Dir::new("off");
        let k = ok("CF_Authorization", HOST).unwrap();
        // the switch file itself
        let off = d.0.join("keep-session.off");
        assert!(enabled_at(Some(&off)));
        assert!(enabled_at(None));
        std::fs::write(&off, b"").unwrap();
        assert!(!enabled_at(Some(&off)));
        // save: nothing is written
        assert!(save_at(&d.file(), false, None, None, &k, fake_protect) == Saved::Skipped);
        assert!(!d.file().exists());
        // restore: nothing is restored, and a file left from before is deleted
        assert!(save_at(&d.file(), true, None, None, &k, fake_protect) == Saved::Written);
        assert!(load_at(&d.file(), false, NOW, fake_unprotect).is_none());
        assert!(!d.file().exists());
    }

    #[test]
    fn a_failed_encryption_writes_nothing() {
        let d = Dir::new("nocrypt");
        let k = ok("CF_Authorization", HOST).unwrap();
        assert!(save_at(&d.file(), true, None, None, &k, failing_protect) == Saved::Failed);
        assert!(!d.file().exists()); // never a clear-text fallback
    }

    #[test]
    fn a_refused_restore_is_noticed_once() {
        let mut w = Watch::new();
        // not armed (nothing restored): never anything to do
        assert!(w.on_load(Seen::Access) == Outcome::Nothing);
        // restored: the bundled splash and other pages do not decide
        w.arm();
        assert!(w.on_load(Seen::Other) == Outcome::Nothing);
        // the PIN host first: refused, and only once
        assert!(w.on_load(Seen::Access) == Outcome::Refused);
        assert!(w.on_load(Seen::Access) == Outcome::Nothing);
        // the app host first: accepted, and a later PIN page (for example Log out) is not "refused"
        w.arm();
        assert!(w.on_load(Seen::App) == Outcome::Accepted);
        assert!(w.on_load(Seen::Access) == Outcome::Nothing);
    }

    #[test]
    fn pages_are_classified_by_exact_host() {
        assert!(classify("https://ops.everyspareparts.com/login") == Seen::App);
        assert!(classify(&format!("https://{}/cdn-cgi/access/login/x", crate::ACCESS_HOST)) == Seen::Access);
        assert!(classify(&format!("http://{}/", crate::ACCESS_HOST)) == Seen::Other);
        assert!(classify("http://tauri.localhost/splash.html") == Seen::Other);
        assert!(classify("https://ops.everyspareparts.com.evil.test/") == Seen::Other);
    }

    #[test]
    fn logout_route_is_exact() {
        assert!(is_logout_start("https://ops.everyspareparts.com/logout"));
        assert!(!is_logout_start("https://ops.everyspareparts.com/logout/x"));
        assert!(!is_logout_start("https://ops.everyspareparts.com/login"));
        assert!(!is_logout_start("https://access.example.com/logout"));
        assert!(!is_logout_start("http://ops.everyspareparts.com/logout"));
        assert!(is_logout_post("POST", "https://ops.everyspareparts.com/logout"));
        assert!(is_logout_post("post", "https://ops.everyspareparts.com/logout"));
        assert!(!is_logout_post("GET", "https://ops.everyspareparts.com/logout"));
        assert!(!is_logout_post("POST", "https://ops.everyspareparts.com/login"));
        assert!(!is_logout_post("POST", "https://access.example.com/logout"));
        assert_eq!(access_logout_url(), "https://ops.everyspareparts.com/cdn-cgi/access/logout");
        assert!(is_on_app_host(&access_logout_url()));
        assert!(!is_on_app_host("https://access.example.com/x"));
    }
}
