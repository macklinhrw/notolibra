//! The book's thread: owns the [`Book`], takes [`Command`]s from the reader
//! and answers with [`Event`]s. Between commands it renders the spreads on
//! either side of the current one, so a page turn shows a finished picture
//! at once; a command arriving meanwhile is handled first.

use crate::book::{Book, Place, SpreadInfo, Target, place_rects};
use crate::chapter::{Layout, Rect};
use crate::net::BookFiles;
use crate::paint::PageImage;
use blitz_dom::NodeId;
use epub::package::{Package, TocItem};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Instant;

/// Pointer input over a column, in CSS pixels from the column's top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Down,
    Drag,
    Up,
    DoubleClick,
}

pub enum Command {
    /// Open the book at `position` (a CFI or href), else at its start.
    Open {
        position: Option<String>,
        layout: Layout,
        columns: usize,
    },
    /// New dimensions or styles. The spread shown after holds `keep` (a
    /// CFI the reader wants to stay in view, such as the highlight just
    /// made or opened), else the current spread's start.
    SetLayout {
        layout: Layout,
        columns: usize,
        keep: Option<String>,
    },
    /// A page turn, numbered by the reader (`Spread::turn` answers it).
    Turn(bool, u64),
    /// The reader showed a spread it already had.
    Shown(Place),
    /// The reader let these spreads go (they are no longer held there).
    Dropped(Vec<Place>),
    GoTo(Target),
    Chapter(bool),
    Highlights(Vec<String>),
    Pointer {
        kind: Pointer,
        column: usize,
        x: f32,
        y: f32,
    },
    /// A plain click: follows a link under it, if any.
    Click {
        column: usize,
        x: f32,
        y: f32,
    },
    ClearSelection,
    /// Sentences to read aloud (`Event::Speech` answers with `request`):
    /// from a CFI, else section `section`'s start, else the current page.
    Speech {
        request: u64,
        from: Option<String>,
        section: Option<usize>,
    },
    /// The sentence being read (a range CFI), drawn under the text; the
    /// reader turns to it when it begins elsewhere. None when reading stops.
    Speaking(Option<String>),
    /// Find `query` in the book (`Event::Found` answers with `request`,
    /// section by section from `from`, wrapping round; a newer find or an
    /// empty query stops the last one).
    Find {
        request: u64,
        query: String,
        from: usize,
    },
    /// Pages as pictures only (the reader couldn't match a text face).
    PicturesOnly,
    Close,
}

#[derive(Clone, Debug)]
pub struct Opened {
    pub title: String,
    pub author: String,
    pub toc: Vec<TocItem>,
    pub fixed: bool,
    pub sections: usize,
    /// Milliseconds from the command to the book's package being read.
    pub open_ms: f64,
}

/// A finished spread.
#[derive(Clone, Debug)]
pub struct Spread {
    pub place: Place,
    /// Layout generation: spreads from an older one are stale.
    pub generation: u64,
    /// Each column's picture (none when it would be empty) and text.
    pub pages: Vec<Option<Arc<PageImage>>>,
    pub text: Vec<Vec<crate::text::TextRun>>,
    /// Where a fixed-layout book's pages are shown, per column (empty
    /// for a reflowable book). Column positions are in page pixels then:
    /// divide by the page's scale.
    pub fixed: Vec<crate::book::FixedPage>,
    /// The section reads right to left: the spread's first page is on the
    /// right (the paginator's `dir`).
    pub rtl: bool,
    pub info: SpreadInfo,
    /// Drawn highlights: CFI and rectangles per column.
    pub highlights: Vec<(String, Vec<(usize, Rect)>)>,
    /// Links: column, rectangle, href.
    pub links: Vec<(usize, Rect, String)>,
    pub previous: Option<Place>,
    pub next: Option<Place>,
    pub chapter_back: bool,
    pub chapter_forward: bool,
    /// Milliseconds spent laying out and rendering it.
    pub render_ms: f64,
    /// The last turn the worker had taken when it made this spread (the
    /// reader waits for its own turns to be answered).
    pub turn: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub cfi: String,
    pub text: String,
    pub chapter: String,
    /// Rectangles per column.
    pub rects: Vec<(usize, Rect)>,
    /// The pointer is still down.
    pub dragging: bool,
}

pub enum Event {
    Opened(Opened),
    Failed(String),
    /// The spread to show now.
    Current(Box<Spread>),
    /// A neighbouring spread, for the next turn.
    Neighbor(Box<Spread>),
    Selection(Option<Selection>),
    /// New highlight rectangles for a spread already sent.
    Highlights {
        place: Place,
        generation: u64,
        highlights: Vec<(String, Vec<(usize, Rect)>)>,
    },
    /// An external link was clicked.
    External(String),
    /// Something the reader shows differently from a browser (once each).
    Warning(String),
    /// Sentences to read aloud: section `section`'s, to its end; `next` is
    /// the following section in reading order, if any.
    Speech {
        request: u64,
        section: usize,
        sentences: Vec<crate::speech::Spoken>,
        next: Option<usize>,
    },
    /// Find's matches in section `section` (range CFIs and their spreads,
    /// in reading order); `done` after the last section.
    Found {
        request: u64,
        section: usize,
        hits: Vec<(String, Place)>,
        done: bool,
    },
}

/// A running book thread.
pub struct Worker {
    commands: Sender<Command>,
}

impl Worker {
    /// Starts the thread. `open` reads the package (off the caller's
    /// thread); `events` receives every answer.
    pub fn spawn(
        open: impl FnOnce() -> Result<(Package, Arc<dyn BookFiles>, Vec<u64>), String> + Send + 'static,
        events: impl Fn(Event) + Send + 'static,
    ) -> Worker {
        let (commands, receiver) = channel();
        std::thread::Builder::new().name("epub-book".into()).spawn(move || run(open, receiver, events)).expect("book thread");
        Worker { commands }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Close);
    }
}

/// Spreads whose details the worker keeps (positions, rectangles).
const CACHED: usize = 10;

struct State {
    book: Book,
    current: Place,
    generation: u64,
    highlights: Vec<String>,
    selection: Option<(usize, (NodeId, usize), (NodeId, usize))>,
    cache: Vec<Spread>,
    /// The spreads the reader holds, ready to show: everything sent
    /// since, less what it reported dropped.
    held: Vec<Place>,
    /// The way the reader last turned (prefetching goes that way first).
    forward: bool,
    /// The reader's last turn taken.
    last_turn: u64,
    warned: Vec<&'static str>,
    toc_href: Option<String>,
    current_cfi: String,
    /// The sentence being read aloud.
    spoken: Option<String>,
    /// A find under way: its request, query and the sections left, one
    /// searched each time the worker is idle, so turns never wait on it.
    finding: Option<(u64, String, std::collections::VecDeque<usize>)>,
}

impl State {
    /// The ranges drawn under the text: highlights, and the sentence being
    /// read (its CFI is the key the reader knows it by).
    fn marked(&self) -> Vec<String> {
        let mut out = self.highlights.clone();
        out.extend(self.spoken.clone());
        out
    }

    fn redraw_marks(&mut self, events: &impl Fn(Event)) {
        let generation = self.generation;
        let marked = self.marked();
        for index in 0..self.cache.len() {
            let place = self.cache[index].place;
            if self.cache[index].generation == generation {
                let highlights = self.book.range_rects(place, &marked);
                self.cache[index].highlights = highlights;
            }
        }
        for spread in self.cache.iter().filter(|s| s.generation == generation) {
            events(Event::Highlights { place: spread.place, generation, highlights: spread.highlights.clone() });
        }
    }
}

fn run(
    open: impl FnOnce() -> Result<(Package, Arc<dyn BookFiles>, Vec<u64>), String>,
    commands: Receiver<Command>,
    events: impl Fn(Event),
) {
    let started = Instant::now();
    let Ok(first) = commands.recv() else { return };
    let Command::Open { position, layout, columns } = first else { return };
    let (package, files, sizes) = match open() {
        Ok(parts) => parts,
        Err(error) => {
            events(Event::Failed(error));
            return;
        }
    };
    events(Event::Opened(Opened {
        title: package.title.clone(),
        author: package.author.clone(),
        toc: package.toc.clone(),
        fixed: package.fixed_layout,
        sections: package.sections.len(),
        open_ms: started.elapsed().as_secs_f64() * 1e3,
    }));
    let mut book = Book::new(package, files, sizes, layout, columns);
    let current = position.as_deref().and_then(|position| book.resolve(&Target::parse(position))).unwrap_or_else(|| book.start());
    let mut state = State {
        book,
        current,
        generation: 1,
        highlights: Vec::new(),
        selection: None,
        cache: Vec::new(),
        held: Vec::new(),
        forward: true,
        last_turn: 0,
        warned: Vec::new(),
        toc_href: None,
        current_cfi: String::new(),
        spoken: None,
        finding: None,
    };
    state.show(&events);
    // A command read while coalescing turns, handled next.
    let mut deferred: Option<Command> = None;
    loop {
        // Prefetch while idle; a command ends it.
        let command = match deferred.take().map(Ok).unwrap_or_else(|| commands.try_recv()) {
            Ok(command) => command,
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {
                if state.find_step(&events) || state.prefetch(&events) {
                    continue;
                }
                match commands.recv() {
                    Ok(command) => command,
                    Err(_) => return,
                }
            }
        };
        match command {
            Command::Close => return,
            Command::Open { .. } => {}
            Command::SetLayout { layout, columns, keep } => {
                // Keep the passage: what the reader asked for, else the
                // current spread's start.
                let anchor = keep.filter(|cfi| !cfi.is_empty()).unwrap_or_else(|| state.current_cfi.clone());
                state.book.set_layout(layout, columns);
                state.generation += 1;
                state.cache.clear();
                state.held.clear();
                state.selection = None;
                if let Some(place) =
                    (!anchor.is_empty()).then(|| state.book.resolve(&Target::Cfi(epub::cfi::collapse_str(&anchor, false)))).flatten()
                {
                    state.current = place;
                } else {
                    let section = state.current.section;
                    let spreads = state.book.spreads(section);
                    state.current.spread = state.current.spread.min(spreads - 1);
                }
                state.show(&events);
            }
            Command::Turn(forward, id) => {
                state.last_turn = state.last_turn.max(id);
                // Turns queued behind this one (a held key) are taken
                // together: only the spread they end on is rendered.
                let mut steps: i64 = if forward { 1 } else { -1 };
                loop {
                    match commands.try_recv() {
                        Ok(Command::Turn(more, id)) => {
                            steps += if more { 1 } else { -1 };
                            state.last_turn = state.last_turn.max(id);
                        }
                        Ok(other) => {
                            deferred = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                let mut place = state.current;
                for _ in 0..steps.unsigned_abs() {
                    match if steps > 0 { state.book.next(place) } else { state.book.previous(place) } {
                        Some(next) => place = next,
                        None => break,
                    }
                }
                if steps != 0 {
                    state.forward = steps > 0;
                }
                // Shown even when it didn't move (the end of the book, turns
                // that cancel out): the reader waits for an answer.
                if place != state.current {
                    state.selection = None;
                }
                state.current = place;
                state.show(&events);
            }
            Command::Shown(place) => {
                if let Some(spread) = state.cache.iter().find(|s| s.place == state.current && s.generation == state.generation) {
                    if spread.next == Some(place) {
                        state.forward = true;
                    } else if spread.previous == Some(place) {
                        state.forward = false;
                    }
                }
                state.current = place;
                state.selection = None;
                // Positions and neighbours follow; the picture is up already.
                if let Some(spread) = state.cache.iter().find(|s| s.place == place && s.generation == state.generation) {
                    state.toc_href = spread.info.toc_href.clone();
                    state.current_cfi = spread.info.cfi.clone();
                }
            }
            Command::Dropped(places) => {
                state.held.retain(|p| !places.contains(p));
            }
            Command::GoTo(target) => {
                if let Some(place) = state.book.resolve(&target) {
                    state.current = place;
                    state.selection = None;
                    state.show(&events);
                }
            }
            Command::Chapter(forward) => {
                let before = state.current_cfi.clone();
                let targets = state.book.chapter_targets(state.toc_href.as_deref(), state.current.section, forward);
                for target in targets {
                    let Some(place) = state.book.resolve(&target) else { continue };
                    let info = state.book.info(place);
                    // A heading and its first child can share a page.
                    if info.cfi != before {
                        state.current = place;
                        state.selection = None;
                        state.show(&events);
                        break;
                    }
                }
            }
            Command::Highlights(list) => {
                state.highlights = list;
                state.redraw_marks(&events);
            }
            Command::Speech { request, from, section } => {
                let from = from
                    .or_else(|| section.is_none().then(|| epub::cfi::collapse_str(&state.current_cfi, false)).filter(|c| !c.is_empty()));
                let section = match (&from, section) {
                    (Some(cfi), _) => state
                        .book
                        .package
                        .resolve_cfi(cfi)
                        .and_then(|(spine, _)| state.book.section_of(spine))
                        .unwrap_or(state.current.section),
                    (None, Some(section)) => section,
                    (None, None) => state.current.section,
                };
                let sentences = state.book.speech(section, from.as_deref());
                let next = (section + 1..state.book.section_count()).find(|&s| state.book.is_linear(s));
                events(Event::Speech { request, section, sentences, next });
            }
            Command::Find { request, query, from } => {
                let count = state.book.section_count();
                state.finding =
                    (!query.is_empty() && count > 0).then(|| (request, query, (0..count).map(|i| (from + i) % count).collect()));
            }
            Command::Speaking(spoken) => {
                state.spoken = spoken;
                // Follow the reading: its page, when it begins on another.
                if let Some(cfi) = state.spoken.clone()
                    && let Some(place) = state.book.resolve(&Target::Cfi(epub::cfi::collapse_str(&cfi, false)))
                    && state.book.canonical(place) != state.current
                {
                    state.current = place;
                    state.selection = None;
                    state.show(&events);
                }
                state.redraw_marks(&events);
            }
            Command::Pointer { kind, column, x, y } => state.pointer(kind, column, x, y, &events),
            Command::Click { column, x, y } => {
                if let Some((section, href)) = state.link_at(column, x, y) {
                    state.follow(section, &href, &events);
                }
            }
            Command::PicturesOnly => {
                if state.book.text {
                    state.book.text = false;
                    state.generation += 1;
                    state.cache.clear();
                    state.held.clear();
                    state.show(&events);
                }
            }
            Command::ClearSelection => {
                if state.selection.take().is_some() {
                    events(Event::Selection(None));
                }
            }
        }
    }
}

impl State {
    /// A spread with its pictures. The cache keeps only what's needed to
    /// answer later (positions, rectangles), not the pictures, which go to
    /// the reader.
    fn spread(&mut self, place: Place) -> Spread {
        if let Some(index) = self.cache.iter().position(|s| s.place == place && s.generation == self.generation) {
            if !self.cache[index].pages.is_empty() {
                return self.cache[index].clone();
            }
            self.cache.remove(index);
        }
        let started = Instant::now();
        let outputs = self.book.render(place);
        let text: Vec<Vec<crate::text::TextRun>> = outputs.iter().map(|o| o.text.clone()).collect();
        let pages: Vec<Option<Arc<PageImage>>> = outputs.into_iter().map(|o| o.picture.map(Arc::new)).collect();
        let info = self.book.info(place);
        let marked = self.marked();
        let highlights = self.book.range_rects(place, &marked);
        let links = self.links(place);
        let previous = self.book.previous(place);
        let next = self.book.next(place);
        let back = !self.book.chapter_targets(info.toc_href.as_deref(), place.section, false).is_empty();
        let forward = !self.book.chapter_targets(info.toc_href.as_deref(), place.section, true).is_empty();
        let spread = Spread {
            place,
            generation: self.generation,
            pages,
            info,
            highlights,
            links,
            previous,
            next,
            chapter_back: back,
            chapter_forward: forward,
            render_ms: started.elapsed().as_secs_f64() * 1e3,
            turn: self.last_turn,
            text,
            fixed: self.book.fixed_pages(place),
            rtl: self.book.rtl(place.section),
        };
        self.cache.push(Spread { pages: Vec::new(), text: Vec::new(), ..spread.clone() });
        // What the reader holds and is about to want, and a few more.
        while self.cache.len() > CACHED {
            let current = self.current;
            if let Some(index) = self.cache.iter().position(|s| s.place != current && !self.held.contains(&s.place)) {
                self.cache.remove(index);
            } else {
                self.cache.remove(0);
            }
        }
        spread
    }

    fn show(&mut self, events: &impl Fn(Event)) {
        // One place per fixed-layout spread outside portrait mode.
        self.current = self.book.canonical(self.current);
        let spread = self.spread(self.current);
        // The reader holds it now (what it lets go, it reports: `Dropped`).
        if !self.held.contains(&spread.place) {
            self.held.push(spread.place);
        }
        for warning in self.book.warnings() {
            if !self.warned.contains(&warning) {
                self.warned.push(warning);
                events(Event::Warning(warning.to_owned()));
            }
        }
        self.toc_href = spread.info.toc_href.clone();
        self.current_cfi = spread.info.cfi.clone();
        events(Event::Current(Box::new(spread)));
    }

    /// The spreads the reader should hold ready besides the current one, in
    /// order: the next one in the direction of reading, the one behind, the
    /// one after the next, and the next chapter's first.
    fn wanted(&mut self) -> Vec<Place> {
        let current = self.current;
        let step = |book: &mut Book, place: Place, forward: bool| if forward { book.next(place) } else { book.previous(place) };
        let ahead = step(&mut self.book, current, self.forward);
        let behind = step(&mut self.book, current, !self.forward);
        let further = ahead.and_then(|place| step(&mut self.book, place, self.forward));
        let mut out: Vec<Place> = [ahead, behind, further].into_iter().flatten().collect();
        // The next chapter's start, when it isn't one of those already.
        let mut section = current.section + 1;
        while section < self.book.section_count() && !self.book.is_linear(section) {
            section += 1;
        }
        if section < self.book.section_count() && self.forward {
            let first = self.book.canonical(Place { section, spread: 0 });
            if !out.contains(&first) {
                out.push(first);
            }
        }
        out
    }

    /// Renders one missing spread the reader should hold; false when there's
    /// nothing to do.
    /// One section of a find under way: true when it searched one.
    fn find_step(&mut self, events: &impl Fn(Event)) -> bool {
        let Some((request, query, left)) = self.finding.as_mut() else { return false };
        let Some(section) = left.pop_front() else {
            self.finding = None;
            return false;
        };
        let (request, query, done) = (*request, query.clone(), left.is_empty());
        let hits = self.book.find(section, &query);
        if done {
            self.finding = None;
        }
        events(Event::Found { request, section, hits, done });
        true
    }

    fn prefetch(&mut self, events: &impl Fn(Event)) -> bool {
        if !self.cache.iter().any(|s| s.place == self.current && s.generation == self.generation) {
            return false;
        }
        for place in self.wanted() {
            if !self.held.contains(&place) {
                let spread = self.spread(place);
                self.held.push(place);
                events(Event::Neighbor(Box::new(spread)));
                return true;
            }
        }
        false
    }

    fn links(&mut self, place: Place) -> Vec<(usize, Rect, String)> {
        let mut out = Vec::new();
        for (column, (section, page)) in self.book.columns(place).into_iter().enumerate() {
            let Some(chapter) = self.book.chapter(section) else { continue };
            let mut stack = vec![chapter.doc.root_node().id];
            while let Some(id) = stack.pop() {
                let node = &chapter.doc.tree()[id];
                if let Some(element) = node.element_data()
                    && &*element.name.local == "a"
                    && let Some(href) = element.attr(blitz_dom::local_name!("href"))
                {
                    for rect in chapter.doc.node_client_rects(id) {
                        let rect = Rect { x: rect.x as f32, y: rect.y as f32, width: rect.width as f32, height: rect.height as f32 };
                        for (_, rect) in place_rects(chapter, &[page], &[rect]) {
                            out.push((column, rect, href.to_owned()));
                        }
                    }
                }
                stack.extend(node.children.iter().copied());
            }
        }
        out
    }

    /// A column point: its section and the point in the section's
    /// coordinates.
    fn section_point(&mut self, column: usize, x: f32, y: f32) -> Option<(usize, f32, f32)> {
        let (section, page) = *self.book.columns(self.current).get(column)?;
        let chapter = self.book.chapter(section)?;
        let slice = chapter.pages.get(page)?;
        Some((section, x, slice.top + y.clamp(0., slice.bottom - slice.top - 0.5)))
    }

    fn link_at(&mut self, column: usize, x: f32, y: f32) -> Option<(usize, String)> {
        let (section, x, y) = self.section_point(column, x, y)?;
        Some((section, self.book.chapter(section)?.link_at(x, y)?))
    }

    fn follow(&mut self, from: usize, href: &str, events: &impl Fn(Event)) {
        if href.starts_with('#') || !href.contains(':') {
            // In the book: relative to this section.
            let section = &self.book.package.sections[from].href;
            let base = url::Url::parse(&crate::net::book_url(section)).ok();
            let Some(url) = base.and_then(|base| base.join(href).ok()) else { return };
            let Some(path) = crate::net::book_path(&url) else { return };
            let target = match url.fragment() {
                Some(fragment) => format!("{path}#{}", crate::net::percent_decode(fragment).unwrap_or_default()),
                None => path,
            };
            if let Some(place) = self.book.resolve(&Target::Href(target)) {
                self.current = place;
                self.selection = None;
                self.show(events);
            }
        } else {
            events(Event::External(href.to_owned()));
        }
    }

    fn pointer(&mut self, kind: Pointer, column: usize, x: f32, y: f32, events: &impl Fn(Event)) {
        let Some((section, x, y)) = self.section_point(column, x, y) else { return };
        let Some(chapter) = self.book.chapter(section) else { return };
        match kind {
            Pointer::Down => {
                let position = chapter.position_at(x, y);
                let had = self.selection.is_some();
                self.selection = position.map(|p| (section, p, p));
                if had {
                    events(Event::Selection(None));
                }
            }
            Pointer::Drag => {
                let Some(position) = chapter.position_at(x, y) else { return };
                if let Some(selection) = &mut self.selection {
                    selection.2 = position;
                    self.report(true, events);
                }
            }
            Pointer::Up => {
                if self.selection.is_some_and(|(_, a, b)| a != b) {
                    self.report(false, events);
                } else {
                    self.selection = None;
                }
            }
            Pointer::DoubleClick => {
                if let Some((start, end)) = chapter.word_at(x, y) {
                    self.selection = Some((section, start, end));
                    self.report(false, events);
                }
            }
        }
    }

    fn report(&mut self, dragging: bool, events: &impl Fn(Event)) {
        let Some((section, anchor, focus)) = self.selection else { return };
        let pages = self.book.spread_pages(self.current);
        let Some(chapter) = self.book.chapter(section) else { return };
        let order = |p: (NodeId, usize)| (chapter.order.get(&p.0).copied().unwrap_or(0), p.1);
        let (start, end) = if order(anchor) <= order(focus) { (anchor, focus) } else { (focus, anchor) };
        let rects = place_rects(chapter, &pages, &chapter.range_rects(start, end));
        let text = chapter.range_text(start, end, "\n");
        if text.trim().is_empty() {
            return;
        }
        let toc = self.book.chapter_label(section, start);
        let Some(cfi) = self.book.range_cfi(section, start, end) else { return };
        events(Event::Selection(Some(Selection { cfi, text, chapter: toc, rects, dragging })));
    }
}

impl Book {
    /// The contents label at a text position (`getProgressOf(…).tocItem`).
    pub fn chapter_label(&mut self, section: usize, at: (NodeId, usize)) -> String {
        let _ = self.chapter(section);
        self.toc_label(section, epub::cfi::Boundary { node: at.0, offset: at.1 })
    }
}
