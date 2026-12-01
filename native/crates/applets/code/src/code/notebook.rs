//! Jupyter notebooks in the Code applet (October 31, 2026; docs/code.md,
//! Notebooks): an `.ipynb` as cells, run on the user's Jupyter kernels
//! directly, with no Jupyter server or browser.
//!
//! - **The file** is a vault file like any code file (a plain
//!   [`CodeDocument`]: autosave, disk changes merged by cell through
//!   `notebook::NotebookFormat`). The view keeps the parsed [`Notebook`],
//!   and writes it back (as Jupyter writes it) 150 ms after a change.
//! - **Cells** are the shared code editor ([`EditorFeatures::cell`]: no line
//!   numbers, as tall as its text) on documents in memory; their edits go
//!   into the notebook. Markdown cells show rendered until double-clicked.
//! - **The kernel** (`kernel` crate) starts on the first run, in the
//!   notebook's folder, from the kernelspec the notebook names (else the
//!   first Python one found). Its outputs go into their cells as they
//!   arrive and are saved with the notebook.
//! - **Keys** in a cell: ⇧↵ runs it and moves to the next (a new one after
//!   the last), ⌘↵ runs it, ⌥↵ runs it and adds a cell below.
//! - **Undo** is one timeline for the notebook: each typing step in a cell
//!   (the cell's editor keeps the text history) and each change to the
//!   cells (added, deleted, moved, made code or Markdown), in order. A
//!   deleted cell keeps its editor, so its own history comes back with it.

use super::document::{CodeDocument, DocumentEvent};
use super::features::EditorFeatures;
use super::{CodeEditor, CodePaneEvent, EditorEvent};
use crate::message_markdown::{MarkdownElement, MessageDoc};
use ::ui::prelude::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use kernel::{Kernel, KernelEvent, KernelSpec, KernelStatus};
use notebook::{Cell, CellKind, Notebook};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

#[path = "notebook_keys.rs"]
mod keys;
#[path = "notebook_lsp.rs"]
mod lsp;
#[path = "notebook_ops.rs"]
pub(super) mod ops;
#[path = "notebook_widgets.rs"]
mod widgets;
use keys::NotebookStatus;

/// The MIME type of a widget's view in an output.
pub const WIDGET_VIEW_MIME: &str = widgets::WIDGET_VIEW;

actions!(notebook, [RunCell, RunCellAndAdvance, RunCellAndInsert, SaveNotebook]);

const CONTEXT: &str = "NotebookCell";
/// Changes reach the file this long after the last one.
const WRITE_DELAY: Duration = Duration::from_millis(150);
/// Output text shown before "Show all".
const OUTPUT_LINES: usize = 24;
/// A scrolled output area's height: those 24 lines (JupyterLab's
/// scrolled outputs are 24em tall).
const SCROLLED_HEIGHT: f32 = OUTPUT_LINES as f32 * 18.;
/// Text lines a scrolled output keeps, from its end, before "Show all".
const SCROLLED_LINES: usize = 2000;

/// A cell's scrolled output area: its scrolling, and whether it follows
/// the end as outputs arrive (`ops::Follow`).
#[derive(Default)]
struct OutputScroll {
    handle: ScrollHandle,
    follow: ops::Follow,
    /// What the area held when it was last put at its end
    /// (`ops::outputs_signature`).
    seen: u64,
}

/// The login shell's PATH (a GUI app's is minimal), found once.
fn login_path() -> Option<String> {
    static PATH: OnceLock<Option<String>> = OnceLock::new();
    PATH.get_or_init(|| {
        let toolchain = code_lsp::Toolchain::new(code_lsp::ToolchainOptions { login_shell: true, bundles: Vec::new() });
        Some(toolchain.path_variable()).filter(|p| !p.is_empty())
    })
    .clone()
}

/// The kernel last chosen for each notebook (its absolute path to the
/// kernelspec's name), kept in the support folder: a notebook's own
/// `kernelspec.name` (`python3`) names a different Python in every
/// environment, so the choice is remembered here.
fn remembered_kernels() -> serde_json::Map<String, Value> {
    crate::vaults::support_dir()
        .and_then(|d| std::fs::read_to_string(d.join("notebook-kernels.json")).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn remember_kernel(notebook: &Path, spec: &str) {
    let Some(dir) = crate::vaults::support_dir() else { return };
    let mut all = remembered_kernels();
    all.insert(notebook.to_string_lossy().into_owned(), Value::String(spec.to_owned()));
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("notebook-kernels.json"), Value::Object(all).to_string());
}

/// A cell's run this session.
#[derive(Clone, Copy)]
struct Timing {
    started: std::time::Instant,
    took: Option<Duration>,
    failed: bool,
}

/// A duration as the header shows it: `0.4 s`, `12 s`, `3 m 5 s`.
fn took_text(took: Duration) -> String {
    let secs = took.as_secs_f64();
    if secs < 1. {
        format!("{} ms", (secs * 1000.).round() as u64)
    } else if secs < 10. {
        format!("{secs:.1} s")
    } else if secs < 60. {
        format!("{} s", secs.round() as u64)
    } else {
        format!("{} m {} s", secs as u64 / 60, secs as u64 % 60)
    }
}

/// A tooltip with the registry's key for `id` in the mode in use.
fn keymap_tip(label: &'static str, id: &str, cx: &App) -> Tip {
    crate::keymap::tip(Tip::new(label), id, cx)
}

/// Panes this narrow fold labels and cell tools away.
const NARROW: f32 = 560.;

/// An HTML or SVG output's picture.
#[derive(Clone)]
enum Snippet {
    Drawing,
    Drawn { image: Arc<RenderImage>, width: f32, height: f32, truncated: bool },
    Failed(String),
}

/// What the kernel is doing, as the toolbar shows it.
#[derive(Clone, Debug, PartialEq)]
enum KernelState {
    /// Not started (it starts on the first run).
    Off,
    Starting,
    Idle,
    Busy,
    Restarting,
    Dead,
}

struct CellView {
    id: String,
    document: Entity<CodeDocument>,
    editor: Entity<CodeEditor>,
    /// The newest undo step the editor has made (`last_undo_event`; steps
    /// are numbered in order, so undo and redo never pass it).
    newest_event: u64,
    _subscriptions: Vec<Subscription>,
}

/// A change to the notebook's cells, as the undo timeline keeps it. Each
/// is its own inverse: applied once it undoes, again it redoes.
enum CellStep {
    /// A cell in or out at `index`: `held` is the cell (and its editor,
    /// with its own undo history) while it's out.
    Presence { index: usize, id: String, held: Option<(Cell, CellView)> },
    /// Two neighbours swapped: `id` is the one moved.
    Swap { a: usize, b: usize, id: String },
    /// A cell made code or Markdown: `held` is it as the other kind.
    Kind { index: usize, held: (Cell, CellView) },
}

/// A step on the notebook's undo timeline (⌘Z and ⇧⌘Z in any cell walk
/// it in order).
enum UndoEntry {
    /// One step of typing in a cell: its editor undoes it.
    Text(String),
    /// Cells added, deleted, moved or changed kind, together.
    Cells(Vec<CellStep>),
}

/// Steps kept on the timeline (older ones are dropped).
const UNDO_LIMIT: usize = 500;

/// An `input()` waiting for an answer, under its cell.
struct InputPrompt {
    cell: String,
    prompt: String,
    field: Entity<::ui::TextInput>,
}

pub struct NotebookView {
    vault: PathBuf,
    path: String,
    folder: PathBuf,
    file: Entity<CodeDocument>,
    notebook: Notebook,
    /// Why the file can't be shown as a notebook.
    unreadable: Option<String>,
    cells: Vec<CellView>,
    /// The text last written to (or read from) the file.
    written: String,
    write_task: Option<Task<()>>,
    kernels: Option<Vec<KernelSpec>>,
    spec: Option<KernelSpec>,
    kernel: Option<Arc<Kernel>>,
    /// Counts kernels started: events from an older one (still shutting
    /// down after a switch) are ignored.
    generation: u64,
    state: KernelState,
    problem: Option<String>,
    /// Requests sent: their id, to the cell they run.
    requests: HashMap<String, String>,
    /// Cells waiting or running, in order.
    queued: Vec<String>,
    /// Cells run before the kernels were found (just after opening): they
    /// run once the search ends.
    deferred: Vec<String>,
    /// Cells whose last run the kernel didn't do (an earlier cell failed,
    /// or the kernel stopped or restarted first).
    aborted: HashSet<String>,
    /// This session's runs: when each cell started, how long it took, and
    /// whether it failed (the header's "✓ 0.4 s").
    timings: HashMap<String, Timing>,
    /// Redraws running cells' timers while any runs.
    ticker: Option<Task<()>>,
    /// Requests sent in this batch (Run all's "Running 3 of 7").
    batch: (usize, usize),
    /// Cells whose outputs clear when the next one arrives (`clear_output(wait=True)`).
    clear_next: HashSet<String>,
    input: Option<InputPrompt>,
    /// An `input()` asked for, its field made at the next draw (it needs the window).
    pending_input: Option<(String, String)>,
    /// The notebook from disk after Don't Save, taken at the next draw (cells need the window).
    pending_adopt: Option<Notebook>,
    active: Option<String>,
    /// The selection's other end (⇧J ⇧K): commands act on the cells from
    /// it to `active` (`keys`).
    anchor: Option<String>,
    /// Command mode: the notebook, not a cell, has the keys (also when the
    /// pane is focused again).
    command: bool,
    /// Cells' scrolled output areas.
    out_scroll: RefCell<HashMap<String, OutputScroll>>,
    /// The cell whose scrolled output area takes the wheel: one clicked
    /// into, until a click outside it. The others pass the wheel to the
    /// notebook, so scrolling through it never gets caught in an output.
    out_engaged: Option<String>,
    /// The footer: the mode, the active cell, the selection.
    status: Entity<NotebookStatus>,
    /// Markdown cells being edited (the others show rendered).
    editing: HashSet<String>,
    /// Output text shown in full despite its length, by cell.
    expanded: HashSet<String>,
    images: RefCell<HashMap<(String, usize, usize), Option<Arc<RenderImage>>>>,
    /// HTML and SVG outputs drawn by the HTML engine (`epub_engine::snippet`),
    /// by what was drawn and its width.
    snippets: RefCell<HashMap<String, Snippet>>,
    /// Outputs that run JavaScript, as live pages (`crate::web_view`), by
    /// output and content; `web_seen` marks those drawn this frame (the
    /// others close).
    web_outputs: RefCell<HashMap<String, Rc<dyn crate::web_views::WebPage>>>,
    web_seen: RefCell<HashSet<String>>,
    /// Pyright across the cells (`lsp`): the joined file, while language
    /// servers are on and the notebook is Python.
    joined: Option<Rc<RefCell<lsp::Joined>>>,
    /// The language server's state for the joined file (the toolbar's).
    server: Option<code_lsp::ServerState>,
    /// Definitions inside the notebook, to show.
    navigate: Option<futures::channel::mpsc::UnboundedSender<(String, usize, usize)>>,
    /// ipywidgets models, by comm id (`widgets`).
    widgets: HashMap<String, widgets::WidgetModel>,
    markdown: RefCell<HashMap<String, Rc<RefCell<MessageDoc>>>>,
    theme: RefCell<Option<Rc<crate::editor::theme::Theme>>>,
    width: Rc<std::cell::Cell<Pixels>>,
    /// The cell list's scrolling, and a cell to bring into view at the next draw.
    scroll: ScrollHandle,
    reveal: Option<String>,
    /// The undo timeline: typing in cells and changes to the cells, in order.
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    /// Cell steps made by one action, while it runs (`begin_group`).
    group: Option<Vec<CellStep>>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CodePaneEvent> for NotebookView {}

impl Focusable for NotebookView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.command {
            return self.focus_handle.clone();
        }
        self.active
            .as_ref()
            .and_then(|id| self.cell_view(id))
            .map(|c| c.editor.read(cx).focus_handle(cx))
            .unwrap_or_else(|| self.focus_handle.clone())
    }
}

/// The extension cells' documents get, for their colours: the notebook's language.
fn cell_name(notebook: &Notebook, kind: &CellKind) -> &'static str {
    if *kind != CellKind::Code {
        return "cell.txt";
    }
    match notebook.language().as_str() {
        "python" => "cell.py",
        "javascript" => "cell.js",
        "typescript" => "cell.ts",
        "rust" => "cell.rs",
        "go" => "cell.go",
        "c++" | "cpp" => "cell.cpp",
        "c" => "cell.c",
        "java" => "cell.java",
        "bash" | "sh" => "cell.sh",
        _ => "cell.txt",
    }
}

impl NotebookView {
    /// The notebook at `path` (vault-relative), on its file's document.
    pub fn new(vault: PathBuf, path: String, file: Entity<CodeDocument>, window: &mut Window, cx: &mut Context<Self>) -> NotebookView {
        let text = file.read(cx).text().to_string();
        let absolute = file.read(cx).absolute.clone();
        let folder = absolute.parent().map(Path::to_owned).unwrap_or_else(|| vault.clone());
        // An empty new file is a new notebook.
        let (notebook, unreadable) = if text.trim().is_empty() {
            (Notebook::default(), None)
        } else {
            match Notebook::parse(&text) {
                Ok(notebook) => (notebook, None),
                Err(error) => (Notebook::default(), Some(error)),
            }
        };
        let subscription = cx.subscribe_in(&file, window, |this, _, event: &DocumentEvent, window, cx| {
            if let DocumentEvent::Changed { .. } = event {
                this.file_changed(window, cx);
            }
            cx.notify();
        });
        let weak = cx.weak_entity();
        let mut view = NotebookView {
            vault,
            path,
            folder: folder.clone(),
            file,
            notebook,
            unreadable,
            cells: Vec::new(),
            written: text,
            write_task: None,
            kernels: None,
            spec: None,
            kernel: None,
            generation: 0,
            state: KernelState::Off,
            problem: None,
            requests: HashMap::new(),
            queued: Vec::new(),
            deferred: Vec::new(),
            aborted: HashSet::new(),
            timings: HashMap::new(),
            ticker: None,
            batch: (0, 0),
            clear_next: HashSet::new(),
            input: None,
            pending_input: None,
            pending_adopt: None,
            active: None,
            anchor: None,
            command: false,
            out_scroll: RefCell::new(HashMap::new()),
            out_engaged: None,
            status: cx.new(|_| NotebookStatus { notebook: weak.clone() }),
            editing: HashSet::new(),
            expanded: HashSet::new(),
            images: RefCell::new(HashMap::new()),
            widgets: HashMap::new(),
            joined: None,
            server: None,
            navigate: None,
            web_outputs: RefCell::new(HashMap::new()),
            web_seen: RefCell::new(HashSet::new()),
            snippets: RefCell::new(HashMap::new()),
            markdown: RefCell::new(HashMap::new()),
            theme: RefCell::new(None),
            width: Rc::new(std::cell::Cell::new(px(800.))),
            scroll: ScrollHandle::new(),
            reveal: None,
            undo: Vec::new(),
            redo: Vec::new(),
            group: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![subscription],
        };
        // The footer and the command-mode marks follow the notebook's focus.
        let focus = view.focus_handle.clone();
        view._subscriptions.push(cx.on_focus(&focus, window, |this, _, cx| {
            this.status.update(cx, |_, cx| cx.notify());
            cx.notify();
        }));
        view._subscriptions.push(cx.on_blur(&focus, window, |this, _, cx| {
            this.status.update(cx, |_, cx| cx.notify());
            cx.notify();
        }));
        // Definitions inside the notebook: the cell is shown, its caret there.
        let (navigate, mut targets) = futures::channel::mpsc::unbounded::<(String, usize, usize)>();
        view.navigate = Some(navigate);
        cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt as _;
            while let Some((cell, line, character)) = targets.next().await {
                let shown = this.update_in(cx, |this, window, cx| {
                    this.focus_cell(&cell, window, cx);
                    if let Some(view) = this.cell_view(&cell) {
                        view.editor.update(cx, |editor, cx| editor.reveal_position(line, character, cx));
                    }
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
        let cells: Vec<Cell> = view.notebook.cells.clone();
        view.cells = cells.iter().map(|cell| view.make_cell(cell, window, cx)).collect();
        view.active = view.notebook.cells.first().map(|c| c.id.clone());
        // Kernels are found in the background.
        let notebook_dir = Some(folder);
        let task = cx.background_spawn(async move {
            let path_env = login_path();
            kernel::discover(&kernel::DiscoverOptions { notebook_dir, path_env })
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                this.spec = this.choose_spec(&found);
                this.kernels = Some(found);
                this.start_lsp(cx);
                // Runs clicked while the kernels were being found.
                let deferred = std::mem::take(&mut this.deferred);
                this.queued.retain(|q| !deferred.contains(q));
                for id in deferred {
                    this.run(&id, cx);
                }
                cx.notify();
            });
        })
        .detach();
        view
    }

    /// The kernel last chosen for this notebook, else the kernelspec it
    /// names, else the first in its language.
    fn choose_spec(&self, found: &[KernelSpec]) -> Option<KernelSpec> {
        let language = self.notebook.language();
        let remembered =
            remembered_kernels().get(&self.absolute().to_string_lossy().into_owned()).and_then(Value::as_str).map(str::to_owned);
        let named = self.notebook.kernel_name().map(str::to_owned);
        remembered
            .and_then(|name| found.iter().find(|s| s.name == name))
            .or_else(|| named.as_deref().and_then(|name| found.iter().find(|s| s.name == name)))
            .or_else(|| found.iter().find(|s| s.language.eq_ignore_ascii_case(&language)))
            .or_else(|| found.first())
            .cloned()
    }

    fn make_cell(&mut self, cell: &Cell, window: &mut Window, cx: &mut Context<Self>) -> CellView {
        let name = cell_name(&self.notebook, &cell.kind);
        let document = cx.new(|cx| CodeDocument::memory(name, &cell.source, cx));
        let mut features = EditorFeatures::cell();
        if cell.kind != CellKind::Code {
            features.colors = false;
            features.language = false;
            features.wrap = Some(true);
        }
        let editor = cx.new(|cx| CodeEditor::with_features(document.clone(), features, window, cx));
        let id = cell.id.clone();
        let edited = id.clone();
        let used = id.clone();
        let subscriptions = vec![
            cx.subscribe(&document, move |this, document, event: &DocumentEvent, cx| {
                // An edit typed in the cell (not the view's own `set_text`).
                if let DocumentEvent::Changed { from: Some(_), .. } = event {
                    let source = document.read(cx).text().to_string();
                    if let Some(joined) = &this.joined {
                        let mut joined = joined.borrow_mut();
                        joined.set_source(&edited, source.clone());
                        joined.sync();
                    }
                    if let Some(cell) = this.notebook.cell_mut(&edited) {
                        cell.source = source;
                    }
                    this.markdown.borrow_mut().remove(&edited);
                    this.note_typing(&edited, cx);
                    this.schedule_write(cx);
                }
            }),
            cx.subscribe_in(&editor, window, move |this, _, event: &EditorEvent, window, cx| match event {
                EditorEvent::Used => {
                    if this.active.as_deref() != Some(used.as_str()) || this.command || this.anchor.is_some() {
                        this.active = Some(used.clone());
                        this.command = false;
                        this.anchor = None;
                        cx.notify();
                    }
                    cx.emit(CodePaneEvent::Used);
                }
                EditorEvent::LeaveCell { down, column } => this.leave_cell(&used, *down, *column, window, cx),
                EditorEvent::Notice(text) => cx.emit(CodePaneEvent::Notice(text.clone())),
                EditorEvent::OpenLocation { path, line, character } => {
                    cx.emit(CodePaneEvent::OpenFile { path: path.clone(), location: Some((*line, *character)) })
                }
                EditorEvent::OpenWeb(url) => cx.emit(CodePaneEvent::OpenWeb(url.clone())),
                // The footer shows the cell's Vim mode and pending keys.
                EditorEvent::Selection => this.status.update(cx, |_, cx| cx.notify()),
            }),
        ];
        if cell.kind == CellKind::Code
            && let Some(joined) = &self.joined
        {
            let bridge: Rc<dyn super::document::LanguageBridge> = Rc::new(lsp::CellBridge { id: cell.id.clone(), joined: joined.clone() });
            let server = self.server.clone();
            document.update(cx, |d, cx| {
                d.set_bridge(Some(bridge), cx);
                if let Some(server) = server {
                    d.set_server(server, cx);
                }
            });
        }
        // A cell's editor taking the keys, by any means (a click, a key, a
        // check), makes it the active cell, in edit mode.
        let mut subscriptions = subscriptions;
        let focused = id.clone();
        let editor_focus = editor.read(cx).focus_handle(cx);
        subscriptions.push(cx.on_focus(&editor_focus, window, move |this, _, cx| {
            if this.active.as_deref() != Some(focused.as_str()) || this.command {
                this.active = Some(focused.clone());
                this.command = false;
                this.anchor = None;
                cx.notify();
            }
            this.status.update(cx, |_, cx| cx.notify());
        }));
        let newest_event = editor.read(cx).last_undo_event().unwrap_or(0);
        CellView { id, document, editor, newest_event, _subscriptions: subscriptions }
    }

    /// The notebook's vault and vault-relative path.
    pub fn location(&self) -> (&Path, &str) {
        (&self.vault, &self.path)
    }

    /// The notebook as it is now (checks).
    pub fn notebook(&self) -> &Notebook {
        &self.notebook
    }

    pub fn cell_editor_for_test(&self, index: usize) -> Option<Entity<CodeEditor>> {
        let id = &self.notebook.cells.get(index)?.id;
        self.cell_view(id).map(|c| c.editor.clone())
    }

    pub fn kernels_for_test(&self) -> Option<Vec<String>> {
        self.kernels.as_ref().map(|k| k.iter().map(|s| format!("{} ({})", s.display_name, s.name)).collect())
    }

    pub fn problem_for_test(&self) -> Option<String> {
        self.problem.clone()
    }

    /// Clicks a cell's Run button.
    pub fn click_run_for_test(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(id) = self.notebook.cells.get(index).map(|c| c.id.clone()) else { return };
        self.active = Some(id.clone());
        self.run(&id, cx);
    }

    /// The kernel's state, what's queued and what's been sent, for repro logs.
    pub fn run_state_for_test(&self) -> String {
        format!("state {:?} queued {:?} requests {:?} aborted {:?}", self.state, self.queued, self.requests, self.aborted)
    }

    /// Chooses the first kernel whose name has `part` (checks pick one with ipywidgets).
    pub fn choose_kernel_for_test(&mut self, part: &str, cx: &mut Context<Self>) -> bool {
        let Some(spec) =
            self.kernels.as_ref().and_then(|k| k.iter().find(|s| s.name.contains(part) || s.display_name.contains(part)).cloned())
        else {
            return false;
        };
        self.choose_kernel(spec, cx);
        true
    }

    /// The language server the notebook's cells use, as it names itself.
    pub fn server_for_test(&self) -> Option<String> {
        self.server.as_ref().and_then(|s| s.server.clone())
    }

    pub fn kernel_pid_for_test(&self) -> Option<u32> {
        self.kernel.as_ref().and_then(|k| k.pid())
    }

    /// Live pages for scripted outputs: (drawn a frame, content height).
    pub fn web_outputs_for_test(&self, cx: &App) -> Vec<(bool, Option<f32>)> {
        self.web_outputs.borrow().values().map(|v| (v.has_frame(cx), v.content_height(cx))).collect()
    }

    pub fn drawn_snippets_for_test(&self) -> usize {
        self.snippets.borrow().values().filter(|s| matches!(s, Snippet::Drawn { .. })).count()
    }

    pub fn decoded_images_for_test(&self) -> usize {
        self.images.borrow().values().filter(|i| i.is_some()).count()
    }

    /// Adds a code cell at the end holding `code` (as typed); its index.
    pub fn add_cell_for_test(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let id = self.insert_cell(None, CellKind::Code, window, cx);
        if let Some(cell) = self.notebook.cell_mut(&id) {
            cell.source = code.to_owned();
        }
        if let Some(view) = self.cell_view(&id) {
            view.document.update(cx, |d, cx| d.set_text(code, cx));
        }
        self.lsp_cells_changed();
        self.notebook.cells.len() - 1
    }

    /// A cell's Delete, Move up or down, or Make code/Markdown, as its menu does them.
    /// A cell's stream outputs' text, and how many cells there are, for checks.
    pub fn stream_text_for_test(&self, index: usize) -> (String, usize) {
        let text = self
            .notebook
            .cells
            .get(index)
            .map(|cell| {
                cell.outputs
                    .iter()
                    .filter(|o| o.get("output_type").and_then(Value::as_str) == Some("stream"))
                    .filter_map(|o| o.get("text").and_then(Value::as_str))
                    .collect::<String>()
            })
            .unwrap_or_default();
        (text, self.notebook.cells.len())
    }

    pub fn cell_action_for_test(&mut self, action: &str, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cell) = self.notebook.cells.get(index) else { return };
        let (id, kind) = (cell.id.clone(), if cell.kind == CellKind::Code { CellKind::Markdown } else { CellKind::Code });
        match action {
            "delete" => self.delete_cell(&id, window, cx),
            "up" => self.move_cell(&id, -1, window, cx),
            "down" => self.move_cell(&id, 1, window, cx),
            "kind" => self.set_kind(&id, kind, window, cx),
            _ => {}
        }
    }

    pub fn cell_document_for_test(&self, index: usize) -> Option<Entity<CodeDocument>> {
        let id = &self.notebook.cells.get(index)?.id;
        self.cell_view(id).map(|c| c.document.clone())
    }

    /// Puts `code` in cell `index` (as typed) and runs it.
    pub fn run_source_for_test(&mut self, index: usize, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cell) = self.notebook.cells.get_mut(index) else { return };
        cell.source = code.to_owned();
        let id = cell.id.clone();
        if let Some(view) = self.cell_view(&id) {
            view.document.update(cx, |d, cx| d.set_text(code, cx));
        }
        self.focus_cell(&id, window, cx);
        self.run(&id, cx);
    }

    /// What Add to chat takes from the notebook (⌘L): the selection in the
    /// active cell (a right-click focuses its cell first), as its cell's
    /// number (from 1), the cell's language, the text and its lines within
    /// the cell (from 1).
    pub fn chat_selection(&self, cx: &App) -> Option<(usize, String, String, usize, usize)> {
        let id = self.active.as_deref()?;
        let index = self.index_of(id)?;
        let (text, start, end) = self.cell_view(id)?.editor.read(cx).chat_selection(cx)?;
        let language = match self.notebook.cells[index].kind {
            CellKind::Code => self.notebook.language(),
            _ => "markdown".to_owned(),
        };
        Some((index + 1, language, text, start, end))
    }

    fn cell_view(&self, id: &str) -> Option<&CellView> {
        self.cells.iter().find(|c| c.id == id)
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.notebook.cells.iter().position(|c| c.id == id)
    }

    // Saving and the file.

    /// The joined file takes the cells' order and kinds now.
    fn lsp_cells_changed(&mut self) {
        let Some(joined) = &self.joined else { return };
        let sources: Vec<(String, String)> =
            self.notebook.cells.iter().filter(|c| c.kind == CellKind::Code).map(|c| (c.id.clone(), c.source.clone())).collect();
        let mut joined = joined.borrow_mut();
        if joined.sources != sources {
            joined.sources = sources;
            joined.sync();
        }
    }

    /// Pyright across the cells: the joined file opened, the cells given
    /// their bridges (a Python notebook, language servers on).
    fn start_lsp(&mut self, cx: &mut Context<Self>) {
        if self.joined.is_some() || self.notebook.language() != "python" {
            return;
        }
        let path = format!("{}#cells.py", self.path);
        // The servers' switch reaches the notebook even while they're off
        // (opened with them off, turning them on starts them here).
        let (events, switch) = (cx.entity().downgrade(), cx.entity().downgrade());
        super::service::register_virtual(
            &path,
            super::service::Virtual {
                on_event: Rc::new(move |event, cx| {
                    let _ = events.update(cx, |this, cx| this.lsp_event(event, cx));
                }),
                on_servers: Rc::new(move |on, cx| {
                    let _ = switch.update(cx, |this, cx| {
                        if on {
                            this.start_lsp(cx);
                        } else {
                            this.stop_lsp(cx);
                        }
                    });
                }),
            },
            cx,
        );
        let Some(languages) = super::service::languages(&self.vault, cx) else { return };
        let Some(navigate) = self.navigate.clone() else { return };
        // The kernel's Python resolves the imports.
        if let Some(python) = self.spec.as_ref().and_then(|s| s.argv.first()).filter(|p| p.starts_with('/')) {
            languages.set_python(&self.folder, Some(Path::new(python)));
        }
        let name = self.path.rsplit('/').next().unwrap_or("notebook").to_owned();
        let sources = self.notebook.cells.iter().filter(|c| c.kind == CellKind::Code).map(|c| (c.id.clone(), c.source.clone())).collect();
        let mut joined = lsp::Joined {
            languages: Some(languages),
            path,
            absolute: self.folder.join(format!("{name}.py")),
            sources,
            text: String::new(),
            spans: Vec::new(),
            version: 0,
            navigate,
        };
        joined.open();
        let joined = Rc::new(RefCell::new(joined));
        self.joined = Some(joined.clone());
        cx.notify();
        for (cell, view) in self.notebook.cells.iter().zip(&self.cells) {
            if cell.kind == CellKind::Code {
                let bridge: Rc<dyn super::document::LanguageBridge> =
                    Rc::new(lsp::CellBridge { id: cell.id.clone(), joined: joined.clone() });
                view.document.update(cx, |d, cx| d.set_bridge(Some(bridge), cx));
            }
        }
    }

    /// Language servers turned off: no completion or problems in the cells.
    fn stop_lsp(&mut self, cx: &mut Context<Self>) {
        if let Some(joined) = self.joined.take() {
            joined.borrow_mut().close();
        }
        self.server = None;
        for view in &self.cells {
            view.document.update(cx, |d, cx| {
                d.set_bridge(None, cx);
                d.set_server(
                    code_lsp::ServerState { language_id: "python".into(), server: None, status: code_lsp::Status::None, message: None },
                    cx,
                );
            });
        }
        cx.notify();
    }

    /// The language server's problems and state for the joined file.
    fn lsp_event(&mut self, event: code_lsp::Event, cx: &mut Context<Self>) {
        let Some(joined) = self.joined.clone() else { return };
        match event {
            code_lsp::Event::Diagnostics { version, diagnostics, .. } => {
                let joined = joined.borrow();
                if version != joined.version {
                    return;
                }
                let mut by_cell: HashMap<String, Vec<code_lsp::Diagnostic>> = HashMap::new();
                for diagnostic in diagnostics {
                    if lsp::is_notebook_noise(&diagnostic.message) {
                        continue;
                    }
                    let Some(span) = joined.spans.iter().find(|s| diagnostic.start >= s.start && diagnostic.start <= s.start + s.len)
                    else {
                        continue;
                    };
                    let mut local = diagnostic.clone();
                    local.start -= span.start;
                    local.end = local.end.saturating_sub(span.start).min(span.len).max(local.start);
                    by_cell.entry(span.id.clone()).or_default().push(local);
                }
                let spans: Vec<String> = joined.spans.iter().map(|s| s.id.clone()).collect();
                drop(joined);
                for id in spans {
                    let problems = by_cell.remove(&id).unwrap_or_default();
                    if let Some(view) = self.cell_view(&id) {
                        let document = view.document.clone();
                        document.update(cx, |d, cx| {
                            let version = d.version();
                            d.set_problems(version, problems, cx);
                        });
                    }
                }
            }
            code_lsp::Event::State { state, .. } => {
                self.server = Some(state.clone());
                for (cell, view) in self.notebook.cells.iter().zip(&self.cells) {
                    if cell.kind == CellKind::Code {
                        let state = state.clone();
                        view.document.update(cx, |d, cx| d.set_server(state, cx));
                    }
                }
                cx.notify();
            }
        }
    }

    /// The notebook goes into the file shortly (the file then autosaves).
    fn schedule_write(&mut self, cx: &mut Context<Self>) {
        self.lsp_cells_changed();
        self.write_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WRITE_DELAY).await;
            let _ = this.update(cx, |this, cx| this.write_now(cx));
        }));
        cx.notify();
    }

    fn write_now(&mut self, cx: &mut Context<Self>) {
        self.write_task = None;
        if self.unreadable.is_some() {
            return;
        }
        let text = self.notebook.to_json();
        if text == self.written {
            return;
        }
        self.written = text.clone();
        self.file.update(cx, |file, cx| file.set_text(&text, cx));
    }

    /// Saves now (⌘S, Save in a close or quit prompt, file operations).
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.write_now(cx);
        let result = self.file.update(cx, |file, cx| file.flush(cx));
        cx.notify();
        result
    }

    /// ⌘S: the notebook written to its file; a failure shows in the status line.
    fn save(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.flush(cx) {
            cx.emit(CodePaneEvent::Notice(format!("The notebook couldn’t be saved: {error}")));
        }
    }

    /// Don't Save: the notebook as its file has it.
    pub fn revert(&mut self, cx: &mut Context<Self>) {
        self.write_task = None;
        self.file.update(cx, |file, cx| file.revert(cx));
        let text = self.file.read(cx).text().to_string();
        if let Ok(parsed) = Notebook::parse(&text) {
            self.written = text;
            self.pending_adopt = Some(parsed);
        }
        cx.notify();
    }

    pub fn dirty(&self, cx: &App) -> bool {
        self.write_task.is_some() || self.file.read(cx).dirty
    }

    /// The file changed other than by this view (on disk, another view):
    /// cells take the new text, unwritten edits merged in by cell.
    fn file_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.file.read(cx).text().to_string();
        if text == self.written {
            return;
        }
        let ours = self.notebook.to_json();
        let merged = if self.write_task.is_some() && ours != self.written {
            match text_crdt::merge_structured(&notebook::NotebookFormat, &self.written, &ours, &text) {
                text_crdt::Structured::Merged(merged) => merged,
                _ => text.clone(),
            }
        } else {
            text.clone()
        };
        let parsed = match Notebook::parse(&merged) {
            Ok(parsed) => parsed,
            Err(error) => {
                self.unreadable = Some(error);
                self.written = text;
                cx.notify();
                return;
            }
        };
        self.unreadable = None;
        self.written = text;
        self.adopt(parsed, window, cx);
        if merged != self.written {
            self.schedule_write(cx);
        }
    }

    /// Takes a newer notebook: cells keep their editors (and carets) by id.
    /// The undo timeline starts again (its steps name the old cells).
    fn adopt(&mut self, parsed: Notebook, window: &mut Window, cx: &mut Context<Self>) {
        self.undo.clear();
        self.redo.clear();
        let mut old: HashMap<String, CellView> = self.cells.drain(..).map(|c| (c.id.clone(), c)).collect();
        self.notebook = parsed;
        let cells = self.notebook.cells.clone();
        for cell in &cells {
            let view = match old.remove(&cell.id) {
                Some(view) => {
                    view.document.update(cx, |d, cx| d.set_text(&cell.source, cx));
                    view
                }
                None => self.make_cell(cell, window, cx),
            };
            self.cells.push(view);
        }
        self.markdown.borrow_mut().clear();
        self.images.borrow_mut().clear();
        cx.notify();
    }

    // Undo: one timeline for typing in cells and changes to the cells.

    /// A typed edit in a cell: when it started a new undo step there, the
    /// step goes on the timeline (an edit joining the last step doesn't).
    fn note_typing(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.cells.iter_mut().find(|c| c.id == id) else { return };
        let event = view.editor.read(cx).last_undo_event().unwrap_or(0);
        if event > view.newest_event {
            view.newest_event = event;
            self.push_undo(UndoEntry::Text(id.to_owned()));
        }
    }

    fn push_undo(&mut self, entry: UndoEntry) {
        self.redo.clear();
        self.undo.push(entry);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
    }

    /// Cell steps until `end_group` undo as one.
    fn begin_group(&mut self) {
        self.group.get_or_insert_with(Vec::new);
    }

    fn end_group(&mut self) {
        if let Some(steps) = self.group.take()
            && !steps.is_empty()
        {
            self.push_undo(UndoEntry::Cells(steps));
        }
    }

    fn record(&mut self, step: CellStep) {
        match &mut self.group {
            Some(steps) => steps.push(step),
            None => self.push_undo(UndoEntry::Cells(vec![step])),
        }
    }

    /// Applies a cell step (undoing or redoing it); the cell to show.
    fn apply_step(&mut self, step: &mut CellStep, cx: &mut Context<Self>) -> Option<String> {
        match step {
            CellStep::Presence { index, id, held } => match held.take() {
                Some((mut cell, view)) => {
                    cell.source = view.document.read(cx).text().to_string();
                    let at = (*index).min(self.notebook.cells.len());
                    self.notebook.cells.insert(at, cell);
                    self.cells.insert(at, view);
                    Some(id.clone())
                }
                None => {
                    let at = self.index_of(id)?;
                    let cell = self.notebook.cells.remove(at);
                    let view = self.cells.remove(at);
                    *held = Some((cell, view));
                    let next = at.min(self.notebook.cells.len().saturating_sub(1));
                    self.notebook.cells.get(next).map(|c| c.id.clone())
                }
            },
            CellStep::Swap { a, b, id } => {
                if (*a).max(*b) >= self.notebook.cells.len() {
                    return None;
                }
                self.notebook.cells.swap(*a, *b);
                self.cells.swap(*a, *b);
                Some(id.clone())
            }
            CellStep::Kind { index, held } => {
                let at = *index;
                if at >= self.notebook.cells.len() {
                    return None;
                }
                held.0.source = held.1.document.read(cx).text().to_string();
                std::mem::swap(&mut self.notebook.cells[at], &mut held.0);
                std::mem::swap(&mut self.cells[at], &mut held.1);
                let id = self.notebook.cells[at].id.clone();
                self.markdown.borrow_mut().remove(&id);
                Some(id)
            }
        }
    }

    /// ⌘Z (`redo` false) or ⇧⌘Z in the notebook: the newest step on the
    /// timeline, typing (in its cell) or a change to the cells. False when
    /// there's none (the cell's own undo then runs).
    fn undo_step(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        loop {
            let Some(entry) = (if redo { self.redo.pop() } else { self.undo.pop() }) else { return false };
            let (entry, shown) = match entry {
                UndoEntry::Text(id) => {
                    let Some(view) = self.cells.iter_mut().find(|c| c.id == id) else { continue };
                    let (undos, redos) = view.editor.read(cx).undo_depths();
                    if (if redo { redos } else { undos }) == 0 {
                        // The editor's history no longer has it.
                        continue;
                    }
                    view.editor.update(cx, |e, cx| e.undo(redo, cx));
                    (UndoEntry::Text(id.clone()), Some(id))
                }
                UndoEntry::Cells(mut steps) => {
                    let mut shown = None;
                    if redo {
                        for step in steps.iter_mut() {
                            shown = self.apply_step(step, cx).or(shown);
                        }
                    } else {
                        for step in steps.iter_mut().rev() {
                            shown = self.apply_step(step, cx).or(shown);
                        }
                    }
                    self.schedule_write(cx);
                    (UndoEntry::Cells(steps), shown)
                }
            };
            if redo {
                self.undo.push(entry)
            } else {
                self.redo.push(entry)
            }
            if let Some(id) = shown {
                self.show_cell(&id, window, cx);
            }
            cx.notify();
            return true;
        }
    }

    // Editing cells.

    fn insert_cell(&mut self, after: Option<usize>, kind: CellKind, window: &mut Window, cx: &mut Context<Self>) -> String {
        if self.notebook.nbformat_minor < 5 || self.notebook.cells.iter().any(|c| !c.stored_id) {
            self.notebook.ensure_ids();
            // The ids changed: cells are made again under them.
            let notebook = self.notebook.clone();
            self.cells.clear();
            self.adopt(notebook, window, cx);
        }
        let cell = Cell::new(kind.clone(), "");
        let at = after.map_or(self.notebook.cells.len(), |i| (i + 1).min(self.notebook.cells.len()));
        let view = self.make_cell(&cell, window, cx);
        let id = cell.id.clone();
        self.notebook.cells.insert(at, cell);
        self.cells.insert(at, view);
        self.record(CellStep::Presence { index: at, id: id.clone(), held: None });
        if kind == CellKind::Markdown {
            self.editing.insert(id.clone());
        }
        self.focus_cell(&id, window, cx);
        self.schedule_write(cx);
        id
    }

    fn delete_cell(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else { return };
        self.begin_group();
        let cell = self.notebook.cells.remove(index);
        let view = self.cells.remove(index);
        self.record(CellStep::Presence { index, id: id.to_owned(), held: Some((cell, view)) });
        if self.notebook.cells.is_empty() {
            self.insert_cell(None, CellKind::Code, window, cx);
        } else if let Some(next) = self.notebook.cells.get(index.min(self.notebook.cells.len() - 1)).map(|c| c.id.clone()) {
            // The next cell takes the keys, so ⌘Z brings the deleted one back.
            self.show_cell(&next, window, cx);
        }
        self.end_group();
        self.schedule_write(cx);
    }

    fn move_cell(&mut self, id: &str, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else { return };
        let to = index as isize + delta;
        if to < 0 || to as usize >= self.notebook.cells.len() {
            return;
        }
        self.notebook.cells.swap(index, to as usize);
        self.cells.swap(index, to as usize);
        // Undone, the cell goes back to `index`.
        self.record(CellStep::Swap { a: to as usize, b: index, id: id.to_owned() });
        self.show_cell(id, window, cx);
        self.schedule_write(cx);
    }

    fn set_kind(&mut self, id: &str, kind: CellKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else { return };
        if self.notebook.cells[index].kind == kind {
            return;
        }
        let before = self.notebook.cells[index].clone();
        let cell = &mut self.notebook.cells[index];
        cell.kind = kind.clone();
        cell.outputs.clear();
        cell.execution_count = None;
        let cell = cell.clone();
        let view = self.make_cell(&cell, window, cx);
        let old_view = std::mem::replace(&mut self.cells[index], view);
        self.record(CellStep::Kind { index, held: (before, old_view) });
        if kind == CellKind::Markdown {
            self.editing.insert(cell.id.clone());
        }
        self.focus_cell(&cell.id, window, cx);
        self.schedule_write(cx);
    }

    /// A cell made active and shown, with the keys: its editor's, or the
    /// notebook's while it's Markdown shown rendered (its editor isn't drawn).
    fn show_cell(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let rendered = self.notebook.cells.iter().any(|c| c.id == id && c.kind != CellKind::Code) && !self.editing.contains(id);
        self.focus_cell(id, window, cx);
        if rendered {
            self.command = true;
            window.focus(&self.focus_handle, cx);
        }
    }

    fn focus_cell(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.active = Some(id.to_owned());
        self.command = false;
        self.status.update(cx, |_, cx| cx.notify());
        self.reveal = Some(id.to_owned());
        if let Some(view) = self.cell_view(id) {
            let handle = view.editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn clear_outputs(&mut self, cx: &mut Context<Self>) {
        for cell in &mut self.notebook.cells {
            cell.outputs.clear();
            cell.execution_count = None;
        }
        self.images.borrow_mut().clear();
        self.schedule_write(cx);
    }

    // Running.

    /// The kernel, started if it isn't running.
    fn ensure_kernel(&mut self, cx: &mut Context<Self>) -> Option<Arc<Kernel>> {
        if let Some(kernel) = &self.kernel
            && self.state != KernelState::Dead
        {
            return Some(kernel.clone());
        }
        let Some(spec) = self.spec.clone() else {
            self.problem = Some(match &self.kernels {
                None => "Still looking for Jupyter kernels…".into(),
                Some(_) => {
                    "No Jupyter kernel found. Install one with `pip install ipykernel` in the Python you use, then reopen the notebook."
                        .into()
                }
            });
            cx.notify();
            return None;
        };
        let (sender, mut receiver) = futures::channel::mpsc::unbounded::<KernelEvent>();
        let on_event: Arc<dyn Fn(KernelEvent) + Send + Sync> = Arc::new(move |event| {
            let _ = sender.unbounded_send(event);
        });
        self.state = KernelState::Starting;
        self.problem = None;
        let path_env = login_path();
        match Kernel::start(&spec, &self.folder, path_env.as_deref(), on_event) {
            Ok(kernel) => {
                let kernel = Arc::new(kernel);
                self.kernel = Some(kernel.clone());
                self.generation += 1;
                let generation = self.generation;
                cx.spawn(async move |this, cx| {
                    use futures::StreamExt as _;
                    while let Some(event) = receiver.next().await {
                        let current = this.update(cx, |this, cx| {
                            if this.generation != generation {
                                return false;
                            }
                            this.kernel_event(event, cx);
                            true
                        });
                        if !matches!(current, Ok(true)) {
                            break;
                        }
                    }
                })
                .detach();
                // A notebook without a kernelspec records one, as Jupyter does.
                // One that has one keeps it: the names here are this Mac's
                // (`llm-py`), which other machines' Jupyter wouldn't know.
                if self.notebook.kernel_name().is_none() {
                    self.notebook.set_kernel(&spec.name, &spec.display_name, &spec.language);
                    self.schedule_write(cx);
                }
                remember_kernel(&self.absolute(), &spec.name);
                cx.notify();
                Some(kernel)
            }
            Err(error) => {
                self.state = KernelState::Dead;
                self.problem = Some(error);
                cx.notify();
                None
            }
        }
    }

    fn run(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else { return };
        match self.notebook.cells[index].kind {
            CellKind::Code => {}
            _ => {
                // Markdown "runs" by showing rendered.
                self.editing.remove(id);
                cx.notify();
                return;
            }
        }
        if self.notebook.cells[index].source.trim().is_empty() {
            return;
        }
        // Still finding kernels (the notebook just opened): the cell waits.
        if self.kernels.is_none() && self.kernel.is_none() {
            if !self.deferred.iter().any(|d| d == id) {
                self.deferred.push(id.to_owned());
            }
            if !self.queued.iter().any(|q| q == id) {
                self.queued.push(id.to_owned());
            }
            cx.notify();
            return;
        }
        let Some(kernel) = self.ensure_kernel(cx) else { return };
        let cell = &mut self.notebook.cells[index];
        cell.outputs.clear();
        cell.execution_count = None;
        self.clear_next.remove(id);
        self.aborted.remove(id);
        let request = kernel.execute(&cell.source.clone());
        self.requests.insert(request, id.to_owned());
        if !self.queued.iter().any(|q| q == id) {
            self.queued.push(id.to_owned());
            if self.batch.1 == 0 || self.batch.0 >= self.batch.1 {
                self.batch = (0, 0);
            }
            self.batch.1 += 1;
        }
        self.schedule_write(cx);
    }

    /// Running cells' timers tick every 100 ms while anything runs.
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let running = this.update(cx, |this, cx| {
                    let running = !this.queued.is_empty();
                    if running {
                        cx.notify();
                    } else {
                        this.ticker = None;
                    }
                    running
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Runs the code cells from `from` (inclusive) to `to` (exclusive).
    fn run_range(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let ids: Vec<String> =
            self.notebook.cells.iter().take(to).skip(from).filter(|c| c.kind == CellKind::Code).map(|c| c.id.clone()).collect();
        for id in ids {
            self.run(&id, cx);
        }
    }

    /// Whether a cell's outputs are folded away (`metadata.jupyter.outputs_hidden`, as JupyterLab stores it).
    fn outputs_hidden(&self, id: &str) -> bool {
        self.notebook
            .cell(id)
            .and_then(|c| c.metadata.get("jupyter"))
            .and_then(|j| j.get("outputs_hidden"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    fn set_outputs_hidden(&mut self, id: &str, hidden: bool, cx: &mut Context<Self>) {
        let Some(cell) = self.notebook.cell_mut(id) else { return };
        let jupyter = cell.metadata.entry("jupyter").or_insert_with(|| Value::Object(Default::default()));
        if let Some(map) = jupyter.as_object_mut() {
            if hidden {
                map.insert("outputs_hidden".into(), Value::Bool(true));
            } else {
                map.remove("outputs_hidden");
            }
        }
        if cell.metadata.get("jupyter").and_then(Value::as_object).is_some_and(|m| m.is_empty()) {
            cell.metadata.remove("jupyter");
        }
        self.schedule_write(cx);
    }

    fn clear_cell_outputs(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(cell) = self.notebook.cell_mut(id) {
            cell.outputs.clear();
            cell.execution_count = None;
        }
        self.timings.remove(id);
        self.schedule_write(cx);
    }

    fn run_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.notebook.cells.iter().filter(|c| c.kind == CellKind::Code).map(|c| c.id.clone()).collect();
        for id in ids {
            self.run(&id, cx);
        }
    }

    fn interrupt(&mut self) {
        if let Some(kernel) = &self.kernel {
            kernel.interrupt();
        }
    }

    fn restart(&mut self, run_all: bool, cx: &mut Context<Self>) {
        self.requests.clear();
        self.queued.clear();
        self.deferred.clear();
        self.input = None;
        match &self.kernel {
            Some(kernel) if self.state != KernelState::Dead => {
                // Restarting waits for the old process (up to a second): not on the UI thread.
                let kernel = kernel.clone();
                self.state = KernelState::Restarting;
                let task = cx.background_spawn(async move { kernel.restart() });
                cx.spawn(async move |this, cx| {
                    if let Err(error) = task.await {
                        let _ = this.update(cx, |this, cx| {
                            this.problem = Some(error);
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            _ => {
                self.kernel = None;
                self.ensure_kernel(cx);
            }
        }
        if run_all {
            self.run_all(cx);
        }
        cx.notify();
    }

    fn choose_kernel(&mut self, spec: KernelSpec, cx: &mut Context<Self>) {
        if self.spec.as_ref().is_some_and(|s| s.name == spec.name) {
            return;
        }
        if let Some(kernel) = self.kernel.take() {
            std::thread::spawn(move || kernel.shutdown());
        }
        // The old kernel's last events (it stopping) belong to no one now.
        self.generation += 1;
        self.widgets.clear();
        self.state = KernelState::Off;
        self.requests.clear();
        self.queued.clear();
        remember_kernel(&self.absolute(), &spec.name);
        if let (Some(joined), Some(python)) = (&self.joined, spec.argv.first().filter(|p| p.starts_with('/'))) {
            if let Some(languages) = &joined.borrow().languages {
                languages.set_python(&self.folder, Some(Path::new(python)));
            }
        }
        self.spec = Some(spec);
        cx.notify();
    }

    pub fn absolute(&self) -> PathBuf {
        self.vault.join(&self.path)
    }

    fn kernel_event(&mut self, event: KernelEvent, cx: &mut Context<Self>) {
        match event {
            KernelEvent::Status(status) => {
                self.state = match status {
                    KernelStatus::Starting => KernelState::Starting,
                    KernelStatus::Idle => KernelState::Idle,
                    KernelStatus::Busy => KernelState::Busy,
                    KernelStatus::Restarting => {
                        // A new process has none of the old widgets.
                        self.widgets.clear();
                        KernelState::Restarting
                    }
                    KernelStatus::Dead => {
                        self.queued.clear();
                        self.requests.clear();
                        KernelState::Dead
                    }
                };
            }
            KernelEvent::ExecuteInput { parent, execution_count } => {
                if let Some(id) = self.requests.get(&parent).cloned() {
                    self.timings.insert(id.clone(), Timing { started: std::time::Instant::now(), took: None, failed: false });
                    self.start_ticker(cx);
                    if let Some(cell) = self.notebook.cell_mut(&id) {
                        cell.execution_count = Some(execution_count);
                    }
                }
            }
            KernelEvent::Output { parent, output } => {
                // Captured by an Output widget (`with out:`, `interact`).
                if let Some(widget) = self.capturing(&parent)
                    && let Some(model) = self.widgets.get_mut(&widget)
                {
                    if std::mem::take(&mut model.clear_next) {
                        model.outputs.clear();
                    }
                    notebook::append_output(&mut model.outputs, output);
                    cx.notify();
                    return;
                }
                let Some(id) = self.requests.get(&parent).cloned() else { return };
                let clear = self.clear_next.remove(&id);
                if let Some(cell) = self.notebook.cell_mut(&id) {
                    if clear {
                        cell.outputs.clear();
                    }
                    notebook::append_output(&mut cell.outputs, output);
                }
                self.schedule_write(cx);
            }
            KernelEvent::ClearOutput { parent, wait } => {
                if let Some(widget) = self.capturing(&parent)
                    && let Some(model) = self.widgets.get_mut(&widget)
                {
                    if wait {
                        model.clear_next = true;
                    } else {
                        model.outputs.clear();
                    }
                    cx.notify();
                    return;
                }
                let Some(id) = self.requests.get(&parent).cloned() else { return };
                if wait {
                    self.clear_next.insert(id);
                } else if let Some(cell) = self.notebook.cell_mut(&id) {
                    cell.outputs.clear();
                    self.schedule_write(cx);
                }
            }
            KernelEvent::UpdateDisplay { display_id, output } => {
                for cell in &mut self.notebook.cells {
                    for existing in &mut cell.outputs {
                        if existing.get("transient").and_then(|t| t.get("display_id")).and_then(Value::as_str) == Some(display_id.as_str())
                        {
                            for key in ["data", "metadata"] {
                                if let Some(value) = output.get(key) {
                                    existing[key] = value.clone();
                                }
                            }
                        }
                    }
                }
                self.images.borrow_mut().clear();
                self.schedule_write(cx);
            }
            KernelEvent::ExecuteReply { parent, execution_count, status } => {
                if let Some(id) = self.requests.remove(&parent) {
                    self.queued.retain(|q| *q != id);
                    if status == "aborted" {
                        self.aborted.insert(id.clone());
                        self.timings.remove(&id);
                    } else if let Some(timing) = self.timings.get_mut(&id) {
                        timing.took = Some(timing.started.elapsed());
                        timing.failed = status == "error";
                    }
                    if self.queued.is_empty() {
                        self.batch = (0, 0);
                    }
                    if let (Some(count), Some(cell)) = (execution_count, self.notebook.cell_mut(&id)) {
                        cell.execution_count = Some(count);
                    }
                    if self.input.as_ref().is_some_and(|i| i.cell == id) {
                        self.input = None;
                    }
                    self.schedule_write(cx);
                }
            }
            KernelEvent::InputRequest { parent, prompt, .. } => {
                let Some(cell) = self.requests.get(&parent).cloned() else { return };
                self.pending_input = Some((cell, prompt));
            }
            KernelEvent::CommOpen { comm_id, target_name, data, buffers, .. } => self.comm_open(comm_id, &target_name, data, buffers),
            KernelEvent::CommMsg { comm_id, data, buffers, .. } => self.comm_msg(&comm_id, data, buffers),
            KernelEvent::CommClose { comm_id } => {
                self.widgets.remove(&comm_id);
            }
            KernelEvent::Problem(message) => {
                let many = self.kernels.as_ref().is_some_and(|k| k.len() > 1);
                self.problem = Some(if many {
                    format!("{message}\n\nChoose another kernel in the toolbar; the notebook remembers it.")
                } else {
                    message
                });
            }
        }
        cx.notify();
    }
}

// Drawing.

/// The image in an output's `image/png` or `image/jpeg`, decoded.
fn decode_image(base64_text: &str) -> Option<Arc<RenderImage>> {
    use base64::Engine as _;
    let clean: String = base64_text.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(clean).ok()?;
    let image = image::load_from_memory(&bytes).ok()?;
    let mut frame = image.to_rgba8();
    // gpui draws BGRA.
    for pixel in frame.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
}

/// The MIME types drawn by JavaScript in a live page, in JupyterLab's order.
const SCRIPTED: [&str; 7] = [
    "application/vnd.plotly.v1+json",
    "application/vnd.vegalite.v5+json",
    "application/vnd.vegalite.v4+json",
    "application/vnd.vegalite.v3+json",
    "application/vnd.vega.v5+json",
    "application/javascript",
    "text/html",
];

/// The page for a scripted output: `prelude` (the notebook's earlier
/// JavaScript outputs, which libraries like Bokeh load themselves with),
/// then the output drawn by its library.
fn web_document(mime: &str, value: &Value, prelude: &str, foreground: &str, background: &str) -> String {
    let json = |v: &Value| serde_json::to_string(v).unwrap_or_default().replace("</", "<\\/");
    let body = match mime {
        "application/vnd.plotly.v1+json" => format!(
            "<script src=\"https://cdn.plot.ly/plotly-2.35.2.min.js\"></script><div id=\"plot\"></div><script>const f = {}; Plotly.newPlot('plot', f.data || [], Object.assign({{autosize: true}}, f.layout || {{}}), Object.assign({{responsive: true}}, f.config || {{}}));</script>",
            json(value)
        ),
        m if m.starts_with("application/vnd.vegalite") || m.starts_with("application/vnd.vega.") => format!(
            "<script src=\"https://cdn.jsdelivr.net/npm/vega@5\"></script><script src=\"https://cdn.jsdelivr.net/npm/vega-lite@5\"></script><script src=\"https://cdn.jsdelivr.net/npm/vega-embed@6\"></script><div id=\"vis\"></div><script>vegaEmbed('#vis', {}, {{actions: false}});</script>",
            json(value)
        ),
        "application/javascript" => format!(
            "<div id=\"output\"></div><script>(function (element) {{ {} }})(document.getElementById('output'));</script>",
            value.as_str().unwrap_or("").replace("</script", "<\\/script")
        ),
        _ => value.as_str().unwrap_or("").to_owned(),
    };
    // RequireJS, as classic Jupyter has it, only for outputs that may use it:
    // with it loaded, plotly.js and Vega register as modules instead of globals.
    let require = if matches!(mime, "text/html" | "application/javascript") {
        "<script src=\"https://cdnjs.cloudflare.com/ajax/libs/require.js/2.3.6/require.min.js\"></script>"
    } else {
        ""
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>html, body {{ margin: 0; background: {background}; color: {foreground}; font: 13px system-ui, sans-serif; }}</style>{require}</head><body>{prelude}{body}</body></html>"
    )
}

/// An output's text, for copying: printed text, a value's plain text, an
/// error's traceback (colours removed).
fn output_text(output: &Value) -> Option<String> {
    let text = match output.get("output_type").and_then(Value::as_str)? {
        "stream" => output.get("text")?.as_str()?.to_owned(),
        "error" => output.get("traceback")?.as_array()?.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
        _ => output.get("data")?.get("text/plain")?.as_str()?.to_owned(),
    };
    Some(notebook::strip_ansi(&text))
}

/// A theme colour for CSS.
fn css_color(color: Hsla) -> String {
    let rgba = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}{:02x}", byte(rgba.r), byte(rgba.g), byte(rgba.b), byte(rgba.a))
}

/// HTML's text: tags dropped, entities for `&<>"'` and spaces read.
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for ch in html.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// An ANSI colour in the theme: the 16 base colours from the app's palette.
fn ansi_color(color: notebook::AnsiColor, c: &::ui::Colors) -> Hsla {
    match color {
        notebook::AnsiColor::Indexed(1 | 9) => c.danger,
        notebook::AnsiColor::Indexed(2 | 10) => c.success,
        notebook::AnsiColor::Indexed(3 | 11) => c.warning,
        notebook::AnsiColor::Indexed(4 | 12) => c.accent,
        notebook::AnsiColor::Indexed(index @ (0 | 8)) => {
            if index == 0 {
                c.muted_foreground
            } else {
                c.muted_foreground
            }
        }
        notebook::AnsiColor::Indexed(7 | 15) => c.foreground,
        notebook::AnsiColor::Indexed(index) => {
            let (r, g, b) = notebook::indexed_rgb(index);
            Hsla::from(Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. })
        }
        notebook::AnsiColor::Rgb(r, g, b) => Hsla::from(Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. }),
    }
}

impl NotebookView {
    fn theme(&self, cx: &App) -> Rc<crate::editor::theme::Theme> {
        self.theme.borrow_mut().get_or_insert_with(|| Rc::new(crate::editor::theme::Theme::current(cx))).clone()
    }

    fn markdown_element(&self, key: String, text: &str, width: Pixels, cx: &App) -> MarkdownElement {
        let mut docs = self.markdown.borrow_mut();
        if docs.len() > 256 {
            docs.clear();
        }
        let doc = docs.entry(key).or_insert_with(|| Rc::new(RefCell::new(MessageDoc::new(text, false)))).clone();
        MarkdownElement::new(doc, self.theme(cx), crate::message_markdown::live_metrics(), width)
    }

    /// A live page for an output that runs JavaScript, sized to its content.
    fn web_output(
        &self,
        cell: &str,
        index: usize,
        data: &serde_json::Map<String, Value>,
        width: Pixels,
        c: &::ui::Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (mime, value) = SCRIPTED.iter().find_map(|mime| {
            let value = data.get(*mime)?;
            // HTML only when it has scripts (else the HTML engine draws it).
            if *mime == "text/html" && !value.as_str().is_some_and(|h| h.to_ascii_lowercase().contains("<script")) {
                return None;
            }
            Some((*mime, value))
        })?;
        let source = serde_json::to_string(value).unwrap_or_default();
        let key = format!("{cell}:{index}:{}:{}", source.len(), {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            source.hash(&mut h);
            h.finish()
        });
        self.web_seen.borrow_mut().insert(key.clone());
        let existing = self.web_outputs.borrow().get(&key).cloned();
        let view = match existing {
            Some(view) => view,
            None => {
                let prelude = self.javascript_before(cell, index);
                let html = web_document(mime, value, &prelude, &css_color(c.document_foreground), &css_color(c.document));
                let folder = std::env::temp_dir().join("notolibra-notebook-outputs");
                let _ = std::fs::create_dir_all(&folder);
                let file = folder.join(format!("{}.html", key.replace(':', "-")));
                if let Err(error) = std::fs::write(&file, html) {
                    return Some(
                        div()
                            .text_size(px(12.))
                            .text_color(c.muted_foreground)
                            .child(format!("This output couldn’t be shown ({error})."))
                            .into_any_element(),
                    );
                }
                let url = format!("file://{}", file.display());
                let Some(view) = crate::web_views::open(url, cx) else {
                    return Some(
                        div()
                            .text_size(px(12.))
                            .text_color(c.muted_foreground)
                            .child("Interactive outputs need the browser, which this build doesn’t have.")
                            .into_any_element(),
                    );
                };
                self.web_outputs.borrow_mut().insert(key, view.clone());
                view
            }
        };
        let (height, ready) = (view.content_height(cx).unwrap_or(420.).clamp(40., 3000.), view.has_frame(cx));
        Some(
            div()
                .relative()
                .w(width)
                .h(px(height))
                .rounded(px(4.))
                .overflow_hidden()
                .child(view.view())
                .when(!ready, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(8.))
                            .left(px(8.))
                            .text_size(px(12.))
                            .text_color(c.muted_foreground)
                            .child("Loading the interactive output…"),
                    )
                })
                .into_any_element(),
        )
    }

    /// The notebook's JavaScript outputs before this one, joined: libraries
    /// that load themselves in one output and draw in a later one (Bokeh's
    /// `output_notebook`, Plotly's `init_notebook_mode`).
    fn javascript_before(&self, cell: &str, index: usize) -> String {
        let mut out = String::new();
        for c in &self.notebook.cells {
            for (i, output) in c.outputs.iter().enumerate() {
                if c.id == cell && i >= index {
                    return out;
                }
                if let Some(js) = output.get("data").and_then(|d| d.get("application/javascript")).and_then(Value::as_str) {
                    out.push_str(&format!("<script>{}</script>", js.replace("</script", "<\\/script")));
                }
            }
            if c.id == cell {
                return out;
            }
        }
        out
    }

    /// HTML (an output, an HTML widget) drawn by the HTML engine, off the UI thread.
    fn html_element(&self, key: &str, html: &str, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        self.snippet_element(key, html, false, width, cx)
    }

    /// An HTML or SVG snippet's picture: drawn once per text and width, in
    /// the background (a placeholder of its text meanwhile).
    fn snippet_element(&self, key: &str, source: &str, svg: bool, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let c = *::ui::colors(cx);
        let w = f32::from(width).floor();
        let cache_key = format!("{key}\u{0}{}\u{0}{w}\u{0}{}", source.len(), {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            source.hash(&mut h);
            h.finish()
        });
        let found = self.snippets.borrow().get(&cache_key).cloned();
        match found {
            Some(Snippet::Drawn { image, width, height, truncated }) => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(img(ImageSource::Render(image)).w(px(width)).h(px(height)))
                .when(truncated, |d| {
                    d.child(div().text_size(px(11.5)).text_color(c.muted_foreground).child("Cut short here: the output is very tall."))
                })
                .into_any_element(),
            Some(Snippet::Failed(error)) => div()
                .text_size(px(12.))
                .text_color(c.muted_foreground)
                .child(format!("This output couldn’t be drawn ({error})."))
                .into_any_element(),
            other => {
                if other.is_none() {
                    self.snippets.borrow_mut().insert(cache_key.clone(), Snippet::Drawing);
                    let theme = format!(
                        "body {{ color: {}; font-size: 13px; }} a {{ color: {}; }} th, td {{ border-color: {}; }} thead, tr:nth-child(even) {{ background: {}; }}",
                        css_color(c.foreground),
                        css_color(c.accent),
                        css_color(c.border),
                        css_color(c.foreground.opacity(0.04)),
                    );
                    let style = epub_engine::snippet::SnippetStyle { css: theme, width: w.max(80.), scale: 2., max_height: 6000. };
                    let source = source.to_owned();
                    let task = cx.background_spawn(async move {
                        if svg {
                            epub_engine::snippet::render_svg(&source, &style)
                        } else {
                            epub_engine::snippet::render_html(&source, &style)
                        }
                    });
                    cx.spawn(async move |this, cx| {
                        let result = task.await;
                        let _ = this.update(cx, |this, cx| {
                            let snippet = match result {
                                Ok(drawn) if drawn.width > 0 && drawn.height > 0 => {
                                    match image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.bgra) {
                                        Some(frame) => Snippet::Drawn {
                                            image: Arc::new(RenderImage::new(vec![image::Frame::new(frame)])),
                                            width: drawn.css_width,
                                            height: drawn.css_height,
                                            truncated: drawn.truncated,
                                        },
                                        None => Snippet::Failed("bad picture".into()),
                                    }
                                }
                                Ok(_) => Snippet::Drawn {
                                    image: Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, 1))])),
                                    width: 1.,
                                    height: 1.,
                                    truncated: false,
                                },
                                Err(error) => Snippet::Failed(error),
                            };
                            this.snippets.borrow_mut().insert(cache_key, snippet);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                div()
                    .text_size(px(12.))
                    .text_color(c.muted_foreground)
                    .child(if svg { "Drawing…".to_owned() } else { strip_tags(source).chars().take(400).collect() })
                    .into_any_element()
            }
        }
    }

    /// Text with its ANSI colours, at most [`OUTPUT_LINES`] lines unless expanded.
    fn ansi_text(&self, cell: &str, text: &str, c: &::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let lines = text.matches('\n').count() + 1;
        // A scrolled area shows the end, where the output grows; else the
        // first lines, with Show all.
        let scrolled = self.output_scrolled(cell);
        let limit = if scrolled { SCROLLED_LINES } else { OUTPUT_LINES };
        let long = lines > limit && !self.expanded.contains(cell);
        let shown = if !long {
            text.to_owned()
        } else if scrolled {
            ops::tail_lines(text, limit).0.to_owned()
        } else {
            text.split_inclusive('\n').take(limit).collect::<String>()
        };
        let runs = notebook::ansi_runs(shown.trim_end_matches('\n'));
        let mut plain = String::new();
        let mut highlights = Vec::new();
        for run in runs {
            let start = plain.len();
            plain.push_str(&run.text);
            let style = run.style;
            if style != notebook::AnsiStyle::default() {
                highlights.push((
                    start..plain.len(),
                    HighlightStyle {
                        color: style.fg.map(|f| ansi_color(f, c)),
                        background_color: style.bg.map(|b| ansi_color(b, c).opacity(0.35)),
                        font_weight: style.bold.then_some(FontWeight::BOLD),
                        font_style: style.italic.then_some(FontStyle::Italic),
                        fade_out: style.faint.then_some(0.4),
                        ..Default::default()
                    },
                ));
            }
        }
        let cell_id = cell.to_owned();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .font_family(SharedString::from(crate::code::MONO))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .whitespace_normal()
                    .child(StyledText::new(SharedString::from(plain)).with_highlights(highlights)),
            )
            .when(lines > limit, |this| {
                let expanded = !long;
                this.child(
                    div().flex().child(
                        Button::new(SharedString::from(format!("nb-more-{cell}")))
                            .label(if expanded { "Show less".to_owned() } else { format!("Show all {lines} lines") })
                            .link()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if expanded {
                                    this.expanded.remove(&cell_id);
                                } else {
                                    this.expanded.insert(cell_id.clone());
                                }
                                cx.notify();
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    fn output_element(
        &self,
        cell: &str,
        index: usize,
        output: &Value,
        width: Pixels,
        c: &::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = output.get("output_type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "stream" => {
                let text = output.get("text").and_then(Value::as_str).unwrap_or("");
                let stderr = output.get("name").and_then(Value::as_str) == Some("stderr");
                div()
                    .when(stderr, |d| d.bg(c.danger.opacity(0.08)).rounded(px(4.)).px(px(6.)).py(px(2.)))
                    .child(self.ansi_text(cell, text, c, cx))
                    .into_any_element()
            }
            "error" => {
                let traceback: Vec<&str> = output
                    .get("traceback")
                    .and_then(Value::as_array)
                    .map(|t| t.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let text = if traceback.is_empty() {
                    format!(
                        "{}: {}",
                        output.get("ename").and_then(Value::as_str).unwrap_or("Error"),
                        output.get("evalue").and_then(Value::as_str).unwrap_or("")
                    )
                } else {
                    traceback.join("\n")
                };
                div()
                    .bg(c.danger.opacity(0.08))
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(4.))
                    .child(self.ansi_text(cell, &text, c, cx))
                    .into_any_element()
            }
            "display_data" | "execute_result" => {
                let empty = serde_json::Map::new();
                let data = output.get("data").and_then(Value::as_object).unwrap_or(&empty);
                let metadata = output.get("metadata").and_then(Value::as_object).unwrap_or(&empty);
                if let Some(widget) = self.widget_view(data, width, c, cx) {
                    return widget;
                }
                // Outputs that run JavaScript: a live page.
                if let Some(page) = self.web_output(cell, index, data, width, c, cx) {
                    return page;
                }
                // HTML first, as JupyterLab chooses, unless it needs scripts
                // (Plotly's, Bokeh's): then the output's other forms.
                if let Some(html) = data.get("text/html").and_then(Value::as_str)
                    && !html.to_ascii_lowercase().contains("<script")
                {
                    return self.html_element(&format!("html:{cell}:{index}"), html, width, cx);
                }
                if let Some(svg) = data.get("image/svg+xml").and_then(Value::as_str) {
                    return self.snippet_element(&format!("svg:{cell}:{index}"), svg, true, width, cx);
                }
                for mime in ["image/png", "image/jpeg"] {
                    if let Some(encoded) = data.get(mime).and_then(Value::as_str) {
                        let key = (cell.to_owned(), index, encoded.len());
                        let image = self.images.borrow_mut().entry(key).or_insert_with(|| decode_image(encoded)).clone();
                        if let Some(image) = image {
                            let size = image.size(0);
                            // The kernel's size (retina figures say half their pixels), else the pixels'.
                            let meta = metadata.get(mime);
                            let w = meta.and_then(|m| m.get("width")).and_then(Value::as_f64).unwrap_or(size.width.0 as f64) as f32;
                            let h = meta
                                .and_then(|m| m.get("height"))
                                .and_then(Value::as_f64)
                                .unwrap_or(w as f64 * size.height.0 as f64 / size.width.0.max(1) as f64)
                                as f32;
                            let scale = (f32::from(width) / w).min(1.);
                            return div().child(img(ImageSource::Render(image)).w(px(w * scale)).h(px(h * scale))).into_any_element();
                        }
                    }
                }
                if let Some(markdown) = data.get("text/markdown").and_then(Value::as_str) {
                    return div()
                        .child(self.markdown_element(format!("out:{cell}:{index}:{}", markdown.len()), markdown, width, cx))
                        .into_any_element();
                }
                if let Some(latex) = data.get("text/latex").and_then(Value::as_str) {
                    return div()
                        .child(self.markdown_element(format!("tex:{cell}:{index}:{}", latex.len()), latex, width, cx))
                        .into_any_element();
                }
                let plain = data.get("text/plain").and_then(Value::as_str);
                match plain {
                    Some(text) => self.ansi_text(cell, text, c, cx),
                    None => {
                        let kinds: Vec<&str> = data.keys().map(String::as_str).collect();
                        div()
                            .text_size(px(12.))
                            .text_color(c.muted_foreground)
                            .child(format!("Output in {} isn’t shown here yet.", kinds.join(", ")))
                            .into_any_element()
                    }
                }
            }
            _ => div().into_any_element(),
        }
    }

    /// The toolbar (round 1 design B, October 31, 2026): Run all and its
    /// menu, Stop and progress while running, add a cell, the kernel chip
    /// and its menu, and ⋯. Narrow panes keep the icons.
    fn toolbar(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        use ::ui::menu::{DropdownMenu as _, MenuItem};
        let c = *::ui::colors(cx);
        let this = cx.entity().downgrade();
        let running = !self.queued.is_empty();
        let done = self.batch.1.saturating_sub(self.queued.len());
        let progress = (running && self.batch.1 > 1).then(|| {
            if narrow {
                format!("{}/{}", done + 1, self.batch.1)
            } else {
                format!("Running {} of {}", (done + 1).min(self.batch.1), self.batch.1)
            }
        });
        let weak = this.clone();
        let act = move |f: fn(&mut NotebookView, &mut Window, &mut Context<NotebookView>)| {
            let this = weak.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |view, cx| f(view, window, cx));
            }
        };
        let run_all = Button::new("nb-run-all")
            .icon("play")
            .when(!narrow, |b| b.label("Run all"))
            .trailing_icon("chevron-down")
            .ghost()
            .small()
            .tooltip("Run all, or more ways to run")
            .dropdown_menu({
                let act = act.clone();
                move |menu, _, _| {
                    menu.item(MenuItem::new("Run all").on_click(act(|v, _, cx| v.run_all(cx))))
                        .item(MenuItem::new("Run cells above").on_click(act(|v, _, cx| {
                            let at = v.active.as_deref().and_then(|id| v.index_of(id)).unwrap_or(0);
                            v.run_range(0, at, cx);
                        })))
                        .item(MenuItem::new("Run this cell and below").on_click(act(|v, _, cx| {
                            let at = v.active.as_deref().and_then(|id| v.index_of(id)).unwrap_or(0);
                            let end = v.notebook.cells.len();
                            v.run_range(at, end, cx);
                        })))
                        .separator()
                        .item(MenuItem::new("Restart and run all").on_click(act(|v, _, cx| v.restart(true, cx))))
                }
            });
        let add = Button::new("nb-add").icon("plus").ghost().small().tooltip("Add a cell below").dropdown_menu({
            let act = act.clone();
            move |menu, _, _| {
                menu.item(MenuItem::new("Code cell").on_click(act(|v, window, cx| {
                    let after = v.active.as_deref().and_then(|id| v.index_of(id));
                    v.insert_cell(after, CellKind::Code, window, cx);
                })))
                .item(MenuItem::new("Markdown cell").on_click(act(|v, window, cx| {
                    let after = v.active.as_deref().and_then(|id| v.index_of(id));
                    v.insert_cell(after, CellKind::Markdown, window, cx);
                })))
            }
        });
        // The kernel chip: its state, its environment, and the kernel menu.
        let (dot, state) = match self.state {
            KernelState::Off => (c.muted_foreground, "Not started"),
            KernelState::Starting => (c.warning, "Starting"),
            KernelState::Restarting => (c.warning, "Restarting"),
            KernelState::Idle => (c.success, "Idle"),
            KernelState::Busy => (c.accent, "Busy"),
            KernelState::Dead => (c.danger, "Stopped"),
        };
        let kernels = self.kernels.clone().unwrap_or_default();
        let chosen = self.spec.as_ref().map(|s| s.name.clone());
        let name = match (&self.kernels, &self.spec) {
            (None, _) => "Finding kernels…".to_owned(),
            (Some(_), None) => "No kernel".to_owned(),
            // Narrow: the environment's name alone (`Python 3.11 (llm)` → `llm`).
            (Some(_), Some(spec)) if narrow => {
                let short = spec
                    .display_name
                    .rsplit_once('(')
                    .map(|(_, rest)| rest.trim_end_matches(')').to_owned())
                    .unwrap_or_else(|| spec.display_name.clone());
                if short.chars().count() > 16 { format!("{}…", short.chars().take(15).collect::<String>()) } else { short }
            }
            (Some(_), Some(spec)) => spec.display_name.clone(),
        };
        let chip = Button::new("nb-kernel")
            .label(name)
            .trailing_icon("chevron-down")
            .ghost()
            .small()
            .tooltip(format!("Kernel: {state}"))
            .dropdown_menu({
                let act = act.clone();
                let this = this.clone();
                move |mut menu, _, _| {
                    for spec in &kernels {
                        let pick = spec.clone();
                        let this = this.clone();
                        menu = menu.item(
                            MenuItem::new(spec.display_name.clone()).checked(chosen.as_deref() == Some(spec.name.as_str())).on_click(
                                move |_, _, cx| {
                                    let _ = this.update(cx, |v, cx| v.choose_kernel(pick.clone(), cx));
                                },
                            ),
                        );
                    }
                    menu.separator()
                        .item(MenuItem::new("Interrupt").on_click(act(|v, _, _| v.interrupt())))
                        .item(MenuItem::new("Restart").on_click(act(|v, _, cx| v.restart(false, cx))))
                        .item(MenuItem::new("Shut down").on_click(act(|v, _, cx| v.shut_down(cx))))
                }
            });
        // The language menu, as the Code status bar has it: the server for
        // the cells, and switches for it (⌥L) and suggestions as you type.
        let language = {
            let label = if !super::service::enabled(cx) {
                if narrow { "Off".to_owned() } else { "Language servers off".to_owned() }
            } else {
                match &self.server {
                    Some(state) if state.status != code_lsp::Status::None => {
                        let name = state.server.clone().unwrap_or_else(|| "Language server".into());
                        match state.status {
                            code_lsp::Status::Starting if !narrow => format!("{name} starting…"),
                            code_lsp::Status::Missing => format!("{name} not installed"),
                            code_lsp::Status::Failed => format!("{name} stopped"),
                            _ => name.to_string(),
                        }
                    }
                    _ => "Language server".to_owned(),
                }
            };
            let trouble = super::service::enabled(cx)
                && self.server.as_ref().is_some_and(|s| matches!(s.status, code_lsp::Status::Missing | code_lsp::Status::Failed));
            let view = this.clone();
            let settings: std::rc::Rc<dyn Fn(&mut Window, &mut App)> = std::rc::Rc::new(move |_, cx| {
                let _ = view.update(cx, |_, cx| cx.emit(CodePaneEvent::OpenSettings));
            });
            super::service::language_menu("nb-language", label, trouble, false, settings, cx)
        };
        let all_hidden =
            self.notebook.cells.iter().filter(|c| c.kind == CellKind::Code && !c.outputs.is_empty()).all(|c| self.outputs_hidden(&c.id));
        let more = Button::new("nb-more").icon("ellipsis").ghost().small().tooltip("More").dropdown_menu({
            let act = act.clone();
            move |menu, _, _| {
                menu.item(MenuItem::new("Save").on_click(act(|v, _, cx| v.save(cx))))
                    .separator()
                    .item(MenuItem::new("Clear all outputs").on_click(act(|v, _, cx| v.clear_outputs(cx))))
                    .item(MenuItem::new(if all_hidden { "Show all outputs" } else { "Hide all outputs" }).on_click(if all_hidden {
                        act(|v, _, cx| v.set_all_outputs_hidden(false, cx))
                    } else {
                        act(|v, _, cx| v.set_all_outputs_hidden(true, cx))
                    }))
                    .separator()
                    .item(
                        MenuItem::new("Terminal in this folder")
                            .on_click(act(|v, _, cx| cx.emit(CodePaneEvent::OpenTerminal(v.folder.clone())))),
                    )
            }
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .h(px(38.))
            .px(px(8.))
            .border_b_1()
            .border_color(c.border)
            .bg(c.document)
            .child(super::home_button(cx).ghost().small())
            .child(div().w(px(1.)).h(px(16.)).mx(px(4.)).bg(c.border))
            .child(run_all)
            .when(running, |d| {
                d.child(
                    Button::new("nb-stop")
                        .icon("square")
                        .ghost()
                        .small()
                        .text_color(c.danger)
                        .tooltip("Stop")
                        .on_click(act(|v, _, _| v.interrupt())),
                )
            })
            .children(progress.map(|p| div().px(px(4.)).text_size(px(11.5)).text_color(c.accent).whitespace_nowrap().child(p)))
            .child(div().w(px(1.)).h(px(16.)).mx(px(4.)).bg(c.border))
            .child(add)
            .child(div().flex_1().min_w(px(4.)))
            .child(language)
            .child(div().w(px(1.)).h(px(16.)).mx(px(4.)).bg(c.border))
            // The kernel's state as a dot before its name.
            .child(div().size(px(7.)).flex_none().rounded_full().bg(dot).ml(px(4.)))
            .child(chip)
            .child(more)
            .into_any_element()
    }

    fn set_all_outputs_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.notebook.cells.iter().filter(|c| c.kind == CellKind::Code).map(|c| c.id.clone()).collect();
        for id in ids {
            self.set_outputs_hidden(&id, hidden, cx);
        }
    }

    /// The kernel stops until the next run starts it.
    fn shut_down(&mut self, cx: &mut Context<Self>) {
        if let Some(kernel) = self.kernel.take() {
            std::thread::spawn(move || kernel.shutdown());
        }
        self.generation += 1;
        self.widgets.clear();
        self.requests.clear();
        self.queued.clear();
        self.state = KernelState::Off;
        cx.notify();
    }

    /// The line between two cells: hovered, it adds a code or Markdown cell there.
    fn insert_line(&self, after: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let c = *::ui::colors(cx);
        let key = after.map_or("top".to_owned(), |i| i.to_string());
        let chip = |label: &'static str, kind: CellKind, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("nb-ins-{label}-{key}")))
                .label(label)
                .icon("plus")
                .outline()
                .xsmall()
                // Solid, so the line under the chips doesn't show through them.
                .bg(c.document)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.insert_cell(after, kind.clone(), window, cx);
                }))
        };
        div()
            .id(SharedString::from(format!("nb-ins-{key}")))
            .group("nb-ins")
            .relative()
            .h(px(16.))
            .w_full()
            .child(
                div()
                    .absolute()
                    .left(px(12.))
                    .right(px(12.))
                    .top(px(8.))
                    .h(px(1.))
                    .bg(c.accent.opacity(0.5))
                    .invisible()
                    .group_hover("nb-ins", |s| s.visible()),
            )
            .child(
                div()
                    .absolute()
                    .top(px(-2.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .gap(px(6.))
                    .invisible()
                    .group_hover("nb-ins", |s| s.visible())
                    .child(chip("Code", CellKind::Code, cx))
                    .child(chip("Markdown", CellKind::Markdown, cx)),
            )
            .into_any_element()
    }

    /// The cell's menu (⋯): everything its header's buttons do, and more,
    /// each with its key (the registry's, in the mode in use).
    fn cell_menu(&self, id: &str, kind: CellKind, cx: &mut Context<Self>) -> AnyElement {
        use ::ui::menu::{DropdownMenu as _, MenuItem};
        let this = cx.entity().downgrade();
        let is_code = kind == CellKind::Code;
        let hidden = self.outputs_hidden(id);
        let scrolled = self.output_scrolled(id);
        let input_hidden = self.source_hidden(id);
        let id = id.to_owned();
        let keys: Rc<HashMap<&'static str, String>> = Rc::new(
            [
                "notebook::InsertAbove",
                "notebook::InsertBelow",
                "notebook::MoveCellsUp",
                "notebook::MoveCellsDown",
                "notebook::MakeCode",
                "notebook::MakeMarkdown",
                "notebook::MakeRaw",
                "notebook::CutCells",
                "notebook::CopyCells",
                "notebook::PasteBelow",
                "notebook::MergeBelow",
                "notebook::RunAbove",
                "notebook::RunBelow",
                "notebook::ToggleOutput",
                "notebook::ToggleOutputScrolling",
                "notebook::ToggleInput",
                "notebook::ClearOutputs",
                "notebook::DeleteCells",
            ]
            .into_iter()
            .filter_map(|a| crate::keymap::hint(a, cx).map(|k| (a, k)))
            .collect(),
        );
        Button::new(SharedString::from(format!("nb-menu-{id}")))
            .icon("ellipsis")
            .quiet()
            .xsmall()
            .tooltip("More")
            .dropdown_menu(move |menu, _, _| {
                // Each item makes this cell the only one selected, then acts.
                let item =
                    |label: &str, key: &'static str, f: Rc<dyn Fn(&mut NotebookView, &str, &mut Window, &mut Context<NotebookView>)>| {
                        let (this, id) = (this.clone(), id.clone());
                        let row = match keys.get(key).cloned() {
                            Some(shortcut) => {
                                let label = SharedString::from(label.to_owned());
                                MenuItem::element(move |_, cx| {
                                    let muted = ::ui::colors(cx).muted_foreground;
                                    div()
                                        .flex()
                                        .w_full()
                                        .gap(px(16.))
                                        .child(label.clone())
                                        .child(div().ml_auto().text_color(muted).child(shortcut.clone()))
                                })
                            }
                            None => MenuItem::new(label.to_owned()),
                        };
                        row.on_click(move |_, window, cx| {
                            let _ = this.update(cx, |v, cx| {
                                v.active = Some(id.clone());
                                v.anchor = None;
                                f(v, &id, window, cx);
                                cx.notify();
                            });
                        })
                    };
                let dispatch = |name: &'static str| -> Rc<dyn Fn(&mut NotebookView, &str, &mut Window, &mut Context<NotebookView>)> {
                    Rc::new(move |_, _, window, cx| {
                        let _ = crate::vim_mode::dispatch(name, window, cx);
                    })
                };
                let mut menu = menu
                    .item(item("Insert cell above", "notebook::InsertAbove", dispatch("notebook::InsertAbove")))
                    .item(item("Insert cell below", "notebook::InsertBelow", dispatch("notebook::InsertBelow")))
                    .separator()
                    .item(item("Move up", "notebook::MoveCellsUp", Rc::new(|v, id, window, cx| v.move_cell(id, -1, window, cx))))
                    .item(item("Move down", "notebook::MoveCellsDown", Rc::new(|v, id, window, cx| v.move_cell(id, 1, window, cx))));
                for (label, key, to) in [
                    ("Make code", "notebook::MakeCode", CellKind::Code),
                    ("Make Markdown", "notebook::MakeMarkdown", CellKind::Markdown),
                    ("Make raw", "notebook::MakeRaw", CellKind::Raw),
                ] {
                    if to != kind {
                        menu = menu.item(item(label, key, Rc::new(move |v, id, window, cx| v.set_kind(id, to.clone(), window, cx))));
                    }
                }
                menu = menu
                    .separator()
                    .item(item("Cut cell", "notebook::CutCells", dispatch("notebook::CutCells")))
                    .item(item("Copy cell", "notebook::CopyCells", dispatch("notebook::CopyCells")))
                    .item(item("Paste cells below", "notebook::PasteBelow", dispatch("notebook::PasteBelow")))
                    .item(item("Merge with the cell below", "notebook::MergeBelow", dispatch("notebook::MergeBelow")))
                    .item(item(
                        if input_hidden { "Show input" } else { "Hide input" },
                        "notebook::ToggleInput",
                        Rc::new(move |v, id, _, cx| v.set_source_hidden(id, !input_hidden, cx)),
                    ));
                if is_code {
                    menu = menu
                        .separator()
                        .item(item("Run cells above", "notebook::RunAbove", dispatch("notebook::RunAbove")))
                        .item(item("Run this cell and below", "notebook::RunBelow", dispatch("notebook::RunBelow")))
                        .separator()
                        .item(item(
                            if hidden { "Show outputs" } else { "Hide outputs" },
                            "notebook::ToggleOutput",
                            Rc::new(move |v, id, _, cx| v.set_outputs_hidden(id, !hidden, cx)),
                        ))
                        .item(item(
                            if scrolled { "Show outputs in full" } else { "Scroll long outputs" },
                            "notebook::ToggleOutputScrolling",
                            Rc::new(move |v, id, _, cx| v.set_output_scrolled(id, !scrolled, cx)),
                        ))
                        .item(item("Clear outputs", "notebook::ClearOutputs", Rc::new(|v, id, _, cx| v.clear_cell_outputs(id, cx))));
                }
                menu.separator().item(item("Delete", "notebook::DeleteCells", Rc::new(|v, id, window, cx| v.delete_cell(id, window, cx))))
            })
            .into_any_element()
    }

    /// A cell (round 1 design B): Markdown shows rendered, without a frame;
    /// code, raw (and Markdown being edited) is a card with a slim header
    /// (▶ or ■, the count, ✓ and the time or a live timer, the tools) and
    /// its outputs in the card's footer. In command mode the active cell
    /// (and the rest of the selection) has an accent edge and border.
    fn cell_element(&self, index: usize, width: Pixels, narrow: bool, command: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = *::ui::colors(cx);
        let cell = &self.notebook.cells[index];
        let Some(view) = self.cell_view(&cell.id) else { return div().into_any_element() };
        let id = cell.id.clone();
        let active = self.active.as_deref() == Some(id.as_str());
        let selection = self.selection();
        // Marked in command mode: the active cell, and the other selected ones more softly.
        let marked = command && selection.contains(&index) && (active || selection.len() > 1);
        let mark = if active { c.accent } else { c.accent.opacity(0.55) };
        let is_code = cell.kind == CellKind::Code;
        let kind = cell.kind.clone();
        let content_width = (width - px(26.)).max(px(120.));
        let select = id.clone();
        // A press on the cell (not in its editor, which takes it itself)
        // makes it active; from command mode or another cell's editor it
        // selects it in command mode, as JupyterLab's prompt area does.
        let on_select = cx.listener(move |this, _: &MouseDownEvent, window, cx| {
            let elsewhere = this.focus_handle.is_focused(window)
                || this.cells.iter().any(|v| v.id != select && v.editor.read(cx).focus_handle(cx).is_focused(window));
            if elsewhere {
                if let Some(index) = this.index_of(&select) {
                    this.anchor = None;
                    this.active = this.notebook.cells.get(index).map(|c| c.id.clone());
                    this.enter_command(window, cx);
                }
            } else if this.active.as_deref() != Some(select.as_str()) {
                this.active = Some(select.clone());
                cx.notify();
            }
        });
        let edge =
            |d: Stateful<Div>| d.relative().when(marked, |d| d.child(div().absolute().left_0().top_0().bottom_0().w(px(3.)).bg(mark)));
        // Markdown, rendered: no frame; a double-click edits it.
        if kind == CellKind::Markdown && !self.editing.contains(&id) && !cell.source.trim().is_empty() {
            let edit = id.clone();
            return edge(
                div()
                    .id(SharedString::from(format!("nb-md-{id}")))
                    .px(px(10.))
                    .py(px(2.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if marked {
                        mark
                    } else if active {
                        c.ring.opacity(0.35)
                    } else {
                        transparent_black()
                    })
                    .overflow_hidden()
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, on_select)
                    .child(self.markdown_element(format!("cell:{id}"), &cell.source, content_width, cx))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() >= 2 {
                            this.editing.insert(edit.clone());
                            this.focus_cell(&edit.clone(), window, cx);
                        }
                    })),
            )
            .into_any_element();
        }
        let queued = self.queued.iter().position(|q| *q == id);
        let running = queued == Some(0) && matches!(self.state, KernelState::Busy);
        let timing = self.timings.get(&id).copied();
        // The header's state: running, waiting, ✓/✗ and the time, or not run.
        let status: AnyElement = if kind == CellKind::Markdown {
            div().text_color(c.muted_foreground).child("Markdown").into_any_element()
        } else if kind == CellKind::Raw {
            div().text_color(c.muted_foreground).child("Raw").into_any_element()
        } else if running {
            let elapsed = timing.map(|t| t.started.elapsed()).unwrap_or_default();
            div().text_color(c.accent).child(format!("Running · {}", took_text(elapsed))).into_any_element()
        } else if queued.is_some() {
            div().text_color(c.muted_foreground).child("Waiting").into_any_element()
        } else if self.aborted.contains(&id) {
            div().text_color(c.warning).child("Not run").into_any_element()
        } else if let Some(Timing { took: Some(took), failed, .. }) = timing {
            div()
                .flex()
                .gap(px(4.))
                .text_color(if failed { c.danger } else { c.success })
                .child(if failed { "✗" } else { "✓" })
                .child(div().text_color(c.muted_foreground).child(took_text(took)))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let count = match (queued, cell.execution_count) {
            (Some(_), _) => "[*]".to_owned(),
            (None, Some(n)) => format!("[{n}]"),
            (None, None) => "[ ]".to_owned(),
        };
        let run_id = id.clone();
        let play = if running {
            Button::new(SharedString::from(format!("nb-stop-{id}")))
                .icon("square")
                .quiet()
                .xsmall()
                .text_color(c.danger)
                .tooltip("Stop")
                .on_click(cx.listener(|this, _, _, _| this.interrupt()))
                .into_any_element()
        } else if is_code {
            Button::new(SharedString::from(format!("nb-run-{id}")))
                .icon("play")
                .quiet()
                .xsmall()
                .when(active, |b| b.text_color(c.accent))
                .tooltip_with(Tip::new("Run").shortcut("⇧↵"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active = Some(run_id.clone());
                    this.run(&run_id.clone(), cx);
                }))
                .into_any_element()
        } else if kind == CellKind::Markdown {
            let done = id.clone();
            Button::new(SharedString::from(format!("nb-done-{id}")))
                .icon("check")
                .quiet()
                .xsmall()
                .tooltip_with(Tip::new("Show rendered").shortcut("⇧↵"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.editing.remove(&done);
                    cx.notify();
                }))
                .into_any_element()
        } else {
            div().w(px(4.)).into_any_element()
        };
        let (up, down, kind_id, delete) = (id.clone(), id.clone(), id.clone(), id.clone());
        let tools = div()
            .ml_auto()
            .flex()
            .items_center()
            .gap(px(1.))
            .invisible()
            .when(active, |d| d.visible())
            .group_hover("nb-cell", |s| s.visible())
            .when(!narrow, |d| {
                d.child(
                    Button::new(SharedString::from(format!("nb-up-{id}")))
                        .icon("arrow-up")
                        .quiet()
                        .xsmall()
                        .tooltip_with(keymap_tip("Move up", "notebook::MoveCellsUp", cx))
                        .on_click(cx.listener(move |this, _, window, cx| this.move_cell(&up.clone(), -1, window, cx))),
                )
                .child(
                    Button::new(SharedString::from(format!("nb-down-{id}")))
                        .icon("arrow-down")
                        .quiet()
                        .xsmall()
                        .tooltip_with(keymap_tip("Move down", "notebook::MoveCellsDown", cx))
                        .on_click(cx.listener(move |this, _, window, cx| this.move_cell(&down.clone(), 1, window, cx))),
                )
                .child(
                    Button::new(SharedString::from(format!("nb-kind-{id}")))
                        .icon(if is_code { "pilcrow" } else { "code" })
                        .quiet()
                        .xsmall()
                        .tooltip_with(if is_code {
                            keymap_tip("Make Markdown", "notebook::MakeMarkdown", cx)
                        } else {
                            keymap_tip("Make code", "notebook::MakeCode", cx)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_kind(&kind_id.clone(), if is_code { CellKind::Markdown } else { CellKind::Code }, window, cx)
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("nb-delete-{id}")))
                        .icon("trash")
                        .quiet()
                        .xsmall()
                        .tooltip_with(keymap_tip("Delete cell", "notebook::DeleteCells", cx))
                        .on_click(cx.listener(move |this, _, window, cx| this.delete_cell(&delete.clone(), window, cx))),
                )
            })
            .child(self.cell_menu(&id, kind.clone(), cx));
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(30.))
            .pl(px(if marked { 7. } else { 4. }))
            .pr(px(4.))
            .border_b_1()
            .border_color(c.border)
            .bg(c.surface_sunken.opacity(0.6))
            .text_size(px(11.5))
            .text_color(c.muted_foreground)
            .child(play)
            .when(is_code, |d| d.child(div().font_family(SharedString::from(crate::code::MONO)).text_size(px(11.)).child(count)))
            .child(status)
            .child(tools);
        // The input, or a line saying it's hidden (`jupyter.source_hidden`).
        let input: AnyElement = if self.source_hidden(&id) {
            let show = id.clone();
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .py(px(4.))
                .text_size(px(11.5))
                .text_color(c.muted_foreground)
                .child(format!("{} lines hidden", cell.source.split('\n').count()))
                .child(
                    Button::new(SharedString::from(format!("nb-show-input-{show}")))
                        .label("Show")
                        .link()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.set_source_hidden(&show.clone(), false, cx))),
                )
                .into_any_element()
        } else {
            div().py(px(2.)).child(view.editor.clone()).into_any_element()
        };
        // Outputs, in the card's footer (folded away when hidden); long
        // ones scroll in a bounded area that follows their end.
        let hidden = self.outputs_hidden(&id);
        let outputs: Vec<AnyElement> = if hidden {
            Vec::new()
        } else {
            cell.outputs.iter().enumerate().map(|(i, output)| self.output_with_tools(&id, i, output, content_width, &c, cx)).collect()
        };
        let scrolled = !outputs.is_empty() && self.output_scrolled(&id);
        let prompt = self.input.as_ref().filter(|p| p.cell == id).map(|p| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().font_family(SharedString::from(crate::code::MONO)).text_size(px(12.5)).child(p.prompt.clone()))
                .child(div().flex_1().child(TextField::input(&p.field)))
        });
        let footer = (!outputs.is_empty() || prompt.is_some() || (hidden && !cell.outputs.is_empty())).then(|| {
            let show = id.clone();
            let body: AnyElement = if scrolled {
                self.scrolled_outputs(&id, &cell.outputs, outputs, content_width, cx)
            } else {
                div().flex().flex_col().gap(px(6.)).children(outputs).into_any_element()
            };
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(c.border)
                .bg(c.surface_sunken)
                .child(body)
                .children(prompt)
                .when(hidden && !cell.outputs.is_empty(), |d| {
                    d.child(
                        div().flex().child(
                            Button::new(SharedString::from(format!("nb-show-{show}")))
                                .label(format!(
                                    "{} hidden · Show",
                                    if cell.outputs.len() == 1 { "1 output".to_owned() } else { format!("{} outputs", cell.outputs.len()) }
                                ))
                                .link()
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| this.set_outputs_hidden(&show.clone(), false, cx))),
                        ),
                    )
                })
        });
        edge(
            div()
                .id(SharedString::from(format!("nb-cell-{id}")))
                .group("nb-cell")
                .flex()
                .flex_col()
                .rounded(px(9.))
                .border_1()
                .border_color(if marked {
                    mark
                } else if active {
                    c.ring.opacity(0.55)
                } else {
                    c.border
                })
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, on_select)
                .child(header)
                .child(input)
                .children(footer),
        )
        .into_any_element()
    }

    /// A cell's outputs in a bounded area that scrolls (JupyterLab's
    /// scrolled outputs, on by default here) and keeps to its end while
    /// they grow: scrolling up lets go, back at the end it follows again
    /// (`ops::Follow`, T3 Code's chat). It does nothing while nothing
    /// changes: the end is set only when the outputs did.
    fn scrolled_outputs(
        &self,
        id: &str,
        outputs: &[Value],
        children: Vec<AnyElement>,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = *::ui::colors(cx);
        let (handle, following) = {
            let mut areas = self.out_scroll.borrow_mut();
            let area = areas.entry(id.to_owned()).or_default();
            if area.follow.pin(&mut area.seen, ops::outputs_signature(outputs, f32::from(width))) {
                area.handle.scroll_to_bottom();
            }
            (area.handle.clone(), area.follow.following)
        };
        let (wheel_id, wheel) = (id.to_owned(), handle.clone());
        let latest = id.to_owned();
        let engaged = self.out_engaged.as_deref() == Some(id);
        let (engage, release) = (id.to_owned(), id.to_owned());
        div()
            .id(SharedString::from(format!("nb-outs-{id}")))
            .relative()
            // A click into the area lets it take the wheel; a click anywhere
            // else gives the wheel back to the notebook.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if this.out_engaged.as_deref() != Some(engage.as_str()) {
                        this.out_engaged = Some(engage.clone());
                        cx.notify();
                    }
                }),
            )
            .when(engaged, |d| {
                d.on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                    if this.out_engaged.as_deref() == Some(release.as_str()) {
                        this.out_engaged = None;
                        cx.notify();
                    }
                }))
            })
            // The area's own scrolling ran first (it is drawn later, so it
            // hears the wheel first): `before` is where it was. Once clicked
            // into, it keeps the wheel even at its edge, as every scroll area
            // does (gpui-fast's twenty-fifth patch), so the notebook doesn't
            // scroll with it. Before that the wheel passes through it
            // (twenty-seventh patch) and it doesn't move.
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, window, cx| {
                if this.out_engaged.as_deref() != Some(wheel_id.as_str()) {
                    return;
                }
                let delta = f32::from(event.delta.pixel_delta(window.line_height()).y);
                let max = f32::from(wheel.max_offset().y);
                let before = -f32::from(wheel.offset().y) + delta;
                let mut areas = this.out_scroll.borrow_mut();
                let Some(area) = areas.get_mut(&wheel_id) else { return };
                let was = area.follow.following;
                area.follow.wheel(before, delta, max);
                if area.follow.following != was {
                    drop(areas);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .id(SharedString::from(format!("nb-outs-scroll-{id}")))
                    .max_h(px(SCROLLED_HEIGHT))
                    .overflow_y_scroll()
                    .scroll_wheel_passthrough(!engaged)
                    .track_scroll(&handle)
                    .child(div().flex().flex_col().gap(px(6.)).pr(px(8.)).children(children)),
            )
            .vertical_scrollbar(&handle)
            .when(!following, |d| {
                d.child(
                    div().absolute().right(px(10.)).bottom(px(4.)).child(
                        Button::new(SharedString::from(format!("nb-latest-{latest}")))
                            .icon("arrow-down")
                            .label("Latest")
                            .outline()
                            .xsmall()
                            .bg(c.surface)
                            .tooltip("Scroll to the end and follow it")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(area) = this.out_scroll.borrow_mut().get_mut(&latest) {
                                    area.follow = ops::Follow::default();
                                    area.seen = 0;
                                }
                                cx.notify();
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    /// An output with its tools on hover: copy its text, hide the cell's
    /// outputs, clear them.
    fn output_with_tools(
        &self,
        cell: &str,
        index: usize,
        output: &Value,
        width: Pixels,
        c: &::ui::Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = output_text(output);
        let (hide, clear) = (cell.to_owned(), cell.to_owned());
        let group = SharedString::from(format!("nb-out-{cell}-{index}"));
        let tools = div()
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(6.))
            .bg(c.surface)
            .border_1()
            .border_color(c.border)
            .invisible()
            .group_hover(group.clone(), |s| s.visible())
            .children(text.map(|text| {
                Button::new(SharedString::from(format!("nb-copy-{cell}-{index}"))).icon("copy").quiet().xsmall().tooltip("Copy").on_click(
                    cx.listener(move |_, _, _, cx| {
                        super::service::copy(text.clone(), cx);
                        cx.emit(CodePaneEvent::Notice("Copied the output.".into()));
                    }),
                )
            }))
            .child(
                Button::new(SharedString::from(format!("nb-hide-{cell}-{index}")))
                    .icon("chevron-up")
                    .quiet()
                    .xsmall()
                    .tooltip("Hide outputs")
                    .on_click(cx.listener(move |this, _, _, cx| this.set_outputs_hidden(&hide.clone(), true, cx))),
            )
            .child(
                Button::new(SharedString::from(format!("nb-clear-{cell}-{index}")))
                    .icon("x")
                    .quiet()
                    .xsmall()
                    .tooltip("Clear outputs")
                    .on_click(cx.listener(move |this, _, _, cx| this.clear_cell_outputs(&clear.clone(), cx))),
            );
        div().group(group).relative().child(self.output_element(cell, index, output, width, c, cx)).child(tools).into_any_element()
    }

    fn make_input(&mut self, cell: String, prompt: String, window: &mut Window, cx: &mut Context<Self>) {
        let text = Rc::new(RefCell::new(String::new()));
        let typed = text.clone();
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            let mut input = ::ui::TextInput::new("Type an answer, then Return", "", window, cx, move |value, _, _| {
                *typed.borrow_mut() = value;
            });
            let answer = text.clone();
            input.on_key(move |key, _, cx| {
                if !matches!(key, ::ui::InputKey::Enter { .. }) {
                    return false;
                }
                let value = answer.borrow().clone();
                let _ = weak.update(cx, |this, cx| {
                    if let Some(kernel) = &this.kernel {
                        kernel.input_reply(&value);
                    }
                    this.input = None;
                    cx.notify();
                });
                true
            });
            input
        });
        ::ui::focus_input(&field, window, cx);
        self.input = Some(InputPrompt { cell, prompt, field });
    }
}

impl Render for NotebookView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_widgets(window, cx);
        self.web_seen.borrow_mut().clear();
        if let Some((cell, prompt)) = self.pending_input.take() {
            self.make_input(cell, prompt, window, cx);
        }
        if let Some(notebook) = self.pending_adopt.take() {
            self.adopt(notebook, window, cx);
        }
        let c = *::ui::colors(cx);
        let command = self.focus_handle.is_focused(window);
        let width_cell = self.width.clone();
        // Narrow panes: tighter margins, icons for labels, tools in ⋯.
        let narrow = f32::from(self.width.get()) < NARROW;
        let margin = if narrow { 8. } else { 20. };
        let column = (self.width.get() - px(margin * 2.)).min(px(1000.)).max(px(200.));
        // The scrolled list's children: the cells are its items, so a cell
        // can be scrolled into view (`reveal`).
        let mut items: Vec<AnyElement> = vec![div().h(px(10.)).into_any_element()];
        let mut first_cell = 0;
        if let Some(error) = &self.unreadable {
            items.push(
                div()
                    .w(column)
                    .child(Callout::new(error.clone()).title("This notebook can’t be read.").tone(Tone::Warning))
                    .into_any_element(),
            );
        } else {
            if let Some(problem) = &self.problem {
                items.push(div().w(column).child(Callout::new(problem.clone()).title("Kernel").tone(Tone::Warning)).into_any_element());
            }
            first_cell = items.len();
            // Each cell with the line after it (hovered, it adds a cell there).
            for index in 0..self.notebook.cells.len() {
                let line = self.insert_line(Some(index), cx);
                items.push(
                    div()
                        .w(column)
                        .flex()
                        .flex_col()
                        .child(self.cell_element(index, column, narrow, command, cx))
                        .child(line)
                        .into_any_element(),
                );
            }
            items.push(
                div()
                    .w(column)
                    .pb(px(28.))
                    .flex()
                    .gap(px(8.))
                    .pt(px(6.))
                    .child(Button::new("nb-end-code").icon("plus").label("Code").outline().small().on_click(cx.listener(
                        |this, _, window, cx| {
                            this.insert_cell(None, CellKind::Code, window, cx);
                        },
                    )))
                    .child(Button::new("nb-end-markdown").icon("plus").label("Markdown").outline().small().on_click(cx.listener(
                        |this, _, window, cx| {
                            this.insert_cell(None, CellKind::Markdown, window, cx);
                        },
                    )))
                    .into_any_element(),
            );
        }
        if let Some(index) = self.reveal.take().and_then(|id| self.index_of(&id)) {
            self.scroll.scroll_to_item(first_cell + index);
        }
        // Pages for outputs not drawn this time (gone, or changed) close.
        {
            let seen = self.web_seen.borrow();
            self.web_outputs.borrow_mut().retain(|key, _| seen.contains(key));
        }
        let root = div()
            .key_context("Notebook")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(c.document)
            .text_color(c.document_foreground);
        self.key_handlers(root, cx)
            .on_action(cx.listener(|this, _: &RunCell, window, cx| this.run_selected(false, false, window, cx)))
            .on_action(cx.listener(|this, _: &RunCellAndAdvance, window, cx| this.run_selected(true, false, window, cx)))
            .on_action(cx.listener(|this, _: &RunCellAndInsert, window, cx| this.run_selected(false, true, window, cx)))
            .on_action(cx.listener(|this, _: &SaveNotebook, _, cx| this.save(cx)))
            // ⌘Z and ⇧⌘Z walk the notebook's timeline before a cell's own
            // history sees them (`undo_step`).
            .capture_action(cx.listener(|this, _: &super::editor::Undo, window, cx| {
                if this.undo_step(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &super::editor::Redo, window, cx| {
                if this.undo_step(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.toolbar(narrow, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(canvas(move |b, _, _| width_cell.set(b.size.width), |_, _, _, _| {}).absolute().size_full())
                    .child(
                        div()
                            .id("nb-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .items_center()
                            .children(items),
                    ),
            )
            .child(self.status.clone())
    }
}

impl Drop for NotebookView {
    /// The kernel shuts down off the UI thread (it waits up to a second);
    /// the joined file closes.
    fn drop(&mut self) {
        if let Some(joined) = self.joined.take() {
            joined.borrow_mut().close();
        }
        if let Some(kernel) = self.kernel.take() {
            std::thread::spawn(move || drop(kernel));
        }
    }
}
