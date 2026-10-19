//! One open code file, shared by every Code pane showing it, as the
//! Electron code host keeps it (`electron/code/documents.ts`): its text, the
//! file's line endings and indentation, autosave (400 ms after typing
//! settles, at least every 2.5 s while it doesn't), disk changes and
//! conflicts, problems and the language server's state, and its syntax
//! colours, parsed and highlighted off the UI thread.
//!
//! Each pane has its own editor state (selections, undo); an edit in one
//! reaches the others as [`DocumentEvent::Changed`] and goes into their
//! text outside their undo history, as two views of a note share a draft.

use super::service;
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

pub enum DocumentEvent {
    /// The text changed: `from` is the editor that made the edit (the
    /// others apply `patches`); `None` is a reload from disk.
    Changed { patches: Vec<Patch>, from: Option<EntityId> },
    /// Saved state, conflict, problems or the server changed.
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
    crlf: bool,
    text: Rope,
    version: u64,
    /// The text last read from or written to disk (with `\n` endings).
    disk: Rope,
    disk_stamp: Option<(SystemTime, u64)>,
    pub dirty: bool,
    /// The file changed on disk while there were unsaved edits.
    pub conflict: bool,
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

/// The one span that differs between two texts, as a patch (`replaceText`),
/// so a reload keeps cursors and problems elsewhere where they are.
pub fn difference(current: &str, next: &str) -> Option<Patch> {
    if current == next {
        return None;
    }
    let (a, b) = (current.as_bytes(), next.as_bytes());
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    while !current.is_char_boundary(start) || !next.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = 0;
    while end < a.len() - start && end < b.len() - start && a[a.len() - 1 - end] == b[b.len() - 1 - end] {
        end += 1;
    }
    while !current.is_char_boundary(a.len() - end) || !next.is_char_boundary(b.len() - end) {
        end -= 1;
    }
    Some(Patch { start, end: a.len() - end, text: next[start..b.len() - end].to_owned() })
}

impl CodeDocument {
    /// A vault file read with [`read`].
    pub fn new(vault: PathBuf, path: String, absolute: PathBuf, raw: String, cx: &mut Context<Self>) -> CodeDocument {
        let crlf = raw.contains("\r\n");
        let text = editor_core::normalize_line_breaks(&raw).into_owned();
        let language = code_model::language_of(&path).unwrap_or_else(|| code_model::language("plaintext"));
        let rope = Rope::from_str(&text);
        let indent = code_model::detect_indent(&rope, language.indent);
        let languages = service::languages(&vault, cx);
        if let Some(languages) = &languages {
            languages.open(&path, &absolute, language.id, rope.clone());
        }
        let server = languages.as_ref().map(|l| l.state(&path)).unwrap_or(ServerState { language_id: language.id.into(), server: None, status: Status::None, message: None });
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
            crlf,
            disk: rope.clone(),
            text: rope,
            version: 1,
            dirty: false,
            conflict: false,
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

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Applies an editor's edits (each in the coordinates the ones before it
    /// left): the language server, the colours, the problems, autosave and
    /// the other editors follow.
    pub fn apply(&mut self, patches: Vec<Patch>, from: Option<EntityId>, cx: &mut Context<Self>) {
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
        if self.conflict {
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

    /// Writes the file if it has unsaved edits. Refuses, and marks a
    /// conflict, if the file changed on disk since it was last seen.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.write(false, cx)
    }

    fn write(&mut self, force: bool, cx: &mut Context<Self>) -> Result<(), String> {
        self.save_task = None;
        if !self.dirty || (self.conflict && !force) {
            return Ok(());
        }
        let current = std::fs::read_to_string(&self.absolute).ok().map(|raw| editor_core::normalize_line_breaks(&raw).into_owned());
        // Deleted: saving brings it back.
        if !force
            && let Some(current) = current
            && Rope::from_str(&current) != self.disk
        {
            self.set_conflict(true, cx);
            return Err("The file changed on disk. Choose which version to keep.".into());
        }
        let text = self.text.to_string();
        let bytes = if self.crlf { text.replace('\n', "\r\n") } else { text.clone() };
        if let Err(error) = write_atomic(&self.vault, &self.path, bytes.as_bytes()) {
            self.error = Some(error.clone());
            cx.emit(DocumentEvent::Status);
            cx.notify();
            return Err(error);
        }
        self.error = None;
        self.disk = Rope::from_str(&text);
        self.disk_stamp = stamp(&self.absolute);
        self.first_unsaved = None;
        self.update_dirty(cx);
        if let Some(languages) = &self.languages {
            languages.saved(&self.path);
        }
        cx.emit(DocumentEvent::Status);
        cx.notify();
        Ok(())
    }

    fn set_conflict(&mut self, conflict: bool, cx: &mut Context<Self>) {
        if self.conflict == conflict {
            return;
        }
        self.conflict = conflict;
        if conflict {
            self.save_task = None;
        }
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// The conflict banner's choice: the disk's version, or this one over it.
    pub fn resolve_conflict(&mut self, keep_mine: bool, cx: &mut Context<Self>) {
        if keep_mine {
            self.conflict = false;
            let _ = self.write(true, cx);
            cx.emit(DocumentEvent::Status);
            return;
        }
        let Ok((_, raw)) = read(&self.vault, &self.path) else { return };
        let text = editor_core::normalize_line_breaks(&raw).into_owned();
        self.disk = Rope::from_str(&text);
        self.disk_stamp = stamp(&self.absolute);
        self.set_conflict(false, cx);
        self.replace_text(&text, cx);
    }

    /// The file changed outside: a clean document takes the new text, one
    /// with unsaved edits is in conflict (`filesChanged`).
    fn check_disk(&mut self, cx: &mut Context<Self>) {
        let now = stamp(&self.absolute);
        if now.is_none() || now == self.disk_stamp {
            return;
        }
        self.disk_stamp = now;
        let Ok((_, raw)) = read(&self.vault, &self.path) else { return };
        let text = editor_core::normalize_line_breaks(&raw).into_owned();
        let rope = Rope::from_str(&text);
        if rope == self.disk {
            return;
        }
        if self.dirty {
            self.set_conflict(true, cx);
            return;
        }
        self.disk = rope;
        self.replace_text(&text, cx);
    }

    /// Replaces only the span that differs, as a reload (outside every
    /// editor's undo history).
    fn replace_text(&mut self, next: &str, cx: &mut Context<Self>) {
        let current = self.text.to_string();
        match difference(&current, next) {
            Some(patch) => self.apply(vec![patch], None, cx),
            None => self.update_dirty(cx),
        }
    }

    /// Saves pending edits now (before closing, file operations, quitting).
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.dirty && !self.conflict { self.save(cx) } else { Ok(()) }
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
