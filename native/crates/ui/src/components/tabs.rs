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
use crate::tokens::{FONT, IconSize, Size, Type, radius};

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
        Tabs { id: id.into(), items: Vec::new(), selected: 0, variant: TabsVariant::Underline, size: Size::Md, force: None, on_change: None, style: StyleRefinement::default() }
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
        let ids: Vec<ElementId> = (0..count).map(|i| ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), format!("tab-{i}").into())).collect();
        let handles: Vec<FocusHandle> = ids.iter().map(|id| focus::keyed(id, window, cx)).collect();
        let enabled: Vec<bool> = self.items.iter().map(|t| !t.disabled).collect();
        let on_change = self.on_change.clone();
        let (keys_handles, keys_enabled) = (handles.clone(), enabled.clone());
        let mut list = div()
            .id(self.id.clone())
            .role(Role::TabList)
            .flex()
            .items_center()
            .gap(px(if underline { 16. } else { 4. }))
            .font_family(FONT)
            .text_style(size.text())
            .when(underline, |d| d.border_b_1().border_color(c.border))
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
            let fg = if current { c.foreground } else { c.muted_foreground };
            let group_name: SharedString = format!("ui-tab-{index}").into();
            let handler = self.on_change.clone();
            let handle = handles[index].clone();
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
                .h(size.height() + if underline { px(4.) } else { px(0.) })
                .when(!underline, |d| d.px(size.padding_x()).rounded(radius::MD))
                .text_color(fg)
                .whitespace_nowrap()
                .when(current && !underline, |d| d.bg(c.selected).text_color(c.selected_foreground))
                .when(current, |d| d.font_weight(FontWeight::MEDIUM))
                .when(!current && !item.disabled, |d| d.cursor_pointer().hover(move |s| s.text_color(c.foreground)).when(!underline, |d| d.hover(move |s| s.text_color(c.foreground).bg(c.hover))))
                .when(!current && forced == Some(Interaction::Hover), |d| d.text_color(c.foreground).when(!underline, |d| d.bg(c.hover)))
                .when(item.disabled, |d| d.opacity(0.5))
                .when(ringed, |d| d.child(focus::ring(if underline { radius::SM } else { radius::MD }, c.ring)))
                .when_some(item.icon, |d, icon| d.child(Icon::new(icon).size(size.icon()).color(fg).group_hover(group_name.clone(), c.foreground)))
                .child(item.label)
                .when_some(item.count, |d, n| d.child(div().px(px(5.)).rounded(radius::FULL).bg(c.foreground.opacity(0.08)).text_style(Type::Caption).text_color(c.muted_foreground).child(n.to_string())));
            if underline && current {
                tab = tab.child(div().absolute().left_0().right_0().bottom(px(-1.)).h(px(2.)).rounded_full().bg(c.accent));
            }
            if !item.disabled && !current {
                if let Some(handler) = handler {
                    tab = tab.on_click(move |_, window, cx| handler(&index, window, cx));
                }
            }
            let _ = IconSize::Md;
            list = list.child(tab);
        }
        gpui_kit::base::StyledExt::refine_style(list, &self.style)
    }
}

crate::sizable!(Tabs);
