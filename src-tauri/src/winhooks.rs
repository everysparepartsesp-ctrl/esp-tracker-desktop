//! Windows-only WebView2 hooks, all through native events (no script is injected into any page):
//! 1. the device-email header on the document-load GET of /login only (also when /login is
//!    reached by a redirect: that navigation is replayed once as a GET carrying the header),
//! 2. a native right-click menu filter,
//! 3. the Ctrl+Shift+E shortcut that opens the "change email" page.
//! A hook that cannot be attached is logged and skipped; the header hook fails closed (no header).

use std::sync::{Arc, Mutex};
use tauri::Manager;
use std::time::Instant;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, ContextMenuRequestedEventHandler,
    NavigationStartingEventHandler, WebResourceRequestedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};

const VK_E: u32 = 0x45;

/// When the last redirect replay happened (loop guard).
static LAST_REPLAY: Mutex<Option<Instant>> = Mutex::new(None);

/// Menu entries kept on editable targets: an allowlist of exact WebView2 names.
/// Anything else, including unknown names, is dropped.
fn menu_item_allowed(name: &str) -> bool {
    matches!(name, "cut" | "copy" | "paste" | "selectAll")
}

pub fn attach(win: &tauri::WebviewWindow, on_change: Arc<dyn Fn() + Send + Sync>) {
    let app = win.app_handle().clone();
    let r = win.with_webview(move |wv| unsafe {
        if let Err(e) = install(&wv.controller(), on_change, app) {
            eprintln!("webview hooks failed: {e}");
        }
    });
    if r.is_err() {
        eprintln!("webview hooks unavailable");
    }
}

unsafe fn install(
    controller: &ICoreWebView2Controller,
    on_change: Arc<dyn Fn() + Send + Sync>,
    app: tauri::AppHandle,
) -> windows::core::Result<()> {
    unsafe {
        let core = controller.CoreWebView2()?;
        let mut token = 0i64;

        // 0. Access session cookie keep (restore before the first navigation). A failure only
        //    means the PIN is asked again.
        if crate::winsession::install(&core, &app).is_err() {
            eprintln!("session keep unavailable");
        }

        // 1. Device-email header: exact /login URL, documents only, then re-checked in the handler.
        //    Needs the request-source-kinds filter; without it no header is sent (fail closed).
        match core.cast::<ICoreWebView2_22>() {
            Ok(w22) => {
                for f in [
                    format!("https://{}/login", crate::APP_HOST),
                    format!("https://{}/login?*", crate::APP_HOST),
                ] {
                    w22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                        &HSTRING::from(f),
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
                        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
                    )?;
                }
                core.add_WebResourceRequested(
                    &WebResourceRequestedEventHandler::create(Box::new(|_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let req = args.Request()?;
                        let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                        args.ResourceContext(&mut ctx)?;
                        let mut m = PWSTR::null();
                        req.Method(&mut m)?;
                        let method = take_pwstr(m);
                        let mut u = PWSTR::null();
                        req.Uri(&mut u)?;
                        let uri = take_pwstr(u);
                        if ctx != COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                            || !crate::device::is_login_get(&method, &uri)
                        {
                            return Ok(());
                        }
                        if let Some(email) = crate::device::current() {
                            if crate::device::valid_email(&email) {
                                req.Headers()?.SetHeader(
                                    &HSTRING::from(crate::device::HEADER_NAME),
                                    &HSTRING::from(email),
                                )?;
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;

                // 1b. A redirected navigation does not reach the handler above. When a redirect lands
                //     on the exact app-host /login without the header, cancel it and navigate again
                //     with a GET that carries the header. Never logged, once per 5 seconds.
                core.add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(|sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let mut redirected = BOOL::default();
                        args.IsRedirected(&mut redirected)?;
                        if !redirected.as_bool() {
                            return Ok(());
                        }
                        let mut u = PWSTR::null();
                        args.Uri(&mut u)?;
                        let uri = take_pwstr(u);
                        let mut has = BOOL::default();
                        args.RequestHeaders()?
                            .Contains(&HSTRING::from(crate::device::HEADER_NAME), &mut has)?;
                        if !crate::device::needs_login_replay(true, &uri, has.as_bool()) {
                            return Ok(());
                        }
                        let Some(email) = crate::device::current().filter(|e| crate::device::valid_email(e))
                        else {
                            return Ok(());
                        };
                        {
                            let Ok(mut last) = LAST_REPLAY.lock() else {
                                return Ok(());
                            };
                            let now = Instant::now();
                            if !crate::device::replay_allowed(*last, now) {
                                return Ok(());
                            }
                            *last = Some(now);
                        }
                        let w2 = sender.cast::<ICoreWebView2_2>()?;
                        let env = w2.Environment()?.cast::<ICoreWebView2Environment2>()?;
                        let request = env.CreateWebResourceRequest(
                            &HSTRING::from(uri),
                            &HSTRING::from("GET"),
                            None,
                            &HSTRING::from(format!("{}: {}\r\n", crate::device::HEADER_NAME, email)),
                        )?;
                        args.SetCancel(true)?;
                        if w2.NavigateWithWebResourceRequest(&request).is_err() {
                            eprintln!("login replay failed");
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }
            Err(_) => eprintln!("device header unavailable"),
        }

        // 2. Native right-click menu: editable targets keep Cut, Copy, Paste, Select all only;
        //    everywhere else no menu at all.
        match core.cast::<ICoreWebView2_11>() {
            Ok(w11) => {
                w11.add_ContextMenuRequested(
                    &ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut editable = BOOL::default();
                        args.ContextMenuTarget()?.IsEditable(&mut editable)?;
                        if !editable.as_bool() {
                            args.SetHandled(true)?;
                            return Ok(());
                        }
                        let items = args.MenuItems()?;
                        let mut count = 0u32;
                        items.Count(&mut count)?;
                        let mut i = count;
                        while i > 0 {
                            i -= 1;
                            let item = items.GetValueAtIndex(i)?;
                            let mut n = PWSTR::null();
                            item.Name(&mut n)?;
                            if !menu_item_allowed(&take_pwstr(n)) {
                                items.RemoveValueAtIndex(i)?;
                            }
                        }
                        items.Count(&mut count)?;
                        if count == 0 {
                            args.SetHandled(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            }
            Err(_) => eprintln!("context menu filter unavailable"),
        }

        // 3. Ctrl+Shift+E opens the "change email" page. Other accelerators (Ctrl+P, Ctrl+C,
        //    Ctrl+V ...) are left alone.
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
                args.KeyEventKind(&mut kind)?;
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && vk == VK_E
                    && GetKeyState(VK_CONTROL.0 as i32) < 0
                    && GetKeyState(VK_SHIFT.0 as i32) < 0
                {
                    args.SetHandled(true)?;
                    on_change();
                }
                Ok(())
            })),
            &mut token,
        )?;
        Ok(())
    }
}
