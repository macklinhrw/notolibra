//! What an import did, kept in the lesson's `Research/Lists/<list> import.md`
//! (`type: list-import`), and the gate it feeds (docs/learn-language-courses.md,
//! section 6: "every list the curriculum assigned is imported, and the
//! learner has seen the report … and a sample of cards from the first unit").
//!
//! ```markdown
//! ---
//! type: list-import
//! list: "[[Lists/Bones.csv]]"
//! derived_from: "[[Bones.csv]]"   # the learner's list, when this is a cleaned copy
//! sha256: 3b5d…                   # the list's text when imported
//! imported: 2026-11-05T09:00:00Z
//! decks: ["[[Learning/Anatomy/Atoms/Decks/Chapter 1 bones]]", …]
//! pack: …                         # when the decks link through one
//! pending: ["Learning/…/Unit 1.md#ulna"]   # uncertain rows still to choose
//! chosen:                         # the deck builder's choices, kept for a re-import
//!   - heading: ulna
//!     gloss: "forearm bone"
//!     entry: e-ulna-1
//!     senses: "0"
//!     reason: "the bone, not the town"
//! seen: 2026-11-05T10:00:00Z      # when the learner saw the report (the tutor records it)
//! ---
//!
//! ## Report
//! …
//! ## Learner's comments
//! …
//! ```
//!
//! **The curriculum assigns lists** in `Research/Curriculum.md`'s `## Decks`
//! section: every wiki link there is a list to import.

use super::import::{BATCH, Import, Pending};
use crate::deck::{self, Card, Deck, Sense};
use crate::pack::{Link, Linker, Row as PackRow};
use crate::props::{self, Props, body, link, link_name, link_target};
use chrono::{DateTime, Utc};
use note_model::frontmatter::{PropertyValue, json_string};
use sha2::{Digest, Sha256};

pub const TYPE: &str = "list-import";
/// Notes to write: each path and text.
pub type Files = Vec<(String, String)>;
/// Where records and cleaned lists go, in the lesson's folder.
pub const FOLDER: &str = "Research/Lists";
/// The curriculum's section that assigns lists.
pub const SECTION: &str = "Decks";

/// A link the deck builder chose for a row (or `entry: None`: *Needs a sense*).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub heading: String,
    pub gloss: Option<String>,
    pub entry: Option<String>,
    pub senses: Vec<String>,
    pub reason: String,
}

/// An import record, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub path: String,
    /// The list imported (a vault path).
    pub list: String,
    pub derived_from: Option<String>,
    pub sha256: String,
    pub imported: Option<DateTime<Utc>>,
    /// The decks' paths.
    pub decks: Vec<String>,
    pub pack: Option<String>,
    /// Uncertain rows: each card's deck path and id.
    pub pending: Vec<(String, String)>,
    pub chosen: Vec<Choice>,
    pub seen: Option<DateTime<Utc>>,
    /// The report's text.
    pub report: String,
    /// The sample of the first deck's cards (kept quoted in the note).
    pub sample: String,
}

/// The SHA-256 of a list's text.
pub fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// `<lesson>/Research/Lists/<list's name> import.md`.
pub fn path(lesson_folder: &str, list: &str) -> String {
    let name = list.rsplit('/').next().unwrap_or(list);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    format!("{}/{FOLDER}/{} import.md", lesson_folder.trim_end_matches('/'), props::file_title(stem))
}

fn deck_link(path: &str) -> String {
    link(path.trim_end_matches(".md"))
}

impl Record {
    pub fn parse(path: &str, content: &str) -> Option<Record> {
        let p = Props::read(content);
        if p.text("type") != Some(TYPE) {
            return None;
        }
        let chosen = p
            .objects("chosen")
            .into_iter()
            .map(|pairs| {
                let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v.trim().to_owned()).filter(|v| !v.is_empty());
                Choice {
                    heading: get("heading").unwrap_or_default(),
                    gloss: get("gloss"),
                    entry: get("entry"),
                    senses: get("senses")
                        .map(|s| s.split([' ', ',']).filter(|x| !x.is_empty()).map(str::to_owned).collect())
                        .unwrap_or_default(),
                    reason: get("reason").unwrap_or_default(),
                }
            })
            .collect();
        let report = section(body(content), "Report").unwrap_or_default();
        let sample = section(body(content), "Sample")
            .unwrap_or_default()
            .lines()
            .map(|l| l.strip_prefix("> ").or_else(|| l.strip_prefix('>')).unwrap_or(l))
            .collect::<Vec<_>>()
            .join("\n");
        Some(Record {
            path: path.to_owned(),
            list: p.text("list").map(link_target).unwrap_or_default(),
            derived_from: p.text("derived_from").map(link_target).filter(|d| !d.is_empty()),
            sha256: p.text("sha256").unwrap_or_default().to_owned(),
            imported: p.time("imported"),
            decks: p.list("decks").iter().map(|d| format!("{}.md", link_target(d).trim_end_matches(".md"))).collect(),
            pack: p.text("pack").map(str::to_owned),
            pending: p
                .list("pending")
                .iter()
                .filter_map(|x| x.rsplit_once(".md#").map(|(d, id)| (format!("{d}.md"), id.to_owned())))
                .collect(),
            chosen,
            seen: p.time("seen"),
            report,
            sample,
        })
    }

    /// Whether it records `list` (a link or path): the list imported, or
    /// the learner's list it was cleaned from.
    pub fn is_of(&self, list: &str) -> bool {
        let target = link_target(list);
        let name = link_name(list).to_lowercase();
        [Some(&self.list), self.derived_from.as_ref()].into_iter().flatten().any(|l| {
            let file = l.rsplit('/').next().unwrap_or(l).to_lowercase();
            // By path, file name, or name without its extension (a CSV's too).
            let stem = file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s);
            l.eq_ignore_ascii_case(&target) || file == name || stem == name || file == format!("{name}.md")
        })
    }
}

/// A `## name` section's text.
fn section(body: &str, name: &str) -> Option<String> {
    let mut out: Option<String> = None;
    for line in body.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            if out.is_some() {
                break;
            }
            if h.trim().eq_ignore_ascii_case(name) {
                out = Some(String::new());
            }
            continue;
        }
        if let Some(text) = out.as_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    out.map(|t| t.trim().to_owned())
}

/// What an import is recorded with.
pub struct Written<'a> {
    pub lesson_title: &'a str,
    pub list: &'a str,
    pub derived_from: Option<&'a str>,
    pub text: &'a str,
    pub pack: Option<&'a str>,
    /// The call's arguments, kept to repeat it.
    pub call: &'a str,
    pub at: DateTime<Utc>,
}

fn pending_value(pending: &[(String, String)]) -> PropertyValue {
    PropertyValue::List(pending.iter().map(|(d, id)| format!("{d}#{id}")).collect())
}

fn chosen_yaml(chosen: &[Choice]) -> String {
    props::object_list(
        &chosen
            .iter()
            .map(|c| {
                vec![
                    ("heading", c.heading.clone()),
                    ("gloss", c.gloss.clone().unwrap_or_default()),
                    ("entry", c.entry.clone().unwrap_or_default()),
                    ("senses", c.senses.join(" ")),
                    ("reason", c.reason.clone()),
                ]
            })
            .collect::<Vec<_>>(),
    )
}

/// The record of `import`, replacing `previous` (whose choices and the
/// learner's comments are kept; `seen` is cleared, since the report changed).
pub fn note(import: &Import, w: &Written, previous: Option<&str>) -> Result<String, String> {
    let old = previous.and_then(|p| Record::parse("", p));
    let mut out = format!("---\ntype: {TYPE}\nlesson: {}\nlist: {}\n", json_string(&link(w.lesson_title)), json_string(&link(w.list)));
    if let Some(d) = w.derived_from {
        out.push_str(&format!("derived_from: {}\n", json_string(&link(d))));
    }
    out.push_str(&format!("sha256: {}\nimported: {}\n", sha256(w.text), w.at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
    out.push_str(&format!("decks: [{}]\n", import.decks.iter().map(|d| json_string(&deck_link(&d.path))).collect::<Vec<_>>().join(", ")));
    if let Some(p) = w.pack {
        out.push_str(&format!("pack: {p}\n"));
    }
    out.push_str("---\n");
    let pending: Vec<(String, String)> = import.pending.iter().map(|p| (p.deck.clone(), p.id.clone())).collect();
    let mut out = props::set(&out, &[("pending", pending_value(&pending))])?;
    let chosen = old.as_ref().map(|o| o.chosen.clone()).unwrap_or_default();
    if !chosen.is_empty() {
        out = props::set_raw(&out, "chosen", &chosen_yaml(&chosen))?;
    }
    // The sample's cards are quoted, so their headings stay inside it.
    let sample: String =
        import.sample.join("\n").lines().map(|l| if l.is_empty() { ">\n".to_owned() } else { format!("> {l}\n") }).collect();
    out.push_str(&format!("\n# Import of [[{}]]\n\n## Report\n\n{}\n\n## Sample\n\nThe first deck's first cards, as written:\n\n{}\n## Call\n\n```json\n{}\n```\n", w.list, import.report(false).trim(), sample, w.call.trim()));
    if let Some(comments) = previous.and_then(|p| section(body(p), "Learner's comments")).filter(|c| !c.is_empty()) {
        out.push_str(&format!("\n## Learner's comments\n\n{comments}\n"));
    }
    Ok(out)
}

/// The record with the learner's having seen the report, and their comments.
pub fn seen(content: &str, at: DateTime<Utc>, comments: Option<&str>) -> Result<String, String> {
    let mut out = props::set(content, &[("seen", props::time_value(at))])?;
    if let Some(c) = comments.map(str::trim).filter(|c| !c.is_empty()) {
        let stamp = at.format("%Y-%m-%d");
        let line = format!("- {stamp}: {}", c.replace('\n', " "));
        out = match out.find("\n## Learner's comments\n") {
            Some(at) => {
                let start = at + "\n## Learner's comments\n".len();
                let end = out[start..].find("\n## ").map_or(out.len(), |n| start + n);
                format!("{}\n{line}\n{}", out[..end].trim_end(), &out[end..])
            }
            None => format!("{}\n\n## Learner's comments\n\n{line}\n", out.trim_end()),
        };
    }
    Ok(out)
}

/// A pending card as its linker sees it again: its heading, fields and gloss.
fn row_of<'a>(card: &'a Card, fields: &'a [(String, String)]) -> PackRow<'a> {
    PackRow { line: 0, heading: &card.heading, fields, gloss: card.field("list_gloss") }
}

fn fields_of(deck: &Deck, card: &Card) -> Vec<(String, String)> {
    deck.fields.iter().filter_map(|f| card.field(f).map(|v| (f.clone(), v.to_owned()))).collect()
}

/// The next `BATCH` uncertain cards, with their candidates again.
pub fn batch(record: &Record, decks: &[(String, String)], linker: &dyn Linker) -> Vec<Pending> {
    let mut out = Vec::new();
    for (path, id) in record.pending.iter() {
        if out.len() >= BATCH {
            break;
        }
        let Some(deck) = decks.iter().find(|(p, _)| p == path).and_then(|(p, t)| Deck::parse(p, t)) else { continue };
        let Some(card) = deck.card(id) else { continue };
        let fields = fields_of(&deck, card);
        let (reason, candidates) = match linker.link(&row_of(card, &fields)) {
            Link::Uncertain { reason, candidates } => (reason, candidates),
            Link::Sure(entry) => (
                "sure now".into(),
                vec![crate::pack::Candidate {
                    id: entry.id.clone(),
                    label: entry.id,
                    senses: entry.senses.iter().map(|s| (s.key.clone(), s.gloss.clone())).collect(),
                    matched: entry.senses.iter().map(|s| s.key.clone()).collect(),
                    confidence: 1.0,
                }],
            ),
            Link::NoMatch => ("no match now".into(), Vec::new()),
        };
        out.push(Pending { deck: path.clone(), id: id.clone(), heading: card.heading.clone(), line: 0, reason, candidates });
    }
    out
}

/// Pending rows as the tool answers them: each card, then its candidates
/// with their senses.
pub fn describe(pending: &[Pending], total: usize) -> String {
    if pending.is_empty() {
        return "No uncertain rows left.".into();
    }
    let mut out = format!(
        "Uncertain rows ({} of {total}), each with its candidates: choose one with resolve_links (`entry`, `senses`, a `reason`), or mark it `needs_sense`.\n",
        pending.len()
    );
    for p in pending {
        out.push_str(&format!(
            "\n- card `{}` ({}{}): {}\n",
            p.id,
            p.heading,
            if p.line > 0 { format!(", line {}", p.line) } else { String::new() },
            p.reason
        ));
        for c in &p.candidates {
            let senses: Vec<String> =
                c.senses.iter().map(|(k, g)| format!("{k}{} {g}", if c.matched.contains(k) { "*" } else { ":" })).collect();
            out.push_str(&format!("  - `{}` {} ({:.0}%): {}\n", c.id, c.label, c.confidence * 100.0, senses.join(" | ")));
        }
    }
    out.push_str("\n(* marks the senses the list's gloss seemed to pick.)\n");
    out
}

/// One decision on an uncertain card.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// The card, by id or heading.
    pub card: String,
    /// The entry chosen; `None` marks it *Needs a sense*.
    pub entry: Option<String>,
    pub senses: Vec<String>,
    pub reason: String,
}

/// Applies `decisions` to the record's decks: a chosen entry gives the card
/// its id, senses and empty fields (or, when that entry is a card
/// elsewhere, the card becomes a reference to it); *Needs a sense* keeps
/// the mark. Returns the notes to write and what was done, in words.
/// `cards`: every card in the vault (id, deck path); `reviewed`: whether a
/// card has schedule lines (its id can't change then).
pub fn resolve(
    record_text: &str,
    record: &Record,
    decks: &[(String, String)],
    cards: &[(String, String)],
    reviewed: &dyn Fn(&str, &str) -> bool,
    linker: &dyn Linker,
    decisions: &[Decision],
) -> Result<(Files, Vec<String>), String> {
    let mut texts: Vec<(String, String)> = record.decks.iter().filter_map(|p| decks.iter().find(|(d, _)| d == p).cloned()).collect();
    let mut pending = record.pending.clone();
    let mut chosen = record.chosen.clone();
    let mut done = Vec::new();
    // The vault's cards as the choices change them, so two rows chosen as one
    // entry in one call make one card and a reference to it.
    let mut cards: Vec<(String, String)> = cards.to_vec();
    for d in decisions {
        // The card a choice names: by id before heading, and a waiting card
        // first (a pending row's id can be another card's heading: する).
        let parsed: Vec<Option<Deck>> = texts.iter().map(|(p, t)| Deck::parse(p, t)).collect();
        let waiting = |path: &str, id: &str| pending.iter().any(|(p, i)| p == path && i == id);
        let find = |by_id: bool, only_waiting: bool| {
            parsed.iter().enumerate().find_map(|(i, deck)| {
                let deck = deck.as_ref()?;
                deck.cards
                    .iter()
                    .find(|c| {
                        (if by_id { c.id == d.card } else { props::same_name(&c.heading, &d.card) })
                            && (!only_waiting || waiting(&deck.path, &c.id))
                    })
                    .map(|c| (i, c.clone()))
            })
        };
        let found = find(true, true).or_else(|| find(false, true)).or_else(|| find(true, false)).or_else(|| find(false, false));
        let Some((at, card)) = found else { return Err(format!("No card {} in this import's decks.", d.card)) };
        let (path, text) = texts[at].clone();
        let deck = parsed[at].clone().ok_or("A deck couldn't be read.")?;
        let fields = fields_of(&deck, &card);
        let row = row_of(&card, &fields);
        let gloss = card.field("list_gloss").map(str::to_owned);
        let was_pending = pending.iter().any(|(p, id)| *p == path && *id == card.id);
        pending.retain(|(p, id)| !(*p == path && *id == card.id));
        chosen.retain(|c| !(props::same_name(&c.heading, &card.heading) && c.gloss == gloss));
        let Some(entry_id) = &d.entry else {
            let mut next = card.clone();
            next.properties.retain(|(k, _)| k != "needs_sense");
            next.properties.push(("needs_sense".into(), "true".into()));
            texts[at].1 = deck::with_card(&text, &next);
            chosen.push(Choice { heading: card.heading.clone(), gloss, entry: None, senses: Vec::new(), reason: d.reason.clone() });
            done.push(format!("{} marked Needs a sense", card.heading));
            continue;
        };
        let entry =
            linker.entry(entry_id, &d.senses, &row).ok_or_else(|| format!("{}: the pack has no entry {entry_id}.", card.heading))?;
        if entry.id != card.id && reviewed(&path, &card.id) {
            return Err(format!(
                "{} has been reviewed already, so its id can't change; write its senses with write_deck instead.",
                card.heading
            ));
        }
        let place = card.taught_in().map(str::to_owned);
        let elsewhere = cards.iter().find(|(id, p)| *id == entry.id && !(*p == path && *id == card.id)).map(|(_, p)| p.clone());
        let without = deck::without_card(&text, &card.id).unwrap_or_else(|| text.clone());
        let next = match &elsewhere {
            Some(other) => {
                let mut properties = Vec::new();
                if let Some(p) = &place {
                    properties.push(("taught_in".to_owned(), json_string(p)));
                }
                if !entry.senses.is_empty() {
                    let senses: Vec<Sense> = entry
                        .senses
                        .iter()
                        .map(|s| Sense { taught_in: s.taught_in.clone().or_else(|| place.clone()), ..s.clone() })
                        .collect();
                    properties.push(("senses".to_owned(), deck::senses_value(&senses)));
                }
                done.push(format!(
                    "{} → `{}`, a card in [[{}]]: referenced",
                    card.heading,
                    entry.id,
                    other.rsplit('/').next().unwrap_or(other).trim_end_matches(".md")
                ));
                deck::with_reference(&without, &entry.id, &properties)
            }
            None => {
                cards.retain(|(id, p)| !(*p == path && *id == card.id));
                cards.push((entry.id.clone(), path.clone()));
                let mut next = card.clone();
                next.id = entry.id.clone();
                for (k, v) in &entry.fields {
                    if next.field(k).is_none() {
                        super::import::set_field(&mut next, k, v);
                    }
                }
                next.properties.retain(|(k, _)| k != "needs_sense" && k != "senses");
                if !entry.senses.is_empty() {
                    next.properties.push(("senses".into(), deck::senses_value(&entry.senses)));
                }
                done.push(format!(
                    "{} → `{}` (senses {})",
                    card.heading,
                    entry.id,
                    if d.senses.is_empty() { "as the gloss picks".to_owned() } else { d.senses.join(", ") }
                ));
                // In its place: the old section replaced where it can be found as written.
                let old = card.section();
                if text.contains(&old) { text.replacen(&old, &next.section(), 1) } else { deck::with_card(&without, &next) }
            }
        };
        texts[at].1 = next;
        if !was_pending {
            done.push(format!("({} wasn't waiting for a choice; changed as asked)", card.heading));
        }
        chosen.push(Choice {
            heading: card.heading.clone(),
            gloss,
            entry: Some(entry.id.clone()),
            senses: d.senses.clone(),
            reason: d.reason.clone(),
        });
    }
    let mut record_out = props::set(record_text, &[("pending", pending_value(&pending))])?;
    record_out = props::set_raw(&record_out, "chosen", &chosen_yaml(&chosen))?;
    let mut files: Vec<(String, String)> = texts.into_iter().filter(|(p, t)| decks.iter().any(|(d, old)| d == p && old != t)).collect();
    files.push((record.path.clone(), record_out));
    if !pending.is_empty() {
        done.push(format!("{} uncertain rows left", pending.len()));
    }
    Ok((files, done))
}

/// The lists `Research/Curriculum.md` assigns (its `## Decks` links).
pub fn assigned(curriculum: &str) -> Vec<String> {
    let Some(text) = section(body(curriculum), SECTION) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("[[") {
        let Some(end) = rest[start..].find("]]") else { break };
        let target = link_target(&rest[start..start + end + 2]);
        if !target.is_empty() && !out.contains(&target) {
            out.push(target);
        }
        rest = &rest[start + end + 2..];
    }
    out
}

/// The gate's state for each assigned list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gate {
    /// Each assigned list and its record, if imported: one entry per
    /// record of it, since a list cleaned into two copies is two imports.
    pub lists: Vec<(String, Option<Record>)>,
}

impl Gate {
    pub fn new(assigned: &[String], records: &[Record]) -> Gate {
        let mut lists = Vec::new();
        for a in assigned {
            let mut of: Vec<&Record> = records.iter().filter(|r| r.is_of(a)).collect();
            // The newest record of each imported copy.
            of.sort_by(|x, y| x.list.cmp(&y.list).then(y.imported.cmp(&x.imported)));
            of.dedup_by(|x, y| x.list == y.list);
            match of.as_slice() {
                [] => lists.push((a.clone(), None)),
                many => lists.extend(many.iter().map(|r| (a.clone(), Some((*r).clone())))),
            }
        }
        Gate { lists }
    }

    /// Every assigned list imported, its links chosen and its report seen.
    pub fn met(&self) -> bool {
        self.lists
            .iter()
            .all(|(_, r)| r.as_ref().is_some_and(|r| r.pending.is_empty() && r.seen.is_some_and(|s| r.imported.is_none_or(|i| s >= i))))
    }

    /// What stands, one line a list.
    pub fn describe(&self) -> String {
        if self.lists.is_empty() {
            return format!("No lists assigned (Research/Curriculum.md has no `## {SECTION}` links).");
        }
        self.lists
            .iter()
            .map(|(list, r)| match r {
                None => format!("- [[{list}]]: not imported (the deck builder's import_deck)"),
                Some(r) => {
                    let mut parts = vec![format!("imported into {} deck{}", r.decks.len(), if r.decks.len() == 1 { "" } else { "s" })];
                    if !r.pending.is_empty() {
                        parts.push(format!("{} uncertain links to choose (resolve_links)", r.pending.len()));
                    }
                    parts.push(match (r.seen, r.imported) {
                        (Some(s), Some(i)) if s >= i => "the learner has seen the report".to_owned(),
                        (Some(_), None) => "the learner has seen the report".to_owned(),
                        _ => "the learner hasn't seen the report and a sample of the first unit's cards (import_report, then `seen: true`)"
                            .to_owned(),
                    });
                    format!("- [[{list}]]: {} ([[{}]])", parts.join("; "), r.path.trim_end_matches(".md"))
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::import::{Mapping, Settings, Vault, plan};
    use crate::list::read;
    use crate::pack::tests::FakePack;

    fn at(h: u32) -> DateTime<Utc> {
        chrono::DateTime::parse_from_rfc3339(&format!("2026-11-05T{h:02}:00:00Z")).unwrap().with_timezone(&Utc)
    }

    fn setup() -> (FakePack, String, Import, Settings) {
        let pack = FakePack {
            entries: vec![
                ("femur", "e-femur", vec!["thigh bone"]),
                ("ulna", "e-ulna-1", vec!["forearm bone"]),
                ("ulna", "e-ulna-2", vec!["a town"]),
                ("skull", "e-skull", vec!["head bone"]),
            ],
        };
        let list = "Term,Gloss\nfemur,thigh bone\nulna,bone\nskull,\nstapes,ear\n".to_owned();
        let t = read("Bones.csv", &list).unwrap();
        let m = Mapping { heading: 0, fields: vec![("term".into(), 0)], gloss: Some(1), deck: "Bones".into(), ..Default::default() };
        let s = Settings {
            lesson_title: "Anatomy".into(),
            lesson_folder: "Learning/Anatomy".into(),
            source: "Lists/Bones.csv".into(),
            requires: vec!["Skeleton".into()],
            pack: Some("fake".into()),
            ..Default::default()
        };
        let import = plan(&t, &m, &s, Vault::default(), Some(&pack)).unwrap();
        (pack, list, import, s)
    }

    #[test]
    fn a_record_keeps_the_import_and_reads_back() {
        let (_, list, import, _) = setup();
        let w = Written {
            lesson_title: "Anatomy",
            list: "Lists/Bones.csv",
            derived_from: Some("Bones.csv"),
            text: &list,
            pack: Some("fake"),
            call: "{}",
            at: at(9),
        };
        let text = note(&import, &w, None).unwrap();
        let path = path("Learning/Anatomy", "Lists/Bones.csv");
        assert_eq!(path, "Learning/Anatomy/Research/Lists/Bones import.md");
        let r = Record::parse(&path, &text).expect("a record");
        assert_eq!(r.list, "Lists/Bones.csv");
        assert_eq!(r.derived_from.as_deref(), Some("Bones.csv"));
        assert_eq!(r.sha256, sha256(&list));
        assert_eq!(r.decks, ["Learning/Anatomy/Atoms/Decks/Bones.md"]);
        assert_eq!(
            r.pending,
            [
                ("Learning/Anatomy/Atoms/Decks/Bones.md".to_owned(), "ulna".to_owned()),
                ("Learning/Anatomy/Atoms/Decks/Bones.md".to_owned(), "skull".to_owned())
            ]
        );
        assert_eq!(r.imported, Some(at(9)));
        assert!(r.report.starts_with("Imported 4 rows into 1 deck"), "{}", r.report);
        assert!(r.sample.contains("The first deck's first cards, as written:\n\n## femur\nid: e-femur\n"), "{}", r.sample);
        assert!(r.is_of("[[Bones.csv]]") && r.is_of("Lists/Bones.csv") && r.is_of("Bones") && !r.is_of("[[Muscles.csv]]"));
        // Seen, with a comment; a later import keeps the comment and clears `seen`.
        let seen_text = seen(&text, at(10), Some("Put the skull first.")).unwrap();
        assert_eq!(Record::parse(&path, &seen_text).unwrap().seen, Some(at(10)));
        assert!(seen_text.contains("## Learner's comments\n\n- 2026-11-05: Put the skull first."), "{seen_text}");
        let again = note(&import, &Written { at: at(11), ..w }, Some(&seen_text)).unwrap();
        let r = Record::parse(&path, &again).unwrap();
        assert!(r.seen.is_none() && again.contains("Put the skull first."));
    }

    #[test]
    fn a_choice_finds_the_waiting_card_and_two_rows_chosen_as_one_entry_are_one_card() {
        let pack = FakePack {
            entries: vec![
                ("ulna", "e-ulna-1", vec!["forearm bone"]),
                ("ulna", "e-ulna-2", vec!["a town"]),
                ("skull", "e-skull", vec!["head bone"]),
            ],
        };
        // Unit 2's skull has no gloss: waiting, its id "skull" is unit 1's card's heading.
        let list = "Term,Gloss,Unit\nskull,head bone,1\nulna,bone,1\nskull,,2\nulna,bone,2\n";
        let t = read("Bones.csv", list).unwrap();
        let m = Mapping {
            heading: 0,
            fields: vec![("term".into(), 0)],
            gloss: Some(1),
            unit: Some(2),
            deck: "Unit {unit}".into(),
            ..Default::default()
        };
        let s = Settings {
            lesson_title: "Anatomy".into(),
            lesson_folder: "Learning/Anatomy".into(),
            source: "Bones.csv".into(),
            requires: vec!["Skeleton".into()],
            pack: Some("fake".into()),
            ..Default::default()
        };
        let import = plan(&t, &m, &s, Vault::default(), Some(&pack)).unwrap();
        let w = Written {
            lesson_title: "Anatomy",
            list: "Bones.csv",
            derived_from: None,
            text: list,
            pack: Some("fake"),
            call: "{}",
            at: at(9),
        };
        let record_text = note(&import, &w, None).unwrap();
        let record = Record::parse("Learning/Anatomy/Research/Lists/Bones import.md", &record_text).unwrap();
        let decks = import.files();
        let cards: Vec<(String, String)> = import
            .decks
            .iter()
            .flat_map(|d| Deck::parse(&d.path, &d.text).unwrap().cards.into_iter().map(move |c| (c.id, d.path.clone())))
            .collect();
        let pending: Vec<&str> = record.pending.iter().map(|(_, id)| id.as_str()).collect();
        assert!(pending.contains(&"skull") && pending.len() == 3, "{pending:?}");
        let ulnas: Vec<&str> = record.pending.iter().filter(|(_, id)| id.starts_with("ulna")).map(|(_, id)| id.as_str()).collect();
        let decisions: Vec<Decision> = [("skull", "e-skull"), (ulnas[0], "e-ulna-1"), (ulnas[1], "e-ulna-1")]
            .iter()
            .map(|(card, entry)| Decision {
                card: (*card).into(),
                entry: Some((*entry).into()),
                senses: vec!["0".into()],
                reason: "the bone".into(),
            })
            .collect();
        let (files, done) = resolve(&record_text, &record, &decks, &cards, &|_, _| false, &pack, &decisions).unwrap();
        let unit = |n: &str| files.iter().find(|(p, _)| p.ends_with(&format!("Unit {n}.md"))).map(|(p, t)| Deck::parse(p, t).unwrap());
        let one = unit("1").expect("unit 1 changed");
        let skull = one.card("e-skull").expect("unit 1's skull is untouched");
        assert_eq!(skull.senses()[0].gloss, "head bone", "{done:?}");
        assert!(one.card("e-ulna-1").is_some());
        let two = unit("2").expect("unit 2 changed");
        assert!(
            two.cards.is_empty(),
            "both of unit 2's rows are references now: {:?}",
            two.cards.iter().map(|c| &c.id).collect::<Vec<_>>()
        );
        assert_eq!(two.references.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["e-skull", "e-ulna-1"]);
        assert!(!done.iter().any(|d| d.contains("wasn't waiting")), "{done:?}");
    }

    #[test]
    fn uncertain_rows_are_chosen_or_marked_and_a_chosen_entry_elsewhere_is_referenced() {
        let (pack, list, import, _) = setup();
        let w = Written {
            lesson_title: "Anatomy",
            list: "Lists/Bones.csv",
            derived_from: None,
            text: &list,
            pack: Some("fake"),
            call: "{}",
            at: at(9),
        };
        let record_text = note(&import, &w, None).unwrap();
        let record = Record::parse("Learning/Anatomy/Research/Lists/Bones import.md", &record_text).unwrap();
        let decks = import.files();
        let batch = batch(&record, &decks, &pack);
        assert_eq!(batch.iter().map(|p| (p.id.as_str(), p.candidates.len())).collect::<Vec<_>>(), [("ulna", 2), ("skull", 1)]);
        let text = describe(&batch, record.pending.len());
        assert!(text.contains("card `ulna` (ulna): two entries") && text.contains("`e-ulna-2` e-ulna-2 (50%): 0: a town"), "{text}");
        // e-skull is a card in another lesson's deck already.
        let cards = vec![("e-skull".to_owned(), "Learning/Other/Atoms/Decks/Head.md".to_owned())];
        let decisions = [
            Decision { card: "ulna".into(), entry: Some("e-ulna-1".into()), senses: vec!["0".into()], reason: "the bone".into() },
            Decision { card: "skull".into(), entry: Some("e-skull".into()), senses: vec!["0".into()], reason: "the head".into() },
            Decision { card: "stapes".into(), entry: None, senses: Vec::new(), reason: "not in the pack".into() },
        ];
        let (files, done) = resolve(&record_text, &record, &decks, &cards, &|_, _| false, &pack, &decisions).unwrap();
        assert_eq!(files.len(), 2, "the deck and the record");
        let deck = Deck::parse(&files[0].0, &files[0].1).unwrap();
        let ulna = deck.card("e-ulna-1").expect("the entry's id");
        assert!(!ulna.needs_sense() && ulna.field("reading") == Some("e-ulna-1-reading") && ulna.senses()[0].gloss == "forearm bone");
        assert_eq!(
            deck.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["e-femur", "e-ulna-1", "stapes"],
            "in place; skull is now a reference"
        );
        assert_eq!(deck.references.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["e-skull"]);
        assert!(deck.card("stapes").is_some_and(Card::needs_sense));
        assert!(
            done.iter().any(|d| d.contains("referenced")) && done.iter().any(|d| d.contains("stapes marked Needs a sense")),
            "{done:?}"
        );
        let after = Record::parse(&record.path, &files[1].1).unwrap();
        assert!(after.pending.is_empty());
        assert_eq!(after.chosen.len(), 3);
        assert_eq!(
            after.chosen[0],
            Choice {
                heading: "ulna".into(),
                gloss: Some("bone".into()),
                entry: Some("e-ulna-1".into()),
                senses: vec!["0".into()],
                reason: "the bone".into()
            }
        );
        // A reviewed card's id can't change.
        let err = resolve(&record_text, &record, &decks, &cards, &|_, id| id == "ulna", &pack, &decisions[..1]).unwrap_err();
        assert!(err.contains("reviewed already"), "{err}");
        assert!(
            resolve(
                &record_text,
                &record,
                &decks,
                &cards,
                &|_, _| false,
                &pack,
                &[Decision { card: "nope".into(), entry: None, senses: Vec::new(), reason: String::new() }]
            )
            .is_err()
        );
    }

    #[test]
    fn the_gate_needs_every_assigned_list_imported_resolved_and_seen() {
        let curriculum = "---\ntype: note\n---\n# Curriculum\n\n## Units\n\n- [[Gray's Anatomy.pdf]]\n\n## Decks\n\n- [[Bones.csv]]: one deck per chapter, recall.\n- [[Muscles.md|the muscles]] too.\n\n## Sequence\n\n- [[Not a list]]\n";
        let lists = assigned(curriculum);
        assert_eq!(lists, ["Bones.csv", "Muscles.md"]);
        let (_, list, import, _) = setup();
        let w = Written {
            lesson_title: "Anatomy",
            list: "Research/Lists/Bones (cleaned).csv",
            derived_from: Some("Bones.csv"),
            text: &list,
            pack: None,
            call: "{}",
            at: at(9),
        };
        let mut record = Record::parse("r.md", &note(&import, &w, None).unwrap()).unwrap();
        let gate = Gate::new(&lists, std::slice::from_ref(&record));
        assert!(!gate.met());
        let text = gate.describe();
        assert!(
            text.contains("[[Bones.csv]]: imported into 1 deck; 2 uncertain links to choose")
                && text.contains("hasn't seen the report")
                && text.contains("[[Muscles.md]]: not imported"),
            "{text}"
        );
        record.pending.clear();
        record.seen = Some(at(10));
        let muscles = Record { list: "Learning/Anatomy/Muscles.md".into(), imported: Some(at(9)), seen: Some(at(8)), ..Default::default() };
        assert!(!Gate::new(&lists, &[record.clone(), muscles.clone()]).met(), "seen before the latest import");
        let muscles = Record { seen: Some(at(12)), ..muscles };
        assert!(Gate::new(&lists, &[record.clone(), muscles.clone()]).met());
        assert!(Gate::new(&[], &[]).met());
        // A list cleaned into two copies is met when both imports are.
        let second = Record { list: "Research/Lists/Bones (rare).csv".into(), seen: None, imported: Some(at(9)), ..record.clone() };
        let gate = Gate::new(&lists, &[record.clone(), second.clone(), muscles.clone()]);
        assert_eq!(gate.lists.len(), 3);
        assert!(!gate.met(), "the second copy's report not seen");
        assert!(Gate::new(&lists, &[record, Record { seen: Some(at(10)), ..second }, muscles]).met());
    }
}
