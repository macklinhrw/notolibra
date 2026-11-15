//! A list made into decks, as Anki's CSV import maps columns to a note
//! type's fields (docs/learn-language-courses.md, section 6, step 3).
//!
//! - **Columns to fields:** the heading column names each card (Anki's
//!   first field), each other mapped column fills a field (a short
//!   one-line value a property, anything longer a `###` section, as
//!   `write_deck` writes them), the id column gives `id` (else it is made
//!   from the heading).
//! - **One deck per unit:** the unit column's value fills the deck name's
//!   `{unit}`; rows without a unit column go to one deck.
//! - **Where each card is taught:** `taught_in` from a template
//!   (`[[Book.pdf#page={Page}]]`, `{Page+8}` for an offset), or the column's
//!   own value when it is already a place.
//! - **One card per item across the vault:** a row whose id is a card
//!   elsewhere (another lesson, a deck the tutor wrote) becomes a reference
//!   (`## [[id]]`, with its place and senses), not a copy; a row repeating
//!   an earlier row's id in another unit's deck references the first; in
//!   the same deck it is a repeat, reported and skipped.
//! - **Through a pack:** with `pack:` set, each row is linked first; a sure
//!   match gives the card its entry's id, senses and empty fields; an
//!   uncertain row is written marked *Needs a sense* and returned with its
//!   candidates; no match is marked *Needs a sense*.
//!
//! [`plan`] makes everything in memory: a dry run reports it, an import
//! writes [`Import::files`], so the two never differ.

use super::{Table, key_text};
use crate::deck::{self, Card, Deck, Review, Sense};
use crate::pack::{Candidate, Link, Linker, Row as PackRow};
use crate::props::{self, link, same_name};
use note_model::frontmatter::{PropertyValue, json_string};
use std::collections::HashMap;

/// Where each card is taught: a template with `{Column}` (or `{}` for
/// `column`'s value) and `{Column+N}` offsets, or `column`'s value as is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaughtIn {
    pub column: Option<usize>,
    pub template: Option<String>,
}

/// Which column fills what.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mapping {
    pub heading: usize,
    /// Each deck field and its column, in the columns' order.
    pub fields: Vec<(String, usize)>,
    pub id: Option<usize>,
    pub unit: Option<usize>,
    pub taught_in: TaughtIn,
    pub tags: Option<usize>,
    /// The list's own gloss, kept on each card as `list_gloss` (not shown),
    /// and what a pack's linker matches senses by.
    pub gloss: Option<usize>,
    /// The deck's name, `{unit}` filled from the unit column.
    pub deck: String,
}

/// The lesson and the decks' settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub lesson_title: String,
    pub lesson_folder: String,
    /// The list's vault path (never written).
    pub source: String,
    pub requires: Vec<String>,
    pub reviews: Vec<Review>,
    pub pack: Option<String>,
    /// Links the deck builder chose before, by the row's heading and gloss
    /// (a re-import keeps them).
    pub chosen: Vec<super::record::Choice>,
}

/// What the vault already has.
#[derive(Clone, Copy, Default)]
pub struct Vault<'a> {
    /// The lesson's deck notes: path and text.
    pub decks: &'a [(String, String)],
    /// Every card in the vault: its id and its deck's path.
    pub cards: &'a [(String, String)],
    /// The lesson's atom titles, each with its deck's path when it is a card.
    pub titles: &'a [(String, Option<String>)],
}

/// An uncertain row: the card written for it and its candidates.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub deck: String,
    pub id: String,
    pub heading: String,
    pub line: usize,
    pub reason: String,
    pub candidates: Vec<Candidate>,
}

/// One deck the import writes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeckPlan {
    pub name: String,
    pub path: String,
    pub existed: bool,
    pub added: usize,
    pub updated: usize,
    /// References to cards of this import's other decks.
    pub repeated: usize,
    /// References to cards elsewhere in the vault.
    pub shared: usize,
    /// Cards it had that the list doesn't (kept).
    pub kept: usize,
    pub text: String,
}

/// Counts of a pack's links.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Links {
    pub sure: usize,
    pub uncertain: usize,
    pub none: usize,
    /// Rows whose earlier choice was used again.
    pub chosen: usize,
}

/// What an import makes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Import {
    pub rows: usize,
    pub decks: Vec<DeckPlan>,
    /// Rows not imported: each line and why.
    pub unreadable: Vec<(usize, String)>,
    /// Rows repeating an earlier row in the same deck: line, key, first line.
    pub repeats: Vec<(usize, String, usize)>,
    /// Cards shared with other decks of the vault: heading and that deck.
    pub shared: Vec<(String, String)>,
    /// Headings changed to stay unique in the lesson: line, from, to.
    pub renamed: Vec<(usize, String, String)>,
    pub links: Option<Links>,
    pub pending: Vec<Pending>,
    /// Cards marked *Needs a sense*: deck path, id, heading.
    pub needs_sense: Vec<(String, String, String)>,
    /// The first deck's first cards, as written.
    pub sample: Vec<String>,
}

/// Cards in a uncertain batch.
pub const BATCH: usize = 20;
/// Cards in the sample.
pub const SAMPLE: usize = 5;

impl Import {
    /// The deck notes to write.
    pub fn files(&self) -> Vec<(String, String)> {
        self.decks.iter().map(|d| (d.path.clone(), d.text.clone())).collect()
    }

    pub fn cards(&self) -> usize {
        self.decks.iter().map(|d| d.added + d.updated).sum()
    }

    /// The report, as the tool answers it and the record keeps it.
    pub fn report(&self, dry_run: bool) -> String {
        let deck_name = |path: &str| path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_owned();
        let mut out = format!(
            "{} {} rows into {}: {} cards",
            if dry_run { "Would import" } else { "Imported" },
            self.rows,
            if self.decks.len() == 1 { "1 deck".to_owned() } else { format!("{} decks", self.decks.len()) },
            self.cards()
        );
        let refs: usize = self.decks.iter().map(|d| d.repeated + d.shared).sum();
        if refs > 0 {
            out.push_str(&format!(", {refs} references"));
        }
        out.push_str(".\n\nDecks (cards per unit):\n");
        for d in &self.decks {
            let mut parts = vec![format!("{} new", d.added)];
            if d.updated > 0 {
                parts.push(format!("{} updated", d.updated));
            }
            if d.repeated > 0 {
                parts.push(format!("{} referencing this list's earlier decks", d.repeated));
            }
            if d.shared > 0 {
                parts.push(format!("{} shared with other decks", d.shared));
            }
            if d.kept > 0 {
                parts.push(format!("{} kept from before (not in the list)", d.kept));
            }
            out.push_str(&format!("- [[{}]]{}: {}\n", d.name, if d.existed { " (exists)" } else { "" }, parts.join(", ")));
        }
        if !self.shared.is_empty() {
            let shown: Vec<String> = self.shared.iter().take(15).map(|(h, d)| format!("{h} (in [[{}]])", deck_name(d))).collect();
            out.push_str(&format!(
                "\nShared with other courses or decks ({}, referenced, not copied): {}{}\n",
                self.shared.len(),
                shown.join(", "),
                if self.shared.len() > 15 { ", …" } else { "" }
            ));
        }
        if let Some(l) = self.links {
            out.push_str(&format!("\nLinks through the pack: {} sure, {} uncertain, {} with no match", l.sure, l.uncertain, l.none));
            if l.chosen > 0 {
                out.push_str(&format!(" ({} chosen before, kept)", l.chosen));
            }
            out.push_str(".\n");
        }
        if !self.needs_sense.is_empty() {
            let shown: Vec<String> = self.needs_sense.iter().take(15).map(|(_, _, h)| h.clone()).collect();
            out.push_str(&format!(
                "\nNeeds a sense ({}): {}{}\n",
                self.needs_sense.len(),
                shown.join(", "),
                if self.needs_sense.len() > 15 { ", …" } else { "" }
            ));
        }
        if !self.repeats.is_empty() {
            let shown: Vec<String> =
                self.repeats.iter().take(10).map(|(line, key, first)| format!("line {line} (\"{key}\", as line {first})")).collect();
            out.push_str(&format!(
                "\nRepeats in the same deck, skipped ({}): {}{}\n",
                self.repeats.len(),
                shown.join("; "),
                if self.repeats.len() > 10 { "; …" } else { "" }
            ));
        }
        if !self.renamed.is_empty() {
            let shown: Vec<String> = self.renamed.iter().take(10).map(|(line, from, to)| format!("line {line}: {from} → {to}")).collect();
            out.push_str(&format!("\nHeadings renamed to stay unique in the lesson ({}): {}\n", self.renamed.len(), shown.join("; ")));
        }
        if !self.unreadable.is_empty() {
            let shown: Vec<String> = self.unreadable.iter().take(12).map(|(line, why)| format!("- line {line}: {why}")).collect();
            out.push_str(&format!(
                "\nRows not imported ({}):\n{}{}\n",
                self.unreadable.len(),
                shown.join("\n"),
                if self.unreadable.len() > 12 { format!("\n- … and {} more", self.unreadable.len() - 12) } else { String::new() }
            ));
        }
        out
    }

    /// The sample of the first deck's cards, as written.
    pub fn sample_text(&self) -> String {
        if self.sample.is_empty() { String::new() } else { format!("Sample of the first deck's cards:\n\n{}\n", self.sample.join("\n")) }
    }
}

/// `{name}` placeholders filled from the row: a column by name or number,
/// `{}` and `{value}` for `value`, `{unit}` for `unit`, and `{Column+N}`
/// or `{Column-N}` for a number moved by N. `None` when one is empty.
pub fn fill(template: &str, table: &Table, row: &super::Row, value: Option<&str>, unit: Option<&str>) -> Result<Option<String>, String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let end = rest[start..].find('}').ok_or_else(|| format!("`{template}`: a `{{` without its `}}`."))? + start;
        let inner = rest[start + 1..end].trim();
        let (name, offset) = match inner.rfind(['+', '-']).filter(|&i| i > 0 && inner[i + 1..].trim().parse::<i64>().is_ok()) {
            Some(i) => (inner[..i].trim(), inner[i..].replace(' ', "").parse::<i64>().unwrap_or(0)),
            None => (inner, 0),
        };
        let text = match name {
            "" | "value" => value.ok_or_else(|| format!("`{template}`: `{{}}` needs the column it stands for."))?.trim().to_owned(),
            "unit" if unit.is_some() && table.column("unit").is_none() => unit.unwrap_or("").trim().to_owned(),
            _ => {
                let c = table.column(name).ok_or_else(|| format!("`{template}`: no column {name}; the columns are {}.", table.names()))?;
                table.cell(row, c).to_owned()
            }
        };
        if text.is_empty() {
            return Ok(None);
        }
        if offset != 0 {
            let n: i64 = text.parse().map_err(|_| format!("`{{{inner}}}`: \"{text}\" isn't a whole number"))?;
            out.push_str(&(n + offset).to_string());
        } else {
            out.push_str(&text);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(Some(out))
}

/// Text safe inside a card's section: a line that would start a `##` or
/// `###` heading is escaped.
fn section_safe(text: &str) -> String {
    text.lines().map(|l| if l.starts_with("##") { format!("\\{l}") } else { l.to_owned() }).collect::<Vec<_>>().join("\n")
}

/// Sets field `key` on `card` as `write_deck` does: a short one-line value
/// under a lowercase key is a property, anything else a `###` section.
pub fn set_field(card: &mut Card, key: &str, value: &str) {
    let key = key.trim();
    let lower = key.to_lowercase();
    // A property already set keeps its place (`Card::set_property`).
    card.fields.retain(|(h, _)| h.to_lowercase() != lower);
    let value = value.trim();
    if value.is_empty() {
        card.set_property(&lower, None);
        return;
    }
    // A clip (`crate::audio`): one line, always a property, quoted as a link is.
    if crate::audio::is_field(&lower) && !value.contains('\n') {
        card.set_property(&lower, Some(note_model::frontmatter::json_string(value)));
        return;
    }
    let short = !value.contains('\n')
        && value.chars().count() <= 80
        && lower.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && lower.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    if short {
        card.set_property(&lower, Some(deck::property_value(value)));
    } else {
        card.set_property(&lower, None);
        let mut chars = key.chars();
        let heading = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
        card.fields.push((heading, section_safe(value)));
    }
}

fn set_property(card: &mut Card, key: &str, value: Option<String>) {
    card.set_property(key, value);
}

/// Senses for a `senses:` value, each later than the card's own place
/// given `place` as its `taught_in`.
fn placed(senses: &[Sense], place: Option<&str>) -> Vec<Sense> {
    senses.iter().map(|s| Sense { taught_in: s.taught_in.clone().or_else(|| place.map(str::to_owned)), ..s.clone() }).collect()
}

/// One row, read.
struct Item {
    line: usize,
    heading: String,
    deck: usize,
    fields: Vec<(String, String)>,
    place: Option<String>,
    tags: Vec<String>,
    gloss: Option<String>,
    id: Option<String>,
}

/// What a row becomes.
enum Becomes {
    Card { key: String, senses: Vec<Sense>, fill: Vec<(String, String)>, needs_sense: bool },
    Reference { key: String, senses: Vec<Sense>, elsewhere: Option<String> },
    Repeat,
}

/// Plans the import of `table` with `mapping` into the lesson, linking
/// through `linker` when the deck has a pack.
pub fn plan(table: &Table, mapping: &Mapping, settings: &Settings, vault: Vault, linker: Option<&dyn Linker>) -> Result<Import, String> {
    let width = table.columns.len();
    let in_range = |c: usize, what: &str| {
        if c < width { Ok(()) } else { Err(format!("{what}: no column {}; the columns are {}.", c + 1, table.names())) }
    };
    in_range(mapping.heading, "The heading")?;
    for (name, c) in &mapping.fields {
        in_range(*c, name)?;
        if matches!(name.to_lowercase().as_str(), "id" | "requires" | "taught_in" | "senses" | "needs_sense" | "list_gloss" | "tags") {
            return Err(format!(
                "`{name}` is a card's own key, not a field: map it with its own argument (id_column, taught_in, tags_column, list_gloss)."
            ));
        }
    }
    for (c, what) in [
        (mapping.id, "id_column"),
        (mapping.unit, "unit_column"),
        (mapping.taught_in.column, "taught_in_column"),
        (mapping.tags, "tags_column"),
        (mapping.gloss, "list_gloss"),
    ] {
        if let Some(c) = c {
            in_range(c, what)?;
        }
    }
    if mapping.unit.is_some() && !mapping.deck.contains("{unit}") {
        return Err(format!(
            "The deck's name \"{}\" needs `{{unit}}`, so each unit gets its own deck (\"Chapter {{unit}} terms\").",
            mapping.deck
        ));
    }
    if mapping.deck.trim().is_empty() {
        return Err("Name the decks (`deck`: \"Chapter {unit} terms\").".into());
    }
    let decks_folder = crate::atoms_folder(&settings.lesson_folder, deck::FOLDER);
    let mut import = Import { rows: table.rows.len(), links: linker.map(|_| Links::default()), ..Default::default() };
    // Rows read, decks named.
    let mut deck_names: Vec<String> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    for row in &table.rows {
        let heading = table.cell(row, mapping.heading).split_whitespace().collect::<Vec<_>>().join(" ");
        if heading.is_empty() {
            import.unreadable.push((row.line, format!("no {}", table.columns[mapping.heading])));
            continue;
        }
        if heading.starts_with("[[") {
            import.unreadable.push((row.line, format!("the heading \"{heading}\" is a link")));
            continue;
        }
        let unit = mapping.unit.map(|c| table.cell(row, c).to_owned());
        if unit.as_deref() == Some("") {
            import.unreadable.push((row.line, format!("no {}", table.columns[mapping.unit.unwrap_or(0)])));
            continue;
        }
        let name = mapping.deck.replace("{unit}", unit.as_deref().unwrap_or("")).split_whitespace().collect::<Vec<_>>().join(" ");
        if props::file_title(&name) != name {
            import.unreadable.push((row.line, format!("the deck name \"{name}\" can't be a file name (no / \\ : * ? \" < > | # ^ [ ])")));
            continue;
        }
        let place = match (&mapping.taught_in.template, mapping.taught_in.column) {
            (Some(template), column) => fill(template, table, row, column.map(|c| table.cell(row, c)), unit.as_deref())?,
            (None, Some(c)) => Some(table.cell(row, c).to_owned()).filter(|p| !p.is_empty()),
            (None, None) => None,
        };
        if let Some(p) = &place
            && crate::taught::Place::parse(p).is_none()
        {
            import.unreadable.push((
                row.line,
                format!("taught_in \"{p}\" isn't a place ([[Book.pdf#page=74]], [[Explainer.html#section]], a video address with &t=)"),
            ));
            continue;
        }
        if place.is_none() && settings.requires.is_empty() {
            import.unreadable.push((row.line, "no place it is taught (taught_in), and the deck requires no skill".into()));
            continue;
        }
        let deck = match deck_names.iter().position(|d| same_name(d, &name)) {
            Some(i) => i,
            None => {
                deck_names.push(name);
                deck_names.len() - 1
            }
        };
        let fields =
            mapping.fields.iter().map(|(n, c)| (n.clone(), table.cell(row, *c).to_owned())).filter(|(_, v)| !v.is_empty()).collect();
        let mut tags: Vec<String> = table.tags.clone();
        if let Some(c) = mapping.tags {
            tags.extend(
                table
                    .cell(row, c)
                    .split(|ch: char| ch.is_whitespace() || ch == ',' || ch == ';')
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned),
            );
        }
        tags.dedup();
        let gloss = mapping.gloss.map(|c| table.cell(row, c).split_whitespace().collect::<Vec<_>>().join(" ")).filter(|g| !g.is_empty());
        let id = mapping.id.map(|c| table.cell(row, c).to_owned()).filter(|k| !k.is_empty());
        items.push(Item { line: row.line, heading, deck, fields, place, tags, gloss, id });
    }
    // The decks: an existing one of the lesson by its name, else a new note.
    let mut plans: Vec<DeckPlan> = deck_names
        .iter()
        .map(|name| {
            let existing = vault.decks.iter().find(|(p, _)| same_name(p.rsplit('/').next().unwrap_or(p).trim_end_matches(".md"), name));
            DeckPlan {
                name: name.clone(),
                path: existing.map_or_else(|| format!("{decks_folder}/{name}.md"), |(p, _)| p.clone()),
                existed: existing.is_some(),
                text: existing.map(|(_, t)| t.clone()).unwrap_or_default(),
                ..Default::default()
            }
        })
        .collect();
    let ours = |path: &str| plans.iter().any(|p| p.path == path);
    let elsewhere: HashMap<&str, &str> = vault.cards.iter().filter(|(_, d)| !ours(d)).map(|(id, d)| (id.as_str(), d.as_str())).collect();
    let mut taken: Vec<String> =
        vault.titles.iter().filter(|(_, d)| d.as_deref().is_none_or(|d| !ours(d))).map(|(t, _)| t.to_lowercase()).collect();
    let existing_cards: Vec<Option<Deck>> = plans.iter().map(|p| p.existed.then(|| Deck::parse(&p.path, &p.text)).flatten()).collect();
    // What each row becomes.
    let mut first: HashMap<String, (usize, usize)> = HashMap::new(); // key → (deck, line)
    let mut keys: Vec<String> = Vec::new();
    let mut becomes: Vec<Becomes> = Vec::new();
    for item in &items {
        let row = PackRow { line: item.line, heading: &item.heading, fields: &item.fields, gloss: item.gloss.as_deref() };
        let (mut key, mut senses, mut fill, mut needs_sense, mut provisional) = (String::new(), Vec::new(), Vec::new(), false, false);
        if let Some(linker) = linker {
            let links = import.links.as_mut().expect("links counted with a linker");
            let chosen = settings
                .chosen
                .iter()
                .find(|c| same_name(&c.heading, &item.heading) && c.gloss.as_deref().map(key_text) == item.gloss.as_deref().map(key_text));
            let link = match chosen {
                Some(c) => {
                    links.chosen += 1;
                    match &c.entry {
                        Some(id) => linker.entry(id, &c.senses, &row).map(Link::Sure).unwrap_or(Link::NoMatch),
                        None => Link::NoMatch,
                    }
                }
                None => linker.link(&row),
            };
            match link {
                Link::Sure(entry) => {
                    if chosen.is_none() {
                        links.sure += 1;
                    }
                    (key, senses, fill) = (entry.id, entry.senses, entry.fields);
                }
                Link::Uncertain { reason, candidates } => {
                    links.uncertain += 1;
                    (needs_sense, provisional) = (true, true);
                    key = deck::unique_id(&item.heading, &keys);
                    import.pending.push(Pending {
                        deck: plans[item.deck].path.clone(),
                        id: key.clone(),
                        heading: item.heading.clone(),
                        line: item.line,
                        reason,
                        candidates,
                    });
                }
                Link::NoMatch => {
                    if chosen.is_none() {
                        links.none += 1;
                    }
                    needs_sense = true;
                }
            }
        }
        if key.is_empty() {
            key = item.id.clone().unwrap_or_else(|| deck::slug(&item.heading));
        }
        keys.push(key.clone());
        let next = match first.get(&key) {
            Some(&(deck, line)) if !provisional => {
                if deck == item.deck {
                    import.repeats.push((item.line, item.heading.clone(), line));
                    // A repeat's senses join the card's.
                    if let Some(Becomes::Card { senses: s, .. }) =
                        items.iter().position(|i| i.line == line).and_then(|at| becomes.get_mut(at))
                    {
                        for sense in senses {
                            if !s.iter().any(|x| x.key == sense.key) {
                                s.push(sense);
                            }
                        }
                    }
                    Becomes::Repeat
                } else {
                    Becomes::Reference { key, senses, elsewhere: None }
                }
            }
            _ => match elsewhere.get(key.as_str()).filter(|_| !provisional) {
                Some(deck) => {
                    first.insert(key.clone(), (item.deck, item.line));
                    Becomes::Reference { key, senses, elsewhere: Some((*deck).to_owned()) }
                }
                None => {
                    first.insert(key.clone(), (item.deck, item.line));
                    Becomes::Card { key, senses, fill, needs_sense }
                }
            },
        };
        becomes.push(next);
    }
    // The cards and references, deck by deck.
    let mut new_cards: Vec<Vec<Card>> = vec![Vec::new(); plans.len()];
    let mut updates: Vec<Vec<Card>> = vec![Vec::new(); plans.len()];
    type Reference = (String, Vec<(String, String)>);
    let mut references: Vec<Vec<Reference>> = vec![Vec::new(); plans.len()];
    for (item, becomes) in items.iter().zip(becomes) {
        let d = item.deck;
        match becomes {
            Becomes::Repeat => {}
            Becomes::Reference { key, senses, elsewhere } => {
                if references[d].iter().any(|(k, _)| *k == key) {
                    import.repeats.push((item.line, item.heading.clone(), first.get(&key).map_or(0, |f| f.1)));
                    continue;
                }
                let mut properties = Vec::new();
                if let Some(place) = &item.place {
                    properties.push(("taught_in".to_owned(), json_string(place)));
                }
                if !senses.is_empty() {
                    properties.push(("senses".to_owned(), deck::senses_value(&placed(&senses, item.place.as_deref()))));
                }
                match elsewhere {
                    Some(other) => {
                        plans[d].shared += 1;
                        import.shared.push((item.heading.clone(), other));
                    }
                    None => plans[d].repeated += 1,
                }
                references[d].push((key, properties));
            }
            Becomes::Card { key, senses, fill, needs_sense } => {
                let old = existing_cards[d].as_ref().and_then(|deck| deck.card(&key)).cloned();
                // A heading unique in the lesson.
                let mut heading = item.heading.clone();
                let mut n = 2;
                while taken.contains(&heading.to_lowercase()) {
                    heading = format!("{} ({n})", item.heading);
                    n += 1;
                }
                if heading != item.heading {
                    import.renamed.push((item.line, item.heading.clone(), heading.clone()));
                }
                taken.push(heading.to_lowercase());
                let mut card = old.clone().unwrap_or_else(|| Card { id: key.clone(), ..Default::default() });
                card.heading = heading;
                for (name, value) in &item.fields {
                    set_field(&mut card, name, value);
                }
                for (name, value) in &fill {
                    if card.field(name).is_none() {
                        set_field(&mut card, name, value);
                    }
                }
                set_property(&mut card, "list_gloss", item.gloss.clone());
                set_property(&mut card, "tags", (!item.tags.is_empty()).then(|| format!("[{}]", item.tags.join(", "))));
                set_property(&mut card, "taught_in", item.place.as_deref().map(json_string));
                if !senses.is_empty() {
                    let mut all = card.field("senses").map(deck::senses_of).unwrap_or_default();
                    for sense in senses {
                        if !all.iter().any(|s| s.key == sense.key) {
                            all.push(sense);
                        }
                    }
                    set_property(&mut card, "senses", Some(deck::senses_value(&all)));
                }
                set_property(&mut card, "needs_sense", needs_sense.then(|| "true".to_owned()));
                if needs_sense {
                    import.needs_sense.push((plans[d].path.clone(), key.clone(), card.heading.clone()));
                }
                if old.is_some() {
                    plans[d].updated += 1;
                    updates[d].push(card);
                } else {
                    plans[d].added += 1;
                    new_cards[d].push(card);
                }
            }
        }
    }
    // The notes.
    let field_names: Vec<String> = mapping.fields.iter().map(|(n, _)| n.clone()).collect();
    for (d, plan) in plans.iter_mut().enumerate() {
        let mut text = if plan.existed {
            // Its settings, where the import's differ.
            let mut text = plan.text.clone();
            let before = Deck::parse(&plan.path, &text);
            let mut changes = Vec::new();
            if before.as_ref().is_none_or(|d| {
                !d.requires.iter().map(|r| r.to_lowercase()).eq(settings.requires.iter().map(|r| crate::props::link_name(r).to_lowercase()))
            }) {
                changes.push(("requires", PropertyValue::List(settings.requires.iter().map(|r| link(r)).collect())));
            }
            if before.as_ref().is_none_or(|d| d.fields != field_names) {
                changes.push(("fields", PropertyValue::List(field_names.clone())));
            }
            if !changes.is_empty() {
                text = props::set(&text, &changes)?;
            }
            if !settings.reviews.is_empty() && before.as_ref().is_none_or(|d| d.reviews != settings.reviews) {
                text = props::set_raw(&text, "reviews", &deck::reviews_yaml(&settings.reviews))?;
            }
            text
        } else {
            // A new note: its list and pack written with the rest of its header.
            let note = deck::new_note(&settings.lesson_title, &settings.requires, &field_names, &settings.reviews);
            let head = note.strip_suffix("---\n").unwrap_or(&note);
            let pack = settings.pack.as_ref().map(|p| format!("pack: {p}\n")).unwrap_or_default();
            format!("{head}list: {}\n{pack}---\n", json_string(&link(&settings.source)))
        };
        let current = props::Props::read(&text);
        let mut changes = Vec::new();
        if current.text("list") != Some(link(&settings.source).as_str()) {
            changes.push(("list", PropertyValue::Text(link(&settings.source))));
        }
        if let Some(pack) = settings.pack.as_ref().filter(|p| current.text("pack") != Some(p.as_str())) {
            changes.push(("pack", PropertyValue::Text(pack.clone())));
        }
        if !changes.is_empty() {
            text = props::set(&text, &changes)?;
        }
        plan.kept =
            existing_cards[d].as_ref().map_or(0, |deck| deck.cards.iter().filter(|c| !updates[d].iter().any(|u| u.id == c.id)).count());
        for card in &updates[d] {
            text = deck::with_card(&text, card);
        }
        // New cards go at the end, in the list's order (as with_card adds one).
        for card in &new_cards[d] {
            text = format!("{}\n\n{}", text.trim_end(), card.section());
        }
        for (id, properties) in &references[d] {
            text = deck::with_reference(&text, id, properties);
        }
        plan.text = format!("{}\n", text.trim_end());
    }
    import.sample = plans
        .first()
        .and_then(|p| Deck::parse(&p.path, &p.text))
        .map(|d| d.cards.iter().take(SAMPLE).map(Card::section).collect())
        .unwrap_or_default();
    import.decks = plans;
    Ok(import)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::ReviewKind;
    use crate::list::read;
    use crate::pack::tests::FakePack;

    /// A made-up anatomy list: 30 bones, their chapter and page.
    pub(crate) fn bones() -> String {
        let names = [
            "frontal",
            "parietal",
            "temporal",
            "occipital",
            "sphenoid",
            "ethmoid",
            "maxilla",
            "mandible",
            "zygomatic",
            "nasal",
            "clavicle",
            "scapula",
            "humerus",
            "radius",
            "ulna",
            "carpals",
            "metacarpals",
            "phalanges",
            "sternum",
            "ribs",
            "vertebrae",
            "sacrum",
            "coccyx",
            "pelvis",
            "femur",
            "patella",
            "tibia",
            "fibula",
            "tarsals",
            "metatarsals",
        ];
        let mut out = String::from("Term,Chapter,Page,Region,Tags\n");
        for (i, n) in names.iter().enumerate() {
            let chapter = i / 10 + 1;
            out.push_str(&format!(
                "{n},{chapter},{},{},{}\n",
                10 + i,
                ["skull", "upper limb", "trunk and leg"][chapter - 1],
                if i % 2 == 0 { "even" } else { "odd long-name" }
            ));
        }
        out
    }

    fn mapping(t: &Table) -> Mapping {
        Mapping {
            heading: t.column("Term").unwrap(),
            fields: vec![("term".into(), 0), ("region".into(), 3)],
            unit: t.column("Chapter"),
            taught_in: TaughtIn { column: t.column("Page"), template: Some("[[Gray's Anatomy.pdf#page={Page+8}]]".into()) },
            tags: t.column("Tags"),
            deck: "Chapter {unit} bones".into(),
            ..Default::default()
        }
    }

    fn settings() -> Settings {
        Settings {
            lesson_title: "Anatomy".into(),
            lesson_folder: "Learning/Anatomy".into(),
            source: "Lists/Bones.csv".into(),
            reviews: vec![Review {
                name: "recall".into(),
                kind: ReviewKind::Flip,
                front: vec!["term".into()],
                back: vec!["region".into()],
            }],
            ..Default::default()
        }
    }

    #[test]
    fn fill_reads_columns_values_and_offsets() {
        let t = read("a.csv", "Page,Book\n12,Gray\n,Gray\n").unwrap();
        let row = &t.rows[0];
        assert_eq!(fill("[[{Book}.pdf#page={Page+8}]]", &t, row, None, None).unwrap().as_deref(), Some("[[Gray.pdf#page=20]]"));
        assert_eq!(fill("p{}", &t, row, Some("3"), None).unwrap().as_deref(), Some("p3"));
        assert_eq!(fill("{Page - 2}", &t, row, None, None).unwrap().as_deref(), Some("10"));
        assert_eq!(fill("{Page}", &t, &t.rows[1], None, None).unwrap(), None, "an empty cell: no place");
        assert!(fill("{Nope}", &t, row, None, None).is_err_and(|e| e.contains("no column Nope")));
        assert!(fill("{Book+1}", &t, row, None, None).is_err_and(|e| e.contains("isn't a whole number")));
    }

    #[test]
    fn a_list_becomes_a_deck_per_unit_with_places_tags_and_fields() {
        let t = read("Bones.csv", &bones()).unwrap();
        let import = plan(&t, &mapping(&t), &settings(), Vault::default(), None).unwrap();
        assert_eq!(import.decks.len(), 3);
        assert_eq!(import.cards(), 30);
        assert!(import.links.is_none() && import.pending.is_empty() && import.unreadable.is_empty());
        let first = &import.decks[0];
        assert_eq!(first.path, "Learning/Anatomy/Atoms/Decks/Chapter 1 bones.md");
        assert_eq!(first.added, 10);
        let deck = Deck::parse(&first.path, &first.text).expect("a deck note");
        assert_eq!(deck.fields, ["term", "region"]);
        assert_eq!(deck.reviews[0].front, ["term"]);
        assert_eq!(deck.cards.len(), 10);
        let frontal = deck.card("frontal").expect("id from the heading");
        assert_eq!(frontal.heading, "frontal");
        assert_eq!(frontal.field("region"), Some("skull"));
        assert_eq!(frontal.taught_in(), Some("[[Gray's Anatomy.pdf#page=18]]"));
        assert_eq!(frontal.field("tags"), Some("[even]"));
        assert!(first.text.contains("list: \"[[Lists/Bones.csv]]\""), "{}", first.text);
        assert!(first.text.contains("lesson: \"[[Anatomy]]\""));
        // Every card is read as a memory with its place.
        let atoms = deck.atoms(&deck::Schedule::default(), &[]);
        assert_eq!(atoms.len(), 10);
        assert_eq!(atoms[0].card.as_ref().unwrap().places[0].0, "[[Gray's Anatomy.pdf#page=18]]");
        assert_eq!(import.sample.len(), SAMPLE);
        assert!(import.sample[0].starts_with("## frontal\nid: frontal\n"));
        let report = import.report(true);
        assert!(report.starts_with("Would import 30 rows into 3 decks: 30 cards.\n"), "{report}");
        assert!(report.contains("- [[Chapter 2 bones]]: 10 new"), "{report}");
        assert!(import.sample_text().starts_with("Sample of the first deck's cards:\n\n## frontal"), "{report}");
    }

    #[test]
    fn a_dry_run_and_an_import_make_the_same_notes_and_a_second_import_changes_nothing() {
        let t = read("Bones.csv", &bones()).unwrap();
        let once = plan(&t, &mapping(&t), &settings(), Vault::default(), None).unwrap();
        let again = plan(&t, &mapping(&t), &settings(), Vault::default(), None).unwrap();
        assert_eq!(once.files(), again.files());
        // Imported again over its own decks: every card updated in place, the notes unchanged.
        let decks = once.files();
        let cards: Vec<(String, String)> = once
            .decks
            .iter()
            .flat_map(|d| Deck::parse(&d.path, &d.text).unwrap().cards.into_iter().map(move |c| (c.id, d.path.clone())))
            .collect();
        let titles: Vec<(String, Option<String>)> = cards.iter().map(|(id, d)| (id.clone(), Some(d.clone()))).collect();
        let re = plan(&t, &mapping(&t), &settings(), Vault { decks: &decks, cards: &cards, titles: &titles }, None).unwrap();
        assert_eq!(re.files(), decks);
        assert!(re.decks.iter().all(|d| d.existed && d.added == 0 && d.updated == 10 && d.kept == 0));
        assert!(re.renamed.is_empty() && re.shared.is_empty());
    }

    #[test]
    fn cards_elsewhere_and_earlier_units_are_referenced_and_repeats_skipped() {
        let mut list = bones();
        list.push_str("femur,3,40,leg,\n"); // a repeat in chapter 3
        list.push_str("femur,1,41,leg,\n"); // in chapter 1: a reference to chapter 3's card
        list.push_str("skull,1,9,head,\n"); // a card another lesson has
        let t = read("Bones.csv", &list).unwrap();
        let cards = vec![("skull".to_owned(), "Learning/Other/Atoms/Decks/Head.md".to_owned())];
        let titles = vec![("Sacrum".to_owned(), None)]; // a skill of the lesson named like a bone
        let import = plan(&t, &mapping(&t), &settings(), Vault { decks: &[], cards: &cards, titles: &titles }, None).unwrap();
        assert_eq!(import.repeats.len(), 1, "{:?}", import.repeats);
        assert_eq!(import.repeats[0].0, 32);
        assert_eq!(import.shared, vec![("skull".to_owned(), "Learning/Other/Atoms/Decks/Head.md".to_owned())]);
        let one = Deck::parse(&import.decks[0].path, &import.decks[0].text).unwrap();
        assert_eq!(one.references.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["femur", "skull"]);
        assert_eq!(one.references[0].taught_in(), Some("[[Gray's Anatomy.pdf#page=49]]"));
        assert!(one.card("skull").is_none(), "a reference, not a copy");
        assert_eq!((import.decks[0].repeated, import.decks[0].shared), (1, 1));
        let three = Deck::parse(&import.decks[2].path, &import.decks[2].text).unwrap();
        assert!(
            three.card("sacrum").is_some_and(|c| c.heading == "sacrum (2)"),
            "{:?}",
            three.cards.iter().map(|c| &c.heading).collect::<Vec<_>>()
        );
        assert_eq!(import.renamed, vec![(23, "sacrum".to_owned(), "sacrum (2)".to_owned())]);
        let report = import.report(false);
        assert!(report.contains("Shared with other courses or decks (1, referenced, not copied): skull (in [[Head]])"), "{report}");
        assert!(report.contains("Repeats in the same deck, skipped (1): line 32 (\"femur\", as line 26)"), "{report}");
    }

    #[test]
    fn rows_without_a_heading_unit_or_place_are_reported() {
        let t = read("a.csv", "Term,Chapter,Page\n,1,3\nulna,,4\nradius,1,\nhand,1,x\ncarpal,1,5\n").unwrap();
        let m = Mapping {
            heading: 0,
            unit: Some(1),
            taught_in: TaughtIn { column: Some(2), template: Some("[[B.pdf#page={}]]".into()) },
            deck: "Chapter {unit}".into(),
            ..Default::default()
        };
        let import = plan(&t, &m, &settings(), Vault::default(), None).unwrap();
        assert_eq!(import.cards(), 2, "{:?}", import.unreadable);
        let why: Vec<(usize, &str)> = import.unreadable.iter().map(|(l, w)| (*l, w.as_str())).collect();
        assert_eq!(why[0], (2, "no Term"));
        assert_eq!(why[1], (3, "no Chapter"));
        assert!(why[2].1.contains("no place it is taught"));
        // A deck name without {unit} when there are units is refused.
        let bad = Mapping { deck: "Bones".into(), ..m.clone() };
        assert!(plan(&t, &bad, &settings(), Vault::default(), None).is_err_and(|e| e.contains("{unit}")));
        let bad = Mapping { fields: vec![("id".into(), 0)], ..m };
        assert!(plan(&t, &bad, &settings(), Vault::default(), None).is_err_and(|e| e.contains("card's own key")));
    }

    #[test]
    fn a_pack_links_rows_sure_uncertain_or_not_at_all() {
        let pack = FakePack {
            entries: vec![
                ("femur", "e-femur", vec!["thigh bone", "a cut of meat"]),
                ("ulna", "e-ulna-1", vec!["forearm bone"]),
                ("ulna", "e-ulna-2", vec!["a town"]),
                ("tibia", "e-tibia", vec!["shin bone"]),
            ],
        };
        let t = read(
            "a.csv",
            "Term,Chapter,Gloss\nfemur,1,the thigh bone\nulna,1,forearm bone\ntibia,1,\nstapes,1,ear bone\nfemur,2,a cut of meat\n",
        )
        .unwrap();
        let m = Mapping {
            heading: 0,
            fields: vec![("term".into(), 0)],
            unit: Some(1),
            gloss: Some(2),
            deck: "Unit {unit}".into(),
            ..Default::default()
        };
        let s = Settings { pack: Some("fake".into()), requires: vec!["Bones".into()], ..settings() };
        let import = plan(&t, &m, &s, Vault::default(), Some(&pack)).unwrap();
        assert_eq!(import.links, Some(Links { sure: 2, uncertain: 2, none: 1, chosen: 0 }));
        let one = Deck::parse(&import.decks[0].path, &import.decks[0].text).unwrap();
        let femur = one.card("e-femur").expect("the entry's id");
        assert_eq!(femur.senses().iter().map(|s| s.gloss.as_str()).collect::<Vec<_>>(), ["thigh bone"]);
        assert_eq!(femur.field("reading"), Some("e-femur-reading"), "the pack fills an empty field");
        assert_eq!(femur.field("list_gloss"), Some("the thigh bone"));
        assert!(!femur.needs_sense());
        assert!(
            one.card("ulna").is_some_and(Card::needs_sense)
                && one.card("tibia").is_some_and(Card::needs_sense)
                && one.card("stapes").is_some_and(Card::needs_sense)
        );
        assert_eq!(import.pending.iter().map(|p| (p.id.as_str(), p.candidates.len())).collect::<Vec<_>>(), [("ulna", 2), ("tibia", 1)]);
        assert_eq!(one.pack.as_deref(), Some("fake"));
        // The second unit teaches the same entry in another sense: a reference adding it, placed.
        let two = Deck::parse(&import.decks[1].path, &import.decks[1].text).unwrap();
        assert_eq!(two.references.len(), 1);
        assert_eq!(two.references[0].id, "e-femur");
        assert!(two.references[0].field("senses").is_some_and(|s| s.contains("a cut of meat")));
        let report = import.report(true);
        assert!(
            report.contains("Links through the pack: 2 sure, 2 uncertain, 1 with no match.")
                && report.contains("Needs a sense (3): ulna, tibia, stapes"),
            "{report}"
        );
        // A choice made before is used again.
        let chosen = vec![crate::list::record::Choice {
            heading: "ulna".into(),
            gloss: Some("forearm bone".into()),
            entry: Some("e-ulna-1".into()),
            senses: vec!["0".into()],
            reason: "the bone".into(),
        }];
        let again = plan(&t, &m, &Settings { chosen, ..s }, Vault::default(), Some(&pack)).unwrap();
        let one = Deck::parse(&again.decks[0].path, &again.decks[0].text).unwrap();
        assert!(one.card("e-ulna-1").is_some_and(|c| !c.needs_sense()));
        assert_eq!(again.links.map(|l| (l.uncertain, l.chosen)), Some((1, 1)));
    }

    #[test]
    fn a_field_is_a_property_or_a_section_and_headings_inside_are_escaped() {
        let mut card = Card { id: "x".into(), heading: "x".into(), ..Default::default() };
        set_field(&mut card, "region", "skull");
        set_field(&mut card, "Long note", "## not a heading\nmore");
        assert_eq!(card.properties, [("region".to_owned(), "skull".to_owned())]);
        assert_eq!(card.fields, [("Long note".to_owned(), "\\## not a heading\nmore".to_owned())]);
        let deck = Deck::parse("d.md", &format!("---\ntype: memory-deck\n---\n\n{}", card.section())).unwrap();
        assert_eq!(deck.cards.len(), 1);
        assert_eq!(deck.cards[0].field("long note"), Some("\\## not a heading\nmore"));
    }
}
