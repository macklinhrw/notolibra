# Tasks and Schedule (0.2.206)

**Requested September 26, 2026.** Macklin asked for "another app" copying Todoist's functionality, with a Google Calendar view for scheduled tasks, then clarified that he meant an app inside this app. His journal lists Todoist, Google Calendar and Macklin Life as the productivity tools the workspace could absorb.

## Defaults chosen in this increment (open for review)

Macklin did not choose between these options before implementation. They are engineering defaults with their reasons, not confirmed product decisions.

1. **Tasks are Markdown in a tasks folder.** The Inbox is `Tasks/Inbox.md` and each project is a note in `Tasks/` (Settings → Notes & templates → Tasks folder). This follows §2's Markdown authority: the notes open, edit, link, search and sync like any other note.
2. **Only the tasks folder holds tasks.** A read-only count of the Roam vault found about 2,050 checkbox lines, 1,850 of them open, and most are plan checklists. Treating every checkbox as a task would bury the Inbox. Dated checkboxes elsewhere, such as in daily notes, could be added later through the knowledge index.
3. **Obsidian Tasks syntax, extended.** 📅 is the date, 🔁 the recurrence, 🔺/⏫/🔼 are Todoist's p1/p2/p3 (p4 has no mark), and ✅ is the completion date. ⏰ (time of day) and ⏱ (duration) are added for scheduling. They are written before the Tasks fields, because that plugin reads its fields from the end of a line and stops at text it does not know; it still reads the date, recurrence, priority and completion. Labels are tags, which are pages in this app.
4. **Todoist's recurrence behavior.** Completing a recurring task moves it to its next date in place, skipping dates already past; it does not leave a completed copy. `every!` and `when done` repeat from the completion day. Completing a task completes its open sub-tasks; a recurring task reopens them.
5. **A built-in calendar, no Google account.** The calendar is named **Schedule** so it is not confused with the daily-note **Calendar** sidebar. Google Calendar sync (read or write) is not included.
6. **Todoist's quick-add language.** `#` picks a project only when one exists by that name; otherwise the word stays in the title as a tag.

## Format

```markdown
---
date: 2026-09-26
tags: []
aliases: []
related: "[[2026-09-26]]"
---
- [ ] Loose task in no section

## Errands
- [ ] Groceries #errands ⏰ 09:00 ⏱ 1h ⏫ 🔁 every week 📅 2026-10-03
	Oat milk, not dairy.
	- [ ] Eggs
- [x] Post office ✅ 2026-09-26
```

- `##`–`######` headings are sections. A first-level heading before any section is the note's title.
- Nested checkboxes are sub-tasks.
- Indented text and plain bullets directly under a task are its description.
- Checkboxes in fenced code, `%%` comments and frontmatter are ignored.
- New lines use the note's existing indentation (tab, two or four spaces), or a tab by default.
- Edits change individual fields in place and keep block IDs (`^id`) at the end of the line, so hand-written lines are left alone.
- A timed task with no duration shows as 30 minutes; nothing is written for it.

## Tasks

Open it from **New tab → Tasks**, the ribbon, or Workspace views. It opens among the documents, not in a sidebar.

**Views:**
- **Inbox** and each **project**: tasks by section, with sub-tasks nested and collapsible, and **Show completed**.
- **Today**: overdue tasks, with **Reschedule to today**, and today's tasks.
- **Upcoming**: overdue, the next 14 days and later.
- **Completed**: grouped by completion day.
- **Labels**, and a **Search** field.
- Counts appear in the sidebar. In narrow panes the sidebar overlays the list on demand.

**Adding tasks.** **Add task** (or `q`) opens the composer; each group also has an inline **Add task**. The title understands:
- natural dates and times: `tomorrow 3pm`, `fri`, `next week`, `this weekend`, `tom`, `sep 30 9am`, `2pm - 3:30pm`, `at 3` (3 PM), `by friday`;
- `every …` recurrence;
- `for 45 min` durations;
- `p1`–`p4` priorities;
- `#Project`, `/Section` and `@label` (written as a tag).

Recognized fields show as chips; the date chip's × keeps the words in the title instead. Date, priority and project buttons override what was typed.

**Working with tasks.**
- The priority-colored circle completes a task. The notice offers **Undo**, which reverts only lines still exactly as the completion left them.
- Clicking a task opens its dialog: title, description, sub-tasks, project (moves the task with its sub-tree), date, time, duration and repeat, priority, labels, **Show in note**, and delete (confirmed twice).
- Row actions set a date or open a menu (Show in note, Delete).
- Drag a task onto:
  - another task, to place it before that task;
  - a section, to move it there;
  - a sidebar project or Inbox, to move it there;
  - Today, to reschedule it;
  - a day in Upcoming, to schedule it for that day;
  - the Schedule pane.
- Links and tags in titles work: wiki links open their note beside the app, and tags filter by label.

## Schedule

A Google Calendar-style view with **Day**, **3 days**, **Week** (follows Settings → Calendar → week start) and **Month** layouts, plus Today and previous/next.

- **Timed tasks** are blocks, tinted by priority. Blocks that start close together are placed side by side; a block that starts well after the ones it overlaps is drawn over them, slightly indented (see *Overlapping blocks*, October 13, 2026). Drag a block to move it (15-minute steps, across days); drag its bottom edge to change its duration; drag it into **All day** to remove the time. Clicking opens the task dialog, and its circle completes it.
- **Undated tasks** appear in the **All day** row; drag one into the grid to give it a time.
- **Empty slots**: press and drag to select a time range, then name the new task (it goes to the Inbox). Double-click the All day row to add an all-day task.
- **The tray** lists overdue and undated tasks. Drag them onto the grid; tasks from the Tasks pane can be dropped the same way.
- **Month** cells list up to four tasks with compact times and "N more". Drag chips between days; the date opens that day.
- A red line marks the current time. The view opens scrolled to about an hour and a half before now.

## Architecture

`src/tasks/`:

| File | Role |
| --- | --- |
| `model.ts` | One task line: parsing, field edits, formatting |
| `recurrence.ts` | Rules, canonical wording and next dates |
| `document.ts` | Sections, sub-trees and descriptions of one note; pure text edits (toggle, update, insert, move, delete, sections, line-level undo), each locating its task by exact line text first |
| `quick-add.ts` | Todoist's language, on chrono-node 2.10.1 (MIT, English locale only) |
| `layout.ts` | Overlap columns for day views |
| `store.ts` | Loads the tasks-folder notes as shared drafts (`workspace.load`), and loads one again when its draft is released (closing a note's last tab releases it). Parses each content revision once, and runs edits one at a time through `setContent`, so autosave, conflicts and open editors behave as for typing |
| `TasksPane.tsx`, `SchedulePane.tsx`, `TaskEditor.tsx`, `QuickAdd.tsx`, `TaskRow.tsx`, `controls.tsx`, `TaskText.tsx` | Interface |

Details:

- **Stale edits are refused.** An edit whose task line changed underneath it fails with "This task changed in its note", rather than guessing.
- **Missing notes are created on first use.** A missing Inbox or project is created through `createConfigured({ kind: 'tasks' })`, which gives it the standard new-note properties and no template.
- **Rendering stays cheap.** The panes re-render only when the tasks folder's content changes. Typing in other notes reuses the same memoized index, so no task work runs on the typing path.
- **Tailwind scope.** Popover utilities live in `popover-classes.ts`, the only file in this folder that Tailwind scans.
- **Registration.** Both applets are ordinary pane kinds (`tasks`, `schedule`) in the registry, launcher (Organize), ribbon (shown by default) and Workspace views. Their view state (view, project, label, completed toggle, sidebar, calendar mode, anchor date, tray) persists with the pane.

## Not included

Todoist features outside this increment:
- the filter query language and board layout;
- comments and attachments;
- reminders and notifications;
- deadlines, separate from the date;
- project colors, favorites and archiving;
- nested projects (notes in sub-folders show as `folder/name`);
- section rename and reorder;
- collaboration, and karma/productivity statistics;
- voice capture ("Ramble");
- Google Calendar sync.

Macklin Life's schedule data is not connected.

## Validation

- `tests/tasks.test.ts`: task lines, recurrence (month ends, leap years, `when done`, skipping past dates), note structure, edits and undo, quick add, and layout.
- `npm run test:tasks`: hidden desktop test with a temporary vault. It covers:
  - the launcher, and that ordinary checklists are excluded;
  - completion with Undo, and recurrence;
  - quick add with the `q` shortcut;
  - overdue rescheduling;
  - the Inbox, including opening and closing its note (the list must reload it), a new project and sections, with the section form aligned to the list;
  - the task dialog (priority, description, sub-task);
  - drag-moving a task into a section;
  - Schedule move, resize, tray drop and range creation;
  - Week and Month views;
  - the narrow overlay;
  - external edits;
  - restart.

  Screenshots go to `.impeccable/review/tasks-*.png` and `schedule-*.png`.
- `npm run test:applet-launcher` and `npm run test:ribbon` count the two new applets.

Validated September 26, 2026: type checking, the production build and all 536 unit tests passed. `test:tasks`, `test:applet-launcher`, `test:ribbon` and `test:settings` passed against the built app in hidden windows. Typing latency with Tasks or Schedule open was not measured (`test:input-latency` does not open them).

## Crowded times (0.2.207, September 27, 2026)

**Reported.** Macklin showed eight reminders a few minutes apart in Week view, squeezed side by side into slivers too narrow to show more than their bells. He asked for a visual way to group them, with a click to see all.

**Grouping.** The day-column layout now reports each item's overlap cluster. When a cluster needs more columns than fit at 56 px each, measured from the column's actual width, the cluster is drawn as one stacked card instead:

- the card shows the count and whether the items are reminders, tasks or both;
- it lists as many titles as its height allows, then "+N more";
- the time range is in its tooltip.

The same cluster can spread out in a wider view: Day view usually fits all eight. Clusters that fit keep the ordinary side-by-side layout.

**The list.** Clicking the card opens a list of everything in it, in time order:

- a task's circle completes it;
- a row opens the task dialog, or the note at the reminder;
- **Open in day view** switches views.

Month view's "N more" opens the same list instead of jumping to Day view.

**Validation.** `tests/tasks.test.ts` covers `crowdedGroups`. `npm run test:schedule-groups` covers:

- the reported case in Week view, as one card of eight with no slivers;
- the list and opening a reminder;
- Day view spreading the items out at readable widths;
- the month overflow list.

**Day view (same day).** Macklin reported that Day view needed the same fix. There the eight reminders fit side by side, but as a four-by-two staircase with the current-time line through it, which is still hard to read.

- **Grouping rule.** Any cluster of more than three overlapping items now groups, in every view, as well as clusters too narrow at 56 px per item. Up to three overlapping items stay side by side when they fit.
- **Wide cards list items in a grid.** A wide card lays its items out in rows of roughly 170 px, each with its bell or task circle, compact time and title. In Day view all eight show with their times, and "+N more" appears only when they don't fit.
- **Minimum height.** Cards are at least one row tall, so items within the same minute still show titles.
- **Column width.** The width is measured before paint when switching views; the previous view's width had briefly grouped items that fit.

`npm run test:schedule-groups` now runs at a typical window size and checks all eight in the Day card with their times, and that a two-task overlap stays side by side.

**Every view (same day).** All Schedule views now use the same rules:

- **Day, 3 days and Week** share the time grid, so each groups crowded clusters as described above.
- **Month** cells show four items and "N more", which opens the list.
- **The All day row** above the time grid now also shows at most three chips per day. When there are more, it shows two and "+N more", opening the list of that day's all-day tasks. A crowded day no longer makes the row grow.

`npm run test:schedule-groups` covers the All day list (five tasks), 3 days, and a Month list of fifteen items.


## One system for tasks and the schedule (October 3, 2026)

Macklin asked for one system: "no separate objects for schedule/tasks — only one system". The design is in [Unified tasks](tasks-unified-design.md), and the shared data format is in [Tasks sync contract](tasks-sync-contract.md).

### Identity

- **Stable ids.** Every task in the tasks folder gets a `🆔` id. It is the Obsidian Tasks plugin's own field: six lowercase letters and digits, written last on the line.
  - The id is assigned the first time the task is seen, once its notes have been left alone for 2.5 seconds, so typing is never interrupted.
  - A copied line that repeats an id gets a new one. The first task in path order keeps the original.
- **What uses the id.** Edits, the task dialog, drag and drop, Pomodoro's linked task and notifications all find a task by its id first. Line text is only a fallback.
- **`⛔` (depends on)** is recognised and kept as written, so it never ends up in a title.

### Occurrences

A repeating task is one line with many dated occurrences.
- **The ledger.** Completions and per-day exceptions (skip, or a move or retime) are kept in app data, not in the note (`src/tasks/ledger.ts`, written to `userData/tasks/<vault>.json` by `electron/task-data.ts`). The rows use the shared sync format.
- **📅 is the next open occurrence.** Completing that occurrence (or skipping it) moves 📅 on, past days already done or skipped.
- **Completing another day.** Completing a different day's occurrence from the calendar records it without moving 📅.
- **Ending a series.** `🔁 … until 2026-12-31` ends a series. Completing its last occurrence completes the task.
- **Routines.** A routine is a repeating task with a time. A missed one stays missed and is never overdue: lists show the routine under its next open day from today. A repeating to-do without a time is still overdue once it passes, as in Todoist.
- **What the calendar shows.**
  - Every day the rule gives, from the earlier of today and 📅 onward.
  - Recorded completions on earlier days.
  - A moved occurrence on the day it was moved to.
  - Skipped occurrences faintly with a dashed border, so they can be restored. A moved one has a dashed border too.

### The applet

**The Tasks applet is now also the schedule.** The sidebar holds Inbox, Today, Upcoming, Completed, **Calendar** (Day, 3 days, Week, Month), projects and labels. The **Schedule** pane is the same applet opening on its calendar, without the sidebar.

**Today** shows overdue and untimed tasks beside the day's timeline. In panes narrower than 860 px the timeline sits below the list.

**Routines in the calendar:**
- Checking a routine's occurrence completes that day only.
- Dragging it to another day moves that day only.
- Dragging it to another time, or resizing it, asks **Only this day**, **This and following days** or **Every day**. "This and following" ends the old series the day before (`until`) and continues as a copy with a new id.
- Right-click an occurrence for **Skip this day**, **Restore this day** and **Back to its routine time**. Right-click a day for **Reset day to routine**. A re-planned day's date is outlined in the week header.

**Re-plan** (Today, or Day view on today) works on the rest of the day's open timed blocks:
- **Start the rest from now**.
- **Push the rest 15, 30 or 60 min later**.
- **Squeeze the rest into the time left**: proportional, with gaps going first and a five-minute floor.
- **Skip the rest of today's routines**.
- **Reset day to routine**.

Changes start at least five minutes from now, on a five-minute mark. Routines change for that day only; one-off tasks change themselves.

**Completed** is drawn from the ledger, so routines' days show too, each with the time it was done. Tasks completed before the ledger existed keep their ✅ date.

### Completion log

Each day's completions are listed in one note in the tasks folder's `Log` folder, such as `Tasks/Log/2026-10-03.md`: `- ✅ 07:31 Shower · Weekdays`.
- **Source.** The note is drawn from the ledger, so unchecking a task takes its line out.
- **Which days are written.** Only days whose completions change while the app runs. Opening the app never rewrites old logs.
- **What is kept.** Other text in the note stays.
- **Not a project.** The Log folder is excluded from the task index.
- **Setting.** Settings → Tasks → **Keep a completion log**, on by default.

### Sync with Macklin Life

Off by default. To turn it on:
1. Open Settings → Tasks and enter the server address and the sync token. The token is kept with the system keychain in app data and is never sent back to the window.
2. Turn on **Sync with Macklin Life**.

The status line shows the last sync or the error, with **Sync now**.

How it works (`src/tasks/sync/`):
1. **Noticing edits.** Edits in task notes are noticed about a second after they happen and stamped per field (`observeLocal`). A line that disappears counts as a deletion.
2. **When it syncs.** A sync runs a few seconds after a local change, every two minutes, on returning to the window, and on Sync now. Each sync:
   - sends anything still queued;
   - pulls the hub's change log from its cursor;
   - merges each row field by field with what the hub has, the newer change winning;
   - writes the hub's winning fields into the notes: new tasks (creating project notes, nested ones in subfolders), edits, moves between projects, sections and parents, and deletions;
   - queues and sends what the hub lacks.
3. **Mid-sync changes.** Changes made during a sync win over the sync's copy of them.
4. **Fields notes can't hold** (`starts_on`, `position`, `created_at`) are kept from the hub's row.
5. **Requests** go from the main process. HTTPS is required, except on localhost.

The Macklin Life side (the new entities, field-level merge on the server, migrating schedules into tasks, and the rebuilt phone app) is in that repository. It is not deployed until Macklin confirms.

### Files

| File | Role |
| --- | --- |
| `ids.ts` | Id generation and assignment |
| `occurrences.ts` | Occurrences in a range, a task's open date, its next date |
| `ledger.ts` | The completion ledger and exceptions, the sync journal, per-vault store |
| `log.ts`, `background.ts` | Log notes, and the app-wide hooks for ids and logs |
| `replan.ts` | Shift, pack from now, squeeze |
| `CalendarView.tsx` | The calendar, on occurrences (was `SchedulePane.tsx`, now a re-export) |
| `sync/rows.ts`, `sync/engine.ts`, `sync/client.ts`, `sync/SyncSettings.tsx` | The shared row format and merge, the sync plan, the controller, and Settings |

### Validation

- `tests/task-occurrences.test.ts`: ids, `until`, the rule falling on a day before or after its anchor, occurrences with completions, skips and moves, open dates for to-dos and routines, completing one occurrence, finding a task by id after its line changed, ending a series, skip and restore, splitting a series, ledger tombstones, reset day, and the merge converging in any order.
- `tests/task-sync.test.ts`: rows from task lines, field stamps, deletions, the sync plan (merging, queueing, cursor, ignoring other entity types), ledger rows, new tasks from the hub, passthrough fields, titles and labels, log notes, re-planning, and the main-process data service with tokens and https.
- `npm run test:task-routines`: hidden desktop test.
  - Ids are assigned.
  - A routine shows on each day of a 3-day view.
  - Completing tomorrow's occurrence leaves 📅 alone, while completing today's moves it past tomorrow.
  - The day's log note is written.
  - Skipping a day moves 📅, and Reset day brings it back.
  - An "Only this day" move keeps the routine's time.
  - Completed lists the ledger.
  - Sync against a local stand-in for the hub sends tasks, completions and exceptions, then writes a phone-made task and a retime into the notes.
- `npm run test:tasks`: updated for timed tasks on Today's timeline. `test:schedule-groups`, `test:notifications`, `test:pomodoro`, `test:applet-launcher`, `test:settings`, `test:ribbon`, `test:theme-contrast` and `test:theme-sweep` pass.

## Fitting the calendar, and long lists (October 3, 2026)

After the first sync brought in Macklin Life's routines, Macklin reported that "the events on the calendar don't fit super well" and that text overflowed the cards. The 48 px hour gave a 20–30 minute block about 24 px, and titles were held to one line.

**Calendar blocks (`layout.ts` → `eventFit`, `hourHeight`)**
- **Hour height.** The default depends on the view: 72 px per hour in Day, 68 in 3 days and Week.
- **Zoom.** ⌘ or Ctrl + scroll, or a trackpad pinch, zooms from 0.5× to 2.5× around the pointer. The zoom is kept with the pane.
- **Titles.** A title wraps onto as many lines as its block holds, breaking between words and hyphenating where the platform supports it.
- **Times.** The time has its own line when one fits:
  - the full range when the block is wide;
  - `9:25a–12:25p` when it is medium;
  - the start only when it is narrow.

  A one-line block shows the start after the title (`First meal, 9:05a`), or nothing in a narrow column.
- **Narrow blocks.** Under 90 px wide there is no checkbox, and the right-click menu completes the block. Under 130 px the repeat mark is hidden.
- **Hover.** The full title and time show on hover.
- **Spacing.** Back-to-back blocks keep a 2 px gap. Event times use the title's colour.
- **The unscheduled tray** opens by itself only when something is unscheduled. Its toggle still remembers a choice.

The phone's day timeline follows the same rules (Macklin Life `src/features/tasks/timeline.ts`). It also has pinch-to-zoom, with −/+ buttons as a fallback.

**Past blocks.** Once its day has passed, a timed one-off task shows its date muted rather than in the overdue red. It is a missed block, not overdue (see the contract).

**Long lists.** A synced "Day plans" project of about 250 tasks took 500 ms to open, because every row built its date picker and menu. Now:
- rows build those controls the first time they are hovered or focused;
- lists render 60 rows at once and the rest in batches of 120 while the app is idle;
- off-screen rows skip layout and paint (`content-visibility`).

The same project opens in 25–40 ms (`npm run test:task-list-speed`). `archive/electron/scripts/capture-calendar-fit.mjs` writes screenshots of a real routine day in each view to `.impeccable/review/calendar-fit-*.png`.

## Tasks in chat (October 3, 2026)

Macklin asked for "a button in the tasks app that lets me open and attach the current context in the chat applet, and maybe any skills needed to give any info needed to modify and change schedule info+sync".

**Ask chat.** The button is in the Tasks header and in the calendar header. It opens the chat with a **Tasks chip** for the view:
- Today;
- the calendar's day, three days, week or month;
- Upcoming's two weeks;
- or a project's next week with its open tasks.

**What the chip sends.** The chip captures its content when the message is sent (`src/tasks/agent.ts` → `describeTasks`):
- **Schedule:** the current time, and each day's occurrences with time span, title, id, state (open, done or skipped), recurrence, project and labels.
- **Overdue:** overdue to-dos, when the range includes today.
- **Guide:** how tasks work here. It covers the ledger as the record of what happened, missed blocks, one-day versus this-and-following versus every-day changes, the re-planning rules from the `fresh-schedule`/`macklin-life` skills (five-minute buffer, non-overlapping blocks, shorten before dropping), atomic tasks, and whether sync with Macklin Life is on.

Clicking the chip opens the Tasks calendar on its day.

**Task tools.** These are `second_brain` app tools, answered by the window for both Codex and Claude:

| Tool | Does |
| --- | --- |
| `tasks_schedule` | Each day's occurrences from `from` to `to` (31 days at most) |
| `tasks_find` | Tasks by text, project or label, with their ids, and the projects |
| `task_add` | An inbox to-do, a dated or timed block, or a routine |
| `task_update` | The task itself (every day, for a routine) |
| `task_complete` | Records one occurrence, or a one-off task, as done, or reopens it |
| `task_skip` | Skips one day of a routine, or restores it |
| `task_move_occurrence` | Moves or retimes one day of a routine, or puts it back |
| `task_change_following` | Changes a routine from a day on |
| `day_reset` | Puts a day back to its routines |
| `task_delete` | Deletes a task; its completions stay |

The tools run through the applet's own actions, so the notes, the completion ledger, the log notes and Macklin Life sync behave exactly as when you change tasks by hand. After a change, a tool waits for the task index to refresh, so the model's next read sees the change. The chat's standing instructions point at these tools and say never to change a task's 🆔.

Validation: `npm run test:task-chat` (fake Codex, hidden window). It covers the chip and its payload, then each tool against the notes: moving one day, skipping, completing (with the routine's next date), adding, this-and-following (`until`), updating, reset day (restoring a skip), a refused bad id, and the chip opening the calendar.

## Planning rules, and skipped days (October 3, 2026)

The chat re-planned an evening and put face care straight after the shower, against a rule kept in Macklin's personal `macklin-life` skill. Skills load only when the model chooses to use one, and other users won't have them. Macklin: "not everybody is going to have my skills files if we distribute this app, nor my particular vault setup — maybe the rules get added as a tasks note linked from the tasks app, and our rules go there? then are used as context".

**The Planning rules note.** `Tasks/Planning rules.md` is part of the Tasks applet, at **Planning rules** in the sidebar.
- On first use it is created from a general starter (`rules-template.ts`): planning a day, what counts as done, atomic tasks, reporting back, and an empty **My rules** section.
- It is not a project. Neither are `AGENTS.md` or `CLAUDE.md` files a vault keeps in the tasks folder.
- The Tasks chip sends it in full, after the guide, and it takes precedence.
- `tasks_schedule` names it in every reply.
- The chat's standing instructions say:
  - the user's rules are vault notes that override habits and skills;
  - planning rules live in this note;
  - `AGENTS.md` files are followed where a vault keeps them;
  - a lasting preference the user states is recorded in the same turn (planning ones under **My rules**), so it outlasts the conversation.

**In Macklin's vault**, on October 3, 2026:
- **The note.** It starts from the general rules, with **My rules** filled in from the `macklin-life` and `fresh-schedule` skills: separate care tasks, face care 30 minutes after a shower, the morning chain, wake-triggered tasks, the sleep anchor from [[Health Profile]], durations of record, rotations, and re-planning order.
- **The skills** (in `~/Programming/macklin-skills`, not tracked by git) now defer to the note. They use the unified task commands. Backups are in `/tmp/ml-dry/skills-backup/`.
- **The root `AGENTS.md`** names the note in its Macklin Life section.

**Skipped occurrences leave the grid.** After a re-plan, faint skipped blocks sat under the new ones. Now each day shows a small **N skipped** button: in the All-day row in the calendar, or at the top of Today's timeline. It lists that day's skipped occurrences, each with **Restore**, and offers **Reset day to routine**.

## Steering a reply (October 3, 2026)

A message sent while the chat is replying is queued as before. It now also has a **Steer** button, which sends it into the reply under way instead of after it:
- **Codex** takes it through `turn/steer` against the running turn.
- **Claude Code** receives it as a user message with priority `next`. The CLI injects it at the agent's next tool call. If the reply ends first, the CLI answers it straight after as its own turn, which the session gives a new turn id.
- **A reply that has just ended** puts the message back in the queue, so it sends normally.

Tests: `test:chat` (a steer reaches the running Codex turn and starts no new turn) and `test:chat-claude` (priority `next`, then the follow-up turn).

## Sync fixes (October 3, 2026, evening)

- **Rejected pushes.** Second Brain wrote a daily rule's weekdays as `null`. The server's schema takes a list, so it rejected every push holding a daily routine, and changes queued behind them never left. The chat still reported "synced". Fixes:
  - Rules are now sent with `weekdays: []`.
  - Queued changes are normalized before sending.
  - A sync failure is saved with the data (`lastError`).
  - The chat's guide states the real sync status, and says not to claim a change reached the phone unless it did.

  The contract now says weekdays is always a list.
- **No keychain.** Hub tokens are kept in app data with owner-only permissions (0600). macOS asked for the keychain password at every launch, because an unsigned build's signature changes with each rebuild, so "Always Allow" never stuck. A token saved earlier in the keychain asks to be entered again.

## Calendar: short blocks and routines starting later (October 3, 2026, evening)

- **Routines starting later.** A routine shows from its next date on. A routine starting tomorrow had appeared today too, so the new Default day doubled tonight's Floss, Brush teeth and Evening face care. A completed or skipped day still shows through the ledger.
- **Real lengths.** Blocks are laid out at their real lengths, and a task with no length is a moment. "Hue lights off" no longer draws as 11:00–11:30, and "Apply sunscreen" no longer pushes First meal into a side column.
- **Pushed down, not squeezed.** A block too short for a line of text (a 5-minute cooldown) draws at the smallest readable height. The block after it starts just below it rather than squeezing in beside it.
- **Runs become one card.** Three or more such blocks back to back, each starting within five minutes of the last ending (a morning's shower, cooldown, floss, brushing and reminders), become one card at their real times. The card lists the blocks, and a click opens the list with checkboxes. Drawn one under another, they had pushed the day about an hour off the clock.
- **Tests.** `tests/tasks.test.ts` covers the run grouping.

## Undo and redo (October 3, 2026)

**⌘Z / Ctrl+Z** in the Tasks applet undoes the last task change, and **⇧⌘Z / Ctrl+Y** redoes it, with a notice naming what changed ("Undid the change to “Call dentist”").
- **What counts as a change:** a calendar move or resize, a drag in a list, a routine's one-day move, retime or skip, "this and following", a completion, adding or deleting a task, Reset day, and the chat's task tools.
- **When the keys apply:** when the Tasks pane was the last place clicked and no text field or editor has focus. A note editor keeps its own undo.

How it works (`src/tasks/history.ts`):
- **Steps.** Each action is one step holding the notes it changed (text before and after) and the ledger rows it changed. History is kept per vault while the app runs, up to 50 steps.
- **Undoing.** Notes are restored through the shared drafts. Ledger rows are restored with fresh stamps, so an undo syncs to Macklin Life like any change.
- **Conflicts.** If a note changed after the step, the step is kept and a message says why it can't be undone.
- **Not recorded.** Changes synced from the phone (`taskActions(…, { history: false })`) and assigning ids.

Tests: `tests/task-occurrences.test.ts` (steps and row restore); `test:tasks` undoes and redoes a calendar resize and move by keyboard, and `test:task-routines` a routine's one-day move.

## Checking things off (October 3, 2026)

- **Today's checklist holds the whole day.** Every occurrence for today is in it: routines and timed blocks in time order, then tasks with no time. Each row's checkbox completes that day's occurrence. Done ones stay, checked, and skipped ones are left out. Before, timed tasks were only on the timeline beside the list.
- **Calendar cards:**
  - Each line in a multi-task card is its own control: the checkbox completes the task, and the title opens it.
  - The card's header, or "+N more", opens the full list.
  - A run of short steps fills its card, growing to up to four lines and nudging what follows. Its count sits in a corner badge.
- **Easier to hit:**
  - Checkboxes in blocks, chips and card lines have a larger click target.
  - Blocks keep their checkbox down to 60 px wide (it was 90 px).
- **Tests:** `test:task-routines` checks the checklist order and ticking off a line inside a card.

## Today's length in the checklist (October 4, 2026, 0.2.216)

When one day's occurrence is lengthened or shortened (a calendar resize with "Only this day", or a re-plan from the chat), its checklist row now shows that day's length, as the calendar does. The row already used the occurrence's time, but it took the duration from the task line, so Work block 1 read "3 h" while the calendar showed 12:15–2:35. `archive/electron/scripts/test-task-routines.mjs` resizes today's occurrence and checks the row.

## Overlapping blocks drawn on top (October 13, 2026)

**Reported.** In Week view, a 4:00–4:50 workout and a work block from 4:45 overlapped by five minutes. They were squeezed into two half-width columns, and the stacking pass pushed the later block down below the earlier one. Macklin said they "really should be on top of each other".

**Rule.** This replaces "side by side when they overlap" for blocks that start well apart.
- A block that starts at least 30 minutes (`cascadeAfter` in `layout.ts`) after **every** block it overlaps is drawn over the topmost of them. By then the earlier block's title and time show above it.
- It stays in that block's column at full width, is indented 10 px per level (`cascadeIndent`), and is raised one z-level per level. A ring in the page color keeps the edge visible.
- Blocks that start within 30 minutes of each other still share columns, so neither hides the other. A same-start pair is always side by side, and the crowded-cluster grouping is unchanged.
- The stacking pass no longer pushes a cascaded block below the block it overlaps; it sits at its own time.
- `ItemPlacement` gains `depth` (0 = not cascaded). Reminders use the same indent.

**Validation.** `tests/tasks.test.ts` covers the reported pair, a same-start pair, widening over freed columns, and nested depth. `npm run test:schedule-groups` still passes, including "a small overlap stays side by side" (tasks 15 minutes apart). `npm run test:calendar` was already failing before this change, waiting for a `Narrow pane` menu item; it fails identically on the original code.


## Redesign: blocks hold the work, chat re-plans as a diff (November 5, 2026)

**Requested.** Macklin asked for "complete redesign mockups for the schedule view as well as other task views that fit the app rather than being a copy of Todoist". The 3-day view showed "Work block 2" on every day with nothing to say what it was for. He was shown four mockups ([mockups/schedule-redesign.html](../mockups/schedule-redesign.html)): A, Today; B, a quieter Week; C, a project as a note; D, re-planning with chat as a diff. He chose **A and D**. B and C were not chosen.

**A · Today: blocks hold the work.**
- The day is a timeline centred on now, not a grid of equal hours.
- Finished blocks fold to one line each with what got done ("3 tasks done in Notolibra", "Tobira 4 · 64 cards").
- The current block opens: a bar of time elapsed, the tasks placed in it with their estimates, linked notes, a Learn practice, and the focus timer with Pause and +15 m.
- A block with nothing placed in it says so and offers **Fill from <project>**.
- Coming blocks show the tasks placed in them, and say when the estimates run over the block.
- Runs of short steps (the wind-down) are one card of step chips.
- A right rail shows time left per label (done of planned), the tasks not yet placed in a block (dragged onto one to place them), and the day's daily note.

**D · Re-planning with chat is a diff.**
- Chat's schedule changes arrive as a proposal; nothing changes until it is applied.
- On the timeline each changed block keeps its old place as a dashed outline beside its new one, which carries a numbered badge.
- In chat the proposal is a card of numbered rows (old time struck through → new time, and "this day only" for routines), each with a check to leave it out, and the planning rule it followed.
- A banner over the timeline counts the changes, with **Discard** and **Apply** (⌘↩). Applying is one undo step.

**Open for review (engineering defaults, not decided):**
- **Placing a task in a block** is new data. Default: a field on the task line naming the routine and day it is placed in, carried in the sync contract.
- **Hours by label** assume every routine carries a label; Macklin Life's categories already map to labels.
- **Proposals replace direct edits** by the chat's task tools; a setting could keep applying at once.
- **Colours by label** use the theme's roles (accent, link, warning, success, muted), as Kind colours do in the design system.

**Built (November 5, 2026, branch `t3/a2732865`).** Both parts, as described above, with these defaults:
- **Placement field:** `🧱 <routine id> <YYYY-MM-DD>`, after ⏰/⏱ and before the Obsidian Tasks fields. A one-off placed in a block takes that day's 📅 and drops its own ⏰. Kept local: the hub keeps unknown fields out of its snapshot and the phone drops them, so `block_task_id` / `block_date` are listed in the sync contract as proposed, not sent. Macklin, the same day: the phone app will be remade later, so placements stay local until then.
- **What proposes:** moves, retimes, skips, "this and following", Reset day, placing, and adding or updating a task's date, time, duration or repeat. Completions, titles, labels, notes, undated tasks and deletes apply at once.
- **One pending proposal per vault.** The same chat's calls stack onto it (a newer change to the same item replaces its row, keeping its number); another chat's are refused until it is applied or discarded. It is saved with the applet's state (`organize/<vault hash>.json` → `proposals`, with settled proposals' cards and outcomes the chat hasn't read), so it outlasts a quit (Macklin: "pending proposals should be kept"). Apply is all-or-none, one undo step; the outcome reaches the agent once, in its next message's workspace state.
- **Not built:** the Learn practice chip (Organize doesn't depend on Learn). In Today the old place is a dashed row in time order, not a side-by-side outline.
- **This and following** moves the tasks placed in the routine's blocks from that day on to the new series' id, in the same undo step.
- **Time left today** lists labels only; blocks with no label count under **No label**, listed last (it had fallen back to the project's name, mixing projects with labels). A block whose tasks have no estimates says "1 task", not "0 m planned".
- **The floating Pomodoro timer** now uses the floating material (its fill and edge, the floating opacity and blur, no soft shadow), which the floating guard had flagged.
- **Open:** whether deleting a routine should propose.

## Every screen in one design (November 5, 2026)

**Requested.** After Today and the proposals were built, Macklin: "the calendar and rest of the screens in the schedule app all need redesign and rebuilding around a consistent design". He approved [mockups/schedule-system.html](../mockups/schedule-system.html) ("okay go ahead"): Week, Month, Day with a task's details, Upcoming, a project (and Inbox), Completed and Quick add, built from Today's pieces.

**Shared pieces.**
- **One task row:** a single line with the priority ring, label dot and title, then time, length, block and project, muted on the right. It's used in Inbox, projects, Upcoming, Completed and the right panel.
- **Blocks** as in Today: tinted by label, dashed when empty or as a proposal's old place, dimmed when done. They're used in Today and the Day, 3 days, Week and Month views.
- **Day headers** with a bar of planned hours by label, wherever days are listed.
- **A right panel** per screen. A selected task takes it over as its **details panel**, replacing the task dialog everywhere.
- **Colours** come from labels only (theme roles); one-offs with no label are a neutral card, not coloured by priority.
- **Floating surfaces** use the floating material.

**Screens.**
- **Week:** Today's blocks with placed-task counts ("2 tasks", "empty", "15 m over"); done blocks dimmed; runs as one strip; equal columns. Right panel: time by label for the week, and Not yet placed (drag onto any block).
- **Month:** each day shows planned hours as a label bar (done % for past days), its one-off tasks, and a count of its routines, instead of every routine. Clicking a day lists it in the right panel in Today's style, with "Open in Day".
- **Day:** the hour grid with the same blocks; clicking a block or task opens its details in the right panel (when, repeats with the this-day-only choice, label, which project it fills from, the tasks placed in it with Fill, notes, Show in note, Skip today, +15 m).
- **Upcoming:** day headers; each day's routines fold into one line ("11 blocks · 10 h 50 m · 3 with tasks") that opens; tasks without a block say "Not placed". Right panel: the next 14 days' planned hours, placed tasks this week by label, Not yet placed.
- **A project (and Inbox):** the rows grouped by the note's sections, each with its block or "Not placed"; a header line with progress and Open note; the project's inline add. Right panel: the project's hours this week (done and placed), notes linking to it, and the blocks that fill from it. Inbox is the same screen without sections.
- **Completed:** each day lists what got done with the time and the block it was in, under a day header with hours by label. Right panel: each routine's streak over 14 days (a half square when some of the day's blocks were done), the week's time by label, the log note.
- **Quick add:** a floating panel; fields picked out as typed; suggests blocks with room for the task (⇥ goes through them, or "Don't place it"); Enter adds.

**Built (November 5, 2026, branch `t3/4c71843f`).** Every screen above, from shared pieces (`organize/pieces.rs`), with the model's summaries in `organize::screens` and three new `ui` tallies (`SegmentBar`, `Squares`, `ColumnBars`, on the gallery's Progress page). Defaults chosen:
- **Not placed** shows on open one-off tasks with no time and no block, at the top of their note, that have a date or an estimate. Timed one-offs show their time instead.
- **The details panel's scope** for a routine's When and Length starts at "this day only" each time it opens; changing the repeat itself always changes the series. A routine opened from a list shows its next open day.
- **Block suggestions** (Quick add, and the panel's Place) match a routine whose label is one of the task's or names its project, that fills from the task's project, or that is written in the project's note; by day, those the task fits first, then time; at most four. Quick add's `#name` is the project (`@label` is a label), so "#japanese" finds the Japanese routines through the project's name. With nothing matching, the panel's Place lists today's and tomorrow's coming blocks. The first suggestion starts chosen; ⇥ reaches Don't place it after the last.
- **Completed** counts a day's done rows by when they were checked off, and shows the last week's missed routines (ended unchecked, not skipped); its streaks count numbered routines ("Work block 1–5") as one, and a skipped day as no occurrence.
- **Month** shows two one-offs or reminders per day, done % for past days and today once anything is done, hours otherwise; a click selects the day (no longer adds a task; a double click does).
- **The tray** (overdue and undated tasks on the calendar's left) opens only when the right panel isn't shown; the panel's Not yet placed and No date replace it.
- **The sidebar's search** opens from the magnifier beside Add task (the mockup has no search field).
- **Colours:** today's date and the now line are the warning role, as Today's Now badge.

**Deviations from the mockups:** the Day view's block shows its placed tasks' names on one line, not wrapped; the Week's crowded clusters keep their list card (now neutral) rather than one block each; Quick add picks out typed fields as chips under the title, not highlighted inside the text (the text field has no highlight ranges); the details panel's notes are an editable field with the links as chips under it, not rendered text; Completed's rows show the block or project, not Learn's details (cards, lesson); the header's clock reads as the Today header does (24-hour).

**The details panel's title** leaves out the trailing label tags (the Label row shows them); an edit keeps them on the line, and tags typed into the field are taken as written (fixed on review, the same day).

**Open:** whether a click on a Month day should also open its details; whether Not placed should show on undated tasks without an estimate; whether "this day only" should be remembered per routine.

