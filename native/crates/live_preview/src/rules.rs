//! Port of `previewDecorations` in src/editor/live-preview.ts, with the
//! helpers it uses: `inlineTags` (src/notes/tags.ts), `highlightRanges`
//! (src/notes/highlight-ranges.ts) and `identifiedBlocks`
//! (src/notes/block-ids.ts).
//!
//! Embeds and block references become [`Widget::Embed`] when
//! `PreviewInput::embeds` is set (live-preview.ts with a media loader).
//!
//! Not ported yet (the Electron editor draws these with other extensions):
//! table and callout block widgets, math and Mermaid previews, live block
//! ids (`BlockReferenceWidget`), reminder chips. Their source shows as text.

use crate::{
    CodeLine, Decorations, DocContext, Guide, LineStyle, ListLine, Mark, MarkStyle, PreviewInput,
    Replacement, SelectionRange, Widget,
};
use markdown::{Node, NodeKind, Tree};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// The text's lines (`crate::line_ranges`), for `text.lineAt`.
struct Lines<'a> {
    ranges: &'a [Range<u32>],
    /// The text's length.
    len: u32,
}

impl Lines<'_> {
    /// `(from, to, number)` of the line containing `pos` (CodeMirror's
    /// `lineAt`: a position at a line's end belongs to that line).
    fn at(&self, pos: u32) -> (u32, u32, usize) {
        let index = self.ranges.partition_point(|line| line.start <= pos).saturating_sub(1);
        let line = &self.ranges[index];
        (line.start, line.end, index)
    }
}

struct Builder<'a> {
    text: &'a str,
    lines: Lines<'a>,
    selections: &'a [SelectionRange],
    active_lines: Vec<(u32, u32)>,
    line_styles: BTreeMap<u32, LineStyle>,
    marks: Vec<Mark>,
    replacements: Vec<Replacement>,
    protected: Vec<(u32, u32)>,
}

impl<'a> Builder<'a> {
    fn slice(&self, from: u32, to: u32) -> &'a str {
        let len = self.text.len() as u32;
        &self.text[from.min(len) as usize..to.min(len) as usize]
    }

    fn char_at(&self, pos: u32) -> Option<u8> {
        self.text.as_bytes().get(pos as usize).copied()
    }

    /// A caret at a boundary can enter hidden syntax; a non-empty selection
    /// only reveals spans it overlaps.
    fn active(&self, from: u32, to: u32) -> bool {
        self.selections.iter().any(|s| {
            if s.is_empty() {
                s.from >= from && s.from <= to
            } else {
                s.from < to && s.to > from
            }
        })
    }

    fn active_line(&self, from: u32, to: u32) -> bool {
        self.active_lines.iter().any(|(lf, lt)| *lf <= to && *lt >= from)
    }

    fn line_style(&mut self, pos: u32) -> &mut LineStyle {
        let (from, _, _) = self.lines.at(pos);
        self.line_styles.entry(from).or_default()
    }

    fn replace(&mut self, from: u32, to: u32, widget: Option<Widget>, persistent: bool) {
        if from >= to || (!persistent && self.active(from, to)) {
            return;
        }
        self.replacements.push(Replacement { from, to, widget });
    }

    fn mark(&mut self, from: u32, to: u32, style: MarkStyle) {
        if from < to {
            self.marks.push(Mark { from, to, style });
        }
    }

    fn monospace(&mut self, pos: u32, kind: CodeLine) {
        self.line_style(pos).code = Some(kind);
        let (from, to, _) = self.lines.at(pos);
        self.mark(from, to, MarkStyle::Mono);
    }

    fn overlaps_protected(&self, from: u32, to: u32) -> bool {
        self.protected.iter().any(|(pf, pt)| from < *pt && to > *pf)
    }

    /// Calls `f` with the start of every line from `from`'s through `to`'s
    /// (`for (pos = lineAt(from).from; pos <= to; pos = lineAt(pos).to + 1)`).
    fn each_line(&self, from: u32, to: u32) -> Vec<u32> {
        let mut result = Vec::new();
        let (mut pos, _, _) = self.lines.at(from);
        while pos <= to && pos <= self.lines.len {
            result.push(pos);
            let (_, line_to, _) = self.lines.at(pos);
            pos = line_to + 1;
        }
        result
    }
}

/// Computes live-preview decorations for `text` and its `tree`.
pub fn preview_decorations(text: &str, tree: &Tree, input: &PreviewInput) -> Decorations {
    if tree.is_empty() {
        return Decorations::default();
    }
    let lines = crate::line_ranges(text);
    let cx = doc_context(text, tree);
    preview_decorations_lines(text, tree, input, &lines, 0..lines.len(), &cx)
}

/// What decorations depend on beyond the block they're in.
pub fn doc_context(text: &str, tree: &Tree) -> DocContext {
    // Frontmatter: `^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)` within 100,000 bytes.
    let frontmatter = frontmatter_len(&text[..floor_boundary(text, 100_000)]);
    // Link reference definitions, for reference links. They are blocks,
    // so only containers are entered; a later one replaces an earlier one
    // as in document order.
    let mut references: HashMap<String, String> = HashMap::new();
    let raw = tree.raw();
    let mut index = 1usize;
    while index < raw.len() {
        let node = tree.node(index as u32);
        match node.kind() {
            NodeKind::Blockquote | NodeKind::BulletList | NodeKind::OrderedList | NodeKind::ListItem => index += 1,
            kind => {
                if kind == NodeKind::LinkReference
                    && let (Some(label), Some(url)) = (node.child(NodeKind::LinkLabel), node.child(NodeKind::URL))
                {
                    let slice = |from: u32, to: u32| &text[from as usize..to as usize];
                    references.insert(normalize_label(slice(label.from() + 1, label.to() - 1)), slice(url.from(), url.to()).to_owned());
                }
                index = raw[index].end as usize;
            }
        }
    }
    let reminder_lines = text.contains(note_model::reminders::REMINDER_PREFIX).then(|| note_model::reminders::literal_lines(text));
    DocContext { frontmatter, references, reminder_lines }
}

/// The top-level blocks starting in `from..=to` (as indices into
/// `Tree::top_level`), and the nodes they hold (indices into `Tree::raw`).
pub fn block_children(tree: &Tree, from: u32, to: u32) -> (Range<usize>, Range<usize>) {
    let raw = tree.raw();
    let top = tree.top_level();
    let first = top.partition_point(|&i| raw[i as usize].from < from);
    let last = top.partition_point(|&i| raw[i as usize].from <= to).max(first);
    let node = |child: usize| top.get(child).map_or(raw.len(), |&i| i as usize);
    (first..last, node(first)..node(last))
}

/// The lines of `text` that lines `range` of `lines` (all of its
/// [`crate::line_ranges`]) cover, from the whole top-level block holding
/// the first to the whole one holding the last: what decorations for those
/// lines depend on, apart from [`DocContext`] and the selection.
pub fn block_lines(tree: &Tree, lines: &[Range<u32>], range: Range<usize>) -> Range<usize> {
    let (mut first, mut last) = (range.start, range.end.max(range.start + 1).min(lines.len()));
    if lines.is_empty() || first >= last {
        return range;
    }
    let raw = tree.raw();
    let top = tree.top_level();
    let line_of = |pos: u32| lines.partition_point(|line| line.start <= pos).saturating_sub(1);
    loop {
        let (from, to) = (lines[first].start, lines[last - 1].end);
        // Top-level blocks overlapping `from..=to` (blocks never share a line,
        // but a block may share none with its neighbours either way).
        let start = top.partition_point(|&i| raw[i as usize].to < from);
        let end = top.partition_point(|&i| raw[i as usize].from <= to);
        let mut grown = (first, last);
        for &i in &top[start..end.max(start)] {
            let node = raw[i as usize];
            grown.0 = grown.0.min(line_of(node.from));
            grown.1 = grown.1.max(line_of(node.to) + 1);
        }
        if grown == (first, last) {
            return first..last;
        }
        (first, last) = grown;
    }
}

/// [`preview_decorations`] for lines `range` of `lines` (all of the text's
/// [`crate::line_ranges`]), which must be whole top-level blocks
/// ([`block_lines`]): every decoration of those lines, exactly as for the
/// whole text with the same `cx` ([`doc_context`]).
pub fn preview_decorations_lines(text: &str, tree: &Tree, input: &PreviewInput, lines: &[Range<u32>], range: Range<usize>, cx: &DocContext) -> Decorations {
    if tree.is_empty() || range.is_empty() {
        return Decorations::default();
    }
    let (span_from, span_to) = (lines[range.start].start, lines[range.end - 1].end);
    let selections: &[SelectionRange] = if input.focused { input.selection } else { &[] };
    let lines = Lines { ranges: lines, len: text.len() as u32 };
    let active_lines = selections
        .iter()
        .map(|s| (lines.at(s.from).0, lines.at(s.to).1))
        .collect();
    let mut b = Builder {
        text,
        lines,
        selections,
        active_lines,
        line_styles: BTreeMap::new(),
        marks: Vec::new(),
        replacements: Vec::new(),
        protected: Vec::new(),
    };
    let frontmatter = cx.frontmatter;
    let references = &cx.references;
    for index in range.clone() {
        let start = b.lines.ranges[index].start;
        if start >= frontmatter {
            break;
        }
        b.monospace(start, CodeLine::Metadata);
    }

    // The top-level blocks starting in the lines, with what they hold.
    let raw = tree.raw();
    let (_, nodes) = block_children(tree, span_from, span_to);
    let mut index = nodes.start;
    while index < nodes.end {
        let node = tree.node(index as u32);
        let skip = visit(&mut b, node, frontmatter, input, references);
        index = if skip { raw[index].end as usize } else { index + 1 };
    }
    let (start, end) = (span_from as usize, span_to as usize);

    if input.embeds {
        // Block references: `[[note#^id]]` previews its block.
        for (from, to, inner) in block_references(text, start, end) {
            if from < frontmatter || b.overlaps_protected(from, to) {
                continue;
            }
            if from > 0 && b.char_at(from - 1) == Some(b'\\') {
                continue;
            }
            let target = format!("brain-block-ref:{}", inner.split('|').next().unwrap_or_default());
            b.replace(
                from,
                to,
                Some(Widget::Embed { target, label: "Block reference".into(), wiki: true }),
                false,
            );
            b.protected.push((from, to));
        }
        // `![[…]]` the parser didn't read as an image.
        for (from, to, inner) in wiki_embeds(text, start, end) {
            if from < frontmatter || b.overlaps_protected(from, to) {
                continue;
            }
            let backslashes = text[..from as usize].bytes().rev().take_while(|c| *c == b'\\').count();
            if backslashes % 2 == 1 {
                continue;
            }
            let (target, label) = inner.split_once('|').unwrap_or((inner, ""));
            b.replace(
                from,
                to,
                Some(Widget::Embed { target: target.to_owned(), label: label.to_owned(), wiki: true }),
                false,
            );
            b.protected.push((from, to));
        }
    }

    // Wiki links (not CommonMark): only in ordinary text, outside code,
    // metadata, HTML and rendered standard links; escaped openers stay literal.
    for (from, to, inner) in wiki_links(text, start, end) {
        if from < frontmatter || b.overlaps_protected(from, to) {
            continue;
        }
        let backslashes = text[..from as usize].bytes().rev().take_while(|c| *c == b'\\').count();
        if backslashes % 2 == 1 {
            continue;
        }
        let mut parts = inner.splitn(3, '|');
        let target = parts.next().unwrap_or_default();
        let label = parts.next().filter(|label| !label.is_empty()).unwrap_or(target);
        b.replace(
            from,
            to,
            Some(Widget::Link {
                from,
                label: label.to_owned(),
                target: format!("brain-note:{}", encode_uri_component(target)),
                tag: None,
            }),
            false,
        );
    }

    for tag in inline_tags(text, tree, frontmatter, start, end) {
        if b.overlaps_protected(tag.from, tag.to) {
            continue;
        }
        if b.slice(tag.from, tag.to).starts_with("#[[") && !b.active(tag.from, tag.to) {
            b.replace(
                tag.from,
                tag.to,
                Some(Widget::Link {
                    from: tag.from,
                    label: format!("#{}", tag.name),
                    target: page_link(&tag.name),
                    tag: Some(tag.name.clone()),
                }),
                false,
            );
        } else {
            b.mark(tag.from, tag.to, MarkStyle::Tag { name: tag.name });
        }
    }

    for (from, to) in highlight_ranges(text, tree, nodes.clone(), start, end) {
        b.mark(from + 2, to - 2, MarkStyle::Highlight);
        if !b.active(from, to) {
            b.replace(from, from + 2, None, true);
            b.replace(to - 2, to, None, true);
        }
    }

    // Committed reminders read as chips; the caret on one shows its source.
    let reminders = match &cx.reminder_lines {
        Some(literal) => note_model::reminders::extract_reminders_in(text, start, end, &|line_start| {
            literal[b.lines.at(line_start as u32).2]
        }),
        None => Vec::new(),
    };
    for reminder in reminders {
        let (from, to) = (reminder.from as u32, reminder.to as u32);
        let head = (note_model::reminders::REMINDER_PREFIX.len() + 1 + reminder.date.len() + 1 + reminder.time.len()) as u32;
        if input.reading {
            reading_reminder(&mut b, from, from + head, to, reminder.date, reminder.time);
            continue;
        }
        if b.overlaps_protected(from, to) || b.active(from, to) {
            continue;
        }
        let has_repeat = reminder.recurrence.is_some();
        b.replace(from, from + head, Some(Widget::Reminder { date: reminder.date, time: reminder.time, recurrence: reminder.recurrence }), false);
        // The `🔁 rule` tail is hidden (the chip shows it), with the space before it.
        let repeat = if has_repeat { b.slice(from, to).rfind('🔁') } else { None };
        if let Some(repeat) = repeat.filter(|r| *r > 0) {
            let at = from + repeat as u32;
            let space = u32::from(b.char_at(at - 1) == Some(b' '));
            b.replace(at - space, to, None, false);
        }
    }

    for block in identified_blocks(text, tree, nodes, start, end) {
        if !b.active_line(block.marker_from, block.marker_to) {
            b.replace(block.marker_from, block.marker_to, None, false);
        }
    }

    finish(b)
}

/// `renderReminders` (src/reminders/render.ts): Reading view's chips come
/// from HTML text nodes, so a head outside code and links is a chip, and a
/// `🔁 rule` joins it only within the same text (up to the next code span or
/// link); the text before the rule stays.
fn reading_reminder(b: &mut Builder, from: u32, head_end: u32, to: u32, date: String, time: String) {
    if b.overlaps_protected(from, head_end) {
        return;
    }
    let node_end = b.protected.iter().filter(|(start, _)| *start >= head_end).map(|(start, _)| *start).min().unwrap_or(to).min(to);
    let line = b.slice(head_end, node_end);
    let repeat = line.find('🔁');
    let recurrence = repeat.map(|r| line[r + '🔁'.len_utf8()..].trim().to_string()).filter(|r| !r.is_empty());
    b.replace(from, head_end, Some(Widget::Reminder { date, time, recurrence: recurrence.clone() }), true);
    if recurrence.is_some() {
        let kept = line[..repeat.unwrap()].trim_end().len() as u32;
        b.replace(head_end + kept, node_end, None, true);
    }
}

/// One node of the tree walk. Returns whether to skip its children.
fn visit(
    b: &mut Builder,
    node: Node,
    frontmatter: u32,
    input: &PreviewInput,
    references: &HashMap<String, String>,
) -> bool {
    use NodeKind::*;
    let (base_depth, focus_anchor) = (input.base_depth, input.focus_anchor);
    let (kind, from, to) = (node.kind(), node.from(), node.to());
    if kind != Document && to <= frontmatter {
        return true;
    }
    match kind {
        InlineMath | MathBlock => {
            b.protected.push((from, to));
            return true;
        }
        FencedCode | CodeBlock | HTMLBlock | Table => {
            b.protected.push((from, to));
            // The parser can classify extra spaces on an empty list item as empty code.
            if kind == CodeBlock && b.slice(from, to).trim().is_empty() {
                return true;
            }
            let line_kind = if kind == Table {
                CodeLine::TableSource
            } else {
                CodeLine::Code
            };
            for pos in b.each_line(from, to) {
                b.monospace(pos, line_kind);
            }
            if kind == FencedCode && !b.active(from, to) {
                let (first_from, first_to, first_number) = b.lines.at(from);
                let (last_from, last_to, last_number) = b.lines.at(to);
                b.replace(first_from, first_to, None, false);
                b.line_style(first_from).code_edge = true;
                if last_number != first_number && is_fence_line(b.slice(last_from, last_to)) {
                    b.replace(last_from, last_to, None, false);
                    b.line_style(last_from).code_edge = true;
                }
            }
            return true;
        }
        _ => {}
    }
    if kind == InlineCode {
        b.mark(from, to, MarkStyle::InlineCode);
        b.protected.push((from, to));
    }
    if let Some(level) = heading_level(kind) {
        b.line_style(from).heading = Some(level);
    }
    if kind == HeaderMark {
        let (_, line_to, _) = b.lines.at(from);
        if !b.active_line(from, to) {
            let end = (to + u32::from(b.char_at(to) == Some(b' '))).min(line_to);
            b.replace(from, end, None, true);
        }
    }
    match kind {
        StrongEmphasis => b.mark(from, to, MarkStyle::Strong),
        Emphasis => b.mark(from, to, MarkStyle::Emphasis),
        Strikethrough => b.mark(from, to, MarkStyle::Strike),
        _ => {}
    }
    if matches!(kind, EmphasisMark | StrikethroughMark | CodeMark) {
        let (span_from, span_to) = node.parent().map(|p| (p.from(), p.to())).unwrap_or((from, to));
        if !b.active(span_from, span_to) {
            b.replace(from, to, None, true);
        }
    }
    if kind == Blockquote {
        for pos in b.each_line(from, to) {
            b.line_style(pos).quote = true;
        }
    }
    if kind == QuoteMark && !b.active_line(from, to) {
        let end = to + u32::from(b.char_at(to) == Some(b' '));
        b.replace(from, end, None, true);
    }
    if kind == ListItem {
        list_item(b, node, base_depth, focus_anchor, !input.reading);
    }
    // A bare marker being written (`-` with nothing after it, not even
    // the separator) stays a plain `-` where the bullet would be, so the
    // space that follows visibly makes the bullet (Macklin, October 20,
    // 2026: "the space should never feel eaten"). Anything else typed
    // there gets the separator itself (`editor_core::lists`).
    if kind == ListMark && !input.reading && bare_marker(b, to) {
        b.protected.push((from, to));
    } else if kind == ListMark {
        let (line_from, line_to, _) = b.lines.at(from);
        let style = b.line_styles.entry(line_from).or_default();
        if style.list.is_none() {
            // `lp-list` without the ListItem's variables: CSS defaults.
            style.list = Some(ListLine {
                indent: 0.,
                marker_width: 20.,
                continuation: false,
            });
        }
        let rest = b.slice(to, line_to);
        let space = rest.bytes().take_while(|c| *c == b' ' || *c == b'\t').count() as u32;
        if is_task_rest(rest) {
            b.replace(from, to + space, None, true);
        } else {
            // Only the required separator belongs to the marker; extra spaces are editable text.
            let end = to + space.min(1);
            let marker = b.slice(from, to);
            let number = marker
                .bytes()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
                .then(|| marker.to_owned());
            b.replace(from, end, Some(Widget::Bullet { position: end, number }), true);
        }
    }
    if kind == TaskMarker {
        let (_, line_to, _) = b.lines.at(to);
        let checked = b.slice(from, to).bytes().any(|c| c == b'x' || c == b'X');
        let space = u32::from(matches!(b.char_at(to), Some(b' ') | Some(b'\t')));
        b.replace(from, to + space, Some(Widget::Checkbox { from, checked }), true);
        if checked {
            b.mark(to + space, line_to, MarkStyle::TaskDone);
        }
    }
    if kind == HorizontalRule {
        b.replace(from, to, Some(Widget::Rule), false);
    }
    if kind == Link || kind == Autolink {
        return link(b, node, references);
    }
    if kind == URL
        && !node
            .parent()
            .is_some_and(|p| matches!(p.kind(), Link | Autolink | Image | LinkReference))
    {
        let target = b.slice(from, to);
        if starts_with_ignore_case(target, "http://") || starts_with_ignore_case(target, "https://") {
            let target = target.to_owned();
            b.replace(
                from,
                to,
                Some(Widget::Link {
                    from,
                    label: target.clone(),
                    target,
                    tag: None,
                }),
                false,
            );
        }
        b.protected.push((from, to));
        return true;
    }
    if kind == Image {
        if input.embeds && b.lines.at(from).2 == b.lines.at(to).2 {
            image(b, node, references);
        }
        b.protected.push((from, to));
        return true;
    }
    if kind == HTMLTag {
        b.protected.push((from, to));
        return true;
    }
    false
}

/// Whether the list marker ending at `to` ends its line: no separator,
/// no text.
fn bare_marker(b: &Builder, to: u32) -> bool {
    to == b.lines.at(to).1
}

fn list_item(b: &mut Builder, node: Node, base_depth: u32, focus_anchor: Option<u32>, literal_bare: bool) {
    use NodeKind::*;
    let Some(marker) = node.child(ListMark) else {
        return;
    };
    let bare = literal_bare && bare_marker(b, marker.to());
    let (first_from, first_to, _) = b.lines.at(marker.from());
    if !b.slice(first_from, marker.from()).chars().all(char::is_whitespace) {
        return;
    }
    let depth = node.ancestors().filter(|n| n.is(ListItem)).count() as u32;
    let depth = depth.saturating_sub(base_depth);
    let marker_text = b.slice(marker.from(), marker.to());
    let task = is_task_rest(b.slice(marker.to(), b.lines.at(marker.to()).1));
    let width = if bare {
        // The plain marker text starts where the bullet would be.
        0.
    } else if task {
        24.
    } else {
        // In f64, as JavaScript computes it (3 * 9.6 + 4 is 32.8, not 32.800003).
        (marker_text.len() as f64 * 9.6 + 4.).max(20.) as f32
    };
    let list = ListLine {
        indent: depth as f32 * 30.,
        marker_width: width,
        continuation: false,
    };
    b.line_styles.entry(first_from).or_default().list = Some(list);
    let _ = first_to;
    // Outline guides belong to a parent's child region, not its siblings.
    for children in node.children().filter(|c| c.is(BulletList) || c.is(OrderedList)) {
        if focus_anchor.is_some_and(|anchor| marker.from() < anchor) {
            continue;
        }
        let child_start = b.lines.at(children.from()).0;
        let child_end = b.lines.at(children.to()).0;
        let mut pos = child_start;
        while pos <= child_end {
            let guide = Guide {
                x: depth as f32 * 30. + 7.5,
                anchor: marker.from(),
                first: pos == child_start,
                last: pos == child_end,
            };
            b.line_styles.entry(pos).or_default().guides.push(guide);
            pos = b.lines.at(pos).1 + 1;
        }
    }
    b.replace(first_from, marker.from(), None, true);
    for paragraph in node.children().filter(|c| c.is(Paragraph) || c.is(Task)) {
        let mut pos = b.lines.at(paragraph.from()).0;
        while pos <= paragraph.to() {
            let (line_from, line_to, _) = b.lines.at(pos);
            if line_from != first_from {
                b.line_styles.entry(line_from).or_default().list = Some(ListLine {
                    continuation: true,
                    ..list
                });
                let indent = b
                    .slice(line_from, line_to)
                    .bytes()
                    .take_while(|c| *c == b' ' || *c == b'\t')
                    .count() as u32;
                b.replace(line_from, line_from + indent, None, true);
            }
            pos = line_to + 1;
        }
    }
}

/// Markdown links and autolinks. Returns whether to skip the children.
fn link(b: &mut Builder, node: Node, references: &HashMap<String, String>) -> bool {
    use NodeKind::*;
    let (from, to) = (node.from(), node.to());
    let url = node.child(URL);
    // The inner `[x]` of a wiki link `[[x]]`.
    if url.is_none() && from > 0 && b.char_at(from - 1) == Some(b'[') && b.char_at(to) == Some(b']') {
        return true;
    }
    if b.active(from, to) || b.lines.at(from).2 != b.lines.at(to).2 {
        return false;
    }
    let marks: Vec<_> = node.children_of(LinkMark).collect();
    let reference = node.child(LinkLabel);
    let label = if node.is(Autolink) {
        b.slice(from + 1, to - 1).to_owned()
    } else {
        b.slice(from + 1, marks.get(1).map(|m| m.from()).unwrap_or(to - 1)).to_owned()
    };
    let reference_name = reference
        .map(|r| b.slice(r.from() + 1, r.to() - 1).to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| label.clone());
    let target = match url {
        Some(url) => Some(b.slice(url.from(), url.to()).to_owned()),
        None => references.get(&normalize_label(&reference_name)).cloned(),
    };
    let Some(target) = target.filter(|t| !t.is_empty()) else {
        return false;
    };
    let mut target = unescape_target(target.trim_start_matches('<').trim_end_matches('>'));
    if node.is(Autolink) && !has_scheme(&target) {
        target = format!("mailto:{target}");
    }
    b.replace(
        from,
        to,
        Some(Widget::Link {
            from,
            label,
            target,
            tag: None,
        }),
        false,
    );
    b.protected.push((from, to));
    true
}

/// An `Image` node as an embed: `![[file|label]]` or `![label](target)`
/// (with reference definitions for `![label][ref]`).
fn image(b: &mut Builder, node: Node, references: &HashMap<String, String>) {
    use NodeKind::*;
    let (from, to) = (node.from(), node.to());
    let source = b.slice(from, to);
    let marks: Vec<_> = node.children_of(LinkMark).collect();
    // `.replace(/\\([\\[\]])/g, '$1')`.
    let mut label = String::new();
    let mut chars = b.slice(from + 2, marks.get(1).map(|m| m.from()).unwrap_or(to)).chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.peek(), Some('\\' | '[' | ']')) {
            label.push(chars.next().expect("peeked"));
        } else {
            label.push(c);
        }
    }
    // `/^!\[\[([^\]\n]+)\]\]$/`.
    let wiki = source
        .strip_prefix("![[")
        .and_then(|rest| rest.strip_suffix("]]"))
        .filter(|inner| !inner.is_empty() && !inner.contains([']', '\n']));
    if let Some(inner) = wiki {
        let (target, label) = inner.split_once('|').unwrap_or((inner, ""));
        let widget = Widget::Embed { target: target.to_owned(), label: label.to_owned(), wiki: true };
        b.replace(from, to, Some(widget), false);
        return;
    }
    let reference_name = node
        .child(LinkLabel)
        .map(|r| b.slice(r.from() + 1, r.to() - 1).to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| label.clone());
    let target = match node.child(URL) {
        Some(url) => Some(b.slice(url.from(), url.to()).to_owned()),
        None => references.get(&normalize_label(&reference_name)).cloned(),
    };
    let Some(target) = target.filter(|t| !t.is_empty()) else { return };
    let target = unescape_target(strip_angle(&target));
    b.replace(from, to, Some(Widget::Embed { target, label, wiki: false }), false);
}

/// `.replace(/^<|>$/g, '')`.
fn strip_angle(target: &str) -> &str {
    let target = target.strip_prefix('<').unwrap_or(target);
    target.strip_suffix('>').unwrap_or(target)
}

/// Sorts, merges overlapping hidden ranges (keeping the first widget), and
/// sorts marks: the result `Decorations` promises.
fn finish(b: Builder) -> Decorations {
    let mut replacements = b.replacements;
    replacements.sort_by(|a, c| a.from.cmp(&c.from).then(c.to.cmp(&a.to)));
    let mut merged: Vec<Replacement> = Vec::with_capacity(replacements.len());
    for replacement in replacements {
        if let Some(last) = merged.last_mut()
            && replacement.from < last.to
        {
            last.to = last.to.max(replacement.to);
            continue;
        }
        merged.push(replacement);
    }
    let mut marks = b.marks;
    marks.sort_by_key(|m| (m.from, std::cmp::Reverse(m.to)));
    Decorations {
        lines: b.line_styles,
        marks,
        replacements: merged,
    }
}

fn heading_level(kind: NodeKind) -> Option<u8> {
    use NodeKind::*;
    Some(match kind {
        ATXHeading1 | SetextHeading1 => 1,
        ATXHeading2 | SetextHeading2 => 2,
        ATXHeading3 => 3,
        ATXHeading4 => 4,
        ATXHeading5 => 5,
        ATXHeading6 => 6,
        _ => return None,
    })
}

/// `/^\s+\[[ xX]\]/` on the rest of a marker's line.
fn is_task_rest(rest: &str) -> bool {
    let trimmed = rest.trim_start();
    trimmed.len() < rest.len()
        && trimmed.len() >= 3
        && trimmed.as_bytes()[0] == b'['
        && matches!(trimmed.as_bytes()[1], b' ' | b'x' | b'X')
        && trimmed.as_bytes()[2] == b']'
}

/// `/^\s*(`{3,}|~{3,})\s*$/`.
fn is_fence_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 3
        && (trimmed.bytes().all(|c| c == b'`') || trimmed.bytes().all(|c| c == b'~'))
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// `/^[a-z][a-z\d+.-]*:/i`.
fn has_scheme(target: &str) -> bool {
    let mut chars = target.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

/// `target.replace(/\\([\\()[\] ])/g, '$1')`.
fn unescape_target(target: &str) -> String {
    let mut out = String::with_capacity(target.len());
    let mut chars = target.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.peek(), Some('\\' | '(' | ')' | '[' | ']' | ' ')) {
            out.push(chars.next().expect("peeked"));
        } else {
            out.push(c);
        }
    }
    out
}

/// `label.trim().replace(/\s+/g, ' ').toLowerCase()`.
fn normalize_label(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Length of a leading `---` frontmatter block, or 0: the regex
/// `^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)`. The closing fence must start a
/// line after the opening one.
fn frontmatter_len(text: &str) -> u32 {
    let (rest, offset) = if let Some(rest) = text.strip_prefix("---\n") {
        (rest, 4)
    } else if let Some(rest) = text.strip_prefix("---\r\n") {
        (rest, 5)
    } else {
        return 0;
    };
    let mut pos = 0;
    while let Some(newline) = rest[pos..].find('\n') {
        let line = pos + newline + 1;
        if rest[line..].starts_with("---") {
            let after = line + 3;
            let tail = &rest[after..];
            if tail.starts_with("\r\n") {
                return (offset + after + 2) as u32;
            }
            if tail.starts_with('\n') {
                return (offset + after + 1) as u32;
            }
            if tail.is_empty() {
                return (offset + after) as u32;
            }
        }
        pos = line;
    }
    0
}

/// `(?<![!#])\[\[([^\]\n]+)\]\]` matches in the whole lines
/// `text[start..end]`: `(from, to, inner)`. Matches lie within a line.
fn wiki_links(text: &str, start: usize, end: usize) -> Vec<(u32, u32, &str)> {
    let bytes = text.as_bytes();
    let mut result = Vec::new();
    let mut at = start;
    while let Some(found) = text[at..end].find("[[") {
        let from = at + found;
        if from > 0 && matches!(bytes[from - 1], b'!' | b'#') {
            at = from + 1;
            continue;
        }
        let inner_start = from + 2;
        let inner_len = text[inner_start..]
            .bytes()
            .take_while(|c| *c != b']' && *c != b'\n')
            .count();
        let inner_end = inner_start + inner_len;
        if inner_len > 0 && text[inner_end..].starts_with("]]") {
            result.push((from as u32, (inner_end + 2) as u32, &text[inner_start..inner_end]));
            at = inner_end + 2;
        } else {
            at = from + 1;
        }
    }
    result
}

/// `/(?<![!#])\[\[([^\]\n|]*#\^[A-Za-z0-9-]+)\]\]/g` matches in the whole
/// lines `text[start..end]`: `(from, to, inner)`.
fn block_references(text: &str, start: usize, end: usize) -> Vec<(u32, u32, &str)> {
    let bytes = text.as_bytes();
    let mut result = Vec::new();
    let mut at = start;
    while let Some(found) = text[at..end].find("[[") {
        let from = at + found;
        if from > 0 && matches!(bytes[from - 1], b'!' | b'#') {
            at = from + 1;
            continue;
        }
        let inner_start = from + 2;
        let inner_len = text[inner_start..]
            .bytes()
            .take_while(|c| !matches!(c, b']' | b'\n' | b'|'))
            .count();
        let inner_end = inner_start + inner_len;
        let inner = &text[inner_start..inner_end];
        let id = inner.bytes().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == b'-').count();
        if id > 0 && inner[..inner.len() - id].ends_with("#^") && text[inner_end..].starts_with("]]") {
            result.push((from as u32, (inner_end + 2) as u32, inner));
            at = inner_end + 2;
        } else {
            at = from + 1;
        }
    }
    result
}

/// `/!\[\[([^\]\n]+)\]\]/g` matches in the whole lines `text[start..end]`:
/// `(from, to, inner)`.
fn wiki_embeds(text: &str, start: usize, end: usize) -> Vec<(u32, u32, &str)> {
    let mut result = Vec::new();
    let mut at = start;
    while let Some(found) = text[at..end].find("![[") {
        let from = at + found;
        let inner_start = from + 3;
        let inner_len = text[inner_start..].bytes().take_while(|c| *c != b']' && *c != b'\n').count();
        let inner_end = inner_start + inner_len;
        if inner_len > 0 && text[inner_end..].starts_with("]]") {
            result.push((from as u32, (inner_end + 2) as u32, &text[inner_start..inner_end]));
            at = inner_end + 2;
        } else {
            at = from + 1;
        }
    }
    result
}

/// `encodeURIComponent`.
fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `pageLink` in src/notes/page-names.ts.
fn page_link(name: &str) -> String {
    format!("brain-note:{}", encode_uri_component(&name.replace('%', "%25")))
}

/// `pageName` in src/notes/page-names.ts.
fn page_name(value: &str) -> Option<String> {
    let mut name = value.trim();
    name = name.strip_prefix('#').unwrap_or(name);
    let mut name = name.to_owned();
    if name.starts_with("[[") && name.ends_with("]]") && name.len() >= 4 {
        name = name[2..name.len() - 2].trim().to_owned();
    }
    if name.is_empty()
        || name.chars().count() > 240
        || name
            .chars()
            .any(|c| matches!(c, '[' | ']' | '#' | '|' | '\\') || (c as u32) < 0x20 || c as u32 == 0x7f)
        || name
            .trim_start_matches('/')
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    Some(name)
}

struct InlineTag {
    name: String,
    from: u32,
    to: u32,
}

/// Port of `inlineTags` (src/notes/tags.ts), for the whole lines
/// `text[start..end]` (tags lie within a line, and `(?m)^` matches at a
/// line start as it would in the whole text).
fn inline_tags(text: &str, tree: &Tree, frontmatter: u32, start: usize, end: usize) -> Vec<InlineTag> {
    use std::sync::OnceLock;
    let lines = &text[start..end];
    if !lines.contains('#') {
        return Vec::new();
    }
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        regex::Regex::new(r"(?m)(?:^|[\s(\[{>*_~])#(\[\[[^\]\n]+\]\]|[\p{L}\p{M}\p{N}\p{S}\x{200D}_/-]+)")
            .expect("tag pattern")
    });
    let blocked = |kind: NodeKind| {
        use NodeKind::*;
        matches!(
            kind,
            InlineCode | FencedCode | CodeBlock | Link | Image | Autolink | URL | HTMLBlock | HTMLTag | LinkReference
        )
    };
    let mut result = Vec::new();
    // JS `matchAll` with a consumed leading character: matches don't overlap.
    for captures in pattern.captures_iter(lines) {
        let whole = captures.get(0).expect("match");
        let name_match = captures.get(1).expect("group");
        let mut to = (start + whole.end()) as u32;
        let from = to - name_match.as_str().len() as u32 - 1;
        if from < frontmatter {
            continue;
        }
        let end = tree.resolve_inner(to - 1, 1);
        if end.is(NodeKind::EmphasisMark) && end.from() > from {
            to = end.from();
        }
        let start = tree.resolve_inner(from + 1, 1);
        let excluded = std::iter::once(start).chain(start.ancestors()).any(|n| blocked(n.kind()));
        let line_start = text[..from as usize].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let before = &text[line_start..from as usize];
        let open_wiki = before
            .rfind("[[")
            .is_some_and(|i| !before[i + 2..].contains(']'));
        if let Some(name) = page_name(&text[from as usize + 1..to as usize])
            && !excluded
            && !open_wiki
        {
            result.push(InlineTag { name, from, to });
        }
    }
    result
}

/// Port of `highlightRanges` (src/notes/highlight-ranges.ts): `==` pairs,
/// matched independently within each text block so they may cross emphasis.
/// Only the blocks among `nodes` (whole top-level blocks, in the lines
/// `text[start..end]`) are looked at.
fn highlight_ranges(text: &str, tree: &Tree, nodes: Range<usize>, start: usize, end: usize) -> Vec<(u32, u32)> {
    use NodeKind::*;
    let mut ranges = Vec::new();
    if !text[start..end].contains("==") {
        return ranges;
    }
    let raw = tree.raw();
    let bytes = text.as_bytes();
    let is_space = |b: u8| b.is_ascii_whitespace();
    let mut index = nodes.start;
    while index < nodes.end {
        let node = tree.node(index as u32);
        let kind = node.kind();
        if matches!(kind, FencedCode | CodeBlock | HTMLBlock | MathBlock) {
            index = raw[index].end as usize;
            continue;
        }
        let block = matches!(kind, Paragraph | Task | TableCell) || heading_level(kind).is_some();
        if !block {
            index += 1;
            continue;
        }
        // Excluded inline ranges (the TS lists `MathInline`, which isn't a
        // node name, so inline math is not excluded; kept as is).
        let mut excluded: Vec<(u32, u32)> = Vec::new();
        let mut child = index;
        let end = raw[index].end as usize;
        while child < end {
            let n = tree.node(child as u32);
            if matches!(n.kind(), InlineCode | Image | URL | Autolink | LinkReference | LinkLabel | MathBlock) {
                excluded.push((n.from(), n.to()));
                child = raw[child].end as usize;
            } else {
                child += 1;
            }
        }
        let (from, to) = (node.from() as usize, node.to() as usize);
        let mut opening: Option<usize> = None;
        let mut skip = 0usize;
        let mut search = from;
        while let Some(found) = text[search..to].find("==") {
            let at = search + found;
            search = at + 2;
            while skip < excluded.len() && excluded[skip].1 as usize <= at {
                skip += 1;
            }
            if excluded.get(skip).is_some_and(|e| e.0 as usize <= at)
                || (at > 0 && bytes[at - 1] == b'=')
                || bytes.get(at + 2) == Some(&b'=')
            {
                // `matchAll` would continue right after this match.
                continue;
            }
            let backslashes = text[from..at].bytes().rev().take_while(|c| *c == b'\\').count();
            if backslashes % 2 == 1 {
                continue;
            }
            let can_close = at > from && !is_space(bytes[at - 1]);
            if let (Some(open), true) = (opening, can_close) {
                ranges.push((open as u32, at as u32 + 2));
                opening = None;
            } else if at + 2 < to && !is_space(bytes[at + 2]) {
                opening = Some(at);
            }
        }
        index = raw[index].end as usize;
    }
    ranges.sort_unstable();
    ranges
}

struct IdentifiedBlock {
    marker_from: u32,
    marker_to: u32,
}

/// The markers of `identifiedBlocks` (src/notes/block-ids.ts): trailing
/// `^id` runs on paragraphs, tasks and headings, among `nodes` (whole
/// top-level blocks, in the lines `text[start..end]`).
fn identified_blocks(text: &str, tree: &Tree, nodes: Range<usize>, start: usize, end: usize) -> Vec<IdentifiedBlock> {
    use NodeKind::*;
    let mut blocks = Vec::new();
    if !text[start..end].contains('^') {
        return blocks;
    }
    let raw = tree.raw();
    let mut index = nodes.start;
    while index < nodes.end {
        let node = tree.node(index as u32);
        let kind = node.kind();
        if matches!(kind, FencedCode | CodeBlock | HTMLBlock | InlineCode | Link | Image) {
            index = raw[index].end as usize;
            continue;
        }
        if matches!(kind, Paragraph | Task) || heading_level(kind).is_some() {
            let slice = &text[node.from() as usize..node.to() as usize];
            if let Some(tail_start) = trailing_ids(slice) {
                let tail = &slice[tail_start..];
                let mut at = 0;
                while let Some(found) = tail[at..].find('^') {
                    let start = at + found;
                    let id_len = tail[start + 1..]
                        .bytes()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == b'-')
                        .count();
                    if id_len > 0 {
                        let marker_from = node.from() + (tail_start + start) as u32;
                        blocks.push(IdentifiedBlock {
                            marker_from,
                            marker_to: marker_from + 1 + id_len as u32,
                        });
                    }
                    at = start + 1 + id_len;
                }
            }
        }
        index += 1;
    }
    blocks
}

/// Start of `/(?:^|[ \t\n])(?:\^[A-Za-z0-9-]+[ \t]*)+$/` in `text`: the index
/// of the match (including its leading separator, as in the TS).
fn trailing_ids(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    let mut start_of_run = None;
    loop {
        // Optional trailing spaces/tabs.
        let mut i = end;
        while i > 0 && matches!(bytes[i - 1], b' ' | b'\t') {
            i -= 1;
        }
        // An id: [A-Za-z0-9-]+ preceded by '^'.
        let mut j = i;
        while j > 0 && (bytes[j - 1].is_ascii_alphanumeric() || bytes[j - 1] == b'-') {
            j -= 1;
        }
        if j == i || j == 0 || bytes[j - 1] != b'^' {
            break;
        }
        start_of_run = Some(j - 1);
        end = j - 1;
    }
    let run = start_of_run?;
    if run == 0 {
        Some(0)
    } else if matches!(bytes[run - 1], b' ' | b'\t' | b'\n') {
        Some(run - 1)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_detection() {
        assert_eq!(frontmatter_len("---\na: 1\n---\nbody"), 13);
        assert_eq!(frontmatter_len("---\na: 1\n---"), 12);
        assert_eq!(frontmatter_len("--- \na\n---\n"), 0);
        assert_eq!(frontmatter_len("---\nno close"), 0);
    }

    #[test]
    fn wiki_link_matches() {
        let text = "a [[x|y]] ![[img]] #[[t]] [[open";
        let links = wiki_links(text, 0, text.len());
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].2, "x|y");
    }

    #[test]
    fn trailing_id_runs() {
        assert_eq!(trailing_ids("text ^abc"), Some(4));
        assert_eq!(trailing_ids("text ^a ^b "), Some(4));
        assert_eq!(trailing_ids("^abc"), Some(0));
        assert_eq!(trailing_ids("text^abc"), None);
        assert_eq!(trailing_ids("text"), None);
    }

    #[test]
    fn uri_encoding() {
        assert_eq!(encode_uri_component("a b/c"), "a%20b%2Fc");
    }
}
