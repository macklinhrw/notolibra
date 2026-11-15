//! Reading an explainer (docs/learn-dashboard.md): its outline, how long
//! each part takes to read, and the time left from a place on the page.
//!
//! - **The outline:** the numbered sections (level 1), their `h3`s (level
//!   2) and `h4`s (level 3), on the page's top level and inside its
//!   sections. Headings inside figures, cards, asides and folded sections
//!   aren't the page's outline.
//! - **Reading time:** words at [`WORDS_PER_MINUTE`] (about what the ebook
//!   reader's 1,600 bytes of XHTML a minute gives for running text), code at
//!   half that, and a few seconds for each figure and display formula. Each
//!   entry holds the time of what follows it, up to the next entry; what
//!   comes before the first heading is the page's lead.

use super::doc::{Block, Doc, FigureContent, Inlines, plain_text};

/// Running text, words a minute.
pub const WORDS_PER_MINUTE: f32 = 200.;
/// Code, words a minute.
pub const CODE_WORDS_PER_MINUTE: f32 = 100.;
/// A figure: looking at it and trying its controls.
pub const FIGURE_SECONDS: f32 = 20.;
/// A display formula.
pub const MATH_SECONDS: f32 = 6.;
/// A picture.
pub const IMAGE_SECONDS: f32 = 5.;

/// One heading in the outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// 1 for a section, 2 for an `h3`, 3 for an `h4`.
    pub level: u8,
    /// A numbered section's number.
    pub number: Option<usize>,
    pub title: String,
    pub id: Option<String>,
    /// Reading time of what follows it, up to the next entry.
    pub seconds: f32,
}

/// A page's outline and reading time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub entries: Vec<Entry>,
    /// Reading time before the first entry (the header and the lead).
    pub lead: f32,
}

impl Outline {
    pub fn total_seconds(&self) -> f32 {
        self.lead + self.entries.iter().map(|e| e.seconds).sum::<f32>()
    }

    pub fn total_minutes(&self) -> f32 {
        self.total_seconds() / 60.
    }
}

fn words(text: &str) -> f32 {
    text.split_whitespace().count() as f32
}

fn inline_seconds(inlines: &Inlines) -> f32 {
    words(&plain_text(inlines)) * 60. / WORDS_PER_MINUTE
}

/// How long a block takes to read, everything inside it included.
pub fn block_seconds(block: &Block) -> f32 {
    let children = |blocks: &[Block]| blocks.iter().map(block_seconds).sum::<f32>();
    let table = |t: &super::doc::Table| t.rows.iter().flat_map(|r| &r.cells).map(|c| inline_seconds(&c.inlines)).sum::<f32>();
    let code = |c: &super::doc::Code| c.lines.iter().map(|l| words(&plain_text(l))).sum::<f32>() * 60. / CODE_WORDS_PER_MINUTE;
    match block {
        Block::Section { title, blocks, .. } => inline_seconds(title) + children(blocks),
        Block::Heading { inlines, .. } | Block::Paragraph { inlines, .. } | Block::QuizLink { inlines, .. } => inline_seconds(inlines),
        Block::DisplayMath(_) => MATH_SECONDS,
        Block::List { items, .. } | Block::Columns { columns: items, .. } | Block::Grid { cells: items, .. } => {
            items.iter().map(|i| children(i)).sum()
        }
        Block::Checklist { items, .. } => items.iter().map(|(i, _)| children(i)).sum(),
        Block::Aside { title, blocks, .. } => title.as_ref().map_or(0., inline_seconds) + children(blocks),
        Block::Card { blocks, .. } => children(blocks),
        Block::Details { summary, blocks, .. } => inline_seconds(summary) + children(blocks),
        Block::Figure(figure) => {
            let content = match &figure.content {
                FigureContent::Program(_) => FIGURE_SECONDS,
                FigureContent::Table(t) => table(t),
                FigureContent::Code(c) => code(c),
                FigureContent::Image(_) => IMAGE_SECONDS,
                FigureContent::Blocks(blocks) => children(blocks),
            };
            content + figure.caption.as_ref().map_or(0., inline_seconds)
        }
        Block::Table(t) => table(t),
        Block::Code(c) => code(c),
        Block::Image(_) | Block::Diagram { .. } => IMAGE_SECONDS,
        Block::Rule | Block::StopWatch { .. } => 0.,
    }
}

/// The heading a block starts in the outline, if it does.
fn entry_of(block: &Block) -> Option<Entry> {
    match block {
        Block::Section { id, number, title, .. } if number.is_some() || !title.is_empty() => Some(Entry {
            level: 1,
            number: *number,
            title: plain_text(title).trim().to_owned(),
            id: id.clone(),
            seconds: inline_seconds(title),
        }),
        Block::Heading { level, id, inlines } if (2..=4).contains(level) => {
            let level = match level {
                2 => 1,
                3 => 2,
                _ => 3,
            };
            Some(Entry {
                level,
                number: None,
                title: plain_text(inlines).trim().to_owned(),
                id: id.clone(),
                seconds: inline_seconds(inlines),
            })
        }
        _ => None,
    }
}

/// The outline, each entry with the block that starts it (the app records
/// where those blocks are drawn).
pub fn outline_with_blocks(doc: &Doc) -> (Outline, Vec<&Block>) {
    let mut outline = Outline {
        lead: doc.heading.as_ref().map_or(0., inline_seconds) + doc.byline.as_ref().map_or(0., inline_seconds),
        ..Outline::default()
    };
    let mut starts = Vec::new();
    fn walk<'a>(blocks: &'a [Block], outline: &mut Outline, starts: &mut Vec<&'a Block>) {
        for block in blocks {
            if let Some(entry) = entry_of(block) {
                outline.entries.push(entry);
                starts.push(block);
                if let Block::Section { blocks, .. } = block {
                    walk(blocks, outline, starts);
                }
                continue;
            }
            if let Block::Section { blocks, .. } = block {
                walk(blocks, outline, starts);
                continue;
            }
            let seconds = block_seconds(block);
            match outline.entries.last_mut() {
                Some(entry) => entry.seconds += seconds,
                None => outline.lead += seconds,
            }
        }
    }
    walk(&doc.blocks, &mut outline, &mut starts);
    (outline, starts)
}

pub fn outline(doc: &Doc) -> Outline {
    outline_with_blocks(doc).0
}

/// Where a page's parts were drawn, for the time left and the current
/// heading: each entry's top (in the page's content, from its top), and the
/// content's height.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    /// Each entry's top, `None` where it wasn't drawn.
    pub tops: Vec<Option<f32>>,
    pub height: f32,
}

/// The reading line: the top of the view at the page's top, its bottom at
/// the page's end, moving evenly between, so a page reads 0% before any
/// scrolling and 100% at its end.
pub fn reading_line(scrolled: f32, max_scroll: f32, view: f32) -> f32 {
    if max_scroll <= 0.5 {
        return scrolled + view;
    }
    scrolled + view * (scrolled / max_scroll).clamp(0., 1.)
}

impl Outline {
    /// The parts in order: (top, seconds), the lead first at 0. Entries
    /// that weren't drawn give their time to the part before them.
    fn parts(&self, placed: &Placed) -> Vec<(f32, f32)> {
        let mut parts = vec![(0., self.lead)];
        for (i, entry) in self.entries.iter().enumerate() {
            match placed.tops.get(i).copied().flatten() {
                Some(top) if top >= parts.last().map_or(0., |p| p.0) => parts.push((top, entry.seconds)),
                _ => {
                    if let Some(last) = parts.last_mut() {
                        last.1 += entry.seconds;
                    }
                }
            }
        }
        parts
    }

    /// Seconds left to read below `line` (a place in the content).
    pub fn seconds_left(&self, placed: &Placed, line: f32) -> f32 {
        let parts = self.parts(placed);
        let mut left = 0.;
        for (i, &(top, seconds)) in parts.iter().enumerate() {
            let bottom = parts.get(i + 1).map_or(placed.height, |p| p.0).max(top);
            if line <= top {
                left += seconds;
            } else if line < bottom {
                left += seconds * (bottom - line) / (bottom - top).max(1.);
            }
        }
        left
    }

    /// The entry the reader is in at `line`: the last one drawn above it.
    pub fn current(&self, placed: &Placed, line: f32) -> Option<usize> {
        let mut current = None;
        for i in 0..self.entries.len() {
            if let Some(top) = placed.tops.get(i).copied().flatten()
                && top <= line + 1.
            {
                current = Some(i);
            }
        }
        current
    }
}

/// How far an explainer has been read, kept across runs.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Where it was left: scrolled this far, of how far it scrolled then.
    pub y: f32,
    pub max: f32,
    /// Where it was left, by content: the page's top-level block at the
    /// view's top and how far into it, of its height (reopening lays the
    /// page out there in its first frame; `y` is the fallback).
    #[serde(default)]
    pub block: Option<usize>,
    #[serde(default)]
    pub into: f32,
    /// The furthest the reading line has reached, 0 to 1.
    pub furthest: f32,
    /// Time spent on the page (gaps over three minutes left out).
    pub seconds: f32,
    /// The page's reading time, as last estimated.
    pub estimate: f32,
    /// First and last opened, milliseconds since the epoch.
    pub first: Option<f64>,
    pub last: Option<f64>,
    /// Read once: reached the end, having spent a third of its time on it.
    pub read: bool,
}

/// The end counts as reached from here.
pub const END: f32 = 0.98;
/// Read: at least this share of the estimated time spent on the page.
pub const READ_SHARE: f32 = 1. / 3.;

/// How far an explainer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    NotStarted,
    /// The furthest reached, 0 to 1.
    Reading(f32),
    /// Reached the end in less than a third of its time.
    Skimmed,
    Read,
}

impl Progress {
    /// The reading line reached `fraction` after `seconds` more on the page.
    pub fn advance(&mut self, fraction: f32, seconds: f32) {
        self.furthest = self.furthest.max(fraction.clamp(0., 1.));
        self.seconds += seconds.max(0.);
        if self.furthest >= END && (self.estimate <= 0. || self.seconds >= self.estimate * READ_SHARE) {
            self.read = true;
        }
    }

    pub fn status(&self) -> Status {
        if self.read {
            Status::Read
        } else if self.furthest >= END {
            Status::Skimmed
        } else if self.first.is_some() || self.furthest > 0. {
            Status::Reading(self.furthest)
        } else {
            Status::NotStarted
        }
    }

    /// Seconds still to read (the estimate less what's past the furthest point).
    pub fn seconds_left(&self) -> f32 {
        if self.read || self.furthest >= END { 0. } else { self.estimate * (1. - self.furthest) }
    }

    /// Where to scroll back to, for a page that now scrolls `max`.
    pub fn restore_to(&self, max: f32) -> f32 {
        if (self.max - max).abs() <= 1. {
            self.y.min(max)
        } else if self.max > 0. {
            (self.y / self.max * max).clamp(0., max)
        } else {
            0.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explainer::doc::parse;

    const PAGE: &str = r#"<!doctype html><html><head><title>Chain rule</title></head><body>
<header><h1>The chain rule</h1><p class="byline">One two three four</p></header>
<p>Lead words here before any section starts at all.</p>
<section id="rule"><h2>The rule</h2>
  <p>one two three four five six seven eight nine ten</p>
  <h3 id="why">Why it works</h3>
  <p>alpha beta gamma</p>
  <h4>A detail</h4>
  <p>x y</p>
  <div class="card"><h3>Not in the outline</h3><p>card words</p></div>
</section>
<section><h2>Local derivatives</h2>
  <figure><script>figure({}, f => {})</script><figcaption>Drag it.</figcaption></figure>
  <pre><code>a = b * c</code></pre>
</section>
</body></html>"#;

    #[test]
    fn outline_lists_sections_and_subheads_in_order() {
        let doc = parse(PAGE);
        let outline = outline(&doc);
        let shape: Vec<(u8, Option<usize>, &str)> = outline.entries.iter().map(|e| (e.level, e.number, e.title.as_str())).collect();
        assert_eq!(
            shape,
            vec![(1, Some(1), "The rule"), (2, None, "Why it works"), (3, None, "A detail"), (1, Some(2), "Local derivatives")]
        );
        assert_eq!(outline.entries[0].id.as_deref(), Some("rule"));
        // The card's words count toward the h4 before it; the card's h3 isn't listed.
        let detail = &outline.entries[2];
        assert!((detail.seconds - (2. + 2. + 4. + 2.) * 0.3).abs() < 0.01, "{}", detail.seconds);
        // A figure, its caption and a code line.
        let local = &outline.entries[3];
        let expected = 2. * 0.3 + FIGURE_SECONDS + 2. * 0.3 + 5. * 0.6;
        assert!((local.seconds - expected).abs() < 0.01, "{} vs {expected}", local.seconds);
        // The heading, byline and lead.
        assert!((outline.lead - (3. + 4. + 9.) * 0.3).abs() < 0.01, "{}", outline.lead);
        assert!((outline.total_seconds() - (outline.lead + outline.entries.iter().map(|e| e.seconds).sum::<f32>())).abs() < 1e-3);
    }

    #[test]
    fn time_left_runs_evenly_between_headings() {
        let outline = Outline {
            lead: 60.,
            entries: vec![
                Entry { level: 1, number: Some(1), title: "A".into(), id: None, seconds: 120. },
                Entry { level: 1, number: Some(2), title: "B".into(), id: None, seconds: 60. },
            ],
        };
        let placed = Placed { tops: vec![Some(100.), Some(300.)], height: 400. };
        assert_eq!(outline.seconds_left(&placed, 0.), 240.);
        assert_eq!(outline.seconds_left(&placed, 50.), 210.);
        assert_eq!(outline.seconds_left(&placed, 200.), 120.);
        assert_eq!(outline.seconds_left(&placed, 400.), 0.);
        assert_eq!(outline.current(&placed, 50.), None);
        assert_eq!(outline.current(&placed, 100.), Some(0));
        assert_eq!(outline.current(&placed, 350.), Some(1));
        // An entry not drawn gives its time to the part before it.
        let missing = Placed { tops: vec![Some(100.), None], height: 400. };
        assert_eq!(outline.seconds_left(&missing, 100.), 180.);
    }

    #[test]
    fn the_reading_line_goes_from_the_top_to_the_end() {
        assert_eq!(reading_line(0., 1000., 500.), 0.);
        assert_eq!(reading_line(1000., 1000., 500.), 1500.);
        assert_eq!(reading_line(500., 1000., 500.), 750.);
        // A page shorter than the view is all in sight.
        assert_eq!(reading_line(0., 0., 500.), 500.);
    }

    #[test]
    fn read_needs_the_end_and_a_third_of_the_time() {
        let mut p = Progress { estimate: 600., first: Some(1.), ..Progress::default() };
        assert_eq!(p.status(), Status::Reading(0.));
        p.advance(0.5, 100.);
        assert_eq!(p.status(), Status::Reading(0.5));
        p.advance(0.2, 10.);
        assert_eq!(p.furthest, 0.5, "scrolling back doesn't lower it");
        p.advance(1., 10.);
        assert_eq!(p.status(), Status::Skimmed);
        assert_eq!(p.seconds_left(), 0.);
        p.advance(1., 90.);
        assert_eq!(p.status(), Status::Read);
        p.advance(0.1, 0.);
        assert_eq!(p.status(), Status::Read, "stays read");
        assert_eq!(Progress::default().status(), Status::NotStarted);
    }

    #[test]
    fn restoring_keeps_the_place_or_its_fraction() {
        let p = Progress { y: 400., max: 1000., ..Progress::default() };
        assert_eq!(p.restore_to(1000.), 400.);
        assert_eq!(p.restore_to(2000.), 800.);
        assert_eq!(Progress::default().restore_to(500.), 0.);
    }
}
