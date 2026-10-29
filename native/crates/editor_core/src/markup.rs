//! Ports of `@codemirror/lang-markdown`'s `insertNewlineContinueMarkupCommand`
//! and `deleteMarkupBackward` (MIT, Marijn Haverbeke; version 6.5.2 in
//! `node_modules`), and of `@codemirror/commands`' `insertNewlineAndIndent`
//! as it behaves for Markdown, whose indentation service returns `null`.
//!
//! Continuing markup carries list markers and blockquote `>`s onto the new
//! line; on an empty item it removes one level instead.

use markdown::{Node, NodeKind, Tree};

use crate::change::ChangeSpec;
use crate::doc::Line;
use crate::selection::EditorSelection;
use crate::state::{EditorState, RangeChange, Transaction};
use crate::text::{
    blanks_end, char_at, char_before, count_column, floor_boundary, is_blank, js_slice, js_space,
    leading_space,
};

fn from(node: Node<'_>) -> usize {
    node.from() as usize
}

fn to(node: Node<'_>) -> usize {
    node.to() as usize
}

/// `/^[\s>]*$/`.
fn only_space_or_quote(s: &str) -> bool {
    s.chars().all(|c| c == '>' || js_space(c))
}

/// One level of block markup on the cursor's line (`Context`).
struct Context<'t> {
    /// The `Blockquote`, or the list for a list item.
    node: Node<'t>,
    from: usize,
    to: usize,
    space_before: String,
    space_after: String,
    /// `>`, the bullet (with `[ ]` for tasks) or the ordered delimiter.
    ty: String,
    item: Option<Node<'t>>,
}

impl Context<'_> {
    fn blank(&self, max_width: Option<isize>, trailing: bool) -> String {
        let mut result = self.space_before.clone();
        if self.node.is(NodeKind::Blockquote) {
            result.push('>');
        }
        if let Some(width) = max_width {
            while (result.len() as isize) < width {
                result.push(' ');
            }
            return result;
        }
        let pad = self.to as isize
            - self.from as isize
            - result.len() as isize
            - self.space_after.len() as isize;
        for _ in 0..pad.max(0) {
            result.push(' ');
        }
        if trailing {
            result.push_str(&self.space_after);
        }
        result
    }

    fn marker(&self, text: &str, add: i64) -> String {
        let number = if self.node.is(NodeKind::OrderedList) {
            self.item
                .and_then(|item| item_number(item, text))
                .map(|(_, _, n)| (n + add).to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        format!(
            "{}{number}{}{}",
            self.space_before, self.ty, self.space_after
        )
    }
}

/// `itemNumber`: `/^(\s*)(\d+)(?=[.)])/` on the ten bytes at the item:
/// (length of the leading space, end of the digits, the number).
fn item_number(item: Node<'_>, text: &str) -> Option<(usize, usize, i64)> {
    let start = from(item);
    let slice = &text[start..floor_boundary(text, start + 10)];
    let space = leading_space(slice);
    let digits = slice[space..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 || !matches!(slice.as_bytes().get(space + digits), Some(b'.' | b')')) {
        return None;
    }
    let number = slice[space..space + digits].parse().unwrap_or(i64::MAX / 2);
    Some((space, space + digits, number))
}

/// `getContext`: the list items and blockquotes around `node`, outermost
/// first; nothing inside fenced code.
fn get_context<'t>(node: Node<'t>, state: &EditorState) -> Vec<Context<'t>> {
    let mut nodes = vec![];
    for cur in std::iter::once(node).chain(node.ancestors()) {
        if cur.is(NodeKind::FencedCode) {
            return vec![];
        }
        if cur.is(NodeKind::ListItem) || cur.is(NodeKind::Blockquote) {
            nodes.push(cur);
        }
    }
    let mut context = vec![];
    for &node in nodes.iter().rev() {
        let line = state.line_at(from(node));
        let start = from(node) - line.from;
        let text = &state.line_text(line)[start..];
        let bytes = text.as_bytes();
        let parent = node.parent();
        if node.is(NodeKind::Blockquote) {
            // /^ *>( ?)/
            let spaces = bytes.iter().take_while(|&&b| b == b' ').count();
            if bytes.get(spaces) == Some(&b'>') {
                let after = usize::from(bytes.get(spaces + 1) == Some(&b' '));
                let len = spaces + 1 + after;
                context.push(Context {
                    node,
                    from: start,
                    to: start + len,
                    space_before: String::new(),
                    space_after: " ".repeat(after),
                    ty: ">".into(),
                    item: None,
                });
            }
        } else if let Some(list) = parent.filter(|p| p.is(NodeKind::OrderedList)) {
            // /^( *)\d+([.)])( *)/
            let spaces = bytes.iter().take_while(|&&b| b == b' ').count();
            let digits = bytes[spaces..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if digits > 0 && matches!(bytes.get(spaces + digits), Some(b'.' | b')')) {
                let delim = spaces + digits;
                let after_len = bytes[delim + 1..]
                    .iter()
                    .take_while(|&&b| b == b' ')
                    .count();
                let (mut after, mut len) = (after_len, delim + 1 + after_len);
                if after >= 4 {
                    after -= 4;
                    len -= 4;
                }
                context.push(Context {
                    node: list,
                    from: start,
                    to: start + len,
                    space_before: " ".repeat(spaces),
                    space_after: " ".repeat(after),
                    ty: text[delim..delim + 1].to_string(),
                    item: Some(node),
                });
            }
        } else if let Some(list) = parent.filter(|p| p.is(NodeKind::BulletList)) {
            // /^( *)([-+*])( {1,4}\[[ xX]\])?( +)/
            let spaces = bytes.iter().take_while(|&&b| b == b' ').count();
            if matches!(bytes.get(spaces), Some(b'-' | b'+' | b'*')) {
                let mark = spaces + 1;
                let pad = bytes[mark..].iter().take_while(|&&b| b == b' ').count();
                let task_end = (1..=4).contains(&pad)
                    && crate::text::checkbox_at(text, mark + pad)
                    && bytes.get(mark + pad + 3) == Some(&b' ');
                let (task, rest) = if task_end {
                    (Some(&text[mark..mark + pad + 3]), mark + pad + 3)
                } else {
                    (None, mark)
                };
                let after_len = bytes[rest..].iter().take_while(|&&b| b == b' ').count();
                if after_len > 0 {
                    let (mut after, mut len) = (after_len, rest + after_len);
                    if after > 4 {
                        after -= 4;
                        len -= 4;
                    }
                    let mut ty = text[spaces..mark].to_string();
                    if let Some(task) = task {
                        ty.push_str(&task.replacen(['x', 'X'], " ", 1));
                    }
                    context.push(Context {
                        node: list,
                        from: start,
                        to: start + len,
                        space_before: " ".repeat(spaces),
                        space_after: " ".repeat(after),
                        ty,
                        item: Some(node),
                    });
                }
            }
        }
    }
    context
}

/// `renumberList`: renumber the items after `after` that continue its
/// sequence, shifted by `offset`.
fn renumber_list(after: Node<'_>, text: &str, changes: &mut Vec<ChangeSpec>, offset: i64) {
    let mut prev: i64 = -1;
    let mut node = after;
    loop {
        if node.is(NodeKind::ListItem) {
            let Some((space, end, number)) = item_number(node, text) else {
                return;
            };
            if prev >= 0 {
                if number != prev + 1 {
                    return;
                }
                changes.push(ChangeSpec::replace(
                    from(node) + space,
                    from(node) + end,
                    (prev + 2 + offset).to_string(),
                ));
            }
            prev = number;
        }
        match node.next_sibling() {
            Some(next) => node = next,
            None => break,
        }
    }
}

/// `normalizeIndent`: with a tab indent unit, leading spaces become tabs.
fn normalize_indent(content: String, state: &EditorState) -> String {
    let blank = blanks_end(&content, 0);
    if blank == 0 || state.config().indent_unit != "\t" {
        return content;
    }
    let mut col = count_column(&content, 4, blank);
    let mut space = String::new();
    while col > 0 {
        if col >= 4 {
            space.push('\t');
            col -= 4;
        } else {
            space.push(' ');
            col -= 1;
        }
    }
    space + &content[blank..]
}

/// `nonTightList`: a list with a blank line between its first two items.
fn non_tight_list(node: Node<'_>, state: &EditorState) -> bool {
    if !node.is(NodeKind::OrderedList) && !node.is(NodeKind::BulletList) {
        return false;
    }
    let (Some(first), Some(second)) = (node.first_child(), second_item(node)) else {
        return false;
    };
    let line1 = state.line_at(to(first));
    let line2 = state.line_at(from(second));
    let empty = only_space_or_quote(state.line_text(line1));
    line1.number + usize::from(!empty) < line2.number
}

/// `node.getChild("ListItem", "ListItem")`: the second item.
fn second_item(list: Node<'_>) -> Option<Node<'_>> {
    list.children_of(NodeKind::ListItem).nth(1)
}

/// `blankLine`: the continuation markup for an empty line in the list.
fn blank_line(context: &[Context<'_>], state: &EditorState, line: Line) -> String {
    let text = state.line_text(line);
    let mut insert = String::new();
    // `for (let i = 0, e = context.length - 2; i <= e; i++)`
    let e = context.len() as isize - 2;
    for i in 0..(e + 1).max(0) as usize {
        let width = (i as isize) < e;
        let max = width
            .then(|| count_column(text, 4, context[i + 1].from) as isize - insert.len() as isize);
        insert += &context[i].blank(max, width);
    }
    normalize_indent(insert, state)
}

/// Port of `insertNewlineContinueMarkupCommand({ nonTightLists })`'s
/// command: `None` when any cursor is outside list or quote markup.
pub fn continue_markup(state: &EditorState, non_tight_lists: bool) -> Option<Transaction> {
    let mut dont = false;
    let tr = state.change_by_range(|state, range| {
        match continue_markup_range(state, range, non_tight_lists) {
            Some(change) => change,
            None => {
                dont = true;
                RangeChange::keep(state, range)
            }
        }
    });
    if dont {
        return None;
    }
    Some(tr.scroll().user_event("input"))
}

fn continue_markup_range(
    state: &EditorState,
    range: crate::SelectionRange,
    non_tight_lists: bool,
) -> Option<RangeChange> {
    if !range.is_empty() {
        return None;
    }
    let tree = state.tree();
    let text = state.text();
    let pos = range.from;
    let line = state.line_at(pos);
    let line_text = state.line_text(line);
    let column = pos - line.from;
    let mut context = get_context(tree.resolve_inner(pos as u32, -1), state);
    while context.last().is_some_and(|c| c.from > column) {
        context.pop();
    }
    let inner = context.last()?;
    if inner.to - inner.space_after.len() > column {
        return None;
    }
    // CodeMirror compares the absolute position with a line column here.
    let empty_line = pos >= inner.to - inner.space_after.len()
        && is_blank(js_slice(line_text, inner.to, line_text.len()));

    // Empty line in list
    if let Some(item) = inner.item
        && empty_line
    {
        if from(item) < line.from && !only_space_or_quote(js_slice(line_text, 0, inner.to)) {
            return None;
        }
        let first = inner.node.first_child()?;
        let second = second_item(inner.node);
        if to(first) >= pos
            || second.is_some_and(|s| to(s) < pos)
            || line.from > 0 && only_space_or_quote(state.line_text(state.line_at(line.from - 1)))
            || !non_tight_lists
        {
            // Not second item or blank line before: delete a level of markup.
            let next = (context.len() > 1).then(|| &context[context.len() - 2]);
            let (del_to, insert) = match next {
                Some(next) if next.item.is_some() => (line.from + next.from, next.marker(text, 1)),
                _ => (line.from + next.map_or(0, |n| n.to), String::new()),
            };
            let mut changes = vec![ChangeSpec::replace(del_to, pos, insert.as_str())];
            if inner.node.is(NodeKind::OrderedList) {
                renumber_list(item, text, &mut changes, -2);
            }
            if let Some(next) = next
                && next.node.is(NodeKind::OrderedList)
                && let Some(next_item) = next.item
            {
                renumber_list(next_item, text, &mut changes, 0);
            }
            return Some(RangeChange {
                changes: state.changes(changes),
                range: EditorSelection::cursor(del_to + insert.len(), 0),
                effects: vec![],
            });
        }
        // Move second item down, making tight two-item list non-tight.
        let insert = blank_line(&context, state, line);
        return Some(RangeChange {
            range: EditorSelection::cursor(pos + insert.len() + 1, 0),
            changes: state.changes([ChangeSpec::insert(line.from, format!("{insert}\n"))]),
            effects: vec![],
        });
    }

    if inner.node.is(NodeKind::Blockquote) && empty_line && line.from > 0 {
        let prev_line = state.line_at(line.from - 1);
        let prev_text = state.line_text(prev_line);
        // />\s*$/
        let quoted = prev_text
            .rfind('>')
            .filter(|&i| is_blank(&prev_text[i + 1..]));
        // Two aligned empty quoted lines in a row.
        if quoted == Some(inner.from) {
            let changes = state.changes([
                ChangeSpec::delete(prev_line.from + inner.from, prev_line.to),
                ChangeSpec::delete(line.from + inner.from, line.to),
            ]);
            return Some(RangeChange {
                range: range.map(&changes, -1),
                changes,
                effects: vec![],
            });
        }
    }

    let mut changes = vec![];
    if inner.node.is(NodeKind::OrderedList)
        && let Some(item) = inner.item
    {
        renumber_list(item, text, &mut changes, 0);
    }
    let continued = inner.item.is_some_and(|item| from(item) < line.from);
    let mut insert = String::new();
    // If not dedented
    let markup_len = line_text
        .chars()
        .take_while(|&c| js_space(c) || c.is_ascii_digit() || ".)-+*>".contains(c))
        .map(char::len_utf8)
        .sum::<usize>();
    if !continued || markup_len >= inner.to {
        let e = context.len() - 1;
        for i in 0..=e {
            let part = if i == e && !continued {
                context[i].marker(text, 1)
            } else {
                let max = (i < e).then(|| {
                    count_column(line_text, 4, context[i + 1].from) as isize - insert.len() as isize
                });
                context[i].blank(max, true)
            };
            insert += &part;
        }
    }
    let mut start = pos;
    while start > line.from
        && let Some(c) = char_before(text, start)
        && js_space(c)
    {
        start -= c.len_utf8();
    }
    let mut insert = normalize_indent(insert, state);
    if non_tight_list(inner.node, state) {
        insert = format!("{}\n{insert}", blank_line(&context, state, line));
    }
    changes.push(ChangeSpec::replace(start, pos, format!("\n{insert}")));
    Some(RangeChange {
        changes: state.changes(changes),
        range: EditorSelection::cursor(start + insert.len() + 1, 0),
        effects: vec![],
    })
}

fn is_mark(node: Node<'_>) -> bool {
    node.is(NodeKind::QuoteMark) || node.is(NodeKind::ListMark)
}

/// Lezer's `childBefore(pos)`: the last child starting before `pos`.
fn child_before(node: Node<'_>, pos: usize) -> Option<Node<'_>> {
    node.children()
        .take_while(|child| from(*child) < pos)
        .last()
}

/// `contextNodeForDelete`.
fn context_node_for_delete(tree: &Tree, pos: usize) -> Node<'_> {
    let mut node = tree.resolve_inner(pos as u32, -1);
    let mut scan = pos;
    if is_mark(node)
        && let Some(parent) = node.parent()
    {
        scan = from(node);
        node = parent;
    }
    while let Some(prev) = child_before(node, scan) {
        if is_mark(prev) {
            scan = from(prev);
        } else if (prev.is(NodeKind::OrderedList) || prev.is(NodeKind::BulletList))
            && let Some(last) = prev.last_child()
        {
            node = last;
            scan = to(node);
        } else {
            break;
        }
    }
    node
}

/// Port of `deleteMarkupBackward`: with the cursor right after list or
/// quote markup, delete one level of it. A list marker first becomes spaces
/// (so the item can continue); a further Backspace removes them.
pub fn delete_markup_backward(state: &EditorState) -> Option<Transaction> {
    let mut dont = false;
    let tr = state.change_by_range(|state, range| match delete_markup_range(state, range) {
        Some(change) => change,
        None => {
            dont = true;
            RangeChange::keep(state, range)
        }
    });
    if dont {
        return None;
    }
    Some(tr.scroll().user_event("delete"))
}

fn delete_markup_range(state: &EditorState, range: crate::SelectionRange) -> Option<RangeChange> {
    if !range.is_empty() {
        return None;
    }
    let pos = range.from;
    let line = state.line_at(pos);
    let line_text = state.line_text(line);
    let column = pos - line.from;
    let context = get_context(context_node_for_delete(state.tree(), pos), state);
    let inner = context.last()?;
    let space_end = inner.to - inner.space_after.len() + usize::from(!inner.space_after.is_empty());
    // Delete extra trailing space after markup.
    if column > space_end && is_blank(js_slice(line_text, space_end, column)) {
        return Some(RangeChange {
            range: EditorSelection::cursor(line.from + space_end, 0),
            changes: state.changes([ChangeSpec::delete(line.from + space_end, pos)]),
            effects: vec![],
        });
    }
    if column == space_end
        // Only on the line with the construct's syntax, or when the target
        // range holds only indentation.
        && (inner.item.is_some_and(|item| line.from <= from(item)) || only_space_or_quote(js_slice(line_text, 0, inner.to)))
    {
        let start = line.from + inner.from;
        // Replace a list item marker with blank space.
        if let Some(item) = inner.item
            && from(inner.node) < from(item)
            && !is_blank(js_slice(line_text, inner.from, inner.to))
        {
            let width = count_column(line_text, 4, inner.to) as isize
                - count_column(line_text, 4, inner.from) as isize;
            let mut insert = inner.blank(Some(width), true);
            if start == line.from {
                insert = normalize_indent(insert, state);
            }
            return Some(RangeChange {
                range: EditorSelection::cursor(start + insert.len(), 0),
                changes: state.changes([ChangeSpec::replace(start, line.from + inner.to, insert)]),
                effects: vec![],
            });
        }
        // Delete one level of indentation.
        if start < pos {
            return Some(RangeChange {
                range: EditorSelection::cursor(start, 0),
                changes: state.changes([ChangeSpec::delete(start, pos)]),
                effects: vec![],
            });
        }
    }
    None
}

/// `indentString` with the state's indent unit.
fn indent_string(state: &EditorState, mut cols: usize) -> String {
    let mut result = String::new();
    let unit = &state.config().indent_unit;
    let mut ch = unit.chars().next().unwrap_or(' ');
    if ch == '\t' {
        while cols >= state.config().tab_size {
            result.push('\t');
            cols -= state.config().tab_size;
        }
        ch = ' ';
    }
    result.extend(std::iter::repeat_n(ch, cols));
    result
}

/// Whether `at` is in the note's front matter (YAML, not Markdown): after
/// the opening `---` and before the end of the closing one.
pub fn in_front_matter(state: &EditorState, at: usize) -> bool {
    crate::pairing::front_matter_len(state.text()).is_some_and(|len| at >= 4 && at < len)
}

/// Enter in front matter: a new line at the line's indentation, with
/// `- ` again after a YAML list item; Enter on an empty item clears it,
/// ending the list. Markdown's list continuation read a YAML list and the
/// keys after it as one list item and moved them into the new item
/// (Macklin, October 25, 2026: "pressing enter caused the next section to
/// go under the bullet i just created").
pub fn yaml_enter(state: &EditorState) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let tr = state.change_by_range(|state, range| {
        let line = state.line_at(range.from);
        let text = state.line_text(line);
        let indent = leading_space(text);
        let rest = &text[indent..];
        let item = rest.starts_with("- ") || rest.trim_end() == "-";
        if item && range.is_empty() && rest.trim_end() == "-" {
            return RangeChange {
                changes: state.changes([ChangeSpec::replace(line.from, line.to, "")]),
                range: EditorSelection::cursor(line.from, 0),
                effects: vec![],
            };
        }
        let mut insert = format!("\n{}", &text[..indent]);
        if item && range.from >= line.from + indent + 2 {
            insert.push_str("- ");
        }
        RangeChange {
            changes: state.changes([ChangeSpec::replace(range.from, range.to, insert.as_str())]),
            range: EditorSelection::cursor(range.from + insert.len(), 0),
            effects: vec![],
        }
    });
    Some(tr.scroll().user_event("input"))
}

/// Port of `newlineAndIndent(atEof)` (`insertNewlineAndIndent`, and
/// `insertBlankLine` with `at_eof`): a line break that keeps the line's
/// indentation, since Markdown's indentation service returns `null`. HTML
/// blocks, which CodeMirror indents with the nested HTML language, are
/// treated like the rest of the document.
pub fn insert_newline_and_indent(state: &EditorState, at_eof: bool) -> Option<Transaction> {
    if state.read_only() {
        return None;
    }
    let text = state.text();
    let tr = state.change_by_range(|state, range| {
        let (mut from_pos, mut to_pos) = (range.from, range.to);
        let line = state.line_at(from_pos);
        // isBetweenBrackets: only its textual check applies to Markdown.
        // The characters either side of the caret, by byte: the brackets are
        // ASCII, which never occurs inside a multibyte character (a byte
        // slice there would split `日`).
        let explode = !at_eof && from_pos == to_pos && from_pos > 0 && {
            let bytes = text.as_bytes();
            matches!((bytes.get(from_pos - 1), bytes.get(from_pos)), (Some(b'('), Some(b')')) | (Some(b'['), Some(b']')) | (Some(b'{'), Some(b'}')))
        };
        if at_eof {
            let end = if to_pos <= line.to {
                line.to
            } else {
                state.line_at(to_pos).to
            };
            from_pos = end;
            to_pos = end;
        }
        let line_text = state.line_text(line);
        let at_line = state.line_at(from_pos);
        let indent = count_column(
            &state.line_text(at_line)[..leading_space(state.line_text(at_line))],
            state.config().tab_size,
            usize::MAX,
        );
        while to_pos < line.to
            && let Some(c) = char_at(text, to_pos)
            && js_space(c)
        {
            to_pos += c.len_utf8();
        }
        if explode {
            to_pos = from_pos;
        } else if from_pos > line.from
            && from_pos < line.from + 100
            // CodeMirror slices the line text up to the absolute position.
            && is_blank(&line_text[..floor_boundary(line_text, from_pos)])
        {
            from_pos = line.from;
        }
        let indent_text = indent_string(state, indent);
        let mut insert = format!("\n{indent_text}");
        if explode {
            let before = &line_text[..from_pos - line.from];
            let cols = count_column(before, state.config().tab_size, leading_space(before));
            insert.push('\n');
            insert.push_str(&indent_string(state, cols));
        }
        RangeChange {
            changes: state.changes([ChangeSpec::replace(from_pos, to_pos, insert.as_str())]),
            range: EditorSelection::cursor(from_pos + 1 + indent_text.len(), 0),
            effects: vec![],
        }
    });
    Some(tr.scroll().user_event("input"))
}
