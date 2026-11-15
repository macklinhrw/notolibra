//! Language servers' docs, drawn (October 31, 2026; design B "Quick Help",
//! docs/design/hover/round1.html): a [`hover_docs::Doc`] as the hover popup,
//! the completion list's docs pane and the parameter hint show it.
//!
//! - **Signature** in a band, in the editor's font and syntax colours.
//! - **Deprecated** as a warning banner; the **summary** a little larger
//!   than the rest of the prose.
//! - **Sections** (Parameters, Returns, Raises, Example, See also…) as a
//!   label column beside their content; parameters as name, a type chip and
//!   their description; examples as code cards with Copy.
//! - **Links** are clickable: the surface decides what each target does
//!   (`on_link`): web pages open in the app's browser, files at their line.

use super::element::Palette;
use ::ui::prelude::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use hover_docs::{Block, CodeBlock, Doc, Entry, Inline, LinkTarget, Section};
use std::rc::Rc;

/// What a click on a link does, and what Copy on an example does.
#[derive(Clone)]
pub struct DocActions {
    pub on_link: Rc<dyn Fn(&LinkTarget, &mut Window, &mut App)>,
    pub on_copy: Rc<dyn Fn(String, &mut App)>,
}

/// How the doc is drawn: `compact` for the parameter hint and the
/// completion pane (no banner padding, smaller summary).
#[derive(Clone, Copy)]
pub struct DocLook {
    pub compact: bool,
    /// Whether to draw the signature band (the parameter hint draws its own).
    pub signature: bool,
    /// No padding around the prose (placed inside another row).
    pub bare: bool,
    /// The expanded docs dialog: larger type, the signature as a card.
    pub large: bool,
}

impl Default for DocLook {
    fn default() -> Self {
        DocLook { compact: false, signature: true, bare: false, large: false }
    }
}

struct Ctx<'a> {
    key: &'a str,
    palette: Palette,
    ui: ::ui::Colors,
    actions: DocActions,
    counter: std::cell::Cell<usize>,
    /// Type scale (larger in the expanded dialog).
    scale: f32,
}

impl Ctx<'_> {
    fn sz(&self, size: f32) -> Pixels {
        px((size * self.scale).round())
    }

    fn id(&self, part: &str) -> ElementId {
        let n = self.counter.get();
        self.counter.set(n + 1);
        ElementId::Name(SharedString::from(format!("{}-{part}-{n}", self.key)))
    }
}

/// The whole doc: signature band, then banner, summary, prose and sections.
pub fn doc_element(key: &str, doc: &Doc, look: DocLook, actions: DocActions, cx: &App) -> AnyElement {
    let ctx = Ctx {
        key,
        palette: Palette::current(cx),
        ui: *::ui::colors(cx),
        actions,
        counter: Default::default(),
        scale: if look.large { 1.15 } else { 1. },
    };
    let c = ctx.ui;
    let mut root = div().flex().flex_col().min_w_0();
    if look.signature
        && let Some(signature) = &doc.signature
    {
        let band = div().px(px(14.)).py(px(9.)).bg(c.surface_sunken.opacity(0.55)).border_color(c.border).child(code_text(
            &ctx,
            signature,
            ctx.sz(12.5),
        ));
        // In the dialog the band is a card of its own; in a popup it runs edge to edge.
        root = root.child(if look.large { band.rounded(px(8.)).border_1().mb(px(6.)) } else { band.border_b_1() });
    }
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(if look.large { 10. } else { 8. }))
        .min_w_0()
        .when(!look.bare && !look.large, |d| d.px(px(14.)).pt(px(10.)).pb(ctx.sz(12.)))
        .when(look.large, |d| d.pt(px(8.)));
    let mut empty = true;
    if let Some(deprecated) = &doc.deprecated {
        empty = false;
        body = body.child(
            div()
                .flex()
                .gap(px(8.))
                .items_start()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(7.))
                .bg(c.warning.opacity(0.1))
                .border_1()
                .border_color(c.warning.opacity(0.3))
                .child(div().pt(px(2.)).child(Icon::new("triangle-alert").size_px(px(13.)).color(c.warning)))
                .child(div().flex_1().min_w_0().child(inline_element(
                    &ctx,
                    &prepend_bold("Deprecated. ", deprecated),
                    c.foreground,
                    ctx.sz(12.5),
                ))),
        );
    }
    if !doc.summary.is_empty() {
        empty = false;
        body = body.child(inline_element(&ctx, &doc.summary, c.foreground, ctx.sz(if look.compact { 12.5 } else { 13.5 })));
    }
    for block in &doc.body {
        empty = false;
        body = body.child(block_element(&ctx, block));
    }
    for section in &doc.sections {
        empty = false;
        body = body.child(section_element(&ctx, section, look));
    }
    if !empty {
        root = root.child(body);
    }
    root.into_any_element()
}

/// A problem's message: `backticked` names as inline code, line breaks kept.
pub fn message_element(key: &str, message: &str, color: Hsla, actions: DocActions, cx: &App) -> AnyElement {
    let ctx = Ctx { key, palette: Palette::current(cx), ui: *::ui::colors(cx), actions, counter: Default::default(), scale: 1. };
    let mut inlines = Vec::new();
    for (i, line) in message.lines().enumerate() {
        if i > 0 {
            inlines.push(Inline::LineBreak);
        }
        // Odd pieces between backticks are code (an unmatched one stays text).
        let pieces: Vec<&str> = line.split('`').collect();
        let closed = pieces.len() % 2 == 1;
        for (j, piece) in pieces.iter().enumerate() {
            if piece.is_empty() {
                continue;
            }
            if j % 2 == 1 && (closed || j + 1 < pieces.len()) {
                inlines.push(Inline::Code((*piece).to_owned()));
            } else {
                inlines.push(Inline::Text(if j % 2 == 1 { format!("`{piece}") } else { (*piece).to_owned() }));
            }
        }
    }
    inline_element(&ctx, &inlines, color, ctx.sz(12.5))
}

/// The inlines' text without styling (a link's label on a button).
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(t) | Inline::Code(t) => out.push_str(t),
            Inline::Emphasis(i) | Inline::Strong(i) | Inline::Strike(i) => out.push_str(&plain_text(i)),
            Inline::Link(link) => out.push_str(&plain_text(&link.text)),
            Inline::LineBreak => out.push(' '),
            Inline::Math(tex) => out.push_str(&hover_docs::tex_to_unicode(tex).unwrap_or_else(|| tex.clone())),
        }
    }
    out
}

/// Bold text before the inlines (the banner's "Deprecated.").
fn prepend_bold(text: &str, rest: &[Inline]) -> Vec<Inline> {
    let mut all = vec![Inline::Strong(vec![Inline::Text(text.to_owned())])];
    all.extend(rest.iter().cloned());
    all
}

/// Code in the editor's font, coloured as the Code applet colours it.
fn code_text(ctx: &Ctx, code: &CodeBlock, size: Pixels) -> AnyElement {
    let text = code.text.trim_end_matches('\n').to_owned();
    let language = if code.language.is_empty() { "plaintext" } else { code.language.as_str() };
    let tokens = if text.len() <= 20_000 { code_syntax::highlight_snippet(language, &text) } else { Vec::new() };
    let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = tokens
        .iter()
        .filter(|t| t.end <= text.len() && t.start < t.end)
        .map(|t| {
            (
                t.start..t.end,
                HighlightStyle {
                    color: Some(ctx.palette.role(t.style.color)),
                    font_style: t.style.italic.then_some(FontStyle::Italic),
                    ..Default::default()
                },
            )
        })
        .collect();
    div()
        .font_family(SharedString::from(crate::code::MONO))
        .text_size(size)
        .line_height(size * 1.55)
        .text_color(ctx.palette.text)
        .child(StyledText::new(SharedString::from(text)).with_highlights(highlights))
        .into_any_element()
}

/// Inline content as one text run: code, emphasis and links styled, links clickable.
fn inline_element(ctx: &Ctx, inlines: &[Inline], color: Hsla, size: Pixels) -> AnyElement {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut links: Vec<(std::ops::Range<usize>, LinkTarget)> = Vec::new();
    flatten(ctx, inlines, &mut text, &mut highlights, &mut links, HighlightStyle::default());
    let styled = StyledText::new(SharedString::from(text)).with_highlights(highlights);
    let shown: AnyElement = if links.is_empty() {
        styled.into_any_element()
    } else {
        let ranges = links.iter().map(|(r, _)| r.clone()).collect();
        let targets: Vec<LinkTarget> = links.into_iter().map(|(_, t)| t).collect();
        let on_link = ctx.actions.on_link.clone();
        InteractiveText::new(ctx.id("text"), styled)
            .on_click(ranges, move |index, window, cx| {
                if let Some(target) = targets.get(index) {
                    on_link(target, window, cx);
                    cx.stop_propagation();
                }
            })
            .into_any_element()
    };
    div().text_size(size).line_height(size * 1.5).text_color(color).min_w_0().child(shown).into_any_element()
}

fn flatten(
    ctx: &Ctx,
    inlines: &[Inline],
    text: &mut String,
    highlights: &mut Vec<(std::ops::Range<usize>, HighlightStyle)>,
    links: &mut Vec<(std::ops::Range<usize>, LinkTarget)>,
    style: HighlightStyle,
) {
    // Only text leaves add runs, each once with its whole style: gpui wants
    // runs in order and never overlapping.
    let c = ctx.ui;
    let leaf = |text: &mut String, piece: &str, style: HighlightStyle, highlights: &mut Vec<(std::ops::Range<usize>, HighlightStyle)>| {
        let start = text.len();
        text.push_str(piece);
        if style != HighlightStyle::default() && text.len() > start {
            highlights.push((start..text.len(), style));
        }
    };
    for inline in inlines {
        match inline {
            Inline::Text(t) => leaf(text, t, style, highlights),
            Inline::LineBreak => text.push('\n'),
            // Math in a line of prose: as Unicode (𝒩, ∼, ½, subscripts),
            // in the summary's colour; TeX that has no Unicode form shows as
            // its source, like code.
            Inline::Math(tex) => match hover_docs::tex_to_unicode(tex) {
                Some(math) => leaf(text, &math, HighlightStyle { color: Some(style.color.unwrap_or(c.foreground)), ..style }, highlights),
                None => leaf(
                    text,
                    tex,
                    HighlightStyle { color: Some(c.foreground), background_color: Some(c.foreground.opacity(0.08)), ..style },
                    highlights,
                ),
            },
            Inline::Code(code) => {
                let code_style = HighlightStyle {
                    color: Some(style.color.unwrap_or(c.foreground)),
                    background_color: Some(c.foreground.opacity(0.08)),
                    ..style
                };
                leaf(text, code, code_style, highlights);
            }
            Inline::Emphasis(inner) => {
                flatten(ctx, inner, text, highlights, links, HighlightStyle { font_style: Some(FontStyle::Italic), ..style })
            }
            Inline::Strong(inner) => flatten(
                ctx,
                inner,
                text,
                highlights,
                links,
                HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), color: Some(style.color.unwrap_or(c.foreground)), ..style },
            ),
            Inline::Strike(inner) => flatten(
                ctx,
                inner,
                text,
                highlights,
                links,
                HighlightStyle { strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: None }), ..style },
            ),
            Inline::Link(link) => {
                let start = text.len();
                let link_style = HighlightStyle {
                    color: Some(c.accent),
                    underline: Some(UnderlineStyle { thickness: px(1.), color: Some(c.accent.opacity(0.45)), wavy: false }),
                    ..style
                };
                flatten(ctx, &link.text, text, highlights, links, link_style);
                // Web pages get the arrow that says they open elsewhere.
                if matches!(link.target, LinkTarget::Web(_)) {
                    leaf(text, " ↗", HighlightStyle { underline: None, ..link_style }, highlights);
                }
                if text.len() > start {
                    links.push((start..text.len(), link.target.clone()));
                }
            }
        }
    }
}

fn block_element(ctx: &Ctx, block: &Block) -> AnyElement {
    let c = ctx.ui;
    match block {
        Block::Paragraph(inlines) => inline_element(ctx, inlines, c.muted_foreground, ctx.sz(12.5)),
        Block::Code(code) => code_card(ctx, code, false),
        Block::Preformatted(text) => div()
            .font_family(SharedString::from(crate::code::MONO))
            .text_size(ctx.sz(12.))
            .line_height(px(18.))
            .text_color(c.muted_foreground)
            .child(text.trim_end_matches('\n').to_owned())
            .into_any_element(),
        Block::Heading { content, .. } => div()
            .pt(px(2.))
            .child(inline_element(ctx, content, c.foreground, ctx.sz(12.5)))
            .font_weight(FontWeight::SEMIBOLD)
            .into_any_element(),
        Block::List { ordered, items } => div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .children(items.iter().enumerate().map(|(i, item)| {
                let marker = if *ordered { format!("{}.", i + 1) } else { "•".to_owned() };
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().w(px(14.)).flex_none().text_size(ctx.sz(12.5)).text_color(c.muted_foreground).child(marker))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).children(item.iter().map(|b| block_element(ctx, b))))
            }))
            .into_any_element(),
        Block::Quote(blocks) => div()
            .pl(px(10.))
            .border_l_2()
            .border_color(c.border)
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(blocks.iter().map(|b| block_element(ctx, b)))
            .into_any_element(),
        Block::Table { header, rows } => {
            let cell = |content: &Vec<Inline>, head: bool| {
                div().flex_1().min_w_0().px(px(6.)).py(px(3.)).child(inline_element(
                    ctx,
                    content,
                    if head { c.foreground } else { c.muted_foreground },
                    ctx.sz(12.),
                ))
            };
            div()
                .flex()
                .flex_col()
                .rounded(px(6.))
                .border_1()
                .border_color(c.border)
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .bg(c.foreground.opacity(0.04))
                        .font_weight(FontWeight::SEMIBOLD)
                        .children(header.iter().map(|h| cell(h, true))),
                )
                .children(
                    rows.iter().map(|row| div().flex().border_t_1().border_color(c.border).children(row.iter().map(|r| cell(r, false)))),
                )
                .into_any_element()
        }
        Block::Rule => div().h(px(1.)).bg(c.border).into_any_element(),
        // Display math, drawn by the app's KaTeX (as notes draw it), centred,
        // scrolling sideways when wider than the popup.
        Block::Math(tex) => div()
            .id(ctx.id("math"))
            .w_full()
            .overflow_x_scroll()
            .py(px(4.))
            .flex()
            .justify_center()
            .child(MathBlock { tex: tex.clone(), size: ctx.sz(14.5), color: c.foreground })
            .into_any_element(),
    }
}

/// A code card; examples get Copy.
fn code_card(ctx: &Ctx, code: &CodeBlock, copy: bool) -> AnyElement {
    let c = ctx.ui;
    let text = code.text.clone();
    let on_copy = ctx.actions.on_copy.clone();
    div()
        .relative()
        .rounded(px(7.))
        .bg(c.surface_sunken.opacity(0.7))
        .border_1()
        .border_color(c.border)
        .px(px(10.))
        .py(px(8.))
        .child(code_text(ctx, code, ctx.sz(12.)))
        .when(copy, |d| {
            d.child(
                div().absolute().top(px(5.)).right(px(5.)).child(
                    Button::new(ctx.id("copy")).label("Copy").outline().xsmall().on_click(move |_, _, cx| on_copy(text.clone(), cx)),
                ),
            )
        })
        .into_any_element()
}

fn entry_element(ctx: &Ctx, entry: &Entry) -> AnyElement {
    let c = ctx.ui;
    let mut head = div().flex().flex_wrap().items_center().gap(px(6.));
    if let Some(name) = &entry.name {
        head = head.child(
            div()
                .font_family(SharedString::from(crate::code::MONO))
                .text_size(ctx.sz(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ctx.palette.name)
                .child(name.clone()),
        );
    }
    let mut chip = entry.ty.clone().unwrap_or_default();
    for tag in &entry.tags {
        chip = if chip.is_empty() { tag.clone() } else { format!("{chip} · {tag}") };
    }
    if !chip.is_empty() {
        head = head.child(
            div()
                .font_family(SharedString::from(crate::code::MONO))
                .text_size(ctx.sz(11.5))
                .text_color(c.muted_foreground)
                .bg(c.foreground.opacity(0.07))
                .rounded(px(4.))
                .px(px(5.))
                .child(chip),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .when(entry.name.is_some() || entry.ty.is_some() || !entry.tags.is_empty(), |d| d.child(head))
        .children(entry.description.iter().map(|b| block_element(ctx, b)))
        .into_any_element()
}

fn section_element(ctx: &Ctx, section: &Section, look: DocLook) -> AnyElement {
    let c = ctx.ui;
    let example = matches!(section.kind, hover_docs::SectionKind::Example);
    let content =
        div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).children(section.entries.iter().map(|e| entry_element(ctx, e))).children(
            section.blocks.iter().map(|b| match b {
                Block::Code(code) => code_card(ctx, code, example && !look.compact),
                other => block_element(ctx, other),
            }),
        );
    div()
        .flex()
        .gap(ctx.sz(12.))
        .pt(px(8.))
        .border_t_1()
        .border_color(c.border)
        .child(
            div()
                .w(px(if look.compact { 70. } else { 86. }))
                .flex_none()
                .pt(px(2.))
                .text_size(ctx.sz(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.muted_foreground)
                .child(section.kind.label().to_owned()),
        )
        .child(content)
        .into_any_element()
}

/// Display math, laid out by the app's KaTeX port when the element is laid
/// out (it needs the window), drawn as notes draw formulas.
struct MathBlock {
    tex: String,
    size: Pixels,
    color: Hsla,
}

impl IntoElement for MathBlock {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for MathBlock {
    type RequestLayoutState = std::sync::Arc<crate::editor::math::MathLayout>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout = crate::editor::math::with_shared(|cache| cache.layout(&self.tex, true, self.size, self.color, window));
        let mut style = Style::default();
        style.size.width = layout.width.into();
        style.size.height = (layout.ascent + layout.descent).into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), layout)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        crate::editor::math::paint(layout, point(bounds.left(), bounds.top() + layout.ascent), window);
    }
}
