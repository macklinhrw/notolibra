//! The hidden check's section for the Japanese pack (docs/learn-language-courses.md,
//! section 3 and Built → Phase 4), run from `check.rs` with the pipeline's
//! tutor on the fake Claude, and real keys and clicks on the review screen.
//!
//! The pack's data is the real file when the check's support folder has it,
//! else a fixture built there from `pack_japanese::fixture` (so the check
//! never needs the 48 MB file). A lesson of its own (`Learning/Japanese check`):
//! `lookup_word` through the tutor; a deck written with `write_deck` and
//! `pack: japanese` whose 食べる card comes from the pack (its id, reading,
//! pitch and sense from `lookup_word`); Mark done teaching it; its first
//! look with furigana and the pitch graph; a `reading` review typed in
//! romaji with real keys, turned into kana, graded and rated; a `pitch`
//! review answered by a real click on a mora and shown against the right
//! pattern; `pitch-listen`'s readings sung by the app's voice (each mora's
//! measured pitch high or low as the accent says), played and picked with
//! real clicks; a `stroke` review of 十 written with real drags along its
//! medians, one stroke out of order first; then `import_deck` with `pack: japanese` on a made-up list
//! of common words (sure links with JMdict ids and senses, a row already a
//! card referenced, uncertain rows), and `resolve_links` choosing them; then
//! a placement's `record_decision` setting one skill aside as known (the
//! cards on its pages taught) and dropping another (its cards not), undone.
//! Pictures: `ja-first-look`, `ja-reading`, `ja-pitch`, `ja-pitch-listen`, `ja-stroke`.

use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use gpui_kit::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const TITLE: &str = "Japanese check";
const LIST: &str = "Lists/Japanese check words.csv";

fn look<R>(view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

fn with<R>(
    d: &Driver,
    view: &Entity<LearnPane>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut LearnPane, &mut Window, &mut Context<LearnPane>) -> R,
) -> Option<R> {
    let view = view.clone();
    d.with_window(cx, |window, cx| view.update(cx, |pane, cx| f(pane, window, cx)))
}

async fn scanned(d: &Driver, view: &Entity<LearnPane>, after: u64, cx: &mut AsyncApp) -> bool {
    d.until(8000, cx, |cx| look(view, cx, |p, _| p.scans > after)).await.is_some()
}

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

/// Calls `tool` through the tutor on this check's lesson; its answer and whether it failed.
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
                        client_id: format!("check-japanese-{}", uuid::Uuid::new_v4()),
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

/// The pack's file in the check's support folder: the real one if it is
/// there, else the fixture, built (again, when an older fixture is there).
fn ensure_pack() -> Result<(PathBuf, bool), String> {
    let path = crate::learn::packs::japanese::data_path(app_core::vaults::support_dir());
    let fixture =
        |p: &Path| pack_japanese::Pack::open(p).map(|pack| pack.entry_count() <= pack_japanese::fixture::ENTRIES as usize).unwrap_or(true);
    if !path.exists() || fixture(&path) {
        let dir = path.parent().ok_or("no folder for the pack")?;
        let _ = std::fs::create_dir_all(dir);
        pack_japanese::fixture::build_fixture(dir).map_err(|e| format!("the fixture pack didn't build: {e}"))?;
        return Ok((path, true));
    }
    Ok((path, false))
}

static INSTALLED: std::sync::OnceLock<Result<(PathBuf, bool), String>> = std::sync::OnceLock::new();

/// Installs the pack before any chat starts (as the app does at start), so
/// the tutor's session is offered `lookup_word`: called first thing by the check.
pub fn install_pack() {
    INSTALLED.get_or_init(|| ensure_pack().and_then(|(path, fixture)| learn_japanese::install(&path).map(|_| (path, fixture))));
}

/// Where a kind's view drew `name` (its probe's targets), as a point to click.
fn target(view: &Entity<LearnPane>, name: &str, cx: &mut AsyncApp) -> Option<Point<Pixels>> {
    look(view, cx, |p, cx| {
        let (_, probe, _) = p.kind_for_test(cx)?;
        let b = probe["targets"][name].as_array()?;
        let n = |i: usize| b.get(i).and_then(Value::as_f64).unwrap_or(0.) as f32;
        Some(point(px(n(0) + n(2) / 2.), px(n(1) + n(3) / 2.)))
    })
}

fn mouse(d: &Driver, event: PlatformInput, cx: &mut AsyncApp) {
    d.with_window(cx, |window, cx| {
        window.dispatch_event(event, cx);
    });
    d.draw();
}

/// A real drag through `points` (window coordinates), a few moves a segment.
async fn drag_path(d: &Driver, points: &[Point<Pixels>], cx: &mut AsyncApp) {
    let Some(&first) = points.first() else { return };
    let modifiers = Modifiers::default();
    mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: first, pressed_button: None, modifiers }), cx);
    mouse(
        d,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: first,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    d.frames(16, cx).await;
    let mut last = first;
    for pair in points.windows(2) {
        for i in 1..=8 {
            let t = i as f32 / 8.;
            last = point(pair[0].x + (pair[1].x - pair[0].x) * t, pair[0].y + (pair[1].y - pair[0].y) * t);
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: last, pressed_button: Some(MouseButton::Left), modifiers }), cx);
            d.frames(8, cx).await;
        }
    }
    mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: last, modifiers, click_count: 1 }), cx);
    d.frames(60, cx).await;
}

/// A stroke's median (animCJK's 1024 box) in the writing box drawn at `b`.
fn on_box(b: &Value, median: &[[i32; 2]]) -> Vec<Point<Pixels>> {
    let n = |i: usize| b.get(i).and_then(Value::as_f64).unwrap_or(0.) as f32;
    let scale = |v: i32, at: f32, size: f32| at + v as f32 / pack_japanese::STROKE_BOX as f32 * size;
    median.iter().map(|p| point(px(scale(p[0], n(0), n(2))), px(scale(p[1], n(1), n(3))))).collect()
}

async fn click(d: &Driver, at: Point<Pixels>, cx: &mut AsyncApp) {
    crate::checks::learn::explainer::checks::click_at(d, at, 1, false, cx).await;
}

/// A placement's skills set aside (November 5, 2026: Beginning Lessons 1–3
/// set aside as known left their vocabulary untaught): before, neither
/// unmarked skill teaches its page's card; `record_decision` retires one
/// as known (its pages teach) and one as dropped (its note gone, nothing
/// taught); Undo brings the unmarked skill back, untaught again.
async fn placement_teaches(
    d: &mut Driver,
    view: &Entity<LearnPane>,
    vault: &Path,
    log: &Path,
    tutor: &str,
    folder: &str,
    cx: &mut AsyncApp,
) {
    let skill = |n: u32, range: &str| {
        (
            format!("{folder}/Atoms/Skills/Follow Beginning Lesson {n}.md"),
            format!(
                "---\ntype: skill-atom\nlesson: \"[[{TITLE}]]\"\nbloom: understand\ncontent:\n  - kind: reading\n    source: \"[[Japanese check placement.pdf]]\"\n    range: \"{range}\"\n---\n# Follow Beginning Lesson {n}\n\nIts conversations and words.\n"
            ),
        )
    };
    let (one, two) = (skill(1, "pp. 31–37"), skill(2, "pp. 53–59"));
    let deck_path = format!("{folder}/Atoms/Decks/Placement words.md");
    let deck = format!(
        "---\ntype: memory-deck\nlesson: \"[[{TITLE}]]\"\nfields: [word, meaning]\n---\n\n## 専攻\nid: senkou\nmeaning: major (field of study)\ntaught_in: \"[[Japanese check placement.pdf#page=34]]\"\n\n## 趣味\nid: shumi\nmeaning: hobby\ntaught_in: \"[[Japanese check placement.pdf#page=55]]\"\n"
    );
    for (path, text) in [&one, &two, &(deck_path.clone(), deck)] {
        put(vault, path, text);
    }
    crate::index::of(vault).touched([one.0.clone(), two.0.clone(), deck_path.clone()]);
    let taught = |p: &LearnPane, _: &App| {
        let data = p.library_for_test().lessons.iter().find(|l| l.lesson.title == TITLE)?;
        let of = |name: &str| data.atom_named(name).map(|i| data.is_taught(i));
        Some((of("専攻")?, of("趣味")?))
    };
    let before = d.until(8000, cx, |cx| look(view, cx, taught).is_some()).await.and_then(|_| look(view, cx, taught));
    d.ok("a card on an unmarked skill's pages isn't taught", before == Some((false, false)), format!("{before:?}"));
    let decision = json!({
        "title": "After the placement",
        "analysis": "Lesson 1's conversations were followed with ease; Lesson 2's are off this course's plan.",
        "states": [{ "answer": "Question 1", "state": "sound" }],
        "moves": [{ "move": "retire_atom", "plan": "Lesson 1 set aside as known; Lesson 2 dropped." }],
        "changes": { "retire": [{ "atom": "Follow Beginning Lesson 1", "as": "known" }, { "atom": "Follow Beginning Lesson 2", "as": "dropped" }] }
    });
    let (text, failed) = tool(d, vault, log, tutor, "record_decision", decision, cx).await;
    let (one_text, two_left) = (read(vault, &one.0), vault.join(&two.0).exists());
    let set_aside = learn::atom::Atom::parse(&one.0, &one_text).is_some_and(|a| a.skipped.is_some()) && !two_left;
    let after = d.until(8000, cx, |cx| look(view, cx, taught) == Some((true, false))).await.and_then(|_| look(view, cx, taught));
    d.ok(
        "a skill retired as known teaches the cards on its pages at once (its item never marked done); a dropped one's don't",
        !failed && set_aside && after == Some((true, false)),
        format!("{after:?}, failed {failed}, Lesson 2's note left {two_left}, Lesson 1's note: {one_text} / {text}"),
    );
    let store = crate::chat::Space::Learn.store_root();
    let id = learn::decision::parse_in(&read(vault, &learn::decision::path(folder)), &store)
        .into_iter()
        .find(|x| x.moves == ["retire_atom"])
        .map(|x| x.id);
    let undone = id.as_deref().map(|id| learn::decision::undo(vault, &store, folder, id));
    if let Some(Ok(written)) = &undone {
        crate::index::of(vault).touched(written.clone());
    }
    let reverted = d.until(8000, cx, |cx| look(view, cx, taught) == Some((false, false))).await.and_then(|_| look(view, cx, taught));
    d.ok(
        "undoing it brings the skill back unmarked: its cards untaught again",
        matches!(undone, Some(Ok(_))) && reverted == Some((false, false)),
        format!("{undone:?} {reverted:?}"),
    );
}

/// The made-up list: common words with their readings and English, two
/// without a gloss (する, はし), one already a card (食べる), in two lessons.
fn list() -> String {
    let rows = [
        ("食べる", "たべる", "to eat", 1),
        ("飲む", "のむ", "to drink", 1),
        ("水", "みず", "water", 1),
        ("本", "ほん", "book", 1),
        ("見る", "みる", "to see; to watch", 1),
        ("行く", "いく", "to go", 2),
        ("犬", "いぬ", "dog", 2),
        ("学校", "がっこう", "school", 2),
        ("先生", "せんせい", "teacher", 2),
        ("雨", "あめ", "rain", 2),
        ("する", "", "", 2),
        ("はし", "", "", 2),
    ];
    let mut out = String::from("Word,Reading,Meaning,Lesson\n");
    for (w, r, m, l) in rows {
        out.push_str(&format!("{w},{r},\"{m}\",{l}\n"));
    }
    out
}

pub async fn run(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, log: &Path, tutor: &str, cx: &mut AsyncApp) {
    // The pack: the real file, else the fixture.
    install_pack();
    let installed = INSTALLED.get().cloned().unwrap_or_else(|| Err("not installed".into()));
    d.ok(
        "the Japanese pack is installed from the check's support folder (the real file, else a fixture built there)",
        installed.is_ok() && learn::pack::registry().get("japanese").is_some(),
        format!("{installed:?}"),
    );
    let Ok((_, fixture)) = installed else { return };
    log::info!("learn: the Japanese pack is the {}", if fixture { "fixture" } else { "real file" });
    let pack = learn_japanese::installed().expect("installed");

    let folder = format!("Learning/{TITLE}");
    let lesson_path = format!("{folder}/{TITLE}.md");
    let today = chrono::Local::now().date_naive();
    put(
        vault,
        &lesson_path,
        &learn::lesson::new_note(
            TITLE,
            "Read and say common Japanese words",
            learn::lesson::Pace { minutes: Some(20), finish_by: None },
            None,
            today,
        ),
    );
    let skill_path = format!("{folder}/Atoms/Skills/Read the Japanese check book.md");
    put(
        vault,
        &skill_path,
        &format!(
            "---\ntype: skill-atom\nlesson: \"[[{TITLE}]]\"\nbloom: remember\ncontent:\n  - kind: reading\n    source: \"[[Japanese check book.pdf]]\"\n    range: \"pp. 1–20\"\n---\n# Read the Japanese check book\n\nIts first lesson's words.\n"
        ),
    );
    let scans = look(view, cx, |p, _| p.scans);
    crate::index::of(vault).touched([lesson_path.clone(), skill_path.clone()]);
    scanned(d, view, scans, cx).await;

    // lookup_word: jmdict-simplified's shape, with pitch, frequency, examples and kanji.
    let (text, failed) =
        tool(d, vault, log, tutor, "lookup_word", json!({ "word": "taberu", "examples_for_sense": 0, "kanji": true }), cx).await;
    let found: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let word = &found["words"][0];
    d.ok(
        "lookup_word finds 食べる by its romaji: jmdict-simplified's entry with its pitch, frequency, card id and a sense's examples",
        !failed
            && word["id"] == "1358280"
            && word["cardId"] == "jmdict-1358280"
            && word["kana"][0]["text"] == "たべる"
            && word["sense"][0]["gloss"][0]["text"] == "to eat"
            && word["pitch"][0]["drop"] == 2
            && word["frequencyRank"].is_number()
            && found["examples"]["sentences"].as_array().is_some_and(|s| !s.is_empty()),
        text.chars().take(600).collect::<String>(),
    );
    let (text, failed) = tool(d, vault, log, tutor, "lookup_word", json!({ "word": "食", "senses": 1 }), cx).await;
    d.ok(
        "lookup_word refuses a key it doesn't take, naming those it does",
        failed && text.contains("word, id, examples_for_sense, kanji, limit"),
        &text,
    );
    let (text, _) = tool(d, vault, log, tutor, "lookup_word", json!({ "word": "食べる", "kanji": true }), cx).await;
    let k: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    d.ok(
        "lookup_word gives a kanji's KANJIDIC2 data on request (its stroke count, no outlines)",
        k["kanji"][0]["literal"] == "食" && k["kanji"][0]["strokeCount"] == 9 && k["kanji"][0].get("strokes").is_none(),
        text.chars().take(400).collect::<String>(),
    );

    // A deck with pack: japanese, its card from the pack (as the tutor makes it from lookup_word).
    let reading = word["kana"][0]["text"].as_str().unwrap_or("").to_owned();
    let drop = word["pitch"][0]["drop"].as_u64().unwrap_or(0);
    let gloss = word["sense"][0]["gloss"]
        .as_array()
        .map(|g| g.iter().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join("; "))
        .unwrap_or_default();
    let deck_args = json!({
        "deck": "Lesson 1 words",
        "pack": "japanese",
        "taught_in": "[[Japanese check book.pdf#page=3]]",
        "fields": ["word", "reading", "meaning", "pitch"],
        "reviews": [
            { "name": "recognition", "front": ["word"], "back": ["reading", "meaning", "pitch"] },
            { "name": "reading", "kind": "reading", "front": ["word"], "back": ["reading"] },
            { "name": "pitch", "kind": "pitch", "front": ["word"], "back": ["pitch"] },
            { "name": "pitch-listen", "kind": "pitch-listen", "front": ["word"], "back": ["pitch"] }
        ],
        "cards": [{ "id": "jmdict-1358280", "heading": "食べる", "fields": { "reading": reading, "pitch": drop.to_string() }, "senses": [{ "sense": 0, "gloss": gloss }] }]
    });
    let mut wrong = deck_args.clone();
    wrong["pack"] = json!(Value::Null);
    wrong.as_object_mut().map(|o| o.remove("pack"));
    let (text, failed) = tool(d, vault, log, tutor, "write_deck", wrong, cx).await;
    d.ok(
        "write_deck refuses a pack's review kind on a deck without its pack",
        failed && text.contains("not reading") && text.contains("given with `pack`"),
        &text,
    );
    let scans = look(view, cx, |p, _| p.scans);
    let (text, failed) = tool(d, vault, log, tutor, "write_deck", deck_args, cx).await;
    let deck_path = format!("{folder}/Atoms/Decks/Lesson 1 words.md");
    let deck_text = read(vault, &deck_path);
    d.ok(
        "write_deck with pack: japanese writes the deck with the pack and its kinds, the card's id, reading, pitch and sense from the dictionary",
        !failed && learn::deck::Deck::parse(&deck_path, &deck_text).is_some_and(|x| x.pack.as_deref() == Some("japanese") && x.reviews.iter().any(|r| r.kind.id() == "pitch-listen")) && deck_text.contains("kind: pitch-listen") && deck_text.contains("## 食べる\nid: jmdict-1358280") && deck_text.contains("reading: たべる") && deck_text.contains("pitch: 2") && deck_text.contains("to eat"),
        format!("{text}\n{deck_text}"),
    );
    crate::index::of(vault).touched([deck_path.clone()]);
    scanned(d, view, scans, cx).await;
    // Card audio through write_deck (docs/learn-language-courses.md, "Card audio"): a clip that
    // isn't audio is refused; one not in the vault is written and reported.
    let audio_deck = |clip: &str| json!({ "deck": "Audio words", "taught_in": "[[Japanese check book.pdf#page=50]]", "fields": ["reading", "audio"], "reviews": [{ "name": "recognition", "front": ["word"], "back": ["reading", "audio"] }], "cards": [{ "id": "neko", "heading": "猫", "fields": { "reading": "ねこ", "audio": clip } }] });
    let (refused, refused_failed) = tool(d, vault, log, tutor, "write_deck", audio_deck("[[Audio/猫.ogg]]"), cx).await;
    let (text, failed) = tool(d, vault, log, tutor, "write_deck", audio_deck("[[Audio/猫.mp3]]"), cx).await;
    let audio_text = read(vault, &format!("{folder}/Atoms/Decks/Audio words.md"));
    d.ok(
        "write_deck takes an `audio` field and lists it on a review's back, refuses a clip that isn't mp3, m4a, aac, wav, aiff or flac, and reports one not in the vault",
        refused_failed && refused.contains("mp3, m4a, aac, wav, aiff or flac") && !failed && text.contains("not in the vault") && text.contains("猫: Audio/猫.mp3 isn't in the vault") && audio_text.contains("audio: \"[[Audio/猫.mp3]]\"") && audio_text.contains("back: [reading, audio]"),
        format!("{refused}\n{text}\n{audio_text}"),
    );
    // Written again, its reviews given and one card's clip changed: the reviews stay flow lists
    // (not `front: "[word]"`), the card's place stays a quoted link, and nothing else changes form.
    let form_deck = |clip: &str| json!({ "deck": "Form words", "reviews": [{ "name": "recognition", "front": ["word"], "back": ["reading", "meaning", "audio"] }], "cards": [{ "id": "mado", "heading": "窓", "taught_in": "[[Japanese check book.pdf#page=34]]", "fields": { "reading": "まど", "audio": clip } }] });
    let form_path = format!("{folder}/Atoms/Decks/Form words.md");
    let (first, first_failed) = tool(d, vault, log, tutor, "write_deck", form_deck("[[Audio/窓.mp3]]"), cx).await;
    let before = read(vault, &form_path);
    let (again, again_failed) = tool(d, vault, log, tutor, "write_deck", form_deck("[[Audio/窓 2.mp3]]"), cx).await;
    let (only, only_failed) = tool(
        d,
        vault,
        log,
        tutor,
        "write_deck",
        json!({ "deck": "Form words", "cards": [{ "id": "mado", "fields": { "audio": "[[Audio/窓 3.mp3]]" } }] }),
        cx,
    )
    .await;
    let after = read(vault, &form_path);
    d.ok(
        "write_deck writes reviews' sides as flow lists and keeps a card's quoted place; a clip-only update changes only the clip",
        !first_failed
            && !again_failed
            && !only_failed
            && before.contains("    front: [word]\n    back: [reading, meaning, audio]\n")
            && before.contains("taught_in: \"[[Japanese check book.pdf#page=34]]\"\n")
            && !before.contains("\"[word]\"")
            && after == before.replace("[[Audio/窓.mp3]]", "[[Audio/窓 3.mp3]]"),
        format!("{first}\n{again}\n{only}\n{before}\n---- after\n{after}"),
    );
    let li = look(view, cx, |p, _| p.library_for_test().lessons.iter().position(|l| l.lesson.title == TITLE)).unwrap_or(0);
    let (status, _) = tool(d, vault, log, tutor, "lesson_status", json!({}), cx).await;
    d.ok(
        "lesson_status ends with the pack's guide once a deck uses it",
        status.contains("## The Japanese pack (`pack: japanese`)") && status.contains("pitch-listen"),
        status.chars().rev().take(300).collect::<String>().chars().rev().collect::<String>(),
    );

    // Taught (Mark done reaches page 3), then its first look: furigana and the pitch graph.
    with(d, view, cx, |p, window, cx| p.open_skill(&skill_path, window, cx));
    d.frames(150, cx).await;
    with(d, view, cx, |p, _, cx| p.mark_content_done(0, cx));
    d.frames(60, cx).await;
    let atom = |name: &str| format!("{deck_path}#{name}");
    let _ = crate::learn::packs::japanese::render::drawn_for_test();
    with(d, view, cx, |p, window, cx| p.practise(&atom("食べる"), window, cx));
    d.frames(150, cx).await;
    let looking = look(view, cx, |p, _| p.first_look_for_test());
    let drawn = crate::learn::packs::japanese::render::drawn_for_test();
    d.ok(
        "a Japanese card's first look draws the word with furigana and its pitch graph",
        looking && drawn.iter().any(|l| l == "furigana 食[た]べる") && drawn.iter().any(|l| l == "pitch たべる 2"),
        format!("first look {looking}, drawn {drawn:?}"),
    );
    if fixture || drawn.iter().any(|l| l.starts_with("strokes")) {
        d.ok(
            "the first look gives each kanji's stroke count from the pack",
            drawn.iter().any(|l| l == "strokes 食 9"),
            format!("{drawn:?}"),
        );
    }
    d.shot("ja-first-look", None, cx).await;
    d.key(49, " ", 0);
    d.frames(120, cx).await;
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // reading: romaji typed with real keys, turned into kana as typed, graded, then rated.
    with(d, view, cx, |p, window, cx| p.practise(&atom("食べる · reading"), window, cx));
    d.frames(200, cx).await;
    let kind = look(view, cx, |p, cx| p.kind_for_test(cx).map(|k| k.0));
    d.ok("a reading review shows its own view (the pack's kind), not a flip card", kind.as_deref() == Some("reading"), format!("{kind:?}"));
    d.type_text("taberu");
    d.frames(120, cx).await;
    let typed = look(view, cx, |p, cx| p.kind_for_test(cx).map(|k| k.1["typed"].as_str().unwrap_or("").to_owned()));
    d.ok("romaji typed in the answer box turns into kana as it is typed", typed.as_deref() == Some("たべる"), format!("{typed:?}"));
    d.key(36, "\r", 0);
    d.frames(150, cx).await;
    let outcome = look(view, cx, |p, cx| p.kind_for_test(cx).and_then(|k| k.2));
    d.ok(
        "Return grades the reading: right, and the app suggests Good or Easy",
        outcome.as_ref().is_some_and(|o| {
            o.verdict == learn::typed::Verdict::Right && matches!(o.rating, learn::schedule::Rating::Good | learn::schedule::Rating::Easy)
        }),
        format!("{outcome:?}"),
    );
    d.shot("ja-reading", None, cx).await;
    // The learner's own rating: Hard, over the suggestion.
    d.key(19, "2", 0);
    let schedule = learn::deck::schedule_path(&deck_path);
    let rated = d
        .until(5000, cx, |_| read(vault, &schedule).lines().any(|l| l.contains("jmdict-1358280 · reading") && l.contains("reps=1")))
        .await
        .is_some();
    let logged_hard = d
        .until(3000, cx, |_| {
            let month = chrono::Local::now().format("%Y-%m").to_string();
            read(vault, &format!("{folder}/Review log {month}.md")).lines().any(|l| l.contains("[[食べる · reading]] · Hard"))
        })
        .await
        .is_some();
    d.ok("the learner's rating (Hard, over the app's suggestion) is the one written", rated && logged_hard, read(vault, &schedule));
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // pitch: a real click on a mora (た: the wrong one), shown against the right pattern.
    with(d, view, cx, |p, window, cx| p.practise(&atom("食べる · pitch"), window, cx));
    d.frames(200, cx).await;
    let at = target(view, "mora:0", cx);
    let _ = crate::learn::packs::japanese::render::drawn_for_test();
    match at {
        Some(at) => click(d, at, cx).await,
        None => d.ok("the pitch review draws its morae to click", false, "no target"),
    }
    d.frames(120, cx).await;
    let probe = look(view, cx, |p, cx| p.kind_for_test(cx));
    let drawn = crate::learn::packs::japanese::render::drawn_for_test();
    d.ok(
        "a click on た marks a fall after the first mora: wrong, Again suggested, and both graphs drawn (yours and the right one)",
        probe.as_ref().is_some_and(|(id, v, o)| {
            id == "pitch"
                && v["marked"] == 1
                && o.as_ref().is_some_and(|o| {
                    o.verdict == learn::typed::Verdict::Wrong
                        && o.rating == learn::schedule::Rating::Again
                        && o.summary.contains("nakadaka")
                })
        }) && drawn.iter().any(|l| l == "pitch たべる 1")
            && drawn.iter().any(|l| l == "pitch たべる 2"),
        format!("{probe:?} {drawn:?}"),
    );
    d.shot("ja-pitch", None, cx).await;
    // Return takes the suggestion.
    d.key(36, "\r", 0);
    let missed = d
        .until(5000, cx, |_| read(vault, &schedule).lines().any(|l| l.contains("jmdict-1358280 · pitch ·") && l.contains("reps=1")))
        .await
        .is_some();
    d.ok("Return takes the app's suggested rating (Again), written to the card's schedule", missed, read(vault, &schedule));
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // pitch-listen: the readings sung on each accent (measured), played and picked by real clicks.
    // SAFETY: the check's own process; nothing reads the variable concurrently.
    unsafe { std::env::set_var("NOTOLIBRA_TTS_SILENT", "20") };
    with(d, view, cx, |p, window, cx| p.practise(&atom("食べる · pitch-listen"), window, cx));
    d.frames(100, cx).await;
    let sung = d
        .until(60_000, cx, |cx| {
            look(view, cx, |p, cx| {
                p.kind_for_test(cx).is_some_and(|k| k.1["sung"].as_array().is_some_and(|s| !s.is_empty() && s.iter().all(|x| !x.is_null())))
            })
        })
        .await
        .is_some();
    d.frames(60, cx).await;
    let probe = look(view, cx, |p, cx| p.kind_for_test(cx).map(|k| k.1)).unwrap_or(Value::Null);
    let choices: Vec<u64> = probe["choices"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
    let each_ok = probe["sung"]
        .as_array()
        .is_some_and(|s| s.iter().all(|x| x["morae"].as_array().is_some_and(|m| m.len() == 3 && m.iter().all(|y| y["ok"] == true))));
    d.ok(
        "pitch-listen sings たべる on three accents that sound different (0, 1, 2), each mora's measured pitch high or low as its accent says",
        sung && choices == [0, 1, 2] && each_ok,
        probe["sung"].to_string(),
    );
    if let Some(at) = target(view, "play:0", cx) {
        click(d, at, cx).await;
    }
    d.key(19, "2", 0);
    d.frames(60, cx).await;
    let played = look(view, cx, |p, cx| p.kind_for_test(cx).map(|k| k.1["played"].clone()));
    d.ok(
        "each reading plays: a click on the first's button, the key 2 for the second",
        played.as_ref().is_some_and(|p| p == &json!([0, 1])),
        format!("{played:?}"),
    );
    let right = choices.iter().position(|&c| c == drop).unwrap_or(0);
    match target(view, &format!("pick:{right}"), cx) {
        Some(at) => click(d, at, cx).await,
        None => d.ok("pitch-listen draws a pick button per reading", false, "no target"),
    }
    d.frames(120, cx).await;
    let outcome = look(view, cx, |p, cx| p.kind_for_test(cx).and_then(|k| k.2));
    d.ok(
        "picking the reading with the right accent is right, Good suggested",
        outcome.as_ref().is_some_and(|o| o.verdict == learn::typed::Verdict::Right && o.rating == learn::schedule::Rating::Good),
        format!("{outcome:?}"),
    );
    d.shot("ja-pitch-listen", None, cx).await;
    d.key(36, "\r", 0);
    let heard = d
        .until(5000, cx, |_| read(vault, &schedule).lines().any(|l| l.contains("jmdict-1358280 · pitch-listen") && l.contains("reps=1")))
        .await
        .is_some();
    d.ok("its rating is written to the card's schedule", heard, read(vault, &schedule));
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // stroke: 十 written with real drags along its medians, one stroke out of order first.
    let kanji_path = format!("{folder}/Atoms/Decks/Kanji.md");
    let scans = look(view, cx, |p, _| p.scans);
    put(
        vault,
        &kanji_path,
        &format!(
            "---\ntype: memory-deck\nlesson: \"[[{TITLE}]]\"\npack: japanese\ntaught_in: \"[[Japanese check book.pdf#page=3]]\"\nfields: [kanji, meaning, on, kun]\nreviews:\n  - name: recognition\n    front: [kanji]\n    back: [meaning, on, kun]\n  - name: stroke\n    kind: stroke\n    front: [meaning]\n    back: [kanji]\n---\n\n## 十\nid: kanji-十\nmeaning: ten\non: ジュウ\nkun: とお\n"
        ),
    );
    crate::index::of(vault).touched([kanji_path.clone()]);
    scanned(d, view, scans, cx).await;
    with(d, view, cx, |p, window, cx| p.practise(&format!("{kanji_path}#十 · stroke"), window, cx));
    d.frames(200, cx).await;
    let probe = || move |p: &LearnPane, cx: &App| p.kind_for_test(cx);
    let started = look(view, cx, probe());
    let medians: Vec<Vec<[i32; 2]>> =
        pack.data.kanji('十').map(|c| c.strokes.iter().map(|s| s.median.clone()).collect()).unwrap_or_default();
    let boxed = started.as_ref().map(|k| k.1["box"].clone()).unwrap_or(Value::Null);
    d.ok(
        "a stroke review shows its writing box for the card's kanji",
        started.as_ref().is_some_and(|k| k.0 == "stroke" && k.1["characters"] == "十" && k.1["strokes"] == 2)
            && boxed.is_array()
            && medians.len() == 2,
        format!("{started:?}"),
    );
    // The vertical stroke first: wrong order.
    drag_path(d, &on_box(&boxed, &medians[1]), cx).await;
    let after_wrong = look(view, cx, probe()).map(|k| k.1).unwrap_or(Value::Null);
    d.ok(
        "the second stroke drawn first is refused as out of order, nothing accepted",
        after_wrong["next"] == 0
            && after_wrong["mistakes"] == 1
            && after_wrong["last_miss"].as_str().is_some_and(|m| m.contains("wrong order")),
        after_wrong.to_string(),
    );
    drag_path(d, &on_box(&boxed, &medians[0]), cx).await;
    let after_one = look(view, cx, probe()).map(|k| k.1).unwrap_or(Value::Null);
    drag_path(d, &on_box(&boxed, &medians[1]), cx).await;
    d.frames(120, cx).await;
    let done = look(view, cx, probe());
    d.ok(
        "then each stroke drawn in order along its median is accepted, and the app grades it Hard for the one mistake",
        after_one["next"] == 1
            && done.as_ref().is_some_and(|k| {
                k.1["done"] == true && k.1["suggested"] == "Hard" && k.2.as_ref().is_some_and(|o| o.rating == learn::schedule::Rating::Hard)
            }),
        format!("{after_one} / {done:?}"),
    );
    d.shot("ja-stroke", None, cx).await;
    d.key(36, "\r", 0);
    let kanji_schedule = learn::deck::schedule_path(&kanji_path);
    let wrote = d
        .until(5000, cx, |_| read(vault, &kanji_schedule).lines().any(|l| l.contains("kanji-十 · stroke") && l.contains("reps=1")))
        .await
        .is_some();
    d.ok("Return takes the stroke review's grade, written to the kanji's schedule", wrote, read(vault, &kanji_schedule));
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(40, cx).await;

    // import_deck with pack: japanese on a made-up list, then resolve_links.
    put(vault, LIST, &list());
    let base = json!({
        "path": format!("[[{}]]", LIST.rsplit('/').next().unwrap_or(LIST)),
        "heading": "Word",
        "fields": { "reading": "Reading" },
        "list_gloss": "Meaning",
        "unit_column": "Lesson",
        "deck": "Lesson {unit} words",
        "requires": ["Read the Japanese check book"],
        "pack": "japanese",
        "reviews": [
            { "name": "recognition", "front": ["word"], "back": ["reading", "meaning", "pitch"] },
            { "name": "reading", "kind": "reading", "front": ["word"], "back": ["reading"] },
            { "name": "pitch", "kind": "pitch", "front": ["word"], "back": ["pitch"] }
        ]
    });
    let mut dry = base.clone();
    dry["dry_run"] = json!(true);
    let (dry_text, failed) = tool(d, vault, log, tutor, "import_deck", dry, cx).await;
    d.ok(
        "import_deck's dry run through the Japanese pack reports its links and writes nothing",
        !failed
            && dry_text.contains("Would import 12 rows")
            && dry_text.contains("Links through the pack:")
            && dry_text.contains("id: jmdict-1169870")
            && dry_text.contains("Nothing was written"),
        dry_text.chars().take(900).collect::<String>(),
    );
    let (text, failed) = tool(d, vault, log, tutor, "import_deck", base.clone(), cx).await;
    let library = learn::library::Library::scan(vault, today);
    let data = library.lessons.iter().find(|l| l.lesson.title == TITLE).cloned().unwrap_or_default();
    let two = data.decks.iter().find(|x| x.title == "Lesson 2 words");
    let one = data.decks.iter().find(|x| x.title == "Lesson 1 words");
    let inu = two.and_then(|x| x.cards.iter().find(|c| c.heading == "犬"));
    d.ok(
        "import_deck links sure rows to JMdict: the card's id, reading, pitch and sense in JMdict's wording; 食べる, already a card, is kept and not copied",
        !failed && inu.is_some_and(|c| c.id.starts_with("jmdict-") && c.field("pitch").is_some() && c.senses().iter().any(|s| s.gloss.contains("dog"))) && one.is_some_and(|x| x.cards.iter().filter(|c| c.heading == "食べる").count() == 1 && x.cards.len() >= 4),
        format!("{text}\n{}", two.map(|x| read(vault, &x.path)).unwrap_or_default().chars().take(1200).collect::<String>()),
    );
    let record_path = learn::list::record::path(&folder, LIST);
    let record = learn::list::record::Record::parse(&record_path, &read(vault, &record_path)).unwrap_or_default();
    let pending = record.pending.clone();
    d.ok(
        "rows without a gloss (する, はし) are uncertain, pending with their candidates",
        pending.len() >= 2 && text.contains("uncertain"),
        format!("{pending:?}\n{text}"),
    );
    let (batch, failed) = tool(d, vault, log, tutor, "resolve_links", json!({ "list": LIST }), cx).await;
    d.ok(
        "resolve_links without choices lists the uncertain rows with their candidates (jmdict ids)",
        !failed && batch.contains("jmdict-"),
        batch.chars().take(800).collect::<String>(),
    );
    // The deck builder's choices: each pending row's first candidate, its first sense.
    let deck_cards: Vec<(String, String)> =
        data.decks.iter().flat_map(|x| x.cards.iter().map(|c| (c.id.clone(), c.heading.clone()))).collect();
    let mut choices = Vec::new();
    for (_, id) in &pending {
        let heading = deck_cards.iter().find(|(i, _)| i == id).map(|(_, h)| h.clone()).unwrap_or_else(|| id.clone());
        let row = learn::pack::Row { line: 0, heading: &heading, fields: &[], gloss: None };
        if let learn::pack::Link::Uncertain { candidates, .. } = learn::pack::Linker::link(pack.as_ref(), &row)
            && let Some(first) = candidates.first()
        {
            choices.push(json!({ "card": heading, "entry": first.id, "senses": [first.senses.first().map(|s| s.0.clone()).unwrap_or_else(|| "0".into())], "reason": "the commonest entry, its first sense" }));
        }
    }
    let (text, failed) = tool(d, vault, log, tutor, "resolve_links", json!({ "list": LIST, "choices": choices }), cx).await;
    let record = learn::list::record::Record::parse(&record_path, &read(vault, &record_path)).unwrap_or_default();
    let library = learn::library::Library::scan(vault, today);
    let data = library.lessons.iter().find(|l| l.lesson.title == TITLE).cloned().unwrap_or_default();
    let suru = data.decks.iter().flat_map(|x| x.cards.iter()).find(|c| c.heading == "する");
    d.ok(
        "resolve_links takes the chosen entries: no row pending, する's card has its JMdict id and the chosen sense",
        !failed
            && record.pending.is_empty()
            && suru.is_some_and(|c| c.id.starts_with("jmdict-") && !c.senses().is_empty() && !c.needs_sense()),
        format!("{text}\n{:?}", suru),
    );
    let _ = li;
    placement_teaches(d, view, vault, log, tutor, &folder, cx).await;
    // The lesson and list go; the pack stays installed for the rest of the run.
    let _ = std::fs::remove_dir_all(vault.join(&folder));
    let _ = std::fs::remove_file(vault.join(LIST));
    crate::index::of(vault).touched([lesson_path]);
}
