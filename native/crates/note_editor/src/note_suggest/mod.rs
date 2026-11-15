//! Suggested title, tags and related notes for the open note (Macklin,
//! October 30, 2026; docs/product-design.md, "Note suggestions"). Only on
//! demand: the Properties heading's ✦ button or the note's ⋯ menu. Nothing
//! is written until a suggestion is accepted.
//!
//! - [`gather`] (background thread): the vault index's view of the note
//!   (its tags, links, written backlinks and `related`), every note's words
//!   as the index keeps them (`NoteRecord::words`) weighed against this
//!   note's (`note_model::suggest::WordIndex`), the vault's tags (the
//!   likeliest fits, mostly by tag profile, and those used lately and
//!   often), how many tags such notes get, the related-note candidates
//!   (`suggest::candidates`: alike notes, links, rare shared tags and named
//!   titles; never a tag page), then the prompt.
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
//! - [`Suggestions::record`]: each suggestion shown, and what became of it
//!   (accepted, dismissed, or left unanswered), is appended to the vault's
//!   `note_model::suggest::FEEDBACK_FILE` off the UI thread, for tuning the
//!   suggestions on the user's own choices. Nothing reads it in the app yet.

use note_model::frontmatter::inspect_frontmatter;
use note_model::rename::page_link;
use note_model::suggest::{self, Candidate, Feedback, FeedbackKind, NoteFacts, TagChoice, VaultNote, VaultTag};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    /// Where what becomes of them is recorded (`None`: nowhere).
    pub feedback: Option<FeedbackTarget>,
}

/// The vault's feedback file, and the note the suggestions are for.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedbackTarget {
    pub file: PathBuf,
    /// Vault-relative, as when the suggestions were made.
    pub note: String,
}

/// A suggestion, for its feedback line.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggested {
    pub kind: FeedbackKind,
    pub value: String,
    pub new: Option<bool>,
}

impl Suggestions {
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.tags.is_empty() && self.related.is_empty()
    }

    /// Every suggestion left, in its list's order, for the record.
    pub fn remaining(&self) -> Vec<Suggested> {
        let mut out: Vec<Suggested> =
            self.title.iter().map(|t| Suggested { kind: FeedbackKind::Title, value: t.clone(), new: None }).collect();
        out.extend(self.tags.iter().map(|t| Suggested::tag(t)));
        out.extend(self.related.iter().map(|r| Suggested::related(r)));
        out
    }

    /// Appends a line per suggestion to the feedback file, off the UI
    /// thread. `Offered` numbers each within its own list.
    pub fn record(&self, items: Vec<Suggested>, action: Feedback, cx: &gpui_kit::App) {
        let Some(target) = self.feedback.clone() else { return };
        if items.is_empty() {
            return;
        }
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.).unwrap_or_default();
        let mut ranks: HashMap<&'static str, usize> = HashMap::new();
        let lines: String = items
            .iter()
            .map(|item| {
                let action = match action {
                    Feedback::Offered(_) => {
                        let list = match item.kind {
                            FeedbackKind::Title => "title",
                            FeedbackKind::Tag => "tag",
                            FeedbackKind::Related => "related",
                        };
                        let rank = ranks.entry(list).or_default();
                        *rank += 1;
                        Feedback::Offered(*rank - 1)
                    }
                    other => other,
                };
                suggest::feedback_line(at, &target.note, item.kind, &item.value, item.new, action) + "\n"
            })
            .collect();
        cx.background_executor()
            .spawn(async move {
                let written = target.file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| {
                    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&target.file)?;
                    file.write_all(lines.as_bytes())
                });
                if let Err(error) = written {
                    log::warn!("note suggestions: could not record feedback in {}: {error}", target.file.display());
                }
            })
            .detach();
    }
}

impl Suggested {
    pub fn tag(tag: &TagChoice) -> Suggested {
        Suggested { kind: FeedbackKind::Tag, value: tag.name.clone(), new: Some(!tag.existing) }
    }

    pub fn related(related: &RelatedChoice) -> Suggested {
        Suggested { kind: FeedbackKind::Related, value: related.path.clone(), new: None }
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
    vault: PathBuf,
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
    // Tags are pages: each spelling (a page's title or an alias it is used
    // by) maps to the name the vault's tag list uses.
    let vault_tags: Vec<VaultTag> = index
        .page_options(Some(path))
        .0
        .into_iter()
        .filter(|t| t.count > 0)
        .map(|t| VaultTag { name: t.name, count: t.count, aliases: t.aliases })
        .collect();
    let mut spelling: HashMap<String, String> = HashMap::new();
    for tag in &vault_tags {
        spelling.insert(tag.name.to_lowercase(), tag.name.clone());
    }
    for tag in &vault_tags {
        for alias in &tag.aliases {
            spelling.entry(alias.to_lowercase()).or_insert_with(|| tag.name.clone());
        }
    }
    let canonical = |tag: &str| spelling.get(&tag.to_lowercase()).cloned().unwrap_or_else(|| tag.to_owned());
    let tags: Vec<String> =
        suggest::list_values(header, "tags").iter().filter_map(|t| note_model::tags::clean_tag(t)).map(|t| canonical(&t)).collect();
    let resolve = |target: &str| resolver.resolve(path, &page_link(target));
    let related: Vec<String> = suggest::list_values(header, "related")
        .iter()
        .filter_map(|v| suggest::link_target(v))
        .filter_map(|t| resolve(t.split('#').next().unwrap_or(t)))
        .collect();
    let links: Vec<String> = index
        .note(path)
        .map(|record| record.references.iter().filter_map(|r| resolver.resolve(path, &r.target)).collect())
        .unwrap_or_default();
    // Pages other notes use as tags, with how many: never related notes.
    let mut tag_uses: HashMap<String, usize> = HashMap::new();
    for tag in &vault_tags {
        if let Some(page) = resolve(&tag.name) {
            *tag_uses.entry(page).or_default() += tag.count;
        }
    }
    // A note "links to this one" by a written link: one that tags it doesn't count.
    let own_names: Vec<String> = index
        .note(path)
        .map(|r| std::iter::once(r.title.to_lowercase()).chain(r.aliases.iter().map(|a| a.to_lowercase())).collect())
        .unwrap_or_default();
    let records = index.records();
    let tags_this = |other: &str| {
        records.iter().find(|r| r.path == other).is_some_and(|r| r.tags.iter().any(|t| own_names.contains(&canonical(t).to_lowercase())))
    };
    let backlinks: Vec<String> = index.linked(path).0.iter().map(|group| group.path.clone()).filter(|other| !tags_this(other)).collect();
    let notes: Vec<VaultNote> = records
        .iter()
        .filter(|r| r.path.to_lowercase().ends_with(".md") && r.drawing.is_none())
        .map(|r| VaultNote {
            path: r.path.clone(),
            title: r.title.clone(),
            aliases: r.aliases.clone(),
            tags: r.tags.iter().map(|t| canonical(t)).collect(),
            modified_ms: r.modified_ms(),
            excerpt: suggest::excerpt(r.prose.iter().map(|b| b.text.as_str())),
            words: r.words.clone(),
            length: r.word_total,
            tag_uses: tag_uses.get(&r.path).copied().unwrap_or(0),
        })
        .collect();
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (words, _) = suggest::note_words(&stem, body);
    let word_index = suggest::WordIndex::new(&notes, path, &words);
    let profiles = word_index.profiles();
    let facts = NoteFacts { path: path.to_owned(), body: body.to_owned(), tags: tags.clone(), links, backlinks, related };
    let candidates = suggest::candidates(&facts, &notes, &word_index, suggest::MAX_CANDIDATES);
    let instructions = instructions(vault);
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.).unwrap_or_default();
    let fitting_tags = suggest::rank_tags(&vault_tags, &facts, &candidates, &profiles, suggest::MAX_VAULT_TAGS);
    let recent_tags = suggest::recent_tags(&vault_tags, &notes, path, &tags, now_ms, suggest::MAX_RECENT_TAGS);
    let unique = tags.iter().any(|t| t.eq_ignore_ascii_case(suggest::UNIQUE_TAG));
    let tag_habit = suggest::tag_habit(&notes, path, unique);
    let prompt = suggest::prompt(&suggest::PromptInput {
        stem: &stem,
        body,
        tags: &tags,
        fitting_tags: &fitting_tags,
        recent_tags: &recent_tags,
        now_ms,
        candidates: &candidates,
        instructions: instructions.as_deref(),
        tag_habit,
    });
    log::info!(
        "note suggestions: {} candidates from {} notes, {} of {} tags ({} fitting, {} with a profile, {} recent; habit {:?}) in {:.1} ms",
        candidates.len(),
        notes.len(),
        fitting_tags.len(),
        vault_tags.len(),
        fitting_tags.iter().filter(|t| !t.reasons.is_empty()).count(),
        profiles.len(),
        recent_tags.len(),
        tag_habit,
        started.elapsed().as_secs_f64() * 1000.
    );
    Gathered { prompt, stem, path: path.to_owned(), tags, vault_tags, candidates, resolver, vault: vault.to_owned() }
}

/// The model suggestions run on: Settings → Text generation's "Note
/// suggestions model", which is the text generation model unless chosen
/// (by default the cheap model of the provider new chats start on), after
/// the fallback for an unavailable provider.
pub fn model(cx: &gpui_kit::App) -> crate::text_models::Asker {
    crate::text_models::model(crate::text_models::TextFeature::Suggestions, cx)
}

/// Asks the model and reads its answer against `gathered`. Blocks for
/// seconds; run it off the UI thread.
pub fn ask(model: &crate::text_models::Asker, gathered: &Gathered) -> Result<Suggestions, String> {
    let started = std::time::Instant::now();
    let answer = model.ask_json(&gathered.prompt, suggest::SCHEMA, suggest::TIMEOUT_MS)?;
    log::info!("note suggestions: {} ({}) answered in {:.1} s", model.provider, model.model, started.elapsed().as_secs_f64());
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
    let feedback = Some(FeedbackTarget { file: gathered.vault.join(suggest::FEEDBACK_FILE), note: gathered.path.clone() });
    Suggestions {
        title: suggest::suggested_name(&gathered.stem, &title),
        tags: suggest::choose_tags(&tags, &gathered.vault_tags, &gathered.tags),
        related,
        feedback,
    }
}
