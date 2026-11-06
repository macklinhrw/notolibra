# Tasks sync contract, version 1 (October 3, 2026)

This is the one data format that Second Brain and Macklin Life both use for tasks. [tasks-unified-design.md](tasks-unified-design.md) explains why it looks like this. Both apps implement this file. Macklin Life keeps a copy in its own repository, and the two copies must match.

## Transport

The existing Macklin Life change log stays as it is:
- `POST /sync/push { clientId, changes[] }` and `POST /sync/pull { cursor, limit }`.
- Bearer token.
- Each change is `{ sequence, entityType, entityId, operation: 'upsert' | 'delete', payload, createdAt }`.

Every client gets its own `clientId` (a UUID) and a sequence that only increases. A pull returns changes of every entity type. A client ignores types it doesn't know rather than rejecting the page, so new types can be added without breaking older clients.

The three new entity types are `task`, `task_completion` and `task_exception`. During the transition the server accepts and serves the old schedule types next to them.

## Common fields

Every payload has:
- `id`: a string of `[A-Za-z0-9_:.-]`, 1–64 characters for a task and 1–100 for a completion or exception (their ids add 22 characters to the task's).
- `updated_at`: an ISO timestamp.
- `deleted_at`: an ISO timestamp or `null`. A delete is a tombstone with `deleted_at` set; it is never a hard delete.
- `field_updated_at`: an object mapping a field name to the ISO timestamp of that field's last change. It covers every field except `id`, `updated_at` and `field_updated_at`, and that includes `deleted_at`.

`updated_at` is the latest of the `field_updated_at` values.

Dates are local calendar dates written `YYYY-MM-DD`. Times are local `HH:MM` on a 24-hour clock. Neither carries a time zone.

## Merge rule (identical on the server and every client)

To merge an incoming payload into the stored one:
1. **Per field:** keep the value whose `field_updated_at[field]` is later. A field without a stamp uses the payload's `updated_at`.
2. **Ties:** on equal stamps, keep the incoming value if its change id or cursor is greater. When both values come from the same pull, apply them in cursor order.
3. **Result:** the merged `field_updated_at` holds the winning stamps, and `updated_at` is the maximum of them.

A payload received for an id that has no stored row is stored as it is. Because the rule only ever takes a maximum, it gives the same result in any order, so the server snapshot (`sync_entities`) and every client converge.

A client writes a stamp only for the fields it actually changed. A full-row upsert carrying unchanged fields **must keep their old stamps**.

## `task`

| Field | Type | Meaning |
|---|---|---|
| `title` | string, 1–500 characters | Single line. It does not include labels. |
| `notes` | string or null | Markdown description. |
| `project` | string or null | The project's name, with `/` separating nested projects (`Work/Website`). `null` means the inbox. |
| `section` | string or null | A section inside the project. |
| `parent_id` | string or null | The parent task for a sub-task, in the same project. |
| `labels` | string[] | Without `#`, case kept as written, compared ignoring case. Categories migrate to labels. |
| `priority` | 1, 2, 3 or 4 | 1 is the highest and 4 means none (Todoist's p1–p4). |
| `date` | date or null | When the task is planned. For a recurring task, this is the **next open occurrence**. |
| `time` | time or null | Only used when `date` or `recurrence` is set. |
| `duration` | integer minutes (1–1440) or null | |
| `recurrence` | object or null | See below. |
| `starts_on` | date or null | Recurring only. No occurrence falls before this date. |
| `ends_on` | date or null | Recurring only. No occurrence falls after this date. |
| `completed_at` | ISO timestamp or null | Non-recurring only. Set when the task is done. |
| `position` | number | Order inside the project or section. Smaller comes first, and fractions are allowed. |
| `created_at` | ISO timestamp | |

The `recurrence` object:

```json
{ "interval": 1, "unit": "week", "weekdays": [1, 2, 3, 4, 5], "month_day": null, "from_completion": false }
```

- `unit` is `day`, `week`, `month` or `year`.
- `weekdays` (0 = Sunday … 6 = Saturday) only applies to `week`. It is always a list, empty when unused, never `null`: the server rejects `null`.
- `month_day` (1–31, or -1 for the last day) only applies to `month`. A day past the end of a shorter month falls on its last day, as in Todoist (the 31st falls on February 28).
- `from_completion` means the next date counts from the day of completion ("every! / when done").

**Occurrences.** For a recurring task without `from_completion`, the occurrences are the rule's dates:
- They start from the anchor, which is `starts_on`, or `date` when `starts_on` is null.
- They are limited to the range from `starts_on` to `ends_on`.
- `every N weeks` counts from the anchor's week, and `every N months` from the anchor's month. Weeks run Monday to Sunday (ISO, RRULE's default).

A task with `from_completion` has a single upcoming occurrence, which is `date`.

**State of an occurrence on date D:**
- **Done** when a live `task_completion` exists for (task, D).
- **Skipped** or **changed** when a live `task_exception` exists for (task, D).
- **Open** otherwise. An open occurrence before today counts as missed. A missed routine is never carried forward on its own.

The same goes for a one-off task with a `time`. It is a block in its day, so once that day passes it is missed rather than overdue. Only untimed dated tasks carry forward as overdue (decided October 3, 2026, after the migration found 188 never-completed blocks from past day plans).

**Completing:**
- **A non-recurring task:** set `completed_at` and write a `task_completion` for (task, `date` or the completion day). Reopening clears `completed_at` and tombstones that completion.
- **An occurrence D of a recurring task:** write a `task_completion` for (task, D). If D is the task's `date`, move `date` to the next occurrence after D that is still open. A `from_completion` rule counts from the completion day instead.
- **Reopening or restoring an occurrence D:** tombstone its completion or skip. If D is before `date` and is today or later, `date` moves back to D.

Sub-tasks:
- A sub-task is a task with `parent_id` set. It is completed on its own.
- Completing a non-recurring parent also completes its open sub-tasks.
- When a recurring parent advances, its done sub-tasks reopen. That clears their `completed_at` and leaves their ledger rows in place.

## `task_completion`: the completion ledger

| Field | Type | |
|---|---|---|
| `id` | `completion:<task_id>:<occurrence_date>` | This id is fixed, so two devices completing the same occurrence produce the same row. |
| `task_id` | string | |
| `occurrence_date` | date | |
| `completed_at` | ISO timestamp | When it was done. The log notes use it. |

Un-completing tombstones the row, and completing again revives it. Deleting a task does **not** delete its completions, because they are history.

## `task_exception`: a change to one occurrence

| Field | Type | |
|---|---|---|
| `id` | `exception:<task_id>:<occurrence_date>` | |
| `task_id` | string | |
| `occurrence_date` | date | The date in the rule that this exception replaces. |
| `kind` | `skip` or `change` | |
| `date` | date or null | `change` only: the date the occurrence moves to. Null keeps the occurrence date. |
| `time` | time or null | `change` only. Null keeps the task's time. |
| `duration` | minutes or null | `change` only. Null keeps the task's duration. |

**Re-planning a day** writes exceptions for that date. A one-off addition is an ordinary dated task. **Reset day to routine** tombstones every live exception whose `occurrence_date` or moved `date` falls on that day.

**This and following.** To edit from an occurrence D onward:
1. Set the old task's `ends_on` to the day before D.
2. Create a new task as a copy of the old one, with the edit applied and `starts_on = D`.

## Placement in a block (local, not yet synced)

Second Brain can place a task in one day's occurrence of a timed routine (a "block"), written on the task's Markdown line as `🧱 <routine id> <YYYY-MM-DD>` (November 5, 2026). The date is the occurrence's own date, as `task_completion` and `task_exception` key it, so moving or retiming that occurrence keeps the tasks placed in it.

Proposed optional `task` fields, **not sent yet**:

| Field | Type | |
|---|---|---|
| `block_task_id` | string or null | The routine's id. |
| `block_date` | date or null | The occurrence's own date. |

Why they stay local: the hub accepts a payload with unknown fields (its Zod object schema strips them rather than rejecting them), but it folds every change into its snapshot through that schema, so the fields would be dropped there and from every phone write, and Second Brain would see them missing on every pull and send them again. Until Macklin Life's `task` schema carries them, the placement lives only in the Markdown line: rows built from a line leave it out, a hub row written back into a line leaves it as it is, and placing a task changes no synced field other than its date and time.

## Deletion

Deleting a task tombstones it, along with its live sub-tasks and its exceptions. Its completions stay.

## Other entities

`pomodoro_completion` gains `task_id` and `task_occurrence_date`. Both are nullable, and both are set together or neither is. They sit alongside the old `schedule_task_*` pair.

## Migration from schedules (server, one time)

All writes go through the change log, so phones pull them.

- **Recurring schedule.** It becomes the project `<schedule title>`. Each of its tasks becomes a `task` with the same `id` and these fields:
  - `recurrence = { interval: 1, unit: 'week', weekdays: <recurrence_days> }`, or `{ unit: 'day' }` when it lists all seven days.
  - `time = starts_at`.
  - `duration = ends_at − starts_at`, adding 24 h when the result is negative (overnight). Equal times mean no duration.
  - `labels = [category]`.
  - `starts_on` and `ends_on` taken from the schedule.
  - `notes` and `position` copied.
  - `date` = the first rule date on or after the migration day, within the range.

  `is_active` is ignored: the app has not used it since v11, so every schedule migrates as active (decided by Macklin, October 3, 2026).
- **One-off schedule on date D.** Its tasks become dated tasks (`date = D`, time, duration and labels as above) in the project `Day plans`, with section = the schedule title, and keep their ids. Each recurring task whose rule falls on D gets a `skip` exception for D, so the old "one-off wins" behaviour is preserved.
- **Overlapping recurring schedules.** The old app showed only one recurring schedule per day (the highest position); every routine now shows on its days. The dry run lists the days where that changes. **Open:** whether to keep it, or end or skip the hidden routines.
- **Completions.** Completions of deleted tasks are skipped and counted in the dry run. Each `schedule_task_completion` becomes a `task_completion` with the same id, `task_id`, `occurrence_date` and `completed_at`.
- **Old rows** stay as they are until the phone has switched. After that they are tombstoned in a separate, confirmed step.

The migration is idempotent. Running it again only writes rows that are missing.
