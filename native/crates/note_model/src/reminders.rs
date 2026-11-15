//! Reminders written in notes: `@reminder 2026-09-27 20:58 Check the oven 🔁 every day`.
//! Ported from `src/reminders/format.ts` (`extractReminders`,
//! `formatReminder`, `draftReminder`), `src/reminders/parse.ts`
//! (`parseReminder`), `src/reminders/render.ts` (`reminderLabel`) and the
//! pure parts of `src/editor/reminder-mentions.ts` (the `@` mention menu and
//! the `@reminder …` compose preview).
//!
//! A reminder set with a relative time keeps its seconds
//! (`@reminder 2026-09-27 20:58:40 …`); the text runs to the end of the line,
//! and an optional recurrence follows 🔁. Offsets are UTF-8 bytes.

use crate::calendar;
use crate::js_date::JsDate;
use crate::quick_add::{QuickAddContext, SpanKind, parse_quick_add};
use fancy_regex::Regex;
use std::sync::OnceLock;

pub const REMINDER_PREFIX: &str = "@reminder";
/// `allDayReminderTime`'s default (`src/shared/settings.ts`): when a reminder
/// given only a day comes due.
pub const DEFAULT_ALL_DAY_TIME: &str = "09:00";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteReminder {
    /// Offset of `@reminder` in the note, and the end of its text.
    pub from: usize,
    pub to: usize,
    pub date: String,
    /// HH:MM, or HH:MM:SS for a reminder set seconds ahead.
    pub time: String,
    pub text: String,
    pub recurrence: Option<String>,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).unwrap())
}

/// `reminderHead`: `@reminder YYYY-MM-DD HH:MM[:SS]`.
fn reminder_head() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"@reminder ([0-9]{4}-[0-9]{2}-[0-9]{2}) ((?:[01][0-9]|2[0-3]):[0-5][0-9](?::[0-5][0-9])?)(?=\s|$)")
}

fn block_id() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"\s\^[A-Za-z0-9-]+\s*$")
}

/// Whether `c` may come right before a mention (`[\s([{>*_-]`).
fn opens_mention(c: char) -> bool {
    c.is_whitespace() || "([{>*_-".contains(c)
}

/// `literalRanges`: frontmatter, fenced code and inline code spans. Kept
/// as the reference [`extract_reminders_in`] is tested against.
#[cfg(test)]
fn literal_ranges(content: &str) -> Vec<(usize, usize)> {
    static FRONT: OnceLock<Regex> = OnceLock::new();
    static FENCE: OnceLock<Regex> = OnceLock::new();
    static SPAN: OnceLock<Regex> = OnceLock::new();
    let mut ranges = Vec::new();
    if let Ok(Some(front)) = re(&FRONT, r"^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)").find(content) {
        ranges.push((0, front.end()));
    }
    let mut offset = 0;
    let mut code: Option<(String, usize)> = None;
    for line in content.split('\n') {
        let end = offset + line.len();
        if let Some((marker, from)) = &code {
            if line.trim().starts_with(marker.as_str()) {
                ranges.push((*from, end));
                code = None;
            }
        } else if let Ok(Some(fence)) = re(&FENCE, r"^\s*(```|~~~)").captures(line) {
            code = Some((fence.get(1).unwrap().as_str().to_string(), offset));
        } else {
            for span in re(&SPAN, r"(`+)[^`]*?\1").find_iter(line).flatten() {
                ranges.push((offset + span.start(), offset + span.end()));
            }
        }
        offset = end + 1;
    }
    if let Some((_, from)) = code {
        ranges.push((from, content.len()));
    }
    ranges
}

fn front_matter() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)")
}

fn fence_open() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^\s*(```|~~~)")
}

fn code_span() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"(`+)[^`]*?\1")
}

/// For each line (split at `\n`), whether `literalRanges` makes all of it
/// literal: frontmatter, or fenced code by its line-by-line fence rule
/// (which runs from the top of the note, apart from the Markdown parse).
/// Code spans, the rest of `literalRanges`, lie within a line.
pub fn literal_lines(content: &str) -> Vec<bool> {
    let front = match front_matter().find(content) {
        Ok(Some(front)) => front.end(),
        _ => 0,
    };
    let mut result = Vec::new();
    let mut offset = 0;
    let mut code: Option<String> = None;
    for line in content.split('\n') {
        let fenced = match &code {
            Some(marker) => {
                if line.trim().starts_with(marker.as_str()) {
                    code = None;
                }
                true
            }
            None => match fence_open().captures(line) {
                Ok(Some(fence)) => {
                    code = Some(fence.get(1).unwrap().as_str().to_string());
                    true
                }
                _ => false,
            },
        };
        result.push(fenced || offset < front);
        offset += line.len() + 1;
    }
    result
}

/// `extractReminders`: committed reminders outside code and frontmatter.
pub fn extract_reminders(content: &str) -> Vec<NoteReminder> {
    if !content.contains(REMINDER_PREFIX) {
        return Vec::new();
    }
    let literal = literal_lines(content);
    let starts: Vec<usize> = std::iter::once(0).chain(content.match_indices('\n').map(|(i, _)| i + 1)).collect();
    extract_reminders_in(content, 0, content.len(), &|start| literal[starts.partition_point(|s| *s < start)])
}

/// [`extract_reminders`] for the whole lines of `content[from..to]`, with
/// each line's [`literal_lines`] state given by `literal(line_start)`: the
/// same reminders for those lines, without reading the rest.
pub fn extract_reminders_in(content: &str, from: usize, to: usize, literal: &dyn Fn(usize) -> bool) -> Vec<NoteReminder> {
    if !content[from..to].contains(REMINDER_PREFIX) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for caps in reminder_head().captures_iter(&content[from..to]).flatten() {
        let head = caps.get(0).unwrap();
        let (start, head_end) = (from + head.start(), from + head.end());
        if start > 0 && !content[..start].chars().next_back().is_some_and(opens_mention) {
            continue;
        }
        let line_start = content[..start].rfind('\n').map_or(0, |i| i + 1);
        let end = content[start..].find('\n').map_or(content.len(), |i| start + i);
        if literal(line_start)
            || code_span()
                .find_iter(&content[line_start..end])
                .flatten()
                .any(|span| start - line_start >= span.start() && start - line_start < span.end())
        {
            continue;
        }
        let mut rest = &content[head_end..end];
        rest = rest.strip_suffix('\r').unwrap_or(rest);
        let rest = match block_id().find(rest) {
            Ok(Some(id)) => &rest[..id.start()],
            _ => rest,
        };
        let (text, recurrence) = match rest.find('🔁') {
            None => (rest.trim(), None),
            Some(repeat) => (rest[..repeat].trim(), Some(rest[repeat + '🔁'.len_utf8()..].trim()).filter(|r| !r.is_empty())),
        };
        found.push(NoteReminder {
            from: start,
            to: head_end + rest.trim_end().len(),
            date: caps.get(1).unwrap().as_str().to_string(),
            time: caps.get(2).unwrap().as_str().to_string(),
            text: text.to_string(),
            recurrence: recurrence.map(str::to_string),
        });
    }
    found
}

/// The original `extractReminders`, for testing [`extract_reminders`].
#[cfg(test)]
fn extract_reminders_reference(content: &str) -> Vec<NoteReminder> {
    if !content.contains(REMINDER_PREFIX) {
        return Vec::new();
    }
    let literal = literal_ranges(content);
    let mut found = Vec::new();
    for caps in reminder_head().captures_iter(content).flatten() {
        let head = caps.get(0).unwrap();
        let from = head.start();
        if from > 0 && !content[..from].chars().next_back().is_some_and(opens_mention) {
            continue;
        }
        if literal.iter().any(|(start, end)| from >= *start && from < *end) {
            continue;
        }
        let end = content[from..].find('\n').map_or(content.len(), |i| from + i);
        let mut rest = &content[head.end()..end];
        rest = rest.strip_suffix('\r').unwrap_or(rest);
        let rest = match block_id().find(rest) {
            Ok(Some(id)) => &rest[..id.start()],
            _ => rest,
        };
        let (text, recurrence) = match rest.find('🔁') {
            None => (rest.trim(), None),
            Some(repeat) => (rest[..repeat].trim(), Some(rest[repeat + '🔁'.len_utf8()..].trim()).filter(|r| !r.is_empty())),
        };
        found.push(NoteReminder {
            from,
            to: head.end() + rest.trim_end().len(),
            date: caps.get(1).unwrap().as_str().to_string(),
            time: caps.get(2).unwrap().as_str().to_string(),
            text: text.to_string(),
            recurrence: recurrence.map(str::to_string),
        });
    }
    found
}

/// `formatReminder`.
pub fn format_reminder(date: &str, time: &str, text: &str, recurrence: Option<&str>) -> String {
    let text = text.trim();
    let mut out = format!("{REMINDER_PREFIX} {date} {time}");
    if !text.is_empty() {
        out.push(' ');
        out.push_str(text);
    }
    if let Some(rule) = recurrence.filter(|r| !r.is_empty()) {
        out.push_str(" 🔁 ");
        out.push_str(rule);
    }
    out
}

/// An `@reminder` still being typed on a line (`draftReminder`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// Offset of `@reminder` in the line.
    pub from: usize,
    /// Everything after it, without a trailing block id.
    pub text: String,
}

/// `draftReminder`: the uncommitted `@reminder` on a line, if any.
pub fn draft_reminder(line: &str) -> Option<Draft> {
    static DRAFT: OnceLock<Regex> = OnceLock::new();
    static COMMITTED: OnceLock<Regex> = OnceLock::new();
    let m = re(&DRAFT, r"(^|[\s(\[{>*_\-])@reminder(?:\s+(.*))?$").captures(line).ok()??;
    let from = m.get(0).unwrap().start() + m.get(1).unwrap().as_str().len();
    let rest = &line[from + REMINDER_PREFIX.len()..];
    if re(&COMMITTED, r"^ [0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}(:[0-9]{2})?(\s|$)").is_match(rest).unwrap_or(false) {
        return None;
    }
    let text = m.get(2).map_or("", |g| g.as_str());
    let text = match block_id().find(text) {
        Ok(Some(id)) => format!("{}{}", &text[..id.start()], &text[id.end()..]),
        _ => text.to_string(),
    };
    Some(Draft { from, text })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedReminder {
    pub date: String,
    pub time: String,
    pub text: String,
    pub recurrence: Option<String>,
}

/// `parseReminder`: reads `@reminder` text with the quick-add language. Only
/// the date and repeat words are taken out; the rest stays the text.
pub fn parse_reminder(input: &str, now: JsDate, all_day_time: &str) -> Option<ParsedReminder> {
    let today = calendar::date_key_of(now);
    let context = QuickAddContext { projects: &[], today: &today, inbox: None, now: Some(now), zone: now.zone };
    let parsed = parse_quick_add(input, &context, true);
    let date = parsed.date.clone()?;
    let mut spans: Vec<_> = parsed.spans.iter().filter(|s| matches!(s.kind, SpanKind::Date | SpanKind::Recurrence)).collect();
    spans.sort_by(|a, b| b.from.cmp(&a.from));
    // Spans can overlap (a date merged across a blanked recurrence); like
    // `text.slice(0, from) + text.slice(to)`, later cuts clamp to what is left.
    let utf16 = |byte: usize| input[..byte].encode_utf16().count();
    let mut units: Vec<u16> = input.encode_utf16().collect();
    for span in spans {
        let from = utf16(span.from).min(units.len());
        let to = utf16(span.to).min(units.len()).max(from);
        units.drain(from..to);
    }
    let text = String::from_utf16_lossy(&units).split_whitespace().collect::<Vec<_>>().join(" ");
    // Relative times ("in 1 minute") are exact to the second; clock times are whole minutes.
    let time = match (&parsed.time, parsed.seconds) {
        (Some(time), Some(seconds)) if seconds != 0 => format!("{time}:{seconds:02}"),
        (Some(time), _) => time.clone(),
        (None, _) => {
            // A day alone means the all-day time; for today, once that has passed, the next hour.
            let mut time = all_day_time.to_string();
            let mut parts = all_day_time.split(':').map(|p| p.parse::<i64>().unwrap_or(0));
            let (hours, minutes) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
            if date == today && hours * 60 + minutes <= now.hours() * 60 + now.minutes() {
                let mut next = now;
                next.set_minutes_full(0, 0, 0);
                next.set_hours(next.hours() + 1);
                if calendar::date_key_of(next) == today {
                    time = format!("{:02}:00", next.hours());
                }
            }
            time
        }
    };
    Some(ParsedReminder { date, time, text, recurrence: parsed.recurrence })
}

fn time_parts(time: &str) -> (i64, i64, Option<i64>) {
    let mut parts = time.split(':').map(|p| p.parse::<i64>().unwrap_or(0));
    let hours = parts.next().unwrap_or(0);
    let minutes = parts.next().unwrap_or(0);
    (hours, minutes, parts.next())
}

/// The moment a reminder comes due, in `now`'s zone.
pub fn due_at(date: &str, time: &str, like: JsDate) -> Option<JsDate> {
    let day = calendar::parse_day(date)?;
    let (year, month, date) = calendar::parts(day);
    let (hours, minutes, seconds) = time_parts(time);
    Some(JsDate::local(like.zone, year, month - 1, date, hours, minutes, seconds.unwrap_or(0), 0))
}

/// `reminderLabel`'s result: the chip's text, whether it is due, and its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderLabel {
    pub text: String,
    pub due: bool,
    pub full: String,
}

/// `reminderLabel(date, time, now)`: "Today 9:00 PM", "Tomorrow 9:05:07 AM".
pub fn reminder_label(date: &str, time: &str, now: JsDate) -> ReminderLabel {
    let Some(at) = due_at(date, time, now) else {
        return ReminderLabel { text: format!("{date} {time}"), due: false, full: format!("{date} {time}") };
    };
    let (hours, minutes, seconds) = time_parts(time);
    let exact = time.len() > 5;
    let clock = if exact {
        calendar::clock(at.hours(), at.minutes(), Some(at.seconds()))
    } else {
        calendar::time_label(&format!("{hours:02}:{minutes:02}"))
    };
    let day = calendar::day_of(at);
    let (year, month, d) = calendar::parts(day);
    let full_clock = calendar::clock(at.hours(), at.minutes(), exact.then_some(seconds.unwrap_or(0)));
    let full = format!(
        "{}, {} {d}, {year} at {full_clock}",
        calendar::WEEKDAY_NAMES[calendar::weekday(day) as usize],
        calendar::MONTH_NAMES[month as usize - 1]
    );
    ReminderLabel { text: format!("{} {clock}", calendar::day_label(date, &calendar::date_key_of(now))), due: at.time <= now.time, full }
}

/// The chip's tooltip in live preview (`reminderChip`'s `title`).
pub fn chip_title(label: &ReminderLabel, recurrence: Option<&str>) -> String {
    match recurrence {
        Some(rule) => format!("Reminder · {} · {rule}", label.full),
        None => format!("Reminder · {}", label.full),
    }
}

/// Kinds offered after `@` in notes (`mentionKinds`).
pub const MENTION_KINDS: &[(&str, &str, &str)] = &[("reminder", "Reminder", "Remind me at a time: @reminder in 10 minutes check the oven")];

/// The popup `reminderMentions` shows for the caret, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mention {
    /// `@` and a prefix of a kind: offer the kinds. `from..to` is `@query`.
    Menu { from: usize, to: usize, query: String },
    /// An `@reminder …` draft: preview it. `from` is `@reminder`, `to` the line end.
    Compose { from: usize, to: usize, text: String },
}

impl Mention {
    /// The Escape signature: `kind:from`.
    pub fn signature(&self) -> String {
        match self {
            Mention::Menu { from, .. } => format!("menu:{from}"),
            Mention::Compose { from, .. } => format!("compose:{from}"),
        }
    }
}

/// The mention mode for a caret at `head` on a line starting at `line_from`
/// (`reminderMentions`' `update`, without focus and literal checks).
pub fn mention_at(line: &str, line_from: usize, head: usize) -> Option<Mention> {
    static MENU: OnceLock<regex::Regex> = OnceLock::new();
    if let Some(draft) = draft_reminder(line) {
        let start = line_from + draft.from;
        if head >= start + REMINDER_PREFIX.len() {
            return Some(Mention::Compose { from: start, to: line_from + line.len(), text: draft.text });
        }
    }
    let before = &line[..head - line_from];
    let m = MENU.get_or_init(|| regex::Regex::new(r"(?i)(?:^|[\s(\[{>])@([a-z]*)$").unwrap()).captures(before)?;
    let query = m.get(1).unwrap().as_str().to_ascii_lowercase();
    if query == "reminder" || !MENTION_KINDS.iter().any(|(id, _, _)| id.starts_with(&query)) {
        return None;
    }
    Some(Mention::Menu { from: head - query.len() - 1, to: head, query })
}

/// The edit that commits the draft at `from` on `line` (`commit`): the range
/// to replace and its text, or `None` when it has no date yet.
pub fn commit_edit(line: &str, line_from: usize, from: usize, now: JsDate, all_day_time: &str) -> Option<(usize, usize, String)> {
    let draft = draft_reminder(line)?;
    if line_from + draft.from != from {
        return None;
    }
    let reminder = parse_reminder(&draft.text, now, all_day_time)?;
    let end = line_from
        + match block_id().find(line) {
            Ok(Some(id)) => id.start(),
            _ => line.len(),
        };
    Some((from, end, format_reminder(&reminder.date, &reminder.time, &reminder.text, reminder.recurrence.as_deref())))
}

/// The compose popup's day: Today, Tomorrow, or "Sun, Sep 27".
pub fn preview_day(date: &str, now: JsDate) -> String {
    let today = calendar::day_of(now);
    let Some(day) = calendar::parse_day(date) else { return date.to_string() };
    if day == today {
        return "Today".into();
    }
    if day == today + 1 {
        return "Tomorrow".into();
    }
    format!("{}, {}", &calendar::WEEKDAY_NAMES[calendar::weekday(day) as usize][..3], calendar::short_date(day))
}

/// One row of the mention popup and its footer (`render`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionRow {
    pub title: String,
    pub detail: String,
    /// Whether Enter or a click chooses it.
    pub enabled: bool,
}

/// What the popup shows for a mention.
pub fn mention_rows(mention: &Mention, now: JsDate, all_day_time: &str) -> (Vec<MentionRow>, &'static str) {
    match mention {
        Mention::Menu { query, .. } => (
            MENTION_KINDS
                .iter()
                .filter(|(id, _, _)| id.starts_with(query.as_str()))
                .map(|(_, label, description)| MentionRow { title: label.to_string(), detail: description.to_string(), enabled: true })
                .collect(),
            "↵ Select · Esc Dismiss",
        ),
        Mention::Compose { text, .. } => match parse_reminder(text, now, all_day_time) {
            Some(reminder) => {
                let (hours, minutes, seconds) = time_parts(&reminder.time);
                let mut title = format!("Remind me {} at {}", preview_day(&reminder.date, now), calendar::clock(hours, minutes, seconds));
                if let Some(rule) = &reminder.recurrence {
                    title.push_str(", ");
                    title.push_str(rule);
                }
                let detail = if reminder.text.is_empty() { "No text yet".to_string() } else { reminder.text };
                (vec![MentionRow { title, detail, enabled: true }], "↵ Set reminder · Esc Keep as text")
            }
            None => (
                vec![MentionRow {
                    title: "When should this remind you?".into(),
                    detail: "Try “in 10 minutes”, “tomorrow 9am”, “fri at 3” or “every monday”.".into(),
                    enabled: false,
                }],
                "Esc Keep as text",
            ),
        },
    }
}

#[cfg(test)]
mod tests {

    /// The split extraction finds what the original does, and any run of
    /// whole lines finds those lines' reminders.
    #[test]
    fn line_ranges_match_the_original() {
        let pieces = [
            "@reminder 2026-09-27 20:58 Check",
            "@reminder 2026-09-27 20:58:40 x 🔁 every day",
            "@reminder 2026-09-27 25:00 bad",
            "```",
            "~~~",
            "  ```js",
            "`code @reminder 2026-01-01 10:00 no`",
            "``",
            "---",
            "text",
            "(",
            "-",
            "x@reminder 2026-01-01 10:00 no",
            " ^id",
            "\r",
            "",
        ];
        let mut seed = 99u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..3000 {
            let lines: Vec<String> = (0..1 + next(14))
                .map(|_| (0..1 + next(3)).map(|_| pieces[next(pieces.len())]).collect::<Vec<_>>().join(if next(2) == 0 { " " } else { "" }))
                .collect();
            let text = lines.join("\n");
            assert_eq!(extract_reminders(&text), extract_reminders_reference(&text), "{text:?}");
            let literal = literal_lines(&text);
            let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
            let a = next(starts.len());
            let b = a + 1 + next(starts.len() - a);
            let from = starts[a];
            let to = starts.get(b).map_or(text.len(), |s| s - 1);
            let in_range: Vec<NoteReminder> = extract_reminders(&text).into_iter().filter(|r| r.from >= from && r.from <= to).collect();
            let found = extract_reminders_in(&text, from, to, &|start| literal[starts.partition_point(|s| *s < start)]);
            assert_eq!(found, in_range, "{text:?} lines {a}..{b}");
        }
    }
    use super::*;
    use crate::js_date::Zone;

    fn at(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> JsDate {
        JsDate::local(Zone::Fixed(0), y, mo - 1, d, h, mi, s, 0)
    }
    fn r(date: &str, time: &str, text: &str, recurrence: Option<&str>) -> ParsedReminder {
        ParsedReminder { date: date.into(), time: time.into(), text: text.into(), recurrence: recurrence.map(str::to_string) }
    }

    // tests/reminders.test.ts › reminder syntax
    #[test]
    fn finds_committed_reminders_outside_code_and_frontmatter() {
        let note = [
            "---",
            "note: \"@reminder 2026-01-01 10:00 in yaml\"",
            "---",
            "- @reminder 2026-09-27 20:58 Check the oven ^abc123",
            "Call @reminder 2026-09-28 09:00 the bank 🔁 every weekday",
            "`@reminder 2026-09-28 09:00 inline code`",
            "```",
            "@reminder 2026-09-28 09:00 fenced",
            "```",
            "mail@reminder 2026-09-28 09:00 not a mention",
            "@reminder 2026-09-28 25:00 invalid time",
            "@reminder tomorrow uncommitted",
        ]
        .join("\n");
        let found = extract_reminders(&note);
        let brief: Vec<_> = found.iter().map(|f| (f.date.as_str(), f.time.as_str(), f.text.as_str(), f.recurrence.as_deref())).collect();
        assert_eq!(brief, [("2026-09-27", "20:58", "Check the oven", None), ("2026-09-28", "09:00", "the bank", Some("every weekday"))]);
        assert_eq!(&note[found[0].from..found[0].to], "@reminder 2026-09-27 20:58 Check the oven");
        assert!(extract_reminders("No reminders here.").is_empty());
    }

    #[test]
    fn formats_and_detects_reminders_still_being_typed() {
        assert_eq!(
            format_reminder("2026-09-28", "09:00", " take vitamins ", Some("every day")),
            "@reminder 2026-09-28 09:00 take vitamins 🔁 every day"
        );
        assert_eq!(
            draft_reminder("- @reminder in 10 minutes check the oven"),
            Some(Draft { from: 2, text: "in 10 minutes check the oven".into() })
        );
        assert_eq!(draft_reminder("@reminder"), Some(Draft { from: 0, text: String::new() }));
        assert_eq!(draft_reminder("@reminder 2026-09-28 09:00 done"), None);
        assert_eq!(draft_reminder("email me@reminder.com"), None);
    }

    // tests/reminders.test.ts › reminder parsing
    #[test]
    fn reads_todoist_style_dates_and_keeps_the_rest_as_text() {
        let now = at(2026, 9, 27, 20, 48, 0);
        assert_eq!(
            parse_reminder("in 10 minutes I need to check the oven", now, "09:00"),
            Some(r("2026-09-27", "20:58", "I need to check the oven", None))
        );
        assert_eq!(parse_reminder("tomorrow call the bank", now, "09:00"), Some(r("2026-09-28", "09:00", "call the bank", None)));
        assert_eq!(
            parse_reminder("every day at 9am take vitamins", now, "09:00"),
            Some(r("2026-09-27", "09:00", "take vitamins", Some("every day")))
        );
        assert_eq!(parse_reminder("p1 ping @sam fri 3pm", now, "09:00"), Some(r("2026-10-02", "15:00", "p1 ping @sam", None)));
        assert_eq!(parse_reminder("check the oven", now, "09:00"), None);
    }

    #[test]
    fn never_stores_a_time_earlier_than_asked() {
        let later = at(2026, 9, 27, 21, 15, 40);
        assert_eq!(
            parse_reminder("in 10 seconds make a reminder", later, "09:00"),
            Some(r("2026-09-27", "21:15:50", "make a reminder", None))
        );
        assert_eq!(parse_reminder("in 1 minute stir", later, "09:00").unwrap().time, "21:16:40");
        assert_eq!(parse_reminder("in 10 minutes check the oven", later, "09:00").unwrap().time, "21:25:40");
        assert_eq!(parse_reminder("in 2 hours rest", later, "09:00").unwrap().time, "23:15:40");
        assert_eq!(parse_reminder("at 10pm lock up", later, "09:00").unwrap().time, "22:00");
        let p = parse_reminder("in 30 seconds", at(2026, 9, 27, 23, 59, 50), "09:00").unwrap();
        assert_eq!((p.date.as_str(), p.time.as_str()), ("2026-09-28", "00:00:20"));
        let found = extract_reminders("@reminder 2026-09-27 21:15:50 make a reminder");
        assert_eq!((found[0].time.as_str(), found[0].text.as_str()), ("21:15:50", "make a reminder"));
        assert_eq!(draft_reminder("@reminder 2026-09-27 21:15:50 make a reminder"), None);
    }

    #[test]
    fn gives_a_day_alone_the_all_day_time_or_the_next_hour() {
        let p = parse_reminder("today water the plants", at(2026, 9, 27, 20, 48, 0), "09:00").unwrap();
        assert_eq!((p.date.as_str(), p.time.as_str()), ("2026-09-27", "21:00"));
        assert_eq!(parse_reminder("today water the plants", at(2026, 9, 27, 7, 30, 0), "09:00").unwrap().time, "09:00");
    }

    #[test]
    fn labels_chips() {
        let now = at(2026, 9, 27, 20, 48, 0);
        assert_eq!(
            reminder_label("2026-09-27", "20:58", now),
            ReminderLabel { text: "Today 8:58 PM".into(), due: false, full: "Sunday, September 27, 2026 at 8:58 PM".into() }
        );
        assert!(reminder_label("2026-09-27", "20:48", now).due);
        assert_eq!(reminder_label("2026-09-28", "09:05:07", now).text, "Tomorrow 9:05:07 AM");
    }

    #[test]
    fn mentions_and_commits() {
        assert_eq!(mention_at("Call @re", 10, 18), Some(Mention::Menu { from: 15, to: 18, query: "re".into() }));
        assert_eq!(mention_at("Call @x", 0, 7), None);
        assert_eq!(mention_at("mail@re", 0, 7), None);
        assert_eq!(mention_at("- @reminder in 10", 0, 17), Some(Mention::Compose { from: 2, to: 17, text: "in 10".into() }));
        let now = at(2026, 9, 27, 21, 15, 40);
        let line = "- @reminder in 10 minutes check the oven ^abc";
        assert_eq!(commit_edit(line, 5, 7, now, "09:00"), Some((7, 5 + 40, "@reminder 2026-09-27 21:25:40 check the oven".into())));
        let (rows, footer) = mention_rows(&Mention::Compose { from: 0, to: 0, text: "in 10 minutes check the oven".into() }, now, "09:00");
        assert_eq!(
            (rows[0].title.as_str(), rows[0].detail.as_str(), footer),
            ("Remind me Today at 9:25:40 PM", "check the oven", "↵ Set reminder · Esc Keep as text")
        );
    }
}
