//! NotolibraEngine, the browser pane's engine (`browser_engine`): our own
//! Chromium build (docs/research/browser-engine/plan.md), loaded from
//! `NotolibraEngine.framework` through `engine_sys`. It replaced CEF on
//! October 18, 2026.
//!
//! - **Run loop:** the engine's UI thread is gpui's main thread, attached to
//!   the `-[NSApplication run]` gpui is running (the macOS port of iOS's
//!   attach mode, plan §2.4): Chromium's tasks run as run-loop sources, with
//!   no pump.
//! - **Frames** arrive as `IOSurface`s the engine holds until we release
//!   them, so they are shown with no copy (`osr::FrameSink::show_held_frame`).
//! - **Callbacks** arrive on the main thread, from Chromium's tasks, never
//!   inside a gpui update. They only record state in the page's
//!   `PageState`, which the pane polls. No lock is ever held across a
//!   call into the engine: the engine may call back synchronously.
//! - **Profile:** `<support>/engine/Default` (verification runs: inside
//!   their temporary profile).
//! - **Keychain:** cookies are encrypted with a key in the engine's own
//!   keychain item once the app is signed with a Team ID; unsigned
//!   development builds use a mock keychain (see `keychain_service`).

use crate::browser_engine::{
    self, Answer, DialogKind, DownloadState, DownloadStatus, EditCommand, FileMode, FrameInfo, HostOptions, KeyInput, KeyKind, MenuEntry,
    MenuEntryKind, MouseInput, MouseKind, OpenedTab, Page, PageHandle, PageRequest, PageRequestKind, PendingDialog, PinchInput, PinchPhase,
    SharedPage, WheelInput, key_flags, update,
};
use engine_sys::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// Where `NotolibraEngine.framework` is: `NOTOLIBRA_ENGINE_FRAMEWORK`, else
/// the app bundle's Frameworks folder, else the engine's development build
/// (`~/chromium/src/out/Dev`).
pub fn framework_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("NOTOLIBRA_ENGINE_FRAMEWORK") {
        candidates.push(PathBuf::from(path));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(contents) = exe.parent().and_then(Path::parent)
    {
        candidates.push(contents.join("Frameworks/NotolibraEngine.framework"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join("chromium/src/out/Dev/NotolibraEngine.framework"));
    }
    candidates.into_iter().find(|path| path.join("NotolibraEngine").exists())
}

/// The engine's app and profile, once started (main thread only).
struct Engine {
    api: &'static Api,
    app: *mut ne_app,
    profile: Option<*mut ne_profile>,
    /// One engine window per gpui window (`NSWindow`).
    windows: HashMap<usize, *mut ne_window>,
    /// Every open tab, by its handle.
    tabs: HashMap<usize, TabEntry>,
}

struct TabEntry {
    page: Weak<Mutex<browser_engine::PageState>>,
    handle: Weak<NotolibraPage>,
    /// Whether the page was loading at the last navigation-state report.
    loading: bool,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

static READY: AtomicBool = AtomicBool::new(false);
/// The engine's `ne_app`, for answering requests from closures.
static APP: AtomicUsize = AtomicUsize::new(0);

fn api() -> Option<&'static Api> {
    Api::get()
}

fn on_main_thread() -> bool {
    // SAFETY: a plain query.
    unsafe { pthread_main_np() != 0 }
}

unsafe extern "C" {
    fn pthread_main_np() -> i32;
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
}

/// Runs `f` on the main thread, later (the main dispatch queue, which
/// AppKit's run loop serves).
fn on_main(f: impl FnOnce() + Send + 'static) {
    unsafe extern "C" fn trampoline(context: *mut c_void) {
        // SAFETY: boxed below, run once.
        let f = unsafe { Box::from_raw(context as *mut Box<dyn FnOnce() + Send>) };
        f();
    }
    let boxed: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(f));
    // SAFETY: the main queue exists for the life of the process.
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(boxed) as *mut c_void, trampoline) };
}

/// Runs `f` now on the main thread, or later from another thread.
fn on_main_now(f: impl FnOnce() + Send + 'static) {
    if on_main_thread() { f() } else { on_main(f) }
}

/// Loads the framework and starts the engine inside gpui's process, with
/// its profile under `engine_root`. Shuts it down when the app quits.
pub fn initialize(options: HostOptions, engine_root: &Path, cx: &mut gpui_kit::App) -> anyhow::Result<()> {
    let framework = framework_path().ok_or_else(|| anyhow::anyhow!("NotolibraEngine.framework not found"))?;
    let api = Api::load(&framework).map_err(|error| anyhow::anyhow!(error))?;
    log::info!(
        "NotolibraEngine: Chromium {} from {} (app expects {})",
        api.chromium_version(),
        framework.display(),
        engine_sys::ENGINE_VERSION.trim()
    );
    std::fs::create_dir_all(engine_root)?;
    // Chromium compares paths textually; resolve /tmp-style aliases first.
    // `NOTOLIBRA_ENGINE_PROFILE_DIR` keeps a verification run's profile
    // across runs (the persistence check).
    let engine_root = std::env::var_os("NOTOLIBRA_ENGINE_PROFILE_DIR").map(PathBuf::from).unwrap_or_else(|| engine_root.to_owned());
    std::fs::create_dir_all(&engine_root)?;
    let engine_root = std::fs::canonicalize(engine_root)?;
    let mut switches: Vec<String> = Vec::new();
    if options.background {
        for switch in
            ["--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding", "--disable-background-timer-throttling"]
        {
            switches.push(switch.into());
        }
    }
    // Extra Chromium switches for experiments, comma-separated (`name` or `name=value`).
    if let Ok(extra) = std::env::var("NOTOLIBRA_ENGINE_SWITCHES") {
        switches.extend(extra.split(',').filter(|s| !s.is_empty()).map(|s| format!("--{s}")));
    }
    let switches: Vec<CString> = switches.into_iter().filter_map(|s| CString::new(s).ok()).collect();
    let argv: Vec<*const c_char> = switches.iter().map(|s| s.as_ptr()).collect();
    let keychain = keychain_service(options.background);
    log::info!(
        "NotolibraEngine: {}",
        if keychain.is_empty() { "mock keychain".to_owned() } else { format!("keychain item \"{keychain}\"") }
    );
    let framework_dir = framework.to_string_lossy().into_owned();
    let user_data_dir = engine_root.to_string_lossy().into_owned();
    let pdf_dir = web_pdf_dir(options);
    let pdf_directory = pdf_dir.as_ref().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
    let config = ne_app_config {
        size: size_of::<ne_app_config>(),
        api_version: NE_API_VERSION,
        framework_dir: ne_string_view::new(&framework_dir),
        user_data_dir: ne_string_view::new(&user_data_dir),
        locale: ne_string_view::new("en-US"),
        keychain_service: ne_string_view::new(keychain),
        argc: argv.len() as i32,
        argv: argv.as_ptr(),
        pdf_directory: ne_string_view::new(&pdf_directory),
    };
    let started = std::time::Instant::now();
    let mut app = std::ptr::null_mut();
    // SAFETY: main thread, after gpui created NSApp; the config's strings live for the call.
    let status = unsafe { (api.ne_app_init)(&config, &mut app) };
    anyhow::ensure!(status == NE_OK && !app.is_null(), "ne_app_init failed ({status})");
    // SAFETY: a live app, main thread.
    let status = unsafe { (api.ne_app_attach_run_loop)(app) };
    anyhow::ensure!(status == NE_OK, "ne_app_attach_run_loop failed ({status})");
    log::info!("NotolibraEngine started in {:.0} ms, attached to the run loop", started.elapsed().as_secs_f64() * 1000.);
    // Chromium's stack dump replaced the crash record's signal handlers.
    crate::crash_log::take_back_signals();
    APP.store(app as usize, Ordering::Release);
    let delegate = ne_ui_delegate {
        size: size_of::<ne_ui_delegate>(),
        user_data: std::ptr::null_mut(),
        on_request: Some(on_request),
        on_cancel: Some(on_cancel),
        on_navigation_state: Some(on_navigation_state),
        on_find_result: Some(on_find_result),
        on_console_message: Some(on_console_message),
        on_load_event: Some(on_load_event),
        on_download_updated: Some(on_download_updated),
        on_favicon: Some(on_favicon),
        on_renderer_gone: Some(on_renderer_gone),
        on_pdf: Some(on_pdf),
    };
    // SAFETY: live app; the engine copies the delegate.
    unsafe { (api.ne_app_set_ui_delegate)(app, &delegate) };
    // Content blocking and document-start scripts (`ad_block`, `dark_mode`).
    // SAFETY: live app; the functions live for the process.
    unsafe {
        (api.ne_app_set_request_filter)(app, Some(filter_request), std::ptr::null_mut());
        (api.ne_app_set_document_start)(app, Some(document_start), std::ptr::null_mut());
    }
    ENGINE.with_borrow_mut(|engine| {
        *engine = Some(Engine { api, app, profile: None, windows: HashMap::new(), tabs: HashMap::new() });
    });
    unsafe extern "C" fn profile_opened(_: *mut c_void, status: ne_status, profile: *mut ne_profile) {
        if status != NE_OK || profile.is_null() {
            log::error!("NotolibraEngine: cannot open the profile ({status})");
            return;
        }
        ENGINE.with_borrow_mut(|engine| {
            if let Some(engine) = engine {
                engine.profile = Some(profile);
            }
        });
        log::info!("NotolibraEngine: profile ready");
        crate::crash_log::take_back_signals();
        READY.store(true, Ordering::Release);
    }
    // SAFETY: live app; the name is borrowed for the call.
    unsafe { (api.ne_profile_open)(app, ne_string_view::new("Default"), Some(profile_opened), std::ptr::null_mut()) };
    cx.on_app_quit(|_| async {
        shutdown();
    })
    .detach();
    Ok(())
}

/// Where the engine saves the PDFs pages open (`browser_engine::WebPdf`):
/// a cache folder, never the vault or the downloads folder.
/// `NOTOLIBRA_WEB_PDF_DIR`, else `~/Library/Caches/Notolibra Native
/// Prototype/web-pdf` (verification runs: inside their temporary folder).
/// Emptied at launch: a page showing a PDF fetches it again when it loads.
fn web_pdf_dir(options: HostOptions) -> Option<PathBuf> {
    let dir = match std::env::var_os("NOTOLIBRA_WEB_PDF_DIR") {
        Some(dir) => PathBuf::from(dir),
        None if options.background => {
            let dir = std::env::temp_dir().join(format!("notolibra-web-pdf-{}", std::process::id()));
            let _ = TEST_PDF_DIR.set(dir.clone());
            dir
        }
        None => PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches/Notolibra/web-pdf"),
    };
    std::fs::create_dir_all(&dir).ok()?;
    // Only the engine's own folders (`<tab>-<pdf>`), whatever else is there.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = name.split_once('-').is_some_and(|(a, b)| a.parse::<u64>().is_ok() && b.parse::<u64>().is_ok());
            if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let dir = std::fs::canonicalize(&dir).ok()?;
    log::info!("NotolibraEngine: PDFs pages open are saved in {}", dir.display());
    Some(dir)
}

/// A verification run's PDF cache, removed at quit (and, should the run
/// not quit normally, by the next run's `remove_stale_test_dirs`).
static TEST_PDF_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The keychain item the engine keeps its cookie key in, or "" for a mock
/// keychain. macOS ties an item's access to the app's code signature, and
/// an unsigned (ad-hoc signed) development build has a new one after every
/// build, so it would ask for access after each rebuild: those use the mock
/// keychain, and so do verification runs. A build signed with a Team ID
/// (Developer ID) uses the real item. `NOTOLIBRA_ENGINE_KEYCHAIN=real|mock`
/// overrides the choice.
fn keychain_service(verification_run: bool) -> &'static str {
    const ITEM: &str = "Notolibra Engine Safe Storage";
    match std::env::var("NOTOLIBRA_ENGINE_KEYCHAIN").as_deref() {
        Ok("real") if !verification_run => return ITEM,
        Ok("mock") => return "",
        _ => {}
    }
    if verification_run || std::env::var_os("NOTOLIBRA_ENGINE_MOCK_KEYCHAIN").is_some() {
        return "";
    }
    if signed_with_team_id() { ITEM } else { "" }
}

/// Whether this app's code signature names a Team ID (a Developer ID or
/// development certificate, not ad hoc).
fn signed_with_team_id() -> bool {
    type CFTypeRef = *const c_void;
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecCodeCopySelf(flags: u32, code: *mut CFTypeRef) -> i32;
        fn SecCodeCopyStaticCode(code: CFTypeRef, flags: u32, static_code: *mut CFTypeRef) -> i32;
        fn SecCodeCopySigningInformation(code: CFTypeRef, flags: u32, information: *mut CFTypeRef) -> i32;
        static kSecCodeInfoTeamIdentifier: CFTypeRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFRelease(object: CFTypeRef);
    }
    const SIGNING_INFORMATION: u32 = 1 << 1; // kSecCSSigningInformation
    // SAFETY: Security framework calls with owned objects released below.
    unsafe {
        let mut code: CFTypeRef = std::ptr::null();
        if SecCodeCopySelf(0, &mut code) != 0 || code.is_null() {
            return false;
        }
        let mut static_code: CFTypeRef = std::ptr::null();
        let status = SecCodeCopyStaticCode(code, 0, &mut static_code);
        CFRelease(code);
        if status != 0 || static_code.is_null() {
            return false;
        }
        let mut information: CFTypeRef = std::ptr::null();
        let status = SecCodeCopySigningInformation(static_code, SIGNING_INFORMATION, &mut information);
        CFRelease(static_code);
        if status != 0 || information.is_null() {
            return false;
        }
        let team = CFDictionaryGetValue(information, kSecCodeInfoTeamIdentifier);
        let signed = !team.is_null();
        CFRelease(information);
        signed
    }
}

/// Whether the profile is open, so pages can be created.
pub fn context_ready() -> bool {
    READY.load(Ordering::Acquire)
}

// ---------------------------------------------------------------------------
// Importing another browser's cookies and local storage
// (`browsing::import`, browser_data's `CookieStore` and `LocalStorageStore`).
// The import runs on a background thread; each batch is handed to the main
// thread, where the engine copies it, and the thread waits for the engine's
// completion, which comes once the store has flushed to disk. Nothing here
// logs a name, value or origin.

/// How long an import waits for the profile to open.
const PROFILE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
/// How long a batch may take the engine.
const IMPORT_WAIT: std::time::Duration = std::time::Duration::from_secs(300);

/// Whether imports can reach the engine (the profile may still be opening:
/// an import waits for it).
pub fn import_ready() -> Result<(), String> {
    if api().is_none() {
        return Err("The browser engine isn’t loaded".into());
    }
    Ok(())
}

/// The profile, once open, waiting for it on a background thread.
fn wait_for_profile() -> Result<(), String> {
    if on_main_thread() {
        return Err("imports run off the main thread".into());
    }
    import_ready()?;
    let deadline = std::time::Instant::now() + PROFILE_WAIT;
    while !context_ready() {
        if std::time::Instant::now() > deadline {
            return Err("the browser profile didn’t open".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(())
}

/// Where an import's engine completion sends its answer.
type ImportReply<R> = std::sync::mpsc::SyncSender<Result<R, String>>;

/// Runs `call` on the main thread with the engine and its profile, and
/// waits for the result its completion sends.
fn import_on_main<R: Send + 'static>(
    call: impl FnOnce(&'static Api, *mut ne_profile, ImportReply<R>) + Send + 'static,
) -> Result<R, String> {
    wait_for_profile()?;
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<R, String>>(1);
    on_main(move || {
        let engine = ENGINE.with_borrow(|engine| engine.as_ref().and_then(|engine| engine.profile.map(|profile| (engine.api, profile))));
        match engine {
            Some((api, profile)) => call(api, profile, tx),
            None => {
                let _ = tx.send(Err("the browser profile is closed".into()));
            }
        }
    });
    rx.recv_timeout(IMPORT_WAIT).map_err(|_| "the browser engine didn’t finish in time".to_owned())?
}

/// Writes cookies into the engine's profile; blocks until they are stored.
pub fn import_cookies(cookies: &[browser_data::import::cookies::Cookie]) -> Result<browser_data::import::cookies::CookieWrite, String> {
    use browser_data::import::cookies::{CookieWrite, SameSite, SourceScheme};
    type Sender = std::sync::mpsc::SyncSender<Result<CookieWrite, String>>;
    unsafe extern "C" fn done(user_data: *mut c_void, status: ne_status, result: *const ne_cookie_import_result) {
        // SAFETY: boxed below, called once.
        let tx = unsafe { Box::from_raw(user_data as *mut Sender) };
        let answer = if status == NE_OK && !result.is_null() {
            // SAFETY: valid during the callback.
            let r = unsafe { *result };
            Ok(CookieWrite {
                added: r.added,
                updated: r.updated,
                unchanged: r.unchanged,
                kept_newer: r.kept_newer,
                expired: r.expired,
                invalid: r.invalid,
                refused: r.refused,
            })
        } else {
            Err(format!("the engine refused the cookies ({status})"))
        };
        let _ = tx.send(answer);
    }
    let owned = cookies.to_vec();
    import_on_main(move |api, profile, tx| {
        let raw: Vec<ne_cookie> = owned
            .iter()
            .map(|cookie| ne_cookie {
                size: size_of::<ne_cookie>(),
                name: ne_string_view::new(&cookie.name),
                value: ne_string_view::new(&cookie.value),
                domain: ne_string_view::new(&cookie.domain),
                path: ne_string_view::new(&cookie.path),
                creation_us: cookie.creation_us,
                expiry_us: cookie.expiry_us,
                last_access_us: cookie.last_access_us,
                last_update_us: cookie.last_update_us,
                secure: cookie.secure,
                http_only: cookie.http_only,
                same_site: match cookie.same_site {
                    SameSite::Unspecified => NE_COOKIE_SAME_SITE_UNSPECIFIED,
                    SameSite::None => NE_COOKIE_SAME_SITE_NONE,
                    SameSite::Lax => NE_COOKIE_SAME_SITE_LAX,
                    SameSite::Strict => NE_COOKIE_SAME_SITE_STRICT,
                },
                source_scheme: match cookie.source_scheme {
                    SourceScheme::Unset => NE_COOKIE_SCHEME_UNSET,
                    SourceScheme::NonSecure => NE_COOKIE_SCHEME_NON_SECURE,
                    SourceScheme::Secure => NE_COOKIE_SCHEME_SECURE,
                },
                partition_site: cookie.partition.as_ref().map(|p| ne_string_view::new(&p.top_level_site)).unwrap_or(ne_string_view::EMPTY),
                partition_cross_site_ancestor: cookie.partition.as_ref().is_some_and(|p| p.cross_site_ancestor),
            })
            .collect();
        let user_data = Box::into_raw(Box::new(tx)) as *mut c_void;
        // SAFETY: a live profile on the main thread; the strings borrow
        // `owned`, which outlives the call (the engine copies them).
        unsafe { (api.ne_profile_import_cookies)(profile, raw.as_ptr(), raw.len(), Some(done), user_data) };
    })
}

/// Writes local storage into the engine's profile; blocks until stored.
pub fn import_local_storage(
    origins: &[browser_data::import::site_storage::OriginStorage],
    overwrite: bool,
) -> Result<browser_data::import::site_storage::StorageWrite, String> {
    use browser_data::import::site_storage::StorageWrite;
    type Sender = std::sync::mpsc::SyncSender<Result<StorageWrite, String>>;
    unsafe extern "C" fn done(user_data: *mut c_void, status: ne_status, result: *const ne_storage_import_result) {
        // SAFETY: boxed below, called once.
        let tx = unsafe { Box::from_raw(user_data as *mut Sender) };
        let answer = if status == NE_OK && !result.is_null() {
            // SAFETY: valid during the callback.
            let r = unsafe { *result };
            Ok(StorageWrite {
                origins: r.origins,
                added: r.added,
                updated: r.updated,
                unchanged: r.unchanged,
                kept: r.kept,
                refused: r.refused,
                invalid_origins: r.invalid_origins,
            })
        } else {
            Err(format!("the engine refused the site data ({status})"))
        };
        let _ = tx.send(answer);
    }
    let owned = origins.to_vec();
    import_on_main(move |api, profile, tx| {
        let items: Vec<Vec<ne_storage_item>> = owned
            .iter()
            .map(|origin| {
                origin
                    .items
                    .iter()
                    .map(|(key, value)| ne_storage_item { key: ne_utf16_view::new(key), value: ne_utf16_view::new(value) })
                    .collect()
            })
            .collect();
        let raw: Vec<ne_storage_origin> = owned
            .iter()
            .zip(&items)
            .map(|(origin, items)| ne_storage_origin {
                size: size_of::<ne_storage_origin>(),
                origin: ne_string_view::new(&origin.origin),
                items: items.as_ptr(),
                item_count: items.len(),
            })
            .collect();
        let user_data = Box::into_raw(Box::new(tx)) as *mut c_void;
        // SAFETY: a live profile on the main thread; everything borrowed
        // outlives the call (the engine copies it).
        unsafe { (api.ne_profile_import_local_storage)(profile, raw.as_ptr(), raw.len(), overwrite, Some(done), user_data) };
    })
}

fn shutdown() {
    let Some((api, app)) = ENGINE.with_borrow_mut(|engine| {
        let engine = engine.as_mut()?;
        // The engine closes the tabs; ours mustn't touch them afterwards.
        for entry in engine.tabs.values() {
            if let Some(handle) = entry.handle.upgrade() {
                handle.closed.store(true, Ordering::Release);
            }
        }
        engine.tabs.clear();
        Some((engine.api, engine.app))
    }) else {
        return;
    };
    READY.store(false, Ordering::Release);
    let started = std::time::Instant::now();
    // SAFETY: live app, main thread.
    unsafe { (api.ne_app_try_terminate)(app, None, std::ptr::null_mut()) };
    log::info!("NotolibraEngine shut down in {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
    if let Some(dir) = TEST_PDF_DIR.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// What the presenter's callbacks need, owned by the tab's `NotolibraPage`.
struct Presenter {
    tab: usize,
    sink: crate::osr::SharedSink,
    page: Weak<Mutex<browser_engine::PageState>>,
}

/// A NotolibraEngine tab as `browser_engine`'s page.
pub struct NotolibraPage {
    tab: usize,
    sink: crate::osr::SharedSink,
    closed: AtomicBool,
    presenter: Mutex<Option<Box<Presenter>>>,
}

// The tab pointer is only used on the main thread: calls from other threads
// are sent there (`on_main`).
unsafe impl Send for NotolibraPage {}
unsafe impl Sync for NotolibraPage {}

impl NotolibraPage {
    fn tab(&self) -> Option<*mut ne_tab> {
        debug_assert!(on_main_thread());
        (!self.closed.load(Ordering::Acquire)).then_some(self.tab as *mut ne_tab)
    }

    /// Runs `f` with the API and tab on the main thread (now, or later from
    /// another thread), unless the tab has closed.
    fn with_tab(self: &Arc<Self>, f: impl FnOnce(&'static Api, *mut ne_tab) + Send + 'static) {
        let this = self.clone();
        on_main_now(move || {
            if let (Some(api), Some(tab)) = (api(), this.tab()) {
                f(api, tab);
            }
        });
    }
}

fn eval_in_frame(api: &'static Api, tab: *mut ne_tab, frame: ne_frame_id, script: &str) {
    // SAFETY: a live tab on the main thread; the script is borrowed for the call.
    unsafe { (api.ne_tab_eval_in_frame)(tab, frame, ne_string_view::new(script), NE_WORLD_MAIN, None, std::ptr::null_mut()) };
}

impl Page for NotolibraPage {
    fn load_url(&self, url: &str) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: a live tab, main thread.
            unsafe { (api.ne_tab_load)(tab, ne_string_view::new(url)) };
        }
    }

    fn go_back(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: as above.
            unsafe { (api.ne_tab_go_back)(tab) };
        }
    }

    fn go_forward(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: as above.
            unsafe { (api.ne_tab_go_forward)(tab) };
        }
    }

    fn reload(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: as above.
            unsafe { (api.ne_tab_reload)(tab, false) };
        }
    }

    fn hard_reload(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: as above.
            unsafe { (api.ne_tab_reload)(tab, true) };
        }
    }

    fn stop(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: as above.
            unsafe { (api.ne_tab_stop)(tab) };
        }
    }

    fn run_script(&self, script: &str) {
        self.run_script_in_frame("0", script);
    }

    fn run_script_in_frame(&self, id: &str, script: &str) {
        let frame: ne_frame_id = id.parse().unwrap_or(0);
        if on_main_thread() {
            if let (Some(api), Some(tab)) = (api(), self.tab()) {
                eval_in_frame(api, tab, frame, script);
            }
        } else if let Some(this) = arc_of_any_thread(self.tab) {
            let script = script.to_owned();
            this.with_tab(move |api, tab| eval_in_frame(api, tab, frame, &script));
        }
    }

    fn evaluate(&self, script: &str, done: crate::browser_engine::EvalDone) {
        self.evaluate_in_frame("0", script, done);
    }

    fn evaluate_in_frame(&self, id: &str, script: &str, done: crate::browser_engine::EvalDone) {
        debug_assert!(on_main_thread());
        let Ok(frame) = id.parse::<ne_frame_id>() else {
            done(Err(format!("There is no frame {id}.")));
            return;
        };
        let (Some(api), Some(tab)) = (api(), self.tab()) else {
            done(Err("The page has closed.".into()));
            return;
        };
        unsafe extern "C" fn finished(user_data: *mut c_void, status: ne_status, json: *const c_char) {
            // SAFETY: `user_data` is the box made below, given back exactly once.
            let done = unsafe { Box::from_raw(user_data as *mut crate::browser_engine::EvalDone) };
            let result = if status == NE_OK && !json.is_null() {
                // SAFETY: a NUL-terminated string valid during the call.
                Ok(unsafe { std::ffi::CStr::from_ptr(json) }.to_string_lossy().into_owned())
            } else if status == NE_ERR_GONE {
                Err("The page (or its frame) went away before it answered.".into())
            } else {
                Err(format!("The page couldn't run the script ({status})."))
            };
            done(result);
        }
        let user_data = Box::into_raw(Box::new(done)) as *mut c_void;
        // SAFETY: a live tab on the main thread; the engine calls `finished`
        // exactly once with `user_data` (NE_ERR_GONE if the frame or its
        // renderer goes away first).
        unsafe { (api.ne_tab_eval_in_frame)(tab, frame, ne_string_view::new(script), NE_WORLD_APP, Some(finished), user_data) };
    }

    fn frames(&self) -> Vec<FrameInfo> {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return Vec::new() };
        unsafe extern "C" fn collect(user_data: *mut c_void, frame: ne_frame_id, url: ne_string_view, is_main: bool) {
            // SAFETY: `user_data` is the Vec below, for the synchronous call.
            let frames = unsafe { &mut *(user_data as *mut Vec<FrameInfo>) };
            // SAFETY: the URL is valid during the callback.
            frames.push(FrameInfo { id: frame.to_string(), url: unsafe { url.to_string_lossy() }, main: is_main });
        }
        let mut frames: Vec<FrameInfo> = Vec::new();
        // SAFETY: a live tab; `frames` outlives the synchronous call.
        unsafe { (api.ne_tab_for_each_frame)(tab, Some(collect), &mut frames as *mut _ as *mut c_void) };
        frames.sort_by_key(|frame| !frame.main);
        frames
    }

    fn resized(&self) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let (size, scale) = {
            let sink = self.sink.lock().unwrap();
            (sink.view_size, sink.scale)
        };
        // SAFETY: a live tab, main thread.
        unsafe { (api.ne_tab_set_view_size)(tab, size.0.max(1) as f64, size.1.max(1) as f64, scale as f64) };
    }

    fn screen_info_changed(&self) {
        self.resized();
    }

    fn set_focus(&self, focused: bool) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: a live tab, main thread.
            unsafe { (api.ne_tab_set_focus)(tab, focused) };
        }
    }

    fn send_mouse(&self, input: &MouseInput) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let button = |button: gpui_kit::MouseButton| match button {
            gpui_kit::MouseButton::Middle => 1,
            gpui_kit::MouseButton::Right => 2,
            _ => 0,
        };
        let mut event = ne_input_event {
            kind: match input.kind {
                MouseKind::Move => NE_INPUT_MOUSE_MOVE,
                MouseKind::Leave => NE_INPUT_MOUSE_LEAVE,
                MouseKind::Down => NE_INPUT_MOUSE_DOWN,
                MouseKind::Up => NE_INPUT_MOUSE_UP,
            },
            modifiers: modifiers(&input.modifiers),
            x: input.x as f64,
            y: input.y as f64,
            button: button(input.button),
            click_count: input.click_count as i32,
            ..Default::default()
        };
        if input.kind == MouseKind::Move {
            // The engine reads a held button from a move's click count.
            match input.pressed {
                Some(pressed) => {
                    event.button = button(pressed);
                    event.click_count = 1;
                }
                None => event.click_count = 0,
            }
        }
        // SAFETY: a live tab; the event is valid for the call.
        unsafe { (api.ne_tab_send_input)(tab, &event) };
    }

    fn send_wheel(&self, input: &WheelInput) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let event = ne_input_event {
            kind: NE_INPUT_WHEEL,
            modifiers: modifiers(&input.modifiers),
            x: input.x as f64,
            y: input.y as f64,
            delta_x: input.delta_x as f64,
            delta_y: input.delta_y as f64,
            precise: input.precise,
            phase: input.phase,
            momentum_phase: input.momentum_phase,
            ..Default::default()
        };
        // SAFETY: a live tab; the event is valid for the call.
        unsafe { (api.ne_tab_send_input)(tab, &event) };
    }

    fn send_pinch(&self, input: &PinchInput) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let event = ne_input_event {
            kind: NE_INPUT_PINCH,
            modifiers: modifiers(&input.modifiers),
            x: input.x as f64,
            y: input.y as f64,
            delta_x: input.scale as f64,
            phase: match input.phase {
                PinchPhase::Begin => 1,
                PinchPhase::Update => 2,
                PinchPhase::End => 3,
            },
            ..Default::default()
        };
        // SAFETY: a live tab; the event is valid for the call.
        unsafe { (api.ne_tab_send_input)(tab, &event) };
    }

    fn send_key(&self, input: &KeyInput) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let kind = match input.kind {
            KeyKind::Down => NE_INPUT_KEY_DOWN,
            KeyKind::Up => NE_INPUT_KEY_UP,
            // Modifier changes alone: the next key event carries the flags.
            KeyKind::FlagsChanged => return,
        };
        let mut flags = 0;
        if input.flags & key_flags::SHIFT != 0 {
            flags |= NE_MODIFIER_SHIFT;
        }
        if input.flags & key_flags::CONTROL != 0 {
            flags |= NE_MODIFIER_CONTROL;
        }
        if input.flags & key_flags::OPTION != 0 {
            flags |= NE_MODIFIER_ALT;
        }
        if input.flags & key_flags::COMMAND != 0 {
            flags |= NE_MODIFIER_COMMAND;
        }
        let event = ne_input_event {
            kind,
            modifiers: flags,
            native_key_code: input.key_code as i32,
            text: ne_string_view::new(&input.text),
            unmodified_text: ne_string_view::new(&input.unmodified_text),
            flags: if input.no_char { NE_INPUT_FLAG_NO_CHAR } else { 0 },
            ..Default::default()
        };
        // SAFETY: a live tab; the event and its strings are valid for the call.
        unsafe { (api.ne_tab_send_input)(tab, &event) };
    }

    fn edit(&self, command: EditCommand) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let command = match command {
            EditCommand::Undo => NE_EDIT_UNDO,
            EditCommand::Redo => NE_EDIT_REDO,
            EditCommand::Cut => NE_EDIT_CUT,
            EditCommand::Copy => NE_EDIT_COPY,
            EditCommand::Paste => NE_EDIT_PASTE,
            EditCommand::SelectAll => NE_EDIT_SELECT_ALL,
        };
        // SAFETY: a live tab, main thread.
        unsafe { (api.ne_tab_edit)(tab, command) };
    }

    fn close(&self) {
        let Some(api) = api() else { return };
        if !on_main_thread() {
            if let Some(this) = arc_of_any_thread(self.tab) {
                on_main(move || this.close());
            }
            return;
        }
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let tab = self.tab as *mut ne_tab;
        // The engine gives held frames back as the tab goes.
        let _ = self.sink.lock().unwrap().take_held();
        ENGINE.with_borrow_mut(|engine| {
            if let Some(engine) = engine {
                engine.tabs.remove(&self.tab);
            }
        });
        HANDLES.lock().unwrap().remove(&self.tab);
        // SAFETY: a live tab, main thread; nothing uses it afterwards.
        unsafe {
            (api.ne_tab_set_presenter)(tab, std::ptr::null());
            (api.ne_tab_close)(tab);
        }
        self.presenter.lock().unwrap().take();
    }

    fn is_valid(&self) -> bool {
        !self.closed.load(Ordering::Acquire)
    }

    fn supports_ime(&self) -> bool {
        true
    }

    fn send_text(&self, text: &str) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        for character in text.chars() {
            let character = character.to_string();
            let event = ne_input_event {
                kind: NE_INPUT_CHAR,
                text: ne_string_view::new(&character),
                unmodified_text: ne_string_view::new(&character),
                ..Default::default()
            };
            // SAFETY: a live tab; the event is valid for the call.
            unsafe { (api.ne_tab_send_input)(tab, &event) };
        }
    }

    fn ime_set_composition(&self, text: &str, selection: std::ops::Range<usize>, replace: Option<std::ops::Range<usize>>) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let (start, end) = replace.map_or((-1, -1), |range| (range.start as i32, range.end as i32));
        // SAFETY: a live tab, main thread; the text is borrowed for the call.
        unsafe {
            (api.ne_tab_ime_set_composition)(tab, ne_string_view::new(text), selection.start as i32, selection.end as i32, start, end)
        };
    }

    fn ime_commit(&self, text: &str, replace: Option<std::ops::Range<usize>>) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let (start, end) = replace.map_or((-1, -1), |range| (range.start as i32, range.end as i32));
        // SAFETY: as above.
        unsafe { (api.ne_tab_ime_commit)(tab, ne_string_view::new(text), start, end) };
    }

    fn ime_finish(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: as above.
            unsafe { (api.ne_tab_ime_finish)(tab) };
        }
    }

    fn ime_cancel(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: as above.
            unsafe { (api.ne_tab_ime_cancel)(tab) };
        }
    }

    fn ime_caret_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return None };
        let mut rect = ne_rect::default();
        // SAFETY: a live tab; `rect` outlives the call.
        let ok = unsafe { (api.ne_tab_ime_caret_rect)(tab, &mut rect) };
        ok.then_some((rect.x as f32, rect.y as f32, rect.width as f32, rect.height as f32))
    }

    fn set_audio_muted(&self, muted: bool) -> bool {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return false };
        let Some(set) = api.ne_tab_set_audio_muted else { return false };
        // SAFETY: a live tab, main thread.
        unsafe { set(tab, muted) };
        true
    }

    fn audible(&self) -> Option<bool> {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return None };
        // SAFETY: a live tab, main thread.
        api.ne_tab_is_audible.map(|audible| unsafe { audible(tab) })
    }

    fn media_control(&self, pause: bool) -> bool {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return false };
        let Some(control) = api.ne_tab_media_control else { return false };
        // SAFETY: a live tab, main thread.
        unsafe { control(tab, if pause { engine_sys::NE_MEDIA_PAUSE } else { engine_sys::NE_MEDIA_RESUME }) };
        true
    }

    fn zoom(&self) -> f64 {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return 1.0 };
        // SAFETY: a live tab, main thread.
        unsafe { (api.ne_tab_get_zoom)(tab) }
    }

    fn set_zoom(&self, factor: f64) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: a live tab, main thread.
            unsafe { (api.ne_tab_set_zoom)(tab, factor) };
        }
    }

    fn set_surface_color(&self, rgb: [u8; 3]) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: a live tab, main thread.
            unsafe { (api.ne_tab_set_surface_color)(tab, argb(rgb)) };
        }
    }

    fn find(&self, text: &str, forward: bool, next: bool) {
        let (Some(api), Some(tab)) = (api(), self.tab()) else { return };
        let mut flags = 0;
        if forward {
            flags |= NE_FIND_FORWARD;
        }
        if next {
            flags |= NE_FIND_NEXT;
        }
        // SAFETY: a live tab; the text is borrowed for the call.
        unsafe { (api.ne_tab_find)(tab, ne_string_view::new(text), flags) };
    }

    fn stop_finding(&self) {
        if let (Some(api), Some(tab)) = (api(), self.tab()) {
            // SAFETY: a live tab, main thread.
            unsafe { (api.ne_tab_stop_finding)(tab, false) };
        }
    }
}

impl Drop for NotolibraPage {
    fn drop(&mut self) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        // The last handle went without a close: close the tab on the main thread.
        let tab = self.tab;
        let presenter = self.presenter.lock().unwrap().take();
        HANDLES.lock().unwrap().remove(&tab);
        on_main_now(move || {
            let alive = ENGINE.with_borrow_mut(|engine| engine.as_mut().is_some_and(|engine| engine.tabs.remove(&tab).is_some()));
            if let (Some(api), true) = (api(), alive) {
                // SAFETY: the tab is still open (it was registered), main thread.
                unsafe {
                    (api.ne_tab_set_presenter)(tab as *mut ne_tab, std::ptr::null());
                    (api.ne_tab_close)(tab as *mut ne_tab);
                }
            }
            drop(presenter);
        });
    }
}

/// Pages by tab, for calls from other threads (`dark_mode`'s fetches
/// answer from worker threads).
static HANDLES: std::sync::LazyLock<Mutex<HashMap<usize, Weak<NotolibraPage>>>> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn arc_of_any_thread(tab: usize) -> Option<Arc<NotolibraPage>> {
    HANDLES.lock().unwrap().get(&tab).and_then(Weak::upgrade)
}

fn modifiers(modifiers: &gpui_kit::Modifiers) -> u32 {
    let mut flags = 0;
    if modifiers.shift {
        flags |= NE_MODIFIER_SHIFT;
    }
    if modifiers.control {
        flags |= NE_MODIFIER_CONTROL;
    }
    if modifiers.alt {
        flags |= NE_MODIFIER_ALT;
    }
    if modifiers.platform {
        flags |= NE_MODIFIER_COMMAND;
    }
    flags
}

/// Opaque ARGB for an RGB colour.
fn argb([r, g, b]: [u8; 3]) -> u32 {
    0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// How long after a navigation commits the pane may still hold back blank
/// white frames, should the engine never report the page's first paint.
const AWAIT_PAINT_AT_MOST: std::time::Duration = std::time::Duration::from_secs(6);

/// Creates a tab showing `url` in the gpui window `window_view` belongs to.
pub fn create_page(window_view: *mut c_void, url: &str, page: SharedPage, sink: crate::osr::SharedSink) -> Option<PageHandle> {
    let ns_window = ns_window_of(window_view)?;
    let (api, window) = ENGINE.with_borrow_mut(|engine| {
        let engine = engine.as_mut()?;
        let profile = engine.profile?;
        let window = match engine.windows.get(&ns_window) {
            Some(window) => *window,
            None => {
                let mut window = std::ptr::null_mut();
                // SAFETY: a live profile and NSWindow, main thread.
                let status = unsafe { (engine.api.ne_window_create)(profile, ns_window as *mut c_void, &mut window) };
                if status != NE_OK {
                    log::error!("NotolibraEngine: ne_window_create failed ({status})");
                    return None;
                }
                engine.windows.insert(ns_window, window);
                window
            }
        };
        Some((engine.api, window))
    })?;
    let config = ne_tab_config {
        size: size_of::<ne_tab_config>(),
        url: ne_string_view::new(url),
        background: false,
        // Pages without a background of their own draw white, as on the
        // web (a theme colour there would put their black text on it).
        background_color_argb: 0xFFFF_FFFF,
        // Wherever the page has nothing to show yet, and the engine's own
        // documents (about:blank, error pages): the theme's surface.
        surface_color_argb: browser_engine::surface_color().map(argb).unwrap_or(0),
    };
    let mut tab = std::ptr::null_mut();
    // SAFETY: a live window, main thread; the config is valid for the call.
    let status = unsafe { (api.ne_tab_create)(window, &config, &mut tab) };
    if status != NE_OK || tab.is_null() {
        log::error!("NotolibraEngine: ne_tab_create failed ({status})");
        return None;
    }
    Some(attach(api, tab, page, sink))
}

/// Shows a tab the engine opened for a page (`NE_UI_NEW_TAB`, accepted in
/// `on_ui_request`): `tab` is the request's `new_tab`.
pub fn adopt_page(tab: usize, page: SharedPage, sink: crate::osr::SharedSink) -> Option<PageHandle> {
    let api = api()?;
    Some(attach(api, tab as *mut ne_tab, page, sink))
}

/// Registers a live tab as `page`'s and presents its frames into `sink`.
fn attach(api: &'static Api, tab: *mut ne_tab, page: SharedPage, sink: crate::osr::SharedSink) -> PageHandle {
    let handle =
        Arc::new(NotolibraPage { tab: tab as usize, sink: sink.clone(), closed: AtomicBool::new(false), presenter: Mutex::new(None) });
    ENGINE.with_borrow_mut(|engine| {
        if let Some(engine) = engine {
            engine.tabs.insert(tab as usize, TabEntry { page: Arc::downgrade(&page), handle: Arc::downgrade(&handle), loading: false });
        }
    });
    // SAFETY: a live tab.
    let tab_id = unsafe { (api.ne_tab_id)(tab) };
    PAGES_BY_ID.lock().unwrap().insert(tab_id, Arc::downgrade(&page));
    HANDLES.lock().unwrap().insert(tab as usize, Arc::downgrade(&handle));
    let presenter = Box::new(Presenter { tab: tab as usize, sink, page: Arc::downgrade(&page) });
    let user_data = &*presenter as *const Presenter as *mut c_void;
    *handle.presenter.lock().unwrap() = Some(presenter);
    let presenter = ne_presenter {
        size: size_of::<ne_presenter>(),
        user_data,
        on_frame: Some(on_frame),
        on_first_paint: Some(on_first_paint),
        on_cursor: Some(on_cursor),
        on_scroll: None,
        on_background_color: None,
        on_text_input_state: Some(on_text_input_state),
        on_ime_cancel: Some(on_ime_cancel),
        on_tooltip: Some(on_tooltip),
    };
    handle.resized();
    // SAFETY: a live tab; the presenter's user data lives as long as the
    // page (dropped only after the presenter is detached).
    unsafe { (api.ne_tab_set_presenter)(tab, &presenter) };
    handle as PageHandle
}

fn ns_window_of(view: *mut c_void) -> Option<usize> {
    use objc2::{msg_send, runtime::AnyObject};
    if view.is_null() {
        return None;
    }
    // SAFETY: gpui's live view, main thread.
    let window: *mut AnyObject = unsafe { msg_send![view as *mut AnyObject, window] };
    (!window.is_null()).then_some(window as usize)
}

/// The page state and handle for a tab, if it's still open.
fn entry(tab: *mut ne_tab) -> Option<(SharedPage, PageHandle)> {
    ENGINE.with_borrow(|engine| {
        let entry = engine.as_ref()?.tabs.get(&(tab as usize))?;
        Some((entry.page.upgrade()?, entry.handle.upgrade()? as PageHandle))
    })
}

unsafe extern "C" fn on_frame(user_data: *mut c_void, frame: *const ne_frame) {
    // SAFETY: our presenter, alive while attached; the frame is valid for the call.
    let (presenter, frame) = unsafe { (&*(user_data as *const Presenter), &*frame) };
    let content = (
        frame.content_rect.x.max(0.) as usize,
        frame.content_rect.y.max(0.) as usize,
        frame.content_rect.width.max(0.) as usize,
        frame.content_rect.height.max(0.) as usize,
    );
    crate::osr::perf::PRODUCED.store(frame.capture_time_us, std::sync::atomic::Ordering::Relaxed);
    let page = presenter.page.upgrade();
    // A safety net under the engine's paint holding: between a navigation's
    // commit and the engine's report of its first paint, a blank white frame
    // is parked rather than shown (shown at that report if nothing newer
    // came). Never a white frame where the theme should be.
    let awaiting =
        page.as_ref().is_some_and(|page| page.lock().unwrap().awaiting_paint.is_some_and(|since| since.elapsed() < AWAIT_PAINT_AT_MOST));
    let mut sink = presenter.sink.lock().unwrap();
    let first = sink.shown_frame.is_none();
    let release = if awaiting && crate::osr::FrameSink::blank_white(frame.surface, content) {
        log::debug!("NotolibraEngine: blank white frame before the page's first paint, parked");
        sink.park(frame.frame_id, frame.surface, content)
    } else {
        let mut release = sink.take_parked();
        release.extend(sink.show_held_frame(frame.frame_id, frame.surface, content));
        release
    };
    let shown_first = first && sink.shown_frame.is_some();
    drop(sink);
    // The pane reveals a new page once it has a frame to show.
    if shown_first && let Some(page) = &page {
        update(page, |_| {});
    }
    if let Some(api) = api() {
        for id in release {
            // SAFETY: a live tab (the presenter is attached); ids came from it.
            unsafe { (api.ne_tab_release_frame)(presenter.tab as *mut ne_tab, id) };
        }
    }
}

/// gpui's cursor for one of Chromium's (`engine_sys::cursor`).
fn cursor_style(kind: i32) -> gpui_kit::CursorStyle {
    use engine_sys::cursor::*;
    use gpui_kit::CursorStyle;
    match kind {
        HAND => CursorStyle::PointingHand,
        IBEAM => CursorStyle::IBeam,
        VERTICAL_TEXT => CursorStyle::IBeamCursorForVerticalLayout,
        CROSS | CELL => CursorStyle::Crosshair,
        EAST_WEST_RESIZE => CursorStyle::ResizeLeftRight,
        EAST_RESIZE => CursorStyle::ResizeRight,
        WEST_RESIZE => CursorStyle::ResizeLeft,
        COLUMN_RESIZE => CursorStyle::ResizeColumn,
        NORTH_SOUTH_RESIZE => CursorStyle::ResizeUpDown,
        NORTH_RESIZE => CursorStyle::ResizeUp,
        SOUTH_RESIZE => CursorStyle::ResizeDown,
        ROW_RESIZE => CursorStyle::ResizeRow,
        NORTH_EAST_RESIZE | SOUTH_WEST_RESIZE | NORTH_EAST_SOUTH_WEST_RESIZE => CursorStyle::ResizeUpRightDownLeft,
        NORTH_WEST_RESIZE | SOUTH_EAST_RESIZE | NORTH_WEST_SOUTH_EAST_RESIZE => CursorStyle::ResizeUpLeftDownRight,
        GRAB | MOVE => CursorStyle::OpenHand,
        GRABBING => CursorStyle::ClosedHand,
        NOT_ALLOWED | NO_DROP => CursorStyle::OperationNotAllowed,
        COPY => CursorStyle::DragCopy,
        ALIAS => CursorStyle::DragLink,
        CONTEXT_MENU => CursorStyle::ContextualMenu,
        // gpui has no hidden cursor; the pointer stays an arrow.
        _ => CursorStyle::Arrow,
    }
}

/// The page state a presenter callback belongs to.
unsafe fn presenter_page(user_data: *mut c_void) -> Option<SharedPage> {
    // SAFETY: our presenter, alive while attached.
    unsafe { &*(user_data as *const Presenter) }.page.upgrade()
}

unsafe extern "C" fn on_cursor(user_data: *mut c_void, kind: i32) {
    // SAFETY: our presenter, alive while attached.
    let presenter = unsafe { &*(user_data as *const Presenter) };
    let Some(page) = presenter.page.upgrade() else { return };
    let style = cursor_style(kind);
    crate::osr::perf::count(&crate::osr::perf::CURSOR_CALLS);
    crate::osr::perf::cursor(&crate::osr::perf::CURSOR_REPORTED, style);
    let mut inside = false;
    update(&page, |state| {
        state.cursor = Some(style);
        if let Some(cell) = &state.cursor_cell {
            *cell.lock().unwrap() = Some(style);
        }
        inside = state.pointer_inside;
    });
    // Chromium's own view sets the cursor as the renderer reports it. gpui
    // applies a cursor in its next frame, after the pane's poll sees the
    // change (about 11 ms later, measured), through AppKit's cursor rects.
    // So while the pointer is over the page, set it now; the pane's next
    // frame sets the same style.
    if inside {
        let view = presenter.sink.lock().unwrap().surface_view;
        set_cursor_now(view, style);
    }
}

/// Sets the system cursor to `style` now, if the window showing `view` is
/// the key or main window (as gpui sets cursors). Verification runs, whose
/// window is neither, only record when it would have.
fn set_cursor_now(view: usize, style: gpui_kit::CursorStyle) {
    use gpui_kit::CursorStyle;
    use objc2::{class, msg_send, runtime::AnyObject};
    if view == 0 {
        return;
    }
    crate::osr::perf::cursor(&crate::osr::perf::CURSOR_APPLIED, style);
    // SAFETY: AppKit calls on the main thread, where engine callbacks run;
    // `view` is the page's live composition view.
    unsafe {
        let window: *mut AnyObject = msg_send![view as *mut AnyObject, window];
        if window.is_null() {
            return;
        }
        let key: bool = msg_send![window, isKeyWindow];
        let main: bool = msg_send![window, isMainWindow];
        if !key && !main {
            return;
        }
        // gpui's own mapping (`reset_cursor_rects` in gpui-fast-macos), for
        // the styles `cursor_style` gives.
        let cursor: *mut AnyObject = match style {
            CursorStyle::IBeam => msg_send![class!(NSCursor), IBeamCursor],
            CursorStyle::IBeamCursorForVerticalLayout => msg_send![class!(NSCursor), IBeamCursorForVerticalLayout],
            CursorStyle::Crosshair => msg_send![class!(NSCursor), crosshairCursor],
            CursorStyle::ClosedHand => msg_send![class!(NSCursor), closedHandCursor],
            CursorStyle::OpenHand => msg_send![class!(NSCursor), openHandCursor],
            CursorStyle::PointingHand => msg_send![class!(NSCursor), pointingHandCursor],
            CursorStyle::ResizeLeftRight | CursorStyle::ResizeColumn => msg_send![class!(NSCursor), resizeLeftRightCursor],
            CursorStyle::ResizeUpDown | CursorStyle::ResizeRow => msg_send![class!(NSCursor), resizeUpDownCursor],
            CursorStyle::ResizeLeft => msg_send![class!(NSCursor), resizeLeftCursor],
            CursorStyle::ResizeRight => msg_send![class!(NSCursor), resizeRightCursor],
            CursorStyle::ResizeUp => msg_send![class!(NSCursor), resizeUpCursor],
            CursorStyle::ResizeDown => msg_send![class!(NSCursor), resizeDownCursor],
            CursorStyle::ResizeUpLeftDownRight => msg_send![class!(NSCursor), _windowResizeNorthWestSouthEastCursor],
            CursorStyle::ResizeUpRightDownLeft => msg_send![class!(NSCursor), _windowResizeNorthEastSouthWestCursor],
            CursorStyle::OperationNotAllowed => msg_send![class!(NSCursor), operationNotAllowedCursor],
            CursorStyle::DragLink => msg_send![class!(NSCursor), dragLinkCursor],
            CursorStyle::DragCopy => msg_send![class!(NSCursor), dragCopyCursor],
            CursorStyle::ContextualMenu => msg_send![class!(NSCursor), contextualMenuCursor],
            _ => msg_send![class!(NSCursor), arrowCursor],
        };
        if !cursor.is_null() {
            let _: () = msg_send![cursor, set];
        }
    }
}

unsafe extern "C" fn on_text_input_state(user_data: *mut c_void, kind: i32, _flags: u32) {
    // SAFETY: forwarded.
    if let Some(page) = unsafe { presenter_page(user_data) } {
        // Password fields take no input method, as in AppKit.
        let text = kind != NE_TEXT_INPUT_NONE && kind != NE_TEXT_INPUT_PASSWORD;
        let editable = kind != NE_TEXT_INPUT_NONE;
        update(&page, |state| {
            state.text_input = text;
            state.editable = editable;
        });
    }
}

unsafe extern "C" fn on_ime_cancel(user_data: *mut c_void) {
    // SAFETY: forwarded.
    if let Some(page) = unsafe { presenter_page(user_data) } {
        log::debug!("NotolibraEngine: the page cancelled the composition");
        update(&page, |_| {});
    }
}

unsafe extern "C" fn on_tooltip(user_data: *mut c_void, text: ne_string_view) {
    // SAFETY: forwarded; the text is valid during the call.
    if let Some(page) = unsafe { presenter_page(user_data) } {
        let text = unsafe { text.to_string_lossy() };
        update(&page, |state| state.tooltip = (!text.is_empty()).then_some(text));
    }
}

/// Pages by `ne_tab_id`, for the request filter on the IO thread.
static PAGES_BY_ID: std::sync::LazyLock<Mutex<HashMap<u64, Weak<Mutex<browser_engine::PageState>>>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

thread_local! {
    /// The last stand-in body the filter answered with on this thread: the
    /// engine copies it after the call returns.
    static FILTER_BODY: RefCell<(String, Vec<u8>)> = const { RefCell::new((String::new(), Vec::new())) };
    /// The last document-start script, valid until the next call.
    static DOCUMENT_START: RefCell<CString> = RefCell::new(CString::default());
}

/// The ad blocker, on the engine's IO thread.
unsafe extern "C" fn filter_request(_: *mut c_void, request: *const ne_request_info, out: *mut ne_filter_response) -> i32 {
    // SAFETY: valid during the call.
    let request = unsafe { &*request };
    let page = PAGES_BY_ID.lock().unwrap().get(&request.tab_id).and_then(Weak::upgrade);
    let top = page.as_ref().map(|page| page.lock().unwrap().url.clone()).unwrap_or_default();
    if top.is_empty() || !crate::ad_block::enabled_for(&top) {
        return NE_FILTER_ALLOW;
    }
    // SAFETY: the strings are valid during the call.
    let (url, initiator, kind, method) = unsafe {
        (
            request.url.to_string_lossy(),
            request.initiator.to_string_lossy(),
            request.resource_type.to_string_lossy(),
            request.method.to_string_lossy().to_ascii_lowercase(),
        )
    };
    let source = if initiator.is_empty() { top.clone() } else { initiator };
    let decision = crate::ad_block::decide(&url, &source, &kind, &method);
    let verdict = match decision {
        crate::ad_block::Decision::Allow => return NE_FILTER_ALLOW,
        crate::ad_block::Decision::Block => {
            log::trace!("blocked {url}");
            NE_FILTER_BLOCK
        }
        crate::ad_block::Decision::Redirect { mime, body } => {
            log::trace!("redirected {url} to a {mime} stand-in");
            FILTER_BODY.with_borrow_mut(|stored| {
                *stored = (mime, body);
                // SAFETY: `out` is valid during the call; the stored body
                // stays until this thread's next call.
                unsafe {
                    (*out).mime_type = ne_string_view::new(&stored.0);
                    (*out).body = stored.1.as_ptr();
                    (*out).body_size = stored.1.len();
                }
            });
            NE_FILTER_RESPOND
        }
    };
    if let Some(page) = page {
        update(&page, |state| state.blocked += 1);
    }
    verdict
}

/// Scriptlets, then Dark Reader, for a frame about to load.
/// Separates document-start parts: the engine runs each as a script of its
/// own (`ne_document_start_fn`). To an engine from before October 19, 2026
/// it is a comment line, and the parts run as one script.
const DOCUMENT_START_SEPARATOR: &str = "\n//\u{1e}\n";

unsafe extern "C" fn document_start(
    _: *mut c_void,
    tab: *mut ne_tab,
    frame: ne_frame_id,
    frame_url: ne_string_view,
    top_url: ne_string_view,
    is_main: bool,
) -> *const c_char {
    // SAFETY: valid during the call.
    let (url, top) = unsafe { (frame_url.to_string_lossy(), top_url.to_string_lossy()) };
    // Element hiding goes in before the page's first paint (it is added
    // again at load start and end; it installs once).
    let hiding = (crate::ad_block::enabled_for(&top) && (url.starts_with("https://") || url.starts_with("http://")))
        .then(|| crate::ad_block::cosmetic_script(&url, is_main))
        .flatten();
    // Each part runs as a script of its own (`DOCUMENT_START_SEPARATOR`),
    // in order: site styles first, then the rest.
    let parts: Vec<String> = [
        // Before any page script can look for it.
        Some(browser_engine::CHROME_OBJECT_SCRIPT.to_owned()),
        crate::site_styles::document_start_script(&url),
        crate::ad_block::scriptlet_script(&url, &top),
        hiding,
        crate::dark_mode::document_start_script(&url, &top, is_main, &frame.to_string()),
        // PDFs in <embed> and <object> become frames the engine answers.
        (url.starts_with("https://") || url.starts_with("http://")).then(|| browser_engine::PDF_EMBED_SCRIPT.to_owned()),
        // What the frame's media play, for the ribbon's Audio panel, at
        // the page's volume (`crate::audio`).
        Some(browser_engine::audio_script_with(entry(tab).map_or(1., |(page, _)| page.lock().unwrap().audio.gain()))),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        return std::ptr::null();
    }
    // Separate scripts (`ne_document_start_fn`): an exception in one part
    // can't keep the others out. Until October 19, 2026 the parts were one
    // script, and a part after Dark Reader's apply call (which had no
    // semicolon) was parsed as a call of its result and threw.
    let script = CString::new(parts.join(DOCUMENT_START_SEPARATOR)).unwrap_or_default();
    DOCUMENT_START.with_borrow_mut(|stored| {
        *stored = script;
        stored.as_ptr()
    })
}

/// Downloads by id, with the page they came from, their file name and
/// address.
static DOWNLOADS: std::sync::LazyLock<Mutex<HashMap<u64, (Weak<Mutex<browser_engine::PageState>>, String, String)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Stops a download the app accepted.
pub fn cancel_download(id: u64) {
    on_main_now(move || {
        let (Some(api), app) = (api(), APP.load(Ordering::Acquire)) else { return };
        if app != 0 {
            // SAFETY: a live app, main thread.
            unsafe { (api.ne_download_cancel)(app as *mut ne_app, id) };
        }
    });
}

unsafe extern "C" fn on_download_updated(_: *mut c_void, id: u64, state: i32, received: i64, total: i64, path: ne_string_view) {
    let Some((page, file_name, url)) = DOWNLOADS.lock().unwrap().get(&id).cloned() else { return };
    // SAFETY: valid during the callback.
    let path = PathBuf::from(unsafe { path.to_string_lossy() });
    let state = match state {
        NE_DOWNLOAD_COMPLETE => DownloadState::Complete,
        NE_DOWNLOAD_CANCELLED => DownloadState::Cancelled,
        NE_DOWNLOAD_INTERRUPTED => DownloadState::Interrupted,
        _ => DownloadState::InProgress,
    };
    if state != DownloadState::InProgress {
        log::info!("download {id} {state:?}: {} ({received} bytes)", path.display());
    }
    let status = DownloadStatus { id, path, received: received.max(0) as u64, total: (total > 0).then_some(total as u64), state };
    // The toolbar's downloads list, app-wide.
    let name = status.path.file_name().map(|name| name.to_string_lossy().into_owned()).filter(|name| !name.is_empty()).unwrap_or(file_name);
    browser_engine::record_download(browser_engine::DownloadEntry {
        id,
        file_name: name,
        url,
        path: status.path.clone(),
        received: status.received,
        total: status.total,
        state,
    });
    let Some(page) = page.upgrade() else { return };
    update(&page, |page| match page.downloads.iter_mut().find(|download| download.id == id) {
        Some(download) => *download = status,
        None => page.downloads.push(status),
    });
}

/// The page's renderer went away: the pane shows its crashed page. Not
/// while it shows a PDF, which doesn't need the renderer.
unsafe extern "C" fn on_renderer_gone(_: *mut c_void, tab: *mut ne_tab, reason: i32) {
    let Some((page, _)) = entry(tab) else { return };
    let reason = match reason {
        NE_RENDERER_CRASHED => browser_engine::RendererGone::Crashed,
        NE_RENDERER_KILLED => browser_engine::RendererGone::Killed,
        NE_RENDERER_OUT_OF_MEMORY => browser_engine::RendererGone::OutOfMemory,
        _ => browser_engine::RendererGone::Other,
    };
    update(&page, |state| {
        log::warn!("page renderer gone ({reason:?}): {}", state.url);
        if state.pdf.is_none() {
            state.crashed = Some(reason);
        }
        state.loading = false;
    });
}

/// A PDF the main frame opened (`ne_pdf_event`): its file as the engine
/// saves it, and the commit of the document that shows it.
unsafe extern "C" fn on_pdf(_: *mut c_void, tab: *mut ne_tab, event: *const ne_pdf_event) {
    let Some((page, _)) = entry(tab) else { return };
    // SAFETY: valid during the callback.
    let event = unsafe { &*event };
    // SAFETY: the strings are valid during the callback.
    let (url, path, file_name) = unsafe { (event.url.to_string_lossy(), event.path.to_string_lossy(), event.file_name.to_string_lossy()) };
    let file = browser_engine::WebPdf {
        id: event.pdf_id,
        url,
        path: PathBuf::from(path),
        file_name,
        received: event.received_bytes.max(0) as u64,
        total: (event.total_bytes > 0).then_some(event.total_bytes as u64),
        state: match event.state {
            NE_DOWNLOAD_COMPLETE => DownloadState::Complete,
            NE_DOWNLOAD_CANCELLED => DownloadState::Cancelled,
            NE_DOWNLOAD_INTERRUPTED => DownloadState::Interrupted,
            _ => DownloadState::InProgress,
        },
    };
    match event.kind {
        NE_PDF_STARTED => log::info!("pdf: {} opens in the PDF view; saving to {}", file.url, file.path.display()),
        NE_PDF_FINISHED => log::info!("pdf: {} saved: {:?}, {} bytes", file.url, file.state, file.received),
        NE_PDF_COMMITTED => log::info!("pdf: the page shows {} ({:?})", file.url, file.state),
        _ => {}
    }
    update(&page, |state| {
        if let Some(shown) = state.pdf.as_mut().filter(|shown| shown.id == file.id) {
            *shown = file.clone();
        }
        match state.pdf_files.iter_mut().find(|known| known.id == file.id) {
            Some(known) => *known = file.clone(),
            None => {
                state.pdf_files.push(file.clone());
                if state.pdf_files.len() > 8 {
                    state.pdf_files.remove(0);
                }
            }
        }
        if event.kind == NE_PDF_COMMITTED {
            state.pdf_committing = Some(file.id);
            state.pdf = Some(file);
            state.pdf_leaving = None;
            state.crashed = None;
        }
    });
}

unsafe extern "C" fn on_favicon(_: *mut c_void, tab: *mut ne_tab, url: ne_string_view, png: *const u8, size: usize) {
    let Some((page, _)) = entry(tab) else { return };
    if png.is_null() || size == 0 {
        return;
    }
    // SAFETY: `size` bytes, valid during the callback.
    let bytes = unsafe { std::slice::from_raw_parts(png, size) }.to_vec();
    // SAFETY: valid during the callback.
    let icon_url = unsafe { url.to_string_lossy() };
    update(&page, |state| {
        state.favicon = Some(Arc::new(bytes));
        state.favicon_url = icon_url;
    });
}

/// The engine's paint holding ended (a navigation's first contentful
/// paint, or it gave up): the page has content to show.
unsafe extern "C" fn on_first_paint(user_data: *mut c_void, background: u32) {
    // SAFETY: our presenter, alive while attached.
    let presenter = unsafe { &*(user_data as *const Presenter) };
    log::debug!("NotolibraEngine: first paint, background {background:08x} (tab {:x})", presenter.tab);
    if let Some(page) = presenter.page.upgrade() {
        update(&page, |state| {
            state.painted = true;
            state.awaiting_paint = None;
            // A new document painted: the crashed page, or the PDF view of
            // the document it replaced, gives way to it.
            state.crashed = None;
            if state.pdf_leaving.take().is_some() {
                state.pdf = None;
            }
        });
    }
    let release = presenter.sink.lock().unwrap().show_parked();
    if let Some(api) = api() {
        for id in release {
            // SAFETY: a live tab (the presenter is attached); ids came from it.
            unsafe { (api.ne_tab_release_frame)(presenter.tab as *mut ne_tab, id) };
        }
    }
}

unsafe extern "C" fn on_navigation_state(
    _: *mut c_void,
    tab: *mut ne_tab,
    url: ne_string_view,
    title: ne_string_view,
    loading: bool,
    can_go_back: bool,
    can_go_forward: bool,
) {
    let Some((page, _)) = entry(tab) else { return };
    // SAFETY: valid during the callback.
    let (url, title) = unsafe { (url.to_string_lossy(), title.to_string_lossy()) };
    let finished = ENGINE.with_borrow_mut(|engine| {
        let entry = engine.as_mut()?.tabs.get_mut(&(tab as usize))?;
        let finished = entry.loading && !loading;
        entry.loading = loading;
        Some(finished)
    }) == Some(true);
    update(&page, |state| {
        // A page that finished loading shows, painted or not.
        state.painted |= finished;
        state.url = url;
        state.title = title;
        state.loading = loading;
        state.can_go_back = can_go_back;
        state.can_go_forward = can_go_forward;
        // History reads the page's address and title as they change.
        let event = browser_data::tracker::NavigationEvent::State { url: state.url.clone(), title: state.title.clone(), loading };
        browser_engine::push_navigation(state, event);
    });
    if finished {
        let state = page.lock().unwrap();
        log::info!("page loaded: {} ({})", state.url, state.title);
    }
}

unsafe extern "C" fn on_find_result(_: *mut c_void, tab: *mut ne_tab, ordinal: i32, matches: i32, _final_update: bool) {
    if let Some((page, _)) = entry(tab) {
        update(&page, |state| state.find = Some((ordinal, matches)));
    }
}

unsafe extern "C" fn on_console_message(
    _: *mut c_void,
    tab: *mut ne_tab,
    frame: ne_frame_id,
    _level: i32,
    message: ne_string_view,
    _source: ne_string_view,
    _line: i32,
) -> bool {
    let Some((page, handle)) = entry(tab) else { return false };
    // SAFETY: valid during the callback.
    let message = unsafe { message.to_string_lossy() };
    browser_engine::console_message(&page, &handle, &message, Some(&frame.to_string()))
}

unsafe extern "C" fn on_load_event(_: *mut c_void, tab: *mut ne_tab, frame: ne_frame_id, is_main: bool, kind: i32, url: ne_string_view) {
    let Some((page, handle)) = entry(tab) else { return };
    // SAFETY: valid during the callback.
    let url = unsafe { url.to_string_lossy() };
    if is_main && crate::osr::flash::on() {
        let what = match kind {
            NE_LOAD_NAVIGATION_STARTED => "started",
            NE_LOAD_COMMITTED => "committed",
            NE_LOAD_FINISHED => "finished",
            _ => "load event",
        };
        crate::osr::flash::push(crate::osr::flash::Event::Note(std::time::Instant::now(), format!("{what} {url}")));
    }
    match kind {
        NE_LOAD_NAVIGATION_STARTED => {
            // A new page: its count starts again.
            update(&page, |state| {
                state.blocked = 0;
                state.dark = Default::default();
                browser_engine::push_navigation(state, browser_data::tracker::NavigationEvent::Started);
            });
        }
        NE_LOAD_COMMITTED | NE_LOAD_FINISHED => {
            if kind == NE_LOAD_COMMITTED && is_main {
                // A visit, for history (`browsing::recorder`); a new document,
                // whose first paint the engine reports (`on_first_paint`).
                update(&page, |state| {
                    browser_engine::push_navigation(state, browser_data::tracker::NavigationEvent::Committed { url: url.clone() });
                    state.awaiting_paint = Some(std::time::Instant::now());
                    // A document other than the PDF the engine just
                    // reported: the PDF view stays until it paints.
                    if state.pdf_committing.take().is_none() && state.pdf.is_some() && state.pdf_leaving.is_none() {
                        state.pdf_leaving = Some(std::time::Instant::now());
                    }
                });
            }
            let top = if is_main { url.clone() } else { page.lock().unwrap().url.clone() };
            let frame = frame.to_string();
            if kind == NE_LOAD_COMMITTED {
                browser_engine::frame_committed(&page, &handle, &frame, is_main);
                browser_engine::load_started(&handle, &frame, &url, &top, is_main);
            } else {
                browser_engine::load_finished(&handle, &frame, &url, &top, is_main);
            }
        }
        _ => {}
    }
}

fn respond(id: ne_request_id, accept: bool, text: Option<&str>) {
    let (Some(api), app) = (api(), APP.load(Ordering::Acquire)) else { return };
    if app == 0 {
        return;
    }
    let response = ne_ui_response { accept, text: text.map(ne_string_view::new).unwrap_or(ne_string_view::EMPTY), ..Default::default() };
    // SAFETY: a live app, main thread; the response is valid for the call.
    unsafe { (api.ne_ui_respond)(app as *mut ne_app, id, &response) };
}

unsafe extern "C" fn on_request(_: *mut c_void, request: *const ne_ui_request) {
    // SAFETY: valid during the callback.
    let request = unsafe { &*request };
    let id = request.id;
    // SAFETY: the strings are valid during the callback.
    let (origin, message, detail) =
        unsafe { (request.origin.to_string_lossy(), request.message.to_string_lossy(), request.detail.to_string_lossy()) };
    let Some((page, handle)) = entry(request.tab) else {
        on_main(move || respond(id, false, None));
        return;
    };
    match request.kind {
        NE_UI_JS_ALERT | NE_UI_JS_CONFIRM | NE_UI_JS_PROMPT => {
            let kind = match request.kind {
                NE_UI_JS_CONFIRM => DialogKind::Confirm,
                NE_UI_JS_PROMPT => DialogKind::Prompt,
                _ => DialogKind::Alert,
            };
            log::info!("page dialog {kind:?}: {message}");
            let dialog = PendingDialog::new(kind, message, detail, origin, Some(id), move |accepted, text| {
                let text = text.map(str::to_owned);
                on_main_now(move || respond(id, accepted, text.as_deref()));
            });
            update(&page, |state| state.dialogs.push(dialog));
        }
        NE_UI_NEW_TAB => {
            // No separate browser windows: new windows and popups open as
            // tabs beside the opener (the workspace's, from `opened`). The
            // engine's own page for it is adopted, so `window.opener` and a
            // POSTed form's target still work.
            let tab = (!request.new_tab.is_null()).then_some(request.new_tab as usize);
            let background = request.disposition == NE_DISPOSITION_BACKGROUND_TAB;
            log::info!("new tab for {message} (disposition {}, adopted: {})", request.disposition, tab.is_some());
            drop(handle);
            // After the engine's call returns.
            on_main(move || {
                // Declined (no page offered): the engine closes it, and the
                // new tab loads the address itself.
                respond(id, tab.is_some(), None);
                update(&page, |state| state.opened.push(OpenedTab { url: message, tab, background }));
            });
        }
        NE_UI_JS_BEFOREUNLOAD => {
            // Leave the page (no prompt yet).
            on_main(move || respond(id, true, None));
        }
        kind => match page_request(request, kind, origin, message, detail) {
            Some(kind) => {
                update(&page, |state| state.requests.push(PageRequest { id, kind }));
            }
            None => {
                log::info!("NotolibraEngine: declining request kind {kind}");
                on_main(move || respond(id, false, None));
            }
        },
    }
}

/// A request's menu items.
unsafe fn menu_entries(request: &ne_ui_request) -> Vec<MenuEntry> {
    if request.items.is_null() {
        return Vec::new();
    }
    // SAFETY: `item_count` items, valid during the callback.
    let items = unsafe { std::slice::from_raw_parts(request.items, request.item_count) };
    items
        .iter()
        .map(|item| MenuEntry {
            id: item.command_id,
            // SAFETY: valid during the callback.
            label: unsafe { item.label.to_string_lossy() },
            enabled: item.enabled,
            checked: item.checked,
            kind: match item.kind {
                NE_MENU_ITEM_SEPARATOR => MenuEntryKind::Separator,
                NE_MENU_ITEM_GROUP => MenuEntryKind::Group,
                _ => MenuEntryKind::Command,
            },
        })
        .collect()
}

/// Respond helpers for each answer type, on the main thread.
fn answer_with(id: ne_request_id, f: impl FnOnce(&mut ne_ui_response, &mut Vec<String>) + Send + 'static) {
    on_main_now(move || {
        let (Some(api), app) = (api(), APP.load(Ordering::Acquire)) else { return };
        if app == 0 {
            return;
        }
        let mut response = ne_ui_response::default();
        let mut strings: Vec<String> = Vec::new();
        f(&mut response, &mut strings);
        let views: Vec<ne_string_view> = strings.iter().map(|s| ne_string_view::new(s)).collect();
        // Text fields first (user name, password), then paths.
        let mut views = views.into_iter();
        if response.text.length == usize::MAX {
            response.text = views.next().unwrap_or(ne_string_view::EMPTY);
        }
        if response.secret.length == usize::MAX {
            response.secret = views.next().unwrap_or(ne_string_view::EMPTY);
        }
        let paths: Vec<ne_string_view> = views.collect();
        if !paths.is_empty() {
            response.paths = paths.as_ptr();
            response.path_count = paths.len();
        }
        // SAFETY: a live app, main thread; the response and its strings
        // live for the call.
        unsafe { (api.ne_ui_respond)(app as *mut ne_app, id, &response) };
    });
}

/// Marks a response's text (and secret) to be filled from the strings.
const FROM_STRINGS: ne_string_view = ne_string_view { data: std::ptr::null(), length: usize::MAX };

fn page_request(request: &ne_ui_request, kind: i32, origin: String, message: String, detail: String) -> Option<PageRequestKind> {
    let id = request.id;
    // SAFETY: the strings are valid during the callback.
    let (url, src) = unsafe { (request.url.to_string_lossy(), request.src_url.to_string_lossy()) };
    Some(match kind {
        NE_UI_SELECT_POPUP => {
            let anchor = request.anchor;
            PageRequestKind::Select {
                anchor: (anchor.x as f32, anchor.y as f32, anchor.width as f32, anchor.height as f32),
                // SAFETY: valid during the callback.
                entries: unsafe { menu_entries(request) },
                selected: request.selected_index,
                answer: Answer::new(move |choice: Option<Option<i32>>| {
                    let index = choice.flatten();
                    answer_with(id, move |response, _| {
                        response.accept = index.is_some();
                        response.command_id = index.unwrap_or(-1);
                    });
                }),
            }
        }
        NE_UI_CONTEXT_MENU => PageRequestKind::ContextMenu {
            at: (request.anchor.x as f32, request.anchor.y as f32),
            // SAFETY: valid during the callback.
            entries: unsafe { menu_entries(request) },
            link: url,
            media: src,
            answer: Answer::new(move |choice: Option<Option<i32>>| {
                let command = choice.flatten();
                answer_with(id, move |response, _| {
                    response.accept = command.is_some();
                    response.command_id = command.unwrap_or(-1);
                });
            }),
        },
        NE_UI_PERMISSION => PageRequestKind::Permission {
            origin,
            what: detail,
            answer: Answer::new(move |choice: Option<(bool, bool)>| {
                let (allow, remember) = choice.unwrap_or((false, false));
                answer_with(id, move |response, _| {
                    response.accept = allow;
                    response.remember = remember;
                });
            }),
        },
        NE_UI_HTTP_AUTH => PageRequestKind::Auth {
            origin,
            realm: message,
            answer: Answer::new(move |credentials: Option<Option<(String, String)>>| {
                let credentials = credentials.flatten();
                answer_with(id, move |response, strings| {
                    if let Some((user, password)) = credentials {
                        response.accept = true;
                        response.text = FROM_STRINGS;
                        response.secret = FROM_STRINGS;
                        strings.push(user);
                        strings.push(password);
                    }
                });
            }),
        },
        NE_UI_CERTIFICATE_ERROR => PageRequestKind::Certificate {
            url,
            error: detail,
            can_proceed: request.can_proceed,
            answer: Answer::new(move |proceed: Option<bool>| {
                let proceed = proceed.unwrap_or(false);
                answer_with(id, move |response, _| response.accept = proceed);
            }),
        },
        NE_UI_FILE_CHOOSER => PageRequestKind::FileChooser {
            mode: match request.file_mode {
                NE_FILE_OPEN_MULTIPLE => FileMode::OpenMultiple,
                NE_FILE_OPEN_FOLDER => FileMode::Folder,
                NE_FILE_SAVE => FileMode::Save,
                _ => FileMode::Open,
            },
            accept: detail,
            default_name: message,
            answer: Answer::new(move |paths: Option<Vec<PathBuf>>| {
                let paths = paths.unwrap_or_default();
                answer_with(id, move |response, strings| {
                    response.accept = !paths.is_empty();
                    strings.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
                });
            }),
        },
        NE_UI_DOWNLOAD => {
            let download_id = request.download_id;
            let page = entry(request.tab).map(|(page, _)| Arc::downgrade(&page));
            let total = (request.total_bytes > 0).then_some(request.total_bytes as u64);
            let download_url = url.clone();
            PageRequestKind::Download {
                file_name: message,
                url,
                total,
                answer: Answer::new(move |path: Option<Option<PathBuf>>| {
                    let path = path.flatten();
                    if let Some(path) = &path {
                        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                        DOWNLOADS.lock().unwrap().insert(download_id, (page.unwrap_or_default(), name.clone(), download_url.clone()));
                        browser_engine::record_download(browser_engine::DownloadEntry {
                            id: download_id,
                            file_name: name,
                            url: download_url,
                            path: path.clone(),
                            received: 0,
                            total,
                            state: DownloadState::InProgress,
                        });
                    }
                    answer_with(id, move |response, strings| {
                        if let Some(path) = path {
                            response.accept = true;
                            strings.push(path.to_string_lossy().into_owned());
                        }
                    });
                }),
            }
        }
        _ => return None,
    })
}

unsafe extern "C" fn on_cancel(_: *mut c_void, id: ne_request_id) {
    // A dialog the engine withdrew (navigation, the tab closing).
    ENGINE.with_borrow(|engine| {
        let Some(engine) = engine else { return };
        for entry in engine.tabs.values() {
            if let Some(page) = entry.page.upgrade() {
                let mut state = page.lock().unwrap();
                let before = state.dialogs.len() + state.requests.len();
                state.dialogs.retain(|dialog| dialog.request != Some(id));
                // Withdrawn (answering it later does nothing); a pane showing
                // it closes it.
                state.requests.retain(|request| request.id != id);
                state.withdrawn.push(id);
                if state.dialogs.len() + state.requests.len() != before {
                    state.dirty = true;
                }
            }
        }
    });
}
