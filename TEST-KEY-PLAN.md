# Test-key plan (document only)

Purpose: test the real update path, including a **downgrade** and a **tampered** update, without touching the production key, the production endpoint or any release of this repo. **No key is made by this document.** The plan is run later, by hand, on one trusted PC, and is reviewed by CR and Security before the first run.

## Rules (all must hold)
1. The test key pair is generated **on the test PC**. It never goes into GitHub secrets, CI, a repo, chat or a ticket.
2. The real `src-tauri/tauri.conf.json` keeps the production public key (key id `EB4932111D80BF78`). The test public key lives **only** in a local variant config that is never committed to `main` (and never pushed anywhere).
3. The variant has a **different `identifier` and `productName`**, so it installs next to the real app, has its own `%APPDATA%` folder and its own saved email, and can never be updated by (or update) the real app.
4. The variant's update endpoint is **never** a release of `esp-tracker-desktop`. Use a local https file or a throw-away location (see step 3).
5. The variant is built **on the test PC**, not through the release workflow, and never from a `desktop-v*` tag.
6. The real app is never pointed at the test endpoint.
7. After the run: delete the key, the variant config and the test files, uninstall the variant, and log the time (step 7).

## Steps (MD, on the test PC)
1. **Prepare.** A PC that has Node, Rust and the Visual Studio C++ build tools. Check out the commit to be tested into a fresh folder. Open a new PowerShell window (the secrets below live only in this window).
2. **Make the test key (local, once).**
   ```
   npx @tauri-apps/cli@2.13.1 signer generate -w "$env:USERPROFILE\esp-test-updater.key"
   ```
   Choose a password. Keep the `.pub` content for step 3. Do not copy either file anywhere else.
3. **Make the variant config** `test-variant.json` next to `package.json` (local only; do not `git add` it):
   ```
   {
     "productName": "ESP Tracker TEST",
     "identifier": "com.everyspareparts.esptracker.test",
     "version": "0.2.0-test.1",
     "plugins": { "updater": {
       "pubkey": "<content of esp-test-updater.key.pub>",
       "endpoints": ["https://<test location>/latest.json"] } }
   }
   ```
   Test location: either a local https file server with a throw-away self-signed certificate that is trusted in the **current-user** store for the run and removed afterwards, or another throw-away https location that the owner picks and deletes afterwards. Never a GitHub release of this repo.
4. **Build locally.** In the same window:
   ```
   $env:TAURI_SIGNING_PRIVATE_KEY_PATH = "$env:USERPROFILE\esp-test-updater.key"
   $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = Read-Host "test key password"
   npx tauri build --bundles nsis --config test-variant.json -- --locked
   ```
   Build `0.2.0-test.1`. Change `version` in the variant config and build `0.2.0-test.2` and `0.2.0-test.0` the same way. Keep the three installers, `.sig` files and a `latest.json` per case in the test location folder.
5. **Run the cases** (install `0.2.0-test.1`; each case swaps the file at the test location):
   | Case | Test location serves | Expected |
   |---|---|---|
   | Update works | `0.2.0-test.2`, correct `.exe`, `.sig` and `latest.json` | updates, restarts, new version shown |
   | Same version | `0.2.0-test.1` | no update, no error window |
   | **Downgrade** | `0.2.0-test.0` | no update, no error window, version unchanged |
   | **Tampered signature** | `0.2.0-test.2` `latest.json` with a few characters of `signature` changed | rejected, version unchanged |
   | **Tampered file** | correct `latest.json`, `.exe` changed by one byte | rejected, version unchanged |
   | Endpoint unreachable | nothing | starts normally |
6. **Check isolation.** The variant shows its own first-run email page and keeps its own file under `%APPDATA%\com.everyspareparts.esptracker.test\`; the real app's file is untouched.
7. **Clean up and log.** Delete `esp-test-updater.key`, its `.pub`, `test-variant.json`, the three builds and the test location files. Uninstall "ESP Tracker TEST". Remove the throw-away certificate if one was used. Close the PowerShell window. Write one line: date, time, PC, who, "test key and variant deleted".

## Not in this plan
No change to the release workflow, the production key, the production endpoint or the tag rules. A test tag in the workflow is **not** proposed; the production key is never used on a test tag.
