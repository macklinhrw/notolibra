//! A task note (a project, or the inbox), ported from `src/tasks/document.ts`
//! and `src/tasks/ids.ts`. It is ordinary Markdown: `##` headings are
//! sections, nested checkboxes are sub-tasks, and indented text or plain
//! bullets directly under a task are its description. A leading `#` heading
//! is the note's title, not a section. Edits are pure text functions, each
//! locating its task by id first, then by its exact line text.

use crate::TASK_CHANGED;
use crate::ledger::{ExceptionKind, Ledger};
use crate::occurrences::{date_after, open_date};
use crate::task::{NewTask, TaskLine, TaskPatch, format_task_line, parse_task_line, update_task_line};
use note_model::calendar;
use note_model::recurrence::{Recurrence, format_recurrence, parse_recurrence};
use regex::Regex;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub struct TaskEntry {
    pub line_fields: TaskLine,
    pub path: String,
    /// Line of the task (0-based), and its exact text.
    pub line: usize,
    pub raw: String,
    /// Byte offset of the task line in the note.
    pub offset: usize,
    /// Line after the task's subtree.
    pub end: usize,
    pub depth: usize,
    /// Line of the enclosing task.
    pub parent: Option<usize>,
    pub section: Option<String>,
    pub description: String,
    /// The rule, when the task repeats and its rule reads (`ruleOf`).
    pub rule: Option<Recurrence>,
}

impl std::ops::Deref for TaskEntry {
    type Target = TaskLine;
    fn deref(&self) -> &TaskLine {
        &self.line_fields
    }
}

impl TaskEntry {
    pub fn reference(&self) -> TaskRef {
        TaskRef { path: self.path.clone(), line: self.line, raw: self.raw.clone(), id: self.id.clone() }
    }

    /// `taskKey`: `path:line`.
    pub fn key(&self) -> String {
        format!("{}:{}", self.path, self.line)
    }

    /// A routine: a timed repeating task (`isRoutine`).
    pub fn is_routine(&self) -> bool {
        self.time.is_some() && self.rule.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskSection {
    pub title: String,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskNote {
    pub path: String,
    pub tasks: Vec<Arc<TaskEntry>>,
    pub sections: Vec<TaskSection>,
    /// The note's indentation unit: a tab, two or four spaces.
    pub indent: String,
}

/// Where a task was: its id when it has one, else its line and exact text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TaskRef {
    pub path: String,
    /// `usize::MAX` for a task known only by its id.
    pub line: usize,
    pub raw: String,
    pub id: Option<String>,
}

impl TaskRef {
    pub fn by_id(path: &str, id: &str) -> TaskRef {
        TaskRef { path: path.to_owned(), line: usize::MAX, raw: String::new(), id: Some(id.to_owned()) }
    }
}

pub type Result<T> = std::result::Result<T, String>;

fn changed<T>() -> Result<T> {
    Err(TASK_CHANGED.to_owned())
}

pub fn eol_of(content: &str) -> &'static str {
    if content.contains("\r\n") { "\r\n" } else { "\n" }
}

fn leading(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// `width`: tabs count to the next multiple of four.
fn width(indent: &str) -> usize {
    indent.chars().fold(0, |sum, c| sum + if c == '\t' { 4 - sum % 4 } else { 1 })
}

fn list_item() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(\s*)(?:[-*+]|[0-9]+[.)])(?:\s|$)").unwrap())
}

fn heading() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(#{1,6})\s+(.*?)\s*#*\s*$").unwrap())
}

fn fence() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^\s*(```|~~~)").unwrap())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Blank,
    Code,
    Meta,
    Heading,
    List,
    Text,
}

#[derive(Clone, Debug)]
struct Scan {
    kind: Kind,
    indent: usize,
    level: usize,
    title: String,
}

/// Classifies every line once: frontmatter, fenced code and `%%` comments
/// are opaque.
fn scan(lines: &[String]) -> Vec<Scan> {
    let mut result = Vec::with_capacity(lines.len());
    let item = |kind, indent| Scan { kind, indent, level: 0, title: String::new() };
    let mut index = 0;
    if lines.first().is_some_and(|l| l.trim() == "---")
        && let Some(close) = lines.iter().enumerate().skip(1).find(|(_, l)| l.trim() == "---" || l.trim() == "...").map(|(i, _)| i)
    {
        while index <= close {
            result.push(item(Kind::Meta, 0));
            index += 1;
        }
    }
    let mut code: Option<String> = None;
    let mut comment = false;
    while index < lines.len() {
        let line = &lines[index];
        let indent = width(leading(line));
        index += 1;
        if let Some(open) = &code {
            if line.trim().starts_with(open.as_str()) {
                code = None;
            }
            result.push(item(Kind::Code, indent));
            continue;
        }
        if comment {
            if line.contains("%%") {
                comment = false;
            }
            result.push(item(Kind::Meta, indent));
            continue;
        }
        if let Some(captures) = fence().captures(line) {
            code = Some(captures[1].to_owned());
            result.push(item(Kind::Code, indent));
            continue;
        }
        let trimmed = line.trim();
        if trimmed.starts_with("%%") && !trimmed[2..].contains("%%") {
            comment = true;
            result.push(item(Kind::Meta, indent));
            continue;
        }
        if trimmed.is_empty() {
            result.push(item(Kind::Blank, indent));
            continue;
        }
        if indent < 4
            && let Some(captures) = heading().captures(line)
        {
            result.push(Scan { kind: Kind::Heading, indent, level: captures[1].len(), title: captures[2].to_owned() });
            continue;
        }
        result.push(item(if list_item().is_match(line) { Kind::List } else { Kind::Text }, indent));
    }
    result
}

fn indent_unit(lines: &[String], kinds: &[Scan]) -> String {
    for (index, kind) in kinds.iter().enumerate() {
        if kind.kind != Kind::List || kind.indent == 0 {
            continue;
        }
        let lead = leading(&lines[index]);
        return if lead.starts_with('\t') {
            "\t".into()
        } else if lead.len() >= 4 {
            "    ".into()
        } else {
            "  ".into()
        };
    }
    "\t".into()
}

struct Open {
    indent: usize,
    task: Option<usize>,
    describing: bool,
    description_end: usize,
    description: Vec<String>,
}

fn dedent(lines: &[String]) -> String {
    let used: Vec<&String> = lines.iter().filter(|l| !l.trim().is_empty()).collect();
    if used.is_empty() {
        return String::new();
    }
    let least = used.iter().map(|l| leading(l).len()).min().unwrap_or(0);
    lines.iter().map(|l| l.get(least..).unwrap_or("")).collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// `parseTaskNote`.
pub fn parse_task_note(path: &str, content: &str) -> TaskNote {
    let eol = eol_of(content);
    let lines: Vec<String> = content.split(eol).map(str::to_owned).collect();
    let kinds = scan(&lines);
    let mut tasks: Vec<TaskEntry> = Vec::new();
    let mut sections: Vec<TaskSection> = Vec::new();
    let mut offsets = Vec::with_capacity(lines.len());
    let mut offset = 0;
    for line in &lines {
        offsets.push(offset);
        offset += line.len() + eol.len();
    }
    let mut section: Option<String> = None;
    let mut titled = false;
    let mut stack: Vec<Open> = Vec::new();
    fn close(items: &[Open], tasks: &mut [TaskEntry]) {
        for item in items {
            if let Some(task) = item.task {
                tasks[task].description = dedent(&item.description[..item.description_end]);
            }
        }
    }
    for (index, kind) in kinds.iter().enumerate() {
        let line = &lines[index];
        if kind.kind == Kind::Meta || (kind.kind == Kind::Code && stack.is_empty()) {
            continue;
        }
        if kind.kind == Kind::Blank {
            for item in stack.iter_mut().filter(|item| item.describing) {
                item.description.push(String::new());
            }
            continue;
        }
        if kind.kind == Kind::Heading {
            close(&stack, &mut tasks);
            stack.clear();
            // A first-level heading before any section is the document's title.
            if kind.level == 1 && !titled && sections.is_empty() {
                titled = true;
                continue;
            }
            section = Some(kind.title.clone());
            sections.push(TaskSection { title: kind.title.clone(), line: index });
            continue;
        }
        if kind.kind == Kind::Text && kind.indent == 0 {
            close(&stack, &mut tasks);
            stack.clear();
            continue;
        }
        let mut popped = Vec::new();
        while stack.last().is_some_and(|item| item.indent >= kind.indent) {
            popped.push(stack.pop().unwrap());
        }
        close(&popped, &mut tasks);
        for item in &stack {
            if let Some(task) = item.task {
                tasks[task].end = index + 1;
            }
        }
        let owner = stack.iter().rposition(|item| item.task.is_some());
        let parsed = if kind.kind == Kind::List { parse_task_line(line) } else { None };
        let Some(parsed) = parsed else {
            if let Some(owner) = owner
                && stack[owner].describing
            {
                stack[owner].description.push(line.clone());
                stack[owner].description_end = stack[owner].description.len();
            }
            if kind.kind == Kind::List {
                stack.push(Open { indent: kind.indent, task: None, describing: false, description_end: 0, description: Vec::new() });
            }
            continue;
        };
        if let Some(owner) = owner {
            stack[owner].describing = false;
        }
        let rule = parsed.recurrence.as_deref().and_then(parse_recurrence);
        let entry = TaskEntry {
            line_fields: parsed,
            path: path.to_owned(),
            line: index,
            raw: line.clone(),
            offset: offsets[index],
            end: index + 1,
            depth: stack.iter().filter(|item| item.task.is_some()).count(),
            parent: owner.and_then(|owner| stack[owner].task).map(|task| tasks[task].line),
            section: section.clone(),
            description: String::new(),
            rule,
        };
        tasks.push(entry);
        stack.push(Open {
            indent: kind.indent,
            task: Some(tasks.len() - 1),
            describing: true,
            description_end: 0,
            description: Vec::new(),
        });
    }
    close(&stack, &mut tasks);
    // Trailing blank lines are outside a subtree.
    for task in &mut tasks {
        while task.end > task.line + 1 && lines[task.end - 1].trim().is_empty() {
            task.end -= 1;
        }
    }
    TaskNote { path: path.to_owned(), tasks: tasks.into_iter().map(Arc::new).collect(), sections, indent: indent_unit(&lines, &kinds) }
}

fn locate(lines: &[String], reference: &TaskRef) -> Result<usize> {
    // An id finds the task however its line changed.
    if let Some(id) = &reference.id {
        if lines.get(reference.line).and_then(|l| parse_task_line(l)).and_then(|t| t.id).as_deref() == Some(id.as_str()) {
            return Ok(reference.line);
        }
        if let Some(found) =
            lines.iter().position(|l| l.contains(id.as_str()) && parse_task_line(l).and_then(|t| t.id).as_deref() == Some(id.as_str()))
        {
            return Ok(found);
        }
    }
    if lines.get(reference.line) == Some(&reference.raw) {
        return Ok(reference.line);
    }
    let target = reference.line as i64;
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| **l == reference.raw)
        .map(|(i, _)| i)
        .min_by_key(|i| ((*i as i64) - target).abs())
        .ok_or_else(|| TASK_CHANGED.to_owned())
}

struct At {
    lines: Vec<String>,
    eol: &'static str,
    task: Arc<TaskEntry>,
    note: TaskNote,
}

fn entry_at(path: &str, content: &str, reference: &TaskRef) -> Result<At> {
    let eol = eol_of(content);
    let lines: Vec<String> = content.split(eol).map(str::to_owned).collect();
    let line = locate(&lines, reference)?;
    let note = parse_task_note(path, content);
    let Some(task) = note.tasks.iter().find(|t| t.line == line).cloned() else { return changed() };
    Ok(At { lines, eol, task, note })
}

const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// `newTaskId`: six lowercase letters and digits, not all digits, not taken.
pub fn new_task_id(taken: Option<&HashSet<String>>) -> String {
    loop {
        let mut bytes = [0u8; 6];
        let _ = getrandom::fill(&mut bytes);
        let id: String = bytes.iter().map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect();
        if id.bytes().all(|b| b.is_ascii_digit()) || taken.is_some_and(|t| t.contains(&id)) {
            continue;
        }
        return id;
    }
}

/// `withTaskIds`: gives every task without an id, or repeating one taken
/// earlier (a copied line), a new id. `taken` gains this note's ids.
/// `None` when every task already had its own.
pub fn with_task_ids(path: &str, content: &str, taken: &mut HashSet<String>) -> Option<String> {
    let note = parse_task_note(path, content);
    let eol = eol_of(content);
    let mut lines: Option<Vec<String>> = None;
    for task in &note.tasks {
        if let Some(id) = &task.id
            && !taken.contains(id)
        {
            taken.insert(id.clone());
            continue;
        }
        let id = new_task_id(Some(taken));
        taken.insert(id.clone());
        let lines = lines.get_or_insert_with(|| content.split(eol).map(str::to_owned).collect());
        lines[task.line] = update_task_line(&lines[task.line], &TaskPatch { id: Some(Some(id)), ..TaskPatch::default() });
    }
    lines.map(|lines| lines.join(eol))
}

/// What a toggle did, for the completion ledger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToggleResult {
    pub content: String,
    pub id: String,
    /// The occurrence date the ledger records or withdraws.
    pub day: String,
    pub completed: bool,
    /// A repeating task's new date.
    pub next: Option<String>,
    /// Sub-tasks completed along with a one-off task.
    pub also: Vec<(String, String)>,
    /// One occurrence of a repeating task, rather than the task as a whole.
    pub occurrence: bool,
}

fn ensure_id(lines: &mut [String], task: &TaskEntry) -> String {
    if let Some(id) = &task.id {
        return id.clone();
    }
    let id = new_task_id(None);
    lines[task.line] = update_task_line(&lines[task.line], &TaskPatch { id: Some(Some(id.clone())), ..TaskPatch::default() });
    id
}

/// The ledger with one more occurrence done (`doneOn`) or skipped.
struct Overlay<'a> {
    base: &'a dyn Ledger,
    task: &'a str,
    day: &'a str,
    skip: bool,
}

impl Ledger for Overlay<'_> {
    fn is_done(&self, task: &str, day: &str) -> bool {
        (!self.skip && task == self.task && day == self.day) || self.base.is_done(task, day)
    }
    fn exception(&self, task: &str, day: &str) -> Option<crate::ledger::Exception> {
        if self.skip && task == self.task && day == self.day {
            return Some(crate::ledger::Exception { kind: ExceptionKind::Skip, date: None, time: None, duration: None });
        }
        self.base.exception(task, day)
    }
    fn recorded(&self, task: &str) -> crate::ledger::Recorded {
        self.base.recorded(task)
    }
}

fn set(field: &str) -> Option<Option<String>> {
    Some(Some(field.to_owned()))
}

/// `toggleTask`: completes or reopens a task. A repeating task completes one
/// occurrence (`day`, else the one lists show it under) and moves to its
/// next open date, reopening its sub-tasks; a series past its end completes
/// for good. Completing any other task completes its open sub-tasks too.
pub fn toggle_task(
    path: &str,
    content: &str,
    reference: &TaskRef,
    today: &str,
    day: Option<&str>,
    ledger: &dyn Ledger,
) -> Result<ToggleResult> {
    let At { mut lines, eol, task, note } = entry_at(path, content, reference)?;
    let inside: Vec<Arc<TaskEntry>> = note.tasks.iter().filter(|t| t.line > task.line && t.line < task.end).cloned().collect();
    let id = ensure_id(&mut lines, &task);
    if let (Some(rule), Some(date)) = (&task.rule, &task.date)
        && !task.completed
    {
        let day = day.map(str::to_owned).or_else(|| open_date(&task, ledger, today)).unwrap_or_else(|| date.clone());
        if ledger.is_done(&id, &day) {
            // Reopening an occurrence not yet past makes it the next one again.
            if day.as_str() < date.as_str() && day.as_str() >= today {
                lines[task.line] = update_task_line(&lines[task.line], &TaskPatch { date: set(&day), ..TaskPatch::default() });
            }
            return Ok(ToggleResult {
                content: lines.join(eol),
                id,
                day,
                completed: false,
                next: None,
                also: Vec::new(),
                occurrence: true,
            });
        }
        if day != *date && Some(&day) != open_date(&task, ledger, today).as_ref() {
            return Ok(ToggleResult { content: lines.join(eol), id, day, completed: true, next: None, also: Vec::new(), occurrence: true });
        }
        let overlay = Overlay { base: ledger, task: &id, day: &day, skip: false };
        let next = date_after(&task, rule, &overlay, &day, today);
        lines[task.line] = update_task_line(
            &lines[task.line],
            &match &next {
                Some(next) => TaskPatch { date: set(next), ..TaskPatch::default() },
                None => TaskPatch { completed: Some(true), done: set(today), ..TaskPatch::default() },
            },
        );
        if next.is_some() {
            for item in &inside {
                if item.completed {
                    lines[item.line] = update_task_line(
                        &lines[item.line],
                        &TaskPatch { completed: Some(false), done: Some(None), ..TaskPatch::default() },
                    );
                }
            }
        }
        return Ok(ToggleResult { content: lines.join(eol), id, day, completed: true, next, also: Vec::new(), occurrence: true });
    }
    if task.completed {
        lines[task.line] =
            update_task_line(&lines[task.line], &TaskPatch { completed: Some(false), done: Some(None), ..TaskPatch::default() });
        let day = task.date.clone().or_else(|| task.done.clone()).unwrap_or_else(|| today.to_owned());
        return Ok(ToggleResult { content: lines.join(eol), id, day, completed: false, next: None, also: Vec::new(), occurrence: false });
    }
    lines[task.line] = update_task_line(&lines[task.line], &TaskPatch { completed: Some(true), done: set(today), ..TaskPatch::default() });
    let mut also = Vec::new();
    for item in &inside {
        if !item.completed {
            lines[item.line] =
                update_task_line(&lines[item.line], &TaskPatch { completed: Some(true), done: set(today), ..TaskPatch::default() });
            let sub = ensure_id(&mut lines, item);
            also.push((sub, item.date.clone().unwrap_or_else(|| today.to_owned())));
        }
    }
    let day = task.date.clone().unwrap_or_else(|| today.to_owned());
    Ok(ToggleResult { content: lines.join(eol), id, day, completed: true, next: None, also, occurrence: false })
}

/// `withId`: gives a task an id if it has none.
pub fn with_id(path: &str, content: &str, reference: &TaskRef) -> Result<(String, String)> {
    let At { mut lines, eol, task, .. } = entry_at(path, content, reference)?;
    let id = ensure_id(&mut lines, &task);
    Ok((lines.join(eol), id))
}

/// `afterSkip`: once an occurrence is skipped, the task's next open date
/// moves past it, as completing it would; restoring one the date had passed
/// brings the date back to it.
pub fn after_skip(
    path: &str,
    content: &str,
    reference: &TaskRef,
    day: &str,
    skipped: bool,
    today: &str,
    ledger: &dyn Ledger,
) -> Result<(String, String)> {
    let At { mut lines, eol, task, .. } = entry_at(path, content, reference)?;
    let id = ensure_id(&mut lines, &task);
    if let (Some(rule), Some(date)) = (&task.rule, &task.date)
        && !task.completed
    {
        if skipped && (day == date.as_str() || open_date(&task, ledger, today).as_deref() == Some(day)) {
            let overlay = Overlay { base: ledger, task: &id, day, skip: true };
            if let Some(next) = date_after(&task, rule, &overlay, day, today) {
                lines[task.line] = update_task_line(&lines[task.line], &TaskPatch { date: set(&next), ..TaskPatch::default() });
            }
        } else if !skipped && day < date.as_str() && day >= today {
            lines[task.line] = update_task_line(&lines[task.line], &TaskPatch { date: set(day), ..TaskPatch::default() });
        }
    }
    Ok((lines.join(eol), id))
}

fn checkbox_open() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(\s*(?:[-*+]|[0-9]+[.)])\s+)\[[^\]]\]").unwrap())
}

/// `splitSeries` ("this and following"): the series ends the day before
/// `day`, and a copy with the change carries on from `day` with its own id.
pub fn split_series(path: &str, content: &str, reference: &TaskRef, day: &str, patch: &TaskPatch) -> Result<(String, String)> {
    let At { mut lines, eol, task, .. } = entry_at(path, content, reference)?;
    let kept = ensure_id(&mut lines, &task);
    let Some(rule) = task.rule.clone() else { return changed() };
    let with_date =
        |patch: &TaskPatch| TaskPatch { date: Some(Some(patch.date.clone().flatten().unwrap_or_else(|| day.to_owned()))), ..patch.clone() };
    // Nothing of the old series is left when it would end before its next date: change it whole.
    if day <= task.date.as_deref().unwrap_or(day) {
        lines[task.line] = update_task_line(&lines[task.line], &with_date(patch));
        return Ok((lines.join(eol), kept));
    }
    let id = new_task_id(None);
    let reset = checkbox_open().replace(&lines[task.line], "$1[ ]").into_owned();
    let copy = update_task_line(&reset, &TaskPatch { id: Some(Some(id.clone())), done: Some(None), ..with_date(patch) });
    let until = Recurrence { until: calendar::add_days(day, -1), ..rule };
    lines[task.line] =
        update_task_line(&lines[task.line], &TaskPatch { recurrence: Some(Some(format_recurrence(&until))), ..TaskPatch::default() });
    lines.insert(task.end, copy);
    Ok((lines.join(eol), id))
}

/// `updateTask`: changes a task's fields, and its description when given.
pub fn update_task(path: &str, content: &str, reference: &TaskRef, patch: &TaskPatch, description: Option<&str>) -> Result<String> {
    let At { mut lines, eol, task, note } = entry_at(path, content, reference)?;
    let updated = update_task_line(&lines[task.line], patch);
    let Some(description) = description.filter(|d| d.trim() != task.description.trim()) else {
        lines[task.line] = updated;
        return Ok(lines.join(eol));
    };
    // The description is the run of non-task lines right under the task.
    let first = note.tasks.iter().find(|t| t.line > task.line && t.line < task.end).map_or(task.end, |t| t.line);
    let mut to = first;
    while to > task.line + 1 && lines[to - 1].trim().is_empty() {
        to -= 1;
    }
    let indent = format!("{}{}", task.indent, note.indent);
    let text: Vec<String> = if description.trim().is_empty() {
        Vec::new()
    } else {
        description
            .trim()
            .split('\n')
            .map(|l| l.trim_end_matches('\r'))
            .map(|l| if l.trim().is_empty() { String::new() } else { format!("{indent}{l}") })
            .collect()
    };
    let mut replacement = vec![updated];
    replacement.extend(text);
    lines.splice(task.line..to, replacement);
    Ok(lines.join(eol))
}

pub fn delete_task(path: &str, content: &str, reference: &TaskRef) -> Result<String> {
    let At { mut lines, eol, task, .. } = entry_at(path, content, reference)?;
    lines.drain(task.line..task.end);
    Ok(lines.join(eol))
}

/// Where new lines go: after a parent's subtree, before a sibling, or at
/// the end of a section.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    pub section: Option<String>,
    pub parent: Option<TaskRef>,
    pub before: Option<TaskRef>,
}

impl Placement {
    pub fn section(section: Option<&str>) -> Placement {
        Placement { section: section.map(str::to_owned), ..Placement::default() }
    }
}

enum Point {
    At { index: usize, indent: String, gap: bool },
    Append(String),
}

fn insertion_point(path: &str, content: &str, lines: &[String], at: &Placement) -> Result<Point> {
    let note = parse_task_note(path, content);
    let kinds = scan(lines);
    if let Some(before) = &at.before {
        let line = locate(lines, before)?;
        if let Some(task) = note.tasks.iter().find(|t| t.line == line) {
            return Ok(Point::At { index: line, indent: task.indent.clone(), gap: false });
        }
    }
    if let Some(parent) = &at.parent {
        let line = locate(lines, parent)?;
        let Some(task) = note.tasks.iter().find(|t| t.line == line) else { return changed() };
        return Ok(Point::At { index: task.end, indent: format!("{}{}", task.indent, note.indent), gap: false });
    }
    let section = at.section.as_ref().and_then(|title| note.sections.iter().find(|s| &s.title == title));
    if let (Some(title), None) = (&at.section, section) {
        return Ok(Point::Append(title.clone()));
    }
    // New tasks join the section's list, even when prose or code follows it.
    let first_section = note.sections.first().map_or(lines.len(), |s| s.line);
    let last_task = note
        .tasks
        .iter()
        .filter(|t| t.depth == 0 && t.section.as_ref() == section.map(|s| &s.title) && (section.is_some() || t.line < first_section))
        .last();
    if let Some(task) = last_task {
        return Ok(Point::At { index: task.end, indent: task.indent.clone(), gap: false });
    }
    let start = match section {
        Some(section) => section.line + 1,
        None => {
            kinds.iter().enumerate().filter(|(i, k)| k.kind == Kind::Meta && *i < first_section).map(|(i, _)| i + 1).last().unwrap_or(0)
        }
    };
    let after = section.map_or(-1, |s| s.line as i64);
    let next = note.sections.iter().find(|s| s.line as i64 > after).map_or(lines.len(), |s| s.line);
    let mut last = next;
    while last > start && lines[last - 1].trim().is_empty() {
        last -= 1;
    }
    // After a leading title heading, keep a blank line before the list.
    let previous = if last > 0 { kinds.get(last - 1) } else { None };
    let gap =
        last > 0 && previous.is_some_and(|p| p.kind == Kind::Text || p.kind == Kind::Code || (p.kind == Kind::Heading && p.level == 1));
    Ok(Point::At { index: last, indent: String::new(), gap })
}

fn insert_lines(path: &str, content: &str, at: &Placement, block: impl FnOnce(&str) -> Vec<String>) -> Result<String> {
    let eol = eol_of(content);
    let mut lines: Vec<String> = content.split(eol).map(str::to_owned).collect();
    match insertion_point(path, content, &lines, at)? {
        Point::Append(title) => {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.push(format!("## {title}"));
            lines.extend(block(""));
            lines.push(String::new());
            Ok(lines.join(eol))
        }
        Point::At { index, indent, gap } => {
            let added = block(&indent);
            let count = added.len();
            let mut insert = Vec::new();
            if gap {
                insert.push(String::new());
            }
            insert.extend(added);
            lines.splice(index..index, insert);
            // Keep a heading or paragraph that follows separated from the list.
            let after_at = index + count + usize::from(gap);
            if let Some(after) = lines.get(after_at)
                && !after.trim().is_empty()
                && (heading().is_match(after) || (!list_item().is_match(after) && width(leading(after)) == 0))
            {
                lines.insert(after_at, String::new());
            }
            if index + count + 1 >= lines.len() && lines.last().map(String::as_str) != Some("") {
                lines.push(String::new());
            }
            Ok(lines.join(eol))
        }
    }
}

/// `insertTask`.
pub fn insert_task(path: &str, content: &str, at: &Placement, task: &NewTask, description: &str) -> Result<String> {
    let unit = parse_task_note(path, content).indent;
    insert_lines(path, content, at, |indent| {
        let mut out = vec![format_task_line(task, indent)];
        out.extend(description.trim().split('\n').map(|l| l.trim()).filter(|l| !l.is_empty()).map(|l| format!("{indent}{unit}{l}")));
        out
    })
}

/// `taskBlock`: the task's subtree, re-indented to start at column zero.
pub fn task_block(path: &str, content: &str, reference: &TaskRef) -> Result<Vec<String>> {
    let At { lines, task, .. } = entry_at(path, content, reference)?;
    Ok(lines[task.line..task.end]
        .iter()
        .map(|l| l.strip_prefix(task.indent.as_str()).map_or_else(|| l.trim_start().to_owned(), str::to_owned))
        .collect())
}

/// `insertBlock`: a subtree from [`task_block`], indented for its place.
pub fn insert_block(path: &str, content: &str, at: &Placement, block: &[String]) -> Result<String> {
    insert_lines(path, content, at, |indent| {
        block.iter().map(|l| if l.trim().is_empty() { l.clone() } else { format!("{indent}{l}") }).collect()
    })
}

/// `moveTask`: within one note, with its sub-tasks and description.
pub fn move_task(path: &str, content: &str, reference: &TaskRef, at: &Placement) -> Result<String> {
    let block = task_block(path, content, reference)?;
    let removed = delete_task(path, content, reference)?;
    insert_block(path, &removed, at, &block)
}

/// Lines an in-place edit changed, so it can be undone alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineChange {
    pub line: usize,
    pub before: String,
    pub after: String,
}

/// `changedLines`.
pub fn changed_lines(before: &str, after: &str) -> Vec<LineChange> {
    let eol = eol_of(before);
    let old: Vec<&str> = before.split(eol).collect();
    let next: Vec<&str> = after.split(eol).collect();
    if old.len() != next.len() {
        return Vec::new();
    }
    old.iter()
        .zip(&next)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(line, (a, b))| LineChange { line, before: (*a).to_owned(), after: (*b).to_owned() })
        .collect()
}

/// `revertLines`: restores changed lines still exactly as the change left them.
pub fn revert_lines(content: &str, changes: &[LineChange]) -> Result<String> {
    let eol = eol_of(content);
    let mut lines: Vec<String> = content.split(eol).map(str::to_owned).collect();
    for change in changes {
        let at = locate(&lines, &TaskRef { path: String::new(), line: change.line, raw: change.after.clone(), id: None })?;
        lines[at] = change.before.clone();
    }
    Ok(lines.join(eol))
}

/// `addSection`.
pub fn add_section(content: &str, title: &str) -> String {
    let eol = eol_of(content);
    let mut lines: Vec<String> = content.split(eol).map(str::to_owned).collect();
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines.push(format!("## {}", title.trim()));
    lines.push(String::new());
    lines.join(eol)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{LedgerIndex, TaskData, with_completion, with_exception};

    const NOTE: &str = "---\ntags: []\n---\n# Home\n\n- [ ] Loose task 📅 2026-09-26\n\n## Errands\n- [ ] Groceries 🔁 every week 📅 2026-09-26\n  Oat milk, not dairy.\n  - plain detail\n  - [x] Bread ✅ 2026-09-20\n  - [ ] Eggs\n- [ ] Post office\n\n```\n- [ ] not a task\n```\n## Later\nSome paragraph.\n";
    const P: &str = "Tasks/Home.md";

    fn no_ids(text: &str) -> String {
        Regex::new(r" 🆔 [a-z0-9]+").unwrap().replace_all(text, "").into_owned()
    }
    fn empty() -> LedgerIndex {
        LedgerIndex::new(&TaskData::default())
    }
    fn lines(text: &str, range: std::ops::Range<usize>) -> Vec<String> {
        text.split('\n').map(str::to_owned).collect::<Vec<_>>()[range].to_vec()
    }
    fn tail(text: &str, n: usize) -> Vec<String> {
        let all: Vec<String> = text.split('\n').map(str::to_owned).collect();
        all[all.len() - n..].to_vec()
    }

    // tests/tasks.test.ts › task notes
    #[test]
    fn finds_sections_subtasks_and_descriptions() {
        let parsed = parse_task_note(P, NOTE);
        assert_eq!(parsed.sections.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Errands", "Later"]);
        assert_eq!(parsed.indent, "  ");
        let rows: Vec<(String, Option<String>, usize, Option<usize>)> =
            parsed.tasks.iter().map(|t| (t.title.clone(), t.section.clone(), t.depth, t.parent)).collect();
        assert_eq!(
            rows,
            vec![
                ("Loose task".into(), None, 0, None),
                ("Groceries".into(), Some("Errands".into()), 0, None),
                ("Bread".into(), Some("Errands".into()), 1, Some(8)),
                ("Eggs".into(), Some("Errands".into()), 1, Some(8)),
                ("Post office".into(), Some("Errands".into()), 0, None),
            ]
        );
        let groceries = &parsed.tasks[1];
        assert_eq!(groceries.description, "Oat milk, not dairy.\n- plain detail");
        assert_eq!((groceries.line, groceries.end), (8, 13));
    }

    #[test]
    fn completes_reopens_and_advances() {
        let parsed = parse_task_note(P, NOTE);
        let loose = toggle_task(P, NOTE, &parsed.tasks[0].reference(), "2026-09-26", None, &empty()).unwrap();
        let line = loose.content.split('\n').nth(5).unwrap().to_owned();
        assert!(Regex::new(r"^- \[x\] Loose task 📅 2026-09-26 ✅ 2026-09-26 🆔 [a-z0-9]{6}$").unwrap().is_match(&line), "{line}");
        assert!(loose.completed && loose.day == "2026-09-26" && !loose.occurrence);
        assert_eq!(Some(loose.id.clone()), parse_task_line(&line).unwrap().id);
        let reopened =
            toggle_task(P, &loose.content, &TaskRef { path: P.into(), line: 5, raw: line, id: None }, "2026-09-26", None, &empty())
                .unwrap();
        assert_eq!(no_ids(&reopened.content), NOTE);
        let recurring = toggle_task(P, NOTE, &parsed.tasks[1].reference(), "2026-09-26", None, &empty()).unwrap();
        assert_eq!(recurring.next.as_deref(), Some("2026-10-03"));
        assert_eq!(
            lines(&no_ids(&recurring.content), 8..13),
            ["- [ ] Groceries 🔁 every week 📅 2026-10-03", "  Oat milk, not dairy.", "  - plain detail", "  - [ ] Bread", "  - [ ] Eggs"]
        );
    }

    #[test]
    fn undoes_a_completion_without_disturbing_later_edits() {
        let parsed = parse_task_note(P, NOTE);
        let done = toggle_task(P, NOTE, &parsed.tasks[1].reference(), "2026-09-26", None, &empty()).unwrap().content;
        let changes = changed_lines(NOTE, &done);
        assert_eq!(changes.iter().map(|c| c.line).collect::<Vec<_>>(), [8, 11]);
        assert_eq!(revert_lines(&done, &changes).unwrap(), NOTE);
        let edited = done.replace("# Home\n", "# Home\n\nAdded later.\n");
        assert_eq!(revert_lines(&edited, &changes).unwrap(), NOTE.replace("# Home\n", "# Home\n\nAdded later.\n"));
        assert_eq!(revert_lines(&done.replace("2026-10-03", "2026-10-10"), &changes).unwrap_err(), TASK_CHANGED);
    }

    #[test]
    fn rejects_edits_to_a_changed_line() {
        let parsed = parse_task_note(P, NOTE);
        assert_eq!(
            toggle_task(P, &NOTE.replace("Loose task", "Renamed"), &parsed.tasks[0].reference(), "2026-09-26", None, &empty()).unwrap_err(),
            TASK_CHANGED
        );
        let moved =
            toggle_task(P, &NOTE.replace("# Home\n", "# Home\n\nIntro.\n"), &parsed.tasks[0].reference(), "2026-09-26", None, &empty())
                .unwrap();
        assert!(moved.content.contains("- [x] Loose task"));
    }

    #[test]
    fn updates_descriptions_and_deletes_subtrees() {
        let parsed = parse_task_note(P, NOTE);
        let described = update_task(
            P,
            NOTE,
            &parsed.tasks[4].reference(),
            &TaskPatch { priority: Some(1), ..TaskPatch::default() },
            Some("Stamps\nand envelopes"),
        )
        .unwrap();
        assert_eq!(lines(&described, 13..16), ["- [ ] Post office 🔺", "  Stamps", "  and envelopes"]);
        let timed =
            update_task(P, NOTE, &parsed.tasks[1].reference(), &TaskPatch { time: set("07:30"), ..TaskPatch::default() }, None).unwrap();
        assert_eq!(timed.split('\n').nth(8).unwrap(), "- [ ] Groceries ⏰ 07:30 🔁 every week 📅 2026-09-26");
        let replaced = update_task(P, NOTE, &parsed.tasks[1].reference(), &TaskPatch::default(), Some("Soy milk.")).unwrap();
        assert_eq!(
            lines(&replaced, 8..12),
            ["- [ ] Groceries 🔁 every week 📅 2026-09-26", "  Soy milk.", "  - [x] Bread ✅ 2026-09-20", "  - [ ] Eggs"]
        );
        let deleted = delete_task(P, NOTE, &parsed.tasks[1].reference()).unwrap();
        assert_eq!(lines(&deleted, 7..10), ["## Errands", "- [ ] Post office", ""]);
    }

    #[test]
    fn inserts_into_sections_parents_and_new_sections() {
        let parsed = parse_task_note(P, NOTE);
        let t = |title: &str| NewTask::titled(title);
        assert_eq!(
            lines(&insert_task(P, NOTE, &Placement::default(), &t("Top"), "").unwrap(), 5..8),
            ["- [ ] Loose task 📅 2026-09-26", "- [ ] Top", ""]
        );
        assert_eq!(
            lines(&insert_task(P, NOTE, &Placement::section(Some("Errands")), &t("Bank"), "").unwrap(), 13..16),
            ["- [ ] Post office", "- [ ] Bank", ""]
        );
        assert_eq!(
            tail(&insert_task(P, NOTE, &Placement::section(Some("Later")), &t("Paint"), "").unwrap(), 5),
            ["## Later", "Some paragraph.", "", "- [ ] Paint", ""]
        );
        let parent = Placement { parent: Some(parsed.tasks[1].reference()), ..Placement::default() };
        assert_eq!(
            lines(&insert_task(P, NOTE, &parent, &t("Jam"), "strawberry").unwrap(), 11..15),
            ["  - [x] Bread ✅ 2026-09-20", "  - [ ] Eggs", "  - [ ] Jam", "    strawberry"]
        );
        assert!(
            insert_task(P, NOTE, &Placement::section(Some("Someday")), &t("Travel"), "")
                .unwrap()
                .ends_with("Some paragraph.\n\n## Someday\n- [ ] Travel\n")
        );
        assert_eq!(insert_task("Tasks/Inbox.md", "", &Placement::default(), &t("First"), "").unwrap(), "- [ ] First\n");
        assert_eq!(
            insert_task("Tasks/Inbox.md", "---\na: 1\n---\n", &Placement::default(), &t("First"), "").unwrap(),
            "---\na: 1\n---\n- [ ] First\n"
        );
        assert_eq!(insert_task("Tasks/Inbox.md", "# Inbox\n", &Placement::default(), &t("First"), "").unwrap(), "# Inbox\n\n- [ ] First\n");
        assert_eq!(add_section("- [ ] a\n", "Next"), "- [ ] a\n\n## Next\n");
    }

    #[test]
    fn moves_a_task_with_its_subtree() {
        let parsed = parse_task_note(P, NOTE);
        let moved = move_task(P, NOTE, &parsed.tasks[1].reference(), &Placement::section(Some("Later"))).unwrap();
        assert_eq!(
            tail(&moved, 8),
            [
                "Some paragraph.",
                "",
                "- [ ] Groceries 🔁 every week 📅 2026-09-26",
                "  Oat milk, not dairy.",
                "  - plain detail",
                "  - [x] Bread ✅ 2026-09-20",
                "  - [ ] Eggs",
                ""
            ]
        );
        assert_eq!(parse_task_note(P, &moved).tasks.iter().find(|t| t.title == "Eggs").unwrap().section.as_deref(), Some("Later"));
    }

    // tests/task-occurrences.test.ts › task ids
    #[test]
    fn placements_survive_moves_and_edits() {
        let content = "## A\n- [ ] Write up ⏱ 10m 🧱 iv3 2026-11-05 📅 2026-11-05 🆔 wr\n\tNotes here\n## B\n";
        let task = parse_task_note("Tasks/P.md", content).tasks[0].reference();
        let moved = move_task("Tasks/P.md", content, &task, &Placement::section(Some("B"))).unwrap();
        let after = parse_task_note("Tasks/P.md", &moved);
        assert_eq!(after.tasks[0].section.as_deref(), Some("B"));
        assert_eq!(after.tasks[0].block, Some(crate::task::BlockSlot::new("iv3", "2026-11-05")));
        let edited =
            update_task("Tasks/P.md", content, &task, &TaskPatch { duration: Some(Some(20)), ..TaskPatch::default() }, Some("Other notes"))
                .unwrap();
        let edited = parse_task_note("Tasks/P.md", &edited);
        assert_eq!(
            (edited.tasks[0].duration, edited.tasks[0].block.clone(), edited.tasks[0].description.as_str()),
            (Some(20), Some(crate::task::BlockSlot::new("iv3", "2026-11-05")), "Other notes")
        );
    }

    #[test]
    fn gives_missing_or_copied_ids_new_ones() {
        let mut taken: HashSet<String> = ["taken1".to_owned()].into();
        let content = "- [ ] One\n- [ ] Two 🆔 two222\n- [ ] Copy 🆔 two222\n- [ ] Three 🆔 taken1\n";
        let next = with_task_ids("Tasks/A.md", content, &mut taken).unwrap();
        let ids: Vec<String> = parse_task_note("Tasks/A.md", &next).tasks.iter().map(|t| t.id.clone().unwrap()).collect();
        assert_eq!(ids[1], "two222");
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 4);
        assert!(ids.iter().all(|id| Regex::new(r"^[a-z0-9]{1,64}$").unwrap().is_match(id)));
        assert!(with_task_ids("Tasks/A.md", &next, &mut HashSet::new()).is_none());
    }

    const PATH: &str = "Tasks/Routine.md";
    const ROUTINE: &str = "# Routine\n\n- [ ] Shower #care ⏰ 07:30 ⏱ 20m 🔁 every weekday 📅 2026-10-05 🆔 shower\n- [ ] Pay rent 🔁 every month on the 1st 📅 2026-10-01 🆔 rent\n- [ ] Call bank 📅 2026-10-06 🆔 bank\n";

    // tests/task-occurrences.test.ts › occurrences
    #[test]
    fn completes_one_occurrence_and_moves_on() {
        let shower = parse_task_note(PATH, ROUTINE).tasks[0].clone();
        let today = toggle_task(PATH, ROUTINE, &shower.reference(), "2026-10-05", None, &empty()).unwrap();
        assert_eq!(
            (today.id.as_str(), today.day.as_str(), today.completed, today.next.as_deref(), today.occurrence),
            ("shower", "2026-10-05", true, Some("2026-10-06"), true)
        );
        let later = toggle_task(PATH, ROUTINE, &shower.reference(), "2026-10-05", Some("2026-10-08"), &empty()).unwrap();
        assert_eq!((later.day.as_str(), later.completed, later.next.clone()), ("2026-10-08", true, None));
        assert_eq!(later.content, ROUTINE);
        let moved = parse_task_note(PATH, &today.content).tasks[0].clone();
        let done = LedgerIndex::new(&with_completion(&TaskData::default(), "shower", "2026-10-05", "2026-10-05T07:45:00.000Z"));
        let reopened = toggle_task(PATH, &today.content, &moved.reference(), "2026-10-05", Some("2026-10-05"), &done).unwrap();
        assert_eq!((reopened.completed, reopened.day.as_str()), (false, "2026-10-05"));
        assert_eq!(reopened.content, ROUTINE);
    }

    #[test]
    fn finds_a_task_by_id_after_its_line_changed() {
        let shower = parse_task_note(PATH, ROUTINE).tasks[0].clone();
        let edited = ROUTINE.replace("Shower #care", "Cold shower #care").replace("# Routine\n", "# Routine\n\nIntro.\n");
        let reference = TaskRef { path: PATH.into(), line: shower.line, raw: shower.raw.clone(), id: Some("shower".into()) };
        let result = toggle_task(PATH, &edited, &reference, "2026-10-05", None, &empty()).unwrap();
        assert!(result.content.contains("Cold shower #care ⏰ 07:30 ⏱ 20m 🔁 every weekday 📅 2026-10-06 🆔 shower"));
    }

    #[test]
    fn completes_a_series_past_its_end_for_good() {
        let line = "- [ ] Course ⏰ 18:00 🔁 every weekday until 2026-10-06 📅 2026-10-06 🆔 course";
        let task = parse_task_note(PATH, line).tasks[0].clone();
        assert_eq!(
            toggle_task(PATH, line, &task.reference(), "2026-10-06", None, &empty()).unwrap().content,
            "- [x] Course ⏰ 18:00 🔁 every weekday until 2026-10-06 📅 2026-10-06 ✅ 2026-10-06 🆔 course"
        );
    }

    #[test]
    fn moves_the_date_past_a_skip_and_back() {
        let shower = parse_task_note(PATH, ROUTINE).tasks[0].clone();
        let skipped = LedgerIndex::new(&with_exception(
            &TaskData::default(),
            "shower",
            "2026-10-05",
            Some(crate::ledger::Change::Skip),
            "2026-10-05T00:00:00.000Z",
        ));
        let (after, _) = after_skip(PATH, ROUTINE, &shower.reference(), "2026-10-05", true, "2026-10-05", &skipped).unwrap();
        assert!(after.contains("📅 2026-10-06 🆔 shower"));
        let moved = parse_task_note(PATH, &after).tasks[0].clone();
        assert_eq!(after_skip(PATH, &after, &moved.reference(), "2026-10-05", false, "2026-10-05", &empty()).unwrap().0, ROUTINE);
    }

    #[test]
    fn splits_a_series_for_this_and_following() {
        let shower = parse_task_note(PATH, ROUTINE).tasks[0].clone();
        let (content, id) =
            split_series(PATH, ROUTINE, &shower.reference(), "2026-10-12", &TaskPatch { time: set("08:00"), ..TaskPatch::default() })
                .unwrap();
        let lines: Vec<&str> = content.split('\n').collect();
        assert_eq!(lines[2], "- [ ] Shower #care ⏰ 07:30 ⏱ 20m 🔁 every weekday until 2026-10-11 📅 2026-10-05 🆔 shower");
        assert_eq!(lines[3], format!("- [ ] Shower #care ⏰ 08:00 ⏱ 20m 🔁 every weekday 📅 2026-10-12 🆔 {id}"));
        assert_eq!(
            split_series(PATH, ROUTINE, &shower.reference(), "2026-10-05", &TaskPatch { time: set("08:00"), ..TaskPatch::default() })
                .unwrap()
                .1,
            "shower"
        );
    }
}
