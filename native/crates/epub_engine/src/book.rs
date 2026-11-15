//! An open book: its package, its sections as laid-out [`Chapter`]s (loaded
//! when first needed, the far ones evicted), and everything the reader asks
//! of it in terms of spreads: pictures, positions, navigation, highlights
//! and hit tests. Runs on the book's own thread ([`crate::worker`]).

use crate::chapter::{Chapter, Layout, Rect};
use crate::dom::ChapterDom;
use crate::net::{BookFiles, BookNet};
use crate::paint::{PageImage, pool};
use blitz_dom::{FontContext, NodeId};
use epub::cfi::{self, Boundary};
use epub::package::{Package, TocItem};
use epub::progress::{SIZE_PER_LOC, SIZE_PER_TIME_UNIT, SectionProgress, TocProgress};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

/// Sections kept laid out: the current one, its neighbours and a few recent
/// ones. Each costs its DOM, styles and layout (a long chapter is a few MB).
pub const SECTION_BUDGET: usize = 5;

/// The system font collection, enumerated once per process (about 50 ms)
/// and cloned into each document; a book's own fonts register in its
/// documents' copies only.
pub fn system_fonts() -> FontContext {
    static FONTS: OnceLock<FontContext> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            use parley::fontique::{Collection, CollectionOptions, SourceCache};
            FontContext {
                source_cache: SourceCache::new_shared(),
                collection: Collection::new(CollectionOptions { shared: false, system_fonts: true }),
            }
        })
        .clone()
}

/// A spread: section and spread index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub section: usize,
    pub spread: usize,
}

/// What the reader shows about a spread (`relocate`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpreadInfo {
    /// The visible range's CFI, saved as the reading position.
    pub cfi: String,
    /// Where the spread starts and ends (`collapse(cfi)`, `collapse(cfi, true)`).
    pub start: String,
    pub end: String,
    /// Book progress at the end of the spread (`SectionProgress.getProgress`).
    pub fraction: f64,
    /// The contents entry the spread begins in.
    pub chapter: String,
    pub toc_href: Option<String>,
    /// Spread number in the section (1-based) and the section's spreads.
    pub page: usize,
    pub pages: usize,
    pub chapter_minutes: f64,
    pub book_minutes: f64,
    /// The spread's first words (`openingWords`).
    pub opening: String,
}

pub struct Book {
    pub package: Package,
    files: Arc<dyn BookFiles>,
    net: Arc<BookNet>,
    fonts: FontContext,
    pub sizes: Vec<u64>,
    progress: SectionProgress,
    toc_progress: TocProgress,
    chapters: HashMap<usize, Chapter>,
    recent: VecDeque<usize>,
    pub layout: Layout,
    pub columns: usize,
    /// Contents entries deduplicated by href, in order (engine.ts `chapters`).
    toc_chapters: Vec<TocItem>,
    faces: crate::text::Faces,
    /// Text goes to the reader as glyph runs (`crate::text`); off, pages
    /// are pictures only.
    pub text: bool,
    /// A fixed-layout book's spreads (`fixed-layout.js`).
    fixed_spreads: Vec<FixedSpread>,
}

/// A fixed-layout spread (`fixed-layout.js`, `open`): sections shown side
/// by side, or one centred.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FixedSpread {
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub center: Option<usize>,
}

/// Where a fixed-layout page is shown: its rectangle in the reading area
/// (CSS pixels) and its scale from the page's own pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FixedPage {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

/// The page size foliate falls back to when a fixed-layout section gives
/// none (`getViewport`).
const FALLBACK_PAGE: (f32, f32) = (1000., 2000.);

/// `fixed-layout.js`'s spreads: `rendition:spread none` shows one page at a
/// time; otherwise pages pair up by their `page-spread-*` properties and
/// the reading direction.
pub fn fixed_spreads(package: &Package) -> Vec<FixedSpread> {
    let count = package.sections.len();
    if package.spread.as_deref() == Some("none") {
        return (0..count).map(|i| FixedSpread { center: Some(i), ..Default::default() }).collect();
    }
    let rtl = package.dir.as_deref() == Some("rtl");
    let mut spreads = vec![FixedSpread::default()];
    for (i, section) in package.sections.iter().enumerate() {
        let last = *spreads.last().unwrap();
        let new = |spreads: &mut Vec<FixedSpread>| {
            spreads.push(FixedSpread::default());
            spreads.len() - 1
        };
        let at = spreads.len() - 1;
        match section.page_spread.as_deref() {
            Some("center") => {
                let at = if last.left.is_some() || last.right.is_some() { new(&mut spreads) } else { at };
                spreads[at].center = Some(i);
            }
            Some("left") => {
                let at = if last.center.is_some() || last.left.is_some() || (!rtl && i > 0) { new(&mut spreads) } else { at };
                spreads[at].left = Some(i);
            }
            Some("right") => {
                let at = if last.center.is_some() || last.right.is_some() || (rtl && i > 0) { new(&mut spreads) } else { at };
                spreads[at].right = Some(i);
            }
            _ if !rtl => {
                if last.center.is_some() || last.right.is_some() {
                    let at = new(&mut spreads);
                    spreads[at].left = Some(i);
                } else if last.left.is_some() || i == 0 {
                    spreads[at].right = Some(i);
                } else {
                    spreads[at].left = Some(i);
                }
            }
            _ => {
                if last.center.is_some() || last.left.is_some() {
                    let at = new(&mut spreads);
                    spreads[at].right = Some(i);
                } else if last.right.is_some() || i == 0 {
                    spreads[at].left = Some(i);
                } else {
                    spreads[at].right = Some(i);
                }
            }
        }
    }
    spreads
}

/// A rendered column.
#[derive(Clone, Debug)]
pub struct PageOutput {
    pub picture: Option<PageImage>,
    pub text: Vec<crate::text::TextRun>,
}

impl Book {
    pub fn new(package: Package, files: Arc<dyn BookFiles>, sizes: Vec<u64>, layout: Layout, columns: usize) -> Book {
        let net = Arc::new(BookNet::new(files.clone()));
        let linear: Vec<(u64, bool)> =
            package.sections.iter().zip(&sizes).map(|(section, &size)| (size, section.linear.as_deref() != Some("no"))).collect();
        let progress = SectionProgress::new(&linear, SIZE_PER_LOC, SIZE_PER_TIME_UNIT);
        let hrefs: Vec<String> = package.sections.iter().map(|section| section.href.clone()).collect();
        let toc_progress = TocProgress::new(&package.toc, &hrefs);
        let mut toc_chapters = Vec::new();
        fn collect(items: &[TocItem], out: &mut Vec<TocItem>) {
            for item in items {
                if !out.iter().any(|known: &TocItem| known.href == item.href) {
                    out.push(item.clone());
                }
                collect(&item.subitems, out);
            }
        }
        collect(&package.toc, &mut toc_chapters);
        let fixed_spreads = if package.fixed_layout { fixed_spreads(&package) } else { Vec::new() };
        Book {
            package,
            files,
            net,
            fonts: system_fonts(),
            sizes,
            progress,
            toc_progress,
            chapters: HashMap::new(),
            recent: VecDeque::new(),
            layout,
            columns: columns.max(1),
            toc_chapters,
            faces: Default::default(),
            text: true,
            fixed_spreads,
        }
    }

    /// What the loaded sections hold that the reader shows differently
    /// from a browser, as messages for the reader.
    pub fn warnings(&self) -> Vec<&'static str> {
        let any = |f: fn(&Chapter) -> bool| self.chapters.values().any(f);
        let mut out = Vec::new();
        if self.package.fixed_layout {
            out.push("This book has fixed page layouts. Each page is fitted to the reader; text size and highlighting don’t apply.");
        }
        if any(|c| c.vertical) || self.net.vertical() {
            out.push("This book is set in vertical writing, which this reader shows horizontally.");
        }
        if any(|c| c.scripts) {
            out.push("This book uses scripts, which the reader never runs. Some content may be missing.");
        }
        if any(|c| c.math) {
            out.push("Mathematical formulas in this book show as plain text.");
        }
        out
    }

    pub fn net(&self) -> &BookNet {
        &self.net
    }

    /// The section of a spine position (they differ when an `itemref`
    /// names no manifest item, which foliate drops from its sections).
    pub fn section_of(&self, spine: usize) -> Option<usize> {
        self.package.sections.iter().position(|section| section.spine_index == spine)
    }

    pub fn section_count(&self) -> usize {
        self.package.sections.len()
    }

    pub fn is_linear(&self, section: usize) -> bool {
        self.package.sections.get(section).is_some_and(|s| s.linear.as_deref() != Some("no"))
    }

    /// New dimensions or styles. Sections lay out again as they're next
    /// used; a change of emphasis reloads them.
    pub fn set_layout(&mut self, layout: Layout, columns: usize) {
        if layout.bionic != self.layout.bionic {
            self.chapters.clear();
            self.recent.clear();
        }
        self.layout = layout;
        self.columns = columns.max(1);
    }

    /// Section `index`, loaded and laid out with the current layout.
    pub fn chapter(&mut self, index: usize) -> Option<&mut Chapter> {
        self.load(index)?;
        let wanted = if self.package.fixed_layout {
            let size = self.chapters[&index].fixed_size.unwrap_or(FALLBACK_PAGE);
            let fit = self.fixed_fit(index);
            fixed_layout(&self.layout, size, fit)
        } else {
            self.layout.clone()
        };
        let chapter = self.chapters.get_mut(&index)?;
        if chapter.layout != wanted {
            chapter.relayout(wanted);
        }
        Some(chapter)
    }

    /// Loads section `index` if it isn't (keeping the budget), without
    /// changing its layout.
    fn load(&mut self, index: usize) -> Option<()> {
        if index >= self.section_count() {
            return None;
        }
        if !self.chapters.contains_key(&index) {
            let section = &self.package.sections[index];
            let source = match self.files.read(&section.href) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => format!("<html><body><p>{}</p></body></html>", "This chapter is missing from the book.").into_bytes(),
                Err(error) => format!("<html><body><p>{}</p></body></html>", html_escape(&error)).into_bytes(),
            };
            let chapter = Chapter::load(
                index,
                &section.href,
                &source,
                self.net.clone(),
                &self.fonts,
                self.package.language.as_deref(),
                self.package.dir.as_deref(),
                self.layout.clone(),
            );
            self.chapters.insert(index, chapter);
        }
        self.recent.retain(|&i| i != index);
        self.recent.push_front(index);
        while self.recent.len() > SECTION_BUDGET {
            if let Some(old) = self.recent.pop_back() {
                self.chapters.remove(&old);
            }
        }
        Some(())
    }

    /// Whether a section reads right to left (its pages run leftwards).
    pub fn rtl(&mut self, section: usize) -> bool {
        if self.package.fixed_layout {
            return self.package.dir.as_deref() == Some("rtl");
        }
        self.chapter(section).is_some_and(|chapter| chapter.rtl)
    }

    /// `fixed-layout.js`'s portrait mode: one page of a spread at a time
    /// when the reading area is taller than wide.
    pub fn portrait(&self) -> bool {
        !matches!(self.package.spread.as_deref(), Some("both") | Some("portrait")) && self.layout.container.1 > self.layout.container.0
    }

    /// The fixed-layout spread holding a section, and its side.
    fn fixed_spread_of(&self, section: usize) -> Option<(usize, FixedSpread)> {
        self.fixed_spreads
            .iter()
            .position(|s| s.left == Some(section) || s.right == Some(section) || s.center == Some(section))
            .map(|i| (i, self.fixed_spreads[i]))
    }

    /// A fixed-layout section's page size (`getViewport`).
    fn fixed_size(&mut self, section: usize) -> (f32, f32) {
        if self.load(section).is_none() {
            return FALLBACK_PAGE;
        }
        self.chapters[&section].fixed_size.unwrap_or(FALLBACK_PAGE)
    }

    /// The pages a fixed-layout spread shows, in visual order (left to
    /// right): both sides, or the shown side in portrait, or the centre.
    fn fixed_columns(&self, place: Place) -> Vec<usize> {
        let Some((_, spread)) = self.fixed_spread_of(place.section) else { return vec![place.section] };
        if let Some(center) = spread.center {
            return vec![center];
        }
        if self.portrait() {
            return vec![place.section];
        }
        spread.left.into_iter().chain(spread.right).collect()
    }

    /// The scale a fixed-layout section is shown at (`#render`'s
    /// `fit-page`: the spread fitted whole, a blank side as wide as the
    /// other).
    fn fixed_fit(&mut self, section: usize) -> f32 {
        let (width, height) = self.layout.container;
        let one = |size: (f32, f32)| (width / size.0).min(height / size.1);
        let Some((_, spread)) = self.fixed_spread_of(section) else { return one(self.fixed_size(section)).max(0.05) };
        let fit = if let Some(center) = spread.center {
            one(self.fixed_size(center))
        } else if self.portrait() {
            one(self.fixed_size(section))
        } else {
            let left = spread.left.map(|s| self.fixed_size(s));
            let right = spread.right.map(|s| self.fixed_size(s));
            let blank = left.or(right).unwrap_or(FALLBACK_PAGE);
            let (left, right) = (left.unwrap_or(blank), right.unwrap_or(blank));
            (width / (left.0 + right.0)).min(height / left.1.max(right.1))
        };
        fit.max(0.05)
    }

    /// Where a fixed-layout spread's pages are shown, in [`Book::columns`]
    /// order; empty for a reflowable book.
    pub fn fixed_pages(&mut self, place: Place) -> Vec<FixedPage> {
        if !self.package.fixed_layout {
            return Vec::new();
        }
        let (width, height) = self.layout.container;
        let fit = self.fixed_fit(place.section);
        let columns = self.fixed_columns(place);
        let spread = self.fixed_spread_of(place.section).map(|(_, s)| s).unwrap_or_default();
        let sizes: Vec<(f32, f32)> = columns.iter().map(|&s| self.fixed_size(s)).collect();
        let place_one = |size: (f32, f32), x: f32| FixedPage {
            x,
            y: (height - size.1 * fit) / 2.,
            width: size.0 * fit,
            height: size.1 * fit,
            scale: fit,
        };
        if columns.len() == 1 && (spread.center.is_some() || self.portrait()) {
            return vec![place_one(sizes[0], (width - sizes[0].0 * fit) / 2.)];
        }
        // Side by side, centred together; a missing side keeps its room.
        let blank = sizes[0];
        let left = if spread.left.is_some() { sizes[0] } else { blank };
        let right = if spread.right.is_some() { *sizes.last().unwrap() } else { blank };
        let start = (width - (left.0 + right.0) * fit) / 2.;
        let mut out = Vec::new();
        if spread.left.is_some() {
            out.push(place_one(left, start));
        }
        if spread.right.is_some() {
            out.push(place_one(right, start + left.0 * fit));
        }
        out
    }

    /// Each column of a spread: its section and page.
    pub fn columns(&mut self, place: Place) -> Vec<(usize, usize)> {
        if self.package.fixed_layout {
            return self.fixed_columns(place).into_iter().map(|section| (section, 0)).collect();
        }
        self.spread_pages(place).into_iter().map(|page| (place.section, page)).collect()
    }

    /// Sections laid out now (for the memory budget check).
    pub fn loaded(&self) -> Vec<usize> {
        let mut list: Vec<usize> = self.chapters.keys().copied().collect();
        list.sort();
        list
    }

    /// Pages per spread: one for a fixed-layout book (fitted whole).
    fn columns_for(&self) -> usize {
        if self.package.fixed_layout { 1 } else { self.columns }
    }

    pub fn spreads(&mut self, section: usize) -> usize {
        let columns = self.columns_for();
        self.chapter(section).map_or(1, |chapter| chapter.pages.len().div_ceil(columns).max(1))
    }

    /// The pages (columns) of a spread.
    pub fn spread_pages(&mut self, place: Place) -> Vec<usize> {
        let columns = self.columns_for();
        let Some(chapter) = self.chapter(place.section) else { return Vec::new() };
        let first = place.spread * columns;
        (first..(first + columns).min(chapter.pages.len())).collect()
    }

    /// The spread's columns: each one's text in system faces as glyph runs
    /// (`text`), and a picture of everything else, if there is anything
    /// else. With `text` off, everything is in the picture.
    pub fn render(&mut self, place: Place) -> Vec<PageOutput> {
        let columns = self.columns(place);
        let text = self.text;
        let mut scenes = Vec::new();
        let mut outputs = Vec::new();
        for (section, page) in columns {
            if self.chapter(section).is_none() {
                continue;
            }
            let chapter = self.chapters.get_mut(&section).expect("laid out");
            let width = (chapter.layout.column_width * chapter.layout.scale).ceil() as u32;
            let height = (chapter.layout.column_height * chapter.layout.scale).ceil() as u32;
            let slice = chapter.pages[page];
            let limit = (slice.bottom - slice.top) * chapter.layout.scale;
            let mut scene = anyrender::Scene::new();
            chapter.paint(page, &mut scene);
            let (runs, drawing) =
                if text { crate::text::split(&mut scene, &mut self.faces, &mut self.fonts, limit) } else { (Vec::new(), true) };
            if drawing {
                scenes.push((scene, width, height));
            }
            outputs.push((runs, drawing));
        }
        let mut pictures = pool().raster(scenes).into_iter();
        outputs.into_iter().map(|(text, drawing)| PageOutput { picture: if drawing { pictures.next() } else { None }, text }).collect()
    }

    fn adjacent_section(&self, section: usize, forward: bool) -> Option<usize> {
        let mut index = section as isize;
        loop {
            index += if forward { 1 } else { -1 };
            if index < 0 || index as usize >= self.section_count() {
                return None;
            }
            if self.is_linear(index as usize) {
                return Some(index as usize);
            }
        }
    }

    pub fn next(&mut self, place: Place) -> Option<Place> {
        if self.package.fixed_layout {
            return self.fixed_step(place, true);
        }
        if place.spread + 1 < self.spreads(place.section) {
            return Some(Place { section: place.section, spread: place.spread + 1 });
        }
        self.adjacent_section(place.section, true).map(|section| Place { section, spread: 0 })
    }

    pub fn previous(&mut self, place: Place) -> Option<Place> {
        if self.package.fixed_layout {
            return self.fixed_step(place, false);
        }
        if place.spread > 0 {
            return Some(Place { section: place.section, spread: place.spread - 1 });
        }
        let section = self.adjacent_section(place.section, false)?;
        let spreads = self.spreads(section);
        Some(Place { section, spread: spreads - 1 })
    }

    /// A fixed-layout page turn (`fixed-layout.js` `next`/`prev`): to the
    /// other side of the spread in portrait, else to the next spread, at
    /// its first page in reading order going forward and its last going
    /// back.
    fn fixed_step(&mut self, place: Place, forward: bool) -> Option<Place> {
        let (index, spread) = self.fixed_spread_of(place.section)?;
        let rtl = self.package.dir.as_deref() == Some("rtl");
        // Reading order within a spread.
        let order = |s: FixedSpread| -> Vec<usize> {
            if let Some(center) = s.center {
                return vec![center];
            }
            let (first, second) = if rtl { (s.right, s.left) } else { (s.left, s.right) };
            first.into_iter().chain(second).collect()
        };
        if self.portrait() {
            let within = order(spread);
            let at = within.iter().position(|&s| s == place.section)?;
            let next = if forward { within.get(at + 1) } else { at.checked_sub(1).and_then(|i| within.get(i)) };
            if let Some(&section) = next {
                return Some(Place { section, spread: 0 });
            }
        }
        let target = if forward { index + 1 } else { index.checked_sub(1)? };
        let list = order(*self.fixed_spreads.get(target)?);
        let section = if forward || !self.portrait() { *list.first()? } else { *list.last()? };
        Some(Place { section, spread: 0 })
    }

    /// A fixed-layout place shows its whole spread outside portrait mode:
    /// one place per spread, its first page in reading order.
    pub fn canonical(&self, place: Place) -> Place {
        if !self.package.fixed_layout || self.portrait() {
            return place;
        }
        let rtl = self.package.dir.as_deref() == Some("rtl");
        match self.fixed_spread_of(place.section) {
            Some((_, s)) => Place {
                section: s.center.or(if rtl { s.right.or(s.left) } else { s.left.or(s.right) }).unwrap_or(place.section),
                spread: 0,
            },
            None => place,
        }
    }

    /// The first linear section's first spread (`init` without a position).
    pub fn start(&self) -> Place {
        Place { section: (0..self.section_count()).find(|&i| self.is_linear(i)).unwrap_or(0), spread: 0 }
    }

    /// Where a CFI, href or fraction leads.
    pub fn resolve(&mut self, target: &Target) -> Option<Place> {
        match target {
            Target::Cfi(value) => {
                let (spine, local) = self.package.resolve_cfi(value)?;
                let section = self.section_of(spine)?;
                let columns = self.columns_for();
                let chapter = self.chapter(section)?;
                // A section's own CFI (no path inside it): its start.
                let Some((start, _)) = cfi::to_range(&ChapterDom(&chapter.doc), &local) else {
                    return Some(Place { section, spread: 0 });
                };
                let y = chapter.boundary_y(start).unwrap_or(0.);
                Some(Place { section, spread: chapter.page_at(y) / columns })
            }
            Target::Href(href) => {
                let (spine, fragment) = self.package.resolve_href(href)?;
                let section = self.section_of(spine)?;
                let columns = self.columns_for();
                let chapter = self.chapter(section)?;
                let y = fragment.as_deref().and_then(|fragment| chapter.fragment_y(fragment)).unwrap_or(0.);
                Some(Place { section, spread: chapter.page_at(y) / columns })
            }
            Target::Fraction(fraction) => {
                let (section, within) = self.progress.get_section(*fraction);
                let spreads = self.spreads(section);
                Some(Place { section, spread: ((within * (spreads.saturating_sub(1)) as f64).round() as usize).min(spreads - 1) })
            }
            Target::Section(section, at_end) => {
                let spreads = self.spreads(*section);
                Some(Place { section: *section, spread: if *at_end { spreads - 1 } else { 0 } })
            }
            Target::Spread(section, spread) => {
                if *section >= self.section_count() {
                    return None;
                }
                let spreads = self.spreads(*section);
                Some(Place { section: *section, spread: (*spread).min(spreads.saturating_sub(1)) })
            }
        }
    }

    /// A spread's visible range as DOM boundaries.
    pub fn range(&mut self, place: Place) -> Option<(Boundary<NodeId>, Boundary<NodeId>)> {
        let pages = self.spread_pages(place);
        let chapter = self.chapter(place.section)?;
        chapter.visible_range(*pages.first()?, *pages.last()?)
    }

    /// `relocate` for a spread.
    pub fn info(&mut self, place: Place) -> SpreadInfo {
        let spreads = self.spreads(place.section);
        let range = self.range(place);
        let base = self.package.sections.get(place.section).map(|s| s.cfi.clone()).unwrap_or_default();
        let Some(chapter) = self.chapters.get(&place.section) else { return SpreadInfo::default() };
        let dom = ChapterDom(&chapter.doc);
        let cfi = match range {
            Some((start, end)) => cfi::join_indir(&[&base, &cfi::from_range(&dom, start, end)]),
            None => base.clone(),
        };
        let start = cfi::collapse_str(&cfi, false);
        let end = cfi::collapse_str(&cfi, true);
        // The paginator's section fraction counts spreads, not pages.
        let fraction_in = place.spread as f64 / spreads as f64;
        let progress = self.progress.get_progress(place.section, fraction_in, 1. / spreads as f64);
        let toc = self.toc_item(place.section, range.map(|r| r.0));
        let opening = range.map(|range| chapter.opening_words(range, 40)).unwrap_or_default();
        SpreadInfo {
            cfi,
            start,
            end,
            fraction: progress.fraction.clamp(0., 1.),
            chapter: toc.as_ref().map(|item| item.label.clone()).unwrap_or_default(),
            toc_href: toc.and_then(|item| item.href),
            page: place.spread + 1,
            pages: spreads,
            chapter_minutes: progress.time_section,
            book_minutes: progress.time_total,
            opening,
        }
    }

    /// The contents label a position falls under.
    pub fn toc_label(&self, section: usize, at: Boundary<NodeId>) -> String {
        self.toc_item(section, Some(at)).map(|item| item.label).unwrap_or_default()
    }

    /// `TOCProgress.getProgress`: the last contents entry of the section
    /// whose fragment isn't after the range start.
    fn toc_item(&self, section: usize, start: Option<Boundary<NodeId>>) -> Option<TocItem> {
        let (previous, items) = self.toc_progress.items_for_section(section)?;
        if items.is_empty() {
            return previous.cloned();
        }
        let Some(start) = start else { return Some(items[0].1.clone()) };
        if items.len() == 1 && items[0].0.is_none() {
            return Some(items[0].1.clone());
        }
        let chapter = self.chapters.get(&section)?;
        let start_order = chapter.order.get(&start.node).copied().unwrap_or(0);
        for (index, (fragment, _)) in items.iter().enumerate() {
            let Some(fragment) = fragment else { continue };
            let Some(element) = chapter.doc.get_fragment_target(fragment) else { continue };
            let order = chapter.order.get(&element).copied().unwrap_or(0);
            if order > start_order {
                return if index > 0 { Some(items[index - 1].1.clone()) } else { previous.cloned() };
            }
        }
        items.last().map(|(_, item)| (*item).clone())
    }

    /// engine.ts `chapterTargets`: the contents entries after (or before)
    /// the current one, else the linear sections after (or before).
    pub fn chapter_targets(&self, current_href: Option<&str>, section: usize, forward: bool) -> Vec<Target> {
        if let Some(index) = current_href.and_then(|href| self.toc_chapters.iter().position(|item| item.href.as_deref() == Some(href))) {
            let items: Vec<&TocItem> =
                if forward { self.toc_chapters[index + 1..].iter().collect() } else { self.toc_chapters[..index].iter().rev().collect() };
            return items.into_iter().filter_map(|item| item.href.clone()).map(Target::Href).collect();
        }
        let mut targets = Vec::new();
        let mut next = section as isize;
        loop {
            next += if forward { 1 } else { -1 };
            if next < 0 || next as usize >= self.section_count() {
                break;
            }
            if self.is_linear(next as usize) {
                targets.push(Target::Section(next as usize, false));
            }
        }
        targets
    }

    /// Rectangles of each CFI range on a spread, per column, relative to the
    /// column's top-left.
    pub fn range_rects(&mut self, place: Place, cfis: &[String]) -> Vec<(String, Vec<(usize, Rect)>)> {
        let pages = self.spread_pages(place);
        let mut out = Vec::new();
        for value in cfis {
            let Some((section, local)) = self.package.resolve_cfi(value).and_then(|(spine, local)| Some((self.section_of(spine)?, local)))
            else {
                continue;
            };
            if section != place.section {
                continue;
            }
            let Some(chapter) = self.chapter(section) else { continue };
            let Some((start, end)) = cfi::to_range(&ChapterDom(&chapter.doc), &local) else { continue };
            let (Some(start), Some(end)) = (chapter.text_boundary(start, true), chapter.text_boundary(end, false)) else { continue };
            let rects = chapter.range_rects(start, end);
            let placed = place_rects(chapter, &pages, &rects);
            if !placed.is_empty() {
                out.push((value.clone(), placed));
            }
        }
        out
    }

    /// The CFI of a DOM range in a section.
    pub fn range_cfi(&mut self, section: usize, start: (NodeId, usize), end: (NodeId, usize)) -> Option<String> {
        let base = self.package.sections.get(section)?.cfi.clone();
        let chapter = self.chapter(section)?;
        let local = cfi::from_range(
            &ChapterDom(&chapter.doc),
            Boundary { node: start.0, offset: start.1 },
            Boundary { node: end.0, offset: end.1 },
        );
        Some(cfi::join_indir(&[&base, &local]))
    }
}

/// A fixed-layout section's layout: its own viewport, rastered at the scale
/// it is shown at (`fit`, see `Book::fixed_fit`).
pub fn fixed_layout(layout: &Layout, (width, height): (f32, f32), fit: f32) -> Layout {
    // The book's own styles only: the reader's typography and the
    // paginator's rules are for reflowable text (fixed-layout.js sets none).
    Layout {
        column_width: width,
        column_height: height,
        scale: layout.scale * fit,
        before_css: String::new(),
        after_css: String::new(),
        bionic: None,
        ..layout.clone()
    }
}

/// Section rectangles placed on a spread's columns.
pub fn place_rects(chapter: &Chapter, pages: &[usize], rects: &[Rect]) -> Vec<(usize, Rect)> {
    let mut placed = Vec::new();
    for (column, &page) in pages.iter().enumerate() {
        let Some(slice) = chapter.pages.get(page) else { continue };
        for rect in rects {
            let middle = rect.y + rect.height / 2.;
            if middle >= slice.top && middle < slice.bottom {
                placed.push((column, Rect { x: rect.x, y: rect.y - slice.top, width: rect.width, height: rect.height }));
            }
        }
    }
    placed
}

/// A navigation target.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Cfi(String),
    Href(String),
    Fraction(f64),
    /// A section's first (or last) spread.
    Section(usize, bool),
    /// A spread of a section, from 0 (clamped to its last): Vim's *N*`G`
    /// turns to the chapter's page N.
    Spread(usize, usize),
}

impl Target {
    /// A link fragment or saved location: a CFI when it is one, else an href.
    pub fn parse(value: &str) -> Target {
        if cfi::is_cfi(value) { Target::Cfi(value.to_owned()) } else { Target::Href(value.to_owned()) }
    }
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
