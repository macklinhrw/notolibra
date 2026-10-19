//! Text differences as small separate edits (`src/text/diff.ts`), for
//! applying another view's draft, or a disk change, without replacing
//! everything between the changed places (`shared-draft.ts`'s
//! `draftChange`): a caret or undo entry between two changes stays where it
//! was.
//!
//! The common prefix and suffix are trimmed first, which settles ordinary
//! typing at once; the rest is diffed with Myers' algorithm. Past `max_cost`
//! changes the middle is replaced as one edit. `words` compares whole words,
//! runs of spaces and single other characters, so a replaced word is one
//! replacement. The TypeScript works in UTF-16 units; this works in
//! characters and returns UTF-8 byte offsets, as the editor uses.

/// Replace `start..end` (bytes of the old text) with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Clone, Copy, Debug)]
pub struct DiffOptions {
    pub max_cost: usize,
    pub words: bool,
}

impl Default for DiffOptions {
    fn default() -> Self {
        DiffOptions { max_cost: 1000, words: false }
    }
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The edits that turn `before` into `after`: non-overlapping and in order,
/// with byte offsets in `before`.
pub fn diff_text(before: &str, after: &str, options: DiffOptions) -> Vec<Edit> {
    if before == after {
        return Vec::new();
    }
    let a: Vec<char> = before.chars().collect();
    let b: Vec<char> = after.chars().collect();
    let shorter = a.len().min(b.len());
    let mut start = 0;
    while start < shorter && a[start] == b[start] {
        start += 1;
    }
    let mut end = 0;
    while end < shorter - start && a[a.len() - 1 - end] == b[b.len() - 1 - end] {
        end += 1;
    }
    if options.words {
        // Widen to whole words: a change that starts or ends inside a word takes all of it.
        let at = |v: &[char], i: isize| i >= 0 && (i as usize) < v.len() && word_char(v[i as usize]);
        while start > 0 && at(&a, start as isize - 1) && (at(&a, start as isize) || at(&b, start as isize)) {
            start -= 1;
        }
        while end > 0
            && at(&a, (a.len() - end) as isize)
            && (at(&a, (a.len() - end) as isize - 1) || at(&b, (b.len() - end) as isize - 1))
        {
            end -= 1;
        }
    }
    // Byte offset of each character position in `before` and `after`.
    let a_bytes = byte_offsets(before);
    let b_bytes = byte_offsets(after);
    let (middle_a, middle_b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let whole = || {
        vec![Edit { start: a_bytes[start], end: a_bytes[a.len() - end], text: after[b_bytes[start]..b_bytes[b.len() - end]].to_owned() }]
    };
    if middle_a.is_empty() || middle_b.is_empty() {
        return whole();
    }
    let (left_keys, left_starts) = units(middle_a, options.words);
    let (right_keys, right_starts) = units(middle_b, options.words);
    // One numbering for both sides, so equal units compare equal.
    let mut numbering: std::collections::HashMap<&[char], u32> = std::collections::HashMap::new();
    let mut left_ids = Vec::with_capacity(left_keys.len());
    for key in &left_keys {
        let next = numbering.len() as u32;
        left_ids.push(*numbering.entry(*key).or_insert(next));
    }
    let mut right_ids = Vec::with_capacity(right_keys.len());
    for key in &right_keys {
        let next = numbering.len() as u32;
        right_ids.push(*numbering.entry(*key).or_insert(next));
    }
    let Some(script) = myers(&left_ids, &right_ids, options.max_cost) else { return whole() };
    script
        .into_iter()
        .map(|edit| Edit {
            start: a_bytes[start + left_starts[edit.0]],
            end: a_bytes[start + left_starts[edit.1]],
            text: after[b_bytes[start + right_starts[edit.2]]..b_bytes[start + right_starts[edit.3]]].to_owned(),
        })
        .collect()
}

fn byte_offsets(text: &str) -> Vec<usize> {
    let mut offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    offsets.push(text.len());
    offsets
}

/// A text cut into units (characters, or words, runs of spaces or tabs,
/// line breaks and single other characters), with where each starts.
fn units(text: &[char], words: bool) -> (Vec<&[char]>, Vec<usize>) {
    let mut keys = Vec::new();
    if !words {
        keys = (0..text.len()).map(|i| &text[i..i + 1]).collect();
    } else {
        let mut i = 0;
        while i < text.len() {
            let c = text[i];
            let mut j = i + 1;
            if word_char(c) {
                while j < text.len() && word_char(text[j]) {
                    j += 1;
                }
            } else if c == ' ' || c == '\t' {
                while j < text.len() && (text[j] == ' ' || text[j] == '\t') {
                    j += 1;
                }
            } else if c == '\r' && j < text.len() && text[j] == '\n' {
                j += 1;
            }
            keys.push(&text[i..j]);
            i = j;
        }
    }
    let mut starts = vec![0];
    for key in &keys {
        starts.push(starts.last().unwrap() + key.len());
    }
    (keys, starts)
}

/// Myers' O(ND) diff, as edits on `a` with the `b` units that replace them:
/// `(start, end, from, to)`. `None` past `max` steps.
fn myers(a: &[u32], b: &[u32], max: usize) -> Option<Vec<(usize, usize, usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let limit = (max as isize).min(n + m);
    let offset = limit + 1;
    let mut v = vec![0isize; (2 * limit + 3) as usize];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'outer: for d in 0..=limit {
        trace.push(v[(offset - d) as usize..(offset + d + 1) as usize].to_vec());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && v[(offset + k - 1) as usize] < v[(offset + k + 1) as usize]) {
                v[(offset + k + 1) as usize]
            } else {
                v[(offset + k - 1) as usize] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[(offset + k) as usize] = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }
    let found = found?;
    // Walk back through the saved frontiers, collecting each step.
    let mut steps: Vec<(bool, isize, isize)> = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..=found).rev() {
        let previous = &trace[d as usize];
        let k = x - y;
        let at = |diagonal: isize| previous[(diagonal + d) as usize];
        let down = k == -d || (k != d && at(k - 1) < at(k + 1));
        let prev_k = if down { k + 1 } else { k - 1 };
        let prev_x = at(prev_k);
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
        }
        steps.push((down, prev_x, prev_y));
        x = prev_x;
        y = prev_y;
    }
    steps.reverse();
    let mut edits: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (insert, x, y) in steps {
        let (x, y) = (x as usize, y as usize);
        match edits.last_mut() {
            Some(last) if last.1 == x && last.3 == y => {
                if insert {
                    last.3 += 1;
                } else {
                    last.1 += 1;
                }
            }
            _ => edits.push(if insert { (x, x, y, y + 1) } else { (x, x + 1, y, y) }),
        }
    }
    Some(edits)
}

/// `draftChange` and `sharedDraftUpdates` (`shared-draft.ts`): the
/// transaction that brings `state` to `text`, another view's draft or a
/// disk change, as small separate changes outside the undo history. Local
/// undo then maps across it, and a caret between two changes stays put.
/// `None` when the text is the same.
pub fn draft_update(state: &crate::EditorState, text: &str) -> Option<crate::Transaction> {
    let edits = diff_text(state.text(), text, DiffOptions::default());
    if edits.is_empty() {
        return None;
    }
    Some(
        state
            .update(edits.into_iter().map(|edit| crate::change::ChangeSpec::replace(edit.start, edit.end, edit.text)))
            .add_to_history(false)
            .unfiltered(),
    )
}

/// Applies `diff_text`'s edits (for tests and checks).
pub fn apply_edits(text: &str, edits: &[Edit]) -> String {
    let mut result = String::new();
    let mut cursor = 0;
    for edit in edits {
        result.push_str(&text[cursor..edit.start]);
        result.push_str(&edit.text);
        cursor = edit.end;
    }
    result.push_str(&text[cursor..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(start: usize, end: usize, text: &str) -> Edit {
        Edit { start, end, text: text.into() }
    }

    #[test]
    fn reproduces_the_target_with_small_separate_edits() {
        let mut seed: u64 = 11;
        let mut random = || {
            seed = (seed * 1103515245 + 12345) % 2147483648;
            seed as f64 / 2147483648.
        };
        let chars = ['a', 'b', ' ', '\n', '#', '-'];
        for _ in 0..2000 {
            let mut a = String::new();
            let n = random() * 80.;
            let mut j = 0.;
            while j < n {
                a.push(chars[(random() * 6.) as usize]);
                j += 1.;
                let _ = n;
            }
            let mut b: Vec<char> = a.chars().collect();
            let edits = random() * 6.;
            let mut j = 0.;
            while j < edits {
                let at = (random() * (b.len() + 1) as f64) as usize;
                let insert: Vec<char> = if random() < 0.6 { vec![chars[(random() * 6.) as usize], chars[(random() * 6.) as usize]] } else { vec![] };
                let cut = (at + (random() * 3.) as usize).min(b.len());
                b.splice(at..cut, insert);
                j += 1.;
            }
            let b: String = b.into_iter().collect();
            for words in [false, true] {
                let edits = diff_text(&a, &b, DiffOptions { words, ..DiffOptions::default() });
                assert_eq!(apply_edits(&a, &edits), b);
                for k in 1..edits.len() {
                    assert!(edits[k].start >= edits[k - 1].end);
                }
            }
        }
        assert_eq!(diff_text("one two three", "ONE two THREE", DiffOptions::default()), [edit(0, 3, "ONE"), edit(8, 13, "THREE")]);
    }

    #[test]
    fn falls_back_to_one_edit_when_the_texts_barely_share_anything() {
        let (a, b) = ("x".repeat(3000), "y".repeat(3000));
        assert_eq!(diff_text(&a, &b, DiffOptions { max_cost: 100, words: false }), [edit(0, 3000, &b)]);
    }

    #[test]
    fn replaces_whole_words_when_comparing_words() {
        let words = DiffOptions { words: true, ..DiffOptions::default() };
        assert_eq!(diff_text("Second paragraph.", "Third paragraph.", DiffOptions::default()), [edit(0, 5, "Thir")]);
        assert_eq!(diff_text("Second paragraph.", "Third paragraph.", words), [edit(0, 6, "Third")]);
        assert_eq!(diff_text("a paragraph.", "a paragraphs.", words), [edit(2, 11, "paragraphs")]);
    }

    // tests/panes.test.ts: shared drafts.

    fn history_state(doc: &str) -> crate::EditorState {
        crate::EditorState::new(doc, crate::Config { history: true, ..crate::Config::bare() })
    }

    #[test]
    fn maps_local_undo_around_another_panes_edits_without_reverting_its_draft() {
        use crate::change::ChangeSpec;
        use crate::selection::EditorSelection;
        let mut state = history_state("Alpha\nBeta");
        let tr = state.update([ChangeSpec::insert(5, " one")]).with_selection(EditorSelection::single_cursor(9)).user_event("input.type");
        state.apply(tr);
        let tr = draft_update(&state, "Alpha one\nBeta two").unwrap();
        state.apply(tr);
        assert_eq!(state.selection().main().head(), 9);
        state.run(crate::history::undo);
        assert_eq!(state.text(), "Alpha\nBeta two");
        assert_eq!(diff_text("prefix suffix", "prefix NEW suffix", DiffOptions::default()), [edit(7, 7, "NEW ")]);
    }

    #[test]
    fn keeps_the_caret_and_its_undo_history_when_a_merged_change_lands_on_both_sides_of_it() {
        use crate::change::ChangeSpec;
        use crate::selection::EditorSelection;
        let mut state = history_state("Top\nMiddle\nBottom");
        let tr = state.update([ChangeSpec::insert(10, " typed")]).with_selection(EditorSelection::single_cursor(16)).user_event("input.type");
        state.apply(tr);
        // The draft now also has the agent's edits above and below the typing.
        let tr = draft_update(&state, "Top (agent)\nMiddle typed\nBottom (agent)").unwrap();
        state.apply(tr);
        assert_eq!(state.text(), "Top (agent)\nMiddle typed\nBottom (agent)");
        assert_eq!(state.selection().main().head(), 24);
        state.run(crate::history::undo);
        assert_eq!(state.text(), "Top (agent)\nMiddle\nBottom (agent)");
        assert_eq!(diff_text("Top\nMiddle typed\nBottom", "Top (agent)\nMiddle typed\nBottom (agent)", DiffOptions::default()).len(), 2);
    }

    #[test]
    fn offsets_are_bytes() {
        // "café " is six bytes.
        assert_eq!(diff_text("café au lait", "café noir", DiffOptions::default()), [edit(6, 11, "no"), edit(12, 13, "r")]);
        assert_eq!(apply_edits("é1é2", &diff_text("é1é2", "é3é4", DiffOptions::default())), "é3é4");
    }
}
