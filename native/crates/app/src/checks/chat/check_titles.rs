//! Generated chat titles' hidden check (`NOTOLIBRA_CHAT_TEST=titles`), with
//! the fake Codex (it titles a chat with the prompt's last `TITLE[words]`;
//! `TITLEDELAY` waits 3 s): through real key and mouse events, a first
//! message sent with Enter keeps its words as the title until the generated
//! one arrives, and the conversation note is created under the generated
//! name; a rename made in the chat list while the title is generated wins
//! (Rename… in the row menu; it names the note); the row menu's Regenerate title renames the chat
//! and leaves the note's file name; Settings → Chat has the switch.

use crate::checks::chat::check::*;
use crate::checks::code::check::CMD;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

const DOWN: u16 = 125;
const RETURN: u16 = 36;

/// The chat's title and its note's path.
fn title_and_note(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> (String, Option<String>) {
    r.record(pane, cx).map(|t| (t.meta.title.clone(), t.meta.note.map(|n| n.path))).unwrap_or_default()
}

fn exec_runs(r: &Run) -> Vec<serde_json::Value> {
    r.log().into_iter().filter(|e| e["method"] == "exec").collect()
}

/// AppKit's synthetic events can't carry the right button, so the press goes to gpui.
async fn right_click(r: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
    r.d.with_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Right,
                position: at,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Right,
                position: at,
                modifiers: Default::default(),
                click_count: 1,
            }),
            cx,
        );
    });
    r.d.frames(250, cx).await;
}

async fn new_chat(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let pane = pane.clone();
    r.d.with_window(cx, |window, cx| pane.update(cx, |pane, cx| pane.new_chat(window, cx)));
    r.d.frames(150, cx).await;
}

/// The chat list shown (a drawer in a narrow pane).
async fn show_list(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    if !cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(400, cx).await;
}

async fn hide_list(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    if cx.update(|cx| pane.read(cx).chat_list_shown()) {
        pane.update(cx, |pane, cx| pane.toggle_chat_list(cx));
    }
    r.d.frames(300, cx).await;
}

pub async fn title_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // ---- a first message: provisional title, generated title, note named by it ----
    new_chat(r, pane, cx).await;
    let message = "help me lay out the garden beds TITLE[Garden Bed Layout]";
    r.focus(pane, cx);
    r.d.type_text(message);
    r.d.key(RETURN, "\r", 0);
    r.d.frames(30, cx).await;
    let (provisional, _) = title_and_note(r, pane, cx);
    r.d.ok("a new chat is first titled by its message", provisional == message, &provisional);
    let Some(chat) = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)) else {
        r.d.ok("the message made a chat", false, "no chat");
        return;
    };
    let titled = r.d.until(8000, cx, |cx| title_and_note(r, pane, cx).0 == "Garden Bed Layout").await.is_some();
    r.d.ok("the generated title replaces it, beside the reply", titled, title_and_note(r, pane, cx).0);
    r.d.until(8000, cx, |cx| title_and_note(r, pane, cx).1.is_some()).await;
    let (_, note) = title_and_note(r, pane, cx);
    let note = note.unwrap_or_default();
    r.d.ok(
        "the conversation note is created under the generated title",
        note.starts_with("Conversations/") && note.ends_with(" Garden Bed Layout.md") && r.vault.join(&note).is_file(),
        &note,
    );
    let runs = exec_runs(r);
    let flags = runs.first().and_then(|e| e["args"].as_array().cloned()).unwrap_or_default();
    let has = |flag: &str| flags.iter().any(|a| a == flag);
    r.d.ok(
        "the title is one ephemeral, read-only Codex run with the small model",
        runs.len() == 1
            && has("--ephemeral")
            && has("read-only")
            && has(chat_runtime::titles::CODEX_TITLE_MODEL)
            && has("model_reasoning_effort=\"low\""),
        format!("{} runs {flags:?}", runs.len()),
    );
    r.d.frames(200, cx).await;
    r.d.shot("title-generated", r.bounds(pane, cx), cx).await;

    // ---- a rename in the list while the title is generated wins ----
    new_chat(r, pane, cx).await;
    r.focus(pane, cx);
    r.d.type_text("TITLEDELAY plan the October budget TITLE[Generated budget]");
    r.d.key(RETURN, "\r", 0);
    r.d.frames(30, cx).await;
    let renamed_chat = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned)).unwrap_or_default();
    show_list(r, pane, cx).await;
    let row = cx.update(|cx| pane.read(cx).chat_row_bounds(&renamed_chat));
    if let Some(row) = row {
        // The row menu's Rename… (a double click in the drawer would open the chat first).
        right_click(r, row.center(), cx).await;
        // Rename… is the chat menu's first row (`chat_actions`, November 4, 2026).
        for _ in 0..1 {
            r.d.key(DOWN, "\u{F701}", 0);
            r.d.frames(40, cx).await;
        }
        r.d.key(RETURN, "\r", 0);
        r.d.frames(150, cx).await;
        r.d.key(0, "a", CMD);
        r.d.type_text("My budget");
        r.d.key(RETURN, "\r", 0);
        r.d.frames(100, cx).await;
    }
    let titling = cx.update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(&renamed_chat).is_some_and(|t| t.titling.is_some()));
    let renamed = cx
        .update(|cx| pane.read(cx).hub().read(cx).service.engine().thread(&renamed_chat).map(|t| t.record.meta.title.clone()))
        .unwrap_or_default();
    r.d.ok(
        "Rename… in the list renames the chat while its title is generated",
        row.is_some() && titling && renamed == "My budget",
        format!("{row:?} titling {titling} {renamed}"),
    );
    let settled =
        r.d.until(10_000, cx, |cx| {
            cx.update(|cx| {
                pane.read(cx)
                    .hub()
                    .read(cx)
                    .service
                    .engine()
                    .thread(&renamed_chat)
                    .is_some_and(|t| t.titling.is_none() && t.record.meta.note.is_some())
            })
        })
        .await
        .is_some();
    let (title, note) = cx
        .update(|cx| {
            pane.read(cx)
                .hub()
                .read(cx)
                .service
                .engine()
                .thread(&renamed_chat)
                .map(|t| (t.record.meta.title.clone(), t.record.meta.note.as_ref().map(|n| n.path.clone()).unwrap_or_default()))
        })
        .unwrap_or_default();
    r.d.ok(
        "the generated title doesn't overwrite the rename, and the note takes the user's name",
        settled && title == "My budget" && note.ends_with(" My budget.md"),
        format!("{title} {note}"),
    );
    hide_list(r, pane, cx).await;

    // ---- Regenerate title from the row menu: the chat only ----
    pane.update(cx, |pane, cx| pane.open_thread(Some(chat.clone()), cx));
    r.d.frames(300, cx).await;
    r.focus(pane, cx);
    r.d.type_text("and the compost heap too TITLE[Garden Beds and Compost]");
    r.d.key(RETURN, "\r", 0);
    r.idle_with(pane, 2, 8000, cx).await;
    r.d.frames(300, cx).await;
    show_list(r, pane, cx).await;
    let row = cx.update(|cx| pane.read(cx).chat_row_bounds(&chat));
    if let Some(row) = row {
        right_click(r, row.center(), cx).await;
        r.d.shot("title-menu", r.bounds(pane, cx), cx).await;
        // Rename…, Regenerate title.
        for _ in 0..2 {
            r.d.key(DOWN, "\u{F701}", 0);
            r.d.frames(40, cx).await;
        }
        r.d.key(RETURN, "\r", 0);
        r.d.frames(100, cx).await;
    }
    let regenerated = r.d.until(8000, cx, |cx| title_and_note(r, pane, cx).0 == "Garden Beds and Compost").await.is_some();
    let last = exec_runs(r).last().and_then(|e| e["prompt"].as_str().map(str::to_owned)).unwrap_or_default();
    r.d.ok(
        "the row menu's Regenerate title names the chat again from its conversation",
        row.is_some() && regenerated && last.contains("titled \"Garden Bed Layout\"") && last.contains("ASSISTANT:"),
        format!("{:?} {}", row, title_and_note(r, pane, cx).0),
    );
    r.d.until(4000, cx, |cx| title_and_note(r, pane, cx).1.is_some()).await;
    let (_, after) = title_and_note(r, pane, cx);
    let notes: Vec<String> = std::fs::read_dir(r.vault.join("Conversations"))
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    r.d.ok(
        "the note keeps its file name (no file is renamed or added)",
        after.as_deref() == Some(note_path_of(&notes, "Garden Bed Layout").as_str()) && !notes.iter().any(|n| n.contains("Compost")),
        format!("{after:?} {notes:?}"),
    );
    hide_list(r, pane, cx).await;

    // ---- Settings → Chat ----
    let settings = note_model::settings::Settings::default();
    let row = crate::settings_dialog::rows(&settings, None, crate::keymap::Mode::Regular, crate::keymap::Mode::Regular)
        .into_iter()
        .find(|row| row.id == "chatGeneratedTitles");
    r.d.ok(
        "Settings → Chat has “Name new chats for me”, on by default",
        row.is_some_and(|row| matches!(row.control, crate::settings_dialog::Control::Toggle { value: true, .. })),
        "no row",
    );

    text_model_steps(r, pane, cx).await;
}

/// A new chat's first message, and its title once generated.
async fn titled(r: &Run, pane: &Entity<ChatPane>, message: &str, title: &str, cx: &mut AsyncApp) -> bool {
    new_chat(r, pane, cx).await;
    r.focus(pane, cx);
    r.d.type_text(message);
    r.d.key(RETURN, "\r", 0);
    r.d.until(8000, cx, |cx| title_and_note(r, pane, cx).0 == title).await.is_some()
}

fn claude_titles() -> Vec<serde_json::Value> {
    let log = scratch_dir().join("claude.jsonl");
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|e| e["type"] == "title")
        .collect()
}

fn arg_after<'a>(args: &'a [serde_json::Value], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(serde_json::Value::as_str)
}

/// Settings → Text generation, through clicks and keys: the chosen model
/// and effort write the titles, whatever the chat's provider; an
/// unavailable provider falls back; Reset returns to the default.
async fn text_model_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    use crate::chat::model_picker::{self, TextFeature};
    use crate::settings_dialog::text_check;
    use chat_model::text_generation::TextModel;
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let opened = text_check::open(&r.d, cx).await;
    let ready =
        r.d.until(10000, cx, |cx| {
            cx.update(|cx| {
                hub.read(cx).service.claude.state == ProviderState::Ready && hub.read(cx).service.codex.state == ProviderState::Ready
            })
        })
        .await
        .is_some();
    let default = cx.update(|cx| model_picker::text_model(TextFeature::Text, cx));
    r.d.ok(
        "Settings → Text generation's default is the small model of the provider new chats start on (Codex here)",
        opened && ready && default == TextModel::default_for(ProviderId::Codex),
        format!("{opened} {ready} {default:?}"),
    );
    let chosen = text_check::choose_model(&r.d, TextFeature::Text, "fake model", cx).await;
    let effort = text_check::choose_effort(&r.d, TextFeature::Text, "high", cx).await;
    text_check::close(&r.d, cx).await;
    let done = titled(r, pane, "plan the porch paint TITLE[Porch Paint]", "Porch Paint", cx).await;
    let flags = exec_runs(r).last().and_then(|e| e["args"].as_array().cloned()).unwrap_or_default();
    r.d.ok(
        "the text generation model and effort chosen in Settings write the title (Codex: --model and model_reasoning_effort)",
        chosen
            && effort
            && done
            && arg_after(&flags, "--model") == Some("fake-model")
            && flags.iter().any(|a| a == "model_reasoning_effort=\"high\""),
        format!("{chosen} {effort} {done} {flags:?}"),
    );

    // Claude's Opus at Max: a Codex chat's title comes from Claude.
    text_check::open(&r.d, cx).await;
    let chosen = text_check::choose_model(&r.d, TextFeature::Text, "opus", cx).await;
    let effort = text_check::choose_effort(&r.d, TextFeature::Text, "max", cx).await;
    text_check::close(&r.d, cx).await;
    let before = claude_titles().len();
    let done = titled(r, pane, "fix the gutter TITLE[Gutter Repair]", "Gutter Repair", cx).await;
    let codex_chat = cx.update(|cx| pane.read(cx).settings_for_test(cx)).provider() == ProviderId::Codex;
    let runs = claude_titles();
    let flags = runs.last().and_then(|e| e["args"].as_array().cloned()).unwrap_or_default();
    r.d.ok(
        "a Codex chat's title is written by the chosen Claude model at its effort (--model, --effort)",
        chosen
            && effort
            && done
            && codex_chat
            && runs.len() == before + 1
            && arg_after(&flags, "--model") == Some("claude-opus-5-5")
            && arg_after(&flags, "--effort") == Some("max"),
        format!("{chosen} {effort} {done} codex chat {codex_chat} {flags:?}"),
    );

    // Claude signed out: Codex's small model instead.
    hub.update(cx, |hub, _| hub.service.claude = ProviderStatus::failed(ProviderState::Unauthenticated, None));
    let done = titled(r, pane, "sort the seed packets TITLE[Seed Packets]", "Seed Packets", cx).await;
    let flags = exec_runs(r).last().and_then(|e| e["args"].as_array().cloned()).unwrap_or_default();
    r.d.ok(
        "with the chosen provider signed out, the title falls back to an available provider's small model",
        done && arg_after(&flags, "--model") == Some(chat_runtime::titles::CODEX_TITLE_MODEL)
            && flags.iter().any(|a| a == "model_reasoning_effort=\"low\"")
            && claude_titles().len() == before + 1,
        format!("{done} {flags:?}"),
    );
    hub.update(cx, |hub, _| hub.service.probe_provider(ProviderId::Claude));
    r.d.until(5000, cx, |cx| cx.update(|cx| hub.read(cx).service.claude.state == ProviderState::Ready)).await;

    // Reset: the default again.
    text_check::open(&r.d, cx).await;
    let reset = text_check::click_part(&r.d, TextFeature::Text, crate::settings_dialog::TextPart::Reset, cx).await;
    text_check::close(&r.d, cx).await;
    let done = titled(r, pane, "water the ferns TITLE[Fern Watering]", "Fern Watering", cx).await;
    let flags = exec_runs(r).last().and_then(|e| e["args"].as_array().cloned()).unwrap_or_default();
    r.d.ok(
        "Reset returns titles to the default small model",
        reset
            && model_picker::text_model_setting(TextFeature::Text).is_none()
            && done
            && arg_after(&flags, "--model") == Some(chat_runtime::titles::CODEX_TITLE_MODEL)
            && claude_titles().len() == before + 1,
        format!("{reset} {done} {flags:?}"),
    );
}

fn note_path_of(names: &[String], title: &str) -> String {
    names.iter().find(|n| n.ends_with(&format!(" {title}.md"))).map(|n| format!("Conversations/{n}")).unwrap_or_default()
}
