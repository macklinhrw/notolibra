//! Find in chat (⌘F; T3 Code's thread find, `ThreadFindBar.tsx`,
//! `threadSearch.ts`, `threadFindText.ts`, `ThreadFind.ts` at `125b619`,
//! behaviour only): the text a chat shows, searched case-insensitively,
//! including what folds and collapsed steps hide.
//!
//! This half has no gpui: [`build_index`] turns a chat into the text each
//! message and step draws ([`ItemText`], in the timeline's order with every
//! fold open), and [`search`] finds a query in it. Both run off the UI
//! thread (`pane::find`); an index is rebuilt only for items that changed.
//!
//! - **Messages** are searched as drawn, not as Markdown: Reading view's
//!   decorations (`live_preview`) hide the marks, a link is its label, a
//!   context chip and a code fence's marks are skipped, and a table is its
//!   cells. A match maps back to source offsets ([`Match::range`]); one in a
//!   link's label covers the link.
//! - **Steps**: the title as the row shows it, the command, the output and
//!   a reasoning or plan step's text, as their details draw them (cut at
//!   [`DETAIL_LIMIT`]). T3 doesn't search tool work or reasoning at all.
//! - Matches don't span lines or table cells, and don't overlap (T3's
//!   `findThreadSearchOccurrences`).

use chat_model::timeline::{self, Entry};
use chat_model::{ActivityKind, ChatActivity, ChatMessage, Role, ThreadRecord};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// Long outputs are cut for drawing (the step's record keeps them whole).
pub const DETAIL_LIMIT: usize = 20_000;

/// Matches kept for navigation; past it the count reads "N+".
pub const MATCH_LIMIT: usize = 100_000;

/// `text` as a step's details draw it: cut at [`DETAIL_LIMIT`].
pub fn clipped(text: &str) -> String {
    if text.len() <= DETAIL_LIMIT {
        return text.to_owned();
    }
    let mut end = DETAIL_LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…", &text[..end])
}

/// A step's title as its row shows it (beside its file chips, when it names files).
pub fn step_title(activity: &ChatActivity) -> String {
    let paths: &[String] = if activity.kind == ActivityKind::FileChange { &[] } else { activity.paths.as_deref().unwrap_or(&[]) };
    if paths.is_empty() { activity.title.clone() } else { timeline::path_title(&activity.title, paths) }
}

/// Lower case that keeps byte offsets (T3's `foldThreadSearchCase`): a
/// character whose lower case has another length stays as it is; final
/// sigma is sigma.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let mut lower = c.to_lowercase();
        match (lower.next(), lower.next()) {
            (Some('ς'), None) => out.push('σ'),
            (Some(l), None) if l.len_utf8() == c.len_utf8() => out.push(l),
            _ => out.push(c),
        }
    }
    out
}

/// Where each match of `query` starts in `text`, both folded, without
/// overlaps.
pub fn occurrences(folded_text: &str, folded_query: &str) -> Vec<usize> {
    matches_in(folded_text, folded_query).into_iter().map(|r| r.start).collect()
}

/// Each match of `query` in `text`, both folded, without overlaps; a
/// straight apostrophe finds a curly one (T3 `31564dece`), so a match can
/// be longer than the query.
pub fn matches_in(folded_text: &str, folded_query: &str) -> Vec<Range<usize>> {
    chat_store::search::find_folded(folded_text, folded_query)
}

/// Which text of an item a match is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// A message's Markdown: ranges are source offsets.
    Text,
    /// A step's title, command, output, or reasoning or plan text, as drawn.
    Title,
    Command,
    Output,
    Detail,
}

/// Display bytes `at..at + (to - from)` are source `from..to`; an atomic
/// piece (a link's label) stands for the whole of `from..to`.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    at: u32,
    from: u32,
    to: u32,
    atomic: bool,
}

/// One line, table cell or step field, folded.
#[derive(Clone, Debug)]
pub struct Segment {
    pub field: Field,
    pub text: String,
    pieces: Vec<Piece>,
}

impl Segment {
    fn plain(field: Field, text: &str) -> Segment {
        Segment { field, text: fold(text), pieces: vec![Piece { at: 0, from: 0, to: text.len() as u32, atomic: false }] }
    }

    /// The source range of display bytes `range`.
    fn source(&self, range: Range<usize>) -> Range<u32> {
        let piece = |at: usize| {
            let index = self.pieces.partition_point(|p| p.at as usize <= at).saturating_sub(1);
            &self.pieces[index]
        };
        let (first, last) = (piece(range.start), piece(range.end.saturating_sub(1).max(range.start)));
        let start = if first.atomic { first.from } else { first.from + (range.start as u32 - first.at) };
        let end = if last.atomic { last.to } else { (last.from + (range.end as u32 - last.at)).min(last.to) };
        start..end.max(start)
    }
}

/// What one message or step shows, searchable.
#[derive(Debug)]
pub struct ItemText {
    /// `m:<message id>` or `s:<step id>` ([`message_key`], [`step_key`]).
    pub key: String,
    pub segments: Vec<Segment>,
    /// What it was built from, to reuse it while that is unchanged.
    version: u64,
}

pub fn message_key(id: &str) -> String {
    format!("m:{id}")
}

pub fn step_key(id: &str) -> String {
    format!("s:{id}")
}

/// A message's Markdown as Reading view draws it, line by line (a table
/// cell by cell).
pub fn message_segments(text: &str) -> Vec<Segment> {
    use markdown::NodeKind;
    let tree = markdown::parse(text);
    let decorations = live_preview::preview_decorations(text, &tree, &live_preview::PreviewInput { reading: true, ..Default::default() });
    // Also hidden: a fence's marks and language, which Reading view hides by line.
    let mut hidden: Vec<Range<u32>> = Vec::new();
    let mut tables: Vec<Range<u32>> = Vec::new();
    let mut cells: Vec<Range<u32>> = Vec::new();
    for node in tree.iter() {
        match node.kind() {
            NodeKind::CodeMark | NodeKind::CodeInfo if node.parent().is_some_and(|p| p.is(NodeKind::FencedCode)) => {
                hidden.push(node.from()..node.to())
            }
            NodeKind::Table => tables.push(node.from()..node.to()),
            NodeKind::TableCell => cells.push(node.from()..node.to()),
            _ => {}
        }
    }
    hidden.sort_by_key(|r| r.start);
    // What to project: each line outside tables, each cell inside them.
    let mut ranges: Vec<Range<u32>> = Vec::new();
    let mut at = 0u32;
    for line in text.split('\n') {
        let range = at..at + line.len() as u32;
        at = range.end + 1;
        if !tables.iter().any(|t| t.start <= range.start && range.start < t.end.max(t.start + 1)) {
            ranges.push(range);
        }
    }
    ranges.extend(cells);
    ranges.sort_by_key(|r| r.start);
    let replacements = &decorations.replacements;
    let mut segments = Vec::new();
    for range in ranges {
        let mut display = String::new();
        let mut pieces = Vec::new();
        let mut cursor = range.start;
        // Replacements and hidden marks over the range, in order.
        let first = replacements.partition_point(|r| r.to <= range.start);
        let mut skips: Vec<(u32, u32, Option<&live_preview::Widget>)> =
            replacements[first..].iter().take_while(|r| r.from < range.end).map(|r| (r.from, r.to, r.widget.as_ref())).collect();
        skips.extend(hidden.iter().filter(|h| h.start < range.end && h.end > range.start).map(|h| (h.start, h.end, None)));
        skips.sort_by_key(|s| s.0);
        for (from, to, widget) in skips {
            let (from, to) = (from.max(range.start), to.min(range.end));
            if from > cursor {
                pieces.push(Piece { at: display.len() as u32, from: cursor, to: from, atomic: false });
                display.push_str(&text[cursor as usize..from as usize]);
            }
            if let Some(live_preview::Widget::Link { label, target, .. }) = widget
                && !target.starts_with("brain-context:")
                && !label.is_empty()
            {
                pieces.push(Piece { at: display.len() as u32, from, to, atomic: true });
                display.push_str(label);
            }
            cursor = cursor.max(to);
        }
        if cursor < range.end {
            pieces.push(Piece { at: display.len() as u32, from: cursor, to: range.end, atomic: false });
            display.push_str(&text[cursor as usize..range.end as usize]);
        }
        if display.trim().is_empty() {
            continue;
        }
        segments.push(Segment { field: Field::Text, text: fold(&display), pieces });
    }
    segments
}

/// A step's searchable fields, as its row and details draw them.
pub fn step_segments(activity: &ChatActivity) -> Vec<Segment> {
    let mut segments = vec![Segment::plain(Field::Title, &step_title(activity))];
    if activity.kind == ActivityKind::Command
        && let Some(command) = &activity.detail
    {
        segments.push(Segment::plain(Field::Command, &clipped(command)));
    }
    if let Some(output) = &activity.output {
        segments.push(Segment::plain(Field::Output, &clipped(output)));
    }
    if matches!(activity.kind, ActivityKind::Reasoning | ActivityKind::Plan)
        && let Some(detail) = &activity.detail
    {
        segments.push(Segment::plain(Field::Detail, &clipped(detail)));
    }
    segments
}

/// A chat's searchable text, in the timeline's order with every fold open.
pub struct FindIndex {
    pub items: Vec<Arc<ItemText>>,
    /// The fold each item sits in (its key in `WorkLog::unfolded`).
    pub folds: Vec<Option<String>>,
    pub by_key: HashMap<String, usize>,
}

/// Items kept from the last build, by key.
pub type IndexCache = HashMap<String, Arc<ItemText>>;

fn version(parts: &[u64]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// Builds the index of `record`, reusing `cache`'s items that didn't change.
/// `shown`: the text replies being written show so far.
pub fn build_index(record: &ThreadRecord, shown: &HashMap<String, String>, cache: &mut IndexCache) -> FindIndex {
    let closed = timeline::timeline_entries(record, &HashSet::new());
    let keys: HashSet<String> =
        closed.iter().filter_map(|e| if let Entry::Fold { turn, .. } = e { Some(turn.clone()) } else { None }).collect();
    let entries = if keys.is_empty() { closed } else { timeline::timeline_entries(record, &keys) };
    let messages: HashMap<&str, &Arc<ChatMessage>> = record.messages.iter().map(|m| (m.id.as_str(), m)).collect();
    let activities: HashMap<&str, &Arc<ChatActivity>> = record.activities.iter().map(|a| (a.id.as_str(), a)).collect();
    // Steps that launched agents draw the agents instead.
    let launched: HashSet<&str> =
        record.meta.subagents.iter().flat_map(|a| a.tool_use.iter().chain(&a.earlier_tool_uses).map(String::as_str)).collect();
    let mut index = FindIndex { items: Vec::new(), folds: Vec::new(), by_key: HashMap::new() };
    let mut fold: Option<String> = None;
    let mut kept = IndexCache::new();
    let mut push = |item: Arc<ItemText>, fold: &Option<String>, kept: &mut IndexCache| {
        index.by_key.insert(item.key.clone(), index.items.len());
        kept.insert(item.key.clone(), item.clone());
        index.items.push(item);
        index.folds.push(fold.clone());
    };
    for entry in entries {
        match entry {
            Entry::Fold { turn, .. } => fold = Some(turn),
            Entry::Message(id) => {
                let Some(message) = messages.get(id.as_str()) else { continue };
                if message.role == Role::User {
                    // A message starts a turn, or a steer's segment: no fold holds it.
                    fold = None;
                }
                // A message's citations are cards, not text (`chat_model::context::without_citations`).
                let drawn = (message.role == Role::User).then(|| chat_model::context::without_citations(&message.text)).flatten();
                let text = shown.get(&id).map(String::as_str).or(drawn.as_deref()).unwrap_or(&message.text);
                if text.trim().is_empty() {
                    continue;
                }
                let key = message_key(&id);
                let v = version(&[Arc::as_ptr(message) as usize as u64, text.len() as u64]);
                let item = match cache.get(&key).filter(|i| i.version == v) {
                    Some(item) => item.clone(),
                    None => Arc::new(ItemText { key, segments: message_segments(text), version: v }),
                };
                // A reply after its turn's fold isn't in it (the answer stays out).
                let in_fold = message.role == Role::Assistant && fold.is_some() && !is_answer(record, message);
                push(item, if in_fold { &fold } else { &None }, &mut kept);
            }
            Entry::Work(ids) => {
                for id in ids {
                    let Some(activity) = activities.get(id.as_str()) else { continue };
                    if launched.contains(id.as_str()) {
                        continue;
                    }
                    let key = step_key(&id);
                    let v = version(&[
                        Arc::as_ptr(activity) as usize as u64,
                        activity.updated_at as u64,
                        activity.output.as_ref().map_or(0, |o| o.len() as u64),
                    ]);
                    let item = match cache.get(&key).filter(|i| i.version == v) {
                        Some(item) => item.clone(),
                        None => Arc::new(ItemText { key, segments: step_segments(activity), version: v }),
                    };
                    push(item, &fold, &mut kept);
                }
            }
            Entry::Changes { .. }
            | Entry::Compaction(_)
            | Entry::Working
            | Entry::Visual { .. }
            | Entry::Proposal { .. }
            | Entry::Divider(_) => {}
        }
    }
    *cache = kept;
    index
}

/// Whether `message` is its turn's answer (its last reply with text), which
/// stays outside the fold.
fn is_answer(record: &ThreadRecord, message: &ChatMessage) -> bool {
    let Some(turn) = message.turn_id.as_deref() else { return true };
    record
        .messages
        .iter()
        .rev()
        .find(|m| m.role == Role::Assistant && m.turn_id.as_deref() == Some(turn) && !m.text.trim().is_empty())
        .is_some_and(|m| m.id == message.id)
}

/// One match: the item (its place in [`FindIndex::items`]), the field, and
/// the range in it (source offsets for a message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub item: u32,
    pub field: Field,
    pub range: Range<u32>,
}

/// Every match of `query`, in order (at most [`MATCH_LIMIT`]), and how
/// many there are in all.
pub fn search(index: &FindIndex, query: &str) -> (Vec<Match>, usize) {
    let query = fold(query);
    let mut matches = Vec::new();
    let mut total = 0;
    if query.trim().is_empty() {
        return (matches, total);
    }
    for (item, text) in index.items.iter().enumerate() {
        for segment in &text.segments {
            for found in matches_in(&segment.text, &query) {
                total += 1;
                if matches.len() < MATCH_LIMIT {
                    matches.push(Match { item: item as u32, field: segment.field, range: segment.source(found) });
                }
            }
        }
    }
    (matches, total)
}

/// Where each match of `query` is in `text` as drawn (for text drawn with
/// its matches marked: a step's one-line command).
pub fn ranges_in(text: &str, query: &str) -> Vec<Range<usize>> {
    let query = fold(query);
    if query.trim().is_empty() {
        return Vec::new();
    }
    matches_in(&fold(text), &query)
}

/// "3 of 12" (T3's `formatThreadFindCount`, as the code find words it).
pub fn count_label(current: Option<usize>, total: usize, kept: usize, query: &str) -> String {
    if query.trim().is_empty() {
        String::new()
    } else if total == 0 {
        "No results".into()
    } else {
        let more = if total > kept { "+" } else { "" };
        match current {
            Some(i) => format!("{} of {}{more}", i + 1, kept),
            None => format!("{kept}{more} found"),
        }
    }
}

/// The next match after `current` (`delta` 1) or before it (-1), wrapping
/// (T3's `stepThreadFindIndex`).
pub fn step(current: Option<usize>, total: usize, delta: i64) -> Option<usize> {
    if total == 0 {
        return None;
    }
    let Some(current) = current else { return Some(if delta < 0 { total - 1 } else { 0 }) };
    let total = total as i64;
    Some((((current.min(total as usize - 1) as i64 + delta) % total + total) % total) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(segment: &Segment) -> &str {
        &segment.text
    }

    #[test]
    fn folding_keeps_offsets() {
        assert_eq!(fold("Hello WORLD"), "hello world");
        assert_eq!(fold("ΣΟΦΟΣ"), "σοφοσ");
        assert_eq!(fold("σοφος"), "σοφοσ");
        // İ lowers to two characters: it stays, so offsets hold.
        assert_eq!(fold("İx").len(), "İx".len());
        assert_eq!(fold("Café"), "café");
    }

    #[test]
    fn occurrences_are_case_insensitive_and_never_overlap() {
        assert_eq!(occurrences(&fold("Garden, garden GARDEN"), &fold("GaRdEn")), vec![0, 8, 15]);
        assert_eq!(occurrences("aaaa", "aa"), vec![0, 2]);
        assert!(occurrences("abc", "").is_empty());
        // A straight apostrophe finds a curly one, and the other way round.
        assert_eq!(matches_in(&fold("Don’t stop, don't"), &fold("don't")), vec![0..7, 14..19]);
        assert_eq!(ranges_in("I don't know", "don’t"), vec![2..7]);
        assert_eq!(ranges_in("One ONE one", "one"), vec![0..3, 4..7, 8..11]);
    }

    #[test]
    fn counts_and_steps_wrap() {
        assert_eq!(count_label(Some(2), 12, 12, "x"), "3 of 12");
        assert_eq!(count_label(None, 0, 0, "x"), "No results");
        assert_eq!(count_label(None, 0, 0, "  "), "");
        assert_eq!(count_label(Some(0), 200_000, MATCH_LIMIT, "e"), format!("1 of {MATCH_LIMIT}+"));
        assert_eq!(step(Some(11), 12, 1), Some(0));
        assert_eq!(step(Some(0), 12, -1), Some(11));
        assert_eq!(step(None, 12, -1), Some(11));
        assert_eq!(step(None, 0, 1), None);
    }

    /// Markdown is searched as drawn: marks hidden, a link by its label (the
    /// match covering the link), fences and context chips skipped, tables by cell.
    #[test]
    fn messages_are_searched_as_drawn() {
        let text = "## Title here\n\nSome **bold** text and [a link](https://example.invalid/hidden).\n\n```rust\nfn grow() {}\n```\n\n| Plant | Water |\n| --- | --- |\n| Fern | weekly |\n\nSee [[Ideas/Garden|the garden]] and [Chip](brain-context://v1/note/x).";
        let segments = message_segments(text);
        let lines: Vec<&str> = segments.iter().map(shown).collect();
        assert_eq!(
            lines,
            ["title here", "some bold text and a link.", "fn grow() {}", "plant", "water", "fern", "weekly", "see the garden and ."],
            "{lines:?}"
        );
        let index = FindIndex {
            items: vec![Arc::new(ItemText { key: "m:x".into(), segments, version: 0 })],
            folds: vec![None],
            by_key: HashMap::new(),
        };
        // Across hidden marks, as drawn.
        let (found, _) = search(&index, "BOLD TEXT");
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].range.start as usize..found[0].range.end as usize], "bold** text");
        // Hidden text isn't found: the address, the fence's language, a chip.
        for hidden in ["example.invalid", "rust", "```", "chip", "**", "| ---"] {
            assert_eq!(search(&index, hidden).1, 0, "{hidden}");
        }
        // A word in a link's label covers the link.
        let (found, _) = search(&index, "link");
        assert_eq!(&text[found[0].range.start as usize..found[0].range.end as usize], "[a link](https://example.invalid/hidden)");
        let (found, _) = search(&index, "garden");
        assert_eq!(&text[found[0].range.start as usize..found[0].range.end as usize], "[[Ideas/Garden|the garden]]");
        // Cells are their own text.
        let (found, total) = search(&index, "fern");
        assert_eq!((total, &text[found[0].range.start as usize..found[0].range.end as usize]), (1, "Fern"));
        assert_eq!(search(&index, "plant | water").1, 0);
    }

    fn activity(id: &str, kind: ActivityKind, title: &str, detail: Option<&str>, output: Option<&str>) -> ChatActivity {
        serde_json::from_value(serde_json::json!({ "id": id, "turnId": "t", "kind": match kind { ActivityKind::Command => "command", ActivityKind::Reasoning => "reasoning", _ => "tool" }, "status": "completed", "title": title, "detail": detail, "output": output, "createdAt": 1, "updatedAt": 2 })).unwrap()
    }

    #[test]
    fn steps_search_title_command_output_and_reasoning() {
        let command =
            activity("c", ActivityKind::Command, "Ran a command", Some("/bin/zsh -lc 'grep Garden notes'"), Some("garden.md:1: Garden"));
        let segments = step_segments(&command);
        let fields: Vec<(Field, &str)> = segments.iter().map(|s| (s.field, s.text.as_str())).collect();
        assert_eq!(
            fields,
            [(Field::Title, "ran a command"), (Field::Command, "/bin/zsh -lc 'grep garden notes'"), (Field::Output, "garden.md:1: garden")]
        );
        let thinking = activity("r", ActivityKind::Reasoning, "Thinking", Some("Weighing the **garden** first"), None);
        assert_eq!(step_segments(&thinking).last().map(|s| s.field), Some(Field::Detail));
        let index = FindIndex {
            items: vec![Arc::new(ItemText { key: "s:c".into(), segments: step_segments(&command), version: 0 })],
            folds: vec![None],
            by_key: HashMap::new(),
        };
        let (found, total) = search(&index, "GARDEN");
        assert_eq!(total, 3);
        assert_eq!(
            found.iter().map(|m| (m.field, m.range.clone())).collect::<Vec<_>>(),
            [(Field::Command, 19..25), (Field::Output, 0..6), (Field::Output, 13..19)]
        );
        // Long output is searched as far as it is drawn.
        let long = activity("l", ActivityKind::Command, "Ran", None, Some(&format!("{}needle", "x".repeat(DETAIL_LIMIT))));
        let index = FindIndex {
            items: vec![Arc::new(ItemText { key: "s:l".into(), segments: step_segments(&long), version: 0 })],
            folds: vec![None],
            by_key: HashMap::new(),
        };
        assert_eq!(search(&index, "needle").1, 0);
    }

    fn message(id: &str, role: Role, text: &str, at: i64, turn: &str) -> Arc<ChatMessage> {
        Arc::new(serde_json::from_value(serde_json::json!({ "id": id, "role": if role == Role::User { "user" } else { "assistant" }, "text": text, "createdAt": at, "turnId": turn })).unwrap())
    }

    /// The index follows the timeline with every fold open, and knows which
    /// fold hides each item; unchanged items are reused.
    #[test]
    fn the_index_covers_folded_turns() {
        let meta: chat_model::ThreadMeta =
            serde_json::from_value(serde_json::json!({ "id": "t", "vault": "/v", "title": "T", "createdAt": 0, "updatedAt": 0, "settings": { "mode": "approval-required" }, "status": "idle", "linksMigrated": true })).unwrap();
        let mut step = activity("s1", ActivityKind::Command, "Ran grep", Some("grep garden"), Some("garden here"));
        step.created_at = 20;
        step.updated_at = 30;
        let record = ThreadRecord {
            meta,
            messages: vec![
                message("u1", Role::User, "Where is the garden?", 10, "t1"),
                message("a1", Role::Assistant, "Looking at the garden first.", 15, "t1"),
                message("a2", Role::Assistant, "The garden is here.", 40, "t1"),
            ],
            activities: vec![Arc::new(step)],
            turns: vec![
                serde_json::from_value(serde_json::json!({ "id": "t1", "startedAt": 10, "completedAt": 50, "state": "completed" }))
                    .unwrap(),
            ],
        };
        let mut cache = IndexCache::new();
        let index = build_index(&record, &HashMap::new(), &mut cache);
        let keys: Vec<&str> = index.items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, ["m:u1", "m:a1", "s:s1", "m:a2"]);
        assert_eq!(index.folds, [None, Some("t1".to_owned()), Some("t1".to_owned()), None]);
        let (found, total) = search(&index, "garden");
        assert_eq!(total, 5);
        assert_eq!(
            found.iter().map(|m| (m.item, m.field)).collect::<Vec<_>>(),
            [(0, Field::Text), (1, Field::Text), (2, Field::Command), (2, Field::Output), (3, Field::Text)]
        );
        let again = build_index(&record, &HashMap::new(), &mut cache);
        assert!(Arc::ptr_eq(&index.items[1], &again.items[1]));
        // A reply being written is searched as far as it shows.
        let shown = HashMap::from([("a2".to_owned(), "The".to_owned())]);
        assert_eq!(search(&build_index(&record, &shown, &mut cache), "garden").1, 4);
    }
}
