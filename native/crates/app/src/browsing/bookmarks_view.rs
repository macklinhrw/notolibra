//! The Web bookmarks pane (⇧⌘O, Applets → Web bookmarks, Bookmarks → Show
//! All Bookmarks): the vault's bookmark notes (`browsing::notes`), for
//! browsing rather than writing. ("Web" because the Bookmarks tool is the
//! Electron app's saved notes and folders.)
//!
//! It is kept beside Files, though every bookmark is a note there too,
//! because bookmark notes can be anywhere in the vault (a note about a page
//! stars it), and here they open as pages: a click loads the page in the
//! recent browser pane (⌘-click: a new tab), recorded as a bookmark visit.
//!
//! - Notes are grouped by folder, the bookmarks folder and its folders
//!   first, each group's notes by name (as Files sorts them by default).
//!   Groups fold; which are folded is the pane's state (`collapsed`).
//! - The search field lists notes whose name, address or tags hold every word.
//! - The context menu: Open page, Open in new tab, Open note, Edit…
//!   (`star::BookmarkEditor` in a dialog) and Move to Trash.
//! - It reads the in-memory index and follows its revision.

use super::BrowsingEvent;
use super::star::{BookmarkEditor, EditorEvent};
use super::ui::Pal;
use crate::icons;
use crate::tools::field::Field;
use crate::tools::{ToolEvent, UI_FONT, count, patch};
use browser_data::Transition;
use browser_data::bookmark_notes::BookmarkNote;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

const ROW_HEIGHT: f32 = 34.;

impl EventEmitter<BrowsingEvent> for BookmarksView {}
impl EventEmitter<ToolEvent> for BookmarksView {}

#[derive(Clone, Debug)]
pub enum Row {
    Folder { path: String, label: String, notes: usize },
    Note { note: BookmarkNote, icon: Option<i64> },
}

pub struct BookmarksView {
    field: Entity<Field>,
    query: String,
    collapsed: HashSet<String>,
    rows: Vec<Row>,
    folder: String,
    total: usize,
    revision: u64,
    scroll: UniformListScrollHandle,
    pub focus_handle: FocusHandle,
    _poll: Task<()>,
}

/// Whether a note matches every word of `query` (name, address, tags).
fn matches(note: &BookmarkNote, query: &str) -> bool {
    let haystack = format!("{} {} {}", note.title, note.url, note.tags.join(" ")).to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(&word.to_lowercase()))
}

/// Groups of notes by folder: the bookmarks folder's own first, then the
/// rest by path; notes by name within each.
fn group(notes: Vec<BookmarkNote>, base: &str) -> BTreeMap<(u8, String), Vec<BookmarkNote>> {
    let mut groups: BTreeMap<(u8, String), Vec<BookmarkNote>> = BTreeMap::new();
    for note in notes {
        let folder = note.folder().to_owned();
        let rank = u8::from(!(folder == base || folder.starts_with(&format!("{base}/"))));
        groups.entry((rank, folder.to_lowercase())).or_default().push(note);
    }
    for notes in groups.values_mut() {
        notes.sort_by_key(|n| n.title.to_lowercase());
    }
    groups
}

impl BookmarksView {
    pub fn new(state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = state.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
        let collapsed: HashSet<String> = state.get("collapsed").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            Field::new("Search bookmarks", &query, 13., window, cx, move |text, _, cx| {
                let _ = weak.update(cx, |this, cx| this.set_query(text, cx));
            })
        });
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let Ok(()) = this.update(cx, |this, cx| {
                    if super::notes::index().is_some_and(|index| index.revision() != this.revision) {
                        this.load(cx);
                    }
                }) else {
                    break;
                };
            }
        });
        let mut this = BookmarksView {
            field,
            query,
            collapsed,
            rows: Vec::new(),
            folder: String::new(),
            total: 0,
            revision: u64::MAX,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            _poll: poll,
        };
        this.load(cx);
        this
    }

    pub fn focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::tools::field::focus(&self.field, window, cx);
    }

    fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.query {
            return;
        }
        self.query = text.clone();
        cx.emit(ToolEvent::State(patch("query", Value::String(text))));
        self.load(cx);
    }

    /// Rebuilds the rows from the index (icons from the store, off the UI thread).
    fn load(&mut self, cx: &mut Context<Self>) {
        let (Some(index), Some(root)) = (super::notes::index(), super::notes::root()) else { return };
        self.revision = index.revision();
        let all = index.all();
        self.total = all.len();
        self.folder = browser_data::bookmark_notes::bookmarks_folder(&root);
        let notes: Vec<BookmarkNote> = all.into_iter().filter(|n| self.query.trim().is_empty() || matches(n, &self.query)).collect();
        let (query, collapsed, base) = (self.query.clone(), self.collapsed.clone(), self.folder.clone());
        let store = super::store();
        let task = cx.background_executor().spawn(async move {
            let mut rows = Vec::new();
            for ((_, _), notes) in group(notes, &base) {
                let path = notes[0].folder().to_owned();
                let label = if path.is_empty() { "Vault root".to_owned() } else { path.replace('/', " › ") };
                rows.push(Row::Folder { path: path.clone(), label, notes: notes.len() });
                if collapsed.contains(&path) && query.trim().is_empty() {
                    continue;
                }
                for note in notes {
                    let icon = store.place(&note.url).ok().flatten().and_then(|p| p.icon);
                    rows.push(Row::Note { note, icon });
                }
            }
            rows
        });
        cx.spawn(async move |this, cx| {
            let rows = task.await;
            let _ = this.update(cx, |this, cx| {
                this.rows = rows;
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle(&mut self, folder: &str, cx: &mut Context<Self>) {
        if !self.collapsed.remove(folder) {
            self.collapsed.insert(folder.to_owned());
        }
        let mut list: Vec<Value> = self.collapsed.iter().cloned().map(Value::String).collect();
        list.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        cx.emit(ToolEvent::State(patch("collapsed", Value::Array(list))));
        self.load(cx);
    }

    fn open_page(&mut self, note: &BookmarkNote, new_tab: bool, cx: &mut Context<Self>) {
        cx.emit(BrowsingEvent::Open { url: note.url.clone(), transition: Transition::Bookmark, new_tab });
    }

    /// The rows (a folder's label, or a note's name, with whether it's a
    /// note), for verification runs.
    pub fn rows_for_test(&self) -> Vec<(bool, String)> {
        self.rows
            .iter()
            .map(|row| match row {
                Row::Folder { label, .. } => (false, label.clone()),
                Row::Note { note, .. } => (true, note.title.clone()),
            })
            .collect()
    }

    /// Whether the rows lag the index, for verification runs.
    pub fn loading_for_test(&self) -> bool {
        super::notes::index().is_some_and(|index| index.revision() != self.revision)
    }

    /// A folder's click, for verification runs.
    pub fn toggle_for_test(&mut self, folder: &str, cx: &mut Context<Self>) {
        self.toggle(folder, cx);
    }

    /// A note's click, by name, for verification runs.
    pub fn open_for_test(&mut self, title: &str, cx: &mut Context<Self>) {
        let note = self.rows.iter().find_map(|row| match row {
            Row::Note { note, .. } if note.title == title => Some(note.clone()),
            _ => None,
        });
        if let Some(note) = note {
            self.open_page(&note, false, cx);
        }
    }

    fn render_row(&self, index: usize, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let (hover, hover_text) = (pal.list_hover, pal.list_hover_text);
        let group: SharedString = format!("bookmark-row-{index}").into();
        match &self.rows[index] {
            Row::Folder { path, label, notes } => {
                let open = !self.collapsed.contains(path) || !self.query.trim().is_empty();
                let toggled = path.clone();
                div()
                    .id(("bookmark-folder", index))
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(pal.muted)
                    .hover(move |s| s.bg(hover).text_color(hover_text))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(&toggled, cx)))
                    .child(icons::icon(if open { "chevron-down" } else { "chevron-right" }, icons::NAV, pal.muted))
                    .child(icons::icon(if open { "folder-open" } else { "folder" }, 16., pal.muted))
                    .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().font_weight(FontWeight::MEDIUM).child(label.clone()))
                    .child(div().flex_none().text_size(px(11.)).child(count(*notes)))
                    .into_any_element()
            }
            Row::Note { note, icon } => {
                let icon: AnyElement = match icon.and_then(super::icon_image) {
                    Some(image) => img(image).size(px(16.)).flex_none().into_any_element(),
                    None => icons::icon("bookmark", 16., pal.muted).group_hover(group.clone(), move |s| s.text_color(hover_text)).into_any_element(),
                };
                let tags = (!note.tags.is_empty()).then(|| note.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "));
                let (click, menu_note) = (note.clone(), note.clone());
                let entity = cx.entity().downgrade();
                div()
                    .id(("bookmark-row", index))
                    .group(group.clone())
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(36.))
                    .pr(px(12.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover).text_color(hover_text))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if let ClickEvent::Mouse(mouse) = event
                            && mouse.down.button != MouseButton::Left
                        {
                            return;
                        }
                        this.open_page(&click, event.modifiers().secondary(), cx);
                    }))
                    .child(icon)
                    .child(div().flex_shrink(1.).min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(note.title.clone()))
                    .when_some(tags, |d, tags| d.child(div().flex_none().text_size(px(11.)).text_color(pal.accent).child(tags)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(11.))
                            .text_color(pal.muted)
                            .group_hover(group.clone(), move |s| s.text_color(hover_text))
                            .child(browser_data::url::strip_prefix(&note.url).to_owned()),
                    )
                    .context_menu(move |menu, _, _| {
                        let note = menu_note.clone();
                        let (open, new_tab, open_note) = (entity.clone(), entity.clone(), entity.clone());
                        let (n1, n2, n3, n4, n5) = (note.clone(), note.clone(), note.clone(), note.clone(), note.clone());
                        menu.item(PopupMenuItem::new("Open page").icon(icons::menu_icon("globe")).on_click(move |_, _, cx| {
                            let _ = open.update(cx, |this, cx| this.open_page(&n1, false, cx));
                        }))
                        .item(PopupMenuItem::new("Open in new tab").icon(icons::menu_icon("plus")).on_click(move |_, _, cx| {
                            let _ = new_tab.update(cx, |this, cx| this.open_page(&n2, true, cx));
                        }))
                        .item(PopupMenuItem::new("Open note").icon(icons::menu_icon("file-text")).on_click(move |_, _, cx| {
                            let _ = open_note.update(cx, |_, cx| cx.emit(BrowsingEvent::OpenNote(n3.path.clone())));
                        }))
                        .separator()
                        .item(PopupMenuItem::new("Edit…").icon(icons::menu_icon("pencil")).on_click(move |_, window, cx| open_editor(n4.clone(), window, cx)))
                        .item(PopupMenuItem::new("Move to Trash").icon(icons::menu_icon("trash-2")).on_click(move |_, window, cx| {
                            let Some(root) = super::notes::root() else { return };
                            let path = n5.path.clone();
                            let trash = move |cx: &mut App| {
                                let (root, path) = (root.clone(), path.clone());
                                cx.background_executor()
                                    .spawn(async move {
                                        if let Err(error) = super::notes::trash(&root, vec![path]) {
                                            log::warn!("bookmarks: {error}");
                                        }
                                    })
                                    .detach();
                            };
                            let title = format!("Move “{}” to Trash?", n5.title);
                            let detail = format!("{}\n\nThis un-stars {}. You can restore the note from the system Trash, or undo in Files.", n5.path, browser_data::url::strip_prefix(&n5.url));
                            crate::explorer::trash_dialog(window, cx, title, detail, move |_, cx| trash(cx));
                        }))
                    })
                    .into_any_element()
            }
        }
    }
}

/// Opens the bookmark editor for a note in a dialog.
pub fn open_editor(note: BookmarkNote, window: &mut Window, cx: &mut App) {
    let Some(root) = super::notes::root() else { return };
    let editor = cx.new(|cx| BookmarkEditor::new(window, cx));
    let folders = super::notes::folders(&root);
    editor.update(cx, |editor, cx| editor.load(note, root, folders, false, window, cx));
    // Closed from inside the dialog's own update: close it after.
    let dialog_window = window.window_handle();
    cx.subscribe(&editor, move |_, event: &EditorEvent, cx| match event {
        EditorEvent::Closed => cx.defer(move |cx| {
            let _ = dialog_window.update(cx, |_, window, cx| window.close_dialog(cx));
        }),
    })
    .detach();
    let c = crate::appearance::colors(cx);
    let (pane, border, text) = (c[note_model::palette::Var::Pane], c[note_model::palette::Var::ControlBorder], c[note_model::palette::Var::Text]);
    let view = editor.clone();
    window.open_dialog(cx, move |surface, _, _| surface.w(px(400.)).p(px(24.)).bg(pane).border_1().border_color(border).rounded(px(12.)).text_color(text).child(view.clone()));
    let name = editor.read(cx).name_field();
    name.update(cx, |state, cx| state.focus(window, cx));
}

impl Render for BookmarksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let focused = self.field.read(cx).is_focused(window, cx);
        self.field.update(cx, |field, _| field.set_color(pal.text));
        let header = div()
            .pt(px(28.))
            .px(px(28.))
            .pb(px(12.))
            .child(div().mb(px(16.)).text_size(px(24.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Web bookmarks"))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .border_1()
                    .border_color(pal.border)
                    .rounded(px(6.))
                    .text_color(pal.muted)
                    .child(icons::icon("search", 15., pal.muted))
                    .child(div().flex_1().min_w_0().py(px(9.)).child(self.field.clone()))
                    .when(focused, |d| d.child(crate::tools::ring(pal.accent, 2., 6.))),
            )
            .child(div().mt(px(12.)).text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child(format!(
                "{} notes with a web address in their url property, wherever they are in your vault. The star adds them to {}.",
                count(self.total),
                if self.folder.is_empty() { "the vault".to_owned() } else { self.folder.clone() }
            )));
        let list: AnyElement = if self.rows.is_empty() {
            let searching = !self.query.trim().is_empty();
            div()
                .m_auto()
                .px(px(24.))
                .py(px(32.))
                .flex()
                .flex_col()
                .items_center()
                .text_color(pal.muted)
                .child(div().mb(px(8.)).text_color(pal.text).child(if searching { "No bookmarks match." } else { "No bookmarks yet." }))
                .when(!searching, |d| d.child(div().text_size(px(11.)).child("Star a page in the browser (⌘D), or import bookmarks in Settings → Web pages.")))
                .into_any_element()
        } else {
            let entity = cx.entity();
            uniform_list("bookmark-rows", self.rows.len(), move |range, _, cx| {
                entity.update(cx, |this, cx| {
                    let pal = Pal::new(cx);
                    range.map(|index| this.render_row(index, &pal, cx)).collect::<Vec<_>>()
                })
            })
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        div()
            .id("web-bookmarks-pane")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(pal.note_surface)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(relative(1.4))
            .child(header)
            .child(div().flex_1().min_h_0().px(px(16.)).pr(px(15.)).child(list))
    }
}
