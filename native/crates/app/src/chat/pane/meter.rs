//! The context meter, compaction and usage (`ComposerExtras.tsx`,
//! `ChatCards.tsx`'s ResumeBanner; after T3 Code's
//! ContextWindowMeter, resume banner and
//! usage-limits banner, upstream ff1db03 and 5cc99e1, MIT).
//!
//! - **Meter:** a ring beside Send; on click the numbers, the auto-compact
//!   size and Compact context. Claude's count is its own
//!   (`get_context_usage`), Codex's `thread/tokenUsage/updated`.
//! - **Resume with less context:** a long Claude chat (100k tokens) left
//!   for 70 minutes offers to compact first (its prompt cache is gone).
//! - **/usage:** the provider's rate-limit windows above the composer.

use super::{ChatPane, Pal};
use crate::icons;
use chat_model::*;
use chat_runtime::LimitsState;
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::collections::HashMap;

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

/// Resume compaction is offered once a Claude chat is this full and has been idle this long.
const RESUME_TOKENS: i64 = 100_000;
const RESUME_IDLE: i64 = 70 * 60_000;

#[derive(Default)]
pub struct MeterState {
    pub open: bool,
}

/// Choices about the resume banner, kept beside the chats (Electron kept them in localStorage).
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct ResumeChoices {
    #[serde(default)]
    never: bool,
    /// Per chat: the usage reading whose history was kept.
    #[serde(default)]
    kept: HashMap<String, Millis>,
}

fn choices_file() -> std::path::PathBuf {
    crate::chat::store_root().join("chat-resume.json")
}

fn read_choices() -> ResumeChoices {
    std::fs::read(choices_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_choices(choices: &ResumeChoices) {
    let file = choices_file();
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    let _ = std::fs::write(file, serde_json::to_vec(choices).unwrap_or_default());
}

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

fn tone(share: f32, pal: Pal) -> Hsla {
    if share >= 0.9 {
        pal.danger
    } else if share >= 0.7 {
        pal.warning
    } else {
        pal.accent
    }
}

fn bar(share: f32, pal: Pal) -> Div {
    div().h(px(6.)).w_full().rounded_full().bg(pal.hover).child(div().h_full().rounded_full().w(relative(share.clamp(0., 1.))).bg(tone(share, pal)))
}

fn small_button(id: impl Into<ElementId>, label: &str, primary: bool, pal: Pal) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(10.))
        .py(px(4.))
        .rounded(px(6.))
        .border_1()
        .text_size(px(12.))
        .cursor_pointer()
        .when(primary, |d| d.bg(pal.accent).border_color(pal.accent).text_color(pal.accent_ink))
        .when(!primary, |d| d.bg(pal.surface).border_color(pal.control_border).text_color(pal.text).hover(move |s| s.bg(pal.hover)))
        .child(label.to_owned())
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
        cx.notify();
    }

    /// The ring beside Send (`ContextMeter`); nothing until a reading arrives.
    pub(super) fn render_meter(&self, pal: Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        let usage = self.record(cx)?.meta.usage.clone()?;
        let share = usage.max.map(|max| (usage.used as f32 / max as f32).min(1.));
        Some(
            div()
                .id("chat-context-meter")
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .child(div().size(px(18.)).child(crate::organize::ui::ring(18., 2., 2.2, share.unwrap_or(0.), pal.border, tone(share.unwrap_or(0.), pal))))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_meter(cx)))
                .into_any_element(),
        )
    }

    /// The meter's popover: the numbers, when Claude compacts by itself, and Compact context.
    pub(super) fn render_meter_popover(&self, pal: Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.meter.open {
            return None;
        }
        let record = self.record(cx)?;
        let usage = record.meta.usage.clone()?;
        let provider = record.provider();
        let agent = provider.name();
        let busy = record.meta.status.busy();
        let share = usage.max.map(|max| (usage.used as f32 / max as f32).min(1.));
        let numbers = format!("{}{}{}", share.map(|s| format!("{}% · ", (s * 100.).round())).unwrap_or_default(), tokens(usage.used), usage.max.map(|m| format!("/{}", tokens(m))).unwrap_or_default());
        let auto = (provider == ProviderId::Claude).then(|| chat_store::notes::NoteSettings::read(&self.vault).auto_compact).flatten();
        let about = match auto {
            Some(size) => format!("{agent} compacts the conversation by itself at {} tokens. Compact now to start the next message with room to spare.", tokens(size)),
            None => format!("{agent} compacts the conversation by itself when the window fills. Compact now to start the next message with room to spare."),
        };
        let unavailable = if record.messages.is_empty() || record.meta.provider_thread_id.is_none() {
            Some("Start a conversation before compacting it.")
        } else if record.meta.queued.iter().any(|q| q.compact) {
            Some("Compaction is queued.")
        } else {
            None
        };
        let mut panel = div()
            .id("chat-meter-popover")
            .w(px(280.))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(pal.border)
            .bg(pal.pane)
            .shadow_lg()
            .text_size(px(12.5))
            .occlude()
            .child(div().flex().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).text_color(pal.text).child("Context window")).child(div().text_color(pal.muted).child(numbers)));
        if let Some(share) = share {
            panel = panel.child(bar(share, pal));
        }
        if let Some(total) = usage.total {
            panel = panel.child(div().flex().justify_between().text_color(pal.muted).child("Total processed").child(tokens(total)));
        }
        panel = panel.child(div().text_color(pal.muted).child(about));
        let label = if busy { "Compact after this reply" } else { "Compact context" };
        panel = panel.child(
            div().flex().child(
                small_button("chat-meter-compact", label, false, pal)
                    .when(unavailable.is_some(), |d| d.opacity(0.5))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if unavailable.is_none() {
                            this.compact(cx);
                        }
                    })),
            ),
        );
        if let Some(reason) = unavailable {
            panel = panel.child(div().text_size(px(12.)).text_color(pal.muted).child(reason));
        }
        Some(panel.into_any_element())
    }

    /// Whether the resume banner is due (Claude; 100k tokens; 70 minutes idle; not dismissed).
    pub fn resume_offered(&self, cx: &App) -> bool {
        let Some(record) = self.record(cx) else { return false };
        let Some(usage) = record.meta.usage.as_ref() else { return false };
        if record.provider() != ProviderId::Claude || record.meta.status.busy() || usage.used < RESUME_TOKENS || now_ms() - usage.at < RESUME_IDLE {
            return false;
        }
        let choices = read_choices();
        !choices.never && choices.kept.get(&record.meta.id).is_none_or(|kept| *kept < usage.at)
    }

    fn keep_history(&mut self, never: bool, cx: &mut Context<Self>) {
        let Some((id, at)) = self.record(cx).and_then(|r| Some((r.meta.id.clone(), r.meta.usage.as_ref()?.at))) else { return };
        let mut choices = read_choices();
        choices.kept.insert(id, at);
        choices.never |= never;
        write_choices(&choices);
        cx.notify();
    }

    /// "Resume with less context" (Claude's prompt cache has expired by now).
    pub(super) fn render_resume_banner(&self, pal: Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.resume_offered(cx) {
            return None;
        }
        let used = self.record(cx)?.meta.usage.as_ref()?.used;
        Some(
            banner(pal)
                .id("chat-resume")
                .child(div().flex().items_center().gap(px(8.)).child(icons::icon("minimize-2", 15., pal.muted)).child(div().font_weight(FontWeight::SEMIBOLD).text_color(pal.text).child("Resume with less context")))
                .child(div().mt(px(4.)).text_color(pal.muted).child(format!(
                    "{}k tokens from earlier. Compacting first summarizes them, so your next message starts faster and uses less of your limits.",
                    (used as f64 / 1000.).round()
                )))
                .child(
                    div()
                        .mt(px(8.))
                        .flex()
                        .gap(px(6.))
                        .child(small_button("chat-resume-compact", "Compact", true, pal).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.keep_history(false, cx);
                            this.compact(cx);
                        })))
                        .child(small_button("chat-resume-keep", "Keep full history", false, pal).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_history(false, cx))))
                        .child(small_button("chat-resume-never", "Don’t ask again", false, pal).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_history(true, cx)))),
                )
                .into_any_element(),
        )
    }

    /// /usage: the provider's rate-limit windows (`UsageBanner`).
    pub(super) fn render_usage_banner(&self, pal: Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.hub.read(cx).service.limits.clone()?;
        let provider = match &state {
            LimitsState::Loading(p) | LimitsState::Ready(p, _) | LimitsState::Failed(p, _) => *p,
        };
        let agent = provider.name();
        let button = |id: &'static str, icon: &str| {
            div().id(id).flex().items_center().justify_center().size(px(24.)).rounded(px(6.)).cursor_pointer().hover(move |s| s.bg(pal.hover)).child(icons::icon(icon, 14., pal.muted))
        };
        let plan = match &state {
            LimitsState::Ready(_, limits) => limits.plan.clone().map(|p| {
                let mut chars = p.chars();
                format!("{} plan", chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default())
            }),
            _ => None,
        };
        let mut card = banner(pal).id("chat-usage").child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icons::icon("gauge", 15., pal.muted))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(pal.text).child("Usage limits"))
                .when_some(plan, |d, plan| d.child(div().text_size(px(12.)).text_color(pal.muted).child(plan)))
                .child(div().flex_1())
                .child(button("chat-usage-refresh", "rotate-cw").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.hub.update(cx, |hub, cx| {
                        hub.service.ask_limits(provider);
                        cx.notify();
                    });
                })))
                .child(button("chat-usage-dismiss", "x").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.hub.update(cx, |hub, cx| {
                        hub.service.dismiss_limits();
                        cx.notify();
                    });
                }))),
        );
        match state {
            LimitsState::Loading(_) => card = card.child(div().mt(px(6.)).text_color(pal.muted).child(format!("Asking {agent}…"))),
            LimitsState::Failed(_, message) => card = card.child(div().mt(px(6.)).text_color(pal.danger).child(message)),
            LimitsState::Ready(_, limits) => {
                if limits.windows.is_empty() {
                    card = card.child(div().mt(px(6.)).text_color(pal.muted).child(format!("{agent} reported no limit windows for this account.")));
                }
                for window in &limits.windows {
                    let resets = window.resets_at.map(|at| format!(" · {}", resets(at, limits.checked_at))).unwrap_or_default();
                    card = card.child(
                        div()
                            .mt(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().flex().justify_between().text_size(px(12.)).child(div().text_color(pal.text).child(window_name(window))).child(div().text_color(pal.muted).child(format!("{}% used{resets}", window.used_percent.round()))))
                            .child(bar((window.used_percent / 100.) as f32, pal)),
                    );
                }
                if limits.reached {
                    card = card.child(div().mt(px(6.)).text_color(pal.danger).child(format!("You’ve reached a limit; {agent} will refuse new messages until it resets.")));
                }
                if let Some(credits) = limits.reset_credits {
                    card = card.child(div().mt(px(6.)).text_size(px(12.)).text_color(pal.muted).child(format!("{credits} free limit {} available in {agent}.", if credits == 1 { "reset" } else { "resets" })));
                }
            }
        }
        Some(card.into_any_element())
    }
}

fn banner(pal: Pal) -> Div {
    div().mb(px(8.)).px(px(12.)).py(px(10.)).rounded(px(12.)).border_1().border_color(pal.border).bg(pal.pane).text_size(px(13.))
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
