//! `tests/file-operations.test.ts`, case for case, plus the native
//! explorer's own checks. Every test works in a scratch vault under the
//! system temporary folder, with a Trash that moves into a scratch folder.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use vault_ops::{FileOperations, Kind, Request};

struct Fixture {
    temp: PathBuf,
    root: PathBuf,
    op: FileOperations,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.op.dispose();
        let _ = std::fs::remove_dir_all(&self.temp);
    }
}

static SERIAL: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let temp = std::env::temp_dir().join(format!("vault-ops-{name}-{}-{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    temp
}

fn trash_into(temp: &Path) -> vault_ops::ops::Trash {
    let temp = temp.to_path_buf();
    let index = AtomicUsize::new(0);
    Box::new(move |file: &Path| {
        let to = temp.join(format!("trash-{}", index.fetch_add(1, Ordering::Relaxed)));
        std::fs::rename(file, to).map_err(|e| e.to_string())
    })
}

fn fixture(name: &str) -> Fixture {
    let temp = scratch(name);
    let root = temp.join("vault");
    std::fs::create_dir_all(root.join("A")).unwrap();
    std::fs::create_dir(root.join("B")).unwrap();
    let f = Fixture { op: FileOperations::new(&root, temp.join("history"), trash_into(&temp)), temp, root };
    f.write("A/One.md", "# One\n[[Two]] ![[photo.png]]");
    f.write("A/Two.md", "# Two");
    f.write("A/photo.png", "original bytes");
    f.write("Incoming.md", "[[A/One#One|my label]]");
    f
}

impl Fixture {
    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).unwrap();
    }
    fn read(&self, file: &str) -> Result<String, std::io::Error> {
        std::fs::read_to_string(self.root.join(file))
    }
    fn run(&mut self, kind: Kind, paths: &[&str], folder: &str, name: Option<&str>) -> Result<vault_ops::Outcome, String> {
        self.op.run(&Request::new(kind, paths.iter().map(|s| s.to_string()).collect(), folder, name.map(str::to_owned)))
    }
}

#[test]
fn bulk_move_is_one_undo_step_and_restores_original_link_spelling() {
    let mut f = fixture("bulk");
    f.run(Kind::Move, &["A/One.md", "A/Two.md"], "B", None).unwrap();
    assert!(f.read("B/One.md").unwrap().contains("[[/B/Two]] ![[/A/photo.png]]"));
    assert_eq!(f.read("Incoming.md").unwrap(), "[[/B/One#One|my label]]");
    let undone = f.op.undo().unwrap();
    assert_eq!(undone.selected, ["A/One.md", "A/Two.md"]);
    assert_eq!(f.read("A/One.md").unwrap(), "# One\n[[Two]] ![[photo.png]]");
    assert_eq!(f.read("Incoming.md").unwrap(), "[[A/One#One|my label]]");
    assert_eq!(f.op.history().0, None);
    f.op.redo().unwrap();
    assert_eq!(f.read("B/Two.md").unwrap(), "# Two");
}

#[test]
fn folder_move_deduplicates_descendants_and_handles_hidden_ordinary_files() {
    let mut f = fixture("folder");
    f.write("A/.DS_Store", "hidden bytes");
    f.run(Kind::Move, &["A", "A/One.md"], "B", None).unwrap();
    assert_eq!(f.read("B/A/.DS_Store").unwrap(), "hidden bytes");
    assert_eq!(f.read("Incoming.md").unwrap(), "[[/B/A/One#One|my label]]");
    f.op.undo().unwrap();
    assert_eq!(f.read("A/photo.png").unwrap(), "original bytes");
}

#[test]
fn copy_rewrites_only_copied_links_chooses_collision_free_names() {
    let mut f = fixture("copy");
    f.run(Kind::Copy, &["A"], "", None).unwrap();
    assert!(f.read("A copy/One.md").unwrap().contains("[[/A copy/Two]] ![[/A copy/photo.png]]"));
    assert_eq!(f.read("Incoming.md").unwrap(), "[[A/One#One|my label]]");
    f.op.undo().unwrap();
    assert!(f.read("A copy/One.md").is_err());
    f.op.redo().unwrap();
    assert_eq!(f.read("A copy/photo.png").unwrap(), "original bytes");
    // A second copy takes the next free name.
    f.run(Kind::Copy, &["A/Two.md"], "A", None).unwrap();
    f.run(Kind::Copy, &["A/Two.md"], "A", None).unwrap();
    assert_eq!(f.read("A/Two copy.md").unwrap(), "# Two");
    assert_eq!(f.read("A/Two copy 2.md").unwrap(), "# Two");
}

#[test]
fn trash_of_multiple_roots_can_be_undone_and_redone_with_original_bytes() {
    let mut f = fixture("trash");
    f.run(Kind::Delete, &["A", "Incoming.md"], "", None).unwrap();
    assert!(f.read("A/One.md").is_err());
    // The items went to the (scratch) Trash, not away.
    assert!(f.temp.join("trash-0").join("One.md").exists());
    f.op.undo().unwrap();
    assert!(f.read("A/One.md").unwrap().contains("[[Two]]"));
    f.op.redo().unwrap();
    assert!(f.read("Incoming.md").is_err());
}

#[test]
fn bulk_collision_preflight_leaves_all_sources_intact() {
    let mut f = fixture("collision");
    f.write("B/Two.md", "keep");
    let error = f.run(Kind::Move, &["A/One.md", "A/Two.md"], "B", None).unwrap_err();
    assert!(error.contains("already exists"), "{error}");
    assert!(f.read("A/One.md").unwrap().contains("[[Two]]"));
    assert_eq!(f.read("B/Two.md").unwrap(), "keep");
    assert_eq!(f.op.history().0, None);
}

#[test]
fn undo_refuses_to_overwrite_edited_content_or_new_descendants() {
    let mut f = fixture("refuse");
    f.run(Kind::Move, &["A"], "B", None).unwrap();
    f.write("B/A/New.md", "new content");
    assert!(f.op.undo().unwrap_err().contains("Files changed"));
    assert_eq!(f.read("B/A/New.md").unwrap(), "new content");
    assert!(f.op.history().0.is_some());
}

#[test]
fn rename_and_folder_creation_support_undo_new_action_discards_redo() {
    let mut f = fixture("rename");
    f.run(Kind::Move, &["A"], "", Some("Renamed")).unwrap();
    assert_eq!(f.op.history().0.as_deref(), Some("Rename A"));
    assert_eq!(f.read("Incoming.md").unwrap(), "[[/Renamed/One#One|my label]]");
    f.op.undo().unwrap();
    f.run(Kind::Mkdir, &[], "A", Some("Empty")).unwrap();
    assert_eq!(f.op.history().1, None);
    f.op.undo().unwrap();
    assert!(!f.root.join("A/Empty").exists());
}

#[test]
fn rejects_cycles_traversal_symlinks_and_conflicting_restore_destinations() {
    let mut f = fixture("reject");
    assert!(f.run(Kind::Move, &["A"], "A", None).unwrap_err().contains("itself"));
    assert!(f.run(Kind::Move, &["A"], "..", None).is_err());
    std::os::unix::fs::symlink(f.root.join("A"), f.root.join("Link")).unwrap();
    assert!(f.run(Kind::Copy, &["Link"], "B", None).is_err());
    f.run(Kind::Delete, &["Incoming.md"], "", None).unwrap();
    f.write("Incoming.md", "new");
    assert!(f.op.undo().unwrap_err().contains("Files changed"));
}

#[test]
fn folder_moves_update_configured_destinations_and_undo_restores_settings() {
    let mut f = fixture("settings");
    std::fs::create_dir(f.root.join(".second-brain")).unwrap();
    f.write(".second-brain/settings.md", "---\ninbox: A\nuniqueFolder: A\n---\nSettings body");
    f.run(Kind::Move, &["A"], "B", None).unwrap();
    assert!(f.read(".second-brain/settings.md").unwrap().contains("inbox: B/A"));
    f.op.undo().unwrap();
    assert!(f.read(".second-brain/settings.md").unwrap().contains("inbox: A"));
}

#[test]
fn new_note_creation_is_undoable_and_refuses_to_undo_subsequent_edits() {
    let mut f = fixture("create");
    f.run(Kind::Create, &[], "A", Some("New.md")).unwrap();
    let text = f.read("A/New.md").unwrap();
    let pattern = regex_lite("---\ndate: \"####-##-##\"\ntags: []\naliases: []\nrelated:\n  - \"[[####-##-##]]\"\n---\n");
    assert!(pattern(&text), "{text:?}");
    f.op.undo().unwrap();
    assert!(f.read("A/New.md").is_err());
    f.op.redo().unwrap();
    f.write("A/New.md", "subsequent edits");
    assert!(f.op.undo().unwrap_err().contains("Files changed"));
    assert_eq!(f.read("A/New.md").unwrap(), "subsequent edits");
}

#[test]
fn a_failed_second_trash_restores_the_first_item_and_leaves_history_unchanged() {
    let temp = scratch("rollback");
    let root = temp.join("vault");
    std::fs::create_dir_all(root.join("A")).unwrap();
    std::fs::write(root.join("A/One.md"), "# One\n[[Two]]").unwrap();
    std::fs::write(root.join("A/Two.md"), "# Two").unwrap();
    let calls = AtomicUsize::new(0);
    let trashed = temp.join("trashed");
    let mut op = FileOperations::new(
        &root,
        temp.join("rollback"),
        Box::new(move |file: &Path| {
            if calls.fetch_add(1, Ordering::Relaxed) == 1 {
                return Err("Trash unavailable".into());
            }
            std::fs::rename(file, &trashed).map_err(|e| e.to_string())
        }),
    );
    let error = op.run(&Request::new(Kind::Delete, vec!["A/One.md".into(), "A/Two.md".into()], "", None)).unwrap_err();
    assert!(error.contains("Trash unavailable"));
    assert!(std::fs::read_to_string(root.join("A/One.md")).unwrap().contains("[[Two]]"));
    assert_eq!(std::fs::read_to_string(root.join("A/Two.md")).unwrap(), "# Two");
    assert_eq!(op.history().0, None);
    op.dispose();
    let _ = std::fs::remove_dir_all(&temp);
}

// The native explorer's own cases.

#[test]
fn rename_keeps_extension_and_rejects_bad_names() {
    let mut f = fixture("names");
    assert!(f.run(Kind::Move, &["A/One.md"], "A", Some("One.txt")).unwrap_err().contains("extension"));
    assert!(f.run(Kind::Move, &["A/One.md"], "A", Some(".One.md")).unwrap_err().contains("valid"));
    assert!(f.run(Kind::Move, &["A/One.md"], "A", Some("a/b.md")).unwrap_err().contains("valid"));
    assert!(f.run(Kind::Move, &["A/One.md", "A/Two.md"], "A", Some("X.md")).unwrap_err().contains("one item"));
    assert!(f.run(Kind::Move, &[".second-brain"], "A", None).is_err());
    // Renaming a note rewrites incoming links, keeping label and fragment.
    f.run(Kind::Move, &["A/One.md"], "A", Some("First.md")).unwrap();
    assert_eq!(f.read("Incoming.md").unwrap(), "[[/A/First#One|my label]]");
    assert_eq!(f.op.history().0.as_deref(), Some("Rename One.md"));
}

#[test]
fn moving_an_attachment_rewrites_embeds_and_keeps_bytes() {
    let mut f = fixture("attachment");
    let outcome = f.run(Kind::Move, &["A/photo.png"], "B", None).unwrap();
    assert_eq!(outcome.moved, [("A/photo.png".to_owned(), "B/photo.png".to_owned())]);
    assert_eq!(outcome.selected, ["B/photo.png"]);
    assert_eq!(f.read("A/One.md").unwrap(), "# One\n[[Two]] ![[/B/photo.png]]");
    assert_eq!(f.read("B/photo.png").unwrap(), "original bytes");
    f.op.undo().unwrap();
    assert_eq!(f.read("A/One.md").unwrap(), "# One\n[[Two]] ![[photo.png]]");
}

#[test]
fn markdown_links_and_relative_paths_follow_a_move() {
    let mut f = fixture("markdown");
    f.write("B/Ref.md", "[one](../A/One.md#One) and <../A/Two.md>\n");
    f.run(Kind::Move, &["A/One.md"], "", None).unwrap();
    let text = f.read("B/Ref.md").unwrap();
    assert!(text.starts_with("[one](/One.md#One)"), "{text}");
    // Unrelated links are untouched.
    assert!(text.contains("<../A/Two.md>"), "{text}");
}

#[test]
fn move_into_same_folder_is_a_no_op() {
    let mut f = fixture("same");
    let outcome = f.run(Kind::Move, &["A/One.md"], "A", None).unwrap();
    assert_eq!(outcome.selected, ["A/One.md"]);
    assert_eq!(f.op.history().0, None);
}

#[test]
fn history_keeps_fifty_operations() {
    let mut f = fixture("history");
    for i in 0..55 {
        f.run(Kind::Mkdir, &[], "B", Some(&format!("F{i}"))).unwrap();
    }
    let mut undone = 0;
    while f.op.undo().is_ok() {
        undone += 1;
    }
    assert_eq!(undone, 50);
    assert!(f.root.join("B/F4").exists() && !f.root.join("B/F5").exists());
}

/// A tiny matcher: `#` is any ASCII digit, everything else literal.
fn regex_lite(pattern: &str) -> impl Fn(&str) -> bool + '_ {
    move |text: &str| {
        text.len() == pattern.len()
            && pattern.bytes().zip(text.bytes()).all(|(p, t)| if p == b'#' { t.is_ascii_digit() } else { p == t })
    }
}

#[test]
fn moving_a_default_folder_writes_the_setting_and_undo_removes_it() {
    let mut f = fixture("default-folder");
    std::fs::create_dir(f.root.join("Journal")).unwrap();
    f.write("Journal/2026-10-17.md", "# Day");
    f.run(Kind::Move, &["Journal"], "B", None).unwrap();
    let settings = f.read(".second-brain/settings.md").unwrap();
    assert!(settings.contains("  daily:\n    enabled: true\n    folder: B/Journal\n"), "{settings}");
    f.op.undo().unwrap();
    // The note and its folder were created by the move, so undo removes both.
    assert!(!f.root.join(".second-brain").exists());
    assert_eq!(f.read("Journal/2026-10-17.md").unwrap(), "# Day");
}
