//! One text CRDT per open file, shared by everything that edits it
//! (docs/note-merging.md, Native app): Zed's shape, one buffer entity per
//! file, built on `text_crdt` (Tessera's CRDT, not Zed's code).
//!
//! A [`TextFile`] holds the file's [`text_crdt::FileText`]: a disk replica
//! (what the file holds) and a draft replica (what the views show). Note
//! panes and code documents on a file hold the same entity, found by path
//! here:
//!
//! - **Typing** goes in as the editor's exact edits ([`TextFile::edit_steps`]);
//!   editors that only give a new text are diffed ([`TextFile::edit_text`]).
//! - **A change on disk** merges into the draft ([`TextFile::ingest`]):
//!   unsaved edits stay where they were typed, and where both sides changed
//!   the same words both sides' text is kept. There is no conflict state.
//! - **Structured notes** (drawings, artboards, libraries) and Jupyter
//!   notebooks (by cell, `notebook::NotebookFormat`) take a disk
//!   change by record instead ([`text_crdt::records`]): shapes and items by
//!   id, the header's bounds recomputed. A disk text their format can't
//!   read is set aside in the support folder's `Set aside` folder, logged,
//!   and the draft kept.
//! - **Undo** in an editor undoes its own ops through the CRDT
//!   ([`TextFile::edit_steps`]): the editors' history steps name the ops
//!   their edits made, and undoing a step flips them, so characters keep
//!   their identity.
//! - **Saving** hands the written ops to the disk replica ([`TextFile::saved`]).
//! - **Writers inside the app** that read a file, change it and write it
//!   back ([`write_merged`]) merge into the open draft, or into the file's
//!   newer text, instead of overwriting either.
//!
//! Every change but a holder's own reaches the other holders as
//! [`TextFileChanged`], whose patches they apply outside their undo history
//! (keeping carets), and save as they save typing.

use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use text_crdt::{Change, Edit, FileText, Patch};

/// One editor transaction for [`TextFile::edit_steps`]: its exact edits
/// (byte offsets in the text before it) and where it stands in the
/// editor's undo history.
#[derive(Clone, Debug)]
pub struct StepEdit {
    pub edits: Vec<Edit>,
    pub step: editor_core::HistoryStep,
}

impl StepEdit {
    /// Edits outside any undo history (a writer, a check).
    pub fn plain(edits: Vec<Edit>) -> StepEdit {
        StepEdit { edits, step: editor_core::HistoryStep::None }
    }
}

pub struct TextFile {
    path: PathBuf,
    file: FileText,
}

/// The draft changed: `from` is the holder that made the change (it has
/// it already), `None` a disk change or a writer. `patches` apply in order.
pub struct TextFileChanged {
    pub from: Option<EntityId>,
    pub patches: Vec<Patch>,
}

impl EventEmitter<TextFileChanged> for TextFile {}

/// The open files, by path (its folder canonicalized).
#[derive(Default)]
struct Registry(HashMap<PathBuf, WeakEntity<TextFile>>);

impl Global for Registry {}

/// The registry's key: the folder canonicalized (so `/tmp` and
/// `/private/tmp` agree), the name as given.
fn key(path: &Path) -> PathBuf {
    match (path.parent().and_then(|p| std::fs::canonicalize(p).ok()), path.file_name()) {
        (Some(folder), Some(name)) => folder.join(name),
        _ => path.to_path_buf(),
    }
}

impl TextFile {
    /// The file's shared text, created from `text` (its text on disk, LF)
    /// when nothing has it open. An open one takes `text` as a disk change.
    pub fn open(path: &Path, text: &str, cx: &mut App) -> Entity<TextFile> {
        let key = key(path);
        if let Some(file) = Self::find_key(&key, cx) {
            file.update(cx, |file, cx| file.ingest(text, None, cx));
            return file;
        }
        let site = text_crdt::new_site();
        let file = cx.new(|_| TextFile { path: key.clone(), file: FileText::new(site, text) });
        cx.default_global::<Registry>().0.insert(key, file.downgrade());
        file
    }

    /// The open file at `path`, if anything holds it.
    pub fn find(path: &Path, cx: &App) -> Option<Entity<TextFile>> {
        Self::find_key(&key(path), cx)
    }

    fn find_key(key: &Path, cx: &App) -> Option<Entity<TextFile>> {
        cx.try_global::<Registry>()?.0.get(key)?.upgrade()
    }

    /// The file moved (a rename, or Files moved it): its text follows.
    pub fn moved(from: &Path, to: &Path, cx: &mut App) {
        let (from, to) = (key(from), key(to));
        let Some(registry) = cx.try_global::<Registry>() else { return };
        let Some(file) = registry.0.get(&from).and_then(WeakEntity::upgrade) else { return };
        let registry = cx.global_mut::<Registry>();
        registry.0.remove(&from);
        registry.0.retain(|_, file| file.upgrade().is_some());
        registry.0.insert(to.clone(), file.downgrade());
        file.update(cx, |file, _| file.path = to);
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The draft's text (LF).
    pub fn text(&self) -> &str {
        self.file.text()
    }

    /// The file's text as last read or written (LF).
    pub fn disk_text(&self) -> &str {
        self.file.disk_text()
    }

    pub fn crdt(&self) -> &FileText {
        &self.file
    }

    /// A new text for the draft from an editor (or a writer) that only gives
    /// its result: diffed, then made as edits.
    pub fn edit_text(&mut self, text: &str, from: Option<EntityId>, cx: &mut Context<Self>) {
        let Change { patches, .. } = self.file.edit_text(text);
        self.changed(&patches, from, cx);
    }

    /// Transactions from an editor, each with its undo history step:
    /// recorded edits remember their ops, and an undo or redo flips the ops
    /// of the steps it names (the CRDT's own undo) rather than making new
    /// ones. A step the text doesn't know (made before it was shared, or
    /// the replicas started afresh) is made as new edits, as before.
    pub fn edit_steps(&mut self, groups: Vec<StepEdit>, from: EntityId, cx: &mut Context<Self>) {
        use editor_core::HistoryStep;
        let mut patches = Vec::new();
        for StepEdit { edits, step } in groups {
            let flip = match &step {
                HistoryStep::Undo(steps) => Some((steps, true)),
                HistoryStep::Redo(steps) => Some((steps, false)),
                _ => None,
            };
            let change = match (&step, flip) {
                (HistoryStep::Recorded(serial), _) => self.file.edit_step(&edits, *serial),
                (_, Some((steps, undo))) => match self.file.undo_steps(steps, undo) {
                    Some(change) => change,
                    None => self.file.edit(&edits),
                },
                _ => self.file.edit(&edits),
            };
            patches.extend(change.patches);
        }
        self.changed(&patches, Some(from), cx);
    }

    /// The file now holds `disk` (LF): its changes merge with the draft's
    /// unsaved edits. `from` is the holder that read it. Returns the draft's
    /// patches, in order. A structured note merges by record.
    pub fn ingest(&mut self, disk: &str, from: Option<EntityId>, cx: &mut Context<Self>) -> Vec<Patch> {
        // Notebooks merge by cell (`notebook::NotebookFormat`, registered
        // by the Code applet as `.ipynb`).
        let format: Option<&dyn text_crdt::RecordFormat> = if self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ipynb")) {
            crate::note_applet::record_format(".ipynb")
        } else {
            (self.path.extension().is_some_and(|e| e == "md")).then(|| crate::note_applet::record_format_of(self.file.text())).flatten()
        };
        let Change { patches, .. } = match format {
            Some(format) => {
                let ingested = self.file.ingest_structured(disk, format);
                if let Some(text) = ingested.set_aside {
                    set_aside(&self.path, &text);
                }
                ingested.change
            }
            None => self.file.ingest(disk),
        };
        self.changed(&patches, from, cx);
        patches
    }

    /// Where saving starts (see [`Self::saved`]).
    pub fn mark(&self) -> usize {
        self.file.mark()
    }

    /// The draft as of `mark` was written as `written` (LF).
    pub fn saved(&mut self, mark: usize, written: &str) {
        self.file.saved(mark, written);
    }

    /// Both texts set outright (a reload, keeping a version over a deleted
    /// file): the file holds `disk`, the draft `draft`.
    pub fn force(&mut self, disk: &str, draft: &str, from: Option<EntityId>, cx: &mut Context<Self>) -> Vec<Patch> {
        let patches = self.file.force(disk, draft);
        self.changed(&patches, from, cx);
        patches
    }

    fn changed(&mut self, patches: &[Patch], from: Option<EntityId>, cx: &mut Context<Self>) {
        if patches.is_empty() {
            return;
        }
        cx.emit(TextFileChanged { from, patches: patches.to_vec() });
        cx.notify();
    }
}

/// How [`write_merged`] wrote.
#[derive(Debug, PartialEq, Eq)]
pub enum Written {
    /// Into the open draft, which saves it as it saves typing.
    Draft,
    /// To the file.
    File,
}

/// Writes `text` to `path` for a writer that read `base` from it (or from
/// its open draft) and changed it: the change merges with whatever changed
/// since, by the text CRDT's rule, so neither side is lost.
///
/// - Open in the app: into the draft, merged with edits typed since; the
///   views take it at once and save it.
/// - Otherwise the file: if it changed since `base` was read, the writer's
///   change merges into its new text.
///
/// `base: None` writes a new file whole, or merges into an open draft as a
/// replacement of it.
pub fn write_merged(path: &Path, base: Option<&str>, text: &str, cx: &mut App) -> Result<Written, String> {
    if let Some(file) = TextFile::find(path, cx) {
        file.update(cx, |file, cx| {
            let draft = file.text().to_owned();
            let merged = match base {
                Some(base) => crate::note_applet::merge3(base, text, &draft),
                None => text.to_owned(),
            };
            file.edit_text(&merged, None, cx);
        });
        return Ok(Written::Draft);
    }
    write_file_merged(path, base, text)?;
    Ok(Written::File)
}

/// [`write_merged`]'s file half, for writers off the UI thread (a file
/// open in the app is reached through its draft only from the UI thread).
pub fn write_file_merged(path: &Path, base: Option<&str>, text: &str) -> Result<String, String> {
    let merged = match (base, std::fs::read_to_string(path)) {
        (Some(base), Ok(current)) if current != base => {
            let lf = |s: &str| s.replace("\r\n", "\n");
            let merged = crate::note_applet::merge3(&lf(base), &lf(text), &lf(&current));
            if current.contains("\r\n") { merged.replace('\n', "\r\n") } else { merged }
        }
        _ => text.to_owned(),
    };
    std::fs::write(path, &merged).map_err(|e| e.to_string())?;
    Ok(merged)
}

/// A structured note's text on disk that couldn't be read, so didn't merge
/// with the unsaved edits (which the next save writes over it): kept in the
/// support folder's `Set aside` folder, named by time and note, and logged,
/// so nothing is lost without a trace.
fn set_aside(path: &Path, text: &str) {
    let folder = crate::vaults::support_dir().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join("Set aside");
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "note.md".into());
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S%.3f");
    let target = folder.join(format!("{stamp} {name}"));
    match std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&target, text)) {
        Ok(()) => log::warn!(
            "note: {} changed on disk to data its applet can't read; kept the unsaved edits and set the disk's text aside in {}",
            path.display(),
            target.display()
        ),
        Err(error) => log::error!(
            "note: {} changed on disk to data its applet can't read; kept the unsaved edits, and couldn't set the disk's text aside ({error}):\n{text}",
            path.display()
        ),
    }
}

/// Where [`set_aside`] keeps texts, for verification runs.
pub fn set_aside_folder() -> PathBuf {
    crate::vaults::support_dir().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join("Set aside")
}
