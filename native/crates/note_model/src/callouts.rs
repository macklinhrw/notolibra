//! Obsidian callouts (`> [!type]+ Title`).
//!
//! - The header, type aliases, fold marker and default title:
//!   `calloutHeader` in `src/notes/callouts.ts`.
//! - Which quotes become callout widgets, and the paragraph break typed
//!   under one: `calloutModels` and the `separate` filter in
//!   `src/editor/callout-preview.tsx`.
//! - Title and body split: `remarkCallouts` in `src/notes/callouts.ts`,
//!   expressed as source ranges (see [`callout_blocks`]).

use markdown::{Node, NodeKind, Tree};

use crate::text::{is_js_space, js_trim_end, line_end, line_start};

/// The canonical styles. Unknown types render as `note`.
pub const CALLOUT_STYLES: &[&str] = &[
    "note", "abstract", "info", "todo", "tip", "success", "question", "warning", "failure",
    "danger", "bug", "example", "quote",
];

/// Obsidian's aliases, to canonical styles.
pub const CALLOUT_ALIASES: &[(&str, &str)] = &[
    ("summary", "abstract"),
    ("tldr", "abstract"),
    ("hint", "tip"),
    ("important", "tip"),
    ("check", "success"),
    ("done", "success"),
    ("help", "question"),
    ("faq", "question"),
    ("caution", "warning"),
    ("attention", "warning"),
    ("fail", "failure"),
    ("missing", "failure"),
    ("error", "danger"),
    ("cite", "quote"),
];

/// The fold marker after `]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CalloutFold {
    /// No marker: not foldable.
    None,
    /// `+`: foldable, open (`<details open>`).
    Open,
    /// `-`: foldable, closed.
    Closed,
}

/// A parsed `[!type]` header (`calloutHeader`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalloutHeader {
    /// The identifier, lowercased (`data-callout`).
    pub kind: String,
    /// The canonical style (`data-callout-style`).
    pub style: &'static str,
    pub fold: CalloutFold,
    /// Bytes the header takes, including the whitespace after it.
    pub length: usize,
    /// The default title: the identifier capitalized (`Tip`, `Faq`).
    pub title: String,
}

/// `calloutHeader(text)`: matches `/^\[!([\w-]+)\]([+-])?(?:[ \t]+|(?=\r?\n|$))/`
/// at the start of `text` (`\w` is ASCII).
pub fn callout_header(text: &str) -> Option<CalloutHeader> {
    let rest = text.strip_prefix("[!")?;
    let name_len = rest.len()
        - rest
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            .len();
    if name_len == 0 {
        return None;
    }
    let name = &rest[..name_len];
    let rest = rest[name_len..].strip_prefix(']')?;
    let (fold, rest) = match rest.as_bytes().first() {
        Some(b'+') => (CalloutFold::Open, &rest[1..]),
        Some(b'-') => (CalloutFold::Closed, &rest[1..]),
        _ => (CalloutFold::None, rest),
    };
    let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    if spaces == 0 && !(rest.is_empty() || rest.starts_with('\n') || rest.starts_with("\r\n")) {
        return None;
    }
    let length = text.len() - rest.len() + spaces;
    let kind = name.to_ascii_lowercase();
    let canonical = CALLOUT_ALIASES
        .iter()
        .find(|(alias, _)| *alias == kind)
        .map_or(kind.as_str(), |(_, style)| style);
    let style = CALLOUT_STYLES
        .iter()
        .copied()
        .find(|style| *style == canonical)
        .unwrap_or("note");
    let mut title = kind[..1].to_ascii_uppercase();
    title.push_str(&kind[1..]);
    Some(CalloutHeader {
        kind,
        style,
        fold,
        length,
        title,
    })
}

/// A block the editor renders as a callout widget (`CalloutModel`): an
/// outermost blockquote, directly in the document, containing a callout.
/// `from` is the start of its first line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalloutModel {
    pub from: usize,
    pub to: usize,
}

impl CalloutModel {
    /// The Markdown the widget renders.
    pub fn source<'a>(&self, text: &'a str) -> &'a str {
        &text[self.from..self.to]
    }
}

/// The header test the editor applies to a blockquote: the rest of its
/// first line, minus `>` and one optional space or tab.
fn quote_header(text: &str, quote: Node<'_>) -> Option<(CalloutHeader, usize)> {
    let from = quote.from() as usize;
    let line = &text[from..line_end(text, from)];
    let after = line
        .strip_prefix('>')
        .map_or(line, |rest| rest.strip_prefix([' ', '\t']).unwrap_or(rest));
    let start = from + (line.len() - after.len());
    callout_header(after).map(|header| (header, start))
}

/// `calloutModels(state)`: one model per top-level quote that contains a
/// callout header on any (nested) blockquote's first line, in document
/// order. Code and HTML blocks are skipped; quotes inside lists keep source
/// editing.
pub fn callout_models(text: &str, tree: &Tree) -> Vec<CalloutModel> {
    callout_models_in(text, tree, 0..tree.len())
}

/// [`callout_models`] among the nodes `nodes`: whole top-level blocks
/// (a model is one), the same models those blocks hold.
pub fn callout_models_in(text: &str, tree: &Tree, nodes: std::ops::Range<usize>) -> Vec<CalloutModel> {
    let mut result: Vec<CalloutModel> = Vec::new();
    let mut skip_until = 0u32;
    for node in nodes.map(|index| tree.node(index as u32)) {
        if node.index() < skip_until {
            continue;
        }
        if matches!(
            node.kind(),
            NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::HTMLBlock
        ) {
            skip_until = node.index() + node.descendants().count() as u32;
            continue;
        }
        if !node.is(NodeKind::Blockquote) || quote_header(text, node).is_none() {
            continue;
        }
        let mut outer = node;
        while let Some(parent) = outer
            .parent()
            .filter(|parent| parent.is(NodeKind::Blockquote))
        {
            outer = parent;
        }
        if !outer
            .parent()
            .is_some_and(|parent| parent.is(NodeKind::Document))
        {
            continue;
        }
        let from = line_start(text, outer.from() as usize);
        if !result.iter().any(|model| model.from == from) {
            result.push(CalloutModel {
                from,
                to: outer.to() as usize,
            });
        }
    }
    result
}

/// One callout inside a model, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalloutBlock {
    /// The callout's blockquote.
    pub from: usize,
    pub to: usize,
    pub header: CalloutHeader,
    /// Nesting among the model's blockquotes (0 for the outermost).
    pub depth: usize,
    /// The title's inline Markdown: the rest of the header line, without
    /// trailing whitespace. `None` means use `header.title`.
    pub title: Option<(usize, usize)>,
    /// Where the body starts: the line after the header, if the quote
    /// continues. The body is the quote's content from there to `to`, minus
    /// quote markers.
    pub body_from: Option<usize>,
}

/// The callouts to draw in a model, outermost first: every blockquote in
/// it whose first line has a header.
///
/// Simplification of `remarkCallouts`, which splits the first mdast
/// paragraph's phrasing content: an inline element that spans the header
/// line's end goes wholly into the title there, while here the title always
/// ends at the line end. Detection follows the editor (`>` plus at most one
/// space before `[!`), which is what decides whether the widget appears.
pub fn callout_blocks(text: &str, tree: &Tree, model: CalloutModel) -> Vec<CalloutBlock> {
    let mut blocks = Vec::new();
    // Pre-order from the top-level block reaching the callout, skipping
    // subtrees outside it: the editor asks for each callout, and walking
    // the whole tree each time was quadratic in a note of many callouts
    // (October 20, 2026). Pre-order starts never decrease, so the walk ends
    // at the first node starting past the callout.
    let raw = tree.raw();
    let top = tree.top_level();
    let first = top.partition_point(|&i| (raw[i as usize].to as usize) < model.from);
    let mut index = top.get(first).map_or(raw.len(), |&i| i as usize);
    while index < raw.len() {
        let entry = raw[index];
        if entry.from as usize > model.to {
            break;
        }
        if (entry.to as usize) < model.from {
            index = (entry.end as usize).max(index + 1);
            continue;
        }
        let node = tree.node(index as u32);
        index += 1;
        if !node.is(NodeKind::Blockquote)
            || (node.from() as usize) < model.from
            || node.to() as usize > model.to
        {
            continue;
        }
        let Some((header, start)) = quote_header(text, node) else {
            continue;
        };
        let title_from = start + header.length;
        let end = line_end(text, title_from).min(node.to() as usize);
        let title_text = js_trim_end(&text[title_from..end]);
        let title = (!title_text.is_empty()).then(|| (title_from, title_from + title_text.len()));
        let next_line = line_end(text, title_from) + 1;
        let body_from = (next_line < node.to() as usize).then_some(next_line);
        let depth = node
            .ancestors()
            .filter(|a| a.is(NodeKind::Blockquote))
            .count();
        blocks.push(CalloutBlock {
            from: node.from() as usize,
            to: node.to() as usize,
            header,
            depth,
            title,
            body_from,
        });
    }
    blocks
}

/// The `separate` transaction filter: typing on the empty line right under
/// a callout would join the callout's last paragraph (a lazy
/// continuation). Returns the position (in the document after the typing)
/// to insert a `"\n"` at, as a sequential change, so the text starts its
/// own paragraph with the empty line kept between them.
///
/// `text`/`tree` are the document before the edit; `changes` its
/// `(from, to, inserted text)` list. Applies only to one insertion of text
/// that doesn't start with whitespace or `>` (typing `>` continues the
/// callout on purpose). The caller checks the `input` user event.
pub fn callout_paragraph_break(
    text: &str,
    tree: &Tree,
    changes: &[(usize, usize, &str)],
) -> Option<usize> {
    let &[(from, to, inserted)] = changes else {
        return None;
    };
    if from != to
        || inserted.is_empty()
        || inserted.starts_with(|c: char| is_js_space(c) || c == '>')
    {
        return None;
    }
    let at = from;
    let start = line_start(text, at);
    if line_end(text, at) != start || start == 0 {
        return None;
    }
    let previous_start = line_start(text, start - 1);
    let previous = &text[previous_start..start - 1];
    let spaces = previous.len() - previous.trim_start_matches(' ').len();
    if spaces > 3 || !previous[spaces..].starts_with('>') {
        return None;
    }
    callout_models(text, tree)
        .iter()
        .any(|model| model.to == start - 1)
        .then_some(at)
}
