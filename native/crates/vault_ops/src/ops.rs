//! `FileOperations` (`electron/file-operations.ts`): the explorer's move,
//! copy, rename, create and Trash operations, each one reversible step in a
//! vault-scoped history.
//!
//! An operation captures the affected subtrees as a manifest (each path a
//! folder or a file's SHA-256), with every file's bytes copied into a disk
//! journal named by its hash. The operation is the transition from the
//! `before` manifest to the `after` one; undo is the reverse transition and
//! redo the forward one again. A transition first verifies that the disk
//! still matches its starting manifest, so undo never discards edits made
//! since (the entry stays available instead), and it rolls back what it
//! did when a step fails.
//!
//! Trash is injected (the system Trash in the app, a scratch folder in
//! tests). The recovery plan is written beside the blobs before originals
//! change; the journal is removed at a normal shutdown ([`FileOperations::dispose`])
//! unless a rollback met an external conflict.

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::links::{LinkSourceFn, Rebase, plan_rewrites, read_note, scan_source};
use crate::paths::{base_name, extension, guarded_path, is_markdown, join, remap_path, safe_path, selection_roots, valid_name, within};
use crate::settings::{SETTINGS_FILE, remap_settings};

/// What a request asks for (`FileOperation.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Move `paths` into `folder`, or rename one item with `name`.
    Move,
    /// Copy `paths` into `folder` with collision-free names (Duplicate,
    /// Paste, Option-drag).
    Copy,
    /// Move `paths` to the Trash.
    Delete,
    /// Create the folder `name` in `folder`.
    Mkdir,
    /// Create the file `name` in `folder` (a Markdown note starts with the
    /// Unique Note properties).
    Create,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub kind: Kind,
    pub paths: Vec<String>,
    /// The destination folder (`""` is the vault root).
    pub folder: String,
    pub name: Option<String>,
}

impl Request {
    pub fn new(kind: Kind, paths: Vec<String>, folder: impl Into<String>, name: Option<String>) -> Request {
        Request { kind, paths, folder: folder.into(), name }
    }
}

/// What an operation, undo or redo did (`FileOperationResult` without the
/// snapshot).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Moved roots, old path to new path.
    pub moved: Vec<(String, String)>,
    /// Paths that no longer exist (and weren't moved).
    pub removed: Vec<String>,
    /// What the explorer selects afterwards.
    pub selected: Vec<String>,
    /// The labels of the next undo and redo.
    pub undo: Option<String>,
    pub redo: Option<String>,
    /// Every path the operation wrote, created or removed (the moved files,
    /// the notes whose links it rewrote, the settings note): the vault
    /// index takes them at once.
    pub written: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Directory,
    File(String),
}

type Manifest = BTreeMap<String, Item>;

#[derive(Clone, Debug)]
struct Transaction {
    id: String,
    sources: Vec<String>,
    label: String,
    roots: Vec<String>,
    before: Manifest,
    after: Manifest,
    moves: Vec<(String, String)>,
    selected: Vec<String>,
}

/// `conflict()`'s message.
pub const CONFLICT: &str = "Files changed since this operation. Nothing was overwritten. Resolve those changes before undoing or retrying.";
/// The history keeps this many operations per vault (spec: 50).
const HISTORY: usize = 50;

pub type Trash = Box<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;
/// A three-way merge of a note's text: `(base, ours, theirs)`.
pub type MergeFn = std::sync::Arc<dyn Fn(&str, &str, &str) -> String + Send + Sync>;

pub struct FileOperations {
    root: PathBuf,
    journal: PathBuf,
    trash: Trash,
    undo_stack: Vec<Transaction>,
    redo_stack: Vec<Transaction>,
    recovery_required: bool,
    serial: u64,
    /// The vault index's link targets, when the app has one.
    link_source: Option<LinkSourceFn>,
    /// How a link rewrite merges into a note that changed meanwhile
    /// (`text_crdt::merge3` unless the app gives one that merges structured
    /// notes by record).
    merge: Option<MergeFn>,
}

fn io(error: std::io::Error) -> String {
    error.to_string()
}

fn hash_bytes(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Streams a file through SHA-256 (attachments never sit in memory whole).
fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(io)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer).map_err(io)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(hex(&digest.finalize()))
}

/// Copies `from` to a path that must not exist yet (`COPYFILE_EXCL`).
fn copy_exclusive(from: &Path, to: &Path) -> Result<(), String> {
    let mut source = std::fs::File::open(from).map_err(io)?;
    let mut target = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(io)?;
    std::io::copy(&mut source, &mut target).map_err(io)?;
    Ok(())
}

fn absent(error: std::io::Error) -> Result<Option<std::fs::Metadata>, String> {
    if error.kind() == std::io::ErrorKind::NotFound { Ok(None) } else { Err(error.to_string()) }
}

fn lstat(path: &Path) -> Result<Option<std::fs::Metadata>, String> {
    std::fs::symlink_metadata(path).map(Some).or_else(absent)
}

/// A step a failed transition undoes.
enum Undo {
    Restore { prefix: String },
    Mkdir(PathBuf),
    Rmdir(PathBuf),
    CopyBack { blob: PathBuf, to: PathBuf },
    Unlink { path: PathBuf, hash: String },
}

impl FileOperations {
    /// Operations on the vault at `root`, journaled in `journal` (created on
    /// first use).
    pub fn new(root: impl Into<PathBuf>, journal: impl Into<PathBuf>, trash: Trash) -> FileOperations {
        FileOperations {
            root: root.into(),
            journal: journal.into(),
            trash,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            recovery_required: false,
            serial: 0,
            link_source: None,
            merge: None,
        }
    }

    /// Merges link rewrites into notes that changed meanwhile with `merge`
    /// (the app's, which merges drawings, artboards and libraries by record).
    pub fn set_merge(&mut self, merge: MergeFn) {
        self.merge = Some(merge);
    }

    /// Lets moves read only the notes the vault index says may link to the
    /// moved files (`links::LinkSource`).
    pub fn set_link_source(&mut self, source: LinkSourceFn) {
        self.link_source = Some(source);
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The labels of the next undo and redo (`history`).
    pub fn history(&self) -> (Option<String>, Option<String>) {
        (self.undo_stack.last().map(|t| t.label.clone()), self.redo_stack.last().map(|t| t.label.clone()))
    }

    /// Removes the journal at a normal shutdown, keeping it when a failed
    /// rollback left recovery copies.
    pub fn dispose(&self) {
        if !self.recovery_required {
            let _ = std::fs::remove_dir_all(&self.journal);
        }
    }

    fn blob(&self, hash: &str) -> PathBuf {
        self.journal.join(hash)
    }

    fn capture(&self, roots: &[String], store: bool) -> Result<Manifest, String> {
        let mut entries = Manifest::new();
        std::fs::create_dir_all(&self.journal).map_err(io)?;
        let mut stack: Vec<String> = selection_roots(roots).into_iter().rev().collect();
        while let Some(file) = stack.pop() {
            let absolute = guarded_path(&self.root, &file)?;
            let Some(meta) = lstat(&absolute)? else { continue };
            let kind = meta.file_type();
            if kind.is_symlink() || (!kind.is_file() && !kind.is_dir()) {
                return Err("File operations do not follow symbolic links or special files.".into());
            }
            if kind.is_dir() {
                entries.insert(file.clone(), Item::Directory);
                let mut names: Vec<String> =
                    std::fs::read_dir(&absolute).map_err(io)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
                names.sort();
                for name in names.into_iter().rev() {
                    stack.push(format!("{file}/{name}"));
                }
            } else {
                let digest = hash_file(&absolute)?;
                if store {
                    let blob = self.blob(&digest);
                    match copy_exclusive(&absolute, &blob) {
                        Ok(()) => {}
                        Err(_) if blob.exists() => {}
                        Err(error) => return Err(error),
                    }
                    if hash_file(&blob)? != digest {
                        let _ = std::fs::remove_file(&blob);
                        return Err(CONFLICT.into());
                    }
                }
                entries.insert(file, Item::File(digest));
            }
        }
        Ok(entries)
    }

    fn content(&self, text: &str) -> Result<Item, String> {
        let digest = hash_bytes(text.as_bytes());
        let blob = self.blob(&digest);
        std::fs::create_dir_all(&self.journal).map_err(io)?;
        if !blob.exists() {
            std::fs::write(&blob, text).map_err(io)?;
        }
        Ok(Item::File(digest))
    }

    fn verify(&self, roots: &[String], expected: &Manifest) -> Result<(), String> {
        if self.capture(roots, false)? != *expected { Err(CONFLICT.into()) } else { Ok(()) }
    }

    fn transition(&mut self, roots: &[String], before: &Manifest, after: &Manifest, trash_roots: &[String]) -> Result<(), String> {
        self.verify(roots, before)?;
        let mut rollback: Vec<Undo> = Vec::new();
        let result = self.apply(before, after, trash_roots, &mut rollback);
        let Err(error) = result else { return Ok(()) };
        let mut failed = false;
        for step in rollback.into_iter().rev() {
            if self.revert(step, before).is_err() {
                failed = true;
            }
        }
        if failed {
            self.recovery_required = true;
            return Err(format!(
                "Operation stopped because files changed externally. Recovery copies remain in {}. No external file was overwritten.",
                self.journal.display()
            ));
        }
        Err(error)
    }

    fn apply(&self, before: &Manifest, after: &Manifest, trash_roots: &[String], rollback: &mut Vec<Undo>) -> Result<(), String> {
        let mut changed: Vec<&String> = before.keys().chain(after.keys()).filter(|f| before.get(*f) != after.get(*f)).collect();
        changed.sort();
        changed.dedup();
        for file in trash_roots {
            (self.trash)(&self.root.join(file))?;
            rollback.push(Undo::Restore { prefix: file.clone() });
        }
        changed.sort_by_key(|f| std::cmp::Reverse(f.len()));
        for file in &changed {
            let Some(item) = before.get(*file) else { continue };
            if trash_roots.iter().any(|parent| within(file, parent)) {
                continue;
            }
            let absolute = self.root.join(file);
            match item {
                Item::Directory => {
                    std::fs::remove_dir(&absolute).map_err(io)?;
                    rollback.push(Undo::Mkdir(absolute));
                }
                Item::File(hash) => {
                    if hash_file(&absolute)? != *hash {
                        return Err(CONFLICT.into());
                    }
                    std::fs::remove_file(&absolute).map_err(io)?;
                    rollback.push(Undo::CopyBack { blob: self.blob(hash), to: absolute });
                }
            }
        }
        changed.sort_by_key(|f| f.len());
        for file in &changed {
            let Some(item) = after.get(*file) else { continue };
            // Revalidate the parents after planning.
            let absolute = guarded_path(&self.root, file)?;
            match item {
                Item::Directory => {
                    std::fs::create_dir(&absolute).map_err(io)?;
                    rollback.push(Undo::Rmdir(absolute));
                }
                Item::File(hash) => {
                    copy_exclusive(&self.blob(hash), &absolute)?;
                    rollback.push(Undo::Unlink { path: absolute, hash: hash.clone() });
                }
            }
        }
        Ok(())
    }

    fn revert(&self, step: Undo, before: &Manifest) -> Result<(), String> {
        match step {
            Undo::Restore { prefix } => {
                let mut items: Vec<(&String, &Item)> = before.iter().filter(|(name, _)| within(name, &prefix)).collect();
                items.sort_by_key(|(name, _)| name.len());
                for (name, item) in items {
                    let to = self.root.join(name);
                    match item {
                        Item::Directory => std::fs::create_dir(&to).map_err(io)?,
                        Item::File(hash) => copy_exclusive(&self.blob(hash), &to)?,
                    }
                }
                Ok(())
            }
            Undo::Mkdir(path) => std::fs::create_dir(path).map_err(io),
            Undo::Rmdir(path) => std::fs::remove_dir(path).map_err(io),
            Undo::CopyBack { blob, to } => copy_exclusive(&blob, &to),
            Undo::Unlink { path, hash } => {
                if hash_file(&path)? != hash {
                    return Err(CONFLICT.into());
                }
                std::fs::remove_file(path).map_err(io)
            }
        }
    }

    fn outcome(&self, moved: Vec<(String, String)>, removed: Vec<String>, selected: Vec<String>, written: Vec<String>) -> Outcome {
        let (undo, redo) = self.history();
        Outcome { moved, removed, selected, undo, redo, written }
    }

    /// Undoes the last operation. A changed subtree refuses with
    /// [`CONFLICT`] and keeps the entry.
    pub fn undo(&mut self) -> Result<Outcome, String> {
        self.step(true)
    }

    pub fn redo(&mut self) -> Result<Outcome, String> {
        self.step(false)
    }

    fn step(&mut self, undo: bool) -> Result<Outcome, String> {
        let stack = if undo { &self.undo_stack } else { &self.redo_stack };
        let Some(tx) = stack.last().cloned() else {
            return Err(format!("Nothing to {}.", if undo { "undo" } else { "redo" }));
        };
        let (from, to) = if undo { (&tx.after, &tx.before) } else { (&tx.before, &tx.after) };
        self.transition(&tx.roots, from, to, &[])?;
        if undo {
            self.undo_stack.pop();
            self.redo_stack.push(tx.clone());
        } else {
            self.redo_stack.pop();
            self.undo_stack.push(tx.clone());
        }
        let moves: Vec<(String, String)> =
            if undo { tx.moves.iter().map(|(a, b)| (b.clone(), a.clone())).collect() } else { tx.moves.clone() };
        let removed = from
            .keys()
            .filter(|f| !to.contains_key(*f) && !moves.iter().any(|(old, _)| within(f, old)))
            .cloned()
            .collect();
        let selected = if undo { tx.sources.iter().filter(|f| to.contains_key(*f)).cloned().collect() } else { tx.selected.clone() };
        let written = from.keys().chain(to.keys()).cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        Ok(self.outcome(moves, removed, selected, written))
    }

    /// Runs one operation as one history entry.
    pub fn run(&mut self, request: &Request) -> Result<Outcome, String> {
        let root = self.root.clone();
        let sources = selection_roots(&request.paths);
        if sources.is_empty() && !matches!(request.kind, Kind::Mkdir | Kind::Create) {
            return Err("Select at least one file or folder.".into());
        }
        for file in &sources {
            safe_path(&root, file, false)?;
        }
        let folder = request.folder.as_str();
        if !folder.is_empty() && !safe_path(&root, folder, false)?.is_dir() {
            return Err("Choose a destination folder.".into());
        }
        if let Some(name) = &request.name
            && !valid_name(name)
        {
            return Err("Choose a valid file or folder name.".into());
        }
        if request.name.is_some() && sources.len() > 1 {
            return Err("Rename one item at a time.".into());
        }
        let mut moves: Vec<(String, String)> = Vec::new();
        let mut destinations: Vec<String> = Vec::new();
        if request.kind != Kind::Delete {
            for file in &sources {
                let mut name = request.name.clone().unwrap_or_else(|| base_name(file).to_owned());
                if request.name.is_some()
                    && root.join(file).is_file()
                    && extension(&name).to_lowercase() != extension(file).to_lowercase()
                {
                    return Err("Keep the file extension when renaming.".into());
                }
                if request.kind == Kind::Copy {
                    let ext = extension(&name).to_owned();
                    let base = name[..name.len() - ext.len()].to_owned();
                    let mut i = 0;
                    while lstat(&root.join(join(folder, &name)))?.is_some() || destinations.contains(&join(folder, &name)) {
                        i += 1;
                        name = format!("{base} copy{}{ext}", if i == 1 { String::new() } else { format!(" {i}") });
                    }
                }
                let to = join(folder, &name);
                if *file == to {
                    continue;
                }
                if within(&to, file) || sources.iter().any(|source| within(folder, source)) {
                    return Err("A folder cannot be placed inside itself or another selected folder.".into());
                }
                safe_path(&root, &to, true)?;
                if lstat(&root.join(&to))?.is_some() || destinations.contains(&to) {
                    return Err(format!("“{name}” already exists in the destination. Nothing was moved."));
                }
                destinations.push(to.clone());
                moves.push((file.clone(), to));
            }
        }
        if matches!(request.kind, Kind::Mkdir | Kind::Create) {
            let Some(name) = &request.name else { return Err("Enter a folder name.".into()) };
            let to = join(folder, name);
            safe_path(&root, &to, true)?;
            if lstat(&root.join(&to))?.is_some() {
                return Err("An item with that name already exists.".into());
            }
            destinations.push(to);
        }
        if moves.is_empty() && matches!(request.kind, Kind::Move | Kind::Copy) {
            return Ok(self.outcome(Vec::new(), Vec::new(), sources, Vec::new()));
        }
        let mut roots = selection_roots(&[sources.clone(), destinations.clone()].concat());
        let mut before = self.capture(&roots, true)?;
        let mut after = before.clone();
        match request.kind {
            Kind::Delete => after.retain(|file, _| !sources.iter().any(|source| within(file, source))),
            Kind::Move => after.retain(|file, _| !moves.iter().any(|(from, _)| within(file, from))),
            _ => {}
        }
        let mut path_map: HashMap<String, String> = HashMap::new();
        if matches!(request.kind, Kind::Move | Kind::Copy) {
            for (file, item) in &before {
                if moves.iter().any(|(from, _)| within(file, from)) {
                    let to = remap_path(file, &moves);
                    after.insert(to.clone(), item.clone());
                    path_map.insert(file.clone(), to);
                }
            }
        }
        match request.kind {
            Kind::Mkdir => {
                after.insert(destinations[0].clone(), Item::Directory);
            }
            Kind::Create => {
                let text = if is_markdown(&destinations[0]) {
                    crate::settings::new_note_text(&root, chrono::Local::now().date_naive())
                } else {
                    String::new()
                };
                after.insert(destinations[0].clone(), self.content(&text)?);
            }
            _ => {}
        }
        if !moves.is_empty() {
            // Hidden files move with their folders but are never link
            // targets; only visible ones enter the link map.
            let visible: HashMap<String, String> =
                path_map.iter().filter(|(file, _)| !file.split('/').any(crate::paths::hidden)).map(|(a, b)| (a.clone(), b.clone())).collect();
            let source = self.link_source.as_ref().and_then(|source| source(&visible)).unwrap_or_else(|| scan_source(&root, &visible));
            let read = |note: &str| read_note(&root, note);
            for rewrite in plan_rewrites(&root, &source, &read, &visible, request.kind == Kind::Copy, Rebase::Moved)? {
                if !before.contains_key(&rewrite.note) {
                    let captured = self.capture(std::slice::from_ref(&rewrite.note), true)?;
                    for (file, item) in captured {
                        after.insert(file.clone(), item.clone());
                        before.insert(file, item);
                    }
                    roots.push(rewrite.note.clone());
                }
                // A note that changed between planning and capturing keeps
                // that change: the link rewrite merges into its text by the
                // text CRDT's rule (`text_crdt::merge3`, or the app's merge,
                // by record for structured notes). Text that differs from
                // what was captured is still a conflict.
                let mut rewritten = rewrite.after;
                if before.get(&rewrite.note) != Some(&Item::File(hash_bytes(rewrite.before.as_bytes()))) {
                    let current = read_note(&root, &rewrite.note).filter(|text| before.get(&rewrite.note) == Some(&Item::File(hash_bytes(text.as_bytes()))));
                    let Some(current) = current else { return Err(CONFLICT.into()) };
                    rewritten = match &self.merge {
                        Some(merge) => merge(&rewrite.before, &rewritten, &current),
                        None => text_crdt::merge3(&rewrite.before, &rewritten, &current),
                    };
                }
                after.insert(rewrite.destination, self.content(&rewritten)?);
            }
            if request.kind == Kind::Move {
                let config = guarded_path(&root, SETTINGS_FILE)?;
                let old = match std::fs::read_to_string(&config) {
                    Ok(text) => Some(text),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error.to_string()),
                };
                if let Some(next) = remap_settings(&root, old.as_deref(), &moves)? {
                    let captured = self.capture(&[SETTINGS_FILE.to_owned()], true)?;
                    before.extend(captured);
                    roots.push(SETTINGS_FILE.to_owned());
                    // A moved default creates the settings note (and its folder).
                    if lstat(&root.join(".second-brain"))?.is_none() {
                        roots.push(".second-brain".to_owned());
                        after.insert(".second-brain".to_owned(), Item::Directory);
                    }
                    after.insert(SETTINGS_FILE.to_owned(), self.content(&next)?);
                }
            }
        }
        let count = |n: usize| if n == 1 { base_name(&sources[0]).to_owned() } else { format!("{n} items") };
        let label = match request.kind {
            Kind::Create => "Create note".to_owned(),
            Kind::Mkdir => "Create folder".to_owned(),
            Kind::Move if request.name.is_some() => format!("Rename {}", count(sources.len())),
            Kind::Move => format!("Move {}", count(sources.len())),
            Kind::Copy => format!("Copy {}", count(sources.len())),
            Kind::Delete => format!("Delete {}", count(sources.len())),
        };
        self.serial += 1;
        let tx = Transaction {
            id: format!("{}-{}-{}", std::process::id(), chrono::Local::now().timestamp_millis(), self.serial),
            sources: sources.clone(),
            label,
            roots: selection_roots(&roots),
            before,
            after,
            moves: if request.kind == Kind::Move { moves.clone() } else { Vec::new() },
            selected: destinations.clone(),
        };
        // The recovery plan is on disk before any original changes.
        std::fs::write(self.journal.join(format!("{}.json", tx.id)), plan_json(&tx)).map_err(io)?;
        let trash_roots = if request.kind == Kind::Delete { sources.clone() } else { Vec::new() };
        self.transition(&tx.roots, &tx.before, &tx.after, &trash_roots)?;
        let moved = tx.moves.clone();
        let written = tx.before.keys().chain(tx.after.keys()).cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        self.undo_stack.push(tx);
        self.redo_stack.clear();
        if self.undo_stack.len() > HISTORY {
            self.undo_stack.drain(..self.undo_stack.len() - HISTORY);
        }
        self.prune();
        let removed = if request.kind == Kind::Delete { sources } else { Vec::new() };
        Ok(self.outcome(moved, removed, destinations, written))
    }

    /// Drops journal files neither direction of the kept history needs.
    fn prune(&self) {
        if self.recovery_required {
            return;
        }
        let mut keep = std::collections::HashSet::new();
        for tx in self.undo_stack.iter().chain(&self.redo_stack) {
            keep.insert(format!("{}.json", tx.id));
            for item in tx.before.values().chain(tx.after.values()) {
                if let Item::File(hash) = item {
                    keep.insert(hash.clone());
                }
            }
        }
        let Ok(names) = std::fs::read_dir(&self.journal) else { return };
        for entry in names.flatten() {
            if !keep.contains(&*entry.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn plan_json(tx: &Transaction) -> String {
    let manifest = |m: &Manifest| {
        serde_json::Value::Object(
            m.iter()
                .map(|(path, item)| {
                    let value = match item {
                        Item::Directory => serde_json::json!({ "kind": "directory" }),
                        Item::File(hash) => serde_json::json!({ "kind": "file", "hash": hash }),
                    };
                    (path.clone(), value)
                })
                .collect(),
        )
    };
    serde_json::json!({
        "id": tx.id,
        "label": tx.label,
        "sources": tx.sources,
        "roots": tx.roots,
        "before": manifest(&tx.before),
        "after": manifest(&tx.after),
        "moves": tx.moves.iter().map(|(from, to)| serde_json::json!({ "from": from, "to": to })).collect::<Vec<_>>(),
        "selected": tx.selected,
    })
    .to_string()
}
