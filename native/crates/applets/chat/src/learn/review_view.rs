//! The review screen's deck parts (docs/learn-language-courses.md, sections
//! 2 and 3): a taught card's first look (every field, then Continue; not
//! an FSRS review), a `type` review's answer box (typed, compared with
//! the field, a near miss shown as a difference, then rated as any card),
//! a pack's review kind (its view from `kinds`, then the ratings with the
//! app's suggestion first), and a pack deck's fields drawn by its renderers.

use super::kinds::{self, KindInput, KindView, Outcome, Piece, Side};
use super::pane::LearnPane;
use super::render::card_fill;
use gpui_kit::*;
use learn::deck::ReviewKind;
use learn::typed::{Part, Verdict};
use std::rc::Rc;
use ui::StyledExt as _;

/// A pack's review kind on the review shown.
pub struct KindState {
    /// The atom it is for.
    pub atom: String,
    /// Its view; `None` when the kind can't run (`note` says why: a flip card then).
    pub view: Option<KindView>,
    pub note: Option<String>,
    /// The answer's outcome, once answered.
    pub outcome: Option<Outcome>,
}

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
        let width = (self.content_width() - 48. - 48.).min(640. - 48.);
        let key = format!("{}#first-look", atom.path);
        let (heading, body) = match deck.and_then(|d| Some((d, d.card(&card.id)?))) {
            Some((d, found)) => self.card_look(d, found, card.sense.as_deref(), key, width, c, cx),
            None => (
                div().text_style(ui::Type::Heading).child(atom.title.clone()).into_any_element(),
                self.text(key, &format!("{}\n\n{}", atom.question, atom.answer), width, cx),
            ),
        };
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
            .child(heading)
            .child(body)
            .child(
                div()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child("Not a review: it comes back for its first review at the end of the session, or tomorrow."),
            )
            .child(
                div().flex().child(
                    ui::Button::new("learn-first-look-continue")
                        .label("Continue")
                        .primary()
                        .shortcut(super::render::advance_key(cx))
                        .on_click(cx.listener(|this, _, _, cx| this.continue_first_look(cx))),
                ),
            )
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
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x_1()
                .text_style(ui::Type::Body)
                .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("You typed"));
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
                    .child(div().flex().items_center().gap_2().child(ui::Badge::new(checked.verdict.label()).tone(tone)).child(
                        div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(match checked.verdict {
                            Verdict::Right => "What you typed matches.".to_owned(),
                            Verdict::Near => "A near miss: missing letters underlined, extra ones struck out.".to_owned(),
                            Verdict::Wrong => format!("The answer is {}.", checked.expected),
                        }),
                    ))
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
                .child(
                    ui::Button::new("learn-check-answer")
                        .label("Check")
                        .primary()
                        .shortcut("Return")
                        .on_click(cx.listener(|this, _, window, cx| this.check_answer(window, cx))),
                )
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

    /// The atom under review is a pack's kind's review (not at its first look),
    /// with the kind and what its view gets. A kind no pack registered: `Err`
    /// with the note its flip card shows.
    fn kind_for_current(&self) -> Option<Result<(std::sync::Arc<dyn kinds::ReviewKind>, KindInput), String>> {
        let (li, ai) = self.current()?;
        let data = &self.library.lessons[li];
        if data.needs_first_look(ai) {
            return None;
        }
        let cref = data.atoms[ai].card.as_ref()?;
        let ReviewKind::Other(id) = &cref.kind else { return None };
        let deck = data.decks.iter().find(|d| d.path == cref.deck)?;
        let Some(kind) = kinds::kind(id) else {
            return Some(Err(match &deck.pack {
                Some(pack) => format!("Shown as a flip card: a `{id}` review comes with the {pack} pack, which this app doesn't have."),
                None => format!("Shown as a flip card: no pack adds a `{id}` review (the deck names no `pack:`)."),
            }));
        };
        let card = deck.card(&cref.id)?.clone();
        let review = deck.reviews.iter().find(|r| r.name == cref.review).cloned()?;
        Some(Ok((
            kind,
            KindInput {
                pack: deck.pack.clone(),
                deck: deck.path.clone(),
                card,
                review,
                front: cref.front.clone(),
                back: cref.back.clone(),
                shown: std::time::Instant::now(),
            },
        )))
    }

    /// A pack's kind's view, made (and focused) when its review is reached.
    pub(super) fn ensure_kind_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.current().map(|(li, ai)| self.library.lessons[li].atoms[ai].path.clone()) else { return };
        if self.session.as_ref().is_none_or(|s| s.kind.as_ref().is_some_and(|k| k.atom == path)) {
            return;
        }
        let Some(found) = self.kind_for_current() else {
            if let Some(session) = &mut self.session {
                session.kind = None;
            }
            return;
        };
        let state = match found {
            Err(note) => KindState { atom: path, view: None, note: Some(note), outcome: None },
            Ok((kind, input)) => match kind.unavailable(&input) {
                Some(note) => KindState { atom: path, view: None, note: Some(note), outcome: None },
                None => {
                    let pane = cx.entity().downgrade();
                    let atom = path.clone();
                    // Deferred: a kind may answer from a key the pane passed it, inside the pane's update.
                    let answered: kinds::Answered = Rc::new(move |outcome: Outcome, window: &mut Window, cx: &mut App| {
                        let (pane, atom) = (pane.clone(), atom.clone());
                        window.defer(cx, move |window, cx| {
                            let _ = pane.update(cx, |this, cx| this.kind_answered(&atom, outcome, window, cx));
                        });
                    });
                    let view = kind.start(input, answered, window, cx);
                    if let Some(focus) = view.focus.clone() {
                        window.defer(cx, move |window, cx| window.focus(&focus, cx));
                    }
                    KindState { atom: path, view: Some(view), note: None, outcome: None }
                }
            },
        };
        if let Some(session) = &mut self.session {
            session.kind = Some(state);
        }
    }

    /// A kind's view has an answer: the back and the ratings show, the
    /// suggested one first; the keys come back to the review screen.
    fn kind_answered(&mut self, atom: &str, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else { return };
        let Some(kind) = session.kind.as_mut().filter(|k| k.atom == atom) else { return };
        if kind.outcome.is_none() {
            kind.outcome = Some(outcome);
            session.revealed = true;
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// The kind's view on the review shown, while it runs.
    pub(super) fn kind_view(&self) -> Option<&KindView> {
        self.session.as_ref()?.kind.as_ref()?.view.as_ref()
    }

    /// The app's suggested rating, once a kind's review is answered.
    pub(super) fn kind_outcome(&self) -> Option<&Outcome> {
        self.session.as_ref()?.kind.as_ref()?.outcome.as_ref()
    }

    /// Why the review shown is a flip card though its deck names a kind.
    pub(super) fn kind_note(&self) -> Option<&str> {
        self.session.as_ref()?.kind.as_ref()?.note.as_deref()
    }

    /// Whether a kind's view has the keys (an answer box in it).
    pub(super) fn kind_focused(&self, window: &Window, cx: &App) -> bool {
        self.kind_view().and_then(|k| k.focus.as_ref()).is_some_and(|f| f.contains_focused(window, cx) || f.is_focused(window))
    }

    /// For the check: the kind's view's state, as its probe gives it, and the outcome.
    pub fn kind_for_test(&self, cx: &App) -> Option<(String, serde_json::Value, Option<Outcome>)> {
        let kind = self.session.as_ref()?.kind.as_ref()?;
        let probe = kind.view.as_ref().and_then(|v| v.probe.as_ref()).map(|p| p(cx)).unwrap_or(serde_json::Value::Null);
        let id = self
            .current()
            .and_then(|(li, ai)| self.library.lessons[li].atoms[ai].card.as_ref().map(|c| c.kind.id().to_owned()))
            .unwrap_or_default();
        Some((id, probe, kind.outcome.clone()))
    }

    /// A review's side (`front` or the back) of a deck's card: its fields
    /// drawn by the pack's renderers where they draw them, the rest as
    /// Markdown, then a player for each clip (`card_audio`: the `audio`
    /// field and audio embedded in the others); else the atom's Markdown.
    pub(super) fn review_side(&self, li: usize, ai: usize, front: bool, width: f32, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let text = if front { &atom.question } else { &atom.answer };
        let key = format!("{}#{}", atom.path, if front { "question" } else { "answer" });
        let found = atom.card.as_ref().and_then(|cref| {
            let deck = data.decks.iter().find(|d| d.path == cref.deck)?;
            let card = deck.card(&cref.id)?;
            let parts = if front { &cref.front } else { &cref.back };
            let clips = learn::audio::side_clips(parts);
            // The audio field is its player, not text.
            let shown: Vec<(String, String)> = parts.iter().filter(|(f, _)| !learn::audio::is_field(f)).cloned().collect();
            (!parts.is_empty()).then(|| {
                (
                    kinds::side(deck.pack.as_deref(), card, &shown, if front { Side::Front } else { Side::Back }, c, cx),
                    deck.path.clone(),
                    clips,
                )
            })
        });
        let Some((pieces, deck, clips)) = found else {
            let shown = if text.is_empty() {
                if front {
                    "This memory has no question yet: write one under ## Question in its note.".to_owned()
                } else {
                    "(No answer written yet.)".to_owned()
                }
            } else {
                text.clone()
            };
            return self.text(key, &shown, width, cx);
        };
        let mut column = div().flex().flex_col().gap_4();
        for (i, piece) in pieces.into_iter().enumerate() {
            match piece {
                Piece::Drawn(element) => column = column.child(element),
                Piece::Markdown(markdown) => {
                    // Audio embeds play from the players below.
                    let (markdown, _) = learn::audio::split(&markdown);
                    if !markdown.trim().is_empty() {
                        column = column.child(self.text(format!("{key}#{i}"), &markdown, width, cx));
                    }
                }
            }
        }
        column.children(self.clip_players(&deck, &clips, c, cx)).into_any_element()
    }

    /// A card's first look by its deck's pack's renderers: the heading
    /// (with furigana, say), the fields they draw, then the rest as Markdown.
    pub(super) fn card_look(
        &self,
        deck: &learn::deck::Deck,
        card: &learn::deck::Card,
        sense: Option<&str>,
        key: String,
        width: f32,
        c: ui::Colors,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let (heading, parts, drawn) =
            if sense.is_none() { kinds::look(deck.pack.as_deref(), &deck.fields, card, c, cx) } else { (None, Vec::new(), Vec::new()) };
        let heading = heading.unwrap_or_else(|| div().text_style(ui::Type::Heading).child(card.heading.clone()).into_any_element());
        // Audio embeds play from the players after the text, as the `audio` field does.
        let (text, _) = learn::audio::split(&deck.first_look_without(card, sense, &drawn));
        let mut body = div().flex().flex_col().gap_4().children(parts);
        if !text.trim().is_empty() {
            body = body.child(self.text(key, &text, width, cx));
        }
        let clips = learn::audio::card_clips(card);
        (heading, body.children(self.clip_players(&deck.path, &clips, c, cx)).into_any_element())
    }
}
