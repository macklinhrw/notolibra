//! A unified diff as T3 Code draws it (`@pierre/diffs` in its chat, upstream
//! 67eebaca2): each line on a tinted background (additions in the success
//! colour, removals in the danger colour, both at 10 %), a gutter with the
//! old and new line numbers, a sign column, and hunk headers as muted rows.
//! Mono 12 / 18. Text is plain, so it can be searched and copied as written.
//!
//! ```ignore
//! DiffView::new("step-diff", diff_text).max_height(px(256.))
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::tokens::{MONO, radius};

/// What a diff line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
    /// `@@ -a,b +c,d @@`, and file headers (`---`, `+++`, `diff --git`).
    Header,
}

/// One drawn line: its kind, its old and new numbers, its text without the sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

/// Reads a unified diff into lines with their numbers. Text before the
/// first hunk counts from line 1.
pub fn parse(diff: &str) -> Vec<DiffLine> {
    let (mut old, mut new) = (1usize, 1usize);
    let mut lines = Vec::new();
    for line in diff.lines() {
        if line.starts_with("@@") {
            // @@ -12,3 +14,4 @@
            let number = |sign: char| {
                line.split_whitespace()
                    .find_map(|part| part.strip_prefix(sign))
                    .and_then(|p| p.split(',').next())
                    .and_then(|n| n.parse::<usize>().ok())
            };
            old = number('-').unwrap_or(old);
            new = number('+').unwrap_or(new);
            lines.push(DiffLine { kind: DiffKind::Header, old: None, new: None, text: line.to_owned() });
        } else if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff --git") || line.starts_with("index ") {
            lines.push(DiffLine { kind: DiffKind::Header, old: None, new: None, text: line.to_owned() });
        } else if let Some(text) = line.strip_prefix('+') {
            lines.push(DiffLine { kind: DiffKind::Added, old: None, new: Some(new), text: text.to_owned() });
            new += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            lines.push(DiffLine { kind: DiffKind::Removed, old: Some(old), new: None, text: text.to_owned() });
            old += 1;
        } else {
            let text = line.strip_prefix(' ').unwrap_or(line);
            lines.push(DiffLine { kind: DiffKind::Context, old: Some(old), new: Some(new), text: text.to_owned() });
            old += 1;
            new += 1;
        }
    }
    lines
}

/// Lines added and removed.
pub fn stat(lines: &[DiffLine]) -> (usize, usize) {
    lines.iter().fold((0, 0), |(a, r), l| match l.kind {
        DiffKind::Added => (a + 1, r),
        DiffKind::Removed => (a, r + 1),
        _ => (a, r),
    })
}

#[derive(IntoElement)]
pub struct DiffView {
    id: ElementId,
    lines: Vec<DiffLine>,
    max_height: Option<Pixels>,
    numbers: bool,
}

impl DiffView {
    pub fn new(id: impl Into<ElementId>, diff: &str) -> DiffView {
        DiffView { id: id.into(), lines: parse(diff), max_height: None, numbers: true }
    }

    /// Scrolls past this height.
    pub fn max_height(mut self, height: Pixels) -> DiffView {
        self.max_height = Some(height);
        self
    }

    /// Without the line numbers' gutter (narrow places).
    pub fn numbers(mut self, numbers: bool) -> DiffView {
        self.numbers = numbers;
        self
    }
}

impl RenderOnce for DiffView {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        // The widest number sets the gutter's columns.
        let widest = self.lines.iter().flat_map(|l| [l.old, l.new]).flatten().max().unwrap_or(1).to_string().len().max(2);
        let column = px(7.3 * widest as f32 + 8.);
        let number = move |n: Option<usize>| {
            div()
                .w(column)
                .flex_none()
                .pr(px(6.))
                .text_right()
                .text_color(c.muted_foreground)
                .child(n.map(|n| n.to_string()).unwrap_or_default())
        };
        // As wide as its longest line (at least the view): long lines
        // scroll sideways rather than being cut.
        let mut rows = div().flex().flex_col().flex_none().min_w_full();
        for line in self.lines {
            let (fill, ink, sign) = match line.kind {
                DiffKind::Added => (Some(c.success.opacity(0.10)), c.foreground, "+"),
                DiffKind::Removed => (Some(c.danger.opacity(0.10)), c.foreground, "−"),
                DiffKind::Context => (None, c.foreground, " "),
                DiffKind::Header => (Some(c.foreground.opacity(0.04)), c.muted_foreground, ""),
            };
            let sign_ink = match line.kind {
                DiffKind::Added => c.success,
                DiffKind::Removed => c.danger,
                _ => c.muted_foreground,
            };
            let header = line.kind == DiffKind::Header;
            rows = rows.child(
                div()
                    .flex()
                    .min_h(px(18.))
                    .when_some(fill, |d, fill| d.bg(fill))
                    .when(self.numbers && !header, |d| d.child(number(line.old)).child(number(line.new)))
                    .when(!header, |d| d.child(div().w(px(16.)).flex_none().text_center().text_color(sign_ink).child(sign)))
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_shrink_0()
                            .pr(px(8.))
                            .when(header, |d| d.pl(px(8.)))
                            .text_color(ink)
                            .whitespace_nowrap()
                            .child(if line.text.is_empty() { " ".to_owned() } else { line.text }),
                    ),
            );
        }
        div()
            .id(self.id)
            .rounded(radius::MD)
            .overflow_hidden()
            .bg(c.foreground.opacity(0.03))
            .border_1()
            .border_color(c.border.opacity(0.6))
            .font_family(MONO)
            .text_size(px(12.))
            .line_height(px(18.))
            .when_some(self.max_height, |d, max| d.max_h(max))
            .flex()
            .overflow_scroll()
            .child(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::{DiffKind, parse, stat};

    #[test]
    fn diff_lines_are_numbered() {
        let lines = parse("--- a/Garden.md\n+++ b/Garden.md\n@@ -3,3 +3,4 @@\n keep\n-old\n+new\n+more\n tail");
        assert_eq!(lines[2].kind, DiffKind::Header);
        assert_eq!((lines[3].old, lines[3].new), (Some(3), Some(3)));
        assert_eq!((lines[4].kind, lines[4].old, lines[4].text.as_str()), (DiffKind::Removed, Some(4), "old"));
        assert_eq!((lines[5].kind, lines[5].new), (DiffKind::Added, Some(4)));
        assert_eq!((lines[7].old, lines[7].new), (Some(5), Some(6)));
        assert_eq!(stat(&lines), (2, 1));
    }
}
