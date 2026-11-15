//! The context meter, compaction and usage (`ComposerExtras.tsx`,
//! `ChatCards.tsx`'s ResumeBanner; after T3 Code's
//! ContextWindowMeter, resume banner and
//! usage-limits banner, upstream ff1db03 and 5cc99e1, MIT).
//!
//! - **Meter:** a ring beside Send, muted until the window is 90% full;
//!   hovered or clicked, the numbers, the auto-compact size and Compact
//!   context (T3 upstream 3b95e7831). Claude's count is its own
//!   (`get_context_usage`), Codex's `thread/tokenUsage/updated`.
//! - **Compacting idle chats** (`compact`, October 28, 2026) replaced the
//!   "Resume with less context" banner (a Claude chat over 100k tokens idle
//!   70 minutes).
//! - **/usage:** the provider's rate-limit windows above the composer.

use super::ChatPane;
use ::ui::StyledExt as _;
use chat_model::*;
use chat_runtime::LimitsState;
use gpui_kit::{prelude::FluentBuilder as _, *};

/// `tokens`: 950, 12k, 1.5M.
pub fn tokens(value: i64) -> String {
    if value >= 1_000_000 {
        let text = format!("{:.1}", value as f64 / 1_000_000.);
        format!("{}M", text.trim_end_matches(".0"))
    } else if value >= 1000 {
        format!("{}k", (value as f64 / 1000.).round() as i64)
    } else {
        value.to_string()
    }
}

#[derive(Default)]
pub struct MeterState {
    pub open: bool,
    /// Opening or closing after the pointer comes or goes (150 ms, T3).
    hovering: Option<Task<()>>,
}

const HOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(150);

/// The ring's and the bar's colour: muted, the error colour past 90% (T3).
fn tone(share: f32, pal: ::ui::Colors) -> Hsla {
    if share > 0.9 { pal.danger } else { pal.muted_foreground.opacity(0.72) }
}

fn bar(share: f32, pal: ::ui::Colors) -> Div {
    div()
        .h(px(6.))
        .w_full()
        .overflow_hidden()
        .rounded_full()
        .bg(pal.muted_foreground.opacity(0.14))
        .child(div().h_full().rounded_full().w(relative(share.clamp(0., 1.))).bg(tone(share, pal)))
}

/// `formatPercentage`: 0.4%, 7.5%, 12%.
fn percent(share: f32) -> String {
    let value = share * 100.;
    if value < 10. {
        let text = format!("{value:.1}");
        format!("{}%", text.trim_end_matches(".0"))
    } else {
        format!("{}%", value.round())
    }
}

impl ChatPane {
    /// /compact and the meter's button: now, or after the reply under way.
    pub fn compact(&mut self, cx: &mut Context<Self>) {
        self.meter.open = false;
        let Some(thread) = self.thread.clone() else {
            self.error = Some("Start a conversation before compacting it.".into());
            cx.notify();
            return;
        };
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Compact { thread }, cx));
        self.error = update.errors.last().cloned();
        cx.notify();
    }

    pub fn toggle_meter(&mut self, cx: &mut Context<Self>) {
        self.meter.open = !self.meter.open;
        self.meter.hovering = None;
        cx.notify();
    }

    /// The pointer came to the meter or its popover, or left them: the
    /// popover opens or closes after a moment.
    fn meter_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered == self.meter.open {
            self.meter.hovering = None;
            return;
        }
        self.meter.hovering = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(HOVER_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                this.meter.open = hovered;
                this.meter.hovering = None;
                cx.notify();
            });
        }));
    }

    /// The ring beside Send (T3's `ContextWindowMeter`): a muted arc of the
    /// window used, red past 90%; nothing until a reading arrives.
    pub(super) fn render_meter(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let usage = self.record(cx)?.meta.usage.clone()?;
        let share = usage.max.map(|max| (usage.used as f32 / max as f32).clamp(0., 1.)).unwrap_or(0.);
        let label = match usage.max {
            Some(_) => format!("Context window {} used", percent(share)),
            None => format!("Context window {} tokens used", tokens(usage.used)),
        };
        // Square ends, and no arc under 1%: a short round-capped arc on a faint
        // ring reads as a spinner.
        let shown = if share < 0.01 { 0. } else { share };
        let ring = ::ui::ProgressRing::new(shown, 20.)
            .stroke(2.5)
            .inset(1.875)
            .square_caps()
            .track(pal.muted_foreground.opacity(0.24))
            .color(tone(share, pal));
        Some(
            div()
                .id("chat-context-meter-hover")
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.meter_hover(*hovered, cx)))
                .child(
                    ::ui::Button::new("chat-context-meter")
                        .ghost()
                        .small()
                        .w(px(28.))
                        .h(px(28.))
                        .px_0()
                        .accessibility_label(label)
                        .child(ring)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_meter(cx))),
                )
                .into_any_element(),
        )
    }

    /// The meter's popover: the numbers, when the agent compacts by itself, and Compact context.
    pub(super) fn render_meter_popover(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.meter.open {
            return None;
        }
        let record = self.record(cx)?;
        let usage = record.meta.usage.clone()?;
        let provider = record.provider();
        let agent = provider.name();
        let busy = record.meta.status.busy();
        let share = usage.max.map(|max| (usage.used as f32 / max as f32).clamp(0., 1.));
        let numbers = match (share, usage.max) {
            (Some(share), Some(max)) => format!("{} · {}/{}", percent(share), tokens(usage.used), tokens(max)),
            _ => tokens(usage.used),
        };
        let auto = (provider == ProviderId::Claude).then(|| chat_store::notes::NoteSettings::read(&self.vault).auto_compact).flatten();
        let about = match auto {
            Some(size) => format!("{agent} compacts the conversation by itself at {} tokens.", tokens(size)),
            None => format!("{agent} compacts the conversation by itself when the window fills."),
        };
        let unavailable = if record.messages.is_empty() || record.meta.provider_thread_id.is_none() {
            Some("Start a conversation before compacting it.")
        } else if record.meta.queued.iter().any(|q| q.compact) {
            Some("Compaction is queued.")
        } else {
            None
        };
        let secondary = pal.document_secondary;
        let row = |label: &str, value: String| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .text_style(::ui::Type::Caption)
                .child(div().text_color(secondary).child(label.to_owned()))
                .child(div().font_weight(FontWeight::MEDIUM).tabular_nums().text_color(secondary).child(value))
        };
        let panel = ::ui::floating_surface(&pal)
            .id("chat-meter-popover")
            .w(px(256.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_style(::ui::Type::Small)
            .occlude()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.meter_hover(*hovered, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(pal.muted_foreground).child("Context window"))
                    .child(div().text_style(::ui::Type::Caption).tabular_nums().text_color(secondary).child(numbers)),
            )
            .when_some(share, |d, share| d.child(bar(share, pal)))
            .when_some(usage.total.filter(|t| *t > 0), |d, total| d.child(row("Total processed", tokens(total))))
            .child(div().mt(px(2.)).text_style(::ui::Type::Caption).font_weight(FontWeight::MEDIUM).text_color(secondary).child(about))
            .child(
                ::ui::Button::new("chat-meter-compact")
                    .icon("minimize-2")
                    .label(if busy { "Compact after this reply" } else { "Compact context" })
                    .outline()
                    .xsmall()
                    .w_full()
                    .mt(px(2.))
                    .disabled(unavailable.is_some())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.compact(cx))),
            )
            .when_some(unavailable, |d, reason| d.child(div().text_style(::ui::Type::Caption).text_color(secondary).child(reason)))
            // The provider's usage limits (`limits`).
            .children(self.limit_rows(pal, cx));
        Some(panel.into_any_element())
    }

    /// /usage: the provider's rate-limit windows (`UsageBanner`).
    pub(super) fn render_usage_banner(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let state = self.hub.read(cx).service.limits.clone()?;
        let provider = match &state {
            LimitsState::Loading(p) | LimitsState::Ready(p, _) | LimitsState::Failed(p, _) => *p,
        };
        let agent = provider.name();
        let plan = match &state {
            LimitsState::Ready(_, limits) => limits.plan.clone().map(|p| {
                let mut chars = p.chars();
                format!("{} plan", chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default())
            }),
            _ => None,
        };
        let mut body = div().flex().flex_col().gap(px(8.)).pt(px(2.));
        match state {
            LimitsState::Loading(_) => body = body.child(div().text_color(pal.muted_foreground).child(format!("Asking {agent}…"))),
            LimitsState::Failed(_, message) => body = body.child(div().text_color(pal.danger).child(message)),
            LimitsState::Ready(_, limits) => {
                if limits.windows.is_empty() {
                    body = body.child(
                        div().text_color(pal.muted_foreground).child(format!("{agent} reported no limit windows for this account.")),
                    );
                }
                for window in &limits.windows {
                    let resets = window.resets_at.map(|at| format!(" · {}", resets(at, limits.checked_at))).unwrap_or_default();
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div().flex().justify_between().child(div().text_color(pal.foreground).child(window_name(window))).child(
                                    div()
                                        .text_color(pal.muted_foreground)
                                        .tabular_nums()
                                        .child(format!("{}% used{resets}", window.used_percent.round())),
                                ),
                            )
                            .child(bar((window.used_percent / 100.) as f32, pal)),
                    );
                }
                if limits.reached {
                    body = body.child(
                        div()
                            .text_color(pal.danger)
                            .child(format!("You’ve reached a limit; {agent} will refuse new messages until it resets.")),
                    );
                }
                if let Some(credits) = limits.reset_credits {
                    body = body.child(
                        div()
                            .text_color(pal.muted_foreground)
                            .child(format!("{credits} free limit {} available in {agent}.", if credits == 1 { "reset" } else { "resets" })),
                    );
                }
            }
        }
        Some(
            ::ui::Banner::new("chat-usage")
                .icon(::ui::Icon::new("gauge").size_px(px(12.)).color(pal.muted_foreground))
                .content(div().font_weight(FontWeight::MEDIUM).child("Usage limits"))
                .when_some(plan, |b, plan| b.content(div().text_color(pal.muted_foreground).child(plan)))
                .action(
                    div()
                        .relative()
                        .child(
                            ::ui::Button::new("chat-usage-page")
                                .label("Usage page")
                                .ghost()
                                .xsmall()
                                .tooltip_with(::ui::Tip::new("Cost, tokens and limits, by model and by chat").shortcut("⌥⌘U"))
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_usage(window, cx))),
                        )
                        .child(super::probe::probe("chat-usage-page")),
                )
                .action(::ui::Button::new("chat-usage-refresh").icon("rotate-cw").ghost().xsmall().tooltip("Check again").on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.hub.update(cx, |hub, cx| {
                            hub.service.ask_limits(provider);
                            cx.notify();
                        });
                    }),
                ))
                .on_dismiss(
                    "Close",
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.hub.update(cx, |hub, cx| {
                            hub.service.dismiss_limits();
                            cx.notify();
                        });
                    }),
                )
                .body(body),
        )
    }
}

/// `windowName`: 5-hour limit, Weekly limit, 3-day limit.
fn window_name(window: &UsageWindow) -> String {
    match window.minutes {
        None | Some(0) => "Usage".into(),
        Some(10_080) => "Weekly limit".into(),
        Some(m) if m < 24 * 60 => format!("{}-hour limit", (m as f64 / 60.).round()),
        Some(m) => format!("{}-day limit", (m as f64 / (24. * 60.)).round()),
    }
}

/// `resets`: in 12 min, in 3 h, in 2 days.
fn resets(at: Millis, now: Millis) -> String {
    let minutes = ((at - now) as f64 / 60_000.).round().max(0.) as i64;
    if minutes < 60 {
        format!("resets in {minutes} min")
    } else if minutes < 24 * 60 {
        format!("resets in {} h", (minutes as f64 / 60.).round())
    } else {
        let days = (minutes as f64 / (24. * 60.)).round() as i64;
        format!("resets in {days} {}", if days == 1 { "day" } else { "days" })
    }
}
