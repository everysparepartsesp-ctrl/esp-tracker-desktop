# ESP Tracker - Windows desktop app (Tauri v2)

A thin window around `https://ops.everyspareparts.com`. No new features, no data of its own. The site stays behind Cloudflare Access (email PIN). The wrapper adds an own window and icon, a splash, an offline Retry screen, link control and signed auto-update.

> Status: the code compiles and the CI build makes an unsigned installer (first build after the lockfiles passed). It has **not yet been run on a Windows PC**: login, offline screen, printing and the updater are untested until `QA-TEST.md` is done.

This repo holds wrapper code only: no site code, no client data, no secrets.

## What it does

| Item | Behaviour |
|---|---|
| Privacy | Incognito webview with a throwaway profile folder per launch (`%LOCALAPPDATA%\com.everyspareparts.esptracker\run-*`), deleted on exit; at start every old `run-*` folder and the legacy `EBWebView` folder are swept (crash-safe). The app's password and code are asked at every launch; the Access PIN about once per 24 hours (see Access session). |
| Window | Title "ESP Tracker - Every Spare Parts". No address bar, URL or tabs. One instance (a second launch focuses the first). Devtools off. |
| Icon | From the official ESP logo (`src-tauri/icons/`). NSIS installer adds Start menu and Desktop shortcuts, installs per user (no admin). |
| Splash | `ui/index.html`: logo + "Connecting securely..." for 2.5 s, then the site. |
| Allowed pages | Only `https://ops.everyspareparts.com/*` and the Cloudflare Access login host (constant `ACCESS_HOST` in `src-tauri/src/main.rs`, taken from the site's login redirect), plus the bundled local pages and `blob:` from the site's own origin. `file:`, `data:`, `javascript:` and `http:` are blocked. Every other `https` link, `target=_blank` and `window.open` open in the default browser. |
| Offline | `ui/offline.html`: "Connection Problem / Please be patient. Reconnect shortly" + Retry. Shown at start-up when the site is unreachable and after a page load when it cannot be reached; the app re-checks every 3 s and returns to the site once it answers. **Failed load while online (0.2.5):** when a main-page load on the app host fails with **no HTTP answer at all** (HTTP status code 0, readable) and the failure kind is a connection kind (aborted, reset, disconnected, cannot connect, host not resolved, timeout, unreachable, invalid response) or `unknown` (the one kind Security allows, always together with no HTTP answer; certificate, cancelled, redirect, unexpected and credential kinds are never acted on) while the host still answers, the same Retry screen replaces the web view's error page. Any HTTP answer (403, 404, 419, 429, 5xx, or a page stopped after a 200) keeps the web view's own page, because the web view also reports a failed load for those. It stays until Retry is clicked (no automatic loop); Retry opens the fixed start address with a plain GET, nothing is resent. Certificate errors, frames, cancelled loads, downloads and exports, the Access sign-in host and a pending Log out are left alone (a Log out that fails while online keeps the web view's error page: open the app again and repeat Log out); the saved session is never touched. Each decision is tied to the navigation's own id, so a later page change cannot hide a failed load. Every Retry page opened by the offline check also writes `retry page: <hook_start|hook_end|loop|email|load_failed|load_failed_offline>`. Fixed trace lines `load failed: <name>` (acted on) and `load failed, not handled: <name> (<no_answer|answered|unreadable>)` (any other failed app-host main load). No right-click menu on the bundled pages (`ui/local.js`). |
| Print | The wrapper adds no print feature. The site prints a blank page by design (its print style hides all data) and has no quote PDF in this release, so Ctrl+P prints nothing useful. A downloaded `.pdf` from the site, if one ever exists, opens in the default PDF viewer. A `target=_blank` link to the site opens in the same window (Alt+Left goes back). |
| Device email | First launch (new install, or first launch after an update from 0.1.x) shows `ui/firstrun.html`; the site opens only after an address is saved. Saved alone in `%APPDATA%\com.everyspareparts.esptracker\device-email.txt` (not in the per-launch profile folder; removed by the uninstaller, kept on updates). Sent as the header `X-ESP-Device-Email` (one constant, `HEADER_NAME` in `src-tauri/src/device.rs`) **only** on a document load (`GET`) of `https://ops.everyspareparts.com/login`, through a native WebView2 request filter. When the site reaches `/login` by a redirect (fresh start), that navigation is cancelled once and replayed as a `GET` with the header (`NavigationStarting`, at most one replay in 5 seconds, exact `/login` only). The window also starts at `https://ops.everyspareparts.com/login` (`START_URL`) so the return from the Access step is a direct load of `/login`. Never to the Access host, other paths, sub-resources, XHR or POST; never logged. **Ctrl+Shift+E** opens the page again to change it. |
| Access session | The Cloudflare Access cookie `CF_Authorization` of exactly the app host (Secure, not a session cookie, path `/`) is kept between launches, so the PIN is asked **at most once per 24 hours** (desktop decision by Naeem sir, recorded as an accepted risk until WARP enrollment is live; the Access session duration in Cloudflare must stay at **max 24 h**, raising it needs a new Security ruling). **Allowlist of one**: the Laravel session, XSRF and remember cookies, `CF_AppSession` and every cookie of the Access team host are never kept; the app sign-in (password + code) is asked on every launch. Stored with Windows DPAPI (current user only) in `%APPDATA%\com.everyspareparts.esptracker\access-session.bin`, never logged; a file that does not decrypt or parse is deleted. Restored through the WebView2 cookie manager before the first navigation, only while not expired and with its original expiry (never extended: the 24 h count from the PIN). After a restore the first page that loads decides: the app host means Cloudflare accepted the cookie; the Access (PIN) host means it refused it, so the file is deleted at once, that value is revoked (never saved again) and the stale cookie is removed from the profile. **Log out** (a document `POST` to `/logout`; a `GET` never counts) ends the app session on the server as before. The Signed out page's `Clear-Site-Data` wipes the WebView's cookies, so when that page has loaded the wrapper puts back only the kept cookie (app host only, original expiry); **Sign in again** then reaches the app login with no PIN, and password + code are asked. The Access session is not logged out and no Cloudflare page is ever opened. Fixed trace lines (`session restored/accepted/refused, file removed/saved`) go to stderr and never contain a value: the release app has no console, so start it with `Start-Process "<install path>\esp-tracker-desktop.exe" -RedirectStandardError "$env:TEMP\esp-trace.txt"` and read that file. Removed by the uninstaller, kept on updates. **Off switch for a shared Windows login:** an administrator creates an empty file `%ProgramData%\com.everyspareparts.esptracker\keep-session.off`; the feature then keeps and restores nothing and deletes any stored file, and the PIN is asked at every launch (after the app is closed and opened again; a Log out alone does not bring the PIN back while the app stays open, because the sign-in host keeps its own cookie in the running app, but the app's password and code are asked again). Default: on. |
| Lost or stolen PC | Naeem sir revokes that user's sessions in the Access dashboard and resets the user's app password and 2FA (the admin reset clears the 2FA). The kept cookie is DPAPI-bound to one Windows user and ends at its original expiry (24 h at most). |
| Right-click | Native WebView2 menu filter: text fields keep Cut, Copy, Paste, Select all; no menu anywhere else. Keyboard shortcuts (Ctrl+P, Ctrl+C/V/A) are untouched. |
| Update | Tauri updater, signed, checked once at start-up, passive install, restart. Never installs a downgrade. |

### Cloudflare Access login
The site answers 302 to the Access login host and sets `CF_AppSession`; after the PIN, Access returns to `ops.everyspareparts.com/cdn-cgi/access/authorized` and sets `CF_Authorization`. Both hosts are allowed, so the flow stays in the app. The window is created with `.incognito(true)`: **the profile is thrown away at every launch** (no cookies, cache or login in it); the only thing kept on the PC is the one Access cookie in the encrypted file described under Access session (off with the off switch). Staff sign in with email PIN about once per 24 hours, and with the app's password and code at every launch. No service token, no stored credential.
**Google sign-in is blocked by Google inside embedded webviews (`disallowed_useragent`); the email PIN works.** Not yet verified on a real WebView2: the PIN flow, the login screen at every launch and an empty profile folder (`QA-TEST.md` section 2).

## Security rules built in
1. The remote site gets no IPC: the only capability has no `remote` entry and grants one command, `save_device_email`, to the bundled pages; `withGlobalTauri` is false. The command re-checks that the caller is a bundled page and validates the address (one ASCII address, 254 characters or fewer). Updater and opener are used from Rust only.
2. Navigation allow-list as above (`on_navigation`, `on_new_window`, `on_download`).
3. Updater: public key in `tauri.conf.json`, one HTTPS `latest.json` endpoint, signed updates only, no downgrade (explicit version comparator). Private key and password only as Actions secrets.
4. `.devtools(false)`; no remote-debugging argument is set anywhere.
5. Workflow: actions pinned to commit SHAs, signing secrets only in the single signed-build step and only on `desktop-v*` tags (never job level, manual runs or pull requests), `contents: read` by default, `contents: write` only on the `release` job, no `pull_request_target`, tags must be on `main`, the release is a draft.
6. Staff guide: on a shared PC, Log out and close the app (X).

## Build (GitHub Actions only)
No build on a server or a PC. In the repo: Actions on, then **Actions -> desktop-windows -> Run workflow**, or push a tag `desktop-vX.Y.Z` (must match `version` in `src-tauri/tauri.conf.json`, `package.json`, `Cargo.toml`, and the tag must be on `main`).
Installs use `npm ci` and `cargo ... --locked`, so `package-lock.json` and `src-tauri/Cargo.lock` must be committed.
Artifact `esp-tracker-desktop-windows`: `ESP Tracker_x.y.z_x64-setup.exe`, its `.sig`, `latest.json`. Until the signing key exists the workflow builds an **unsigned test installer without auto-update** and prints a warning. A tag build also creates a **draft release** with the same files.

## Signing key (repo owner, one time)
The private key must never reach chat, git, logs or this repo. On a PC you trust:
```
npx @tauri-apps/cli@2.13.1 signer generate -w "%USERPROFILE%\esp-updater.key"
```
Choose a password when asked. This writes `esp-updater.key` (private) and `esp-updater.key.pub` (public).
1. Give the single line inside the `.pub` file to the developers (it is public); it goes in `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
2. Repo -> Settings -> Secrets and variables -> Actions -> New repository secret:
   - `TAURI_SIGNING_PRIVATE_KEY` = full content of `esp-updater.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` = the password
3. Keep `esp-updater.key` and the password offline (password manager). If lost, installed apps can never auto-update again and everyone must reinstall.

## Update endpoint (one config value)
`src-tauri/tauri.conf.json -> plugins.updater.endpoints[0]` is the single URL of `latest.json`. It must be `https://github.com/<owner>/<this-repo>/releases/latest/download/latest.json` once the repo exists (placeholder `OWNER` until then). The repo is public so the app needs no token. Updates are verified with the public key, so hosting cannot push a fake update.

## Release checklist
1. Bump version in `tauri.conf.json`, `package.json`, `Cargo.toml`; PR; merge. (The tag build fails if the tag does not match all three.)
2. Tag `desktop-vX.Y.Z` on `main` -> build -> QA on Windows -> owner publishes the draft release -> staff update at next start.
3. Every installer is shared together with its SHA-256 (the `.sha256` file next to it in the artifact/release). Staff check it as described in `STAFF-GUIDE.md` section 1.

## Tag protection (repo owner, one time)
Release tags trigger the signed build, so only the owner may create them. In GitHub: repo -> Settings -> Rules -> Rulesets -> New ruleset -> **New tag ruleset**.
1. Name: `release tags`. Enforcement status: **Active**.
2. Target tags -> Add target -> Include by pattern: `desktop-v*`.
3. Bypass list: leave empty (the owner is an admin and can still create tags by turning the ruleset off briefly), or add only the owner account.
4. Rules: tick **Restrict creations**, **Restrict updates** and **Restrict deletions**. (Tags must never be moved or removed after a build.)
5. Create. Then check: a non-owner account must get an error when pushing `desktop-v9.9.9`.
This is a repo setting, not code. The workflow still checks that the tag is on `main`.

## Getting the SHA-256 (separate channel)
The installer's SHA-256 must reach staff by a different route than the installer itself, otherwise a swapped file would come with a matching hash. Owner: copy the hash from the `.sha256` file of the tag run and send it to staff by phone call, a typed message in the office chat, or read it out in person. Do not put it in the same download folder or email as the `.exe`. Staff compare it as in `STAFF-GUIDE.md` section 1.

## Test key
`TEST-KEY-PLAN.md` describes (document only) how to test downgrade and tampered updates with a separate test key. No key exists yet.

## Known limits
- No code-signing certificate: SmartScreen warns on first install (`STAFF-GUIDE.md`). In-app updates do not repeat it.
- Windows 10/11 x64 with WebView2 (preinstalled on current Windows; the installer fetches it if missing).
- Losing the connection mid-session keeps the current page (so a half-filled form is not lost); our Retry screen (not the browser error page) appears at start-up or when a page fails to load because there is no connection.
- Adding another Access host or login provider later needs a change to the allow-list.
