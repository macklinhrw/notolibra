//! Containers and form structure: cards, separators, section headers,
//! form fields (label, control, help, error) and empty states.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, FONT, Type, radius};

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
        let card = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.))
            .rounded(radius::LG)
            .font_family(FONT)
            .text_style(Type::Body)
            .text_color(c.foreground)
            .when(!self.sunken, |d| d.bg(c.surface).border_1().border_color(c.border))
            .when(self.sunken, |d| d.bg(c.surface_sunken))
            .when(self.raised, |d| d.elevation(Elevation::Md))
            .children(self.children);
        gpui_kit::base::StyledExt::refine_style(card, &self.style)
    }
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
        SectionHeader { title: title.into(), description: None, overline: false, page: false, actions: Vec::new(), style: StyleRefinement::default() }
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
            div().text_style(Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(c.muted_foreground).child(self.title.to_uppercase())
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
            .child(div().flex().flex_col().gap(px(2.)).min_w_0().child(title).when_some(self.description, |d, description| d.child(div().text_style(Type::Small).text_color(c.muted_foreground).child(description))))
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
        Field { label: label.into(), help: None, error: None, required: false, inline: false, control: None, style: StyleRefinement::default() }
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
            (Some(error), _) => Some(div().flex().items_center().gap(px(4.)).text_style(Type::Small).text_color(c.danger).child(Icon::new("circle-alert").size(crate::IconSize::Xs).color(c.danger)).child(error)),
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
            div().flex().flex_col().gap(px(6.)).font_family(FONT).child(label).children(self.control.map(|control| div().mt(px(2.)).child(control))).children(note)
        };
        gpui_kit::base::StyledExt::refine_style(field, &self.style)
    }
}

/// What a pane or list shows with nothing in it: an icon, what's missing,
/// why, and what to do.
#[derive(IntoElement)]
pub struct EmptyState {
    icon: Option<&'static str>,
    title: SharedString,
    description: Option<SharedString>,
    actions: Vec<AnyElement>,
    style: StyleRefinement,
}

impl EmptyState {
    pub fn new(title: impl Into<SharedString>) -> EmptyState {
        EmptyState { icon: None, title: title.into(), description: None, actions: Vec::new(), style: StyleRefinement::default() }
    }

    pub fn icon(mut self, name: &'static str) -> EmptyState {
        self.icon = Some(name);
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
        let empty = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .p(px(24.))
            .font_family(FONT)
            .text_center()
            .when_some(self.icon, |d, icon| d.child(div().mb(px(4.)).p(px(10.)).rounded(radius::LG).bg(c.foreground.opacity(0.06)).child(Icon::new(icon).size_px(px(22.)).color(c.muted_foreground))))
            .child(div().text_style(Type::BodyStrong).text_color(c.foreground).child(self.title))
            .when_some(self.description, |d, description| d.child(div().max_w(px(320.)).text_style(Type::Small).text_color(c.muted_foreground).child(description)))
            .when(!self.actions.is_empty(), |d| d.child(div().mt(px(8.)).flex().gap(px(8.)).children(self.actions)));
        gpui_kit::base::StyledExt::refine_style(empty, &self.style)
    }
}
