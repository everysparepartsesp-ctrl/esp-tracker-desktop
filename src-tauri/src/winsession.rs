//! Windows side of the Access session keep (rules and storage are in `session.rs`).
//! - Before the first navigation: restore the stored cookie through the WebView2 cookie manager,
//!   for the app host only, with its original expiry.
//! - After each top-level load on the app host: look at the app host's cookies, and save only the
//!   allowlisted one (or forget the stored one when it is gone).
//! - When the app's logout (a document POST to /logout) is sent: delete the stored cookie at once and, once the
//!   logout has completed, end the Access session (/cdn-cgi/access/logout on the app host).
//! Nothing here is logged except fixed, generic messages (never a cookie name, value or address).

use std::sync::atomic::{AtomicU64, Ordering};

use tauri::AppHandle;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, GetCookiesCompletedHandler, NavigationCompletedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};

use crate::session::{self, Kept};

/// When Log out started (seconds since the epoch), 0 = not pending. Valid for 30 seconds.
static LOGOUT_AT: AtomicU64 = AtomicU64::new(0);
const LOGOUT_WINDOW_SECS: f64 = 30.0;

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

/// End the Access session. The Signed out page's Clear-Site-Data has already removed the cookie, and
/// Cloudflare needs it to revoke the session, so put back the value kept at the logout POST (app
/// host only, original expiry, from the one memory slot), then go to the Access logout on the app
/// host. If anything about the cookie fails, still go to the Access logout.
unsafe fn finish_logout(w: &ICoreWebView2) {
    unsafe {
        let url = HSTRING::from(session::access_logout_url());
        let kept = session::slot_take(); // the slot is empty from here on
        let prepared = (|| -> windows::core::Result<()> {
            let Some(k) = kept else {
                return Err(windows::core::Error::empty());
            };
            let cm = w.cast::<ICoreWebView2_2>()?.CookieManager()?;
            inject(&cm, &k)?;
            // GetCookies completes after the cookie above is in place; navigate from there.
            let w2 = w.clone();
            let url2 = url.clone();
            cm.GetCookies(
                &HSTRING::from(format!("https://{}/", crate::APP_HOST)),
                &GetCookiesCompletedHandler::create(Box::new(move |_, _| {
                    let _ = w2.Navigate(&url2);
                    Ok(())
                })),
            )
        })();
        if prepared.is_err() {
            let _ = w.Navigate(&url);
        }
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
        //    separate from the /login header filter, which ignores it. Forget the stored cookie
        //    right away; the Access logout follows once the Signed out page has loaded.
        {
            let app = app.clone();
            let cm = cm.clone();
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
                        LOGOUT_AT.store(session::now() as u64, Ordering::Relaxed);
                        session::forget(&app);
                        // Also block the LIVE value, so a late cookie callback cannot save it again.
                        let app = app.clone();
                        cm.GetCookies(
                            &HSTRING::from(format!("https://{}/", crate::APP_HOST)),
                            &GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
                                hr?;
                                if let Some(k) = find_kept(list)? {
                                    session::revoke(&app, &k.value);
                                    session::slot_put(k); // for the Access logout only
                                }
                                Ok(())
                            })),
                        )?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        // 3. After a top-level load on the app host: finish a pending Log out, or look at the cookies.
        {
            let app = app.clone();
            core.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |sender, _| {
                    let Some(sender) = sender else {
                        return Ok(());
                    };
                    let src = pw(|p| sender.Source(p))?;
                    match session::watch_on_load(session::classify(&src)) {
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
                    if !session::is_on_app_host(&src) {
                        return Ok(());
                    }
                    let at = LOGOUT_AT.swap(0, Ordering::Relaxed);
                    if at != 0 && session::now() - (at as f64) <= LOGOUT_WINDOW_SECS {
                        finish_logout(&sender);
                        return Ok(());
                    }
                    session::slot_drop(); // nothing pending: no value may linger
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
