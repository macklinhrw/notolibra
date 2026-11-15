//! The Learn pane's state and what it does (rendering is in `render`).

use gpui_kit::*;
use learn::atom::{self, Atom, Kind};
use learn::lesson;
use learn::library::Library;
use learn::schedule::{Rating, Scheduler, short_interval};
use learn::{log, props};
use note_model::frontmatter::PropertyValue;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// What the applet asks of the workspace.
#[derive(Clone, Debug)]
pub enum LearnEvent {
    /// Opens a vault note, kept.
    OpenNote(String),
    /// Opens another vault file as its type opens (an explainer's HTML in the app's browser).
    OpenFile(String),
    /// Opens a vault file in the Code applet (a code question's file).
    OpenCode(String),
    /// A link in an explainer drawn in Learn: `target` (a web address, a
    /// relative path or a wiki link's target) resolved from `from`, the
    /// explainer's vault path, as a note's link is.
    OpenLink { from: String, target: String },
    /// A Learn page in a new Learn tab (`beside`: a new pane beside this
    /// one): a skill's page, else as `open_learn_note` shows the note.
    OpenPage { path: String, beside: bool },
    /// A row of a link's right-click menu in Learn's text (Open in new tab,
    /// Reveal, Copy link…), the link resolved from `from` as a click's is.
    LinkAction { from: String, target: String, action: crate::file_actions::LinkAction },
    /// What the tutor popup's chat pane asks of the workspace (links, notes, reveals).
    Chat(crate::chat::ChatEvent),
    /// Open as a pane: the lesson's chat (`chat`, else the one used last)
    /// in a Tutor pane beside Learn.
    OpenTutor { lesson: String, chat: Option<String> },
    /// Add to Tutor: chips for the lesson's chat used last, in a Tutor pane
    /// beside Learn (opened or reused), its composer focused.
    AddToTutor { lesson: String, records: Vec<chat_model::ContextRecord> },
}

/// The page on the right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Today,
    NewLesson,
    /// A lesson's map: its graph across the whole pane, by its note's path.
    Lesson(String),
    /// A lesson's course page (`course_page`): its units, assignments,
    /// grades, skills and the tutor's changes, by its note's path.
    Course(String),
    /// An explainer drawn in Learn, by its HTML's vault path (`explainer`).
    Explainer(String),
    /// A skill's page, by its atom's note (`skill_view`): its estimate,
    /// study items, check, assignments and evidence. Full-pane.
    Skill(String),
}

/// Panes this wide or wider dock the lesson list, as the chat's list docks.
pub const DOCK_WIDTH: f32 = 760.;

/// A new lesson's form; nothing is on disk until it is started.
pub struct Draft {
    pub goal: Entity<ui::TextareaState>,
    /// The time a day, typed in `day_unit`; empty: not known.
    pub daily: Entity<ui::TextInput>,
    pub day_unit: lesson::DayUnit,
    /// How long the lesson lasts, typed in `length_unit`; empty: no end.
    pub length: Entity<ui::TextInput>,
    pub length_unit: lesson::LengthUnit,
    pub error: Option<String>,
    /// Start lesson was pressed and the title is being generated.
    pub naming: bool,
}

/// How long a new lesson waits for its generated title before taking the goal's.
const LESSON_TITLE_TIMEOUT_MS: u64 = 20_000;

pub use super::test_run::TestRun;

/// How a review came about, for the log (a test's reviews are
/// `learn::grading`'s).

enum Source {
    /// A flashcard.
    Recall,
    /// "I already know this": an Easy review, and a skill is `skipped`
    /// (the suggestions move past it; no evidence is added).
    Known,
}

/// A review: one memory at a time, each picked when it's reached
/// (`Library::next_memory`), so memories that come due meanwhile join it.
pub struct Session {
    /// The memory shown: (lesson note, atom note); none when done.
    pub shown: Option<(String, String)>,
    /// Memories left, the one shown included.
    pub left: usize,
    /// The lesson reviewed (its note), or every lesson.
    pub only: Option<String>,
    /// Recalling one memory (Recall now): the review ends after it.
    pub one: bool,
    /// With none shown: when the next memory comes due. The review shows
    /// it then, if it's still open.
    pub waiting: Option<chrono::DateTime<chrono::Utc>>,
    /// Ticks each second: the wait's countdown, and the memory when due.
    _clock: Option<Task<()>>,
    /// The answer (a memory) is showing.
    pub revealed: bool,
    /// A `type` review's answer box (`review_view`), what was typed, and
    /// how it compared once checked.
    pub answer: Option<Entity<ui::TextInput>>,
    pub typed: String,
    pub checked: Option<learn::typed::Checked>,
    /// A pack's review kind's view for the review shown (`review_view`,
    /// `kinds`), or why the kind can't run (shown as a flip card).
    pub kind: Option<super::review_view::KindState>,
    pub reviewed: usize,
    /// The lesson it was started from, to go back to.
    pub from: Page,
}

pub struct LearnPane {
    pub(super) vault: Option<PathBuf>,
    /// The window's workspace, handed to the tutor's chat pane so its
    /// composer behaves as the Chat applet's (`ChatPane::new_in`); None in
    /// an agent's own window.
    workspace: Option<crate::chat::workspace_api::Workspace>,
    /// Each note's text as [`Self::read_note`] last read it, until it's
    /// saved: what changed since then merges with Learn's write
    /// (`crate::text_files`).
    bases: std::cell::RefCell<std::collections::HashMap<String, String>>,
    /// The last save written off the UI thread: the next waits for it, so
    /// saves land in the order they were made ([`Self::save`]).
    saving: std::cell::RefCell<Option<futures::future::Shared<Task<Result<(), String>>>>>,
    pub focus_handle: FocusHandle,
    pub library: Library,
    pub(super) loaded: bool,
    pub scheduler: Rc<Scheduler>,
    pub page: Page,
    /// The pages shown before and after this one (`history`).
    pub(super) nav: super::history::LearnHistory,
    /// The atom shown beside a lesson's graph, by path.
    pub selected: Option<String>,
    pub draft: Option<Draft>,
    pub session: Option<Session>,
    pub test_run: Option<TestRun>,
    /// An assignment open on its page (`assignment_view`).
    pub(super) assignment_run: Option<super::assignment_view::AssignmentRun>,
    /// The study items of the skill page shown (`study_view`), on `Page::Skill`.
    pub(super) study: Option<super::study_view::StudyRun>,
    /// Where a skill's page goes back to.
    pub(super) skill_from: Option<Page>,
    /// Each lesson's tutor decisions (`Decisions.md`), by the lesson's note, read with each scan.
    pub(super) decisions: std::collections::HashMap<String, Vec<learn::decision::Decision>>,
    /// Each started assignment's workspace's last change, by the
    /// assignment's note, read with each scan (an idle one tells the tutor).
    pub(super) workspace_changed: std::collections::HashMap<String, chrono::DateTime<chrono::Utc>>,
    /// Tutor events told this session (an idle assignment, a return), so
    /// none is told twice before its note records it.
    pub(super) told: std::cell::RefCell<std::collections::HashSet<String>>,
    /// The decision whose Undo is being confirmed (the Decisions tab).
    pub undo_confirm: Option<String>,
    /// The lesson shown's graph (`graph_view`), kept across renders for its physics.
    pub graph: Entity<super::graph_view::LessonGraph>,
    /// Questions and explanations as Markdown (`chat::markdown`), by key.
    pub docs: std::cell::RefCell<std::collections::HashMap<String, Rc<std::cell::RefCell<crate::message_markdown::MessageDoc>>>>,
    pub(super) theme: std::cell::RefCell<Option<Rc<crate::editor::theme::Theme>>>,
    /// The text selected in those docs (`text_select`).
    pub(super) selecting: super::text_select::Selecting,
    /// A message under the page's header: (text, an error).
    pub(super) notice: Option<(String, bool)>,
    /// Scans finished (verification runs wait on it).
    pub scans: u64,
    /// The pane's width as last drawn: the list docks at [`DOCK_WIDTH`].
    pub width: Rc<std::cell::Cell<f32>>,
    /// The pane's bounds in the window as last drawn (Vim mode's hints and scroll).
    pub bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// Vim mode's hints showing (`vim_keys`).
    pub(super) hints: Option<crate::hints::NativeHints>,
    /// The `docs` keys the last render drew: the hints' links come from these only.
    pub(super) drawn_docs: std::cell::RefCell<std::collections::HashSet<String>>,
    /// Narrow: the lesson list's drawer is open.
    pub(super) list_open: bool,
    /// A lesson's unit popup is open (the bar's Unit N).
    pub progress_open: bool,
    /// The course page's tab (`course_page::TABS`).
    pub(super) course_tab: usize,
    /// The Practice tab's scope (`practice_view::SCOPES`), unit (from 0;
    /// `None`: every unit) and order (`practice_view::ORDERS`).
    pub(super) practice_scope: usize,
    pub(super) practice_unit: Option<usize>,
    pub(super) practice_order: usize,
    /// The Cards tab (`cards_view`): its filters, selection and listing.
    pub(super) cards: super::cards_view::CardsTab,
    /// Card audio: the clip playing, what autoplay last saw (`card_audio`).
    pub(super) card_audio: super::card_audio::CardAudio,
    /// The map's card groups, kept until the library or the minute changes
    /// (`lesson_view`), and the group opened into its cards.
    pub(super) map_groups: std::cell::RefCell<Option<((u64, Vec<usize>, u32, u64, i64), Rc<Vec<super::lesson_view::CardGroups>>)>>,
    /// The map's nodes and edges (`learn::map::build`), kept until the
    /// library or the lessons shown change (`LessonView::map_of`).
    pub(super) map_built: std::cell::RefCell<Option<(super::lesson_view::MapKey, Rc<learn::map::Map>)>>,
    pub(super) map_open: std::cell::RefCell<Option<String>>,
    /// The queue, next steps, units and counts the pages show, kept until
    /// the library may have changed (`derived`).
    pub(super) derived: super::derived::Derived,
    /// The course page's long lists' row views (`course_rows`).
    pub(super) row_views: super::course_rows::Chunks,
    /// The course page's scroll, and its scrollbar's view.
    pub(super) course_scroll: ScrollHandle,
    pub(super) page_scrollbar: std::cell::RefCell<Option<Entity<super::course_rows::PageScrollbar>>>,
    /// Units opened or closed by hand on the Units tab, by lesson and unit
    /// (the current one starts open, the rest closed).
    pub(super) unit_toggles: std::collections::HashSet<(String, usize)>,
    /// Where the selected node's card was last placed (its top left, the
    /// top estimated when the card hangs from its bottom edge).
    pub card_at: std::cell::Cell<Option<(f32, f32)>>,
    /// The selected node's card's text, scrolled.
    pub card_scroll: ScrollHandle,
    /// The scroll keys' motion (`vim_keys`).
    pub key_scroll: app_core::key_scroll::KeyScroll,
    /// The map shows every lesson, not only the open one (the bar's map button).
    pub map_all: bool,
    /// The tutor popup is open, and the chat pane it shows (the lesson's
    /// tutor chat, in the Learn space), made when first opened.
    pub tutor_open: bool,
    /// The popup is enlarged to the whole pane.
    pub tutor_large: bool,
    /// The popup's chat pane, for the lesson (its note's path) it was made for.
    pub tutor_view: Option<(String, Entity<crate::chat::ChatPane>)>,
    /// The chat the popup shows: the tutor, another of the lesson's chats, or
    /// an agent's chat opened from one.
    pub(super) popup_chat: Option<String>,
    /// The explainer shown on [`Page::Explainer`].
    pub explainer: Option<super::explainer::ExplainerPage>,
    /// Folded sections opened or closed in each explainer (by vault path, then place).
    pub(super) explainer_details: std::collections::HashMap<String, std::collections::HashMap<usize, bool>>,
    /// How explainers are set (the app's, per vault), and the reader's chrome:
    /// the outline beside the page, the settings popover.
    pub(super) reading_settings: super::explainer::reading::ReadingSettings,
    pub(super) outline_open: bool,
    pub(super) reading_settings_open: bool,
    /// Every explainer's reading progress, and reading times (seconds) of
    /// the lessons' explainers, by vault path (read with each scan).
    pub(super) reading_records: std::collections::HashMap<String, learn::explainer::reading::Progress>,
    pub(super) reading_estimates: std::collections::HashMap<String, f32>,
    tutor_events: Option<Subscription>,
    /// An agent's view of an explainer (`agent_view`): drawn as the learner
    /// sees it, but nothing the learner keeps is read back or saved (where
    /// they left the page, its ticks, the last lesson).
    pub agent_view: bool,
    /// Drawn in a window never shown, for a picture (`explainer::agent`): a
    /// figure's 3D scenes are drawn at rest where they're painted, never
    /// later (`explainer::scene`).
    pub scenes_at_rest: bool,
    /// A visual drawn inside a chat's reply (`explainer::inline`): only
    /// the page, at its own height, with the height it was last drawn at.
    pub inline: Option<Rc<std::cell::Cell<f32>>>,
    scanning: bool,
    rescan: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<LearnEvent> for LearnPane {}

fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// Whether a change touched anything in the Learning folder.
fn touches(change: &vault_index::Change) -> bool {
    let inside = |p: &String| p == learn::FOLDER || p.starts_with(&format!("{}/", learn::FOLDER));
    change.initial || change.entries.iter().any(inside) || change.changed.iter().any(inside) || change.removed.iter().any(inside)
}

impl LearnPane {
    pub fn new(
        workspace: Option<crate::chat::workspace_api::Workspace>,
        state: &Map<String, Value>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LearnPane {
        let vault = crate::appearance::vault(cx).map(Path::to_owned);
        let mut subscriptions = Vec::new();
        if let Some(vault) = &vault {
            let service = crate::index::IndexService::of(vault, cx);
            subscriptions.push(cx.subscribe(&service, |this: &mut LearnPane, _, change: &Arc<vault_index::Change>, cx| {
                if touches(change) {
                    this.scan(cx);
                    this.explainer_changed(change, cx);
                }
            }));
        }
        let graph = cx.new(|_| super::graph_view::LessonGraph::new());
        subscriptions.push(cx.subscribe(&graph, |this: &mut LearnPane, _, event: &super::graph_view::GraphEvent, cx| match event {
            super::graph_view::GraphEvent::Select(path) => this.select_atom(path.clone(), cx),
            super::graph_view::GraphEvent::Open(path) => this.open_note(path, cx),
            // A selected node's card follows it as the graph moves, pans and zooms.
            super::graph_view::GraphEvent::Moved => {
                if this.selected.is_some() && !this.progress_open {
                    cx.notify();
                }
            }
        }));
        // A lesson named by the pane's descriptor, else the lesson used last: its course page.
        let last = vault.as_deref().and_then(super::explainer::reading::load_last_lesson);
        let page = match state.get("lesson").and_then(Value::as_str).map(str::to_owned).or(last) {
            Some(path) => Page::Course(path),
            None => Page::Today,
        };
        let reading_settings = vault.as_deref().map(super::explainer::reading::load_settings).unwrap_or_default();
        let mut pane = LearnPane::bare(vault, page, reading_settings, graph, subscriptions, cx);
        pane.workspace = workspace;
        pane.scan(cx);
        super::agents::register_learn_pane(cx.entity().downgrade());
        pane
    }

    /// A pane with nothing read yet: no scan, not one of the panes the
    /// tutor's context reads (`new` and `inline_visual` build on it).
    pub(in crate::learn) fn bare(
        vault: Option<PathBuf>,
        page: Page,
        reading_settings: super::explainer::reading::ReadingSettings,
        graph: Entity<super::graph_view::LessonGraph>,
        subscriptions: Vec<Subscription>,
        cx: &mut Context<Self>,
    ) -> LearnPane {
        // Every notify may follow a change to the library: what `derived`
        // keeps is worked out again, but for the course page's scroll.
        let mut subscriptions = subscriptions;
        subscriptions.push(cx.observe_self(|this: &mut LearnPane, _| this.derived.notified(this.course_scroll.offset())));
        LearnPane {
            vault,
            focus_handle: cx.focus_handle(),
            library: Library::default(),
            loaded: false,
            scheduler: Rc::new(Scheduler::default()),
            page,
            nav: Default::default(),
            selected: None,
            draft: None,
            session: None,
            test_run: None,
            assignment_run: None,
            study: None,
            skill_from: None,
            decisions: Default::default(),
            workspace_changed: Default::default(),
            told: Default::default(),
            undo_confirm: None,
            graph,
            docs: Default::default(),
            bounds: Default::default(),
            hints: None,
            drawn_docs: Default::default(),
            theme: Default::default(),
            selecting: Default::default(),
            notice: None,
            bases: Default::default(),
            saving: Default::default(),
            scans: 0,
            width: Rc::new(std::cell::Cell::new(1000.)),
            list_open: false,
            progress_open: false,
            course_tab: 0,
            practice_scope: super::practice_view::MISSED,
            practice_unit: None,
            practice_order: super::practice_view::BY_DUE,
            cards: Default::default(),
            card_audio: Default::default(),
            map_groups: Default::default(),
            map_built: Default::default(),
            map_open: Default::default(),
            derived: Default::default(),
            row_views: Default::default(),
            course_scroll: ScrollHandle::new(),
            page_scrollbar: Default::default(),
            unit_toggles: Default::default(),
            card_at: std::cell::Cell::new(None),
            card_scroll: ScrollHandle::new(),
            key_scroll: Default::default(),
            map_all: false,
            tutor_open: false,
            tutor_large: false,
            tutor_view: None,
            workspace: None,
            popup_chat: None,
            explainer: None,
            explainer_details: Default::default(),
            reading_settings,
            outline_open: false,
            reading_settings_open: false,
            reading_records: Default::default(),
            reading_estimates: Default::default(),
            tutor_events: None,
            agent_view: false,
            scenes_at_rest: false,
            inline: None,
            scanning: false,
            rescan: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Reads the Learning folder again, off the UI thread.
    pub fn scan(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            self.loaded = true;
            return;
        };
        if self.scanning {
            self.rescan = true;
            return;
        }
        self.scanning = true;
        let task = cx.background_executor().spawn(async move {
            let library = Library::scan(&vault, today());
            // How far each explainer has been read, and how long each takes.
            let records = super::explainer::reading::load_records(&vault);
            let estimates: std::collections::HashMap<String, f32> = library
                .lessons
                .iter()
                .flat_map(|l| l.pages.iter())
                .filter_map(|p| super::explainer::reading::estimate(&vault.join(p)).map(|s| (p.clone(), s)))
                .collect();
            // Each lesson's explainers run the format's runtime the app was built with.
            for data in &library.lessons {
                if let Some((folder, _)) = data.lesson.path.rsplit_once('/')
                    && let Err(error) = learn::explainer::install_runtime(&vault.join(learn::content_folder(folder)))
                {
                    ::log::warn!("couldn't put the explainer runtime in {folder}: {error}");
                }
            }
            let decisions = super::course::read_decisions(&vault, &library);
            let changed = super::course::workspace_changes(&vault, &library);
            (library, records, estimates, decisions, changed)
        });
        cx.spawn(async move |this, cx| {
            let (library, records, estimates, decisions, changed) = task.await;
            let _ = this.update(cx, |this, cx| {
                // The tools find a call's lesson from its tutor chat.
                if let Some(vault) = &this.vault {
                    for data in &library.lessons {
                        for chat in data.lesson.tutor.iter().chain(&data.lesson.chats) {
                            super::agents::remember(vault, chat, &data.lesson.path);
                        }
                    }
                }
                this.library = library;
                this.decisions = decisions;
                this.workspace_changed = changed;
                this.reading_records = records;
                this.reading_estimates = estimates;
                // The open explainer's progress is newer than what's on disk.
                if let Some(state) = this.explainer.as_ref().filter(|s| s.loaded.is_some()) {
                    this.reading_records.insert(state.path.clone(), state.reader.progress.borrow().clone());
                }
                let records = &this.reading_records;
                this.library.set_reading(|page| records.get(page).is_some_and(super::explainer::reading::started));
                this.refresh_card_places();
                this.test_scanned();
                this.loaded = true;
                this.scanning = false;
                this.scans += 1;
                this.course_scanned(cx);
                // A lesson or atom that went away is no longer shown.
                if let Page::Lesson(path) | Page::Course(path) = &this.page
                    && this.library.lesson_at(path).is_none()
                {
                    this.page = Page::Today;
                }
                if let Page::Skill(path) = &this.page
                    && this.find_atom(path).is_none()
                {
                    this.study = None;
                    this.page = Page::Today;
                }
                if this
                    .selected
                    .as_ref()
                    .is_some_and(|s| this.find_atom(s).is_none() && this.find_test(s).is_none() && this.find_assignment(s).is_none())
                {
                    this.selected = None;
                }
                if std::mem::take(&mut this.rescan) {
                    this.scan(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// (lesson index, atom index) of the atom note at `path`.
    pub fn find_atom(&self, path: &str) -> Option<(usize, usize)> {
        self.library.lessons.iter().enumerate().find_map(|(li, l)| l.atoms.iter().position(|a| a.path == path).map(|ai| (li, ai)))
    }

    /// (lesson index, test index) of the test note at `path`.
    pub fn find_test(&self, path: &str) -> Option<(usize, usize)> {
        self.library.lessons.iter().enumerate().find_map(|(li, l)| l.tests.iter().position(|t| t.path == path).map(|ti| (li, ti)))
    }

    pub(super) fn lesson_index(&self) -> Option<usize> {
        match &self.page {
            Page::Lesson(path) | Page::Course(path) => self.library.lesson_at(path),
            _ => None,
        }
    }

    /// The lesson the page is about: its map or its course page.
    pub(super) fn page_lesson(&self) -> Option<&String> {
        match &self.page {
            Page::Lesson(path) | Page::Course(path) => Some(path),
            _ => None,
        }
    }

    pub fn show_today(&mut self, cx: &mut Context<Self>) {
        self.list_open = false;
        self.page = Page::Today;
        self.notice = None;
        cx.notify();
    }

    /// A lesson's course page, with the lesson list beside it.
    pub fn show_course(&mut self, path: &str, cx: &mut Context<Self>) {
        self.cards.for_lesson(path);
        self.list_open = false;
        self.page = Page::Course(path.to_owned());
        self.notice = None;
        self.progress_open = false;
        self.tutor_open = false;
        self.lesson_opened(path, cx);
        if let Some(vault) = self.vault.as_ref().filter(|_| !self.agent_view) {
            super::explainer::reading::save_last_lesson(vault, path);
        }
        cx.notify();
    }

    /// A lesson's map: its graph across the whole pane.
    pub fn show_lesson(&mut self, path: &str, cx: &mut Context<Self>) {
        self.list_open = false;
        if let Some(vault) = self.vault.as_ref().filter(|_| !self.agent_view) {
            super::explainer::reading::save_last_lesson(vault, path);
        }
        self.page = Page::Lesson(path.to_owned());
        self.notice = None;
        self.lesson_opened(path, cx);
        if self.selected.as_ref().is_some_and(|s| !s.starts_with(&format!("{}/", path.rsplit_once('/').map_or("", |(f, _)| f)))) {
            self.selected = None;
        }
        cx.notify();
    }

    pub fn select_atom(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        // On the whole map, a node of another lesson opens that lesson, still selected.
        if let (Some(atom), Page::Lesson(open)) = (path.as_ref(), &self.page)
            && let Some(lesson) = self.library.lessons.iter().find(|d| {
                d.atoms.iter().any(|a| &a.path == atom)
                    || d.tests.iter().any(|t| &t.path == atom)
                    || d.assignments.iter().any(|a| &a.path == atom)
            })
            && &lesson.lesson.path != open
        {
            let lesson = lesson.lesson.path.clone();
            self.show_lesson(&lesson, cx);
        }
        // A node's card takes the Progress panel's place.
        if path.is_some() {
            self.progress_open = false;
        }
        if self.selected != path {
            self.card_scroll.set_offset(point(px(0.), px(0.)));
            // The card's text is measured as it is drawn: draw again so its fade shows.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(60)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        self.selected = path;
        cx.notify();
    }

    /// The map's back button: the lesson's course page.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.progress_open = false;
        self.tutor_open = false;
        match self.page.clone() {
            Page::Lesson(path) => self.show_course(&path, cx),
            _ => self.show_today(cx),
        }
    }

    /// The bar's Progress: opens or closes its panel (a node's card closes).
    pub fn toggle_progress(&mut self, cx: &mut Context<Self>) {
        self.progress_open = !self.progress_open;
        if self.progress_open {
            self.selected = None;
            self.tutor_open = false;
        }
        cx.notify();
    }

    /// The bar's Tutor: opens or closes the tutor popup.
    pub fn toggle_tutor(&mut self, cx: &mut Context<Self>) {
        self.tutor_open = !self.tutor_open;
        if self.tutor_open {
            self.progress_open = false;
            self.selected = None;
        }
        cx.notify();
    }

    /// Starts a tutor for a lesson made before lessons had one, and records it.
    pub fn start_lesson_tutor(&mut self, li: usize, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        let Some(data) = self.library.lessons.get(li) else { return };
        let lesson = data.lesson.clone();
        match super::agents::start_tutor(&vault, &lesson, cx) {
            Ok(tutor) => {
                let written =
                    self.read_note(&lesson.path).and_then(|text| props::set(&text, &[("tutor", PropertyValue::Text(tutor.clone()))]));
                match written {
                    Ok(text) => {
                        self.library.lessons[li].lesson.tutor = Some(tutor);
                        self.save(vec![(lesson.path.clone(), text)], cx);
                    }
                    Err(error) => self.notice = Some((error, true)),
                }
            }
            Err(error) => self.notice = Some((error, true)),
        }
        cx.notify();
    }

    /// The open lesson's tutor chat, if it has one.
    pub(super) fn lesson_tutor(&self) -> Option<String> {
        let path = self.page_lesson()?;
        self.library.lessons.iter().find(|l| &l.lesson.path == path)?.lesson.tutor.clone()
    }

    /// Makes the popup's chat pane for the open lesson, on its tutor (Learn's
    /// own chat store, embedded: no chat list or New chat of its own). Its
    /// links and notes open through the workspace as the Chat applet's do;
    /// the chat it shows is followed, and a fork made in it joins the
    /// lesson's chats.
    pub(super) fn ensure_tutor_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(vault), Some(tutor)) = (self.vault.clone(), self.lesson_tutor()) else { return };
        let Page::Lesson(lesson) = self.page.clone() else { return };
        if self.tutor_view.as_ref().is_some_and(|(path, _)| *path == lesson) {
            return;
        }
        let mut state = Map::new();
        state.insert("threadId".into(), Value::String(tutor.clone()));
        if crate::chat::hub_in(&vault, crate::chat::Space::Learn, cx).is_none() {
            self.notice = Some(("Learn's chat store couldn't be opened.".into(), true));
            return;
        }
        let view = cx.new(|cx| {
            crate::chat::ChatPane::new_in(vault.clone(), crate::chat::Space::Learn, true, self.workspace.clone(), &state, window, cx)
                .expect("the Learn store opened above")
        });
        let chats = self.lesson_chats();
        let me = cx.entity().downgrade();
        view.update(cx, |pane, cx| {
            pane.set_placeholder("Message your tutor", cx);
            pane.set_scope(chats, cx);
            // Each message says where the learner is in the lesson.
            pane.set_app_context(move |cx| me.upgrade().and_then(|me| me.read(cx).tutor_context()));
        });
        self.tutor_events = Some(cx.subscribe_in(&view, window, move |this, _, event: &crate::chat::ChatEvent, window, cx| match event {
            crate::chat::ChatEvent::State(state) => {
                if let Some(Value::String(chat)) = state.get("threadId") {
                    this.popup_chat = Some(chat.clone());
                    this.adopt_fork(chat, cx);
                    if let (Some(vault), Page::Lesson(lesson)) = (&this.vault, &this.page)
                        && this.lesson_chats().contains(chat)
                    {
                        super::agents::note_used(vault, lesson, chat);
                    }
                    cx.notify();
                }
            }
            crate::chat::ChatEvent::NewChat => this.new_popup_chat(window, cx),
            _ => cx.emit(LearnEvent::Chat(event.clone())),
        }));
        self.popup_chat = Some(tutor);
        self.tutor_view = Some((lesson, view));
    }

    /// The popup's chat list: the open lesson's chats.
    fn sync_tutor_scope(&mut self, cx: &mut Context<Self>) {
        let chats = self.lesson_chats();
        if let Some((_, view)) = &self.tutor_view {
            view.update(cx, |pane, cx| pane.set_scope(chats, cx));
        }
    }

    /// The open lesson's chats with the learner: its tutor, then the others.
    pub(super) fn lesson_chats(&self) -> Vec<String> {
        let Some(path) = self.page_lesson() else { return Vec::new() };
        let Some(data) = self.library.lessons.iter().find(|l| &l.lesson.path == path) else { return Vec::new() };
        data.lesson.tutor.iter().chain(&data.lesson.chats).cloned().collect()
    }

    /// A fork of one of the lesson's chats, made in the popup, is the
    /// lesson's too (an agent's chat opened there isn't).
    fn adopt_fork(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        let chats = self.lesson_chats();
        if chats.is_empty() || chats.iter().any(|c| c == chat) {
            return;
        }
        if super::agents::is_fork_of(&vault, &chats, chat, cx) {
            self.add_lesson_chat(chat, cx);
        }
    }

    /// Records `chat` in the open lesson's `chats`.
    fn add_lesson_chat(&mut self, chat: &str, cx: &mut Context<Self>) {
        let (Some(vault), Page::Lesson(path)) = (self.vault.clone(), self.page.clone()) else { return };
        let Some(li) = self.library.lesson_at(&path) else { return };
        match super::agents::record_chat(&vault, &path, chat) {
            Ok(_) => {
                if !self.library.lessons[li].lesson.chats.iter().any(|c| c == chat) {
                    self.library.lessons[li].lesson.chats.push(chat.to_owned());
                }
                self.sync_tutor_scope(cx);
            }
            Err(error) => self.notice = Some((format!("The lesson couldn't record its new chat: {error}"), true)),
        }
        cx.notify();
    }

    /// Shows one of the lesson's chats in the popup.
    pub fn show_popup_chat(&mut self, chat: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, view)) = &self.tutor_view else { return };
        let view = view.clone();
        view.update(cx, |pane, cx| {
            pane.open_thread(Some(chat.to_owned()), cx);
            pane.focus(window, cx);
        });
    }

    /// The popup's New chat: another chat with the lesson's tutor.
    pub fn new_popup_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(vault), Page::Lesson(path)) = (self.vault.clone(), self.page.clone()) else { return };
        let Some(li) = self.library.lesson_at(&path) else { return };
        let lesson = self.library.lessons[li].lesson.clone();
        match super::agents::start_side_chat(&vault, &lesson, cx) {
            Ok(chat) => {
                self.add_lesson_chat(&chat, cx);
                self.show_popup_chat(&chat, window, cx);
            }
            Err(error) => self.notice = Some((error, true)),
        }
        cx.notify();
    }

    /// The popup's enlarge button: the whole pane, or back to its size.
    pub fn toggle_tutor_size(&mut self, cx: &mut Context<Self>) {
        self.tutor_large = !self.tutor_large;
        cx.notify();
    }

    /// The popup's Open as a pane: the chat it shows moves to a Tutor pane
    /// beside Learn, and the popup closes.
    pub fn open_tutor_pane(&mut self, cx: &mut Context<Self>) {
        let Some(lesson) = self.page_lesson().cloned() else { return };
        let chats = self.lesson_chats();
        let chat = self.popup_chat.clone().filter(|c| chats.contains(c)).or_else(|| chats.first().cloned());
        self.tutor_open = false;
        self.tutor_large = false;
        // The popup's pane goes; its draft is kept with the chat.
        self.tutor_view = None;
        self.tutor_events = None;
        cx.emit(LearnEvent::OpenTutor { lesson, chat });
        cx.notify();
    }

    /// The lesson the learner is in: the one shown, or the one an
    /// explainer, a test or a review was opened from.
    pub fn current_lesson(&self) -> Option<String> {
        let of_page = |page: &Page| match page {
            Page::Lesson(path) | Page::Course(path) => Some(path.clone()),
            _ => None,
        };
        if let Some(run) = &self.test_run {
            return self.find_test(&run.test).map(|(li, _)| self.library.lessons[li].lesson.path.clone()).or_else(|| of_page(&run.from));
        }
        if let Some(run) = &self.assignment_run {
            return self
                .find_assignment(&run.path)
                .map(|(li, _)| self.library.lessons[li].lesson.path.clone())
                .or_else(|| of_page(&run.from));
        }
        if let Some(session) = &self.session {
            return session.shown.as_ref().map(|(lesson, _)| lesson.clone()).or_else(|| of_page(&session.from));
        }
        match &self.page {
            Page::Lesson(path) | Page::Course(path) => Some(path.clone()),
            Page::Explainer(path) => self.lesson_holding(path).or_else(|| self.explainer.as_ref().and_then(|e| of_page(&e.from))),
            Page::Skill(path) => self.lesson_holding(path),
            _ => None,
        }
    }

    /// The lesson whose folder holds the vault file `path`.
    pub fn lesson_holding(&self, path: &str) -> Option<String> {
        self.library
            .lessons
            .iter()
            .filter(|l| l.lesson.path.rsplit_once('/').is_some_and(|(folder, _)| path.starts_with(&format!("{folder}/"))))
            .max_by_key(|l| l.lesson.path.len())
            .map(|l| l.lesson.path.clone())
    }

    /// What the learner is looking at in Learn, in words for the tutor.
    pub fn learn_focus(&self) -> Option<String> {
        let link = |path: &str, title: &str| format!("[[{}|{title}]]", path.trim_end_matches(".md"));
        if let Some((_, _, test)) = self.test_now() {
            let run = self.test_run.as_ref()?;
            let state = if run.results {
                "its results".to_owned()
            } else if run.grades.is_some() {
                "it, finished".to_owned()
            } else {
                format!("question {} of {}", run.index + 1, test.questions.len())
            };
            return Some(format!(
                "taking the {} {} ({state}); never give away its answers while it is being taken",
                test.kind.label().to_lowercase(),
                link(&test.path, &test.title)
            ));
        }
        if let Some((li, _, a)) = self.assignment_now() {
            let run = self.assignment_run.as_ref()?;
            let part = a.part(run.part).map(|p| format!("part {} ({})", p.number, p.title)).unwrap_or_default();
            let _ = li;
            return Some(format!(
                "the assignment {} ({}; {part}){}",
                link(&a.path, &a.heading),
                a.status.label().to_lowercase(),
                if a.help == learn::assignment::HelpMode::HintsOnly { "; hints only: never a worked solution" } else { "" }
            ));
        }
        if let (Some(session), Some((li, ai))) = (&self.session, self.current()) {
            let atom = &self.library.lessons[li].atoms[ai];
            return Some(format!(
                "reviewing memories: {} ({})",
                link(&atom.path, &atom.title),
                if session.revealed { "its answer shown" } else { "recalling it, the answer not shown yet" }
            ));
        }
        match &self.page {
            Page::Explainer(path) => {
                let state = self.explainer.as_ref()?;
                let title =
                    state.loaded.as_ref().map(|l| l.doc.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| state.default_skill());
                Some(format!("the explainer {}", link(path, &title)))
            }
            Page::Lesson(_) => {
                let li = self.lesson_index()?;
                let data = &self.library.lessons[li];
                match self.selected.as_ref() {
                    Some(path) => {
                        let title = data
                            .atoms
                            .iter()
                            .find(|a| &a.path == path)
                            .map(|a| a.title.clone())
                            .or_else(|| data.tests.iter().find(|t| &t.path == path).map(|t| t.title.clone()))
                            .or_else(|| data.assignments.iter().find(|a| &a.path == path).map(|a| a.heading.clone()))?;
                        Some(format!("the lesson's graph, with {} selected", link(path, &title)))
                    }
                    None => Some("the lesson's graph".to_owned()),
                }
            }
            Page::Course(_) => Some(format!(
                "the lesson's course page, {} tab (its units, assignments, grades, skills and your changes)",
                super::course_page::TABS[self.course_tab.min(super::course_page::TABS.len() - 1)].to_lowercase()
            )),
            Page::Skill(path) => {
                let (li, ai) = self.find_atom(path)?;
                let atom = &self.library.lessons[li].atoms[ai];
                let item = self
                    .study
                    .as_ref()
                    .and_then(|s| atom.content.get(s.item))
                    .map(|c| format!(", at its study item {}", c.label()))
                    .unwrap_or_default();
                Some(format!("the skill {}'s page (its estimate, study items, check and evidence){item}", link(path, &atom.title)))
            }
            _ => None,
        }
    }

    /// The lesson context each message from the popup carries.
    pub fn tutor_context(&self) -> Option<String> {
        let lesson = self.current_lesson()?;
        super::agents::lesson_context(&self.library, &lesson, &self.scheduler, self.learn_focus().as_deref())
    }

    /// Add to Tutor: `records` go to a Tutor pane beside Learn: the chat it
    /// shows if it's on screen, else a new chat with the lesson's tutor.
    pub fn add_to_tutor(&mut self, lesson: Option<String>, records: Vec<chat_model::ContextRecord>, cx: &mut Context<Self>) {
        let Some(lesson) = lesson.or_else(|| self.current_lesson()) else {
            self.notice = Some(("This isn't part of a lesson, so it has no tutor.".into(), true));
            cx.notify();
            return;
        };
        if records.is_empty() {
            return;
        }
        // The popup closes: the conversation goes on in the Tutor pane.
        self.tutor_open = false;
        self.tutor_large = false;
        cx.emit(LearnEvent::AddToTutor { lesson, records });
        cx.notify();
    }

    /// The explainer's selection, as a quote chip naming the explainer and its section.
    pub fn add_explainer_selection_to_tutor(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let Some(selected) = state.selection.borrow().selected() else { return };
        let path = state.path.clone();
        let title = state.loaded.as_ref().map(|l| l.doc.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| state.default_skill());
        let lesson = self.lesson_holding(&path).or_else(|| self.current_lesson());
        let named = lesson
            .as_ref()
            .and_then(|l| self.library.lesson_at(l))
            .map(|li| self.library.lessons[li].lesson.title.clone())
            .unwrap_or_default();
        let record = super::agents::explainer_record(&path, &title, lesson.as_deref().map(|l| (l, named.as_str())), &selected);
        // Added: the selection (and its toolbar) goes, as the browser's does.
        if let Some(state) = self.explainer.as_ref() {
            state.selection.borrow_mut().clear();
        }
        self.add_to_tutor(lesson, record.into_iter().collect(), cx);
    }

    /// Ask the tutor about an atom (its card, or the review showing it).
    pub fn ask_tutor_about(&mut self, atom: &str, from: &str, revealed: bool, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.find_atom(atom) else { return };
        let data = &self.library.lessons[li];
        let record = super::agents::atom_record(&data.atoms[ai], &data.lesson, from, revealed);
        let lesson = data.lesson.path.clone();
        self.add_to_tutor(Some(lesson), record.into_iter().collect(), cx);
    }

    /// Verification runs: the tutor popup's chat pane.
    pub fn tutor_chat_for_test(&self) -> Option<Entity<crate::chat::ChatPane>> {
        self.tutor_view.as_ref().map(|(_, view)| view.clone())
    }

    /// Verification runs: whether the tutor popup is open, and the chat it shows.
    pub fn tutor_for_test(&self) -> (bool, Option<String>) {
        (self.tutor_open, self.tutor_view.as_ref().and(self.popup_chat.clone()))
    }

    /// Verification runs: where the selected node's card was last placed
    /// (its top left, in the lesson page's coordinates).
    pub fn card_at_for_test(&self) -> Option<(f32, f32)> {
        self.card_at.get()
    }

    /// Verification runs: whether the lesson list shows, whether the unit
    /// popup is open, and the course page's tab.
    pub fn chrome_for_test(&self) -> (bool, bool, usize) {
        (self.list_shown(), self.progress_open, self.course_tab)
    }

    /// Whether the lesson list shows: never while a lesson is open.
    pub(super) fn list_shown(&self) -> bool {
        !matches!(self.page, Page::Lesson(_) | Page::Explainer(_) | Page::Skill(_))
            && self.assignment_run.is_none()
            && (self.width.get() >= DOCK_WIDTH || self.list_open)
    }

    pub fn open_note(&mut self, path: &str, cx: &mut Context<Self>) {
        // A moon of cards on the map: the Cards tab, filtered to them.
        if let Some((li, key)) = self.group_of_path(path) {
            self.open_group(li, key, cx);
            return;
        }
        // A deck card's path names its heading: open its deck.
        cx.emit(LearnEvent::OpenNote(learn::deck::note_of(path).to_owned()));
    }

    /// New lesson: the goal form, focused.
    pub fn start_new_lesson(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.is_none() {
            let goal = cx.new(|cx| {
                ui::TextareaState::new(window, cx)
                    .auto_grow(4, 12)
                    .placeholder("What do you want to learn, and why? Say what you already know, too.")
            });
            // Typing in either number redraws the form, for its summary.
            let pane = cx.entity().downgrade();
            let redraw = move |_: String, _: &mut Window, cx: &mut App| {
                let _ = pane.update(cx, |_, cx| cx.notify());
            };
            let daily = cx.new(|cx| ui::TextInput::new("Not sure", "30", window, cx, redraw.clone()));
            let length = cx.new(|cx| ui::TextInput::new("No end", "", window, cx, redraw));
            self.draft = Some(Draft {
                goal,
                daily,
                day_unit: lesson::DayUnit::Minutes,
                length,
                length_unit: lesson::LengthUnit::Weeks,
                error: None,
                naming: false,
            });
        }
        self.page = Page::NewLesson;
        self.list_open = false;
        self.session = None;
        self.notice = None;
        if let Some(draft) = &self.draft {
            let handle = draft.goal.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    pub fn set_day_unit(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.draft {
            draft.day_unit = lesson::DayUnit::ALL[index.min(lesson::DayUnit::ALL.len() - 1)];
            cx.notify();
        }
    }

    pub fn set_length_unit(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.draft {
            draft.length_unit = lesson::LengthUnit::ALL[index.min(lesson::LengthUnit::ALL.len() - 1)];
            cx.notify();
        }
    }

    /// The draft's pace as typed: the time a day and the end, each read or
    /// its error.
    pub fn draft_pace(&self, cx: &App) -> Option<(Result<Option<u32>, String>, Result<Option<chrono::NaiveDate>, String>)> {
        let draft = self.draft.as_ref()?;
        let minutes = lesson::minutes_from(&draft.daily.read(cx).text(cx), draft.day_unit);
        let finish = lesson::finish_from(&draft.length.read(cx).text(cx), draft.length_unit, today());
        Some((minutes, finish))
    }

    /// Start lesson: the lesson's folder and note are made now.
    /// Start lesson: names the lesson first, as the Chat applet names a chat
    /// (Settings → Chat's generated titles and their instructions, the
    /// lesson's model through its CLI), since the title is also its folder;
    /// with titles off, or no usable title in time, the goal's first words.
    pub fn create_lesson(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        let Some(draft) = &mut self.draft else { return };
        if draft.naming {
            return;
        }
        let goal = draft.goal.read(cx).value().trim().to_owned();
        if goal.is_empty() {
            draft.error = Some("Say what you want to learn first.".into());
            cx.notify();
            return;
        }
        let pace = match self.draft_pace(cx) {
            Some((Ok(minutes), Ok(finish_by))) => lesson::Pace { minutes, finish_by },
            // The fields show what's wrong.
            _ => return,
        };
        let Some(draft) = &mut self.draft else { return };
        let settings = chat_store::notes::NoteSettings::read(&vault);
        if !settings.titles() {
            self.make_lesson(lesson::title_from_goal(&goal), goal, pace, cx);
            return;
        }
        draft.naming = true;
        draft.error = None;
        cx.notify();
        // Settings → Text generation's model, as chat titles use.
        let model = crate::chat::model_picker::text_model(crate::text_models::TextFeature::Text, cx);
        let prompt = chat_model::instructions::lesson_title_prompt(&goal, settings.title_instructions.as_deref());
        let task =
            cx.background_executor().spawn(async move { chat_runtime::titles::generate_title(&model, prompt, LESSON_TITLE_TIMEOUT_MS) });
        cx.spawn(async move |this, cx| {
            let generated = task.await;
            let _ = this.update(cx, |this, cx| {
                // Cancelled meanwhile: nothing to make.
                if !this.draft.as_ref().is_some_and(|d| d.naming) {
                    return;
                }
                let title = match generated {
                    Ok(title) => Some(learn::props::file_title(&title)).filter(|t| !t.is_empty()),
                    Err(error) => {
                        ::log::warn!("learn: no generated lesson title: {error}");
                        None
                    }
                };
                if let Some(title) = &title {
                    ::log::info!("learn: the new lesson is titled {title:?}");
                }
                this.make_lesson(title.unwrap_or_else(|| lesson::title_from_goal(&goal)), goal, pace, cx);
            });
        })
        .detach();
    }

    /// Makes the lesson titled `base` (a number added when its folder is taken), and starts its tutor.
    fn make_lesson(&mut self, base: String, goal: String, pace: lesson::Pace, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        if let Some(draft) = &mut self.draft {
            draft.naming = false;
        }
        // A lesson's folder is its own: a taken title gets a number.
        let mut title = base.clone();
        let mut n = 2;
        while vault.join(learn::FOLDER).join(&title).exists() {
            title = format!("{base} {n}");
            n += 1;
        }
        let (folder, _) = lesson::paths(&title);
        // No model of its own: its tutor chats start on Settings → Chat's Tutor model.
        let content = lesson::new_note(&title, &goal, pace, None, today());
        match crate::kind_notes::create(
            &vault,
            &folder,
            &title,
            &content,
            chrono::Local::now().naive_local(),
            crate::kind_notes::Taken::Refuse,
        ) {
            Ok(created) => {
                // Its tutor starts at once, and the popup opens on it.
                if let Some(parsed) = lesson::Lesson::parse(&created.path, &created.content) {
                    match super::agents::start_tutor(&vault, &parsed, cx) {
                        Ok(tutor) => {
                            let recorded = props::set(&created.content, &[("tutor", PropertyValue::Text(tutor))])
                                .and_then(|text| std::fs::write(vault.join(&created.path), text).map_err(|e| e.to_string()));
                            if let Err(error) = recorded {
                                self.notice = Some((format!("The tutor started, but the lesson couldn't record it: {error}"), true));
                            }
                            self.tutor_open = true;
                        }
                        Err(error) => self.notice = Some((error, true)),
                    }
                }
                crate::index::of(&vault).touched([created.path.clone()]);
                self.draft = None;
                self.page = Page::Lesson(created.path);
                self.selected = None;
                self.scan(cx);
            }
            Err(error) => {
                if let Some(draft) = &mut self.draft {
                    draft.error = Some(error);
                }
            }
        }
        cx.notify();
    }

    pub fn cancel_new_lesson(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.page = Page::Today;
        cx.notify();
    }

    /// Starts a review of today's queue, of one lesson or all.
    pub fn start_review(&mut self, lesson: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let only = lesson.map(|li| self.library.lessons[li].lesson.path.clone());
        let mut session = Session {
            shown: None,
            left: 0,
            only,
            one: false,
            waiting: None,
            _clock: None,
            revealed: false,
            answer: None,
            typed: String::new(),
            checked: None,
            kind: None,
            reviewed: 0,
            from: self.page.clone(),
        };
        self.pick_next(&mut session);
        self.start_session(session, window, cx);
    }

    /// Recalls one memory atom now, due or not. (Skills are measured by tests only.)
    pub fn practise(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((lesson, atom)) = self.find_atom(path) else { return };
        let a = &self.library.lessons[lesson].atoms[atom];
        if a.kind != Kind::Memory {
            return;
        }
        let shown = Some((self.library.lessons[lesson].lesson.path.clone(), a.path.clone()));
        self.start_session(
            Session {
                shown,
                left: 1,
                only: None,
                one: true,
                waiting: None,
                _clock: None,
                revealed: false,
                answer: None,
                typed: String::new(),
                checked: None,
                kind: None,
                reviewed: 0,
                from: self.page.clone(),
            },
            window,
            cx,
        );
    }

    /// Shows the memory to recall next, from what's due now; with none,
    /// waits for the next to come due.
    pub(super) fn pick_next(&self, session: &mut Session) {
        (session.shown, session.left, session.waiting) = (None, 0, None);
        (session.answer, session.checked, session.kind) = (None, None, None);
        session.typed.clear();
        if session.one {
            return;
        }
        let only = match &session.only {
            Some(path) => match self.library.lesson_at(path) {
                Some(li) => Some(li),
                None => return,
            },
            None => None,
        };
        let at = now();
        match self.library.next_memory(&self.scheduler, at, only) {
            Some(n) => {
                let data = &self.library.lessons[n.lesson];
                session.shown = Some((data.lesson.path.clone(), data.atoms[n.atom].path.clone()));
                session.left = n.left;
            }
            None => session.waiting = self.library.next_due_memory(at, only),
        }
    }

    /// Each second of a review: the wait's countdown redrawn, and the
    /// next memory shown once it's due.
    fn session_clock(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |this, cx| {
                    let Some(mut session) = this.session.take() else { return };
                    let waiting = session.shown.is_none() && session.waiting.is_some();
                    if session.waiting.is_some_and(|due| due <= now()) {
                        this.pick_next(&mut session);
                    }
                    this.session = Some(session);
                    if waiting {
                        cx.notify();
                    }
                }) else {
                    break;
                };
            }
        })
    }

    fn start_session(&mut self, session: Session, window: &mut Window, cx: &mut Context<Self>) {
        if session.shown.is_none() {
            self.notice = Some(("Nothing to review now.".into(), false));
            cx.notify();
            return;
        }
        let mut session = session;
        session._clock = Some(Self::session_clock(cx));
        self.session = Some(session);
        self.notice = None;
        self.focus(window, cx);
        cx.notify();
    }

    pub fn end_session(&mut self, cx: &mut Context<Self>) {
        self.end_card_audio();
        if let Some(session) = self.session.take() {
            self.page = session.from;
        }
        cx.notify();
    }

    /// The atom under review, if any.
    pub(super) fn current(&self) -> Option<(usize, usize)> {
        let session = self.session.as_ref()?;
        let (_, path) = session.shown.as_ref()?;
        self.find_atom(path)
    }

    pub fn reveal(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.revealed = true;
            cx.notify();
        }
    }

    /// Rates the atom under review and moves to the next.
    pub fn rate(&mut self, rating: Rating, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.current() else { return };
        if let Err(error) = self.record(li, ai, rating, Source::Recall, cx) {
            self.notice = Some((error, true));
        }
        if let Some(mut session) = self.session.take() {
            session.reviewed += 1;
            session.revealed = false;
            self.pick_next(&mut session);
            self.session = Some(session);
        }
        cx.notify();
    }

    /// "I already know this", on a new or started atom: an Easy review, so a lesson can start
    /// further along (its prerequisites seeded as known).
    pub fn mark_known(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.find_atom(path) else { return };
        if let Err(error) = self.record(li, ai, Rating::Easy, Source::Known, cx) {
            self.notice = Some((error, true));
        }
        cx.notify();
    }

    /// Writes a review into the atom's note and the lesson's log, and into
    /// the library at once (the scan that follows the write agrees).
    fn record(&mut self, li: usize, ai: usize, rating: Rating, source: Source, cx: &mut Context<Self>) -> Result<(), String> {
        let vault = self.vault.clone().ok_or("No vault is open.")?;
        let at = now();
        let data = &self.library.lessons[li];
        let atom: &Atom = &data.atoms[ai];
        let first = atom.memory.is_new();
        let memory = self.scheduler.review(&atom.memory, rating, at)?;
        let next = memory.due.map(|due| short_interval(due - at)).unwrap_or_default();
        let atom_path = atom.path.clone();
        let local = chrono::Local::now().naive_local();
        // A card's first review after its first look isn't new: the look was.
        let looked = atom.card.as_ref().is_some_and(|c| c.seen.is_some());
        let first = first && !looked;
        // How it went: a memory's recall (`LessonData::mastery`). A skill
        // marked known is `skipped`, which adds no evidence to its measure.
        let skill_known = matches!(source, Source::Known) && atom.kind == learn::atom::Kind::Skill;
        let (line, score, evidence) = match source {
            Source::Recall => {
                (log::line(local, &atom.title, rating, first, &next), if rating == Rating::Again { 0. } else { 1. }, atom.evidence)
            }
            Source::Known => (log::line(local, &atom.title, rating, first, &next), 1., atom.evidence),
        };
        // A deck card's review goes to its deck's schedule note; an atom
        // with a note of its own keeps it in its properties.
        let (atom_path, text) = match &atom.card {
            Some(card) => {
                let path = learn::deck::schedule_path(&card.deck);
                let existing = std::fs::read_to_string(vault.join(&path)).ok();
                let deck = card.deck.rsplit('/').next().unwrap_or(&card.deck).trim_end_matches(".md");
                let entry = learn::deck::Entry { memory, score: Some(score), seen: card.seen, suspended: card.suspended };
                let text = learn::deck::with_entry(existing.as_deref(), deck, &card.id, &card.review, &entry);
                (path, text)
            }
            None => {
                let text = std::fs::read_to_string(vault.join(&atom_path)).map_err(|e| format!("Couldn't read {atom_path}: {e}"))?;
                let text = props::set(&text, &atom::memory_properties(&memory))?;
                let text = if skill_known {
                    props::set(&text, &atom::skip_properties(at))?
                } else {
                    props::set(&text, &atom::result_properties(score, evidence))?
                };
                (atom_path, text)
            }
        };
        let data = &mut self.library.lessons[li];
        data.atoms[ai].memory = memory;
        if skill_known {
            data.atoms[ai].skipped = Some(at);
        } else {
            data.atoms[ai].last_score = Some(score);
            data.atoms[ai].evidence = evidence;
        }
        data.append_log(local, &line);
        if first {
            data.done_today.0 += 1;
        } else {
            data.done_today.1 += 1;
        }
        let log = (data.log_path(), data.log.clone().unwrap_or_default());
        // A skill set aside as known teaches the cards on its pages at once.
        if skill_known {
            self.library.refresh_taught();
        }
        self.save(vec![(atom_path, text), log], cx);
        Ok(())
    }

    /// Which cards are taught, from the explainers' reading records (each
    /// card's section read past) and the content marked done.
    pub(super) fn refresh_card_places(&mut self) {
        let Some(vault) = self.vault.clone() else { return };
        let records = &self.reading_records;
        self.library.set_explainer_progress(
            |page| records.get(page).map(|r| (r.furthest, r.read)),
            |page| std::fs::read_to_string(vault.join(page)).ok(),
        );
    }

    /// Writes notes, in order, and tells the vault index. Learn reads a
    /// note, changes it and writes it back; each write merges with what
    /// changed since the read, by the text CRDT's rule
    /// (`crate::text_files::write_merged`): a note open in the app takes it
    /// into its draft, merged with edits typed meanwhile, and saves it as
    /// typing is saved; any other is written off the UI thread, merged with
    /// a change made on disk since. Those writes land one after another, in
    /// the order they were made: two saves of one note racing each merged
    /// against a stale read and spliced two versions together (November 2,
    /// 2026, a placement's answers with its finish).
    pub(super) fn save(&self, files: Vec<(String, String)>, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        let mut closed = Vec::new();
        for (path, text) in files {
            let base = self.bases.borrow_mut().remove(&path);
            let absolute = vault.join(&path);
            if crate::text_files::TextFile::find(&absolute, cx).is_some() {
                if let Err(error) = crate::text_files::write_merged(&absolute, base.as_deref(), &text, cx) {
                    self.notice_later(format!("Couldn't save {path}: {error}"), cx);
                }
            } else {
                closed.push((path, base, text));
            }
        }
        use futures::FutureExt as _;
        let previous = self.saving.borrow_mut().take();
        let task = cx
            .background_executor()
            .spawn(async move {
                if let Some(previous) = previous {
                    let _ = previous.await;
                }
                let mut written = Vec::new();
                for (path, base, text) in closed {
                    crate::text_files::write_file_merged(&vault.join(&path), base.as_deref(), &text)
                        .map_err(|e| format!("Couldn't save {path}: {e}"))?;
                    written.push(path);
                }
                crate::index::of(&vault).touched(written);
                Ok::<_, String>(())
            })
            .shared();
        *self.saving.borrow_mut() = Some(task.clone());
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.notice = Some((error, true));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Reads a note in the vault (the library holds parsed notes, not
    /// their text), remembering what it read for [`Self::save`]'s merge.
    pub(super) fn read_note(&self, path: &str) -> Result<String, String> {
        let vault = self.vault.as_ref().ok_or("No vault is open.")?;
        let text = std::fs::read_to_string(vault.join(path)).map_err(|e| format!("Couldn't read {path}: {e}"))?;
        self.bases.borrow_mut().insert(path.to_owned(), text.clone());
        Ok(text)
    }

    /// A save problem found while `&self` is borrowed: shown next frame.
    fn notice_later(&self, error: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                this.notice = Some((error, true));
                cx.notify();
            });
        })
        .detach();
    }

    /// Read explainer: the skill's page drawn in Learn when it's in the
    /// explainer format, else its HTML in the app's browser.
    pub fn open_explainer(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some((li, ai)) = self.find_atom(path) else { return };
        match self.library.lessons[li].explainer_of(ai) {
            Some(page) if self.vault.as_ref().is_some_and(|v| !v.join(&page).exists()) => {
                self.notice = Some((format!("The explainer {page} isn't in the vault."), true));
                cx.notify();
            }
            Some(page) => {
                if self
                    .vault
                    .as_ref()
                    .is_some_and(|vault| std::fs::read_to_string(vault.join(&page)).is_ok_and(|html| learn::explainer::uses_format(&html)))
                {
                    self.open_native_explainer(&page, cx);
                } else {
                    cx.emit(LearnEvent::OpenFile(page))
                }
            }
            None => {
                self.notice = Some(("This skill has no explainer yet.".into(), true));
                cx.notify();
            }
        }
    }

    /// A link to a lesson, atom or test (from a chat, a note or an explainer):
    /// the lesson's page, the atom selected on it, or the test to take (its
    /// results once taken).
    /// A Learn note's own page, once the library is read: a skill's page
    /// (its estimate and evidence), else as [`Self::open_learn_note`]
    /// shows it. A new Learn tab opens a page this way.
    pub fn open_learn_page(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.loaded {
            let path = path.to_owned();
            cx.spawn_in(window, async move |this, cx| {
                for _ in 0..200 {
                    cx.background_executor().timer(std::time::Duration::from_millis(25)).await;
                    if this.update(cx, |this, _| this.loaded).unwrap_or(true) {
                        break;
                    }
                }
                let _ = this.update_in(cx, |this, window, cx| this.open_learn_page(&path, window, cx));
            })
            .detach();
            return;
        }
        match self.find_atom(path) {
            Some((li, ai)) if self.library.lessons[li].atoms[ai].kind == learn::atom::Kind::Skill => self.open_skill(path, window, cx),
            _ => self.open_learn_note(path, window, cx),
        }
    }

    pub fn open_learn_note(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.loaded {
            let path = path.to_owned();
            cx.spawn_in(window, async move |this, cx| {
                for _ in 0..200 {
                    cx.background_executor().timer(std::time::Duration::from_millis(25)).await;
                    if this.update(cx, |this, _| this.loaded).unwrap_or(true) {
                        break;
                    }
                }
                let _ = this.update_in(cx, |this, window, cx| this.open_learn_note(&path, window, cx));
            })
            .detach();
            return;
        }
        if self.find_test(path).is_some() {
            self.start_test(path, window, cx);
            return;
        }
        if self.find_assignment(path).is_some() {
            self.open_assignment(path, window, cx);
            return;
        }
        let lesson = if let Some((li, _)) = self.find_atom(path) {
            self.selected = Some(path.to_owned());
            // The atom's card shows beside the graph, which the popups cover.
            self.tutor_open = false;
            self.progress_open = false;
            self.library.lessons[li].lesson.path.clone()
        } else if self.library.lesson_at(path).is_some() {
            path.to_owned()
        } else {
            self.notice = Some((format!("{} isn't in Learn's lessons.", path.trim_end_matches(".md")), true));
            cx.notify();
            return;
        };
        self.session = None;
        self.test_run = None;
        self.assignment_run = None;
        self.page = Page::Lesson(lesson);
        cx.notify();
    }

    /// An explainer's quiz link: the skill's waiting quiz, or else the skill
    /// on its lesson's page with why there's no quiz. `page` (the explainer's
    /// vault path) picks the lesson when skills share a name.
    pub fn open_skill_quiz(&mut self, skill: &str, page: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.loaded {
            // A Learn pane just opened: once its first scan is in.
            let (skill, page) = (skill.to_owned(), page.to_owned());
            cx.spawn_in(window, async move |this, cx| {
                for _ in 0..200 {
                    cx.background_executor().timer(std::time::Duration::from_millis(25)).await;
                    if this.update(cx, |this, _| this.loaded).unwrap_or(true) {
                        break;
                    }
                }
                let _ = this.update_in(cx, |this, window, cx| this.open_skill_quiz(&skill, &page, window, cx));
            })
            .detach();
            return;
        }
        let in_lesson = |l: &learn::library::LessonData| {
            l.lesson.path.rsplit_once('/').is_some_and(|(folder, _)| page.starts_with(&format!("{folder}/")))
        };
        let lessons: Vec<usize> = (0..self.library.lessons.len())
            .filter(|&li| in_lesson(&self.library.lessons[li]))
            .chain(0..self.library.lessons.len())
            .collect();
        let found = lessons
            .into_iter()
            .find_map(|li| self.library.lessons[li].atoms.iter().position(|a| learn::props::same_name(&a.title, skill)).map(|ai| (li, ai)));
        let Some((li, ai)) = found else {
            self.notice = Some((format!("No skill named {skill} in Learn."), true));
            cx.notify();
            return;
        };
        let data = &self.library.lessons[li];
        if let Some(test) = data.open_test_of(ai) {
            let test = data.tests[test].path.clone();
            self.start_test(&test, window, cx);
            return;
        }
        let (lesson, atom, title) = (data.lesson.path.clone(), data.atoms[ai].path.clone(), data.atoms[ai].title.clone());
        self.session = None;
        self.test_run = None;
        self.page = Page::Lesson(lesson);
        self.selected = Some(atom);
        self.notice =
            Some((format!("No quiz is waiting for {title} yet: the lesson's tutor writes one once its explainer has been read."), false));
        cx.notify();
    }

    /// Verification runs: the page, the lessons' titles, the queue's length,
    /// and the review under way (its atom's title and whether it is revealed).
    /// The message under the page's header (for the checks).
    pub fn notice_for_test(&self) -> Option<String> {
        self.notice.as_ref().map(|(text, _)| text.clone())
    }

    pub fn shown_for_test(&self) -> (Page, Vec<String>, usize, Option<(String, bool)>) {
        let titles = self.library.lessons.iter().map(|l| l.lesson.title.clone()).collect();
        let queue = self.library.queue(&self.scheduler, now(), None).len();
        let review = self
            .current()
            .map(|(li, ai)| (self.library.lessons[li].atoms[ai].title.clone(), self.session.as_ref().is_some_and(|s| s.revealed)));
        (self.page.clone(), titles, queue, review)
    }

    pub fn library_for_test(&self) -> &Library {
        &self.library
    }
}
