//! Which notes a rename, move or copy rewrites, and how: the one link pass
//! behind `FileOperations.run` (`electron/file-operations.ts`) and
//! `moveFile` (`electron/vault-rename.ts`), over `renameLinks`
//! (`note_model::rename`).
//!
//! Incoming links to moved files are rewritten to their new paths; a moved
//! or copied note's own resolved links are rebased to absolute vault paths
//! when [`Rebase`] says so, so they keep pointing at the same files from the
//! new folder. Labels, fragments and the rest of each note survive.
//!
//! **Which notes are read:** the vault index knows every note's link
//! targets (`renameLinkTargets`), so only the moved notes and the notes
//! with a target resolving to a moved file are read ([`LinkSource`], as
//! Electron's scan cache's `targets`). Without the index ([`scan_source`])
//! every note is read and those mentioning a moved file's name, alias or
//! their URL forms are candidates. (Until October 18, 2026 the note pane's
//! rename and the explorer each read every note of the vault, with planners
//! of their own.)

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use aho_corasick::AhoCorasick;
use note_model::rename::{PageResolver, RenameOptions, encode_uri_component, page_aliases, rename_links};

use crate::listing::scan;
use crate::paths::{base_name, is_markdown, parent_of};

/// Notes over the editor's 5 MB limit aren't read (`readNote`'s `LIMIT`).
const NOTE_LIMIT: u64 = 5 * 1024 * 1024;

/// What a link pass resolves against and which notes it reads.
pub struct LinkSource {
    /// The notes and every other file as pages, with the folders and files
    /// occupying names (`moveFile`'s catalog).
    pub resolver: Arc<PageResolver>,
    /// The notes that may name a moved file, the moved notes among them.
    pub candidates: Vec<String>,
}

/// Supplies a [`LinkSource`] for a move (old path to new path); `None`
/// when it can't yet (the index's first scan), and the pass reads the vault.
pub type LinkSourceFn = Arc<dyn Fn(&HashMap<String, String>) -> Option<LinkSource> + Send + Sync>;

/// When a note's own links are rebased to absolute paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rebase {
    /// Every moved or copied note (`FileOperations`: `rebase: !!mapped`).
    Moved,
    /// A moved note whose folder changed (`moveFile`: `rebase: file === from
    /// && dirname(from) !== dirname(to)`).
    AcrossFolders,
}

/// One note's rewrite: where its text goes (its moved path, if it moved)
/// and the text before and after.
pub struct Rewrite {
    pub note: String,
    pub destination: String,
    pub before: String,
    pub after: String,
}

/// Reads a note as the pass does: Markdown of at most 5 MB.
pub fn read_note(root: &Path, path: &str) -> Option<String> {
    let file = root.join(path);
    if !is_markdown(path) || std::fs::metadata(&file).ok()?.len() > NOTE_LIMIT {
        return None;
    }
    std::fs::read_to_string(file).ok()
}

/// The pass without an index: a walk of the vault, every note read for
/// its aliases, and candidates by name.
pub fn scan_source(root: &Path, paths: &HashMap<String, String>) -> LinkSource {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    let mut notes: Vec<(String, String)> = Vec::new();
    for entry in scan(root) {
        if entry.folder {
            folders.push(entry.path);
            continue;
        }
        if is_markdown(&entry.path)
            && let Some(text) = read_note(root, &entry.path)
        {
            notes.push((entry.path.clone(), text));
        }
        files.push(entry.path);
    }
    let pages: Vec<(String, Vec<String>)> = notes
        .iter()
        .map(|(path, content)| (path.clone(), page_aliases(content)))
        .chain(files.iter().filter(|f| !is_markdown(f)).map(|f| (f.clone(), Vec::new())))
        .collect();
    let aliases: HashMap<&str, &Vec<String>> = pages.iter().map(|(p, a)| (p.as_str(), a)).collect();
    // A link names a file by its name, an alias or their URL forms: notes
    // mentioning none of these can't point at a moved file.
    let mut needles: Vec<String> = Vec::new();
    for file in paths.keys() {
        let name = base_name(file);
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        needles.push(stem.to_lowercase());
        needles.push(encode_uri_component(stem).to_lowercase());
        for alias in aliases.get(file.as_str()).into_iter().flat_map(|a| a.iter()) {
            needles.push(alias.to_lowercase());
        }
    }
    needles.retain(|n| !n.is_empty());
    needles.sort();
    needles.dedup();
    let candidates = match AhoCorasick::new(&needles) {
        Ok(matcher) => notes
            .iter()
            .filter(|(path, content)| paths.contains_key(path) || matcher.is_match(&content.to_lowercase()))
            .map(|(path, _)| path.clone())
            .collect(),
        Err(_) => notes.iter().map(|(path, _)| path.clone()).collect(),
    };
    let resolver = Arc::new(PageResolver::new(&root.to_string_lossy(), &pages, &folders, &files));
    LinkSource { resolver, candidates }
}

/// The rewrites for `paths` (old path to new path, every moved or copied
/// file). With `copy`, only the copies' own links change. `read` gives a
/// candidate's text (`None`: skipped).
pub fn plan_rewrites(
    root: &Path,
    source: &LinkSource,
    read: &dyn Fn(&str) -> Option<String>,
    paths: &HashMap<String, String>,
    copy: bool,
    rebase: Rebase,
) -> Result<Vec<Rewrite>, String> {
    let root_text = root.to_string_lossy().into_owned();
    let mut rewrites = Vec::new();
    for note in &source.candidates {
        let mapped = paths.get(note);
        if copy && mapped.is_none() {
            continue;
        }
        let Some(content) = read(note) else { continue };
        let resolve = |raw: &str| source.resolver.resolve(note, raw);
        let rebased = match (rebase, mapped) {
            (_, None) => false,
            (Rebase::Moved, Some(_)) => true,
            (Rebase::AcrossFolders, Some(to)) => parent_of(note) != parent_of(to),
        };
        let options = RenameOptions { rebase: rebased, root: Some(&root_text), paths: Some(paths) };
        let next = rename_links(&content, "", "", &resolve, options).map_err(str::to_owned)?;
        if next == content {
            continue;
        }
        rewrites.push(Rewrite {
            note: note.clone(),
            destination: mapped.cloned().unwrap_or_else(|| note.clone()),
            before: content,
            after: next,
        });
    }
    Ok(rewrites)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn reads_only_candidates_and_rebases_by_rule() {
        let root = std::env::temp_dir().join(format!("vault-ops-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("A")).unwrap();
        std::fs::write(root.join("Target.md"), "# Target\n").unwrap();
        std::fs::write(root.join("A/Source.md"), "See [[Target]] and [[Other]].\n").unwrap();
        std::fs::write(root.join("Other.md"), "No links.\n").unwrap();
        let paths = HashMap::from([("Target.md".to_owned(), "B/Target.md".to_owned())]);
        // Without the index: candidates by name, every note read.
        let scanned = scan_source(&root, &paths);
        assert_eq!(scanned.candidates, ["A/Source.md", "Target.md"]);
        // With the index's candidates, only they are read.
        let reads = RefCell::new(Vec::new());
        let read = |note: &str| {
            reads.borrow_mut().push(note.to_owned());
            read_note(&root, note)
        };
        let source = LinkSource { resolver: scanned.resolver.clone(), candidates: vec!["A/Source.md".into()] };
        let rewrites = plan_rewrites(&root, &source, &read, &paths, false, Rebase::Moved).unwrap();
        assert_eq!(*reads.borrow(), ["A/Source.md"]);
        assert_eq!(rewrites[0].after, "See [[/B/Target]] and [[Other]].\n");
        // A rename in place (moveFile) leaves the renamed note's own links alone.
        std::fs::write(root.join("Target.md"), "# Target\n[[Other]]\n").unwrap();
        let rename = HashMap::from([("Target.md".to_owned(), "Renamed.md".to_owned())]);
        let source = scan_source(&root, &rename);
        let rewrites = plan_rewrites(&root, &source, &|n| read_note(&root, n), &rename, false, Rebase::AcrossFolders).unwrap();
        assert_eq!(rewrites.len(), 1, "only the source");
        let moved = plan_rewrites(&root, &source, &|n| read_note(&root, n), &rename, false, Rebase::Moved).unwrap();
        assert_eq!(moved.len(), 2, "FileOperations rebases the moved note too");
        let _ = std::fs::remove_dir_all(&root);
    }
}
