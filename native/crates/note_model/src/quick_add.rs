//! Todoist's quick-add language, ported from `src/tasks/quick-add.ts`:
//! natural dates and times ([`natural_dates`], chrono-node's casual English),
//! `every …` recurrence, `for 45 min`, `p1`–`p4`, `#Project`, `/Section` and
//! `@label`. A `#word` that is not a project stays in the title as a tag.
//! Reminders use it with no projects ([`crate::reminders::parse_reminder`]).
//!
//! Spans are UTF-8 byte ranges of the input.

use crate::calendar::{self, Day};
use crate::js_date::{JsDate, Zone};
use crate::natural_dates::{self, Component};
use crate::recurrence::{first_occurrence, parse_recurrence};
use fancy_regex::Regex;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    Date,
    Recurrence,
    Duration,
    Priority,
    Project,
    Section,
    Label,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub kind: SpanKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickAddProject {
    pub path: String,
    pub name: String,
    pub sections: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickAdd {
    pub title: String,
    pub date: Option<String>,
    pub time: Option<String>,
    /// Seconds past `time`, for relative times such as "in 10 seconds".
    pub seconds: Option<i64>,
    pub duration: Option<i64>,
    pub recurrence: Option<String>,
    pub priority: Option<u8>,
    pub project: Option<String>,
    pub section: Option<String>,
    pub labels: Vec<String>,
    pub spans: Vec<Span>,
}

/// `QuickAddContext`.
#[derive(Clone, Debug)]
pub struct QuickAddContext<'a> {
    pub projects: &'a [QuickAddProject],
    /// YYYY-MM-DD.
    pub today: &'a str,
    pub inbox: Option<&'a str>,
    /// Times alone ("3pm") refer to the next such time after this.
    pub now: Option<JsDate>,
    /// The zone `today` is read in when `now` is not today.
    pub zone: Zone,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).unwrap())
}

fn blank(text: &mut String, from: usize, to: usize) {
    text.replace_range(from..to, &" ".repeat(to - from));
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `cleanLabel` (`src/tasks/model.ts`).
pub fn clean_label(value: &str) -> String {
    let trimmed = value.trim().trim_start_matches(['#', '@']);
    let dashed = trimmed.split_whitespace().collect::<Vec<_>>().join("-");
    dashed.chars().filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/')).collect()
}

/// The longest phrase from `every` (or `daily` …) that is a valid rule.
fn recurrence_at(text: &str) -> Option<(usize, usize, String)> {
    static START: OnceLock<Regex> = OnceLock::new();
    static WORDS: OnceLock<regex::Regex> = OnceLock::new();
    static DONE: OnceLock<Regex> = OnceLock::new();
    let start = re(&START, r"(?i)(^|\s)(every!?|daily|weekly|monthly|yearly|annually)(?=\s|$)").captures(text).ok()??;
    let from = start.get(0).unwrap().start() + start.get(1).unwrap().as_str().len();
    let words: Vec<regex::Match> = WORDS.get_or_init(|| regex::Regex::new(r"\S+").unwrap()).find_iter(&text[from..]).collect();
    let is = |index: usize, word: &str| words.get(index).is_some_and(|m| m.as_str().eq_ignore_ascii_case(word));
    for count in (1..=words.len().min(9)).rev() {
        let last = words[count - 1];
        let to = from + last.start() + last.as_str().trim_end_matches(['.', ',', ';']).len();
        if is(count, "when") && is(count + 1, "done") {
            continue;
        }
        let mut phrase = text[from..to].to_string();
        if parse_recurrence(&phrase).is_some() {
            let done = re(&DONE, r"(?i)^\s+when\s+done(?=\s|$)").find(&text[to..]).ok().flatten().map(|m| m.as_str().to_string());
            let extra = done.as_ref().map_or(0, String::len);
            if let Some(done) = done {
                phrase.push_str(&done);
            }
            return Some((from, to + extra, collapse(&phrase)));
        }
    }
    None
}

/// `named`: a `#Project` or `/Section` from `names`, longest first.
fn named(text: &str, sign: char, names: &[&str]) -> Option<(usize, usize, String)> {
    let mut sorted: Vec<&str> = names.to_vec();
    sorted.sort_by_key(|name| std::cmp::Reverse(name.encode_utf16().count()));
    for (at, _) in text.match_indices(sign) {
        if at > 0 && !text[..at].chars().next_back().is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = &text[at + 1..];
        for name in &sorted {
            let Some(end) = prefix_ci(rest, name) else { continue };
            let end = at + 1 + end;
            if end == text.len() || text[end..].chars().next().is_some_and(char::is_whitespace) {
                return Some((at, end, name.to_string()));
            }
        }
    }
    None
}

/// The byte length of `prefix` at the start of `text`, compared case-insensitively.
fn prefix_ci(text: &str, prefix: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    for p in prefix.chars() {
        let (_, c) = chars.next()?;
        if !c.to_lowercase().eq(p.to_lowercase()) {
            return None;
        }
    }
    Some(chars.next().map_or(text.len(), |(i, _)| i))
}

/// `parseQuickAdd(input, context, { dates })`.
pub fn parse_quick_add(input: &str, context: &QuickAddContext, dates: bool) -> QuickAdd {
    static PRIORITY: OnceLock<Regex> = OnceLock::new();
    static LABELS: OnceLock<regex::Regex> = OnceLock::new();
    static DURATION: OnceLock<Regex> = OnceLock::new();
    static LEAD: OnceLock<Regex> = OnceLock::new();
    let mut text = input.to_string();
    let mut result = QuickAdd::default();
    let take = |text: &mut String, result: &mut QuickAdd, from: usize, to: usize, kind: SpanKind| {
        result.spans.push(Span { from, to, kind });
        blank(text, from, to);
    };

    if let Ok(Some(m)) = re(&PRIORITY, r"(?i)(^|\s)(p[1-4])(?=\s|$)").captures(&text) {
        let from = m.get(0).unwrap().start() + m.get(1).unwrap().as_str().len();
        result.priority = Some(m.get(2).unwrap().as_str().as_bytes()[1] - b'0');
        take(&mut text, &mut result, from, from + 2, SpanKind::Priority);
    }

    let project_names: Vec<&str> = context.projects.iter().map(|p| p.name.as_str()).collect();
    if let Some((from, to, name)) = named(&text, '#', &project_names) {
        result.project = context.projects.iter().find(|p| p.name == name).map(|p| p.path.clone());
        take(&mut text, &mut result, from, to, SpanKind::Project);
    }
    let owner = result.project.as_deref().or(context.inbox);
    let sections: Vec<&str> = context
        .projects
        .iter()
        .find(|p| Some(p.path.as_str()) == owner)
        .map_or(Vec::new(), |p| p.sections.iter().map(String::as_str).collect());
    if let Some((from, to, name)) = named(&text, '/', &sections) {
        result.section = Some(name);
        take(&mut text, &mut result, from, to, SpanKind::Section);
    }

    let labels: Vec<(usize, usize, String)> = LABELS
        .get_or_init(|| regex::Regex::new(r"(^|\s)@([\p{L}\p{N}_\-/]+)").unwrap())
        .captures_iter(&text)
        .map(|m| {
            let from = m.get(0).unwrap().start() + m.get(1).unwrap().as_str().len();
            let word = m.get(2).unwrap().as_str();
            (from, from + word.len() + 1, word.to_string())
        })
        .collect();
    for (from, to, word) in labels {
        let label = clean_label(&word);
        if !label.is_empty() && !result.labels.contains(&label) {
            result.labels.push(label);
        }
        take(&mut text, &mut result, from, to, SpanKind::Label);
    }

    let duration_re = re(
        &DURATION,
        r"(?i)(^|\s)for\s+([0-9]+(?:\.[0-9]+)?)\s*(h|hr|hrs|hours?|m|min|mins|minutes?)(?:\s*(?:and\s+)?([0-9]+)\s*(m|min|mins|minutes?))?(?=\s|$)",
    );
    let length = duration_re.captures(&text).ok().flatten().and_then(|m| {
        let amount: f64 = m.get(2).unwrap().as_str().parse().unwrap_or(0.);
        let hours = m.get(3).unwrap().as_str().to_ascii_lowercase().starts_with('h');
        let extra = m.get(4).map_or(0, |g| g.as_str().parse::<i64>().unwrap_or(0));
        let minutes = (if hours { amount * 60. } else { amount } + 0.5).floor() as i64 + extra;
        let whole = m.get(0).unwrap();
        (minutes > 0 && minutes <= 24 * 60).then(|| (whole.start() + m.get(1).unwrap().as_str().len(), whole.end(), minutes))
    });
    if let Some((from, to, minutes)) = length {
        result.duration = Some(minutes);
        take(&mut text, &mut result, from, to, SpanKind::Duration);
    }

    if let Some((from, to, rule)) = recurrence_at(&text) {
        result.recurrence = Some(rule);
        take(&mut text, &mut result, from, to, SpanKind::Recurrence);
    }

    if dates {
        let today: Day = calendar::parse_day(context.today).expect("today is YYYY-MM-DD");
        let (ty, tm, td) = calendar::parts(today);
        let today_date = natural_dates::local_day(context.zone, ty, tm - 1, td);
        let (now, now_is_today) = match context.now {
            Some(now) if calendar::date_key_of(now) == context.today => (now, false),
            _ => (today_date, true),
        };
        if let Some(found) = natural_dates::parse(&text, now, true).into_iter().next() {
            let start = &found.start;
            let get = |c: Component| start.get(c).unwrap_or(0);
            let dated = start.is_certain(Component::Day) || start.is_certain(Component::Weekday);
            let mut day = calendar::local_day(get(Component::Year), get(Component::Month) - 1, get(Component::Day));
            let mut hours = get(Component::Hour);
            // "at 3" means the afternoon, as in Todoist: bare hours up to 7 without am/pm are pm.
            if start.is_certain(Component::Hour) && !start.is_certain(Component::Meridiem) && (1..=7).contains(&hours) {
                hours += 12;
                if !dated {
                    day = if hours * 60 + get(Component::Minute) > now.hours() * 60 + now.minutes() || now_is_today {
                        today
                    } else {
                        today + 1
                    };
                }
            }
            // "at 3pm" alone keeps a recurring task on its own first day.
            if dated || result.recurrence.is_none() {
                result.date = Some(calendar::date_key(day));
            }
            if start.is_certain(Component::Hour) {
                result.time = Some(format!("{hours:02}:{:02}", get(Component::Minute)));
            }
            // Relative times ("in 10 seconds") are exact to the second; reminders use that.
            if start.is_certain(Component::Hour) && start.is_certain(Component::Second) {
                result.seconds = Some(get(Component::Second));
            }
            if let Some(end) = &found.end {
                if end.is_certain(Component::Hour) && result.time.is_some() && result.duration.is_none() {
                    let end_minutes = end.get(Component::Hour).unwrap_or(0) * 60 + end.get(Component::Minute).unwrap_or(0);
                    let minutes = end_minutes - (get(Component::Hour) * 60 + get(Component::Minute));
                    if minutes > 0 {
                        result.duration = Some(minutes);
                    }
                }
            }
            // Absorb a leading "by" or "due", and "at"/"on" when chrono left them: "Finish report by friday".
            let lead = re(&LEAD, r"(?i)(?:^|\s)((?:by|due|at|on)\s+)$")
                .captures(&text[..found.index])
                .ok()
                .flatten()
                .map_or(0, |m| m.get(1).unwrap().as_str().len());
            take(&mut text, &mut result, found.index - lead, found.index + found.text.len(), SpanKind::Date);
        }
    }
    if result.date.is_none() {
        if let Some(rule) = result.recurrence.as_deref().and_then(parse_recurrence) {
            result.date = Some(first_occurrence(&rule, context.today));
        }
    }
    result.title = collapse(&text);
    result.spans.sort_by_key(|span| span.from);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projects() -> Vec<QuickAddProject> {
        let p = |path: &str, name: &str, sections: &[&str]| QuickAddProject {
            path: path.into(),
            name: name.into(),
            sections: sections.iter().map(|s| s.to_string()).collect(),
        };
        vec![
            p("Tasks/Inbox.md", "Inbox", &[]),
            p("Tasks/Home improvement.md", "Home improvement", &["Kitchen"]),
            p("Tasks/Home.md", "Home", &[]),
        ]
    }

    fn parse(input: &str, now: (i64, i64)) -> QuickAdd {
        let projects = projects();
        let zone = Zone::Fixed(0);
        let context = QuickAddContext {
            projects: &projects,
            today: "2026-09-26",
            inbox: Some("Tasks/Inbox.md"),
            now: Some(JsDate::local(zone, 2026, 8, 26, now.0, now.1, 0, 0)),
            zone,
        };
        parse_quick_add(input, &context, true)
    }
    fn at10(input: &str) -> QuickAdd {
        parse(input, (10, 0))
    }
    fn s(value: &str) -> Option<String> {
        Some(value.to_string())
    }

    // tests/tasks.test.ts › quick add › reads Todoist syntax
    #[test]
    fn reads_todoist_syntax() {
        let parsed = at10("Paint cabinets tomorrow at 3pm for 2h p2 #Home improvement /Kitchen @weekend");
        assert_eq!(parsed.title, "Paint cabinets");
        assert_eq!((parsed.date, parsed.time, parsed.duration, parsed.priority), (s("2026-09-27"), s("15:00"), Some(120), Some(2)));
        assert_eq!(
            (parsed.project, parsed.section, parsed.labels),
            (s("Tasks/Home improvement.md"), s("Kitchen"), vec!["weekend".to_string()])
        );
        let kinds: Vec<SpanKind> = parsed.spans.iter().map(|span| span.kind).collect();
        assert_eq!(kinds, [SpanKind::Date, SpanKind::Duration, SpanKind::Priority, SpanKind::Project, SpanKind::Section, SpanKind::Label]);
    }

    // tests/tasks.test.ts › quick add › handles recurrence, abbreviations and tags
    #[test]
    fn handles_recurrence_abbreviations_and_tags() {
        let p = at10("Stand-up every weekday at 9:30am");
        assert_eq!((p.title.as_str(), p.recurrence, p.date, p.time), ("Stand-up", s("every weekday"), s("2026-09-28"), s("09:30")));
        let p = at10("Water plants every! 3 days");
        assert_eq!((p.title.as_str(), p.recurrence, p.date), ("Water plants", s("every! 3 days"), s("2026-09-26")));
        let p = at10("Pay rent every month on the 1st");
        assert_eq!((p.recurrence, p.date), (s("every month on the 1st"), s("2026-10-01")));
        let p = at10("Call Sam tom");
        assert_eq!((p.title.as_str(), p.date), ("Call Sam", s("2026-09-27")));
        assert_eq!(at10("Plan trip next week").date, s("2026-09-28"));
        let p = at10("Read #books chapter");
        assert_eq!((p.title.as_str(), p.labels.len(), p.project), ("Read #books chapter", 0, None));
        let p = at10("Fix #Home roof");
        assert_eq!((p.title.as_str(), p.project), ("Fix roof", s("Tasks/Home.md")));
        let p = at10("Email me@example.com");
        assert_eq!((p.title.as_str(), p.labels.len()), ("Email me@example.com", 0));
        let p = at10("Meeting friday 2pm - 3:30pm");
        assert_eq!((p.date, p.time, p.duration), (s("2026-10-02"), s("14:00"), Some(90)));
        let p = at10("Finish report by friday");
        assert_eq!((p.title.as_str(), p.date), ("Finish report", s("2026-10-02")));
        let p = at10("Meet Ana at 3");
        assert_eq!((p.title.as_str(), p.date, p.time), ("Meet Ana", s("2026-09-26"), s("15:00")));
        let p = parse("Meet Ana at 3", (16, 0));
        assert_eq!((p.date, p.time), (s("2026-09-27"), s("15:00")));
        assert_eq!(at10("Run at 7am").time, s("07:00"));
        let projects = projects();
        let context =
            QuickAddContext { projects: &projects, today: "2026-09-26", inbox: Some("Tasks/Inbox.md"), now: None, zone: Zone::Fixed(0) };
        let p = parse_quick_add("Ask May about the dates tomorrow", &context, false);
        assert_eq!(p, QuickAdd { title: "Ask May about the dates tomorrow".into(), ..QuickAdd::default() });
    }
}
