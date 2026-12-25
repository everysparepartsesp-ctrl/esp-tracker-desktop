# QA test plan - ESP Tracker Windows app (run on a real Windows 10/11 PC)

Build under test: artifact `esp-tracker-desktop-windows` from the `desktop-windows` workflow (note the run number and file name in your report).
Use made-up data only. Use a test user that has Access permission. Record PASS / FAIL / NOT RUN per step, with a screenshot of every FAIL. Never write a PIN, cookie or token in the report.

Run **section 2 first**, and do the **email PIN login first**. Google sign-in is blocked by Google inside embedded webviews (`disallowed_useragent`); that is expected, not a bug. If Access offers Google, only note what you see; do not rely on it. If the Access login fails, stop and report.

## 1. Install
1. Run the `-setup.exe`. Expected: SmartScreen "More info -> Run anyway" (no certificate); no admin prompt.
2. Expected: installs; Desktop and Start menu shortcut "ESP Tracker" with the ESP logo icon.
3. Start from the shortcut. Expected: window title "ESP Tracker - Every Spare Parts"; splash with logo and "Connecting securely..." for about 2-3 s; no address bar, no tabs, no URL anywhere.
4. Start a second copy. Expected: the first window comes to the front; no second window.

## 2. Cloudflare Access login (highest risk)
1. After splash, the Access email screen appears **inside the app window** (no browser opens). PASS/FAIL.
2. Enter test email, request the PIN, enter it. Expected: lands on Quotes inside the same window, still no browser window.
3. Close the app (X). Start again. Expected: no PIN screen within 24 hours of the PIN (the kept Access cookie, see 2d); the app's own password and code **are** asked. If the app opens without password and code, FAIL. With the off switch (2d.7) the PIN is asked again.
4. **Nothing stays on the PC.** Look at file names, sizes and times only; never open a file. `<app id>` = `com.everyspareparts.esptracker`.
   1. Close the app. Delete `%LOCALAPPDATA%\<app id>\` completely, or check that it is absent.
   2. Launch, log in fully (Access PIN, then the app's own sign-in if shown), open 3 screens, then close the app with X.
   3. Wait 10 s, then run `Get-ChildItem -Recurse -Force "$env:LOCALAPPDATA\<app id>" | Select FullName,Length,LastWriteTime`.
   4. **PASS:** no `run-*` folder and no `EBWebView` folder remain. In particular there is no `Cookies`, `Cache`, `Code Cache`, `Local Storage`, `History`, `Login Data` or `blob_storage` anywhere. If the folder is absent, say so.
   5. Crash case: kill `ESP Tracker.exe` in Task Manager mid-session, then relaunch and close. After that, step 4 must PASS again.
   6. Run steps 2-4 twice. Each must PASS.
   Report the step 3 output (names, sizes, times), and the `LastWriteTime` of any leftovers.
5. Wrong PIN once. Expected: Access error stays in-app, retry works.
6. Note: did any step open Edge/Chrome? Which URL? (write the host only)

## 2b. Security checks
1. Press F12 and Ctrl+Shift+I. Expected: no DevTools open.
2. In the app, click a link to `http://example.com` (if one can be made). Expected: nothing loads in the app; at most the default browser opens `https` links.
3. Expected: nothing listens on a debugging port (QA lead may run `netstat -ano | findstr 9222`: no result).

## 2c. Device email (0.2.0, redirect fix 0.2.1)
Needs the web side (staging first, then production) that reads the header. Test with a made-up address.
1. **First run (new install) and first launch after an update from 0.1.x:** start the app. Expected: splash, then the page "Your work email". The site is **not** opened and the Access screen does not appear before the address is saved. PASS/FAIL.
2. Type `not an email`, press Save. Expected: a short error, nothing saved, still on this page. Also try `a@b`, an address with a space, and a very long one. All rejected.
3. Type a valid address, press Save. Expected: the site opens (login screen). Close and start the app again: the email page does **not** show again.
4. Press **Ctrl+Shift+E** on the first-run page before anything is saved: nothing changes (no Cancel button appears). Then, after saving, press **Ctrl+Shift+E** on the site. Expected: the email page opens with a Cancel button. Cancel returns to the site. Save a different address returns to the site. Ctrl+P, Ctrl+C and Ctrl+V still work as before.
5. File check: `%APPDATA%\com.everyspareparts.esptracker\device-email.txt` exists, contains only the address, and is **not** under `%LOCALAPPDATA%\com.everyspareparts.esptracker\run-*`. After closing the app the `run-*` folder is gone and the email file is still there.
6. **Header, checked on the server side (Dev-C or MD, staging log):** the header `X-ESP-Device-Email` is present on the document load `GET /login` (including when reached by a redirect from the Access screen) and **absent** on: the Access host, `POST /login`, any other path, images/scripts/XHR/fetch calls. **Fresh start (0.2.1, the app now opens `/login` directly):** close the app completely, start it again with an email saved and a signed-out site; the `/login` page must have the email pre-filled and locked, and the log must show the header exactly once on that load (no loop, no second request within 5 seconds). Repeat after Log out > Sign in again. If the header is missing or doubled, report it; do not widen the filter.
7. Uninstall the app (Settings -> Apps). Expected: the email file is gone. Update to a newer build instead: the file stays.
8. IPC (reviewed in the diff, not clicked): `src-tauri/capabilities/default.json` has no `remote` entry and lists only `allow-save-device-email`; `withGlobalTauri` is false.

## 2d. Kept Access session (0.2.2, kept across Log out in 0.2.4)

Needs a Windows PC, a real PIN login and a way to look at files. Use a normal user, not an admin session. The PIN is asked **at most once per 24 hours**; the 24 h count from the PIN.

1. **First PIN:** start the app (email already saved), sign in with the PIN and the app password + code. Close the app with the window's X.
2. **Reopen (this is the "close with X, reopen" case):** start again. **No PIN screen**; the app asks for password + code (the app sign-in is per launch). Repeat once more.
3. **File:** `%APPDATA%\com.everyspareparts.esptracker\access-session.bin` exists, is binary, and contains no readable cookie text (open it in Notepad). No other cookie is stored anywhere in that folder.
4. **Another Windows user:** sign in as a second Windows user on the same PC, copy the file into that user's matching folder, start the app: it must be unreadable, the file is deleted, and the PIN is asked.
5. **Expiry / 24 h:** after 24 hours from the PIN (or when the office team revokes the Access session), the PIN comes back and a new login replaces the file. The restored cookie never lives longer than its original expiry.
6. **Log out, then Sign in again:** use the app's Log out. The app's Signed out page shows; **no Cloudflare page is ever shown** (not even for a moment). Press **Sign in again** on that page: the app login appears with **no PIN**, and **password and code are asked**. The file `access-session.bin` is still there. Typing `/logout` (a GET) does nothing. Repeat Log out three times in a row: same result each time. Close with X and reopen: no PIN, password + code asked.
6a. **Offline Log out:** with the network cable out (or Wi-Fi off), use Log out. The Retry screen shows (the Log out could not be sent). Reconnect and press Retry: the app is still signed in or at its login, never a Cloudflare page, never a blank window.
6b. **Refused copy:** make the Access session invalid (the office team revokes it) while the file is still there, then start the app: the PIN page shows, and **the old file is deleted as soon as the PIN page shows** (before you type the PIN). A new file appears only after the new sign-in.
6c. **Trace (when a reopen asks the PIN although a file exists):** the release app has no console. Close the app, then start it from PowerShell with stderr sent to a file and read the fixed lines in it: `Start-Process "<install path>\esp-tracker-desktop.exe" -RedirectStandardError "$env:TEMP\esp-trace.txt"`. `session saved` after a sign-in; on reopen `session restored` then either `session accepted` (no PIN, good) or `session refused, file removed` (Cloudflare refused the cookie; the PIN page follows). `session not restored` or `session not kept` mean the cookie manager, DPAPI or the file write failed. No line ever contains a cookie name, value or address. Send these lines with the report.
7. **Off switch:** create an empty `%ProgramData%\com.everyspareparts.esptracker\keep-session.off` (needs an administrator). Start the app: PIN asked **at every launch** (after closing the app with X and opening it again), and no `access-session.bin` is created, or an existing one is deleted. After **Log out alone** (app still open), Sign in again does **not** ask the PIN, but the app's password and code **are** asked; the PIN comes back only after the app is closed (X) and opened again. Remove the file again to turn it back on.
8. **Uninstall:** uninstall; the file is gone. Update (not uninstall) keeps it.
9. **Report:** whether the real `CF_Authorization` cookie was accepted (HttpOnly or not does not matter).

## 2e. Failed load while online (0.2.5)

Needs a Windows PC and the PR's test installer. Our Retry screen must replace the web view's own error page only when the connection to the app host fails with **no HTTP answer** while the internet is on. Anything the server answered (403, 404, 419, 429, 5xx), certificate errors, downloads and exports keep their own behaviour. Nobody signs in while the hosts line is active; keep no other tab of our site open.

1. Sign in for real FIRST, with the hosts line NOT yet in. Start the app with stderr sent to a file (step 6c of 2d). Do not start the app without a saved session while the hosts line is active.
2. Hosts line and listener. As admin add the line `127.0.0.1 ops.everyspareparts.com` to the hosts file and run `ipconfig /flushdns`. In an admin PowerShell run a listener that reads the first bytes (about 2 s timeout, errors ignored) and then closes, and prints one line with the time for every connection (send those lines with the report): `$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,443); $l.Start(); while($true){ $c=$l.AcceptTcpClient(); Write-Host (Get-Date -Format HH:mm:ss.fff) 'connection'; $c.ReceiveTimeout=2000; $b=New-Object byte[] 4096; try{ [void]$c.GetStream().Read($b,0,4096) }catch{}; $c.Close() }`. Nothing on that port may ever answer.
3. Open the app host in Edge while the line is active. It must say `ERR_CONNECTION_CLOSED`. Never accept a certificate warning. If Edge says anything else (for example `ERR_CONNECTION_RESET`), stop and report: the test would not prove the closed kind.
4. In the app (signed in already) click a link or reload so a page load starts. Expected: our Retry screen (logo, Retry button), not the web view's "can't reach this page / ERR_" page. The web view's own error page may show for about a second before our Retry screen; it must never stay, and our screen must not go away by itself (the loop does not leave it on this rule). More than a few seconds of the error page is a FAIL. Our screen stays until a person clicks Retry. The stderr trace holds the fixed line `load failed: <name>` (acted on; the connection kinds and `unknown`, always together with no HTTP answer), or `load failed, not handled: <name> (<no_answer|answered|unreadable>)` (the web view's own page stays; certificate, cancelled, redirect, unexpected and credential kinds are never acted on). Every time the older offline check opens the Retry page the trace also holds `retry page: <hook_start|hook_end|loop|email|load_failed|load_failed_offline>`, naming who opened it. No address, cookie or typed value anywhere. A running app can keep using its open connection, so the sure way is to close the app and start it while the listener is active, with the hosts line in, the saved session present and stderr still sent to a file; the first load then fails.
5. Undo (right after step 4, before anything else): stop the listener, remove the hosts line, run `ipconfig /flushdns`, check that no `everyspareparts` line is left in the hosts file, and that the site opens in a browser. Then click Retry in the app: the site opens. If it does not, wait one minute (the web view keeps its own DNS and connection cache) and click Retry again, then close and reopen the app, and report which of the three opened it, with the trace. A blocked Retry click prints `load failed, not handled: cancelled (no_answer)` (one line); the same single line can also come from the app's own sign-in replay when Retry lands on the sign-in page (from the code, not proven). Say exactly what you saw. Also try Retry once while the listener is stopped but the hosts line is still active: it must stay on Retry (the site is not reachable), and nothing may be sent again.
6. Regression, our Retry page must NOT appear (hosts line removed, site working):
   - Exports: 3 Excel and 3 CSV exports, a few seconds apart. All 6 files arrive and the Quotes list stays. The site allows 6 exports per user per hour; a 7th gives a "too many" message and no file, which is not a failure. An export may print `load failed: connection_aborted` alone; that is normal. The FAIL sign is `retry page: load_failed`, or our Retry screen, after an export.
   - Esc: use a listener that accepts and never answers, start the app, and press Esc in the app window while the first load hangs. Our Retry screen must not open while the load hangs. (On the test PC Esc did nothing and printed no line; Esc from an open form is not tested.)
   - Server error page (403, 404, 419): not run on PC, covered by unit tests.
   - A certificate error stays blocked with no "continue anyway".
7. Log out, then Sign in again, still works as in 2d.6. After a failed load the saved-session file is unchanged (same size and time).
8. Real offline (cable out) still shows Retry and returns by itself when the network is back, as in section 5.

Accepted limit: a Log out that fails while online keeps the web view's error page; open the app again and repeat Log out.

Report both lines of the trace and the screen. If the trace says `load failed: <name>` but the web view's error page stays, report that combination exactly. If the error page still appears for a closed connection, send the exact error text from the page and the trace (`load failed, not handled: ... (no_answer)` names a kind Security may add together with the no-answer rule).

## 3. Create a quote (made-up data)
1. New quote: client "Sample Trading LLC", project code P1, assign to the test user, customer ref "TEST-REF-1".
2. Expected: quote number is issued, shows in the list, status Draft. Sign-out/in keeps it.

## 4. Print
The site prints a blank page by design and has no quote PDF in this release. Do not expect a quote printout.
1. Press **Ctrl+P** on a quote. Expected: the Windows/WebView2 print dialog may open, and the preview is a blank page. Record what you see. Nothing from the quote may appear in a printout.
2. If the site ever offers a PDF download: expected the PDF opens in the default PDF viewer. If it opened in the same window, press Alt+Left: back to the page. (Not expected in this release; record NOT RUN.)
3. If a PDF or export is built in the page as a `blob:` link and the viewer shows a Save button: click it and record whether anything is saved. Known risk: it may do nothing. Report only; no code change for this now.

## 5. Offline / Retry
0. **(a) Start with Wi-Fi off, then turn it on.** Close the app, turn Wi-Fi off, start it. Expected: splash for about 3 s, then our Retry screen (never stuck on "Connecting securely..."). Click Retry while still offline: it comes back to the Retry screen. Turn Wi-Fi on without touching the app. Expected: the site (login screen or app) opens by itself within about 10 s. Repeat once, clicking Retry after Wi-Fi is on: the site opens.
0b. **(b) Start online, turn Wi-Fi off mid-use, then back on.** Start online and sign in. Turn Wi-Fi off, then click a menu item or reload (F5). Expected: our Retry screen (not the browser error page). Turn Wi-Fi on. Expected: the site opens again within about 10 s, with or without a click on Retry. Repeat the drop and recovery a second time in the same session: it must recover again.
1. Close the app. Turn Wi-Fi off (or unplug). Start the app.
2. Expected after the splash: our own screen (never the browser's `ERR_NAME_NOT_RESOLVED` page): the heading "Connection Problem", the line "Please be patient. Reconnect shortly", and a Retry button. Retry with Wi-Fi still off: stays on this screen.
3. Turn Wi-Fi on **without** clicking. Expected: reloads into the app within about 10 s on its own (no PIN if the session is still valid).
4. Start the app online, sign in, then turn Wi-Fi off and click another menu item. Expected: our Retry screen, not the browser error page.
5. (Older note) Logged in, turn Wi-Fi off, click another menu item. Expected: Retry screen **or** an in-page error; note exactly which. Turn Wi-Fi on; expected app recovers (auto, or via Retry).

### 5a. Retry clicked while offline
1. Wi-Fi off, Retry screen showing. Click Retry several times (also quickly). **Pass rule: no blank flash at all** (not even for a second; 0.1.4 flashed blank for about 1 s before the Retry page came back by itself). The Retry screen stays put, no freeze or hang, and the window stays usable (title bar buttons, resize). Any flash = FAIL.
2. Turn Wi-Fi on without touching the app. Expected: the site opens by itself within about 3-6 s.
3. A Retry click in that gap (Wi-Fi just came back) may do nothing for one 3 s tick; it must never blank or hang the window. Repeat 1-2 twice in the same session.
4. Start online, sign in, turn Wi-Fi off, click a menu item (Retry screen), click Retry while still offline, then turn Wi-Fi on: same expectations.

### 5b. No right-click menu on local pages
1. On the splash and on the Retry screen, right-click anywhere. Expected: no menu.
2. On the site (sign-in page and a form field), right-click, and use Ctrl+C / Ctrl+V in a field. Expected: the normal menu and copy/paste still work.

### 5c. Native right-click menu (0.2.0)
1. On the splash, the Retry page and the email page: right-click anywhere. Expected: no menu.
2. On the site, right-click in a text field. Expected: a menu with only Cut, Copy, Paste and Select all (Cut/Copy greyed when nothing is selected). No Back/Reload/Save as/Inspect/Print/Translate or emoji entries.
3. On the site, right-click on plain text, a link, an image, a table and the page background. Expected: no menu at all.
4. Ctrl+C, Ctrl+V, Ctrl+A and Ctrl+P (blank page by design) still work with the keyboard. F12 and Ctrl+Shift+I still do nothing. A `target=_blank` link still opens in the browser or the same window as in section 6.
5. Record the exact entries shown in step 2. The filter is an exact-name allowlist (`cut`, `copy`, `paste`, `selectAll`); if an expected entry is missing, report the name WebView2 uses, do not loosen the filter.

## 6. External link
1. Find any link that leaves the site (e.g. an `https://example.com` link in a quote note or client field).
2. Click it. Expected: opens in the **default browser**; the app window does not change.
3. Try a link with `target=_blank` to the app's own page. Expected: opens in the same window, Alt+Left goes back.

## 7. Update check (needs a Windows PC and the signed build)
Release gate: **a version is not published until section 5 PASSES on Windows and step 4 (below) PASSES.** Steps 1 and 2 are watched right after publish. Never publish a tampered `latest.json` as the real latest: the real endpoint reaches every installed PC.

1. **Update works (at publish).** On the PC that has the previous version installed, owner publishes the new release. Start the app. Expected within about a minute: it updates itself and restarts; Settings -> Apps shows the new version; the sign-in screen appears. If this fails: staff reinstall by hand and check the SHA-256 that was sent by a separate channel (call or office chat).
2. **Same version, no re-install (at publish).** On the updated PC, start the app again with nothing newer. Expected: it starts normally, no update, no error window, the version stays the same. (A real downgrade test needs the test-key variant, a later item.)
3. (Quick extra) Endpoint unreachable: the app starts normally, nothing visible.
4. **Signed-file check (before publish, offline, on the draft release files).**
   - The `.sig` is VALID for the `.exe` against key `EB4932111D80BF78`.
   - A 1-bit change to a copy of the `.exe` is REJECTED by the same check.
   - The `signature` value in `latest.json` is byte-for-byte equal to the content of the `.sig`.
   Record the three results. The check on the PC itself is the Tauri updater plugin, which is unchanged since 0.1.0.
If the build is an unsigned test build, mark section 7 NOT RUN (the version stays unpublished).
A real downgrade and a tampered-update run need the test-key variant: see `TEST-KEY-PLAN.md` (a later run on one PC; no key exists yet).

A test build with its own test key, test pubkey and different identifier is a later item (separate PR, CR + Security first). The production key is never used on a test tag.

## 8. Report
Table of step -> PASS/FAIL/NOT RUN, the build file name, Windows version, and answers to: password and code asked at every launch (2.3) and profile folder empty (2.4)? What mid-session offline showed (5.4)?
