//! Learn by keyboard in Vim mode (docs/keymaps.md → Learn): every control
//! by its hint, the page's scroll, and steps through a page's parts.
//!
//! - `f` labels everything in the pane a click would reach, as Vimium
//!   labels a page's links: buttons, rows, tabs, chips, choices, links in
//!   text, the map's nodes, and the text boxes (which take the focus,
//!   their caret where it was). Typing a label clicks it
//!   (`app_core::hints::NativeHints`, from gpui-fast's hinted hitboxes).
//! - `gi` focuses the first text box in view (Vimium's).
//! - `j` `k` (⌃E ⌃Y) scroll the page, ⌃D ⌃U half of it, smoothly
//!   (`app_core::key_scroll`), `gg` `G` to its ends: the wheel's scroll,
//!   sent to the page's middle without moving the pointer, frame by frame.
//!   On the map they pan, with `h` `l`, as smoothly; `+` `=` `zi` zoom in,
//!   `-` `zo` out, `0` `z0` (and `gg`) fit it, as the Vault graph's keys.
//! - `]]` `[[` (and `n` `N`) step through what the page has parts of: a
//!   test's questions, a study step's items, an assignment's parts.
//! - Tab ⇧Tab move between the page's text boxes (a test question's
//!   answer, then its thinking), from the page and from a box's normal
//!   mode, and `i` goes to the first, each in insert mode. ⌘↵ is the
//!   forward button (Next, Finish) from anywhere in a test, boxes too.
//!
//! Learn reads its own letters (`vim_layer::table::OWN_KEY_VIEWS`), so these
//! avoid them: a test's digits and `d`, a study step's `d` `b` `p` `q`, a
//! skill page's `s` `q` `t`, an assignment's `r` `o` `t` `h`, a review's
//! digits. They are registry entries (`keymap/defaults.rs`), so which-key,
//! `Space h` and Settings → Hotkeys list them.

use super::pane::{LearnPane, Page};
use crate::hints::{HintAction, HintKey, NativeHints};
use app_core::key_scroll::{self, KeyScroll, KeyScrolled};
use gpui_kit::*;

actions!(
    learn_vim,
    [
        Hints,
        FocusText,
        NextField,
        PreviousField,
        TypeAnswer,
        Next,
        ScrollDown,
        ScrollUp,
        HalfPageDown,
        HalfPageUp,
        ScrollToTop,
        ScrollToBottom,
        NextPart,
        PreviousPart,
        PanLeft,
        PanRight,
        ZoomIn,
        ZoomOut,
        FitMap
    ]
);

/// A text box Tab and `i` move to: by its handle (a test's boxes), or
/// by the focus id its hint found.
enum TextBox {
    Handle(FocusHandle),
    Id(FocusId),
}

impl TextBox {
    fn is_focused(&self, window: &Window) -> bool {
        match self {
            TextBox::Handle(h) => h.is_focused(window),
            TextBox::Id(id) => id.is_focused(window),
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            TextBox::Handle(h) => window.focus(h, cx),
            TextBox::Id(id) => window.focus_id(*id, cx),
        }
    }
}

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

    /// A scroll key's distance (px, +x right, +y down): the page scrolls,
    /// or the map pans, smoothly.
    fn scroll_page(&mut self, dx: f32, dy: f32, window: &mut Window, cx: &mut Context<Self>) {
        key_scroll::scroll(self, point(px(dx), px(dy)), window, cx);
    }

    /// `gg` `G`: the page's ends, at once.
    fn jump_page(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.key_scroll.stop();
        if self.map_shown() {
            if !down {
                self.graph.update(cx, |graph, cx| graph.fit(cx));
            }
            return;
        }
        let dy = if down { 1e6 } else { -1e6 };
        self.scroll_view(point(px(0.), px(dy)), window, cx);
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
        } else if matches!(self.page, Page::Skill(_)) && self.session.is_none() {
            self.step_item(by, cx);
        } else {
            crate::vim_layer::say("This page has no parts to step through", window, cx);
        }
    }

    /// The page's text boxes in order, for Tab and `i`: a test question's
    /// answer (or code) then its thinking; elsewhere the boxes in view, top
    /// to bottom.
    fn text_boxes(&self, window: &mut Window, cx: &App) -> Vec<TextBox> {
        if let Some(run) = &self.test_run
            && run.grades.is_none()
            && !run.results
            && let Some(answer) = run.answers.get(run.index)
        {
            let mut boxes: Vec<_> = answer.written.iter().map(|e| TextBox::Handle(e.read(cx).focus_handle(cx))).collect();
            boxes.extend(answer.code.iter().map(|c| TextBox::Handle(c.editor.read(cx).focus_handle(cx))));
            boxes.push(TextBox::Handle(answer.thoughts.read(cx).focus_handle(cx)));
            return boxes;
        }
        let Some(hints) = NativeHints::collect(window, self.bounds.get(), Vec::new()) else { return Vec::new() };
        let mut found: Vec<(Bounds<Pixels>, FocusId)> = hints
            .items
            .into_iter()
            .filter_map(|i| match i.action {
                HintAction::Focus(id) => Some((i.bounds, id)),
                HintAction::Click(_) => None,
            })
            .collect();
        found.sort_by(|a, b| {
            f32::from(a.0.origin.y).total_cmp(&f32::from(b.0.origin.y)).then(f32::from(a.0.origin.x).total_cmp(&f32::from(b.0.origin.x)))
        });
        found.into_iter().map(|(_, id)| TextBox::Id(id)).collect()
    }

    /// Every note box Learn's pages hold (a test's, an assignment's, a
    /// study step's), to find the one a focus target is.
    fn note_boxes(&self) -> Vec<Entity<crate::editor::NoteEditor>> {
        let mut all = Vec::new();
        if let Some(run) = &self.test_run {
            for a in &run.answers {
                all.push(a.thoughts.clone());
                all.extend(a.written.clone());
            }
            all.extend(run.disputing.as_ref().map(|(_, e)| e.clone()));
        }
        if let Some(run) = &self.assignment_run {
            all.extend(run.stuck.iter().map(|(_, e)| e.clone()));
            all.extend(run.disputing.as_ref().map(|(_, e)| e.clone()));
            all.extend(run.critique.clone());
        }
        if let Some(run) = &self.study {
            all.extend(run.before.iter().map(|(_, e, _)| e.clone()));
        }
        all
    }

    /// Tab (`by` 1) and ⇧Tab (-1): the next or previous text box, round
    /// from the last to the first; from the page, the first or the last.
    fn step_field(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let boxes = self.text_boxes(window, cx);
        if boxes.is_empty() {
            crate::vim_layer::say("No text box here", window, cx);
            return;
        }
        let n = boxes.len() as isize;
        let at = boxes.iter().position(|b| b.is_focused(window));
        let next = match at {
            Some(i) => (i as isize + by).rem_euclid(n),
            None if by > 0 => 0,
            None => n - 1,
        };
        self.type_in(&boxes[next as usize], window, cx);
    }

    /// `i`: the first text box (a test's answer), to type in.
    fn type_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.text_boxes(window, cx).first() {
            Some(first) => self.type_in(first, window, cx),
            None => crate::vim_layer::say("No text box here", window, cx),
        }
    }

    /// Focuses a box, a note box in insert mode (Vim mode's: as a field
    /// focused to type in).
    fn type_in(&mut self, target: &TextBox, window: &mut Window, cx: &mut Context<Self>) {
        target.focus(window, cx);
        if let Some(editor) = self.note_boxes().into_iter().find(|e| e.read(cx).focus_handle(cx).is_focused(window)) {
            editor.update(cx, |e, cx| e.vim_enter_insert(cx));
        }
        cx.notify();
    }

    /// ⌘↵: the forward button. A test's Next, Finish or Results; elsewhere
    /// the next part.
    fn forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.test_run.is_some() {
            let typing = self.test_editor_focused(window, cx);
            let at = self.test_run.as_ref().map(|r| r.index);
            self.test_forward(window, cx);
            // Typing, on to the next question: into its answer box, if it has one.
            let moved = self.test_run.as_ref().map(|r| r.index) != at;
            let written = self.test_run.as_ref().is_some_and(|r| r.answers.get(r.index).is_some_and(|a| a.written.is_some()));
            if typing
                && moved
                && written
                && let Some(first) = self.text_boxes(window, cx).into_iter().next()
            {
                self.type_in(&first, window, cx);
            }
        } else {
            self.step_part_of_page(1, window, cx);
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
            let near = |a: Bounds<Pixels>| {
                (a.origin.x - stage.origin.x).abs() < px(2.)
                    && (a.origin.y - stage.origin.y).abs() < px(2.)
                    && (a.size.width - stage.size.width).abs() < px(2.)
                    && (a.size.height - stage.size.height).abs() < px(2.)
            };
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
            .on_action(cx.listener(|this, _: &NextField, window, cx| this.step_field(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousField, window, cx| this.step_field(-1, window, cx)))
            .on_action(cx.listener(|this, _: &TypeAnswer, window, cx| this.type_answer(window, cx)))
            .on_action(cx.listener(|this, _: &Next, window, cx| this.forward(window, cx)))
            .on_action(cx.listener(|this, _: &ScrollDown, window, cx| this.scroll_page(0., LINE, window, cx)))
            .on_action(cx.listener(|this, _: &ScrollUp, window, cx| this.scroll_page(0., -LINE, window, cx)))
            .on_action(cx.listener(|this, _: &HalfPageDown, window, cx| {
                let by = this.half_page();
                this.scroll_page(0., by, window, cx)
            }))
            .on_action(cx.listener(|this, _: &HalfPageUp, window, cx| {
                let by = this.half_page();
                this.scroll_page(0., -by, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ScrollToTop, window, cx| this.jump_page(false, window, cx)))
            .on_action(cx.listener(|this, _: &ScrollToBottom, window, cx| this.jump_page(true, window, cx)))
            .on_action(cx.listener(|this, _: &NextPart, window, cx| this.step_part_of_page(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPart, window, cx| this.step_part_of_page(-1, window, cx)))
            .on_action(cx.listener(|this, _: &PanLeft, window, cx| this.scroll_page(-PAN, 0., window, cx)))
            .on_action(cx.listener(|this, _: &PanRight, window, cx| this.scroll_page(PAN, 0., window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.graph.update(cx, |graph, cx| graph.zoom_centre(ZOOM, cx))))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.graph.update(cx, |graph, cx| graph.zoom_centre(1. / ZOOM, cx))))
            .on_action(cx.listener(|this, _: &FitMap, _, cx| this.graph.update(cx, |graph, cx| graph.fit(cx))))
    }
}

impl KeyScrolled for LearnPane {
    fn key_scroll(&mut self) -> &mut KeyScroll {
        &mut self.key_scroll
    }

    /// The map pans (its view the other way); the page takes the wheel's
    /// scroll, so whichever list or column is under its middle scrolls.
    fn scroll_view(&mut self, delta: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Point<Pixels> {
        if self.map_shown() {
            let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
            self.graph.update(cx, |graph, cx| graph.pan_by(-dx, -dy, cx));
            return delta;
        }
        // After this action or frame: the page's own wheel listeners may update this pane.
        let at = self.page_middle();
        window.defer(cx, move |window, cx| crate::hints::scroll(at, delta, window, cx));
        delta
    }
}
