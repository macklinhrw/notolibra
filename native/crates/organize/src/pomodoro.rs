//! The Pomodoro timer as pure transitions (`src/pomodoro/model.ts`), its
//! Markdown log (`log.ts`), the task picker's order (`candidates.ts`) and
//! the timer profiles (`src/shared/settings.ts`, `electron/settings-schema.ts`).
//!
//! Focus sessions alternate with short breaks, and every few sessions a
//! long break, in a loop: each phase starts the next unless the settings
//! pause between them. The running timer is operational state on this
//! device; finished focus sessions are written to the day's Pomodoro note.

use crate::document::TaskEntry;
use crate::ledger::Ledger;
use crate::occurrences::{occurrences_in, open_date};
use note_model::js_date::Zone;
use serde_json::{Map, Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    Short,
    Long,
}

impl Phase {
    pub const ALL: [Phase; 3] = [Phase::Focus, Phase::Short, Phase::Long];

    pub fn id(self) -> &'static str {
        match self {
            Phase::Focus => "focus",
            Phase::Short => "short",
            Phase::Long => "long",
        }
    }

    pub fn from_id(id: &str) -> Option<Phase> {
        Phase::ALL.into_iter().find(|p| p.id() == id)
    }

    /// `phaseNames`.
    pub fn name(self) -> &'static str {
        match self {
            Phase::Focus => "Focus",
            Phase::Short => "Short break",
            Phase::Long => "Long break",
        }
    }
}

/// Lengths in minutes; `every` focus sessions come before a long break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PomodoroSettings {
    pub focus: u32,
    pub short: u32,
    pub long: u32,
    pub every: u32,
    pub pause_between: bool,
}

impl Default for PomodoroSettings {
    fn default() -> Self {
        PomodoroSettings { focus: 25, short: 5, long: 15, every: 4, pause_between: false }
    }
}

/// The task being worked on, located like any task edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedTask {
    pub path: String,
    pub line: usize,
    pub raw: String,
    pub title: String,
    pub id: Option<String>,
}

impl LinkedTask {
    /// `linkedTask`.
    pub fn of(task: &TaskEntry) -> LinkedTask {
        LinkedTask {
            path: task.path.clone(),
            line: task.line,
            raw: task.raw.clone(),
            title: crate::task::display_title(&task.title),
            id: task.id.clone(),
        }
    }

    pub fn reference(&self) -> crate::document::TaskRef {
        crate::document::TaskRef { path: self.path.clone(), line: self.line, raw: self.raw.clone(), id: self.id.clone() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running,
    Paused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimerState {
    pub phase: Phase,
    pub status: Status,
    /// Fixed when a phase starts, in ms.
    pub length: Option<i64>,
    pub ends_at: Option<i64>,
    /// Time left while paused.
    pub remaining: Option<i64>,
    /// When this phase first started.
    pub started_at: Option<i64>,
    /// Focus sessions finished since the last long break.
    pub round: u32,
    /// Idle mid-cycle: a phase ended and the next waits for Start.
    pub waiting: bool,
    pub task: Option<LinkedTask>,
}

impl Default for TimerState {
    fn default() -> Self {
        TimerState {
            phase: Phase::Focus,
            status: Status::Idle,
            length: None,
            ends_at: None,
            remaining: None,
            started_at: None,
            round: 0,
            waiting: false,
            task: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedPhase {
    pub phase: Phase,
    pub started_at: i64,
    pub ended_at: i64,
    pub minutes: u32,
    pub task: Option<LinkedTask>,
    pub next: Phase,
    pub next_minutes: u32,
    /// Whether the next phase started by itself.
    pub started: bool,
}

/// A phase noticed later than this after it ended does not start the next one.
pub const LATE_LIMIT: i64 = 60_000;
/// Phases that ended this long ago finish quietly.
pub const ANNOUNCE_WINDOW: i64 = 10 * 60_000;
const MINUTE: i64 = 60_000;

pub fn minutes_of(phase: Phase, settings: &PomodoroSettings) -> u32 {
    match phase {
        Phase::Focus => settings.focus,
        Phase::Short => settings.short,
        Phase::Long => settings.long,
    }
}

pub fn length_of(state: &TimerState, settings: &PomodoroSettings) -> i64 {
    let configured = minutes_of(state.phase, settings) as i64 * MINUTE;
    if state.status == Status::Idle { configured } else { state.length.unwrap_or(configured) }
}

pub fn remaining_of(state: &TimerState, settings: &PomodoroSettings, now: i64) -> i64 {
    match state.status {
        Status::Running => (state.ends_at.unwrap_or(now) - now).max(0),
        Status::Paused => state.remaining.unwrap_or(0).max(0),
        Status::Idle => length_of(state, settings),
    }
}

/// 0 at the start of a phase, 1 at its end.
pub fn progress_of(state: &TimerState, settings: &PomodoroSettings, now: i64) -> f64 {
    let length = length_of(state, settings);
    if length == 0 { 0. } else { (1. - remaining_of(state, settings, now) as f64 / length as f64).clamp(0., 1.) }
}

/// `clock`: 24:59, or 1:04:59 past an hour; seconds round up.
pub fn clock(ms: i64) -> String {
    let total = (ms.max(0) + 999) / 1000;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

fn running(state: &TimerState, phase: Phase, settings: &PomodoroSettings, at: i64) -> TimerState {
    let length = minutes_of(phase, settings) as i64 * MINUTE;
    TimerState {
        phase,
        status: Status::Running,
        length: Some(length),
        ends_at: Some(at + length),
        started_at: Some(at),
        remaining: None,
        waiting: false,
        ..state.clone()
    }
}

fn idle(state: &TimerState, phase: Phase, round: u32, waiting: bool) -> TimerState {
    TimerState { phase, status: Status::Idle, round, waiting, task: state.task.clone(), ..TimerState::default() }
}

pub fn start(state: &TimerState, settings: &PomodoroSettings, now: i64) -> TimerState {
    match state.status {
        Status::Running => state.clone(),
        Status::Paused => {
            TimerState { status: Status::Running, ends_at: Some(now + state.remaining.unwrap_or(0)), remaining: None, ..state.clone() }
        }
        Status::Idle => running(state, state.phase, settings, now),
    }
}

pub fn pause(state: &TimerState, now: i64) -> TimerState {
    if state.status != Status::Running {
        return state.clone();
    }
    TimerState { status: Status::Paused, remaining: Some((state.ends_at.unwrap_or(now) - now).max(0)), ends_at: None, ..state.clone() }
}

/// Back to the start of the current phase.
pub fn reset(state: &TimerState) -> TimerState {
    idle(state, state.phase, state.round, false)
}

/// Choose a phase directly; a paused phase is discarded.
pub fn select(state: &TimerState, phase: Phase) -> TimerState {
    if state.status == Status::Running { state.clone() } else { idle(state, phase, state.round, state.waiting) }
}

pub fn link(state: &TimerState, task: Option<LinkedTask>) -> TimerState {
    TimerState { task, ..state.clone() }
}

/// `following`: a break after focus (long once `every` are done), focus after a break.
pub fn following(state: &TimerState, settings: &PomodoroSettings) -> (Phase, u32) {
    if state.phase != Phase::Focus {
        return (Phase::Focus, if state.phase == Phase::Long { 0 } else { state.round });
    }
    let round = state.round + 1;
    (if round >= settings.every { Phase::Long } else { Phase::Short }, round)
}

fn advance(state: &TimerState, settings: &PomodoroSettings, at: i64, allow_start: bool) -> (TimerState, bool, Phase) {
    let (next, round) = following(state, settings);
    let started = allow_start && !settings.pause_between;
    // A cycle under way stays under way while the next phase waits.
    let base = idle(state, next, round, !started && (state.status != Status::Idle || state.waiting));
    let state = if started { running(&base, next, settings, at) } else { base };
    (state, started, next)
}

/// Ends a phase early, unlogged; the cycle moves on as if it had finished.
pub fn skip(state: &TimerState, settings: &PomodoroSettings, now: i64) -> TimerState {
    advance(state, settings, now, state.status != Status::Idle).0
}

/// Finishes a running phase whose time is up.
pub fn complete(state: &TimerState, settings: &PomodoroSettings, now: i64) -> Option<(TimerState, FinishedPhase)> {
    let ends_at = state.ends_at?;
    if state.status != Status::Running || now < ends_at {
        return None;
    }
    let length = state.length.unwrap_or(minutes_of(state.phase, settings) as i64 * MINUTE);
    // A phase that ended while the computer slept is over, but the next waits.
    let (next_state, started, next) = advance(state, settings, ends_at, now - ends_at <= LATE_LIMIT);
    let finished = FinishedPhase {
        phase: state.phase,
        started_at: state.started_at.unwrap_or(ends_at - length),
        ended_at: ends_at,
        minutes: (length as f64 / MINUTE as f64).round() as u32,
        task: state.task.clone(),
        next,
        next_minutes: minutes_of(next, settings),
        started,
    };
    Some((next_state, finished))
}

/// `focusOn`: links a task and starts focusing on it, keeping a focus
/// session already under way.
pub fn focus_on(state: &TimerState, task: LinkedTask, settings: &PomodoroSettings, now: i64) -> TimerState {
    let linked = link(state, Some(task));
    if state.phase == Phase::Focus && state.status != Status::Idle {
        return linked;
    }
    start(&select(&TimerState { status: Status::Idle, ..linked }, Phase::Focus), settings, now)
}

impl TimerState {
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("phase".into(), json!(self.phase.id()));
        out.insert(
            "status".into(),
            json!(match self.status {
                Status::Idle => "idle",
                Status::Running => "running",
                Status::Paused => "paused",
            }),
        );
        for (key, value) in
            [("length", self.length), ("endsAt", self.ends_at), ("remaining", self.remaining), ("startedAt", self.started_at)]
        {
            if let Some(value) = value {
                out.insert(key.into(), json!(value));
            }
        }
        out.insert("round".into(), json!(self.round));
        if self.waiting {
            out.insert("waiting".into(), json!(true));
        }
        if let Some(task) = &self.task {
            let mut linked = json!({ "path": task.path, "line": task.line, "raw": task.raw, "title": task.title });
            if let Some(id) = &task.id {
                linked["id"] = json!(id);
            }
            out.insert("task".into(), linked);
        }
        Value::Object(out)
    }

    /// `restore`: saved state from an older or edited record, or none.
    pub fn restore(value: &Value) -> TimerState {
        let Some(record) = value.as_object() else { return TimerState::default() };
        let number = |key: &str| record.get(key).and_then(Value::as_f64).filter(|v| v.is_finite());
        let phase = record.get("phase").and_then(Value::as_str).and_then(Phase::from_id).unwrap_or(Phase::Focus);
        let task = record.get("task").and_then(Value::as_object).and_then(|t| {
            Some(LinkedTask {
                path: t.get("path")?.as_str()?.to_owned(),
                line: t.get("line")?.as_f64()? as usize,
                raw: t.get("raw")?.as_str()?.to_owned(),
                title: t.get("title")?.as_str()?.to_owned(),
                id: t.get("id").and_then(Value::as_str).map(str::to_owned),
            })
        });
        let round = number("round").unwrap_or(0.).floor().max(0.) as u32;
        let state = TimerState { phase, round, task, ..TimerState::default() };
        let status = record.get("status").and_then(Value::as_str).unwrap_or("idle");
        if status != "running" && status != "paused" && record.get("waiting") == Some(&Value::Bool(true)) {
            return TimerState { waiting: true, ..state };
        }
        let length = number("length").map(|v| v as i64).filter(|l| *l != 0);
        let started_at = number("startedAt").map(|v| v as i64);
        if status == "running"
            && let (Some(ends_at), Some(length)) = (number("endsAt"), length)
        {
            return TimerState { status: Status::Running, length: Some(length), ends_at: Some(ends_at as i64), started_at, ..state };
        }
        if status == "paused"
            && let (Some(remaining), Some(length)) = (number("remaining"), length)
        {
            return TimerState { status: Status::Paused, length: Some(length), remaining: Some(remaining as i64), started_at, ..state };
        }
        state
    }
}

// The log: one note per day in the Pomodoro folder.

pub const DEFAULT_POMODORO_FOLDER: &str = "Pomodoro";

pub fn pomodoro_folder_of(folder: &str) -> String {
    let folder = folder.trim_matches('/');
    if folder.is_empty() { DEFAULT_POMODORO_FOLDER.into() } else { folder.to_owned() }
}

/// `pomodoroNotePath`: `Pomodoro/2026-09-27 Pomodoro.md`.
pub fn pomodoro_note_path(folder: &str, day: &str) -> String {
    format!("{}/{day} Pomodoro.md", pomodoro_folder_of(folder))
}

/// `pomodoroNoteTitle`: `# Pomodoro · Sunday, September 27, 2026`.
pub fn pomodoro_note_title(day: &str) -> String {
    format!("# Pomodoro · {}", crate::time::long_date(day))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedSession {
    pub start: String,
    pub end: String,
    pub minutes: u32,
    pub title: String,
    pub line: usize,
}

fn minutes_of_day(value: &str) -> i64 {
    crate::layout::minutes_of(value)
}

/// Minutes between two clock times, across midnight when the end is earlier.
pub fn span(start: &str, end: &str) -> u32 {
    (minutes_of_day(end) - minutes_of_day(start) + 1440).rem_euclid(1440) as u32
}

/// `formatSession`: `- 🍅 09:00–09:25 Write the report`, with `⏱ 25m` when a
/// pause made the focused minutes differ.
pub fn format_session(started_at: i64, ended_at: i64, minutes: u32, title: Option<&str>, zone: Zone) -> String {
    let start = crate::time::local_hm(started_at, zone);
    let end = crate::time::local_hm(ended_at, zone);
    let title = title.map(crate::task::collapse).filter(|t| !t.is_empty());
    let mut line = format!("- 🍅 {start}–{end}");
    if let Some(title) = title {
        line.push(' ');
        line.push_str(&title);
    }
    if span(&start, &end) != minutes {
        line.push_str(&format!(" ⏱ {minutes}m"));
    }
    line
}

fn entry() -> &'static fancy_regex::Regex {
    static R: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let time = "((?:[01]?[0-9]|2[0-3]):[0-5][0-9])";
        fancy_regex::Regex::new(&format!(r"^\s*[-*+] 🍅 {time}\s*[–-]\s*{time}(?:\s+(?!⏱)(.*?))?(?:\s+⏱\s*([0-9]+)\s*m)?\s*$")).unwrap()
    })
}

fn fence_marker(line: &str) -> Option<String> {
    let rest = line.trim_start();
    let first = rest.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = rest.chars().take_while(|c| *c == first).count();
    (count >= 3).then(|| first.to_string().repeat(count))
}

/// `parseSessions`: entries anywhere in a note, outside frontmatter and code.
pub fn parse_sessions(content: &str) -> Vec<LoggedSession> {
    let lines: Vec<&str> = content.split('\n').collect();
    let mut sessions = Vec::new();
    let mut index = 0;
    if lines.first() == Some(&"---")
        && let Some(close) = lines.iter().skip(1).position(|l| *l == "---")
    {
        index = close + 2;
    }
    let mut fence: Option<String> = None;
    while index < lines.len() {
        let line = lines[index];
        if let Some(marker) = fence_marker(line) {
            match &fence {
                None => fence = Some(marker),
                Some(open) if marker.starts_with(open.as_str()) => fence = None,
                _ => {}
            }
            index += 1;
            continue;
        }
        if fence.is_some() {
            index += 1;
            continue;
        }
        if let Ok(Some(captures)) = entry().captures(line) {
            let start = format!("{:0>5}", &captures[1]);
            let end = format!("{:0>5}", &captures[2]);
            let minutes = captures.get(4).and_then(|m| m.as_str().parse().ok()).unwrap_or_else(|| span(&captures[1], &captures[2]));
            sessions.push(LoggedSession {
                minutes,
                start,
                end,
                title: captures.get(3).map_or(String::new(), |m| m.as_str().trim().to_owned()),
                line: index,
            });
        }
        index += 1;
    }
    sessions
}

/// `appendSession`: after the note's last entry, or at its end.
pub fn append_session(content: &str, line: &str) -> String {
    match parse_sessions(content).last() {
        None => {
            let body = content.trim_end();
            format!("{body}{}{line}\n", if body.is_empty() { "" } else { "\n\n" })
        }
        Some(last) => {
            let mut lines: Vec<&str> = content.split('\n').collect();
            lines.insert(last.line + 1, line);
            lines.join("\n")
        }
    }
}

/// A day of focus: its note and sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusDay {
    pub day: String,
    pub path: String,
    pub minutes: u32,
    pub sessions: Vec<LoggedSession>,
}

// Profiles.

/// A named set of lengths, in minutes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub focus: u32,
    pub short: u32,
    pub long: u32,
}

pub fn default_profiles() -> Vec<Profile> {
    vec![
        Profile { id: "classic".into(), name: "Classic".into(), focus: 25, short: 5, long: 15 },
        Profile { id: "deep-work".into(), name: "Deep work".into(), focus: 50, short: 10, long: 15 },
    ]
}

/// `pomodoroLimits`: allowed minutes per length, and profile counts.
pub const FOCUS_LIMITS: (u32, u32) = (1, 180);
pub const SHORT_LIMITS: (u32, u32) = (1, 60);
pub const LONG_LIMITS: (u32, u32) = (1, 90);
pub const MAX_PROFILES: usize = 20;
pub const NAME_LIMIT: usize = 40;

/// `activeProfile`: the chosen one, or the first if it was deleted.
pub fn active_profile<'a>(profiles: &'a [Profile], chosen: &str) -> Option<&'a Profile> {
    profiles.iter().find(|p| p.id == chosen).or_else(|| profiles.first())
}

/// The validation `validateSettingsPatch` gives `pomodoroProfiles`.
pub fn validate_profiles(profiles: &[Profile]) -> Result<(), String> {
    if profiles.is_empty() || profiles.len() > MAX_PROFILES {
        return Err(format!("Keep between 1 and {MAX_PROFILES} Pomodoro profiles."));
    }
    let mut ids = std::collections::HashSet::new();
    if !profiles.iter().all(|p| ids.insert(p.id.as_str())) {
        return Err("Pomodoro profile ids must be unique.".into());
    }
    for profile in profiles {
        if profile.id.is_empty()
            || profile.id.len() > 40
            || !profile.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!(
                "Pomodoro profile id {} must be lowercase letters, digits and hyphens.",
                serde_json::to_string(&profile.id).unwrap_or_default()
            ));
        }
        if profile.name.trim().is_empty() || profile.name.chars().count() > NAME_LIMIT {
            return Err(format!("Each Pomodoro profile needs a name of up to {NAME_LIMIT} characters."));
        }
        for (key, (min, max), minutes) in
            [("focus", FOCUS_LIMITS, profile.focus), ("short", SHORT_LIMITS, profile.short), ("long", LONG_LIMITS, profile.long)]
        {
            if minutes < min || minutes > max {
                return Err(format!("Pomodoro {key} lengths must be whole minutes from {min} to {max}."));
            }
        }
    }
    Ok(())
}

// The task picker.

/// A task to focus on, with the day and time it is due.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub task: Arc<TaskEntry>,
    pub date: Option<String>,
    pub time: Option<String>,
}

/// `focusCandidates`: open tasks in the order Today shows them.
pub fn focus_candidates(
    tasks: &[Arc<TaskEntry>],
    ledger: &dyn Ledger,
    today: &str,
    now: &str,
    query: &str,
    limit: usize,
) -> Vec<Candidate> {
    let terms: Vec<String> = query.trim().to_lowercase().split_whitespace().map(str::to_owned).collect();
    let matches = |task: &TaskEntry| {
        let title = task.title.to_lowercase();
        terms.iter().all(|t| title.contains(t.as_str()))
    };
    let now_minutes = minutes_of_day(now);
    let mut ranked: Vec<(Candidate, u8, String)> = Vec::new();
    let mut seen: Vec<*const TaskEntry> = Vec::new();
    for item in occurrences_in(tasks, ledger, today, today) {
        if item.date != today || item.done || item.skipped || !matches(&item.task) || seen.contains(&Arc::as_ptr(&item.task)) {
            continue;
        }
        seen.push(Arc::as_ptr(&item.task));
        let ended = item.time.as_deref().is_some_and(|t| minutes_of_day(t) + item.duration.unwrap_or(0) as i64 <= now_minutes);
        let rank = if item.time.is_none() {
            1
        } else if ended {
            2
        } else {
            0
        };
        let key = item.time.clone().unwrap_or_default();
        ranked.push((Candidate { task: item.task.clone(), date: Some(today.to_owned()), time: item.time.clone() }, rank, key));
    }
    for task in tasks {
        if task.completed || seen.contains(&Arc::as_ptr(task)) || !matches(task) {
            continue;
        }
        let date = open_date(task, ledger, today);
        if date.as_deref() == Some(today) {
            continue;
        }
        let rank = match &date {
            None => 5,
            Some(date) if date.as_str() > today => 4,
            Some(_) if task.time.is_some() => 6,
            Some(_) => 3,
        };
        if rank == 6 && terms.is_empty() {
            continue;
        }
        let key = format!("{}T{}", date.clone().unwrap_or_default(), task.time.clone().unwrap_or_else(|| "99".into()));
        ranked.push((Candidate { task: task.clone(), date, time: task.time.clone() }, rank, key));
    }
    ranked.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)).then(a.0.task.priority.cmp(&b.0.task.priority)));
    ranked.into_iter().take(limit).map(|(c, _, _)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::parse_task_note;
    use crate::ledger::{Change, LedgerIndex, TaskData, with_completion, with_exception};

    const S: PomodoroSettings = PomodoroSettings { focus: 25, short: 5, long: 15, every: 4, pause_between: false };
    const M: i64 = 60_000;
    const ZONE: Zone = Zone::UsRules(-480);

    fn t0() -> i64 {
        crate::time::local_time("2026-09-27", "09:00", ZONE).unwrap()
    }
    fn task() -> LinkedTask {
        LinkedTask {
            path: "Tasks/Inbox.md".into(),
            line: 0,
            raw: "- [ ] Write the report".into(),
            title: "Write the report".into(),
            id: None,
        }
    }

    // tests/pomodoro.test.ts › pomodoro timer
    #[test]
    fn runs_pauses_and_resumes() {
        let running = start(&TimerState::default(), &S, t0());
        assert_eq!(
            (running.phase, running.status, running.length, running.ends_at, running.started_at),
            (Phase::Focus, Status::Running, Some(25 * M), Some(t0() + 25 * M), Some(t0()))
        );
        assert_eq!(remaining_of(&running, &S, t0() + 10 * M), 15 * M);
        let paused = pause(&running, t0() + 10 * M);
        assert_eq!((paused.status, paused.remaining), (Status::Paused, Some(15 * M)));
        assert_eq!(remaining_of(&paused, &S, t0() + 60 * M), 15 * M);
        let resumed = start(&paused, &S, t0() + 20 * M);
        assert_eq!((resumed.status, resumed.ends_at, resumed.started_at), (Status::Running, Some(t0() + 35 * M), Some(t0())));
        assert!((progress_of(&resumed, &S, t0() + 20 * M) - 0.4).abs() < 1e-9);
        assert_eq!(remaining_of(&running, &PomodoroSettings { focus: 50, ..S }, t0()), 25 * M);
        assert_eq!(remaining_of(&TimerState::default(), &PomodoroSettings { focus: 50, ..S }, t0()), 50 * M);
    }

    fn cycle(config: &PomodoroSettings, count: usize) -> (Vec<String>, TimerState) {
        let mut state = start(&TimerState::default(), config, t0());
        let mut sequence = Vec::new();
        for index in 0..count {
            if state.status == Status::Idle {
                assert!(state.waiting);
                state = start(&state, config, state.ends_at.unwrap_or(t0() + index as i64 * 60 * M));
            }
            let (next, finished) = complete(&state, config, state.ends_at.unwrap()).unwrap();
            sequence.push(format!("{}>{}{}", finished.phase.id(), finished.next.id(), if finished.started { "" } else { " (waits)" }));
            state = next;
        }
        (sequence, state)
    }

    #[test]
    fn loops_with_a_long_break_every_fourth_session() {
        let (sequence, state) = cycle(&S, 10);
        assert_eq!(
            sequence,
            [
                "focus>short",
                "short>focus",
                "focus>short",
                "short>focus",
                "focus>short",
                "short>focus",
                "focus>long",
                "long>focus",
                "focus>short",
                "short>focus"
            ]
        );
        assert_eq!((state.phase, state.status, state.round), (Phase::Focus, Status::Running, 1));
        assert_eq!(following(&TimerState { phase: Phase::Long, round: 4, ..TimerState::default() }, &S), (Phase::Focus, 0));
    }

    #[test]
    fn pauses_between_sessions_when_asked() {
        let waits = PomodoroSettings { pause_between: true, ..S };
        let (sequence, _) = cycle(&waits, 4);
        assert_eq!(sequence, ["focus>short (waits)", "short>focus (waits)", "focus>short (waits)", "short>focus (waits)"]);
        let running = start(&TimerState::default(), &S, t0());
        let waiting = complete(&running, &waits, t0() + 25 * M).unwrap().0;
        assert_eq!(waiting, TimerState { phase: Phase::Short, round: 1, waiting: true, ..TimerState::default() });
        assert!(!start(&waiting, &S, t0() + 30 * M).waiting);
        assert_eq!(skip(&waiting, &S, t0() + 30 * M), TimerState { phase: Phase::Focus, round: 1, waiting: true, ..TimerState::default() });
        assert_eq!(reset(&waiting), TimerState { phase: Phase::Short, round: 1, ..TimerState::default() });
        assert_eq!(TimerState::restore(&waiting.to_json()), waiting);
    }

    #[test]
    fn starts_the_next_phase_at_the_end_of_the_last() {
        let running = start(&TimerState::default(), &S, t0());
        let end = t0() + 25 * M;
        assert!(complete(&running, &S, end - 1).is_none());
        let (state, finished) = complete(&running, &S, end + 3000).unwrap();
        assert_eq!(
            finished,
            FinishedPhase {
                phase: Phase::Focus,
                started_at: t0(),
                ended_at: end,
                minutes: 25,
                task: None,
                next: Phase::Short,
                next_minutes: 5,
                started: true
            }
        );
        assert_eq!(
            (state.phase, state.status, state.started_at, state.ends_at, state.round),
            (Phase::Short, Status::Running, Some(end), Some(end + 5 * M), 1)
        );
        let (late, finished) = complete(&running, &S, end + LATE_LIMIT + 1).unwrap();
        assert!(!finished.started);
        assert_eq!(late, TimerState { phase: Phase::Short, round: 1, waiting: true, ..TimerState::default() });
    }

    #[test]
    fn skips_resets_and_restores() {
        let running = start(&link(&TimerState::default(), Some(task())), &S, t0());
        let skipped = skip(&running, &S, t0() + M);
        assert_eq!((skipped.phase, skipped.status, skipped.round, skipped.task.clone()), (Phase::Short, Status::Running, 1, Some(task())));
        let idle_skip = skip(&TimerState::default(), &S, t0());
        assert_eq!((idle_skip.phase, idle_skip.status), (Phase::Short, Status::Idle));
        assert_eq!(reset(&running), TimerState { task: Some(task()), ..TimerState::default() });
        assert_eq!(select(&running, Phase::Long), running);
        assert_eq!(
            select(&pause(&running, t0()), Phase::Long),
            TimerState { phase: Phase::Long, task: Some(task()), ..TimerState::default() }
        );
        assert!(link(&running, None).task.is_none());
        assert_eq!(TimerState::restore(&running.to_json()), running);
        assert_eq!(TimerState::restore(&pause(&running, t0() + M).to_json()), pause(&running, t0() + M));
        assert_eq!(
            TimerState::restore(&json!({ "phase": "nap", "status": "running", "round": -3, "task": { "path": 1 } })),
            TimerState::default()
        );
        assert_eq!(TimerState::restore(&json!("junk")), TimerState::default());
    }

    #[test]
    fn formats_the_time_left() {
        assert_eq!(clock(25 * M), "25:00");
        assert_eq!(clock(24 * M + 59_001), "25:00");
        assert_eq!(clock(59_000), "0:59");
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(90 * M), "1:30:00");
    }

    // tests/pomodoro.test.ts › focus log
    #[test]
    fn writes_and_reads_sessions() {
        let plain = format_session(t0() + 40_000, t0() + 25 * M + 40_000, 25, Some("Write the report"), ZONE);
        assert_eq!(plain, "- 🍅 09:00–09:25 Write the report");
        let paused = format_session(t0(), t0() + 40 * M, 25, None, ZONE);
        assert_eq!(paused, "- 🍅 09:00–09:40 ⏱ 25m");
        let parsed = parse_sessions(&format!("{plain}\n{paused}\n* 🍅 23:50-00:15 Late [[Project]]"));
        assert_eq!(
            parsed,
            vec![
                LoggedSession { start: "09:00".into(), end: "09:25".into(), minutes: 25, title: "Write the report".into(), line: 0 },
                LoggedSession { start: "09:00".into(), end: "09:40".into(), minutes: 25, title: String::new(), line: 1 },
                LoggedSession { start: "23:50".into(), end: "00:15".into(), minutes: 25, title: "Late [[Project]]".into(), line: 2 },
            ]
        );
        assert_eq!(span("23:50", "00:15"), 25);
        let note = "---\nx: \"- 🍅 09:00–09:25 yaml\"\n---\n```\n- 🍅 09:00–09:25 code\n```\n- 🍅 at some point\n- 🍅 10:00–10:25 Real";
        assert_eq!(parse_sessions(note).iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Real"]);
    }

    #[test]
    fn appends_after_the_last_entry() {
        let note = "---\ndate: \"2026-09-27\"\n---\n# Pomodoro · Sunday, September 27, 2026\n\n- 🍅 09:00–09:25 One\n\nA thought about the morning.\n";
        assert_eq!(append_session(note, "- 🍅 09:30–09:55 Two"), note.replace("One\n", "One\n- 🍅 09:30–09:55 Two\n"));
        assert_eq!(append_session("# Pomodoro\n", "- 🍅 09:00–09:25 One"), "# Pomodoro\n\n- 🍅 09:00–09:25 One\n");
        assert_eq!(append_session("", "- 🍅 09:00–09:25 One"), "- 🍅 09:00–09:25 One\n");
        assert_eq!(
            append_session("```\n- 🍅 09:00–09:25 code\n```\n", "- 🍅 10:00–10:25 Two"),
            "```\n- 🍅 09:00–09:25 code\n```\n\n- 🍅 10:00–10:25 Two\n"
        );
        assert_eq!(pomodoro_note_path("", "2026-09-27"), "Pomodoro/2026-09-27 Pomodoro.md");
        assert_eq!(pomodoro_note_path("/Areas/Focus/", "2026-09-27"), "Areas/Focus/2026-09-27 Pomodoro.md");
        assert_eq!(pomodoro_note_title("2026-09-27"), "# Pomodoro · Sunday, September 27, 2026");
    }

    // tests/pomodoro.test.ts › pomodoro settings
    #[test]
    fn profiles_and_their_validation() {
        let profiles = default_profiles();
        assert_eq!(
            profiles.iter().map(|p| (p.name.as_str(), p.focus, p.short, p.long)).collect::<Vec<_>>(),
            [("Classic", 25, 5, 15), ("Deep work", 50, 10, 15)]
        );
        assert_eq!(active_profile(&profiles, "deep-work").unwrap().focus, 50);
        assert_eq!(active_profile(&profiles, "deleted").unwrap().id, "classic");
        let reading = Profile { id: "reading".into(), name: "Reading".into(), focus: 40, short: 8, long: 20 };
        assert!(validate_profiles(&[reading.clone()]).is_ok());
        assert!(validate_profiles(&[]).is_err());
        assert!(validate_profiles(&[reading.clone(), reading.clone()]).unwrap_err().contains("unique"));
        assert!(validate_profiles(&[Profile { focus: 0, ..reading.clone() }]).is_err());
        assert!(validate_profiles(&[Profile { name: " ".into(), ..reading.clone() }]).is_err());
        assert!(validate_profiles(&[Profile { id: "Bad id".into(), ..reading }]).is_err());
    }

    // tests/pomodoro.test.ts › Pomodoro task picker
    #[test]
    fn picks_tasks_in_todays_order() {
        let tasks = parse_task_note(
            "Tasks/Day plans.md",
            "- [ ] Work block 1 (July) ⏰ 11:00 ⏱ 3h 📅 2026-07-16\n- [ ] Old errand 📅 2026-09-30\n- [ ] Shower 🔁 every day ⏰ 10:30 ⏱ 15m 📅 2026-07-01 🆔 shower\n- [ ] Work block 🔁 every day ⏰ 13:00 ⏱ 3h 📅 2026-07-01 🆔 work\n- [ ] Dinner 🔁 every day ⏰ 19:00 ⏱ 35m 📅 2026-07-01 🆔 dinner\n- [ ] Walk 🔁 every day ⏰ 09:00 📅 2026-07-01 🆔 walk\n- [ ] Read paper\n- [ ] Call bank 📅 2026-10-06\n- [ ] Pack bag 📅 2026-10-04",
        )
        .tasks;
        let at = "2026-10-04T00:00:00.000Z";
        let data = with_exception(
            &TaskData::default(),
            "work",
            "2026-10-04",
            Some(Change::Move { date: None, time: Some("12:15".into()), duration: Some(140) }),
            at,
        );
        let data = with_exception(&data, "walk", "2026-10-04", Some(Change::Skip), at);
        let data = with_completion(&data, "shower", "2026-10-04", at);
        let ledger = LedgerIndex::new(&data);
        let pick = |now: &str, query: &str| -> Vec<String> {
            focus_candidates(&tasks, &ledger, "2026-10-04", now, query, 60)
                .iter()
                .map(|c| {
                    format!(
                        "{}@{}{}",
                        c.task.title,
                        c.date.clone().unwrap_or_else(|| "-".into()),
                        c.time.as_ref().map_or(String::new(), |t| format!(" {t}"))
                    )
                })
                .collect()
        };
        assert_eq!(
            pick("13:00", ""),
            [
                "Work block@2026-10-04 12:15",
                "Dinner@2026-10-04 19:00",
                "Pack bag@2026-10-04",
                "Old errand@2026-09-30",
                "Walk@2026-10-05 09:00",
                "Shower@2026-10-05 10:30",
                "Call bank@2026-10-06",
                "Read paper@-"
            ]
        );
        assert_eq!(pick("20:00", "")[..3], ["Pack bag@2026-10-04", "Work block@2026-10-04 12:15", "Dinner@2026-10-04 19:00"]);
        assert_eq!(pick("13:00", "work"), ["Work block@2026-10-04 12:15", "Work block 1 (July)@2026-07-16 11:00"]);
    }
}
