//! The Usage page (features audit P2 24, after T3 Code's Usage page at
//! 67eebaca2; behaviour only): tokens by day and by chat, from what each
//! finished reply's provider reported (`chat_model::usage`), and each
//! provider's account limits as last seen. A dialog, as Scheduled chats
//! is: opened from /usage's banner and the palette (`chat::ShowUsage`).
//! The report is read off the UI thread (`ChatService::ask_usage`).

use super::ChatHub;
use chat_model::usage::{self, DayUse, UsageReport};
use chat_model::{Millis, ProviderId};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::rc::Rc;
use ui::StyledExt as _;

/// Days shown, newest first.
const DAYS: usize = 14;
/// Chats shown, most tokens first.
const CHATS: usize = 20;

thread_local! {
    static CURRENT: std::cell::RefCell<Option<WeakEntity<UsageDialog>>> = const { std::cell::RefCell::new(None) };
}

/// The open dialog, for the checks.
pub fn current() -> Option<Entity<UsageDialog>> {
    CURRENT.with(|c| c.borrow().as_ref().and_then(WeakEntity::upgrade))
}

pub struct UsageDialog {
    hub: Entity<ChatHub>,
    opener: Rc<dyn Fn(String, &mut Window, &mut App)>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl Focusable for UsageDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Opens the page and asks for a fresh report.
pub fn open(hub: Entity<ChatHub>, opener: Rc<dyn Fn(String, &mut Window, &mut App)>, window: &mut Window, cx: &mut App) {
    hub.update(cx, |hub, _| hub.service.ask_usage());
    let dialog = cx.new(|cx| {
        let subscription = cx.subscribe(&hub, |_, _, _: &super::HubUpdate, cx| cx.notify());
        UsageDialog { hub, opener, focus_handle: cx.focus_handle(), _subscription: subscription }
    });
    CURRENT.with(|c| *c.borrow_mut() = Some(dialog.downgrade()));
    let view = dialog.clone();
    ::ui::open_dialog(window, cx, move |_, _| ::ui::Dialog::new("chat-usage-page").bare(px(0.)).width(px(560.)).child(view.clone()));
}

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

/// "48k tokens · 12 replies".
fn line(used: &DayUse) -> String {
    format!("{} tokens · {} {}", usage::tokens(used.tokens), used.replies, if used.replies == 1 { "reply" } else { "replies" })
}

impl UsageDialog {
    /// The report shown, once read.
    pub fn report(&self, cx: &App) -> Option<UsageReport> {
        self.hub.read(cx).service.usage.clone()
    }

    fn render_days(&self, report: &UsageReport, pal: ::ui::Colors) -> AnyElement {
        let days: Vec<&(String, DayUse)> = report.days.iter().take(DAYS).collect();
        let most = days.iter().map(|(_, d)| d.tokens).max().unwrap_or(1).max(1);
        let mut list = div().flex().flex_col().gap(px(4.));
        for (day, used) in days {
            let share = used.tokens as f32 / most as f32;
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_style(::ui::Type::Small)
                    .child(div().w(px(84.)).flex_none().tabular_nums().text_color(pal.muted_foreground).child(day.clone()))
                    .child(div().flex_1().h(px(6.)).rounded(px(3.)).bg(pal.border.opacity(0.5)).child(div().h_full().rounded(px(3.)).bg(pal.info).w(relative(share.max(0.01)))))
                    .child(div().w(px(150.)).flex_none().text_right().tabular_nums().text_color(pal.foreground).child(line(used))),
            );
        }
        list.into_any_element()
    }

    fn render_chats(&self, report: &UsageReport, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col();
        for chat in report.chats.iter().take(CHATS) {
            let id = chat.id.clone();
            let context = chat.context.map(|(used, max)| match max {
                Some(max) => format!("context {} of {}", usage::tokens(used), usage::tokens(max)),
                None => format!("context {}", usage::tokens(used)),
            });
            list = list.child(
                div()
                    .id(SharedString::from(format!("chat-usage-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(6.))
                    .h(px(30.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.foreground.opacity(0.08)))
                    .text_style(::ui::Type::Small)
                    .child(::ui::Icon::new(if chat.provider == ProviderId::Claude { "sparkles" } else { "terminal" }).size_px(px(12.)).color(pal.muted_foreground))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(pal.foreground).child(chat.title.clone()))
                    .when_some(context, |d, c| d.child(div().flex_none().text_color(pal.muted_foreground).child(c)))
                    .child(div().w(px(150.)).flex_none().text_right().tabular_nums().text_color(pal.foreground).child(line(&chat.total)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        (this.opener)(id.clone(), window, cx);
                        ::ui::close_dialog(window, cx);
                    })),
            );
        }
        list.into_any_element()
    }

    /// Each provider's limits as last reported (live, or by /usage).
    fn render_limits(&self, pal: ::ui::Colors, cx: &App) -> Option<AnyElement> {
        let engine = self.hub.read(cx).service.engine();
        let now = now_ms();
        let mut rows = div().flex().flex_col().gap(px(4.));
        let mut any = false;
        for provider in ProviderId::ALL {
            let Some(limits) = engine.limits(provider) else { continue };
            for window in &limits.windows {
                any = true;
                let name = match window.minutes {
                    Some(10_080) => "weekly".to_owned(),
                    Some(m) if m < 24 * 60 => format!("{}-hour", (m as f64 / 60.).round()),
                    Some(m) => format!("{}-day", (m as f64 / 1440.).round()),
                    None => "usage".to_owned(),
                };
                rows = rows.child(
                    div()
                        .flex()
                        .justify_between()
                        .text_style(::ui::Type::Small)
                        .child(div().text_color(pal.foreground).child(format!("{} {name} limit", provider.name())))
                        .child(div().tabular_nums().text_color(pal.muted_foreground).child(format!("{}% used", window.used_now(now).round()))),
                );
            }
        }
        any.then(|| rows.into_any_element())
    }
}

impl Render for UsageDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let report = self.report(cx);
        let heading = |text: &'static str| div().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(pal.muted_foreground).child(text);
        let mut body = div().flex().flex_col().gap(px(14.));
        match &report {
            None => body = body.child(div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child("Reading your chats…")),
            Some(report) if report.days.is_empty() => {
                body = body.child(div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child("No replies counted yet. Each reply from now on adds what its agent reported using."));
            }
            Some(report) => {
                let week: DayUse = report.days.iter().take(7).fold(DayUse::default(), |mut sum, (_, d)| {
                    sum.tokens += d.tokens;
                    sum.replies += d.replies;
                    sum
                });
                body = body
                    .child(div().flex().gap(px(16.)).text_style(::ui::Type::Small).child(div().text_color(pal.foreground).child(format!("Last 7 days with use: {}", line(&week)))).child(div().text_color(pal.muted_foreground).child(format!("In all: {}", line(&report.total())))))
                    .child(div().flex().flex_col().gap(px(6.)).child(heading("By day")).child(self.render_days(report, pal)))
                    .child(div().flex().flex_col().gap(px(6.)).child(heading("By chat")).child(self.render_chats(report, pal, cx)));
            }
        }
        if let Some(limits) = self.render_limits(pal, cx) {
            body = body.child(div().flex().flex_col().gap(px(6.)).child(heading("Account limits")).child(limits));
        }
        div()
            .id("chat-usage-dialog")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(20.))
            .max_h(px(640.))
            .overflow_y_scroll()
            .font_family(::ui::FONT)
            .child(div().flex().items_center().gap(px(8.)).child(::ui::Icon::new("chart-column").size_px(px(16.)).color(pal.muted_foreground)).child(div().font_weight(FontWeight::SEMIBOLD).text_color(pal.foreground).child("Usage")))
            .child(body)
            .child(div().text_style(::ui::Type::Caption).text_color(pal.muted_foreground).child("Tokens are what Codex and Claude reported for each reply, counted from November 4, 2026."))
    }
}
