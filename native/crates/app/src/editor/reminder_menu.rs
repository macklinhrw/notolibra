//! The `@` mention menu and the `@reminder …` compose preview
//! (`reminderMentions` in src/editor/reminder-mentions.ts): a `.slash-menu
//! reminder-menu` popup with one option and a key hint footer. What it shows
//! comes from `note_model::reminders`; the editor view decides when it opens.

use crate::appearance::Colors;
use gpui_kit::gpui;
use note_model::palette::Var;
use gpui::{AnyElement, App, IntoElement, ParentElement, Pixels, Point, Styled, Window, anchored, deferred, div, prelude::*, px};
use note_model::reminders::{Mention, MentionRow};

/// The open popup.
#[derive(Clone, Debug)]
pub struct ReminderMenu {
    pub mention: Mention,
    pub rows: Vec<MentionRow>,
    pub footer: &'static str,
}

impl ReminderMenu {
    pub fn new(mention: Mention, all_day_time: &str) -> ReminderMenu {
        let (rows, footer) = note_model::reminders::mention_rows(&mention, now(), all_day_time);
        ReminderMenu { mention, rows, footer }
    }
}

/// Now, in the system time zone.
pub fn now() -> note_model::js_date::JsDate {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    note_model::js_date::JsDate::new(ms, note_model::js_date::Zone::Local)
}

/// The popup, its top-left at `position` (window coordinates), as
/// `.slash-menu` (300px, 5px padding, a 7px radius) styles it. An enabled
/// option is `aria-selected` and shows the selection tint.
pub fn render(menu: &ReminderMenu, c: &Colors, position: Point<Pixels>, on_choose: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    let on_choose = std::rc::Rc::new(on_choose);
    let rows = menu.rows.iter().enumerate().map(|(index, row)| {
        let choose = on_choose.clone();
        let enabled = row.enabled;
        div()
            .id(("reminder-mention", index))
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(4.))
            .when(enabled, |row| row.bg(c[Var::AccentSoft]).cursor_pointer())
            // `button:disabled { opacity: .5 }`.
            .when(!enabled, |row| row.opacity(0.5))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                if enabled {
                    choose(window, cx);
                }
            })
            .child(div().text_size(px(13.)).text_color(c[Var::Text]).child(row.title.clone()))
            .child(div().text_size(px(11.)).text_color(c[Var::Muted]).child(row.detail.clone()))
    });
    let popup = div()
        .id("reminder-mentions")
        .occlude()
        .w(px(300.))
        .p(px(5.))
        .bg(c[Var::Pane])
        .border_1()
        .border_color(c[Var::Border])
        .rounded(px(7.))
        .shadow_lg()
        .text_size(px(13.))
        .line_height(px(13. * 1.4))
        .children(rows)
        .child(div().px(px(10.)).py(px(5.)).text_size(px(11.)).text_color(c[Var::Muted]).child(menu.footer));
    deferred(anchored().position(position).snap_to_window_with_margin(px(8.)).child(popup))
        .with_priority(1)
        .into_any_element()
}
