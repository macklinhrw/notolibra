//! Heading and list folding.
//!
//! - Regions, levels and collapse-till: `src/notes/folding.ts`.
//! - Editor fold state (mapping through edits, the rules that clear folds,
//!   chevrons and placeholders, `toggleFold`, `hiddenByFold`):
//!   `src/editor/folding.tsx`.
//! - The fold menu's "Collapse children" / "Expand children" / "Collapse
//!   all": `src/components/NoteDocument.tsx`.
//! - Guide clicks: `foldGuideAt` in `src/editor/fold-guide.ts`.
//!
//! Collapsed folds are identified by their region's `anchor` (the heading's
//! start or the list item's visible marker), so they survive reparsing.

use markdown::{Node, NodeKind, Tree};

use crate::Scope;
use crate::changes::{DocChange, map_pos};
use crate::text::{heading_label, heading_level, is_js_space, js_trim};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoldKind {
    Heading,
    List,
}

/// A foldable heading section or list item (`FoldRegion`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldRegion {
    /// Where the chevron sits and what names the fold: a heading's start, or
    /// a list item's `ListMark` (after any indentation live preview hides).
    pub anchor: usize,
    /// The hidden range: after the heading line or the item's first block,
    /// up to the end of its content (trailing whitespace trimmed).
    pub from: usize,
    pub to: usize,
    pub kind: FoldKind,
    /// The heading text or the item's first line, without markers.
    pub label: String,
    /// List nesting depth (0 for headings and top-level items).
    pub depth: usize,
}

impl FoldRegion {
    pub fn scope(&self) -> Scope {
        Scope::new(self.from, self.to)
    }
}

/// `foldRegions(content, tree)`: every foldable heading and list item,
/// sorted by anchor (outer first at equal anchors).
///
/// Code blocks, HTML blocks and tables are skipped with their contents.
/// Headings fold to the next heading of the same or a higher rank within the
/// same parent; list items fold everything after their first block.
pub fn fold_regions(text: &str, tree: &Tree) -> Vec<FoldRegion> {
    let mut regions = Vec::new();
    visit(text, tree.root(), 0, &mut regions);
    // Stable, like `Array.prototype.sort`.
    regions.sort_by(|a, b| a.anchor.cmp(&b.anchor).then(b.to.cmp(&a.to)));
    regions
}

/// Trims trailing whitespace back from `limit`, then moves forward over
/// spaces and tabs again so the last content line stays whole: an empty
/// bullet's widget includes its trailing separator, and cutting through it
/// would leave the bullet visible.
fn trim_end(text: &str, limit: usize) -> usize {
    let trimmed = text[..limit].trim_end_matches(is_js_space).len();
    let forward =
        text[trimmed..limit].len() - text[trimmed..limit].trim_start_matches([' ', '\t']).len();
    trimmed + forward
}

fn visit(text: &str, parent: Node<'_>, depth: usize, regions: &mut Vec<FoldRegion>) {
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
            let to = trim_end(text, next.map_or(parent.to(), |n| n.from()) as usize);
            if to > node.to() as usize {
                regions.push(FoldRegion {
                    anchor: node.from() as usize,
                    from: node.to() as usize,
                    to,
                    kind: FoldKind::Heading,
                    depth: 0,
                    label: heading_label(&text[node.from() as usize..node.to() as usize]),
                });
            }
        }
        if node.is(NodeKind::ListItem) {
            let marker = node.child(NodeKind::ListMark);
            let first = marker
                .and_then(|m| m.next_sibling())
                .or_else(|| node.first_child());
            // ListItem.from can include indentation that live preview hides.
            // Controls and hierarchy guides share the visible marker's anchor.
            let anchor = marker.map_or(node.from(), |m| m.from()) as usize;
            if let Some(first) = first
                && first.next_sibling().is_some()
            {
                regions.push(FoldRegion {
                    anchor,
                    from: first.to() as usize,
                    to: trim_end(text, node.to() as usize),
                    kind: FoldKind::List,
                    depth,
                    label: list_label(&text[node.from() as usize..first.to() as usize]),
                });
            }
            visit(text, node, depth + 1, regions);
        } else if matches!(
            node.kind(),
            NodeKind::Document
                | NodeKind::BulletList
                | NodeKind::OrderedList
                | NodeKind::Blockquote
        ) {
            visit(text, node, depth, regions);
        }
    }
}

/// `.replace(/^\s*(?:[-+*]|\d+[.)])\s+(?:\[[ xX]\]\s*)?/, '').trim()`.
fn list_label(source: &str) -> String {
    let strip = || -> Option<&str> {
        let rest = source.trim_start_matches(is_js_space);
        let rest = if let Some(rest) = rest.strip_prefix(['-', '+', '*']) {
            rest
        } else {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            if digits == 0 {
                return None;
            }
            rest[digits..].strip_prefix(['.', ')'])?
        };
        let after = rest.trim_start_matches(is_js_space);
        if after.len() == rest.len() {
            return None;
        }
        // `\s+` is greedy but may give back what `(?:\[[ xX]\]\s*)?` needs;
        // the box itself is not whitespace, so greedy is equivalent here.
        let after = match after.as_bytes() {
            [b'[', b' ' | b'x' | b'X', b']', ..] => after[3..].trim_start_matches(is_js_space),
            _ => after,
        };
        Some(after)
    };
    js_trim(strip().unwrap_or(source)).to_string()
}

/// `outerFolds`: the collapsed regions not inside another collapsed region,
/// i.e. the ranges actually replaced by placeholders.
pub fn outer_folds<'a>(regions: &'a [FoldRegion], collapsed: &[usize]) -> Vec<&'a FoldRegion> {
    let mut result: Vec<&FoldRegion> = Vec::new();
    for region in regions {
        if collapsed.contains(&region.anchor)
            && !result
                .iter()
                .any(|parent| region.from >= parent.from && region.to <= parent.to)
        {
            result.push(region);
        }
    }
    result
}

/// A region with its visible depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldLevel<'a> {
    pub region: &'a FoldRegion,
    /// 1 for an outermost region, +1 per enclosing region.
    pub level: usize,
}

fn in_scope(region: &FoldRegion, scope: Option<Scope>) -> bool {
    scope.is_none_or(|scope| region.anchor >= scope.from && region.to <= scope.to)
}

/// `foldLevels`: counts actual enclosing sections and items, so skipped
/// heading ranks (`#` then `###`) don't skip levels. With a scope (the
/// focused branch), only regions inside it count.
pub fn fold_levels(regions: &[FoldRegion], scope: Option<Scope>) -> Vec<FoldLevel<'_>> {
    let mut stack: Vec<&FoldRegion> = Vec::new();
    regions
        .iter()
        .filter(|region| in_scope(region, scope))
        .map(|region| {
            while let Some(top) = stack.last() {
                if region.anchor > top.from && region.to <= top.to {
                    break;
                }
                stack.pop();
            }
            let level = stack.len() + 1;
            stack.push(region);
            FoldLevel { region, level }
        })
        .collect()
}

/// `collapseTill(regions, levels, collapsed, scope)`: collapses every region
/// at `levels` or deeper within the scope, replacing earlier folds in the
/// scope and keeping folds outside it (those first, in their old order).
pub fn collapse_till(
    regions: &[FoldRegion],
    levels: usize,
    collapsed: &[usize],
    scope: Option<Scope>,
) -> Vec<usize> {
    let entries = fold_levels(regions, scope);
    let mut result: Vec<usize> = collapsed
        .iter()
        .copied()
        .filter(|anchor| !entries.iter().any(|entry| entry.region.anchor == *anchor))
        .collect();
    result.extend(
        entries
            .iter()
            .filter(|entry| entry.level >= levels)
            .map(|entry| entry.region.anchor),
    );
    result
}

/// `foldLevelAt`: the visible level of the item or heading at `anchor`,
/// including leaf bullets, which have a level but no region of their own.
pub fn fold_level_at(regions: &[FoldRegion], anchor: usize, scope: Option<Scope>) -> usize {
    1 + fold_levels(regions, scope)
        .iter()
        .filter(|entry| entry.region.from < anchor && entry.region.to >= anchor)
        .count()
}

/// The "Collapse till" dialog's maximum: `Math.max(1, ...levels + 1)`.
pub fn collapse_till_max(regions: &[FoldRegion], scope: Option<Scope>) -> usize {
    fold_levels(regions, scope)
        .iter()
        .map(|entry| entry.level + 1)
        .max()
        .unwrap_or(1)
        .max(1)
}

/// The fold menu's "Collapse children" on `target` (a focus target's
/// `from..to`): `collapseTill(regions, 1, collapsed, target)`. Quirk: the
/// scope includes the item's own region when its anchor is at or after
/// `target.from`, so the item itself collapses too.
pub fn collapse_children(regions: &[FoldRegion], collapsed: &[usize], target: Scope) -> Vec<usize> {
    collapse_till(regions, 1, collapsed, Some(target))
}

/// "Collapse children" is offered only for a target that has a region.
pub fn can_collapse_children(regions: &[FoldRegion], anchor: usize) -> bool {
    regions.iter().any(|region| region.anchor == anchor)
}

/// The fold menu's "Expand children": drops folds anchored in
/// `anchor..=to` (a focus target's anchor and end).
pub fn expand_children(collapsed: &[usize], anchor: usize, to: usize) -> Vec<usize> {
    collapsed
        .iter()
        .copied()
        .filter(|&pos| pos < anchor || pos > to)
        .collect()
}

/// "Expand children" is offered only when something in `anchor..=to` is folded.
pub fn can_expand_children(collapsed: &[usize], anchor: usize, to: usize) -> bool {
    collapsed.iter().any(|&pos| pos >= anchor && pos <= to)
}

/// "Collapse all": every region's anchor.
pub fn collapse_all(regions: &[FoldRegion]) -> Vec<usize> {
    regions.iter().map(|region| region.anchor).collect()
}

/// An effect on the fold state, as dispatched in a transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FoldEffect {
    /// `setFolds`: replace the collapsed anchors (unknown anchors drop).
    SetFolds(Vec<usize>),
    /// `revealFoldPosition`: unfold whatever hides this position.
    RevealPosition(usize),
    /// `setFocus` from bullet focus: `Some(anchor)` unfolds the regions that
    /// contain the focused anchor; `None` changes nothing here.
    SetFocus(Option<usize>),
}

/// What a transaction did, as far as folding cares.
#[derive(Clone, Copy, Default)]
pub struct FoldTransaction<'a> {
    /// `tr.docChanged`, with the changes and the new document.
    pub doc: Option<DocChange<'a>>,
    pub effects: &'a [FoldEffect],
    /// `tr.selection`: the new selection's heads, when the transaction set a
    /// selection explicitly (navigation, clicks, commands).
    pub selection: Option<&'a [usize]>,
}

/// A chevron at a region's anchor (`FoldControl`, `side: -1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldControl<'a> {
    pub region: &'a FoldRegion,
    pub collapsed: bool,
}

impl FoldControl<'_> {
    /// `aria-label`: "Expand …" or "Collapse …" with the region's label.
    pub fn label(&self) -> String {
        format!(
            "{} {}",
            if self.collapsed { "Expand" } else { "Collapse" },
            self.region.label
        )
    }
}

/// The fold decorations (`decorations()` in folding.tsx).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldView<'a> {
    /// Ranges replaced by a "…" placeholder button that expands the region.
    /// They are atomic for the caret.
    pub placeholders: Vec<&'a FoldRegion>,
    /// Chevrons, except for regions inside a hidden range.
    pub controls: Vec<FoldControl<'a>>,
}

/// The editor's fold state (`foldingState`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldState {
    regions: Vec<FoldRegion>,
    collapsed: Vec<usize>,
}

impl FoldState {
    /// `create`: the document's regions, nothing collapsed.
    pub fn new(text: &str, tree: &Tree) -> FoldState {
        FoldState {
            regions: fold_regions(text, tree),
            collapsed: Vec::new(),
        }
    }

    pub fn regions(&self) -> &[FoldRegion] {
        &self.regions
    }

    /// Collapsed anchors, in the order they were collapsed.
    pub fn collapsed(&self) -> &[usize] {
        &self.collapsed
    }

    pub fn is_collapsed(&self, anchor: usize) -> bool {
        self.collapsed.contains(&anchor)
    }

    pub fn region(&self, anchor: usize) -> Option<&FoldRegion> {
        self.regions.iter().find(|region| region.anchor == anchor)
    }

    fn known(&self, anchor: usize) -> bool {
        self.regions.iter().any(|region| region.anchor == anchor)
    }

    /// `update(value, tr)`. Returns whether the state changed. In order:
    ///
    /// 1. A document change recomputes the regions and maps collapsed anchors
    ///    through the edit (`mapPos(pos, 1)`), dropping those that no longer
    ///    name a region.
    /// 2. Effects, in order: `SetFocus(Some(a))` unfolds regions with
    ///    `anchor <= a <= to`; `SetFolds` replaces the list; `RevealPosition(p)`
    ///    unfolds regions with `from < p <= to`.
    /// 3. Unless a `SetFolds` effect is present, an explicit selection
    ///    unfolds every region hiding a head (`from < head <= to`), so the
    ///    insertion point is never hidden.
    pub fn update(&mut self, tr: &FoldTransaction<'_>) -> bool {
        let before = self.collapsed.clone();
        let mut regions_changed = false;
        if let Some(doc) = tr.doc {
            self.regions = fold_regions(doc.text, doc.tree);
            regions_changed = true;
            if !self.collapsed.is_empty() {
                let mapped: Vec<usize> = self
                    .collapsed
                    .iter()
                    .map(|&pos| map_pos(pos, doc.changes, 1))
                    .collect();
                self.collapsed = mapped.into_iter().filter(|&pos| self.known(pos)).collect();
            }
        }
        for effect in tr.effects {
            match effect {
                FoldEffect::SetFocus(Some(focus)) => {
                    let focus = *focus;
                    let regions = &self.regions;
                    self.collapsed.retain(|&pos| {
                        !regions
                            .iter()
                            .any(|r| r.anchor == pos && focus >= r.anchor && focus <= r.to)
                    });
                }
                FoldEffect::SetFocus(None) => {}
                FoldEffect::SetFolds(anchors) => {
                    self.collapsed = anchors
                        .iter()
                        .copied()
                        .filter(|&pos| self.known(pos))
                        .collect();
                }
                FoldEffect::RevealPosition(at) => {
                    let at = *at;
                    let regions = &self.regions;
                    self.collapsed.retain(|&pos| {
                        !regions
                            .iter()
                            .any(|r| r.anchor == pos && at > r.from && at <= r.to)
                    });
                }
            }
        }
        if !self.collapsed.is_empty()
            && let Some(heads) = tr.selection
            && !tr
                .effects
                .iter()
                .any(|effect| matches!(effect, FoldEffect::SetFolds(_)))
        {
            let regions = &self.regions;
            self.collapsed.retain(|&pos| {
                !regions.iter().any(|r| {
                    r.anchor == pos && heads.iter().any(|&head| head > r.from && head <= r.to)
                })
            });
        }
        regions_changed || self.collapsed != before
    }

    /// `toggleFold(view, anchor)`: flips the fold at `anchor`. When a
    /// selection range (`(from, to)`) overlaps the region, returns the caret
    /// position the editor must move to (`region.from`, the end of the
    /// visible line), dispatched in the same transaction as the fold.
    pub fn toggle(&mut self, anchor: usize, selection: &[(usize, usize)]) -> Option<usize> {
        let mut collapsed = self.collapsed.clone();
        if collapsed.contains(&anchor) {
            collapsed.retain(|&pos| pos != anchor);
        } else {
            collapsed.push(anchor);
        }
        let caret = self.region(anchor).and_then(|region| {
            selection
                .iter()
                .any(|&(from, to)| from <= region.to && to > region.from)
                .then_some(region.from)
        });
        // setFolds filters unknown anchors; the selection rule is skipped.
        self.collapsed = collapsed
            .into_iter()
            .filter(|&pos| self.known(pos))
            .collect();
        caret
    }

    /// Chevrons and placeholders. With bullet focus, only regions inside the
    /// focused target count (`region.anchor >= focus.from && region.to <= focus.to`).
    pub fn view(&self, focus: Option<Scope>) -> FoldView<'_> {
        let regions: Vec<&FoldRegion> = self
            .regions
            .iter()
            .filter(|region| in_scope(region, focus))
            .collect();
        let mut placeholders: Vec<&FoldRegion> = Vec::new();
        for region in &regions {
            if self.collapsed.contains(&region.anchor)
                && !placeholders
                    .iter()
                    .any(|parent| region.from >= parent.from && region.to <= parent.to)
            {
                placeholders.push(region);
            }
        }
        let controls = regions
            .iter()
            .filter(|region| {
                !placeholders
                    .iter()
                    .any(|parent| region.anchor > parent.from && region.anchor <= parent.to)
            })
            .map(|region| FoldControl {
                region,
                collapsed: self.collapsed.contains(&region.anchor),
            })
            .collect();
        FoldView {
            placeholders,
            controls,
        }
    }

    /// Every collapsed region's `(from, to)`, in document order: the
    /// `collapsed_folds` hook for `editor_core::CommandContext` (list
    /// commands read `regions.find(collapsed && anchor in (from, to])`).
    pub fn collapsed_ranges(&self) -> Vec<(usize, usize)> {
        self.regions
            .iter()
            .filter(|region| self.collapsed.contains(&region.anchor))
            .map(|region| (region.from, region.to))
            .collect()
    }

    /// `hiddenByFold(state, from, to)`: whether `from..to` is out of view,
    /// either outside the focused target (`outsideFocus`) or inside a
    /// collapsed region (with focus, only regions anchored in the focus).
    /// Block widgets (tables, callouts, math) skip rendering when hidden.
    pub fn hidden(&self, focus: Option<Scope>, from: usize, to: usize) -> bool {
        if crate::focus::outside_focus(focus, from, to) {
            return true;
        }
        !self.collapsed.is_empty()
            && self.regions.iter().any(|region| {
                self.collapsed.contains(&region.anchor)
                    && focus.is_none_or(|focus| region.anchor >= focus.from)
                    && from >= region.from
                    && to <= region.to
            })
    }
}

/// `foldGuideAt`: the list region whose guide a click at `x` (relative to
/// the line's left edge) hits. `guides` are the line's `(anchor, x)` guide
/// axes, as live preview paints them (`live_preview::Guide`); the first axis
/// within 5px wins. The caller excludes clicks on buttons, links and inputs,
/// then toggles the returned region (`toggleFold`) on a primary press.
pub fn fold_guide_at(
    guides: impl IntoIterator<Item = (usize, f32)>,
    x: f32,
    regions: &[FoldRegion],
) -> Option<&FoldRegion> {
    let (anchor, _) = guides
        .into_iter()
        .find(|&(_, offset)| (x - offset).abs() <= 5.0)?;
    regions
        .iter()
        .find(|region| region.anchor == anchor && region.kind == FoldKind::List)
}
