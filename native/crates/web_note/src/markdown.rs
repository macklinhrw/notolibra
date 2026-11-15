//! Defuddle's cleaned HTML to the vault's Markdown.
//!
//! Defuddle (run in the page) standardizes what it keeps: code blocks as
//! `<pre><code data-lang>`, math as `<math data-latex display>`, footnotes as
//! `<sup id="fnref:N"><a href="#fn:N">` with their list in `#footnotes`,
//! headings without anchors (docs/research/web-clipper/README.md). This
//! converts that set, and ordinary HTML besides, to:
//!
//! - ATX headings, `-` and `1.` lists (task lists `- [ ]`), `>` quotes and
//!   `> [!type]` callouts, `---` rules, `**`, `*`, `~~`, `==`;
//! - fenced code with its language, the fence longer than any run of
//!   backticks inside;
//! - GFM tables, spans flattened (a spanned cell repeats nothing: the cells
//!   it covers stay empty), a cell's paragraphs and items joined on one
//!   line (the app draws `<br>` as text);
//! - `<sup>`/`<sub>` as Unicode super- and subscripts (`10⁹`, `H₂O`) where
//!   every character has one, else as plain text (the app draws neither
//!   the tags nor `^x^`);
//! - `$…$` and `$$…$$` math from the LaTeX Defuddle keeps;
//! - `[^N]` footnotes, their definitions at the end;
//! - links and images made absolute against the page's address.
//!
//! **Escaping for the vault.** Text is escaped for CommonMark and for the
//! vault's own syntax, so a page's words never turn into structure: `#tag`
//! and a leading `#`, `[[`, `==`, `%%`, `~~`, `$` (math), `*`, `_`, `` ` ``,
//! `<tag`, `&entity;`, and list, quote and heading markers at line starts.
//!
//! The whole conversion is one walk over html5ever's DOM; a typical article
//! takes well under a millisecond.

use html5ever::tendril::TendrilSink as _;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use url::Url;

/// The Markdown, and the images it refers to (absolute addresses, in order,
/// without repeats), for saving them beside the note.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Converted {
    pub markdown: String,
    pub images: Vec<String>,
}

/// Converts `html` (a fragment or a document), resolving links and images
/// against `base`.
pub fn convert(html: &str, base: Option<&str>) -> Converted {
    let html: &str = &inline_pres(html);
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(html);
    let base = base.and_then(|b| Url::parse(b).ok());
    let body = find(&dom.document, "body").unwrap_or_else(|| dom.document.clone());
    let mut converter = Converter {
        base,
        footnotes: Vec::new(),
        images: Vec::new(),
        table_depth: 0,
        footnote_count: 0,
        headings: None,
        body: body.clone(),
    };
    let mut blocks = Vec::new();
    converter.blocks(&body, &mut blocks);
    let mut markdown = blocks.join("\n\n");
    if !converter.footnotes.is_empty() {
        let definitions: Vec<String> =
            converter.footnotes.iter().map(|(label, text)| format!("[^{label}]: {}", indent_rest(text, 4))).collect();
        if !markdown.is_empty() {
            markdown.push_str("\n\n");
        }
        markdown.push_str(&definitions.join("\n\n"));
    }
    Converted { markdown: tidy(&markdown), images: converter.images }
}

struct Converter {
    base: Option<Url>,
    /// Footnote definitions, label and Markdown, in the page's order.
    footnotes: Vec<(String, String)>,
    images: Vec<String>,
    /// Inside a table cell: line breaks become `<br>`.
    table_depth: usize,
    footnote_count: usize,
    /// Element ids naming a heading, and the heading's text: a page's
    /// `#section` links become the note's own heading links. Gathered at
    /// the first such link (most pages have none).
    headings: Option<std::collections::HashMap<String, String>>,
    body: Handle,
}

/// Ids of headings, and of elements inside or just around them.
fn heading_ids(node: &Handle, out: &mut std::collections::HashMap<String, String>) {
    for child in kids(node).iter() {
        if let Some(tag) = name(child)
            && matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
        {
            let text = collapse_whitespace(&text_content(child)).trim().to_owned();
            let mut ids = Vec::new();
            ids.extend(attr(child, "id"));
            ids.extend(attr(node, "id").filter(|_| kids(node).iter().filter(|c| matches!(c.data, NodeData::Element { .. })).count() == 1));
            let mut inner = Vec::new();
            find_all(child, &|n| attr_ref(n, "id", |_| ()).is_some(), &mut inner);
            ids.extend(inner.iter().filter_map(|n| attr(n, "id")));
            for id in ids {
                out.entry(id).or_insert_with(|| text.clone());
            }
        }
        heading_ids(child, out);
    }
}

/// Block-level elements (a `match`: compiled to a few comparisons).
fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "center"
            | "dd"
            | "details"
            | "dialog"
            | "dir"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "li"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
            | "iframe"
            | "video"
            | "audio"
            | "picture-block"
    )
}

/// Never content.
fn is_skipped(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "noscript"
            | "template"
            | "button"
            | "select"
            | "textarea"
            | "input"
            | "svg"
            | "canvas"
            | "object"
            | "embed"
            | "head"
            | "title"
            | "meta"
            | "link"
            | "nav"
    )
}

fn name(node: &Handle) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(&name.local),
        _ => None,
    }
}

fn is(node: &Handle, tag: &str) -> bool {
    matches!(&node.data, NodeData::Element { name, .. } if &*name.local == tag)
}

fn attr(node: &Handle, key: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter().find(|a| &*a.name.local == key).map(|a| a.value.to_string()),
        _ => None,
    }
}

/// `f` of the attribute `key`, without copying it.
fn attr_ref<R>(node: &Handle, key: &str, f: impl FnOnce(&str) -> R) -> Option<R> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter().find(|a| &*a.name.local == key).map(|a| f(&a.value)),
        _ => None,
    }
}

fn has_class(node: &Handle, class: &str) -> bool {
    attr_ref(node, "class", |c| c.split_whitespace().any(|c| c == class)).unwrap_or(false)
}

/// The children, owned (for the few places that keep them).
fn children(node: &Handle) -> Vec<Handle> {
    node.children.borrow().clone()
}

/// The children, borrowed: the walk only reads the DOM.
fn kids(node: &Handle) -> std::cell::Ref<'_, Vec<Handle>> {
    node.children.borrow()
}

fn find(node: &Handle, tag: &str) -> Option<Handle> {
    if is(node, tag) {
        return Some(node.clone());
    }
    kids(node).iter().find_map(|child| find(child, tag))
}

fn find_all(node: &Handle, test: &dyn Fn(&Handle) -> bool, out: &mut Vec<Handle>) {
    for child in kids(node).iter() {
        if test(child) {
            out.push(child.clone());
        } else {
            find_all(child, test, out);
        }
    }
}

/// All text below `node`, as is.
fn text_content(node: &Handle) -> String {
    let mut out = String::new();
    fn walk(node: &Handle, out: &mut String) {
        match &node.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { .. } if is(node, "br") => out.push('\n'),
            _ => kids(node).iter().for_each(|c| walk(c, out)),
        }
    }
    walk(node, &mut out);
    out
}

fn is_block(node: &Handle) -> bool {
    match name(node) {
        Some(tag) if is_block_tag(tag) => true,
        Some("math") => attr_ref(node, "display", |d| d == "block").unwrap_or(false),
        _ => false,
    }
}

/// `html` with each one-line `<pre><code>…</code></pre>` in the middle of a
/// sentence written as `<code>…</code>`: Defuddle's code standardizing wraps
/// some inline code in `<pre>` (the SRE book's "the rate of calls to
/// <pre><code>MakeRequest</code></pre> decreases"), and an HTML parser
/// would end the paragraph there.
fn inline_pres(html: &str) -> std::borrow::Cow<'_, str> {
    if !html.contains("<pre><code>") {
        return std::borrow::Cow::Borrowed(html);
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<pre><code>") {
        let before = &rest[..at];
        out.push_str(before);
        let after = &rest[at + "<pre><code>".len()..];
        let inline = after.find("</code></pre>").filter(|&end| !after[..end].contains(['\n', '<'])).filter(|&end| {
            // Mid-sentence: words right before it and right after it.
            let next = after[end + "</code></pre>".len()..].trim_start();
            !out.trim_end().ends_with('>') && !out.trim_end().is_empty() && !next.starts_with('<') && !next.is_empty()
        });
        match inline {
            Some(end) => {
                out.push_str("<code>");
                out.push_str(&after[..end]);
                out.push_str("</code>");
                rest = &after[end + "</code></pre>".len()..];
            }
            None => {
                out.push_str("<pre><code>");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

fn has_block_descendant(node: &Handle) -> bool {
    kids(node).iter().any(|c| is_block(c) || (matches!(c.data, NodeData::Element { .. }) && has_block_descendant(c)))
}

fn is_footnotes(node: &Handle) -> bool {
    attr_ref(node, "id", |id| id == "footnotes").unwrap_or(false)
        || ((is(node, "section") || is(node, "div") || is(node, "ol")) && has_class(node, "footnotes"))
}

impl Converter {
    // Blocks.

    /// The blocks of `node`'s children, appended to `out`. Runs of inline
    /// content become paragraphs.
    fn blocks(&mut self, node: &Handle, out: &mut Vec<String>) {
        let mut inline = String::new();
        for child in kids(node).iter() {
            let block = match &child.data {
                NodeData::Element { .. } => {
                    let tag = name(child).unwrap_or_default();
                    // A link around blocks (a card) stays one link.
                    !is_skipped(tag) && (is_block(child) || is_footnotes(child) || (tag != "a" && has_block_descendant(child)))
                }
                _ => false,
            };
            if block {
                self.flush(&mut inline, out);
                self.block(child, out);
            } else {
                self.inline(child, &mut inline);
            }
        }
        self.flush(&mut inline, out);
    }

    /// Inline content gathered so far, as a paragraph.
    fn flush(&mut self, inline: &mut String, out: &mut Vec<String>) {
        let paragraph = paragraph(inline);
        inline.clear();
        if !paragraph.is_empty() {
            out.push(paragraph);
        }
    }

    fn block(&mut self, node: &Handle, out: &mut Vec<String>) {
        let tag = name(node).unwrap_or_default();
        if is_footnotes(node) {
            self.footnote_list(node);
            return;
        }
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = tag[1..].parse::<usize>().unwrap_or(2);
                let mut text = String::new();
                self.inline_children(node, &mut text);
                let joined = text.replace('\n', " ");
                let text = collapse_spaces(&joined);
                let text = text.trim();
                if !text.is_empty() {
                    out.push(format!("{} {}", "#".repeat(level), text));
                }
            }
            "hr" => out.push("---".into()),
            "pre" => out.push(code_block(node)),
            "blockquote" => {
                let mut inner = Vec::new();
                self.blocks(node, &mut inner);
                let callout = attr(node, "data-callout");
                let quoted = quote(&inner.join("\n\n"));
                match callout {
                    Some(kind) => out.push(format!("> [!{}]\n{quoted}", kind.trim())),
                    None if !quoted.is_empty() => out.push(quoted),
                    None => {}
                }
            }
            "ul" | "ol" | "menu" | "dir" => {
                let list = self.list(node, tag == "ol");
                if !list.is_empty() {
                    out.push(list);
                }
            }
            "li" => {
                let item = self.list_item(node, "- ");
                out.push(item);
            }
            "table" => self.table(node, out),
            "figure" => {
                for child in children(node) {
                    if is(&child, "figcaption") {
                        let mut caption = String::new();
                        self.inline_children(&child, &mut caption);
                        let caption = paragraph(&caption);
                        if !caption.is_empty() {
                            out.push(format!("*{caption}*"));
                        }
                    } else if is_block(&child) || has_block_descendant(&child) {
                        self.block(&child, out);
                    } else {
                        let mut inline = String::new();
                        self.inline(&child, &mut inline);
                        self.flush(&mut inline, out);
                    }
                }
            }
            "details" => {
                for child in children(node) {
                    if is(&child, "summary") {
                        let mut summary = String::new();
                        self.inline_children(&child, &mut summary);
                        let summary = paragraph(&summary);
                        if !summary.is_empty() {
                            out.push(format!("**{summary}**"));
                        }
                    } else if matches!(child.data, NodeData::Element { .. }) && (is_block(&child) || has_block_descendant(&child)) {
                        self.block(&child, out);
                    } else {
                        let mut inline = String::new();
                        self.inline(&child, &mut inline);
                        self.flush(&mut inline, out);
                    }
                }
            }
            "dt" => {
                let mut term = String::new();
                self.inline_children(node, &mut term);
                let term = paragraph(&term);
                if !term.is_empty() {
                    out.push(format!("**{term}**"));
                }
            }
            "math" => {
                if let Some(latex) = latex(node) {
                    out.push(format!("$$\n{latex}\n$$"));
                }
            }
            "iframe" | "video" | "audio" => {
                let mut inline = String::new();
                self.inline(node, &mut inline);
                self.flush(&mut inline, out);
            }
            _ => self.blocks(node, out),
        }
    }

    fn list(&mut self, node: &Handle, ordered: bool) -> String {
        let start = if ordered { attr(node, "start").and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1) } else { 1 };
        let mut items: Vec<String> = Vec::new();
        let mut loose = false;
        for child in children(node) {
            if is(&child, "li") {
                let marker = if ordered { format!("{}. ", start + items.len()) } else { "- ".to_owned() };
                let item = self.list_item(&child, &marker);
                loose |= item.contains("\n\n");
                items.push(item);
            } else if is(&child, "ul") || is(&child, "ol") {
                // A list directly inside a list belongs to the item before it.
                let nested = self.list(&child, is(&child, "ol"));
                let width = if ordered { format!("{}. ", start + items.len().saturating_sub(1)).len() } else { 2 };
                match items.last_mut() {
                    Some(last) if !nested.is_empty() => {
                        last.push('\n');
                        last.push_str(&indent(&nested, width));
                    }
                    None if !nested.is_empty() => items.push(nested),
                    _ => {}
                }
            }
        }
        items.join(if loose { "\n\n" } else { "\n" })
    }

    fn list_item(&mut self, node: &Handle, marker: &str) -> String {
        // A task list item's checkbox.
        let mut boxes = Vec::new();
        find_all(node, &|n| is(n, "input") && attr(n, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")), &mut boxes);
        let task = boxes
            .first()
            .filter(|b| !has_block_ancestor_below(node, b))
            .map(|b| if attr(b, "checked").is_some() { "[x] " } else { "[ ] " });
        let mut blocks = Vec::new();
        self.blocks(node, &mut blocks);
        let width = marker.len();
        let mut item = String::from(marker);
        if let Some(task) = task {
            item.push_str(task);
        }
        let mut first = true;
        for (i, block) in blocks.iter().enumerate() {
            if first {
                item.push_str(&indent_rest(block, width));
                first = false;
                continue;
            }
            // A nested list follows its paragraph directly; other blocks make the item loose.
            let tight = is_list_block(block) && i > 0;
            item.push_str(if tight { "\n" } else { "\n\n" });
            item.push_str(&indent(block, width));
        }
        item.trim_end().to_owned()
    }

    fn table(&mut self, node: &Handle, out: &mut Vec<String>) {
        let mut rows = Vec::new();
        collect_rows(node, &mut rows);
        if rows.is_empty() {
            return;
        }
        let caption = children(node).into_iter().find(|c| is(c, "caption"));
        // The rows as a grid, spans flattened.
        let mut grid: Vec<Vec<Option<String>>> = Vec::new();
        let mut header_rows = 0;
        let mut pending: Vec<(usize, usize, usize)> = Vec::new(); // (row, col, remaining rowspan) occupied
        self.table_depth += 1;
        for (r, row) in rows.iter().enumerate() {
            let mut cells: Vec<Option<String>> = Vec::new();
            let all_th = children(row).iter().filter(|c| is(c, "td") || is(c, "th")).all(|c| is(c, "th"));
            if r == header_rows && all_th && grid.len() == r {
                header_rows += 1;
            }
            let mut col = 0;
            for cell in children(row).into_iter().filter(|c| is(c, "td") || is(c, "th")) {
                while pending.iter().any(|(_, c, left)| *c == col && *left > 0) {
                    cells.push(None);
                    col += 1;
                }
                let content = self.cell(&cell);
                let colspan = attr(&cell, "colspan").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).clamp(1, 50);
                let rowspan = attr(&cell, "rowspan").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).clamp(1, 500);
                cells.push(Some(content));
                for extra in 0..colspan {
                    if extra > 0 {
                        cells.push(None);
                    }
                    if rowspan > 1 {
                        pending.push((r, col + extra, rowspan - 1));
                    }
                }
                col += colspan;
            }
            while pending.iter().any(|(_, c, left)| *c == col && *left > 0) {
                cells.push(None);
                col += 1;
            }
            for slot in pending.iter_mut() {
                slot.2 = slot.2.saturating_sub(1);
            }
            pending.retain(|(_, _, left)| *left > 0);
            grid.push(cells);
        }
        self.table_depth -= 1;
        // Columns and rows with nothing in them (spacers, a layout table's
        // padding cells) are left out.
        let filled = |cell: &Option<String>| cell.as_deref().is_some_and(|c| !c.trim().is_empty());
        let width = grid.iter().map(Vec::len).max().unwrap_or(0);
        let kept: Vec<usize> = (0..width).filter(|&i| grid.iter().any(|row| row.get(i).is_some_and(filled))).collect();
        if kept.len() < width {
            for row in grid.iter_mut() {
                *row = kept.iter().map(|&i| row.get(i).cloned().flatten()).collect();
            }
        }
        let mut r = 0;
        grid.retain(|row| {
            let keep = r < header_rows || row.iter().any(filled);
            r += 1;
            keep
        });
        let columns = grid.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 || grid.is_empty() {
            return;
        }
        // Only a header left (its row below was empty controls): a line.
        if grid.len() == header_rows {
            let cells: Vec<String> = grid.iter().flatten().flatten().filter(|c| !c.trim().is_empty()).cloned().collect();
            out.push(cells.join(" · "));
            return;
        }
        // A one-column table is layout: its cells as blocks.
        if columns == 1 {
            for row in &rows {
                for cell in children(row).into_iter().filter(|c| is(c, "td") || is(c, "th")) {
                    self.blocks(&cell, out);
                }
            }
            return;
        }
        if let Some(caption) = caption {
            let mut text = String::new();
            self.inline_children(&caption, &mut text);
            let text = paragraph(&text);
            if !text.is_empty() {
                out.push(format!("*{text}*"));
            }
        }
        let line = |cells: &[Option<String>]| {
            let mut line = String::from("|");
            for i in 0..columns {
                let cell = cells.get(i).cloned().flatten().unwrap_or_default();
                line.push(' ');
                line.push_str(&cell);
                line.push_str(" |");
            }
            line
        };
        let mut lines = Vec::new();
        let header: Vec<Option<String>> = if header_rows > 0 { grid[0].clone() } else { vec![None; columns] };
        lines.push(line(&header));
        lines.push(format!("|{}", " --- |".repeat(columns)));
        for row in grid.iter().skip(if header_rows > 0 { 1 } else { 0 }) {
            lines.push(line(row));
        }
        out.push(lines.join("\n"));
    }

    /// A table cell's content on one line, pipes escaped: its paragraphs
    /// joined by a space after a sentence's end, else by ` · `, and list
    /// items as `• item`.
    fn cell(&mut self, cell: &Handle) -> String {
        let mut blocks = Vec::new();
        self.blocks(cell, &mut blocks);
        let mut joined = String::new();
        for line in blocks.iter().flat_map(|b| b.lines()).map(str::trim).filter(|l| !l.is_empty()) {
            let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| {
                let digits = line.bytes().take_while(u8::is_ascii_digit).count();
                (digits > 0 && line[digits..].starts_with(". ")).then(|| &line[digits + 2..])
            });
            if !joined.is_empty() {
                let sentence = joined.ends_with(['.', '!', '?', ':', ';']);
                joined.push_str(if item.is_some() || !sentence { " · " } else { " " });
            }
            match item {
                Some(text) => {
                    joined.push_str("• ");
                    joined.push_str(text);
                }
                None => joined.push_str(line),
            }
        }
        escape_pipes(&joined)
    }

    /// `#footnotes`: each item's content becomes a definition.
    fn footnote_list(&mut self, node: &Handle) {
        let mut items = Vec::new();
        find_all(node, &|n| is(n, "li"), &mut items);
        for item in items {
            let id = attr(&item, "id").unwrap_or_default();
            let label = footnote_label(&id).unwrap_or_else(|| {
                self.footnote_count += 1;
                self.footnote_count.to_string()
            });
            let mut blocks = Vec::new();
            self.blocks(&item, &mut blocks);
            let text = blocks.join("\n\n");
            let text = text.trim();
            if !text.is_empty() && !self.footnotes.iter().any(|(l, _)| l == &label) {
                self.footnotes.push((label, text.to_owned()));
            }
        }
    }

    // Inline.

    fn inline_children(&mut self, node: &Handle, out: &mut String) {
        for child in kids(node).iter() {
            self.inline(child, out);
        }
    }

    fn inline(&mut self, node: &Handle, out: &mut String) {
        let tag = match &node.data {
            NodeData::Text { contents } => {
                let drop_space = out.is_empty() || out.ends_with(' ') || out.ends_with('\n');
                push_text(out, &strip_invisible(&contents.borrow()), drop_space);
                return;
            }
            NodeData::Element { .. } => name(node).unwrap_or_default(),
            _ => return,
        };
        if is_skipped(tag) {
            return;
        }
        match tag {
            "br" => out.push('\n'),
            "strong" | "b" => self.wrap(node, "**", out),
            "em" | "i" | "cite" | "dfn" | "var" => self.wrap(node, "*", out),
            "del" | "s" | "strike" => self.wrap(node, "~~", out),
            "mark" => self.wrap(node, "==", out),
            "code" | "kbd" | "samp" | "tt" => {
                let text = text_content(node).replace('\n', " ");
                if !text.trim().is_empty() {
                    out.push_str(&code_span(&text));
                }
            }
            "a" => self.link(node, out),
            "img" => self.image(node, out),
            "picture" => {
                let image = children(node).into_iter().find(|c| is(c, "img"));
                if let Some(image) = image {
                    self.image(&image, out);
                }
            }
            "sup" => {
                if let Some(label) = footnote_ref(node) {
                    out.push_str(&format!("[^{label}]"));
                } else {
                    self.script(node, SUPERSCRIPTS, out);
                }
            }
            "sub" => self.script(node, SUBSCRIPTS, out),
            "q" => {
                out.push('“');
                self.inline_children(node, out);
                out.push('”');
            }
            "math" => {
                if let Some(latex) = latex(node) {
                    let latex = latex.replace('\n', " ");
                    if attr(node, "display").as_deref() == Some("block") {
                        out.push_str(&format!("$${latex}$$"));
                    } else {
                        out.push_str(&format!("${}$", latex.trim()));
                    }
                }
            }
            "iframe" | "video" | "audio" => self.media(node, tag, out),
            "pre" => {
                // Code inside inline content (a link, a cell): one code span.
                let text = text_content(node).replace('\n', " ");
                if !text.trim().is_empty() {
                    out.push_str(&code_span(&text));
                }
            }
            _ => {
                // Block elements reached in inline content keep their words apart.
                let block = is_block(node);
                if block && !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\n') {
                    out.push(' ');
                }
                self.inline_children(node, out);
                if block && !out.ends_with(' ') && !out.ends_with('\n') {
                    out.push(' ');
                }
            }
        }
    }

    /// `marker` around the children, spaces kept outside (`**a **b` → `**a** b`).
    fn wrap(&mut self, node: &Handle, marker: &str, out: &mut String) {
        let mut inner = String::new();
        self.inline_children(node, &mut inner);
        let trimmed = inner.trim();
        if trimmed.is_empty() {
            if inner.contains(' ') && !out.ends_with(' ') {
                out.push(' ');
            }
            return;
        }
        if inner.starts_with(' ') && !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
        out.push_str(marker);
        out.push_str(trimmed);
        out.push_str(marker);
        if inner.ends_with(' ') {
            out.push(' ');
        }
    }

    /// A superscript or subscript: in Unicode's when every character has
    /// one (`10⁹`, `H₂O`), else its text as is (`4th`).
    fn script(&mut self, node: &Handle, table: &[(char, char)], out: &mut String) {
        let mut inner = String::new();
        self.inline_children(node, &mut inner);
        let trimmed = inner.trim();
        let mapped: Option<String> = trimmed.chars().map(|c| table.iter().find(|(from, _)| *from == c).map(|(_, to)| *to)).collect();
        match mapped {
            Some(script) if !script.is_empty() => out.push_str(&script),
            _ => out.push_str(trimmed),
        }
    }

    fn link(&mut self, node: &Handle, out: &mut String) {
        let href = attr(node, "href").unwrap_or_default();
        let href = href.trim();
        // A footnote's way back to its reference.
        if has_class(node, "footnote-backref") || href.starts_with("#fnref") {
            return;
        }
        let mut inner = String::new();
        self.inline_children(node, &mut inner);
        let joined = if inner.contains('\n') {
            std::borrow::Cow::Owned(inner.replace('\n', " "))
        } else {
            std::borrow::Cow::Borrowed(inner.as_str())
        };
        let text = collapse_spaces(&joined);
        let text = text.trim();
        // A same-page link to a heading becomes the note's own heading link.
        if href.starts_with('#') && self.headings.is_none() {
            let mut headings = std::collections::HashMap::new();
            heading_ids(&self.body, &mut headings);
            self.headings = Some(headings);
        }
        if let Some(heading) = href.strip_prefix('#').and_then(|id| self.headings.as_ref()?.get(id))
            && !text.is_empty()
            && !heading.is_empty()
            && !heading.contains(['[', ']', '|', '#', '^'])
        {
            if inner.starts_with(' ') && !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            let label = text.replace('|', "\\|");
            if label == escape(heading) {
                out.push_str(&format!("[[#{heading}]]"));
            } else {
                out.push_str(&format!("[[#{heading}|{label}]]"));
            }
            if inner.ends_with(' ') {
                out.push(' ');
            }
            return;
        }
        // Other same-page anchors and scripts keep their words only.
        let target = if href.is_empty() || href.starts_with('#') || href.to_ascii_lowercase().starts_with("javascript:") {
            None
        } else {
            self.absolute(href)
        };
        match target {
            Some(url) if !text.is_empty() => {
                if inner.starts_with(' ') && !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
                out.push('[');
                out.push_str(text);
                out.push_str("](");
                out.push_str(&destination(&url));
                out.push(')');
                if inner.ends_with(' ') {
                    out.push(' ');
                }
            }
            _ => out.push_str(&inner),
        }
    }

    fn image(&mut self, node: &Handle, out: &mut String) {
        let source =
            attr(node, "src").filter(|s| !s.trim().is_empty() && !s.starts_with("data:")).or_else(|| attr(node, "data-src")).or_else(
                || attr(node, "srcset").and_then(|s| s.split(',').next().map(|c| c.split_whitespace().next().unwrap_or("").to_owned())),
            );
        let Some(source) = source.filter(|s| !s.trim().is_empty() && !s.starts_with("data:")) else { return };
        let Some(url) = self.absolute(source.trim()) else { return };
        // Alt text is text: escaped like any (some sites put markup in it).
        let alt = escape(collapse_whitespace(&attr(node, "alt").unwrap_or_default()).trim().replace(['[', ']'], "").as_str());
        if !self.images.contains(&url) {
            self.images.push(url.clone());
        }
        out.push_str("![");
        out.push_str(&alt);
        out.push_str("](");
        out.push_str(&destination(&url));
        out.push(')');
    }

    /// Video and frames: YouTube as an embed, others as links.
    fn media(&mut self, node: &Handle, tag: &str, out: &mut String) {
        let source = attr(node, "src").or_else(|| children(node).into_iter().find(|c| is(c, "source")).and_then(|s| attr(&s, "src")));
        let Some(url) = source.and_then(|s| self.absolute(s.trim())) else { return };
        if let Some(id) = youtube_id(&url) {
            out.push_str(&format!("![](https://www.youtube.com/watch?v={id})"));
            return;
        }
        let label = match tag {
            "video" => "Video",
            "audio" => "Audio",
            _ => "Embedded content",
        };
        let title = attr(node, "title")
            .map(|t| collapse_whitespace(&t).trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| label.to_owned());
        out.push_str(&format!("[{}]({})", escape(&title), destination(&url)));
    }

    fn absolute(&self, href: &str) -> Option<String> {
        // An address the URL parser would give back unchanged skips it.
        if plain_absolute(href) {
            return Some(href.to_owned());
        }
        let url = match &self.base {
            Some(base) => base.join(href).ok()?,
            None => Url::parse(href).ok()?,
        };
        matches!(url.scheme(), "http" | "https" | "mailto").then(|| url.to_string())
    }
}

/// Whether `href` is an absolute `http(s)` address that WHATWG URL
/// parsing serializes unchanged: a lowercase named host, then a path, and
/// only characters no part of it percent-encodes; no port, user, dot
/// segments or backslashes. Anything else is parsed.
const SUPERSCRIPTS: &[(char, char)] = &[
    ('0', '⁰'),
    ('1', '¹'),
    ('2', '²'),
    ('3', '³'),
    ('4', '⁴'),
    ('5', '⁵'),
    ('6', '⁶'),
    ('7', '⁷'),
    ('8', '⁸'),
    ('9', '⁹'),
    ('+', '⁺'),
    ('-', '⁻'),
    ('−', '⁻'),
    ('=', '⁼'),
    ('(', '⁽'),
    (')', '⁾'),
    ('n', 'ⁿ'),
    ('i', 'ⁱ'),
];
const SUBSCRIPTS: &[(char, char)] = &[
    ('0', '₀'),
    ('1', '₁'),
    ('2', '₂'),
    ('3', '₃'),
    ('4', '₄'),
    ('5', '₅'),
    ('6', '₆'),
    ('7', '₇'),
    ('8', '₈'),
    ('9', '₉'),
    ('+', '₊'),
    ('-', '₋'),
    ('−', '₋'),
    ('=', '₌'),
    ('(', '₍'),
    (')', '₎'),
];

fn plain_absolute(href: &str) -> bool {
    let rest = match href.strip_prefix("https://").or_else(|| href.strip_prefix("http://")) {
        Some(rest) => rest,
        None => return false,
    };
    let Some(slash) = rest.find('/') else { return false };
    let (host, path) = rest.split_at(slash);
    let host_ok = !host.is_empty()
        && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && host.bytes().any(|b| b.is_ascii_lowercase())
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && !host.contains("..");
    if !host_ok {
        return false;
    }
    if !path.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~!$&()*+,;=:@/?#%".contains(&b))
        || path.bytes().filter(|&b| b == b'#').count() > 1
    {
        return false;
    }
    // Dot segments, plain or encoded (`%2e`), are resolved by parsing.
    let path_only = path.split(['?', '#']).next().unwrap_or("");
    let encoded_dot = path_only.as_bytes().windows(3).any(|w| w[0] == b'%' && w[1] == b'2' && (w[2] == b'e' || w[2] == b'E'));
    !encoded_dot && !path_only.split('/').any(|segment| segment == "." || segment == "..")
}

fn has_block_ancestor_below(top: &Handle, node: &Handle) -> bool {
    // Whether `node` sits in a nested list of `top` (its checkbox isn't top's).
    let mut nested = false;
    fn walk(current: &Handle, target: &Handle, in_list: bool, found: &mut Option<bool>) {
        for child in children(current) {
            if std::rc::Rc::ptr_eq(&child, target) {
                *found = Some(in_list);
                return;
            }
            let list = in_list || is(&child, "ul") || is(&child, "ol");
            walk(&child, target, list, found);
            if found.is_some() {
                return;
            }
        }
    }
    let mut found = None;
    walk(top, node, false, &mut found);
    if let Some(value) = found {
        nested = value;
    }
    nested
}

fn collect_rows(node: &Handle, rows: &mut Vec<Handle>) {
    for child in children(node) {
        if is(&child, "tr") {
            rows.push(child.clone());
        } else if is(&child, "thead") || is(&child, "tbody") || is(&child, "tfoot") {
            collect_rows(&child, rows);
        }
    }
}

/// `fn:1`, `fn1`, `#fn:1` → `1`.
fn footnote_label(id: &str) -> Option<String> {
    let id = id.trim_start_matches('#');
    let rest = id.strip_prefix("fn:").or_else(|| id.strip_prefix("fn-")).or_else(|| id.strip_prefix("fn"))?;
    let label: String = rest.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
    (!label.is_empty()).then_some(label)
}

/// A footnote reference's label: `<sup id="fnref:1"><a href="#fn:1">`.
fn footnote_ref(sup: &Handle) -> Option<String> {
    let link = children(sup).into_iter().find(|c| is(c, "a"))?;
    let href = attr(&link, "href")?;
    let fragment = href.rsplit_once('#').map(|(_, f)| f)?;
    if !(fragment.starts_with("fn") || attr(sup, "id").is_some_and(|id| id.starts_with("fnref"))) {
        return None;
    }
    footnote_label(fragment).or_else(|| Some(text_content(&link).trim().to_owned()).filter(|t| !t.is_empty()))
}

/// The LaTeX of a `<math>`: Defuddle's `data-latex`, a TeX annotation, or `alttext`.
fn latex(node: &Handle) -> Option<String> {
    if let Some(latex) = attr(node, "data-latex").filter(|l| !l.trim().is_empty()) {
        return Some(latex.trim().to_owned());
    }
    let mut annotations = Vec::new();
    find_all(node, &|n| is(n, "annotation") && attr(n, "encoding").is_some_and(|e| e.contains("tex")), &mut annotations);
    if let Some(annotation) = annotations.first() {
        let text = text_content(annotation);
        if !text.trim().is_empty() {
            return Some(text.trim().to_owned());
        }
    }
    attr(node, "alttext").filter(|t| !t.trim().is_empty()).map(|t| t.trim().to_owned()).or_else(|| {
        let text = collapse_whitespace(&text_content(node));
        (!text.trim().is_empty()).then(|| text.trim().to_owned())
    })
}

fn code_block(pre: &Handle) -> String {
    let code = children(pre).into_iter().find(|c| is(c, "code"));
    let language = [Some(pre.clone()), code.clone()]
        .into_iter()
        .flatten()
        .find_map(|n| {
            attr(&n, "data-lang").or_else(|| attr(&n, "data-language")).filter(|l| !l.trim().is_empty()).or_else(|| {
                attr(&n, "class").and_then(|c| {
                    c.split_whitespace().find_map(|c| c.strip_prefix("language-").or_else(|| c.strip_prefix("lang-")).map(str::to_owned))
                })
            })
        })
        .map(|l| l.trim().to_lowercase())
        .filter(|l| l.chars().all(|c| c.is_alphanumeric() || "+#-_.".contains(c)))
        .unwrap_or_default();
    let mut text = text_content(pre).replace("\r\n", "\n").replace('\u{a0}', " ");
    while text.ends_with('\n') {
        text.pop();
    }
    while text.starts_with('\n') {
        text.remove(0);
    }
    let longest = longest_run(&text, '`');
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}{language}\n{text}\n{fence}")
}

fn code_span(text: &str) -> String {
    let fence = "`".repeat(longest_run(text, '`') + 1);
    let pad = text.starts_with('`') || text.ends_with('`');
    if pad { format!("{fence} {text} {fence}") } else { format!("{fence}{text}{fence}") }
}

fn longest_run(text: &str, c: char) -> usize {
    let (mut longest, mut run) = (0, 0);
    for ch in text.chars() {
        if ch == c {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    longest
}

fn youtube_id(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str()?.trim_start_matches("www.").trim_start_matches("m.");
    let id = match host {
        "youtube.com" | "youtube-nocookie.com" => {
            let path = parsed.path();
            path.strip_prefix("/embed/")
                .or_else(|| path.strip_prefix("/shorts/"))
                .map(str::to_owned)
                .or_else(|| parsed.query_pairs().find(|(k, _)| k == "v").map(|(_, v)| v.into_owned()))?
        }
        "youtu.be" => parsed.path().trim_start_matches('/').to_owned(),
        _ => return None,
    };
    let id: String = id.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    (!id.is_empty()).then_some(id)
}

/// A link or image destination: spaces, parentheses and angle brackets encoded.
pub fn destination(url: &str) -> std::borrow::Cow<'_, str> {
    if !url.bytes().any(|b| matches!(b, b' ' | b'(' | b')' | b'<' | b'>')) {
        return std::borrow::Cow::Borrowed(url);
    }
    let mut out = String::with_capacity(url.len() + 8);
    for c in url.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            _ => out.push(c),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Whether `c` draws nothing and joins nothing: soft hyphens, the
/// combining grapheme joiner, zero-width spaces, the word joiner, byte
/// order marks, invisible operators. Email preheaders pad with them.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{180e}' | '\u{200b}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// Text without characters that draw nothing ([`is_invisible`]), without
/// zero-width (non-)joiners that join nothing, and with each run of
/// spaces that holds a no-break space made one space.
fn strip_invisible(text: &str) -> std::borrow::Cow<'_, str> {
    if text.is_ascii() || !text.chars().any(|c| is_invisible(c) || matches!(c, '\u{a0}' | '\u{200c}' | '\u{200d}')) {
        return std::borrow::Cow::Borrowed(text);
    }
    let chars: Vec<char> = text.chars().filter(|&c| !is_invisible(c)).collect();
    let space = |c: char| c.is_whitespace() || matches!(c, '\u{200c}' | '\u{200d}');
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if !space(c) {
            out.push(c);
            i += 1;
            continue;
        }
        let end = chars[i..].iter().position(|&c| !space(c)).map_or(chars.len(), |n| i + n);
        let run = &chars[i..end];
        match run {
            // A joiner between two characters it can join.
            [j @ ('\u{200c}' | '\u{200d}')] if i > 0 && end < chars.len() => out.push(*j),
            // A lone no-break space between words.
            ['\u{a0}'] => out.push('\u{a0}'),
            _ if run.iter().all(|&c| matches!(c, '\u{200c}' | '\u{200d}')) && (i == 0 || end == chars.len()) => {}
            _ if run.iter().any(|c| c.is_whitespace()) => out.push(' '),
            _ => {}
        }
        i = end;
    }
    std::borrow::Cow::Owned(out)
}

/// HTML whitespace collapsed to single spaces. Runs without whitespace
/// are copied whole (HTML's whitespace is ASCII).
fn collapse_whitespace(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            out.push_str(&text[start..i]);
            out.push(' ');
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                i += 1;
            }
            start = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[start..]);
    out
}

/// Runs of spaces collapsed, outside code spans.
fn collapse_spaces(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("  ") {
        return std::borrow::Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'`' if i == 0 || bytes[i - 1] != b'\\' => {
                // A code span is copied through its matching fence.
                let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                let fence = &text[i..i + run];
                match text[i + run..].find(fence) {
                    Some(end) => i += run + end + run,
                    None => i += 1,
                }
            }
            b' ' if i > 0 && bytes[i - 1] == b' ' => {
                out.push_str(&text[copied..i]);
                i += 1;
                copied = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[copied..]);
    std::borrow::Cow::Owned(out)
}

/// Inline content as a paragraph: spaces collapsed, each line trimmed, line
/// starts escaped, a lone `$$…$$` as display math.
fn paragraph(inline: &str) -> String {
    let collapsed = collapse_spaces(inline);
    let collapsed = collapsed.trim();
    let mut text = String::with_capacity(collapsed.len() + 4);
    for (n, line) in collapsed.split('\n').enumerate() {
        if n > 0 {
            text.push('\n');
        }
        text.push_str(&escape_line_start(line.trim()));
    }
    let trimmed = text.trim();
    if trimmed.len() > 4 && trimmed.starts_with("$$") && trimmed.ends_with("$$") && trimmed[2..trimmed.len() - 2].find("$$").is_none() {
        return format!("$$\n{}\n$$", trimmed[2..trimmed.len() - 2].trim());
    }
    if trimmed.len() == text.len() { text } else { trimmed.to_owned() }
}

/// Text escaped for CommonMark and the vault's syntax.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    escape_into(&mut out, text);
    out
}

/// `escape`, written into `out`. Runs without a character that may need
/// escaping are copied whole; all of those characters are ASCII.
fn escape_into(out: &mut String, text: &str) {
    out.reserve(text.len());
    let bytes = text.as_bytes();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if !matches!(b, b'\\' | b'*' | b'_' | b'`' | b'[' | b']' | b'$' | b'#' | b'=' | b'%' | b'~' | b'<' | b'&') {
            continue;
        }
        let c = b as char;
        let prev = text[..i].chars().next_back();
        let next = text[i + 1..].chars().next();
        let escaped = match c {
            // A `_` inside a word (snake_case) is no emphasis.
            '_' => !(prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)),
            '\\' | '*' | '`' | '[' | ']' | '$' => true,
            // `#tag` (and `#` before a word); a lone `#` stays.
            '#' => next.is_some_and(|n| n.is_alphanumeric() || n == '_' || n == '-' || n == '/' || n == '#'),
            // `==`, `%%`, `~~`.
            '=' | '%' | '~' => next == Some(c) || prev == Some(c),
            '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || n == '/' || n == '!' || n == '?'),
            '&' => looks_like_entity(&text[i + 1..]),
            _ => false,
        };
        if escaped {
            out.push_str(&text[start..i]);
            out.push('\\');
            start = i;
        }
    }
    out.push_str(&text[start..]);
}

fn is_space(b: u8) -> bool {
    CLASS[b as usize] == SPACE
}

const SPACE: u8 = 1;
const SPECIAL: u8 = 2;
/// Each byte's class in text: HTML whitespace, a character that may need
/// escaping, or neither (copied as is).
static CLASS: [u8; 256] = {
    let mut table = [0u8; 256];
    let spaces = b" \t\n\r\x0c";
    let mut i = 0;
    while i < spaces.len() {
        table[spaces[i] as usize] = SPACE;
        i += 1;
    }
    let specials = b"\\*_`[]$#=%~<&";
    let mut i = 0;
    while i < specials.len() {
        table[specials[i] as usize] = SPECIAL;
        i += 1;
    }
    table
};

/// A text node into `out` in one pass: HTML whitespace collapsed to single
/// spaces (a leading one dropped when `drop_space`), then escaped as
/// `escape` does, judging neighbours as they read after collapsing.
fn push_text(out: &mut String, raw: &str, drop_space: bool) {
    out.reserve(raw.len());
    let bytes = raw.as_bytes();
    // `prev`: the last character of the collapsed text so far.
    let mut prev: Option<char> = None;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let class = CLASS[b as usize];
        if class == 0 {
            i += 1;
            continue;
        }
        if class == SPACE {
            out.push_str(&raw[start..i]);
            if i > 0 || !drop_space {
                out.push(' ');
                prev = Some(' ');
            }
            while i < bytes.len() && is_space(bytes[i]) {
                i += 1;
            }
            start = i;
            continue;
        }
        {
            let c = b as char;
            if i > start {
                prev = raw[..i].chars().next_back();
            }
            let next = raw[i + 1..].chars().next().map(|n| if n.is_ascii() && is_space(n as u8) { ' ' } else { n });
            let escaped = match c {
                '_' => !(prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)),
                '\\' | '*' | '`' | '[' | ']' | '$' => true,
                '#' => next.is_some_and(|n| n.is_alphanumeric() || n == '_' || n == '-' || n == '/' || n == '#'),
                '=' | '%' | '~' => next == Some(c) || prev == Some(c),
                '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || n == '/' || n == '!' || n == '?'),
                '&' => looks_like_entity(&raw[i + 1..]),
                _ => false,
            };
            if escaped {
                out.push_str(&raw[start..i]);
                out.push('\\');
                start = i;
            }
            prev = Some(c);
        }
        i += 1;
    }
    out.push_str(&raw[start..]);
}

/// Whether the text after a `&` reads as an entity (`amp;`, `#38;`).
fn looks_like_entity(rest: &str) -> bool {
    for (n, c) in rest.chars().take(33).enumerate() {
        if c == ';' {
            return n > 0;
        }
        if !(c.is_ascii_alphanumeric() || c == '#') {
            return false;
        }
    }
    false
}

/// Escapes what would start a block at a line's start.
fn escape_line_start(line: &str) -> std::borrow::Cow<'_, str> {
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return std::borrow::Cow::Borrowed("");
    }
    match bytes[0] {
        b'#' if !line.starts_with("\\#") => return std::borrow::Cow::Owned(format!("\\{line}")),
        b'>' => return std::borrow::Cow::Owned(format!("\\{line}")),
        b'-' | b'+' if bytes.get(1).is_none_or(|b| *b == b' ') => return std::borrow::Cow::Owned(format!("\\{line}")),
        b'-' if line.chars().all(|c| c == '-' || c == ' ') && line.matches('-').count() >= 3 => {
            return std::borrow::Cow::Owned(format!("\\{line}"));
        }
        b'=' if line.chars().all(|c| c == '=' || c == ' ') => return std::borrow::Cow::Owned(format!("\\{line}")),
        b'0'..=b'9' => {
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            let after = &line[digits..];
            if digits <= 9 && (after.starts_with(". ") || after.starts_with(") ") || after == "." || after == ")") {
                return std::borrow::Cow::Owned(format!("{}\\{}", &line[..digits], after));
            }
        }
        _ => {}
    }
    std::borrow::Cow::Borrowed(line)
}

fn escape_pipes(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    let mut previous = '\0';
    for c in cell.chars() {
        if c == '|' && previous != '\\' {
            out.push('\\');
        }
        out.push(c);
        previous = c;
    }
    out
}

fn quote(text: &str) -> String {
    text.lines().map(|line| if line.is_empty() { ">".to_owned() } else { format!("> {line}") }).collect::<Vec<_>>().join("\n")
}

fn indent(text: &str, width: usize) -> String {
    let pad = " ".repeat(width);
    text.lines().map(|line| if line.is_empty() { String::new() } else { format!("{pad}{line}") }).collect::<Vec<_>>().join("\n")
}

/// Every line but the first indented (a list item's or footnote's continuation).
fn indent_rest(text: &str, width: usize) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default().to_owned();
    let pad = " ".repeat(width);
    let rest: Vec<String> = lines.map(|line| if line.is_empty() { String::new() } else { format!("{pad}{line}") }).collect();
    if rest.is_empty() { first } else { format!("{first}\n{}", rest.join("\n")) }
}

fn is_list_block(block: &str) -> bool {
    let start = block.trim_start();
    start.starts_with("- ") || start.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// At most one blank line in a row, no trailing spaces, one final newline.
fn tidy(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len() + 1);
    let mut blank = 0;
    let mut fence: Option<String> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some(open) = &fence {
            if trimmed.starts_with(open.as_str()) && trimmed.trim_end().chars().all(|c| c == '`') {
                fence = None;
            }
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some(trimmed.chars().take_while(|c| *c == '`').collect());
        }
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    let trimmed = out.trim_matches('\n');
    if trimmed.is_empty() { String::new() } else { format!("{trimmed}\n") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(html: &str) -> String {
        convert(html, Some("https://example.com/blog/post")).markdown
    }

    #[test]
    fn spaces_collapse_outside_code_spans() {
        assert_eq!(collapse_spaces("a    b `c   d` e  f"), "a b `c   d` e f");
        assert_eq!(collapse_spaces("\\`x   y` z"), "\\`x y` z");
    }

    #[test]
    fn plain_addresses_skip_parsing_unchanged() {
        let base = Url::parse("https://example.com/a/").unwrap();
        for href in [
            "https://example.com/x/y?a=1&b=2#top",
            "https://sub.example.co.uk/path_(1)/file.png",
            "http://example.com/",
            "https://example.com/a%20b",
            "https://EXAMPLE.com/x",
            "https://example.com",
            "https://example.com:443/x",
            "https://example.com/a/../b",
            "https://example.com/a/%2E%2E/b",
            "https://example.com/a b",
            "https://example.com/q?x='y'",
            "https://127.0.0.1/x",
            "https://user@example.com/x",
            "https://example.com/a\\b",
            "https://example.com/é",
        ] {
            let parsed = base.join(href).unwrap().to_string();
            if plain_absolute(href) {
                assert_eq!(parsed, href, "{href}");
            }
        }
        assert!(plain_absolute("https://example.com/x/y?a=1&b=2#top"));
        assert!(!plain_absolute("https://EXAMPLE.com/x") && !plain_absolute("https://example.com") && !plain_absolute("/relative"));
    }

    #[test]
    fn headings_paragraphs_and_emphasis() {
        assert_eq!(
            md("<h2>Intro</h2><p>Some <strong>bold</strong> and <em> italic </em>text.</p>"),
            "## Intro\n\nSome **bold** and *italic* text.\n"
        );
        assert_eq!(md("<p>a<br>b</p>"), "a\nb\n");
        assert_eq!(md("<p><del>gone</del> <mark>marked</mark></p>"), "~~gone~~ ==marked==\n");
    }

    #[test]
    fn escapes_vault_syntax() {
        assert_eq!(
            md("<p>#rust is fun, costs $5 and $10, [[not a link]], ==not== %%no%% 2*3</p>"),
            "\\#rust is fun, costs \\$5 and \\$10, \\[\\[not a link\\]\\], \\=\\=not\\=\\= \\%\\%no\\%\\% 2\\*3\n"
        );
        assert_eq!(
            md("<p># not a heading</p><p>- not a list</p><p>1. not a list</p><p>&gt; no quote</p>"),
            "\\# not a heading\n\n\\- not a list\n\n1\\. not a list\n\n\\> no quote\n"
        );
        assert_eq!(
            md("<p>snake_case and _emphasis_ and &lt;div&gt; and &amp;amp;</p>"),
            "snake_case and \\_emphasis\\_ and \\<div> and \\&amp;\n"
        );
        assert_eq!(md("<p>C# and issue # 5</p>"), "C# and issue # 5\n");
    }

    #[test]
    fn links_and_images_absolute() {
        let converted = convert(
            "<p><a href=\"/about\">About</a> <a href=\"#top\">top</a> <img src=\"img/a b.png\" alt=\"A [b]\"></p>",
            Some("https://example.com/blog/post"),
        );
        assert_eq!(converted.markdown, "[About](https://example.com/about) top ![A b](https://example.com/blog/img/a%20b.png)\n");
        assert_eq!(converted.images, ["https://example.com/blog/img/a%20b.png"]);
        assert_eq!(md("<p><a href=\"javascript:void(0)\">x</a></p>"), "x\n");
        assert_eq!(
            md("<img src=\"/a.png\" alt=\"&lt;a href=&quot;x&quot;&gt;Teams&lt;/a&gt; $5\">"),
            "![\\<a href=\"x\">Teams\\</a> \\$5](https://example.com/a.png)\n"
        );
    }

    #[test]
    fn same_page_links_to_headings_become_heading_links() {
        let html = "<ul><li><a href=\"#setup\">Setup</a></li><li><a href=\"#use\">How to use</a></li><li><a href=\"#nowhere\">Gone</a></li></ul><h2 id=\"setup\">Setup</h2><div id=\"use\"><h2>Usage</h2></div>";
        assert_eq!(md(html), "- [[#Setup]]\n- [[#Usage|How to use]]\n- Gone\n\n## Setup\n\n## Usage\n");
    }

    #[test]
    fn code_blocks_keep_their_language_and_text() {
        assert_eq!(
            md("<pre><code data-lang=\"rust\">fn main() {\n    let x = 1;\n}\n</code></pre>"),
            "```rust\nfn main() {\n    let x = 1;\n}\n```\n"
        );
        assert_eq!(md("<pre><code class=\"language-py\">a = \"```\"</code></pre>"), "````py\na = \"```\"\n````\n");
        assert_eq!(md("<p>Use <code>a*b</code> or <code>`x`</code></p>"), "Use `a*b` or `` `x` ``\n");
    }

    #[test]
    fn lists_nested_and_tasks() {
        assert_eq!(md("<ul><li>one</li><li>two<ul><li>inner</li></ul></li></ul>"), "- one\n- two\n  - inner\n");
        assert_eq!(md("<ol start=\"3\"><li>c</li><li>d</li></ol>"), "3. c\n4. d\n");
        assert_eq!(
            md("<ul><li><input type=\"checkbox\" checked> done</li><li><input type=\"checkbox\"> todo</li></ul>"),
            "- [x] done\n- [ ] todo\n"
        );
        assert_eq!(md("<ul><li><p>first</p><p>more</p></li><li><p>second</p></li></ul>"), "- first\n\n  more\n\n- second\n");
    }

    #[test]
    fn empty_table_columns_and_rows_are_left_out() {
        let html = "<table><tr><td></td><td>Name</td><td> </td><td>Score</td></tr><tr><td></td><td></td><td></td><td></td></tr><tr><td></td><td>Ada</td><td></td><td>3</td></tr></table>";
        assert_eq!(md(html), "| | |\n| --- | --- |\n| Name | Score |\n| Ada | 3 |\n".replace("| | |", "|  |  |"));
        // A header over nothing: its cells as a line.
        assert_eq!(md("<table><tr><th>Lane</th><th>Search</th></tr><tr><td></td><td> </td></tr></table>"), "Lane · Search\n");
        // Padding columns around one real column: layout, its cells as blocks.
        assert_eq!(md("<table><tr><td></td><td><p>One</p><p>Two</p></td><td></td></tr></table>"), "One\n\nTwo\n");
    }

    #[test]
    fn invisible_padding_is_dropped() {
        // An email preheader's padding: combining grapheme joiners, zero-width
        // non-joiners, no-break spaces and soft hyphens.
        let padding = "\u{34f}\u{200c}\u{a0}\u{34f}\u{200c}\u{a0}\u{ad}\u{ad}\u{200b}";
        assert_eq!(md(&format!("<p>Hello{padding}</p><p>{padding}</p><p>World</p>")), "Hello\n\nWorld\n");
        // What they join stays: emoji sequences, words with a no-break space.
        assert_eq!(md("<p>\u{1f469}\u{200d}\u{1f4bb} 10\u{a0}km</p>"), "\u{1f469}\u{200d}\u{1f4bb} 10\u{a0}km\n");
    }

    #[test]
    fn tables_with_spans() {
        let html = "<table><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td colspan=\"2\">wide | cell</td></tr><tr><td>1</td><td><p>x</p><p>y</p></td></tr></tbody></table>";
        assert_eq!(md(html), "| A | B |\n| --- | --- |\n| wide \\| cell |  |\n| 1 | x · y |\n");
        assert_eq!(
            md(
                "<table><tr><th>A</th><th>B</th></tr><tr><td>k</td><td><p>One.</p><p>Two</p><ul><li>x</li><li>y</li></ul></td></tr></table>"
            ),
            "| A | B |\n| --- | --- |\n| k | One. Two · • x · • y |\n"
        );
        assert_eq!(md("<p>10<sup>9</sup> H<sub>2</sub>O, 4<sup>th</sup> and x<sup>n+1</sup></p>"), "10⁹ H₂O, 4th and xⁿ⁺¹\n");
        assert_eq!(md("<table><tr><td>layout</td></tr></table>"), "layout\n");
    }

    #[test]
    fn math_and_footnotes() {
        assert_eq!(md("<p>Euler: <math data-latex=\"e^{i\\pi}+1=0\"><mi>e</mi></math>.</p>"), "Euler: $e^{i\\pi}+1=0$.\n");
        assert_eq!(md("<math display=\"block\" data-latex=\"\\sum_i x_i\"></math>"), "$$\n\\sum_i x_i\n$$\n");
        let html = "<p>Claim<sup id=\"fnref:1\"><a href=\"#fn:1\">1</a></sup>.</p><div id=\"footnotes\"><ol><li class=\"footnote\" id=\"fn:1\"><p>Source. <a href=\"#fnref:1\" class=\"footnote-backref\">↩</a></p></li></ol></div>";
        assert_eq!(md(html), "Claim[^1].\n\n[^1]: Source.\n");
    }

    #[test]
    fn one_line_pre_in_a_paragraph_is_a_code_span() {
        assert_eq!(md("<p>calls to <pre><code>MakeRequest</code></pre> decrease</p>"), "calls to `MakeRequest` decrease\n");
        assert_eq!(md("<pre><code>MakeRequest</code></pre>"), "```\nMakeRequest\n```\n");
        assert_eq!(
            md("<ul><li>The frontend calls <pre><code>MakeRequest</code></pre> at a constant rate</li></ul>"),
            "- The frontend calls `MakeRequest` at a constant rate\n"
        );
        assert_eq!(md("<p>Run:</p> <pre><code>make</code></pre> <p>then</p>"), "Run:\n\n```\nmake\n```\n\nthen\n");
    }

    #[test]
    fn quotes_callouts_figures_and_video() {
        assert_eq!(md("<blockquote><p>One</p><p>Two</p></blockquote>"), "> One\n>\n> Two\n");
        assert_eq!(
            md("<figure><img src=\"/a.png\" alt=\"A\"><figcaption>The caption</figcaption></figure>"),
            "![A](https://example.com/a.png)\n\n*The caption*\n"
        );
        assert_eq!(
            md("<iframe src=\"https://www.youtube.com/embed/dQw4w9WgXcQ?si=1\"></iframe>"),
            "![](https://www.youtube.com/watch?v=dQw4w9WgXcQ)\n"
        );
    }

    #[test]
    fn skips_scripts_and_keeps_words_apart() {
        assert_eq!(md("<div>a<script>evil()</script><div>b</div>c</div>"), "a\n\nb\n\nc\n");
        // A link around blocks (a card) stays one link.
        assert_eq!(md("<a href=\"/x\"><div>Title</div><div>Sub</div></a>"), "[Title Sub](https://example.com/x)\n");
    }
}
