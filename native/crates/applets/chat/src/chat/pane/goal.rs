//! A Codex chat's goal at the end of its timeline (T3 Code's goal line,
//! `goalNowItem` in `ThreadActivityBanners.tsx` at 67eebaca2): "Pursuing
//! goal · 12k tokens · 4m", the objective under it, Resume while it is
//! paused or blocked and the chat is idle, and Clear. Both send the `/goal`
//! command, as typing it would (`chat_model::goals`).

use super::*;

impl ChatPane {
    fn goal_now(&self, cx: &App) -> Option<(chat_model::goals::ThreadGoal, bool)> {
        let thread = self.thread.as_ref()?;
        let state = self.hub.read(cx).service.engine().thread(thread)?;
        Some((state.goal.clone()?, state.record.meta.status.busy()))
    }

    /// What the goal line shows, for the foot's version.
    pub(super) fn goal_version(&self, cx: &App) -> Option<String> {
        self.goal_now(cx).map(|(goal, working)| format!("{}\n{}", goal.title(working), goal.objective))
    }

    /// Sends a `/goal` command for the chat.
    fn goal_command(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let command = Command::Send {
            thread,
            client_id: uuid::Uuid::new_v4().to_string(),
            text: text.to_owned(),
            context: Vec::new(),
            workspace: None,
        };
        let update = self.hub.update(cx, |hub, cx| hub.command(command, cx));
        self.error = update.errors.last().cloned();
        cx.notify();
    }

    pub(super) fn render_goal_line(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (goal, working) = self.goal_now(cx)?;
        let title = goal.title(working);
        let muted = pal.muted_foreground;
        let mut actions = div().flex().flex_none().items_center().gap(px(2.));
        // Resume would stop unrelated work, so it waits for the chat to be idle (T3).
        if goal.can_resume() && !working {
            actions = actions.child(
                div()
                    .relative()
                    .child(
                        ::ui::Button::new("chat-goal-resume")
                            .label("Resume")
                            .ghost()
                            .xsmall()
                            .tooltip("Work toward the goal again")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.goal_command("/goal resume", cx))),
                    )
                    .child(super::probe::probe("chat-goal-resume")),
            );
        }
        actions = actions.child(
            div()
                .relative()
                .child(
                    ::ui::Button::new("chat-goal-clear")
                        .label("Clear")
                        .ghost()
                        .xsmall()
                        .tooltip("Remove the goal")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.goal_command("/goal clear", cx))),
                )
                .child(super::probe::probe("chat-goal-clear")),
        );
        let full = format!("{title}\n{}", goal.objective);
        Some(
            div()
                .id("chat-goal")
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .px(px(4.))
                .text_style(::ui::Type::Small)
                .text_color(muted)
                .child(
                    div()
                        .flex_none()
                        .size(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(::ui::Icon::new("target").size_px(px(13.)).color(if working { pal.info } else { muted })),
                )
                .child(
                    div()
                        .id("chat-goal-text")
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_baseline()
                        .gap(px(6.))
                        .overflow_hidden()
                        .child(div().flex_none().text_color(pal.document_foreground.opacity(0.85)).child(title))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_color(muted.opacity(0.75))
                                .child(goal.objective.clone()),
                        )
                        .tooltip(move |window, cx| ::ui::Tip::new(full.clone()).build(window, cx)),
                )
                .child(actions)
                .into_any_element(),
        )
    }

    /// The goal line, for checks.
    pub fn goal_line_for_test(&self, cx: &App) -> Option<String> {
        self.goal_version(cx)
    }
}
