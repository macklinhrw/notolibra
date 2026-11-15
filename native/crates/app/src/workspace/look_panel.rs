//! Pane settings (Pane actions → Pane settings…): this pane's opacity, and
//! on its All panes tab the app's look (`crate::look`): the default opacity
//! of every pane and of the chrome, and the blur behind translucent panes.
//!
//! The panel opens at the pane's top right, over everything; changes show as
//! the sliders move and are saved when they are released. Like the app's
//! other overlays it takes all input until dismissed (a click outside it,
//! Escape or its close button).

use super::PaneWorkspace;
use crate::look::{self, Look};
use gpui_kit::{prelude::FluentBuilder as _, *};
use ui::{Button, Slider, Switch, Tabs};

/// The open panel: its pane, and the tab shown.
pub struct LookPanel {
    pub group: String,
    pub tab: usize,
}

const WIDTH: f32 = 300.;

impl PaneWorkspace {
    /// A pane's opacity: its own, else the app's default for floating or
    /// tiled panes.
    pub(super) fn opacity_of(&self, group: &str, look: &Look) -> f32 {
        self.layout.opacity.get(group).copied().unwrap_or_else(|| self.default_opacity(group, look))
    }

    /// The default a pane's opacity falls back to.
    pub(super) fn default_opacity(&self, group: &str, look: &Look) -> f32 {
        if self.layout.is_floating(group) { look.float_opacity } else { look.opacity }
    }

    /// Whether a pane is blurred behind: blur is on, and not off for it.
    pub(super) fn blur_of(&self, group: &str, look: &Look) -> bool {
        look.blur && self.layout.blur.get(group) != Some(&false)
    }

    /// Turns blur behind a pane off (`false`), or back to the app's.
    pub fn set_pane_blur(&mut self, group: &str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.layout.blur.remove(group);
        } else {
            self.layout.blur.insert(group.to_owned(), false);
        }
        self.persist();
        cx.notify();
    }

    /// A pane's opacity when it differs from the default (it then draws on a
    /// surface of its own).
    pub(super) fn own_opacity(&self, group: &str, look: &Look) -> Option<f32> {
        self.layout.opacity.get(group).copied().filter(|o| (o - look.opacity).abs() > 0.001)
    }

    /// Whether anything shown is less than opaque.
    pub(super) fn translucent(&self, look: &Look) -> bool {
        look.opacity < 0.999 || self.layout.visible_groups().iter().any(|g| self.opacity_of(&g.id, look) < 0.999)
    }

    /// Opens Pane settings for `group`.
    pub fn open_pane_settings(&mut self, group: &str, cx: &mut Context<Self>) {
        self.look_panel = Some(LookPanel { group: group.to_owned(), tab: 0 });
        cx.notify();
    }

    pub(super) fn close_pane_settings(&mut self, cx: &mut Context<Self>) {
        if self.look_panel.take().is_some() {
            cx.notify();
        }
    }

    /// Sets a pane's opacity (`None`: the default again); `save` writes the
    /// layout (a slider saves once released).
    pub fn set_pane_opacity(&mut self, group: &str, opacity: Option<f32>, save: bool, cx: &mut Context<Self>) {
        let (low, high) = pane_layout::layout::OPACITY_RANGE;
        match opacity {
            Some(opacity) => {
                self.layout.opacity.insert(group.to_owned(), opacity.clamp(low, high));
            }
            None => {
                self.layout.opacity.remove(group);
            }
        }
        if save {
            self.persist();
        }
        cx.notify();
    }

    /// Changes the app's look; `save` writes it.
    pub fn set_look(&mut self, look: Look, save: bool, cx: &mut Context<Self>) {
        look::set(look, save);
        cx.notify();
    }

    /// The panel, over everything (a deferred draw), or nothing.
    pub(super) fn render_look_panel(&mut self, pal: ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.look_panel.as_ref()?;
        let (group, tab) = (panel.group.clone(), panel.tab);
        if self.layout.group(&group).is_none() {
            self.look_panel = None;
            return None;
        }
        let rect = self.drawn_rect(&group);
        let origin = self.drag.origin();
        let left = ((rect.x + rect.width) as f32 - WIDTH - 8.).max(8.) + f32::from(origin.x);
        let top = rect.y as f32 + super::render::HEADER_HEIGHT + 6. + f32::from(origin.y);
        let look = look::current();
        let title = self.group_title(&group);
        let workspace = cx.entity().downgrade();

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(ui::Type::Body.size())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.foreground)
                    .child(format!("Pane settings · {title}")),
            )
            .child(
                Button::new("look-close")
                    .icon("x")
                    .quiet()
                    .small()
                    .tooltip("Close")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_pane_settings(cx))),
            );
        let tabs =
            Tabs::new("look-tabs").tabs(["This pane", "All panes"]).selected(tab).on_change(cx.listener(|this, index: &usize, _, cx| {
                if let Some(panel) = &mut this.look_panel {
                    panel.tab = *index;
                    cx.notify();
                }
            }));
        let body = if tab == 0 {
            let own = self.layout.opacity.get(&group).copied();
            let default = self.default_opacity(&group, &look);
            let value = own.unwrap_or(default);
            let floating = self.layout.is_floating(&group);
            let blurred = self.blur_of(&group, &look);
            let (change, commit) = {
                let (a, b) = (group.clone(), group.clone());
                let (wa, wb) = (workspace.clone(), workspace.clone());
                (
                    move |v: &f32, _: &mut Window, cx: &mut App| {
                        let _ = wa.update(cx, |this, cx| this.set_pane_opacity(&a, Some(*v), false, cx));
                    },
                    move |v: &f32, _: &mut Window, cx: &mut App| {
                        let _ = wb.update(cx, |this, cx| this.set_pane_opacity(&b, Some(*v), true, cx));
                    },
                )
            };
            let reset = {
                let group = group.clone();
                Button::new("look-pane-default")
                    .label(format!("Use {} default ({:.0}%)", if floating { "floating" } else { "the" }, default * 100.))
                    .outline()
                    .small()
                    .disabled(own.is_none())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_pane_opacity(&group, None, true, cx)))
            };
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(row(
                    "Opacity",
                    format!("{:.0}%", value * 100.),
                    pal,
                    Slider::new("look-pane-opacity", value)
                        .range(look::OPACITY.0, look::OPACITY.1)
                        .step(0.01)
                        .on_change(change)
                        .on_commit(commit),
                ))
                .child(
                    div()
                        .text_size(ui::Type::Small.size())
                        .text_color(pal.muted_foreground)
                        .child("The whole pane, its page included. The defaults are under All panes."),
                )
                .child(div().flex().child(reset))
                .child({
                    let group = group.clone();
                    Switch::new("look-pane-blur")
                        .label("Blur behind this pane")
                        .description(if look.blur { "What shows through it, blurred" } else { "Blur is off for all panes (All panes)" })
                        .checked(blurred)
                        .disabled(!look.blur)
                        .on_change(cx.listener(move |this, on: &bool, _, cx| this.set_pane_blur(&group, *on, cx)))
                })
                .into_any_element()
        } else {
            let slider = |id: &'static str,
                          label: &'static str,
                          shown: String,
                          value: f32,
                          range: (f32, f32),
                          step: f32,
                          set: fn(&mut Look, f32)| {
                let (wa, wb) = (workspace.clone(), workspace.clone());
                row(
                    label,
                    shown,
                    pal,
                    Slider::new(id, value)
                        .range(range.0, range.1)
                        .step(step)
                        .on_change(move |v: &f32, _: &mut Window, cx: &mut App| {
                            let mut look = look::current();
                            set(&mut look, *v);
                            let _ = wa.update(cx, |this, cx| this.set_look(look, false, cx));
                        })
                        .on_commit(move |v: &f32, _: &mut Window, cx: &mut App| {
                            let mut look = look::current();
                            set(&mut look, *v);
                            let _ = wb.update(cx, |this, cx| this.set_look(look, true, cx));
                        }),
                )
            };
            let blur = Switch::new("look-blur").label("Blur behind translucent panes").checked(look.blur).on_change(cx.listener(
                |this, on: &bool, _, cx| {
                    let look = Look { blur: *on, ..look::current() };
                    this.set_look(look, true, cx);
                },
            ));
            let reset = Button::new("look-reset")
                .label("Reset all")
                .outline()
                .small()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_look(Look::default(), true, cx)));
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(slider("look-opacity", "Default opacity", format!("{:.0}%", look.opacity * 100.), look.opacity, look::OPACITY, 0.01, |l, v| l.opacity = v))
                .child(slider("look-float-opacity", "Floating panes", format!("{:.0}%", look.float_opacity * 100.), look.float_opacity, look::OPACITY, 0.01, |l, v| l.float_opacity = v))
                .child(blur)
                .when(look.blur, |this| {
                    this.child(slider("look-strength", "Strength", format!("{:.0}", look.strength), look.strength, look::STRENGTH, 1., |l, v| l.strength = v))
                        .child(slider("look-vibrancy", "Vibrancy", format!("{:.2}", look.vibrancy), look.vibrancy, look::VIBRANCY, 0.05, |l, v| l.vibrancy = v))
                        .child(slider("look-brightness", "Brightness", format!("{:+.2}", look.brightness), look.brightness, look::BRIGHTNESS, 0.01, |l, v| l.brightness = v))
                        .child(slider("look-contrast", "Contrast", format!("{:.2}", look.contrast), look.contrast, look::CONTRAST, 0.01, |l, v| l.contrast = v))
                        .child(slider("look-noise", "Noise", format!("{:.0}%", look.noise * 100.), look.noise, look::NOISE, 0.005, |l, v| l.noise = v))
                })
                .child(div().text_size(ui::Type::Small.size()).text_color(pal.muted_foreground).child("Default opacity is for tiled panes and the app's chrome, Floating panes for floating ones, each unless a pane has its own. Blur shows behind panes less than opaque: the desktop behind the window, and the panes under a floating one; a pane can turn it off for itself."))
                .child(div().flex().child(reset))
                .into_any_element()
        };
        let surface = ui::floating_surface(&pal)
            .id("look-panel")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(WIDTH))
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .occlude()
            // A press inside stays inside.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(tabs)
            .child(body);
        // The rest of the window dismisses it, and takes nothing else.
        let catcher = div()
            .id("look-panel-outside")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.close_pane_settings(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.close_pane_settings(cx);
                }),
            );
        // The floating material's opacity and blur (`ui::floating`), as
        // every popover's; until October 31, 2026 it was drawn solid.
        let surface = ui::floating(surface, ui::radius::LG);
        Some(
            deferred(anchored().position(point(px(0.), px(0.))).child(div().size(px(10000.)).child(catcher).child(surface)))
                .with_priority(3)
                .into_any_element(),
        )
    }
}

/// A labelled control with its value shown on the right.
fn row(label: &'static str, value: String, pal: ui::Colors, control: Slider) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(ui::Type::Small.size())
                .child(div().text_color(pal.foreground).child(label))
                .child(div().text_color(pal.muted_foreground).child(value)),
        )
        .child(control.w_full())
}
