//! The launcher as the new-tab popup, after macOS's Applications panel
//! with rofi's keys (Macklin, October 21, 2026: "more-so like the mac
//! launcher, with rofi ideas", after "copy rofi equiv for styling").
//!
//! - **Look:** a large search line with the grid's icon and an "Applets"
//!   placeholder, the categories as chips, a rule, then the most recently
//!   used applets in one row above a second rule (with nothing typed, in
//!   All applets), then every applet in the category by name. Icons are the
//!   launcher's tinted tiles; the chosen one sits on a soft wash.
//! - **Keys (rofi's):** typing always goes to the search field; the arrows
//!   move the chosen tile through the rows (a row of recents included),
//!   Return opens it, Tab and Shift-Tab change the category (rofi's mode
//!   switch), Escape clears what's typed and then closes the popup. A
//!   search chooses its best match first.

use super::applets::{self, Applet, Category};
use super::{LauncherEvent, LauncherPane, Look, applet_icon, recent};
use gpui_kit::component::input::{
    Enter as InputEnter, Escape as InputEscape, IndentInline, MoveDown, MoveLeft, MoveRight, MoveUp, OutdentInline,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::ops::Range;
use ui::StyledExt as _;

const PAD: f32 = 22.;
const MIN_COLUMN: f32 = 104.;
const MAX_COLUMNS: usize = 7;
/// The panel's corner radius (`workspace::launcher_popup` rounds the
/// dialog's shadow to it).
pub const POPUP_CORNER: f32 = 20.;

/// What the popup shows: its items in order, the first `recents` of them
/// the recents row.
pub(super) struct Shown {
    pub items: Vec<&'static Applet>,
    pub recents: usize,
}

impl LauncherPane {
    fn popup_columns(&self) -> usize {
        (((self.width - 2. * PAD) / MIN_COLUMN).floor() as usize).clamp(3, MAX_COLUMNS)
    }

    pub(super) fn popup_items(&self, cx: &App) -> Shown {
        let query = self.query_text(cx);
        if !query.trim().is_empty() {
            return Shown { items: applets::find(&query, self.category, recent::ids(cx)), recents: 0 };
        }
        let mut items: Vec<&'static Applet> = applets::find("", self.category, &[]);
        items.sort_by_key(|applet| applet.name.to_lowercase());
        let recents: Vec<&'static Applet> = if self.category == Category::All {
            recent::ids(cx)
                .iter()
                .filter_map(|id| applets::APPLETS.iter().find(|applet| applet.id == id))
                .take(self.popup_columns())
                .collect()
        } else {
            Vec::new()
        };
        let count = recents.len();
        Shown { items: recents.into_iter().chain(items).collect(), recents: count }
    }

    /// The rows as laid out: the recents row, then the grid's.
    fn popup_rows(&self, shown: &Shown) -> Vec<Range<usize>> {
        let columns = self.popup_columns();
        let mut rows = Vec::new();
        if shown.recents > 0 {
            rows.push(0..shown.recents);
        }
        let mut start = shown.recents;
        while start < shown.items.len() {
            let end = (start + columns).min(shown.items.len());
            rows.push(start..end);
            start = end;
        }
        rows
    }

    /// The chosen tile's name, for verification runs.
    pub fn selected_name(&self, cx: &App) -> Option<&'static str> {
        self.popup_items(cx).items.get(self.selected).map(|applet| applet.name)
    }

    /// The recents row, for verification runs.
    pub fn recent_row(&self, cx: &App) -> Vec<&'static str> {
        let shown = self.popup_items(cx);
        shown.items[..shown.recents].iter().map(|applet| applet.name).collect()
    }

    /// Moves the chosen tile `dx` along the items or `dy` rows, keeping its
    /// column where the next row has one.
    fn popup_move(&mut self, dx: isize, dy: isize, cx: &mut Context<Self>) {
        let shown = self.popup_items(cx);
        if shown.items.is_empty() {
            return;
        }
        let last = shown.items.len() - 1;
        let current = self.selected.min(last);
        let next = if dy == 0 {
            current.saturating_add_signed(dx).min(last)
        } else {
            let rows = self.popup_rows(&shown);
            let Some(row) = rows.iter().position(|r| r.contains(&current)) else { return };
            let column = current - rows[row].start;
            match row.checked_add_signed(dy).and_then(|r| rows.get(r)) {
                Some(target) => (target.start + column).min(target.end - 1),
                None => current,
            }
        };
        self.selected = next;
        self.popup_reveal(next);
        cx.notify();
    }

    /// Scrolls the chosen tile into view.
    fn popup_reveal(&mut self, index: usize) {
        let (Some(tile), viewport) = (self.popup_bounds.borrow().get(&index).copied(), self.popup_viewport.get()) else { return };
        let offset = self.scroll.offset();
        if tile.top() < viewport.top() {
            self.scroll.set_offset(point(offset.x, offset.y + (viewport.top() - tile.top()) + px(8.)));
        } else if tile.bottom() > viewport.bottom() {
            self.scroll.set_offset(point(offset.x, offset.y - (tile.bottom() - viewport.bottom()) - px(8.)));
        }
    }

    fn popup_category(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = Category::ALL.len() as isize;
        let index = Category::ALL.iter().position(|c| *c == self.category).unwrap_or(0) as isize;
        self.set_category(Category::ALL[(index + step).rem_euclid(count) as usize], cx);
    }

    pub(super) fn render_popup(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = *ui::colors(cx);
        let look = Look::new(&c);
        let shown = self.popup_items(cx);
        self.selected = self.selected.min(shown.items.len().saturating_sub(1));
        let columns = self.popup_columns();
        let column_width = ((self.width - 2. * PAD) / columns as f32).floor();
        let daily_enabled = super::creation_settings(cx).periodic_notes.daily().enabled;

        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(PAD))
            .pt(px(18.))
            .pb(px(14.))
            .child(
                ui::TextField::new(&self.query)
                    .bare()
                    .leading(ui::Icon::new("layout-grid").size_px(px(24.)))
                    .input_text_size(px(24.))
                    .flex_1()
                    .min_w_0()
                    .h(px(40.))
                    .px_0()
                    .gap(px(12.)),
            )
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| {
                cx.stop_propagation();
                this.popup_move(-1, 0, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| {
                cx.stop_propagation();
                this.popup_move(1, 0, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.popup_move(0, -1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.popup_move(0, 1, cx);
            }))
            .capture_action(cx.listener(|this, _: &InputEnter, _, cx| {
                cx.stop_propagation();
                if let Some(applet) = this.popup_items(cx).items.get(this.selected).copied() {
                    this.launch(applet, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &InputEscape, window, cx| {
                cx.stop_propagation();
                if this.query_text(cx).is_empty() {
                    cx.emit(LauncherEvent::Dismiss);
                } else {
                    this.query.update(cx, |state, cx| state.set_value("", window, cx));
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, _, cx| {
                cx.stop_propagation();
                this.popup_category(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, _, cx| {
                cx.stop_propagation();
                this.popup_category(-1, cx);
            }));

        let mut chips = div().flex().flex_wrap().gap(px(8.)).px(px(PAD)).pb(px(14.));
        for (index, category) in Category::ALL.iter().copied().enumerate() {
            let on = self.category == category;
            chips = chips.child(
                ui::Button::new(SharedString::from(format!("launcher-popup-category-{index}")))
                    .label(category.label())
                    .quiet()
                    .tab_stop(false)
                    .selected(on)
                    .bg(if on { look.chip_on } else { look.tile_hover })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_category(category, cx))),
            );
        }
        let rule = |margin: f32| div().h(px(1.)).mx(px(PAD)).my(px(margin)).bg(look.wash_edge);

        let bounds = self.popup_bounds.clone();
        bounds.borrow_mut().clear();
        let tile = |index: usize, applet: &'static Applet, cx: &mut Context<Self>| {
            let chosen = index == self.selected;
            let enabled = Self::enabled(applet, cx);
            let description: SharedString = if applet.action == super::Action::DailyNote && !daily_enabled {
                "Enable daily notes in Settings".into()
            } else {
                applet.description.into()
            };
            let bounds = bounds.clone();
            div()
                .id(("launcher-popup-tile", index))
                .relative()
                .w(px(column_width))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(7.))
                .py(px(10.))
                .px(px(4.))
                .rounded(ui::radius::XL)
                .text_color(c.foreground)
                .when(chosen, |this| this.bg(look.tile_on))
                .when(enabled && !chosen, |this| this.cursor_pointer().hover(move |s| s.bg(look.tile_hover)))
                .when(!enabled, |this| this.opacity(0.45))
                .child(applet_icon(applet, 56., 15., 26., &c))
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_style(ui::Type::Small)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(applet.name),
                )
                .child(
                    canvas(
                        move |b, _, _| {
                            bounds.borrow_mut().insert(index, b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .tooltip(move |window, cx| ::ui::Tip::new(description.clone()).build(window, cx))
                .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                    if this.selected != index {
                        this.selected = index;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.launch(applet, cx)))
        };

        let mut body = div().flex().flex_col().px(px(PAD)).pt(px(12.)).pb(px(18.));
        for (n, row) in self.popup_rows(&shown).into_iter().enumerate() {
            let mut line = div().flex();
            for index in row.clone() {
                line = line.child(tile(index, shown.items[index], cx));
            }
            body = body.child(line);
            if n == 0 && shown.recents > 0 && shown.items.len() > shown.recents {
                body = body.child(div().h(px(1.)).my(px(10.)).bg(look.wash_edge));
            }
        }
        if shown.items.is_empty() {
            let typed = self.query_text(cx).trim().to_owned();
            body = body.child(ui::EmptyState::new(format!("No applets match “{typed}”")).icon("search").py(px(40.)));
        }
        let viewport = self.popup_viewport.clone();
        let area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(div().id("launcher-popup-scroll").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(body))
            .child(canvas(move |b, _, _| viewport.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());

        div()
            .key_context("Launcher")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            // The panel's fill, edge and corners as one quad: a child's fill
            // under a rounded parent shows in its corners, since gpui clips
            // to the parent's rectangle, not its rounded shape.
            .rounded(px(POPUP_CORNER))
            .border_1()
            .border_color(::ui::colors(cx).floating_edge())
            .bg(look.panel)
            .font_family(::ui::FONT)
            .child(header)
            .child(chips)
            .child(rule(0.))
            .child(area)
            .into_any_element()
    }
}
