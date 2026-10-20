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

use super::PaneWorkspace;
use crate::browsing::settings::{SearchEngine, search_engine};
use crate::icons;
use crate::tools::Pal;
use browser_data::suggest::Suggestion;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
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
    Typed { url: String, search: bool },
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

pub struct AddressBar {
    workspace: WeakEntity<PaneWorkspace>,
    /// The group the new tab joins.
    group: Option<String>,
    input: Entity<InputState>,
    rows: Vec<Row>,
    selected: Option<usize>,
    /// The latest query; answers to older ones are dropped.
    serial: u64,
    _subscriptions: Vec<Subscription>,
}

/// Opens the bar for a new tab in `group`.
pub fn open(workspace: WeakEntity<PaneWorkspace>, group: Option<String>, window: &mut Window, cx: &mut App) {
    let bar = cx.new(|cx| AddressBar::new(workspace, group, window, cx));
    CURRENT.with(|current| *current.borrow_mut() = Some(bar.downgrade()));
    let pal = Pal::new(cx);
    let view = bar.clone();
    window.open_dialog(cx, move |surface, _, _| {
        surface.w(px(640.)).margin_top(px(120.)).p(px(6.)).bg(pal.pane).border_1().border_color(pal.border).rounded(px(12.)).text_color(pal.text).close_button(false).child(view.clone())
    });
    let input = bar.read(cx).input.clone();
    input.update(cx, |state, cx| state.focus(window, cx));
    bar.update(cx, |bar, cx| bar.query(String::new(), cx));
}

impl AddressBar {
    fn new(workspace: WeakEntity<PaneWorkspace>, group: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search or enter address"));
        let subscriptions = vec![cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                this.query(text, cx);
            }
            InputEvent::PressEnter { .. } => {
                if let Some(index) = this.selected {
                    this.open_row(index, window, cx);
                }
            }
            _ => {}
        })];
        Self { workspace, group, input, rows: Vec::new(), selected: None, serial: 0, _subscriptions: subscriptions }
    }

    /// Lists what's typed and the pages matching it.
    fn query(&mut self, text: String, cx: &mut Context<Self>) {
        self.serial += 1;
        let serial = self.serial;
        let store = crate::browsing::store();
        let typed = text.trim().to_owned();
        let found = cx.background_executor().spawn(async move { store.suggest(&typed, LIMIT).unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let pages = found.await;
            let _ = this.update(cx, |this, cx| {
                if this.serial == serial {
                    this.show(&text, pages);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn show(&mut self, text: &str, mut pages: Vec<Suggestion>) {
        let text = text.trim();
        self.rows.clear();
        self.selected = None;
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
        cx.notify();
    }

    fn open_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.rows.get(index).map(|row| row.url().to_owned()) else { return };
        window.close_dialog(cx);
        let group = self.group.clone();
        let _ = self.workspace.update(cx, |ws, cx| ws.open_typed_tab(&url, group.as_deref(), window, cx));
    }

    fn render_row(&self, index: usize, row: &Row, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected == Some(index);
        let (icon, title, detail): (AnyElement, String, String) = match row {
            Row::Typed { search: true, .. } => {
                let engine = match search_engine() {
                    SearchEngine::Google => "Google",
                    SearchEngine::DuckDuckGo => "DuckDuckGo",
                };
                let text = self.input.read(cx).value().trim().to_owned();
                (icons::icon("search", icons::NAV, pal.muted).into_any_element(), text, format!("Search {engine}"))
            }
            Row::Typed { url, search: false } => (icons::icon("globe", icons::NAV, pal.muted).into_any_element(), browser_data::url::strip_prefix(url).to_owned(), "Open".into()),
            Row::Page(page) => {
                let icon = match (page.bookmarked, page.icon.and_then(crate::browsing::icon_image)) {
                    (true, _) => icons::icon("bookmark", icons::NAV, pal.accent).into_any_element(),
                    (false, Some(image)) => img(image).size(px(icons::NAV)).flex_none().into_any_element(),
                    (false, None) => icons::icon("globe", icons::NAV, pal.muted).into_any_element(),
                };
                let title = if page.title.is_empty() { page.url.clone() } else { page.title.clone() };
                (icon, title, browser_data::url::strip_prefix(&page.url).to_owned())
            }
        };
        div()
            .id(("address-bar-row", index))
            .h(px(ROW_HEIGHT))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(7.))
            .cursor_pointer()
            .when(selected, |d| d.bg(pal.hover).text_color(pal.hover_text))
            .hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
            .child(icon)
            .child(div().flex_shrink(1.).min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
            .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(12.)).text_color(pal.muted).child(detail))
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
        if let Some(index) = self.selected {
            self.open_row(index, window, cx);
        }
    }
}

/// The open bar, for checks.
pub fn current() -> Option<Entity<AddressBar>> {
    CURRENT.with(|current| current.borrow().as_ref().and_then(WeakEntity::upgrade))
}

impl Render for AddressBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let rows: Vec<AnyElement> = self.rows.clone().iter().enumerate().map(|(index, row)| self.render_row(index, row, &pal, cx)).collect();
        div()
            .flex()
            .flex_col()
            .font_family(crate::tools::UI_FONT)
            .text_size(px(13.5))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.move_selection(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.move_selection(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|_, _: &Escape, window, cx| {
                window.close_dialog(cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(44.))
                    .px(px(12.))
                    .child(icons::icon("search", icons::DEFAULT, pal.muted))
                    .child(Input::new(&self.input).appearance(false).text_size(px(17.)).flex_1()),
            )
            .when(!rows.is_empty(), |d| d.child(div().h(px(1.)).mx(px(6.)).mb(px(4.)).bg(pal.border)).children(rows))
    }
}
