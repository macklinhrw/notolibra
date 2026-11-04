//! Editor state and transactions, after `@codemirror/state`.
//!
//! CodeMirror's state is immutable and extended through facets and fields.
//! Here the few extensions the Markdown editor installs are built in and
//! switched by [`Config`]: the undo history, generated Markdown pairs
//! (`markdown-pairing.ts`), and the live editor's transaction filters
//! (`list-commands.ts` `emptyListPaste`, `table-boundary.ts`).
//!
//! Commands are functions from `&EditorState` to `Option<Transaction>`
//! (`None` meaning "not handled", like a `StateCommand` returning false);
//! [`EditorState::apply`] runs the filters and commits.

use std::sync::{Arc, OnceLock};

use markdown::Tree;

use crate::change::{ChangeDesc, ChangeSet, ChangeSpec};
use crate::doc::{Document, Line, normalize_line_breaks};
use crate::history::{FromHistory, History, HistoryConfig, HistoryStep, Side, next_serial};
use crate::pairs::{MarkdownPair, valid_pairs};
use crate::selection::{EditorSelection, SelectionRange};

/// Which of the Electron editor's extensions are active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// `EditorState.readOnly`.
    pub read_only: bool,
    /// `settings.autoPair`: Markdown delimiter pairing (`markdownPairing`).
    pub auto_pair: bool,
    /// The live (non-source) editor's extras: list key bindings, empty-list
    /// input and paste repair, and the table boundary filter.
    pub live: bool,
    /// The undo history (`basicSetup`'s `history()`).
    pub history: bool,
    pub history_config: HistoryConfig,
    /// `EditorState.tabSize`; CodeMirror's default.
    pub tab_size: usize,
    /// `indentUnit`; CodeMirror's default of two spaces.
    pub indent_unit: String,
}

impl Default for Config {
    /// The live note editor as `MarkdownEditor.tsx` configures it.
    fn default() -> Self {
        Config {
            read_only: false,
            auto_pair: true,
            live: true,
            history: true,
            history_config: HistoryConfig::default(),
            tab_size: 4,
            indent_unit: "  ".into(),
        }
    }
}

impl Config {
    /// Only the Markdown language: what most TypeScript unit tests create.
    pub fn bare() -> Config {
        Config {
            auto_pair: false,
            live: false,
            history: false,
            ..Config::default()
        }
    }

    pub(crate) fn indent_unit_width(&self) -> usize {
        crate::text::count_column(&self.indent_unit, self.tab_size, usize::MAX)
    }
}

/// Milliseconds for history grouping. Injectable so tests control time.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The wall clock, as `Date.now()`.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    })
}

/// `isolateHistory` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isolate {
    Before,
    After,
    Full,
}

/// State effects the built-in extensions understand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// `markdown-pairing.ts` `addPair`: a pair this transaction generated.
    AddPair(MarkdownPair),
    /// `markdown-pairing.ts` `restorePairs`: history puts the pairs back.
    RestorePairs(Vec<MarkdownPair>),
    /// `focus.ts` `setFocus.of(null)`: leave bullet focus. editor_core does
    /// not model focus; the element reacts to this effect.
    ClearFocus,
    /// `closeBrackets`' `closeBracketEffect`: a closing bracket it inserted
    /// at this position (new document), which typing the closer steps over.
    CloseBracket(usize),
}

impl Effect {
    /// Maps the effect through a change, like `StateEffect.map`. Effects
    /// without a mapping function in the TypeScript stay as they are.
    pub fn map(&self, changes: &ChangeDesc) -> Option<Effect> {
        Some(match self {
            Effect::RestorePairs(pairs) => Effect::RestorePairs(
                pairs
                    .iter()
                    .map(|pair| MarkdownPair {
                        from: changes.map_pos(pair.from, 1),
                        close: changes.map_pos(pair.close, 1),
                        marker: pair.marker.clone(),
                    })
                    .collect(),
            ),
            // `closeBracketEffect.map`: `mapPos(value, -1, TrackAfter)`.
            Effect::CloseBracket(pos) => Effect::CloseBracket(changes.map_pos_mode(*pos, -1, crate::change::MapMode::TrackAfter)?),
            other => other.clone(),
        })
    }
}

/// `StateEffect.mapEffects`.
pub(crate) fn map_effects(effects: &[Effect], changes: &ChangeDesc) -> Vec<Effect> {
    if changes.is_empty() {
        return effects.to_vec();
    }
    effects
        .iter()
        .filter_map(|effect| effect.map(changes))
        .collect()
}

/// A change to the state: document changes, an optional new selection,
/// effects, and the annotations CodeMirror's history and filters read.
#[derive(Clone, Debug)]
pub struct Transaction {
    pub changes: ChangeSet,
    /// The new selection; `None` maps the old one through the changes.
    pub selection: Option<EditorSelection>,
    pub effects: Vec<Effect>,
    /// `Transaction.userEvent`, e.g. `"input.type"`, `"delete.backward"`.
    pub user_event: Option<&'static str>,
    /// `Transaction.addToHistory`; `None` means yes.
    pub add_to_history: Option<bool>,
    pub isolate: Option<Isolate>,
    pub scroll_into_view: bool,
    /// `Transaction.time`; filled from the state's clock when applied.
    pub time: Option<u64>,
    /// Whether transaction filters run (`filter: false` skips them).
    pub filter: bool,
    pub(crate) from_history: Option<Box<FromHistory>>,
    /// The change number the history records this under (0: none yet).
    pub(crate) serial: u64,
    /// Where the transaction stands in the undo history, once applied.
    pub history_step: HistoryStep,
    /// Joins the newest undo event whatever the time, adjacency and user
    /// event: the later edits of one modal change, such as a Vim insert
    /// session, undo as one step ([`Transaction::join_previous`]).
    pub(crate) join_history: bool,
    /// Made by the Vim engine (`crate::vim`), which has already mapped its
    /// marks through it.
    pub(crate) from_vim: bool,
}

impl Transaction {
    /// A transaction making `changes`.
    pub fn new(changes: ChangeSet) -> Transaction {
        Transaction {
            changes,
            selection: None,
            effects: vec![],
            user_event: None,
            add_to_history: None,
            isolate: None,
            scroll_into_view: false,
            time: None,
            filter: true,
            from_history: None,
            serial: 0,
            history_step: HistoryStep::None,
            join_history: false,
            from_vim: false,
        }
    }

    /// Joins the newest undo event, so one undo step takes this and the
    /// change before it (a modal editor's change spanning several keys).
    pub fn join_previous(mut self) -> Self {
        self.join_history = true;
        self
    }

    /// Whether the transaction joins the newest undo event.
    pub fn joins_previous(&self) -> bool {
        self.join_history
    }

    pub fn with_selection(mut self, selection: EditorSelection) -> Self {
        self.selection = Some(selection);
        self
    }

    /// Sets a single cursor, as `selection: { anchor }` does.
    pub fn with_cursor(self, pos: usize) -> Self {
        self.with_selection(EditorSelection::single(pos, pos))
    }

    pub fn with_effect(mut self, effect: Effect) -> Self {
        self.effects.push(effect);
        self
    }

    pub fn with_effects(mut self, effects: impl IntoIterator<Item = Effect>) -> Self {
        self.effects.extend(effects);
        self
    }

    pub fn user_event(mut self, event: &'static str) -> Self {
        self.user_event = Some(event);
        self
    }

    pub fn isolate(mut self, isolate: Isolate) -> Self {
        self.isolate = Some(isolate);
        self
    }

    pub fn add_to_history(mut self, add: bool) -> Self {
        self.add_to_history = Some(add);
        self
    }

    pub fn scroll(mut self) -> Self {
        self.scroll_into_view = true;
        self
    }

    pub fn at_time(mut self, time: u64) -> Self {
        self.time = Some(time);
        self
    }

    pub fn unfiltered(mut self) -> Self {
        self.filter = false;
        self
    }

    pub fn doc_changed(&self) -> bool {
        !self.changes.is_empty()
    }

    /// True when applying would change nothing at all. Commands return such
    /// a transaction when they handle a key without editing (CodeMirror's
    /// `return true` without dispatching).
    pub fn is_noop(&self) -> bool {
        !self.doc_changed() && self.selection.is_none() && self.effects.is_empty()
    }

    /// `Transaction.isUserEvent`: the event equals `event` or is more
    /// specific (`"input.type"` matches `"input"`).
    pub fn is_user_event(&self, event: &str) -> bool {
        self.user_event.is_some_and(|e| {
            e == event
                || e.len() > event.len()
                    && e.starts_with(event)
                    && e.as_bytes()[event.len()] == b'.'
        })
    }

    /// The selection after the transaction, given its start selection.
    pub fn new_selection(&self, start: &EditorSelection) -> EditorSelection {
        self.selection
            .clone()
            .unwrap_or_else(|| start.map(&self.changes, -1))
    }

    /// Port of `mergeTransaction`: combines `self` with `next`. When
    /// `sequential`, `next`'s changes apply to the document `self` produces;
    /// otherwise both refer to the start document. Annotations keep the
    /// first value set, as CodeMirror's `annotation()` lookup does.
    pub fn merge(self, next: Transaction, sequential: bool) -> Transaction {
        let (map_for_a, map_for_b, changes) = if sequential {
            let len = next.changes.len();
            (
                next.changes.desc().clone(),
                ChangeSet::empty(len).desc().clone(),
                self.changes.compose(&next.changes),
            )
        } else {
            let mapped = next.changes.map(&self.changes, false);
            let for_b = self.changes.map_desc(&next.changes, true);
            let changes = self.changes.compose(&mapped);
            (mapped.desc().clone(), for_b, changes)
        };
        let selection = match next.selection {
            Some(selection) => Some(selection.map(&map_for_b, -1)),
            None => self
                .selection
                .map(|selection| selection.map(&map_for_a, -1)),
        };
        let mut effects = map_effects(&self.effects, &map_for_a);
        effects.extend(map_effects(&next.effects, &map_for_b));
        Transaction {
            changes,
            selection,
            effects,
            user_event: self.user_event.or(next.user_event),
            add_to_history: self.add_to_history.or(next.add_to_history),
            isolate: self.isolate.or(next.isolate),
            scroll_into_view: self.scroll_into_view || next.scroll_into_view,
            time: self.time.or(next.time),
            filter: self.filter && next.filter,
            from_history: self.from_history.or(next.from_history),
            serial: 0,
            history_step: HistoryStep::None,
            join_history: self.join_history,
            from_vim: self.from_vim && next.from_vim,
        }
    }
}

/// What one range contributes in [`EditorState::change_by_range`].
pub struct RangeChange {
    pub changes: ChangeSet,
    pub range: SelectionRange,
    pub effects: Vec<Effect>,
}

impl RangeChange {
    /// The range stays as it is and nothing changes.
    pub fn keep(state: &EditorState, range: SelectionRange) -> RangeChange {
        RangeChange {
            changes: ChangeSet::empty(state.doc.len()),
            range,
            effects: vec![],
        }
    }
}

/// The editor state.
#[derive(Clone)]
pub struct EditorState {
    doc: Document,
    selection: EditorSelection,
    config: Arc<Config>,
    history: History,
    /// `markdown-pairing.ts` `generatedPairs`.
    pairs: Vec<MarkdownPair>,
    /// `closeBrackets`' `bracketState`: closing brackets it inserted.
    closed: Vec<usize>,
    clock: Clock,
    /// The syntax tree of `doc`, parsed on first use.
    tree: OnceLock<Arc<Tree>>,
    /// A tree of an earlier version and how the text changed since, for
    /// parsing `doc` incrementally (`markdown::parse_incremental`).
    base: Option<(Arc<Tree>, markdown::Edit)>,
}

impl std::fmt::Debug for EditorState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorState")
            .field("doc", &self.doc)
            .field("selection", &self.selection)
            .field("pairs", &self.pairs)
            .finish()
    }
}

impl EditorState {
    /// A state for `text` (line breaks normalised to `"\n"`, as CodeMirror
    /// does) with a cursor at the start.
    pub fn new(text: &str, config: Config) -> EditorState {
        EditorState {
            doc: Document::new(&normalize_line_breaks(text)),
            selection: EditorSelection::single_cursor(0),
            config: Arc::new(config),
            history: History::default(),
            pairs: vec![],
            closed: vec![],
            clock: system_clock(),
            tree: OnceLock::new(),
            base: None,
        }
    }

    pub fn with_selection(mut self, selection: EditorSelection) -> EditorState {
        for range in selection.ranges() {
            assert!(
                range.to <= self.doc.len(),
                "selection points outside of document"
            );
        }
        self.selection = selection;
        self
    }

    /// A copy for working out a run of transactions (the Vim engine's
    /// replays), with the undo history only when `history` (undo inside a
    /// macro needs it). The rope and caches are shared, not copied.
    pub(crate) fn scratch(&self, history: bool) -> EditorState {
        EditorState {
            doc: self.doc.clone(),
            selection: self.selection.clone(),
            config: self.config.clone(),
            history: if history { self.history.clone() } else { History::default() },
            pairs: self.pairs.clone(),
            closed: self.closed.clone(),
            clock: self.clock.clone(),
            tree: self.tree.clone(),
            base: self.base.clone(),
        }
    }

    pub fn with_clock(mut self, clock: Clock) -> EditorState {
        self.clock = clock;
        self
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    pub fn text(&self) -> &str {
        self.doc.text()
    }

    /// The whole text, shared.
    pub fn text_arc(&self) -> Arc<str> {
        self.doc.text_arc()
    }

    pub fn slice(&self, from: usize, to: usize) -> &str {
        self.doc.slice(from, to)
    }

    /// `sliceDoc` with JavaScript `slice` leniency: an empty string when
    /// `from >= to`, and clamped to the document.
    pub(crate) fn slice_lenient(&self, from: usize, to: usize) -> &str {
        crate::text::js_slice(self.text(), from, to)
    }

    pub fn line_at(&self, pos: usize) -> Line {
        self.doc.line_at(pos)
    }

    pub fn line(&self, number: usize) -> Line {
        self.doc.line(number)
    }

    pub fn line_text(&self, line: Line) -> &str {
        self.doc.line_text(line)
    }

    pub fn selection(&self) -> &EditorSelection {
        &self.selection
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Replaces the configuration, as CodeMirror's `reconfigure` does when a
    /// setting changes: the document, selection and history stay, and an
    /// extension turned off drops its state (the generated pairs).
    pub fn reconfigure(&mut self, config: Config) {
        if !config.auto_pair {
            self.pairs.clear();
        }
        self.config = Arc::new(config);
    }

    pub fn read_only(&self) -> bool {
        self.config.read_only
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// The generated Markdown pairs being tracked.
    /// Closing brackets `closeBrackets` inserted (`bracketState`).
    pub fn closed_brackets(&self) -> &[usize] {
        &self.closed
    }

    pub fn generated_pairs(&self) -> &[MarkdownPair] {
        &self.pairs
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }

    /// The Markdown syntax tree for the current document: parsed again only
    /// around what changed since the last tree asked for.
    pub fn tree(&self) -> &Tree {
        self.tree.get_or_init(|| {
            Arc::new(match &self.base {
                Some((tree, edit)) => markdown::parse_incremental(self.doc.text(), tree, *edit),
                None => markdown::parse(self.doc.text()),
            })
        })
    }

    /// The tree as shared, parsing it if needed.
    pub fn tree_arc(&self) -> Arc<Tree> {
        self.tree();
        self.tree.get().expect("parsed").clone()
    }

    /// Supplies a tree parsed elsewhere (for example incrementally); it must
    /// match the current document.
    pub fn set_tree(&mut self, tree: Arc<Tree>) {
        self.tree = OnceLock::new();
        self.base = None;
        let _ = self.tree.set(tree);
    }

    /// Where the document changed, for the next incremental parse: the
    /// current tree (or the pending base) and the change, joined with any
    /// earlier change not parsed yet.
    fn rebase(&mut self, changes: &ChangeSet) {
        let mut first: Option<(usize, usize)> = None;
        let mut last = (0, 0);
        changes.iter_changed_ranges(
            |from_a, to_a, from_b, to_b| {
                first.get_or_insert((from_a, from_b));
                last = (to_a, to_b);
            },
            false,
        );
        let Some((from, _)) = first else {
            // Nothing to go by: parse the next version whole.
            self.tree = OnceLock::new();
            self.base = None;
            return;
        };
        let edit = markdown::Edit { from, old_to: last.0, new_to: last.1 };
        self.base = match (std::mem::take(&mut self.tree).into_inner(), self.base.take()) {
            (Some(tree), _) => Some((tree, edit)),
            (None, Some((tree, earlier))) => Some((tree, earlier.then(edit))),
            (None, None) => None,
        };
    }

    /// `state.changes(specs)`: a change set against this document.
    pub fn changes(&self, specs: impl IntoIterator<Item = ChangeSpec>) -> ChangeSet {
        ChangeSet::of(specs, self.doc.len())
    }

    /// A transaction that only sets the selection.
    pub fn select(&self, selection: EditorSelection) -> Transaction {
        Transaction::new(ChangeSet::empty(self.doc.len())).with_selection(selection)
    }

    /// A transaction with these changes.
    pub fn update(&self, specs: impl IntoIterator<Item = ChangeSpec>) -> Transaction {
        Transaction::new(self.changes(specs))
    }

    /// A transaction that does nothing; see [`Transaction::is_noop`].
    pub fn noop(&self) -> Transaction {
        Transaction::new(ChangeSet::empty(self.doc.len()))
    }

    /// Port of `EditorState.changeByRange`: runs `f` for every range and
    /// combines the per-range changes, mapping earlier ranges over later
    /// changes.
    pub fn change_by_range(
        &self,
        mut f: impl FnMut(&EditorState, SelectionRange) -> RangeChange,
    ) -> Transaction {
        let sel = &self.selection;
        let first = f(self, sel.ranges()[0]);
        let mut changes = first.changes;
        let mut ranges = vec![first.range];
        let mut effects = first.effects;
        for &range in &sel.ranges()[1..] {
            let result = f(self, range);
            let new_mapped = result.changes.map(&changes, false);
            for earlier in ranges.iter_mut() {
                *earlier = earlier.map(&new_mapped, -1);
            }
            let map_by = changes.map_desc(&result.changes, true);
            ranges.push(result.range.map(&map_by, -1));
            changes = changes.compose(&new_mapped);
            let mut mapped = map_effects(&effects, &new_mapped);
            mapped.extend(map_effects(&result.effects, &map_by));
            effects = mapped;
        }
        Transaction::new(changes)
            .with_selection(EditorSelection::create(ranges, sel.main_index()))
            .with_effects(effects)
    }

    /// `state.replaceSelection(text)`: replaces every range with `text`.
    pub fn replace_selection(&self, text: &str) -> Transaction {
        let text = normalize_line_breaks(text);
        self.change_by_range(|state, range| RangeChange {
            changes: state.changes([ChangeSpec::replace(range.from, range.to, text.as_ref())]),
            range: EditorSelection::cursor(range.from + text.len(), 0),
            effects: vec![],
        })
    }

    /// Runs the transaction filters, as `state.update` does before a
    /// transaction exists. [`EditorState::apply`] calls this; commands that
    /// inspect a filtered transaction can call it directly.
    pub fn filter(&self, tr: Transaction) -> Transaction {
        if !tr.filter {
            return tr;
        }
        // CodeMirror runs filters from the last registered to the first.
        // MarkdownEditor.tsx registers tableBoundary before emptyListPaste.
        let mut tr = tr;
        if self.config.live {
            tr = crate::lists::bare_marker_paste(self, tr);
            tr = crate::table_boundary::table_boundary(self, tr);
        }
        // Filtered once; applying it must not filter again.
        tr.filter = false;
        tr
    }

    /// Filters and commits a transaction, returning it as applied (the gpui
    /// element reads its changes to update layout).
    pub fn apply(&mut self, tr: Transaction) -> Transaction {
        let mut tr = self.filter(tr);
        if tr.time.is_none() {
            tr.time = Some(self.now());
        }
        let new_doc = if tr.doc_changed() {
            tr.changes.apply(&self.doc)
        } else {
            self.doc.clone()
        };
        let mut selection = tr.new_selection(&self.selection);
        if selection
            .ranges()
            .iter()
            .any(|range| range.to > new_doc.len())
        {
            debug_assert!(false, "selection points outside of document");
            let len = new_doc.len();
            selection = EditorSelection::create(
                selection
                    .ranges()
                    .iter()
                    .map(|r| EditorSelection::range(r.anchor().min(len), r.head().min(len)))
                    .collect(),
                selection.main_index(),
            );
        }

        if self.config.history {
            if tr.doc_changed() && tr.from_history.is_none() && tr.add_to_history != Some(false) {
                tr.serial = next_serial();
            }
            self.history = self.history.update(self, &tr);
            tr.history_step = match &tr.from_history {
                Some(from) if tr.doc_changed() && from.side == Side::Done => HistoryStep::Undo(from.steps.clone()),
                Some(from) if tr.doc_changed() => HistoryStep::Redo(from.steps.clone()),
                None if tr.serial != 0 => HistoryStep::Recorded(tr.serial),
                _ => HistoryStep::None,
            };
        }

        if self.config.auto_pair {
            // markdown-pairing.ts generatedPairs.update
            let mut pairs = std::mem::take(&mut self.pairs);
            if tr.doc_changed() && !pairs.is_empty() {
                let mapped: Vec<_> = pairs
                    .iter()
                    .map(|pair| MarkdownPair {
                        from: tr.changes.map_pos(pair.from, 1),
                        close: tr.changes.map_pos(pair.close, 1),
                        marker: pair.marker.clone(),
                    })
                    .collect();
                pairs = valid_pairs(&mapped, new_doc.text());
            }
            for effect in &tr.effects {
                match effect {
                    Effect::AddPair(pair) => pairs.push(pair.clone()),
                    Effect::RestorePairs(restored) => pairs = valid_pairs(restored, new_doc.text()),
                    Effect::ClearFocus | Effect::CloseBracket(_) => {}
                }
            }
            self.pairs = pairs;
        }

        // `bracketState.update`: each closed bracket is the range
        // `pos..pos + 1` (start side 1, end side -1), gone once its bracket is
        // deleted; a selection keeps only those on its main head's line.
        let mut closed = std::mem::take(&mut self.closed);
        if tr.doc_changed() {
            closed = closed
                .into_iter()
                .filter_map(|pos| {
                    let from = tr.changes.map_pos(pos, 1);
                    let to = tr.changes.map_pos(pos + 1, -1);
                    (from < to).then_some(from)
                })
                .collect();
        }
        if tr.selection.is_some() {
            let head = selection.main().head();
            let line = new_doc.line_at(head);
            closed.retain(|&pos| pos >= line.from && pos <= line.to);
        }
        for effect in &tr.effects {
            if let Effect::CloseBracket(pos) = effect {
                closed.push(*pos);
            }
        }
        self.closed = closed;

        if tr.doc_changed() {
            self.rebase(&tr.changes);
            self.doc = new_doc;
        }
        self.selection = selection;
        tr
    }

    /// Runs a command and applies its transaction. Returns whether the
    /// command handled the input.
    pub fn run(&mut self, command: impl FnOnce(&EditorState) -> Option<Transaction>) -> bool {
        match command(self) {
            Some(tr) => {
                self.apply(tr);
                true
            }
            None => false,
        }
    }

    /// The effects history stores to invert a transaction
    /// (`invertedEffects`): generated pairs come back on undo.
    pub(crate) fn inverted_effects(&self, tr: &Transaction) -> Vec<Effect> {
        if self.config.auto_pair && tr.doc_changed() {
            vec![Effect::RestorePairs(self.pairs.clone())]
        } else {
            vec![]
        }
    }
}
