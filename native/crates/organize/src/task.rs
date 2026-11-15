//! One Markdown task line, ported from `src/tasks/model.ts`:
//! `- [ ] Title #label ⏰ 14:00 ⏱ 30m 🔼 🔁 every week 📅 2026-09-27 🆔 abc123`.
//! Dates, recurrence, priority, completion and ids use the Obsidian Tasks
//! emoji syntax; ⏰ (time of day) and ⏱ (duration) extend it. Edits splice
//! individual fields, so the rest of a hand-written line is left alone.

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use std::sync::OnceLock;

/// Todoist's p1 (highest) to p4 (no priority).
pub type Priority = u8;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskLine {
    pub indent: String,
    pub marker: String,
    pub completed: bool,
    /// The line's own text without metadata; tags and links stay.
    pub title: String,
    pub labels: Vec<String>,
    /// YYYY-MM-DD: the day the task is planned for.
    pub date: Option<String>,
    /// HH:MM, 24-hour.
    pub time: Option<String>,
    /// Minutes.
    pub duration: Option<u32>,
    /// The recurrence text after 🔁.
    pub recurrence: Option<String>,
    pub priority: Priority,
    /// YYYY-MM-DD the task was completed (✅).
    pub done: Option<String>,
    /// The stable 🆔.
    pub id: Option<String>,
    /// The block this task is placed in (🧱): one day's occurrence of a
    /// timed routine.
    pub block: Option<BlockSlot>,
}

/// One day's occurrence of a routine that a task is placed in, written
/// `🧱 <routine id> <YYYY-MM-DD>` (docs/tasks-sync-contract.md → Placement).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BlockSlot {
    /// The routine's 🆔.
    pub routine: String,
    /// The occurrence's own date (the ledger's key for it).
    pub day: String,
}

impl BlockSlot {
    pub fn new(routine: &str, day: &str) -> BlockSlot {
        BlockSlot { routine: routine.to_owned(), day: day.to_owned() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Priority,
    Block,
    Recurrence,
    Date,
    Time,
    Duration,
    Done,
    Id,
    Other,
}

#[derive(Clone, Debug)]
struct Token {
    field: Field,
    from: usize,
    to: usize,
    value: String,
}

/// Every metadata sign ends the free text of a recurrence rule.
const SIGNS: &str = "🔺⏫🔼🔽⏬🔁📅⏳🛫✅➕❌⏰⏱🆔⛔🧱";
/// A task id's characters: the Obsidian Tasks plugin's letters, digits, `-`
/// and `_`, plus `:` and `.` from Macklin Life ids.
const ID: &str = "[A-Za-z0-9_](?:[A-Za-z0-9_:.-]{0,62}[A-Za-z0-9_-])?";

fn plain(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
}

/// `taskIdPattern`.
pub fn is_task_id(value: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    plain(&R, &format!("^{ID}$")).is_match(value)
}

fn task_pattern() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    plain(&R, r"^(\s*)([-*+]|[0-9]+[.)])\s+\[([^\]])\]\s?(.*)$")
}

fn block_id() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    plain(&R, r"\s\^[A-Za-z0-9-]+\s*$")
}

fn token_patterns() -> &'static [(Field, FancyRegex)] {
    static R: OnceLock<Vec<(Field, FancyRegex)>> = OnceLock::new();
    R.get_or_init(|| {
        let vs = "\u{FE0F}?";
        let build = |pattern: String| FancyRegex::new(&pattern).expect("a valid token pattern");
        vec![
            (Field::Priority, build(format!("(🔺|⏫|🔼|🔽|⏬){vs}"))),
            (Field::Recurrence, build(format!(r"🔁{vs}\s*([^{SIGNS}\n]*?)(?=\s*(?:[{SIGNS}]|\s#[^\s#]|\s\^[A-Za-z0-9_-]+\s*$|$))"))),
            (Field::Date, build(format!(r"📅{vs}\s*([0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}})"))),
            (Field::Time, build(format!(r"⏰{vs}\s*([0-9]{{1,2}}:[0-9]{{2}})"))),
            (Field::Duration, build(format!(r"⏱{vs}\s*([0-9]+h(?:\s?[0-9]+m)?|[0-9]+m)"))),
            (Field::Block, build(format!(r"🧱{vs}\s*({ID}\s+[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}})"))),
            (Field::Done, build(format!(r"✅{vs}\s*([0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}})"))),
            (Field::Id, build(format!(r"🆔{vs}\s*({ID})"))),
            // Other Tasks plugin fields stay out of titles, kept as written.
            (Field::Other, build(format!(r"(?:⏳|🛫|➕|❌){vs}\s*[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}"))),
            (Field::Other, build(format!(r"⛔{vs}\s*{ID}(?:\s*,\s*{ID})*"))),
        ]
    })
}

pub fn is_task_line(line: &str) -> bool {
    task_pattern().is_match(line)
}

fn tokens(text: &str) -> Vec<Token> {
    let mut found: Vec<Token> = Vec::new();
    for (field, pattern) in token_patterns() {
        for captures in pattern.captures_iter(text).flatten() {
            let whole = captures.get(0).expect("a match");
            let (from, to) = (whole.start(), whole.end());
            if found.iter().any(|token| from < token.to && token.from < to) {
                continue;
            }
            let value = captures.get(1).map_or("", |m| m.as_str()).trim().to_owned();
            found.push(Token { field: *field, from, to, value });
        }
    }
    found.sort_by_key(|token| token.from);
    found
}

/// `parseDuration`: `1h30m`, `45m`, `2h`; at most a day.
pub fn parse_duration(value: &str) -> Option<u32> {
    static R: OnceLock<Regex> = OnceLock::new();
    let captures = plain(&R, r"^(?:([0-9]+)h)?\s?(?:([0-9]+)m)?$").captures(value.trim())?;
    let hours = captures.get(1).map(|m| m.as_str());
    let minutes = captures.get(2).map(|m| m.as_str());
    if hours.is_none() && minutes.is_none() {
        return None;
    }
    let total = hours.map_or(0, |h| h.parse::<u64>().unwrap_or(u64::MAX / 2)) * 60
        + minutes.map_or(0, |m| m.parse::<u64>().unwrap_or(u64::MAX / 2));
    (total > 0 && total <= 24 * 60).then_some(total as u32)
}

/// `formatDuration`: `1h30m`, `45m`.
pub fn format_duration(minutes: u32) -> String {
    let (hours, rest) = (minutes / 60, minutes % 60);
    if hours > 0 { if rest > 0 { format!("{hours}h{rest}m") } else { format!("{hours}h") } } else { format!("{rest}m") }
}

fn valid_time(value: &str) -> Option<String> {
    let (h, m) = value.split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (hours, minutes): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (hours < 24 && minutes < 60).then(|| format!("{hours:02}:{m}"))
}

/// `labelsIn`: tags as the editor recognises them, not purely numeric,
/// trailing `/` and `-` dropped, each once ignoring case.
pub fn labels_in(text: &str) -> Vec<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    let mut labels: Vec<String> = Vec::new();
    for captures in plain(&R, r"(^|[\s(])#([\p{L}\p{N}_\-/]+)").captures_iter(text) {
        let tag = captures[2].trim_end_matches(['/', '-']);
        if tag.is_empty() || tag.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if !labels.iter().any(|label| label.to_lowercase() == tag.to_lowercase()) {
            labels.push(tag.to_owned());
        }
    }
    labels
}

fn priority_of(mark: &str) -> Priority {
    match mark.trim_end_matches('\u{FE0F}') {
        "🔺" => 1,
        "⏫" => 2,
        "🔼" => 3,
        _ => 4,
    }
}

pub fn parse_task_line(line: &str) -> Option<TaskLine> {
    let captures = task_pattern().captures(line)?;
    let rest = &captures[4];
    let body = match block_id().find(rest) {
        Some(found) => &rest[..found.start()],
        None => rest,
    };
    let found = tokens(body);
    let mut task = TaskLine {
        indent: captures[1].to_owned(),
        marker: captures[2].to_owned(),
        completed: &captures[3] != " ",
        priority: 4,
        ..TaskLine::default()
    };
    for token in &found {
        match token.field {
            Field::Priority => {
                if task.priority == 4 {
                    task.priority = priority_of(&body[token.from..token.to]);
                }
            }
            Field::Recurrence => {
                if !token.value.is_empty() {
                    task.recurrence = Some(token.value.clone());
                }
            }
            Field::Date => task.date = Some(token.value.clone()),
            Field::Time => task.time = valid_time(&token.value),
            Field::Duration => task.duration = parse_duration(&token.value),
            Field::Block => {
                if task.block.is_none()
                    && let Some((routine, day)) = token.value.split_once(char::is_whitespace)
                {
                    task.block = Some(BlockSlot::new(routine.trim(), day.trim()));
                }
            }
            Field::Done => task.done = Some(token.value.clone()),
            Field::Id => {
                if task.id.is_none() {
                    task.id = Some(token.value.clone());
                }
            }
            Field::Other => {}
        }
    }
    let mut title = String::new();
    let mut at = 0;
    for token in &found {
        title.push_str(&body[at..token.from]);
        at = token.to;
    }
    title.push_str(&body[at..]);
    task.title = collapse(&title);
    task.labels = labels_in(&task.title);
    Some(task)
}

/// `\s+` to one space, trimmed.
pub fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `displayTitle`: the title with trailing tags removed, which rows show as
/// label chips instead.
pub fn display_title(title: &str) -> String {
    static R: OnceLock<Regex> = OnceLock::new();
    let stripped = plain(&R, r"(?:\s+#[\p{L}\p{N}_\-/]+)+\s*$").replace(title, "");
    let trimmed = stripped.trim();
    if trimmed.is_empty() { title.to_owned() } else { trimmed.to_owned() }
}

const ORDER: [Field; 8] =
    [Field::Time, Field::Duration, Field::Block, Field::Priority, Field::Recurrence, Field::Date, Field::Done, Field::Id];

fn rank(field: Field) -> f32 {
    if field == Field::Other {
        // Between the recurrence and the date, as Obsidian Tasks writes them.
        return 5. - 0.5;
    }
    ORDER.iter().position(|f| *f == field).unwrap_or(0) as f32
}

/// A patch to a task line. `None` leaves a field as it is; `Some(None)`
/// removes it (a field set to `undefined` in the TypeScript patch).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TaskPatch {
    #[serde(default, with = "crate::proposal::double_option", skip_serializing_if = "Option::is_none")]
    pub date: Option<Option<String>>,
    #[serde(default, with = "crate::proposal::double_option", skip_serializing_if = "Option::is_none")]
    pub time: Option<Option<String>>,
    #[serde(default, with = "crate::proposal::double_option", skip_serializing_if = "Option::is_none")]
    pub duration: Option<Option<u32>>,
    #[serde(default, with = "crate::proposal::double_option", skip_serializing_if = "Option::is_none")]
    pub recurrence: Option<Option<String>>,
    /// Priority 4 removes the mark.
    pub priority: Option<Priority>,
    #[serde(default, with = "crate::proposal::double_option", skip_serializing_if = "Option::is_none")]
    pub done: Option<Option<String>>,
    #[serde(default, with = "crate::proposal::double_option", skip_serializing_if = "Option::is_none")]
    pub id: Option<Option<String>>,
    /// The block the task is placed in (🧱).
    #[serde(default, with = "crate::proposal::double_option", skip_serializing_if = "Option::is_none")]
    pub block: Option<Option<BlockSlot>>,
    pub completed: Option<bool>,
    pub title: Option<String>,
}

impl TaskPatch {
    pub fn is_empty(&self) -> bool {
        *self == TaskPatch::default()
    }

    /// A schedule change: date, time, duration and repeat, each set or removed.
    pub fn schedule(date: Option<String>, time: Option<String>, duration: Option<u32>, recurrence: Option<String>) -> TaskPatch {
        TaskPatch { date: Some(date), time: Some(time), duration: Some(duration), recurrence: Some(recurrence), ..TaskPatch::default() }
    }

    fn token(&self, field: Field) -> Option<Option<String>> {
        Some(match field {
            Field::Priority => priority_emoji(self.priority?),
            Field::Recurrence => self.recurrence.clone()?.map(|v| format!("🔁 {v}")),
            Field::Date => self.date.clone()?.map(|v| format!("📅 {v}")),
            Field::Time => self.time.clone()?.map(|v| format!("⏰ {v}")),
            Field::Duration => self.duration?.map(|v| format!("⏱ {}", format_duration(v))),
            Field::Block => self.block.clone()?.map(|b| format!("🧱 {} {}", b.routine, b.day)),
            Field::Done => self.done.clone()?.map(|v| format!("✅ {v}")),
            Field::Id => self.id.clone()?.map(|v| format!("🆔 {v}")),
            Field::Other => return None,
        })
    }
}

fn priority_emoji(priority: Priority) -> Option<String> {
    match priority {
        1 => Some("🔺".into()),
        2 => Some("⏫".into()),
        3 => Some("🔼".into()),
        _ => None,
    }
}

/// `updateTaskLine`: applies a patch, replacing existing tokens in place and
/// writing new ones in the Tasks plugin's order.
pub fn update_task_line(line: &str, patch: &TaskPatch) -> String {
    let Some(captures) = task_pattern().captures(line) else { return line.to_owned() };
    let (indent, marker, status, rest) = (&captures[1], &captures[2], &captures[3], &captures[4]);
    let (mut body, id) = match block_id().find(rest) {
        Some(found) => (rest[..found.start()].to_owned(), rest[found.start()..].to_owned()),
        None => (rest.to_owned(), String::new()),
    };
    let next_status = match patch.completed {
        None => status.to_owned(),
        Some(true) => "x".into(),
        Some(false) => " ".into(),
    };
    if let Some(title) = &patch.title {
        // A new title keeps the existing metadata, written after it.
        let kept: Vec<String> = tokens(&body).iter().map(|t| body[t.from..t.to].to_owned()).collect();
        let kept = kept.join(" ");
        body = [title.trim(), kept.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
    }
    for field in ORDER {
        let Some(replacement) = patch.token(field) else { continue };
        let existing: Vec<Token> = tokens(&body).into_iter().filter(|t| t.field == field).collect();
        if !existing.is_empty() {
            // Replace the first occurrence and drop duplicates, removing one adjacent space each.
            for (index, item) in existing.iter().enumerate().rev() {
                let text = if index == 0 { replacement.clone().unwrap_or_default() } else { String::new() };
                let from =
                    if text.is_empty() && item.from > 0 && body.as_bytes()[item.from - 1] == b' ' { item.from - 1 } else { item.from };
                body = format!("{}{}{}", &body[..from], text, &body[item.to..]);
            }
        } else if let Some(replacement) = replacement {
            // Before the first field that belongs after this one, else at the end.
            let later = tokens(&body).into_iter().find(|t| rank(t.field) > rank(field));
            body = match later {
                Some(later) => format!("{}{replacement} {}", &body[..later.from], &body[later.from..]),
                None => format!("{} {replacement}", body.trim_end()),
            };
        }
    }
    format!("{indent}{marker} [{next_status}] {}{id}", body.trim_end())
}

/// A new task (`NewTask`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct NewTask {
    pub title: String,
    pub labels: Vec<String>,
    pub date: Option<String>,
    pub time: Option<String>,
    pub duration: Option<u32>,
    pub recurrence: Option<String>,
    pub priority: Priority,
    pub done: Option<String>,
    pub id: Option<String>,
    pub block: Option<BlockSlot>,
}

impl NewTask {
    pub fn titled(title: &str) -> NewTask {
        NewTask { title: title.to_owned(), priority: 4, ..NewTask::default() }
    }
}

/// `formatTaskLine`: labels become tags after the title.
pub fn format_task_line(task: &NewTask, indent: &str) -> String {
    let present: Vec<String> = labels_in(&task.title).iter().map(|l| l.to_lowercase()).collect();
    let mut title = task.title.trim().to_owned();
    for label in &task.labels {
        if !present.contains(&label.to_lowercase()) {
            title.push_str(&format!(" #{label}"));
        }
    }
    let patch = TaskPatch {
        time: Some(task.time.clone()),
        duration: Some(task.duration),
        priority: Some(if task.priority == 0 { 4 } else { task.priority }),
        recurrence: Some(task.recurrence.clone()),
        date: Some(task.date.clone()),
        done: Some(task.done.clone()),
        id: Some(task.id.clone()),
        block: Some(task.block.clone()),
        ..TaskPatch::default()
    };
    let mut parts = vec![title];
    for field in ORDER {
        if let Some(Some(token)) = patch.token(field) {
            parts.push(token);
        }
    }
    format!("{indent}- [{}] {}", if task.done.is_some() { "x" } else { " " }, parts.join(" "))
}

/// `cleanLabel`: tags are page names; labels must be valid single tags.
pub fn clean_label(value: &str) -> String {
    note_model::quick_add::clean_label(value)
}

/// `withLabel` (`src/tasks/format.ts`): adds or removes a `#label` in a title.
pub fn with_label(title: &str, label: &str, add: bool) -> String {
    let escaped = regex::escape(label);
    let pattern = FancyRegex::new(&format!(r"(?i)(^|\s)#{escaped}(?=$|[\s),.;:!?])")).expect("a valid label pattern");
    if !add {
        let removed = pattern.replace_all(title, "");
        return collapse(&removed);
    }
    if pattern.is_match(title).unwrap_or(false) { title.to_owned() } else { format!("{} #{label}", title.trim()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch() -> TaskPatch {
        TaskPatch::default()
    }

    // tests/tasks.test.ts › task lines
    #[test]
    fn reads_fields_time_duration_and_labels() {
        let task = parse_task_line(
            "- [ ] Call [[Mom]] about #family plans #calls ⏫ 🔁 every week on Sunday 📅 2026-09-27 ⏰ 9:30 ⏱ 1h30m ^abc-1",
        )
        .unwrap();
        assert!(!task.completed);
        assert_eq!(task.priority, 2);
        assert_eq!(task.recurrence.as_deref(), Some("every week on Sunday"));
        assert_eq!(task.date.as_deref(), Some("2026-09-27"));
        assert_eq!(task.time.as_deref(), Some("09:30"));
        assert_eq!(task.duration, Some(90));
        assert_eq!(task.title, "Call [[Mom]] about #family plans #calls");
        assert_eq!(task.labels, ["family", "calls"]);
        assert_eq!(display_title(&task.title), "Call [[Mom]] about #family plans");
        let done = parse_task_line("\t* [x] Done ✅ 2026-09-20").unwrap();
        assert_eq!(
            (done.indent.as_str(), done.marker.as_str(), done.completed, done.done.as_deref(), done.title.as_str(), done.priority),
            ("\t", "*", true, Some("2026-09-20"), "Done", 4)
        );
        assert!(parse_task_line("- plain bullet").is_none());
        let issue = parse_task_line("- [ ] Issue #42 ➕ 2026-09-01").unwrap();
        assert_eq!((issue.title.as_str(), issue.labels.len()), ("Issue #42", 0));
    }

    #[test]
    fn edits_fields_in_place() {
        let line = "  - [ ] Write **draft** 📅 2026-09-27 #writing ^id1";
        assert_eq!(
            update_task_line(line, &TaskPatch { date: Some(Some("2026-09-28".into())), ..patch() }),
            "  - [ ] Write **draft** 📅 2026-09-28 #writing ^id1"
        );
        assert_eq!(update_task_line(line, &TaskPatch { date: Some(None), ..patch() }), "  - [ ] Write **draft** #writing ^id1");
        assert_eq!(
            update_task_line(line, &TaskPatch { time: Some(Some("14:00".into())), duration: Some(Some(45)), priority: Some(1), ..patch() }),
            "  - [ ] Write **draft** ⏰ 14:00 ⏱ 45m 🔺 📅 2026-09-27 #writing ^id1"
        );
        assert_eq!(
            update_task_line(
                "- [ ] Plan",
                &TaskPatch { date: Some(Some("2026-09-27".into())), time: Some(Some("08:30".into())), ..patch() }
            ),
            "- [ ] Plan ⏰ 08:30 📅 2026-09-27"
        );
        assert_eq!(
            update_task_line(line, &TaskPatch { completed: Some(true), done: Some(Some("2026-09-26".into())), ..patch() }),
            "  - [x] Write **draft** 📅 2026-09-27 #writing ✅ 2026-09-26 ^id1"
        );
        assert_eq!(
            update_task_line(line, &TaskPatch { title: Some("Edit draft".into()), ..patch() }),
            "  - [ ] Edit draft 📅 2026-09-27 ^id1"
        );
    }

    #[test]
    fn formats_new_tasks() {
        let task = NewTask {
            title: "Buy milk".into(),
            labels: vec!["errands".into()],
            priority: 3,
            date: Some("2026-09-27".into()),
            time: Some("08:00".into()),
            duration: Some(15),
            recurrence: Some("every week".into()),
            ..NewTask::default()
        };
        assert_eq!(format_task_line(&task, ""), "- [ ] Buy milk #errands ⏰ 08:00 ⏱ 15m 🔼 🔁 every week 📅 2026-09-27");
        let round = parse_task_line(&format_task_line(
            &NewTask {
                title: "Buy milk".into(),
                labels: vec!["errands".into()],
                priority: 1,
                recurrence: Some("every weekday".into()),
                ..NewTask::default()
            },
            "",
        ))
        .unwrap();
        assert_eq!(
            (round.title.as_str(), round.priority, round.recurrence.as_deref(), round.labels.clone()),
            ("Buy milk #errands", 1, Some("every weekday"), vec!["errands".to_owned()])
        );
    }

    // tests/task-occurrences.test.ts › task ids
    #[test]
    fn reads_and_writes_ids() {
        let task = parse_task_line("- [ ] Shower ⏰ 07:30 📅 2026-10-05 🆔 abc123").unwrap();
        assert_eq!((task.title.as_str(), task.id.as_deref(), task.date.as_deref()), ("Shower", Some("abc123"), Some("2026-10-05")));
        assert_eq!(parse_task_line("- [ ] Migrated 🆔 schedule-task:42.a").unwrap().id.as_deref(), Some("schedule-task:42.a"));
        let blocked = parse_task_line("- [ ] Blocked ⛔ abc123,def456 🆔 xyz789").unwrap();
        assert_eq!((blocked.title.as_str(), blocked.id.as_deref()), ("Blocked", Some("xyz789")));
        assert_eq!(
            update_task_line("- [ ] Plan 📅 2026-10-05", &TaskPatch { id: Some(Some("abc123".into())), ..patch() }),
            "- [ ] Plan 📅 2026-10-05 🆔 abc123"
        );
        assert_eq!(
            update_task_line(
                "- [ ] Plan 🆔 abc123",
                &TaskPatch { completed: Some(true), done: Some(Some("2026-10-05".into())), ..patch() }
            ),
            "- [x] Plan ✅ 2026-10-05 🆔 abc123"
        );
        assert_eq!(
            format_task_line(
                &NewTask {
                    title: "New".into(),
                    id: Some("abc123".into()),
                    date: Some("2026-10-05".into()),
                    priority: 4,
                    ..NewTask::default()
                },
                ""
            ),
            "- [ ] New 📅 2026-10-05 🆔 abc123"
        );
    }

    // The placement field (🧱, November 5, 2026).
    #[test]
    fn reads_and_writes_a_placement_in_a_block() {
        let line = "- [ ] Network Delay Time #interview ⏱ 30m 🧱 ivprep 2026-11-05 ⏫ 📅 2026-11-05 🆔 net743";
        let task = parse_task_line(line).unwrap();
        assert_eq!(task.block, Some(BlockSlot::new("ivprep", "2026-11-05")));
        assert_eq!(
            (task.title.as_str(), task.duration, task.priority, task.date.as_deref(), task.id.as_deref()),
            ("Network Delay Time #interview", Some(30), 2, Some("2026-11-05"), Some("net743"))
        );
        // Written after ⏰/⏱, before the Tasks plugin's fields.
        let placed = update_task_line(
            "- [ ] Write up #graphs ⏱ 10m 🔼 📅 2026-11-05 🆔 wr1",
            &TaskPatch { block: Some(Some(BlockSlot::new("ivprep", "2026-11-05"))), ..patch() },
        );
        assert_eq!(placed, "- [ ] Write up #graphs ⏱ 10m 🧱 ivprep 2026-11-05 🔼 📅 2026-11-05 🆔 wr1");
        assert_eq!(
            update_task_line("- [ ] Plain 📅 2026-11-05", &TaskPatch { block: Some(Some(BlockSlot::new("a1", "2026-11-05"))), ..patch() }),
            "- [ ] Plain 🧱 a1 2026-11-05 📅 2026-11-05"
        );
        // Moved to another block in place, then removed; the rest of a hand-written line stays.
        let hand = "- [ ] Read  **chapter 3**  🧱 work3 2026-11-05 #reading ^blk";
        assert_eq!(
            update_task_line(hand, &TaskPatch { block: Some(Some(BlockSlot::new("work4", "2026-11-06"))), ..patch() }),
            "- [ ] Read  **chapter 3**  🧱 work4 2026-11-06 #reading ^blk"
        );
        assert_eq!(update_task_line(hand, &TaskPatch { block: Some(None), ..patch() }), "- [ ] Read  **chapter 3**  #reading ^blk");
        // Other edits keep it.
        let done = update_task_line(line, &TaskPatch { completed: Some(true), done: Some(Some("2026-11-05".into())), ..patch() });
        assert_eq!(parse_task_line(&done).unwrap().block, Some(BlockSlot::new("ivprep", "2026-11-05")));
        assert_eq!(
            parse_task_line(&update_task_line(line, &TaskPatch { title: Some("Dijkstra".into()), ..patch() })).unwrap().block,
            Some(BlockSlot::new("ivprep", "2026-11-05"))
        );
        // A recurrence's free text ends at it.
        assert_eq!(parse_task_line("- [ ] R 🔁 every day 🧱 a 2026-11-05").unwrap().recurrence.as_deref(), Some("every day"));
        // A new line round-trips.
        let new = NewTask {
            title: "Fill".into(),
            block: Some(BlockSlot::new("r1", "2026-11-05")),
            date: Some("2026-11-05".into()),
            duration: Some(25),
            priority: 4,
            ..NewTask::default()
        };
        assert_eq!(format_task_line(&new, ""), "- [ ] Fill ⏱ 25m 🧱 r1 2026-11-05 📅 2026-11-05");
        assert_eq!(parse_task_line(&format_task_line(&new, "")).unwrap().block, new.block);
        // A malformed one stays in the title rather than being dropped.
        assert_eq!(parse_task_line("- [ ] Odd 🧱 nodate").unwrap().block, None);
    }

    #[test]
    fn labels_and_durations() {
        assert_eq!(with_label("Call mom", "family", true), "Call mom #family");
        assert_eq!(with_label("Call mom #family", "Family", true), "Call mom #family");
        assert_eq!(with_label("Call #family mom", "family", false), "Call mom");
        assert_eq!(parse_duration("1h 30m"), Some(90));
        assert_eq!(parse_duration("25h"), None);
        assert_eq!(format_duration(90), "1h30m");
        assert_eq!(format_duration(60), "1h");
        assert!(is_task_id("abc123") && !is_task_id("-abc"));
    }
}
