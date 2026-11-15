//! A row in a list, tree, menu-like panel or sidebar: an icon, a label, a
//! detail, and trailing content (a count, a shortcut, actions shown on
//! hover).

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size, Type};

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ListItem {
    id: ElementId,
    base: gpui_kit::base::Button,
    label: SharedString,
    icon: Option<Icon>,
    tree: Option<Option<bool>>,
    prefix: Option<AnyElement>,
    detail: Option<SharedString>,
    description: Option<SharedString>,
    trailing: Vec<AnyElement>,
    hover_actions: Vec<AnyElement>,
    size: Size,
    indent: usize,
    selected: bool,
    disabled: bool,
    force: Option<Interaction>,
    on_click: Option<Handler>,
    style: StyleRefinement,
}

impl ListItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> ListItem {
        let id = id.into();
        ListItem {
            base: gpui_kit::base::Button::new(id.clone()),
            id,
            label: label.into(),
            icon: None,
            tree: None,
            prefix: None,
            detail: None,
            description: None,
            trailing: Vec::new(),
            hover_actions: Vec::new(),
            size: Size::Md,
            indent: 0,
            selected: false,
            disabled: false,
            force: None,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn icon(mut self, name: &str) -> ListItem {
        self.icon = Some(Icon::new(name));
        self
    }

    pub fn leading(mut self, icon: Icon) -> ListItem {
        self.icon = Some(icon);
        self
    }

    /// A row in a tree: `Some(open)` draws a branch's chevron, `None` a
    /// leaf's empty space of the same width, so names line up.
    pub fn tree(mut self, open: Option<bool>) -> ListItem {
        self.tree = Some(open);
        self
    }

    /// Any element before the label in place of an icon (an avatar, a
    /// workspace's mark, a colour swatch).
    pub fn prefix(mut self, element: impl IntoElement) -> ListItem {
        self.prefix = Some(element.into_any_element());
        self
    }

    /// Muted text after the label on the same line (a path, a count).
    pub fn detail(mut self, detail: impl Into<SharedString>) -> ListItem {
        self.detail = Some(detail.into());
        self
    }

    /// A second line under the label, ellipsized: list rows are a fixed
    /// height, so a wrapped path or address would run into the next row.
    pub fn description(mut self, description: impl Into<SharedString>) -> ListItem {
        self.description = Some(description.into());
        self
    }

    /// Always shown at the end of the row.
    pub fn trailing(mut self, element: impl IntoElement) -> ListItem {
        self.trailing.push(element.into_any_element());
        self
    }

    /// Shown at the end of the row while it's hovered or selected.
    pub fn hover_action(mut self, element: impl IntoElement) -> ListItem {
        self.hover_actions.push(element.into_any_element());
        self
    }

    /// Tree depth: 16 px per level.
    pub fn indent(mut self, depth: usize) -> ListItem {
        self.indent = depth;
        self
    }

    pub fn selected(mut self, selected: bool) -> ListItem {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> ListItem {
        self.disabled = disabled;
        self
    }

    pub fn force_state(mut self, state: Option<Interaction>) -> ListItem {
        self.force = state;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> ListItem {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for ListItem {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for ListItem {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for ListItem {}

impl RenderOnce for ListItem {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = self.force == Some(Interaction::FocusVisible) || (!self.disabled && crate::components::focus::visible(&focus, window));
        let group: SharedString = "ui-list-item".into();
        let hovered = self.force == Some(Interaction::Hover);
        // Rows show state by fill alone (Macklin: Obsidian-style, no row
        // outlines; docs/product-design.md, File-tree highlighting): hover a
        // neutral wash; selected the theme's current-row tint a step toward
        // the accent, with an accent icon and a medium-weight label; keyboard
        // focus halfway between the two, so it carries the accent's hue
        // (never a stronger hover) without outranking the selection.
        // The theme's current-row colour, unless it barely differs from the
        // surface (Gruvbox's and Solarized's are their neutral "current line",
        // equal or nearly equal to the pane): then the accent mixed in.
        let selected_fill = if crate::tint::contrast(c.accent_soft, c.surface) < 1.15 {
            crate::mix(c.surface, c.accent, 0.15)
        } else {
            crate::mix(c.accent_soft, c.accent, 0.08)
        };
        let mut focus_fill = crate::mix(c.list_hover, selected_fill, 0.5);
        // Never brighter than the selection (Tokyo Night's hover is lighter
        // than its current row).
        while crate::tint::relative_luminance(focus_fill) > crate::tint::relative_luminance(selected_fill) && focus_fill.l > 0.02 {
            focus_fill.l -= 0.005;
        }
        let (bg, fg) = if self.selected {
            (selected_fill, c.foreground)
        } else if ringed {
            (focus_fill, c.foreground)
        } else if hovered {
            (c.list_hover, c.list_hover_foreground)
        } else {
            (gpui_kit::transparent_black(), c.foreground)
        };
        let icon_color = if self.selected {
            c.accent
        } else if hovered || ringed {
            c.foreground.opacity(0.8)
        } else {
            c.muted_foreground.opacity(0.85)
        };
        let two_lines = self.description.is_some();
        let actions_shown = self.selected || hovered;
        let row = self
            .base
            .group(group.clone())
            .disabled(self.disabled)
            .selected(self.selected)
            .tab_stop(false)
            .track_focus(&focus)
            .w_full()
            .justify_start()
            .gap(px(8.))
            .when(!two_lines, |d| d.h(self.size.height()))
            .when(two_lines, |d| d.py(px(6.)).items_start())
            // One inset for every size from Md up, so a two-line row's icon
            // and label sit in the same column as the one-line rows around it.
            .pl(inset(self.size) + px(16. * self.indent as f32))
            .pr(inset(self.size) - px(2.))
            .rounded(self.size.radius())
            .bg(bg)
            .font_family(FONT)
            .text_style(self.size.text())
            .text_color(fg)
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            .when(self.selected, |d| d.font_weight(FontWeight::MEDIUM))
            .when(!self.disabled && !self.selected && !ringed, |d| {
                d.cursor_pointer().hover(move |s| s.bg(c.list_hover).text_color(c.list_hover_foreground))
            })
            .when_some(self.tree, |d, open| {
                d.child(match open {
                    Some(open) => Icon::new(if open { "chevron-down" } else { "chevron-right" })
                        .size(crate::IconSize::Sm)
                        .color(c.muted_foreground)
                        .into_any_element(),
                    None => div().size(crate::IconSize::Sm.px()).flex_none().into_any_element(),
                })
            })
            // In a two-line row the icon centres on the first line.
            .when_some(self.icon, |d, icon| {
                d.child(
                    div().flex_none().flex().items_center().when(two_lines, |d| d.h(self.size.text().line_height())).child(
                        icon.size(self.size.icon())
                            .color(icon_color)
                            .when(!self.selected && !self.disabled, |i| i.group_hover(group.clone(), c.foreground.opacity(0.8))),
                    ),
                )
            })
            .children(self.prefix)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .when(two_lines, |d| d.flex_col())
                    // The detail shares the label's line box, centred, so its
                    // smaller text sits on the label's optical middle.
                    .when(!two_lines, |d| d.items_center().gap(px(6.)))
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(self.label))
                    .when_some(self.detail, |d, detail| {
                        d.child(
                            div()
                                .min_w_0()
                                .flex_shrink_1()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_style(Type::Small)
                                .line_height(self.size.text().line_height())
                                .text_color(c.muted_foreground)
                                .child(detail),
                        )
                    })
                    .when_some(self.description, |d, description| {
                        d.child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_style(Type::Small)
                                .text_color(c.muted_foreground)
                                .child(description),
                        )
                    }),
            )
            .when(!self.hover_actions.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(2.))
                        .when(!actions_shown, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
                        .children(self.hover_actions),
                )
            })
            .when(!self.trailing.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.))
                        .text_style(Type::Small)
                        .text_color(c.muted_foreground)
                        .children(self.trailing),
                )
            })
            .when_some(self.on_click.filter(|_| !self.disabled), |d, handler| {
                d.on_click(move |event, window, cx| handler(event, window, cx))
            });
        gpui_kit::base::StyledExt::refine_style(row, &self.style)
    }
}

/// The row's left inset: the same from `Md` up, so rows of mixed sizes
/// line up.
fn inset(size: Size) -> Pixels {
    match size {
        Size::Xs => px(4.),
        Size::Sm => px(6.),
        Size::Md | Size::Lg | Size::Xl => px(8.),
    }
}

crate::sizable!(ListItem);
