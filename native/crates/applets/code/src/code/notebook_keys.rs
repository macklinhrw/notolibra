//! A notebook's keys (November 3, 2026; docs/code.md → Notebook keys):
//! command mode and edit mode, as JupyterLab and VS Code have them, in
//! both of the app's keymaps.
//!
//! - **Command mode** is the notebook's own focus (`Notebook` without a
//!   `CodeEditor` or a field in the key context), with the active cell
//!   marked. Escape in a cell enters it (in Vim mode, Escape in the cell's
//!   normal mode with nothing pending: the app's "second Escape focuses the
//!   pane"); Enter (and `i` in Vim mode, in insert) edits the cell.
//! - **The keys** are registry actions (`keymap/defaults.rs`, group
//!   Notebooks): Jupyter's single letters in command mode, bound by gpui in
//!   regular mode and by the app's Vim layer in Vim mode, so they beat the
//!   layer's own `x` and stay out of every editor.
//! - **Cells a command acts on**: the selection, from its anchor (⇧J ⇧K,
//!   ⇧↑ ⇧↓) to the active cell (`ops::selected`).
//! - **Undo**: every change to the cells is a group on the notebook's
//!   timeline (`begin_group`), so `z` and ⌘Z undo a whole command.

use super::ops;
use super::*;

actions!(
    notebook,
    [
        EditCell,
        EditCellInsert,
        EnterCommandMode,
        SelectNext,
        SelectPrevious,
        SelectFirst,
        SelectLast,
        ExtendDown,
        ExtendUp,
        SelectAllCells,
        InsertAbove,
        InsertBelow,
        DeleteCells,
        UndoCells,
        RedoCells,
        CutCells,
        CopyCells,
        PasteBelow,
        PasteAbove,
        MoveCellsUp,
        MoveCellsDown,
        MakeCode,
        MakeMarkdown,
        MakeRaw,
        MergeCells,
        MergeAbove,
        MergeBelow,
        SplitCell,
        RunAll,
        RunAbove,
        RunBelow,
        InterruptKernel,
        RestartKernel,
        RestartRunAll,
        ToggleOutput,
        ToggleOutputScrolling,
        ToggleInput,
        ClearOutputs,
        ClearAllOutputs,
        ToggleAllOutputs,
        ChooseKernel
    ]
);

thread_local! {
    /// Cells cut or copied (`x`, `c`), for `v` and ⇧V in any notebook, as
    /// JupyterLab's clipboard is the app's.
    static CLIPBOARD: RefCell<Vec<Cell>> = const { RefCell::new(Vec::new()) };
}

/// How a merge picks its cells when one is selected.
#[derive(Clone, Copy)]
enum Merge {
    Selected,
    Above,
    Below,
}

impl NotebookView {
    pub(super) fn active_index(&self) -> Option<usize> {
        self.active.as_deref().and_then(|id| self.index_of(id))
    }

    /// The cells a command acts on (`ops::selected`).
    pub(super) fn selection(&self) -> std::ops::Range<usize> {
        let anchor = self.anchor.as_deref().and_then(|id| self.index_of(id));
        ops::selected(anchor, self.active_index().unwrap_or(0), self.notebook.cells.len())
    }

    fn selected_ids(&self) -> Vec<String> {
        self.notebook.cells[self.selection()].iter().map(|c| c.id.clone()).collect()
    }

    /// Command mode on the active cell: the notebook takes the keys. A
    /// Markdown cell being edited shows rendered again (VS Code's, and
    /// JupyterLab's on run).
    pub(super) fn enter_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active.clone()
            && self.notebook.cell(&id).is_some_and(|c| c.kind == CellKind::Markdown && !c.source.trim().is_empty())
        {
            self.editing.remove(&id);
        }
        self.command = true;
        self.reveal = self.active.clone();
        window.focus(&self.focus_handle, cx);
        self.status.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// The cell at `index` made active in command mode; `extend` keeps the
    /// selection's anchor (⇧J ⇧K), else it goes.
    fn select(&mut self, index: usize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.notebook.cells.get(index).map(|c| c.id.clone()) else { return };
        if extend {
            if self.anchor.is_none() {
                self.anchor = self.active.clone();
            }
        } else {
            self.anchor = None;
        }
        self.active = Some(id);
        self.enter_command(window, cx);
    }

    fn step(&mut self, delta: isize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.notebook.cells.len();
        if len == 0 {
            return;
        }
        let at = self.active_index().unwrap_or(0) as isize + delta;
        self.select(at.clamp(0, len as isize - 1) as usize, extend, window, cx);
    }

    /// Enter: the active cell's editor (a Markdown cell's source, an input
    /// that was hidden). `insert` is Vim's `i`.
    pub(super) fn edit_active(&mut self, insert: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else { return };
        self.anchor = None;
        if self.notebook.cell(&id).is_some_and(|c| c.kind == CellKind::Markdown) {
            self.editing.insert(id.clone());
        }
        if self.source_hidden(&id) {
            self.set_source_hidden(&id, false, cx);
        }
        self.focus_cell(&id, window, cx);
        if insert && let Some(view) = self.cell_view(&id) {
            view.editor.update(cx, |editor, cx| editor.vim_insert(window, cx));
        }
    }

    /// Vim's `j` or `k` past a cell's edge: the next or previous cell's
    /// editor, on its first or last line at the same column; a Markdown
    /// cell shown rendered is selected in command mode instead.
    pub(super) fn leave_cell(&mut self, from: &str, down: bool, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(from) else { return };
        let target = if down { index + 1 } else { index.wrapping_sub(1) };
        let Some(cell) = self.notebook.cells.get(target) else { return };
        let id = cell.id.clone();
        let rendered = cell.kind == CellKind::Markdown && !self.editing.contains(&id) && !cell.source.trim().is_empty();
        if rendered || self.source_hidden(&id) {
            self.select(target, false, window, cx);
            return;
        }
        let line = if down { 0 } else { cell.source.split('\n').count().saturating_sub(1) };
        self.anchor = None;
        self.focus_cell(&id, window, cx);
        if let Some(view) = self.cell_view(&id) {
            view.editor.update(cx, |editor, cx| editor.reveal_position(line, column, cx));
        }
    }

    // ---- changing the cells ----

    /// Cells put in at `at`, each an undo step (in the open group, if any).
    fn insert_cells_at(&mut self, at: usize, cells: Vec<Cell>, window: &mut Window, cx: &mut Context<Self>) -> Vec<String> {
        let mut ids = Vec::new();
        for (i, cell) in cells.into_iter().enumerate() {
            let at = (at + i).min(self.notebook.cells.len());
            let view = self.make_cell(&cell, window, cx);
            let id = cell.id.clone();
            self.notebook.cells.insert(at, cell);
            self.cells.insert(at, view);
            self.record(CellStep::Presence { index: at, id: id.clone(), held: None });
            ids.push(id);
        }
        self.lsp_cells_changed();
        self.schedule_write(cx);
        ids
    }

    /// The cell at `index` replaced by `cell` (a new editor on its text),
    /// undone as one step: a kind changed, cells merged, a split's rest.
    fn replace_cell(&mut self, index: usize, cell: Cell, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.notebook.cells.get(index).cloned() else { return };
        let view = self.make_cell(&cell, window, cx);
        self.markdown.borrow_mut().remove(&old.id);
        self.notebook.cells[index] = cell;
        let old_view = std::mem::replace(&mut self.cells[index], view);
        self.record(CellStep::Kind { index, held: (old, old_view) });
        self.lsp_cells_changed();
        self.schedule_write(cx);
    }

    /// The selected cells taken out (one undo group); the cell after them
    /// becomes active. The last cell leaves an empty one, as JupyterLab.
    fn remove_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection();
        if range.is_empty() {
            return;
        }
        self.begin_group();
        for index in range.clone().rev() {
            let cell = self.notebook.cells.remove(index);
            let view = self.cells.remove(index);
            self.record(CellStep::Presence { index, id: cell.id.clone(), held: Some((cell, view)) });
        }
        if self.notebook.cells.is_empty() {
            let cell = Cell::new(CellKind::Code, "");
            self.insert_cells_at(0, vec![cell], window, cx);
        }
        self.end_group();
        self.anchor = None;
        self.active = self.notebook.cells.get(range.start.min(self.notebook.cells.len() - 1)).map(|c| c.id.clone());
        self.lsp_cells_changed();
        self.schedule_write(cx);
    }

    fn copy_selected(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cells: Vec<Cell> = self.notebook.cells[self.selection()].to_vec();
        let count = cells.len();
        CLIPBOARD.with_borrow_mut(|clipboard| *clipboard = cells);
        if cut {
            self.remove_selected(window, cx);
        }
        let what = if count == 1 { "cell".to_owned() } else { format!("{count} cells") };
        cx.emit(CodePaneEvent::Notice(format!("{} the {what}.", if cut { "Cut" } else { "Copied" })));
    }

    fn paste(&mut self, above: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cells = CLIPBOARD.with_borrow(|clipboard| ops::pasted(clipboard));
        if cells.is_empty() {
            cx.emit(CodePaneEvent::Notice("No cells to paste: x or c cuts or copies cells first.".into()));
            return;
        }
        let range = self.selection();
        let at = if above { range.start } else { range.end.min(self.notebook.cells.len()) };
        self.begin_group();
        let ids = self.insert_cells_at(at, cells, window, cx);
        self.end_group();
        self.anchor = None;
        self.active = ids.last().cloned();
    }

    /// The selection moved a place up or down, together (VS Code's ⌥↑ ⌥↓).
    fn move_selected(&mut self, delta: isize, cx: &mut Context<Self>) {
        let range = self.selection();
        let Some(swaps) = ops::block_swaps(range, delta, self.notebook.cells.len()) else { return };
        let id = self.active.clone().unwrap_or_default();
        self.begin_group();
        for (a, b) in swaps {
            self.notebook.cells.swap(a, b);
            self.cells.swap(a, b);
            self.record(CellStep::Swap { a, b, id: id.clone() });
        }
        self.end_group();
        self.lsp_cells_changed();
        self.reveal = self.active.clone();
        self.schedule_write(cx);
    }

    fn kind_selected(&mut self, kind: CellKind, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_group();
        for index in self.selection() {
            if self.notebook.cells[index].kind != kind {
                let cell = ops::with_kind(&self.notebook.cells[index], kind.clone());
                self.replace_cell(index, cell, window, cx);
            }
        }
        self.end_group();
    }

    fn merge(&mut self, how: Merge, window: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.selection();
        let len = self.notebook.cells.len();
        if range.len() == 1 {
            range = match how {
                Merge::Above if range.start > 0 => range.start - 1..range.end,
                Merge::Below | Merge::Selected if range.end < len => range.start..range.end + 1,
                _ => return,
            };
        }
        let Some(merged) = ops::merge(&self.notebook.cells[range.clone()]) else { return };
        let id = merged.id.clone();
        self.begin_group();
        for index in (range.start + 1..range.end).rev() {
            let cell = self.notebook.cells.remove(index);
            let view = self.cells.remove(index);
            self.record(CellStep::Presence { index, id: cell.id.clone(), held: Some((cell, view)) });
        }
        self.replace_cell(range.start, merged, window, cx);
        self.end_group();
        self.anchor = None;
        self.active = Some(id);
    }

    /// ⌃⇧− in a cell: the text before the cursor becomes a cell above;
    /// this cell keeps the rest, its id and its outputs (JupyterLab's
    /// `splitCell`), and the cursor goes to its start.
    fn split_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.active_index() else { return };
        let Some(view) = self.cells.get(index) else { return };
        let at = view.editor.read(cx).primary().head;
        let source = view.document.read(cx).text().to_string();
        let (above, rest) = ops::split_source(&source, at);
        let mut kept = self.notebook.cells[index].clone();
        kept.source = rest;
        let mut first = Cell::new(kept.kind.clone(), &above);
        first.metadata = kept.metadata.clone();
        let id = kept.id.clone();
        self.begin_group();
        self.replace_cell(index, kept, window, cx);
        self.insert_cells_at(index, vec![first], window, cx);
        self.end_group();
        if self.notebook.cell(&id).is_some_and(|c| c.kind == CellKind::Markdown) {
            self.editing.insert(id.clone());
        }
        self.focus_cell(&id, window, cx);
        if let Some(view) = self.cell_view(&id) {
            view.editor.update(cx, |editor, cx| editor.reveal_position(0, 0, cx));
        }
    }

    // ---- outputs and inputs ----

    pub(super) fn source_hidden(&self, id: &str) -> bool {
        self.notebook.cell(id).is_some_and(|c| ops::jupyter_flag(&c.metadata, "source_hidden"))
    }

    pub(super) fn set_source_hidden(&mut self, id: &str, hidden: bool, cx: &mut Context<Self>) {
        if let Some(cell) = self.notebook.cell_mut(id) {
            ops::set_jupyter_flag(&mut cell.metadata, "source_hidden", hidden);
        }
        self.schedule_write(cx);
        cx.notify();
    }

    pub(super) fn output_scrolled(&self, id: &str) -> bool {
        self.notebook.cell(id).is_none_or(|c| ops::outputs_scrolled(&c.metadata))
    }

    pub(super) fn set_output_scrolled(&mut self, id: &str, scrolled: bool, cx: &mut Context<Self>) {
        if let Some(cell) = self.notebook.cell_mut(id) {
            cell.metadata.insert("scrolled".into(), Value::Bool(scrolled));
        }
        if scrolled && let Some(area) = self.out_scroll.borrow_mut().get_mut(id) {
            area.follow = ops::Follow::default();
            area.seen = 0;
        }
        self.schedule_write(cx);
        cx.notify();
    }

    fn code_selected(&self) -> Vec<String> {
        self.notebook.cells[self.selection()].iter().filter(|c| c.kind == CellKind::Code).map(|c| c.id.clone()).collect()
    }

    fn toggle_output(&mut self, cx: &mut Context<Self>) {
        let ids = self.code_selected();
        let Some(first) = ids.first() else { return };
        let hide = !self.outputs_hidden(first);
        for id in ids {
            self.set_outputs_hidden(&id, hide, cx);
        }
        cx.notify();
    }

    fn toggle_scrolling(&mut self, cx: &mut Context<Self>) {
        let ids = self.code_selected();
        let Some(first) = ids.first() else { return };
        let scrolled = !self.output_scrolled(first);
        for id in ids {
            self.set_output_scrolled(&id, scrolled, cx);
        }
    }

    fn toggle_input(&mut self, cx: &mut Context<Self>) {
        let ids = self.selected_ids();
        let Some(first) = ids.first() else { return };
        let hide = !self.source_hidden(first);
        for id in ids {
            self.set_source_hidden(&id, hide, cx);
        }
    }

    fn clear_selected_outputs(&mut self, cx: &mut Context<Self>) {
        for id in self.code_selected() {
            self.clear_cell_outputs(&id, cx);
        }
        cx.notify();
    }

    // ---- running ----

    /// ⌘↵ (`advance` false), ⇧↵ and ⌥↵ (`insert`): the selected cells run;
    /// ⇧↵ goes to the cell after them (a new one after the last), ⌥↵ adds
    /// one after them. Command mode stays command mode; a cell's keys go on
    /// to the next cell's editor.
    pub(super) fn run_selected(&mut self, advance: bool, insert: bool, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.in_command(window, cx);
        let range = self.selection();
        if range.is_empty() {
            return;
        }
        let ids: Vec<String> = self.notebook.cells[range.clone()].iter().map(|c| c.id.clone()).collect();
        for id in &ids {
            self.run(id, cx);
        }
        self.anchor = None;
        let last = range.end - 1;
        if insert || (advance && last + 1 >= self.notebook.cells.len()) {
            if command {
                self.begin_group();
                let new = self.insert_cells_at(last + 1, vec![Cell::new(CellKind::Code, "")], window, cx);
                self.end_group();
                self.active = new.first().cloned();
                self.enter_command(window, cx);
            } else {
                self.insert_cell(Some(last), CellKind::Code, window, cx);
            }
        } else if advance && let Some(next) = self.notebook.cells.get(last + 1).map(|c| c.id.clone()) {
            if command {
                self.active = Some(next);
                self.enter_command(window, cx);
            } else {
                self.show_cell(&next, window, cx);
            }
        } else if command {
            self.active = ids.last().cloned();
            self.enter_command(window, cx);
        }
        cx.notify();
    }

    /// `Space e n` in Vim mode: the kernels found, as a list to pick from.
    fn choose_kernel_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kernels) = self.kernels.clone().filter(|k| !k.is_empty()) else {
            cx.emit(CodePaneEvent::Notice("No Jupyter kernels found yet.".into()));
            return;
        };
        if !crate::vim_mode::enabled(cx) {
            cx.emit(CodePaneEvent::Notice("Choose the kernel from the toolbar’s kernel menu.".into()));
            return;
        }
        let names: Vec<String> = kernels.iter().map(|k| k.display_name.clone()).collect();
        let current = self.spec.as_ref().and_then(|s| kernels.iter().position(|k| k.name == s.name)).unwrap_or(0);
        let this = cx.entity().downgrade();
        let choose: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |name, _, cx| {
            let Some(spec) = kernels.iter().find(|k| k.display_name == name).cloned() else { return };
            let _ = this.update(cx, |view, cx| view.choose_kernel(spec, cx));
        });
        crate::vim_layer::open_list("Kernel", names, current, Some(choose), window, cx);
    }

    /// Whether the notebook (not a cell) has the keys: command mode. A cell
    /// whose editor has them becomes the active cell first (focus listeners
    /// only hear an active window's focus, and a command must act on the
    /// cell being typed in whatever happened before).
    fn in_command(&mut self, window: &Window, cx: &App) -> bool {
        if let Some(id) = self.cells.iter().find(|v| v.editor.read(cx).focus_handle(cx).is_focused(window)).map(|v| v.id.clone())
            && self.active.as_deref() != Some(id.as_str())
        {
            self.active = Some(id);
            self.anchor = None;
            self.command = false;
        }
        self.focus_handle.is_focused(window)
    }

    /// The notebook's key handlers, on its root (so the Commands palette
    /// lists them from a cell and from command mode alike).
    pub(super) fn key_handlers(&self, root: Div, cx: &mut Context<Self>) -> Div {
        // A command that ends in command mode when it began there.
        fn stay(this: &mut NotebookView, command: bool, window: &mut Window, cx: &mut Context<NotebookView>) {
            if command {
                this.enter_command(window, cx);
            }
            cx.notify();
        }
        // A command that replaced or added cells from inside a cell (the
        // palette, the cell's menu): the active cell's editor takes the keys.
        fn finish(this: &mut NotebookView, command: bool, window: &mut Window, cx: &mut Context<NotebookView>) {
            if command {
                this.enter_command(window, cx);
            } else if let Some(id) = this.active.clone() {
                if this.notebook.cell(&id).is_some_and(|c| c.kind == CellKind::Markdown) {
                    this.editing.insert(id.clone());
                }
                this.focus_cell(&id, window, cx);
            }
            cx.notify();
        }
        root.on_action(cx.listener(|this, _: &EditCell, window, cx| this.edit_active(false, window, cx)))
            .on_action(cx.listener(|this, _: &EditCellInsert, window, cx| this.edit_active(true, window, cx)))
            .on_action(cx.listener(|this, _: &EnterCommandMode, window, cx| {
                this.anchor = None;
                this.enter_command(window, cx);
            }))
            // Escape a cell's editor had no use for (its popups, find bar
            // and extra cursors take it first): command mode.
            .on_action(cx.listener(|this, _: &super::super::editor::SingleCursor, window, cx| {
                if this.in_command(window, cx) {
                    if this.anchor.take().is_some() {
                        cx.notify();
                    }
                    return;
                }
                this.enter_command(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| {
                let n = crate::vim_layer::take_count(cx).unwrap_or(1) as isize;
                this.step(n, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectPrevious, window, cx| {
                let n = crate::vim_layer::take_count(cx).unwrap_or(1) as isize;
                this.step(-n, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExtendDown, window, cx| this.step(1, true, window, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, window, cx| this.step(-1, true, window, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, window, cx| {
                let at = crate::vim_layer::take_count(cx).map_or(0, |n| n.saturating_sub(1));
                this.select(at, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectLast, window, cx| {
                let last = this.notebook.cells.len().saturating_sub(1);
                let at = crate::vim_layer::take_count(cx).map_or(last, |n| n.saturating_sub(1).min(last));
                this.select(at, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectAllCells, window, cx| {
                let last = this.notebook.cells.len().saturating_sub(1);
                this.active = this.notebook.cells.first().map(|c| c.id.clone());
                this.select(last, true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertAbove, window, cx| {
                let command = this.in_command(window, cx);
                let at = this.selection().start;
                this.begin_group();
                let ids = this.insert_cells_at(at, vec![Cell::new(CellKind::Code, "")], window, cx);
                this.end_group();
                this.anchor = None;
                this.active = ids.first().cloned();
                if command {
                    stay(this, true, window, cx)
                } else if let Some(id) = ids.first() {
                    this.focus_cell(&id.clone(), window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &InsertBelow, window, cx| {
                let command = this.in_command(window, cx);
                let at = this.selection().end;
                this.begin_group();
                let ids = this.insert_cells_at(at, vec![Cell::new(CellKind::Code, "")], window, cx);
                this.end_group();
                this.anchor = None;
                this.active = ids.first().cloned();
                if command {
                    stay(this, true, window, cx)
                } else if let Some(id) = ids.first() {
                    this.focus_cell(&id.clone(), window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteCells, window, cx| {
                let command = this.in_command(window, cx);
                this.remove_selected(window, cx);
                if command {
                    stay(this, true, window, cx)
                } else if let Some(id) = this.active.clone() {
                    this.show_cell(&id, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &UndoCells, window, cx| {
                let command = this.in_command(window, cx);
                this.anchor = None;
                this.undo_step(false, window, cx);
                stay(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RedoCells, window, cx| {
                let command = this.in_command(window, cx);
                this.anchor = None;
                this.undo_step(true, window, cx);
                stay(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CutCells, window, cx| {
                let command = this.in_command(window, cx);
                this.copy_selected(true, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyCells, window, cx| this.copy_selected(false, window, cx)))
            .on_action(cx.listener(|this, _: &PasteBelow, window, cx| {
                let command = this.in_command(window, cx);
                this.paste(false, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PasteAbove, window, cx| {
                let command = this.in_command(window, cx);
                this.paste(true, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveCellsUp, window, cx| {
                let command = this.in_command(window, cx);
                this.move_selected(-1, cx);
                stay(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveCellsDown, window, cx| {
                let command = this.in_command(window, cx);
                this.move_selected(1, cx);
                stay(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MakeCode, window, cx| {
                let command = this.in_command(window, cx);
                this.kind_selected(CellKind::Code, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MakeMarkdown, window, cx| {
                let command = this.in_command(window, cx);
                this.kind_selected(CellKind::Markdown, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MakeRaw, window, cx| {
                let command = this.in_command(window, cx);
                this.kind_selected(CellKind::Raw, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MergeCells, window, cx| {
                let command = this.in_command(window, cx);
                this.merge(Merge::Selected, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MergeAbove, window, cx| {
                let command = this.in_command(window, cx);
                this.merge(Merge::Above, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MergeBelow, window, cx| {
                let command = this.in_command(window, cx);
                this.merge(Merge::Below, window, cx);
                finish(this, command, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitCell, window, cx| {
                if this.in_command(window, cx) {
                    cx.emit(CodePaneEvent::Notice("Split a cell from inside it: ⌃⇧− splits at the cursor.".into()));
                } else {
                    this.split_active(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RunAll, _, cx| this.run_all(cx)))
            .on_action(cx.listener(|this, _: &RunAbove, _, cx| {
                let at = this.selection().start;
                this.run_range(0, at, cx);
            }))
            .on_action(cx.listener(|this, _: &RunBelow, _, cx| {
                let (at, len) = (this.selection().start, this.notebook.cells.len());
                this.run_range(at, len, cx);
            }))
            .on_action(cx.listener(|this, _: &InterruptKernel, _, _| this.interrupt()))
            .on_action(cx.listener(|this, _: &RestartKernel, _, cx| this.restart(false, cx)))
            .on_action(cx.listener(|this, _: &RestartRunAll, _, cx| this.restart(true, cx)))
            .on_action(cx.listener(|this, _: &ToggleOutput, _, cx| this.toggle_output(cx)))
            .on_action(cx.listener(|this, _: &ToggleOutputScrolling, _, cx| this.toggle_scrolling(cx)))
            .on_action(cx.listener(|this, _: &ToggleInput, window, cx| {
                let command = this.in_command(window, cx);
                this.toggle_input(cx);
                // A hidden input can't keep the keys.
                if !command && this.active.as_deref().is_some_and(|id| this.source_hidden(id)) {
                    this.enter_command(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ClearOutputs, _, cx| this.clear_selected_outputs(cx)))
            .on_action(cx.listener(|this, _: &ClearAllOutputs, _, cx| {
                this.clear_outputs(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleAllOutputs, _, cx| {
                let hide =
                    this.notebook.cells.iter().any(|c| c.kind == CellKind::Code && !c.outputs.is_empty() && !this.outputs_hidden(&c.id));
                this.set_all_outputs_hidden(hide, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ChooseKernel, window, cx| this.choose_kernel_list(window, cx)))
    }

    /// For verification runs: the active cell, the selection, whether the
    /// notebook is in command mode, and the cells' kinds and sources.
    pub fn keys_state_for_test(&self, window: &Window) -> (Option<usize>, std::ops::Range<usize>, bool) {
        (self.active_index(), self.selection(), self.focus_handle.is_focused(window))
    }

    /// For verification runs: a cell's output area (following, how far it
    /// is scrolled, how far it can scroll, and where it is).
    pub fn output_scroll_for_test(&self, index: usize) -> Option<(bool, f32, f32, Bounds<Pixels>)> {
        let id = &self.notebook.cells.get(index)?.id;
        let areas = self.out_scroll.borrow();
        let area = areas.get(id)?;
        Some((area.follow.following, -f32::from(area.handle.offset().y), f32::from(area.handle.max_offset().y), area.handle.bounds()))
    }

    /// How far the cell list is scrolled, and whether the cell at `index`'s
    /// output area takes the wheel (clicked into).
    pub fn list_scroll_for_test(&self, index: usize) -> (f32, bool) {
        let engaged = self.notebook.cells.get(index).is_some_and(|c| self.out_engaged.as_deref() == Some(c.id.as_str()));
        (-f32::from(self.scroll.offset().y), engaged)
    }
}

/// The notebook's footer: its mode (COMMAND or EDIT, a cell's Vim mode in
/// Vim mode) with the keys pending, which cell is active and how many are
/// selected. Its own view, so a cell's cursor moving redraws only it.
pub struct NotebookStatus {
    pub(super) notebook: WeakEntity<NotebookView>,
}

impl Render for NotebookStatus {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let bar = div()
            .flex()
            .flex_none()
            .gap(px(12.))
            .items_center()
            .h(px(24.))
            .px(px(12.))
            .border_t_1()
            .border_color(c.border)
            .bg(c.surface_sunken)
            .text_color(c.muted_foreground)
            .text_size(px(11.5))
            .whitespace_nowrap()
            .overflow_hidden();
        let Some(notebook) = self.notebook.upgrade() else { return bar };
        let view = notebook.read(cx);
        let command = view.focus_handle.is_focused(window);
        let editor = view.cells.iter().find(|v| v.editor.read(cx).focus_handle(cx).is_focused(window)).map(|v| v.editor.clone());
        let in_cell = editor.is_some();
        let (badge, pending) = if in_cell && let Some((badge, pending)) = editor.as_ref().and_then(|e| e.read(cx).vim_badge()) {
            (badge, pending)
        } else if in_cell {
            (::ui::Badge::new("EDIT").tone(::ui::Tone::Accent), String::new())
        } else {
            (::ui::Badge::new("COMMAND").tone(::ui::Tone::Neutral), String::new())
        };
        let len = view.notebook.cells.len();
        let range = view.selection();
        let position = match view.active_index() {
            Some(i) => format!("Cell {} of {len}", i + 1),
            None => format!("{len} cells"),
        };
        let hint = if command {
            "↵ edit · j k move · a b add · d d delete · ? keys"
        } else if in_cell {
            "Esc command mode · ⇧↵ run and next"
        } else {
            ""
        };
        bar.child(div().flex().items_center().gap(px(6.)).child(badge).child(div().font_family(::ui::MONO).child(pending)))
            .child(position)
            .when(range.len() > 1, |bar| bar.child(format!("{} selected", range.len())))
            .child(div().ml_auto().child(hint))
    }
}
