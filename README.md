# Editor app

[Editor](https://editor.puuid.com) as a macOS and Windows app, made with [Tauri](https://tauri.app). A prototype: it starts without a network connection and keeps files in a workspace folder on disk, `Editor` in the home folder unless you pick another.

## Download

Get the latest version from [Releases](https://github.com/puuid-com/editor-app/releases): the `.dmg` for macOS 14 or later, or the `-setup.exe` for Windows 10 and 11. The app offers new versions when it opens.

The downloads aren't signed yet, so the first time:

- **macOS:** drag Editor to Applications and open it, then choose **Open Anyway** in System Settings → Privacy & Security.
- **Windows:** choose **More info**, then **Run anyway**.

The interface is the editor site itself, built from its own repo. Nothing is copied here by hand. What the site does differently in the app goes through `window.editorDesktop`, described in its `src/lib/desktop.ts`.

## Build

Needs Rust, [Bun](https://bun.sh) and Xcode's command line tools. The editor repo is expected at `../../repos/editor`, with its dependencies installed. Set `EDITOR_DIR` to use another clone.

```bash
bun install
bun run start   # builds the site and the app, then opens it
```

The app lands in `src-tauri/target/release/bundle/macos/Editor.app`. On Windows, `build-ui.ts` doesn't run; the release workflow builds the pages on Linux.

## Release

Bump `version` in `package.json`, describe it in `CHANGELOG.md` and push to `main`. [The workflow](.github/workflows/release.yml) builds both apps with the editor repo's current `main`, opens the Windows one to check it, and publishes a GitHub release. Other branches only build. A new version of the editor site reaches the app with the app's next release.

- **Updates:** installed apps read `latest.json` from the release tagged `updates`. They only install files signed with the key in the `TAURI_SIGNING_PRIVATE_KEY` secret. Without that key, nobody who has the app can be updated, so keep a copy of it outside GitHub.
- **macOS signing:** join the Apple Developer Program, export a **Developer ID Application** certificate as `.p12`, and add these secrets. The next release is signed and notarized.
  - `APPLE_CERTIFICATE`: the `.p12` in base64
  - `APPLE_CERTIFICATE_PASSWORD`
  - `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password) and `APPLE_TEAM_ID`
- **Windows signing:** not set up. It needs an Azure Artifact Signing account and a [`signCommand`](https://v2.tauri.app/distribute/sign/windows/#azure-artifact-signing).
- **Going public:** releases are marked as prereleases. Remove `--prerelease` from the `v` release in `scripts/publish.ts` once the downloads are signed.

## How it works

- `scripts/build-ui.ts` builds the site and saves its pages to `ui/` as static files, since the app has no server.
- `src-tauri/src/main.rs` opens the window. Links go to the browser, downloads to the Downloads folder, and quitting first saves edits the editor hasn't stored yet.
- `src-tauri/src/update.rs` offers new versions, and saves edits before it installs one.
- `src-tauri/src/page.js` runs before the editor and covers what it expects from a website in Chromium: its web address, and how notes are laid out for printing.
- `src-tauri/src/disk.js` gives the page the File System Access API that Chromium browsers have, on both systems, so the editor opens and saves files with the code it uses on the web. `src-tauri/src/disk.rs` does the reading and writing. It only reaches files and folders picked in a dialog and the default workspace, listed in `granted.json` in the app's configuration folder.
- `src-tauri/src/print.rs` makes **Download PDF…** open the print dialog on macOS. It uses private WebKit API, which the Mac App Store doesn't accept.

Settings, open tabs and files not saved to disk yet live in the app's own storage, apart from the website's. Move them with **Back up workspace** there and **Restore from backup…** here. Files dropped on a Mac window open as copies, since WebKit doesn't say where they came from.

## Test in the real webview (macOS)

Builds with the `probe` feature run a script in the page and print what it reports with `probe_report`. See `src-tauri/src/probe.rs`. The second identifier keeps test files out of the app's storage. Set `EDITOR_APP_PROBE_UPDATE` to accept an update without the dialog, and `EDITOR_APP_PROBE_PICK` to the path every file dialog answers with. `HOME` decides where the default workspace goes. `cargo test` in `src-tauri` covers the file access itself.

```bash
bun run tauri build --debug --features probe --bundles app \
  --config '{"identifier":"com.puuid.editor.test","productName":"EditorTest"}'
EDITOR_APP_PROBE=script.js src-tauri/target/debug/bundle/macos/EditorTest.app/Contents/MacOS/editor-app
```
