//! Previous and next pages, with where the reader is between them.
//!
//! ```ignore
//! Pager::new("bookmarks").previous("Newer").next("Older").page(2, 7).label("51–100 of 342")
//!     .on_previous(cx.listener(|this, _: &ClickEvent, _, cx| ..)).on_next(..)
//! ```

use std::rc::Rc;

use gpui_kit::*;

use crate::components::button::Button;
use crate::styled::StyledExt as _;
use crate::tokens::Type;

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Pager {
    id: ElementId,
    page: usize,
    pages: usize,
    previous: SharedString,
    next: SharedString,
    label: Option<SharedString>,
    on_previous: Option<Handler>,
    on_next: Option<Handler>,
    force: Option<crate::state::Interaction>,
    style: StyleRefinement,
}

impl Pager {
    pub fn new(id: impl Into<ElementId>) -> Pager {
        Pager {
            id: id.into(),
            page: 0,
            pages: 1,
            previous: "Previous".into(),
            next: "Next".into(),
            label: None,
            on_previous: None,
            on_next: None,
            force: None,
            style: StyleRefinement::default(),
        }
    }

    /// The page shown (from 0) of `pages`.
    pub fn page(mut self, page: usize, pages: usize) -> Pager {
        self.page = page;
        self.pages = pages.max(1);
        self
    }

    pub fn previous(mut self, label: impl Into<SharedString>) -> Pager {
        self.previous = label.into();
        self
    }

    pub fn next(mut self, label: impl Into<SharedString>) -> Pager {
        self.next = label.into();
        self
    }

    /// Where the reader is ("51–100 of 342"); "Page 2 of 7" otherwise.
    pub fn label(mut self, label: impl Into<SharedString>) -> Pager {
        self.label = Some(label.into());
        self
    }

    pub fn on_previous(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Pager {
        self.on_previous = Some(Rc::new(handler));
        self
    }

    /// Shows the next button in a state (the gallery's specimens).
    pub fn force_state(mut self, state: Option<crate::state::Interaction>) -> Pager {
        self.force = state;
        self
    }

    pub fn on_next(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Pager {
        self.on_next = Some(Rc::new(handler));
        self
    }
}

impl Styled for Pager {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Pager {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let label = self.label.unwrap_or_else(|| format!("Page {} of {}", self.page + 1, self.pages).into());
        let mut previous = Button::new(crate::components::focus::child_id(&self.id, "previous"))
            .label(self.previous)
            .icon("chevron-left")
            .outline()
            .disabled(self.page == 0);
        if let Some(handler) = self.on_previous {
            previous = previous.on_click(move |event, window, cx| handler(event, window, cx));
        }
        let mut next = Button::new(crate::components::focus::child_id(&self.id, "next"))
            .label(self.next)
            .trailing_icon("chevron-right")
            .outline()
            .disabled(self.page + 1 >= self.pages)
            .force_state(self.force);
        if let Some(handler) = self.on_next {
            next = next.on_click(move |event, window, cx| handler(event, window, cx));
        }
        // One cluster, centred: the range sits between the buttons that
        // change it rather than floating across a wide pane.
        let pager = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(previous)
            .child(
                div().px(px(4.)).flex().justify_center().text_style(Type::Small).tabular_nums().text_color(c.muted_foreground).child(label),
            )
            .child(next);
        gpui_kit::base::StyledExt::refine_style(pager, &self.style)
    }
}
