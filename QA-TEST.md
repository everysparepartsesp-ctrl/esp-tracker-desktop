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
3. Close the app (X). Start again. Expected: the **login screen appears again** (the app keeps no login on the PC). If it goes straight into the app, FAIL.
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

## 3. Create a quote (made-up data)
1. New quote: client "Sample Trading LLC", project code P1, assign to the test user, customer ref "TEST-REF-1".
2. Expected: quote number is issued, shows in the list, status Draft. Sign-out/in keeps it.

## 4. PDF / print
1. Open the quote's PDF/print view. Record: **inline** (shows in app), **download** (a file is saved to Downloads), or **nothing happens**.
2. Press **Ctrl+P**. Expected: Windows/WebView2 print dialog. Choose "Microsoft Print to PDF", save, open the file: it is the quote, not the app menu.
3. Click the in-app Print button (if present). Same expectation.
4. If it was a download: expected the PDF opens in the default PDF viewer automatically, and prints from there.
5. If the PDF opened in the same window, press Alt+Left. Expected: back to the quote.
6. If a PDF or export is built in the page as a `blob:` link and the viewer shows a Save button: click it and record whether anything is saved. Known risk: it may do nothing. Report only; no code change for this now.

## 5. Offline / Retry
0. **Start with Wi-Fi off:** close the app, turn Wi-Fi off, start it. Expected: splash for about 3 s, then our Retry screen. It must **never** stay on "Connecting securely...". Leave Wi-Fi off for 1 minute; the Retry screen stays.
0b. **Wi-Fi back on -> site opens within ~10 s:** turn Wi-Fi on without touching the app. Expected: the site (login screen or app) opens by itself within about 10 s. Repeat with a click on Retry instead.
1. Close the app. Turn Wi-Fi off (or unplug). Start the app.
2. Expected after the splash: our own screen (never the browser's `ERR_NAME_NOT_RESOLVED` page): "Internet connection nahi hai", the line "Connection wapas aate hi app khud reload hoga", and a Retry button. Retry with Wi-Fi still off: stays on this screen.
3. Turn Wi-Fi on **without** clicking. Expected: reloads into the app within about 10 s on its own (no PIN if the session is still valid).
4. Start the app online, sign in, then turn Wi-Fi off and click another menu item. Expected: our Retry screen, not the browser error page.
5. (Older note) Logged in, turn Wi-Fi off, click another menu item. Expected: Retry screen **or** an in-page error; note exactly which. Turn Wi-Fi on; expected app recovers (auto, or via Retry).

## 6. External link
1. Find any link that leaves the site (e.g. an `https://example.com` link in a quote note or client field).
2. Click it. Expected: opens in the **default browser**; the app window does not change.
3. Try a link with `target=_blank` to the app's own page. Expected: opens in the same window, Alt+Left goes back.

## 7. Update check (needs a Windows PC and signed builds)
Release gate: **a version is not published until steps 2 and 4 PASS on the test variant (7A) and step 1 PASSES once at publish (7B).** Never put test files in the real release: the real endpoint `releases/latest/download/latest.json` reaches every installed PC.

### 7A. Test variant (steps 2 and 4)
Setup (owner, once): a separate **public** test repo (for example `esp-tracker-desktop-test`) with **no secrets and no workflow**; it only holds releases. A test build is the normal signed build (same signing key, same public key) whose only difference is `plugins.updater.endpoints[0]` = `https://github.com/<owner>/<test-repo>/releases/latest/download/latest.json` and a version like `0.1.2-test.1`. It is built by the release workflow from a test tag (see the note at the end of this section); it can never read the real endpoint.
1. Install test build `0.1.2-test.1` on a test PC. In the test repo publish a release (not draft, not pre-release) with the `.exe`, `.sig` and `latest.json` of the same build.
2. **No downgrade or same version (step 2).** `latest.json` = `0.1.2-test.1` (same). Start the app. Then replace `latest.json` with one for `0.1.1`. Start the app. Expected both times: no update, no error window, Settings -> Apps still shows `0.1.2-test.1`.
3. **Update works on the variant (extra).** Publish `0.1.2-test.2` (built the same way) with a correct `latest.json`. Start the app. Expected within about a minute: it updates and restarts; Settings -> Apps shows `0.1.2-test.2`.
4. **Tamper test (step 4).** On `0.1.2-test.1`: copy the real `latest.json` of `0.1.2-test.2` and change **only** the `signature` value (swap a few characters), upload it as the test repo's `latest.json`. Start the app. Expected: update rejected, version unchanged, no error window. Repeat with a correct `latest.json` but an `.exe` from a different build (its `.sig` does not match): rejected. Finally restore the correct files and repeat step 3 to show a good file still installs.
5. Delete the test repo's releases when done. Uninstall the variant.

### 7B. Real update path (step 1, once at publish)
On the PC that has the published 0.1.0 installed: publish the new release (owner), then start the app. Expected within about a minute: it updates itself and restarts; Settings -> Apps shows the new version; the sign-in screen appears. Then start it again with nothing newer: starts normally, no error window.
If the build is an unsigned test build, mark section 7 NOT RUN (the version stays unpublished).

Workflow note (for CR and Security, not yet in the workflow): the key and the public key are not touched. A test build needs a workflow change: a second tag pattern `desktop-test-v*`, a `--config` override carrying only the test endpoint, and no draft release in the real repo for that tag (the owner uploads the files to the test repo by hand). The tag ruleset gets that pattern added to its list.

## 8. Report
Table of step -> PASS/FAIL/NOT RUN, the build file name, Windows version, and answers to: login screen shown at every launch (2.3) and profile folder empty (2.4)? Quote PDF inline or download (4.1)? What mid-session offline showed (5.4)?
