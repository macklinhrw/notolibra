//! A note view's place, kept while its tab is unloaded
//! (`crate::workspace::lifecycle`): scroll, selection and collapsed folds.
//! A child module of `view`, so it reaches the view's state without
//! widening it.

use super::*;

impl NoteEditor {
    /// The scroll offset, the main selection (anchor, head) and the
    /// collapsed folds' anchors.
    pub fn view_state(&self) -> (Pixels, u32, u32, Vec<usize>) {
        let sel = self.model.main_selection();
        (self.scroll_y, sel.anchor, sel.head, self.folds.collapsed().to_vec())
    }

    /// Puts the view back where [`Self::view_state`] found it, for a note
    /// whose text is unchanged. The scroll is kept as is (no reveal of the
    /// caret); the next layout clamps it.
    pub fn restore_view_state(&mut self, scroll: Pixels, anchor: u32, head: u32, collapsed: &[usize], cx: &mut Context<Self>) {
        self.settle_applied();
        let len = self.model.text().len() as u32;
        for &fold in collapsed {
            if self.folds.region(fold).is_some() && !self.folds.is_collapsed(fold) {
                self.folds.toggle(fold, &[]);
            }
        }
        if anchor <= len && head <= len {
            self.model.set_selection(Sel { anchor, head });
            self.settle_applied();
        }
        self.decorated = None;
        self.autoscroll = false;
        self.scroll_y = scroll;
        cx.notify();
    }
}
