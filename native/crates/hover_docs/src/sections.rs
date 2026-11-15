//! Labelled sections from blocks, for any convention that marks them with a
//! heading (`## Parameters` from ty, `Parameters\n----------` from NumPy,
//! rustdoc's `# Examples`), a label line (Google's `Args:`, jdtls's
//! `**Parameters:**`), a reST directive (`.. note::`), or a bold admonition
//! (ty's `**Note:**`, `**Deprecated since version 1.2:**`).
//!
//! Inside a section that lists named things, each paragraph or list item is
//! tried as an entry in the forms servers send:
//! - `**name**: \`type\`` + description lines (ty);
//! - `` `name` `` alone or followed by ` - `/` — ` and a description
//!   (ty's returns and raises, rustdoc's `* \`a\` - …` lists);
//! - `name : type` + indented description (NumPy);
//! - `name (type): description` lines (Google, as Pyright sends them);
//! - `name description` lines (Javadoc, as jdtls sends them).
//!
//! What doesn't fit an entry joins the previous entry's description, or the
//! section's free blocks. Nothing is dropped.

use crate::text::{
    capitalize, drop_separator, indented, is_blank, is_name, join_hard, join_soft, leading_text, lines, paragraph, plain, trim, trim_start,
};
use crate::{Block, Doc, Entry, Inline, Section, SectionKind};

/// Which entry forms a server's docs can use.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Style {
    /// `name (type): description` lines under a label (Google docstrings).
    pub google: bool,
    /// `name : type` paragraphs (NumPy docstrings).
    pub numpy: bool,
    /// `name description` lines (Javadoc).
    pub first_word: bool,
}

/// What a header starts.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Section(SectionKind),
    /// The deprecation banner, with the version when the docs name one.
    Deprecated(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum HeaderStyle {
    Heading(u8),
    /// A line of its own (`Args:`, `**Parameters:**`).
    Label,
    /// `.. note:: text`.
    Directive,
    /// `**Note:**`: inside an entry it stays there (ty puts `**Changed in
    /// version 0.23:**` under the parameter it changed).
    Admonition,
}

struct Header {
    target: Target,
    style: HeaderStyle,
    /// Content in the header's own block (the lines after `Args:`).
    rest: Vec<Block>,
}

/// A section label (`Parameters`, `Args`, `Raises`, `See Also`…) as a kind.
pub(crate) fn section_kind(label: &str) -> Option<SectionKind> {
    let label = label.trim().trim_end_matches(':').trim().to_lowercase();
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(match label.as_str() {
        "parameters"
        | "parameter"
        | "params"
        | "param"
        | "arguments"
        | "argument"
        | "args"
        | "arg"
        | "keyword arguments"
        | "keyword args"
        | "kwargs"
        | "other parameters"
        | "optional parameters"
        | "keyword parameters" => SectionKind::Parameters,
        "type parameters" | "template parameters" | "generic parameters" | "type arguments" => SectionKind::TypeParameters,
        "returns" | "return" | "return value" | "return values" | "returns value" => SectionKind::Returns,
        "yields" | "yield" => SectionKind::Yields,
        "raises" | "raise" | "throws" | "throw" | "exceptions" | "exception" | "errors" => SectionKind::Raises,
        "panics" => SectionKind::Panics,
        "safety" => SectionKind::Safety,
        "example" | "examples" | "usage" | "example usage" => SectionKind::Example,
        "note" | "notes" | "remark" | "remarks" => SectionKind::Note,
        "warning" | "warnings" | "caution" => SectionKind::Warning,
        "see also" | "see" => SectionKind::SeeAlso,
        "attributes" | "attrs" | "properties" | "fields" | "members" | "class attributes" | "instance attributes" => {
            SectionKind::Other("Attributes".into())
        }
        "references" | "since" | "todo" => SectionKind::Other(capitalize(&label)),
        _ => return None,
    })
}

/// Whether a section lists named things.
pub(crate) fn has_entries(kind: &SectionKind) -> bool {
    match kind {
        SectionKind::Parameters | SectionKind::TypeParameters | SectionKind::Returns | SectionKind::Yields | SectionKind::Raises => true,
        SectionKind::Other(label) => label == "Attributes",
        _ => false,
    }
}

/// A bold admonition's label (`Note`, `Deprecated since version 1.2`,
/// `Changed in version 0.23`) and the text to put before its content.
fn admonition(label: &str) -> Option<(Target, Option<String>)> {
    let lower = label.trim().trim_end_matches(':').trim().to_lowercase();
    let version_after = |prefix: &str| lower.strip_prefix(prefix).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    Some(match lower.as_str() {
        "note" | "notes" | "tip" | "hint" | "important" | "remark" => (Target::Section(SectionKind::Note), None),
        "warning" | "caution" | "danger" | "attention" | "warn" => (Target::Section(SectionKind::Warning), None),
        "deprecated" => (Target::Deprecated(None), None),
        _ if lower.starts_with("deprecated since version") => (Target::Deprecated(version_after("deprecated since version")), None),
        _ if lower.starts_with("deprecated in version") => (Target::Deprecated(version_after("deprecated in version")), None),
        _ if lower.starts_with("added in version") || lower.starts_with("new in version") => {
            let v = version_after("added in version").or_else(|| version_after("new in version"));
            (Target::Section(SectionKind::Other("Added".into())), v.map(|v| format!("Version {v}.")))
        }
        _ if lower.starts_with("changed in version") => {
            (Target::Section(SectionKind::Other("Changed".into())), version_after("changed in version").map(|v| format!("Version {v}.")))
        }
        _ => return None,
    })
}

/// A reST directive's name and argument as a target, with text to put
/// before its content.
fn directive(name: &str, arg: &str) -> Option<(Target, Option<String>)> {
    let arg = arg.trim();
    let version = (!arg.is_empty()).then(|| format!("Version {arg}."));
    Some(match name {
        "note" | "tip" | "hint" | "important" => (Target::Section(SectionKind::Note), Some(arg.to_string())),
        "warning" | "caution" | "danger" | "attention" | "error" => (Target::Section(SectionKind::Warning), Some(arg.to_string())),
        "seealso" => (Target::Section(SectionKind::SeeAlso), Some(arg.to_string())),
        "deprecated" => (Target::Deprecated((!arg.is_empty()).then(|| arg.to_string())), None),
        "versionadded" => (Target::Section(SectionKind::Other("Added".into())), version),
        "versionchanged" => (Target::Section(SectionKind::Other("Changed".into())), version),
        "todo" => (Target::Section(SectionKind::Other("Todo".into())), Some(arg.to_string())),
        "admonition" => (Target::Section(SectionKind::Other(capitalize(arg))), None),
        _ => return None,
    })
}

fn header(block: &Block) -> Option<Header> {
    match block {
        Block::Heading { level, content } => {
            let kind = section_kind(&plain(content))?;
            Some(Header { target: Target::Section(kind), style: HeaderStyle::Heading(*level), rest: Vec::new() })
        }
        Block::Paragraph(inlines) => paragraph_header(inlines),
        _ => None,
    }
}

fn paragraph_header(inlines: &[Inline]) -> Option<Header> {
    let all = lines(inlines);
    let first = trim(all[0].clone());
    let rest_lines = &all[1..];
    let first_text = plain(&first);

    // `.. note:: Slow on network drives.`
    if let Some(d) = first_text.trim_start().strip_prefix(".. ")
        && let Some((name, arg)) = d.split_once("::")
    {
        let (target, prefix) = directive(name.trim().to_lowercase().as_str(), arg)?;
        let mut body = Vec::new();
        if let Some(p) = prefix.filter(|p| !p.is_empty()) {
            body.push(vec![Inline::Text(p)]);
        }
        body.extend(rest_lines.iter().cloned());
        let rest = paragraph(join_soft(&body)).into_iter().collect();
        return Some(Header { target, style: HeaderStyle::Directive, rest });
    }

    // `**Parameters:**`, `**Note:**`, `**Changed in version 0.23:**`
    if let Some(Inline::Strong(strong)) = first.first() {
        let label = plain(strong);
        let after = trim(first[1..].to_vec());
        let (colon, after) = match leading_text(&after).strip_prefix(':') {
            Some(_) => (true, trim_start(crate::text::drop_prefix(after, 1))),
            None => (label.trim_end().ends_with(':'), after),
        };
        if colon {
            // Admonitions first: ty's `**Note:**` under a parameter stays there.
            if let Some((target, prefix)) = admonition(&label) {
                let mut body = Vec::new();
                if let Some(p) = prefix {
                    body.push(vec![Inline::Text(p)]);
                }
                if !after.is_empty() {
                    body.push(after);
                }
                body.extend(rest_lines.iter().cloned());
                let rest = paragraph(join_soft(&body)).into_iter().collect();
                return Some(Header { target, style: HeaderStyle::Admonition, rest });
            }
            if let Some(kind) = section_kind(&label) {
                let mut body = Vec::new();
                if !after.is_empty() {
                    body.push(after);
                }
                body.extend(rest_lines.iter().cloned());
                let rest = paragraph(join_hard(&body)).into_iter().collect();
                return Some(Header { target: Target::Section(kind), style: HeaderStyle::Label, rest });
            }
        }
        return None;
    }

    // `Args:` alone on its line.
    if first.iter().all(|i| matches!(i, Inline::Text(_))) && first_text.trim_end().ends_with(':') {
        let kind = section_kind(&first_text)?;
        let rest = paragraph(join_hard(rest_lines)).into_iter().collect();
        return Some(Header { target: Target::Section(kind), style: HeaderStyle::Label, rest });
    }
    None
}

/// jdtls's Javadoc tags: a list whose items each start with a section label
/// (`* **Parameters:**` then the parameters as a nested list).
fn labelled_list(block: &Block) -> Option<Vec<(SectionKind, Vec<Block>)>> {
    let Block::List { items, .. } = block else { return None };
    if items.is_empty() {
        return None;
    }
    items
        .iter()
        .map(|item| {
            let Some(Block::Paragraph(first)) = item.first() else { return None };
            let header = paragraph_header(first)?;
            let Target::Section(kind) = header.target else { return None };
            if header.style != HeaderStyle::Label {
                return None;
            }
            let mut content = header.rest;
            content.extend(item[1..].iter().cloned());
            Some((kind, content))
        })
        .collect()
}

/// Lifts sections out of `blocks` into `doc.sections`; returns the rest.
pub(crate) fn lift(doc: &mut Doc, blocks: Vec<Block>, style: Style) -> Vec<Block> {
    let mut blocks: Vec<Option<Block>> = blocks.into_iter().map(Some).collect();
    let n = blocks.len();
    let mut body = Vec::new();
    let mut i = 0;
    while i < n {
        let block = blocks[i].take().unwrap();
        if let Some(sections) = labelled_list(&block) {
            for (kind, content) in sections {
                apply(doc, Target::Section(kind), content, HeaderStyle::Label, style, &mut body);
            }
            i += 1;
            continue;
        }
        let Some(h) = header(&block) else {
            body.push(block);
            i += 1;
            continue;
        };
        let mut content = h.rest;
        let mut j = i + 1;
        match h.style {
            HeaderStyle::Heading(level) => {
                while j < n {
                    let next = blocks[j].as_ref().unwrap();
                    let stop = match next {
                        Block::Rule => true,
                        Block::Heading { level: l, .. } if *l <= level => true,
                        _ => header(next).is_some_and(|nh| nh.style != HeaderStyle::Admonition) || labelled_list(next).is_some(),
                    };
                    if stop {
                        break;
                    }
                    content.push(blocks[j].take().unwrap());
                    j += 1;
                }
            }
            _ => {
                let example = h.target == Target::Section(SectionKind::Example);
                // `Example:` then its code; `Returns:` then an unindented line.
                if content.iter().all(|b| matches!(b, Block::Paragraph(p) if is_blank(p))) && j < n {
                    let next = blocks[j].as_ref().unwrap();
                    if matches!(next, Block::Paragraph(_) | Block::Code(_) | Block::List { .. } | Block::Quote(_) | Block::Table { .. })
                        && header(next).is_none()
                        && labelled_list(next).is_none()
                    {
                        content.push(blocks[j].take().unwrap());
                        j += 1;
                    }
                }
                while j < n {
                    let next = blocks[j].as_ref().unwrap();
                    if header(next).is_some() || labelled_list(next).is_some() {
                        break;
                    }
                    let belongs = match next {
                        Block::Paragraph(p) => indented(p),
                        Block::Code(_) => example,
                        Block::List { .. } | Block::Quote(_) => true,
                        _ => false,
                    };
                    if !belongs {
                        break;
                    }
                    content.push(blocks[j].take().unwrap());
                    j += 1;
                }
            }
        }
        apply(doc, h.target, content, h.style, style, &mut body);
        i = j;
    }
    body
}

fn apply(doc: &mut Doc, target: Target, content: Vec<Block>, header_style: HeaderStyle, style: Style, body: &mut Vec<Block>) {
    let label = !matches!(header_style, HeaderStyle::Heading(_));
    match target {
        Target::Deprecated(version) => deprecate(doc, version, content, body),
        Target::Section(kind) if has_entries(&kind) => {
            let section = entries(doc, kind, content, label, style);
            doc.sections.push(section);
        }
        Target::Section(kind) => {
            let blocks = if label { content.into_iter().map(reflow).collect() } else { content };
            doc.sections.push(Section { kind, entries: Vec::new(), blocks });
        }
    }
}

/// Sets the deprecation banner from content paragraphs; other blocks
/// (rare: a code sample) stay in the body.
pub(crate) fn deprecate(doc: &mut Doc, version: Option<String>, content: Vec<Block>, body: &mut Vec<Block>) {
    let mut text: Vec<Inline> = Vec::new();
    if let Some(v) = version {
        text.push(Inline::Text(format!("Since version {v}.")));
    }
    for block in content {
        match block {
            Block::Paragraph(p) => {
                if !text.is_empty() {
                    text.push(Inline::Text(" ".into()));
                }
                text.extend(join_soft(&lines(&p)));
            }
            other => body.push(other),
        }
    }
    match &mut doc.deprecated {
        Some(existing) if !text.is_empty() => {
            if !existing.is_empty() {
                existing.push(Inline::Text(" ".into()));
            }
            existing.extend(text);
        }
        Some(_) => {}
        None => doc.deprecated = Some(trim(text)),
    }
}

/// A paragraph's lines joined so they reflow (indentation from `&nbsp;`s removed).
fn reflow(block: Block) -> Block {
    match block {
        Block::Paragraph(p) => Block::Paragraph(join_soft(&lines(&p))),
        other => other,
    }
}

fn entries(doc: &mut Doc, kind: SectionKind, content: Vec<Block>, label: bool, style: Style) -> Section {
    let mut section = Section { kind, entries: Vec::new(), blocks: Vec::new() };
    for block in content {
        match block {
            Block::Paragraph(inlines) => {
                match paragraph_header(&inlines) {
                    Some(Header { target: Target::Deprecated(version), rest, .. }) => {
                        deprecate(doc, version, rest, &mut section.blocks);
                        continue;
                    }
                    // `**Note:**` under an entry: more of its description.
                    Some(Header { style: HeaderStyle::Admonition, .. }) => {
                        attach(&mut section, Block::Paragraph(inlines), label);
                        continue;
                    }
                    _ => {}
                }
                match parse_entries(&inlines, &section.kind, label, style) {
                    Some(found) => section.entries.extend(found),
                    None => attach(&mut section, Block::Paragraph(inlines), label),
                }
            }
            Block::List { ordered, items } => {
                let found: Option<Vec<Entry>> = items.iter().map(|item| entry_from_item(item, &section.kind, style)).collect();
                match found {
                    Some(found) if !found.is_empty() => section.entries.extend(found),
                    _ => attach(&mut section, Block::List { ordered, items }, label),
                }
            }
            other => attach(&mut section, other, label),
        }
    }
    section
}

/// A block that isn't an entry: more of the previous entry's description,
/// an unnamed return (`Returns:` then `The sum.`), or free content.
fn attach(section: &mut Section, block: Block, label: bool) {
    let block = if label { reflow(block) } else { block };
    if let Some(last) = section.entries.last_mut() {
        last.description.push(block);
    } else if matches!(section.kind, SectionKind::Returns | SectionKind::Yields) && matches!(block, Block::Paragraph(_)) {
        let block = match block {
            Block::Paragraph(p) => Block::Paragraph(join_soft(&lines(&p))),
            other => other,
        };
        section.entries.push(Entry { name: None, ty: None, tags: Vec::new(), description: vec![block] });
    } else {
        section.blocks.push(block);
    }
}

fn entry_from_item(item: &[Block], kind: &SectionKind, style: Style) -> Option<Entry> {
    let Some(Block::Paragraph(first)) = item.first() else { return None };
    let mut entry = match parse_entries(first, kind, true, style).and_then(|mut found| (found.len() == 1).then(|| found.remove(0))) {
        Some(entry) => entry,
        None if matches!(kind, SectionKind::Returns | SectionKind::Yields) => {
            Entry { name: None, ty: None, tags: Vec::new(), description: vec![Block::Paragraph(join_soft(&lines(first)))] }
        }
        None => return None,
    };
    entry.description.extend(item[1..].iter().cloned());
    Some(entry)
}

/// A name on its own: a parameter's name, but the type of a return value
/// or of a raised exception.
fn slot(kind: &SectionKind, word: String) -> (Option<String>, Option<String>) {
    match kind {
        SectionKind::Returns | SectionKind::Yields | SectionKind::Raises => (None, Some(word)),
        _ => (Some(word), None),
    }
}

pub(crate) fn entry(name: Option<String>, ty: Option<String>, description: &[Vec<Inline>]) -> Entry {
    Entry { name, ty, tags: Vec::new(), description: paragraph(join_soft(description)).into_iter().collect() }
}

fn starts_with_separator(text: &str) -> bool {
    let t = text.trim_start();
    let spaced = t.len() != text.len();
    (spaced && ["- ", "— ", "– "].iter().any(|s| t.starts_with(s))) || t.starts_with(": ") || matches!(t, "-" | "—" | "–" | ":")
}

fn parse_entries(inlines: &[Inline], kind: &SectionKind, label: bool, style: Style) -> Option<Vec<Entry>> {
    let all = lines(inlines);
    let first = trim(all[0].clone());
    let rest = &all[1..];

    // **name**: `type`
    if let Some(Inline::Strong(strong)) = first.first() {
        let name = plain(strong).trim().trim_end_matches(':').trim().to_string();
        if is_name(&name) {
            let after = trim(first[1..].to_vec());
            let mut description = Vec::new();
            let ty = match after.as_slice() {
                [] => None,
                [Inline::Text(c), Inline::Code(ty), more @ ..] if c.trim() == ":" => {
                    description.push(more.to_vec());
                    Some(ty.clone())
                }
                _ if starts_with_separator(&format!(" {}", plain(&after))) || style.first_word => {
                    description.push(drop_separator(after));
                    None
                }
                _ => return None,
            };
            description.extend(rest.iter().cloned());
            let (name, ty) = match (kind, ty) {
                (SectionKind::Raises, None) => (None, Some(name)),
                (_, ty) => (Some(name), ty),
            };
            return Some(vec![entry(name, ty, &description)]);
        }
    }

    // `name` alone, or `name` - description
    if let Some(Inline::Code(code)) = first.first() {
        let after = first[1..].to_vec();
        let after_text = plain(&after);
        if after_text.trim().is_empty() || starts_with_separator(&after_text) || style.first_word {
            let mut description = vec![drop_separator(after)];
            description.extend(rest.iter().cloned());
            let code = code.trim().to_string();
            // clangd's Doxygen layout: `int a` - the first number.
            let (name, ty) = match code.rsplit_once(' ') {
                Some((ty, name)) if matches!(kind, SectionKind::Parameters | SectionKind::TypeParameters) && is_name(name) => {
                    (Some(name.to_string()), Some(ty.trim().to_string()))
                }
                _ => slot(kind, code),
            };
            return Some(vec![entry(name, ty, &description)]);
        }
    }

    // NumPy: `name : type`, the description indented below.
    if (!label || style.numpy) && first.iter().all(|i| matches!(i, Inline::Text(_))) {
        let text = plain(&first);
        if let Some((names, ty)) = text.split_once(" : ")
            && names.split(',').all(|n| is_name(n.trim()))
            && !ty.trim().is_empty()
        {
            return Some(vec![entry(Some(names.trim().to_string()), Some(ty.trim().to_string()), rest)]);
        }
        let word = text.trim();
        if rest.first().is_some_and(|l| indented(l)) && !word.is_empty() && !word.contains(' ') && !word.ends_with(['.', ':']) {
            let (name, ty) = slot(kind, word.to_string());
            return Some(vec![entry(name, ty, rest)]);
        }
    }

    // Google: `name (type): description`, one per line.
    if label && style.google {
        // (name, type, description lines) per entry.
        type Found = (Option<String>, Option<String>, Vec<Vec<Inline>>);
        let mut found: Vec<Found> = Vec::new();
        for line in &all {
            let line = trim(line.clone());
            if line.is_empty() {
                continue;
            }
            match google_line(&line) {
                Some((name, ty, description)) => {
                    let (name, ty) = match ty {
                        Some(ty) => (Some(name), Some(ty)),
                        None => slot(kind, name),
                    };
                    found.push((name, ty, vec![description]));
                }
                None => found.last_mut()?.2.push(line),
            }
        }
        if !found.is_empty() {
            return Some(found.into_iter().map(|(name, ty, description)| entry(name, ty, &description)).collect());
        }
    }

    // Javadoc: `name description`, one per line.
    if label && style.first_word {
        let mut found = Vec::new();
        for line in &all {
            let line = trim(line.clone());
            if line.is_empty() {
                continue;
            }
            if matches!(kind, SectionKind::Returns | SectionKind::Yields) {
                found.push(entry(None, None, &[line]));
                continue;
            }
            let (word, after) = match line.first() {
                Some(Inline::Code(c)) => (c.clone(), line[1..].to_vec()),
                Some(Inline::Link(l)) => (plain(&l.text), line[1..].to_vec()),
                Some(Inline::Strong(s)) => (plain(s), line[1..].to_vec()),
                Some(Inline::Text(t)) => {
                    let word: String = t.split_whitespace().next().unwrap_or("").to_string();
                    let n = t.find(&word).unwrap_or(0) + word.len();
                    (word, crate::text::drop_prefix(line.clone(), n))
                }
                _ => return None,
            };
            if !is_name(word.trim()) {
                return None;
            }
            let (name, ty) = slot(kind, word.trim().to_string());
            found.push(entry(name, ty, &[drop_separator(after)]));
        }
        if !found.is_empty() {
            return Some(found);
        }
    }
    None
}

/// `name (type): description` or `name: description`.
fn google_line(line: &[Inline]) -> Option<(String, Option<String>, Vec<Inline>)> {
    let lead = leading_text(line);
    let name_end = lead.find(['(', ':'])?;
    let name = lead[..name_end].trim();
    if !is_name(name) {
        return None;
    }
    let mut at = name_end;
    let mut ty = None;
    if lead[at..].starts_with('(') {
        let close = lead[at..].find(')')? + at;
        ty = Some(lead[at + 1..close].trim().to_string());
        at = close + 1;
        at += lead[at..].len() - lead[at..].trim_start().len();
    }
    let after_colon = lead[at..].strip_prefix(':')?;
    if !(after_colon.is_empty() || after_colon.starts_with(char::is_whitespace)) {
        return None;
    }
    let consumed = lead.len() - after_colon.len();
    let description = trim_start(crate::text::drop_prefix(line.to_vec(), consumed));
    Some((name.to_string(), ty.filter(|t| !t.is_empty()), description))
}
