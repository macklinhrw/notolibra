//! A lesson's evidence from conversation and help given outside
//! assignments: `Evidence.md` in its folder (docs/learn-course-design.md,
//! section 3, "Evidence from conversation", and section 2, "Help";
//! November 2, 2026), one line per entry, in local time, newest last.
//!
//! ```markdown
//! ---
//! type: evidence-log
//! lesson: "[[Makemore]]"
//! ---
//! # Makemore: evidence
//!
//! ## Evidence
//!
//! - 2026-11-03 18:40 · [[Index tensors with integer tensors]] · grade 1 · written · unaided · difficulty 3 · "explained why C[X] is (32, 3, 2) unprompted" · [[chat link]]
//!
//! ## Help
//!
//! - 2026-11-03 18:35 · [[Index tensors with integer tensors]] · hint · "print C[X].shape first" · [[chat link]]
//! ```
//!
//! - **An evidence entry** ([`Entry`]) counts as a written answer with the
//!   given assistance and difficulty (`crate::history`): the tutor records
//!   only what the learner produced, never agreement with its own words.
//! - **A help entry** ([`Help`]) records the kind of help given (analogy,
//!   subproblem, hint, partial model, worked example, explanation), so a
//!   skill's history can show which help preceded each later unaided
//!   success. Assignments keep their own help in their attempts
//!   (`crate::assignment`) with the same kinds.

use crate::measure::Assist;
use crate::props::{link, link_name};
use chrono::{DateTime, NaiveDateTime, TimeZone as _, Utc};
use note_model::frontmatter::json_string;

/// The note's file name in the lesson's folder.
pub const FILE: &str = "Evidence.md";

/// The kinds of help, in the tutor's default order (the adaptive-teacher
/// skill's; a hypothesis, not a ladder: Smit et al. 2025).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HelpKind {
    Analogy,
    Subproblem,
    Hint,
    PartialModel,
    WorkedExample,
    Explanation,
}

impl HelpKind {
    pub const ALL: [HelpKind; 6] =
        [HelpKind::Analogy, HelpKind::Subproblem, HelpKind::Hint, HelpKind::PartialModel, HelpKind::WorkedExample, HelpKind::Explanation];

    pub fn id(self) -> &'static str {
        match self {
            HelpKind::Analogy => "analogy",
            HelpKind::Subproblem => "subproblem",
            HelpKind::Hint => "hint",
            HelpKind::PartialModel => "partial model",
            HelpKind::WorkedExample => "worked example",
            HelpKind::Explanation => "explanation",
        }
    }

    /// The kind a label names: the known kind that appears first in it
    /// (`hint 2 (smaller subproblem)` is a hint).
    pub fn parse(label: &str) -> Option<HelpKind> {
        let label = label.to_lowercase().replace(['-', '_'], " ");
        HelpKind::ALL.into_iter().filter_map(|k| label.find(k.id()).map(|at| (at, k))).min_by_key(|(at, _)| *at).map(|(_, k)| k)
    }

    /// The assistance it makes an answer: hint-like help leaves it hinted;
    /// a worked example or an explanation of the solution makes it
    /// post-explanation.
    pub fn assist(self) -> Assist {
        match self {
            HelpKind::WorkedExample | HelpKind::Explanation => Assist::PostExplanation,
            _ => Assist::Hinted,
        }
    }
}

/// Help given: in `Evidence.md` (on a skill), or in an assignment attempt
/// (on a part).
#[derive(Clone, Debug, PartialEq)]
pub struct Help {
    pub when: Option<DateTime<Utc>>,
    /// The skill it was about (`Evidence.md`).
    pub skill: Option<String>,
    /// The assignment part it was on (an attempt's `#### Help`), from 1.
    pub part: Option<usize>,
    pub kind: HelpKind,
    /// The kind as written (`hint 2 (smaller subproblem)`).
    pub label: String,
    pub text: String,
    /// Where it was given (a chat link), if recorded.
    pub link: Option<String>,
}

/// An evidence entry: something the learner produced in conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub when: Option<DateTime<Utc>>,
    pub skill: String,
    /// 0 to 1.
    pub grade: f32,
    /// What it was (`written`, `code`, `explanation`, `prediction`, …).
    pub kind: String,
    pub assist: Assist,
    /// 1 to 5.
    pub difficulty: u8,
    pub note: String,
    pub link: Option<String>,
}

/// `Evidence.md`, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Log {
    pub entries: Vec<Entry>,
    pub help: Vec<Help>,
}

/// Its path: `<lesson folder>/Evidence.md`.
pub fn path(lesson_folder: &str) -> String {
    format!("{}/{FILE}", lesson_folder.trim_end_matches('/'))
}

/// A time as the note writes it (local), read as UTC.
fn time(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    let local = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M")
        .ok()
        .or_else(|| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(12, 0, 0)))?;
    chrono::Local.from_local_datetime(&local).earliest().map(|t| t.with_timezone(&Utc))
}

/// A quoted text's inside (JSON escapes read), or the text itself.
fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        serde_unquote(text).unwrap_or_else(|| text[1..text.len() - 1].to_owned())
    } else {
        text.to_owned()
    }
}

fn serde_unquote(text: &str) -> Option<String> {
    // The note writes JSON strings (`json_string`); read them back the same way.
    let mut out = String::new();
    let mut chars = text[1..text.len() - 1].chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'u' => out.push(char::from_u32(u32::from_str_radix(&chars.by_ref().take(4).collect::<String>(), 16).ok()?)?),
            other => out.push(other),
        }
    }
    Some(out)
}

/// A line's parts: `- a · b · "c · d"` → `a`, `b`, `"c · d"` (quotes keep
/// their separators).
pub(crate) fn parts(line: &str) -> Vec<String> {
    let line = line.trim().trim_start_matches("- ").trim();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in line.chars() {
        if quoted {
            current.push(c);
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => quoted = false,
                _ => escaped = false,
            }
            continue;
        }
        if c == '"' {
            quoted = true;
            current.push(c);
        } else if c == '·' {
            out.push(current.trim().to_owned());
            current.clear();
        } else {
            current.push(c);
        }
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_owned());
    }
    out
}

/// Reads `Evidence.md`. Lines are told apart by shape: one with a `grade`
/// is evidence, one with a help kind is help, wherever they are.
pub fn parse(content: &str) -> Log {
    let mut log = Log::default();
    for line in crate::props::body(content).lines().filter(|l| l.trim_start().starts_with("- ")) {
        let parts = parts(line);
        if parts.len() < 3 || !parts[1].starts_with("[[") {
            continue;
        }
        let when = time(&parts[0]);
        let skill = link_name(&parts[1]);
        let rest = &parts[2..];
        let link_at = rest.iter().rposition(|p| p.starts_with("[[") && p.ends_with("]]"));
        let chat = link_at.map(|i| rest[i].clone());
        let rest: Vec<&String> = rest.iter().enumerate().filter(|(i, _)| Some(*i) != link_at).map(|(_, p)| p).collect();
        if let Some(grade) = rest.iter().find_map(|p| p.strip_prefix("grade ").and_then(|g| g.trim().parse::<f32>().ok())) {
            let mut entry = Entry {
                when,
                skill,
                grade: grade.clamp(0., 1.),
                kind: "written".into(),
                assist: Assist::Unaided,
                difficulty: 3,
                note: String::new(),
                link: chat,
            };
            for part in rest.iter().filter(|p| !p.starts_with("grade ")) {
                if let Some(d) = part.strip_prefix("difficulty ").and_then(|d| d.trim().parse::<u8>().ok()) {
                    entry.difficulty = d.clamp(1, 5);
                } else if let Some(assist) = Assist::parse(part) {
                    entry.assist = assist;
                } else if part.starts_with('"') {
                    entry.note = unquote(part);
                } else {
                    entry.kind = part.to_string();
                }
            }
            log.entries.push(entry);
        } else if let Some(kind) = rest.first().and_then(|k| HelpKind::parse(k)) {
            let text = rest.iter().skip(1).map(|p| unquote(p)).collect::<Vec<_>>().join(" · ");
            log.help.push(Help { when, skill: Some(skill), part: None, kind, label: rest[0].to_string(), text, link: chat });
        }
    }
    log
}

/// An evidence entry's line.
pub fn entry_line(at: NaiveDateTime, entry: &Entry) -> String {
    let grade = (entry.grade.clamp(0., 1.) * 1000.).round() / 1000.;
    let mut out = format!(
        "- {} · {} · grade {grade} · {} · {} · difficulty {}",
        at.format("%Y-%m-%d %H:%M"),
        link(&entry.skill),
        entry.kind.trim(),
        entry.assist.id(),
        entry.difficulty.clamp(1, 5)
    );
    if !entry.note.trim().is_empty() {
        out.push_str(&format!(" · {}", json_string(entry.note.trim())));
    }
    if let Some(chat) = entry.link.as_deref().filter(|l| !l.trim().is_empty()) {
        out.push_str(&format!(" · {}", if chat.starts_with("[[") { chat.to_owned() } else { link(chat) }));
    }
    out
}

/// A help entry's line (on a skill).
pub fn help_line(at: NaiveDateTime, skill: &str, label: &str, text: &str, chat: Option<&str>) -> String {
    let mut out = format!("- {} · {} · {} · {}", at.format("%Y-%m-%d %H:%M"), link(skill), label.trim(), json_string(text.trim()));
    if let Some(chat) = chat.filter(|l| !l.trim().is_empty()) {
        out.push_str(&format!(" · {}", if chat.starts_with("[[") { chat.to_owned() } else { link(chat) }));
    }
    out
}

/// `Evidence.md` with `line` added at the end of its `section` (`Evidence`
/// or `Help`), made when there was none.
fn append(log: Option<&str>, lesson: &str, section: &str, line: &str) -> String {
    let mut text = match log {
        Some(text) if !text.trim().is_empty() => text.to_owned(),
        _ => format!(
            "---\ntype: evidence-log\nlesson: {}\n---\n# {lesson}: evidence\n\n## Evidence\n\n## Help\n",
            json_string(&link(lesson))
        ),
    };
    let heading = format!("## {section}");
    let Some(start) = text
        .lines()
        .scan(0, |at, l| {
            let here = *at;
            *at += l.len() + 1;
            Some((here, l))
        })
        .find(|(_, l)| l.trim() == heading)
        .map(|(at, _)| at)
    else {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        return format!("{text}\n{heading}\n\n{line}\n");
    };
    let after = start + heading.len();
    let end = text[after..].find("\n## ").map_or(text.len(), |n| after + n + 1);
    let head = text[..end].trim_end_matches('\n');
    let sep = if head.ends_with(&heading) { "\n\n" } else { "\n" };
    let tail = &text[end..];
    format!("{head}{sep}{line}\n{}{tail}", if tail.is_empty() { "" } else { "\n" })
}

/// `Evidence.md` with an evidence entry added.
pub fn append_entry(log: Option<&str>, lesson: &str, line: &str) -> String {
    append(log, lesson, "Evidence", line)
}

/// `Evidence.md` with a help entry added.
pub fn append_help(log: Option<&str>, lesson: &str, line: &str) -> String {
    append(log, lesson, "Help", line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_and_help_append_and_read_back() {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 11, 3).unwrap().and_hms_opt(18, 40, 0).unwrap();
        let entry = Entry {
            when: None,
            skill: "Index tensors".into(),
            grade: 1.,
            kind: "written".into(),
            assist: Assist::Unaided,
            difficulty: 3,
            note: "explained why C[X] is (32, 3, 2) · unprompted".into(),
            link: Some("[[Chat 1]]".into()),
        };
        let line = entry_line(at, &entry);
        assert_eq!(
            line,
            "- 2026-11-03 18:40 · [[Index tensors]] · grade 1 · written · unaided · difficulty 3 · \"explained why C[X] is (32, 3, 2) · unprompted\" · [[Chat 1]]"
        );
        let log = append_entry(None, "Makemore", &line);
        let help =
            help_line(at - chrono::Duration::minutes(5), "Index tensors", "hint 2 (smaller subproblem)", "print C[X].shape first", None);
        let log = append_help(Some(&log), "Makemore", &help);
        let second = Entry {
            grade: 0.5,
            kind: "code".into(),
            assist: Assist::Hinted,
            difficulty: 4,
            note: String::new(),
            link: None,
            ..entry.clone()
        };
        let log = append_entry(Some(&log), "Makemore", &entry_line(at + chrono::Duration::hours(1), &second));
        assert!(
            log.starts_with(
                "---\ntype: evidence-log\nlesson: \"[[Makemore]]\"\n---\n# Makemore: evidence\n\n## Evidence\n\n- 2026-11-03 18:40"
            ),
            "{log}"
        );
        assert!(log.contains("unprompted\" · [[Chat 1]]\n- 2026-11-03 19:40 · [[Index tensors]] · grade 0.5 · code · hinted · difficulty 4\n\n## Help\n\n- 2026-11-03 18:35"), "{log}");
        let read = parse(&log);
        assert_eq!(read.entries.len(), 2);
        let first = &read.entries[0];
        assert_eq!(
            (
                first.skill.as_str(),
                first.grade,
                first.kind.as_str(),
                first.assist,
                first.difficulty,
                first.note.as_str(),
                first.link.as_deref()
            ),
            ("Index tensors", 1., "written", Assist::Unaided, 3, "explained why C[X] is (32, 3, 2) · unprompted", Some("[[Chat 1]]"))
        );
        assert!(first.when.is_some());
        assert_eq!((read.entries[1].assist, read.entries[1].difficulty, read.entries[1].kind.as_str()), (Assist::Hinted, 4, "code"));
        assert_eq!(read.help.len(), 1);
        assert_eq!(
            (read.help[0].kind, read.help[0].text.as_str(), read.help[0].skill.as_deref()),
            (HelpKind::Hint, "print C[X].shape first", Some("Index tensors"))
        );
        assert!(read.help[0].when < first.when);
    }

    #[test]
    fn help_kinds() {
        assert_eq!(HelpKind::parse("hint 2 (smaller subproblem)"), Some(HelpKind::Hint));
        assert_eq!(HelpKind::parse("Worked example"), Some(HelpKind::WorkedExample));
        assert_eq!(HelpKind::parse("partial-model"), Some(HelpKind::PartialModel));
        assert_eq!(HelpKind::parse("a nudge"), None);
        assert_eq!(HelpKind::Analogy.assist(), Assist::Hinted);
        assert_eq!(HelpKind::Explanation.assist(), Assist::PostExplanation);
    }
}
