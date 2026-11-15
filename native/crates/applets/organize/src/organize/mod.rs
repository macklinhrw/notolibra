//! The Organize applets: Tasks (and its Schedule), Pomodoro and Timer, as
//! the Electron app has them (docs/tasks.md, docs/tasks-unified-design.md,
//! docs/pomodoro.md, docs/timer.md), with their notifications. The model is
//! the `organize` crate; this module draws it and carries out its side
//! effects (native/README.md, Organize applets).
//!
//! | Module | Electron source |
//! | --- | --- |
//! | [`service`] | the stores and app-level hooks: `useTaskIndex`, `taskDataStore`, `usePomodoro`, `useTimerAlerts`, `useNotifications`, `useTaskIds`, `useTaskLog`, `useTaskSync` |
//! | [`notes`] | `change`/`editNote`'s shared drafts (`src/tasks/store.ts`), `createConfigured`'s `tasks`, `tasks-log` and `pomodoro` kinds |
//! | [`scan`] | the vault snapshot's task notes and reminders |
//! | [`sink`], [`chime`] | `electron/main.ts`'s `notification:show`, `src/notifications/sound.ts` |
//! | [`ui`] | `controls.tsx`, `TaskText.tsx`, `tasks.css`'s shared pieces |
//! | [`tasks`] | `src/tasks/TasksPane.tsx`, `TaskRow.tsx`, `tasks.css` |
//! | [`calendar`] | `src/tasks/CalendarView.tsx` |
//! | [`quick_add`], [`date_picker`], [`details`] | `QuickAdd.tsx`, `controls.tsx`'s `DatePicker`, `TaskEditor.tsx` (now the details panel) |
//! | [`pieces`] | (native only) the pieces every Schedule screen is built from |
//! | [`pomodoro`], [`widget`] | `src/pomodoro/PomodoroPane.tsx`, `PomodoroWidget.tsx`, `pomodoro.css` |
//! | [`timer`] | `src/timer/TimerPane.tsx`, `timer.css` |
//! | [`proposals`] | (native only) the chat's schedule changes as a proposal to review, apply or discard |
//! | [`settings`] | Settings → Notifications, Tasks and Pomodoro (`SettingsDialog.tsx`, `ProfileSettings.tsx`, `SyncSettings.tsx`) |

pub mod agent;
pub mod calendar;
pub mod chime;
pub use app_core::clock;
pub mod date_picker;
pub mod details;
pub use crate::task_notes as notes;
pub mod pane;
pub mod pieces;
pub mod pomodoro;
pub mod proposals;
pub mod quick_add;
pub mod scan;
pub mod service;
pub mod settings;
pub mod sink;
pub mod tasks;
pub mod timer;
pub mod ui;
pub mod widget;

pub use service::{Organize, OrganizeEvent};

use gpui_kit::*;

/// The pane kinds hosted here, their tab icons and titles (`paneDefinition`, `toolTitles`).
pub const KINDS: &[(&str, &str, &str)] = &[
    ("tasks", "list-todo", "Tasks"),
    ("schedule", "calendar-clock", "Schedule"),
    ("pomodoro", "timer", "Pomodoro"),
    ("timer", "hourglass", "Timer"),
];

pub fn is_kind(kind: &str) -> bool {
    KINDS.iter().any(|(k, _, _)| *k == kind)
}

pub fn icon(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(k, _, _)| *k == kind).map(|(_, icon, _)| *icon)
}

pub fn title(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(k, _, _)| *k == kind).map(|(_, _, title)| *title)
}

/// Starts the applets' state for the open vault (its scheduler runs whether
/// or not a pane shows it), and again when another vault opens.
pub fn init(cx: &mut App) {
    widget::register(cx);
    Organize::get(cx);
    cx.observe_global::<crate::appearance::Appearance>(|cx| {
        let vault = crate::appearance::vault(cx).map(std::path::Path::to_owned);
        if Organize::current(cx).is_none_or(|o| Some(o.read(cx).vault.clone()) != vault) {
            Organize::get(cx);
        }
    })
    .detach();
}

/// Settings → Notifications, Tasks and Pomodoro, in the Electron dialog's
/// order and wording (`SettingsDialog.tsx`).
pub fn settings_rows(rows: &mut Vec<crate::settings_rows::Row>, settings: &note_model::settings::Settings) {
    use crate::settings_rows::{Category, Control, Row};
    let toggle = |id: &'static str, category, title: &'static str, description: &'static str| {
        let value = settings.boolean(id).unwrap_or_default();
        Row { id, category, title, description: description.into(), control: Control::Toggle { key: id, value } }
    };
    let custom = |id: &'static str, category, title: &'static str, description: &'static str, block: bool| Row {
        id,
        category,
        title,
        description: description.into(),
        control: Control::Organize(id, block),
    };
    let range = |key: &'static str, value: f32, min: f32, max: f32, step: f32, unit: &'static str, disabled: bool| Control::Range {
        key,
        value,
        min,
        max,
        step,
        unit,
        disabled,
    };
    use Category::{Notifications, Pomodoro, Tasks};
    rows.push(toggle("systemNotifications", Notifications, "System notifications", "Show a notification from your computer when a task or reminder comes due while Second Brain is open. The bell in the ribbon lists them either way."));
    rows.push(custom("notificationSound", Notifications, "Notification sound", "Play a soft chime from Second Brain when a task or reminder comes due, once however many arrive together. System notifications themselves stay silent.", false));
    rows.push(Row {
        id: "notificationVolume",
        category: Notifications,
        title: "Notification volume",
        description: "How loud the chime is. Letting go of the slider plays it at the new volume.".into(),
        control: range("notificationVolume", settings.notification_volume, 0., 100., 5., "%", !settings.notification_sound),
    });
    rows.push(custom("notificationTest", Notifications, "Test system notifications", "Send a notification now. The first one asks macOS for permission; if nothing appears, allow Second Brain in System Settings → Notifications.", false));
    rows.push(toggle("taskNotifications", Notifications, "Notify for due tasks", "Tasks with a date notify when due, at their time or, without one, at the all-day time. Reminders written with @reminder always notify."));
    rows.push(toggle("tasksLog", Tasks, "Keep a completion log", "List what you complete each day, with the time and project, in one note per day in the Log folder of the tasks folder. Unchecking a task takes it off the list, and completions from Macklin Life appear once they sync."));
    rows.push(toggle("tasksSync", Tasks, "Sync with Macklin Life", "Keep tasks, routines, completions and skipped days in step with the Macklin Life app through its server. Your task notes stay the source of truth here; off, the Tasks applet works on its own."));
    rows.push(custom("tasksSyncServer", Tasks, "Sync server", "The Macklin Life server’s address and its sync token. The token is kept in Second Brain’s app data, readable only by your user account, and never in the vault.", false));
    rows.push(custom("pomodoroProfiles", Pomodoro, "Timer profiles", "Each profile sets how long focus sessions, breaks and long breaks last. Choose the one in use here or in the Pomodoro applet; a running session keeps its length, and the change applies from the next phase.", true));
    rows.push(Row {
        id: "pomodoroLongBreakEvery",
        category: Pomodoro,
        title: "Long break after",
        description: "How many focus sessions come before a long break. After the long break the cycle starts again.".into(),
        control: range("pomodoroLongBreakEvery", settings.pomodoro_long_break_every, 2., 8., 1., " sessions", false),
    });
    rows.push(toggle("pomodoroPauseBetween", Pomodoro, "Pause between sessions", "When a focus session or break ends, wait for you to press Start before the next one. Off, the timer runs from one to the next by itself."));
    rows.push(toggle("pomodoroLog", Pomodoro, "Keep a focus log", "Write each finished focus session, with its time and task, to one note per day in the Pomodoro folder (Notes & templates), linked to that day’s daily note. The Pomodoro applet’s Today and week come from this log."));
    rows.push(toggle("pomodoroWidget", Pomodoro, "Floating timer", "While a session runs, show a small timer over your notes that you can drag anywhere. It hides while the Pomodoro applet is on screen. The chime and system notifications follow Notifications."));
    rows.push(custom(
        "allDayReminderTime",
        Notifications,
        "All-day time",
        "When tasks without a time, and reminders given only a day (“@reminder tomorrow call the bank”), come due.",
        false,
    ));
}

/// An Organize pane's view, as the workspace holds it.
#[derive(Clone)]
pub enum OrganizeView {
    /// Tasks, or the Schedule (the Tasks applet opened on its calendar).
    Tasks(Entity<tasks::TasksPane>),
    Pomodoro(Entity<pomodoro::PomodoroPane>),
    Timer(Entity<timer::TimerPane>),
}

impl OrganizeView {
    pub fn view(&self) -> AnyView {
        match self {
            OrganizeView::Tasks(view) => view.clone().into(),
            OrganizeView::Pomodoro(view) => view.clone().into(),
            OrganizeView::Timer(view) => view.clone().into(),
        }
    }

    pub fn entity_id(&self) -> EntityId {
        match self {
            OrganizeView::Tasks(view) => view.entity_id(),
            OrganizeView::Pomodoro(view) => view.entity_id(),
            OrganizeView::Timer(view) => view.entity_id(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            OrganizeView::Tasks(view) => {
                let handle = view.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
            }
            OrganizeView::Pomodoro(view) => {
                let handle = view.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
            }
            OrganizeView::Timer(view) => view.update(cx, |view, cx| view.focus(window, cx)),
        }
    }

    /// New state from `openTool` for an open pane.
    pub fn set_state(&self, state: &serde_json::Map<String, serde_json::Value>, cx: &mut App) {
        match self {
            OrganizeView::Tasks(view) => view.update(cx, |view, cx| view.set_state(state, cx)),
            OrganizeView::Timer(view) => view.update(cx, |view, cx| view.set_state(state, cx)),
            OrganizeView::Pomodoro(_) => {}
        }
    }
}
