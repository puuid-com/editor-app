//! Runs the script at EDITOR_APP_PROBE in the page and prints what it reports,
//! to test the app in its real webview. Only in builds with the `probe`
//! feature.

use block2::RcBlock;
use objc2::{msg_send, runtime::Bool};
use objc2_app_kit::{NSImage, NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob};
use objc2_foundation::{NSError, NSString, NSURL};
use objc2_web_kit::WKWebView;
use tauri::{
    AppHandle, Manager, Runtime, WebviewWindow, WebviewWindowBuilder,
    utils::config::BackgroundThrottlingPolicy, webview::PageLoadEvent,
};

#[tauri::command]
pub fn probe_report(text: String) {
    println!("{text}");
}

/// Saves what the page looks like as a TIFF, without the screen recording
/// permission a real screenshot needs.
#[tauri::command]
pub fn probe_snapshot(window: WebviewWindow, path: String) {
    let _ = window.with_webview(move |webview| {
        let view = unsafe { &*webview.inner().cast::<WKWebView>() };
        let save = RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
            let tiff = unsafe { image.as_ref() }.and_then(|image| image.TIFFRepresentation());
            let saved = tiff.is_some_and(|tiff| {
                let path = NSString::from_str(&path);
                let saved: Bool =
                    unsafe { msg_send![&tiff, writeToFile: &*path, atomically: true] };
                saved.as_bool()
            });
            println!("snapshot: {path} {saved}");
        });
        unsafe { view.takeSnapshotWithConfiguration_completionHandler(None, &save) };
    });
}

/// Prints to the file at EDITOR_APP_PROBE_PDF instead of a printer.
pub fn print_to_file(info: &NSPrintInfo) {
    let Ok(path) = std::env::var("EDITOR_APP_PROBE_PDF") else {
        return;
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
    unsafe {
        info.setJobDisposition(NSPrintSaveJob);
        let settings = info.dictionary();
        let _: () = msg_send![&settings, setObject: &*url, forKey: NSPrintJobSavingURL];
    }
}

/// A test has nobody to answer the print dialog.
pub fn skip_dialog(operation: &NSPrintOperation) {
    println!("print: {:?}", operation.jobTitle());
    if std::env::var_os("EDITOR_APP_PROBE_PDF").is_some() {
        operation.setShowsPrintPanel(false);
        operation.setShowsProgressPanel(false);
    }
}

/// Goes through the same steps as ⌘Q.
#[tauri::command]
pub fn probe_quit(app: AppHandle) {
    super::save_then_quit(&app);
}

pub fn attach<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    let Some(path) = std::env::var_os("EDITOR_APP_PROBE") else {
        return builder;
    };
    let script = std::fs::read_to_string(path).expect("EDITOR_APP_PROBE is readable");
    builder
        .focused(false)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .on_page_load(move |window, payload| {
            if payload.event() != PageLoadEvent::Finished {
                return;
            }
            // WebKit pauses a page behind other windows, which would stall the test.
            let _ = window.with_webview(|webview| {
                let view = unsafe { &*webview.inner().cast::<WKWebView>() };
                let _: () = unsafe { msg_send![view, _setWindowOcclusionDetectionEnabled: false] };
            });
            let _ = window.eval(&script);
        })
}
