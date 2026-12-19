# Editor app

[Editor](https://editor.puuid.com) as a macOS app, made with [Tauri](https://tauri.app). A prototype: it starts without a network connection and keeps files in the app, but can't open or save files and folders on disk yet.

The interface is the editor site itself, built from its own repo. Nothing is copied here by hand, and the site needs no changes.

## Build

Needs Rust, [Bun](https://bun.sh) and Xcode's command line tools. The editor repo is expected at `../../repos/editor`, with its dependencies installed. Set `EDITOR_DIR` to use another clone.

```bash
bun install
bun run start   # builds the site and the app, then opens it
```

The app lands in `src-tauri/target/release/bundle/macos/Editor.app`. It isn't signed for other Macs.

## How it works

- `scripts/build-ui.ts` builds the site and saves its pages to `ui/` as static files, since the app has no server.
- `src-tauri/src/main.rs` opens the window. Links go to the browser, downloads to the Downloads folder, and quitting first saves edits the editor hasn't stored yet.
- `src-tauri/src/page.js` runs before the editor and covers what it expects from a website in Chromium: its web address, and how notes are laid out for printing.
- `src-tauri/src/print.rs` makes **Download PDF…** open the macOS print dialog. It uses private WebKit API, which the Mac App Store doesn't accept.

Files live in the app's own storage, apart from the website's. Move them with **Back up workspace** there and **Restore from backup…** here.

## Test in the real webview

Builds with the `probe` feature run a script in the page and print what it reports with `probe_report`. See `src-tauri/src/probe.rs`. The second identifier keeps test files out of the app's storage.

```bash
bun run tauri build --debug --features probe --bundles app \
  --config '{"identifier":"com.puuid.editor.test","productName":"EditorTest"}'
EDITOR_APP_PROBE=script.js src-tauri/target/debug/bundle/macos/EditorTest.app/Contents/MacOS/editor-app
```
