//! A figure's rich label (`f.label`, docs/learn-explainer-format.md →
//! Shapes): the format's inline HTML (bold, italic, colours, `code`,
//! `$math$`, sub and sup) wrapped to a width, in the interface font.
//!
//! One layout serves the engine's `host.measureHtml` and the painter, so
//! the box a page is told is the box drawn. It is made without a window
//! (the engine measures while a figure's script runs): words shaped by a
//! text system of this module's own (the widths the painter's shaping
//! gives), formulas by the `math` crate's own metrics; the painter then
//! shapes each word and typesets each formula where the layout put it.
//! Layouts are kept by their HTML, width and size.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use gpui_kit::*;
use learn::explainer::doc::{self, Colour, Inline};

use super::engine::Fonts;
use super::palette::Palette;

/// A label's line height, as a multiple of its font size (`browser.js`'s `.label`).
const LINE: f32 = 1.4;
/// Inline code's size as a fraction of the text's.
const CODE: f32 = 0.85;

#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    underline: bool,
    /// −1 subscript, +1 superscript.
    script: i8,
    colour: Option<Colour>,
}

#[derive(Clone, Debug)]
enum Token {
    Word(String, Look),
    Space,
    Math(String, Option<Colour>),
    Break,
}

#[derive(Clone, Debug)]
enum Piece {
    /// `rise`: how far above the baseline (a superscript's).
    Word {
        x: f32,
        text: SharedString,
        look: Look,
        size: f32,
        rise: f32,
    },
    Math {
        x: f32,
        tex: String,
        colour: Option<Colour>,
    },
}

#[derive(Clone, Debug, Default)]
struct Line {
    /// The baseline, from the label's top.
    baseline: f32,
    width: f32,
    pieces: Vec<Piece>,
}

/// A label laid out at its own size (the figure's units).
#[derive(Debug, Default)]
pub struct Laid {
    /// The box: the width asked for, or the longest line's.
    pub width: f32,
    pub height: f32,
    /// The text's size.
    size: f32,
    lines: Vec<Line>,
}

fn tokens(inlines: &[Inline], look: &Look, out: &mut Vec<Token>) {
    for inline in inlines {
        let with = |change: &dyn Fn(&mut Look)| {
            let mut next = look.clone();
            change(&mut next);
            next
        };
        match inline {
            Inline::Text(text) => {
                let mut rest = text.as_str();
                while !rest.is_empty() {
                    let space = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
                    if space > 0 {
                        out.push(Token::Space);
                        rest = &rest[space..];
                        continue;
                    }
                    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    out.push(Token::Word(rest[..end].to_owned(), look.clone()));
                    rest = &rest[end..];
                }
            }
            Inline::Bold(inner) => tokens(inner, &with(&|l| l.bold = true), out),
            Inline::Italic(inner) => tokens(inner, &with(&|l| l.italic = true), out),
            Inline::Code(inner) | Inline::Kbd(inner) => tokens(inner, &with(&|l| l.code = true), out),
            Inline::Colour(colour, inner) => tokens(inner, &with(&|l| l.colour = Some(*colour)), out),
            Inline::Sub(inner) => tokens(inner, &with(&|l| l.script = -1), out),
            Inline::Sup(inner) => tokens(inner, &with(&|l| l.script = 1), out),
            Inline::Strike(inner) => tokens(inner, &with(&|l| l.strike = true), out),
            Inline::Underline(inner) => tokens(inner, &with(&|l| l.underline = true), out),
            // A label isn't text to click: a link's words are drawn as words.
            Inline::Link { inlines, .. } | Inline::Term { inlines, .. } => tokens(inlines, look, out),
            Inline::Math(tex) => out.push(Token::Math(tex.clone(), look.colour)),
            Inline::Break => out.push(Token::Break),
        }
    }
}

fn font_of(look: &Look, fonts: &Fonts) -> Font {
    fonts.font(if look.code { "mono" } else { "sans" }, if look.bold { FontWeight::BOLD } else { FontWeight::NORMAL }, look.italic)
}

fn size_of(look: &Look, size: f32) -> f32 {
    let base = if look.code { size * CODE } else { size };
    if look.script != 0 { base * 0.75 } else { base }
}

/// A formula's size beside text of `size`, as the painter typesets it.
fn math_size(size: f32) -> f32 {
    size * super::paint::MATH_SCALE
}

fn lay_out(html: &str, width: Option<f32>, size: f32, fonts: &Fonts, text: &TextSystem, shaper: &WindowTextSystem) -> Laid {
    let mut list = Vec::new();
    tokens(&doc::parse_inline_fragment(html, &BTreeMap::new()), &Look::default(), &mut list);
    // A word's width as it will be drawn: shaped (the system font tracks its letters by size, which their advances alone don't show).
    let advance = |look: &Look, word: &str| -> f32 {
        let run = TextRun {
            len: word.len(),
            font: font_of(look, fonts),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(shaper.shape_line(word.to_owned().into(), px(size_of(look, size)), &[run], None).width)
    };
    let base = text.resolve_font(&font_of(&Look::default(), fonts));
    let (text_ascent, text_descent) = (f32::from(text.ascent(base, px(size))), f32::from(text.descent(base, px(size))).abs());
    let space = advance(&Look::default(), " ");
    // Runs of pieces with no space between them move together: a line breaks only at a space.
    #[derive(Default)]
    struct Chunk {
        pieces: Vec<Piece>,
        width: f32,
        ascent: f32,
        descent: f32,
        /// The space before it on its line.
        gap: f32,
    }
    let limit = width.unwrap_or(f32::MAX);
    // Ends the chunk being gathered: onto the line if it fits, else onto a new one.
    fn close(chunk: &mut Chunk, lines: &mut Vec<Vec<Chunk>>, used: &mut f32, spaced: &mut bool, space: f32, limit: f32) {
        if chunk.pieces.is_empty() {
            return;
        }
        let mut done = std::mem::take(chunk);
        let line = lines.last_mut().expect("a label has a line");
        let gap = if !line.is_empty() && *spaced { space } else { 0. };
        if !line.is_empty() && *used + gap + done.width > limit {
            *used = done.width;
            lines.push(vec![done]);
        } else {
            done.gap = gap;
            *used += gap + done.width;
            line.push(done);
        }
        *spaced = false;
    }
    let mut lines: Vec<Vec<Chunk>> = vec![Vec::new()];
    let (mut chunk, mut used, mut spaced) = (Chunk::default(), 0f32, false);
    for token in list {
        match token {
            Token::Space => {
                close(&mut chunk, &mut lines, &mut used, &mut spaced, space, limit);
                spaced = true;
            }
            Token::Break => {
                close(&mut chunk, &mut lines, &mut used, &mut spaced, space, limit);
                lines.push(Vec::new());
                (used, spaced) = (0., false);
            }
            Token::Word(word, look) => {
                let (w, at) = (advance(&look, &word), size_of(&look, size));
                let rise = match look.script {
                    1 => size * 0.35,
                    -1 => -size * 0.15,
                    _ => 0.,
                };
                chunk.pieces.push(Piece::Word { x: chunk.width, text: word.into(), look, size: at, rise });
                chunk.width += w;
            }
            Token::Math(tex, colour) => {
                let em = (math_size(size) * crate::editor::math::KATEX_EM) as f64;
                let (w, ascent, descent) = match math::typeset(&Palette::tex(&tex), false, &math::layout::LayoutOptions::new(em), None) {
                    math::Typeset::Math(l) => (l.width as f32, l.line_ascent as f32, l.line_descent as f32),
                    _ => (advance(&Look::default(), &tex), text_ascent, text_descent),
                };
                chunk.pieces.push(Piece::Math { x: chunk.width, tex, colour });
                chunk.width += w;
                chunk.ascent = chunk.ascent.max(ascent);
                chunk.descent = chunk.descent.max(descent);
            }
        }
    }
    close(&mut chunk, &mut lines, &mut used, &mut spaced, space, limit);
    // Each line's box: the label's line height, taller for a tall formula.
    let mut laid = Laid { size, ..Laid::default() };
    let mut top = 0.;
    let mut widest = 0f32;
    for chunks in lines {
        let (mut ascent, mut descent) = (text_ascent, text_descent);
        let mut line = Line::default();
        let mut x = 0.;
        for chunk in chunks {
            ascent = ascent.max(chunk.ascent);
            descent = descent.max(chunk.descent);
            x += chunk.gap;
            for piece in chunk.pieces {
                line.pieces.push(match piece {
                    Piece::Word { x: at, text, look, size, rise } => Piece::Word { x: x + at, text, look, size, rise },
                    Piece::Math { x: at, tex, colour } => Piece::Math { x: x + at, tex, colour },
                });
            }
            x += chunk.width;
        }
        line.width = x;
        let natural = ascent + descent;
        let height = (size * LINE).max(natural + 2.);
        line.baseline = top + (height - natural) / 2. + ascent;
        top += height;
        widest = widest.max(line.width);
        laid.lines.push(line);
    }
    laid.width = width.unwrap_or(widest.ceil());
    laid.height = top.ceil();
    laid
}

type Key = (String, Option<u32>, u32);

thread_local! {
    /// Layouts by HTML, width and size, in the fonts they were made with.
    static LAID: RefCell<(Option<(SharedString, SharedString)>, HashMap<Key, Rc<Laid>>)> = RefCell::new((None, HashMap::new()));
    /// The text system words are shaped with to measure them. It has no window to end its frames, so
    /// it keeps every line it shaped: it is let go with the layouts, and made again.
    static SHAPER: RefCell<Option<WindowTextSystem>> = const { RefCell::new(None) };
}

/// The label's layout: kept, or made now.
pub fn laid(html: &str, width: Option<f32>, size: f32, fonts: &Fonts, text: &std::sync::Arc<TextSystem>) -> Rc<Laid> {
    let key: Key = (html.to_owned(), width.map(f32::to_bits), size.to_bits());
    LAID.with(|cache| {
        let mut cache = cache.borrow_mut();
        let families = (fonts.sans.clone(), fonts.mono.clone());
        if cache.0.as_ref() != Some(&families) || cache.1.len() > 600 {
            cache.1.clear();
            cache.0 = Some(families);
            SHAPER.with(|shaper| shaper.borrow_mut().take());
        }
        if let Some(found) = cache.1.get(&key) {
            return found.clone();
        }
        let made = SHAPER.with(|shaper| {
            let mut shaper = shaper.borrow_mut();
            let shaper = shaper.get_or_insert_with(|| WindowTextSystem::new(text.clone()));
            Rc::new(lay_out(html, width, size, fonts, text, shaper))
        });
        cache.1.insert(key, made.clone());
        made
    })
}

/// A label's box as last laid out, if it has been (hit-testing has no text system).
pub fn kept_size(html: &str, width: Option<f32>, size: f32) -> Option<(f32, f32)> {
    let key: Key = (html.to_owned(), width.map(f32::to_bits), size.to_bits());
    LAID.with(|cache| cache.borrow().1.get(&key).map(|l| (l.width, l.height)))
}

/// Paints the label with its box's top left at `origin`, `k` window pixels
/// to a figure unit; lines sit in the box by `align` (0 left, 0.5 centred, 1 right).
#[allow(clippy::too_many_arguments)]
pub fn paint(
    laid: &Laid,
    origin: Point<Pixels>,
    k: f32,
    align: f32,
    color: Hsla,
    opacity: f32,
    palette: &Palette,
    fonts: &Fonts,
    window: &mut Window,
    cx: &mut App,
) {
    let tint = |colour: Option<Colour>| colour.and_then(|c| palette.class(c.name())).map_or(color, |c| c.opacity(opacity));
    for line in &laid.lines {
        let left = origin.x + px((laid.width - line.width) * align * k);
        let baseline = origin.y + px(line.baseline * k);
        for piece in &line.pieces {
            match piece {
                Piece::Word { x, text, look, size, rise } => {
                    let color = tint(look.colour);
                    let run = TextRun {
                        len: text.len(),
                        font: font_of(look, fonts),
                        color,
                        background_color: None,
                        underline: look.underline.then(|| UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false }),
                        strikethrough: look.strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(color) }),
                    };
                    let shaped = window.text_system().shape_line(text.clone(), px(size * k), &[run], None);
                    let at = point(left + px(x * k), baseline - px(rise * k) - shaped.ascent);
                    let _ = shaped.paint(at, shaped.ascent + shaped.descent, TextAlign::Left, None, window, cx);
                }
                Piece::Math { x, tex, colour } => {
                    let layout = crate::editor::math::with_shared(|cache| {
                        cache.layout(&Palette::tex(tex), false, px(math_size(laid.size) * k), tint(*colour), window)
                    });
                    crate::editor::math::paint(&layout, point(left + px(x * k), baseline), window);
                }
            }
        }
    }
}
