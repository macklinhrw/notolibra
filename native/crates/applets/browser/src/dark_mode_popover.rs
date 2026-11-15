//! The browser toolbar's dark-mode popover: a simple version of Dark
//! Reader's popup built from the `ui` controls (switches, a segmented
//! control, sliders).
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
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{cell::Cell, collections::HashMap, rc::Rc};
use ui::StyledExt as _;

/// The popover's content width.
pub const WIDTH: Pixels = px(288.);

pub struct DarkModePanel {
    page: SharedPage,
    /// Each filter's slider at the last paint (window coordinates).
    tracks: HashMap<usize, Rc<Cell<Bounds<Pixels>>>>,
}

fn index(filter: Filter) -> usize {
    Filter::ALL.iter().position(|f| *f == filter).unwrap_or(0)
}

impl DarkModePanel {
    pub fn new(page: SharedPage) -> Self {
        DarkModePanel { page, tracks: HashMap::new() }
    }

    /// The slider of `filter` at the last paint, for verification runs.
    pub fn track_for_test(&self, filter: Filter) -> Option<Bounds<Pixels>> {
        self.tracks.get(&index(filter)).map(|cell| cell.get()).filter(|b| !b.size.width.is_zero())
    }

    /// A filter's slider: the page follows while it's dragged, and the
    /// value saves when it's let go.
    fn render_filter(&mut self, filter: Filter, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let c = ::ui::colors(cx);
        let value = dark_mode::settings().filter(filter);
        let (min, max, _) = filter.range();
        let cell = self.tracks.entry(index(filter)).or_default().clone();
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(28.))
            .child(div().w(px(76.)).flex_none().text_style(::ui::Type::Small).child(filter.label()))
            .child(
                div().relative().flex_1().min_w_0().child(::ui::measure(cell)).child(
                    ::ui::Slider::new(SharedString::from(format!("dark-filter-{}", filter.label())), value as f32)
                        .w_full()
                        .range(min as f32, max as f32)
                        .step(1.)
                        .on_change(move |value, _, cx| {
                            dark_mode::update(false, |settings| settings.set_filter(filter, value.round() as u32));
                            cx.refresh_windows();
                        })
                        .on_commit(move |value, _, cx| {
                            dark_mode::update(true, |settings| settings.set_filter(filter, value.round() as u32));
                            cx.refresh_windows();
                        }),
                ),
            )
            .child(
                div()
                    .w(px(38.))
                    .flex_none()
                    .text_right()
                    .text_style(::ui::Type::Small)
                    .tabular_nums()
                    .text_color(c.muted_foreground)
                    .child(format!("{value}%")),
            )
    }
}

impl Render for DarkModePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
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
                    .child(
                        div()
                            .truncate()
                            .text_style(::ui::Type::Large)
                            .font_weight(FontWeight::MEDIUM)
                            .child(host.clone().unwrap_or_else(|| "This page".into())),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .flex()
                            .items_start()
                            .gap(px(5.))
                            .text_style(::ui::Type::Small)
                            .text_color(c.muted_foreground)
                            .when(detected, |line| line.child(div().mt(px(2.)).child(::ui::Icon::new("sun-moon").size(::ui::IconSize::Sm))))
                            .child(div().flex_1().min_w_0().child(note)),
                    ),
            )
            .child(
                ::ui::Switch::new("dark-site-toggle")
                    .checked(site_on)
                    .disabled(!(settings.enabled && host.is_some()))
                    .accessibility_label("Dark mode for this site")
                    .on_change(cx.listener(move |this, _: &bool, _, cx| {
                        let status = this.page.lock().unwrap().dark;
                        let on = dark_mode::active(&site_url, status);
                        dark_mode::set_site(&site_url, !on, dark_mode::own_dark_theme(&site_url, status));
                        cx.refresh_windows();
                    })),
            );

        let global =
            ::ui::Switch::new("dark-global-toggle").label("Dark mode for web pages").trailing().checked(settings.enabled).on_change(
                cx.listener(|_, on: &bool, _, cx| {
                    let on = *on;
                    dark_mode::update(true, |settings| settings.enabled = on);
                    cx.refresh_windows();
                }),
            );

        const MODES: [Mode; 2] = [Mode::Dark, Mode::Light];
        let modes = ::ui::Segmented::new("dark-mode")
            .segment(::ui::Segment::new("Dark").icon("moon"))
            .segment(::ui::Segment::new("Light").icon("sun"))
            .selected(MODES.iter().position(|m| *m == settings.mode).unwrap_or(0))
            .full_width()
            .on_change(cx.listener(|_, index: &usize, _, cx| {
                let mode = MODES[*index];
                dark_mode::update(true, |settings| settings.mode = mode);
                cx.refresh_windows();
            }));

        let filters: Vec<AnyElement> = Filter::ALL.into_iter().map(|filter| self.render_filter(filter, cx).into_any_element()).collect();

        let reset =
            ::ui::Button::new("dark-reset").label("Reset").icon("rotate-ccw").outline().small().on_click(cx.listener(|_, _, _, cx| {
                dark_mode::update(true, |settings| settings.reset_theme());
                cx.refresh_windows();
            }));

        div()
            .id("dark-mode-panel")
            .w(WIDTH)
            .flex()
            .flex_col()
            .font_ui()
            .text_style(::ui::Type::Body)
            .text_color(c.foreground)
            .child(header)
            .child(::ui::separator(cx).my(px(12.)))
            .child(global)
            .child(::ui::menu_label("Theme", cx).px_0().mt(px(10.)).mb(px(4.)))
            .child(modes)
            .child(::ui::menu_label("Filters", cx).px_0().mt(px(10.)))
            .children(filters)
            .child(
                div()
                    .mt(px(12.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(c.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_style(::ui::Type::Caption)
                            .text_color(c.muted_foreground)
                            .child(format!("Dark Reader {}", crate::dark_reader::VERSION)),
                    )
                    .child(reset),
            )
    }
}
