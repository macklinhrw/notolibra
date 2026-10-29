//! A select: the chosen option in a field-like trigger, and a menu of the
//! options (gpui-component's `PopupMenu`, keyboard navigable, check mark
//! on the chosen one).
//!
//! ```ignore
//! Select::new("theme").options(["Second Brain", "Gruvbox"]).selected(Some(0)).on_change(|i, _, cx| ..)
//! ```

use std::rc::Rc;

use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::button::{Button, Variant};
use crate::state::Interaction;
use crate::tokens::Size;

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
        Select { id: id.into(), options: Vec::new(), selected: None, placeholder: "Choose…".into(), size: Size::Md, disabled: false, invalid: false, force: None, on_change: None, style: StyleRefinement::default() }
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
        let c = *crate::colors(cx);
        let chosen = self.selected.and_then(|i| self.options.get(i).cloned());
        let label_color = if chosen.is_some() { c.foreground } else { c.muted_foreground };
        let label = chosen.unwrap_or(self.placeholder);
        let mut trigger = Button::new(self.id)
            .variant(Variant::Outline)
            .with_size(self.size)
            .disabled(self.disabled)
            .force_state(self.force)
            .trailing_icon("chevron-down")
            .accessibility_label(label.clone())
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().text_left().text_color(label_color).child(label))
            .justify_between()
            .bg(c.background)
            .when(self.invalid, |b| b.border_color(c.danger));
        trigger.style().refine(&self.style);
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
