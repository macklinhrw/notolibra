//! `search_vault`: the Search applet's search (ranking, filters, folder
//! scope, unsaved drafts in place of their files), off the UI thread.

use super::{Args, Call, Category, Effect, Tool, ToolResult, background, boolean, integer, string};
use gpui_kit::*;
use note_model::search::{ResultKind, SearchFilters};
use serde_json::json;

/// The line a byte offset falls on (1-based).
fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

fn search_vault(call: Call, cx: &mut App) -> Task<ToolResult> {
    let drafts = crate::task_notes::drafts(cx, "");
    let (vault, args) = (call.vault, call.args);
    background(cx, move || {
        let query = args.required("query")?;
        let limit = args.int("limit", 1)?.unwrap_or(30).min(200) as usize;
        let kind = match args.text("kind").as_deref() {
            Some("pages") => ResultKind::Pages,
            Some("blocks") => ResultKind::Blocks,
            _ => ResultKind::All,
        };
        let filters = SearchFilters {
            kind,
            case_sensitive: args.flag("case_sensitive"),
            whole_word: args.flag("whole_word"),
            exact_phrase: args.flag("exact_phrase"),
        };
        let folder = args.text("folder").map(|f| f.trim_matches('/').to_owned()).unwrap_or_default();
        let index = crate::index::of(&vault);
        let results = crate::index::search_with_drafts(&index, &query, &folder, limit, filters, &drafts);
        let mut out = Vec::new();
        if kind != ResultKind::Blocks {
            out.push(format!(
                "Notes whose title or alias matches ({}{}):",
                results.page_count,
                if results.page_count > results.pages.len() { format!(", first {}", results.pages.len()) } else { String::new() }
            ));
            out.extend(results.pages.iter().map(|hit| format!("- [[{}]]", hit.path.strip_suffix(".md").unwrap_or(&hit.path))));
        }
        if kind != ResultKind::Pages {
            out.push(format!(
                "Passages ({}{}):",
                results.block_count,
                if results.block_count > results.blocks.len() { format!(", first {}", results.blocks.len()) } else { String::new() }
            ));
            for hit in &results.blocks {
                // The line, from the draft or the file, so the agent can read around it.
                let line = drafts
                    .iter()
                    .find(|(p, _)| *p == hit.path)
                    .map(|(_, t)| t.clone())
                    .or_else(|| std::fs::read_to_string(vault.join(&hit.path)).ok())
                    .map(|t| line_of(&t, hit.position));
                let at = line.map(|l| format!(" line {l}")).unwrap_or_default();
                out.push(format!(
                    "- [[{}]]{at}: {}",
                    hit.path.strip_suffix(".md").unwrap_or(&hit.path),
                    hit.text.split_whitespace().collect::<Vec<_>>().join(" ")
                ));
            }
        }
        // Search by meaning (Settings → Search), when it runs and the query
        // isn't a literal one.
        let literal = filters.case_sensitive || filters.whole_word || filters.exact_phrase;
        let mut meaning = 0;
        if let (false, Some(embeddings)) = (literal, crate::embeddings::get(&vault)) {
            let hits = embeddings.search(&query, &folder, limit.min(20)).unwrap_or_default();
            meaning = hits.len();
            if !hits.is_empty() {
                out.push(format!("Notes close in meaning ({}):", hits.len()));
            }
            for hit in hits {
                let text = std::fs::read_to_string(vault.join(&hit.path)).unwrap_or_default();
                let passage = text.get(hit.start..hit.end).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
                let passage: String = passage.chars().take(240).collect();
                out.push(format!(
                    "- [[{}]] line {}: {passage}",
                    hit.path.strip_suffix(".md").unwrap_or(&hit.path),
                    line_of(&text, hit.start)
                ));
            }
        }
        if results.page_count + results.block_count + meaning == 0 {
            return Ok(format!("Nothing in {} matches “{query}”.", if folder.is_empty() { "the vault".into() } else { folder }));
        }
        Ok(out.join("\n"))
    })
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "search_vault",
        category: Category::Search,
        effect: Effect::Reads,
        description: "Search the vault as the app's Search applet does: notes whose title or alias matches, and passages (paragraphs, list items, headings) containing the words, best first, with each passage's line. When search by meaning is on (Settings → Search), also the notes closest in meaning, with their nearest passage, which finds notes in other words or another language: a question works as a query. Unsaved edits are searched in place of their files. Filters: `folder`, `kind` (all, pages, blocks), `case_sensitive`, `whole_word`, `exact_phrase`.",
        schema: || {
            (
                json!({
                    "query": string("Words to find (every word must appear for the literal results), or a question (for results by meaning)."),
                    "folder": string("Only notes in this vault-relative folder."),
                    "kind": { "type": "string", "enum": ["all", "pages", "blocks"], "description": "Titles (pages), passages (blocks) or both." },
                    "case_sensitive": boolean("Match case."),
                    "whole_word": boolean("Match whole words only."),
                    "exact_phrase": boolean("Match the words as one phrase."),
                    "limit": integer("At most this many of each kind (default 30).", 1),
                }),
                &["query"],
            )
        },
        title: |args: &Args, running| format!("{} the vault for “{}”", if running { "Searching" } else { "Searched" }, args.show("query")),
        run: search_vault,
    }]
}
