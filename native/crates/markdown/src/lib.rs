//! Rust port of `@lezer/markdown` (MIT, Copyright (C) 2020 Marijn Haverbeke
//! and others; see `LICENSE-LEZER`) with the Notolibra editor's
//! configuration: CommonMark, GFM (tables, task lists, strikethrough,
//! autolinks), Subscript, Superscript, Emoji, `==highlight==` and `$`/`$$`
//! math, matching `markdown({ base: markdownLanguage, extensions: [mathSyntax,
//! highlightSyntax] })` in `src/components/MarkdownEditor.tsx`.
//!
//! The tree has the same node names and boundaries as Lezer's, so rules
//! written against the Electron editor's tree port directly. Positions are
//! UTF-8 byte offsets into the parsed text (Lezer's are UTF-16 indices; the
//! golden tests convert). See `docs/native-editor.md`.
//!
//! This file is the public API contract other crates code against.

mod block;
mod chars;
mod element;
mod html;
mod inline;
mod tree;
mod unicode;

pub use tree::{Children, Node, NodeKind, RawNode, Tree};

/// Parses a whole document.
pub fn parse(text: &str) -> Tree {
    assert!(
        text.len() < u32::MAX as usize,
        "documents are limited to 4 GiB"
    );
    let doc = block::parse_document(text, Mode::default());
    Tree::from_raw(element::flatten(doc))
}

/// Whether a link reference label (its raw source) is defined.
pub type Defined<'a> = &'a dyn Fn(&str) -> bool;

/// How a parse departs from the editor's: micromark's reference links and
/// list interruption (`defined`), CommonMark alone (`plain`), and neither
/// `$` math nor GFM URL literals (`remark`: remark-gfm finds those after
/// parsing, by its own rules).
#[derive(Clone, Copy, Default)]
pub(crate) struct Mode<'a> {
    pub defined: Option<Defined<'a>>,
    pub plain: bool,
    pub remark: bool,
}

/// Parses with CommonMark alone, `@lezer/markdown`'s base `parser`: no GFM
/// or editor extensions. Unlike Lezer, which can't know a document's
/// definitions, a reference link or image (`[text]`, `[text][]`,
/// `[text][label]`) is a `Link`/`Image` only when `defined(label)`;
/// otherwise its brackets are text and earlier openers stay usable, as in
/// CommonMark's algorithm and micromark (the Electron app's
/// `mdast-util-from-markdown`). Callers find the labels with a first parse
/// (`LinkReference` blocks don't depend on inline content).
pub fn parse_commonmark(text: &str, defined: Defined<'_>) -> Tree {
    parse_micromark(text, defined, false)
}

/// [`parse_commonmark`]'s reference links and list interruption, with the
/// editor's extensions when `extensions` is set, except math and GFM's URL
/// literals: close to how remark-gfm reads (it has no math, and links URL
/// literals after parsing by its own rules, which callers apply).
pub fn parse_micromark(text: &str, defined: Defined<'_>, extensions: bool) -> Tree {
    assert!(
        text.len() < u32::MAX as usize,
        "documents are limited to 4 GiB"
    );
    let doc = block::parse_document(text, Mode { defined: Some(defined), plain: !extensions, remark: true });
    Tree::from_raw(element::flatten(doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deep nesting must not overflow the (2 MiB) test-thread stack:
    /// flattening, mark injection and dropping are all iterative.
    #[test]
    fn deep_nesting() {
        let n = 20_000;
        let text = format!("> {}b\n> {}\n", "*a ".repeat(n), " c*".repeat(n));
        let tree = parse(&text);
        assert_eq!(
            tree.raw()
                .iter()
                .filter(|node| node.kind == NodeKind::Emphasis)
                .count(),
            n
        );
        assert!(
            tree.raw()
                .iter()
                .any(|node| node.kind == NodeKind::QuoteMark && node.from > 2)
        );
        let quotes = format!("{} a\n", ">".repeat(n));
        assert_eq!(
            parse(&quotes)
                .raw()
                .iter()
                .filter(|node| node.kind == NodeKind::Blockquote)
                .count(),
            n
        );
    }

    #[test]
    fn root_spans_text() {
        for text in ["", "\n", "a", "# h\n\n- x\n", "> q\n>"] {
            let tree = parse(text);
            assert_eq!(
                (tree.root().from(), tree.root().to()),
                (0, text.len() as u32)
            );
        }
    }
}
