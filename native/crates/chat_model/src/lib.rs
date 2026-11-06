//! The native Chat applet's model (docs/native-chat.md, D5 and D6).
//!
//! - [`types`]: the chat record, field for field the thread Electron stores
//!   (`src/shared/chat.ts`, `electron/chat-schema.ts`), so imported chats are
//!   lossless.
//! - [`context`], [`note`], [`lifecycle`], [`instructions`]: ports of the pure
//!   Electron rules (`src/shared/chat-*.ts`), tested with their expected
//!   strings.
//! - [`events`]: what provider drivers report, provider-neutral.
//! - [`models`]: Claude's model catalog and every model's traits (effort,
//!   thinking, context window, fast mode).
//! - [`skills`]: `$name` skills, Claude's slash-command dispatch and the
//!   composer's `/` and `$` triggers.
//! - [`journal`]: the store's change records, applied here so the store and
//!   the engine agree on their meaning.
//! - [`timeline`]: the timeline's entries and turn folds (`timeline-rows.ts`).
//! - [`engine`]: `ChatEngine`, the synchronous state machine that decides
//!   (commands and events in; view changes and effects out).
//!
//! Nothing here touches files, processes, clocks or gpui.

pub mod attachments;
pub mod context;
pub mod delegation;
pub mod engine;
pub mod events;
pub mod goals;
pub mod instructions;
pub mod journal;
pub mod lifecycle;
pub mod limits;
pub mod links;
pub mod models;
pub mod note;
pub mod origin;
pub mod plan;
pub mod proposals;
pub mod questions;
pub mod schedules;
pub mod skills;
pub mod streaming;
pub mod text_generation;
pub mod timeline;
pub mod types;
pub mod usage;
pub mod visuals;

pub use engine::*;
pub use events::*;
pub use journal::JournalEntry;
pub use types::*;
