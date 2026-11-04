//! The Tasks applet in chat (`src/tasks/agent.ts`, October 3, 2026): Ask
//! chat attaches a view's schedule with a guide to how tasks work here, and
//! the chat's `second_brain` tools read and change tasks through the
//! applet's own actions, so the notes, the completion ledger and Macklin
//! Life sync stay consistent. The tools are defined in
//! `crate::app_tools::tasks`; they run here, on the UI thread.

use super::clock;
use super::notes::AppNotes;
use super::service::{Organize, SyncState};
use chat_runtime::tools::ToolResult;
use gpui_kit::*;
use note_model::recurrence::parse_recurrence;
use organize::actions::Notes as _;
use organize::document::{Placement, TaskEntry};
use organize::engine::{join_title, path_of, project_of, split_title};
use organize::format::{add_days, days_between, long_day};
use organize::index::{TaskIndex, project_name, rules_path};
use organize::ledger::Ledger;
use organize::occurrences::{Occurrence, occurrences_in, open_date};
use organize::task::{NewTask, TaskPatch, display_title, parse_duration};
use serde_json::{Map, Value};
use std::sync::Arc;

/// What the description and the tools read, taken once per call.
struct Live {
    organize: Entity<Organize>,
    index: Arc<TaskIndex>,
    ledger: Arc<organize::ledger::LedgerIndex>,
    today: String,
}

fn live(cx: &mut App) -> Result<Live, String> {
    if crate::appearance::vault(cx).is_none() {
        return Err("No vault is open.".into());
    }
    let organize = Organize::get(cx);
    let (index, ledger) = organize.update(cx, |o, _| (o.index.clone(), o.ledger()));
    Ok(Live { organize, index, ledger, today: clock::today() })
}

fn minutes_of(time: &str) -> i64 {
    let (h, m) = time.split_once(':').unwrap_or(("0", "0"));
    h.parse::<i64>().unwrap_or(0) * 60 + m.parse::<i64>().unwrap_or(0)
}

fn time_of(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn span(item: &Occurrence) -> String {
    let Some(time) = &item.time else { return "all day".into() };
    match item.duration {
        Some(duration) if duration > 0 => format!("{time}–{}", time_of((minutes_of(time) + duration as i64).min(24 * 60 - 1))),
        _ => time.clone(),
    }
}

fn place(index: &TaskIndex, task: &TaskEntry) -> String {
    let project = if task.path == index.inbox { "Inbox".to_owned() } else { project_name(&task.path) };
    match &task.section {
        Some(section) => format!("{project} / {section}"),
        None => project,
    }
}

fn line(index: &TaskIndex, item: &Occurrence) -> String {
    let state = if item.skipped { "skipped" } else if item.done { "done" } else { "open" };
    let task = &item.task;
    let mut notes = Vec::new();
    if item.recurring {
        notes.push(format!("repeats {}", task.recurrence.clone().unwrap_or_default()));
    }
    if item.changed {
        notes.push(format!("moved here from {}", item.day));
    }
    notes.push(place(index, task));
    notes.extend(task.labels.iter().map(|label| format!("#{label}")));
    let occurrence = if item.recurring && item.day != item.date { format!(", occurrence {}", item.day) } else { String::new() };
    format!("- [{state}] {} {} (id {}{occurrence}; {})", span(item), display_title(&task.title), task.id.as_deref().unwrap_or("?"), notes.join(", "))
}

/// One task, for listings.
fn task_line(now: &Live, task: &TaskEntry) -> String {
    let date = open_date(task, now.ledger.as_ref(), &now.today);
    let mut fields = vec![date.map(|d| format!("next {d}")).unwrap_or_else(|| "no date".into())];
    fields.extend(task.time.as_ref().map(|t| format!("at {t}")));
    fields.extend(task.duration.map(|d| format!("{d} min")));
    fields.extend(task.recurrence.as_ref().map(|r| format!("repeats {r}")));
    if task.priority > 0 && task.priority < 4 {
        fields.push(format!("p{}", task.priority));
    }
    fields.push(place(&now.index, task));
    fields.extend(task.labels.iter().map(|label| format!("#{label}")));
    format!("- {}{} (id {}; {})", if task.completed { "[done] " } else { "" }, display_title(&task.title), task.id.as_deref().unwrap_or("?"), fields.join(", "))
}

/// The days' schedule as the chat reads it: each occurrence with its id,
/// time, state and project.
fn schedule(now: &Live, from: &str, to: &str) -> Vec<String> {
    let found = occurrences_in(&now.index.tasks, now.ledger.as_ref(), from, to);
    let mut out = Vec::new();
    let mut day = from.to_owned();
    while day.as_str() <= to {
        let mut items: Vec<&Occurrence> = found.iter().filter(|item| item.date == day).collect();
        items.sort_by(|a, b| a.time.as_deref().unwrap_or("99").cmp(b.time.as_deref().unwrap_or("99")).then_with(|| a.key.cmp(&b.key)));
        out.push(format!("{} ({day}){}:", long_day(&day), if day == now.today { " — today" } else { "" }));
        if items.is_empty() {
            out.push("- nothing scheduled".into());
        }
        out.extend(items.into_iter().map(|item| line(&now.index, item)));
        let next = add_days(&day, 1);
        if next == day {
            break;
        }
        day = next;
    }
    out
}

fn guide(now: &Live, cx: &App) -> String {
    let status = now.organize.read(cx).sync.clone();
    let last = status.last_sync.map(|ms| organize::time::local_hm(ms, clock::zone())).unwrap_or_else(|| "never".into());
    let sync = match status.state {
        SyncState::Off => "Sync with Macklin Life is off; changes stay on this computer.".to_owned(),
        SyncState::Error => format!(
            "Sync with Macklin Life is FAILING ({}); last good sync {last}. Changes are saved here but have not reached the phone: tell the user, and don't say they synced.",
            status.error.unwrap_or_default()
        ),
        _ => format!("Sync with Macklin Life is on (last sync {last}); changes are sent within seconds. Don't claim a change reached the phone unless the status says so."),
    };
    [
        "How tasks work in this vault (use the second_brain task tools to change them):".to_owned(),
        format!("- Tasks are Markdown lines in {}/: the Inbox and one note per project, `##` sections, nested sub-tasks. Each task has a stable id (🆔); refer to tasks by id.", now.index.folder),
        "- A task can be undated, dated (📅), timed (⏰ start, ⏱ length) or repeating (🔁). A repeating task with a time is a routine: it appears on every day of its rule, and 📅 is its next open occurrence.".into(),
        "- An occurrence happened only when the completion ledger records it (task_complete with its date). No record means it did not happen; elapsed time and the schedule are not evidence. Past timed blocks are missed, never overdue; untimed dated to-dos carry forward as overdue.".into(),
        "- Change one day only with task_skip, task_move_occurrence (another day, time or length) and day_reset (undo that day's skips and moves). Change a routine from a day on with task_change_following; change every day with task_update.".into(),
        "- Re-planning a drifted day: keep completed occurrences as history; account for what actually happened; start the first changed block at least five minutes from now, on a five-minute mark; keep blocks in a non-overlapping sequence that ends by the day's last anchor; shorten flexible blocks before dropping any, and skip only what the user cancels.".into(),
        "- Keep tasks atomic: one outcome per task, with sub-tasks or separate tasks for parts that can be done, delayed or skipped on their own.".into(),
        format!("- {sync}"),
        "- After changing tasks, read the day back with tasks_schedule and report the remaining schedule one line per block.".into(),
        format!("- The user's own rules are in {} (below); they take precedence over this guide.", rules_path(&now.index.folder)),
    ]
    .join("\n")
}

/// The user's planning rules: the Tasks applet's Planning rules note, its
/// draft when open. They travel with the Tasks chip.
fn task_rules(now: &Live, cx: &mut App) -> String {
    let path = rules_path(&now.index.folder);
    let vault = now.organize.read(cx).vault.clone();
    let content = AppNotes::new(cx, &vault).read(&path).ok().flatten().unwrap_or_default();
    if content.trim().is_empty() {
        return format!("The user has no planning rules note ({path}) yet. When they state a lasting planning preference, create it with a \"## My rules\" section and add the rule there, so every later plan keeps it.");
    }
    let content = if content.len() > 20_000 {
        let mut end = 20_000;
        while !content.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}\n[truncated; read the file for the rest]", &content[..end])
    } else {
        content
    };
    format!("The user's planning rules ({path}). Follow them over the guide above and your own habits. Add any lasting preference the user states under its \"My rules\" section, editing the note directly:\n{content}")
}

/// A Tasks chip's payload at send (`describeTasks`): the view's days, the
/// guide and the user's rules.
pub fn describe(from: &str, to: &str, project: Option<&str>, cx: &mut App) -> String {
    let now = match live(cx) {
        Ok(now) => now,
        Err(error) => return error,
    };
    let full = organize::time::long_date(&now.today);
    let mut out = vec![format!("now: {full}, {} (today is {})", clock::clock_time(), now.today)];
    if let Some(project) = project.filter(|p| !p.is_empty()) {
        let path = path_of(&now.index, if project == "Inbox" { None } else { Some(project) });
        let tasks: Vec<&Arc<TaskEntry>> = now.index.notes.get(&path).map(|note| note.tasks.iter().filter(|t| !t.completed).collect()).unwrap_or_default();
        out.push(format!("open tasks in {project} ({}):", tasks.len()));
        out.extend(tasks.iter().take(120).map(|task| task_line(&now, task)));
        if tasks.len() > 120 {
            out.push(format!("[{} more; use tasks_find]", tasks.len() - 120));
        }
    }
    let to = if days_between(from, to) > 31 { add_days(from, 31) } else { to.to_owned() };
    out.push("schedule:".into());
    out.extend(schedule(&now, from, &to));
    if from <= now.today.as_str() && now.today.as_str() <= to.as_str() {
        let overdue: Vec<&Arc<TaskEntry>> = now
            .index
            .tasks
            .iter()
            .filter(|t| !t.completed && t.time.is_none() && open_date(t, now.ledger.as_ref(), &now.today).unwrap_or_else(|| "9999".into()) < now.today)
            .collect();
        if !overdue.is_empty() {
            out.push(format!("overdue to-dos ({}):", overdue.len()));
            out.extend(overdue.iter().take(30).map(|task| task_line(&now, task)));
        }
    }
    out.push(String::new());
    out.push(guide(&now, cx));
    out.push(String::new());
    out.push(task_rules(&now, cx));
    out.join("\n")
}

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

type Args = Map<String, Value>;

fn has(args: &Args, key: &str) -> bool {
    args.contains_key(key)
}

fn is_null(args: &Args, key: &str) -> bool {
    args.get(key).is_some_and(Value::is_null)
}

fn text(args: &Args, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned)
}

fn day(args: &Args, key: &str, required: bool) -> Result<Option<String>, String> {
    let Some(value) = text(args, key) else {
        return if required { Err(format!("Give `{key}` as YYYY-MM-DD.")) } else { Ok(None) };
    };
    let bytes = value.as_bytes();
    let shaped = bytes.len() == 10 && bytes[4] == b'-' && bytes[7] == b'-' && bytes.iter().enumerate().all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
    if !shaped || note_model::calendar::parse_day(&value).is_none() {
        return Err(format!("`{key}` must be a date such as 2026-10-03."));
    }
    Ok(Some(value))
}

fn clock_arg(args: &Args, key: &str) -> Result<Option<String>, String> {
    let Some(value) = text(args, key) else { return Ok(None) };
    let parsed = value.split_once(':').and_then(|(h, m)| {
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        (h <= 23 && m <= 59 && (1..=2).contains(&value.split(':').next()?.len()) && value.split(':').nth(1)?.len() == 2).then(|| format!("{h:02}:{m:02}"))
    });
    parsed.map(Some).ok_or_else(|| format!("`{key}` must be a 24-hour time such as 07:30."))
}

fn minutes(args: &Args, key: &str) -> Result<Option<u32>, String> {
    let parsed = match args.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Number(n)) => n.as_f64().map(|n| n.round() as i64),
        Some(Value::String(s)) => parse_duration(s).map(i64::from).or_else(|| s.trim().parse::<i64>().ok()),
        _ => None,
    };
    match parsed {
        Some(n) if (1..=1440).contains(&n) => Ok(Some(n as u32)),
        _ => Err(format!("`{key}` must be minutes from 1 to 1440 (or text such as \"1h30m\").")),
    }
}

fn find(now: &Live, args: &Args) -> Result<Arc<TaskEntry>, String> {
    let id = text(args, "id").ok_or("Give the task `id` (from tasks_schedule or tasks_find).")?;
    now.index.by_id.get(&id).cloned().ok_or_else(|| format!("No task has id {id}. Look it up with tasks_find."))
}

/// Fields a tool may set on a task, read from its arguments (`patchOf`).
fn patch_of(args: &Args, task: Option<&TaskEntry>) -> Result<TaskPatch, String> {
    let mut patch = TaskPatch::default();
    let title = text(args, "title");
    let labels = args.get("labels").and_then(Value::as_array);
    if title.is_some() || labels.is_some() {
        let (current_title, current_labels) = task.map(|t| split_title(&t.title)).unwrap_or_default();
        let next_labels: Vec<String> = match labels {
            Some(list) => list.iter().filter_map(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).map(|l| l.trim_start_matches('#').split_whitespace().collect::<Vec<_>>().join("-")).collect(),
            None => current_labels,
        };
        patch.title = Some(join_title(&title.unwrap_or(current_title), &next_labels));
    }
    if has(args, "date") {
        patch.date = Some(if is_null(args, "date") { None } else { day(args, "date", false)? });
    }
    if has(args, "time") {
        patch.time = Some(if is_null(args, "time") { None } else { clock_arg(args, "time")? });
    }
    if has(args, "duration") {
        patch.duration = Some(minutes(args, "duration")?);
    }
    if has(args, "priority") {
        let value = args.get("priority").and_then(Value::as_f64).unwrap_or(0.);
        if ![1., 2., 3., 4.].contains(&value) {
            return Err("`priority` is 1 (highest) to 4 (none).".into());
        }
        patch.priority = Some(value as u8);
    }
    if has(args, "recurrence") {
        match args.get("recurrence") {
            None | Some(Value::Null) => patch.recurrence = Some(None),
            Some(Value::String(s)) if s.trim().is_empty() => patch.recurrence = Some(None),
            Some(Value::String(s)) if parse_recurrence(s.trim()).is_some() => patch.recurrence = Some(Some(s.trim().to_owned())),
            _ => return Err("`recurrence` reads like \"every day\", \"every weekday\", \"every week on Monday, Friday\", \"every 2 weeks\", \"every month on the 15th\", optionally \"until 2026-12-31\".".into()),
        }
    }
    let timed = matches!(patch.time, Some(Some(_)));
    let dated = matches!(patch.date, Some(Some(_))) || task.is_some_and(|t| t.date.is_some());
    let repeats = matches!(patch.recurrence, Some(Some(_)));
    if timed && !dated && !repeats {
        return Err("A timed task needs a `date` (or a `recurrence`).".into());
    }
    Ok(patch)
}

/// Runs a task action through the applet (its undo history included).
fn act<R>(now: &Live, cx: &mut App, work: impl FnOnce(&mut organize::actions::Actions) -> Result<R, String>) -> Result<R, String> {
    now.organize.update(cx, |o, cx| o.act(true, cx, work))
}

fn run(tool: &str, now: &Live, args: &Args, cx: &mut App) -> Result<String, String> {
    let title_of = |task: &TaskEntry| display_title(&task.title);
    match tool {
        "tasks_schedule" => {
            let from = day(args, "from", false)?.unwrap_or_else(|| now.today.clone());
            let to = day(args, "to", false)?.unwrap_or_else(|| from.clone());
            if to < from {
                return Err("`to` comes before `from`.".into());
            }
            if days_between(&from, &to) > 31 {
                return Err("Ask for at most 31 days at a time.".into());
            }
            let mut out = schedule(now, &from, &to);
            out.push(String::new());
            out.push(format!("Plan with the user's rules in {} (read it before changing tasks, if you haven't in this conversation).", rules_path(&now.index.folder)));
            Ok(out.join("\n"))
        }
        "tasks_find" => {
            let query = text(args, "query").map(|q| q.to_lowercase());
            let project = text(args, "project").map(|p| p.to_lowercase());
            let label = text(args, "label").map(|l| l.trim_start_matches('#').to_lowercase());
            let done = args.get("include_completed") == Some(&Value::Bool(true));
            let matches: Vec<&Arc<TaskEntry>> = now
                .index
                .tasks
                .iter()
                .filter(|t| done || !t.completed)
                .filter(|t| query.as_ref().is_none_or(|q| format!("{}\n{}", t.title, t.description).to_lowercase().contains(q)))
                .filter(|t| project.as_ref().is_none_or(|p| project_of(&now.index, &t.path).unwrap_or_else(|| "Inbox".into()).to_lowercase() == *p))
                .filter(|t| label.as_ref().is_none_or(|l| t.labels.iter().any(|x| x.to_lowercase() == *l)))
                .collect();
            let projects: Vec<String> = now.index.projects.iter().map(|p| if p.inbox { "Inbox".into() } else { project_of(&now.index, &p.path).unwrap_or_default() }).collect();
            let mut out = vec![format!(
                "{} task{}{}. Projects: {}.",
                matches.len(),
                if matches.len() == 1 { "" } else { "s" },
                if matches.len() > 80 { " (first 80)" } else { "" },
                projects.join(", ")
            )];
            out.extend(matches.iter().take(80).map(|t| task_line(now, t)));
            Ok(out.join("\n"))
        }
        "task_add" => {
            let title = text(args, "title").ok_or("Give the task a `title`.")?;
            let project = text(args, "project").filter(|p| !p.eq_ignore_ascii_case("inbox"));
            let patch = patch_of(args, None)?;
            let recurrence = patch.recurrence.clone().flatten();
            let date = patch.date.clone().flatten().or_else(|| recurrence.as_ref().map(|_| now.today.clone()));
            let time = patch.time.clone().flatten();
            let path = path_of(&now.index, project.as_deref());
            let missing = project.is_some() && !now.index.projects.iter().any(|p| p.path == path && p.exists);
            // Its 🆔 now, so the agent can refer to it in its next call.
            let taken: std::collections::HashSet<String> = now.index.by_id.keys().cloned().collect();
            let id = organize::document::new_task_id(Some(&taken));
            let task = NewTask { title: patch.title.clone().unwrap_or_else(|| title.clone()), date: date.clone(), time: time.clone(), duration: patch.duration.flatten(), recurrence: recurrence.clone(), priority: patch.priority.unwrap_or(4), id: Some(id.clone()), ..NewTask::default() };
            let notes = text(args, "notes").unwrap_or_default();
            let section = text(args, "section");
            act(now, cx, |actions| {
                let path = if missing { actions.create_project(project.as_deref().unwrap_or_default())? } else { path };
                actions.add(&path, &Placement::section(section.as_deref()), &task, &notes)
            })?;
            let mut reply = format!("Added “{title}” to {}", project.as_deref().unwrap_or("the Inbox"));
            if let Some(date) = &date {
                reply.push_str(&format!(" on {date}"));
            }
            if let Some(time) = &time {
                reply.push_str(&format!(" at {time}"));
            }
            if let Some(rule) = &recurrence {
                reply.push_str(&format!(", repeating {rule}"));
            }
            reply.push_str(&format!(" (id {id})."));
            Ok(reply)
        }
        "task_update" => {
            let task = find(now, args)?;
            let patch = patch_of(args, Some(&task))?;
            let notes = if has(args, "notes") { Some(text(args, "notes").unwrap_or_default()) } else { None };
            if patch.is_empty() && notes.is_none() {
                return Err("Nothing to change: give a field such as `time`, `duration`, `date` or `title`.".into());
            }
            let reference = task.reference();
            act(now, cx, |actions| actions.update(&reference, &patch, notes.as_deref()))?;
            Ok(format!("Updated “{}”{}.", title_of(&task), if task.is_routine() { " for every day" } else { "" }))
        }
        "task_complete" => {
            let task = find(now, args)?;
            let date = day(args, "date", false)?;
            let done = args.get("done") != Some(&Value::Bool(false));
            let recurring = task.recurrence.is_some() && !task.completed;
            if recurring && date.is_none() {
                return Err(format!("“{}” repeats; give the occurrence `date`.", title_of(&task)));
            }
            let recorded = if recurring { task.id.as_deref().is_some_and(|id| now.ledger.is_done(id, date.as_deref().unwrap_or_default())) } else { task.completed };
            if recorded == done {
                return Ok(format!("“{}” is already {}{}.", title_of(&task), if done { "done" } else { "open" }, date.map(|d| format!(" on {d}")).unwrap_or_default()));
            }
            let reference = task.reference();
            let on = if recurring { date.clone() } else { None };
            let result = act(now, cx, |actions| actions.toggle(&reference, on.as_deref()))?;
            Ok(format!(
                "{} “{}”{}{}.",
                if result.completed { "Completed" } else { "Reopened" },
                title_of(&task),
                if recurring { format!(" for {}", date.unwrap_or_default()) } else { String::new() },
                result.next.map(|n| format!("; its next occurrence is {n}")).unwrap_or_default()
            ))
        }
        "task_skip" => {
            let task = find(now, args)?;
            let date = day(args, "date", true)?.unwrap_or_default();
            let skip = args.get("skip") != Some(&Value::Bool(false));
            if task.recurrence.is_none() {
                return Err("Only a repeating task has occurrences to skip; change or delete a one-off task instead.".into());
            }
            let reference = task.reference();
            act(now, cx, |actions| actions.skip(&reference, &date, skip))?;
            Ok(format!("{} “{}” on {date}.", if skip { "Skipped" } else { "Restored" }, title_of(&task)))
        }
        "task_move_occurrence" => {
            let task = find(now, args)?;
            let date = day(args, "date", true)?.unwrap_or_default();
            if task.recurrence.is_none() {
                return Err("This task doesn't repeat: change it with task_update.".into());
            }
            let (to, time, duration) = (day(args, "new_date", false)?, clock_arg(args, "time")?, minutes(args, "duration")?);
            let reference = task.reference();
            if to.is_none() && time.is_none() && duration.is_none() {
                act(now, cx, |actions| actions.reschedule(&reference, &date, None))?;
                return Ok(format!("Put “{}” on {date} back on its routine time.", title_of(&task)));
            }
            let other_day = to.clone().filter(|t| *t != date);
            act(now, cx, |actions| actions.reschedule(&reference, &date, Some((other_day.clone(), time.clone(), duration))))?;
            Ok(format!(
                "Moved “{}” on {date}{}{}{}; other days are unchanged.",
                title_of(&task),
                other_day.map(|d| format!(" to {d}")).unwrap_or_default(),
                time.map(|t| format!(" at {t}")).unwrap_or_default(),
                duration.map(|d| format!(" for {d} min")).unwrap_or_default()
            ))
        }
        "task_change_following" => {
            let task = find(now, args)?;
            let date = day(args, "date", true)?.unwrap_or_default();
            // `date` is the first day: the new series starts there, as in Electron.
            let patch = patch_of(args, Some(&task))?;
            if task.recurrence.is_none() {
                return Err("This task doesn't repeat: change it with task_update.".into());
            }
            if (TaskPatch { date: None, ..patch.clone() }).is_empty() {
                return Err("Give what changes from that day on, such as `time` or `duration`.".into());
            }
            let reference = task.reference();
            act(now, cx, |actions| actions.split(&reference, &date, &patch))?;
            Ok(format!("Changed “{}” from {date} on; earlier days keep their history.", title_of(&task)))
        }
        "day_reset" => {
            let date = day(args, "date", true)?.unwrap_or_default();
            let skipped: Vec<Occurrence> = occurrences_in(&now.index.tasks, now.ledger.as_ref(), &date, &date).into_iter().filter(|o| o.skipped).collect();
            act(now, cx, |actions| {
                for item in &skipped {
                    actions.skip(&item.task.reference(), &item.day, false)?;
                }
                actions.reset_day(&date)
            })?;
            Ok(format!("{date} is back to its routine ({} skip{} restored, moves undone).", skipped.len(), if skipped.len() == 1 { "" } else { "s" }))
        }
        "task_delete" => {
            let task = find(now, args)?;
            let reference = task.reference();
            act(now, cx, |actions| actions.remove(&reference))?;
            Ok(format!("Deleted “{}” and its sub-tasks; its completions stay in the history.", title_of(&task)))
        }
        _ => Err(format!("Notolibra has no tool named {tool}.")),
    }
}

/// Runs a Tasks tool (`runTasksTool`).
pub fn run_tool(tool: &str, args: &Value, cx: &mut App) -> ToolResult {
    let now = match live(cx) {
        Ok(now) => now,
        Err(error) => return ToolResult::failed(error),
    };
    if !now.index.ready {
        return ToolResult::failed("Tasks are still loading; try again in a moment.");
    }
    let empty = Map::new();
    let args = args.as_object().unwrap_or(&empty);
    match run(tool, &now, args, cx) {
        Ok(text) => ToolResult::ok(text),
        Err(error) => ToolResult::failed(error),
    }
}

/// `list_reminders`: the @reminder mentions falling in a range, with their
/// state in the notification center.
pub fn list_reminders(call: crate::agent_tools::Call, cx: &mut App) -> Task<ToolResult> {
    Task::ready(match reminders(&call.args.0, cx) {
        Ok(text) => ToolResult::ok(text),
        Err(error) => ToolResult::failed(error),
    })
}

fn reminders(args: &Args, cx: &mut App) -> Result<String, String> {
    if crate::appearance::vault(cx).is_none() {
        return Err("No vault is open.".into());
    }
    let today = clock::today();
    let from = day(args, "from", false)?.unwrap_or_else(|| today.clone());
    let to = day(args, "to", false)?.unwrap_or_else(|| add_days(&from, 7));
    if to < from {
        return Err("`to` comes before `from`.".into());
    }
    if days_between(&from, &to) > 92 {
        return Err("Ask for at most 92 days at a time.".into());
    }
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100).max(1) as usize;
    let organize = Organize::get(cx);
    let o = organize.read(cx);
    let mut rows: Vec<(String, String, String)> = Vec::new();
    for reminder in o.reminders.iter() {
        let rule = reminder.recurrence.as_deref().and_then(parse_recurrence);
        let days = match &rule {
            Some(rule) => note_model::recurrence::occurrences(rule, &reminder.date, &from, &to, 400),
            None if reminder.date >= from && reminder.date <= to => vec![reminder.date.clone()],
            // Overdue: a one-off before today, when the range starts today.
            None if from == today && reminder.date < today => vec![reminder.date.clone()],
            None => Vec::new(),
        };
        for on in days {
            let id = organize::notify::reminder_id(reminder, &on);
            let state = if o.notifications.dismissed.contains_key(&id) {
                "done".to_owned()
            } else if let Some(at) = o.notifications.snoozed.get(&id) {
                format!("snoozed until {}", organize::time::local_hm(*at, clock::zone()))
            } else if on < today {
                "overdue".to_owned()
            } else {
                "open".to_owned()
            };
            let repeat = reminder.recurrence.as_ref().map(|r| format!(", repeats {r}")).unwrap_or_default();
            let text = if reminder.text.is_empty() { "Reminder" } else { reminder.text.as_str() };
            rows.push((on.clone(), reminder.time.clone(), format!("- [{state}] {on} {} {text} (in [[{}]]{repeat})", &reminder.time[..5.min(reminder.time.len())], reminder.path.trim_end_matches(".md"))));
        }
    }
    rows.sort();
    let total = rows.len();
    let mut out = vec![format!("{total} reminder{} from {from} to {to}{}:", if total == 1 { "" } else { "s" }, if total > limit { format!(" (first {limit})") } else { String::new() })];
    out.extend(rows.into_iter().take(limit).map(|(_, _, line)| line));
    Ok(out.join("\n"))
}
