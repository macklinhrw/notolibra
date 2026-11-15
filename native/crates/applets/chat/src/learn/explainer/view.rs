//! An explainer's page drawn in Learn: the page model's blocks in the house
//! style (`browser.js`'s CSS: its sizes, spacing and boxes), in the app's
//! theme (`palette`) and fonts: prose in the note font, the rest in the
//! interface's, code in the monospace. Margins collapse between blocks, as
//! CSS's do.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::explainer::doc::{AsideKind, Block, Code, Colour, Doc, Inline, Inlines, LinkKind, ParagraphKind, Table};
use ui::ScrollableElement as _;
use ui::StyledExt as _;

use super::flow::{self, Align, FlowStyle, Piece, Span};
use super::page::{ExplainerPage, LinkAction, Loaded};
use super::palette::Palette;
use super::select::{Location, Selection, Slot};
use crate::learn::pane::LearnPane;

/// The reading column: prose this wide at most.
pub const PROSE: f32 = 720.;
/// The page (figures, columns) this wide at most, inside its padding.
pub const PAGE: f32 = 900.;
pub const PAGE_PAD: f32 = 26.;
/// Narrower panes stack columns (the house style's `max-width: 760px`).
const STACK_BELOW: f32 = 760.;
/// A `figure.wide` leaves the page's column for the pane's width, this wide at most.
pub const WIDE: f32 = 1280.;
/// A `div.grid`'s cells are never narrower than this: a narrow pane has fewer to a row.
pub const GRID_CELL: f32 = 200.;

/// Text as a block's context sets it.
#[derive(Clone)]
pub struct Text {
    pub family: SharedString,
    pub size: f32,
    pub line_height: f32,
    pub color: Hsla,
    pub weight: FontWeight,
    /// `b` and `strong` without a colour of their own (a caption's are ink).
    pub bold_color: Option<Hsla>,
}

/// Where a block sits: what its text is and how far apart its blocks are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// The page or a section: prose, held to the reading column.
    Page,
    Card,
    Aside,
    Checkpoint,
    Figure,
    Details,
    /// A list item's content.
    Item,
    /// A figure's readout or panel.
    Readout,
}

/// A block drawn, with its margins (collapsed with its neighbours').
pub struct Item {
    pub element: AnyElement,
    pub top: f32,
    pub bottom: f32,
}

impl Item {
    pub fn new(element: impl IntoElement, top: f32, bottom: f32) -> Item {
        Item { element: element.into_any_element(), top, bottom }
    }
}

/// Blocks stacked, the gap between two the larger of their margins; with
/// `ends`, the first's top and the last's bottom margins kept inside.
pub fn stack(items: Vec<Item>, ends: bool) -> Div {
    let mut out = div().flex().flex_col().w_full();
    let mut last: Option<f32> = None;
    let n = items.len();
    for (i, item) in items.into_iter().enumerate() {
        let gap = match last {
            Some(bottom) => bottom.max(item.top),
            None if ends => item.top,
            None => 0.,
        };
        if gap > 0. {
            out = out.child(div().flex_none().h(px(gap)));
        }
        out = out.child(item.element);
        last = Some(item.bottom);
        if i + 1 == n && ends && item.bottom > 0. {
            out = out.child(div().flex_none().h(px(item.bottom)));
        }
    }
    out
}

/// Inline styles inherited while converting inlines to a paragraph's pieces.
#[derive(Clone, Copy, Default)]
struct Style {
    color: Option<Hsla>,
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    underline: bool,
    underline_color: Option<Hsla>,
    dotted: bool,
    script: i8,
    link: Option<usize>,
}

/// One render of the page.
pub struct Draw<'a> {
    pub pal: Palette,
    pub c: ui::Colors,
    pub prose: SharedString,
    pub sans: SharedString,
    pub mono: SharedString,
    pub page: &'a ExplainerPage,
    pub loaded: &'a Loaded,
    pub entity: WeakEntity<LearnPane>,
    pub fonts: super::engine::Fonts,
    pub vault: Option<std::path::PathBuf>,
    /// Folded sections the reader opened or closed, by their place.
    pub details: &'a HashMap<usize, bool>,
    /// The pane is narrow: columns stack.
    pub narrow: bool,
    serial: Cell<usize>,
    details_seen: Cell<usize>,
    sections: Cell<usize>,
    figures: Cell<usize>,
    /// Selectable text drawn so far (its units' numbers), and whether what's drawn now is.
    units: Cell<usize>,
    pub selectable: Cell<bool>,
    /// What the next unit is, and what goes before it in a copy.
    kind: Cell<&'static str>,
    pub(super) joiner: Cell<Option<&'static str>>,
    /// The section and figure being drawn.
    section: RefCell<Option<(usize, String)>>,
    figure_at: RefCell<Option<String>>,
    layer: Rc<RefCell<Selection>>,
    pub selection_color: Hsla,
    stopwatches_seen: Cell<usize>,
    /// Motion is reduced (the readout's fade).
    pub reduce_motion: bool,
    /// The reader's settings (`reading`): text scaled by `scale`, prose
    /// `prose_size` on lines `line_ratio` times it, the columns' widths.
    pub scale: f32,
    pub prose_size: f32,
    pub line_ratio: f32,
    pub prose_width: f32,
    pub page_width: f32,
    /// How wide a `figure.wide` may be: the pane inside its padding, [`WIDE`] at most.
    pub wide_width: f32,
}

impl<'a> Draw<'a> {
    pub fn new(
        page: &'a ExplainerPage,
        loaded: &'a Loaded,
        details: &'a HashMap<usize, bool>,
        pane_width: f32,
        vault: Option<std::path::PathBuf>,
        entity: WeakEntity<LearnPane>,
        cx: &App,
    ) -> Draw<'a> {
        let c = *ui::colors(cx);
        let theme = crate::editor::theme::Theme::current(cx);
        let settings = page.settings.get();
        Draw {
            pal: Palette::of(&c),
            c,
            prose: settings.font.family(&theme.body_family),
            sans: ui::FONT.into(),
            mono: theme.mono_family.clone(),
            page,
            loaded,
            entity,
            fonts: super::page::figure_fonts(cx),
            vault,
            details,
            narrow: pane_width < STACK_BELOW,
            serial: Cell::new(0),
            details_seen: Cell::new(0),
            sections: Cell::new(0),
            figures: Cell::new(0),
            units: Cell::new(0),
            selectable: Cell::new(true),
            kind: Cell::new("paragraph"),
            joiner: Cell::new(None),
            section: RefCell::new(None),
            figure_at: RefCell::new(None),
            layer: page.selection.clone(),
            selection_color: c.selection,
            stopwatches_seen: Cell::new(0),
            reduce_motion: cx.reduce_motion(),
            scale: settings.scale(),
            prose_size: settings.size,
            line_ratio: settings.line.ratio(),
            prose_width: settings.width.prose(),
            page_width: settings.width.prose() + (PAGE - PROSE),
            wide_width: (pane_width - 2. * PAGE_PAD).min(WIDE),
        }
    }

    /// A size in the page's text, scaled by the reader's text size.
    pub fn sz(&self, value: f32) -> Pixels {
        px(value * self.scale)
    }

    /// The next unit of selectable text, when what's drawn now is selectable.
    pub fn slot(&self) -> Option<Slot> {
        if !self.selectable.get() {
            return None;
        }
        let index = self.units.get();
        self.units.set(index + 1);
        let joiner = self.joiner.take().unwrap_or("\n\n");
        let location = Location { section: self.section.borrow().clone(), figure: self.figure_at.borrow().clone(), kind: self.kind.get() };
        Some(Slot { layer: self.layer.clone(), index, joiner, location })
    }

    /// Draws with selection off (controls, readouts, summaries).
    pub fn unselectable<R>(&self, f: impl FnOnce() -> R) -> R {
        let was = self.selectable.replace(false);
        let out = f();
        self.selectable.set(was);
        out
    }

    /// Draws with selection on again inside an unselectable part (a
    /// figure's readout and panels, inside its controls' figure).
    pub fn selectable<R>(&self, f: impl FnOnce() -> R) -> R {
        let was = self.selectable.replace(true);
        let out = f();
        self.selectable.set(was);
        out
    }

    pub(super) fn as_kind<R>(&self, kind: &'static str, f: impl FnOnce() -> R) -> R {
        let was = self.kind.replace(kind);
        let out = f();
        self.kind.set(was);
        out
    }

    /// Sections and figures drawn.
    pub fn drawn(&self) -> (usize, usize) {
        (self.sections.get(), self.figures.get())
    }

    pub fn id(&self, what: &str) -> ElementId {
        let n = self.serial.get();
        self.serial.set(n + 1);
        ElementId::Name(format!("explainer-{what}-{n}").into())
    }

    pub fn doc(&self) -> &Doc {
        &self.loaded.doc
    }

    // ---------- text ----------

    /// The page's prose (the house style's `18px/1.7` serif, in the note font).
    pub fn prose_text(&self) -> Text {
        let size = self.prose_size;
        Text {
            family: self.prose.clone(),
            size,
            line_height: (size * self.line_ratio).round(),
            color: self.pal.ink,
            weight: FontWeight::NORMAL,
            bold_color: None,
        }
    }

    /// Cards, figures and folded sections (`15px/1.55` sans).
    pub fn ui_text(&self, size: f32, line_height: f32) -> Text {
        Text {
            family: self.sans.clone(),
            size: size * self.scale,
            line_height: (line_height * self.scale).round(),
            color: self.pal.ink,
            weight: FontWeight::NORMAL,
            bold_color: None,
        }
    }

    pub fn text_of(&self, place: Place) -> Text {
        match place {
            Place::Page | Place::Aside => self.prose_text(),
            Place::Checkpoint => {
                Text { color: self.pal.class("violet").unwrap_or(self.pal.ink), weight: FontWeight::SEMIBOLD, ..self.ui_text(15., 22.5) }
            }
            Place::Card | Place::Figure | Place::Details | Place::Readout => self.ui_text(15., 23.25),
            Place::Item => self.prose_text(),
        }
    }

    pub fn style(&self, text: &Text, align: Align) -> FlowStyle {
        FlowStyle {
            font_size: px(text.size),
            line_height: px(text.line_height),
            family: text.family.clone(),
            color: text.color,
            code_family: self.mono.clone(),
            code_scale: 0.8,
            code_background: self.pal.raised,
            code_pad: px(5.),
            link_color: self.pal.class("blue").unwrap_or(self.c.accent),
            weight: text.weight,
            math_scale: super::paint::MATH_SCALE,
            align,
            fit: false,
            upper: false,
        }
    }

    fn pieces(&self, inlines: &[Inline], st: Style, text: &Text, links: &mut Vec<LinkAction>, out: &mut Vec<Piece>) {
        for inline in inlines {
            match inline {
                Inline::Text(t) => out.push(Piece::Text(Span {
                    text: t.clone(),
                    color: st.color,
                    bold: st.bold,
                    italic: st.italic,
                    code: st.code,
                    strike: st.strike,
                    underline: st.underline,
                    underline_color: st.underline_color,
                    dotted: st.dotted,
                    script: st.script,
                    link: st.link,
                })),
                Inline::Math(tex) => out.push(Piece::Math { tex: tex.clone(), color: st.color, link: st.link }),
                Inline::Break => out.push(Piece::Break),
                Inline::Bold(c) => self.pieces(c, Style { bold: true, color: st.color.or(text.bold_color), ..st }, text, links, out),
                Inline::Italic(c) => self.pieces(c, Style { italic: true, ..st }, text, links, out),
                Inline::Code(c) | Inline::Kbd(c) => self.pieces(c, Style { code: true, ..st }, text, links, out),
                Inline::Colour(colour, c) => self.pieces(c, Style { color: self.colour(*colour), ..st }, text, links, out),
                Inline::Sub(c) => self.pieces(c, Style { script: -1, ..st }, text, links, out),
                Inline::Sup(c) => self.pieces(c, Style { script: 1, ..st }, text, links, out),
                Inline::Strike(c) => self.pieces(c, Style { strike: true, ..st }, text, links, out),
                Inline::Underline(c) => self.pieces(c, Style { underline: true, ..st }, text, links, out),
                // A term: its definition on hover; the dotted underline in the text's own colour.
                Inline::Term { term, inlines } => {
                    links.push(LinkAction::Term(term.clone()));
                    let link = Some(links.len() - 1);
                    self.pieces(
                        inlines,
                        Style { underline_color: Some(self.pal.muted), dotted: true, link, color: st.color.or(Some(text.color)), ..st },
                        text,
                        links,
                        out,
                    );
                }
                Inline::Link { href, kind, inlines } => {
                    let action = match kind {
                        LinkKind::Web | LinkKind::Vault => LinkAction::Open(href.clone()),
                        LinkKind::Wiki { target } => LinkAction::Open(target.clone()),
                        LinkKind::Ref { id } => LinkAction::Ref(id.clone()),
                        LinkKind::Download { file, target_id } => LinkAction::Download { file: file.clone(), target: target_id.clone() },
                        LinkKind::Copy { target_id } => LinkAction::Copy { target: target_id.clone() },
                    };
                    // A copy link reads "Copied" for a moment, as the browser's does.
                    let copied = matches!(kind, LinkKind::Copy { target_id } if self.page.copied.borrow().as_ref().is_some_and(|(k, at)| *k == format!("link:{target_id}") && at.elapsed() < super::components::COPIED));
                    let inlines = if copied { &vec![Inline::Text("Copied".into())] } else { inlines };
                    links.push(action);
                    let link = Some(links.len() - 1);
                    let st = match kind {
                        LinkKind::Wiki { .. } => {
                            let violet = self.pal.class("violet");
                            Style { color: violet, underline_color: violet.map(|v| v.opacity(0.35)), link, ..st }
                        }
                        _ => Style { color: self.pal.class("blue"), link, ..st },
                    };
                    self.pieces(inlines, st, text, links, out);
                }
            }
        }
    }

    pub fn colour(&self, colour: Colour) -> Option<Hsla> {
        self.pal.class(colour.name())
    }

    /// A paragraph of inlines.
    pub fn paragraph(&self, inlines: &[Inline], text: &Text, align: Align) -> AnyElement {
        self.paragraph_with(inlines, self.style(text, align), text)
    }

    pub fn paragraph_with(&self, inlines: &[Inline], style: FlowStyle, text: &Text) -> AnyElement {
        let mut links = Vec::new();
        let mut pieces = Vec::new();
        self.pieces(inlines, Style::default(), text, &mut links, &mut pieces);
        self.flow_of(pieces, links, style)
    }

    pub fn flow_of(&self, pieces: Vec<Piece>, links: Vec<LinkAction>, style: FlowStyle) -> AnyElement {
        let fit = style.fit;
        let mut element = flow::flow(self.id("p"), pieces, style);
        if !fit && let Some(slot) = self.slot() {
            element = element.selectable(slot, self.selection_color);
        }
        if links.is_empty() {
            return element.into_any_element();
        }
        let links = Rc::new(links);
        if links.iter().any(|l| matches!(l, LinkAction::Term(_))) {
            let (entity, terms) = (self.entity.clone(), links.clone());
            element = element.on_hover(move |from, to, _, cx| {
                let term = |h: Option<(usize, Bounds<Pixels>)>| {
                    h.and_then(|(i, b)| match terms.get(i) {
                        Some(LinkAction::Term(t)) => Some((t.clone(), b)),
                        _ => None,
                    })
                };
                let (from, to) = (term(from), term(to));
                let _ = entity.update(cx, |pane, cx| pane.explainer_term_hover(from, to, cx));
            });
        }
        let entity = self.entity.clone();
        element
            .on_link(move |i, _, cx| {
                if let Some(action) = links.get(i).cloned() {
                    let _ = entity.update(cx, |pane, cx| pane.explainer_link(&action, cx));
                }
            })
            .into_any_element()
    }

    /// A label's inlines as fitted text (a button's).
    pub fn label(&self, inlines: &[Inline], text: &Text) -> AnyElement {
        let style = FlowStyle { fit: true, ..self.style(text, Align::Left) };
        self.paragraph_with(inlines, style, text)
    }

    // ---------- blocks ----------

    /// Elements with an id record where they were drawn, for references to scroll to.
    pub fn anchored(&self, id: Option<&String>, element: impl IntoElement) -> AnyElement {
        let Some(id) = id else { return element.into_any_element() };
        let anchors = self.page.anchors.clone();
        let id = id.clone();
        div()
            .relative()
            .w_full()
            .child(element)
            .child(
                canvas(
                    move |bounds, _, _| {
                        anchors.borrow_mut().insert(id.clone(), bounds.origin.y);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size(px(1.)),
            )
            .into_any_element()
    }

    pub fn blocks(&self, blocks: &[Block], place: Place, avail: f32, window: &mut Window) -> Vec<Item> {
        let mut items = Vec::new();
        for block in blocks {
            self.block(block, place, avail, window, &mut items);
        }
        items
    }

    /// Prose at the page's level is held to the reading column.
    fn column(&self, place: Place, element: impl IntoElement) -> AnyElement {
        if place == Place::Page {
            div().w_full().max_w(px(self.prose_width)).child(element).into_any_element()
        } else {
            element.into_any_element()
        }
    }

    fn prose_avail(&self, place: Place, avail: f32) -> f32 {
        if place == Place::Page { avail.min(self.prose_width) } else { avail }
    }

    /// Paragraph margins by place (`p { margin: 12px 0 }`, `.card p { margin: 6px 0 }`, …).
    fn paragraph_margin(place: Place) -> f32 {
        match place {
            Place::Page => 12.,
            Place::Card | Place::Aside | Place::Checkpoint => 6.,
            Place::Figure | Place::Details => 12.,
            Place::Item | Place::Readout => 0.,
        }
    }

    pub fn block(&self, block: &Block, place: Place, avail: f32, window: &mut Window, out: &mut Vec<Item>) {
        let pal = self.pal;
        match block {
            Block::Section { id, number, title, blocks } => {
                let outer = number.map(|n| self.section.replace(Some((n, learn::explainer::doc::plain_text(title)))));
                self.kind.set("heading");
                if let Some(n) = number {
                    self.sections.set(self.sections.get() + 1);
                    let head = Text { weight: FontWeight::BOLD, ..self.ui_text(23., 29.9) };
                    let heading = div()
                        .w_full()
                        .border_t_1()
                        .border_color(pal.line)
                        .pt(px(10.))
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_none()
                                .text_size(self.sz(23.))
                                .line_height(self.sz(29.9))
                                .font_family(self.sans.clone())
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.muted)
                                .child(n.to_string()),
                        )
                        .child(div().flex_1().min_w_0().child(self.paragraph(title, &head, Align::Left)));
                    out.push(Item::new(self.marked(block, self.anchored(id.as_ref(), heading)), 52., 6.));
                } else if !title.is_empty() {
                    let head = Text { weight: FontWeight::BOLD, ..self.ui_text(23., 29.9) };
                    out.push(Item::new(self.marked(block, self.anchored(id.as_ref(), self.paragraph(title, &head, Align::Left))), 52., 6.));
                } else if let Some(id) = id {
                    out.push(Item::new(self.anchored(Some(id), div().h(px(0.))), 0., 0.));
                }
                self.kind.set("paragraph");
                for b in blocks {
                    self.block(b, place, avail, window, out);
                }
                if let Some(outer) = outer {
                    *self.section.borrow_mut() = outer;
                }
            }
            Block::Heading { level, id, inlines } => {
                let (text, top, bottom) = match level {
                    1 => (Text { weight: FontWeight::BOLD, ..self.ui_text(32., 40.) }, 10., 8.),
                    2 => (Text { weight: FontWeight::BOLD, ..self.ui_text(23., 29.9) }, 52., 6.),
                    3 => (Text { weight: FontWeight::BOLD, ..self.ui_text(18., 24.3) }, 28., 4.),
                    _ => (Text { weight: FontWeight::BOLD, ..self.ui_text(15., 18.) }, 0., 4.),
                };
                let element = self.as_kind("heading", || self.paragraph(inlines, &text, Align::Left));
                out.push(Item::new(self.column(place, self.marked(block, self.anchored(id.as_ref(), element))), top, bottom));
            }
            Block::Paragraph { kind, inlines } => {
                let base = self.text_of(place);
                let (text, margin) = match kind {
                    ParagraphKind::Note => (Text { color: pal.muted, ..self.ui_text(14., 21.7) }, (12., 12.)),
                    ParagraphKind::Legend => (Text { color: pal.muted, ..self.ui_text(14., 21.) }, (4., 10.)),
                    ParagraphKind::Kicker => (Text { color: pal.muted, weight: FontWeight::BOLD, ..self.ui_text(12., 12.) }, (0., 0.)),
                    ParagraphKind::Byline => (Text { color: pal.muted, ..self.ui_text(15., 23.25) }, (0., 0.)),
                    ParagraphKind::Plain => {
                        let m = Self::paragraph_margin(place);
                        (base, (m, m))
                    }
                };
                let element = if *kind == ParagraphKind::Legend {
                    self.legend(inlines, &text)
                } else {
                    self.as_kind(
                        match place {
                            Place::Item => "item",
                            // A readout's or panel's text keeps saying so.
                            Place::Readout if matches!(self.kind.get(), "readout" | "panel") => self.kind.get(),
                            _ => "paragraph",
                        },
                        || self.paragraph(inlines, &text, Align::Left),
                    )
                };
                out.push(Item::new(self.column(place, element), margin.0, margin.1));
            }
            Block::DisplayMath(tex) => {
                let text = self.text_of(place);
                let element = self.display_math(tex, text.size, text.color, self.prose_avail(place, avail), window);
                out.push(Item::new(self.column(place, element), text.size * 0.8, text.size * 0.8));
            }
            Block::List { ordered, items } => {
                let element = self.list(*ordered, items, place, avail, 0, window);
                let margin = match place {
                    Place::Card => 0.,
                    Place::Aside => 6.,
                    _ => 12.,
                };
                out.push(Item::new(self.column(place, element), margin, margin));
            }
            Block::Checklist { id, items } => {
                let element = self.as_kind("item", || self.checklist(id.as_deref(), items, avail, window));
                out.push(Item::new(self.column(place, self.anchored(id.as_ref(), element)), 8., 8.));
            }
            Block::Aside { kind, id, title, blocks } => {
                let element = self.aside(*kind, title.as_ref(), blocks, self.prose_avail(place, avail), window);
                out.push(Item::new(self.column(place, self.anchored(id.as_ref(), element)), 18., 18.));
            }
            Block::Columns { id, widths, columns } => {
                let element = self.columns(widths, columns, avail, window);
                out.push(Item::new(self.anchored(id.as_ref(), element), 20., 20.));
            }
            Block::Grid { id, columns, gap, cells } => {
                let element = self.grid(*columns, *gap, cells, avail, window);
                out.push(Item::new(self.anchored(id.as_ref(), element), 20., 20.));
            }
            Block::Card { id, blocks } => {
                let element = self.card(blocks, self.prose_avail(place, avail), window);
                let margin = if place == Place::Page { 14. } else { 0. };
                out.push(Item::new(self.column(place, self.anchored(id.as_ref(), element)), margin, margin));
            }
            Block::Figure(figure) => {
                self.figures.set(self.figures.get() + 1);
                let inside = matches!(place, Place::Details);
                let name = figure.number.map_or_else(|| format!("figure {}", figure.index + 1), |n| format!("Figure {n}"));
                let outer = self.figure_at.replace(Some(name));
                // `figure.wide`, on the page itself: past the page's column on both sides, as wide as the pane
                // lets it be (in a chat's reply the column is already the whole width).
                let room = if figure.wide && !figure.small && place == Place::Page { self.wide_width.max(avail) } else { avail };
                let element = self.figure(figure, room, inside, window);
                *self.figure_at.borrow_mut() = outer;
                let held = if room > avail + 0.5 {
                    div().w_full().child(div().flex_none().w(px(room)).ml(px(-(room - avail) / 2.)).child(element)).into_any_element()
                } else if figure.small && place == Place::Page {
                    div().w_full().max_w(px(self.prose_width)).child(element).into_any_element()
                } else {
                    element
                };
                let margin = if inside { 12. } else { 26. };
                out.push(Item::new(self.anchored(figure.id.as_ref(), held), margin, margin));
            }
            Block::Table(table) => {
                let element = self.table(table, self.prose_avail(place, avail), window);
                let margin = match place {
                    Place::Page => 18.,
                    Place::Readout => 8.,
                    _ => 0.,
                };
                out.push(Item::new(
                    self.column(place, self.anchored(table.id.as_ref(), element)),
                    margin,
                    if place == Place::Readout { 0. } else { margin },
                ));
            }
            Block::Code(code) => {
                let element = self.code(code, self.prose_avail(place, avail), window);
                let margin = if matches!(place, Place::Figure | Place::Details) { 10. } else { 14. };
                out.push(Item::new(self.column(place, self.anchored(code.id.as_ref(), element)), margin, margin));
            }
            Block::Details { id, open, summary, blocks } => {
                let index = self.details_seen.get();
                self.details_seen.set(index + 1);
                let open = self.details.get(&index).copied().unwrap_or(*open);
                if !open {
                    // Folded sections inside keep their places.
                    let mut nested = 0;
                    learn::explainer::doc::visit_blocks(blocks, &mut |b| {
                        if matches!(b, Block::Details { .. }) {
                            nested += 1;
                        }
                    });
                    self.details_seen.set(self.details_seen.get() + nested);
                }
                let element = self.details(index, open, summary, blocks, self.prose_avail(place, avail), window);
                out.push(Item::new(self.column(place, self.anchored(id.as_ref(), element)), 10., 18.));
            }
            Block::Rule => out.push(Item::new(div().w_full().h(px(1.)).bg(pal.line), 28., 28.)),
            Block::Image(image) => {
                let folder = self.page.path.rsplit_once('/').map_or("", |(f, _)| f);
                let element = self.image(folder, image);
                out.push(Item::new(self.column(place, element), 12., 12.));
            }
            Block::QuizLink { skill, inlines } => {
                let element = self.unselectable(|| self.quiz_link(skill.clone(), inlines));
                out.push(Item::new(self.column(place, element), 22., 22.));
            }
            Block::StopWatch { laps, .. } => {
                let element = self.stopwatch(laps);
                out.push(Item::new(self.column(place, element), 14., 4.));
            }
            Block::Diagram { id, source } => {
                let element = self.diagram(source, avail);
                out.push(Item::new(self.column(place, self.anchored(id.as_ref(), element)), 14., 14.));
            }
        }
    }

    /// `p.legend`: its elements (and runs of text) laid out as flex items, wrapping.
    fn legend(&self, inlines: &Inlines, text: &Text) -> AnyElement {
        let mut items: Vec<Inlines> = Vec::new();
        let mut run: Inlines = Vec::new();
        for inline in inlines {
            match inline {
                Inline::Text(t) => run.push(Inline::Text(t.clone())),
                other => {
                    items.push(std::mem::take(&mut run));
                    items.push(vec![other.clone()]);
                }
            }
        }
        items.push(run);
        let mut row = div().w_full().flex().flex_wrap().items_baseline().gap_x(px(16.)).gap_y(px(6.));
        for mut item in items {
            if let Some(Inline::Text(t)) = item.first_mut() {
                *t = t.trim_start().to_owned();
            }
            if let Some(Inline::Text(t)) = item.last_mut() {
                *t = t.trim_end().to_owned();
            }
            item.retain(|i| !matches!(i, Inline::Text(t) if t.is_empty()));
            if !item.is_empty() {
                row = row.child(self.label(&item, text));
            }
        }
        row.into_any_element()
    }

    pub fn display_math(&self, tex: &str, size: f32, color: Hsla, avail: f32, window: &mut Window) -> AnyElement {
        let tex = Palette::tex(tex);
        let layout = crate::editor::math::with_shared(|cache| {
            cache.layout_in(&tex, true, px(size * super::paint::MATH_SCALE), color, Some(px(avail)), window)
        });
        let height = layout.ascent + layout.descent + px(4.);
        let width = layout.width;
        div()
            .w_full()
            .h(height)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let x = ((bounds.size.width - width) / 2.).max(px(0.));
                        crate::editor::math::paint(&layout, point(bounds.origin.x + x, bounds.origin.y + px(2.) + layout.ascent), window);
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }

    fn list(&self, ordered: bool, items: &[Vec<Block>], place: Place, avail: f32, depth: usize, window: &mut Window) -> AnyElement {
        // `ul, ol { padding-left: 26px }`; in cards and asides, 20.
        let indent = if matches!(place, Place::Card | Place::Aside | Place::Checkpoint) { 20. } else { 26. };
        let item_place = match place {
            Place::Card | Place::Figure | Place::Details | Place::Readout | Place::Checkpoint => place,
            _ => Place::Item,
        };
        let text = self.text_of(item_place);
        let gap = if matches!(place, Place::Card | Place::Aside) { 4. } else { 6. };
        let mut rows = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let marker = if ordered {
                format!("{}.", i + 1)
            } else {
                match depth {
                    0 => "•".to_owned(),
                    1 => "◦".to_owned(),
                    _ => "▪".to_owned(),
                }
            };
            let mut content = Vec::new();
            if i > 0 {
                self.joiner.set(Some("\n"));
            }
            for block in item {
                match block {
                    Block::List { ordered, items } => {
                        content.push(Item::new(self.list(*ordered, items, place, avail - indent, depth + 1, window), 0., 0.))
                    }
                    other => self.block(
                        other,
                        if item_place == Place::Item { Place::Item } else { item_place },
                        avail - indent,
                        window,
                        &mut content,
                    ),
                }
            }
            let row = div()
                .flex()
                .w_full()
                .child(
                    div()
                        .flex_none()
                        .w(px(indent))
                        .pr(px(if ordered { 6. } else { 8. }))
                        .flex()
                        .justify_end()
                        .text_size(px(text.size))
                        .line_height(px(text.line_height))
                        .font_family(text.family.clone())
                        .text_color(text.color)
                        .child(marker),
                )
                .child(div().flex_1().min_w_0().child(stack(content, false)));
            rows.push(Item::new(row, gap, gap));
        }
        stack(rows, false).into_any_element()
    }

    /// `ul.checklist`: a box per item, ticked as kept for the file; a ticked
    /// item's border is green and its text muted.
    fn checklist(&self, list: Option<&str>, items: &[(Vec<Block>, Option<u32>)], avail: f32, window: &mut Window) -> AnyElement {
        let pal = self.pal;
        let text = self.ui_text(15., 23.25);
        let green = pal.class("green").unwrap_or(pal.ink);
        let ticks = list.and_then(|l| self.page.ticks.borrow().get(l).cloned()).unwrap_or_default();
        let mut rows = Vec::new();
        for (i, (blocks, minutes)) in items.iter().enumerate() {
            let done = ticks.get(i).copied().unwrap_or(false);
            // The estimate follows the item's text (`span.minutes`, muted).
            let mut blocks = blocks.clone();
            if let Some(m) = minutes {
                let estimate = vec![Inline::Text(" ".into()), Inline::Colour(Colour::Muted, vec![Inline::Text(format!("{m}\u{a0}min"))])];
                match blocks.last_mut() {
                    Some(Block::Paragraph { inlines, .. }) => inlines.extend(estimate),
                    _ => blocks.push(Block::Paragraph { kind: ParagraphKind::Plain, inlines: estimate }),
                }
            }
            if done {
                // `li.done .what { color: muted }`.
                fn mute(blocks: &mut [Block]) {
                    for b in blocks {
                        if let Block::Paragraph { inlines, .. } = b {
                            *inlines = vec![Inline::Colour(Colour::Muted, std::mem::take(inlines))];
                        }
                    }
                }
                mute(&mut blocks);
            }
            if i > 0 {
                self.joiner.set(Some("\n"));
            }
            let content = self.blocks(&blocks, Place::Readout, avail - 24. - 36., window);
            let entity = self.entity.clone();
            let id = list.map(str::to_owned);
            let check = ui::Checkbox::new(ElementId::Name(format!("explainer-tick-{}-{i}", list.unwrap_or("")).into()))
                .checked(done)
                .color(green)
                .box_size(px(18.))
                .disabled(list.is_none())
                .on_change(move |_, _, cx| {
                    if let Some(id) = &id {
                        let _ = entity.update(cx, |pane, cx| pane.toggle_explainer_tick(id, i, cx));
                    }
                });
            let row = div()
                .w_full()
                .flex()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(10.))
                .bg(pal.card)
                .border_1()
                .border_color(if done { green } else { pal.line })
                .text_size(px(text.size))
                .child(div().flex_none().w(px(28.)).pt(px(3.)).child(check))
                .child(div().flex_1().min_w_0().child(stack(content, false)));
            rows.push(Item::new(row, 6., 6.));
        }
        stack(rows, false).into_any_element()
    }

    fn aside(&self, kind: AsideKind, title: Option<&Inlines>, blocks: &[Block], avail: f32, window: &mut Window) -> AnyElement {
        let pal = self.pal;
        let blue = pal.class("blue").unwrap_or(pal.ink);
        if kind == AsideKind::Checkpoint {
            let violet = pal.class("violet").unwrap_or(pal.ink);
            let items = self.blocks(blocks, Place::Checkpoint, avail - 30., window);
            return div()
                .w_full()
                .border_1()
                .border_dashed()
                .border_color(violet)
                .rounded(px(10.))
                .px(px(14.))
                .py(px(8.))
                .child(stack(items, false))
                .into_any_element();
        }
        let (border, heading) = match kind {
            AsideKind::Remark => (pal.faint, pal.muted),
            _ => (blue, blue),
        };
        let mut items = Vec::new();
        if let Some(title) = title {
            let text = Text { color: heading, weight: FontWeight::BOLD, ..self.ui_text(15., 20.) };
            items.push(Item::new(self.paragraph(title, &text, Align::Left), 0., 4.));
        }
        items.extend(self.blocks(blocks, Place::Aside, avail - 39., window));
        div()
            .w_full()
            .flex()
            .child(div().flex_none().w(px(3.)).bg(border))
            .child(div().flex_1().min_w_0().bg(pal.card).rounded_r(px(10.)).px(px(18.)).py(px(10.)).child(stack(items, false)))
            .into_any_element()
    }

    fn columns(&self, widths: &[f32], columns: &[Vec<Block>], avail: f32, window: &mut Window) -> AnyElement {
        let gap = 18.;
        if self.narrow || widths.is_empty() {
            let items = columns.iter().map(|column| Item::new(stack(self.column_blocks(column, avail, window), false), 9., 9.)).collect();
            return stack(items, false).into_any_element();
        }
        // A grid's rows: as many columns to a row as there are widths.
        let per_row = widths.len();
        let total: f32 = widths.iter().sum::<f32>().max(0.001);
        let mut rows = Vec::new();
        for chunk in columns.chunks(per_row) {
            let room = avail - gap * (per_row as f32 - 1.);
            let mut row = div().w_full().flex().items_start().gap(px(gap));
            for (i, column) in chunk.iter().enumerate() {
                let w = widths[i];
                let mut cell = div().min_w_0().child(stack(self.column_blocks(column, room * w / total, window), false));
                cell.style().flex_grow = Some(w);
                cell.style().flex_shrink = Some(1.);
                cell.style().flex_basis = Some(px(0.).into());
                row = row.child(cell);
            }
            // Empty cells keep the rest of a short row's widths.
            for &w in &widths[chunk.len()..] {
                let mut cell = div();
                cell.style().flex_grow = Some(w);
                cell.style().flex_basis = Some(px(0.).into());
                row = row.child(cell);
            }
            rows.push(Item::new(row, gap / 2., gap / 2.));
        }
        stack(rows, false).into_any_element()
    }

    /// `div.grid`: equal cells, `columns` to a row, or as many as fit at [`GRID_CELL`] each.
    fn grid(
        &self,
        columns: usize,
        gap: learn::explainer::doc::GridGap,
        cells: &[Vec<Block>],
        avail: f32,
        window: &mut Window,
    ) -> AnyElement {
        use learn::explainer::doc::GridGap;
        let gap = match gap {
            GridGap::Tight => 10.,
            GridGap::Normal => 18.,
            GridGap::Loose => 28.,
        };
        let fit = (((avail + gap) / (GRID_CELL + gap)).floor() as usize).max(1);
        let per_row = columns.clamp(1, fit);
        let width = ((avail - gap * (per_row as f32 - 1.)) / per_row as f32).max(1.);
        let mut rows = Vec::new();
        for chunk in cells.chunks(per_row) {
            let mut row = div().w_full().flex().items_start().gap(px(gap));
            for cell in chunk {
                row = row.child(div().flex_none().w(px(width)).min_w_0().child(stack(self.column_blocks(cell, width, window), false)));
            }
            rows.push(Item::new(row, gap, gap));
        }
        stack(rows, false).into_any_element()
    }

    fn column_blocks(&self, column: &[Block], avail: f32, window: &mut Window) -> Vec<Item> {
        match column {
            [Block::Card { id, blocks }] => vec![Item::new(self.anchored(id.as_ref(), self.card(blocks, avail, window)), 0., 0.)],
            other => self.blocks(other, Place::Card, avail, window),
        }
    }

    fn card(&self, blocks: &[Block], avail: f32, window: &mut Window) -> AnyElement {
        let pal = self.pal;
        let mut items = Vec::new();
        for block in blocks {
            match block {
                // `.card h4`: a small upper-case label.
                Block::Heading { level: 4, inlines, .. } => {
                    let text = Text { color: pal.muted, weight: FontWeight::BOLD, ..self.ui_text(12., 15.) };
                    let style = FlowStyle { upper: true, ..self.style(&text, Align::Left) };
                    items.push(Item::new(self.paragraph_with(inlines, style, &text), 0., 6.));
                }
                other => self.block(other, Place::Card, avail - 38., window, &mut items),
            }
        }
        div()
            .w_full()
            .bg(pal.card)
            .border_1()
            .border_color(pal.line)
            .rounded(px(12.))
            .px(px(18.))
            .py(px(14.))
            .child(stack(items, false))
            .into_any_element()
    }

    fn details(&self, index: usize, open: bool, summary: &Inlines, blocks: &[Block], avail: f32, window: &mut Window) -> AnyElement {
        let pal = self.pal;
        let blue = pal.class("blue").unwrap_or(pal.ink);
        let text = Text { color: blue, weight: FontWeight::SEMIBOLD, ..self.ui_text(15., 22.) };
        let entity = self.entity.clone();
        let head = div()
            .id(self.id("summary"))
            .w_full()
            .flex()
            .items_start()
            .gap(px(6.))
            .cursor_pointer()
            .child(div().flex_none().w(px(12.)).h(px(22.)).flex().items_center().text_size(self.sz(10.)).text_color(blue).child(if open {
                "▼"
            } else {
                "▶"
            }))
            .child(div().flex_1().min_w_0().child(self.unselectable(|| self.paragraph(summary, &text, Align::Left))))
            .on_click(move |_, _, cx| {
                let _ = entity.update(cx, |pane, cx| pane.toggle_explainer_details(index, open, cx));
            });
        let mut body = div()
            .w_full()
            .bg(pal.card)
            .border_1()
            .border_color(pal.line)
            .rounded(px(12.))
            .px(px(18.))
            .pt(px(10.))
            .pb(px(if open { 14. } else { 10. }))
            .child(head);
        if open {
            let items = self.blocks(blocks, Place::Details, avail - 38., window);
            body = body.child(stack(items, false));
        }
        body.into_any_element()
    }

    fn image(&self, folder: &str, image: &learn::explainer::doc::Image) -> AnyElement {
        let Some(vault) = self.vault.clone() else { return div().into_any_element() };
        let src = image.src.split(['?', '#']).next().unwrap_or("");
        let decoded = percent_decode(src);
        let path = if decoded.starts_with('/') { std::path::PathBuf::from(&decoded) } else { vault.join(folder).join(&decoded) };
        let mut picture = img(path).rounded(px(10.)).max_w_full();
        if let Some(w) = image.width {
            picture = picture.w(px(w));
        }
        div().w_full().child(picture).into_any_element()
    }

    fn quiz_link(&self, skill: Option<String>, inlines: &Inlines) -> AnyElement {
        let pal = self.pal;
        let text = Text { weight: FontWeight::SEMIBOLD, ..self.ui_text(16., 22.) };
        let entity = self.entity.clone();
        let blue = pal.class("blue").unwrap_or(pal.ink);
        div()
            .id(self.id("quiz"))
            .w_full()
            .flex()
            .items_center()
            .gap(px(14.))
            .bg(pal.card)
            .border_1()
            .border_color(pal.edge)
            .rounded(px(12.))
            .px(px(18.))
            .py(px(14.))
            .cursor_pointer()
            .hover(move |s| s.border_color(blue))
            .child(
                div().flex_1().min_w_0().child(self.paragraph(inlines, &text, Align::Left)).child(
                    div()
                        .text_size(self.sz(13.))
                        .line_height(self.sz(18.))
                        .text_color(pal.muted)
                        .font_family(self.sans.clone())
                        .child("Opens in Learn"),
                ),
            )
            .child(div().flex_none().text_size(self.sz(16.)).text_color(blue).child("→"))
            .on_click(move |_, window, cx| {
                let skill = skill.clone();
                let _ = entity.update(cx, |pane, cx| pane.explainer_quiz(skill, window, cx));
            })
            .into_any_element()
    }

    /// `<stop-watch>`: its clock, Start, a button per lap, Stop and Reset,
    /// and the laps reached; kept across runs.
    fn stopwatch(&self, laps: &[String]) -> AnyElement {
        let pal = self.pal;
        let n = self.stopwatches_seen.get();
        self.stopwatches_seen.set(n + 1);
        let key = self.loaded.stopwatch_keys.get(n).cloned().unwrap_or_else(|| format!("stop-watch:{n}"));
        let watch = self.page.stopwatches.borrow().get(&key).cloned().unwrap_or_default();
        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .bg(pal.card)
            .border_1()
            .border_color(pal.line)
            .rounded(px(12.))
            .px(px(16.))
            .py(px(12.))
            .child(
                div()
                    .min_w(px(26. * 5.2))
                    .text_size(self.sz(26.))
                    .font_family(self.mono.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.ink)
                    .child(super::store::mmss(watch.elapsed())),
            );
        let actions = std::iter::once(("Start".to_owned(), super::components::Watch::Start))
            .chain(laps.iter().map(|l| (l.clone(), super::components::Watch::Lap(l.clone()))))
            .chain([("Stop".to_owned(), super::components::Watch::Stop), ("Reset".to_owned(), super::components::Watch::Reset)]);
        for (i, (label, action)) in actions.enumerate() {
            let (entity, key) = (self.entity.clone(), key.clone());
            let button = self
                .button_box(
                    div().text_size(self.sz(14.)).font_weight(FontWeight::SEMIBOLD).font_family(self.sans.clone()).child(label),
                    false,
                    false,
                )
                .id(ElementId::Name(format!("explainer-{key}-{i}").into()))
                .cursor_pointer()
                .hover(|s| s.border_color(pal.ink))
                .on_click(move |_, _, cx| {
                    let action = action.clone();
                    let _ = entity.update(cx, |pane, cx| pane.explainer_stopwatch(&key, action, cx));
                });
            row = row.child(button);
        }
        let line = watch.laps_line(laps);
        if !line.is_empty() {
            row = row.child(div().text_size(self.sz(14.)).font_family(self.sans.clone()).text_color(pal.muted).child(line));
        }
        row.into_any_element()
    }

    /// A button as the house style draws it (inert in phase 1).
    pub fn button_box(&self, label: impl IntoElement, on: bool, disabled: bool) -> Div {
        let pal = self.pal;
        let blue = pal.class("blue").unwrap_or(pal.ink);
        div()
            .flex_none()
            .px(px(13.))
            .py(px(7.))
            .rounded(px(9.))
            .border_1()
            .border_color(if on { blue } else { pal.edge })
            .bg(if on { pal.class("blue-soft").unwrap_or(pal.raised) } else { pal.raised })
            .text_color(if on { blue } else { pal.ink })
            .when(disabled, |d| d.opacity(0.4))
            .child(label)
    }

    // ---------- tables ----------

    /// A table as an auto-layout table lays it out: columns as wide as their
    /// content wants, filling the width; wrapped when they don't fit;
    /// scrolling sideways when even their longest words don't.
    pub fn table(&self, table: &Table, avail: f32, window: &mut Window) -> AnyElement {
        let pal = self.pal;
        let ncols = table.rows.iter().map(|r| r.cells.iter().map(|c| c.colspan as usize).sum::<usize>()).max().unwrap_or(0);
        if ncols == 0 {
            return div().into_any_element();
        }
        let pad = 18.;
        let mut min = vec![0f32; ncols];
        let mut max = vec![0f32; ncols];
        for row in &table.rows {
            let mut col = 0;
            for cell in &row.cells {
                let text = self.cell_text(cell.header);
                let (lo, hi) = self.measure(&cell.inlines, &text, window);
                let nowrap = table.numbers;
                if cell.colspan == 1 && col < ncols {
                    min[col] = min[col].max(if nowrap { hi } else { lo } + pad);
                    max[col] = max[col].max(hi + pad);
                }
                col += cell.colspan as usize;
            }
        }
        let (sum_min, sum_max) = (min.iter().sum::<f32>(), max.iter().sum::<f32>());
        let widths: Vec<f32> = if sum_max <= avail {
            max.iter().map(|m| m + (avail - sum_max) * m / sum_max.max(0.001)).collect()
        } else if sum_min <= avail {
            let flex: f32 = max.iter().zip(&min).map(|(a, b)| a - b).sum::<f32>().max(0.001);
            min.iter().zip(&max).map(|(lo, hi)| lo + (avail - sum_min) * (hi - lo) / flex).collect()
        } else {
            min.clone()
        };
        let total: f32 = widths.iter().sum();
        let mut rows = div().flex().flex_col().w(px(total));
        for row in &table.rows {
            let mut line = div().flex().w(px(total));
            let mut col = 0;
            for cell in &row.cells {
                let span = (cell.colspan as usize).max(1);
                let w: f32 = widths[col.min(ncols)..(col + span).min(ncols)].iter().sum();
                let mut text = self.cell_text(cell.header);
                if let Some(colour) = cell.colour.and_then(|c| self.colour(c)) {
                    text.color = colour;
                }
                let align = if table.numbers && col > 0 { Align::Right } else { Align::Left };
                self.joiner.set(Some(if col > 0 { "\t" } else { "\n" }));
                let content = self.as_kind("cell", || self.paragraph(&cell.inlines, &text, align));
                line = line.child(
                    div()
                        .flex_none()
                        .w(px(w))
                        .px(px(9.))
                        .py(px(7.))
                        .border_b_1()
                        .border_dashed()
                        .border_color(pal.line)
                        .when(row.current, |d| d.bg(pal.raised))
                        .child(content),
                );
                col += span;
            }
            rows = rows.child(line);
        }
        if total > avail + 0.5 {
            div().id(self.id("table")).w_full().overflow_x_scroll().child(rows).into_any_element()
        } else {
            div().w_full().child(rows).into_any_element()
        }
    }

    fn cell_text(&self, header: bool) -> Text {
        let text = self.ui_text(14., 21.);
        if header { Text { color: self.pal.muted, weight: FontWeight::SEMIBOLD, bold_color: None, ..text } } else { text }
    }

    /// Inlines' narrowest (their longest word) and widest (one line) widths.
    fn measure(&self, inlines: &[Inline], text: &Text, window: &mut Window) -> (f32, f32) {
        let mut links = Vec::new();
        let mut pieces = Vec::new();
        self.pieces(inlines, Style::default(), text, &mut links, &mut pieces);
        let (mut longest, mut line, mut widest, mut word) = (0f32, 0f32, 0f32, 0f32);
        let space = f32::from(shape(window, " ", &text.family, text.size, text.weight).width);
        for piece in &pieces {
            match piece {
                Piece::Break => {
                    longest = longest.max(word);
                    widest = widest.max(line);
                    (line, word) = (0., 0.);
                }
                Piece::Math { tex, .. } => {
                    let layout = crate::editor::math::with_shared(|cache| {
                        cache.layout(&Palette::tex(tex), false, px(text.size * super::paint::MATH_SCALE), text.color, window)
                    });
                    word += f32::from(layout.width);
                    line += f32::from(layout.width);
                }
                Piece::Text(span) => {
                    let (family, size) = if span.code { (self.mono.clone(), text.size * 0.8) } else { (text.family.clone(), text.size) };
                    let weight = if span.bold { FontWeight::BOLD } else { text.weight };
                    let pad = if span.code { 10. } else { 0. };
                    line += pad;
                    word += pad;
                    for (i, part) in span.text.split(' ').enumerate() {
                        if i > 0 {
                            longest = longest.max(word);
                            word = 0.;
                            line += space;
                        }
                        if !part.is_empty() {
                            let w = f32::from(shape(window, part, &family, size, weight).width);
                            word += w;
                            line += w;
                        }
                    }
                }
            }
        }
        (longest.max(word).ceil() + 1., widest.max(line).ceil() + 1.)
    }

    // ---------- code ----------

    /// A code listing: monospace lines with their coloured spans; a
    /// program's output wraps, other code scrolls sideways.
    /// A listing has a Copy button, shown on hover (not `pre.output`).
    pub fn code(&self, code: &Code, _avail: f32, window: &mut Window) -> AnyElement {
        let _ = window;
        let pal = self.pal;
        let lines = self.as_kind("code", || {
            let mut lines = div().flex().flex_col();
            for (i, line) in code.lines.iter().enumerate() {
                if i > 0 {
                    self.joiner.set(Some("\n"));
                }
                let (text, runs) = self.code_runs(line, None);
                let element =
                    super::select::CodeLine::new(text.into(), runs, px(14.), px(22.4), code.output, self.slot(), self.selection_color);
                lines = lines.child(element);
            }
            lines
        });
        let pre = div()
            .bg(pal.bg)
            .border_1()
            .border_color(pal.line)
            .rounded(px(10.))
            .px(px(14.))
            .py(px(12.))
            .font_family(self.mono.clone())
            .text_size(self.sz(14.))
            .line_height(self.sz(22.4))
            .text_color(pal.ink);
        let pre = if code.output {
            pre.w_full().child(lines)
        } else {
            pre.w_full().child(div().id(self.id("pre")).w_full().overflow_x_scroll().child(lines))
        };
        if code.output {
            return pre.into_any_element();
        }
        // `.copy`: top right, shown while the listing is hovered; "Copied" for a moment.
        let text = super::components::code_text(code);
        let key = format!("pre:{}", self.serial.get());
        let copied = self.page.copied.borrow().as_ref().is_some_and(|(k, at)| *k == key && at.elapsed() < super::components::COPIED);
        let entity = self.entity.clone();
        let group: SharedString = format!("explainer-pre-{}", self.serial.get()).into();
        let button = div()
            .id(ElementId::Name(format!("explainer-copy-{key}").into()))
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .px(px(9.))
            .py(px(3.))
            .rounded(px(7.))
            .border_1()
            .border_color(pal.edge)
            .bg(pal.raised)
            .text_size(self.sz(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .font_family(self.sans.clone())
            .text_color(pal.ink)
            .cursor_pointer()
            .when(!copied, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
            .hover(|s| s.border_color(pal.ink))
            .child(if copied { "Copied" } else { "Copy" })
            .child({
                let (bounds, name) = (self.page.live.bounds.clone(), format!("explainer-copy-{key}"));
                canvas(
                    move |b, _, _| {
                        bounds.borrow_mut().insert(name.clone(), b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            })
            .on_click(move |_, _, cx| {
                let (text, key) = (text.clone(), key.clone());
                let _ = entity.update(cx, |pane, cx| pane.explainer_copy(text, key, cx));
            });
        div().relative().w_full().group(group).child(pre).child(button).into_any_element()
    }

    /// One line of code as styled text (`colour` over its spans' own).
    pub fn code_line(&self, line: &Inlines, colour: Option<Hsla>) -> StyledText {
        let (text, runs) = self.code_runs(line, colour);
        StyledText::new(text).with_runs(runs)
    }

    /// One line of code as text and runs (`colour` over its spans' own).
    pub fn code_runs(&self, line: &Inlines, colour: Option<Hsla>) -> (String, Vec<TextRun>) {
        let mut text = String::new();
        let mut runs = Vec::new();
        fn walk(
            d: &Draw,
            inlines: &[Inline],
            color: Hsla,
            bold: bool,
            italic: bool,
            strike: bool,
            text: &mut String,
            runs: &mut Vec<TextRun>,
        ) {
            for inline in inlines {
                match inline {
                    Inline::Text(t) => {
                        if t.is_empty() {
                            continue;
                        }
                        text.push_str(t);
                        let font = Font {
                            family: d.mono.clone(),
                            weight: if bold { FontWeight::BOLD } else { FontWeight::NORMAL },
                            style: if italic { FontStyle::Italic } else { FontStyle::Normal },
                            ..Font::default()
                        };
                        runs.push(TextRun {
                            len: t.len(),
                            font,
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(color) }),
                        });
                    }
                    Inline::Math(t) => walk(d, &[Inline::Text(format!("${t}$"))], color, bold, italic, strike, text, runs),
                    Inline::Break => {}
                    Inline::Colour(c, inner) => walk(d, inner, d.colour(*c).unwrap_or(color), bold, italic, strike, text, runs),
                    Inline::Bold(inner) => walk(d, inner, color, true, italic, strike, text, runs),
                    Inline::Italic(inner) => walk(d, inner, color, bold, true, strike, text, runs),
                    Inline::Strike(inner) => walk(d, inner, color, bold, italic, true, text, runs),
                    other => walk(d, other.children().map(Vec::as_slice).unwrap_or_default(), color, bold, italic, strike, text, runs),
                }
            }
        }
        walk(self, line, colour.unwrap_or(self.pal.ink), false, false, false, &mut text, &mut runs);
        if text.is_empty() {
            text.push(' ');
            runs.push(TextRun {
                len: 1,
                font: Font { family: self.mono.clone(), ..Font::default() },
                color: self.pal.ink,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }
        (text, runs)
    }
}

/// A word's shaped width, for measuring.
fn shape(window: &mut Window, text: &str, family: &SharedString, size: f32, weight: FontWeight) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: Font { family: family.clone(), weight, ..Font::default() },
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(byte) =
                std::str::from_utf8(&bytes[i + 1..(i + 3).min(bytes.len())]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl LearnPane {
    /// The explainer page: a bar with the back arrow, its title and Open in
    /// browser; the page scrolling under it.
    pub(in crate::learn) fn render_explainer(&self, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = &self.explainer else { return div().into_any_element() };
        let title = state
            .loaded
            .as_ref()
            .map(|l| if l.doc.title.is_empty() { state.default_skill() } else { l.doc.title.clone() })
            .unwrap_or_else(|| state.default_skill());
        let bar = div()
            .flex_none()
            .h(px(40.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            // Back and the outline on the left, the title centred, the settings and the browser on the right
            // (the sides share the width equally, so the title sits in the middle of the bar).
            .child(
                div()
                    .flex_1()
                    .flex_basis(px(0.))
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        ui::Button::new("learn-explainer-back")
                            .icon("arrow-left")
                            .ghost()
                            .tooltip("Back · Esc")
                            .on_click(cx.listener(|this, _, _, cx| this.close_explainer(cx))),
                    )
                    .child(self.outline_button(cx)),
            )
            .child(
                div()
                    .id("learn-explainer-title")
                    .flex_initial()
                    .min_w_0()
                    .max_w(relative(0.6))
                    .truncate()
                    .text_center()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(title),
            )
            .child(
                div().flex_1().flex_basis(px(0.)).flex().items_center().justify_end().gap_0p5().child(self.settings_button(cx)).child(
                    ui::Button::new("learn-explainer-browser")
                        .label("Open in browser")
                        .ghost()
                        .tooltip("The same page in the app's browser")
                        .on_click(cx.listener(|this, _, _, cx| this.open_explainer_in_browser(cx))),
                ),
            );
        let body: AnyElement = match (&state.loaded, &state.error) {
            (_, Some(error)) => div().p_6().text_style(ui::Type::Body).text_color(c.danger).child(error.clone()).into_any_element(),
            (None, None) => {
                div().p_6().text_style(ui::Type::Body).text_color(c.muted_foreground).child("Opening the explainer…").into_any_element()
            }
            (Some(loaded), None) => {
                self.ensure_explainer_inputs(window, cx);
                self.ensure_explainer_diagrams(cx);
                self.ensure_explainer_look(window, cx);
                self.ask_explainer_frame(window, cx);
                let empty = HashMap::new();
                let details = self.explainer_details.get(&state.path).unwrap_or(&empty);
                // The outline docked beside the page takes its width.
                let docked = self.outline_open && self.width.get() >= super::reading::OUTLINE_DOCK;
                let width = self.width.get() - if docked { super::reading::OUTLINE_WIDTH } else { 0. };
                state.settings.set(self.reading_settings);
                // From the units as last painted, before they are registered again.
                let toolbar = self.tutor_toolbar(c, cx);
                // Units are registered again as the page paints.
                {
                    let mut layer = state.selection.borrow_mut();
                    layer.clear_units();
                    layer.found_colors = (c.warning.opacity(0.28), c.warning.opacity(0.6));
                }
                let started = std::time::Instant::now();
                let draw = Draw::new(state, loaded, details, width, self.vault.clone(), cx.entity().downgrade(), cx);
                let content = draw.page(width, window);
                state.drawn.set(draw.drawn());
                let ms = started.elapsed().as_secs_f32() * 1000.;
                state.live.render_ms.set((ms, state.live.render_ms.get().1.max(ms)));
                let top = state.top.clone();
                let origin = state.origin.clone();
                let scroll = state.scroll.clone();
                let card = self.term_card(&draw, window);
                div()
                    .id("learn-explainer-frame")
                    .key_context("LearnExplainer")
                    .track_focus(&state.focus)
                    .on_action(cx.listener(Self::copy_explainer_selection))
                    .on_action(cx.listener(Self::open_explainer_find))
                    // A scroll moves the page under the pointer: a term's card goes, and comes
                    // back over whichever term link is under the pointer once it's drawn.
                    .on_scroll_wheel(cx.listener(|this, _: &ScrollWheelEvent, _, cx| {
                        if let Some(state) = this.explainer.as_ref() {
                            state.term_hover.borrow_mut().take();
                            // A figure's tooltip too: its shape is no longer under the pointer.
                            state.live.pointer.borrow_mut().tip = None;
                            // Scrolling lets go of text held after a settings change.
                            state.reader.anchor.set(None);
                        }
                        // The foot and the outline follow; the place is kept.
                        this.explainer_touched(cx);
                        cx.notify();
                    }))
                    .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, _| this.explainer_moved()))
                    .relative()
                    .size_full()
                    .child(
                        div().id("learn-explainer").size_full().overflow_y_scroll().track_scroll(&scroll).child(
                            div()
                                .relative()
                                .w_full()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, event: &MouseDownEvent, window, cx| this.explainer_press(event, window, cx)),
                                )
                                // The reading place held through a settings change, in the same frame.
                                .child(super::reading::Hold {
                                    child: content,
                                    probes: state.probes.clone(),
                                    anchor: state.reader.anchor.clone(),
                                    scroll: state.scroll.clone(),
                                })
                                .child(
                                    canvas(
                                        move |bounds, _, _| {
                                            top.set(bounds.origin.y);
                                            origin.set(bounds.origin);
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size(px(1.)),
                                )
                                .children(toolbar),
                        ),
                    )
                    .vertical_scrollbar(&scroll)
                    // A drag's moves and its release, heard anywhere in the window.
                    .child({
                        let entity = cx.entity().downgrade();
                        canvas(
                            |_, _, _| {},
                            move |_, _, window, _| {
                                let moved = entity.clone();
                                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        let _ = moved.update(cx, |this, cx| this.explainer_pointer_moved(event, cx));
                                    }
                                });
                                let up = entity.clone();
                                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                                        let _ = up.update(cx, |this, cx| this.explainer_pointer_up(cx));
                                    }
                                });
                            },
                        )
                        .absolute()
                        .size_0()
                    })
                    // Once laid out: back to where the page was left.
                    .child({
                        let entity = cx.entity().downgrade();
                        let pending = state.reader.restore.get().is_some();
                        canvas(
                            move |_, _, cx| {
                                if pending {
                                    let _ = entity.update(cx, |this, cx| this.restore_explainer_scroll(cx));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_0()
                    })
                    .children(card)
                    .children(self.figure_tip(cx))
                    .children(self.render_explainer_find(cx))
                    .into_any_element()
            }
        };
        let docked = self.outline_open && self.width.get() >= super::reading::OUTLINE_DOCK;
        let position = self.explainer_position();
        let outline = if self.outline_open { self.render_outline(c, docked, position.as_ref(), cx) } else { None };
        let foot = self.render_reading_foot(c, position.as_ref(), cx);
        let (docked_outline, floating_outline) = if docked { (outline, None) } else { (None, outline) };
        let reading = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .children(docked_outline)
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(div().flex_1().min_h_0().child(body)).children(foot))
            .children(floating_outline);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c.background)
            .child(bar)
            .child(reading)
            .when(self.reading_settings_open, |d| d.child(self.render_reading_settings(c, cx)))
            .into_any_element()
    }
}

impl LearnPane {
    /// Add to Tutor, by the selection's end once it is made: a small
    /// floating toolbar inside the page's content, so it scrolls with the
    /// text (placed from where the selection was last painted).
    fn tutor_toolbar(&self, c: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.explainer.as_ref()?;
        let end = state.selection.borrow().end_rect()?;
        let origin = state.origin.get();
        let width = self.width.get();
        const WIDTH: f32 = 132.;
        let left = (f32::from(end.right() - origin.x) - WIDTH / 2.).clamp(8., (width - WIDTH - 16.).max(8.));
        let top = f32::from(end.bottom() - origin.y) + 6.;
        let bar = ui::floating_surface(&c)
            .id("learn-explainer-tutor-bar")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .rounded(ui::radius::LG)
            .p_0p5()
            .child(
                ui::Button::new("learn-explainer-add-to-tutor")
                    .label("Add to Tutor")
                    .leading(ui::Icon::new("message-circle-question-mark"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.add_explainer_selection_to_tutor(cx))),
            );
        Some(div().absolute().left(px(left)).top(px(top)).child(ui::themed(c.floating_scope(), bar)).into_any_element())
    }

    /// Verification runs: where the Add to Tutor toolbar would show (its
    /// anchor, the selection's last line), if it shows.
    pub fn tutor_toolbar_for_test(&self) -> Option<Bounds<Pixels>> {
        self.explainer.as_ref()?.selection.borrow().end_rect()
    }
}

impl Draw<'_> {
    /// The whole page: problems, the header, the blocks.
    pub fn page(&self, pane_width: f32, window: &mut Window) -> AnyElement {
        let avail = (pane_width.min(self.page_width) - 2. * PAGE_PAD).max(200.);
        let items = self.page_items(avail, window);
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(self.page_width))
                    .px(px(PAGE_PAD))
                    .pt(px(36.))
                    .pb(px(80.))
                    .font_family(self.sans.clone())
                    .text_color(self.pal.ink)
                    .child(stack(items, false)),
            )
            .into_any_element()
    }

    /// The page as a visual in a chat's reply (`inline`): its blocks across
    /// `width`, without the page's margins.
    pub fn inline_page(&self, width: f32, window: &mut Window) -> AnyElement {
        let items = self.page_items(width.max(200.), window);
        div().w_full().font_family(self.sans.clone()).text_color(self.pal.ink).child(stack(items, false)).into_any_element()
    }

    /// The page's top-level blocks laid out across `avail`.
    fn page_items(&self, avail: f32, window: &mut Window) -> Vec<Item> {
        let pal = self.pal;
        let doc = self.doc();
        let mut items = Vec::new();
        if !self.loaded.problems.is_empty() {
            let red = pal.class("red").unwrap_or(self.c.danger);
            let n = self.loaded.problems.len();
            let heading = format!(
                "This page uses {} the explainer format doesn't have",
                if n == 1 { "something".to_owned() } else { format!("{n} things") }
            );
            let mut list = div().flex().flex_col().gap(px(2.)).pl(px(20.));
            for problem in self.loaded.problems.iter().take(20) {
                list = list.child(div().child(format!("• {}", problem.lines().next().unwrap_or(""))));
            }
            let element = div()
                .w_full()
                .bg(pal.class("red-soft").unwrap_or(pal.card))
                .border_1()
                .border_color(red)
                .rounded(px(12.))
                .px(px(18.))
                .py(px(12.))
                .font_family(self.sans.clone())
                .text_size(self.sz(14.))
                .line_height(self.sz(21.))
                .text_color(pal.ink)
                .child(div().font_weight(FontWeight::BOLD).text_color(red).mb(px(6.)).child(heading))
                .child(list);
            items.push(Item::new(element, 0., 26.));
        }
        if doc.kicker.is_some() || doc.heading.is_some() || doc.byline.is_some() {
            let mut header = Vec::new();
            if let Some(kicker) = &doc.kicker {
                let text = Text { color: pal.muted, weight: FontWeight::BOLD, ..self.ui_text(12., 12.) };
                let style = FlowStyle { upper: true, ..self.style(&text, Align::Left) };
                header.push(Item::new(self.paragraph_with(kicker, style, &text), 0., 0.));
            }
            if let Some(heading) = &doc.heading {
                let text = Text { weight: FontWeight::BOLD, ..self.ui_text(32., 40.) };
                header.push(Item::new(self.paragraph(heading, &text, Align::Left), 10., 8.));
            }
            if let Some(byline) = &doc.byline {
                let text = Text { color: pal.muted, ..self.ui_text(15., 23.25) };
                header.push(Item::new(self.paragraph(byline, &text, Align::Left), 0., 0.));
            }
            items.push(Item::new(div().w_full().border_b_1().border_color(pal.line).pb(px(18.)).child(stack(header, false)), 0., 26.));
        }
        for block in &doc.blocks {
            self.block(block, Place::Page, avail, window, &mut items);
        }
        // Each top-level block's layout and place recorded, for holding the
        // reading place when the reading settings change (`reading::Hold`).
        let probes = self.page.probes.clone();
        items
            .into_iter()
            .enumerate()
            .map(|(index, item)| Item {
                element: super::reading::Probe { child: item.element, index, probes: probes.clone() }.into_any_element(),
                ..item
            })
            .collect()
    }
}
