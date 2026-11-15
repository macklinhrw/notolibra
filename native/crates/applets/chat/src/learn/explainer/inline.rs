//! A visual inside a chat's reply (docs/native-chat.md → Visuals in
//! replies): a page in the explainer format that an agent showed with
//! `html_render`, drawn by Learn's own view and figure engine, so it looks
//! and acts as an explainer does (figures, controls, dragging, selecting
//! and copying text).
//!
//! - **Only the page:** no bar, outline, foot or scroll of its own; its
//!   blocks across the chat's column, at their own height. The chat's
//!   timeline row hosts the pane and is measured again when the height
//!   changes ([`VisualResized`]).
//! - **Light:** the pane reads no lessons and isn't one of the Learn panes
//!   the tutor's context comes from (`LearnPane::bare`).
//! - **Keeps nothing:** as an agent's view, no ticks, stopwatches or
//!   reading place are saved.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;
use ui::StyledExt as _;

use super::view::Draw;
use crate::learn::LearnPane;
use crate::learn::pane::Page;

/// The visual's drawn height changed: its row needs measuring again.
pub struct VisualResized;

impl EventEmitter<VisualResized> for LearnPane {}

impl LearnPane {
    /// A visual of the page at `path` (absolute), its prose at `size`
    /// points (the chat's text size).
    pub fn inline_visual(path: String, size: f32, cx: &mut Context<Self>) -> LearnPane {
        let vault = crate::appearance::vault(cx).map(std::path::Path::to_owned);
        let graph = cx.new(|_| crate::learn::graph_view::LessonGraph::new());
        let settings = super::reading::ReadingSettings { size, ..Default::default() };
        let mut pane = LearnPane::bare(vault, Page::Explainer(path.clone()), settings, graph, Vec::new(), cx);
        pane.agent_view = true;
        pane.inline = Some(Rc::new(Cell::new(0.)));
        pane.open_native_explainer(&path, cx);
        pane
    }

    /// The height the visual was last drawn at (0 before it is read).
    pub fn inline_height(&self) -> f32 {
        self.inline.as_ref().map_or(0., |h| h.get())
    }

    /// The page's title, once read.
    pub fn inline_title(&self) -> Option<String> {
        self.explainer.as_ref()?.loaded.as_ref().map(|l| l.doc.title.clone()).filter(|t| !t.is_empty())
    }

    pub(in crate::learn) fn render_inline(&mut self, c: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(height) = self.inline.clone() else { return div().into_any_element() };
        let width = self.width.clone();
        let entity = cx.entity().downgrade();
        // The column's width, and the drawn height reported to the chat.
        let measure = canvas(
            move |bounds, _, cx| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let resized = (width.get() - w).abs() > 0.5;
                let taller = (height.get() - h).abs() > 0.5;
                if resized {
                    width.set(w);
                }
                if taller {
                    height.set(h);
                }
                if resized || taller {
                    let _ = entity.update(cx, |_, cx| {
                        cx.emit(VisualResized);
                        cx.notify();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let Some(state) = &self.explainer else { return div().into_any_element() };
        let body: AnyElement = match (&state.loaded, &state.error) {
            (_, Some(error)) => div().py_2().text_style(ui::Type::Small).text_color(c.danger).child(error.clone()).into_any_element(),
            // Read off the UI thread in a few milliseconds: a short blank, not a placeholder.
            (None, None) => div().h(px(24.)).into_any_element(),
            (Some(loaded), None) => {
                self.ensure_explainer_inputs(window, cx);
                self.ensure_explainer_diagrams(cx);
                self.ensure_explainer_look(window, cx);
                self.ask_explainer_frame(window, cx);
                let empty = std::collections::HashMap::new();
                let details = self.explainer_details.get(&state.path).unwrap_or(&empty);
                state.settings.set(self.reading_settings);
                {
                    let mut layer = state.selection.borrow_mut();
                    layer.clear_units();
                    layer.found_colors = (c.warning.opacity(0.28), c.warning.opacity(0.6));
                }
                let draw = Draw::new(state, loaded, details, self.width.get(), self.vault.clone(), cx.entity().downgrade(), cx);
                let content = draw.inline_page(self.width.get(), window);
                state.drawn.set(draw.drawn());
                let origin = state.origin.clone();
                let top = state.top.clone();
                div()
                    .id("chat-visual")
                    .key_context("LearnExplainer")
                    .track_focus(&state.focus)
                    .on_action(cx.listener(Self::copy_explainer_selection))
                    .relative()
                    .w_full()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| this.explainer_press(event, window, cx)),
                    )
                    .child(content)
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                top.set(bounds.origin.y);
                                origin.set(bounds.origin);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size(px(1.)),
                    )
                    // A drag's moves and its release, heard anywhere in the window.
                    .child({
                        let entity = cx.entity().downgrade();
                        canvas(
                            |_, _, _| {},
                            move |_, _, window, _| {
                                let moved = entity.clone();
                                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        let _ = moved.update(cx, |this, cx| this.explainer_pointer_moved(event, cx));
                                    }
                                });
                                let up = entity.clone();
                                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                                        let _ = up.update(cx, |this, cx| this.explainer_pointer_up(cx));
                                    }
                                });
                            },
                        )
                        .absolute()
                        .size_0()
                    })
                    .children(self.figure_tip(cx))
                    .into_any_element()
            }
        };
        div().relative().w_full().text_color(c.foreground).child(body).child(measure).into_any_element()
    }
}
