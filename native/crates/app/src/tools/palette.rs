//! The ⌘K palette (`SearchDialog.tsx`): All notes (the search view) and
//! Open tabs (`OpenTabsView.tsx`, `matchOpenTabs` in `open-tabs.ts`),
//! switched with the destination buttons or the shortcuts: ⌘K and ⇧⌘K open
//! a scope, the other's shortcut switches to it, and the current scope's
//! closes the palette (0.2.137).
//!
//! It is drawn over the whole window as a root plugin's overlay (above the
//! browser page), 700 × 640 at most, 10% from the top, over `#0007`. The
//! palette's query and filters last for the vault's session.

use super::field::{Field, FieldKey};
use super::search::SearchView;
use super::{Pal, ToolEvent, UI_FONT};
use crate::block_picker::{DIALOG_BACKDROP, DIALOG_SHADOW};
use crate::icons;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

actions!(tools, [SearchNotes, SearchTabs]);

/// `OpenTab`.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenTab {
    pub id: String,
    pub title: String,
    pub path: Option<String>,
    pub kind: String,
    /// 1-based pane (group) number.
    pub pane: usize,
    pub hidden: bool,
    pub active: bool,
    /// Session viewing recency: larger is more recent.
    pub viewed: u64,
}

/// `matchOpenTabs(tabs, query)`: title matches before path matches, then
/// the current tab, viewing recency, pane and title.
pub fn match_open_tabs(tabs: &[OpenTab], query: &str) -> Vec<OpenTab> {
    let needle = query.trim().to_lowercase();
    let terms: Vec<&str> = needle.split_whitespace().collect();
    let score = |tab: &OpenTab| -> Option<u8> {
        if needle.is_empty() {
            return Some(0);
        }
        let title = tab.title.to_lowercase();
        let full = format!("{title} {} {} pane {}", tab.path.as_deref().unwrap_or(""), tab.kind, tab.pane).to_lowercase();
        if title == needle {
            return Some(0);
        }
        if title.starts_with(&needle) {
            return Some(1);
        }
        if title.contains(&needle) {
            return Some(2);
        }
        if terms.iter().all(|term| full.contains(term)) {
            return Some(3);
        }
        if terms.len() == 1 {
            let mut wanted = needle.chars().peekable();
            for c in title.chars() {
                if wanted.peek() == Some(&c) {
                    wanted.next();
                }
            }
            if wanted.peek().is_none() {
                return Some(4);
            }
        }
        None
    };
    let mut hits: Vec<(u8, &OpenTab)> = tabs.iter().filter_map(|tab| score(tab).map(|s| (s, tab))).collect();
    hits.sort_by(|(sa, a), (sb, b)| {
        sa.cmp(sb)
            .then(b.active.cmp(&a.active))
            .then(b.viewed.cmp(&a.viewed))
            .then(a.pane.cmp(&b.pane))
            .then_with(|| note_model::locale_compare(&a.title, &b.title))
    });
    hits.into_iter().map(|(_, tab)| tab.clone()).collect()
}

const TAB_ROW: f32 = 66.;

/// The open tabs, read from the workspace when the list changes.
pub type TabSource = Rc<dyn Fn(&App) -> Vec<OpenTab>>;

/// `OpenTabsView`.
pub struct OpenTabsView {
    field: Entity<Field>,
    query: String,
    tabs: Vec<OpenTab>,
    source: TabSource,
    selected: usize,
    hovered: Option<usize>,
    scroll: UniformListScrollHandle,
    parent: WeakEntity<SearchPalette>,
}

impl OpenTabsView {
    fn new(source: TabSource, tabs: Vec<OpenTab>, parent: WeakEntity<SearchPalette>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            let changed = weak.clone();
            let mut field = Field::new("Search open tabs across all panes…", "", 14., window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| {
                    this.query = text;
                    this.selected = 0;
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                });
            });
            let keys = weak.clone();
            field.on_key(move |key, _, cx| keys.update(cx, |this, cx| this.key(key, cx)).unwrap_or(false));
            field
        });
        OpenTabsView { field, query: String::new(), tabs, source, selected: 0, hovered: None, scroll: UniformListScrollHandle::new(), parent }
    }

    /// Reads the workspace's tabs again, after the current update (the
    /// workspace may be the one updating).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let source = self.source.clone();
        cx.spawn(async move |this, cx| {
            let tabs = cx.update(|cx| source(cx));
            let _ = this.update(cx, |this, cx| {
                this.tabs = tabs;
                cx.notify();
            });
        })
        .detach();
    }

    fn hits(&self) -> Vec<OpenTab> {
        match_open_tabs(&self.tabs, &self.query)
    }

    fn key(&mut self, key: FieldKey, cx: &mut Context<Self>) -> bool {
        let count = self.hits().len();
        let mut step = |delta: isize| {
            if count > 0 {
                self.selected = (self.selected.min(count - 1) as isize + delta).clamp(0, count as isize - 1) as usize;
                self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
            }
        };
        match key {
            FieldKey::Down => step(1),
            FieldKey::Up => step(-1),
            FieldKey::PageDown => step(6),
            FieldKey::PageUp => step(-6),
            FieldKey::Enter { .. } => {
                if let Some(tab) = self.hits().get(self.selected) {
                    let id = tab.id.clone();
                    let _ = self.parent.update(cx, |_, cx| cx.emit(ToolEvent::ActivateTab(id)));
                }
            }
            FieldKey::Escape => {
                let _ = self.parent.update(cx, |_, cx| cx.emit(ToolEvent::Close));
            }
        }
        cx.notify();
        true
    }

    pub fn rows_for_test(&self) -> Vec<(String, String)> {
        self.hits().into_iter().map(|t| (t.id, t.title)).collect()
    }

    pub fn type_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text(text, window, cx));
        self.query = text.to_owned();
        self.selected = 0;
        cx.notify();
    }
}

impl Render for OpenTabsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let hits = Rc::new(self.hits());
        let focused = self.field.read(cx).is_focused(window, cx);
        self.field.update(cx, |field, _| field.set_color(pal.text));
        let total = self.tabs.len();
        let summary = if self.query.trim().is_empty() { format!("{total} open tabs · Recently viewed first") } else { format!("{} of {total} open tabs", hits.len()) };
        let clear = (!self.query.is_empty()).then(|| {
            icons::button("tabs-clear", "x", icons::DEFAULT, 24., pal.muted).p(px(4.)).tooltip("Clear tab search").on_click(cx.listener(|this, _, window, cx| {
                this.type_query("", window, cx);
                super::field::focus(&this.field, window, cx);
            }))
        });
        let parent = self.parent.clone();
        let input = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(12.))
            .border_b_1()
            .border_color(if focused { pal.note_link } else { pal.border })
            .child(icons::icon("search", 18., pal.muted))
            .child(div().flex_1().min_w_0().py(px(5.)).child(self.field.clone()))
            .children(clear)
            .child(
                div()
                    .id("tabs-close")
                    .px(px(5.))
                    .py(px(2.))
                    .border_1()
                    .border_color(pal.border)
                    .rounded(px(6.))
                    .text_size(px(11.))
                    .text_color(pal.muted)
                    .cursor_pointer()
                    .child("Esc")
                    .on_click(move |_, _, cx| {
                        let _ = parent.update(cx, |_, cx| cx.emit(ToolEvent::Close));
                    }),
            );
        let entity = cx.entity();
        let list_hits = hits.clone();
        let list = uniform_list("open-tabs", hits.len(), move |range, _, cx| {
            let hits = list_hits.clone();
            entity.update(cx, |this, cx| {
                let pal = Pal::new(cx);
                range.map(|index| this.row(index, &hits[index], &pal, cx)).collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.scroll)
        .size_full();
        let empty = hits.is_empty().then(|| {
            div().absolute().top_0().left(px(6.)).p(px(12.)).text_size(px(13.)).text_color(pal.muted).child(if self.query.is_empty() { "No tabs are open." } else { "No open tabs match your search." })
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(pal.sidebar)
            .child(input)
            .child(div().px(px(14.)).py(px(8.)).text_size(px(12.)).text_color(pal.muted).child(summary))
            .child(div().relative().flex_1().min_h_0().px(px(6.)).child(list).children(empty))
            .child(div().px(px(14.)).py(px(8.)).text_size(px(11.)).text_color(pal.muted).border_t_1().border_color(pal.border).child("↑↓ choose · Enter switch to tab · Esc cancel"))
    }
}

impl OpenTabsView {
    fn row(&self, index: usize, tab: &OpenTab, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let selected = index == self.selected;
        let hovered = self.hovered == Some(index);
        let (background, text, secondary) = if hovered {
            (Some(pal.list_hover), pal.list_hover_text, pal.list_hover_text)
        } else if selected {
            (Some(pal.tool_active), pal.tool_active_text, pal.tool_active_text)
        } else {
            (None, pal.text, pal.muted)
        };
        let icon = super::icon(&tab.kind).unwrap_or(match tab.kind.as_str() {
            "note" | "pdf" => "file-text",
            "files" => "files",
            "browser" => "globe",
            "launcher" => "layout-grid",
            "epub" => "book-open",
            "ebooks" => "library",
            _ => "panel-top",
        });
        let path = tab.path.clone().unwrap_or_else(|| if tab.kind == "launcher" { "Empty tab".into() } else { "Workspace view".into() });
        let id = tab.id.clone();
        let parent = self.parent.clone();
        div()
            .id(("open-tab", index))
            .h(px(TAB_ROW))
            .w_full()
            .flex()
            .items_start()
            .gap(px(8.))
            .p(px(10.))
            .border_1()
            .border_color(if selected { pal.control_border } else { gpui_kit::transparent_black() })
            .rounded(px(5.))
            .overflow_hidden()
            .when_some(background, |row, bg| row.bg(bg))
            .text_color(text)
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let next = if *hovered { Some(index) } else if this.hovered == Some(index) { None } else { this.hovered };
                if next != this.hovered {
                    this.hovered = next;
                    cx.notify();
                }
            }))
            .on_click(move |_, _, cx| {
                let id = id.clone();
                let _ = parent.update(cx, |_, cx| cx.emit(ToolEvent::ActivateTab(id)));
            })
            .child(div().mt(px(3.)).flex_none().child(icons::icon(icon, 15., secondary)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).whitespace_nowrap().overflow_hidden().text_ellipsis().child(tab.title.clone()))
                    .child(div().text_size(px(11.)).text_color(secondary).whitespace_nowrap().overflow_hidden().text_ellipsis().child(path)),
            )
            .child(
                div()
                    .flex_none()
                    .mt(px(3.))
                    .text_size(px(10.))
                    .line_height(px(18.))
                    .text_color(secondary)
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(format!("Pane {}", tab.pane))
                    .when(tab.hidden, |d| d.child("Hidden"))
                    .when(!tab.hidden && tab.active, |d| d.child("Current")),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    All,
    Tabs,
}

/// `SearchDialog`.
pub struct SearchPalette {
    pub mode: Mode,
    pub search: Entity<SearchView>,
    pub tabs: Entity<OpenTabsView>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl SearchPalette {
    pub fn new(mode: Mode, search: Entity<SearchView>, source: TabSource, tabs: Vec<OpenTab>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let tabs = cx.new(|cx| OpenTabsView::new(source, tabs, weak, window, cx));
        let forward = cx.subscribe(&search, |_, _, event: &ToolEvent, cx| cx.emit(event.clone()));
        SearchPalette { mode, search, tabs, focus_handle: cx.focus_handle(), _subscriptions: vec![forward] }
    }

    /// Focuses the current scope's field.
    pub fn focus_entity(palette: &Entity<SearchPalette>, window: &mut Window, cx: &mut App) {
        let (mode, search, tabs) = {
            let p = palette.read(cx);
            (p.mode, p.search.clone(), p.tabs.clone())
        };
        match mode {
            Mode::All => search.update(cx, |s, cx| s.focus_input(window, cx)),
            Mode::Tabs => {
                let field = tabs.read(cx).field.clone();
                super::field::focus(&field, window, cx);
            }
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        match self.mode {
            Mode::All => self.search.update(cx, |s, cx| s.focus_input(window, cx)),
            Mode::Tabs => {
                let field = self.tabs.read(cx).field.clone();
                super::field::focus(&field, window, cx);
            }
        }
    }

    /// A shortcut for `mode`: switches to it, or closes when already there.
    pub fn shortcut(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode {
            cx.emit(ToolEvent::Close);
        } else {
            self.set_mode(mode, window, cx);
        }
    }

    pub fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        if mode == Mode::Tabs {
            self.tabs.update(cx, |tabs, cx| tabs.refresh(cx));
        }
        self.focus(window, cx);
        cx.notify();
    }
}

impl Render for SearchPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let viewport = window.viewport_size();
        let width = px(700.).min(viewport.width - px(40.));
        let height = px(640.).min(viewport.height - px(100.));
        let destination = |id: &'static str, label: &'static str, key: &'static str, mode: Mode, cx: &mut Context<Self>| {
            let pressed = self.mode == mode;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(pressed, |b| b.bg(pal.tool_active).text_color(pal.tool_active_text))
                .when(!pressed, |b| b.text_color(pal.muted).hover(|s| s.bg(pal.hover).text_color(pal.hover_text)))
                .child(label)
                // `kbd`: a 1 px `--control-border` chip, 1 px × 4 px padding.
                .child(div().px(px(4.)).py(px(1.)).border_1().border_color(pal.control_border).rounded(px(4.)).text_size(px(11.)).line_height(relative(1.5)).text_color(pal.muted).child(key))
                .on_click(cx.listener(move |this, _, window, cx| this.set_mode(mode, window, cx)))
        };
        let destinations = div()
            .flex()
            .gap(px(4.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(pal.border)
            .bg(pal.sidebar)
            .child(destination("palette-all", "All notes", "⌘K", Mode::All, cx))
            .child(destination("palette-tabs", "Open tabs", "⌘⇧K", Mode::Tabs, cx));
        let body: AnyView = match self.mode {
            Mode::All => self.search.clone().into(),
            Mode::Tabs => self.tabs.clone().into(),
        };
        let panel = div()
            .id("search-dialog")
            .key_context("SearchPalette")
            .track_focus(&self.focus_handle)
            .w(width)
            .h(height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(pal.pane)
            .border_1()
            .border_color(pal.control_border)
            .rounded(px(9.))
            .shadow(vec![BoxShadow::new(px(0.), px(18.), rgba(DIALOG_SHADOW).into()).blur_radius(px(70.))])
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &SearchNotes, window, cx| this.shortcut(Mode::All, window, cx)))
            .on_action(cx.listener(|this, _: &SearchTabs, window, cx| this.shortcut(Mode::Tabs, window, cx)))
            .child(destinations)
            .child(div().flex_1().min_h_0().child(body));
        div()
            .id("search-dialog-backdrop")
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            .bg(rgba(DIALOG_BACKDROP))
            .flex()
            .justify_center()
            .items_start()
            .pt(viewport.height * 0.1)
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ToolEvent::Close)))
            .child(panel)
    }
}

/// The window's palette, if open.
pub struct PaletteLayer {
    pub palette: Option<Entity<SearchPalette>>,
}

impl RootPlugin for PaletteLayer {}

impl Render for PaletteLayer {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        div().children(self.palette.clone().map(|palette| deferred(anchored().position(point(px(0.), px(0.))).child(div().w(viewport.width).h(viewport.height).child(palette))).with_priority(3)))
    }
}

/// Mounts the palette's layer over every window and binds ⌘K and ⇧⌘K.
pub fn register(cx: &mut App) {
    Root::register_plugin(cx, |_, cx| {
        cx.observe_global::<crate::appearance::Appearance>(|layer: &mut PaletteLayer, cx| {
            if let Some(palette) = &layer.palette {
                palette.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        PaletteLayer { palette: None }
    });
    cx.bind_keys([KeyBinding::new("cmd-k", SearchNotes, None), KeyBinding::new("cmd-shift-k", SearchTabs, None)]);
}

pub fn layer(window: &Window, cx: &App) -> Option<Entity<PaletteLayer>> {
    Root::read(window, cx).plugin::<PaletteLayer>()
}

/// The open palette in `window`.
pub fn current(window: &Window, cx: &App) -> Option<Entity<SearchPalette>> {
    layer(window, cx).and_then(|layer| layer.read(cx).palette.clone())
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{OpenTab, match_open_tabs};

    fn tab(id: &str, title: &str, viewed: u64, path: Option<&str>) -> OpenTab {
        OpenTab { id: id.into(), title: title.into(), path: path.map(str::to_owned), kind: "note".into(), pane: 1, hidden: false, active: false, viewed }
    }

    fn ids(tabs: Vec<OpenTab>) -> Vec<String> {
        tabs.into_iter().map(|t| t.id).collect()
    }

    #[test]
    fn orders_empty_queries_by_recency_and_keeps_duplicates() {
        let mut b = tab("b", "Same", 3, None);
        b.pane = 2;
        b.hidden = true;
        let tabs = vec![tab("a", "Same", 1, None), b, tab("c", "Other", 2, None)];
        assert_eq!(ids(match_open_tabs(&tabs, "")), ["b", "c", "a"]);
        assert_eq!(ids(match_open_tabs(&tabs, "same")), ["b", "a"]);
    }

    #[test]
    fn prefers_exact_and_prefix_titles_over_paths_with_terms_and_abbreviations() {
        let tabs = vec![tab("a", "Planning", 1, Some("Work/Planning.md")), tab("b", "Plan", 0, None), tab("c", "Other", 4, Some("Plan/Other.md")), tab("d", "Project launch notes", 3, None)];
        assert_eq!(ids(match_open_tabs(&tabs, "plan")), ["b", "a", "c", "d"]);
        assert_eq!(match_open_tabs(&tabs, "work planning")[0].id, "a");
        assert_eq!(match_open_tabs(&tabs, "pln")[0].id, "d");
        assert!(match_open_tabs(&tabs, "absent").is_empty());
        let mut second = tabs[0].clone();
        second.pane = 2;
        assert_eq!(match_open_tabs(&[second], "pane 2")[0].id, "a");
    }
}
