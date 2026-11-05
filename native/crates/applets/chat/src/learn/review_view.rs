//! The review screen's deck parts (docs/learn-language-courses.md, sections
//! 2 and 3): a taught card's first look (every field, then Continue; not
//! an FSRS review), and a `type` review's answer box (typed, compared with
//! the field, a near miss shown as a difference, then rated as any card).

use super::pane::LearnPane;
use super::render::card_fill;
use gpui_kit::*;
use learn::deck::ReviewKind;
use learn::typed::{Part, Verdict};
use ui::StyledExt as _;

impl LearnPane {
    /// The atom under review is a `type` review (not at its first look).
    pub(super) fn typing(&self) -> Option<(usize, usize)> {
        let (li, ai) = self.current()?;
        let data = &self.library.lessons[li];
        let card = data.atoms[ai].card.as_ref()?;
        (card.kind == ReviewKind::Type && !data.needs_first_look(ai)).then_some((li, ai))
    }

    /// The atom under review shows its first look.
    pub(super) fn first_look_shown(&self) -> bool {
        self.current().is_some_and(|(li, ai)| self.library.lessons[li].needs_first_look(ai))
    }

    /// A `type` review's answer box, made (and focused) when its card is reached.
    pub(super) fn ensure_answer_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.typing().is_none() {
            return;
        }
        let Some(session) = &mut self.session else { return };
        if session.answer.is_some() || session.checked.is_some() {
            return;
        }
        let pane = cx.entity().downgrade();
        let redraw = {
            let pane = pane.clone();
            move |_: String, _: &mut Window, cx: &mut App| {
                let _ = pane.update(cx, |_, cx| cx.notify());
            }
        };
        let input = cx.new(|cx| {
            let mut input = ui::TextInput::new("Type the answer", "", window, cx, redraw);
            input.on_key(move |key, window, cx| match key {
                ui::InputKey::Enter { .. } => {
                    let _ = pane.update(cx, |this, cx| this.check_answer(window, cx));
                    true
                }
                ui::InputKey::Escape => {
                    let _ = pane.update(cx, |this, cx| this.focus(window, cx));
                    true
                }
                _ => false,
            });
            input
        });
        session.answer = Some(input.clone());
        window.defer(cx, move |window, cx| ui::focus_input(&input, window, cx));
    }

    /// Whether the answer box has the keys.
    pub(super) fn answer_focused(&self, window: &Window, cx: &App) -> bool {
        self.session.as_ref().and_then(|s| s.answer.as_ref()).is_some_and(|a| a.read(cx).is_focused(window, cx))
    }

    /// Checks the typed answer against the review's back: its verdict and
    /// difference show with the answer, and the ratings follow.
    pub fn check_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.typing() else { return };
        let expected = self.library.lessons[li].atoms[ai].answer.clone();
        let Some(session) = &mut self.session else { return };
        let typed = session.answer.as_ref().map(|a| a.read(cx).text(cx)).unwrap_or_default();
        session.checked = Some(learn::typed::check(&typed, &expected));
        session.typed = typed;
        session.answer = None;
        session.revealed = true;
        self.focus(window, cx);
        cx.notify();
    }

    /// Continue, after a first look: the card's schedule line gets `seen`
    /// (no FSRS review), the log a `first look` line (it counts as new),
    /// and its first review follows at the session's end or the next day.
    pub fn continue_first_look(&mut self, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.current() else { return };
        if !self.library.lessons[li].needs_first_look(ai) {
            return;
        }
        if let Err(error) = self.record_look(li, ai, cx) {
            self.notice = Some((error, true));
        }
        if let Some(mut session) = self.session.take() {
            session.reviewed += 1;
            session.revealed = false;
            self.pick_next(&mut session);
            self.session = Some(session);
        }
        cx.notify();
    }

    fn record_look(&mut self, li: usize, ai: usize, cx: &mut Context<Self>) -> Result<(), String> {
        let vault = self.vault.clone().ok_or("No vault is open.")?;
        let at = chrono::Utc::now();
        let local = chrono::Local::now().naive_local();
        let data = &mut self.library.lessons[li];
        let atom = &data.atoms[ai];
        let card = atom.card.clone().ok_or("Not a card.")?;
        let path = learn::deck::schedule_path(&card.deck);
        let existing = std::fs::read_to_string(vault.join(&path)).ok();
        let deck = card.deck.rsplit('/').next().unwrap_or(&card.deck).trim_end_matches(".md");
        let entry = learn::deck::Entry { memory: atom.memory, score: atom.last_score, seen: Some(at), suspended: card.suspended };
        let text = learn::deck::with_entry(existing.as_deref(), deck, &card.id, &card.review, &entry);
        let line = learn::log::look_line(local, &atom.title);
        if let Some(c) = &mut data.atoms[ai].card {
            c.seen = Some(at);
        }
        data.append_log(local, &line);
        data.done_today.0 += 1;
        let files = vec![(path, text), (data.log_path(), data.log.clone().unwrap_or_default())];
        self.save(files, cx);
        Ok(())
    }

    /// A first look: the card's every field, then Continue.
    pub(super) fn render_first_look(&self, li: usize, ai: usize, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let Some(card) = atom.card.as_ref() else { return div().into_any_element() };
        let deck = data.decks.iter().find(|d| d.path == card.deck);
        let text = deck.and_then(|d| Some(d.first_look(d.card(&card.id)?, card.sense.as_deref()))).unwrap_or_else(|| format!("{}\n\n{}", atom.question, atom.answer));
        let heading = deck.and_then(|d| d.card(&card.id)).map_or_else(|| atom.title.clone(), |c| c.heading.clone());
        let width = (self.content_width() - 48. - 48.).min(640. - 48.);
        ui::Card::new()
            .bg(card_fill(c))
            .w_full()
            .max_w(px(640.))
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(data.lesson.title.clone()))
                    .child(ui::Badge::new(if card.sense.is_some() { "New sense" } else { "First look" }).tone(ui::Tone::Accent)),
            )
            .child(div().text_style(ui::Type::Heading).child(heading))
            .child(self.text(format!("{}#first-look", atom.path), &text, width, cx))
            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Not a review: it comes back for its first review at the end of the session, or tomorrow."))
            .child(div().flex().child(ui::Button::new("learn-first-look-continue").label("Continue").primary().shortcut("Space").on_click(cx.listener(|this, _, _, cx| this.continue_first_look(cx)))))
            .children(self.render_notice(c))
            .into_any_element()
    }

    /// A `type` review's part of the card: the answer box, or what was
    /// typed against the answer.
    pub(super) fn render_answer_box(&self, c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session.as_ref()?;
        self.typing()?;
        if let Some(checked) = &session.checked {
            let tone = match checked.verdict {
                Verdict::Right => ui::Tone::Success,
                Verdict::Near => ui::Tone::Warning,
                Verdict::Wrong => ui::Tone::Danger,
            };
            let mut row = div().flex().flex_wrap().items_baseline().gap_x_1().text_style(ui::Type::Body).child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("You typed"));
            let mut typed = div().flex().flex_wrap().items_baseline();
            if session.typed.trim().is_empty() {
                row = row.child(div().text_color(c.muted_foreground).child("(nothing typed)"));
            } else {
                for part in &checked.parts {
                    typed = typed.child(match part {
                        Part::Same(t) => div().child(t.clone()),
                        Part::Missing(t) => div().text_color(c.success).underline().child(t.clone()),
                        Part::Extra(t) => div().text_color(c.danger).line_through().child(t.clone()),
                    });
                }
                row = row.child(typed);
            }
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex().items_center().gap_2().child(ui::Badge::new(checked.verdict.label()).tone(tone)).child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(match checked.verdict {
                        Verdict::Right => "What you typed matches.".to_owned(),
                        Verdict::Near => "A near miss: missing letters underlined, extra ones struck out.".to_owned(),
                        Verdict::Wrong => format!("The answer is {}.", checked.expected),
                    })))
                    .child(row)
                    .into_any_element(),
            );
        }
        let input = session.answer.as_ref()?;
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(ui::TextField::input(input)))
                .child(ui::Button::new("learn-check-answer").label("Check").primary().shortcut("Return").on_click(cx.listener(|this, _, window, cx| this.check_answer(window, cx))))
                .into_any_element(),
        )
    }

    /// For the check: the typed answer and its verdict, once checked.
    pub fn typed_for_test(&self) -> Option<(String, Option<Verdict>)> {
        let session = self.session.as_ref()?;
        self.typing()?;
        Some((session.typed.clone(), session.checked.as_ref().map(|c| c.verdict)))
    }

    /// For the check: a first look is showing.
    pub fn first_look_for_test(&self) -> bool {
        self.first_look_shown()
    }
}
