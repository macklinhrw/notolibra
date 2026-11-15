//! The pipeline: reply shapes to parts, parts to blocks, then the signature,
//! the server's own conventions, generic sections, the summary, and tidying.

use serde_json::Value;

use crate::convert::{self, SOFT, dedent};
use crate::text::{indented, lines, plain};
use crate::{
    Block, CodeBlock, Doc, Inline, Section, SectionKind, Source, cap, clangd, python, sections, servers, signature, tidy, typescript,
};

/// One piece of a reply.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Part {
    Markdown(String),
    Plain(String),
    /// A `MarkedString` `{language, value}`: a code block.
    Code {
        language: String,
        text: String,
    },
}

impl Part {
    pub(crate) fn len(&self) -> usize {
        match self {
            Part::Markdown(t) | Part::Plain(t) => t.len(),
            Part::Code { text, .. } => text.len(),
        }
    }
}

/// A hover's `contents` as parts: `MarkupContent` keeps its kind, a
/// `MarkedString` string is Markdown, `{language, value}` is code, and an
/// array (jdtls) is each of its items in order.
pub(crate) fn hover_parts(contents: &Value, out: &mut Vec<Part>) {
    match contents {
        Value::String(s) => out.push(Part::Markdown(s.clone())),
        Value::Array(items) => {
            for item in items {
                hover_parts(item, out);
            }
        }
        Value::Object(map) => {
            let value = map.get("value").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(kind) = map.get("kind").and_then(Value::as_str) {
                out.push(if kind == "plaintext" { Part::Plain(value) } else { Part::Markdown(value) });
            } else if let Some(language) = map.get("language").and_then(Value::as_str) {
                out.push(if language == "markdown" {
                    Part::Markdown(value)
                } else {
                    Part::Code { language: language.to_string(), text: value }
                });
            } else if map.contains_key("value") {
                out.push(Part::Markdown(value));
            }
        }
        _ => {}
    }
}

pub(crate) fn lift(parts: Vec<Part>, source: Source, language: &str) -> Doc {
    let parts = cap::cap_parts(parts, cap::LIMIT);
    let mut blocks = Vec::new();
    for part in parts {
        match part {
            Part::Code { language: label, text } => {
                let text = dedent(&text);
                blocks.push(Block::Code(CodeBlock { language: convert::code_language(&label, &text, language), text }));
            }
            Part::Markdown(text) => blocks.extend(convert::parse(&text.replace("\r\n", "\n"), language)),
            Part::Plain(text) => plain_blocks(&text.replace("\r\n", "\n"), source, language, &mut blocks),
        }
    }

    let mut doc = Doc::default();
    signature::take(&mut doc, &mut blocks, source);
    let mut blocks = match source {
        Source::Clangd => clangd::lift(&mut doc, blocks, language),
        Source::TypeScript => typescript::lift(&mut doc, blocks),
        Source::Gopls => servers::gopls(&mut doc, blocks),
        Source::Jdtls => servers::jdtls(&mut doc, blocks),
        Source::RustAnalyzer => servers::rust_analyzer(&mut doc, blocks),
        Source::Ty | Source::Pyright | Source::Other => blocks,
    };
    if matches!(source, Source::Ty | Source::Pyright | Source::Other) {
        blocks = python::fields(&mut doc, blocks);
    }
    let style = sections::Style {
        google: matches!(source, Source::Ty | Source::Pyright | Source::Other),
        numpy: matches!(source, Source::Ty | Source::Pyright | Source::Other),
        first_word: source == Source::Jdtls,
    };
    let mut body = sections::lift(&mut doc, blocks, style);
    if matches!(source, Source::Ty | Source::Pyright) {
        body = body.into_iter().map(reflow_hard_breaks).collect();
    }
    // Rules separated the server's parts; the layout separates them now.
    body.retain(|b| !matches!(b, Block::Rule));

    merge_sections(&mut doc.sections);
    if let Some(sig) = &doc.signature {
        fill_parameter_types(&mut doc.sections, sig);
    }
    if let Some(Block::Paragraph(_)) = body.first() {
        let Block::Paragraph(summary) = body.remove(0) else { unreachable!() };
        doc.summary = summary;
    }
    doc.body = body;
    tidy::doc(&mut doc, matches!(source, Source::Ty | Source::Pyright));
    // A docstring that starts by repeating the call (`randn(*size, *,
    // generator=None, …) -> Tensor`, as PyTorch's do): the signature band
    // shows it.
    if matches!(source, Source::Ty | Source::Pyright)
        && let Some(name) = doc.signature.as_ref().and_then(|s| function_name(&s.text))
    {
        let first = crate::text::plain(&doc.summary);
        let first = first.trim();
        if first.starts_with(&format!("{name}(")) && first.contains(')') && !first.contains(". ") {
            doc.summary.clear();
        }
    }
    // A summary that tidied away leaves the next paragraph to be one.
    if doc.summary.is_empty()
        && let Some(Block::Paragraph(_)) = doc.body.first()
    {
        let Block::Paragraph(summary) = doc.body.remove(0) else { unreachable!() };
        doc.summary = summary;
    }
    doc
}

/// `def randn(` → `randn`; `class Tensor(` → `Tensor`.
fn function_name(signature: &str) -> Option<&str> {
    let head = signature.trim_start();
    let head = ["async def ", "def ", "class "].iter().find_map(|k| head.strip_prefix(k)).unwrap_or(head);
    let len = head.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
    (len > 0).then(|| &head[..len])
}

/// Plain text, shown as sent. A signature that's clearly separate (ty's
/// 45-dash line, Pyright's `(function) …` line before a blank one) still
/// becomes the signature.
fn plain_blocks(text: &str, source: Source, language: &str, out: &mut Vec<Block>) {
    let all: Vec<&str> = text.lines().collect();
    let is_rule = |l: &str| l.trim().len() >= 3 && l.trim().chars().all(|c| c == '-' || c == '─');
    let split = all.iter().position(|l| is_rule(l)).filter(|&i| i > 0 && i <= 40).or_else(|| {
        let first = all.first()?.trim_start();
        let kinded = matches!(source, Source::Pyright | Source::TypeScript)
            && first.starts_with('(')
            && signature::strip_kind_prefixes(first) != first;
        kinded.then(|| all.iter().position(|l| l.trim().is_empty()).unwrap_or(all.len()))
    });
    let rest = match split {
        Some(at) => {
            let head = dedent(&all[..at].join("\n"));
            if !head.is_empty() {
                out.push(Block::Code(CodeBlock { language: language.to_string(), text: head }));
            }
            let skip = if all.get(at).is_some_and(|l| is_rule(l)) { at + 1 } else { at };
            all[skip.min(all.len())..].join("\n")
        }
        None => text.to_string(),
    };
    let rest: Vec<&str> = rest.lines().collect();
    let start = rest.iter().position(|l| !l.trim().is_empty()).unwrap_or(rest.len());
    let end = rest.iter().rposition(|l| !l.trim().is_empty()).map_or(start, |e| e + 1);
    if start < end {
        let text = rest[start..end].iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n");
        out.push(Block::Preformatted(text));
    }
}

/// ty and Pyright end every docstring line with a hard break (`  \n`), which
/// keeps the source's 72-column wrapping in a popup of another width. Long
/// lines that run on into the next are joined; short lines, lines ending in
/// `:`, and lines before indented or list lines keep their breaks.
fn reflow_hard_breaks(block: Block) -> Block {
    let Block::Paragraph(p) = block else { return block };
    if !p.contains(&Inline::LineBreak) {
        return Block::Paragraph(p);
    }
    let all = lines(&p);
    let mut out = Vec::new();
    for (i, line) in all.iter().enumerate() {
        if i > 0 {
            let prev = plain(&all[i - 1]);
            let next = plain(line);
            let next_trim = next.trim_start();
            let list_like = next_trim.starts_with(['-', '*', '•', '>'])
                || next_trim.chars().next().is_some_and(|c| c.is_ascii_digit()) && next_trim.contains(". ");
            let joins = prev.trim_end().chars().count() >= 40
                && !prev.trim_end().ends_with(':')
                && !indented(line)
                && !list_like
                && !next_trim.is_empty();
            out.push(if joins { Inline::Text(SOFT.to_string()) } else { Inline::LineBreak });
        }
        out.extend(line.iter().cloned());
    }
    Block::Paragraph(out)
}

/// One section per kind, in display order (the order of [`SectionKind`]),
/// with entries of the same name merged.
fn merge_sections(sections: &mut Vec<Section>) {
    let mut merged: Vec<Section> = Vec::new();
    for section in std::mem::take(sections) {
        match merged.iter_mut().find(|s| s.kind == section.kind) {
            Some(existing) => {
                for entry in section.entries {
                    let same = if entry.name.is_some() { existing.entries.iter_mut().find(|e| e.name == entry.name) } else { None };
                    match same {
                        Some(e) => {
                            e.ty = e.ty.take().or(entry.ty);
                            e.description.extend(entry.description);
                            e.tags.extend(entry.tags);
                        }
                        None => existing.entries.push(entry),
                    }
                }
                existing.blocks.extend(section.blocks);
            }
            None => merged.push(section),
        }
    }
    merged.retain(|s| !s.entries.is_empty() || !s.blocks.is_empty());
    merged.sort_by_key(|s| rank(&s.kind));
    *sections = merged;
}

fn rank(kind: &SectionKind) -> u8 {
    match kind {
        SectionKind::Parameters => 0,
        SectionKind::TypeParameters => 1,
        SectionKind::Returns => 2,
        SectionKind::Yields => 3,
        SectionKind::Raises => 4,
        SectionKind::Panics => 5,
        SectionKind::Safety => 6,
        SectionKind::Example => 7,
        SectionKind::Note => 8,
        SectionKind::Warning => 9,
        SectionKind::SeeAlso => 10,
        SectionKind::Other(_) => 11,
    }
}

/// Parameters documented without a type (JSDoc, Google docstrings,
/// Doxygen) get it from the signature.
pub(crate) fn fill_parameter_types(sections: &mut [Section], sig: &CodeBlock) {
    let Some(section) = sections.iter_mut().find(|s| s.kind == SectionKind::Parameters) else { return };
    if section.entries.iter().all(|e| e.ty.is_some()) {
        return;
    }
    let params = signature::parameters(sig);
    for entry in section.entries.iter_mut().filter(|e| e.ty.is_none()) {
        let Some(name) = entry.name.as_deref() else { continue };
        let name = name.trim_start_matches('*').trim_start_matches("...");
        if let Some(param) = params.iter().find(|p| p.name == name) {
            entry.ty = param.ty.clone();
        }
    }
}
