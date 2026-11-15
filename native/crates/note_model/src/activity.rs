//! Recent notes and References: `ActivityIndex` (`src/activity/index.ts`)
//! and `extractTags` (`src/notes/tags.ts`).
//!
//! The index holds each note's dates, tags and reference targets (from
//! `noteReferences`), and a history of when each source note's reference
//! counts rose, so Recently referenced can sort by when a link was added.
//! Queries read no files and parse nothing; sorted lists are cached until
//! the next change.

use std::collections::{HashMap, HashSet};

use crate::collate::LOCALE;
use crate::frontmatter::{PropertyValue, inspect_frontmatter};
use crate::rename::{PageResolver, page_link};
use crate::tags::{clean_tag, inline_tags};

/// `activityPageSize`.
pub const PAGE_SIZE: usize = 25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityMode {
    #[default]
    Edited,
    Created,
    Popular,
    Referenced,
}

impl ActivityMode {
    pub fn value(self) -> &'static str {
        match self {
            ActivityMode::Edited => "edited",
            ActivityMode::Created => "created",
            ActivityMode::Popular => "popular",
            ActivityMode::Referenced => "referenced",
        }
    }

    /// The pane's mode from its kind and saved `mode` (`ActivityPane`).
    pub fn for_pane(references: bool, saved: Option<&str>) -> ActivityMode {
        match (references, saved) {
            (true, Some("referenced")) => ActivityMode::Referenced,
            (true, _) => ActivityMode::Popular,
            (false, Some("created")) => ActivityMode::Created,
            (false, _) => ActivityMode::Edited,
        }
    }

    pub fn references(self) -> bool {
        matches!(self, ActivityMode::Popular | ActivityMode::Referenced)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityFilter {
    #[default]
    All,
    Notes,
    Tags,
}

impl ActivityFilter {
    pub fn value(self) -> &'static str {
        match self {
            ActivityFilter::All => "all",
            ActivityFilter::Notes => "notes",
            ActivityFilter::Tags => "tags",
        }
    }

    pub fn from_value(value: Option<&str>) -> ActivityFilter {
        match value {
            Some("notes") => ActivityFilter::Notes,
            Some("tags") => ActivityFilter::Tags,
            _ => ActivityFilter::All,
        }
    }
}

/// `ActivityQuery`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActivityQuery {
    pub mode: ActivityMode,
    pub query: String,
    pub page: f64,
    pub filter: ActivityFilter,
}

/// `ActivityRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActivityRow {
    pub key: String,
    pub title: String,
    pub path: Option<String>,
    /// For a tag with no note: a note referencing it and its raw target, to
    /// open (and create) the page as a link from there would.
    pub from: Option<String>,
    pub target: Option<String>,
    pub tag: bool,
    pub count: usize,
    pub sources: usize,
    /// Milliseconds since 1970; 0 when unknown.
    pub date: f64,
    /// Whether `date` is the referring note's last edit rather than an
    /// observed addition (`None` when no date is known).
    pub date_estimated: Option<bool>,
}

/// `ActivityResults`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActivityResults {
    pub rows: Vec<ActivityRow>,
    pub total: usize,
    pub page: usize,
    pub pages: usize,
}

/// `ReferenceEvent`: a source note's references to one target, and when
/// their count last rose (0 when it predates the index).
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceEvent {
    pub target: String,
    pub count: usize,
    pub added: f64,
}

/// What the index needs of a note (`NoteInfo`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActivityNote {
    pub path: String,
    pub title: String,
    pub modified: f64,
    pub created: f64,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    /// Each reference's raw target, in order (`noteReferences`).
    pub references: Vec<String>,
}

fn valid_date(date: f64) -> f64 {
    if date.is_finite() && date > 0. { date } else { 0. }
}

/// Reference counts per target, in order of first appearance.
fn targets(note: &ActivityNote) -> Vec<(String, usize)> {
    let mut order: Vec<(String, usize)> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for target in &note.references {
        match at.get(target.as_str()) {
            Some(&i) => order[i].1 += 1,
            None => {
                at.insert(target, order.len());
                order.push((target.clone(), 1));
            }
        }
    }
    order
}

/// `ActivityIndex`.
#[derive(Clone, Debug, Default)]
pub struct ActivityIndex {
    pub history: HashMap<String, Vec<ReferenceEvent>>,
    notes: HashMap<String, ActivityNote>,
    root: String,
    folders: Vec<String>,
    link_paths: Vec<String>,
    cached: Option<Vec<ActivityRow>>,
    sorted: HashMap<ActivityMode, Vec<ActivityRow>>,
    /// Paths whose history changed since [`ActivityIndex::take_changed`].
    changed: HashSet<String>,
}

impl ActivityIndex {
    pub fn new() -> ActivityIndex {
        ActivityIndex::default()
    }

    /// Restores saved history (the knowledge cache's `reference_activity`).
    pub fn restore(&mut self, history: HashMap<String, Vec<ReferenceEvent>>) {
        self.history = history;
    }

    /// `catalog(vault, initial)`: the vault's notes, folders and files. On
    /// the first catalog, references already present aren't new activity.
    pub fn catalog(
        &mut self,
        root: &str,
        notes: Vec<ActivityNote>,
        folders: Vec<String>,
        link_paths: Vec<String>,
        initial: bool,
        now: f64,
    ) {
        self.root = root.to_owned();
        self.folders = folders;
        self.link_paths = link_paths;
        let present: HashSet<&str> = notes.iter().map(|n| n.path.as_str()).collect();
        let gone: Vec<String> = self.history.keys().filter(|p| !present.contains(p.as_str())).cloned().collect();
        for path in gone {
            self.remove(&path);
        }
        self.notes.retain(|path, _| present.contains(path.as_str()));
        for note in notes {
            let baseline = initial && !self.history.contains_key(&note.path);
            self.update(note, baseline, now);
        }
        self.invalidate();
    }

    /// The vault's folders and files changed (the resolver's occupied names).
    pub fn set_files(&mut self, root: &str, folders: Vec<String>, link_paths: Vec<String>) {
        if self.root != root || self.folders != folders || self.link_paths != link_paths {
            self.root = root.to_owned();
            self.folders = folders;
            self.link_paths = link_paths;
            self.invalidate();
        }
    }

    /// `update(note, baseline, now)`.
    pub fn update(&mut self, note: ActivityNote, baseline: bool, now: f64) {
        let old: HashMap<&str, &ReferenceEvent> =
            self.history.get(&note.path).map(|events| events.iter().map(|e| (e.target.as_str(), e)).collect()).unwrap_or_default();
        let events: Vec<ReferenceEvent> = targets(&note)
            .into_iter()
            .map(|(target, count)| {
                let previous = old.get(target.as_str());
                let added = if count > previous.map_or(0, |p| p.count) {
                    if baseline { 0. } else { now }
                } else {
                    previous.map_or(0., |p| p.added)
                };
                ReferenceEvent { target, count, added }
            })
            .collect();
        if self.history.get(&note.path) != Some(&events) {
            self.history.insert(note.path.clone(), events);
            self.changed.insert(note.path.clone());
        }
        self.notes.insert(note.path.clone(), note);
        self.invalidate();
    }

    /// `rename(from, to, notes)`: link spelling rewritten by a rename is not
    /// new activity; `notes` are the renamed note and rewritten sources.
    pub fn rename(&mut self, from: &str, to: &str, notes: Vec<ActivityNote>) {
        for note in notes {
            let previous_path = if note.path == to { from.to_owned() } else { note.path.clone() };
            let before = self.notes.get(&previous_path).cloned();
            let old: HashMap<String, f64> = self
                .history
                .get(&previous_path)
                .map(|events| events.iter().map(|e| (e.target.clone(), e.added)).collect())
                .unwrap_or_default();
            let mut dates: HashMap<String, f64> = HashMap::new();
            for (index, target) in note.references.iter().enumerate() {
                let previous = before.as_ref().and_then(|b| b.references.get(index));
                let date = old.get(target).copied().unwrap_or_else(|| previous.and_then(|p| old.get(p).copied()).unwrap_or(0.));
                let entry = dates.entry(target.clone()).or_insert(0.);
                *entry = entry.max(date);
            }
            let events = targets(&note)
                .into_iter()
                .map(|(target, count)| ReferenceEvent { added: dates.get(&target).copied().unwrap_or(0.), target, count })
                .collect();
            self.history.insert(note.path.clone(), events);
            self.changed.insert(note.path.clone());
            self.notes.insert(note.path.clone(), note);
        }
        if from != to {
            self.remove(from);
        }
        self.invalidate();
    }

    pub fn remove(&mut self, path: &str) {
        self.notes.remove(path);
        if self.history.remove(path).is_some() {
            self.changed.insert(path.to_owned());
        }
        self.invalidate();
    }

    pub fn contains(&self, path: &str) -> bool {
        self.notes.contains_key(path)
    }

    /// Each note as indexed, and the vault's folders and files (the vault
    /// graph's catalog, `crate::graph::GraphCatalog`).
    pub fn catalog_parts(&self) -> (impl Iterator<Item = &ActivityNote>, &[String], &[String]) {
        (self.notes.values(), &self.folders, &self.link_paths)
    }

    /// Paths whose history changed, to save (removed ones have none).
    pub fn take_changed(&mut self) -> HashSet<String> {
        std::mem::take(&mut self.changed)
    }

    fn invalidate(&mut self) {
        self.cached = None;
        self.sorted.clear();
    }

    fn references(&mut self, resolver: Option<&PageResolver>) -> &[ActivityRow] {
        if self.cached.is_none() {
            self.cached = Some(self.build_references(resolver));
        }
        self.cached.as_deref().unwrap_or_default()
    }

    /// The vault's resolution changed (a caller passing its own resolver
    /// to [`ActivityIndex::query_resolved`]): rows are built again.
    pub fn resolution_changed(&mut self) {
        self.invalidate();
    }

    fn build_references(&self, resolver: Option<&PageResolver>) -> Vec<ActivityRow> {
        let built;
        let resolver = match resolver {
            Some(resolver) => resolver,
            None => {
                let catalog: Vec<(String, Vec<String>)> = self.notes.values().map(|n| (n.path.clone(), n.aliases.clone())).collect();
                built = PageResolver::new(&self.root, &catalog, &self.folders, &self.link_paths);
                &built
            }
        };
        let mut tagged: HashSet<String> = HashSet::new();
        let mut missing_tags: HashMap<String, String> = HashMap::new();
        let mut paths: Vec<&String> = self.notes.keys().collect();
        paths.sort();
        for path in &paths {
            let note = &self.notes[*path];
            for tag in &note.tags {
                let target = page_link(tag);
                match resolver.resolve_state(&note.path, &target) {
                    Some(Some(found)) => {
                        tagged.insert(found);
                    }
                    Some(None) => {}
                    None => {
                        missing_tags.insert(target.to_lowercase(), tag.clone());
                    }
                }
            }
        }
        let mut rows: Vec<ActivityRow> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for path in &paths {
            let source = &self.notes[*path];
            let mut seen: HashSet<String> = HashSet::new();
            for event in self.history.get(&source.path).map(Vec::as_slice).unwrap_or_default() {
                let resolved = resolver.resolve_state(&source.path, &event.target);
                let tag_name = missing_tags.get(&event.target.to_lowercase());
                let found = resolved.clone().flatten();
                if found.as_deref() == Some(source.path.as_str()) {
                    continue;
                }
                if found.is_none() && (tag_name.is_none() || matches!(resolved, Some(None))) {
                    continue;
                }
                let key = match &found {
                    Some(path) => path.clone(),
                    None => format!("tag:{}", tag_name.unwrap().to_lowercase()),
                };
                let at = *index.entry(key.clone()).or_insert_with(|| {
                    rows.push(ActivityRow {
                        key: key.clone(),
                        path: found.clone(),
                        title: match &found {
                            Some(path) => self.notes.get(path).map(|n| n.title.clone()).unwrap_or_default(),
                            None => tag_name.unwrap().clone(),
                        },
                        from: Some(source.path.clone()),
                        target: Some(event.target.clone()),
                        tag: found.as_ref().is_none_or(|p| tagged.contains(p)),
                        count: 0,
                        sources: 0,
                        date: 0.,
                        date_estimated: None,
                    });
                    rows.len() - 1
                });
                let row = &mut rows[at];
                row.count += event.count;
                let recorded = valid_date(event.added);
                let date = if recorded > 0. { recorded } else { valid_date(source.modified) };
                if date > row.date || (date > 0. && date == row.date && recorded > 0.) {
                    row.date = date;
                    row.date_estimated = Some(recorded <= 0.);
                }
                if seen.insert(key) {
                    row.sources += 1;
                }
            }
        }
        rows
    }

    /// `query(options)`: one page of the mode's list, filtered first.
    pub fn query(&mut self, options: &ActivityQuery) -> ActivityResults {
        self.query_resolved(options, None)
    }

    /// [`ActivityIndex::query`] resolving with `resolver`, the vault's
    /// (`pageResolver(snapshot)`, the same notes, folders and files), instead
    /// of one built from the notes it holds.
    pub fn query_resolved(&mut self, options: &ActivityQuery, resolver: Option<&PageResolver>) -> ActivityResults {
        if !self.sorted.contains_key(&options.mode) {
            let mut sorted: Vec<ActivityRow> = if options.mode.references() {
                self.references(resolver).to_vec()
            } else {
                self.notes
                    .values()
                    .map(|note| ActivityRow {
                        key: note.path.clone(),
                        path: Some(note.path.clone()),
                        title: note.title.clone(),
                        from: None,
                        target: None,
                        tag: false,
                        count: 0,
                        sources: 0,
                        date: valid_date(if options.mode == ActivityMode::Created { note.created } else { note.modified }),
                        date_estimated: None,
                    })
                    .collect()
            };
            let popular = options.mode == ActivityMode::Popular;
            sorted.sort_by(|a, b| {
                let first = if popular { b.count.cmp(&a.count) } else { b.date.total_cmp(&a.date) };
                first.then_with(|| LOCALE.compare(&a.title, &b.title)).then_with(|| LOCALE.compare(&a.key, &b.key))
            });
            self.sorted.insert(options.mode, sorted);
        }
        let sorted = &self.sorted[&options.mode];
        let query = crate::text::js_trim(&options.query).to_lowercase();
        let rows: Vec<&ActivityRow> = sorted
            .iter()
            .filter(|row| {
                query.is_empty() || format!("{} {}", row.title, row.path.as_deref().unwrap_or("")).to_lowercase().contains(&query)
            })
            .filter(|row| match options.filter {
                ActivityFilter::All => true,
                ActivityFilter::Tags => row.tag,
                ActivityFilter::Notes => row.path.is_some(),
            })
            .collect();
        let pages = rows.len().div_ceil(PAGE_SIZE).max(1);
        let requested = if options.page.is_finite() { options.page.floor() } else { 0. };
        let page = requested.clamp(0., (pages - 1) as f64) as usize;
        let total = rows.len();
        ActivityResults { rows: rows.into_iter().skip(page * PAGE_SIZE).take(PAGE_SIZE).cloned().collect(), total, page, pages }
    }
}

/// `extractTags(content)`: the header's `tags` and the inline tags, each
/// once ignoring case, first spelling kept.
pub fn extract_tags(content: &str) -> Vec<String> {
    if !content.contains('#') && !content.lines().any(|line| line.starts_with("tags:")) {
        return Vec::new();
    }
    let mut order: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut add = |value: &str| {
        if let Some(tag) = clean_tag(value)
            && seen.insert(tag.to_lowercase())
        {
            order.push(tag);
        }
    };
    let header = inspect_frontmatter(content);
    if header.is_valid()
        && let Some(property) = header.properties().iter().find(|p| p.name == "tags")
    {
        match &property.value {
            PropertyValue::List(items) => items.iter().for_each(|item| add(item)),
            PropertyValue::Text(text) => add(text),
            _ => {}
        }
    }
    if content.contains('#') {
        for tag in inline_tags(content, &markdown::parse(content)) {
            add(&tag.name);
        }
    }
    order
}

/// A note's activity entry from its content (its knowledge text).
pub fn activity_note(path: &str, title: &str, content: &str, modified: f64, created: f64) -> ActivityNote {
    ActivityNote {
        path: path.to_owned(),
        title: title.to_owned(),
        modified,
        created,
        aliases: crate::rename::page_aliases(content),
        tags: extract_tags(content),
        references: crate::references::note_references(content).into_iter().map(|r| r.target).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(path: &str, content: &str, modified: f64, created: f64) -> ActivityNote {
        activity_note(path, path.trim_end_matches(".md"), content, modified, created)
    }

    fn query(mode: ActivityMode) -> ActivityQuery {
        ActivityQuery { mode, ..Default::default() }
    }

    fn catalog(index: &mut ActivityIndex, notes: Vec<ActivityNote>) {
        index.catalog("/vault", notes, Vec::new(), Vec::new(), true, 1.);
    }

    #[test]
    fn sorts_creation_and_modification_filters_before_pagination_and_clamps_pages() {
        let mut index = ActivityIndex::new();
        catalog(&mut index, (0..57).map(|i| note(&format!("note-{i}.md"), "", (i + 1) as f64, (100 - i) as f64)).collect());
        assert_eq!(index.query(&query(ActivityMode::Edited)).rows[0].path.as_deref(), Some("note-56.md"));
        assert_eq!(index.query(&query(ActivityMode::Created)).rows[0].path.as_deref(), Some("note-0.md"));
        assert_eq!(index.query(&ActivityQuery { page: 2., ..query(ActivityMode::Edited) }).rows.len(), 7);
        let clamped = index.query(&ActivityQuery { page: 99., ..query(ActivityMode::Edited) });
        assert_eq!((clamped.page, clamped.pages, clamped.total), (2, 3, 57));
        let one = index.query(&ActivityQuery { page: 99., query: "note-56".into(), ..query(ActivityMode::Edited) });
        assert_eq!((one.page, one.pages, one.total), (0, 1, 1));
        let none = index.query(&ActivityQuery { page: -1., query: "none".into(), ..query(ActivityMode::Edited) });
        assert_eq!((none.page, none.pages, none.total), (0, 1, 0));
    }

    #[test]
    fn combines_aliases_tags_yaml_links_and_notes_excluding_self_code_and_urls() {
        let mut index = ActivityIndex::new();
        let mut target = note("Topic.md", "[[Topic]]", 10., 5.);
        target.aliases = vec!["Alias".into()];
        catalog(
            &mut index,
            vec![
                target,
                note(
                    "a.md",
                    "---\nrelated: \"[[Topic]]\"\n---\n[[Alias]]\n\n#Topic\n\n#Missing\n\n`[[Topic]]`\nhttps://example.com",
                    10.,
                    5.,
                ),
                note("b.md", "[[Topic]]\n\n[[Missing]]", 10., 5.),
            ],
        );
        let result = index.query(&query(ActivityMode::Popular));
        let rows: Vec<(String, usize, usize, bool)> = result.rows.iter().map(|r| (r.title.clone(), r.count, r.sources, r.tag)).collect();
        assert_eq!(rows, [("Topic".into(), 4, 2, true), ("Missing".into(), 2, 2, true)]);
        assert_eq!(index.query(&ActivityQuery { filter: ActivityFilter::Notes, ..query(ActivityMode::Popular) }).total, 1);
        assert_eq!(index.query(&ActivityQuery { filter: ActivityFilter::Tags, ..query(ActivityMode::Popular) }).total, 2);
    }

    #[test]
    fn tracks_additions_without_promoting_unchanged_links_then_drops_removed_refs() {
        let mut index = ActivityIndex::new();
        catalog(&mut index, vec![note("Topic.md", "", 10., 5.), note("a.md", "[[Topic]]", 10., 5.)]);
        let first = &index.query(&query(ActivityMode::Referenced)).rows[0];
        assert_eq!((first.date, first.date_estimated), (10., Some(true)));
        index.update(note("a.md", "Prose edit [[Topic]]", 10., 5.), false, 100.);
        let row = &index.query(&query(ActivityMode::Referenced)).rows[0];
        assert_eq!((row.date, row.date_estimated), (10., Some(true)));
        index.update(note("a.md", "[[Topic]]\n\n[[Topic]]", 10., 5.), false, 200.);
        let row = &index.query(&query(ActivityMode::Referenced)).rows[0];
        assert_eq!((row.count, row.date), (2, 200.));
        index.update(note("a.md", "", 10., 5.), false, 300.);
        assert_eq!(index.query(&query(ActivityMode::Referenced)).total, 0);
        index.update(note("a.md", "[[Topic]]", 10., 5.), false, 400.);
        assert_eq!(index.query(&query(ActivityMode::Referenced)).rows[0].date, 400.);
    }

    #[test]
    fn preserves_activity_through_renames_and_source_deletion() {
        let mut index = ActivityIndex::new();
        catalog(&mut index, vec![note("Topic.md", "", 10., 5.), note("a.md", "", 10., 5.)]);
        index.update(note("a.md", "[[Topic]]", 10., 5.), false, 200.);
        index.rename("Topic.md", "Renamed.md", vec![note("Renamed.md", "", 10., 5.), note("a.md", "[[Renamed]]", 10., 5.)]);
        let row = &index.query(&query(ActivityMode::Referenced)).rows[0];
        assert_eq!((row.path.as_deref(), row.date, row.count), (Some("Renamed.md"), 200., 1));
        index.remove("a.md");
        assert_eq!(index.query(&query(ActivityMode::Popular)).total, 0);
    }

    #[test]
    fn orders_recorded_and_estimated_references_with_unknown_dates_last() {
        let mut index = ActivityIndex::new();
        catalog(
            &mut index,
            vec![
                note("A unknown.md", "", 10., 5.),
                note("B estimated.md", "", 10., 5.),
                note("Z observed.md", "", 10., 5.),
                note("old.md", "[[A unknown]]", 0., 5.),
                note("recent.md", "[[B estimated]]", 100., 5.),
                note("new.md", "", 10., 5.),
            ],
        );
        index.update(note("new.md", "[[Z observed]]", 300., 5.), false, 200.);
        let rows: Vec<(Option<String>, f64, Option<bool>)> =
            index.query(&query(ActivityMode::Referenced)).rows.into_iter().map(|r| (r.path, r.date, r.date_estimated)).collect();
        assert_eq!(
            rows,
            [
                (Some("Z observed.md".into()), 200., Some(false)),
                (Some("B estimated.md".into()), 100., Some(true)),
                (Some("A unknown.md".into()), 0., None)
            ]
        );
        assert_eq!(index.history["recent.md"][0].added, 0.);
        index.update(note("recent.md", "Edited prose [[B estimated]]", 400., 5.), false, 500.);
        let row = &index.query(&query(ActivityMode::Referenced)).rows[0];
        assert_eq!((row.path.as_deref(), row.date, row.date_estimated), (Some("B estimated.md"), 400., Some(true)));
    }

    #[test]
    fn extracts_header_and_inline_tags_once() {
        assert_eq!(extract_tags("---\ntags: [One, two]\n---\nText #Two #three"), ["One", "two", "three"]);
        assert!(extract_tags("No tags here").is_empty());
        assert_eq!(ActivityMode::for_pane(true, Some("referenced")), ActivityMode::Referenced);
        assert_eq!(ActivityMode::for_pane(false, Some("popular")), ActivityMode::Edited);
    }
}
