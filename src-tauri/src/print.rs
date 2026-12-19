//! Markdown's "Save as PDF" prints a hidden frame of the page. WebKit asks the
//! webview's UI delegate to do that, through a method Wry's delegate doesn't
//! have, so nothing would happen. This adds it.
//!
//! The delegate method and the frame's print operation are private WebKit API,
//! which the Mac App Store doesn't allow.

use std::path::Path;

use objc2::{
    ffi::class_addMethod,
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSPrintInfo, NSPrintOperation};
use objc2_foundation::{NSCopying, NSSize, NSString};
use objc2_web_kit::WKWebView;

type PrintFrame = unsafe extern "C-unwind" fn(&AnyObject, Sel, &WKWebView, &AnyObject);

/// Lets frames of `view` print. Call it on the main thread.
pub fn enable(view: &WKWebView) {
    let Some(delegate) = (unsafe { view.UIDelegate() }) else {
        return;
    };
    unsafe {
        let object: &AnyObject = delegate.as_ref();
        let added: Bool = class_addMethod(
            std::ptr::from_ref(object.class()).cast_mut(),
            sel!(_webView:printFrame:),
            std::mem::transmute::<PrintFrame, Imp>(print_frame),
            c"v@:@@".as_ptr(),
        );
        if added.as_bool() {
            // WebKit notes which methods a delegate has when it is set.
            view.setUIDelegate(None);
            view.setUIDelegate(Some(&delegate));
        }
    }
}

unsafe extern "C-unwind" fn print_frame(
    _: &AnyObject,
    _: Sel,
    view: &WKWebView,
    frame: &AnyObject,
) {
    let info = NSPrintInfo::sharedPrintInfo().copy();
    // The editor lays notes out for A4 in its CSS, but WebKit takes the size
    // from here. On shorter paper a blank page follows the note.
    info.setPaperSize(NSSize::new(595.0, 842.0));
    #[cfg(feature = "probe")]
    super::probe::print_to_file(&info);
    let operation: Option<Retained<NSPrintOperation>> =
        unsafe { msg_send![view, _printOperationWithPrintInfo: &*info, forFrame: frame] };
    let (Some(operation), Some(window)) = (operation, view.window()) else {
        return;
    };
    // Names the PDF. The editor retitles its page for this, but WebKit still
    // has the usual "note.md | Editor" here.
    if let Some(title) = unsafe { view.title() } {
        let title = title.to_string();
        let file = title.rsplit_once(" | ").map_or(&*title, |(file, _)| file);
        let name = Path::new(file).file_stem().unwrap_or(file.as_ref());
        operation.setJobTitle(Some(&NSString::from_str(&name.to_string_lossy())));
    }
    if let Some(pages) = operation.view() {
        // Nothing is drawn on the pages while their view has no size.
        pages.setFrame(view.bounds());
    }
    #[cfg(feature = "probe")]
    super::probe::skip_dialog(&operation);
    unsafe {
        operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
            &window,
            None,
            None,
            std::ptr::null_mut(),
        );
    }
}
