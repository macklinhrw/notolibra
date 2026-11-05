//! The Dock icon's badge (`NSApp.dockTile.badgeLabel`): the chat counts the
//! chats waiting for you there (features audit P2 35, after T3 Code's
//! notification badge). The last label is kept for checks.

use std::sync::Mutex;

static LABEL: Mutex<Option<String>> = Mutex::new(None);

/// Shows `label` on the Dock icon, or clears it; only when it changes.
pub fn set_badge(label: Option<&str>) {
    {
        let mut last = LABEL.lock().unwrap();
        if last.as_deref() == label {
            return;
        }
        *last = label.map(str::to_owned);
    }
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let tile: *mut AnyObject = msg_send![app, dockTile];
        if tile.is_null() {
            return;
        }
        match label {
            Some(label) => {
                let text = NSString::from_str(label);
                let _: () = msg_send![tile, setBadgeLabel: &*text];
            }
            None => {
                let none: *const NSString = std::ptr::null();
                let _: () = msg_send![tile, setBadgeLabel: none];
            }
        }
    }
}

/// The badge as last set.
pub fn badge() -> Option<String> {
    LABEL.lock().unwrap().clone()
}
