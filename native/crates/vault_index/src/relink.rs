//! Which links a catalog change can re-resolve, so only those are resolved
//! again (until October 18, 2026 every reference of the vault was, after
//! any note was added, removed, renamed or given an alias).
//!
//! The page resolver (`pageResolver`) looks a link up only under names that
//! end in the link's last path component: its path candidates (the current
//! folder, then each parent, or the explicit path) with and without `.md`,
//! its path as a unique suffix, and, for wiki links, the same names in any
//! case and the aliases. A page or file can change a link's resolution
//! only by adding or removing such a name. So each link has a **key**, its
//! last path component lowercased, and each page has keys: its file name
//! lowercased with and without `.md`, and the last component of each alias;
//! files and folders (which occupy names) the same as pages. A catalog
//! change re-resolves exactly the notes holding a link whose key is among
//! the changed pages' and entries' keys.
//!
//! Links whose last component the resolver normalizes away (`..`, `.`, a
//! trailing `/`) can't be keyed; their notes are re-resolved after every
//! catalog change. Links that never resolve to a page (web addresses,
//! malformed ones) have no key.

use note_model::rename::decode_uri_component;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What a link depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dependency {
    /// Pages and entries with this key.
    Key(String),
    /// Any change.
    Always,
    /// None: its resolution never changes with the catalog.
    None,
}

/// `/^[a-z][a-z\d+.-]*:/i`.
fn has_scheme(text: &str) -> bool {
    let b = text.as_bytes();
    if !b.first().is_some_and(u8::is_ascii_alphabetic) {
        return false;
    }
    for &c in &b[1..] {
        if c == b':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-')) {
            return false;
        }
    }
    false
}

fn last_key(target: &str) -> Dependency {
    match target.rsplit('/').next().unwrap_or(target) {
        "" | "." | ".." => Dependency::Always,
        last => Dependency::Key(last.to_lowercase()),
    }
}

/// A link's dependency, read from its raw target as `resolve_state` reads it.
pub fn dependency(raw: &str) -> Dependency {
    if raw.is_empty() || raw.chars().any(|c| c < '\u{20}') {
        return Dependency::None;
    }
    let wiki = raw.starts_with("brain-note:");
    let mut target = if wiki {
        match decode_uri_component(&raw[11..]) {
            Some(target) => target,
            None => return Dependency::None,
        }
    } else {
        let t = raw.strip_prefix('<').unwrap_or(raw);
        let t = t.strip_suffix('>').unwrap_or(t);
        // `.replace(/\\([\\()[\] ])/g, '$1')`.
        let mut out = String::with_capacity(t.len());
        let mut chars = t.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\'
                && let Some(&next) = chars.peek()
                && matches!(next, '\\' | '(' | ')' | '[' | ']' | ' ')
            {
                out.push(next);
                chars.next();
                continue;
            }
            out.push(c);
        }
        out
    };
    if target.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:")) {
        // The file's vault path: keyed by its name like any other.
        let path = target[5..].split(['#', '?']).next().unwrap_or_default();
        return match decode_uri_component(path) {
            Some(path) => last_key(&path),
            None => Dependency::None,
        };
    }
    if !wiki && has_scheme(&target) {
        return Dependency::None;
    }
    if let Some(hash) = target.find('#') {
        target.truncate(hash);
    }
    match decode_uri_component(&target) {
        Some(decoded) => target = decoded,
        None if !wiki => return Dependency::None,
        None => {}
    }
    if target.is_empty() || target.contains('\\') {
        return Dependency::None;
    }
    last_key(&target)
}

/// The keys of a page (a note with its aliases, or an attachment), and of
/// any file or folder (with no aliases).
pub fn page_keys(path: &str, aliases: &[String], out: &mut HashSet<String>) {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    if let Some(stem) = name.strip_suffix(".md") {
        out.insert(stem.to_owned());
    }
    out.insert(name);
    for alias in aliases {
        if let Some(last) = alias.rsplit('/').next().filter(|l| !l.is_empty()) {
            out.insert(last.to_lowercase());
        }
    }
}

/// A note's links' keys, each once, and whether one depends on every change.
pub fn dependencies<'a>(targets: impl IntoIterator<Item = &'a str>) -> (Vec<String>, bool) {
    let mut keys = Vec::new();
    let mut always = false;
    for target in targets {
        match dependency(target) {
            Dependency::Key(key) => keys.push(key),
            Dependency::Always => always = true,
            Dependency::None => {}
        }
    }
    keys.sort_unstable();
    keys.dedup();
    (keys, always)
}

/// The notes holding links, by key (notes by number, so sets hash numbers).
#[derive(Default)]
pub struct LinkKeys {
    ids: HashMap<Arc<str>, u32>,
    /// Each number's note and its keys (`None`: free).
    notes: Vec<Option<(Arc<str>, Vec<String>)>>,
    free: Vec<u32>,
    by_key: HashMap<String, HashSet<u32>>,
    always: HashSet<u32>,
}

impl LinkKeys {
    /// A note's links' dependencies (replacing what it had).
    pub fn set<'a>(&mut self, path: &str, targets: impl IntoIterator<Item = &'a str>) {
        let (keys, always) = dependencies(targets);
        self.set_keys(path, keys, always);
    }

    /// [`LinkKeys::set`] with [`dependencies`] worked out already (many
    /// notes' on a few threads).
    pub fn set_keys(&mut self, path: &str, keys: Vec<String>, always: bool) {
        // A note seen before: only the keys that changed move (both lists
        // are sorted).
        if let Some(&id) = self.ids.get(path)
            && let Some((_, old)) = &mut self.notes[id as usize]
        {
            let old = std::mem::take(old);
            for key in old.iter().filter(|k| keys.binary_search(k).is_err()) {
                if let Some(notes) = self.by_key.get_mut(key) {
                    notes.remove(&id);
                    if notes.is_empty() {
                        self.by_key.remove(key);
                    }
                }
            }
            for key in keys.iter().filter(|k| old.binary_search(k).is_err()) {
                self.by_key.entry(key.clone()).or_default().insert(id);
            }
            if always {
                self.always.insert(id);
            } else {
                self.always.remove(&id);
            }
            if let Some((_, slot)) = &mut self.notes[id as usize] {
                *slot = keys;
            }
            return;
        }
        let note: Arc<str> = Arc::from(path);
        let id = match self.free.pop() {
            Some(id) => id,
            None => {
                self.notes.push(None);
                (self.notes.len() - 1) as u32
            }
        };
        self.ids.insert(note.clone(), id);
        if always {
            self.always.insert(id);
        }
        for key in &keys {
            self.by_key.entry(key.clone()).or_default().insert(id);
        }
        self.notes[id as usize] = Some((note, keys));
    }

    pub fn remove(&mut self, path: &str) {
        let Some(id) = self.ids.remove(path) else { return };
        if let Some((_, keys)) = self.notes[id as usize].take() {
            for key in keys {
                if let Some(notes) = self.by_key.get_mut(&key) {
                    notes.remove(&id);
                    if notes.is_empty() {
                        self.by_key.remove(&key);
                    }
                }
            }
        }
        self.always.remove(&id);
        self.free.push(id);
    }

    /// Every note to resolve again after pages and entries with `keys`
    /// changed.
    pub fn affected(&self, keys: &HashSet<String>) -> HashSet<Arc<str>> {
        let mut ids: HashSet<u32> = self.always.clone();
        for key in keys {
            if let Some(notes) = self.by_key.get(key) {
                ids.extend(notes);
            }
        }
        ids.into_iter().filter_map(|id| self.notes[id as usize].as_ref().map(|(note, _)| note.clone())).collect()
    }

    pub fn clear(&mut self) {
        *self = LinkKeys::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_links_by_their_last_component() {
        let key = |k: &str| Dependency::Key(k.into());
        assert_eq!(dependency("brain-note:Lesson%20one"), key("lesson one"));
        assert_eq!(dependency("brain-note:sub%2F%E6%97%A5%E6%9C%AC%E8%AA%9E%23Part"), key("日本語"));
        assert_eq!(dependency("brain-note:notes%2FLearning.md"), key("learning.md"));
        assert_eq!(dependency("../Other/Target.md#x"), key("target.md"));
        assert_eq!(dependency("<Course/Lesson%20one.md>"), key("lesson one.md"));
        assert_eq!(dependency("file:///v/Notes/A%20B.md#p"), key("a b.md"));
        assert_eq!(dependency("brain-note:.."), Dependency::Always);
        assert_eq!(dependency("brain-note:Course%2F"), Dependency::Always);
        assert_eq!(dependency("https://example.com/Target"), Dependency::None);
        assert_eq!(dependency("#heading"), Dependency::None);
        assert_eq!(dependency("brain-note:%E0"), Dependency::None);
        // A page's keys meet its links' keys.
        let mut keys = HashSet::new();
        page_keys("Course/Lesson One.md", &["notes/Learning".into()], &mut keys);
        assert!(keys.contains("lesson one") && keys.contains("lesson one.md") && keys.contains("learning"));
    }

    #[test]
    fn finds_the_notes_a_change_affects() {
        let mut index = LinkKeys::default();
        index.set("a.md", ["brain-note:Target", "https://x.org"]);
        index.set("b.md", ["brain-note:Other", "brain-note:.."]);
        index.set("c.md", ["brain-note:Target%23Part"]);
        let affected = |index: &LinkKeys, keys: &[&str]| {
            let mut v: Vec<String> = index.affected(&keys.iter().map(|k| k.to_string()).collect()).iter().map(|n| n.to_string()).collect();
            v.sort();
            v
        };
        assert_eq!(affected(&index, &["target"]), ["a.md", "b.md", "c.md"]);
        assert_eq!(affected(&index, &["other"]), ["b.md"]);
        index.set("c.md", ["brain-note:Elsewhere"]);
        index.remove("b.md");
        assert_eq!(affected(&index, &["target"]), ["a.md"]);
        assert!(affected(&index, &["missing"]).is_empty());
    }
}
