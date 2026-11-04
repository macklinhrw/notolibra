//! A note cut into passages for embedding: blocks separated by blank lines
//! (a fenced code block stays whole), gathered up to about [`TARGET`]
//! bytes, a block longer than [`HARD`] cut at line ends. A heading starts a
//! new passage, and each passage begins with the path of headings above it
//! ("Setup › Fonts"), so a passage under a heading carries its subject.
//! The properties header is left out. Each passage keeps its byte range in
//! the note, so a hit can open the note there.

use note_model::frontmatter::inspect_frontmatter;

/// Bumped when passages change, so stores embed again.
pub const VERSION: u32 = 1;

/// Bytes per passage, about 300 tokens.
pub const TARGET: usize = 1200;
/// A block longer than this is cut.
pub const HARD: usize = 2400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// The passage's byte range in the note.
    pub start: usize,
    pub end: usize,
    /// What is embedded: the headings above, then the passage's text.
    pub text: String,
}

/// A block of the note: its range and whether it is a one-line heading.
struct Block {
    start: usize,
    end: usize,
    heading: Option<(usize, String)>,
}

fn blocks(content: &str, from: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = from;
    let mut fence: Option<&str> = None;
    let mut at = from;
    for line in content[from..].split_inclusive('\n') {
        let line_start = at;
        at += line.len();
        let trimmed = line.trim();
        if let Some(marker) = fence {
            if trimmed.starts_with(marker) {
                fence = None;
            }
            end = at;
            continue;
        }
        if trimmed.is_empty() {
            if let Some(s) = start.take() {
                out.push(block(content, s, end));
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
        }
        start.get_or_insert(line_start);
        end = at;
    }
    if let Some(s) = start {
        out.push(block(content, s, end));
    }
    out
}

fn block(content: &str, start: usize, end: usize) -> Block {
    let text = content[start..end].trim();
    let heading = (!text.contains('\n'))
        .then(|| {
            let level = text.bytes().take_while(|&b| b == b'#').count();
            (1..=6).contains(&level).then(|| text[level..].strip_prefix(' ').map(|t| (level, t.trim().to_owned()))).flatten()
        })
        .flatten();
    Block { start, end, heading }
}

/// The note's passages; a note with no text has one empty passage, so its
/// title is still embedded.
pub fn passages(content: &str) -> Vec<Passage> {
    let from = inspect_frontmatter(content).body_start().unwrap_or(0);
    let mut out = Vec::new();
    let mut heads: Vec<(usize, String)> = Vec::new();
    let mut run: Vec<(usize, usize)> = Vec::new();
    let flush = |run: &mut Vec<(usize, usize)>, heads: &[(usize, String)], out: &mut Vec<Passage>| {
        let (Some(&(start, _)), Some(&(_, end))) = (run.first(), run.last()) else { return };
        let body: Vec<&str> = run.iter().map(|&(s, e)| content[s..e].trim()).collect();
        let path = heads.iter().map(|(_, h)| h.as_str()).collect::<Vec<_>>().join(" › ");
        let text = if path.is_empty() { body.join("\n\n") } else { format!("{path}\n{}", body.join("\n\n")) };
        out.push(Passage { start, end, text });
        run.clear();
    };
    for b in blocks(content, from) {
        if let Some((level, title)) = b.heading {
            flush(&mut run, &heads, &mut out);
            heads.retain(|(l, _)| *l < level);
            heads.push((level, title));
            continue;
        }
        let (mut s, e) = (b.start, b.end);
        while e - s > HARD {
            let window = &content[s..floor(content, s + HARD)];
            let cut = window.rfind('\n').filter(|&i| i > HARD / 2).map_or(window.len(), |i| i + 1);
            flush(&mut run, &heads, &mut out);
            run.push((s, s + cut));
            flush(&mut run, &heads, &mut out);
            s += cut;
        }
        let size: usize = run.iter().map(|&(a, b)| b - a).sum();
        if size + (e - s) > TARGET {
            flush(&mut run, &heads, &mut out);
        }
        if e > s {
            run.push((s, e));
        }
    }
    flush(&mut run, &heads, &mut out);
    if out.is_empty() {
        out.push(Passage { start: from, end: from, text: String::new() });
    }
    out
}

/// The nearest char boundary at or below `at`.
fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_lead_passages_and_ranges_point_into_the_note() {
        let note = "---\ntags: [x]\n---\n# Trip\n\nIntro line.\n\n## Food\n\nSushi first.\n\nRamen later.\n\n## Money\n\nBring cash.\n";
        let p = passages(note);
        let texts: Vec<&str> = p.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Trip\nIntro line.", "Trip › Food\nSushi first.\n\nRamen later.", "Trip › Money\nBring cash."]);
        assert_eq!(&note[p[1].start..p[1].end].trim(), &"Sushi first.\n\nRamen later.");
    }

    #[test]
    fn fenced_code_stays_whole_and_long_blocks_are_cut() {
        let note = "```py\na = 1\n\nb = 2\n```\n";
        assert_eq!(passages(note).len(), 1);
        let long = "word ".repeat(1000);
        let p = passages(&long);
        assert!(p.len() >= 2 && p.iter().all(|p| p.end - p.start <= HARD));
        assert_eq!(p.last().unwrap().end, long.len());
    }

    #[test]
    fn an_empty_note_has_one_empty_passage() {
        assert_eq!(passages("---\na: 1\n---\n").len(), 1);
        assert_eq!(passages("").len(), 1);
    }
}
