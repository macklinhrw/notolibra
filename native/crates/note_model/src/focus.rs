//! Bullet focus ("zooming" into a heading section or list item).
//!
//! - Targets and the breadcrumb chain: `src/notes/focus.ts`.
//! - The editor state, hidden ranges, the edit boundary and selection clamp:
//!   the pure parts of `src/editor/focus.ts`.
//! - `baseDepth` (list depth hidden by focus): `src/editor/live-preview.ts`.

use markdown::{Node, NodeKind, Tree};

use crate::Scope;
use crate::changes::{Change, DocChange, map_pos};
use crate::text::{heading_label, heading_level, is_js_space, js_trim, line_end, line_start};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FocusKind {
    Heading,
    List,
}

/// Something the editor can focus (`FocusTarget`). Ranges are source
/// offsets, so edits and links keep their original positions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusTarget {
    /// The heading's start, or the list item's marker.
    pub anchor: usize,
    /// The first visible position: the heading's start, or the start of the
    /// item's first line (including indentation).
    pub from: usize,
    /// The end of the section or item. A heading section stops before the
    /// newline that ends it.
    pub to: usize,
    /// Breadcrumb text: the heading or the item's first block, or
    /// "Empty bullet".
    pub label: String,
    pub kind: FocusKind,
}

impl FocusTarget {
    pub fn scope(&self) -> Scope {
        Scope::new(self.from, self.to)
    }
}

/// `focusTargets(content, tree)`: every heading section and list item, in
/// document order (code, HTML blocks and tables skipped).
pub fn focus_targets(text: &str, tree: &Tree) -> Vec<FocusTarget> {
    let mut targets = Vec::new();
    visit(text, tree.root(), &mut targets);
    targets
}

fn visit(text: &str, parent: Node<'_>, targets: &mut Vec<FocusTarget>) {
    for node in parent.children() {
        if matches!(
            node.kind(),
            NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::HTMLBlock | NodeKind::Table
        ) {
            continue;
        }
        let level = heading_level(node.kind());
        if level > 0 {
            let mut next = node.next_sibling();
            while let Some(sibling) = next {
                let other = heading_level(sibling.kind());
                if other != 0 && other <= level {
                    break;
                }
                next = sibling.next_sibling();
            }
            let end = next.map_or(parent.to(), |n| n.from()) as usize;
            let to = if end < text.len() && text.as_bytes()[end - 1] == b'\n' {
                end - 1
            } else {
                end
            };
            targets.push(FocusTarget {
                anchor: node.from() as usize,
                from: node.from() as usize,
                to,
                kind: FocusKind::Heading,
                label: heading_label(&text[node.from() as usize..node.to() as usize]),
            });
        }
        if node.is(NodeKind::ListItem) {
            let marker = node.child(NodeKind::ListMark);
            // No fallback to the first child here, unlike folding.ts.
            let first = marker.and_then(|m| m.next_sibling());
            let start = marker.map_or(node.from(), |m| m.to()) as usize;
            let end = first.map_or(node.to(), |n| n.to()) as usize;
            let label = item_label(&text[start..end]);
            targets.push(FocusTarget {
                anchor: marker.map_or(node.from(), |m| m.from()) as usize,
                from: line_start(text, node.from() as usize),
                to: node.to() as usize,
                kind: FocusKind::List,
                label: if label.is_empty() {
                    "Empty bullet".to_string()
                } else {
                    label
                },
            });
        }
        if matches!(
            node.kind(),
            NodeKind::Document
                | NodeKind::BulletList
                | NodeKind::OrderedList
                | NodeKind::Blockquote
                | NodeKind::ListItem
        ) {
            visit(text, node, targets);
        }
    }
}

/// `.replace(/^\s*(?:\[[ xX]\]\s*)?/, '').trim()`.
fn item_label(source: &str) -> String {
    let rest = source.trim_start_matches(is_js_space);
    let rest = match rest.as_bytes() {
        [b'[', b' ' | b'x' | b'X', b']', ..] => rest[3..].trim_start_matches(is_js_space),
        _ => rest,
    };
    js_trim(rest).to_string()
}

/// `focusChain(targets, target)`: the breadcrumbs, outermost first, ending
/// with `target` itself: every target whose range contains it.
pub fn focus_chain(targets: &[FocusTarget], target: &FocusTarget) -> Vec<FocusTarget> {
    let mut chain: Vec<FocusTarget> = targets
        .iter()
        .filter(|item| item.from <= target.from && item.to >= target.to)
        .cloned()
        .collect();
    chain.sort_by(|a, b| a.anchor.cmp(&b.anchor).then(b.to.cmp(&a.to)));
    chain
}

/// The target to focus for a position (`focusEditor`, and the note menu's
/// "Focus bullet"/"Focus section"): the innermost target with
/// `anchor <= position <= to`.
pub fn focus_target_at(targets: &[FocusTarget], position: usize) -> Option<&FocusTarget> {
    targets
        .iter()
        .rfind(|item| item.anchor <= position && item.to >= position)
}

/// `baseDepth` in live-preview.ts: the list levels above the focused item,
/// which focus hides, so the focused item draws at depth 0.
pub fn base_depth(chain: &[FocusTarget], target: Option<&FocusTarget>) -> usize {
    chain
        .iter()
        .filter(|item| {
            item.kind == FocusKind::List && Some(item.anchor) != target.map(|t| t.anchor)
        })
        .count()
}

/// `outsideFocus`: whether `from..to` lies wholly before or after the focus.
pub fn outside_focus(focus: Option<Scope>, from: usize, to: usize) -> bool {
    focus.is_some_and(|target| to <= target.from || from >= target.to)
}

/// The ranges focus hides (`valueFor`'s block replacements, atomic for the
/// caret): `0..from` when the target doesn't start the document, and
/// everything after the newline ending the target's last line. That newline
/// stays visible so an end-of-line caret resolves in the line itself.
pub fn focus_hidden_ranges(text: &str, target: &FocusTarget) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    if target.from > 0 {
        ranges.push((0, target.from));
    }
    let suffix = line_end(text, target.to) + 1;
    if suffix < text.len() {
        ranges.push((suffix, text.len()));
    }
    ranges
}

/// `focusBoundary`, edits: a typing or deleting transaction (`input*` /
/// `delete*` user events) that changes anything outside the focused target
/// is dropped. `changed` are the old-document ranges (`iterChangedRanges`).
/// Other edits (external updates, undo) always apply.
pub fn focus_allows_edit(target: Scope, changed: impl IntoIterator<Item = (usize, usize)>) -> bool {
    !changed
        .into_iter()
        .any(|(from, to)| from < target.from || to > target.to)
}

/// `focusBoundary`, selections: the focus bounds after `changes`
/// (`mapPos(from, -1)`, `mapPos(to, 1)`), to clamp selection ends into.
pub fn focus_bounds_after(target: Scope, changes: &[Change]) -> Scope {
    Scope::new(
        map_pos(target.from, changes, -1),
        map_pos(target.to, changes, 1),
    )
}

/// Clamps a selection end into `bounds`.
pub fn clamp_to_focus(bounds: Scope, pos: usize) -> usize {
    pos.clamp(bounds.from, bounds.to.max(bounds.from))
}

/// What a transaction did, as far as focus cares.
#[derive(Clone, Copy, Default)]
pub struct FocusTransaction<'a> {
    pub doc: Option<DocChange<'a>>,
    /// The last `setFocus` effect: `Some(Some(anchor))` focuses,
    /// `Some(None)` returns to the full note.
    pub set_focus: Option<Option<usize>>,
    /// The new selection's heads, when the transaction set a selection.
    pub selection: Option<&'a [usize]>,
}

/// The editor's focus state (`focusState`): the target and its breadcrumbs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusState {
    target: Option<FocusTarget>,
    chain: Vec<FocusTarget>,
}

impl FocusState {
    /// `valueFor(state, anchor)`: focuses the target whose anchor is exactly
    /// `anchor`, or nothing when there is none.
    pub fn new(text: &str, tree: &Tree, anchor: Option<usize>) -> FocusState {
        let Some(anchor) = anchor else {
            return FocusState::default();
        };
        let targets = focus_targets(text, tree);
        match targets.iter().find(|target| target.anchor == anchor) {
            Some(target) => FocusState {
                chain: focus_chain(&targets, target),
                target: Some(target.clone()),
            },
            None => FocusState::default(),
        }
    }

    /// `focusEditor(view, position)`: focuses the innermost target at
    /// `position`. Returns the caret position to select (the anchor) when a
    /// target was found; the caller dispatches that selection with the
    /// `setFocus` effect and scrolls it into view.
    pub fn focus_at(
        text: &str,
        tree: &Tree,
        position: Option<usize>,
    ) -> (FocusState, Option<usize>) {
        let Some(position) = position else {
            return (FocusState::default(), None);
        };
        let targets = focus_targets(text, tree);
        match focus_target_at(&targets, position) {
            Some(target) => (
                FocusState {
                    chain: focus_chain(&targets, target),
                    target: Some(target.clone()),
                },
                Some(target.anchor),
            ),
            None => (FocusState::default(), None),
        }
    }

    pub fn target(&self) -> Option<&FocusTarget> {
        self.target.as_ref()
    }

    /// Breadcrumbs, outermost first, ending with the target.
    pub fn chain(&self) -> &[FocusTarget] {
        &self.chain
    }

    /// The focused range, for `FoldState::view`, `FoldState::hidden` and
    /// `outside_focus`.
    pub fn scope(&self) -> Option<Scope> {
        self.target.as_ref().map(FocusTarget::scope)
    }

    /// The list depth live preview subtracts (`PreviewInput`'s base depth).
    pub fn base_depth(&self) -> usize {
        base_depth(&self.chain, self.target.as_ref())
    }

    /// The ranges to hide; empty when nothing is focused.
    pub fn hidden_ranges(&self, text: &str) -> Vec<(usize, usize)> {
        self.target
            .as_ref()
            .map(|target| focus_hidden_ranges(text, target))
            .unwrap_or_default()
    }

    /// `update(value, tr)`: maps the anchor through edits (`mapPos(anchor, 1)`),
    /// applies `setFocus`, and re-resolves the target. Focus ends when the
    /// anchor no longer names a target, or when an edit with an explicit
    /// selection puts a head outside the target (creating a sibling, or
    /// removing the root's structure). Returns whether anything changed.
    pub fn update(&mut self, text: &str, tree: &Tree, tr: &FocusTransaction<'_>) -> bool {
        let current = self.target.as_ref().map(|target| target.anchor);
        let mut anchor = current;
        if let (Some(doc), Some(pos)) = (tr.doc, anchor) {
            anchor = Some(map_pos(pos, doc.changes, 1));
        }
        if let Some(value) = tr.set_focus {
            anchor = value;
        }
        if (anchor.is_none() && current.is_none()) || (tr.doc.is_none() && anchor == current) {
            return false;
        }
        let mut next = FocusState::new(text, tree, anchor);
        if tr.doc.is_some()
            && let (Some(heads), Some(target)) = (tr.selection, next.target.as_ref())
            && heads
                .iter()
                .any(|&head| head < target.from || head > target.to)
        {
            next = FocusState::default();
        }
        let changed = next != *self;
        *self = next;
        changed
    }
}
