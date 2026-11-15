//! The hidden check's section for lists in the pipeline
//! (docs/learn-language-courses.md, section 6), run from `check.rs` with the
//! pipeline's tutor on the fake Claude, never a real model.
//!
//! A course with no pack: it makes an anatomy lesson of its own
//! (`Learning/List check`, with made-up rows: 30 bones with their chapter
//! and page), and a second lesson whose deck already has a card the list
//! names, then calls the tools by name through the tutor: `inspect_list`
//! (duplicates, a recurring marker, an odd row), `import_deck` refused on
//! an unknown key and a missing pack, its dry run (nothing written), the
//! import of a cleaned copy (`derived_from` the learner's list), the decks
//! and cards on disk and in the scan (places from the page column, a card
//! shared with the other lesson referenced, a repeat across units
//! referenced), the import record, a second import changing nothing, and
//! the gate: `set_stage` refused past curriculum until `import_report`
//! records the report seen. Both lessons and the list are removed at the
//! end.

use crate::checks::code::check::Driver;
use gpui_kit::*;
use serde_json::{Value, json};
use std::path::Path;

const TITLE: &str = "List check";
const OTHER: &str = "List check basics";
const LIST: &str = "Lists/Check bones.csv";

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

fn put(vault: &Path, path: &str, text: &str) {
    let full = vault.join(path);
    if let Some(parent) = full.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(full, text);
}

fn logged(log: &Path, kind: &str) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["type"] == kind)
        .collect()
}

/// Calls `tool` through the tutor, as the model would (`TOOL name {json}`
/// to the fake Claude), on this check's lesson; its answer and whether it failed.
async fn tool(d: &Driver, vault: &Path, log: &Path, tutor: &str, name: &str, mut args: Value, cx: &mut AsyncApp) -> (String, bool) {
    args["lesson"] = json!(TITLE);
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, tutor, cx)) == Some(false)).await;
    d.frames(20, cx).await;
    let skip = logged(log, "tool-result").len();
    let text = format!("TOOL {name} {args}");
    cx.update(|cx| {
        if let Some(hub) = crate::chat::hub_in(vault, crate::chat::Space::Learn, cx) {
            hub.update(cx, |hub, cx| {
                hub.command(
                    chat_model::Command::Send {
                        thread: tutor.to_owned(),
                        client_id: format!("check-lists-{}", uuid::Uuid::new_v4()),
                        text,
                        context: Vec::new(),
                        workspace: None,
                    },
                    cx,
                );
            });
        }
    });
    let find = || logged(log, "tool-result").into_iter().skip(skip).find(|v| v["tool"] == name);
    d.until(30_000, cx, |_| find().is_some()).await;
    match find() {
        Some(v) => (v["text"].as_str().unwrap_or("").to_owned(), v["isError"] == true),
        None => ("(no result)".to_owned(), true),
    }
}

fn scan(vault: &Path, title: &str) -> learn::library::LessonData {
    let library = learn::library::Library::scan(vault, chrono::Local::now().date_naive());
    library.lessons.into_iter().find(|l| l.lesson.title == title).unwrap_or_default()
}

const BONES: [&str; 30] = [
    "frontal",
    "parietal",
    "temporal",
    "occipital",
    "sphenoid",
    "ethmoid",
    "maxilla",
    "mandible",
    "zygomatic",
    "nasal",
    "clavicle",
    "scapula",
    "humerus",
    "radius",
    "ulna",
    "carpals",
    "metacarpals",
    "phalanges",
    "sternum",
    "ribs",
    "vertebrae",
    "sacrum",
    "coccyx",
    "pelvis",
    "femur",
    "patella",
    "tibia",
    "fibula",
    "tarsals",
    "metatarsals",
];

/// The learner's list: 30 bones with chapter, page and region; two marked
/// with a trailing `*` (the book's "see the figure"), femur again in
/// chapter 1, and a heading row.
fn list() -> String {
    let mut out = String::from("Term,Chapter,Page,Region\n");
    for (i, bone) in BONES.iter().enumerate() {
        let chapter = i / 10 + 1;
        let mark = if matches!(*bone, "sphenoid" | "ethmoid") { "*" } else { "" };
        out.push_str(&format!("{bone}{mark},{chapter},{},{}\n", 10 + i, ["skull", "upper limb", "trunk and leg"][chapter - 1]));
    }
    out.push_str("femur,1,19,trunk and leg\n");
    out.push_str("Bones of the ear,,,\n");
    out
}

/// The deck builder's cleaned copy: the marks and the heading row gone.
fn cleaned() -> String {
    list().replace('*', "").replace("Bones of the ear,,,\n", "")
}

pub async fn run(d: &mut Driver, vault: &Path, log: &Path, tutor: &str, cx: &mut AsyncApp) {
    let folder = format!("Learning/{TITLE}");
    let lesson_path = format!("{folder}/{TITLE}.md");
    let other_folder = format!("Learning/{OTHER}");
    let today = chrono::Local::now().date_naive();
    let note = learn::lesson::new_note(
        TITLE,
        "Name every bone of the skeleton",
        learn::lesson::Pace { minutes: Some(20), finish_by: None },
        None,
        today,
    );
    put(
        vault,
        &lesson_path,
        &learn::props::set(&note, &[("stage", note_model::frontmatter::PropertyValue::Text("curriculum".into()))]).unwrap_or(note),
    );
    put(
        vault,
        &format!("{folder}/Research/Curriculum.md"),
        "# Curriculum\n\n## Units\n\n- Chapter 1: the skull; chapter 2: the upper limb; chapter 3: the trunk and leg ([[Check anatomy.pdf]]).\n\n## Decks\n\n- [[Check bones.csv]]: one deck per chapter (`Chapter`), taught at its page (`Page`, the PDF's page 8 later), recall: the term, then its region.\n",
    );
    put(vault, LIST, &list());
    // Another lesson whose deck already has the skull's card.
    put(
        vault,
        &format!("{other_folder}/{OTHER}.md"),
        &learn::lesson::new_note(OTHER, "The skeleton in outline", learn::lesson::Pace { minutes: Some(10), finish_by: None }, None, today),
    );
    put(
        vault,
        &format!("{other_folder}/Atoms/Decks/Outline.md"),
        &format!(
            "---\ntype: memory-deck\nlesson: \"[[{OTHER}]]\"\ntaught_in: \"[[Outline.pdf#page=1]]\"\n---\n\n## sacrum\nid: sacrum\n\n### Answer\n\nThe base of the spine.\n"
        ),
    );

    // Read the list first.
    let (text, failed) = tool(d, vault, log, tutor, "inspect_list", json!({ "path": "[[Check bones.csv]]" }), cx).await;
    d.ok(
        "inspect_list reports a list's columns, sample rows, a duplicate key, a recurring marker and a row of a different kind",
        !failed
            && text.contains("CSV, 32 rows, 4 columns, separated by commas")
            && text.contains("- Chapter (2): 31 filled, 1 empty, 3 distinct, all numbers; values: 1 ×11, 2 ×10, 3 ×10")
            && text.contains("\"femur\" (lines 26, 32)")
            && text.contains("Term: \"*\" recurs at the start or end of 2 cells (lines 6, 7)")
            && text.contains("line 33: only one cell filled")
            && text.contains("- line 2: Term: frontal · Chapter: 1 · Page: 10 · Region: skull"),
        &text,
    );

    // Refusals that name what is supported.
    let base = json!({ "path": "Research/Lists/Check bones (cleaned).csv", "heading": "Term", "fields": { "term": "Term", "region": "Region" }, "unit_column": "Chapter", "taught_in_column": "Page", "taught_in": "[[Check anatomy.pdf#page={Page+8}]]", "deck": "Chapter {unit} bones", "reviews": [{ "name": "recall", "front": ["term"], "back": ["region"] }], "derived_from": LIST });
    put(vault, &format!("{folder}/Research/Lists/Check bones (cleaned).csv"), &cleaned());
    put(
        vault,
        &format!("{folder}/Research/Lists/Check bones (cleaned).md"),
        "# Check bones, cleaned\n\nFrom [[Check bones.csv]]: the `*` after sphenoid and ethmoid (the book's \"see the figure\") removed; the heading row \"Bones of the ear\" dropped.\n",
    );
    let mut unknown = base.clone();
    unknown["separator"] = json!(",");
    let (text, failed) = tool(d, vault, log, tutor, "import_deck", unknown, cx).await;
    d.ok(
        "import_deck refuses an argument it doesn't take, naming the ones it does",
        failed
            && text.contains("import_deck has no `separator`")
            && text.contains("`taught_in_column`")
            && text.contains("docs/learn-language-courses.md, section 6"),
        &text,
    );
    let mut packed = base.clone();
    packed["pack"] = json!("no-such-pack");
    let (text, failed) = tool(d, vault, log, tutor, "import_deck", packed, cx).await;
    d.ok("import_deck refuses a pack the app doesn't have", failed && text.contains("No pack no-such-pack in the app"), &text);
    let mut column = base.clone();
    column["unit_column"] = json!("Unit");
    let (text, failed) = tool(d, vault, log, tutor, "import_deck", column, cx).await;
    d.ok(
        "import_deck refuses a column the list doesn't have, naming its columns",
        failed && text.contains("no column Unit; the columns are Term (1), Chapter (2), Page (3), Region (4)"),
        &text,
    );

    // The dry run: what it would make, nothing written.
    let decks = format!("{folder}/Atoms/Decks");
    let mut dry = base.clone();
    dry["dry_run"] = json!(true);
    let (dry_text, failed) = tool(d, vault, log, tutor, "import_deck", dry, cx).await;
    d.ok(
        "import_deck's dry run reports the decks per unit, the shared card, the reference across units and the sample, and writes nothing",
        !failed
            && dry_text.starts_with("Would import 31 rows into 3 decks: 29 cards, 2 references.")
            && dry_text.contains("- [[Chapter 1 bones]]: 10 new, 1 referencing this list's earlier decks")
            && dry_text.contains("- [[Chapter 3 bones]]: 9 new, 1 shared with other decks")
            && dry_text.contains("sacrum (in [[Outline]])")
            && dry_text.contains("## frontal\nid: frontal")
            && dry_text.contains("Nothing was written")
            && !vault.join(&decks).exists()
            && !vault.join(format!("{folder}/Research/Lists/Check bones (cleaned) import.md")).exists(),
        &dry_text,
    );

    // The import.
    let (text, failed) = tool(d, vault, log, tutor, "import_deck", base.clone(), cx).await;
    let data = scan(vault, TITLE);
    let deck_paths: Vec<String> = data.decks.iter().map(|x| x.path.clone()).collect();
    let one = data.decks.iter().find(|x| x.title == "Chapter 1 bones");
    let three = data.decks.iter().find(|x| x.title == "Chapter 3 bones");
    let frontal = one.and_then(|x| x.card("frontal"));
    let laid = data.decks.len() == 3
        && one.is_some_and(|x| {
            x.cards.len() == 10
                && x.references.iter().any(|r| r.id == "femur" && r.taught_in() == Some("[[Check anatomy.pdf#page=27]]"))
                && x.fields == ["term", "region"]
        })
        && three.is_some_and(|x| x.cards.len() == 9 && x.card("sacrum").is_none() && x.references.iter().any(|r| r.id == "sacrum"))
        && frontal.is_some_and(|c| c.field("region") == Some("skull") && c.taught_in() == Some("[[Check anatomy.pdf#page=18]]"));
    d.ok("import_deck writes a deck per chapter: cards with their fields and places, a reference for the repeat and for the card another lesson has", !failed && text.starts_with("Imported 31 rows into 3 decks: 29 cards, 2 references.") && laid, format!("{text} / {deck_paths:?}"));
    let memories = data.atoms.iter().filter(|a| a.card.as_ref().is_some_and(|c| deck_paths.contains(&c.deck))).count();
    let placed = data
        .atoms
        .iter()
        .find(|a| a.title == "ulna")
        .and_then(|a| a.card.as_ref())
        .is_some_and(|c| c.places.iter().any(|(p, _)| p == "[[Check anatomy.pdf#page=32]]"));
    d.ok("the imported cards are the lesson's memories, each gated on its page", memories >= 29 && placed, format!("{memories} memories"));
    let same_as_write_deck = one.is_some_and(|x| {
        read(vault, &x.path)
            .contains("## frontal\nid: frontal\nterm: frontal\nregion: skull\ntaught_in: \"[[Check anatomy.pdf#page=18]]\"\n")
    });
    d.ok(
        "an imported card reads as write_deck writes one (properties under the heading, the place quoted)",
        same_as_write_deck,
        one.map(|x| read(vault, &x.path)).unwrap_or_default(),
    );
    let record_path = format!("{folder}/Research/Lists/Check bones (cleaned) import.md");
    let record = learn::list::record::Record::parse(&record_path, &read(vault, &record_path));
    d.ok(
        "the import is recorded beside the cleaned list: the list, the learner's list it came from, its hash, the decks and the report",
        record.as_ref().is_some_and(|r| {
            r.list.ends_with("Check bones (cleaned).csv")
                && r.derived_from.as_deref() == Some(LIST)
                && r.sha256 == learn::list::record::sha256(&cleaned())
                && r.decks.len() == 3
                && r.report.contains("Chapter 2 bones")
                && r.seen.is_none()
        }) && read(vault, LIST) == list(),
        format!("{record:?}"),
    );

    // Imported again: nothing changes.
    let before: Vec<String> = deck_paths.iter().map(|p| read(vault, p)).collect();
    let (text, failed) = tool(d, vault, log, tutor, "import_deck", base.clone(), cx).await;
    let after: Vec<String> = deck_paths.iter().map(|p| read(vault, p)).collect();
    d.ok(
        "importing the same list again updates the same cards and changes no deck",
        !failed && text.contains("- [[Chapter 1 bones]] (exists): 0 new, 10 updated") && before == after,
        &text,
    );

    // The gate.
    let (text, failed) = tool(d, vault, log, tutor, "set_stage", json!({ "stage": "questions", "summary": "Pools next." }), cx).await;
    d.ok(
        "set_stage won't leave the curriculum stage while an assigned list's report is unseen, saying what is missing",
        failed
            && text.contains("can't leave the curriculum stage yet")
            && text.contains("[[Check bones.csv]]: imported into 3 decks; the learner hasn't seen the report"),
        &text,
    );
    let (text, failed) = tool(d, vault, log, tutor, "import_report", json!({ "list": "[[Check bones.csv]]" }), cx).await;
    d.ok(
        "import_report gives the learner's report: cards per unit, what is shared, and a sample of the first unit's cards",
        !failed
            && text.contains("- [[Chapter 1 bones]]")
            && text.contains("Shared with other courses or decks (1")
            && text.contains("The first deck's first cards")
            && text.contains("## frontal\nid: frontal")
            && text.contains("record it with `seen: true`"),
        &text,
    );
    let (text, failed) = tool(
        d,
        vault,
        log,
        tutor,
        "import_report",
        json!({ "list": "[[Check bones.csv]]", "seen": true, "comments": "Fine; the skull first." }),
        cx,
    )
    .await;
    let seen = learn::list::record::Record::parse(&record_path, &read(vault, &record_path)).is_some_and(|r| r.seen.is_some());
    d.ok(
        "import_report records that the learner has seen it, with their comments",
        !failed && seen && text.contains("the lesson can move on") && read(vault, &record_path).contains("Fine; the skull first."),
        &text,
    );
    let (text, failed) = tool(d, vault, log, tutor, "set_stage", json!({ "stage": "questions", "summary": "Pools next." }), cx).await;
    d.ok(
        "set_stage leaves the curriculum stage once every assigned list is imported and seen",
        !failed && scan(vault, TITLE).lesson.stage == learn::pipeline::Stage::Questions,
        &text,
    );
    let (text, failed) = tool(d, vault, log, tutor, "resolve_links", json!({ "list": "[[Check bones.csv]]" }), cx).await;
    d.ok("resolve_links says an import without a pack has no links to choose", failed && text.contains("has no pack"), &text);
    d.ok(
        "the deck builder is a role of its own, with its instructions",
        learn::pipeline::role("deck-builder")
            .is_some_and(|r| r.instructions.contains("inspect_list") && r.instructions.contains("dry_run")),
        "deck-builder",
    );

    // Leave the vault as the checks after this one expect it.
    let _ = std::fs::remove_dir_all(vault.join(&folder));
    let _ = std::fs::remove_dir_all(vault.join(&other_folder));
    let _ = std::fs::remove_file(vault.join(LIST));
    crate::index::of(vault).touched([lesson_path]);
}
