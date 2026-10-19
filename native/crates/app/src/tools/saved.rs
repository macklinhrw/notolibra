//! Bookmarks and Recent files (`FileExplorer`'s `bookmarks` and `recent`
//! tabs): the saved paths that still exist, each a `.saved-location` row
//! with its folder, bookmark or history icon, its name and its parent
//! folder below in 10 px. A note opens as Files opens it (the group's
//! preview, ⌘ in the background, ⇧ beside); a folder is revealed in Files.
//! Right-click offers Bookmark or Remove bookmark, Open in new tab and
//! Reveal in Finder. The lists are `tools::prefs`, shared with the Electron
//! app.

use super::index::IndexService;
use super::prefs;
use super::{Pal, ToolEvent, UI_FONT};
use crate::icons;
use crate::workspace::LinkOptions;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Bookmarks,
    Recent,
}

/// A row: the saved path and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub folder: bool,
}

/// What a folder row asks of the host.
#[derive(Clone, Debug)]
pub enum SavedEvent {
    RevealFolder(String),
}

impl EventEmitter<SavedEvent> for SavedPane {}

pub struct SavedPane {
    root: PathBuf,
    pub which: Which,
    service: Entity<IndexService>,
    folders: HashSet<String>,
    files: HashSet<String>,
    titles: std::collections::HashMap<String, String>,
    generation: u64,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    _poll: Task<()>,
}

impl SavedPane {
    pub fn new(root: PathBuf, which: Which, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let service = IndexService::of(&root, cx);
        let subscriptions = vec![
            cx.observe(&service, |this: &mut Self, _, cx| this.read_catalog(cx)),
            cx.observe_global::<prefs::Prefs>(|_, cx| cx.notify()),
            cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()),
        ];
        // Changes made in the Electron app, every three seconds while shown.
        let poll_root = root.clone();
        let poll = cx.spawn(async move |this, cx| {
            loop {
                if this.upgrade().is_none() {
                    break;
                }
                let root = poll_root.clone();
                let _ = cx.update(|cx| prefs::sync(&root, cx));
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            }
        });
        let mut this = SavedPane {
            root,
            which,
            service,
            folders: HashSet::new(),
            files: HashSet::new(),
            titles: Default::default(),
            generation: 0,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
            _poll: poll,
        };
        this.read_catalog(cx);
        this
    }

    fn read_catalog(&mut self, cx: &mut Context<Self>) {
        let service = self.service.read(cx);
        if service.generation == self.generation && self.generation > 0 {
            return;
        }
        self.generation = service.generation;
        let (folders, files) = service.index.entries();
        self.titles = service.index.titles();
        self.folders = folders;
        self.files = files;
        cx.notify();
    }

    /// The rows shown: saved paths that exist.
    pub fn rows(&self, cx: &mut App) -> Vec<Row> {
        let saved = prefs::saved(&self.root, cx);
        let list = match self.which {
            Which::Bookmarks => saved.bookmarks,
            Which::Recent => saved.recent,
        };
        list.into_iter()
            .filter_map(|path| {
                let folder = self.folders.contains(&path);
                if !folder && !self.files.contains(&path) {
                    return None;
                }
                let name = self.titles.get(&path).cloned().unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_owned());
                let parent = path.rsplit_once('/').map(|(p, _)| p.to_owned()).unwrap_or_default();
                Some(Row { path, name, parent, folder })
            })
            .collect()
    }

    /// A row's click, for verification runs.
    pub fn open_for_test(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.rows(cx).into_iter().find(|r| r.path == path) {
            self.choose(&row, LinkOptions::default(), cx);
        }
    }

    fn choose(&mut self, row: &Row, options: LinkOptions, cx: &mut Context<Self>) {
        if row.folder {
            cx.emit(SavedEvent::RevealFolder(row.path.clone()));
        } else {
            cx.emit(ToolEvent::OpenNote { path: row.path.clone(), options });
        }
    }

    fn render_row(&self, index: usize, row: &Row, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let icon = if row.folder {
            "folder-open"
        } else if self.which == Which::Bookmarks {
            "bookmark"
        } else {
            "rotate-ccw-clock"
        };
        let (hover, hover_text) = (pal.hover, pal.hover_text);
        let click_row = row.clone();
        let menu_row = row.clone();
        let entity = cx.entity().downgrade();
        let root = self.root.clone();
        div()
            .id(("saved-location", index))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(7.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .rounded(px(6.))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(pal.muted)
            .cursor_pointer()
            .group("saved-row")
            .hover(move |s| s.bg(hover).text_color(hover_text))
            .tooltip({
                let path = row.path.clone();
                move |w, cx| gpui_kit::component::tooltip::Tooltip::new(path.clone()).build(w, cx)
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if let ClickEvent::Mouse(mouse) = event
                    && mouse.down.button != MouseButton::Left
                {
                    return;
                }
                this.choose(&click_row, LinkOptions::from_modifiers(event.modifiers()), cx);
            }))
            .child(icons::icon(icon, icons::DEFAULT, pal.muted).group_hover("saved-row", move |s| s.text_color(hover_text)))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().child(row.name.clone()))
                    .when(!row.parent.is_empty(), |d| d.child(div().text_size(px(10.)).line_height(px(15.)).text_color(pal.muted).group_hover("saved-row", move |s| s.text_color(hover_text)).child(row.parent.clone()))),
            )
            .context_menu(move |menu, _, cx| {
                let bookmarked = prefs::is_bookmarked(&root, &menu_row.path, cx);
                let (toggle_root, toggle_path) = (root.clone(), menu_row.path.clone());
                let open_row = menu_row.clone();
                let open_entity = entity.clone();
                let reveal_path = root.join(&menu_row.path);
                let menu = if menu_row.folder {
                    menu
                } else {
                    menu.item(PopupMenuItem::new("Open in new tab").icon(icons::menu_icon("file-plus-corner")).on_click(move |_, _, cx| {
                        let row = open_row.clone();
                        let _ = open_entity.update(cx, |this, cx| this.choose(&row, LinkOptions { keep: true, ..Default::default() }, cx));
                    }))
                };
                menu.item(PopupMenuItem::new(if bookmarked { "Remove bookmark" } else { "Bookmark" }).icon(icons::menu_icon("bookmark")).on_click(move |_, _, cx| {
                    prefs::toggle_bookmark(&toggle_root, &toggle_path, cx);
                }))
                .separator()
                .item(PopupMenuItem::new("Reveal in Finder").icon(icons::menu_icon("folder-open")).on_click(move |_, _, _| {
                    if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() {
                        log::info!("saved: reveal {}", reveal_path.display());
                    } else {
                        let _ = std::process::Command::new("open").arg("-R").arg(&reveal_path).spawn();
                    }
                }))
            })
            .into_any_element()
    }
}

impl Render for SavedPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let rows = self.rows(cx);
        let empty_bookmarks = self.which == Which::Bookmarks && prefs::saved(&self.root, cx).bookmarks.is_empty();
        let title = match self.which {
            Which::Bookmarks => "Bookmarks",
            Which::Recent => "Recent files",
        };
        let items: Vec<AnyElement> = rows.iter().enumerate().map(|(i, row)| self.render_row(i, row, &pal, cx)).collect();
        div()
            .id("saved-pane")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(pal.sidebar)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .text_color(pal.text)
            .overflow_y_scroll()
            .child(
                div()
                    .px(px(6.))
                    .pb(px(12.))
                    .child(div().px(px(8.)).pt(px(15.)).pb(px(8.)).text_size(px(11.)).line_height(px(16.5)).text_color(pal.muted).child(title))
                    .children(items)
                    .when(empty_bookmarks, |d| d.child(div().p(px(8.)).text_size(px(12.)).line_height(relative(1.7)).text_color(pal.muted).child("Right-click a note or folder to bookmark it."))),
            )
    }
}
