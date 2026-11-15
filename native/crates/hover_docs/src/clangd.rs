//! clangd's default hover layout and the raw Doxygen it passes through:
//!
//! ```text
//! ### function `add`          ← dropped: the signature shows the kind
//! provided by `<stdio.h>`     ← provided_by
//! ---
//! → `int`                     ← the Returns entry's type
//! Parameters:                 ← dropped: the signature lists them
//! - `int a`
//! @brief Adds two numbers.    ← raw Doxygen (CommentFormat: Plaintext)
//! @param[in] b The second number.
//! ---
//! ```cpp                      ← the signature, moved first
//! ```
//!
//! clangd's other facts (`Type: `, `Value = `, `Size: `…) go to a Details
//! section so they don't become the summary.

use crate::text::{capitalize, join_hard, join_soft, leading_text, lines, merge_push, paragraph, plain, trim, trim_start};
use crate::{Block, CodeBlock, Doc, Entry, Inline, Section, SectionKind};

/// Lifts clangd's layout and Doxygen out of `blocks` into `doc`; returns the rest.
pub(crate) fn lift(doc: &mut Doc, blocks: Vec<Block>, language: &str) -> Vec<Block> {
    let mut blocks = blocks;
    // The `### function \`add\`` header.
    if let Some(Block::Heading { content, .. }) = blocks.first()
        && matches!(content.last(), Some(Inline::Code(_)))
    {
        blocks.remove(0);
    }

    let mut returns_ty = None;
    let mut details: Vec<Vec<Inline>> = Vec::new();
    let mut rest = Vec::new();
    let mut in_facts = true;
    let mut skip_list = false;
    for block in blocks {
        if skip_list {
            skip_list = false;
            if matches!(block, Block::List { .. }) {
                continue;
            }
        }
        let Block::Paragraph(inlines) = &block else {
            if !matches!(block, Block::Rule) {
                in_facts = false;
            }
            rest.push(block);
            continue;
        };
        let mut kept = Vec::new();
        for line in lines(inlines) {
            let line = trim(line);
            let text = plain(&line);
            if let Some(header) = text.strip_prefix("provided by ") {
                doc.provided_by = Some(header.trim().to_string());
                continue;
            }
            if !in_facts || !kept.is_empty() {
                kept.push(line);
                continue;
            }
            if let Some(ty) = text.strip_prefix("→ ") {
                returns_ty = Some(ty.trim().to_string());
            } else if text.trim() == "Parameters:" {
                // The bullet list after it (`- \`int a\``) repeats the signature.
                skip_list = true;
            } else if ["Type: ", "Value = ", "Offset: ", "Size: ", "Padding: ", "Alignment: ", "Align: ", "Passed ", "// In "]
                .iter()
                .any(|p| text.starts_with(p))
            {
                details.push(line);
            } else {
                kept.push(line);
            }
        }
        if !kept.is_empty() {
            in_facts = false;
            rest.push(Block::Paragraph(join_hard(&kept)));
        }
    }
    if !details.is_empty() {
        doc.sections.push(Section {
            kind: SectionKind::Other("Details".into()),
            entries: Vec::new(),
            blocks: vec![Block::Paragraph(join_hard(&details))],
        });
    }

    let body = doxygen(doc, rest, language);
    if let Some(ty) = returns_ty {
        for section in doc.sections.iter_mut().filter(|s| s.kind == SectionKind::Returns) {
            for entry in section.entries.iter_mut().filter(|e| e.name.is_none() && e.ty.is_none()) {
                entry.ty = Some(ty.clone());
            }
        }
    }
    body
}

/// Where lines after a command go.
enum Current {
    Prose,
    Entry(usize, usize),
    Section(usize),
    Deprecated,
}

struct Doxygen<'a> {
    doc: &'a mut Doc,
    sections: Vec<Section>,
    body: Vec<Block>,
    prose: Vec<Vec<Inline>>,
    current: Current,
    /// An open `@code` block: its language and lines.
    code: Option<(String, Vec<String>)>,
    language: &'a str,
}

/// A Doxygen command at a line's start (`@param`, `\brief`), with the rest of the line.
fn command(line: &[Inline]) -> Option<(String, Vec<Inline>)> {
    let lead = leading_text(line);
    let body = lead.strip_prefix(['@', '\\'])?;
    let name: String = body.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    let known = matches!(
        name.as_str(),
        "brief"
            | "short"
            | "details"
            | "param"
            | "tparam"
            | "return"
            | "returns"
            | "result"
            | "retval"
            | "throws"
            | "throw"
            | "exception"
            | "note"
            | "remark"
            | "remarks"
            | "attention"
            | "warning"
            | "deprecated"
            | "see"
            | "sa"
            | "code"
            | "endcode"
            | "since"
            | "version"
            | "author"
            | "authors"
            | "pre"
            | "post"
            | "invariant"
            | "todo"
            | "bug"
            | "par"
    );
    if !known {
        return None;
    }
    let after = &body[name.len()..];
    // `@param[in]`: the direction stays on the name.
    if !(after.is_empty() || after.starts_with([' ', '\t', '[', '{', '\u{a0}'])) {
        return None;
    }
    let rest = crate::text::drop_prefix(line.to_vec(), 1 + name.len());
    Some((name, rest))
}

fn doxygen(doc: &mut Doc, blocks: Vec<Block>, language: &str) -> Vec<Block> {
    let mut d = Doxygen {
        doc: &mut *doc,
        sections: Vec::new(),
        body: Vec::new(),
        prose: Vec::new(),
        current: Current::Prose,
        code: None,
        language,
    };
    for block in blocks {
        let Block::Paragraph(inlines) = block else {
            if let Some((_, code)) = d.code.as_mut() {
                // A blank line inside `@code` split the paragraph.
                if let Block::Code(c) = &block {
                    code.push(c.text.clone());
                    continue;
                }
            }
            d.flush_prose();
            d.body.push(block);
            continue;
        };
        if let Some((_, code)) = d.code.as_mut()
            && !code.is_empty()
        {
            code.push(String::new());
        }
        for line in lines(&inlines) {
            d.line(trim(line));
        }
        d.flush_prose();
        if d.code.is_none() {
            // A blank line ends a command's paragraph.
            d.current = Current::Prose;
        }
    }
    if let Some((language, code)) = d.code.take() {
        d.push_code(language, code);
    }
    d.flush_prose();
    let Doxygen { sections, body, .. } = d;
    doc.sections.extend(sections);
    body
}

impl Doxygen<'_> {
    fn section(&mut self, kind: SectionKind) -> usize {
        match self.sections.iter().position(|s| s.kind == kind) {
            Some(i) => i,
            None => {
                self.sections.push(Section { kind, entries: Vec::new(), blocks: Vec::new() });
                self.sections.len() - 1
            }
        }
    }

    fn push_code(&mut self, language: String, lines: Vec<String>) {
        let text = crate::convert::dedent(&lines.join("\n"));
        let language = crate::convert::code_language(&language, &text, self.language);
        let s = self.section(SectionKind::Example);
        self.sections[s].blocks.push(Block::Code(CodeBlock { language, text }));
    }

    fn line(&mut self, line: Vec<Inline>) {
        if let Some((_, code)) = self.code.as_mut() {
            if command(&line).is_some_and(|(name, _)| name == "endcode") {
                let (language, code) = self.code.take().unwrap();
                self.push_code(language, code);
                self.current = Current::Prose;
            } else {
                code.push(plain(&line));
            }
            return;
        }
        let Some((name, rest)) = command(&line) else {
            let line = inline_commands(line);
            match self.current {
                Current::Prose => self.prose.push(line),
                Current::Entry(s, e) => append(&mut self.sections[s].entries[e].description, line),
                Current::Section(s) => append(&mut self.sections[s].blocks, line),
                Current::Deprecated => {
                    if let Some(d) = self.doc.deprecated.as_mut() {
                        d.push(Inline::Text(" ".into()));
                        d.extend(line);
                    }
                }
            }
            return;
        };
        self.flush_prose();
        let rest = inline_commands(trim_start(rest));
        self.current = match name.as_str() {
            "brief" | "short" => {
                // The brief is its own paragraph (the summary); the lines
                // after it are the details.
                if let Some(p) = paragraph(rest) {
                    self.body.push(p);
                }
                Current::Prose
            }
            "details" | "par" => {
                self.prose.push(rest);
                Current::Prose
            }
            "param" | "tparam" => {
                let kind = if name == "tparam" { SectionKind::TypeParameters } else { SectionKind::Parameters };
                let (tags, rest) = direction(rest);
                let (param, rest) = first_word(rest);
                let s = self.section(kind);
                let description = paragraph(rest).into_iter().collect();
                self.sections[s].entries.push(Entry { name: param, ty: None, tags, description });
                Current::Entry(s, self.sections[s].entries.len() - 1)
            }
            "return" | "returns" | "result" => {
                let s = self.section(SectionKind::Returns);
                self.sections[s].entries.push(Entry {
                    name: None,
                    ty: None,
                    tags: Vec::new(),
                    description: paragraph(rest).into_iter().collect(),
                });
                Current::Entry(s, self.sections[s].entries.len() - 1)
            }
            "retval" | "throws" | "throw" | "exception" => {
                let (word, rest) = first_word(rest);
                let (kind, entry) = if name == "retval" {
                    (
                        SectionKind::Returns,
                        Entry { name: word, ty: None, tags: Vec::new(), description: paragraph(rest).into_iter().collect() },
                    )
                } else {
                    (
                        SectionKind::Raises,
                        Entry { name: None, ty: word, tags: Vec::new(), description: paragraph(rest).into_iter().collect() },
                    )
                };
                let s = self.section(kind);
                self.sections[s].entries.push(entry);
                Current::Entry(s, self.sections[s].entries.len() - 1)
            }
            "deprecated" => {
                let rest = trim(rest);
                match self.doc.deprecated.as_mut() {
                    Some(d) if !rest.is_empty() => {
                        d.push(Inline::Text(" ".into()));
                        d.extend(rest);
                    }
                    Some(_) => {}
                    None => self.doc.deprecated = Some(rest),
                }
                Current::Deprecated
            }
            "code" => {
                // `@code{.cpp}`
                let lead = plain(&rest);
                let language = lead.trim().strip_prefix('{').and_then(|l| l.split('}').next()).unwrap_or("").to_string();
                self.code = Some((language, Vec::new()));
                Current::Prose
            }
            "endcode" => Current::Prose,
            other => {
                let kind = match other {
                    "note" | "remark" | "remarks" | "attention" => SectionKind::Note,
                    "warning" => SectionKind::Warning,
                    "see" | "sa" => SectionKind::SeeAlso,
                    "pre" => SectionKind::Other("Precondition".into()),
                    "post" => SectionKind::Other("Postcondition".into()),
                    "authors" => SectionKind::Other("Author".into()),
                    _ => SectionKind::Other(capitalize(other)),
                };
                let s = self.section(kind);
                if let Some(p) = paragraph(rest) {
                    self.sections[s].blocks.push(p);
                }
                Current::Section(s)
            }
        };
    }

    /// Prose lines as blocks: runs of `- item` lines (clangd escapes them
    /// as `\- item`) as a list, the rest as paragraphs with their breaks.
    fn flush_prose(&mut self) {
        let lines = std::mem::take(&mut self.prose);
        let mut text: Vec<Vec<Inline>> = Vec::new();
        let mut items: Vec<Vec<Block>> = Vec::new();
        let mut ordered = false;
        let flush_text = |text: &mut Vec<Vec<Inline>>, body: &mut Vec<Block>| {
            if !text.is_empty() {
                if let Some(p) = paragraph(join_hard(text)) {
                    body.push(p);
                }
                text.clear();
            }
        };
        let flush_items = |items: &mut Vec<Vec<Block>>, ordered: bool, body: &mut Vec<Block>| {
            if !items.is_empty() {
                body.push(Block::List { ordered, items: std::mem::take(items) });
            }
        };
        for line in lines {
            if let Some((item_ordered, item)) = list_item(&line) {
                flush_text(&mut text, &mut self.body);
                if !items.is_empty() && item_ordered != ordered {
                    flush_items(&mut items, ordered, &mut self.body);
                }
                ordered = item_ordered;
                items.push(paragraph(item).into_iter().collect());
            } else {
                flush_items(&mut items, ordered, &mut self.body);
                text.push(line);
            }
        }
        flush_text(&mut text, &mut self.body);
        flush_items(&mut items, ordered, &mut self.body);
    }
}

/// `- one`, `* one`, `1. one` at a line's start.
fn list_item(line: &[Inline]) -> Option<(bool, Vec<Inline>)> {
    let lead = leading_text(line);
    for bullet in ["- ", "* ", "+ ", "• "] {
        if lead.starts_with(bullet) {
            return Some((false, trim_start(crate::text::drop_prefix(line.to_vec(), bullet.len()))));
        }
    }
    let digits = lead.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && (lead[digits..].starts_with(". ") || lead[digits..].starts_with(") ")) {
        return Some((true, trim_start(crate::text::drop_prefix(line.to_vec(), digits + 2))));
    }
    None
}

/// `[in]`, `[out]`, `[in,out]` after `@param`.
fn direction(rest: Vec<Inline>) -> (Vec<String>, Vec<Inline>) {
    let lead = leading_text(&rest);
    if let Some(inner) = lead.strip_prefix('[')
        && let Some(close) = inner.find(']')
    {
        let tags = inner[..close].split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        return (tags, trim_start(crate::text::drop_prefix(rest, close + 2)));
    }
    (Vec::new(), rest)
}

fn first_word(rest: Vec<Inline>) -> (Option<String>, Vec<Inline>) {
    let rest = trim_start(rest);
    match rest.first() {
        Some(Inline::Code(c)) => (Some(c.clone()), trim_start(rest[1..].to_vec())),
        Some(Inline::Text(t)) => {
            let word: String = t.split_whitespace().next().unwrap_or("").to_string();
            let n = word.len();
            (Some(word).filter(|w| !w.is_empty()), trim_start(crate::text::drop_prefix(rest, n)))
        }
        _ => (None, rest),
    }
}

fn append(blocks: &mut Vec<Block>, line: Vec<Inline>) {
    match blocks.last_mut() {
        Some(Block::Paragraph(p)) => *p = join_soft(&[std::mem::take(p), line]),
        _ => {
            if let Some(p) = paragraph(line) {
                blocks.push(p);
            }
        }
    }
}

/// Doxygen's inline commands in text: `\c word` and `\p word` as code,
/// `\b word` bold, `\e`/`\a`/`\em` word italic.
fn inline_commands(line: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::new();
    for inline in line {
        let Inline::Text(text) = inline else {
            out.push(inline);
            continue;
        };
        let mut rest = text.as_str();
        loop {
            let found = rest.char_indices().find_map(|(i, c)| {
                if !(c == '\\' || c == '@') || rest[..i].chars().last().is_some_and(|p| !p.is_whitespace() && p != '(') {
                    return None;
                }
                let after = &rest[i + 1..];
                let cmd = ["em ", "c ", "p ", "b ", "e ", "a "].into_iter().find(|cmd| after.starts_with(cmd))?;
                Some((i, cmd))
            });
            let Some((at, cmd)) = found else { break };
            let word_start = at + 1 + cmd.len();
            let word_len =
                rest[word_start..].find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ')')).unwrap_or(rest.len() - word_start);
            let mut word = &rest[word_start..word_start + word_len];
            // A sentence's full stop isn't part of the word.
            if word.len() > 1 && word.ends_with('.') {
                word = &word[..word.len() - 1];
            }
            if word.is_empty() {
                break;
            }
            merge_push(&mut out, Inline::Text(rest[..at].to_string()));
            let w = word.to_string();
            out.push(match cmd.trim() {
                "c" | "p" => Inline::Code(w),
                "b" => Inline::Strong(vec![Inline::Text(w)]),
                _ => Inline::Emphasis(vec![Inline::Text(w)]),
            });
            rest = &rest[word_start + word.len()..];
        }
        merge_push(&mut out, Inline::Text(rest.to_string()));
    }
    out
}
