//! A lesson's grade and when it is finished (docs/learn-course-design.md,
//! section 6; November 2, 2026). Macklin: "think about how traditional
//! university courses grade you -- it is not just one area or another, they
//! weight many different areas, and the grade can be thought of as mastery.
//! But I also think the traditional way of grades is inflexible in that just
//! because you failed a quiz a week ago doesn't mean you haven't mastered
//! its contents since."
//!
//! The lesson note's `grading:` lists its parts with weights
//! (`lesson::GradingPart`); without one, [`default_grading`] applies. Each
//! part is scored by current mastery:
//!
//! - **assignments:** the mean score of the assignments not marked
//!   `capstone` (each its latest grades, a redo replacing; 0 until handed in);
//! - **checks:** the mean shown mastery of the lesson's skills (estimate ×
//!   held; a placed skill counts like any other);
//! - **memory:** the mean recall of its memories that are ready (their
//!   skill begun);
//! - **capstone:** the mean score of the capstone assignments.
//!
//! A part with nothing in it drops out and the rest are scaled to 1. **The
//! grade** is the weighted sum: current, moving with new evidence and with
//! forgetting. **Finished:** the grade at the lesson's threshold or more,
//! and every assignment in a `required` part passed (its score at the
//! threshold from an unaided attempt or a redo). This replaces "every atom
//! mastered".

use crate::atom::Kind;
use crate::lesson::{GradePart, GradingPart};
use crate::library::LessonData;
use crate::schedule::Scheduler;
use chrono::{DateTime, Utc};

/// A part's score now.
#[derive(Clone, Debug, PartialEq)]
pub struct PartScore {
    pub part: GradePart,
    /// Its weight as set.
    pub weight: f32,
    /// Its share of the grade: the weights of the parts with something in
    /// them scaled to 1 (0 for an empty part).
    pub share: f32,
    /// 0 to 1; `None` when the part is empty.
    pub score: Option<f32>,
    pub required: bool,
    /// How many things it is the mean of.
    pub count: usize,
}

/// A lesson's grade.
#[derive(Clone, Debug, PartialEq)]
pub struct LessonGrade {
    pub parts: Vec<PartScore>,
    /// The weighted sum, 0 to 1.
    pub total: f32,
    pub threshold: f32,
    /// The part that holds the total back most (its share times what it
    /// lacks), while the total is under the threshold.
    pub holding_back: Option<GradePart>,
    /// Assignments in required parts not passed yet.
    pub unpassed: Vec<usize>,
    pub finished: bool,
}

/// The breakdown when the lesson sets none: with assignments, assignments
/// 0.5 (required), checks 0.2, memory 0.1, capstone 0.2 (required when a
/// capstone exists); without, checks 0.8 and memory 0.2.
pub fn default_grading(data: &LessonData) -> Vec<GradingPart> {
    let part = |part, weight, required| GradingPart { part, weight, required };
    if data.assignments.is_empty() {
        return vec![part(GradePart::Checks, 0.8, false), part(GradePart::Memory, 0.2, false)];
    }
    let capstone = data.assignments.iter().any(|a| a.capstone);
    vec![
        part(GradePart::Assignments, 0.5, true),
        part(GradePart::Checks, 0.2, false),
        part(GradePart::Memory, 0.1, false),
        part(GradePart::Capstone, 0.2, capstone),
    ]
}

fn mean(values: &[f32]) -> Option<f32> {
    (!values.is_empty()).then(|| values.iter().sum::<f32>() / values.len() as f32)
}

impl LessonData {
    /// The grading breakdown in force: the lesson's `grading`, else the default.
    pub fn grading(&self) -> Vec<GradingPart> {
        if self.lesson.grading.is_empty() { default_grading(self) } else { self.lesson.grading.clone() }
    }

    /// The assignments a part is made of.
    fn assignments_in(&self, part: GradePart) -> Vec<usize> {
        match part {
            GradePart::Assignments => (0..self.assignments.len()).filter(|&a| !self.assignments[a].capstone).collect(),
            GradePart::Capstone => (0..self.assignments.len()).filter(|&a| self.assignments[a].capstone).collect(),
            _ => Vec::new(),
        }
    }

    /// The lesson's grade now.
    pub fn grade(&self, scheduler: &Scheduler, now: DateTime<Utc>) -> LessonGrade {
        let threshold = self.lesson.mastery_threshold;
        let mut parts: Vec<PartScore> = self
            .grading()
            .into_iter()
            .map(|g| {
                let values: Vec<f32> = match g.part {
                    GradePart::Assignments | GradePart::Capstone => {
                        self.assignments_in(g.part).into_iter().map(|a| self.assignments[a].score().unwrap_or(0.)).collect()
                    }
                    GradePart::Checks => (0..self.atoms.len())
                        .filter(|&i| self.atoms[i].kind == Kind::Skill)
                        .map(|i| self.mastery(scheduler, i, now))
                        .collect(),
                    GradePart::Memory => (0..self.atoms.len())
                        .filter(|&i| self.atoms[i].kind == Kind::Memory && self.memory_ready(scheduler, i, now))
                        .map(|i| self.mastery(scheduler, i, now))
                        .collect(),
                };
                PartScore { part: g.part, weight: g.weight, share: 0., score: mean(&values), required: g.required, count: values.len() }
            })
            .collect();
        let weights: f32 = parts.iter().filter(|p| p.score.is_some()).map(|p| p.weight).sum();
        for p in &mut parts {
            p.share = if p.score.is_some() && weights > 0. { p.weight / weights } else { 0. };
        }
        let total = parts.iter().map(|p| p.share * p.score.unwrap_or(0.)).sum::<f32>().clamp(0., 1.);
        let holding_back = (total < threshold - 1e-4)
            .then(|| {
                parts
                    .iter()
                    .filter(|p| p.score.is_some())
                    .max_by(|a, b| (a.share * (1. - a.score.unwrap_or(0.))).total_cmp(&(b.share * (1. - b.score.unwrap_or(0.)))))
                    .map(|p| p.part)
            })
            .flatten();
        let unpassed: Vec<usize> = parts
            .iter()
            .filter(|p| p.required)
            .flat_map(|p| self.assignments_in(p.part))
            .filter(|&a| !self.assignments[a].passed(threshold))
            .collect();
        let finished = total >= threshold - 1e-4 && unpassed.is_empty() && weights > 0.;
        LessonGrade { parts, total, threshold, holding_back, unpassed, finished }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignment::{self, Assignment, CriterionInput};
    use crate::atom::{Atom, new_note};
    use crate::question::{CheckRun, Grader};

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn parts_drop_out_and_the_rest_scale() {
        let mut data = LessonData::default();
        data.atoms.push(Atom::parse("Learning/L/A.md", &new_note(Kind::Skill, "A", "L", &[], None)).unwrap());
        let s = Scheduler::default();
        let now = at("2026-11-02T09:00:00Z");
        // No assignments: checks 0.8 and memory 0.2; no memories ready, so checks are all of it.
        let grade = data.grade(&s, now);
        assert_eq!(
            grade.parts.iter().map(|p| (p.part, p.share, p.score)).collect::<Vec<_>>(),
            [(GradePart::Checks, 1., Some(0.)), (GradePart::Memory, 0., None)]
        );
        assert_eq!((grade.total, grade.holding_back, grade.finished), (0., Some(GradePart::Checks), false));
        assert_eq!(default_grading(&data).len(), 2);
    }

    #[test]
    fn a_required_assignment_must_pass_unaided_or_on_its_redo() {
        let mut data = LessonData::default();
        data.lesson.folder = "Learning/M".into();
        for name in ["Backward closures", "Topological sort", "MLP classes"] {
            data.atoms.push(Atom::parse(&format!("Learning/M/{name}.md"), &new_note(Kind::Skill, name, "M", &[], None)).unwrap());
        }
        let path = "Learning/M/Atoms/Assignments/Rebuild micrograd.md";
        let pass = CheckRun { passed: true, status: String::new(), output: String::new() };
        let mut text = assignment::start(assignment::tests::NOTE, at("2026-11-03T18:00:00Z")).unwrap();
        text = assignment::record_help(&text, at("2026-11-03T19:00:00Z"), 2, "worked example", "the Layer class").unwrap();
        text = assignment::hand_in(&text, at("2026-11-03T20:00:00Z"), &[(1, pass.clone()), (2, pass.clone())], None).unwrap();
        data.assignments.push(Assignment::parse(path, &text).unwrap());
        assert_eq!(
            default_grading(&data).iter().map(|p| (p.part, p.required)).collect::<Vec<_>>(),
            [(GradePart::Assignments, true), (GradePart::Checks, false), (GradePart::Memory, false), (GradePart::Capstone, true)]
        );
        let s = Scheduler::default();
        let now = at("2026-11-04T09:00:00Z");
        let before = data.grade(&s, now);
        assert_eq!(before.parts[3].score, Some(0.), "a capstone not graded counts 0");
        assert_eq!(before.parts[0].score, None, "no other assignment: the part drops out");
        let read = |p: &str| -> Result<String, String> {
            Ok(new_note(Kind::Skill, p.rsplit('/').next().unwrap().trim_end_matches(".md"), "M", &[], None))
        };
        let all: Vec<CriterionInput> =
            (1..=4).map(|c| CriterionInput { criterion: c, grade: 1., state: None, gap: None, note: String::new() }).collect();
        let graded = assignment::grade(&data, 0, &text, &all, Grader::Tutor, "", &s, now, now.naive_utc(), read).unwrap();
        let data = graded.data;
        // Full marks, but part 2 had a worked example: not passed until its redo.
        assert_eq!(data.assignments[0].score(), Some(1.));
        assert!(!data.assignments[0].passed(0.8));
        assert_eq!(graded.redo.as_ref().map(|r| r.parts.clone()), Some(vec![2]));
        let grade = data.grade(&s, now);
        assert_eq!(grade.unpassed, [0]);
        assert!(!grade.finished);
        // The redo, cold, on part 2: its criteria only; passed.
        let text = assignment::redo(&graded.files.last().unwrap().1, at("2026-11-08T18:00:00Z")).unwrap();
        let text = assignment::hand_in(&text, at("2026-11-08T19:00:00Z"), &[(2, pass)], None).unwrap();
        let mut data = data;
        data.assignments[0] = Assignment::parse(path, &text).unwrap();
        let redo_criteria = data.assignments[0].criteria_for(data.assignments[0].attempts.last().unwrap());
        assert_eq!(redo_criteria, [4], "part 2's skill is MLP classes, criterion 4");
        let one = [CriterionInput { criterion: 4, grade: 1., state: None, gap: None, note: String::new() }];
        let later = at("2026-11-08T20:00:00Z");
        let graded = assignment::grade(&data, 0, &text, &one, Grader::Learner, "", &s, later, later.naive_utc(), read).unwrap();
        assert!(graded.complete && graded.redo.is_none());
        assert_eq!(graded.data.assignments[0].status, assignment::Status::Done);
        assert!(graded.data.assignments[0].passed(0.8));
        assert!(graded.data.grade(&s, later).unpassed.is_empty());
    }
}
