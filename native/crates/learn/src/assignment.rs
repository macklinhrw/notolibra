//! Assignment atoms (docs/learn-course-design.md, section 2; November 2,
//! 2026): long-form work that applies several skills together and leaves an
//! artifact, done over hours or days in a real workspace, graded per skill.
//! Macklin: "what is our relation with 'assignments' or this general concept
//! of longer-form asynchronous work (as opposed to quizzes) that is more
//! practical application by doing, and subsequently revealing gaps in your
//! own understanding of the content".
//!
//! An assignment is a note with `type: assignment-atom` in the lesson's
//! `Atoms/Assignments` folder (found by its type anywhere in the lesson's
//! folder). It reads as a course handout with a Gradescope-style rubric:
//!
//! ````markdown
//! ---
//! type: assignment-atom
//! lesson: "[[Learning chain rule]]"
//! tests: ["[[Write the _backward closures]]", "[[Implement backward()]]"]
//! source: "[[Research/Sources/S4 micrograd exercises notebook]]"
//! provenance: adapted              # course, textbook, adapted, original
//! adapted: "S4 §2's operations, extended to the whole engine"
//! workspace: "Assignments/Rebuild micrograd"
//! minutes: 150
//! help: hints                      # hints, or hints-only (never a worked solution)
//! capstone: true
//! status: assigned                 # assigned, started, submitted, grading, graded, revising, done
//! ---
//! # Rebuild micrograd from a blank file
//!
//! ## Goal
//! …
//! ## Spec
//! …
//! ## Parts
//!
//! ### Part 1 · The engine (60 min)
//!
//! - check: python3 check_engine.py
//! - stop when: the check's forward and backward tests pass.
//! - skills: [[Write the _backward closures]], [[Implement backward()]]
//!
//! ## Hand in
//! …
//! ## Rubric
//!
//! - Each operation's local derivative is right (3) · skills: [[Write the _backward closures]]
//!
//! ## Attempts
//!
//! ### Attempt 1
//!
//! - started: 2026-11-03T18:02:00Z
//! - submitted: 2026-11-04T20:41:00Z
//! - graded: 2026-11-05T09:12:00Z
//! - minutes: 165
//! - assist: hinted                 # unaided, hinted, post-explanation
//! - check: part 1 pass · part 2 pass · part 3 fail · exit 1
//! - score: 0.8
//!
//! #### Grades
//!
//! - 1: 1 · tutor · sound
//! - 2: 0 · tutor · misconception · "a reused node's grad is overwritten"
//!
//! #### Feedback
//! …
//! #### Stuck points
//!
//! Part 3: the loss stayed at 6.0 after the first step.
//!
//! #### Help
//!
//! - 2026-11-04 18:20 · part 3 · hint 2 (smaller subproblem): "print one weight's grad"
//!
//! #### Self-critique
//! …
//! #### Check output
//!
//! ##### Part 3
//! ```
//! …
//! ```
//!
//! ## Redo
//!
//! - due: 2026-11-08
//! - parts: 1, 3
//! ````
//!
//! A revision's heading is `### Attempt 2 · revision`, a redo's
//! `### Attempt 3 · redo` (with `- parts:` when it redoes only some).
//!
//! **The workspace** (`workspace`, relative to the lesson's folder; by
//! default `Assignments/<title>`) is made from the starter files in
//! `Research/Assignments/<name>/starter/` the first time the assignment
//! opens ([`ensure_workspace`]) and never overwritten after; hidden material
//! (reference solution, hidden checks, exemplar) lives in
//! `Research/Assignments/<name>/`, `<name>` being the workspace's folder
//! name. **Hand in** snapshots the workspace into `.attempts/<n>/` inside
//! it ([`snapshot`]) and records each part's check ([`run_checks`],
//! `code::run_check`, run by the app off the UI thread).
//!
//! **Grading** ([`grade`], shared by the tutor's `grade_assignment` and a
//! self-grade, as `crate::grading` is for tests): a grade, state and note
//! per rubric criterion; the score is the points earned of the total. Once
//! every criterion has one, the attempt is recorded once: its evidence
//! counts (`crate::history`: one attempt's criteria on a skill are a
//! testlet, at most three answers' worth; a part's help discounts the
//! criteria for the skills that part lists), each skill gets one FSRS
//! review and a log line, and a redo is scheduled [`REDO_AFTER_DAYS`] later
//! for the parts that failed their check or had help, unless the attempt
//! was unaided with every check passed. A revision (after feedback) counts
//! as post-explanation: it completes the assignment, the redo shows doing
//! it alone.

use crate::evidence::{Help, HelpKind};
use crate::library::LessonData;
use crate::measure::{Assist, State};
use crate::props::{self, Props, body, link, link_name};
use crate::question::{CheckRun, Grader, contained, fenced, links};
use crate::schedule::{Rating, Scheduler, short_interval};
use crate::test_atom::Grade;
use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone as _, Utc};
use note_model::frontmatter::{PropertyValue, json_string};
use std::path::{Path, PathBuf};

/// Assignment atoms' folder under the lesson's `Atoms` folder.
pub const FOLDER: &str = "Assignments";
/// Workspaces' folder in the lesson's.
pub const WORKSPACES: &str = "Assignments";
/// Hidden material's folder in the lesson's: `Research/Assignments/<name>/`.
pub const HIDDEN: &str = "Research/Assignments";
/// The starter files' folder inside the hidden material's.
pub const STARTER: &str = "starter";
/// Attempt snapshots' folder inside the workspace.
pub const ATTEMPTS: &str = ".attempts";
/// A redo is due this many days after grading (the design's 3–7).
pub const REDO_AFTER_DAYS: i64 = 4;
/// A part's minutes when neither it nor the assignment says.
pub const DEFAULT_PART_MINUTES: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    Assigned,
    Started,
    /// Handed in, waiting for grades.
    Submitted,
    /// Some criteria graded, not all.
    Grading,
    /// Graded, with a redo due.
    Graded,
    /// A revision after feedback in progress.
    Revising,
    Done,
}

impl Status {
    pub const ALL: [Status; 7] =
        [Status::Assigned, Status::Started, Status::Submitted, Status::Grading, Status::Graded, Status::Revising, Status::Done];

    pub fn id(self) -> &'static str {
        match self {
            Status::Assigned => "assigned",
            Status::Started => "started",
            Status::Submitted => "submitted",
            Status::Grading => "grading",
            Status::Graded => "graded",
            Status::Revising => "revising",
            Status::Done => "done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Assigned => "Not started",
            Status::Started => "Started",
            Status::Submitted => "Handed in",
            Status::Grading => "Being graded",
            Status::Graded => "Graded",
            Status::Revising => "Revising",
            Status::Done => "Done",
        }
    }

    pub fn parse(text: &str) -> Option<Status> {
        Status::ALL.into_iter().find(|s| s.id() == text.trim())
    }
}

/// How the tutor may help (`help`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HelpMode {
    /// The hint ladder; a worked solution only when the learner asks.
    #[default]
    Hints,
    /// Never a worked solution, for goals like "solve the exercises myself".
    HintsOnly,
}

impl HelpMode {
    pub fn id(self) -> &'static str {
        match self {
            HelpMode::Hints => "hints",
            HelpMode::HintsOnly => "hints-only",
        }
    }
}

/// One part: a check, a stopping point, minutes and the skills it exercises.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// From 1, as its heading says.
    pub number: usize,
    pub title: String,
    pub minutes: Option<u32>,
    /// A command run in the workspace, judged by its exit status.
    pub check: Option<String>,
    pub stop_when: String,
    pub skills: Vec<String>,
    /// Anything else under its heading.
    pub text: String,
}

/// One rubric criterion.
#[derive(Clone, Debug, PartialEq)]
pub struct Criterion {
    pub text: String,
    pub points: f32,
    /// The skills it is evidence for.
    pub skills: Vec<String>,
    /// Skills it exercises besides (credited at half weight on success).
    pub uses: Vec<String>,
}

/// A criterion's grade in an attempt.
#[derive(Clone, Debug, PartialEq)]
pub struct CriterionGrade {
    /// The criterion, from 1.
    pub criterion: usize,
    pub grade: f32,
    pub grader: Grader,
    pub state: Option<State>,
    /// The missing prerequisite a `gap` names.
    pub gap: Option<String>,
    /// The grader's feedback on it.
    pub note: String,
}

/// What kind of attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AttemptKind {
    #[default]
    First,
    /// After feedback: completes the assignment, counts as post-explanation.
    Revision,
    /// Cold, days later: the parts that failed or had help.
    Redo,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attempt {
    /// From 1.
    pub number: usize,
    pub kind: AttemptKind,
    pub started: Option<DateTime<Utc>>,
    pub submitted: Option<DateTime<Utc>>,
    /// When its grades were recorded (evidence and reviews): once.
    pub graded: Option<DateTime<Utc>>,
    pub minutes: Option<u32>,
    /// The most help any part had.
    pub assist: Assist,
    /// The parts it covers (a redo's); empty: every part.
    pub parts: Vec<usize>,
    /// Each part's check, by part number.
    pub checks: Vec<(usize, CheckRun)>,
    pub score: Option<f32>,
    pub grades: Vec<CriterionGrade>,
    pub feedback: String,
    /// The learner's stuck points, by part.
    pub stuck: Vec<(usize, String)>,
    pub help: Vec<Help>,
    pub self_critique: String,
}

impl Attempt {
    /// Not handed in yet.
    pub fn is_open(&self) -> bool {
        self.submitted.is_none()
    }

    /// Whether it covers part `n`.
    pub fn covers(&self, n: usize) -> bool {
        self.parts.is_empty() || self.parts.contains(&n)
    }

    /// The help part `n` had: a revision is post-explanation throughout;
    /// help recorded on the part counts; an `assist` written without help
    /// entries counts for every part.
    pub fn part_assist(&self, n: usize) -> Assist {
        if self.kind == AttemptKind::Revision {
            return Assist::PostExplanation;
        }
        if self.help.is_empty() {
            return self.assist;
        }
        self.help.iter().filter(|h| h.part == Some(n)).map(|h| h.kind.assist()).max().unwrap_or(Assist::Unaided)
    }

    /// A part's check result, if run.
    pub fn check(&self, n: usize) -> Option<&CheckRun> {
        self.checks.iter().find(|(p, _)| *p == n).map(|(_, run)| run)
    }

    pub fn grade_of(&self, criterion: usize) -> Option<&CriterionGrade> {
        self.grades.iter().find(|g| g.criterion == criterion)
    }
}

/// A redo scheduled.
#[derive(Clone, Debug, PartialEq)]
pub struct Redo {
    pub due: NaiveDate,
    pub parts: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Assignment {
    /// Vault-relative path.
    pub path: String,
    /// The file name, without `.md`.
    pub title: String,
    /// Its `#` heading (the handout's title), else the file name.
    pub heading: String,
    pub lesson: String,
    /// The skills it tests, by name.
    pub tests: Vec<String>,
    pub source: Option<String>,
    pub provenance: Option<String>,
    pub adapted: Option<String>,
    /// Relative to the lesson's folder.
    pub workspace: String,
    pub minutes: Option<u32>,
    pub help: HelpMode,
    pub capstone: bool,
    pub status: Status,
    pub goal: String,
    pub spec: String,
    pub parts: Vec<Part>,
    pub hand_in: String,
    pub rubric: Vec<Criterion>,
    pub attempts: Vec<Attempt>,
    pub redo: Option<Redo>,
}

impl Assignment {
    pub fn parse(path: &str, content: &str) -> Option<Assignment> {
        let props = Props::read(content);
        if props.text("type") != Some("assignment-atom") {
            return None;
        }
        let title = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
        let sections = sections(body(content));
        let section =
            |name: &str| sections.iter().find(|(h, _)| h.eq_ignore_ascii_case(name)).map(|(_, t)| t.trim().to_owned()).unwrap_or_default();
        let heading =
            body(content).lines().find_map(|l| l.strip_prefix("# ")).map(|h| h.trim().to_owned()).unwrap_or_else(|| title.clone());
        Some(Assignment {
            path: path.to_owned(),
            lesson: props.text("lesson").map(link_name).unwrap_or_default(),
            tests: props.list("tests").iter().map(|t| link_name(t)).filter(|t| !t.is_empty()).collect(),
            source: props.text("source").map(str::to_owned),
            provenance: props.text("provenance").map(str::to_owned),
            adapted: props.text("adapted").map(str::to_owned),
            workspace: props
                .text("workspace")
                .map(|w| w.trim_matches('/').to_owned())
                .filter(|w| crate::question::is_relative_file(w))
                .unwrap_or_else(|| format!("{WORKSPACES}/{title}")),
            minutes: props.number("minutes").map(|m| m.max(0.).round() as u32),
            help: if props.text("help") == Some("hints-only") { HelpMode::HintsOnly } else { HelpMode::Hints },
            capstone: props.bool("capstone").unwrap_or(false),
            status: props.text("status").and_then(Status::parse).unwrap_or(Status::Assigned),
            goal: section("goal"),
            spec: section("spec"),
            parts: parse_parts(&section("parts")),
            hand_in: section("hand in"),
            rubric: section("rubric").lines().filter_map(parse_criterion).collect(),
            attempts: parse_attempts(&section("attempts")),
            redo: parse_redo(&section("redo")),
            title,
            heading,
        })
    }

    /// Its workspace's vault path.
    pub fn workspace_path(&self, lesson_folder: &str) -> String {
        format!("{}/{}", lesson_folder.trim_end_matches('/'), self.workspace)
    }

    /// Its hidden material's vault path: `Research/Assignments/<name>`.
    pub fn hidden_path(&self, lesson_folder: &str) -> String {
        let name = self.workspace.rsplit('/').next().unwrap_or(&self.title);
        format!("{}/{HIDDEN}/{name}", lesson_folder.trim_end_matches('/'))
    }

    /// The attempt being worked on: the latest, if not handed in.
    pub fn open_attempt(&self) -> Option<&Attempt> {
        self.attempts.last().filter(|a| a.is_open() && a.started.is_some())
    }

    /// Handed in and waiting for its grades.
    pub fn waiting(&self) -> bool {
        matches!(self.status, Status::Submitted | Status::Grading)
    }

    /// Started (or revising) and not handed in.
    pub fn in_progress(&self) -> bool {
        matches!(self.status, Status::Started | Status::Revising) && self.open_attempt().is_some()
    }

    /// Its redo, when due by `today`.
    pub fn redo_due(&self, today: NaiveDate) -> Option<&Redo> {
        self.redo.as_ref().filter(|r| r.due <= today && self.status == Status::Graded)
    }

    pub fn part(&self, n: usize) -> Option<&Part> {
        self.parts.iter().find(|p| p.number == n)
    }

    /// The criteria an attempt is graded on (from 1): a redo of some parts,
    /// the criteria naming a skill of those parts (all, if none does).
    pub fn criteria_for(&self, attempt: &Attempt) -> Vec<usize> {
        let all: Vec<usize> = (1..=self.rubric.len()).collect();
        if attempt.parts.is_empty() {
            return all;
        }
        let skills: Vec<&String> = self.parts.iter().filter(|p| attempt.covers(p.number)).flat_map(|p| p.skills.iter()).collect();
        let some: Vec<usize> = all
            .iter()
            .copied()
            .filter(|&c| self.rubric[c - 1].skills.iter().any(|s| skills.iter().any(|k| props::same_name(k, s))))
            .collect();
        if some.is_empty() { all } else { some }
    }

    /// The assistance a criterion's evidence on `skill` had in `attempt`:
    /// the most help any part listing the skill had (unaided when no part
    /// lists it).
    pub fn assist_for(&self, attempt: &Attempt, skill: &str) -> Assist {
        if attempt.kind == AttemptKind::Revision {
            return Assist::PostExplanation;
        }
        let parts: Vec<usize> = self
            .parts
            .iter()
            .filter(|p| attempt.covers(p.number) && p.skills.iter().any(|s| props::same_name(s, skill)))
            .map(|p| p.number)
            .collect();
        if parts.is_empty() && attempt.help.is_empty() {
            return attempt.assist;
        }
        parts.into_iter().map(|n| attempt.part_assist(n)).max().unwrap_or(Assist::Unaided)
    }

    /// The score as of attempt `upto` (its index), or now: each criterion's
    /// latest grade (a redo's replaces the earlier one; a criterion never
    /// graded counts 0), points earned of the total. `None` before any
    /// graded attempt.
    pub fn score_as_of(&self, upto: usize) -> Option<f32> {
        let graded: Vec<&Attempt> = self.attempts.iter().take(upto + 1).filter(|a| a.graded.is_some()).collect();
        if graded.is_empty() {
            return None;
        }
        let total: f32 = self.rubric.iter().map(|c| c.points).sum();
        if total <= 0. {
            return graded.last().and_then(|a| a.score);
        }
        let earned: f32 = (1..=self.rubric.len())
            .map(|c| graded.iter().rev().find_map(|a| a.grade_of(c)).map_or(0., |g| g.grade) * self.rubric[c - 1].points)
            .sum();
        Some(earned / total)
    }

    /// Its score now ([`Assignment::score_as_of`] the latest attempt).
    pub fn score(&self) -> Option<f32> {
        self.score_as_of(self.attempts.len().saturating_sub(1))
    }

    /// Passed: a score of `threshold` or more as of an unaided attempt or a
    /// redo (a revision proves nothing about doing it alone).
    pub fn passed(&self, threshold: f32) -> bool {
        self.attempts.iter().enumerate().any(|(i, a)| {
            a.graded.is_some()
                && a.kind != AttemptKind::Revision
                && (a.kind == AttemptKind::Redo || unaided(a))
                && self.score_as_of(i).is_some_and(|s| s >= threshold - 1e-4)
        })
    }

    /// The parts still to finish in the open attempt (or the next one):
    /// those it covers without a passing check.
    pub fn parts_left(&self) -> Vec<usize> {
        let attempt = self.open_attempt();
        self.parts
            .iter()
            .filter(|p| attempt.is_none_or(|a| a.covers(p.number) && !a.check(p.number).is_some_and(|c| c.passed)))
            .map(|p| p.number)
            .filter(|&n| self.redo.as_ref().is_none_or(|r| attempt.is_some() || r.parts.is_empty() || r.parts.contains(&n)))
            .collect()
    }

    /// Minutes for a part: its own, else the assignment's spread over its
    /// parts, else [`DEFAULT_PART_MINUTES`].
    pub fn part_minutes(&self, n: usize) -> u32 {
        self.part(n)
            .and_then(|p| p.minutes)
            .or_else(|| self.minutes.map(|m| m / self.parts.len().max(1) as u32))
            .unwrap_or(DEFAULT_PART_MINUTES)
    }

    /// The day's minutes for it: the next part's.
    pub fn next_minutes(&self) -> u32 {
        match self.parts_left().first() {
            Some(&n) => self.part_minutes(n),
            None => self.minutes.unwrap_or(DEFAULT_PART_MINUTES),
        }
    }
}

/// No part of `attempt` had help.
fn unaided(attempt: &Attempt) -> bool {
    attempt.kind != AttemptKind::Revision && attempt.assist == Assist::Unaided && attempt.help.is_empty()
}

// ---- reading ----

/// A body's `##` sections (outside code blocks): heading and text.
fn sections(body: &str) -> Vec<(String, String)> {
    split(body, "## ")
}

/// Text split at headings with `marker` (`## `, `### `, `#### `) outside
/// code blocks: each heading's title and the text under it.
fn split(text: &str, marker: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut fence = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        if !fence && let Some(title) = line.strip_prefix(marker) {
            out.push((title.trim().to_owned(), String::new()));
        } else if let Some((_, text)) = out.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    out
}

/// A `- key: value` line.
fn field(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("- ")?;
    let (key, value) = rest.split_once(':')?;
    let key = key.trim().to_lowercase();
    (!key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '_' || c == '-'))
        .then(|| (key, value.trim().to_owned()))
}

/// `Part 1 · The engine (60 min)` → 1, `The engine`, 60.
fn part_heading(heading: &str) -> Option<(usize, String, Option<u32>)> {
    let rest = heading.trim().strip_prefix("Part ").or_else(|| heading.trim().strip_prefix("part "))?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let number: usize = digits.parse().ok()?;
    let mut title = rest[digits.len()..].trim().trim_start_matches(['·', ':', '-', '.']).trim().to_owned();
    let mut minutes = None;
    if title.ends_with(')')
        && let Some(open) = title.rfind('(')
    {
        let inside = &title[open + 1..title.len() - 1];
        if let Some(m) = crate::question::parse_time(inside) {
            minutes = Some(m.div_ceil(60));
            title = title[..open].trim().to_owned();
        }
    }
    Some((number, title, minutes))
}

fn parse_parts(text: &str) -> Vec<Part> {
    split(text, "### ")
        .into_iter()
        .filter_map(|(heading, body)| {
            let (number, title, minutes) = part_heading(&heading)?;
            let mut part = Part { number, title, minutes, check: None, stop_when: String::new(), skills: Vec::new(), text: String::new() };
            let mut rest = Vec::new();
            for line in body.lines() {
                match field(line) {
                    Some((key, value)) if key == "check" => part.check = Some(value.trim_matches('`').to_owned()).filter(|c| !c.is_empty()),
                    Some((key, value)) if key == "stop when" => part.stop_when = value,
                    Some((key, value)) if key == "skills" => part.skills = links(&value),
                    _ => rest.push(line),
                }
            }
            part.text = rest.join("\n").trim().to_owned();
            Some(part)
        })
        .collect()
}

/// `- text (3) · skills: [[A]] · uses: [[B]]`.
fn parse_criterion(line: &str) -> Option<Criterion> {
    if !line.trim_start().starts_with("- ") {
        return None;
    }
    let parts = crate::evidence::parts(line);
    let (first, rest) = parts.split_first()?;
    let mut criterion = Criterion { text: first.clone(), points: 1., skills: Vec::new(), uses: Vec::new() };
    if first.ends_with(')')
        && let Some(open) = first.rfind('(')
        && let Ok(points) = first[open + 1..first.len() - 1].trim().parse::<f32>()
    {
        criterion.points = points.max(0.);
        criterion.text = first[..open].trim().to_owned();
    }
    for part in rest {
        if let Some(skills) = part.strip_prefix("skills:") {
            criterion.skills = links(skills);
        } else if let Some(uses) = part.strip_prefix("uses:") {
            criterion.uses = links(uses);
        } else {
            criterion.text = format!("{} · {part}", criterion.text);
        }
    }
    Some(criterion)
}

fn time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text.trim().trim_matches('"')).ok().map(|t| t.with_timezone(&Utc))
}

/// A local time as help lines write it (`2026-11-04 18:20`, or a day).
fn local_time(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    let local = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M")
        .ok()
        .or_else(|| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(12, 0, 0)))?;
    chrono::Local.from_local_datetime(&local).earliest().map(|t| t.with_timezone(&Utc))
}

fn numbers(text: &str) -> Vec<usize> {
    text.split([',', ' ']).filter_map(|n| n.trim().parse().ok()).collect()
}

/// `part 1 pass · part 2 fail · exit 1`.
fn parse_checks(text: &str) -> Vec<(usize, CheckRun)> {
    let mut out: Vec<(usize, CheckRun)> = Vec::new();
    for item in text.split('·').map(str::trim) {
        let words: Vec<&str> = item.split_whitespace().collect();
        if words.len() >= 3
            && words[0].eq_ignore_ascii_case("part")
            && let Ok(n) = words[1].parse::<usize>()
        {
            out.push((n, CheckRun { passed: words[2] == "pass", status: words[3..].join(" "), output: String::new() }));
        } else if let Some((_, run)) = out.last_mut() {
            run.status = if run.status.is_empty() { item.to_owned() } else { format!("{} · {item}", run.status) };
        }
    }
    out
}

/// `- 2: 0 · tutor · misconception · gap: [[X]] · "note"`.
fn parse_grade(line: &str) -> Option<CriterionGrade> {
    let rest = line.trim().strip_prefix("- ")?;
    let (number, rest) = rest.split_once(':')?;
    let criterion: usize = number.trim().parse().ok()?;
    let parts = crate::evidence::parts(rest);
    let grade: f32 = parts.first()?.trim().parse().ok()?;
    let mut out =
        CriterionGrade { criterion, grade: grade.clamp(0., 1.), grader: Grader::Tutor, state: None, gap: None, note: String::new() };
    for part in &parts[1..] {
        if let Some(gap) = part.strip_prefix("gap:") {
            out.gap = links(gap).into_iter().next();
        } else if let Some(grader) = Grader::parse(part) {
            out.grader = grader;
        } else if let Some(state) = State::parse(part) {
            out.state = Some(state);
        } else if part.starts_with('"') {
            out.note = unquote(part);
        }
    }
    Some(out)
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    let inner = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(text);
    inner.replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\")
}

/// `- 2026-11-04 18:20 · part 3 · hint 2 (smaller subproblem): "text"`.
fn parse_help(line: &str) -> Option<Help> {
    let parts = crate::evidence::parts(line);
    if parts.len() < 3 {
        return None;
    }
    let part = parts[1].trim().strip_prefix("part ").and_then(|n| n.trim().parse().ok());
    let rest = parts[2..].join(" · ");
    let (label, text) = match rest.find(':') {
        Some(at) if !rest[..at].contains('"') => (rest[..at].trim().to_owned(), unquote(rest[at + 1..].trim())),
        _ => (rest.clone(), String::new()),
    };
    let kind = HelpKind::parse(&label)?;
    Some(Help { when: local_time(&parts[0]), skill: None, part, kind, label, text, link: None })
}

/// `Part 3: text` paragraphs.
fn parse_stuck(text: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        let started = line.strip_prefix("Part ").and_then(|rest| {
            let (n, text) = rest.split_once(':')?;
            Some((n.trim().parse::<usize>().ok()?, text.trim().to_owned()))
        });
        match (started, out.last_mut()) {
            (Some(entry), _) => out.push(entry),
            (None, Some((_, text))) => {
                text.push('\n');
                text.push_str(line);
            }
            (None, None) => {}
        }
    }
    out.into_iter().map(|(n, t)| (n, t.trim().to_owned())).collect()
}

fn parse_attempts(text: &str) -> Vec<Attempt> {
    split(text, "### ")
        .into_iter()
        .filter_map(|(heading, body)| {
            let rest = heading.strip_prefix("Attempt ")?;
            let mut words = rest.split('·').map(str::trim);
            let number: usize = words.next()?.parse().ok()?;
            let kind = match words.next() {
                Some(k) if k.eq_ignore_ascii_case("revision") => AttemptKind::Revision,
                Some(k) if k.eq_ignore_ascii_case("redo") => AttemptKind::Redo,
                _ => AttemptKind::First,
            };
            let lead: String = body.lines().take_while(|l| !l.starts_with("#### ")).collect::<Vec<_>>().join("\n");
            let subs = split(&body, "#### ");
            let sub =
                |name: &str| subs.iter().find(|(h, _)| h.eq_ignore_ascii_case(name)).map(|(_, t)| t.trim().to_owned()).unwrap_or_default();
            let mut attempt = Attempt { number, kind, ..Default::default() };
            for (key, value) in lead.lines().filter_map(field) {
                match key.as_str() {
                    "started" => attempt.started = time(&value),
                    "submitted" => attempt.submitted = time(&value),
                    "graded" => attempt.graded = time(&value),
                    "minutes" => attempt.minutes = value.parse::<f64>().ok().map(|m| m.max(0.).round() as u32),
                    "assist" => attempt.assist = Assist::parse(value.split('#').next().unwrap_or("")).unwrap_or_default(),
                    "parts" => attempt.parts = numbers(&value),
                    "check" => attempt.checks = parse_checks(&value),
                    "score" => attempt.score = value.parse::<f32>().ok().map(|s| s.clamp(0., 1.)),
                    _ => {}
                }
            }
            attempt.grades = sub("grades").lines().filter_map(parse_grade).collect();
            attempt.feedback = sub("feedback");
            attempt.stuck = parse_stuck(&sub("stuck points"));
            attempt.help = sub("help").lines().filter(|l| l.trim_start().starts_with("- ")).filter_map(parse_help).collect();
            attempt.self_critique = sub("self-critique");
            for (heading, output) in split(&sub("check output"), "##### ") {
                if let Some((n, _, _)) = part_heading(&heading)
                    && let Some((_, run)) = attempt.checks.iter_mut().find(|(p, _)| *p == n)
                {
                    run.output = crate::question::code_of(output.trim()).trim_end().to_owned();
                }
            }
            // The most help any part had, whatever the line says.
            attempt.assist = attempt.assist.max(attempt.help.iter().map(|h| h.kind.assist()).max().unwrap_or_default());
            if attempt.kind == AttemptKind::Revision {
                attempt.assist = Assist::PostExplanation;
            }
            Some(attempt)
        })
        .collect()
}

fn parse_redo(text: &str) -> Option<Redo> {
    let mut due = None;
    let mut parts = Vec::new();
    for (key, value) in text.lines().filter_map(field) {
        match key.as_str() {
            "due" => due = NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok(),
            "parts" => parts = numbers(&value),
            _ => {}
        }
    }
    due.map(|due| Redo { due, parts })
}

// ---- writing ----

fn stamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn numbers_text(numbers: &[usize]) -> String {
    numbers.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")
}

fn links_text(names: &[String]) -> String {
    names.iter().map(|n| link(n)).collect::<Vec<_>>().join(", ")
}

fn grade_text(grade: f32) -> String {
    format!("{}", (grade.clamp(0., 1.) * 1000.).round() / 1000.)
}

fn check_text(checks: &[(usize, CheckRun)]) -> String {
    checks
        .iter()
        .map(|(n, run)| {
            let mut out = format!("part {n} {}", if run.passed { "pass" } else { "fail" });
            if !run.passed && !run.status.is_empty() {
                out.push_str(&format!(" · {}", run.status));
            }
            out
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A help entry's line in an attempt.
fn help_text(help: &Help) -> String {
    let when = help.when.map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
    let part = help.part.map(|p| format!(" · part {p}")).unwrap_or_default();
    format!("- {when}{part} · {}: {}", help.label.trim(), json_string(help.text.trim()))
}

/// An attempt as its `### Attempt N` section.
fn attempt_text(a: &Attempt) -> String {
    let kind = match a.kind {
        AttemptKind::First => String::new(),
        AttemptKind::Revision => " · revision".into(),
        AttemptKind::Redo => " · redo".into(),
    };
    let mut out = format!("### Attempt {}{kind}\n\n", a.number);
    let mut line = |key: &str, value: String| out.push_str(&format!("- {key}: {value}\n"));
    if let Some(t) = a.started {
        line("started", stamp(t));
    }
    if let Some(t) = a.submitted {
        line("submitted", stamp(t));
    }
    if let Some(t) = a.graded {
        line("graded", stamp(t));
    }
    if let Some(m) = a.minutes {
        line("minutes", m.to_string());
    }
    line("assist", a.assist.id().into());
    if !a.parts.is_empty() {
        line("parts", numbers_text(&a.parts));
    }
    if !a.checks.is_empty() {
        line("check", check_text(&a.checks));
    }
    if let Some(score) = a.score {
        line("score", grade_text(score));
    }
    let mut sub = |title: &str, text: String| {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n#### {title}\n\n{}\n", text.trim_end()));
        }
    };
    let mut grades = a.grades.clone();
    grades.sort_by_key(|g| g.criterion);
    sub(
        "Grades",
        grades
            .iter()
            .map(|g| {
                let mut out = format!("- {}: {} · {}", g.criterion, grade_text(g.grade), g.grader.id());
                if let Some(state) = g.state {
                    out.push_str(&format!(" · {}", state.id()));
                }
                if let Some(gap) = &g.gap {
                    out.push_str(&format!(" · gap: {}", link(gap)));
                }
                if !g.note.trim().is_empty() {
                    out.push_str(&format!(" · {}", json_string(g.note.trim())));
                }
                out
            })
            .collect::<Vec<_>>()
            .join("\n"),
    );
    sub("Feedback", contained(&a.feedback));
    sub("Stuck points", a.stuck.iter().map(|(n, t)| format!("Part {n}: {}", contained(t))).collect::<Vec<_>>().join("\n\n"));
    sub("Help", a.help.iter().map(help_text).collect::<Vec<_>>().join("\n"));
    sub("Self-critique", contained(&a.self_critique));
    sub(
        "Check output",
        a.checks
            .iter()
            .filter(|(_, r)| !r.output.trim().is_empty())
            .map(|(n, r)| format!("##### Part {n}\n\n{}", fenced(&r.output, "")))
            .collect::<Vec<_>>()
            .join("\n\n"),
    );
    out
}

fn redo_text(redo: &Redo) -> String {
    let mut out = format!("- due: {}\n", redo.due.format("%Y-%m-%d"));
    if !redo.parts.is_empty() {
        out.push_str(&format!("- parts: {}\n", numbers_text(&redo.parts)));
    }
    out
}

/// `content` with its `## <name>` section's text replaced by `text`
/// (removed when `None`); a section that isn't there is added after
/// `## Attempts`, or at the end.
fn with_section(content: &str, name: &str, text: Option<&str>) -> String {
    let start_body = content.len() - body(content).len();
    let mut offset = 0;
    let mut fence = false;
    let mut found: Option<(usize, usize)> = None;
    let mut open: Option<usize> = None;
    for line in content.split_inclusive('\n') {
        let at = offset;
        offset += line.len();
        if at < start_body {
            continue;
        }
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        if fence || !line.starts_with("## ") {
            continue;
        }
        if let Some(s) = open.take() {
            found = Some((s, at));
        }
        if found.is_none() && line[3..].trim().eq_ignore_ascii_case(name) {
            open = Some(at);
        }
    }
    if let Some(s) = open {
        found = Some((s, content.len()));
    }
    let block = text.map(|t| format!("## {name}\n\n{}\n", t.trim_end()));
    match (found, block) {
        (Some((s, e)), Some(block)) => {
            let tail = &content[e..];
            format!("{}{block}{}{tail}", &content[..s], if tail.is_empty() { "" } else { "\n" })
        }
        (Some((s, e)), None) => format!(
            "{}{}",
            content[..s].trim_end_matches('\n'),
            if e < content.len() { format!("\n\n{}", &content[e..]) } else { "\n".into() }
        ),
        (None, Some(block)) => format!("{}\n\n{block}", content.trim_end_matches('\n')),
        (None, None) => content.to_owned(),
    }
}

/// `content` with its attempts, redo and status written from `a`.
fn written(content: &str, a: &Assignment) -> Result<String, String> {
    let attempts = a.attempts.iter().map(attempt_text).collect::<Vec<_>>().join("\n");
    let mut text = with_section(content, "Attempts", Some(&attempts));
    text = with_section(&text, "Redo", a.redo.as_ref().map(redo_text).as_deref());
    props::set(&text, &[("status", PropertyValue::Text(a.status.id().into()))])
}

/// A new assignment's note from `a` (its path, title and attempts aside).
pub fn new_note(a: &Assignment) -> String {
    let mut out = format!(
        "---\ntype: assignment-atom\nlesson: {}\ntests: [{}]\n",
        json_string(&link(&a.lesson)),
        a.tests.iter().map(|t| json_string(&link(t))).collect::<Vec<_>>().join(", ")
    );
    for (key, value) in [("source", &a.source), ("provenance", &a.provenance), ("adapted", &a.adapted)] {
        if let Some(value) = value {
            out.push_str(&format!("{key}: {}\n", json_string(value)));
        }
    }
    out.push_str(&format!("workspace: {}\n", json_string(&a.workspace)));
    if let Some(m) = a.minutes {
        out.push_str(&format!("minutes: {m}\n"));
    }
    out.push_str(&format!("help: {}\ncapstone: {}\nstatus: {}\n---\n# {}\n\n", a.help.id(), a.capstone, a.status.id(), a.heading.trim()));
    let mut section = |name: &str, text: &str| {
        if !text.trim().is_empty() {
            out.push_str(&format!("## {name}\n\n{}\n\n", text.trim()));
        }
    };
    section("Goal", &a.goal);
    section("Spec", &a.spec);
    let parts = a
        .parts
        .iter()
        .map(|p| {
            let minutes = p.minutes.map(|m| format!(" ({m} min)")).unwrap_or_default();
            let mut out = format!("### Part {} · {}{minutes}\n\n", p.number, p.title.trim());
            if let Some(check) = &p.check {
                out.push_str(&format!("- check: {check}\n"));
            }
            if !p.stop_when.trim().is_empty() {
                out.push_str(&format!("- stop when: {}\n", p.stop_when.trim()));
            }
            if !p.skills.is_empty() {
                out.push_str(&format!("- skills: {}\n", links_text(&p.skills)));
            }
            if !p.text.trim().is_empty() {
                out.push_str(&format!("\n{}\n", p.text.trim()));
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n");
    section("Parts", &parts);
    section("Hand in", &a.hand_in);
    let rubric = a
        .rubric
        .iter()
        .map(|c| {
            let mut out = format!("- {} ({})", c.text.trim(), (c.points * 100.).round() / 100.);
            if !c.skills.is_empty() {
                out.push_str(&format!(" · skills: {}", links_text(&c.skills)));
            }
            if !c.uses.is_empty() {
                out.push_str(&format!(" · uses: {}", links_text(&c.uses)));
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n");
    section("Rubric", &rubric);
    let mut out = out.trim_end().to_owned();
    out.push('\n');
    if !a.attempts.is_empty() || a.redo.is_some() {
        out = written(&out, a).unwrap_or(out);
    }
    out
}

/// Why `a`'s format can't be used, if it can't: parts with checks and
/// stopping points, a rubric whose criteria name skills.
pub fn problems(a: &Assignment) -> Vec<String> {
    let mut out = Vec::new();
    if a.parts.is_empty() {
        out.push("It has no parts (`### Part 1 · Title (60 min)` under `## Parts`).".to_owned());
    }
    for p in &a.parts {
        if p.stop_when.trim().is_empty() {
            out.push(format!("Part {} has no `stop when:`.", p.number));
        }
        if p.skills.is_empty() {
            out.push(format!("Part {} names no `skills:`.", p.number));
        }
    }
    if a.rubric.is_empty() {
        out.push("It has no rubric (`- criterion (points) · skills: [[Skill]]` under `## Rubric`).".to_owned());
    }
    for (i, c) in a.rubric.iter().enumerate() {
        if c.skills.is_empty() {
            out.push(format!("Rubric criterion {} names no skills (`· skills: [[Skill]]`).", i + 1));
        }
    }
    out
}

// ---- operations: pure, the note's text in and out ----

fn parsed(content: &str) -> Result<Assignment, String> {
    Assignment::parse("assignment.md", content).ok_or_else(|| "It isn't an assignment atom.".to_owned())
}

/// Starts the first attempt: `started`, status started. Refuses one already
/// started (continue it), handed in, or done (a redo or revision is its own).
pub fn start(content: &str, at: DateTime<Utc>) -> Result<String, String> {
    let mut a = parsed(content)?;
    if a.open_attempt().is_some() {
        return Err(format!("{} is already started.", a.heading));
    }
    if a.status != Status::Assigned || !a.attempts.is_empty() {
        return Err(format!("{} was already attempted: start a redo or a revision.", a.heading));
    }
    a.attempts.push(Attempt { number: 1, started: Some(at), ..Default::default() });
    a.status = Status::Started;
    written(content, &a)
}

/// Starts a revision after feedback (Drawabox's): a new attempt marked as
/// a revision, counted post-explanation; status revising.
pub fn revise(content: &str, at: DateTime<Utc>) -> Result<String, String> {
    let mut a = parsed(content)?;
    if !matches!(a.status, Status::Graded | Status::Done) {
        return Err(format!("{} can be revised once it is graded.", a.heading));
    }
    let number = a.attempts.len() + 1;
    a.attempts.push(Attempt {
        number,
        kind: AttemptKind::Revision,
        started: Some(at),
        assist: Assist::PostExplanation,
        ..Default::default()
    });
    a.status = Status::Revising;
    written(content, &a)
}

/// Starts its redo: a new attempt, cold, on the redo's parts; the
/// scheduled redo is taken off. Refuses when none is scheduled.
pub fn redo(content: &str, at: DateTime<Utc>) -> Result<String, String> {
    let mut a = parsed(content)?;
    let Some(redo) = a.redo.take() else { return Err(format!("{} has no redo scheduled.", a.heading)) };
    if a.open_attempt().is_some() {
        return Err(format!("{} has an attempt in progress.", a.heading));
    }
    let number = a.attempts.len() + 1;
    a.attempts.push(Attempt { number, kind: AttemptKind::Redo, started: Some(at), parts: redo.parts, ..Default::default() });
    a.status = Status::Started;
    written(content, &a)
}

fn open(a: &mut Assignment) -> Result<&mut Attempt, String> {
    let heading = a.heading.clone();
    a.attempts.last_mut().filter(|t| t.is_open() && t.started.is_some()).ok_or_else(|| format!("{heading} has no attempt in progress."))
}

fn check_part(a: &Assignment, part: usize) -> Result<(), String> {
    if a.part(part).is_none() {
        return Err(format!(
            "{} has no part {part} (its parts: {}).",
            a.heading,
            numbers_text(&a.parts.iter().map(|p| p.number).collect::<Vec<_>>())
        ));
    }
    Ok(())
}

/// Adds a stuck point on `part` to the attempt in progress.
pub fn record_stuck(content: &str, part: usize, text: &str) -> Result<String, String> {
    let mut a = parsed(content)?;
    check_part(&a, part)?;
    if text.trim().is_empty() {
        return Err("A stuck point needs its text.".into());
    }
    open(&mut a)?.stuck.push((part, text.trim().to_owned()));
    written(content, &a)
}

/// Records help given on `part` in the attempt in progress: `label` names
/// its kind (analogy, subproblem, hint, partial model, worked example,
/// explanation). Hint-like help leaves the part hinted; a worked example
/// or an explanation of its solution makes it post-explanation. With
/// `help: hints-only` a worked solution is refused.
pub fn record_help(content: &str, at: DateTime<Utc>, part: usize, label: &str, text: &str) -> Result<String, String> {
    let mut a = parsed(content)?;
    check_part(&a, part)?;
    let kind = HelpKind::parse(label)
        .ok_or_else(|| format!("`{label}` isn't a kind of help: name one of {}.", HelpKind::ALL.map(|k| k.id()).join(", ")))?;
    if a.help == HelpMode::HintsOnly && kind.assist() == Assist::PostExplanation {
        return Err(format!("{} is `help: hints-only`: never a worked solution or an explanation of it.", a.heading));
    }
    let attempt = open(&mut a)?;
    attempt.help.push(Help {
        when: Some(at),
        skill: None,
        part: Some(part),
        kind,
        label: label.trim().to_owned(),
        text: text.trim().to_owned(),
        link: None,
    });
    attempt.assist = attempt.assist.max(kind.assist());
    written(content, &a)
}

/// Records a part's check run in the attempt in progress (Run check).
pub fn record_check(content: &str, part: usize, run: &CheckRun) -> Result<String, String> {
    let mut a = parsed(content)?;
    check_part(&a, part)?;
    let attempt = open(&mut a)?;
    attempt.checks.retain(|(p, _)| *p != part);
    attempt.checks.push((part, run.clone()));
    attempt.checks.sort_by_key(|(p, _)| *p);
    written(content, &a)
}

/// The learner's self-critique of subjective work (two specific gaps
/// against the exemplar), on the latest attempt.
pub fn self_critique(content: &str, text: &str) -> Result<String, String> {
    let mut a = parsed(content)?;
    let heading = a.heading.clone();
    let attempt = a.attempts.last_mut().ok_or_else(|| format!("{heading} hasn't been attempted."))?;
    attempt.self_critique = text.trim().to_owned();
    written(content, &a)
}

/// Hands in the attempt in progress: each part's check (`checks`, from
/// [`run_checks`]), the minutes spent if known; status submitted.
pub fn hand_in(content: &str, at: DateTime<Utc>, checks: &[(usize, CheckRun)], minutes: Option<u32>) -> Result<String, String> {
    let mut a = parsed(content)?;
    let attempt = open(&mut a)?;
    attempt.submitted = Some(at);
    if minutes.is_some() {
        attempt.minutes = minutes;
    }
    for (part, run) in checks {
        attempt.checks.retain(|(p, _)| p != part);
        attempt.checks.push((*part, run.clone()));
    }
    attempt.checks.sort_by_key(|(p, _)| *p);
    a.status = Status::Submitted;
    written(content, &a)
}

// ---- the workspace ----

/// Names a snapshot leaves out: hidden ones (`.attempts` itself, `.git`,
/// `.venv`) and caches.
fn skipped(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "__pycache__" | "node_modules")
}

fn copy_dir(from: &Path, to: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let name = entry.file_name();
        if skipped(&name.to_string_lossy()) {
            continue;
        }
        let (source, target) = (entry.path(), to.join(&name));
        if source.is_dir() {
            copy_dir(&source, &target, out)?;
        } else {
            std::fs::copy(&source, &target)?;
            out.push(target);
        }
    }
    Ok(())
}

/// Makes the workspace from the starter files (`Research/Assignments/<name>/starter/`)
/// the first time: never when the workspace folder exists. Returns whether
/// it was made.
pub fn ensure_workspace(vault: &Path, lesson_folder: &str, a: &Assignment) -> std::io::Result<bool> {
    let workspace = vault.join(a.workspace_path(lesson_folder));
    if workspace.exists() {
        return Ok(false);
    }
    let starter = vault.join(a.hidden_path(lesson_folder)).join(STARTER);
    if starter.is_dir() {
        copy_dir(&starter, &workspace, &mut Vec::new())?;
    } else {
        std::fs::create_dir_all(&workspace)?;
    }
    Ok(true)
}

/// Copies the workspace's files into `.attempts/<n>/` inside it (hidden
/// folders and caches left out). Returns the snapshot's vault path.
pub fn snapshot(vault: &Path, lesson_folder: &str, a: &Assignment, n: usize) -> std::io::Result<String> {
    let workspace = a.workspace_path(lesson_folder);
    let path = format!("{workspace}/{ATTEMPTS}/{n}");
    let target = vault.join(&path);
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    copy_dir(&vault.join(&workspace), &target, &mut Vec::new())?;
    Ok(path)
}

/// A fresh copy of the starter files for a redo: the workspace's files move
/// to `.attempts/<n> before redo/` (nothing is lost), then the starter is
/// copied in.
pub fn fresh_workspace(vault: &Path, lesson_folder: &str, a: &Assignment, n: usize) -> std::io::Result<()> {
    let workspace = vault.join(a.workspace_path(lesson_folder));
    let kept = workspace.join(ATTEMPTS).join(format!("{n} before redo"));
    std::fs::create_dir_all(&kept)?;
    if let Ok(entries) = std::fs::read_dir(&workspace) {
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with('.') {
                std::fs::rename(entry.path(), kept.join(entry.file_name()))?;
            }
        }
    }
    let starter = vault.join(a.hidden_path(lesson_folder)).join(STARTER);
    if starter.is_dir() {
        copy_dir(&starter, &workspace, &mut Vec::new())?;
    }
    Ok(())
}

/// Runs the checks of `parts` (every part with a check, when empty) in
/// the workspace, each with `code::CHECK_TIMEOUT`. Call off the UI thread.
pub fn run_checks(vault: &Path, lesson_folder: &str, a: &Assignment, parts: &[usize]) -> Vec<(usize, CheckRun)> {
    let dir = vault.join(a.workspace_path(lesson_folder));
    a.parts
        .iter()
        .filter(|p| parts.is_empty() || parts.contains(&p.number))
        .filter_map(|p| p.check.as_ref().map(|c| (p.number, crate::code::run_check(c, &dir, crate::code::CHECK_TIMEOUT))))
        .collect()
}

// ---- grading ----

/// One criterion's grade as the grader gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct CriterionInput {
    /// From 1.
    pub criterion: usize,
    pub grade: f32,
    pub state: Option<State>,
    /// The prerequisite a `gap` names.
    pub gap: Option<String>,
    pub note: String,
}

/// What grading did.
#[derive(Clone, Debug)]
pub struct Graded {
    /// Notes to write, in order: the skills' atoms, the review log, the assignment.
    pub files: Vec<(String, String)>,
    /// Every criterion graded and the attempt recorded.
    pub complete: bool,
    /// The attempt's score, once complete.
    pub score: Option<f32>,
    /// Each skill's result and when it is next due, once complete.
    pub grades: Vec<(Grade, String)>,
    /// The redo scheduled, if any.
    pub redo: Option<Redo>,
    /// Criteria still to grade.
    pub waiting: Vec<usize>,
    /// The lesson after.
    pub data: LessonData,
}

/// Grades assignment `ai`'s handed-in attempt (its note `text`): each
/// criterion's grade, state and note by `grader`, and the overall
/// `feedback` (kept when empty). Once every criterion has a grade, the
/// attempt is recorded once: score, evidence, one FSRS review per skill
/// and a log line, a redo when due; status graded, or done with no redo.
#[allow(clippy::too_many_arguments)]
pub fn grade(
    data: &LessonData,
    ai: usize,
    text: &str,
    grades: &[CriterionInput],
    grader: Grader,
    feedback: &str,
    scheduler: &Scheduler,
    at: DateTime<Utc>,
    local: NaiveDateTime,
    read: impl Fn(&str) -> Result<String, String>,
) -> Result<Graded, String> {
    let mut a =
        Assignment::parse(&data.assignments.get(ai).ok_or("No such assignment.")?.path, text).ok_or("It isn't an assignment atom.")?;
    if !a.waiting() {
        return Err(match a.status {
            Status::Graded | Status::Done => format!("{} was already graded.", a.heading),
            _ => format!("{} hasn't been handed in.", a.heading),
        });
    }
    let index = a.attempts.iter().rposition(|t| t.submitted.is_some()).ok_or_else(|| format!("{} has no attempt handed in.", a.heading))?;
    if a.attempts[index].graded.is_some() {
        return Err(format!("{}'s attempt {} was already graded.", a.heading, a.attempts[index].number));
    }
    let criteria = a.criteria_for(&a.attempts[index]);
    for g in grades {
        if !criteria.contains(&g.criterion) {
            return Err(format!(
                "{} has no criterion {} to grade in this attempt (criteria: {}).",
                a.heading,
                g.criterion,
                numbers_text(&criteria)
            ));
        }
        if !g.grade.is_finite() || !(0. ..=1.).contains(&g.grade) {
            return Err(format!("Criterion {}: a grade is from 0 to 1.", g.criterion));
        }
    }
    let attempt = &mut a.attempts[index];
    for g in grades {
        attempt.grades.retain(|old| old.criterion != g.criterion);
        attempt.grades.push(CriterionGrade {
            criterion: g.criterion,
            grade: g.grade,
            grader,
            state: g.state,
            gap: g.gap.as_deref().map(link_name).filter(|n| !n.is_empty()),
            note: g.note.trim().to_owned(),
        });
    }
    if !feedback.trim().is_empty() {
        attempt.feedback = feedback.trim().to_owned();
    }
    let waiting: Vec<usize> = criteria.iter().copied().filter(|&c| attempt.grade_of(c).is_none()).collect();
    let mut data = data.clone();
    if !waiting.is_empty() {
        a.status = Status::Grading;
        let note = written(text, &a)?;
        data.assignments[ai] = a.clone();
        return Ok(Graded {
            files: vec![(a.path.clone(), note)],
            complete: false,
            score: None,
            grades: Vec::new(),
            redo: None,
            waiting,
            data,
        });
    }
    // Every criterion graded: recorded once.
    let total: f32 = criteria.iter().map(|&c| a.rubric[c - 1].points).sum();
    let earned: f32 = criteria.iter().map(|&c| attempt.grade_of(c).map_or(0., |g| g.grade) * a.rubric[c - 1].points).sum();
    attempt.score = Some(if total > 0. { earned / total } else { 0. });
    attempt.graded = Some(at);
    let attempt = a.attempts[index].clone();
    // The redo: unless unaided with every check passed.
    let parts: Vec<&Part> = a.parts.iter().filter(|p| attempt.covers(p.number)).collect();
    let failed = |p: &Part| p.check.is_some() && !attempt.check(p.number).is_some_and(|c| c.passed);
    let helped = |p: &Part| attempt.part_assist(p.number) != Assist::Unaided;
    let clean =
        attempt.kind != AttemptKind::Revision && attempt.assist == Assist::Unaided && parts.iter().all(|p| !failed(p) && !helped(p));
    if attempt.kind == AttemptKind::Revision && a.redo.is_some() {
        // A revision keeps the redo already due.
    } else if clean {
        a.redo = None;
    } else {
        let mut redo_parts: Vec<usize> = parts.iter().filter(|p| failed(p) || helped(p)).map(|p| p.number).collect();
        if redo_parts.is_empty() {
            redo_parts = parts.iter().map(|p| p.number).collect();
        }
        a.redo = Some(Redo { due: local.date() + chrono::Duration::days(REDO_AFTER_DAYS), parts: redo_parts });
    }
    a.status = if a.redo.is_some() { Status::Graded } else { Status::Done };
    data.assignments[ai] = a.clone();
    data.refresh_measures();
    // One FSRS review per skill, rated from its criteria's evidence-weighted
    // grade (lucky and post-explanation left out), then credit below.
    let occasion = format!("{} attempt {}", link(&a.title), attempt.number);
    let mut files = Vec::new();
    let mut shown = Vec::new();
    let mut credited = Vec::new();
    for skill in skills_of(&a, &criteria) {
        let mine: Vec<(f32, f32)> = criteria
            .iter()
            .filter(|&&c| a.rubric[c - 1].skills.iter().any(|s| props::same_name(s, &skill)))
            .filter_map(|&c| {
                attempt.grade_of(c).map(|g| (g.grade, (a.assist_for(&attempt, &skill).weight() * g.state.map_or(1., State::weight)) as f32))
            })
            .collect();
        let weight: f32 = mine.iter().map(|(_, w)| w).sum();
        let Some(si) = data.atom_named(&skill).filter(|&i| data.atoms[i].kind == crate::atom::Kind::Skill) else { continue };
        if weight <= 0. {
            continue;
        }
        let score = mine.iter().map(|(g, w)| g * w).sum::<f32>() / weight;
        let correct: f32 = mine.iter().map(|(g, _)| g).sum();
        let rating = crate::test_atom::rating(score, 3.);
        let grade = Grade { skill: data.atoms[si].title.clone(), correct, answered: mine.len(), score, rating };
        files.push(crate::grading::review(&mut data, si, &occasion, &grade, scheduler, at, local, &read)?);
        let next = data.atoms[si].memory.due.map(|due| short_interval(due - at)).unwrap_or_default();
        if rating >= Rating::Good {
            let uses: Vec<String> = criteria
                .iter()
                .map(|&c| &a.rubric[c - 1])
                .filter(|c| c.skills.iter().any(|s| props::same_name(s, &skill)))
                .flat_map(|c| c.uses.iter().cloned())
                .collect();
            credited.push((si, rating, uses));
        }
        shown.push((grade, next));
    }
    let direct: Vec<usize> = shown.iter().filter_map(|(g, _)| data.atom_named(&g.skill)).collect();
    files.extend(crate::grading::credit(&mut data, &credited, &direct, &occasion, scheduler, at, local, &read)?);
    if !shown.is_empty()
        && let Some(log_text) = &data.log
    {
        files.push((data.log_path(), log_text.clone()));
    }
    files.push((a.path.clone(), written(text, &a)?));
    Ok(Graded { files, complete: true, score: attempt.score, grades: shown, redo: a.redo.clone(), waiting: Vec::new(), data })
}

/// Re-grades criteria of the latest graded attempt (a dispute, after it was
/// scored): each grade, state, gap and note replaced, the attempt's score
/// recomputed; its reviews and redo stand, as a scored test's do. Its
/// evidence follows the new grades, since the measure reads the note.
pub fn regrade(content: &str, grades: &[CriterionInput], grader: Grader) -> Result<String, String> {
    let mut a = parsed(content)?;
    let index =
        a.attempts.iter().rposition(|t| t.graded.is_some()).ok_or_else(|| format!("{} has no graded attempt to re-grade.", a.heading))?;
    let criteria = a.criteria_for(&a.attempts[index]);
    for g in grades {
        if !criteria.contains(&g.criterion) {
            return Err(format!(
                "{} has no criterion {} in attempt {} (criteria: {}).",
                a.heading,
                g.criterion,
                a.attempts[index].number,
                numbers_text(&criteria)
            ));
        }
        if !g.grade.is_finite() || !(0. ..=1.).contains(&g.grade) {
            return Err(format!("Criterion {}: a grade is from 0 to 1.", g.criterion));
        }
    }
    let attempt = &mut a.attempts[index];
    for g in grades {
        attempt.grades.retain(|old| old.criterion != g.criterion);
        attempt.grades.push(CriterionGrade {
            criterion: g.criterion,
            grade: g.grade,
            grader,
            state: g.state,
            gap: g.gap.as_deref().map(link_name).filter(|n| !n.is_empty()),
            note: g.note.trim().to_owned(),
        });
    }
    let total: f32 = criteria.iter().map(|&c| a.rubric[c - 1].points).sum();
    let earned: f32 = criteria.iter().map(|&c| a.attempts[index].grade_of(c).map_or(0., |g| g.grade) * a.rubric[c - 1].points).sum();
    a.attempts[index].score = Some(if total > 0. { earned / total } else { 0. });
    written(content, &a)
}

/// The skills `criteria` name, in order, once each.
fn skills_of(a: &Assignment, criteria: &[usize]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for &c in criteria {
        for s in &a.rubric[c - 1].skills {
            if !out.iter().any(|o| props::same_name(o, s)) {
                out.push(s.clone());
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const NOTE: &str = "---\ntype: assignment-atom\nlesson: \"[[Micrograd]]\"\ntests: [\"[[Backward closures]]\", \"[[Topological sort]]\", \"[[MLP classes]]\"]\nsource: \"[[Research/Sources/S4 micrograd exercises notebook]]\"\nprovenance: adapted\nadapted: \"S4 §2's operations, extended\"\nworkspace: \"Assignments/Rebuild micrograd\"\nminutes: 150\nhelp: hints\ncapstone: true\nstatus: assigned\n---\n# Rebuild micrograd from a blank file\n\n## Goal\n\nWrite micrograd's `Value` from an empty file.\n\n## Spec\n\n- `Value` supports `+` and `*`.\n\n## Parts\n\n### Part 1 · The engine (60 min)\n\n- check: python3 check_engine.py\n- stop when: the check's tests pass.\n- skills: [[Backward closures]], [[Topological sort]]\n\n### Part 2 · The network (40 min)\n\n- check: python3 check_nn.py\n- stop when: the parameter count matches.\n- skills: [[MLP classes]]\n\n## Hand in\n\n`engine.py` and `nn.py`.\n\n## Rubric\n\n- Each operation's local derivative is right (3) · skills: [[Backward closures]]\n- A reused node's gradient accumulates (`+=`) (1) · skills: [[Backward closures]]\n- `backward()` orders the nodes (2) · skills: [[Topological sort]] · uses: [[Graphs]]\n- `MLP` composes `Layer` and `Neuron` (2) · skills: [[MLP classes]]\n";

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn the_note_reads_and_writes_back() {
        let a = Assignment::parse("Learning/Micrograd/Atoms/Assignments/Rebuild micrograd.md", NOTE).unwrap();
        assert_eq!(
            (a.title.as_str(), a.heading.as_str(), a.lesson.as_str()),
            ("Rebuild micrograd", "Rebuild micrograd from a blank file", "Micrograd")
        );
        assert_eq!(
            (a.status, a.help, a.capstone, a.minutes, a.workspace.as_str()),
            (Status::Assigned, HelpMode::Hints, true, Some(150), "Assignments/Rebuild micrograd")
        );
        assert_eq!(a.tests.len(), 3);
        assert_eq!(a.parts.len(), 2);
        assert_eq!(
            (a.parts[0].number, a.parts[0].title.as_str(), a.parts[0].minutes, a.parts[0].check.as_deref()),
            (1, "The engine", Some(60), Some("python3 check_engine.py"))
        );
        assert_eq!(a.parts[0].skills, ["Backward closures", "Topological sort"]);
        assert_eq!(a.rubric.len(), 4);
        assert_eq!((a.rubric[1].text.as_str(), a.rubric[1].points), ("A reused node's gradient accumulates (`+=`)", 1.));
        assert_eq!(
            (a.rubric[2].skills.clone(), a.rubric[2].uses.clone()),
            (vec!["Topological sort".to_owned()], vec!["Graphs".to_owned()])
        );
        assert_eq!(a.goal, "Write micrograd's `Value` from an empty file.");
        assert_eq!(a.hidden_path("Learning/Micrograd"), "Learning/Micrograd/Research/Assignments/Rebuild micrograd");
        assert!(problems(&a).is_empty(), "{:?}", problems(&a));
        // Written from its parts, it reads the same.
        let again = Assignment::parse(&a.path, &new_note(&a)).unwrap();
        assert_eq!(again, a);
    }

    #[test]
    fn an_attempt_from_start_to_hand_in() {
        let t0 = at("2026-11-03T18:02:00Z");
        let text = start(NOTE, t0).unwrap();
        assert!(start(&text, t0).is_err(), "already started");
        let a = Assignment::parse("a.md", &text).unwrap();
        assert_eq!((a.status, a.attempts.len(), a.attempts[0].started), (Status::Started, 1, Some(t0)));
        assert!(a.in_progress() && a.open_attempt().is_some());
        let text = record_stuck(&text, 2, "the loss stayed at 6.0\n\n## not a heading").unwrap();
        let text = record_help(&text, at("2026-11-04T18:20:00Z"), 2, "hint 2 (smaller subproblem)", "print one weight's grad").unwrap();
        assert!(record_help(&text, t0, 9, "hint", "x").is_err(), "no part 9");
        assert!(record_help(&text, t0, 1, "a nudge", "x").unwrap_err().contains("worked example"), "names the kinds");
        let run = CheckRun { passed: false, status: "exit 1".into(), output: "FAIL loss 6.0".into() };
        let text = record_check(&text, 2, &run).unwrap();
        let a = Assignment::parse("a.md", &text).unwrap();
        let attempt = &a.attempts[0];
        assert_eq!(attempt.assist, Assist::Hinted);
        assert_eq!(attempt.stuck, vec![(2, "the loss stayed at 6.0\n\n##### not a heading".to_owned())]);
        assert_eq!(
            (attempt.help[0].part, attempt.help[0].kind, attempt.help[0].text.as_str()),
            (Some(2), HelpKind::Hint, "print one weight's grad")
        );
        assert_eq!(a.parts_left(), [1, 2]);
        assert_eq!(a.next_minutes(), 60);
        let pass = CheckRun { passed: true, status: String::new(), output: "ok".into() };
        let text = hand_in(&text, at("2026-11-04T20:41:00Z"), &[(1, pass.clone()), (2, run.clone())], Some(165)).unwrap();
        let a = Assignment::parse("a.md", &text).unwrap();
        assert_eq!(
            (a.status, a.attempts[0].minutes, a.attempts[0].checks.clone()),
            (Status::Submitted, Some(165), vec![(1, pass), (2, run)])
        );
        assert!(text.contains("- check: part 1 pass · part 2 fail · exit 1\n"), "{text}");
        assert!(text.contains("##### Part 2\n\n```\nFAIL loss 6.0\n```"));
        assert!(a.waiting() && a.open_attempt().is_none());
        assert!(record_stuck(&text, 1, "late").is_err(), "handed in");
        let text = self_critique(&text, "My lines wobble; my ellipses aren't closed.").unwrap();
        assert_eq!(Assignment::parse("a.md", &text).unwrap().attempts[0].self_critique, "My lines wobble; my ellipses aren't closed.");
        // A hints-only assignment never records a worked solution.
        let strict = start(&NOTE.replace("help: hints", "help: hints-only"), t0).unwrap();
        assert!(record_help(&strict, t0, 1, "worked example", "the code").is_err());
        assert!(record_help(&strict, t0, 1, "analogy", "a ledger").is_ok());
    }

    #[test]
    fn the_workspace_is_made_once_and_snapshotted() {
        let vault = std::env::temp_dir().join(format!("learn-assignment-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&vault);
        let folder = "Learning/Micrograd";
        let a = Assignment::parse("Learning/Micrograd/Atoms/Assignments/Rebuild micrograd.md", NOTE).unwrap();
        let starter = vault.join(a.hidden_path(folder)).join(STARTER);
        std::fs::create_dir_all(starter.join("tests")).unwrap();
        std::fs::write(starter.join("engine.py"), "# start here\n").unwrap();
        std::fs::write(starter.join("tests/check.py"), "assert True\n").unwrap();
        assert!(ensure_workspace(&vault, folder, &a).unwrap());
        let ws = vault.join(a.workspace_path(folder));
        assert_eq!(std::fs::read_to_string(ws.join("engine.py")).unwrap(), "# start here\n");
        std::fs::write(ws.join("engine.py"), "class Value: ...\n").unwrap();
        assert!(!ensure_workspace(&vault, folder, &a).unwrap(), "never made twice");
        assert_eq!(std::fs::read_to_string(ws.join("engine.py")).unwrap(), "class Value: ...\n");
        std::fs::create_dir_all(ws.join("__pycache__")).unwrap();
        let first = snapshot(&vault, folder, &a, 1).unwrap();
        assert_eq!(first, "Learning/Micrograd/Assignments/Rebuild micrograd/.attempts/1");
        let second = snapshot(&vault, folder, &a, 2).unwrap();
        assert!(vault.join(&second).join("engine.py").exists() && vault.join(&second).join("tests/check.py").exists());
        assert!(
            !vault.join(&second).join(ATTEMPTS).exists() && !vault.join(&second).join("__pycache__").exists(),
            "the snapshots aren't snapshotted"
        );
        // Checks run in the workspace.
        let mut checked = a.clone();
        checked.parts[0].check = Some("test -f engine.py".into());
        checked.parts[1].check = Some("exit 2".into());
        let runs = run_checks(&vault, folder, &checked, &[]);
        assert_eq!(runs.iter().map(|(n, r)| (*n, r.passed)).collect::<Vec<_>>(), [(1, true), (2, false)]);
        // A redo's fresh copy keeps the old work.
        fresh_workspace(&vault, folder, &a, 2).unwrap();
        assert_eq!(std::fs::read_to_string(ws.join("engine.py")).unwrap(), "# start here\n");
        assert_eq!(std::fs::read_to_string(ws.join(".attempts/2 before redo/engine.py")).unwrap(), "class Value: ...\n");
        let _ = std::fs::remove_dir_all(&vault);
    }
}
