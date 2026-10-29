//! The Tasks tools (Electron's ten, `src/shared/chat-tools.ts`) and
//! `list_reminders`. Their logic is the Tasks applet's
//! (`crate::organize::agent`), so the ledger, undo and sync stay correct.

use super::{Args, Call, Category, Effect, Tool, ToolResult, integer, string};
use gpui_kit::*;
use serde_json::{Value, json};

fn run(call: Call, cx: &mut App) -> Task<ToolResult> {
    Task::ready(crate::organize::agent::run_tool(&call.name, &call.args.value(), cx))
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
            schema: || (json!({ "query": string("Words in the title or description."), "project": string("Project name, or \"Inbox\"."), "label": string("A label, without #."), "include_completed": { "type": "boolean" } }), &[]),
            title: |_, running| verb(running, "Looked up tasks", "Looking up tasks"),
            run,
        },
        Tool {
            name: "task_add",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Add a task: an inbox to-do, a dated or timed block, or a routine (with `recurrence`). Make it atomic: one outcome. Answers with the new task's id.",
            schema: || (fields(json!({ "title": { "type": "string" }, "project": string("Project name; omit for the Inbox. A new name creates the project."), "section": { "type": "string" } })), &["title"]),
            title: |args, running| format!("{} {}", verb(running, "Added", "Adding"), args.text("title").map(|t| format!("“{t}”")).unwrap_or_else(|| "a task".into())),
            run,
        },
        Tool {
            name: "task_update",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Change a task itself; for a routine this changes every day. Set a field to null to clear it. For one day use task_move_occurrence; from a day on use task_change_following.",
            schema: || (fields(json!({ "id": id(), "title": { "type": "string" } })), &["id"]),
            title: |_, running| verb(running, "Changed a task", "Changing a task"),
            run,
        },
        Tool {
            name: "task_complete",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Record a task as done (or `done: false` to reopen). For a routine, give the occurrence `date`; the completion ledger is what counts as done.",
            schema: || (json!({ "id": id(), "date": day(), "done": { "type": "boolean" } }), &["id"]),
            title: |args, running| if args.get("done") == Some(&Value::Bool(false)) { verb(running, "Reopened a task", "Reopening a task") } else { verb(running, "Completed a task", "Completing a task") },
            run,
        },
        Tool {
            name: "task_skip",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Skip one day's occurrence of a routine (or `skip: false` to restore it). Other days are unchanged.",
            schema: || (json!({ "id": id(), "date": day(), "skip": { "type": "boolean" } }), &["id", "date"]),
            title: |args, running| {
                let restore = args.get("skip") == Some(&Value::Bool(false));
                format!("{} a task on {}", if restore { verb(running, "Restored", "Restoring") } else { verb(running, "Skipped", "Skipping") }, on(args, "date", "a day"))
            },
            run,
        },
        Tool {
            name: "task_move_occurrence",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Move or retime one day's occurrence of a routine: another day (`new_date`), start `time` or `duration`. With none of them, puts that day back on its routine time.",
            schema: || (json!({ "id": id(), "date": string("The occurrence's own date."), "new_date": day(), "time": time(), "duration": duration() }), &["id", "date"]),
            title: |args, running| format!("{} a task on {}", verb(running, "Moved", "Moving"), on(args, "date", "a day")),
            run,
        },
        Tool {
            name: "task_change_following",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Change a routine from `date` on (this and following days), keeping earlier days as they were.",
            schema: || (fields(json!({ "id": id(), "title": { "type": "string" }, "date": string("The first day the change applies to.") })), &["id", "date"]),
            title: |args, running| format!("{} a routine from {} on", verb(running, "Changed", "Changing"), on(args, "date", "a day")),
            run,
        },
        Tool {
            name: "day_reset",
            category: Category::Tasks,
            effect: Effect::Changes,
            description: "Put a day back to its routines: restores skipped occurrences and undoes moves on that day.",
            schema: || (json!({ "date": day() }), &["date"]),
            title: |args, running| format!("{} {} to its routines", verb(running, "Reset", "Resetting"), on(args, "date", "the day")),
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
