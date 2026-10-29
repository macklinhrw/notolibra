//! A file's actions wherever the app shows one by name — a note's link or
//! embed, a chat's file chips, written files and message links: opening it
//! with the system's app, showing it in Finder, and the right-click rows
//! Reveal in Files and Reveal in Finder (Macklin, October 25, 2026: "the
//! logic used should be approximately the same and should be no desync in
//! how regular notes handle these and the chat applet handles these").
//!
//! Which files open where is `vault_index::links::file_opener`; the
//! workspace's `open_note_at` and `follow_destination` apply it.
//! Verification runs only record what would have opened: Finder and the
//! system's apps would be visible windows.

use gpui_kit::*;
use std::path::Path;
use std::sync::Mutex;

/// What verification runs would have opened (`open:…`) or revealed (`finder:…`).
static DONE_FOR_CHECK: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn checking() -> bool {
    std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || std::env::var_os("NOTOLIBRA_BACKGROUND").is_some()
}

fn run(kind: &str, path: &Path, reveal: bool) -> Result<(), String> {
    if checking() {
        log::info!("files: would {kind} {}", path.display());
        DONE_FOR_CHECK.lock().unwrap().push(format!("{kind}:{}", path.display()));
        return Ok(());
    }
    let mut command = std::process::Command::new("/usr/bin/open");
    if reveal {
        command.arg("-R");
    }
    command.arg(path).spawn().map(|_| ()).map_err(|error| error.to_string())
}

/// Opens a document in the system's app for its type.
pub fn open_with_system(path: &Path) -> Result<(), String> {
    run("open", path, false)
}

/// Shows a file or folder selected in a Finder window.
pub fn reveal_in_finder(path: &Path) -> Result<(), String> {
    run("finder", path, true)
}

/// Marks a file downloaded from `url` as macOS marks a browser's downloads
/// (Chrome's `quarantine_mac.mm`): Gatekeeper then checks it before it first
/// runs. Only downloads get the mark. Until October 25, 2026 the bundle's
/// `LSFileQuarantineEnabled` marked every file the app wrote, and every file
/// its children wrote (the terminal, the chat's agents), so packages
/// installed from the terminal had their libraries blocked ("… Not Opened").
pub fn quarantine_download(path: &Path, url: &str) {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSDictionary, NSString};
    if path.as_os_str().is_empty() || !path.exists() {
        return;
    }
    let file = NSString::from_str(&path.to_string_lossy());
    let file: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSURL), fileURLWithPath: &*file] };
    let Some(file) = file else { return };
    // `kLSQuarantine…` keys and the web download type.
    let mut keys = vec![NSString::from_str("LSQuarantineAgentName"), NSString::from_str("LSQuarantineType")];
    let mut values: Vec<Retained<AnyObject>> =
        vec![Retained::into_super(Retained::into_super(NSString::from_str("Notolibra"))), Retained::into_super(Retained::into_super(NSString::from_str("LSQuarantineTypeWebDownload")))];
    let source = NSString::from_str(url);
    let source: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSURL), URLWithString: &*source] };
    if let Some(source) = source.filter(|_| url.starts_with("http")) {
        keys.push(NSString::from_str("LSQuarantineDataURL"));
        values.push(source);
    }
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let values: Vec<&AnyObject> = values.iter().map(|value| &**value).collect();
    let properties = NSDictionary::from_slices(&keys, &values);
    let key = NSString::from_str("NSURLQuarantinePropertiesKey");
    let error: *mut *mut AnyObject = std::ptr::null_mut();
    let done: bool = unsafe { msg_send![&*file, setResourceValue: &*properties, forKey: &*key, error: error] };
    if !done {
        log::warn!("downloads: couldn't mark {} as downloaded", path.display());
    }
}

/// What verification runs would have opened or revealed, since last asked.
pub fn take_for_check() -> Vec<String> {
    std::mem::take(&mut *DONE_FOR_CHECK.lock().unwrap())
}

/// Where a reveal shows a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealIn {
    Files,
    Finder,
}

/// The rows Reveal in Files and Reveal in Finder, each calling `reveal`.
pub fn reveal_rows(menu: ::ui::menu::PopupMenu, reveal: impl Fn(RevealIn, &mut Window, &mut App) + 'static) -> ::ui::menu::PopupMenu {
    use ::ui::menu::{PopupMenuItem, icon};
    let reveal = std::rc::Rc::new(reveal);
    let row = |label: &'static str, name: &str, place: RevealIn| {
        let reveal = reveal.clone();
        PopupMenuItem::new(label).icon(icon(name)).on_click(move |_, window, cx| reveal(place, window, cx))
    };
    menu.item(row("Reveal in Files", "locate-fixed", RevealIn::Files)).item(row("Reveal in Finder", "folder-open", RevealIn::Finder))
}

/// Whether a link's target is a web or other non-file address, which has
/// no place in Files or Finder.
pub fn is_web_link(target: &str) -> bool {
    let lower = target.trim_start_matches('<').to_ascii_lowercase();
    vault_index::links::EXTERNAL_PROTOCOLS.iter().any(|scheme| lower.starts_with(scheme))
}

#[cfg(test)]
mod tests {
    use super::is_web_link;

    #[test]
    fn web_links_are_not_files() {
        assert!(is_web_link("https://example.com"));
        assert!(is_web_link("mailto:a@b.c"));
        assert!(!is_web_link("brain-note:Song"));
        assert!(!is_web_link("Audio/take.mp3"));
        assert!(!is_web_link("file:///Users/me/take.mp3"));
    }

    #[test]
    fn downloads_are_quarantined() {
        let path = std::env::temp_dir().join(format!("notolibra-quarantine-{}.zip", std::process::id()));
        std::fs::write(&path, b"zip").unwrap();
        super::quarantine_download(&path, "https://example.com/a.zip");
        let mark = std::process::Command::new("xattr").args(["-p", "com.apple.quarantine"]).arg(&path).output().unwrap();
        let _ = std::fs::remove_file(&path);
        let mark = String::from_utf8_lossy(&mark.stdout);
        // macOS names the agent from the app's bundle; a test binary has none.
        assert!(mark.split(';').count() >= 3, "quarantine mark: {mark:?}");
    }
}
