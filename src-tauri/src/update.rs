//! Offers new versions. The app asks once when it starts, and on macOS from
//! **Check for Updates…**. `.github/workflows/release.yml` publishes them.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use tauri::{AppHandle, async_runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Keeps a second check from asking the same question on top of the first.
static CHECKING: AtomicBool = AtomicBool::new(false);

/// `asked` is whether someone is waiting for an answer. Otherwise being offline
/// or up to date says nothing.
pub fn check(app: &AppHandle, asked: bool) {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    async_runtime::spawn(async move {
        match find(&app).await {
            Ok(Some(update)) => offer(&app, update).await,
            Ok(None) if asked => {
                let version = &app.package_info().version;
                tell(
                    &app,
                    "Editor is up to date",
                    format!("{version} is the latest version."),
                );
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("Could not check for updates: {error}");
                if asked {
                    tell(
                        &app,
                        "Could not check for updates",
                        "Check your internet connection and try again.".into(),
                    );
                }
            }
        }
        CHECKING.store(false, Ordering::SeqCst);
    });
}

async fn find(app: &AppHandle) -> tauri_plugin_updater::Result<Option<Update>> {
    app.updater()?.check().await
}

async fn offer(app: &AppHandle, update: Update) {
    if !accepts(app, &update) {
        return;
    }
    let file = match update.download(|_, _| {}, || {}).await {
        Ok(file) => file,
        Err(error) => return failed(app, &error),
    };
    // Windows closes the app to install, so edits have to be stored by then.
    super::save_then(app, move |app| {
        let app = app.clone();
        // Replacing an app that needs a password waits for the main thread.
        thread::spawn(move || match update.install(file) {
            Ok(()) => app.restart(),
            Err(error) => failed(&app, &error),
        });
    });
}

fn accepts(app: &AppHandle, update: &Update) -> bool {
    // A test has nobody to answer.
    #[cfg(feature = "probe")]
    if std::env::var_os("EDITOR_APP_PROBE_UPDATE").is_some() {
        println!("updates to {}", update.version);
        return true;
    }
    app.dialog()
        .message(format!(
            "You have {}. Editor restarts once the update has downloaded, and your files stay as they are.",
            update.current_version
        ))
        .title(format!("Editor {} is available", update.version))
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Update".into(),
            "Later".into(),
        ))
        .blocking_show()
}

fn failed(app: &AppHandle, error: &tauri_plugin_updater::Error) {
    eprintln!("Could not update: {error}");
    let advice = if cfg!(target_os = "macos") {
        "Make sure Editor is in your Applications folder, then try again."
    } else {
        "Try again the next time you open Editor."
    };
    app.dialog()
        .message(advice)
        .title("Could not update Editor")
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

fn tell(app: &AppHandle, title: &str, message: String) {
    app.dialog().message(message).title(title).show(|_| {});
}
