//! JSDoc tags as tsgo and typescript-language-server send them: one
//! paragraph per tag, starting with the tag in emphasis (`*@param*` from
//! tsgo, `_@param_` from typescript-language-server), then the name in
//! code and ` - ` or ` — ` before the text:
//!
//! ```text
//! *@param* `a` - The first number.
//! *@returns* — The sum of `a` and `b`.
//! *@example*
//! ```ts …```
//! *@throws* — {RangeError} When a result overflows.
//! ```
//!
//! Blocks after a tag that aren't tags belong to it (an example's code).

use crate::sections::deprecate;
use crate::text::{capitalize, drop_prefix, drop_separator, join_soft, leading_text, lines, paragraph, trim, trim_start};
use crate::{Block, Doc, Entry, Inline, Section, SectionKind};

/// Where blocks after a tag go.
enum Current {
    Entry(usize, usize),
    Section(usize),
    Deprecated,
}

fn tag_of(inlines: &[Inline]) -> Option<String> {
    let Some(Inline::Emphasis(inner)) = inlines.first() else { return None };
    let [Inline::Text(t)] = inner.as_slice() else { return None };
    let tag = t.strip_prefix('@')?;
    (!tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric())).then(|| tag.to_string())
}

/// Lifts tag paragraphs out of `blocks` into `doc`; returns the rest.
pub(crate) fn lift(doc: &mut Doc, blocks: Vec<Block>) -> Vec<Block> {
    let mut body = Vec::new();
    let mut sections: Vec<Section> = Vec::new();
    let mut current: Option<Current> = None;
    for block in blocks {
        let tag = match &block {
            Block::Paragraph(p) => tag_of(p),
            _ => None,
        };
        let Some(tag) = tag else {
            match &current {
                None => body.push(block),
                Some(Current::Entry(s, e)) => sections[*s].entries[*e].description.push(block),
                Some(Current::Section(s)) => sections[*s].blocks.push(block),
                Some(Current::Deprecated) => deprecate(doc, None, vec![block], &mut body),
            }
            continue;
        };
        let Block::Paragraph(p) = block else { unreachable!() };
        let rest = trim_start(p[1..].to_vec());
        current = Some(apply(doc, &mut sections, &tag, rest, &mut body));
    }
    doc.sections.extend(sections);
    body
}

fn section(sections: &mut Vec<Section>, kind: SectionKind) -> usize {
    match sections.iter().position(|s| s.kind == kind) {
        Some(i) => i,
        None => {
            sections.push(Section { kind, entries: Vec::new(), blocks: Vec::new() });
            sections.len() - 1
        }
    }
}

/// The tag's text as blocks (its lines reflowed).
fn text_blocks(rest: Vec<Inline>) -> Vec<Block> {
    paragraph(join_soft(&lines(&rest))).into_iter().collect()
}

/// A leading name: `` `a` `` (tsgo), or a word (`a`, JSDoc's `[a=1]`).
fn take_name(rest: Vec<Inline>) -> (Option<String>, Vec<Inline>) {
    let rest = trim_start(rest);
    match rest.first() {
        Some(Inline::Code(name)) => (Some(name.clone()), rest[1..].to_vec()),
        Some(Inline::Text(t)) => {
            let word: String = t.split_whitespace().next().unwrap_or("").to_string();
            if word.is_empty() || matches!(word.as_str(), "-" | "—" | "–") {
                return (None, rest);
            }
            let name = word.trim_start_matches('[').trim_end_matches(']').split('=').next().unwrap_or("").to_string();
            let n = word.len();
            (Some(name).filter(|n| !n.is_empty()), drop_prefix(rest, n))
        }
        _ => (None, rest),
    }
}

/// A `{Type}` at the start of the text.
fn take_braced_type(rest: Vec<Inline>) -> (Option<String>, Vec<Inline>) {
    let lead = leading_text(&rest);
    if let Some(inner) = lead.strip_prefix('{')
        && let Some(close) = inner.find('}') {
            let ty = inner[..close].trim().to_string();
            return (Some(ty).filter(|t| !t.is_empty()), trim_start(drop_prefix(rest, close + 2)));
        }
    (None, rest)
}

fn apply(doc: &mut Doc, sections: &mut Vec<Section>, tag: &str, rest: Vec<Inline>, body: &mut Vec<Block>) -> Current {
    let lower = tag.to_ascii_lowercase();
    match lower.as_str() {
        "param" | "arg" | "argument" | "template" | "typeparam" | "prop" | "property" => {
            let kind = match lower.as_str() {
                "template" | "typeparam" => SectionKind::TypeParameters,
                "prop" | "property" => SectionKind::Other("Properties".into()),
                _ => SectionKind::Parameters,
            };
            let (ty, rest) = take_braced_type(trim_start(rest));
            let (name, rest) = take_name(rest);
            let s = section(sections, kind);
            sections[s].entries.push(Entry { name, ty, tags: Vec::new(), description: text_blocks(drop_separator(rest)) });
            Current::Entry(s, sections[s].entries.len() - 1)
        }
        "returns" | "return" | "yields" | "yield" => {
            let kind = if lower.starts_with('y') { SectionKind::Yields } else { SectionKind::Returns };
            let (ty, rest) = take_braced_type(drop_separator(rest));
            let s = section(sections, kind);
            sections[s].entries.push(Entry { name: None, ty, tags: Vec::new(), description: text_blocks(rest) });
            Current::Entry(s, sections[s].entries.len() - 1)
        }
        "throws" | "throw" | "exception" => {
            let (ty, rest) = take_braced_type(drop_separator(rest));
            let s = section(sections, SectionKind::Raises);
            sections[s].entries.push(Entry { name: None, ty, tags: Vec::new(), description: text_blocks(rest) });
            Current::Entry(s, sections[s].entries.len() - 1)
        }
        "deprecated" => {
            let content = text_blocks(drop_separator(rest));
            if doc.deprecated.is_none() {
                doc.deprecated = Some(Vec::new());
            }
            deprecate(doc, None, content, body);
            Current::Deprecated
        }
        "example" => {
            let s = section(sections, SectionKind::Example);
            // tsgo's caption: `*@example* — Adding numbers`.
            sections[s].blocks.extend(text_blocks(drop_separator(rest)));
            Current::Section(s)
        }
        other => {
            let kind = match other {
                "see" => SectionKind::SeeAlso,
                "remarks" | "note" => SectionKind::Note,
                "default" | "defaultvalue" => SectionKind::Other("Default".into()),
                _ => SectionKind::Other(capitalize(tag)),
            };
            let s = section(sections, kind);
            sections[s].blocks.extend(text_blocks(drop_separator(trim(rest))));
            Current::Section(s)
        }
    }
}
