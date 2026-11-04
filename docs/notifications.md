# Notifications and reminders (0.2.207)

**Requested September 27, 2026.** Macklin asked for three things:

- **A notification system in the app**, reached from a bell button in the ribbon. The Schedule applet is its first integration, so due tasks show there.
- **An `@reminder` mention in ordinary notes.** It uses the same Todoist-style text parsing, wired through the same functions. For example: `@reminder in 10 minutes I need to check the oven`.
- **Reminders in the notification system** once they come due, and inside the Schedule applet.

## Defaults chosen in this increment (open for review)

Macklin did not choose between these options. They are engineering defaults with their reasons.

1. **A reminder is written with an absolute time, never earlier than asked.** Typed text is converted when the reminder is committed. `@reminder in 10 minutes check the oven` becomes `@reminder 2026-09-27 20:58 check the oven`, and a recurring reminder ends with `🔁 every day`. Relative words stored in a note would mean something different every time it is read. A relative time ("in 1 minute", "in 2 hours") keeps its exact second (`@reminder 2026-09-27 21:16:40 …`); clock times ("at 9pm") are whole minutes. The text runs to the end of the line.
2. **Committing happens on Enter, Tab, or leaving the line**, when a date was recognized. Escape keeps what was typed as plain text.
3. **Only the date and repeat words are removed from the text.** They are parsed with the Tasks applet's quick-add language (`parseQuickAdd`, with its recurrence engine). Priorities, `@names` and `#tags` stay in the reminder's text, because a reminder has no project, label or priority.
4. **A day alone uses the all-day time.** The default is 9:00 (Settings → Notifications → All-day time). "Today" after that time means the next full hour.
5. **Notification state is operational app data, not Markdown.** What was read, dismissed ("Done") or snoozed is stored per vault on this device, like the pane layout. Notes are changed only by completing a task or by moving a reminder in Schedule.
6. **Tasks with a date notify when due.** A timed task notifies at its time; an all-day task at the all-day time. This can be turned off in Settings.
7. **Nothing due before the center first ran arrives**, apart from the five minutes just before it. Old overdue tasks do not flood the bell on first use.
8. **System notifications only for fresh items.** The operating system shows a notification for an item that comes due while the app is open, or that came due within the last 10 minutes. Older items only badge the bell.
9. **Recurring reminders are never rewritten when they fire.** Each occurrence is a separate notification. Completing one marks only that occurrence done.

## Using it

**Writing a reminder.** In any note, type `@`; the menu offers **Reminder**. Accept it, or keep typing `@reminder`, then write naturally:
- `in 10 minutes check the oven`
- `tomorrow 9am call the bank`
- `fri at 3 dentist`
- `every weekday at 8:30 stand-up`

A popup previews "Remind me Today at 8:58 PM · check the oven". Enter sets the reminder. Away from the caret, a committed reminder reads as a chip (bell, day and time; red once due). Reading view shows the same chip.

**The bell.** The bell in the ribbon shows a badge with the number of new items; opening it marks them read. Each item offers:
- **Complete** (a task, completed in its note) or **Done** (a reminder);
- **Snooze**: 10 minutes, 1 hour, or tomorrow at the all-day time;
- **Dismiss** (×).

Clicking an item's title opens its note at the task or reminder. **Upcoming** lists the next five items within a week, and clicking a system notification opens its item.

**Schedule.** Reminders appear as bell events at their time in Day, 3 days and Week views, and as chips in Month. Dragging one moves it; the time snaps to 15 minutes, as tasks do. Moving a reminder rewrites its date and time in the note. Moving an occurrence of a recurring reminder moves the whole series to start there. Clicking opens the note. Occurrences marked done in the bell are dimmed.

**Settings → Notifications** holds three settings: system notifications, notifications for due tasks, and the all-day time.

## Architecture

| File | Role |
| --- | --- |
| `src/reminders/format.ts` | The syntax, shared by the main process, the analysis worker and the renderer. Code, inline code and frontmatter are skipped |
| `src/reminders/parse.ts` | `parseQuickAdd` from the Tasks applet. Loaded lazily, so the date library (chrono-node) stays in its own 48 KB chunk |
| `src/reminders/index.ts` | `useReminders` combines indexed metadata with background analysis of unsaved drafts; its list keeps its identity while nothing changes. `moveReminder` edits one reminder in place |
| `src/reminders/render.ts` | Chips for live preview and a rehype plugin for reading view |
| `src/editor/reminder-mentions.ts` | The `@` menu and the reminder composer, following the slash-command popup |
| `src/notifications/model.ts` | Pure functions. Sources become timed items (`taskItems`, `reminderItems`); `project` decides what has arrived, what is upcoming, and when to wake next, from read/dismissed/snoozed state |
| `src/notifications/state.ts` | Per-vault state in local storage, pruned after 45 days |
| `src/notifications/use-notifications.ts` | The app-level center. It wakes at the next due time, each minute and on window focus, announces fresh items once, and completes, snoozes, dismisses and opens items |
| `src/notifications/NotificationBell.tsx` | The ribbon button and its panel |

Supporting changes:

- **Indexing.** Reminders are part of note metadata (`NoteInfo.reminders`): extracted per content hash, cached in the knowledge database, and delivered with the vault list and save responses. Unsaved drafts are covered by the draft-analysis worker. The knowledge cache version went from 2 to 3, so existing caches reindex once.
- **Tasks at app level.** The app keeps the Tasks index loaded, so due tasks notify even when neither applet is open. The store now exports `findTask` and `editNote`. Reminder edits share the Tasks applet's edit queue, which goes through the shared drafts and autosave.
- **System notifications.** They go through IPC `notification:show`, and clicks come back as `notification:click`. Hidden test launches record notifications in the main process instead of showing them.
- **Ribbon.** The `notifications` ribbon item (the bell) is shown by default.

## Not included

- Notifications while Second Brain is closed; there is no background agent.
- Reminders relative to a task ("30 minutes before").
- Email or mobile delivery.
- Notification sources other than tasks and reminders.
- `@` mentions other than Reminder.
- Reminders inside drawings.

## Validation

- `tests/reminders.test.ts`:
  - the syntax, including code, frontmatter, block IDs and mid-word text;
  - parsing: relative times, day-only reminders, recurrence, and kept tokens;
  - moving a reminder, and occurrence expansion;
  - the center: baseline, read, dismissed, snoozed, the next wake time, and pruning.
- `npm run test:notifications`: a hidden desktop test with a temporary vault. It covers:
  - the badge and panel, completing a task from the bell, and snoozing;
  - the `@` menu, the composer, and the absolute time on disk;
  - live-preview chips, including in a list line;
  - reading-view chips;
  - a reminder coming due, with a recorded system notification;
  - Schedule display and dragging.

  It waits up to about a minute for the reminder to come due. Screenshots go to `.impeccable/review/notifications-panel.png`, `reminder-*.png`.

## Short reminders correction (0.2.207, September 27, 2026)

Macklin set a reminder "in 10 seconds" and nothing arrived. Two causes combined:

- **Rounding down.** Times were stored to the minute by dropping seconds, so the reminder was written as `21:15`, before the moment it was typed (21:15:40).
- **The start baseline.** The notification center had first run at 21:15:24, and it ignores anything due before it first ran, so the rounded time was ignored for good.

The fix:

- Relative times are stored exact to the second, since `quick-add` now reports their seconds. Macklin also noticed that "in 1 minute" fired early, because it too had been floored. Clock times such as "at 9pm" stay whole minutes, and nothing is stored earlier than asked.
- Items due up to five minutes before the baseline still arrive, which also brings back the affected reminder.
- `tests/reminders.test.ts` covers rounding, seconds, the day rollover and the slack. `npm run test:notifications` now sets a reminder "in 10 seconds" and requires it to announce itself within 20 seconds, not before it is due.

## System notifications on macOS (0.2.207, September 27, 2026)

Macklin reported that macOS never asked for permission and never showed a notification. Posting one from the packaged app failed with `UNErrorDomain error 1`: macOS refuses notifications from an app that is not properly code-signed, and does so silently. The package had only the linker's ad-hoc signature, which carries the identifier `Electron` and binds no Info.plist or resources, because `mac.identity` was `null`.

Electron's documentation says macOS notification APIs require a code-signed app. No signing certificate is installed on this Mac, so the build now signs ad hoc (`mac.identity: "-"`), as Xcode's "Sign to Run Locally" does. The whole bundle is sealed under `com.macklin.secondbrain`. Hardened runtime is off, because without a certificate library validation would stop Electron's frameworks loading, and nothing is notarized.

A probe against the same packaged build posted a notification: before the change it failed with error 1; after it, the notification was shown. Development runs (`npm run dev`) use the unsigned Electron binary and still cannot show system notifications.

Failures are no longer silent:

- The main process waits for Electron's `show` or `failed` event and returns the reason.
- The bell panel shows the last refusal, with **Open System Settings**.
- Settings → Notifications has **Send test notification**. The first one triggers macOS's permission request.

Items that were more than ten minutes overdue when first seen still only badge the bell (default 8 above).

The ad-hoc signature changes with every build. macOS may therefore ask again for access to protected folders such as Documents after a rebuild. A Developer ID certificate would make the identity stable; it is not set up.

**Delivered quietly (same day).** After the signing fix, Macklin still saw no permission prompt and no banners. `Notification.getHistory()`, run from a probe instance with the same bundle identifier, showed that all ten test notifications and a due reminder had been delivered to Notification Center, so posting worked. Electron 44 uses `UNUserNotificationCenter`, including `willPresentNotification`, so a notification posted while the app is in front can still be presented. That left macOS's delivery setting: quiet (provisional) delivery, which asks nothing; an alert style of None; or a Focus.

Electron offers no API to request full permission or to read the setting, so the app cannot change it. **Open System Settings** now goes straight to Second Brain's notification page (`?id=com.macklin.secondbrain`). After a test notification, Settings explains what to change there: allow notifications, choose Banners or Alerts, and check for an active Focus.

**Resolution.** Second Brain appeared in System Settings → Notifications once opened through **Open System Settings**. Its notifications had been registered as turned off, so macOS accepted them without showing them and never asked. Turning them on there is the one-time step on each Mac. **Send test notification** confirms it.

## Notification sound and on-time wake-ups (0.2.207, September 27, 2026)

**Requested.** Macklin asked for a settings toggle that plays a soft, not annoying, notification sound from the app itself.

**Sound.** Settings → Notifications → **Notification sound** is on by default, with a **Play** preview.
- The chime is synthesized with Web Audio in `src/notifications/sound.ts`, so there is no sound file to license: sine tones rising a fifth (G5 to D6), with a slight octave and twelfth, a 15 ms attack and a long fade, low-passed at 2.6 kHz, at 9% volume.
- It plays once for everything that comes due together, for the same fresh items that get a system notification. Items already overdue at startup do not chime.
- System notifications are posted silent, so the app's chime replaces macOS's alert sound rather than doubling it. **Send test notification** also chimes when the sound is on.
- Hidden test windows are muted. The test checks the chime through a count on `document.documentElement.dataset.notificationChimes`.

**On-time wake-ups.** While the window is hidden or minimized, Chromium's background throttling can hold renderer timers to about once a minute. Throttling is on in the real app and only disabled for test windows, so the tests did not show this. The center therefore asks the main process to wake it at the next due time (`notification:wake-at`, then `notification:wake`), which keeps reminders to the second whatever the window's state. The renderer timer and the focus refresh remain as fallbacks.

**Volume (requested the same day).** Settings → Notifications → **Notification volume** is a 0–100% slider in steps of 5. It is saved per vault as `notificationVolume` and disabled while the sound is off. Letting go plays the chime at the new level, and Play and Send test notification use it too.

The level maps to gain as `0.25 × (level / 100)²`, because loudness is heard roughly logarithmically; a straight line would make most of the slider sound alike. The default of 60% is the original soft level (gain 0.09), and 100% is still a gentle 0.25.

Validation: `tests/reminders.test.ts` covers the mapping and the setting's range. `npm run test:notifications` checks the slider's default, its preview on release, and that it is saved and disabled.


## Opening a notification centers its line (0.2.210, September 28, 2026)

**Reported.** Macklin opened a reminder from the bell. It took him to the right note, but the reminder's line sat against the top edge of the pane, under the toolbar, with the text above it cut off.

**Cause.** Every jump to a position in a note scrolled the target to the top of the pane. That rule was made for Outline, where a heading belongs at the top with its section below it. The bell used the same jump.

**Fix.** A jump can now ask to center its target. Opening a notification (from the bell, the Upcoming list or a system banner) centers the line in both routes: in a note that wasn't open, and in a note already open in another tab. While editing, it then holds the line in place for up to two seconds as images and embeds above it finish measuring. Outline and the other callers still put their target at the top.

**Validation.** `npm run test:notifications` now also runs `archive/electron/scripts/test-notification-open.mjs`. It checks both routes against a long note, requiring the line's middle to be within 10% of the pane height of the pane's middle. The capture is `.impeccable/review/notification-open.png`.

## Routines at the day's times (0.2.215, October 4, 2026)

After a day was re-planned, the bell's Upcoming list showed routines at their usual times: Japanese block at 1:45 PM though today's had moved to 4:30 PM, and Dinner at 7:00 though it had moved to 7:25. Notifications took each task's ⏰ time and ignored "only this day" changes in the ledger.

- **Each task notifies at its current occurrence.** `dueOccurrence` (`src/notifications/model.ts`) uses the occurrence lists use. A routine moved or retimed for a day notifies at its new date and time. Completing from the bell still records the rule's day, which is what the ledger is keyed by. A retime changes the notification id, so the new time arrives as a new notification.
- **A skipped or done occurrence isn't due.** A routine whose 📅 is today, with today's occurrence already skipped or done in the ledger (by the chat, a re-plan or the phone), is due at its next open occurrence. `openDate` (`src/tasks/occurrences.ts`) used to return a 📅 of today or later unchanged. Lists that show a routine's next occurrence follow the same rule.
- **Validation:** `tests/reminders.test.ts` covers a retimed routine and a skipped one. `test:notifications`, `test:notification-open`, `test:tasks`, `test:task-routines`, `test:schedule-groups`, `test:task-chat` and `test:pomodoro` pass.
