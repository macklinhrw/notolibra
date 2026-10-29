//! A section's text as sentences to read aloud, each with its EPUB CFI so
//! the reader can mark it and turn to it while it is spoken.
//!
//! Each inline root (a paragraph, a heading, a list item) is read on its
//! own, split into sentences as Paradee's front end splits them
//! (`tts::text::sentence_ranges`), from its laid-out text: what the page
//! shows, generated text included, soft hyphens and joiners left out.

use crate::book::Book;
use crate::dom::ChapterDom;
use crate::text_map::layout_text;
use blitz_dom::NodeId;
use epub::cfi::{self, Boundary};

/// A sentence and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    /// A range CFI (with the spine step).
    pub cfi: String,
    pub text: String,
}

impl Book {
    /// Section `section`'s sentences to its end, from `from` (a CFI in it;
    /// its start, at the beginning of the word it falls in) or from the
    /// section's start.
    pub fn speech(&mut self, section: usize, from: Option<&str>) -> Vec<Spoken> {
        let base = match self.package.sections.get(section) {
            Some(s) => s.cfi.clone(),
            None => return Vec::new(),
        };
        let start = from.and_then(|value| {
            let (spine, local) = self.package.resolve_cfi(&cfi::collapse_str(value, false))?;
            (self.section_of(spine)? == section).then_some(local)
        });
        let Some(chapter) = self.chapter(section) else { return Vec::new() };
        // Where to begin: an inline root and a byte in its laid-out text.
        let begin: Option<(NodeId, usize)> = start.and_then(|local| {
            let (boundary, _) = cfi::to_range(&ChapterDom(&chapter.doc), &local)?;
            let (node, unit) = chapter.text_boundary(boundary, true)?;
            chapter.layout_offset(node, unit)
        });
        let mut roots: Vec<(usize, NodeId)> = chapter.roots.iter().filter(|r| !r.lines.is_empty()).map(|r| (chapter.order.get(&r.node).copied().unwrap_or(usize::MAX), r.node)).collect();
        roots.sort();
        if let Some((root, _)) = begin {
            let first = chapter.order.get(&root).copied().unwrap_or(0);
            roots.retain(|&(order, _)| order >= first);
        }
        let mut out = Vec::new();
        for (_, root) in roots {
            let (Some(text), Some(map)) = (layout_text(&chapter.doc, root), chapter.maps.get(&root)) else { continue };
            let skip_to = match begin {
                Some((first, byte)) if first == root => {
                    // Back to the start of the word.
                    let byte = byte.min(text.len());
                    text[..byte].char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(at, c)| at + c.len_utf8())
                }
                _ => 0,
            };
            for (a, b) in tts::text::sentence_ranges(text) {
                if b <= skip_to {
                    continue;
                }
                let a = a.max(skip_to);
                let spoken: String = text[a..b].chars().filter(|c| !matches!(c, '\u{AD}' | '\u{2060}' | '\u{FFFC}')).collect();
                if !spoken.chars().any(char::is_alphanumeric) {
                    continue;
                }
                let (Some(start), Some(end)) = (map.to_dom(a), map.to_dom(b)) else { continue };
                // Generated text (list markers, counters) has no DOM; its
                // sentence maps onto the root's first text.
                if start == end {
                    continue;
                }
                let local = cfi::from_range(&ChapterDom(&chapter.doc), Boundary { node: start.0, offset: start.1 }, Boundary { node: end.0, offset: end.1 });
                out.push(Spoken { cfi: cfi::join_indir(&[&base, &local]), text: tts::text::collapse(spoken.trim()) });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::book::{Book, system_fonts};
    use crate::chapter::Layout;

    fn layout() -> Layout {
        Layout { column_width: 600., column_height: 800., scale: 1., before_css: String::new(), after_css: String::new(), bionic: None, dark: false, container: (600., 800.) }
    }

    #[test]
    fn sentences_carry_cfis_that_resolve_to_their_text() {
        let _ = system_fonts();
        let dir = std::env::temp_dir().join(format!("epub-speech-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("book.epub");
        crate::fixture::write(&path).unwrap();
        let (package, files, sizes) = crate::open(&path).unwrap();
        let mut book = Book::new(package, files, sizes, layout(), 1);
        let section = (0..book.section_count()).find(|&s| book.speech(s, None).len() > 3).expect("a section with sentences");
        let all = book.speech(section, None);
        assert!(all.iter().all(|s| !s.text.is_empty() && s.cfi.starts_with("epubcfi(")));
        // Each CFI covers its sentence's text.
        let place = book.resolve(&crate::Target::Cfi(all[2].cfi.clone())).unwrap();
        assert_eq!(place.section, section);
        let rects = book.range_rects(place, std::slice::from_ref(&all[2].cfi));
        assert_eq!(rects.len(), 1);
        // From the third sentence's start: it and what follows.
        let from = book.speech(section, Some(&all[2].cfi));
        assert_eq!(from.first().map(|s| &s.text), Some(&all[2].text));
        assert_eq!(from.len(), all.len() - 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
