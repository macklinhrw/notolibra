//! Conversation notes on disk (`writeNote` in `electron/chat-service.ts`;
//! product spec §3): every chat has a note in the vault's conversations
//! folder, appended after each turn with a revision check, found again by
//! its `chat:` id after a move, and written again in full when deleted.

use crate::{read_revision, write_atomic, WriteError};
use chat_model::note::{conversation_file_name, conversation_header, conversation_id, conversation_turns};
use chat_model::{ActivityStatus, ChatNote, ThreadRecord, TurnState};
use std::path::{Path, PathBuf};

/// The vault's chat settings (`.second-brain/settings.md`).
#[derive(Clone, Debug, Default)]
pub struct NoteSettings {
    /// `conversationsFolder`; empty: `Conversations`.
    pub folder: String,
    pub daily: Option<note_model::creation::PeriodSettings>,
    /// `chatAutoCompact` (Settings → Chat): Claude compacts by itself at this
    /// many tokens; `None` (0 in the file): Claude's default.
    pub auto_compact: Option<i64>,
    /// `chatGeneratedTitles` (Settings → Chat): new chats get a generated
    /// title; `None` (not in the file): on.
    pub generated_titles: Option<bool>,
    /// `chatTitleInstructions`: the user's own instructions for generated titles.
    pub title_instructions: Option<String>,
    /// `chatIdleCompaction` (Settings → Chat, "Compact idle chats"); `None`
    /// (not in the file): the default, When you return.
    pub idle_compaction: Option<chat_model::IdleCompaction>,
}

impl NoteSettings {
    pub fn read(vault: &Path) -> NoteSettings {
        let Ok(text) = std::fs::read_to_string(vault.join(".second-brain/settings.md")) else { return NoteSettings::default() };
        let front = note_model::frontmatter::inspect_frontmatter(&text);
        let properties = front.properties();
        let property = |name: &str| properties.iter().find(|p| p.name == name).map(|p| p.value.display());
        let folder = property("conversationsFolder").unwrap_or_default();
        let auto_compact = property("chatAutoCompact").and_then(|v| v.trim().parse::<i64>().ok()).filter(|t| (100_000..=1_000_000).contains(t));
        let daily = note_model::settings::read_settings(&text).ok().map(|s| s.periodic_notes.daily().clone());
        let generated_titles = property("chatGeneratedTitles").and_then(|v| match v.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        });
        let title_instructions = property("chatTitleInstructions").map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let idle_compaction = property("chatIdleCompaction").and_then(|v| chat_model::IdleCompaction::from_id(&v));
        NoteSettings { folder, daily, auto_compact, generated_titles, title_instructions, idle_compaction }
    }

    /// Whether new chats get generated titles (on unless the file says no).
    pub fn titles(&self) -> bool {
        self.generated_titles.unwrap_or(true)
    }

    fn folder(&self) -> String {
        let folder = self.folder.trim_matches('/');
        if folder.is_empty() { "Conversations".into() } else { folder.to_owned() }
    }
}

fn safe_join(vault: &Path, relative: &str) -> Option<PathBuf> {
    let relative = Path::new(relative);
    if relative.is_absolute() || relative.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return None;
    }
    Some(vault.join(relative))
}

/// Markdown files named `name` anywhere in the vault but `skip`, outside
/// hidden folders (Electron's `linkFiles` filtered by file name).
fn same_name(vault: &Path, name: &str, skip: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![vault.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else { continue };
            if file_name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(path);
            } else if file_name == name
                && let Ok(relative) = path.strip_prefix(vault)
            {
                let relative = relative.to_string_lossy().replace('\\', "/");
                if relative != skip {
                    found.push(relative);
                }
            }
        }
    }
    found.sort();
    found
}

/// The chat's existing note, following a move by file name; `None` when gone.
fn find_note(vault: &Path, record: &ThreadRecord) -> Option<(String, String, crate::Revision)> {
    let note = record.meta.note.as_ref()?;
    let check = |relative: &str| {
        let path = safe_join(vault, relative)?;
        let (text, revision) = read_revision(&path).ok()??;
        (conversation_id(&text).as_deref() == Some(record.meta.id.as_str())).then_some((relative.to_owned(), text, revision))
    };
    if let Some(found) = check(&note.path) {
        return Some(found);
    }
    let name = note.path.rsplit('/').next()?;
    same_name(vault, name, &note.path).iter().find_map(|path| check(path))
}

/// A rewind's cut (`noteBefore`): the note loses your `keep`th message and
/// everything after it, when it still has that heading. Revision-checked.
pub fn cut_note(vault: &Path, record: &ThreadRecord, keep: usize) -> Result<(), String> {
    let Some((path, text, revision)) = find_note(vault, record) else { return Ok(()) };
    let Some(cut) = chat_model::note::note_before(&text, keep) else { return Ok(()) };
    let file = safe_join(vault, &path).ok_or("The note's path leaves the vault.")?;
    match write_atomic(&file, cut.as_bytes(), Some(&revision)) {
        Ok(_) => Ok(()),
        Err(WriteError::Conflict) => Err("The conversation note changed while it was being shortened.".into()),
        Err(WriteError::Io(error)) => Err(error.to_string()),
    }
}

/// Appends what finished since `note.through` (or writes the note anew) and
/// returns where the note is and how far it goes. A conflicting edit
/// leaves `through` unchanged, so the next turn retries.
pub fn write_note(vault: &Path, record: &ThreadRecord, settings: &NoteSettings) -> Result<ChatNote, String> {
    let existing = find_note(vault, record);
    let through = if existing.is_some() { record.meta.note.as_ref().map(|n| n.through).unwrap_or(0) } else { 0 };
    let running: Vec<&str> = record.turns.iter().filter(|t| t.state == TurnState::Running).map(|t| t.id.as_str()).collect();
    let done = |created: i64, turn: Option<&String>| created > through && !turn.is_some_and(|t| running.contains(&t.as_str()));
    let messages: Vec<&chat_model::ChatMessage> = record.messages.iter().map(|m| &**m).filter(|m| done(m.created_at, m.turn_id.as_ref()) && !m.is_streaming()).collect();
    let activities: Vec<&chat_model::ChatActivity> =
        record.activities.iter().map(|a| &**a).filter(|a| done(a.created_at, a.turn_id.as_ref()) && a.status != ActivityStatus::Running).collect();
    let body = conversation_turns(&messages, &activities, &record.meta.vault, record.meta.created_at, record.provider().name());
    if body.is_empty() {
        return match existing {
            Some((path, ..)) => Ok(ChatNote { path, through }),
            None => record.meta.note.clone().ok_or_else(|| "Nothing to write yet.".into()),
        };
    }
    let latest = messages.iter().map(|m| m.created_at).chain(activities.iter().map(|a| a.created_at)).fold(through, i64::max);
    if let Some((path, text, revision)) = existing {
        let separator = if text.ends_with("\n\n") { "" } else if text.ends_with('\n') { "\n" } else { "\n\n" };
        let next = format!("{text}{separator}{body}\n");
        let file = safe_join(vault, &path).ok_or("The note's path leaves the vault.")?;
        return match write_atomic(&file, next.as_bytes(), Some(&revision)) {
            Ok(_) => Ok(ChatNote { path, through: latest }),
            Err(WriteError::Conflict) => Err("The conversation note changed while it was being written; the next reply adds to it.".into()),
            Err(WriteError::Io(error)) => Err(error.to_string()),
        };
    }
    let folder = settings.folder();
    let name = conversation_file_name(&record.meta.title, record.meta.created_at);
    let created = chrono::DateTime::from_timestamp_millis(record.meta.created_at)
        .map(|d| d.with_timezone(&chrono::Local).date_naive())
        .unwrap_or_default();
    let header = conversation_header(&record.meta.id, &record.meta.title, record.meta.created_at);
    let (content, _) = note_model::creation::properties::with_note_properties(&format!("{header}\n{body}\n"), created, settings.daily.as_ref(), false);
    for attempt in 1..=100 {
        let path = if attempt > 1 { format!("{folder}/{name} {attempt}.md") } else { format!("{folder}/{name}.md") };
        let file = safe_join(vault, &path).ok_or("The conversations folder leaves the vault.")?;
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        match write_atomic(&file, content.as_bytes(), None) {
            Ok(_) => return Ok(ChatNote { path, through: latest }),
            Err(WriteError::Conflict) => continue,
            Err(WriteError::Io(error)) => return Err(error.to_string()),
        }
    }
    Err("Could not find a free name for this chat’s note.".into())
}

#[cfg(test)]
mod instruction_tests {
    use super::NoteSettings;
    use note_model::settings::{SettingValue, set_property};

    /// Settings → Text generation's text areas write several lines; they read back whole.
    #[test]
    fn multi_line_instructions_round_trip_through_the_settings_file() {
        let vault = std::env::temp_dir().join(format!("chat-store-instructions-{}", std::process::id()));
        std::fs::create_dir_all(vault.join(".second-brain")).unwrap();
        let rules = "Use sentence case.\nName the place: \"Kyoto\", #travel.";
        let text = set_property("---\nchatGeneratedTitles: true\n---\n", "chatTitleInstructions", &SettingValue::Text(rules.into())).unwrap();
        std::fs::write(vault.join(".second-brain/settings.md"), &text).unwrap();
        assert_eq!(NoteSettings::read(&vault).title_instructions.as_deref(), Some(rules), "{text}");
        let text = set_property(&text, "chatTitleInstructions", &SettingValue::Text(String::new())).unwrap();
        std::fs::write(vault.join(".second-brain/settings.md"), &text).unwrap();
        assert_eq!(NoteSettings::read(&vault).title_instructions, None);
        assert!(NoteSettings::read(&vault).titles());
        let _ = std::fs::remove_dir_all(&vault);
    }
}
