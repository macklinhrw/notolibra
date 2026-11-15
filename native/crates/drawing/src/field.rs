//! Where text sits while it's edited: the caret and selection geometry of a
//! shape's text, laid out as the canvas paints it (`paint::text_ops`) with the
//! caret's lines showing their source ([`crate::markdown::with_reveal`]), so
//! text stays in place when editing starts and ends. The text field paints
//! the shape's text through the same paint and renderer as the canvas, and
//! draws its caret and selection from this.
//!
//! Positions are byte offsets into the text and points in the shape's local frame.

use crate::geometry::{FRAME_TITLE, label_box};
use crate::layout::{Font, LINE_HEIGHT, family, font_pixels, layout_markdown, layout_text};
use crate::markdown::with_reveal;
use crate::model::{DrawFont, Shape, ShapeKind, TextAlign};
use canvas_core::geom::{Point, Rect};
use canvas_core::text::{Family, measure};

/// A stretch of source text on a row: `from` is its offset, `x` its left edge.
#[derive(Clone, Debug)]
pub struct Piece {
    pub from: usize,
    pub text: String,
    pub x: f64,
    pub font: Font,
}

/// One visual row: its source range and where it sits.
#[derive(Clone, Debug)]
pub struct Row {
    pub top: f64,
    pub height: f64,
    pub left: f64,
    pub start: usize,
    pub end: usize,
    pub pieces: Vec<Piece>,
}

/// The editable text of a shape, laid out.
#[derive(Clone, Debug, Default)]
pub struct FieldGeometry {
    pub rows: Vec<Row>,
    /// The text's box, for the field's own bounds.
    pub bounds: Rect,
}

/// The text a shape edits, its box, font, alignment and whether it wraps (as `paint` lays it out).
pub struct TextFrame {
    pub text: String,
    pub bounds: Rect,
    pub font: DrawFont,
    pub pixels: f64,
    pub align: TextAlign,
    pub vertical: TextAlign,
    pub wrap: bool,
    /// Frame names are plain text, not Markdown.
    pub plain: bool,
}

pub fn text_frame(shape: &Shape) -> Option<TextFrame> {
    Some(match &shape.kind {
        ShapeKind::Text { text, w, h, font, align, auto_size, scale } => TextFrame {
            text: text.clone(),
            bounds: Rect { x: 0.0, y: 0.0, w: *w, h: *h },
            font: *font,
            pixels: font_pixels(shape.size, *scale),
            align: *align,
            vertical: TextAlign::Start,
            wrap: !auto_size,
            plain: false,
        },
        ShapeKind::Geo { label, font, align, vertical_align, .. } => TextFrame {
            text: label.clone(),
            bounds: label_box(shape)?,
            font: *font,
            pixels: font_pixels(shape.size, 1.0),
            align: *align,
            vertical: *vertical_align,
            wrap: true,
            plain: false,
        },
        ShapeKind::Note { text, font, align, vertical_align, scale, .. } => TextFrame {
            text: text.clone(),
            bounds: label_box(shape)?,
            font: *font,
            pixels: font_pixels(shape.size, *scale),
            align: *align,
            vertical: *vertical_align,
            wrap: true,
            plain: false,
        },
        ShapeKind::Arrow { label, font, .. } => {
            // An empty label edits in a box sized for a space, as the Electron field does.
            let mut probe = shape.clone();
            if let ShapeKind::Arrow { label: probe_label, .. } = &mut probe.kind
                && probe_label.is_empty()
            {
                *probe_label = " ".into();
            }
            TextFrame {
                text: label.clone(),
                bounds: label_box(&probe)?,
                font: *font,
                pixels: font_pixels(shape.size, 1.0),
                align: TextAlign::Middle,
                vertical: TextAlign::Middle,
                wrap: true,
                plain: false,
            }
        }
        ShapeKind::Frame { name, .. } => TextFrame {
            text: name.clone(),
            bounds: label_box(shape)?,
            font: DrawFont::Sans,
            pixels: FRAME_TITLE,
            align: TextAlign::Start,
            vertical: TextAlign::Start,
            wrap: false,
            plain: true,
        },
        _ => return None,
    })
}

/// Lays out `text` (the field's current text) in the shape's text box with the selection's lines revealed.
pub fn field_geometry(shape: &Shape, text: &str, selection: (usize, usize)) -> Option<FieldGeometry> {
    let frame = text_frame(shape)?;
    let bounds = frame.bounds;
    if frame.plain {
        let layout = layout_text(text, Family::Sans, FRAME_TITLE, None);
        let font = crate::layout::css_font(Family::Sans, FRAME_TITLE);
        let mut rows = Vec::new();
        let mut start = 0;
        for (i, line) in text.split('\n').enumerate() {
            rows.push(Row {
                top: bounds.y + 2.0 + i as f64 * layout.line,
                height: layout.line,
                left: bounds.x + 2.0,
                start,
                end: start + line.len(),
                pieces: vec![Piece { from: start, text: line.to_owned(), x: bounds.x + 2.0, font }],
            });
            start += line.len() + 1;
        }
        return Some(FieldGeometry { rows, bounds });
    }
    let family = family(frame.font);
    let layout = with_reveal(Some(selection), || {
        layout_markdown(if text.is_empty() { "" } else { text }, family, frame.pixels, frame.wrap.then(|| bounds.w.max(1.0)))
    });
    let height = layout.height.max(frame.pixels * LINE_HEIGHT);
    let top = match frame.vertical {
        TextAlign::Start => bounds.y,
        TextAlign::End => bounds.y + bounds.h - height,
        TextAlign::Middle => bounds.y + (bounds.h - height) / 2.0,
    };
    let mut rows = Vec::new();
    for block in &layout.blocks {
        let available = bounds.w - block.left - block.right;
        let line_end = text[block.line.from..].find('\n').map_or(text.len(), |i| block.line.from + i);
        if block.rows.is_empty() {
            let left = bounds.x
                + block.left
                + match frame.align {
                    TextAlign::Middle => available / 2.0,
                    TextAlign::End => available,
                    TextAlign::Start => 0.0,
                };
            rows.push(Row { top: top + block.y, height: block.h, left, start: block.line.from, end: line_end, pieces: Vec::new() });
            continue;
        }
        let count = block.rows.len();
        for (index, row) in block.rows.iter().enumerate() {
            let dx = bounds.x
                + block.left
                + if frame.align == TextAlign::Middle || row.display {
                    (available - row.width) / 2.0
                } else if frame.align == TextAlign::End {
                    available - row.width
                } else {
                    0.0
                };
            let pieces: Vec<Piece> = row
                .pieces
                .iter()
                .map(|p| Piece {
                    from: p.from,
                    text: if p.math.is_some() { String::new() } else { p.text.clone() },
                    x: dx + p.x,
                    font: p.font,
                })
                .collect();
            let start = if index == 0 { block.line.from } else { pieces.first().map_or(block.line.from, |p| p.from) };
            let end = if index + 1 == count { line_end } else { block.rows[index + 1].pieces.first().map_or(line_end, |p| p.from) };
            rows.push(Row { top: top + block.y + row.y, height: row.h, left: dx, start, end, pieces });
        }
    }
    if rows.is_empty() {
        let left = bounds.x
            + match frame.align {
                TextAlign::Middle => bounds.w / 2.0,
                TextAlign::End => bounds.w,
                TextAlign::Start => 0.0,
            };
        rows.push(Row { top, height: frame.pixels * LINE_HEIGHT, left, start: 0, end: 0, pieces: Vec::new() });
    }
    Some(FieldGeometry { rows, bounds })
}

impl FieldGeometry {
    /// The row holding `offset` (the later row at a wrap).
    fn row_of(&self, offset: usize) -> &Row {
        self.rows.iter().rev().find(|row| row.start <= offset).unwrap_or(&self.rows[0])
    }

    /// The x of `offset` on `row`.
    fn x_at(row: &Row, offset: usize) -> f64 {
        let mut x = row.left;
        for piece in &row.pieces {
            let end = piece.from + piece.text.len();
            if offset < piece.from {
                return x.max(row.left);
            }
            if offset <= end {
                let prefix = &piece.text[..floor(&piece.text, offset - piece.from)];
                return piece.x + measure(piece.font.face, piece.font.size, prefix);
            }
            x = piece.x + measure(piece.font.face, piece.font.size, &piece.text);
        }
        x
    }

    /// The caret at `offset`: its top-left and height.
    pub fn caret(&self, offset: usize) -> (Point, f64) {
        let row = self.row_of(offset);
        (Point { x: Self::x_at(row, offset), y: row.top }, row.height)
    }

    /// Rectangles covering the selection `from..to`, one per row.
    pub fn selection_rects(&self, from: usize, to: usize) -> Vec<Rect> {
        let (from, to) = (from.min(to), from.max(to));
        let mut rects = Vec::new();
        for row in &self.rows {
            if to < row.start || from > row.end || from == to {
                continue;
            }
            let x0 = Self::x_at(row, from.max(row.start));
            let x1 = if to > row.end { Self::x_at(row, row.end) + 4.0 } else { Self::x_at(row, to) };
            rects.push(Rect { x: x0, y: row.top, w: (x1 - x0).max(0.0), h: row.height });
        }
        rects
    }

    /// The text offset nearest a point in the shape's frame.
    pub fn offset_at(&self, point: Point) -> usize {
        let row = self.rows.iter().find(|row| point.y < row.top + row.height).unwrap_or_else(|| self.rows.last().expect("a row"));
        let mut best = (row.start, f64::INFINITY);
        let mut consider = |offset: usize| {
            let distance = (Self::x_at(row, offset) - point.x).abs();
            if distance < best.1 {
                best = (offset, distance);
            }
        };
        consider(row.start);
        consider(row.end);
        for piece in &row.pieces {
            for (i, _) in piece.text.char_indices().chain([(piece.text.len(), ' ')]) {
                consider(piece.from + i);
            }
        }
        best.0
    }

    /// The offset one row up or down from `offset`, keeping its x.
    pub fn vertical(&self, offset: usize, down: bool) -> Option<usize> {
        let index = self.rows.iter().rposition(|row| row.start <= offset)?;
        let target = if down { self.rows.get(index + 1)? } else { self.rows.get(index.checked_sub(1)?)? };
        let x = Self::x_at(&self.rows[index], offset);
        Some(Self { rows: vec![target.clone()], bounds: self.bounds }.offset_at(Point { x, y: target.top }))
    }
}

fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DrawColor, DrawDash, DrawFill, DrawSize};

    fn text_shape(text: &str) -> Shape {
        Shape {
            id: "t".into(),
            index: "a1".into(),
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            opacity: 1.0,
            color: DrawColor::Black,
            size: DrawSize::M,
            fill: DrawFill::None,
            dash: DrawDash::Draw,
            locked: false,
            groups: Vec::new(),
            frame: None,
            page: None,
            link: None,
            kind: ShapeKind::Text {
                text: text.into(),
                w: 400.0,
                h: 100.0,
                font: DrawFont::Draw,
                align: TextAlign::Start,
                auto_size: true,
                scale: 1.0,
            },
        }
    }

    #[test]
    fn carets_follow_the_revealed_source() {
        let text = "**bold** word\nsecond";
        let shape = text_shape(text);
        let geometry = field_geometry(&shape, text, (0, 0)).unwrap();
        // The caret's line shows its source: the asterisks take space.
        let (start, _) = geometry.caret(0);
        let (after_marks, _) = geometry.caret(2);
        assert!(after_marks.x > start.x);
        let (second, h) = geometry.caret(text.len());
        assert!(second.y > start.y && h > 20.0);
        assert_eq!(geometry.offset_at(Point { x: 0.0, y: second.y + 2.0 }), 14);
        assert_eq!(geometry.vertical(16, false).map(|o| o <= 13), Some(true));
        assert_eq!(geometry.selection_rects(0, 16).len(), 2);
        // Away from the caret, the second line's syntax would hide; with the caret there, the first line's does.
        let hidden = field_geometry(&shape, text, (16, 16)).unwrap();
        assert!(hidden.caret(8).0.x < geometry.caret(8).0.x);
    }
}
