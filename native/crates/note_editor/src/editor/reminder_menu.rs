//! The `@` mention menu and the `@reminder …` compose preview
//! (`reminderMentions` in src/editor/reminder-mentions.ts): a `.slash-menu
//! reminder-menu` popup with one option and a key hint footer. What it shows
//! comes from `note_model::reminders`; the editor view decides when it opens.

use crate::appearance::Colors;
use gpui_kit::gpui;
use ui::StyledExt as _;
use gpui::{AnyElement, App, ParentElement, Styled, Window, div, prelude::*, px};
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
pub fn render(menu: &ReminderMenu, c: &Colors, at: crate::popup_place::Anchor, on_choose: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    let u = crate::app_theme::ui_colors(c);
    let on_choose = std::rc::Rc::new(on_choose);
    let rows = menu.rows.iter().enumerate().map(|(index, row)| {
        let choose = on_choose.clone();
        ::ui::MenuRow::new(("reminder-mention", index), row.title.clone())
            .description(row.detail.clone())
            .icon("bell")
            .active(row.enabled)
            .disabled(!row.enabled)
            .on_press(move |_, window, cx| choose(window, cx))
    });
    let popup = ::ui::floating_surface(&u)
        .id("reminder-mentions")
        .occlude()
        .w(px(300.))
        .p(px(4.))
        .children(rows)
        .child(div().px(px(8.)).pt(px(6.)).pb(px(2.)).text_style(::ui::Type::Caption).text_color(u.muted_foreground).child(menu.footer));
    crate::popup_place::place(popup, at)
}
