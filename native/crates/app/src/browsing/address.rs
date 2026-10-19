//! The browser toolbar's address-bar suggestions: pages from history and
//! bookmarks matching what's typed (`Store::suggest`), in a list under the
//! address field on the menu surface, over the page.
//!
//! - Queries run on the background executor as the text changes; an
//!   answer for older text is dropped.
//! - ↓ and ↑ choose a row (the field shows its address), Enter opens it,
//!   Escape closes the list and puts back what was typed, a click opens a
//!   row. Every open from the address bar is a typed visit, as in Firefox.
//! - Bookmarked rows show the bookmark icon; others their favicon, else a
//!   globe.

use super::ui::Pal;
use crate::browser_pane::BrowserPane;
use crate::icons;
use browser_data::suggest::Suggestion;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

/// Rows shown at most.
const LIMIT: usize = 8;
const ROW_HEIGHT: f32 = 30.;

pub fn init(_: &mut App) {}

#[derive(Default)]
pub struct AddressSuggestions {
    pub items: Vec<Suggestion>,
    /// The row chosen with the arrows.
    pub selected: Option<usize>,
    pub open: bool,
    /// What the user typed (shown again on Escape, and the query).
    pub typed: String,
    serial: u64,
    /// The address field's bounds in the window, for placing the list.
    pub field_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The field's text was set by the arrows, not typed.
    setting: bool,
}

impl AddressSuggestions {
    pub fn close(&mut self) {
        self.open = false;
        self.selected = None;
    }

    /// The address of the chosen row.
    pub fn chosen(&self) -> Option<&str> {
        self.open.then_some(())?;
        self.selected.and_then(|i| self.items.get(i)).map(|s| s.url.as_str())
    }
}

impl BrowserPane {
    /// The address field's text changed: ask for suggestions, unless the
    /// arrows put it there.
    pub(crate) fn address_changed(&mut self, text: String, focused: bool, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.suggestions.setting) {
            return;
        }
        if !focused || text.trim().is_empty() {
            self.suggestions.close();
            self.suggestions.items.clear();
            cx.notify();
            return;
        }
        self.suggestions.typed = text.clone();
        self.suggestions.serial += 1;
        let serial = self.suggestions.serial;
        let store = super::store();
        let found = cx.background_executor().spawn(async move { store.suggest(&text, LIMIT).unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let items = found.await;
            let _ = this.update(cx, |this, cx| {
                if this.suggestions.serial != serial {
                    return;
                }
                this.suggestions.open = !items.is_empty();
                this.suggestions.selected = None;
                this.suggestions.items = items;
                cx.notify();
            });
        })
        .detach();
    }

    /// ↓ (1) and ↑ (-1): moves the chosen row, showing its address in the
    /// field. Returns whether the list took the key.
    pub(crate) fn move_suggestion(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.suggestions.open || self.suggestions.items.is_empty() {
            return false;
        }
        let count = self.suggestions.items.len() as i32;
        let next = match self.suggestions.selected {
            None if delta > 0 => Some(0),
            None => Some(count - 1),
            Some(i) => {
                let n = i as i32 + delta;
                (0..count).contains(&n).then_some(n)
            }
        };
        self.suggestions.selected = next.map(|n| n as usize);
        let text = match self.suggestions.selected {
            Some(i) => self.suggestions.items[i].url.clone(),
            None => self.suggestions.typed.clone(),
        };
        self.suggestions.setting = true;
        self.address.update(cx, |input, cx| input.set_value(text, window, cx));
        cx.notify();
        true
    }

    /// Escape: closes the list and puts back what was typed. Returns
    /// whether the list took the key.
    pub(crate) fn dismiss_suggestions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.suggestions.open {
            return false;
        }
        let typed = self.suggestions.typed.clone();
        self.suggestions.close();
        if self.address.read(cx).value().as_ref() != typed {
            self.suggestions.setting = true;
            self.address.update(cx, |input, cx| input.set_value(typed, window, cx));
        }
        cx.notify();
        true
    }

    /// Opens a suggestion (typed, as Firefox counts address-bar choices).
    pub(crate) fn open_suggestion(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.suggestions.close();
        self.suggestions.setting = true;
        self.address.update(cx, |input, cx| input.set_value(url.clone(), window, cx));
        self.navigate_as(&url, browser_data::Transition::Typed);
        window.focus(&self.page_focus.clone(), cx);
        cx.notify();
    }

    /// The list under the address field, over the page, while open.
    pub(crate) fn render_suggestions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = self.suggestions.field_bounds.get()?;
        if !self.suggestions.open || self.suggestions.items.is_empty() {
            return None;
        }
        let pal = Pal::new(cx);
        let rows: Vec<AnyElement> = self
            .suggestions
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let selected = self.suggestions.selected == Some(index);
                let url = item.url.clone();
                let icon: AnyElement = match (item.bookmarked, item.icon.and_then(super::icon_image)) {
                    (true, _) => icons::icon("bookmark", icons::NAV, pal.accent).into_any_element(),
                    (false, Some(image)) => img(image).size(px(icons::NAV)).flex_none().into_any_element(),
                    (false, None) => icons::icon("globe", icons::NAV, pal.muted).into_any_element(),
                };
                let title = if item.title.is_empty() { item.url.clone() } else { item.title.clone() };
                div()
                    .id(("address-suggestion", index))
                    .h(px(ROW_HEIGHT))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(pal.hover).text_color(pal.hover_text))
                    .hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
                    .child(icon)
                    .child(div().flex_shrink(1.).min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                    .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_size(px(11.)).text_color(pal.muted).child(browser_data::url::strip_prefix(&item.url).to_owned()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_suggestion(url.clone(), window, cx);
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        let list = div()
            .id("address-suggestions")
            .w(bounds.size.width.max(px(320.)))
            .p(px(4.))
            .flex()
            .flex_col()
            .bg(pal.pane)
            .border_1()
            .border_color(pal.border)
            .rounded(px(8.))
            .shadow_lg()
            .font_family(crate::tools::UI_FONT)
            .text_size(px(12.5))
            .text_color(pal.text)
            .children(rows);
        Some(deferred(anchored().position(point(bounds.left(), bounds.bottom() + px(4.))).snap_to_window_with_margin(px(8.)).child(list)).with_priority(1).into_any_element())
    }

    /// The suggestions shown, for verification runs.
    pub fn suggestions_for_test(&self) -> (bool, Vec<String>) {
        (self.suggestions.open, self.suggestions.items.iter().map(|s| s.url.clone()).collect())
    }
}
