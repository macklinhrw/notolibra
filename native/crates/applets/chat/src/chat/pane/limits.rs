//! Usage limits in the pane (T3 Code's composer usage display and
//! `UsageLimitRecoveryBanner.tsx` at `125b619`, behaviour only):
//!
//! - **Indicator:** beside the context meter, a small gauge and the fullest
//!   window's share once a limit of the chat's provider nears (80%, or
//!   Claude's own warning), in the warning colour, the danger colour when
//!   reached; hovered, every window and when it resets.
//! - **In the meter's popover:** the provider's windows under the context
//!   window's numbers.
//! - **Banner:** a turn a limit stopped shows "Usage limit reached" and when
//!   it resets, with Resume at reset (Cancel auto-resume) and Snooze until
//!   reset (Wake now), as T3's banner does. It takes the error banner's
//!   place for that chat.

use super::*;
use chat_model::limits::{AccountLimits, Level, LimitWindow};

fn window_line(window: &LimitWindow, now: Millis) -> String {
    let used = window.used_now(now).round();
    match window.resets_at.filter(|at| *at > now) {
        Some(at) => format!("{}: {used}% used · {}", window.label(), chat_model::limits::resets_in(at, now).to_lowercase()),
        None => format!("{}: {used}% used", window.label()),
    }
}

/// "15:42", or "Tue 15:42" past today.
/// The reset's time, as Settings → Chat's Time format writes it, with the
/// time zone (T3 `689bdb82e`, `a27b24616`).
fn clock(at: Millis, now: Millis, hours24: bool) -> String {
    use chrono::TimeZone as _;
    let same_day = chat_model::note::local_date(at) == chat_model::note::local_date(now);
    let zone = chrono::Local.timestamp_millis_opt(at).single().map(|d| d.format("%Z").to_string()).unwrap_or_default();
    // chrono names a local zone by its offset: "UTC-08:00".
    let zone = if zone.is_empty() {
        String::new()
    } else if zone.starts_with(['+', '-']) {
        format!(" UTC{zone}")
    } else {
        format!(" {zone}")
    };
    let time = format!("{}{zone}", super::select::clock(at, hours24));
    if same_day {
        time
    } else {
        use chrono::TimeZone as _;
        let day = chrono::Local.timestamp_millis_opt(at).single().map(|d| d.format("%a").to_string()).unwrap_or_default();
        format!("{day} {time}")
    }
}

impl ChatPane {
    fn account_limits(&self, cx: &App) -> Option<(ProviderId, AccountLimits)> {
        let provider = self.settings(cx).provider();
        let limits = self.hub.read(cx).service.engine().limits(provider)?.clone();
        Some((provider, limits))
    }

    /// The gauge beside the meter, while a limit nears or is reached.
    pub(super) fn render_limit_indicator(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (provider, limits) = self.account_limits(cx)?;
        let now = now_ms();
        let level = limits.level(now);
        if level == Level::Fine {
            return None;
        }
        let color = if level == Level::Reached { pal.danger } else { pal.warning };
        let used = limits.fullest(now).map(|w| w.used_now(now).round() as i64);
        let label = match (level, used) {
            (Level::Reached, _) => "Limit".to_owned(),
            (_, Some(used)) => format!("{used}%"),
            _ => "Near".to_owned(),
        };
        let mut tip = vec![format!("{} usage limits", provider.name())];
        tip.extend(limits.windows.iter().map(|w| window_line(w, now)));
        if level == Level::Reached {
            tip.push("Reached: new messages wait until it resets.".into());
        } else if limits.warning {
            tip.push(format!("{} says you're nearing a limit.", provider.name()));
        }
        let tip = tip.join("\n");
        Some(
            div()
                .id("chat-limit-indicator")
                .flex()
                .items_center()
                .gap(px(3.))
                .h(px(24.))
                .px(px(5.))
                .rounded(px(6.))
                .text_style(::ui::Type::Caption)
                .font_weight(FontWeight::MEDIUM)
                .tabular_nums()
                .text_color(color)
                .child(::ui::Icon::new("gauge").size_px(px(13.)).color(color))
                .child(label)
                .relative()
                .child(probe::probe("chat-limit-indicator"))
                .tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx))
                .into_any_element(),
        )
    }

    /// The provider's windows, for the meter's popover.
    pub(super) fn limit_rows(&self, pal: ::ui::Colors, cx: &App) -> Option<AnyElement> {
        let (provider, limits) = self.account_limits(cx)?;
        if limits.windows.is_empty() {
            return None;
        }
        let now = now_ms();
        let mut rows = div().flex().flex_col().gap(px(6.)).pt(px(4.)).border_t_1().border_color(pal.border.opacity(0.6)).child(
            div().font_weight(FontWeight::MEDIUM).text_color(pal.muted_foreground).child(format!("{} usage limits", provider.name())),
        );
        for window in &limits.windows {
            let used = window.used_now(now);
            let color = if used >= 100. {
                pal.danger
            } else if used >= chat_model::limits::WARN_PERCENT {
                pal.warning
            } else {
                pal.muted_foreground.opacity(0.72)
            };
            let resets =
                window.resets_at.filter(|at| *at > now).map(|at| chat_model::limits::resets_in(at, now).to_lowercase()).unwrap_or_default();
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .gap(px(8.))
                            .text_style(::ui::Type::Caption)
                            .child(div().text_color(pal.document_secondary).child(window.label()))
                            .child(div().tabular_nums().text_color(pal.document_secondary).child(if resets.is_empty() {
                                format!("{}%", used.round())
                            } else {
                                format!("{}% · {resets}", used.round())
                            })),
                    )
                    .child(
                        div()
                            .h(px(4.))
                            .w_full()
                            .overflow_hidden()
                            .rounded_full()
                            .bg(pal.muted_foreground.opacity(0.14))
                            .child(div().h_full().rounded_full().w(relative((used / 100.).clamp(0., 1.) as f32)).bg(color)),
                    ),
            );
        }
        Some(rows.into_any_element())
    }

    /// A turn stopped by a usage limit, for the chat shown.
    fn shown_stop(&self, cx: &App) -> Option<chat_model::limits::UsageLimitStop> {
        let thread = self.thread.as_ref()?;
        let record = self.record(cx)?;
        if record.meta.status.busy() {
            return None;
        }
        self.hub.read(cx).service.engine().limit_stop(thread)
    }

    /// Whether the limit banner shows (it replaces the error banner).
    pub(super) fn limit_banner_shown(&self, cx: &App) -> bool {
        self.shown_stop(cx).is_some()
    }

    pub fn limit_banner_for_test(&self, cx: &App) -> bool {
        self.limit_banner_shown(cx)
    }

    /// "Usage limit reached": when it resets, Resume at reset and Snooze until reset.
    pub(super) fn render_limit_banner(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let stop = self.shown_stop(cx)?;
        let thread = self.thread.clone()?;
        let now = now_ms();
        let passed = stop.resets_at.is_some_and(|at| at <= now);
        let description = match stop.resets_at {
            Some(at) if at > now => format!(
                "Resets at {} ({}).",
                clock(at, now, super::select::hours24(cx)),
                chat_model::limits::resets_in(at, now).to_lowercase()
            ),
            Some(_) => "It has reset. Send again to carry on.".to_owned(),
            None => "Reset time unavailable; send again once it resets.".to_owned(),
        };
        let mut status = Vec::new();
        if stop.resume {
            status.push("Continues by itself when it resets.");
        }
        if stop.snooze {
            status.push("Snoozed in Settled until then.");
        }
        let content = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .min_w_0()
            .child(div().font_weight(FontWeight::MEDIUM).text_color(pal.foreground).child("Usage limit reached"))
            .child(
                div()
                    .text_style(::ui::Type::Caption)
                    .text_color(pal.muted_foreground)
                    .child(format!("{} {description}", stop.message.trim_end_matches('.').to_owned() + ".")),
            )
            .when(!status.is_empty(), |d| {
                d.child(div().text_style(::ui::Type::Caption).text_color(pal.document_secondary).child(status.join(" ")))
            });
        let mut banner = ::ui::Banner::new("chat-limit")
            .tone(::ui::Tone::Warning)
            .icon(::ui::Icon::new("gauge").size_px(px(13.)).color(pal.warning))
            .content(content);
        if stop.schedulable() {
            let (resume, snooze) = (thread.clone(), thread);
            let resumed = stop.resume;
            let snoozed = stop.snooze && !passed;
            banner = banner
                .action(
                    div().relative().child(probe::probe("chat-limit-resume")).child(
                        ::ui::Button::new("chat-limit-resume")
                            .label(if resumed { "Cancel auto-resume" } else { "Resume at reset" })
                            .outline()
                            .xsmall()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let update = this.hub.update(cx, |hub, cx| {
                                    hub.command(Command::LimitRecovery { thread: resume.clone(), resume: Some(!resumed), snooze: None }, cx)
                                });
                                this.error = update.errors.last().cloned();
                                cx.notify();
                            })),
                    ),
                )
                .action(
                    div().relative().child(probe::probe("chat-limit-snooze")).child(
                        ::ui::Button::new("chat-limit-snooze")
                            .label(if snoozed { "Wake now" } else { "Snooze until reset" })
                            .ghost()
                            .xsmall()
                            .disabled(!snoozed && passed)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let update = this.hub.update(cx, |hub, cx| {
                                    hub.command(Command::LimitRecovery { thread: snooze.clone(), resume: None, snooze: Some(!snoozed) }, cx)
                                });
                                this.error = update.errors.last().cloned();
                                cx.notify();
                            })),
                    ),
                );
        }
        Some(banner)
    }
}
