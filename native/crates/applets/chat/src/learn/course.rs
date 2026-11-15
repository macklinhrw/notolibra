//! What lessons shaped like courses add to the pane's upkeep
//! (docs/learn-course-design.md, sections 6 and 8, "Events"):
//!
//! - **Decisions** (`Decisions.md`) and **workspaces' last changes** are
//!   read with each scan, off the UI thread.
//! - **An idle assignment** (started, its workspace unchanged for 3 days)
//!   tells the tutor once per idle stretch (`assignment_idle`), recorded in
//!   the assignment's note as `idle_told: <date>`.
//! - **A return** (a lesson opened 14 days or more after its last activity,
//!   opening included) tells the tutor once (`returned`); when each lesson
//!   was opened is kept in `learn-course.json` (`course_store`).
//! - **Finishing:** anything the pane scores that leaves the lesson's grade
//!   `finished` writes `status: done` on the lesson.

use super::course_store;
use super::pane::{LearnPane, Page};
use chrono::{DateTime, Utc};
use gpui_kit::*;
use learn::library::Library;
use note_model::frontmatter::PropertyValue;
use std::collections::HashMap;
use std::path::Path;

/// Days without a change before a started assignment counts as idle.
pub const IDLE_DAYS: i64 = 3;
/// Days away before opening a lesson counts as a return.
pub const RETURN_DAYS: i64 = 14;

/// Each lesson's decisions, by its note's path. Off the UI thread.
pub fn read_decisions(vault: &Path, library: &Library) -> HashMap<String, Vec<learn::decision::Decision>> {
    let store = crate::chat::Space::Learn.store_root();
    library
        .lessons
        .iter()
        .filter_map(|l| {
            let text = std::fs::read_to_string(vault.join(&l.lesson.folder).join("Decisions.md")).ok()?;
            Some((l.lesson.path.clone(), learn::decision::parse_in(&text, &store)))
        })
        .collect()
}

/// The newest change under `dir`, its snapshots and hidden folders left out.
fn newest_change(dir: &Path, depth: usize) -> Option<std::time::SystemTime> {
    let mut newest = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || matches!(name.as_str(), "__pycache__" | "node_modules" | "target") {
            continue;
        }
        let path = entry.path();
        let time = if path.is_dir() {
            if depth < 4 { newest_change(&path, depth + 1) } else { None }
        } else {
            entry.metadata().ok().and_then(|m| m.modified().ok())
        };
        newest = newest.max(time);
    }
    newest
}

/// Each assignment in progress's workspace's last change, by the
/// assignment's note. Off the UI thread.
pub fn workspace_changes(vault: &Path, library: &Library) -> HashMap<String, DateTime<Utc>> {
    let mut out = HashMap::new();
    for data in &library.lessons {
        for a in data.assignments.iter().filter(|a| a.in_progress()) {
            if let Some(time) = newest_change(&vault.join(a.workspace_path(&data.lesson.folder)), 0) {
                out.insert(a.path.clone(), DateTime::<Utc>::from(time));
            }
        }
    }
    out
}

impl LearnPane {
    /// Whether this pane tells the tutor of events (not an agent's view of
    /// an explainer, nor a visual in a chat).
    fn tells(&self) -> bool {
        self.vault.is_some() && !self.agent_view && self.inline.is_none()
    }

    /// After a scan: idle assignments told once per idle stretch, and the
    /// lesson Learn opened on counted as opened.
    pub(super) fn course_scanned(&mut self, cx: &mut Context<Self>) {
        if !self.tells() {
            return;
        }
        if self.scans == 1
            && let Page::Course(path) | Page::Lesson(path) = self.page.clone()
        {
            self.lesson_opened(&path, cx);
        }
        let now = Utc::now();
        let today = chrono::Local::now().date_naive();
        let mut idle = Vec::new();
        for (li, data) in self.library.lessons.iter().enumerate() {
            for (ai, a) in data.assignments.iter().enumerate().filter(|(_, a)| a.in_progress()) {
                let started = a.open_attempt().and_then(|t| t.started);
                let last = [self.workspace_changed.get(&a.path).copied(), started].into_iter().flatten().max();
                let Some(last) = last else { continue };
                let days = (now - last).num_days();
                if days >= IDLE_DAYS && !self.told.borrow().contains(&format!("idle:{}:{}", a.path, last.date_naive())) {
                    idle.push((li, ai, last, days));
                }
            }
        }
        for (li, ai, last, days) in idle {
            let Some(vault) = self.vault.clone() else { return };
            let data = &self.library.lessons[li];
            let a = data.assignments[ai].clone();
            let lesson = data.lesson.clone();
            let Ok(text) = self.read_note(&a.path) else { continue };
            let told = learn::props::Props::read(&text)
                .text("idle_told")
                .and_then(|d| chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").ok());
            self.told.borrow_mut().insert(format!("idle:{}:{}", a.path, last.date_naive()));
            if told.is_some_and(|d| d >= last.with_timezone(&chrono::Local).date_naive()) {
                continue;
            }
            super::agents::tell_tutor(&vault, &lesson, super::agents::assignment_idle_message(&a, days), cx);
            match learn::props::set(&text, &[("idle_told", PropertyValue::Text(today.format("%Y-%m-%d").to_string()))]) {
                Ok(text) => self.save(vec![(a.path.clone(), text)], cx),
                Err(error) => ::log::warn!("learn: couldn't record idle_told on {}: {error}", a.path),
            }
        }
    }

    /// The lesson's last activity: a review, a test, an assignment attempt,
    /// evidence or help, reading one of its explainers.
    pub(super) fn last_activity(&self, li: usize) -> Option<DateTime<Utc>> {
        let data = &self.library.lessons[li];
        let reviews = data.atoms.iter().flat_map(|a| [a.memory.last_review, a.skipped]);
        let tests = data.tests.iter().flat_map(|t| [t.started, t.taken]);
        let attempts = data.assignments.iter().flat_map(|a| a.attempts.iter().flat_map(|t| [t.started, t.submitted, t.graded]));
        let evidence = data.evidence.entries.iter().map(|e| e.when).chain(data.evidence.help.iter().map(|h| h.when));
        let folder = format!("{}/", data.lesson.folder);
        let reading = self
            .reading_records
            .iter()
            .filter(|(page, _)| page.starts_with(&folder))
            .map(|(_, r)| r.last.and_then(|ms| DateTime::<Utc>::from_timestamp_millis(ms as i64)));
        reviews.chain(tests).chain(attempts).chain(evidence).chain(reading).flatten().max()
    }

    /// A lesson opened: after 14 days or more away, its tutor hears
    /// `returned` (once: the opening is recorded).
    pub(super) fn lesson_opened(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.tells() || !self.loaded {
            return;
        }
        let Some(vault) = self.vault.clone() else { return };
        let Some(li) = self.library.lesson_at(path) else { return };
        let now = Utc::now();
        let opened = course_store::opened(&vault, path);
        let last = [opened, self.last_activity(li)].into_iter().flatten().max();
        if let Some(last) = last {
            let days = (now - last).num_days();
            let key = format!("returned:{path}:{}", last.timestamp());
            if days >= RETURN_DAYS && self.told.borrow_mut().insert(key) {
                let lesson = self.library.lessons[li].lesson.clone();
                super::agents::tell_tutor(&vault, &lesson, super::agents::returned_message(&lesson, days), cx);
            }
        }
        if opened.is_none_or(|o| now - o > chrono::Duration::minutes(10)) {
            course_store::set_opened(&vault, path, now);
        }
    }

    /// When something the pane scored leaves the lesson's grade finished:
    /// `status: done` on the lesson, and said so.
    pub(super) fn finish_lesson_if_done(&mut self, li: usize, cx: &mut Context<Self>) {
        let now = Utc::now();
        let Some(data) = self.library.lessons.get(li) else { return };
        if data.lesson.status == learn::lesson::Status::Done {
            return;
        }
        let grade = data.grade(&self.scheduler, now);
        if !grade.finished {
            return;
        }
        let path = data.lesson.path.clone();
        match self
            .read_note(&path)
            .and_then(|text| learn::props::set(&text, &[("status", PropertyValue::Text(learn::lesson::Status::Done.id().into()))]))
        {
            Ok(text) => {
                self.library.lessons[li].lesson.status = learn::lesson::Status::Done;
                self.save(vec![(path, text)], cx);
                self.notice = Some((
                    format!(
                        "Lesson finished: its grade, {}, reaches {}, and its required assignments pass. Its memories and skills keep coming back to stay held.",
                        super::render::percent(grade.total),
                        super::render::percent(grade.threshold)
                    ),
                    false,
                ));
            }
            Err(error) => self.notice = Some((error, true)),
        }
        cx.notify();
    }
}
