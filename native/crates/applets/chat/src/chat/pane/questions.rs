//! Questions an agent asks (Claude's AskUserQuestion, Codex's
//! requestUserInput), answered in a banner on the composer (T3 Code's
//! `ComposerPendingUserInputPanel`): one question at a time, its options as
//! rows chosen by click or 1–9, several for a multiple choice. The composer
//! holds a typed answer instead, its draft put aside until the questions
//! are answered; Send becomes Next question / Submit answer.

use super::*;
use std::collections::BTreeMap;

/// The question being answered, and the answers so far.
#[derive(Default)]
pub(super) struct Answering {
    request: Option<String>,
    index: usize,
    picks: BTreeMap<String, Vec<String>>,
    /// Typed answers to the questions not shown; the shown one's is the composer.
    typed: BTreeMap<String, String>,
    /// The composer's draft while it holds answers.
    stash: Option<String>,
    collapsed: bool,
    advancing: Option<Task<()>>,
    responding: bool,
}

/// After a single choice, the next question follows (T3: 200 ms).
const ADVANCE: Duration = Duration::from_millis(200);

impl ChatPane {
    /// The question waiting first, if no approval is ahead of it.
    pub(super) fn pending_question(&self, cx: &App) -> Option<ChatApproval> {
        let thread = self.hub.read(cx).service.engine().thread(self.thread.as_ref()?)?;
        let first = thread.approvals.first()?;
        // One that came while you typed waits until you stop (`typing_guard`).
        if self.request_held(&first.request_id) {
            return None;
        }
        (first.kind == ApprovalKind::Question && first.questions.as_ref().is_some_and(|q| !q.is_empty())).then(|| first.clone())
    }

    pub(super) fn answering(&self) -> bool {
        self.answering.request.is_some()
    }

    /// The draft put aside while a question waits.
    pub(super) fn answering_stash(&self) -> Option<String> {
        self.answering.request.as_ref().map(|_| self.answering.stash.clone().unwrap_or_default())
    }

    /// Another chat is shown: its question, if any, starts afresh.
    pub(super) fn forget_question(&mut self) {
        self.answering = Answering::default();
    }

    /// Starts or ends answering as the chat's questions come and go: the
    /// composer's draft is put aside while it holds answers, then comes back.
    pub(super) fn sync_question(&mut self, cx: &mut Context<Self>) {
        let pending = self.pending_question(cx).map(|q| q.request_id);
        if pending == self.answering.request {
            return;
        }
        let stash = self.answering.stash.take();
        let was = self.answering.request.is_some();
        self.answering = Answering { request: pending.clone(), ..Default::default() };
        if pending.is_some() {
            let draft = if was { stash.unwrap_or_default() } else { self.composer.read(cx).text().to_owned() };
            self.answering.stash = Some(draft);
            self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        } else if was {
            self.composer.update(cx, |editor, cx| editor.set_text(stash.unwrap_or_default(), cx));
        }
        cx.notify();
    }

    fn questions(&self, cx: &App) -> Vec<ChatQuestion> {
        self.pending_question(cx).and_then(|q| q.questions).unwrap_or_default()
    }

    /// The shown question's typed answer.
    fn typed_now(&self, cx: &App) -> String {
        self.composer.read(cx).text().trim().to_owned()
    }

    /// A question's answer, if it has one: typed text wins over choices.
    fn resolved(&self, index: usize, question: &ChatQuestion, cx: &App) -> Option<Vec<String>> {
        let typed = if index == self.answering.index {
            self.typed_now(cx)
        } else {
            self.answering.typed.get(&question.id).map(|t| t.trim().to_owned()).unwrap_or_default()
        };
        if question.other && !typed.is_empty() {
            return Some(vec![typed]);
        }
        let picks: Vec<String> = self
            .answering
            .picks
            .get(&question.id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| question.options.iter().any(|o| &o.label == p))
            .collect();
        if picks.is_empty() {
            None
        } else if question.multi_select {
            Some(picks)
        } else {
            Some(picks[..1].to_vec())
        }
    }

    /// Shows question `index`, keeping what was typed for the one before.
    fn show_question(&mut self, index: usize, cx: &mut Context<Self>) {
        let questions = self.questions(cx);
        let Some(next) = questions.get(index) else { return };
        if let Some(current) = questions.get(self.answering.index) {
            let typed = self.composer.read(cx).text().to_owned();
            self.answering.typed.insert(current.id.clone(), typed);
        }
        self.answering.index = index;
        self.answering.collapsed = false;
        self.answering.advancing = None;
        let typed = self.answering.typed.get(&next.id).cloned().unwrap_or_default();
        self.composer.update(cx, |editor, cx| editor.set_text(typed, cx));
        cx.notify();
    }

    /// Chooses option `option` of the shown question: a multiple choice
    /// toggles it; a single choice moves on to the next question, or
    /// submits after the last.
    pub fn choose_option(&mut self, option: usize, cx: &mut Context<Self>) {
        if self.answering.responding {
            return;
        }
        let questions = self.questions(cx);
        let Some(question) = questions.get(self.answering.index).cloned() else { return };
        let Some(label) = question.options.get(option).map(|o| o.label.clone()) else { return };
        // The choice replaces a typed answer, which goes back to the draft.
        let typed = self.typed_now(cx);
        if !typed.is_empty() {
            let stash = self.answering.stash.get_or_insert_default();
            *stash = if stash.trim().is_empty() { typed } else { format!("{}\n\n{typed}", stash.trim_end()) };
            self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        }
        let picks = self.answering.picks.entry(question.id.clone()).or_default();
        if question.multi_select {
            match picks.iter().position(|p| *p == label) {
                Some(at) => {
                    picks.remove(at);
                }
                None => picks.push(label),
            }
            cx.notify();
            return;
        }
        *picks = vec![label];
        let (request, index) = (self.answering.request.clone(), self.answering.index);
        self.answering.advancing = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(ADVANCE).await;
            let _ = this.update(cx, |this, cx| {
                if this.answering.request == request && this.answering.index == index {
                    this.advance_question(cx);
                }
            });
        }));
        cx.notify();
    }

    /// Next question, or the answers go to the agent after the last.
    pub fn advance_question(&mut self, cx: &mut Context<Self>) {
        let questions = self.questions(cx);
        let index = self.answering.index;
        let Some(question) = questions.get(index) else { return };
        if self.resolved(index, question, cx).is_none() {
            return;
        }
        if index + 1 < questions.len() {
            return self.show_question(index + 1, cx);
        }
        self.submit_answers(cx);
    }

    pub fn previous_question(&mut self, cx: &mut Context<Self>) {
        if self.answering.index > 0 {
            self.show_question(self.answering.index - 1, cx);
        }
    }

    fn submit_answers(&mut self, cx: &mut Context<Self>) {
        let questions = self.questions(cx);
        let mut answers = QuestionAnswers::new();
        for (index, question) in questions.iter().enumerate() {
            let Some(answer) = self.resolved(index, question, cx) else { return self.show_question(index, cx) };
            answers.insert(question.id.clone(), answer);
        }
        let (Some(thread), Some(request)) = (self.thread.clone(), self.answering.request.clone()) else { return };
        self.answering.responding = true;
        self.answering.advancing = None;
        let update = self.hub.update(cx, |hub, cx| {
            hub.command(Command::Respond { thread, request, decision: ApprovalDecision::Accept, answers: Some(answers) }, cx)
        });
        self.error = update.errors.last().cloned();
        if self.error.is_some() {
            self.answering.responding = false;
        }
        cx.notify();
    }

    /// Closes the question unanswered; the agent goes on without it.
    pub fn dismiss_question(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.answering.request.clone() {
            self.respond(request, ApprovalDecision::Decline, cx);
        }
    }

    /// 1–9 choose an option while the composer doesn't have the keys.
    pub(super) fn question_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = &event.keystroke.modifiers;
        if !self.answering()
            || self.answering.collapsed
            || modifiers.platform
            || modifiers.control
            || modifiers.alt
            || self.composer.focus_handle(cx).is_focused(window)
        {
            return;
        }
        let Some(digit) = event.keystroke.key.parse::<usize>().ok().filter(|d| (1..=9).contains(d)) else { return };
        cx.stop_propagation();
        self.choose_option(digit - 1, cx);
    }

    /// The composer's words while a question waits.
    pub(super) fn question_placeholder(&self, cx: &App) -> Option<&'static str> {
        let question = self.questions(cx).into_iter().nth(self.answering.index)?;
        Some(if !question.other {
            "Choose an option above"
        } else if question.options.is_empty() {
            "Type your answer"
        } else {
            "Type your own answer, or leave this blank to use the selected option"
        })
    }

    pub fn question_placeholder_for_test(&self, cx: &App) -> Option<&'static str> {
        self.answering().then(|| self.question_placeholder(cx)).flatten()
    }

    /// Previous and Next question / Submit answer, in place of Send.
    pub(super) fn render_question_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let questions = self.questions(cx);
        let index = self.answering.index;
        let question = questions.get(index)?;
        let last = index + 1 >= questions.len();
        let ready = if last {
            questions.iter().enumerate().all(|(i, q)| self.resolved(i, q, cx).is_some())
        } else {
            self.resolved(index, question, cx).is_some()
        };
        let label = if self.answering.responding {
            "Submitting…"
        } else if !last {
            "Next question"
        } else if index > 0 {
            "Submit answers"
        } else {
            "Submit answer"
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(index > 0, |d| {
                    d.child(
                        ::ui::Button::new("chat-question-previous")
                            .label("Previous")
                            .outline()
                            .small()
                            .disabled(self.answering.responding)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.previous_question(cx))),
                    )
                })
                .child(
                    ::ui::Button::new("chat-question-submit")
                        .label(label)
                        .primary()
                        .small()
                        .rounded_full()
                        .px(px(14.))
                        .disabled(!ready || self.answering.responding)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.advance_question(cx))),
                )
                .into_any_element(),
        )
    }

    /// The banner: the question's header (and, folded, the question), its
    /// place among several, then the question and its options.
    pub(super) fn render_question(&mut self, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let approval = self.pending_question(cx)?;
        let questions = approval.questions.clone().unwrap_or_default();
        let index = self.answering.index.min(questions.len().saturating_sub(1));
        let question = questions.get(index)?.clone();
        let pal = *::ui::colors(cx);
        let open = !self.answering.collapsed;
        let typed = !self.typed_now(cx).is_empty() && question.other;
        let picks = self.answering.picks.get(&question.id).cloned().unwrap_or_default();
        let disabled = self.answering.responding;
        let key = format!("question:{}:{}", approval.request_id, question.id);
        let doc = self.docs.entry(key).or_insert_with(|| Rc::new(RefCell::new(MessageDoc::chat(&question.question, false)))).clone();
        let shell = (self.content_width() - 2. * super::gutter(self.content_width())).min(self.lane_max(cx));
        let text_width = px((shell - 70.).max(120.));
        let mut options = div().mt(px(8.)).flex().flex_col().gap(px(2.));
        for (i, option) in question.options.iter().enumerate() {
            let id = SharedString::from(format!("chat-question-option-{i}"));
            options = options.child(
                ::ui::ChoiceRow::new(id, option.label.clone())
                    .when_some(option.description.clone(), |row, d| row.description(d))
                    .shortcut(i + 1)
                    .selected(!typed && picks.contains(&option.label))
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.choose_option(i, cx))),
            );
        }
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .when(!question.header.is_empty(), |d| {
                d.child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(pal.muted_foreground).child(question.header.clone()))
            })
            .when(!open || question.header.is_empty(), |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(pal.document_secondary)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(question.question.clone()),
                )
            });
        let body = div()
            .text_color(pal.foreground.opacity(0.85))
            .child(MarkdownElement::new(doc, self.theme.clone(), chat_metrics(), text_width))
            .when(question.multi_select, |d| {
                d.child(
                    div().mt(px(4.)).text_style(::ui::Type::Small).text_color(pal.document_secondary).child("Select one or more options."),
                )
            })
            .when(!question.options.is_empty(), |d| d.child(options));
        Some(
            ::ui::Banner::new("chat-question")
                .icon(div())
                .content(header)
                .when(questions.len() > 1, |b| {
                    b.action(
                        div()
                            .text_style(::ui::Type::Caption)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.muted_foreground)
                            .tabular_nums()
                            .child(format!("{}/{}", index + 1, questions.len())),
                    )
                })
                .collapsible(
                    open,
                    cx.listener(|this, open: &bool, _, cx| {
                        this.answering.collapsed = !*open;
                        cx.notify();
                    }),
                )
                .on_dismiss("Dismiss question without answering", cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss_question(cx)))
                .body(body),
        )
    }
}
