//! A paragraph of an explainer: styled text, inline code and inline math,
//! wrapped to its width and painted (the format's inlines,
//! docs/learn-explainer-native.md). Words are shaped one by one and placed
//! greedily, breaking only at spaces (a word glued to the next, as "x," after
//! a formula, moves with it); a formula is a box on the baseline, and a line
//! grows to hold a tall one. Links report clicks.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Right,
}

/// The paragraph's type.
#[derive(Clone, Debug)]
pub struct FlowStyle {
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub family: SharedString,
    pub color: Hsla,
    pub code_family: SharedString,
    /// Inline code's size as a fraction of the text's (`.8em`).
    pub code_scale: f32,
    pub code_background: Hsla,
    /// A chip's padding on each side (`padding: 1px 5px`).
    pub code_pad: Pixels,
    pub link_color: Hsla,
    pub weight: FontWeight,
    /// Formulas' size as a fraction of the text's ([`super::paint::MATH_SCALE`]).
    pub math_scale: f32,
    pub align: Align,
    /// As wide as its longest line (a button's label), not the room it has.
    pub fit: bool,
    /// Letters shown upper case (a kicker).
    pub upper: bool,
}

/// A run of text in one style.
#[derive(Clone, Debug, Default)]
pub struct Span {
    pub text: String,
    pub color: Option<Hsla>,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub underline: bool,
    /// The underline's colour (a link's own by default).
    pub underline_color: Option<Hsla>,
    /// The underline is dotted (a term link's, as the browser's `dotted`).
    pub dotted: bool,
    /// −1 subscript, +1 superscript.
    pub script: i8,
    /// The link it belongs to (an index the caller keeps).
    pub link: Option<usize>,
}

#[derive(Clone, Debug)]
pub enum Piece {
    Text(Span),
    Math { tex: String, color: Option<Hsla>, link: Option<usize> },
    Break,
}

type LinkHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
/// The link under the pointer changed: from, to (each a link and where its word was drawn).
type HoverHandler = Rc<dyn Fn(Option<(usize, Bounds<Pixels>)>, Option<(usize, Bounds<Pixels>)>, &mut Window, &mut App)>;

/// A paragraph to draw.
pub struct Flow {
    id: ElementId,
    pieces: Rc<Vec<Piece>>,
    style: FlowStyle,
    on_link: Option<LinkHandler>,
    on_hover: Option<HoverHandler>,
    /// Its text takes part in the page's selection.
    select: Option<(super::select::Slot, Hsla)>,
}

pub fn flow(id: impl Into<ElementId>, pieces: Vec<Piece>, style: FlowStyle) -> Flow {
    Flow { id: id.into(), pieces: Rc::new(pieces), style, on_link: None, on_hover: None, select: None }
}

impl Flow {
    pub fn on_link(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Flow {
        self.on_link = Some(Rc::new(handler));
        self
    }

    pub fn on_hover(
        mut self,
        handler: impl Fn(Option<(usize, Bounds<Pixels>)>, Option<(usize, Bounds<Pixels>)>, &mut Window, &mut App) + 'static,
    ) -> Flow {
        self.on_hover = Some(Rc::new(handler));
        self
    }

    /// Selectable as a unit of the page's selection, shown in `color`.
    pub fn selectable(mut self, slot: super::select::Slot, color: Hsla) -> Flow {
        self.select = Some((slot, color));
        self
    }
}

/// One placed piece of a line.
#[derive(Clone)]
enum Placed {
    /// `at`: where the word starts in the paragraph's text.
    /// Shared: the selection layer takes it each paint (a `ShapedLine` carries ~1.5 KB of inline runs).
    Word { line: Rc<ShapedLine>, x: Pixels, span: Rc<Span>, pad_left: Pixels, pad_right: Pixels, at: usize },
    /// `at..end`: the formula's `$…$` in the paragraph's text.
    Math { layout: Arc<crate::editor::math::MathLayout>, x: Pixels, link: Option<usize>, at: usize, end: usize },
}

impl Placed {
    fn x(&self) -> Pixels {
        match self {
            Placed::Word { x, pad_left, .. } => *x - *pad_left,
            Placed::Math { x, .. } => *x,
        }
    }

    fn shift(&mut self, by: Pixels) {
        match self {
            Placed::Word { x, .. } | Placed::Math { x, .. } => *x -= by,
        }
    }
}

#[derive(Clone, Default)]
struct Line {
    top: Pixels,
    ascent: Pixels,
    height: Pixels,
    width: Pixels,
    placed: Vec<Placed>,
}

#[derive(Default)]
struct Laid {
    lines: Vec<Line>,
    /// The text as copied: words with single spaces, formulas as `$TeX$`, breaks as newlines.
    text: String,
    height: Pixels,
    /// The longest line.
    widest: Pixels,
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

impl Flow {
    fn font(&self, span: &Span) -> Font {
        Font {
            family: if span.code { self.style.code_family.clone() } else { self.style.family.clone() },
            weight: if span.bold { FontWeight(FontWeight::BOLD.0.max(self.style.weight.0)) } else { self.style.weight },
            style: if span.italic { FontStyle::Italic } else { FontStyle::Normal },
            ..Font::default()
        }
    }

    fn size(&self, span: &Span) -> Pixels {
        let base = if span.code { self.style.font_size * self.style.code_scale } else { self.style.font_size };
        if span.script != 0 { base * 0.75 } else { base }
    }

    fn shape(&self, text: &str, span: &Span, window: &mut Window) -> ShapedLine {
        let style = &self.style;
        let color = span.color.unwrap_or(if span.link.is_some() { style.link_color } else { style.color });
        // Underlines are painted per run of words (`paint`), so they cross the spaces between them.
        let run = TextRun {
            len: text.len(),
            font: self.font(span),
            color,
            background_color: None,
            underline: None,
            strikethrough: span.strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(color) }),
        };
        window.text_system().shape_line(text.to_owned().into(), self.size(span), &[run], None)
    }

    /// A span's underline colour, if it has one: a link's own colour, unless it sets another.
    fn underline_of(&self, span: &Span) -> Option<(Hsla, bool)> {
        let color = span.color.unwrap_or(if span.link.is_some() { self.style.link_color } else { self.style.color });
        match (span.underline_color, span.underline || span.link.is_some()) {
            (Some(c), _) => Some((c, span.dotted)),
            (None, true) => Some((color, span.dotted)),
            (None, false) => None,
        }
    }

    /// Lays the pieces out at `width`.
    fn lay_out(&self, width: Pixels, window: &mut Window) -> Laid {
        let style = &self.style;
        let mut lines: Vec<Line> = vec![Line::default()];
        // A space waiting to go before the next word (dropped at a line's end).
        let mut pending_space: Option<Pixels> = None;
        // Where the current run of glued pieces (no space between them) starts on the line.
        let mut glue_start = 0usize;
        let mut copied = String::new();
        // Places a box `w` wide; gives its x on the (possibly new) line.
        let place = |lines: &mut Vec<Line>, pending_space: &mut Option<Pixels>, glue_start: &mut usize, w: Pixels| -> Pixels {
            let space = pending_space.take();
            let line = lines.last_mut().unwrap();
            if space.is_some() {
                *glue_start = line.placed.len();
            }
            let gap = if line.width > px(0.) { space.unwrap_or(px(0.)) } else { px(0.) };
            if line.width > px(0.) && line.width + gap + w > width {
                // Wrap, taking the glued run along when it doesn't start the line.
                let moved: Vec<Placed> =
                    if *glue_start > 0 && space.is_none() { line.placed.drain(*glue_start..).collect() } else { Vec::new() };
                if let Some(first) = moved.first() {
                    let from = first.x();
                    line.width = line.placed.last().map_or(px(0.), |p| match p {
                        Placed::Word { x, line: shaped, pad_right, .. } => *x + shaped.width + *pad_right,
                        Placed::Math { x, layout, .. } => *x + layout.width,
                    });
                    let mut next = Line::default();
                    for mut p in moved {
                        p.shift(from);
                        next.placed.push(p);
                    }
                    next.width = next.placed.last().map_or(px(0.), |p| match p {
                        Placed::Word { x, line: shaped, pad_right, .. } => *x + shaped.width + *pad_right,
                        Placed::Math { x, layout, .. } => *x + layout.width,
                    });
                    lines.push(next);
                } else {
                    lines.push(Line::default());
                }
                *glue_start = 0;
                let line = lines.last_mut().unwrap();
                let x = line.width;
                line.width += w;
                return x;
            }
            line.width += gap;
            let x = line.width;
            line.width += w;
            x
        };
        for piece in self.pieces.iter() {
            match piece {
                Piece::Break => {
                    lines.push(Line::default());
                    pending_space = None;
                    glue_start = 0;
                    copied.push('\n');
                }
                Piece::Math { tex, color, link } => {
                    if pending_space.is_some() && !copied.is_empty() && !copied.ends_with([' ', '\n']) {
                        copied.push(' ');
                    }
                    let at = copied.len();
                    copied.push('$');
                    copied.push_str(tex);
                    copied.push('$');
                    let tex = super::palette::Palette::tex(tex);
                    let layout = crate::editor::math::with_shared(|cache| {
                        cache.layout(&tex, false, style.font_size * style.math_scale, color.unwrap_or(style.color), window)
                    });
                    let x = place(&mut lines, &mut pending_space, &mut glue_start, layout.width);
                    lines.last_mut().unwrap().placed.push(Placed::Math { layout, x, link: *link, at, end: copied.len() });
                }
                Piece::Text(span) => {
                    let mut span = span.clone();
                    if style.upper {
                        span.text = span.text.to_uppercase();
                    }
                    let span = Rc::new(span);
                    let space_width = self.shape(" ", &span, window).width;
                    let pad = if span.code { style.code_pad } else { px(0.) };
                    // Words and the spaces between them.
                    let text = span.text.as_str();
                    let first_word = text.find(|c: char| !is_space(c));
                    let last_word_end = text.rfind(|c: char| !is_space(c)).map(|i| i + text[i..].chars().next().map_or(1, char::len_utf8));
                    let mut at = 0;
                    while at < text.len() {
                        let rest = &text[at..];
                        let space_end = rest.find(|c: char| !is_space(c)).unwrap_or(rest.len());
                        if space_end > 0 {
                            pending_space = Some(space_width);
                            at += space_end;
                            continue;
                        }
                        let word_end = rest.find(is_space).unwrap_or(rest.len());
                        let word = &rest[..word_end];
                        let (start, end) = (at, at + word_end);
                        at = end;
                        let shaped = self.shape(word, &span, window);
                        let pad_left = if Some(start) == first_word { pad } else { px(0.) };
                        let pad_right = if Some(end) == last_word_end { pad } else { px(0.) };
                        if pending_space.is_some() && !copied.is_empty() && !copied.ends_with([' ', '\n']) {
                            copied.push(' ');
                        }
                        let at = copied.len();
                        copied.push_str(word);
                        let x = place(&mut lines, &mut pending_space, &mut glue_start, pad_left + shaped.width + pad_right);
                        lines.last_mut().unwrap().placed.push(Placed::Word {
                            line: Rc::new(shaped),
                            x: x + pad_left,
                            span: span.clone(),
                            pad_left,
                            pad_right,
                            at,
                        });
                    }
                }
            }
        }
        // Each line's box: the type's line height, taller for a tall formula.
        let mut top = px(0.);
        let probe = self.shape("Hg", &Span::default(), window);
        let (text_ascent, text_descent) = (probe.ascent, probe.descent);
        let mut widest = px(0.);
        for line in &mut lines {
            let (mut ascent, mut descent) = (text_ascent, text_descent);
            for placed in &line.placed {
                if let Placed::Math { layout, .. } = placed {
                    ascent = ascent.max(layout.ascent);
                    descent = descent.max(layout.descent);
                }
            }
            let natural = ascent + descent;
            let height = style.line_height.max(natural + px(2.));
            line.top = top;
            // The text's half-leading, as CSS centres a line's content in its line height.
            let half = (style.line_height - (text_ascent + text_descent)).max(px(0.)) / 2.;
            line.ascent = if height > style.line_height { ascent + (height - natural) / 2. } else { half + text_ascent };
            line.height = height;
            top += height;
            widest = widest.max(line.width);
        }
        Laid { lines, text: copied, height: top, widest }
    }
}

pub struct FlowState {
    /// The layout painted: at the width the paragraph was given.
    laid: Rc<RefCell<Option<(Pixels, Rc<Laid>)>>>,
    /// Layouts at the widths asked for lately (layout measures a paragraph
    /// at more than one width a frame), kept between frames.
    kept: Rc<RefCell<Vec<(Pixels, Rc<Laid>)>>>,
}

/// Layouts kept per paragraph.
const KEPT: usize = 4;

impl Flow {
    /// The layout at `width`: kept, or laid out now (and kept).
    fn laid_at(&self, width: Pixels, kept: &RefCell<Vec<(Pixels, Rc<Laid>)>>, window: &mut Window) -> Rc<Laid> {
        if let Some((_, laid)) = kept.borrow().iter().find(|(w, _)| *w == width) {
            return laid.clone();
        }
        let laid = Rc::new(self.lay_out(width, window));
        let mut kept = kept.borrow_mut();
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((width, laid.clone()));
        laid
    }
}

impl IntoElement for Flow {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Flow {
    type RequestLayoutState = FlowState;
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        // The layout is kept between frames while the paragraph's pieces and
        // style stay the same (a figure changing redraws the page, but only
        // its own text lays out again).
        let key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}|{:?}", self.pieces, self.style).hash(&mut hasher);
            hasher.finish()
        };
        let kept: Rc<RefCell<Vec<(Pixels, Rc<Laid>)>>> = match id {
            Some(id) => window.with_element_state(id, |was: Option<(u64, Rc<RefCell<Vec<(Pixels, Rc<Laid>)>>>)>, _| {
                let kept = was.filter(|(k, _)| *k == key).map(|(_, kept)| kept).unwrap_or_default();
                (kept.clone(), (key, kept))
            }),
            None => Rc::default(),
        };
        let laid: Rc<RefCell<Option<(Pixels, Rc<Laid>)>>> = Rc::default();
        let slot = laid.clone();
        let store = kept.clone();
        let this = Flow {
            id: self.id.clone(),
            pieces: self.pieces.clone(),
            style: self.style.clone(),
            on_link: None,
            on_hover: None,
            select: None,
        };
        let fit = self.style.fit;
        let mut style = Style::default();
        if !fit {
            style.size.width = relative(1.).into();
        }
        style.flex_shrink = 1.;
        let id = window.request_measured_layout(style, move |known, available, window, _cx| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(w) => w,
                _ => px(10_000.),
            });
            let laid = this.laid_at(width, &store, window);
            let (height, widest) = (laid.height, laid.widest);
            *slot.borrow_mut() = Some((width, laid));
            size(if fit && known.width.is_none() { widest.ceil() } else { width }, height)
        });
        let _ = cx;
        (id, FlowState { laid, kept })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
        // Laid out at the width it was given (measured layouts can be skipped when cached).
        let mut cached = state.laid.borrow_mut();
        let fits = |w: Pixels, laid: &Laid| {
            w == bounds.size.width || (self.style.fit && laid.widest <= bounds.size.width + px(0.5) && w >= bounds.size.width)
        };
        if !cached.as_ref().is_some_and(|(w, laid)| fits(*w, laid)) {
            *cached = Some((bounds.size.width, self.laid_at(bounds.size.width, &state.kept, window)));
        }
        (self.on_link.is_some() || self.on_hover.is_some() || self.select.is_some())
            .then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let cached = state.laid.borrow();
        let Some((_, laid)) = cached.as_ref() else { return };
        let mut links: Vec<(Bounds<Pixels>, usize)> = Vec::new();
        // As a unit of the page's selection: registered with its glyphs' places, its selected part shown.
        let mut select_color = transparent_black();
        let mut selected: Option<Vec<Bounds<Pixels>>> = None;
        let mut found: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
        let mut selecting = None;
        if let Some((slot, color)) = &self.select {
            select_color = *color;
            let mut unit_runs = Vec::new();
            let mut unit_lines = Vec::new();
            for (n, line) in laid.lines.iter().enumerate() {
                let room = (bounds.size.width - line.width).max(px(0.));
                let offset = if self.style.align == Align::Right { room } else { px(0.) };
                unit_lines.push((bounds.origin.y + line.top, line.height));
                for placed in &line.placed {
                    match placed {
                        Placed::Word { line: shaped, x, at, .. } => unit_runs.push(super::select::Run {
                            start: *at,
                            end: at + shaped.len(),
                            line: n,
                            x: bounds.origin.x + offset + *x,
                            width: shaped.width,
                            shaped: Some(shaped.clone()),
                        }),
                        Placed::Math { layout, x, at, end, .. } => unit_runs.push(super::select::Run {
                            start: *at,
                            end: *end,
                            line: n,
                            x: bounds.origin.x + offset + *x,
                            width: layout.width,
                            shaped: None,
                        }),
                    }
                }
            }
            let unit = super::select::Unit {
                text: laid.text.clone(),
                joiner: slot.joiner,
                location: slot.location.clone(),
                bounds,
                lines: unit_lines,
                runs: unit_runs,
            };
            let mut layer = slot.layer.borrow_mut();
            found = layer.found_rects(slot.index, &unit);
            if let Some((a, b)) = layer.range_in(slot.index) {
                selected = Some(unit.rects(a, b));
            }
            layer.register(slot.index, unit);
            selecting = Some(slot.layer.clone());
        }
        // Off the page's view (scrolled away): registered for selection and
        // Find above, but nothing drawn, so a long page paints only what shows.
        let visible = window.content_mask().bounds.intersects(&bounds);
        for line in laid.lines.iter().filter(|_| visible) {
            let room = (bounds.size.width - line.width).max(px(0.));
            let offset = match self.style.align {
                Align::Left => px(0.),
                Align::Right => room,
            };
            let baseline = bounds.origin.y + line.top + line.ascent;
            // Code chips first: one per code span's words on the line.
            let mut i = 0;
            while i < line.placed.len() {
                let Placed::Word { span, line: shaped, x, pad_left, .. } = &line.placed[i] else {
                    i += 1;
                    continue;
                };
                if !span.code {
                    i += 1;
                    continue;
                }
                let start = *x - *pad_left;
                let (mut end, mut top, mut bottom) = (*x + shaped.width, baseline - shaped.ascent, baseline + shaped.descent);
                let mut j = i;
                while let Some(Placed::Word { span: next, line: s, x, pad_right, .. }) = line.placed.get(j) {
                    if !Rc::ptr_eq(next, span) {
                        break;
                    }
                    end = *x + s.width + *pad_right;
                    top = top.min(baseline - s.ascent);
                    bottom = bottom.max(baseline + s.descent);
                    j += 1;
                }
                let b = Bounds::new(point(bounds.origin.x + offset + start, top - px(1.)), size(end - start, bottom - top + px(2.)));
                window.paint_quad(fill(b, self.style.code_background).corner_radii(px(5.)));
                i = j;
            }
            // Underlines: one per run of words of the same link (or underlined span) on the line.
            let mut run: Option<(Pixels, Pixels, (Hsla, bool), (Option<usize>, usize))> = None;
            let mut runs = Vec::new();
            for placed in &line.placed {
                let mark = match placed {
                    Placed::Word { span, x, line: shaped, .. } => self.underline_of(span).map(|color| {
                        (*x, *x + shaped.width, color, (span.link, if span.link.is_some() { 0 } else { Rc::as_ptr(span) as usize }))
                    }),
                    Placed::Math { .. } => None,
                };
                match (run.take(), mark) {
                    (Some((start, _, color, key)), Some((_, end, c, k))) if key == k && color == c => run = Some((start, end, color, key)),
                    (previous, mark) => {
                        runs.extend(previous);
                        run = mark;
                    }
                }
            }
            runs.extend(run);
            for (start, end, (color, dotted), _) in runs {
                let (x0, y) = (bounds.origin.x + offset + start, baseline + self.style.font_size * 0.12);
                if dotted {
                    // Round dots, 1.5 px, every 3 px.
                    let mut x = x0;
                    while x + px(1.5) <= x0 + (end - start) {
                        window.paint_quad(fill(Bounds::new(point(x, y - px(0.25)), size(px(1.5), px(1.5))), color).corner_radii(px(0.75)));
                        x += px(3.);
                    }
                } else {
                    window.paint_quad(fill(Bounds::new(point(x0, y), size(end - start, px(1.))), color));
                }
            }
            let on_line = |r: &Bounds<Pixels>| {
                r.top() >= bounds.origin.y + line.top - px(0.5) && r.top() < bounds.origin.y + line.top + line.height - px(0.5)
            };
            for (rect, color) in found.iter().filter(|(r, _)| on_line(r)) {
                window.paint_quad(fill(*rect, *color).corner_radii(px(2.)));
            }
            if let Some(selected) = &selected {
                for rect in selected.iter().filter(|r| on_line(r)) {
                    window.paint_quad(fill(*rect, select_color));
                }
            }
            for placed in &line.placed {
                match placed {
                    Placed::Word { line: shaped, x, span, .. } => {
                        let shift = match span.script {
                            -1 => self.style.font_size * 0.25,
                            1 => -self.style.font_size * 0.4,
                            _ => px(0.),
                        };
                        let origin = point(bounds.origin.x + offset + *x, baseline - shaped.ascent + shift);
                        let _ = shaped.paint(origin, shaped.ascent + shaped.descent, TextAlign::Left, None, window, cx);
                        if let Some(link) = span.link {
                            links.push((Bounds::new(point(origin.x, bounds.origin.y + line.top), size(shaped.width, line.height)), link));
                        }
                    }
                    Placed::Math { layout, x, link, .. } => {
                        let origin = point(bounds.origin.x + offset + *x, baseline);
                        crate::editor::math::paint(layout, origin, window);
                        if let Some(link) = link {
                            links.push((Bounds::new(point(origin.x, bounds.origin.y + line.top), size(layout.width, line.height)), *link));
                        }
                    }
                }
            }
        }
        drop(cached);
        // Selectable text shows the text cursor (a link, the pointing hand).
        if selecting.is_some()
            && let Some(hitbox) = hitbox.as_ref()
            && hitbox.is_hovered(window)
            && !links.iter().any(|(b, _)| b.contains(&window.mouse_position()))
        {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
        }
        let links = Rc::new(links);
        if let (Some(handler), Some(hitbox)) = (self.on_hover.clone(), hitbox.clone()) {
            let under =
                |links: &[(Bounds<Pixels>, usize)], p: Point<Pixels>| links.iter().find(|(b, _)| b.contains(&p)).map(|(b, l)| (*l, *b));
            let shown = if hitbox.is_hovered(window) { under(&links, window.mouse_position()) } else { None };
            // The link under a still pointer, where it's drawn now (the page
            // may have scrolled under it): its card follows it.
            if let Some(now) = shown {
                let handler = handler.clone();
                window.on_next_frame(move |window, cx| handler(None, Some(now), window, cx));
            }
            let links = links.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let now = if hitbox.is_hovered(window) { under(&links, event.position) } else { None };
                if now.map(|n| n.0) != shown.map(|s| s.0) {
                    handler(shown, now, window, cx);
                }
            });
        }
        if let (Some(handler), Some(hitbox)) = (self.on_link.clone(), hitbox.clone()) {
            let over_link = links.iter().any(|(b, _)| b.contains(&window.mouse_position()));
            if over_link && hitbox.is_hovered(window) {
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            }
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                // A drag that selected text isn't a click on the link it ended on.
                if selecting.as_ref().is_some_and(|layer| layer.borrow().has_range()) {
                    return;
                }
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && hitbox.is_hovered(window)
                    && let Some((_, link)) = links.iter().find(|(b, _)| b.contains(&event.position))
                {
                    handler(*link, window, cx);
                    cx.stop_propagation();
                }
            });
        }
    }
}
