//! Asks about changes when macOS itself ends the app: from the Dock, or when the user logs out.
//!
//! The library that makes our window lets macOS do that at once, so changes would be lost. AppKit asks
//! the app's delegate first if it has a method for that, so this gives it one.

use std::sync::OnceLock;

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{class, msg_send, sel};
use tauri::{AppHandle, Manager, Runtime};

use crate::workspace::Workspace;

/// `NSTerminateCancel` and `NSTerminateNow` of AppKit.
const STAY: usize = 0;
const QUIT: usize = 1;

type ShouldTerminate = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize;

/// Whether the app may end now. If not, this has started asking the user.
static MAY_QUIT: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    match MAY_QUIT.get() {
        Some(may_quit) if !may_quit() => STAY,
        _ => QUIT,
    }
}

/// Without changes the app ends at once, so that it never holds up a logout for nothing.
fn may_quit<R: Runtime>(app: &AppHandle<R>) -> bool {
    if !app.state::<Workspace>().has_changes() {
        return true;
    }
    // The page asks, and then closes the window, which ends the app.
    match app.get_webview_window("main") {
        Some(window) => window.close().is_err(),
        None => true,
    }
}

/// Has to be called on the main thread, once the app has its delegate.
pub fn ask_first<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    if MAY_QUIT.set(Box::new(move || may_quit(&app))).is_err() {
        return;
    }
    // SAFETY: `sharedApplication` and `delegate` return objects or null, and the delegate outlives the
    // app. The function has the arguments and the result that AppKit documents for this method, and
    // "Q@:@" describes them. A method is only added if the class has none.
    unsafe {
        let shared: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![shared, delegate];
        let Some(delegate) = delegate.as_ref() else {
            return;
        };
        let class: *const AnyClass = delegate.class();
        let added: Bool = class_addMethod(
            class.cast_mut(),
            sel!(applicationShouldTerminate:),
            std::mem::transmute::<ShouldTerminate, Imp>(should_terminate),
            c"Q@:@".as_ptr(),
        );
        debug_assert!(added.as_bool(), "the delegate asks by itself now");
    }
}
