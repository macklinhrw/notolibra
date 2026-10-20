//! The browser's history, bookmarks and imports in the app: the store
//! (`browser_data`, without gpui) and its interface.
//!
//! - **The store** opens at launch in the support folder
//!   (`browser-data.sqlite`; a verification run's temporary profile). If it
//!   can't open, an in-memory store stands in for the session and the log
//!   says why. Writes go to one background thread in order ([`submit`]);
//!   reads run on gpui's background executor. Views poll
//!   `Store::revision` to refresh.
//! - **Recording** (`recorder`): each browser pane turns its page's
//!   navigation events into visits.
//! - **Bookmarks are notes** in the vault (`notes`; `browser_data::bookmark_notes`):
//!   the star and its editor (`star`) make and edit them, Web bookmarks
//!   (`bookmarks_view`) lists them, suggestions rank them with history.
//! - **The address bar's suggestions** (`address`), the History pane
//!   (`history_view`), importing (`import`, `import_dialog`) and Settings →
//!   Web pages' rows (`settings`).
//! - **Shortcuts** (Firefox's on macOS, which Zen keeps): ⇧⌘H History, ⇧⌘O
//!   Web bookmarks, ⌘D bookmark the page (while a browser pane has focus).
//!   The History and Bookmarks menus have them too.
//!
//! See docs/browser-data.md.

pub mod address;
pub mod bookmarks_browser;
pub mod bookmarks_view;
#[cfg(target_os = "macos")]
pub mod check;
pub mod cookie_check;
pub mod history_view;
pub mod import;
pub mod import_dialog;
pub mod notes;
pub mod recorder;
pub mod settings;
pub mod star;
pub mod ui;

use browser_data::Store;
use browser_data::history::Transition;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

actions!(browsing, [ShowHistory, ShowBookmarks, BookmarkPage, ImportBrowserData, ClearHistory]);

/// What the History and Web bookmarks panes ask of the workspace (besides
/// `ToolEvent::State`, which saves their pane state).
#[derive(Clone, Debug)]
pub enum BrowsingEvent {
    /// Opens an address in the recent browser pane, or a new tab.
    Open { url: String, transition: Transition, new_tab: bool },
    /// Opens a note (a bookmark's), by vault-relative path.
    OpenNote(String),
}

/// A write for the writer thread.
type Job = Box<dyn FnOnce(&Store) + Send>;

struct Shared {
    store: Store,
    writer: Mutex<Sender<Job>>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

/// Opens the store in `support_dir` and starts its writer. Call once at launch.
pub fn init(support_dir: &Path, cx: &mut App) {
    let path = support_dir.join(browser_data::store::FILE_NAME);
    let store = Store::open(&path).unwrap_or_else(|error| {
        log::error!("browser data: can’t open {}: {error}; this session’s history and bookmarks won’t be kept", path.display());
        Store::in_memory().expect("an in-memory store")
    });
    let (sender, receiver) = std::sync::mpsc::channel::<Job>();
    let writer_store = store.clone();
    std::thread::Builder::new()
        .name("browser-data-writer".into())
        .spawn(move || {
            for job in receiver {
                job(&writer_store);
            }
        })
        .expect("start the browser data writer");
    let _ = SHARED.set(Shared { store, writer: Mutex::new(sender) });
    import_dialog::init(cx);
    star::init(cx);
    address::init(cx);
    bookmarks_browser::init(cx);
    cx.bind_keys([
        KeyBinding::new("cmd-shift-h", ShowHistory, None),
        KeyBinding::new("cmd-shift-o", ShowBookmarks, None),
        KeyBinding::new("cmd-d", BookmarkPage, Some("BrowserPane")),
    ]);
}

thread_local! {
    static WORKSPACE: std::cell::RefCell<Option<WeakEntity<crate::workspace::PaneWorkspace>>> = const { std::cell::RefCell::new(None) };
}

/// Remembers the window's workspace (from its render), for opening the
/// import dialog from Settings.
pub fn set_workspace(workspace: WeakEntity<crate::workspace::PaneWorkspace>) {
    WORKSPACE.with(|current| *current.borrow_mut() = Some(workspace));
}

pub fn workspace() -> Option<WeakEntity<crate::workspace::PaneWorkspace>> {
    WORKSPACE.with(|current| current.borrow().clone())
}

/// The store (in memory if `init` hasn't run, as in unit tests).
pub fn store() -> Store {
    match SHARED.get() {
        Some(shared) => shared.store.clone(),
        None => {
            static FALLBACK: OnceLock<Store> = OnceLock::new();
            FALLBACK.get_or_init(|| Store::in_memory().expect("an in-memory store")).clone()
        }
    }
}

/// Runs a write on the store's writer thread, after the ones before it.
pub fn submit(job: impl FnOnce(&Store) + Send + 'static) {
    match SHARED.get() {
        Some(shared) => {
            let _ = shared.writer.lock().unwrap().send(Box::new(job));
        }
        None => job(&store()),
    }
}

/// Waits until the writes submitted so far are done (checks, and quitting).
pub fn flush() {
    let (done, wait) = std::sync::mpsc::channel();
    submit(move |_| {
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(Duration::from_secs(5));
}

/// Transitions the app announced for addresses it is about to open in a
/// pane that doesn't exist yet (`announce`), so the new page's first visit
/// takes it.
fn announcements() -> &'static Mutex<HashMap<String, (Transition, Instant)>> {
    static ANNOUNCED: OnceLock<Mutex<HashMap<String, (Transition, Instant)>>> = OnceLock::new();
    ANNOUNCED.get_or_init(Default::default)
}

/// The next visit to `url` within ten seconds takes `transition` (a
/// bookmark opened from the Bookmarks pane, a typed address).
pub fn announce(url: &str, transition: Transition) {
    let mut announced = announcements().lock().unwrap();
    announced.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(10));
    announced.insert(url.to_owned(), (transition, Instant::now()));
}

/// Takes the transition announced for `url`, if any.
pub fn take_announcement(url: &str) -> Option<Transition> {
    let mut announced = announcements().lock().unwrap();
    announced.remove(url).filter(|(_, at)| at.elapsed() < Duration::from_secs(10)).map(|(transition, _)| transition)
}

/// Where other browsers are looked for: the home folder, or in
/// verification runs `NOTOLIBRA_IMPORT_HOME` (a synthetic profile), else
/// an empty temporary folder, so a check never reads a real profile.
pub fn import_home() -> PathBuf {
    if let Some(home) = std::env::var_os("NOTOLIBRA_IMPORT_HOME") {
        return PathBuf::from(home);
    }
    if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || std::env::var_os("NOTOLIBRA_BACKGROUND").is_some() {
        let empty = std::env::temp_dir().join(format!("notolibra-import-home-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&empty);
        return empty;
    }
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// The History and Bookmarks menus.
pub fn menus() -> Vec<gpui_kit::Menu> {
    use gpui_kit::{Menu, MenuItem};
    vec![
        Menu::new("History").items([
            MenuItem::action("Show All History", ShowHistory),
            MenuItem::action("Clear Recent History…", ClearHistory),
            MenuItem::separator(),
            MenuItem::action("Import from Another Browser…", ImportBrowserData),
        ]),
        Menu::new("Bookmarks").items([MenuItem::action("Bookmark This Page", BookmarkPage), MenuItem::action("Show All Bookmarks", ShowBookmarks)]),
    ]
}

/// "Today, 9:41 AM"-style day headings: Today, Yesterday, else the date.
pub fn day_label(ms: i64, now: chrono::DateTime<chrono::Local>) -> String {
    use chrono::TimeZone as _;
    let Some(day) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    let days = (now.date_naive() - day.date_naive()).num_days();
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if days < 7 => day.format("%A").to_string(),
        _ if day.year_ce() == now.year_ce() => day.format("%A, %B %-d").to_string(),
        _ => day.format("%A, %B %-d, %Y").to_string(),
    }
}

use chrono::Datelike as _;

/// A local time of day: "9:41 AM".
pub fn time_of_day(ms: i64) -> String {
    use chrono::{TimeZone as _, Timelike as _};
    let Some(local) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    note_model::calendar::clock(local.hour() as i64, local.minute() as i64, None)
}

/// A favicon from the store as an image gpui can draw, cached by id.
pub fn icon_image(id: i64) -> Option<std::sync::Arc<gpui_kit::Image>> {
    thread_local! {
        static ICONS: std::cell::RefCell<HashMap<i64, Option<std::sync::Arc<gpui_kit::Image>>>> = Default::default();
    }
    ICONS.with(|icons| {
        icons
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| store().icon(id).ok().flatten().map(|png| std::sync::Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png))))
            .clone()
    })
}

/// A page's favicon as the engine sent it (PNG), cached by its address so
/// every tab showing it shares one image.
pub fn page_icon(icon_url: &str, png: &std::sync::Arc<Vec<u8>>) -> std::sync::Arc<gpui_kit::Image> {
    thread_local! {
        static ICONS: std::cell::RefCell<HashMap<String, std::sync::Arc<gpui_kit::Image>>> = Default::default();
    }
    ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        if let Some(icon) = icons.get(icon_url)
            && icon.bytes() == png.as_slice()
        {
            return icon.clone();
        }
        let icon = std::sync::Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png.to_vec()));
        icons.insert(icon_url.to_owned(), icon.clone());
        icon
    })
}

/// The favicon history keeps for a page address (an unloaded or not yet
/// loaded tab's), looked up once per address.
pub fn stored_page_icon(url: &str) -> Option<std::sync::Arc<gpui_kit::Image>> {
    thread_local! {
        static PLACES: std::cell::RefCell<HashMap<String, Option<i64>>> = Default::default();
    }
    let id = PLACES.with(|places| *places.borrow_mut().entry(url.to_owned()).or_insert_with(|| store().place(url).ok().flatten().and_then(|entry| entry.icon)))?;
    icon_image(id)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{announce, day_label, take_announcement};
    use browser_data::history::Transition;
    use chrono::TimeZone as _;

    #[test]
    fn announcements_are_taken_once() {
        announce("https://a.example/", Transition::Bookmark);
        assert_eq!(take_announcement("https://a.example/"), Some(Transition::Bookmark));
        assert_eq!(take_announcement("https://a.example/"), None);
    }

    #[test]
    fn day_labels() {
        let now = chrono::Local.with_ymd_and_hms(2026, 10, 18, 15, 0, 0).unwrap();
        let at = |y, m, d| chrono::Local.with_ymd_and_hms(y, m, d, 9, 0, 0).unwrap().timestamp_millis();
        assert_eq!(day_label(at(2026, 10, 18), now), "Today");
        assert_eq!(day_label(at(2026, 10, 17), now), "Yesterday");
        assert_eq!(day_label(at(2026, 10, 14), now), "Wednesday");
        assert_eq!(day_label(at(2026, 9, 1), now), "Tuesday, September 1");
        assert_eq!(day_label(at(2025, 9, 1), now), "Monday, September 1, 2025");
    }
}
