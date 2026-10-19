# Pomodoro (0.2.208)

**Requested September 27, 2026.** Macklin asked for a Pomodoro applet after reviewing the best-known Pomodoro apps (Session, Flow, Be Focused, TickTick, Focus To-Do, Forest, Pomofocus, Super Productivity and the Obsidian Pomodoro Timer plugin). It was proposed as reusing the Tasks and notification pieces already in the app: the chime, on-time wake-ups, starting a session from a task, and logging to a note.

His daily notes add two signals:

- **2026-09-26:** a "(floating?) widget showing pomodoro time tick down in the window".
- **2023 and 2024 entries:** plans counted in Pomodoros ("Review Chinese1 for 4 pomodoro") and a 50/15 rhythm.

## Defaults chosen in this increment (open for review)

Macklin did not choose between these options. They are engineering defaults with their reasons.

1. **Lengths: 25-minute focus, 5-minute short break, 15-minute long break after every fourth session.** These are the classic defaults. *Superseded September 29, 2026:* lengths now come from timer profiles (below).
2. **Breaks start by themselves; focus waits for you.** *Superseded September 29, 2026:* every phase now starts the next, unless Pause between sessions is on (below). A phase that ended while the computer slept or the app was closed (noticed more than a minute late) still finishes, and the next one waits.
3. **Only finished focus sessions are logged.** Skip ends a phase early without logging it, but moves the cycle on as if it had finished, so the break pattern stays predictable. Reset discards the current phase.
4. **The log is Markdown, one note per day in its own folder.** Macklin decided this (see below); it replaces the first build's `## Focus` section in the daily note. Each finished focus session appends `- 🍅 09:00–09:25 Write the report` to `Pomodoro/<day> Pomodoro.md` for the day it started. The note is created on first use with the standard new-note properties, dated that day and linked to that day's daily note. The range is wall-clock time; when a pause makes the focused time differ, the minutes follow as `⏱ 25m`. Entries count wherever they are in the note, so they can be moved or edited like any line, and a new entry goes after the last one. With Keep a focus log off, nothing is written and the applet shows no history.
5. **The running timer is operational state on this device**, stored per vault like the pane layout. It survives closing the applet and restarting the app.
6. **The floating timer shows while a session runs or is paused, unless the Pomodoro applet is on screen.** It can be turned off in Settings. Its position is remembered on this device.
7. **Notifications and sound follow Settings → Notifications**: the same system notification switch, chime and volume as reminders. Pomodoro phases do not appear in the bell, because they are events rather than things to act on.
8. **Linking a task doesn't change it.** The log records the task's title, and completing it from the applet uses the Tasks applet's normal completion. Pomodoro counts per task (estimated or done) are not written into task lines.

## One note per day (0.2.208, September 27, 2026)

Macklin asked that sessions not go into the daily note: "just like how task items and conversations create their own notes in their own folders, timers on the same day should belong to the same note in its own folder." Each day's sessions now go in one note in the **Pomodoro folder** (Settings → Notes & templates, default `Pomodoro`), named `<YYYY-MM-DD> Pomodoro.md`. The name keeps the notes in date order and avoids sharing the daily note's name, which would make `[[2026-09-27]]` ambiguous.

A new note looks like this:

```markdown
---
date: "2026-09-27"
tags: []
aliases: []
related:
  - "[[2026-09-27]]"
---
# Pomodoro · Sunday, September 27, 2026

- 🍅 09:00–09:25 Write the report
```

A session is filed under the day it started, even when it ends after midnight. The setting **Log to daily note** is now **Keep a focus log**, and the applet reads Today and the week from these notes. No sessions had been written to the vault's daily notes before the change, so nothing needed moving.

## Continuous cycle and timer profiles (September 29, 2026)

Macklin asked that the timer not stop when a break ends: "Pomodoro should continue timer to timer, and auto start the long break once a certain number of timers are done, in a loop." He also asked for a setting that pauses between sessions, and for timer profiles.

- **The cycle runs by itself.** Focus → short break → focus → … → long break after the set number of sessions (Settings → Pomodoro → Long break after, default 4) → focus again, indefinitely. Each phase starts the moment the last one ends.
- **Pause between sessions** (off by default). When a focus session or break ends, the next one waits for Start. The dial says "Up next: Short break", the notification says "Your 5-minute break is next. Press Start when you're ready.", and the floating timer stays up with a Start button. Reset ends the wait. The saved timer records this (`waiting`), so it survives a restart.
- **Timer profiles.** Settings → Pomodoro → Timer profiles lists named sets of focus, break and long-break lengths (1–180, 1–60 and 1–90 whole minutes). Profiles can be renamed, edited, added and deleted; a vault keeps up to 20 and at least one. The defaults are **Classic** 25/5/15 and **Deep work** 50/10/15. A new profile copies the lengths in use. The radio button chooses the profile in use, as does the profile menu above the phases in the applet ("Classic 25/5/15 ▾", with Edit profiles…). A running or paused phase keeps its length; the profile applies from the next phase. Deleting the profile in use switches to the first.
- **Settings.** `pomodoroProfiles`, `pomodoroProfile` and `pomodoroPauseBetween` replace `pomodoroFocus`, `pomodoroShortBreak`, `pomodoroLongBreak`, `pomodoroAutoStartBreaks` and `pomodoroAutoStartFocus`. The old keys are ignored if a settings note still has them; Macklin's vault had none.
- **Saving.** The profile editor keeps its own draft and saves edits in order. Otherwise, choosing a profile right after editing a length was dropped, because the Settings dialog ignores a change while another is saving.

## A phase stuck at 0:00 (September 29, 2026)

Macklin reported a focus session, with Pause between sessions on, that sat at 0:00: no chime, no log entry, no break. The applet's countdown reads the wall clock, but its end was detected by a single `setTimeout`, plus one main-process wake-up for hidden windows. Both count time on a clock that pauses in sleep and can drift from the wall clock. When one fired even slightly before the wall clock reached the end, the check found the phase not yet over, and nothing checked again until the window regained focus. The fix is general, not specific to pausing between sessions:
- While a phase runs, the timer checks once a second. The check is a comparison and causes no render.
- It also checks when the window gains focus or becomes visible.
- A main-process wake-up that fires early waits out the rest.
- After the Mac wakes or unlocks, the main process re-arms every wake-up, so reminders and notifications benefit too.

`npm run test:pomodoro` now runs its first phase with the window's clock 3 s behind the timers'. Before the fix this reproduced the stuck 0:00.

## Using it

**Open it** from the ribbon (the timer icon), New tab → Pomodoro, or a task's **⋯** menu in Tasks → **Start focus**. Start focus links the task and starts a focus session. If one is already running, it only switches the task.

**The applet** shows:
- the timer profile menu, then the phase selector: Focus, Short break, Long break;
- a ring with the time left;
- dots for the sessions done before the long break;
- Reset, Start/Pause/Resume and Skip;
- the linked task, with a checkbox to complete it, a click to choose another, and × to remove it;
- **Today**: each session with its time and task, the total, **Open today’s log**, and a seven-day chart.

Space starts and pauses when the applet has focus. Phases can't be changed while running; pause or reset first. The gear opens Settings → Pomodoro. Panes 720px or wider put Today beside the timer.

**The floating timer** shows the ring, the time left, and the task or phase, with Pause/Resume and Skip. Drag it anywhere; click it to open the applet.

**The ribbon icon** shows the minutes left: in the accent color during focus, green during a break, grey while paused.

**When a phase ends**, a system notification says what happened and what comes next, for example "25 min on Write the report. Your 5-minute break has started." With Pause between sessions on, it says the next phase "is next. Press Start when you're ready." One chime plays. Clicking the notification opens the applet.

## Architecture

| File | Role |
| --- | --- |
| `src/pomodoro/model.ts` | Pure transitions: start, pause, reset, select, skip, complete, what follows a phase, saved-state restore, the clock format |
| `src/pomodoro/log.ts` | The Markdown log: each day's note path, its title, and entries to format, parse (skipping frontmatter and code) and append |
| `src/pomodoro/store.ts` | Per-vault timer state in local storage, a registry of on-screen applets for the floating timer, and `useNow`, which re-renders a countdown only when its displayed value changes |
| `src/pomodoro/use-pomodoro.ts` | Actions, and the app-level controller that finishes phases on time, announces them and logs sessions through the Tasks applet's edit queue |
| `src/pomodoro/history.ts` | Reads the last seven days' Pomodoro notes: a draft if one is open, else the file (cached by modification time, never opened as drafts) |
| `src/pomodoro/PomodoroPane.tsx`, `PomodoroWidget.tsx` | The applet (with the profile menu), the floating timer and the ribbon button |
| `src/pomodoro/ProfileSettings.tsx` | Settings → Pomodoro's timer profile editor |

Supporting changes:

- **Responsiveness.** The controller re-renders the app only when the timer's state changes: start, pause, and each phase's end. The ticking countdown lives in leaf components, the dial and the floating timer each second and the ribbon badge each minute, so typing latency is unchanged (input p95 19.2 ms on the 10,000-file workload, as before).
- **Wake-ups.** The main-process wake timer (`notification:wake-at`) now keeps one wake-up per caller, so the notification center and the Pomodoro timer each end on time while the window is hidden and its own timers are throttled.
- **Tasks.** The row menu gains **Start focus**.
- **Notes.** Note creation gains the `pomodoro` kind (the day's note in the configured folder, no template, properties dated that day, an existing note returned rather than replaced). Settings → Notes & templates gains **Pomodoro folder**, and moving that folder in Files updates the setting, as it does for the other configured folders.
- **Settings.** `PaneServices.settings` can open Settings at a category.
- **Registration.** The ribbon item `pomodoro` is shown by default, and the pane kind `pomodoro` opens among the documents, like Tasks.

## Not included

- A timer while Second Brain is closed, or in the macOS menu bar.
- Pomodoro estimates or counts stored per task, and a history longer than the week.
- Blocking distracting apps or sites (Session, Flow), and ambient sounds.
- Syncing with `macklin-life`'s Pomodoro records. Its CLI is an external data store; this applet keeps its record in the vault.

## Validation

- `tests/pomodoro.test.ts` covers:
  - transitions, including pause accounting, the continuous loop with its long break, pausing between sessions, late completion after sleep, skip and reset;
  - saved-state restore;
  - the clock format;
  - the log's format, parsing and appending;
  - the settings' defaults (the two profiles), the profile in use, and profile validation.
- `npm run test:pomodoro` is a hidden desktop test with a temporary vault. It checks that:
  - a session restored after restart ends on time, with one recorded notification and one chime;
  - the break starts by itself, and the session is written to a new `Pomodoro/<today> Pomodoro.md`, dated and linked to the daily note, which is not created or touched;
  - the floating timer and ribbon badge show, and the widget hides while the applet is visible;
  - Today and the week read the log;
  - start, pause, resume and reset work, and phases are locked while running;
  - Start focus from Tasks works;
  - the widget pauses, can be dragged, remembers its place, and opens the applet;
  - the linked task can be completed in its note, the task picker and Settings → Pomodoro work, and **Open today’s log** opens the note;
  - the profile menu switches to Deep work (50:00), and Settings → Pomodoro edits, adds, chooses and deletes profiles, saved to the settings note, with Pause between sessions off by default.

  Screenshots go to `.impeccable/review/pomodoro-*.png`.
- The updated `test:ribbon` (22 ribbon items) and `test:applet-launcher` (19 applets, the Pomodoro destination) pass, as do `test:notifications`, `test:tasks`, `test:settings`, `test:new-tab` and `test:input-latency`.

## Choosing a task: today first (October 4, 2026, 0.2.217)

The task picker sorted open tasks by their own 📅. Timed blocks left unchecked in old day plans (July 16) came first, and routines sorted under the date they started. The picker now follows Today (`src/pomodoro/candidates.ts`):

1. Today's open occurrences, at the day's own times: the block under way and those still to come, then anytime tasks for today, then today's earlier blocks still unchecked. A routine done or skipped today is listed at its next occurrence.
2. Overdue to-dos.
3. Later dated tasks.
4. Undated tasks.

A timed block from a past day is missed, not overdue, so it appears only when searched for, last. Each row shows the date and time it's due. `tests/pomodoro.test.ts` covers the order.
