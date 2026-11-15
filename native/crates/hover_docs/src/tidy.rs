//! The last pass over a lifted [`Doc`]: soft breaks become spaces, runs of
//! spaces collapse, ends are trimmed, bare URLs become links, and Sphinx
//! roles (`:ref:\`User Guide <x>\``, `:class:\`~a.B\``) show their text,
//! since their targets can't be resolved. Empty paragraphs go.

use crate::convert::{SOFT, is_soft};
use crate::text::{merge_push, trim};
use crate::{Block, Doc, Inline, Section, links};

pub(crate) fn doc(doc: &mut Doc, python: bool) {
    if python {
        named_links(doc);
    }
    if let Some(d) = doc.deprecated.take() {
        doc.deprecated = Some(inlines(d, python));
    }
    doc.summary = inlines(std::mem::take(&mut doc.summary), python);
    doc.body = blocks(std::mem::take(&mut doc.body), python);
    for Section { entries, blocks: free, .. } in &mut doc.sections {
        *free = blocks(std::mem::take(free), python);
        for entry in entries {
            entry.description = blocks(std::mem::take(&mut entry.description), python);
        }
    }
    if let Some(link) = doc.docs_link.as_mut() {
        link.text = inlines(std::mem::take(&mut link.text), python);
    }
}

pub(crate) fn blocks(blocks: Vec<Block>, python: bool) -> Vec<Block> {
    blocks
        .into_iter()
        .filter_map(|block| {
            Some(match block {
                Block::Paragraph(p) => {
                    let p = inlines(p, python);
                    if p.is_empty() {
                        return None;
                    }
                    Block::Paragraph(p)
                }
                Block::Heading { level, content } => Block::Heading { level, content: inlines(content, python) },
                // reST's `.. math::` arrives from ty as a code block of TeX.
                Block::Code(code) if python && crate::tex::looks_like_tex(&code.text) => {
                    Block::Math(code.text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"))
                }
                Block::List { ordered, items } => {
                    Block::List { ordered, items: items.into_iter().map(|item| self::blocks(item, python)).collect() }
                }
                Block::Quote(inner) => Block::Quote(self::blocks(inner, python)),
                Block::Table { header, rows } => Block::Table {
                    header: header.into_iter().map(|c| inlines(c, python)).collect(),
                    rows: rows.into_iter().map(|r| r.into_iter().map(|c| inlines(c, python)).collect()).collect(),
                },
                other => other,
            })
        })
        .collect()
}

pub(crate) fn inlines(run: Vec<Inline>, python: bool) -> Vec<Inline> {
    let run = roles(run, python);
    let mut out: Vec<Inline> = Vec::with_capacity(run.len());
    for inline in run {
        let inline = match inline {
            i if is_soft(&i) => Inline::Text(" ".into()),
            Inline::Text(t) => Inline::Text(t),
            // ty escapes `_` at line starts even inside code spans.
            Inline::Code(c) if python && c.contains("\\_") => Inline::Code(c.replace("\\_", "_")),
            Inline::Emphasis(c) => Inline::Emphasis(inlines(c, python)),
            Inline::Strong(c) => Inline::Strong(inlines(c, python)),
            Inline::Strike(c) => Inline::Strike(inlines(c, python)),
            Inline::Link(mut l) => {
                l.text = inlines(l.text, python);
                Inline::Link(l)
            }
            other => other,
        };
        merge_push(&mut out, inline);
    }
    for inline in &mut out {
        if let Inline::Text(t) = inline
            && t.contains("  ")
        {
            *t = collapse_spaces(t);
        }
    }
    // A break that starts a line, or ends one, has nothing to break.
    let out = trim(out);
    links::linkify(out)
}

fn collapse_spaces(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut space = false;
    for c in t.chars() {
        if c == ' ' {
            if !space {
                out.push(c);
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// Sphinx roles before code spans: `:ref:` (parsed as text) then
/// `` `User Guide <sample_generators>` `` → "User Guide"; `:class:` then
/// `` `~foo.Bar` `` → `Bar`. Pyright already drops the role but keeps the
/// `Title <target>` form, so in Python docs that form alone is a role too.
fn roles(run: Vec<Inline>, python: bool) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::with_capacity(run.len());
    for inline in run {
        let Inline::Code(code) = &inline else {
            out.push(inline);
            continue;
        };
        let role = match out.last_mut() {
            Some(Inline::Text(t)) if t != SOFT => strip_role(t),
            _ => None,
        };
        if matches!(out.last(), Some(Inline::Text(t)) if t.is_empty()) {
            out.pop();
        }
        let titled = titled_target(code);
        match role {
            // `:math:` (ty keeps the role; Pyright drops it, leaving TeX in a code span).
            Some(role) if role == "math" => out.push(Inline::Math(code.trim().to_string())),
            None if python && crate::tex::looks_like_tex(code) => out.push(Inline::Math(code.trim().to_string())),
            Some(role) => {
                let display = titled.unwrap_or_else(|| short_name(code));
                if matches!(role.as_str(), "ref" | "term" | "doc" | "numref" | "download" | "abbr" | "envvar" | "pep" | "rfc") {
                    merge_push(&mut out, Inline::Text(display));
                } else {
                    out.push(Inline::Code(display));
                }
            }
            None if python && titled.is_some() => merge_push(&mut out, Inline::Text(titled.unwrap())),
            None => out.push(inline),
        }
    }
    out
}

/// reST's named hyperlinks: `` `complex normal distribution`_ `` with a
/// `.. _complex normal distribution: https://…` target elsewhere become a
/// link, and the target lines go.
fn named_links(doc: &mut Doc) {
    let mut targets: Vec<(String, String)> = Vec::new();
    let mut take = |blocks: &mut Vec<Block>| {
        blocks.retain(|block| {
            let Block::Paragraph(run) = block else { return true };
            match target_of(run) {
                Some(target) => {
                    targets.push(target);
                    false
                }
                None => true,
            }
        });
    };
    take(&mut doc.body);
    for section in &mut doc.sections {
        take(&mut section.blocks);
    }
    if targets.is_empty() {
        return;
    }
    let link = |run: &mut Vec<Inline>| {
        let mut i = 0;
        while i + 1 < run.len() {
            let (Inline::Code(name), Inline::Text(after)) = (&run[i], &run[i + 1]) else {
                i += 1;
                continue;
            };
            let found = after.starts_with('_').then(|| targets.iter().find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))).flatten();
            if let Some((_, url)) = found
                && let Some(target) = links::target(url)
            {
                let rest = after[1..].to_string();
                run[i] = Inline::Link(crate::Link { text: vec![Inline::Text(name.trim().to_string())], target });
                run[i + 1] = Inline::Text(rest);
            }
            i += 1;
        }
    };
    each_run(doc, &link);
}

/// `.. _name: url` → (name, url).
fn target_of(run: &[Inline]) -> Option<(String, String)> {
    let mut text = String::new();
    let mut url = None;
    for inline in run {
        match inline {
            Inline::Text(t) | Inline::Code(t) => text.push_str(t),
            Inline::Emphasis(c) | Inline::Strong(c) => text.push_str(&crate::text::plain(c)),
            Inline::Link(l) => {
                if let crate::LinkTarget::Web(u) = &l.target {
                    url = Some(u.clone());
                }
                text.push_str(&crate::text::plain(&l.text));
            }
            _ => {}
        }
    }
    let rest = text.trim().strip_prefix(".. _")?;
    let (name, link) = rest.split_once(':')?;
    let link = url.unwrap_or_else(|| link.trim().to_string());
    (!name.trim().is_empty() && link.starts_with("http")).then(|| (name.trim().to_string(), link))
}

/// Every run of inlines in the doc.
fn each_run(doc: &mut Doc, f: &impl Fn(&mut Vec<Inline>)) {
    fn walk(blocks: &mut [Block], f: &impl Fn(&mut Vec<Inline>)) {
        for block in blocks {
            match block {
                Block::Paragraph(run) | Block::Heading { content: run, .. } => f(run),
                Block::List { items, .. } => items.iter_mut().for_each(|item| walk(item, f)),
                Block::Quote(inner) => walk(inner, f),
                _ => {}
            }
        }
    }
    f(&mut doc.summary);
    walk(&mut doc.body, f);
    for section in &mut doc.sections {
        walk(&mut section.blocks, f);
        for entry in &mut section.entries {
            walk(&mut entry.description, f);
        }
    }
}

/// Removes a role (`:ref:`, `:py:func:`) from the end of `text`; returns its name.
fn strip_role(text: &mut String) -> Option<String> {
    let body = text.strip_suffix(':')?;
    let start = body.len() - body.bytes().rev().take_while(|b| b.is_ascii_lowercase() || matches!(b, b':' | b'-')).count();
    let role = body[start..].strip_prefix(':')?;
    if body[..start].chars().last().is_some_and(|c| c.is_alphanumeric()) {
        return None;
    }
    let name = role.rsplit(':').next()?.to_string();
    if name.is_empty() || name.starts_with('-') {
        return None;
    }
    text.truncate(start);
    Some(name)
}

/// `Title <target>` → `Title`.
fn titled_target(code: &str) -> Option<String> {
    let code = code.trim();
    let open = code.rfind(" <")?;
    let target = code[open + 2..].strip_suffix('>')?;
    let title = code[..open].trim();
    (!title.is_empty() && !target.is_empty() && !target.contains(char::is_whitespace) && !title.contains(['<', '>', '`']))
        .then(|| title.to_string())
}

/// `~foo.Bar` → `Bar`; `!x` → `x`.
fn short_name(code: &str) -> String {
    let code = code.trim().trim_start_matches('!');
    match code.strip_prefix('~') {
        Some(path) => path.rsplit('.').next().unwrap_or(path).to_string(),
        None => code.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Inline {
        Inline::Text(s.into())
    }

    #[test]
    fn sphinx_roles() {
        let out = inlines(
            vec![
                t("Read the :ref:"),
                Inline::Code("User Guide <sample_generators>".into()),
                t(" and :class:"),
                Inline::Code("~sklearn.utils.Bunch".into()),
                t(" or :py:func:"),
                Inline::Code("make_moons".into()),
                t("."),
            ],
            true,
        );
        assert_eq!(
            out,
            vec![t("Read the User Guide and "), Inline::Code("Bunch".into()), t(" or "), Inline::Code("make_moons".into()), t(".")]
        );
        // Pyright drops the role and keeps the title form.
        assert_eq!(inlines(vec![t("See "), Inline::Code("Glossary <random_state>".into()), t(".")], true), vec![t("See Glossary.")]);
        assert_eq!(inlines(vec![t("ratio:"), Inline::Code("x".into())], false), vec![t("ratio:"), Inline::Code("x".into())]);
    }
}
