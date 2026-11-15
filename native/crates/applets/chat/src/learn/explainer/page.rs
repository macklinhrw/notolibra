//! An explainer open in Learn: its page model read off the UI thread, its
//! figures run in the engine, and what the reader changed on it (folded
//! sections opened or closed, where it's scrolled).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use gpui_kit::*;
use learn::explainer::doc::{self, Block, Doc, Inlines};

use super::engine::{self, FigureEngine, Fonts, Mounted, Ticks};
use super::live::Live;
use super::store::{self, StopWatch};
use crate::learn::pane::{LearnEvent, LearnPane, Page};

/// What a link in the page does when clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkAction {
    /// A web address, a vault file or a wiki link: opened through the
    /// workspace, resolved from the explainer's place in the vault.
    Open(String),
    /// `#id` on the page: scrolls to it.
    Ref(String),
    /// `<a download>`: saves the text of the `pre` with that id as the file.
    Download { file: String, target: String },
    /// `<a data-copy>`: copies the text of the `pre` with that id.
    Copy { target: String },
    /// A term link: opens the lesson's `Terminology.md` (hovering shows the definition).
    Term(String),
}

/// The page once read and run.
pub struct Loaded {
    pub doc: Rc<Doc>,
    /// One per program in `doc.figures`, as shown now.
    pub figures: Vec<Mounted>,
    /// The figures running, for their later frames.
    pub engine: Option<FigureEngine>,
    /// The stopwatches' keys, in document order.
    pub stopwatch_keys: Vec<String>,
    /// What the page uses that the format doesn't have, and what its scripts raised.
    pub problems: Vec<String>,
    /// How long the scripts took to run and mount.
    pub millis: f32,
}

pub struct ExplainerPage {
    /// The explainer's vault path.
    pub path: String,
    /// The page to go back to.
    pub from: Page,
    pub loaded: Option<Loaded>,
    pub error: Option<String>,
    pub scroll: ScrollHandle,
    /// Where elements with an id were last drawn (window y), and the page's top.
    pub anchors: Rc<RefCell<HashMap<String, Pixels>>>,
    pub top: Rc<Cell<Pixels>>,
    /// Where the page's content was last drawn (window coordinates).
    pub origin: Rc<Cell<Point<Pixels>>>,
    /// Figures' HTML (readouts, panels, labels) parsed, by its text.
    pub fragments: RefCell<HashMap<String, Rc<Vec<Block>>>>,
    pub inline_fragments: RefCell<HashMap<String, Rc<Inlines>>>,
    /// Sections (numbered) and figures drawn by the last render.
    pub drawn: Cell<(usize, usize)>,
    /// The figures acting: timers, animation, drags, fades, text fields.
    pub live: Live,
    /// The page's checklists as ticked (kept across runs; `f.checked` reads them).
    pub ticks: Ticks,
    /// The stopwatches, by key.
    pub stopwatches: RefCell<HashMap<String, StopWatch>>,
    /// The stopwatches' clock, while one runs.
    pub clock: Option<Task<()>>,
    /// A Copy button or copy link that just copied (its key), and when.
    pub copied: RefCell<Option<(String, std::time::Instant)>>,
    /// The lesson's terminology, once read.
    pub terms: RefCell<Option<Rc<super::terms::Terms>>>,
    /// The term link under the pointer, and where it was drawn.
    pub term_hover: RefCell<Option<(String, Bounds<Pixels>)>>,
    /// Selected text (`select`).
    pub selection: Rc<RefCell<super::select::Selection>>,
    /// The page has focus for ⌘C.
    pub focus: FocusHandle,
    /// Where the pointer is while a selection is dragged, and the scrolling
    /// that runs while it's past the page's top or bottom edge.
    pub drag_pointer: Cell<Option<Point<Pixels>>>,
    pub autoscroll: Option<Task<()>>,
    /// Find's bar, while it's open.
    pub find: Option<super::find::Find>,
    /// The reader's settings, as this render draws them.
    pub settings: Cell<super::reading::ReadingSettings>,
    /// The outline, where the page was left and how far it has been read.
    pub reader: super::reading::Reader,
    /// The page's top-level blocks as laid out (the reading settings' anchor).
    pub probes: Rc<RefCell<super::reading::Probes>>,
    /// The page's Mermaid diagrams, drawn (`diagram`).
    pub diagrams: RefCell<crate::editor::diagram::DiagramCache>,
}

impl ExplainerPage {
    /// Figure HTML as blocks.
    pub fn fragment(&self, html: &str) -> Rc<Vec<Block>> {
        if let Some(found) = self.fragments.borrow().get(html) {
            return found.clone();
        }
        let labels = self.loaded.as_ref().map(|l| &l.doc.labels);
        let blocks = Rc::new(doc::parse_fragment(html, labels.unwrap_or(&BTreeMap::new())));
        let mut cache = self.fragments.borrow_mut();
        if cache.len() > 400 {
            cache.clear();
        }
        cache.insert(html.to_owned(), blocks.clone());
        blocks
    }

    /// Figure HTML as one run of inlines (a button's label).
    pub fn inline_fragment(&self, html: &str) -> Rc<Inlines> {
        if let Some(found) = self.inline_fragments.borrow().get(html) {
            return found.clone();
        }
        let labels = self.loaded.as_ref().map(|l| &l.doc.labels);
        let inlines = Rc::new(doc::parse_inline_fragment(html, labels.unwrap_or(&BTreeMap::new())));
        let mut cache = self.inline_fragments.borrow_mut();
        if cache.len() > 400 {
            cache.clear();
        }
        cache.insert(html.to_owned(), inlines.clone());
        inlines
    }

    /// The skill a quiz link opens by default: the one the file is named for.
    pub fn default_skill(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        name.strip_suffix(".html").or_else(|| name.strip_suffix(".htm")).unwrap_or(name).to_owned()
    }
}

/// The fonts figures are drawn and measured in: the browser's `ui-monospace`
/// (SF Mono where there is one), `system-ui`, and the house serif.
pub fn figure_fonts(cx: &App) -> Fonts {
    Fonts { mono: crate::editor::theme::mono_family(cx), sans: ui::FONT.into(), serif: "Iowan Old Style".into() }
}

impl LearnPane {
    /// Read explainer, for a page in the format: drawn here, in Learn.
    pub fn open_native_explainer(&mut self, page: &str, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else { return };
        // Another explainer left: where it was is kept.
        if self.explainer.as_ref().is_some_and(|e| e.path != page) {
            self.save_reading();
        }
        let from = match &self.page {
            Page::Explainer(_) => self.explainer.as_ref().map_or(Page::Today, |e| e.from.clone()),
            other => other.clone(),
        };
        // The same page read again (its file changed: the tutor's agent
        // rewrote it): the old drawing, place and ticks stay until the new one is ready.
        let mut carried = self.explainer.take().filter(|e| e.path == page && matches!(self.page, Page::Explainer(_)));
        self.explainer = Some(ExplainerPage {
            path: page.to_owned(),
            from,
            loaded: carried.as_mut().and_then(|c| c.loaded.take()),
            error: None,
            scroll: carried.as_ref().map(|c| c.scroll.clone()).unwrap_or_default(),
            anchors: Rc::default(),
            top: Rc::default(),
            origin: Rc::default(),
            fragments: RefCell::default(),
            inline_fragments: RefCell::default(),
            drawn: Cell::new((0, 0)),
            live: Live::default(),
            ticks: carried.as_ref().map(|c| c.ticks.clone()).unwrap_or_default(),
            stopwatches: RefCell::new(carried.as_ref().map(|c| c.stopwatches.take()).unwrap_or_default()),
            clock: None,
            copied: RefCell::default(),
            terms: RefCell::default(),
            term_hover: RefCell::default(),
            selection: Rc::default(),
            drag_pointer: Cell::new(None),
            autoscroll: None,
            find: None,
            focus: cx.focus_handle(),
            settings: Cell::new(self.reading_settings),
            reader: carried.map(|c| c.reader).unwrap_or_default(),
            probes: Rc::default(),
            diagrams: RefCell::default(),
        });
        let reopened = self.explainer.as_ref().is_some_and(|e| e.loaded.is_some());
        let agent_view = self.agent_view;
        self.page = Page::Explainer(page.to_owned());
        self.reading_settings_open = false;
        // A floating outline (a narrow pane) would cover the new page.
        if self.width.get() < super::reading::OUTLINE_DOCK {
            self.outline_open = false;
        }
        self.list_open = false;
        self.tutor_open = false;
        self.progress_open = false;
        self.notice = None;
        cx.notify();
        let full = vault.join(page);
        let task = cx.background_executor().spawn(async move {
            let html = std::fs::read_to_string(&full).map_err(|e| format!("Couldn't read the explainer: {e}"))?;
            let doc = doc::parse(&html);
            let components = doc
                .uses_components
                .then(|| full.parent().map(|p| p.join(learn::explainer::COMPONENTS_FILE)))
                .flatten()
                .and_then(|p| std::fs::read_to_string(p).ok());
            let problems = learn::explainer::check_with(&html, components.as_deref());
            Ok::<_, String>((doc, components, problems))
        });
        let page = page.to_owned();
        let vault_of = self.vault.clone();
        cx.spawn(async move |this, cx| {
            let read = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = this.explainer.as_mut().filter(|e| e.path == page) else { return };
                match read {
                    Ok((doc, components, mut problems)) => {
                        // Kept ticks and stopwatches.
                        // An agent's view starts as a first reading: no kept ticks, watches or place.
                        let kept = vault_of.as_deref().filter(|_| !agent_view).map(|v| store::load(v, &page)).unwrap_or_default();
                        let mut stopwatch_keys = Vec::new();
                        {
                            let mut ticks = state.ticks.borrow_mut();
                            let mut watches = state.stopwatches.borrow_mut();
                            doc.visit(&mut |b| match b {
                                Block::Checklist { id: Some(id), items } => {
                                    let mut row = vec![false; items.len()];
                                    for i in kept
                                        .get(&format!("checklist:{id}"))
                                        .and_then(serde_json::Value::as_array)
                                        .into_iter()
                                        .flatten()
                                        .filter_map(serde_json::Value::as_u64)
                                    {
                                        if let Some(t) = row.get_mut(i as usize) {
                                            *t = true;
                                        }
                                    }
                                    ticks.insert(id.clone(), row);
                                }
                                Block::StopWatch { id, .. } => {
                                    let key = format!("stop-watch:{}", id.clone().unwrap_or_else(|| stopwatch_keys.len().to_string()));
                                    let watch = kept
                                        .get(&key)
                                        .and_then(|v| serde_json::from_value::<StopWatch>(v.clone()).ok())
                                        .unwrap_or_default();
                                    watches.insert(key.clone(), watch);
                                    stopwatch_keys.push(key);
                                }
                                _ => {}
                            });
                        }
                        let palette = super::palette::Palette::of(ui::colors(cx));
                        state.live.palette.set(Some(palette));
                        state.live.reduced_motion.set(cx.reduce_motion());
                        let run = engine::run(
                            &doc,
                            components.as_deref(),
                            state.ticks.clone(),
                            cx.text_system().clone(),
                            figure_fonts(cx),
                            &palette.host_json(),
                            cx.reduce_motion(),
                        );
                        problems.extend(run.problems);
                        for (script, mounted) in doc.figures.iter().zip(run.figures.iter()) {
                            let place =
                                script.id.as_ref().map_or_else(|| format!("figure {}", script.figure + 1), |id| format!("figure #{id}"));
                            if let Mounted::Frame(frame) = mounted {
                                problems.extend(frame.problems.iter().map(|p| format!("{place}: {p}")));
                            }
                        }
                        ::log::info!("learn: explainer {page}: {} figures run in {:.0} ms", doc.figures.len(), run.millis);
                        // Its outline, and where it was left (not when drawn again in place).
                        state.reader.outline = Some(super::reading::OutlineState::of(&doc));
                        if !reopened {
                            let kept = kept
                                .get(super::reading::KEY)
                                .and_then(|v| serde_json::from_value::<learn::explainer::reading::Progress>(v.clone()).ok())
                                .unwrap_or_default();
                            // Back where it was left, laid out there in its first frame (`reading::Hold`);
                            // a place saved before blocks were recorded goes back by its scroll.
                            match kept.block.filter(|_| kept.y > 0.) {
                                Some(block) => state.reader.anchor.set(Some(super::reading::Anchor {
                                    block,
                                    into: kept.into,
                                    until: std::time::Instant::now() + super::reading::OPEN_HOLD,
                                    last: None,
                                })),
                                None if kept.y > 0. => state.reader.restore.set(Some((kept.y, kept.max))),
                                None => {}
                            }
                            *state.reader.progress.borrow_mut() = kept;
                            state.reader.touched.set(Some(std::time::Instant::now()));
                        }
                        state.loaded = Some(Loaded {
                            doc: Rc::new(doc),
                            figures: run.figures,
                            engine: run.engine,
                            stopwatch_keys,
                            problems,
                            millis: run.millis,
                        });
                    }
                    Err(error) => state.error = Some(error),
                }
                this.schedule_figures(cx);
                this.run_stopwatch_clock(cx);
                // Opened: its first and last reading times.
                if !reopened {
                    this.save_reading();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The open explainer's file changed on disk (the explainer agent
    /// rewrote it): it is read and drawn again where it was.
    pub fn explainer_changed(&mut self, change: &vault_index::Change, cx: &mut Context<Self>) {
        let Some(path) = self.explainer.as_ref().map(|e| e.path.clone()) else { return };
        if !matches!(self.page, Page::Explainer(_)) {
            return;
        }
        let components = path.rsplit_once('/').map(|(folder, _)| format!("{folder}/{}", learn::explainer::COMPONENTS_FILE));
        let hit = |p: &String| *p == path || components.as_ref() == Some(p);
        if change.changed.iter().any(hit) || change.entries.iter().any(hit) {
            ::log::info!("learn: {path} changed on disk; drawing it again");
            self.open_native_explainer(&path, cx);
        }
    }

    /// The back arrow: the page the explainer was opened from.
    pub fn close_explainer(&mut self, cx: &mut Context<Self>) {
        self.explainer_touched(cx);
        self.save_reading();
        self.reading_settings_open = false;
        let from = self.explainer.take().map_or(Page::Today, |e| e.from);
        self.page = match from {
            Page::Lesson(path) if self.library.lesson_at(&path).is_none() => Page::Today,
            other => other,
        };
        cx.notify();
    }

    /// Open in browser: the same file in the app's browser (as before the native view).
    pub fn open_explainer_in_browser(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.explainer.as_ref().map(|e| e.path.clone()) else { return };
        if let Some(vault) = &self.vault
            && let Some(parent) = vault.join(&page).parent()
            && let Err(error) = learn::explainer::install_runtime(parent)
        {
            ::log::warn!("couldn't put the explainer runtime beside {page}: {error}");
        }
        cx.emit(LearnEvent::OpenFile(page));
    }

    /// A link in the explainer clicked.
    pub fn explainer_link(&mut self, action: &LinkAction, cx: &mut Context<Self>) {
        let Some(state) = &self.explainer else { return };
        match action {
            LinkAction::Open(target) => cx.emit(LearnEvent::OpenLink { from: state.path.clone(), target: target.clone() }),
            LinkAction::Ref(id) => {
                let (anchors, top) = (state.anchors.borrow(), state.top.get());
                if let Some(y) = anchors.get(id) {
                    let max = state.scroll.max_offset().y;
                    let offset = (*y - top - px(16.)).max(px(0.)).min(max);
                    state.scroll.set_offset(point(px(0.), -offset));
                    cx.notify();
                }
            }
            LinkAction::Download { file, target } => {
                let (file, target) = (file.clone(), target.clone());
                self.explainer_download(&file, &target, cx);
            }
            LinkAction::Copy { target } => {
                let target = target.clone();
                self.explainer_copy_pre(&target, &format!("link:{target}"), cx);
            }
            LinkAction::Term(_) => cx.emit(LearnEvent::OpenLink { from: state.path.clone(), target: super::terms::FILE.to_owned() }),
        }
    }

    /// The quiz link's card: the skill's quiz in Learn.
    pub fn explainer_quiz(&mut self, skill: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.save_reading();
        let Some(state) = self.explainer.take() else { return };
        let (skill, page) = (skill.unwrap_or_else(|| state.default_skill()), state.path.clone());
        // A test taken from here goes back to where the explainer was opened from.
        self.page = state.from;
        self.open_skill_quiz(&skill, &page, window, cx);
    }

    /// A folded section's summary clicked: open or closed, remembered for the file.
    pub fn toggle_explainer_details(&mut self, index: usize, open: bool, cx: &mut Context<Self>) {
        let Some(path) = self.explainer.as_ref().map(|e| e.path.clone()) else { return };
        self.explainer_details.entry(path).or_default().insert(index, !open);
        cx.notify();
    }

    /// Verification runs: the explainer shown, once read and run: (sections
    /// and figures in the model, sections and figures drawn, figures that
    /// stopped with their errors, problems).
    pub fn explainer_for_test(&self) -> Option<ExplainerReport> {
        let state = self.explainer.as_ref()?;
        let loaded = state.loaded.as_ref()?;
        let mut sections = 0;
        let mut figures = 0;
        loaded.doc.visit(&mut |b| match b {
            Block::Section { number: Some(_), .. } => sections += 1,
            Block::Figure(_) => figures += 1,
            _ => {}
        });
        let failed = loaded
            .doc
            .figures
            .iter()
            .zip(loaded.figures.iter())
            .filter_map(|(s, m)| {
                m.error().map(|e| {
                    (s.id.clone().unwrap_or_else(|| format!("figure {}", s.figure + 1)), e.lines().next().unwrap_or("").to_owned())
                })
            })
            .collect();
        Some(ExplainerReport {
            path: state.path.clone(),
            sections,
            figures,
            programs: loaded.doc.figures.len(),
            mounted: loaded.figures.iter().filter(|m| matches!(m, Mounted::Frame(_))).count(),
            drawn: state.drawn.get(),
            failed,
            problems: loaded.problems.clone(),
            millis: loaded.millis,
        })
    }

    /// Verification runs: every folded section opened (or all closed again).
    pub fn open_all_details_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        let Some(state) = &self.explainer else { return };
        let Some(loaded) = &state.loaded else { return };
        let mut count = 0;
        loaded.doc.visit(&mut |b| {
            if matches!(b, Block::Details { .. }) {
                count += 1;
            }
        });
        let path = state.path.clone();
        let map = self.explainer_details.entry(path).or_default();
        for i in 0..count {
            map.insert(i, open);
        }
        cx.notify();
    }

    /// Verification runs: the explainer's scroll position and how far it scrolls.
    /// (scrolled, how far it scrolls, the scrolling frame's top in the window).
    pub fn explainer_scroll_for_test(&self) -> Option<(f32, f32, f32)> {
        let state = self.explainer.as_ref()?;
        Some((f32::from(-state.scroll.offset().y), f32::from(state.scroll.max_offset().y), f32::from(state.scroll.bounds().origin.y)))
    }

    pub fn scroll_explainer_for_test(&mut self, y: f32, cx: &mut Context<Self>) {
        if let Some(state) = &self.explainer {
            state.scroll.set_offset(point(px(0.), px(-y)));
            cx.notify();
        }
    }
}

/// What a verification run reads of an open explainer.
#[derive(Clone, Debug)]
pub struct ExplainerReport {
    pub path: String,
    pub sections: usize,
    pub figures: usize,
    pub programs: usize,
    pub mounted: usize,
    pub drawn: (usize, usize),
    pub failed: Vec<(String, String)>,
    pub problems: Vec<String>,
    pub millis: f32,
}
