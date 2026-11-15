//! Linked mentions: who links to a note, in what order, and how a passage
//! looks.
//!
//! - [`MentionIndex`]: `src/notes/mentions.ts`. Each source note's
//!   references are resolved once per revision; only the destination lists
//!   a change touches are rebuilt.
//! - [`SortOrder`] and [`sort_mention_groups`]: `sortOptions`
//!   (`src/explorer/model.ts`) and `src/notes/mention-sort.ts`.
//! - [`preview_runs`]: what `MentionPreview` (`src/components/LinkedMentions.tsx`)
//!   renders from a preview: react-markdown with remark-gfm, `wikiLinks`
//!   (`src/components/MarkdownView.tsx`) and `remarkMentionHighlights`
//!   (`src/notes/remark-mention-highlights.ts`), keeping only `mark`, `em`,
//!   `strong`, `del`, `code`, `a`, `br` and `img` (links and images as
//!   their text), raw HTML skipped.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use markdown::NodeKind;
use regex::Regex;

use crate::collate::{LOCALE, NAMES};
use crate::references::{MentionExcerpt, MentionRange, NoteReference, decode_string};

/// `MentionGroup`: one source note's mentions of a target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionGroup {
    pub path: String,
    pub title: String,
    pub mentions: Vec<MentionExcerpt>,
}

/// A note as the index reads it: its path, title, a revision key (content
/// hash) and its references (shared with the vault index's record, so the
/// index keeps no copy of them).
#[derive(Clone, Copy)]
pub struct SourceNote<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub revision: u64,
    pub references: &'a Arc<Vec<NoteReference>>,
}

struct Source {
    revision: u64,
    title: String,
    targets: HashSet<String>,
    references: Arc<Vec<NoteReference>>,
}

/// `MentionIndex`: incoming mentions by destination path.
///
/// Each destination keeps, per source, the indices of the source's
/// references that resolve to it; a destination's groups are built when
/// first asked for and kept until a change touches it. (Until October 18,
/// 2026 every destination's groups were built at once, and each excerpt
/// was copied twice: three copies of every reference in the vault.)
#[derive(Default)]
pub struct MentionIndex {
    sources: HashMap<String, Source>,
    incoming: HashMap<String, HashMap<String, Vec<u32>>>,
    resolver: Option<u64>,
    snapshot: std::sync::Mutex<HashMap<String, Arc<Vec<MentionGroup>>>>,
}

impl MentionIndex {
    pub fn new() -> MentionIndex {
        MentionIndex::default()
    }

    /// `update(notes, resolve)`: replaces only changed sources and the
    /// destination lists they touch; unrelated lists keep their `Arc`.
    /// `resolver` identifies `resolve` (the catalog's generation): a new
    /// one re-resolves every source. Returns the touched destinations.
    pub fn update<'a>(
        &mut self,
        notes: &[SourceNote<'a>],
        resolve: &dyn Fn(&str, &str) -> Option<String>,
        resolver: u64,
    ) -> HashSet<String> {
        let rebuild = self.resolver != Some(resolver);
        self.resolver = Some(resolver);
        let mut touched = HashSet::new();
        let present: HashSet<&str> = notes.iter().map(|note| note.path).collect();
        let absent: Vec<String> = self.sources.keys().filter(|path| !present.contains(path.as_str())).cloned().collect();
        for path in absent {
            self.remove(&path, &mut touched);
        }
        for note in notes {
            if !rebuild
                && let Some(old) = self.sources.get(note.path)
                && old.revision == note.revision
                && old.title == note.title
            {
                continue;
            }
            self.remove(note.path, &mut touched);
            let mut targets: HashMap<String, Vec<u32>> = HashMap::new();
            for (index, reference) in note.references.iter().enumerate() {
                let Some(target) = resolve(note.path, &reference.target) else { continue };
                if target == note.path {
                    continue;
                }
                targets.entry(target).or_default().push(index as u32);
            }
            let mut names = HashSet::new();
            for (target, mentions) in targets {
                self.incoming.entry(target.clone()).or_default().insert(note.path.to_owned(), mentions);
                touched.insert(target.clone());
                names.insert(target);
            }
            self.sources.insert(
                note.path.to_owned(),
                Source { revision: note.revision, title: note.title.to_owned(), targets: names, references: note.references.clone() },
            );
        }
        let snapshot = self.snapshot.get_mut().unwrap();
        for target in &touched {
            snapshot.remove(target);
            if self.incoming.get(target).is_some_and(HashMap::is_empty) {
                self.incoming.remove(target);
            }
        }
        touched
    }

    /// The incremental form of [`MentionIndex::update`], for a vault index
    /// that knows what changed: `removed` sources go, and `changed` ones
    /// (edited, or whose links may resolve differently now) are resolved
    /// again; every other source is left as it is. `resolver` identifies
    /// `resolve` as in `update`. Returns the touched destinations.
    pub fn apply<'a>(
        &mut self,
        changed: &[SourceNote<'a>],
        removed: &[&str],
        resolve: &dyn Fn(&str, &str) -> Option<String>,
        resolver: u64,
    ) -> HashSet<String> {
        self.resolver = Some(resolver);
        let mut touched = HashSet::new();
        for path in removed {
            self.remove(path, &mut touched);
        }
        for note in changed {
            self.remove(note.path, &mut touched);
            let mut targets: HashMap<String, Vec<u32>> = HashMap::new();
            for (index, reference) in note.references.iter().enumerate() {
                let Some(target) = resolve(note.path, &reference.target) else { continue };
                if target == note.path {
                    continue;
                }
                targets.entry(target).or_default().push(index as u32);
            }
            let mut names = HashSet::new();
            for (target, mentions) in targets {
                self.incoming.entry(target.clone()).or_default().insert(note.path.to_owned(), mentions);
                touched.insert(target.clone());
                names.insert(target);
            }
            self.sources.insert(
                note.path.to_owned(),
                Source { revision: note.revision, title: note.title.to_owned(), targets: names, references: note.references.clone() },
            );
        }
        let snapshot = self.snapshot.get_mut().unwrap();
        for target in &touched {
            snapshot.remove(target);
            if self.incoming.get(target).is_some_and(HashMap::is_empty) {
                self.incoming.remove(target);
            }
        }
        touched
    }

    fn remove(&mut self, path: &str, touched: &mut HashSet<String>) {
        if let Some(source) = self.sources.remove(path) {
            for target in source.targets {
                if let Some(groups) = self.incoming.get_mut(&target) {
                    groups.remove(path);
                }
                touched.insert(target);
            }
        }
    }

    /// The mentions of `target`, by source path.
    pub fn get(&self, target: &str) -> Option<Arc<Vec<MentionGroup>>> {
        let mut snapshot = self.snapshot.lock().unwrap();
        if let Some(groups) = snapshot.get(target) {
            return Some(groups.clone());
        }
        let incoming = self.incoming.get(target).filter(|groups| !groups.is_empty())?;
        let mut groups: Vec<MentionGroup> = incoming
            .iter()
            .filter_map(|(path, indices)| {
                let source = self.sources.get(path)?;
                let mentions = indices.iter().filter_map(|&i| source.references.get(i as usize)).map(|r| r.excerpt.clone()).collect();
                Some(MentionGroup { path: path.clone(), title: source.title.clone(), mentions })
            })
            .collect();
        groups.sort_by(|a, b| LOCALE.compare(&a.path, &b.path));
        let groups = Arc::new(groups);
        snapshot.insert(target.to_owned(), groups.clone());
        Some(groups)
    }

    pub fn has(&self, target: &str) -> bool {
        self.incoming.get(target).is_some_and(|groups| !groups.is_empty())
    }
}

// ---------------------------------------------------------------------------
// Sorting (`mention-sort.ts`).

/// `SortOrder`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortOrder {
    NameAsc,
    NameDesc,
    ModifiedDesc,
    ModifiedAsc,
    CreatedDesc,
    CreatedAsc,
}

/// `sortOptions`: each order and its menu label.
pub const SORT_OPTIONS: [(SortOrder, &str); 6] = [
    (SortOrder::NameAsc, "File name (A to Z)"),
    (SortOrder::NameDesc, "File name (Z to A)"),
    (SortOrder::ModifiedDesc, "Modified time (new to old)"),
    (SortOrder::ModifiedAsc, "Modified time (old to new)"),
    (SortOrder::CreatedDesc, "Created time (new to old)"),
    (SortOrder::CreatedAsc, "Created time (old to new)"),
];

impl SortOrder {
    /// The saved value (`'modified-desc'`, …).
    pub fn value(self) -> &'static str {
        match self {
            SortOrder::NameAsc => "name-asc",
            SortOrder::NameDesc => "name-desc",
            SortOrder::ModifiedDesc => "modified-desc",
            SortOrder::ModifiedAsc => "modified-asc",
            SortOrder::CreatedDesc => "created-desc",
            SortOrder::CreatedAsc => "created-asc",
        }
    }

    pub fn label(self) -> &'static str {
        SORT_OPTIONS.iter().find(|(order, _)| *order == self).map_or("", |(_, label)| label)
    }
}

/// `mentionSortOrder(value)`: a saved order, or most recently modified first.
pub fn mention_sort_order(value: Option<&str>) -> SortOrder {
    SORT_OPTIONS.iter().map(|(order, _)| *order).find(|order| Some(order.value()) == value).unwrap_or(SortOrder::ModifiedDesc)
}

/// A source note's timestamps (milliseconds), where known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoteDates {
    pub modified: Option<f64>,
    pub created: Option<f64>,
}

/// `sortMentionGroups(groups, notes, order)`: source files only (each
/// group's mentions keep document order). Names compare naturally, ties by
/// path; unknown timestamps sort last. Returns the groups' new order.
pub fn sort_mention_groups(groups: &[MentionGroup], dates: &HashMap<String, NoteDates>, order: SortOrder) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..groups.len()).collect();
    let by_name = |a: &MentionGroup, b: &MentionGroup| NAMES.compare(&a.title, &b.title).then_with(|| LOCALE.compare(&a.path, &b.path));
    indices.sort_by(|&i, &j| {
        let (a, b) = (&groups[i], &groups[j]);
        match order {
            SortOrder::NameAsc => return by_name(a, b),
            SortOrder::NameDesc => return by_name(a, b).reverse(),
            _ => {}
        }
        let modified = matches!(order, SortOrder::ModifiedAsc | SortOrder::ModifiedDesc);
        let date = |group: &MentionGroup| {
            dates.get(&group.path).and_then(|d| if modified { d.modified } else { d.created }).filter(|d| d.is_finite())
        };
        match (date(a), date(b)) {
            (Some(left), Some(right)) => {
                let ascending = matches!(order, SortOrder::ModifiedAsc | SortOrder::CreatedAsc);
                let by_date = left.partial_cmp(&right).unwrap_or(Ordering::Equal);
                (if ascending { by_date } else { by_date.reverse() }).then_with(|| by_name(a, b))
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => by_name(a, b),
        }
    });
    indices
}

// ---------------------------------------------------------------------------
// The preview's rendering.

/// A styled piece of a rendered preview.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewRun {
    pub text: String,
    pub em: bool,
    pub strong: bool,
    pub del: bool,
    pub code: bool,
    /// A link's or image's text (`.mention-link`).
    pub link: bool,
    /// A highlighted match (`.mention-match`).
    pub mark: bool,
}

#[derive(Clone, Copy, Default)]
struct Style {
    em: bool,
    strong: bool,
    del: bool,
    code: bool,
    link: bool,
    mark: bool,
}

struct Runs(Vec<PreviewRun>);

impl Runs {
    fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.0.last_mut()
            && (last.em, last.strong, last.del, last.code, last.link, last.mark)
                == (style.em, style.strong, style.del, style.code, style.link, style.mark)
        {
            last.text.push_str(text);
            return;
        }
        self.0.push(PreviewRun {
            text: text.to_owned(),
            em: style.em,
            strong: style.strong,
            del: style.del,
            code: style.code,
            link: style.link,
            mark: style.mark,
        });
    }
}

/// `/\\[!-/:-@\[-`{-~]|&(?:#(?:[xX][\da-fA-F]+|\d+)|[a-zA-Z][a-zA-Z\d]+);|[\s\S]/g`:
/// the units a highlight covers or not (an escape or reference is one).
fn tokens(raw: &str) -> Vec<(usize, usize)> {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\[!-/:-@\[-`{-~]|&(?:#(?:[xX][\da-fA-F]+|\d+)|[a-zA-Z][a-zA-Z\d]+);|(?s:.)").expect("token"));
    TOKEN.find_iter(raw).map(|m| (m.start(), m.end())).collect()
}

/// mdast's value for a text node's raw source: references decoded, the
/// whitespace around soft line breaks dropped.
fn text_value(raw: &str) -> String {
    let decoded = decode_string(raw);
    if !decoded.contains('\n') {
        return decoded.into_owned();
    }
    static AROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]*\n(?:[ \t]*>)*[ \t]*").expect("around"));
    AROUND.replace_all(&decoded, "\n").into_owned()
}

/// `preview_runs(preview, highlights)`: the preview as `MentionPreview`
/// shows it. Blocks are unwrapped to their text, with the line feeds
/// mdast-util-to-hast puts between elements (`wrap`), which
/// `.mention-snippet`'s `white-space: pre-wrap` shows.
pub fn preview_runs(preview: &str, highlights: &[MentionRange]) -> Vec<PreviewRun> {
    let tags: HashSet<usize> = crate::tags::inline_tags(preview, &markdown::parse(preview)).into_iter().map(|t| t.from).collect();
    // remark-gfm: GFM, with the preview's own definitions.
    let (tree, _) = crate::references::micromark_tree(preview, true);
    let overlaps = |from: usize, to: usize| highlights.iter().any(|r| r.from < to && r.to > from);
    let covered = |from: usize, to: usize| highlights.iter().any(|r| r.from <= from && r.to >= to);
    let ctx = Inline { preview, tree: &tree, tags: &tags, overlaps: &overlaps, covered: &covered };
    let parts: Vec<Runs> = ctx.children(0).into_iter().filter_map(|child| ctx.block(child)).collect();
    wrap(parts, false).0
}

/// mdast-util-to-hast's `wrap`: line feeds between the parts, and around
/// them when `loose`.
fn wrap(parts: Vec<Runs>, loose: bool) -> Runs {
    let mut out = Runs(Vec::new());
    let any = !parts.is_empty();
    if loose {
        out.push("\n", Style::default());
    }
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            out.push("\n", Style::default());
        }
        out.append(part);
    }
    if loose && any {
        out.push("\n", Style::default());
    }
    out
}

impl Runs {
    fn append(&mut self, other: Runs) {
        for run in other.0 {
            let style = Style { em: run.em, strong: run.strong, del: run.del, code: run.code, link: run.link, mark: run.mark };
            self.push(&run.text, style);
        }
    }

    /// mdast's text starts after a heading's `# ` and ends before trailing spaces.
    fn trimmed(mut self) -> Runs {
        if let Some(run) = self.0.first_mut() {
            run.text = run.text.trim_start_matches(crate::text::is_js_space).to_owned();
        }
        if let Some(run) = self.0.last_mut() {
            run.text = run.text.trim_end_matches(crate::text::is_js_space).to_owned();
        }
        self.0.retain(|run| !run.text.is_empty());
        self
    }
}

/// A piece of inline content: a text node's source, or a node.
enum Item {
    Text(usize, usize),
    Node(usize),
}

struct Inline<'a> {
    preview: &'a str,
    tree: &'a markdown::Tree,
    tags: &'a HashSet<usize>,
    overlaps: &'a dyn Fn(usize, usize) -> bool,
    covered: &'a dyn Fn(usize, usize) -> bool,
}

impl Inline<'_> {
    /// The direct children of the node at `index`.
    fn children(&self, index: usize) -> Vec<usize> {
        let raw = self.tree.raw();
        let mut out = Vec::new();
        let mut at = index + 1;
        while at < raw[index].end as usize {
            out.push(at);
            at = raw[at].end as usize;
        }
        out
    }

    /// A block's rendering; `None` for what renders nothing at all (a
    /// definition), an empty part for what leaves only its slot (raw HTML,
    /// skipped; a rule, unwrapped).
    fn block(&self, index: usize) -> Option<Runs> {
        let raw = self.tree.raw();
        let node = raw[index];
        let empty = || Runs(Vec::new());
        Some(match node.kind {
            NodeKind::LinkReference | NodeKind::QuoteMark | NodeKind::ListMark => return None,
            NodeKind::HTMLBlock | NodeKind::CommentBlock | NodeKind::ProcessingInstructionBlock | NodeKind::HorizontalRule => empty(),
            NodeKind::Blockquote => wrap(self.children(index).into_iter().filter_map(|c| self.block(c)).collect(), true),
            NodeKind::BulletList | NodeKind::OrderedList => self.list(index),
            NodeKind::FencedCode | NodeKind::CodeBlock => {
                let mut code = String::new();
                let mut last: Option<usize> = None;
                for child in &raw[index + 1..node.end as usize] {
                    if child.kind == NodeKind::CodeText {
                        if last.is_some_and(|end| end < child.from as usize) {
                            code.push('\n');
                        }
                        code.push_str(&self.preview[child.from as usize..child.to as usize]);
                        last = Some(child.to as usize);
                    }
                }
                if !code.is_empty() {
                    code.push('\n');
                }
                let mut runs = empty();
                runs.push(&code, Style { code: true, ..Style::default() });
                runs
            }
            NodeKind::Table => self.table(index),
            NodeKind::MathBlock => {
                let mut runs = empty();
                self.text(node.from as usize, node.to as usize, Style::default(), &mut runs);
                runs.trimmed()
            }
            _ => self.inline_block(index),
        })
    }

    /// A paragraph's or heading's inline content (a task's after its
    /// checkbox, which is dropped, and the space after it).
    fn inline_block(&self, index: usize) -> Runs {
        let mut runs = Runs(Vec::new());
        self.render_block(index, &mut runs);
        if self.tree.raw()[index].kind == NodeKind::Task && !runs.0.is_empty() {
            let mut spaced = Runs(Vec::new());
            spaced.push(" ", Style::default());
            spaced.append(runs);
            runs = spaced;
        }
        runs
    }

    /// `list` and `listItem`: items wrapped loosely; a tight item's first
    /// paragraph sits right after its marker, other children on new lines.
    fn list(&self, index: usize) -> Runs {
        let raw = self.tree.raw();
        let items: Vec<usize> = self.children(index).into_iter().filter(|&c| raw[c].kind == NodeKind::ListItem).collect();
        let blank = |from: usize, to: usize| {
            let gap = &self.preview[from.min(to)..to];
            gap.split('\n').skip(1).collect::<Vec<_>>().len() >= 2
                && gap.split('\n').skip(1).take(gap.matches('\n').count() - 1).any(|line| line.trim().is_empty())
        };
        let mut loose = items.windows(2).any(|pair| blank(raw[pair[0]].to as usize, raw[pair[1]].from as usize));
        for &item in &items {
            let blocks: Vec<usize> = self.children(item).into_iter().filter(|&c| raw[c].kind != NodeKind::ListMark).collect();
            loose |= blocks.windows(2).any(|pair| blank(raw[pair[0]].to as usize, raw[pair[1]].from as usize));
        }
        let mut parts = Vec::new();
        for &item in &items {
            let blocks: Vec<usize> = self.children(item).into_iter().filter(|&c| raw[c].kind != NodeKind::ListMark).collect();
            let mut out = Runs(Vec::new());
            let paragraph = |c: usize| matches!(raw[c].kind, NodeKind::Paragraph | NodeKind::Task);
            for (position, &child) in blocks.iter().enumerate() {
                if loose || position != 0 || !paragraph(child) {
                    out.push("\n", Style::default());
                }
                if let Some(part) = self.block(child) {
                    out.append(part);
                }
            }
            if let Some(&last) = blocks.last()
                && (loose || !paragraph(last))
            {
                out.push("\n", Style::default());
            }
            parts.push(out);
        }
        wrap(parts, true)
    }

    /// `table`: the header row in `thead`, the others in `tbody`, each row's
    /// cells padded to the header's count.
    fn table(&self, index: usize) -> Runs {
        let raw = self.tree.raw();
        // Cells by their delimiters: an empty cell has no node.
        let slots = |r: usize| {
            let mut slots: Vec<Option<usize>> = Vec::new();
            let (mut current, mut started) = (None, false);
            for c in self.children(r) {
                match raw[c].kind {
                    NodeKind::TableDelimiter => {
                        if started {
                            slots.push(current.take());
                        }
                        started = true;
                    }
                    NodeKind::TableCell => {
                        current = Some(c);
                        started = true;
                    }
                    _ => {}
                }
            }
            if current.is_some() {
                slots.push(current);
            }
            slots
        };
        let row = |r: usize, count: usize| {
            let mut cells: Vec<Runs> =
                slots(r).into_iter().map(|c| c.map_or_else(|| Runs(Vec::new()), |c| self.inline_block(c))).take(count).collect();
            while cells.len() < count {
                cells.push(Runs(Vec::new()));
            }
            wrap(cells, true)
        };
        let children = self.children(index);
        let Some(&header) = children.iter().find(|&&c| raw[c].kind == NodeKind::TableHeader) else { return Runs(Vec::new()) };
        let count = slots(header).len();
        let mut parts = vec![wrap(vec![row(header, count)], true)];
        let rows: Vec<Runs> = children.iter().filter(|&&c| raw[c].kind == NodeKind::TableRow).map(|&c| row(c, count)).collect();
        if !rows.is_empty() {
            parts.push(wrap(rows, true));
        }
        wrap(parts, true)
    }

    /// Renders the inline children of the node at `index`.
    fn render(&self, index: usize, style: Style, runs: &mut Runs) {
        self.render_items(self.items(index), style, runs);
    }

    /// The inline content of the node at `index`: mdast text nodes (source
    /// between nodes, through escapes and other syntax remark keeps as
    /// text) and the nodes to render.
    fn items(&self, index: usize) -> Vec<Item> {
        let raw = self.tree.raw();
        let parent = raw[index];
        let mut items = Vec::new();
        let mut cursor = parent.from as usize;
        let mut text: Option<(usize, usize)> = None;
        let mut child = index + 1;
        while child < parent.end as usize {
            let node = raw[child];
            let (from, to) = (node.from as usize, node.to as usize);
            if from > cursor {
                text = Some((text.map_or(cursor, |t| t.0), from));
            }
            cursor = cursor.max(to);
            let transparent = matches!(
                node.kind,
                NodeKind::Escape
                    | NodeKind::Entity
                    | NodeKind::InlineMath
                    | NodeKind::Emoji
                    | NodeKind::QuoteMark
                    | NodeKind::HighlightMark
                    | NodeKind::SuperscriptMark
            ) || (node.kind == NodeKind::HTMLTag && !crate::references::is_html_tag(&self.preview[from..to]));
            if transparent {
                text = Some((text.map_or(from, |t| t.0), to));
                child = node.end as usize;
                continue;
            }
            // `==x==` and `^x^` are text to remark, their content still parsed.
            if matches!(node.kind, NodeKind::Highlight | NodeKind::Superscript) {
                cursor = from;
                child += 1;
                continue;
            }
            if let Some((a, b)) = text.take() {
                items.push(Item::Text(a, b));
            }
            // Markers aren't text; a task's checkbox (`input`) isn't kept.
            let dropped = matches!(
                node.kind,
                NodeKind::HeaderMark
                    | NodeKind::TableDelimiter
                    | NodeKind::ListMark
                    | NodeKind::EmphasisMark
                    | NodeKind::StrikethroughMark
                    | NodeKind::SubscriptMark
                    | NodeKind::CodeMark
                    | NodeKind::LinkMark
                    | NodeKind::TaskMarker
            );
            if !dropped {
                items.push(Item::Node(child));
            }
            child = node.end as usize;
        }
        if cursor < parent.to as usize {
            text = Some((text.map_or(cursor, |t| t.0), parent.to as usize));
        }
        if let Some((a, b)) = text {
            items.push(Item::Text(a, b));
        }
        items
    }

    fn render_items(&self, items: Vec<Item>, style: Style, runs: &mut Runs) {
        for item in items {
            match item {
                Item::Text(from, to) => self.text(from, to, style, runs),
                Item::Node(child) => self.node(child, style, runs),
            }
        }
    }

    /// A block's inline content, with the whitespace mdast leaves out of
    /// its first and last text nodes (after a heading's `# `, trailing spaces).
    fn render_block(&self, index: usize, runs: &mut Runs) {
        let mut items = self.items(index);
        if let Some(Item::Text(from, to)) = items.first_mut() {
            *from = *to - crate::text::js_trim_start(&self.preview[*from..*to]).len();
        }
        if let Some(Item::Text(from, to)) = items.last_mut() {
            *to = *from + self.preview[*from..*to].trim_end_matches(crate::text::is_js_space).len();
        }
        items.retain(|item| !matches!(item, Item::Text(from, to) if from >= to));
        self.render_items(items, Style::default(), runs);
    }

    fn node(&self, index: usize, style: Style, runs: &mut Runs) {
        let raw = self.tree.raw();
        let node = raw[index];
        let (from, to) = (node.from as usize, node.to as usize);
        match node.kind {
            NodeKind::Emphasis => self.render_marked(index, Style { em: true, ..style }, runs),
            NodeKind::StrongEmphasis => self.render_marked(index, Style { strong: true, ..style }, runs),
            // remark-gfm's strikethrough takes `~one~` and `~~two~~`.
            NodeKind::Strikethrough | NodeKind::Subscript => self.render_marked(index, Style { del: true, ..style }, runs),
            NodeKind::InlineCode => {
                let inner: String = raw[index + 1..node.end as usize]
                    .iter()
                    .filter(|n| n.kind != NodeKind::CodeMark)
                    .map(|n| &self.preview[n.from as usize..n.to as usize])
                    .collect();
                let text = if inner.is_empty() { code_span(&self.preview[from..to]) } else { inner };
                runs.push(&text, Style { code: true, ..style });
            }
            // `br` and the line feed mdast-util-to-hast puts after it.
            NodeKind::HardBreak => runs.push("\n\n", style),
            NodeKind::Link | NodeKind::Autolink | NodeKind::URL => {
                let mark = style.mark || (self.covered)(from, to);
                let style = Style { link: true, mark, ..style };
                if node.kind == NodeKind::Link {
                    self.render_link_label(index, style, runs);
                } else {
                    let url = raw[index + 1..node.end as usize]
                        .iter()
                        .find(|n| n.kind == NodeKind::URL)
                        .map_or(&self.preview[from..to], |n| &self.preview[n.from as usize..n.to as usize]);
                    runs.push(url, style);
                }
            }
            NodeKind::Image => {
                let mark = style.mark || (self.covered)(from, to);
                let mut close = from + 2;
                let mut at = index + 1;
                while at < node.end as usize {
                    let child = raw[at];
                    if child.kind == NodeKind::LinkMark && &self.preview[child.from as usize..child.to as usize] == "]" {
                        close = child.from as usize;
                        break;
                    }
                    at = child.end as usize;
                }
                runs.push(&plain_alt(&self.preview[from + 2..close.max(from + 2)]), Style { link: true, mark, ..style });
            }
            // `skipHtml`.
            NodeKind::HTMLTag | NodeKind::Comment | NodeKind::ProcessingInstruction => {}
            _ => self.render(index, style, runs),
        }
    }

    /// A container whose first and last children are its markers.
    fn render_marked(&self, index: usize, style: Style, runs: &mut Runs) {
        self.render(index, style, runs);
    }

    /// A link's text: the source between `[` and `]`.
    fn render_link_label(&self, index: usize, style: Style, runs: &mut Runs) {
        let raw = self.tree.raw();
        let node = raw[index];
        let mut at = index + 1;
        let mut children = Vec::new();
        while at < node.end as usize {
            children.push(at);
            at = raw[at].end as usize;
        }
        let close = children
            .iter()
            .find(|&&c| raw[c].kind == NodeKind::LinkMark && &self.preview[raw[c].from as usize..raw[c].to as usize] == "]")
            .map(|&c| raw[c].from as usize);
        let Some(close) = close else { return };
        let mut cursor = node.from as usize + 1;
        for &c in &children {
            let child = raw[c];
            if child.from as usize >= close {
                break;
            }
            if child.kind == NodeKind::LinkMark {
                continue;
            }
            if child.from as usize > cursor {
                self.text(cursor, child.from as usize, style, runs);
            }
            self.node(c, style, runs);
            cursor = child.to as usize;
        }
        if cursor < close {
            self.text(cursor, close, style, runs);
        }
    }

    /// An mdast text node at `from..to`: wiki links become links or
    /// images (`wikiLinks`), and highlighted units are marked
    /// (`remarkMentionHighlights`).
    fn text(&self, from: usize, to: usize, style: Style, runs: &mut Runs) {
        if style.link {
            // Text inside a link keeps its marks; wiki links stay text.
            self.plain(from, to, style, runs);
            return;
        }
        // remark-gfm links URL and email literals first; `wikiLinks` sees the rest.
        for (a, b, kind) in autolink_literals(&self.preview[from..to]) {
            let (a, b) = (from + a, from + b);
            match kind {
                Literal::Text => self.wiki_text(a, b, style, runs),
                Literal::Parsed => self.plain(a, b, Style { link: true, ..style }, runs),
                Literal::Found => {
                    let mark = style.mark || (self.covered)(a, b);
                    runs.push(&text_value(&self.preview[a..b]), Style { link: true, mark, ..style });
                }
            }
        }
    }

    fn wiki_text(&self, from: usize, to: usize, style: Style, runs: &mut Runs) {
        static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([!#]?)\[\[([^\]\n]+)\]\]").expect("wiki"));
        let raw = &self.preview[from..to];
        // `wikiLinks` matches the text node's value and takes a match only
        // where the source's next match, unescaping `\\|`, is the same text.
        let value = text_value(raw);
        let originals: Vec<regex::Captures> = WIKI.captures_iter(raw).collect();
        let mut next = 0;
        let mut cursor = 0;
        for found in WIKI.captures_iter(&value) {
            let Some(original) = originals.get(next) else { continue };
            if original.get(0).unwrap().as_str().replace("\\|", "|") != found.get(0).unwrap().as_str() {
                continue;
            }
            next += 1;
            let whole = original.get(0).unwrap();
            let prefix = found.get(1).unwrap().as_str();
            let inner = found.get(2).unwrap().as_str();
            let escapes = raw[..whole.start()].len() - raw[..whole.start()].trim_end_matches('\\').len();
            if escapes % 2 == 1 || (prefix == "#" && !self.tags.contains(&(from + whole.start()))) {
                continue;
            }
            if whole.start() > cursor {
                self.plain(from + cursor, from + whole.start(), style, runs);
            }
            let mut parts = inner.split('|');
            let target = parts.next().unwrap_or("");
            let label = parts.next().filter(|l| !l.is_empty());
            let text = if prefix == "!" || (prefix.is_empty() && label.is_none() && target.contains("#^")) {
                inner.split_once('|').map(|(_, rest)| rest).filter(|r| !r.is_empty()).unwrap_or(target).to_owned()
            } else if prefix == "#" {
                format!("#{target}")
            } else {
                label.unwrap_or(target).to_owned()
            };
            let mark = style.mark || (self.covered)(from + whole.start(), from + whole.end());
            runs.push(&text, Style { link: true, mark, ..style });
            cursor = whole.end();
        }
        if cursor < raw.len() {
            self.plain(from + cursor, to, style, runs);
        }
    }

    /// Text without wiki links, marked unit by unit where highlighted (none
    /// when mdast's value isn't the decoded source, as across indented
    /// lines).
    fn plain(&self, from: usize, to: usize, style: Style, runs: &mut Runs) {
        let raw = &self.preview[from..to];
        let value = text_value(raw);
        if !(self.overlaps)(from, to) || value != decode_string(raw) {
            runs.push(&value, style);
            return;
        }
        for (start, end) in tokens(raw) {
            let mark = style.mark || (self.overlaps)(from + start, from + end);
            runs.push(&decode_string(&raw[start..end]), Style { mark, ..style });
        }
    }
}

/// A literal autolink in text: where remark-gfm found it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Literal {
    Text,
    /// micromark-extension-gfm-autolink-literal's tokenizer: a link whose
    /// text has source positions (a highlight marks part of it).
    Parsed,
    /// `transformGfmAutolinkLiterals`' fallback: a link without positions
    /// (marked only when a highlight covers it).
    Found,
}

/// `[\p{P}\p{S}]`, micromark's `unicodePunctuation`.
fn is_unicode_punctuation(c: char) -> bool {
    static PUNCTUATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{P}\p{S}]$").expect("punctuation"));
    let mut buf = [0u8; 4];
    PUNCTUATION.is_match(c.encode_utf8(&mut buf))
}

/// Trailing punctuation that isn't part of a literal URL (`trail`):
/// `!"'*,.:;<?_~]`, unbalanced `)`, and a final entity-like `&name;`.
fn trim_url(url: &str) -> usize {
    let mut end = url.len();
    loop {
        let rest = &url[..end];
        let Some(c) = rest.chars().next_back() else { break };
        if matches!(c, '!' | '"' | '\'' | '*' | ',' | '.' | ':' | ';' | '<' | '?' | '_' | '~' | ']') {
            end -= 1;
            continue;
        }
        if c == ')' && rest.matches('(').count() < rest.matches(')').count() {
            end -= 1;
            continue;
        }
        if c == ';'
            && let Some(amp) = rest.rfind('&')
            && rest[amp + 1..rest.len() - 1].bytes().all(|b| b.is_ascii_alphanumeric())
            && amp + 2 < rest.len()
        {
            end = amp;
            continue;
        }
        break;
    }
    end
}

/// remark-gfm's literal autolinks in a text node: micromark's tokenizer
/// (`www.`, `http://`, `https://` and emails, by its rules), then
/// `transformGfmAutolinkLiterals` (`findUrl`, `findEmail`) over the rest.
fn autolink_literals(text: &str) -> Vec<(usize, usize, Literal)> {
    if !text.contains(['.', '@', ':']) {
        return vec![(0, text.len(), Literal::Text)];
    }
    let mut links: Vec<(usize, usize, Literal)> = Vec::new();
    let atext = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.' | '_');
    // A domain: up to whitespace or punctuation other than `-`, `.` and
    // `_`; no `_` in its last two segments.
    let domain = |text: &str, from: usize| -> Option<usize> {
        let len: usize = text[from..]
            .chars()
            .take_while(|&c| !(crate::text::is_js_space(c) || (is_unicode_punctuation(c) && !matches!(c, '-' | '.' | '_'))))
            .map(char::len_utf8)
            .sum();
        let mut end = from + len;
        // Trailing dots and underscores end the domain.
        while end > from && matches!(text.as_bytes()[end - 1], b'.' | b'_') {
            end -= 1;
        }
        let segments: Vec<&str> = text[from..end].split('.').collect();
        let underscore = segments.iter().rev().take(2).any(|s| s.contains('_'));
        (end > from && !underscore).then_some(end)
    };
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let previous = text[..at].chars().next_back();
        let lower = rest.get(..8).map(str::to_ascii_lowercase).unwrap_or_else(|| rest.to_ascii_lowercase());
        let protocol = if lower.starts_with("https://") {
            8
        } else if lower.starts_with("http://") {
            7
        } else {
            0
        };
        let mut found = None;
        if protocol > 0 && !previous.is_some_and(|c| c.is_ascii_alphabetic()) {
            if let Some(end) = domain(text, at + protocol) {
                found = Some(end);
            }
        } else if lower.starts_with("www.")
            && previous.is_none_or(|c| crate::text::is_js_space(c) || matches!(c, '(' | '*' | '_' | '[' | ']' | '~'))
            && let Some(end) = domain(text, at + 4)
        {
            found = Some(end);
        }
        if let Some(domain_end) = found {
            let path: usize =
                text[domain_end..].chars().take_while(|&c| !crate::text::is_js_space(c) && c != '<').map(char::len_utf8).sum();
            let end = at + trim_url(&text[at..domain_end + path]);
            if end > at {
                links.push((at, end, Literal::Parsed));
                at = end;
                continue;
            }
        }
        // An email: atext, `@`, a dotted label ending in a letter or digit.
        if let Some(c) = rest.chars().next()
            && atext(c)
            && !previous.is_some_and(|p| atext(p) || p == '/')
            && let Some(sign) = rest.find('@')
            && rest[..sign].chars().all(atext)
            && sign > 0
        {
            let label: usize = rest[sign + 1..]
                .chars()
                .take_while(|&c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .map(char::len_utf8)
                .sum();
            let mut end = sign + 1 + label;
            while end > sign + 1 && rest.as_bytes()[end - 1] == b'.' {
                end -= 1;
            }
            let domain = &rest[sign + 1..end];
            if domain.contains('.') && domain.ends_with(|c: char| c.is_ascii_alphanumeric()) {
                links.push((at, at + end, Literal::Parsed));
                at += end;
                continue;
            }
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
    let mut pieces: Vec<(usize, usize, Literal)> = Vec::new();
    let mut cursor = 0;
    for (from, to, kind) in links {
        if from > cursor {
            pieces.extend(found_literals(text, cursor, from));
        }
        pieces.push((from, to, kind));
        cursor = to;
    }
    if cursor < text.len() {
        pieces.extend(found_literals(text, cursor, text.len()));
    }
    pieces
}

/// `transformGfmAutolinkLiterals` over `text[from..to]`.
fn found_literals(text: &str, from: usize, to: usize) -> Vec<(usize, usize, Literal)> {
    static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:https?://|www\.)").expect("url"));
    static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[-.\w+]+@[-\w]+(?:\.[-\w]+)+").expect("email"));
    let segment = &text[from..to];
    if !segment.contains(['.', '@']) {
        return vec![(from, to, Literal::Text)];
    }
    // `previous`: the start, or after whitespace or punctuation (one UTF-16 unit).
    let previous = |at: usize, email: bool| {
        let Some(c) = segment[..at].chars().next_back() else { return true };
        !(email && c == '/') && c.len_utf16() == 1 && (crate::text::is_js_space(c) || is_unicode_punctuation(c))
    };
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let correct_domain = |domain: &str| {
        let parts: Vec<&str> = domain.split('.').collect();
        let bad = |part: &str| !part.is_empty() && (part.contains('_') || !part.chars().any(|c| c.is_ascii_alphanumeric()));
        parts.len() >= 2 && !bad(parts[parts.len() - 1]) && !bad(parts[parts.len() - 2])
    };
    let mut links: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0;
    while let Some(found) = URL.find_at(segment, pos) {
        let index = found.start();
        let www = segment.as_bytes()[index].eq_ignore_ascii_case(&b'w');
        let domain_start = if www { index + 3 } else { found.end() };
        let domain_len: usize = segment[domain_start..].chars().take_while(|&c| word(c) || c == '-' || c == '.').map(char::len_utf8).sum();
        let path_len: usize =
            segment[domain_start + domain_len..].chars().take_while(|&c| !matches!(c, ' ' | '\t' | '\r' | '\n')).map(char::len_utf8).sum();
        let end = domain_start + domain_len + path_len;
        let accepted = domain_len > 0
            && previous(index, false)
            && correct_domain(&segment[if www { index } else { domain_start }..domain_start + domain_len]);
        if !accepted {
            pos = index + segment[index..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        // `splitUrl`: trailing punctuation, keeping balanced `)`.
        let url = &segment[index..end];
        let trimmed = url.trim_end_matches(['!', '"', '&', '\'', ')', ',', '.', ':', ';', '<', '>', '?', ']', '}']);
        let mut kept = trimmed.len();
        let (open, mut close) = (trimmed.matches('(').count(), trimmed.matches(')').count());
        while open > close {
            let Some(paren) = url[kept..].find(')') else { break };
            kept += paren + 1;
            close += 1;
        }
        if kept > found.end() - index {
            links.push((index, index + kept));
        }
        pos = end.max(index + 1);
    }
    let mut pieces = Vec::new();
    let mut cursor = 0;
    let emails = |a: usize, b: usize, pieces: &mut Vec<(usize, usize, Literal)>| {
        let mut start = a;
        let mut at = a;
        while at < b {
            let c = segment[at..].chars().next().unwrap();
            if (word(c) || matches!(c, '-' | '.' | '+'))
                && previous(at, false)
                && let Some(found) = EMAIL.find(&segment[at..b])
            {
                let label = segment[at..at + found.end()].rsplit('@').next().unwrap_or("");
                if previous(at, true) && !label.ends_with(|c: char| c == '-' || c == '_' || c.is_ascii_digit()) {
                    if at > start {
                        pieces.push((from + start, from + at, Literal::Text));
                    }
                    pieces.push((from + at, from + at + found.end(), Literal::Found));
                    at += found.end();
                    start = at;
                    continue;
                }
            }
            at += c.len_utf8();
        }
        if start < b {
            pieces.push((from + start, from + b, Literal::Text));
        }
    };
    for (a, b) in links {
        emails(cursor, a, &mut pieces);
        pieces.push((from + a, from + b, Literal::Found));
        cursor = b;
    }
    emails(cursor, segment.len(), &mut pieces);
    pieces
}

/// A code span's content: without its backtick runs, line endings as
/// spaces, one space stripped from both ends when both have one.
fn code_span(raw: &str) -> String {
    let ticks = raw.bytes().take_while(|&b| b == b'`').count();
    let inner = &raw[ticks..raw.len().saturating_sub(ticks).max(ticks)];
    let inner = inner.replace('\n', " ");
    if inner.len() >= 2 && inner.starts_with(' ') && inner.ends_with(' ') && !inner.trim().is_empty() {
        inner[1..inner.len() - 1].to_owned()
    } else {
        inner
    }
}

/// An image's `alt`: its label's text without Markdown syntax.
fn plain_alt(label: &str) -> String {
    preview_runs(label, &[]).into_iter().map(|run| run.text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::references::note_references;
    use std::cell::Cell;

    fn note(path: &str, content: &str) -> (String, String, u64, Arc<Vec<NoteReference>>) {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        content.hash(&mut hasher);
        let title = path.rsplit('/').next().unwrap().trim_end_matches(".md").to_owned();
        (path.to_owned(), title, hasher.finish(), Arc::new(note_references(content)))
    }

    fn sources(notes: &[(String, String, u64, Arc<Vec<NoteReference>>)]) -> Vec<SourceNote<'_>> {
        notes.iter().map(|(path, title, revision, references)| SourceNote { path, title, revision: *revision, references }).collect()
    }

    fn resolver(paths: &[&str]) -> crate::rename::PageResolver {
        let notes: Vec<(String, Vec<String>)> = paths.iter().map(|p| (p.to_string(), Vec::new())).collect();
        crate::rename::PageResolver::new("/vault", &notes, &[], &[])
    }

    /// `tests/mentions.test.ts`: 'updates incoming lists incrementally, excludes self-links, and removes deleted or edited references'.
    #[test]
    fn incremental_updates() {
        let notes = vec![
            note("Source.md", "[[Target]]\n\n[[Target#Two]]"),
            note("Target.md", "[[Target#Self]]"),
            note("Other.md", "[[Elsewhere]]"),
            note("Elsewhere.md", ""),
        ];
        let pages = resolver(&["Source.md", "Target.md", "Other.md", "Elsewhere.md"]);
        let calls = Cell::new(0);
        let resolve = |from: &str, raw: &str| {
            calls.set(calls.get() + 1);
            pages.resolve(from, raw)
        };
        let mut index = MentionIndex::new();
        index.update(&sources(&notes), &resolve, 1);
        let first = index.get("Target.md").unwrap();
        assert_eq!(first[0].mentions.len(), 2);
        calls.set(0);
        index.update(&sources(&notes), &resolve, 1);
        assert!(Arc::ptr_eq(&first, &index.get("Target.md").unwrap()));
        assert_eq!(calls.get(), 0);
        let mut changed = notes.clone();
        changed[0] = note("Source.md", "[[Elsewhere]]");
        index.update(&sources(&changed), &resolve, 1);
        assert_eq!(calls.get(), 1);
        assert!(!index.has("Target.md"));
        assert_eq!(index.get("Elsewhere.md").unwrap().len(), 2);
        index.update(&sources(&changed[1..]), &resolve, 1);
        assert_eq!(index.get("Elsewhere.md").unwrap().len(), 1);
    }

    /// `apply` re-resolves only what it's given and agrees with `update`.
    #[test]
    fn incremental_apply_matches_update() {
        let notes = vec![
            note("a/Source.md", "[[Target]] and [[Other]]"),
            note("Target.md", ""),
            note("Other.md", "[[Target]]"),
            note("Gone.md", "[[Other]]"),
        ];
        let pages = resolver(&["a/Source.md", "Target.md", "Other.md", "Gone.md"]);
        let mut index = MentionIndex::new();
        index.update(&sources(&notes), &|f, r| pages.resolve(f, r), 1);
        // a/Target.md appears: only the sources naming "Target" resolve again.
        let mut after = notes[..3].to_vec();
        after.push(note("a/Target.md", ""));
        let pages = resolver(&["a/Source.md", "Target.md", "Other.md", "a/Target.md"]);
        let calls = Cell::new(0);
        let resolve = |f: &str, r: &str| {
            calls.set(calls.get() + 1);
            pages.resolve(f, r)
        };
        let stale = sources(&after[..1]);
        index.apply(&stale, &["Gone.md"], &resolve, 2);
        assert_eq!(calls.get(), 2, "only a/Source.md's two links");
        let mut fresh = MentionIndex::new();
        fresh.update(&sources(&after), &|f, r| pages.resolve(f, r), 9);
        for target in ["Target.md", "a/Target.md", "Other.md"] {
            assert_eq!(index.get(target), fresh.get(target), "{target}");
        }
        assert!(index.get("a/Target.md").is_some() && index.get("Other.md").unwrap().len() == 1, "Gone.md went");
    }

    /// 'invalidates resolution when files are added or renamed, preserving unrelated target lists on content edits'.
    #[test]
    fn catalog_changes_resolve_again() {
        let notes =
            vec![note("a/Source.md", "[[Target]]"), note("Target.md", ""), note("Other.md", "[[Elsewhere]]"), note("Elsewhere.md", "")];
        let pages = resolver(&["a/Source.md", "Target.md", "Other.md", "Elsewhere.md"]);
        let resolve = |from: &str, raw: &str| pages.resolve(from, raw);
        let mut index = MentionIndex::new();
        index.update(&sources(&notes), &resolve, 1);
        let elsewhere = index.get("Elsewhere.md").unwrap();
        let mut edited = notes.clone();
        edited[0] = note("a/Source.md", "More [[Target]]");
        index.update(&sources(&edited), &resolve, 1);
        assert!(Arc::ptr_eq(&elsewhere, &index.get("Elsewhere.md").unwrap()));
        let mut added = notes.clone();
        added.push(note("a/Target.md", ""));
        let pages = resolver(&["a/Source.md", "Target.md", "Other.md", "Elsewhere.md", "a/Target.md"]);
        let resolve = |from: &str, raw: &str| pages.resolve(from, raw);
        index.update(&sources(&added), &resolve, 2);
        assert!(!index.has("Target.md"));
        assert_eq!(index.get("a/Target.md").unwrap()[0].path, "a/Source.md");
    }

    /// 'handles a large graph with constant-work destination lookup and one-source updates'.
    #[test]
    fn large_graph() {
        let mut notes: Vec<_> = (0..5000).map(|i| note(&format!("Note {i}.md"), &format!("[[Note {}]]", (i + 1) % 5000))).collect();
        let paths: Vec<String> = (0..5000).map(|i| format!("Note {i}.md")).collect();
        let pages = resolver(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        let calls = Cell::new(0);
        let resolve = |from: &str, raw: &str| {
            calls.set(calls.get() + 1);
            pages.resolve(from, raw)
        };
        let mut index = MentionIndex::new();
        index.update(&sources(&notes), &resolve, 1);
        assert_eq!(index.get("Note 42.md").unwrap()[0].path, "Note 41.md");
        assert_eq!(calls.get(), 5000);
        calls.set(0);
        notes[41] = note("Note 41.md", "[[Note 43]]");
        index.update(&sources(&notes), &resolve, 1);
        assert_eq!(calls.get(), 1);
        assert!(!index.has("Note 42.md"));
        assert_eq!(index.get("Note 43.md").unwrap().len(), 2);
    }

    /// 'counts the daily-note link in a newly created unique note property'.
    #[test]
    fn property_backlink() {
        let notes = vec![
            note("Journal/2026-09-24.md", "# Today\n"),
            note("Inbox/202609240501.md", "---\nrelated:\n  - \"[[2026-09-24]]\"\n---\nA new thought.\n"),
        ];
        let pages = resolver(&["Journal/2026-09-24.md", "Inbox/202609240501.md"]);
        let mut index = MentionIndex::new();
        index.update(&sources(&notes), &|from, raw| pages.resolve(from, raw), 1);
        let incoming = index.get("Journal/2026-09-24.md").unwrap();
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].path, "Inbox/202609240501.md");
        assert!(incoming[0].mentions[0].context.contains(&"Properties".to_owned()));
    }

    fn group(path: &str, title: &str) -> MentionGroup {
        MentionGroup { path: path.into(), title: title.into(), mentions: Vec::new() }
    }

    /// `tests/mention-sort.test.ts`: 'sorts source files by natural names or timestamps without mutating the index'.
    #[test]
    fn sorts_by_names_and_dates() {
        let groups = vec![group("Zebra.md", "Zebra"), group("Note 10.md", "Note 10"), group("Note 2.md", "Note 2")];
        let dates: HashMap<String, NoteDates> = [("Zebra.md", 30., 10.), ("Note 10.md", 10., 30.), ("Note 2.md", 20., 20.)]
            .into_iter()
            .map(|(p, m, c)| (p.to_owned(), NoteDates { modified: Some(m), created: Some(c) }))
            .collect();
        let titles = |value: Option<&str>| -> Vec<&str> {
            sort_mention_groups(&groups, &dates, mention_sort_order(value)).into_iter().map(|i| groups[i].title.as_str()).collect()
        };
        assert_eq!(titles(None), ["Zebra", "Note 2", "Note 10"]);
        assert_eq!(titles(Some("invalid")), titles(None));
        assert_eq!(titles(Some("modified-asc")), ["Note 10", "Note 2", "Zebra"]);
        assert_eq!(titles(Some("created-desc")), ["Note 10", "Note 2", "Zebra"]);
        assert_eq!(titles(Some("created-asc")), ["Zebra", "Note 2", "Note 10"]);
        assert_eq!(titles(Some("name-asc")), ["Note 2", "Note 10", "Zebra"]);
        assert_eq!(titles(Some("name-desc")), ["Zebra", "Note 10", "Note 2"]);
    }

    /// 'breaks timestamp ties by name and path, placing unknown dates last'.
    #[test]
    fn ties_and_unknown_dates() {
        let groups = vec![group("b/Same.md", "Same"), group("a/Same.md", "Same"), group("Absent.md", "Absent")];
        let mut dates: HashMap<String, NoteDates> =
            ["b/Same.md", "a/Same.md"].into_iter().map(|p| (p.to_owned(), NoteDates { modified: Some(30.), created: Some(10.) })).collect();
        for order in ["modified-asc", "modified-desc", "created-asc", "created-desc"] {
            let paths: Vec<&str> = sort_mention_groups(&groups, &dates, mention_sort_order(Some(order)))
                .into_iter()
                .map(|i| groups[i].path.as_str())
                .collect();
            assert_eq!(paths, ["a/Same.md", "b/Same.md", "Absent.md"]);
        }
        dates.get_mut("b/Same.md").unwrap().modified = Some(40.);
        assert_eq!(groups[sort_mention_groups(&groups, &dates, SortOrder::ModifiedDesc)[0]].path, "b/Same.md");
    }

    fn render(preview: &str, highlights: &[(usize, usize)]) -> String {
        let ranges: Vec<MentionRange> = highlights.iter().map(|&(from, to)| MentionRange { from, to }).collect();
        preview_runs(preview, &ranges)
            .into_iter()
            .map(|run| {
                let mut text = run.text.clone();
                for (on, tag) in
                    [(run.code, "code"), (run.link, "a"), (run.del, "del"), (run.em, "em"), (run.strong, "strong"), (run.mark, "mark")]
                {
                    if on {
                        text = format!("<{tag}>{text}</{tag}>");
                    }
                }
                text
            })
            .collect()
    }

    #[test]
    fn renders_previews() {
        assert_eq!(render("See [[Target#S|label]] and [other](x.md).", &[(4, 22)]), "See <mark><a>label</a></mark> and <a>other</a>.");
        assert_eq!(
            render("*em* **strong** `code` ~~del~~ <b>html</b>", &[]),
            "<em>em</em> <strong>strong</strong> <code>code</code> <del>del</del> html"
        );
        assert_eq!(render("Plain Alpha here", &[(6, 11)]), "Plain <mark>Alpha</mark> here");
        assert_eq!(render("![[Pic.png|alt]] #[[Tag]] [[A#^id]]", &[]), "<a>alt</a> <a>#Tag</a> <a>A#^id</a>");
        assert_eq!(render("AT&amp;T", &[(0, 8)]), "<mark>AT&T</mark>");
    }
}
