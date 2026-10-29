//! A toolbar: a row of controls of one size, in groups split by rules.
//!
//! ```ignore
//! Toolbar::new().size(Size::Sm)
//!     .child(Button::new("back").icon("arrow-left").quiet().size(Size::Sm))
//!     .separator()
//!     .child(Segmented::new("mode").segments(["Read", "Write"]).size(Size::Sm))
//!     .spacer()
//!     .child(Button::new("more").icon("ellipsis").quiet().size(Size::Sm))
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size};

#[derive(IntoElement)]
pub struct Toolbar {
    size: Size,
    bordered: bool,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Toolbar {
    pub fn new() -> Toolbar {
        Toolbar { size: Size::Sm, bordered: false, children: Vec::new(), style: StyleRefinement::default() }
    }

    /// The controls' size; the bar is 12 px taller (default `Sm`).

    /// A rule under the bar.
    pub fn bordered(mut self) -> Toolbar {
        self.bordered = true;
        self
    }

    /// A rule between groups.
    pub fn separator(mut self) -> Toolbar {
        self.children.push(ToolbarPart::Separator.into_any_element());
        self
    }

    /// Pushes what follows to the end.
    pub fn spacer(mut self) -> Toolbar {
        self.children.push(div().flex_1().into_any_element());
        self
    }
}

impl Default for Toolbar {
    fn default() -> Toolbar {
        Toolbar::new()
    }
}

#[derive(IntoElement)]
enum ToolbarPart {
    Separator,
}

impl RenderOnce for ToolbarPart {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        match self {
            ToolbarPart::Separator => div().w(px(1.)).h(px(16.)).mx(px(4.)).flex_none().bg(crate::colors(cx).border),
        }
    }
}

impl Styled for Toolbar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Toolbar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Toolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .h(self.size.height() + px(12.))
            .px(px(6.))
            .font_family(FONT)
            .text_style(self.size.text())
            .text_color(c.foreground)
            .when(self.bordered, |d| d.border_b_1().border_color(c.border))
            .children(self.children);
        gpui_kit::base::StyledExt::refine_style(bar, &self.style)
    }
}

crate::sizable!(Toolbar);
