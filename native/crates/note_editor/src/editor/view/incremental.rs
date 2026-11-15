//! Keeping the note's derived state current by redoing only what a change
//! can reach (October 20, 2026; `docs/native-editor.md` → Incremental
//! refresh).
//!
//! Each line's decorations come from the top-level block holding it, the
//! selection there, and a few things about the whole note
//! (`live_preview::DocContext`, the hidden ranges of folds and bullet
//! focus). So after a change:
//! - the edited lines are widened to whole blocks of the old and the new
//!   tree until both agree (`live_preview::block_lines`), and the lines the
//!   selection left or reached are added, with any reminder line whose
//!   fence state changed;
//! - only those lines go through the pipeline ([`NoteEditor::decorate_lines`],
//!   the same one a full refresh runs on every line), are spliced in, and
//!   are laid out again; lines after the edit move by its length;
//! - lines whose embeds loaded, or that embed a block of this note, have
//!   their embeds given again;
//! - anything about the whole note changing (settings, folds, focus, the
//!   frontmatter or link definitions, Reading view, chat chips) decorates
//!   every line, as before.
//!
//! `NOTOLIBRA_EDITOR_VERIFY=1` checks every partial refresh against a full
//! one and logs the first difference.

use super::*;
use live_preview::DocContext;

/// How the text's lines changed with an edit: lines `old` of the old text
/// became lines `new` of the new one (they start at the same line), and the
/// lines after them moved by `delta` bytes.
#[derive(Clone, Debug)]
pub(super) struct LineSplice {
    pub old: Range<usize>,
    pub new: Range<usize>,
    pub edit: markdown::Edit,
}

impl LineSplice {
    pub fn delta(&self) -> i64 {
        self.edit.new_to as i64 - self.edit.old_to as i64
    }

    /// Old line `range` as lines of the new text.
    fn to_new(&self, range: &Range<usize>) -> Range<usize> {
        map_range(range, &self.old, &self.new)
    }

    /// New line `range` as lines of the old text.
    fn to_old(&self, range: &Range<usize>) -> Range<usize> {
        map_range(range, &self.new, &self.old)
    }

    /// An old position in the new text (inside the edit: its start).
    fn position(&self, pos: u32) -> u32 {
        let pos = pos as usize;
        if pos <= self.edit.from {
            pos as u32
        } else if pos >= self.edit.old_to {
            (pos as i64 + self.delta()) as u32
        } else {
            self.edit.from as u32
        }
    }
}

/// `range` of lines on the side where lines `from` became `to`, as lines
/// of the other side: lines before stay, lines after move, and lines in
/// `from` widen to all of `to`.
fn map_range(range: &Range<usize>, from: &Range<usize>, to: &Range<usize>) -> Range<usize> {
    let start = if range.start < from.start {
        range.start
    } else if range.start >= from.end {
        range.start - from.end + to.end
    } else {
        to.start
    };
    let end = if range.end <= from.start {
        range.end
    } else if range.end > from.end {
        range.end - from.end + to.end
    } else {
        to.end
    };
    start..end.max(start)
}

fn union(a: &Range<usize>, b: &Range<usize>) -> Range<usize> {
    a.start.min(b.start)..a.end.max(b.end)
}

/// The new text's lines from the old text's `old` lines and `edit`, which
/// made `text`; only the lines the edit touched are scanned.
pub(super) fn splice_lines(old: &[Range<u32>], text: &str, edit: markdown::Edit) -> (Vec<Range<u32>>, LineSplice) {
    let line_of = |pos: usize| old.partition_point(|line| line.start as usize <= pos).saturating_sub(1);
    let (first, last) = (line_of(edit.from), line_of(edit.old_to));
    let delta = edit.new_to as i64 - edit.old_to as i64;
    let start = old[first].start as usize;
    // The old text from `old_to` to its line's end is the new text from
    // `new_to` on: the changed lines end where that line does, moved.
    let end = (old[last].end as i64 + delta) as usize;
    let mut lines = Vec::with_capacity(old.len() + 8);
    lines.extend_from_slice(&old[..first]);
    let mut line_start = start;
    for newline in text.as_bytes()[start..end].iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| start + i) {
        lines.push(line_start as u32..newline as u32);
        line_start = newline + 1;
    }
    lines.push(line_start as u32..end as u32);
    let new_end = lines.len();
    let moved = |pos: u32| (pos as i64 + delta) as u32;
    lines.extend(old[last + 1..].iter().map(|line| moved(line.start)..moved(line.end)));
    (lines, LineSplice { old: first..last + 1, new: first..new_end, edit })
}

/// What lines can't see from their own block but decorations depend on:
/// the ranges bullet focus and collapsed folds hide (`from`, `to`, and the
/// fold's anchor, or `u32::MAX` for focus), and bullet focus's depth and
/// anchor.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Hidden {
    ranges: Vec<(u32, u32, u32)>,
    base_depth: u32,
    focus_anchor: Option<u32>,
}

impl Hidden {
    /// These as they are after `splice`, if it left them whole: `None` when
    /// the edit reaches into one.
    fn moved(&self, splice: Option<&LineSplice>) -> Option<Hidden> {
        let Some(splice) = splice else { return Some(self.clone()) };
        let (from, to) = (splice.edit.from as u32, splice.edit.old_to as u32);
        let outside = |pos: u32| pos <= from || pos >= to;
        let mut ranges = Vec::with_capacity(self.ranges.len());
        for &(a, b, anchor) in &self.ranges {
            // The edit may touch a range's ends, not its inside.
            if a < to && b > from {
                return None;
            }
            ranges.push((splice.position(a), splice.position(b), if anchor == u32::MAX { anchor } else { splice.position(anchor) }));
        }
        if self.focus_anchor.is_some_and(|anchor| !outside(anchor)) {
            return None;
        }
        Some(Hidden { ranges, base_depth: self.base_depth, focus_anchor: self.focus_anchor.map(|a| splice.position(a)) })
    }
}

/// How refreshes went, for checks: (partial, full, verified, mismatched).
static COUNTS: [std::sync::atomic::AtomicUsize; 4] = [const { std::sync::atomic::AtomicUsize::new(0) }; 4];

fn count(which: usize) {
    COUNTS[which].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Partial and full refreshes so far, and how many partial ones were
/// verified and found different (`NOTOLIBRA_EDITOR_VERIFY`).
pub fn refresh_counts() -> (usize, usize, usize, usize) {
    let get = |i: usize| COUNTS[i].load(std::sync::atomic::Ordering::Relaxed);
    (get(0), get(1), get(2), get(3))
}

/// Whether every refresh decorates every line (`NOTOLIBRA_EDITOR_FULL_REFRESH`,
/// for comparisons).
fn full_only() -> bool {
    static FULL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FULL.get_or_init(|| std::env::var_os("NOTOLIBRA_EDITOR_FULL_REFRESH").is_some())
}

/// Whether to check each partial refresh against a full one.
fn verifying() -> bool {
    static VERIFY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VERIFY.get_or_init(|| std::env::var_os("NOTOLIBRA_EDITOR_VERIFY").is_some())
}

/// Merges overlapping and touching ranges.
fn merge(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| !r.is_empty());
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

impl NoteEditor {
    /// Brings the tree, decorations and line layouts up to date for a text
    /// column `width` wide.
    pub(super) fn refresh(&mut self, width: Pixels, focused: bool, window: &mut Window, cx: &mut Context<Self>) {
        let started = std::time::Instant::now();
        let mut marks: Vec<(&str, f64)> = Vec::new();
        let lap = |name: &'static str, marks: &mut Vec<(&str, f64)>| {
            marks.push((name, started.elapsed().as_secs_f64() * 1000.));
        };
        let version = self.model.version();
        let edit = self.model.take_edit();
        let applied = self.model.take_applied();
        let height_before = self.total_height;
        let folds_changed = self.update_folds(applied);
        let text_changed = self.parsed_version != Some(version);
        let mut splice = None;
        let mut new_lines = None;
        if text_changed {
            let _ = self.model.tree();
            let text = self.model.text();
            let old_len = self.lines.last().map(|line| line.end as usize);
            new_lines = Some(match edit {
                // The edit is from the version these lines are of.
                Some((base, edit)) if Some(base) == self.parsed_version && old_len.is_some_and(|len| len + edit.new_to == text.len() + edit.old_to) => {
                    let (lines, line_splice) = splice_lines(&self.lines, text, edit);
                    splice = Some(line_splice);
                    lines
                }
                _ => split_lines(text),
            });
            self.parsed_version = Some(version);
            lap("parse", &mut marks);
        }
        let selections = self.reveal_selections();
        let key = (version, selections.clone(), focused);
        // A load finished, the window's height (embeds' `70vh`) changed, or
        // waiting embeds came near the view.
        let content_top = px(self.column().2) + self.header_height() - self.scroll_y;
        let near = crate::editor::media::near_lines(&self.tops, content_top, self.bounds.size.height);
        let media = self.media.take_changed(f32::from(window.viewport_size().height), near.as_ref());
        let decorate = text_changed || folds_changed || media.any() || self.decorated.as_ref() != Some(&key);
        let mut relaid = false;
        if decorate {
            let (text, tree) = (self.model.text_arc(), self.model.tree_arc());
            let doc_cx = (text_changed || self.decorated_tree.is_none()).then(|| live_preview::doc_context(&text, &tree));
            let hidden = self.hidden_now();
            self.update_revealed_table();
            let lines_now = new_lines.as_deref().unwrap_or(&self.lines);
            let plan = self.plan(splice.as_ref(), lines_now, doc_cx.as_ref().unwrap_or(&self.doc_cx), &hidden, &key, media);
            if let Some(doc_cx) = doc_cx {
                self.doc_cx = doc_cx;
            }
            if let Some(lines) = new_lines {
                self.lines = lines;
            }
            let guessed = near.is_none();
            let near = near.clone().unwrap_or(0..self.lines.len().min(120));
            match plan {
                Some(dirty) if self.layout_width == width => {
                    count(0);
                    let (laid, embeds) = self.decorate_partial(splice, dirty, media, focused, width, &near, window, cx);
                    lap("decorate", &mut marks);
                    // What `finish` keeps (player numbers, the cache's use,
                    // waiting lines) changes only with lines showing embeds.
                    if embeds {
                        self.media.finish(&mut self.line_decorations, guessed, window, cx);
                    }
                    self.relayout_lines(&laid, window);
                    lap("relayout", &mut marks);
                    relaid = true;
                    if verifying() {
                        self.verify(focused, width, &near, window, cx);
                    }
                }
                _ => {
                    count(1);
                    self.decorate_full(focused, width, &near, window, cx);
                    lap("decorate", &mut marks);
                    self.media.finish(&mut self.line_decorations, guessed, window, cx);
                }
            }
            self.fold_controls_now();
            self.brackets = if self.mode == ViewMode::Reading {
                Vec::new()
            } else {
                editor_core::commands::bracket_matches(self.model.state())
                    .into_iter()
                    .flat_map(|m| {
                        std::iter::once((m.start.0 as u32..m.start.1 as u32, m.matched))
                            .chain(m.end.map(|e| (e.0 as u32..e.1 as u32, m.matched)))
                    })
                    .collect()
            };
            self.decorated_tree = Some(tree);
            self.decorated_hidden = hidden;
            self.decorated = Some(key);
            if focused != self.completion_focus {
                // Focus moved: the picker opens or closes on the next frame.
                self.completion_focus = focused;
                self.sync_completion(focused);
                cx.notify();
            }
        }
        if !relaid && (decorate || width != self.layout_width) {
            let music_before = self.music_width();
            self.layout_width = width;
            // Music is engraved as wide as the column: a step wider or
            // narrower engraves it again.
            if (self.has_music || self.media.has_scores) && self.music_width() != music_before {
                self.decorated = None;
                cx.notify();
            }
            self.relayout(window);
            lap("relayout", &mut marks);
        }
        // A compact editor's host sizes it to its content (the chat
        // composer): told now, it grows on the next frame rather than
        // drawing this text at the old height, scrolled, until something
        // else redraws it.
        if self.compact.is_some() && self.total_height != height_before {
            cx.notify();
        }
        if !marks.is_empty() {
            log::debug!("refresh {:?}", marks);
        }
        self.crumb_layout = self.layout_crumbs(width + px(12.), window);
    }

    /// What bullet focus and collapsed folds hide now ([`Hidden`]).
    fn hidden_now(&self) -> Hidden {
        let text = self.model.text();
        let mut ranges: Vec<(u32, u32, u32)> =
            self.focus.hidden_ranges(text).into_iter().map(|(from, to)| (from as u32, to as u32, u32::MAX)).collect();
        for region in &self.folds.view(self.focus.scope()).placeholders {
            ranges.push((region.from as u32, region.to as u32, region.anchor as u32));
        }
        Hidden {
            ranges,
            base_depth: self.focus.base_depth() as u32,
            focus_anchor: self.focus.target().map(|target| target.anchor as u32),
        }
    }

    /// The lines to decorate again (in the new text's lines), or `None` to
    /// decorate every line.
    fn plan(
        &self,
        splice: Option<&LineSplice>,
        lines: &[Range<u32>],
        doc_cx: &DocContext,
        hidden: &Hidden,
        key: &(u64, Vec<Sel>, bool),
        media: crate::editor::media::MediaChanges,
    ) -> Option<Vec<Range<usize>>> {
        if full_only() {
            return None;
        }
        let (old_version, old_selections, old_focused) = self.decorated.as_ref()?;
        let old_tree = self.decorated_tree.as_ref()?;
        if self.chips.is_some() || self.mode == ViewMode::Reading || media.resized || !self.laid_out_valid {
            return None;
        }
        let count = self.lines.len();
        if count == 0 || self.line_decorations.len() != count || self.layouts.len() != count {
            return None;
        }
        if doc_cx.frontmatter != self.doc_cx.frontmatter || doc_cx.references != self.doc_cx.references {
            return None;
        }
        if key.0 != *old_version && splice.is_none() {
            return None;
        }
        if self.decorated_hidden.moved(splice).as_ref() != Some(hidden) {
            return None;
        }
        let tree = self.model.tree();
        let line_of = |pos: u32| lines.partition_point(|line| line.start <= pos).saturating_sub(1);
        let blocks = |range: Range<usize>| live_preview::block_lines(tree, lines, range);
        let mut dirty = Vec::new();
        if let Some(splice) = splice {
            // Widen through blocks of both trees until they agree: a block
            // the edit changed may reach lines the edit didn't, in either.
            let (mut old, mut new) = (splice.old.clone(), splice.new.clone());
            loop {
                let old_blocks = live_preview::block_lines(old_tree, &self.lines, old.clone());
                let new_blocks = blocks(union(&new, &splice.to_new(&old_blocks)));
                let old_next = union(&old_blocks, &splice.to_old(&new_blocks));
                if old_next == old && new_blocks == new {
                    break;
                }
                (old, new) = (old_next, new_blocks);
            }
            dirty.push(new);
        }
        // What the selection revealed, and reveals now. After an edit the
        // two can't be compared by offset (the same number may be another
        // line), so both are taken whenever anything changed.
        if splice.is_some() || old_selections != &key.1 || *old_focused != key.2 {
            let moved = |pos: u32| splice.map_or(pos, |splice| splice.position(pos));
            for (from, to) in old_selections.iter().map(|s| (moved(s.from()), moved(s.to()))).chain(key.1.iter().map(|s| (s.from(), s.to()))) {
                dirty.push(blocks(line_of(from)..line_of(to) + 1));
            }
        }
        // Reminders follow a fence rule from the top of the note: a line
        // whose state changed shows its reminders differently.
        if let (Some(old), Some(new), Some(splice)) = (&self.doc_cx.reminder_lines, &doc_cx.reminder_lines, splice) {
            let text = self.model.text();
            for (index, &literal) in new.iter().enumerate() {
                if splice.new.contains(&index) {
                    continue;
                }
                let before = splice.to_old(&(index..index + 1)).start;
                if old.get(before) != Some(&literal) {
                    let line = &lines[index];
                    if text[line.start as usize..line.end as usize].contains(note_model::reminders::REMINDER_PREFIX) {
                        dirty.push(blocks(index..index + 1));
                    }
                }
            }
        }
        let dirty = merge(dirty);
        // Past half the note, decorating everything is no slower.
        let covered: usize = dirty.iter().map(|r| r.len()).sum();
        (covered * 2 <= lines.len()).then_some(dirty)
    }

    /// Decorates every line.
    fn decorate_full(&mut self, focused: bool, width: Pixels, near: &Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.media.forget_lines();
        let count = self.lines.len();
        let (split, atomic) = self.decorate_lines(0..count, focused, width, near, window, cx);
        self.atomic = atomic;
        let previous = std::mem::replace(&mut self.line_decorations, split);
        // Keep what the current layouts were made from, for comparison.
        let stale = if self.laid_out_valid { std::mem::replace(&mut self.laid_out_decorations, previous) } else { previous };
        // Freed after this frame is shown: a long note's lines take about
        // a millisecond to free (October 20, 2026).
        if !stale.is_empty() {
            cx.spawn(async move |_, _| drop(stale)).detach();
        }
    }

    /// Decorates the `dirty` lines (new lines) after `splice`, moving the
    /// rest; returns the lines to lay out again, and whether any line with
    /// embeds (before or after) was among them.
    #[allow(clippy::too_many_arguments)]
    fn decorate_partial(
        &mut self,
        splice: Option<LineSplice>,
        dirty: Vec<Range<usize>>,
        media: crate::editor::media::MediaChanges,
        focused: bool,
        width: Pixels,
        near: &Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<Range<usize>>, bool) {
        let mut stale: Vec<LineDecorations> = Vec::new();
        if let Some(splice) = &splice {
            let delta = splice.delta();
            let fresh = splice.new.clone().map(|_| LineDecorations::default());
            stale.extend(self.line_decorations.splice(splice.old.clone(), fresh));
            if delta != 0 {
                for decorations in &mut self.line_decorations[splice.new.end..] {
                    shift_line(decorations, delta);
                }
            }
            let filler = self.layouts[0].clone();
            self.layouts.splice(splice.old.clone(), splice.new.clone().map(|_| filler.clone()));
            // Atomic ranges: before the edit they stay, after it they move,
            // and across it they belong to dirty lines and come again.
            let (from, to) = (splice.edit.from as u32, splice.edit.old_to as u32);
            self.atomic.retain_mut(|range| {
                if range.end <= from && range.start < from {
                    true
                } else if range.start >= to {
                    *range = (range.start as i64 + delta) as u32..(range.end as i64 + delta) as u32;
                    true
                } else {
                    false
                }
            });
            self.media.splice_lines(&splice.old, &splice.new);
        }
        debug_assert!(splice.as_ref().is_none_or(|s| dirty.iter().any(|d| d.start <= s.new.start && d.end >= s.new.end)));
        for range in &dirty {
            let (decorations, atomic) = self.decorate_lines(range.clone(), focused, width, near, window, cx);
            let (from, to) = (self.lines[range.start].start, self.lines[range.end - 1].end);
            let first = self.atomic.partition_point(|r| r.start < from);
            let last = self.atomic.partition_point(|r| r.start <= to);
            self.atomic.splice(first..last, atomic);
            stale.extend(self.line_decorations.splice(range.clone(), decorations));
        }
        // Embeds whose content changed: loads, or a block of this note. A
        // waiting line the edit moved into view loads now, as a full refresh
        // would load it.
        let mut again: Vec<usize> = Vec::new();
        if media.loads || self.media.deferred().iter().any(|line| near.contains(line)) {
            again.extend(self.embed_lines());
        }
        if splice.is_some() {
            again.extend_from_slice(self.media.same_note());
        }
        again.retain(|line| !dirty.iter().any(|d| d.contains(line)));
        again.sort_unstable();
        again.dedup();
        let embeds = !again.is_empty()
            || stale.iter().any(has_embeds)
            || dirty.iter().any(|range| self.line_decorations[range.clone()].iter().any(has_embeds));
        let mut laid = dirty;
        if !again.is_empty() {
            let (text, tree) = (self.model.text_arc(), self.model.tree_arc());
            let viewport = f32::from(window.viewport_size().height);
            let scale = window.scale_factor();
            for range in merge(again.iter().map(|&line| line..line + 1).collect()) {
                self.media.set_score_style(crate::editor::diagram::palette(&self.theme).text, self.music_width());
                self.media.apply_lines(&text, &tree, &self.lines[range.clone()], range.start, &mut self.line_decorations[range.clone()], viewport * 0.7, scale, near, cx);
                laid.push(range);
            }
        }
        if !stale.is_empty() {
            cx.spawn(async move |_, _| drop(stale)).detach();
        }
        (merge(laid), embeds)
    }

    /// Lines showing embeds (in their text or a block's cells).
    fn embed_lines(&self) -> Vec<usize> {
        let mut lines = Vec::new();
        for (index, decorations) in self.line_decorations.iter().enumerate() {
            let mut found = !decorations.embeds.is_empty();
            if !found && let Some(block) = &decorations.block {
                crate::editor::media::block_embeds(block, &mut |_| found = true);
            }
            if found {
                lines.push(index);
            }
        }
        lines.extend(self.media.deferred());
        lines
    }

    /// Lines `range` decorated as a full refresh decorates them (they must
    /// be whole top-level blocks: `live_preview::block_lines`), with the
    /// atomic ranges starting in them, sorted.
    pub(super) fn decorate_lines(
        &mut self,
        range: Range<usize>,
        focused: bool,
        width: Pixels,
        near: &Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<LineDecorations>, Vec<Range<u32>>) {
        let (text, tree) = (self.model.text_arc(), self.model.tree_arc());
        let (text, tree) = (&*text, &*tree);
        let lines: Vec<Range<u32>> = self.lines[range.clone()].to_vec();
        let selections = self.reveal_selections();
        let ranges: Vec<SelectionRange> = selections.iter().map(|s| SelectionRange { from: s.from(), to: s.to() }).collect();
        let decorations = match self.mode {
            ViewMode::Source => live_preview::Decorations::default(),
            mode => live_preview::preview_decorations_lines(
                text,
                tree,
                &PreviewInput {
                    selection: &ranges,
                    // Reading view reveals nothing.
                    focused: focused && mode == ViewMode::Live,
                    base_depth: self.focus.base_depth() as u32,
                    focus_anchor: self.focus.target().map(|t| t.anchor as u32),
                    embeds: true,
                    reading: mode == ViewMode::Reading,
                },
                &self.lines,
                range.clone(),
                &self.doc_cx,
            ),
        };
        let mut atomic: Vec<Range<u32>> = decorations.replacements.iter().filter(|r| r.from < r.to).map(|r| r.from..r.to).collect();
        let mut split = layout::split_decorations(&decorations, &lines);
        drop(decorations);
        let (span_from, span_to) = (lines[0].start, lines[lines.len() - 1].end);
        let (children, nodes) = live_preview::block_children(tree, span_from, span_to);
        if self.mode != ViewMode::Source
            && let Some(chips) = self.chips.clone()
        {
            // Only full refreshes run with chips (`plan`).
            for (chip, widget) in chips(text) {
                layout::replace_inline(&lines, &mut split, chip.clone(), widget);
                atomic.push(chip);
            }
        }
        let full = range.start == 0 && range.end == self.lines.len();
        if self.mode != ViewMode::Source {
            let tokens = self.code_tokens_in(nodes.clone(), full, cx);
            distribute_tokens(&tokens, &lines, &mut split);
            self.apply_folds_in(range.clone(), &mut split, &mut atomic);
            let live = focused && self.mode == ViewMode::Live;
            self.apply_blocks_in(range.clone(), children.clone(), nodes.clone(), &mut split, live, &mut atomic);
            self.apply_math_in(range.clone(), children, nodes.clone(), &mut split, live, width, window, &mut atomic);
            self.apply_diagrams_in(range.clone(), nodes, &mut split, live, full, window, cx, &mut atomic);
            let viewport = f32::from(window.viewport_size().height);
            let scale = window.scale_factor();
            self.media.set_score_style(crate::editor::diagram::palette(&self.theme).text, self.music_width());
            self.media.apply_lines(text, tree, &lines, range.start, &mut split, viewport * 0.7, scale, near, cx);
            if self.mode == ViewMode::Reading {
                debug_assert!(full, "Reading view decorates every line");
                for (line, rhythm) in split.iter_mut().zip(crate::editor::reading::rhythm(text, tree, &self.lines, false)) {
                    line.hidden |= !rhythm.shown;
                    line.gap = rhythm.gap;
                    line.gap_outside = rhythm.outside;
                }
            }
        } else {
            for (from, to, style) in crate::editor::source_highlight::highlight_in(text, tree, children) {
                let mut index = lines.partition_point(|line| line.end < from);
                while index < lines.len() && lines[index].start < to {
                    let line = &lines[index];
                    let (start, end) = (from.max(line.start), to.min(line.end));
                    if start < end {
                        split[index].styled.push((start - line.start, end - line.start, style));
                    }
                    index += 1;
                }
            }
            let tokens = self.code_tokens_in(nodes, full, cx);
            distribute_tokens(&tokens, &lines, &mut split);
        }
        // Each step above added its own after the decorations', in a full
        // refresh's order; a stable sort keeps that order at equal starts.
        atomic.sort_by_key(|r| r.start);
        (split, atomic)
    }

    /// Chevrons to draw, by line.
    fn fold_controls_now(&mut self) {
        self.fold_controls.clear();
        if self.mode == ViewMode::Source {
            return;
        }
        let view = self.folds.view(self.focus.scope());
        for control in &view.controls {
            let anchor = control.region.anchor as u32;
            let index = self.lines.partition_point(|line| line.end < anchor);
            self.fold_controls.entry(index).or_default().push((anchor, control.region.kind, control.collapsed));
        }
    }

    /// Forgets the revealed table once the caret has left it.
    fn update_revealed_table(&mut self) {
        let Some(table) = self.revealed_table else { return };
        let (text, tree) = (self.model.text(), self.model.tree());
        let head = self.reveal_head();
        let (children, _) = live_preview::block_children(tree, table, table);
        let still = note_model::table::table_models_in(text, tree, children)
            .iter()
            .any(|m| m.from as u32 == table && head >= m.from as u32 && head <= m.to as u32);
        if !still {
            self.revealed_table = None;
        }
    }

    /// Bullet focus hides everything outside the focused target; collapsed
    /// folds become a "…" placeholder at the end of the anchor's line and
    /// hidden lines (atomic for the caret). For lines `range`.
    fn apply_folds_in(&mut self, range: Range<usize>, split: &mut [LineDecorations], atomic: &mut Vec<Range<u32>>) {
        let lines = &self.lines;
        let (span_from, span_to) = (lines[range.start].start, lines[range.end - 1].end);
        let starts_here = |pos: u32| pos >= span_from && pos <= span_to;
        for (from, to) in self.focus.hidden_ranges(self.model.text()) {
            let (from, to) = (from as u32, to as u32);
            for index in range.clone() {
                let line = &lines[index];
                if line.start >= from && line.end <= to {
                    split[index - range.start].hidden = true;
                }
            }
            if starts_here(from) {
                atomic.push(from..to);
            }
        }
        let view = self.folds.view(self.focus.scope());
        for region in &view.placeholders {
            let (from, to) = (region.from as u32, region.to as u32);
            let first = lines.partition_point(|line| line.end < from);
            let Some(line) = lines.get(first) else { continue };
            if range.contains(&first) {
                let local = from - line.start;
                let end = line.end - line.start;
                let decorations = &mut split[first - range.start];
                decorations.replacements.retain(|r| r.to <= local);
                decorations.replacements.push(live_preview::Replacement {
                    from: local,
                    to: end,
                    widget: Some(Widget::FoldPlaceholder { anchor: region.anchor as u32 }),
                });
                atomic.push(from..to);
            }
            for index in (first + 1).max(range.start)..range.end {
                if lines[index].start > to {
                    break;
                }
                split[index - range.start].hidden = true;
            }
        }
    }

    /// Tables and callouts drawn as widgets, as `tablePreview` and
    /// `calloutPreview` decide: not inside a collapsed fold, not when a
    /// non-empty selection overlaps them; a table shows its source after a
    /// cell click while the caret stays inside it, a callout while the
    /// focused caret is inside it. For lines `range`, whose top-level blocks
    /// are `children` holding `nodes`.
    fn apply_blocks_in(
        &mut self,
        range: Range<usize>,
        children: Range<usize>,
        nodes: Range<usize>,
        split: &mut [LineDecorations],
        focused: bool,
        atomic: &mut Vec<Range<u32>>,
    ) {
        use std::hash::{Hash, Hasher};
        use crate::editor::blocks::{BlockKind, BlockSpec, CalloutSpec, TableSpec, callout_look};
        let (text, tree) = (self.model.text_arc(), self.model.tree_arc());
        let (text, tree) = (&*text, &*tree);
        let selections = self.reveal_selections();
        let head = self.reveal_head();
        let overlapped = |from: u32, to: u32| {
            selections.iter().any(|s| !s.is_empty() && s.from() <= to && s.to() >= from)
        };
        let mut specs: Vec<BlockSpec> = Vec::new();
        for model in note_model::table::table_models_in(text, tree, children) {
            let (from, to) = (model.from as u32, model.to as u32);
            if self.revealed_table == Some(from) || overlapped(from, to) {
                continue;
            }
            let mut rows = Vec::new();
            let mut cell_sources = Vec::new();
            for row in &model.rows {
                let mut cells = Vec::new();
                let mut sources = Vec::new();
                for cell in &row.cells {
                    // Rendered inside a table, `\|` is a plain pipe (the
                    // Electron editor renders a cell in a synthetic table).
                    let shown = cell.text.replace("\\|", "|");
                    let decorations = self.snippet(&shown).first().cloned().unwrap_or_default();
                    cells.push((shown, decorations));
                    let lead = text[cell.from..cell.to].len() - text[cell.from..cell.to].trim_start().len();
                    sources.push((cell.from + lead) as u32);
                }
                rows.push(cells);
                cell_sources.push(sources);
            }
            let active = self.cell.as_ref().filter(|c| c.table == from).map(|c| {
                crate::editor::blocks::ActiveCell { row: c.row, column: c.column, value: c.value.clone() }
            });
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            model.source.hash(&mut hasher);
            if let Some(active) = &active {
                (active.row, active.column, &active.value).hash(&mut hasher);
            }
            specs.push(BlockSpec::new(
                from,
                to,
                hasher.finish(),
                BlockKind::Table(TableSpec { active, rows, align: model.align.clone(), cell_sources, read_only: false }),
            ));
        }
        for model in note_model::callouts::callout_models_in(text, tree, nodes) {
            let (from, to) = (model.from as u32, model.to as u32);
            if (focused && head >= from && head <= to) || overlapped(from, to) {
                continue;
            }
            let blocks = note_model::callouts::callout_blocks(text, tree, model);
            let Some(block) = blocks.first() else { continue };
            let (rgb, icon) = callout_look(block.header.style, &block.header.kind);
            let title = block
                .title
                .map(|(a, b)| text[a..b].to_owned())
                .unwrap_or_else(|| block.header.title.clone());
            // The body: its lines without the quote markers.
            let mut body_text = String::new();
            let mut starts = Vec::new();
            if let Some(body_from) = block.body_from {
                let mut pos = body_from;
                while pos < block.to {
                    let end = text[pos..].find('\n').map(|i| pos + i).unwrap_or(text.len()).min(block.to);
                    let mut line = &text[pos..end];
                    for _ in 0..=block.depth {
                        let trimmed = line.trim_start_matches([' ']);
                        if let Some(rest) = trimmed.strip_prefix('>') {
                            line = rest.strip_prefix(' ').unwrap_or(rest);
                        }
                    }
                    starts.push(pos as u32);
                    body_text.push_str(line);
                    body_text.push('\n');
                    pos = end + 1;
                }
                body_text.pop();
            }
            let decorations = if body_text.is_empty() { Rc::new(Vec::new()) } else { self.snippet(&body_text) };
            let body = split_lines(&body_text)
                .into_iter()
                .zip(decorations.iter().cloned())
                .zip(starts.iter().copied())
                .filter(|_| !body_text.is_empty())
                .map(|((range, decorations), source)| {
                    (body_text[range.start as usize..range.end as usize].to_owned(), decorations, source)
                })
                .collect();
            let title_decorations = self.snippet(&title).first().cloned().unwrap_or_default();
            // `^\s*>\s*`: the first line after its quote marker.
            let first_line = &text[model.from..model.to];
            let marker = first_line.len() - first_line.trim_start().trim_start_matches('>').trim_start_matches([' ', '\t']).len();
            let title_from = (model.from + marker) as u32;
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            text[model.from..model.to].hash(&mut hasher);
            specs.push(BlockSpec::new(
                from,
                to,
                hasher.finish(),
                BlockKind::Callout(CalloutSpec {
                    rgb,
                    icon,
                    title,
                    title_decorations,
                    title_from,
                    foldable: !matches!(block.header.fold, note_model::callouts::CalloutFold::None),
                    collapsed: matches!(block.header.fold, note_model::callouts::CalloutFold::Closed),
                    body,
                }),
            ));
        }
        for spec in specs {
            let first = self.lines.partition_point(|line| line.end < spec.from);
            if !range.contains(&first) {
                debug_assert!(false, "block {}..{} outside lines {range:?}", spec.from, spec.to);
                continue;
            }
            if split[first - range.start].hidden {
                continue;
            }
            let mut index = first + 1;
            while index < range.end && self.lines[index].start <= spec.to {
                split[index - range.start].hidden = true;
                index += 1;
            }
            atomic.push(spec.from..spec.to);
            split[first - range.start].block = Some(Rc::new(spec));
        }
    }

    /// `mathPreview`: formulas render unless the caret or selection touches
    /// them while focused, or a table or callout owns them. A `$$` block
    /// replaces its lines; inline formulas replace their source. For lines
    /// `range`, whose top-level blocks are `children` holding `nodes`.
    #[allow(clippy::too_many_arguments)]
    fn apply_math_in(
        &mut self,
        range: Range<usize>,
        children: Range<usize>,
        nodes: Range<usize>,
        split: &mut [LineDecorations],
        focused: bool,
        width: Pixels,
        window: &mut Window,
        atomic: &mut Vec<Range<u32>>,
    ) {
        use std::hash::{Hash, Hasher};
        if !self.math_switches.rendering {
            return;
        }
        let (text, tree) = (self.model.text_arc(), self.model.tree_arc());
        let (text, tree) = (&*text, &*tree);
        let regions = live_preview::math_regions_in(text, tree, nodes.clone());
        if regions.is_empty() {
            return;
        }
        let owners: Vec<(usize, usize)> = note_model::table::table_models_in(text, tree, children)
            .iter()
            .map(|m| (m.from, m.to))
            .chain(note_model::callouts::callout_models_in(text, tree, nodes).iter().map(|m| (m.from, m.to)))
            .collect();
        let selections = self.reveal_selections();
        for region in regions {
            let touched = selections.iter().any(|s| {
                if s.is_empty() { s.head >= region.from && s.head <= region.to } else { s.from() < region.to && s.to() > region.from }
            });
            if focused && touched
                || owners.iter().any(|&(from, to)| region.from as usize >= from && region.to as usize <= to)
            {
                continue;
            }
            let first = self.lines.partition_point(|line| line.end < region.from);
            if !range.contains(&first) {
                debug_assert!(false, "formula {}..{} outside lines {range:?}", region.from, region.to);
                continue;
            }
            let decorations = &split[first - range.start];
            if decorations.hidden || decorations.block.is_some() {
                continue;
            }
            // `.note-math .katex { font-size: 1.1em }` of the line's text: body
            // size, or Reading view's scaled heading.
            let scale = match (self.metrics.reading, decorations.style.heading) {
                (true, Some(1)) => 2.,
                (true, Some(2)) => 1.5,
                (true, Some(3)) => 1.2,
                (true, Some(5)) => 0.83,
                (true, Some(6)) => 0.75,
                _ => 1.,
            };
            let text_size = self.metrics.font_size * scale;
            // Formulas take the line's colour (a heading's in headings).
            let color = decorations.style.heading.map_or(self.theme.text, |level| self.theme.heading(level));
            if region.block {
                let layout = self.math_cache.layout_in(&region.source, true, text_size, color, Some(width), window);
                let mut index = first + 1;
                while index < range.end && self.lines[index].start <= region.to {
                    split[index - range.start].hidden = true;
                    index += 1;
                }
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (&region.source, layout.key).hash(&mut hasher);
                split[first - range.start].block = Some(Rc::new(crate::editor::blocks::BlockSpec::new(
                    region.from,
                    region.to,
                    hasher.finish(),
                    crate::editor::blocks::BlockKind::Math { layout, text_size, caret: region.from + region.delimiter },
                )));
                atomic.push(region.from..region.to);
                continue;
            }
            let line = self.lines[first].clone();
            if region.to > line.end {
                // A formula across lines stays source here.
                continue;
            }
            let layout = self.math_cache.layout(&region.source, region.display, text_size, color, window);
            let (from, to) = (region.from - line.start, region.to - line.start);
            let decorations = &mut split[first - range.start];
            decorations.replacements.retain(|r| r.to <= from || r.from >= to);
            decorations.marks.retain(|m| m.to <= from || m.from >= to);
            let at = decorations.replacements.partition_point(|r| r.from < from);
            decorations.replacements.insert(
                at,
                live_preview::Replacement {
                    from,
                    to,
                    widget: Some(Widget::Math { source: region.source.clone(), display: region.display }),
                },
            );
            decorations.math.push((from, layout));
            atomic.push(region.from..region.to);
        }
    }

    /// Mermaid diagrams (`super::diagram`): a closed `mermaid` fence becomes
    /// its diagram unless the caret or a selection touches it while focused.
    /// A diagram not yet drawn renders off the UI thread, the fence staying
    /// code until a refresh finds it ready. For lines `range`, whose
    /// top-level blocks hold `nodes`.
    #[allow(clippy::too_many_arguments)]
    fn apply_diagrams_in(
        &mut self,
        range: Range<usize>,
        nodes: Range<usize>,
        split: &mut [LineDecorations],
        focused: bool,
        full: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        atomic: &mut Vec<Range<u32>>,
    ) {
        use crate::editor::diagram::{self, Diagram, DiagramCache};
        for image in self.diagrams.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        self.apply_rolls_in(range.clone(), nodes.clone(), split, focused, atomic);
        let fences = diagram::fences_in(self.model.text(), self.model.tree(), nodes);
        let mut used = std::collections::HashSet::new();
        if fences.is_empty() {
            if full {
                self.diagrams.trim(&used);
            }
            return;
        }
        let palette = diagram::palette(&self.theme);
        let selections = self.reveal_selections();
        let width = self.music_width();
        self.has_music = fences.iter().any(|f| f.kind == diagram::FenceKind::Music);
        for fence in fences {
            let key = DiagramCache::fence_key(&fence, &palette, width);
            used.insert(key);
            let touched = selections.iter().any(|s| {
                if s.is_empty() { s.head >= fence.from && s.head <= fence.to } else { s.from() < fence.to && s.to() > fence.from }
            });
            if focused && touched {
                continue;
            }
            let first = self.lines.partition_point(|line| line.end < fence.from);
            if !range.contains(&first) {
                debug_assert!(false, "diagram {}..{} outside lines {range:?}", fence.from, fence.to);
                continue;
            }
            let decorations = &split[first - range.start];
            if decorations.hidden || decorations.block.is_some() {
                continue;
            }
            let Some(drawn) = self.diagrams.get(key) else {
                if self.diagrams.start(key) {
                    let (kind, source, palette, svg) = (fence.kind, fence.source.clone(), palette.clone(), cx.svg_renderer());
                    let task = cx.background_executor().spawn(async move { diagram::render_fence(kind, &source, &palette, width, &svg) });
                    cx.spawn(async move |this, cx| {
                        let drawn = task.await;
                        let _ = this.update(cx, |this, cx| {
                            if let Diagram::Failed(message) = &drawn {
                                log::debug!("diagram: {message}");
                            }
                            this.diagrams.finish(key, drawn);
                            this.decorated = None;
                            cx.notify();
                        });
                    })
                    .detach();
                }
                continue;
            };
            let Diagram::Image { image, natural } = &*drawn else { continue };
            let mut index = first + 1;
            while index < range.end && self.lines[index].start <= fence.to {
                split[index - range.start].hidden = true;
                index += 1;
            }
            split[first - range.start].block = Some(Rc::new(crate::editor::blocks::BlockSpec::new(
                fence.from,
                fence.to,
                key,
                crate::editor::blocks::BlockKind::Diagram { image: image.clone(), natural: *natural, caret: fence.body },
            )));
            atomic.push(fence.from..fence.to);
        }
        if full {
            self.diagrams.trim(&used);
        }
    }

    /// Piano recordings (`midi-notes` fences, docs/piano.md): each becomes
    /// its piano roll (`score_editor::roll`, painted in the block's room by
    /// the note editor) unless the caret or a selection touches it while
    /// focused, as diagrams do.
    fn apply_rolls_in(&mut self, range: Range<usize>, nodes: Range<usize>, split: &mut [LineDecorations], focused: bool, atomic: &mut Vec<Range<u32>>) {
        use std::hash::{Hash as _, Hasher as _};
        let fences = crate::editor::diagram::midi_fences_in(self.model.text(), self.model.tree(), nodes);
        if fences.is_empty() {
            return;
        }
        let selections = self.reveal_selections();
        let mut seen: Vec<u64> = Vec::new();
        for fence in fences {
            // A roll is known by its notes (and which of the same notes it
            // is), so text typed above keeps it, and its playhead.
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            fence.source.hash(&mut hasher);
            let mut key = hasher.finish();
            while seen.contains(&key) {
                key = key.wrapping_add(1);
            }
            seen.push(key);
            let touched = selections.iter().any(|s| if s.is_empty() { s.head >= fence.from && s.head <= fence.to } else { s.from() < fence.to && s.to() > fence.from });
            if focused && touched {
                continue;
            }
            let first = self.lines.partition_point(|line| line.end < fence.from);
            if !range.contains(&first) {
                continue;
            }
            if split[first - range.start].hidden || split[first - range.start].block.is_some() {
                continue;
            }
            let mut index = first + 1;
            while index < range.end && self.lines[index].start <= fence.to {
                split[index - range.start].hidden = true;
                index += 1;
            }
            let height = score_editor::roll::height_for(&fence.source);
            split[first - range.start].block = Some(Rc::new(crate::editor::blocks::BlockSpec::new(
                fence.from,
                fence.to,
                key,
                crate::editor::blocks::BlockKind::Live { key, source: fence.source.as_str().into(), height, caret: fence.body },
            )));
            atomic.push(fence.from..fence.to);
        }
    }

    /// The width music is engraved at: the text column's, in steps.
    pub(super) fn music_width(&self) -> f32 {
        let column = if self.layout_width > px(0.) { f32::from(self.layout_width) } else { self.measure.unwrap_or(700.) };
        crate::editor::diagram::music_width(column)
    }

    /// The formula at `pos` (`math_regions` of the block holding it).
    pub(super) fn math_region_at(&self, pos: u32) -> Option<live_preview::MathRegion> {
        let (text, tree) = (self.model.text(), self.model.tree());
        let line = self.lines.partition_point(|line| line.start <= pos).saturating_sub(1);
        let lines = live_preview::block_lines(tree, &self.lines, line..line + 1);
        let (from, to) = (self.lines.get(lines.start)?.start, self.lines.get(lines.end - 1)?.end);
        let (_, nodes) = live_preview::block_children(tree, from, to);
        live_preview::math_regions_in(text, tree, nodes).into_iter().find(|r| r.from <= pos && pos <= r.to)
    }

    /// Syntax colours for fenced code blocks among `nodes`, in document
    /// offsets. As in the Electron editor, blocks inside quotes and callouts
    /// stay plain, and a language's grammar compiles off the UI thread the
    /// first time it is needed (the block stays plain until then). Only a
    /// refresh of every line (`full`) trims the cache to what it used.
    fn code_tokens_in(&mut self, nodes: Range<usize>, full: bool, cx: &mut Context<Self>) -> Vec<(u32, u32, code_highlight::TokenClass)> {
        use std::hash::{Hash, Hasher};
        let (text, tree) = (self.model.text_arc(), self.model.tree_arc());
        let (text, tree) = (&*text, &*tree);
        let mut result = Vec::new();
        let mut used = Vec::new();
        for node in nodes.map(|index| tree.node(index as u32)) {
            if !node.is(markdown::NodeKind::FencedCode)
                || node.ancestors().any(|a| a.is(markdown::NodeKind::Blockquote))
            {
                continue;
            }
            let Some(info) = node.child(markdown::NodeKind::CodeInfo) else {
                continue;
            };
            let Some(language) =
                code_highlight::language_for_info(&text[info.from() as usize..info.to() as usize])
            else {
                continue;
            };
            // A grammar compiling here counts once this editor has seen it
            // done, not when the compiling thread finishes: every block of
            // the language colours in the same refresh (a full one), never
            // some lines before others.
            let ready = if self.preloading.contains(&language) { self.ready_languages.contains(&language) } else { language.is_loaded() };
            if !ready {
                if self.preloading.insert(language) {
                    let task = cx.background_executor().spawn(async move { language.preload() });
                    cx.spawn(async move |this, cx| {
                        task.await;
                        let _ = this.update(cx, |this, cx| {
                            this.ready_languages.insert(language);
                            this.decorated = None;
                            cx.notify();
                        });
                    })
                    .detach();
                }
                continue;
            }
            // The code: after the opening fence line, before a closing fence.
            let (from, to) = (node.from() as usize, node.to() as usize);
            let body_start = text[from..to].find('\n').map(|i| from + i + 1).unwrap_or(to);
            let last_line = text[..to].rfind('\n').map(|i| i + 1).unwrap_or(from);
            let body_end = if last_line > body_start
                && node.children().filter(|c| c.is(markdown::NodeKind::CodeMark)).count() > 1
            {
                last_line.saturating_sub(1).max(body_start)
            } else {
                to
            };
            if body_end <= body_start {
                continue;
            }
            let code = &text[body_start..body_end];
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            code.hash(&mut hasher);
            let key = (language, hasher.finish());
            let tokens = self
                .token_cache
                .entry(key)
                .or_insert_with(|| Rc::new(code_highlight::highlight(&language, code)))
                .clone();
            used.push(key);
            for (range, class) in tokens.iter() {
                result.push((
                    (body_start + range.start) as u32,
                    (body_start + range.end) as u32,
                    *class,
                ));
            }
        }
        if full && self.token_cache.len() > used.len() + 64 {
            self.token_cache.retain(|key, _| used.contains(key));
        }
        result
    }

    /// Lays out lines `ranges` again (from the layout cache where it has
    /// them) and keeps the rest; then the line tops.
    fn relayout_lines(&mut self, ranges: &[Range<usize>], window: &mut Window) {
        let text = self.model.text_arc();
        let count = self.lines.len();
        for range in ranges {
            for index in range.clone() {
                let line = &self.lines[index];
                let line_text = &text[line.start as usize..line.end as usize];
                let decorations = &self.line_decorations[index];
                let signature = decorations.signature(line_text, self.layout_width);
                let layout = match self.cache.get(&signature) {
                    Some(layout) => layout.clone(),
                    None => {
                        let mut layout = layout::layout_line(line_text, decorations, self.layout_width, &self.theme, self.metrics, window);
                        layout.signature = signature;
                        let layout = Rc::new(layout);
                        self.cache.insert(signature, layout.clone());
                        layout
                    }
                };
                self.layouts[index] = layout;
            }
        }
        log::debug!("relayout: {count} lines, {} again", ranges.iter().map(|r| r.len()).sum::<usize>());
        // Bound the cache: keep it near the document's size.
        if self.cache.len() > count * 2 + 256 {
            self.cache.clear();
            for (index, layout) in self.layouts.iter().enumerate() {
                let line = &self.lines[index];
                let line_text = &text[line.start as usize..line.end as usize];
                let signature = self.line_decorations[index].signature(line_text, self.layout_width);
                self.cache.insert(signature, layout.clone());
            }
        }
        self.tops.clear();
        self.tops.reserve(count + 1);
        let mut y = px(0.);
        for layout in &self.layouts {
            self.tops.push(y);
            y += layout.height;
        }
        self.tops.push(y);
        self.total_height = y;
        self.laid_out_lines.clone_from(&self.lines);
        self.laid_out_text = text;
        self.laid_out_width = self.layout_width;
        self.laid_out_valid = true;
    }

    /// Checks a partial refresh against a full one (`NOTOLIBRA_EDITOR_VERIFY`),
    /// logging the first difference.
    fn verify(&mut self, focused: bool, width: Pixels, near: &Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.model.text_arc();
        let full_lines = split_lines(&text);
        if full_lines != self.lines {
            log::error!("verify: lines differ ({} spliced, {} whole)", self.lines.len(), full_lines.len());
            return;
        }
        let mut deferred: Vec<usize> = self.media.deferred();
        let mut same_note: Vec<usize> = self.media.same_note().to_vec();
        self.media.forget_lines();
        let (expected, atomic) = self.decorate_lines(0..self.lines.len(), focused, width, near, window, cx);
        self.media.prune_deferred();
        let mut problems = 0;
        for (index, (have, want)) in self.line_decorations.iter().zip(&expected).enumerate() {
            if have != want {
                problems += 1;
                if problems <= 3 {
                    let line = &self.lines[index];
                    log::error!(
                        "verify: line {index} {:?} differs in {}",
                        &text[line.start as usize..line.end as usize],
                        line_differences(have, want)
                    );
                }
            }
        }
        if self.atomic != atomic {
            problems += 1;
            log::error!("verify: atomic ranges differ\n  partial: {:?}\n  full:    {:?}", self.atomic, atomic);
        }
        let (mut want_deferred, mut want_same) = (self.media.deferred(), self.media.same_note().to_vec());
        for list in [&mut deferred, &mut same_note, &mut want_deferred, &mut want_same] {
            list.sort_unstable();
            list.dedup();
        }
        if deferred != want_deferred || same_note != want_same {
            problems += 1;
            let only = |a: &[usize], b: &[usize]| a.iter().filter(|x| !b.contains(x)).copied().collect::<Vec<_>>();
            log::error!(
                "verify: embed lines differ: deferred only partial {:?}, only full {:?}; same note only partial {:?}, only full {:?}",
                only(&deferred, &want_deferred),
                only(&want_deferred, &deferred),
                only(&same_note, &want_same),
                only(&want_same, &same_note)
            );
        }
        for (index, layout) in self.layouts.iter().enumerate() {
            let line = &self.lines[index];
            let signature = self.line_decorations[index].signature(&text[line.start as usize..line.end as usize], self.layout_width);
            if layout.signature != signature {
                problems += 1;
                log::error!("verify: line {index}'s layout is stale");
                break;
            }
        }
        count(2);
        if problems == 0 {
            log::debug!("verify: partial refresh matches ({} lines)", self.lines.len());
        } else {
            count(3);
        }
    }

    /// Runs an editing command (the fuzz check's undo, redo and keys).
    pub fn exec_for_test(&mut self, command: EditorCommand, cx: &mut Context<Self>) {
        self.exec(command, cx);
    }

    /// Every fold region's anchor.
    pub fn fold_anchors_for_test(&self) -> Vec<u32> {
        self.folds.regions().iter().map(|r| r.anchor as u32).collect()
    }

    pub fn toggle_fold_for_test(&mut self, anchor: u32, cx: &mut Context<Self>) {
        self.toggle_fold(anchor, cx);
    }

    /// Focuses the bullet or section at `at` (`None`: unfocus).
    pub fn focus_at_for_test(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        self.focus_at(at, cx);
    }
}

/// Whether a line shows embeds or will (an embed widget not given its view
/// yet), in its text or a block's cells.
fn has_embeds(decorations: &LineDecorations) -> bool {
    let embed = |d: &LineDecorations| !d.embeds.is_empty() || d.replacements.iter().any(|r| matches!(r.widget, Some(Widget::Embed { .. })));
    embed(decorations)
        || decorations.block.as_ref().is_some_and(|block| match &block.kind {
            crate::editor::blocks::BlockKind::Table(table) => table.rows.iter().flatten().any(|(_, d)| embed(d)),
            crate::editor::blocks::BlockKind::Callout(callout) => callout.body.iter().any(|(_, d, _)| embed(d)),
            _ => false,
        })
}

/// Which parts of two lines' decorations differ, with both values.
fn line_differences(have: &LineDecorations, want: &LineDecorations) -> String {
    let mut out = Vec::new();
    let mut field = |name: &str, a: String, b: String| {
        if a != b {
            let cut = |s: String| if s.len() > 600 { format!("{}…", &s[..s.char_indices().nth(600).map_or(s.len(), |(i, _)| i)]) } else { s };
            out.push(format!("{name}: partial {} / full {}", cut(a), cut(b)));
        }
    };
    field("style", format!("{:?}", have.style), format!("{:?}", want.style));
    field("marks", format!("{:?}", have.marks), format!("{:?}", want.marks));
    field("replacements", format!("{:?}", have.replacements), format!("{:?}", want.replacements));
    field("tokens", format!("{:?}", have.tokens), format!("{:?}", want.tokens));
    field("hidden", format!("{:?}", have.hidden), format!("{:?}", want.hidden));
    field("strong/color", format!("{:?}{:?}", have.strong, have.color), format!("{:?}{:?}", want.strong, want.color));
    let block = |d: &LineDecorations| d.block.as_ref().map(|b| (b.from, b.to, b.key, b.base_key));
    field("block", format!("{:?}", block(have)), format!("{:?}", block(want)));
    let embeds = |d: &LineDecorations| d.embeds.iter().map(|e| (e.from, e.key, e.cache.clone(), format!("{:?}", e.spec))).collect::<Vec<_>>();
    field("embeds", format!("{:?}", embeds(have)), format!("{:?}", embeds(want)));
    field("styled", format!("{:?}", have.styled), format!("{:?}", want.styled));
    let math = |d: &LineDecorations| d.math.iter().map(|(at, m)| (*at, m.key)).collect::<Vec<_>>();
    field("math", format!("{:?}", math(have)), format!("{:?}", math(want)));
    field("gap", format!("{:?}", (have.gap, have.gap_outside)), format!("{:?}", (want.gap, want.gap_outside)));
    out.join("; ")
}

/// Moves a reused line's document positions by `delta` (the text before it
/// changed length). Everything else in a line's decorations is relative to
/// the line.
pub(super) fn shift_line(decorations: &mut LineDecorations, delta: i64) {
    let moved = |pos: u32| (pos as i64 + delta) as u32;
    for guide in &mut decorations.style.guides {
        guide.anchor = moved(guide.anchor);
    }
    for replacement in &mut decorations.replacements {
        if let Some(Widget::FoldPlaceholder { anchor }) = &mut replacement.widget {
            *anchor = moved(*anchor);
        }
    }
    if let Some(block) = &mut decorations.block {
        Rc::make_mut(block).shift(delta);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Splicing lines gives what splitting the new text does, and says
    /// which lines changed.
    #[test]
    fn spliced_lines_match_split_lines() {
        let mut seed = 5u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let pieces = ["\n", "\n\n", "abc", "x", "é\n", "", "line\nline\n"];
        for _ in 0..5000 {
            let text: String = (0..next(8)).map(|_| pieces[next(pieces.len())]).collect();
            let old = split_lines(&text);
            let from = (0..=text.len()).filter(|i| text.is_char_boundary(*i)).nth(next(text.len() + 1)).unwrap_or(0);
            let to = (from..=text.len()).filter(|i| text.is_char_boundary(*i)).nth(next(4)).unwrap_or(from);
            let insert = pieces[next(pieces.len())];
            let new_text = format!("{}{}{}", &text[..from], insert, &text[to..]);
            let edit = markdown::Edit { from, old_to: to, new_to: from + insert.len() };
            let (lines, splice) = splice_lines(&old, &new_text, edit);
            assert_eq!(lines, split_lines(&new_text), "{text:?} {edit:?} {insert:?}");
            // Lines outside the splice are the old ones, moved.
            for index in 0..splice.new.start {
                assert_eq!(lines[index], old[index]);
            }
            for (a, b) in old[splice.old.end..].iter().zip(&lines[splice.new.end..]) {
                assert_eq!(&text[a.start as usize..a.end as usize], &new_text[b.start as usize..b.end as usize]);
            }
        }
    }

    #[test]
    fn ranges_map_across_a_splice() {
        let splice = LineSplice { old: 3..5, new: 3..8, edit: markdown::Edit { from: 0, old_to: 0, new_to: 0 } };
        assert_eq!(splice.to_new(&(0..2)), 0..2);
        assert_eq!(splice.to_new(&(4..5)), 3..8);
        assert_eq!(splice.to_new(&(6..9)), 9..12);
        assert_eq!(splice.to_old(&(9..12)), 6..9);
        assert_eq!(splice.to_old(&(2..4)), 2..5);
        assert_eq!(merge(vec![5..7, 1..3, 2..4, 7..8, 10..10]), vec![1..4, 5..8]);
    }
}
