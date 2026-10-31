//! Suggested title, tags and related notes for the open note (Macklin,
//! October 30, 2026; docs/product-design.md, "Note suggestions"). Only on
//! demand: the Properties heading's ✦ button or the note's ⋯ menu. Nothing
//! is written until a suggestion is accepted.
//!
//! - [`gather`] (background thread): the vault index's view of the note
//!   (its tags, links, backlinks and `related`), the vault's tags, and the
//!   related-note candidates (`note_model::suggest::candidates`, from
//!   links, shared tags, named titles and keyword searches), then the prompt.
//! - [`ask`] (background thread): the prompt to Settings → Text
//!   generation's note suggestions model (the text generation model unless
//!   chosen; [`model`]) through the user's own Claude Code or Codex login
//!   (`chat_runtime::titles::ask_json`: no tools, an empty folder, nothing
//!   saved, a timeout), and the answer turned into [`Suggestions`] that
//!   name only real notes.
//! - The suggestions show under the note's title (`view.rs`, in
//!   `crate::properties`); accepting the title renames through the note's
//!   rename (links rewritten), and tags and related notes go through the
//!   Properties path, so the shared text and every open view follow.
//!   `pane.rs` (in `crate::note_pane`) runs it.

use note_model::frontmatter::inspect_frontmatter;
use note_model::rename::page_link;
use note_model::suggest::{self, Candidate, NoteFacts, TagChoice, VaultNote, VaultTag};
use std::path::Path;
use std::sync::Arc;

pub mod check;

/// What the strip under the title shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SuggestState {
    #[default]
    Idle,
    /// The model is answering.
    Running,
    Ready(Suggestions),
    Failed(String),
}

/// What is left to accept or dismiss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suggestions {
    /// The note's new file name, no extension (`<ID> <title>`).
    pub title: Option<String>,
    pub tags: Vec<TagChoice>,
    pub related: Vec<RelatedChoice>,
}

impl Suggestions {
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.tags.is_empty() && self.related.is_empty()
    }
}

/// A related note: its title, path, and the wiki link `related` gets.
#[derive(Clone, Debug, PartialEq)]
pub struct RelatedChoice {
    pub title: String,
    pub path: String,
    pub link: String,
}

/// Everything the model's answer is read against.
pub struct Gathered {
    pub prompt: String,
    stem: String,
    path: String,
    tags: Vec<String>,
    vault_tags: Vec<VaultTag>,
    candidates: Vec<Candidate>,
    resolver: Arc<note_model::rename::PageResolver>,
}

/// The settings file's `noteSuggestInstructions`: the user's own rules
/// (Settings → Text generation, "Suggestion instructions").
pub fn instructions(vault: &Path) -> Option<String> {
    let text = std::fs::read_to_string(vault.join(".second-brain/settings.md")).ok()?;
    let front = inspect_frontmatter(&text);
    let value = front.properties().iter().find(|p| p.name == "noteSuggestInstructions").map(|p| p.value.display())?;
    Some(value.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The note's facts, the vault's tags and candidates, and the prompt
/// (`path`: vault-relative; `text`: the whole note as the view has it,
/// unsaved edits included). Reads the index only; blocks for tens of
/// milliseconds on a large vault, so run it off the UI thread.
pub fn gather(index: &vault_index::VaultIndex, vault: &Path, path: &str, text: &str) -> Gathered {
    let started = std::time::Instant::now();
    let (resolver, _) = index.resolver();
    let body_start = inspect_frontmatter(text).body_start().unwrap_or(0);
    let (header, body) = text.split_at(body_start.min(text.len()));
    let tags: Vec<String> = suggest::list_values(header, "tags").iter().filter_map(|t| note_model::tags::clean_tag(t)).collect();
    let resolve = |target: &str| resolver.resolve(path, &page_link(target));
    let related: Vec<String> = suggest::list_values(header, "related").iter().filter_map(|v| suggest::link_target(v)).filter_map(|t| resolve(t.split('#').next().unwrap_or(t))).collect();
    let links: Vec<String> = index.note(path).map(|record| record.references.iter().filter_map(|r| resolver.resolve(path, &r.target)).collect()).unwrap_or_default();
    let backlinks: Vec<String> = index.linked(path).0.iter().map(|group| group.path.clone()).collect();
    let notes: Vec<VaultNote> = index
        .records()
        .iter()
        .filter(|r| r.path.to_lowercase().ends_with(".md") && r.drawing.is_none())
        .map(|r| VaultNote {
            path: r.path.clone(),
            title: r.title.clone(),
            aliases: r.aliases.clone(),
            tags: r.tags.clone(),
            excerpt: r.prose.iter().map(|b| b.text.trim()).find(|t| !t.is_empty() && !t.starts_with('#')).unwrap_or_default().chars().take(200).collect(),
        })
        .collect();
    let vault_tags: Vec<VaultTag> = index.page_options(Some(path)).0.into_iter().map(|t| VaultTag { name: t.name, count: t.count }).collect();
    let vault_tags = suggest::prompt_tags(&vault_tags);
    let options = note_model::search::SearchOptions { limit: 40, ..Default::default() };
    let searches: Vec<(String, Vec<String>)> = suggest::keywords(body, 8)
        .into_iter()
        .map(|word| {
            let found = index.search(&word, &options);
            let paths = found.pages.iter().chain(&found.blocks).map(|hit| hit.path.clone()).collect();
            (word, paths)
        })
        .collect();
    let words = suggest::keyword_scores(&searches, path);
    let facts = NoteFacts { path: path.to_owned(), body: body.to_owned(), tags: tags.clone(), links, backlinks, related };
    let candidates = suggest::candidates(&facts, &notes, &words, suggest::MAX_CANDIDATES);
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let instructions = instructions(vault);
    let prompt = suggest::prompt(&suggest::PromptInput { stem: &stem, body, tags: &tags, vault_tags: &vault_tags, candidates: &candidates, instructions: instructions.as_deref() });
    log::info!("note suggestions: {} candidates from {} notes and {} tags in {:.1} ms", candidates.len(), notes.len(), vault_tags.len(), started.elapsed().as_secs_f64() * 1000.);
    Gathered { prompt, stem, path: path.to_owned(), tags, vault_tags, candidates, resolver }
}

/// The model suggestions run on: Settings → Text generation's "Note
/// suggestions model", which is the text generation model unless chosen
/// (by default the cheap model of the provider new chats start on), after
/// the fallback for an unavailable provider.
pub fn model(cx: &gpui_kit::App) -> chat_model::text_generation::TextModel {
    crate::chat::model_picker::text_model(crate::chat::model_picker::TextFeature::Suggestions, cx)
}

/// Asks the model and reads its answer against `gathered`. Blocks for
/// seconds; run it off the UI thread.
pub fn ask(model: &chat_model::text_generation::TextModel, gathered: &Gathered) -> Result<Suggestions, String> {
    let started = std::time::Instant::now();
    let answer = chat_runtime::titles::ask_json(model, &gathered.prompt, suggest::SCHEMA, suggest::TIMEOUT_MS)?;
    log::info!("note suggestions: {} ({}) answered in {:.1} s", model.provider.name(), model.model, started.elapsed().as_secs_f64());
    Ok(read(gathered, &answer))
}

/// The answer as suggestions: the title after the note's ID, tags in the
/// vault's spelling, related notes among the candidates only, each with
/// the shortest link that reaches it from the note.
pub fn read(gathered: &Gathered, answer: &serde_json::Value) -> Suggestions {
    let (title, tags, related) = suggest::read_answer(answer);
    let related = suggest::choose_related(&related, &gathered.candidates)
        .into_iter()
        .map(|c| {
            let stem = c.path.strip_suffix(".md").unwrap_or(&c.path);
            let short = gathered.resolver.resolve(&gathered.path, &page_link(&c.title)).as_deref() == Some(c.path.as_str());
            let link = if short { format!("[[{}]]", c.title) } else { format!("[[{stem}|{}]]", c.title) };
            RelatedChoice { title: c.title, path: c.path, link }
        })
        .collect();
    Suggestions { title: suggest::suggested_name(&gathered.stem, &title), tags: suggest::choose_tags(&tags, &gathered.vault_tags, &gathered.tags), related }
}
