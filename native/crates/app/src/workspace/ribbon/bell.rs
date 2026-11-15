//! The bell's notifications (`NotificationBell.tsx`, `notifications.css`),
//! drawn as the control centre's last section (`control.rs`; until
//! November 10, 2026 the bell's own panel): what has arrived, in stacks by
//! source (tasks, reminders), each showing its newest item with the edges
//! of the ones beneath and a line naming the next. Clicking a stack fans it
//! out in place, every item with Done (Complete for a task), Snooze
//! (10 minutes, 1 hour, tomorrow at the all-day time) and Dismiss, with
//! Show less and Clear for the stack; Clear all clears every stack. Then up
//! to five items due in the next week. Opening the control centre marks
//! everything read; what was new keeps a dot and brighter text while it is
//! open, and read items are dimmer (no coloured edge). A title shows the
//! task's or reminder's line in its note. The state (read, dismissed,
//! snoozed) is the Organize applets' (`organize/service.rs`), so the
//! floating notifications and the Schedule agree with it.

use super::{PaneWorkspace, Ribbon};
use crate::clock;
use crate::organize::service::Organize;
use gpui_kit::{prelude::FluentBuilder as _, *};
use organize::notify::{Arrived, NotificationItem, Source, when_label};
use std::collections::HashSet;
use ui::prelude::*;

/// A stack's name, icon and key (`Source` has no hash).
fn source_of(source: Source) -> (&'static str, &'static str, &'static str) {
    match source {
        Source::Task => ("tasks", "Tasks", "circle-check"),
        Source::Reminder => ("reminders", "Reminders", "bell"),
    }
}

pub struct BellPanel {
    workspace: WeakEntity<PaneWorkspace>,
    ribbon: WeakEntity<Ribbon>,
    focus: FocusHandle,
    /// Arrivals that were unread when the panel opened.
    fresh: HashSet<String>,
    snoozing: Option<String>,
    /// Stacks fanned out (`source_of`'s keys).
    expanded: HashSet<&'static str>,
    /// Where each folded stack's card was drawn, for checks.
    pub stacks_drawn: std::collections::HashMap<&'static str, std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>>,
    /// Where it was drawn last (window coordinates), for checks.
    pub drawn: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    _observe: Option<Subscription>,
}

impl BellPanel {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, ribbon: WeakEntity<Ribbon>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let observe = Organize::current(cx).map(|organize| cx.observe(&organize, |_, _, cx| cx.notify()));
        BellPanel {
            workspace,
            ribbon,
            focus: cx.focus_handle(),
            fresh: HashSet::new(),
            snoozing: None,
            expanded: HashSet::new(),
            stacks_drawn: Default::default(),
            drawn: Default::default(),
            _observe: observe,
        }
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

    fn change(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut organize::notify::NotificationState, &organize::notify::NotificationView),
    ) {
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

    /// Clear on one stack: dismisses what it holds.
    pub fn dismiss_source(&mut self, source: Source, cx: &mut Context<Self>) {
        self.expanded.remove(source_of(source).0);
        self.change(cx, move |state, view| {
            for arrived in view.arrived.iter().filter(|a| a.item.source == source) {
                state.dismissed.insert(arrived.item.id.clone(), clock::now_ms());
            }
        });
    }

    /// Fans a stack out, or folds it back (Show less).
    pub fn set_expanded(&mut self, source: Source, expanded: bool, cx: &mut Context<Self>) {
        let key = source_of(source).0;
        if expanded {
            self.expanded.insert(key);
        } else {
            self.expanded.remove(key);
        }
        cx.notify();
    }

    pub fn expanded_for_test(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = self.expanded.iter().copied().collect();
        out.sort();
        out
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
            if let Some(id) =
                ws.open_note(&path, None, super::super::LinkOptions { keep: true, ..Default::default() }, Some(offset), false, window, cx)
            {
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

/// A tile's fill in the control centre: the text colour, faintly, over the
/// floating material.
pub(super) fn tile(c: &ui::Colors) -> Hsla {
    c.foreground.opacity(ui::tint::alpha(c, 0.05, 0.06))
}

impl BellPanel {
    /// One item's card: the dot when it was new, its source and when, its
    /// title (brighter when new), then its actions. `more` names what lies
    /// under a folded stack (`+1 more: Send invoice`) in place of Dismiss;
    /// `meta` is the source's label (`Tasks · 2` on a folded stack).
    fn card(
        &self,
        arrived: &Arrived,
        meta: String,
        more: Option<String>,
        stacked: bool,
        all_day: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let c = *ui::colors(cx);
        let item = arrived.item.clone();
        let now = clock::now_ms();
        let zone = clock::zone();
        let task = item.source == Source::Task;
        let fresh = self.fresh.contains(&item.id);
        let snoozing = self.snoozing.as_deref() == Some(item.id.as_str());
        let id = item.id.clone();
        let icon = source_of(item.source).2;
        let meta = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_style(Type::Caption)
            .text_color(c.muted_foreground)
            .when(fresh, |m| m.child(div().flex_none().size(px(6.)).rounded_full().bg(c.accent)))
            .child(Icon::new(icon).size(IconSize::Xs).color(c.muted_foreground))
            .child(div().flex_1().min_w_0().truncate().child(meta))
            .child(div().flex_none().child(when_label(arrived.at, now, zone)));
        let detail = (!item.detail.is_empty()).then(|| format!(" · {}", item.detail));
        // The title opens the note at the item, except on a folded stack,
        // where a click anywhere fans the stack out.
        let title = div()
            .id(SharedString::from(format!("bell-title-{id}")))
            .flex()
            .items_baseline()
            .min_w_0()
            .text_style(Type::Body)
            .text_color(if fresh { c.foreground } else { c.muted_foreground })
            .when(fresh, |t| t.font_weight(FontWeight::MEDIUM))
            .child(div().min_w_0().truncate().child(organize::task::display_title(&item.title)))
            .when_some(detail, |t, detail| {
                t.child(div().flex_none().max_w(px(140.)).truncate().text_style(Type::Caption).text_color(c.muted_foreground).child(detail))
            })
            .when(!stacked, |t| {
                t.cursor_pointer().hover(move |s| s.text_color(c.accent)).on_click(cx.listener({
                    let item = item.clone();
                    move |this, _, window, cx| this.open(&item, window, cx)
                }))
            });
        let mut actions = div().flex().items_center().flex_wrap().gap(px(6.)).child(
            Button::new(SharedString::from(format!("bell-complete-{id}")))
                .label(if task { "Complete" } else { "Done" })
                .secondary()
                .xsmall()
                .on_click(cx.listener({
                    let item = item.clone();
                    move |this, _, _, cx| this.complete(&item, cx)
                })),
        );
        if snoozing {
            let tomorrow =
                organize::time::local_time(&organize::format::add_days(&clock::today(), 1), all_day, zone).unwrap_or(now + 86_400_000);
            for (label, until) in [("10 min", now + 10 * 60_000), ("1 hour", now + 60 * 60_000), ("Tomorrow", tomorrow)] {
                let id = id.clone();
                actions = actions.child(
                    Button::new(SharedString::from(format!("bell-snooze-{label}-{id}")))
                        .label(label)
                        .secondary()
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| this.snooze(&id, until, cx))),
                );
            }
        } else {
            let id = id.clone();
            actions =
                actions.child(Button::new(SharedString::from(format!("bell-snooze-{id}"))).label("Snooze").secondary().xsmall().on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.snoozing = Some(id.clone());
                        cx.notify();
                    }),
                ));
        }
        actions = match more {
            Some(more) => actions.child(
                div().flex_1().min_w_0().text_right().truncate().text_style(Type::Caption).text_color(c.muted_foreground).child(more),
            ),
            None => actions.child(div().flex_1()).child(
                Button::new(SharedString::from(format!("bell-dismiss-{id}")))
                    .label("Dismiss")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(move |this, _, _, cx| this.dismiss(&id, cx))),
            ),
        };
        div()
            .id(SharedString::from(format!("bell-card-{}", item.id)))
            .relative()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(10.))
            .rounded(radius::XL)
            .bg(tile(&c))
            .when(stacked, |card| card.cursor_pointer())
            .child(meta)
            .child(title)
            .child(div().pt(px(3.)).child(actions))
    }
}

impl Render for BellPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let Some(organize) = Organize::current(cx) else { return div().into_any_element() };
        let (view, all_day, system_error) =
            organize.update(cx, |o, _| (o.notification_view(), o.settings.all_day_reminder_time.clone(), o.system_error.clone()));
        let now = clock::now_ms();
        let zone = clock::zone();
        let fresh = view.arrived.iter().filter(|a| self.fresh.contains(&a.item.id)).count();
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(24.))
            .px(px(2.))
            .child(div().text_style(Type::Small).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child("Notifications"))
            .when(fresh > 0, |h| h.child(Badge::count(fresh.to_string()).tone(Tone::Danger)))
            .child(div().flex_1())
            .when(!view.arrived.is_empty(), |h| {
                h.child(
                    Button::new("bell-clear-all")
                        .label("Clear all")
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_all(cx))),
                )
            });
        let mut list = div().flex().flex_col().gap(px(6.)).child(header);
        if let Some(error) = system_error {
            list = list.child(
                Callout::new(format!("Your Mac didn’t show the last notification. {error}")).tone(Tone::Warning).action(
                    Button::new("bell-system-settings")
                        .label("Open System Settings")
                        .outline()
                        .xsmall()
                        .on_click(|_, _, cx| cx.open_url("x-apple.systempreferences:com.apple.Notifications-Settings.extension")),
                ),
            );
        }
        if view.arrived.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(10.))
                    .rounded(radius::XL)
                    .bg(tile(&c))
                    .child(Icon::new("bell").size(IconSize::Sm).color(c.muted_foreground))
                    .child(div().flex_1().text_style(Type::Small).text_color(c.muted_foreground).child("You’re all caught up")),
            );
        }
        // Stacks by source, the one with the newest arrival first.
        let mut stacks: Vec<(Source, Vec<&Arrived>)> = Vec::new();
        for arrived in &view.arrived {
            match stacks.iter_mut().find(|(source, _)| *source == arrived.item.source) {
                Some((_, items)) => items.push(arrived),
                None => stacks.push((arrived.item.source, vec![arrived])),
            }
        }
        for (source, items) in stacks {
            let (key, name, icon) = source_of(source);
            let singular = if source == Source::Task { "Task" } else { "Reminder" };
            if items.len() > 1 && self.expanded.contains(key) {
                // Fanned out: the stack's header, then every item.
                let mut fanned = div().flex().flex_col().gap(px(6.)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(24.))
                        .px(px(2.))
                        .mt(px(4.))
                        .child(Icon::new(icon).size(IconSize::Xs).color(c.muted_foreground))
                        .child(div().text_style(Type::Small).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(name))
                        .child(div().flex_1())
                        .child(
                            Button::new(SharedString::from(format!("bell-less-{key}")))
                                .label("Show less")
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(move |this, _, _, cx| this.set_expanded(source, false, cx))),
                        )
                        .child(
                            Button::new(SharedString::from(format!("bell-clear-{key}")))
                                .label("Clear")
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(move |this, _, _, cx| this.dismiss_source(source, cx))),
                        ),
                );
                for arrived in &items {
                    fanned = fanned.child(self.card(arrived, singular.to_owned(), None, false, &all_day, cx));
                }
                list = list.child(fanned);
                continue;
            }
            let newest = items[0];
            if items.len() == 1 {
                list = list.child(self.card(newest, singular.to_owned(), None, false, &all_day, cx));
                continue;
            }
            // Folded: the newest, the edges of what's beneath, and its name.
            let next = organize::task::display_title(&items[1].item.title);
            let more = format!("+{} more: {next}", items.len() - 1);
            let spot = self.stacks_drawn.entry(key).or_default().clone();
            let card = self
                .card(newest, format!("{name} · {}", items.len()), Some(more), true, &all_day, cx)
                .child(ui::measure(spot))
                .on_click(cx.listener(move |this, _, _, cx| this.set_expanded(source, true, cx)));
            let edge = |inset: f32, height: f32, alpha: f32| {
                div().mx(px(inset)).h(px(height)).rounded_bl(radius::LG).rounded_br(radius::LG).bg(c.foreground.opacity(alpha))
            };
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .child(card)
                    .child(edge(9., 5., ui::tint::alpha(&c, 0.035, 0.045)))
                    .when(items.len() > 2, |s| s.child(edge(20., 4., ui::tint::alpha(&c, 0.025, 0.03)))),
            );
        }
        let upcoming: Vec<(NotificationItem, i64)> =
            view.upcoming.iter().filter(|(_, at)| *at < now + 7 * 86_400_000).take(5).cloned().collect();
        if !upcoming.is_empty() {
            let mut section = div().flex().flex_col().gap(px(1.)).pt(px(6.)).child(
                div()
                    .px(px(2.))
                    .pb(px(2.))
                    .text_style(Type::Small)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.muted_foreground)
                    .child("Upcoming"),
            );
            for (item, at) in upcoming {
                let task = item.source == Source::Task;
                section = section.child(
                    ListItem::new(SharedString::from(format!("bell-upcoming-{}", item.id)), organize::task::display_title(&item.title))
                        .leading(Icon::new(if task { "circle-check" } else { "bell" }).color(c.muted_foreground))
                        .trailing(when_label(at, now, zone))
                        .on_click(cx.listener(move |this, _, window, cx| this.open(&item, window, cx))),
                );
            }
            list = list.child(section);
        }
        div()
            .id("bell-panel")
            .relative()
            .child(list)
            .child({
                let drawn = self.drawn.clone();
                canvas(move |b, _, _| drawn.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
            })
            .into_any_element()
    }
}
