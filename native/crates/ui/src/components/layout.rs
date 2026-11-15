//! Containers and form structure: cards, separators, section headers,
//! form fields (label, control, help, error) and empty states.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

/// A bordered surface grouping related content. `.child(..)` adds content;
/// `Styled` sets padding and layout (the default is `p_4`, a column).
#[derive(IntoElement)]
pub struct Card {
    raised: bool,
    sunken: bool,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Card {
    pub fn new() -> Card {
        Card { raised: false, sunken: false, children: Vec::new(), style: StyleRefinement::default() }
    }

    /// With a shadow, floating over its surroundings.
    pub fn raised(mut self) -> Card {
        self.raised = true;
        self
    }

    /// A well: a step below the surface, no border.
    pub fn sunken(mut self) -> Card {
        self.sunken = true;
        self
    }
}

impl Default for Card {
    fn default() -> Card {
        Card::new()
    }
}

impl Styled for Card {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Card {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Card {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        // Three levels: a well (a step below, a dark inner edge at its top),
        // the bordered surface, and a raised card a step lighter with a lit
        // top rim and a dark depth shadow (T3 Code's cards; no glow).
        // In a theme whose surface is its page colour (Tokyo Night), a card
        // takes a faint step of the text colour so it still reads as a
        // surface, not an outline.
        let surface =
            if crate::tint::contrast(c.surface, c.background) < 1.05 { crate::mix(c.surface, c.foreground, 0.03) } else { c.surface };
        let card = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.))
            .rounded(radius::LG)
            .font_family(FONT)
            .text_style(Type::Body)
            .text_color(c.foreground)
            .when(!self.sunken && !self.raised, |d| d.bg(surface).border_1().border_color(c.border))
            // Raised inline: a lighter fill, a lit rim and a short dark drop
            // (Elevation::Sm); the deep Md drop is for what floats over content.
            .when(self.raised, |d| {
                d.bg(crate::mix(surface, c.foreground, 0.05)).border_1().border_color(c.border).shadow({
                    let mut s = vec![bordered_rim(c, 0.09)];
                    s.extend(crate::Elevation::Sm.shadows());
                    s
                })
            })
            .when(self.sunken, |d| {
                d.bg(crate::mix(c.surface_sunken, hsla(0., 0., 0., 1.), 0.32))
                    .border_1()
                    .border_color(c.foreground.opacity(0.09))
                    .shadow(vec![inset_line(hsla(0., 0., 0., 0.4), 2.)])
            })
            .children(self.children);
        gpui_kit::base::StyledExt::refine_style(card, &self.style)
    }
}

/// A 1 px inset line along the top edge, inside the corners: a lit rim
/// (light colour) or a well's shaded lip (dark).
fn inset_line(color: Hsla, y: f32) -> BoxShadow {
    BoxShadow { color, offset: point(px(0.), px(y)), blur_radius: px(0.), spread_radius: px(0.), inset: true }
}

/// The lit rim of a surface with a 1 px border: gpui paints the border over
/// the inset shadow's first pixel, so the rim reaches 2 px to show 1.
pub(crate) fn bordered_rim(c: &crate::theme::Colors, strength: f32) -> BoxShadow {
    inset_line(c.foreground.opacity(strength), 2.)
}

/// A one-pixel rule: horizontal by default.
pub fn separator(cx: &App) -> Div {
    div().hairline(crate::colors(cx).border)
}

/// A vertical rule, for toolbars.
pub fn vertical_separator(cx: &App) -> Div {
    div().w(px(1.)).h(px(16.)).flex_none().bg(crate::colors(cx).border)
}

/// A section's heading, with optional description and trailing actions.
#[derive(IntoElement)]
pub struct SectionHeader {
    title: SharedString,
    description: Option<SharedString>,
    overline: bool,
    page: bool,
    actions: Vec<AnyElement>,
    style: StyleRefinement,
}

impl SectionHeader {
    pub fn new(title: impl Into<SharedString>) -> SectionHeader {
        SectionHeader {
            title: title.into(),
            description: None,
            overline: false,
            page: false,
            actions: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> SectionHeader {
        self.description = Some(description.into());
        self
    }

    /// A small caps-style label over a list (`RECENT`), not a title.
    pub fn overline(mut self) -> SectionHeader {
        self.overline = true;
        self
    }

    /// A pane's own title (History, Bookmarks), larger, its actions
    /// centred on it.
    pub fn page(mut self) -> SectionHeader {
        self.page = true;
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> SectionHeader {
        self.actions.push(action.into_any_element());
        self
    }
}

impl Styled for SectionHeader {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let title = if self.overline {
            div().text_style(Type::Small).font_weight(FontWeight::MEDIUM).text_color(c.muted_foreground).child(self.title.to_uppercase())
        } else {
            div().text_style(if self.page { Type::Display } else { Type::Title }).text_color(c.foreground).child(self.title)
        };
        let header = div()
            .flex()
            .when(self.page, |d| d.items_center())
            .when(!self.page, |d| d.items_start())
            .justify_between()
            .gap(px(12.))
            .font_family(FONT)
            .child(div().flex().flex_col().gap(px(2.)).min_w_0().child(title).when_some(self.description, |d, description| {
                d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(description))
            }))
            .when(!self.actions.is_empty(), |d| d.child(div().flex().flex_none().items_center().gap(px(4.)).children(self.actions)));
        gpui_kit::base::StyledExt::refine_style(header, &self.style)
    }
}

/// A form row: a label, its control, and help or an error under it.
/// `inline()` puts the label and help on the left and the control on the
/// right (settings rows).
#[derive(IntoElement)]
pub struct Field {
    label: SharedString,
    help: Option<SharedString>,
    error: Option<SharedString>,
    required: bool,
    inline: bool,
    control: Option<AnyElement>,
    style: StyleRefinement,
}

impl Field {
    pub fn new(label: impl Into<SharedString>) -> Field {
        Field {
            label: label.into(),
            help: None,
            error: None,
            required: false,
            inline: false,
            control: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> Field {
        self.help = Some(help.into());
        self
    }

    /// Shown instead of the help, in the danger colour.
    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Field {
        self.error = error.map(Into::into);
        self
    }

    pub fn required(mut self) -> Field {
        self.required = true;
        self
    }

    pub fn inline(mut self) -> Field {
        self.inline = true;
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Field {
        self.control = Some(control.into_any_element());
        self
    }
}

impl Styled for Field {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Field {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let label = div()
            .flex()
            .gap(px(2.))
            .text_style(Type::Body)
            .font_weight(FontWeight::MEDIUM)
            .text_color(c.foreground)
            .child(self.label)
            .when(self.required, |d| d.child(div().text_color(c.danger).child("*")));
        let note = match (self.error, self.help) {
            (Some(error), _) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_style(Type::Small)
                    .text_color(c.danger)
                    .child(Icon::new("circle-alert").size(crate::IconSize::Xs).color(c.danger))
                    .child(error),
            ),
            (None, Some(help)) => Some(div().text_style(Type::Small).text_color(c.muted_foreground).child(help)),
            (None, None) => None,
        };
        let field = if self.inline {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(24.))
                .font_family(FONT)
                .child(div().flex().flex_col().gap(px(2.)).min_w_0().flex_1().child(label).children(note))
                .children(self.control.map(|control| div().flex_none().child(control)))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .font_family(FONT)
                .child(label)
                .children(self.control.map(|control| div().mt(px(2.)).child(control)))
                .children(note)
        };
        gpui_kit::base::StyledExt::refine_style(field, &self.style)
    }
}

/// What a pane or list shows with nothing in it: an icon, what's missing,
/// why, and what to do.
#[derive(IntoElement)]
pub struct EmptyState {
    icon: Option<&'static str>,
    busy: bool,
    title: SharedString,
    description: Option<SharedString>,
    actions: Vec<AnyElement>,
    style: StyleRefinement,
}

impl EmptyState {
    pub fn new(title: impl Into<SharedString>) -> EmptyState {
        EmptyState {
            icon: None,
            busy: false,
            title: title.into(),
            description: None,
            actions: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    pub fn icon(mut self, name: &'static str) -> EmptyState {
        self.icon = Some(name);
        self
    }

    /// Still filling (indexing, loading): a spinner in the picture's tile
    /// in place of the icon.
    pub fn busy(mut self, busy: bool) -> EmptyState {
        self.busy = busy;
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> EmptyState {
        self.description = Some(description.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> EmptyState {
        self.actions.push(action.into_any_element());
        self
    }
}

impl Styled for EmptyState {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        // The picture: a raised tile (a step lighter, a hairline, a lit
        // rim, a dark drop), as T3 Code's Empty has it.
        let glyph = |icon: &'static str| {
            Icon::new(icon).size(crate::IconSize::Lg).color(crate::mix(c.muted_foreground, c.foreground, 0.65)).into_any_element()
        };
        let spinner = || {
            crate::components::spinner::Spinner::new("empty-state-busy")
                .size(crate::IconSize::Lg)
                .color(crate::mix(c.muted_foreground, c.foreground, 0.65))
                .into_any_element()
        };
        let tile = |picture: AnyElement| {
            div().mb(px(16.)).child(
                div()
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::LG)
                    .bg(crate::mix(c.surface, c.foreground, 0.05))
                    .border_1()
                    .border_color(c.border)
                    .shadow({
                        let mut s = vec![bordered_rim(c, 0.1)];
                        s.extend(crate::Elevation::Md.shadows());
                        s
                    })
                    .child(picture),
            )
        };
        // The title a clear step above the description: in a theme whose text
        // and muted text are close (Tokyo Night), the title is lifted toward
        // the theme's extreme.
        let title_color = if crate::tint::contrast(c.foreground, c.surface) < crate::tint::contrast(c.muted_foreground, c.surface) * 1.4 {
            crate::mix(c.foreground, if crate::tint::is_light(c) { hsla(0., 0., 0., 1.) } else { hsla(0., 0., 1., 1.) }, 0.35)
        } else {
            c.foreground
        };
        let empty = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(24.))
            .font_family(FONT)
            .text_center()
            .when(self.busy, |d| d.child(tile(spinner())))
            .when_some(self.icon.filter(|_| !self.busy), |d, icon| d.child(tile(glyph(icon))))
            .child(div().text_style(Type::Heading).text_color(title_color).child(self.title))
            .when_some(self.description, |d, description| {
                d.child(div().mt(px(6.)).max_w(px(320.)).text_style(Type::Body).text_color(c.muted_foreground).child(description))
            })
            .when(!self.actions.is_empty(), |d| d.child(div().mt(px(16.)).flex().gap(px(8.)).children(self.actions)));
        gpui_kit::base::StyledExt::refine_style(empty, &self.style)
    }
}
