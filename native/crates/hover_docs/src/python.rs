//! Python docstrings' field lists, which Pyright passes through as lines:
//! reST (`:param x: …`, `:type x: str`, `:returns: …`, `:rtype: str`,
//! `:raises E: …`) and Epytext (`@param x: …`, `@type x: …`, `@return: …`).
//! ty restructures these itself (into `## Parameters`…), so for ty this
//! only catches leftovers. Google and NumPy sections are headers, lifted by
//! [`crate::sections`].

use crate::sections::{deprecate, entry};
use crate::text::{capitalize, drop_prefix, join_soft, leading_text, lines, paragraph, plain, trim, trim_start};
use crate::{Block, Doc, Entry, Inline, Section, SectionKind};

struct Field {
    tag: String,
    arg: Option<String>,
    rest: Vec<Inline>,
}

fn field(line: &[Inline]) -> Option<Field> {
    let lead = leading_text(line);
    let (marker, body) = match lead.chars().next()? {
        c @ (':' | '@') => (c, &lead[1..]),
        _ => return None,
    };
    let close = body.find(':')?;
    let inside = &body[..close];
    let mut words = inside.split_whitespace();
    let tag = words.next()?.to_lowercase();
    if !known(&tag) || (marker == '@' && inside.contains('`')) {
        return None;
    }
    let arg: Vec<&str> = words.collect();
    let arg = (!arg.is_empty()).then(|| arg.join(" "));
    let rest = trim_start(drop_prefix(line.to_vec(), 1 + close + 1));
    Some(Field { tag, arg, rest })
}

fn known(tag: &str) -> bool {
    matches!(
        tag,
        "param"
            | "parameter"
            | "arg"
            | "argument"
            | "key"
            | "keyword"
            | "kwarg"
            | "kwparam"
            | "type"
            | "returns"
            | "return"
            | "rtype"
            | "returntype"
            | "raises"
            | "raise"
            | "except"
            | "exception"
            | "throws"
            | "yields"
            | "yield"
            | "ytype"
            | "var"
            | "ivar"
            | "cvar"
            | "vartype"
            | "note"
            | "warning"
            | "warn"
            | "deprecated"
            | "see"
            | "seealso"
            | "since"
            | "version"
            | "author"
            | "todo"
    )
}

/// Lifts field-list paragraphs out of `blocks` into `doc`; returns the rest.
pub(crate) fn fields(doc: &mut Doc, blocks: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::new();
    let mut sections: Vec<Section> = Vec::new();
    for block in blocks {
        let Block::Paragraph(inlines) = &block else {
            out.push(block);
            continue;
        };
        let all = lines(inlines);
        if field(&trim(all[0].clone())).is_none() {
            out.push(block);
            continue;
        }
        // Where continuation lines go: (section index, entry index).
        let mut current: Option<(usize, Option<usize>)> = None;
        for line in all {
            let line = trim(line);
            if line.is_empty() {
                continue;
            }
            let Some(f) = field(&line) else {
                if let Some((s, e)) = current {
                    append(&mut sections[s], e, line);
                }
                continue;
            };
            current = apply(doc, &mut sections, f, &mut out);
        }
    }
    doc.sections.extend(sections);
    out
}

fn section_index(sections: &mut Vec<Section>, kind: SectionKind) -> usize {
    match sections.iter().position(|s| s.kind == kind) {
        Some(i) => i,
        None => {
            sections.push(Section { kind, entries: Vec::new(), blocks: Vec::new() });
            sections.len() - 1
        }
    }
}

/// The entry named `name` (or the unnamed one), created if missing.
fn entry_index(section: &mut Section, name: Option<&str>) -> usize {
    match section.entries.iter().position(|e| e.name.as_deref() == name) {
        Some(i) => i,
        None => {
            section.entries.push(Entry { name: name.map(str::to_string), ty: None, tags: Vec::new(), description: Vec::new() });
            section.entries.len() - 1
        }
    }
}

fn set_description(entry: &mut Entry, rest: Vec<Inline>) {
    if let Some(p) = paragraph(rest) {
        entry.description.push(p);
    }
}

fn apply(doc: &mut Doc, sections: &mut Vec<Section>, f: Field, body: &mut Vec<Block>) -> Option<(usize, Option<usize>)> {
    let Field { tag, arg, rest } = f;
    let typed = |kind: SectionKind, sections: &mut Vec<Section>, name: Option<String>| {
        let s = section_index(sections, kind);
        let e = entry_index(&mut sections[s], name.as_deref());
        (s, e)
    };
    match tag.as_str() {
        "param" | "parameter" | "arg" | "argument" | "key" | "keyword" | "kwarg" | "kwparam" | "var" | "ivar" | "cvar" => {
            let kind = if matches!(tag.as_str(), "var" | "ivar" | "cvar") {
                SectionKind::Other("Attributes".into())
            } else {
                SectionKind::Parameters
            };
            let arg = arg?;
            // `:param str value:` names the type first.
            let (ty, name) = match arg.rsplit_once(' ') {
                Some((ty, name)) => (Some(ty.to_string()), name.to_string()),
                None => (None, arg),
            };
            let (s, e) = typed(kind, sections, Some(name));
            let entry = &mut sections[s].entries[e];
            if ty.is_some() {
                entry.ty = ty;
            }
            set_description(entry, rest);
            Some((s, Some(e)))
        }
        "type" | "vartype" => {
            let kind = if tag == "vartype" { SectionKind::Other("Attributes".into()) } else { SectionKind::Parameters };
            let (s, e) = typed(kind, sections, Some(arg?));
            sections[s].entries[e].ty = Some(plain(&rest).trim().to_string()).filter(|t| !t.is_empty());
            None
        }
        "returns" | "return" | "yields" | "yield" => {
            let kind = if tag.starts_with('y') { SectionKind::Yields } else { SectionKind::Returns };
            let (s, e) = typed(kind, sections, None);
            set_description(&mut sections[s].entries[e], rest);
            Some((s, Some(e)))
        }
        "rtype" | "returntype" | "ytype" => {
            let kind = if tag == "ytype" { SectionKind::Yields } else { SectionKind::Returns };
            let (s, e) = typed(kind, sections, None);
            sections[s].entries[e].ty = Some(plain(&rest).trim().to_string()).filter(|t| !t.is_empty());
            None
        }
        "raises" | "raise" | "except" | "exception" | "throws" => {
            let s = section_index(sections, SectionKind::Raises);
            sections[s].entries.push(entry(None, arg, &[rest]));
            Some((s, Some(sections[s].entries.len() - 1)))
        }
        "deprecated" => {
            deprecate(doc, arg, paragraph(rest).into_iter().collect(), body);
            None
        }
        other => {
            let kind = match other {
                "note" => SectionKind::Note,
                "warning" | "warn" => SectionKind::Warning,
                "see" | "seealso" => SectionKind::SeeAlso,
                _ => SectionKind::Other(capitalize(other)),
            };
            let s = section_index(sections, kind);
            let mut text = Vec::new();
            if let Some(arg) = arg {
                text.push(Inline::Text(format!("{arg} ")));
            }
            text.extend(rest);
            if let Some(p) = paragraph(text) {
                sections[s].blocks.push(p);
            }
            Some((s, None))
        }
    }
}

/// A continuation line: more of the field above it.
fn append(section: &mut Section, entry: Option<usize>, line: Vec<Inline>) {
    let target = match entry {
        Some(e) => &mut section.entries[e].description,
        None => &mut section.blocks,
    };
    match target.last_mut() {
        Some(Block::Paragraph(p)) => *p = join_soft(&[std::mem::take(p), line]),
        _ => {
            if let Some(p) = paragraph(line) {
                target.push(p);
            }
        }
    }
}
