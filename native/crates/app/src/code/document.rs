//! One open code file, shared by every Code pane showing it, as the
//! Electron code host keeps it (`electron/code/documents.ts`): its text, the
//! file's line endings and indentation, autosave (400 ms after typing
//! settles, at least every 2.5 s while it doesn't), disk changes, problems
//! and the language server's state, and its syntax colours, parsed and
//! highlighted off the UI thread.
//!
//! **The text is a CRDT** (`crate::text_files`, docs/note-merging.md): the
//! document holds the file's shared [`TextFile`], as note views of the same
//! file and the app's writers do. Edits go in exactly; a change on disk
//! merges with unsaved edits (no conflict, autosave carries on), and a save
//! that finds the file changed merges first, then writes. Only a file whose
//! new text can't be read (not UTF-8, too large) stops saving, with the
//! banner ([`CodeDocument::unreadable`]).
//!
//! Each pane has its own editor state (selections, undo); an edit in one
//! reaches the others as [`DocumentEvent::Changed`] and goes into their
//! text outside their undo history, as two views of a note share a draft.
//!
//! **Plain mode** ([`Mode::Plain`]): the file, autosave and disk changes,
//! but no language server and no syntax colours, while only plain editors
//! (`CodeEditor::plain`, a Learn code question's) have it open. A Code pane
//! opening the same file gets this document, which then starts its server
//! and colours ([`CodeDocument::make_full`]); its plain editors keep showing
//! neither. Every editor on a file shares one document, so an edit in any
//! of them is in all of them at once.

use super::service;
use crate::text_files::{TextFile, TextFileChanged};
use code_lsp::{Bias, Patch, ServerState, Status};
use code_model::{CodeLanguage, IndentConfig};
use code_syntax::{Syntax, Token};
use gpui_kit::*;
use ropey::Rope;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// `autosaveDelay` and `autosaveMaxWait`.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(400);
const AUTOSAVE_MAX_WAIT: Duration = Duration::from_millis(2500);
/// How often the file is checked for changes from outside.
const WATCH: Duration = Duration::from_millis(1000);
/// `maxCodeFileBytes`.
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Changes kept for carrying answers and colours computed for older text.
const LOG_LIMIT: usize = 256;
/// Text highlighted beyond what's asked, so small scrolls need no new round.
const MARGIN: usize = 16_000;

/// A problem, in offsets valid now.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub start: usize,
    pub end: usize,
    pub severity: code_lsp::Severity,
    pub message: String,
    pub source: Option<String>,
}

/// What a document runs beside its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The Code applet's: a language server and syntax colours.
    #[default]
    Full,
    /// Text only: no language server, no colours (until a Code pane opens it).
    Plain,
}

pub enum DocumentEvent {
    /// The text changed: `from` is the editor that made the edit (the
    /// others apply `patches`); `None` is a reload from disk.
    Changed { patches: Vec<Patch>, from: Option<EntityId> },
    /// Saved state, an unreadable file, problems or the server changed.
    Status,
    /// New colours.
    Highlighted,
}

impl EventEmitter<DocumentEvent> for CodeDocument {}

/// The syntax tree, worked on by background tasks, one at a time. Only
/// those tasks lock it: a parse can take seconds (error recovery in a 5 MB
/// file), and the UI thread must never wait for one.
struct SyntaxJob {
    syntax: Syntax,
}

/// The colours last computed: for `version`, over `range`.
#[derive(Default)]
struct Colors {
    version: u64,
    range: std::ops::Range<usize>,
    tokens: Vec<Token>,
    running: bool,
    /// A newer range or version was asked for while one ran.
    wanted: Option<std::ops::Range<usize>>,
}

pub struct CodeDocument {
    pub vault: PathBuf,
    /// Vault-relative.
    pub path: String,
    pub absolute: PathBuf,
    pub language: &'static CodeLanguage,
    pub indent: IndentConfig,
    pub mode: Mode,
    crlf: bool,
    text: Rope,
    version: u64,
    /// The text last read from or written to disk (with `\n` endings).
    disk: Rope,
    disk_stamp: Option<(SystemTime, u64)>,
    pub dirty: bool,
    /// Why the file's new text on disk can't be read (not UTF-8, too
    /// large): saving stops, and the banner offers to write this version
    /// over it. Every readable change merges instead.
    pub unreadable: Option<String>,
    /// The file's text CRDT, shared with note views and the app's writers.
    shared: Entity<TextFile>,
    _shared: Subscription,
    pub error: Option<String>,
    first_unsaved: Option<Instant>,
    save_task: Option<Task<()>>,
    pub problems: Vec<Problem>,
    pub server: ServerState,
    /// `(version, patches)` for each change, newest last.
    log: VecDeque<(u64, Vec<Patch>)>,
    syntax: Option<Arc<Mutex<SyntaxJob>>>,
    /// What has happened to the text since the last parse was asked for;
    /// handed to the next background task.
    syntax_edits: Vec<code_syntax::InputEdit>,
    colors: Colors,
    languages: Option<code_lsp::LanguageServers>,
    _watch: Task<()>,
    /// The vault index's change events, for a file it catalogues.
    _changes: Option<Subscription>,
}

/// Reads a vault file for the Code applet, or says why it can't be opened
/// (outside the vault, a link, too large, not text).
pub fn read(vault: &Path, relative: &str) -> Result<(PathBuf, String), String> {
    let absolute = code_model::safe_path(vault, relative, false).map_err(|e| e.message)?;
    let meta = std::fs::metadata(&absolute).map_err(|e| e.to_string())?;
    if meta.len() > MAX_BYTES {
        return Err("This file is larger than the 5 MB editor limit.".into());
    }
    let bytes = std::fs::read(&absolute).map_err(|e| e.to_string())?;
    let raw = String::from_utf8(bytes).map_err(|_| "This file isn't UTF-8 text.".to_owned())?;
    Ok((absolute, raw))
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Rope edits for sequential patches.
fn apply_patches(rope: &mut Rope, patches: &[Patch]) {
    for patch in patches {
        let len = rope.len_bytes();
        let (start, end) = (patch.start.min(len), patch.end.min(len));
        let (from, to) = (rope.byte_to_char(start), rope.byte_to_char(end.max(start)));
        rope.remove(from..to);
        rope.insert(from, &patch.text);
    }
}

impl CodeDocument {
    /// A vault file read with [`read`].
    pub fn new(vault: PathBuf, path: String, absolute: PathBuf, raw: String, cx: &mut Context<Self>) -> CodeDocument {
        Self::with_mode(vault, path, absolute, raw, Mode::Full, cx)
    }

    /// A vault file read with [`read`], with the services `mode` asks for.
    pub fn with_mode(vault: PathBuf, path: String, absolute: PathBuf, raw: String, mode: Mode, cx: &mut Context<Self>) -> CodeDocument {
        let crlf = raw.contains("\r\n");
        let disk_text = editor_core::normalize_line_breaks(&raw).into_owned();
        let language = code_model::language_of(&path).unwrap_or_else(|| code_model::language("plaintext"));
        // A note view or a writer may hold the file already, with unsaved
        // edits: the document starts from that draft, the disk merged in.
        let shared = TextFile::open(&absolute, &disk_text, cx);
        let text = shared.read(cx).text().to_owned();
        let subscription = cx.subscribe(&shared, |this: &mut Self, _, event: &TextFileChanged, cx| this.shared_changed(event, cx));
        let disk = Rope::from_str(&disk_text);
        let rope = Rope::from_str(&text);
        // The language still sets the indentation (and comment toggling).
        let indent = code_model::detect_indent(&rope, language.indent);
        let plain = mode == Mode::Plain;
        let languages = if plain { None } else { service::languages(&vault, cx) };
        if let Some(languages) = &languages {
            languages.open(&path, &absolute, language.id, rope.clone());
        }
        let server = languages.as_ref().map(|l| l.state(&path)).unwrap_or(ServerState { language_id: language.id.into(), server: None, status: Status::None, message: None });
        let syntax = if plain { None } else { Syntax::new(language.id).map(|syntax| Arc::new(Mutex::new(SyntaxJob { syntax }))) };
        // A visible vault file is in the vault index's catalog, whose change
        // events say when it changed on disk; anything else is looked at
        // every second. (Until October 18, 2026 every file was.)
        let indexed = vault_index::catalog::visible(&path);
        let changes = indexed.then(|| {
            let service = crate::index::IndexService::of(&vault, cx);
            cx.subscribe(&service, |this: &mut Self, _, change: &Arc<vault_index::Change>, cx| {
                if change.entries.iter().any(|p| *p == this.path) {
                    this.check_disk(cx);
                }
            })
        });
        let watch = if indexed {
            Task::ready(())
        } else {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(WATCH).await;
                    if this.update(cx, |this, cx| this.check_disk(cx)).is_err() {
                        break;
                    }
                }
            })
        };
        CodeDocument {
            disk_stamp: stamp(&absolute),
            vault,
            path,
            absolute,
            language,
            indent,
            mode,
            crlf,
            dirty: rope != disk,
            disk,
            text: rope,
            version: 1,
            unreadable: None,
            shared,
            _shared: subscription,
            error: None,
            first_unsaved: None,
            save_task: None,
            problems: Vec::new(),
            server,
            log: VecDeque::new(),
            syntax,
            syntax_edits: Vec::new(),
            colors: Colors::default(),
            languages,
            _watch: watch,
            _changes: changes,
        }
    }

    pub fn text(&self) -> &Rope {
        &self.text
    }

    /// A plain document opened by a Code pane: its language server (told
    /// the text at its current version, so answers' versions stay this
    /// document's) and syntax colours start.
    pub fn make_full(&mut self, cx: &mut Context<Self>) {
        if self.mode == Mode::Full {
            return;
        }
        self.mode = Mode::Full;
        self.languages = service::languages(&self.vault, cx);
        if let Some(languages) = &self.languages {
            languages.open_at(&self.path, &self.absolute, self.language.id, self.text.clone(), self.version);
            self.server = languages.state(&self.path);
        }
        self.syntax = Syntax::new(self.language.id).map(|syntax| Arc::new(Mutex::new(SyntaxJob { syntax })));
        self.syntax_edits.clear();
        self.colors = Colors::default();
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Applies an editor's edits (each in the coordinates the ones before it
    /// left): the shared text, the language server, the colours, the
    /// problems, autosave and the other editors follow. `step` is the same
    /// transaction as the shared text takes it: its edits in the text
    /// before it, and its undo history step, so an undo flips the ops it
    /// takes back (the CRDT's own undo). Where that flip comes out
    /// differently from the editor's own undo (another pane typed inside
    /// the text it takes back), every editor is brought to the CRDT's text,
    /// outside its undo history.
    pub fn apply(&mut self, patches: Vec<Patch>, step: crate::text_files::StepEdit, from: Option<EntityId>, cx: &mut Context<Self>) {
        if patches.is_empty() {
            return;
        }
        let undoing = matches!(step.step, editor_core::HistoryStep::Undo(_) | editor_core::HistoryStep::Redo(_));
        let id = cx.entity_id();
        self.shared.update(cx, |file, cx| file.edit_steps(vec![step], id, cx));
        self.follow(patches, from, cx);
        if undoing {
            let shown = self.text.to_string();
            let shared = self.shared.read(cx).text().to_owned();
            if shown != shared {
                let mut patches = Vec::new();
                let mut shift: isize = 0;
                for edit in text_crdt::diff_text(&shown, &shared, Default::default()) {
                    let start = (edit.start as isize + shift) as usize;
                    patches.push(Patch { start, end: start + (edit.end - edit.start), text: edit.text.clone() });
                    shift += edit.text.len() as isize - (edit.end - edit.start) as isize;
                }
                self.follow(patches, None, cx);
            }
        }
    }

    /// A note view's typing on the same file, or a writer's change to the
    /// draft: the document and its editors take it (outside their undo
    /// history), and it saves as typing does.
    fn shared_changed(&mut self, event: &TextFileChanged, cx: &mut Context<Self>) {
        if event.from == Some(cx.entity_id()) {
            return;
        }
        self.follow(event.patches.iter().map(|p| Patch { start: p.start, end: p.end, text: p.text.clone() }).collect(), None, cx);
    }

    /// The text changed by `patches` (already in the shared text).
    fn follow(&mut self, patches: Vec<Patch>, from: Option<EntityId>, cx: &mut Context<Self>) {
        if patches.is_empty() {
            return;
        }
        // The tree learns each patch against the text it applied to.
        let mut edits = Vec::new();
        for patch in &patches {
            let before = self.text.clone();
            apply_patches(&mut self.text, std::slice::from_ref(patch));
            if self.syntax.is_some() {
                let len = before.len_bytes();
                let (start, end) = (patch.start.min(len), patch.end.min(len).max(patch.start.min(len)));
                edits.extend(code_syntax::edits(&before, &self.text, &[(start, end, start, start + patch.text.len())]));
            }
        }
        self.version += 1;
        self.syntax_edits.extend(edits);
        if let Some(languages) = &self.languages {
            languages.change(&self.path, &patches);
        }
        // Anchored inside: a problem doesn't grow when text is typed at its edges.
        for problem in &mut self.problems {
            let start = code_lsp::map_offset(problem.start, &patches, Bias::Right);
            problem.end = code_lsp::map_offset(problem.end, &patches, Bias::Left).max(start);
            problem.start = start;
        }
        self.log.push_back((self.version, patches.clone()));
        if self.log.len() > LOG_LIMIT {
            self.log.pop_front();
        }
        self.update_dirty(cx);
        if self.dirty {
            self.schedule_save(cx);
        }
        cx.emit(DocumentEvent::Changed { patches, from });
        cx.notify();
    }

    /// The patches since `version`, or `None` when the log no longer reaches
    /// back that far.
    pub fn since(&self, version: u64) -> Option<Vec<Patch>> {
        if version == self.version {
            return Some(Vec::new());
        }
        if version > self.version || self.log.front().is_none_or(|(first, _)| *first > version + 1) {
            return None;
        }
        Some(self.log.iter().filter(|(v, _)| *v > version).flat_map(|(_, patches)| patches.iter().cloned()).collect())
    }

    /// An offset valid at `version`, now.
    pub fn carry(&self, offset: usize, version: u64, bias: Bias) -> Option<usize> {
        let patches = self.since(version)?;
        Some(code_lsp::map_offset(offset, &patches, bias).min(self.text.len_bytes()))
    }

    fn update_dirty(&mut self, cx: &mut Context<Self>) {
        let dirty = self.text.len_bytes() != self.disk.len_bytes() || self.text != self.disk;
        if dirty == self.dirty {
            return;
        }
        self.dirty = dirty;
        if !dirty {
            self.save_task = None;
            self.first_unsaved = None;
        }
        cx.emit(DocumentEvent::Status);
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        if self.unreadable.is_some() {
            return;
        }
        let now = Instant::now();
        let first = *self.first_unsaved.get_or_insert(now);
        let wait = AUTOSAVE_DELAY.min((first + AUTOSAVE_MAX_WAIT).saturating_duration_since(now));
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                let _ = this.save(cx);
            });
        }));
    }

    /// Writes the file if it has unsaved edits. A change on disk since it
    /// was last read merges first, and the merged text is written.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.write(false, cx)
    }

    fn write(&mut self, overwrite: bool, cx: &mut Context<Self>) -> Result<(), String> {
        self.save_task = None;
        if (!self.dirty && !overwrite) || (self.unreadable.is_some() && !overwrite) {
            return Ok(());
        }
        if !overwrite {
            match read(&self.vault, &self.path) {
                Ok((_, raw)) => {
                    let current = editor_core::normalize_line_breaks(&raw).into_owned();
                    if Rope::from_str(&current) != self.disk {
                        self.merge_disk(&raw, cx);
                        if !self.dirty {
                            return Ok(());
                        }
                    }
                }
                // Deleted: saving brings it back.
                Err(_) if !self.absolute.exists() => {}
                Err(error) => {
                    self.set_unreadable(Some(error.clone()), cx);
                    return Err(error);
                }
            }
        }
        let text = self.text.to_string();
        let bytes = if self.crlf { text.replace('\n', "\r\n") } else { text.clone() };
        let mark = self.shared.read(cx).mark();
        if let Err(error) = write_atomic(&self.vault, &self.path, bytes.as_bytes()) {
            self.error = Some(error.clone());
            cx.emit(DocumentEvent::Status);
            cx.notify();
            return Err(error);
        }
        self.shared.update(cx, |file, _| file.saved(mark, &text));
        self.error = None;
        self.disk = Rope::from_str(&text);
        self.disk_stamp = stamp(&self.absolute);
        self.first_unsaved = None;
        self.set_unreadable(None, cx);
        self.update_dirty(cx);
        if let Some(languages) = &self.languages {
            languages.saved(&self.path);
        }
        cx.emit(DocumentEvent::Status);
        cx.notify();
        Ok(())
    }

    fn set_unreadable(&mut self, unreadable: Option<String>, cx: &mut Context<Self>) {
        if self.unreadable == unreadable {
            return;
        }
        if unreadable.is_some() {
            self.save_task = None;
        }
        self.unreadable = unreadable;
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// The banner's "Keep my edits": this version is written over the file
    /// whose text can't be read.
    pub fn overwrite(&mut self, cx: &mut Context<Self>) {
        let _ = self.write(true, cx);
    }

    /// The file changed outside: its text merges with any unsaved edits
    /// (a clean document simply takes it), and a merged draft that still
    /// differs saves as typing does.
    fn check_disk(&mut self, cx: &mut Context<Self>) {
        let now = stamp(&self.absolute);
        if now.is_none() || now == self.disk_stamp {
            return;
        }
        self.disk_stamp = now;
        match read(&self.vault, &self.path) {
            Ok((_, raw)) => self.merge_disk(&raw, cx),
            // Deleted: kept as it is; saving brings it back.
            Err(_) if !self.absolute.exists() => {}
            Err(error) => self.set_unreadable(Some(error), cx),
        }
    }

    /// The file holds `raw`: it merges into the draft in the shared text,
    /// and the document and its editors take the result.
    fn merge_disk(&mut self, raw: &str, cx: &mut Context<Self>) {
        let text = editor_core::normalize_line_breaks(raw).into_owned();
        self.crlf = raw.contains("\r\n");
        self.disk_stamp = stamp(&self.absolute);
        let rope = Rope::from_str(&text);
        let id = cx.entity_id();
        let patches = self.shared.update(cx, |file, cx| file.ingest(&text, Some(id), cx));
        self.disk = rope;
        self.set_unreadable(None, cx);
        if patches.is_empty() {
            self.update_dirty(cx);
            return;
        }
        self.follow(patches.into_iter().map(|p| Patch { start: p.start, end: p.end, text: p.text }).collect(), None, cx);
    }

    /// Saves pending edits now (before closing, file operations, quitting).
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.dirty && self.unreadable.is_none() { self.save(cx) } else { Ok(()) }
    }

    // Problems and the server.

    /// New problems from the server, in offsets valid at `version`.
    pub fn set_problems(&mut self, version: u64, diagnostics: Vec<code_lsp::Diagnostic>, cx: &mut Context<Self>) {
        let Some(patches) = self.since(version) else { return };
        let length = self.text.len_bytes();
        self.problems = diagnostics
            .into_iter()
            .map(|d| {
                let start = code_lsp::map_offset(d.start, &patches, Bias::Right).min(length);
                let end = code_lsp::map_offset(d.end, &patches, Bias::Left).min(length).max(start);
                Problem { start, end, severity: d.severity, message: d.message, source: d.source }
            })
            .collect();
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    pub fn set_server(&mut self, state: ServerState, cx: &mut Context<Self>) {
        if self.server != state {
            self.server = state;
            cx.emit(DocumentEvent::Status);
            cx.notify();
        }
    }

    pub fn languages(&self) -> Option<&code_lsp::LanguageServers> {
        self.languages.as_ref()
    }

    pub fn errors(&self) -> usize {
        self.problems.iter().filter(|p| p.severity == code_lsp::Severity::Error).count()
    }

    pub fn warnings(&self) -> usize {
        self.problems.iter().filter(|p| p.severity == code_lsp::Severity::Warning).count()
    }

    // Colours.

    /// The colours over `start..end` of the text as it is now: the last
    /// ones computed, carried through the edits since, while newer ones are
    /// worked out in the background.
    pub fn tokens(&mut self, start: usize, end: usize, cx: &mut Context<Self>) -> Vec<Token> {
        if self.syntax.is_none() {
            return Vec::new();
        }
        let covered = self.colors.version == self.version && self.colors.range.start <= start && end <= self.colors.range.end;
        if !covered {
            self.request(start.saturating_sub(MARGIN)..end + MARGIN, cx);
        }
        let Some(patches) = self.since(self.colors.version) else { return Vec::new() };
        let mut tokens = Vec::new();
        for token in &self.colors.tokens {
            let (from, to) = if patches.is_empty() {
                (token.start, token.end)
            } else {
                (code_lsp::map_offset(token.start, &patches, Bias::Right), code_lsp::map_offset(token.end, &patches, Bias::Left))
            };
            if to > from && to > start && from < end {
                tokens.push(Token { start: from, end: to, style: token.style });
            }
        }
        tokens
    }

    /// Parses (incrementally) and highlights `range` on a background thread.
    fn request(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        if self.colors.running {
            self.colors.wanted = Some(range);
            return;
        }
        let Some(job) = self.syntax.clone() else { return };
        self.colors.running = true;
        let (text, version, edits) = (self.text.clone(), self.version, std::mem::take(&mut self.syntax_edits));
        let task = cx.background_spawn(async move {
            let mut job = job.lock().unwrap();
            for edit in &edits {
                job.syntax.edit(edit);
            }
            if job.syntax.is_stale() {
                job.syntax.parse(&text);
            }
            let range = range.start.min(text.len_bytes())..range.end.min(text.len_bytes());
            let tokens = job.syntax.highlight(&text, range.clone());
            (version, range, tokens)
        });
        cx.spawn(async move |this, cx| {
            let (version, range, tokens) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.colors.running = false;
                this.colors.version = version;
                this.colors.range = range;
                this.colors.tokens = tokens;
                if let Some(wanted) = this.colors.wanted.take() {
                    this.request(wanted, cx);
                } else if this.version != version {
                    let range = this.colors.range.clone();
                    this.request(range, cx);
                }
                cx.emit(DocumentEvent::Highlighted);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Drop for CodeDocument {
    fn drop(&mut self) {
        if let Some(languages) = &self.languages {
            languages.close(&self.path);
        }
    }
}

/// Writes through a temporary file and a rename, keeping the file's
/// permissions (`writeText`): a crash never leaves half a file.
fn write_atomic(vault: &Path, relative: &str, bytes: &[u8]) -> Result<(), String> {
    let absolute = code_model::safe_path(vault, relative, true).map_err(|e| e.message)?;
    let folder = absolute.parent().ok_or("No folder")?;
    let mut random = [0u8; 8];
    let _ = getrandom::fill(&mut random);
    let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let temporary = folder.join(format!(".second-brain-{name}.tmp"));
    let result = (|| -> std::io::Result<()> {
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_data()?;
        if let Ok(meta) = std::fs::metadata(&absolute) {
            std::fs::set_permissions(&temporary, meta.permissions())?;
        }
        std::fs::rename(&temporary, &absolute)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|e| e.to_string())
}
