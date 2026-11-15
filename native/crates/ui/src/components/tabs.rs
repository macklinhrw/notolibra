//! Tabs that switch between views of one surface (not the workspace's pane
//! tabs): an underlined row, or pills. gpui-base's `Tab`s (the tab role)
//! with roving focus: Tab stops on the current tab, arrow keys move and
//! choose.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::focus;
use crate::components::icon::Icon;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size, Type, radius};

type Handler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabsVariant {
    /// A row over a rule, the current tab underlined.
    #[default]
    Underline,
    /// Rounded pills, the current one filled.
    Pill,
}

#[derive(Clone, Debug)]
pub struct TabItem {
    pub label: SharedString,
    pub icon: Option<&'static str>,
    pub count: Option<usize>,
    pub disabled: bool,
}

impl TabItem {
    pub fn new(label: impl Into<SharedString>) -> TabItem {
        TabItem { label: label.into(), icon: None, count: None, disabled: false }
    }

    pub fn icon(mut self, name: &'static str) -> TabItem {
        self.icon = Some(name);
        self
    }

    pub fn count(mut self, count: usize) -> TabItem {
        self.count = Some(count);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> TabItem {
        self.disabled = disabled;
        self
    }
}

impl<T: Into<SharedString>> From<T> for TabItem {
    fn from(label: T) -> TabItem {
        TabItem::new(label)
    }
}

#[derive(IntoElement)]
pub struct Tabs {
    id: ElementId,
    items: Vec<TabItem>,
    selected: usize,
    variant: TabsVariant,
    size: Size,
    force: Option<(usize, Interaction)>,
    on_change: Option<Handler>,
    style: StyleRefinement,
}

impl Tabs {
    pub fn new(id: impl Into<ElementId>) -> Tabs {
        Tabs {
            id: id.into(),
            items: Vec::new(),
            selected: 0,
            variant: TabsVariant::Underline,
            size: Size::Md,
            force: None,
            on_change: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn tab(mut self, item: impl Into<TabItem>) -> Tabs {
        self.items.push(item.into());
        self
    }

    pub fn tabs<T: Into<TabItem>>(mut self, items: impl IntoIterator<Item = T>) -> Tabs {
        self.items.extend(items.into_iter().map(Into::into));
        self
    }

    pub fn selected(mut self, index: usize) -> Tabs {
        self.selected = index;
        self
    }

    pub fn variant(mut self, variant: TabsVariant) -> Tabs {
        self.variant = variant;
        self
    }

    pub fn force_state(mut self, state: Option<(usize, Interaction)>) -> Tabs {
        self.force = state;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Tabs {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for Tabs {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Tabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let size = self.size;
        let underline = self.variant == TabsVariant::Underline;
        let count = self.items.len();
        let ids: Vec<ElementId> =
            (0..count).map(|i| ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), format!("tab-{i}").into())).collect();
        let handles: Vec<FocusHandle> = ids.iter().map(|id| focus::keyed(id, window, cx)).collect();
        let enabled: Vec<bool> = self.items.iter().map(|t| !t.disabled).collect();
        let on_change = self.on_change.clone();
        let (keys_handles, keys_enabled) = (handles.clone(), enabled.clone());
        // Pills sit in a track 2 px in, their corners nested in its curve
        // (T3 Code's segmented tab strip). The current pill is a raised
        // neutral step, not a tint, so it reads as "here" in every theme.
        let track_pad = px(2.);
        let pill_radius = crate::tokens::radius::inside(radius::LG, track_pad);
        let rest_fg = c.muted_foreground;
        let hover_fg = crate::mix(c.muted_foreground, c.foreground, 0.6);
        let mut list = div()
            .id(self.id.clone())
            .role(Role::TabList)
            .flex()
            .items_center()
            .font_family(FONT)
            .text_style(size.text())
            .when(underline, |d| d.gap(px(4.)).border_b_1().border_color(c.border))
            .when(!underline, |d| d.flex_none().self_start().gap(px(2.)).p(track_pad).rounded(radius::LG).bg(c.foreground.opacity(0.065)))
            .on_key_down(move |event, window, cx| {
                let Some(current) = keys_handles.iter().position(|h| h.is_focused(window)) else { return };
                if let Some(next) = crate::components::roving::next(current, &keys_enabled, &event.keystroke.key, Axis::Horizontal) {
                    keys_handles[next].focus(window, cx);
                    if let Some(handler) = &on_change {
                        handler(&next, window, cx);
                    }
                    cx.stop_propagation();
                }
            });
        for (index, item) in self.items.into_iter().enumerate() {
            let current = index == self.selected;
            let forced = self.force.filter(|(i, _)| *i == index).map(|(_, state)| state);
            let ringed = forced == Some(Interaction::FocusVisible) || focus::visible(&handles[index], window);
            let hovered = !current && !item.disabled && forced == Some(Interaction::Hover);
            let fg = if current {
                c.foreground
            } else if hovered {
                hover_fg
            } else {
                rest_fg
            };
            let group_name: SharedString = format!("ui-tab-{index}").into();
            let handler = self.on_change.clone();
            let handle = handles[index].clone();
            // Underline tabs: the padded label sits over a 4 px foot that
            // holds the underline, so the focus ring (inside the box, above
            // the foot) never meets the underline.
            let foot = px(4.);
            let pill_height = size.height() - track_pad * 2.;
            let mut tab = div()
                .id(ids[index].clone())
                .group(group_name.clone())
                .role(Role::Tab)
                .aria_selected(current)
                .when(!item.disabled, |d| d.track_focus(&handle.tab_stop(current)))
                .relative()
                .flex()
                .items_center()
                .gap(size.gap())
                .px(if underline { size.padding_x() - px(2.) } else { size.padding_x() })
                .when(underline, |d| d.h(size.height() + foot).pb(foot - px(1.)))
                .when(!underline, |d| d.h(pill_height).rounded(pill_radius))
                .text_color(fg)
                .whitespace_nowrap()
                .when(current, |d| d.font_weight(crate::tokens::CONTROL_WEIGHT))
                .when(current && !underline, |d| {
                    d.bg(crate::mix(c.surface, c.foreground, 0.13)).shadow({
                        let mut s = crate::Elevation::Sm.shadows();
                        s.push(crate::Elevation::rim(c.foreground, 0.14));
                        s
                    })
                })
                .when(!current && !item.disabled, |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.text_color(hover_fg))
                        .when(!underline, |d| d.hover(move |s| s.text_color(hover_fg).bg(c.foreground.opacity(0.045))))
                })
                .when(hovered && !underline, |d| d.bg(c.foreground.opacity(0.045)))
                .when(item.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
                .when(ringed, |d| {
                    d.child(
                        div().absolute().top_0().left_0().right_0().bottom(if underline { foot } else { px(0.) }).child(focus::inset_ring(
                            if underline { radius::SM } else { pill_radius },
                            c.ring,
                            c.background,
                        )),
                    )
                })
                .when_some(item.icon, |d, icon| {
                    d.child(
                        Icon::new(icon)
                            .size(size.icon())
                            .color(fg)
                            .when(!current && !item.disabled, |i| i.group_hover(group_name.clone(), hover_fg)),
                    )
                })
                .child(item.label)
                .when_some(item.count, |d, n| {
                    d.child(
                        div()
                            .px(px(5.))
                            .h(px(16.))
                            .flex()
                            .items_center()
                            .rounded(radius::FULL)
                            .bg(c.foreground.opacity(if current { 0.1 } else { 0.07 }))
                            .text_style(Type::Caption)
                            .text_color(if current { c.foreground } else { c.muted_foreground })
                            .child(n.to_string()),
                    )
                });
            if underline {
                // The current tab's underline; a hovered one previews it faintly.
                let mark = if current {
                    Some(c.accent)
                } else if hovered {
                    Some(c.foreground.opacity(0.2))
                } else {
                    None
                };
                if let Some(mark) = mark {
                    tab = tab.child(div().absolute().left(px(4.)).right(px(4.)).bottom(px(-1.)).h(px(2.)).rounded_full().bg(mark));
                } else if !item.disabled {
                    tab = tab.child(
                        div()
                            .absolute()
                            .left(px(4.))
                            .right(px(4.))
                            .bottom(px(-1.))
                            .h(px(2.))
                            .rounded_full()
                            .invisible()
                            .group_hover(group_name.clone(), |s| s.visible().bg(c.foreground.opacity(0.2))),
                    );
                }
            }
            if !item.disabled && !current {
                if let Some(handler) = handler {
                    tab = tab.on_click(move |_, window, cx| handler(&index, window, cx));
                }
            }
            list = list.child(tab);
        }
        gpui_kit::base::StyledExt::refine_style(list, &self.style)
    }
}

crate::sizable!(Tabs);
