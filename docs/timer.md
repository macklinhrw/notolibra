# Timer applet

Requested October 2, 2026: "another applet that is a timer, like i enter 5 min and it counts down from there, then alerts/pings when finished".

## Using it

- Open **Timer** from the applet launcher (New tab, ⌘T, under Organize) or add it to the ribbon (hidden by default). It opens among the documents, like the Pomodoro.
- **Type a length** and press Enter or Start:
  - A number on its own is minutes: `5`.
  - Units work alone or combined: `5m`, `90s`, `1h 20m`, `2m30s`, `2.5 minutes`.
  - A clock time is minutes and seconds (`1:30`), or hours, minutes and seconds (`1:02:03`).
  - Words beside the length name the timer: `25 laundry`, `tea 5m`.
  - The hint under the field reads back what will start; a length it can't read gets an explanation. Timers run from one second to 24 hours.
- **Presets:** 1, 3, 5, 10, 15 and 30 minutes, and 1 hour.
- **Several timers** can run at once, newest first. Each card shows the time left in a ring that empties as it runs, its name, and when it ends. Its buttons pause and resume, add a minute, restart from its full length, and remove it. A timer without a name keeps the length it was set to as its name ("5 min timer"), even after a minute is added.
- **When a timer ends:**
  - A system notification says "tea — time's up". Clicking it opens the applet and silences the alert.
  - The chime plays every 4 seconds until you press Dismiss, or for a minute.
  - The card shows "Time's up", and goes back to "Finished" once silenced.
  - The notification and chime follow the Notifications settings (system notifications, sound and volume).
  - "Clear finished" removes finished timers.
- **Alerts work with the applet closed or the window hidden.** Timers count down to a wall-clock time and are kept per vault in local storage, so they also survive a restart. A timer that ended more than 10 minutes ago, for example while the computer slept, is marked finished without an alert.

## Stopwatch (October 3, 2026)

Macklin asked to "add a stopwatch to the previous timer applet". A Timer / Stopwatch switch at the top of the applet chooses the mode; each pane remembers its choice.

- **Controls:** Start, then Pause and Resume. Lap records a lap while running; Reset clears it while paused. With the stopwatch focused, Space starts and pauses, and L records a lap.
- **Display:** the time shows hundredths (`0:05.27`, `1:02:03.45`).
- **Laps** are listed newest first, each with its own time and the running total. The lap under way ticks at the top. Once there are three laps, the fastest is marked in green and the slowest in red.
- **It keeps counting** with the applet closed, the window hidden or across a restart. It is kept per vault in local storage (`stopwatch:v1:<vault>`) and counts from wall-clock starts.
- **Status from the other mode:** a dot on the mode switch shows a running stopwatch while you're on Timer, or a timer going off while you're on Stopwatch.
- `src/timer/stopwatch.ts` holds the model. The time readouts re-render each animation frame while running, and the rest of the applet doesn't.

## How it works

- `src/timer/model.ts` parses lengths and holds timer state.
- `src/timer/store.ts` keeps each vault's timers in local storage (`timers:v1:<vault>`). Its app-wide hook (`useTimerAlerts`, called from `App.tsx`) uses the same on-time machinery as the Pomodoro: a timeout, a one-second check, and a main-process wake-up (`wakeAt`, key `timer`) for hidden windows. It sends the notification and repeats the chime.
- `src/timer/TimerPane.tsx` is the applet.

## Validation

- `npx vitest run tests/timer.test.ts` — lengths and names, refusals, clock text, pause/resume, a minute more, going off and ringing for a minute.
- `npx vitest run tests/timer.test.ts` also covers the stopwatch: counting, pause, laps with the fastest and slowest, clock text and restoring saved state.
- `npm run test:timer` — the hidden desktop app:
  - a typed length with its hint and an error for a bad one;
  - a preset, pause, a minute more and resume;
  - the notification and the repeating chime, which stops on Dismiss;
  - an alert with the applet closed;
  - clearing finished timers;
  - the stopwatch: laps, a pause that holds, Space, counting on with the applet closed, and reset.
