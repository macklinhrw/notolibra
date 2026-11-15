//! Structured notes merge by record (docs/note-merging.md, Native app →
//! Structured notes), shown on a small format shaped like the applets':
//! free text, then a header with bounds derived from the records, then one
//! record per line.
//!
//! ```text
//! Notes kept as text.
//! ---data---
//! bounds 0 30
//! a x=0 w=10
//! b x=20 w=10
//! ```

use text_crdt::{FileText, Parts, Record, RecordFormat, Structured, merge_structured, merge3, merge3_structured};

struct Board;

impl RecordFormat for Board {
    fn read(&self, text: &str) -> Option<Parts> {
        let (notes, data) = text.split_once("---data---\n")?;
        let mut lines = data.lines();
        lines.next()?.strip_prefix("bounds ")?;
        let mut items = Vec::new();
        for line in lines {
            let mut words = line.split(' ');
            let id = words.next()?.to_owned();
            let fields = words.map(|w| w.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned()))).collect::<Option<Vec<_>>>()?;
            items.push(Record { id, fields });
        }
        Some(Parts { texts: vec![("notes".into(), notes.into())], lists: vec![("items".into(), items)] })
    }

    fn write(&self, parts: &Parts) -> String {
        let items = parts.list("items");
        let number = |r: &Record, k: &str| r.field(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let min = items.iter().map(|r| number(r, "x")).min().unwrap_or(0);
        let max = items.iter().map(|r| number(r, "x") + number(r, "w")).max().unwrap_or(0);
        let mut out = format!("{}---data---\nbounds {min} {}\n", parts.text("notes").unwrap_or(""), max - min);
        for r in items {
            out.push_str(&r.id);
            for (k, v) in &r.fields {
                out.push_str(&format!(" {k}={v}"));
            }
            out.push('\n');
        }
        out
    }
}

fn board(notes: &str, items: &[&str]) -> String {
    let parts =
        Board.read(&format!("{notes}---data---\nbounds 0 0\n{}", items.iter().map(|i| format!("{i}\n")).collect::<String>())).unwrap();
    Board.write(&parts)
}

fn merged(base: &str, ours: &str, theirs: &str) -> String {
    match merge_structured(&Board, base, ours, theirs) {
        Structured::Merged(text) => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn edits_to_different_records_all_survive_and_bounds_are_recomputed() {
    let base = board("Notes.\n", &["a x=0 w=10", "b x=20 w=10"]);
    assert!(base.contains("bounds 0 30"));
    // Each side moves a different record outward: each changes the bounds line.
    let ours = board("Notes.\n", &["a x=-50 w=10", "b x=20 w=10"]);
    let theirs = board("Notes.\n", &["a x=0 w=10", "b x=90 w=10"]);
    let expected = board("Notes.\n", &["a x=-50 w=10", "b x=90 w=10"]);
    assert_eq!(merged(&base, &ours, &theirs), expected);
    assert!(expected.contains("bounds -50 150"));
    // As text, both sides' bounds land in one line.
    assert_ne!(merge3(&base, &ours, &theirs), expected);
    // New records on both sides, deletions, and the notes as text.
    let ours = board("Notes, mine.\n", &["a x=0 w=10", "c x=40 w=5"]);
    let theirs = board("Notes.\nMore.\n", &["a x=0 w=10", "b x=20 w=10", "d x=60 w=5"]);
    assert_eq!(merged(&base, &ours, &theirs), board("Notes, mine.\nMore.\n", &["a x=0 w=10", "c x=40 w=5", "d x=60 w=5"]));
}

#[test]
fn edits_to_one_record_merge_by_field_and_converge() {
    let base = board("", &["a x=0 w=10 color=red"]);
    let ours = board("", &["a x=5 w=10 color=blue"]);
    let theirs = board("", &["a x=0 w=20 color=green"]);
    let one = merged(&base, &ours, &theirs);
    let other = merged(&base, &theirs, &ours);
    assert_eq!(one, other);
    // x and w each changed on one side; color on both, so the later-sorting value.
    assert_eq!(one, board("", &["a x=5 w=20 color=green"]));
}

#[test]
fn an_unreadable_side_is_reported_not_merged() {
    let base = board("", &["a x=0 w=10"]);
    let ours = board("", &["a x=5 w=10"]);
    assert_eq!(merge_structured(&Board, &base, &ours, "broken"), Structured::TheirsUnreadable);
    assert_eq!(merge_structured(&Board, &base, "broken", &ours), Structured::OursUnreadable);
    // A base that doesn't read: everything counts as new, nothing as deleted.
    let theirs = board("", &["b x=1 w=1"]);
    assert_eq!(merged("broken", &ours, &theirs), board("", &["a x=5 w=10", "b x=1 w=1"]));
    // Writers fall back to the text merge.
    assert_eq!(merge3_structured(&Board, &base, &ours, "broken"), merge3(&base, &ours, "broken"));
}

#[test]
fn a_draft_takes_disk_changes_by_record() {
    let base = board("", &["a x=0 w=10", "b x=20 w=10"]);
    let mut file = FileText::new(7, &base);
    file.edit_text(&board("", &["a x=-50 w=10", "b x=20 w=10"]));
    let ingested = file.ingest_structured(&board("", &["a x=0 w=10", "b x=90 w=10"]), &Board);
    assert!(ingested.set_aside.is_none());
    assert_eq!(file.text(), board("", &["a x=-50 w=10", "b x=90 w=10"]));
    // The merged draft saves as typing does.
    assert!(file.dirty());
}

#[test]
fn a_disk_text_that_cannot_be_read_is_set_aside_and_the_draft_kept() {
    let base = board("", &["a x=0 w=10"]);
    let mut file = FileText::new(7, &base);
    let ours = board("", &["a x=5 w=10"]);
    file.edit_text(&ours);
    let ingested = file.ingest_structured("garbage ---data--- \n", &Board);
    assert_eq!(ingested.set_aside.as_deref(), Some("garbage ---data--- \n"));
    assert_eq!(file.text(), ours);
    assert_eq!(file.disk_text(), "garbage ---data--- \n");
    // A clean draft simply takes the disk's text, readable or not (the
    // note then opens as Markdown source, as any unreadable note does).
    let mut clean = FileText::new(7, &base);
    let ingested = clean.ingest_structured("broken", &Board);
    assert!(ingested.set_aside.is_none());
    assert_eq!(clean.text(), "broken");
}
