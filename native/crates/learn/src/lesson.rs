//! Lessons: `Learning/<Lesson>/<Lesson>.md`.
//!
//! ```markdown
//! ---
//! type: lesson
//! goal: "Understand backpropagation well enough to derive it"
//! status: planning            # planning, active or done
//! created: 2026-10-29
//! minutes_per_day: 30
//! finish_by: 2026-12-10      # when the learner wants it done; none: no end
//! new_per_day: 10            # default: from minutes_per_day (`limits_for_minutes`)
//! reviews_per_day: 100
//! set_by: { new_per_day: you } # who set a limit (`crate::settings`); else the default
//! review_limits: [{ review: stroke, new: 5 }]   # a review's own caps (optional)
//! stages: [{ review: production, after: recognition, stability: 3 }]   # cards' stages
//! mastery_threshold: 0.8        # the low end a skill must reach (0.8 since November 2, 2026)
//! grading:                      # the grade's parts (crate::lesson_grade); absent: the default
//!   - part: assignments         # assignments, checks, memory, capstone
//!     weight: 0.5
//!     required: true            # every assignment in it must pass to finish
//!   - part: checks
//!     weight: 0.5
//! sequence: ["[[Apply the chain rule]]", "[[Derive backpropagation]]"]
//! stage: research             # where its making is (`pipeline::Stage`)
//! provider: claude            # the lesson's one model, for the tutor and every agent
//! model: claude-opus-5-5
//! tutor: 3f2a…                # the tutor chat (the Learn space's store)
//! ---
//! # Backpropagation
//! ```
//!
//! A lesson is made on disk only once its goal is given (no empty stubs).
//! Its title starts as the goal's first words and can be renamed.

use crate::FOLDER;
use crate::pipeline::Stage;
use crate::props::{Props, file_title, link, link_name};
use chrono::{DateTime, NaiveDate, Utc};
use note_model::frontmatter::json_string;

/// New atoms a day when the time a day isn't known (Anki's own default is 20).
pub const DEFAULT_NEW_PER_DAY: u32 = 10;
pub const DEFAULT_REVIEWS_PER_DAY: u32 = 100;
/// The lesson's default threshold on a skill's low end. 0.9 until November
/// 2, 2026; with slips in the model a 0.9 bar can't be reached on a full
/// measure of 15 answers, while at 0.8 a learner who gets 90% of fresh
/// questions right is judged mastered 82% of the time, one at 70% 13%
/// (docs/learn-course-design.md, section 3).
pub const DEFAULT_MASTERY_THRESHOLD: f32 = 0.8;

/// A part of the lesson's grade (`grading:`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GradePart {
    /// The mean score of its assignments not marked `capstone`.
    Assignments,
    /// The mean shown mastery of its skills.
    Checks,
    /// The mean recall of its memories that are ready.
    Memory,
    /// The score of its capstone assignments.
    Capstone,
}

impl GradePart {
    pub const ALL: [GradePart; 4] = [GradePart::Assignments, GradePart::Checks, GradePart::Memory, GradePart::Capstone];

    pub fn id(self) -> &'static str {
        match self {
            GradePart::Assignments => "assignments",
            GradePart::Checks => "checks",
            GradePart::Memory => "memory",
            GradePart::Capstone => "capstone",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GradePart::Assignments => "Assignments",
            GradePart::Checks => "Checks",
            GradePart::Memory => "Memory",
            GradePart::Capstone => "Capstone",
        }
    }

    pub fn parse(text: &str) -> Option<GradePart> {
        GradePart::ALL.into_iter().find(|p| p.id() == text.trim().to_lowercase())
    }
}

/// One part of the grading breakdown, as the curriculum agent writes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradingPart {
    pub part: GradePart,
    pub weight: f32,
    /// Every assignment in it must pass for the lesson to finish.
    pub required: bool,
}

/// A grading breakdown as the YAML block `grading:` holds (`props::set_raw`).
pub fn grading_yaml(parts: &[GradingPart]) -> String {
    let items: Vec<Vec<(&str, String)>> = parts
        .iter()
        .map(|p| {
            vec![
                ("part", p.part.id().to_owned()),
                ("weight", format!("{}", (p.weight * 1000.).round() / 1000.)),
                ("required", if p.required { "true".into() } else { String::new() }),
            ]
        })
        .collect();
    crate::props::object_list(&items)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Being planned: the goal, then research, objectives and a diagnostic.
    Planning,
    Active,
    Done,
}

impl Status {
    pub fn id(self) -> &'static str {
        match self {
            Status::Planning => "planning",
            Status::Active => "active",
            Status::Done => "done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Planning => "Planning",
            Status::Active => "Active",
            Status::Done => "Done",
        }
    }

    pub fn parse(text: &str) -> Option<Status> {
        [Status::Planning, Status::Active, Status::Done].into_iter().find(|s| s.id() == text.trim())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lesson {
    /// The lesson note, vault-relative.
    pub path: String,
    /// The folder its atoms and log are in, vault-relative.
    pub folder: String,
    pub title: String,
    pub goal: String,
    pub status: Status,
    pub created: Option<NaiveDate>,
    pub minutes_per_day: Option<u32>,
    /// When the learner wants to have learned it (`finish_by`); `None`: no end.
    pub finish_by: Option<NaiveDate>,
    /// Its limits: as written, else from its minutes a day (a value still
    /// the default follows `minutes_per_day`).
    pub new_per_day: u32,
    pub reviews_per_day: u32,
    /// Who set each setting (`set_by`; `crate::settings`): `new_per_day`,
    /// `reviews_per_day`, `review_limits`, `stages`.
    pub set_by: Vec<(String, crate::settings::SetBy)>,
    /// Each review's own caps (`review_limits`).
    pub review_limits: Vec<crate::settings::ReviewLimit>,
    /// When its cards' reviews start (`stages`), unless a deck says.
    pub stages: Vec<crate::settings::StageRule>,
    pub mastery_threshold: f32,
    /// The planned order of its atoms, by name.
    pub sequence: Vec<String>,
    /// Where its making is (docs/learn-pipeline.md).
    pub stage: Stage,
    /// The tutor's one line on the stage (`stage_summary`).
    pub stage_summary: Option<String>,
    /// When it reached its stage (`stage_since`, written by `set_stage`);
    /// `None` for lessons that reached it before the field existed.
    pub stage_since: Option<DateTime<Utc>>,
    /// The lesson's model: its provider (`codex` or `claude`) and model id,
    /// for the tutor and every agent. `None`: the new-chat default.
    pub provider: Option<String>,
    pub model: Option<String>,
    /// The tutor chat's id, once started.
    pub tutor: Option<String>,
    /// The lesson's other chats with the learner (`chats`): forks of the
    /// tutor and chats started beside it. Each is a tutor of the lesson.
    pub chats: Vec<String>,
    /// The grade's breakdown as written (`grading`); empty: the default
    /// (`lesson_grade::default_grading`).
    pub grading: Vec<GradingPart>,
}

/// How long a lesson stays at Teaching (its making finished) before the
/// tutor popup stops showing how it was made.
pub const MADE_SHOWN_FOR: chrono::Duration = chrono::Duration::days(1);

impl Lesson {
    /// Its making is finished (it teaches) and has been for a while, so
    /// the stages aren't worth showing; a lesson that reached Teaching before
    /// `stage_since` was written counts as long finished.
    pub fn made_a_while_ago(&self, now: DateTime<Utc>) -> bool {
        self.stage == Stage::Teaching && self.stage_since.is_none_or(|since| now - since >= MADE_SHOWN_FOR)
    }

    pub fn parse(path: &str, content: &str) -> Option<Lesson> {
        let props = Props::read(content);
        if props.text("type") != Some("lesson") {
            return None;
        }
        let title = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
        let folder = path.rsplit_once('/').map(|(f, _)| f.to_owned()).unwrap_or_default();
        let minutes_per_day = props.number("minutes_per_day").map(|n| n.max(0.) as u32);
        let rule = limits_for_minutes(minutes_per_day);
        // A limit set by the learner or the tutor stays; a default one follows the minutes a day.
        // A note with `set_by` (every new one) says which are set; in one from before it, a
        // number that isn't what the minutes a day give was written by hand.
        let strict = props.has("set_by");
        let mut set_by = crate::settings::set_by_of(&props);
        let mut limit = |name: &str, default: u32| -> u32 {
            let by = crate::settings::who(&set_by, name);
            match props.number(name).map(|n| n.max(0.) as u32) {
                Some(n) if by != crate::settings::SetBy::Default => n,
                // Written by hand before `set_by`: the learner's.
                Some(n) if n != default && !strict => {
                    set_by.push((name.to_owned(), crate::settings::SetBy::You));
                    n
                }
                _ => default,
            }
        };
        let (new_per_day, reviews_per_day) = (limit("new_per_day", rule.0), limit("reviews_per_day", rule.1));
        Some(Lesson {
            path: path.to_owned(),
            folder,
            title,
            goal: props.text("goal").unwrap_or("").to_owned(),
            status: props.text("status").and_then(Status::parse).unwrap_or(Status::Planning),
            created: props.text("created").and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()),
            minutes_per_day,
            finish_by: props.text("finish_by").and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()),
            new_per_day,
            reviews_per_day,
            set_by,
            review_limits: crate::settings::review_limits(&props),
            stages: crate::settings::stages(&props),
            mastery_threshold: props.number("mastery_threshold").map_or(DEFAULT_MASTERY_THRESHOLD, |n| n.clamp(0.5, 0.99) as f32),
            sequence: props.list("sequence").iter().map(|s| link_name(s)).filter(|s| !s.is_empty()).collect(),
            stage: props.text("stage").and_then(Stage::parse).unwrap_or(Stage::Goal),
            stage_summary: props.text("stage_summary").filter(|s| !s.trim().is_empty()).map(str::to_owned),
            stage_since: props.time("stage_since"),
            provider: props.text("provider").filter(|s| !s.is_empty()).map(str::to_owned),
            model: props.text("model").filter(|s| !s.is_empty()).map(str::to_owned),
            tutor: props.text("tutor").filter(|s| !s.is_empty()).map(str::to_owned),
            chats: props.list("chats").into_iter().filter(|s| !s.trim().is_empty()).collect(),
            grading: props
                .objects("grading")
                .iter()
                .filter_map(|pairs| {
                    let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim());
                    Some(GradingPart {
                        part: GradePart::parse(get("part")?)?,
                        weight: get("weight").and_then(|w| w.parse::<f32>().ok()).filter(|w| w.is_finite() && *w >= 0.).unwrap_or(0.),
                        required: get("required").is_some_and(|r| matches!(r, "true" | "yes")),
                    })
                })
                .collect(),
        })
    }

    /// Who set a setting (`new_per_day`, `reviews_per_day`,
    /// `review_limits`, `stages`).
    pub fn set_by(&self, name: &str) -> crate::settings::SetBy {
        crate::settings::who(&self.set_by, name)
    }

    /// What its limits are by default: from its minutes a day.
    pub fn default_limits(&self) -> (u32, u32) {
        limits_for_minutes(self.minutes_per_day)
    }

    /// Whether `chat` is this lesson's: its tutor or one of its other chats.
    pub fn owns_chat(&self, chat: &str) -> bool {
        self.tutor.as_deref() == Some(chat) || self.chats.iter().any(|c| c == chat)
    }
}

/// A title from the goal: its first line without "I want to learn" and the
/// like, at most eight words, capitalised.
pub fn title_from_goal(goal: &str) -> String {
    let line = goal.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let lower = line.to_lowercase();
    let mut rest = line;
    for prefix in [
        "i want to learn about ",
        "i want to learn ",
        "i'd like to learn ",
        "i would like to learn ",
        "teach me about ",
        "teach me ",
        "learn about ",
        "learn ",
        "how to ",
    ] {
        if lower.starts_with(prefix) {
            rest = &line[prefix.len()..];
            break;
        }
    }
    let cleaned = file_title(rest);
    let words: Vec<&str> = cleaned.split_whitespace().take(8).map(|w| w.trim_end_matches([',', ';', '.'])).collect::<Vec<_>>();
    let title = words.join(" ");
    let mut chars = title.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "New lesson".to_owned(),
    }
}

/// Daily limits from the time a day the learner has: about one new atom
/// per three minutes, and ten reviews per new atom.
pub fn limits_for_minutes(minutes: Option<u32>) -> (u32, u32) {
    match minutes {
        Some(minutes) if minutes > 0 => {
            let new = (minutes / 3).clamp(1, 50);
            (new, new * 10)
        }
        _ => (DEFAULT_NEW_PER_DAY, DEFAULT_REVIEWS_PER_DAY),
    }
}

/// The time a learner gives a lesson: minutes a day and when they want it
/// done. Either can be unknown (the tutor asks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pace {
    pub minutes: Option<u32>,
    pub finish_by: Option<NaiveDate>,
}

/// The most time a day a lesson takes: twelve hours.
pub const MAX_MINUTES_PER_DAY: u32 = 12 * 60;
/// The furthest a lesson's end can be: ten years.
pub const MAX_LENGTH_DAYS: i64 = 3650;

/// The unit the time a day is typed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DayUnit {
    #[default]
    Minutes,
    Hours,
}

impl DayUnit {
    pub const ALL: [DayUnit; 2] = [DayUnit::Minutes, DayUnit::Hours];

    pub fn label(self) -> &'static str {
        match self {
            DayUnit::Minutes => "minutes",
            DayUnit::Hours => "hours",
        }
    }
}

/// The unit a lesson's length is typed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LengthUnit {
    Days,
    #[default]
    Weeks,
    Months,
}

impl LengthUnit {
    pub const ALL: [LengthUnit; 3] = [LengthUnit::Days, LengthUnit::Weeks, LengthUnit::Months];

    pub fn label(self) -> &'static str {
        match self {
            LengthUnit::Days => "days",
            LengthUnit::Weeks => "weeks",
            LengthUnit::Months => "months",
        }
    }
}

/// A typed amount: empty is `None`; a positive number, decimals allowed
/// ("1.5", "1,5").
fn amount(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.replace(',', ".").parse::<f64>() {
        Ok(n) if n.is_finite() && n > 0. => Ok(Some(n)),
        Ok(_) => Err("Enter a number above zero.".into()),
        Err(_) => Err("Enter a number, like 45.".into()),
    }
}

/// The time a day typed as `text` in `unit`, in whole minutes; empty: not known.
pub fn minutes_from(text: &str, unit: DayUnit) -> Result<Option<u32>, String> {
    let Some(n) = amount(text)? else { return Ok(None) };
    let minutes = match unit {
        DayUnit::Minutes => n,
        DayUnit::Hours => n * 60.,
    }
    .round();
    if minutes < 1. {
        return Err("At least a minute a day.".into());
    }
    if minutes > MAX_MINUTES_PER_DAY as f64 {
        return Err("At most 12 hours a day.".into());
    }
    Ok(Some(minutes as u32))
}

/// The day a lesson lasting `text` `unit`s from `today` ends; empty: no end.
/// Months are calendar months; part days, weeks or months round to whole days.
pub fn finish_from(text: &str, unit: LengthUnit, today: NaiveDate) -> Result<Option<NaiveDate>, String> {
    let Some(n) = amount(text)? else { return Ok(None) };
    let days = match unit {
        LengthUnit::Days => n,
        LengthUnit::Weeks => n * 7.,
        LengthUnit::Months => n * 30.44,
    };
    if days.round() < 1. {
        return Err("At least a day.".into());
    }
    if days.round() as i64 > MAX_LENGTH_DAYS {
        return Err("At most ten years.".into());
    }
    let whole_months = unit == LengthUnit::Months && n.fract() == 0.;
    let finish = if whole_months {
        today.checked_add_months(chrono::Months::new(n as u32))
    } else {
        today.checked_add_signed(chrono::Duration::days(days.round() as i64))
    };
    Ok(finish)
}

/// `minutes` as people say it: "45 min", "1 h 30 min", "2 hours".
pub fn minutes_label(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (1, 0) => "1 hour".into(),
        (h, 0) => format!("{h} hours"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// The days from `today` to `finish` as people say it: "12 days", "6 weeks", "3 months".
pub fn span_label(today: NaiveDate, finish: NaiveDate) -> String {
    let days = (finish - today).num_days().max(0);
    let plural = |n: i64, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    if days < 14 {
        plural(days, "day", "days")
    } else if days < 61 {
        let weeks = days as f64 / 7.;
        if weeks.fract() < 0.01 {
            plural(weeks as i64, "week", "weeks")
        } else {
            format!("about {}", plural(weeks.round() as i64, "week", "weeks"))
        }
    } else if days < 730 {
        format!("about {}", plural((days as f64 / 30.44).round() as i64, "month", "months"))
    } else {
        format!("about {}", plural((days as f64 / 365.25).round() as i64, "year", "years"))
    }
}

/// `finish` as a date to read: "Saturday, December 12", with its year when
/// it isn't this year's.
pub fn date_label(today: NaiveDate, finish: NaiveDate) -> String {
    use chrono::Datelike as _;
    if finish.year() == today.year() { finish.format("%A, %B %-d").to_string() } else { finish.format("%B %-d, %Y").to_string() }
}

/// The whole time a pace adds up to from `today`, in minutes (today counted).
pub fn total_minutes(pace: Pace, today: NaiveDate) -> Option<u64> {
    let (minutes, finish) = (pace.minutes?, pace.finish_by?);
    let days = (finish - today).num_days().max(1) as u64;
    Some(days * minutes as u64)
}

/// A total time, rounded as people say it: "40 min", "about 6 hours", "about 120 hours".
pub fn total_label(minutes: u64) -> String {
    if minutes < 90 {
        format!("{minutes} min")
    } else {
        let hours = (minutes as f64 / 60.).round() as u64;
        format!("about {hours} hours")
    }
}

/// What a pace means, for the new lesson form: the total time, the end
/// and the day's new atoms.
pub fn pace_summary(pace: Pace, today: NaiveDate) -> String {
    let (new, _) = limits_for_minutes(pace.minutes);
    let atoms = if new == 1 { "1 new atom".to_owned() } else { format!("{new} new atoms") };
    match (pace.minutes, pace.finish_by) {
        (Some(_), Some(finish)) => format!(
            "{} in all over {}, finishing by {}. Up to {atoms} a day.",
            capitalised(&total_label(total_minutes(pace, today).unwrap_or(0))),
            span_label(today, finish),
            date_label(today, finish)
        ),
        (Some(_), None) => format!("No end date. Up to {atoms} a day."),
        (None, Some(finish)) => format!("Finishing by {}. The tutor will ask how much time you have a day.", date_label(today, finish)),
        (None, None) => "The tutor will ask how much time you have and when you want to be done.".into(),
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Where a lesson titled `title` lives: its folder and its note.
pub fn paths(title: &str) -> (String, String) {
    let folder = format!("{FOLDER}/{title}");
    let note = format!("{folder}/{title}.md");
    (folder, note)
}

/// A new lesson's note, at the Goal stage, with its model (`None`: the
/// new-chat default) and no tutor yet.
pub fn new_note(title: &str, goal: &str, pace: Pace, model: Option<(&str, &str)>, today: NaiveDate) -> String {
    let (new, reviews) = limits_for_minutes(pace.minutes);
    let mut out =
        format!("---\ntype: lesson\ngoal: {}\nstatus: planning\ncreated: {}\n", json_string(goal.trim()), today.format("%Y-%m-%d"));
    if let Some(minutes) = pace.minutes {
        out.push_str(&format!("minutes_per_day: {minutes}\n"));
    }
    if let Some(finish) = pace.finish_by {
        out.push_str(&format!("finish_by: {}\n", finish.format("%Y-%m-%d")));
    }
    // The limits written are the defaults (`set_by` names none): they follow the minutes a day.
    out.push_str(&format!("new_per_day: {new}\nreviews_per_day: {reviews}\nset_by: {{}}\nmastery_threshold: {DEFAULT_MASTERY_THRESHOLD}\nsequence: []\nstage: {}\n", Stage::Goal.id()));
    match model {
        Some((provider, model)) => out.push_str(&format!("provider: {}\nmodel: {}\n", json_string(provider), json_string(model))),
        None => out.push_str("provider: null\nmodel: null\n"),
    }
    out.push_str(&format!("tutor: null\n---\n# {title}\n\n"));
    out.push_str(goal.trim());
    out.push('\n');
    out
}

/// `sequence` with `name` added at its end.
pub fn sequence_with(sequence: &[String], name: &str) -> Vec<String> {
    let mut out: Vec<String> = sequence.iter().map(|s| link(s)).collect();
    if !sequence.iter().any(|s| crate::props::same_name(s, name)) {
        out.push(link(name));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_from_goals() {
        assert_eq!(title_from_goal("I want to learn calculus, starting from limits"), "Calculus starting from limits");
        assert_eq!(title_from_goal("\n  backpropagation: derive it by hand\n"), "Backpropagation derive it by hand");
        assert_eq!(title_from_goal("   "), "New lesson");
        assert_eq!(
            title_from_goal("Teach me Mandarin tones and the most common two hundred words quickly"),
            "Mandarin tones and the most common two hundred"
        );
    }

    #[test]
    fn a_new_lesson_reads_back() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 29).unwrap();
        let (folder, note) = paths("Calculus");
        assert_eq!((folder.as_str(), note.as_str()), ("Learning/Calculus", "Learning/Calculus/Calculus.md"));
        let finish = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let text = new_note(
            "Calculus",
            "Learn \"calculus\"",
            Pace { minutes: Some(30), finish_by: Some(finish) },
            Some(("claude", "claude-opus-5-5")),
            today,
        );
        let lesson = Lesson::parse(&note, &text).unwrap();
        assert_eq!(lesson.folder, "Learning/Calculus");
        assert_eq!(lesson.goal, "Learn \"calculus\"");
        assert_eq!((lesson.status, lesson.created), (Status::Planning, Some(today)));
        assert_eq!(
            (lesson.new_per_day, lesson.reviews_per_day, lesson.minutes_per_day, lesson.finish_by),
            (10, 100, Some(30), Some(finish))
        );
        assert!(lesson.sequence.is_empty());
        assert_eq!(
            (lesson.stage, lesson.provider.as_deref(), lesson.model.as_deref(), lesson.tutor.as_deref()),
            (Stage::Goal, Some("claude"), Some("claude-opus-5-5"), None)
        );
        let plain = Lesson::parse(&note, &new_note("Calculus", "x", Pace::default(), None, today)).unwrap();
        assert_eq!((plain.provider, plain.model, plain.minutes_per_day, plain.finish_by), (None, None, None, None));
        assert_eq!(limits_for_minutes(Some(10)), (3, 30));
        assert_eq!(limits_for_minutes(None), (DEFAULT_NEW_PER_DAY, DEFAULT_REVIEWS_PER_DAY));
        assert_eq!(sequence_with(&["A".into()], "a"), ["[[A]]"]);
        assert_eq!(sequence_with(&["A".into()], "B"), ["[[A]]", "[[B]]"]);
    }
    #[test]
    fn paces_from_typed_amounts() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 31).unwrap();
        assert_eq!(minutes_from("", DayUnit::Minutes), Ok(None));
        assert_eq!(minutes_from(" 45 ", DayUnit::Minutes), Ok(Some(45)));
        assert_eq!(minutes_from("1,5", DayUnit::Hours), Ok(Some(90)));
        assert!(
            minutes_from("0", DayUnit::Minutes).is_err()
                && minutes_from("abc", DayUnit::Minutes).is_err()
                && minutes_from("13", DayUnit::Hours).is_err()
        );
        assert_eq!(finish_from("", LengthUnit::Weeks, today), Ok(None));
        assert_eq!(finish_from("6", LengthUnit::Weeks, today), Ok(NaiveDate::from_ymd_opt(2026, 12, 12)));
        assert_eq!(finish_from("3", LengthUnit::Months, today), Ok(NaiveDate::from_ymd_opt(2027, 1, 31)));
        assert_eq!(finish_from("10", LengthUnit::Days, today), Ok(NaiveDate::from_ymd_opt(2026, 11, 10)));
        assert!(finish_from("11", LengthUnit::Months, today).is_ok() && finish_from("130", LengthUnit::Months, today).is_err());
        assert_eq!(minutes_label(45), "45 min");
        assert_eq!(minutes_label(90), "1 h 30 min");
        assert_eq!(minutes_label(120), "2 hours");
        let six_weeks = finish_from("6", LengthUnit::Weeks, today).unwrap();
        let pace = Pace { minutes: Some(30), finish_by: six_weeks };
        assert_eq!(
            pace_summary(pace, today),
            "About 21 hours in all over 6 weeks, finishing by Saturday, December 12. Up to 10 new atoms a day."
        );
        assert_eq!(pace_summary(Pace { minutes: Some(30), finish_by: None }, today), "No end date. Up to 10 new atoms a day.");
        assert_eq!(span_label(today, NaiveDate::from_ymd_opt(2027, 1, 31).unwrap()), "about 3 months");
        assert_eq!(date_label(today, NaiveDate::from_ymd_opt(2027, 1, 31).unwrap()), "January 31, 2027");
    }

    #[test]
    fn grading_reads_and_writes_back() {
        let text = new_note("Calculus", "x", Pace::default(), None, NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
        let lesson = Lesson::parse("Learning/Calculus/Calculus.md", &text).unwrap();
        assert_eq!((lesson.mastery_threshold, lesson.grading.len()), (0.8, 0));
        let parts = [
            GradingPart { part: GradePart::Assignments, weight: 0.5, required: true },
            GradingPart { part: GradePart::Checks, weight: 0.3, required: false },
            GradingPart { part: GradePart::Capstone, weight: 0.2, required: true },
        ];
        let written = crate::props::set_raw(&text, "grading", &grading_yaml(&parts)).unwrap();
        let lesson = Lesson::parse("Learning/Calculus/Calculus.md", &written).unwrap();
        assert_eq!(lesson.grading, parts);
        assert_eq!(lesson.title, "Calculus");
    }

    #[test]
    fn made_a_while_ago_after_a_day_of_teaching() {
        let now = chrono::Utc::now();
        let mut lesson = Lesson::parse("Learning/L/L.md", "---\ntype: lesson\nstage: teaching\n---\n").unwrap();
        // Reached Teaching before `stage_since` was written: long finished.
        assert!(lesson.stage_since.is_none() && lesson.made_a_while_ago(now));
        lesson.stage_since = Some(now - chrono::Duration::hours(2));
        assert!(!lesson.made_a_while_ago(now));
        lesson.stage_since = Some(now - chrono::Duration::hours(25));
        assert!(lesson.made_a_while_ago(now));
        lesson.stage = Stage::Research;
        assert!(!lesson.made_a_while_ago(now));
        let text = "---\ntype: lesson\nstage: teaching\nstage_since: \"2026-10-30T10:00:00Z\"\n---\n";
        assert!(Lesson::parse("Learning/L/L.md", text).unwrap().stage_since.is_some());
    }
}
