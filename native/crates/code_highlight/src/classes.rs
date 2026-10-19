//! Tree-sitter capture names to token classes.
//!
//! The Electron app colours code with `codeHighlighter` in `src/lib/code-highlight.ts`, a
//! `tagHighlighter` over Lezer's `tags`. Tree-sitter grammars name their captures differently, so
//! each capture below is mapped to the class its closest Lezer tag resolves to under that
//! highlighter (a tag takes the class of its nearest mapped ancestor: `variableName` → `name`,
//! `tagName` → `typeName`, `self` → its own entry, and so on). `None` is `tok-plain` or a tag the
//! highlighter leaves uncoloured (punctuation, headings, emphasis, monospace).
//!
//! `tree-sitter-highlight` resolves a capture to the entry with the most dot-separated parts that
//! all occur in it, so `function.method.builtin` takes `function.method` and an unlisted
//! `keyword.whatever` takes `keyword`. Captures matching nothing stay plain.
//!
//! The `md.*`, `meta`, `processing` and `annotation` names are this crate's own, used by the
//! Markdown queries and the per-language query edits in `grammars.rs`.

use crate::TokenClass::{self, *};

/// `(capture name, class)`, the table documented in the crate README.
pub(crate) static CAPTURES: &[(&str, Option<TokenClass>)] = &[
    // keyword, operatorKeyword, modifier, controlKeyword, definitionKeyword, moduleKeyword → tok-keyword
    ("keyword", Some(Keyword)),
    ("conditional", Some(Keyword)),
    ("repeat", Some(Keyword)),
    ("include", Some(Keyword)),
    ("exception", Some(Keyword)),
    ("storageclass", Some(Keyword)),
    ("type.qualifier", Some(Keyword)),
    // name, variableName, propertyName, attributeName, macroName, character → tok-name
    ("variable", Some(Name)),
    ("parameter", Some(Name)),
    ("variable.parameter", Some(Name)),
    ("variable.member", Some(Name)),
    ("property", Some(Name)),
    ("field", Some(Name)),
    ("attribute", Some(Name)),
    ("character", Some(Name)),
    ("function.macro", Some(Name)),
    ("constant.macro", Some(Name)),
    ("string.special.key", Some(Name)),
    ("md.entity", Some(Name)),
    // function(variableName), function(propertyName), labelName → tok-function
    ("function", Some(Function)),
    ("method", Some(Function)),
    ("function.call", Some(Function)),
    ("function.method", Some(Function)),
    ("function.builtin", Some(Function)),
    ("label", Some(Function)),
    ("md.label", Some(Function)),
    // number, bool, atom, self, constant(name), standard(name), typeName, className, tagName,
    // namespace, annotation → tok-number
    ("number", Some(Number)),
    ("float", Some(Number)),
    ("boolean", Some(Number)),
    ("constant", Some(Number)),
    ("constant.builtin", Some(Number)),
    ("type", Some(Number)),
    ("type.builtin", Some(Number)),
    ("constructor", Some(Number)),
    ("namespace", Some(Number)),
    ("module", Some(Number)),
    ("tag", Some(Number)),
    ("variable.builtin", Some(Number)),
    ("string.special.symbol", Some(Number)),
    ("annotation", Some(Number)),
    // operator, escape, regexp, url, link, special(string) → tok-operator
    ("operator", Some(Operator)),
    ("escape", Some(Operator)),
    ("string.escape", Some(Operator)),
    ("character.special", Some(Operator)),
    ("string.regex", Some(Operator)),
    ("string.regexp", Some(Operator)),
    ("string.special", Some(Operator)),
    ("text.uri", Some(Operator)),
    ("md.url", Some(Operator)),
    ("md.link", Some(Operator)),
    ("md.escape", Some(Operator)),
    // comment, meta → tok-comment
    ("comment", Some(Comment)),
    ("meta", Some(Comment)),
    // string, processingInstruction → tok-string
    ("string", Some(String)),
    ("processing", Some(String)),
    ("md.mark", Some(String)),
    // invalid → tok-invalid
    ("error", Some(Invalid)),
    ("tag.error", Some(Invalid)),
    // punctuation, separator, brackets, definition(name), content, headings → plain
    ("punctuation", None),
    ("delimiter", None),
    ("embedded", None),
    ("none", None),
    ("spell", None),
    ("text", None),
];

/// The names handed to `HighlightConfiguration::configure`.
pub(crate) fn names() -> Vec<&'static str> {
    CAPTURES.iter().map(|(name, _)| *name).collect()
}

/// The class for a highlight index `tree-sitter-highlight` reports.
pub(crate) fn class(index: usize) -> Option<TokenClass> {
    CAPTURES.get(index).and_then(|(_, class)| *class)
}
