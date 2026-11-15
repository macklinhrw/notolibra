//! The pane's part in chats agents start and scheduled runs
//! (docs/native-chat.md, October 28, 2026; `app_tools::chats`,
//! `chat::schedules_dialog`):
//!
//! - **An agent asking to message a chat it didn't start** (`send_to_chat`):
//!   a warning banner on the composer, as tab requests are, with the chat's
//!   title, the message and Allow / Deny.
//! - **The Schedules dialog** opens from the chat list's header, offering
//!   the chat shown as a run's target.
//! - **A started chat's approvals, answered here** (November 4, 2026; T3
//!   Code `70f475f51`, `ChildThreadApprovals.tsx`): while a chat this one
//!   started waits on an approval, a warning banner on this composer names
//!   it and offers its answers, which go to that chat; a question opens it.
//! - **The details card** (`agents.rs`): a chat an agent started names the
//!   chat that started it (Lineage, "Started by"); a chat's own schedules
//!   follow (T3's Automations). The chats a chat started are among its
//!   agents (D13), with their own provider's mark.

use super::*;
use crate::chat::chat_tools::ChatAsks;

impl ChatPane {
    /// The first request of each chat this one started that waits on you:
    /// the chat, its title and the request.
    pub fn child_approvals(&self, cx: &App) -> Vec<(String, String, ChatApproval)> {
        let Some(record) = self.record(cx) else { return Vec::new() };
        let engine = self.hub.read(cx).service.engine();
        record
            .meta
            .subagents
            .iter()
            .filter(|a| a.is_chat())
            .filter_map(|a| {
                let child = a.child.as_ref()?;
                let state = engine.thread(child)?;
                let first = state.approvals.first()?.clone();
                Some((child.clone(), state.record.meta.title.clone(), first))
            })
            .collect()
    }

    /// Answers request `request` of chat `thread` (a chat this one started).
    pub fn respond_in(&mut self, thread: String, request: String, decision: ApprovalDecision, cx: &mut Context<Self>) {
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Respond { thread, request, decision, answers: None }, cx));
        self.error = update.errors.last().cloned();
        cx.notify();
    }

    /// The banner for a started chat's request: what it asks, and its answers.
    pub(super) fn render_child_approval(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let (child, title, approval) = self.child_approvals(cx).into_iter().next()?;
        let question = approval.kind == ApprovalKind::Question;
        let what = approval
            .command
            .as_deref()
            .map(chat_model::timeline::display_command)
            .or_else(|| approval.message.clone())
            .or_else(|| approval.files.as_ref().map(|f| f.iter().map(|f| f.path.clone()).collect::<Vec<_>>().join(", ")))
            .or_else(|| approval.questions.as_ref().and_then(|q| q.first()).map(|q| q.question.clone()))
            .unwrap_or_default();
        // As an approval on a step (`approvals`): what it asks in mono, then
        // the answers as inline text buttons, yeses first, with Open chat.
        let open = child.clone();
        let mut answers = div().flex().flex_wrap().items_center().gap_x(px(10.)).gap_y(px(2.)).pt(px(2.));
        if !question {
            let mut offered = approval.offered();
            offered.sort_by_key(|d| match d {
                ApprovalDecision::Accept => 0,
                ApprovalDecision::Decline | ApprovalDecision::Cancel => 2,
                _ => 1,
            });
            for (index, choice) in offered.into_iter().enumerate() {
                let (thread, request) = (child.clone(), approval.request_id.clone());
                let tone = if matches!(choice, ApprovalDecision::Decline | ApprovalDecision::Cancel) {
                    ::ui::InlineTone::Muted
                } else {
                    ::ui::InlineTone::Default
                };
                answers = answers.child(
                    ::ui::InlineButton::new(SharedString::from(format!("child-approval-{index}")))
                        .label(choice.label())
                        .tone(tone)
                        .on_click(
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.respond_in(thread.clone(), request.clone(), choice, cx)),
                        ),
                );
            }
        }
        answers = answers.child(
            ::ui::InlineButton::new("child-approval-open")
                .label("Open chat")
                .icon("arrow-up-right")
                .muted()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_related(&open, cx))),
        );
        let content = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(2.))
            .w_full()
            .min_w_0()
            .child(div().font_weight(::ui::tokens::CONTROL_WEIGHT).text_color(pal.warning).child(if question {
                format!("A question from “{title}”")
            } else {
                format!("Approval needed in “{title}”")
            }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .font_family(::ui::MONO)
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(pal.document_foreground)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(what),
            )
            .child(answers);
        let banner = ::ui::Banner::new(SharedString::from(format!("child-approval-{}", approval.request_id)))
            .tone(::ui::Tone::Warning)
            .icon(::ui::Icon::new("shield").size_px(px(12.)).color(pal.warning))
            .content(content);
        Some(banner)
    }

    /// The first message this chat's agent asks to send to another chat.
    pub(super) fn render_chat_ask(&self, agent: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let thread = self.thread.as_ref()?;
        let (id, target, message) = ChatAsks::of(thread, cx)?;
        let asks = ChatAsks::entity(cx);
        let allow = asks.clone();
        let actions = div()
            .flex()
            .w_full()
            .justify_end()
            .gap(px(6.))
            .pt(px(4.))
            .child(
                div()
                    .relative()
                    .child(
                        ::ui::Button::new(SharedString::from(format!("chat-ask-{id}-deny")))
                            .label("Deny")
                            .xsmall()
                            .outline()
                            .on_click(move |_: &ClickEvent, _, cx| asks.update(cx, |a, cx| a.answer(id, false, cx))),
                    )
                    .child(super::probe::probe("chat-ask-deny")),
            )
            .child(
                div()
                    .relative()
                    .child(
                        ::ui::Button::new(SharedString::from(format!("chat-ask-{id}-allow")))
                            .label("Allow")
                            .xsmall()
                            .primary()
                            .on_click(move |_: &ClickEvent, _, cx| allow.update(cx, |a, cx| a.answer(id, true, cx))),
                    )
                    .child(super::probe::probe("chat-ask-allow")),
            );
        let content = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(2.))
            .w_full()
            .min_w_0()
            .child(
                div()
                    .text_style(::ui::Type::Caption)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.warning)
                    .child(format!("{agent} wants to message another chat")),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_color(pal.document_foreground)
                    .child(format!("‘{target}’")),
            )
            .child(div().w_full().text_color(pal.muted_foreground).child(message))
            .child(actions);
        Some(
            ::ui::Banner::new(SharedString::from(format!("chat-ask-{id}")))
                .tone(::ui::Tone::Warning)
                .spacious()
                .icon(::ui::Icon::new("messages-square").size_px(px(16.)).color(pal.warning))
                .content(content),
        )
    }

    /// The Schedules dialog, the shown chat (once it has messages) offered as a target.
    pub fn open_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self
            .record(cx)
            .filter(|r| !r.messages.is_empty() && r.meta.subagent_of.is_none())
            .map(|r| (r.meta.id.clone(), r.meta.title.clone()));
        let pane = cx.entity().downgrade();
        let opener: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |id, _, cx| {
            let _ = pane.update(cx, |pane, cx| pane.open_related(&id, cx));
        });
        crate::chat::schedules_dialog::open(self.hub.clone(), chat, opener, window, cx);
    }

    /// The chat's own schedules for the details card.
    pub(super) fn schedules_section(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let thread = self.thread.clone()?;
        crate::chat::schedules_dialog::details_section(&self.hub, &thread, pal, cx)
    }
}
