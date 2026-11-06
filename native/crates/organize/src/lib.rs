//! The Organize applets' model, ported from the Electron app's TypeScript:
//! Tasks (and its Schedule), Pomodoro, Timer and the notifications they
//! raise. Nothing here depends on gpui; the app (`crates/app/src/organize`)
//! draws these and carries out their side effects.
//!
//! | Module | Source |
//! | --- | --- |
//! | [`task`] | `src/tasks/model.ts`, `withLabel`, `byTime`/`byDate` (`format.ts`) |
//! | [`document`] | `src/tasks/document.ts`, `src/tasks/ids.ts` |
//! | [`rows`] | `src/tasks/sync/rows.ts` (docs/tasks-sync-contract.md) |
//! | [`ledger`] | `src/tasks/ledger.ts`: the completion ledger, exceptions, the sync journal |
//! | [`occurrences`] | `src/tasks/occurrences.ts` |
//! | [`index`] | `useTaskIndex`, `findTask`, project names (`src/tasks/store.ts`) |
//! | [`blocks`] | Today's blocks: tasks placed in a routine's day (🧱), Fill from project, time by label (native only, November 5, 2026) |
//! | [`screens`] | What the Schedule's screens summarise: day plans, folded routines, streaks, block suggestions, a project's week (native only, November 5, 2026) |
//! | [`proposal`] | The chat's schedule changes as a reviewable proposal (native only, November 5, 2026) |
//! | [`actions`] | `taskActions` and `undoTaskChange` (`src/tasks/store.ts`), over a [`actions::Notes`] store |
//! | [`history`] | `src/tasks/history.ts` |
//! | [`layout`] | `src/tasks/layout.ts` |
//! | [`replan`] | `src/tasks/replan.ts` |
//! | [`log`] | `src/tasks/log.ts`, `writeLog` (`background.ts`) |
//! | [`engine`] | `src/tasks/sync/engine.ts` |
//! | [`sync`] | `src/tasks/sync/client.ts`'s run, `electron/task-data.ts`'s requests and token store |
//! | [`format`] | `src/tasks/format.ts`'s labels |
//! | [`text`] | `src/tasks/TaskText.tsx`'s inline Markdown |
//! | [`pomodoro`] | `src/pomodoro/{model,log,candidates}.ts`, the profiles of `src/shared/settings.ts` |
//! | [`timer`] | `src/timer/{model,stopwatch}.ts` |
//! | [`notify`] | `src/notifications/model.ts`, `state.ts`'s pruning, the sound's gain curve |
//! | [`time`] | `Date` conversions the TypeScript makes inline |
//!
//! Offsets are UTF-8 byte offsets (the TypeScript's are UTF-16), as in
//! `note_model`.

pub mod actions;
pub mod blocks;
pub mod document;
pub mod engine;
pub mod format;
pub mod history;
pub mod index;
pub mod layout;
pub mod ledger;
pub mod log;
pub mod notify;
pub mod occurrences;
pub mod pomodoro;
pub mod proposal;
pub mod replan;
pub mod rows;
pub mod screens;
pub mod sync;
pub mod task;
pub mod text;
pub use note_model::time;
pub mod timer;

/// `rulesTemplate` (`src/tasks/rules-template.ts`): the Planning rules note a
/// vault starts with.
pub const RULES_TEMPLATE: &str = include_str!("rules-template.md");

/// The error every edit gives when its task's line changed underneath it
/// (`TaskChanged`).
pub const TASK_CHANGED: &str = "This task changed in its note. Try again.";
