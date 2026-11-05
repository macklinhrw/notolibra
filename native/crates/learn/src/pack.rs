//! Packs: what a subject adds to Learn's decks (docs/learn-language-courses.md,
//! section 3, "Packs", and section 6, "What a pack adds to the pipeline").
//!
//! A pack is a crate the app registers at startup; Learn names it by id
//! (`pack: <id>` on a deck) and never depends on it. Learn's core asks
//! three things of a pack:
//!
//! - **a linker** ([`Linker`]): given a list's row, the pack's entries that
//!   match it. `import_deck` calls it for each row of a deck with `pack:`
//!   set: a [`Link::Sure`] match is taken (the card's `id` is the entry's,
//!   its senses and fields filled), [`Link::Uncertain`] rows come back to
//!   the deck builder with their candidates, [`Link::NoMatch`] rows become
//!   cards marked *Needs a sense*;
//! - **a guide** for the deck builder and the tutor (how the subject's
//!   cards are made);
//! - **review kinds** it adds (shown as flip cards when the pack is absent).
//!
//! Nothing here is about any one subject: the rows are the list's own
//! fields by the deck's names, and what a pack makes of them is its own.

use crate::deck::Sense;
use std::sync::{Arc, OnceLock, RwLock};

/// One row of a list, as the deck will have it: its heading and the deck's
/// fields (name → the row's text), and the list's own gloss (`list_gloss`),
/// which a linker matches senses by.
#[derive(Clone, Debug, PartialEq)]
pub struct Row<'a> {
    /// The row's line in the list (1-based), for reports.
    pub line: usize,
    pub heading: &'a str,
    pub fields: &'a [(String, String)],
    pub gloss: Option<&'a str>,
}

impl Row<'_> {
    /// A field by name, in any case; empty counts as missing.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
    }
}

/// An entry a row is linked to, with what it fills on the card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// The entry's id, the card's identity across the vault (`id`).
    pub id: String,
    /// Fields the entry fills where the row leaves them empty (a reading,
    /// a part of speech), by the deck's field names.
    pub fields: Vec<(String, String)>,
    /// The senses the row teaches, in the entry's wording.
    pub senses: Vec<Sense>,
}

/// One candidate for an uncertain row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Candidate {
    pub id: String,
    /// How it reads in a report: its form and anything that tells it apart.
    pub label: String,
    /// Every sense of the entry: its key and gloss, in the entry's order.
    pub senses: Vec<(String, String)>,
    /// The senses the row's gloss seemed to pick.
    pub matched: Vec<String>,
    /// How sure (0 to 1).
    pub confidence: f32,
}

/// What a linker made of a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// One entry and the senses the row teaches: taken.
    Sure(Entry),
    /// Candidates to choose from, best first, and why none is sure.
    Uncertain { reason: String, candidates: Vec<Candidate> },
    /// Nothing in the pack's data matches.
    NoMatch,
}

/// A pack's list linker.
pub trait Linker: Send + Sync {
    fn link(&self, row: &Row) -> Link;
    /// The entry `id` with the senses chosen (`senses`, by key; empty: the
    /// ones the row's gloss picks, else none), to fill a card when the deck
    /// builder picks a candidate. `None` when there is no such entry.
    fn entry(&self, id: &str, senses: &[String], row: &Row) -> Option<Entry>;
}

/// A pack, as Learn's core sees it.
pub trait Pack: Send + Sync {
    /// The id decks name it by (`pack: <id>`).
    fn id(&self) -> &str;
    /// Its name, for people.
    fn name(&self) -> &str;
    fn linker(&self) -> Option<&dyn Linker> {
        None
    }
    /// What the deck builder and the tutor are told about its decks.
    fn guide(&self) -> Option<&str> {
        None
    }
    /// The review kinds it adds, by id (`stroke`, `pitch`).
    fn review_kinds(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The packs the app has.
#[derive(Clone, Default)]
pub struct Registry {
    packs: Vec<Arc<dyn Pack>>,
}

impl Registry {
    /// Adds `pack`, replacing one with its id.
    pub fn register(&mut self, pack: Arc<dyn Pack>) {
        self.packs.retain(|p| p.id() != pack.id());
        self.packs.push(pack);
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Pack>> {
        self.packs.iter().find(|p| p.id().eq_ignore_ascii_case(id.trim())).cloned()
    }

    pub fn ids(&self) -> Vec<String> {
        self.packs.iter().map(|p| p.id().to_owned()).collect()
    }
}

fn global() -> &'static RwLock<Registry> {
    static REGISTRY: OnceLock<RwLock<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

/// Registers a pack with the app's registry (at startup).
pub fn register(pack: Arc<dyn Pack>) {
    global().write().unwrap_or_else(|e| e.into_inner()).register(pack);
}

/// The app's registry, as it stands.
pub fn registry() -> Registry {
    global().read().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A pack for tests: entries by heading, `id` and senses; a heading
    /// with two entries is uncertain unless the gloss names one's sense.
    pub struct FakePack {
        pub entries: Vec<(&'static str, &'static str, Vec<&'static str>)>,
    }

    impl Linker for FakePack {
        fn link(&self, row: &Row) -> Link {
            let found: Vec<&(&str, &str, Vec<&str>)> = self.entries.iter().filter(|(h, _, _)| *h == row.heading).collect();
            let gloss = row.gloss.unwrap_or("").to_lowercase();
            let picks = |senses: &[&str]| -> Vec<usize> { senses.iter().enumerate().filter(|(_, s)| !gloss.is_empty() && gloss.contains(&s.to_lowercase())).map(|(i, _)| i).collect() };
            match found.as_slice() {
                [] => Link::NoMatch,
                [(_, id, senses)] => {
                    let picked = picks(senses);
                    if picked.is_empty() {
                        return Link::Uncertain { reason: "no gloss matched".into(), candidates: vec![candidate(id, senses, &[])] };
                    }
                    Link::Sure(Entry { id: (*id).into(), fields: vec![("reading".into(), format!("{id}-reading"))], senses: picked.iter().map(|&i| Sense { key: i.to_string(), gloss: senses[i].into(), ..Default::default() }).collect() })
                }
                many => Link::Uncertain { reason: "two entries".into(), candidates: many.iter().map(|(_, id, s)| candidate(id, s, &picks(s))).collect() },
            }
        }

        fn entry(&self, id: &str, senses: &[String], _row: &Row) -> Option<Entry> {
            let (_, id, all) = self.entries.iter().find(|(_, i, _)| *i == id)?;
            Some(Entry {
                id: (*id).into(),
                fields: vec![("reading".into(), format!("{id}-reading"))],
                senses: senses.iter().filter_map(|k| k.parse::<usize>().ok().and_then(|i| all.get(i).map(|g| Sense { key: i.to_string(), gloss: (*g).into(), ..Default::default() }))).collect(),
            })
        }
    }

    fn candidate(id: &str, senses: &[&str], matched: &[usize]) -> Candidate {
        Candidate { id: id.into(), label: id.into(), senses: senses.iter().enumerate().map(|(i, s)| (i.to_string(), (*s).into())).collect(), matched: matched.iter().map(usize::to_string).collect(), confidence: 0.5 }
    }

    impl Pack for FakePack {
        fn id(&self) -> &str {
            "fake"
        }
        fn name(&self) -> &str {
            "Fake"
        }
        fn linker(&self) -> Option<&dyn Linker> {
            Some(self)
        }
        fn review_kinds(&self) -> Vec<String> {
            vec!["trace".into()]
        }
    }

    #[test]
    fn the_registry_finds_packs_by_id() {
        let mut registry = Registry::default();
        registry.register(Arc::new(FakePack { entries: Vec::new() }));
        registry.register(Arc::new(FakePack { entries: vec![("a", "a-1", vec!["x"])] }));
        assert_eq!(registry.ids(), ["fake"]);
        let pack = registry.get("Fake").expect("by id, any case");
        assert!(pack.linker().is_some() && pack.guide().is_none());
        assert_eq!(pack.review_kinds(), ["trace"]);
        assert!(registry.get("other").is_none());
    }
}
