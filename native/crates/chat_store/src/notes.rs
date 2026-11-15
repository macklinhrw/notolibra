//! Conversation notes on disk (`writeNote` in `electron/chat-service.ts`;
//! product spec §3): every chat has a note in the vault's conversations
//! folder, appended after each turn with a revision check, found again by
//! its `chat:` id after a move, and written again in full when deleted.
//! The images and files a chat holds are copied into the vault's attachment
//! folder as their messages are written, so the note embeds and links them.

use crate::{WriteError, read_revision, write_atomic};
use chat_model::note::{NoteAssets, conversation_file_name, conversation_header, conversation_id, conversation_turns_with, reply_pictures};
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
        let auto_compact =
            property("chatAutoCompact").and_then(|v| v.trim().parse::<i64>().ok()).filter(|t| (100_000..=1_000_000).contains(t));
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

/// Where the store keeps a chat's sent images (and the pictures the app
/// tools save for its replies) and its attached files.
#[derive(Clone, Debug, Default)]
pub struct ChatDirs {
    pub images: PathBuf,
    pub files: PathBuf,
}

/// Files larger than this are named in the note, not copied into the vault.
const MAX_COPY: u64 = 100 * 1024 * 1024;

/// A vault file name's stem from a display name: Obsidian's link-breaking
/// characters dropped, at most 80 characters.
fn file_stem(name: &str, fallback: &str) -> String {
    let base = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '#' | '^' | '[' | ']') || (c as u32) < 0x20 {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem: String = collapsed.chars().take(80).collect();
    if stem.trim().is_empty() { fallback.to_owned() } else { stem.trim().to_owned() }
}

/// Copies `source` into the vault's `folder` as `stem.ext` (or `stem 2.ext`,
/// …), reusing a file there with the same bytes, so writing a note again
/// copies nothing twice. Returns its vault path.
fn copy_in(vault: &Path, folder: &str, stem: &str, ext: &str, source: &Path) -> Option<String> {
    if std::fs::metadata(source).ok()?.len() > MAX_COPY {
        return None;
    }
    let bytes = std::fs::read(source).ok()?;
    let ext = if ext.is_empty() { String::new() } else { format!(".{ext}") };
    for n in 1..=500 {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem} {n}{ext}") };
        let relative = if folder.is_empty() { name } else { format!("{folder}/{name}") };
        let file = safe_join(vault, &relative)?;
        match std::fs::read(&file) {
            Ok(existing) if existing == bytes => return Some(relative),
            Ok(_) => continue,
            Err(_) if file.exists() => continue,
            Err(_) => {
                std::fs::create_dir_all(file.parent()?).ok()?;
                write_atomic(&file, &bytes, None).ok()?;
                return Some(relative);
            }
        }
    }
    None
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, ext)| ext)
}

/// Copies the images and files `messages` hold into the vault's attachment
/// folder for the note at `note` (Obsidian's `attachmentFolderPath`, as
/// pasting places images), for the note to embed and link.
pub fn place_assets(vault: &Path, note: &str, messages: &[&chat_model::ChatMessage], dirs: &ChatDirs) -> NoteAssets {
    let folder = vault_ops::settings::attachment_folder(vault, note);
    let mut assets = NoteAssets::default();
    for message in messages {
        for image in message.images.iter().flatten() {
            let source = dirs.images.join(&image.file);
            if let Some(path) = copy_in(vault, &folder, &file_stem(&image.name, "Pasted image"), extension(&image.file), &source) {
                assets.images.insert(image.id.clone(), path);
            }
        }
        for file in message.files.iter().flatten().filter(|f| !f.file.is_empty()) {
            let source = dirs.files.join(&file.file);
            if let Some(path) = copy_in(vault, &folder, &file_stem(&file.name, "Attachment"), extension(&file.name), &source) {
                assets.files.insert(file.id.clone(), path);
            }
        }
        // Pictures a reply shows from the chat's own folder (the app tools save them there).
        for (picture, _) in reply_pictures(&message.text) {
            let source = PathBuf::from(&picture);
            if !source.starts_with(&dirs.images) {
                continue;
            }
            let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(path) = copy_in(vault, &folder, &file_stem(&name, "Picture"), extension(&name), &source) {
                assets.pictures.insert(picture, path);
            }
        }
    }
    assets
}

/// Notes written before images and files were copied into the vault: each
/// of your messages' "*Attached an image: …*" line becomes the images'
/// embeds and its files' summary gains their links (your nth message is
/// the note's nth `## You` heading, as a rewind's cut counts them), and a
/// reply's picture shown from the chat's folder points at its vault copy.
/// Revision-checked; returns whether the note changed.
pub fn backfill_note(vault: &Path, record: &ThreadRecord, dirs: &ChatDirs) -> Result<bool, String> {
    use std::sync::LazyLock;
    static YOU: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?m)^## You · .*$").unwrap());
    static ATTACHED: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?m)^\*Attached (?:an image|\d+ images): [^\n]*\*$").unwrap());
    let Some((path, text, revision)) = find_note(vault, record) else { return Ok(false) };
    let mut messages: Vec<&chat_model::ChatMessage> = record.messages.iter().map(|m| &**m).collect();
    messages.sort_by_key(|m| m.created_at);
    let holds = |m: &&chat_model::ChatMessage| {
        m.images.as_ref().is_some_and(|i| !i.is_empty())
            || m.files.as_ref().is_some_and(|f| !f.is_empty())
            || !reply_pictures(&m.text).is_empty()
    };
    if !messages.iter().any(holds) {
        return Ok(false);
    }
    let assets = place_assets(vault, &path, &messages, dirs);
    let heads: Vec<usize> = YOU.find_iter(&text).map(|m| m.start()).collect();
    let users: Vec<&&chat_model::ChatMessage> = messages.iter().filter(|m| m.role == chat_model::Role::User).collect();
    let mut out = text.clone();
    // From the last section back, so earlier offsets hold.
    for (nth, message) in users.iter().enumerate().rev() {
        let Some(&start) = heads.get(nth) else { continue };
        let end = text[start + 1..].find("\n## ").map_or(text.len(), |i| start + 1 + i);
        let mut section = text[start..end].to_owned();
        let embeds: Vec<String> =
            message.images.iter().flatten().filter_map(|i| assets.images.get(&i.id)).map(|p| format!("![[{p}]]")).collect();
        if !embeds.is_empty()
            && let Some(line) = ATTACHED.find(&section).map(|m| m.range())
        {
            section.replace_range(line, &embeds.join("\n"));
        }
        let files: Vec<chat_model::ChatFile> = message.files.iter().flatten().cloned().collect();
        let links: Vec<String> = files
            .iter()
            .filter_map(|f| assets.files.get(&f.id))
            .map(|p| format!("- [[{p}]]"))
            .filter(|l| !section.contains(l.as_str()))
            .collect();
        if !links.is_empty() {
            let summary = format!("*{}*", chat_model::attachments::summary(&files));
            if let Some(at) = section.find(&summary) {
                section.insert_str(at + summary.len(), &format!("\n\n{}", links.join("\n")));
            }
        }
        out.replace_range(start..end, &section);
    }
    for (picture, vault_path) in &assets.pictures {
        for (found, span) in reply_pictures(&out.clone()).into_iter().rev() {
            if &found == picture {
                out.replace_range(span, &format!("![[{vault_path}]]"));
            }
        }
    }
    if out == text {
        return Ok(false);
    }
    let file = safe_join(vault, &path).ok_or("The note's path leaves the vault.")?;
    match write_atomic(&file, out.as_bytes(), Some(&revision)) {
        Ok(_) => Ok(true),
        Err(WriteError::Conflict) => Err("The conversation note changed while its images were being added.".into()),
        Err(WriteError::Io(error)) => Err(error.to_string()),
    }
}

/// Appends what finished since `note.through` (or writes the note anew) and
/// returns where the note is and how far it goes. A conflicting edit
/// leaves `through` unchanged, so the next turn retries.
pub fn write_note(vault: &Path, record: &ThreadRecord, settings: &NoteSettings, dirs: &ChatDirs) -> Result<ChatNote, String> {
    let existing = find_note(vault, record);
    let through = if existing.is_some() { record.meta.note.as_ref().map(|n| n.through).unwrap_or(0) } else { 0 };
    let running: Vec<&str> = record.turns.iter().filter(|t| t.state == TurnState::Running).map(|t| t.id.as_str()).collect();
    let done = |created: i64, turn: Option<&String>| created > through && !turn.is_some_and(|t| running.contains(&t.as_str()));
    let messages: Vec<&chat_model::ChatMessage> =
        record.messages.iter().map(|m| &**m).filter(|m| done(m.created_at, m.turn_id.as_ref()) && !m.is_streaming()).collect();
    let activities: Vec<&chat_model::ChatActivity> = record
        .activities
        .iter()
        .map(|a| &**a)
        .filter(|a| done(a.created_at, a.turn_id.as_ref()) && a.status != ActivityStatus::Running)
        .collect();
    // The note's place decides where its attachments go (a `./` setting is beside it).
    let folder = settings.folder();
    let name = conversation_file_name(&record.meta.title, record.meta.created_at);
    let note_path = existing.as_ref().map(|(path, ..)| path.clone()).unwrap_or_else(|| format!("{folder}/{name}.md"));
    let assets = place_assets(vault, &note_path, &messages, dirs);
    let body =
        conversation_turns_with(&messages, &activities, &record.meta.vault, record.meta.created_at, record.provider().name(), &assets);
    if body.is_empty() {
        return match existing {
            Some((path, ..)) => Ok(ChatNote { path, through }),
            None => record.meta.note.clone().ok_or_else(|| "Nothing to write yet.".into()),
        };
    }
    let latest = messages.iter().map(|m| m.created_at).chain(activities.iter().map(|a| a.created_at)).fold(through, i64::max);
    if let Some((path, text, revision)) = existing {
        let separator = if text.ends_with("\n\n") {
            ""
        } else if text.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        };
        let next = format!("{text}{separator}{body}\n");
        let file = safe_join(vault, &path).ok_or("The note's path leaves the vault.")?;
        return match write_atomic(&file, next.as_bytes(), Some(&revision)) {
            Ok(_) => Ok(ChatNote { path, through: latest }),
            Err(WriteError::Conflict) => Err("The conversation note changed while it was being written; the next reply adds to it.".into()),
            Err(WriteError::Io(error)) => Err(error.to_string()),
        };
    }
    let created = chrono::DateTime::from_timestamp_millis(record.meta.created_at)
        .map(|d| d.with_timezone(&chrono::Local).date_naive())
        .unwrap_or_default();
    let header = conversation_header(&record.meta.id, &record.meta.title, record.meta.created_at);
    let (content, _) =
        note_model::creation::properties::with_note_properties(&format!("{header}\n{body}\n"), created, settings.daily.as_ref(), false);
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
        let text =
            set_property("---\nchatGeneratedTitles: true\n---\n", "chatTitleInstructions", &SettingValue::Text(rules.into())).unwrap();
        std::fs::write(vault.join(".second-brain/settings.md"), &text).unwrap();
        assert_eq!(NoteSettings::read(&vault).title_instructions.as_deref(), Some(rules), "{text}");
        let text = set_property(&text, "chatTitleInstructions", &SettingValue::Text(String::new())).unwrap();
        std::fs::write(vault.join(".second-brain/settings.md"), &text).unwrap();
        assert_eq!(NoteSettings::read(&vault).title_instructions, None);
        assert!(NoteSettings::read(&vault).titles());
        let _ = std::fs::remove_dir_all(&vault);
    }
}
