//! Learn's list tools (docs/learn-language-courses.md, section 6, "How the
//! tutor makes a course from lists"): the deck builder's `inspect_list`,
//! `import_deck` and `resolve_links`, and `import_report`, which the tutor
//! shows the learner before the lesson leaves its curriculum stage
//! ([`gate`], checked by `set_stage`).
//!
//! - **Familiar shapes** (AGENTS.md, "Tools for agents"): `import_deck`
//!   maps columns to fields as Anki's CSV import does, reading its file
//!   headers (`#separator`, `#columns`, `#deck column`, `#tags column`,
//!   `#html`); `dry_run` is `--dry-run` / `rsync -n`: the same work, nothing
//!   written.
//! - **What it writes:** only inside the lesson's folder (its decks, the
//!   import record under `Research/Lists/`), never the list itself. The
//!   decks are made by `learn::list::import` with `learn::deck`'s writers,
//!   the same notes `write_deck` makes.
//! - **Packs:** a deck with `pack:` links each row through the pack the app
//!   registered (`learn::pack::registry`); nothing here is about a subject.

use super::learn_tools::{Target, lesson, plural, read, strings, unknown_keys, with_library, write};
use crate::agent_tools::{Call, Category, Effect, Tool, ToolResult, boolean, ready, string};
use gpui_kit::*;
use learn::deck::{Review, ReviewKind};
use learn::library::{LessonData, Library};
use learn::list::import::{self, Mapping, Settings, TaughtIn, Vault};
use learn::list::record::{self, Decision, Gate, Record};
use learn::list::{self, Table};
use learn::pipeline::Stage;
use learn::props::{link_target, same_name};
use serde_json::{Value, json};
use std::path::Path;

const DOC: &str = "docs/learn-language-courses.md, section 6";

/// The list a `path` names: a vault path, a [[link]], a path inside the
/// lesson's folder, or a file name found once in the vault.
fn find_list(vault: &Path, folder: &str, raw: &str) -> Result<String, String> {
    let target = link_target(raw);
    let target = target.trim_start_matches('/');
    if target.is_empty() {
        return Err("Name the list's `path` (a vault path or a [[link]]).".into());
    }
    for candidate in [target.to_owned(), format!("{folder}/{target}"), format!("{target}.md")] {
        if vault.join(&candidate).is_file() {
            return Ok(candidate);
        }
    }
    let name = target.rsplit('/').next().unwrap_or(target).to_lowercase();
    let mut found = Vec::new();
    fn walk(root: &Path, at: &Path, name: &str, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(at) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let file = entry.file_name().to_string_lossy().to_lowercase();
            if file.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, name, found);
            } else if file == name || file == format!("{name}.md") {
                found.push(path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/"));
            }
        }
    }
    walk(vault, vault, &name, &mut found);
    found.sort();
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!("No list {target} in the vault.")),
        many => Err(format!("{target} names {} files: {}. Give its vault path.", many.len(), many.join(", "))),
    }
}

fn read_table(vault: &Path, path: &str) -> Result<(Table, String), String> {
    let text = read(vault, path)?;
    Ok((list::read(path, &text)?, text))
}

/// A column given by name or 1-based number.
fn column(table: &Table, value: &Value, what: &str) -> Result<usize, String> {
    let name = match value {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return Err(format!("{what}: a column's name or its number (from 1).")),
    };
    table.column(&name).ok_or_else(|| format!("{what}: no column {name}; the columns are {}.", table.names()))
}

fn optional_column(table: &Table, args: &Value, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => column(table, v, &format!("`{key}`")).map(Some),
    }
}

/// Reviews as `write_deck` takes them; a pack's own kinds allowed with it.
fn reviews(value: Option<&Value>, pack_kinds: &[String]) -> Result<Vec<Review>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let items = value.as_array().ok_or("`reviews` is a list of {name, kind, front, back}.")?;
    items
        .iter()
        .map(|r| {
            unknown_keys(r, &["name", "kind", "front", "back"], "A review", DOC)?;
            let name = r
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Each review has a `name` (recall, recognition, production).")?;
            let kind = ReviewKind::parse(r.get("kind").and_then(Value::as_str).unwrap_or(""));
            if let ReviewKind::Other(k) = &kind
                && !pack_kinds.iter().any(|p| p.eq_ignore_ascii_case(k))
            {
                return Err(format!(
                    "Review {name}: `kind` is flip, type or cloze{}, not {k}.",
                    if pack_kinds.is_empty() { String::new() } else { format!(", or the pack's {}", pack_kinds.join(", ")) }
                ));
            }
            let side = |k: &str| match r.get(k) {
                Some(Value::String(s)) => vec![s.trim().to_owned()],
                v => strings(v),
            };
            let (front, back) = (side("front"), side("back"));
            if front.is_empty() {
                return Err(format!("Review {name}: `front` names the fields on its front."));
            }
            Ok(Review { name: name.to_owned(), kind, front, back })
        })
        .collect()
}

/// Every card in the vault: its id and its deck.
fn vault_cards(library: &Library) -> Vec<(String, String)> {
    library.lessons.iter().flat_map(|l| l.decks.iter()).flat_map(|d| d.cards.iter().map(move |c| (c.id.clone(), d.path.clone()))).collect()
}

/// The import records in the lesson's `Research/Lists/`.
fn records(vault: &Path, folder: &str) -> Vec<(Record, String)> {
    let dir = format!("{folder}/{}", record::FOLDER);
    let Ok(entries) = std::fs::read_dir(vault.join(&dir)) else { return Vec::new() };
    let mut out: Vec<(Record, String)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let path = format!("{dir}/{name}");
            let text = name.ends_with(".md").then(|| std::fs::read_to_string(e.path()).ok()).flatten()?;
            Record::parse(&path, &text).map(|r| (r, text))
        })
        .collect();
    out.sort_by(|a, b| a.0.path.cmp(&b.0.path));
    out
}

/// The record of `list` (a list's path or link, or the record itself).
fn record_of(vault: &Path, folder: &str, list: &str) -> Result<(Record, String), String> {
    let all = records(vault, folder);
    let target = link_target(list);
    all.iter()
        .find(|(r, _)| r.path == target || r.path.trim_end_matches(".md") == target.trim_end_matches(".md"))
        .or_else(|| all.iter().filter(|(r, _)| r.is_of(list)).max_by_key(|(r, _)| r.imported))
        .cloned()
        .ok_or_else(|| format!("No import of {list} in this lesson ({}/{}/): import it with import_deck first.", folder, record::FOLDER))
}

/// The gate before a lesson leaves its curriculum stage: every list
/// `Research/Curriculum.md` assigns (`## Decks`) imported, its uncertain
/// links chosen and its report seen by the learner.
pub(super) fn gate(vault: &Path, data: &LessonData) -> Gate {
    let curriculum = std::fs::read_to_string(vault.join(format!("{}/Research/Curriculum.md", data.lesson.folder))).unwrap_or_default();
    let assigned = record::assigned(&curriculum);
    let records: Vec<Record> = records(vault, &data.lesson.folder).into_iter().map(|(r, _)| r).collect();
    Gate::new(&assigned, &records)
}

/// `set_stage`'s check: moving past the curriculum stage needs the gate met.
pub(super) fn check_stage(vault: &Path, data: &LessonData, next: Stage) -> Result<(), String> {
    let at = |s: Stage| Stage::ALL.iter().position(|x| *x == s).unwrap_or(0);
    if at(data.lesson.stage) > at(Stage::Curriculum) || at(next) <= at(Stage::Curriculum) {
        return Ok(());
    }
    let gate = gate(vault, data);
    if gate.met() {
        return Ok(());
    }
    Err(format!(
        "The lesson can't leave the curriculum stage yet: every list Research/Curriculum.md's `## Decks` assigns is imported, its uncertain links chosen, and its report seen by the learner.\n{}",
        gate.describe()
    ))
}

// ---- inspect_list ----

fn inspect_list(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value();
    if let Err(e) = unknown_keys(&args, &["path", "key", "lesson"], "inspect_list", DOC) {
        return ready(Err(e));
    }
    let t: Target = super::learn_tools::target(&call, cx);
    crate::agent_tools::background(cx, move || {
        let library = super::explainer::reading::scan_library(&t.vault);
        let folder = lesson(&library, &t).map(|d| d.lesson.folder.clone()).unwrap_or_default();
        let path = find_list(&t.vault, &folder, args.get("path").and_then(Value::as_str).unwrap_or(""))?;
        let (table, _) = read_table(&t.vault, &path)?;
        let key = optional_column(&table, &args, "key")?;
        let inspection = list::inspect(&table, key);
        Ok(format!(
            "{}\nNext: clean a copy under Research/Lists/ if it needs it (never the learner's file), then import_deck with `dry_run: true`.",
            inspection.report(&table, &path)
        ))
    })
}

// ---- import_deck ----

const IMPORT_KEYS: [&str; 16] = [
    "path",
    "heading",
    "fields",
    "id_column",
    "unit_column",
    "taught_in_column",
    "taught_in",
    "tags_column",
    "list_gloss",
    "deck",
    "requires",
    "reviews",
    "pack",
    "derived_from",
    "dry_run",
    "lesson",
];

fn import_deck(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value();
    if let Err(e) = unknown_keys(&args, &IMPORT_KEYS, "import_deck", DOC) {
        return ready(Err(e));
    }
    let dry_run = args.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    with_library(&call, cx, move |vault, library, data, _| {
        let folder = data.lesson.folder.clone();
        let source = find_list(vault, &folder, args.get("path").and_then(Value::as_str).unwrap_or(""))?;
        let (table, text) = read_table(vault, &source)?;
        let heading = match args.get("heading") {
            Some(v) => column(&table, v, "`heading`")?,
            None => 0,
        };
        let mut fields: Vec<(String, usize)> = match args.get("fields") {
            Some(Value::Object(map)) => map
                .iter()
                .map(|(k, v)| Ok((k.trim().to_owned(), column(&table, v, &format!("Field {k}"))?)))
                .collect::<Result<_, String>>()?,
            Some(_) => return Err("`fields` maps each deck field to its column: {\"term\": \"Term\", \"definition\": 3}.".into()),
            None => Vec::new(),
        };
        if fields.is_empty() {
            return Err(format!("Map the deck's `fields` to columns ({{\"term\": \"Term\"}}); the columns are {}.", table.names()));
        }
        fields.sort_by_key(|(_, c)| *c);
        let unit = optional_column(&table, &args, "unit_column")?.or(table.deck_column);
        let tags = optional_column(&table, &args, "tags_column")?.or(table.tags_column);
        let taught_in = TaughtIn {
            column: optional_column(&table, &args, "taught_in_column")?,
            template: args.get("taught_in").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned),
        };
        let deck = args
            .get("deck")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| table.deck.clone().filter(|_| unit.is_none()))
            .ok_or("Name the decks: `deck`, with `{unit}` when there is a unit column (\"Chapter {unit} terms\").")?;
        let mapping = Mapping {
            heading,
            fields,
            id: optional_column(&table, &args, "id_column")?,
            unit,
            taught_in,
            tags,
            gloss: optional_column(&table, &args, "list_gloss")?,
            deck,
        };
        // The pack, from the app's registry.
        let pack_id = args.get("pack").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let registry = learn::pack::registry();
        let pack = match &pack_id {
            Some(id) => Some(registry.get(id).ok_or_else(|| {
                let ids = registry.ids();
                format!(
                    "No pack {id} in the app{}.",
                    if ids.is_empty() {
                        " (it has none yet; import without `pack`)".to_owned()
                    } else {
                        format!("; it has {}", ids.join(", "))
                    }
                )
            })?),
            None => None,
        };
        let linker = match &pack {
            Some(p) => Some(p.linker().ok_or_else(|| format!("The {} pack has no list linker; import without `pack`.", p.name()))?),
            None => None,
        };
        let pack_kinds = pack.as_ref().map(|p| p.review_kinds()).unwrap_or_default();
        // The skills its cards wait for, when they have no place.
        let requires: Vec<String> = strings(args.get("requires")).iter().map(|r| learn::props::link_name(r)).collect();
        for r in &requires {
            if !data.atoms.iter().any(|a| a.kind == learn::atom::Kind::Skill && same_name(&a.title, r)) {
                return Err(format!("The decks require {r}, which isn't a skill of this lesson."));
            }
        }
        let derived_from = match args.get("derived_from").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            Some(d) => Some(find_list(vault, &folder, d)?),
            None => None,
        };
        let record_path = record::path(&folder, &source);
        let previous = read(vault, &record_path).ok();
        let chosen = previous.as_deref().and_then(|p| Record::parse(&record_path, p)).map(|r| r.chosen).unwrap_or_default();
        let settings = Settings {
            lesson_title: data.lesson.title.clone(),
            lesson_folder: folder.clone(),
            source: source.clone(),
            requires,
            reviews: reviews(args.get("reviews"), &pack_kinds)?,
            pack: pack_id.clone(),
            chosen,
        };
        let decks: Vec<(String, String)> =
            data.decks.iter().filter_map(|d| read(vault, &d.path).ok().map(|t| (d.path.clone(), t))).collect();
        let cards = vault_cards(library);
        let titles: Vec<(String, Option<String>)> =
            data.atoms.iter().map(|a| (a.title.clone(), a.card.as_ref().map(|c| c.deck.clone()))).collect();
        let plan = import::plan(&table, &mapping, &settings, Vault { decks: &decks, cards: &cards, titles: &titles }, linker)?;
        // Only inside the lesson's folder, never the list.
        let inside = format!("{}/", folder.trim_end_matches('/'));
        for (path, _) in plan.files().iter().chain([(record_path.clone(), String::new())].iter()) {
            if !path.starts_with(&inside) || path.contains("/../") {
                return Err(format!("The import would write {path}, outside the lesson's folder ({folder}); it writes only there."));
            }
            if *path == source || derived_from.as_deref() == Some(path.as_str()) {
                return Err(format!(
                    "The import would overwrite the list {path}; a list is never changed by its import (name the decks differently)."
                ));
            }
        }
        if plan.cards() == 0 && plan.decks.iter().all(|d| d.repeated + d.shared == 0) {
            return Err(format!("Nothing to import:\n{}", plan.report(true)));
        }
        let mut out = format!("{}\n{}", plan.report(dry_run), plan.sample_text());
        let pending_text = record::describe(&plan.pending.iter().take(import::BATCH).cloned().collect::<Vec<_>>(), plan.pending.len());
        if dry_run {
            out.push_str("\nNothing was written (dry run). Run it again without `dry_run` to import.\n");
            if !plan.pending.is_empty() {
                out.push_str(&format!(
                    "\n{} rows would be uncertain; after the import, choose each with resolve_links.\n",
                    plan.pending.len()
                ));
            }
            return Ok(out);
        }
        let mut call_args = args.clone();
        if let Some(map) = call_args.as_object_mut() {
            map.remove("dry_run");
            map.remove("lesson");
        }
        let written = record::Written {
            lesson_title: &data.lesson.title,
            list: &source,
            derived_from: derived_from.as_deref(),
            text: &text,
            pack: pack_id.as_deref(),
            call: &serde_json::to_string_pretty(&call_args).unwrap_or_default(),
            at: chrono::Utc::now(),
        };
        let note = record::note(&plan, &written, previous.as_deref())?;
        let mut files = plan.files();
        files.push((record_path.clone(), note));
        write(vault, files)?;
        out.push_str(&format!(
            "\nRecorded in [[{}]], with the report for the learner (the tutor shows it with import_report).\n",
            record_path.trim_end_matches(".md")
        ));
        if !plan.pending.is_empty() {
            out.push('\n');
            out.push_str(&pending_text);
        }
        if let Some(guide) = pack.as_ref().and_then(|p| p.guide().map(str::to_owned)) {
            out.push_str(&format!("\nThe {} pack's guide:\n\n{guide}\n", pack.as_ref().map(|p| p.name().to_owned()).unwrap_or_default()));
        }
        Ok(out)
    })
}

// ---- resolve_links ----

fn resolve_links(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value();
    if let Err(e) = unknown_keys(&args, &["list", "choices", "lesson"], "resolve_links", DOC) {
        return ready(Err(e));
    }
    with_library(&call, cx, move |vault, library, data, _| {
        let list = args.get("list").and_then(Value::as_str).unwrap_or("").to_owned();
        let (rec, rec_text) = record_of(vault, &data.lesson.folder, &list)?;
        let pack_id = rec.pack.clone().ok_or("This import has no pack, so it has no links to choose.")?;
        let pack = learn::pack::registry().get(&pack_id).ok_or_else(|| format!("No pack {pack_id} in the app."))?;
        let linker = pack.linker().ok_or_else(|| format!("The {} pack has no list linker.", pack.name()))?;
        let decks: Vec<(String, String)> = rec.decks.iter().filter_map(|d| read(vault, d).ok().map(|t| (d.clone(), t))).collect();
        let mut decisions = Vec::new();
        for (i, c) in args.get("choices").and_then(Value::as_array).cloned().unwrap_or_default().iter().enumerate() {
            unknown_keys(c, &["card", "entry", "senses", "needs_sense", "reason"], "A choice", DOC)?;
            let card = c
                .get("card")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("Choice {}: name the `card` (its id or heading).", i + 1))?;
            let needs = c.get("needs_sense").and_then(Value::as_bool) == Some(true);
            let entry = c.get("entry").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
            if needs == entry.is_some() {
                return Err(format!("Choice {} ({card}): give either an `entry` (with its `senses`) or `needs_sense: true`.", i + 1));
            }
            let senses = match c.get("senses") {
                Some(Value::Array(items)) => items.iter().map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())).collect(),
                None => Vec::new(),
                Some(_) => return Err(format!("Choice {} ({card}): `senses` is a list of the entry's sense keys.", i + 1)),
            };
            let reason = c.get("reason").and_then(Value::as_str).map(str::trim).unwrap_or("").to_owned();
            if reason.is_empty() {
                return Err(format!("Choice {} ({card}): give a `reason` in a few words.", i + 1));
            }
            decisions.push(Decision { card: card.to_owned(), entry, senses, reason });
        }
        if decisions.is_empty() {
            return Ok(record::describe(&record::batch(&rec, &decks, linker), rec.pending.len()));
        }
        let cards = vault_cards(library);
        let reviewed = |deck: &str, id: &str| {
            read(vault, &learn::deck::schedule_path(deck)).is_ok_and(|s| !learn::deck::card_lines(&s, id).is_empty())
        };
        let (files, done) = record::resolve(&rec_text, &rec, &decks, &cards, &reviewed, linker, &decisions)?;
        write(vault, files.clone())?;
        let after = files.iter().find(|(p, _)| *p == rec.path).and_then(|(p, t)| Record::parse(p, t)).unwrap_or(rec);
        let decks: Vec<(String, String)> = after.decks.iter().filter_map(|d| read(vault, d).ok().map(|t| (d.clone(), t))).collect();
        let next = if after.pending.is_empty() {
            "Every uncertain row is decided.".to_owned()
        } else {
            record::describe(&record::batch(&after, &decks, linker), after.pending.len())
        };
        Ok(format!("Done: {}.\n\n{next}", done.join("; ")))
    })
}

// ---- import_report ----

fn import_report(call: Call, cx: &mut App) -> Task<ToolResult> {
    let args = call.args.value();
    if let Err(e) = unknown_keys(&args, &["list", "seen", "comments", "lesson"], "import_report", DOC) {
        return ready(Err(e));
    }
    with_library(&call, cx, move |vault, _, data, t| {
        let folder = &data.lesson.folder;
        let Some(list) = args.get("list").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
            return Ok(format!("Lists the curriculum assigns (Research/Curriculum.md, `## Decks`):\n{}", gate(vault, data).describe()));
        };
        let (rec, text) = record_of(vault, folder, list)?;
        if args.get("seen").and_then(Value::as_bool) == Some(true) {
            if !t.is_tutor {
                return Err("Only the lesson's tutor records that the learner has seen a report.".into());
            }
            let next = record::seen(&text, chrono::Utc::now(), args.get("comments").and_then(Value::as_str))?;
            write(vault, vec![(rec.path.clone(), next)])?;
            let gate = gate(vault, data);
            return Ok(format!(
                "Recorded that the learner has seen the report of [[{}]]{}.\n\n{}",
                rec.list,
                if args.get("comments").is_some() { ", with their comments (pass them to the deck builder)" } else { "" },
                if gate.met() { "Every assigned list is imported and seen: the lesson can move on.".to_owned() } else { gate.describe() }
            ));
        }
        let mut out = format!("The import of [[{}]] ([[{}]]):\n\n{}\n", rec.list, rec.path.trim_end_matches(".md"), rec.report);
        // The report is the import's; what the choices since have changed.
        if !rec.chosen.is_empty() {
            let (needs, entries) = rec.chosen.iter().partition::<Vec<_>, _>(|c| c.entry.is_none());
            out.push_str(&format!(
                "\nSince the import: {} uncertain rows chosen with resolve_links ({} linked to an entry, {} marked Needs a sense).\n",
                rec.chosen.len(),
                entries.len(),
                needs.len()
            ));
        }
        let mut needing: Vec<String> = Vec::new();
        let mut cards = 0;
        for d in &rec.decks {
            if let Some(deck) = read(vault, d).ok().and_then(|t| learn::deck::Deck::parse(d, &t)) {
                cards += deck.cards.len();
                needing.extend(deck.cards.iter().filter(|c| c.needs_sense()).map(|c| c.heading.clone()));
            }
        }
        if cards > 0 {
            out.push_str(&format!(
                "Now: {} of its {} cards need a sense{}{}\n",
                needing.len(),
                cards,
                if needing.is_empty() { "." } else { ": " },
                needing.iter().take(20).cloned().collect::<Vec<_>>().join(", ") + if needing.len() > 20 { ", …" } else { "" }
            ));
        }
        out.push_str(&format!("\n## Sample\n\n{}\n", rec.sample));
        if !rec.pending.is_empty() {
            out.push_str(&format!("\n{} uncertain links still to choose (the deck builder's resolve_links).\n", rec.pending.len()));
        }
        out.push_str(match rec.seen {
            Some(_) => "\nThe learner has seen it.\n",
            None => {
                "\nShow the learner this report and the sample in a few lines, then record it with `seen: true` (and their comments).\n"
            }
        });
        Ok(out)
    })
}

fn column_arg(description: &str) -> Value {
    json!({ "type": ["string", "integer"], "description": description })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "inspect_list",
            category: Category::Learn,
            effect: Effect::Reads,
            description: "Reads a list (a table of items to remember: CSV, TSV, a Markdown table in a note, or an Anki text export with Anki's file headers #separator, #columns, #deck column, #tags column, #html) and reports what an import needs to know, before one: its format, each column (filled and empty cells, distinct values, the values of a column with few, such as a unit's), sample rows, and anything odd: duplicate keys (`key` names the column to count by, the first by default), rows with no key, markers that recur at the start or end of one column's cells (a trailing * or †), and rows that look like a different kind (a heading row, a phrase among single terms, text in a column of numbers, more cells than columns). docs/learn-language-courses.md, section 6.",
            schema: || {
                (
                    json!({ "path": string("The list: a vault path or a [[link]] (a file name found once in the vault will do)."), "key": column_arg("The column duplicates are counted by: its name or number (from 1). The first by default."), "lesson": string("The lesson (its note's path or title). Leave it out to use your own lesson.") }),
                    &["path"],
                )
            },
            title: |args, running| format!("{} {}", if running { "Reading" } else { "Read" }, args.show("path")),
            run: inspect_list,
        },
        Tool {
            name: "import_deck",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "Imports a list as decks, as Anki's CSV import does (its field mapping and file headers: #separator, #columns, #deck column, #tags column, #html; docs/learn-language-courses.md, section 6). `heading` is the column naming each card (Anki's first field; default the first column), `fields` maps each deck field to its column ({\"term\": \"Term\", \"definition\": 3}), `unit_column` splits rows into one deck per unit, named by `deck` with {unit} (\"Chapter {unit} terms\"), `taught_in` makes each card's place from a template with {Column} placeholders, {} for `taught_in_column`'s value and {Column+N} for an offset (\"[[Book.pdf#page={Page+12}]]\"; `taught_in_column` alone uses its value as the place), `tags_column`, `id_column` (a stable id; else made from the heading), `list_gloss` (a column kept on each card, not shown, that a pack matches senses by), `reviews` as write_deck takes them, `requires` (skills the cards wait for when they have no place), and `pack` (link each row through the subject's pack: sure matches taken, uncertain rows returned with candidates for resolve_links, unmatched ones marked Needs a sense). One card per item across the vault: a row whose id is a card elsewhere, or an earlier unit's, becomes a reference to it, not a copy. `dry_run: true` (as --dry-run) reports exactly what it would make (decks and cards per unit, references to cards elsewhere, repeats, renamed headings, rows it couldn't read, links) and writes nothing; run it first. The import writes only the lesson's decks and its record (Research/Lists/<list> import.md, the report the tutor shows the learner), never the list; importing again updates the same cards. `derived_from` names the learner's list when this is a cleaned copy.",
            schema: || {
                let review = json!({ "type": "object", "properties": {
                    "name": string("The review's name: recall, recognition, production."),
                    "kind": string("flip (default), type or cloze; or a kind the deck's pack adds."),
                    "front": { "type": "array", "items": { "type": "string" }, "description": "Fields on the front, in order." },
                    "back": { "type": "array", "items": { "type": "string" }, "description": "Fields on the back, in order." }
                }, "required": ["name", "front"], "additionalProperties": false });
                (
                    json!({
                        "path": string("The list: a vault path or a [[link]]."),
                        "heading": column_arg("The column that names each card (unique in the lesson). Default: the first."),
                        "fields": { "type": "object", "description": "Deck field → its column (name or number from 1): {\"term\": \"Term\", \"region\": \"Region\"}. Short one-line values become properties, longer ones `###` sections." },
                        "id_column": column_arg("A column with a stable id for each row."),
                        "unit_column": column_arg("The column whose value is each row's unit: one deck per unit. Default: Anki's #deck column."),
                        "taught_in_column": column_arg("The column saying where each row is taught (a page)."),
                        "taught_in": string("A template for each card's place: [[Book.pdf#page={Page}]], {} for taught_in_column's value, {Page+12} for an offset."),
                        "tags_column": column_arg("A column of tags (separated by spaces or commas). Default: Anki's #tags column."),
                        "list_gloss": column_arg("A column kept on each card as `list_gloss` (not shown); a pack matches senses by it."),
                        "deck": string("The decks' name, with {unit} when there is a unit column: \"Chapter {unit} terms\"."),
                        "requires": { "type": "array", "items": { "type": "string" }, "description": "Skills of the lesson the cards wait for, when they have no place." },
                        "reviews": { "type": "array", "items": review, "description": "How the cards are reviewed (as write_deck takes them); none: recall (question then answer, else the heading then the text)." },
                        "pack": string("The subject's pack to link each row through, when the app has one."),
                        "derived_from": string("The learner's list this is a cleaned copy of (a vault path or [[link]])."),
                        "dry_run": boolean("true: report what it would make and write nothing (run this first)."),
                        "lesson": string("The lesson (its note's path or title). Leave it out to use your own lesson.")
                    }),
                    &["path", "fields", "deck"],
                )
            },
            title: |args, running| {
                let dry = args.get("dry_run").and_then(Value::as_bool) == Some(true);
                format!(
                    "{} {}",
                    match (dry, running) {
                        (true, true) => "Trying an import of",
                        (true, false) => "Tried an import of",
                        (false, true) => "Importing",
                        (false, false) => "Imported",
                    },
                    args.show("path")
                )
            },
            run: import_deck,
        },
        Tool {
            name: "resolve_links",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "For a list imported through a pack (import_deck with `pack`): chooses each uncertain row's entry, or marks it Needs a sense. Each choice is {card (its id or heading), entry (a candidate's id), senses (the senses this row teaches, by key), reason (a few words)} or {card, needs_sense: true, reason}. The card takes the entry's id, senses and the fields it left empty; an entry already a card elsewhere in the vault makes it a reference to that card. Without `choices` it lists the next batch of uncertain rows with their candidates and senses. Choices are kept in the import's record, so importing again keeps them. docs/learn-language-courses.md, section 6, step 4.",
            schema: || {
                let choice = json!({ "type": "object", "properties": {
                    "card": string("The card: its id or heading."),
                    "entry": string("The chosen candidate's id."),
                    "senses": { "type": "array", "items": { "type": ["string", "integer"] }, "description": "The senses this row teaches, by the candidate's keys." },
                    "needs_sense": boolean("true: no candidate fits; the card stays marked Needs a sense."),
                    "reason": string("Why, in a few words.")
                }, "required": ["card", "reason"], "additionalProperties": false });
                (
                    json!({ "list": string("The list imported (its path or [[link]]), or its import record."), "choices": { "type": "array", "items": choice, "description": "Decisions on uncertain rows; leave out to list the next batch." }, "lesson": string("The lesson (its note's path or title). Leave it out to use your own lesson.") }),
                    &["list"],
                )
            },
            title: |args, running| {
                let n = args.get("choices").and_then(Value::as_array).map_or(0, Vec::len);
                if n == 0 {
                    format!("{} uncertain rows of {}", if running { "Listing" } else { "Listed" }, args.show("list"))
                } else {
                    format!("{} {} for {}", if running { "Choosing" } else { "Chose" }, plural(n, "link", "links"), args.show("list"))
                }
            },
            run: resolve_links,
        },
        Tool {
            name: "import_report",
            category: Category::Learn,
            effect: Effect::Changes,
            description: "A list's import report, for the learner: cards per unit, what is shared with other courses, what is marked Needs a sense, rows not imported, and a sample of the first unit's cards. Without `list`, the lists Research/Curriculum.md assigns (its `## Decks` links) and where each stands: imported, links to choose, seen. Tutor only, with `seen: true`: records that the learner has seen the report (and their `comments`, which go back to the deck builder). The lesson leaves its curriculum stage only when every assigned list is imported, its links chosen and its report seen. docs/learn-language-courses.md, section 6.",
            schema: || {
                (
                    json!({ "list": string("The list (its path or [[link]]) or its import record; leave out for every assigned list."), "seen": boolean("Tutor only: the learner has seen this report and its sample."), "comments": string("The learner's comments on it, in a line or two."), "lesson": string("The lesson (its note's path or title). Leave it out to use your own lesson.") }),
                    &[],
                )
            },
            title: |args, running| {
                if args.get("seen").and_then(Value::as_bool) == Some(true) {
                    format!("{} the report as seen", if running { "Recording" } else { "Recorded" })
                } else {
                    format!("{} the import report", if running { "Reading" } else { "Read" })
                }
            },
            run: import_report,
        },
    ]
}
