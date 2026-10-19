//! Context in the composer (docs/native-chat.md, D10 and M3; Electron's
//! `Composer.tsx`, `composer-editor.ts`, `capture.ts`):
//!
//! - **Chips.** The prompt is flat Markdown; each chip is a
//!   `[label](brain-context://v1/<kind>/<id>)` link the note editor draws as
//!   an atomic chip on the text's baseline (`chips`). The records behind
//!   them stay here until the message is sent (deleting a chip and undoing
//!   brings it back), and only those still referenced go, captured then.
//! - **`@`**, typed after a space or at a line's start, or from the `@`
//!   button: a menu of open terminals, open files, then the vault's notes,
//!   PDFs, books and code files (up to 40), ↑↓ to move, ↵ or ⇥ to attach,
//!   Esc to close.
//! - **Images:** the image button, paste and drop; PNG, JPEG, GIF or WebP,
//!   8 of up to 20 MB each. They are written to the chat's image folder
//!   (`images/<thread>/`) when the message is sent and travel as files.
//! - **⌘L** puts chips at the caret (`insert_records`, from the workspace).
//! - **`/` and `$`** open the same menu with commands and skills
//!   (`composer_menu`).

use super::*;
use crate::chat::records;
use crate::workspace::PaneWorkspace;
use chat_model::context::context_references;
use note_model::completion::{WikiFile, match_wiki_files, wiki_files};
use std::collections::HashMap;
use std::sync::Arc;

pub const IMAGE_COUNT: usize = 8;
pub const IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// `@` lists at most this many.
const MENU_LIMIT: usize = 40;

/// An image waiting in the composer.
#[derive(Clone)]
pub struct ImageDraft {
    pub id: String,
    pub name: String,
    pub mime: &'static str,
    pub bytes: Arc<Vec<u8>>,
    image: Arc<gpui_kit::Image>,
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
    Terminal { terminal: String, title: String },
    File { path: String, name: String, folder: String, open: bool },
    Command(super::composer_menu::SlashCommand),
    Skill(ChatSkill),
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
    images: Vec<ImageDraft>,
    image_error: Option<String>,
    trigger: Option<Trigger>,
    /// The `@` whose menu Esc closed.
    dismissed: Option<usize>,
    highlight: usize,
    items: Vec<MenuItem>,
    /// The vault's mentionable files, by the catalog they came from.
    catalog: Option<(usize, Arc<Vec<WikiFile>>)>,
    loading: bool,
    workspace: Option<WeakEntity<PaneWorkspace>>,
}

impl Composing {
    /// The composer draws its chips from these records.
    pub(super) fn new(composer: &Entity<NoteEditor>, cx: &mut App) -> Composing {
        let composing = Composing::default();
        let records = composing.records.clone();
        composer.update(cx, |editor, cx| {
            editor.set_chips(Rc::new(move |text: &str| super::super::chips::chips_in(text, &|id| records.borrow().get(id).cloned())), cx);
        });
        composing
    }
}

/// The image's type from its first bytes: PNG, JPEG, GIF or WebP.
fn image_type(bytes: &[u8]) -> Option<(&'static str, &'static str, gpui_kit::ImageFormat)> {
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
        composer_trigger(text, head).map(|t| Trigger { kind: if t.kind == Kind::Command { TriggerKind::Command } else { TriggerKind::Skill }, from: t.from, to: t.to, query: t.query })
    })
}

impl ChatPane {
    /// Lets the composer list open files and terminals and capture live references.
    pub fn set_workspace(&mut self, workspace: WeakEntity<PaneWorkspace>) {
        self.composing.workspace = Some(workspace);
    }

    fn workspace(&self) -> Option<Entity<PaneWorkspace>> {
        self.composing.workspace.as_ref().and_then(WeakEntity::upgrade)
    }

    fn menu_open(&self) -> bool {
        self.composing.trigger.as_ref().is_some_and(|t| self.composing.dismissed != Some(t.from))
    }

    /// The composer's text or caret changed: `@` opens, follows or closes its menu.
    pub(super) fn composer_changed(&mut self, cx: &mut Context<Self>) {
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
        let sources = self.workspace().map(|w| w.read(cx).chat_mention_sources()).unwrap_or_default();
        let mut items = Vec::new();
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
            items.push(MenuItem::File { path: path.to_owned(), name, folder, open });
        };
        for path in &sources.open {
            if query.is_empty() || format!("{} {path}", records::file_title(path)).to_lowercase().contains(&query) {
                add(&mut items, path, true);
            }
        }
        if let Some((_, files)) = &self.composing.catalog {
            for file in match_wiki_files(files, &trigger.query, None) {
                add(&mut items, &file.path, false);
            }
        }
        self.composing.highlight = self.composing.highlight.min(items.len().saturating_sub(1));
        self.composing.items = items;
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

    /// ↑↓, ↵/⇥ and Esc while the `@` menu is open; `false` leaves the key to the editor.
    pub(super) fn menu_key(&mut self, key: MenuKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.menu_open() || (self.composing.items.is_empty() && !matches!(key, MenuKey::Dismiss)) {
            return false;
        }
        let count = self.composing.items.len().max(1);
        match key {
            MenuKey::Up => self.composing.highlight = (self.composing.highlight + count - 1) % count,
            MenuKey::Down => self.composing.highlight = (self.composing.highlight + 1) % count,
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
        let link = chat_model::context::context_link(&record.kind, &record.id, &chat_model::context::record_label(&record));
        self.composing.records.borrow_mut().insert(record.id.clone(), record);
        self.composer.update(cx, |editor, cx| editor.replace_range(trigger.from, trigger.to, &format!("{link} "), cx));
        self.composing.trigger = None;
        self.composing.items.clear();
        window.focus(&self.composer.focus_handle(cx), cx);
    }

    /// ⌘L: chips for `records` at the caret, the composer focused.
    pub fn insert_records(&mut self, records: Vec<ContextRecord>, window: &mut Window, cx: &mut Context<Self>) {
        if records.is_empty() {
            return;
        }
        let links: Vec<String> = records.iter().map(|r| chat_model::context::context_link(&r.kind, &r.id, &chat_model::context::record_label(r))).collect();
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
                let bytes = if size > IMAGE_BYTES { std::fs::read(path).ok().map(|b| b[..16.min(b.len())].to_vec()).map(|mut b| { b.resize(size, 0); b }) } else { std::fs::read(path).ok() };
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
        let images: Vec<PathBuf> = pasted.files.into_iter().filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp"))).collect();
        if images.is_empty() {
            return false;
        }
        self.add_image_files(&images, cx);
        true
    }

    fn pick_images(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) });
        cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |this, cx| this.add_image_files(&paths, cx));
            }
        })
        .detach();
    }

    /// The composer's draft: its images (for the checks).
    pub fn draft_images(&self) -> Vec<String> {
        self.composing.images.iter().map(|i| i.name.clone()).collect()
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
                    MenuItem::Terminal { title, .. } => format!("terminal:{title}"),
                    MenuItem::File { path, .. } => path.clone(),
                    MenuItem::Command(command) => format!("/{}", command.name),
                    MenuItem::Skill(skill) => format!("${}", skill.name),
                })
                .collect()
        })
    }

    /// The records behind the composer's chips (for the checks).
    pub fn draft_records(&self, cx: &App) -> Vec<ContextRecord> {
        let text = self.composer.read(cx).text();
        let records = self.composing.records.borrow();
        context_references(text).iter().filter_map(|r| records.get(&r.id).cloned()).collect()
    }

    // ---- sending ----

    /// What goes with the message: the records its chips still reference,
    /// captured now, and its images, written to the chat's image folder.
    pub(super) fn take_context(&mut self, thread: &str, text: &str, cx: &mut Context<Self>) -> Result<(Vec<ContextRecord>, Vec<ChatImage>), String> {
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
        let captured = match self.workspace() {
            Some(workspace) => workspace.read(cx).capture_chat_records(referenced, cx),
            None => referenced,
        };
        let folder = self.hub.read(cx).service.store().images_dir(thread);
        let mut images = Vec::new();
        if !self.composing.images.is_empty() {
            std::fs::create_dir_all(&folder).map_err(|e| format!("The images could not be saved: {e}"))?;
        }
        for draft in &self.composing.images {
            let file = format!("{}.{}", draft.id, extension(draft.mime));
            std::fs::write(folder.join(&file), &*draft.bytes).map_err(|e| format!("{} could not be saved: {e}", draft.name))?;
            images.push(ChatImage { id: draft.id.clone(), name: draft.name.clone(), mime: draft.mime.to_owned(), size: draft.bytes.len() as i64, file });
        }
        Ok((captured, images))
    }

    /// A queued or rewound message back in the composer: its text after
    /// what is being written, its chips' records and its stored images.
    pub(super) fn restore_draft(&mut self, text: &str, records: &[ContextRecord], images: &[ChatImage], cx: &mut Context<Self>) {
        self.composing.records.borrow_mut().extend(records.iter().cloned().map(|r| (r.id.clone(), r)));
        if let Some(thread) = self.thread.clone() {
            let folder = self.hub.read(cx).service.store().images_dir(&thread);
            let files = images.iter().filter_map(|image| Some((image.name.clone(), std::fs::read(folder.join(&image.file)).ok()?))).collect();
            self.add_images(files, cx);
        }
        if !text.is_empty() {
            let current = self.composer.read(cx).text().to_owned();
            let next = if current.trim().is_empty() { text.to_owned() } else { format!("{}\n\n{text}", current.trim_end()) };
            self.composer.update(cx, |editor, cx| editor.set_text(next, cx));
        }
    }

    pub(super) fn has_images(&self) -> bool {
        !self.composing.images.is_empty()
    }

    /// The message went: the composer's records and images are done with.
    pub(super) fn clear_context(&mut self) {
        self.composing.records.borrow_mut().clear();
        self.composing.images.clear();
        self.composing.image_error = None;
        self.composing.trigger = None;
        self.composing.items.clear();
    }

    // ---- drawing ----

    /// The `@` and image buttons at the start of the composer's footer.
    pub(super) fn context_buttons(&self, pal: Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let full = self.composing.images.len() >= IMAGE_COUNT;
        let button = |id: &'static str, icon: &'static str| {
            div().id(id).flex().items_center().justify_center().size(px(28.)).rounded(px(7.)).cursor_pointer().hover(move |s| s.bg(pal.hover)).child(icons::icon(icon, 16., pal.muted))
        };
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                button("chat-attach-note", "at-sign")
                    .tooltip(|window, cx| Tooltip::new("Attach a note").build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.type_at(window, cx))),
            )
            .child(
                button("chat-attach-images", "image-plus")
                    .when(full, |d| d.opacity(0.4))
                    .tooltip(|window, cx| Tooltip::new("Attach images").build(window, cx))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if !full {
                            this.pick_images(cx);
                        }
                    })),
            )
    }

    /// The images waiting to go, and why one was refused.
    pub(super) fn draft_strip(&self, pal: Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.composing.images.is_empty() && self.composing.image_error.is_none() {
            return None;
        }
        let mut strip = div().flex().flex_wrap().gap(px(8.)).px(px(12.)).pt(px(10.));
        for image in &self.composing.images {
            let id = image.id.clone();
            let group = SharedString::from(format!("chat-draft-image-{}", image.id));
            strip = strip.child(
                div()
                    .group(group.clone())
                    .relative()
                    .size(px(56.))
                    .rounded(px(9.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(pal.control_border)
                    .bg(pal.pane)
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
                            .child(icons::icon("x", 12., gpui_kit::white()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.composing.images.retain(|i| i.id != id);
                                cx.notify();
                            })),
                    ),
            );
        }
        let error = self.composing.image_error.clone().map(|e| div().mx(px(14.)).mt(px(8.)).text_size(px(12.)).text_color(pal.danger).child(e));
        Some(div().flex().flex_col().when(!self.composing.images.is_empty(), |d| d.child(strip)).children(error).into_any_element())
    }

    /// The `@` menu over the composer (`.chat-mention-menu`).
    pub(super) fn mention_menu(&self, pal: Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        let trigger = self.composing.trigger.as_ref().filter(|_| self.menu_open())?;
        let heading = match (trigger.kind, trigger.query.is_empty()) {
            (TriggerKind::Mention, true) => "Attach a note, PDF, book, code file or terminal".to_owned(),
            (TriggerKind::Mention, false) => format!("Notes matching “{}”", trigger.query),
            (TriggerKind::Skill, true) => "Use a skill".to_owned(),
            (TriggerKind::Skill, false) => format!("Skills matching “{}”", trigger.query),
            (TriggerKind::Command, _) => "Commands and skills".to_owned(),
        };
        let key = |text: &'static str| div().px(px(4.)).rounded(px(4.)).border_1().border_color(pal.border).text_size(px(10.)).child(text);
        let mut list = div().id("chat-mention-list").flex().flex_col().px(px(4.)).pb(px(4.)).max_h(px(264.)).overflow_y_scroll();
        for (index, item) in self.composing.items.iter().enumerate() {
            let selected = index == self.composing.highlight;
            let mut token = None;
            let mut unavailable = false;
            let (icon, name, detail, open) = match item {
                MenuItem::Terminal { title, .. } => ("square-terminal", title.clone(), "Recent output, captured when you send".to_owned(), true),
                MenuItem::File { path, name, folder, open } => {
                    let lower = path.to_ascii_lowercase();
                    let icon = if lower.ends_with(".epub") { "book-open" } else if code_model::is_code_path(path) { "file-code-2" } else { "file-text" };
                    (icon, name.clone(), folder.clone(), *open)
                }
                MenuItem::Command(command) => {
                    unavailable = command.unavailable.is_some();
                    (command.icon, format!("/{}", command.name), command.unavailable.clone().unwrap_or_else(|| command.description.clone()), false)
                }
                MenuItem::Skill(skill) => {
                    token = Some(format!("${}", skill.name));
                    ("sparkles", chat_model::skills::skill_label(skill), skill.description.clone().unwrap_or_else(|| format!("${}", skill.name)), false)
                }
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
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(pal.tool_active))
                    .when(unavailable, |d| d.opacity(0.55))
                    .child(icons::icon(icon, 14., pal.muted))
                    .child(div().flex_none().max_w(px(220.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(pal.text).child(name))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(pal.muted).child(detail))
                    .when(open, |d| d.child(div().flex_none().text_size(px(11.)).text_color(pal.accent).child("Open")))
                    .when_some(token, |d, token| d.child(div().flex_none().font_family("Menlo").text_size(px(11.)).text_color(pal.muted).child(token)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.composing.highlight != index {
                            this.composing.highlight = index;
                            cx.notify();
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
            div()
                .id("chat-mention-menu")
                .occlude()
                .absolute()
                .left(px(14.))
                .right(px(14.))
                .bottom_full()
                .mb(px(-12.))
                .pb(px(12.))
                .rounded_t(px(12.))
                .border_1()
                .border_b_0()
                .border_color(pal.control_border)
                .bg(pal.pane)
                .shadow_lg()
                .text_size(px(13.))
                .font_family(UI_FONT)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(10.))
                        .pt(px(7.))
                        .pb(px(5.))
                        .text_size(px(11.))
                        .text_color(pal.muted)
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(heading))
                        .child(key("↑↓"))
                        .child(key("↵")),
                )
                .child(if self.composing.items.is_empty() { div().px(px(12.)).pt(px(8.)).pb(px(10.)).text_color(pal.muted).child(empty).into_any_element() } else { list.into_any_element() })
                .into_any_element(),
        )
    }

    /// The composer's keys and drops for context: the `@` menu's keys,
    /// pasted and dropped images.
    pub(super) fn context_handlers(&self, editor: Stateful<Div>, pal: Pal, cx: &mut Context<Self>) -> Stateful<Div> {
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
            }
        }
        editor
            .capture_action(cx.listener(|this, _: &LineUp, window, cx| on(this, MenuKey::Up, window, cx)))
            .capture_action(cx.listener(|this, _: &LineDown, window, cx| on(this, MenuKey::Down, window, cx)))
            .capture_action(cx.listener(|this, _: &Tab, window, cx| on(this, MenuKey::Choose, window, cx)))
            .capture_action(cx.listener(|this, _: &SimplifySelection, window, cx| on(this, MenuKey::Dismiss, window, cx)))
            .capture_action(cx.listener(|this, _: &Paste, _, cx| {
                if this.paste_images(cx) {
                    cx.stop_propagation();
                }
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(pal.accent))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                let (images, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.paths().iter().cloned().partition(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")));
                if !images.is_empty() {
                    this.add_image_files(&images, cx);
                }
                // Vault files dropped from the Finder become chips.
                let vault = this.vault.clone();
                let records: Vec<ContextRecord> = files.iter().filter_map(|p| p.strip_prefix(&vault).ok()).map(|p| p.to_string_lossy().replace('\\', "/")).filter(|p| records::mentionable(p)).take(20).map(|p| records::file_mention(&p)).collect();
                if !records.is_empty() {
                    let links: Vec<String> = records.iter().map(|r| chat_model::context::context_link(&r.kind, &r.id, &chat_model::context::record_label(r))).collect();
                    this.composing.records.borrow_mut().extend(records.into_iter().map(|r| (r.id.clone(), r)));
                    this.composer.update(cx, |editor, cx| {
                        let at = editor.text().len();
                        editor.replace_range(at, at, &format!("{} ", links.join(" ")), cx);
                    });
                }
            }))
    }

    /// A sent message's images (`.chat-user-images`).
    pub(super) fn message_images(&self, message: &ChatMessage, pal: Pal, cx: &App) -> Option<AnyElement> {
        let images = message.images.as_ref().filter(|i| !i.is_empty())?;
        let thread = self.thread.as_ref()?;
        let folder = self.hub.read(cx).service.store().images_dir(thread);
        let single = images.len() == 1;
        let mut grid = div().flex().flex_wrap().gap(px(6.)).mb(px(6.)).when(single, |d| d.max_w(px(240.))).when(!single, |d| d.max_w(px(246.)));
        for image in images {
            let (w, h) = if single { (240., 180.) } else { (120., 90.) };
            grid = grid.child(
                div()
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(10.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(pal.control_border)
                    .bg(pal.pane)
                    .child(img(folder.join(&image.file)).size_full().object_fit(ObjectFit::Cover)),
            );
        }
        Some(grid.into_any_element())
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
