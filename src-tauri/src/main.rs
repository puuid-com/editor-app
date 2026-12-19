#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod print;
#[cfg(feature = "probe")]
mod probe;

use std::{
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use tauri::{
    AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu},
    webview::{DownloadEvent, NewWindowResponse},
};
use tauri_plugin_opener::OpenerExt;

const QUIT: &str = "quit";

/// Saves edits the editor hasn't written yet, then calls `quit`. Edits save
/// after a pause in typing, or on `pagehide`, which a closing app never sends.
/// The read waits behind that write, so it ends once the edits are stored.
const SAVE_THEN_QUIT: &str = r#"
(() => {
  const quit = () => window.__TAURI_INTERNALS__.invoke('quit')
  window.dispatchEvent(new Event('pagehide'))
  const opening = indexedDB.open('xml-editor')
  opening.onerror = quit
  opening.onsuccess = () => {
    try {
      const read = opening.result.transaction('files', 'readonly')
      read.objectStore('files').count()
      read.oncomplete = read.onabort = quit
    } catch {
      quit()
    }
  }
})()
"#;

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

fn save_then_quit(app: &AppHandle) {
    let asked = app
        .get_webview_window("main")
        .is_some_and(|window| window.eval(SAVE_THEN_QUIT).is_ok());
    if !asked {
        return app.exit(0);
    }
    // A page that stopped answering must not keep the app open.
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        app.exit(0);
    });
}

/// Links to other sites open in the browser, never inside the app.
fn open_in_browser(app: &AppHandle, url: &Url) {
    if matches!(url.scheme(), "https" | "http" | "mailto") {
        #[cfg(feature = "probe")]
        println!("opens in the browser: {url}");
        if let Err(error) = app.opener().open_url(url.as_str(), None::<&str>) {
            eprintln!("Could not open {url}: {error}");
        }
    }
}

fn is_own_page(url: &Url) -> bool {
    matches!(url.scheme(), "tauri" | "about" | "blob") || url.host_str() == Some("tauri.localhost")
}

/// `name.json`, or `name (1).json` and so on when that file already exists.
fn unused_path(folder: &Path, name: &Path) -> PathBuf {
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    (0..)
        .map(|n| match n {
            0 => folder.join(format!("{stem}{extension}")),
            n => folder.join(format!("{stem} ({n}){extension}")),
        })
        .find(|path| !path.exists())
        .expect("some number is free")
}

/// The usual macOS menu without "Close Window": ⌘W would quit the whole app
/// for someone who means to close a tab. The Edit menu makes copy and paste
/// work, and ⌘Q goes through `save_then_quit`.
fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let about = AboutMetadata {
        version: Some(app.package_info().version.to_string()),
        ..Default::default()
    };
    Menu::with_items(
        app,
        &[
            &Submenu::with_items(
                app,
                "Editor",
                true,
                &[
                    &PredefinedMenuItem::about(app, None, Some(about))?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::services(app, None)?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::hide(app, None)?,
                    &PredefinedMenuItem::hide_others(app, None)?,
                    &PredefinedMenuItem::show_all(app, None)?,
                    &PredefinedMenuItem::separator(app)?,
                    &MenuItem::with_id(app, QUIT, "Quit Editor", true, Some("CmdOrCtrl+Q"))?,
                ],
            )?,
            &Submenu::with_items(
                app,
                "Edit",
                true,
                &[
                    &PredefinedMenuItem::undo(app, None)?,
                    &PredefinedMenuItem::redo(app, None)?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::cut(app, None)?,
                    &PredefinedMenuItem::copy(app, None)?,
                    &PredefinedMenuItem::paste(app, None)?,
                    &PredefinedMenuItem::select_all(app, None)?,
                ],
            )?,
            &Submenu::with_items(
                app,
                "Window",
                true,
                &[
                    &PredefinedMenuItem::minimize(app, None)?,
                    &PredefinedMenuItem::maximize(app, None)?,
                    &PredefinedMenuItem::fullscreen(app, None)?,
                ],
            )?,
        ],
    )
}

fn open_window(app: &AppHandle) -> tauri::Result<()> {
    let links = app.clone();
    let new_windows = app.clone();
    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("Editor")
        .initialization_script(include_str!("page.js"))
        // Share links are compressed first, too long after the click for WebKit.
        .enable_clipboard_access()
        .inner_size(1280.0, 820.0)
        .min_inner_size(420.0, 320.0)
        // The editor handles dropped files and dragged tabs itself.
        .disable_drag_drop_handler()
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        })
        .on_navigation(move |url| {
            let own = is_own_page(url);
            if !own {
                open_in_browser(&links, url);
            }
            own
        })
        .on_new_window(move |url, _| {
            open_in_browser(&new_windows, &url);
            NewWindowResponse::Deny
        })
        .on_download(|webview, event| {
            match event {
                DownloadEvent::Requested { destination, .. } => {
                    let Ok(folder) = webview.path().download_dir() else {
                        return false;
                    };
                    let name = destination.file_name().unwrap_or("download".as_ref());
                    *destination = unused_path(&folder, Path::new(name));
                }
                DownloadEvent::Finished { url, success, .. } if !success => {
                    eprintln!("Could not download {url}");
                }
                _ => {}
            }
            true
        });
    #[cfg(feature = "probe")]
    let builder = probe::attach(builder);
    let window = builder.build()?;
    #[cfg(target_os = "macos")]
    window.with_webview(|webview| {
        print::enable(unsafe { &*webview.inner().cast::<objc2_web_kit::WKWebView>() });
    })?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(
            // Links go through `open_in_browser`; the page itself may not open any.
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            quit,
            #[cfg(feature = "probe")]
            probe::probe_report,
            #[cfg(feature = "probe")]
            probe::probe_snapshot,
            #[cfg(feature = "probe")]
            probe::probe_quit
        ])
        .menu(menu)
        .on_menu_event(|app, event| {
            if event.id() == QUIT {
                save_then_quit(app);
            }
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                save_then_quit(window.app_handle());
            }
        })
        .setup(|app| Ok(open_window(app.handle())?))
        .run(tauri::generate_context!())
        .expect("the app could not start");
}
