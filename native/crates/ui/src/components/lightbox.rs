//! Pictures shown large over the window (T3 Code's `ExpandedImageDialog`):
//! on the dark media stage filling the window, at its own size up to 92%, the name and place
//! ("2/3") below; ← and → step through several, Escape, the × or a press
//! outside closes.
//!
//! ```ignore
//! ui::open_lightbox(vec![LightboxItem::new(path, "garden.png")], 0, window, cx);
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::button::Button;
use crate::components::dialog::{Dialog, close_dialog, open_dialog};
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type};

/// The stage's corners; the dialog rounds its shadow to them.
const CORNER: Pixels = px(12.);

/// A picture to show: where it comes from and its name.
#[derive(Clone)]
pub struct LightboxItem {
    pub source: ImageSource,
    pub name: SharedString,
}

impl LightboxItem {
    pub fn new(source: impl Into<ImageSource>, name: impl Into<SharedString>) -> LightboxItem {
        LightboxItem { source: source.into(), name: name.into() }
    }
}

pub struct Lightbox {
    items: Vec<LightboxItem>,
    index: usize,
    focus: FocusHandle,
}

impl Lightbox {
    pub fn index(&self) -> usize {
        self.index
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.items.len() as isize;
        if count > 1 {
            self.index = (self.index as isize + by).rem_euclid(count) as usize;
            cx.notify();
        }
    }
}

/// The stage's size in a window of `viewport` (T3: 92% wide, 86% high, room for the caption).
fn stage(viewport: Size<Pixels>) -> Size<Pixels> {
    size((viewport.width * 0.92 - px(96.)).max(px(120.)), (viewport.height * 0.86 - px(40.)).max(px(120.)))
}

impl Render for Lightbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let media = crate::colors(cx).media();
        let Some(item) = self.items.get(self.index).cloned() else { return div().into_any_element() };
        let stage = stage(window.viewport_size());
        let several = self.items.len() > 1;
        let caption = if several { format!("{} ({}/{})", item.name, self.index + 1, self.items.len()) } else { item.name.to_string() };
        let nav = |id: &'static str, icon: &'static str, by: isize, cx: &mut Context<Self>| {
            Button::new(id).icon(icon).secondary().rounded_full().tooltip(if by < 0 { "Previous (←)" } else { "Next (→)" }).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.step(by, cx)))
        };
        // The dialog host keeps 16 px of the window clear around a dialog.
        let viewport = window.viewport_size();
        let viewport = size(viewport.width - px(32.), viewport.height - px(32.));
        let picture = div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .id("lightbox-picture")
                    .max_w(stage.width)
                    .max_h(stage.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    // Its own size up to the stage's; shape kept (Contain).
                    .child(img(item.source.clone()).max_w(stage.width).max_h(stage.height).object_fit(ObjectFit::Contain).rounded(px(8.)))
                    // A press on the picture doesn't reach the stage, which closes.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            )
            .child(div().max_w(stage.width).text_style(Type::Small).text_color(gpui_kit::white().opacity(0.8)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(caption));
        // The window becomes the dark stage (T3's media dialog).
        let viewer = div()
            .id("lightbox")
            .track_focus(&self.focus)
            .key_context("Lightbox")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                "left" => this.step(-1, cx),
                "right" => this.step(1, cx),
                _ => {}
            }))
            .on_mouse_down(MouseButton::Left, |_, window, cx| close_dialog(window, cx))
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .flex()
            .items_center()
            .justify_center()
            .rounded(CORNER)
            .bg(media.background.opacity(0.96))
            .font_family(FONT)
            .child(picture)
            .child(
                div().absolute().top(px(16.)).right(px(16.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                    Button::new("lightbox-close").icon("x").secondary().rounded_full().tooltip("Close (Esc)").on_click(|_, window, cx| close_dialog(window, cx)),
                ),
            )
            .when(several, |d| {
                let middle = viewport.height / 2. - px(14.);
                d.child(div().absolute().left(px(16.)).top(middle).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(nav("lightbox-previous", "chevron-left", -1, cx)))
                    .child(div().absolute().right(px(16.)).top(middle).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(nav("lightbox-next", "chevron-right", 1, cx)))
            });
        crate::themed(media, viewer).into_any_element()
    }
}

/// Shows `items` from `index` in a lightbox over the window.
pub fn open_lightbox(items: Vec<LightboxItem>, index: usize, window: &mut Window, cx: &mut App) -> Entity<Lightbox> {
    let index = index.min(items.len().saturating_sub(1));
    let view = cx.new(|cx| Lightbox { items, index, focus: cx.focus_handle() });
    let focus = view.read(cx).focus.clone();
    let shown = view.clone();
    open_dialog(window, cx, move |window, _| {
        let width = window.viewport_size().width - px(32.);
        Dialog::new("lightbox").unframed(CORNER).opaque().top(px(16.)).width(width).child(shown.clone())
    });
    window.focus(&focus, cx);
    view
}
