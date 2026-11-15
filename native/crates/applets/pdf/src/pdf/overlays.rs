//! What floats over the reading area, modelled on how PDF Expert's reader
//! behaves: the selection bar
//! (colours to highlight with, Copy the text, Add to chat) over a finished
//! selection or area; a highlight's editor; the page balloon in the
//! bottom-right corner (`PageNumberBalloonTip`, "3 of 24", a click to type
//! a page); the zoom balloon while the zoom changes
//! (`ZoomLevelBalloonTipView`); and the navigation balloon, Back and
//! Forward through the pane's jumps (`NavigationHistoryBalloonTip`).
//!
//! The bar and the editor point at what the last frame drew
//! (`overlay_anchor`, in window coordinates), so they follow scrolling.

use super::PdfPane;
use super::links;
use gpui_kit::{prelude::FluentBuilder as _, *};
use ui::StyledExt as _;

/// A palette colour as a swatch's fill.
fn fill(hex: &str) -> Hsla {
    let [r, g, b] = links::rgb(hex).unwrap_or([255, 208, 0]);
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. }.into()
}

impl PdfPane {
    /// A floating bar: presses stay in it.
    fn floating_frame(&self, id: &'static str, cx: &App) -> Stateful<Div> {
        let u = ::ui::colors(cx);
        div()
            .id(id)
            .absolute()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(4.))
            .border_1()
            .border_color(u.border)
            .rounded(::ui::radius::XL)
            .bg(u.surface)
            .text_color(u.foreground)
            .font_ui()
            .text_style(::ui::Type::Body)
            .elevation(::ui::Elevation::Md)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    /// Where a bar `width` × `height` goes for the anchor: centred over it,
    /// above it, or below it near the top; inside the reading area.
    fn place(&self, width: f32, height: f32) -> Option<(Pixels, Pixels)> {
        let anchor = self.overlay_anchor?;
        let (gap, margin) = (8., 8.);
        let (area_w, area_h) = (self.viewport.0 as f32, self.viewport.1 as f32);
        let center = f32::from(anchor.center().x - self.origin.x);
        let left = (center - width / 2.).clamp(margin, (area_w - width - margin).max(margin));
        let top_of = f32::from(anchor.top() - self.origin.y);
        let bottom_of = f32::from(anchor.bottom() - self.origin.y);
        // Off the visible area: hidden until it's back.
        if bottom_of < 0. || top_of > area_h {
            return None;
        }
        let above = top_of - gap - height;
        let top = if above >= margin { above } else { (bottom_of + gap).min(area_h - height - margin) };
        Some((px(left), px(top.max(margin))))
    }

    fn swatches(
        &self,
        id: &'static str,
        selected: Option<&str>,
        cx: &mut Context<Self>,
        choose: fn(&mut PdfPane, &str, &mut Context<PdfPane>),
    ) -> Div {
        div().flex().gap(px(2.)).children(links::COLORS.iter().map(|(name, hex)| {
            let name = *name;
            ::ui::Swatch::new(SharedString::from(format!("{id}-{name}")), fill(hex))
                .tooltip(if name == "Note" {
                    "Blue"
                } else if name == "Important" {
                    "Purple"
                } else {
                    name
                })
                .selected(selected == Some(name))
                .on_click(cx.listener(move |this, _, _, cx| choose(this, name, cx)))
        }))
    }

    /// The selection bar, or a highlight's editor.
    /// Go to page (the page balloon, ⌥⌘G): its field, the number selected.
    pub(super) fn open_page_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page_entry = true;
        let value = self.page.to_string();
        self.page_input.update(cx, |input, cx| {
            input.set_value(value, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn render_floating(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (drawn, element) = match self.floating(cx) {
            Some((drawn, element)) => (Some(drawn), Some(element)),
            None => (None, None),
        };
        self.floating_drawn = drawn;
        element
    }

    fn floating(&mut self, cx: &mut Context<Self>) -> Option<(&'static str, AnyElement)> {
        if self.drag.is_some() {
            return None;
        }
        if self.bar && self.area.is_some() && self.web.is_some() {
            // A web PDF keeps no highlights: its area goes where the
            // browser's marks go (the pane's Mark an area button starts it).
            let (left, top) = self.place(228., 40.)?;
            return Some((
                "bar",
                self.floating_frame("pdf-mark-bar", cx)
                    .left(left)
                    .top(top)
                    .gap(px(4.))
                    .child(
                        ::ui::Button::new("pdf-mark-to-chat")
                            .leading(::ui::Icon::new("message-square-plus"))
                            .label(crate::host::add_to_chat_label(cx))
                            .small()
                            .tooltip(format!("The picture and the page, in the {}", crate::host::chat_target(cx)))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(super::PdfPaneEvent::MarkedArea { chat: true }))),
                    )
                    .child(
                        ::ui::Button::new("pdf-mark-copy")
                            .leading(::ui::Icon::new("copy"))
                            .label("Copy")
                            .quiet()
                            .small()
                            .tooltip("The picture; pasted into a note, it keeps a link to the page")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(super::PdfPaneEvent::MarkedArea { chat: false }))),
                    )
                    .child(
                        ::ui::Button::new("pdf-mark-cancel")
                            .icon("x")
                            .quiet()
                            .small()
                            .tooltip("Cancel (Esc)")
                            .on_click(cx.listener(|this, _, _, cx| this.clear_marked_area(cx))),
                    )
                    .into_any_element(),
            ));
        }
        if self.bar && (!self.passages.is_empty() || self.area.is_some()) && self.web.is_none() {
            let (left, top) = self.place(196., 40.)?;
            let last = self.prefs.color.clone();
            return Some((
                "bar",
                self.floating_frame("pdf-selection-bar", cx)
                    .left(left)
                    .top(top)
                    .child(self.swatches("pdf-highlight", Some(&last), cx, |this, color, cx| this.highlight(color, cx)))
                    .child(::ui::vertical_separator(cx).mx(px(4.)))
                    .child(
                        ::ui::Button::new("pdf-selection-copy")
                            .icon("copy")
                            .quiet()
                            .tooltip("Copy (⌘C)")
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selection(cx))),
                    )
                    .child(
                        ::ui::Button::new("pdf-selection-chat")
                            .icon("message-square-plus")
                            .quiet()
                            .tooltip(format!("{} (⌘L)", crate::host::add_to_chat_label(cx)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.focus_handle.clone(), cx);
                                window.dispatch_action(Box::new(crate::host::AddToChat), cx);
                            })),
                    )
                    .into_any_element(),
            ));
        }
        let (annotation, own) = self.edited()?;
        let u = *::ui::colors(cx);
        let color = links::COLORS
            .iter()
            .find(|(_, hex)| annotation.location.color.as_deref() == Some(*hex))
            .map(|(name, _)| *name)
            .or(if annotation.location.color.is_none() { Some(links::COLORS[0].0) } else { None });
        let (left, top) = self.place(if own { 300. } else { 280. }, 40.)?;
        Some((
            "editor",
            self.floating_frame("pdf-highlight-editor", cx)
                .left(left)
                .top(top)
                .when(own, |bar| {
                    bar.child(self.swatches("pdf-recolor", color, cx, |this, color, cx| this.recolor(color, cx)))
                        .child(::ui::vertical_separator(cx).mx(px(4.)))
                })
                .when(!own, |bar| {
                    bar.child(
                        div()
                            .max_w(px(150.))
                            .px(px(6.))
                            .truncate()
                            .text_style(::ui::Type::Small)
                            .text_color(u.muted_foreground)
                            .child(format!("From {}", annotation.title)),
                    )
                })
                .child(
                    ::ui::Button::new("pdf-highlight-copy")
                        .icon("copy")
                        .quiet()
                        .tooltip("Copy text")
                        .on_click(cx.listener(|this, _, _, cx| this.copy_highlight(cx))),
                )
                .child(
                    ::ui::Button::new("pdf-highlight-note")
                        .icon("notebook-pen")
                        .quiet()
                        .tooltip("Open in note")
                        .on_click(cx.listener(|this, _, _, cx| this.open_highlight_note(cx))),
                )
                .when(own, |bar| {
                    bar.child(
                        ::ui::Button::new("pdf-highlight-remove")
                            .icon("trash")
                            .quiet()
                            .tooltip("Remove highlight")
                            .on_click(cx.listener(|this, _, _, cx| this.remove_highlight(cx))),
                    )
                })
                .into_any_element(),
        ))
    }

    /// The page balloon, the zoom balloon and the Back balloon.
    pub(super) fn render_balloons(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let count = self.page_count();
        if !self.is_ready() || count == 0 {
            return out;
        }
        let u = *::ui::colors(cx);
        let pill = |id: &'static str| {
            div()
                .id(id)
                .absolute()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(10.))
                .rounded(::ui::radius::FULL)
                .border_1()
                .border_color(u.border)
                .bg(u.surface.opacity(0.94))
                .text_color(u.foreground)
                .font_ui()
                .text_style(::ui::Type::Small)
                .whitespace_nowrap()
                .elevation(::ui::Elevation::Sm)
                .occlude()
        };
        // Clear of the vertical scrollbar's gutter.
        let right = px(if self.gutter { super::SCROLLBAR as f32 + 8. } else { 12. });
        let label = self.label(self.page as u32).filter(|label| *label != self.page.to_string());
        let page = if self.page_entry {
            pill("pdf-page-balloon")
                .bottom(px(12.))
                .right(right)
                .pl(px(4.))
                .child(::ui::TextField::new(&self.page_input).xsmall().w(px(64.)))
                .child(format!("of {count}"))
        } else {
            let text = match &label {
                Some(label) => format!("{label} · {} of {count}", self.page),
                None => format!("{} of {count}", self.page),
            };
            pill("pdf-page-balloon")
                .bottom(px(12.))
                .right(right)
                .cursor_pointer()
                .hover(|s| s.bg(u.hover))
                .tooltip(|window, cx| ::ui::Tip::new("Go to page…").build(window, cx))
                .child(text)
                .on_click(cx.listener(|this, _, window, cx| this.open_page_entry(window, cx)))
        };
        let _ = window;
        out.push(page.into_any_element());
        if self.zoom_shown.is_some() {
            out.push(
                div()
                    .absolute()
                    .bottom(px(12.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(pill("pdf-zoom-balloon").relative().child(format!("{}%", (self.scale * 100.).round() as i64)))
                    .into_any_element(),
            );
        }
        let (back, forward) = (self.nav_back.last().copied(), self.nav_forward.last().copied());
        let history = self.nav_shown && (back.is_some() || forward.is_some());
        self.balloons_drawn = (self.page, history);
        if history {
            let page_name = |page: usize| self.label(page as u32).unwrap_or_else(|| page.to_string());
            let step = |id: &'static str, icon: &'static str, text: String, enabled: bool| {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(4.))
                    .rounded(px(4.))
                    .when(enabled, |this| this.cursor_pointer().hover(|s| s.bg(u.hover)))
                    .when(!enabled, |this| this.opacity(0.4))
                    .child(::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(u.muted_foreground))
                    .when(!text.is_empty(), |this| this.child(text))
            };
            out.push(
                pill("pdf-nav-balloon")
                    .bottom(px(12.))
                    .left(px(12.))
                    .pl(px(4.))
                    .pr(px(4.))
                    .gap(px(2.))
                    .child(
                        step(
                            "pdf-back",
                            "arrow-left",
                            back.map(|spot| format!("Back to page {}", page_name(spot.page))).unwrap_or_else(|| "Back".into()),
                            back.is_some(),
                        )
                        .tooltip(|window, cx| ::ui::Tip::new("Back to where you jumped from").build(window, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                    )
                    .when(forward.is_some(), |balloon| {
                        let text = forward.map(|spot| format!("Page {}", page_name(spot.page))).unwrap_or_default();
                        balloon.child(::ui::vertical_separator(cx).h(px(14.))).child(
                            step("pdf-forward", "arrow-right", text, true)
                                .tooltip(|window, cx| ::ui::Tip::new("Forward again").build(window, cx))
                                .on_click(cx.listener(|this, _, _, cx| this.go_forward(cx))),
                        )
                    })
                    .child(::ui::Button::new("pdf-nav-close").icon("x").quiet().xsmall().tooltip("Hide").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.nav_shown = false;
                            cx.notify();
                        },
                    )))
                    .into_any_element(),
            );
        }
        out
    }
}
