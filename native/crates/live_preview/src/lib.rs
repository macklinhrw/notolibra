//! `src/editor/live-preview.ts`'s rules as data. See `docs/native-editor.md`.
//!
//! The Electron editor expresses live preview as CodeMirror decorations: line
//! classes and styles, marks over ranges, and atomic replacements (with or
//! without a widget). This crate computes the same three things from the
//! source text, its syntax tree, the selection and focus, so the gpui element
//! can lay them out. Nothing here rewrites the source.
//!
//! This file is the API contract; `rules` ports `previewDecorations`.

use std::collections::BTreeMap;

mod math;
mod rules;

pub use math::{MathRegion, math_regions, math_regions_in};
pub use rules::{block_children, block_lines, doc_context, preview_decorations, preview_decorations_lines};

/// The text's lines: each one's start and end (before its `\n`).
pub fn line_ranges(text: &str) -> Vec<std::ops::Range<u32>> {
    let mut lines = Vec::with_capacity(text.len() / 40 + 1);
    let mut start = 0u32;
    for newline in memchr_newlines(text.as_bytes()) {
        lines.push(start..newline as u32);
        start = newline as u32 + 1;
    }
    lines.push(start..text.len() as u32);
    lines
}

fn memchr_newlines(bytes: &[u8]) -> impl Iterator<Item = usize> + '_ {
    bytes.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i)
}

/// What a block's decorations depend on outside it ([`doc_context`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocContext {
    /// The frontmatter's length (0 without one).
    pub frontmatter: u32,
    /// Link reference definitions by normalized label.
    pub references: std::collections::HashMap<String, String>,
    /// Whether each line is literal for reminders (`reminders::literal_lines`),
    /// when the text has any reminder.
    pub reminder_lines: Option<Vec<bool>>,
}

/// A selection range, by UTF-8 byte offsets (`from <= to`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRange {
    pub from: u32,
    pub to: u32,
}

impl SelectionRange {
    pub fn caret(pos: u32) -> Self {
        SelectionRange { from: pos, to: pos }
    }

    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }
}

/// What `preview_decorations` needs beyond the text and tree.
#[derive(Clone, Debug, Default)]
pub struct PreviewInput<'a> {
    /// The selection, used only when `focused` (an unfocused editor reveals
    /// nothing).
    pub selection: &'a [SelectionRange],
    pub focused: bool,
    /// List depth hidden by bullet focus (`baseDepth` in live-preview.ts).
    pub base_depth: u32,
    /// The focused target's anchor: guides of items before it are skipped
    /// (`focus?.target && marker.from < focus.target.anchor`).
    pub focus_anchor: Option<u32>,
    /// Draw embeds as widgets ([`Widget::Embed`]), as live-preview.ts does
    /// when it has a media loader. Without one their source shows as text.
    pub embeds: bool,
    /// Reading view: reminders follow `renderReminders` (a chip wherever its
    /// head is outside code and links) rather than live preview's rule.
    pub reading: bool,
}

/// The decorations for a whole document, like `previewDecorations`' result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decorations {
    /// Per source line, keyed by the line's start offset.
    pub lines: BTreeMap<u32, LineStyle>,
    /// Inline styles, sorted by `from`; they may nest and overlap.
    pub marks: Vec<Mark>,
    /// Ranges hidden from view (and skipped by the caret), sorted by `from`,
    /// non-overlapping. A widget, if any, is drawn in their place.
    pub replacements: Vec<Replacement>,
}

/// A line's classes and style in live-preview.ts (`lp-h1`, `lp-quote`,
/// `lp-list`, `--list-indent`, …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineStyle {
    /// `lp-h1` … `lp-h6`.
    pub heading: Option<u8>,
    /// `lp-quote`: a 2px left border and 1em of left padding.
    pub quote: bool,
    /// `lp-list` / `lp-list-continuation` with `--list-indent` and
    /// `--list-marker-width`.
    pub list: Option<ListLine>,
    /// `lp-code-line`, `lp-metadata`, `lp-table-source`: 16px monospace on the
    /// code background with 16px horizontal padding.
    pub code: Option<CodeLine>,
    /// `lp-code-edge`: a fenced block's hidden fence line, 12px tall.
    pub code_edge: bool,
    /// `lp-list-guided`: vertical guides for parents' child regions.
    pub guides: Vec<Guide>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListLine {
    /// `--list-indent`: 30px per nesting level.
    pub indent: f32,
    /// `--list-marker-width`: 24px for tasks, else `max(20, len * 9.6 + 4)`.
    pub marker_width: f32,
    /// A wrapped paragraph line of the item rather than its marker line.
    pub continuation: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeLine {
    Code,
    Metadata,
    TableSource,
}

/// One vertical guide on a line (`--fold-guide-<anchor>`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    /// Offset from the line's left edge: `depth * 30 + 7.5`.
    pub x: f32,
    /// The parent item's marker position, which names the fold region.
    pub anchor: u32,
    /// The first and last lines of a region inset the guide by 2px.
    pub first: bool,
    pub last: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub from: u32,
    pub to: u32,
    pub style: MarkStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MarkStyle {
    /// `lp-strong`: weight 600.
    Strong,
    /// `lp-emphasis`: italic.
    Emphasis,
    /// `lp-strike`: line-through, muted.
    Strike,
    /// `lp-inline-code`: 0.85em monospace on the code background.
    InlineCode,
    /// `lp-highlight`: the gold highlight background.
    Highlight,
    /// `lp-task-done`: line-through, muted.
    TaskDone,
    /// `note-tag`: link colour on a soft tint; clicking opens the page.
    Tag { name: String },
    /// `lp-mono`: whole-line monospace wrapper (layout hint only).
    Mono,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    pub from: u32,
    pub to: u32,
    pub widget: Option<Widget>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    /// A list bullet (6.4px muted dot) or, with `number`, the list number.
    /// `position` is where focusing the bullet anchors (`Bullet.position`).
    Bullet { position: u32, number: Option<String> },
    /// A task checkbox; toggling replaces the byte at `from + 1`.
    Checkbox { from: u32, checked: bool },
    /// A rendered link: Markdown, autolink, bare URL, wiki link or `#[[tag]]`.
    Link { from: u32, label: String, target: String, tag: Option<String> },
    /// A horizontal rule (`lp-rule`).
    Rule,
    /// An embed (`MediaWidget` in src/editor/media-widget.ts): `![[target|label]]`,
    /// `![label](target)`, or a `[[note#^id]]` block reference, whose target
    /// starts with `brain-block-ref:`. `target`, `label` and `wiki` are the
    /// arguments live-preview.ts passes to `embedSpec`
    /// (`note_model::embeds::embed_spec`), which reads sizes from the label.
    Embed { target: String, label: String, wiki: bool },
    /// A committed reminder's chip (`ReminderChip` in live-preview.ts): the
    /// bell, `reminderLabel`'s text and, with `recurrence`, `↻ rule`. It
    /// replaces `@reminder DATE TIME`; the `🔁 rule` tail is hidden apart.
    Reminder { date: String, time: String, recurrence: Option<String> },
    /// A rendered formula (`MathWidget` in src/math/preview.ts): inline, or
    /// with `display` a centred block within its line. Not produced by
    /// `preview_decorations`; the editor adds it from [`math_regions`].
    Math { source: String, display: bool },
    /// A collapsed fold's "…" button (`FoldPlaceholder` in folding.tsx);
    /// not produced by `preview_decorations`, added by the editor.
    FoldPlaceholder { anchor: u32 },
    /// A chat context chip (`ContextChip` in src/chat/ContextChip.tsx):
    /// kind badge, title and scope, atomic, never revealing its source. Not
    /// produced by `preview_decorations`; the chat puts it over a
    /// `[label](brain-context://v1/<kind>/<id>)` link.
    Chip(ChipWidget),
}

/// What a context chip shows (`chipParts`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChipWidget {
    pub badge: String,
    pub title: String,
    pub scope: Option<String>,
    /// A live reference (tinted with the accent).
    pub live: bool,
    /// Its record is gone (dimmed).
    pub missing: bool,
    /// A Lucide icon drawn in place of the badge (a citation's quote).
    pub icon: Option<String>,
    /// A Lucide icon for a button at the chip's end (a citation's pencil):
    /// a press on it is the editor's `ChipAction`, not a caret move.
    pub action: Option<String>,
}
