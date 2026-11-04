//! Learn by keyboard in Vim mode (docs/keymaps.md → Learn): every control
//! by its hint, the page's scroll, and steps through a page's parts.
//!
//! - `f` labels everything in the pane a click would reach, as Vimium
//!   labels a page's links: buttons, rows, tabs, chips, choices, links in
//!   text, the map's nodes, and the text boxes (which take the focus,
//!   their caret where it was). Typing a label clicks it
//!   (`app_core::hints::NativeHints`, from gpui-fast's hinted hitboxes).
//! - `gi` focuses the first text box in view (Vimium's).
//! - `j` `k` (⌃E ⌃Y) scroll the page, ⌃D ⌃U half of it, `gg` `G` to its
//!   ends: the wheel's scroll, sent to the page's middle without moving the
//!   pointer. On the map they pan, with `h` `l`; `+` `=` `zi` zoom in,
//!   `-` `zo` out, `0` `z0` (and `gg`) fit it, as the Vault graph's keys.
//! - `]]` `[[` step through what the page has parts of: a test's
//!   questions, a study step's items, an assignment's parts.
//!
//! Learn reads its own letters (`vim_layer::table::OWN_KEY_VIEWS`), so these
//! avoid them: a test's digits and `d`, a study step's `d` `b` `p` `q`, a
//! skill page's `s` `q` `t`, an assignment's `r` `o` `t` `h`, a review's
//! digits. They are registry entries (`keymap/defaults.rs`), so which-key,
//! `Space h` and Settings → Hotkeys list them.

use super::pane::{LearnPane, Page};
use crate::hints::{HintAction, HintKey, NativeHints};
use gpui_kit::*;

actions!(learn_vim, [Hints, FocusText, ScrollDown, ScrollUp, HalfPageDown, HalfPageUp, ScrollToTop, ScrollToBottom, NextPart, PreviousPart, PanLeft, PanRight, ZoomIn, ZoomOut, FitMap]);

/// One `j` or `k`: Vimium's step.
const LINE: f32 = 60.;
/// The map's pan step, as the Vault graph's.
const PAN: f32 = 40.;
/// The map's zoom step, as the Vault graph's `+`.
const ZOOM: f32 = 1.25;

impl LearnPane {
    /// Whether the lesson's map fills the pane (its keys pan).
    pub(super) fn map_shown(&self) -> bool {
        matches!(self.page, Page::Lesson(_)) && self.session.is_none() && self.test_run.is_none() && self.assignment_run.is_none()
    }

    /// The key context's extra words: `LearnMap` on the map, `LearnHints`
    /// while hints show (the registry's Learn keys stand aside so letters
    /// reach the hints).
    pub(super) fn vim_context(&self) -> &'static str {
        match (self.hints.is_some(), self.map_shown()) {
            (true, _) => "LearnPane LearnHints",
            (false, true) => "LearnPane LearnMap",
            (false, false) => "LearnPane",
        }
    }

    /// Where the page's scroll is sent: the middle of the main column.
    fn page_middle(&self) -> Point<Pixels> {
        let bounds = self.bounds.get();
        let main = self.content_width().min(f32::from(bounds.size.width));
        point(bounds.right() - px(main / 2.), bounds.center().y)
    }

    fn scroll_page(&mut self, dy: f32, window: &mut Window, cx: &mut Context<Self>) {
        if self.map_shown() {
            let dy = if dy.abs() > 1e5 { 0. } else { dy };
            self.graph.update(cx, |graph, cx| graph.pan_by(0., -dy, cx));
            return;
        }
        // After this action: the page's own wheel listeners may update this pane.
        let at = self.page_middle();
        window.defer(cx, move |window, cx| crate::hints::scroll(at, point(px(0.), px(dy)), window, cx));
    }

    fn half_page(&self) -> f32 {
        (f32::from(self.bounds.get().size.height) / 2.).max(LINE)
    }

    /// `]]` and `[[`: the next or previous part of the page.
    fn step_part_of_page(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.test_run.is_some() {
            self.step_question(by, window, cx);
        } else if self.assignment_run.is_some() {
            self.step_part(by, cx);
        } else if matches!(self.page, Page::Study(_)) && self.session.is_none() {
            self.step_item(by, cx);
        } else {
            crate::vim_layer::say("This page has no parts to step through", window, cx);
        }
    }

    /// The targets Learn knows of that gpui's hitboxes don't show: links in
    /// its drawn text and the map's nodes, each only where a press reaches it.
    fn own_targets(&self, window: &Window, cx: &App) -> Vec<(Bounds<Pixels>, HintAction)> {
        let within = self.bounds.get();
        let mut targets = Vec::new();
        let drawn = self.drawn_docs.borrow();
        for (key, doc) in self.docs.borrow().iter() {
            if !drawn.contains(key) {
                continue;
            }
            let doc = doc.borrow();
            let Some(text) = doc.painted_bounds() else { continue };
            let text = text.dilate(px(4.));
            for link in doc.painted_links() {
                let at = link.center();
                // What a press there reaches first must be the text itself, not a popup over it.
                let reaches = window.hitboxes_reached(at).iter().any(|b| text.contains(&b.origin) && text.contains(&b.bottom_right()));
                if reaches && within.contains(&at) {
                    targets.push((link, HintAction::Click(at)));
                }
            }
        }
        if self.map_shown() {
            let graph = self.graph.read(cx);
            let stage = graph.stage_bounds();
            let near = |a: Bounds<Pixels>| (a.origin.x - stage.origin.x).abs() < px(2.) && (a.origin.y - stage.origin.y).abs() < px(2.) && (a.size.width - stage.size.width).abs() < px(2.) && (a.size.height - stage.size.height).abs() < px(2.);
            for (at, radius) in graph.node_points() {
                // Not under the floating bar or a card: a press there reaches the stage.
                let reaches = window.hitboxes_reached(at).into_iter().any(near);
                if reaches && within.contains(&at) {
                    let r = px(radius.max(6.));
                    targets.push((Bounds::new(point(at.x - r, at.y - r), size(r * 2., r * 2.)), HintAction::Click(at)));
                }
            }
        }
        targets
    }

    fn show_hints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let extra = self.own_targets(window, cx);
        self.hints = NativeHints::collect(window, self.bounds.get(), extra);
        if self.hints.is_none() {
            crate::vim_layer::say("Nothing to click here", window, cx);
        }
        cx.notify();
    }

    /// `gi`: the first text box in view.
    fn focus_first_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = NativeHints::collect(window, self.bounds.get(), Vec::new()).and_then(|h| {
            h.items.into_iter().find_map(|i| match i.action {
                HintAction::Focus(id) => Some(id),
                HintAction::Click(_) => None,
            })
        });
        match first {
            Some(id) => window.focus_id(id, cx),
            None => crate::vim_layer::say("No text box in view", window, cx),
        }
    }

    /// A key while hints show: they take every key; whether one showed.
    pub(super) fn hints_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(hints) = &mut self.hints else { return false };
        match hints.key(key) {
            HintKey::Narrowed => {}
            HintKey::Cancelled => self.hints = None,
            HintKey::Chosen(action) => {
                self.hints = None;
                // After this frame's key: the press lands on what was hinted.
                window.defer(cx, move |window, cx| crate::hints::activate(action, window, cx));
            }
        }
        cx.notify();
        true
    }

    /// The hints' labels, drawn over the pane.
    pub(super) fn render_hints(&self, cx: &App) -> Option<AnyElement> {
        self.hints.as_ref().map(|hints| hints.render(self.bounds.get(), cx))
    }

    /// The hints' labels and what each does, for verification runs.
    pub fn hints_for_test(&self) -> Option<Vec<(String, Bounds<Pixels>)>> {
        self.hints.as_ref().map(|h| h.items.iter().map(|i| (i.label.clone(), i.bounds)).collect())
    }

    pub(super) fn vim_listeners(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &Hints, window, cx| this.show_hints(window, cx)))
            .on_action(cx.listener(|this, _: &FocusText, window, cx| this.focus_first_text(window, cx)))
            .on_action(cx.listener(|this, _: &ScrollDown, window, cx| this.scroll_page(LINE, window, cx)))
            .on_action(cx.listener(|this, _: &ScrollUp, window, cx| this.scroll_page(-LINE, window, cx)))
            .on_action(cx.listener(|this, _: &HalfPageDown, window, cx| {
                let by = this.half_page();
                this.scroll_page(by, window, cx)
            }))
            .on_action(cx.listener(|this, _: &HalfPageUp, window, cx| {
                let by = this.half_page();
                this.scroll_page(-by, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ScrollToTop, window, cx| {
                if this.map_shown() {
                    this.graph.update(cx, |graph, cx| graph.fit(cx));
                } else {
                    this.scroll_page(-1e6, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ScrollToBottom, window, cx| this.scroll_page(1e6, window, cx)))
            .on_action(cx.listener(|this, _: &NextPart, window, cx| this.step_part_of_page(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPart, window, cx| this.step_part_of_page(-1, window, cx)))
            .on_action(cx.listener(|this, _: &PanLeft, _, cx| this.graph.update(cx, |graph, cx| graph.pan_by(PAN, 0., cx))))
            .on_action(cx.listener(|this, _: &PanRight, _, cx| this.graph.update(cx, |graph, cx| graph.pan_by(-PAN, 0., cx))))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.graph.update(cx, |graph, cx| graph.zoom_centre(ZOOM, cx))))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.graph.update(cx, |graph, cx| graph.zoom_centre(1. / ZOOM, cx))))
            .on_action(cx.listener(|this, _: &FitMap, _, cx| this.graph.update(cx, |graph, cx| graph.fit(cx))))
    }
}
