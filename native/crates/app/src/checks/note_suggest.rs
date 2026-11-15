//! Note suggestions' hidden check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_SUGGEST_TEST=1`), in an off-screen window on a scratch vault
//! (`/tmp/notolibra-suggest-test-<pid>/Vault`) with the fake Claude Code and
//! Codex (`fake-claude` and `fake-codex` beside this executable, or
//! `NOTOLIBRA_CLAUDE_PATH` and `NOTOLIBRA_CODEX_PATH`; `cargo build -p
//! chat_runtime --bins`). They answer with the prompt's last
//! `TITLE[words]`, `TAGS[a,b]` and `RELATED[A|B]`. No model is called and
//! nothing outside the scratch folder is written.
//!
//! A unique note asks for suggestions: one ephemeral, tool-less run of the
//! small model outside the vault; the title after the ID, tags in the
//! vault's spelling (new ones marked, the unique-note tag left out), related
//! notes among real ones only. Nothing is written until a chip is clicked:
//! a dismissed tag writes nothing; an accepted tag and related note join
//! their lists in the template's YAML style; the accepted title renames the
//! file to `<ID> <title>.md` and rewrites a link to it; Dismiss writes
//! nothing; every suggestion offered, and what became of it, is recorded in
//! the vault's feedback file. Also: Cancel drops a slow answer, a failure shows, a note
//! without frontmatter gets some for its tag, Codex runs read-only and
//! ephemeral, and typing in a long unique note asks nothing by itself.
//! Pictures: `native-suggest-<suggestions|running|failed|plain>.png`.

use crate::checks::code::check::Driver;
use crate::note_pane::NotePane;
use crate::note_suggest::SuggestState;
use crate::properties::SuggestionKind;
use crate::workspace::{LinkOptions, PaneWorkspace};
use gpui_kit::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The scratch vault's feedback record, a JSON object per line.
fn feedback(vault: &Path) -> Vec<Value> {
    std::fs::read_to_string(vault.join(note_model::suggest::FEEDBACK_FILE))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-suggest-test-{}", std::process::id()))
}

const HEADER: &str =
    "---\ndate: \"2026-10-30\"\ntags:\n  - \"unique-note\"\n  - \"second-brain\"\naliases: []\nrelated:\n- \"[[2026-10-30]]\"\n---\n";

const UNIQUE: &str = "00-09 Meta/01 Inbox/202610301306.md";
const RENAMED: &str = "00-09 Meta/01 Inbox/202610301306 Native explainer chrome.md";
const SLOW: &str = "00-09 Meta/01 Inbox/202610301400.md";
const BROKEN: &str = "00-09 Meta/01 Inbox/202610301500.md";
const LONG: &str = "00-09 Meta/01 Inbox/202610301600.md";
const PLAIN: &str = "Notes/Plain idea.md";
const ALL: &str = "00-09 Meta/01 Inbox/202610301700.md";
const ALL_RENAMED: &str = "00-09 Meta/01 Inbox/202610301700 Accept everything.md";

pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(scratch_dir());
    let body = "Notes on the explainer chrome in the native app. The Text CRDT keeps merging edits from every view, and the chrome around the explainer should stay quiet while the reader works through the figures.\n\nTITLE[Native explainer chrome] TAGS[rust,#Editors,crdt,brand-new-one,unique-note] RELATED[Text CRDT|Gardening|Invented note]\n";
    let long: String = (0..12).map(|i| format!("Sentence {i} about the reading view and its margins keeps going. ")).collect();
    let files = [
        (UNIQUE.to_owned(), format!("{HEADER}{body}")),
        (SLOW.to_owned(), format!("{HEADER}A slow reply about soil. TITLEDELAY TITLE[Slow title]\n")),
        (BROKEN.to_owned(), format!("---\ntags:\n  - \"unique-note\"\n---\nNothing here yet. TITLEBROKEN\n")),
        (LONG.to_owned(), format!("{HEADER}{long}\n")),
        (
            ALL.to_owned(),
            format!("{HEADER}Everything here is worth keeping.\n\nTITLE[Accept everything] TAGS[rust,crdt] RELATED[Text CRDT]\n"),
        ),
        (
            PLAIN.to_owned(),
            "A plain idea about raised beds and soil.\n\nTITLE[Raised soil beds] TAGS[rust] RELATED[Gardening]\n".to_owned(),
        ),
        ("Notes/Text CRDT.md".into(), "---\ntags:\n  - \"editors\"\n---\nThe text CRDT merges every view's edits.\n".into()),
        ("Notes/Gardening.md".into(), "---\ntags:\n  - \"second-brain\"\n---\nRaised beds, soil and compost.\n".into()),
        ("Notes/Rust tips.md".into(), "---\ntags: [\"rust\"]\n---\nBorrowing and lifetimes.\n".into()),
        ("Notes/Links here.md".into(), "See [[202610301306]] for the chrome.\n".into()),
        ("Journal/2026-10-30.md".into(), "# Friday\n".into()),
    ];
    for (path, text) in files {
        let file = vault.join(path);
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        let _ = std::fs::write(file, text);
    }
    vault
}

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

fn runs(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["type"] == "title" || e["method"] == "exec")
        .collect()
}

fn arg_after<'a>(args: &'a [Value], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(Value::as_str)
}

async fn click(d: &Driver, at: Point<Pixels>, cx: &mut AsyncApp) {
    let modifiers = Modifiers::default();
    for event in [
        PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }),
        PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }),
        PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }),
    ] {
        d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
        d.draw();
    }
    d.frames(120, cx).await;
}

async fn open(d: &Driver, vault: &Path, path: &str, cx: &mut AsyncApp) -> Option<Entity<NotePane>> {
    let file = vault.join(path);
    let id = d
        .act(cx, |ws, window, cx| ws.open_note(&file, None, LinkOptions { keep: true, ..Default::default() }, None, false, window, cx))
        .flatten()?;
    d.frames(400, cx).await;
    d.read(cx, |ws, _| ws.note_view(&id))
}

fn state(pane: &Entity<NotePane>, cx: &mut AsyncApp) -> SuggestState {
    cx.update(|cx| pane.read(cx).suggestions_for_test(cx))
}

fn ready(pane: &Entity<NotePane>, cx: &mut AsyncApp) -> Option<crate::note_suggest::Suggestions> {
    match state(pane, cx) {
        SuggestState::Ready(s) => Some(s),
        _ => None,
    }
}

async fn suggest(d: &Driver, pane: &Entity<NotePane>, cx: &mut AsyncApp) {
    let pane = pane.clone();
    d.with_window(cx, |_, cx| pane.update(cx, |pane, cx| pane.suggest(cx)));
    d.frames(60, cx).await;
}

fn chip(pane: &Entity<NotePane>, kind: SuggestionKind, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    cx.update(|cx| pane.read(cx).properties().read(cx).suggestion_bounds_for_test(kind))
}

/// The chip's text (accept) or its × (dismiss).
async fn press(d: &Driver, pane: &Entity<NotePane>, kind: SuggestionKind, accept: bool, cx: &mut AsyncApp) -> bool {
    let Some(b) = chip(pane, kind, cx) else { return false };
    let y = b.origin.y + b.size.height / 2.;
    let x = if accept { b.origin.x + px(14.) } else { b.origin.x + b.size.width - px(11.) };
    click(d, point(x, y), cx).await;
    true
}

/// The title and the strip, for a picture.
fn header_bounds(pane: &Entity<NotePane>, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    cx.update(|cx| {
        let properties = pane.read(cx).properties();
        let properties = properties.read(cx);
        let strip = properties.suggestions_bounds_for_test()?;
        let title = properties.title_bounds_for_test();
        let top = title.origin.y.min(strip.origin.y) - px(16.);
        let left = strip.origin.x - px(24.);
        Some(Bounds {
            origin: point(left, top),
            size: size(strip.size.width + px(48.), strip.origin.y + strip.size.height - top + px(70.)),
        })
    })
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("suggest", workspace, window, path, cx) else {
        log::error!("suggest: no window");
        return;
    };
    let (Some(claude), Some(codex)) = (crate::checks::chat::check::fake_claude(), crate::checks::chat::check::fake_codex()) else {
        log::error!("suggest: FAIL no fake-claude or fake-codex (build them with `cargo build -p chat_runtime --bins`)");
        return;
    };
    let scratch = scratch_dir();
    let (claude_log, codex_log) = (scratch.join("claude.jsonl"), scratch.join("codex.jsonl"));
    // SAFETY: set before anything reads them; nothing reads them concurrently.
    unsafe {
        std::env::set_var("NOTOLIBRA_CHAT_STORE", scratch.join("chats"));
        std::env::set_var("NOTOLIBRA_CLAUDE_PATH", &claude);
        std::env::set_var("NOTOLIBRA_CODEX_PATH", &codex);
        std::env::set_var("FAKE_CLAUDE_LOG", &claude_log);
        std::env::set_var("FAKE_CODEX_LOG", &codex_log);
    }
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let index = crate::index::of(&vault);
    let indexed = d.until(5000, cx, |_| index.ready()).await.is_some();
    d.ok("the vault is indexed", indexed, "not ready");

    // ---- a unique note: suggestions on demand, nothing written ----
    let Some(pane) = open(&d, &vault, UNIQUE, cx).await else {
        d.ok("the unique note opens", false, "no note view");
        d.summary();
        return;
    };
    let before = read(&vault, UNIQUE);
    d.ok(
        "nothing is suggested before it is asked for",
        state(&pane, cx) == SuggestState::Idle && runs(&claude_log).is_empty(),
        format!("{:?}", state(&pane, cx)),
    );
    suggest(&d, &pane, cx).await;
    let arrived = d.until(15000, cx, |cx| ready(&pane, cx).is_some()).await.is_some();
    d.ok("suggestions appear for the unique note", arrived, format!("{:?}", state(&pane, cx)));
    let shown = ready(&pane, cx).unwrap_or_default();
    d.ok(
        "the title goes after the ID",
        shown.title.as_deref() == Some("202610301306 Native explainer chrome"),
        format!("{:?}", shown.title),
    );
    let tags: Vec<(String, bool)> = shown.tags.iter().map(|t| (t.name.clone(), t.existing)).collect();
    d.ok(
        "tags take the vault's spelling, new ones are marked, the unique-note tag is left out",
        tags == [("rust".into(), true), ("editors".into(), true), ("crdt".into(), false), ("brand-new-one".into(), false)],
        format!("{tags:?}"),
    );
    let related: Vec<(String, String)> = shown.related.iter().map(|r| (r.title.clone(), r.link.clone())).collect();
    d.ok(
        "related notes are real notes only, as links",
        related == [("Text CRDT".into(), "[[Text CRDT]]".into()), ("Gardening".into(), "[[Gardening]]".into())],
        format!("{related:?}"),
    );
    let first = runs(&claude_log).into_iter().next().unwrap_or_default();
    let args = first["args"].as_array().cloned().unwrap_or_default();
    let cwd = first["cwd"].as_str().unwrap_or_default().to_owned();
    d.ok(
        "one tool-less, unsaved run of Claude's small model, outside the vault",
        runs(&claude_log).len() == 1
            && arg_after(&args, "--model") == Some("haiku")
            && arg_after(&args, "--tools") == Some("")
            && args.iter().any(|a| a == "--no-session-persistence")
            && arg_after(&args, "--json-schema").is_some_and(|s| s.contains("\"related\""))
            && !cwd.is_empty()
            && !Path::new(&cwd).starts_with(&vault),
        format!("{args:?} in {cwd}"),
    );
    let prompt = first["prompt"].as_str().unwrap_or_default();
    d.ok(
        "the prompt carries the note, both lists of the vault's tags (with profile reasons) and the candidates with their kind and length",
        prompt.contains("Native explainer chrome")
            && prompt.contains("the likeliest first (notes using each; why it may fit):\n- editors (1; like your notes with it, named in this note)\n- rust (1; a little like your notes with it, named in this note)\n")
            && prompt.contains("Tags used lately and often (notes using each; last used):\n- rust (1; today)\n")
            && prompt.contains("- Text CRDT | written note, ")
            && prompt.contains("- Gardening | written note, ")
            && prompt.contains("named by its ID, 202610301306"),
        prompt.split("The vault's existing tags").nth(1).unwrap_or(prompt).chars().take(1200).collect::<String>(),
    );
    d.frames(300, cx).await;
    let bounds = header_bounds(&pane, cx);
    d.shot("suggestions", bounds, cx).await;
    d.ok("nothing is written until a suggestion is accepted", read(&vault, UNIQUE) == before, "the file changed");

    // ---- dismissing one ----
    let pressed = press(&d, &pane, SuggestionKind::Tag(3), false, cx).await;
    d.frames(700, cx).await;
    let tags_left: Vec<String> = ready(&pane, cx).map(|s| s.tags.iter().map(|t| t.name.clone()).collect()).unwrap_or_default();
    d.ok(
        "a dismissed tag goes and nothing is written",
        pressed && tags_left == ["rust", "editors", "crdt"] && read(&vault, UNIQUE) == before,
        format!("{tags_left:?}"),
    );

    // ---- accepting a tag and a related note ----
    let pressed = press(&d, &pane, SuggestionKind::Tag(0), true, cx).await;
    let tagged = d.until(3000, cx, |_| read(&vault, UNIQUE).contains("  - \"second-brain\"\n  - \"rust\"\naliases")).await.is_some();
    d.ok("an accepted tag joins the tags list in its style", pressed && tagged, read(&vault, UNIQUE));
    let pressed = press(&d, &pane, SuggestionKind::Related(0), true, cx).await;
    let linked =
        d.until(3000, cx, |_| read(&vault, UNIQUE).contains("related:\n- \"[[2026-10-30]]\"\n- \"[[Text CRDT]]\"\n---")).await.is_some();
    d.ok("an accepted related note joins related as a link", pressed && linked, read(&vault, UNIQUE));
    let shown_tags = cx.update(|cx| pane.read(cx).properties().read(cx).value_for_test("tags")).unwrap_or_default();
    d.ok("Properties shows the accepted tag at once", shown_tags.contains("rust"), &shown_tags);

    // ---- accepting the title: the file is renamed and links follow ----
    let pressed = press(&d, &pane, SuggestionKind::Title, true, cx).await;
    let renamed =
        d.until(5000, cx, |cx| !cx.update(|cx| pane.read(cx).renaming_for_test()) && vault.join(RENAMED).is_file()).await.is_some();
    d.ok(
        "accepting the title renames the file to <ID> <title>.md",
        pressed && renamed && !vault.join(UNIQUE).exists(),
        format!("{:?}", cx.update(|cx| pane.read(cx).open_path())),
    );
    let backlink = read(&vault, "Notes/Links here.md");
    // The rename writes a vault path, as renames always have (`note_model::rename`).
    d.ok(
        "a link to the note is rewritten",
        backlink.contains("[[/00-09 Meta/01 Inbox/202610301306 Native explainer chrome]]") && !backlink.contains("[[202610301306]]"),
        &backlink,
    );
    // The note's title field shows the new name at once (the rename wasn't typed there).
    let properties = cx.update(|cx| pane.read(cx).properties());
    d.frames(30, cx).await;
    let title = d.with_window(cx, |window, cx| properties.read(cx).title_for_test(window, cx)).map(|t| t.0);
    d.ok(
        "the note's title shows the accepted title at once",
        title.as_deref() == Some("202610301306 Native explainer chrome"),
        format!("{title:?}"),
    );
    let moved = read(&vault, RENAMED);
    d.ok("the renamed note keeps what was accepted", moved.contains("  - \"rust\"") && moved.contains("- \"[[Text CRDT]]\""), &moved);

    // ---- Dismiss: the rest go, nothing written ----
    let left = ready(&pane, cx).map(|s| (s.title.is_none(), s.tags.len(), s.related.len()));
    d.ok("the rest stay after accepting some", left == Some((true, 2, 1)), format!("{left:?}"));
    let before = read(&vault, RENAMED);
    let properties = cx.update(|cx| pane.read(cx).properties());
    d.with_window(cx, |_, cx| properties.update(cx, |p, cx| p.dismiss_remaining_suggestions(cx)));
    d.frames(900, cx).await;
    d.ok(
        "Dismiss removes the rest and writes nothing",
        state(&pane, cx) == SuggestState::Idle && read(&vault, RENAMED) == before,
        format!("{:?}", state(&pane, cx)),
    );

    // ---- the feedback record: what was offered and what became of each ----
    let expected = [
        ("offered", "title", "202610301306 Native explainer chrome"),
        ("offered", "tag", "rust"),
        ("offered", "tag", "brand-new-one"),
        ("offered", "related", "Notes/Gardening.md"),
        ("dismissed", "tag", "brand-new-one"),
        ("accepted", "tag", "rust"),
        ("accepted", "related", "Notes/Text CRDT.md"),
        ("accepted", "title", "202610301306 Native explainer chrome"),
        ("dismissed", "tag", "editors"),
        ("dismissed", "tag", "crdt"),
        ("dismissed", "related", "Notes/Gardening.md"),
    ];
    let has = |lines: &[Value], (action, kind, value): (&str, &str, &str)| {
        lines.iter().any(|l| l["action"] == action && l["kind"] == kind && l["value"] == value && l["note"] == UNIQUE)
    };
    let recorded = d.until(3000, cx, |_| expected.iter().all(|e| has(&feedback(&vault), *e))).await.is_some();
    let lines = feedback(&vault);
    let offered_new = lines.iter().any(|l| l["action"] == "offered" && l["value"] == "brand-new-one" && l["new"] == true && l["rank"] == 3);
    let mine: Vec<&Value> = lines.iter().filter(|l| l["note"] == UNIQUE).collect();
    d.ok(
        "each suggestion offered, accepted and dismissed is recorded once in the vault's feedback file, nothing ignored",
        recorded && offered_new && mine.len() == 14 /* 7 offered, 7 answered */ && !mine.iter().any(|l| l["action"] == "ignored"),
        lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n"),
    );

    // ---- Accept all: every suggestion written, the note renamed, its title shown ----
    if let Some(all) = open(&d, &vault, ALL, cx).await {
        suggest(&d, &all, cx).await;
        let arrived = d.until(15000, cx, |cx| ready(&all, cx).is_some()).await.is_some();
        let properties = cx.update(|cx| all.read(cx).properties());
        d.with_window(cx, |_, cx| properties.update(cx, |p, cx| p.accept_all_suggestions(cx)));
        let renamed =
            d.until(5000, cx, |cx| !cx.update(|cx| all.read(cx).renaming_for_test()) && vault.join(ALL_RENAMED).is_file()).await.is_some();
        d.frames(30, cx).await;
        let text = read(&vault, ALL_RENAMED);
        let title = d.with_window(cx, |window, cx| properties.read(cx).title_for_test(window, cx)).map(|t| t.0);
        d.ok(
            "Accept all writes every tag and related note, renames the note and shows its new title, leaving no suggestions",
            arrived
                && renamed
                && text.contains("  - \"rust\"")
                && text.contains("  - \"crdt\"")
                && text.contains("[[Text CRDT]]")
                && title.as_deref() == Some("202610301700 Accept everything")
                && state(&all, cx) == SuggestState::Idle,
            format!("{title:?} {:?}\n{text}", state(&all, cx)),
        );
    }

    // ---- Cancel drops a slow answer ----
    if let Some(slow) = open(&d, &vault, SLOW, cx).await {
        let before = read(&vault, SLOW);
        suggest(&d, &slow, cx).await;
        d.ok("a request shows that it is running", state(&slow, cx) == SuggestState::Running, format!("{:?}", state(&slow, cx)));
        let bounds = header_bounds(&slow, cx);
        d.shot("running", bounds, cx).await;
        let properties = cx.update(|cx| slow.read(cx).properties());
        d.with_window(cx, |_, cx| properties.update(cx, |p, cx| p.clear_suggestions(cx)));
        d.wait(3800, cx).await;
        d.frames(200, cx).await;
        d.ok(
            "Cancel drops the answer when it comes",
            state(&slow, cx) == SuggestState::Idle && read(&vault, SLOW) == before,
            format!("{:?}", state(&slow, cx)),
        );
    }

    // ---- a failure shows ----
    if let Some(broken) = open(&d, &vault, BROKEN, cx).await {
        suggest(&d, &broken, cx).await;
        let failed = d.until(10000, cx, |cx| matches!(state(&broken, cx), SuggestState::Failed(_))).await.is_some();
        d.ok("a failed run says so", failed, format!("{:?}", state(&broken, cx)));
        let bounds = header_bounds(&broken, cx);
        d.shot("failed", bounds, cx).await;
    }

    // ---- a note without frontmatter, through Codex ----
    crate::chat::model_picker::set_new_chat_setting(Some(crate::chat::model_picker::ModelChoice::chosen(
        chat_model::ProviderId::Codex,
        "gpt-6",
    )));
    if let Some(plain) = open(&d, &vault, PLAIN, cx).await {
        suggest(&d, &plain, cx).await;
        let arrived = d.until(15000, cx, |cx| ready(&plain, cx).is_some()).await.is_some();
        let shown = ready(&plain, cx).unwrap_or_default();
        d.ok(
            "a note without an ID gets the title alone",
            arrived && shown.title.as_deref() == Some("Raised soil beds"),
            format!("{shown:?}"),
        );
        let exec = runs(&codex_log).into_iter().next().unwrap_or_default();
        let args = exec["args"].as_array().cloned().unwrap_or_default();
        d.ok(
            "Codex runs ephemeral, read-only, with the small model and the schema",
            args.iter().any(|a| a == "--ephemeral")
                && arg_after(&args, "-s") == Some("read-only")
                && arg_after(&args, "--model") == Some(chat_runtime::titles::CODEX_TITLE_MODEL)
                && args.iter().any(|a| a == "--output-schema"),
            format!("{args:?}"),
        );
        d.frames(300, cx).await;
        let bounds = header_bounds(&plain, cx);
        d.shot("plain", bounds, cx).await;
        let pressed = press(&d, &plain, SuggestionKind::Tag(0), true, cx).await;
        let written = d.until(3000, cx, |_| read(&vault, PLAIN).starts_with("---\ntags:\n  - \"rust\"\n---\n")).await.is_some();
        d.ok(
            "a note without frontmatter gets some for an accepted tag",
            pressed && written && read(&vault, PLAIN).contains("A plain idea about raised beds"),
            read(&vault, PLAIN),
        );
    }
    crate::chat::model_picker::set_new_chat_setting(None);

    // ---- typing asks nothing by itself ----
    if let Some(long) = open(&d, &vault, LONG, cx).await {
        let before = runs(&claude_log).len() + runs(&codex_log).len();
        let editor = cx.update(|cx| long.read(cx).editor());
        d.with_window(cx, |window, cx| window.focus(&editor.read(cx).focus_handle(cx), cx));
        d.frames(100, cx).await;
        d.type_text(" more words about margins");
        d.wait(2500, cx).await;
        d.frames(200, cx).await;
        let after = runs(&claude_log).len() + runs(&codex_log).len();
        d.ok(
            "typing in a long unique note asks for nothing",
            state(&long, cx) == SuggestState::Idle && after == before && read(&vault, LONG).contains("about margins"),
            format!("{:?}, runs {before} → {after}", state(&long, cx)),
        );
    }

    text_generation_steps(&mut d, &vault, &claude_log, &codex_log, cx).await;
    d.summary();
}

/// A suggestion for the plain note; the last run's arguments and prompt.
async fn suggest_run(d: &Driver, vault: &Path, log: &Path, cx: &mut AsyncApp) -> Option<(Vec<Value>, String)> {
    let before = runs(log).len();
    let pane = open(d, vault, PLAIN, cx).await?;
    suggest(d, &pane, cx).await;
    d.until(15000, cx, |cx| ready(&pane, cx).is_some() && runs(log).len() > before).await?;
    let run = runs(log).into_iter().last()?;
    let pane = pane.clone();
    d.with_window(cx, |_, cx| pane.read(cx).properties().update(cx, |p, cx| p.clear_suggestions(cx)));
    Some((run["args"].as_array().cloned().unwrap_or_default(), run["prompt"].as_str().unwrap_or_default().to_owned()))
}

/// Settings → Text generation through clicks and keys: the note
/// suggestions model follows the text generation model unless chosen, its
/// own choice wins, the resets go back to the defaults, an unavailable
/// provider falls back, and the suggestion instructions reach the prompt.
async fn text_generation_steps(d: &mut Driver, vault: &Path, claude_log: &Path, codex_log: &Path, cx: &mut AsyncApp) {
    use crate::chat::model_picker::{self, TextFeature};
    use crate::settings_dialog::{TextPart, text_check};
    use chat_model::text_generation::TextModel;
    use chat_model::{ProviderId, ProviderState};
    const ESCAPE: u16 = 53;
    let opened = text_check::open(d, cx).await;
    // The dialog opened the chat hub: wait for its providers' models.
    let hub = || move |cx: &mut App| crate::appearance::vault(cx).map(Path::to_owned).and_then(|v| crate::chat::open_hub(&v, cx));
    let ready = d
        .until(10000, cx, |cx| {
            cx.update(|cx| {
                hub()(cx).is_some_and(|h| {
                    h.read(cx).service.codex.state == ProviderState::Ready && h.read(cx).service.claude.state == ProviderState::Ready
                })
            })
        })
        .await
        .is_some();
    d.frames(300, cx).await;
    let default = cx.update(|cx| model_picker::text_model(TextFeature::Text, cx));
    d.ok(
        "Settings → Text generation opens with the default: the small model of the provider new chats start on, nothing to reset",
        opened
            && ready
            && default == TextModel::default_for(ProviderId::Claude)
            && text_check::shown(d, TextFeature::Text, TextPart::Model, cx)
            && !text_check::shown(d, TextFeature::Text, TextPart::Reset, cx)
            && !text_check::shown(d, TextFeature::Suggestions, TextPart::Traits, cx),
        format!("opened {opened}, providers {ready}, {default:?}"),
    );
    d.shot("text-generation-default", text_check::bounds(d, cx), cx).await;
    let toggles = text_check::toggles(d, TextFeature::Text, TextPart::Model, cx).await;
    d.ok("the model trigger's second click closes the dropup it opened", toggles, format!("{:?}", text_check::popup(d, cx)));

    // The text generation model: Codex's "Fake model" from the dropup's search, then High effort.
    let chosen = text_check::choose_model(d, TextFeature::Text, "fake model", cx).await;
    let effort = text_check::choose_effort(d, TextFeature::Text, "high", cx).await;
    let saved = model_picker::text_model_setting(TextFeature::Text);
    let wanted = TextModel { provider: ProviderId::Codex, model: "fake-model".into(), effort: Some("high".into()) };
    d.ok(
        "the dropup's search and Return choose the text generation model, and the effort menu its effort",
        chosen && effort && saved.as_ref() == Some(&wanted),
        format!("{chosen} {effort} {saved:?}"),
    );
    text_check::close(d, cx).await;
    let run = suggest_run(d, vault, codex_log, cx).await;
    let args = run.as_ref().map(|r| r.0.clone()).unwrap_or_default();
    d.ok(
        "note suggestions follow the text generation model by default (its model and effort reach Codex)",
        arg_after(&args, "--model") == Some("fake-model")
            && args.iter().any(|a| a == "model_reasoning_effort=\"high\"")
            && args.iter().any(|a| a == "--ephemeral"),
        format!("{args:?}"),
    );

    // Their own model: Claude's Sonnet at Low, with the suggestion instructions typed in.
    text_check::open(d, cx).await;
    let chosen = text_check::choose_model(d, TextFeature::Suggestions, "sonnet", cx).await;
    let effort = text_check::choose_effort(d, TextFeature::Suggestions, "low", cx).await;
    let area = text_check::dialog(d, cx).and_then(|dialog| cx.update(|cx| dialog.read(cx).bounds_for_test("noteSuggestInstructions")));
    if let Some(area) = area {
        let at = point(area.left() + px(20.), area.top() + px(12.));
        d.with_window(cx, |window, cx| {
            for event in [
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
            ] {
                window.dispatch_event(event, cx);
            }
        });
        d.frames(150, cx).await;
        d.type_text("Prefer short tags for soil notes.");
        d.wait(900, cx).await;
        d.frames(150, cx).await;
    }
    let file = read(vault, ".second-brain/settings.md");
    d.ok(
        "Suggestion instructions typed into their text area are saved to the settings file",
        area.is_some() && file.contains("noteSuggestInstructions: Prefer short tags for soil notes."),
        file.lines().filter(|l| l.contains("Instructions")).collect::<Vec<_>>().join(" | "),
    );
    d.frames(200, cx).await;
    d.shot("text-generation", text_check::bounds(d, cx), cx).await;
    // The dropup open, then Escape closes it alone.
    text_check::click_part(d, TextFeature::Suggestions, TextPart::Model, cx).await;
    d.frames(200, cx).await;
    let open = text_check::popup(d, cx);
    d.shot("text-generation-picker", text_check::bounds(d, cx), cx).await;
    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(200, cx).await;
    let escaped = open == Some((TextFeature::Suggestions, TextPart::Model))
        && text_check::popup(d, cx).is_none()
        && text_check::dialog(d, cx).is_some();
    d.ok("Escape in the dropup closes it and leaves Settings open", escaped, format!("{open:?} then {:?}", text_check::popup(d, cx)));
    text_check::close(d, cx).await;
    let run = suggest_run(d, vault, claude_log, cx).await;
    let (args, prompt) = run.unwrap_or_default();
    d.ok(
        "the note suggestions model's own choice wins (Claude's Sonnet at Low), and its instructions reach the prompt",
        chosen
            && effort
            && arg_after(&args, "--model") == Some("claude-sonnet-5-5")
            && arg_after(&args, "--effort") == Some("low")
            && prompt.contains("Prefer short tags for soil notes."),
        format!("{chosen} {effort} {args:?}"),
    );

    // The resets: suggestions follow text generation again, which is the default again.
    text_check::open(d, cx).await;
    let own = text_check::click_part(d, TextFeature::Suggestions, TextPart::Reset, cx).await;
    let follows = model_picker::text_model_setting(TextFeature::Suggestions).is_none()
        && cx.update(|cx| model_picker::text_model(TextFeature::Suggestions, cx)) == wanted;
    let reset = text_check::click_part(d, TextFeature::Text, TextPart::Reset, cx).await;
    d.frames(150, cx).await;
    let back =
        model_picker::text_model_setting(TextFeature::Text).is_none() && !text_check::shown(d, TextFeature::Text, TextPart::Reset, cx);
    text_check::close(d, cx).await;
    let run = suggest_run(d, vault, claude_log, cx).await;
    let args = run.map(|r| r.0).unwrap_or_default();
    d.ok(
        "Reset puts each back: suggestions follow text generation, then text generation is Claude's small model again",
        own && follows && reset && back && arg_after(&args, "--model") == Some("haiku") && arg_after(&args, "--effort") == Some("low"),
        format!("{own} {follows} {reset} {back} {args:?}"),
    );

    // Claude signed out: an available provider's small model instead.
    if let Some(hub) = cx.update(|cx| hub()(cx)) {
        hub.update(cx, |hub, _| hub.service.claude = chat_model::ProviderStatus::failed(ProviderState::Unauthenticated, None));
    }
    let fallback = cx.update(|cx| model_picker::text_model(TextFeature::Suggestions, cx));
    let run = suggest_run(d, vault, codex_log, cx).await;
    let args = run.map(|r| r.0).unwrap_or_default();
    d.ok(
        "with the chosen provider signed out, suggestions use another provider's small model",
        fallback == TextModel::default_for(ProviderId::Codex)
            && arg_after(&args, "--model") == Some(chat_runtime::titles::CODEX_TITLE_MODEL)
            && args.iter().any(|a| a == "model_reasoning_effort=\"low\""),
        format!("{fallback:?} {args:?}"),
    );
    text_check::open(d, cx).await;
    d.frames(200, cx).await;
    d.shot("text-generation-fallback", text_check::bounds(d, cx), cx).await;
    text_check::close(d, cx).await;
    if let Some(hub) = cx.update(|cx| hub()(cx)) {
        hub.update(cx, |hub, _| hub.service.probe_provider(ProviderId::Claude));
    }
}
