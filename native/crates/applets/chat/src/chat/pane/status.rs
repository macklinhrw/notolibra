//! What the chat is doing now, at the end of the timeline (T3 Code's
//! `ThreadNow`, `bd3287b64`, and its background line, `7e713926c`, at
//! 125b619; behaviour only): the work running beside the chat, then the
//! messages queued for after the reply under way. Before October 28, 2026
//! these were banners stacked on the composer; now only what needs an
//! answer (approvals, questions, a tab request, a rewind to confirm) and
//! notices (usage limits, errors) stay there.
//!
//! - **Background line:** "Running npm test" or "Waiting on 2 subagents and
//!   1 command" once the reply has ended, with the newest thing an agent
//!   reported, each agent a link to its chat, the time for a lone one, Open
//!   and Stop. Nothing is hidden: a long line shows all of it on hover.
//! - **Queue:** each queued message as the bubble it will become, dashed
//!   until it is sent, with its images, "Queued", Send now (a steer; during
//!   a compaction it skips the compaction), Edit and Remove; a handle drags
//!   it to another place. Past three, "Show all N queued".
//!
//! The foot is the list's last row ([`Row::Foot`]), so it scrolls with the
//! timeline, follows the tail, and "Scroll to end" names what waits there
//! when it is out of view.

use super::agents::{Pending, pending_title, pending_work};
use super::queue::QueuedDrag;
use super::*;
use std::hash::{Hash, Hasher};

/// Queued messages shown before "Show all" (T3's `QUEUE_VISIBLE_ROWS`).
const QUEUE_VISIBLE: usize = 3;

/// One piece of background work as the line shows it.
struct Work {
    item: Pending,
    /// What it last reported (an agent's progress).
    activity: Option<String>,
    started_at: Option<Millis>,
    /// When it last changed, for "newest" (its chat's last activity, else its start).
    updated_at: Millis,
}

impl ChatPane {
    fn background_work(&self, cx: &App) -> (Vec<Work>, bool) {
        let hub = self.hub.read(cx);
        let Some(state) = self.thread.as_ref().and_then(|id| hub.service.engine().thread(id)) else { return (Vec::new(), false) };
        let waiting = !state.record.meta.status.busy() || state.quiet_compaction();
        let agents = &state.record.meta.subagents;
        let work = pending_work(state)
            .into_iter()
            .map(|item| {
                let agent = agents.iter().find(|a| a.id == item.id);
                let child = item.child.as_ref().and_then(|c| hub.service.engine().thread(c));
                let activity = agent
                    .and_then(|a| a.progress.clone())
                    .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|p| !p.is_empty());
                let started_at = agent.map(|a| a.started_at);
                let updated_at = child.map(|c| c.record.last_activity()).or(started_at).unwrap_or(0);
                Work { item, activity, started_at, updated_at }
            })
            .collect();
        (work, waiting)
    }

    fn queued_now(&self, cx: &App) -> Vec<QueuedMessage> {
        let Some(state) = self.thread.as_ref().and_then(|id| self.hub.read(cx).service.engine().thread(id)) else { return Vec::new() };
        // A held queue is going back to the composer.
        if state.held { Vec::new() } else { state.record.meta.queued.clone() }
    }

    /// The foot's version (what changes its height), or `None` when it has nothing to show.
    pub(super) fn foot_version(&self, cx: &App) -> Option<u64> {
        let (work, waiting) = self.background_work(cx);
        let queued = self.queued_now(cx);
        let goal = self.goal_version(cx);
        if work.is_empty() && queued.is_empty() && goal.is_none() {
            return None;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        goal.hash(&mut hasher);
        waiting.hash(&mut hasher);
        for w in &work {
            (&w.item.id, &w.item.label, &w.activity, &w.item.child).hash(&mut hasher);
        }
        for q in &queued {
            (&q.id, &q.text, q.images.len(), q.files.len(), q.compact).hash(&mut hasher);
        }
        (self.queue_view.show_all, self.width.get() as i32).hash(&mut hasher);
        Some(hasher.finish())
    }

    /// "Scroll to end · 2 queued": what waits at the end while it is out of view (T3).
    pub fn foot_summary(&self, cx: &App) -> Option<String> {
        let (work, waiting) = self.background_work(cx);
        let queued = self.queued_now(cx).len();
        let mut parts = Vec::new();
        if waiting && !work.is_empty() {
            let items: Vec<Pending> = work.into_iter().map(|w| w.item).collect();
            parts.push(pending_title(&items, true));
        }
        if queued > 0 {
            parts.push(format!("{queued} queued"));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// The foot's row.
    pub(super) fn render_foot(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("chat-foot")
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(self.render_background_line(pal, cx))
            .children(self.render_goal_line(pal, cx))
            .children(self.render_queued(pal, cx))
            // Fades in when it appears (T3's `ThreadNow`, 150 ms).
            .with_animation("chat-foot-in", Animation::new(std::time::Duration::from_millis(150)), |d, t| d.opacity(t))
            .into_any_element()
    }

    /// The background line (T3's `backgroundWorkNowItem`).
    fn render_background_line(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (work, waiting) = self.background_work(cx);
        if work.is_empty() {
            return None;
        }
        let commands = work.iter().all(|w| w.item.kind != TaskKind::Agent && w.item.kind != TaskKind::Workflow);
        let only = (work.len() == 1).then(|| &work[0]);
        let title = match only {
            Some(w) => pending_title(std::slice::from_ref(&w.item), waiting),
            None => pending_title(
                &work
                    .iter()
                    .map(|w| Pending { id: w.item.id.clone(), kind: w.item.kind, label: w.item.label.clone(), child: w.item.child.clone() })
                    .collect::<Vec<_>>(),
                waiting,
            ),
        };
        // The newest thing an agent reported; else, with several, their names.
        let newest = work.iter().filter(|w| w.activity.is_some()).max_by_key(|w| w.updated_at);
        let muted = pal.muted_foreground;
        let faint = pal.muted_foreground.opacity(0.75);
        let mut detail = div().flex().items_baseline().gap(px(4.)).min_w_0().overflow_hidden().whitespace_nowrap().text_color(faint);
        let mut full = title.clone();
        match (only, newest) {
            (Some(w), _) => {
                if let Some(activity) = &w.activity {
                    detail = detail.child(div().min_w_0().overflow_hidden().text_ellipsis().child(activity.clone()));
                    full = format!("{full}\n{activity}");
                }
            }
            (None, Some(w)) => {
                let text = format!("{}: {}", w.item.label, w.activity.clone().unwrap_or_default());
                detail = detail.child(div().min_w_0().overflow_hidden().text_ellipsis().child(text.clone()));
                full = format!("{full}\n{text}");
            }
            (None, None) => {
                // Each agent a link to its chat.
                for (index, w) in work.iter().enumerate() {
                    let last = index + 1 == work.len();
                    let label = format!("{}{}", w.item.label, if last { "" } else { "," });
                    detail = detail.child(match w.item.child.clone() {
                        Some(child) => div()
                            .id(SharedString::from(format!("chat-background-{}", w.item.id)))
                            .flex_none()
                            .cursor_pointer()
                            .underline()
                            .hover(move |s| s.text_color(pal.foreground))
                            .child(label)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_related(&child, cx)))
                            .into_any_element(),
                        None => div().flex_none().when(commands, |d| d.font_family(::ui::MONO)).child(label).into_any_element(),
                    });
                }
                full = format!("{full}\n{}", work.iter().map(|w| w.item.label.clone()).collect::<Vec<_>>().join(", "));
            }
        }
        let icon = ::ui::Icon::new(if commands { "terminal" } else { "circle-dashed" }).size_px(px(13.)).color(if waiting {
            pal.info
        } else {
            muted
        });
        let mut actions = div().flex().flex_none().items_center().gap(px(2.));
        if let Some(started) = only.and_then(|w| w.started_at) {
            actions = actions.child(div().px(px(4.)).tabular_nums().text_color(faint).child(super::agents::elapsed(now_ms() - started)));
        }
        if let Some(child) = only.and_then(|w| w.item.child.clone()) {
            actions = actions.child(
                ::ui::Button::new("chat-background-open")
                    .label("Open")
                    .ghost()
                    .xsmall()
                    .tooltip("Open the agent's chat")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_related(&child, cx))),
            );
        }
        actions = actions.child(
            ::ui::Button::new("chat-background-stop")
                .label("Stop")
                .ghost()
                .xsmall()
                .tooltip("Stop the work running beside this chat")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop_background(cx))),
        );
        Some(
            div()
                .id("chat-background")
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .px(px(4.))
                .text_style(::ui::Type::Small)
                .text_color(muted)
                .child(div().flex_none().size(px(14.)).flex().items_center().justify_center().child(icon))
                .child(
                    div()
                        .id("chat-background-text")
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_baseline()
                        .gap(px(6.))
                        .overflow_hidden()
                        .child(
                            div()
                                .flex_none()
                                .max_w(relative(0.7))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_color(pal.document_foreground.opacity(0.85))
                                .child(title),
                        )
                        .child(detail)
                        .tooltip(move |window, cx| ::ui::Tip::new(full.clone()).build(window, cx)),
                )
                .child(actions)
                .into_any_element(),
        )
    }

    /// The queue: each message dashed, as the bubble it will become (T3's `QueuedRunsControl`).
    fn render_queued(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let queued = self.queued_now(cx);
        if queued.is_empty() {
            return None;
        }
        let record = self.record(cx)?;
        let agent = record.provider().name();
        let compacting = record.running_turn().is_some_and(ChatTurn::is_compaction)
            || self.hub.read(cx).service.engine().thread(&record.meta.id).is_some_and(|t| t.quiet_compaction());
        let can_steer = record.meta.status.busy() || compacting;
        let folder = self.hub.read(cx).service.store().images_dir(self.thread.as_deref()?);
        let count = queued.len();
        let shown = if count > QUEUE_VISIBLE && !self.queue_view.show_all { QUEUE_VISIBLE - 1 } else { count };
        let last_message = queued.iter().rposition(|q| !q.compact);
        let first_message = queued.iter().position(|q| !q.compact);
        let column = super::lane(self.content_width(), self.lane_max(cx));
        let max = (column * 0.8).min(560.);
        let mut list = div().id("chat-queue").flex().flex_col().items_end().gap(px(10.));
        for (index, item) in queued.into_iter().enumerate().take(shown) {
            let id = item.id.clone();
            let report = self.hide_reports.then(|| super::agent_report(&item.id, &item.text)).flatten();
            let text = if item.compact {
                "Compact context".to_owned()
            } else if let Some((title, status)) = &report {
                format!("Agent {status} · {title} (its report is for the tutor)")
            } else {
                let plain = chat_model::context::plain_prompt(&item.text).trim().to_owned();
                if plain.is_empty() && !item.images.is_empty() {
                    format!("{} {}", item.images.len(), if item.images.len() == 1 { "image" } else { "images" })
                } else {
                    plain
                }
            };
            let dragging = self.queue_view.dragging.as_deref() == Some(id.as_str());
            // Being edited in the composer (`queue`): marked, still in its place.
            let editing = self.queue_edit.as_ref().is_some_and(|e| e.id == id);
            let thumbnails = (!item.images.is_empty()).then(|| {
                div().flex().flex_wrap().gap(px(4.)).children(item.images.iter().map(|image| {
                    div()
                        .size(px(32.))
                        .flex_none()
                        .rounded(px(6.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.document)
                        .child(img(folder.join(&image.file)).size_full().object_fit(ObjectFit::Cover))
                }))
            });
            let files = (!item.files.is_empty()).then(|| {
                div()
                    .text_style(::ui::Type::Small)
                    .text_color(pal.muted_foreground)
                    .child(item.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>().join(", "))
            });
            let tip = text.clone();
            let bubble = div()
                .id(SharedString::from(format!("chat-queued-text-{id}")))
                .max_w(px(max))
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(16.))
                .border_1()
                .border_dashed()
                .border_color(if editing { pal.primary.opacity(0.6) } else { pal.muted_foreground.opacity(0.4) })
                .text_size(px(14.))
                .line_height(px(21.))
                .text_color(pal.document_foreground.opacity(0.72))
                .children(thumbnails)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .when(item.compact, |d| d.child(::ui::Icon::new("minimize-2").size_px(px(13.)).color(pal.muted_foreground)))
                        .child(div().min_w_0().line_clamp(4).text_ellipsis().child(text)),
                )
                .children(files)
                .tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx));
            let grip = (count > 1).then(|| {
                let ghost = item.text.lines().next().unwrap_or("Queued message").to_owned();
                div()
                    .id(SharedString::from(format!("chat-queued-grip-{id}")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .rounded(px(4.))
                    .cursor_grab()
                    .hover(move |s| s.bg(pal.hover))
                    .child(::ui::Icon::new("grip-vertical").size_px(px(13.)).color(pal.muted_foreground))
                    .tooltip(|window, cx| ::ui::Tip::new("Drag to reorder").build(window, cx))
                    .on_drag(QueuedDrag { id: id.clone() }, move |_, _, _, cx| cx.new(|_| ::ui::DragGhost::new("clock-3", ghost.clone())))
            });
            let mut actions = div().flex().items_center().gap(px(2.)).text_style(::ui::Type::Small).text_color(pal.muted_foreground);
            // Being edited: the marker in the primary colour, as the bubble's edge (T3's editing state).
            let marker = if editing { pal.primary } else { pal.muted_foreground };
            actions = actions.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(4.))
                    .text_color(marker)
                    .when(editing, |d| d.font_weight(::ui::tokens::CONTROL_WEIGHT))
                    .child(::ui::Icon::new(if editing { "pencil" } else { "clock-3" }).size(::ui::IconSize::Xs).color(marker))
                    .child(if item.compact {
                        "Waiting for the reply"
                    } else if editing {
                        "Editing in the composer"
                    } else {
                        "Queued"
                    }),
            );
            if !item.compact {
                let steer_id = id.clone();
                let keys = if Some(index) == first_message { " (⌘⇧↩)" } else { "" };
                let tip = if compacting {
                    format!("Skip the compaction and send this now{keys}")
                } else {
                    format!("Send now, into the reply {agent} is writing{keys}")
                };
                actions = actions.child(
                    ::ui::Button::new(SharedString::from(format!("chat-queued-steer-{id}")))
                        .icon("arrow-up")
                        .label("Send now")
                        .ghost()
                        .xsmall()
                        .disabled(!can_steer)
                        .tooltip(tip)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.steer_queued(&steer_id, cx))),
                );
                let edit_id = id.clone();
                let keys = if Some(index) == last_message { " (⌥↑)" } else { "" };
                actions = actions.child(
                    ::ui::Button::new(SharedString::from(format!("chat-queued-edit-{id}")))
                        .icon("pencil")
                        .ghost()
                        .xsmall()
                        // Not into a question's answer (T3 `fe507c5a1`).
                        .disabled(self.answering() || editing)
                        .tooltip(if self.answering() {
                            "Answer the question first, then edit".to_owned()
                        } else {
                            format!("Edit in the composer{keys}")
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.edit_queued(&edit_id, cx))),
                );
            }
            let remove_id = id.clone();
            actions = actions.child(
                ::ui::Button::new(SharedString::from(format!("chat-queued-remove-{id}")))
                    .icon("x")
                    .ghost()
                    .xsmall()
                    .tooltip(if item.compact { "Don’t compact" } else { "Remove from queue" })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_queued(&remove_id, cx))),
            );
            // Where a drop would land: a line above this message, or below the last.
            let line = |top: bool| {
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .rounded(px(1.))
                    .bg(pal.primary.opacity(0.7))
                    .when(top, |d| d.top(px(-6.)))
                    .when(!top, |d| d.bottom(px(-6.)))
            };
            let drop = self.queue_view.drop;
            let row = div()
                .id(SharedString::from(format!("chat-queued-{id}")))
                .relative()
                .w_full()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(2.))
                .when(dragging, |d| d.opacity(0.5))
                .child(div().flex().items_center().gap(px(4.)).max_w_full().children(grip).child(bubble))
                .child(actions)
                .when(drop == Some(index), |d| d.child(line(true)))
                .when(index + 1 == shown && drop == Some(shown), |d| d.child(line(false)))
                .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<QueuedDrag>, _, cx| {
                    let dragged = event.drag(cx).id.clone();
                    if this.queue_view.dragging.as_ref() != Some(&dragged) {
                        this.queue_view.dragging = Some(dragged);
                        cx.notify();
                    }
                    if !event.bounds.contains(&event.event.position) {
                        return;
                    }
                    let lower = event.event.position.y > event.bounds.center().y;
                    let at = if lower { index + 1 } else { index };
                    if this.queue_view.drop != Some(at) {
                        this.queue_view.drop = Some(at);
                        cx.notify();
                    }
                }))
                .on_drop(cx.listener(move |this, drag: &QueuedDrag, _, cx| {
                    let to = this.queue_view.drop.take().unwrap_or(index);
                    this.queue_view.dragging = None;
                    this.move_queued(&drag.id, to, cx);
                }));
            list = list.child(row);
        }
        if count > QUEUE_VISIBLE {
            let all = self.queue_view.show_all;
            list = list.child(
                ::ui::Button::new("chat-queue-all")
                    .label(if all { "Show fewer".to_owned() } else { format!("Show all {count} queued") })
                    .trailing_icon(if all { "chevron-up" } else { "chevron-down" })
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.queue_view.show_all = !this.queue_view.show_all;
                        this.rebuild(cx);
                        cx.notify();
                    })),
            );
        }
        Some(list.into_any_element())
    }
}

/// How much work runs beside a chat (agents, commands), for the checks.
pub fn pending_count(state: &chat_model::ThreadState) -> usize {
    pending_work(state).len()
}
