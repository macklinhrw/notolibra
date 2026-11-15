//! Actions on code blocks and tables in replies (T3 Code's
//! `MarkdownCodeBlock` and `MarkdownTable`, read at 125b619; behaviour
//! only, nothing copied). A child of [`super`] (the message's Markdown), so
//! it reads the doc's lines.
//!
//! - **Code blocks:** a toolbar at the block's top right while the block is
//!   hovered: Wrap (long lines wrap, the default as before; off, they run
//!   on and the block scrolls sideways with a trackpad, the wheel with ⇧,
//!   or a horizontal wheel) and Copy (the code itself, without its fences;
//!   a check for 1.2 s).
//! - **Tables:** a copy button at the table's top right while it is
//!   hovered, with a menu: Copy as Markdown (the table's source) and Copy as
//!   CSV (each cell's text as it reads, formulas as their TeX, quoted where
//!   needed).
//!
//! The toolbars are laid over the block (they take no room, so nothing
//! moves when they appear) and built only for the block under the mouse, so
//! a streaming reply pays nothing for them. Notes never use them: only a
//! [`MarkdownElement`](super::MarkdownElement) given [`BlockActions`] draws
//! them, and only the chat's replies are.

use super::*;
use crate::editor::blocks::BlockKind;
use gpui::{AnyElement, AvailableSpace, MouseMoveEvent, ScrollWheelEvent};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Code,
    Table,
    /// A `<details>` block: its summary row opens and closes it.
    Details,
}

/// A code block or table in a message, by source offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionBlock {
    pub from: u32,
    pub to: u32,
    pub kind: ActionKind,
    /// A code block's code, without its fences.
    pub body: Range<u32>,
    /// A code block's language, as its fence names it (`rust` in
    /// ```` ```rust ````), for its header; a details block's summary.
    pub language: Option<String>,
}

/// What a block's toolbar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolbarState {
    pub wrapped: bool,
    pub copied: bool,
    /// The block's width: a code block's header spans it.
    pub width: Pixels,
    /// A details block is open.
    pub open: bool,
}

/// What a reply's element needs to offer block actions: the toolbar's
/// builder (the pane's, with its handlers) and how to draw the message again.
pub struct BlockActions {
    pub toolbar: Box<dyn Fn(&ActionBlock, ToolbarState, &mut Window, &mut App) -> AnyElement>,
    pub changed: Box<dyn Fn(&mut Window, &mut App)>,
}

/// The doc's block-action state.
#[derive(Default)]
pub(super) struct Actions {
    pub(super) blocks: Vec<ActionBlock>,
    /// Code blocks toggled away from the default (by their start): with
    /// wrapping on by default, those that don't wrap.
    unwrapped: HashSet<u32>,
    /// Code lines don't wrap unless toggled (Settings → Chat, "Wrap code").
    no_wrap_default: bool,
    /// How far each unwrapped block is scrolled sideways.
    scroll: HashMap<u32, Pixels>,
    /// The block under the mouse, per element drawing part of the message
    /// (by its first line): a block can span two list rows.
    hover: Vec<(usize, u32)>,
    /// A block whose menu is open: its toolbar stays.
    held: Option<u32>,
    /// A block just copied: its button shows a check.
    copied: Option<u32>,
    /// Where the last toolbar was laid out (for the checks).
    toolbar_at: Option<(u32, Bounds<Pixels>)>,
}

/// The widest an unwrapped code line is laid out.
const UNWRAPPED_WIDTH: f32 = 20_000.;

impl MessageDoc {
    /// Finds the code blocks and tables in a parse of `text[start..]`
    /// (`chunk`), after its blocks were applied to `split`.
    pub(super) fn collect_action_blocks(&mut self, chunk: &str, tree: &markdown::Tree, start: u32, split: &[LineDecorations]) {
        let blocks = &mut self.actions.blocks;
        blocks.retain(|b| b.from < start);
        for node in tree.iter() {
            if !node.is(markdown::NodeKind::FencedCode) || node.ancestors().any(|a| a.is(markdown::NodeKind::Blockquote)) {
                continue;
            }
            // A Mermaid fence drawn as its diagram has no code header.
            let line = chunk[..node.from() as usize].matches('\n').count();
            if split
                .get(line)
                .and_then(|d| d.block.as_ref())
                .is_some_and(|b| matches!(b.kind, BlockKind::Diagram { .. } | BlockKind::Live { .. }))
            {
                continue;
            }
            let (from, to) = (node.from() as usize, node.to() as usize);
            let closed = node.children().filter(|c| c.is(markdown::NodeKind::CodeMark)).count() > 1;
            let body_start = chunk[from..to].find('\n').map(|i| from + i + 1).unwrap_or(to);
            let body_end = if closed { chunk[..to].rfind('\n').unwrap_or(from).max(body_start) } else { to };
            let language = node
                .child(markdown::NodeKind::CodeInfo)
                .map(|info| chunk[info.from() as usize..info.to() as usize].split_whitespace().next().unwrap_or("").to_owned())
                .filter(|l| !l.is_empty());
            blocks.push(ActionBlock {
                from: from as u32 + start,
                to: to as u32 + start,
                kind: ActionKind::Code,
                body: body_start as u32 + start..body_end as u32 + start,
                language,
            });
        }
        for decorations in split {
            if let Some(block) = &decorations.block
                && matches!(block.kind, BlockKind::Table(_))
            {
                blocks.push(ActionBlock {
                    from: block.from,
                    to: block.to,
                    kind: ActionKind::Table,
                    body: block.from..block.to,
                    language: None,
                });
            }
        }
        blocks.sort_by_key(|b| b.from);
        let known: HashSet<u32> = blocks.iter().map(|b| b.from).collect();
        self.actions.unwrapped.retain(|from| known.contains(from));
        self.actions.scroll.retain(|from, _| known.contains(from));
    }

    /// The code blocks and tables, in order.
    pub fn action_blocks(&self) -> &[ActionBlock] {
        &self.actions.blocks
    }

    fn action_block(&self, from: u32) -> Option<&ActionBlock> {
        self.actions.blocks.iter().find(|b| b.from == from)
    }

    /// A code block's code, as Copy copies it.
    pub fn code_text(&self, from: u32) -> Option<String> {
        let block = self.action_block(from).filter(|b| b.kind == ActionKind::Code)?;
        self.text.get(block.body.start as usize..block.body.end as usize).map(str::to_owned)
    }

    /// A table's Markdown, as written.
    pub fn table_markdown(&self, from: u32) -> Option<String> {
        let block = self.action_block(from).filter(|b| b.kind == ActionKind::Table)?;
        self.text.get(block.from as usize..block.to as usize).map(|t| t.trim_end().to_owned())
    }

    /// A table as CSV: each cell's text as it reads (links as their labels,
    /// formulas as their TeX), spaces collapsed, quoted when it holds a
    /// quote, a comma or a line break.
    pub fn table_csv(&self, from: u32) -> Option<String> {
        let spec = self.lines.iter().find_map(|line| line.decorations.block.as_ref().filter(|b| b.from == from))?;
        let BlockKind::Table(table) = &spec.kind else { return None };
        let rows: Vec<String> = table
            .rows
            .iter()
            .map(|row| row.iter().map(|(text, decorations)| csv_cell(&visible_text(text, decorations))).collect::<Vec<_>>().join(","))
            .collect();
        Some(rows.join("\n"))
    }

    pub fn is_wrapped(&self, from: u32) -> bool {
        self.actions.no_wrap_default == self.actions.unwrapped.contains(&from)
    }

    /// Each code block's wrap, in order (for the checks).
    pub fn code_wraps(&self) -> Vec<bool> {
        self.actions.blocks.iter().filter(|b| b.kind == ActionKind::Code).map(|b| self.is_wrapped(b.from)).collect()
    }

    /// Whether code blocks wrap unless toggled (set before the doc is drawn).
    pub fn set_wrap_default(&mut self, wrap: bool) {
        self.actions.no_wrap_default = !wrap;
    }

    /// Wrap on or off for a code block; its lines are laid out again.
    pub fn toggle_wrap(&mut self, from: u32) {
        if !self.actions.unwrapped.remove(&from) {
            self.actions.unwrapped.insert(from);
        }
        self.actions.scroll.remove(&from);
        if let Some(block) = self.action_block(from).cloned() {
            for line in &mut self.lines {
                if line.range.start >= block.from && line.range.start <= block.to {
                    line.layout = None;
                }
            }
        }
    }

    /// How far an unwrapped code block is scrolled sideways.
    pub fn code_scroll(&self, from: u32) -> Pixels {
        self.actions.scroll.get(&from).copied().unwrap_or_default()
    }

    pub fn set_held(&mut self, from: Option<u32>) {
        self.actions.held = from;
    }

    pub fn set_copied(&mut self, from: Option<u32>) {
        self.actions.copied = from;
    }

    pub fn copied_block(&self) -> Option<u32> {
        self.actions.copied
    }

    /// The block whose toolbar was last laid out, and where (for the checks).
    pub fn toolbar_for_test(&self) -> Option<(u32, Bounds<Pixels>)> {
        self.actions.toolbar_at
    }

    /// The block under the mouse, if any.
    pub fn hovered_block(&self) -> Option<u32> {
        self.actions.hover.first().map(|(_, from)| *from)
    }

    /// The unwrapped code block a line belongs to (a code line inside it).
    pub(super) fn unwrapped_block_of(&self, line: &Line) -> Option<u32> {
        if (self.actions.unwrapped.is_empty() && !self.actions.no_wrap_default)
            || line.decorations.style.code != Some(live_preview::CodeLine::Code)
        {
            return None;
        }
        self.actions
            .blocks
            .iter()
            .find(|b| b.kind == ActionKind::Code && !self.is_wrapped(b.from) && line.range.start >= b.from && line.range.end <= b.to)
            .map(|b| b.from)
    }

    /// The width a line is laid out at: unwrapped code runs on.
    pub(super) fn layout_width(&self, line: &Line, width: Pixels) -> Pixels {
        if self.unwrapped_block_of(line).is_some() { px(UNWRAPPED_WIDTH) } else { width }
    }

    /// How far a line's content is shifted left (its block's sideways scroll).
    pub(super) fn line_shift(&self, line: &Line) -> Pixels {
        self.unwrapped_block_of(line).map(|from| self.code_scroll(from)).unwrap_or_default()
    }

    /// Where a line's content is painted from `at`, and the box it is
    /// clipped to: an unwrapped code line shifted by its block's scroll.
    pub(super) fn line_paint_origin(
        &self,
        line: &Line,
        at: gpui::Point<Pixels>,
        height: Pixels,
    ) -> (gpui::Point<Pixels>, Option<gpui::ContentMask<Pixels>>) {
        match self.unwrapped_block_of(line) {
            None => (at, None),
            Some(from) => {
                (point(at.x - self.code_scroll(from), at.y), Some(gpui::ContentMask { bounds: Bounds::new(at, size(self.width, height)) }))
            }
        }
    }

    /// How far an unwrapped block's widest line runs past the box.
    fn overflow(&self, from: u32) -> Pixels {
        let mut overflow = px(0.);
        for line in &self.lines {
            if self.unwrapped_block_of(line) != Some(from) {
                continue;
            }
            let Some(layout) = &line.layout else { continue };
            for row in &layout.rows {
                if let Some(last) = row.fragments.last() {
                    overflow = overflow.max(last.x + last.width + layout.content_left - self.width);
                }
            }
        }
        overflow
    }

    /// Scrolls an unwrapped block by `delta` (positive: towards its ends);
    /// whether it moved.
    fn scroll_code(&mut self, from: u32, delta: Pixels) -> bool {
        let max = self.overflow(from);
        let now = self.code_scroll(from);
        let next = (now + delta).max(px(0.)).min(max);
        if next == now {
            return false;
        }
        self.actions.scroll.insert(from, next);
        true
    }

    /// Notes the block under the mouse for the element drawing lines from
    /// `key`; whether that changed what is hovered.
    fn set_hover(&mut self, key: usize, block: Option<u32>) -> bool {
        let before = self.hovered_block();
        self.actions.hover.retain(|(k, _)| *k != key);
        if let Some(block) = block {
            self.actions.hover.push((key, block));
        }
        before != self.hovered_block()
    }

    /// Where each block among `lines` sits, from `origin` (window coordinates),
    /// once those lines are laid out.
    pub(super) fn block_rects(&self, origin: gpui::Point<Pixels>, lines: Range<usize>) -> Vec<(ActionBlock, Bounds<Pixels>, bool)> {
        let lines = lines.start.min(self.lines.len())..lines.end.min(self.lines.len());
        let mut tops = Vec::with_capacity(lines.len() + 1);
        let mut y = origin.y;
        for line in &self.lines[lines.clone()] {
            tops.push(y);
            y += line.layout.as_ref().map(|l| l.height).unwrap_or_default();
        }
        tops.push(y);
        let mut rects = Vec::new();
        for block in &self.actions.blocks {
            let first = self.lines.partition_point(|l| l.range.end < block.from);
            let last = self.lines.partition_point(|l| l.range.start <= block.to).saturating_sub(1);
            let (a, b) = (first.max(lines.start), last.min(lines.end.saturating_sub(1)));
            if a > b || first >= self.lines.len() {
                continue;
            }
            // The box starts below the first line's margin.
            let margin = self.lines.get(first).and_then(|l| l.layout.as_ref()).map(|l| l.chrome_top).unwrap_or_default();
            let top = tops[a - lines.start] + if a == first { margin } else { px(0.) };
            let bottom = tops[b + 1 - lines.start];
            // A table is as wide as its columns; its button sits at its own right edge.
            let width = match block.kind {
                ActionKind::Table => self
                    .lines
                    .get(first)
                    .and_then(|l| l.layout.as_ref())
                    .and_then(|l| l.block.as_ref())
                    .map(|laid| table_width(laid))
                    .filter(|w| *w > px(0.))
                    .map_or(self.width, |w| w.min(self.width)),
                ActionKind::Code | ActionKind::Details => self.width,
            };
            if bottom > top {
                rects.push((block.clone(), Bounds::new(point(origin.x, top), size(width, bottom - top)), a == first));
            }
        }
        rects
    }
}

/// How wide a laid-out table's grid is drawn.
fn table_width(laid: &crate::editor::blocks::BlockLayout) -> Pixels {
    laid.items
        .iter()
        .filter_map(|item| match item {
            crate::editor::blocks::Item::Rect { bounds, .. } => Some(bounds.right()),
            _ => None,
        })
        .fold(px(0.), Pixels::max)
}

/// A cell's text as it reads: hidden syntax out, links as their labels,
/// formulas as their TeX.
fn visible_text(text: &str, decorations: &LineDecorations) -> String {
    let mut out = String::new();
    let mut at = 0usize;
    let mut replacements: Vec<&live_preview::Replacement> = decorations.replacements.iter().collect();
    replacements.sort_by_key(|r| r.from);
    for r in replacements {
        let (from, to) = (r.from as usize, r.to as usize);
        if from < at || to > text.len() {
            continue;
        }
        out.push_str(&text[at..from]);
        match &r.widget {
            Some(live_preview::Widget::Link { label, .. }) => out.push_str(label),
            Some(live_preview::Widget::Math { source, .. }) => out.push_str(source.trim()),
            Some(live_preview::Widget::Embed { label, target, .. }) => out.push_str(if label.is_empty() { target } else { label }),
            Some(live_preview::Widget::Checkbox { checked, .. }) => out.push_str(if *checked { "[x]" } else { "[ ]" }),
            Some(live_preview::Widget::Chip(chip)) => out.push_str(&chip.title),
            Some(live_preview::Widget::Reminder { date, time, .. }) => out.push_str(&format!("{date} {time}")),
            Some(live_preview::Widget::Bullet { number: Some(number), .. }) => out.push_str(number),
            _ => {}
        }
        at = to;
    }
    out.push_str(&text[at.min(text.len())..]);
    out
}

/// One CSV field (RFC 4180): spaces collapsed; quoted, with quotes doubled,
/// when it holds a quote, a comma or a line break.
pub fn csv_cell(value: &str) -> String {
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.contains(['"', ',', '\n', '\r']) { format!("\"{}\"", value.replace('"', "\"\"")) } else { value }
}

/// What an element with block actions computed in prepaint.
#[derive(Default)]
pub struct ActionsPrepaint {
    rects: Vec<(ActionBlock, Bounds<Pixels>)>,
    toolbars: Vec<AnyElement>,
}

impl MarkdownElement {
    /// Offers the reply's code-block and table actions.
    pub fn actions(mut self, actions: Rc<BlockActions>) -> Self {
        self.actions = Some(actions);
        self
    }

    /// Lays out the hovered (or held, or just copied) block's toolbar at its
    /// top right, when its top is among this element's lines.
    pub(super) fn prepaint_actions(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> ActionsPrepaint {
        let Some(actions) = self.actions.clone() else { return ActionsPrepaint::default() };
        let lines = self.lines.clone().unwrap_or(0..usize::MAX);
        let (rects, shown) = {
            let doc = self.doc.borrow();
            let rects = doc.block_rects(bounds.origin, lines);
            // Every block's actions show, as T3 Code's do: a code block's
            // header over its top strip, a table's copy button under it.
            // (Before November 4, 2026, only the hovered block's, over its
            // top right.) A table is drawn whole on its first line.
            // Outside chat (Learn) there is no header strip to sit in, so a
            // code block's or table's toolbar still shows only while it is
            // hovered (or held, or just copied), over its top right.
            let chat = self.metrics.chat;
            let active = [doc.hovered_block(), doc.actions.held, doc.actions.copied];
            let shown: Vec<(ActionBlock, Bounds<Pixels>, ToolbarState)> = rects
                .iter()
                .filter(|(block, _, top)| *top && (chat || block.kind == ActionKind::Details || active.contains(&Some(block.from))))
                .map(|(block, rect, _)| {
                    (
                        block.clone(),
                        *rect,
                        ToolbarState {
                            wrapped: doc.is_wrapped(block.from),
                            copied: doc.actions.copied == Some(block.from),
                            width: rect.size.width,
                            open: doc.details_open(block.from),
                        },
                    )
                })
                .collect();
            (rects.into_iter().map(|(block, rect, _)| (block, rect)).collect::<Vec<_>>(), shown)
        };
        let mut toolbars = Vec::new();
        let mut laid_out = None;
        for (block, rect, state) in shown {
            let mut toolbar = (actions.toolbar)(&block, state, window, cx);
            let measured = toolbar.layout_as_root(AvailableSpace::min_size(), window, cx);
            let origin = match block.kind {
                ActionKind::Code | ActionKind::Table if !self.metrics.chat => {
                    let inset = px(6.);
                    point(rect.right() - measured.width - inset, rect.top() + inset)
                }
                // The header spans the block's top strip.
                ActionKind::Code | ActionKind::Details => rect.origin,
                // Under the table, at its right edge (`MarkdownTable`).
                ActionKind::Table => point(rect.right() - measured.width, rect.bottom() - measured.height),
            };
            toolbar.prepaint_at(origin, window, cx);
            toolbars.push(toolbar);
            // For the checks: the hovered block's, else the first's.
            let hovered = self.doc.borrow().hovered_block() == Some(block.from);
            if laid_out.is_none() || hovered {
                laid_out = Some((block.from, Bounds::new(origin, measured)));
            }
        }
        if laid_out.is_some() {
            self.doc.borrow_mut().actions.toolbar_at = laid_out;
        }
        ActionsPrepaint { rects, toolbars }
    }

    /// Draws the toolbars and a sideways scroll's thumb, and listens for the
    /// mouse: which block it is over, and sideways scrolling.
    pub(super) fn paint_actions(&self, state: &mut ActionsPrepaint, theme: &Theme, window: &mut Window, cx: &mut App) {
        let Some(actions) = self.actions.clone() else { return };
        let key = self.lines.as_ref().map(|l| l.start).unwrap_or(0);
        // A thin thumb under an unwrapped block that runs past its box, while hovered.
        {
            let doc = self.doc.borrow();
            for (block, rect) in &state.rects {
                if doc.hovered_block() != Some(block.from) || doc.is_wrapped(block.from) {
                    continue;
                }
                let overflow = doc.overflow(block.from);
                if overflow <= px(0.) {
                    continue;
                }
                let track = rect.size.width - px(8.);
                let thumb = (track * (rect.size.width / (rect.size.width + overflow))).max(px(24.));
                let x = rect.left() + px(4.) + (track - thumb) * (doc.code_scroll(block.from) / overflow);
                window.paint_quad(gpui::fill(Bounds::new(point(x, rect.bottom() - px(5.)), size(thumb, px(3.))), theme.border));
            }
        }
        for toolbar in &mut state.toolbars {
            toolbar.paint(window, cx);
        }
        let rects: Vec<(u32, Bounds<Pixels>, bool)> = {
            let doc = self.doc.borrow();
            state.rects.iter().map(|(block, rect)| (block.from, *rect, !doc.is_wrapped(block.from))).collect()
        };
        let (doc, hover_actions) = (self.doc.clone(), actions.clone());
        let hover_rects = rects.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble {
                return;
            }
            let over = hover_rects.iter().find(|(_, rect, _)| rect.contains(&event.position)).map(|(from, _, _)| *from);
            let Ok(mut doc) = doc.try_borrow_mut() else { return };
            let changed = doc.set_hover(key, over);
            drop(doc);
            if changed {
                (hover_actions.changed)(window, cx);
            }
        });
        let doc = self.doc.clone();
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
            if phase != gpui::DispatchPhase::Bubble {
                return;
            }
            let Some((from, _, _)) = rects.iter().find(|(_, rect, unwrapped)| *unwrapped && rect.contains(&event.position)) else { return };
            let delta = event.delta.pixel_delta(px(20.));
            // Sideways gestures, or the wheel with ⇧, scroll the block; others scroll the chat.
            let sideways = if event.modifiers.shift && delta.x == px(0.) { delta.y } else { delta.x };
            if sideways.abs() <= delta.y.abs() && !event.modifiers.shift {
                return;
            }
            let Ok(moved) = doc.try_borrow_mut().map(|mut doc| doc.scroll_code(*from, -sideways)) else { return };
            if moved {
                cx.stop_propagation();
                (actions.changed)(window, cx);
            } else if sideways.abs() > delta.y.abs() {
                cx.stop_propagation();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_and_tables_are_found_and_copied() {
        let text = "Intro\n\n```rust\nfn main() {}\n// done\n```\n\n| Name | Note |\n| - | - |\n| **Ann** | says \"hi\", then [[Home\\|leaves]] |\n| `x` | $x^2$ |\n\nEnd.";
        let doc = MessageDoc::new(text, false);
        let kinds: Vec<ActionKind> = doc.action_blocks().iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [ActionKind::Code, ActionKind::Table]);
        let (code, table) = (doc.action_blocks()[0].from, doc.action_blocks()[1].from);
        assert_eq!(doc.code_text(code).as_deref(), Some("fn main() {}\n// done"));
        assert_eq!(
            doc.table_markdown(table).as_deref(),
            Some("| Name | Note |\n| - | - |\n| **Ann** | says \"hi\", then [[Home\\|leaves]] |\n| `x` | $x^2$ |")
        );
        assert_eq!(doc.table_csv(table).as_deref(), Some("Name,Note\nAnn,\"says \"\"hi\"\", then leaves\"\nx,x^2"));
        assert_eq!(doc.code_text(table), None);
    }

    #[test]
    fn a_streaming_block_is_found_and_wrap_toggles() {
        let mut doc = MessageDoc::new("", true);
        let text = "Before\n\n```sh\necho one\necho two";
        for end in 1..=text.len() {
            doc.update(&text[..end], true);
        }
        let block = doc.action_blocks().first().cloned().expect("an open code block");
        assert_eq!(doc.code_text(block.from).as_deref(), Some("echo one\necho two"));
        doc.update(&format!("{text}\n```\n"), false);
        assert_eq!(doc.action_blocks().len(), 1);
        assert_eq!(doc.code_text(block.from).as_deref(), Some("echo one\necho two"));
        assert!(doc.is_wrapped(block.from));
        doc.toggle_wrap(block.from);
        assert!(!doc.is_wrapped(block.from));
        let code_line = doc.lines.iter().find(|l| l.decorations.style.code == Some(live_preview::CodeLine::Code)).unwrap();
        assert_eq!(doc.unwrapped_block_of(code_line), Some(block.from));
        assert!(
            csv_cell("a\nb") == "a b"
                && csv_cell("say \"hi\"") == "\"say \"\"hi\"\"\""
                && csv_cell("plain") == "plain"
                && csv_cell("1,2") == "\"1,2\""
        );
    }
}
