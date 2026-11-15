//! Filter tabs: a row of filters with counts in a sunken track, the chosen
//! one marked by a raised indicator that slides to it (the ⌘K palette's
//! kinds, All 12 · Pages 2 · Blocks 3; a list's scopes). Radio semantics
//! with roving focus, as [`Segmented`](crate::Segmented) has: ← and → move
//! and choose.
//!
//! ```ignore
//! FilterTabs::new("kinds")
//!     .tab(FilterTab::new("All").count("12"))
//!     .tab(FilterTab::new("Pages").count("2"))
//!     .selected(self.kind)
//!     .on_change(cx.listener(|this, index: &usize, _, cx| this.set_kind(*index, cx)))
//! ```
//!
//! [`FilterTabs::fill`] spreads the tabs across the whole width they are
//! given, sharing it equally (a panel's tabs), so the track ends where the
//! panel does rather than leaving a blank stretch after the last tab.
//!
//! The indicator is painted after layout, from the chosen tab's place in the
//! same frame, so it never trails the tabs. It slides ([`SLIDE`], ease-out)
//! only when another tab is chosen; when a tab only changes width (its count
//! changed) it follows at once, mid-slide included. It jumps when the system
//! asks for reduced motion.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Radio as BaseRadio;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::focus;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::{Elevation, FONT, MONO, Type, radius};

type Handler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// How long the indicator takes to reach a newly chosen tab (the ⌘K
/// palette's glide and cross-fade take as long).
pub const SLIDE: Duration = Duration::from_millis(180);

/// One filter: its label and, when known, how many it holds.
#[derive(Clone, Debug)]
pub struct FilterTab {
    pub label: SharedString,
    pub count: Option<SharedString>,
    pub disabled: bool,
}

impl FilterTab {
    pub fn new(label: impl Into<SharedString>) -> FilterTab {
        FilterTab { label: label.into(), count: None, disabled: false }
    }

    /// The count after the label, in a quieter monospaced figure.
    pub fn count(mut self, count: impl Into<SharedString>) -> FilterTab {
        let count = count.into();
        self.count = (!count.is_empty()).then_some(count);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> FilterTab {
        self.disabled = disabled;
        self
    }
}

impl<T: Into<SharedString>> From<T> for FilterTab {
    fn from(label: T) -> FilterTab {
        FilterTab::new(label)
    }
}

#[derive(IntoElement)]
pub struct FilterTabs {
    id: ElementId,
    tabs: Vec<FilterTab>,
    selected: usize,
    force: Option<(usize, Interaction)>,
    on_change: Option<Handler>,
    fill: bool,
    style: StyleRefinement,
}

/// Where the indicator is and is going, kept across frames.
#[derive(Default)]
struct Slide {
    /// Each tab's bounds, as laid out this frame (window space).
    tabs: Vec<Bounds<Pixels>>,
    /// The tab it last went to.
    chosen: Option<usize>,
    /// The track's left edge when last painted (window space).
    track_x: Pixels,
    /// The indicator's left edge and width, relative to the track, as last painted.
    shown: Option<(f32, f32)>,
    /// Where a slide started, and its clock.
    from: (f32, f32),
    started: Option<crate::motion::Clock>,
}

impl Slide {
    /// Where the indicator paints this frame, for tab `chosen` at `target`
    /// (relative to the track), and whether it is still sliding.
    fn step(&mut self, chosen: usize, target: (f32, f32), reduce_motion: bool) -> ((f32, f32), bool) {
        if self.chosen != Some(chosen) {
            // Another tab: slide from where it shows (the first time, appear there).
            self.started = self.shown.filter(|_| !reduce_motion).map(|now| {
                self.from = now;
                crate::motion::Clock::start()
            });
            self.chosen = Some(chosen);
        }
        let (now, moving) = match &self.started {
            Some(clock) => {
                let t = clock.seconds() / SLIDE.as_secs_f32();
                if t >= 1. {
                    self.started = None;
                    (target, false)
                } else {
                    let e = ease_out(t);
                    ((self.from.0 + (target.0 - self.from.0) * e, self.from.1 + (target.1 - self.from.1) * e), true)
                }
            }
            // At rest it follows the tab at once (a count changed its width).
            None => (target, false),
        };
        self.shown = Some(now);
        (now, moving)
    }
}

impl FilterTabs {
    pub fn new(id: impl Into<ElementId>) -> FilterTabs {
        FilterTabs {
            id: id.into(),
            tabs: Vec::new(),
            selected: 0,
            force: None,
            on_change: None,
            fill: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn tab(mut self, tab: impl Into<FilterTab>) -> FilterTabs {
        self.tabs.push(tab.into());
        self
    }

    pub fn tabs<T: Into<FilterTab>>(mut self, tabs: impl IntoIterator<Item = T>) -> FilterTabs {
        self.tabs.extend(tabs.into_iter().map(Into::into));
        self
    }

    pub fn selected(mut self, index: usize) -> FilterTabs {
        self.selected = index;
        self
    }

    /// Shows a tab hovered or focused whatever the pointer does (the gallery).
    pub fn force_state(mut self, state: Option<(usize, Interaction)>) -> FilterTabs {
        self.force = state;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> FilterTabs {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Spreads the tabs across the full width, each an equal share with its
    /// label centred (a panel's tabs), instead of sizing the track to them.
    pub fn fill(mut self) -> FilterTabs {
        self.fill = true;
        self
    }
}

impl Styled for FilterTabs {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// `t` (0 to 1) eased out: fast, then settling (CSS `cubic-bezier(.2,.8,.2,1)`-like).
fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t).powi(3)
}

impl RenderOnce for FilterTabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let count = self.tabs.len();
        let slide =
            window.use_keyed_state(focus::child_id(&self.id, "slide"), cx, |_, _| Rc::new(RefCell::new(Slide::default()))).read(cx).clone();
        // How much of each tab the indicator covered when last painted: a
        // label brightens as the indicator reaches it, rather than at once.
        let covered: Vec<Option<f32>> = {
            let mut s = slide.borrow_mut();
            s.tabs.resize(count, Bounds::default());
            s.tabs
                .iter()
                .map(|tab| {
                    let (x, w) = s.shown?;
                    let left = f32::from(tab.origin.x - s.track_x);
                    let width = f32::from(tab.size.width);
                    (width > 0.).then(|| ((x + w).min(left + width) - x.max(left)).max(0.) / width)
                })
                .collect()
        };
        // The indicator rises out of the track (white paper in light
        // themes); the track is a faint wash of the text colour, so it
        // shows on any surface, the window's colour included (November 4,
        // 2026: a sunken track vanished where panes are the window's
        // colour).
        let light = crate::tint::is_light(&c);
        let raised = if light { crate::tint::raised(&c) } else { crate::mix(c.surface, c.foreground, 0.15) };
        let raised_edge = c.foreground.opacity(if light { 0.08 } else { 0.06 });
        // Dark themes: a shade over whatever is under it, so the well sits
        // below any surface (the window's colour included).
        let track_fill = if light { crate::tint::sunken(&c) } else { gpui_kit::hsla(0., 0., 0., 0.26) };
        let hover_bg = c.foreground.opacity(0.05);
        let ids: Vec<ElementId> =
            (0..count).map(|i| ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), format!("filter-{i}").into())).collect();
        let handles: Vec<FocusHandle> = ids.iter().map(|id| focus::keyed(id, window, cx)).collect();
        let enabled: Vec<bool> = self.tabs.iter().map(|t| !t.disabled).collect();
        let on_change = self.on_change.clone();
        let (keys_handles, keys_enabled) = (handles.clone(), enabled.clone());
        let track_slide = slide.clone();
        let selected = self.selected;
        let mut track = gpui_kit::base::RadioGroup::new(self.id.clone())
            .axis(Axis::Horizontal)
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .when(self.fill, |d| d.w_full())
            .p(px(4.))
            .gap(px(2.))
            .rounded(radius::XL)
            .bg(track_fill)
            .font_family(FONT)
            .text_style(Type::Body)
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
            })
            // The indicator, under the labels: painted once every tab has
            // been laid out this frame (prepaint runs before paint).
            .child(
                canvas(
                    |_, _, _| {},
                    move |track, _, window, cx| {
                        let mut s = track_slide.borrow_mut();
                        s.track_x = track.origin.x;
                        let Some(tab) = s.tabs.get(selected).copied().filter(|b| b.size.width > px(0.)) else { return };
                        let target = (f32::from(tab.origin.x - track.origin.x), f32::from(tab.size.width));
                        let ((x, w), moving) = s.step(selected, target, cx.reduce_motion());
                        if moving {
                            window.request_animation_frame();
                        }
                        let bounds =
                            Bounds::new(point(track.origin.x + px(x), track.origin.y + px(4.)), size(px(w), track.size.height - px(8.)));
                        let corners = Corners::all(radius::LG);
                        window.paint_drop_shadows(bounds, corners, &Elevation::Sm.shadows());
                        window.paint_quad(fill(bounds, raised).corner_radii(corners).border_widths(px(1.)).border_color(raised_edge));
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        for (index, tab) in self.tabs.into_iter().enumerate() {
            let checked = index == self.selected;
            let forced = self.force.filter(|(i, _)| *i == index).map(|(_, state)| state);
            let ringed = forced == Some(Interaction::FocusVisible) || focus::visible(&handles[index], window);
            let fg = match covered.get(index).copied().flatten() {
                Some(cover) => crate::mix(c.muted_foreground, c.foreground, cover.clamp(0., 1.)),
                None if checked => c.foreground,
                None => c.muted_foreground,
            };
            let hover_fg = c.foreground;
            let handler = self.on_change.clone();
            let name: SharedString = match &tab.count {
                Some(n) => format!("{}, {n}", tab.label).into(),
                None => tab.label.clone(),
            };
            let tab_slide = slide.clone();
            let radio = BaseRadio::new(ids[index].clone())
                .group(SharedString::from(format!("ui-filter-{index}")))
                .checked(checked)
                .disabled(tab.disabled)
                .track_focus(&handles[index])
                .tab_stop(checked)
                .set_position(index + 1, count)
                .accessibility_label(name)
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(11.))
                .when(self.fill, |d| d.flex_1().min_w_0().justify_center())
                .rounded(radius::LG)
                .text_color(fg)
                .whitespace_nowrap()
                .when(!checked && forced == Some(Interaction::Hover), |d| d.text_color(hover_fg).bg(hover_bg))
                .when(!checked && !tab.disabled, |d| d.cursor_pointer().hover(move |s| s.text_color(hover_fg).bg(hover_bg)))
                .when(tab.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
                .when(ringed, |d| d.child(focus::inset_ring(radius::LG, c.ring, c.background)))
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Some(b) = tab_slide.borrow_mut().tabs.get_mut(index) {
                                *b = bounds;
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .child(tab.label)
                .when_some(tab.count, |d, n| d.child(div().font_family(MONO).text_size(px(11.)).font_weight(FontWeight::NORMAL).child(n)))
                .when_some(handler, |d, handler| d.on_change(move |_, _, window, cx| handler(&index, window, cx)));
            track = track.child(radio);
        }
        gpui_kit::base::StyledExt::refine_style(track, &self.style)
    }
}

#[cfg(test)]
mod tests {
    use super::{Slide, ease_out};

    #[test]
    fn slides_only_to_another_tab_and_follows_width_changes_at_once() {
        let mut s = Slide::default();
        // First paint: appears at the chosen tab.
        assert_eq!(s.step(0, (4., 40.), false), ((4., 40.), false));
        // Its count grew: same tab, wider, no slide.
        assert_eq!(s.step(0, (4., 52.), false), ((4., 52.), false));
        // Another tab: a slide starts from where it shows.
        let (now, moving) = s.step(2, (120., 60.), false);
        assert!(moving && now.0 < 120.);
        // Reduced motion: no slide.
        let mut r = Slide::default();
        r.step(0, (4., 40.), true);
        assert_eq!(r.step(1, (60., 40.), true), ((60., 40.), false));
    }

    #[test]
    fn easing_runs_from_zero_to_one_front_loaded() {
        assert_eq!(ease_out(0.), 0.);
        assert_eq!(ease_out(1.), 1.);
        assert_eq!(ease_out(2.), 1.);
        assert!(ease_out(0.3) > 0.6, "most of the way early");
    }
}
