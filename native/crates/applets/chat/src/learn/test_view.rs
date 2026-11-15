//! A test's page (`test_run`): the strip of question numbers, the question
//! by its type (options, the answer box, the plain code editor), the soft
//! clock, the thoughts box, and, once finished, the results with the
//! answers waiting for grades and each question's review.

use super::pane::LearnPane;
use super::render::percent;
use super::test_run::Answer;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::question::{self, Grader, Kind, Question};
use ui::ScrollableElement as _;
use ui::StyledExt as _;

/// The heights the embedded editors keep to.
const THOUGHTS_HEIGHT: (f32, f32) = (76., 240.);
const ANSWER_HEIGHT: (f32, f32) = (140., 420.);
const CODE_HEIGHT: (f32, f32) = (200., 440.);

/// Blocks of Markdown (paragraphs, lists, fenced code), split at blank
/// lines outside code fences.
fn blocks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
        }
        if !fenced && line.trim().is_empty() {
            if !current.trim().is_empty() {
                out.push(std::mem::take(&mut current).trim_end().to_owned());
            }
            current.clear();
            continue;
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        out.push(current.trim_end().to_owned());
    }
    out
}

/// The questions sharing question `index`'s stimulus (`group:`), in order,
/// and the stimulus they share: the leading blocks every one of their
/// prompts starts with (each keeps at least one block of its own).
pub(super) fn group_of(questions: &[Question], index: usize) -> Option<(Vec<usize>, String)> {
    let group = questions.get(index)?.group.clone()?;
    let members: Vec<usize> = (0..questions.len()).filter(|&i| questions[i].group.as_ref() == Some(&group)).collect();
    if members.len() < 2 {
        return None;
    }
    let split: Vec<Vec<String>> = members.iter().map(|&i| blocks(&questions[i].prompt)).collect();
    let shortest = split.iter().map(|b| b.len()).min().unwrap_or(0);
    let mut shared = 0;
    while shared + 1 < shortest && split.iter().all(|b| b[shared] == split[0][shared]) {
        shared += 1;
    }
    Some((members, split[0][..shared].join("\n\n")))
}

/// A question's prompt without the stimulus its group shares.
fn own_prompt(question: &Question, stimulus: &str) -> String {
    if stimulus.is_empty() {
        return question.prompt.clone();
    }
    let own = blocks(&question.prompt);
    let skip = blocks(stimulus).len();
    own[skip.min(own.len())..].join("\n\n")
}

/// A grade as the learner reads it: right, partly right, wrong.
pub(super) fn grade_words(grade: f32) -> &'static str {
    if grade >= 0.999 {
        "Right"
    } else if grade <= 0.001 {
        "Wrong"
    } else {
        "Partly right"
    }
}

impl LearnPane {
    /// A caption over a part of the question.
    pub(super) fn caption(c: ui::Colors, text: impl Into<SharedString>) -> Div {
        div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(text.into())
    }

    /// An embedded note editor in its box, with a placeholder while empty.
    pub(super) fn note_frame(
        id: impl Into<ElementId>,
        editor: &Entity<crate::editor::NoteEditor>,
        (min, max): (f32, f32),
        placeholder: &'static str,
        c: ui::Colors,
        window: &Window,
        cx: &mut App,
    ) -> Div {
        // It grows with its text, so a new line shouldn't scroll it first.
        if editor.read(cx).grows_to() != Some(px(max)) {
            editor.update(cx, |e, _| e.set_grows_to(px(max)));
        }
        let state = editor.read(cx);
        let focused = state.focus_handle(cx).is_focused(window);
        // Whole pixels up: the bounds are rounded, and a fraction short shows a scrollbar.
        let height = f32::from(state.content_height()).ceil().clamp(min, max);
        let empty = state.text().is_empty();
        div()
            .relative()
            .rounded(ui::radius::MD)
            .border_1()
            .border_color(if focused { c.accent } else { c.input })
            .bg(c.background)
            .overflow_hidden()
            .child(div().id(id).h(px(height)).child(editor.clone()))
            .when(empty, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .left(px(12.))
                        .right(px(12.))
                        .text_size(px(14.5))
                        .text_color(c.muted_foreground)
                        .child(placeholder),
                )
            })
    }

    /// The soft clock: the time left, then the time over in the warning colour.
    fn render_clock(&self, c: ui::Colors) -> Option<AnyElement> {
        let (time, spent) = self.shown_time()?;
        let (text, over) = if spent <= time {
            (format!("{} left", question::clock(time - spent)), false)
        } else {
            (format!("{} over", question::clock(spent - time)), true)
        };
        let tip = format!(
            "A guide, not a limit: about {} for this question. Nothing moves on or locks when it runs out.",
            question::time_text(time)
        );
        Some(
            div()
                .id("learn-question-clock")
                .flex()
                .items_center()
                .gap_1()
                .text_style(ui::Type::Caption)
                .text_color(if over { c.warning } else { c.muted_foreground })
                .child(ui::Icon::new("clock").size_px(px(12.)).color(if over { c.warning } else { c.muted_foreground }))
                .child(text)
                .tooltip(ui::tip(tip))
                .into_any_element(),
        )
    }

    pub(super) fn render_test(&self, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.test_run else { return div().into_any_element() };
        let Some((li, _, test)) = self.test_now() else { return div().into_any_element() };
        let data = &self.library.lessons[li];
        let total = test.questions.len();
        let finished = run.grades.is_some();
        let unanswered = self.unanswered(cx);
        let width = (self.content_width() - 48. - 48.).min(640. - 48.);
        // A placement numbers only the questions it has asked.
        let shown_number =
            run.placement.as_ref().and_then(|p| p.asked.iter().position(|&i| i == run.index)).map_or(run.index + 1, |k| k + 1);
        let kind = if test.recheck {
            "Re-check".to_owned()
        } else if test.is_review() {
            "Review".to_owned()
        } else {
            test.kind.label().to_owned()
        };
        let status = if run.results {
            format!("{} · {kind} · results", test.title)
        } else if finished {
            format!("{} · reviewing question {} of {total}", test.title, run.index + 1)
        } else if run.placement.is_some() {
            // The title already says it's a placement ("Placement <lesson>").
            if test.title.to_lowercase().contains("placement") {
                format!("{} · question {shown_number}", test.title)
            } else {
                format!("{} · placement · question {shown_number}", test.title)
            }
        } else {
            format!("{} · question {} of {total}", test.title, run.index + 1)
        };
        let bar = div()
            .flex_none()
            .h(px(40.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .child(
                ui::Button::new("learn-end-test")
                    .icon("arrow-left")
                    .ghost()
                    .tooltip(if finished {
                        "Back · Esc"
                    } else {
                        "Leave test · Esc: your answers are kept; you can change them until you finish"
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.end_test(cx))),
            )
            .child(div().min_w_0().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(status));
        // Every question by number: the one shown, those answered (or, once
        // finished, right, partly right, wrong and waiting), and the results at the end.
        let mut strip = div().flex().flex_wrap().items_center().justify_center().gap_1();
        let order: Vec<usize> = match &run.placement {
            Some(p) => p.asked.clone(),
            None => (0..test.questions.len()).collect(),
        };
        // Questions sharing a stimulus sit together in one frame.
        let mut frame: Option<(String, Div)> = None;
        for (k, &i) in order.iter().enumerate() {
            let q = &test.questions[i];
            let answered = run.answers.get(i).is_some_and(|a| a.is_answered(q, cx));
            let number = if run.placement.is_some() { k + 1 } else { i + 1 };
            let mut button = ui::Button::new(("learn-question", i)).label(number.to_string()).selected(!run.results && i == run.index);
            let (styled, tip) = match (finished, q.grade(), answered) {
                (true, Some(g), _) if g >= 0.999 => (button.colors(c.success.opacity(0.16), c.success), "Right"),
                (true, Some(g), _) if g <= 0.001 => (button.colors(c.danger.opacity(0.14), c.danger), "Wrong"),
                (true, Some(_), _) => (button.colors(c.warning.opacity(0.16), c.warning), "Partly right"),
                (true, None, _) if q.is_answered() => (button.outline(), "Waiting for a grade"),
                (false, _, true) => (button.secondary(), "Answered"),
                _ if !q.is_supported() => (button.ghost(), "Not supported yet"),
                _ => (button.ghost(), "Not answered yet"),
            };
            button = styled;
            let tip = if run.answers.get(i).is_some_and(|a| a.dont_know) && !finished { "I don't know" } else { tip };
            let button = button.tooltip(tip).on_click(cx.listener(move |this, _, window, cx| this.go_to_question(i, window, cx)));
            let group = q.group.clone().filter(|_| run.placement.is_none() && group_of(&test.questions, i).is_some());
            match (group, frame.take()) {
                (Some(g), Some((open, members))) if open == g => frame = Some((g, members.child(button))),
                (g, open) => {
                    if let Some((_, members)) = open {
                        strip = strip.child(members);
                    }
                    match g {
                        Some(g) => {
                            frame = Some((
                                g,
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_1()
                                    .py(px(2.))
                                    .rounded(ui::radius::LG)
                                    .border_1()
                                    .border_color(c.border)
                                    .child(button),
                            ))
                        }
                        None => strip = strip.child(button),
                    }
                }
            }
        }
        if let Some((_, members)) = frame.take() {
            strip = strip.child(members);
        }
        if finished {
            strip = strip.child(
                ui::Button::new("learn-question-results")
                    .label("Results")
                    .icon("target")
                    .selected(run.results)
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.show_results(cx))),
            );
        }
        let card = ui::Card::new().w_full().max_w(px(640.)).p_6().flex().flex_col().gap_4().bg(super::render::card_fill(c));
        let content = if run.results {
            self.render_results(card, c, cx)
        } else if let Some(question) = test.questions.get(run.index) {
            let objective = test.objective_of(question).map(str::to_owned);
            let bloom = question.bloom.or_else(|| objective.as_deref().and_then(|o| data.atom_named(o)).and_then(|i| data.atoms[i].bloom));
            let answer = run.answers.get(run.index);
            let mut card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when_some(objective, |d, o| d.child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(o)))
                    .when_some(bloom, |d, b| d.child(ui::Badge::new(b.label())))
                    .child(ui::Badge::new(format!("Difficulty {}/5", question.difficulty)))
                    .children(self.render_clock(c))
                    // Where the question comes from: a small link, out of the way (Macklin:
                    // "tiny link to source attribution/note for each question; not distracting").
                    .when_some(question.source.clone(), |d, source| {
                        let target = learn::props::link_target(&source);
                        let shown = if target.starts_with("http") {
                            target.split('/').nth(2).unwrap_or("source").trim_start_matches("www.").to_owned()
                        } else {
                            learn::props::link_name(&source)
                        };
                        d.child(div().flex_1()).child(
                            div()
                                .id("learn-question-source")
                                .flex()
                                .items_center()
                                .gap_1()
                                .max_w(px(220.))
                                .cursor_pointer()
                                .text_style(ui::Type::Caption)
                                .text_color(c.muted_foreground)
                                .hover(|s| s.text_color(c.foreground))
                                .child(ui::Icon::new("link").size_px(px(11.)).color(c.muted_foreground))
                                .child(div().min_w_0().truncate().child(shown))
                                .tooltip(ui::tip(format!("Source: {target}")))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(super::pane::LearnEvent::Chat(crate::chat::ChatEvent::OpenLink {
                                        target: target.clone(),
                                        options: Default::default(),
                                    }))
                                })),
                        )
                    }),
            );
            // A re-check says what it aims at; a placement how far it is.
            if test.recheck && run.index == order.first().copied().unwrap_or(0) && !finished {
                let aims = if test.targets.is_empty() {
                    "A short re-check with new questions, after the repair.".to_owned()
                } else {
                    format!("Aims at: {}", test.targets.join("; "))
                };
                card = card.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(ui::radius::MD)
                        .bg(c.surface_sunken)
                        .child(ui::Badge::new("Re-check").tone(ui::Tone::Accent))
                        .child(div().flex_1().min_w_0().text_style(ui::Type::Small).text_color(c.muted_foreground).child(aims)),
                );
            }
            if let Some(p) = &run.placement {
                let decided = p.plan.decided();
                let line = match p.plan.stop {
                    Some(learn::placement::Stop::Time) => "Time's up: finish to see where you start.".to_owned(),
                    Some(_) => format!("Placed: {decided} of {} skills decided. Finish to see where you start.", p.plan.skills.len()),
                    None => format!(
                        "Each question is chosen from your answers so far · {decided} of {} skills decided · one wrong answer never decides",
                        p.plan.skills.len()
                    ),
                };
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line))
                        .child(ui::Progress::new(decided as f32 / p.plan.skills.len().max(1) as f32).height(px(3.))),
                );
            }
            let stimulus = group_of(&test.questions, run.index).filter(|_| run.placement.is_none());
            let prompt = match &stimulus {
                Some((members, shared)) => {
                    let numbers = format!("Questions {}–{}", members.first().map_or(0, |m| m + 1), members.last().map_or(0, |m| m + 1));
                    let first = members.first().copied().unwrap_or(run.index);
                    let shared_text =
                        if shared.is_empty() && run.index != first { test.questions[first].prompt.clone() } else { shared.clone() };
                    if !shared_text.is_empty() {
                        card = card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .px_4()
                                .py_3()
                                .rounded(ui::radius::LG)
                                .border_1()
                                .border_color(c.border)
                                .bg(c.surface_sunken)
                                .child(Self::caption(
                                    c,
                                    if shared.is_empty() {
                                        format!("{numbers} share this (from question {})", first + 1)
                                    } else {
                                        format!("{numbers} share this")
                                    },
                                ))
                                .child(self.text(format!("{}#group#{}", test.path, first), &shared_text, width - 34., cx)),
                        );
                    } else {
                        card = card.child(Self::caption(c, format!("{numbers} share one stimulus")));
                    }
                    own_prompt(question, shared)
                }
                None => question.prompt.clone(),
            };
            let mut card =
                card.child(div().text_color(c.foreground).child(self.text(format!("{}#{}", test.path, run.index), &prompt, width, cx)));
            card = match &question.kind {
                Kind::MultipleChoice { options, correct } => {
                    let chosen = answer.and_then(|a| a.chosen);
                    let mut list = div().flex().flex_col().gap(px(2.));
                    for (i, option) in options.iter().enumerate() {
                        let letter = (b'A' + i as u8) as char;
                        // The option as Markdown (math and code), after its letter.
                        let content = div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(c.muted_foreground)
                                    .child(format!("{letter}.")),
                            )
                            .child(div().flex_1().min_w_0().child(self.markdown(
                                format!("{}#{}#option{i}", test.path, run.index),
                                option,
                                width - 90.,
                                cx,
                            )));
                        let mut row = ui::ChoiceRow::new(("learn-option", i), format!("{letter}. {option}"))
                            .content(content)
                            .shortcut(i + 1)
                            .selected(chosen == Some(i))
                            .disabled(finished);
                        if finished && i == *correct {
                            row = row.description("Correct answer");
                        } else if finished && chosen == Some(i) {
                            row = row.description("Your answer");
                        }
                        list = list.child(row.on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx))));
                    }
                    card.child(list)
                }
                Kind::FreeResponse if !finished => match answer.and_then(|a| a.written.as_ref()) {
                    Some(written) => {
                        card.child(div().flex().flex_col().gap_1().child(Self::caption(c, "Your answer")).child(Self::note_frame(
                            "learn-answer-box",
                            written,
                            ANSWER_HEIGHT,
                            "Write your answer. Markdown works: lists, `code`, $math$.",
                            c,
                            window,
                            cx,
                        )))
                    }
                    None => card,
                },
                Kind::Code { .. } if !finished => self.render_code_box(card, question, answer, c, cx),
                Kind::FreeResponse | Kind::Code { .. } => card,
                Kind::Unsupported(kind) => card.child(
                    div()
                        .text_style(ui::Type::Small)
                        .text_color(c.muted_foreground)
                        .child(format!("This question type ({kind}) isn't supported yet.")),
                ),
            };
            if finished {
                card = self.render_answer_review(card, question, run.index, c, width, window, cx);
            } else if question.is_supported()
                && let Some(answer) = answer
            {
                let dont_know = answer.dont_know;
                card =
                    card.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x_3()
                            .gap_y_1()
                            .child(
                                ui::Button::new("learn-dont-know")
                                    .label("I don't know")
                                    .leading(ui::Icon::new("circle-question-mark"))
                                    .ghost()
                                    .selected(dont_know)
                                    .shortcut("D")
                                    .tooltip_with(ui::Tip::new(if dont_know { "Take back I don't know" } else { "I don't know" }).detail(
                                        "Counts as answered and not known: no guessing needed, and it costs nothing a guess wouldn't",
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| this.dont_know(cx))),
                            )
                            .when(dont_know, |d| {
                                d.child(div().flex_1().min_w(px(200.)).text_style(ui::Type::Small).text_color(c.muted_foreground).child(
                                    match &question.kind {
                                        Kind::MultipleChoice { .. } => "Counted as not known. Choose an option to answer instead.",
                                        Kind::FreeResponse => "Counted as not known. Write an answer to replace it.",
                                        _ => "Counted as not known. Submit code to replace it.",
                                    },
                                ))
                            }),
                    );
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(Self::caption(c, "Your thinking"))
                        .child(Self::note_frame(
                            "learn-thoughts-box",
                            &answer.thoughts,
                            THOUGHTS_HEIGHT,
                            "How are you working it out? Your steps, guesses and doubts.",
                            c,
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .text_style(ui::Type::Caption)
                                .text_color(c.muted_foreground)
                                .child("What you thought while solving it shows where an explanation needs to go next."),
                        ),
                );
            }
            // Previous and Next; Finish on the last question once all are answered.
            // The arrow keys show in their tooltips, not beside the chevrons.
            let last = self.test_at_end();
            let checking = run.answers.iter().any(|a| a.checking);
            let placing = run.placement.is_some() && !finished;
            let forward = if placing && last {
                ui::Button::new("learn-finish-test")
                    .label("Finish placement")
                    .primary()
                    .shortcut("Return")
                    .disabled(checking)
                    .tooltip("See where you start; the questions not asked stay unused")
                    .on_click(cx.listener(|this, _, window, cx| this.finish_test(window, cx)))
            } else if placing {
                let next = ui::Button::new("learn-next-question")
                    .label("Next")
                    .trailing_icon("chevron-right")
                    .tooltip_with(ui::Tip::new("The next question, chosen from your answers").shortcut("⌘↵"))
                    .disabled(!answer.is_some_and(|a| a.is_answered(question, cx)))
                    .on_click(cx.listener(|this, _, window, cx| this.step_question(1, window, cx)));
                if answer.is_some_and(|a| a.is_answered(question, cx)) { next.primary() } else { next.outline() }
            } else if last && finished {
                ui::Button::new("learn-next-question")
                    .label("Results")
                    .primary()
                    .shortcut("Return")
                    .on_click(cx.listener(|this, _, _, cx| this.show_results(cx)))
            } else if last {
                ui::Button::new("learn-finish-test")
                    .label(if test.is_review() {
                        "Finish review"
                    } else if test.is_practice() {
                        "Finish practice"
                    } else {
                        "Finish test"
                    })
                    .primary()
                    .shortcut("Return")
                    .disabled(unanswered > 0 || checking)
                    .tooltip("Your answers can't be changed after this")
                    .on_click(cx.listener(|this, _, window, cx| this.finish_test(window, cx)))
            } else {
                let next = ui::Button::new("learn-next-question")
                    .label("Next")
                    .trailing_icon("chevron-right")
                    .tooltip_with(ui::Tip::new("Next question").shortcut("⌘↵"))
                    .on_click(cx.listener(|this, _, window, cx| this.step_question(1, window, cx)));
                if answer.is_some_and(|a| a.is_answered(question, cx)) || finished { next.primary() } else { next.outline() }
            };
            let hint = (!finished && last && unanswered > 0 && !placing).then(|| {
                div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(match unanswered {
                    1 => "1 question still needs an answer.".to_owned(),
                    n => format!("{n} questions still need an answer."),
                })
            });
            // A placement can stop early once something is answered.
            let early = (placing && !last && unanswered == 0).then(|| {
                ui::Button::new("learn-finish-early")
                    .label("Finish now")
                    .ghost()
                    .tooltip("Stop here: what you've answered places you")
                    .on_click(cx.listener(|this, _, window, cx| this.finish_test(window, cx)))
            });
            let first_shown = run.placement.as_ref().map_or(run.index == 0, |p| p.asked.first() == Some(&run.index));
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        ui::Button::new("learn-previous-question")
                            .label("Previous")
                            .icon("chevron-left")
                            .ghost()
                            .tooltip_with(ui::Tip::new("Previous question").shortcut("←"))
                            .disabled(first_shown)
                            .on_click(cx.listener(|this, _, window, cx| this.step_question(-1, window, cx))),
                    )
                    .child(div().flex().items_center().gap_3().children(hint).children(early).child(forward)),
            );
            card.children(self.render_notice(c)).into_any_element()
        } else {
            div().into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .id("learn-test")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .child(div().w_full().max_w(px(640.)).child(strip))
                    .child(content),
            )
            .into_any_element()
    }

    /// A code question being answered: its file in the plain code editor,
    /// Open in Code, and Submit (which runs its check).
    fn render_code_box(
        &self,
        card: ui::Card,
        question: &Question,
        answer: Option<&Answer>,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> ui::Card {
        let Kind::Code { file, check, language, .. } = &question.kind else { return card };
        let Some(answer) = answer else { return card };
        let Some(code) = &answer.code else {
            return card.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!("Opening {file}…")));
        };
        let editor = code.editor.read(cx);
        let lines = editor.rope().len_lines() as f32;
        let height = (lines * 20. + 24.).clamp(CODE_HEIGHT.0, CODE_HEIGHT.1);
        let text = editor.rope().to_string();
        let submitted = question.response.as_ref().filter(|_| question.is_answered()).map(|r| r.answer.clone());
        let edited = submitted.as_ref().is_some_and(|s| s.trim_end() != text.trim_end());
        let state = match (&submitted, edited, answer.checking) {
            (_, _, true) => "Running the check…".to_owned(),
            (None, _, _) => match check {
                Some(_) => "Not submitted yet. Submit saves it and runs the check.".to_owned(),
                None => "Not submitted yet.".to_owned(),
            },
            (Some(_), true, _) => "Edited since you submitted it: submit again to send this version.".to_owned(),
            (Some(_), false, _) => match question.response.as_ref().and_then(|r| r.check.as_ref()) {
                Some(run) if run.passed => "Submitted · the check passed.".to_owned(),
                Some(run) => format!("Submitted · the check failed ({}).", if run.status.is_empty() { "fail" } else { &run.status }),
                None => "Submitted.".to_owned(),
            },
        };
        let check_output = question.response.as_ref().and_then(|r| r.check.clone()).filter(|r| !r.output.trim().is_empty() && !edited);
        card.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(ui::Icon::new("code").size_px(px(13.)).color(c.muted_foreground))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(crate::code::MONO)
                                .text_size(px(12.))
                                .text_color(c.muted_foreground)
                                .child(file.clone()),
                        )
                        .child(div().flex_1())
                        .child(ui::Badge::new(language.clone()))
                        .child(
                            ui::Button::new("learn-open-in-code")
                                .label("Open in Code")
                                .icon("external-link")
                                .ghost()
                                .tooltip("The same file in the Code applet, to run it or work on it there")
                                .on_click(cx.listener(|this, _, _, cx| this.open_question_file(cx))),
                        ),
                )
                .child(
                    div()
                        .h(px(height))
                        .rounded(ui::radius::MD)
                        .border_1()
                        .border_color(c.input)
                        .overflow_hidden()
                        .child(code.editor.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_style(ui::Type::Small)
                                .text_color(if edited { c.warning } else { c.muted_foreground })
                                .child(state),
                        )
                        .child(
                            ui::Button::new("learn-submit-code")
                                .label(if submitted.is_some() { "Submit again" } else { "Submit" })
                                .icon(if check.is_some() { "play" } else { "check" })
                                .when(submitted.is_none() || edited, |b| b.primary())
                                .when(submitted.is_some() && !edited, |b| b.outline())
                                .disabled(answer.checking)
                                .tooltip(match check {
                                    Some(command) => format!("Saves the file and runs its check: {command}"),
                                    None => "Saves the file and records this code as your answer".to_owned(),
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.submit_code(cx))),
                        ),
                )
                .when_some(check_output, |d, run| d.child(Self::check_output(run, c))),
        )
    }

    /// A check's output, monospace, under its result.
    pub(super) fn check_output(run: question::CheckRun, c: ui::Colors) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(Self::caption(
                c,
                if run.passed {
                    "Check output (passed)".to_owned()
                } else {
                    format!("Check output ({})", if run.status.is_empty() { "failed" } else { &run.status })
                },
            ))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(ui::radius::MD)
                    .bg(c.surface_sunken)
                    .font_family(crate::code::MONO)
                    .text_size(px(12.))
                    .text_color(c.foreground)
                    .max_h(px(220.))
                    .overflow_hidden()
                    .children(run.output.lines().take(60).map(|l| div().child(if l.is_empty() { " ".to_owned() } else { l.to_owned() }))),
            )
    }

    /// A finished test's question reviewed: what was answered, the
    /// grade (or Grade it myself), the reference and solution, the tutor's
    /// review, and the thoughts last.
    fn render_answer_review(
        &self,
        mut card: ui::Card,
        question: &Question,
        index: usize,
        c: ui::Colors,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> ui::Card {
        let Some(run) = &self.test_run else { return card };
        let Some((_, _, test)) = self.test_now() else { return card };
        let key = format!("{}#{}", test.path, index);
        let response = question.response.as_ref();
        let dont_know = response.is_some_and(|r| r.dont_know);
        if dont_know && !matches!(question.kind, Kind::MultipleChoice { .. }) {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Self::caption(c, "Your answer"))
                    .child(div().text_color(c.muted_foreground).child("You said you didn't know.")),
            );
        }
        match &question.kind {
            _ if dont_know => {}
            Kind::FreeResponse => {
                let answer = response.map(|r| r.answer.trim()).unwrap_or_default();
                card = card.child(div().flex().flex_col().gap_1().child(Self::caption(c, "Your answer")).child(if answer.is_empty() {
                    div().text_color(c.muted_foreground).child("Not answered.").into_any_element()
                } else {
                    self.text(format!("{key}#answer"), answer, width, cx).into_any_element()
                }));
            }
            Kind::Code { language, .. } => {
                let answer = response.map(|r| r.answer.clone()).unwrap_or_default();
                card = card.child(div().flex().flex_col().gap_1().child(Self::caption(c, "Your code, as submitted")).child(
                    if answer.trim().is_empty() {
                        div().text_color(c.muted_foreground).child("Not submitted.").into_any_element()
                    } else {
                        self.text(format!("{key}#code"), &question::fenced(&answer, language), width, cx).into_any_element()
                    },
                ));
                if let Some(run) = response.and_then(|r| r.check.clone()) {
                    card = if run.output.trim().is_empty() {
                        card.child(Self::caption(
                            c,
                            if run.passed { "The check passed.".to_owned() } else { format!("The check failed ({}).", run.status) },
                        ))
                    } else {
                        card.child(Self::check_output(run, c))
                    };
                }
            }
            _ => {}
        }
        // The grade: the app's for multiple choice, else the tutor's or the learner's, or waiting.
        let grade = question.grade();
        let graded_by = response.and_then(|r| r.graded);
        match (&question.kind, grade) {
            (Kind::MultipleChoice { correct, .. }, _) => {
                let chosen = response.and_then(|r| r.chosen);
                let right = chosen == Some(*correct);
                card = card.child(div().text_style(ui::Type::BodyStrong).text_color(if right { c.success } else { c.danger }).child(
                    match chosen {
                        _ if right => "Correct.".to_owned(),
                        None if dont_know => format!("You didn't know: the answer is {}.", (b'A' + *correct as u8) as char),
                        Some(_) => format!("Not quite: the answer is {}.", (b'A' + *correct as u8) as char),
                        None => format!("Not answered: the answer is {}.", (b'A' + *correct as u8) as char),
                    },
                ));
            }
            (_, Some(_)) if dont_know => {
                card = card.child(
                    div()
                        .text_style(ui::Type::BodyStrong)
                        .text_color(c.muted_foreground)
                        .child("Not known · it counts as a wrong answer, with no guess rate"),
                );
            }
            (_, Some(g)) => {
                let color = if g >= 0.999 {
                    c.success
                } else if g <= 0.001 {
                    c.danger
                } else {
                    c.warning
                };
                let disputed = response.map(|r| r.disputed.trim().to_owned()).filter(|d| !d.is_empty());
                let open = run.disputing.as_ref().filter(|(i, _)| *i == index).map(|(_, e)| e.clone());
                let can_dispute = graded_by == Some(Grader::Tutor) && disputed.is_none();
                card = card.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().min_w(px(200.)).text_style(ui::Type::BodyStrong).text_color(color).child(format!(
                            "{} · {}{}",
                            grade_words(g),
                            graded_by.map(Grader::label).unwrap_or("graded"),
                            if (0.001..0.999).contains(&g) { format!(" ({})", percent(g)) } else { String::new() }
                        )))
                        .when(can_dispute, |d| {
                            d.child(
                                ui::Button::new("learn-test-disagree")
                                    .label("Disagree")
                                    .ghost()
                                    .selected(open.is_some())
                                    .tooltip("Tell the tutor why you think this grade is wrong")
                                    .on_click(cx.listener(move |this, _, window, cx| this.start_test_dispute(index, window, cx))),
                            )
                        }),
                );
                if let Some(reason) = disputed {
                    card = card.child(div().flex().items_start().gap_2().text_style(ui::Type::Small).text_color(c.muted_foreground).child(div().pt(px(2.)).child(ui::Icon::new("message-square-warning").size(ui::IconSize::Xs).color(c.muted_foreground))).child(div().flex_1().min_w_0().child(format!("You disagreed: “{reason}”. The tutor grades it again with your reason; if you still disagree, your own grade stands."))));
                }
                if let Some(editor) = open {
                    let empty = editor.read(cx).text().trim().is_empty();
                    card =
                        card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .p_3()
                                .rounded(ui::radius::MD)
                                .bg(c.surface_sunken)
                                .child(
                                    div()
                                        .text_style(ui::Type::Small)
                                        .text_color(c.muted_foreground)
                                        .child("Why is the grade wrong? Point to your answer, the rubric or the reference."),
                                )
                                .child(Self::note_frame("learn-test-dispute-box", &editor, (64., 180.), "Your reason", c, window, cx))
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(
                                            ui::Button::new("learn-test-dispute-send")
                                                .label("Send to the tutor")
                                                .primary()
                                                .disabled(empty)
                                                .on_click(cx.listener(|this, _, _, cx| this.send_test_dispute(cx))),
                                        )
                                        .child(
                                            ui::Button::new("learn-test-dispute-cancel").label("Cancel").ghost().shortcut("Esc").on_click(
                                                cx.listener(move |this, _, window, cx| this.start_test_dispute(index, window, cx)),
                                            ),
                                        ),
                                ),
                        );
                }
            }
            (_, None) if question.is_answered() => {
                let open = run.self_grading == Some(index);
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .text_style(ui::Type::Body)
                                .text_color(c.muted_foreground)
                                .child("Waiting for a grade: the lesson's tutor grades it, or you can."),
                        )
                        .child(
                            ui::Button::new("learn-grade-myself")
                                .label("Grade it myself")
                                .outline()
                                .selected(open)
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_self_grade(index, cx))),
                        ),
                );
                if open {
                    let mut panel = div().flex().flex_col().gap_2().p_3().rounded(ui::radius::MD).border_1().border_color(c.border);
                    if !question.answer.is_empty() {
                        panel = panel.child(Self::caption(c, "Reference answer")).child(self.text(
                            format!("{key}#reference-grading"),
                            &question.answer,
                            width - 32.,
                            cx,
                        ));
                    }
                    if !question.rubric.is_empty() {
                        panel = panel.child(Self::caption(c, "Rubric")).child(self.text(
                            format!("{key}#rubric"),
                            &question.rubric,
                            width - 32.,
                            cx,
                        ));
                    }
                    panel = panel.child(Self::caption(c, "Compare your answer with these. How did you do?")).child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                ui::Button::new("learn-self-right")
                                    .label("Right")
                                    .icon("check")
                                    .on_click(cx.listener(move |this, _, _, cx| this.self_grade(index, 1., cx))),
                            )
                            .child(
                                ui::Button::new("learn-self-partly")
                                    .label("Partly")
                                    .on_click(cx.listener(move |this, _, _, cx| this.self_grade(index, 0.5, cx))),
                            )
                            .child(
                                ui::Button::new("learn-self-wrong")
                                    .label("Wrong")
                                    .icon("x")
                                    .on_click(cx.listener(move |this, _, _, cx| this.self_grade(index, 0., cx))),
                            ),
                    );
                    card = card.child(panel);
                }
            }
            _ => {}
        }
        if let Some(r) = response.filter(|r| r.over > 0) {
            card =
                card.child(Self::caption(c, format!("Took {} ({} over its time).", question::clock(r.seconds), question::clock(r.over))));
        }
        // Then, in order: the reference answer (once Grade it myself isn't
        // showing it) and the solution, the tutor's review (feedback and
        // explanation), and last, under a divider, the learner's thinking.
        let showing_reference = run.self_grading == Some(index) && grade.is_none();
        let card = card
            .when(!question.answer.is_empty() && !showing_reference, |d| {
                d.child(div().flex().flex_col().gap_1().child(Self::caption(c, "Reference answer")).child(self.text(
                    format!("{key}#reference"),
                    &question.answer,
                    width,
                    cx,
                )))
            })
            .when(!question.solution.is_empty(), |d| {
                d.child(div().flex().flex_col().gap_1().child(Self::caption(c, "Solution")).child(self.text(
                    format!("{key}#solution"),
                    &question.solution,
                    width,
                    cx,
                )))
            })
            .when_some(response.map(|r| r.feedback.trim()).filter(|f| !f.is_empty()), |d, feedback| {
                d.child(div().flex().flex_col().gap_1().child(Self::caption(c, "Feedback")).child(self.text(
                    format!("{key}#feedback"),
                    feedback,
                    width,
                    cx,
                )))
            })
            .when(!question.explanation.is_empty(), |d| d.child(self.text(format!("{key}#why"), &question.explanation, width, cx)));
        card.when_some(response.map(|r| r.thoughts.trim()).filter(|t| !t.is_empty()), |d, thoughts| {
            d.child(ui::separator(cx)).child(div().flex().flex_col().gap_1().child(Self::caption(c, "Your thinking")).child(self.text(
                format!("{key}#thoughts"),
                thoughts,
                width,
                cx,
            )))
        })
    }

    /// The results: the score and each skill's rating, or the answers still
    /// waiting for grades.
    fn render_results(&self, card: ui::Card, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.test_run else { return div().into_any_element() };
        let Some((_, _, test)) = self.test_now() else { return div().into_any_element() };
        let grades = run.grades.as_deref().unwrap_or_default();
        let waiting = test.waiting();
        let placement = test.kind == learn::test_atom::TestKind::Placement;
        let heading = if placement {
            "Placement finished"
        } else if test.recheck {
            "Re-check finished"
        } else if test.is_review() {
            "Review finished"
        } else if test.is_practice() {
            "Practice finished"
        } else {
            "Test finished"
        };
        let mut card = card.child(div().text_style(ui::Type::Heading).child(heading));
        // A practice: how it went, what it counts for, and what comes back.
        if test.is_practice() && !test.is_grading() {
            let missed = learn::practice::missed(test).len();
            let asked = test.questions.iter().filter(|q| q.is_supported() && q.grade().is_some()).count();
            let (li, practice) = match self.test_now() {
                Some((li, ti, t)) => (li, t.review_of.as_deref().and_then(|r| self.library.lessons[li].test_named(r)).unwrap_or(ti)),
                None => (0, 0),
            };
            let due = self
                .library
                .lessons
                .get(li)
                .and_then(|d| d.tests.get(practice))
                .filter(|p| learn::practice::is_scheduled(p))
                .and_then(|p| p.memory.due);
            let back = match due {
                Some(due) if due > chrono::Utc::now() => format!(
                    " The missed ones come back for review in {}: the course's Practice tab lists them.",
                    learn::schedule::short_interval(due - chrono::Utc::now())
                ),
                Some(_) => " The missed ones are due for review on the course's Practice tab.".to_owned(),
                None => String::new(),
            };
            let tutor = if missed > 0 && !test.is_review() { " The tutor has your answers and will send corrections." } else { "" };
            let line = format!(
                "{} of {asked} right. Practice doesn't count toward mastery: the skill's check measures it.{back}{tutor}",
                asked - missed
            );
            card = card.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px_3()
                    .py_2p5()
                    .rounded(ui::radius::LG)
                    .bg(c.surface_sunken)
                    .child(div().pt(px(2.)).child(ui::Icon::new("pencil-line").size(ui::IconSize::Sm).color(c.accent)))
                    .child(div().flex_1().min_w_0().text_style(ui::Type::Body).child(line)),
            );
        }
        if test.is_practice() && !test.is_grading() {
            return card.child(self.results_actions(cx)).children(self.render_notice(c)).into_any_element();
        }
        // A placement says where the learner starts: what it set aside, and the first skill not.
        if placement && !test.is_grading() {
            let now = chrono::Utc::now();
            if let Some((li, _, _)) = self.test_now() {
                let data = &self.library.lessons[li];
                let skills: Vec<usize> = test.tests.iter().filter_map(|s| data.atom_named(s)).collect();
                let aside: Vec<String> =
                    skills.iter().filter(|&&s| data.is_set_aside(&self.scheduler, s, now)).map(|&s| data.atoms[s].title.clone()).collect();
                let start = data.current_skill(&self.scheduler, now).map(|s| data.atoms[s].title.clone());
                let line = match (start, aside.is_empty()) {
                    (Some(start), false) => format!(
                        "You start at {start}. Set aside as passed or placed: {}. Later work keeps measuring them.",
                        aside.join(", ")
                    ),
                    (Some(start), true) => format!("You start at {start}: nothing was settled above it yet."),
                    (None, _) => "Every skill it asked about is passed or placed.".to_owned(),
                };
                card = card.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .px_3()
                        .py_2p5()
                        .rounded(ui::radius::LG)
                        .bg(c.surface_sunken)
                        .child(div().pt(px(2.)).child(ui::Icon::new("compass").size(ui::IconSize::Sm).color(c.accent)))
                        .child(div().flex_1().min_w_0().text_style(ui::Type::Body).child(line)),
                );
            }
        }
        if test.is_grading() {
            card = card.child(div().text_style(ui::Type::Body).text_color(c.muted_foreground).child(format!(
                "Waiting for grades on {}. The lesson's tutor grades written answers and code; you can grade one yourself meanwhile. The test is scored once every answer has a grade.",
                super::render::count(waiting.len(), "answer", "answers")
            )));
            for &i in &waiting {
                let q = &test.questions[i];
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(
                            ui::ListItem::new(("learn-waiting", i), format!("Question {}", i + 1)).icon("clock").description(
                                match q.kind {
                                    Kind::Code { .. } => "Code · waiting for a grade",
                                    _ => "Written answer · waiting for a grade",
                                },
                            ),
                        ))
                        .child(ui::Button::new(("learn-grade-waiting", i)).label("Grade it myself").outline().on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.go_to_question(i, window, cx);
                                this.toggle_self_grade(i, cx);
                            },
                        ))),
                );
            }
        } else {
            card = card.child(div().text_style(ui::Type::Body).text_color(c.muted_foreground).child(match test.score {
                Some(score) => format!("Score {} (weighted by difficulty). Each skill below is scored from its questions. Choose a question number to see its answer and explanation.", percent(score)),
                None => "No questions were answered.".to_owned(),
            }));
            for (index, (grade, next)) in grades.iter().enumerate() {
                let right = learn::log::tally(grade.correct);
                card = card.child(ui::ListItem::new(("learn-grade", index), grade.skill.clone()).icon("target").description(
                    match (next.starts_with('\u{0}'), learn::grading::next_words(next)) {
                        (true, Some(words)) => format!("{right} of {} right · {words}", grade.answered),
                        (_, None) => format!("{right} of {} right · rated {}", grade.answered, grade.rating.label()),
                        (false, Some(words)) => format!("{right} of {} right · rated {} · {words}", grade.answered, grade.rating.label()),
                    },
                ));
            }
        }
        card.child(self.results_actions(cx)).children(self.render_notice(c)).into_any_element()
    }

    /// Review answers and Done, under the results.
    fn results_actions(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .gap_2()
            .child(
                ui::Button::new("learn-review-answers")
                    .label("Review answers")
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| this.go_to_question(0, window, cx))),
            )
            .child(
                ui::Button::new("learn-test-done")
                    .label("Done")
                    .primary()
                    .shortcut("Return")
                    .on_click(cx.listener(|this, _, _, cx| this.end_test(cx))),
            )
    }
}
