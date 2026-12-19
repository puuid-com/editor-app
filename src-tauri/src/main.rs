#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod disk;
#[cfg(target_os = "macos")]
mod print;
#[cfg(feature = "probe")]
mod probe;
mod update;

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::Duration,
};

use tauri::{
    AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    webview::{DownloadEvent, NewWindowResponse},
};
use tauri_plugin_opener::OpenerExt;

#[cfg(target_os = "macos")]
const QUIT: &str = "quit";
#[cfg(target_os = "macos")]
const UPDATE: &str = "update";

type Then = Box<dyn FnOnce(&AppHandle) + Send>;

/// What to do once the editor's edits are stored.
#[derive(Default)]
struct AfterSave(Mutex<Option<Then>>);

/// Saves edits the editor hasn't written yet, then calls `saved`. Those of a
/// workspace go to their files on disk first. The rest save after a pause in
/// typing, or on `pagehide`, which a closing app never sends. The read waits
/// behind that write, so it ends once the edits are stored.
const SAVE: &str = r#"
(async () => {
  const saved = () => window.__TAURI_INTERNALS__.invoke('saved')
  try {
    await window.editorDesktop.beforeQuit?.()
  } catch {}
  window.dispatchEvent(new Event('pagehide'))
  const opening = indexedDB.open('xml-editor')
  opening.onerror = saved
  opening.onsuccess = () => {
    try {
      const read = opening.result.transaction('files', 'readonly')
      read.objectStore('files').count()
      read.oncomplete = read.onabort = saved
    } catch {
      saved()
    }
  }
})()
"#;

#[tauri::command]
fn saved(app: AppHandle) {
    let then = app.state::<AfterSave>().0.lock().unwrap().take();
    if let Some(then) = then {
        then(&app);
    }
}

fn save_then(app: &AppHandle, then: impl FnOnce(&AppHandle) + Send + 'static) {
    *app.state::<AfterSave>().0.lock().unwrap() = Some(Box::new(then));
    let asked = app
        .get_webview_window("main")
        .is_some_and(|window| window.eval(SAVE).is_ok());
    let app = app.clone();
    if !asked {
        return saved(app);
    }
    // A page that stopped answering must not keep the app open.
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        saved(app);
    });
}

fn save_then_quit(app: &AppHandle) {
    save_then(app, |app| app.exit(0));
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
/// work, and ⌘Q goes through `save_then_quit`. Windows needs no menu bar for
/// any of this.
#[cfg(target_os = "macos")]
fn menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};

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
                    &MenuItem::with_id(app, UPDATE, "Check for Updates…", true, None::<&str>)?,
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
        .initialization_script(include_str!("disk.js"))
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
    let _window = builder.build()?;
    #[cfg(target_os = "macos")]
    _window.with_webview(|webview| {
        print::enable(unsafe { &*webview.inner().cast::<objc2_web_kit::WKWebView>() });
    })?;
    Ok(())
}

fn main() {
    let builder = tauri::Builder::default()
        .manage(AfterSave::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            // Links go through `open_in_browser`; the page itself may not open any.
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            saved,
            disk::disk_pick_files,
            disk::disk_pick_folder,
            disk::disk_pick_save,
            disk::disk_default_workspace,
            disk::disk_create_default_workspace,
            disk::disk_granted,
            disk::disk_list,
            disk::disk_child,
            disk::disk_remove,
            disk::disk_same,
            disk::disk_resolve,
            disk::disk_rename,
            disk::disk_read,
            disk::disk_write,
            #[cfg(feature = "probe")]
            probe::probe_report,
            #[cfg(feature = "probe")]
            probe::probe_snapshot,
            #[cfg(feature = "probe")]
            probe::probe_quit
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                save_then_quit(window.app_handle());
            }
        })
        .setup(|app| {
            app.manage(disk::Granted::load(app.handle())?);
            open_window(app.handle())?;
            update::check(app.handle(), false);
            Ok(())
        });
    #[cfg(target_os = "macos")]
    let builder = builder
        .menu(menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            QUIT => save_then_quit(app),
            UPDATE => update::check(app, true),
            _ => {}
        });
    builder
        .run(tauri::generate_context!())
        .expect("the app could not start");
}
