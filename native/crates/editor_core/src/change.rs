//! Change sets: a port of `@codemirror/state`'s `ChangeDesc` and `ChangeSet`
//! (MIT, Marijn Haverbeke). Positions are UTF-8 byte offsets instead of
//! UTF-16 indices; otherwise the algorithms are line-for-line the same, so
//! mapping, composition and inversion behave exactly as in the Electron app.
//!
//! A change set is a list of sections against one document version. Each
//! section has a length in the old document and either `-1` (kept) or the
//! length of its replacement. An insertion is `(0, n)`, a deletion `(n, 0)`.

use crate::doc::Document;
use crate::normalize_line_breaks;

/// One replacement, in the coordinates of the document it applies to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSpec {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

impl ChangeSpec {
    pub fn insert(at: usize, text: impl Into<String>) -> ChangeSpec {
        ChangeSpec {
            from: at,
            to: at,
            insert: text.into(),
        }
    }

    pub fn delete(from: usize, to: usize) -> ChangeSpec {
        ChangeSpec {
            from,
            to,
            insert: String::new(),
        }
    }

    pub fn replace(from: usize, to: usize, text: impl Into<String>) -> ChangeSpec {
        ChangeSpec {
            from,
            to,
            insert: text.into(),
        }
    }
}

/// How `map_pos_mode` treats deleted positions, like CodeMirror's `MapMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMode {
    /// Map to a position near the deletion.
    Simple,
    /// Return `None` if the position's surrounding characters are deleted.
    TrackDel,
    /// Return `None` if the character before the position is deleted.
    TrackBefore,
    /// Return `None` if the character after the position is deleted.
    TrackAfter,
}

/// The shape of a change without its inserted text, like `ChangeDesc`.
/// Enough to map positions; history keeps these for mappings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeDesc {
    /// `(len, ins)` pairs flattened, as in CodeMirror; `ins == -1` keeps text.
    pub(crate) sections: Vec<isize>,
}

/// A change set with its inserted text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    pub(crate) desc: ChangeDesc,
    /// Inserted text per section index (`i / 2`); may be shorter than the
    /// section list, missing entries being empty.
    pub(crate) inserted: Vec<String>,
}

impl std::ops::Deref for ChangeSet {
    type Target = ChangeDesc;
    fn deref(&self) -> &ChangeDesc {
        &self.desc
    }
}

impl ChangeDesc {
    /// Length of the document before the change.
    pub fn len(&self) -> usize {
        self.sections.iter().step_by(2).sum::<isize>() as usize
    }

    /// Length of the document after the change.
    pub fn new_len(&self) -> usize {
        self.sections
            .chunks(2)
            .map(|s| if s[1] < 0 { s[0] } else { s[1] })
            .sum::<isize>() as usize
    }

    /// True when nothing changes.
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty() || self.sections.len() == 2 && self.sections[1] < 0
    }

    /// Calls `f(from_a, to_a, from_b, to_b)` for each changed range: the
    /// range in the old document and its replacement in the new one.
    /// Adjacent changes are joined unless `individual`.
    pub fn iter_changed_ranges(
        &self,
        mut f: impl FnMut(usize, usize, usize, usize),
        individual: bool,
    ) {
        iter_changes(
            &self.sections,
            None,
            |a, b, c, d, _| f(a, b, c, d),
            individual,
        );
    }

    /// Calls `f(pos_a, pos_b, len)` for each unchanged stretch.
    pub fn iter_gaps(&self, mut f: impl FnMut(usize, usize, usize)) {
        let (mut pos_a, mut pos_b) = (0usize, 0usize);
        for s in self.sections.chunks(2) {
            let (len, ins) = (s[0] as usize, s[1]);
            if ins < 0 {
                f(pos_a, pos_b, len);
                pos_b += len;
            } else {
                pos_b += ins as usize;
            }
            pos_a += len;
        }
    }

    /// The description of the inverse change.
    pub fn inverted_desc(&self) -> ChangeDesc {
        let mut sections = Vec::with_capacity(self.sections.len());
        for s in self.sections.chunks(2) {
            if s[1] < 0 {
                sections.extend([s[0], s[1]]);
            } else {
                sections.extend([s[1], s[0]]);
            }
        }
        ChangeDesc { sections }
    }

    /// The combined effect of this change followed by `other`.
    pub fn compose_desc(&self, other: &ChangeDesc) -> ChangeDesc {
        if self.is_empty() {
            other.clone()
        } else if other.is_empty() {
            self.clone()
        } else {
            compose_sets(&self.sections, None, &other.sections, None).0
        }
    }

    /// Maps this description (starting in the same document as `other`)
    /// over `other`. With `before`, this change is ordered first.
    pub fn map_desc(&self, other: &ChangeDesc, before: bool) -> ChangeDesc {
        if other.is_empty() {
            self.clone()
        } else {
            map_set(&self.sections, None, &other.sections, before).0
        }
    }

    /// Maps a position through the change. `assoc < 0` keeps it before text
    /// inserted at that point, `assoc > 0` after.
    pub fn map_pos(&self, pos: usize, assoc: i8) -> usize {
        self.map_pos_mode(pos, assoc, MapMode::Simple)
            .expect("simple mapping always succeeds")
    }

    /// `mapPos` with a tracking mode. Panics if `pos` is past the old end.
    pub fn map_pos_mode(&self, pos: usize, assoc: i8, mode: MapMode) -> Option<usize> {
        let pos = pos as isize;
        let (mut pos_a, mut pos_b) = (0isize, 0isize);
        for s in self.sections.chunks(2) {
            let (len, ins) = (s[0], s[1]);
            let end_a = pos_a + len;
            if ins < 0 {
                if end_a > pos {
                    return Some((pos_b + (pos - pos_a)) as usize);
                }
                pos_b += len;
            } else {
                if mode != MapMode::Simple
                    && end_a >= pos
                    && (mode == MapMode::TrackDel && pos_a < pos && end_a > pos
                        || mode == MapMode::TrackBefore && pos_a < pos
                        || mode == MapMode::TrackAfter && end_a > pos)
                {
                    return None;
                }
                if end_a > pos || end_a == pos && assoc < 0 && len == 0 {
                    return Some(if pos == pos_a || assoc < 0 {
                        pos_b
                    } else {
                        pos_b + ins
                    } as usize);
                }
                pos_b += ins;
            }
            pos_a = end_a;
        }
        assert!(
            pos <= pos_a,
            "position {pos} is out of range for changeset of length {pos_a}"
        );
        Some(pos_b as usize)
    }

    /// Whether the change touches `from..to`: `Some(true)` when one change
    /// covers the whole range, `Some(false)` when it only touches it.
    pub fn touches_range(&self, from: usize, to: usize) -> Option<bool> {
        let mut pos = 0usize;
        for s in self.sections.chunks(2) {
            if pos > to {
                break;
            }
            let (len, ins) = (s[0] as usize, s[1]);
            let end = pos + len;
            if ins >= 0 && pos <= to && end >= from {
                return Some(pos < from && end > to);
            }
            pos = end;
        }
        None
    }
}

impl ChangeSet {
    /// An empty change set for a document of length `len`.
    pub fn empty(len: usize) -> ChangeSet {
        ChangeSet {
            desc: ChangeDesc {
                sections: if len > 0 {
                    vec![len as isize, -1]
                } else {
                    vec![]
                },
            },
            inserted: vec![],
        }
    }

    /// Port of `ChangeSet.of`: builds a set from replacements that all refer
    /// to the same (old) document of length `len`. Out-of-order specs are
    /// combined by mapping, as CodeMirror does, so insertions at the same
    /// position land in spec order. Inserted line breaks are normalised.
    pub fn of(specs: impl IntoIterator<Item = ChangeSpec>, len: usize) -> ChangeSet {
        let mut sections: Vec<isize> = vec![];
        let mut inserted: Vec<String> = vec![];
        let mut pos = 0usize;
        let mut total: Option<ChangeSet> = None;
        let flush = |sections: &mut Vec<isize>,
                     inserted: &mut Vec<String>,
                     pos: &mut usize,
                     total: &mut Option<ChangeSet>,
                     force: bool| {
            if !force && sections.is_empty() {
                return;
            }
            if *pos < len {
                add_section(sections, (len - *pos) as isize, -1, false);
            }
            let set = ChangeSet {
                desc: ChangeDesc {
                    sections: std::mem::take(sections),
                },
                inserted: std::mem::take(inserted),
            };
            *total = Some(match total.take() {
                Some(total) => {
                    let mapped = set.map(&total, false);
                    total.compose(&mapped)
                }
                None => set,
            });
            *pos = 0;
        };
        for spec in specs {
            let ChangeSpec { from, to, insert } = spec;
            assert!(
                from <= to && to <= len,
                "invalid change range {from} to {to} (in doc of length {len})"
            );
            let insert = normalize_line_breaks(&insert).into_owned();
            if from == to && insert.is_empty() {
                continue;
            }
            if from < pos {
                flush(&mut sections, &mut inserted, &mut pos, &mut total, false);
            }
            if from > pos {
                add_section(&mut sections, (from - pos) as isize, -1, false);
            }
            add_section(
                &mut sections,
                (to - from) as isize,
                insert.len() as isize,
                false,
            );
            add_insert(&mut inserted, &sections, insert);
            pos = to;
        }
        let force = total.is_none();
        flush(&mut sections, &mut inserted, &mut pos, &mut total, force);
        total.expect("flush with force always produces a set")
    }

    /// The change's description, without text.
    pub fn desc(&self) -> &ChangeDesc {
        &self.desc
    }

    /// Applies the change to `doc`, which must have the set's old length.
    pub fn apply(&self, doc: &Document) -> Document {
        assert_eq!(
            self.len(),
            doc.len(),
            "applying change set to a document with the wrong length"
        );
        let mut doc = doc.clone();
        self.iter_changes(
            |_, from_a, to_a, from_b, _, text| doc.replace(from_b, from_b + (to_a - from_a), text),
            false,
        );
        doc
    }

    /// Calls `f(index, from_a, to_a, from_b, to_b, inserted)` for each change.
    /// `index` counts calls. Adjacent changes are joined unless `individual`.
    pub fn iter_changes(
        &self,
        mut f: impl FnMut(usize, usize, usize, usize, usize, &str),
        individual: bool,
    ) {
        let mut index = 0;
        iter_changes(
            &self.desc.sections,
            Some(&self.inserted),
            |a, b, c, d, text| {
                f(index, a, b, c, d, text);
                index += 1;
            },
            individual,
        );
    }

    /// The inverse change, given the document as it was before this one.
    pub fn invert(&self, doc: &Document) -> ChangeSet {
        let mut sections = self.desc.sections.clone();
        let mut inserted: Vec<String> = vec![];
        let mut pos = 0usize;
        let mut i = 0;
        while i < sections.len() {
            let (len, ins) = (sections[i], sections[i + 1]);
            if ins >= 0 {
                sections[i] = ins;
                sections[i + 1] = len;
                let index = i >> 1;
                while inserted.len() < index {
                    inserted.push(String::new());
                }
                inserted.push(if len > 0 {
                    doc.slice(pos, pos + len as usize).to_string()
                } else {
                    String::new()
                });
            }
            pos += len as usize;
            i += 2;
        }
        ChangeSet {
            desc: ChangeDesc { sections },
            inserted,
        }
    }

    /// `this` followed by `other` (which starts in this set's new document).
    pub fn compose(&self, other: &ChangeSet) -> ChangeSet {
        if self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }
        let (desc, inserted) = compose_sets(
            &self.desc.sections,
            Some(&self.inserted),
            &other.desc.sections,
            Some(&other.inserted),
        );
        ChangeSet {
            desc,
            inserted: inserted.unwrap_or_default(),
        }
    }

    /// Maps this set over `other` (both starting in the same document), so it
    /// applies after `other`. Unless `before`, `other`'s insertions at the
    /// same position come first.
    pub fn map(&self, other: &ChangeDesc, before: bool) -> ChangeSet {
        if other.is_empty() {
            return self.clone();
        }
        let (desc, inserted) = map_set(
            &self.desc.sections,
            Some(&self.inserted),
            &other.sections,
            before,
        );
        ChangeSet {
            desc,
            inserted: inserted.unwrap_or_default(),
        }
    }
}

fn add_section(sections: &mut Vec<isize>, len: isize, ins: isize, force_join: bool) {
    if len == 0 && ins <= 0 {
        return;
    }
    let n = sections.len();
    if n >= 2 && ins <= 0 && ins == sections[n - 1] {
        sections[n - 2] += len;
    } else if n >= 2 && len == 0 && sections[n - 2] == 0 {
        sections[n - 1] += ins;
    } else if force_join && n >= 2 {
        sections[n - 2] += len;
        sections[n - 1] += ins;
    } else {
        sections.extend([len, ins]);
    }
}

fn add_insert(values: &mut Vec<String>, sections: &[isize], value: String) {
    if value.is_empty() {
        return;
    }
    let index = (sections.len() - 2) >> 1;
    if index < values.len() {
        values.last_mut().expect("index < len").push_str(&value);
    } else {
        while values.len() < index {
            values.push(String::new());
        }
        values.push(value);
    }
}

fn iter_changes(
    sections: &[isize],
    inserted: Option<&[String]>,
    mut f: impl FnMut(usize, usize, usize, usize, &str),
    individual: bool,
) {
    let (mut pos_a, mut pos_b, mut i) = (0usize, 0usize, 0usize);
    while i < sections.len() {
        let (mut len, mut ins) = (sections[i], sections[i + 1]);
        i += 2;
        if ins < 0 {
            pos_a += len as usize;
            pos_b += len as usize;
        } else {
            let (mut end_a, mut end_b) = (pos_a, pos_b);
            let mut text = String::new();
            loop {
                end_a += len as usize;
                end_b += ins as usize;
                if ins > 0
                    && let Some(inserted) = inserted
                    && let Some(piece) = inserted.get((i - 2) >> 1)
                {
                    text.push_str(piece);
                }
                if individual || i == sections.len() || sections[i + 1] < 0 {
                    break;
                }
                len = sections[i];
                ins = sections[i + 1];
                i += 2;
            }
            f(pos_a, end_a, pos_b, end_b, &text);
            pos_a = end_a;
            pos_b = end_b;
        }
    }
}

/// Port of CodeMirror's `SectionIter`. Lengths are signed as in the
/// original, where `ins == -2` marks the end.
struct SectionIter<'a> {
    sections: &'a [isize],
    inserted: Option<&'a [String]>,
    i: usize,
    len: isize,
    ins: isize,
    off: usize,
}

impl<'a> SectionIter<'a> {
    fn new(sections: &'a [isize], inserted: Option<&'a [String]>) -> Self {
        let mut iter = SectionIter {
            sections,
            inserted,
            i: 0,
            len: 0,
            ins: 0,
            off: 0,
        };
        iter.next();
        iter
    }

    fn next(&mut self) {
        if self.i < self.sections.len() {
            self.len = self.sections[self.i];
            self.ins = self.sections[self.i + 1];
            self.i += 2;
        } else {
            self.len = 0;
            self.ins = -2;
        }
        self.off = 0;
    }

    fn done(&self) -> bool {
        self.ins == -2
    }

    fn len2(&self) -> isize {
        if self.ins < 0 { self.len } else { self.ins }
    }

    fn text(&self) -> &'a str {
        let index = (self.i - 2) >> 1;
        self.inserted
            .and_then(|inserted| inserted.get(index))
            .map_or("", String::as_str)
    }

    fn text_bit(&self, len: usize) -> &'a str {
        let text = self.text();
        if text.is_empty() {
            return "";
        }
        &text[self.off..self.off + len]
    }

    fn forward(&mut self, len: isize) {
        if len == self.len {
            self.next();
        } else {
            self.len -= len;
            self.off += len as usize;
        }
    }

    fn forward2(&mut self, len: isize) {
        if self.ins == -1 {
            self.forward(len);
        } else if len == self.ins {
            self.next();
        } else {
            self.ins -= len;
            self.off += len as usize;
        }
    }
}

/// Port of `mapSet`: produces a copy of A that applies after B.
fn map_set(
    a_sections: &[isize],
    a_inserted: Option<&[String]>,
    b_sections: &[isize],
    before: bool,
) -> (ChangeDesc, Option<Vec<String>>) {
    let mut sections = vec![];
    let mut insert = a_inserted.map(|_| Vec::new());
    let mut a = SectionIter::new(a_sections, a_inserted);
    let mut b = SectionIter::new(b_sections, None);
    // Index (`a.i`) of the A change whose text has already been inserted.
    let mut inserted: isize = -1;
    loop {
        if a.done() && b.len != 0 || b.done() && a.len != 0 {
            panic!("mismatched change set lengths");
        } else if a.ins == -1 && b.ins == -1 {
            let len = a.len.min(b.len);
            add_section(&mut sections, len, -1, false);
            a.forward(len);
            b.forward(len);
        } else if b.ins >= 0
            && (a.ins < 0
                || inserted == a.i as isize
                || a.off == 0 && (b.len < a.len || b.len == a.len && !before))
        {
            let mut len = b.len;
            add_section(&mut sections, b.ins, -1, false);
            while len != 0 {
                let piece = a.len.min(len);
                if a.ins >= 0 && inserted < a.i as isize && a.len <= piece {
                    add_section(&mut sections, 0, a.ins, false);
                    if let Some(insert) = insert.as_mut() {
                        add_insert(insert, &sections, a.text().to_string());
                    }
                    inserted = a.i as isize;
                }
                a.forward(piece);
                len -= piece;
            }
            b.next();
        } else if a.ins >= 0 {
            let mut len = 0;
            let mut left = a.len;
            while left != 0 {
                if b.ins == -1 {
                    let piece = left.min(b.len);
                    len += piece;
                    left -= piece;
                    b.forward(piece);
                } else if b.ins == 0 && b.len < left {
                    left -= b.len;
                    b.next();
                } else {
                    break;
                }
            }
            add_section(
                &mut sections,
                len,
                if inserted < a.i as isize { a.ins } else { 0 },
                false,
            );
            if let Some(insert) = insert.as_mut()
                && inserted < a.i as isize
            {
                add_insert(insert, &sections, a.text().to_string());
            }
            inserted = a.i as isize;
            a.forward(a.len - left);
        } else if a.done() && b.done() {
            return (ChangeDesc { sections }, insert);
        } else {
            panic!("mismatched change set lengths");
        }
    }
}

/// Port of `composeSets`.
fn compose_sets(
    a_sections: &[isize],
    a_inserted: Option<&[String]>,
    b_sections: &[isize],
    b_inserted: Option<&[String]>,
) -> (ChangeDesc, Option<Vec<String>>) {
    let mut sections = vec![];
    let mut insert = (a_inserted.is_some() && b_inserted.is_some()).then(Vec::new);
    let mut a = SectionIter::new(a_sections, a_inserted);
    let mut b = SectionIter::new(b_sections, b_inserted);
    let mut open = false;
    loop {
        if a.done() && b.done() {
            return (ChangeDesc { sections }, insert);
        } else if a.ins == 0 {
            // Deletion in A.
            add_section(&mut sections, a.len, 0, open);
            a.next();
        } else if b.len == 0 && !b.done() {
            // Insertion in B.
            add_section(&mut sections, 0, b.ins, open);
            if let Some(insert) = insert.as_mut() {
                add_insert(insert, &sections, b.text().to_string());
            }
            b.next();
        } else if a.done() || b.done() {
            panic!("mismatched change set lengths");
        } else {
            let len = a.len2().min(b.len);
            let section_len = sections.len();
            if a.ins == -1 {
                let ins_b = if b.ins == -1 {
                    -1
                } else if b.off != 0 {
                    0
                } else {
                    b.ins
                };
                add_section(&mut sections, len, ins_b, open);
                if let Some(insert) = insert.as_mut()
                    && ins_b != 0
                {
                    add_insert(insert, &sections, b.text().to_string());
                }
            } else if b.ins == -1 {
                add_section(&mut sections, if a.off != 0 { 0 } else { a.len }, len, open);
                if let Some(insert) = insert.as_mut() {
                    add_insert(insert, &sections, a.text_bit(len as usize).to_string());
                }
            } else {
                add_section(
                    &mut sections,
                    if a.off != 0 { 0 } else { a.len },
                    if b.off != 0 { 0 } else { b.ins },
                    open,
                );
                if let Some(insert) = insert.as_mut()
                    && b.off == 0
                {
                    add_insert(insert, &sections, b.text().to_string());
                }
            }
            open = (a.ins > len || b.ins >= 0 && b.len > len)
                && (open || sections.len() > section_len);
            a.forward2(len);
            b.forward(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(doc: &str, specs: Vec<ChangeSpec>) -> ChangeSet {
        ChangeSet::of(specs, doc.len())
    }

    fn apply(doc: &str, changes: &ChangeSet) -> String {
        changes.apply(&Document::new(doc)).text().to_string()
    }

    #[test]
    fn applies_and_maps_with_association() {
        let doc = "hello world";
        let c = set(
            doc,
            vec![
                ChangeSpec::insert(5, ","),
                ChangeSpec::replace(6, 11, "there"),
            ],
        );
        assert_eq!(apply(doc, &c), "hello, there");
        assert_eq!(c.map_pos(5, -1), 5);
        assert_eq!(c.map_pos(5, 1), 6);
        assert_eq!(c.map_pos(8, -1), 7);
        assert_eq!(c.map_pos(8, 1), 7 + 5);
        assert_eq!(c.map_pos(11, 1), 12);
        assert_eq!(c.map_pos_mode(8, 1, MapMode::TrackDel), None);
        assert_eq!(c.len(), 11);
        assert_eq!(c.new_len(), 12);
    }

    #[test]
    fn out_of_order_specs_match_codemirror() {
        // ChangeSet.of maps later specs over earlier ones; same-position
        // insertions keep spec order.
        let doc = "abc";
        let c = set(
            doc,
            vec![
                ChangeSpec::insert(2, "X"),
                ChangeSpec::insert(0, "Y"),
                ChangeSpec::insert(2, "Z"),
            ],
        );
        assert_eq!(apply(doc, &c), "YabXZc");
    }

    #[test]
    fn invert_and_compose_round_trip() {
        let doc = "one two three";
        let a = set(
            doc,
            vec![ChangeSpec::replace(4, 7, "2"), ChangeSpec::insert(13, "!")],
        );
        let mid = apply(doc, &a);
        let b = set(
            &mid,
            vec![ChangeSpec::delete(0, 4), ChangeSpec::insert(5, "-")],
        );
        let end = apply(&mid, &b);
        let both = a.compose(&b);
        assert_eq!(apply(doc, &both), end);
        let undo = both.invert(&Document::new(doc));
        assert_eq!(apply(&end, &undo), doc);
        assert_eq!(a.compose_desc(&b), *both.desc());
    }

    #[test]
    fn map_matches_operational_transform() {
        let doc = "abcdef";
        let a = set(doc, vec![ChangeSpec::replace(1, 3, "XY")]);
        let b = set(
            doc,
            vec![ChangeSpec::insert(2, "Q"), ChangeSpec::delete(4, 5)],
        );
        let left = apply(&apply(doc, &a), &b.map(&a, true));
        let right = apply(&apply(doc, &b), &a.map(&b, false));
        assert_eq!(left, right);
    }

    #[test]
    fn multibyte_text() {
        let doc = "é→x";
        let c = set(doc, vec![ChangeSpec::replace(2, 5, "←←")]);
        assert_eq!(apply(doc, &c), "é←←x");
        let back = c.invert(&Document::new(doc));
        assert_eq!(apply("é←←x", &back), doc);
    }

    #[test]
    fn normalises_inserted_line_breaks() {
        let c = set("", vec![ChangeSpec::insert(0, "a\r\nb")]);
        assert_eq!(apply("", &c), "a\nb");
    }
}
