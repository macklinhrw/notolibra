//! What commands need from the view: layout-dependent motion, atomic
//! (hidden) ranges, and the live editor's focus and folding state. The gpui
//! element implements [`ViewHooks`]; tests use [`NoView`], which treats every
//! logical line as one visual line and has no hidden ranges.

use crate::selection::SelectionRange;
use crate::state::EditorState;

/// Layout queries, standing in for the `EditorView` methods CodeMirror's
/// commands call.
pub trait ViewHooks {
    /// Moves `pos` out of any atomic range (hidden live-preview syntax,
    /// widgets) that strictly contains it: to its end when `forward`, else
    /// its start. Like `skipAtomicRanges` and `deleteBy`'s `skipAtomic`.
    fn skip_atomic(&self, _state: &EditorState, pos: usize, _forward: bool) -> usize {
        pos
    }

    /// `view.moveToLineBoundary(range, forward, includeWrap)`: the start or
    /// end of the visual line at `pos` (when `include_wrap`) or of the
    /// logical line. `None` means "use the logical line".
    fn line_boundary(
        &self,
        _state: &EditorState,
        _pos: usize,
        _forward: bool,
        _include_wrap: bool,
    ) -> Option<usize> {
        None
    }

    /// `view.moveVertically(range, forward)` (or by a page): the cursor one
    /// visual line (page) up or down, keeping the goal column. `None` falls
    /// back to logical lines and grapheme columns.
    fn move_vertically(
        &self,
        _state: &EditorState,
        _range: SelectionRange,
        _forward: bool,
        _by_page: bool,
    ) -> Option<SelectionRange> {
        None
    }
}

/// No layout: logical lines, no atomic ranges.
pub struct NoView;

impl ViewHooks for NoView {}

/// The bullet-focus target (`focus.ts` `FocusTarget`): the focused item's
/// marker position and the end of its subtree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusTarget {
    pub anchor: usize,
    pub to: usize,
}

/// A collapsed fold (`folding.ts` region whose anchor is collapsed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldRegion {
    /// The heading start or list item's marker that names the fold.
    pub anchor: usize,
    pub from: usize,
    pub to: usize,
}

/// Everything a command may consult besides the state.
#[derive(Clone, Copy)]
pub struct CommandContext<'a> {
    pub view: &'a dyn ViewHooks,
    /// Bullet focus, when the editor is focused on one item (hook for
    /// `focusState`; list commands emit [`crate::Effect::ClearFocus`]).
    pub focus: Option<FocusTarget>,
    /// Collapsed folds (hook for `foldingState`).
    pub collapsed_folds: &'a [FoldRegion],
}

impl Default for CommandContext<'_> {
    fn default() -> Self {
        CommandContext {
            view: &NoView,
            focus: None,
            collapsed_folds: &[],
        }
    }
}

impl<'a> CommandContext<'a> {
    pub fn with_view(view: &'a dyn ViewHooks) -> Self {
        CommandContext {
            view,
            ..CommandContext::default()
        }
    }
}
