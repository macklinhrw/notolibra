//! Text layout shared by the canvas, embed previews, SVG/PNG export and the
//! text field: a port of `src/drawings/text.ts`. Plain text (frame titles)
//! wraps by words; Markdown text lays out line by line from
//! [`markdown_lines`], each source line a block of wrapped rows of styled
//! pieces, with the field's CSS metrics so text stays in place when editing
//! starts and ends.
//!
//! Widths come from [`canvas_core::text`], the canvas's `measureText`: each
//! whitespace-separated token is measured on its own, as the TypeScript does,
//! so wrapping decisions match the Electron app's for the same fonts.

use crate::markdown::{BOLD, CODE, ITALIC, Line, MATH_ERROR, markdown_lines};
use crate::math::{DISPLAY_PAD, MATH_SCALE, MathLayout, typeset};
use canvas_core::text::{Face, Family, FontMetrics, measure, metrics};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

pub const LINE_HEIGHT: f64 = 1.35;

/// The face family of a drawing font (`fontFamilies`).
pub fn family(font: crate::model::DrawFont) -> Family {
    use crate::model::DrawFont;
    match font {
        DrawFont::Draw => Family::Draw,
        DrawFont::Sans => Family::Sans,
        DrawFont::Serif => Family::Serif,
        DrawFont::Mono => Family::Mono,
    }
}

/// `fontPixels`: the text size of a shape's size style, times its scale.
pub fn font_pixels(size: crate::model::DrawSize, scale: f64) -> f64 {
    crate::model::font_size(size) * scale
}
pub const LABEL_PADDING: f64 = 12.0;

/// Markdown metrics in ems of the text size, shared with the text field. List indents and
/// marker widths come from the note editor in pixels at 16px, so they scale by `pixels / 16`.
pub mod metrics_em {
    pub const HEADING_TOP: f64 = 0.25;
    pub const HEADING_BOTTOM: f64 = 0.5;
    pub const LIST_PAD: f64 = 0.125;
    pub const QUOTE_BAR: f64 = 0.125;
    pub const QUOTE_INDENT: f64 = 1.0;
    pub const CODE: f64 = 0.85;
    pub const CODE_PAD: f64 = 0.5;
    pub const EDGE: f64 = 0.5;
    pub const BULLET: f64 = 0.4;
    pub const BULLET_INSET: f64 = 0.3;
    pub const BOX: f64 = 1.0;
}
use metrics_em as m;

fn round2(value: f64) -> f64 {
    let scaled = value * 100.0;
    let floor = scaled.floor();
    (if scaled - floor >= 0.5 { floor + 1.0 } else { floor }) / 100.0
}

/// The CSS font of a run: its face and its pixel size (`500 24px 'Shantell Sans'`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    pub face: Face,
    pub size: f64,
}

/// `cssFont(font, pixels)`: weight 500.
pub fn css_font(family: Family, pixels: f64) -> Font {
    Font { face: Face::new(family, 500, false), size: pixels }
}

/// `markdownFont`: bold and italic faces, and the code font at 0.85em for code.
pub fn markdown_font(family: Family, pixels: f64, flags: u16) -> Font {
    if flags & CODE != 0 {
        return Font { face: Face::new(Family::Mono, 500, false), size: round2(pixels * m::CODE) };
    }
    Font { face: Face::new(family, if flags & BOLD != 0 { 700 } else { 500 }, flags & ITALIC != 0), size: pixels }
}

fn width_in(text: &str, font: Font) -> f64 {
    measure(font.face, font.size, text)
}

fn font_metrics(font: Font) -> FontMetrics {
    metrics(font.face, font.size)
}

/// Lines of plain text, their measured extent and line height.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLayout {
    pub lines: Vec<String>,
    pub width: f64,
    pub height: f64,
    pub line: f64,
    pub pixels: f64,
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// `text.split(/(\s+)/)` without empty strings: words and the whitespace between them.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut space: Option<bool> = None;
    for (i, c) in text.char_indices() {
        let now = is_space(c);
        if space.is_some_and(|was| was != now) {
            out.push(&text[start..i]);
            start = i;
        }
        space = Some(now);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `layoutText`: plain text, wrapped to `max_width` when given.
pub fn layout_text(text: &str, family: Family, pixels: f64, max_width: Option<f64>) -> TextLayout {
    let font = css_font(family, pixels);
    let mut lines = Vec::new();
    let mut widest: f64 = 0.0;
    let mut push = |lines: &mut Vec<String>, line: &str| {
        widest = widest.max(width_in(line, font));
        lines.push(line.to_owned());
    };
    for paragraph in text.split('\n') {
        let Some(max_width) = max_width else {
            push(&mut lines, paragraph);
            continue;
        };
        let mut current = String::new();
        for word in tokens(paragraph) {
            let next = format!("{current}{word}");
            if current.is_empty() || width_in(&next, font) <= max_width {
                current = next;
                continue;
            }
            if !current.trim_matches(is_space).is_empty() {
                push(&mut lines, current.trim_end_matches(is_space));
            }
            current = if word.chars().all(is_space) { String::new() } else { word.to_owned() };
            // Break words longer than the line by characters.
            while !current.is_empty() && width_in(&current, font) > max_width && current.chars().count() > 1 {
                let chars: Vec<(usize, char)> = current.char_indices().collect();
                let mut cut = chars.len() - 1;
                while cut > 1 && width_in(&current[..chars[cut].0], font) > max_width {
                    cut -= 1;
                }
                let at = chars[cut].0;
                push(&mut lines, &current[..at]);
                current = current[at..].to_owned();
            }
        }
        push(&mut lines, current.trim_end_matches(is_space));
    }
    let line = pixels * LINE_HEIGHT;
    TextLayout { width: widest.ceil(), height: (lines.len() as f64 * line).ceil(), lines, line, pixels }
}

/// A styled run, or a typeset formula (`math`, sized in ems of `size`, the math's pixel size).
#[derive(Clone, Debug)]
pub struct Piece {
    pub text: String,
    pub x: f64,
    pub w: f64,
    pub flags: u16,
    pub font: Font,
    /// The run's text size: the code size for code, else the text size (the math size for math).
    pub size: f64,
    pub target: Option<String>,
    pub from: usize,
    pub math: Option<Arc<MathLayout>>,
}

/// One visual row: `y` and `baseline` relative to its block. Formulas can make a row taller;
/// display math has a centered row of its own.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub y: f64,
    pub h: f64,
    pub baseline: f64,
    pub width: f64,
    pub pieces: Vec<Piece>,
    pub display: bool,
}

/// One source line: `left`/`right` inset its rows (quotes, lists, code), `size` is its text size.
#[derive(Clone, Debug)]
pub struct Block {
    pub y: f64,
    pub h: f64,
    pub row: f64,
    pub left: f64,
    pub right: f64,
    pub size: f64,
    pub metrics: FontMetrics,
    pub line: Line,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug)]
pub struct MarkdownLayout {
    pub blocks: Vec<Block>,
    pub width: f64,
    pub height: f64,
    pub pixels: f64,
}

type LayoutKey = (Family, u64, Option<u64>, String, Option<(usize, usize)>);
thread_local! {
    static LAYOUTS: RefCell<HashMap<LayoutKey, Arc<MarkdownLayout>>> = RefCell::new(HashMap::new());
}

/// `layoutMarkdown`: Markdown text line by line, wrapping to `max_width` when given.
/// Alignment is applied when painting.
pub fn layout_markdown(text: &str, family: Family, pixels: f64, max_width: Option<f64>) -> Arc<MarkdownLayout> {
    let key = (family, pixels.to_bits(), max_width.map(f64::to_bits), text.to_owned(), crate::markdown::reveal());
    if let Some(hit) = LAYOUTS.with_borrow(|cache| cache.get(&key).cloned()) {
        return hit;
    }
    let layout = Arc::new(build_markdown(text, family, pixels, max_width));
    LAYOUTS.with_borrow_mut(|cache| {
        if cache.len() > 4000 {
            cache.clear();
        }
        cache.insert(key, layout.clone());
    });
    layout
}

fn build_markdown(text: &str, family: Family, pixels: f64, max_width: Option<f64>) -> MarkdownLayout {
    let unit = pixels / 16.0;
    let mut blocks = Vec::new();
    let (mut y, mut widest) = (0.0f64, 0.0f64);
    for line in markdown_lines(text).iter() {
        if line.hidden {
            continue;
        }
        let size = if line.code { pixels * m::CODE } else { pixels };
        let row = size * LINE_HEIGHT;
        let base = if line.heading.is_some() { BOLD } else { 0 };
        let bar = if line.quote { pixels * m::QUOTE_BAR } else { 0.0 };
        // Later rules win in the field's CSS: code padding over list indents over quote padding.
        let left = bar
            + if line.code {
                size * m::CODE_PAD
            } else if let Some(list) = &line.list {
                (list.indent + list.width) * unit
            } else if line.quote {
                pixels * m::QUOTE_INDENT
            } else {
                0.0
            };
        let right = if line.code { size * m::CODE_PAD } else { 0.0 };
        // Item lines are padded; continuation lines of an item aren't.
        let marker = line.list.as_ref().is_some_and(|list| list.marker.is_some());
        let top = if line.heading.is_some() {
            pixels * m::HEADING_TOP
        } else if marker {
            pixels * m::LIST_PAD
        } else {
            0.0
        };
        let bottom = if line.heading.is_some() {
            pixels * m::HEADING_BOTTOM
        } else if marker {
            pixels * m::LIST_PAD
        } else {
            0.0
        };
        let metrics = font_metrics(if line.code { markdown_font(family, pixels, CODE) } else { markdown_font(family, pixels, base) });
        let available = match max_width {
            None => f64::INFINITY,
            Some(width) => (width - left - right).max(1.0),
        };
        let mut rows = if line.edge { Vec::new() } else { wrap_row(line, family, pixels, base, available) };
        // Each row is a CSS line box: the text's strut, grown by any formula taller or deeper than it.
        let above = (row - metrics.ascent - metrics.descent) / 2.0 + metrics.ascent;
        let pad = pixels * DISPLAY_PAD;
        let mut cursor = top;
        for item in &mut rows {
            let (mut over, mut under) = (above, row - above);
            for piece in &item.pieces {
                if let Some(math) = &piece.math {
                    over = over.max(math.height * piece.size);
                    under = under.max(math.depth * piece.size);
                }
            }
            if item.display {
                over += pad;
                under += pad;
            }
            item.y = cursor;
            item.baseline = cursor + over;
            item.h = over + under;
            cursor += item.h;
            widest = widest.max(left + item.width + right);
        }
        let h = if line.edge { size * m::EDGE } else { (if rows.is_empty() { top + row } else { cursor }) + bottom };
        if rows.is_empty() || line.rule {
            widest = widest.max(left + right);
        }
        blocks.push(Block { y, h, row, left, right, size, metrics, line: line.clone(), rows });
        y += h;
    }
    MarkdownLayout { blocks, width: widest.ceil(), height: y.ceil(), pixels }
}

#[derive(Clone)]
struct Token {
    piece: Piece,
    space: bool,
    display: bool,
}

/// Wraps a line's styled spans at spaces, breaking words longer than the row by characters.
fn wrap_row(line: &Line, family: Family, pixels: f64, base: u16, available: f64) -> Vec<Row> {
    let wrapping = available != f64::INFINITY;
    let mut tokens: Vec<Token> = Vec::new();
    for span in &line.spans {
        let mut flags = span.flags | base;
        let font = if line.code { markdown_font(family, pixels, CODE) } else { markdown_font(family, pixels, flags) };
        if let Some(formula) = &span.math {
            // A formula is one unbreakable piece; an invalid one keeps its source, in the error color.
            match typeset(&formula.source, formula.display) {
                Ok(layout) => {
                    tokens.push(Token {
                        piece: Piece {
                            text: String::new(),
                            x: 0.0,
                            w: layout.width * pixels * MATH_SCALE,
                            flags,
                            font,
                            size: pixels * MATH_SCALE,
                            target: None,
                            from: span.from,
                            math: Some(layout),
                        },
                        space: false,
                        display: formula.display,
                    });
                    continue;
                }
                Err(_) => flags |= MATH_ERROR,
            }
        }
        let size = if line.code || flags & CODE != 0 { pixels * m::CODE } else { pixels };
        let mut from = span.from;
        for part in tokens_of(&span.text) {
            tokens.push(Token {
                piece: Piece {
                    text: part.to_owned(),
                    x: 0.0,
                    w: width_in(part, font),
                    flags,
                    font,
                    size,
                    target: span.target.clone(),
                    from,
                    math: None,
                },
                space: part.starts_with(is_space),
                display: false,
            });
            from += part.len();
        }
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut row = Row::default();
    let add = |row: &mut Row, token: &Token| {
        if let Some(last) = row.pieces.last_mut()
            && last.math.is_none()
            && token.piece.math.is_none()
            && last.font == token.piece.font
            && last.flags == token.piece.flags
            && last.target == token.piece.target
        {
            // Neighbouring stretches in one style paint as one run.
            last.text.push_str(&token.piece.text);
            last.w += token.piece.w;
        } else {
            let mut piece = token.piece.clone();
            piece.x = row.width;
            row.pieces.push(piece);
        }
        row.width += token.piece.w;
    };
    let push = |rows: &mut Vec<Row>, row: &mut Row| {
        // Spaces at a wrap hang past the row, as with CSS pre-wrap.
        if let Some(last) = row.pieces.last_mut()
            && last.text.ends_with(is_space)
        {
            last.text = last.text.trim_end_matches(is_space).to_owned();
            if last.text.is_empty() {
                row.pieces.pop();
            } else {
                last.w = width_in(&last.text, last.font);
            }
            row.width = row.pieces.last().map_or(0.0, |end| end.x + end.w);
        }
        rows.push(std::mem::take(row));
    };
    let measured = |token: &Token, text: &str, from: usize| Token {
        piece: Piece { text: text.to_owned(), from, w: width_in(text, token.piece.font), ..token.piece.clone() },
        ..token.clone()
    };
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].display {
            if !row.pieces.is_empty() {
                push(&mut rows, &mut row);
            }
            add(&mut row, &tokens[i]);
            i += 1;
            row.display = true;
            push(&mut rows, &mut row);
            continue;
        }
        if tokens[i].space {
            let token = &tokens[i];
            i += 1;
            if row.pieces.is_empty() && !rows.is_empty() {
                continue;
            }
            if !row.pieces.is_empty() && row.width + token.piece.w > available {
                push(&mut rows, &mut row);
                continue;
            }
            add(&mut row, token);
            continue;
        }
        let mut end = i;
        let mut word = 0.0;
        while end < tokens.len() && !tokens[end].space {
            word += tokens[end].piece.w;
            end += 1;
        }
        if !row.pieces.is_empty() && row.width + word > available {
            push(&mut rows, &mut row);
        }
        for k in i..end {
            let mut token = Some(tokens[k].clone());
            while let Some(current) = token.take() {
                if row.width + current.piece.w <= available {
                    add(&mut row, &current);
                    break;
                }
                if current.piece.math.is_some() {
                    if !row.pieces.is_empty() {
                        push(&mut rows, &mut row);
                    }
                    add(&mut row, &current);
                    break;
                }
                // The longest prefix that fits, in characters (the TypeScript counts UTF-16 units and steps back over a split surrogate pair; characters can't split).
                let bounds: Vec<usize> = current.piece.text.char_indices().map(|(i, _)| i).chain([current.piece.text.len()]).collect();
                let chars = bounds.len() - 1;
                let mut cut = chars.saturating_sub(1);
                while cut > 0 && width_in(&current.piece.text[..bounds[cut]], current.piece.font) > available - row.width {
                    cut -= 1;
                }
                if cut == 0 {
                    if !row.pieces.is_empty() {
                        push(&mut rows, &mut row);
                        token = Some(current);
                        continue;
                    }
                    cut = 1.min(chars);
                }
                let at = bounds[cut];
                add(&mut row, &measured(&current, &current.piece.text[..at], current.piece.from));
                if at < current.piece.text.len() {
                    token = Some(measured(&current, &current.piece.text[at..], current.piece.from + at));
                    push(&mut rows, &mut row);
                }
            }
        }
        i = end;
    }
    if row.pieces.is_empty() && rows.last().is_some_and(|r| r.display) {
        return rows;
    }
    if wrapping || row.pieces.is_empty() {
        push(&mut rows, &mut row);
    } else {
        rows.push(row);
    }
    rows
}

fn tokens_of(text: &str) -> Vec<&str> {
    tokens(text)
}

/// Size of free text: auto-sized to its content, or wrapped to a fixed width.
pub fn measure_text_shape(text: &str, family: Family, pixels: f64, fixed_width: Option<f64>) -> (f64, f64) {
    let layout = layout_markdown(if text.is_empty() { " " } else { text }, family, pixels, fixed_width);
    (fixed_width.unwrap_or(0.0).max(layout.width + 2.0).max(pixels * 0.6), layout.height.max(pixels * LINE_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_plain_text_by_words_and_long_words_by_characters() {
        let layout = layout_text("hello wonderful world\nsecond", Family::Draw, 24.0, Some(140.0));
        assert!(layout.lines.len() >= 3, "{:?}", layout.lines);
        assert_eq!(layout.lines.last().unwrap(), "second");
        assert!(layout.width <= 140.0 + 1.0);
        // As in the TypeScript, only a word that follows another breaks by characters.
        let long = layout_text("ab abcdefghijklmnopqrstuvwxyz", Family::Sans, 20.0, Some(60.0));
        assert!(long.lines.len() > 2 && long.lines.iter().all(|line| !line.is_empty()));
        assert_eq!(layout_text("a\nb", Family::Draw, 10.0, None).height, (2.0 * 13.5f64).ceil());
    }

    // tests/drawings.test.ts "lays out headings, hanging list indents and words that span styles".
    #[test]
    fn lays_out_headings_lists_and_styled_words() {
        let layout = layout_markdown("# Head\n- item that wraps onto more rows\nplain **bo**ld", Family::Draw, 16.0, Some(150.0));
        let [heading, item, plain] = &layout.blocks[..] else { panic!("{}", layout.blocks.len()) };
        assert_eq!(heading.rows[0].pieces[0].font.face.weight, 700);
        assert!(heading.h > heading.row);
        assert_eq!(item.left, (0.0 + 20.0) * 1.0);
        assert!(item.rows.len() >= 2 && item.rows.iter().all(|row| row.width <= 150.0 - item.left + 0.01));
        // "**bo**ld" stays one word across two styles.
        assert_eq!(plain.rows.len(), 1);
        assert_eq!(plain.rows[0].pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["plain ", "bo", "ld"]);
        assert_eq!(layout.height, (heading.h + item.h + plain.h).ceil());
    }

    #[test]
    fn formulas_grow_rows_and_display_math_takes_its_own_row() {
        let plain = layout_markdown("x", Family::Draw, 20.0, None);
        let inline = layout_markdown("$\\frac{a}{b}$", Family::Draw, 20.0, None);
        assert!(inline.blocks[0].rows[0].h > plain.blocks[0].rows[0].h);
        let display = layout_markdown("$$x^2$$", Family::Draw, 20.0, Some(300.0));
        assert!(display.blocks[0].rows[0].display);
        let broken = layout_markdown("$\\frac{$", Family::Draw, 20.0, None);
        assert!(broken.blocks[0].rows[0].pieces[0].flags & MATH_ERROR != 0);
        let (w, h) = measure_text_shape("", Family::Draw, 24.0, None);
        assert!(w >= 24.0 * 0.6 && h == (24.0 * LINE_HEIGHT).ceil());
    }
}
