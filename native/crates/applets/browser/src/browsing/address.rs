//! The browser toolbar's address-bar suggestions: pages from history and
//! bookmarks matching what's typed (`Store::suggest`), in a list under the
//! address field on the menu surface, over the page.
//!
//! - Queries run on the background executor as the text changes, one at a
//!   time (`Lookup`): text typed while one runs waits, and only the latest
//!   runs next; an answer for older text is dropped. Each answer brings
//!   its rows' favicons, so drawing them never reads the store. Typing
//!   never waits on the store: until October 21, 2026 every keystroke
//!   queued a query on the store's one connection and the list read the
//!   search engine and favicons through it on the main thread, which
//!   waited behind the queue (Macklin: "MAJOR lag when typing a lot, like
//!   complete stoppage -- there should be 0 blocking of main thread").
//! - ↓ and ↑ choose a row (the field shows its address), Enter opens it,
//!   Escape closes the list and puts back what was typed, a click opens a
//!   row. Every open from the address bar is a typed visit, as in Firefox.
//! - Bookmarked rows show the bookmark icon; others their favicon, else a
//!   globe.

use crate::browser_pane::BrowserPane;
use browser_data::suggest::Suggestion;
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
    lookup: Lookup,
    /// The address field's bounds in the window, for placing the list.
    pub field_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The field's text was set by the arrows, not typed.
    setting: bool,
}

impl AddressSuggestions {
    pub fn close(&mut self) {
        self.open = false;
        self.selected = None;
        self.lookup.cancel();
    }

    /// The address of the chosen row.
    pub fn chosen(&self) -> Option<&str> {
        self.open.then_some(())?;
        self.selected.and_then(|i| self.items.get(i)).map(|s| s.url.as_str())
    }
}

/// A query for `Lookup`: its number and the text.
pub type Query = (u64, String);

/// Address-bar queries, one at a time: text asked for while one runs
/// waits (replacing any text waiting before it) and runs when it finishes.
#[derive(Default)]
pub struct Lookup {
    serial: u64,
    running: bool,
    waiting: Option<Query>,
}

impl Lookup {
    /// Asks for `text`'s suggestions: the query to start now, unless one
    /// is running.
    pub fn ask(&mut self, text: String) -> Option<Query> {
        self.serial += 1;
        let query = (self.serial, text);
        if self.running {
            self.waiting = Some(query);
            None
        } else {
            self.running = true;
            Some(query)
        }
    }

    /// Drops the answer coming and any text waiting.
    pub fn cancel(&mut self) {
        self.serial += 1;
        self.waiting = None;
    }

    /// Query `serial` answered: whether its answer is for the latest text,
    /// and the query to start next.
    pub fn finished(&mut self, serial: u64) -> (bool, Option<Query>) {
        let next = self.waiting.take();
        self.running = next.is_some();
        (serial == self.serial, next)
    }
}

/// An answer to a `Query`.
pub struct Found {
    pub serial: u64,
    pub text: String,
    pub items: Vec<Suggestion>,
}

/// Looks up `query`'s suggestions on the background executor; their
/// favicons are loaded there too and cached (`super::icon_image`) before
/// the answer arrives.
pub fn find(query: Query, limit: usize, cx: &App) -> Task<Found> {
    let store = super::store();
    let (serial, text) = query;
    let found = cx.background_executor().spawn(async move {
        let items = store.suggest(text.trim(), limit).unwrap_or_default();
        let mut icons: Vec<(i64, Option<Vec<u8>>)> = Vec::new();
        for id in items.iter().filter(|item| !item.bookmarked).filter_map(|item| item.icon) {
            if !icons.iter().any(|(seen, _)| *seen == id) {
                icons.push((id, store.icon(id).ok().flatten()));
            }
        }
        (Found { serial, text, items }, icons)
    });
    cx.spawn(async move |_| {
        let (found, icons) = found.await;
        super::cache_icons(icons);
        found
    })
}

impl BrowserPane {
    /// The address field's text changed: ask for suggestions, unless the
    /// arrows put it there.
    pub fn address_changed(&mut self, text: String, focused: bool, cx: &mut Context<Self>) {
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
        if let Some(query) = self.suggestions.lookup.ask(text) {
            self.find_suggestions(query, cx);
        }
    }

    fn find_suggestions(&mut self, query: Query, cx: &mut Context<Self>) {
        let found = find(query, LIMIT, cx);
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                let (current, next) = this.suggestions.lookup.finished(found.serial);
                if current {
                    this.suggestions.open = !found.items.is_empty();
                    this.suggestions.selected = None;
                    this.suggestions.items = found.items;
                    cx.notify();
                }
                if let Some(next) = next {
                    this.find_suggestions(next, cx);
                }
            });
        })
        .detach();
    }

    /// ↓ (1) and ↑ (-1): moves the chosen row, showing its address in the
    /// field. Returns whether the list took the key.
    pub fn move_suggestion(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) -> bool {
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

    /// Escape in the address bar with no suggestions open: puts the page's
    /// address back if it was edited (as Chrome does), else returns to the
    /// page, so Escape always gets out of the field (Macklin, November 3,
    /// 2026: stuck in it, in passthrough).
    pub fn leave_address_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.page.lock().unwrap().url.clone();
        if self.address.read(cx).value().as_ref() != url {
            self.suggestions.setting = true;
            self.address.update(cx, |input, cx| input.set_value(url, window, cx));
            cx.notify();
            return;
        }
        window.focus(&self.page_focus.clone(), cx);
        cx.notify();
    }

    /// Escape: closes the list and puts back what was typed. Returns
    /// whether the list took the key.
    pub fn dismiss_suggestions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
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
    pub fn open_suggestion(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.suggestions.close();
        self.suggestions.setting = true;
        self.address.update(cx, |input, cx| input.set_value(url.clone(), window, cx));
        self.navigate_as(&url, browser_data::Transition::Typed);
        window.focus(&self.page_focus.clone(), cx);
        cx.notify();
    }

    /// The list under the address field, over the page, while open.
    pub fn render_suggestions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = self.suggestions.field_bounds.get()?;
        if !self.suggestions.open || self.suggestions.items.is_empty() {
            return None;
        }
        let accent = ::ui::colors(cx).accent;
        let rows: Vec<AnyElement> = self
            .suggestions
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let selected = self.suggestions.selected == Some(index);
                let url = item.url.clone();
                let icon: AnyElement = match (item.bookmarked, item.icon.and_then(super::icon_image)) {
                    (true, _) => ::ui::Icon::new("bookmark").size(::ui::IconSize::Sm).color(accent).into_any_element(),
                    (false, Some(image)) => img(image).size(::ui::IconSize::Sm.px()).flex_none().into_any_element(),
                    (false, None) => ::ui::Icon::new("globe").size(::ui::IconSize::Sm).into_any_element(),
                };
                let title = if item.title.is_empty() { item.url.clone() } else { item.title.clone() };
                div()
                    .id(("address-suggestion", index))
                    .child(
                        ::ui::MenuRow::new(("address-suggestion-row", index), title)
                            .prefix(icon)
                            .detail(browser_data::url::strip_prefix(&item.url).to_owned())
                            .active(selected)
                            .h(px(ROW_HEIGHT)),
                    )
                    // Chosen on press, before the field could lose focus.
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
        let list = div().id("address-suggestions").child(::ui::Panel::popover().w(bounds.size.width.max(px(320.))).children(rows));
        Some(
            deferred(anchored().position(point(bounds.left(), bounds.bottom() + px(4.))).snap_to_window_with_margin(px(8.)).child(list))
                .with_priority(1)
                .into_any_element(),
        )
    }

    /// The suggestions shown, for verification runs.
    pub fn suggestions_for_test(&self) -> (bool, Vec<String>) {
        (self.suggestions.open, self.suggestions.items.iter().map(|s| s.url.clone()).collect())
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::Lookup;

    #[test]
    fn one_query_at_a_time_and_only_the_latest_waits() {
        let mut lookup = Lookup::default();
        let first = lookup.ask("g".into()).unwrap();
        assert_eq!(lookup.ask("gi".into()), None);
        assert_eq!(lookup.ask("git".into()), None);
        // The first answer is stale; "git" runs next, "gi" never.
        let (current, next) = lookup.finished(first.0);
        assert!(!current);
        let next = next.unwrap();
        assert_eq!(next.1, "git");
        assert_eq!(lookup.finished(next.0), (true, None));
        // Idle again: the next text runs at once.
        let again = lookup.ask("gith".into()).unwrap();
        // Closing drops its answer.
        lookup.cancel();
        assert_eq!(lookup.finished(again.0), (false, None));
        assert!(lookup.ask("x".into()).is_some());
    }
}
