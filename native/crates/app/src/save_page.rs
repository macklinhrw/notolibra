//! Save page: the page in a browser pane as a Markdown note in the vault
//! (Macklin, October 21, 2026: "similar to instapaper, but instead in our
//! own system -> in the browser you can click a button that turns the web
//! page into a markdown note"). docs/research/web-clipper/README.md has the
//! research behind it; native/README.md, Saving web pages, the feature.
//!
//! - **In the page:** Defuddle (`assets/defuddle`, unmodified, MIT) runs in
//!   the main frame's isolated app world when Save is pressed: it reads the
//!   page as rendered (after its scripts, with what CSS hides) and returns
//!   the content as standardized HTML with the page's metadata. It fetches
//!   nothing (`useAsync: false`) and is loaded once per document. A
//!   selection, when there is one, is saved instead of the whole page.
//! - **Off the UI thread:** `web_note` converts that HTML to the vault's
//!   Markdown and makes the note; images are downloaded into
//!   `<folder>/attachments` when `savedPageImages` is on, else linked; the
//!   note is created in `savedPagesFolder` (`kind_notes::create`, so it gets
//!   the vault's new-note properties, and ` 2` when the name is taken).
//! - **In the pane:** the toolbar button shows a spinner while saving and a
//!   tick afterwards for that address; pressed again, it opens the note.
//!   The UI thread only sends the script and receives its result.

use crate::browser_pane::{BrowserPane, BrowserPaneEvent};
use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The vendored Defuddle release (assets/defuddle/README.md).
pub const DEFUDDLE_VERSION: &str = "0.19.5";
const DEFUDDLE: &str = include_str!("../assets/defuddle/defuddle.js");
/// How long the page has to answer.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Images downloaded per page, their size and time each.
const MAX_IMAGES: usize = 60;
const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const IMAGE_TIMEOUT: Duration = Duration::from_secs(15);

/// The script run in the page (`assets/save_page/page.js`): Defuddle
/// (loaded once per document, in the isolated world's own global), then
/// the content, metadata and selection, or `{error}` if it threw.
pub fn script() -> &'static str {
    static SCRIPT: OnceLock<String> = OnceLock::new();
    SCRIPT.get_or_init(|| include_str!("../assets/save_page/page.js").replacen("__DEFUDDLE__", DEFUDDLE, 1))
}

/// The page's answer to [`script`]: what it extracted, or why not.
pub fn parse_answer(json: &str) -> Result<web_note::Extracted, String> {
    #[derive(serde::Deserialize)]
    struct Failed {
        error: String,
    }
    if let Ok(Failed { error }) = serde_json::from_str::<Failed>(json) {
        log::warn!("save page: the page's script failed: {error}");
        let first = error.lines().next().unwrap_or("").trim();
        return Err(format!("the page’s script failed ({first})."));
    }
    serde_json::from_str(json).map_err(|e| format!("the page’s answer couldn’t be read ({e})."))
}

/// A page read for the chat (`read_tab`): its title and address, its
/// readable content as Markdown, and the selection's, if any.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    pub title: String,
    pub url: String,
    pub markdown: String,
    pub selection: Option<String>,
}

/// Reads the page in `pane` as `save_page` does (Defuddle in the page),
/// converting it off the UI thread; nothing is written.
pub fn read_page(pane: &BrowserPane, cx: &App) -> Task<Result<PageText, String>> {
    let url = pane.page.lock().unwrap().url.clone();
    if pane.page().is_none() {
        return Task::ready(Err("This tab has no page loaded.".into()));
    }
    if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")) {
        return Task::ready(Err(format!("{url} isn't a web page.")));
    }
    let answer = pane.evaluate(script(), TIMEOUT, cx);
    cx.background_spawn(async move {
        let json = answer.await?;
        let mut extracted = parse_answer(&json)?;
        let selection = extracted.selection.take().filter(|s| !s.trim().is_empty()).map(|html| web_note::convert(&html, Some(&url)).markdown.trim().to_owned());
        let converted = web_note::convert(&extracted.content, Some(&url));
        Ok(PageText { title: extracted.title, url, markdown: converted.markdown.trim().to_owned(), selection })
    })
}

/// A save under way, or done, for the pane's toolbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SaveState {
    #[default]
    Idle,
    Saving,
    /// The address saved, and the note's vault-relative path.
    Saved { url: String, path: String },
}

/// What a save took, for the log and checks.
#[derive(Clone, Debug, Default)]
pub struct SaveTimes {
    /// From the press to the page's answer (Defuddle in the page).
    pub page_ms: f64,
    /// Defuddle's own time, as it reports it.
    pub defuddle_ms: f64,
    /// Conversion and writing, off the UI thread.
    pub write_ms: f64,
    pub images: usize,
}

/// The last save's times (for checks).
pub static LAST_TIMES: Mutex<Option<SaveTimes>> = Mutex::new(None);

impl BrowserPane {
    /// The toolbar's Save page, ⌘⇧S and the page menu's Save page as note.
    pub fn save_page(&mut self, cx: &mut Context<Self>) {
        let url = self.page.lock().unwrap().url.clone();
        if let SaveState::Saved { url: saved, path } = &self.save_state
            && *saved == url
        {
            cx.emit(BrowserPaneEvent::OpenNote(path.clone()));
            return;
        }
        if self.save_state == SaveState::Saving {
            return;
        }
        match self.start_save(cx) {
            Ok(saving) => saving.detach(),
            Err(why) => cx.emit(BrowserPaneEvent::Status(why.into())),
        }
    }

    /// Save page for the agents (`save_web_page`): the note's vault path
    /// once saved, at once when this address was saved already.
    pub fn save_page_as_note(&mut self, cx: &mut Context<Self>) -> Task<Result<String, String>> {
        let url = self.page.lock().unwrap().url.clone();
        match &self.save_state {
            SaveState::Saved { url: saved, path } if *saved == url => Task::ready(Ok(path.clone())),
            SaveState::Saving => Task::ready(Err("This page is being saved already; try again in a moment.".into())),
            _ => self.start_save(cx).unwrap_or_else(|why| Task::ready(Err(why))),
        }
    }

    /// Starts saving the page: Defuddle in the page, then the note off the
    /// UI thread. The task gives the note's vault path, or why it wasn't
    /// saved (also told in the window's status line).
    fn start_save(&mut self, cx: &mut Context<Self>) -> Result<Task<Result<String, String>>, String> {
        let url = self.page.lock().unwrap().url.clone();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("Only web pages can be saved as notes.".into());
        }
        if self.page().is_none() {
            return Err("This tab has no page loaded.".into());
        }
        let Some(vault) = crate::appearance::vault(cx).map(Path::to_path_buf) else {
            return Err("Open a vault to save pages into.".into());
        };
        let settings = crate::appearance::settings(cx);
        let folder = settings.saved_pages_folder.trim().trim_matches('/').to_owned();
        let download = settings.saved_page_images;
        self.save_state = SaveState::Saving;
        cx.notify();

        let started = Instant::now();
        let answer = self.evaluate(script(), TIMEOUT, cx);
        Ok(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let page_ms = started.elapsed().as_secs_f64() * 1000.;
            let saved = match answer {
                Ok(json) => {
                    let page_url = url.clone();
                    cx.background_executor().spawn(async move { write(&json, &page_url, &vault, &folder, download) }).await
                }
                Err(error) => Err(error),
            };
            let result = saved.as_ref().map(|(path, _)| path.clone()).map_err(|error| format!("Couldn’t save this page: {error}"));
            let _ = this.update(cx, |this, cx| {
                match saved {
                    Ok((path, mut times)) => {
                        times.page_ms = page_ms;
                        log::info!(
                            "save page: {path} (page {:.0} ms, Defuddle {:.0} ms, write {:.1} ms, {} images)",
                            times.page_ms,
                            times.defuddle_ms,
                            times.write_ms,
                            times.images
                        );
                        *LAST_TIMES.lock().unwrap() = Some(times);
                        this.save_state = SaveState::Saved { url: url.clone(), path: path.clone() };
                        cx.emit(BrowserPaneEvent::PageSaved(path));
                    }
                    Err(error) => {
                        log::warn!("save page: {error}");
                        this.save_state = SaveState::Idle;
                        cx.emit(BrowserPaneEvent::Status(format!("Couldn’t save this page: {error}").into()));
                    }
                }
                cx.notify();
            });
            result
        }))
    }

    /// The toolbar button's look for the address shown.
    pub(crate) fn save_button_state(&self, url: &str) -> (&'static str, &'static str) {
        match &self.save_state {
            SaveState::Saving => ("loader", "Saving this page as a note…"),
            SaveState::Saved { url: saved, .. } if saved == url => ("file-check", "Saved as a note. Click to open it"),
            _ => ("file-down", "Save this page as a note (⌘⇧S)"),
        }
    }
}

/// Off the UI thread: the page's answer to a note in the vault. The
/// note's vault-relative path, and what it took.
fn write(json: &str, url: &str, vault: &Path, folder: &str, download: bool) -> Result<(String, SaveTimes), String> {
    let started = Instant::now();
    let extracted = parse_answer(json)?;
    let note = web_note::make_note(&extracted, url);
    if note.words == 0 {
        return Err("there is no readable text on it.".into());
    }
    let mut text = note.text.clone();
    let mut images = 0;
    if download && !note.images.is_empty() {
        let saved = download_images(&note.images, url, vault, folder, &note.title);
        images = saved.len();
        text = web_note::embed_images(&text, &saved);
    }
    let now = chrono::Local::now().naive_local();
    let created = crate::kind_notes::create(vault, folder, &note.title, &text, now, crate::kind_notes::Taken::Number)?;
    crate::index::of(vault).touched([created.path.clone()]);
    let times = SaveTimes { page_ms: 0., defuddle_ms: extracted.parse_time, write_ms: started.elapsed().as_secs_f64() * 1000., images };
    Ok((created.path, times))
}

/// Downloads `images` into `<folder>/attachments`, a few at a time; the
/// saved ones' addresses to their vault paths. Failures leave the link.
fn download_images(images: &[String], page: &str, vault: &Path, folder: &str, title: &str) -> HashMap<String, String> {
    let attachments = if folder.is_empty() { "attachments".to_owned() } else { format!("{folder}/attachments") };
    let directory = vault.join(&attachments);
    if std::fs::create_dir_all(&directory).is_err() {
        return HashMap::new();
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(IMAGE_TIMEOUT)).build().into();
    let jobs: Vec<(usize, &String)> = images.iter().take(MAX_IMAGES).enumerate().collect();
    let saved = Mutex::new(HashMap::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((n, url)) = jobs.get(i) else { break };
                    match fetch_image(&agent, url, page) {
                        Ok((bytes, extension)) => {
                            let name = format!("{title} {}.{extension}", n + 1);
                            if let Some(path) = write_new(&directory, &name, &bytes) {
                                saved.lock().unwrap().insert((*url).clone(), format!("{attachments}/{path}"));
                            }
                        }
                        Err(error) => log::info!("save page: an image wasn’t saved ({error})"),
                    }
                }
            });
        }
    });
    saved.into_inner().unwrap_or_default()
}

fn fetch_image(agent: &ureq::Agent, url: &str, page: &str) -> Result<(Vec<u8>, &'static str), String> {
    let response = agent
        .get(url)
        .header("Referer", page)
        .header("Accept", "image/avif,image/webp,image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5")
        .call()
        .map_err(|e| e.to_string())?;
    let kind = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
    let mut body = response.into_body();
    let bytes = body.with_config().limit(MAX_IMAGE_BYTES).read_to_vec().map_err(|e| e.to_string())?;
    let extension = image_extension(&kind, &bytes).ok_or("not an image")?;
    Ok((bytes, extension))
}

/// The image's type, by its declared type or its first bytes.
fn image_extension(kind: &str, bytes: &[u8]) -> Option<&'static str> {
    let by_bytes = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.len() > 12 && &bytes[4..12] == b"ftypavif" {
        Some("avif")
    } else {
        None
    };
    by_bytes.or(match kind.split(';').next().unwrap_or_default().trim() {
        "image/svg+xml" => Some("svg"),
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/avif" => Some("avif"),
        _ => None,
    })
}

/// Writes `bytes` as `name` in `directory` without replacing a file (` 2`,
/// ` 3`… before the extension); the name used.
fn write_new(directory: &PathBuf, name: &str, bytes: &[u8]) -> Option<String> {
    use std::io::Write as _;
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    for attempt in 0..100 {
        let candidate = if attempt == 0 { name.to_owned() } else { format!("{stem} {}.{extension}", attempt + 1) };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(directory.join(&candidate)) {
            Ok(mut file) => return file.write_all(bytes).ok().map(|_| candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{DEFUDDLE, image_extension, script};

    #[test]
    fn the_script_carries_defuddle() {
        let script = script();
        assert!(script.contains("self.__notolibraDefuddle") && script.len() > DEFUDDLE.len());
        assert_eq!(image_extension("", &[0x89, b'P', b'N', b'G', 0, 0]), Some("png"));
        assert_eq!(image_extension("image/svg+xml; charset=utf-8", b"<svg"), Some("svg"));
        assert_eq!(image_extension("text/html", b"<html"), None);
    }
}
