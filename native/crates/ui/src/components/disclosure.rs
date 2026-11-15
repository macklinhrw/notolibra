//! A disclosure: a chevron and a label that show or hide what follows (a
//! preview, advanced options, a group of results). The caller owns whether
//! it's open and draws the content when it is.
//!
//! ```ignore
//! Disclosure::new("preview", "Template preview").open(self.open).on_toggle(cx.listener(|this, open: &bool, _, cx| ..))
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{IconSize, Type, radius};

type Handler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Disclosure {
    id: ElementId,
    label: SharedString,
    open: bool,
    detail: Option<SharedString>,
    on_toggle: Option<Handler>,
    heading: bool,
    disabled: bool,
    force: Option<Interaction>,
    style: StyleRefinement,
}

impl Disclosure {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Disclosure {
        Disclosure {
            id: id.into(),
            label: label.into(),
            open: false,
            detail: None,
            on_toggle: None,
            heading: false,
            disabled: false,
            force: None,
            style: StyleRefinement::default(),
        }
    }

    /// A section's heading (a page's Properties, a panel's group): the
    /// title size, semibold.
    pub fn heading(mut self) -> Disclosure {
        self.heading = true;
        self
    }

    pub fn open(mut self, open: bool) -> Disclosure {
        self.open = open;
        self
    }

    /// Muted text after the label (a count).
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Disclosure {
        self.detail = Some(detail.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Disclosure {
        self.disabled = disabled;
        self
    }

    /// Shows a state statically, for the gallery.
    pub fn force_state(mut self, state: Option<Interaction>) -> Disclosure {
        self.force = state;
        self
    }

    /// The next state when activated.
    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Disclosure {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl Styled for Disclosure {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Disclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let open = self.open;
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = crate::components::focus::visible(&focus, window);
        let ringed = !self.disabled && (ringed || self.force == Some(Interaction::FocusVisible));
        let hovered = !self.disabled && self.force == Some(Interaction::Hover);
        // The label rests a step below full strength and brightens with its
        // chevron on hover; the row's own wash shows it's one target.
        let rest = if self.heading { c.foreground } else { crate::mix(c.muted_foreground, c.foreground, 0.55) };
        let chevron = if hovered { c.foreground } else { c.muted_foreground };
        let group: SharedString = "ui-disclosure".into();
        let text = if self.heading { Type::Large } else { Type::Body };
        let row = gpui_kit::base::Button::new(self.id)
            .group(group.clone())
            .track_focus(&focus)
            .accessibility_label(self.label.clone())
            .disabled(self.disabled)
            .justify_start()
            .gap(px(if self.heading { 6. } else { 4. }))
            .h(px(if self.heading { 28. } else { 24. }))
            .pl(px(6.))
            .pr(px(8.))
            .rounded(radius::MD)
            .text_style(text)
            .when(self.heading, |d| d.font_weight(FontWeight::SEMIBOLD))
            .text_color(if hovered { c.foreground } else { rest })
            .when(hovered, |d| d.bg(c.hover))
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            .when(!self.disabled, |d| d.cursor_pointer().hover(move |s| s.text_color(c.foreground).bg(c.hover)))
            .when(ringed, |d| d.relative().child(crate::components::focus::inset_ring(radius::MD, c.ring, c.background)))
            .child(
                Icon::new(if open { "chevron-down" } else { "chevron-right" })
                    .size(if self.heading { IconSize::Md } else { IconSize::Sm })
                    .color(chevron)
                    .when(!self.disabled, |i| i.group_hover(group.clone(), c.foreground)),
            )
            // The label and its count share a baseline.
            .child(div().flex().items_baseline().gap(px(6.)).child(self.label).when_some(self.detail, |d, detail| {
                d.child(
                    div()
                        .text_style(Type::Small)
                        .line_height(text.line_height())
                        .font_weight(FontWeight::NORMAL)
                        .text_color(c.muted_foreground)
                        .child(detail),
                )
            }))
            .when_some(self.on_toggle.filter(|_| !self.disabled), |d, handler| {
                d.on_click(move |_, window, cx| handler(&!open, window, cx))
            });
        gpui_kit::base::StyledExt::refine_style(row, &self.style)
    }
}
