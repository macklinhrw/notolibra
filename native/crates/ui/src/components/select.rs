//! A select: the chosen option in the input shell (text fields' frame),
//! and a menu of the
//! options (gpui-component's `PopupMenu`, keyboard navigable, check mark
//! on the chosen one).
//!
//! ```ignore
//! Select::new("theme").options(["Notolibra", "Gruvbox"]).selected(Some(0)).on_change(|i, _, cx| ..)
//! ```

use std::rc::Rc;

use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::components::text_field::{Shell, ShellLook, shell};
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, IconSize, Size};

type Handler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    options: Vec<SharedString>,
    selected: Option<usize>,
    placeholder: SharedString,
    size: Size,
    disabled: bool,
    invalid: bool,
    force: Option<Interaction>,
    on_change: Option<Handler>,
    style: StyleRefinement,
}

impl Select {
    pub fn new(id: impl Into<ElementId>) -> Select {
        Select {
            id: id.into(),
            options: Vec::new(),
            selected: None,
            placeholder: "Choose…".into(),
            size: Size::Md,
            disabled: false,
            invalid: false,
            force: None,
            on_change: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn options<S: Into<SharedString>>(mut self, options: impl IntoIterator<Item = S>) -> Select {
        self.options = options.into_iter().map(Into::into).collect();
        self
    }

    pub fn selected(mut self, index: Option<usize>) -> Select {
        self.selected = index;
        self
    }

    /// Shown while nothing is chosen.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Select {
        self.placeholder = text.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Select {
        self.disabled = disabled;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Select {
        self.invalid = invalid;
        self
    }

    pub fn force_state(mut self, state: Option<Interaction>) -> Select {
        self.force = state;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Select {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for Select {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Select {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let chosen = self.selected.and_then(|i| self.options.get(i).cloned());
        let placeholder = chosen.is_none();
        let label = chosen.unwrap_or(self.placeholder);
        let mut trigger = Trigger {
            base: gpui_kit::base::Button::new(self.id.clone()),
            id: self.id,
            label,
            placeholder,
            size: self.size,
            disabled: self.disabled,
            invalid: self.invalid,
            open: false,
            force: self.force,
            style: StyleRefinement::default(),
        };
        trigger.style.refine(&self.style);
        let _ = cx;
        let options = self.options;
        let selected = self.selected;
        let on_change = self.on_change;
        trigger
            .dropdown_menu(move |mut menu, _, _| {
                for (index, option) in options.iter().enumerate() {
                    let on_change = on_change.clone();
                    menu = menu.item(PopupMenuItem::new(option.clone()).checked(selected == Some(index)).on_click(move |_, window, cx| {
                        if let Some(handler) = &on_change {
                            handler(&index, window, cx);
                        }
                    }));
                }
                menu
            })
            .into_any_element()
    }
}

crate::sizable!(Select);

/// The select's closed face: the input shell (text fields' edge, fill and
/// focus wash) with the choice, or the placeholder in the muted colour, and
/// a quiet chevron at the end. The dropdown opens and closes it.
#[derive(IntoElement)]
struct Trigger {
    base: gpui_kit::base::Button,
    id: ElementId,
    label: SharedString,
    placeholder: bool,
    size: Size,
    disabled: bool,
    invalid: bool,
    open: bool,
    force: Option<Interaction>,
    style: StyleRefinement,
}

impl Styled for Trigger {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for Trigger {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Trigger {}

impl gpui_kit::base::Selectable for Trigger {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }

    fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl gpui_kit::component::menu::DropdownMenu for Trigger {}

impl RenderOnce for Trigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let size = self.size;
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let focused =
            !self.disabled && (self.force == Some(Interaction::FocusVisible) || crate::components::focus::visible(&focus, window));
        let hovered = !self.disabled && (self.open || matches!(self.force, Some(Interaction::Hover | Interaction::Pressed)));
        let shell = |hovered| shell(&c, Shell { focused, invalid: self.invalid, hovered, filled: false });
        let look = shell(hovered);
        // Hover is the shell's (an edge sized by contrast and a lifted fill);
        // pressing sinks: no lift, a dark top line.
        let lifted = shell(true);
        let (hover_border, hover_fill) = (lifted.border, c.foreground.opacity(0.11));
        let pressed_fill = crate::theme::mix(c.surface, gpui_kit::black(), 0.24);
        let look = ShellLook {
            fill: if hovered && !focused { hover_fill } else { look.fill },
            border: if hovered && !focused && !self.invalid { hover_border } else { look.border },
            ..look
        };
        let trigger = self
            .base
            .track_focus(&focus)
            .disabled(self.disabled)
            .selected(self.open)
            .accessibility_label(self.label.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(size.gap())
            .h(size.height())
            .px(if size == Size::Xs { px(5.) } else { size.padding_x() - px(2.) })
            .rounded(size.radius())
            .border_1()
            .border_color(look.border)
            .bg(if self.force == Some(Interaction::Pressed) && !self.disabled { pressed_fill } else { look.fill })
            .shadow(if self.force == Some(Interaction::Pressed) && !self.disabled {
                vec![BoxShadow {
                    color: gpui_kit::black().opacity(0.42),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(1.),
                    spread_radius: px(0.),
                    inset: true,
                }]
            } else {
                look.shadow
            })
            .font_family(FONT)
            .text_style(size.text())
            .text_color(if self.placeholder { c.muted_foreground } else { c.foreground })
            .whitespace_nowrap()
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .when(!focused, |d| d.hover(move |s| s.border_color(hover_border).bg(hover_fill)))
                    .active(move |s| s.bg(pressed_fill))
            })
            .child(div().flex_1().min_w_0().truncate().text_left().child(self.label))
            .child(
                Icon::new("chevron-down")
                    .size(match size {
                        Size::Xs => IconSize::Xs,
                        _ => IconSize::Sm,
                    })
                    .color(c.muted_foreground),
            );
        gpui_kit::base::StyledExt::refine_style(trigger, &self.style)
    }
}
