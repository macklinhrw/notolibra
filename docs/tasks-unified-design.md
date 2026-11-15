# Unified tasks: one system for to-dos and the day schedule (design, October 3, 2026)

Status: **design agreed and built October 3, 2026.**
- **Second Brain:** see [Tasks → One system](tasks.md#one-system-for-tasks-and-the-schedule-october-3-2026).
- **Shared data format:** [tasks-sync-contract.md](tasks-sync-contract.md).
- **Macklin Life:** server, migration and phone app on that repository's `unified-tasks` branch, not deployed until confirmed.

Decisions are recorded under "Decisions" below.

## Request

Macklin, October 3, 2026:
- "I'm thinking about rebuilding the tasks app … the idea is it sync to macklin life (setting), but stands alone; like we will have a wider sync system that is not specific to just macklin-life in the future … macklin-life could also be rebuilt."
- On scope: "it should all be one system, no separate objects for schedule/tasks — only one system, either tasks or schedule."

Decisions made in the same conversation:
- Second Brain keeps tasks as **Markdown with stable IDs**.
- **Macklin Life's server is the sync hub for now**, behind an adapter that a wider sync system can replace.
- The rebuild covers the data layer, the UI, and moving toward Macklin Life's model (time blocks, atomic tasks, routines).

## Today (surveyed October 3, 2026)

**Second Brain Tasks** (`src/tasks`, `docs/tasks.md`):
- **Storage:** Markdown lines in the Tasks folder, using Obsidian Tasks syntax with extensions. 📅 is a date, ⏰ a time, ⏱ a duration, 🔺⏫🔼 a priority, 🔁 a recurrence and ✅ a completion date. Projects are notes, sections are `##` headings, and sub-tasks are nested checkboxes.
- **Identity:** a task is identified by its path, line number and exact text. Editing a line breaks Pomodoro links, notification state and drag payloads.
- **Recurrence:** completing a recurring task moves its date forward in place, so no history is kept.
- **Schedule:** the Schedule pane shows dated and timed tasks on a calendar.

**Macklin Life** (Macklin's own task app, a separate project):
- **App and storage:** an Expo phone app. SQLite on the phone is the source of truth. A Railway HTTP server sits in front of PlanetScale Postgres.
- **Sync:** an ordered change log (`sync_changes`: entity type, id, payload, operation, client id and sequence, with a cursor). Deletes are soft-delete tombstones. Conflicts resolve by whole-row last-writer-wins on `updated_at`.
- **Model:** a **schedule** is a named day template, either recurring by weekday or a one-off for a date. On each day, one schedule applies and a one-off wins over a recurring one. Its **schedule tasks** must have a start and end time and a fixed category. **Schedule task completions** form a dated ledger (`completion:<task>:<date>`).
- **What it lacks:** to-dos, untimed tasks, projects, priorities and labels.
- **Access:** an HTTP API with a single token, `/data/:entity` and `/sync/push|pull`. The `pnpm life` CLI wraps it.

## The unified model

**One entity, `task`.** Everything is a task. What a task *is* follows from its fields:

| Fields set | It is | Shows in |
|---|---|---|
| none | an inbox or project to-do | Inbox / project |
| date | a dated to-do | Today / Upcoming, the day's "All day" row |
| date + time (+ duration) | a block on that day | the day timeline |
| recurrence (+ time) | a routine, e.g. *Shower 07:30, weekdays* | each occurrence's day |

Fields:
- `id`: stable, opaque (see "Identity").
- `title`, `notes`.
- `project`: a list/area.
- `section`, `parent` (sub-tasks), `labels`, `priority`.
- `date`, `time`, `duration`.
- `recurrence`: weekdays, every N days/weeks/months, or after completion. Optional `starts_on`/`ends_on`.
- `created_at`, `updated_at`, `deleted_at`.

**Occurrences.** A recurring task is one definition with many dated occurrences, as in a calendar (iCalendar RRULE plus exceptions):
- `task_completion` (task, date) is the **completion ledger**, carried over unchanged from Macklin Life. An occurrence happened only when its row exists. Completing an undated or one-off task also writes a row.
- `task_exception` (task, date) changes one occurrence only. It can **move** it (another date or time), **retime** it (a different duration), or **skip** it. This gives "only this occurrence" and "this and following" (which splits the definition) when editing, as calendars do.

**Day plans replace one-off schedules.** Macklin Life's one-off "Recovery day" schedule replaced the whole day. In the unified model, re-planning a day is a set of exceptions for that date: skip these routines, move those, add one-off tasks. A "Reset day to routine" command removes them. There is no separate day-plan object.

**Schedules become projects.** A named template such as "Weekdays" becomes a **project** holding its recurring routine tasks. Its weekday rule moves onto the tasks themselves. Projects are the only grouping.

## Second Brain storage: Markdown with stable IDs

- **Task lines.** Each task stays a Markdown line in the Tasks folder. It gains an `🆔 <id>` field (the Obsidian Tasks plugin's own ID field, so Obsidian still reads it). IDs are assigned on first load and never change. Pomodoro links, notifications, drag and drop and sync use the ID. Line numbers are only a cache.
- **Recurrence.** 🔁 gains a weekday form (`🔁 every weekday`, `🔁 every mon, wed, fri`), which Todoist-style wording already covers. A time-only routine is `⏰ 07:30 ⏱ 20m 🔁 every day`.
- **Occurrence state** (completions and exceptions) is **not** written into the task line, which would grow without bound. It lives in the sync store and on the hub. The line shows the next occurrence's date, as 📅 does today.
- **Completion log.** Each applet keeps its logs in its own folder, as Conversations and Pomodoro do. The Tasks applet writes one note per day in its log folder, for example `Tasks/Log/2026-10-03.md`, listing that day's completions with time and project (`- ✅ 07:31 Shower · Routine`).
  - The note is drawn from the completion ledger, so un-checking a task removes its line, and completions from the phone appear once they sync.
  - The log folder is excluded from the task index.
  - The ledger stays the record that syncs; the note is the readable view of it in the vault.
- **Sync state.** A sync journal in app data holds the last-synced copy of each task, the pull cursor and the outgoing changes. Edits made in Obsidian or by hand are found by comparing the files with the journal.

## Sync

- **Second Brain is one more device.** It has its own client id and uses Macklin Life's existing `/sync/push` and `/sync/pull`. The change log is already provider-neutral (entity type, id, payload), so a future sync service can speak the same protocol.
- **Field-level merge.** Second Brain does a three-way merge per task (base = journal copy, local = Markdown, remote = pulled row) before pushing, so concurrent edits to different fields both survive. A true conflict on the same field keeps the newest change and notes the other in the task's notes (per `product-design.md` §280, "keep both versions on a true conflict").
- **Macklin Life server changes:**
  - per-field `updated_at` (or a hybrid logical clock), so whole-row last-writer-wins can't drop a field written elsewhere;
  - new entity types `task`, `task_completion` and `task_exception`;
  - a data-driven entity registry, because a new entity currently means about 8 hand edits;
  - compaction of `sync_changes` (optional).
- **Setting:** Settings → Tasks → "Sync with Macklin Life" takes the server URL and token, with a status line ("Synced 2 min ago", errors) and "Sync now". Off by default, so the app stands alone.

## Migration

- **Macklin Life schedules:**
  - A recurring schedule's tasks become recurring tasks with its weekdays and date range, grouped under a project named after the schedule.
  - A one-off schedule's tasks become dated tasks, and the recurring occurrences on that date become **skip** exceptions, so each past day looks as it did.
  - Completions map one to one: `task_id` + `occurrence_date`.
  - Each task's category becomes a label.
  - IDs are kept, so history and links survive.
- **Second Brain tasks** get IDs in place. Nothing else changes in their lines.
- **Order of work:** the server and protocol first, then Second Brain, then the phone app's rebuild (a unified list plus day timeline). The phone keeps working on the old entities until it switches; the server can expose both during the transition.

## Rebuilt UI (both apps)

- **One applet** with list views (Inbox, Today, Upcoming, Projects, Labels, Completed) and calendar views (Day, 3 days, Week, Month) over the same tasks. Today shows untimed tasks above the day's timeline, so "to-dos" and "the schedule" are one screen. The Tasks and Schedule panes merge into it.
- **Routines:**
  - recurring timed tasks show on every applicable day;
  - checking one off writes that day's completion;
  - dragging one asks "only this day / this and following".
- **Re-planning the day:** select the remaining blocks and shift them, compress them, or skip one. This covers the moves in the `fresh-schedule` skill (buffer, compression, and carrying unfinished work forward).
- **Atomic tasks:** quick add and the editor encourage one outcome per task, with sub-tasks for steps that are completed separately.

## Decisions (October 3, 2026)

- **One system:** "it should all be one system, no separate objects for schedule/tasks." One `task` entity, with occurrences.
- **Day plans:** per-occurrence edits only (skip, move, retime, add), with "Reset day to routine".
- **Schedules:** become projects; recurrence lives on each task.
- **Categories:** become ordinary labels (`#care`, `#food` …). The phone can colour blocks by label.
- **Completion history:** the ledger, plus a readable per-day log note in the Tasks applet's own folder. Macklin Life: "logs should all live in their own applet folders like conversations do, and all should be recorded in a note or grouped note, or daily note in those folders."
- **Storage:** Markdown with `🆔` IDs.
- **Hub:** Macklin Life's server, behind an adapter.
- **Rebuild scope:** data layer, UI, and Macklin Life's model.

## Still open

1. **Second Brain's role:** should it ever write to Macklin Life while the phone is offline? (It can; changes queue and merge on the phone's next sync.)
