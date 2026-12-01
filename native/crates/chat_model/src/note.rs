//! A chat as a vault note (`src/shared/chat-markdown.ts`; product spec §3):
//! roles as `## You · 14:02` / `## Codex · 14:03` headings, chips as wiki
//! links, quoted passages as callouts that never draw reader highlights, the
//! agent's work as a folded `[!summary]-` list, and `chat: <id>` in the
//! frontmatter so the note can be found again after a move. Times are local.

use crate::context::{citation_link, context_references, plain_reader_links};
use crate::types::{ActivityKind, ActivityStatus, ChatActivity, ChatMessage, ContextRecord, Millis, Role};
use chrono::{Local, TimeZone};
use regex::Regex;
use std::sync::LazyLock;

/// Where a chat's images and files are in the vault, for its note to embed
/// and link them (copied there by `chat_store::notes`): by image id, by
/// file id, and by the absolute path of a picture a reply shows.
#[derive(Clone, Debug, Default)]
pub struct NoteAssets {
    pub images: std::collections::HashMap<String, String>,
    pub files: std::collections::HashMap<String, String>,
    pub pictures: std::collections::HashMap<String, String>,
}

/// A reply's pictures shown from absolute paths (`![alt](</path/x.png>)`,
/// as the app tools give them): each path, and the whole image's span.
pub fn reply_pictures(text: &str) -> Vec<(String, std::ops::Range<usize>)> {
    static PICTURE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)!\[[^\]\n]*\]\(<?(/[^)>\n]+?\.(?:png|jpe?g|gif|webp))>?\)").unwrap());
    PICTURE.captures_iter(text).map(|c| (c[1].to_owned(), c.get(0).unwrap().range())).collect()
}

/// A vault path as an embed or a link that resolves exactly.
fn vault_link(path: &str, embed: bool) -> String {
    format!("{}[[{path}]]", if embed { "!" } else { "" })
}

fn local(time: Millis) -> chrono::DateTime<Local> {
    Local.timestamp_millis_opt(time).single().unwrap_or_else(|| Local.timestamp_millis_opt(0).unwrap())
}

pub fn local_date(time: Millis) -> String {
    local(time).format("%Y-%m-%d").to_string()
}

pub fn local_time(time: Millis) -> String {
    local(time).format("%H:%M").to_string()
}

/// `2026-09-26 Title`, safe as a filename on every desktop platform.
pub fn conversation_file_name(title: &str, created: Millis) -> String {
    let replaced: String = title
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']') || (c as u32) < 0x20 {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c.is_whitespace());
    // `.slice(0, 80)` counts UTF-16 units; BMP titles are the common case.
    let mut name = String::new();
    let mut units = 0;
    for c in trimmed.chars() {
        units += c.len_utf16();
        if units > 80 {
            break;
        }
        name.push(c);
    }
    let name = name.trim();
    format!("{} {}", local_date(created), if name.is_empty() { "Chat" } else { name })
}

pub fn conversation_header(id: &str, title: &str, created: Millis) -> String {
    format!("---\nchat: {id}\ncreated: {} {}\n---\n# {}\n", local_date(created), local_time(created), title.replace('\n', " "))
}

/// The chat id a conversation note was written for.
pub fn conversation_id(content: &str) -> Option<String> {
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---\n(?:[^\n]*\n)*?chat: ([0-9a-f-]{8,})\n(?:[^\n]*\n)*?---\n").unwrap());
    ID.captures(content).map(|c| c[1].to_owned())
}

fn target(path: &str) -> String {
    static MD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.md$").unwrap());
    let stripped = MD.replace(path, "");
    let mut out = String::new();
    for ch in stripped.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '[' => out.push_str("%5B"),
            ']' => out.push_str("%5D"),
            '|' => out.push_str("%7C"),
            '#' => out.push_str("%23"),
            '^' => out.push_str("%5E"),
            _ => out.push(ch),
        }
    }
    out
}

fn label(text: &str) -> String {
    let replaced: String = text.chars().map(|c| if matches!(c, '[' | ']' | '|' | '\r' | '\n') { ' ' } else { c }).collect();
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn wiki(path: &str, text: &str) -> String {
    let label = label(text);
    if label.is_empty() { format!("[[{}]]", target(path)) } else { format!("[[{}|{label}]]", target(path)) }
}

fn source(record: &ContextRecord) -> String {
    match record.kind.as_str() {
        "pdf-selection" | "epub-selection" => citation_link(record),
        "terminal" | "terminal-selection" | "tasks" | "reply-selection" => format!("*{}*", label(record.text("title").unwrap_or(""))),
        // Another chat: its conversation note, else a link the app opens.
        "chat" => match record.text("note").filter(|n| !n.is_empty()) {
            Some(note) => wiki(note, record.text("title").unwrap_or("")),
            None => crate::links::markdown_link(
                record.text("title").unwrap_or(""),
                &crate::links::chat_href(record.text("thread").unwrap_or("")),
            ),
        },
        // A citation: a link back to the passage in its chat.
        "chat-quote" => crate::links::markdown_link(record.text("title").unwrap_or(""), &quote_href(record)),
        _ => wiki(record.text("path").unwrap_or(""), record.text("title").unwrap_or("")),
    }
}

/// A citation's back-link: its message, the passage's first line marked.
pub fn quote_href(record: &ContextRecord) -> String {
    let passage = crate::links::passage(record.text("text").unwrap_or(""));
    crate::links::message_href(record.text("thread").unwrap_or(""), record.text("message").unwrap_or(""), Some(&passage))
}

fn line_scope(start: i64, end: i64) -> String {
    if start == end { format!(", line {start}") } else { format!(", lines {start}–{end}") }
}

fn scope(record: &ContextRecord) -> String {
    let n = |r: &serde_json::Map<String, serde_json::Value>, k: &str| r.get(k).and_then(|v| v.as_f64()).unwrap_or(0.) as i64;
    match record.kind.as_str() {
        "note-selection" => record.object("range").map(|r| line_scope(n(r, "lineStart"), n(r, "lineEnd"))).unwrap_or_default(),
        "terminal-selection" => line_scope(n(&record.fields, "lineStart"), n(&record.fields, "lineEnd")),
        "code-selection" => {
            let cell = record.fields.get("cell").and_then(|v| v.as_f64()).map(|c| format!(", cell {}", c as i64)).unwrap_or_default();
            format!("{cell}{}", line_scope(n(&record.fields, "lineStart"), n(&record.fields, "lineEnd")))
        }
        _ => String::new(),
    }
}

fn quoted(text: &str) -> String {
    text.split('\n').map(|line| format!("> {line}").trim_end().to_owned()).collect::<Vec<_>>().join("\n")
}

/// The user's words with chips as links, followed by the passages they quoted.
fn user_section(message: &ChatMessage, assets: &NoteAssets) -> String {
    let records: &[ContextRecord] = message.context.as_deref().unwrap_or(&[]);
    let mut text = String::new();
    let mut cursor = 0;
    for reference in context_references(&message.text) {
        text.push_str(&message.text[cursor..reference.start]);
        match records.iter().find(|r| r.id == reference.id) {
            Some(record) => text.push_str(&source(record)),
            None => text.push_str(&reference.label),
        }
        cursor = reference.end;
    }
    text.push_str(&message.text[cursor..]);
    let mut blocks = vec![plain_reader_links(text.trim())];
    if let Some(images) = message.images.as_ref().filter(|i| !i.is_empty()) {
        // Images copied into the vault are embedded; any that couldn't be are named.
        let (embedded, named): (Vec<_>, Vec<_>) = images.iter().partition(|i| assets.images.contains_key(&i.id));
        if !embedded.is_empty() {
            blocks.push(embedded.iter().map(|i| vault_link(&assets.images[&i.id], true)).collect::<Vec<_>>().join("\n"));
        }
        if !named.is_empty() {
            let names: Vec<String> =
                named.iter().map(|i| i.name.chars().map(|c| if matches!(c, '*' | '_' | '[' | ']') { ' ' } else { c }).collect()).collect();
            let head = if named.len() == 1 { "Attached an image".to_owned() } else { format!("Attached {} images", named.len()) };
            blocks.push(format!("*{head}: {}*", names.join(", ")));
        }
    }
    if let Some(files) = message.files.as_ref().filter(|f| !f.is_empty()) {
        blocks.push(format!("*{}*", crate::attachments::summary(files)));
        let links: Vec<String> =
            files.iter().filter_map(|f| assets.files.get(&f.id)).map(|path| format!("- {}", vault_link(path, false))).collect();
        if !links.is_empty() {
            blocks.push(links.join("\n"));
        }
    }
    for record in records {
        let kind = record.kind.as_str();
        if !matches!(
            kind,
            "note-selection"
                | "pdf-selection"
                | "epub-selection"
                | "terminal-selection"
                | "code-selection"
                | "reply-selection"
                | "chat-quote"
        ) {
            continue;
        }
        let body = if kind == "terminal-selection" || kind == "code-selection" {
            let language = if kind == "code-selection" { record.text("language").unwrap_or("") } else { "" };
            format!("```{language}\n{}\n```", record.text("text").unwrap_or("").replace("```", "`\u{200b}``"))
        } else {
            record.text("text").unwrap_or("").to_owned()
        };
        let comment = record
            .text("comment")
            .map(str::trim)
            .filter(|c| !c.is_empty() && kind == "chat-quote")
            .map(|c| format!("\n>\n{}", quoted(&format!("*Comment:* {c}"))))
            .unwrap_or_default();
        blocks.push(format!("> [!quote] {}{}\n{}{comment}", source(record), scope(record), quoted(&body)));
    }
    blocks.into_iter().filter(|b| !b.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// `vaultRelativeLinks`: Codex cites files by absolute path, often with a
/// line suffix; keep links working in the vault.
pub fn vault_relative_links(text: &str, root: &str) -> String {
    if root.is_empty() {
        return text.to_owned();
    }
    let pattern = format!(r"\]\(<?{}/([^)>]+?)(?::\d+(?::\d+)?|#L\d+(?:C\d+)?(?:-L\d+(?:C\d+)?)?)?>?\)", regex::escape(root));
    let Ok(re) = Regex::new(&pattern) else { return text.to_owned() };
    re.replace_all(text, |c: &regex::Captures| format!("](<{}>)", &c[1])).into_owned()
}

fn work_summary(activities: &[&ChatActivity], root: &str, agent: &str) -> String {
    static SHELL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/bin/(?:ba|z)?sh -lc ").unwrap());
    static QUOTES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)^(['"])(.*)(['"])$"#).unwrap());
    static MD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.md$").unwrap());
    let steps: Vec<String> = activities
        .iter()
        .filter(|a| a.kind != ActivityKind::Reasoning)
        .map(|activity| {
            let files: Option<Vec<String>> = activity.files.as_ref().map(|files| {
                files
                    .iter()
                    .map(|file| {
                        let prefix = format!("{root}/");
                        let path = if !root.is_empty() && file.path.starts_with(&prefix) {
                            &file.path[prefix.len()..]
                        } else {
                            file.path.as_str()
                        };
                        if MD.is_match(path) && !path.starts_with('/') {
                            let name = path.rsplit('/').next().unwrap_or(path);
                            wiki(path, &MD.replace(name, ""))
                        } else {
                            format!("`{path}`")
                        }
                    })
                    .collect()
            });
            let detail = match (&activity.kind, activity.detail.as_deref()) {
                (ActivityKind::Command, Some(detail)) if !detail.is_empty() => {
                    let stripped = SHELL.replace(detail, "");
                    let unquoted = match QUOTES.captures(&stripped) {
                        Some(c) if c[1] == c[3] => c[2].to_owned(),
                        _ => stripped.into_owned(),
                    };
                    let cleaned: String = unquoted.replace('`', "'");
                    // `.slice(0, 120)` in UTF-16 units.
                    let mut cut = String::new();
                    let mut units = 0;
                    for c in cleaned.chars() {
                        units += c.len_utf16();
                        if units > 120 {
                            break;
                        }
                        cut.push(c);
                    }
                    format!(" — `{cut}`")
                }
                _ => String::new(),
            };
            let status = match activity.status {
                ActivityStatus::Failed => " (failed)",
                ActivityStatus::Declined => " (declined)",
                _ => "",
            };
            let tail = match &files {
                Some(files) if !files.is_empty() && activity.kind == ActivityKind::FileChange => format!(": {}", files.join(", ")),
                _ => detail,
            };
            format!("> - {}{status}{tail}", label(&activity.title))
        })
        .collect();
    if steps.is_empty() {
        return String::new();
    }
    let count = if steps.len() == 1 { "1 step".to_owned() } else { format!("{} steps", steps.len()) };
    format!("> [!summary]- {agent} worked through {count}\n{}", steps.join("\n"))
}

/// `conversationTurns`: finished messages and activity in time order, each
/// user message under `## You`, each run of replies and work under the agent.
pub fn conversation_turns(messages: &[&ChatMessage], activities: &[&ChatActivity], root: &str, created_at: Millis, agent: &str) -> String {
    conversation_turns_with(messages, activities, root, created_at, agent, &NoteAssets::default())
}

/// [`conversation_turns`], embedding the images and linking the files
/// `assets` has placed in the vault.
pub fn conversation_turns_with(
    messages: &[&ChatMessage],
    activities: &[&ChatActivity],
    root: &str,
    created_at: Millis,
    agent: &str,
    assets: &NoteAssets,
) -> String {
    enum Item<'a> {
        Message(&'a ChatMessage),
        Activity(&'a ChatActivity),
    }
    let mut items: Vec<(Millis, Item)> = messages
        .iter()
        .map(|m| (m.created_at, Item::Message(m)))
        .chain(activities.iter().map(|a| (a.created_at, Item::Activity(a))))
        .collect();
    // A stable sort, as Array.prototype.sort is: messages before activities at equal times.
    items.sort_by_key(|(at, _)| *at);
    let day = local_date(created_at);
    let heading = |role: &str, time: Millis| {
        let date = local_date(time);
        if date == day { format!("## {role} · {}", local_time(time)) } else { format!("## {role} · {date} {}", local_time(time)) }
    };
    let mut blocks: Vec<String> = Vec::new();
    let mut role: Option<Role> = None;
    let mut work: Vec<&ChatActivity> = Vec::new();
    let flush = |work: &mut Vec<&ChatActivity>, blocks: &mut Vec<String>| {
        let summary = work_summary(work, root, agent);
        if !summary.is_empty() {
            blocks.push(summary);
        }
        work.clear();
    };
    for (at, item) in items {
        match item {
            Item::Activity(activity) => {
                if role != Some(Role::Assistant) {
                    blocks.push(heading(agent, at));
                    role = Some(Role::Assistant);
                }
                work.push(activity);
            }
            Item::Message(message) if message.role == Role::User => {
                flush(&mut work, &mut blocks);
                blocks.push(heading("You", message.created_at));
                blocks.push(user_section(message, assets));
                role = Some(Role::User);
            }
            Item::Message(message) => {
                if message.text.trim().is_empty() {
                    continue;
                }
                if role != Some(Role::Assistant) {
                    blocks.push(heading(agent, message.created_at));
                    role = Some(Role::Assistant);
                }
                flush(&mut work, &mut blocks);
                // A picture the reply shows from the chat's own folder: its copy in the vault.
                let mut text = message.text.trim().to_owned();
                for (path, span) in reply_pictures(&text).into_iter().rev() {
                    if let Some(vault_path) = assets.pictures.get(&path) {
                        text.replace_range(span, &vault_link(vault_path, true));
                    }
                }
                blocks.push(plain_reader_links(&vault_relative_links(&text, root)));
            }
        }
    }
    flush(&mut work, &mut blocks);
    blocks.join("\n\n")
}

/// `noteBefore`: the note with your `nth` message and everything after it
/// cut off; `None` when its heading isn't there.
pub fn note_before(content: &str, nth: usize) -> Option<String> {
    static YOU: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^## You · .*$").unwrap());
    YOU.find_iter(content).nth(nth).map(|m| format!("{}\n", content[..m.start()].trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn at(hour: u32, minute: u32, day: u32) -> Millis {
        Local.with_ymd_and_hms(2026, 9, day, hour, minute, 0).unwrap().timestamp_millis()
    }

    fn message(value: serde_json::Value) -> ChatMessage {
        serde_json::from_value(value).unwrap()
    }

    fn activity(value: serde_json::Value) -> ChatActivity {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn names_and_heads_the_note_so_it_can_be_found_again() {
        assert_eq!(conversation_file_name("What/is: \"this\"? #idea", at(9, 0, 26)), "2026-09-26 What is this idea");
        assert_eq!(conversation_file_name("...", at(9, 0, 26)), "2026-09-26 Chat");
        let header = conversation_header("3f1c2a9e-0000-4000-8000-000000000000", "Garden thoughts", at(14, 2, 26));
        assert_eq!(header, "---\nchat: 3f1c2a9e-0000-4000-8000-000000000000\ncreated: 2026-09-26 14:02\n---\n# Garden thoughts\n");
        assert_eq!(conversation_id(&format!("{header}\n## You · 14:02\n")).as_deref(), Some("3f1c2a9e-0000-4000-8000-000000000000"));
        assert_eq!(conversation_id("---\ntags: [x]\n---\n# Other note"), None);
    }

    #[test]
    fn writes_roles_links_for_chips_quoted_passages_and_a_folded_work_summary() {
        let user = message(json!({ "id": "u1", "role": "user", "createdAt": at(14, 2, 26), "turnId": "t1",
            "text": "Compare [Garden](brain-context://v1/note/note_a1) with [A p. 4](brain-context://v1/pdf-selection/pdf-selection_b2) please",
            "context": [
                { "kind": "note", "id": "note_a1", "path": "Ideas/Garden.md", "title": "Garden", "capture": { "revision": "r1", "content": "# Garden", "truncated": false, "unsaved": false } },
                { "kind": "pdf-selection", "id": "pdf-selection_b2", "path": "Papers/A.pdf", "title": "A", "text": "First line\nSecond line", "page": 4, "link": "[[/Papers/A.pdf#page=4&selection=0,0,1,5|A, page 4]]" },
                { "kind": "note-selection", "id": "note-selection_c3", "path": "Welcome.md", "title": "Welcome", "text": "Unreferenced chips are still quoted.", "range": { "from": 1, "to": 9, "lineStart": 3, "lineEnd": 3 } }
            ] }));
        let work = [
            activity(
                json!({ "id": "a1", "turnId": "t1", "kind": "command", "status": "completed", "title": "Read Garden.md", "detail": "/bin/zsh -lc 'cat Ideas/Garden.md'", "createdAt": at(14, 3, 26), "updatedAt": at(14, 3, 26) }),
            ),
            activity(
                json!({ "id": "a2", "turnId": "t1", "kind": "reasoning", "status": "completed", "title": "Thought", "detail": "hidden", "createdAt": at(14, 3, 26), "updatedAt": at(14, 3, 26) }),
            ),
            activity(
                json!({ "id": "a3", "turnId": "t1", "kind": "file-change", "status": "declined", "title": "Proposed edit to Garden.md", "files": [{ "path": "/vault/Ideas/Garden.md", "kind": "update" }], "createdAt": at(14, 4, 26), "updatedAt": at(14, 4, 26) }),
            ),
        ];
        let reply = message(
            json!({ "id": "assistant:m1", "role": "assistant", "createdAt": at(14, 5, 26), "turnId": "t1", "text": "See [Garden](/vault/Ideas/Garden.md:12) for the details." }),
        );
        let markdown = conversation_turns(&[&reply, &user], &work.iter().collect::<Vec<_>>(), "/vault", at(14, 2, 26), "Codex");
        assert_eq!(
            markdown,
            [
                "## You · 14:02",
                "Compare [[Ideas/Garden|Garden]] with [[Papers/A.pdf#page=4|A, page 4]] please",
                "> [!quote] [[Papers/A.pdf#page=4|A, page 4]]\n> First line\n> Second line",
                "> [!quote] [[Welcome|Welcome]], line 3\n> Unreferenced chips are still quoted.",
                "## Codex · 14:03",
                "> [!summary]- Codex worked through 2 steps\n> - Read Garden.md — `cat Ideas/Garden.md`\n> - Proposed edit to Garden.md (declined): [[Ideas/Garden|Garden]]",
                "See [Garden](<Ideas/Garden.md>) for the details.",
            ]
            .join("\n\n")
        );
    }

    #[test]
    fn dates_turns_on_later_days_and_skips_empty_replies() {
        let later = message(json!({ "id": "u2", "role": "user", "createdAt": at(9, 30, 27), "text": "Next morning" }));
        let empty = message(json!({ "id": "assistant:x", "role": "assistant", "createdAt": at(9, 31, 27), "text": "  " }));
        assert_eq!(
            conversation_turns(&[&later, &empty], &[], "/vault", at(14, 0, 26), "Codex"),
            "## You · 2026-09-27 09:30\n\nNext morning"
        );
    }

    #[test]
    fn keeps_links_outside_the_vault_untouched() {
        assert_eq!(
            vault_relative_links("[a](/other/a.md) [b](</vault/B note.md>) [c](https://x.y)", "/vault"),
            "[a](/other/a.md) [b](<B note.md>) [c](https://x.y)"
        );
    }

    #[test]
    fn cuts_the_note_before_a_message() {
        let note = "# T\n\n## You · 10:00\n\nOne\n\n## Codex · 10:01\n\nA\n\n## You · 10:02\n\nTwo\n";
        assert_eq!(note_before(note, 1).as_deref(), Some("# T\n\n## You · 10:00\n\nOne\n\n## Codex · 10:01\n\nA\n"));
        assert_eq!(note_before(note, 2), None);
    }
}
