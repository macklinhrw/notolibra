//! Notes: reading a note as the user sees it (unsaved edits included), its
//! properties, headings and links, the notes that link to it or name it,
//! the vault's folders and tags, and writing notes through the app.
//!
//! The vault index (`crate::index::of`, no gpui) answers off the UI thread;
//! the UI thread only gathers the open notes' drafts first. Edits go
//! through an open note's draft (`organize::notes::AppNotes`), so its
//! editor, autosave and merging behave as for typing.

use super::{Args, Call, Category, Effect, Tool, ToolResult, background, boolean, clip, integer, note_arg, string};
use gpui_kit::*;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use vault_index::VaultIndex;
use vault_index::links::Destination;

/// A note's text is read up to this many characters per call.
const READ_LIMIT: usize = 40_000;

/// The open notes' unsaved texts, by path.
fn drafts(cx: &App) -> HashMap<String, String> {
    crate::task_notes::drafts(cx, "").into_iter().collect()
}

/// `[[Note|alias]]`, `[[Note#Heading]]`, a path or a title, as a link target.
fn link_target(raw: &str) -> String {
    let raw = raw.trim();
    let inner = raw.strip_prefix("[[").and_then(|r| r.strip_suffix("]]")).unwrap_or(raw);
    inner.split('|').next().unwrap_or(inner).trim().to_owned()
}

/// The note `raw` names: (vault path, fragment). A path that exists wins;
/// else the link is resolved as a click on `[[raw]]` would be.
pub fn resolve_note(index: &VaultIndex, raw: &str) -> Result<(String, String), String> {
    let target = link_target(raw);
    if target.is_empty() {
        return Err("Give `note`: a path, a title or a [[wiki link]].".into());
    }
    let catalog = index.catalog();
    let (base, fragment) = target.split_once('#').map(|(b, f)| (b.to_owned(), f.to_owned())).unwrap_or((target.clone(), String::new()));
    // A path, also one written a moment ago that the catalogue hasn't seen.
    for candidate in [base.clone(), format!("{base}.md")] {
        let candidate = candidate.trim_start_matches('/');
        if catalog.get(candidate).is_some_and(|e| !e.folder) || (!candidate.is_empty() && index.root().join(candidate).is_file()) {
            return Ok((candidate.to_owned(), fragment));
        }
    }
    // A title or alias, as the notes' properties give them.
    let wanted = base.to_lowercase();
    if !base.contains('/')
        && let Some(record) =
            index.records().into_iter().find(|r| r.title.to_lowercase() == wanted || r.aliases.iter().any(|a| a.to_lowercase() == wanted))
    {
        return Ok((record.path.clone(), fragment));
    }
    match index.link("", &target) {
        Ok(destination) => match destination {
            Destination::Note { path, fragment }
            | Destination::Pdf { path, fragment }
            | Destination::Epub { path, fragment }
            | Destination::Code { path, fragment } => Ok((path, fragment)),
            Destination::File { path, .. } => Ok((path.to_string_lossy().into_owned(), String::new())),
            Destination::External { url } => Err(format!("{raw} is a web address ({url}), not a note.")),
        },
        Err(_) => Err(format!("No note is named {raw}. Find it with search_vault or list_notes.")),
    }
}

/// A note's text: its open draft, else the file. (text, unsaved)
fn note_text(vault: &Path, path: &str, drafts: &HashMap<String, String>) -> Result<(String, bool), String> {
    if let Some(text) = drafts.get(path) {
        return Ok((text.clone(), true));
    }
    std::fs::read_to_string(vault.join(path)).map(|t| (t, false)).map_err(|e| format!("{path} couldn't be read: {e}"))
}

/// The note's headings: (line, level, text), outside code fences.
fn headings(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut fence: Option<&str> = None;
    for (number, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
            continue;
        }
        let level = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&level) && trimmed[level..].starts_with(' ') {
            out.push((number + 1, level, trimmed[level..].trim().trim_end_matches('#').trim().to_owned()));
        }
    }
    out
}

/// Lines `from..=to` (1-based) of the section under `heading`, if found.
fn section(text: &str, heading: &str) -> Option<(usize, usize)> {
    let wanted = heading.trim().trim_start_matches('#').trim().to_lowercase();
    let all = headings(text);
    let at = all.iter().position(|(_, _, h)| h.to_lowercase() == wanted)?;
    let (start, level, _) = all[at];
    let end = all[at + 1..].iter().find(|(_, l, _)| *l <= level).map(|(line, _, _)| line - 1).unwrap_or(text.lines().count());
    Some((start, end))
}

fn date_of(ms: f64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn wiki(path: &str) -> String {
    format!("[[{}]]", path.strip_suffix(".md").unwrap_or(path))
}

/// Runs `work` off the UI thread with the vault index and the drafts.
fn with_index(
    call: &Call,
    cx: &App,
    work: impl FnOnce(&VaultIndex, &Path, &Args, &HashMap<String, String>) -> Result<String, String> + Send + 'static,
) -> Task<ToolResult> {
    let (vault, args, drafts) = (call.vault.clone(), call.args.clone(), drafts(cx));
    background(cx, move || {
        let index = crate::index::of(&vault);
        work(&index, &vault, &args, &drafts)
    })
}

fn read_note(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_index(&call, cx, |index, vault, args, drafts| {
        let (path, fragment) = resolve_note(index, &args.required("note")?)?;
        let (text, unsaved) = note_text(vault, &path, drafts)?;
        let total = text.lines().count();
        let heading = args.text("heading").or_else(|| (!fragment.is_empty() && !fragment.starts_with('^')).then_some(fragment));
        let (from, to) = match heading {
            Some(heading) => {
                section(&text, &heading).ok_or_else(|| format!("{path} has no heading “{heading}”. note_info lists its headings."))?
            }
            None => (
                args.int("from_line", 1)?.unwrap_or(1) as usize,
                args.int("to_line", 1)?.map(|t| t as usize).unwrap_or(total).min(total.max(1)),
            ),
        };
        if from > total.max(1) {
            return Err(format!("{path} has {total} lines."));
        }
        let body: Vec<&str> = text.lines().skip(from - 1).take(to + 1 - from).collect();
        let head = format!("{path}{}, lines {from}–{to} of {total}:", if unsaved { " (with unsaved edits)" } else { "" });
        Ok(format!("{head}\n{}", clip(&body.join("\n"), READ_LIMIT, "pass from_line to read on")))
    })
}

fn note_info(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_index(&call, cx, |index, vault, args, drafts| {
        let (path, _) = resolve_note(index, &args.required("note")?)?;
        let (text, unsaved) = note_text(vault, &path, drafts)?;
        let mut out =
            vec![format!("note: {} ({path}){}", vault_index::catalog::title_of(&path), if unsaved { ", with unsaved edits" } else { "" })];
        let record = index.note(&path);
        if let Some(record) = &record {
            out.push(format!("created {}, modified {}", date_of(record.created_ms()), date_of(record.modified_ms())));
            if !record.aliases.is_empty() {
                out.push(format!("aliases: {}", record.aliases.join(", ")));
            }
            if !record.tags.is_empty() {
                out.push(format!("tags: {}", record.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")));
            }
            if !record.header.is_empty() {
                out.push(format!("properties:\n{}", record.header.trim()));
            }
        }
        let heads = headings(&text);
        if !heads.is_empty() {
            out.push("headings (line: heading):".into());
            out.extend(heads.iter().take(200).map(|(line, level, h)| format!("{}{line}: {h}", "  ".repeat(level - 1))));
        }
        if let Some(record) = &record {
            let mut links: Vec<String> = Vec::new();
            for target in record.targets.iter().take(200) {
                let to = match index.link(&path, target) {
                    Ok(destination) => destination.vault_path().map(wiki).unwrap_or_else(|| "outside the vault".into()),
                    Err(_) => "no such note yet".into(),
                };
                links.push(format!("- {target} → {to}"));
            }
            if !links.is_empty() {
                out.push(format!("links out ({}):", record.targets.len()));
                out.extend(links);
            }
        }
        let (groups, _) = index.linked(&path);
        let mentions: usize = groups.iter().map(|g| g.mentions.len()).sum();
        out.push(format!(
            "linked from {} note{} ({mentions} mention{}; linked_mentions lists them)",
            groups.len(),
            if groups.len() == 1 { "" } else { "s" },
            if mentions == 1 { "" } else { "s" }
        ));
        Ok(out.join("\n"))
    })
}

/// Mention groups as the agent reads them, a page of `limit` notes.
fn mention_list(groups: &[note_model::mentions::MentionGroup], what: &str, target: &str, args: &Args) -> Result<String, String> {
    let limit = args.int("limit", 1)?.unwrap_or(30) as usize;
    let offset = args.int("offset", 0)?.unwrap_or(0) as usize;
    let total: usize = groups.iter().map(|g| g.mentions.len()).sum();
    if groups.is_empty() {
        return Ok(format!("No notes {what} {}.", wiki(target)));
    }
    let shown = &groups[offset.min(groups.len())..(offset + limit).min(groups.len())];
    let mut out = vec![format!(
        "{} note{} {what} {} ({total} mention{}){}:",
        groups.len(),
        if groups.len() == 1 { "" } else { "s" },
        wiki(target),
        if total == 1 { "" } else { "s" },
        if shown.len() < groups.len() {
            format!("; notes {}–{} (pass offset {} for more)", offset + 1, offset + shown.len(), offset + shown.len())
        } else {
            String::new()
        }
    )];
    for group in shown {
        out.push(format!("## {} ({})", wiki(&group.path), group.mentions.len()));
        for mention in group.mentions.iter().take(10) {
            let scope = if mention.context.is_empty() { String::new() } else { format!("{} › ", mention.context.join(" › ")) };
            out.push(format!("- {scope}{}", mention.preview.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
        if group.mentions.len() > 10 {
            out.push(format!("- … {} more in this note", group.mentions.len() - 10));
        }
    }
    Ok(out.join("\n"))
}

fn linked_mentions(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_index(&call, cx, |index, _, args, _| {
        let (path, _) = resolve_note(index, &args.required("note")?)?;
        let (groups, _) = index.linked(&path);
        mention_list(&groups, "link to", &path, args)
    })
}

fn unlinked_mentions(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_index(&call, cx, |index, _, args, _| {
        let (path, _) = resolve_note(index, &args.required("note")?)?;
        let names = index.names(&path);
        let groups = index.unlinked(&path, &names, &[]);
        mention_list(&groups, "name without linking", &path, args).map(|text| format!("Looking for: {}.\n{text}", names.join(", ")))
    })
}

fn resolve_link(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_index(&call, cx, |index, _, args, _| {
        let raw = link_target(&args.required("link")?);
        let from = match args.text("from") {
            Some(from) => resolve_note(index, &from)?.0,
            None => String::new(),
        };
        Ok(match index.link(&from, &raw) {
            Ok(Destination::External { url }) => format!("{raw} is the web address {url}."),
            Ok(Destination::File { path, .. }) => format!("{raw} is the file {} (opened by the system).", path.display()),
            Ok(destination) => {
                let path = destination.vault_path().unwrap_or_default().to_owned();
                let fragment = match &destination {
                    Destination::Note { fragment, .. }
                    | Destination::Pdf { fragment, .. }
                    | Destination::Epub { fragment, .. }
                    | Destination::Code { fragment, .. } => fragment.clone(),
                    _ => String::new(),
                };
                format!("{raw} → {path}{}", if fragment.is_empty() { String::new() } else { format!(" (at #{fragment})") })
            }
            Err(error) => format!("{raw} doesn't resolve: {}", error.message),
        })
    })
}

fn list_notes(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_index(&call, cx, |index, _, args, _| {
        let folder = args.text("folder").map(|f| f.trim_matches('/').to_owned()).unwrap_or_default();
        let recursive = args.get("recursive") != Some(&serde_json::Value::Bool(false));
        let limit = args.int("limit", 1)?.unwrap_or(100) as usize;
        let offset = args.int("offset", 0)?.unwrap_or(0) as usize;
        let sort = args.text("sort").unwrap_or_else(|| "modified".into());
        let catalog = index.catalog();
        let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        if !folder.is_empty() && !catalog.get(&folder).is_some_and(|e| e.folder) {
            return Err(format!("There is no folder {folder}."));
        }
        let mut entries: Vec<&vault_index::catalog::FileEntry> = catalog
            .entries()
            .filter(|e| e.path.starts_with(&prefix) && !e.path.split('/').any(|part| part.starts_with('.')))
            .filter(|e| recursive || !e.path[prefix.len()..].contains('/'))
            .filter(|e| !e.folder || !recursive)
            .collect();
        match sort.as_str() {
            "name" => entries.sort_by(|a, b| a.path.to_lowercase().cmp(&b.path.to_lowercase())),
            "created" => entries.sort_by(|a, b| b.stamp.created.cmp(&a.stamp.created)),
            _ => entries.sort_by(|a, b| b.stamp.modified.cmp(&a.stamp.modified)),
        }
        let total = entries.len();
        let mut out = vec![format!(
            "{total} item{} in {}{}, by {sort}{}:",
            if total == 1 { "" } else { "s" },
            if folder.is_empty() { "the vault" } else { folder.as_str() },
            if recursive { " and its folders" } else { "" },
            if total > offset + limit {
                format!(" ({}–{}; pass offset {} for more)", offset + 1, offset + limit, offset + limit)
            } else {
                String::new()
            }
        )];
        for entry in entries.into_iter().skip(offset).take(limit) {
            if entry.folder {
                out.push(format!("- {}/ (folder)", entry.path));
            } else {
                out.push(format!(
                    "- {} (modified {}, {} KB)",
                    entry.path,
                    date_of(entry.stamp.modified_ms()),
                    entry.stamp.size.div_ceil(1024)
                ));
            }
        }
        Ok(out.join("\n"))
    })
}

fn list_tags(call: Call, cx: &mut App) -> Task<ToolResult> {
    with_index(&call, cx, |index, _, args, _| {
        let records = index.records();
        if let Some(tag) = args.text("tag") {
            let tag = tag.trim_start_matches('#').to_lowercase();
            let limit = args.int("limit", 1)?.unwrap_or(100) as usize;
            let mut notes: Vec<&String> =
                records.iter().filter(|r| r.tags.iter().any(|t| t.to_lowercase() == tag)).map(|r| &r.path).collect();
            notes.sort();
            let mut out = vec![format!(
                "{} note{} tagged #{tag}{}:",
                notes.len(),
                if notes.len() == 1 { "" } else { "s" },
                if notes.len() > limit { format!(" (first {limit})") } else { String::new() }
            )];
            out.extend(notes.into_iter().take(limit).map(|p| format!("- {}", wiki(p))));
            return Ok(out.join("\n"));
        }
        let query = args.text("query").map(|q| q.trim_start_matches('#').to_lowercase());
        let mut counts: HashMap<String, usize> = HashMap::new();
        for record in records.iter() {
            for tag in &record.tags {
                *counts.entry(tag.clone()).or_default() += 1;
            }
        }
        let mut tags: Vec<(String, usize)> =
            counts.into_iter().filter(|(t, _)| query.as_ref().is_none_or(|q| t.to_lowercase().contains(q))).collect();
        tags.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let limit = args.int("limit", 1)?.unwrap_or(200) as usize;
        let mut out = vec![format!(
            "{} tag{}{}, most used first:",
            tags.len(),
            if tags.len() == 1 { "" } else { "s" },
            if tags.len() > limit { format!(" (first {limit})") } else { String::new() }
        )];
        out.extend(tags.into_iter().take(limit).map(|(t, n)| format!("- #{t} ({n})")));
        Ok(out.join("\n"))
    })
}

/// `create_note`: written off the UI thread, and in the index before it
/// answers, so the next call finds it by title.
fn create_note(call: Call, cx: &mut App) -> Task<ToolResult> {
    let (vault, args) = (call.vault.clone(), call.args.clone());
    let created = cx.background_spawn(async move {
        let title = args.required("title")?;
        let folder = args.text("folder").unwrap_or_default();
        let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("").to_owned();
        let created = crate::kind_notes::create(
            &vault,
            &folder,
            title.trim(),
            &content,
            chrono::Local::now().naive_local(),
            crate::kind_notes::Taken::Number,
        )?;
        let index = crate::index::of(&vault);
        index.touched([created.path.clone()]);
        index.flush();
        Ok::<_, String>(created.path)
    });
    cx.spawn(async move |cx: &mut AsyncApp| match created.await {
        Ok(path) => {
            if call.args.flag("open") {
                cx.update(|cx| super::app::show(&call, &path, cx));
            }
            ToolResult::ok(format!("Created {path} ({}).", wiki(&path)))
        }
        Err(error) => ToolResult::failed(error),
    })
}

/// `edit_note`: one exact replacement, or text added at the end, through
/// the open draft when there is one. The note is resolved off the UI
/// thread (the index may still be reading the vault), then changed on it.
fn edit_note(call: Call, cx: &mut App) -> Task<ToolResult> {
    let (vault, raw) = (call.vault.clone(), call.args.text("note").unwrap_or_default());
    let resolved = cx.background_spawn(async move { resolve_note(&crate::index::of(&vault), &raw) });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = match resolved.await {
            Ok((path, _)) => cx.update(|cx| apply_edit(&call, &path, cx)),
            Err(error) => Err(error),
        };
        match result {
            Ok(text) => ToolResult::ok(text),
            Err(error) => ToolResult::failed(error),
        }
    })
}

fn apply_edit(call: &Call, path: &str, cx: &mut App) -> Result<String, String> {
    use organize::actions::Notes as _;
    let find = call.args.get("find").and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let replace = call.args.get("replace").and_then(|v| v.as_str()).map(str::to_owned);
    let append = call.args.get("append").and_then(|v| v.as_str()).map(str::to_owned);
    let open = drafts(cx).contains_key(path) || crate::task_notes::is_open(cx, path);
    let mut notes = crate::task_notes::AppNotes::new(cx, &call.vault);
    let text = notes.read(path)?.ok_or_else(|| format!("{path} doesn't exist; create it with create_note."))?;
    let (next, said) = match (find.is_empty(), replace, append) {
        (false, Some(replace), None) => {
            let count = text.matches(&find).count();
            if count != 1 {
                return Err(format!(
                    "`find` occurs {count} times in {path}; give text that occurs exactly once (read_note shows the current text)."
                ));
            }
            (text.replacen(&find, &replace, 1), "Replaced the text")
        }
        (true, None, Some(append)) => {
            let joiner = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
            (format!("{text}{joiner}{append}"), "Added the text at the end")
        }
        _ => return Err("Give either `find` and `replace`, or `append`.".into()),
    };
    notes.write(path, &next)?;
    if !open {
        crate::index::of(&call.vault).note_saved(path, &next);
    }
    Ok(format!("{said} in {path}{}.", if open { " (in its open editor, saved as typing is)" } else { "" }))
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "read_note",
            category: Category::Notes,
            effect: Effect::Reads,
            description: "Read a note as the user sees it, unsaved edits included. Name it by path, title or [[wiki link]]; a link's #heading reads that section. Optionally a line range (`from_line`, `to_line`) or a `heading`. Long notes come in parts: pass `from_line` to go on.",
            schema: || {
                (
                    json!({ "note": note_arg(), "heading": string("Read only this heading's section."), "from_line": integer("First line (1-based).", 1), "to_line": integer("Last line.", 1) }),
                    &["note"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Reading" } else { "Read" }, super::args::short_note(&args.show("note"))),
            run: read_note,
        },
        Tool {
            name: "note_info",
            category: Category::Notes,
            effect: Effect::Reads,
            description: "A note's facts without its text: path, created and modified dates, aliases, tags, properties (frontmatter), headings with line numbers, the links it makes and where each goes, and how many notes link to it.",
            schema: || (json!({ "note": note_arg() }), &["note"]),
            title: |args, running| {
                format!("{} {}", if running { "Looking at" } else { "Looked at" }, super::args::short_note(&args.show("note")))
            },
            run: note_info,
        },
        Tool {
            name: "linked_mentions",
            category: Category::Notes,
            effect: Effect::Reads,
            description: "The notes that link to a note (its backlinks, as the note's Linked mentions panel shows them), each mention with its surrounding text and heading path. Paged by note: `limit` (default 30) and `offset`.",
            schema: || {
                (
                    json!({ "note": note_arg(), "limit": integer("Notes per page (default 30).", 1), "offset": integer("Notes to skip.", 0) }),
                    &["note"],
                )
            },
            title: |args, running| {
                format!("{} links to {}", if running { "Finding" } else { "Found" }, super::args::short_note(&args.show("note")))
            },
            run: linked_mentions,
        },
        Tool {
            name: "unlinked_mentions",
            category: Category::Notes,
            effect: Effect::Reads,
            description: "The notes that name a note (its title or aliases) in their text without linking to it, as the Unlinked mentions panel shows them: candidates for new links. Paged by note: `limit` (default 30) and `offset`.",
            schema: || {
                (
                    json!({ "note": note_arg(), "limit": integer("Notes per page (default 30).", 1), "offset": integer("Notes to skip.", 0) }),
                    &["note"],
                )
            },
            title: |args, running| {
                format!(
                    "{} unlinked mentions of {}",
                    if running { "Finding" } else { "Found" },
                    super::args::short_note(&args.show("note"))
                )
            },
            run: unlinked_mentions,
        },
        Tool {
            name: "resolve_link",
            category: Category::Notes,
            effect: Effect::Reads,
            description: "Where a [[wiki link]] goes, as a click on it would resolve it (aliases, folders, headings, blocks, PDFs and books included), optionally written in the note `from`.",
            schema: || {
                (
                    json!({ "link": string("The link, with or without [[ ]]."), "from": string("The note it is written in (links resolve relative to it).") }),
                    &["link"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Following" } else { "Followed" }, args.show("link")),
            run: resolve_link,
        },
        Tool {
            name: "list_notes",
            category: Category::Notes,
            effect: Effect::Reads,
            description: "List the files in a folder of the vault (notes, PDFs, books, images…), newest first by default (`sort`: modified, created or name), with dates and sizes. `recursive: false` lists the folder's own files and folders only. Paged: `limit` (default 100) and `offset`.",
            schema: || {
                (
                    json!({ "folder": string("Vault-relative folder; omit for the whole vault."), "recursive": boolean("Include sub-folders' files (default true)."), "sort": { "type": "string", "enum": ["modified", "created", "name"] }, "limit": integer("At most this many (default 100).", 1), "offset": integer("Items to skip.", 0) }),
                    &[],
                )
            },
            title: |args, running| {
                format!("{} {}", if running { "Listing" } else { "Listed" }, args.text("folder").unwrap_or_else(|| "the vault".into()))
            },
            run: list_notes,
        },
        Tool {
            name: "list_tags",
            category: Category::Notes,
            effect: Effect::Reads,
            description: "The vault's tags with how many notes use each, most used first (filtered by `query`); or, with `tag`, the notes tagged with it.",
            schema: || {
                (
                    json!({ "query": string("Only tags containing this."), "tag": string("List the notes with this tag instead."), "limit": integer("At most this many.", 1) }),
                    &[],
                )
            },
            title: |args, running| match args.text("tag") {
                Some(tag) => format!("{} notes tagged #{}", if running { "Finding" } else { "Found" }, tag.trim_start_matches('#')),
                None => (if running { "Listing tags" } else { "Listed tags" }).into(),
            },
            run: list_tags,
        },
        Tool {
            name: "create_note",
            category: Category::Notes,
            effect: Effect::Changes,
            description: "Create a note with the vault's new-note properties, in `folder` (default: the vault's root), with Markdown `content`. A taken title gets \" 2\". `open: true` shows it beside the chat. Answers with its path.",
            schema: || {
                (
                    json!({ "title": string("The note's title (its file name, without .md)."), "folder": string("Vault-relative folder."), "content": string("The note's Markdown, after its properties."), "open": boolean("Show it to the user.") }),
                    &["title"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Creating" } else { "Created" }, args.show("title")),
            run: create_note,
        },
        Tool {
            name: "edit_note",
            category: Category::Notes,
            effect: Effect::Changes,
            description: "Change a note through the app: replace the one occurrence of `find` with `replace`, or add `append` at the end. An open note changes in its editor (undoable there) and saves as typing does, so unsaved edits are kept; prefer this to writing the file. Read the note first: `find` must occur exactly once.",
            schema: || {
                (
                    json!({ "note": note_arg(), "find": string("Exact text to replace; it must occur once."), "replace": string("What replaces it."), "append": string("Text to add at the end instead.") }),
                    &["note"],
                )
            },
            title: |args, running| {
                format!("{} {}", if running { "Editing" } else { "Edited" }, super::args::short_note(&args.show("note")))
            },
            run: edit_note,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui_kit's glob brings its own `test` attribute.
    use core::prelude::v1::test;

    #[test]
    fn headings_skip_code_and_sections_end_at_their_level() {
        let text = "# Top\nintro\n## A\na\n```\n# not a heading\n```\n### A1\nx\n## B\nb\n";
        assert_eq!(
            headings(text).iter().map(|h| (h.0, h.1, h.2.as_str())).collect::<Vec<_>>(),
            [(1, 1, "Top"), (3, 2, "A"), (8, 3, "A1"), (10, 2, "B")]
        );
        assert_eq!(section(text, "a"), Some((3, 9)));
        assert_eq!(section(text, "## B"), Some((10, 11)));
        assert_eq!(section(text, "missing"), None);
    }

    #[test]
    fn link_targets_drop_brackets_and_aliases() {
        assert_eq!(link_target("[[Ideas/Garden|the garden]]"), "Ideas/Garden");
        assert_eq!(link_target(" Garden#Seeds "), "Garden#Seeds");
    }
}
