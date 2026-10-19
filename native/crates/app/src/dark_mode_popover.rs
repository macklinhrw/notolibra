//! The browser toolbar's dark-mode popover: a simple version of Dark
//! Reader's popup in the app's own design language (the Settings dialog's
//! type, spacing and `.settings-toggle`, the theme palette's roles).
//!
//! It holds the site's host and its On/Off switch (with "Dark theme
//! detected" when the page's own dark theme was found), the global switch,
//! Dark/Light, the four filters and Reset. Dark Reader's Site list and More
//! tabs, and its promotional content, are left out. Every change applies to
//! open pages at once (`dark_mode::update`); a filter applies while dragged
//! and saves when it's let go.

use crate::browser_engine::SharedPage;
use crate::dark_mode;
use crate::dark_reader::{Filter, Mode};
use crate::icons;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// The popover's content width.
pub const WIDTH: Pixels = px(288.);

/// The palette roles the popover uses, read as each render starts.
#[derive(Clone, Copy)]
struct Pal {
    text: Hsla,
    muted: Hsla,
    border: Hsla,
    accent: Hsla,
    accent_soft: Hsla,
    accent_ink: Hsla,
    hover: Hsla,
    hover_text: Hsla,
    control_border: Hsla,
}

impl Pal {
    fn new(cx: &App) -> Pal {
        let c = crate::appearance::colors(cx);
        Pal {
            text: c[Var::Text],
            muted: c[Var::Muted],
            border: c[Var::Border],
            accent: c[Var::Accent],
            accent_soft: c[Var::AccentSoft],
            accent_ink: c[Var::AccentInk],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            control_border: c[Var::ControlBorder],
        }
    }
}

/// `.settings-toggle`: 36×21, a 15 px knob that slides 13 px.
fn toggle(id: impl Into<ElementId>, on: bool, enabled: bool, pal: Pal) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .w(px(36.))
        .h(px(21.))
        .p(px(2.))
        .border_1()
        .rounded(px(12.))
        .border_color(if on { pal.accent } else { pal.control_border })
        .bg(if on { pal.accent } else { pal.hover })
        .when(enabled, |toggle| toggle.cursor_pointer())
        .when(!enabled, |toggle| toggle.opacity(0.5))
        .child(div().size(px(15.)).rounded_full().bg(if on { pal.accent_ink } else { pal.text }).when(on, |knob| knob.ml(px(13.))))
}

/// A filter being dragged: which, and its track's bounds.
struct Drag {
    filter: Filter,
    track: Bounds<Pixels>,
}

pub struct DarkModePanel {
    page: SharedPage,
    drag: Option<Drag>,
    /// Each filter's track at the last paint (window coordinates).
    tracks: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    focus: HashMap<usize, FocusHandle>,
}

fn index(filter: Filter) -> usize {
    Filter::ALL.iter().position(|f| *f == filter).unwrap_or(0)
}

/// A filter's value at `x` along a track `width` wide (the thumb stays inside).
fn value_at(x: f32, width: f32, filter: Filter) -> u32 {
    let (min, max, _) = filter.range();
    let thumb = 14.;
    let t = ((x - thumb / 2.) / (width - thumb).max(1.)).clamp(0., 1.);
    (min as f32 + t * (max - min) as f32).round() as u32
}

impl DarkModePanel {
    pub fn new(page: SharedPage) -> Self {
        DarkModePanel { page, drag: None, tracks: Rc::new(RefCell::new(HashMap::new())), focus: HashMap::new() }
    }

    fn drag_to(&mut self, x: Pixels) {
        let Some(drag) = &self.drag else { return };
        let value = value_at(f32::from(x - drag.track.left()), f32::from(drag.track.size.width), drag.filter);
        let filter = drag.filter;
        dark_mode::update(false, |settings| settings.set_filter(filter, value));
    }

    /// The track of `filter` at the last paint, for verification runs.
    pub fn track_for_test(&self, filter: Filter) -> Option<Bounds<Pixels>> {
        self.tracks.borrow().get(&index(filter)).copied()
    }

    fn render_filter(&mut self, filter: Filter, pal: Pal, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let settings = dark_mode::settings();
        let value = settings.filter(filter);
        let (min, max, _) = filter.range();
        let t = (value - min) as f32 / (max - min) as f32;
        let i = index(filter);
        let focus = self.focus.entry(i).or_insert_with(|| cx.focus_handle()).clone();
        let focused = focus.is_focused(window);
        let dragging = self.drag.as_ref().is_some_and(|drag| drag.filter == filter);
        let tracks = self.tracks.clone();
        let entity = cx.entity();
        let track = div()
            .id(SharedString::from(format!("dark-filter-{}", filter.label())))
            .track_focus(&focus)
            .relative()
            .flex_1()
            .h(px(18.))
            .cursor_pointer()
            .child(
                canvas(
                    move |bounds, _, _| {
                        tracks.borrow_mut().insert(i, bounds);
                    },
                    move |bounds, _, window, _| {
                        // While dragged, the pointer is followed anywhere in
                        // the window until the button is up.
                        if dragging {
                            let (moved, released) = (entity.clone(), entity.clone());
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture {
                                    moved.update(cx, |this, cx| {
                                        this.drag_to(event.position.x);
                                        cx.notify();
                                    });
                                }
                            });
                            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture {
                                    released.update(cx, |this, cx| {
                                        if this.drag.take().is_some() {
                                            // Let go: save.
                                            dark_mode::update(true, |_| {});
                                            cx.notify();
                                        }
                                    });
                                }
                            });
                        }
                        let thumb = px(14.);
                        let height = px(6.);
                        let top = bounds.top() + (bounds.size.height - height) / 2.;
                        let line = Bounds::new(point(bounds.left(), top), size(bounds.size.width, height));
                        window.paint_quad(quad(line, height / 2., pal.hover, px(1.), pal.control_border, Default::default()));
                        let x = bounds.left() + thumb / 2. + (bounds.size.width - thumb) * t;
                        let filled = Bounds::new(point(bounds.left(), top), size(x - bounds.left(), height));
                        window.paint_quad(quad(filled, height / 2., pal.accent, px(0.), transparent_black(), Default::default()));
                        let knob = Bounds::new(point(x - thumb / 2., bounds.top() + (bounds.size.height - thumb) / 2.), size(thumb, thumb));
                        window.paint_quad(quad(knob, thumb / 2., pal.accent, px(0.), transparent_black(), Default::default()));
                        if focused {
                            // `:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px }`.
                            let ring = Bounds::new(knob.origin - point(px(4.), px(4.)), knob.size + size(px(8.), px(8.)));
                            window.paint_quad(quad(ring, px(11.), transparent_black(), px(2.), pal.accent, Default::default()));
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let Some(track) = this.tracks.borrow().get(&i).copied() else { return };
                    this.drag = Some(Drag { filter, track });
                    this.drag_to(event.position.x);
                    window.focus(&this.focus[&i], cx);
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |_, event: &KeyDownEvent, _, cx| {
                let delta: i32 = match event.keystroke.key.as_str() {
                    "right" | "up" => 1,
                    "left" | "down" => -1,
                    _ => return,
                };
                cx.stop_propagation();
                dark_mode::update(true, |settings| {
                    let next = (settings.filter(filter) as i32 + delta).max(0) as u32;
                    settings.set_filter(filter, next);
                });
                cx.notify();
            }));
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(28.))
            .child(div().w(px(76.)).flex_none().text_size(px(12.)).text_color(pal.text).child(filter.label()))
            .child(track)
            .child(div().w(px(38.)).flex_none().text_right().text_size(px(12.)).text_color(pal.muted).child(format!("{value}%")))
    }
}

impl Render for DarkModePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        let settings = dark_mode::settings();
        let (url, status) = {
            let state = self.page.lock().unwrap();
            (state.url.clone(), state.dark)
        };
        let host = crate::ad_block::site_of(&url).filter(|_| url.starts_with("http"));
        let own_dark = dark_mode::own_dark_theme(&url, status) && settings.site_choice(&url).is_none();
        let site_on = dark_mode::active(&url, status);
        let detected = settings.enabled && own_dark;
        let note = if !settings.enabled {
            "Dark mode is off for every page."
        } else if detected {
            "Dark theme detected. Switch on to darken it anyway."
        } else if settings.site_choice(&url) == Some(false) {
            "Off for this site."
        } else if host.is_none() {
            "Pages without a site follow the switch below."
        } else {
            "On for this site."
        };
        let section_title = |text: &'static str| div().text_size(px(11.)).line_height(px(16.5)).text_color(pal.muted).child(text);

        // The site and its switch.
        let site_url = url.clone();
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().truncate().text_size(px(14.)).line_height(px(14. * 1.4)).font_weight(FontWeight::MEDIUM).child(host.clone().unwrap_or_else(|| "This page".into())))
                    .child(
                        div()
                            .mt(px(5.))
                            .flex()
                            .items_start()
                            .gap(px(5.))
                            .text_size(px(12.))
                            .line_height(px(12. * 1.6))
                            .text_color(pal.muted)
                            .when(detected, |line| line.child(div().mt(px(2.)).child(icons::icon("sun-moon", icons::NAV, pal.muted))))
                            .child(div().flex_1().min_w_0().child(note)),
                    ),
            )
            .child(
                toggle("dark-site-toggle", site_on, settings.enabled && host.is_some(), pal)
                    .when(settings.enabled && host.is_some(), |toggle| {
                        toggle.on_click(cx.listener(move |this, _, _, cx| {
                            let status = this.page.lock().unwrap().dark;
                            let on = dark_mode::active(&site_url, status);
                            dark_mode::set_site(&site_url, !on, dark_mode::own_dark_theme(&site_url, status));
                            cx.refresh_windows();
                        }))
                    }),
            );

        let global = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(div().text_size(px(13.)).line_height(px(19.5)).child("Dark mode for web pages"))
            .child(toggle("dark-global-toggle", settings.enabled, true, pal).on_click(cx.listener(|_, _, _, cx| {
                dark_mode::update(true, |settings| settings.enabled = !settings.enabled);
                cx.refresh_windows();
            })));

        // Dark | Light, as one segmented control.
        let segment = |mode: Mode, label: &'static str, icon: &'static str, cx: &mut Context<Self>| {
            let current = settings.mode == mode;
            div()
                .id(SharedString::from(format!("dark-mode-{label}")))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .h(px(28.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if current { pal.text } else { pal.muted })
                .when(current, |s| s.bg(pal.accent_soft))
                .when(!current, |s| s.hover(move |s| s.bg(pal.hover).text_color(pal.hover_text)))
                .child(icons::icon(icon, icons::NAV, if current { pal.text } else { pal.muted }))
                .child(label)
                .on_click(cx.listener(move |_, _, _, cx| {
                    dark_mode::update(true, |settings| settings.mode = mode);
                    cx.notify();
                }))
        };
        let modes = div()
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .border_1()
            .border_color(pal.control_border)
            .rounded(px(7.))
            .child(segment(Mode::Dark, "Dark", "moon", cx))
            .child(segment(Mode::Light, "Light", "sun", cx));

        let filters: Vec<AnyElement> = Filter::ALL.into_iter().map(|filter| self.render_filter(filter, pal, window, cx).into_any_element()).collect();

        let reset = div()
            .id("dark-reset")
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(pal.control_border)
            .cursor_pointer()
            .text_size(px(12.))
            .hover(move |style| style.bg(pal.hover).text_color(pal.hover_text))
            .child(icons::icon("rotate-ccw", icons::NAV, pal.muted))
            .child("Reset")
            .on_click(cx.listener(|_, _, _, cx| {
                dark_mode::update(true, |settings| settings.reset_theme());
                cx.notify();
            }));

        div()
            .id("dark-mode-panel")
            .w(WIDTH)
            .flex()
            .flex_col()
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .line_height(px(19.5))
            .text_color(pal.text)
            .child(header)
            .child(div().my(px(12.)).h(px(1.)).bg(pal.border))
            .child(global)
            .child(div().mt(px(14.)).mb(px(6.)).child(section_title("Theme")))
            .child(modes)
            .child(div().mt(px(14.)).mb(px(2.)).child(section_title("Filters")))
            .children(filters)
            .child(
                div()
                    .mt(px(12.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(pal.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(11.)).text_color(pal.muted).child(format!("Dark Reader {}", crate::dark_reader::VERSION)))
                    .child(reset),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::value_at;
    use crate::dark_reader::Filter;

    #[test]
    fn tracks_map_to_filter_values() {
        assert_eq!(value_at(0., 200., Filter::Brightness), 50);
        assert_eq!(value_at(200., 200., Filter::Brightness), 150);
        assert_eq!(value_at(100., 200., Filter::Brightness), 100);
        assert_eq!(value_at(100., 200., Filter::Sepia), 50);
    }
}
