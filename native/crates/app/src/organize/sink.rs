//! Where notifications and the chime go: macOS's notification center and
//! speakers in the app, a recorder in verification runs (which never post a
//! real notification or play a sound, as Electron's background test runs
//! record theirs: `secondBrainNotifications`, `data-notification-chimes`).

use std::sync::Mutex;

/// A notification shown, or recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted {
    pub id: String,
    pub title: String,
    pub body: String,
}

pub trait Sink: Send + Sync {
    /// Shows a system notification; an error says why macOS refused it.
    fn notify(&self, posted: &Posted) -> Result<(), String>;
    /// Plays the chime at `volume` (0–100).
    fn chime(&self, volume: f64);
    /// Opens System Settings → Notifications for the app.
    fn open_settings(&self) {}
}

/// Records instead of showing (verification runs).
#[derive(Default)]
pub struct Recorder {
    pub posted: Mutex<Vec<Posted>>,
    pub chimes: Mutex<Vec<f64>>,
}

impl Sink for Recorder {
    fn notify(&self, posted: &Posted) -> Result<(), String> {
        log::info!("organize: notification {} “{}” — {}", posted.id, posted.title, posted.body);
        self.posted.lock().unwrap().push(posted.clone());
        Ok(())
    }

    fn chime(&self, volume: f64) {
        log::info!("organize: chime at {volume}%");
        self.chimes.lock().unwrap().push(volume);
    }

    fn open_settings(&self) {
        log::info!("organize: would open System Settings → Notifications");
    }
}

#[cfg(target_os = "macos")]
pub use mac::System;

#[cfg(target_os = "macos")]
mod mac {
    //! `UNUserNotificationCenter` (silent notifications; the app plays its
    //! own chime) and `NSSound` for the chime. Clicks come back through the
    //! center's delegate as the notification's id.

    use super::{Posted, Sink};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, ClassBuilder, NSObject, Sel};
    use objc2::{ClassType as _, msg_send, sel};
    use std::ffi::CString;
    use std::sync::{Mutex, OnceLock};

    #[link(name = "UserNotifications", kind = "framework")]
    unsafe extern "C" {}

    type Clicked = Box<dyn Fn(String) + Send + Sync>;
    static CLICKED: OnceLock<Clicked> = OnceLock::new();
    /// Sounds playing, kept alive until done.
    static PLAYING: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    fn nsstring(text: &str) -> *mut AnyObject {
        let text = CString::new(text.replace('\0', "")).unwrap_or_default();
        let class = AnyClass::get(c"NSString").expect("NSString");
        // SAFETY: a C string to an autoreleased NSString.
        unsafe { msg_send![class, stringWithUTF8String: text.as_ptr()] }
    }

    fn rust_string(object: *mut AnyObject) -> String {
        if object.is_null() {
            return String::new();
        }
        // SAFETY: `object` is an NSString.
        let bytes: *const std::ffi::c_char = unsafe { msg_send![object, UTF8String] };
        if bytes.is_null() {
            return String::new();
        }
        // SAFETY: UTF8String returns a NUL-terminated buffer.
        unsafe { std::ffi::CStr::from_ptr(bytes) }.to_string_lossy().into_owned()
    }

    /// Whether this process is an app bundle with an identifier: the
    /// notification center refuses (and throws for) anything else.
    fn bundled() -> bool {
        let Some(class) = AnyClass::get(c"NSBundle") else { return false };
        // SAFETY: plain property reads on the main bundle.
        unsafe {
            let bundle: *mut AnyObject = msg_send![class, mainBundle];
            let identifier: *mut AnyObject = msg_send![bundle, bundleIdentifier];
            let path: *mut AnyObject = msg_send![bundle, bundlePath];
            !identifier.is_null() && rust_string(path).ends_with(".app")
        }
    }

    extern "C-unwind" fn did_receive(_this: *mut AnyObject, _sel: Sel, _center: *mut AnyObject, response: *mut AnyObject, handler: *mut block2::Block<dyn Fn()>) {
        // SAFETY: the response's notification request's identifier.
        let id = unsafe {
            let notification: *mut AnyObject = msg_send![response, notification];
            let request: *mut AnyObject = msg_send![notification, request];
            let identifier: *mut AnyObject = msg_send![request, identifier];
            rust_string(identifier)
        };
        if let Some(clicked) = CLICKED.get() {
            clicked(id);
        }
        if !handler.is_null() {
            // SAFETY: the completion handler UserNotifications passed.
            unsafe { (*handler).call(()) };
        }
    }

    extern "C-unwind" fn will_present(_this: *mut AnyObject, _sel: Sel, _center: *mut AnyObject, _notification: *mut AnyObject, handler: *mut block2::Block<dyn Fn(usize)>) {
        // Banner and list while the app is frontmost (UNNotificationPresentationOptionBanner | List).
        if !handler.is_null() {
            // SAFETY: the completion handler UserNotifications passed.
            unsafe { (*handler).call(((1 << 4) | (1 << 3),)) };
        }
    }

    fn delegate() -> Option<Retained<NSObject>> {
        static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
        let class = CLASS.get_or_init(|| {
            let mut builder = ClassBuilder::new(c"NotolibraNotificationDelegate", NSObject::class())?;
            if let Some(protocol) = AnyProtocol::get(c"UNUserNotificationCenterDelegate") {
                builder.add_protocol(protocol);
            }
            // SAFETY: the signatures match the delegate methods' encodings.
            unsafe {
                builder.add_method(
                    sel!(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:),
                    did_receive as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut block2::Block<dyn Fn()>),
                );
                builder.add_method(
                    sel!(userNotificationCenter:willPresentNotification:withCompletionHandler:),
                    will_present as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut block2::Block<dyn Fn(usize)>),
                );
            }
            Some(builder.register())
        });
        let class = (*class)?;
        // SAFETY: a new instance of the registered NSObject subclass.
        let object: *mut NSObject = unsafe { msg_send![class, new] };
        unsafe { Retained::from_raw(object) }
    }

    pub struct System {
        center: Option<usize>,
        error: Mutex<Option<String>>,
    }

    // SAFETY: the center is used on the main thread only (gpui's).
    unsafe impl Send for System {}
    unsafe impl Sync for System {}

    impl System {
        /// The app's notification center, asking permission once; `clicked`
        /// hears the id of a notification the user clicked.
        pub fn new(clicked: impl Fn(String) + Send + Sync + 'static) -> System {
            let _ = CLICKED.set(Box::new(clicked));
            if !bundled() {
                log::warn!("organize: not running from an app bundle; system notifications are off");
                return System { center: None, error: Mutex::new(Some("System notifications need the app bundle (cargo run -p bundle).".into())) };
            }
            let Some(class) = AnyClass::get(c"UNUserNotificationCenter") else {
                return System { center: None, error: Mutex::new(Some("This system does not support notifications.".into())) };
            };
            // SAFETY: the current center of an app bundle, with a delegate kept for the process.
            let center: *mut AnyObject = unsafe { msg_send![class, currentNotificationCenter] };
            if let Some(delegate) = delegate() {
                // SAFETY: the delegate lives for the process (leaked).
                unsafe {
                    let _: () = msg_send![center, setDelegate: &*delegate];
                }
                std::mem::forget(delegate);
            }
            let answer = block2::RcBlock::new(|granted: Bool, _error: *mut AnyObject| {
                log::info!("organize: notifications {}", if granted.as_bool() { "allowed" } else { "not allowed" });
            });
            // Alert and badge, no sound (UNAuthorizationOptionAlert | Badge).
            // SAFETY: requestAuthorizationWithOptions:completionHandler: with a block.
            unsafe {
                let options: usize = (1 << 2) | 1;
                let _: () = msg_send![center, requestAuthorizationWithOptions: options, completionHandler: &*answer];
            }
            System { center: Some(center as usize), error: Mutex::new(None) }
        }
    }

    impl Sink for System {
        fn notify(&self, posted: &Posted) -> Result<(), String> {
            let Some(center) = self.center else { return Err(self.error.lock().unwrap().clone().unwrap_or_default()) };
            let center = center as *mut AnyObject;
            let content_class = AnyClass::get(c"UNMutableNotificationContent").ok_or("No notification content.")?;
            let request_class = AnyClass::get(c"UNNotificationRequest").ok_or("No notification requests.")?;
            // SAFETY: building and adding a request as the UserNotifications API documents.
            unsafe {
                let content: *mut AnyObject = msg_send![content_class, new];
                let _: () = msg_send![content, setTitle: nsstring(&posted.title)];
                let _: () = msg_send![content, setBody: nsstring(&posted.body)];
                let request: *mut AnyObject = msg_send![request_class, requestWithIdentifier: nsstring(&posted.id), content: content, trigger: std::ptr::null_mut::<AnyObject>()];
                let done = block2::RcBlock::new(|error: *mut AnyObject| {
                    if !error.is_null() {
                        let description: *mut AnyObject = msg_send![error, localizedDescription];
                        log::warn!("organize: the notification wasn't shown: {}", rust_string(description));
                    }
                });
                let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: &*done];
                objc2::ffi::objc_release(content.cast());
            }
            Ok(())
        }

        fn chime(&self, volume: f64) {
            let bytes = super::super::chime::wav(volume);
            let Some(data_class) = AnyClass::get(c"NSData") else { return };
            let Some(sound_class) = AnyClass::get(c"NSSound") else { return };
            // SAFETY: an NSData copy of the WAV, an NSSound from it, played and released later.
            unsafe {
                let data: *mut AnyObject = msg_send![data_class, dataWithBytes: bytes.as_ptr() as *const std::ffi::c_void, length: bytes.len()];
                let sound: *mut AnyObject = msg_send![sound_class, alloc];
                let sound: *mut AnyObject = msg_send![sound, initWithData: data];
                if sound.is_null() {
                    return;
                }
                let _: Bool = msg_send![sound, play];
                let mut playing = PLAYING.lock().unwrap();
                playing.push(sound as usize);
                // Sounds finished long ago are released (each chime lasts under two seconds).
                while playing.len() > 4 {
                    let old = playing.remove(0) as *mut AnyObject;
                    objc2::ffi::objc_release(old.cast());
                }
            }
        }

        fn open_settings(&self) {
            // SAFETY: opening a URL with NSWorkspace.
            unsafe {
                let Some(url_class) = AnyClass::get(c"NSURL") else { return };
                let Some(workspace_class) = AnyClass::get(c"NSWorkspace") else { return };
                let bundle: *mut AnyObject = msg_send![AnyClass::get(c"NSBundle").unwrap(), mainBundle];
                let identifier = rust_string(msg_send![bundle, bundleIdentifier]);
                let url: *mut AnyObject = msg_send![url_class, URLWithString: nsstring(&format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={identifier}"))];
                let workspace: *mut AnyObject = msg_send![workspace_class, sharedWorkspace];
                let _: Bool = msg_send![workspace, openURL: url];
            }
        }
    }
}
