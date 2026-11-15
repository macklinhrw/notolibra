//! The Japanese pack as Learn sees it (docs/learn-language-courses.md,
//! sections 3 and 6), without gpui: `learn` never depends on the pack, so
//! this crate joins them.
//!
//! - [`JapanesePack`]: `learn::pack::Pack` and `Linker` over the pack file
//!   (`pack_japanese::Pack`): a list's row linked to a JMdict entry (`id:
//!   jmdict-N`, its reading, pitch and the senses the row teaches, in
//!   JMdict's wording), a kanji list's row to KANJIDIC2 (`id: kanji-食`).
//! - [`install`]: opens the pack file and registers it with Learn, when the
//!   file is there; [`installed`] is the pack the app has.
//! - [`GUIDE`]: what the deck builder and the tutor are told about its decks.
//! - [`lookup`]: `lookup_word`'s answer, shaped as jmdict-simplified's JSON.
//! - [`furigana`], [`grade`]: ruby over kanji, and the reading and pitch
//!   reviews' grading.
//! - [`voice`]: pitch-listen's readings, sung by the `tts` voice on a set
//!   pitch, and the measure that checks them.

pub mod furigana;
pub mod grade;
pub mod lookup;
pub mod voice;

use learn::deck::Sense;
use learn::pack::{Candidate, Entry, Link, Linker, Pack as LearnPack, Row};
use pack_japanese::{Decision, ListRow, Pack};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

/// The id decks name it by (`pack: japanese`).
pub const ID: &str = "japanese";

/// What the deck builder and the tutor are told when a deck uses the pack.
pub const GUIDE: &str = include_str!("guide.md");

/// The review kinds the pack adds.
pub const KINDS: [&str; 4] = ["reading", "pitch", "pitch-listen", "stroke"];

/// How to install the pack's data, for a review shown without it.
pub fn install_hint() -> String {
    format!(
        "The Japanese pack's data isn't installed: build it with `cargo run --release -p pack_japanese --example build_pack -- <remlang's assets/resources>` (it writes {}), then restart Learn.",
        pack_japanese::default_path().display()
    )
}

pub struct JapanesePack {
    pub data: Pack,
    pub path: PathBuf,
}

fn global() -> &'static RwLock<Option<Arc<JapanesePack>>> {
    static PACK: OnceLock<RwLock<Option<Arc<JapanesePack>>>> = OnceLock::new();
    PACK.get_or_init(Default::default)
}

/// Opens the pack at `path` and registers it with Learn (in place of one
/// registered before). An error says why it couldn't be opened.
pub fn install(path: &Path) -> Result<Arc<JapanesePack>, String> {
    let data = Pack::open(path).map_err(|e| format!("The Japanese pack at {} didn't open: {e}", path.display()))?;
    let pack = Arc::new(JapanesePack { data, path: path.to_owned() });
    *global().write().unwrap_or_else(|e| e.into_inner()) = Some(pack.clone());
    learn::pack::register(Arc::new(Registered(pack.clone())));
    Ok(pack)
}

/// At app start: the pack in the support folder, when its file is there.
pub fn install_default() -> Option<Arc<JapanesePack>> {
    let path = pack_japanese::default_path();
    if !path.exists() {
        return None;
    }
    match install(&path) {
        Ok(pack) => Some(pack),
        Err(error) => {
            eprintln!("{error}");
            None
        }
    }
}

/// The pack the app has, if installed.
pub fn installed() -> Option<Arc<JapanesePack>> {
    global().read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The registry holds an `Arc<dyn Pack>`; this wraps ours.
struct Registered(Arc<JapanesePack>);

impl LearnPack for Registered {
    fn id(&self) -> &str {
        ID
    }
    fn name(&self) -> &str {
        "Japanese"
    }
    fn linker(&self) -> Option<&dyn Linker> {
        Some(self.0.as_ref())
    }
    fn guide(&self) -> Option<&str> {
        Some(GUIDE)
    }
    fn review_kinds(&self) -> Vec<String> {
        KINDS.iter().map(|k| (*k).to_owned()).collect()
    }
}

/// A card's id for an entry: `jmdict-1358280`.
pub fn card_id(jmdict: &str) -> String {
    format!("jmdict-{}", jmdict.trim_start_matches("jmdict-"))
}

/// A kanji row: one character, in a deck with a `kanji`, `on` or `kun` field.
fn kanji_row(row: &Row) -> Option<char> {
    let mut chars = row.heading.trim().chars();
    let c = chars.next()?;
    let deck_says = row.fields.iter().any(|(k, _)| matches!(k.to_lowercase().as_str(), "kanji" | "on" | "kun" | "onyomi" | "kunyomi"));
    (chars.next().is_none() && pack_japanese::kana::is_kanji(c) && deck_says).then_some(c)
}

impl JapanesePack {
    fn list_row(row: &Row) -> ListRow {
        let field = |names: &[&str]| names.iter().find_map(|n| row.field(n)).map(str::to_owned);
        ListRow {
            word: field(&["word", "kanji"]).unwrap_or_else(|| row.heading.trim().to_owned()),
            reading: field(&["reading", "kana", "yomi"]),
            gloss: row.gloss.map(str::to_owned).or_else(|| field(&["meaning", "gloss", "english"])),
            part_of_speech: field(&["pos", "part_of_speech", "type"]),
        }
    }

    /// The fields an entry fills: its reading (the row's, else the entry's
    /// first for the matched form), its pitch for that reading.
    fn fill(&self, entry: &pack_japanese::Entry, form: &str, row: &Row) -> Vec<(String, String)> {
        let reading = row
            .field("reading")
            .map(str::to_owned)
            .or_else(|| entry.readings_of(form).first().map(|r| (*r).to_owned()))
            .unwrap_or_else(|| entry.first_reading().to_owned());
        let mut out = vec![("reading".to_owned(), reading.clone())];
        let drops: Vec<String> = entry.pitch_for(&reading).iter().map(|p| p.drop.to_string()).collect();
        if !drops.is_empty() {
            out.push(("pitch".to_owned(), drops.join(", ")));
        }
        out
    }

    fn senses(entry: &pack_japanese::Entry, picked: &[usize]) -> Vec<Sense> {
        picked
            .iter()
            .filter_map(|&i| entry.sense.get(i).map(|s| Sense { key: i.to_string(), gloss: s.gloss_text(), ..Default::default() }))
            .collect()
    }

    fn kanji_entry(&self, c: char) -> Option<Entry> {
        let k = self.data.kanji(c)?;
        let mut fields = Vec::new();
        if !k.meanings.is_empty() {
            fields.push(("meaning".to_owned(), k.meanings.join("; ")));
        }
        if !k.on.is_empty() {
            fields.push(("on".to_owned(), k.on.join("、")));
        }
        if !k.kun.is_empty() {
            fields.push(("kun".to_owned(), k.kun.join("、")));
        }
        if let Some(n) = k.stroke_count {
            fields.push(("strokes".to_owned(), n.to_string()));
        }
        Some(Entry { id: format!("kanji-{c}"), fields, senses: Vec::new() })
    }
}

impl Linker for JapanesePack {
    fn link(&self, row: &Row) -> Link {
        if let Some(c) = kanji_row(row) {
            return self.kanji_entry(c).map_or(Link::NoMatch, Link::Sure);
        }
        match self.data.link(&Self::list_row(row)) {
            Decision::Sure { id, senses, candidate } => match self.data.entry(&id) {
                Some(entry) => Link::Sure(Entry {
                    id: card_id(&id),
                    fields: self.fill(&entry, &candidate.form, row),
                    senses: Self::senses(&entry, &senses),
                }),
                None => Link::NoMatch,
            },
            Decision::Uncertain { reason, candidates } => Link::Uncertain {
                reason: reason_text(reason).to_owned(),
                candidates: candidates
                    .into_iter()
                    .map(|c| Candidate {
                        id: card_id(&c.id),
                        label: {
                            let head = self.data.entry(&c.id).map(|e| e.headword().to_owned()).unwrap_or_else(|| c.form.clone());
                            if head == c.reading { head } else { format!("{head}【{}】", c.reading) }
                        },
                        senses: c.senses.iter().map(|s| (s.sense.to_string(), s.gloss.clone())).collect(),
                        matched: c.matched.iter().map(usize::to_string).collect(),
                        confidence: c.confidence,
                    })
                    .collect(),
            },
            Decision::NoMatch => Link::NoMatch,
        }
    }

    fn entry(&self, id: &str, senses: &[String], row: &Row) -> Option<Entry> {
        if let Some(c) = id.strip_prefix("kanji-").and_then(|k| k.chars().next()) {
            return self.kanji_entry(c);
        }
        let entry = self.data.entry(id)?;
        let mut picked: Vec<usize> = senses.iter().filter_map(|k| k.trim().parse().ok()).filter(|&i| i < entry.sense.len()).collect();
        if picked.is_empty() && senses.is_empty() {
            // The ones the row's gloss picks, else none.
            if let Decision::Sure { id: linked, senses, .. } = self.data.link(&Self::list_row(row))
                && linked == entry.id
            {
                picked = senses;
            }
        }
        let form =
            entry.kanji.iter().find(|k| k.text == row.heading.trim()).map_or_else(|| entry.headword().to_owned(), |k| k.text.clone());
        Some(Entry { id: card_id(&entry.id), fields: self.fill(&entry, &form, row), senses: Self::senses(&entry, &picked) })
    }
}

fn reason_text(reason: pack_japanese::Reason) -> &'static str {
    use pack_japanese::Reason::*;
    match reason {
        NoGloss => "no gloss, and more than one sense or entry",
        EverySense => "the gloss matches every sense of the entry",
        CloseCandidates => "another entry scored close",
        WeakGloss => "the gloss matched too little of any sense",
        WeakForm => "the form matched only loosely",
    }
}

/// Pitch accents as a card writes them (`pitch: 2`, `pitch: 0, 2`,
/// `[0, 2]`): each drop, the mora after which pitch falls (0: none).
pub fn accents(field: &str) -> Vec<u8> {
    field.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The fixture pack, built once per test run.
    pub fn pack() -> &'static JapanesePack {
        static PACK: OnceLock<JapanesePack> = OnceLock::new();
        PACK.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("learn-japanese-fixture-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let path = pack_japanese::fixture::build_fixture(&dir).unwrap();
            JapanesePack { data: Pack::open(&path).unwrap(), path }
        })
    }

    fn row<'a>(heading: &'a str, fields: &'a [(String, String)], gloss: Option<&'a str>) -> Row<'a> {
        Row { line: 2, heading, fields, gloss }
    }

    #[test]
    fn a_sure_row_gets_its_entry_reading_pitch_and_senses() {
        let fields = vec![("reading".to_owned(), "たべる".to_owned())];
        match pack().link(&row("食べる", &fields, Some("to eat"))) {
            Link::Sure(entry) => {
                assert_eq!(entry.id, "jmdict-1358280");
                assert_eq!(entry.senses.len(), 1);
                assert_eq!((entry.senses[0].key.as_str(), entry.senses[0].gloss.as_str()), ("0", "to eat"));
                assert!(entry.fields.contains(&("pitch".to_owned(), "2".to_owned())), "{:?}", entry.fields);
            }
            other => panic!("{other:?}"),
        }
        // No reading in the row: the entry's.
        match pack().link(&row("先生", &[], Some("teacher"))) {
            Link::Sure(entry) => {
                assert_eq!(entry.fields, vec![("reading".to_owned(), "せんせい".to_owned()), ("pitch".to_owned(), "3".to_owned())])
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn uncertain_rows_have_candidates_and_their_choice_fills_the_card() {
        match pack().link(&row("はし", &[], None)) {
            Link::Uncertain { candidates, .. } => {
                assert_eq!(candidates.len(), 2);
                assert!(candidates.iter().all(|c| c.id.starts_with("jmdict-")));
                assert_eq!(candidates[0].label, "箸【はし】");
            }
            other => panic!("{other:?}"),
        }
        let chosen = pack().entry("jmdict-1489980", &["0".to_owned()], &row("はし", &[], None)).unwrap();
        assert_eq!((chosen.id.as_str(), chosen.senses[0].gloss.as_str()), ("jmdict-1489980", "bridge"));
        assert!(chosen.fields.contains(&("pitch".to_owned(), "2".to_owned())));
    }

    #[test]
    fn a_kanji_row_links_to_kanjidic() {
        let fields = vec![("kanji".to_owned(), String::new()), ("on".to_owned(), String::new())];
        match pack().link(&row("食", &fields, None)) {
            Link::Sure(entry) => {
                assert_eq!(entry.id, "kanji-食");
                assert!(entry.fields.contains(&("strokes".to_owned(), "9".to_owned())));
                assert!(entry.fields.contains(&("on".to_owned(), "ショク".to_owned())));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn accents_read_as_cards_write_them() {
        assert_eq!(accents("2"), vec![2]);
        assert_eq!(accents("0, 2"), vec![0, 2]);
        assert_eq!(accents("[1]"), vec![1]);
        assert!(accents("").is_empty());
    }
}
