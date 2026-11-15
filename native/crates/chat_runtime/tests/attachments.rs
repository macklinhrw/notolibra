//! Attached files and Auto against the fakes (docs/native-chat.md, October
//! 28, 2026; T3 Code `125b619`): Claude gets a PDF as a document block, its
//! files named in the text by path and the attachments folder as an
//! `--add-dir`; Codex gets the same text and no document; Auto is
//! `--permission-mode auto` (switched live with `set_permission_mode`) and
//! Codex's `approvalsReviewer: "auto_review"` in Edit vault's sandbox.

mod common;

use chat_model::*;
use chat_runtime::ChatService;
use common::*;
use std::sync::Arc;

const CLAUDE: &str = "a77ac000-0000-4000-8000-0000000000c1";
const CODEX: &str = "a77ac000-0000-4000-8000-0000000000c2";

/// A two-page PDF, as the composer stores it (pages counted when attached).
fn stored(service: &ChatService, thread: &str) -> Vec<ChatFile> {
    let folder = service.store().files_dir(thread);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("p1-Paper.pdf"), b"%PDF-1.4\n% two pages\n%%EOF\n").unwrap();
    std::fs::write(folder.join("d1-Letter.docx"), b"PK\x03\x04 docx").unwrap();
    std::fs::write(folder.join("d1-Letter.docx.txt"), b"Dear garden").unwrap();
    vec![
        ChatFile {
            id: "p1".into(),
            name: "Paper.pdf".into(),
            mime: "application/pdf".into(),
            size: 30,
            file: "p1-Paper.pdf".into(),
            pages: Some(2),
            ..Default::default()
        },
        ChatFile {
            id: "d1".into(),
            name: "Letter.docx".into(),
            mime: attachments::mime_for("Letter.docx").into(),
            size: 12,
            file: "d1-Letter.docx".into(),
            text: Some("d1-Letter.docx.txt".into()),
            ..Default::default()
        },
        ChatFile {
            id: "f1".into(),
            name: "Photos".into(),
            mime: "inode/directory".into(),
            folder: Some("/Users/someone/Photos".into()),
            ..Default::default()
        },
    ]
}

#[test]
fn files_reach_each_provider_as_t3_sends_them_and_auto_maps_to_each_cli() {
    let root = temp("attachments");
    let vault = root.join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    use_fakes(&root);
    // SAFETY: before the service starts; this binary's only test.
    unsafe { std::env::set_var("FAKE_CODEX_VERSION", "0.164.0") };
    let mut service = ChatService::open(&vault, &root.join("support"), Arc::new(|| {})).unwrap();
    service.probe();
    wait(&mut service, "the probe", |s| s.claude.state != ProviderState::Checking && s.codex.state != ProviderState::Checking);
    let files_root = service.store().files_root();

    // ---- Claude, in Auto ----
    command(
        &mut service,
        Command::Create {
            id: CLAUDE.into(),
            settings: SettingsPatch {
                provider: Some(ProviderId::Claude),
                model: Some(Some("claude-opus-5-5".into())),
                mode: Some(RuntimeMode::Auto),
                ..Default::default()
            },
        },
    );
    let files = stored(&service, CLAUDE);
    let folder = service.store().files_dir(CLAUDE);
    command(
        &mut service,
        Command::SendFiles {
            thread: CLAUDE.into(),
            client_id: "u1".into(),
            text: "Summarise these".into(),
            context: Vec::new(),
            workspace: None,
            images: Vec::new(),
            files,
        },
    );
    wait(&mut service, "Claude's reply", |s| idle_with(s, CLAUDE, 1));
    let log = log_of(&root.join("claude.jsonl"));
    let launch =
        log.iter().find(|e| e["type"] == "launch" && e["args"].as_array().is_some_and(|a| a.iter().any(|x| x == "--session-id"))).unwrap();
    assert_eq!(launch["permissionMode"], "auto", "{launch}");
    assert_eq!(launch["addDir"].as_str(), Some(&*files_root.to_string_lossy()), "the attachments folder is readable");
    let sent = log.iter().filter(|e| e["type"] == "message").last().unwrap();
    assert_eq!(
        sent["documents"],
        serde_json::json!([{ "media_type": "application/pdf", "type": "base64", "bytes": 27usize.div_ceil(3) * 4 }]),
        "{sent}"
    );
    let text = sent["full"].as_str().unwrap();
    let paper = folder.join("p1-Paper.pdf");
    let letter = folder.join("d1-Letter.docx");
    assert!(text.starts_with(&format!("Summarise these\n\n[Attached file \"Paper.pdf\" is saved at: {}]", paper.display())), "{text}");
    assert!(
        text.contains(&format!(
            "[Attached file \"Letter.docx\" is saved at: {} (text extracted to: {}.txt)]",
            letter.display(),
            letter.display()
        )),
        "{text}"
    );
    assert!(text.contains("[Attached folder \"Photos\" is at: /Users/someone/Photos]"), "{text}");
    let message = record(&service, CLAUDE).messages[0].clone();
    assert_eq!(message.files.as_ref().map(|f| f.iter().map(|f| f.document).collect::<Vec<_>>()), Some(vec![Some(true), None, None]));
    // Switching live: Full access, then back to Auto.
    for (mode, wanted) in [(RuntimeMode::FullAccess, "bypassPermissions"), (RuntimeMode::Auto, "auto")] {
        command(
            &mut service,
            Command::Configure { thread: CLAUDE.into(), patch: SettingsPatch { mode: Some(mode), ..Default::default() } },
        );
        wait(&mut service, "the mode", |_| {
            log_of(&root.join("claude.jsonl"))
                .iter()
                .filter(|e| e["type"] == "control" && e["subtype"] == "set_permission_mode")
                .last()
                .is_some_and(|e| e["request"]["mode"] == wanted)
        });
    }

    // ---- Codex, in Auto ----
    command(
        &mut service,
        Command::Create {
            id: CODEX.into(),
            settings: SettingsPatch { provider: Some(ProviderId::Codex), mode: Some(RuntimeMode::Auto), ..Default::default() },
        },
    );
    let files = stored(&service, CODEX);
    let folder = service.store().files_dir(CODEX);
    command(
        &mut service,
        Command::SendFiles {
            thread: CODEX.into(),
            client_id: "u1".into(),
            text: String::new(),
            context: Vec::new(),
            workspace: None,
            images: Vec::new(),
            files,
        },
    );
    wait(&mut service, "Codex's reply", |s| idle_with(s, CODEX, 1));
    let log = log_of(&root.join("codex.jsonl"));
    let start = log.iter().find(|e| e["method"] == "thread/start").unwrap();
    assert_eq!(
        (start["params"]["approvalsReviewer"].as_str(), start["params"]["sandbox"].as_str()),
        (Some("auto_review"), Some("workspace-write")),
        "{start}"
    );
    let turn = log.iter().find(|e| e["method"] == "turn/start").unwrap();
    assert_eq!(
        (
            turn["params"]["approvalsReviewer"].as_str(),
            turn["params"]["approvalPolicy"].as_str(),
            turn["params"]["sandboxPolicy"]["type"].as_str()
        ),
        (Some("auto_review"), Some("on-request"), Some("workspaceWrite")),
        "{turn}"
    );
    let prompt = turn["params"]["prompt"].as_str().unwrap();
    assert!(
        prompt.starts_with(&format!(
            "{}\n\n[Attached file \"Paper.pdf\" is saved at: {}]",
            attachments::FILES_ONLY_PROMPT,
            folder.join("p1-Paper.pdf").display()
        )),
        "{prompt}"
    );
    assert_eq!(
        record(&service, CODEX).messages[0].files.as_ref().map(|f| f.iter().all(|f| f.document.is_none())),
        Some(true),
        "no documents for Codex"
    );
    service.shutdown();
}
