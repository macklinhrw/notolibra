//! Showing a link's fragment (`[[Note#Heading]]`, `[[Note#^id]]`) as
//! `NoteDocument` and `MarkdownEditor` do for a `location`: the target from
//! `anchorPosition` (`note_model::anchors`), the caret at its start, bullet
//! focus left and folds hiding it opened (not in Markdown source), and the
//! view scrolled at once, in the frame that first draws it, with no
//! animation and without taking focus. Live preview and Markdown source
//! centre the caret's line (`scrollIntoView(position, { y: 'center',
//! yMargin: 20 })`); Reading view centres the heading or block, or puts it
//! 20px from the top when taller than the view. Nothing is highlighted.
//! A child module of `view`, so it reaches the view's state without
//! widening it.

use super::*;

/// A position to show once laid out: at the top of the view (a mention's
/// offset, the Outline's jump) or centred (a link's fragment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Navigation {
    pub pos: u32,
    /// Where the target ends (Reading view centres the whole block).
    pub end: u32,
    pub center: bool,
}

impl Navigation {
    pub fn top(pos: u32) -> Self {
        Navigation { pos, end: pos, center: false }
    }
}

impl NoteEditor {
    /// Shows `fragment` in the editor's text, as a followed link does.
    /// Returns whether it was found; when it isn't, nothing moves.
    pub fn navigate_to_fragment(&mut self, fragment: &str, cx: &mut Context<Self>) -> bool {
        let Some(range) = note_model::anchors::anchor(self.model.text(), self.model.tree(), fragment) else {
            return false;
        };
        let (pos, end) = (range.start as u32, range.end as u32);
        if self.mode != ViewMode::Source {
            if self.focus.target().is_some() {
                self.focus = Default::default();
            }
            use note_model::folding::{FoldEffect, FoldTransaction};
            self.folds.update(&FoldTransaction { doc: None, effects: &[FoldEffect::RevealPosition(pos as usize)], selection: None });
        }
        self.model.set_selection(Sel::caret(pos));
        self.model.take_applied();
        self.decorated = None;
        self.navigate = Some(Navigation { pos, end, center: true });
        self.selection_changed(cx);
        self.autoscroll = false;
        cx.notify();
        true
    }

    /// The scroll offset that shows `navigation`, from the lines laid out
    /// for `viewport` (the view's height); `None` if its line isn't laid out.
    pub(super) fn navigation_scroll(&self, navigation: Navigation, viewport: Pixels) -> Option<Pixels> {
        let (caret, height) = self.caret_rect(navigation.pos)?;
        let offset = px(self.column().2) + self.header_height();
        let top = caret.y + offset;
        if !navigation.center {
            return Some(top - px(20.));
        }
        if self.mode == ViewMode::Reading {
            // The element holding the position: its top to the end of its
            // last line (`Math.max(20, (clientHeight - rect.height) / 2)`).
            let bottom = self
                .caret_rect(navigation.end.max(navigation.pos))
                .map_or(top + height, |(end, end_height)| end.y + offset + end_height);
            let inset = ((viewport - (bottom - top)) / 2.).max(px(20.));
            return Some(top - inset);
        }
        // CodeMirror's `y: 'center'`: the caret's box centred when it fits,
        // else its top `yMargin` (20px) from the view's.
        Some(if height <= viewport { top + height / 2. - viewport / 2. } else { top - px(20.) })
    }
}

impl NoteEditor {
    /// The view's bounds in the window as last laid out, and the caret's
    /// height at `pos`, for verification runs.
    pub fn viewport_for_test(&self, pos: u32) -> (Bounds<Pixels>, Option<Pixels>) {
        (self.bounds, self.caret_rect(pos).map(|(_, height)| height))
    }

    /// Whether the fold labelled `label` is collapsed, for verification runs.
    pub fn collapsed_for_test(&self, label: &str) -> Option<bool> {
        let region = self.folds.regions().iter().find(|region| region.label == label)?;
        Some(self.folds.is_collapsed(region.anchor))
    }
}
