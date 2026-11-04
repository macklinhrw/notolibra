//! Small per-server lifts: gopls's footer link, `Deprecated:` paragraphs and
//! `For example:` code; jdtls's `Source:` line; rust-analyzer's generic
//! substitutions and memory layout.

use crate::sections::deprecate;
use crate::text::{drop_prefix, leading_text, plain, trim, trim_end, trim_start};
use crate::{Block, Doc, Entry, Inline, Section, SectionKind};

/// gopls: `[\`fmt.Println\` on pkg.go.dev](…)` → `docs_link`; Go's
/// `Deprecated: …` paragraph → the banner; code right after a paragraph
/// ending in `For example:` → an Example section (the phrase is the label).
pub(crate) fn gopls(doc: &mut Doc, mut blocks: Vec<Block>) -> Vec<Block> {
    if let Some(i) = blocks.iter().rposition(|b| !matches!(b, Block::Rule))
        && let Block::Paragraph(p) = &blocks[i]
            && let [Inline::Link(link)] = trim(p.clone()).as_slice() {
                doc.docs_link = Some(link.clone());
                blocks.remove(i);
            }
    let mut out: Vec<Block> = Vec::new();
    let mut example: Option<usize> = None;
    let mut lifting = false;
    for block in blocks {
        match block {
            Block::Code(code) if lifting || out.last().is_some_and(ends_with_example_phrase) => {
                if !lifting
                    && let Some(Block::Paragraph(p)) = out.pop()
                        && let Some(p) = strip_example_phrase(p) {
                            out.push(Block::Paragraph(p));
                        }
                let s = *example.get_or_insert_with(|| {
                    doc.sections.push(Section { kind: SectionKind::Example, entries: Vec::new(), blocks: Vec::new() });
                    doc.sections.len() - 1
                });
                doc.sections[s].blocks.push(Block::Code(code));
                lifting = true;
            }
            Block::Paragraph(p) if leading_text(&trim_start(p.clone())).starts_with("Deprecated: ") => {
                let rest = trim_start(drop_prefix(trim_start(p), "Deprecated: ".len()));
                deprecate(doc, None, vec![Block::Paragraph(rest)], &mut out);
                lifting = false;
            }
            other => {
                lifting = false;
                out.push(other);
            }
        }
    }
    out
}

const EXAMPLE_PHRASES: [&str; 5] = ["for example:", "examples:", "example:", "for instance:", "e.g.:"];

fn ends_with_example_phrase(block: &Block) -> bool {
    let Block::Paragraph(p) = block else { return false };
    let text = plain(p).trim_end().to_lowercase();
    EXAMPLE_PHRASES.iter().any(|phrase| text.ends_with(phrase))
}

/// The paragraph without its closing `For example:`, or `None` if nothing is left.
fn strip_example_phrase(p: Vec<Inline>) -> Option<Vec<Inline>> {
    let mut p = trim_end(p);
    if let Some(Inline::Text(t)) = p.last_mut() {
        let found = EXAMPLE_PHRASES.iter().find_map(|phrase| {
            let cut = t.len().checked_sub(phrase.len())?;
            (t.is_char_boundary(cut) && t[cut..].eq_ignore_ascii_case(phrase)).then_some(cut)
        });
        if let Some(cut) = found {
            t.truncate(cut);
        }
    }
    let p = trim(p);
    (!crate::text::is_blank(&p)).then_some(p)
}

/// jdtls: the closing `Source: *Java 21 (module: java.base)*` → `provided_by`.
pub(crate) fn jdtls(doc: &mut Doc, mut blocks: Vec<Block>) -> Vec<Block> {
    if let Some(i) = blocks.iter().rposition(|b| !matches!(b, Block::Rule))
        && let Block::Paragraph(p) = &blocks[i] {
            let text = plain(p);
            if let Some(source) = text.trim().strip_prefix("Source:") {
                doc.provided_by = Some(source.trim().to_string());
                blocks.remove(i);
            }
        }
    blocks
}

/// rust-analyzer: `` `T` = `i32`, `A` = `Global` `` (the generics this use
/// substitutes) → Type parameters; `size = 24, align = 0x8` → Layout.
pub(crate) fn rust_analyzer(doc: &mut Doc, blocks: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::new();
    for block in blocks {
        if let Block::Paragraph(p) = &block {
            if let Some(entries) = substitutions(p) {
                doc.sections.push(Section { kind: SectionKind::TypeParameters, entries, blocks: Vec::new() });
                continue;
            }
            let text = plain(p);
            if ["size = ", "offset = ", "align = "].iter().any(|s| text.starts_with(s)) {
                doc.sections.push(Section { kind: SectionKind::Other("Layout".into()), entries: Vec::new(), blocks: vec![block] });
                continue;
            }
        }
        out.push(block);
    }
    out
}

fn substitutions(p: &[Inline]) -> Option<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut i = 0;
    while i < p.len() {
        let (Some(Inline::Code(name)), Some(Inline::Text(eq)), Some(Inline::Code(ty))) = (p.get(i), p.get(i + 1), p.get(i + 2)) else { return None };
        if eq.trim() != "=" {
            return None;
        }
        entries.push(Entry { name: Some(name.clone()), ty: Some(ty.clone()), tags: Vec::new(), description: Vec::new() });
        i += 3;
        match p.get(i) {
            None => break,
            Some(Inline::Text(sep)) if sep.trim() == "," => i += 1,
            _ => return None,
        }
    }
    (!entries.is_empty()).then_some(entries)
}
