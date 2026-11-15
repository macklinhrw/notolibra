//! Where a card is taught, and whether the learner is past it
//! (docs/learn-language-courses.md, section 2, "Gated on where the card is
//! taught").
//!
//! A place (`taught_in`) is a link with an anchor, or a web address:
//!
//! - an explainer's section, `[[Page.html#section-id]]` (or the whole page,
//!   `[[Page.html]]`);
//! - a PDF's or a book's page, `[[Book.pdf#page=74]]`;
//! - a video's time, `https://www.youtube.com/watch?v=…&t=754` (or `#t=12:34`).
//!
//! **Past it** means:
//!
//! - **an explainer:** its reading record (the app's) has reached the
//!   section's end (the share of the page's reading time up to it, against
//!   the furthest the reading line has been), or the page has been read;
//! - **anything else** (a PDF, a book, a video, a note): a skill's content
//!   item for that file is marked done, or its skill is set aside as known
//!   (`skipped`; November 5, 2026), and, when the item has a range, it
//!   reaches the page or time. Neither the PDF viewer nor the video
//!   player keeps a reading position Learn can see (the PDF pane's page
//!   is its tab's state; November 5, 2026), so Mark done stands in until
//!   they do. The epub reader keeps a fraction and chapter per book, not a
//!   page, so books are the same for now.

use crate::atom::{Content, ContentKind};
use crate::library::LessonData;
use crate::props::link_target;

/// Where a place points inside its file.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    Whole,
    Page(u32),
    Section(String),
    Seconds(u32),
}

/// A place a card is taught: a vault file (a link's target) or a web
/// address, and where in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub target: String,
    pub anchor: Anchor,
}

impl Place {
    pub fn parse(raw: &str) -> Option<Place> {
        let raw = raw.trim().trim_matches('"');
        if raw.is_empty() {
            return None;
        }
        if raw.starts_with("http") {
            let seconds = ["&t=", "?t=", "#t="]
                .iter()
                .find_map(|k| raw.find(k).map(|i| &raw[i + k.len()..]))
                .and_then(|t| seconds_of(t.split('&').next().unwrap_or(t)));
            let target = raw.split("&t=").next().unwrap_or(raw).split("#t=").next().unwrap_or(raw).to_owned();
            return Some(Place { target, anchor: seconds.map_or(Anchor::Whole, Anchor::Seconds) });
        }
        let inner = raw.trim_start_matches('!').trim_start_matches("[[");
        let inner = inner.split("]]").next().unwrap_or(inner);
        let inner = inner.split('|').next().unwrap_or(inner);
        let (target, anchor) = inner.split_once('#').map_or((inner, ""), |(t, a)| (t, a));
        let anchor = anchor.trim();
        let anchor = if anchor.is_empty() {
            Anchor::Whole
        } else if let Some(page) = anchor.strip_prefix("page=").and_then(|p| p.trim().parse::<u32>().ok()) {
            Anchor::Page(page)
        } else if let Some(t) = anchor.strip_prefix("t=").and_then(seconds_of) {
            Anchor::Seconds(t)
        } else {
            Anchor::Section(anchor.to_owned())
        };
        (!target.trim().is_empty()).then(|| Place { target: target.trim().to_owned(), anchor })
    }

    /// Its order among places in one file: the page, time or 0.
    pub fn order(&self) -> u32 {
        match self.anchor {
            Anchor::Page(p) => p,
            Anchor::Seconds(s) => s,
            _ => 0,
        }
    }

    fn is_explainer(&self) -> bool {
        let lower = self.target.to_lowercase();
        lower.ends_with(".html") || lower.ends_with(".htm")
    }
}

/// `754`, `12:34` or `1:02:03` as seconds.
pub fn seconds_of(text: &str) -> Option<u32> {
    let text = text.trim().trim_end_matches('s');
    let parts: Vec<&str> = text.split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0u32;
    for part in parts {
        total = total.checked_mul(60)? + part.trim().parse::<u32>().ok()?;
    }
    Some(total)
}

/// The furthest page a range reaches ("pp. 7–9", "§3.2, p. 74"), if it names pages.
pub fn last_page(range: &str) -> Option<u32> {
    pages(range).map(|(_, last)| last)
}

/// The first and last pages a range names ("pp. 238–241" is 238 and 241).
pub fn pages(range: &str) -> Option<(u32, u32)> {
    let lower = range.to_lowercase();
    let at = ["pp.", "p.", "pages", "page", "pp", "p "].iter().find_map(|k| lower.find(k).map(|i| i + k.len()))?;
    let numbers: Vec<u32> = lower[at..].split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<u32>().ok()).collect();
    Some((*numbers.iter().min()?, *numbers.iter().max()?))
}

/// The furthest time a range reaches ("12:45–18:19"), if it names times.
pub fn last_time(range: &str) -> Option<u32> {
    times(range).map(|(_, last)| last)
}

/// The first and last times a range names.
pub fn times(range: &str) -> Option<(u32, u32)> {
    let all: Vec<u32> =
        range.split(|c: char| !(c.is_ascii_digit() || c == ':')).filter(|t| t.contains(':')).filter_map(seconds_of).collect();
    Some((*all.iter().min()?, *all.iter().max()?))
}

/// An explainer's reading record, as Learn needs it: how far the reading
/// line has reached (0 to 1), whether it has been read through, and each
/// section's end as a share of the page's reading time, by its id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExplainerProgress {
    pub furthest: f32,
    pub read: bool,
    pub sections: Vec<(String, f32)>,
}

/// Each section's end, by id, as a share of the page's reading time
/// (`explainer::reading::outline`): a section runs to the next heading at
/// its level or above.
pub fn section_ends(html: &str) -> Vec<(String, f32)> {
    let outline = crate::explainer::reading::outline(&crate::explainer::doc::parse(html));
    let total = outline.total_seconds().max(1e-3);
    let mut out = Vec::new();
    for (i, entry) in outline.entries.iter().enumerate() {
        let Some(id) = &entry.id else { continue };
        let end = outline.entries.iter().skip(i + 1).position(|e| e.level <= entry.level).map_or(outline.entries.len(), |n| i + 1 + n);
        let seconds = outline.lead + outline.entries[..end].iter().map(|e| e.seconds).sum::<f32>();
        out.push((id.clone(), (seconds / total).clamp(0., 1.)));
    }
    out
}

/// Slack on an explainer's reading line, so the end of a section just in
/// sight counts.
const REACHED_SLACK: f32 = 0.02;

impl LessonData {
    /// Whether the learner is past `place` (module docs).
    pub fn place_reached(&self, place: &Place) -> bool {
        if place.is_explainer() {
            let path = self.explainer_path(&place.target);
            if let Some(progress) = path.as_ref().and_then(|p| self.explainer_progress.get(p)) {
                let reached = match &place.anchor {
                    Anchor::Section(id) => {
                        progress.sections.iter().find(|(s, _)| s == id).is_some_and(|(_, end)| progress.furthest + REACHED_SLACK >= *end)
                    }
                    _ => progress.furthest >= crate::explainer::reading::END,
                };
                if reached || progress.read {
                    return true;
                }
            }
        }
        // Else (and for an explainer, as well): its content item done
        // (`item_done`). The items whose ranges cover the place decide (a
        // book's back matter, a vocabulary booklet or an appendix, assigned
        // to a unit teaches only its own pages); when none does, any item
        // done past it.
        let items = || {
            self.atoms
                .iter()
                .flat_map(|atom| atom.content.iter().enumerate().map(move |(i, item)| (atom, i, item)))
                .filter(|(_, _, item)| self.item_is(item, place))
        };
        if items().any(|(_, _, item)| item_covers(item, &place.anchor)) {
            return items().any(|(atom, i, item)| item_covers(item, &place.anchor) && item_done(atom, i));
        }
        items().any(|(atom, i, item)| item_done(atom, i) && item_reaches(item, &place.anchor))
    }

    /// The skill a place is taught in: the first skill, in the lesson's
    /// order, with a content item covering it (as [`Self::place_reached`]
    /// decides); else the one whose item for that file ends nearest at or
    /// past it; else, for an explainer, the first skill reading it.
    pub fn skill_teaching(&self, place: &Place) -> Option<usize> {
        let order = self.order();
        let items = || {
            order
                .iter()
                .copied()
                .filter(|&a| self.atoms[a].kind == crate::atom::Kind::Skill)
                .flat_map(move |a| self.atoms[a].content.iter().map(move |item| (a, item)))
                .filter(|(_, item)| self.item_is(item, place))
        };
        if let Some((a, _)) = items().find(|(_, item)| item_covers(item, &place.anchor)) {
            return Some(a);
        }
        let end = |item: &Content| match place.anchor {
            Anchor::Page(_) => last_page(item.range.as_deref().unwrap_or("")),
            Anchor::Seconds(_) => last_time(item.range.as_deref().unwrap_or("")),
            _ => None,
        };
        items().filter(|(_, item)| item_reaches(item, &place.anchor)).min_by_key(|(_, item)| end(item).unwrap_or(u32::MAX)).map(|(a, _)| a)
    }

    /// The skill a card belongs to: the first it requires, else the skill
    /// that teaches its first place in this lesson ([`Self::skill_teaching`]).
    /// The map draws a card's group on it and a unit lists the card.
    pub fn card_home(&self, memory: usize) -> Option<usize> {
        if let Some(&skill) = self.skills_of_memory(memory).first() {
            return Some(skill);
        }
        let card = self.atoms.get(memory)?.card.as_ref()?;
        card.places
            .iter()
            .filter(|(_, lesson)| lesson.is_none())
            .find_map(|(raw, _)| Place::parse(raw).and_then(|p| self.skill_teaching(&p)))
    }

    /// An explainer's vault path from a place's target (a name or a path).
    fn explainer_path(&self, target: &str) -> Option<String> {
        if target.contains('/') {
            return Some(target.to_owned());
        }
        self.page_named(target)
    }

    /// Whether a content item is the file or video a place points into.
    fn item_is(&self, item: &Content, place: &Place) -> bool {
        let source = item.source.trim();
        if place.target.starts_with("http") {
            return match (crate::library::youtube_id(source), crate::library::youtube_id(&place.target)) {
                (Some(a), Some(b)) => a == b,
                _ => source == place.target,
            };
        }
        if !source.starts_with("[[") {
            return false;
        }
        let target = link_target(source);
        let file = |t: &str| t.rsplit('/').next().unwrap_or(t).trim().to_lowercase();
        let matches =
            file(&target) == file(&place.target) || file(&target).trim_end_matches(".md") == file(&place.target).trim_end_matches(".md");
        matches && (item.kind != ContentKind::Explainer || place.is_explainer())
    }
}

/// Whether content item `i` of `atom` counts as done for the places it
/// teaches: marked done, or its skill set aside as known (`skipped`, by "I
/// already know this" or the tutor's `retire_atom` as known), whose items
/// the learner will never mark. A skill dropped from the plan has no note
/// left to count. Only cards' places (and stages after a place) use this:
/// the study progress, practices and the queue still go by the marks
/// (`Atom::content_marked`). November 5, 2026: Macklin's Japanese course
/// set aside Beginning Lessons 1–3 after a placement, and their ~270
/// vocabulary cards were never taught.
fn item_done(atom: &crate::atom::Atom, i: usize) -> bool {
    atom.content_marked(i) || atom.kind == crate::atom::Kind::Skill && atom.skipped.is_some()
}

/// Whether a content item's range names the anchor's page or time (from
/// its first to its last).
fn item_covers(item: &Content, anchor: &Anchor) -> bool {
    let range = item.range.as_deref().unwrap_or("");
    match anchor {
        Anchor::Page(page) => pages(range).is_some_and(|(first, last)| (first..=last).contains(page)),
        Anchor::Seconds(t) => times(range).is_some_and(|(first, last)| (first..=last).contains(t)),
        _ => false,
    }
}

/// Whether a content item marked done reaches an anchor: its range's last
/// page or time at or past it, or no range to say.
fn item_reaches(item: &Content, anchor: &Anchor) -> bool {
    let range = item.range.as_deref().unwrap_or("");
    match anchor {
        Anchor::Page(page) => last_page(range).is_none_or(|last| last >= *page),
        Anchor::Seconds(t) => last_time(range).is_none_or(|last| last >= *t),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_parse() {
        assert_eq!(Place::parse("[[Tobira 1.pdf#page=74]]"), Some(Place { target: "Tobira 1.pdf".into(), anchor: Anchor::Page(74) }));
        assert_eq!(
            Place::parse("\"[[Content/Verbs.html#ichidan|the verbs]]\""),
            Some(Place { target: "Content/Verbs.html".into(), anchor: Anchor::Section("ichidan".into()) })
        );
        assert_eq!(Place::parse("[[Notes]]"), Some(Place { target: "Notes".into(), anchor: Anchor::Whole }));
        assert_eq!(Place::parse("https://www.youtube.com/watch?v=TCH_1BHY58I&t=754").map(|p| p.anchor), Some(Anchor::Seconds(754)));
        assert_eq!(Place::parse("[[Lecture.mp4#t=12:34]]").map(|p| p.anchor), Some(Anchor::Seconds(754)));
        assert_eq!(Place::parse(""), None);
    }

    #[test]
    fn ranges_reach_pages_and_times() {
        assert_eq!(last_page("pp. 7–9"), Some(9));
        assert_eq!(last_page("§3.2, p. 74"), Some(74));
        assert_eq!(last_page("pages 70-80"), Some(80));
        assert_eq!(last_page("§3.2"), None);
        assert_eq!(last_time("01:48–32:17"), Some(32 * 60 + 17));
        assert_eq!(seconds_of("1:02:03"), Some(3723));
    }

    #[test]
    fn sections_end_by_reading_time() {
        let html = "<!doctype html><html><head><title>T</title></head><body><main><h1>T</h1><section id=\"one\"><h2>One</h2><p>a b c d e f g h i j</p></section><section id=\"two\"><h2>Two</h2><p>a b c d e f g h i j</p></section></main></body></html>";
        let ends = section_ends(html);
        let one = ends.iter().find(|(id, _)| id == "one").map(|(_, e)| *e).unwrap();
        let two = ends.iter().find(|(id, _)| id == "two").map(|(_, e)| *e).unwrap();
        assert!(one > 0.3 && one < 0.7, "{ends:?}");
        assert!((two - 1.).abs() < 1e-3, "{ends:?}");
    }
}
