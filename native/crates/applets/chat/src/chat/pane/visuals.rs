//! Visuals in replies (docs/native-chat.md → Visuals in replies): each
//! visual an agent showed with `html_render` is drawn in its own row by a
//! Learn view of the page (`learn::explainer::inline`), made when the row
//! is first drawn and kept while the chat is open, so its figures keep
//! their state as the chat scrolls. Its row is measured again whenever the
//! visual's height changes, and its links open as a reply's links do.

use super::*;
use crate::learn::LearnPane;
use crate::learn::explainer::inline::VisualResized;
use crate::learn::pane::LearnEvent;

/// The open chat's visuals, by visual id.
#[derive(Default)]
pub(super) struct Visuals(HashMap<String, (Entity<LearnPane>, Vec<Subscription>)>);

impl Visuals {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl ChatPane {
    fn visual_view(&mut self, visual: &str, cx: &mut Context<Self>) -> Option<Entity<LearnPane>> {
        if let Some((view, _)) = self.visuals.0.get(visual) {
            return Some(view.clone());
        }
        let thread = self.thread.clone()?;
        let file = self.hub.read(cx).service.store().images_dir(&thread).join("visuals").join(format!("{visual}.html"));
        let path = file.to_string_lossy().into_owned();
        let view = cx.new(|cx| LearnPane::inline_visual(path, crate::learn::visual_tools::TEXT_SIZE, cx));
        let key = visual.to_owned();
        let resized = cx.subscribe(&view, move |this: &mut ChatPane, _, _: &VisualResized, cx| {
            if let Some(ix) = this.rows.iter().position(|r| matches!(r, Row::Visual { visual, .. } if *visual == key)) {
                this.list.remeasure_items(ix..ix + 1);
                cx.notify();
            }
        });
        // Links in the visual open as a reply's do: a web address, a wiki link or a vault path.
        let links = cx.subscribe(&view, |_: &mut ChatPane, _, event: &LearnEvent, cx| {
            let target = match event {
                LearnEvent::OpenLink { target, .. } => target.clone(),
                LearnEvent::OpenNote(path) | LearnEvent::OpenFile(path) => path.clone(),
                _ => return,
            };
            cx.emit(ChatEvent::OpenLink { target, options: Default::default() });
        });
        self.visuals.0.insert(visual.to_owned(), (view.clone(), vec![resized, links]));
        Some(view)
    }

    pub(super) fn render_visual(&mut self, visual: &str, cx: &mut Context<Self>) -> AnyElement {
        let group = SharedString::from(format!("chat-visual-{visual}"));
        let key = visual.to_owned();
        match self.visual_view(visual, cx) {
            Some(view) => div()
                .group(group.clone())
                .relative()
                .px(px(2.))
                .w_full()
                .child(view)
                // Full screen (T3's `HtmlRenderDialog`), on hover.
                .child(
                    div().absolute().top(px(4.)).right(px(4.)).invisible().group_hover(group, |s| s.visible()).child(
                        ::ui::Button::new(SharedString::from(format!("chat-visual-full-{visual}")))
                            .icon("maximize-2")
                            .secondary()
                            .xsmall()
                            .tooltip("Full screen")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_visual_full_screen(&key, window, cx))),
                    ),
                )
                .into_any_element(),
            None => div().into_any_element(),
        }
    }

    /// A visual over the window, as large as it allows (T3 Code's
    /// `HtmlRenderDialog`): a view of its own, so the row's keeps its state;
    /// Escape or a press outside closes it.
    pub fn open_visual_full_screen(&mut self, visual: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let file = self.hub.read(cx).service.store().images_dir(&thread).join("visuals").join(format!("{visual}.html"));
        let path = file.to_string_lossy().into_owned();
        let view = cx.new(|cx| LearnPane::inline_visual(path, crate::learn::visual_tools::TEXT_SIZE * 1.15, cx));
        self.full_visual = Some(view.downgrade());
        ::ui::open_dialog(window, cx, move |window, _| {
            let viewport = window.viewport_size();
            ::ui::Dialog::new("chat-visual-full")
                .top(px(16.))
                .width(viewport.width - px(64.))
                .child(div().id("chat-visual-full-body").w_full().max_h(viewport.height - px(120.)).overflow_y_scroll().child(view.clone()))
        });
    }

    /// The full-screen visual, while it shows (for the checks).
    pub fn full_visual_for_test(&self) -> bool {
        self.full_visual.as_ref().is_some_and(|v| v.upgrade().is_some())
    }
}

impl ChatPane {
    /// The view drawing a visual, once its row has been drawn (checks).
    pub fn visual_for_test(&self, visual: &str) -> Option<Entity<LearnPane>> {
        self.visuals.0.get(visual).map(|(view, _)| view.clone())
    }
}
