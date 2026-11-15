//! Buttons: gpui-base's `Button` (focus, Enter and Space, the button role,
//! disabled handling) styled by variant and size.
//!
//! ```ignore
//! Button::new("save").label("Save").variant(Variant::Primary).on_click(|_, _, _| ..)
//! Button::new("more").icon("ellipsis").tooltip("More")      // a square icon button
//! Button::new("open").label("Open").trailing_icon("chevron-down").size(Size::Sm)
//! ```
//!
//! A caller's `Styled` calls apply after the button's own styles, so
//! `.w_full()` or `.rounded_full()` override them; hover, pressed and focus
//! styles still apply on top.

use std::rc::Rc;

use gpui_kit::base::Button as BaseButton;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::components::spinner::Spinner;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::theme::{Colors, mix};
use crate::tokens::{FONT, Size};

/// The gpui group every button is, so its icons take its hover colour.
pub const GROUP: &str = "ui-button";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Variant {
    /// The one main action of a surface.
    Primary,
    /// A filled, quiet action beside a primary one.
    Secondary,
    /// A bordered action, for rows of actions and settings.
    Outline,
    /// No fill until hovered: toolbars, headers, icon buttons.
    #[default]
    Ghost,
    /// Ghost, in the muted colour at rest: icon buttons in pane chrome.
    Quiet,
    /// A destructive action.
    Danger,
    /// A destructive action that isn't the default: red text in a
    /// border, beside a filled Cancel (as macOS alerts do).
    DangerOutline,
    /// Text that acts as a link.
    Link,
}

impl Variant {
    pub const ALL: [Variant; 8] = [
        Variant::Primary,
        Variant::Secondary,
        Variant::Outline,
        Variant::Ghost,
        Variant::Quiet,
        Variant::Danger,
        Variant::DangerOutline,
        Variant::Link,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Primary => "Primary",
            Variant::Secondary => "Secondary",
            Variant::Outline => "Outline",
            Variant::Ghost => "Ghost",
            Variant::Quiet => "Quiet",
            Variant::Danger => "Danger",
            Variant::DangerOutline => "Danger outline",
            Variant::Link => "Link",
        }
    }
}

/// A variant's colours in each state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub bg: Hsla,
    pub fg: Hsla,
    pub border: Hsla,
    pub hover_bg: Hsla,
    pub hover_fg: Hsla,
    pub pressed_bg: Hsla,
    pub depth: Depth,
}

/// How a variant sits on its surface (T3 Code's button layers, in dark
/// shadows only; November 4, 2026).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Depth {
    /// Transparent until hovered: no rim, no shadow.
    Flat,
    /// A faint fill or edge: a lit top rim; pressed, a dark inner top line.
    Soft,
    /// A solid fill: the lit rim and a contact shadow below; pressed drops
    /// the shadow for a dark inner top line, so it reads pushed in.
    Filled,
}

impl Depth {
    pub(crate) fn rest(self, c: &Colors) -> Vec<BoxShadow> {
        use crate::tokens::Elevation;
        match self {
            Depth::Flat => Vec::new(),
            Depth::Soft => vec![Elevation::rim(c.foreground, crate::tint::alpha(c, 0.5, 0.05))],
            Depth::Filled => vec![
                Elevation::rim(gpui_kit::white(), 0.16),
                BoxShadow {
                    color: hsla(0., 0., 0., 0.24),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(1.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ],
        }
    }

    pub(crate) fn pressed(self) -> Vec<BoxShadow> {
        match self {
            Depth::Flat => Vec::new(),
            Depth::Soft | Depth::Filled => vec![BoxShadow {
                color: hsla(0., 0., 0., 0.14),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            }],
        }
    }
}

pub(crate) fn look(variant: Variant, selected: bool, c: &Colors) -> Look {
    let look = base_look(variant, selected, c);
    // A filled button shown on (an open menu's primary trigger) stays
    // pushed in: its pressed fill, no lift.
    if selected && matches!(variant, Variant::Primary | Variant::Danger) {
        return Look { bg: look.pressed_bg, hover_bg: look.pressed_bg, depth: Depth::Soft, ..look };
    }
    look
}

fn base_look(variant: Variant, selected: bool, c: &Colors) -> Look {
    let clear = gpui_kit::transparent_black();
    if selected && variant == Variant::DangerOutline {
        // Selected keeps the danger hue: a danger tint, not the accent's.
        return Look {
            bg: c.danger_soft(),
            fg: c.danger,
            border: c.danger.opacity(0.4),
            hover_bg: c.danger.opacity(0.2),
            hover_fg: c.danger,
            pressed_bg: c.danger.opacity(0.24),
            depth: Depth::Flat,
        };
    }
    if selected && variant != Variant::Primary && variant != Variant::Danger {
        return Look {
            bg: c.selected,
            fg: c.selected_foreground,
            border: clear,
            hover_bg: c.selected,
            hover_fg: c.selected_foreground,
            pressed_bg: mix(c.selected, c.foreground, 0.06),
            depth: Depth::Flat,
        };
    }
    // A faint fill under outlined buttons, as T3 Code's outline (white 3.5%
    // in dark themes), so the edge frames a surface rather than air.
    let veil = c.foreground.opacity(crate::tint::alpha(c, 0.02, 0.035));
    match variant {
        Variant::Primary => Look {
            bg: c.primary,
            fg: c.primary_foreground,
            border: clear,
            hover_bg: c.primary_hover,
            hover_fg: c.primary_foreground,
            pressed_bg: mix(c.primary, c.background, 0.15),
            depth: Depth::Filled,
        },
        Variant::Secondary => {
            let bg = c.foreground.opacity(0.08);
            Look {
                bg,
                fg: c.foreground,
                border: clear,
                hover_bg: c.foreground.opacity(0.12),
                hover_fg: c.foreground,
                pressed_bg: c.foreground.opacity(0.16),
                depth: Depth::Soft,
            }
        }
        Variant::Outline => Look {
            bg: veil,
            fg: c.foreground,
            border: c.input,
            hover_bg: c.hover,
            hover_fg: c.hover_foreground,
            pressed_bg: c.pressed(),
            depth: Depth::Soft,
        },
        Variant::Ghost => Look {
            bg: clear,
            fg: c.foreground,
            border: clear,
            hover_bg: c.hover,
            hover_fg: c.hover_foreground,
            pressed_bg: c.pressed(),
            depth: Depth::Flat,
        },
        Variant::Quiet => Look {
            bg: clear,
            fg: c.muted_foreground,
            border: clear,
            hover_bg: c.hover,
            hover_fg: c.hover_foreground,
            pressed_bg: c.pressed(),
            depth: Depth::Flat,
        },
        Variant::Danger => {
            let ink = crate::tint::best_ink(c.danger, &[c.background, gpui_kit::white()]);
            Look {
                bg: c.danger,
                fg: ink,
                border: clear,
                hover_bg: mix(c.danger, c.foreground, 0.15),
                hover_fg: ink,
                pressed_bg: mix(c.danger, c.background, 0.15),
                depth: Depth::Filled,
            }
        }
        Variant::DangerOutline => Look {
            bg: veil,
            fg: c.danger,
            border: c.input,
            hover_bg: c.danger.opacity(0.12),
            hover_fg: c.danger,
            pressed_bg: c.danger.opacity(0.18),
            depth: Depth::Soft,
        },
        Variant::Link => {
            Look { bg: clear, fg: c.link, border: clear, hover_bg: clear, hover_fg: c.accent_hover, pressed_bg: clear, depth: Depth::Flat }
        }
    }
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    base: BaseButton,
    variant: Variant,
    size: Size,
    label: Option<SharedString>,
    icon: Option<Icon>,
    trailing_icon: Option<Icon>,
    shortcut: Option<SharedString>,
    loading: bool,
    busy: bool,
    disabled: bool,
    selected: bool,
    /// Its menu or popover is open: drawn as selected, and no tooltip.
    open: bool,
    force: Option<Interaction>,
    tooltip: Option<crate::components::tooltip::Tip>,
    on_click: Option<ClickHandler>,
    focus_handle: Option<FocusHandle>,
    tab_stop: bool,
    accessibility_label: Option<SharedString>,
    children: Vec<AnyElement>,
    colors: Option<(Hsla, Hsla)>,
    style: StyleRefinement,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Button {
        let id = id.into();
        Button {
            base: BaseButton::new(id.clone()),
            id,
            variant: Variant::default(),
            size: Size::default(),
            label: None,
            icon: None,
            trailing_icon: None,
            shortcut: None,
            loading: false,
            busy: false,
            disabled: false,
            selected: false,
            open: false,
            force: None,
            tooltip: None,
            on_click: None,
            focus_handle: None,
            tab_stop: true,
            accessibility_label: None,
            children: Vec::new(),
            colors: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Button {
        self.label = Some(label.into());
        self
    }

    pub fn variant(mut self, variant: Variant) -> Button {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Button {
        self.variant(Variant::Primary)
    }

    pub fn secondary(self) -> Button {
        self.variant(Variant::Secondary)
    }

    pub fn outline(self) -> Button {
        self.variant(Variant::Outline)
    }

    pub fn ghost(self) -> Button {
        self.variant(Variant::Ghost)
    }

    pub fn quiet(self) -> Button {
        self.variant(Variant::Quiet)
    }

    pub fn danger(self) -> Button {
        self.variant(Variant::Danger)
    }

    pub fn danger_outline(self) -> Button {
        self.variant(Variant::DangerOutline)
    }

    /// A filled button in a feature's own colour (a timer's phase): `fill`
    /// behind `ink`, lighter under the pointer.
    pub fn colors(mut self, fill: Hsla, ink: Hsla) -> Button {
        self.colors = Some((fill, ink));
        self
    }

    pub fn link(self) -> Button {
        self.variant(Variant::Link)
    }

    /// The Lucide icon `name` before the label (alone, the button is square).
    pub fn icon(mut self, name: &str) -> Button {
        self.icon = Some(Icon::new(name));
        self
    }

    /// Any icon before the label.
    pub fn leading(mut self, icon: Icon) -> Button {
        self.icon = Some(icon);
        self
    }

    /// The Lucide icon `name` after the label (a menu's chevron).
    pub fn trailing_icon(mut self, name: &str) -> Button {
        self.trailing_icon = Some(Icon::new(name));
        self
    }

    /// A keyboard shortcut shown after the label, in the muted colour.
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Button {
        self.shortcut = Some(keys.into());
        self
    }

    /// A spinner in place of the leading icon; clicks are ignored meanwhile.
    pub fn loading(mut self, loading: bool) -> Button {
        self.loading = loading;
        self
    }

    /// A spinner in place of the icon while work runs, and the button stays
    /// clickable (a browser's reload button stops the load).
    pub fn busy(mut self, busy: bool) -> Button {
        self.busy = busy;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Button {
        self.disabled = disabled;
        self
    }

    /// Shown as on: a pressed toggle, the open menu's trigger, the current
    /// segment.
    pub fn selected(mut self, selected: bool) -> Button {
        self.selected = selected;
        self
    }

    /// The menu, dropdown or popover this button opens is open. It shows as
    /// selected and hides its tooltip, which would cover the menu (Macklin,
    /// October 28, 2026). gpui-base's popover sets it on its trigger; owners
    /// that open their own popup set it themselves.
    pub fn open(mut self, open: bool) -> Button {
        self.open = open;
        self
    }

    /// Shows `state` whatever the pointer and focus do (the gallery, checks).
    pub fn force_state(mut self, state: Option<Interaction>) -> Button {
        self.force = state;
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Button {
        self.tooltip = Some(crate::components::tooltip::Tip::new(text));
        self
    }

    /// A tooltip with its shortcut.
    pub fn tooltip_with(mut self, tip: crate::components::tooltip::Tip) -> Button {
        self.tooltip = Some(tip);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Button {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Focus through the caller's handle (to focus the button from code).
    pub fn track_focus(mut self, handle: &FocusHandle) -> Button {
        self.focus_handle = Some(handle.clone());
        self
    }

    /// Whether Tab stops on the button (default true).
    pub fn tab_stop(mut self, tab_stop: bool) -> Button {
        self.tab_stop = tab_stop;
        self
    }

    /// The accessible name, for icon-only buttons without a tooltip.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Button {
        self.accessibility_label = Some(label.into());
        self
    }

    fn icon_only(&self) -> bool {
        self.label.is_none() && self.children.is_empty() && self.shortcut.is_none() && (self.icon.is_some() || self.loading || self.busy)
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// The base button's interactivity, so callers can add any handler
/// (`on_mouse_down`, `on_hover`, drag) and menus can attach to the button.
/// Its hover, pressed and focus styles are the component's own.
impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Button {}

impl gpui_kit::component::menu::DropdownMenu for Button {}

impl gpui_kit::base::Selectable for Button {
    fn selected(self, selected: bool) -> Self {
        Button::selected(self, selected)
    }

    fn is_selected(&self) -> bool {
        self.selected
    }

    fn open(self, open: bool) -> Self {
        Button::open(self, open)
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl gpui_kit::base::Disableable for Button {
    fn disabled(self, disabled: bool) -> Self {
        Button::disabled(self, disabled)
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = *crate::colors(cx);
        let focus = self.focus_handle.clone().unwrap_or_else(|| crate::components::focus::keyed(&self.id, window, cx));
        let look = match self.colors {
            Some((fill, ink)) => Look {
                bg: fill,
                fg: ink,
                border: gpui_kit::transparent_black(),
                hover_bg: mix(fill, colors.foreground, 0.12),
                hover_fg: ink,
                pressed_bg: mix(fill, colors.background, 0.15),
                depth: Depth::Filled,
            },
            None => look(self.variant, self.selected || self.open, &colors),
        };
        let size = self.size;
        let icon_only = self.icon_only();
        let link = self.variant == Variant::Link;
        let inert = self.disabled || self.loading;
        let icon_size = size.icon();
        let accessible =
            self.accessibility_label.clone().or_else(|| self.tooltip.as_ref().map(|tip| tip.text.clone())).or_else(|| self.label.clone());

        let (bg, fg) = match self.force {
            Some(Interaction::Hover) if !inert => (look.hover_bg, look.hover_fg),
            Some(Interaction::Pressed) if !inert => (look.pressed_bg, look.hover_fg),
            _ => (look.bg, look.fg),
        };
        // Disabled buttons lose their depth; links and ghosts have none.
        let depth = if self.disabled || link { Depth::Flat } else { look.depth };
        let shadows = if self.force == Some(Interaction::Pressed) && !inert { depth.pressed() } else { depth.rest(&colors) };
        let pressed_shadows = depth.pressed();
        let paint_icon = |icon: Icon| {
            if inert { icon.size(icon_size).color(fg) } else { icon.size(icon_size).color(fg).group_hover(GROUP, look.hover_fg) }
        };

        let mut button = self
            .base
            .group(GROUP)
            .disabled(self.disabled)
            .selected(self.selected || self.open)
            .tab_stop(self.tab_stop)
            .track_focus(&focus)
            .when_some(accessible, |b, label| b.accessibility_label(label))
            .flex_none()
            .h(size.height())
            .when(icon_only, |b| b.w(size.height()))
            .when(!icon_only && !link, |b| b.px(size.padding_x()))
            .gap(size.gap())
            .rounded(size.radius())
            .border_1()
            .border_color(look.border)
            .bg(bg)
            .text_color(fg)
            .font_family(FONT)
            .text_style(size.text())
            .font_weight(crate::tokens::CONTROL_WEIGHT)
            .whitespace_nowrap()
            .when(!shadows.is_empty(), |b| b.shadow(shadows))
            .when(self.disabled, |b| b.opacity(crate::tokens::DISABLED_OPACITY))
            .when(!inert, |b| {
                b.cursor_pointer()
                    .hover(move |s| s.bg(look.hover_bg).text_color(look.hover_fg))
                    .active(move |s| s.bg(look.pressed_bg).shadow(pressed_shadows))
                    .when(link, |b| b.hover(move |s| s.text_color(look.hover_fg).underline()))
            })
            .when(
                !link && (self.force == Some(Interaction::FocusVisible) || (!inert && crate::components::focus::visible(&focus, window))),
                |b| b.border_color(colors.ring),
            )
            .when(self.force == Some(Interaction::FocusVisible) || (!inert && crate::components::focus::visible(&focus, window)), |b| {
                // Links have no box to hold an inner ring: theirs sits outside.
                let ring = if link {
                    // A little room each side so the ring clears the glyphs.
                    crate::components::focus::ring(size.radius(), colors.ring).left(px(-6.)).right(px(-6.))
                } else {
                    let ring = crate::components::focus::ring_within_border(size.radius(), colors.ring, colors.background);
                    // At 20 px the second pixel of ring crowds the label: the
                    // border alone is the ring (group C).
                    if size == Size::Xs { ring.border_color(colors.background) } else { ring }
                };
                b.relative().child(ring)
            })
            .when(link && self.force == Some(Interaction::Hover), |b| b.underline());

        if self.loading || self.busy {
            button = button.child(Spinner::new(crate::components::focus::child_id(&self.id, "spinner")).size(icon_size).color(fg));
        } else if let Some(icon) = self.icon {
            button = button.child(paint_icon(icon));
        }
        // A button held narrower than its label (`max_w`) ends the label
        // with an ellipsis instead of letting it run past its edge.
        if let Some(label) = self.label {
            button = button.child(div().min_w_0().truncate().child(label));
        }
        button = button.children(self.children);
        if let Some(keys) = self.shortcut {
            let muted = if self.variant == Variant::Primary { look.fg.opacity(0.7) } else { colors.muted_foreground };
            button = button.child(div().ml(px(2.)).text_color(muted).child(keys));
        }
        if let Some(icon) = self.trailing_icon {
            button = button.child(paint_icon(icon));
        }
        if let (Some(tip), false) = (self.tooltip, self.open) {
            button = button.tooltip(move |window, cx| tip.build(window, cx));
        }
        if let (Some(handler), false) = (self.on_click, inert) {
            let press_focus = focus.clone();
            let takes_focus = self.tab_stop;
            button = button
                // A press is the button's: it doesn't reach a parent that
                // drags, selects or moves the window. Stopping it also stops
                // gpui's focus-on-press, so the button takes focus itself.
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if takes_focus {
                        press_focus.focus(window, cx);
                    }
                    cx.stop_propagation();
                })
                // Right-clicks are for context menus.
                .on_click(move |event, window, cx| {
                    if event.standard_click() {
                        handler(event, window, cx)
                    }
                });
        }
        gpui_kit::base::StyledExt::refine_style(button, &self.style)
    }
}

crate::sizable!(Button);
