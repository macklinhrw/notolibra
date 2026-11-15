//! The ⌘K palette's Open tabs mode (⇧⌘K; `OpenTabsView.tsx`, `matchOpenTabs`
//! in `open-tabs.ts`), in the Lens design: the tabs of this workspace or of
//! all workspaces (Macklin, October 22, 2026: "we also need a separate mode
//! for viewing active tabs, either in the current workspace or all
//! workspaces").
//!
//! - **Scope:** This workspace or All workspaces, a chip at the field's
//!   right beside the lit Tabs toggle; Tab and ⇧Tab (or a click) switch
//!   it. The choice lasts for the session.
//! - **All workspaces** groups the rows by workspace (its emoji and name,
//!   the shown one first), then by pane (the pane the palette was opened
//!   from first, then the others in order), keeping `matchOpenTabs`' order in
//!   each group. Only workspaces already loaded or prepared are listed
//!   (they are prepared shortly after launch); the others are named as not
//!   loaded yet rather than read here.
//! - **Rows:** the kind's tile (a page's favicon, live as its tab shows it),
//!   the title with its unsaved dot, then a step dimmer the site and path or
//!   the folders (none for a view), and Current, Hidden or Unloaded; search
//!   matches marked in both lines (`chrome::row`). Pane ids can repeat
//!   across workspaces, so a tab is
//!   (workspace, pane).
//! - **Enter** activates the tab, switching to its workspace first.
//! - **Preview:** a note's text from the index, a page's title and address,
//!   the workspace and pane, read off the UI thread.

use super::ToolEvent;
use super::lens::{NotePreview, ago, folders};
use super::lens_chrome::{self as chrome, Look};
use super::lens_model::{Tint, hue};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use ui::StyledExt as _;

/// `OpenTab`: a tab of a workspace.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenTab {
    /// The pane's id (unique within its workspace).
    pub id: String,
    /// The workspace's id.
    pub workspace: String,
    pub title: String,
    /// A file's vault path or a page's address.
    pub path: Option<String>,
    pub kind: String,
    /// 1-based pane (group) number.
    pub pane: usize,
    pub hidden: bool,
    /// The tab shown now (in the shown workspace).
    pub active: bool,
    /// Its view isn't built (never shown since launch, or unloaded idle).
    pub unloaded: bool,
    /// Session viewing recency within its workspace: larger is more recent.
    pub viewed: u64,
    /// Unsaved edits.
    pub dirty: bool,
    /// A page's live favicon, as its tab shows it (else history's).
    pub favicon: Option<std::sync::Arc<Image>>,
}

/// A workspace, as the palette lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceInfo {
    pub id: String,
    pub name: String,
    /// Its emoji, else its initial.
    pub mark: String,
    pub current: bool,
    /// Its tabs are known (shown, visited or prepared).
    pub loaded: bool,
}

/// Every known tab, and the workspaces in the switcher's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabList {
    pub tabs: Vec<OpenTab>,
    pub workspaces: Vec<WorkspaceInfo>,
}

impl TabList {
    pub fn current(&self) -> Option<&WorkspaceInfo> {
        self.workspaces.iter().find(|w| w.current)
    }
}

/// The tabs, read from the workspace when the palette asks.
pub type TabSource = Rc<dyn Fn(&App) -> TabList>;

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

/// Which tabs the mode lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Workspace,
    All,
}

impl Scope {
    pub fn id(self) -> &'static str {
        match self {
            Scope::Workspace => "workspace",
            Scope::All => "all",
        }
    }

    pub fn from_id(id: &str) -> Scope {
        if id == "all" { Scope::All } else { Scope::Workspace }
    }
}

/// A line of the tabs list.
#[derive(Clone, Debug, PartialEq)]
pub enum TabLine {
    /// A workspace's heading (All workspaces).
    Workspace {
        name: String,
        mark: String,
        current: bool,
        count: usize,
    },
    /// A pane's heading.
    Pane {
        pane: usize,
        count: usize,
    },
    Tab(OpenTab),
    /// The workspaces whose tabs aren't known yet.
    NotLoaded(Vec<String>),
}

pub const WORKSPACE_HEIGHT: f32 = 34.;
pub const PANE_HEIGHT: f32 = 24.;
pub const TAB_HEIGHT: f32 = 42.;

impl TabLine {
    pub fn height(&self) -> f32 {
        match self {
            TabLine::Workspace { .. } => WORKSPACE_HEIGHT,
            TabLine::Pane { .. } => PANE_HEIGHT,
            TabLine::Tab(_) | TabLine::NotLoaded(_) => TAB_HEIGHT,
        }
    }

    pub fn tab(&self) -> Option<&OpenTab> {
        match self {
            TabLine::Tab(tab) => Some(tab),
            _ => None,
        }
    }
}

/// The lines for `query` in `scope`: this workspace's matches by pane
/// (headings only for two or more), `matchOpenTabs` order within; or every workspace's, by workspace (the shown one
/// first, then the switcher's order), then pane, `matchOpenTabs` order
/// within, with the workspaces not loaded yet named last.
pub fn arrange_tabs(list: &TabList, query: &str, scope: Scope) -> Vec<TabLine> {
    let current = list.current().map(|w| w.id.clone()).unwrap_or_default();
    // Whether or not the current tab matches the query.
    let from = list.tabs.iter().find(|t| t.active && t.workspace == current).map(|t| t.pane);
    if scope == Scope::Workspace {
        // By pane, as All workspaces is, without the workspace's heading;
        // one pane needs no heading (Macklin, October 29, 2026: "there
        // should still be separators for panes").
        let mine: Vec<OpenTab> = list.tabs.iter().filter(|t| t.workspace == current).cloned().collect();
        let matched = match_open_tabs(&mine, query);
        let tabs: Vec<&OpenTab> = matched.iter().collect();
        let mut lines = Vec::new();
        by_pane(&tabs, from, &mut lines);
        if lines.iter().filter(|l| matches!(l, TabLine::Pane { .. })).count() == 1 {
            lines.retain(|l| l.tab().is_some());
        }
        return lines;
    }
    let matched = match_open_tabs(&list.tabs, query);
    let mut order: Vec<&WorkspaceInfo> = list.workspaces.iter().filter(|w| w.current).collect();
    order.extend(list.workspaces.iter().filter(|w| !w.current));
    let mut lines = Vec::new();
    for workspace in order {
        let tabs: Vec<&OpenTab> = matched.iter().filter(|t| t.workspace == workspace.id).collect();
        if tabs.is_empty() {
            continue;
        }
        lines.push(TabLine::Workspace {
            name: workspace.name.clone(),
            mark: workspace.mark.clone(),
            current: workspace.current,
            count: tabs.len(),
        });
        by_pane(&tabs, workspace.current.then_some(from).flatten(), &mut lines);
    }
    let waiting: Vec<String> =
        list.workspaces.iter().filter(|w| !w.loaded).map(|w| format!("{} {}", w.mark, w.name).trim().to_owned()).collect();
    if !waiting.is_empty() {
        lines.push(TabLine::NotLoaded(waiting));
    }
    lines
}

/// `tabs` under their panes' headings, `tabs`' order within: `from`, the
/// pane holding the current tab (where the palette was opened), first, then the
/// others in order (Macklin, October 31, 2026: "when you open the pane
/// search from a specific pane, that pane's tabs/section should be at the
/// top of the search").
fn by_pane(tabs: &[&OpenTab], from: Option<usize>, lines: &mut Vec<TabLine>) {
    let mut panes: Vec<usize> = tabs.iter().map(|t| t.pane).collect();
    panes.sort_unstable();
    panes.dedup();
    if let Some(from) = from {
        panes.sort_by_key(|&pane| pane != from);
    }
    for pane in panes {
        let in_pane: Vec<&&OpenTab> = tabs.iter().filter(|t| t.pane == pane).collect();
        lines.push(TabLine::Pane { pane, count: in_pane.len() });
        lines.extend(in_pane.into_iter().map(|t| TabLine::Tab((*t).clone())));
    }
}

/// A tab kind's icon and hue.
fn kind_look(kind: &str) -> (&'static str, Tint) {
    match kind {
        "note" => ("file-text", hue::PAGE),
        "pdf" => ("file-text", hue::BOOK),
        "epub" | "ebooks" => ("book-open", hue::BOOK),
        "browser" => ("globe", hue::WEB),
        "launcher" => ("layout-grid", hue::APPLET),
        "chat" => ("messages-square", hue::CHAT),
        "code" => ("code-xml", hue::CODE),
        "terminal" => ("square-terminal", hue::CODE),
        "files" => ("files", hue::APPLET),
        other => (super::icon(other).unwrap_or("panel-top"), hue::APPLET),
    }
}

/// A tab's row (`chrome::row`): its favicon (a page's, live as its tab
/// shows it, else the one history keeps) or its kind's glyph; the title
/// with a dot for unsaved edits; then where it is: a page's site and path,
/// a note's folders. A view (Outline, Calendar) has no place, so its title
/// stands alone. Current is a badge; Hidden and Unloaded are quiet words,
/// and an unloaded tab is dimmed.
fn tab_row(look: &Look, index: usize, tab: &OpenTab, needle: &str, selected: bool, shortcut: Option<String>) -> Stateful<Div> {
    let (icon, tint) = kind_look(&tab.kind);
    let mut spec = chrome::RowSpec::new(icon, Some(tint), tab.title.clone());
    spec.image = (tab.kind == "browser")
        .then(|| tab.favicon.clone().or_else(|| tab.path.as_deref().and_then(crate::browsing::stored_page_icon)))
        .flatten();
    spec.ranges = find_all(&tab.title, needle);
    spec.place = match tab.path.as_deref() {
        Some(url) if tab.kind == "browser" => chrome::web_place(url),
        Some(path) => chrome::folder_place(path),
        None if tab.kind == "launcher" => vec![("New tab".to_owned(), chrome::Ink::Rest)],
        None => Vec::new(),
    };
    spec.place_ranges = find_all(&chrome::place_text(&spec.place), needle);
    if tab.active {
        spec.badges.push(("Current".into(), ui::Tone::Accent));
    }
    spec.quiet = [(tab.hidden, "Hidden"), (tab.unloaded, "Unloaded")].into_iter().filter(|(on, _)| *on).map(|(_, w)| w).collect();
    spec.dirty = tab.dirty;
    spec.dim = tab.unloaded;
    chrome::row(look, ("tab-row", index), spec, selected, shortcut, TAB_HEIGHT)
}

/// What a tab's preview reads off the UI thread.
#[derive(Clone)]
enum TabPreview {
    Note(NotePreview),
    Web { visits: i64, last_visit: Option<i64> },
}

/// `OpenTabsView`.
pub struct OpenTabsView {
    field: Entity<ui::TextInput>,
    query: String,
    list: TabList,
    source: TabSource,
    scope: Scope,
    lines: Vec<TabLine>,
    selected: usize,
    glide: chrome::Glide,
    root: PathBuf,
    previews: HashMap<(String, String), TabPreview>,
    /// The preview pane, cross-fading (`chrome::Crossfade`).
    pane: chrome::Crossfade<OpenTab>,
    docs: super::lens::NoteDocs,
    /// The preview's text width, set as the panel draws.
    preview_width: std::cell::Cell<f32>,
    pub focus_handle: FocusHandle,
    /// ⌥ tapped: the selected tab's whole preview shows over the palette, and
    /// holds the focus (`peek_focus`) so only it takes input.
    peek: bool,
    peek_focus: FocusHandle,
}

impl OpenTabsView {
    /// The view over `list` (read by the caller, which may be the workspace
    /// updating now); later reads go through `source`.
    pub fn new(root: PathBuf, source: TabSource, list: TabList, scope: Scope, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            let changed = weak.clone();
            let mut field = ui::TextInput::sized("Search open tabs…", "", 19., window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| {
                    this.query = text;
                    this.arrange(true, cx);
                });
            });
            let keys = weak.clone();
            field.on_key(move |key, _, cx| keys.update(cx, |this, cx| this.key(key, cx)).unwrap_or(false));
            field
        });
        let mut this = OpenTabsView {
            field,
            query: String::new(),
            list,
            source,
            scope,
            lines: Vec::new(),
            selected: 0,
            glide: chrome::Glide::default(),
            root,
            previews: HashMap::new(),
            pane: chrome::Crossfade::default(),
            docs: super::lens::NoteDocs::default(),
            preview_width: std::cell::Cell::new(400.),
            focus_handle: cx.focus_handle(),
            peek: false,
            peek_focus: cx.focus_handle(),
        };
        this.arrange(true, cx);
        this
    }

    pub fn field(&self) -> Entity<ui::TextInput> {
        self.field.clone()
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// Reads the workspaces' tabs again, after the current update (the
    /// workspace may be the one updating).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let source = self.source.clone();
        cx.spawn(async move |this, cx| {
            let list = cx.update(|cx| source(cx));
            let _ = this.update(cx, |this, cx| {
                this.list = list;
                this.arrange(false, cx);
            });
        })
        .detach();
    }

    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if scope != self.scope {
            self.scope = scope;
            self.arrange(true, cx);
        }
    }

    /// Tab and ⇧Tab: the other scope.
    pub fn cycle_scope(&mut self, cx: &mut Context<Self>) {
        self.set_scope(if self.scope == Scope::All { Scope::Workspace } else { Scope::All }, cx);
    }

    fn arrange(&mut self, reset: bool, cx: &mut Context<Self>) {
        let previous = self.selected_tab().map(|t| (t.workspace.clone(), t.id.clone()));
        self.lines = arrange_tabs(&self.list, &self.query, self.scope);
        let rows = self.rows();
        let keep = (!reset)
            .then(|| {
                previous
                    .and_then(|(w, p)| rows.iter().copied().find(|&i| self.lines[i].tab().is_some_and(|t| t.workspace == w && t.id == p)))
            })
            .flatten();
        self.selected = keep.or_else(|| rows.first().copied()).unwrap_or(0);
        self.place(true);
        if reset {
            self.glide.to_top();
        }
        self.show_preview(cx);
        cx.notify();
    }

    fn rows(&self) -> Vec<usize> {
        self.lines.iter().enumerate().filter(|(_, l)| l.tab().is_some()).map(|(i, _)| i).collect()
    }

    fn selected_tab(&self) -> Option<&OpenTab> {
        self.lines.get(self.selected).and_then(TabLine::tab)
    }

    fn place(&mut self, jump: bool) {
        let mut top = 0.;
        for line in &self.lines[..self.selected.min(self.lines.len())] {
            top += line.height();
        }
        if let Some(line) = self.lines.get(self.selected) {
            self.glide.place(top, line.height(), jump);
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index == self.selected || self.lines.get(index).and_then(TabLine::tab).is_none() {
            return;
        }
        self.selected = index;
        self.place(false);
        self.show_preview(cx);
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.rows();
        if rows.is_empty() {
            return;
        }
        let at = rows.iter().position(|&i| i == self.selected).unwrap_or(0) as isize;
        self.select(rows[(at + delta).clamp(0, rows.len() as isize - 1) as usize], cx);
    }

    fn key(&mut self, key: ui::InputKey, cx: &mut Context<Self>) -> bool {
        match key {
            // The caret keeps ← and →.
            ui::InputKey::Left | ui::InputKey::Right => return false,
            ui::InputKey::Down => self.step(1, cx),
            ui::InputKey::Up => self.step(-1, cx),
            ui::InputKey::PageDown => self.step(6, cx),
            ui::InputKey::PageUp => self.step(-6, cx),
            ui::InputKey::Enter { .. } => self.activate_selected(cx),
            ui::InputKey::Escape => cx.emit(ToolEvent::Close),
        }
        true
    }

    fn activate_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.selected_tab().cloned() {
            cx.emit(ToolEvent::ActivateTab { workspace: tab.workspace, pane: tab.id });
        }
    }

    /// ⌘1–⌘9: the `n`th row (from 0).
    pub fn open_nth(&mut self, n: usize, cx: &mut Context<Self>) {
        if let Some(&line) = self.rows().get(n) {
            self.selected = line;
            self.activate_selected(cx);
        }
    }

    /// Shows the next tab's preview once its data is there (or it needs none).
    fn swap_preview(&mut self) {
        let previews = &self.previews;
        self.pane.step(
            |tab| {
                !matches!(tab.kind.as_str(), "note" | "browser")
                    || tab.path.is_none()
                    || previews.contains_key(&(tab.workspace.clone(), tab.id.clone()))
            },
            |_| false,
        );
    }

    fn show_preview(&mut self, cx: &mut Context<Self>) {
        if !super::lens::PREVIEW && !self.peek {
            return;
        }
        let next = self.selected_tab().cloned();
        self.pane.want(next.clone(), |a, b| a.workspace == b.workspace && a.id == b.id);
        self.swap_preview();
        let Some(tab) = next else { return };
        let key = (tab.workspace.clone(), tab.id.clone());
        if self.previews.contains_key(&key) {
            return;
        }
        let Some(path) = tab.path.clone() else { return };
        let (note, web) = (tab.kind == "note", tab.kind == "browser");
        if !note && !web {
            return;
        }
        let index = crate::index::IndexService::of(&self.root, cx).read(cx).index.0.clone();
        let root = self.root.clone();
        let task = cx.background_executor().spawn(async move {
            if note {
                Some(TabPreview::Note(super::lens::note_preview(&index, &root, &path, None, None)))
            } else {
                let place = crate::browsing::store().place(&path).ok().flatten();
                Some(TabPreview::Web { visits: place.as_ref().map_or(0, |p| p.visit_count), last_visit: place.and_then(|p| p.last_visit) })
            }
        });
        cx.spawn(async move |this, cx| {
            let preview = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(preview) = preview {
                    this.previews.insert(key, preview);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn rows_for_test(&self) -> Vec<(String, String)> {
        self.lines.iter().filter_map(TabLine::tab).map(|t| (t.id.clone(), t.title.clone())).collect()
    }

    /// Every row as (workspace, pane id, title), for verification runs.
    pub fn tabs_for_test(&self) -> Vec<(String, String, String)> {
        self.lines.iter().filter_map(TabLine::tab).map(|t| (t.workspace.clone(), t.id.clone(), t.title.clone())).collect()
    }

    pub fn lines_for_test(&self) -> Vec<TabLine> {
        self.lines.clone()
    }

    /// Selects the row of `pane` in `workspace`, for verification runs.
    pub fn select_for_test(&mut self, workspace: &str, pane: &str, cx: &mut Context<Self>) -> bool {
        let found = self.rows().into_iter().find(|&i| self.lines[i].tab().is_some_and(|t| t.workspace == workspace && t.id == pane));
        if let Some(index) = found {
            self.select(index, cx);
        }
        found.is_some()
    }
}

impl OpenTabsView {
    fn render_list(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.rows();
        let total: f32 = self.lines.iter().map(TabLine::height).sum();
        let mut children: Vec<AnyElement> = Vec::new();
        if self.selected_tab().is_some() {
            children.push(chrome::glide(look, &self.glide).into_any_element());
        }
        let needle = self.query.trim().to_lowercase();
        // ⌘1–⌘9 for the first nine rows, shown on each.
        let shortcut = |index: usize| rows.iter().position(|&i| i == index).filter(|p| *p < 9).map(|p| format!("⌘{}", p + 1));
        for (index, line) in self.lines.iter().enumerate() {
            let element = match line {
                TabLine::Workspace { name, mark: emoji, current, count } => div()
                    .h(px(WORKSPACE_HEIGHT))
                    .when(index > 0, |d| d.border_t_1().border_color(look.line.opacity(0.6)))
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .px(px(10.))
                    .pb(px(4.))
                    .child(
                        div()
                            .size(px(26.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(ui::radius::LG)
                            .bg(look.mini)
                            .text_size(px(14.))
                            .child(emoji.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(look.fg)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(name.clone()),
                    )
                    .when(*current, |d| d.child(ui::Badge::new("Current").tone(ui::Tone::Accent)))
                    .child(div().font_family(ui::MONO).text_size(px(11.)).text_color(look.faint).child(count.to_string()))
                    .into_any_element(),
                TabLine::Pane { pane, count } => {
                    chrome::divider_header(look, &format!("Pane {pane}"), Some(count.to_string()), PANE_HEIGHT).into_any_element()
                }
                TabLine::NotLoaded(names) => div()
                    .h(px(TAB_HEIGHT))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .text_size(px(12.))
                    .text_color(look.faint)
                    .child(ui::Icon::new("clock-3").color(look.faint))
                    .child(
                        div()
                            .min_w_0()
                            .line_clamp(2)
                            .child(format!("Not loaded yet: {}. Their tabs show once they're prepared.", names.join(", "))),
                    )
                    .into_any_element(),
                TabLine::Tab(tab) => tab_row(look, index, tab, &needle, index == self.selected, shortcut(index))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.select(index, cx);
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select(index, cx);
                        this.activate_selected(cx);
                    }))
                    .into_any_element(),
            };
            children.push(element);
        }
        if self.lines.is_empty() {
            let text = if self.query.trim().is_empty() { "No tabs are open." } else { "No open tabs match your search." };
            children.push(div().px(px(14.)).py(px(30.)).text_color(look.faint).child(text).into_any_element());
        }
        div()
            .id("tabs-list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.glide.scroll)
            .pt(px(4.))
            .pb(px(24.))
            .px(px(6.))
            .child(div().relative().w_full().min_h(px(total)).children(children))
            .into_any_element()
    }

    fn render_preview(&self, look: &Look, tab: &OpenTab, cx: &App) -> AnyElement {
        let workspace = self.list.workspaces.iter().find(|w| w.id == tab.workspace);
        let crumbs =
            vec![workspace.map(|w| format!("{} {}", w.mark, w.name).trim().to_owned()).unwrap_or_default(), format!("Pane {}", tab.pane)];
        let mut chips = vec![match tab.kind.as_str() {
            "note" => "note".to_owned(),
            "browser" => "web page".to_owned(),
            "launcher" => "new tab".to_owned(),
            other => other.replace('-', " "),
        }];
        if tab.active {
            chips.push("current".into());
        }
        if tab.hidden {
            chips.push("hidden pane".into());
        }
        if tab.unloaded {
            chips.push("not loaded".into());
        }
        let data = self.previews.get(&(tab.workspace.clone(), tab.id.clone()));
        let body: Option<AnyElement> = match (tab.kind.as_str(), data) {
            ("note", Some(TabPreview::Note(note))) => {
                if let Some(m) = note.modified {
                    chips.push(format!("edited {}", ago(m)));
                }
                chips.extend(note.tags.iter().cloned());
                let key = format!("{}/{}", tab.workspace, tab.id);
                Some(
                    div()
                        .mt(px(10.))
                        .when(!note.missing, |d| d.child(self.docs.element(&key, note, None, self.preview_width.get(), cx)))
                        .when(note.cut.1, |d| {
                            d.child(
                                div()
                                    .my(px(6.))
                                    .text_style(ui::Type::Small)
                                    .text_color(look.faint)
                                    .child("More of the note below · ↵ shows the tab"),
                            )
                        })
                        .into_any_element(),
                )
            }
            ("browser", data) => {
                if let Some(TabPreview::Web { visits, last_visit }) = data {
                    if *visits > 0 {
                        chips.push(format!("visited {visits}×"));
                    }
                    if let Some(at) = last_visit {
                        chips.push(format!("last {}", ago(*at as f64)));
                    }
                }
                tab.path.clone().map(|url| {
                    div()
                        .mt(px(14.))
                        .font_family(ui::MONO)
                        .text_size(px(12.))
                        .text_color(look.hue(hue::WEB))
                        .line_clamp(3)
                        .child(url)
                        .into_any_element()
                })
            }
            _ => None,
        };
        let path = tab.path.as_ref().filter(|_| tab.kind != "browser").map(|p| {
            let mut parts = folders(p);
            parts.push(p.rsplit('/').next().unwrap_or(p).to_owned());
            parts.join(" / ")
        });
        let action = if workspace.is_some_and(|w| !w.current) {
            "Enter switches to this workspace and shows the tab."
        } else if tab.hidden {
            "Enter shows its pane and the tab."
        } else {
            "Enter switches to the tab."
        };
        div()
            .child(chrome::crumb(look, &crumbs))
            .child(
                chrome::sheet(look)
                    .child(chrome::title(look, tab.title.clone()))
                    .child(chrome::meta_chips(look, &chips))
                    .children(path.map(|p| div().mt(px(10.)).text_size(px(12.)).text_color(look.faint).child(p)))
                    .children(body),
            )
            .child(div().mt(px(10.)).text_size(px(12.)).text_color(look.faint).child(action))
            .into_any_element()
    }
}

/// Every place `needle` (lowercase) occurs in `text`, case-insensitively.
fn find_all(text: &str, needle: &str) -> Vec<(usize, usize)> {
    let lower = text.to_lowercase();
    if lower.len() != text.len() || needle.is_empty() {
        return Vec::new();
    }
    lower.match_indices(needle).map(|(at, m)| (at, at + m.len())).collect()
}

impl OpenTabsView {
    /// The preview on or off (`LensSearch::set_peek`).
    pub fn set_peek(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.peek {
            return;
        }
        self.peek = on;
        if on {
            self.show_preview(cx);
            // Only the preview takes input while it is held.
            window.focus(&self.peek_focus, cx);
        } else {
            ui::focus_input(&self.field, window, cx);
        }
        cx.notify();
    }

    pub fn peeking(&self) -> bool {
        self.peek
    }

    fn preview_pane(&mut self, look: &Look, text_width: f32, cx: &mut Context<Self>) -> AnyElement {
        self.preview_width.set(text_width);
        let opacities = self.pane.opacities();
        let shown = self.pane.shown().cloned().map(|t| self.render_preview(look, &t, cx));
        let fading = self.pane.fading().cloned().filter(|_| opacities.1 > 0.).map(|t| self.render_preview(look, &t, cx));
        chrome::preview_layers("tabs-preview", look, &self.pane.scroll, self.pane.fading_scroll(), opacities, shown, fading)
            .into_any_element()
    }

    /// Whether the held preview is still settling (its data loading, a
    /// block scrolling to its hit): the palette draws again next frame.
    pub fn peek_busy(&self) -> bool {
        self.peek && self.pane.busy()
    }

    /// The preview while on (`LensSearch::render_peek`).
    pub fn render_peek(&mut self, width: f32, height: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.peek || self.selected_tab().is_none() {
            return None;
        }
        // The palette draws this before this view draws: take the preview
        // that is ready now.
        self.swap_preview();
        let look = Look::of(ui::colors(cx));
        let pane = self.preview_pane(&look, width - 36. - 32., cx);
        let page = height - 120.;
        let sheet = chrome::peek_sheet(&look, &self.peek_focus, width, height, pane).on_key_down(cx.listener(
            move |this, event: &KeyDownEvent, window, cx| {
                cx.stop_propagation();
                if event.keystroke.key == "escape" {
                    this.set_peek(false, window, cx);
                    return;
                }
                chrome::peek_key(&this.pane.scroll, &event.keystroke.key, page);
                cx.notify();
            },
        ));
        Some(sheet.into_any_element())
    }
}

impl Render for OpenTabsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let look = Look::of(&c);
        self.glide.tick();
        if super::lens::PREVIEW || self.peek {
            self.swap_preview();
        }
        if self.glide.moving() || ((super::lens::PREVIEW || self.peek) && self.pane.busy()) {
            window.request_animation_frame();
        }
        let current = self.list.current().map(|w| w.id.clone()).unwrap_or_default();
        let mine = self.list.tabs.iter().filter(|t| t.workspace == current).count();
        let all = self.list.tabs.len();
        let shown = self.lines.iter().filter(|l| l.tab().is_some()).count();
        let waiting = self.list.workspaces.iter().filter(|w| !w.loaded).count();
        let total = if self.scope == Scope::All { all } else { mine };
        let mut count = if self.query.trim().is_empty() { format!("{total} tabs") } else { format!("{shown} of {total} tabs") };
        if self.scope == Scope::All {
            let spaces = self.list.workspaces.iter().filter(|w| w.loaded).count();
            count.push_str(&format!(" · {spaces} workspace{}", if spaces == 1 { "" } else { "s" }));
            if waiting > 0 {
                count.push_str(&format!(" · {waiting} not loaded"));
            }
        }
        // The scope as a chip before the query: Tab switches it.
        let scope = div()
            .id("tabs-scope")
            .flex_none()
            .px(px(7.))
            .py(px(1.))
            .rounded(px(5.))
            .bg(look.mini)
            .text_style(ui::Type::Small)
            .text_color(look.dim)
            .cursor_pointer()
            .child(if self.scope == Scope::All { "All workspaces" } else { "This workspace" })
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(|this, _, window, cx| {
                this.cycle_scope(cx);
                ui::focus_input(&this.field, window, cx);
            }));
        // The preview (off with the search's, `lens::PREVIEW`).
        let preview = super::lens::PREVIEW.then(|| self.preview_pane(&look, chrome::PANEL_WIDTH * 0.55 - 36., cx));
        let toggle = chrome::tabs_toggle(&look, true, |_, window, cx| window.dispatch_action(Box::new(super::palette::SearchTabs), cx));
        let footer = chrome::footer(&look, &[("↩", "switch"), ("⇥", "scope"), ("⇧⌘K", "back to search"), ("⌥", "preview")])
            .child(div().flex_1())
            .child(div().font_family(ui::MONO).text_size(px(10.5)).child(count));
        div()
            .id("open-tabs")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .text_color(look.fg)
            .font_family(ui::FONT)
            .text_style(ui::Type::Body)
            .child(chrome::header(&look, None, &self.field, div().flex().items_center().gap(px(6.)).child(scope).child(toggle)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().relative().flex_1().min_w_0().h_full().child(self.render_list(&look, cx)))
                    .children(preview),
            )
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{OpenTab, Scope, TabLine, TabList, WorkspaceInfo, arrange_tabs, match_open_tabs};

    fn tab(id: &str, title: &str, viewed: u64, path: Option<&str>) -> OpenTab {
        OpenTab {
            id: id.into(),
            workspace: "default".into(),
            title: title.into(),
            path: path.map(str::to_owned),
            kind: "note".into(),
            pane: 1,
            hidden: false,
            active: false,
            unloaded: false,
            viewed,
            dirty: false,
            favicon: None,
        }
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
        let tabs = vec![
            tab("a", "Planning", 1, Some("Work/Planning.md")),
            tab("b", "Plan", 0, None),
            tab("c", "Other", 4, Some("Plan/Other.md")),
            tab("d", "Project launch notes", 3, None),
        ];
        assert_eq!(ids(match_open_tabs(&tabs, "plan")), ["b", "a", "c", "d"]);
        assert_eq!(match_open_tabs(&tabs, "work planning")[0].id, "a");
        assert_eq!(match_open_tabs(&tabs, "pln")[0].id, "d");
        assert!(match_open_tabs(&tabs, "absent").is_empty());
        let mut second = tabs[0].clone();
        second.pane = 2;
        assert_eq!(match_open_tabs(&[second], "pane 2")[0].id, "a");
    }

    fn space(id: &str, name: &str, current: bool, loaded: bool) -> WorkspaceInfo {
        WorkspaceInfo { id: id.into(), name: name.into(), mark: name[..1].into(), current, loaded }
    }

    fn in_space(workspace: &str, id: &str, title: &str, pane: usize, viewed: u64) -> OpenTab {
        OpenTab { workspace: workspace.into(), pane, ..tab(id, title, viewed, None) }
    }

    /// Three workspaces, the second shown; pane ids repeat across them.
    fn list() -> TabList {
        TabList {
            tabs: vec![
                in_space("a", "p1", "Alpha notes", 1, 2),
                in_space("a", "p2", "Alpha web", 2, 5),
                in_space("b", "p1", "Beta plan", 1, 1),
                in_space("b", "p3", "Beta todo", 2, 9),
                in_space("b", "p4", "Beta draft", 1, 4),
                in_space("c", "p1", "Gamma", 1, 0),
            ],
            workspaces: vec![
                space("a", "Alpha", false, true),
                space("b", "Beta", true, true),
                space("c", "Gamma", false, true),
                space("d", "Delta", false, false),
            ],
        }
    }

    fn shape(lines: &[TabLine]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                TabLine::Workspace { name, current, count, .. } => format!("# {name}{} {count}", if *current { "*" } else { "" }),
                TabLine::Pane { pane, count } => format!("## {pane} {count}"),
                TabLine::Tab(t) => format!("{}/{}", t.workspace, t.id),
                TabLine::NotLoaded(names) => format!("waiting {}", names.join(",")),
            })
            .collect()
    }

    #[test]
    fn all_workspaces_groups_by_workspace_current_first_then_pane() {
        let lines = arrange_tabs(&list(), "", Scope::All);
        assert_eq!(
            shape(&lines),
            [
                "# Beta* 3",
                "## 1 2",
                "b/p4",
                "b/p1",
                "## 2 1",
                "b/p3", // the shown workspace first; panes in order, recency within
                "# Alpha 2",
                "## 1 1",
                "a/p1",
                "## 2 1",
                "a/p2", //
                "# Gamma 1",
                "## 1 1",
                "c/p1", //
                "waiting D Delta",
            ]
        );
    }

    #[test]
    fn a_query_keeps_matching_order_within_groups_and_drops_empty_workspaces() {
        let lines = arrange_tabs(&list(), "beta", Scope::All);
        assert_eq!(shape(&lines), ["# Beta* 3", "## 1 2", "b/p4", "b/p1", "## 2 1", "b/p3", "waiting D Delta"]);
        let lines = arrange_tabs(&list(), "alpha web", Scope::All);
        assert_eq!(shape(&lines), ["# Alpha 1", "## 2 1", "a/p2", "waiting D Delta"]);
    }

    #[test]
    fn this_workspace_groups_its_tabs_by_pane() {
        let lines = arrange_tabs(&list(), "", Scope::Workspace);
        assert_eq!(shape(&lines), ["## 1 2", "b/p4", "b/p1", "## 2 1", "b/p3"]);
        // Matches in one pane alone need no heading.
        let one = arrange_tabs(&list(), "todo", Scope::Workspace);
        assert_eq!(shape(&one), ["b/p3"]);
        // The same pane id in another workspace is a different tab.
        assert!(lines.iter().filter_map(TabLine::tab).all(|t| t.workspace == "b"));
    }

    #[test]
    fn the_pane_it_was_opened_from_comes_first() {
        let mut list = list();
        list.tabs.iter_mut().find(|t| t.workspace == "b" && t.id == "p3").unwrap().active = true;
        let lines = arrange_tabs(&list, "", Scope::Workspace);
        assert_eq!(shape(&lines), ["## 2 1", "b/p3", "## 1 2", "b/p4", "b/p1"]);
        let lines = arrange_tabs(&list, "", Scope::All);
        assert_eq!(&shape(&lines)[..6], ["# Beta* 3", "## 2 1", "b/p3", "## 1 2", "b/p4", "b/p1"]);
        // Still first when the current tab itself doesn't match.
        list.tabs.push(in_space("b", "p5", "Beta drawing", 2, 3));
        let lines = arrange_tabs(&list, "beta dr", Scope::Workspace);
        assert_eq!(shape(&lines), ["## 2 1", "b/p5", "## 1 1", "b/p4"]);
    }

    #[test]
    fn scopes_round_trip() {
        assert_eq!(Scope::from_id(Scope::All.id()), Scope::All);
        assert_eq!(Scope::from_id("workspace"), Scope::Workspace);
        assert_eq!(Scope::from_id(""), Scope::Workspace);
    }
}
