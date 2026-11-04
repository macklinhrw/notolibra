//! A skill's study step (docs/learn-course-design.md, section 1, "The
//! study step" and "The first contact with a skill"): a full-pane page per
//! skill, with a back arrow.
//!
//! - **The framing:** the skill note's `framing:` (two or three sentences
//!   from the curriculum agent: why it matters now, what to look for), else
//!   what mastering it looks like.
//! - **The content, in the note's order:** each item's kind, source, range,
//!   minutes and how to engage, with **Open** (a video in the app's browser
//!   at its start time, a PDF at its page, an explainer in Learn's view,
//!   any other file as it opens), **Mark what blocks you** (Add to Tutor
//!   with the item and its range) and **Done** (`studied:` in the skill's
//!   note; an explainer also counts once its reading starts).
//! - **The prediction or attempt** (`before:`): the note editor, kept in the
//!   skill's note under `## Before`. For a concept it comes before its item
//!   (an attempt first, Sinha & Kapur 2021); for a procedure, after it (a
//!   worked example first).
//! - **The way on:** the skill's quiz or check, its assignments.
//!
//! Keys: ↑ and ↓ move between items, Return opens one, D marks it done, B
//! marks what blocks you, Esc leaves (a prediction typed is kept).

use super::pane::{LearnEvent, LearnPane, Page};
use super::render::count;
use crate::editor::NoteEditor;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::atom::{self, Content, ContentKind, Knowledge};
use ui::ScrollableElement as _;
use ui::StyledExt as _;

const COLUMN: f32 = 720.;
const BEFORE_HEIGHT: (f32, f32) = (88., 300.);

/// A skill's study step being shown.
pub struct StudyRun {
    /// The skill atom's note.
    pub skill: String,
    pub from: Page,
    /// The item the keys act on.
    pub item: usize,
    /// Each prediction's box, by content index, with the text last saved.
    pub before: Vec<(usize, Entity<NoteEditor>, String)>,
    /// The framing, from the note.
    pub framing: Option<String>,
    _observers: Vec<Subscription>,
}

/// A range's start time in seconds: `01:48–32:17` → 108, `1:02:03` → 3723.
pub fn start_seconds(range: &str) -> Option<u32> {
    let first = range.split(['–', '-', ' ', ',']).map(str::trim).find(|t| t.contains(':'))?;
    let parts: Vec<u32> = first.split(':').map(|p| p.trim().parse::<u32>().ok()).collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

/// A range's first page: `pp. 5–7` → 5, `§2, p. 255` → 255.
pub fn start_page(range: &str) -> Option<u32> {
    let lower = range.to_lowercase();
    let at = lower.find("pp.").map(|i| i + 3).or_else(|| lower.find("p.").map(|i| i + 2)).or_else(|| lower.find("page").map(|i| i + 4))?;
    let digits: String = lower[at..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// A web address at `seconds` in: YouTube's `t=`, else a media fragment.
pub fn at_time(url: &str, seconds: u32) -> String {
    if url.contains("t=") {
        return url.to_owned();
    }
    let youtube = url.contains("youtube.com/") || url.contains("youtu.be/");
    if youtube {
        let joiner = if url.contains('?') { '&' } else { '?' };
        format!("{url}{joiner}t={seconds}s")
    } else if url.contains('#') {
        url.to_owned()
    } else {
        format!("{url}#t={seconds}")
    }
}

fn kind_icon(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::Video => "circle-play",
        ContentKind::Reading => "book-open",
        ContentKind::CodeAlong => "square-terminal",
        ContentKind::Audio => "headphones",
        ContentKind::Explainer => "sparkles",
    }
}

fn kind_label(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::Video => "Video",
        ContentKind::Reading => "Reading",
        ContentKind::CodeAlong => "Code-along",
        ContentKind::Audio => "Audio",
        ContentKind::Explainer => "Explainer",
    }
}

/// A source as the page names it: a link's note name, a web address's host.
pub fn source_name(source: &str) -> String {
    if source.trim().starts_with("[[") {
        let name = learn::props::link_name(source);
        let name = if name.is_empty() { learn::props::link_target(source) } else { name };
        // A file's name without its extension: "Bengio 2003", not "Bengio 2003.pdf".
        match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) => stem.to_owned(),
            _ => name,
        }
    } else {
        source.split('/').nth(2).unwrap_or(source).trim_start_matches("www.").to_owned()
    }
}

/// An item's title: "Read Bengio 2003", "Watch on youtube.com".
fn item_title(item: &Content) -> String {
    let name = source_name(&item.source);
    if item.source.trim().starts_with("[[") { format!("{} {name}", item.kind.verb()) } else { format!("{} on {name}", item.kind.verb()) }
}

/// Where a prediction goes: before its item (a concept, or unknown), or
/// after it (a procedure: the worked example first).
fn before_first(knowledge: Option<Knowledge>) -> bool {
    knowledge != Some(Knowledge::Procedure)
}

impl LearnPane {
    /// Opens a skill's study step (from its card, the dashboard, Today).
    pub fn open_study(&mut self, skill: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.find_atom(skill) else { return };
        let data = &self.library.lessons[li];
        let atom = data.atoms[ai].clone();
        let mut observers = Vec::new();
        let before: Vec<(usize, Entity<NoteEditor>, String)> = atom
            .content
            .iter()
            .enumerate()
            .filter(|(_, c)| c.before.is_some())
            .map(|(i, _)| {
                let text = atom.before_of(i).unwrap_or_default().to_owned();
                let editor = super::test_run::note_box(text.clone(), cx);
                observers.push(cx.observe(&editor, |_, _, cx| cx.notify()));
                (i, editor, text)
            })
            .collect();
        let framing = self.read_note(skill).ok().and_then(|text| learn::props::Props::read(&text).text("framing").map(str::to_owned)).filter(|f| !f.trim().is_empty());
        // The item whose practice is due, else the next not studied.
        let practiced = data.practice_now(ai).and_then(|t| atom.content_named(data.tests[t].after.as_deref()?));
        let item = practiced.or_else(|| data.next_content(ai)).unwrap_or(0);
        let from = match &self.page {
            Page::Study(_) => self.study.as_ref().map_or(Page::Today, |s| s.from.clone()),
            other => other.clone(),
        };
        self.study = Some(StudyRun { skill: skill.to_owned(), from, item, before, framing, _observers: observers });
        self.page = Page::Study(skill.to_owned());
        self.test_run = None;
        self.session = None;
        self.assignment_run = None;
        self.list_open = false;
        self.notice = None;
        self.focus(window, cx);
        cx.notify();
    }

    /// Leaves the study step (predictions typed are kept).
    pub fn close_study(&mut self, cx: &mut Context<Self>) {
        self.keep_predictions(cx);
        let from = self.study.take().map_or(Page::Today, |s| s.from);
        self.page = match from {
            Page::Study(_) => Page::Today,
            other => other,
        };
        cx.notify();
    }

    /// The skill shown, with its lesson.
    pub(super) fn study_now(&self) -> Option<(usize, usize)> {
        let run = self.study.as_ref()?;
        self.find_atom(&run.skill)
    }

    /// Writes each prediction that changed into the skill's note.
    pub fn keep_predictions(&mut self, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.study_now() else { return };
        let Some(run) = &self.study else { return };
        let atom = &self.library.lessons[li].atoms[ai];
        let changed: Vec<(usize, String)> = run.before.iter().map(|(i, e, saved)| (*i, e.read(cx).text().trim().to_owned(), saved.trim().to_owned())).filter(|(_, now, saved)| now != saved).map(|(i, now, _)| (i, now)).collect();
        if changed.is_empty() {
            return;
        }
        let path = atom.path.clone();
        let sources: Vec<(usize, String, String)> = changed.into_iter().filter_map(|(i, text)| atom.content.get(i).map(|c| (i, c.key(), text))).collect();
        match self.read_note(&path) {
            Ok(mut text) => {
                for (_, source, prediction) in &sources {
                    text = atom::with_before(&text, source, prediction);
                }
                if let Some(parsed) = atom::Atom::parse(&path, &text) {
                    let atom = &mut self.library.lessons[li].atoms[ai];
                    atom.before = parsed.before;
                }
                self.save(vec![(path, text)], cx);
                if let Some(run) = &mut self.study {
                    for (i, _, prediction) in sources {
                        if let Some(entry) = run.before.iter_mut().find(|(k, _, _)| *k == i) {
                            entry.2 = prediction;
                        }
                    }
                }
            }
            Err(error) => self.notice = Some((error, true)),
        }
    }

    /// Opens content item `i` of the skill shown: a video at its start
    /// time, a PDF at its page, an explainer in Learn, a file as it opens.
    pub fn open_content(&mut self, i: usize, cx: &mut Context<Self>) {
        self.keep_predictions(cx);
        let Some((li, ai)) = self.study_now() else { return };
        let data = &self.library.lessons[li];
        let Some(item) = data.atoms[ai].content.get(i).cloned() else { return };
        let skill_path = data.atoms[ai].path.clone();
        if let Some(run) = &mut self.study {
            run.item = i;
        }
        if item.kind == ContentKind::Explainer {
            match data.content_path(ai, i) {
                Some(page) if self.vault.as_ref().is_some_and(|v| v.join(&page).exists()) => self.open_explainer_page(&page, cx),
                Some(page) => {
                    self.notice = Some((format!("The explainer {page} isn't in the vault yet."), true));
                    cx.notify();
                }
                None => cx.emit(LearnEvent::OpenLink { from: skill_path, target: item.source.clone() }),
            }
            return;
        }
        let source = item.source.trim();
        let target = if source.starts_with("[[") {
            let inner = source.trim_start_matches("[[").trim_end_matches("]]");
            let target = inner.split('|').next().unwrap_or(inner).trim().to_owned();
            let pdf = target.to_lowercase().ends_with(".pdf");
            match item.range.as_deref().and_then(start_page) {
                Some(page) if pdf && !target.contains('#') => format!("{target}#page={page}"),
                _ => target,
            }
        } else {
            match item.range.as_deref().and_then(start_seconds) {
                Some(seconds) if matches!(item.kind, ContentKind::Video | ContentKind::Audio | ContentKind::CodeAlong) => at_time(source, seconds),
                _ => source.to_owned(),
            }
        };
        cx.emit(LearnEvent::OpenLink { from: skill_path, target });
        cx.notify();
    }

    /// Done: the item marked studied in the skill's note.
    pub fn mark_content_done(&mut self, i: usize, cx: &mut Context<Self>) {
        self.keep_predictions(cx);
        let Some((li, ai)) = self.study_now() else { return };
        let atom = &self.library.lessons[li].atoms[ai];
        let Some(item) = atom.content.get(i).cloned() else { return };
        let path = atom.path.clone();
        match self.read_note(&path).and_then(|text| atom::mark_studied(&text, &item.key())) {
            Ok(text) => {
                let atom = &mut self.library.lessons[li].atoms[ai];
                if !atom.content_marked(i) {
                    atom.studied.push(item.key());
                }
                self.save(vec![(path, text)], cx);
                // Its practice next, if one follows it; else on to the next item not studied.
                let data = &self.library.lessons[li];
                let practice = data.practice_after(ai, i).is_some_and(|t| data.tests[t].is_open());
                let next = if practice { Some(i) } else { data.next_content(ai) };
                if let Some(run) = &mut self.study {
                    run.item = next.unwrap_or(i);
                }
            }
            Err(error) => self.notice = Some((error, true)),
        }
        cx.notify();
    }

    /// Mark what blocks you: the item and its range, as a quote in the
    /// Tutor pane's composer, to say what didn't make sense.
    pub fn mark_blocking(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.study_now() else { return };
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let Some(item) = atom.content.get(i) else { return };
        let place = item.label();
        let mut text = format!("{place}\nSource: {}", item.source.trim());
        if let Some(how) = &item.how {
            text.push_str(&format!("\nHow: {how}"));
        }
        text.push_str("\nThis is where I'm blocked.");
        let record = super::agents::learn_selection_record("study", &atom.path, &atom.title, &place, Some((&data.lesson.path, &data.lesson.title)), &text);
        let lesson = data.lesson.path.clone();
        self.add_to_tutor(Some(lesson), record.into_iter().collect(), cx);
    }

    pub fn step_item(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.study_now().map(|(li, ai)| self.library.lessons[li].atoms[ai].content.len()).unwrap_or(0);
        if let Some(run) = &mut self.study
            && let Some(next) = run.item.checked_add_signed(by).filter(|&n| n < count)
        {
            run.item = next;
            cx.notify();
        }
    }

    pub(super) fn study_editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.study.as_ref().is_some_and(|run| run.before.iter().any(|(_, e, _)| e.read(cx).focus_handle(cx).is_focused(window)))
    }

    /// The study step's keys; whether one was used.
    pub(super) fn study_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(item) = self.study.as_ref().map(|r| r.item) else { return false };
        match key {
            "escape" => self.close_study(cx),
            "up" | "left" => self.step_item(-1, cx),
            "down" | "right" => self.step_item(1, cx),
            "enter" => self.open_content(item, cx),
            "d" => self.mark_content_done(item, cx),
            "b" => self.mark_blocking(item, cx),
            "p" => {
                if let Some((li, ai)) = self.study_now()
                    && let Some(t) = self.library.lessons[li].practice_after(ai, item)
                {
                    let test = self.library.lessons[li].tests[t].path.clone();
                    self.keep_predictions(cx);
                    self.start_test(&test, window, cx);
                }
            }
            "q" => {
                if let Some((li, ai)) = self.study_now()
                    && let Some(t) = self.library.lessons[li].open_test_of(ai)
                {
                    let test = self.library.lessons[li].tests[t].path.clone();
                    self.keep_predictions(cx);
                    self.start_test(&test, window, cx);
                }
            }
            _ => return false,
        }
        true
    }

    // ---------- the page ----------

    pub(super) fn render_study(&self, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.study else { return div().into_any_element() };
        let Some((li, ai)) = self.study_now() else {
            return div().size_full().flex().items_center().justify_center().child(ui::EmptyState::new("This skill isn't in the lesson any more").icon("file-x").action(ui::Button::new("learn-study-gone").label("Back").on_click(cx.listener(|this, _, _, cx| this.close_study(cx))))).into_any_element();
        };
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        let width = (self.content_width() - 48.).min(COLUMN);
        let bar = div()
            .flex_none()
            .h(px(40.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .child(ui::Button::new("learn-study-back").icon("arrow-left").ghost().tooltip_with(ui::Tip::new("Back").detail("Your predictions are kept").shortcut("Esc")).on_click(cx.listener(|this, _, _, cx| this.close_study(cx))))
            .child(div().flex_1().min_w_0().truncate().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!("{} · Study", data.lesson.title)))
            .child({
                let path = atom.path.clone();
                ui::Button::new("learn-study-skill").label("Skill").leading(ui::Icon::new("target")).ghost().tooltip("Its estimate and evidence").on_click(cx.listener(move |this, _, window, cx| this.open_skill(&path, window, cx)))
            })
            .child({
                let path = atom.path.clone();
                ui::Button::new("learn-study-note").icon("file-text").ghost().tooltip("The skill's note").on_click(cx.listener(move |this, _, _, cx| this.open_note(&path, cx)))
            });
        let minutes: u32 = atom.content.iter().map(|c| c.minutes.unwrap_or(learn::library::DEFAULT_STUDY_MINUTES)).sum();
        let studied = (0..atom.content.len()).filter(|&i| data.is_studied(ai, i)).count();
        let eyebrow = ["STUDY".to_owned()].into_iter().chain(atom.bloom.map(|b| b.label().to_uppercase())).chain(atom.knowledge.map(|k| k.id().to_uppercase())).collect::<Vec<_>>().join(" · ");
        let first_contact = match atom.knowledge {
            Some(Knowledge::Concept) => Some("A concept: try it first, then the source builds on what you tried."),
            Some(Knowledge::Procedure) => Some("A procedure: a worked example first, then your own attempt."),
            None => None,
        };
        let mut column = div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_style(ui::Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(eyebrow))
                    .child(div().text_style(ui::Type::Display).child(atom.title.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x_3()
                            .gap_y_1()
                            .text_style(ui::Type::Small)
                            .text_color(c.muted_foreground)
                            .child(format!("{studied} of {} done", count(atom.content.len(), "item", "items")))
                            .child(format!("about {}", learn::lesson::minutes_label(minutes)))
                            .when_some(first_contact, |d, t| d.child(t)),
                    )
                    .when(!atom.content.is_empty(), |d| d.child(ui::Progress::new(studied as f32 / atom.content.len().max(1) as f32).height(px(3.)).tone(if studied == atom.content.len() { ui::Tone::Success } else { ui::Tone::Accent }))),
            );
        // The framing, else what mastering it looks like.
        let framing = run.framing.clone().map(|f| ("Why this, and what to look for", f)).or_else(|| (!atom.description.trim().is_empty()).then(|| ("What you'll be able to do", atom.description.clone())));
        if let Some((label, text)) = framing {
            column = column.child(div().flex().flex_col().gap_1().px_4().py_3().rounded(ui::radius::LG).bg(c.surface_sunken).child(Self::caption(c, label)).child(self.markdown(format!("{}#framing", atom.path), &text, width - 34., cx)));
        }
        column = column.children(self.render_notice(c));
        // The content, in the note's order, with each prediction where it goes.
        let mut list = div().flex().flex_col().gap_3();
        if atom.content.is_empty() {
            list = list.child(ui::EmptyState::new("No content yet").icon("book-dashed").description("The lesson's curriculum agent lists what this skill is learned from: readings, videos, code-alongs and explainers. Ask the tutor if it's missing."));
        }
        let first = before_first(atom.knowledge);
        for (i, item) in atom.content.iter().enumerate() {
            let prediction = run.before.iter().find(|(k, _, _)| *k == i).map(|(_, e, saved)| (e.clone(), saved.clone()));
            let block = |list: Div, window: &mut Window, cx: &mut Context<Self>| -> Div {
                match (&prediction, &item.before) {
                    (Some((editor, saved)), Some(prompt)) => list.child(self.prediction_block(i, prompt, editor, saved, first, width, c, window, cx)),
                    _ => list,
                }
            };
            if first {
                list = block(list, window, cx);
            }
            list = list.child(self.content_block(li, ai, i, item, run.item == i, width, c, cx));
            if !first {
                list = block(list, window, cx);
            }
            // The practice right after it (`practice_view`).
            if let Some(t) = data.practice_after(ai, i) {
                list = list.child(self.practice_block(li, ai, i, t, run.item == i, c, cx));
            }
        }
        column = column.child(super::assignment_view::section("Study", if atom.content.is_empty() { String::new() } else { "Done marks an item studied; reading it isn't evidence, the check after is. A practice after an item puts it to use".to_owned() }, list.into_any_element(), c));
        column = column.child(self.study_way_on(li, ai, c, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().id("learn-study").flex_1().min_h_0().overflow_y_scrollbar().child(div().w_full().flex().justify_center().px_6().pt_6().pb_12().child(column)))
            .into_any_element()
    }

    /// A prediction or attempt: its prompt and the note editor.
    #[allow(clippy::too_many_arguments)]
    fn prediction_block(&self, i: usize, prompt: &str, editor: &Entity<NoteEditor>, saved: &str, first: bool, width: f32, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let now = editor.read(cx).text().trim().to_owned();
        let unsaved = now != saved.trim();
        let (title, hint) = if first { ("Before you start", "Write what you think, even a guess. The explanation that follows builds on it.") } else { ("Now try it yourself", "After the worked example: your own attempt, in your words.") };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded(ui::radius::LG)
            .border_1()
            .border_color(c.accent.opacity(0.35))
            .child(div().flex().items_center().gap_2().child(ui::Icon::new("lightbulb").size(ui::IconSize::Sm).color(c.accent)).child(div().text_style(ui::Type::BodyStrong).child(title)))
            .child(div().text_color(c.foreground).child(self.markdown(format!("before#{i}"), prompt, width - 34., cx)))
            .child(Self::note_frame(("learn-before-box", i), editor, BEFORE_HEIGHT, "Your prediction…", c, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(if unsaved { hint.to_owned() } else if now.is_empty() { hint.to_owned() } else { "Saved in the skill's note.".to_owned() }))
                    .child(ui::Button::new(("learn-before-save", i)).label("Save").outline().disabled(!unsaved).on_click(cx.listener(|this, _, _, cx| {
                        this.keep_predictions(cx);
                        cx.notify();
                    }))),
            )
    }

    /// One content item: its kind, source, range, minutes, and its actions.
    #[allow(clippy::too_many_arguments)]
    fn content_block(&self, li: usize, ai: usize, i: usize, item: &Content, focused: bool, width: f32, c: ui::Colors, cx: &mut Context<Self>) -> Stateful<Div> {
        let data = &self.library.lessons[li];
        let studied = data.is_studied(ai, i);
        let reading = (item.kind == ContentKind::Explainer).then(|| data.content_path(ai, i)).flatten().map(|page| self.reading_records.get(&page).cloned().unwrap_or_default());
        let mut meta = vec![kind_label(item.kind).to_owned()];
        if let Some(range) = &item.range {
            meta.push(range.clone());
        }
        if let Some(minutes) = item.minutes {
            meta.push(format!("{minutes} min"));
        }
        if let Some(how) = &item.how {
            meta.push(how.clone());
        }
        if let Some(purpose) = item.purpose {
            meta.push(purpose.id().to_owned());
        }
        let status: Option<(String, ui::Tone)> = if studied {
            Some(("Done".to_owned(), ui::Tone::Success))
        } else {
            reading.as_ref().and_then(|r| match r.status() {
                learn::explainer::reading::Status::Reading(f) => Some((format!("Reading · {}", super::render::percent(f)), ui::Tone::Accent)),
                _ => None,
            })
        };
        let open_label = match item.kind {
            ContentKind::Video => "Watch",
            ContentKind::Audio => "Listen",
            ContentKind::CodeAlong => "Open",
            ContentKind::Reading | ContentKind::Explainer => "Read",
        };
        div()
            .id(("learn-study-item", i))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(ui::radius::LG)
            .border_1()
            .border_color(if focused { c.accent.opacity(0.6) } else { c.border })
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(run) = &mut this.study {
                    run.item = i;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(div().flex_none().size(px(32.)).rounded(ui::radius::MD).flex().items_center().justify_center().bg(if studied { c.success.opacity(0.14) } else { c.accent.opacity(0.12) }).child(ui::Icon::new(if studied { "check" } else { kind_icon(item.kind) }).size(ui::IconSize::Md).color(if studied { c.success } else { c.accent })))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_style(ui::Type::Title).child(item_title(item)))
                            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(meta.join(" · "))),
                    )
                    .when_some(status, |d, (text, tone)| d.child(div().flex_none().child(ui::Badge::new(text).tone(tone)))),
            )
            .when(!item.source.trim().starts_with("[[") || item.kind != ContentKind::Explainer, |d| {
                d.child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).truncate().max_w(px(width - 34.)).child(item.source.trim().trim_start_matches("[[").trim_end_matches("]]").to_owned()))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child({
                        let button = ui::Button::new(("learn-study-open", i)).label(open_label).leading(ui::Icon::new("external-link")).tooltip_with(ui::Tip::new(match item.kind {
                            ContentKind::Video => "Opens in the app's browser at its start time",
                            ContentKind::Explainer => "Opens in Learn's reader",
                            _ => "Opens at its place where the reader can",
                        }).shortcut("Return")).on_click(cx.listener(move |this, _, _, cx| this.open_content(i, cx)));
                        if focused && !studied { button.primary() } else { button.outline() }
                    })
                    .child(ui::Button::new(("learn-study-done", i)).label(if studied { "Done" } else { "Mark done" }).leading(ui::Icon::new("check")).ghost().disabled(studied).tooltip_with(ui::Tip::new("Mark it studied").shortcut("D")).on_click(cx.listener(move |this, _, _, cx| this.mark_content_done(i, cx))))
                    .child(div().flex_1())
                    .child(ui::Button::new(("learn-study-blocks", i)).label("Mark what blocks you").leading(ui::Icon::new("message-circle-question-mark")).ghost().tooltip_with(ui::Tip::new("Send this item to the tutor, and say what didn't make sense").shortcut("B")).on_click(cx.listener(move |this, _, _, cx| this.mark_blocking(i, cx)))),
            )
    }

    /// The way on: the skill's quiz or check, then its assignments by unit.
    fn study_way_on(&self, li: usize, ai: usize, c: ui::Colors, cx: &mut Context<Self>) -> Div {
        let data = &self.library.lessons[li];
        let all_done = data.next_content(ai).is_none();
        let mut actions = div().flex().flex_wrap().items_center().gap_2();
        let line;
        if let Some(t) = data.open_test_of(ai) {
            let test = data.tests[t].path.clone();
            let started = data.tests[t].status == learn::test_atom::Status::Started;
            let label = if started { "Continue the check" } else if data.tests[t].recheck { "Take the re-check" } else { "Take the check" };
            let button = ui::Button::new("learn-study-quiz").label(label).leading(ui::Icon::new("clipboard-check")).tooltip_with(ui::Tip::new(format!("{} · about {} min", data.tests[t].title, data.tests[t].minutes())).shortcut("Q")).on_click(cx.listener(move |this, _, window, cx| {
                this.keep_predictions(cx);
                this.start_test(&test, window, cx);
            }));
            actions = actions.child(if all_done { button.primary() } else { button.outline() });
            line = if all_done { "Reading isn't evidence; the check measures the skill.".to_owned() } else { "When you've studied it: the check measures it.".to_owned() };
        } else if data.grading_test_of(ai).is_some() {
            line = "Its last check is waiting for grades.".to_owned();
        } else {
            let path = data.atoms[ai].path.clone();
            actions = actions.child(ui::Button::new("learn-study-ask-check").label("Ask the tutor for a check").leading(ui::Icon::new("messages-square")).outline().on_click(cx.listener(move |this, _, _, cx| this.ask_tutor_about(&path, "its study step, asking for a check", false, cx))));
            line = "No check is written yet: the tutor writes one from the question pool.".to_owned();
        }
        // Then the assignments that use it, by unit (`skill_assignments`).
        let body = div().flex().flex_col().gap_3().child(actions).children(self.skill_assignments(li, ai, c, cx));
        div().flex().flex_col().gap_2().child(super::assignment_view::section("Then", line, body.into_any_element(), c))
    }

    // ---------- verification runs ----------

    /// The study step shown: (its skill's title, the item the keys act on,
    /// items studied, predictions saved).
    pub fn study_for_test(&self) -> Option<(String, usize, usize, usize)> {
        let run = self.study.as_ref()?;
        let (li, ai) = self.study_now()?;
        let data = &self.library.lessons[li];
        let atom = &data.atoms[ai];
        Some((atom.title.clone(), run.item, (0..atom.content.len()).filter(|&i| data.is_studied(ai, i)).count(), atom.before.len()))
    }

    /// A prediction's box (content index `i`), to type into.
    pub fn before_box_for_test(&self, i: usize) -> Option<Entity<NoteEditor>> {
        self.study.as_ref()?.before.iter().find(|(k, _, _)| *k == i).map(|(_, e, _)| e.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{at_time, source_name, start_page, start_seconds};

    #[test]
    fn ranges_give_start_times_and_pages() {
        assert_eq!(start_seconds("01:48–32:17"), Some(108));
        assert_eq!(start_seconds("1:02:03 - 1:30:00"), Some(3723));
        assert_eq!(start_seconds("§2, pp. 5–7"), None);
        assert_eq!(start_page("§2, pp. 5–7"), Some(5));
        assert_eq!(start_page("§5.5 · pp. 255–260"), Some(255));
        assert_eq!(start_page("p. 12"), Some(12));
        assert_eq!(start_page("chapter 3"), None);
        assert_eq!(at_time("https://www.youtube.com/watch?v=TCH_1BHY58I", 108), "https://www.youtube.com/watch?v=TCH_1BHY58I&t=108s");
        assert_eq!(at_time("https://youtu.be/abc", 5), "https://youtu.be/abc?t=5s");
        assert_eq!(at_time("https://example.com/talk.mp4", 60), "https://example.com/talk.mp4#t=60");
        assert_eq!(source_name("[[Research/Sources/Bengio 2003.pdf]]"), "Bengio 2003");
        assert_eq!(source_name("[[Notes v1.2 draft]]"), "Notes v1.2 draft");
        assert_eq!(source_name("https://www.youtube.com/watch?v=x"), "youtube.com");
    }
}
