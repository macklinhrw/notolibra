//! A test being taken (docs/learn.md → The applet, docs/learn-questions.md):
//! one question at a time, any reached with Previous and Next, each answer
//! written into the test's note as it is given or changed, and the results
//! once finished. Rendering is `test_view`.
//!
//! - **Multiple choice:** an option, chosen with a click or 1–9, graded by
//!   the app at once.
//! - **Free response:** the note editor, embedded (Markdown with its live
//!   preview); written when the learner leaves the question.
//! - **Code:** the Code applet's editor, embedded in its plain mode
//!   (`code::document::Mode::Plain`), on the question's file in the lesson's
//!   folder, made from its starter the first time the question opens. Submit
//!   saves the file, snapshots the code into the response and runs the
//!   question's `check` (off the UI thread, with a time limit).
//! - **Every type** has the thoughts box (the note editor) and an optional
//!   soft clock: it counts down from the question's `time`, then counts the
//!   time over; it never moves on or locks the answer.
//! - **Finishing** grades multiple choice; free-response and code answers
//!   wait for the tutor's grades (`grade_answers`) or the learner's own
//!   (Grade it myself), and the test is scored once the last grade lands
//!   (`learn::grading`). The tutor is told either way (`test_finished`).

use super::pane::{LearnEvent, LearnPane, Page};
use crate::code::CodeEditor;
use crate::code::document::CodeDocument;
use crate::editor::NoteEditor;
use crate::editor::view::Compact;
use gpui_kit::*;
use learn::grading::{self, Finished};
use learn::props;
use learn::question::{self, CheckRun, Grader, Kind, Response};
use learn::schedule::short_interval;
use learn::test_atom::{self, Grade, TestAtom};
use note_model::frontmatter::PropertyValue;
use std::time::Instant;

/// A test being taken: one question shown at a time, any of them reached
/// with Previous and Next (or the strip of question numbers), and an answer
/// changeable until the test is finished. Each answer is written into the
/// test's note as it is given or changed, so leaving keeps it. The correct
/// options, reference answers and explanations show only once it is finished.
pub struct TestRun {
    /// The test's note.
    pub test: String,
    /// The question shown (an index into the test's questions).
    pub index: usize,
    /// Each question's answer as it stands.
    pub answers: Vec<Answer>,
    /// When the shown question was shown (or its time last counted).
    pub shown: Instant,
    /// Finished (or taken before): each skill's grade and when it is next
    /// tested; empty while answers wait for grades. Answers are fixed and
    /// the questions show their reference answers and explanations.
    pub grades: Option<Vec<(Grade, String)>>,
    /// The results are shown, rather than a question.
    pub results: bool,
    pub from: Page,
    /// The question whose Grade it myself is open.
    pub self_grading: Option<usize>,
    /// Redraws while a timed question shows, for its clock.
    _clock: Task<()>,
    _observers: Vec<Subscription>,
}

/// One question's answer in a test being taken.
pub struct Answer {
    /// Multiple choice: the option chosen.
    pub chosen: Option<usize>,
    /// What the learner thought while solving it: the note editor.
    pub thoughts: Entity<NoteEditor>,
    /// Free response: the answer, in the note editor.
    pub written: Option<Entity<NoteEditor>>,
    /// Code: the question's file in the plain code editor, once opened.
    pub code: Option<CodeAnswer>,
    /// Time spent on it, counted each time it is left.
    pub seconds: u32,
    /// A code answer's check is running.
    pub checking: bool,
}

/// A code question's file, open in the plain code editor.
pub struct CodeAnswer {
    /// Vault-relative.
    pub path: String,
    pub document: Entity<CodeDocument>,
    pub editor: Entity<CodeEditor>,
}

/// The note editor as the test's boxes use it: compact, Markdown with its live preview.
fn note_box(text: String, cx: &mut App) -> Entity<NoteEditor> {
    cx.new(|cx| {
        let mut editor = NoteEditor::new(text, cx);
        editor.set_compact(Compact { top: 10., right: 12., bottom: 10., left: 12., font_size: 14.5, line_height: 14.5 * 1.6 }, cx);
        editor
    })
}

impl Answer {
    /// Whether it counts as answered (Finish needs every question answered).
    pub fn is_answered(&self, question: &question::Question, cx: &App) -> bool {
        match &question.kind {
            Kind::MultipleChoice { .. } => self.chosen.is_some(),
            Kind::FreeResponse => self.written.as_ref().is_some_and(|w| !w.read(cx).text().trim().is_empty()),
            Kind::Code { .. } => question.is_answered(),
            Kind::Unsupported(_) => true,
        }
    }
}

impl LearnPane {
    /// Takes (or goes on with) a test, from its first unanswered question.
    /// A finished test opens on its results, its answers fixed.
    pub fn start_test(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((li, ti)) = self.find_test(path) else { return };
        let data = &self.library.lessons[li];
        let test = &data.tests[ti];
        let finished = !test.is_open();
        let index = match test.next_question() {
            Some(index) if !finished => index,
            _ => match test.questions.iter().position(|q| q.is_supported()) {
                Some(index) => index,
                None => {
                    self.notice = Some(("This test has no questions the app can ask yet.".into(), true));
                    cx.notify();
                    return;
                }
            },
        };
        let mut observers = Vec::new();
        let answers = test
            .questions
            .iter()
            .map(|q| {
                let r = q.response.as_ref();
                let thoughts = note_box(r.map(|r| r.thoughts.clone()).unwrap_or_default(), cx);
                observers.push(cx.observe(&thoughts, |_, _, cx| cx.notify()));
                let written = matches!(q.kind, Kind::FreeResponse).then(|| {
                    let written = note_box(r.map(|r| r.answer.clone()).unwrap_or_default(), cx);
                    observers.push(cx.observe(&written, |_, _, cx| cx.notify()));
                    written
                });
                Answer { chosen: r.and_then(|r| r.chosen), thoughts, written, code: None, seconds: r.map_or(0, |r| r.seconds), checking: false }
            })
            .collect();
        let grades = finished.then(|| if test.status == test_atom::Status::Taken { self.grades_shown(li, ti) } else { Vec::new() });
        if test.status == test_atom::Status::Pending {
            let at = chrono::Utc::now();
            let started = self.read_note(path).and_then(|text| props::set(&text, &[("status", PropertyValue::Text("started".into())), ("started", props::time_value(at))]));
            match started {
                Ok(text) => {
                    let test = &mut self.library.lessons[li].tests[ti];
                    test.status = test_atom::Status::Started;
                    test.started = Some(at);
                    self.save(vec![(path.to_owned(), text)], cx);
                }
                Err(error) => self.notice = Some((error, true)),
            }
        }
        // The clock: a redraw each second while a timed question shows.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |this, cx| {
                    if this.shown_time().is_some() {
                        cx.notify();
                    }
                }) else {
                    break;
                };
            }
        });
        self.test_run = Some(TestRun { test: path.to_owned(), index, answers, shown: Instant::now(), results: finished, grades, from: self.page.clone(), self_grading: None, _clock: clock, _observers: observers });
        self.session = None;
        self.list_open = false;
        self.notice = None;
        self.open_code_question(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// The test being taken and its question shown.
    pub(super) fn test_now(&self) -> Option<(usize, usize, &TestAtom)> {
        let run = self.test_run.as_ref()?;
        let (li, ti) = self.find_test(&run.test)?;
        Some((li, ti, &self.library.lessons[li].tests[ti]))
    }

    /// The shown question's time and the seconds spent on it so far, while
    /// it is being answered and has a `time`.
    pub(super) fn shown_time(&self) -> Option<(u32, u32)> {
        let run = self.test_run.as_ref()?;
        if run.results || run.grades.is_some() {
            return None;
        }
        let (_, _, test) = self.test_now()?;
        let time = test.questions.get(run.index)?.time?;
        let spent = run.answers.get(run.index)?.seconds + run.shown.elapsed().as_secs() as u32;
        Some((time, spent))
    }

    /// Each skill's grade in a scored test, and when it is next tested.
    fn grades_shown(&self, li: usize, ti: usize) -> Vec<(Grade, String)> {
        let data = &self.library.lessons[li];
        let now = chrono::Utc::now();
        test_atom::grade(&data.tests[ti])
            .into_iter()
            .map(|g| {
                let next = data.atom_named(&g.skill).and_then(|ai| data.atoms[ai].memory.due).map(|due| short_interval(due - now)).unwrap_or_default();
                (g, next)
            })
            .collect()
    }

    /// A code question shown: its file made from its starter if it isn't
    /// there yet (never overwritten), and opened in the plain code editor.
    fn open_code_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        let Some((li, _, test)) = self.test_now() else { return };
        let Some(run) = &self.test_run else { return };
        let index = run.index;
        if run.answers.get(index).is_none_or(|a| a.code.is_some()) {
            return;
        }
        let Some(Kind::Code { file, starter, .. }) = test.questions.get(index).map(|q| q.kind.clone()) else { return };
        let Some(path) = learn::code::file_path(&self.library.lessons[li].lesson.folder, &file) else {
            self.notice = Some((format!("`file: {file}` isn't a path inside the lesson's folder."), true));
            return;
        };
        let finished = run.grades.is_some();
        // A finished test never makes the file: its answer is the code submitted.
        if !finished {
            match learn::code::ensure_file(&vault.join(&path), &starter) {
                Ok(true) => crate::index::of(&vault).touched([path.clone()]),
                Ok(false) => {}
                Err(error) => {
                    self.notice = Some((format!("Couldn't make {path}: {error}"), true));
                    return;
                }
            }
        }
        if !vault.join(&path).exists() {
            return;
        }
        let document = match crate::code::service::plain_document(&vault, &path, cx) {
            Ok(document) => document,
            Err(error) => {
                self.notice = Some((format!("Couldn't open {path}: {error}"), true));
                return;
            }
        };
        let editor = cx.new(|cx| CodeEditor::plain(document.clone(), window, cx));
        let observer = cx.observe(&document, |_, _, cx| cx.notify());
        if let Some(run) = &mut self.test_run {
            run._observers.push(observer);
            run.answers[index].code = Some(CodeAnswer { path, document, editor });
        }
    }

    /// Chooses an option for the question shown (or changes the one
    /// chosen), until the test is finished.
    pub fn choose(&mut self, option: usize, cx: &mut Context<Self>) {
        let count = self.test_now().and_then(|(_, _, t)| self.test_run.as_ref().and_then(|r| t.questions.get(r.index))).map_or(0, |q| match &q.kind {
            Kind::MultipleChoice { options, .. } => options.len(),
            _ => 0,
        });
        if let Some(run) = &mut self.test_run
            && run.grades.is_none()
            && option < count
            && let Some(answer) = run.answers.get_mut(run.index)
        {
            answer.chosen = Some(option);
            self.keep_answer(cx);
            cx.notify();
        }
    }

    /// Counts the time on the shown question so far into its answer.
    fn bank_time(&mut self) {
        if let Some(run) = &mut self.test_run
            && run.grades.is_none()
            && let Some(answer) = run.answers.get_mut(run.index)
        {
            answer.seconds += run.shown.elapsed().as_secs() as u32;
            run.shown = Instant::now();
        }
    }

    /// Writes question `index`'s response into the test's note (and the library).
    fn write_response(&mut self, index: usize, response: Response, cx: &mut Context<Self>) {
        let Some(run) = &self.test_run else { return };
        let Some((li, ti)) = self.find_test(&run.test) else { return };
        let path = run.test.clone();
        let written = self.read_note(&path).and_then(|text| {
            let start = text.len() - props::body(&text).len();
            question::with_response(&text[start..], index, &response).map(|body| format!("{}{body}", &text[..start])).ok_or_else(|| "Couldn't find the question in the test's note.".to_owned())
        });
        match written {
            Ok(text) => self.save(vec![(path, text)], cx),
            Err(error) => self.notice = Some((error, true)),
        }
        self.library.lessons[li].tests[ti].questions[index].response = Some(response);
    }

    /// Writes the shown question's answer into the test's note when it is
    /// new or changed (its option, written answer, thoughts or time). The
    /// thoughts and time are kept before there is an answer too, and a
    /// written answer cleared is written as no answer. A code answer is
    /// written by Submit; leaving keeps its thoughts and time.
    fn keep_answer(&mut self, cx: &mut Context<Self>) {
        self.bank_time();
        let Some((_, _, test)) = self.test_now() else { return };
        let Some(run) = &self.test_run else { return };
        if run.grades.is_some() {
            return;
        }
        let index = run.index;
        let (Some(question), Some(answer)) = (test.questions.get(index), run.answers.get(index)) else { return };
        let thoughts = answer.thoughts.read(cx).text().trim().to_owned();
        let seconds = answer.seconds;
        let over = question.time.map_or(0, |t| seconds.saturating_sub(t));
        let old = question.response.clone();
        // No answer (yet, or any more): only the thoughts and time, once
        // there are thoughts or something was written before.
        let unanswered = || (old.is_some() || !thoughts.is_empty()).then(|| Response { seconds, over, thoughts: thoughts.clone(), ..Default::default() });
        let response = match &question.kind {
            Kind::MultipleChoice { .. } => match answer.chosen {
                Some(chosen) => {
                    let same = old.as_ref().is_some_and(|r| r.chosen == Some(chosen));
                    let answered = if same { old.as_ref().and_then(|r| r.answered) } else { Some(chrono::Utc::now()) };
                    Some(Response { answered, over, ..Response::choice(chosen, question.is_correct(chosen), seconds, thoughts.clone()) })
                }
                None => unanswered(),
            },
            Kind::FreeResponse => {
                let written = answer.written.as_ref().map(|w| w.read(cx).text().trim().to_owned()).unwrap_or_default();
                if written.is_empty() {
                    unanswered()
                } else {
                    let same = old.as_ref().is_some_and(|r| r.answer.trim() == written);
                    let answered = if same { old.as_ref().and_then(|r| r.answered) } else { Some(chrono::Utc::now()) };
                    Some(Response { answered, seconds, over, answer: written, thoughts: thoughts.clone(), ..Default::default() })
                }
            }
            // The submitted code, check and grade stay as Submit wrote them.
            Kind::Code { .. } => match &old {
                Some(r) if question.is_answered() => Some(Response { seconds, over, thoughts: thoughts.clone(), ..r.clone() }),
                _ => unanswered(),
            },
            Kind::Unsupported(_) => None,
        };
        let Some(response) = response else { return };
        if old.as_ref() == Some(&response) {
            return;
        }
        self.write_response(index, response, cx);
    }

    /// Submit on a code question: its file saved, its code snapshotted into
    /// the response, and its `check` run from the file's folder (off the UI
    /// thread, stopped after `learn::code::CHECK_TIMEOUT`), its result recorded.
    pub fn submit_code(&mut self, cx: &mut Context<Self>) {
        self.bank_time();
        let Some(vault) = self.vault.clone() else { return };
        let Some((_, _, test)) = self.test_now() else { return };
        let Some(run) = &self.test_run else { return };
        let index = run.index;
        if run.grades.is_some() {
            return;
        }
        let (Some(question), Some(answer)) = (test.questions.get(index), run.answers.get(index)) else { return };
        let (Kind::Code { check, .. }, Some(code)) = (&question.kind, &answer.code) else { return };
        if answer.checking {
            return;
        }
        let check = check.clone();
        let time = question.time;
        let path = code.path.clone();
        if let Err(error) = code.document.update(cx, |document, cx| document.flush(cx)) {
            self.notice = Some((format!("Couldn't save {path}: {error}"), true));
        }
        let text = code.editor.read(cx).rope().to_string();
        let thoughts = answer.thoughts.read(cx).text().trim().to_owned();
        let seconds = answer.seconds;
        let response = Response { answered: Some(chrono::Utc::now()), seconds, over: time.map_or(0, |t| seconds.saturating_sub(t)), answer: text, thoughts, ..Default::default() };
        let Some(command) = check else {
            self.write_response(index, response, cx);
            cx.notify();
            return;
        };
        if let Some(run) = &mut self.test_run {
            run.answers[index].checking = true;
        }
        let dir = learn::code::check_dir(&vault, &path);
        let task = cx.background_executor().spawn(async move { learn::code::run_check(&command, &dir, learn::code::CHECK_TIMEOUT) });
        let test_path = self.test_run.as_ref().map(|r| r.test.clone()).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let run: CheckRun = task.await;
            let _ = this.update(cx, |this, cx| {
                // The same test, still being taken.
                if this.test_run.as_ref().is_some_and(|r| r.test == test_path && r.grades.is_none()) {
                    if let Some(run) = &mut this.test_run {
                        run.answers[index].checking = false;
                    }
                    this.write_response(index, Response { check: Some(run), ..response }, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Open in Code: the code question's file in the Code applet.
    pub fn open_question_file(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &self.test_run else { return };
        let Some(code) = run.answers.get(run.index).and_then(|a| a.code.as_ref()) else { return };
        let _ = code.document.update(cx, |document, cx| document.flush(cx));
        cx.emit(LearnEvent::OpenCode(code.path.clone()));
    }

    /// Shows question `index` (the answer to the one shown kept first).
    pub fn go_to_question(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, _, test)) = self.test_now() else { return };
        if index >= test.questions.len() {
            return;
        }
        self.keep_answer(cx);
        if let Some(run) = &mut self.test_run {
            run.index = index;
            run.results = false;
            run.shown = Instant::now();
            if run.self_grading != Some(index) {
                run.self_grading = None;
            }
        }
        self.open_code_question(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// The previous question (`-1`) or the next (`1`), if there is one.
    pub fn step_question(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = &self.test_run else { return };
        if run.results {
            // From the results, Previous goes to the last question.
            if by < 0 && let Some((_, _, test)) = self.test_now() {
                let last = test.questions.len().saturating_sub(1);
                self.go_to_question(last, window, cx);
            }
            return;
        }
        let Some(index) = run.index.checked_add_signed(by) else { return };
        self.go_to_question(index, window, cx);
    }

    /// Questions the test can ask that have no answer yet.
    pub(super) fn unanswered(&self, cx: &App) -> usize {
        let Some((_, _, test)) = self.test_now() else { return 0 };
        let Some(run) = &self.test_run else { return 0 };
        test.questions.iter().zip(&run.answers).filter(|(q, a)| q.is_supported() && !a.is_answered(q, cx)).count()
    }

    /// Shows the results of a finished test.
    pub fn show_results(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.test_run
            && run.grades.is_some()
        {
            run.results = true;
            run.self_grading = None;
            cx.notify();
        }
    }

    /// Finishes the test once every question it can ask is answered:
    /// multiple choice is graded, and the test is scored (each skill it
    /// covered gets one FSRS review) when every answer has a grade, else it
    /// waits for the free-response and code answers' grades. Either way its
    /// tutor is told (`test_finished`).
    pub fn finish_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.test_run.as_ref().is_none_or(|r| r.grades.is_some()) || self.unanswered(cx) > 0 || self.test_run.as_ref().is_some_and(|r| r.answers.iter().any(|a| a.checking)) {
            return;
        }
        self.keep_answer(cx);
        let Some((li, ti, test)) = self.test_now() else { return };
        if test.next_question().is_some() {
            return;
        }
        let path = test.path.clone();
        let text = match self.read_note(&path) {
            Ok(text) => text,
            Err(error) => {
                self.notice = Some((error, true));
                cx.notify();
                return;
            }
        };
        // The note on disk lags the library while saves are queued: the library's answers win.
        let text = self.with_library_answers(li, ti, text);
        // Read as `read_note` reads, so the writes merge with changes since.
        let read = |p: &str| self.read_note(p);
        let finished = grading::finish(&self.library.lessons[li], ti, &text, &self.scheduler, chrono::Utc::now(), chrono::Local::now().naive_local(), read);
        let shown = match finished {
            Ok(Finished::Scored(scored)) => {
                self.save(scored.files, cx);
                self.library.lessons[li] = scored.data;
                scored.grades
            }
            Ok(Finished::Waiting { files, data, .. }) => {
                self.save(files, cx);
                self.library.lessons[li] = data;
                Vec::new()
            }
            Err(error) => {
                self.notice = Some((error, true));
                cx.notify();
                return;
            }
        };
        if let Some(vault) = &self.vault {
            let data = &self.library.lessons[li];
            let message = super::agents::test_finished_message(&data.tests[ti], &shown);
            super::agents::tell_tutor(vault, &data.lesson, message, cx);
        }
        if let Some(run) = &mut self.test_run {
            run.grades = Some(shown);
            run.results = true;
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// The test's note as it stands: on disk, where the tutor's grades land,
    /// unless the finish just written hasn't reached the disk yet (its
    /// status still open), when the library's answers and status are put in.
    fn current_test_text(&self, li: usize, ti: usize) -> Result<String, String> {
        let test = &self.library.lessons[li].tests[ti];
        let text = self.read_note(&test.path)?;
        let stale = TestAtom::parse(&test.path, &text).is_some_and(|t| t.is_open()) && !test.is_open();
        if !stale {
            return Ok(text);
        }
        let text = self.with_library_answers(li, ti, text);
        props::set(&text, &[("status", PropertyValue::Text(test.status.id().into())), ("taken", test.taken.map_or(PropertyValue::Null, props::time_value))])
    }

    /// `text` (the test's note) with every response as the library has it,
    /// so answers whose saves are still queued are scored as given.
    fn with_library_answers(&self, li: usize, ti: usize, text: String) -> String {
        let test = &self.library.lessons[li].tests[ti];
        let start = text.len() - props::body(&text).len();
        let mut body = text[start..].to_owned();
        for (index, q) in test.questions.iter().enumerate() {
            if let Some(r) = &q.response
                && let Some(next) = question::with_response(&body, index, r)
            {
                body = next;
            }
        }
        format!("{}{body}", &text[..start])
    }

    /// Grade it myself, on a finished test's question that waits for a
    /// grade: right (1), partly (0.5) or wrong (0). The tutor's grade, if it
    /// comes later, replaces it. The last grade scores the test (once).
    pub fn self_grade(&mut self, index: usize, grade: f32, cx: &mut Context<Self>) {
        let Some((li, ti, test)) = self.test_now() else { return };
        if test.is_open() || test.questions.get(index).is_none_or(|q| q.grade().is_some() && q.response.as_ref().and_then(|r| r.graded) == Some(Grader::Tutor)) {
            return;
        }
        let path = test.path.clone();
        // From the note on disk: the tutor may have graded (and scored) it meanwhile.
        let result = self.current_test_text(li, ti).and_then(|text| {
            let start = text.len() - props::body(&text).len();
            let body = question::with_grade(&text[start..], index, grade, Grader::Learner, "")?;
            let text = format!("{}{body}", &text[..start]);
            let parsed = TestAtom::parse(&path, &text).ok_or_else(|| "The test couldn't be read.".to_owned())?;
            Ok((text, parsed))
        });
        let (text, parsed) = match result {
            Ok(found) => found,
            Err(error) => {
                self.notice = Some((error, true));
                cx.notify();
                return;
            }
        };
        let scoring = parsed.is_grading() && parsed.all_graded();
        self.library.lessons[li].tests[ti] = parsed;
        if scoring {
            // Read as `read_note` reads, so the writes merge with changes since.
            let read = |p: &str| self.read_note(p);
            match grading::score(&self.library.lessons[li], ti, &text, &self.scheduler, chrono::Utc::now(), chrono::Local::now().naive_local(), read) {
                Ok(scored) => {
                    self.save(scored.files, cx);
                    self.library.lessons[li] = scored.data;
                    if let Some(run) = &mut self.test_run {
                        run.grades = Some(scored.grades);
                    }
                }
                Err(error) => self.notice = Some((error, true)),
            }
        } else {
            self.save(vec![(path, text)], cx);
        }
        if let Some(run) = &mut self.test_run {
            run.self_grading = None;
        }
        cx.notify();
    }

    /// Opens (or closes) Grade it myself on question `index`.
    pub fn toggle_self_grade(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.test_run {
            run.self_grading = if run.self_grading == Some(index) { None } else { Some(index) };
            cx.notify();
        }
    }

    /// After a scan: a test waiting for grades that the tutor has since
    /// scored shows its results.
    pub(super) fn test_scanned(&mut self) {
        let Some(run) = &self.test_run else { return };
        let Some((li, ti)) = self.find_test(&run.test) else { return };
        let scored = self.library.lessons[li].tests[ti].status == test_atom::Status::Taken;
        if scored && run.grades.as_ref().is_some_and(Vec::is_empty) {
            let grades = self.grades_shown(li, ti);
            if let Some(run) = &mut self.test_run {
                run.grades = Some(grades);
            }
        }
    }

    /// Leaves the test: its answers are kept, and it goes on from the first
    /// unanswered question when taken again.
    pub fn end_test(&mut self, cx: &mut Context<Self>) {
        self.keep_answer(cx);
        if let Some(run) = self.test_run.take() {
            for answer in &run.answers {
                if let Some(code) = &answer.code {
                    let _ = code.document.update(cx, |document, cx| document.flush(cx));
                }
            }
            self.page = run.from;
        }
        cx.notify();
    }

    /// Whether one of the test's editors has focus (its keys are the editor's).
    pub(super) fn test_editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.test_run.as_ref().is_some_and(|run| {
            run.answers.iter().any(|a| {
                a.thoughts.read(cx).focus_handle(cx).is_focused(window)
                    || a.written.as_ref().is_some_and(|w| w.read(cx).focus_handle(cx).is_focused(window))
                    || a.code.as_ref().is_some_and(|c| c.editor.read(cx).focus_handle(cx).is_focused(window))
            })
        })
    }

    // ---- verification runs ----

    /// The test being taken: (its title, the question's index, the option
    /// chosen for it, finished, showing the results).
    pub fn test_for_test(&self) -> Option<(String, usize, Option<usize>, bool, bool)> {
        let run = self.test_run.as_ref()?;
        let (_, _, test) = self.test_now()?;
        Some((test.title.clone(), run.index, run.answers.get(run.index).and_then(|a| a.chosen), run.grades.is_some(), run.results))
    }

    /// Focuses the shown question's box: `thoughts`, `answer` (a free
    /// response) or `code`.
    pub fn focus_box_for_test(&self, which: &str, window: &mut Window, cx: &mut App) -> bool {
        let Some(run) = &self.test_run else { return false };
        let Some(answer) = run.answers.get(run.index) else { return false };
        let handle = match which {
            "thoughts" => Some(answer.thoughts.read(cx).focus_handle(cx)),
            "answer" => answer.written.as_ref().map(|w| w.read(cx).focus_handle(cx)),
            "code" => answer.code.as_ref().map(|c| c.editor.read(cx).focus_handle(cx)),
            _ => None,
        };
        let Some(handle) = handle else { return false };
        window.focus(&handle, cx);
        true
    }

    /// The shown question's boxes as they read: (thoughts, written answer, code, a check running).
    pub fn boxes_for_test(&self, cx: &App) -> Option<(String, Option<String>, Option<String>, bool)> {
        let run = self.test_run.as_ref()?;
        let answer = run.answers.get(run.index)?;
        Some((answer.thoughts.read(cx).text().to_owned(), answer.written.as_ref().map(|w| w.read(cx).text().to_owned()), answer.code.as_ref().map(|c| c.editor.read(cx).rope().to_string()), answer.checking))
    }

    /// The skills' results shown, once the test is scored.
    pub fn results_for_test(&self) -> Option<usize> {
        self.test_run.as_ref()?.grades.as_ref().map(Vec::len)
    }

    /// The shown question's clock: (its time, seconds spent).
    pub fn clock_for_test(&self) -> Option<(u32, u32)> {
        self.shown_time()
    }

    /// Pretends `seconds` more were spent on the shown question (the clock's check).
    pub fn spend_for_test(&mut self, seconds: u32) {
        if let Some(run) = &mut self.test_run
            && let Some(answer) = run.answers.get_mut(run.index)
        {
            answer.seconds += seconds;
        }
    }

    /// The shown question's code document is plain (no language server, no colours).
    pub fn code_is_plain_for_test(&self, cx: &App) -> Option<bool> {
        let run = self.test_run.as_ref()?;
        let code = run.answers.get(run.index)?.code.as_ref()?;
        Some(code.editor.read(cx).is_plain())
    }

    /// The shown code question's document and its editor's text.
    pub fn code_for_test(&self, cx: &App) -> Option<(Entity<CodeDocument>, String)> {
        let run = self.test_run.as_ref()?;
        let code = run.answers.get(run.index)?.code.as_ref()?;
        Some((code.document.clone(), code.editor.read(cx).rope().to_string()))
    }
}
