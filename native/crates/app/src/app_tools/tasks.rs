//! The Tasks tools (Electron's ten, `src/shared/chat-tools.ts`) and
//! `list_reminders`. Their logic is the Tasks applet's
//! (`crate::organize::agent`), so the ledger, undo and sync stay correct.

use super::{Args, Call, Category, Effect, Tool, ToolResult, integer, string};
use gpui_kit::*;
use serde_json::{Value, json};

fn run(call: Call, cx: &mut App) -> Task<ToolResult> {
    Task::ready(crate::organize::agent::run_tool_in(&call.name, &call.args.value(), call.chat.as_deref(), cx))
}

/// The Planning rules entry a proposed change follows.
fn rule() -> Value {
    string(
        "Optional: the Planning rules entry this change follows, as the note names it (\"Sleep anchor\"). Shown to the user with the proposal.",
    )
}

/// `schema` with `rule` added.
fn with_rule(mut schema: Value) -> Value {
    if let Some(map) = schema.as_object_mut() {
        map.insert("rule".into(), rule());
    }
    schema
}

fn day() -> Value {
    string("Date, YYYY-MM-DD.")
}

fn time() -> Value {
    json!({ "type": ["string", "null"], "description": "Start time, 24-hour HH:MM." })
}

fn duration() -> Value {
    json!({ "type": ["integer", "null"], "description": "Length in minutes." })
}

fn id() -> Value {
    string("The task's id (🆔), from tasks_schedule or tasks_find.")
}

/// The fields a task tool may set, with `extra`.
fn fields(extra: Value) -> Value {
    let mut map = json!({
        "date": { "type": ["string", "null"], "description": "Date, YYYY-MM-DD; a routine's next date." },
        "time": time(),
        "duration": duration(),
        "recurrence": { "type": ["string", "null"], "description": "e.g. \"every day\", \"every weekday\", \"every week on Monday, Friday\", \"every month on the 15th\", optionally \"… until 2026-12-31\"." },
        "labels": { "type": "array", "items": { "type": "string" }, "description": "Labels without #, replacing the current ones." },
        "priority": { "type": "integer", "minimum": 1, "maximum": 4, "description": "1 highest, 4 none." },
        "notes": { "type": "string", "description": "The task's description." },
    });
    if let (Some(map), Value::Object(extra)) = (map.as_object_mut(), extra) {
        map.extend(extra);
    }
    map
}

fn verb(running: bool, past: &str, present: &str) -> String {
    if running { present.to_owned() } else { past.to_owned() }
}

fn on(args: &Args, key: &str, otherwise: &str) -> String {
    args.text(key).unwrap_or_else(|| otherwise.to_owned())
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "tasks_schedule",
            category: Category::Tasks,
            effect: Effect::Reads,
            description: "List each day's tasks and routine occurrences from `from` to `to` (default today; at most 31 days): time span, title, id, whether done, skipped or open, project and labels.",
            schema: || (json!({ "from": day(), "to": day() }), &[]),
            title: |args, running| {
                let span = match (args.text("from"), args.text("to")) {
                    (Some(from), Some(to)) if to != from => format!(" for {from}–{to}"),
                    (Some(from), _) => format!(" for {from}"),
                    _ => " for today".into(),
                };
                format!("{} the schedule{span}", verb(running, "Read", "Reading"))
            },
            run,
        },
        Tool {
            name: "tasks_find",
            category: Category::Tasks,
            effect: Effect::Reads,
            description: "Find tasks by text, project or label, with their id, next date, time, length, recurrence and project. Also lists the projects.",
            schema: || {
                (
                    json!({ "query": string("Words in the title or description."), "project": string("Project name, or \"Inbox\"."), "label": string("A label, without #."), "include_completed": { "type": "boolean" } }),
                    &[],
                )
            },
            title: |_, running| verb(running, "Looked up tasks", "Looking up tasks"),
            run,
        },
        Tool {
            name: "task_add",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Add a task: an inbox to-do, a dated or timed block, or a routine (with `recurrence`). Make it atomic: one outcome. Answers with the new task's id. An undated to-do is added at once; one with a date, time or repeat is proposed, not applied: it adds a numbered row to this chat's proposal, which the user reviews and applies in Today, the calendar or the card under your reply.",
            schema: || {
                (
                    with_rule(fields(
                        json!({ "title": { "type": "string" }, "project": string("Project name; omit for the Inbox. A new name creates the project."), "section": { "type": "string" } }),
                    )),
                    &["title"],
                )
            },
            title: |args, running| {
                format!(
                    "{} {}",
                    verb(running, "Added", "Adding"),
                    args.text("title").map(|t| format!("“{t}”")).unwrap_or_else(|| "a task".into())
                )
            },
            run,
        },
        Tool {
            name: "task_update",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Change a task itself; for a routine this changes every day. Set a field to null to clear it. For one day use task_move_occurrence; from a day on use task_change_following. Titles, labels, priority and notes change at once; a change of `date`, `time`, `duration` or `recurrence` is proposed, not applied: it adds a numbered row to this chat's proposal, which the user reviews and applies in Today, the calendar or the card under your reply.",
            schema: || (with_rule(fields(json!({ "id": id(), "title": { "type": "string" } }))), &["id"]),
            title: |_, running| verb(running, "Changed a task", "Changing a task"),
            run,
        },
        Tool {
            name: "task_complete",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Record a task as done (or `done: false` to reopen). For a routine, give the occurrence `date`; the completion ledger is what counts as done.",
            schema: || (json!({ "id": id(), "date": day(), "done": { "type": "boolean" } }), &["id"]),
            title: |args, running| {
                if args.get("done") == Some(&Value::Bool(false)) {
                    verb(running, "Reopened a task", "Reopening a task")
                } else {
                    verb(running, "Completed a task", "Completing a task")
                }
            },
            run,
        },
        Tool {
            name: "task_skip",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Skip one day's occurrence of a routine (or `skip: false` to restore it). Other days are unchanged. Proposed, not applied: it adds a numbered row to this chat's proposal, which the user reviews and applies in Today, the calendar or the card under your reply.",
            schema: || (json!({ "id": id(), "date": day(), "skip": { "type": "boolean" }, "rule": rule() }), &["id", "date"]),
            title: |args, running| {
                let restore = args.get("skip") == Some(&Value::Bool(false));
                format!(
                    "{} a task on {}",
                    if restore {
                        verb(running, "Proposed restoring", "Proposing to restore")
                    } else {
                        verb(running, "Proposed skipping", "Proposing to skip")
                    },
                    on(args, "date", "a day")
                )
            },
            run,
        },
        Tool {
            name: "task_move_occurrence",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Move or retime one day's occurrence of a routine: another day (`new_date`), start `time` or `duration`. With none of them, puts that day back on its routine time. Tasks placed in that day's block stay in it. Proposed, not applied: it adds a numbered row to this chat's proposal, which the user reviews and applies in Today, the calendar or the card under your reply.",
            schema: || {
                (
                    json!({ "id": id(), "date": string("The occurrence's own date."), "new_date": day(), "time": time(), "duration": duration(), "rule": rule() }),
                    &["id", "date"],
                )
            },
            title: |args, running| {
                format!("{} a task on {}", verb(running, "Proposed moving", "Proposing to move"), on(args, "date", "a day"))
            },
            run,
        },
        Tool {
            name: "task_change_following",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Change a routine from `date` on (this and following days), keeping earlier days as they were. Proposed, not applied: it adds a numbered row to this chat's proposal, which the user reviews and applies in Today, the calendar or the card under your reply.",
            schema: || {
                (
                    with_rule(fields(
                        json!({ "id": id(), "title": { "type": "string" }, "date": string("The first day the change applies to.") }),
                    )),
                    &["id", "date"],
                )
            },
            title: |args, running| {
                format!("{} a routine from {} on", verb(running, "Proposed changing", "Proposing to change"), on(args, "date", "a day"))
            },
            run,
        },
        Tool {
            name: "day_reset",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Put a day back to its routines: restores skipped occurrences and undoes moves on that day. Proposed, not applied: it adds a numbered row to this chat's proposal, which the user reviews and applies in Today, the calendar or the card under your reply.",
            schema: || (json!({ "date": day(), "rule": rule() }), &["date"]),
            title: |args, running| {
                format!("{} {} to its routines", verb(running, "Proposed resetting", "Proposing to reset"), on(args, "date", "the day"))
            },
            run,
        },
        Tool {
            name: "task_place",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Place a to-do in a block: one day's occurrence of a timed routine (`block` is the routine's id, `date` the occurrence's own date, default today), or `block: null` to take it out. A one-off task placed in a block is dated that day and loses its own time. The task's `duration` is its estimate. Proposed, not applied: it adds a numbered row to this chat's proposal, which the user reviews and applies in Today, the calendar or the card under your reply.",
            schema: || {
                (
                    json!({ "id": id(), "block": { "type": ["string", "null"], "description": "The routine's id (🆔), from tasks_schedule; null takes the task out of its block." }, "date": day(), "rule": rule() }),
                    &["id", "block"],
                )
            },
            title: |args, running| {
                format!(
                    "{} a task in a block{}",
                    verb(running, "Proposed placing", "Proposing to place"),
                    args.text("date").map(|d| format!(" on {d}")).unwrap_or_default()
                )
            },
            run,
        },
        Tool {
            name: "task_delete",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Delete a task and its sub-tasks. Its recorded completions stay as history. Prefer task_skip for a single day.",
            schema: || (json!({ "id": id() }), &["id"]),
            title: |_, running| verb(running, "Deleted a task", "Deleting a task"),
            run,
        },
        Tool {
            name: "list_reminders",
            category: Category::Tasks,
            effect: Effect::Reads,
            description: "List the @reminder mentions written in notes that fall from `from` to `to` (default: the next 7 days; at most 92 days), with their time, text, repeat rule and note, and whether each is done, dismissed or snoozed. Overdue ones are included when the range starts today.",
            schema: || (json!({ "from": day(), "to": day(), "limit": integer("At most this many (default 100).", 1) }), &[]),
            title: |_, running| verb(running, "Read the reminders", "Reading the reminders"),
            run: crate::organize::agent::list_reminders,
        },
    ]
}
