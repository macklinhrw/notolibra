//! Any file attached (`NOTOLIBRA_CHAT_TEST=attachments`; docs/native-chat.md,
//! October 28, 2026), through real drop, key and mouse events, against the
//! fake Claude and fake Codex:
//!
//! - files dropped from outside the vault (a two-page PDF, an SVG, an RTF,
//!   a folder), a 51 MB file, a vault note and a picture: the files and the
//!   folder wait in the strip (the PDF's pages counted), the note becomes a
//!   chip, the picture joins the images and the large file is refused with
//!   a reason; nothing is copied into the vault;
//! - the draft keeps them across chats and in `chat-drafts.json`;
//! - × removes one and its staged copy;
//! - Enter on a Claude chat copies them into the chat's file folder and
//!   sends the PDF as a document block, every file named by path in the
//!   text (the RTF with its extracted text), and the folder as
//!   `--add-dir`; the staged copies go; the sent message shows them and a
//!   click opens one with the app's opener; the conversation note names
//!   them;
//! - a file pasted (Finder's ⌘C) attaches and goes to Codex by path.

use crate::checks::chat::check::*;
use crate::checks::code::check::CMD;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;
use std::path::Path;

const RETURN: u16 = 36;
const V: u16 = 9;

/// A PDF of `pages` empty pages with a correct cross-reference table.
fn pdf(pages: usize) -> Vec<u8> {
    let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_owned()];
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 3 + i)).collect();
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")));
    for _ in 0..pages {
        objects.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_owned());
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes());
    out
}

async fn drop_paths(r: &Run, at: Point<Pixels>, paths: Vec<PathBuf>, cx: &mut AsyncApp) {
    let paths = ExternalPaths(paths.into());
    for event in
        [FileDropEvent::Entered { position: at, paths }, FileDropEvent::Pending { position: at }, FileDropEvent::Submit { position: at }]
    {
        r.d.with_window(cx, |window, cx| window.dispatch_event(PlatformInput::FileDrop(event), cx));
        r.d.draw();
    }
    r.d.frames(200, cx).await;
}

fn files(pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> Vec<(String, PathBuf, Option<u32>)> {
    cx.update(|cx| pane.read(cx).draft_files())
}

fn names(list: &[(String, PathBuf, Option<u32>)]) -> Vec<String> {
    list.iter().map(|f| f.0.clone()).collect()
}

pub async fn attachment_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let outside = scratch_dir().join("Outside");
    let _ = std::fs::create_dir_all(outside.join("Photos"));
    let paper = outside.join("Paper.pdf");
    let _ = std::fs::write(&paper, pdf(2));
    let svg = outside.join("Drawing.svg");
    let _ = std::fs::write(&svg, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"/>");
    let rtf = outside.join("Letter.rtf");
    let _ = std::fs::write(&rtf, "{\\rtf1\\ansi Dear garden, the beans are up.}");
    let big = outside.join("Big.bin");
    let _ = std::fs::File::create(&big).and_then(|f| f.set_len(51 * 1024 * 1024));
    let picture = outside.join("shot.png");
    let _ = std::fs::write(&picture, png(90));
    let note = r.vault.join("Ideas/Garden.md");
    let vault_before = tree(&r.vault);

    // ---- a drop of everything ----
    pane.update(cx, |pane, cx| {
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Claude), model: Some(Some("claude-opus-5-5".into())), ..Default::default() },
            cx,
        )
    });
    r.focus(pane, cx);
    r.d.frames(200, cx).await;
    let bounds = r.bounds(pane, cx).unwrap_or_default();
    let at = point(bounds.center().x, bounds.bottom() - px(80.));
    drop_paths(
        r,
        at,
        vec![paper.clone(), svg.clone(), rtf.clone(), outside.join("Photos"), big.clone(), note.clone(), picture.clone()],
        cx,
    )
    .await;
    let waiting = files(pane, cx);
    let images = cx.update(|cx| pane.read(cx).draft_images());
    let chips: Vec<String> =
        cx.update(|cx| pane.read(cx).draft_records(cx)).iter().filter_map(|c| c.text("path").map(str::to_owned)).collect();
    let error = cx.update(|cx| pane.read(cx).image_error());
    r.d.ok(
        "a drop attaches outside files and a folder, the PDF's pages counted; a vault note becomes a chip, the picture an image",
        names(&waiting) == ["Paper.pdf", "Drawing.svg", "Letter.rtf", "Photos"]
            && waiting[0].2 == Some(2)
            && images == ["shot.png"]
            && chips == ["Ideas/Garden.md"],
        format!("{waiting:?} {images:?} {chips:?}"),
    );
    r.d.ok("a file over 50 MB is refused with a reason", error.as_deref() == Some("Big.bin is larger than 50 MB."), format!("{error:?}"));
    let staged = waiting.iter().take(3).all(|f| f.1.starts_with(crate::chat::store_root().join("chat-draft-files")) && f.1.is_file())
        && waiting[3].1 == outside.join("Photos");
    r.d.ok(
        "files are staged in the app's folder, the folder kept by path, nothing in the vault",
        staged && tree(&r.vault) == vault_before,
        format!("{waiting:?}"),
    );
    // The extracted text arrives off the UI thread.
    let rtf_text = PathBuf::from(format!("{}.txt", waiting[2].1.display()));
    r.d.until(5000, cx, |_| rtf_text.is_file()).await;
    r.d.ok(
        "an RTF's text is extracted beside it",
        std::fs::read_to_string(&rtf_text).is_ok_and(|t| t.contains("beans are up")),
        rtf_text.display(),
    );
    r.d.shot("attachments-strip", r.bounds(pane, cx), cx).await;

    // ---- the draft keeps them ----
    pane.update(cx, |pane, _| pane.write_drafts());
    let stored = std::fs::read(crate::chat::store_root().join("chat-drafts.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .unwrap_or_default();
    let listed = stored.as_object().is_some_and(|all| all.values().any(|d| d["files"].as_array().is_some_and(|f| f.len() == 4)));
    let shown = r.record(pane, cx).map(|t| t.meta.id.clone());
    let draft_chat = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    r.d.frames(100, cx).await;
    let away = files(pane, cx).is_empty();
    pane.update(cx, |pane, cx| pane.open_thread(draft_chat.clone(), cx));
    r.d.frames(150, cx).await;
    let back = names(&files(pane, cx));
    r.d.ok(
        "the draft keeps its files across chats and in chat-drafts.json",
        listed && away && back == ["Paper.pdf", "Drawing.svg", "Letter.rtf", "Photos"],
        format!("listed {listed} away {away} {back:?} {shown:?}"),
    );

    // ---- × removes one ----
    let svg_staged = waiting[1].1.clone();
    let svg_id = cx.update(|cx| pane.read(cx).draft_file_ids()).get(1).cloned().unwrap_or_default();
    let remove = cx.update(|cx| pane.read(cx).placed_for_test(&svg_id));
    if let Some(chip) = remove {
        // The × sits at the chip's right end.
        crate::checks::chat::check::keys::click(r, point(chip.right() - px(13.), chip.center().y), cx).await;
    }
    r.d.ok(
        "× takes a file out and deletes its staged copy",
        names(&files(pane, cx)) == ["Paper.pdf", "Letter.rtf", "Photos"] && !svg_staged.exists(),
        format!("{remove:?} {:?}", names(&files(pane, cx))),
    );

    // ---- sending to Claude ----
    let claude_log = scratch_dir().join("claude.jsonl");
    let before = log_of(&claude_log).iter().filter(|e| e["type"] == "message").count();
    // The note's chip goes; the words are typed.
    pane.update(cx, |pane, cx| pane.set_composer_text_for_test(String::new(), cx));
    r.focus(pane, cx);
    r.d.type_text("Compare these");
    r.d.key(RETURN, "\r", 0);
    let replied = r.idle_with(pane, 1, 8000, cx).await;
    let Some(record) = r.record(pane, cx) else {
        r.d.ok("the message is sent", false, "no chat");
        return;
    };
    let thread = record.meta.id.clone();
    let (folder, root) = cx.update(|cx| {
        let store = pane.read(cx).hub().read(cx).service.store();
        (store.files_dir(&thread), store.files_root())
    });
    let sent = record.messages.iter().find(|m| m.role == Role::User).and_then(|m| m.files.clone()).unwrap_or_default();
    let copied = sent.iter().filter(|f| f.folder.is_none()).all(|f| folder.join(&f.file).is_file());
    let message = log_of(&claude_log).into_iter().filter(|e| e["type"] == "message").nth(before).unwrap_or_default();
    let text = message["full"].as_str().unwrap_or("").to_owned();
    let pdf_path = sent.first().map(|f| folder.join(&f.file)).unwrap_or_default();
    r.d.ok(
        "Enter copies the files into the chat's folder; Claude gets the PDF as a document block",
        replied
            && copied
            && sent.len() == 3
            && message["documents"].as_array().is_some_and(|d| d.len() == 1 && d[0]["media_type"] == "application/pdf"),
        format!("{sent:?} {}", message["documents"]),
    );
    r.d.ok(
        "every file is named by path in the text, the RTF with its text, the folder by its path",
        text.starts_with("Compare these\n\n")
            && text.contains(&format!("\n\n[Attached file \"Paper.pdf\" is saved at: {}]", pdf_path.display()))
            && text.contains(".rtf (text extracted to: ")
            && text.contains(&format!("[Attached folder \"Photos\" is at: {}]", outside.join("Photos").display())),
        &text,
    );
    let launch = log_of(&claude_log)
        .into_iter()
        .filter(|e| e["type"] == "launch" && e["args"].as_array().is_some_and(|a| a.iter().any(|x| x == "--session-id" || x == "--resume")))
        .last()
        .unwrap_or_default();
    r.d.ok(
        "Claude may read the attachments folder (--add-dir)",
        launch["addDir"].as_str() == Some(&*root.to_string_lossy()),
        format!("{}", launch["addDir"]),
    );
    r.d.ok(
        "the staged copies go once it is sent",
        waiting.iter().take(3).all(|f| !f.1.exists()) && files(pane, cx).is_empty(),
        format!("{waiting:?}"),
    );
    r.d.frames(300, cx).await;
    r.d.shot("attachments-sent", r.bounds(pane, cx), cx).await;
    // A click on a sent file opens it with the app's opener.
    let _ = crate::file_actions::take_for_check();
    let letter = sent.iter().find(|f| f.name == "Letter.rtf").cloned().unwrap_or_default();
    let user = record.messages.iter().find(|m| m.role == Role::User).map(|m| m.id.clone()).unwrap_or_default();
    let chip = cx.update(|cx| pane.read(cx).placed_for_test(&format!("{user}-{}", letter.id)));
    if let Some(chip) = chip {
        crate::checks::chat::check::keys::click(r, point(chip.left() + px(30.), chip.center().y), cx).await;
    }
    r.d.frames(300, cx).await;
    let opened = crate::file_actions::take_for_check();
    let wanted = std::fs::canonicalize(folder.join(&letter.file)).unwrap_or_default();
    r.d.ok(
        "a click on a sent file opens it with the app's file opener",
        opened.iter().any(|o| o.ends_with(&*wanted.to_string_lossy()) || o.ends_with(&*folder.join(&letter.file).to_string_lossy())),
        format!("{chip:?} {opened:?}"),
    );
    let note =
        r.d.until(8000, cx, |cx| r.record(pane, cx).and_then(|t| t.meta.note).is_some())
            .await
            .and_then(|_| r.record(pane, cx)?.meta.note)
            .map(|n| r.vault.join(n.path));
    let written = note.as_ref().and_then(|n| std::fs::read_to_string(n).ok()).unwrap_or_default();
    r.d.ok(
        "the conversation note names the attachments",
        written.contains("*Attached 3 files and folders: Paper.pdf, Letter.rtf, Photos*"),
        &written,
    );
    // November 1, 2026: the note can show them: the picture embedded and the files linked, copied into the vault.
    r.d.ok(
        "the note embeds the picture and links the files, copied into the vault",
        written.contains("![[shot.png]]")
            && written.contains("- [[Paper.pdf]]")
            && written.contains("- [[Letter.rtf]]")
            && r.vault.join("shot.png").is_file()
            && r.vault.join("Paper.pdf").is_file(),
        &written,
    );

    // ---- pasted, to Codex ----
    pane.update(cx, |pane, cx| pane.open_thread(None, cx));
    pane.update(cx, |pane, cx| {
        pane.configure_for_test(
            SettingsPatch { provider: Some(ProviderId::Codex), model: Some(Some("fake-model".into())), ..Default::default() },
            cx,
        )
    });
    let notes = outside.join("notes.txt");
    let _ = std::fs::write(&notes, "Water the beans.");
    let mut item = ClipboardItem::new_string(notes.to_string_lossy().into_owned());
    item.entries.push(ClipboardEntry::ExternalPaths(ExternalPaths(vec![notes.clone()].into())));
    crate::app_clipboard::set_test_item(item);
    r.focus(pane, cx);
    r.d.key(V, "v", CMD);
    r.d.frames(150, cx).await;
    let pasted = names(&files(pane, cx));
    let before = r.log().iter().filter(|e| e["method"] == "turn/start").count();
    r.d.key(RETURN, "\r", 0);
    let replied = r.idle_with(pane, 1, 5000, cx).await;
    let turn = r.log().into_iter().filter(|e| e["method"] == "turn/start").nth(before).unwrap_or_default();
    let prompt = turn["params"]["prompt"].as_str().unwrap_or("").to_owned();
    r.d.ok(
        "⌘V with a copied file attaches it; Codex gets it by path, with no image",
        pasted == ["notes.txt"]
            && replied
            && prompt.starts_with(chat_model::attachments::FILES_ONLY_PROMPT)
            && prompt.contains("[Attached file \"notes.txt\" is saved at: ")
            && turn["params"]["images"].as_array().is_some_and(|i| i.is_empty()),
        format!("{pasted:?} {prompt}"),
    );
}

fn log_of(path: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
