//! A PDF's highlights note: the note the pane keeps its highlights in, as
//! the ebook reader keeps a book's (`epub::book_note`). Macklin, October
//! 24, 2026: highlights go to "a connected note with highlights for the
//! PDF", created automatically, instead of the clipboard.
//!
//! The note is `<Books folder>/<PDF title>/<PDF title>.md`, created on the
//! first highlight, and names its PDF with a `pdf:` property (as a book
//! note names its book with `book:`), which is how the pane finds it
//! again wherever it has been moved. It starts in the shape of Macklin's
//! paper notes: a `## Notes` section with an empty item to write in, then
//! `## Highlights`. Each highlight is a top-level list item of the
//! Highlights section (the whole note when it has none, and one is added
//! for the first highlight) in the default copy format, `- “quote”
//! ([[/x.pdf#page=…&selection=…&color=…|p.N]])`, kept in document order; an
//! area is its link alone. Lines indented under an item (a comment) belong
//! to it. Everything else in the note is left alone, and every edit is a
//! line splice.

use super::links::{self, Location};
use note_model::rename::decode_uri_component;

/// The property naming the PDF.
pub const PROPERTY: &str = "pdf";

/// The heading highlights go under.
const HEADING: &str = "## Highlights";

/// A new note's text: the property, a Notes section with an empty item,
/// and the Highlights section.
pub fn template(pdf: &str) -> String {
    let link = format!("[[/{pdf}]]");
    format!("---\n{PROPERTY}: {}\n---\n\n## Notes\n- \n\n{HEADING}\n", serde_json::Value::from(link))
}

/// A heading line's level (`## x` is 2).
fn heading_level(line: &str) -> Option<usize> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level)
}

/// The Highlights section: its heading's line and the line after its last
/// (the next heading of its level or above, or the end).
fn section(lines: &[&str], from: usize) -> Option<(usize, usize)> {
    let heading = (from..lines.len())
        .find(|&i| heading_level(lines[i]).is_some() && lines[i].trim_start_matches('#').trim().eq_ignore_ascii_case("highlights"))?;
    let level = heading_level(lines[heading])?;
    let end = (heading + 1..lines.len()).find(|&i| heading_level(lines[i]).is_some_and(|l| l <= level)).unwrap_or(lines.len());
    Some((heading, end))
}

/// The first line after the properties.
fn body_start(lines: &[&str]) -> usize {
    if lines.first() == Some(&"---")
        && let Some(end) = lines.iter().skip(1).position(|line| *line == "---")
    {
        return end + 2;
    }
    0
}

/// An item with nothing written in it yet (`-` or `- `).
fn empty_item(line: &str) -> bool {
    matches!(line.trim_end(), "-" | "*")
}

/// A highlight's list item.
pub fn entry(pdf: &str, location: &Location, text: &str, page_label: Option<&str>) -> String {
    format!("- {}", links::quote_line(pdf, location, &one_line(text), page_label))
}

/// A location's identity in the note: page, selection and area, whatever
/// the colour.
fn key(location: &Location) -> String {
    links::location_key(location)
}

/// Where a location sits in the document: page, then the passage's first
/// item and offset; areas after the passages of their page, top first.
fn order(location: &Location) -> (u32, u8, u32, u32, i64) {
    match (location.selection, location.rect) {
        (Some(s), _) => (location.page, 0, s[0], s[1], 0),
        (None, Some(r)) => (location.page, 1, 0, 0, -(r[3] * 100.).round() as i64),
        (None, None) => (location.page, 2, 0, 0, 0),
    }
}

/// One highlight item: its lines `start..end` and its location (colour
/// included, as written).
struct Item {
    start: usize,
    end: usize,
    location: Location,
}

/// The fragment of the first link in `line` whose target is `pdf`, and
/// that link's byte range in the line.
fn link_fragment<'a>(line: &'a str, pdf: &str) -> Option<(&'a str, std::ops::Range<usize>)> {
    let mut from = 0;
    while let Some(open) = line[from..].find("[[").map(|at| at + from) {
        let close = line[open..].find("]]").map(|at| at + open)?;
        let inner = &line[open + 2..close];
        let target = inner.split('|').next().unwrap_or(inner);
        if let Some(hash) = target.find('#') {
            let path = decode_uri_component(&target[..hash]).unwrap_or_else(|| target[..hash].to_owned());
            if path.trim_start_matches('/') == pdf {
                let start = open + 2 + hash + 1;
                return Some((&line[start..open + 2 + target.len()], start..open + 2 + target.len()));
            }
        }
        from = close + 2;
    }
    None
}

fn items(lines: &[&str], pdf: &str) -> Vec<Item> {
    let mut out = Vec::new();
    // The Highlights section's, or the whole body's.
    let start = body_start(lines);
    let (mut at, end) = section(lines, start).map_or((start, lines.len()), |(heading, end)| (heading + 1, end));
    while at < end {
        let line = lines[at];
        let start = at;
        at += 1;
        if !line.starts_with("- ") {
            continue;
        }
        let Some((fragment, _)) = link_fragment(line, pdf) else { continue };
        let location = links::location(fragment);
        if location.selection.is_none() && location.rect.is_none() {
            continue;
        }
        while at < end && (lines[at].starts_with(' ') || lines[at].starts_with('\t')) {
            at += 1;
        }
        out.push(Item { start, end: at, location });
    }
    out
}

fn split(markdown: &str) -> Vec<&str> {
    markdown.strip_suffix('\n').unwrap_or(markdown).split('\n').collect()
}

fn join(lines: Vec<String>) -> String {
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// Adds a highlight in document order; one already there for the same
/// passage or area changes colour instead.
pub fn add(markdown: &str, pdf: &str, location: &Location, entry: &str) -> String {
    let lines = split(markdown);
    let found = items(&lines, pdf);
    if found.iter().any(|item| key(&item.location) == key(location)) {
        return set_color(markdown, pdf, location, location.color.as_deref());
    }
    let mut out: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    let at = match found.iter().find(|item| order(&item.location) > order(location)) {
        Some(later) => later.start,
        None => match found.last() {
            Some(last) => last.end,
            None => match section(&lines, body_start(&lines)) {
                // The first: at the end of the Highlights section, before
                // its trailing blank lines and empty items.
                Some((heading, end)) => {
                    let mut at = end;
                    while at > heading + 1 && (lines[at - 1].trim().is_empty() || empty_item(lines[at - 1])) {
                        at -= 1;
                    }
                    at
                }
                // No section yet: one at the end of the note.
                None => {
                    while out.last().is_some_and(|line| line.trim().is_empty()) {
                        out.pop();
                    }
                    if out.len() > body_start(&lines) {
                        out.push(String::new());
                    }
                    out.push(HEADING.to_owned());
                    out.len()
                }
            },
        },
    };
    out.insert(at, entry.to_owned());
    join(out)
}

/// Sets (or, with `None`, removes) the colour of the item for `location`.
pub fn set_color(markdown: &str, pdf: &str, location: &Location, color: Option<&str>) -> String {
    let lines = split(markdown);
    let Some(item) = items(&lines, pdf).into_iter().find(|item| key(&item.location) == key(location)) else { return markdown.to_owned() };
    let line = lines[item.start];
    let Some((fragment, range)) = link_fragment(line, pdf) else { return markdown.to_owned() };
    let mut params: Vec<&str> = fragment.split('&').filter(|param| !param.starts_with("color=")).collect();
    let encoded =
        color.filter(|c| links::pdf_color(Some(c)).is_some()).map(|c| format!("color={}", note_model::rename::encode_uri_component(c)));
    if let Some(encoded) = &encoded {
        params.push(encoded);
    }
    let changed = format!("{}{}{}", &line[..range.start], params.join("&"), &line[range.end..]);
    let mut out: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    out[item.start] = changed;
    join(out)
}

/// Removes the item for `location`, with its indented lines.
pub fn remove(markdown: &str, pdf: &str, location: &Location) -> String {
    let lines = split(markdown);
    let Some(item) = items(&lines, pdf).into_iter().find(|item| key(&item.location) == key(location)) else { return markdown.to_owned() };
    let mut out: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    out.drain(item.start..item.end);
    join(out)
}

/// A passage's text on one line, as a quote reads: lines joined with a
/// space, and a word hyphenated across a line break joined again
/// ("se-\nquencing" → "sequencing") when the joined word is a word; a
/// compound broken at its hyphen ("well-\nstructured") keeps it.
pub fn one_line(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect();
    let mut out = String::new();
    for line in lines {
        if out.is_empty() {
            out.push_str(line);
            continue;
        }
        let head: String = out.chars().rev().skip(1).take_while(|c| c.is_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
        let tail: String = line.chars().take_while(|c| c.is_alphabetic()).collect();
        let hyphenated = out.ends_with('-') && !head.is_empty() && tail.chars().next().is_some_and(char::is_lowercase);
        if hyphenated {
            if is_word(&format!("{head}{tail}")) {
                out.pop();
            }
            out.push_str(line);
        } else {
            out.push(' ');
            out.push_str(line);
        }
    }
    out
}

/// Whether the system's spelling dictionary knows `word`.
#[cfg(target_os = "macos")]
fn is_word(word: &str) -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSRange, NSString};
    let string = NSString::from_str(word);
    // SAFETY: NSSpellChecker's shared checker answers on any thread for a
    // plain spelling check; nil is checked.
    unsafe {
        let checker: Option<Retained<AnyObject>> = msg_send![class!(NSSpellChecker), sharedSpellChecker];
        let Some(checker) = checker else { return true };
        let range: NSRange = msg_send![&*checker, checkSpellingOfString: &*string, startingAt: 0isize];
        range.length == 0
    }
}

#[cfg(not(target_os = "macos"))]
fn is_word(_: &str) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const PDF: &str = "Papers/A paper.pdf";

    fn at(page: u32, selection: [u32; 4], color: Option<&str>) -> Location {
        Location { page, selection: Some(selection), rect: None, color: color.map(str::to_owned) }
    }

    #[test]
    fn highlights_go_in_document_order() {
        let mut note = template(PDF);
        assert_eq!(note, "---\npdf: \"[[/Papers/A paper.pdf]]\"\n---\n\n## Notes\n- \n\n## Highlights\n");
        let second = at(2, [4, 0, 6, 3], Some("Yellow"));
        note = add(&note, PDF, &second, &entry(PDF, &second, "Second\npassage", Some("12")));
        let first = at(1, [7, 2, 7, 9], Some("Red"));
        note = add(&note, PDF, &first, &entry(PDF, &first, "First", None));
        let area = Location { page: 1, rect: Some([10., 20., 100., 200.]), ..Default::default() };
        note = add(&note, PDF, &area, &entry(PDF, &area, "", None));
        assert_eq!(
            note,
            "---\npdf: \"[[/Papers/A paper.pdf]]\"\n---\n\n## Notes\n- \n\n## Highlights\n\
             - “First” ([[/Papers/A%20paper.pdf#page=1&selection=7,2,7,9&color=Red|p.1]])\n\
             - [[/Papers/A%20paper.pdf#page=1&rect=10,20,100,200|p.1]]\n\
             - “Second passage” ([[/Papers/A%20paper.pdf#page=2&selection=4,0,6,3&color=Yellow|p.12]])\n"
        );
        // The same passage again only changes its colour.
        let again = at(1, [7, 2, 7, 9], Some("Note"));
        let recoloured = add(&note, PDF, &again, &entry(PDF, &again, "First", None));
        assert!(recoloured.contains("selection=7,2,7,9&color=Note|p.1"), "{recoloured}");
        assert_eq!(recoloured.lines().count(), note.lines().count());
        // Removing takes its comment with it and leaves the rest.
        let commented = note.replace("|p.1]])\n- [[", "|p.1]])\n  - why this matters\n- [[");
        let removed = remove(&commented, PDF, &first);
        assert!(!removed.contains("First") && !removed.contains("why this matters"), "{removed}");
        assert!(removed.contains("Second passage"));
        // No colour: the parameter goes.
        let plain = set_color(&note, PDF, &first, None);
        assert!(plain.contains("selection=7,2,7,9|p.1"), "{plain}");
    }

    #[test]
    fn highlights_stay_in_their_section() {
        // A paper note's shape: notes (one linking a passage), highlights
        // ending in an empty item, then another section.
        let note = "---\npdf: \"[[/Papers/A paper.pdf]]\"\n---\n\n## Notes\n- see [[/Papers/A%20paper.pdf#page=9&selection=1,0,1,4|p.9]]\n- \n\n## Highlights\n- “Later” ([[/Papers/A%20paper.pdf#page=5&selection=3,0,3,5|p.5]])\n- \n\n## Questions\n- why?\n";
        let early = at(2, [1, 0, 1, 4], None);
        let added = add(note, PDF, &early, &entry(PDF, &early, "Early", None));
        assert!(added.contains("## Highlights\n- “Early” ([[/Papers/A%20paper.pdf#page=2&selection=1,0,1,4|p.2]])\n- “Later”"), "{added}");
        let late = at(7, [1, 0, 1, 4], None);
        let added = add(note, PDF, &late, &entry(PDF, &late, "Late", None));
        assert!(
            added.contains("|p.5]])\n- “Late” ([[/Papers/A%20paper.pdf#page=7&selection=1,0,1,4|p.7]])\n- \n\n## Questions"),
            "{added}"
        );
        // The note's own link to page 9 isn't a highlight.
        let nine = at(9, [1, 0, 1, 4], None);
        assert_eq!(remove(note, PDF, &nine), note);
        // An empty section takes the first before its empty item.
        let empty = "## Highlights\n- \n\n## After\n";
        let first = at(1, [0, 0, 0, 3], None);
        assert_eq!(add(empty, PDF, &first, "- x"), "## Highlights\n- x\n- \n\n## After\n");
        // No section: one at the end, the rest kept.
        let bare = "---\npdf: \"[[/Papers/A paper.pdf]]\"\n---\n\nMy thoughts.\n";
        assert_eq!(add(bare, PDF, &first, "- x"), "---\npdf: \"[[/Papers/A paper.pdf]]\"\n---\n\nMy thoughts.\n\n## Highlights\n- x\n");
    }

    #[test]
    fn quotes_rejoin_hyphenated_words() {
        assert_eq!(one_line("This se-\nquencing respects"), "This sequencing respects");
        assert_eq!(one_line("a synthesis demand-\ning cross-component"), "a synthesis demanding cross-component");
        assert_eq!(one_line("one\ntwo\n\nthree"), "one two three");
        #[cfg(target_os = "macos")]
        assert_eq!(one_line("assuming well-\nstructured inputs"), "assuming well-structured inputs");
    }
}
