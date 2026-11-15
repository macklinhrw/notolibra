//! Approvals on the step that asked (T3 Code `1f8530ec3`'s
//! `TimelinePendingApprovalRow`, at upstream 67eebaca2; November 4, 2026):
//! a request that names its step (`ChatApproval::item`) shows under that
//! step's row, its command in mono, "Waiting for approval" and the answers
//! as inline text buttons. The composer keeps a one-line pointer to it, so
//! nothing that needs an answer is out of sight. A request with no step in
//! the timeline (an agent's, an app's) keeps the full card on the composer.

use super::*;

impl ChatPane {
    /// The requests waiting on you in this chat, oldest first.
    pub(super) fn pending_approvals(&self, cx: &App) -> Vec<ChatApproval> {
        self.thread.as_ref().and_then(|id| self.hub.read(cx).service.engine().thread(id)).map(|t| t.approvals.clone()).unwrap_or_default()
    }

    /// The timeline row of the step `approval` names, when it is drawn
    /// (not folded away).
    pub(super) fn approval_row(&self, approval: &ChatApproval) -> Option<usize> {
        let item = approval.item.as_deref()?;
        self.rows.iter().position(|row| matches!(row, Row::Work(ids, _) if ids.iter().any(|id| id == item)))
    }

    /// Work rows holding a waiting step change version with the request, so
    /// they are measured again when it opens or is answered.
    pub(super) fn mark_asking(rows: &mut [Row], approvals: &[ChatApproval]) {
        for row in rows {
            if let Row::Work(ids, version) = row {
                for approval in approvals {
                    if approval.item.as_ref().is_some_and(|item| ids.contains(item)) {
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        std::hash::Hash::hash(&(*version, &approval.request_id), &mut hasher);
                        *version = std::hash::Hasher::finish(&hasher);
                    }
                }
            }
        }
    }

    /// The step whose row shows a request, for the checks.
    pub fn inline_approval_for_test(&self, cx: &App) -> Option<String> {
        self.pending_approvals(cx).into_iter().find(|a| self.approval_row(a).is_some()).and_then(|a| a.item)
    }

    /// Under a step's row: what it asks, why, and the answers.
    pub(super) fn inline_approval(&self, approval: &ChatApproval, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let id = approval.request_id.clone();
        let command = approval.command.as_ref().map(|command| {
            let shown = command
                .strip_prefix("/bin/zsh -lc ")
                .or_else(|| command.strip_prefix("/bin/bash -lc "))
                .or_else(|| command.strip_prefix("/bin/sh -lc "))
                .unwrap_or(command);
            shown.trim_matches(|c| c == '\'' || c == '"').to_owned()
        });
        let detail = command
            .or_else(|| approval.permissions.clone())
            .or_else(|| approval.files.as_ref().map(|files| files.iter().map(|f| f.path.clone()).collect::<Vec<_>>().join("\n")));
        let mut answers: Vec<ApprovalDecision> = approval.offered();
        // The yeses first, then the no (T3: Approve, then Decline).
        answers.sort_by_key(|d| match d {
            ApprovalDecision::Accept => 0,
            ApprovalDecision::Decline | ApprovalDecision::Cancel => 2,
            _ => 1,
        });
        let mut actions = div().flex().flex_wrap().items_center().gap_x(px(10.)).gap_y(px(2.));
        actions = actions.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(pal.warning)
                .font_weight(::ui::tokens::CONTROL_WEIGHT)
                .child(::ui::Icon::new("shield").size(::ui::IconSize::Xs).color(pal.warning))
                .child("Waiting for approval"),
        );
        for (index, decision) in answers.into_iter().enumerate() {
            let request = id.clone();
            let tone = if matches!(decision, ApprovalDecision::Decline | ApprovalDecision::Cancel) {
                ::ui::InlineTone::Muted
            } else {
                ::ui::InlineTone::Default
            };
            actions = actions.child(
                ::ui::InlineButton::new(SharedString::from(format!("approval-inline-{id}-{index}")))
                    .label(decision.label())
                    .tone(tone)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.respond(request.clone(), decision, cx))),
            );
        }
        div()
            .id(SharedString::from(format!("approval-inline-{id}")))
            .ml(px(32.))
            .mt(px(2.))
            .mb(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_style(::ui::Type::Small)
            .text_color(pal.document_muted)
            .when_some(detail, |d, detail| {
                d.child(
                    div()
                        .id(SharedString::from(format!("approval-inline-command-{id}")))
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .font_family(::ui::MONO)
                        .text_size(px(12.))
                        .line_height(px(20.))
                        .text_color(pal.document_foreground)
                        .child(detail),
                )
            })
            .when_some(approval.app.clone(), |d, app| d.child(div().text_color(pal.document_secondary).child(app)))
            .when_some(approval.reason.clone(), |d, reason| d.child(div().child(reason)))
            .child(actions)
            .into_any_element()
    }

    /// The composer's pointer to a request shown on its step: one line,
    /// and Show scrolls to it.
    pub(super) fn approval_pointer(
        &self,
        approval: &ChatApproval,
        row: usize,
        waiting: usize,
        agent: &str,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> ::ui::Banner {
        let what = match approval.kind {
            ApprovalKind::Command => format!("{agent} wants to run a command"),
            ApprovalKind::FileChange => format!("{agent} wants to change files"),
            _ => format!("{agent} is waiting for your approval"),
        };
        ::ui::Banner::new(SharedString::from(format!("approval-pointer-{}", approval.request_id)))
            .tone(::ui::Tone::Warning)
            .icon(::ui::Icon::new("shield").size_px(px(12.)).color(pal.warning))
            .content(div().py(px(3.)).min_w_0().truncate().text_color(pal.foreground).child(if waiting > 1 {
                format!("{what} · 1/{waiting}")
            } else {
                what
            }))
            .action(::ui::Button::new("approval-pointer-show").label("Show").trailing_icon("arrow-up").ghost().xsmall().on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.list.set_follow_mode(FollowMode::Normal);
                    this.list.scroll_to_reveal_item(row);
                    cx.notify();
                }),
            ))
    }
}
