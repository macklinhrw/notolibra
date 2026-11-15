//! Collapsible `<details>` blocks, Mermaid diagrams and sheet music in chat
//! messages
//! (T3 Code's `ChatMarkdown` at 67eebaca2 renders both; November 5, 2026).
//! A child of `message_markdown`, so it reads the doc's lines.
//!
//! - **Details.** `<details>` … `</details>` with its `<summary>` becomes a
//!   summary row (drawn by the chat's block actions, `ActionKind::Details`)
//!   over the hidden opening line; the body shows only while open. Closed
//!   by default unless the tag says `open`. Applied to finished messages
//!   only: a reply still streaming shows the tags as written.
//! - **Diagrams.** A closed ```` ```mermaid ```` fence is drawn by the same
//!   code as notes and Learn (`editor::diagram`, the `diagrams` crate),
//!   rasterized off the UI thread by whoever owns the doc
//!   ([`MessageDoc::take_diagram_requests`]); until it is ready, or when it
//!   can't be drawn, the fence shows as code.

use super::*;
use crate::editor::blocks::{BlockKind, BlockSpec};
use crate::editor::diagram::{self, Diagram, DiagramCache};
use std::collections::HashSet;

thread_local! {
    /// Drawn diagrams shared by every chat message.
    static DIAGRAMS: RefCell<DiagramCache> = RefCell::new(DiagramCache::default());
    /// The colours chat diagrams are drawn in (`set_diagram_palette`).
    static PALETTE: RefCell<Option<diagrams::Palette>> = const { RefCell::new(None) };
}

/// Chat diagrams take `theme`'s colours (a reply's theme).
pub fn set_diagram_palette(theme: &Theme) {
    PALETTE.with(|p| *p.borrow_mut() = Some(diagram::palette(theme)));
}

/// A diagram drawn off the UI thread is ready: docs waiting for it
/// ([`MessageDoc::waits_for`]) refresh with [`MessageDoc::refresh`].
pub fn diagram_ready(key: u64, drawn: Diagram) {
    DIAGRAMS.with(|d| d.borrow_mut().finish(key, drawn));
}

/// A diagram or music to draw: its key, source, colours and (music) width.
pub struct DiagramRequest {
    pub key: u64,
    pub kind: diagram::FenceKind,
    pub source: String,
    pub palette: diagrams::Palette,
    pub width: f32,
}

impl DiagramRequest {
    /// Draws it (off the UI thread).
    pub fn render(&self, svg: &gpui::SvgRenderer) -> Diagram {
        diagram::render_fence(self.kind, &self.source, &self.palette, self.width, svg)
    }
}

/// The width music in chat replies is engraved at (narrowed to the reply).
const CHAT_MUSIC_WIDTH: f32 = 560.;

/// What the doc knows of its details blocks and diagrams.
#[derive(Default)]
pub(super) struct Extras {
    /// Details blocks the reader toggled from how they start (by their start).
    open: HashSet<u32>,
    /// Details blocks open now (by their start), for the summary rows.
    shown_open: HashSet<u32>,
    /// Diagrams to draw, for the owner.
    requests: Vec<DiagramRequest>,
    /// Diagrams being drawn that this doc shows once ready.
    waiting: HashSet<u64>,
}

/// `<summary>…</summary>` in `line`, as words.
fn summary_in(line: &str) -> Option<String> {
    let at = line.find("<summary")?;
    let rest = &line[at..];
    let open_end = rest.find('>')? + 1;
    let close = rest.find("</summary>").unwrap_or(rest.len());
    let text = rest.get(open_end..close)?.trim();
    Some(text.replace("<b>", "").replace("</b>", "").replace("<strong>", "").replace("</strong>", ""))
}

impl MessageDoc {
    /// Draws closed Mermaid and `lilypond` fences in a parse of `text[start..]` (`chunk`)
    /// whose diagrams are ready; asks for the others.
    pub(super) fn apply_diagrams(
        &mut self,
        chunk: &str,
        tree: &markdown::Tree,
        ranges: &[Range<u32>],
        split: &mut [LineDecorations],
        start: u32,
    ) {
        if !self.chat {
            return;
        }
        let Some(palette) = PALETTE.with(|p| p.borrow().clone()) else { return };
        for fence in diagram::fences_in(chunk, tree, 0..tree.len()) {
            let key = DiagramCache::fence_key(&fence, &palette, CHAT_MUSIC_WIDTH);
            let Some(drawn) = DIAGRAMS.with(|d| d.borrow().get(key)) else {
                if DIAGRAMS.with(|d| d.borrow_mut().start(key)) {
                    self.extras.requests.push(DiagramRequest {
                        key,
                        kind: fence.kind,
                        source: fence.source.clone(),
                        palette: palette.clone(),
                        width: CHAT_MUSIC_WIDTH,
                    });
                }
                self.extras.waiting.insert(key);
                continue;
            };
            let Diagram::Image { image, natural } = &*drawn else { continue };
            let first = ranges.partition_point(|r| r.end < fence.from);
            let mut index = first + 1;
            while index < ranges.len() && ranges[index].start <= fence.to {
                split[index].hidden = true;
                index += 1;
            }
            if let Some(line) = split.get_mut(first) {
                line.block = Some(Rc::new(BlockSpec::new(
                    fence.from + start,
                    fence.to + start,
                    key,
                    BlockKind::Diagram { image: image.clone(), natural: *natural, caret: fence.body + start },
                )));
            }
        }
    }

    /// Diagrams this doc asked for since last asked, to draw off the UI thread.
    pub fn take_diagram_requests(&mut self) -> Vec<DiagramRequest> {
        std::mem::take(&mut self.extras.requests)
    }

    /// Whether this doc shows diagram `key` once it is drawn.
    pub fn waits_for(&self, key: u64) -> bool {
        self.extras.waiting.contains(&key)
    }

    /// Parses again with what is now ready (a diagram drawn); lines that
    /// didn't change keep their layouts.
    pub fn refresh(&mut self) {
        self.extras.waiting.clear();
        self.reparse_from(0, true);
    }

    /// Whether the details block starting at `from` is open.
    pub fn details_open(&self, from: u32) -> bool {
        self.extras.shown_open.contains(&from)
    }

    /// Opens or closes the details block starting at `from`.
    pub fn toggle_details(&mut self, from: u32) {
        if !self.extras.open.remove(&from) {
            self.extras.open.insert(from);
        }
        self.reparse_from(0, true);
    }

    /// Folds finished messages' `<details>` blocks (after a parse).
    pub(super) fn apply_details(&mut self) {
        self.actions.blocks.retain(|b| b.kind != ActionKind::Details);
        self.extras.shown_open.clear();
        if !self.chat || self.streaming || !self.text.contains("<details") {
            return;
        }
        let text_of =
            |doc: &MessageDoc, i: usize| doc.text[doc.lines[i].range.start as usize..doc.lines[i].range.end as usize].trim().to_owned();
        let mut i = 0;
        while i < self.lines.len() {
            let line = text_of(self, i);
            if !line.starts_with("<details") {
                i += 1;
                continue;
            }
            let Some(close) = (i + 1..self.lines.len()).find(|&j| text_of(self, j).starts_with("</details")) else { break };
            let from = self.lines[i].range.start;
            let (summary, summary_line) = match summary_in(&line) {
                Some(summary) => (summary, None),
                None => match (i + 1 < close).then(|| summary_in(&text_of(self, i + 1))).flatten() {
                    Some(summary) => (summary, Some(i + 1)),
                    None => ("Details".to_owned(), None),
                },
            };
            let open = line.contains(" open") != self.extras.open.contains(&from);
            if open {
                self.extras.shown_open.insert(from);
            }
            let length = self.lines[i].range.end - self.lines[i].range.start;
            let close_end = self.lines[close].range.end;
            let mut change = |index: usize, f: &dyn Fn(&mut LineDecorations)| {
                let line = &mut self.lines[index];
                let before = line.decorations.clone();
                f(&mut line.decorations);
                if line.decorations != before {
                    line.layout = None;
                }
            };
            // The opening line: room for the summary row, its tag hidden.
            change(i, &|d| {
                d.replacements = vec![live_preview::Replacement { from: 0, to: length, widget: None }];
                d.style.code = None;
                d.style.code_edge = false;
                d.marks.clear();
                d.tokens.clear();
            });
            for index in i + 1..=close {
                let body = index != close && Some(index) != summary_line;
                if !body || !open {
                    change(index, &|d| d.hidden = true);
                }
            }
            self.actions.blocks.push(ActionBlock {
                from,
                to: close_end,
                kind: ActionKind::Details,
                body: from..close_end,
                language: Some(summary),
            });
            i = close + 1;
        }
        self.actions.blocks.sort_by_key(|b| b.from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_fold_and_open() {
        let text = "Before.\n\n<details>\n<summary>The <b>long</b> part</summary>\n\nHidden words.\n\n</details>\n\nAfter.";
        let mut doc = MessageDoc::chat(text, false);
        let block = doc.action_blocks().iter().find(|b| b.kind == ActionKind::Details).cloned().expect("a details block");
        assert_eq!(block.language.as_deref(), Some("The long part"));
        let hidden = |doc: &MessageDoc| {
            doc.lines
                .iter()
                .filter(|l| doc.text[l.range.start as usize..l.range.end as usize].contains("Hidden"))
                .all(|l| l.decorations.hidden)
        };
        assert!(hidden(&doc) && !doc.details_open(block.from));
        doc.toggle_details(block.from);
        assert!(!hidden(&doc) && doc.details_open(block.from));
        doc.toggle_details(block.from);
        assert!(hidden(&doc));
        // Notes and streaming replies keep the tags as written.
        assert!(MessageDoc::new(text, false).action_blocks().iter().all(|b| b.kind != ActionKind::Details));
        assert!(MessageDoc::chat(text, true).action_blocks().iter().all(|b| b.kind != ActionKind::Details));
    }
}
