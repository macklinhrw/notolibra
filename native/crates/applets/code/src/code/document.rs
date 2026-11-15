//! One open code file, shared by every Code pane showing it, as the
//! Electron code host keeps it (`electron/code/documents.ts`): its text, the
//! file's line endings and indentation, saving, disk changes, problems
//! and the language server's state, and its syntax colours, parsed and
//! highlighted off the UI thread.
//!
//! **Saving is manual in the Code applet**, as in VS Code: ⌘S writes the
//! file; the tab's dot and the status bar's "Unsaved" show edits not yet
//! written, and closing a tab or quitting asks. Only plain documents
//! (below, a Learn code question's) autosave (400 ms after typing
//! settles, at least every 2.5 s while it doesn't).
//!
//! **The text is a CRDT** (`crate::text_files`, docs/note-merging.md): the
//! document holds the file's shared [`TextFile`], as note views of the same
//! file and the app's writers do. Edits go in exactly; a change on disk
//! merges with unsaved edits (no conflict), and a save
//! that finds the file changed merges first, then writes. Only a file whose
//! new text can't be read (not UTF-8, too large) stops saving, with the
//! banner ([`CodeDocument::unreadable`]).
//!
//! Each pane has its own editor state (selections, undo); an edit in one
//! reaches the others as [`DocumentEvent::Changed`] and goes into their
//! text outside their undo history, as two views of a note share a draft.
//!
//! **Plain mode** ([`Mode::Plain`]): the file, autosave, disk changes and
//! syntax colours, but no language server, while only plain editors
//! (`CodeEditor::plain`, a Learn code question's) have it open. A Code pane
//! opening the same file gets this document, which then starts its server
//! ([`CodeDocument::make_full`]) unless that pane has language features off
//! (Learn's Open in Code); its plain editors keep showing none. Every editor on a file shares one document, so an edit in any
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

/// `autosaveDelay` and `autosaveMaxWait` (plain documents only).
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
/// How long after the last keystroke new problems at the word being typed
/// wait before they show (docs/research/typing-feedback.md, C1: the 0.5 s
/// idle of eglot and lsp-mode, inside TypeScript's 300–800 ms).
pub const SETTLE: Duration = Duration::from_millis(500);

/// New problems at the word being typed, held until typing settles: a
/// half-typed name isn't underlined while it's being written. Everything
/// else (problems elsewhere, fixed ones going away) shows at once.
#[derive(Default)]
struct Hold {
    problems: Vec<Problem>,
    /// The word being typed (whole lines if an edit spanned lines).
    span: Option<std::ops::Range<usize>>,
    last_edit: Option<Instant>,
    timer: Option<Task<()>>,
    /// The newest published version applied: an older one arriving late
    /// doesn't roll the problems back.
    version: u64,
}

fn is_ident(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

/// A problem, in offsets valid now.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub start: usize,
    pub end: usize,
    pub severity: code_lsp::Severity,
    pub message: String,
    pub source: Option<String>,
    /// Unused code: drawn faded.
    pub unnecessary: bool,
    /// Deprecated: drawn struck through.
    pub deprecated: bool,
}

/// A future the editor awaits on the UI thread.
pub type Answer<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T>>>;

/// Language features for a document whose text is part of a larger one
/// the language server sees (a notebook cell in its notebook's joined
/// Python): the bridge turns this document's offsets into the larger one's
/// and answers back into this document's (`super::notebook`).
pub trait LanguageBridge {
    /// Characters that open completion and signature help.
    fn triggers(&self) -> (Vec<String>, Vec<String>);
    /// Each request has the document's text and version now, so the larger
    /// document is up to date before the server is asked.
    fn hover(&self, text: &Rope, version: u64, offset: usize) -> Option<Answer<Option<code_lsp::HoverReply>>>;
    /// Items with edits in this document's offsets, valid at the version given.
    fn completion(
        &self,
        text: &Rope,
        version: u64,
        offset: usize,
        trigger: code_lsp::Trigger,
    ) -> Option<Answer<Option<code_lsp::Versioned<code_lsp::CompletionList>>>>;
    fn signature_help(&self, text: &Rope, version: u64, offset: usize) -> Option<Answer<Option<code_lsp::SignatureHelp>>>;
    /// A definition in a file; one inside the larger document the bridge
    /// shows itself (and answers `None`).
    fn definition(&self, text: &Rope, version: u64, offset: usize) -> Option<Answer<Option<code_lsp::Location>>>;
    /// A completion item's docs and detail, filled in on request.
    fn resolve_completion(&self, item: serde_json::Value) -> Option<Answer<Option<code_lsp::Resolved>>> {
        let _ = item;
        None
    }
    /// The id of the server answering (`ty`, `pyright`…), for its doc conventions.
    fn server(&self) -> Option<&'static str> {
        None
    }
}

/// What a document runs beside its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The Code applet's: a language server and syntax colours.
    #[default]
    Full,
    /// Text and colours, no language server (until a Code pane opens it).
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
    /// `None` for a document in memory ([`CodeDocument::memory`]): no file,
    /// no saving; its surface keeps the text.
    shared: Option<Entity<TextFile>>,
    _shared: Option<Subscription>,
    pub error: Option<String>,
    first_unsaved: Option<Instant>,
    /// Editors whose edits autosave even once a Code pane made the document
    /// full: Learn's plain editors, which have no ⌘S (`CodeEditor::plain`).
    autosaving: std::collections::HashSet<EntityId>,
    save_task: Option<Task<()>>,
    /// The problems shown (squiggles, gutter, scrollbar, counts).
    pub problems: Vec<Problem>,
    hold: Hold,
    pub server: ServerState,
    /// Whether a language server may run: false until a Code pane with
    /// language features opens the file (plain editors, and a Code tab
    /// opened from Learn, don't want one).
    wants_server: bool,
    /// `(version, patches)` for each change, newest last.
    log: VecDeque<(u64, Vec<Patch>)>,
    syntax: Option<Arc<Mutex<SyntaxJob>>>,
    /// What has happened to the text since the last parse was asked for;
    /// handed to the next background task.
    syntax_edits: Vec<code_syntax::InputEdit>,
    colors: Colors,
    languages: Option<code_lsp::LanguageServers>,
    /// Language features through a larger document ([`LanguageBridge`]).
    bridge: Option<std::rc::Rc<dyn LanguageBridge>>,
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
        let server = languages.as_ref().map(|l| l.state(&path)).unwrap_or(ServerState {
            language_id: language.id.into(),
            server: None,
            status: Status::None,
            message: None,
        });
        let syntax = Syntax::new(language.id).map(|syntax| Arc::new(Mutex::new(SyntaxJob { syntax })));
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
            shared: Some(shared),
            _shared: Some(subscription),
            error: None,
            first_unsaved: None,
            autosaving: Default::default(),
            save_task: None,
            problems: Vec::new(),
            hold: Hold::default(),
            server,
            wants_server: !plain,
            log: VecDeque::new(),
            syntax,
            syntax_edits: Vec::new(),
            colors: Colors::default(),
            languages,
            bridge: None,
            _watch: watch,
            _changes: changes,
        }
    }

    /// A document in memory, for a surface that keeps the text itself (a
    /// notebook cell, code in chat): `name` gives the language by its
    /// extension (`cell.py`) and names it to a language server. No file,
    /// no saving, no disk changes; [`DocumentEvent::Changed`] tells the
    /// surface each edit, and [`CodeDocument::set_text`] replaces the text.
    pub fn memory(name: &str, text: &str, cx: &mut Context<Self>) -> CodeDocument {
        let language = code_model::language_of(name).unwrap_or_else(|| code_model::language("plaintext"));
        let text = editor_core::normalize_line_breaks(text).into_owned();
        let rope = Rope::from_str(&text);
        let indent = code_model::detect_indent(&rope, language.indent);
        let syntax = Syntax::new(language.id).map(|syntax| Arc::new(Mutex::new(SyntaxJob { syntax })));
        let _ = cx;
        CodeDocument {
            disk_stamp: None,
            vault: PathBuf::new(),
            path: name.to_owned(),
            absolute: PathBuf::new(),
            language,
            indent,
            mode: Mode::Full,
            crlf: false,
            dirty: false,
            disk: rope.clone(),
            text: rope,
            version: 1,
            unreadable: None,
            shared: None,
            _shared: None,
            error: None,
            first_unsaved: None,
            autosaving: Default::default(),
            save_task: None,
            problems: Vec::new(),
            hold: Hold::default(),
            server: ServerState { language_id: language.id.into(), server: None, status: Status::None, message: None },
            wants_server: true,
            log: VecDeque::new(),
            syntax,
            syntax_edits: Vec::new(),
            colors: Colors::default(),
            languages: None,
            bridge: None,
            _watch: Task::ready(()),
            _changes: None,
        }
    }

    /// Whether the text is a vault file's (else it's in memory).
    pub fn is_file(&self) -> bool {
        self.shared.is_some()
    }

    /// Replaces the text (a memory document's surface, when its own copy
    /// changed): only the changed span is edited, so carets stay put.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = editor_core::normalize_line_breaks(text);
        let shown = self.text.to_string();
        if shown == text {
            return;
        }
        let mut patches = Vec::new();
        let mut shift: isize = 0;
        for edit in text_crdt::diff_text(&shown, &text, Default::default()) {
            let start = (edit.start as isize + shift) as usize;
            patches.push(Patch { start, end: start + (edit.end - edit.start), text: edit.text.clone() });
            shift += edit.text.len() as isize - (edit.end - edit.start) as isize;
        }
        if let Some(file) = self.shared.clone() {
            let id = cx.entity_id();
            let whole = text.into_owned();
            file.update(cx, |file, cx| file.edit_text(&whole, Some(id), cx));
        }
        self.follow(patches, None, cx);
    }

    pub fn text(&self) -> &Rope {
        &self.text
    }

    /// A plain document opened by a Code pane: saving turns manual, and
    /// with `server` (a pane with language features) its language server
    /// starts, told the text at its current version so answers' versions
    /// stay this document's. A full document without a server gets one
    /// once a pane that wants it opens the file.
    pub fn make_full(&mut self, server: bool, cx: &mut Context<Self>) {
        if self.mode == Mode::Full && (!server || self.wants_server) {
            return;
        }
        if self.mode != Mode::Full {
            self.mode = Mode::Full;
            // Saving is manual from here on, except for edits from a plain editor (`autosaving`).
            self.save_task = None;
            self.first_unsaved = None;
        }
        if server {
            self.wants_server = true;
            self.attach_server(cx);
        }
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// The status bar's indentation menu: how new indentation is typed
    /// (every editor on the file follows). The text is unchanged.
    pub fn set_indent(&mut self, indent: IndentConfig, cx: &mut Context<Self>) {
        let indent = IndentConfig { tabs: indent.tabs, size: indent.size.clamp(1, 16) };
        if self.indent != indent {
            self.indent = indent;
            cx.emit(DocumentEvent::Status);
            cx.notify();
        }
    }

    /// The indentation the text itself uses (what opening it would pick).
    pub fn detected_indent(&self) -> IndentConfig {
        code_model::detect_indent(&self.text, self.language.indent)
    }

    /// A Code applet document's language server (on opening, or language
    /// servers turned back on), told the text at its current version.
    pub fn attach_server(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Full || !self.wants_server || self.languages.is_some() {
            return;
        }
        self.languages = service::languages(&self.vault, cx);
        if let Some(languages) = &self.languages {
            languages.open_at(&self.path, &self.absolute, self.language.id, self.text.clone(), self.version);
            self.server = languages.state(&self.path);
            cx.emit(DocumentEvent::Status);
            cx.notify();
        }
    }

    /// Language servers turned off: no completion, problems or server state.
    pub fn detach_server(&mut self, cx: &mut Context<Self>) {
        let Some(languages) = self.languages.take() else { return };
        languages.close(&self.path);
        self.problems.clear();
        self.hold = Hold::default();
        self.server = ServerState { language_id: self.language.id.into(), server: None, status: Status::None, message: None };
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// `editor`'s edits autosave whatever the mode (a Learn question's plain editor).
    pub fn autosave_edits_from(&mut self, editor: EntityId) {
        self.autosaving.insert(editor);
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Applies an editor's edits (each in the coordinates the ones before it
    /// left): the shared text, the language server, the colours, the
    /// problems, autosave (plain documents) and the other editors follow. `step` is the same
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
        let Some(file) = self.shared.clone() else {
            self.follow(patches, from, cx);
            return;
        };
        file.update(cx, |file, cx| file.edit_steps(vec![step], id, cx));
        self.follow(patches, from, cx);
        if undoing {
            let shown = self.text.to_string();
            let shared = file.read(cx).text().to_owned();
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
        // Anchored inside: a problem doesn't grow when text is typed at its
        // edges; one whose text was deleted goes with it (Helix, Neovim).
        let carry = |problems: &mut Vec<Problem>| {
            problems.retain_mut(|problem| {
                let had = problem.end > problem.start;
                let start = code_lsp::map_offset(problem.start, &patches, Bias::Right);
                problem.end = code_lsp::map_offset(problem.end, &patches, Bias::Left).max(start);
                problem.start = start;
                !had || problem.end > problem.start
            });
        };
        carry(&mut self.problems);
        carry(&mut self.hold.problems);
        if from.is_some() {
            self.typed(&patches, cx);
        }
        self.log.push_back((self.version, patches.clone()));
        if self.log.len() > LOG_LIMIT {
            self.log.pop_front();
        }
        if self.shared.is_some() {
            self.update_dirty(cx);
            // A Code pane's edits wait for ⌘S; a plain editor's autosave, and with
            // them whatever else the shared text holds.
            if self.dirty && (self.mode == Mode::Plain || from.is_some_and(|f| self.autosaving.contains(&f))) {
                self.schedule_save(cx);
            }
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
        self.release(cx);
        self.write(false, cx)
    }

    fn write(&mut self, overwrite: bool, cx: &mut Context<Self>) -> Result<(), String> {
        self.save_task = None;
        let Some(file) = self.shared.clone() else { return Ok(()) };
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
        let mark = file.read(cx).mark();
        if let Err(error) = write_atomic(&self.vault, &self.path, bytes.as_bytes()) {
            self.error = Some(error.clone());
            cx.emit(DocumentEvent::Status);
            cx.notify();
            return Err(error);
        }
        file.update(cx, |file, _| file.saved(mark, &text));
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
        if self.shared.is_none() {
            return;
        }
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
        let Some(file) = self.shared.clone() else { return };
        let patches = file.update(cx, |file, cx| file.ingest(&text, Some(id), cx));
        self.disk = rope;
        self.set_unreadable(None, cx);
        if patches.is_empty() {
            self.update_dirty(cx);
            return;
        }
        self.follow(patches.into_iter().map(|p| Patch { start: p.start, end: p.end, text: p.text }).collect(), None, cx);
    }

    /// Don't Save: the unsaved edits are dropped, and every view of the file
    /// shows what's on disk again.
    pub fn revert(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.shared.clone() else { return };
        if !self.dirty {
            return;
        }
        let disk = self.disk.to_string();
        file.update(cx, |file, cx| file.edit_text(&disk, None, cx));
        self.update_dirty(cx);
        cx.notify();
    }

    /// Saves pending edits now (file operations, Save in a close or quit
    /// prompt, a Learn test run).
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.dirty && self.unreadable.is_none() { self.save(cx) } else { Ok(()) }
    }

    // Problems and the server.

    /// An editor typed `patches`: the word being typed grows with them; a
    /// space, bracket, newline or other punctuation ends it, and what was
    /// held shows.
    fn typed(&mut self, patches: &[Patch], cx: &mut Context<Self>) {
        self.hold.last_edit = Some(Instant::now());
        let Some(last) = patches.last() else { return };
        if !patches.iter().all(|p| p.text.chars().all(is_ident)) {
            self.hold.span = None;
            self.release(cx);
            return;
        }
        let length = self.text.len_bytes();
        // The edit and the name around it.
        let (mut start, mut end) = (last.start.min(length), (last.start + last.text.len()).min(length));
        // Within the line (never the whole file: a 5 MB file types as fast as any).
        let line_start = self.text.line_to_byte(self.text.byte_to_line(start));
        let before = self.text.byte_slice(line_start..start).to_string();
        start = line_start + before.rfind(|c: char| !is_ident(c)).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
        let after = self.text.byte_slice(end..).chars().take(256).take_while(|c| is_ident(*c)).map(char::len_utf8).sum::<usize>();
        end += after;
        let old = self
            .hold
            .span
            .take()
            .map(|s| code_lsp::map_offset(s.start, patches, Bias::Left)..code_lsp::map_offset(s.end, patches, Bias::Right));
        let mut span = match old {
            Some(old) if old.start <= end && start <= old.end => old.start.min(start)..old.end.max(end),
            _ => start..end,
        };
        // Across lines: whole lines.
        let (first, last_line) = (self.text.byte_to_line(span.start.min(length)), self.text.byte_to_line(span.end.min(length)));
        if first != last_line {
            span = self.text.line_to_byte(first)..(self.text.line_to_byte(last_line) + self.text.line(last_line).len_bytes()).min(length);
        }
        self.hold.span = Some(span);
        if !self.hold.problems.is_empty() {
            self.settle_after(SETTLE, cx);
        }
    }

    /// The cursor moved: off the word being typed, what was held shows.
    pub fn cursor_moved(&mut self, head: usize, cx: &mut Context<Self>) {
        if self.hold.problems.is_empty() {
            return;
        }
        if self.hold.span.as_ref().is_none_or(|s| head < s.start || head > s.end) {
            self.release(cx);
        }
    }

    /// What was held shows.
    fn release(&mut self, cx: &mut Context<Self>) {
        self.hold.timer = None;
        if self.hold.problems.is_empty() {
            return;
        }
        self.problems.append(&mut self.hold.problems);
        self.problems.sort_by_key(|p| (p.start, p.end));
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// Shows what's held once typing has paused for `delay`.
    fn settle_after(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.hold.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| match this.hold.last_edit.map(|t| t.elapsed()) {
                Some(elapsed) if elapsed < SETTLE => this.settle_after(SETTLE - elapsed, cx),
                _ => this.release(cx),
            });
        }));
    }

    /// New problems from the server, in offsets valid at `version`. Those
    /// that are new at the word being typed wait for typing to settle
    /// ([`SETTLE`]); the rest show at once.
    pub fn set_problems(&mut self, version: u64, diagnostics: Vec<code_lsp::Diagnostic>, cx: &mut Context<Self>) {
        if version < self.hold.version {
            return;
        }
        let Some(patches) = self.since(version) else { return };
        self.hold.version = version;
        let length = self.text.len_bytes();
        let published: Vec<Problem> = diagnostics
            .into_iter()
            .map(|d| {
                let start = code_lsp::map_offset(d.start, &patches, Bias::Right).min(length);
                let end = code_lsp::map_offset(d.end, &patches, Bias::Left).min(length).max(start);
                Problem {
                    start,
                    end,
                    severity: d.severity,
                    message: d.message,
                    source: d.source,
                    unnecessary: d.unnecessary,
                    deprecated: d.deprecated,
                }
            })
            .collect();
        let elapsed = self.hold.last_edit.map(|t| t.elapsed());
        let span = self.hold.span.clone().filter(|_| elapsed.is_some_and(|e| e < SETTLE));
        let (mut shown, mut held) = (Vec::new(), Vec::new());
        for problem in published {
            let known = self.problems.iter().any(|p| {
                p.severity == problem.severity && p.message == problem.message && p.start <= problem.end && problem.start <= p.end
            });
            let typing = span.as_ref().is_some_and(|s| problem.start <= s.end && s.start <= problem.end);
            if typing && !known { held.push(problem) } else { shown.push(problem) }
        }
        self.problems = shown;
        self.hold.problems = held;
        if self.hold.problems.is_empty() {
            self.hold.timer = None;
        } else {
            self.settle_after(SETTLE.saturating_sub(elapsed.unwrap_or(SETTLE)), cx);
        }
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// For verification runs: how many problems wait for typing to settle.
    pub fn held_for_test(&self) -> usize {
        self.hold.problems.len()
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

    /// Language features through a larger document (`None` takes them away).
    pub fn set_bridge(&mut self, bridge: Option<std::rc::Rc<dyn LanguageBridge>>, cx: &mut Context<Self>) {
        self.bridge = bridge;
        if self.bridge.is_none() {
            self.problems.clear();
            self.hold = Hold::default();
        }
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// Whether language features answer: its own server, or a bridge.
    /// Whether syntax colours have been computed (verification runs).
    pub fn colors_for_test(&self) -> bool {
        !self.colors.tokens.is_empty()
    }

    pub fn has_language(&self) -> bool {
        self.languages.is_some() || self.bridge.is_some()
    }

    // Language features, from the document's server or its bridge.

    pub fn lsp_triggers(&self) -> (Vec<String>, Vec<String>) {
        match (&self.languages, &self.bridge) {
            (Some(languages), _) => languages.triggers(&self.path),
            (None, Some(bridge)) => bridge.triggers(),
            _ => Default::default(),
        }
    }

    pub fn lsp_hover(&self, offset: usize) -> Option<Answer<Option<code_lsp::HoverReply>>> {
        match (&self.languages, &self.bridge) {
            (Some(languages), _) => Some(Box::pin(languages.hover_reply(&self.path, offset))),
            (None, Some(bridge)) => bridge.hover(&self.text, self.version, offset),
            _ => None,
        }
    }

    pub fn lsp_completion(
        &self,
        offset: usize,
        trigger: code_lsp::Trigger,
    ) -> Option<Answer<Option<code_lsp::Versioned<code_lsp::CompletionList>>>> {
        match (&self.languages, &self.bridge) {
            (Some(languages), _) => Some(Box::pin(languages.completion(&self.path, offset, trigger))),
            (None, Some(bridge)) => bridge.completion(&self.text, self.version, offset, trigger),
            _ => None,
        }
    }

    pub fn lsp_signature_help(&self, offset: usize) -> Option<Answer<Option<code_lsp::SignatureHelp>>> {
        match (&self.languages, &self.bridge) {
            (Some(languages), _) => Some(Box::pin(languages.signature_help(&self.path, offset))),
            (None, Some(bridge)) => bridge.signature_help(&self.text, self.version, offset),
            _ => None,
        }
    }

    pub fn lsp_resolve_completion(&self, item: serde_json::Value) -> Option<Answer<Option<code_lsp::Resolved>>> {
        match (&self.languages, &self.bridge) {
            (Some(languages), _) => Some(Box::pin(languages.resolve_completion(&self.path, item))),
            (None, Some(bridge)) => bridge.resolve_completion(item),
            _ => None,
        }
    }

    /// The id of the server answering for this document, if any.
    pub fn lsp_server(&self) -> Option<&'static str> {
        match (&self.languages, &self.bridge) {
            (Some(languages), _) => languages.server_of(&self.path),
            (None, Some(bridge)) => bridge.server(),
            _ => None,
        }
    }

    pub fn lsp_definition(&self, offset: usize) -> Option<Answer<Option<code_lsp::Location>>> {
        match (&self.languages, &self.bridge) {
            (Some(languages), _) => Some(Box::pin(languages.definition(&self.path, offset))),
            (None, Some(bridge)) => bridge.definition(&self.text, self.version, offset),
            _ => None,
        }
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

    /// Whether the text being typed at `offset` (a word starting there) is
    /// inside a string or a comment, by the colours last computed, carried
    /// through the edits since: the character before it is in a comment,
    /// or in a string that reaches past it (not one just closed).
    pub fn in_string_or_comment(&self, offset: usize) -> bool {
        let Some(patches) = self.since(self.colors.version) else { return false };
        let probe = offset.saturating_sub(1);
        self.colors.tokens.iter().any(|token| {
            let (from, to) =
                (code_lsp::map_offset(token.start, &patches, Bias::Right), code_lsp::map_offset(token.end, &patches, Bias::Left));
            // The character before the word is in the comment (on this
            // line), or in a string that goes on past the word's start.
            match token.style.color {
                code_syntax::Color::Comment => offset > 0 && from <= probe && probe < to,
                code_syntax::Color::String => offset > 0 && from <= probe && offset < to,
                _ => false,
            }
        })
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
