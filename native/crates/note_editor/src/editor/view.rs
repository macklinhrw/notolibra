//! The live-preview note editor: a gpui view over `Model`, drawn by
//! `EditorElement`.
//!
//! Each change re-parses the note, recomputes the live-preview decorations
//! and splits them per line. A line is laid out again only when its text,
//! decorations or the column width change (layouts are cached by a
//! signature of those), so typing re-lays out one line. Every line's height
//! is known, which keeps scrolling stable: nothing pops into place.

use super::layout::{self, Backdrop, FragmentKind, LineDecorations, LineLayout, Metrics, SourceMap};
use super::model::{Model, Sel};
use gpui_kit::gpui;

mod incremental;
mod navigation;
mod view_state;
mod vim;

use super::theme::Theme;
use editor_core::{
    input::EditorCommand,
    selection::{EditorSelection, SelectionRange as CoreRange},
    state::EditorState,
    view::ViewHooks,
};
use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement,
    KeyContext, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, Render, ScrollWheelEvent,
    Style, Task, UTF16Selection, Window, actions, div, fill, point, prelude::*, px, quad, relative, size,
};
pub use incremental::refresh_counts;
use live_preview::{PreviewInput, SelectionRange, Widget};
use std::{collections::HashMap, ops::Range, rc::Rc, time::Duration};

actions!(
    note_editor,
    [
        CharLeft,
        CharRight,
        LineUp,
        LineDown,
        GroupLeft,
        GroupRight,
        Home,
        End,
        LineStart,
        LineEnd,
        DocStart,
        DocEnd,
        PageUp,
        PageDown,
        CopyBlockEmbed,
        ChooseBlockReference,
        ChooseBlockEmbed,
        SelectNextOccurrence,
        SelectSelectionMatches,
        OpenSearch,
        FindNext,
        FindPrevious,
        SelectCharLeft,
        SelectCharRight,
        SelectLineUp,
        SelectLineDown,
        SelectGroupLeft,
        SelectGroupRight,
        SelectHome,
        SelectEnd,
        SelectLineStart,
        SelectLineEnd,
        SelectDocStart,
        SelectDocEnd,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        SelectLine,
        SimplifySelection,
        Backspace,
        Delete,
        DeleteCharBackward,
        DeleteGroupBackward,
        DeleteGroupForward,
        DeleteLineBoundaryBackward,
        DeleteLineBoundaryForward,
        DeleteToLineEnd,
        Enter,
        ShiftEnter,
        InsertBlankLine,
        Tab,
        ShiftTab,
        IndentMore,
        IndentLess,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        UndoSelection,
        RedoSelection,
        ToggleBold,
        ToggleItalic,
        ToggleStrikethrough,
        ToggleHighlight,
        ToggleInlineCode,
        InsertLink,
    ]
);

const CONTEXT: &str = "NotolibraEditor";

/// The note pane's three views (`NoteActionItems.tsx`'s View submenu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    /// Formatting rendered while editing; syntax shows where the caret is.
    Live,
    /// Rendered, not editable.
    Reading,
    /// The raw Markdown.
    Source,
}

/// What the editor tells its pane.
#[derive(Clone, Debug)]
pub enum EditorEvent {
    /// The text changed (for autosave).
    Changed,
    /// A rendered link or tag was clicked.
    OpenLink { target: String, new_tab: bool },
    /// A chip's end button was pressed (`ChipWidget::action`): the chip at
    /// document offset `at`.
    ChipAction { at: u32 },
    /// Reveal in Files or Finder, from a link's or embed's right-click menu.
    /// A link's right-click menu row (`file_actions::link_rows`).
    LinkAction { target: String, action: crate::file_actions::LinkAction },
    /// An action failed; the pane shows why (`runtime.error`).
    Error(String),
    /// `/drawing` chose a new drawing for `from..to` (the command's text): the pane creates
    /// it and replaces that range with its embed (`replace_range`).
    NewDrawing { from: usize, to: usize },
    /// `/music`: the note pane makes a score and embeds it here.
    NewScore { from: usize, to: usize },
    /// `/artboard`: the note pane makes a new artboard and embeds it here.
    NewArtboard { from: usize, to: usize },
}

/// The page around the text column (`.document-scroll` and `.live-editor`).
const PAD_TOP: f32 = 32.;
const PAD_BOTTOM: f32 = 32. + 80.;
const PAD_LEFT: f32 = 32.;
const PAD_RIGHT: f32 = 16.;
/// `.live-editor` padding plus `.cm-content` padding.
const COLUMN_INSET: f32 = 8. + 2.;

/// A compact editor inside another view (the chat composer, D10 in
/// docs/native-chat.md): its own padding and type size, the full width,
/// no title. Everything else (typing, IME, undo, pairing, lists, `[[`
/// completion, live preview) is the note editor's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compact {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
    pub font_size: f32,
    pub line_height: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DragUnit {
    Char,
    Word,
    Line,
}

#[derive(Clone, Debug)]
struct Drag {
    origin: Point<Pixels>,
    anchor: Range<u32>,
    unit: DragUnit,
    /// A plain click stays a click until the pointer moves 4px: reveals can
    /// shift the layout under a still pointer (`pointer-selection.ts`).
    moved: bool,
    /// Mod-click added this range beside the others; dragging moves only it.
    add: bool,
    /// The selections as the press left them, which decide what live
    /// preview reveals until the button is released: revealing what the
    /// drag covers would move the text under the pointer, so the drag's
    /// next position would cover something else (an image embed collapsing
    /// to its one-line source and back flickered on every move; Macklin,
    /// October 22, 2026).
    reveal: Vec<Sel>,
    /// The main selection's head then.
    reveal_head: u32,
}

pub struct NoteEditor {
    focus_handle: FocusHandle,
    pub(super) model: Model,
    theme: Theme,
    metrics: Metrics,
    /// `--note-measure` (px), or `None` for the pane's width.
    measure: Option<f32>,
    /// Set for an editor inside another view (`Compact`).
    compact: Option<Compact>,
    /// The host sizes the editor to its content up to this height (a
    /// growing answer box, the chat composer).
    grows_to: Option<Pixels>,
    /// Atomic widgets over parts of the text that never reveal their source
    /// (the chat composer's context chips, D10), from the text.
    chips: Option<Rc<dyn Fn(&str) -> Vec<(Range<u32>, Widget)>>>,
    /// `mathRendering`, `mathCompletion` and `mathEditPreview`, which add
    /// or leave out whole extensions in `MarkdownEditor`.
    math_switches: note_model::settings::MathSwitches,

    /// Derived from the model, refreshed lazily before painting.
    parsed_version: Option<u64>,
    decorated: Option<(u64, Vec<Sel>, bool)>,
    lines: Vec<Range<u32>>,
    line_decorations: Vec<LineDecorations>,
    layouts: Vec<Rc<LineLayout>>,
    cache: HashMap<u64, Rc<LineLayout>>,
    /// What `layouts` were laid out from: each line's range and decorations,
    /// the text and the width.
    laid_out_lines: Vec<Range<u32>>,
    laid_out_decorations: Vec<LineDecorations>,
    laid_out_text: std::sync::Arc<str>,
    laid_out_width: Pixels,
    laid_out_valid: bool,
    tops: Vec<Pixels>,
    total_height: Pixels,
    layout_width: Pixels,
    atomic: Vec<Range<u32>>,
    /// What decorations depend on beyond their block, for the decorated
    /// text; the tree they were made from; and what folds and bullet focus
    /// hid then (`incremental`).
    doc_cx: live_preview::DocContext,
    decorated_tree: Option<std::sync::Arc<markdown::Tree>>,
    decorated_hidden: incremental::Hidden,
    /// Bullet focus (`focusState`): the focused item or section and its
    /// breadcrumbs.
    focus: note_model::focus::FocusState,
    /// The breadcrumbs' layout (header-relative) and height.
    crumb_layout: Option<(Pixels, Vec<Crumb>)>,
    /// Folding (`foldingState`): regions and which are collapsed.
    folds: note_model::folding::FoldState,
    /// The open `[[`/`#` completion, the query Escape dismissed, and the
    /// catalogs it matches against.
    completion: Option<super::completion::Completion>,
    /// Focus as the picker last saw it.
    completion_focus: bool,
    dismissed: Option<String>,
    /// Shared by every note pane on the vault (`note_pane::catalog`).
    wiki_files: std::sync::Arc<Vec<note_model::completion::WikiFile>>,
    tags: Vec<note_model::tags::TagOption>,
    /// Notes' creation times and the workspace's open notes, ranking the
    /// `[[` and `#` suggestions as `completionRanking` does.
    created: std::sync::Arc<std::collections::HashMap<String, f64>>,
    open_notes: crate::note_pane::OpenNotes,
    /// The table whose source the user asked to see (by clicking a cell),
    /// while the caret stays inside it (`revealTable`).
    revealed_table: Option<u32>,
    /// A table cell being edited in place.
    cell: Option<super::cell_editor::CellEditor>,
    /// A drag selecting in the edited cell: what the press selected (a
    /// caret, or a double click's word), kept while dragging.
    cell_drag: Option<std::ops::Range<usize>>,
    /// Decorations of Markdown snippets (cells, callout bodies) by text.
    snippets: HashMap<String, Rc<Vec<LineDecorations>>>,
    /// Loaded media for embeds (`super::media`).
    pub(super) media: super::media::MediaCache,
    /// Chevrons to draw, by line index: (anchor, kind, collapsed).
    fold_controls: HashMap<usize, Vec<(u32, note_model::folding::FoldKind, bool)>>,
    /// Code-block colours by language and block text.
    token_cache: HashMap<(code_highlight::Language, u64), Rc<Vec<(Range<usize>, code_highlight::TokenClass)>>>,
    /// Languages whose grammars this editor had compiled on a background
    /// thread, and those of them it has seen finish (`code_tokens_in`).
    preloading: std::collections::HashSet<code_highlight::Language>,
    ready_languages: std::collections::HashSet<code_highlight::Language>,

    /// Geometry from the last paint (window coordinates).
    bounds: Bounds<Pixels>,
    text_origin: Point<Pixels>,
    scroll_y: Pixels,
    /// The scroll keys' motion (`app_core::key_scroll`): ⌃E ⌃Y ⌃D ⌃U, `zz`,
    /// and Reading view's `j` `k` `d` `u`.
    key_scroll: app_core::key_scroll::KeyScroll,
    autoscroll: bool,

    /// The note's title (its file name), drawn above the text like the
    /// Electron note page's `.note-inline-title`.
    title: Option<gpui::SharedString>,
    /// A view drawn above the text in place of the title (the note's
    /// `NoteProperties`: title field and Properties), scrolling with it, and
    /// its height at the last layout.
    header: Option<gpui::AnyView>,
    header_size: Pixels,
    /// A view drawn below the text (the note's Linked and Unlinked
    /// mentions, as `NotePane.tsx` places them after the document), its
    /// height at the last layout, and whether it changed since. It is laid
    /// out only while on screen or changed, so typing far above it costs
    /// nothing.
    footer: Option<gpui::AnyView>,
    footer_size: Pixels,
    footer_stale: bool,
    /// A position to show once laid out: at the top of the view
    /// (`openMention`'s `outlineLocation`) or centred (a link's fragment,
    /// `navigation`).
    navigate: Option<navigation::Navigation>,
    /// The list guide under the pointer, drawn in the link colour
    /// (`foldGuideHover`).
    hovered_guide: Option<u32>,
    /// What the last right-click was on: the innermost focus target at the
    /// pointer, or under the bullet clicked (NoteDocument's `menu.target`).
    menu_target: Option<note_model::focus::FocusTarget>,
    /// Where that right-click was, for verification runs.
    menu_point: Option<Point<Pixels>>,
    /// The file link or embed that right-click was on, as a link target
    /// (its menu's Reveal in Files and Reveal in Finder).
    menu_link: Option<String>,
    /// The menu's block position and selection end (`menu.position`,
    /// `menu.selectionTo`): the selection when there is one, else the click.
    menu_position: Option<(usize, Option<usize>)>,
    /// The "Collapse till" dialog's last choice (`visibleLevels`, 2 at first).
    visible_levels: usize,
    /// The math `\command` completion (CodeMirror's autocomplete: opens as
    /// a command is typed, Escape closes it until the next typed text), its
    /// selected option, and whether the last edit was typed text.
    math_completion: Option<(editor_core::math::MathCompletion, usize)>,
    math_completion_closed: bool,
    typed: bool,
    /// Rendered formulas.
    math_cache: super::math::MathCache,
    /// Rendered Mermaid diagrams.
    diagrams: super::diagram::DiagramCache,
    /// Whether the note's last refresh found music (`lilypond` fences).
    has_music: bool,
    /// Scores embedded live (`![[Song.ly]]`), by vault path: each its
    /// score editor, laid out and painted in its embed's box.
    live_scores: std::collections::HashMap<String, (Entity<score_editor::ScoreEditor>, gpui::Subscription)>,
    /// A score to focus, in note input, once its editor exists (`/music`).
    live_focus: Option<String>,
    /// Piano recordings' rolls (`midi-notes` blocks), by their block's key.
    rolls: std::collections::HashMap<u64, (Entity<score_editor::roll::Roll>, gpui::Subscription)>,
    /// `mathEditPreview`: the formula being edited, typeset after a 180 ms
    /// pause and shown above the caret until the next edit or move.
    math_preview: Option<std::sync::Arc<super::math::MathLayout>>,
    _math_preview_timer: Option<gpui::Task<()>>,
    math_preview_pending: Option<(String, bool)>,
    /// Brackets matched at the carets (`bracketMatching`, which
    /// `basicSetup` turns on): ranges and whether each pair matched.
    brackets: Vec<(Range<u32>, bool)>,
    /// The search panel (`@codemirror/search`), its query (kept while the
    /// panel is closed, as `searchState` is), and its subscription.
    search_panel: Option<Entity<super::search_panel::SearchPanel>>,
    search_query: editor_core::search::SearchQuery,
    _search_subscription: Option<gpui::Subscription>,
    /// The `/` command menu and the query Escape dismissed.
    slash: Option<super::slash_menu::SlashMenu>,
    slash_dismissed: String,
    /// The block chooser (`pick`): its preserved range and the open picker.
    pub(super) block_chooser: super::block_chooser::ChooserState,
    /// The `@` mention popup (`reminderMentions`), the `kind:from` Escape
    /// dismissed, and the `@reminder` draft being composed (`composing`),
    /// committed when the caret leaves it.
    mention: Option<super::reminder_menu::ReminderMenu>,
    mention_dismissed: String,
    composing: Option<usize>,
    mode: ViewMode,

    marked: Option<Range<u32>>,
    goal_x: Option<Pixels>,
    drag: Option<Drag>,
    /// A scrollbar thumb drag: pointer y and scroll offset at its start.
    thumb_drag: Option<(Pixels, Pixels)>,
    cursor_visible: bool,
    blink_epoch: usize,
    _blink: Option<Task<()>>,
    was_focused: bool,
    /// Vim mode's prompt, message, highlight and host settings (the engine
    /// is the model's; `vim`).
    vim: vim::VimState,
}

impl EventEmitter<EditorEvent> for NoteEditor {}

impl Focusable for NoteEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl NoteEditor {
    pub fn new(text: String, cx: &mut Context<Self>) -> Self {
        let theme = Theme::current(cx);
        // A theme or typography change re-lays the text out in place.
        cx.observe_global::<crate::appearance::Appearance>(|editor, cx| editor.appearance_changed(cx)).detach();
        let mut editor = NoteEditor {
            focus_handle: cx.focus_handle(),
            model: Model::new(text),
            theme,
            metrics: Metrics::default(),
            measure: Some(700.),
            compact: None,
            grows_to: None,
            chips: None,
            math_switches: Default::default(),
            parsed_version: None,
            decorated: None,
            lines: Vec::new(),
            line_decorations: Vec::new(),
            layouts: Vec::new(),
            cache: HashMap::new(),
            laid_out_lines: Vec::new(),
            laid_out_decorations: Vec::new(),
            laid_out_text: std::sync::Arc::from(""),
            laid_out_width: px(0.),
            laid_out_valid: false,
            tops: Vec::new(),
            total_height: px(0.),
            layout_width: px(0.),
            atomic: Vec::new(),
            doc_cx: Default::default(),
            decorated_tree: None,
            decorated_hidden: Default::default(),
            folds: Default::default(),
            focus: Default::default(),
            crumb_layout: None,
            completion: None,
            revealed_table: None,
            cell: None,
            cell_drag: None,
            snippets: HashMap::new(),
            media: Default::default(),
            completion_focus: false,
            dismissed: None,
            wiki_files: Default::default(),
            tags: Vec::new(),
            created: Default::default(),
            open_notes: Default::default(),
            fold_controls: HashMap::new(),
            token_cache: HashMap::new(),
            preloading: Default::default(),
            ready_languages: Default::default(),
            bounds: Bounds::default(),
            text_origin: Point::default(),
            scroll_y: px(0.),
            key_scroll: Default::default(),
            autoscroll: false,
            title: None,
            header: None,
            header_size: px(0.),
            footer: None,
            footer_size: px(0.),
            footer_stale: false,
            navigate: None,
            hovered_guide: None,
            menu_target: None,
            menu_point: None,
            menu_link: None,
            menu_position: None,
            visible_levels: 2,
            slash: None,
            slash_dismissed: String::new(),
            search_panel: None,
            search_query: Default::default(),
            _search_subscription: None,
            block_chooser: Default::default(),
            math_completion: None,
            math_completion_closed: false,
            typed: false,
            brackets: Vec::new(),
            math_cache: super::math::MathCache::new(),
            diagrams: Default::default(),
            has_music: false,
            live_scores: Default::default(),
            live_focus: None,
            rolls: Default::default(),
            math_preview: None,
            _math_preview_timer: None,
            math_preview_pending: None,
            mention: None,
            mention_dismissed: String::new(),
            composing: None,
            mode: ViewMode::Live,
            marked: None,
            goal_x: None,
            drag: None,
            thumb_drag: None,
            cursor_visible: true,
            blink_epoch: 0,
            _blink: None,
            was_focused: false,
            vim: Default::default(),
        };
        Self::register_vim(&editor.focus_handle, cx.weak_entity());
        editor.apply_settings(cx);
        editor
            .math_cache
            .set_error_style(super::math::ErrorStyle { body_family: editor.theme.body_family.clone(), warning: ::ui::colors(cx).warning });
        editor
    }

    /// The editor settings (pairing, the math aids) and the view's type
    /// sizes, from the note typography settings
    /// (`noteStyle`) or, in Markdown source, `.cm-editor { font: 14px/1.95
    /// 'SF Mono' }`, whose 1.95 loses to CodeMirror's `.cm-scroller {
    /// line-height: 1.4 }`. Live preview's code lines keep `.lp-code-line`'s
    /// 16px/1.5; Reading view's are `.markdown code`'s .85em on the note's
    /// line height.
    fn apply_settings(&mut self, cx: &App) {
        let settings = crate::appearance::settings(cx);
        let source = self.mode == ViewMode::Source;
        self.metrics.reading = self.mode == ViewMode::Reading;
        self.metrics.source = source;
        if source {
            self.metrics.font_size = px(14.);
            self.metrics.line_height = px(14. * 1.4);
            self.metrics.code_font_size = px(14.);
            self.metrics.code_line_height = px(14. * 1.4);
        } else if self.mode == ViewMode::Reading {
            self.metrics.font_size = px(settings.font_size);
            self.metrics.line_height = px(settings.font_size * settings.line_height);
            // `.markdown code { font: .85em/1.5 'SF Mono' }`, which `pre code`
            // keeps; its lines stand on the `pre`'s strut, the note's line height.
            self.metrics.code_font_size = px(settings.font_size * 0.85);
            self.metrics.code_line_height = self.metrics.line_height;
        } else {
            self.metrics.font_size = px(settings.font_size);
            self.metrics.line_height = px(settings.font_size * settings.line_height);
            self.metrics.code_font_size = px(16.);
            self.metrics.code_line_height = px(24.);
        }
        self.measure = settings.measure();
        if let Some(compact) = self.compact {
            self.metrics.font_size = px(compact.font_size);
            self.metrics.line_height = px(compact.line_height);
            self.metrics.code_font_size = px(compact.font_size * 0.9);
            self.metrics.code_line_height = px(compact.line_height);
            self.measure = None;
        }
        // The editor settings: pairing and the math aids. A compact editor
        // (the chat's composer) has no math: `$` there names a skill.
        let math = if self.compact.is_some() {
            note_model::settings::MathSwitches {
                rendering: false,
                snippets: false,
                auto_expand: false,
                completion: false,
                edit_preview: false,
                pairs: false,
                auto_fraction: false,
                auto_subscript: false,
                matrix_shortcuts: false,
                tab_out: false,
                bracket_matching: false,
                selection_shortcuts: false,
            }
        } else {
            settings.math
        };
        self.math_switches = math;
        self.model.configure(settings.auto_pair, &math);
    }

    /// The theme or typography changed: take the new colours and sizes and
    /// lay every line out again, keeping the text, selection, history and
    /// scroll position.
    fn appearance_changed(&mut self, cx: &mut Context<Self>) {
        let theme = Theme::current(cx);
        let (metrics, measure) = (self.metrics, self.measure);
        self.math_cache
            .set_error_style(super::math::ErrorStyle { body_family: theme.body_family.clone(), warning: ::ui::colors(cx).warning });
        self.theme = theme;
        self.apply_settings(cx);
        log::debug!(
            "editor: appearance changed (font {:?} -> {:?}, measure {measure:?} -> {:?})",
            metrics.font_size,
            self.metrics.font_size,
            self.measure
        );
        self.forget_layout(cx);
    }

    /// Forgets every laid-out line (and the decorations, which carry
    /// formula layouts in the text colour).
    fn forget_layout(&mut self, cx: &mut Context<Self>) {
        self.decorated = None;
        self.laid_out_valid = false;
        self.layout_width = px(0.);
        self.cache.clear();
        self.snippets.clear();
        self.math_preview = None;
        self.footer_stale = true;
        cx.notify();
    }

    pub fn text(&self) -> &str {
        self.model.text()
    }

    pub fn version(&self) -> u64 {
        self.model.version()
    }

    /// The text's syntax tree (the Outline pane reads its headings).
    pub fn tree(&self) -> &markdown::Tree {
        self.model.tree()
    }

    /// The source position 64 px below the view's top, where the Outline
    /// pane reads the current section (`outlinePosition`).
    pub fn top_position(&self) -> u32 {
        let y = self.scroll_y + px(64.) - px(self.column().2) - self.header_height();
        if self.lines.is_empty() || self.tops.is_empty() || y <= px(0.) {
            return self.lines.first().map_or(0, |line| line.start);
        }
        let index = self.tops.partition_point(|top| *top <= y).saturating_sub(1).min(self.lines.len() - 1);
        self.lines[index].start
    }

    /// Replaces the whole text (a file opened or changed on disk).
    pub fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        let vim = self.model.take_vim();
        self.model = Model::replacing(text, &self.model);
        self.model.put_vim(vim);
        self.settle_applied();
        self.folds = note_model::folding::FoldState::new(self.model.text(), self.model.tree());
        self.focus = Default::default();
        self.drag = None;
        self.marked = None;
        self.scroll_y = px(0.);
        cx.notify();
    }

    /// The vault's notes, for `[[` completion (vault-relative paths).
    pub fn set_catalog(&mut self, paths: Vec<String>) {
        self.wiki_files = std::sync::Arc::new(note_model::completion::wiki_files(&paths));
    }

    /// The vault's `[[` targets, built once for every pane.
    pub fn set_wiki_files(&mut self, files: std::sync::Arc<Vec<note_model::completion::WikiFile>>) {
        self.wiki_files = files;
    }

    /// The vault's tags with their counts, for `#` completion, and its
    /// notes' creation times, for ranking both pickers.
    pub fn set_tags(&mut self, tags: Vec<note_model::tags::TagOption>, created: std::sync::Arc<std::collections::HashMap<String, f64>>) {
        self.tags = tags;
        self.created = created;
    }

    /// The workspace's open notes, ranked first in both pickers.
    pub fn set_open_notes(&mut self, open: crate::note_pane::OpenNotes) {
        self.open_notes = open;
    }

    /// Opens, updates or closes completion for the caret, as the pickers'
    /// `sync()` does after every change and selection.
    fn sync_completion(&mut self, focused: bool) {
        let sel = self.model.main_selection();
        if !focused || self.mode != ViewMode::Live || !sel.is_empty() {
            self.completion = None;
            return;
        }
        let caret = sel.head as usize;
        let next = super::completion::query(
            self.model.text(),
            self.model.tree(),
            caret,
            &self.wiki_files,
            &self.tags,
            self.dismissed.as_deref(),
            self.completion.as_ref(),
            || note_model::completion::CompletionRanking { open: self.open_notes.borrow().clone(), created: self.created.clone() },
        );
        if next.is_none() && self.completion.is_none() {
            // A finished or abandoned query forgets its dismissal.
            self.dismissed = None;
        }
        self.completion = next;
    }

    /// Opens, updates or closes the `/` menu, as `blockCommands.update`
    /// does after changes and selections; a just-typed `((` opens the block
    /// chooser instead. Drawing commands, whose applet the native app doesn't
    /// have yet, are left out.
    fn sync_slash(&mut self, doc_changed: bool) {
        use note_model::slash::{CommandKind, Trigger, matching_commands, trigger};
        let sel = self.model.main_selection();
        // A compact editor's host (the chat's composer) has its own `/` menu.
        if !self.was_focused || self.mode != ViewMode::Live || !sel.is_empty() || self.completion.is_some() || self.compact.is_some() {
            self.slash = None;
            return;
        }
        let found = trigger(self.model.text(), self.model.tree(), sel.head as usize, doc_changed);
        if let Some(Trigger::Block { from, to, query }) = found {
            self.slash = None;
            self.request_block_chooser(note_model::blocks::ReferenceKind::Reference, from, to, query);
            return;
        }
        let Some(Trigger::Slash { from, to, query }) = found else {
            self.slash_dismissed.clear();
            self.slash = None;
            return;
        };
        if format!("{from}:{query}") == self.slash_dismissed {
            self.slash = None;
            return;
        }
        let selected = self.slash.as_ref().filter(|m| m.query == query).map_or(0, |m| m.selected);
        // Templates go into notes, not the chat composer.
        let templates = self.chips.is_none();
        let commands = matching_commands(&query, |c| {
            matches!(
                c.kind,
                CommandKind::Insert { .. } | CommandKind::Block(_) | CommandKind::Drawing | CommandKind::Artboard | CommandKind::Score
            ) || (templates && c.kind == CommandKind::Template)
        });
        let selected = selected.min(commands.len().saturating_sub(1));
        self.slash = Some(super::slash_menu::SlashMenu { from, to, query, commands, selected });
    }

    /// `openSearchPanel`: opens the panel with the selection as the search
    /// (keeping the last query's options), or focuses an open one.
    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use super::search_panel::{SearchPanel, SearchPanelEvent};
        let query = editor_core::search::SearchQuery::from_selection(self.model.state(), Some(&self.search_query));
        if let Some(panel) = self.search_panel.clone() {
            if query.valid() {
                self.search_query = query.clone();
                panel.update(cx, |panel, cx| panel.set_query(query, window, cx));
            }
            panel.update(cx, |panel, cx| panel.focus(window, cx));
            cx.notify();
            return;
        }
        self.search_query = query.clone();
        let panel = cx.new(|cx| SearchPanel::new(query, window, cx));
        self._search_subscription = Some(cx.subscribe_in(&panel, window, |this, _, event: &SearchPanelEvent, window, cx| {
            use editor_core::search;
            let query = this.search_query.clone();
            let ran = match event {
                SearchPanelEvent::Query(query) => {
                    this.search_query = query.clone();
                    cx.notify();
                    return;
                }
                SearchPanelEvent::Close => {
                    this.close_search(window, cx);
                    return;
                }
                SearchPanelEvent::Next => this.model.run_selection_with(|s| search::find_next(s, &query)),
                SearchPanelEvent::Previous => this.model.run_selection_with(|s| search::find_previous(s, &query)),
                SearchPanelEvent::SelectAll => this.model.run_selection_with(|s| search::select_matches(s, &query)),
                SearchPanelEvent::ReplaceNext => this.model.run_selection_with(|s| search::replace_next(s, &query)),
                SearchPanelEvent::ReplaceAll => this.model.run_selection_with(|s| search::replace_all(s, &query)),
            };
            if let Some(changed) = ran {
                if changed { this.changed(cx) } else { this.selection_changed(cx) }
            }
        }));
        panel.update(cx, |panel, cx| panel.focus(window, cx));
        self.search_panel = Some(panel);
        cx.notify();
    }

    /// `closeSearchPanel`: closes the panel, focusing the editor if the
    /// panel had focus.
    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.search_panel.take() else { return false };
        if panel.read(cx).contains_focus(window, cx) {
            window.focus(&self.focus_handle, cx);
        }
        self._search_subscription = None;
        cx.notify();
        true
    }

    /// `findNext` / `findPrevious` from the keyboard: open the panel when
    /// there is no valid query yet (`searchCommand`).
    fn find(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        use editor_core::search;
        if self.search_panel.is_none() || !self.search_query.valid() {
            self.open_search(window, cx);
            return;
        }
        let query = self.search_query.clone();
        let ran = self.model.run_selection_with(|s| if forward { search::find_next(s, &query) } else { search::find_previous(s, &query) });
        if ran.is_some() {
            self.selection_changed(cx);
        }
    }

    /// Opens or updates the math completion after an edit or caret move:
    /// typing opens it, anything else only keeps an open one current.
    fn sync_math_completion(&mut self) {
        let typed = std::mem::take(&mut self.typed);
        if typed {
            self.math_completion_closed = false;
        }
        if !self.was_focused
            || self.mode == ViewMode::Reading
            || self.completion.is_some()
            || self.slash.is_some()
            || !self.math_switches.completion
        {
            self.math_completion = None;
            return;
        }
        if self.math_completion.is_none() && (!typed || self.math_completion_closed) {
            return;
        }
        let selected = self.math_completion.as_ref().map_or(0, |(_, s)| *s);
        self.math_completion = self.model.math_completion().map(|c| {
            let selected = selected.min(c.options.len() - 1);
            (c, selected)
        });
    }

    /// Keys the open math completion takes (`completionKeymap`, and Enter
    /// from the math keymap). Returns whether it handled `command`.
    fn math_completion_key(&mut self, command: EditorCommand, cx: &mut Context<Self>) -> bool {
        let Some((completion, selected)) = self.math_completion.as_mut() else { return false };
        let count = completion.options.len();
        match command {
            EditorCommand::LineDown { extend: false } => *selected = (*selected + 1) % count,
            EditorCommand::LineUp { extend: false } => *selected = (*selected + count - 1) % count,
            EditorCommand::PageDown { extend: false } => *selected = (*selected + super::math_completion::VISIBLE).min(count - 1),
            EditorCommand::PageUp { extend: false } => *selected = selected.saturating_sub(super::math_completion::VISIBLE),
            EditorCommand::Enter => {
                let index = *selected;
                self.accept_math_completion(index, cx);
                return true;
            }
            EditorCommand::SimplifySelection => {
                self.math_completion = None;
                self.math_completion_closed = true;
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn accept_math_completion(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((completion, _)) = self.math_completion.take() else { return };
        self.math_completion_closed = true;
        if self.model.accept_math_completion(&completion, index) {
            self.changed(cx);
        }
    }

    /// Keys the open `/` menu takes. Returns whether it handled `command`.
    fn slash_key(&mut self, command: EditorCommand, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.slash.as_mut() else { return false };
        match command {
            EditorCommand::LineDown { extend: false } | EditorCommand::LineUp { extend: false } => {
                let down = matches!(command, EditorCommand::LineDown { .. });
                let last = menu.commands.len().saturating_sub(1);
                menu.selected = if down { (menu.selected + 1).min(last) } else { menu.selected.saturating_sub(1) };
            }
            EditorCommand::Enter | EditorCommand::Tab => {
                let index = menu.selected;
                if menu.commands.get(index).is_some() {
                    self.accept_slash(index, cx);
                }
            }
            EditorCommand::SimplifySelection => {
                self.slash_dismissed = menu.signature();
                self.slash = None;
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// `accept`: replaces the query with the command's text.
    fn accept_slash(&mut self, index: usize, cx: &mut Context<Self>) {
        use note_model::slash::CommandKind;
        let Some(menu) = self.slash.take() else { return };
        let Some(command) = menu.commands.get(index) else { return };
        if let CommandKind::Block(kind) = command.kind {
            use note_model::{blocks::ReferenceKind as Kind, slash::ReferenceKind};
            let kind = match kind {
                ReferenceKind::Reference => Kind::Reference,
                ReferenceKind::Embed => Kind::Embed,
                ReferenceKind::Quote => Kind::Quote,
            };
            self.request_block_chooser(kind, menu.from, menu.to, String::new());
            cx.notify();
        } else if let CommandKind::Drawing = command.kind {
            cx.emit(EditorEvent::NewDrawing { from: menu.from, to: menu.to });
        } else if let CommandKind::Artboard = command.kind {
            cx.emit(EditorEvent::NewArtboard { from: menu.from, to: menu.to });
        } else if let CommandKind::Score = command.kind {
            cx.emit(EditorEvent::NewScore { from: menu.from, to: menu.to });
        } else if let CommandKind::Template = command.kind {
            // `/template` (docs/keymaps.md): the query goes, then the
            // workspace's Insert template (⌥⇧⌘T) opens at the caret.
            self.model.replace(menu.from as u32..menu.to as u32, "");
            self.model.set_selection(Sel::caret(menu.from as u32));
            self.changed(cx);
            if let Ok(action) = cx.build_action("pane_workspace::InsertTemplate", None) {
                cx.defer(move |cx| cx.dispatch_action(action.as_ref()));
            }
        } else if let CommandKind::Insert { insert, cursor } = command.kind {
            self.model.replace(menu.from as u32..menu.to as u32, insert);
            self.model.set_selection(Sel::caret((menu.from + cursor.unwrap_or(insert.len())) as u32));
            self.changed(cx);
        }
    }

    /// Opens, updates or closes the `@` mention popup, as `reminderMentions`'
    /// `update` does after changes, selections and focus changes. Leaving an
    /// unfinished reminder commits it (deferred, as the plugin's `setTimeout`),
    /// so relative times are not left in the note.
    fn sync_mention(&mut self, doc_changed: bool, cx: &mut Context<Self>) {
        use note_model::reminders::{Mention, mention_at};
        if doc_changed && let Some(composing) = self.composing {
            if let Some(changes) = self.model.last_changes() {
                self.composing = Some(note_model::changes::map_pos(composing, changes, 1));
            }
        }
        let leaving = self.composing;
        let sel = self.model.main_selection();
        let mut mode = None;
        // The chat composer's `@` attaches context, not reminders.
        if self.was_focused && self.mode != ViewMode::Reading && self.chips.is_none() && sel.is_empty() && !self.in_literal(sel.head) {
            let text = self.model.text();
            let head = sel.head as usize;
            let line_from = text[..head].rfind('\n').map_or(0, |i| i + 1);
            let line_to = text[head..].find('\n').map_or(text.len(), |i| head + i);
            mode = mention_at(&text[line_from..line_to], line_from, head);
        }
        // Escape holds while the caret stays in the same mention; leaving it forgets the choice.
        let signature = mode.as_ref().map_or(String::new(), Mention::signature);
        let kept = leaving.is_some_and(|from| self.mention_dismissed == format!("compose:{from}"));
        if signature != self.mention_dismissed {
            self.mention_dismissed.clear();
        }
        if mode.is_some() && signature == self.mention_dismissed {
            mode = None;
        }
        self.composing = match &mode {
            Some(Mention::Compose { from, .. }) => Some(*from),
            _ => None,
        };
        if let Some(from) = leaving.filter(|from| Some(*from) != self.composing && !kept) {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |editor, cx| editor.commit_reminder(from, false, cx));
            })
            .detach();
        }
        self.mention = mode.map(|mode| super::reminder_menu::ReminderMenu::new(mode, note_model::reminders::DEFAULT_ALL_DAY_TIME));
    }

    /// `inLiteral`: inside code, math, HTML or a comment.
    fn in_literal(&self, at: u32) -> bool {
        use markdown::NodeKind::*;
        let mut node = Some(self.model.tree().resolve_inner(at, -1));
        while let Some(n) = node {
            if matches!(n.kind(), InlineCode | FencedCode | CodeBlock | InlineMath | MathBlock | HTMLBlock | CommentBlock) {
                return true;
            }
            node = n.parent();
        }
        false
    }

    /// Rewrites the draft reminder starting at `from`, if it still reads as
    /// one with a date (`commit`): `@reminder YYYY-MM-DD HH:MM[:SS] text`.
    fn commit_reminder(&mut self, from: usize, move_caret: bool, cx: &mut Context<Self>) -> bool {
        let text = self.model.text();
        if from > text.len() || !text.is_char_boundary(from) {
            return false;
        }
        let line_from = text[..from].rfind('\n').map_or(0, |i| i + 1);
        let line_to = text[from..].find('\n').map_or(text.len(), |i| from + i);
        let now = super::reminder_menu::now();
        let all_day = note_model::reminders::DEFAULT_ALL_DAY_TIME;
        let Some((start, end, insert)) = note_model::reminders::commit_edit(&text[line_from..line_to], line_from, from, now, all_day)
        else {
            return false;
        };
        if !self.model.replace(start as u32..end as u32, &insert) {
            return false;
        }
        if move_caret {
            self.model.set_selection(Sel::caret((start + insert.len()) as u32));
        }
        self.changed(cx);
        true
    }

    /// Keys the open mention popup takes (`key`): Enter or Tab chooses
    /// Reminder or sets the reminder; Escape keeps what was typed as text.
    /// Enter on a draft without a date is an ordinary Enter.
    fn mention_key(&mut self, command: EditorCommand, cx: &mut Context<Self>) -> bool {
        use note_model::reminders::{Mention, REMINDER_PREFIX};
        let Some(menu) = self.mention.as_ref() else { return false };
        match (command, menu.mention.clone()) {
            (EditorCommand::SimplifySelection, mention) => {
                self.mention_dismissed = mention.signature();
                self.mention = None;
                self.composing = None;
                cx.notify();
                true
            }
            (EditorCommand::Enter | EditorCommand::Tab, Mention::Menu { from, to, .. }) => {
                let insert = format!("{REMINDER_PREFIX} ");
                self.model.replace(from as u32..to as u32, &insert);
                self.model.set_selection(Sel::caret((from + insert.len()) as u32));
                self.changed(cx);
                true
            }
            (EditorCommand::Enter | EditorCommand::Tab, Mention::Compose { from, .. }) => self.commit_reminder(from, true, cx),
            _ => false,
        }
    }

    /// Keys the open picker takes (`key` in the pickers). Returns whether
    /// it handled `command`.
    fn completion_key(&mut self, command: EditorCommand, cx: &mut Context<Self>) -> bool {
        use note_model::completion::{PickerKey, picker_move};
        let Some(completion) = self.completion.as_mut() else {
            return false;
        };
        let count = completion.rows.len();
        let key = match command {
            EditorCommand::LineDown { extend: false } => PickerKey::Down,
            EditorCommand::LineUp { extend: false } => PickerKey::Up,
            EditorCommand::PageDown { extend: false } => PickerKey::PageDown,
            EditorCommand::PageUp { extend: false } => PickerKey::PageUp,
            EditorCommand::Enter | EditorCommand::Tab if count > 0 => {
                let index = completion.selected;
                self.accept_completion(index, cx);
                return true;
            }
            EditorCommand::SimplifySelection => {
                self.dismissed = Some(completion.signature.clone());
                self.completion = None;
                cx.notify();
                return true;
            }
            _ => return false,
        };
        completion.selected = picker_move(completion.selected, count, key);
        cx.notify();
        true
    }

    fn accept_completion(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.completion.as_ref().and_then(|c| c.rows.get(index)).cloned() else {
            return;
        };
        if let Some(completion) = &self.completion
            && completion.kind == super::completion::Kind::Tag
        {
            self.dismissed = Some(format!("{}:{}", row.from, row.insert));
        }
        self.completion = None;
        self.model.replace(row.from as u32..row.to as u32, &row.insert);
        self.model.set_selection(Sel::caret(row.caret as u32));
        self.changed(cx);
    }

    pub fn mode(&self) -> ViewMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        // Markdown source has no bullet focus (NoteDocument clears the chain
        // when `source` turns on).
        if mode == ViewMode::Source && self.focus.target().is_some() {
            self.focus = Default::default();
            self.model.set_focus_scope(None);
        }
        self.apply_settings(cx);
        self.decorated = None;
        self.laid_out_valid = false;
        self.layout_width = px(0.);
        self.cache.clear();
        self.marked = None;
        cx.notify();
    }

    /// Column geometry per view: maximum width, inset and top padding.
    /// Source mode is `.source-editor` (900px, 24px 36px padding); the note
    /// views are `--note-measure` wide, or the pane's width without a
    /// readable width.
    fn column(&self) -> (f32, f32, f32) {
        match self.mode {
            ViewMode::Source => (900., 36., 24.),
            _ => (self.measure.unwrap_or(f32::INFINITY), if self.compact.is_some() { 0. } else { COLUMN_INSET }, self.pad().0),
        }
    }

    /// The page's padding: top, right, bottom, left.
    fn pad(&self) -> (f32, f32, f32, f32) {
        match self.compact {
            Some(c) => (c.top, c.right, c.bottom, c.left),
            None => (PAD_TOP, PAD_RIGHT, PAD_BOTTOM, PAD_LEFT),
        }
    }

    /// Draws atomic widgets over parts of the text (`chips`), as the chat
    /// composer's context chips.
    pub fn set_chips(&mut self, chips: Rc<dyn Fn(&str) -> Vec<(Range<u32>, Widget)>>, cx: &mut Context<Self>) {
        self.chips = Some(chips);
        self.decorated = None;
        cx.notify();
    }

    /// Makes this a compact editor inside another view (`Compact`).
    pub fn set_compact(&mut self, compact: Compact, cx: &mut Context<Self>) {
        self.compact = Some(compact);
        self.apply_settings(cx);
        self.forget_layout(cx);
    }

    /// The host draws this editor as tall as its content, up to `max` (Learn's
    /// answer boxes, the chat composer). It learns a new line's height only
    /// on the next frame, so until then the editor counts on that height
    /// rather than scrolling the text up to show the caret and back.
    pub fn set_grows_to(&mut self, max: Pixels) {
        self.grows_to = Some(max);
    }

    pub fn grows_to(&self) -> Option<Pixels> {
        self.grows_to
    }

    /// The height the text shows in: the bounds, or what a growing host is
    /// about to give it.
    fn viewport_height(&self) -> Pixels {
        let now = self.bounds.size.height;
        match self.grows_to {
            Some(max) => now.max(self.content_height().min(max)),
            None => now,
        }
    }

    /// A completion, slash or mention menu is open, so Enter belongs to it.
    pub fn menu_open(&self) -> bool {
        self.completion.is_some() || self.slash.is_some() || self.mention.is_some()
    }

    /// Enter as the note editor does it (a new line, a list continued).
    pub fn newline(&mut self, cx: &mut Context<Self>) {
        self.exec(EditorCommand::Enter, cx);
    }

    pub fn set_title(&mut self, title: Option<gpui::SharedString>, cx: &mut Context<Self>) {
        self.title = title;
        cx.notify();
    }

    /// Sets the view drawn above the text (hidden while a bullet is focused,
    /// as `NoteProperties` is), replacing the plain title.
    pub fn set_header(&mut self, header: Option<gpui::AnyView>, cx: &mut Context<Self>) {
        self.header = header;
        cx.notify();
    }

    /// Sets the view drawn below the text (hidden while a bullet is
    /// focused, as the mentions are). Its root should block the mouse
    /// except for scrolling.
    pub fn set_footer(&mut self, footer: Option<gpui::AnyView>, cx: &mut Context<Self>) {
        self.footer = footer;
        self.footer_stale = true;
        cx.notify();
    }

    /// The footer view changed: lay it out again even if off screen, so
    /// the scroll range stays right.
    pub fn refresh_footer(&mut self, cx: &mut Context<Self>) {
        self.footer_stale = true;
        cx.notify();
    }

    /// Height of the footer below the text, when shown.
    fn footer_height(&self) -> Pixels {
        if self.footer.is_some() && self.focus.target().is_none() { self.footer_size } else { px(0.) }
    }

    /// Shows `pos` (in the editor's text) as `openMention` does: the caret
    /// there, bullet focus left, folds hiding it opened, and its line at the
    /// top of the view (20px margin) once laid out; then the editor takes
    /// focus.
    pub fn navigate_to(&mut self, pos: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_applied();
        let pos = pos.min(self.model.text().len() as u32);
        let pos = (0..=pos as usize).rev().find(|&at| self.model.text().is_char_boundary(at)).unwrap_or(0) as u32;
        if self.focus.target().is_some() {
            self.focus = Default::default();
            self.decorated = None;
        }
        {
            use note_model::folding::{FoldEffect, FoldTransaction};
            self.folds.update(&FoldTransaction { doc: None, effects: &[FoldEffect::RevealPosition(pos as usize)], selection: None });
        }
        self.model.set_selection(Sel::caret(pos));
        self.settle_applied();
        self.decorated = None;
        self.navigate = Some(navigation::Navigation::top(pos));
        window.focus(&self.focus_handle, cx);
        self.selection_changed(cx);
        self.autoscroll = false;
        cx.notify();
    }

    /// Height of the title block: 36px at line height 1.3, then 22px.
    fn header_height(&self) -> Pixels {
        // Markdown source shows the file alone (NoteDocument renders only
        // the editor), with no title or Properties.
        if self.mode == ViewMode::Source {
            return px(0.);
        }
        if let Some((height, _)) = self.crumb_layout.as_ref().filter(|_| self.focus.target().is_some()) {
            *height
        } else if self.header.is_some() {
            self.header_size
        } else if self.title.is_some() {
            px(36. * 1.3 + 22.)
        } else {
            px(0.)
        }
    }

    /// Takes text changed outside the editor (on disk), as a minimal change
    /// that keeps the caret, scroll position and undo history mapped
    /// (`shared-draft.ts`).
    /// Replaces `from..to` with `text` as one edit, the caret after it (`/drawing`'s embed).
    pub fn replace_range(&mut self, from: usize, to: usize, text: &str, cx: &mut Context<Self>) {
        self.model.replace(from as u32..to as u32, text);
        self.model.set_selection(Sel::caret((from + text.len()) as u32));
        self.changed(cx);
    }

    /// ⌘B, ⌘I, ⇧⌘X and the rest (docs/research/keymaps.md §5.4): wraps the
    /// selection in `marker`, or takes the marker off when the selection is
    /// already wrapped (inside or out); with nothing selected, inserts the
    /// pair with the caret between. One edit; Reading view and table cells
    /// take none.
    fn toggle_marker(&mut self, marker: &str, cx: &mut Context<Self>) {
        if self.cell.is_some() || self.mode == ViewMode::Reading || self.model.selections().len() != 1 {
            return;
        }
        let sel = self.model.main_selection();
        let (from, to) = (sel.anchor.min(sel.head), sel.anchor.max(sel.head));
        let text = self.model.text();
        let m = marker.len() as u32;
        let slice = |a: u32, b: u32| text.get(a as usize..b as usize);
        let inner = slice(from, to).unwrap_or_default().to_owned();
        // `**word**` selected with its markers, or `word` between them.
        let selected_wrapped =
            to - from >= 2 * m && inner.starts_with(marker) && inner.ends_with(marker) && !(marker == "*" && inner.starts_with("**"));
        let around = from >= m
            && slice(from - m, from) == Some(marker)
            && slice(to, to + m) == Some(marker)
            && !(marker == "*" && (slice(from.saturating_sub(2), from) == Some("**") || slice(to, to + 2) == Some("**")));
        if selected_wrapped {
            let bare = &inner[marker.len()..inner.len() - marker.len()];
            self.model.replace(from..to, bare);
            self.model.set_selection(Sel { anchor: from, head: from + bare.len() as u32 });
        } else if around && from != to {
            self.model.replace(from - m..to + m, &inner);
            self.model.set_selection(Sel { anchor: from - m, head: to - m });
        } else {
            self.model.replace(from..to, &format!("{marker}{inner}{marker}"));
            self.model.set_selection(if from == to { Sel::caret(from + m) } else { Sel { anchor: from + m, head: to + m } });
        }
        self.changed(cx);
    }

    /// ⌥⌘K: the selection as a Markdown link's text, the caret where its
    /// address goes; with nothing selected, an empty link, the caret in its
    /// text.
    fn insert_link(&mut self, cx: &mut Context<Self>) {
        if self.cell.is_some() || self.mode == ViewMode::Reading || self.model.selections().len() != 1 {
            return;
        }
        let sel = self.model.main_selection();
        let (from, to) = (sel.anchor.min(sel.head), sel.anchor.max(sel.head));
        let label = self.model.text().get(from as usize..to as usize).unwrap_or_default().to_owned();
        self.model.replace(from..to, &format!("[{label}]()"));
        let caret = if label.is_empty() { from + 1 } else { from + label.len() as u32 + 3 };
        self.model.set_selection(Sel::caret(caret));
        self.changed(cx);
    }

    /// Text dropped at a window point (CodeMirror's drop of `text/plain`, as
    /// Library cards bring their embeds): inserted where it lands, selected,
    /// one edit. Reading view takes no drops.
    pub fn drop_text(&mut self, text: &str, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if text.is_empty() || self.mode == ViewMode::Reading {
            return;
        }
        let at = self.source_at(position);
        self.model.replace(at..at, text);
        self.model.set_selection(Sel { anchor: at, head: at + text.len() as u32 });
        window.focus(&self.focus_handle, cx);
        self.changed(cx);
    }

    /// Records each change's exact edits for [`Self::take_text_edits`] (a
    /// note pane's text CRDT).
    pub fn record_text_edits(&mut self) {
        self.model.record_text_edits();
    }

    /// The edits since the last call (`crate::text_files`).
    pub fn take_text_edits(&mut self) -> super::model::TextEdits {
        self.model.take_text_edits()
    }

    pub fn apply_external(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.model.apply_external(text) {
            self.marked = None;
            cx.notify();
        }
    }

    pub fn selection(&self) -> Sel {
        self.model.main_selection()
    }

    pub fn scroll_y(&self) -> Pixels {
        self.scroll_y
    }

    /// Focuses the item or section whose breadcrumb label is `label`, for
    /// verification runs.
    pub fn focus_for_test(&mut self, label: &str, cx: &mut Context<Self>) -> bool {
        let target = note_model::focus::focus_targets(self.model.text(), self.model.tree()).into_iter().find(|t| t.label == label);
        let found = target.is_some();
        if let Some(target) = target {
            self.focus_at(Some(target.anchor), cx);
        }
        found
    }

    /// Edits a cell of the first table, for verification runs.
    pub fn activate_cell_for_test(&mut self, row: usize, column: usize, cx: &mut Context<Self>) -> bool {
        let Some(model) = note_model::table::table_models(self.model.text(), self.model.tree()).into_iter().next() else {
            return false;
        };
        self.activate_cell(model.from as u32, row, column, cx);
        true
    }

    /// The open picker's row titles, for verification runs.
    pub fn completion_rows_for_test(&self) -> Option<Vec<String>> {
        self.completion.as_ref().map(|c| c.rows.iter().take(5).map(|r| r.title.to_string()).collect())
    }

    /// Collapses the fold whose label is `label`, for verification runs.
    pub fn fold_for_test(&mut self, label: &str, cx: &mut Context<Self>) -> bool {
        let anchor = self.folds.regions().iter().find(|region| region.label == label).map(|region| region.anchor as u32);
        if let Some(anchor) = anchor {
            self.toggle_fold(anchor, cx);
        }
        anchor.is_some()
    }

    /// A point on the guide of the fold named `label` (on the guide's
    /// second line, if it has one), and whether that fold is collapsed, for
    /// verification runs.
    pub fn guide_for_test(&self, label: &str) -> Option<(Point<Pixels>, bool)> {
        let region = self.folds.regions().iter().find(|region| region.label == label)?;
        let anchor = region.anchor as u32;
        let collapsed = self.folds.is_collapsed(region.anchor);
        let mut points = self.line_decorations.iter().enumerate().filter_map(|(index, line)| {
            let guide = line.style.guides.iter().find(|g| g.anchor == anchor)?;
            Some(point(self.text_origin.x + px(guide.x), self.text_origin.y + self.tops[index] + self.layouts[index].height / 2.))
        });
        let first = points.next();
        let at = points.next().or(first).unwrap_or_default();
        Some((at, collapsed))
    }

    /// Scrolls to `y`, for verification runs.
    pub fn scroll_to_for_test(&mut self, y: Pixels, cx: &mut Context<Self>) {
        self.scroll_y = px(0.);
        self.scroll_by(y);
        cx.notify();
    }

    /// Puts the caret at `pos` and reveals it, for verification runs.
    /// Whether Markdown pairing is on, for verification runs.
    pub fn auto_pair_for_test(&self) -> bool {
        self.model.state().config().auto_pair
    }

    /// Selects `from..to`, for verification runs.
    pub fn select_for_test(&mut self, from: u32, to: u32, cx: &mut Context<Self>) {
        self.model.set_selection(Sel { anchor: from, head: to });
        self.selection_changed(cx);
        cx.notify();
    }

    /// A window point on the first link in a table cell and its target, and
    /// whether a cell is being edited; for verification runs.
    pub fn table_link_for_test(&self) -> (Option<(Point<Pixels>, String)>, bool) {
        let link = self.layouts.iter().enumerate().find_map(|(index, layout)| {
            let (bounds, target) = layout.block.as_ref()?.links.first()?;
            let center = bounds.center();
            Some((point(self.text_origin.x + center.x, self.text_origin.y + self.tops[index] + center.y), target.clone()))
        });
        (link, self.cell.is_some())
    }

    /// The first table's column count; for verification runs.
    pub fn table_columns_for_test(&self) -> Option<usize> {
        self.line_decorations.iter().find_map(|d| match d.block.as_ref().map(|b| &b.kind) {
            Some(super::blocks::BlockKind::Table(table)) => Some(table.align.len().max(table.rows.iter().map(Vec::len).max().unwrap_or(0))),
            _ => None,
        })
    }

    /// Window points at the start and end of a drawn table cell's text, and
    /// the text; for verification runs.
    pub fn table_cell_points_for_test(&self, row: usize, column: usize) -> Option<(Point<Pixels>, Point<Pixels>, String)> {
        self.layouts.iter().enumerate().find_map(|(index, layout)| {
            let block = layout.block.as_ref()?;
            let cell = block.cells.iter().find(|c| c.row == row && c.column == column)?;
            let Some(super::blocks::BlockKind::Table(table)) = self.line_decorations.get(index)?.block.as_ref().map(|b| &b.kind) else {
                return None;
            };
            let text = table.rows.get(row)?.get(column)?.0.clone();
            let origin = point(self.text_origin.x + block.grid_shift(), self.text_origin.y + self.tops[index]) + cell.text_origin;
            let at = |offset: u32| {
                let (r, x) = cell.layout.caret(offset);
                let r = &cell.layout.rows[r];
                origin + point(x, r.y + r.height / 2.)
            };
            Some((at(0) + point(px(1.), px(0.)), at(text.len() as u32), text))
        })
    }

    /// The edited cell's selected text; for verification runs.
    pub fn cell_selection_for_test(&self) -> Option<String> {
        self.cell.as_ref().map(|c| c.selected_text().to_owned())
    }

    /// A window point on the first callout's title row and the offset a
    /// click there should put the caret at; for verification runs.
    pub fn callout_title_for_test(&self) -> Option<(Point<Pixels>, u32)> {
        let index = self.layouts.iter().position(|layout| layout.block.is_some())?;
        let spec = self.line_decorations.get(index)?.block.as_ref()?;
        let super::blocks::BlockKind::Callout(callout) = &spec.kind else { return None };
        // The panel starts a font size down; its title row 12px further.
        let y = self.text_origin.y + self.tops[index] + self.metrics.font_size + px(20.);
        Some((point(self.text_origin.x + px(120.), y), callout.title_from))
    }

    /// Insert template: see `Model::insert_template`. Takes focus, as
    /// `editor.focus()` does after the dialog.
    pub fn insert_template(
        &mut self,
        text: &str,
        caret: usize,
        header: Option<(usize, &str)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        self.marked = None;
        let changed = self.model.insert_template(text, caret, header)?;
        if changed {
            self.changed(cx);
        }
        self.selection_changed(cx);
        window.focus(&self.focus_handle, cx);
        Some(changed)
    }

    /// Where the caret is drawn (window coordinates), for verification runs.
    pub fn caret_x_for_test(&self) -> Option<f32> {
        let head = self.model.main_selection().head;
        self.caret_rect(head).map(|(origin, _)| f32::from(origin.x))
    }

    pub fn place_caret_for_test(&mut self, pos: u32, cx: &mut Context<Self>) {
        self.model.set_selection(Sel::caret(pos));
        self.selection_changed(cx);
    }

    /// The last right-click's position and target label, for verification runs.
    pub fn menu_for_test(&self) -> (Option<Point<Pixels>>, Option<String>) {
        (self.menu_point, self.menu_target.as_ref().map(|t| t.label.clone()))
    }

    /// The centre of the fold chevron named `label` and whether its fold is
    /// collapsed, for verification runs.
    pub fn chevron_for_test(&self, label: &str) -> Option<(Point<Pixels>, bool)> {
        let region = self.folds.regions().iter().find(|r| r.label == label)?;
        let collapsed = self.folds.is_collapsed(region.anchor);
        for (&index, controls) in &self.fold_controls {
            for &(anchor, kind, _) in controls {
                if anchor as usize == region.anchor {
                    let origin = point(self.text_origin.x, self.text_origin.y + self.tops[index]);
                    return Some((chevron_bounds(origin, &self.layouts[index], kind).center(), collapsed));
                }
            }
        }
        None
    }

    /// The main selection, for verification runs.
    pub fn selection_for_test(&self) -> (u32, u32) {
        let sel = self.model.main_selection();
        (sel.from(), sel.to())
    }

    /// Whether the search panel is open, for verification runs.
    pub fn search_open_for_test(&self) -> bool {
        self.search_panel.is_some()
    }

    /// Window position of the caret's top at `pos`, as last laid out (to
    /// anchor a popover to a chip; also the verification runs').
    pub fn caret_point(&self, pos: u32) -> Option<Point<Pixels>> {
        let (at, _) = self.caret_rect(pos)?;
        Some(self.text_origin + at)
    }

    /// [`Self::caret_point`], for verification runs.
    pub fn point_for_test(&self, pos: u32) -> Option<Point<Pixels>> {
        self.caret_point(pos)
    }

    /// Window position of the text column's top-left at the current scroll.
    pub fn text_origin_for_test(&self) -> Point<Pixels> {
        self.text_origin
    }

    /// Window position of the footer's top-left at the current scroll.
    /// The type size, line height, measure and note font, the text width
    /// last laid out and the surface colour, for verification runs.
    pub fn typography_for_test(&self) -> (Pixels, Pixels, Option<f32>, gpui::SharedString, Pixels, gpui::Hsla) {
        (
            self.metrics.font_size,
            self.metrics.line_height,
            self.measure,
            self.theme.body_family.clone(),
            self.layout_width,
            self.theme.surface,
        )
    }

    pub fn footer_origin_for_test(&self) -> Point<Pixels> {
        point(self.text_origin.x, self.text_origin.y + self.total_height + px(80.))
    }

    pub fn content_height(&self) -> Pixels {
        // Room for the search panel, so the last lines can scroll above it.
        let panel = if self.search_panel.is_some() { px(72.) } else { px(0.) } + self.vim_line_height();
        let (top, _, bottom, _) = self.pad();
        self.total_height + self.header_height() + px(top + bottom) + panel + self.footer_height()
    }

    // ----- Derived state ---------------------------------------------------

    /// Maps folds and bullet focus through the text changes the model
    /// applied, leaving out its selections: for operations that use folds
    /// or focus, or set the selection themselves without the fold rules
    /// reacting to it (a caret placed in a collapsed region unfolds it).
    /// Dropping what was applied instead lost text changes not yet seen,
    /// and focus then pointed past the text (the editor's fuzz check,
    /// October 20, 2026).
    fn settle_applied(&mut self) {
        let applied: Vec<_> =
            self.model.take_applied().into_iter().filter(|(changes, _)| !changes.is_empty()).map(|(changes, _)| (changes, None)).collect();
        if !applied.is_empty() {
            self.update_folds(applied);
            self.decorated = None;
        }
    }

    /// Runs the fold state's transaction rules for what the model applied:
    /// anchors map through edits, and a caret placed inside a collapsed
    /// region unfolds it. Returns whether anything changed.
    fn update_folds(&mut self, applied: Vec<(Vec<(usize, usize, usize)>, Option<Vec<usize>>)>) -> bool {
        use note_model::{changes::DocChange, folding::FoldTransaction};
        let mut changed = false;
        for (changes, heads) in applied {
            if let Some(table) = self.revealed_table.as_mut() {
                *table = note_model::changes::map_pos(*table as usize, &changes, -1) as u32;
            }
            let text = self.model.text();
            let tree = self.model.tree();
            let doc = (!changes.is_empty()).then(|| DocChange { changes: &changes, text, tree });
            changed |= self.folds.update(&FoldTransaction { doc, effects: &[], selection: heads.as_deref() });
            changed |=
                self.focus.update(text, tree, &note_model::focus::FocusTransaction { doc, set_focus: None, selection: heads.as_deref() });
        }
        let scope = self.focus.scope().map(|s| (s.from, s.to));
        self.model.set_focus_scope(scope);
        changed
    }

    /// Live-preview decorations for a standalone Markdown snippet (a table
    /// cell, a callout's title or body), per line, cached by text.
    fn snippet(&mut self, text: &str) -> Rc<Vec<LineDecorations>> {
        if let Some(cached) = self.snippets.get(text) {
            return cached.clone();
        }
        let tree = markdown::parse(text);
        // Embeds render in cells and callouts (`super::media`).
        let decorations = live_preview::preview_decorations(
            text,
            &tree,
            &PreviewInput { selection: &[], focused: false, base_depth: 0, focus_anchor: None, embeds: true, reading: false },
        );
        let lines = split_lines(text);
        let mut split = layout::split_decorations(&decorations, &lines);
        super::blocks::snippet_formulas(text, &tree, &lines, &mut split);
        let result = Rc::new(split);
        if self.snippets.len() > 512 {
            self.snippets.clear();
        }
        self.snippets.insert(text.to_owned(), result.clone());
        result
    }

    /// A block widget under a window point: what a click there does, and
    /// the block's range.
    fn block_at(&self, position: Point<Pixels>) -> Option<(super::blocks::Target, u32, u32)> {
        let y = position.y - self.text_origin.y;
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        let layout = self.layouts.get(index)?;
        let block = layout.block.as_ref()?;
        let spec = self.line_decorations.get(index)?.block.as_ref()?;
        let local = point(position.x - self.text_origin.x, y - self.tops[index]);
        let target = block.target_at(local).unwrap_or(super::blocks::Target::Source(spec.from));
        Some((target, spec.from, spec.to))
    }

    /// The sideways-scrolling table under a window point, if any.
    fn table_scroll_at(&self, position: Point<Pixels>) -> Option<super::blocks::TableScroll> {
        let y = position.y - self.text_origin.y;
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        let block = self.layouts.get(index)?.block.as_ref()?;
        let scroll = block.scroll.as_ref()?;
        let local = point(position.x - self.text_origin.x, y - self.tops[index]);
        (local.x >= px(0.) && local.x <= scroll.viewport && local.y >= scroll.top && local.y <= scroll.bottom + px(12.))
            .then(|| scroll.clone())
    }

    /// Whether a window point is in a drawn table cell that holds only
    /// players (audio or video, and nothing else but spaces).
    fn player_cell_at(&self, position: Point<Pixels>) -> bool {
        let y = position.y - self.text_origin.y;
        let Some(index) = self.tops.partition_point(|top| *top <= y).checked_sub(1) else { return false };
        let (Some(block), Some(spec)) =
            (self.layouts.get(index).and_then(|l| l.block.as_ref()), self.line_decorations.get(index).and_then(|d| d.block.as_ref()))
        else {
            return false;
        };
        let super::blocks::BlockKind::Table(table) = &spec.kind else { return false };
        let local = block.to_grid(point(position.x - self.text_origin.x, y - self.tops[index]));
        let Some(cell) = block.cells.iter().find(|c| c.cell.contains(&local)) else { return false };
        let Some((text, decorations)) = table.rows.get(cell.row).and_then(|r| r.get(cell.column)) else { return false };
        if decorations.embeds.is_empty() || !decorations.embeds.iter().all(|e| matches!(*e.content, super::media::Content::Media(_))) {
            return false;
        }
        let mut rest = text.clone();
        let mut ranges: Vec<(usize, usize)> = decorations
            .replacements
            .iter()
            .filter(|r| decorations.embeds.iter().any(|e| e.from == r.from))
            .map(|r| (r.from as usize, r.to as usize))
            .collect();
        ranges.sort_by_key(|r| std::cmp::Reverse(r.0));
        for (from, to) in ranges {
            if from <= to && to <= rest.len() && rest.is_char_boundary(from) && rest.is_char_boundary(to) {
                rest.replace_range(from..to, "");
            }
        }
        rest.trim().is_empty()
    }

    /// The link in a block widget (a table cell's) under a window point.
    fn block_link_at(&self, position: Point<Pixels>) -> Option<String> {
        let y = position.y - self.text_origin.y;
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        let block = self.layouts.get(index)?.block.as_ref()?;
        let local = point(position.x - self.text_origin.x, y - self.tops[index]);
        block.link_at(local).map(str::to_owned)
    }

    /// The offset in a drawn (not edited) table cell's text under a window
    /// point: the offset into the cell's Markdown, as the cell editor holds it.
    fn block_cell_offset_at(&self, position: Point<Pixels>, row: usize, column: usize) -> Option<usize> {
        let y = position.y - self.text_origin.y;
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        let block = self.layouts.get(index)?.block.as_ref()?;
        let local = point(position.x - self.text_origin.x, y - self.tops[index]);
        let cell = block.cells.iter().find(|c| c.row == row && c.column == column)?;
        let Some(super::blocks::BlockKind::Table(table)) = self.line_decorations.get(index)?.block.as_ref().map(|b| &b.kind) else {
            return None;
        };
        let shown = &table.rows.get(row)?.get(column)?.0;
        let raw = self.cell.as_ref().map(|c| c.value.as_str())?;
        Some(super::blocks::cell_source_offset(shown, raw, cell.offset_at(block.to_grid(local)) as usize))
    }

    /// The table that starts at `from`.
    fn table_model(&self, from: u32) -> Option<note_model::table::TableModel> {
        note_model::table::table_models(self.model.text(), self.model.tree()).into_iter().find(|m| m.from as u32 == from)
    }

    /// Starts editing a cell in place (`setActive`).
    fn activate_cell(&mut self, table: u32, row: usize, column: usize, cx: &mut Context<Self>) {
        let Some(model) = self.table_model(table) else { return };
        let value = model.cell_text(row, column).to_owned();
        let range = note_model::table::cell_range(&model, row, column);
        self.cell = Some(super::cell_editor::CellEditor::new(table, row, column, value, range));
        self.completion = None;
        self.decorated = None;
        self.pause_blink(cx);
        cx.notify();
    }

    /// Writes the active cell's value back to the note (`onChange`).
    fn write_cell(&mut self, cx: &mut Context<Self>) {
        let Some(cell) = self.cell.clone() else { return };
        let Some(model) = self.table_model(cell.table) else {
            self.cell = None;
            return;
        };
        let (change, range) = note_model::table::cell_input(&model, cell.row, cell.column, cell.range, &cell.value);
        if let Some(active) = self.cell.as_mut() {
            active.range = range;
        }
        if self.model.replace(change.from as u32..change.to as u32, &change.insert) {
            self.settle_applied();
            self.decorated = None;
            self.changed(cx);
        } else {
            self.decorated = None;
            cx.notify();
        }
    }

    /// Re-reads the active cell from the note (after undo or redo).
    fn reload_cell(&mut self) {
        let Some(cell) = self.cell.clone() else { return };
        match self.table_model(cell.table) {
            Some(model) if cell.row < model.rows.len() => {
                let value = model.cell_text(cell.row, cell.column).to_owned();
                let range = note_model::table::cell_range(&model, cell.row, cell.column);
                let caret = value.len();
                if let Some(active) = self.cell.as_mut() {
                    active.value = value;
                    active.range = range;
                    active.anchor = caret;
                    active.head = caret;
                }
            }
            _ => self.cell = None,
        }
        self.decorated = None;
    }

    /// Keys while a cell is edited (`TableEditor`'s keydown and the
    /// textarea's own editing). Returns whether it handled `command`.
    fn cell_key(&mut self, command: EditorCommand, cx: &mut Context<Self>) -> bool {
        use super::cell_editor::CellMotion as M;
        use EditorCommand::*;
        let Some(cell) = self.cell.as_mut() else { return false };
        let mut edited = false;
        match command {
            CharLeft { extend } => cell.motion(M::Left, extend),
            CharRight { extend } => cell.motion(M::Right, extend),
            GroupLeft { extend } => cell.motion(M::WordLeft, extend),
            GroupRight { extend } => cell.motion(M::WordRight, extend),
            Home { extend } | LineStart { extend } | LineUp { extend } | DocStart { extend } | PageUp { extend } => {
                cell.motion(M::Start, extend)
            }
            End { extend } | LineEnd { extend } | LineDown { extend } | DocEnd { extend } | PageDown { extend } => {
                cell.motion(M::End, extend)
            }
            SelectAll | SelectLine => cell.select_all(),
            Backspace | DeleteCharBackward => edited = cell.delete(M::Left),
            Delete => edited = cell.delete(M::Right),
            DeleteGroupBackward => edited = cell.delete(M::WordLeft),
            DeleteGroupForward => edited = cell.delete(M::WordRight),
            DeleteLineBoundaryBackward => edited = cell.delete(M::Start),
            DeleteLineBoundaryForward | DeleteToLineEnd => edited = cell.delete(M::End),
            Tab | ShiftTab | Enter | ShiftEnter | InsertBlankLine => {
                let key = match command {
                    Tab => note_model::table::CellKey::Tab,
                    ShiftTab => note_model::table::CellKey::ShiftTab,
                    _ => note_model::table::CellKey::Enter,
                };
                let (table, row, column) = (cell.table, cell.row, cell.column);
                let Some(model) = self.table_model(table) else { return true };
                match note_model::table::navigate(&model, row, column, key) {
                    note_model::table::CellMove::Leave => {
                        self.cell = None;
                        self.model.set_selection(Sel::caret(table));
                        self.decorated = None;
                        self.selection_changed(cx);
                    }
                    note_model::table::CellMove::Cell { row, column, add_row } => {
                        if let Some(change) = add_row {
                            self.model.replace(change.from as u32..change.to as u32, &change.insert);
                            self.changed(cx);
                        }
                        self.activate_cell(table, row, column, cx);
                    }
                }
                return true;
            }
            SimplifySelection => {
                // Escape leaves the table, caret after it.
                let table = cell.table;
                self.cell = None;
                if let Some(model) = self.table_model(table) {
                    self.model.set_selection(Sel::caret(model.to as u32));
                }
                self.decorated = None;
                self.selection_changed(cx);
                return true;
            }
            Undo | Redo | UndoSelection | RedoSelection => {
                // The table's history is the note's (`history` in TableEditor).
                let hooks = Hooks { lines: &self.lines, layouts: &self.layouts, atomic: &self.atomic };
                let (_, changed) = self.model.command(command, &hooks, &[], None);
                self.reload_cell();
                if changed {
                    self.changed(cx);
                }
                return true;
            }
            _ => return true,
        }
        if edited {
            self.write_cell(cx);
        } else {
            self.decorated = None;
            self.pause_blink(cx);
            cx.notify();
        }
        true
    }

    /// The offset in the edited cell's text under a window point inside its
    /// box, if there is one.
    fn editing_cell_offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        self.editing_cell_offset(position, false)
    }

    /// [`Self::editing_cell_offset_at`], or with `clamp` the nearest offset
    /// to a point outside the box too (a drag that leaves the cell).
    fn editing_cell_offset(&self, position: Point<Pixels>, clamp: bool) -> Option<usize> {
        let cell = self.cell.as_ref()?;
        let index = self.lines.partition_point(|line| line.end < cell.table);
        let layout = self.layouts.get(index)?.block.as_ref()?;
        let editing = layout.editing.as_ref()?;
        // (A scrolled table's grid is drawn shifted: `TableScroll`.)
        let block = point(self.text_origin.x + layout.grid_shift(), self.text_origin.y + self.tops[index]);
        let bounds = Bounds::new(block + editing.cell.origin, editing.cell.size);
        if !clamp && !bounds.contains(&position) {
            return None;
        }
        let origin = block + editing.text_origin;
        let x = (position.x - origin.x).max(px(0.));
        let y = (position.y - origin.y).max(px(0.)).min((editing.layout.height - px(1.)).max(px(0.)));
        let mut offset = (editing.layout.source_at(x, y) as usize).min(cell.value.len());
        while !cell.value.is_char_boundary(offset) {
            offset -= 1;
        }
        Some(offset)
    }

    /// The edited cell's text and where it starts (window coordinates),
    /// painted over its box and selection.
    fn cell_text(&self) -> Option<(Point<Pixels>, Rc<LineLayout>)> {
        let cell = self.cell.as_ref()?;
        let index = self.lines.partition_point(|line| line.end < cell.table);
        let block = self.layouts.get(index)?.block.as_ref()?;
        let editing = block.editing.as_ref()?;
        Some((
            point(self.text_origin.x + block.grid_shift(), self.text_origin.y + self.tops[index]) + editing.text_origin,
            editing.layout.clone(),
        ))
    }

    /// The active cell's caret and selection, window coordinates.
    fn cell_geometry(&self) -> Option<(Option<Bounds<Pixels>>, Vec<Bounds<Pixels>>)> {
        let cell = self.cell.as_ref()?;
        let index = self.lines.partition_point(|line| line.end < cell.table);
        let layout = self.layouts.get(index)?;
        let block = layout.block.as_ref()?;
        let editing = block.editing.as_ref()?;
        let origin = point(self.text_origin.x + block.grid_shift(), self.text_origin.y + self.tops[index]) + editing.text_origin;
        let line = &editing.layout;
        let selection = cell.selection();
        let rects = line
            .selection_rects(selection.start as u32, selection.end as u32, editing.cell.size.width)
            .into_iter()
            .map(|(x, y, w, h)| Bounds::new(point(origin.x + x, origin.y + y), size(w, h)))
            .collect();
        let caret = selection.is_empty().then(|| {
            let (row, x) = line.caret(cell.head as u32);
            let row = &line.rows[row];
            Bounds::new(point(origin.x + x - px(0.6), origin.y + row.y + px(2.)), size(px(1.2), row.height - px(4.)))
        });
        Some((caret, rects))
    }

    /// Replaces the collapsed folds, as `applyFolds` does for the note's
    /// `collapsed` list: a caret the new folds hide moves to the region's
    /// visible line.
    fn set_folds(&mut self, anchors: Vec<usize>, cx: &mut Context<Self>) {
        self.settle_applied();
        use note_model::folding::{FoldEffect, FoldTransaction};
        let head = self.model.main_selection().head as usize;
        let hidden = self.folds.regions().iter().find(|r| anchors.contains(&r.anchor) && head > r.from && head <= r.to).map(|r| r.from);
        self.folds.update(&FoldTransaction { doc: None, effects: &[FoldEffect::SetFolds(anchors)], selection: None });
        if let Some(from) = hidden {
            self.model.set_selection(Sel::caret(from as u32));
            self.settle_applied();
        }
        self.decorated = None;
        cx.notify();
    }

    /// Records what a right-click at `position` is on, before the menu
    /// builds: a bullet's anchor, else the source position under the pointer.
    fn context_at(&mut self, position: Point<Pixels>) {
        self.menu_point = Some(position);
        let widget = self.widget_at(position);
        self.menu_link = self.file_link_at(position, widget.as_ref().map(|(w, _)| w));
        let at = match widget {
            Some((Widget::Bullet { position, .. }, line_start)) => (line_start + position) as usize,
            _ => self.source_at(position) as usize,
        };
        let targets = note_model::focus::focus_targets(self.model.text(), self.model.tree());
        self.menu_target = targets.into_iter().filter(|t| t.anchor <= at && t.to >= at).last();
        let sel = self.model.main_selection();
        self.menu_position = Some(if sel.is_empty() { (at, None) } else { (sel.from() as usize, Some(sel.to() as usize)) });
        self.context_embed(position);
    }

    /// The link or embed at `position` (in a table or callout too), as a
    /// link target, unless it's a web address: what Reveal in Files and
    /// Reveal in Finder show.
    fn file_link_at(&self, position: Point<Pixels>, widget: Option<&Widget>) -> Option<String> {
        let link = match widget {
            Some(Widget::Link { target, tag: None, .. }) => Some(target.clone()),
            _ => self.block_link_at(position).or_else(|| {
                let embed = self.embed_under(position)?;
                let spec = &embed.view.spec;
                Some(if spec.wiki {
                    format!("brain-note:{}", note_model::rename::encode_uri_component(&spec.target))
                } else {
                    spec.target.clone()
                })
            }),
        };
        link.filter(|target| !target.is_empty())
    }

    /// `BlockRuntime.copy`: the block at `position` (or the outermost blocks
    /// a selection overlaps) as references, embeds or quotes on the
    /// clipboard. A block without an id gets a generated `^sb-…` marker.
    fn copy_blocks(&mut self, position: usize, to: Option<usize>, kind: note_model::blocks::ReferenceKind, cx: &mut Context<Self>) {
        if let Some(text) = self.block_copy_text(position, to, kind, cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// What `copy_blocks` puts on the clipboard (marking blocks as needed).
    pub fn block_copy_text(
        &mut self,
        position: usize,
        to: Option<usize>,
        kind: note_model::blocks::ReferenceKind,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        use note_model::blocks::{block_markup, blocks_in, blocks_to_copy, identify_edit};
        let path = self.note_path().to_owned();
        if path.is_empty() {
            return None;
        }
        let selected = blocks_to_copy(&blocks_in(self.model.text(), self.model.tree()), position, to);
        if selected.is_empty() {
            log::info!("copy block: no block at this position");
            return None;
        }
        let mut snippets = Vec::new();
        let mut changed = false;
        // Last first, so earlier blocks keep their offsets.
        for block in selected {
            let id = match &block.id {
                Some(id) => id.clone(),
                None => {
                    let id = new_block_id();
                    if let Some((at, marker)) = identify_edit(self.model.text(), &block, &id) {
                        changed |= self.model.replace(at as u32..at as u32, &marker);
                    }
                    id
                }
            };
            snippets.insert(0, block_markup(&path, &id, kind, &block.text));
        }
        if changed {
            self.changed(cx);
        }
        Some(snippets.join("\n\n"))
    }

    /// Opens "Collapse till" for the note or the focused branch.
    fn open_collapse_till(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use note_model::folding as f;
        let scope = self.focus.target().map(|t| t.scope());
        let max = f::collapse_till_max(self.folds.regions(), scope);
        let label = if scope.is_some() { "this focused branch" } else { "this note" };
        let editor = cx.entity();
        super::collapse_till::open(
            max,
            self.visible_levels,
            label,
            move |levels, _, cx| {
                editor.update(cx, |editor, cx| {
                    let scope = editor.focus.target().map(|t| t.scope());
                    let next = f::collapse_till(editor.folds.regions(), levels, editor.folds.collapsed(), scope);
                    editor.visible_levels = levels;
                    editor.set_folds(next, cx);
                });
            },
            window,
            cx,
        );
    }

    /// The note's context menu (NoteDocument's "Note actions"): focus, and
    /// the Fold submenu.
    fn context_menu(
        editor: Entity<NoteEditor>,
        menu: ::ui::menu::PopupMenu,
        window: &mut Window,
        cx: &mut Context<::ui::menu::PopupMenu>,
    ) -> ::ui::menu::PopupMenu {
        use gpui_kit::component::{Icon, menu::PopupMenuItem};
        use note_model::{focus::FocusKind, folding as f};
        type Action = Box<dyn Fn(&mut NoteEditor, &mut Window, &mut Context<NoteEditor>)>;
        let item = {
            let editor = editor.clone();
            move |label: &'static str, disabled: bool, icon: Option<&'static str>, action: Action| {
                let editor = editor.clone();
                PopupMenuItem::new(label)
                    .disabled(disabled)
                    .when_some(icon, |item, icon| item.icon(Icon::empty().path(icon)))
                    .on_click(move |_, window, cx| editor.update(cx, |editor, cx| action(editor, window, cx)))
            }
        };
        let this = editor.read(cx);
        let target = this.menu_target.clone();
        let focused = this.focus.target().cloned();
        let regions = this.folds.regions().to_vec();
        let collapsed = this.folds.collapsed().to_vec();
        let scope = focused.as_ref().map(|t| t.scope());
        const DOWN_UP: Option<&str> = Some("icons/chevrons-down-up.svg");
        const UP_DOWN: Option<&str> = Some("icons/chevrons-up-down.svg");
        // Add to chat (⌘L): the selection, or the note, as a chip in the
        // current chat. The workspace answers the action from the editor.
        let mut menu = menu.action_context(this.focus_handle.clone());
        if !this.note_path().is_empty() {
            let label = format!(
                "{} to {}",
                if this.model.main_selection().is_empty() { "Add note" } else { "Add selection" },
                crate::host::chat_target(cx)
            );
            menu = menu
                .menu_with_icon(label, Icon::empty().path("icons/message-square-plus.svg"), Box::new(crate::host::AddToChat))
                .separator();
        }
        // A link's or embed's actions: open, reveal, the system's app, copy (as chat's links offer).
        if let Some(link) = this.menu_link.clone().filter(|_| !this.note_path().is_empty()) {
            let editor = editor.clone();
            let target = link.clone();
            menu = crate::file_actions::link_rows(menu, &link, move |action, _, cx| {
                editor.update(cx, |_, cx| cx.emit(EditorEvent::LinkAction { target: target.clone(), action }));
            })
            .separator();
        }
        // `menu.embed`: resize mode, and Reset size for a sized embed.
        if let Some(sized) = this.embed_menu() {
            menu = menu.item(item("Resize", false, Some("icons/scaling.svg"), Box::new(|editor, _, cx| editor.start_embed_resize(cx))));
            if sized {
                menu = menu.item(item("Reset size", false, None, Box::new(|editor, _, cx| editor.reset_embed_size(cx))));
            }
        }
        // `copyActions`: the block at the click (or the selected blocks).
        if let Some((position, to)) = this.menu_position.filter(|_| !this.note_path().is_empty()) {
            let copy = editor.clone();
            menu = menu.submenu_with_icon(Some(Icon::empty().path("icons/copy.svg")), "Copy block", window, cx, move |menu, _, _| {
                use note_model::blocks::ReferenceKind;
                let item = |label: &'static str, kind: ReferenceKind| {
                    let editor = copy.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        editor.update(cx, |editor, cx| editor.copy_blocks(position, to, kind, cx));
                    })
                };
                menu.item(item("As a reference", ReferenceKind::Reference))
                    .item(item("As an embed", ReferenceKind::Embed))
                    .item(item("As a quote", ReferenceKind::Quote))
            });
        }
        if let Some(target) = target.clone() {
            let label = if target.kind == FocusKind::Heading { "Focus section" } else { "Focus bullet" };
            menu = menu.item(item(
                label,
                false,
                Some("icons/focus.svg"),
                Box::new(move |editor, _, cx| editor.focus_at(Some(target.anchor), cx)),
            ));
        }
        if focused.is_some() {
            menu = menu.item(item("Show full note", false, None, Box::new(|editor, _, cx| editor.focus_at(None, cx))));
        }
        menu.submenu_with_icon(Some(Icon::empty().path("icons/chevrons-down-up.svg")), "Fold", window, cx, move |menu, _, _| {
            let all = f::collapse_all(&regions);
            let mut menu = menu
                .item(item("Collapse all", regions.is_empty(), DOWN_UP, Box::new(move |editor, _, cx| editor.set_folds(all.clone(), cx))))
                .item(item(
                    "Collapse till",
                    f::fold_levels(&regions, scope).is_empty(),
                    DOWN_UP,
                    Box::new(|editor, window, cx| editor.open_collapse_till(window, cx)),
                ));
            if let Some(target) = target.clone().filter(|t| t.kind == FocusKind::List) {
                let levels = f::fold_level_at(&regions, target.anchor, scope);
                let (r1, c1) = (regions.clone(), collapsed.clone());
                let (r2, c2, t2) = (regions.clone(), collapsed.clone(), target.clone());
                let (c3, t3) = (collapsed.clone(), target.clone());
                menu = menu
                    .item(item(
                        "Collapse till this level",
                        false,
                        DOWN_UP,
                        Box::new(move |editor, _, cx| {
                            editor.visible_levels = levels;
                            editor.set_folds(f::collapse_till(&r1, levels, &c1, scope), cx);
                        }),
                    ))
                    .item(item(
                        "Collapse children",
                        !f::can_collapse_children(&regions, target.anchor),
                        DOWN_UP,
                        Box::new(move |editor, _, cx| editor.set_folds(f::collapse_children(&r2, &c2, t2.scope()), cx)),
                    ))
                    .item(item(
                        "Expand children",
                        !f::can_expand_children(&collapsed, target.anchor, target.to),
                        UP_DOWN,
                        Box::new(move |editor, _, cx| editor.set_folds(f::expand_children(&c3, t3.anchor, t3.to), cx)),
                    ));
            }
            menu.item(item("Expand all", collapsed.is_empty(), UP_DOWN, Box::new(|editor, _, cx| editor.set_folds(Vec::new(), cx))))
        })
    }

    /// Focuses the innermost item or section at `position`, or returns to
    /// the full note (`focusEditor`). Folds hiding the target open.
    fn focus_at(&mut self, position: Option<usize>, cx: &mut Context<Self>) {
        self.settle_applied();
        let (state, caret) = note_model::focus::FocusState::focus_at(self.model.text(), self.model.tree(), position);
        let previous = self.focus.target().map(|t| t.anchor);
        self.focus = state;
        self.model.set_focus_scope(self.focus.scope().map(|s| (s.from, s.to)));
        if let Some(anchor) = caret {
            use note_model::folding::{FoldEffect, FoldTransaction};
            self.folds.update(&FoldTransaction { doc: None, effects: &[FoldEffect::SetFocus(Some(anchor))], selection: None });
            self.model.set_selection(Sel::caret(anchor as u32));
            self.settle_applied();
        } else if let Some(anchor) = previous {
            // Back to the note: keep the caret at the item that was focused.
            self.model.set_selection(Sel::caret(anchor as u32));
            self.settle_applied();
        }
        self.scroll_y = px(0.);
        self.decorated = None;
        self.autoscroll = true;
        cx.notify();
    }

    /// Lays out the breadcrumbs shown while focused (`FocusBreadcrumbs`),
    /// relative to the header's top-left: each piece's bounds, shaped text,
    /// colour, icon, and what a click does (`Some(None)`: the full note;
    /// `Some(Some(anchor))`: focus that). Crumbs are at most 220px wide with
    /// an ellipsis and wrap onto more rows, as the CSS's flex row does.
    fn layout_crumbs(&self, width: Pixels, window: &mut Window) -> Option<(Pixels, Vec<Crumb>)> {
        let chain = self.focus.chain();
        let current = chain.last()?;
        let shape = |text: &str, color: gpui::Hsla, max: Option<Pixels>, window: &mut Window| {
            let font = gpui::font(self.theme.body_family.clone());
            let run =
                |len: usize| gpui::TextRun { len, font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
            let full = window.text_system().shape_line(text.to_owned().into(), px(13.), &[run(text.len())], None);
            let Some(max) = max.filter(|max| full.width() > *max) else { return full };
            // Ellipsis: the longest prefix that fits with "…".
            let chars: Vec<(usize, char)> = text.char_indices().collect();
            let (mut low, mut high) = (0usize, chars.len());
            while low < high {
                let mid = (low + high).div_ceil(2);
                let candidate = format!("{}…", &text[..chars.get(mid).map(|c| c.0).unwrap_or(text.len())]);
                let shaped = window.text_system().shape_line(candidate.clone().into(), px(13.), &[run(candidate.len())], None);
                if shaped.width() <= max { low = mid } else { high = mid - 1 }
            }
            let candidate = format!("{}…", &text[..chars.get(low).map(|c| c.0).unwrap_or(text.len())]);
            window.text_system().shape_line(candidate.clone().into(), px(13.), &[run(candidate.len())], None)
        };
        let muted = self.theme.muted;
        let mut crumbs = Vec::new();
        let mut y = px(14.);
        let back = shape("Back to note", muted, None, window);
        let back_width = px(6.) + px(18.) + back.width() + px(6.);
        crumbs.push(Crumb {
            bounds: Bounds::new(point(px(0.), y), size(back_width, px(28.))),
            text: back,
            color: muted,
            icon: Some("icons/arrow-left.svg"),
            target: Some(None),
        });
        y += px(28.);
        let title = self.title.clone().map(|t| t.to_string()).unwrap_or_else(|| "Note".into());
        let mut pieces: Vec<(String, Option<usize>)> = vec![(title, None)];
        pieces.extend(chain[..chain.len() - 1].iter().map(|item| (item.label.clone(), Some(item.anchor))));
        let mut x = px(0.);
        for (index, (label, anchor)) in pieces.into_iter().enumerate() {
            let icon_space = if index > 0 { px(18.) } else { px(0.) };
            // `max-width: 220px` on the button, padding 6px each side.
            let shaped = shape(&label, muted, Some(px(220.) - px(12.)), window);
            let piece = icon_space + px(6.) + shaped.width() + px(6.);
            if x > px(0.) && x + piece > width {
                x = px(0.);
                y += px(28.) + px(2.);
            }
            crumbs.push(Crumb {
                bounds: Bounds::new(point(x, y), size(piece, px(28.))),
                text: shaped,
                color: muted,
                icon: (index > 0).then_some("icons/chevron-right.svg"),
                target: Some(anchor),
            });
            x += piece + px(4.);
        }
        y += px(28.) + px(6.);
        let shaped = shape(&current.label, self.theme.link, Some(width - px(28.)), window);
        let current_width = px(6.) + px(18.) + shaped.width() + px(6.);
        crumbs.push(Crumb {
            bounds: Bounds::new(point(px(0.), y), size(current_width, px(28.))),
            text: shaped,
            color: self.theme.link,
            icon: Some("icons/focus.svg"),
            target: Some(Some(current.anchor)),
        });
        y += px(28.) + px(24.);
        Some((y, crumbs))
    }

    /// The breadcrumbs in window coordinates.
    fn crumbs(&self) -> Vec<Crumb> {
        let Some((_, crumbs)) = &self.crumb_layout else { return Vec::new() };
        let origin = point(self.text_origin.x - px(6.), self.text_origin.y - self.header_height());
        crumbs.iter().map(|crumb| Crumb { bounds: Bounds::new(origin + crumb.bounds.origin, crumb.bounds.size), ..crumb.clone() }).collect()
    }

    /// The list guide at a window point (`foldGuideAt`): within 5px of a
    /// painted guide's axis, not over a widget, naming a list fold region.
    fn guide_at(&self, position: Point<Pixels>) -> Option<u32> {
        // A bullet's atomic range spans its indentation, but the bullet itself
        // is drawn right of every guide on its line.
        if self.mode != ViewMode::Live || self.widget_at(position).is_some_and(|(widget, _)| !matches!(widget, Widget::Bullet { .. })) {
            return None;
        }
        let y = position.y - self.text_origin.y;
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        if y >= self.tops[index] + self.layouts.get(index)?.height {
            return None;
        }
        let x = f32::from(position.x - self.text_origin.x);
        let guide = self.line_decorations.get(index)?.style.guides.iter().find(|g| (x - g.x).abs() <= 5.)?;
        self.folds
            .regions()
            .iter()
            .any(|r| r.anchor == guide.anchor as usize && r.kind == note_model::folding::FoldKind::List)
            .then_some(guide.anchor)
    }

    /// Tracks the hovered guide while no button is pressed.
    fn hover(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let guide = self.guide_at(position);
        if guide != self.hovered_guide {
            self.hovered_guide = guide;
            cx.notify();
        }
    }

    /// The chevron at a window point: its fold anchor.
    fn chevron_at(&self, position: Point<Pixels>) -> Option<u32> {
        for (&index, controls) in &self.fold_controls {
            let (Some(layout), Some(top)) = (self.layouts.get(index), self.tops.get(index)) else {
                continue;
            };
            let origin = point(self.text_origin.x, self.text_origin.y + *top);
            for &(anchor, kind, _) in controls {
                if chevron_bounds(origin, layout, kind).contains(&position) {
                    return Some(anchor);
                }
            }
        }
        None
    }

    fn toggle_fold(&mut self, anchor: u32, cx: &mut Context<Self>) {
        self.settle_applied();
        let selection: Vec<(usize, usize)> = self.model.selections().iter().map(|s| (s.from() as usize, s.to() as usize)).collect();
        if let Some(caret) = self.folds.toggle(anchor as usize, &selection) {
            self.model.set_selection(Sel::caret(caret as u32));
            self.settle_applied();
        }
        self.decorated = None;
        cx.notify();
    }

    /// Lays out lines whose text or decorations changed. Lines are compared
    /// with the previous layout from both ends (an edit usually changes one
    /// line, shifting the rest); only the lines in between are looked up in
    /// the signature cache or laid out.
    fn relayout(&mut self, window: &mut Window) {
        let text = self.model.text();
        let width_changed = self.layout_width != self.laid_out_width;
        let old_count = self.layouts.len();
        let new_count = self.lines.len();
        let same = |editor: &Self, old: usize, new: usize| -> bool {
            let (o, n) = (&editor.laid_out_lines[old], &editor.lines[new]);
            editor.laid_out_decorations[old].same_layout(&editor.line_decorations[new])
                && editor.laid_out_text[o.start as usize..o.end as usize] == text[n.start as usize..n.end as usize]
        };
        let mut prefix = 0;
        let mut suffix = 0;
        // After a mode change (`laid_out_valid` false) nothing is reused: the
        // metrics differ even where decorations match.
        if self.laid_out_valid && !width_changed && old_count > 0 && self.laid_out_decorations.len() == old_count {
            while prefix < old_count.min(new_count) && same(self, prefix, prefix) {
                prefix += 1;
            }
            while suffix < (old_count - prefix).min(new_count - prefix) && same(self, old_count - 1 - suffix, new_count - 1 - suffix) {
                suffix += 1;
            }
        }
        log::debug!("relayout: {} lines, reused {prefix} above and {suffix} below", new_count);
        let mut layouts = Vec::with_capacity(new_count);
        layouts.extend(self.layouts[..prefix].iter().cloned());
        for index in prefix..new_count - suffix {
            let line = &self.lines[index];
            let line_text = &text[line.start as usize..line.end as usize];
            let decorations = &self.line_decorations[index];
            let signature = decorations.signature(line_text, self.layout_width);
            let layout = match self.cache.get(&signature) {
                Some(layout) => layout.clone(),
                None => {
                    let mut layout = layout::layout_line(line_text, decorations, self.layout_width, &self.theme, self.metrics, window);
                    layout.signature = signature;
                    let layout = Rc::new(layout);
                    self.cache.insert(signature, layout.clone());
                    layout
                }
            };
            layouts.push(layout);
        }
        layouts.extend(self.layouts[old_count - suffix..].iter().cloned());
        // Bound the cache: keep it near the document's size.
        if self.cache.len() > new_count * 2 + 256 {
            self.cache.clear();
            for (index, layout) in layouts.iter().enumerate() {
                let line = &self.lines[index];
                let line_text = &text[line.start as usize..line.end as usize];
                let signature = self.line_decorations[index].signature(line_text, self.layout_width);
                self.cache.insert(signature, layout.clone());
            }
        }
        let mut tops = Vec::with_capacity(new_count + 1);
        let mut y = px(0.);
        for layout in &layouts {
            tops.push(y);
            y += layout.height;
        }
        tops.push(y);
        self.layouts = layouts;
        self.tops = tops;
        self.total_height = y;
        self.laid_out_lines = self.lines.clone();
        self.laid_out_text = self.model.text_arc();
        self.laid_out_width = self.layout_width;
        self.laid_out_valid = true;
    }

    // ----- Embeds (`super::embed_ui`) --------------------------------------

    /// The editor of a live score (`![[Song.ly]]`), made the first time it
    /// shows: it reads the file, writes it back after each change, and
    /// gives the keys back to the note on Esc.
    pub(super) fn live_score(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<score_editor::ScoreEditor> {
        if let Some((view, _)) = self.live_scores.get(path) {
            return view.clone();
        }
        let file = self.vault_root().map(|vault| vault.join(path));
        let source = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let view = cx.new(|cx| score_editor::ScoreEditor::new(&source, score_editor::Preset::Embed, cx));
        let subscription = cx.subscribe_in(&view, window, move |this, _, event: &score_editor::ScoreEvent, window, cx| match event {
            score_editor::ScoreEvent::Changed(source) => {
                if let Some(file) = &file
                    && let Err(error) = std::fs::write(file, source)
                {
                    log::warn!("score: couldn't save {}: {error}", file.display());
                }
            }
            score_editor::ScoreEvent::Done => {
                window.focus(&this.focus_handle, cx);
                cx.notify();
            }
        });
        if self.live_focus.as_deref() == Some(path) {
            self.live_focus = None;
            view.update(cx, |view, cx| {
                view.focus(window, cx);
                view.apply(score::edit::Command::StartInput, cx);
            });
        }
        self.live_scores.insert(path.to_owned(), (view.clone(), subscription));
        view
    }

    /// A recording's roll, made the first time it shows; its notes follow
    /// the block's text. `</>` puts the caret in the text, which shows it.
    pub(super) fn roll(
        &mut self,
        key: u64,
        source: &str,
        caret: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<score_editor::roll::Roll> {
        if let Some((view, _)) = self.rolls.get(&key) {
            let view = view.clone();
            view.update(cx, |roll, cx| roll.set_source(source, cx));
            return view;
        }
        let view = cx.new(|cx| score_editor::roll::Roll::new(source, cx));
        let subscription = cx.subscribe_in(&view, window, move |this, _, event: &score_editor::roll::RollEvent, window, cx| match event {
            score_editor::roll::RollEvent::EditSource => {
                window.focus(&this.focus_handle, cx);
                this.reveal_embed_source(caret, cx);
            }
        });
        self.rolls.insert(key, (view.clone(), subscription));
        view
    }

    /// The rolls on the visible lines: key, text, caret and room.
    pub(super) fn roll_boxes(&self) -> Vec<(u64, std::rc::Rc<str>, u32, Bounds<Pixels>)> {
        let (top, bottom) = (self.bounds.top() - self.text_origin.y, self.bounds.bottom() - self.text_origin.y);
        let first = self.tops.partition_point(|t| *t <= top).saturating_sub(1);
        let mut found = Vec::new();
        for index in first..self.layouts.len().min(self.tops.len()).min(self.line_decorations.len()) {
            if self.tops[index] >= bottom {
                break;
            }
            let Some(spec) = &self.line_decorations[index].block else { continue };
            if let super::blocks::BlockKind::Live { key, source, height, caret } = &spec.kind {
                let origin = point(self.text_origin.x, self.text_origin.y + self.tops[index] + px(super::diagram::MARGIN));
                found.push((*key, source.clone(), *caret, Bounds::new(origin, size(self.layout_width, px(*height)))));
            }
        }
        found
    }

    /// How many rolls the visible lines draw (verification runs).
    pub fn rolls_shown_for_test(&self) -> usize {
        self.roll_boxes().len()
    }

    /// A recording's roll (verification runs): the first one made.
    pub fn roll_for_test(&self) -> Option<Entity<score_editor::roll::Roll>> {
        self.rolls.values().next().map(|(view, _)| view.clone())
    }

    /// A live score's editor measured itself: its box follows.
    pub(super) fn set_live_height(&mut self, path: &str, height: f32, cx: &mut Context<Self>) {
        let known = self.media.live_heights.get(path).copied().unwrap_or(super::media::LIVE_SCORE_HEIGHT);
        if (known - height).abs() > 0.5 {
            self.media.live_heights.insert(path.to_owned(), height);
            self.decorated = None;
            cx.notify();
        }
    }

    /// A live score's editor (verification runs).
    pub fn live_score_for_test(&self, path: &str) -> Option<Entity<score_editor::ScoreEditor>> {
        self.live_scores.get(path).map(|(view, _)| view.clone())
    }

    /// Focuses a live score's editor, in note input, when it next shows.
    pub fn focus_live_score(&mut self, path: &str, cx: &mut Context<Self>) {
        self.live_focus = Some(path.to_owned());
        cx.notify();
    }

    /// The embeds drawn on the visible lines.
    pub(super) fn embed_boxes(&self) -> Vec<super::embed_ui::EmbedBox> {
        let (layouts, tops, lines, decorations) = (&self.layouts, &self.tops, &self.lines, &self.line_decorations);
        super::embed_ui::embed_boxes(layouts, tops, lines, decorations, self.text_origin, self.bounds, self.layout_width)
    }

    /// Rewrites an embed's source (resizing).
    pub(super) fn replace_embed_source(&mut self, range: Range<u32>, text: &str, cx: &mut Context<Self>) {
        if self.model.replace(range, text) {
            self.changed(cx);
        }
    }

    /// Edit embed: the caret at `at`, which reveals the source.
    pub(super) fn reveal_embed_source(&mut self, at: u32, cx: &mut Context<Self>) {
        self.cell = None;
        self.model.set_selection(Sel::caret(at));
        self.decorated = None;
        self.selection_changed(cx);
    }

    fn line_index(&self, pos: u32) -> usize {
        self.lines.partition_point(|line| line.end < pos).min(self.lines.len().saturating_sub(1))
    }

    /// The popups anchored at the text: completion, the math preview and
    /// completion, the `/` menu and the reminder menu. They're built in the
    /// element's prepaint, after the lines are laid out, so a popup opened by
    /// the keystroke that changed its line starts at the line's new place.
    fn popups(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut popups = Vec::new();
        // The caret's line at `pos`, for a popup `gap` away from it, below or
        // above (`popup_place`).
        let line_at = |pos: u32, gap: f32| {
            let (caret, height) = self.caret_rect(pos)?;
            Some(crate::popup_place::Anchor { x: self.text_origin.x + caret.x, top: self.text_origin.y + caret.y, height, gap: px(gap) })
        };
        popups.extend(
            self.completion
                .as_ref()
                .and_then(|completion| {
                    let position = line_at(completion.anchor as u32, 6.)?;
                    let editor = cx.entity();
                    Some(super::completion::render(completion, crate::appearance::colors(cx), position, move |index, _window, cx| {
                        editor.update(cx, |editor, cx| editor.accept_completion(index, cx));
                    }))
                })
                .map(IntoElement::into_any_element),
        );
        popups.extend(
            self.math_preview
                .clone()
                .and_then(|layout| {
                    let head = self.model.main_selection().head;
                    let (caret, _) = self.caret_rect(head)?;
                    let at = point(self.text_origin.x + caret.x, self.text_origin.y + caret.y);
                    Some(super::math_preview::render(layout, crate::appearance::colors(cx), at))
                })
                .map(IntoElement::into_any_element),
        );
        popups.extend(
            self.math_completion
                .as_ref()
                .and_then(|(completion, selected)| {
                    let position = line_at(completion.from as u32, 2.)?;
                    let editor = cx.entity();
                    Some(super::math_completion::render(
                        completion,
                        crate::appearance::colors(cx),
                        *selected,
                        self.theme.mono_family.clone(),
                        position,
                        move |index, _window, cx| {
                            editor.update(cx, |editor, cx| editor.accept_math_completion(index, cx));
                        },
                    ))
                })
                .map(IntoElement::into_any_element),
        );
        popups.extend(
            self.slash
                .as_ref()
                .and_then(|menu| {
                    // Below the query's end, 5px down (`position`), or above.
                    let position = line_at(menu.to as u32, 5.)?;
                    let editor = cx.entity();
                    Some(super::slash_menu::render(menu, crate::appearance::colors(cx), position, move |index, _window, cx| {
                        editor.update(cx, |editor, cx| editor.accept_slash(index, cx));
                    }))
                })
                .map(IntoElement::into_any_element),
        );
        popups.extend(
            self.mention
                .as_ref()
                .and_then(|menu| {
                    // Below the caret, 5px down (`position`), or above.
                    let position = line_at(self.model.main_selection().head, 5.)?;
                    let editor = cx.entity();
                    let mention = menu.mention.clone();
                    Some(super::reminder_menu::render(menu, crate::appearance::colors(cx), position, move |window, cx| {
                        editor.update(cx, |editor, cx| {
                            match mention.clone() {
                                note_model::reminders::Mention::Menu { .. } => {
                                    editor.mention_key(EditorCommand::Enter, cx);
                                }
                                note_model::reminders::Mention::Compose { from, .. } => {
                                    editor.commit_reminder(from, true, cx);
                                }
                            }
                            window.focus(&editor.focus_handle, cx);
                        });
                    }))
                })
                .map(IntoElement::into_any_element),
        );
        // Vim's insert-mode completion (⌃X⌃L, ⌃X⌃N, ⌃X⌃P).
        popups.extend(self.vim_completion_popup(cx));
        popups
    }

    /// Caret geometry for `pos`: (top-left in content coordinates, height).
    fn caret_rect(&self, pos: u32) -> Option<(Point<Pixels>, Pixels)> {
        let index = self.line_index(pos);
        let layout = self.layouts.get(index)?;
        let line = &self.lines[index];
        let (row_index, x) = layout.caret(pos - line.start);
        let row = &layout.rows[row_index];
        let (ascent, descent) = row
            .fragments
            .iter()
            .find(|f| matches!(f.kind, FragmentKind::Text(_)))
            .map(|f| (f.ascent, f.descent))
            .unwrap_or((self.metrics.font_size * 0.97, self.metrics.font_size * 0.24));
        let top = self.tops[index] + row.baseline - ascent;
        Some((point(x, top), ascent + descent))
    }

    /// The source offset at a window point.
    fn source_at(&self, position: Point<Pixels>) -> u32 {
        if self.layouts.is_empty() {
            return 0;
        }
        let y = position.y - self.text_origin.y;
        let x = position.x - self.text_origin.x;
        if y < px(0.) {
            return 0;
        }
        let index = self.tops.partition_point(|top| *top <= y).saturating_sub(1);
        if index >= self.layouts.len() {
            return self.model.text().len() as u32;
        }
        let line = &self.lines[index];
        line.start + self.layouts[index].source_at(x, y - self.tops[index])
    }

    /// The cursor over what's at `pointer` (a link, a checkbox, a fold arrow,
    /// a tag, an embed's edges), worked out as the pointer moves
    /// (`Window::set_cursor_style_with`) rather than while drawing, so the
    /// editor isn't built again every time the pointer moves anywhere.
    fn cursor_at(&self, pointer: Point<Pixels>) -> Option<CursorStyle> {
        self.embed_cursor(pointer)
            .or_else(|| {
                self.widget_at(pointer).map(|(widget, _)| match widget {
                    Widget::Link { .. } | Widget::Checkbox { .. } | Widget::Bullet { .. } | Widget::FoldPlaceholder { .. } => {
                        CursorStyle::PointingHand
                    }
                    // `.live-editor .media-embed img { cursor: text }`.
                    // `.live-editor .note-math { cursor: text }`.
                    Widget::Rule | Widget::Embed { .. } | Widget::Reminder { .. } | Widget::Math { .. } | Widget::Chip(_) => {
                        CursorStyle::IBeam
                    }
                })
            })
            .or_else(|| self.chevron_at(pointer).map(|_| CursorStyle::PointingHand))
            .or_else(|| self.hovered_guide.map(|_| CursorStyle::PointingHand))
            .or_else(|| self.tag_at(pointer).map(|_| CursorStyle::PointingHand))
    }

    /// The widget (and its line start) at a window point, if any.
    /// The document offset of the chip whose end button (`ChipWidget::action`) is under `position`.
    fn chip_action_at(&self, position: Point<Pixels>) -> Option<u32> {
        let y = position.y - self.text_origin.y;
        let x = position.x - self.text_origin.x;
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        let layout = self.layouts.get(index)?;
        let local_y = y - self.tops[index];
        let row = layout.rows.iter().find(|row| local_y >= row.y && local_y < row.y + row.height)?;
        let fragment = row.fragments.iter().find(|f| x >= f.x && x < f.x + f.width)?;
        let (FragmentKind::Chip(chip), SourceMap::Atomic { from, .. }) = (&fragment.kind, &fragment.source) else { return None };
        let (left, right) = chip.action_bounds(fragment.x + px(super::layout::ContextChip::MARGIN))?;
        (x >= left && x < right).then(|| self.lines[index].start + from)
    }

    fn widget_at(&self, position: Point<Pixels>) -> Option<(Widget, u32)> {
        let y = position.y - self.text_origin.y;
        let x = position.x - self.text_origin.x;
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        let layout = self.layouts.get(index)?;
        let line_start = self.lines[index].start;
        let local_y = y - self.tops[index];
        let row = layout.rows.iter().find(|row| local_y >= row.y && local_y < row.y + row.height)?;
        let fragment = row.fragments.iter().find(|f| x >= f.x && x < f.x + f.width)?;
        let SourceMap::Atomic { from, .. } = fragment.source else {
            return None;
        };
        let decorations = &self.line_decorations[index];
        decorations.replacements.iter().find(|r| r.from == from).and_then(|r| r.widget.clone()).map(|w| (w, line_start))
    }

    /// The tag under a window point, if any: the point must be on the
    /// tag's drawn text (its pill), not just nearest to it. A click past
    /// the end of a line ending in a tag snaps to the tag's end; it once
    /// opened the tag from anywhere in the rest of the line (October 20,
    /// 2026).
    fn tag_at(&self, position: Point<Pixels>) -> Option<String> {
        let pos = self.source_at(position);
        let index = self.line_index(pos);
        let start = self.lines.get(index)?.start;
        let (from, to, name) = self.line_decorations.get(index)?.marks.iter().find_map(|mark| match &mark.style {
            live_preview::MarkStyle::Tag { name } if start + mark.from <= pos && pos <= start + mark.to => {
                Some((mark.from, mark.to, name.clone()))
            }
            _ => None,
        })?;
        let layout = self.layouts.get(index)?;
        let local_y = position.y - self.text_origin.y - self.tops[index];
        let x = position.x - self.text_origin.x;
        let row = layout.rows.iter().position(|row| local_y >= row.y && local_y < row.y + row.height)?;
        let (first_row, first_x) = layout.caret(from);
        let (last_row, last_x) = layout.caret(to);
        // The pill's 2px clearance on either side counts.
        let slack = px(2.);
        let inside =
            row >= first_row && row <= last_row && (row != first_row || x >= first_x - slack) && (row != last_row || x <= last_x + slack);
        inside.then_some(name)
    }

    // ----- Editing ----------------------------------------------------------

    /// Restarts `mathEditPreview`'s pause: any edit or move hides the popup;
    /// 180 ms later, if the selection is inside a formula with source, it
    /// shows that formula.
    fn schedule_math_preview(&mut self, cx: &mut Context<Self>) {
        self.math_preview = None;
        if !(self.math_switches.rendering && self.math_switches.edit_preview) {
            self._math_preview_timer = None;
            return;
        }
        self._math_preview_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(180)).await;
            let _ = this.update(cx, |this, cx| {
                if !this.was_focused || this.marked.is_some() || this.mode == ViewMode::Reading {
                    return;
                }
                let sel = this.model.main_selection();
                let region =
                    this.math_region_at(sel.from()).filter(|m| sel.from() > m.from && sel.to() < m.to && !m.source.trim().is_empty());
                if let Some(region) = region {
                    // Laid out on the next frame, which has a window.
                    this.math_preview_pending = Some((region.source, region.display));
                    cx.notify();
                }
            });
        }));
    }

    /// Pasted text at the selection.
    pub(super) fn insert_pasted(&mut self, text: &str, cx: &mut Context<Self>) {
        self.marked = None;
        if self.model.paste(text) {
            self.changed(cx);
        }
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.hovered_guide = None;
        // Before render, so the picker shows this edit's matches this frame.
        self.sync_completion(self.was_focused);
        self.sync_slash(true);
        self.sync_math_completion();
        self.math_preview_pending = None;
        self.schedule_math_preview(cx);
        self.sync_mention(true, cx);
        self.autoscroll = true;
        self.pause_blink(cx);
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        self.sync_completion(self.was_focused);
        self.sync_slash(false);
        self.sync_math_completion();
        self.math_preview_pending = None;
        self.schedule_math_preview(cx);
        self.sync_mention(false, cx);
        self.autoscroll = true;
        self.pause_blink(cx);
        cx.notify();
    }

    /// Runs a key command through `editor_core`, with this view's layout.
    fn exec(&mut self, command: EditorCommand, cx: &mut Context<Self>) {
        self.marked = None;
        if self.embed_key(command, cx) {
            return;
        }
        if self.mode == ViewMode::Reading && is_edit(command) {
            return;
        }
        if self.cell_key(command, cx) {
            return;
        }
        if self.completion_key(command, cx)
            || self.slash_key(command, cx)
            || self.mention_key(command, cx)
            || self.math_completion_key(command, cx)
        {
            return;
        }
        let hooks = Hooks { lines: &self.lines, layouts: &self.layouts, atomic: &self.atomic };
        let (collapsed, focus) = self.command_context();
        let (handled, changed) = self.model.command(command, &hooks, &collapsed, focus);
        if changed {
            self.changed(cx);
        } else if handled {
            self.selection_changed(cx);
        } else if command == EditorCommand::SimplifySelection && self.search_panel.is_some() {
            // `searchKeymap`'s Escape, after the default keymap's.
            self.search_panel = None;
            self._search_subscription = None;
            cx.notify();
        }
    }

    /// The collapsed folds and bullet focus, as list commands take them.
    fn command_context(&self) -> (Vec<editor_core::view::FoldRegion>, Option<editor_core::view::FocusTarget>) {
        let collapsed = self
            .folds
            .regions()
            .iter()
            .filter(|region| self.folds.is_collapsed(region.anchor))
            .map(|region| editor_core::view::FoldRegion { anchor: region.anchor, from: region.from, to: region.to })
            .collect();
        let focus = self.focus.target().map(|target| editor_core::view::FocusTarget { anchor: target.anchor, to: target.to });
        (collapsed, focus)
    }

    // ----- Cursor blink -------------------------------------------------------

    fn pause_blink(&mut self, cx: &mut Context<Self>) {
        self.cursor_visible = true;
        self.blink_epoch += 1;
        let epoch = self.blink_epoch;
        self._blink = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            loop {
                let alive = this
                    .update(cx, |this, cx| {
                        if this.blink_epoch != epoch {
                            return false;
                        }
                        this.cursor_visible = !this.cursor_visible;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(530)).await;
            }
        }));
    }

    // ----- Mouse ------------------------------------------------------------------

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(thumb) = self.thumb_bounds() {
            let gutter = Bounds::new(point(thumb.left() - px(2.), self.bounds.top()), size(px(12.), self.bounds.size.height));
            if gutter.contains(&event.position) {
                if !thumb.contains(&event.position) {
                    // Page toward the click, like a native track click.
                    let page = self.bounds.size.height * 0.9;
                    self.scroll_by(if event.position.y < thumb.top() { -page } else { page });
                }
                self.thumb_drag = Some((event.position.y, self.scroll_y));
                cx.notify();
                return;
            }
        }
        if self.focus.target().is_some()
            && let Some(target) =
                self.crumbs().into_iter().find(|crumb| crumb.bounds.contains(&event.position)).and_then(|crumb| crumb.target)
        {
            self.focus_at(target, cx);
            return;
        }
        // Buttons act on every press: rapid clicks arrive as double and triple
        // clicks, which must not turn into word or line selection.
        if let Some(anchor) = self.chevron_at(event.position) {
            self.toggle_fold(anchor, cx);
            return;
        }
        if let Some(anchor) = self.guide_at(event.position) {
            self.hovered_guide = None;
            self.toggle_fold(anchor, cx);
            return;
        }
        window.focus(&self.focus_handle, cx);
        // A chip's end button (a citation's pencil) acts; the caret stays.
        if let Some(at) = self.chip_action_at(event.position) {
            cx.emit(EditorEvent::ChipAction { at });
            return;
        }
        // Resize handles, Edit embed, players, PDF regions (`super::embed_ui`).
        if self.embed_mouse_down(event, cx) {
            return;
        }
        self.marked = None;
        // A press outside the menu dismisses its query (`outside`).
        if let Some(menu) = self.slash.take() {
            self.slash_dismissed = menu.signature();
        }
        // A press outside the mention popup closes it until the next update.
        self.mention = None;
        // A click in the box of the cell being edited (which can reach over
        // the next cells) puts its caret there.
        if let Some(offset) = self.editing_cell_offset_at(event.position) {
            // A double click selects a word, a triple click the cell; a drag
            // from there selects (`cell_drag`).
            if let Some(cell) = self.cell.as_mut() {
                let pressed = match event.click_count {
                    0 | 1 => offset..offset,
                    2 => cell.word_at(offset),
                    _ => 0..cell.value.len(),
                };
                if event.modifiers.shift && event.click_count <= 1 {
                    cell.head = offset;
                    self.cell_drag = Some(cell.anchor..cell.anchor);
                } else {
                    cell.anchor = pressed.start;
                    cell.head = pressed.end;
                    self.cell_drag = Some(pressed);
                }
            }
            self.pause_blink(cx);
            cx.notify();
            return;
        }
        // A cell of players only: a press beside the player doesn't edit
        // it, so a near miss is harmless. A double click there (not one that
        // started on the player) still does.
        let after_player = std::mem::take(&mut self.media.ui.pressed_player);
        if self.player_cell_at(event.position) && (event.click_count <= 1 || after_player) {
            return;
        }
        // Tables and callouts: edit a cell, use a table tool, or reveal a
        // callout's source where it was clicked.
        if let Some((target, from, _to)) = self.block_at(event.position) {
            use super::blocks::Target;
            // A link in a table cell or a callout is followed, not edited.
            if matches!(target, Target::Cell { .. } | Target::Source(_))
                && let Some(link) = self.block_link_at(event.position)
            {
                cx.emit(EditorEvent::OpenLink { target: link, new_tab: event.modifiers.platform });
                return;
            }
            match target {
                Target::Cell { row, column } => {
                    if self.cell.as_ref().is_some_and(|c| c.table == from && c.row == row && c.column == column) {
                        return;
                    }
                    // Editing starts with the caret where the cell was
                    // pressed, and a drag from there selects.
                    self.activate_cell(from, row, column, cx);
                    if let Some(offset) = self.block_cell_offset_at(event.position, row, column)
                        && let Some(cell) = self.cell.as_mut()
                    {
                        let mut offset = offset.min(cell.value.len());
                        while !cell.value.is_char_boundary(offset) {
                            offset -= 1;
                        }
                        cell.anchor = offset;
                        cell.head = offset;
                        self.cell_drag = Some(offset..offset);
                    }
                }
                Target::AddRow | Target::AddColumn => {
                    self.cell = None;
                    let Some(model) = self.table_model(from) else { return };
                    let (changes, row, column) = if target == Target::AddRow {
                        (vec![note_model::table::add_table_row(&model)], model.rows.len(), 0)
                    } else {
                        (note_model::table::add_table_column(&model), 0, model.columns())
                    };
                    // One change set: apply from the end so offsets hold.
                    let mut changes = changes;
                    changes.sort_by_key(|c| std::cmp::Reverse(c.from));
                    for change in changes {
                        self.model.replace(change.from as u32..change.to as u32, &change.insert);
                    }
                    self.changed(cx);
                    self.decorated = None;
                    self.activate_cell(from, row, column, cx);
                }
                Target::TableSource => {
                    self.cell = None;
                    self.revealed_table = Some(from);
                    self.model.set_selection(Sel::caret(from));
                    self.decorated = None;
                    self.selection_changed(cx);
                }
                Target::Source(pos) => {
                    self.cell = None;
                    self.model.set_selection(Sel::caret(pos));
                    self.decorated = None;
                    self.selection_changed(cx);
                }
            }
            return;
        }
        if self.cell.take().is_some() {
            self.decorated = None;
        }
        // Button-like widgets act on every press, as their `<button>`s do.
        if event.click_count > 1
            && !event.modifiers.shift
            && let Some((widget, line_start)) = self.widget_at(event.position)
        {
            match widget {
                Widget::Checkbox { .. } if self.mode == ViewMode::Reading => return,
                Widget::Checkbox { from, checked } => {
                    let at = line_start + from + 1;
                    if self.model.replace(at..at + 1, if checked { " " } else { "x" }) {
                        self.changed(cx);
                    }
                    return;
                }
                Widget::Bullet { .. } => return,
                Widget::FoldPlaceholder { anchor } => {
                    self.toggle_fold(anchor, cx);
                    return;
                }
                _ => {}
            }
        }
        // Widgets act on click.
        if event.click_count == 1 && !event.modifiers.shift {
            if let Some((widget, line_start)) = self.widget_at(event.position) {
                match widget {
                    // Reading view's task checkboxes are disabled (react-markdown's
                    // default `<input type=checkbox disabled>`).
                    Widget::Checkbox { .. } if self.mode == ViewMode::Reading => return,
                    Widget::Checkbox { from, checked } => {
                        let at = line_start + from + 1;
                        if self.model.replace(at..at + 1, if checked { " " } else { "x" }) {
                            self.changed(cx);
                        }
                        return;
                    }
                    Widget::Bullet { position, .. } => {
                        self.focus_at(Some((line_start + position) as usize), cx);
                        return;
                    }
                    Widget::FoldPlaceholder { anchor } => {
                        self.toggle_fold(anchor, cx);
                        return;
                    }
                    Widget::Math { .. } => {
                        // `MathWidget`'s mousedown: edit the formula.
                        let pos = self.source_at(event.position);
                        if let Some(region) = self.math_region_at(pos) {
                            self.model.set_selection(Sel::caret(region.from + region.delimiter));
                            self.selection_changed(cx);
                        }
                        return;
                    }
                    // A drawing embed opens its drawing; other embeds reveal
                    // their source, as any click on an atom's edge does.
                    Widget::Embed { target, .. } => {
                        let line = self.line_decorations.get(self.line_index(line_start));
                        if let Some(link) = line.and_then(|line| super::media::drawing_link(line, &target)) {
                            cx.emit(EditorEvent::OpenLink { target: link, new_tab: event.modifiers.platform });
                            return;
                        }
                    }
                    Widget::Link { from, target, .. } => {
                        if event.modifiers.alt {
                            self.model.set_selection(Sel::caret(line_start + from + 1));
                            self.selection_changed(cx);
                        } else {
                            cx.emit(EditorEvent::OpenLink { target, new_tab: event.modifiers.platform });
                        }
                        return;
                    }
                    _ => {}
                }
            }
            if !event.modifiers.alt
                && let Some(tag) = self.tag_at(event.position)
            {
                cx.emit(EditorEvent::OpenLink {
                    // `pageLink(tag.name)`, as Electron's tag click follows it.
                    target: note_model::rename::page_link(&tag),
                    new_tab: event.modifiers.platform,
                });
                return;
            }
        }
        let pos = self.source_at(event.position);
        let unit = match event.click_count {
            1 => DragUnit::Char,
            2 => DragUnit::Word,
            _ => DragUnit::Line,
        };
        let anchor = match unit {
            DragUnit::Char => pos..pos,
            DragUnit::Word => self.model.word_at(pos),
            DragUnit::Line => self.model.line_at(pos),
        };
        let add = event.modifiers.secondary() && !event.modifiers.shift && self.mode != ViewMode::Reading;
        let sel = if event.modifiers.shift {
            let current = self.model.main_selection();
            Sel { anchor: current.anchor, head: pos }
        } else {
            Sel { anchor: anchor.start, head: anchor.end }
        };
        if add {
            self.model.add_selection(sel);
        } else {
            self.model.set_selection(sel);
        }
        self.drag = Some(Drag {
            origin: event.position,
            anchor,
            unit,
            moved: false,
            add,
            reveal: self.model.selections(),
            reveal_head: self.model.main_selection().head,
        });
        self.selection_changed(cx);
    }

    /// The selections live preview reveals around: during a pointer drag,
    /// those the press left ([`Drag::reveal`]).
    pub(super) fn reveal_selections(&self) -> Vec<Sel> {
        match &self.drag {
            Some(drag) => drag.reveal.clone(),
            None => self.model.selections(),
        }
    }

    /// The main selection's head for revealing ([`Self::reveal_selections`]).
    pub(super) fn reveal_head(&self) -> u32 {
        self.drag.as_ref().map_or_else(|| self.model.main_selection().head, |drag| drag.reveal_head)
    }

    fn mouse_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(pressed) = self.cell_drag.clone() {
            if let Some(offset) = self.editing_cell_offset(position, true)
                && let Some(cell) = self.cell.as_mut()
            {
                let extent = if pressed.is_empty() { offset..offset } else { cell.word_at(offset) };
                let (anchor, head) =
                    if extent.start < pressed.start { (pressed.end, extent.start) } else { (pressed.start, extent.end.max(pressed.end)) };
                if (cell.anchor, cell.head) != (anchor, head) {
                    cell.anchor = anchor;
                    cell.head = head;
                    self.pause_blink(cx);
                    cx.notify();
                }
            }
            return;
        }
        let Some(mut drag) = self.drag.clone() else { return };
        if !drag.moved {
            let dx = f32::from(position.x - drag.origin.x);
            let dy = f32::from(position.y - drag.origin.y);
            if (dx * dx + dy * dy).sqrt() <= 4. {
                return;
            }
            drag.moved = true;
            self.drag = Some(drag.clone());
        }
        let pos = self.source_at(position);
        let (anchor, head) = match drag.unit {
            DragUnit::Char => (drag.anchor.start, pos),
            DragUnit::Word | DragUnit::Line => {
                let unit = if drag.unit == DragUnit::Word { self.model.word_at(pos) } else { self.model.line_at(pos) };
                if pos < drag.anchor.start { (drag.anchor.end, unit.start) } else { (drag.anchor.start, unit.end.max(drag.anchor.end)) }
            }
        };
        if drag.add {
            self.model.set_main_selection(Sel { anchor, head });
        } else {
            self.model.set_selection(Sel { anchor, head });
        }
        // Drag past the edges scrolls.
        if position.y < self.bounds.top() {
            self.scroll_by(position.y - self.bounds.top());
        } else if position.y > self.bounds.bottom() {
            self.scroll_by(position.y - self.bounds.bottom());
        }
        self.pause_blink(cx);
        cx.notify();
    }

    /// The scrollbar's track: its inset from the top and its length. A
    /// compact editor keeps it within its padding, clear of its host's
    /// rounded corners (the chat composer's 16 px ones; the corner guard).
    fn thumb_track(&self) -> (Pixels, Pixels) {
        let (top, bottom) = match self.compact {
            Some(c) => (px(c.top.max(2.)), px(c.bottom.max(2.))),
            None => (px(2.), px(2.)),
        };
        (top, (self.bounds.size.height - top - bottom).max(px(0.)))
    }

    /// The scrollbar thumb's bounds (window coordinates), when the note is
    /// taller than the pane: 8px wide, 2px from the right edge, at least
    /// 32px long.
    fn thumb_bounds(&self) -> Option<Bounds<Pixels>> {
        let viewport = self.bounds.size.height;
        let content = self.content_height();
        // Less than a pixel over is the bounds' rounding, not text to scroll to.
        if content <= viewport + px(1.) || viewport <= px(0.) {
            return None;
        }
        let (inset_top, track) = self.thumb_track();
        let length = (track * (viewport / content)).max(px(32.)).min(track);
        let max_scroll = content - viewport;
        let top = self.bounds.top() + inset_top + (track - length) * (self.scroll_y / max_scroll);
        Some(Bounds::new(point(self.bounds.right() - px(10.), top), size(px(8.), length)))
    }

    fn drag_thumb(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let (Some((start_y, start_scroll)), Some(thumb)) = (self.thumb_drag, self.thumb_bounds()) else {
            return;
        };
        let viewport = self.bounds.size.height;
        let travel = (self.thumb_track().1 - thumb.size.height).max(px(1.));
        let max_scroll = self.content_height() - viewport;
        self.scroll_y = px(0.);
        self.scroll_by(start_scroll + (y - start_y) * (max_scroll / travel));
        cx.notify();
    }

    fn scroll_by(&mut self, delta: Pixels) {
        let max = (self.content_height() - self.bounds.size.height).max(px(0.));
        self.scroll_y = (self.scroll_y + delta).clamp(px(0.), max);
    }

    /// Scrolls so the caret is visible, with a line of margin.
    fn reveal_caret(&mut self) {
        let Some((caret, height)) = self.caret_rect(self.model.main_selection().head) else {
            return;
        };
        let margin = self.metrics.line_height;
        let top = caret.y + px(self.pad().0) + self.header_height();
        let viewport = self.viewport_height();
        // A scroll key's motion in flight: what counts is where it lands.
        let headed = self.scroll_y + self.key_scroll.remaining().y;
        if self.key_scroll.active() {
            if top - margin >= headed && top + height + margin <= headed + viewport {
                return;
            }
            self.key_scroll.stop();
        }
        if top - margin < self.scroll_y {
            self.scroll_y = (top - margin).max(px(0.));
        } else if top + height + margin > self.scroll_y + viewport {
            self.scroll_y = top + height + margin - viewport;
        }
        let max = (self.content_height() - viewport).max(px(0.));
        self.scroll_y = self.scroll_y.clamp(px(0.), max);
    }
}

/// Splits document-offset tokens into each line's line-relative tokens.
fn distribute_tokens(tokens: &[(u32, u32, code_highlight::TokenClass)], lines: &[Range<u32>], split: &mut [LineDecorations]) {
    for &(from, to, class) in tokens {
        let mut index = lines.partition_point(|line| line.end < from);
        while index < lines.len() && lines[index].start < to {
            let line = &lines[index];
            let (start, end) = (from.max(line.start), to.min(line.end));
            if start < end {
                split[index].tokens.push((start - line.start, end - line.start, class));
            }
            index += 1;
        }
    }
}

/// Commands that change the document (blocked in Reading view).
fn is_edit(command: EditorCommand) -> bool {
    use EditorCommand::*;
    matches!(
        command,
        Enter
            | ShiftEnter
            | InsertBlankLine
            | Tab
            | ShiftTab
            | IndentMore
            | IndentLess
            | Backspace
            | Delete
            | DeleteCharBackward
            | DeleteGroupBackward
            | DeleteGroupForward
            | DeleteLineBoundaryBackward
            | DeleteLineBoundaryForward
            | DeleteToLineEnd
            | Undo
            | Redo
    )
}

/// The layout queries `editor_core`'s commands ask the view: hidden syntax
/// is atomic, line boundaries are visual rows, and vertical motion keeps a
/// pixel goal column.
struct Hooks<'a> {
    lines: &'a [Range<u32>],
    layouts: &'a [Rc<LineLayout>],
    atomic: &'a [Range<u32>],
}

impl Hooks<'_> {
    fn line_index(&self, pos: u32) -> usize {
        self.lines.partition_point(|line| line.end < pos).min(self.lines.len().saturating_sub(1))
    }

    /// The source offset nearest `x` on the row before or after `pos`'s.
    fn vertical_target(&self, pos: u32, x: Pixels, down: bool, rows: usize) -> Option<u32> {
        let mut index = self.line_index(pos);
        let mut layout = self.layouts.get(index)?;
        let mut row = layout.row_for_source(pos - self.lines[index].start);
        for _ in 0..rows {
            if down {
                if row + 1 < layout.rows.len() {
                    row += 1;
                } else if index + 1 < self.layouts.len() {
                    index += 1;
                    layout = &self.layouts[index];
                    row = 0;
                } else {
                    return Some(self.lines.last()?.end);
                }
            } else if row > 0 {
                row -= 1;
            } else if index > 0 {
                index -= 1;
                layout = &self.layouts[index];
                row = layout.rows.len() - 1;
            } else {
                return Some(0);
            }
        }
        let target = &layout.rows[row];
        Some(self.lines[index].start + layout.source_at(x, target.y + target.height / 2.))
    }
}

impl ViewHooks for Hooks<'_> {
    fn skip_atomic(&self, _state: &EditorState, pos: usize, forward: bool) -> usize {
        let pos32 = pos as u32;
        for range in self.atomic {
            if pos32 > range.start && pos32 < range.end {
                return (if forward { range.end } else { range.start }) as usize;
            }
        }
        pos
    }

    fn line_boundary(&self, _state: &EditorState, pos: usize, forward: bool, include_wrap: bool) -> Option<usize> {
        if !include_wrap {
            return None;
        }
        let pos = pos as u32;
        let index = self.line_index(pos);
        let layout = self.layouts.get(index)?;
        let start = self.lines[index].start;
        let row = &layout.rows[layout.row_for_source(pos - start)];
        Some((start + if forward { row.source.end } else { row.source.start }) as usize)
    }

    fn move_vertically(&self, _state: &EditorState, range: CoreRange, forward: bool, by_page: bool) -> Option<CoreRange> {
        let head = range.head() as u32;
        let index = self.line_index(head);
        let layout = self.layouts.get(index)?;
        let goal = match range.goal_column {
            Some(goal) => px(goal),
            None => layout.caret(head - self.lines[index].start).1,
        };
        // A page is a screenful of rows, roughly; CodeMirror moves by the
        // viewport height.
        let rows = if by_page { 30 } else { 1 };
        let target = self.vertical_target(head, goal, forward, rows)?;
        let target = self.skip_atomic(_state, target as usize, forward);
        Some(EditorSelection::cursor(target, 0).with_goal_column(Some(f32::from(goal))))
    }
}

/// Line ranges without their newlines; a trailing newline makes a final
/// empty line, as in CodeMirror.
pub fn split_lines(text: &str) -> Vec<Range<u32>> {
    let mut lines = Vec::new();
    let mut start = 0u32;
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            lines.push(start..index as u32);
            start = index as u32 + 1;
        }
    }
    lines.push(start..text.len() as u32);
    lines
}

// ----- Byte / UTF-16 conversion for the platform input handler ---------------

fn utf16_to_byte(text: &str, utf16: usize) -> u32 {
    let mut count = 0;
    for (index, c) in text.char_indices() {
        if count >= utf16 {
            return index as u32;
        }
        count += c.len_utf16();
    }
    text.len() as u32
}

fn byte_to_utf16(text: &str, byte: u32) -> usize {
    text[..(byte as usize).min(text.len())].encode_utf16().count()
}

impl EntityInputHandler for NoteEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = match &self.cell {
            Some(cell) => cell.value.as_str(),
            None => self.model.text(),
        };
        let (start, end) = (utf16_to_byte(text, range.start), utf16_to_byte(text, range.end));
        *adjusted = Some(byte_to_utf16(text, start)..byte_to_utf16(text, end));
        Some(text[start as usize..end as usize].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if let Some(cell) = &self.cell {
            let selection = cell.selection();
            return Some(UTF16Selection {
                range: byte_to_utf16(&cell.value, selection.start as u32)..byte_to_utf16(&cell.value, selection.end as u32),
                reversed: cell.head < cell.anchor,
            });
        }
        let sel = self.model.main_selection();
        let text = self.model.text();
        Some(UTF16Selection { range: byte_to_utf16(text, sel.from())..byte_to_utf16(text, sel.to()), reversed: sel.head < sel.anchor })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        if let Some(cell) = &self.cell {
            return cell.marked.as_ref().map(|r| byte_to_utf16(&cell.value, r.start as u32)..byte_to_utf16(&cell.value, r.end as u32));
        }
        let text = self.model.text();
        self.marked.as_ref().map(|r| byte_to_utf16(text, r.start)..byte_to_utf16(text, r.end))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        if let Some(cell) = self.cell.as_mut() {
            cell.marked = None;
        }
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, new_text: &str, _window: &mut Window, cx: &mut Context<Self>) {
        // Resize mode's frame has the keyboard: typing goes nowhere.
        if self.media.ui.resizing() {
            return;
        }
        if let Some(cell) = self.cell.as_mut() {
            let range = range.map(|r| utf16_to_byte(&cell.value, r.start) as usize..utf16_to_byte(&cell.value, r.end) as usize);
            let range = cell.marked.clone().or(range);
            cell.replace(range, new_text);
            self.write_cell(cx);
            return;
        }
        let range = range.map(|r| {
            let text = self.model.text();
            utf16_to_byte(text, r.start)..utf16_to_byte(text, r.end)
        });
        if self.mode == ViewMode::Reading {
            return;
        }
        // Vim's normal and visual modes take no text (a key the engine
        // passed to the app, such as Space, mustn't type).
        if self.marked.is_none() && !crate::vim_mode::takes_text(self.model.vim().filter(|_| crate::vim_mode::enabled(cx))) {
            return;
        }
        let started = std::time::Instant::now();
        let changed = match (range, self.marked.take()) {
            // Committing a composition: one more update to the marked text.
            (_, Some(marked)) => self.model.compose(marked, new_text, None, false),
            // The platform names a range (autocorrect, accent menu).
            (Some(range), None) => self.model.insert_in_range(range, new_text),
            // Plain typing: pairing and list rules apply.
            (None, None) => self.model.insert(new_text),
        };
        self.typed = true;
        log::debug!("model insert took {:.2} ms", started.elapsed().as_secs_f64() * 1000.);
        if changed {
            self.changed(cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(cell) = self.cell.as_mut() {
            let range = range
                .map(|r| utf16_to_byte(&cell.value, r.start) as usize..utf16_to_byte(&cell.value, r.end) as usize)
                .or(cell.marked.clone())
                .unwrap_or_else(|| cell.selection());
            let start = range.start;
            cell.replace(Some(range), new_text);
            cell.marked = (!new_text.is_empty()).then(|| start..start + new_text.len());
            if let Some(r) = new_selected {
                cell.anchor = start + utf16_to_byte(new_text, r.start) as usize;
                cell.head = start + utf16_to_byte(new_text, r.end) as usize;
            }
            self.write_cell(cx);
            return;
        }
        if self.mode == ViewMode::Reading {
            return;
        }
        if self.marked.is_none() && !crate::vim_mode::takes_text(self.model.vim().filter(|_| crate::vim_mode::enabled(cx))) {
            return;
        }
        let text = self.model.text();
        let starting = self.marked.is_none();
        let range = range
            .map(|r| utf16_to_byte(text, r.start)..utf16_to_byte(text, r.end))
            .or(self.marked.clone())
            .unwrap_or_else(|| self.model.main_selection().range());
        let start = range.start;
        let selected = new_selected.map(|r| (utf16_to_byte(new_text, r.start) as usize, utf16_to_byte(new_text, r.end) as usize));
        let changed = self.model.compose(range, new_text, selected, starting);
        self.marked = (!new_text.is_empty()).then(|| start..start + new_text.len() as u32);
        if changed {
            self.changed(cx);
        } else {
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.cell.is_some()
            && let Some((caret, _)) = self.cell_geometry()
        {
            return caret.or_else(|| self.cell_geometry().and_then(|(_, rects)| rects.first().copied()));
        }
        let pos = utf16_to_byte(self.model.text(), range_utf16.start);
        let (caret, height) = self.caret_rect(pos)?;
        Some(Bounds::new(point(self.text_origin.x + caret.x, self.text_origin.y + caret.y), size(px(2.), height)))
    }

    fn accepts_text_input(&self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        // In Vim's normal mode keys are commands, so input methods stay out.
        self.mode != ViewMode::Reading
            && (self.cell.is_some() || crate::vim_mode::takes_text(self.model.vim().filter(|_| crate::vim_mode::enabled(cx))))
    }

    fn character_index_for_point(&mut self, point: Point<Pixels>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        let pos = self.source_at(point);
        Some(byte_to_utf16(self.model.text(), pos))
    }
}

impl Render for NoteEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        if focused != self.was_focused {
            self.was_focused = focused;
            if focused {
                self.pause_blink(cx);
            } else if self.cell.take().is_some() {
                // Like the textarea losing focus: editing the cell ends.
                self.decorated = None;
            }
            if !focused {
                // Resize mode's frame lost focus.
                self.end_embed_resize(cx);
            }
            self.sync_slash(false);
            self.sync_mention(false, cx);
        }
        if let Some((source, display)) = self.math_preview_pending.take() {
            self.math_preview = Some(self.math_cache.layout(&source, display, self.metrics.font_size, self.theme.text, window));
        }
        if !focused {
            self.math_preview = None;
        }
        let mut context = KeyContext::new_with_defaults();
        // A live score (or its LilyPond text) has the keys: the note's own
        // bindings stay out, or keys the score doesn't use (⌥↑, ⌘B…) would
        // edit the note around it.
        let score_focused = self.live_scores.values().any(|(view, _)| view.read(cx).focus_handle(cx).contains_focused(window, cx))
            || self.rolls.values().any(|(view, _)| view.read(cx).focus_handle().contains_focused(window, cx));
        if score_focused {
            context.add("NoteEditorScore");
        } else {
            context.add(CONTEXT);
        }
        // `vim_mode == normal` (or insert, visual, replace) for bindings
        // that apply in one Vim state (docs/keymaps.md, Modes).
        if score_focused {
            // The score's keys are its own, Vim mode's too.
        } else if self.sync_vim(cx)
            && let Some(vim) = self.model.vim()
        {
            context.set(
                "vim_mode",
                match vim.mode() {
                    editor_core::vim::Mode::Insert => "insert",
                    editor_core::vim::Mode::Replace => "replace",
                    editor_core::vim::Mode::Visual | editor_core::vim::Mode::VisualLine | editor_core::vim::Mode::VisualBlock => "visual",
                    editor_core::vim::Mode::OperatorPending => "operator",
                    editor_core::vim::Mode::Normal => "normal",
                },
            );
        } else if crate::vim_mode::enabled(cx) {
            // Reading view in Vim mode: no engine, no text; the app's Vim
            // layer takes its keys (`vim_layer::table::classify`).
            context.set("vim_mode", "read");
        }
        let entity = cx.entity();
        let source = self.mode == ViewMode::Source;
        let root = div()
            .id("note-editor")
            .relative()
            .key_context(context)
            .track_focus(&self.focus_handle)
            .size_full()
            .cursor(CursorStyle::IBeam)
            .on_drop(cx.listener(|this, drag: &crate::library_drag::LibraryDrag, window, cx| {
                this.drop_text(&drag.embeds(), window.mouse_position(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &CharLeft, _, cx| this.exec(EditorCommand::CharLeft { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &CharRight, _, cx| this.exec(EditorCommand::CharRight { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &LineUp, _, cx| this.exec(EditorCommand::LineUp { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &LineDown, _, cx| this.exec(EditorCommand::LineDown { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &GroupLeft, _, cx| this.exec(EditorCommand::GroupLeft { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &GroupRight, _, cx| this.exec(EditorCommand::GroupRight { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.exec(EditorCommand::Home { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.exec(EditorCommand::End { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &LineStart, _, cx| this.exec(EditorCommand::LineStart { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &LineEnd, _, cx| this.exec(EditorCommand::LineEnd { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &DocStart, _, cx| this.exec(EditorCommand::DocStart { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &DocEnd, _, cx| this.exec(EditorCommand::DocEnd { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.exec(EditorCommand::PageUp { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.exec(EditorCommand::PageDown { extend: false }, cx)))
            .on_action(cx.listener(|this, _: &SelectCharLeft, _, cx| this.exec(EditorCommand::CharLeft { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectCharRight, _, cx| this.exec(EditorCommand::CharRight { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectLineUp, _, cx| this.exec(EditorCommand::LineUp { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectLineDown, _, cx| this.exec(EditorCommand::LineDown { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectGroupLeft, _, cx| this.exec(EditorCommand::GroupLeft { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectGroupRight, _, cx| this.exec(EditorCommand::GroupRight { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectHome, _, cx| this.exec(EditorCommand::Home { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectEnd, _, cx| this.exec(EditorCommand::End { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectLineStart, _, cx| this.exec(EditorCommand::LineStart { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectLineEnd, _, cx| this.exec(EditorCommand::LineEnd { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectDocStart, _, cx| this.exec(EditorCommand::DocStart { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectDocEnd, _, cx| this.exec(EditorCommand::DocEnd { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectPageUp, _, cx| this.exec(EditorCommand::PageUp { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectPageDown, _, cx| this.exec(EditorCommand::PageDown { extend: true }, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.exec(EditorCommand::SelectAll, cx)))
            .on_action(cx.listener(|this, _: &SelectLine, _, cx| this.exec(EditorCommand::SelectLine, cx)))
            .on_action(cx.listener(|this, _: &SimplifySelection, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| this.exec(EditorCommand::Backspace, cx)))
            .on_action(cx.listener(|this, _: &Delete, _, cx| this.exec(EditorCommand::Delete, cx)))
            .on_action(cx.listener(|this, _: &DeleteCharBackward, _, cx| this.exec(EditorCommand::DeleteCharBackward, cx)))
            .on_action(cx.listener(|this, _: &DeleteGroupBackward, _, cx| this.exec(EditorCommand::DeleteGroupBackward, cx)))
            .on_action(cx.listener(|this, _: &DeleteGroupForward, _, cx| this.exec(EditorCommand::DeleteGroupForward, cx)))
            .on_action(cx.listener(|this, _: &DeleteLineBoundaryBackward, _, cx| this.exec(EditorCommand::DeleteLineBoundaryBackward, cx)))
            .on_action(cx.listener(|this, _: &DeleteLineBoundaryForward, _, cx| this.exec(EditorCommand::DeleteLineBoundaryForward, cx)))
            .on_action(cx.listener(|this, _: &DeleteToLineEnd, _, cx| this.exec(EditorCommand::DeleteToLineEnd, cx)))
            .on_action(cx.listener(|this, _: &Enter, _, cx| this.exec(EditorCommand::Enter, cx)))
            .on_action(cx.listener(|this, _: &ShiftEnter, _, cx| this.exec(EditorCommand::ShiftEnter, cx)))
            .on_action(cx.listener(|this, _: &InsertBlankLine, _, cx| this.exec(EditorCommand::InsertBlankLine, cx)))
            .on_action(cx.listener(|this, _: &Tab, _, cx| this.exec(EditorCommand::Tab, cx)))
            .on_action(cx.listener(|this, _: &ShiftTab, _, cx| this.exec(EditorCommand::ShiftTab, cx)))
            .on_action(cx.listener(|this, _: &IndentMore, _, cx| this.exec(EditorCommand::IndentMore, cx)))
            .on_action(cx.listener(|this, _: &IndentLess, _, cx| this.exec(EditorCommand::IndentLess, cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.exec(EditorCommand::Undo, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.exec(EditorCommand::Redo, cx)))
            .on_action(cx.listener(|this, _: &UndoSelection, _, cx| this.exec(EditorCommand::UndoSelection, cx)))
            .on_action(cx.listener(|this, _: &RedoSelection, _, cx| this.exec(EditorCommand::RedoSelection, cx)))
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| this.open_search(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleBold, _, cx| this.toggle_marker("**", cx)))
            .on_action(cx.listener(|this, _: &ToggleItalic, _, cx| this.toggle_marker("*", cx)))
            .on_action(cx.listener(|this, _: &ToggleStrikethrough, _, cx| this.toggle_marker("~~", cx)))
            .on_action(cx.listener(|this, _: &ToggleHighlight, _, cx| this.toggle_marker("==", cx)))
            .on_action(cx.listener(|this, _: &ToggleInlineCode, _, cx| this.toggle_marker("`", cx)))
            .on_action(cx.listener(|this, _: &InsertLink, _, cx| this.insert_link(cx)))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| this.find(true, window, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| this.find(false, window, cx)))
            .on_action(cx.listener(|this, _: &SelectNextOccurrence, _, cx| {
                if this.cell.is_none() && this.model.run_selection(editor_core::commands::select_next_occurrence) {
                    this.selection_changed(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectSelectionMatches, _, cx| {
                if this.cell.is_none() && this.model.run_selection(editor_core::commands::select_selection_matches) {
                    this.selection_changed(cx);
                }
            }))
            // `blockCommands`' Mod-Shift-B / Mod-Alt-Shift-B: choose a block to
            // reference or embed in place of the selection.
            .on_action(cx.listener(|this, _: &ChooseBlockReference, _, cx| {
                if this.cell.is_none() {
                    this.choose_block_for_selection(note_model::blocks::ReferenceKind::Reference, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ChooseBlockEmbed, _, cx| {
                if this.cell.is_none() {
                    this.choose_block_for_selection(note_model::blocks::ReferenceKind::Embed, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CopyBlockEmbed, _, cx| {
                let sel = this.model.main_selection();
                if this.cell.is_none() && sel.is_empty() && this.model.selections().len() == 1 {
                    this.copy_blocks(sel.head as usize, None, note_model::blocks::ReferenceKind::Embed, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                // `blockCommands`' Cmd-C with an empty selection: the block's
                // reference rather than the line.
                let sel = this.model.main_selection();
                if this.cell.is_none() && sel.is_empty() && this.model.selections().len() == 1 && !this.note_path().is_empty() {
                    this.copy_blocks(sel.head as usize, None, note_model::blocks::ReferenceKind::Reference, cx);
                    return;
                }
                if let Some(cell) = &this.cell {
                    if !cell.selected_text().is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(cell.selected_text().to_owned()));
                    }
                    return;
                }
                if let Some(text) = this.model.copy() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                if let Some(cell) = this.cell.as_mut() {
                    let text = cell.selected_text().to_owned();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        cell.replace(None, "");
                        this.write_cell(cx);
                    }
                    return;
                }
                if this.mode == ViewMode::Reading {
                    if let Some(text) = this.model.copy() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return;
                }
                this.marked = None;
                if let Some(text) = this.model.cut() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    this.changed(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                if this.mode == ViewMode::Reading {
                    return;
                }
                if this.cell.is_some() {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                        && let Some(cell) = this.cell.as_mut()
                    {
                        cell.replace(None, &text);
                        this.write_cell(cx);
                    }
                    return;
                }
                let Some(item) = crate::app_clipboard::read(cx) else { return };
                // Images with no text (a screenshot, a marked area) are saved as attachments.
                let pasted = crate::app_clipboard::pasted(&item);
                if pasted.text.is_empty() && !pasted.images.is_empty() {
                    this.paste_images(pasted.images, cx);
                    return;
                }
                if let Some(text) = item.text() {
                    this.insert_pasted(&text, cx);
                }
            }))
            .child(EditorElement { editor: cx.entity() })
            // `.cm-panels-bottom`: the search panel over the editor's foot.
            .children({
                // The Vim line goes under the find bar (`vim::vim_line`).
                let vim_line = self.vim_line(cx);
                (self.search_panel.is_some() || vim_line.is_some()).then(|| {
                    div().absolute().left_0().right_0().bottom_0().flex().flex_col().children(self.search_panel.clone()).children(vim_line)
                })
            });
        let root = self.line_listeners(root, cx);
        let element = if source {
            root.into_any_element()
        } else {
            use ::ui::menu::ContextMenuExt as _;
            root.context_menu(move |menu, window, cx| NoteEditor::context_menu(entity.clone(), menu, window, cx)).into_any_element()
        };
        // The block chooser draws beside the editor's element, so the
        // editor's key bindings don't reach its search field.
        let chooser = self.block_chooser_overlay(window, cx);
        div().size_full().child(element).children(chooser).into_any_element()
    }
}

/// `newBlockId`: `sb-` and a random (version 4) UUID's 32 hex digits.
pub(super) fn new_block_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // A clock-seeded fallback; ids only need to be unique in the vault.
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        bytes.copy_from_slice(&nanos.to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("sb-{hex}")
}

/// One piece of the focus breadcrumbs.
#[derive(Clone)]
pub struct Crumb {
    bounds: Bounds<Pixels>,
    text: gpui::ShapedLine,
    color: gpui::Hsla,
    icon: Option<&'static str>,
    target: Option<Option<usize>>,
}

/// Draws the editor and routes pointer input to it.
pub struct EditorElement {
    editor: Entity<NoteEditor>,
}

pub struct Prepainted {
    hitbox: Hitbox,
    crumbs: Vec<Crumb>,
    chevrons: Vec<(Bounds<Pixels>, bool)>,
    thumb: Option<Bounds<Pixels>>,
    title: Option<(Point<Pixels>, gpui::ShapedLine)>,
    header: Option<gpui::AnyElement>,
    footer: Option<gpui::AnyElement>,
    /// Live scores' editors, in their embeds' boxes.
    live: Vec<gpui::AnyElement>,
    /// The popups anchored at the text (`NoteEditor::popups`).
    popups: Vec<gpui::AnyElement>,
    /// Visible lines: index, window top-left of the line, layout.
    lines: Vec<(usize, Point<Pixels>, Rc<LineLayout>)>,
    selection: Vec<Bounds<Pixels>>,
    carets: Vec<Bounds<Pixels>>,
    /// Vim's block (over the grapheme) or underline, window coordinates.
    vim_cursor: Option<(Bounds<Pixels>, editor_core::vim::CursorShape)>,
    fields: Vec<Bounds<Pixels>>,
    bracket_rects: Vec<(Bounds<Pixels>, bool)>,
    search_rects: Vec<(Bounds<Pixels>, bool)>,
    source: bool,
    text_left: Pixels,
    text_width: Pixels,
    hovered_guide: Option<u32>,
}

impl IntoElement for EditorElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepainted {
        let (column_max, inset, _) = self.editor.read(cx).column();
        let (_, pad_right, _, pad_left) = self.editor.read(cx).pad();
        let available = bounds.size.width - px(pad_left + pad_right);
        let column = available.min(px(column_max)).max(px(120.));
        let text_left = bounds.left() + px(pad_left) + (available - column).max(px(0.)) / 2. + px(inset);
        let text_width = column - px(inset * 2.);
        let editor = self.editor.clone();
        let mut header = {
            let editor = editor.read(cx);
            editor
                .header
                .clone()
                .filter(|_| editor.focus.target().is_none() && editor.mode != ViewMode::Source)
                .map(|view| view.into_any_element())
        };
        let header_size = header.as_mut().map(|element| {
            element.layout_as_root(size(AvailableSpace::Definite(text_width), AvailableSpace::MinContent), window, cx).height
        });
        editor.update(cx, |editor, cx| {
            if let Some(height) = header_size {
                editor.header_size = height;
            }
            let focused = editor.focus_handle.is_focused(window);
            editor.refresh(text_width, focused, window, cx);
            editor.bounds = bounds;
            if editor.autoscroll {
                editor.autoscroll = false;
                editor.reveal_caret();
            }
            if let Some(navigation) = editor.navigate.take()
                && let Some(scroll) = editor.navigation_scroll(navigation, bounds.size.height)
            {
                editor.scroll_y = scroll;
                // Observers (the Outline's current section) read the new
                // position. A notify while drawing reaches no observers, so
                // it waits for the frame to end.
                let id = cx.entity_id();
                cx.defer(move |cx| cx.notify(id));
            }
            let max = (editor.content_height() - editor.viewport_height()).max(px(0.));
            editor.scroll_y = editor.scroll_y.clamp(px(0.), max);
            let pad_top = px(editor.column().2);
            editor.text_origin = point(text_left, bounds.top() + pad_top + editor.header_height() - editor.scroll_y);
        });
        let editor = self.editor.read(cx);
        let origin = editor.text_origin;

        // Visible lines.
        let view_top = bounds.top() - origin.y;
        let view_bottom = bounds.bottom() - origin.y;
        let first = editor.tops.partition_point(|top| *top <= view_top).saturating_sub(1);
        let mut lines = Vec::new();
        let mut index = first;
        while index < editor.layouts.len() && editor.tops[index] < view_bottom {
            lines.push((index, point(origin.x, origin.y + editor.tops[index]), editor.layouts[index].clone()));
            index += 1;
        }

        // Selection and caret.
        let mut selection = Vec::new();
        let mut carets = Vec::new();
        let focused = editor.focus_handle.is_focused(window);
        let selections = editor.model.selections();
        // One range: the platform look (no caret beside a selection). Several:
        // CodeMirror's `drawSelection`, a caret at every head.
        let multiple = selections.len() > 1;
        // Vim's block or underline, in place of the carets (`vim::vim_cursor`).
        let vim_cursor = editor
            .vim_cursor()
            .filter(|_| focused && editor.cursor_visible && editor.mode != ViewMode::Reading && editor.cell.is_none())
            .map(|(rect, shape)| (Bounds::new(origin + rect.origin, rect.size), shape));
        let vim_owns_cursor = editor.model.vim().is_some_and(|vim| vim.cursor_shape() != editor_core::vim::CursorShape::Bar);
        for sel in selections {
            if sel.is_empty() || multiple {
                if focused
                    && editor.cursor_visible
                    && editor.mode != ViewMode::Reading
                    && !vim_owns_cursor
                    && let Some((at, height)) = editor.caret_rect(sel.head)
                {
                    carets.push(Bounds::new(point(origin.x + at.x - px(0.6), origin.y + at.y), size(px(1.2), height)));
                }
                if sel.is_empty() {
                    continue;
                }
            }
            for (index, line_origin, layout) in &lines {
                let line = &editor.lines[*index];
                if sel.to() < line.start || sel.from() > line.end + 1 {
                    continue;
                }
                let from = sel.from().saturating_sub(line.start);
                let to = sel.to() - line.start.min(sel.to());
                for (x, y, w, h) in layout.selection_rects(from, to, text_width) {
                    selection.push(Bounds::new(point(line_origin.x + x, line_origin.y + y), size(w, h)));
                }
            }
        }

        let mut bracket_rects = Vec::new();
        // `highlightSelectionMatches` (basicSetup): with one selection of 1 to
        // 200 characters, its other occurrences in view take the
        // `.cm-selectionMatch` tint, unless there are more than 100.
        let selections_now = editor.model.selections();
        if editor.mode != ViewMode::Reading
            && selections_now.len() == 1
            && let Some((first_line, last_line)) = lines.first().zip(lines.last())
        {
            let sel = selections_now[0];
            let text = editor.model.text();
            let query = &text[sel.from() as usize..sel.to() as usize];
            let units = query.encode_utf16().count();
            if (1..=200).contains(&units) {
                let (start, end) = (editor.lines[first_line.0].start as usize, editor.lines[last_line.0].end as usize);
                let mut matches = Vec::new();
                let mut at = start;
                while let Some(found) = text[at..end].find(query) {
                    let from = at + found;
                    let to = from + query.len();
                    if to <= sel.from() as usize || from >= sel.to() as usize {
                        matches.push((from as u32, to as u32));
                    }
                    if matches.len() > 100 {
                        matches.clear();
                        break;
                    }
                    at = to;
                }
                for (from, to) in matches {
                    for (index, line_origin, layout) in &lines {
                        let line = &editor.lines[*index];
                        if to < line.start || from > line.end {
                            continue;
                        }
                        let (a, b) = (from.max(line.start) - line.start, to.min(line.end) - line.start);
                        for (x, y, w, h) in layout.selection_rects(a, b, text_width) {
                            bracket_rects.push((Bounds::new(point(line_origin.x + x, line_origin.y + y), size(w, h)), true));
                        }
                    }
                }
            }
        }
        // Search matches in view (`searchHighlighter`): `.cm-searchMatch`,
        // and `-selected` (an accent outline) where a selection is on one.
        let mut search_rects = Vec::new();
        // Vim's `/` matches show the same way while no find bar is open.
        let query = if editor.search_panel.is_some() { Some(&editor.search_query).filter(|q| q.valid()) } else { editor.vim_highlight() };
        if let Some(query) = query
            && let Some((first_line, last_line)) = lines.first().zip(lines.last())
        {
            let (from, to) = (editor.lines[first_line.0].start as usize, editor.lines[last_line.0].end as usize);
            let selections = editor.model.selections();
            for (start, end) in query.highlight(editor.model.state(), from, to) {
                let selected = selections.iter().any(|s| s.from() as usize == start && s.to() as usize == end);
                for (index, line_origin, layout) in &lines {
                    let line = &editor.lines[*index];
                    let (start, end) = (start as u32, end as u32);
                    if end < line.start || start > line.end {
                        continue;
                    }
                    let (a, b) = (start.max(line.start) - line.start, end.min(line.end) - line.start);
                    for (x, y, w, h) in layout.selection_rects(a, b, text_width) {
                        search_rects.push((Bounds::new(point(line_origin.x + x, line_origin.y + y), size(w, h)), selected));
                    }
                }
            }
        }
        // `:s///c`'s match, drawn as the current match while it asks.
        if let Some((start, end)) = editor.vim.ui.confirm.filter(|_| editor.model.vim().is_some()) {
            for (index, line_origin, layout) in &lines {
                let line = &editor.lines[*index];
                let (start, end) = (start as u32, end as u32);
                if end < line.start || start > line.end {
                    continue;
                }
                let (a, b) = (start.max(line.start) - line.start, end.min(line.end) - line.start);
                for (x, y, w, h) in layout.selection_rects(a, b, text_width) {
                    search_rects.push((Bounds::new(point(line_origin.x + x, line_origin.y + y), size(w, h)), true));
                }
            }
        }
        // Matched brackets, while focused (`.cm-focused .cm-matchingBracket`:
        // `--link-active`; unmatched `#bb555544`).
        if focused {
            for (range, matched) in &editor.brackets {
                for (index, line_origin, layout) in &lines {
                    let line = &editor.lines[*index];
                    if range.start < line.start || range.end > line.end {
                        continue;
                    }
                    for (x, y, w, h) in layout.selection_rects(range.start - line.start, range.end - line.start, text_width) {
                        bracket_rects.push((Bounds::new(point(line_origin.x + x, line_origin.y + y), size(w, h)), *matched));
                    }
                }
            }
        }
        // Snippet fields (`.cm-snippetField`, `#ffffff22` on dark; an empty
        // field is a 1.4px dotted mark, `.cm-snippetFieldPosition`).
        let mut fields = Vec::new();
        if focused {
            for field in editor.model.snippet_fields() {
                if field.is_empty() {
                    if let Some((at, height)) = editor.caret_rect(field.start) {
                        fields.push(Bounds::new(point(origin.x + at.x - px(0.7), origin.y + at.y), size(px(1.4), height)));
                    }
                    continue;
                }
                for (index, line_origin, layout) in &lines {
                    let line = &editor.lines[*index];
                    if field.end < line.start || field.start > line.end {
                        continue;
                    }
                    let from = field.start.saturating_sub(line.start);
                    let to = field.end.min(line.end) - line.start;
                    for (x, y, w, h) in layout.selection_rects(from, to, text_width) {
                        fields.push(Bounds::new(point(line_origin.x + x, line_origin.y + y), size(w, h)));
                    }
                }
            }
        }

        if editor.cell.is_some() {
            carets.clear();
            selection.clear();
            if let Some((cell_caret, rects)) = editor.cell_geometry() {
                selection = rects;
                if focused && editor.cursor_visible {
                    carets.extend(cell_caret);
                }
            }
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let crumbs = if editor.focus.target().is_some() { editor.crumbs() } else { Vec::new() };
        let title =
            editor.title.clone().filter(|_| editor.focus.target().is_none() && header.is_none() && editor.mode != ViewMode::Source).map(
                |title| {
                    let mut font = gpui::font(editor.theme.body_family.clone());
                    font.weight = gpui::FontWeight::MEDIUM;
                    let shaped = window.text_system().shape_line(
                        title.clone(),
                        px(36.),
                        &[gpui::TextRun {
                            len: title.len(),
                            font,
                            color: editor.theme.text,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    let top = origin.y - editor.header_height();
                    (point(text_left, top), shaped)
                },
            );
        let mut chevrons = Vec::new();
        for (index, line_origin, layout) in &lines {
            if let Some(controls) = editor.fold_controls.get(index) {
                for &(_, kind, collapsed) in controls {
                    chevrons.push((chevron_bounds(*line_origin, layout, kind), collapsed));
                }
            }
        }
        let header_origin = point(text_left, origin.y - editor.header_height());
        let thumb = editor.thumb_bounds();
        let hovered_guide = editor.hovered_guide;
        let source = editor.mode == ViewMode::Source;
        // The footer, 80px below the last line (`.live-editor`'s bottom
        // padding), laid out while on screen or changed.
        let footer_origin = point(text_left, origin.y + editor.total_height + px(80.));
        let footer_view = editor.footer.clone().filter(|_| editor.focus.target().is_none());
        let footer_visible = footer_origin.y < bounds.bottom() && footer_origin.y + editor.footer_size > bounds.top();
        let footer_stale = editor.footer_stale;
        // After the editor's hitbox, so the header's controls are on top.
        if let Some(element) = header.as_mut() {
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                element.prepaint_at(header_origin, window, cx);
            });
        }
        let mut footer = footer_view.filter(|_| footer_visible || footer_stale).map(|view| view.into_any_element());
        if let Some(element) = footer.as_mut() {
            let height = element.layout_as_root(size(AvailableSpace::Definite(text_width), AvailableSpace::MinContent), window, cx).height;
            self.editor.update(cx, |editor, _| {
                editor.footer_size = height;
                editor.footer_stale = false;
            });
            if footer_visible {
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    element.prepaint_at(footer_origin, window, cx);
                });
            } else {
                footer = None;
            }
        }
        // Live scores: each editor laid out at its embed's width and
        // placed in its box; a new height lays the note out again.
        let live_boxes: Vec<(String, Bounds<Pixels>)> = self
            .editor
            .read(cx)
            .embed_boxes()
            .into_iter()
            .filter(|b| !b.in_block)
            .filter_map(|b| match &*b.view.content {
                super::media::Content::LiveScore { path, .. } => Some((path.clone(), b.bounds)),
                _ => None,
            })
            .collect();
        let mut live = Vec::new();
        for (path, embed) in live_boxes {
            let view = self.editor.update(cx, |editor, cx| editor.live_score(&path, window, cx));
            let mut element = view.into_any_element();
            let measured =
                element.layout_as_root(size(AvailableSpace::Definite(embed.size.width), AvailableSpace::MinContent), window, cx).height;
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                element.prepaint_at(point(embed.left(), embed.top() + px(super::media::MARGIN)), window, cx);
            });
            live.push(element);
            self.editor.update(cx, |editor, cx| editor.set_live_height(&path, f32::from(measured), cx));
        }
        // Recordings' rolls, in their blocks' room.
        let rolls = self.editor.read(cx).roll_boxes();
        for (key, source, caret, room) in rolls {
            let view = self.editor.update(cx, |editor, cx| editor.roll(key, &source, caret, window, cx));
            let mut element = view.into_any_element();
            element.layout_as_root(size(AvailableSpace::Definite(room.size.width), AvailableSpace::Definite(room.size.height)), window, cx);
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                element.prepaint_at(room.origin, window, cx);
            });
            live.push(element);
        }
        let mut popups = self.editor.update(cx, |editor, cx| editor.popups(cx));
        for popup in &mut popups {
            popup.prepaint_as_root(point(px(0.), px(0.)), AvailableSpace::min_size(), window, cx);
        }
        Prepainted {
            hitbox,
            crumbs,
            chevrons,
            thumb,
            title,
            header,
            footer,
            live,
            popups,
            lines,
            selection,
            carets,
            vim_cursor,
            fields,
            bracket_rects,
            search_rects,
            source,
            text_left,
            text_width,
            hovered_guide,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepainted: &mut Prepainted,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        let cursor_editor = self.editor.downgrade();
        window.set_cursor_style_with(&prepainted.hitbox, move |pointer, cx| {
            cursor_editor.upgrade().and_then(|editor| editor.read(cx).cursor_at(pointer))
        });
        let theme = self.editor.read(cx).theme.clone();
        // A compact editor sits on its host's background.
        if self.editor.read(cx).compact.is_none() {
            window.paint_quad(fill(bounds, theme.surface));
        }
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for Crumb { bounds, text: line, color, icon, .. } in &prepainted.crumbs {
                let mut x = bounds.left() + px(6.);
                if let Some(icon) = icon {
                    let _ = window.paint_svg(
                        Bounds::new(point(x, bounds.top() + px(7.)), size(px(14.), px(14.))),
                        (*icon).into(),
                        None,
                        gpui::TransformationMatrix::unit(),
                        *color,
                        cx,
                    );
                    x += px(18.);
                }
                let _ = line.paint(point(x, bounds.top() + px(4.)), px(19.5), gpui::TextAlign::Left, None, window, cx);
            }
            if let Some((origin, title)) = &prepainted.title {
                let _ = title.paint(*origin, px(36. * 1.3), gpui::TextAlign::Left, None, window, cx);
            }
            if let Some(header) = prepainted.header.as_mut() {
                header.paint(window, cx);
            }
            if let Some(footer) = prepainted.footer.as_mut() {
                footer.paint(window, cx);
            }
            for popup in &mut prepainted.popups {
                popup.paint(window, cx);
            }
            for (_, origin, layout) in &prepainted.lines {
                paint_line_chrome(*origin, layout, prepainted.text_width, prepainted.hovered_guide, &theme, window);
            }
            for rect in &prepainted.selection {
                window.paint_quad(fill(*rect, theme.selection));
            }
            for (rect, selected) in &prepainted.search_rects {
                // `.cm-searchMatch { background: --link-active }`,
                // `.cm-searchMatch-selected { outline: 1px solid --accent }`.
                let outline: gpui::Hsla = if *selected { theme.accent } else { gpui::transparent_black() };
                window.paint_quad(quad(*rect, px(0.), theme.link_active, px(if *selected { 1. } else { 0. }), outline, Default::default()));
            }
            for (rect, matched) in &prepainted.bracket_rects {
                // `.cm-matchingBracket` is `--link-active` (editor-theme.ts);
                // the unmatched tint is CodeMirror's own dark-theme
                // `.cm-nonmatchingBracket` colour.
                let color: gpui::Hsla = if *matched { theme.link_active } else { gpui::rgba(0xbb555544).into() };
                window.paint_quad(fill(*rect, color));
            }
            // Snippet fields: `@codemirror/autocomplete`'s own
            // `.cm-snippetFieldPosition` (dotted #888) and field tint.
            for rect in &prepainted.fields {
                let color: gpui::Hsla = if rect.size.width < px(2.) { gpui::rgb(0x888888).into() } else { gpui::rgba(0xffffff22).into() };
                window.paint_quad(fill(*rect, color));
            }
            for (_, origin, layout) in &prepainted.lines {
                paint_line_content(*origin, layout, &theme, window, cx);
            }
            // The edited cell's box covers the note's selection: its own
            // selection and text go over the box.
            let cell_text = self.editor.read(cx).cell_text();
            if let Some((origin, layout)) = cell_text {
                for rect in &prepainted.selection {
                    window.paint_quad(fill(*rect, theme.selection));
                }
                paint_line_content(origin, &layout, &theme, window, cx);
                if !prepainted.selection.is_empty() {
                    paint_selected_text(origin, &layout, &prepainted.selection, theme.selection_text, window, cx);
                }
            }
            // `::selection { color: var(--selection-text, var(--text)) }`.
            if !prepainted.selection.is_empty() {
                for (_, origin, layout) in &prepainted.lines {
                    paint_selected_text(*origin, layout, &prepainted.selection, theme.selection_text, window, cx);
                }
            }
            for (bounds, collapsed) in &prepainted.chevrons {
                paint_chevron(*bounds, *collapsed, &theme, window);
            }
            // Players, hover details and resize mode (`super::embed_ui`).
            let editor = self.editor.read(cx);
            let overlay = super::embed_ui::overlay(editor, &theme, editor.metrics, window);
            super::embed_ui::paint_overlay(overlay, &theme, window, cx);
            // `.cm-cursor` is the accent in source, `--note-caret` in the note.
            let caret_color = if prepainted.source { theme.accent } else { theme.caret };
            for &caret in &prepainted.carets {
                window.paint_quad(fill(caret, caret_color));
            }
            // A block lets the grapheme under it show through.
            if let Some((rect, shape)) = prepainted.vim_cursor {
                let alpha = if shape == editor_core::vim::CursorShape::Block { 0.45 } else { 1. };
                window.paint_quad(fill(rect, caret_color.opacity(alpha)));
            }
            if let Some(thumb) = prepainted.thumb {
                window.paint_quad(quad(thumb, px(4.), theme.scrollbar, px(0.), gpui::transparent_black(), Default::default()));
            }
        });
        let _ = prepainted.text_left;
        // Live scores last, over the note, so they take their clicks.
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for element in &mut prepainted.live {
                element.paint(window, cx);
            }
        });

        // Pointer input.
        let editor = self.editor.clone();
        let hitbox = prepainted.hitbox.clone();
        window.on_mouse_event({
            let editor = editor.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                // Before the context menu opens (it builds in the bubble phase).
                if phase == DispatchPhase::Capture && event.button == MouseButton::Right && hitbox.is_hovered(window) {
                    editor.update(cx, |editor, _| editor.context_at(event.position));
                }
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    editor.update(cx, |editor, cx| editor.mouse_down(event, window, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let editor = editor.clone();
            let hitbox = hitbox.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.pressed_button.is_none() {
                    let position = hitbox.is_hovered(window).then_some(event.position);
                    editor.update(cx, |editor, cx| editor.embed_hover(position, cx));
                    editor.update(cx, |editor, cx| match position {
                        Some(position) => editor.hover(position, cx),
                        None if editor.hovered_guide.is_some() => {
                            editor.hovered_guide = None;
                            cx.notify();
                        }
                        None => {}
                    });
                }
                if phase == DispatchPhase::Capture && event.pressed_button == Some(MouseButton::Left) {
                    editor.update(cx, |editor, cx| {
                        if editor.embed_drag(event.position, cx) {
                        } else if editor.thumb_drag.is_some() {
                            editor.drag_thumb(event.position.y, cx);
                        } else {
                            editor.mouse_drag(event.position, cx);
                        }
                    });
                }
            }
        });
        window.on_mouse_event({
            let editor = editor.clone();
            move |_: &MouseUpEvent, phase, _window, cx| {
                if phase == DispatchPhase::Capture {
                    editor.update(cx, |editor, cx| {
                        // What the selection covers is revealed now.
                        if editor.drag.take().is_some() {
                            cx.notify();
                        }
                        editor.cell_drag = None;
                        editor.thumb_drag = None;
                        editor.embed_mouse_up(cx);
                    });
                }
            }
        });
        // Over the footer too, which blocks the mouse except for scrolling.
        window.on_mouse_event({
            let editor = editor.clone();
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    let delta = event.delta.pixel_delta(px(20.));
                    editor.update(cx, |editor, cx| {
                        // Over a table wider than the note, sideways motion
                        // (or Shift with the wheel) scrolls the table.
                        if let Some(table) = editor.table_scroll_at(event.position) {
                            let sideways = if event.modifiers.shift && delta.x == px(0.) { delta.y } else { delta.x };
                            if sideways != px(0.) && table.scroll_by(-sideways) {
                                cx.notify();
                            }
                            if sideways != px(0.) && (event.modifiers.shift || delta.x.abs() > delta.y.abs()) {
                                cx.stop_propagation();
                                return;
                            }
                        }
                        editor.scroll_by(-delta.y);
                        editor.hovered_guide = None;
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            }
        });
    }
}

/// A fold chevron's button bounds (`.note-fold-toggle`, 18×22): 22px left
/// of a heading line, centred on its first row; for a list item, 18px left
/// of the bullet, centred on the bullet's x-height middle.
fn chevron_bounds(line_origin: Point<Pixels>, layout: &LineLayout, kind: note_model::folding::FoldKind) -> Bounds<Pixels> {
    let row = &layout.rows[0];
    match kind {
        note_model::folding::FoldKind::Heading => {
            Bounds::new(point(line_origin.x - px(22.), line_origin.y + row.y + row.height / 2. - px(11.)), size(px(18.), px(22.)))
        }
        note_model::folding::FoldKind::List => {
            let indent = layout.style.list.map(|l| px(l.indent)).unwrap_or(px(0.));
            let middle = line_origin.y + row.baseline - px(4.4);
            Bounds::new(point(line_origin.x + indent - px(18.), middle - px(11.)), size(px(18.), px(22.)))
        }
    }
}

/// Lucide's chevron-down (expanded) or chevron-right (collapsed), 14px, in
/// the muted colour or the link colour when collapsed.
fn paint_chevron(bounds: Bounds<Pixels>, collapsed: bool, theme: &Theme, window: &mut Window) {
    let icon = Bounds::new(point(bounds.left() + px(2.), bounds.top() + px(4.)), size(px(14.), px(14.)));
    let at = |x: f32, y: f32| point(icon.left() + icon.size.width * (x / 24.), icon.top() + icon.size.height * (y / 24.));
    // Lucide's chevron at the app's 1.7 stroke (`crate::icons`).
    let mut path = PathBuilder::stroke(px(14. * 1.7 / 24.));
    if collapsed {
        path.move_to(at(9., 6.));
        path.line_to(at(15., 12.));
        path.line_to(at(9., 18.));
    } else {
        path.move_to(at(6., 9.));
        path.line_to(at(12., 15.));
        path.line_to(at(18., 9.));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, if collapsed { theme.link } else { theme.muted });
    }
}

/// Line backgrounds: code blocks, quote bars and indent guides.
pub fn paint_line_chrome(
    origin: Point<Pixels>,
    layout: &LineLayout,
    text_width: Pixels,
    hovered_guide: Option<u32>,
    theme: &Theme,
    window: &mut Window,
) {
    // A block widget paints its own background.
    if layout.block.is_some() {
        return;
    }
    let style = &layout.style;
    // Reading view's margins sit above the line's box.
    let (top, height) = (origin.y + layout.chrome_top, layout.height - layout.chrome_top);
    if style.code.is_some() {
        window.paint_quad(fill(Bounds::new(point(origin.x, top), size(text_width, height)), theme.code_background));
    }
    paint_line_marks(origin, layout, hovered_guide, theme, window);
}

/// Quote bars and indent guides: a line's chrome other than its code
/// background (a chat reply paints its code blocks' own).
pub fn paint_line_marks(origin: Point<Pixels>, layout: &LineLayout, hovered_guide: Option<u32>, theme: &Theme, window: &mut Window) {
    if layout.block.is_some() {
        return;
    }
    let style = &layout.style;
    let (top, height) = (origin.y + layout.chrome_top, layout.height - layout.chrome_top);
    if style.quote {
        window.paint_quad(fill(Bounds::new(point(origin.x, top), size(px(2.), height)), theme.border));
    }
    for guide in &style.guides {
        let top = if guide.first { px(2.) } else { px(0.) };
        let bottom = if guide.last { layout.height - px(2.) } else { layout.height };
        if bottom > top {
            window.paint_quad(fill(
                Bounds::new(point(origin.x + px(guide.x), origin.y + top), size(px(1.), bottom - top)),
                if hovered_guide == Some(guide.anchor) { theme.link } else { theme.list_guide },
            ));
        }
    }
}

/// A reminder chip with its left edge at `at.x` and its text on the
/// baseline `at.y`: the tinted box (`color-mix(… 14%/16%, transparent)`),
/// the bell centred in it, the label and the repeat rule.
fn paint_reminder_chip(at: Point<Pixels>, chip: &super::layout::ReminderChip, theme: &Theme, window: &mut Window, cx: &mut App) {
    use super::layout::ReminderChip;
    let tint = if chip.due { theme.danger } else { theme.accent };
    // The box is the chip's line-height (1.45em) around its text's content area.
    let leading = (chip.font_size * 1.45 - chip.ascent - chip.descent) / 2.;
    let top = at.y - chip.ascent - leading;
    let height = chip.font_size * 1.45;
    window.paint_quad(quad(
        Bounds::new(point(at.x, top), size(chip.box_width(), height)),
        px(5.),
        tint.opacity(if chip.due { 0.16 } else { 0.14 }),
        px(0.),
        gpui::transparent_black(),
        Default::default(),
    ));
    let icon = chip.icon_size();
    let mut x = at.x + px(ReminderChip::PAD_LEFT);
    let _ = window.paint_svg(
        Bounds::new(point(x, top + (height - icon) / 2.), size(icon, icon)),
        "icons/bell.svg".into(),
        None,
        gpui::TransformationMatrix::unit(),
        chip.color,
        cx,
    );
    x += icon + px(ReminderChip::GAP);
    let _ = chip.label.paint(point(x, at.y - chip.ascent), chip.ascent + chip.descent, gpui::TextAlign::Left, None, window, cx);
    if let Some(repeat) = &chip.repeat {
        x += chip.label.width() + px(ReminderChip::GAP);
        // `align-items: center` centres the smaller repeat text in the box.
        let (ascent, descent) = (chip.ascent * 0.85, chip.descent * 0.85);
        let repeat_top = top + (height - ascent - descent) / 2.;
        let _ = repeat.paint(point(x, repeat_top), ascent + descent, gpui::TextAlign::Left, None, window, cx);
    }
}

/// A context chip with its label on the line's baseline (`.chat-chip`).
fn paint_context_chip(at: Point<Pixels>, chip: &super::layout::ContextChip, theme: &Theme, window: &mut Window, cx: &mut App) {
    let tint = if chip.live { theme.accent } else { theme.link };
    let opacity = if chip.missing { 0.6 } else { 1. };
    // The text's content area, centred in its 1.1 line, then padding and border.
    let leading = (chip.font_size * 1.1 - chip.ascent - chip.descent) / 2.;
    let top = at.y - chip.ascent - leading - chip.pad_y() - px(1.);
    window.paint_quad(quad(
        Bounds::new(point(at.x, top), size(chip.box_width(), chip.box_height())),
        px(6.),
        tint.opacity(if chip.live { 0.13 } else { 0.14 } * opacity),
        px(1.),
        tint.opacity(if chip.live { 0.32 } else { 0.30 } * opacity),
        Default::default(),
    ));
    let mut x = at.x + px(1.) + chip.pad_x();
    let icon = chip.icon_size();
    let icon_top = top + (chip.box_height() - icon) / 2.;
    // `align-items: baseline`: every part sits on the line's baseline.
    match &chip.icon {
        Some(path) => {
            let bounds = Bounds::new(point(x, icon_top), size(icon, icon));
            let _ = window.paint_svg(bounds, path.clone(), None, gpui::TransformationMatrix::unit(), tint.opacity(opacity), cx);
        }
        None => {
            let badge_ascent = chip.ascent * 0.8;
            let _ =
                chip.badge.paint(point(x, at.y - badge_ascent), badge_ascent + chip.descent * 0.8, gpui::TextAlign::Left, None, window, cx);
        }
    }
    x += chip.lead_width() + chip.gap();
    let _ = chip.title.paint(point(x, at.y - chip.ascent), chip.ascent + chip.descent, gpui::TextAlign::Left, None, window, cx);
    x += chip.title.width();
    if let Some(scope) = &chip.scope {
        x += chip.gap();
        let _ = scope.paint(point(x, at.y - chip.ascent), chip.ascent + chip.descent, gpui::TextAlign::Left, None, window, cx);
    }
    // The end button (`ContextChipAction`): its icon, on a faint wash of
    // its own so it reads as a button (no pointer read while drawing:
    // hover is tracked elsewhere).
    if let (Some(path), Some((left, right))) = (&chip.action, chip.action_bounds(at.x)) {
        let button = Bounds::new(point(left, top + px(2.)), size(right - left - px(1.), chip.box_height() - px(4.)));
        window.paint_quad(fill(button, tint.opacity(0.10 * opacity)).corner_radii(px(4.)));
        let bounds = Bounds::new(point(left + (right - left - icon) / 2., icon_top), size(icon, icon));
        let _ = window.paint_svg(bounds, path.clone(), None, gpui::TransformationMatrix::unit(), theme.muted, cx);
    }
}

/// The text under the selection again, in the selection's text colour:
/// each text fragment the selection crosses is shaped again recoloured (the
/// same glyph positions) and painted clipped to the selection.
fn paint_selected_text(
    origin: Point<Pixels>,
    layout: &LineLayout,
    selection: &[Bounds<Pixels>],
    color: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    if layout.block.is_some() {
        return;
    }
    let top = origin.y;
    let bottom = origin.y + layout.height;
    if !selection.iter().any(|rect| rect.top() < bottom && rect.bottom() > top) {
        return;
    }
    for row in &layout.rows {
        let baseline = origin.y + row.baseline;
        for fragment in &row.fragments {
            let (FragmentKind::Text(line), Some((shaping, start))) = (&fragment.kind, &fragment.shaping) else { continue };
            if line.len() == 0 {
                continue;
            }
            let text_origin = point(origin.x + fragment.x + fragment.pad_left, baseline - fragment.ascent);
            let bounds = Bounds::new(text_origin, size(line.width(), fragment.ascent + fragment.descent));
            let mut recolored = None;
            for rect in selection {
                let clip = rect.intersect(&bounds);
                if clip.size.width <= px(0.) || clip.size.height <= px(0.) {
                    continue;
                }
                let line = recolored.get_or_insert_with(|| shaping.recolored(*start, line.len() as u32, color, window));
                // A link's underline is `currentColor`, so Chromium paints it
                // in the selection's colour too.
                let underline =
                    fragment.underline.map(|_| Bounds::new(point(text_origin.x, baseline + px(2.5)), size(line.width(), px(1.))));
                let clip = match underline {
                    Some(underline) => {
                        Bounds::new(clip.origin, size(clip.size.width, (underline.bottom() - clip.top()).max(clip.size.height)))
                    }
                    None => clip,
                };
                window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                    let _ = line.paint(text_origin, fragment.ascent + fragment.descent, gpui::TextAlign::Left, None, window, cx);
                    if let Some(underline) = underline {
                        window.paint_quad(fill(underline, color));
                    }
                });
            }
        }
    }
}

/// Text, backdrops and widgets.
pub fn paint_line_content(origin: Point<Pixels>, layout: &LineLayout, theme: &Theme, window: &mut Window, cx: &mut App) {
    if let Some(block) = &layout.block {
        super::blocks::paint_block(origin, block, theme, window, cx);
        return;
    }
    for row in &layout.rows {
        let baseline = origin.y + row.baseline;
        // Half the x-height above the baseline: where `vertical-align:
        // middle` centres bullets, checkboxes and rules.
        let middle = baseline - px(4.4);
        for fragment in &row.fragments {
            let x = origin.x + fragment.x;
            if let Some(backdrop) = fragment.backdrop {
                let (pad_y, radius, color) = match backdrop {
                    Backdrop::Code => (px(2.), px(4.), theme.code_background),
                    Backdrop::Highlight => (px(0.), px(2.), theme.highlight),
                    Backdrop::Tag => (px(0.), px(4.), theme.link_soft),
                    Backdrop::Placeholder => (px(0.), px(3.), theme.quiet_hover),
                };
                let top = baseline - fragment.ascent - pad_y;
                let bottom = baseline + fragment.descent + pad_y;
                let (box_x, box_width) =
                    if backdrop == Backdrop::Placeholder { (x + px(5.), fragment.width - px(5.)) } else { (x, fragment.width) };
                window.paint_quad(quad(
                    Bounds::new(point(box_x, top), size(box_width, bottom - top)),
                    radius,
                    color,
                    px(0.),
                    gpui::transparent_black(),
                    Default::default(),
                ));
            }
            match &fragment.kind {
                FragmentKind::Text(line) => {
                    let text_origin = point(x + fragment.pad_left, baseline - fragment.ascent);
                    let _ = line.paint(text_origin, fragment.ascent + fragment.descent, gpui::TextAlign::Left, None, window, cx);
                    if let Some(color) = fragment.underline {
                        window.paint_quad(fill(
                            Bounds::new(point(x + fragment.pad_left, baseline + px(2.5)), size(line.width(), px(1.))),
                            color,
                        ));
                    }
                }
                FragmentKind::Bullet => {
                    let dot = px(6.4);
                    window.paint_quad(quad(
                        Bounds::new(point(x + px(4.8), middle - dot / 2.), size(dot, dot)),
                        dot / 2.,
                        theme.muted,
                        px(0.),
                        gpui::transparent_black(),
                        Default::default(),
                    ));
                }
                FragmentKind::Number(line) => {
                    let _ = line.paint(
                        point(x + fragment.pad_left, baseline - fragment.ascent),
                        fragment.ascent + fragment.descent,
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                FragmentKind::Checkbox { checked } => {
                    let side = px(16.);
                    let bounds = Bounds::new(point(x, middle - side / 2.), size(side, side));
                    let (background, border) =
                        if *checked { (theme.link, theme.link) } else { (gpui::transparent_black(), theme.checkbox_border) };
                    window.paint_quad(quad(bounds, px(4.), background, px(1.), border, Default::default()));
                    if *checked {
                        let mut path = PathBuilder::stroke(px(2.));
                        path.move_to(point(bounds.left() + px(4.), bounds.top() + px(8.5)));
                        path.line_to(point(bounds.left() + px(7.), bounds.top() + px(11.5)));
                        path.line_to(point(bounds.left() + px(12.), bounds.top() + px(5.)));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, theme.check_mark);
                        }
                    }
                }
                FragmentKind::Rule => {
                    window.paint_quad(fill(Bounds::new(point(x, middle), size(fragment.width, px(1.))), theme.border));
                }
                FragmentKind::Embed(embed) => {
                    super::media::paint_embed(point(x, origin.y + row.y), embed, theme, window, cx);
                }
                FragmentKind::Reminder(chip) => paint_reminder_chip(point(x, baseline), chip, theme, window, cx),
                FragmentKind::Chip(chip) => {
                    paint_context_chip(point(x + px(super::layout::ContextChip::MARGIN), baseline), chip, theme, window, cx)
                }
                FragmentKind::Math(math) if math.display => {
                    // Centred in the line (start-aligned when wider, or an
                    // error), between its padding and margins.
                    let spacing = (fragment.descent - math.ascent - math.descent) / 2.;
                    let left = if math.error { px(0.) } else { ((fragment.width - math.width) / 2.).max(px(0.)) };
                    super::math::paint(math, point(x + left, origin.y + row.y + spacing + math.ascent), window);
                }
                FragmentKind::Math(math) => super::math::paint(math, point(x, baseline), window),
            }
        }
    }
}
