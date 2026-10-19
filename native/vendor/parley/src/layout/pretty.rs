// Notolibra patch: `text-wrap: pretty`, as Chromium breaks lines for it.
//
// A port of Blink's `ScoreLineBreaker` and `LineBreakCandidateContext`
// (third_party/blink/renderer/core/layout/inline, BSD-3-Clause, The
// Chromium Authors): after greedy breaking, the last four lines of each
// paragraph are broken again by a score (squared slack, with penalties for
// hyphens and for a last line of one word) when the greedy result has a
// short one-word last line or two hyphenated lines before it. The result
// keeps the same number of lines. The embedder breaks again with each
// changed line's width (`BreakerState::set_line_max_advance`), restoring
// the real width afterwards (`BreakLines::set_prior_line_width`).

use alloc::vec;
use alloc::vec::Vec;

use super::BreakReason;
use super::Layout;
use super::LayoutItemKind;
use super::Run;
use super::spacing::{EffectiveSpacing, Justification, is_word_separator};
use crate::style::Brush;

/// Blink's `kMaxLinesForOptimal`.
const MAX_LINES: usize = 4;
const SCORE_INFINITY: f32 = f32::MAX;
const SCORE_OVERFULL: f32 = 1e12;
const LAST_LINE_PENALTY: f32 = 4.0;
const ORPHANS_PENALTY: f32 = 10000.0;
/// `LayoutUnit::Epsilon()` (1/64 px), as `AvailableWidthToFit` adds it.
const EPSILON: f32 = 1.0 / 64.0;

#[derive(Clone, Copy, Debug)]
struct Candidate {
    /// The piece the line after it starts with.
    piece: usize,
    pos_no_break: f32,
    pos_if_break: f32,
    penalty: f32,
    hyphenated: bool,
}

/// One atom of a paragraph's window, in logical order.
struct Piece {
    advance: f32,
    /// A soft wrap opportunity before it.
    break_before: bool,
    /// Whitespace that hangs at a line's end.
    space: bool,
    /// It ends with a soft hyphen: a hyphenated break after it.
    hyphen: f32,
}

impl<B: Brush> Layout<B> {
    /// The lines `text-wrap: pretty` breaks differently: each one's index and
    /// the width (layout units) that makes the greedy breaker end it where
    /// Blink's score breaker does. `width` is the available width,
    /// `font_size` the block's font size, both in layout units.
    pub fn pretty_line_widths(&self, width: f32, font_size: f32, justified: bool) -> Vec<(usize, f32)> {
        let scale = self.data.scale.max(0.01);
        let lines = &self.data.lines;
        let mut out = Vec::new();
        let mut start = 0;
        while start < lines.len() {
            // A paragraph: lines up to a forced break or the end.
            let mut end = start;
            while end < lines.len() && matches!(lines[end].break_reason, BreakReason::Regular | BreakReason::Emergency) {
                end += 1;
            }
            let last = end.min(lines.len() - 1);
            let count = last + 1 - start;
            if count >= 2 {
                let first = last + 1 - count.min(MAX_LINES);
                if let Some(widths) = self.optimize(first, last, width / scale, font_size / scale, justified) {
                    out.extend(widths.into_iter().map(|(line, w)| (line, w * scale)));
                }
            }
            start = last + 1;
        }
        out
    }

    /// The pieces of lines `first..=last` (LTR text only), with each line's
    /// first piece index.
    fn pieces(&self, first: usize, last: usize) -> Option<(Vec<Piece>, Vec<usize>)> {
        let scale = self.data.scale.max(0.01);
        let mut pieces = Vec::new();
        let mut starts = Vec::new();
        for line in &self.data.lines[first..=last] {
            starts.push(pieces.len());
            for item in &self.data.line_items[line.item_range.clone()] {
                if item.kind != LayoutItemKind::TextRun {
                    return None;
                }
                if item.bidi_level.is_rtl() {
                    return None;
                }
                let run = Run::new(self, 0, 0, item.index, None);
                let slice = run.full_slice();
                let spacing = EffectiveSpacing::new(run.data.spacing, Justification::NONE);
                for atom in slice.atoms_from(item.shaped_cluster_range.start) {
                    if atom.shaped_clusters_range().start >= item.shaped_cluster_range.end {
                        break;
                    }
                    let characters = atom.characters();
                    let first_character = &characters[0];
                    let hyphen = match characters.last() {
                        Some(c) if self.data.soft_hyphens.binary_search(&c.text_byte_start).is_ok() => {
                            super::line_break::hyphen_advance(run.font(), run.font_size()) / scale
                        }
                        _ => 0.0,
                    };
                    pieces.push(Piece {
                        advance: spacing.atom_advance(&atom) / scale,
                        break_before: first_character.flags.is_soft_wrap_opportunity(),
                        space: is_word_separator(first_character.whitespace),
                        hyphen,
                    });
                }
            }
        }
        Some((pieces, starts))
    }

    fn optimize(&self, first: usize, last: usize, width: f32, font_size: f32, justified: bool) -> Option<Vec<(usize, f32)>> {
        let lines = &self.data.lines;
        let scale = self.data.scale.max(0.01);
        let (pieces, starts) = self.pieces(first, last)?;
        if pieces.is_empty() {
            return None;
        }
        let count = last + 1 - first;
        // `ShouldOptimize`: a short last line that can't break, or two
        // hyphenated lines before it.
        let hyphenated = |line: usize| {
            let end = lines[line].text_range.end;
            matches!(lines[line].break_reason, BreakReason::Regular) && self.data.soft_hyphens.binary_search(&(end.saturating_sub(2) as u32)).is_ok()
        };
        let last_start = *starts.last()?;
        let last_width: f32 = pieces[last_start..].iter().map(|p| p.advance).sum::<f32>() - pieces[last_start..].iter().rev().take_while(|p| p.space).map(|p| p.advance).sum::<f32>();
        // `CanBreakInside`: an opportunity inside it (not after a soft
        // hyphen the reader inserted).
        let breaks_inside = (last_start + 1..pieces.len()).any(|i| pieces[i].break_before && pieces[i - 1].hyphen == 0.0);
        let short = last_width < width / 3.0 && !breaks_inside;
        let two_hyphens = count >= 3 && hyphenated(last - 1) && hyphenated(last - 2);
        if !short && !two_hyphens {
            return None;
        }
        // Parameters (`SetupParameters`).
        let width_times_font_size = width * font_size;
        let (hyphen_penalty, line_penalty) = if justified { (width_times_font_size / 2.0, 0.0) } else { (width_times_font_size * 2.0, width_times_font_size * 4.0) };
        // Candidates (`AppendCandidates`), with sentinels.
        let mut candidates = vec![Candidate { piece: 0, pos_no_break: 0.0, pos_if_break: 0.0, penalty: 0.0, hyphenated: false }];
        let mut x = 0.0;
        let mut trailing = 0.0;
        for (i, piece) in pieces.iter().enumerate() {
            if i > 0 && piece.break_before {
                let previous = &pieces[i - 1];
                if previous.hyphen > 0.0 && !previous.space {
                    candidates.push(Candidate { piece: i, pos_no_break: x, pos_if_break: x + previous.hyphen, penalty: hyphen_penalty, hyphenated: true });
                } else {
                    candidates.push(Candidate { piece: i, pos_no_break: x, pos_if_break: x - trailing, penalty: 0.0, hyphenated: false });
                }
            }
            x += piece.advance;
            trailing = if piece.space { trailing + piece.advance } else { 0.0 };
        }
        candidates.push(Candidate { piece: pieces.len(), pos_no_break: x, pos_if_break: x - trailing, penalty: 0.0, hyphenated: false });
        if candidates.len() < 3 + 2 {
            return None;
        }
        // Discourage a last line of one word (and its hyphenated parts).
        if candidates.len() >= 4 {
            let end = candidates.len() - 1;
            for candidate in candidates[..end].iter_mut().rev() {
                candidate.penalty += ORPHANS_PENALTY;
                if !candidate.hyphenated {
                    break;
                }
            }
        }
        // `AvailableWidth`: the first line of a paragraph loses its indent.
        let indent = if first == 0 || !matches!(lines[first - 1].break_reason, BreakReason::Regular | BreakReason::Emergency) { lines[first].metrics.indent / scale } else { 0.0 };
        let available = |line: usize| if line == 0 { (width - indent).max(0.0) } else { width } + EPSILON;
        // `ComputeScores`.
        #[derive(Clone, Copy)]
        struct Score {
            score: f32,
            prev: usize,
            line: usize,
        }
        let mut scores: Vec<Score> = Vec::with_capacity(candidates.len());
        scores.push(Score { score: 0.0, prev: 0, line: 0 });
        let mut active = 0;
        for end in 1..candidates.len() {
            let end_candidate = candidates[end];
            let is_last = end == candidates.len() - 1;
            let mut best = SCORE_INFINITY;
            let mut best_prev = 0;
            let mut last_line = scores[active].line;
            let mut width_here = available(last_line);
            let mut start_edge = end_candidate.pos_if_break - width_here;
            let mut best_hope = 0.0;
            for start in active..end {
                let start_score = scores[start];
                if start_score.line != last_line {
                    last_line = start_score.line;
                    let new_width = available(last_line);
                    if new_width != width_here {
                        width_here = new_width;
                        start_edge = end_candidate.pos_if_break - width_here;
                        best_hope = 0.0;
                    }
                }
                if start_score.score + best_hope >= best {
                    continue;
                }
                let start_candidate = candidates[start];
                let delta = start_candidate.pos_no_break - start_edge;
                let mut width_score = 0.0;
                let mut additional = 0.0;
                if (is_last || !justified) && delta < 0.0 {
                    width_score = SCORE_OVERFULL;
                } else if is_last {
                    additional = LAST_LINE_PENALTY * start_candidate.penalty;
                } else if delta < 0.0 {
                    width_score = SCORE_OVERFULL;
                } else {
                    width_score = delta * delta;
                }
                if delta < 0.0 {
                    active = start + 1;
                } else {
                    best_hope = width_score;
                }
                let score = start_score.score + width_score + additional;
                if score <= best {
                    best = score;
                    best_prev = start;
                }
            }
            scores.push(Score { score: best + end_candidate.penalty + line_penalty, prev: best_prev, line: scores[best_prev].line + 1 });
        }
        // `ComputeBreakPoints`.
        let mut chosen = Vec::new();
        let mut i = scores.len() - 1;
        while i > 0 {
            chosen.push(i);
            i = scores[i].prev;
        }
        chosen.reverse();
        if chosen.len() != count {
            return None;
        }
        // Widths for the lines whose break moved.
        let mut previous = 0usize;
        let mut widths = Vec::new();
        let mut changed = false;
        for (j, &index) in chosen.iter().enumerate() {
            let line = first + j;
            let content = candidates[index].pos_if_break - candidates[previous].pos_no_break;
            // The greedy line's own end, to see whether this one moved.
            let greedy_end = starts.get(j + 1).copied().unwrap_or(pieces.len());
            let chosen_end = candidates[index].piece;
            if j + 1 < count && chosen_end != greedy_end {
                changed = true;
            }
            if j + 1 < count {
                // The breaker subtracts the line's indent from its width.
                let indent = if j == 0 { indent } else { 0.0 };
                widths.push((line, content + indent + 0.05));
            }
            previous = index;
        }
        changed.then_some(widths)
    }
}
