//! Context in the composer (docs/native-chat.md, D10 and M3; Electron's
//! `Composer.tsx`, `composer-editor.ts`, `capture.ts`):
//!
//! - **Chips.** The prompt is flat Markdown; each chip is a
//!   `[label](brain-context://v1/<kind>/<id>)` link the note editor draws as
//!   an atomic chip on the text's baseline (`chips`). The records behind
//!   them stay here until the message is sent (deleting a chip and undoing
//!   brings it back), and only those still referenced go, captured then.
//! - **`@`**, typed after a space or at a line's start, or from the `@`
//!   button: a menu of the tab the user is on (on screen, viewed last),
//!   then web pages open in browser tabs (those on screen first), open
//!   terminals, open files, then the vault's notes, PDFs, books and code
//!   files (up to 40), ↑↓ to move, ↵ or ⇥ to attach, Esc to close.
//! - **Books** open in a reader are attached at the reader's place: the
//!   chapter, page in it and progress show on the row and the chip, and
//!   the chapter's number, offset and the page's text are read from the
//!   book off the UI thread (`place_books`).
//! - **Web pages** are read when their chip is attached (Defuddle in the
//!   page, `save_page::read_page`): the chip carries the page's readable
//!   Markdown and selection as they were then (`capture_web_pages`).
//! - **Images:** the attach button, paste and drop; PNG, JPEG, GIF or WebP,
//!   8 of up to 20 MB each. They are written to the chat's image folder
//!   (`images/<thread>/`) when the message is sent and travel as files.
//!   Every other file and folder is attached too (`attach`).
//! - **⌘L** puts chips at the caret (`insert_records`, from the workspace).
//! - **`/` and `$`** open the same menu with commands and skills
//!   (`composer_menu`).

use super::*;
use crate::chat::records;
use crate::chat::workspace_api::{CurrentTab, Workspace};
use chat_model::context::context_references;
use note_model::completion::{WikiFile, rank_wiki_files, wiki_files};
use std::collections::HashMap;
use std::sync::Arc;

pub const IMAGE_COUNT: usize = 8;
pub const IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// `@` lists at most this many.
const MENU_LIMIT: usize = 40;
/// Notes close in meaning that `@` lists (`crate::embeddings`), after the
/// notes whose names match and before those matched give or take a typo.
const MEANING_LIMIT: usize = 4;
/// A query this short is a name being typed, not a meaning.
const MEANING_MIN_CHARS: usize = 3;

/// An image waiting in the composer.
#[derive(Clone)]
pub struct ImageDraft {
    pub id: String,
    pub name: String,
    pub mime: &'static str,
    pub bytes: Arc<Vec<u8>>,
    pub(super) image: Arc<gpui_kit::Image>,
}

/// What the menu is for: `@` attaches, `/` runs a command or skill, `$` names a skill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TriggerKind {
    Mention,
    Command,
    Skill,
}

/// What the text before the caret asks for: from its `@`, `/` or `$` to the caret.
#[derive(Clone, Debug, PartialEq)]
struct Trigger {
    kind: TriggerKind,
    from: usize,
    to: usize,
    query: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum MenuItem {
    Page(crate::chat::workspace_api::WebPageSource),
    Terminal {
        terminal: String,
        title: String,
    },
    /// `place`: where an open book's reader is, shown instead of the folder.
    File {
        path: String,
        name: String,
        folder: String,
        open: bool,
        place: Option<String>,
    },
    Command(super::composer_menu::SlashCommand),
    Skill(ChatSkill),
    /// Another chat (T3's thread mention): `detail` its preview.
    Chat {
        thread: String,
        title: String,
        detail: String,
    },
}

#[derive(Clone, Copy)]
pub(super) enum MenuKey {
    Up,
    Down,
    Choose,
    Dismiss,
}

#[derive(Default)]
pub(super) struct Composing {
    /// The records behind the composer's chips, by id.
    records: Rc<RefCell<HashMap<String, ContextRecord>>>,
    pub(super) images: Vec<ImageDraft>,
    /// Other files and folders (`attach`).
    pub(super) files: Vec<super::attach::FileDraft>,
    /// The row ↑↓ marks in the open traits or permissions menu (`keys`).
    pub(super) menu_highlight: Option<usize>,
    /// Where the permissions chip and file chips were drawn (for the checks' clicks).
    pub(super) placed: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    pub(super) image_error: Option<String>,
    trigger: Option<Trigger>,
    /// The `@` whose menu Esc closed.
    dismissed: Option<usize>,
    highlight: usize,
    /// The menu list's scroll, so the highlighted row stays in view as ↑↓
    /// move it past the visible rows (Macklin, November 3, 2026).
    menu_scroll: ScrollHandle,
    items: Vec<MenuItem>,
    /// The vault's mentionable files, by the catalog they came from.
    catalog: Option<(usize, Arc<Vec<WikiFile>>)>,
    loading: bool,
    /// Notes close in meaning to a query (search by meaning on), and the
    /// query asked for last.
    meaning: Option<(String, Vec<String>)>,
    meaning_asked: Option<String>,
    workspace: Option<Workspace>,
    /// Share what's open is off for this pane (`share`).
    pub(super) unshared: bool,
}

impl Composing {
    /// The composer draws its chips from these records.
    pub(super) fn new(composer: &Entity<NoteEditor>, workspace: Option<Workspace>, cx: &mut App) -> Composing {
        let composing = Composing { workspace, ..Composing::default() };
        let records = composing.records.clone();
        composer.update(cx, |editor, cx| {
            editor.set_chips(Rc::new(move |text: &str| super::super::chips::chips_in(text, &|id| records.borrow().get(id).cloned())), cx);
        });
        composing
    }
}

/// The image's type from its first bytes: PNG, JPEG, GIF or WebP.
pub(super) fn image_type(bytes: &[u8]) -> Option<(&'static str, &'static str, gpui_kit::ImageFormat)> {
    if bytes.starts_with(b"\x89PNG") {
        Some(("image/png", "png", gpui_kit::ImageFormat::Png))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("image/jpeg", "jpg", gpui_kit::ImageFormat::Jpeg))
    } else if bytes.starts_with(b"GIF8") {
        Some(("image/gif", "gif", gpui_kit::ImageFormat::Gif))
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("image/webp", "webp", gpui_kit::ImageFormat::Webp))
    } else {
        None
    }
}

/// The extension a stored image gets.
fn extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "png",
    }
}

fn megabytes(bytes: usize) -> String {
    format!("{} MB", bytes / 1024 / 1024)
}

/// The `@` before the caret, if the text there asks for one
/// (`(?:^|\s)@([^\s@[\]()]{0,60})$`, outside chips).
fn trigger(text: &str, head: usize) -> Option<Trigger> {
    let head = head.min(text.len());
    let line = text[..head].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let before = &text[line..head];
    let mut query_start = before.len();
    let mut count = 0;
    for (index, ch) in before.char_indices().rev() {
        if ch.is_whitespace() || matches!(ch, '@' | '[' | ']' | '(' | ')') {
            break;
        }
        count += 1;
        query_start = index;
    }
    if count > 60 || !before[..query_start].ends_with('@') {
        return None;
    }
    let at = query_start - 1;
    if before[..at].chars().next_back().is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    let from = line + at;
    if context_references(text).iter().any(|r| from >= r.start && from < r.end) {
        return None;
    }
    Some(Trigger { kind: TriggerKind::Mention, from, to: head, query: before[query_start..].to_owned() })
}

/// `@`, else `/` at a line's start or `$` (`chat_model::skills`).
fn any_trigger(text: &str, head: usize) -> Option<Trigger> {
    use chat_model::skills::{TriggerKind as Kind, composer_trigger};
    trigger(text, head).or_else(|| {
        composer_trigger(text, head).map(|t| Trigger {
            kind: if t.kind == Kind::Command { TriggerKind::Command } else { TriggerKind::Skill },
            from: t.from,
            to: t.to,
            query: t.query,
        })
    })
}

impl ChatPane {
    pub(super) fn workspace(&self) -> Option<Workspace> {
        self.composing.workspace.clone().filter(|w| w.host().is_alive())
    }

    fn menu_open(&self) -> bool {
        self.composing.trigger.as_ref().is_some_and(|t| self.composing.dismissed != Some(t.from))
    }

    /// The composer's text or caret changed: `@` opens, follows or closes its menu.
    pub(super) fn composer_changed(&mut self, cx: &mut Context<Self>) {
        // Pasted chips find their records (`chip_paste`).
        self.adopt_pasted_chips(cx);
        let editor = self.composer.read(cx);
        let selection = editor.selection();
        let next = if selection.anchor == selection.head { any_trigger(editor.text(), selection.head as usize) } else { None };
        if next == self.composing.trigger {
            return;
        }
        // Skills added on disk show up: the provider is asked again (at most every 30 s).
        let skills = |t: &Option<Trigger>| t.as_ref().is_some_and(|t| t.kind != TriggerKind::Mention);
        if skills(&next) && !skills(&self.composing.trigger) {
            let provider = self.settings(cx).provider();
            self.hub.update(cx, |hub, _| hub.service.refresh_skills(provider));
        }
        if next.is_none() {
            self.composing.dismissed = None;
        }
        let query_changed = next.as_ref().map(|t| (&t.query, t.from)) != self.composing.trigger.as_ref().map(|t| (&t.query, t.from));
        self.composing.trigger = next;
        if query_changed {
            self.composing.highlight = 0;
            self.composing.menu_scroll.scroll_to_item(0);
        }
        self.update_items(cx);
    }

    /// The menu's rows (`items` in `Composer.tsx`).
    fn update_items(&mut self, cx: &mut Context<Self>) {
        let Some(trigger) = self.composing.trigger.clone().filter(|_| self.menu_open()) else {
            self.composing.items.clear();
            return;
        };
        if trigger.kind != TriggerKind::Mention {
            self.composing.items = self.slash_items(trigger.kind, trigger.from, &trigger.query, cx);
            self.composing.highlight = self.composing.highlight.min(self.composing.items.len().saturating_sub(1));
            return;
        }
        self.load_catalog(cx);
        let query = trigger.query.to_lowercase();
        let sources = self.workspace().map(|w| w.mention_sources(cx)).unwrap_or_default();
        let mut items = Vec::new();
        // Web pages open in tabs first: @ attaches the page's readable text.
        for page in sources.pages {
            if query.is_empty() || format!("web page tab {} {}", page.title, page.url).to_lowercase().contains(&query) {
                items.push(MenuItem::Page(page));
            }
        }
        // Open terminals first: @ attaches a terminal's recent output.
        for (terminal, title) in sources.terminals {
            if query.is_empty() || format!("terminal {title}").to_lowercase().contains(&query) {
                items.push(MenuItem::Terminal { terminal, title });
            }
        }
        let mut seen: Vec<String> = Vec::new();
        let mut add = |items: &mut Vec<MenuItem>, path: &str, open: bool| {
            if seen.iter().any(|p| p == path) || items.len() >= MENU_LIMIT {
                return;
            }
            seen.push(path.to_owned());
            let name = path.rsplit('/').next().unwrap_or(path);
            let name = name.strip_suffix(".md").unwrap_or(name).to_owned();
            let folder = path.rsplit_once('/').map(|(f, _)| f.to_owned()).unwrap_or_default();
            let place = open.then(|| sources.places.iter().find(|(p, _)| p == path).map(|(_, place)| place.clone())).flatten();
            items.push(MenuItem::File { path: path.to_owned(), name, folder, open, place });
        };
        for path in &sources.open {
            if query.is_empty() || format!("{} {path}", records::file_title(path)).to_lowercase().contains(&query) {
                add(&mut items, path, true);
            }
        }
        if let Some((_, files)) = &self.composing.catalog {
            let ranked = rank_wiki_files(files, &trigger.query, None);
            let loose = ranked.iter().position(|(_, tier)| *tier > 2).unwrap_or(ranked.len());
            for (file, _) in &ranked[..loose] {
                add(&mut items, &file.path, false);
            }
            // Then notes close in meaning, labelled so, then the loose matches.
            if let Some((_, paths)) = self.composing.meaning.as_ref().filter(|(q, _)| *q == trigger.query) {
                let mut taken = 0;
                for path in paths {
                    let before = items.len();
                    add(&mut items, path, false);
                    if items.len() == before {
                        continue;
                    }
                    if let Some(MenuItem::File { folder, .. }) = items.last_mut() {
                        *folder = if folder.is_empty() { "Close in meaning".to_owned() } else { format!("Close in meaning · {folder}") };
                    }
                    taken += 1;
                    if taken == MEANING_LIMIT {
                        break;
                    }
                }
            }
            for (file, _) in &ranked[loose..] {
                add(&mut items, &file.path, false);
            }
        }
        self.ask_meaning(&trigger.query, cx);
        // Chats, after the files (`mention_chats`).
        items.extend(self.mention_chats(&trigger.query, cx));
        // The tab the user is on goes first, whatever it shows.
        let current = items.iter().position(|item| match (item, &sources.current) {
            (MenuItem::Page(page), Some(CurrentTab::Page(tab))) => page.tab == *tab,
            (MenuItem::Terminal { terminal, .. }, Some(CurrentTab::Terminal(id))) => terminal == id,
            (MenuItem::File { path, open: true, .. }, Some(CurrentTab::File(current))) => path == current,
            _ => false,
        });
        if let Some(index) = current {
            let item = items.remove(index);
            items.insert(0, item);
        }
        self.composing.highlight = self.composing.highlight.min(items.len().saturating_sub(1));
        self.composing.items = items;
    }

    /// Notes close in meaning to the `@` query, off the UI thread, when
    /// search by meaning runs (Settings → Search); the menu takes them in
    /// when they come, if the query is still the one typed.
    fn ask_meaning(&mut self, query: &str, cx: &mut Context<Self>) {
        if query.chars().count() < MEANING_MIN_CHARS || self.composing.meaning_asked.as_deref() == Some(query) {
            return;
        }
        let Some(embeddings) = crate::embeddings::get(&self.vault) else { return };
        self.composing.meaning_asked = Some(query.to_owned());
        let query = query.to_owned();
        let task = cx.background_executor().spawn({
            let query = query.clone();
            async move {
                let hits = embeddings.search(&query, "", MEANING_LIMIT * 3).unwrap_or_else(|error| {
                    log::warn!("chat @: search by meaning: {error}");
                    Vec::new()
                });
                hits.into_iter().map(|hit| hit.path).filter(|path| records::mentionable(path)).collect::<Vec<String>>()
            }
        });
        cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            let paths = task.await;
            let _ = this.update(cx, |this, cx| {
                this.composing.meaning = Some((query.clone(), paths));
                if this.composing.trigger.as_ref().is_some_and(|t| t.query == query) {
                    this.update_items(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The vault's notes, PDFs, books and code files, off the UI thread once per catalog.
    fn load_catalog(&mut self, cx: &mut Context<Self>) {
        if self.composing.loading {
            return;
        }
        let index = crate::index::of(&self.vault);
        let Some(catalog) = index.catalog_now() else { return };
        let key = Arc::as_ptr(&catalog) as usize;
        if self.composing.catalog.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        self.composing.loading = true;
        let task = cx.background_executor().spawn(async move {
            let paths: Vec<String> = catalog.files().map(|f| f.path.to_string()).filter(|p| records::mentionable(p)).collect();
            Arc::new(wiki_files(&paths))
        });
        cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                this.composing.loading = false;
                this.composing.catalog = Some((key, files));
                this.update_items(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// How many images wait in the composer, for checks.
    pub fn draft_images_for_test(&self) -> usize {
        self.composing.images.len()
    }

    /// The `@` menu's rows, highlighted row and list scroll, for checks.
    pub fn mention_menu_for_test(&self) -> Option<(usize, usize, f32)> {
        self.menu_open().then(|| (self.composing.items.len(), self.composing.highlight, -f32::from(self.composing.menu_scroll.offset().y)))
    }

    /// ↑↓, ↵/⇥ and Esc while the `@` menu is open; `false` leaves the key to the editor.
    pub(super) fn menu_key(&mut self, key: MenuKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.menu_open() || (self.composing.items.is_empty() && !matches!(key, MenuKey::Dismiss)) {
            return false;
        }
        let count = self.composing.items.len().max(1);
        match key {
            MenuKey::Up => {
                self.composing.highlight = (self.composing.highlight + count - 1) % count;
                self.composing.menu_scroll.scroll_to_item(self.composing.highlight);
            }
            MenuKey::Down => {
                self.composing.highlight = (self.composing.highlight + 1) % count;
                self.composing.menu_scroll.scroll_to_item(self.composing.highlight);
            }
            MenuKey::Choose => {
                let item = self.composing.items.get(self.composing.highlight).cloned();
                if let Some(item) = item {
                    self.choose(item, window, cx);
                }
            }
            MenuKey::Dismiss => {
                self.composing.dismissed = self.composing.trigger.as_ref().map(|t| t.from);
                self.composing.items.clear();
            }
        }
        cx.notify();
        true
    }

    /// Attaches a menu row: its chip replaces the `@query`.
    fn choose(&mut self, item: MenuItem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(trigger) = self.composing.trigger.clone() else { return };
        let record = match item {
            MenuItem::File { path, .. } => records::file_mention(&path),
            MenuItem::Terminal { terminal, title } => records::terminal_mention(&terminal, &title),
            MenuItem::Page(page) => records::web_page_mention(&page.url, &page.title, &page.tab),
            MenuItem::Chat { thread, title, .. } => self.chat_record(&thread, &title, cx),
            MenuItem::Skill(skill) => {
                self.composer.update(cx, |editor, cx| editor.replace_range(trigger.from, trigger.to, &format!("${} ", skill.name), cx));
                self.composing.trigger = None;
                self.composing.items.clear();
                return;
            }
            MenuItem::Command(command) => {
                if let Some(reason) = command.unavailable {
                    self.error = Some(reason);
                    return;
                }
                self.composer.update(cx, |editor, cx| editor.replace_range(trigger.from, trigger.to, "", cx));
                self.composing.trigger = None;
                self.composing.items.clear();
                self.run_command(command.name, window, cx);
                return;
            }
        };
        let mut record = record;
        self.place_books(std::slice::from_mut(&mut record), cx);
        let link = chat_model::context::context_link(&record.kind, &record.id, &chat_model::context::record_label(&record));
        self.capture_web_pages(std::slice::from_ref(&record), cx);
        self.composing.records.borrow_mut().insert(record.id.clone(), record);
        self.composer.update(cx, |editor, cx| editor.replace_range(trigger.from, trigger.to, &format!("{link} "), cx));
        self.composing.trigger = None;
        self.composing.items.clear();
        window.focus(&self.composer.focus_handle(cx), cx);
    }

    /// ⌘L: chips for `records` at the caret, the composer focused.
    pub fn insert_records(&mut self, mut records: Vec<ContextRecord>, window: &mut Window, cx: &mut Context<Self>) {
        if records.is_empty() {
            return;
        }
        self.place_books(&mut records, cx);
        let links: Vec<String> =
            records.iter().map(|r| chat_model::context::context_link(&r.kind, &r.id, &chat_model::context::record_label(r))).collect();
        self.capture_web_pages(&records, cx);
        self.composing.records.borrow_mut().extend(records.into_iter().map(|r| (r.id.clone(), r)));
        self.composer.update(cx, |editor, cx| {
            let selection = editor.selection();
            let (from, to) = (selection.anchor.min(selection.head) as usize, selection.anchor.max(selection.head) as usize);
            let before = editor.text()[..from].chars().next_back();
            let space = if before.is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
            editor.replace_range(from, to, &format!("{space}{} ", links.join(" ")), cx);
        });
        window.focus(&self.composer.focus_handle(cx), cx);
        super::super::set_current_chat(cx.entity().downgrade(), cx);
        cx.notify();
    }

    /// Book chips for books open in a reader take the reader's place now;
    /// the chapter's number and the page's text are read from the book off
    /// the UI thread and land in the record while the chip is in the composer.
    fn place_books(&mut self, records: &mut [ContextRecord], cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace() else { return };
        for record in
            records.iter_mut().filter(|r| r.kind == "document" && r.text("format") == Some("epub") && r.object("position").is_none())
        {
            let path = record.text("path").unwrap_or("").to_owned();
            let Some((title, info)) = workspace.book_place(&path, cx) else { continue };
            records::place_in_book(record, &title, &info);
            let (id, vault, captures) = (record.id.clone(), self.vault.clone(), self.composing.records.clone());
            let task = cx.background_spawn(async move {
                crate::chat::workspace_api::read_book_place(&vault, &path, &info.cfi, &info.start, &info.end)
            });
            cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                let Some((number, chapters, offset, text)) = task.await else { return };
                let _ = this.update(cx, |_, cx| {
                    if let Some(record) = captures.borrow_mut().get_mut(&id) {
                        records::place_text(record, number, chapters, offset, &text);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Reads the pages behind new web page chips; each capture lands in its
    /// record while the chip is still in the composer. The page is asked
    /// for afterwards: ⌘L arrives here while the workspace is being updated.
    fn capture_web_pages(&mut self, records: &[ContextRecord], cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace() else { return };
        for record in records.iter().filter(|r| r.kind == "web-page" && r.object("capture").is_none()) {
            let (id, tab, url) =
                (record.id.clone(), record.text("tab").unwrap_or("").to_owned(), record.text("url").unwrap_or("").to_owned());
            let workspace = workspace.clone();
            let captures = self.composing.records.clone();
            cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                let task = cx.update(|cx| workspace.read_web_page(&tab, &url, cx));
                let page = task.await;
                let _ = this.update(cx, |_, cx| {
                    if let Some(record) = captures.borrow_mut().get_mut(&id) {
                        records::capture_web_page(record, page);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// The `@` button: types `@` at the caret, opening the menu.
    fn type_at(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |editor, cx| {
            let head = editor.selection().head as usize;
            let before = editor.text()[..head].chars().next_back();
            let text = if before.is_some_and(|c| !c.is_whitespace()) { " @" } else { "@" };
            editor.replace_range(head, head, text, cx);
        });
        window.focus(&self.composer.focus_handle(cx), cx);
    }

    // ---- images ----

    /// Images from paste, drop or the picker, checked against the formats
    /// agents take and the limits.
    pub fn add_images(&mut self, files: Vec<(String, Vec<u8>)>, cx: &mut Context<Self>) {
        let room = IMAGE_COUNT.saturating_sub(self.composing.images.len());
        let mut error = None;
        let mut taken = 0;
        let total = files.len();
        for (name, bytes) in files {
            let Some((mime, ext, format)) = image_type(&bytes) else {
                error.get_or_insert(format!("{} isn’t a PNG, JPEG, GIF or WebP image.", if name.is_empty() { "That file" } else { &name }));
                continue;
            };
            if bytes.len() > IMAGE_BYTES {
                error.get_or_insert(format!("{name} is larger than {}.", megabytes(IMAGE_BYTES)));
                continue;
            }
            if taken >= room {
                continue;
            }
            taken += 1;
            let name = if name.is_empty() { format!("Pasted image.{ext}") } else { name };
            let bytes = Arc::new(bytes);
            let image = Arc::new(gpui_kit::Image::from_bytes(format, (*bytes).clone()));
            self.composing.images.push(ImageDraft { id: uuid::Uuid::new_v4().to_string(), name, mime, bytes, image });
        }
        if error.is_none() && total > room {
            error = Some(format!("Attach up to {IMAGE_COUNT} images to a message."));
        }
        self.composing.image_error = error;
        self.draft_changed(cx);
        cx.notify();
    }

    /// Image files dropped or picked.
    pub fn add_image_files(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let files = paths
            .iter()
            .filter_map(|path| {
                let name = path.file_name()?.to_string_lossy().into_owned();
                let size = std::fs::metadata(path).ok()?.len() as usize;
                // Too large to read: named, and refused as such.
                let bytes = if size > IMAGE_BYTES {
                    std::fs::read(path).ok().map(|b| b[..16.min(b.len())].to_vec()).map(|mut b| {
                        b.resize(size, 0);
                        b
                    })
                } else {
                    std::fs::read(path).ok()
                };
                Some((name, bytes?))
            })
            .collect();
        self.add_images(files, cx);
    }

    /// ⌘V with images on the clipboard takes them; text pastes as usual.
    fn paste_images(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(item) = crate::app_clipboard::read(cx) else { return false };
        let pasted = crate::app_clipboard::pasted(&item);
        if !pasted.images.is_empty() {
            self.add_images(pasted.images, cx);
            return true;
        }
        // Copied files (Finder's ⌘C) attach, whatever they are (`attach`);
        // long text attaches as a text file (`paste`).
        if pasted.files.is_empty() {
            return self.paste_long_text(&pasted.text, cx);
        }
        self.attach_paths(&pasted.files, cx);
        true
    }

    fn pick_images(&mut self, cx: &mut Context<Self>) {
        let paths =
            cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: true, prompt: Some("Attach".into()) });
        cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |this, cx| this.attach_paths(&paths, cx));
            }
        })
        .detach();
    }

    /// The composer's draft: its images (for the checks).
    pub fn draft_images(&self) -> Vec<String> {
        self.composing.images.iter().map(|i| i.name.clone()).collect()
    }

    /// Empties the composer's images (for the checks).
    pub fn clear_draft_images_for_test(&mut self, cx: &mut Context<Self>) {
        self.composing.images.clear();
        self.draft_changed(cx);
        cx.notify();
    }

    pub fn image_error(&self) -> Option<String> {
        self.composing.image_error.clone()
    }

    /// The `@` menu's rows as shown (for the checks).
    pub fn menu_rows(&self) -> Option<Vec<String>> {
        self.menu_open().then(|| {
            self.composing
                .items
                .iter()
                .map(|item| match item {
                    MenuItem::Page(page) => format!("web:{}", page.url),
                    MenuItem::Terminal { title, .. } => format!("terminal:{title}"),
                    MenuItem::File { path, .. } => path.clone(),
                    MenuItem::Command(command) => format!("/{}", command.name),
                    MenuItem::Skill(skill) => format!("${}", skill.name),
                    MenuItem::Chat { title, .. } => format!("chat:{title}"),
                })
                .collect()
        })
    }

    /// The records behind the composer's chips (for the checks).
    pub fn draft_records(&self, cx: &App) -> Vec<ContextRecord> {
        self.records_for(self.composer.read(cx).text())
    }

    /// The records behind the chips in `text`.
    pub(super) fn records_for(&self, text: &str) -> Vec<ContextRecord> {
        let records = self.composing.records.borrow();
        context_references(text).iter().filter_map(|r| records.get(&r.id).cloned()).collect()
    }

    /// Records for chips coming back (a saved draft's).
    pub(super) fn add_records(&self, records: Vec<ContextRecord>) {
        self.composing.records.borrow_mut().extend(records.into_iter().map(|r| (r.id.clone(), r)));
    }

    // ---- sending ----

    /// What goes with the message: the records its chips still reference,
    /// captured now, and its images, written to the chat's image folder.
    pub(super) fn take_context(
        &mut self,
        thread: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(Vec<ContextRecord>, Vec<ChatImage>), String> {
        let captured = self.capture_records(text, cx);
        let folder = self.hub.read(cx).service.store().images_dir(thread);
        let mut images = Vec::new();
        if !self.composing.images.is_empty() {
            std::fs::create_dir_all(&folder).map_err(|e| format!("The images could not be saved: {e}"))?;
        }
        for draft in &self.composing.images {
            let file = format!("{}.{}", draft.id, extension(draft.mime));
            std::fs::write(folder.join(&file), &*draft.bytes).map_err(|e| format!("{} could not be saved: {e}", draft.name))?;
            images.push(ChatImage {
                id: draft.id.clone(),
                name: draft.name.clone(),
                mime: draft.mime.to_owned(),
                size: draft.bytes.len() as i64,
                file,
            });
        }
        Ok((captured, images))
    }

    /// The records of the chips in `text`, captured now (a note's text as it is).
    pub(super) fn capture_records(&mut self, text: &str, cx: &mut Context<Self>) -> Vec<ContextRecord> {
        let referenced: Vec<ContextRecord> = {
            let records = self.composing.records.borrow();
            let mut seen = Vec::new();
            context_references(text)
                .iter()
                .filter_map(|r| {
                    if seen.contains(&r.id) {
                        return None;
                    }
                    seen.push(r.id.clone());
                    records.get(&r.id).cloned()
                })
                .collect()
        };
        let mut captured = match self.workspace() {
            Some(workspace) => workspace.capture_chat_records(referenced, cx),
            None => referenced,
        };
        // A Tasks chip takes the schedule, the guide and the planning rules.
        for record in captured.iter_mut().filter(|r| r.kind == "tasks") {
            let (from, to, project) = (
                record.text("from").unwrap_or("").to_owned(),
                record.text("to").unwrap_or("").to_owned(),
                record.text("project").map(str::to_owned),
            );
            let text = crate::organize::agent::describe(&from, &to, project.as_deref(), cx);
            crate::chat::records::capture_tasks(record, text);
        }
        captured
    }

    /// A queued or rewound message back in the composer: its text after
    /// what is being written, its chips' records and its stored images.
    pub(super) fn restore_draft(&mut self, text: &str, records: &[ContextRecord], images: &[ChatImage], cx: &mut Context<Self>) {
        self.composing.records.borrow_mut().extend(records.iter().cloned().map(|r| (r.id.clone(), r)));
        if let Some(thread) = self.thread.clone() {
            let folder = self.hub.read(cx).service.store().images_dir(&thread);
            let files =
                images.iter().filter_map(|image| Some((image.name.clone(), std::fs::read(folder.join(&image.file)).ok()?))).collect();
            self.add_images(files, cx);
        }
        if !text.is_empty() {
            let current = self.composer.read(cx).text().to_owned();
            let next = if current.trim().is_empty() { text.to_owned() } else { format!("{}\n\n{text}", current.trim_end()) };
            self.composer.update(cx, |editor, cx| editor.set_text(next, cx));
        }
    }

    /// Pictures or other files wait to go.
    pub(super) fn has_images(&self) -> bool {
        !self.composing.images.is_empty() || !self.composing.files.is_empty()
    }

    /// The message went: the composer's records and images are done with.
    pub(super) fn clear_context(&mut self) {
        self.composing.records.borrow_mut().clear();
        self.composing.images.clear();
        self.clear_files();
        self.composing.image_error = None;
        self.composing.trigger = None;
        self.composing.items.clear();
    }

    // ---- drawing ----

    /// The `@` and image buttons at the start of the composer's footer.
    pub(super) fn context_buttons(&self, _pal: ::ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let size = self.control_size();
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                // A press keeps the composer's caret (`ComposerControl` takes no focus).
                ::ui::ComposerControl::new("chat-attach-note")
                    .with_size(size)
                    .icon("at-sign")
                    .tooltip("Attach a note")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.type_at(window, cx))),
            )
            .child(
                // Any file or folder (`attach`); pictures past the 8 are refused with a reason.
                ::ui::ComposerControl::new("chat-attach-images")
                    .with_size(size)
                    .icon("paperclip")
                    .tooltip("Attach files or images")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_images(cx))),
            )
    }

    /// The images waiting to go, and why one was refused.
    pub(super) fn draft_strip(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.composing.images.is_empty() && self.composing.image_error.is_none() && self.composing.files.is_empty() {
            return None;
        }
        let mut strip = div().flex().flex_wrap().gap(px(8.)).px(px(12.)).pt(px(10.));
        let items: Vec<::ui::LightboxItem> =
            self.composing.images.iter().map(|image| ::ui::LightboxItem::new(image.image.clone(), image.name.clone())).collect();
        for (index, image) in self.composing.images.iter().enumerate() {
            let id = image.id.clone();
            let group = SharedString::from(format!("chat-draft-image-{}", image.id));
            let items = items.clone();
            strip = strip.child(
                div()
                    .id(SharedString::from(format!("chat-draft-image-{}", image.id)))
                    .group(group.clone())
                    .cursor(CursorStyle::PointingHand)
                    .on_click(move |_, window, cx| {
                        ::ui::open_lightbox_with(items.clone(), index, super::picture_actions::picture_actions(), window, cx);
                    })
                    .relative()
                    .size(px(56.))
                    .rounded(px(9.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(pal.input)
                    .bg(pal.surface)
                    .child(img(image.image.clone()).size_full().object_fit(ObjectFit::Cover))
                    .child(
                        div()
                            .id(SharedString::from(format!("chat-image-remove-{}", image.id)))
                            .absolute()
                            .top(px(3.))
                            .right(px(3.))
                            .size(px(18.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(gpui_kit::black().opacity(0.73))
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .cursor_pointer()
                            .child(::ui::Icon::new("x").size(::ui::IconSize::Xs).color(gpui_kit::white()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.composing.images.retain(|i| i.id != id);
                                this.draft_changed(cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        let error =
            self.composing.image_error.clone().map(|e| div().mx(px(14.)).mt(px(8.)).text_size(px(12.)).text_color(pal.danger).child(e));
        let files = self.draft_files_strip(pal, cx);
        Some(
            div()
                .flex()
                .flex_col()
                .when(!self.composing.images.is_empty(), |d| d.child(strip))
                .children(files)
                .children(error)
                .into_any_element(),
        )
    }

    /// The `@` menu over the composer (`.chat-mention-menu`).
    pub(super) fn mention_menu(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let trigger = self.composing.trigger.as_ref().filter(|_| self.menu_open())?;
        let heading = match (trigger.kind, trigger.query.is_empty()) {
            (TriggerKind::Mention, true) => "Attach a web page, note, PDF, book, code file or terminal".to_owned(),
            (TriggerKind::Mention, false) => format!("Notes matching “{}”", trigger.query),
            (TriggerKind::Skill, true) => "Use a skill".to_owned(),
            (TriggerKind::Skill, false) => format!("Skills matching “{}”", trigger.query),
            (TriggerKind::Command, _) => "Commands and skills".to_owned(),
        };
        let key = |text: &'static str| ::ui::Kbd::new(text);
        let mut list = div()
            .id("chat-mention-list")
            .flex()
            .flex_col()
            .px(px(4.))
            .pb(px(4.))
            .max_h(px(288.))
            .overflow_y_scroll()
            .track_scroll(&self.composing.menu_scroll);
        for (index, item) in self.composing.items.iter().enumerate() {
            let selected = index == self.composing.highlight;
            let mut token = None;
            let mut unavailable = false;
            let (icon, name, detail, open) = match item {
                MenuItem::Page(page) => ("globe", page.title.clone(), page.url.clone(), true),
                MenuItem::Terminal { title, .. } => {
                    ("square-terminal", title.clone(), "Recent output, captured when you send".to_owned(), true)
                }
                MenuItem::File { path, name, folder, open, place } => {
                    let lower = path.to_ascii_lowercase();
                    let icon = if lower.ends_with(".epub") {
                        "book-open"
                    } else if code_model::is_code_path(path) {
                        "file-code"
                    } else {
                        "file-text"
                    };
                    (icon, name.clone(), place.clone().unwrap_or_else(|| folder.clone()), *open)
                }
                MenuItem::Command(command) => {
                    unavailable = command.unavailable.is_some();
                    (
                        command.icon,
                        format!("/{}", command.name),
                        command.unavailable.clone().unwrap_or_else(|| command.description.clone()),
                        false,
                    )
                }
                MenuItem::Skill(skill) => {
                    token = Some(format!("${}", skill.name));
                    (
                        "sparkles",
                        chat_model::skills::skill_label(skill),
                        skill.description.clone().unwrap_or_else(|| format!("${}", skill.name)),
                        false,
                    )
                }
                MenuItem::Chat { title, detail, .. } => ("message-square", title.clone(), detail.clone(), false),
            };
            let chosen = item.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("chat-mention-{index}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .flex_none()
                    .px(px(8.))
                    .rounded(::ui::radius::LG)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(pal.floating_selected()))
                    .when(unavailable, |d| d.opacity(0.55))
                    .child(::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(pal.document_muted))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(220.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(pal.document_foreground)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_style(::ui::Type::Small)
                            .text_color(pal.document_muted)
                            .child(detail),
                    )
                    .when(open, |d| d.child(div().flex_none().text_style(::ui::Type::Caption).text_color(pal.accent).child("Open")))
                    .when_some(token, |d, token| {
                        d.child(div().flex_none().font_family(::ui::MONO).text_size(px(11.)).text_color(pal.document_muted).child(token))
                    })
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.composing.highlight != index {
                            this.composing.highlight = index;
                            cx.notify_visual();
                        }
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.choose(chosen.clone(), window, cx))),
            );
        }
        let empty = match trigger.kind {
            TriggerKind::Mention if self.composing.catalog.is_some() => "No matching notes.",
            TriggerKind::Mention => "Loading notes…",
            TriggerKind::Skill => "No matching skills.",
            TriggerKind::Command => "No matching commands or skills.",
        };
        Some(
            // The floating material (November 4, 2026; it was a hand-built
            // surface): fill, edge and dark depth shadow, as the menus.
            ::ui::floating_surface(&pal)
                .id("chat-mention-menu")
                .absolute()
                .left(px(16.))
                .right(px(16.))
                // On the composer's top edge, as a tab of it: drawn after
                // the composer's own border, it would cover it if it reached in.
                .bottom_full()
                .rounded_t(px(16.))
                .rounded_b(px(0.))
                .border_b_0()
                // No drop shadow: it would fall across the composer it sits on.
                .shadow(Vec::new())
                .text_size(px(13.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(10.))
                        .pt(px(7.))
                        .pb(px(5.))
                        .text_size(px(11.))
                        .text_color(pal.document_muted)
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(heading))
                        .child(key("↑↓"))
                        .child(key("↵")),
                )
                .child(if self.composing.items.is_empty() {
                    div().px(px(12.)).pt(px(8.)).pb(px(10.)).text_color(pal.document_muted).child(empty).into_any_element()
                } else {
                    list.into_any_element()
                })
                .into_any_element(),
        )
    }

    /// The composer's keys and drops for context: the `@` menu's keys,
    /// pasted and dropped images.
    pub(super) fn context_handlers(&self, editor: Stateful<Div>, _pal: ::ui::Colors, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::editor::view::{LineDown, LineUp, Paste, SimplifySelection, Tab};
        fn on(this: &mut ChatPane, key: MenuKey, window: &mut Window, cx: &mut Context<ChatPane>) {
            // With no menu open, ↑ and ↓ walk through this chat's sent prompts.
            let recalled = || match key {
                MenuKey::Up => Some(-1),
                MenuKey::Down => Some(1),
                _ => None,
            };
            if this.menu_key(key, window, cx) || recalled().is_some_and(|direction| this.recall(direction, cx)) {
                cx.stop_propagation();
            } else if matches!(key, MenuKey::Dismiss) && this.queue_editing() {
                // Escape leaves a queued message's edit, keeping it as it was.
                cx.stop_propagation();
                this.cancel_queue_edit(cx);
            }
        }
        editor
            .capture_action(cx.listener(|this, _: &LineUp, window, cx| on(this, MenuKey::Up, window, cx)))
            .capture_action(cx.listener(|this, _: &LineDown, window, cx| on(this, MenuKey::Down, window, cx)))
            .capture_action(cx.listener(|this, _: &Tab, window, cx| on(this, MenuKey::Choose, window, cx)))
            .capture_action(cx.listener(|this, _: &SimplifySelection, window, cx| on(this, MenuKey::Dismiss, window, cx)))
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.paste_images(cx) {
                    cx.stop_propagation();
                    return;
                }
                // A chat link alone becomes a chat chip (`chip_paste`).
                let text = crate::app_clipboard::read(cx).map(|item| crate::app_clipboard::pasted(&item).text).unwrap_or_default();
                if this.paste_chat_link(&text, window, cx) {
                    cx.stop_propagation();
                }
            }))
            // Pictures, vault chips, and every other file or folder (`attach`); nothing is ignored.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.attach_paths(paths.paths(), cx)))
            // A chat dragged from the list: a chat chip (T3's `threadContextDrag.ts`).
            .on_drop(cx.listener(|this, drag: &super::chat_list::ChatDrag, window, cx| this.drop_chat_on_composer(&drag.id(), window, cx)))
    }

    /// A sent message's images (`.chat-user-images`).
    /// A sent message's images in the lightbox, from image `index`.
    pub fn show_message_image(&self, message: &str, index: usize, window: &mut Window, cx: &mut App) -> Option<Entity<::ui::Lightbox>> {
        let thread = self.thread.as_ref()?;
        let images = self.record(cx)?.messages.iter().find(|m| m.id == message)?.images.clone()?;
        let folder = self.hub.read(cx).service.store().images_dir(thread);
        let items = images.iter().map(|image| ::ui::LightboxItem::new(folder.join(&image.file), image.name.clone())).collect();
        Some(::ui::open_lightbox_with(items, index, super::picture_actions::picture_actions(), window, cx))
    }

    /// A sent message's pictures, above its bubble (`ui::MediaGrid`); a
    /// click shows them large (T3's expanded image preview).
    pub(super) fn message_images(&self, message: &ChatMessage, _pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let images = message.images.as_ref().filter(|i| !i.is_empty())?;
        let thread = self.thread.as_ref()?;
        let folder = self.hub.read(cx).service.store().images_dir(thread);
        let id = message.id.clone();
        let pane = cx.entity().downgrade();
        let paths: Vec<std::path::PathBuf> = images.iter().take(4).map(|image| folder.join(&image.file)).collect();
        let max = super::lane(self.content_width(), self.lane_max(cx)) * 0.8;
        Some(
            ::ui::MediaGrid::new(SharedString::from(format!("chat-images-{}", message.id)), paths)
                .max_width(px(max))
                .on_open(move |index, window, cx| {
                    let _ = pane.update(cx, |this, cx| {
                        this.show_message_image(&id, index, window, cx);
                    });
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{Trigger, TriggerKind, any_trigger, image_type, trigger};

    #[test]
    fn at_triggers() {
        assert_eq!(trigger("Hi @gar", 7), Some(Trigger { kind: TriggerKind::Mention, from: 3, to: 7, query: "gar".into() }));
        assert_eq!(trigger("@", 1), Some(Trigger { kind: TriggerKind::Mention, from: 0, to: 1, query: String::new() }));
        assert_eq!(any_trigger("/comp", 5).map(|t| (t.kind, t.query)), Some((TriggerKind::Command, "comp".into())));
        assert_eq!(any_trigger("use $bra", 8).map(|t| (t.kind, t.from)), Some((TriggerKind::Skill, 4)));
        assert_eq!(trigger("line\n@x", 7).map(|t| t.from), Some(5));
        assert_eq!(trigger("mail@x", 6), None);
        assert_eq!(trigger("[a](brain-context://v1/note/note_ab)@x", 38), None);
        assert_eq!(trigger("Hi @gar den", 11), None);
        assert_eq!(image_type(b"\x89PNG\r\n").map(|t| t.0), Some("image/png"));
        assert_eq!(image_type(b"nope"), None);
    }
}
