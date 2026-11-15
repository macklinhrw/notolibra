//! A segmented control: one of a few modes, side by side in a sunken track
//! (Read / Write / Source, List / Grid). Radio semantics, with roving
//! focus: Tab stops on the chosen segment, arrow keys move and choose.
//!
//! ```ignore
//! Segmented::new("mode").segment(Segment::new("Read").icon("book-open")).segment("Write").selected(0)
//! ```

use std::rc::Rc;

use gpui_kit::base::Radio as BaseRadio;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::focus;
use crate::components::icon::Icon;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, FONT, Size, radius};

type Handler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

#[derive(Clone, Debug)]
pub struct Segment {
    pub label: Option<SharedString>,
    pub icon: Option<&'static str>,
    /// The accessible name and tooltip of an icon-only segment.
    pub tooltip: Option<SharedString>,
    pub disabled: bool,
}

impl Segment {
    pub fn new(label: impl Into<SharedString>) -> Segment {
        Segment { label: Some(label.into()), icon: None, tooltip: None, disabled: false }
    }

    /// A segment showing only the icon `name`, named by `tooltip`.
    pub fn icon_only(name: &'static str, tooltip: impl Into<SharedString>) -> Segment {
        Segment { label: None, icon: Some(name), tooltip: Some(tooltip.into()), disabled: false }
    }

    pub fn icon(mut self, name: &'static str) -> Segment {
        self.icon = Some(name);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Segment {
        self.disabled = disabled;
        self
    }
}

impl<T: Into<SharedString>> From<T> for Segment {
    fn from(label: T) -> Segment {
        Segment::new(label)
    }
}

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    segments: Vec<Segment>,
    selected: usize,
    size: Size,
    full_width: bool,
    force: Option<(usize, Interaction)>,
    on_change: Option<Handler>,
    style: StyleRefinement,
}

impl Segmented {
    pub fn new(id: impl Into<ElementId>) -> Segmented {
        Segmented {
            id: id.into(),
            segments: Vec::new(),
            selected: 0,
            size: Size::Md,
            full_width: false,
            force: None,
            on_change: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn segment(mut self, segment: impl Into<Segment>) -> Segmented {
        self.segments.push(segment.into());
        self
    }

    pub fn segments<S: Into<Segment>>(mut self, segments: impl IntoIterator<Item = S>) -> Segmented {
        self.segments.extend(segments.into_iter().map(Into::into));
        self
    }

    pub fn selected(mut self, index: usize) -> Segmented {
        self.selected = index;
        self
    }

    /// Segments share the whole width equally.
    pub fn full_width(mut self) -> Segmented {
        self.full_width = true;
        self
    }

    pub fn force_state(mut self, state: Option<(usize, Interaction)>) -> Segmented {
        self.force = state;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Segmented {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for Segmented {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let size = self.size;
        let inner = size.height() - px(4.);
        let count = self.segments.len();
        let thumb = if crate::tint::is_light(&c) { crate::tint::raised(&c) } else { c.foreground.opacity(0.18) };
        let thumb_shadows = vec![Elevation::rim_flush(c.foreground, crate::tint::alpha(&c, 0., 0.06)), Elevation::Sm.shadows()[0].clone()];
        let hover_bg = c.foreground.opacity(0.035);
        let pressed_bg = c.foreground.opacity(0.07);
        let ids: Vec<ElementId> =
            (0..count).map(|i| ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), format!("segment-{i}").into())).collect();
        let handles: Vec<FocusHandle> = ids.iter().map(|id| focus::keyed(id, window, cx)).collect();
        let enabled: Vec<bool> = self.segments.iter().map(|s| !s.disabled).collect();
        let on_change = self.on_change.clone();
        let (keys_handles, keys_enabled) = (handles.clone(), enabled.clone());
        let mut track = gpui_kit::base::RadioGroup::new(self.id.clone())
            .axis(Axis::Horizontal)
            .flex()
            .items_center()
            .flex_none()
            .when(self.full_width, |d| d.w_full())
            .h(size.height())
            .p(px(2.))
            .gap(px(2.))
            .rounded(radius::MD)
            .bg(c.foreground.opacity(crate::tint::alpha(&c, 0.06, 0.06)))
            .font_family(FONT)
            .text_style(size.text())
            .font_weight(crate::tokens::CONTROL_WEIGHT)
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
        for (index, segment) in self.segments.into_iter().enumerate() {
            let checked = index == self.selected;
            let forced = self.force.filter(|(i, _)| *i == index).map(|(_, state)| state);
            let ringed = forced == Some(Interaction::FocusVisible) || focus::visible(&handles[index], window);
            let icon_only = segment.label.is_none();
            let fg = if checked { c.foreground } else { c.muted_foreground };
            // Hover and press move the text half way to the chosen
            // segment's, under a faint wash: a step below the thumb, never
            // level with it (pass-2 judges: hover read as selected).
            let hover_fg = crate::mix(c.muted_foreground, c.foreground, 0.5);
            let group_name: SharedString = format!("ui-segment-{index}").into();
            let handler = self.on_change.clone();
            let tooltip = segment.tooltip.clone();
            let name = segment.label.clone().or(segment.tooltip.clone()).unwrap_or_default();
            let radio = BaseRadio::new(ids[index].clone())
                .group(group_name.clone())
                .checked(checked)
                .disabled(segment.disabled)
                .track_focus(&handles[index])
                .tab_stop(checked)
                .set_position(index + 1, count)
                .accessibility_label(name)
                .flex()
                .items_center()
                .justify_center()
                .gap(size.gap())
                .h(inner)
                .when(icon_only, |d| d.w(inner))
                .when(!icon_only, |d| d.px(size.padding_x()))
                .when(self.full_width, |d| d.flex_1())
                .rounded(radius::inside(radius::MD, px(2.)))
                .text_color(fg)
                .whitespace_nowrap()
                // The chosen segment rises out of the track: a lighter fill
                // (white paper in light themes), a lit rim and a contact
                // shadow; hover is a half step, so it never outranks it.
                .when(checked, |d| d.bg(thumb).shadow(thumb_shadows.clone()))
                .when(!checked && forced == Some(Interaction::Hover), |d| d.text_color(hover_fg).bg(hover_bg))
                .when(!checked && forced == Some(Interaction::Pressed), |d| d.text_color(hover_fg).bg(pressed_bg))
                .when(!checked && !segment.disabled, |d| {
                    d.cursor_pointer().hover(move |s| s.text_color(hover_fg).bg(hover_bg)).active(move |s| s.bg(pressed_bg))
                })
                .when(segment.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
                .when(ringed, |d| d.relative().child(focus::inset_ring(radius::inside(radius::MD, px(2.)), c.ring, c.background)))
                .when_some(segment.icon, |d, icon| {
                    d.child(Icon::new(icon).size(size.icon()).color(fg).group_hover(group_name.clone(), hover_fg))
                })
                .when_some(segment.label, |d, label| d.child(label))
                .when_some(tooltip, |d, tooltip| d.tooltip(crate::components::tooltip::tip(tooltip)))
                .when_some(handler, |d, handler| d.on_change(move |_, _, window, cx| handler(&index, window, cx)));
            track = track.child(radio);
        }
        gpui_kit::base::StyledExt::refine_style(track, &self.style)
    }
}

crate::sizable!(Segmented);
