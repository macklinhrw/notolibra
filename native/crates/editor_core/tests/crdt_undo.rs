//! An editor whose document is a text CRDT (`text_crdt::FileText`, as the
//! note and code views hold it) undoes through the CRDT's own undo: its
//! history names the changes it recorded, and undoing an event flips the
//! ops those changes made (docs/note-merging.md, Native app → Undo and
//! naming). Grouping and selections stay the history's.

use editor_core::state::{Config, EditorState, Transaction};
use editor_core::{ChangeSpec, HistoryStep, redo, undo};
use text_crdt::{Edit, FileText, Patch};

/// A view: its editor state over the shared draft.
struct View {
    state: EditorState,
}

impl View {
    fn new(file: &FileText) -> View {
        View { state: EditorState::new(file.text(), Config::default()) }
    }

    fn text(&self) -> String {
        self.state.doc().text().to_owned()
    }

    /// Applies a transaction and hands it to the draft as the panes do.
    fn dispatch(&mut self, file: &mut FileText, tr: Transaction) {
        let applied = self.state.apply(tr);
        let mut edits = Vec::new();
        applied.changes.iter_changes(|_, start, end, _, _, text| edits.push(Edit { start, end, text: text.to_owned() }), false);
        let flipped = match &applied.history_step {
            HistoryStep::Recorded(serial) => {
                file.edit_step(&edits, *serial);
                false
            }
            HistoryStep::Undo(steps) => file.undo_steps(steps, true).is_some(),
            HistoryStep::Redo(steps) => file.undo_steps(steps, false).is_some(),
            HistoryStep::None => {
                file.edit(&edits);
                false
            }
        };
        // The CRDT is the truth: a flip that came out differently from the
        // editor's own inverse is taken outside the history.
        if flipped && self.text() != file.text() {
            let patches: Vec<Patch> = text_crdt::diff_text(&self.text(), file.text(), Default::default())
                .into_iter()
                .map(|e| Patch { start: e.start, end: e.end, text: e.text })
                .collect();
            self.external(&patches);
        }
    }

    fn type_at(&mut self, file: &mut FileText, at: usize, text: &str) {
        let changes = self.state.changes([ChangeSpec::insert(at, text)]);
        let tr = Transaction::new(changes).with_cursor(at + text.len()).user_event("input.type");
        self.dispatch(file, tr);
    }

    fn delete(&mut self, file: &mut FileText, from: usize, to: usize) {
        let changes = self.state.changes([ChangeSpec::replace(from, to, "")]);
        let tr = Transaction::new(changes).with_cursor(from).user_event("delete.selection");
        self.dispatch(file, tr);
    }

    fn undo(&mut self, file: &mut FileText) {
        let tr = undo(&self.state).expect("something to undo");
        self.dispatch(file, tr);
    }

    fn redo(&mut self, file: &mut FileText) {
        let tr = redo(&self.state).expect("something to redo");
        self.dispatch(file, tr);
    }

    /// Changes from elsewhere (the disk, another view), outside the history.
    fn external(&mut self, patches: &[Patch]) {
        for patch in patches {
            let changes = self.state.changes([ChangeSpec::replace(patch.start, patch.end, patch.text.clone())]);
            self.state.apply(Transaction::new(changes).add_to_history(false).unfiltered());
        }
    }
}

#[test]
fn undo_and_redo_flip_the_views_own_ops_around_a_disk_change() {
    let mut file = FileText::new(7, "alpha beta gamma\n");
    let mut view = View::new(&file);
    view.type_at(&mut file, 16, " delta");
    view.delete(&mut file, 6, 11);
    assert_eq!(file.text(), "alpha gamma delta\n");
    view.undo(&mut file);
    assert_eq!(view.text(), "alpha beta gamma delta\n");
    assert_eq!(file.text(), view.text());
    // The file's "beta" became "BETA" meanwhile: it lands on the restored word.
    let change = file.ingest("alpha BETA gamma\n");
    view.external(&change.patches);
    assert_eq!(file.text(), "alpha BETA gamma delta\n");
    assert_eq!(view.text(), file.text());
    // Undo the typing, then redo it: the disk's change stays.
    view.undo(&mut file);
    assert_eq!(view.text(), "alpha BETA gamma\n");
    assert_eq!(file.text(), view.text());
    view.redo(&mut file);
    assert_eq!(file.text(), "alpha BETA gamma delta\n");
    assert_eq!(view.text(), file.text());
}

#[test]
fn typing_groups_into_one_step_and_undo_names_every_change() {
    let mut file = FileText::new(7, "x\n");
    let mut view = View::new(&file);
    let mut serials = Vec::new();
    for (i, c) in ["a", "b", "c"].iter().enumerate() {
        let changes = view.state.changes([ChangeSpec::insert(1 + i, *c)]);
        let applied = view.state.apply(Transaction::new(changes).with_cursor(2 + i).user_event("input.type"));
        let HistoryStep::Recorded(serial) = applied.history_step else { panic!("recorded") };
        file.edit_step(&[Edit { start: 1 + i, end: 1 + i, text: c.to_string() }], serial);
        serials.push(serial);
    }
    let applied = view.state.apply(undo(&view.state).unwrap());
    assert_eq!(applied.history_step, HistoryStep::Undo(serials.clone()));
    assert_eq!(view.text(), "x\n");
    // The caret goes back to the selection before the typing (the start).
    assert_eq!(view.state.selection().main().head(), 0);
    file.undo_steps(&serials, true).unwrap();
    assert_eq!(file.text(), "x\n");
    let applied = view.state.apply(redo(&view.state).unwrap());
    assert_eq!(applied.history_step, HistoryStep::Redo(serials));
    // Changes kept out of the history name no step.
    let changes = view.state.changes([ChangeSpec::insert(0, "!")]);
    let applied = view.state.apply(Transaction::new(changes).add_to_history(false));
    assert_eq!(applied.history_step, HistoryStep::None);
}

#[test]
fn another_views_edit_inside_the_undone_text_comes_out_as_the_crdt_says() {
    // Two views of one draft: the other view types inside text this view
    // then undoes. Undoing flips only this view's ops; the other view's
    // typing stays, and this view shows what the CRDT holds.
    let mut file = FileText::new(7, "ab\n");
    let mut mine = View::new(&file);
    let mut other = View::new(&file);
    mine.type_at(&mut file, 1, "XYZ");
    other.external(&[Patch { start: 1, end: 1, text: "XYZ".into() }]);
    let before = file.text().to_owned();
    other.type_at(&mut file, 3, "q");
    let patches: Vec<Patch> = text_crdt::diff_text(&before, file.text(), Default::default())
        .into_iter()
        .map(|e| Patch { start: e.start, end: e.end, text: e.text })
        .collect();
    mine.external(&patches);
    assert_eq!(file.text(), "aXYqZb\n");
    mine.undo(&mut file);
    assert_eq!(file.text(), "aqb\n");
    assert_eq!(mine.text(), file.text());
}
