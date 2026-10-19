//! The bell's panel (`NotificationBell.tsx`, `notifications.css`): what has
//! arrived, newest first, with Complete (Done for a reminder), Snooze
//! (10 minutes, 1 hour, tomorrow at the all-day time), Dismiss and Clear
//! all, then up to five items due in the next week. Opening it marks
//! everything read; what was new stays tinted while it is open. A title
//! shows the task's or reminder's line in its note. The state (read,
//! dismissed, snoozed) is the Organize applets' (`organize/service.rs`), so
//! the floating notifications and the Schedule agree with it.

use super::{PaneWorkspace, Ribbon};
use crate::icons;
use crate::organize::clock;
use crate::organize::service::Organize;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use organize::notify::{NotificationItem, Source, when_label};
use std::collections::HashSet;

pub struct BellPanel {
    workspace: WeakEntity<PaneWorkspace>,
    ribbon: WeakEntity<Ribbon>,
    focus: FocusHandle,
    /// Arrivals that were unread when the panel opened.
    fresh: HashSet<String>,
    snoozing: Option<String>,
    /// Where it was drawn last (window coordinates), for checks.
    pub drawn: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    _observe: Option<Subscription>,
}

impl BellPanel {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, ribbon: WeakEntity<Ribbon>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let observe = Organize::current(cx).map(|organize| cx.observe(&organize, |_, _, cx| cx.notify()));
        BellPanel { workspace, ribbon, focus: cx.focus_handle(), fresh: HashSet::new(), snoozing: None, drawn: Default::default(), _observe: observe }
    }

    /// `onOpenChange(true)`: remembers what was new, then marks all read.
    pub fn opened(&mut self, cx: &mut Context<Self>) {
        let Some(organize) = Organize::current(cx) else { return };
        organize.update(cx, |o, cx| {
            let view = o.notification_view();
            self.fresh = view.arrived.iter().filter(|a| a.unread).map(|a| a.item.id.clone()).collect();
            if !self.fresh.is_empty() {
                o.notifications_change(cx, |state, view| {
                    for arrived in &view.arrived {
                        state.read.insert(arrived.item.id.clone(), arrived.at);
                    }
                });
            }
        });
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.bell_closed(cx));
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut organize::notify::NotificationState, &organize::notify::NotificationView)) {
        if let Some(organize) = Organize::current(cx) {
            organize.update(cx, |o, cx| o.notifications_change(cx, change));
        }
        cx.notify();
    }

    pub fn dismiss(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.change(cx, move |state, _| {
            state.dismissed.insert(id, clock::now_ms());
        });
    }

    pub fn dismiss_all(&mut self, cx: &mut Context<Self>) {
        self.change(cx, |state, view| {
            for arrived in &view.arrived {
                state.dismissed.insert(arrived.item.id.clone(), clock::now_ms());
            }
        });
    }

    pub fn snooze(&mut self, id: &str, until: i64, cx: &mut Context<Self>) {
        self.snoozing = None;
        let id = id.to_owned();
        self.change(cx, move |state, _| {
            state.snoozed.insert(id, until);
        });
    }

    /// Completes a task (its occurrence, when it repeats), or marks a
    /// reminder done; either way it leaves the list.
    pub fn complete(&mut self, item: &NotificationItem, cx: &mut Context<Self>) {
        self.dismiss(&item.id, cx);
        let Some(organize) = Organize::current(cx) else { return };
        let Some(reference) = item.task.clone() else { return };
        let task = organize.read(cx).index.find(&reference);
        if let Some(task) = task
            && !task.completed
        {
            let day = task.rule.is_some().then(|| item.day.clone()).flatten();
            if let Err(error) = organize.update(cx, |o, cx| o.act(true, cx, |a| a.toggle(&task.reference(), day.as_deref()))) {
                log::warn!("ribbon: the bell couldn't complete {}: {error}", item.title);
                let _ = self.workspace.update(cx, |ws, cx| ws.show_status(error, cx));
            }
        }
    }

    /// `openAt`: the note, at the item's line.
    pub fn open(&mut self, item: &NotificationItem, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        let (path, offset) = (item.path.clone(), item.offset);
        let _ = self.workspace.update(cx, |ws, cx| {
            let path = ws.vault.join(&path);
            if let Some(id) = ws.open_note(&path, None, super::super::LinkOptions { keep: true, ..Default::default() }, Some(offset), false, window, cx) {
                ws.focus_pane(&id, window, cx);
            }
        });
    }
}

impl Focusable for BellPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A small text button (`.notification-actions button`, `.notification-header button`).
fn small_button(id: impl Into<ElementId>, label: &str, icon: Option<&str>, background: Option<Hsla>, color: Hsla, hover: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(4.))
        .px(px(8.))
        .py(px(3.))
        .rounded(px(6.))
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(color)
        .cursor_pointer()
        .when_some(background, |b, bg| b.bg(bg))
        .hover(move |s| s.bg(hover))
        .when_some(icon, |b, icon| b.child(icons::icon(icon, 13., color)))
        .child(label.to_owned())
}

impl Render for BellPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = crate::appearance::colors(cx);
        let (pane, border, control_border, text, muted, accent, danger, hover, list_hover, list_hover_text, warning, warning_surface) = (
            c[Var::Pane],
            c[Var::Border],
            c[Var::ControlBorder],
            c[Var::Text],
            c[Var::Muted],
            c[Var::Accent],
            c[Var::Danger],
            c[Var::Hover],
            c[Var::ListHover],
            c[Var::ListHoverText],
            c[Var::Warning],
            c[Var::WarningSurface],
        );
        let Some(organize) = Organize::current(cx) else { return div().into_any_element() };
        let (view, all_day, system_error) = organize.update(cx, |o, _| (o.notification_view(), o.settings.all_day_reminder_time.clone(), o.system_error.clone()));
        let now = clock::now_ms();
        let zone = clock::zone();
        let height = (window.viewport_size().height - px(24.)).min(px(640.));
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(12.))
            .pr(px(12.))
            .pb(px(10.))
            .pl(px(16.))
            .border_b_1()
            .border_color(border)
            .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Notifications"))
            .when(!view.arrived.is_empty(), |h| h.child(small_button("bell-clear-all", "Clear all", None, None, muted, hover).py(px(4.)).on_click(cx.listener(|this, _, _, cx| this.dismiss_all(cx)))));
        let mut list = div().id("bell-scroll").flex().flex_col().min_h_0().overflow_y_scroll();
        if let Some(error) = system_error {
            list = list.child(
                div()
                    .flex()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(border)
                    .bg(warning_surface)
                    .child(div().mt(px(2.)).child(icons::icon("circle-alert", 16., warning)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().text_size(px(12.)).line_height(px(12. * 1.45)).child(format!("Your Mac didn’t show the last notification. {error}")))
                            .child(small_button("bell-system-settings", "Open System Settings", None, Some(hover), text, hover).on_click(|_, _, cx| cx.open_url("x-apple.systempreferences:com.apple.Notifications-Settings.extension"))),
                    ),
            );
        }
        if view.arrived.is_empty() {
            list = list.child(div().px(px(16.)).py(px(28.)).text_color(muted).flex().justify_center().child("You’re all caught up."));
        }
        for arrived in &view.arrived {
            let item = arrived.item.clone();
            let task = item.source == Source::Task;
            let tone = if task { danger } else { accent };
            let fresh = self.fresh.contains(&item.id);
            let snoozing = self.snoozing.as_deref() == Some(item.id.as_str());
            let id = item.id.clone();
            let detail = format!("{} · {}{}", when_label(arrived.at, now, zone), if task { "Task" } else { "Reminder" }, if item.detail.is_empty() { String::new() } else { format!(" · {}", item.detail) });
            let mut actions = div().flex().flex_wrap().gap(px(4.)).mt(px(4.)).child(
                small_button(SharedString::from(format!("bell-complete-{id}")), if task { "Complete" } else { "Done" }, Some("check"), Some(hover), text, hover).on_click(cx.listener({
                    let item = item.clone();
                    move |this, _, _, cx| this.complete(&item, cx)
                })),
            );
            if snoozing {
                let tomorrow = organize::time::local_time(&organize::format::add_days(&clock::today(), 1), &all_day, zone).unwrap_or(now + 86_400_000);
                for (label, until) in [("10 min", now + 10 * 60_000), ("1 hour", now + 60 * 60_000), ("Tomorrow", tomorrow)] {
                    let id = id.clone();
                    actions = actions.child(small_button(SharedString::from(format!("bell-snooze-{label}-{id}")), label, None, Some(hover), text, hover).on_click(cx.listener(move |this, _, _, cx| this.snooze(&id, until, cx))));
                }
            } else {
                let id = id.clone();
                actions = actions.child(small_button(SharedString::from(format!("bell-snooze-{id}")), "Snooze", Some("alarm-clock"), Some(hover), text, hover).on_click(cx.listener(move |this, _, _, cx| {
                    this.snoozing = Some(id.clone());
                    cx.notify();
                })));
            }
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .pt(px(10.))
                    .pr(px(8.))
                    .pb(px(10.))
                    .pl(px(14.))
                    .border_b_1()
                    .border_color(border)
                    .when(fresh, |row| row.bg(accent.opacity(0.07)))
                    .child(div().flex_none().mt(px(1.)).size(px(22.)).rounded_full().flex().items_center().justify_center().bg(tone.opacity(0.14)).child(icons::icon(if task { "circle-check" } else { "bell" }, 14., tone)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("bell-title-{id}")))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(px(13. * 1.35))
                                    .cursor_pointer()
                                    .hover(move |s| s.text_color(accent))
                                    .child(organize::task::display_title(&item.title))
                                    .on_click(cx.listener({
                                        let item = item.clone();
                                        move |this, _, window, cx| this.open(&item, window, cx)
                                    })),
                            )
                            .child(div().text_size(px(12.)).text_color(muted).child(detail))
                            .child(actions),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("bell-dismiss-{id}")))
                            .flex_none()
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(icons::icon("x", icons::DEFAULT, muted))
                            .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Dismiss").build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| this.dismiss(&id, cx))),
                    ),
            );
        }
        let upcoming: Vec<(NotificationItem, i64)> = view.upcoming.iter().filter(|(_, at)| *at < now + 7 * 86_400_000).take(5).cloned().collect();
        if !upcoming.is_empty() {
            let mut section = div().flex().flex_col().pt(px(8.)).px(px(8.)).pb(px(10.)).child(div().mx(px(6.)).my(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Upcoming"));
            for (item, at) in upcoming {
                let task = item.source == Source::Task;
                let tone = if task { danger } else { accent };
                let when = when_label(at, now, zone);
                section = section.child(
                    div()
                        .id(SharedString::from(format!("bell-upcoming-{}", item.id)))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .p(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(list_hover).text_color(list_hover_text))
                        .child(div().flex_none().size(px(20.)).rounded_full().opacity(0.75).flex().items_center().justify_center().bg(tone.opacity(0.14)).child(icons::icon(if task { "circle-check" } else { "bell" }, 14., tone)))
                        .child(div().flex_1().min_w_0().truncate().child(organize::task::display_title(&item.title)))
                        .child(div().flex_none().text_size(px(12.)).text_color(muted).child(when))
                        .on_click(cx.listener(move |this, _, window, cx| this.open(&item, window, cx))),
                );
            }
            list = list.child(section);
        }
        div()
            .id("bell-panel")
            .relative()
            .track_focus(&self.focus)
            .w(px(380.))
            .max_h(height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(8.))
            .bg(pane)
            .border_1()
            .border_color(control_border)
            .shadow(vec![BoxShadow::new(px(0.), px(7.), rgba(0x00000055).into()).blur_radius(px(24.))])
            .text_color(text)
            .text_size(px(13.))
            .line_height(px(19.5))
            .font_family(".SystemUIFont")
            .occlude()
            // A press elsewhere closes it; the bell's own press toggles it (`activate`).
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                let on_bell = this.ribbon.upgrade().is_some_and(|r| r.read(cx).button_bounds("notifications", cx).is_some_and(|b| b.contains(&event.position)));
                if !on_bell {
                    this.close(cx);
                }
            }))
            .child(header)
            .child(list)
            .child({
                let drawn = self.drawn.clone();
                canvas(move |b, _, _| drawn.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
            })
            .into_any_element()
    }
}
