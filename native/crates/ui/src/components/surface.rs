//! Floating surfaces: popovers, menus' panels, pickers, anchored panels.
//!
//! ```ignore
//! ui::popover_at("menu", point, Panel::popover().w(px(280.)).child(..), |window, cx| close(..))
//! ```

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, FONT, Type, radius};

/// A floating surface at the floating panes' opacity where it floats: on the
/// window's overlay (a popover, a menu, a tooltip), faded as one, without its
/// soft shadow, blurred beneath (gpui-component's `floating`). Inside a pane
/// (a find bar) it stays solid.
pub use gpui_kit::component::floating::floating;

/// A raised panel: the floating fill (`Colors::floating`), an edge, rounded
/// corners and a shadow, at the floating opacity where it floats
/// ([`floating`]). Its content is clipped to its corners (`rounded_clip`), so rows,
/// headers and scrolled lists can run to its edge. It takes presses
/// (`occlude`), so nothing under it reacts.
#[derive(IntoElement)]
pub struct Panel {
    elevation: Elevation,
    radius: Pixels,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Panel {
    /// A popover's or menu's panel: 8 px corners, a medium shadow, 4 px padding.
    pub fn popover() -> Panel {
        Panel { elevation: Elevation::Md, radius: radius::LG, children: Vec::new(), style: StyleRefinement::default() }.p(px(4.))
    }

    /// A larger floating panel (a picker, a palette): 12 px corners, a deep shadow.
    pub fn panel() -> Panel {
        Panel { elevation: Elevation::Lg, radius: radius::XL, children: Vec::new(), style: StyleRefinement::default() }
    }
}

impl Styled for Panel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Panel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// A floating surface as a plain `div`, for chrome that needs its own
/// events or ids (a canvas's tool bar, a style panel): the popover's
/// fill (`Colors::floating`), border, corners and shadow.
///
/// It takes the pointer (`occlude`): clicks, hovers and the scroll wheel
/// over it are its own and never reach what it covers (a list's wheel
/// doesn't also scroll the code under it). Every popover, menu, bar and
/// card drawn over content is built on this or [`Panel`], never on a
/// hand-styled `div` (the design-debt test counts hand-added shadows).
/// Shown through
/// [`popover_at`] it takes the floating opacity; elsewhere on the overlay,
/// wrap it in [`floating`]. It doesn't clip its content: add
/// `.overflow_hidden()` when content reaches its edge (docs/design-system.md,
/// Corners and shadows).
pub fn floating_surface(c: &crate::theme::Colors) -> Div {
    div()
        .occlude()
        .bg(c.floating())
        .border_1()
        .border_color(c.floating_edge())
        .rounded(radius::LG)
        .shadow(lifted(Elevation::Md, c))
        .font_family(FONT)
        .text_style(Type::Body)
        .text_color(c.foreground)
}

impl RenderOnce for Panel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let surface = floating_surface(c)
            .flex()
            .flex_col()
            .rounded_clip(self.radius)
            .shadow(lifted(self.elevation, c))
            .occlude()
            .children(self.children);
        floating(crate::scope::floating_themed(gpui_kit::base::StyledExt::refine_style(surface, &self.style)), self.radius)
    }
}

/// `content` floating at `at` (window coordinates) above everything,
/// kept inside the window, with `on_close` for a press outside it. `key`
/// names the popup for its trigger: a press that closes it is recorded
/// ([`crate::press`]), so the trigger it lands on can leave it closed.
pub fn popover_at(
    key: impl Into<SharedString>,
    at: Point<Pixels>,
    content: impl IntoElement,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    popover_anchored(key, at, Anchor::TopLeft, content, on_close)
}

/// [`popover_at`] with the corner of `content` placed at `at`.
pub fn popover_anchored(
    key: impl Into<SharedString>,
    at: Point<Pixels>,
    anchor: Anchor,
    content: impl IntoElement,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let key: SharedString = key.into();
    use crate::press::PressOutside as _;
    deferred(
        anchored().anchor(anchor).position(at).snap_to_window_with_margin(px(8.)).child(
            div()
                .close_on_press_outside(key, move |_, window, cx| on_close(window, cx))
                .child(floating(crate::scope::floating_themed(content), radius::LG)),
        ),
    )
    .with_priority(2)
}

/// Records an element's window bounds each frame into `cell`, to anchor a
/// popover or a gesture to it: add as a child of the measured element.
pub fn measure(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// A menu-like row inside a [`Panel`]: an optional icon, a label and an
/// optional trailing hint, highlighted under the pointer or when `active`
/// (keyboard selection).
#[derive(IntoElement)]
pub struct MenuRow {
    id: ElementId,
    label: SharedString,
    icon: Option<crate::components::icon::Icon>,
    prefix: Option<AnyElement>,
    detail: Option<SharedString>,
    hint: Option<AnyElement>,
    active: bool,
    checked: bool,
    danger: bool,
    disabled: bool,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    on_press: Option<Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>>,
    matches: Vec<usize>,
    description: Option<SharedString>,
    style: StyleRefinement,
}

impl MenuRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> MenuRow {
        MenuRow {
            id: id.into(),
            label: label.into(),
            icon: None,
            prefix: None,
            detail: None,
            hint: None,
            active: false,
            checked: false,
            danger: false,
            disabled: false,
            on_click: None,
            on_press: None,
            matches: Vec::new(),
            description: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn icon(mut self, name: &str) -> MenuRow {
        self.icon = Some(crate::components::icon::Icon::new(name));
        self
    }

    pub fn leading(mut self, icon: crate::components::icon::Icon) -> MenuRow {
        self.icon = Some(icon);
        self
    }

    /// Any element in place of the icon (a favicon, a swatch).
    pub fn prefix(mut self, element: impl IntoElement) -> MenuRow {
        self.prefix = Some(element.into_any_element());
        self
    }

    /// Muted text after the label, taking the rest of the row (an address,
    /// a path).
    pub fn detail(mut self, detail: impl Into<SharedString>) -> MenuRow {
        self.detail = Some(detail.into());
        self
    }

    /// A shortcut, a count or a description at the row's end.
    pub fn hint(mut self, hint: impl IntoElement) -> MenuRow {
        self.hint = Some(hint.into_any_element());
        self
    }

    /// The keyboard's current row.
    pub fn active(mut self, active: bool) -> MenuRow {
        self.active = active;
        self
    }

    /// A second line under the label: what a command does.
    pub fn description(mut self, description: impl Into<SharedString>) -> MenuRow {
        self.description = Some(description.into());
        self
    }

    /// The label's characters (by index) a search matched, marked in the
    /// accent: a palette's fuzzy matches.
    pub fn matches(mut self, chars: Vec<usize>) -> MenuRow {
        self.matches = chars;
        self
    }

    /// A check mark at the end: the current choice.
    pub fn checked(mut self, checked: bool) -> MenuRow {
        self.checked = checked;
        self
    }

    /// A destructive command, in the danger colour.
    pub fn danger(mut self) -> MenuRow {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> MenuRow {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> MenuRow {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Chooses on mouse down and leaves focus where it is: suggestions
    /// under a text field, which keeps its caret.
    pub fn on_press(mut self, handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> MenuRow {
        self.on_press = Some(Rc::new(handler));
        self
    }
}

impl Styled for MenuRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MenuRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let fg = if self.danger { c.danger } else { c.foreground };
        let icon_color = if self.danger { c.danger } else { c.muted_foreground };
        let group: SharedString = "ui-menu-row".into();
        let tall = self.description.is_some();
        let row = div()
            .id(self.id)
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .when(!tall, |d| d.h(px(28.)))
            .when(tall, |d| d.py(px(6.)))
            .px(px(8.))
            // Concentric inside the popover's 8 px corners and 4 px padding.
            .rounded(radius::inside(radius::LG, px(4.)))
            .text_style(Type::Body)
            .text_color(fg)
            .when(self.active, |d| d.bg(c.floating_selected()).text_color(if self.danger { c.danger } else { c.foreground }))
            // A disabled row fades from the muted colour, a step below a
            // group's heading (`menu_label`), which is muted at full strength.
            .when(self.disabled, |d| d.text_color(c.muted_foreground).opacity(crate::tokens::DISABLED_OPACITY))
            .when(!self.disabled, |d| d.cursor_pointer().hover(move |s| s.bg(c.floating_hover())))
            // Icons and prefixes share one 16 px slot, so every label in a
            // menu starts at the same x whatever the glyph's width.
            .when_some(self.icon, |d, icon| d.child(slot().child(icon.size(crate::IconSize::Sm).color(icon_color))))
            .when_some(self.prefix, |d, prefix| d.child(slot().child(prefix)))
            .child(
                div()
                    .when(self.detail.is_none(), |d| d.flex_1())
                    .flex_shrink_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(marked(self.label, &self.matches, c.accent)))
                    .when_some(self.description, |d, description| {
                        d.child(div().text_style(Type::Caption).text_color(c.muted_foreground).child(description))
                    }),
            )
            .when_some(self.detail, |d, detail| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_style(Type::Small)
                        .text_color(c.muted_foreground)
                        .child(detail),
                )
            })
            .when_some(self.hint, |d, hint| d.child(div().flex_none().text_style(Type::Small).text_color(c.muted_foreground).child(hint)))
            .when(self.checked, |d| d.child(crate::components::icon::Icon::new("check").size(crate::IconSize::Sm).color(c.accent)))
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| {
                d.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when_some(self.on_press.filter(|_| !self.disabled), |d, handler| {
                d.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    handler(event, window, cx)
                })
            });
        gpui_kit::base::StyledExt::refine_style(row, &self.style)
    }
}

/// `label` with the characters at `chars` in `color`, semibold.
fn marked(label: SharedString, chars: &[usize], color: Hsla) -> StyledText {
    let style = HighlightStyle { color: Some(color), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
    let ranges: Vec<(std::ops::Range<usize>, HighlightStyle)> =
        label.char_indices().enumerate().filter(|(n, _)| chars.contains(n)).map(|(_, (i, ch))| (i..i + ch.len_utf8(), style)).collect();
    StyledText::new(label).with_highlights(ranges)
}

/// A rule between groups of rows in a [`Panel`].
pub fn menu_separator(cx: &App) -> Div {
    div().mx(px(8.)).my(px(4.)).h(px(1.)).flex_none().bg(crate::colors(cx).floating_edge())
}

/// A menu row's 16 px leading slot.
fn slot() -> Div {
    div().size(px(16.)).flex_none().flex().items_center().justify_center()
}

/// A floating surface's shadows: `elevation` and a lit top rim.
pub fn lifted(elevation: Elevation, c: &crate::theme::Colors) -> Vec<BoxShadow> {
    let mut shadows = elevation.shadows();
    if !crate::tint::is_light(c) {
        shadows.push(Elevation::rim(c.foreground, 0.06));
    }
    shadows
}

/// How far a group's heading is indented to start at its rows' labels when
/// the rows have icons (8 px padding, the 16 px slot, an 8 px gap):
/// `menu_label(..).pl(MENU_LABEL_INSET)`.
pub const MENU_LABEL_INSET: Pixels = px(32.);

/// A small heading over a group of rows in a [`Panel`].
pub fn menu_label(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .px(px(8.))
        .pt(px(6.))
        .pb(px(2.))
        .text_style(Type::Caption)
        .font_weight(crate::tokens::CONTROL_WEIGHT)
        .text_color(crate::colors(cx).muted_foreground)
        .child(text.into())
}

/// What follows the pointer while something drags: an icon and a label on
/// a popover surface (a file's name, "3 items", a queued message).
pub struct DragGhost {
    icon: SharedString,
    label: SharedString,
}

impl DragGhost {
    pub fn new(icon: impl Into<SharedString>, label: impl Into<SharedString>) -> DragGhost {
        DragGhost { icon: icon.into(), label: label.into() }
    }
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Panel::popover()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .py(px(6.))
            .max_w(px(320.))
            .text_style(crate::tokens::Type::Small)
            .child(crate::components::icon::Icon::new(&self.icon).size(crate::tokens::IconSize::Sm))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(self.label.clone()))
    }
}
