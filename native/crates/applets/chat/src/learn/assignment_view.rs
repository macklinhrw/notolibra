//! An assignment's page (docs/learn-course-design.md, section 2): a
//! full-pane page as a test's is, with a back arrow (Esc leaves and keeps
//! everything).
//!
//! - **The handout:** its title, status and minutes, the help it allows,
//!   the skills it tests; Goal, Spec and Hand in as Markdown.
//! - **Doing it:** the parts in order, each with its status (not started,
//!   in progress, check passing or failing, done), minutes, stopping point
//!   and skills; **Run check** (off the UI thread, its output kept in the
//!   note and shown folded); a stuck-points box (the note editor, as the
//!   thoughts box is), each note kept under the attempt's `#### Stuck
//!   points`; **Open workspace** (its main file in the Code applet, a
//!   notebook as cells, written work as a note, else the folder in Files);
//!   **Ask the tutor** (Add to Tutor, with the assignment and the part).
//! - **Hand in:** a short confirmation in the page, then the workspace
//!   snapshotted into `.attempts/<n>/` and every check run (off the UI
//!   thread), the attempt submitted, and the tutor told.
//! - **Waiting:** which criteria wait for grades, each with **Grade it
//!   myself** (right, partly, wrong, against the rubric).
//! - **Results:** the score, each criterion's grade with who gave it, its
//!   state and feedback (Disagree on a tutor's), the reference and exemplar
//!   where the note allows, then the stuck points and help; the attempts so
//!   far; **Revise** and **Start redo** (a fresh copy of the starter files,
//!   the parts due); a self-critique against the exemplar for subjective work.
//!
//! Keys (as the test page's): ← and → move between parts, R runs the part's
//! check, O opens the workspace, T asks the tutor about the part, H hands in
//! (Return confirms), Esc closes what's open, then leaves.

use super::course_store::{self, Dispute};
use super::pane::{LearnEvent, LearnPane, Page};
use super::render::{count, percent};
use super::test_view::grade_words;
use crate::editor::NoteEditor;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::assignment::{self, Assignment, AttemptKind, CriterionInput, HelpMode, Status};
use learn::measure::Assist;
use learn::question::Grader;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use ui::ScrollableElement as _;
use ui::StyledExt as _;

/// The page's column.
const COLUMN: f32 = 720.;
const STUCK_HEIGHT: (f32, f32) = (64., 200.);
const REASON_HEIGHT: (f32, f32) = (64., 180.);
const CRITIQUE_HEIGHT: (f32, f32) = (96., 280.);

/// An assignment open on its page.
pub struct AssignmentRun {
    /// The assignment's note.
    pub path: String,
    pub from: Page,
    /// The part the keys act on (its number).
    pub part: usize,
    /// Each part's stuck-points box, by part number.
    pub stuck: Vec<(usize, Entity<NoteEditor>)>,
    /// Parts whose check is running.
    pub checking: HashSet<usize>,
    /// Parts whose check output shows.
    pub output_open: HashSet<usize>,
    /// Hand in's confirmation shows.
    pub confirm: bool,
    /// Handing in: snapshotting and running every check.
    pub handing_in: bool,
    /// Starting, revising or setting up a redo.
    pub busy: bool,
    /// The criterion whose Grade it myself is open.
    pub self_grading: Option<usize>,
    /// The criterion being disputed, and the reason's box.
    pub disputing: Option<(usize, Entity<NoteEditor>)>,
    /// The self-critique's box (subjective work, after the first attempt).
    pub critique: Option<Entity<NoteEditor>>,
    /// The disputes kept (`course_store`), by key.
    pub disputes: HashMap<String, Dispute>,
    /// The workspace's main file, found when the page opened.
    pub workspace: Option<Workspace>,
    /// The reference and exemplar in the hidden material, if any.
    pub reference: Option<String>,
    pub exemplar: Option<String>,
    _observers: Vec<Subscription>,
}

/// What Open workspace opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Workspace {
    /// A code file (or a notebook, which the Code applet shows as cells).
    Code(String),
    /// Written work: a Markdown note.
    Note(String),
    /// The folder, in Files.
    Folder(String),
}

impl Workspace {
    fn label(&self) -> &'static str {
        match self {
            Workspace::Code(path) if path.ends_with(".ipynb") => "Open notebook",
            Workspace::Code(_) => "Open in Code",
            Workspace::Note(_) => "Open your notes",
            Workspace::Folder(_) => "Open folder",
        }
    }
}

const CODE: [&str; 22] = [
    "py", "rs", "js", "ts", "jsx", "tsx", "c", "cc", "cpp", "h", "hpp", "java", "go", "rb", "jl", "r", "swift", "kt", "lua", "hs", "ml",
    "scala",
];

/// The workspace's main file: one the handout's Hand in names, else a
/// notebook, else a code file that isn't a check, else a note, else the
/// folder.
pub fn find_workspace(vault: &Path, a: &Assignment, lesson_folder: &str) -> Workspace {
    let root = a.workspace_path(lesson_folder);
    let mut files: Vec<String> = Vec::new();
    fn walk(dir: &Path, rel: &str, depth: usize, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || matches!(name.as_str(), "__pycache__" | "node_modules" | "target") {
                continue;
            }
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if entry.path().is_dir() {
                if depth < 2 {
                    walk(&entry.path(), &path, depth + 1, out);
                }
            } else {
                out.push(path);
            }
        }
    }
    walk(&vault.join(&root), "", 0, &mut files);
    let ext = |f: &str| f.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let check = |f: &str| {
        let name = f.rsplit('/').next().unwrap_or(f);
        name.starts_with("check")
            || name.starts_with("test_")
            || a.parts.iter().filter_map(|p| p.check.as_deref()).any(|c| c.contains(name))
    };
    let pick = |f: &str| -> Workspace {
        let path = format!("{root}/{f}");
        match ext(f).as_str() {
            "md" => Workspace::Note(path),
            _ => Workspace::Code(path),
        }
    };
    // Named in Hand in, in backticks.
    for named in a.hand_in.split('`').skip(1).step_by(2) {
        if let Some(f) = files.iter().find(|f| f.as_str() == named.trim() || f.rsplit('/').next() == Some(named.trim())) {
            return pick(f);
        }
    }
    if let Some(f) = files.iter().find(|f| ext(f) == "ipynb") {
        return pick(f);
    }
    if let Some(f) = files.iter().find(|f| CODE.contains(&ext(f).as_str()) && !check(f)) {
        return pick(f);
    }
    if let Some(f) = files.iter().find(|f| ext(f) == "md") {
        return pick(f);
    }
    Workspace::Folder(root)
}

/// The hidden material's reference solution and exemplar (`Research/Assignments/<name>/`):
/// entries named `reference…` or `solution…`, and `exemplar…`.
fn hidden_material(vault: &Path, a: &Assignment, lesson_folder: &str) -> (Option<String>, Option<String>) {
    let hidden = a.hidden_path(lesson_folder);
    let Ok(entries) = std::fs::read_dir(vault.join(&hidden)) else { return (None, None) };
    let mut names: Vec<String> =
        entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    names.sort();
    let find = |prefixes: &[&str]| {
        names.iter().find(|n| prefixes.iter().any(|p| n.to_lowercase().starts_with(p))).map(|n| format!("{hidden}/{n}"))
    };
    (find(&["reference", "solution"]), find(&["exemplar", "example"]))
}

/// A part's status as the page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartStatus {
    NotStarted,
    InProgress,
    Passing,
    Failing,
    Done,
    /// Not part of this attempt (a redo of other parts).
    NotDue,
}

impl PartStatus {
    fn label(self) -> &'static str {
        match self {
            PartStatus::NotStarted => "Not started",
            PartStatus::InProgress => "In progress",
            PartStatus::Passing => "Check passing",
            PartStatus::Failing => "Check failing",
            PartStatus::Done => "Done",
            PartStatus::NotDue => "Not in this redo",
        }
    }

    fn tone(self) -> ui::Tone {
        match self {
            PartStatus::Passing | PartStatus::Done => ui::Tone::Success,
            PartStatus::Failing => ui::Tone::Danger,
            PartStatus::InProgress => ui::Tone::Accent,
            PartStatus::NotStarted | PartStatus::NotDue => ui::Tone::Neutral,
        }
    }
}

/// Each part's status in the attempt being worked on (or the latest).
pub fn part_status(a: &Assignment, n: usize) -> PartStatus {
    let Some(attempt) = a.open_attempt().or(a.attempts.last()) else { return PartStatus::NotStarted };
    if !attempt.covers(n) {
        return PartStatus::NotDue;
    }
    let check = attempt.check(n);
    if !attempt.is_open() {
        return match check {
            Some(run) if !run.passed => PartStatus::Failing,
            _ => PartStatus::Done,
        };
    }
    match check {
        Some(run) if run.passed => PartStatus::Passing,
        Some(_) => PartStatus::Failing,
        None => {
            let left = a.parts_left();
            if left.first() == Some(&n) || attempt.stuck.iter().any(|(p, _)| *p == n) {
                PartStatus::InProgress
            } else if left.contains(&n) {
                PartStatus::NotStarted
            } else {
                PartStatus::InProgress
            }
        }
    }
}

fn status_tone(status: Status) -> ui::Tone {
    match status {
        Status::Assigned => ui::Tone::Neutral,
        Status::Started | Status::Revising => ui::Tone::Accent,
        Status::Submitted | Status::Grading => ui::Tone::Warning,
        Status::Graded => ui::Tone::Accent,
        Status::Done => ui::Tone::Success,
    }
}

fn assist_words(assist: Assist) -> &'static str {
    match assist {
        Assist::Unaided => "unaided",
        Assist::Hinted => "with hints",
        Assist::PostExplanation => "after an explanation",
    }
}

fn kind_words(kind: AttemptKind) -> &'static str {
    match kind {
        AttemptKind::First => "",
        AttemptKind::Revision => " · revision",
        AttemptKind::Redo => " · redo",
    }
}

/// `2026-11-04` as "Nov 4".
fn day(date: chrono::NaiveDate) -> String {
    date.format("%b %-d").to_string()
}

fn when(at: chrono::DateTime<chrono::Utc>) -> String {
    at.with_timezone(&chrono::Local).format("%b %-d, %H:%M").to_string()
}

impl LearnPane {
    /// (lesson index, assignment index) of the assignment note at `path`.
    pub(super) fn find_assignment(&self, path: &str) -> Option<(usize, usize)> {
        self.library.lessons.iter().enumerate().find_map(|(li, l)| l.assignments.iter().position(|a| a.path == path).map(|ai| (li, ai)))
    }

    /// The assignment open, with its lesson.
    pub(super) fn assignment_now(&self) -> Option<(usize, usize, &Assignment)> {
        let run = self.assignment_run.as_ref()?;
        let (li, ai) = self.find_assignment(&run.path)?;
        Some((li, ai, &self.library.lessons[li].assignments[ai]))
    }

    /// Opens an assignment's page. Its workspace is made from the starter
    /// files the first time it opens (never overwritten after).
    pub fn open_assignment(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.find_assignment(path) else { return };
        let data = &self.library.lessons[li];
        let a = data.assignments[ai].clone();
        let folder = data.lesson.folder.clone();
        let mut observers = Vec::new();
        let stuck: Vec<(usize, Entity<NoteEditor>)> = a
            .parts
            .iter()
            .map(|p| {
                let editor = super::test_run::note_box(String::new(), cx);
                observers.push(cx.observe(&editor, |_, _, cx| cx.notify()));
                (p.number, editor)
            })
            .collect();
        let critique_text = a.attempts.last().map(|t| t.self_critique.clone()).unwrap_or_default();
        let critique = super::test_run::note_box(critique_text, cx);
        observers.push(cx.observe(&critique, |_, _, cx| cx.notify()));
        let first = a.parts_left().first().copied().or_else(|| a.parts.first().map(|p| p.number)).unwrap_or(1);
        let (workspace, reference, exemplar, disputes) = match &self.vault {
            Some(vault) => {
                if a.status != Status::Assigned
                    && let Ok(true) = assignment::ensure_workspace(vault, &folder, &a)
                {
                    crate::index::of(vault).touched([a.workspace_path(&folder)]);
                }
                let (reference, exemplar) = hidden_material(vault, &a, &folder);
                (Some(find_workspace(vault, &a, &folder)), reference, exemplar, course_store::disputes(vault))
            }
            None => (None, None, None, HashMap::new()),
        };
        self.assignment_run = Some(AssignmentRun {
            path: path.to_owned(),
            from: self.page.clone(),
            part: first,
            stuck,
            checking: HashSet::new(),
            output_open: HashSet::new(),
            confirm: false,
            handing_in: false,
            busy: false,
            self_grading: None,
            disputing: None,
            critique: Some(critique),
            disputes,
            workspace,
            reference,
            exemplar,
            _observers: observers,
        });
        self.keep_predictions(cx);
        self.test_run = None;
        self.session = None;
        self.list_open = false;
        self.notice = None;
        self.focus(window, cx);
        cx.notify();
    }

    /// Leaves the page; a stuck point typed and not yet noted is kept.
    pub fn close_assignment(&mut self, cx: &mut Context<Self>) {
        self.keep_stuck_points(cx);
        if let Some(run) = self.assignment_run.take() {
            self.page = run.from;
        }
        cx.notify();
    }

    /// Writes the assignment's note (and the library).
    fn write_assignment(&mut self, li: usize, ai: usize, text: String, cx: &mut Context<Self>) {
        let path = self.library.lessons[li].assignments[ai].path.clone();
        if let Some(parsed) = Assignment::parse(&path, &text) {
            self.library.lessons[li].assignments[ai] = parsed;
        }
        self.save(vec![(path, text)], cx);
    }

    /// Changes the assignment's note with `change` (read fresh from disk).
    fn change_assignment(&mut self, change: impl FnOnce(&str) -> Result<String, String>, cx: &mut Context<Self>) -> bool {
        let Some((li, ai, a)) = self.assignment_now() else { return false };
        let path = a.path.clone();
        match self.read_note(&path).and_then(|text| change(&text)) {
            Ok(text) => {
                self.write_assignment(li, ai, text, cx);
                true
            }
            Err(error) => {
                self.notice = Some((error, true));
                false
            }
        }
    }

    /// Start assignment: the first attempt, and the workspace from the starter files.
    pub fn start_assignment(&mut self, cx: &mut Context<Self>) {
        let Some((li, _, a)) = self.assignment_now() else { return };
        let a = a.clone();
        let folder = self.library.lessons[li].lesson.folder.clone();
        if let Some(vault) = self.vault.clone() {
            match assignment::ensure_workspace(&vault, &folder, &a) {
                Ok(made) => {
                    if made {
                        crate::index::of(&vault).touched([a.workspace_path(&folder)]);
                    }
                }
                Err(error) => {
                    self.notice = Some((format!("Couldn't make the workspace: {error}"), true));
                    cx.notify();
                    return;
                }
            }
            let workspace = find_workspace(&vault, &a, &folder);
            if let Some(run) = &mut self.assignment_run {
                run.workspace = Some(workspace);
            }
        }
        if self.change_assignment(|text| assignment::start(text, chrono::Utc::now()), cx) {
            self.notice = Some((format!("Started. Your workspace is {}.", a.workspace_path(&folder)), false));
        }
        cx.notify();
    }

    /// Revise: a new attempt after feedback, in the same workspace.
    pub fn revise_assignment(&mut self, cx: &mut Context<Self>) {
        if self.change_assignment(|text| assignment::revise(text, chrono::Utc::now()), cx) {
            self.notice = Some(("Revising. A revision completes the assignment; its redo shows doing it alone.".into(), false));
            let first = self.assignment_now().and_then(|(_, _, a)| a.parts.first().map(|p| p.number)).unwrap_or(1);
            if let Some(run) = &mut self.assignment_run {
                run.part = first;
            }
        }
        cx.notify();
    }

    /// Start redo: the parts due, cold, in a fresh copy of the starter
    /// files (the workspace's files kept in `.attempts/<n> before redo/`).
    pub fn start_redo(&mut self, cx: &mut Context<Self>) {
        let Some((li, _, a)) = self.assignment_now() else { return };
        let a = a.clone();
        let folder = self.library.lessons[li].lesson.folder.clone();
        let Some(vault) = self.vault.clone() else { return };
        if a.redo.is_none() {
            self.notice = Some(("No redo is scheduled.".into(), true));
            cx.notify();
            return;
        }
        let n = a.attempts.len() + 1;
        if let Err(error) = assignment::fresh_workspace(&vault, &folder, &a, n) {
            self.notice = Some((format!("Couldn't make a fresh workspace: {error}"), true));
            cx.notify();
            return;
        }
        crate::index::of(&vault).touched([a.workspace_path(&folder)]);
        if self.change_assignment(|text| assignment::redo(text, chrono::Utc::now()), cx) {
            let parts = a.redo.as_ref().map(|r| r.parts.clone()).unwrap_or_default();
            self.notice = Some((
                format!(
                    "Redo started on {}, in a fresh copy of the starter files (your earlier files are in .attempts/{n} before redo).",
                    if parts.is_empty() {
                        "every part".to_owned()
                    } else {
                        format!(
                            "part{} {}",
                            if parts.len() == 1 { "" } else { "s" },
                            parts.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")
                        )
                    }
                ),
                false,
            ));
            if let Some(run) = &mut self.assignment_run {
                run.part = parts.first().copied().unwrap_or(1);
                run.workspace = Some(find_workspace(&vault, &a, &folder));
                run.output_open.clear();
            }
        }
        cx.notify();
    }

    /// Run check on part `n`, off the UI thread; its result is recorded in
    /// the attempt (output kept).
    pub fn run_part_check(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some((li, _, a)) = self.assignment_now() else { return };
        let Some(vault) = self.vault.clone() else { return };
        if a.open_attempt().is_none()
            || a.part(n).and_then(|p| p.check.clone()).is_none()
            || self.assignment_run.as_ref().is_some_and(|r| r.checking.contains(&n) || r.handing_in)
        {
            return;
        }
        let a = a.clone();
        let folder = self.library.lessons[li].lesson.folder.clone();
        let path = a.path.clone();
        if let Some(run) = &mut self.assignment_run {
            run.checking.insert(n);
            run.part = n;
        }
        let task = cx.background_executor().spawn(async move { assignment::run_checks(&vault, &folder, &a, &[n]) });
        cx.spawn(async move |this, cx| {
            let runs = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(run) = this.assignment_run.as_mut().filter(|r| r.path == path) {
                    run.checking.remove(&n);
                }
                let Some((_, result)) = runs.into_iter().find(|(p, _)| *p == n) else { return };
                let failed = !result.passed;
                if let Some((li, ai)) = this.find_assignment(&path) {
                    let written = this.read_note(&path).and_then(|text| assignment::record_check(&text, n, &result));
                    match written {
                        Ok(text) => this.write_assignment(li, ai, text, cx),
                        Err(error) => this.notice = Some((error, true)),
                    }
                }
                if let Some(run) = this.assignment_run.as_mut().filter(|r| r.path == path) {
                    if failed {
                        run.output_open.insert(n);
                    } else {
                        run.output_open.remove(&n);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Notes part `n`'s stuck point (the box's text), and clears the box.
    pub fn note_stuck(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(editor) = self.assignment_run.as_ref().and_then(|r| r.stuck.iter().find(|(p, _)| *p == n).map(|(_, e)| e.clone())) else {
            return;
        };
        let text = editor.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        if self.change_assignment(|note| assignment::record_stuck(note, n, &text), cx) {
            editor.update(cx, |e, cx| e.set_text(String::new(), cx));
        }
        cx.notify();
    }

    /// Stuck points typed and not noted yet are kept (leaving, handing in).
    fn keep_stuck_points(&mut self, cx: &mut Context<Self>) {
        let open = self.assignment_now().is_some_and(|(_, _, a)| a.open_attempt().is_some());
        if !open {
            return;
        }
        let parts: Vec<usize> = self
            .assignment_run
            .as_ref()
            .map(|r| r.stuck.iter().filter(|(_, e)| !e.read(cx).text().trim().is_empty()).map(|(p, _)| *p).collect())
            .unwrap_or_default();
        for n in parts {
            self.note_stuck(n, cx);
        }
    }

    /// Open workspace: its main file in the Code applet (a notebook as
    /// cells), written work as a note, else the folder in Files.
    pub fn open_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &self.assignment_run else { return };
        let target = run.workspace.clone().or_else(|| {
            let (li, _, a) = self.assignment_now()?;
            Some(find_workspace(self.vault.as_ref()?, a, &self.library.lessons[li].lesson.folder))
        });
        match target {
            Some(Workspace::Code(path)) => cx.emit(LearnEvent::OpenCode(path)),
            Some(Workspace::Note(path)) => cx.emit(LearnEvent::OpenNote(path)),
            Some(Workspace::Folder(path)) => cx.emit(LearnEvent::OpenFile(path)),
            None => {}
        }
    }

    /// Ask the tutor: the assignment and the part, as a quote in the Tutor
    /// pane's composer (with its check's result, if run).
    pub fn ask_tutor_about_part(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some((li, _, a)) = self.assignment_now() else { return };
        let data = &self.library.lessons[li];
        let Some(part) = a.part(n) else { return };
        let mut text = format!("Part {n} · {}", part.title);
        if !part.stop_when.is_empty() {
            text.push_str(&format!("\nStop when: {}", part.stop_when));
        }
        let attempt = a.open_attempt().or(a.attempts.last());
        if let Some(check) = attempt.and_then(|t| t.check(n)) {
            text.push_str(&format!(
                "\nCheck: {}",
                if check.passed {
                    "passing".to_owned()
                } else if check.status.is_empty() {
                    "failing".to_owned()
                } else {
                    format!("failing ({})", check.status)
                }
            ));
            let tail: Vec<&str> = check.output.lines().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect();
            if !tail.is_empty() {
                text.push_str(&format!("\n{}", tail.join("\n")));
            }
        }
        let place = format!("part {n} · {}{}", part.title, if a.help == HelpMode::HintsOnly { " (hints only)" } else { "" });
        let record = super::agents::learn_selection_record(
            "assignment",
            &a.path,
            &a.heading,
            &place,
            Some((&data.lesson.path, &data.lesson.title)),
            &text,
        );
        let lesson = data.lesson.path.clone();
        self.add_to_tutor(Some(lesson), record.into_iter().collect(), cx);
    }

    /// Hand in (and its confirmation): asks first, inside the page.
    pub fn toggle_hand_in(&mut self, cx: &mut Context<Self>) {
        let ready = self.assignment_now().is_some_and(|(_, _, a)| a.open_attempt().is_some());
        if let Some(run) = &mut self.assignment_run
            && ready
            && !run.handing_in
        {
            run.confirm = !run.confirm;
        }
        cx.notify();
    }

    /// Hands in the attempt: the workspace snapshotted and every check run
    /// off the UI thread, then the attempt submitted and the tutor told.
    pub fn hand_in(&mut self, cx: &mut Context<Self>) {
        self.keep_stuck_points(cx);
        let Some((li, _, a)) = self.assignment_now() else { return };
        let Some(attempt) = a.open_attempt() else { return };
        let Some(vault) = self.vault.clone() else { return };
        if self.assignment_run.as_ref().is_some_and(|r| r.handing_in) {
            return;
        }
        let a = a.clone();
        let parts: Vec<usize> = a.parts.iter().filter(|p| attempt.covers(p.number)).map(|p| p.number).collect();
        let n = attempt.number;
        let folder = self.library.lessons[li].lesson.folder.clone();
        let path = a.path.clone();
        if let Some(run) = &mut self.assignment_run {
            run.handing_in = true;
            run.confirm = false;
        }
        let task = cx.background_executor().spawn(async move {
            let snapshot = assignment::snapshot(&vault, &folder, &a, n).map_err(|e| format!("Couldn't snapshot the workspace: {e}"))?;
            crate::index::of(&vault).touched([snapshot.clone()]);
            Ok::<_, String>((snapshot, assignment::run_checks(&vault, &folder, &a, &parts)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(run) = this.assignment_run.as_mut().filter(|r| r.path == path) {
                    run.handing_in = false;
                }
                let (snapshot, checks) = match result {
                    Ok(found) => found,
                    Err(error) => {
                        this.notice = Some((error, true));
                        cx.notify();
                        return;
                    }
                };
                let Some((li, ai)) = this.find_assignment(&path) else { return };
                let written = this.read_note(&path).and_then(|text| assignment::hand_in(&text, chrono::Utc::now(), &checks, None));
                match written {
                    Ok(text) => {
                        this.write_assignment(li, ai, text, cx);
                        let data = &this.library.lessons[li];
                        let a = &data.assignments[ai];
                        let index = a.attempts.iter().rposition(|t| t.submitted.is_some()).unwrap_or(0);
                        if let Some(vault) = &this.vault {
                            let message = super::agents::assignment_submitted_message(a, index);
                            super::agents::tell_tutor(vault, &data.lesson, message, cx);
                        }
                        let passing = checks.iter().filter(|(_, r)| r.passed).count();
                        let summary =
                            if checks.is_empty() { String::new() } else { format!(" {passing} of {} checks passed.", checks.len()) };
                        this.notice = Some((format!("Your files are kept in {snapshot}.{summary}"), false));
                    }
                    Err(error) => this.notice = Some((error, true)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Grade it myself on criterion `c` of the attempt handed in: right (1),
    /// partly (0.5) or wrong (0). The last grade records the attempt.
    pub fn self_grade_criterion(&mut self, c: usize, grade: f32, cx: &mut Context<Self>) {
        let Some((li, ai, a)) = self.assignment_now() else { return };
        if !a.waiting() {
            return;
        }
        let path = a.path.clone();
        let text = match self.read_note(&path) {
            Ok(text) => text,
            Err(error) => {
                self.notice = Some((error, true));
                cx.notify();
                return;
            }
        };
        let input = [CriterionInput { criterion: c, grade, state: None, gap: None, note: String::new() }];
        let read = |p: &str| self.read_note(p);
        let graded = assignment::grade(
            &self.library.lessons[li],
            ai,
            &text,
            &input,
            Grader::Learner,
            "",
            &self.scheduler,
            chrono::Utc::now(),
            chrono::Local::now().naive_local(),
            read,
        );
        match graded {
            Ok(graded) => {
                self.save(graded.files, cx);
                let complete = graded.complete;
                self.library.lessons[li] = graded.data;
                self.notice = None;
                // Complete: the card above says the score and any redo.
                if complete {
                    self.finish_lesson_if_done(li, cx);
                }
            }
            Err(error) => self.notice = Some((error, true)),
        }
        if let Some(run) = &mut self.assignment_run {
            run.self_grading = None;
        }
        cx.notify();
    }

    pub fn toggle_self_grade_criterion(&mut self, c: usize, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.assignment_run {
            run.self_grading = if run.self_grading == Some(c) { None } else { Some(c) };
            run.disputing = None;
        }
        cx.notify();
    }

    /// Disagree with the tutor's grade on criterion `c`: the reason's box.
    pub fn start_dispute(&mut self, c: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = &mut self.assignment_run else { return };
        if run.disputing.as_ref().is_some_and(|(open, _)| *open == c) {
            run.disputing = None;
            cx.notify();
            return;
        }
        let editor = super::test_run::note_box(String::new(), cx);
        let observer = cx.observe(&editor, |_, _, cx| cx.notify());
        run._observers.push(observer);
        let handle = editor.read(cx).focus_handle(cx);
        run.disputing = Some((c, editor));
        run.self_grading = None;
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Sends the dispute: the tutor hears `grade_disputed` and re-grades.
    pub fn send_dispute(&mut self, cx: &mut Context<Self>) {
        let Some((c, editor)) = self.assignment_run.as_ref().and_then(|r| r.disputing.clone()) else { return };
        let reason = editor.read(cx).text().trim().to_owned();
        if reason.is_empty() {
            self.notice = Some(("Say why you disagree, so the tutor can look again.".into(), true));
            cx.notify();
            return;
        }
        let Some((li, _, a)) = self.assignment_now() else { return };
        let Some(attempt) = a.attempts.iter().rev().find(|t| t.submitted.is_some()) else { return };
        let Some(grade) = attempt.grade_of(c) else { return };
        let (note, number, value) = (a.title.clone(), attempt.number, grade.grade);
        let key = course_store::dispute_key(&a.path, number, c);
        let dispute = Dispute { reason: reason.clone(), grade: value, at: chrono::Utc::now() };
        if let Some(vault) = self.vault.clone() {
            course_store::add_dispute(&vault, &key, &dispute);
            let message = super::agents::grade_disputed_message(&note, &format!("criterion {c} (attempt {number})"), &reason);
            super::agents::tell_tutor(&vault, &self.library.lessons[li].lesson, message, cx);
        }
        if let Some(run) = &mut self.assignment_run {
            run.disputes.insert(key, dispute);
            run.disputing = None;
        }
        self.notice = Some(("Sent to your tutor, who will look at it again with your reason.".into(), false));
        cx.notify();
    }

    /// Saves the self-critique (two specific gaps against the exemplar).
    pub fn save_critique(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.assignment_run.as_ref().and_then(|r| r.critique.clone()) else { return };
        let text = editor.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        if self.change_assignment(|note| assignment::self_critique(note, &text), cx) {
            self.notice = Some(("Your self-critique is saved with the attempt; the tutor reads it before critiquing.".into(), false));
        }
        cx.notify();
    }

    /// Moves the part the keys act on.
    pub fn step_part(&mut self, by: isize, cx: &mut Context<Self>) {
        let numbers: Vec<usize> = self.assignment_now().map(|(_, _, a)| a.parts.iter().map(|p| p.number).collect()).unwrap_or_default();
        if let Some(run) = &mut self.assignment_run
            && let Some(at) = numbers.iter().position(|&n| n == run.part)
            && let Some(next) = at.checked_add_signed(by).and_then(|i| numbers.get(i))
        {
            run.part = *next;
            cx.notify();
        }
    }

    pub fn toggle_output(&mut self, n: usize, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.assignment_run {
            if !run.output_open.remove(&n) {
                run.output_open.insert(n);
            }
            cx.notify();
        }
    }

    /// Whether one of the page's editors has focus (its keys are the editor's).
    pub(super) fn assignment_editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.assignment_run.as_ref().is_some_and(|run| {
            run.stuck.iter().any(|(_, e)| e.read(cx).focus_handle(cx).is_focused(window))
                || run.disputing.as_ref().is_some_and(|(_, e)| e.read(cx).focus_handle(cx).is_focused(window))
                || run.critique.as_ref().is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
        })
    }

    /// The page's keys; whether one was used.
    pub(super) fn assignment_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(run) = &self.assignment_run else { return false };
        let (confirm, part, open) = (run.confirm, run.part, run.self_grading.is_some() || run.disputing.is_some());
        let in_progress = self.assignment_now().is_some_and(|(_, _, a)| a.open_attempt().is_some());
        match key {
            "escape" if confirm => self.toggle_hand_in(cx),
            "escape" if open => {
                if let Some(run) = &mut self.assignment_run {
                    run.self_grading = None;
                    run.disputing = None;
                }
                cx.notify();
            }
            "escape" => self.close_assignment(cx),
            "enter" if confirm => self.hand_in(cx),
            "left" | "up" => self.step_part(-1, cx),
            "right" | "down" => self.step_part(1, cx),
            "r" if in_progress => self.run_part_check(part, cx),
            "o" => self.open_workspace(cx),
            "t" => self.ask_tutor_about_part(part, cx),
            "h" if in_progress => self.toggle_hand_in(cx),
            _ => return false,
        }
        let _ = window;
        true
    }

    // ---------- the page ----------

    pub(super) fn render_assignment(&self, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.assignment_run else { return div().into_any_element() };
        let Some((li, _, a)) = self.assignment_now() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    ui::EmptyState::new("This assignment isn't in the lesson any more").icon("file-x").action(
                        ui::Button::new("learn-assignment-gone")
                            .label("Back")
                            .on_click(cx.listener(|this, _, _, cx| this.close_assignment(cx))),
                    ),
                )
                .into_any_element();
        };
        let data = &self.library.lessons[li];
        let width = (self.content_width() - 48.).min(COLUMN);
        let text_width = width - 2.;
        let status_line = format!("Assignment · {}", a.status.label());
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
                ui::Button::new("learn-assignment-back")
                    .icon("arrow-left")
                    .ghost()
                    .tooltip_with(ui::Tip::new("Back").detail("Everything is kept: your workspace, checks and notes").shortcut("Esc"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_assignment(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(format!("{} · {status_line}", data.lesson.title)),
            )
            .child({
                let part = run.part;
                ui::Button::new("learn-assignment-ask")
                    .label("Ask the tutor")
                    .leading(ui::Icon::new("message-circle-question-mark"))
                    .ghost()
                    .tooltip_with(ui::Tip::new("Ask the tutor about this part").shortcut("T"))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_tutor_about_part(part, cx)))
            })
            .child({
                let path = a.path.clone();
                ui::Button::new("learn-assignment-note")
                    .icon("file-text")
                    .ghost()
                    .tooltip("The assignment's note")
                    .on_click(cx.listener(move |this, _, _, cx| this.open_note(&path, cx)))
            });
        let mut column = div().w_full().max_w(px(COLUMN)).flex().flex_col().gap(px(28.));
        column = column.child(self.assignment_header(a, li, c, cx));
        column = column.child(self.assignment_state(a, li, text_width, c, window, cx));
        if a.waiting() {
            column = column.child(self.assignment_waiting(a, text_width, c, cx));
        }
        let graded_attempt = a.attempts.iter().rposition(|t| t.graded.is_some());
        if let Some(index) = graded_attempt.filter(|_| !a.in_progress()) {
            column = column.child(self.assignment_results(a, index, text_width, c, window, cx));
        }
        if a.open_attempt().is_some() || a.status == Status::Assigned {
            column = column.child(self.assignment_parts(a, text_width, c, window, cx));
        }
        column = column.child(self.assignment_handout(a, text_width, c, cx));
        if !a.attempts.is_empty() {
            column = column.child(self.assignment_attempts(a, c));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .id("learn-assignment")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(div().w_full().flex().justify_center().px_6().pt_6().pb_12().child(column)),
            )
            .into_any_element()
    }

    /// The title, status, minutes, help and skills.
    fn assignment_header(&self, a: &Assignment, li: usize, c: ui::Colors, cx: &mut Context<Self>) -> Div {
        let data = &self.library.lessons[li];
        let eyebrow = if a.capstone { "ASSIGNMENT · CAPSTONE" } else { "ASSIGNMENT" };
        let minutes = a
            .minutes
            .map(|m| learn::lesson::minutes_label(m))
            .unwrap_or_else(|| format!("{} min", a.parts.iter().map(|p| a.part_minutes(p.number)).sum::<u32>()));
        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(ui::Badge::new(a.status.label()).tone(status_tone(a.status)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(ui::Icon::new("clock").size(ui::IconSize::Xs).color(c.muted_foreground))
                    .child(minutes),
            )
            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(count(a.parts.len(), "part", "parts")));
        if a.help == HelpMode::HintsOnly {
            meta = meta.child(ui::Badge::new("Hints only").tone(ui::Tone::Warning));
        }
        if let Some(score) = a.score() {
            meta = meta.child(ui::Badge::new(format!("Score {}", percent(score))).tone(if a.passed(data.lesson.mastery_threshold) {
                ui::Tone::Success
            } else {
                ui::Tone::Neutral
            }));
        }
        let skills = div().flex().flex_wrap().gap_1p5().children(a.tests.iter().enumerate().map(|(i, s)| {
            let path = data.atom_named(s).map(|ai| data.atoms[ai].path.clone());
            let chip = ui::Chip::new(("learn-assignment-skill", i), s.clone()).icon("target");
            match path {
                // A skill's page: its estimate and evidence. Right-click: here, in a new tab, beside, or its note.
                Some(path) => {
                    use ui::menu::ContextMenuExt as _;
                    let pane = cx.entity().downgrade();
                    let menu_path = path.clone();
                    div()
                        .id(("learn-assignment-skill-menu", i))
                        .child(chip.on_click(cx.listener(move |this, _, window, cx| {
                            this.close_assignment(cx);
                            this.open_skill(&path, window, cx);
                        })))
                        .context_menu(move |menu, _, _| skill_menu(menu, &pane, &menu_path))
                        .into_any_element()
                }
                None => chip.into_any_element(),
            }
        }));
        let source =
            a.adapted.clone().map(|text| format!("Adapted: {text}")).or_else(|| a.provenance.clone().map(|p| format!("From a {p} source")));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_style(ui::Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(eyebrow))
            // The whole title, wrapped.
            .child(div().text_style(ui::Type::Display).child(a.heading.clone()))
            .child(meta)
            .when(!a.tests.is_empty(), |d| d.child(skills))
            .when_some(source, |d, s| d.child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(s)))
    }

    /// The card with what to do now: start, keep going and hand in, wait,
    /// redo or revise; Hand in's confirmation inside it.
    fn assignment_state(
        &self,
        a: &Assignment,
        li: usize,
        width: f32,
        c: ui::Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(run) = &self.assignment_run else { return div().into_any_element() };
        let today = chrono::Local::now().date_naive();
        let open_label = run.workspace.as_ref().map(Workspace::label).unwrap_or("Open workspace");
        let workspace = ui::Button::new("learn-assignment-workspace")
            .label(open_label)
            .leading(ui::Icon::new("folder-code"))
            .tooltip_with(ui::Tip::new("Your workspace").detail(a.workspace_path(&self.library.lessons[li].lesson.folder)).shortcut("O"))
            .on_click(cx.listener(|this, _, _, cx| this.open_workspace(cx)));
        let (title, detail, actions): (String, String, Vec<AnyElement>) = match a.status {
            Status::Assigned => (
                "Not started".to_owned(),
                format!(
                    "Starting makes your workspace from the starter files. Work through the parts in order; each has a check and a stopping point, so you can stop between sittings."
                ),
                vec![
                    ui::Button::new("learn-assignment-start")
                        .label("Start assignment")
                        .leading(ui::Icon::new("play"))
                        .primary()
                        .loading(run.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.start_assignment(cx)))
                        .into_any_element(),
                ],
            ),
            _ if a.in_progress() => {
                let attempt = a.open_attempt();
                let left = a.parts_left();
                let covered: Vec<usize> =
                    a.parts.iter().filter(|p| attempt.is_some_and(|t| t.covers(p.number))).map(|p| p.number).collect();
                let passing = covered.iter().filter(|n| attempt.and_then(|t| t.check(**n)).is_some_and(|r| r.passed)).count();
                let checked = covered.iter().filter(|n| a.part(**n).is_some_and(|p| p.check.is_some())).count();
                let kind = attempt.map(|t| t.kind).unwrap_or_default();
                let title = match (kind, left.first()) {
                    (AttemptKind::Redo, Some(n)) => format!("Redo · part {n} next"),
                    (AttemptKind::Revision, _) => "Revising after feedback".to_owned(),
                    (_, Some(n)) => format!("Part {n} of {}", a.parts.len()),
                    (_, None) => "Every check passes".to_owned(),
                };
                let mut detail = if checked > 0 {
                    format!("{passing} of {checked} {} passing", if checked == 1 { "check" } else { "checks" })
                } else {
                    "No checks: hand in when the work is done".to_owned()
                };
                if let Some(started) = attempt.and_then(|t| t.started) {
                    detail.push_str(&format!(" · started {}", when(started)));
                }
                if left.is_empty() && checked > 0 {
                    detail.push_str(" · ready to hand in");
                }
                let hand_in = ui::Button::new("learn-assignment-hand-in")
                    .label(if run.handing_in { "Handing in…" } else { "Hand in" })
                    .leading(ui::Icon::new("send"))
                    .loading(run.handing_in)
                    .disabled(run.handing_in)
                    .selected(run.confirm)
                    .tooltip_with(
                        ui::Tip::new("Hand in this attempt").detail("Snapshots your workspace and runs every check").shortcut("H"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_hand_in(cx)));
                let hand_in = if left.is_empty() { hand_in.primary() } else { hand_in.outline() };
                let workspace = if left.is_empty() { workspace.outline() } else { workspace.primary() };
                (title, detail, vec![workspace.into_any_element(), hand_in.into_any_element()])
            }
            Status::Submitted | Status::Grading => {
                let attempt = a.attempts.iter().rev().find(|t| t.submitted.is_some());
                let waiting = attempt.map(|t| a.criteria_for(t).into_iter().filter(|&k| t.grade_of(k).is_none()).count()).unwrap_or(0);
                let detail = format!(
                    "Attempt {} handed in {}. {} for grades: your tutor grades it, or you can grade a criterion yourself below.",
                    attempt.map_or(1, |t| t.number),
                    attempt.and_then(|t| t.submitted).map(when).unwrap_or_default(),
                    count(waiting, "criterion waits", "criteria wait")
                );
                ("Waiting for grades".to_owned(), detail, vec![workspace.ghost().into_any_element()])
            }
            Status::Graded => {
                let redo = a.redo.as_ref();
                let due = redo.is_some_and(|r| r.due <= today);
                let parts = redo.map(|r| r.parts.clone()).unwrap_or_default();
                let parts_text = if parts.is_empty() {
                    "every part".to_owned()
                } else {
                    format!(
                        "part{} {}",
                        if parts.len() == 1 { "" } else { "s" },
                        parts.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")
                    )
                };
                let detail = match redo {
                    Some(_) if due => format!(
                        "A redo is due on {parts_text}: cold, the same timebox, in a fresh copy of the starter files. It shows you can do it alone."
                    ),
                    Some(r) => format!(
                        "A redo on {parts_text} is due {}: done cold a few days on, it shows you can do it alone. Meanwhile you can revise after the feedback.",
                        day(r.due)
                    ),
                    None => "Graded.".to_owned(),
                };
                let redo_button = ui::Button::new("learn-assignment-redo")
                    .label(if due { "Start redo" } else { "Start redo early" })
                    .leading(ui::Icon::new("rotate-ccw"))
                    .loading(run.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.start_redo(cx)));
                let redo_button = if due { redo_button.primary() } else { redo_button.outline() };
                let revise = ui::Button::new("learn-assignment-revise")
                    .label("Revise")
                    .leading(ui::Icon::new("pencil"))
                    .ghost()
                    .tooltip("Rework it after the feedback (it completes the assignment, but proves nothing about doing it alone)")
                    .on_click(cx.listener(|this, _, _, cx| this.revise_assignment(cx)));
                (
                    format!("Graded · {}", a.score().map(percent).unwrap_or_default()),
                    detail,
                    vec![revise.into_any_element(), redo_button.into_any_element()],
                )
            }
            Status::Done => {
                let passed = a.passed(self.library.lessons[li].lesson.mastery_threshold);
                let detail = if passed {
                    "Done, and passed: an unaided attempt or a redo reached the bar.".to_owned()
                } else {
                    "Done. It passes once an unaided attempt or a redo reaches the bar.".to_owned()
                };
                let revise = ui::Button::new("learn-assignment-revise")
                    .label("Revise")
                    .leading(ui::Icon::new("pencil"))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.revise_assignment(cx)));
                (
                    format!("Done · {}", a.score().map(percent).unwrap_or_default()),
                    detail,
                    vec![workspace.ghost().into_any_element(), revise.into_any_element()],
                )
            }
            _ => (a.status.label().to_owned(), String::new(), vec![workspace.into_any_element()]),
        };
        let mut card = ui::Card::new().w_full().bg(super::render::card_fill(c)).px_5().py_4().flex().flex_col().gap_3().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_4()
                .gap_y_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_style(ui::Type::Title).child(title))
                        .when(!detail.is_empty(), |d| {
                            d.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(detail))
                        }),
                )
                .child(div().flex_none().flex().flex_wrap().items_center().gap_2().children(actions)),
        );
        // Part progress: a segment per part.
        if a.in_progress() {
            let mut segments = div().flex().gap(px(3.)).w_full();
            for p in &a.parts {
                let tone = match part_status(a, p.number) {
                    PartStatus::Passing | PartStatus::Done => c.success,
                    PartStatus::Failing => c.danger,
                    PartStatus::InProgress => c.accent,
                    PartStatus::NotStarted => c.foreground.opacity(0.12),
                    PartStatus::NotDue => c.foreground.opacity(0.05),
                };
                segments = segments.child(div().flex_1().h(px(4.)).rounded_full().bg(tone));
            }
            card = card.child(segments);
        }
        if run.handing_in {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(ui::Spinner::new("learn-assignment-handing-in").size(ui::IconSize::Sm))
                    .child("Snapshotting your workspace and running every check…"),
            );
        } else if run.confirm {
            let left = a.parts_left();
            let warning = if left.is_empty() {
                None
            } else {
                Some(format!(
                    "{} not passing yet: {}. You can still hand in; the tutor grades what's there.",
                    if left.len() == 1 { "One part's check is" } else { "Some parts' checks are" },
                    left.iter().map(|n| format!("part {n}")).collect::<Vec<_>>().join(", ")
                ))
            };
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_3()
                    .rounded(ui::radius::LG)
                    .bg(c.surface_sunken)
                    .child(div().text_style(ui::Type::BodyStrong).child(format!("Hand in attempt {}?", a.open_attempt().map_or(1, |t| t.number))))
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Your workspace is copied as it is now and every check runs. Then the tutor grades it, criterion by criterion; this attempt can't change after."))
                    .when_some(warning, |d, w| d.child(div().flex().items_start().gap_2().text_style(ui::Type::Small).text_color(c.warning).child(div().pt(px(2.)).child(ui::Icon::new("triangle-alert").size(ui::IconSize::Xs).color(c.warning))).child(div().flex_1().min_w_0().child(w))))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(ui::Button::new("learn-assignment-confirm").label("Hand in").primary().shortcut("Return").on_click(cx.listener(|this, _, _, cx| this.hand_in(cx))))
                            .child(ui::Button::new("learn-assignment-cancel").label("Keep working").ghost().shortcut("Esc").on_click(cx.listener(|this, _, _, cx| this.toggle_hand_in(cx)))),
                    ),
            );
        }
        let _ = (width, window);
        card.children(self.render_notice(c)).into_any_element()
    }

    /// The parts: status, minutes, stopping point, skills, Run check and
    /// its output, Ask the tutor, and the stuck-points box.
    fn assignment_parts(&self, a: &Assignment, width: f32, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.assignment_run else { return div().into_any_element() };
        let attempt = a.open_attempt();
        let started = attempt.is_some();
        let mut list = div().flex().flex_col().gap_3();
        for p in &a.parts {
            let n = p.number;
            let status = if started { part_status(a, n) } else { PartStatus::NotStarted };
            let focused = run.part == n;
            let check = attempt.and_then(|t| t.check(n));
            let checking = run.checking.contains(&n) || run.handing_in && p.check.is_some();
            let header = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_3()
                .gap_y_1()
                .child(
                    div()
                        .flex_none()
                        .size(px(24.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(status.tone().soft(&c).0)
                        .text_color(status.tone().soft(&c).1)
                        .text_style(ui::Type::Caption)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(match status {
                            PartStatus::Passing | PartStatus::Done => {
                                ui::Icon::new("check").size(ui::IconSize::Xs).color(status.tone().soft(&c).1).into_any_element()
                            }
                            PartStatus::Failing => {
                                ui::Icon::new("x").size(ui::IconSize::Xs).color(status.tone().soft(&c).1).into_any_element()
                            }
                            _ => div().child(n.to_string()).into_any_element(),
                        }),
                )
                .child(div().flex_1().min_w(px(180.)).text_style(ui::Type::Title).child(format!("Part {n} · {}", p.title)))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_style(ui::Type::Small)
                                .text_color(c.muted_foreground)
                                .tabular_nums()
                                .child(format!("{} min", a.part_minutes(n))),
                        )
                        .child(ui::Badge::new(status.label()).tone(status.tone())),
                );
            let mut block = div()
                .id(("learn-assignment-part", n))
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .rounded(ui::radius::LG)
                .border_1()
                .border_color(if focused && started { c.accent.opacity(0.6) } else { c.border })
                .when(status == PartStatus::NotDue, |d| d.opacity(0.6))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(run) = &mut this.assignment_run {
                        run.part = n;
                        cx.notify();
                    }
                }))
                .child(header);
            if !p.stop_when.is_empty() {
                block = block.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(div().flex_none().pt(px(4.)).child(ui::Icon::new("flag").size(ui::IconSize::Xs).color(c.muted_foreground)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child("Stop when"))
                                .child(self.card_text(format!("{}#part{n}#stop", a.path), &p.stop_when, width - 70., cx)),
                        ),
                );
            }
            if !p.text.trim().is_empty() {
                block = block.child(self.text(format!("{}#part{n}#text", a.path), &p.text, width - 34., cx));
            }
            if !p.skills.is_empty() {
                // Each a link to its skill's page, with the chips' right-click menu.
                let lesson = self.find_assignment(&a.path).map(|(li, _)| &self.library.lessons[li]);
                block = block.child(div().flex().flex_wrap().gap_1p5().children(p.skills.iter().enumerate().map(|(k, s)| {
                    let badge = ui::Badge::new(s.clone()).outline();
                    match lesson.and_then(|l| l.atom_named(s).map(|ai| l.atoms[ai].path.clone())) {
                        Some(path) => skill_link(("learn-part-skill", n * 1000 + k), badge, path, c, cx),
                        None => badge.into_any_element(),
                    }
                })));
            }
            if started && status != PartStatus::NotDue {
                let mut actions = div().flex().flex_wrap().items_center().gap_2();
                if let Some(command) = &p.check {
                    actions = actions.child(
                        ui::Button::new(("learn-assignment-check", n))
                            .label(if checking {
                                "Running…"
                            } else if check.is_some() {
                                "Run check again"
                            } else {
                                "Run check"
                            })
                            .leading(ui::Icon::new("play"))
                            .loading(checking)
                            .disabled(checking)
                            .when(focused, |b| b.outline())
                            .when(!focused, |b| b.ghost())
                            .tooltip_with(ui::Tip::new("Run the part's check").detail(command.clone()).shortcut("R"))
                            .on_click(cx.listener(move |this, _, _, cx| this.run_part_check(n, cx))),
                    );
                } else {
                    actions = actions.child(
                        div()
                            .text_style(ui::Type::Small)
                            .text_color(c.muted_foreground)
                            .child("No check: the tutor grades it from the rubric."),
                    );
                }
                actions = actions.child(div().flex_1()).child(
                    ui::Button::new(("learn-assignment-part-ask", n))
                        .label("Ask the tutor")
                        .leading(ui::Icon::new("message-circle-question-mark"))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| this.ask_tutor_about_part(n, cx))),
                );
                block = block.child(actions);
                if let Some(result) = check {
                    let open = run.output_open.contains(&n);
                    let summary = if result.passed {
                        "Passed".to_owned()
                    } else if result.status.is_empty() {
                        "Failed".to_owned()
                    } else {
                        format!("Failed · {}", result.status)
                    };
                    let label = if result.output.trim().is_empty() {
                        format!("Check: {summary} (no output)")
                    } else {
                        format!("Check output · {summary}")
                    };
                    block = block.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                ui::Disclosure::new(("learn-assignment-output", n), label)
                                    .open(open)
                                    .on_toggle(cx.listener(move |this, _: &bool, _, cx| this.toggle_output(n, cx))),
                            )
                            .when(open && !result.output.trim().is_empty(), |d| {
                                d.child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .rounded(ui::radius::MD)
                                        .bg(c.surface_sunken)
                                        .font_family(crate::code::MONO)
                                        .text_size(px(12.))
                                        .text_color(c.foreground)
                                        .max_h(px(260.))
                                        .overflow_hidden()
                                        .children(
                                            result
                                                .output
                                                .lines()
                                                .take(60)
                                                .map(|l| div().child(if l.is_empty() { " ".to_owned() } else { l.to_owned() })),
                                        ),
                                )
                            }),
                    );
                }
                // Stuck points: those noted, then the box.
                let noted: Vec<&String> =
                    attempt.map(|t| t.stuck.iter().filter(|(p, _)| *p == n).map(|(_, s)| s).collect()).unwrap_or_default();
                let mut stuck = div().flex().flex_col().gap_2().child(Self::caption(
                    c,
                    if noted.is_empty() { "Stuck points".to_owned() } else { format!("Stuck points · {}", noted.len()) },
                ));
                for (i, s) in noted.iter().enumerate() {
                    stuck = stuck.child(div().pl_3().border_l_2().border_color(c.border).child(self.card_text(
                        format!("{}#part{n}#stuck{i}", a.path),
                        s,
                        width - 50.,
                        cx,
                    )));
                }
                if let Some((_, editor)) = run.stuck.iter().find(|(p, _)| *p == n) {
                    let empty = editor.read(cx).text().trim().is_empty();
                    stuck = stuck
                        .child(Self::note_frame(
                            ("learn-stuck-box", n),
                            editor,
                            STUCK_HEIGHT,
                            "Where are you stuck? What did you try, and what happened?",
                            c,
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .text_style(ui::Type::Caption)
                                        .text_color(c.muted_foreground)
                                        .child("Your tutor reads these when it helps and when it grades."),
                                )
                                .child(
                                    ui::Button::new(("learn-stuck-note", n))
                                        .label("Note it")
                                        .outline()
                                        .disabled(empty)
                                        .on_click(cx.listener(move |this, _, _, cx| this.note_stuck(n, cx))),
                                ),
                        );
                }
                block = block.child(stuck);
            }
            list = list.child(block);
        }
        section("Parts", count(a.parts.len(), "part", "parts"), list.into_any_element(), c).into_any_element()
    }

    /// Criteria waiting for grades, each with Grade it myself.
    fn assignment_waiting(&self, a: &Assignment, width: f32, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.assignment_run else { return div().into_any_element() };
        let Some(attempt) = a.attempts.iter().rev().find(|t| t.submitted.is_some()) else { return div().into_any_element() };
        let criteria = a.criteria_for(attempt);
        let mut list = div().flex().flex_col().gap_2();
        for &k in &criteria {
            let criterion = &a.rubric[k - 1];
            let grade = attempt.grade_of(k);
            let open = run.self_grading == Some(k);
            let mut row = div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(ui::radius::LG)
                .border_1()
                .border_color(if open { c.accent.opacity(0.6) } else { c.border })
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(self.card_text(
                            format!("{}#criterion{k}", a.path),
                            &criterion.text,
                            width - 200.,
                            cx,
                        )))
                        .child(
                            div()
                                .flex_none()
                                .text_style(ui::Type::Small)
                                .text_color(c.muted_foreground)
                                .tabular_nums()
                                .child(format!("{} pt", points(criterion.points))),
                        )
                        .child(match grade {
                            Some(g) => div()
                                .flex_none()
                                .child(
                                    ui::Badge::new(format!("{} · {}", grade_words(g.grade), grader_short(g.grader)))
                                        .tone(grade_tone(g.grade)),
                                )
                                .into_any_element(),
                            None => ui::Button::new(("learn-assignment-grade-myself", k))
                                .label("Grade it myself")
                                .outline()
                                .selected(open)
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_self_grade_criterion(k, cx)))
                                .into_any_element(),
                        }),
                );
            if open {
                row = row.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .rounded(ui::radius::MD)
                        .bg(c.surface_sunken)
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!(
                            "Compare your work with the criterion{}. The tutor's grade, if it comes later, replaces yours.",
                            if criterion.skills.is_empty() {
                                String::new()
                            } else {
                                format!(" (it measures {})", criterion.skills.join(", "))
                            }
                        )))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    ui::Button::new(("learn-criterion-right", k))
                                        .label("Right")
                                        .icon("check")
                                        .on_click(cx.listener(move |this, _, _, cx| this.self_grade_criterion(k, 1., cx))),
                                )
                                .child(
                                    ui::Button::new(("learn-criterion-partly", k))
                                        .label("Partly")
                                        .on_click(cx.listener(move |this, _, _, cx| this.self_grade_criterion(k, 0.5, cx))),
                                )
                                .child(
                                    ui::Button::new(("learn-criterion-wrong", k))
                                        .label("Wrong")
                                        .icon("x")
                                        .on_click(cx.listener(move |this, _, _, cx| this.self_grade_criterion(k, 0., cx))),
                                ),
                        ),
                );
            }
            list = list.child(row);
        }
        let waiting = criteria.iter().filter(|&&k| attempt.grade_of(k).is_none()).count();
        section("Grades", format!("{} of {} waiting", waiting, criteria.len()), list.into_any_element(), c).into_any_element()
    }

    /// The latest graded attempt: its score, each criterion's grade, the
    /// overall feedback, the self-critique, the reference and exemplar,
    /// then its stuck points and help.
    fn assignment_results(
        &self,
        a: &Assignment,
        index: usize,
        width: f32,
        c: ui::Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(run) = &self.assignment_run else { return div().into_any_element() };
        let attempt = &a.attempts[index];
        let criteria = a.criteria_for(attempt);
        let score = a.score_as_of(index).unwrap_or(0.);
        let threshold = self.assignment_now().map(|(li, _, _)| self.library.lessons[li].lesson.mastery_threshold).unwrap_or(0.8);
        let head = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap_x_4()
            .gap_y_2()
            .child(
                div()
                    .text_style(ui::Type::Display)
                    .tabular_nums()
                    .text_color(if score >= threshold - 1e-4 { c.success } else { c.foreground })
                    .child(percent(score)),
            )
            .child(
                div()
                    .pb_1()
                    .flex()
                    .flex_col()
                    .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!(
                        "of the rubric's points · attempt {}{} · {}",
                        attempt.number,
                        kind_words(attempt.kind),
                        assist_words(attempt.assist)
                    )))
                    .child(
                        div()
                            .text_style(ui::Type::Caption)
                            .text_color(c.muted_foreground)
                            .child(format!("Passing is {} from an unaided attempt or a redo", percent(threshold))),
                    ),
            );
        let mut list = div().flex().flex_col().gap_2();
        for &k in &criteria {
            let criterion = &a.rubric[k - 1];
            let Some(grade) = attempt.grade_of(k) else { continue };
            let key = course_store::dispute_key(&a.path, attempt.number, k);
            let dispute = run.disputes.get(&key);
            let regraded = dispute.is_some_and(|d| (d.grade - grade.grade).abs() > 1e-3);
            let disputing = run.disputing.as_ref().filter(|(open, _)| *open == k).map(|(_, e)| e.clone());
            let mut row = div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(ui::radius::LG)
                .border_1()
                .border_color(c.border)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(self.card_text(
                            format!("{}#criterion{k}", a.path),
                            &criterion.text,
                            width - 200.,
                            cx,
                        )))
                        .child(div().flex_none().text_style(ui::Type::Small).text_color(c.muted_foreground).tabular_nums().child(format!(
                            "{} of {} pt",
                            points(grade.grade * criterion.points),
                            points(criterion.points)
                        )))
                        .child(div().flex_none().child(ui::Badge::new(grade_words(grade.grade)).tone(grade_tone(grade.grade)))),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .text_style(ui::Type::Caption)
                        .text_color(c.muted_foreground)
                        .child(grade.grader.label())
                        .when_some(grade.state, |d, s| d.child(ui::Badge::new(s.id()).outline()))
                        .when_some(grade.gap.clone(), |d, gap| d.child(format!("missing: {gap}")))
                        .child(div().flex_1())
                        .when(grade.grader == Grader::Tutor && dispute.is_none(), |d| {
                            d.child(
                                ui::Button::new(("learn-criterion-disagree", k))
                                    .label("Disagree")
                                    .ghost()
                                    .selected(disputing.is_some())
                                    .tooltip("Tell the tutor why you think this grade is wrong")
                                    .on_click(cx.listener(move |this, _, window, cx| this.start_dispute(k, window, cx))),
                            )
                        }),
                );
            if !grade.note.trim().is_empty() {
                row = row.child(self.card_text(format!("{}#criterion{k}#note{}", a.path, attempt.number), &grade.note, width - 30., cx));
            }
            if let Some(d) = dispute {
                let text = if regraded {
                    format!("You disagreed ({}); the tutor has graded it again.", when(d.at))
                } else {
                    format!("You disagreed ({}): “{}”. The tutor will look again.", when(d.at), d.reason)
                };
                row = row.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .text_style(ui::Type::Small)
                        .text_color(c.muted_foreground)
                        .child(
                            div()
                                .pt(px(2.))
                                .child(ui::Icon::new("message-square-warning").size(ui::IconSize::Xs).color(c.muted_foreground)),
                        )
                        .child(div().flex_1().min_w_0().child(text)),
                );
            }
            if let Some(editor) = disputing {
                let empty = editor.read(cx).text().trim().is_empty();
                row = row.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .rounded(ui::radius::MD)
                        .bg(c.surface_sunken)
                        .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child("Why is this grade wrong? Point to your work and the criterion. The tutor re-grades with your reason; if you still disagree, your own grade stands."))
                        .child(Self::note_frame(("learn-dispute-box", k), &editor, REASON_HEIGHT, "Your reason", c, window, cx))
                        .child(div().flex().gap_2().child(ui::Button::new(("learn-dispute-send", k)).label("Send to the tutor").primary().disabled(empty).on_click(cx.listener(|this, _, _, cx| this.send_dispute(cx)))).child(ui::Button::new(("learn-dispute-cancel", k)).label("Cancel").ghost().shortcut("Esc").on_click(cx.listener(move |this, _, window, cx| this.start_dispute(k, window, cx))))),
                );
            }
            list = list.child(row);
        }
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(head)
            .child(ui::Progress::new(score).height(px(4.)).tone(if score >= threshold - 1e-4 {
                ui::Tone::Success
            } else {
                ui::Tone::Accent
            }))
            .child(list);
        if !attempt.feedback.trim().is_empty() {
            body = body.child(div().flex().flex_col().gap_1().child(Self::caption(c, "Feedback")).child(self.text(
                format!("{}#feedback{}", a.path, attempt.number),
                &attempt.feedback,
                width,
                cx,
            )));
        }
        // Subjective work: compare with the exemplar, name two specific gaps.
        if let Some(exemplar) = run.exemplar.clone() {
            let saved = attempt.self_critique.trim().to_owned();
            let mut critique = div().flex().flex_col().gap_2().child(Self::caption(c, "Self-critique")).child(
                div()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child("Compare your work with the exemplar and name two specific gaps. You stay the judge of taste and intent."),
            );
            critique = critique.child(
                div().child(
                    ui::Button::new("learn-assignment-exemplar")
                        .label("Open the exemplar")
                        .leading(ui::Icon::new("image"))
                        .outline()
                        .on_click(cx.listener(move |this, _, _, cx| this.open_hidden(&exemplar, cx))),
                ),
            );
            if let Some(editor) = &run.critique {
                let empty = editor.read(cx).text().trim().is_empty();
                critique =
                    critique.child(Self::note_frame("learn-critique-box", editor, CRITIQUE_HEIGHT, "1. …\n2. …", c, window, cx)).child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                ui::Button::new("learn-critique-save")
                                    .label(if saved.is_empty() { "Save" } else { "Save changes" })
                                    .outline()
                                    .disabled(empty)
                                    .on_click(cx.listener(|this, _, _, cx| this.save_critique(cx))),
                            )
                            .when(!saved.is_empty(), |d| {
                                d.child(div().text_style(ui::Type::Caption).text_color(c.muted_foreground).child("Saved with the attempt."))
                            }),
                    );
            }
            body = body.child(critique);
        }
        // The reference once no redo is waiting (so a redo stays cold).
        if let Some(reference) = run.reference.clone() {
            let allowed = a.redo.is_none() && matches!(a.status, Status::Done | Status::Graded);
            body = body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        ui::Button::new("learn-assignment-reference")
                            .label("Open the reference solution")
                            .leading(ui::Icon::new("book-open-check"))
                            .outline()
                            .disabled(!allowed)
                            .on_click(cx.listener(move |this, _, _, cx| this.open_hidden(&reference, cx))),
                    )
                    .when(!allowed, |d| {
                        d.child(
                            div()
                                .text_style(ui::Type::Caption)
                                .text_color(c.muted_foreground)
                                .child("After your redo, so the redo stays cold."),
                        )
                    }),
            );
        }
        // Then the stuck points and the help, last.
        if !attempt.stuck.is_empty() || !attempt.help.is_empty() {
            let mut last = div().flex().flex_col().gap_2().child(ui::separator(cx));
            if !attempt.stuck.is_empty() {
                last = last.child(Self::caption(c, "Your stuck points"));
                for (i, (p, s)) in attempt.stuck.iter().enumerate() {
                    last = last.child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .pt(px(3.))
                                    .text_style(ui::Type::Caption)
                                    .text_color(c.muted_foreground)
                                    .w(px(48.))
                                    .child(format!("Part {p}")),
                            )
                            .child(div().flex_1().min_w_0().child(self.card_text(
                                format!("{}#a{}#stuck{i}", a.path, attempt.number),
                                s,
                                width - 60.,
                                cx,
                            ))),
                    );
                }
            }
            if !attempt.help.is_empty() {
                last = last.child(Self::caption(c, "Help you had"));
                for h in &attempt.help {
                    let place = h.part.map(|p| format!("Part {p} · ")).unwrap_or_default();
                    last = last.child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(format!(
                        "{place}{}{}",
                        h.label,
                        if h.text.is_empty() { String::new() } else { format!(": {}", h.text) }
                    )));
                }
            }
            body = body.child(last);
        }
        section("Results", format!("Attempt {}{}", attempt.number, kind_words(attempt.kind)), body.into_any_element(), c).into_any_element()
    }

    /// Opens a file of the hidden material (the reference, the exemplar).
    pub fn open_hidden(&mut self, path: &str, cx: &mut Context<Self>) {
        let is_dir = self.vault.as_ref().is_some_and(|v| v.join(path).is_dir());
        if path.ends_with(".md") {
            cx.emit(LearnEvent::OpenNote(path.to_owned()));
        } else if !is_dir && CODE.iter().chain(["ipynb"].iter()).any(|e| path.to_lowercase().ends_with(&format!(".{e}"))) {
            cx.emit(LearnEvent::OpenCode(path.to_owned()));
        } else {
            cx.emit(LearnEvent::OpenFile(path.to_owned()));
        }
    }

    /// Goal, Spec and Hand in, as the handout has them.
    fn assignment_handout(&self, a: &Assignment, width: f32, c: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let mut body = div().flex().flex_col().gap_4();
        for (title, text, key) in [("Goal", &a.goal, "goal"), ("Spec", &a.spec, "spec"), ("Hand in", &a.hand_in, "hand-in")] {
            if !text.trim().is_empty() {
                body = body.child(div().flex().flex_col().gap_1().child(Self::caption(c, title.to_owned())).child(self.text(
                    format!("{}#{key}", a.path),
                    text,
                    width,
                    cx,
                )));
            }
        }
        section(
            "The assignment",
            if a.help == HelpMode::HintsOnly {
                "Hints only: the tutor never gives a worked solution".to_owned()
            } else {
                "Ask the tutor when you're stuck".to_owned()
            },
            body.into_any_element(),
            c,
        )
        .into_any_element()
    }

    /// Every attempt so far.
    fn assignment_attempts(&self, a: &Assignment, c: ui::Colors) -> AnyElement {
        let mut list = div().flex().flex_col().gap_px();
        for t in a.attempts.iter().rev() {
            let parts = if t.parts.is_empty() {
                String::new()
            } else {
                format!(" · parts {}", t.parts.iter().map(usize::to_string).collect::<Vec<_>>().join(", "))
            };
            let checks = if t.checks.is_empty() {
                String::new()
            } else {
                format!("{} of {} checks", t.checks.iter().filter(|(_, r)| r.passed).count(), t.checks.len())
            };
            let state = match (t.submitted, t.graded) {
                (None, _) => "in progress".to_owned(),
                (Some(at), None) => format!("handed in {}", when(at)),
                (Some(at), Some(_)) => format!("handed in {} · {}", when(at), t.score.map(percent).unwrap_or_default()),
            };
            let detail =
                [state, checks, assist_words(t.assist).to_owned()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            list = list.child(
                ui::ListItem::new(("learn-assignment-attempt", t.number), format!("Attempt {}{}{parts}", t.number, kind_words(t.kind)))
                    .icon(if t.graded.is_some() {
                        "circle-check"
                    } else if t.submitted.is_some() {
                        "clock"
                    } else {
                        "circle-dot"
                    })
                    .description(detail),
            );
        }
        if let Some(redo) = &a.redo {
            list = list.child(
                ui::ListItem::new("learn-assignment-redo-row", format!("Redo due {}", day(redo.due))).icon("rotate-ccw").description(
                    if redo.parts.is_empty() {
                        "every part".to_owned()
                    } else {
                        format!("parts {}", redo.parts.iter().map(usize::to_string).collect::<Vec<_>>().join(", "))
                    },
                ),
            );
        }
        section("Attempts", count(a.attempts.len(), "attempt", "attempts"), list.into_any_element(), c).into_any_element()
    }

    // ---------- verification runs ----------

    /// The assignment open: (its status, the part the keys act on, checks
    /// running, handing in, the confirmation showing).
    pub fn assignment_for_test(&self) -> Option<(Status, usize, usize, bool, bool)> {
        let run = self.assignment_run.as_ref()?;
        let (_, _, a) = self.assignment_now()?;
        Some((a.status, run.part, run.checking.len(), run.handing_in, run.confirm))
    }

    /// Types `text` into part `n`'s stuck box (as typing would leave it).
    pub fn stuck_box_for_test(&self, n: usize, window: &mut Window, cx: &mut App) -> bool {
        let Some(run) = &self.assignment_run else { return false };
        let Some((_, editor)) = run.stuck.iter().find(|(p, _)| *p == n) else { return false };
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        true
    }

    /// The dispute box's editor, when open.
    pub fn dispute_box_for_test(&self) -> Option<Entity<NoteEditor>> {
        self.assignment_run.as_ref()?.disputing.as_ref().map(|(_, e)| e.clone())
    }
}

fn points(value: f32) -> String {
    if (value - value.round()).abs() < 0.01 { format!("{}", value.round() as i32) } else { format!("{value:.1}") }
}

fn grade_tone(grade: f32) -> ui::Tone {
    if grade >= 0.999 {
        ui::Tone::Success
    } else if grade <= 0.001 {
        ui::Tone::Danger
    } else {
        ui::Tone::Warning
    }
}

fn grader_short(grader: Grader) -> &'static str {
    match grader {
        Grader::App => "the app",
        Grader::Tutor => "tutor",
        Grader::Learner => "you",
    }
}

/// A section of the page: its title and a line beside it, then its body.
pub(super) fn section(title: &str, line: String, body: AnyElement, c: ui::Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_3()
                .pb_2()
                .border_b_1()
                .border_color(c.border)
                .child(div().flex_none().text_style(ui::Type::Title).child(title.to_owned()))
                .child(div().min_w_0().text_style(ui::Type::Small).text_color(c.muted_foreground).child(line)),
        )
        .child(body)
}

/// A skill chip's right-click menu: its page here, in a new Learn tab or
/// beside, and its note.
fn skill_menu(menu: ui::menu::PopupMenu, pane: &WeakEntity<LearnPane>, path: &str) -> ui::menu::PopupMenu {
    use ui::menu::{PopupMenuItem, icon};
    let row = |label: &'static str, name: &str, act: fn(&mut LearnPane, &str, &mut Window, &mut Context<LearnPane>)| {
        let (pane, path) = (pane.clone(), path.to_owned());
        PopupMenuItem::new(label).icon(icon(name)).on_click(move |_, window, cx| {
            let _ = pane.update(cx, |this, cx| act(this, &path, window, cx));
        })
    };
    menu.item(row("Open", "target", |this, path, window, cx| {
        this.close_assignment(cx);
        this.open_skill(path, window, cx);
    }))
    .item(row("Open in new tab", "square-plus", |_, path, _, cx| cx.emit(LearnEvent::OpenPage { path: path.to_owned(), beside: false })))
    .item(row("Open beside", "columns-2", |_, path, _, cx| cx.emit(LearnEvent::OpenPage { path: path.to_owned(), beside: true })))
    .separator()
    .item(row("Open its note", "file-text", |_, path, _, cx| cx.emit(LearnEvent::OpenNote(path.to_owned()))))
}

/// `child` (a skill's badge) as a link to the skill's page: a click opens
/// it here, and the right-click menu offers a new tab, beside, or its note.
fn skill_link(id: (&'static str, usize), child: impl IntoElement, path: String, c: ui::Colors, cx: &mut Context<LearnPane>) -> AnyElement {
    use ui::menu::ContextMenuExt as _;
    let pane = cx.entity().downgrade();
    let menu_path = path.clone();
    div()
        .id(id)
        .cursor_pointer()
        .rounded(ui::radius::MD)
        .hover(move |s| s.bg(c.hover))
        .child(child)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_assignment(cx);
            this.open_skill(&path, window, cx);
        }))
        .context_menu(move |menu, _, _| skill_menu(menu, &pane, &menu_path))
        .into_any_element()
}
