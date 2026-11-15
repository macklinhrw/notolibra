//! The browser toolbar's star and the bookmark editor. A bookmark is a
//! note (`browsing::notes`, `browser_data::bookmark_notes`).
//!
//! - **The star** is filled (the accent colour) while some note in the
//!   vault has the page's address. Clicking it, or ⌘D, makes a note for the
//!   page in the bookmarks folder (named after the page's title) and opens
//!   the editor; on a bookmarked page it opens the editor for its note.
//! - **The editor** (a popover from the star, or a dialog from the Web
//!   bookmarks pane): the note's name, its folder (the bookmarks folder and
//!   the folders inside it), its tags (comma-separated); Open note, Move to
//!   Trash and Done. Done, Enter, or closing the popover saves: tags are
//!   rewritten in the note's properties, a new name or folder is a move
//!   through the vault's file operations (links to the note are rewritten,
//!   and ⌘Z in Files undoes it). Move to Trash un-stars the page; it asks
//!   first when the note has text of its own.
//! - Vault reads and writes happen off the UI thread; the star reads the
//!   in-memory index.

use super::notes;
use crate::browser_pane::BrowserPane;
use ::ui::{InputEvent, InputState};
use browser_data::bookmark_notes::BookmarkNote;
use gpui_kit::*;
use std::path::PathBuf;
use ui::StyledExt as _;

pub fn init(_: &mut App) {}

/// What the editor tells its host.
pub enum EditorEvent {
    /// Saved, trashed or opened: close the popover or dialog.
    Closed,
}

impl EventEmitter<EditorEvent> for BookmarkEditor {}

pub struct BookmarkEditor {
    /// The note being edited, and its vault.
    bookmark: Option<(BookmarkNote, PathBuf)>,
    /// Made just now (the heading says so).
    added: bool,
    name: Entity<InputState>,
    tags: Entity<InputState>,
    folder: String,
    folders: Vec<String>,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// A folder as the editor lists it: its path inside the bookmarks folder.
fn folder_label(base: &str, folder: &str) -> String {
    match folder.strip_prefix(base) {
        Some("") => base.rsplit('/').next().unwrap_or(base).to_owned(),
        Some(rest) => format!("{} › {}", base.rsplit('/').next().unwrap_or(base), rest.trim_start_matches('/').replace('/', " › ")),
        None if folder.is_empty() => "Vault root".to_owned(),
        None => folder.replace('/', " › "),
    }
}

impl BookmarkEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let tags = cx.new(|cx| InputState::new(window, cx).placeholder("Separate tags with commas"));
        let enter = |this: &mut Self, _: &Entity<InputState>, event: &InputEvent, _: &mut Window, cx: &mut Context<Self>| {
            if let InputEvent::PressEnter { .. } = event {
                this.done(cx);
            }
        };
        let subscriptions = vec![cx.subscribe_in(&name, window, enter), cx.subscribe_in(&tags, window, enter)];
        BookmarkEditor {
            bookmark: None,
            added: false,
            name,
            tags,
            folder: String::new(),
            folders: Vec::new(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Shows a bookmark note (with the folders to choose from).
    pub fn load(
        &mut self,
        bookmark: BookmarkNote,
        root: PathBuf,
        folders: Vec<String>,
        added: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name.update(cx, |s, cx| s.set_value(bookmark.title.clone(), window, cx));
        self.tags.update(cx, |s, cx| s.set_value(bookmark.tags.join(", "), window, cx));
        self.folder = bookmark.folder().to_owned();
        let mut folders = folders;
        if !folders.contains(&self.folder) {
            folders.insert(0, self.folder.clone());
        }
        self.folders = folders;
        self.bookmark = Some((bookmark, root));
        self.added = added;
        cx.notify();
    }

    /// The name field (focused when the editor opens in a dialog).
    pub fn name_field(&self) -> Entity<InputState> {
        self.name.clone()
    }

    /// The note shown, for verification runs.
    pub fn bookmark(&self) -> Option<&BookmarkNote> {
        self.bookmark.as_ref().map(|(b, _)| b)
    }

    /// Sets the name field, for verification runs.
    pub fn set_name_for_test(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |s, cx| s.set_value(name.to_owned(), window, cx));
    }

    /// Saves the fields and closes.
    pub fn done(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
        cx.emit(EditorEvent::Closed);
    }

    /// Saves the fields (on Done, and when the star's popover closes).
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some((bookmark, root)) = self.bookmark.clone() else { return };
        let name = self.name.read(cx).value().trim().to_owned();
        let name = if name.is_empty() { bookmark.title.clone() } else { name };
        let tags: Vec<String> =
            self.tags.read(cx).value().split(',').map(|t| t.trim().trim_start_matches('#').to_owned()).filter(|t| !t.is_empty()).collect();
        let folder = self.folder.clone();
        if name == bookmark.title && tags == bookmark.tags && folder == bookmark.folder() {
            return;
        }
        let (edit_name, edit_folder, edit_tags) = (name.clone(), folder.clone(), tags.clone());
        cx.background_executor()
            .spawn(async move {
                let _lock = notes::write_lock().lock();
                match notes::edit(&root, &bookmark, &edit_name, &edit_folder, &edit_tags) {
                    Ok(path) => log::info!("bookmarks: saved {path}"),
                    Err(error) => log::warn!("bookmarks: {error}"),
                }
            })
            .detach();
        // Saved once: a second close changes nothing.
        if let Some((shown, _)) = &mut self.bookmark {
            shown.title = browser_data::bookmark_notes::file_title(&name, &shown.url);
            shown.tags = tags;
            shown.path = if folder.is_empty() { format!("{}.md", shown.title) } else { format!("{folder}/{}.md", shown.title) };
        }
    }

    /// Move to Trash: asks first when the note has text of its own.
    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((bookmark, root)) = self.bookmark.clone() else { return };
        cx.emit(EditorEvent::Closed);
        let trash = {
            let (root, path) = (root.clone(), bookmark.path.clone());
            move |cx: &mut App| {
                let (root, path) = (root.clone(), path.clone());
                cx.background_executor()
                    .spawn(async move {
                        if let Err(error) = notes::trash(&root, vec![path]) {
                            log::warn!("bookmarks: {error}");
                        }
                    })
                    .detach();
            }
        };
        if notes::has_body(&root, &bookmark.path) {
            let title = format!("Move “{}” to Trash?", bookmark.title);
            let detail =
                format!("{}\n\nThe note has text of your own. You can restore it from the system Trash, or undo in Files.", bookmark.path);
            crate::explorer::trash_dialog(window, cx, title, detail, move |_, cx| trash(cx));
        } else {
            self.bookmark = None;
            trash(cx);
        }
    }

    /// The Move to Trash button, for verification runs (no confirmation).
    pub fn remove_for_test(&mut self, cx: &mut Context<Self>) {
        if let Some((bookmark, root)) = self.bookmark.take() {
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = notes::trash(&root, vec![bookmark.path]) {
                        log::warn!("bookmarks: {error}");
                    }
                })
                .detach();
        }
        cx.emit(EditorEvent::Closed);
    }

    /// Open note: the note in the documents (saving the fields first).
    fn open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        let Some((bookmark, root)) = self.bookmark.clone() else { return };
        cx.emit(EditorEvent::Closed);
        let (host, path, handle) = (crate::host::current(), root.join(&bookmark.path), window.window_handle());
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(host) = host {
                    host.open_note(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, None, window, cx);
                }
            });
        });
    }
}

impl Focusable for BookmarkEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BookmarkEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let base = self.bookmark.as_ref().map(|(_, root)| browser_data::bookmark_notes::bookmarks_folder(root)).unwrap_or_default();
        let values = self.folders.clone();
        let entity = cx.entity().downgrade();
        let folder_select = ui::Select::new("bookmark-folder")
            .options(self.folders.iter().map(|f| folder_label(&base, f)))
            .selected(self.folders.iter().position(|f| *f == self.folder))
            .w_full()
            .on_change(move |index, _, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.folder = values[*index].clone();
                    cx.notify();
                });
            });
        let path = self.bookmark.as_ref().map(|(b, _)| b.path.clone()).unwrap_or_default();
        div()
            .track_focus(&self.focus_handle)
            .w(px(340.))
            .p(px(4.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .font_family(ui::FONT)
            .text_style(ui::Type::Body)
            .text_color(c.foreground)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_style(ui::Type::Title).child(if self.added { "Bookmark added" } else { "Edit bookmark" }))
                    .child(
                        div()
                            .text_style(ui::Type::Caption)
                            .text_color(c.muted_foreground)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(format!("A note: {path}")),
                    ),
            )
            .child(ui::Field::new("Name").control(ui::TextField::new(&self.name)))
            .child(ui::Field::new("Folder").control(folder_select))
            .child(ui::Field::new("Tags").control(ui::TextField::new(&self.tags)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mt(px(4.))
                    .child(
                        ui::Button::new("bookmark-open-note")
                            .label("Open note")
                            .icon("file-text")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.open_note(window, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        ui::Button::new("bookmark-remove")
                            .icon("trash")
                            .quiet()
                            .small()
                            .tooltip("Move to Trash")
                            .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
                    )
                    .child(
                        ui::Button::new("bookmark-done")
                            .label("Done")
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.done(cx))),
                    ),
            )
    }
}

impl BrowserPane {
    /// The star, or ⌘D: makes the page's note if it has none, then opens
    /// the editor.
    pub fn star(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (url, title) = {
            let state = self.page.lock().unwrap();
            (state.url.clone(), state.title.clone())
        };
        // Bookmark notes hold web pages (`bookmark_notes`).
        if !browser_data::url::is_web(&url) {
            return;
        }
        let (Some(index), Some(root)) = (notes::index(), notes::root()) else { return };
        let task = cx.background_executor().spawn(async move {
            let _lock = notes::write_lock().lock();
            let (bookmark, added) = match index.notes_for(&url).into_iter().next() {
                Some(note) => (note, false),
                None => {
                    let title = if title.is_empty() || title == url { browser_data::url::host(&url) } else { title };
                    match notes::create(&url, &title) {
                        Ok(note) => (note, true),
                        Err(error) => {
                            log::warn!("bookmarks: {error}");
                            return None;
                        }
                    }
                }
            };
            let folders = notes::folders(&root);
            Some((bookmark, folders, added, url, root))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some((bookmark, folders, added, url, root)) = task.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.bookmarked = Some((url, true));
                this.star_editor.update(cx, |editor, cx| editor.load(bookmark, root, folders, added, window, cx));
                this.star_open = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// The star's popover opened or closed; closing saves the editor.
    pub fn star_open_changed(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open {
            self.star(window, cx);
            return;
        }
        if self.star_open {
            self.star_editor.update(cx, |editor, cx| editor.save(cx));
        }
        self.star_open = false;
        cx.notify();
    }

    /// Re-reads whether the page is bookmarked when its address or the
    /// vault's bookmarks changed (an in-memory lookup).
    pub fn refresh_bookmarked(&mut self, cx: &mut Context<Self>) {
        let Some(index) = notes::index() else { return };
        let url = self.page.lock().unwrap().url.clone();
        let revision = index.revision();
        if self.bookmarked.as_ref().is_some_and(|(shown, _)| *shown == url) && self.bookmark_revision == revision {
            return;
        }
        self.bookmark_revision = revision;
        let bookmarked = index.is_bookmarked(&url);
        if self.bookmarked.as_ref() != Some(&(url.clone(), bookmarked)) {
            self.bookmarked = Some((url, bookmarked));
            cx.notify();
        }
    }

    /// Whether the star shows the page bookmarked, for verification runs.
    pub fn starred_for_test(&self) -> bool {
        let url = self.page.lock().unwrap().url.clone();
        self.bookmarked.as_ref().is_some_and(|(shown, bookmarked)| *shown == url && *bookmarked)
    }

    /// The star's editor and whether it's open, for verification runs.
    pub fn star_editor_for_test(&self) -> (Entity<BookmarkEditor>, bool) {
        (self.star_editor.clone(), self.star_open)
    }
}
