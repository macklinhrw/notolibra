//! Pure note logic for the native editor, ported from the Electron app's
//! TypeScript. Nothing here depends on gpui; the interface layer calls these
//! functions and draws the results.
//!
//! | Module | Source |
//! | --- | --- |
//! | [`folding`] | `src/notes/folding.ts`, the state in `src/editor/folding.tsx`, `src/editor/fold-guide.ts` |
//! | [`focus`] | `src/notes/focus.ts`, the pure parts of `src/editor/focus.ts` |
//! | [`table`] | `src/editor/table-model.ts`, `src/editor/table-cell-position.ts`, `tableModels` and `TableEditor` navigation |
//! | [`blocks`] | `blocksIn`, `blockAt`, `identifyBlock`, `blockTarget`, `blockMarkup` (`src/blocks/model.ts`), `BlockRuntime.copy`'s choice |
//! | [`callouts`] | `src/notes/callouts.ts`, `calloutModels` in `src/editor/callout-preview.tsx` |
//! | [`embeds`] | `src/shared/media.ts`, `src/media/embed-target.ts`, `src/media/preview.ts`'s loader, `readAttachment`, drawing preview names (`src/drawings/previews.ts`), `blockContent` |
//! | [`completion`] | `src/notes/completion-ranking.ts`, `src/editor/wiki-matches.ts` |
//! | [`tags`] | `tagQuery`, `tagContext`, `matchTags`, `inlineTags` (`src/notes/tags.ts`), `pageName` (`src/notes/page-names.ts`) |
//! | [`slash`] | `blockCommands`' triggers (`src/editor/block-commands.ts`), `editorCommands` (`src/blocks/commands.ts`) |
//! | [`frontmatter`] | `src/notes/frontmatter.ts`, over a port of the `yaml` package's parser (`yaml.rs`) |
//! | [`rename`] | `electron/rename-links.ts`, `renameNote`'s title rule (`electron/vault-rename.ts`) |
//! | [`changes`] | CodeMirror's `ChangeSet.mapPos`, for mapping anchors through edits |
//! | [`reminders`] | `src/reminders/{format,parse,render}.ts`, the pure parts of `src/editor/reminder-mentions.ts` |
//! | [`quick_add`] | `src/tasks/quick-add.ts`, over [`natural_dates`] (chrono-node's casual English) |
//! | [`recurrence`] | `src/tasks/recurrence.ts` |
//! | [`calendar`] | `src/calendar/dates.ts`, `dayLabel`/`timeLabel` in `src/tasks/format.ts` |
//! | [`references`] | `src/notes/references.ts`, `src/notes/mention-preview.ts`, `headingText`, `knowledgeText` |
//! | [`mentions`] | `src/notes/mentions.ts` (`MentionIndex`), `src/notes/mention-sort.ts`, `sortOptions`, the preview's rendering (`LinkedMentions.tsx`) |
//! | [`palette`] | the themes of `src/styles.css` `:root` and `src/settings/themes.css`, `color-mix`, contrast |
//! | [`settings`] | `electron/settings-document.ts`, the appearance and note-creation keys of `electron/settings-schema.ts` and `src/shared/settings.ts` |
//! | [`ribbon`] | `src/shared/ribbon.ts` (`ribbonIds`, `completeRibbon`, `moveRibbonItem`), `ribbonItems`' labels, `matchingRibbonItems` |
//! | [`creation`] | `src/creation/`: Moment formats, periodic notes, new-note properties, the Templater adapter, template insertion |
//! | [`unlinked`] | `src/notes/unlinked-mentions.ts`, `SearchIndex.unlinked` (`src/search/index.ts`), `highlightPattern` |
//! | [`search`] | `src/search/matching.ts`, `SearchIndex.update`/`search` and `sortHits` (`src/search/index.ts`) |
//! | [`outline`] | `src/notes/outline.ts`, the current section and rows of `OutlinePane.tsx` |
//! | [`anchors`] | `src/notes/anchors.ts` (`anchorPosition`: a link fragment's heading or block) |
//! | [`activity`] | `src/activity/index.ts` (`ActivityIndex`), `extractTags` |
//! | [`calendar_month`] | `calendarDays`, `noteDay`, `dailyNoteIndex` (`src/calendar/dates.ts`), `CalendarPane.tsx`'s labels |
//! | [`graph`] | `src/graph/model.ts`, `projection.ts`, the camera of `canvas.ts` |
//! | [`graph_layout`] | the flat layout of `src/graph/graph.worker.ts` (d3-force's algorithms) |
//!
//! Positions are UTF-8 byte offsets into the note text, matching
//! [`markdown::Tree`]. The TypeScript uses UTF-16 indices; every function
//! here converts the algorithm, not the numbers, so callers never see UTF-16.
//! Quirks of the originals are kept and noted where they occur.

pub mod activity;
pub mod anchors;
pub mod blocks;
pub mod calendar;
pub mod calendar_month;
pub mod callouts;
pub mod changes;
pub mod completion;
pub mod creation;
pub mod embeds;
pub mod focus;
pub mod folding;
pub mod frontmatter;
pub mod graph;
pub mod graph_layout;
pub mod js_date;
pub mod mentions;
pub mod natural_dates;
pub mod outline;
pub mod palette;
pub mod quick_add;
pub mod recurrence;
pub mod references;
pub mod region;
pub mod reminders;
pub mod rename;
pub mod ribbon;
pub mod search;
pub mod settings;
pub mod slash;
pub mod suggest;
pub mod table;
pub mod tags;
pub mod time;
pub mod unlinked;

pub mod collate;
mod entities;
mod text;
mod yaml;

pub use changes::{Change, DocChange, map_anchors, map_pos};

/// Orders two file names as the explorer does:
/// `new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })`.
pub fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    collate::NAMES.compare(a, b)
}

/// `a.localeCompare(b)`, as the Electron app's lists sort titles and paths.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    collate::LOCALE.compare(a, b)
}

/// A source range `from..to`, used as a fold or focus scope
/// (`{ from: number; to: number }` in the TypeScript).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scope {
    pub from: usize,
    pub to: usize,
}

impl Scope {
    pub fn new(from: usize, to: usize) -> Scope {
        Scope { from, to }
    }
}
