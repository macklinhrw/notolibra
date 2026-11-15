//! A file sent alone, as a card (T3 Code's user message file cards,
//! upstream 67eebaca2 `1da41f949`): 256 px, 16 px corners, a 36 px icon
//! tile, the name (14 px medium, underlined under the pointer) over its
//! size or place (12 px muted).
//!
//! ```ignore
//! FileCard::new("file-1", "Report.pdf").detail("2.4 MB").icon("file-text").on_click(..)
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{CONTROL_WEIGHT, Type, radius};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct FileCard {
    id: ElementId,
    name: SharedString,
    detail: Option<SharedString>,
    icon: SharedString,
    fill: Option<Hsla>,
    on_click: Option<ClickHandler>,
}

impl FileCard {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> FileCard {
        FileCard { id: id.into(), name: name.into(), detail: None, icon: "file".into(), fill: None, on_click: None }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> FileCard {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, name: &str) -> FileCard {
        self.icon = SharedString::from(name.to_owned());
        self
    }

    /// The card's fill (a message bubble's colour); the surface by default.
    pub fn fill(mut self, fill: Hsla) -> FileCard {
        self.fill = Some(fill);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> FileCard {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for FileCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let group: SharedString = format!("ui-file-card-{:?}", self.id).into();
        div()
            .id(self.id)
            .group(group.clone())
            .w(px(256.))
            .flex()
            .items_center()
            .gap(px(10.))
            .py(px(8.))
            .pl(px(8.))
            .pr(px(4.))
            .rounded(px(16.))
            .bg(self.fill.unwrap_or(c.surface))
            .child(
                div()
                    .size(px(36.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::LG)
                    .bg(c.background.opacity(0.6))
                    .child(Icon::new(&self.icon).size_px(px(18.)).color(c.muted_foreground)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_style(Type::Large)
                            .font_weight(CONTROL_WEIGHT)
                            .text_color(c.foreground)
                            .group_hover(group.clone(), |s| s.underline())
                            .child(self.name),
                    )
                    .when_some(self.detail, |d, detail| {
                        d.child(div().truncate().text_style(Type::Small).text_color(c.muted_foreground).child(detail))
                    }),
            )
            .when_some(self.on_click, |d, handler| d.cursor_pointer().on_click(move |event, window, cx| handler(event, window, cx)))
    }
}
