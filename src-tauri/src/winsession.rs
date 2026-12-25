//! Windows side of the Access session keep (rules and storage are in `session.rs`).
//! - Before the first navigation: restore the stored cookie through the WebView2 cookie manager,
//!   for the app host only, with its original expiry.
//! - After each top-level load on the app host: look at the app host's cookies, and save only the
//!   allowlisted one (or forget the stored one when it is gone).
//! - Log out (a document POST to /logout) ends the app session on the server and its Signed out page
//!   clears the WebView's cookies (Clear-Site-Data). When that page has loaded, only the kept
//!   CF_Authorization is put back (app host only, original expiry, never extended), so "Sign in
//!   again" does not ask for the PIN. The Access session itself is not logged out, and no
//!   Cloudflare page is ever opened.
//! Nothing here is logged except fixed, generic messages (never a cookie name, value or address).

use std::sync::atomic::{AtomicU64, Ordering};

use tauri::AppHandle;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, GetCookiesCompletedHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};

use crate::loadfail;
use crate::session::{self, Kept};

/// When Log out started (seconds since the epoch), 0 = not pending. Valid for 30 seconds.
static LOGOUT_AT: AtomicU64 = AtomicU64::new(0);

unsafe fn pw(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> windows::core::Result<String> {
    let mut p = PWSTR::null();
    f(&mut p)?;
    Ok(unsafe { take_pwstr(p) })
}

unsafe fn inject(cm: &ICoreWebView2CookieManager, k: &Kept) -> windows::core::Result<()> {
    unsafe {
        let c = cm.CreateCookie(
            &HSTRING::from(session::COOKIE_NAME),
            &HSTRING::from(k.value.as_str()),
            &HSTRING::from(crate::APP_HOST),
            &HSTRING::from("/"),
        )?;
        c.SetExpires(k.expires)?; // the original expiry, never extended
        c.SetIsHttpOnly(k.http_only)?;
        c.SetIsSecure(true)?;
        c.SetSameSite(COREWEBVIEW2_COOKIE_SAME_SITE_KIND(k.same_site))?;
        cm.AddOrUpdateCookie(&c)
    }
}

/// The allowlisted cookie in a GetCookies result, if any. Other cookies are never read past their name.
unsafe fn find_kept(list: Option<ICoreWebView2CookieList>) -> windows::core::Result<Option<Kept>> {
    let Some(list) = list else {
        return Ok(None);
    };
    unsafe {
        let mut n = 0u32;
        list.Count(&mut n)?;
        for i in 0..n {
            let c = list.GetValueAtIndex(i)?;
            if pw(|p| c.Name(p))? != session::COOKIE_NAME {
                continue;
            }
            let domain = pw(|p| c.Domain(p))?;
            let path = pw(|p| c.Path(p))?;
            let (mut secure, mut sess, mut http_only) = (BOOL::default(), BOOL::default(), BOOL::default());
            c.IsSecure(&mut secure)?;
            c.IsSession(&mut sess)?;
            c.IsHttpOnly(&mut http_only)?;
            let mut expires = 0f64;
            c.Expires(&mut expires)?;
            let mut ss = COREWEBVIEW2_COOKIE_SAME_SITE_KIND(0);
            c.SameSite(&mut ss)?;
            let value = pw(|p| c.Value(p))?;
            let found = session::keep_candidate(
                session::COOKIE_NAME,
                &domain,
                &path,
                secure.as_bool(),
                sess.as_bool(),
                &value,
                expires,
                http_only.as_bool(),
                ss.0,
                session::now(),
            );
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }
}

pub unsafe fn install(core: &ICoreWebView2, app: &AppHandle) -> windows::core::Result<()> {
    unsafe {
        let cm = core.cast::<ICoreWebView2_2>()?.CookieManager()?;

        // 1. Restore before anything navigates (the window shows a bundled page at this point).
        if let Some(k) = session::load_valid(app) {
            if inject(&cm, &k).is_err() {
                eprintln!("session not restored");
            } else {
                session::watch_arm(); // then see whether Cloudflare accepts or refuses it
                eprintln!("session restored");
            }
        }

        let mut token = 0i64;

        // 2. Log out is a document POST to /logout (a GET never logs out). Its own request filter,
        //    separate from the /login header filter, which ignores it.
        {
            core.AddWebResourceRequestedFilter(
                &HSTRING::from(format!("https://{}/logout", crate::APP_HOST)),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
            )?;
            core.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let req = args.Request()?;
                    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                    args.ResourceContext(&mut ctx)?;
                    let method = pw(|p| req.Method(p))?;
                    let uri = pw(|p| req.Uri(p))?;
                    if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && session::is_logout_post(&method, &uri) {
                        // Only note it. The kept cookie stays kept (stored copy and file untouched).
                        LOGOUT_AT.store((session::now() as u64).max(1), Ordering::Relaxed);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        // 2b. Remember, per navigation id, whether that navigation was aimed at the app host (the
        //     load failure rule needs it; the error page's own address is not relied on).
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let mut id = 0u64;
                    args.NavigationId(&mut id)?;
                    loadfail::start_nav(id, &pw(|p| args.Uri(p))?);
                }
                Ok(())
            })),
            &mut token,
        )?;

        // 3. After a top-level load on the app host: finish a pending Log out, or look at the cookies.
        {
            let app = app.clone();
            core.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
                    let Some(sender) = sender else {
                        return Ok(());
                    };
                    let src = pw(|p| sender.Source(p))?;
                    // Only a successful load counts as having reached a page; a failed one is "other".
                    let mut ok = BOOL::default();
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
                    let mut http: Option<i32> = None; // None = could not be read
                    let mut nav_id = 0u64;
                    if let Some(a) = args {
                        let _ = a.NavigationId(&mut nav_id);
                        let _ = a.IsSuccess(&mut ok);
                        let _ = a.WebErrorStatus(&mut status);
                        let mut code = 0i32;
                        if let Ok(a2) = a.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                            if a2.HttpStatusCode(&mut code).is_ok() {
                                http = Some(code);
                            }
                        }
                    }
                    let ok = ok.as_bool();
                    let seen = if ok { session::classify(&src) } else { session::Seen::Other };
                    match session::watch_on_load(seen) {
                        session::Outcome::Refused => {
                            // The restored cookie was refused (the PIN page came up): delete the file,
                            // never save that value again, and remove the stale copy from this
                            // profile so it cannot sit next to the new one.
                            session::forget(&app);
                            if let Ok(cm) = sender.cast::<ICoreWebView2_2>().and_then(|w| w.CookieManager()) {
                                let _ = cm.DeleteCookiesWithDomainAndPath(
                                    &HSTRING::from(session::COOKIE_NAME),
                                    &HSTRING::from(crate::APP_HOST),
                                    &HSTRING::from("/"),
                                );
                            }
                            eprintln!("session refused, file removed");
                            return Ok(());
                        }
                        session::Outcome::Accepted => eprintln!("session accepted"),
                        session::Outcome::Nothing => {}
                    }
                    if !ok {
                        // A failed load never touches the session (no save, no delete). When the
                        // connection itself failed on the app host, show our Retry page; nothing is
                        // resent. A pending Log out is left alone.
                        let pending = session::within(
                            LOGOUT_AT.load(Ordering::Relaxed),
                            session::now(),
                            session::LOGOUT_WINDOW_SECS,
                        );
                        // The target is looked up by this load's own navigation id; an unknown id acts on nothing.
                        let to_app = loadfail::nav_target_is_app(nav_id);
                        if let Some(name) = loadfail::decide(false, to_app == Some(true), status.0, http, pending) {
                            eprintln!("load failed: {name}");
                            crate::show_load_failed(&app, nav_id);
                        } else if to_app == Some(true) {
                            // A failed main load on the app host that is not acted on: say which kind
                            // and whether an HTTP answer arrived (fixed words only).
                            eprintln!(
                                "load failed, not handled: {} ({})",
                                loadfail::status_name(status.0),
                                loadfail::answer_word(http)
                            );
                        }
                        return Ok(());
                    }
                    if !session::is_on_app_host(&src) {
                        return Ok(());
                    }
                    let at = LOGOUT_AT.swap(0, Ordering::Relaxed);
                    if session::within(at, session::now(), session::LOGOUT_WINDOW_SECS) {
                        // The Signed out page has loaded and its Clear-Site-Data removed the cookies:
                        // put back only the kept one, with its original expiry. This page's cookies
                        // are not looked at (the wiped state must not delete the kept file).
                        if let Some(k) = session::kept_for_reinject(&app) {
                            let put_back = sender
                                .cast::<ICoreWebView2_2>()
                                .and_then(|w| w.CookieManager())
                                .and_then(|cm| inject(&cm, &k));
                            if put_back.is_err() {
                                eprintln!("session not restored");
                            }
                        }
                        return Ok(());
                    }
                    let app = app.clone();
                    let cm = sender.cast::<ICoreWebView2_2>()?.CookieManager()?;
                    cm.GetCookies(
                        &HSTRING::from(format!("https://{}/", crate::APP_HOST)),
                        &GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
                            hr?;
                            let found = find_kept(list)?;
                            match found {
                                Some(k) => session::remember(&app, &k),
                                None => session::forget(&app),
                            }
                            Ok(())
                        })),
                    )?;
                    Ok(())
                })),
                &mut token,
            )?;
        }
        Ok(())
    }
}
