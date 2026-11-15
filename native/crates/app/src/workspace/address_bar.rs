//! The new-tab address bar: with New tabs open set to Address bar (Settings
//! → Web pages, or the +'s right-click menu), the + and ⌘T open a bar in
//! the middle of the window to type an address or a search into, as Dia's
//! and Arc's ⌘T do, instead of a tab. Macklin, October 20, 2026: "i want it
//! to open not the home page, but the url bar, similar to how helium has
//! that bar you can type url into, or Dia".
//!
//! - Rows: what's typed (Open the address, or Search with the chosen
//!   engine), then pages from history and bookmarks (`Store::suggest`, as
//!   the toolbar's address bar has them). When the best page's address
//!   starts with what's typed (`git` → github.com) it comes first and is
//!   chosen, as Firefox's autofill puts it; otherwise what's typed is.
//!   With nothing typed, the most visited pages are listed.
//! - ↓ ↑ choose a row, Enter or a click opens it in a new tab in the group
//!   the + belongs to (a typed visit); Escape or a click outside closes the
//!   bar and opens nothing.
//! - It is a dialog (`open_dialog`), so it draws over pages.
//! - Typing never waits on the store: queries run one at a time off the
//!   main thread with their favicons (`browsing::address::Lookup`, `find`).
//! - Applets → Web page opens it too ([`open_in_place`]; Macklin, October
//!   21, 2026: "the web browser applet should open the address bar instead
//!   of just going to default page"): the page chosen takes the launcher's
//!   tab, as the other applets do, and Escape leaves the launcher.

use super::PaneWorkspace;
use crate::browsing::address::{Lookup, Query};
use crate::browsing::settings::{SearchEngine, search_engine};
use browser_data::suggest::Suggestion;
use gpui_kit::component::input::{Escape, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::cell::RefCell;

/// Pages listed at most.
const LIMIT: usize = 8;
const ROW_HEIGHT: f32 = 36.;

thread_local! {
    /// The open bar, for checks.
    static CURRENT: RefCell<Option<WeakEntity<AddressBar>>> = const { RefCell::new(None) };
}

#[derive(Clone, Debug)]
enum Row {
    /// What's typed: its address, and whether it's a search.
    Typed {
        url: String,
        search: bool,
    },
    Page(Suggestion),
}

impl Row {
    fn url(&self) -> &str {
        match self {
            Row::Typed { url, .. } => url,
            Row::Page(page) => &page.url,
        }
    }
}

/// Where the chosen page opens.
#[derive(Clone, Debug)]
enum Target {
    /// A new tab in this group (or the active one).
    NewTab(Option<String>),
    /// In place of this pane (a launcher).
    Replace(String),
}

pub struct AddressBar {
    workspace: WeakEntity<PaneWorkspace>,
    target: Target,
    input: Entity<InputState>,
    rows: Vec<Row>,
    selected: Option<usize>,
    /// The text `rows` were found for. Answers arrive after typing, so the
    /// field can be ahead of them.
    rows_text: String,
    /// The chosen row was picked with the arrows.
    arrowed: bool,
    /// Queries, one at a time; answers for older text are dropped.
    lookup: Lookup,
    _subscriptions: Vec<Subscription>,
}

/// Opens the bar for a new tab in `group`.
pub fn open(workspace: WeakEntity<PaneWorkspace>, group: Option<String>, window: &mut Window, cx: &mut App) {
    show(workspace, Target::NewTab(group), window, cx);
}

/// Opens the bar for a page in place of `pane` (Applets → Web page).
pub fn open_in_place(workspace: WeakEntity<PaneWorkspace>, pane: String, window: &mut Window, cx: &mut App) {
    show(workspace, Target::Replace(pane), window, cx);
}

fn show(workspace: WeakEntity<PaneWorkspace>, target: Target, window: &mut Window, cx: &mut App) {
    // Never two stacked: one already open takes focus again.
    if let Some(bar) = CURRENT.with(|current| current.borrow().as_ref().and_then(WeakEntity::upgrade)) {
        let input = bar.read(cx).input.clone();
        input.update(cx, |state, cx| state.focus(window, cx));
        return;
    }
    let bar = cx.new(|cx| AddressBar::new(workspace, target, window, cx));
    CURRENT.with(|current| *current.borrow_mut() = Some(bar.downgrade()));
    let view = bar.clone();
    ui::open_dialog(window, cx, move |_, _| {
        ui::Dialog::new("address-bar").bare(px(6.)).width(px(640.)).top(px(120.)).keyboard(false).child(view.clone())
    });
    let input = bar.read(cx).input.clone();
    input.update(cx, |state, cx| state.focus(window, cx));
    bar.update(cx, |bar, cx| bar.query(String::new(), cx));
}

impl AddressBar {
    fn new(workspace: WeakEntity<PaneWorkspace>, target: Target, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search or enter address"));
        let subscriptions = vec![cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                this.query(text, cx);
            }
            InputEvent::PressEnter { .. } => this.enter(window, cx),
            _ => {}
        })];
        Self {
            workspace,
            target,
            input,
            rows: Vec::new(),
            rows_text: String::new(),
            arrowed: false,
            selected: None,
            lookup: Lookup::default(),
            _subscriptions: subscriptions,
        }
    }

    /// Lists what's typed and the pages matching it.
    fn query(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(query) = self.lookup.ask(text) {
            self.find(query, cx);
        }
    }

    fn find(&mut self, query: Query, cx: &mut Context<Self>) {
        let found = crate::browsing::address::find(query, LIMIT, cx);
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                let (current, next) = this.lookup.finished(found.serial);
                if current {
                    this.show(&found.text, found.items);
                    cx.notify();
                }
                if let Some(next) = next {
                    this.find(next, cx);
                }
            });
        })
        .detach();
    }

    fn show(&mut self, text: &str, mut pages: Vec<Suggestion>) {
        let text = text.trim();
        self.rows.clear();
        self.selected = None;
        self.rows_text = text.to_owned();
        self.arrowed = false;
        if text.is_empty() {
            self.rows = pages.into_iter().map(Row::Page).collect();
            return;
        }
        let url = crate::browser_pane::normalize_url(text);
        let search = url == crate::browsing::settings::search_url(text);
        let typed = Row::Typed { url, search };
        // Autofill: the best page whose address starts with what's typed.
        if pages.first().is_some_and(|page| page.address_match) {
            self.rows.push(Row::Page(pages.remove(0)));
        }
        self.rows.push(typed);
        self.rows.extend(pages.into_iter().map(Row::Page));
        self.selected = Some(0);
    }

    fn move_selection(&mut self, delta: i32, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let count = self.rows.len() as i32;
        let next = match self.selected {
            None if delta > 0 => 0,
            None => count - 1,
            Some(i) => (i as i32 + delta).rem_euclid(count),
        };
        self.selected = Some(next as usize);
        self.arrowed = true;
        cx.notify();
    }

    /// Enter: opens what's in the field, or the chosen row while the rows
    /// are for that text (or the row was picked with the arrows). Enter
    /// once opened the chosen row even when the rows were for older text,
    /// so typing fast and pressing Enter before the last answer arrived
    /// searched a cut-off query (Macklin, November 9, 2026: "the actual
    /// search of what i typed is cut off before the full thing").
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        let current = self.rows_text == text || self.arrowed;
        match self.selected {
            Some(index) if current => self.open_row(index, window, cx),
            _ if !text.is_empty() => self.open_url(crate::browser_pane::normalize_url(&text), window, cx),
            _ => {}
        }
    }

    fn open_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let url = match self.rows.get(index) {
            // What's typed is read from the field, never an older answer's text.
            Some(Row::Typed { .. }) => crate::browser_pane::normalize_url(self.input.read(cx).value().trim()),
            Some(row) => row.url().to_owned(),
            None => return,
        };
        self.open_url(url, window, cx);
    }

    fn open_url(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        ui::close_dialog(window, cx);
        let target = self.target.clone();
        let _ = self.workspace.update(cx, |ws, cx| match target {
            Target::NewTab(group) => ws.open_typed_tab(&url, group.as_deref(), window, cx),
            Target::Replace(pane) => ws.open_typed_in_place(&url, &pane, window, cx),
        });
    }

    fn render_row(&self, index: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let c = ui::colors(cx);
        let selected = self.selected == Some(index);
        let (icon, title, detail): (AnyElement, String, String) = match row {
            Row::Typed { search: true, .. } => {
                let engine = match search_engine() {
                    SearchEngine::Google => "Google",
                    SearchEngine::DuckDuckGo => "DuckDuckGo",
                };
                let text = self.input.read(cx).value().trim().to_owned();
                (ui::Icon::new("search").size(ui::IconSize::Sm).into_any_element(), text, format!("Search {engine}"))
            }
            Row::Typed { url, search: false } => (
                ui::Icon::new("globe").size(ui::IconSize::Sm).into_any_element(),
                browser_data::url::strip_prefix(url).to_owned(),
                "Open".into(),
            ),
            Row::Page(page) => {
                let icon = match (page.bookmarked, page.icon.and_then(crate::browsing::icon_image)) {
                    (true, _) => ui::Icon::new("bookmark").size(ui::IconSize::Sm).color(c.accent).into_any_element(),
                    (false, Some(image)) => img(image).size(ui::IconSize::Sm.px()).flex_none().into_any_element(),
                    (false, None) => ui::Icon::new("globe").size(ui::IconSize::Sm).into_any_element(),
                };
                let title = if page.title.is_empty() { page.url.clone() } else { page.title.clone() };
                (icon, title, browser_data::url::strip_prefix(&page.url).to_owned())
            }
        };
        ui::MenuRow::new(("address-bar-row", index), title)
            .prefix(icon)
            .detail(detail)
            .active(selected)
            .h(px(ROW_HEIGHT))
            .px(px(12.))
            .gap(px(10.))
            .on_click(cx.listener(move |this, _, window, cx| this.open_row(index, window, cx)))
            .into_any_element()
    }

    /// Types `text` as if typed, for checks.
    pub fn type_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
        self.query(text.to_owned(), cx);
    }

    /// Whether the field has focus, for checks.
    pub fn focused_for_test(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    /// The rows' addresses and the chosen row, for checks.
    pub fn rows_for_test(&self) -> (Vec<String>, Option<usize>) {
        (self.rows.iter().map(|row| row.url().to_owned()).collect(), self.selected)
    }

    /// Enter, for checks.
    pub fn enter_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter(window, cx);
    }
}

/// The open bar, for checks.
pub fn current() -> Option<Entity<AddressBar>> {
    CURRENT.with(|current| current.borrow().as_ref().and_then(WeakEntity::upgrade))
}

impl Render for AddressBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = ui::colors(cx).border;
        let rows: Vec<AnyElement> = self.rows.clone().iter().enumerate().map(|(index, row)| self.render_row(index, row, cx)).collect();
        div()
            .flex()
            .flex_col()
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.move_selection(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.move_selection(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|_, _: &Escape, window, cx| {
                ui::close_dialog(window, cx);
                cx.stop_propagation();
            }))
            .child(
                ui::TextField::new(&self.input).bare().leading_icon("search").input_text_size(px(17.)).h(px(44.)).px(px(12.)).gap(px(10.)),
            )
            .when(!rows.is_empty(), |d| d.child(div().h(px(1.)).mx(px(6.)).mb(px(4.)).bg(border)).children(rows))
    }
}
