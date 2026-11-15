use super::*;
use chat_model::*;
use serde_json::json;
use std::sync::Arc;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chat-store-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn electron_thread(id: &str, vault: &str) -> serde_json::Value {
    json!({
        "id": id, "vault": vault, "title": "Garden thoughts", "createdAt": 1_727_000_000_000i64, "updatedAt": 1_727_000_100_000i64,
        "settings": { "mode": "auto-accept-edits", "model": "gpt-5.5", "effort": "high" },
        "providerThreadId": "019a-thread", "status": "idle",
        "note": { "path": "Conversations/2024-09-22 Garden thoughts.md", "through": 1_727_000_050_000i64 },
        "usage": { "used": 12000, "max": 200000, "at": 1_727_000_050_000i64 },
        "linksMigrated": true, "pinnedAt": 1_727_000_060_000i64, "settled": "active", "unsettledAt": 1_727_000_070_000i64,
        "messages": [
            { "id": "u1", "role": "user", "text": "Compare [Garden](brain-context://v1/note/note_a1)", "createdAt": 1_727_000_000_500i64, "turnId": "turn-1",
              "context": [{ "kind": "note", "id": "note_a1", "path": "Ideas/Garden.md", "title": "Garden", "capture": { "revision": "r1", "content": "# Garden", "truncated": false, "unsaved": false } }],
              "workspace": "open tabs: Garden", "images": [{ "id": "img1", "name": "shot.png", "mime": "image/png", "size": 4, "file": "img1.png" }] },
            { "id": "assistant:m1", "role": "assistant", "text": "Done.", "createdAt": 1_727_000_001_000i64, "turnId": "turn-1" },
            { "id": "assistant:m2", "role": "assistant", "text": "Done.", "createdAt": 1_727_000_002_000i64, "turnId": "turn-1" }
        ],
        "activities": [{ "id": "cmd-1", "turnId": "turn-1", "kind": "command", "status": "completed", "title": "Read Garden.md", "detail": "cat Ideas/Garden.md",
            "output": "# Garden", "exitCode": 0, "createdAt": 1_727_000_000_800i64, "updatedAt": 1_727_000_000_900i64, "paths": ["Ideas/Garden.md"] }],
        "turns": [{ "id": "turn-1", "startedAt": 1_727_000_000_600i64, "completedAt": 1_727_000_002_000i64, "state": "completed", "anchor": "entry-9" }]
    })
}

#[test]
fn journal_replays_over_the_snapshot_and_stops_at_a_torn_line() {
    let root = temp("journal");
    let store = ThreadStore::open(&root, "/vault").unwrap();
    let mut record: ThreadRecord = serde_json::from_value(electron_thread("t1", "/vault")).unwrap();
    store.snapshot(&record).unwrap();
    let message = ChatMessage {
        id: "assistant:m3".into(),
        role: Role::Assistant,
        text: "Str".into(),
        created_at: 5,
        turn_id: Some("turn-2".into()),
        streaming: Some(true),
        steer: None,
        context: None,
        workspace: None,
        images: None,
        files: None,
    };
    let entries =
        vec![JournalEntry::Message { message: message.clone() }, JournalEntry::Append { id: "assistant:m3".into(), text: "eam".into() }];
    store.append("t1", &entries, true).unwrap();
    for entry in &entries {
        chat_model::journal::apply(&mut record, entry);
    }
    // A fresh store (the app restarted) replays the journal.
    let reopened = ThreadStore::open(&root, "/vault").unwrap();
    assert_eq!(reopened.load("t1").unwrap(), record);
    // A torn last line (a crash mid-write) is ignored; the lines before it stand.
    let journal = reopened.journal_path("t1");
    let mut bytes = fs::read(&journal).unwrap();
    bytes.extend_from_slice(b"{\"op\":\"append\",\"id\":\"assistant:m3\",\"te");
    fs::write(&journal, &bytes).unwrap();
    assert_eq!(reopened.load("t1").unwrap().messages.last().unwrap().text, "Stream");
    // A snapshot starts a new journal; an old journal left by a crash is ignored.
    reopened.snapshot(&record).unwrap();
    let old = String::from_utf8(bytes).unwrap();
    fs::write(&journal, old).unwrap();
    assert_eq!(ThreadStore::open(&root, "/vault").unwrap().load("t1").unwrap(), record);
    assert!(!reopened.wants_snapshot("t1"));
}

#[test]
fn appends_after_a_torn_line_or_a_stale_journal_survive_the_next_load() {
    let root = temp("journal-repair");
    let store = ThreadStore::open(&root, "/vault").unwrap();
    let mut record: ThreadRecord = serde_json::from_value(electron_thread("t1", "/vault")).unwrap();
    store.snapshot(&record).unwrap();
    let message = |id: &str| ChatMessage {
        id: id.into(),
        role: Role::User,
        text: id.into(),
        created_at: 9,
        turn_id: None,
        streaming: None,
        steer: None,
        context: None,
        workspace: None,
        images: None,
        files: None,
    };
    let first = vec![JournalEntry::Message { message: message("u2") }];
    store.append("t1", &first, true).unwrap();
    // A crash tore the next line.
    let journal = store.journal_path("t1");
    let mut bytes = fs::read(&journal).unwrap();
    bytes.extend_from_slice(b"{\"op\":\"message\",\"mess");
    fs::write(&journal, &bytes).unwrap();
    // The app starts again, loads the chat and goes on writing.
    let reopened = ThreadStore::open(&root, "/vault").unwrap();
    reopened.load("t1").unwrap();
    let later = vec![JournalEntry::Message { message: message("u3") }];
    reopened.append("t1", &later, true).unwrap();
    for entry in first.iter().chain(&later) {
        chat_model::journal::apply(&mut record, entry);
    }
    assert_eq!(ThreadStore::open(&root, "/vault").unwrap().load("t1").unwrap(), record, "what came after the torn line stands");
    // A crash between a snapshot and its fresh journal leaves the old journal.
    let stale = fs::read(&journal).unwrap();
    reopened.snapshot(&record).unwrap();
    fs::write(&journal, &stale).unwrap();
    let again = ThreadStore::open(&root, "/vault").unwrap();
    assert_eq!(again.load("t1").unwrap(), record);
    let last = vec![JournalEntry::Message { message: message("u4") }];
    again.append("t1", &last, true).unwrap();
    chat_model::journal::apply(&mut record, &last[0]);
    assert_eq!(ThreadStore::open(&root, "/vault").unwrap().load("t1").unwrap(), record, "what came after the stale journal stands");
}

#[test]
fn records_round_trip_losslessly() {
    let value = electron_thread("t1", "/vault");
    let mut with_unknown = value.clone();
    with_unknown["futureField"] = json!({ "kept": true });
    with_unknown["settings"]["futureSetting"] = json!(3);
    let record: ThreadRecord = serde_json::from_value(with_unknown.clone()).unwrap();
    assert_eq!(serde_json::to_value(&record).unwrap(), with_unknown);
}

#[test]
fn the_list_comes_from_the_index_and_follows_changes() {
    let root = temp("list");
    let store = ThreadStore::open(&root, "/vault").unwrap();
    let record: ThreadRecord = serde_json::from_value(electron_thread("t1", "/vault")).unwrap();
    store.snapshot(&record).unwrap();
    let list = store.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Garden thoughts");
    assert!(store.dir().join("index.json").exists());
    let mut renamed = record.clone();
    renamed.meta.title = "Renamed".into();
    std::thread::sleep(std::time::Duration::from_millis(20));
    store.append("t1", &[JournalEntry::Meta { meta: renamed.meta.clone() }], false).unwrap();
    assert_eq!(store.list()[0].title, "Renamed");
    store.delete("t1").unwrap();
    assert!(store.list().is_empty());
}

#[test]
fn an_index_from_before_session_ids_is_read_again_once() {
    let root = temp("index-version");
    let store = ThreadStore::open(&root, "/vault").unwrap();
    let mut record: ThreadRecord = serde_json::from_value(electron_thread("t1", "/vault")).unwrap();
    record.meta.provider_thread_id = Some("019a-session".into());
    store.snapshot(&record).unwrap();
    // The index as written before November 5, 2026: no version, no session ids.
    let mut old = ThreadSummary::of(&record, false);
    old.provider_thread_id = None;
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(store.dir().join("index.json"), serde_json::to_vec(&json!({ "format": FORMAT, "threads": [old] })).unwrap()).unwrap();
    assert_eq!(store.list()[0].provider_thread_id.as_deref(), Some("019a-session"));
    assert_eq!(store.indexed()[0].provider_thread_id.as_deref(), Some("019a-session"));
}

#[test]
fn the_electron_import_is_lossless_idempotent_and_read_only() {
    let root = temp("import");
    let vault = root.join("Notes");
    let vault = vault.to_string_lossy().into_owned();
    let user_data = root.join("electron");
    let source = import::electron_folder(&user_data, &vault);
    fs::create_dir_all(source.join("images/t1")).unwrap();
    fs::write(source.join("t1.json"), serde_json::to_vec(&electron_thread("t1", &vault)).unwrap()).unwrap();
    fs::write(source.join("images/t1/img1.png"), b"\x89PNG").unwrap();
    let mut running = electron_thread("t2", &vault);
    running["status"] = json!("running");
    running["turns"][0]["state"] = json!("running");
    fs::write(source.join("t2.json"), serde_json::to_vec(&running).unwrap()).unwrap();
    fs::write(source.join("other.json"), serde_json::to_vec(&electron_thread("t3", "/elsewhere")).unwrap()).unwrap();
    fs::write(source.join("broken.json"), b"{\"id\": 1}").unwrap();
    fs::create_dir_all(source.join("link-migration-backup")).unwrap();
    let before = snapshot_tree(&user_data);

    let store = ThreadStore::open(&root.join("support"), &vault).unwrap();
    let report = import::import(&source, &store).unwrap();
    assert_eq!(
        (report.imported, report.existing, report.other_vault, report.unreadable.clone(), report.images, report.doubled),
        (2, 0, 1, vec!["broken.json".to_owned()], 1, 2)
    );
    let t1 = store.load("t1").unwrap();
    let mut expected: ThreadRecord = serde_json::from_value(electron_thread("t1", &vault)).unwrap();
    expected.drop_doubled_replies();
    assert_eq!(t1, expected);
    assert_eq!(t1.meta.provider_thread_id.as_deref(), Some("019a-thread"));
    assert_eq!(t1.meta.lifecycle.pinned_at, Some(1_727_000_060_000));
    assert_eq!(t1.turns[0].anchor.as_deref(), Some("entry-9"));
    assert_eq!(fs::read(store.images_dir("t1").join("img1.png")).unwrap(), b"\x89PNG");
    let t2 = store.load("t2").unwrap();
    assert_eq!((t2.meta.status, t2.turns[0].state), (ThreadStatus::Idle, TurnState::Interrupted));

    // Again: nothing changes, and a chat changed here is kept.
    let mut changed = t1.clone();
    changed.meta.title = "Changed natively".into();
    store.snapshot(&changed).unwrap();
    let again = import::import(&source, &store).unwrap();
    assert_eq!((again.imported, again.existing), (0, 2));
    assert_eq!(store.load("t1").unwrap().meta.title, "Changed natively");
    assert_eq!(snapshot_tree(&user_data), before, "Electron's files are untouched");
}

fn snapshot_tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            } else {
                out.push((entry.path().to_string_lossy().into_owned(), fs::read(entry.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn conversation_notes_append_follow_moves_and_come_back() {
    let root = temp("notes");
    let vault_dir = root.join("Vault");
    fs::create_dir_all(vault_dir.join(".second-brain")).unwrap();
    fs::write(vault_dir.join(".second-brain/settings.md"), "---\nconversationsFolder: Chats\n---\n").unwrap();
    let vault = vault_dir.to_string_lossy().into_owned();
    let mut record: ThreadRecord = serde_json::from_value(electron_thread("3f1c2a9e-0000-4000-8000-000000000000", &vault)).unwrap();
    record.meta.note = None;
    record.drop_doubled_replies();
    let settings = notes::NoteSettings::read(&vault_dir);
    let note = notes::write_note(&vault_dir, &record, &settings, &notes::ChatDirs::default()).unwrap();
    assert!(note.path.starts_with("Chats/") && note.path.ends_with(" Garden thoughts.md"), "{}", note.path);
    let text = fs::read_to_string(vault_dir.join(&note.path)).unwrap();
    // The Unique Note properties lead the header, as `withNoteProperties` puts them.
    assert!(text.starts_with("---\ndate: \"2024-09-22\"\ntags: []\naliases: []\nrelated:\n  - \"[[2024-09-22]]\"\nchat: 3f1c2a9e-0000-4000-8000-000000000000\ncreated: "), "{text}");
    assert!(
        text.contains("## You · ")
            && text.contains("Compare [[Ideas/Garden|Garden]]")
            && text.contains("> [!summary]- Codex worked through 1 step"),
        "{text}"
    );
    assert!(text.contains("*Attached an image: shot.png*"));
    record.meta.note = Some(note.clone());

    // The next turn appends.
    let later = ChatMessage {
        id: "u2".into(),
        role: Role::User,
        text: "And then?".into(),
        created_at: note.through + 10,
        turn_id: None,
        streaming: None,
        steer: None,
        context: None,
        workspace: None,
        images: None,
        files: None,
    };
    record.messages.push(Arc::new(later));
    let next = notes::write_note(&vault_dir, &record, &settings, &notes::ChatDirs::default()).unwrap();
    let appended = fs::read_to_string(vault_dir.join(&next.path)).unwrap();
    assert!(appended.starts_with(&text) && appended.trim_end().ends_with("And then?"), "{appended}");
    record.meta.note = Some(next.clone());

    // Moved by hand: found by its chat id.
    fs::create_dir_all(vault_dir.join("Archive")).unwrap();
    let moved = format!("Archive/{}", next.path.rsplit('/').next().unwrap());
    fs::rename(vault_dir.join(&next.path), vault_dir.join(&moved)).unwrap();
    let more = ChatMessage {
        id: "u3".into(),
        role: Role::User,
        text: "Third".into(),
        created_at: next.through + 10,
        turn_id: None,
        streaming: None,
        steer: None,
        context: None,
        workspace: None,
        images: None,
        files: None,
    };
    record.messages.push(Arc::new(more));
    let followed = notes::write_note(&vault_dir, &record, &settings, &notes::ChatDirs::default()).unwrap();
    assert_eq!(followed.path, moved);
    assert!(fs::read_to_string(vault_dir.join(&moved)).unwrap().trim_end().ends_with("Third"));
    record.meta.note = Some(followed.clone());

    // Deleted: written again in full.
    fs::remove_file(vault_dir.join(&moved)).unwrap();
    let rewritten = notes::write_note(&vault_dir, &record, &settings, &notes::ChatDirs::default()).unwrap();
    let full = fs::read_to_string(vault_dir.join(&rewritten.path)).unwrap();
    assert!(full.contains("Compare [[Ideas/Garden|Garden]]") && full.contains("And then?") && full.contains("Third"));
}

#[test]
fn write_atomic_refuses_a_changed_file() {
    let root = temp("atomic");
    let file = root.join("note.md");
    let first = write_atomic(&file, b"one", None).unwrap();
    assert!(matches!(write_atomic(&file, b"two", None), Err(WriteError::Conflict)));
    fs::write(&file, b"edited").unwrap();
    assert!(matches!(write_atomic(&file, b"two", Some(&first)), Err(WriteError::Conflict)));
    let (_, current) = read_revision(&file).unwrap().unwrap();
    write_atomic(&file, b"two", Some(&current)).unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"two");
}

/// Decodes every chat in a folder of Electron chats, read-only, and reports
/// counts. `NOTOLIBRA_ELECTRON_CHATS=<folder> cargo test -p chat_store -- --ignored coverage --nocapture`.
#[test]
#[ignore]
fn coverage_of_real_electron_chats() {
    let Some(dir) = std::env::var_os("NOTOLIBRA_ELECTRON_CHATS") else { return };
    let dir = PathBuf::from(dir);
    let (mut files, mut decoded, mut lossless, mut messages, mut activities, mut turns, mut doubled, mut contexts, mut images) =
        (0, 0, 0, 0, 0, 0, 0, 0, 0);
    let mut failures = Vec::new();
    let mut names: Vec<_> =
        fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    names.sort();
    let started = std::time::Instant::now();
    for path in names {
        files += 1;
        let bytes = fs::read(&path).unwrap();
        let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        match serde_json::from_slice::<ThreadRecord>(&bytes) {
            Ok(record) => {
                decoded += 1;
                if serde_json::to_value(&record).unwrap() == original {
                    lossless += 1;
                } else {
                    failures.push(format!("{}: re-encoded differently", files));
                }
                messages += record.messages.len();
                activities += record.activities.len();
                turns += record.turns.len();
                contexts += record.messages.iter().map(|m| m.context.as_ref().map_or(0, Vec::len)).sum::<usize>();
                images += record.messages.iter().map(|m| m.images.as_ref().map_or(0, Vec::len)).sum::<usize>();
                let mut copy = record.clone();
                doubled += copy.drop_doubled_replies();
            }
            Err(error) => failures.push(format!("file {files}: {error}")),
        }
    }
    println!(
        "electron chats: {files} files, {decoded} decoded, {lossless} re-encode identically; {messages} messages, {activities} activities, {turns} turns, {contexts} context records, {images} images, {doubled} doubled replies; {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.
    );
    for failure in &failures {
        println!("  {failure}");
    }
    assert!(failures.is_empty());
}

#[test]
fn conversation_notes_embed_images_and_link_files_in_the_vault() {
    let root = temp("note-assets");
    let vault_dir = root.join("Vault");
    fs::create_dir_all(vault_dir.join(".obsidian")).unwrap();
    // Obsidian's "attachments beside the note, in a subfolder".
    fs::write(vault_dir.join(".obsidian/app.json"), r#"{"attachmentFolderPath":"./attachments"}"#).unwrap();
    let dirs = notes::ChatDirs { images: root.join("store/images/c1"), files: root.join("store/files/c1") };
    fs::create_dir_all(&dirs.images).unwrap();
    fs::create_dir_all(&dirs.files).unwrap();
    fs::write(dirs.images.join("img1.png"), b"\x89PNG one").unwrap();
    fs::write(dirs.files.join("paper.pdf"), b"%PDF paper").unwrap();
    let picture = dirs.images.join("rust-the-book-1a2b.png");
    fs::write(&picture, b"\x89PNG picture").unwrap();
    let vault = vault_dir.to_string_lossy().into_owned();
    let mut thread = electron_thread("3f1c2a9e-0000-4000-8000-0000000000aa", &vault);
    thread["messages"][0]["files"] =
        json!([{ "id": "f1", "name": "Paper.pdf", "mime": "application/pdf", "size": 10, "file": "paper.pdf" }]);
    thread["messages"][2]["text"] = json!(format!("Here it is:\n\n![The book](<{}>)", picture.display()));
    let mut record: ThreadRecord = serde_json::from_value(thread).unwrap();
    record.meta.note = None;
    let settings = notes::NoteSettings::read(&vault_dir);
    let note = notes::write_note(&vault_dir, &record, &settings, &dirs).unwrap();
    let text = fs::read_to_string(vault_dir.join(&note.path)).unwrap();
    let folder = "Conversations/attachments";
    assert!(text.contains(&format!("![[{folder}/shot.png]]")) && !text.contains("*Attached an image"), "{text}");
    assert!(text.contains(&format!("- [[{folder}/Paper.pdf]]")), "{text}");
    assert!(text.contains(&format!("![[{folder}/rust-the-book-1a2b.png]]")) && !text.contains(&picture.display().to_string()), "{text}");
    assert_eq!(fs::read(vault_dir.join(folder).join("shot.png")).unwrap(), b"\x89PNG one");
    assert_eq!(fs::read(vault_dir.join(folder).join("Paper.pdf")).unwrap(), b"%PDF paper");

    // Deleted and written again in full: the same files, no copies.
    fs::remove_file(vault_dir.join(&note.path)).unwrap();
    let again = notes::write_note(&vault_dir, &record, &settings, &dirs).unwrap();
    let text = fs::read_to_string(vault_dir.join(&again.path)).unwrap();
    assert!(text.contains(&format!("![[{folder}/shot.png]]")), "{text}");
    assert_eq!(fs::read_dir(vault_dir.join(folder)).unwrap().count(), 3);

    // Another image with the same name but other bytes gets its own file.
    fs::write(dirs.images.join("img1.png"), b"\x89PNG two").unwrap();
    fs::remove_file(vault_dir.join(&again.path)).unwrap();
    let third = notes::write_note(&vault_dir, &record, &settings, &dirs).unwrap();
    let text = fs::read_to_string(vault_dir.join(&third.path)).unwrap();
    assert!(text.contains(&format!("![[{folder}/shot 2.png]]")), "{text}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn notes_written_before_get_their_images_once() {
    let root = temp("note-backfill");
    let vault_dir = root.join("Vault");
    fs::create_dir_all(&vault_dir).unwrap();
    let dirs = notes::ChatDirs { images: root.join("store/images/c1"), files: root.join("store/files/c1") };
    fs::create_dir_all(&dirs.images).unwrap();
    fs::create_dir_all(&dirs.files).unwrap();
    fs::write(dirs.images.join("img1.png"), b"\x89PNG one").unwrap();
    fs::write(dirs.files.join("paper.pdf"), b"%PDF paper").unwrap();
    let vault = vault_dir.to_string_lossy().into_owned();
    let mut thread = electron_thread("3f1c2a9e-0000-4000-8000-0000000000bb", &vault);
    thread["messages"][0]["files"] =
        json!([{ "id": "f1", "name": "Paper.pdf", "mime": "application/pdf", "size": 10, "file": "paper.pdf" }]);
    let mut record: ThreadRecord = serde_json::from_value(thread).unwrap();
    record.meta.note = None;
    let settings = notes::NoteSettings::read(&vault_dir);
    // Written as before: the chat's folders unknown, so nothing copied.
    let note = notes::write_note(&vault_dir, &record, &settings, &notes::ChatDirs::default()).unwrap();
    record.meta.note = Some(note.clone());
    let before = fs::read_to_string(vault_dir.join(&note.path)).unwrap();
    assert!(before.contains("*Attached an image: shot.png*") && !before.contains("[[shot.png]]"), "{before}");
    assert!(notes::backfill_note(&vault_dir, &record, &dirs).unwrap());
    let after = fs::read_to_string(vault_dir.join(&note.path)).unwrap();
    assert!(after.contains("![[shot.png]]") && !after.contains("*Attached an image"), "{after}");
    assert!(after.contains("- [[Paper.pdf]]"), "{after}");
    // Run again: nothing more to do.
    assert!(!notes::backfill_note(&vault_dir, &record, &dirs).unwrap());
    let _ = fs::remove_dir_all(&root);
}
