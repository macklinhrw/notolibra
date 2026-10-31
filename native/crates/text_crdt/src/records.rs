//! Merging structured notes by record (docs/note-merging.md, Native app →
//! Structured notes).
//!
//! Drawings, artboards and libraries are notes whose body is serialized
//! data: records with ids (shapes, items, folders), Markdown around them,
//! and header fields derived from the records (a board's bounds). Merged as
//! text, two edits to one record, or to the derived header, can leave both
//! sides' characters in one line. So they merge here instead, by record:
//!
//! - A format reads a note into [`Parts`]: its free text (frontmatter,
//!   notes), and lists of [`Record`]s keyed by id, each a set of fields
//!   holding JSON text. It writes merged parts back, recomputing whatever is
//!   derived (bounds, the searchable text) from the merged records.
//! - Free text merges as text ([`crate::merge3`]).
//! - Records merge three-way, by id and then by field ([`merge_records`]):
//!   a record or field changed on one side takes that change; edits to
//!   different records, or different fields of one record, all survive.
//! - **The same field changed on both sides** to different values keeps
//!   the value whose JSON text sorts last (byte order). The rule needs no
//!   clocks and doesn't depend on which side is which, so every replica
//!   merging the same two versions, in either direction, writes the same
//!   record.
//! - **An edit beats a deletion:** a record (or field) deleted on one side
//!   and changed on the other is kept, changed, so nothing typed is lost.
//! - Order follows the base, with each side's new records after the record
//!   they followed (both sides' new records at one place: by id).
//!
//! When a side can't be read the merge doesn't guess ([`Structured`]); the
//! caller keeps the unreadable text recoverable.

use std::collections::{HashMap, HashSet};

/// One record: an id unique in its list, and fields in order. A field's
/// name is a path (a format flattens nested objects, so different keys of
/// one nested object merge separately); its value is JSON text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub fields: Vec<(String, String)>,
}

impl Record {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// A structured note read by its format: named free texts, and named lists
/// of records. A format always gives the same names in the same order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub texts: Vec<(String, String)>,
    pub lists: Vec<(String, Vec<Record>)>,
}

impl Parts {
    pub fn text(&self, name: &str) -> Option<&str> {
        self.texts.iter().find(|(n, _)| n == name).map(|(_, t)| t.as_str())
    }
    pub fn list(&self, name: &str) -> &[Record] {
        self.lists.iter().find(|(n, _)| n == name).map(|(_, l)| l.as_slice()).unwrap_or(&[])
    }
}

/// A structured note's format.
pub trait RecordFormat {
    /// The note's parts, or `None` when it can't be read.
    fn read(&self, text: &str) -> Option<Parts>;
    /// The note for `parts`, with derived fields recomputed from its records.
    fn write(&self, parts: &Parts) -> String;
}

/// How [`merge_structured`] went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Structured {
    /// Both sides read: merged by record.
    Merged(String),
    /// `ours` can't be read (someone is editing it as text): merge as text.
    OursUnreadable,
    /// `theirs` can't be read: `ours` stands, and the caller keeps `theirs`
    /// recoverable.
    TheirsUnreadable,
}

/// Merges `ours` and `theirs`, both changed from `base`, by record. A base
/// that can't be read counts as empty: every record is then new on both
/// sides, nothing is taken as deleted, and free texts that differ keep the
/// one that sorts last.
pub fn merge_structured(format: &dyn RecordFormat, base: &str, ours: &str, theirs: &str) -> Structured {
    let Some(our_parts) = format.read(ours) else { return Structured::OursUnreadable };
    let Some(their_parts) = format.read(theirs) else { return Structured::TheirsUnreadable };
    let base_parts = format.read(base);
    Structured::Merged(format.write(&merge_parts(base_parts.as_ref(), &our_parts, &their_parts)))
}

/// [`merge_structured`] on parts already read.
pub fn merge_parts(base: Option<&Parts>, ours: &Parts, theirs: &Parts) -> Parts {
    let mut names: Vec<&str> = ours.texts.iter().map(|(n, _)| n.as_str()).collect();
    names.extend(theirs.texts.iter().map(|(n, _)| n.as_str()).filter(|n| ours.text(n).is_none()));
    let texts = names
        .into_iter()
        .map(|name| {
            let (o, t) = (ours.text(name).unwrap_or(""), theirs.text(name).unwrap_or(""));
            let merged = match base.and_then(|b| b.text(name)) {
                Some(b) => crate::merge3(b, o, t),
                None if o == t => o.to_owned(),
                None => o.max(t).to_owned(),
            };
            (name.to_owned(), merged)
        })
        .collect();
    let mut names: Vec<&str> = ours.lists.iter().map(|(n, _)| n.as_str()).collect();
    names.extend(theirs.lists.iter().map(|(n, _)| n.as_str()).filter(|n| !ours.lists.iter().any(|(o, _)| o == n)));
    let lists = names
        .into_iter()
        .map(|name| (name.to_owned(), merge_records(base.map_or(&[][..], |b| b.list(name)), ours.list(name), theirs.list(name))))
        .collect();
    Parts { texts, lists }
}

/// Merges two lists of records changed from `base` (see the module comment).
pub fn merge_records(base: &[Record], ours: &[Record], theirs: &[Record]) -> Vec<Record> {
    let index = |list: &[Record]| -> HashMap<String, usize> { list.iter().enumerate().map(|(i, r)| (r.id.clone(), i)).collect() };
    let (b, o, t) = (index(base), index(ours), index(theirs));
    let mut merged: HashMap<&str, Record> = HashMap::new();
    let ids = base.iter().chain(ours).chain(theirs).map(|r| r.id.as_str());
    for id in ids {
        if merged.contains_key(id) {
            continue;
        }
        let (rb, ro, rt) = (b.get(id).map(|&i| &base[i]), o.get(id).map(|&i| &ours[i]), t.get(id).map(|&i| &theirs[i]));
        let record = match (rb, ro, rt) {
            (_, Some(ro), Some(rt)) if ro == rt => Some(ro.clone()),
            (_, Some(ro), Some(rt)) => Some(merge_fields(rb, ro, rt)),
            // Deleted on one side: gone, unless the other side changed it.
            (Some(rb), None, Some(rt)) => (rt != rb).then(|| rt.clone()),
            (Some(rb), Some(ro), None) => (ro != rb).then(|| ro.clone()),
            (None, Some(r), None) | (None, None, Some(r)) => Some(r.clone()),
            (_, None, None) => None,
        };
        if let Some(record) = record {
            merged.insert(id, record);
        }
    }
    let ids = |list: &[Record]| list.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    order(&ids(base), &ids(ours), &ids(theirs)).into_iter().filter_map(|id| merged.remove(id.as_str())).collect()
}

/// One record changed on both sides, field by field.
fn merge_fields(base: Option<&Record>, ours: &Record, theirs: &Record) -> Record {
    let get = |record: Option<&Record>, name: &str| record.and_then(|r| r.field(name).map(str::to_owned));
    let keys = |record: &Record| record.fields.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    let base_keys = base.map(keys).unwrap_or_default();
    let mut fields = Vec::new();
    for name in order(&base_keys, &keys(ours), &keys(theirs)) {
        let (b, o, t) = (get(base, &name), get(Some(ours), &name), get(Some(theirs), &name));
        let value = if o == t {
            o
        } else if o == b {
            t
        } else if t == b {
            o
        } else {
            // Both changed it: an edit beats a removal, else the later-sorting value.
            match (o, t) {
                (Some(o), Some(t)) => Some(o.max(t)),
                (o, t) => o.or(t),
            }
        };
        if let Some(value) = value {
            fields.push((name, value));
        }
    }
    Record { id: ours.id.clone(), fields }
}

/// Every key of the three lists, once: the base's order, each side's new
/// keys right after the key they followed on that side (nearest key the
/// base has); where both sides put new keys at one place, the side whose
/// first new key sorts first goes first. The same whichever side is which.
fn order(base: &[String], ours: &[String], theirs: &[String]) -> Vec<String> {
    let in_base: HashSet<&str> = base.iter().map(String::as_str).collect();
    let (mut ours_runs, mut theirs_runs) = (runs(&in_base, ours), runs(&in_base, theirs));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut emit = |anchor: Option<String>, out: &mut Vec<String>| {
        let mut groups: Vec<Vec<String>> = [ours_runs.remove(&anchor), theirs_runs.remove(&anchor)].into_iter().flatten().collect();
        groups.sort_by(|a, b| a[0].cmp(&b[0]));
        for key in groups.into_iter().flatten() {
            if seen.insert(key.clone()) {
                out.push(key);
            }
        }
    };
    emit(None, &mut out);
    for key in base {
        out.push(key.clone());
        emit(Some(key.clone()), &mut out);
    }
    out
}

/// A side's new keys (those the base hasn't), by the base key they follow
/// (`None`: the start).
fn runs(in_base: &HashSet<&str>, side: &[String]) -> HashMap<Option<String>, Vec<String>> {
    let mut runs: HashMap<Option<String>, Vec<String>> = HashMap::new();
    let mut after = None;
    for key in side {
        if in_base.contains(key.as_str()) {
            after = Some(key.clone());
        } else {
            runs.entry(after.clone()).or_default().push(key.clone());
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, fields: &[(&str, &str)]) -> Record {
        Record { id: id.into(), fields: fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect() }
    }

    #[test]
    fn orders_new_keys_after_what_they_followed_the_same_either_way() {
        let s = |v: &[&str]| v.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        let (base, ours, theirs) = (s(&["a", "b", "c"]), s(&["a", "x", "b", "c"]), s(&["a", "y", "b", "c", "z"]));
        assert_eq!(order(&base, &ours, &theirs), s(&["a", "x", "y", "b", "c", "z"]));
        assert_eq!(order(&base, &theirs, &ours), s(&["a", "x", "y", "b", "c", "z"]));
        // Added on both sides: once.
        assert_eq!(order(&[], &s(&["q", "r"]), &s(&["r"])), s(&["q", "r"]));
    }

    #[test]
    fn fields_merge_and_conflicts_pick_the_same_value_either_way() {
        let base = record("a", &[("x", "1"), ("y", "1"), ("c", "\"red\"")]);
        let ours = record("a", &[("x", "2"), ("y", "1"), ("c", "\"blue\"")]);
        let theirs = record("a", &[("x", "1"), ("y", "3"), ("c", "\"green\"")]);
        let one = merge_records(&[base.clone()], &[ours.clone()], &[theirs.clone()]);
        let other = merge_records(&[base], &[theirs], &[ours]);
        assert_eq!(one, other);
        // x and y each changed on one side; c on both, so the later-sorting value.
        assert_eq!(one, vec![record("a", &[("x", "2"), ("y", "3"), ("c", "\"green\"")])]);
    }

    #[test]
    fn an_edit_beats_a_deletion() {
        let base = [record("a", &[("x", "1")]), record("b", &[("x", "1")])];
        let ours = [record("a", &[("x", "1")])];
        let theirs = [record("a", &[("x", "1")]), record("b", &[("x", "5")])];
        assert_eq!(merge_records(&base, &ours, &theirs), vec![record("a", &[("x", "1")]), record("b", &[("x", "5")])]);
        // Deleted on one side, untouched on the other: deleted.
        let theirs = [record("a", &[("x", "1")]), record("b", &[("x", "1")])];
        assert_eq!(merge_records(&base, &ours, &theirs), vec![record("a", &[("x", "1")])]);
        // A field removed on one side and changed on the other: kept, changed.
        let base = [record("a", &[("x", "1"), ("note", "\"n\"")])];
        let ours = [record("a", &[("x", "1")])];
        let theirs = [record("a", &[("x", "1"), ("note", "\"m\"")])];
        assert_eq!(merge_records(&base, &ours, &theirs), vec![record("a", &[("x", "1"), ("note", "\"m\"")])]);
    }
}
