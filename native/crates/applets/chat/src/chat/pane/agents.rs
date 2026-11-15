//! Subagents and background work in the chat (T3 Code's orchestration at
//! upstream 3b95e7831), so nothing an agent is doing stays hidden:
//!
//! - **Timeline** (`SubagentTimelineLink`): the call that launched an agent
//!   shows as the agent: its status, title, latest progress or result and
//!   how long it ran; a click opens its chat.
//! - **Background work** (`status`, T3's `backgroundWorkNowItem`): a line
//!   at the end of the timeline while agents or commands run on beside the
//!   chat ("Running: npm test", "Waiting on 2 subagents and 1 command" once
//!   the reply has ended), with the newest thing an agent reported, each
//!   agent a link to its chat, Open and Stop (a banner on the composer until
//!   October 28, 2026).
//! - **Details card** (`ThreadDetailsCard`, `ThreadRelationshipsPanel`): the
//!   header's details button shows a card at the top right with the chat's
//!   lineage ("Lineage · 2 running": its parent, its forks, its agents, the
//!   finished ones folded under "Previous agents") and its background work,
//!   each with its time and a Stop.
//! - **An agent's chat** (`ProviderSubagentBar`): its conversation, read
//!   only; in the composer's place a bar with its model and status, "Runs on
//!   its own" and Open parent.

use super::*;

/// What the details card shows: open (pane state `detailsOpen`), and the
/// finished agents' fold.
#[derive(Default)]
pub(super) struct Details {
    pub open: bool,
    previous_open: bool,
}

/// `formatElapsedSeconds`: 45s, 3m 05s, 1h 02m.
pub fn elapsed(ms: Millis) -> String {
    let seconds = (ms.max(0) / 1000) as i64;
    let minutes = seconds / 60;
    if minutes == 0 {
        return format!("{seconds}s");
    }
    let hours = minutes / 60;
    if hours == 0 {
        return format!("{minutes}m {:02}s", seconds % 60);
    }
    format!("{hours}h {:02}m", minutes % 60)
}

/// `formatCompactElapsedSeconds`: 45s, 3m, 1.5h.
pub fn compact_elapsed(ms: Millis) -> String {
    let seconds = (ms.max(0) / 1000) as i64;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    if minutes >= 600 {
        return format!("{}h", minutes / 60);
    }
    format!("{}h", (minutes as f64 / 6.).floor() / 10.)
}

fn status_color(status: SubagentStatus, pal: &::ui::Colors) -> Hsla {
    match status {
        SubagentStatus::Pending | SubagentStatus::Running | SubagentStatus::Waiting => pal.info,
        SubagentStatus::Completed => pal.success,
        SubagentStatus::Failed => pal.danger,
        SubagentStatus::Stopped => pal.muted_foreground,
    }
}

/// An agent's avatar: its provider's mark in a disc, a dot for its status.
fn avatar(provider: ProviderId, status: SubagentStatus, pal: &::ui::Colors) -> Div {
    div()
        .relative()
        .flex_none()
        .size(px(24.))
        .rounded_full()
        .bg(pal.foreground.opacity(0.06))
        .flex()
        .items_center()
        .justify_center()
        .child(super::super::model_picker::provider_icon(provider, 13., pal.muted_foreground))
        .child(
            div()
                .absolute()
                .right(px(-1.))
                .bottom(px(-1.))
                .size(px(9.))
                .rounded_full()
                .border_2()
                .border_color(pal.document)
                .bg(status_color(status, pal)),
        )
}

/// What an agent's row says under its title: its progress while it works, its result after.
/// With `hide_result` (Learn's chats, where results can give answers away) only its progress while it works.
fn detail(agent: &Subagent, hide_result: bool) -> Option<String> {
    let text = if hide_result {
        agent.progress.clone().filter(|_| agent.status.active())
    } else if agent.status.active() {
        agent.progress.clone().or(agent.result.clone())
    } else {
        agent.result.clone().or(agent.progress.clone())
    };
    text.map(|t| chat_model::lifecycle::preview_text(&t)).filter(|t| !t.is_empty())
}

/// The work a chat waits on (T3's `presentPendingBackgroundWork`): its
/// background tasks, and agents running on beside it.
pub struct Pending {
    pub id: String,
    pub kind: TaskKind,
    pub label: String,
    pub child: Option<String>,
}

pub fn pending_work(state: &chat_model::ThreadState) -> Vec<Pending> {
    let agents = &state.record.meta.subagents;
    let mut items: Vec<Pending> = state
        .background
        .iter()
        .map(|task| {
            let agent = agents.iter().find(|a| a.id == task.id);
            Pending {
                id: task.id.clone(),
                kind: task.kind,
                label: agent.map(|a| a.title.clone()).unwrap_or_else(|| task.description.clone()),
                child: agent.and_then(|a| a.child.clone()),
            }
        })
        .collect();
    for agent in agents.iter().filter(|a| a.status.active() && a.background) {
        if !items.iter().any(|i| i.id == agent.id) {
            items.push(Pending { id: agent.id.clone(), kind: agent.kind, label: agent.title.clone(), child: agent.child.clone() });
        }
    }
    items.sort_by_key(|i| i.kind.order());
    items
}

/// The banner's title: "Running: npm test", "Waiting on a subagent",
/// "Waiting on 2 subagents and 1 command".
pub fn pending_title(items: &[Pending], waiting: bool) -> String {
    if let [only] = items {
        let (noun, _) = only.kind.nouns();
        let named = !only.label.trim().is_empty() && only.label != noun;
        return match (waiting, named) {
            (true, true) if only.kind == TaskKind::Monitor => only.label.clone(),
            (true, true) => format!("Waiting on {}", only.label),
            (true, false) => format!("Waiting on a {noun}"),
            (false, true) => format!("Running: {}", only.label),
            (false, false) => format!("Running a {noun}"),
        };
    }
    let mut counts: Vec<(TaskKind, usize)> = Vec::new();
    for item in items {
        let kind = if item.kind == TaskKind::Workflow { TaskKind::Agent } else { item.kind };
        match counts.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((kind, 1)),
        }
    }
    let parts: Vec<String> = counts
        .iter()
        .map(|(kind, n)| {
            let (one, many) = kind.nouns();
            format!("{n} {}", if *n == 1 { one } else { many })
        })
        .collect();
    let joined = match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => parts.join(""),
    };
    format!("{} {joined}", if waiting { "Waiting on" } else { "Running" })
}

impl ChatPane {
    fn engine_state<'a>(&self, cx: &'a App) -> Option<&'a chat_model::ThreadState> {
        self.hub.read(cx).service.engine().thread(self.thread.as_ref()?)
    }

    /// Opens a related chat (an agent's, its parent, a fork) in this pane.
    pub fn open_related(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.open_thread(Some(id), cx);
    }

    pub fn stop_agent(&mut self, task: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::StopTask { thread, task: task.to_owned() }, cx));
        self.error = update.errors.last().cloned();
        cx.notify();
    }

    pub fn stop_background(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let agents: Vec<String> = self
            .engine_state(cx)
            .map(|s| pending_work(s).into_iter().filter(|p| !s.background.iter().any(|b| b.id == p.id)).map(|p| p.id).collect())
            .unwrap_or_default();
        self.hub.update(cx, |hub, cx| {
            hub.command(Command::StopBackground { thread: thread.clone() }, cx);
            for task in agents {
                hub.command(Command::StopTask { thread: thread.clone(), task }, cx);
            }
        });
        cx.notify();
    }

    /// Something of this chat runs on (agents, background work): times count up.
    pub(super) fn agents_live(&self, cx: &App) -> bool {
        self.engine_state(cx).is_some_and(|s| !s.background.is_empty() || s.record.meta.subagents.iter().any(|a| a.status.active()))
    }

    /// Timeline rows whose agents are still working (their times change).
    pub(super) fn live_agent_rows(&self, cx: &App) -> Vec<usize> {
        let Some(record) = self.record(cx) else { return Vec::new() };
        let calls: Vec<&str> = record
            .meta
            .subagents
            .iter()
            .filter(|a| a.status.active())
            .flat_map(|a| a.tool_use.iter().chain(&a.earlier_tool_uses).map(String::as_str))
            .collect();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row, Row::Work(ids, _) if ids.iter().any(|id| calls.contains(&id.as_str()))))
            .map(|(i, _)| i)
            .collect()
    }

    /// The agents a timeline step launched, drawn as agents (or `None`: it launched none).
    pub(super) fn subagent_rows(&self, activity: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let record = self.record(cx)?;
        let agents: Vec<Subagent> = record.meta.subagents.iter().filter(|a| a.launched_by(activity)).cloned().collect();
        if agents.is_empty() {
            return None;
        }
        let provider = record.provider();
        let mut rows = div().flex().flex_col().gap(px(1.));
        for agent in &agents {
            rows = rows.child(self.subagent_row(agent, provider, pal, cx));
        }
        Some(rows.into_any_element())
    }

    /// One agent in the timeline (T3's `SubagentTimelineLink`).
    fn subagent_row(&self, agent: &Subagent, provider: ProviderId, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let detail = detail(agent, self.hide_reports);
        let failed = agent.status == SubagentStatus::Failed;
        let label = agent.status.label();
        let muted = if failed { pal.danger } else { pal.muted_foreground };
        let time = elapsed(agent.elapsed(now_ms()));
        let row = div()
            .id(SharedString::from(format!("chat-agent-{}", agent.id)))
            .flex()
            .items_center()
            .gap(px(10.))
            .w_full()
            .min_w_0()
            .px(px(8.))
            .py(px(6.))
            .rounded(px(6.))
            .child(avatar(provider, agent.status, &pal))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .text_style(::ui::Type::Small)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.document_foreground)
                                    .child(agent.title.clone()),
                            )
                            .when(detail.is_some() && agent.status != SubagentStatus::Completed, |d| {
                                d.child(div().flex_none().text_style(::ui::Type::Caption).text_color(muted).child(label))
                            }),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_style(::ui::Type::Caption)
                            .text_color(muted)
                            .child(detail.clone().unwrap_or_else(|| label.to_owned())),
                    ),
            )
            .child(div().flex_none().text_style(::ui::Type::Small).tabular_nums().text_color(pal.muted_foreground).child(time));
        let tip = agent_tip(agent, self.hide_reports);
        let row = row.tooltip(move |window, cx| tip.clone().build(window, cx));
        match agent.child.clone() {
            Some(child) => row
                .cursor_pointer()
                .hover(move |s| s.bg(pal.foreground.opacity(0.05)))
                .child(::ui::Icon::new("chevron-right").size_px(px(14.)).color(pal.muted_foreground.opacity(0.6)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_related(&child, cx)))
                .into_any_element(),
            None => row.into_any_element(),
        }
    }

    pub fn toggle_details(&mut self, cx: &mut Context<Self>) {
        self.details.open = !self.details.open;
        let mut state = Map::new();
        state.insert("detailsOpen".into(), if self.details.open { Value::Bool(true) } else { Value::Null });
        cx.emit(ChatEvent::State(state));
        cx.notify();
    }

    pub fn details_open(&self) -> bool {
        self.details.open
    }

    pub(super) fn restore_details(&mut self, state: &Map<String, Value>) {
        self.details.open = state.get("detailsOpen").and_then(Value::as_bool).unwrap_or(false);
    }

    /// The details card (T3's thread details, its Lineage section): the
    /// chat's parent and forks, its agents, its background work.
    pub(super) fn render_details_card(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.details.open {
            return None;
        }
        let state = self.engine_state(cx)?;
        let record = state.record.clone();
        // Background work that isn't an agent: commands, monitors.
        let others: Vec<Pending> = pending_work(state).into_iter().filter(|p| !p.kind.is_agent()).collect();
        let provider = record.provider();
        let summaries = self.hub.read(cx).service.summaries();
        let title_of = |id: &str| summaries.iter().find(|s| s.id == id).map(|s| s.title.clone());
        let now = now_ms();
        let running = record.meta.subagents.iter().filter(|a| a.status.active()).count();
        let (active, previous): (Vec<Subagent>, Vec<Subagent>) = record.meta.subagents.iter().cloned().partition(|a| a.status.active());
        let mut lineage = div().flex().flex_col();
        // Related chats: the parent agent, the chat this one was forked from, its forks.
        if let Some(parent) = &record.meta.subagent_of {
            let name = title_of(&parent.thread).unwrap_or_else(|| "Parent chat".into());
            lineage = lineage.child(self.relation_row(
                SharedString::from(format!("chat-details-parent-{}", parent.thread)),
                "corner-left-up",
                name,
                "Parent agent",
                parent.thread.clone(),
                pal,
                cx,
            ));
        }
        if let Some(fork) = &record.meta.forked_from {
            lineage = lineage.child(self.relation_row(
                SharedString::from(format!("chat-details-from-{}", fork.id)),
                "git-fork",
                fork.title.clone(),
                "Parent chat",
                fork.id.clone(),
                pal,
                cx,
            ));
        }
        // A chat another chat's agent started (`delegates`).
        if let Some(from) = record.meta.delegated_from() {
            let name = title_of(&from.thread).unwrap_or_else(|| "Parent chat".into());
            lineage = lineage.child(self.relation_row(
                SharedString::from(format!("chat-details-started-by-{}", from.thread)),
                "corner-left-up",
                name,
                "Started by",
                from.thread.clone(),
                pal,
                cx,
            ));
        }
        // A chat an agent started runs on its own provider.
        let provider_of = |agent: &Subagent| {
            if agent.is_chat() {
                agent.child.as_ref().and_then(|c| summaries.iter().find(|s| &s.id == c)).map_or(provider, |s| s.provider)
            } else {
                provider
            }
        };
        // Its forks; its side chats have their own section (`side_chats`).
        let sides = super::side_chats::side_chats();
        for fork in summaries.iter().filter(|s| s.forked_from.as_deref() == Some(record.meta.id.as_str()) && !sides.contains_key(&s.id)) {
            lineage = lineage.child(self.relation_row(
                SharedString::from(format!("chat-details-fork-{}", fork.id)),
                "git-fork",
                fork.title.clone(),
                "Fork",
                fork.id.clone(),
                pal,
                cx,
            ));
        }
        for agent in &active {
            lineage = lineage.child(self.agent_detail_row(agent, provider_of(agent), now, pal, cx));
        }
        if !previous.is_empty() {
            let open = self.details.previous_open;
            let header = div()
                .id("chat-details-previous")
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(8.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_style(::ui::Type::Small)
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.muted_foreground.opacity(0.7))
                .hover(move |s| s.text_color(pal.foreground.opacity(0.8)))
                .child(if open { "Previous agents".to_owned() } else { format!("Previous agents ({})", previous.len()) })
                .when(previous.iter().any(|a| a.status == SubagentStatus::Failed), |d| {
                    d.child(
                        div()
                            .text_style(::ui::Type::Caption)
                            .text_color(pal.danger)
                            .child(format!("{} failed", previous.iter().filter(|a| a.status == SubagentStatus::Failed).count())),
                    )
                })
                .child(div().flex_1().min_w(px(8.)).h(px(1.)).bg(pal.border.opacity(0.6)))
                .child(::ui::Icon::new(if open { "chevron-down" } else { "chevron-right" }).size_px(px(12.)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.details.previous_open = !open;
                    cx.notify();
                }));
            lineage = lineage.child(header);
            if open {
                for agent in previous.iter().rev() {
                    lineage = lineage.child(self.agent_detail_row(agent, provider_of(agent), now, pal, cx));
                }
            }
        }
        let has_lineage = record.meta.subagent_of.is_some()
            || record.meta.delegated_from().is_some()
            || record.meta.forked_from.is_some()
            || !record.meta.subagents.is_empty()
            || summaries.iter().any(|s| s.forked_from.as_deref() == Some(record.meta.id.as_str()));
        let section = |title: String, body: AnyElement| {
            div()
                .px(px(8.))
                .pt(px(8.))
                .pb(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_h(px(32.))
                        .px(px(6.))
                        .mb(px(4.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.muted_foreground)
                        .child(title),
                )
                .child(body)
        };
        // Which sections show (T3 `d7935f135`'s item chooser): the card's ⋯ menu.
        let hidden = details_hidden();
        let shows = |item: &str| !hidden.iter().any(|h| h == item);
        use ::ui::menu::DropdownMenu as _;
        let chooser = div().flex().justify_end().px(px(8.)).pt(px(6.)).child(
            ::ui::Button::new("chat-details-items").icon("ellipsis").ghost().xsmall().tooltip("Choose what the card shows").dropdown_menu(
                move |mut menu, _, _| {
                    let hidden = details_hidden();
                    for (item, label) in DETAILS_ITEMS {
                        let on = !hidden.iter().any(|h| h == item);
                        menu = menu.item(::ui::menu::PopupMenuItem::new(label).checked(on).on_click(move |_, _, cx| {
                            toggle_details_item(item);
                            cx.refresh_windows();
                        }));
                    }
                    menu
                },
            ),
        );
        let mut card = div().flex().flex_col().child(chooser);
        let lineage_title = if running > 0 { format!("Lineage · {running} running") } else { "Lineage".to_owned() };
        if shows("lineage") {
            card = card.child(section(
                lineage_title,
                if has_lineage {
                    lineage.into_any_element()
                } else {
                    div()
                        .px(px(10.))
                        .pb(px(4.))
                        .text_style(::ui::Type::Small)
                        .text_color(pal.muted_foreground)
                        .child("No agents or related chats yet. Agents this chat launches, and its forks, show here.")
                        .into_any_element()
                },
            ));
        }
        // Its side chats (`side_chats`).
        let side = self.side_chats_of_shown(cx);
        if shows("side") && !side.is_empty() {
            let mut rows = div().flex().flex_col();
            for (id, title) in side {
                rows = rows.child(self.relation_row(
                    SharedString::from(format!("chat-details-side-{id}")),
                    "messages-square",
                    title,
                    "Side chat",
                    id.clone(),
                    pal,
                    cx,
                ));
            }
            card = card.child(div().h(px(1.)).bg(pal.border.opacity(0.65))).child(section("Side chats".into(), rows.into_any_element()));
        }
        if shows("background") && !others.is_empty() {
            let mut rows = div().flex().flex_col();
            for item in others {
                let task = item.id.clone();
                let icon = match item.kind {
                    TaskKind::Command => "square-terminal",
                    TaskKind::Monitor => "activity",
                    _ => "loader-circle",
                };
                let group = SharedString::from(format!("chat-details-task-{}", item.id));
                rows = rows.child(
                    div()
                        .id(group.clone())
                        .group(group.clone())
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .hover(move |s| s.bg(pal.floating_hover()))
                        .child(::ui::Icon::new(icon).size_px(px(16.)).color(pal.muted_foreground))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.foreground.opacity(0.85))
                                .child(item.label.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(pal.info)
                                .group_hover(group.clone(), |s| s.opacity(0.))
                                .child("Running"),
                        )
                        .child(
                            div().absolute().right(px(4.)).opacity(0.).group_hover(group, |s| s.opacity(1.)).child(
                                ::ui::Button::new(SharedString::from(format!("chat-details-stop-{}", item.id)))
                                    .icon("square")
                                    .ghost()
                                    .xsmall()
                                    .tooltip("Stop it")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.stop_agent(&task, cx))),
                            ),
                        ),
                );
            }
            // A rule, not a bordered box, as Schedules below: a box's square
            // foot reached into the card's rounded corners (corner guard).
            card = card.child(div().h(px(1.)).bg(pal.border.opacity(0.65))).child(section("Background".into(), rows.into_any_element()));
        }
        // Restart agent session (`session`).
        if let Some(section) = self.session_section(pal, cx) {
            card = card.child(div().h(px(1.)).bg(pal.border.opacity(0.65))).child(section);
        }
        // Its schedules (T3's Automations; `delegates`).
        // A rule, not a bordered box: the section ends at the card's rounded foot.
        if let Some(rows) = self.schedules_section(pal, cx).filter(|_| shows("schedules")) {
            card = card.child(div().h(px(1.)).bg(pal.border.opacity(0.65))).child(section("Schedules".into(), rows));
        }
        Some(
            ::ui::floating_surface(&pal)
                .id("chat-details")
                .w(px(304.))
                .max_h(px(520.))
                .overflow_y_scroll()
                .rounded(px(18.))
                .occlude()
                .font_family(::ui::FONT)
                .child(card)
                .into_any_element(),
        )
    }

    /// A related chat's row: its icon, title and how it's related; a click opens it.
    #[allow(clippy::too_many_arguments)]
    fn relation_row(
        &self,
        id: SharedString,
        icon: &'static str,
        title: String,
        relation: &'static str,
        target: String,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(pal.floating_hover()))
            .child(::ui::Icon::new(icon).size_px(px(16.)).color(pal.muted_foreground))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.foreground.opacity(0.85))
                    .child(title),
            )
            .child(div().flex_none().text_size(px(11.)).text_color(pal.muted_foreground).child(relation))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_related(&target, cx)))
            .into_any_element()
    }

    /// An agent in the card: its avatar, title, and its time or status;
    /// hovering offers Stop while it works.
    fn agent_detail_row(
        &self,
        agent: &Subagent,
        provider: ProviderId,
        now: Millis,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = SharedString::from(format!("chat-details-agent-{}", agent.id));
        let active = agent.status.active();
        let failed = agent.status == SubagentStatus::Failed;
        let trailing = if active || agent.status == SubagentStatus::Completed {
            compact_elapsed(agent.elapsed(now))
        } else {
            agent.status.label().to_owned()
        };
        let tip = agent_tip(agent, self.hide_reports);
        let child = agent.child.clone();
        let task = agent.id.clone();
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .when(child.is_some(), |d| d.cursor_pointer())
            .hover(move |s| s.bg(pal.floating_hover()))
            .child(div().flex_none().child(avatar(provider, agent.status, &pal).size(px(20.))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.foreground.opacity(0.85))
                    .child(agent.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .tabular_nums()
                    .text_color(if failed { pal.danger } else { pal.muted_foreground })
                    .when(active, |d| d.group_hover(group.clone(), |s| s.opacity(0.)))
                    .child(trailing),
            )
            .when(active, |d| {
                d.child(
                    div().absolute().right(px(4.)).opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).child(
                        ::ui::Button::new(SharedString::from(format!("chat-details-stop-{}", agent.id)))
                            .icon("square")
                            .ghost()
                            .xsmall()
                            .tooltip(format!("Stop {}", agent.title))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.stop_agent(&task, cx);
                            })),
                    ),
                )
            })
            .tooltip(move |window, cx| tip.clone().build(window, cx))
            .when_some(child, |d, child| d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_related(&child, cx))))
            .into_any_element()
    }

    /// In an agent's chat, the composer's place (T3's `ProviderSubagentBar`):
    /// its model, what it's doing and for how long, "Runs on its own", Open parent.
    pub(super) fn render_subagent_bar(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let record = self.record(cx)?;
        let of = record.meta.subagent_of.clone()?;
        let parent = self.hub.read(cx).service.engine().thread(&of.thread).map(|t| t.record.clone());
        let agent = parent.as_ref().and_then(|p| p.meta.subagents.iter().find(|a| a.id == of.task).cloned());
        let provider = record.provider();
        // The model by its name in the catalog, as the composer shows it.
        let id = agent.as_ref().and_then(|a| a.model.clone()).or(record.meta.settings.model.clone());
        let models = &self.hub.read(cx).service.status(provider).models;
        let model = id
            .as_ref()
            .and_then(|id| models.iter().find(|m| &m.id == id).map(|m| m.label.clone()))
            .or(id)
            .unwrap_or_else(|| provider.name().to_owned());
        let status = match &agent {
            Some(agent) if agent.status.active() => format!("{} · {}", agent.status.label(), elapsed(agent.elapsed(now_ms()))),
            Some(agent) if agent.status == SubagentStatus::Completed => format!("Done in {}", elapsed(agent.elapsed(now_ms()))),
            Some(agent) => agent.status.label().to_owned(),
            None => "Finished".into(),
        };
        let parent_id = of.thread.clone();
        Some(
            div()
                .id("chat-subagent-bar")
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(48.))
                .py(px(8.))
                .pl(px(20.))
                .pr(px(8.))
                .rounded(px(24.))
                .border_1()
                .border_color(pal.input)
                .bg(pal.surface_sunken)
                .text_style(::ui::Type::Body)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_w_0()
                        .child(super::super::model_picker::provider_icon(provider, 16., pal.muted_foreground))
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.foreground)
                                .child(model),
                        ),
                )
                .child(div().flex_none().whitespace_nowrap().tabular_nums().text_color(pal.muted_foreground).child(status))
                .child(
                    div()
                        .ml_auto()
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(pal.muted_foreground)
                        .child("Runs on its own"),
                )
                .child(
                    ::ui::Button::new("chat-open-parent")
                        .icon("corner-up-left")
                        .label("Open parent")
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_related(&parent_id, cx))),
                )
                .into_any_element(),
        )
    }
}

/// The hover card for an agent (T3's `SubagentTooltipContent`): what it
/// is, its model, its status and time, and what it reported (not with
/// `hide_result`: Learn's chats).
fn agent_tip(agent: &Subagent, hide_result: bool) -> ::ui::Tip {
    let mut facts = vec![agent.status.label().to_owned(), elapsed(agent.elapsed(now_ms()))];
    if let Some(kind) = &agent.agent_type {
        facts.insert(0, kind.clone());
    }
    if let Some(model) = &agent.model {
        facts.push(model.clone());
    }
    if let Some(tools) = agent.tool_uses {
        facts.push(format!("{tools} tool {}", if tools == 1 { "use" } else { "uses" }));
    }
    let mut detail = facts.join(" · ");
    if let Some(text) = if hide_result { None } else { agent.result.clone().or(agent.progress.clone()) } {
        detail = format!("{detail}\n{}", text.chars().take(280).collect::<String>());
    }
    ::ui::Tip::new(agent.title.clone()).detail(detail)
}

/// The details card's sections the chooser lists: id and label.
pub const DETAILS_ITEMS: [(&str, &str); 4] =
    [("lineage", "Lineage"), ("side", "Side chats"), ("background", "Background"), ("schedules", "Schedules")];

fn details_file() -> PathBuf {
    super::super::store_root().join("chat-details.json")
}

/// The sections hidden from the details card (app-wide).
pub fn details_hidden() -> Vec<String> {
    std::fs::read(details_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Shows or hides section `item`.
pub fn toggle_details_item(item: &str) {
    let mut hidden = details_hidden();
    match hidden.iter().position(|h| h == item) {
        Some(at) => {
            hidden.remove(at);
        }
        None => hidden.push(item.to_owned()),
    }
    let file = details_file();
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    let _ = std::fs::write(file, serde_json::to_vec(&hidden).unwrap_or_default());
}
