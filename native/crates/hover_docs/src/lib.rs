//! Language servers' docs as one structured document (October 31, 2026;
//! docs/research/hover-docs.md, design: docs/design/hover/round1.html,
//! direction B "Quick Help", chosen by Macklin): hover, completion and
//! signature-help docs from any server, in any doc convention (Python
//! docstrings in reST, Google, NumPy or Epytext as ty and Pyright send them;
//! JSDoc as tsgo and TypeScript send it; Go doc comments; Doxygen from
//! clangd; rustdoc; Javadoc from jdtls), lifted into [`Doc`]: a signature,
//! a deprecation notice, a summary, the rest of the prose, and labelled
//! sections (Parameters, Returns, Raises, Example, See also…). What can't be
//! lifted stays in the body as Markdown blocks, so nothing is lost.
//!
//! How it works (`lift.rs`): the reply's shapes become parts (Markdown,
//! plain text, code); Markdown is parsed with the workspace's parser into
//! blocks (`convert.rs`); the signature is taken (`signature.rs`); the
//! server's own conventions are lifted (`clangd.rs`, `typescript.rs`,
//! `servers.rs` for gopls, jdtls and rust-analyzer, `python.rs` for reST and
//! Epytext field lists); then sections marked by headings, labels,
//! directives or bold admonitions (`sections.rs`); and a last pass tidies
//! the text (`tidy.rs`). Docs over 100 KB are cut first (`cap.rs`).
//! `cargo run -p hover_docs --example dump` prints the result for every
//! captured reply.
//!
//! INTERFACE CONTRACT (the app's renderer is written against these items;
//! keep their names and shapes): [`Doc`], [`Section`], [`SectionKind`],
//! [`Entry`], [`Block`], [`Inline`], [`Link`], [`LinkTarget`],
//! [`Source`], [`Markup`], [`from_hover`], [`from_markup`].

use serde_json::Value;

mod cap;
mod clangd;
mod convert;
mod lift;
mod links;
mod python;
mod sections;
mod servers;
mod signature;
#[cfg(test)]
mod tests;
mod tex;
mod text;
mod tidy;
mod typescript;

/// Which server (or convention) produced the docs: each has its own shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Source {
    Ty,
    Pyright,
    /// tsgo and typescript-language-server.
    TypeScript,
    Gopls,
    Clangd,
    RustAnalyzer,
    Jdtls,
    #[default]
    Other,
}

impl Source {
    /// From a `code_lsp::ServerSpec` id (`ty`, `pyright`, `typescript`, …).
    pub fn from_server_id(id: &str) -> Source {
        match id {
            "ty" => Source::Ty,
            "pyright" | "basedpyright" => Source::Pyright,
            "typescript" | "tsgo" => Source::TypeScript,
            "gopls" => Source::Gopls,
            "clangd" => Source::Clangd,
            "rust-analyzer" => Source::RustAnalyzer,
            "jdtls" => Source::Jdtls,
            _ => Source::Other,
        }
    }
}

/// Docs text and its kind, as LSP's `MarkupContent` has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Markup {
    Markdown(String),
    /// Shown as sent: whitespace and line breaks kept.
    PlainText(String),
}

/// The structured docs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    /// The declaration, in the code's language (drawn in a band, coloured).
    pub signature: Option<CodeBlock>,
    /// `@deprecated`, `.. deprecated::`, rustdoc's deprecation…: drawn as a banner.
    pub deprecated: Option<Vec<Inline>>,
    /// The first paragraph (drawn larger).
    pub summary: Vec<Inline>,
    /// The rest of the prose, in order.
    pub body: Vec<Block>,
    pub sections: Vec<Section>,
    /// The footer's links: the online docs (pkg.go.dev, docs.rs…).
    pub docs_link: Option<Link>,
    /// A small note for the footer (`<stdio.h>` that provides a C function).
    pub provided_by: Option<String>,
}

impl Doc {
    pub fn is_empty(&self) -> bool {
        self.signature.is_none() && self.deprecated.is_none() && self.summary.is_empty() && self.body.is_empty() && self.sections.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeBlock {
    /// A Code applet language id (`python`, `typescript`, `go`, `cpp`…), or empty.
    pub language: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub kind: SectionKind,
    /// Named things (parameters, returned values, raised exceptions).
    pub entries: Vec<Entry>,
    /// Free content (an example's code, a note's prose).
    pub blocks: Vec<Block>,
}

/// A section's label, in display order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Parameters,
    /// Type parameters / generics.
    TypeParameters,
    Returns,
    Yields,
    /// Raises, Throws, Errors.
    Raises,
    /// rustdoc's Panics.
    Panics,
    /// rustdoc's Safety.
    Safety,
    Example,
    Note,
    Warning,
    SeeAlso,
    /// Any other labelled part (its label as written: `Attributes`, `Since`…).
    Other(String),
}

impl SectionKind {
    pub fn label(&self) -> &str {
        match self {
            SectionKind::Parameters => "Parameters",
            SectionKind::TypeParameters => "Type parameters",
            SectionKind::Returns => "Returns",
            SectionKind::Yields => "Yields",
            SectionKind::Raises => "Raises",
            SectionKind::Panics => "Panics",
            SectionKind::Safety => "Safety",
            SectionKind::Example => "Example",
            SectionKind::Note => "Note",
            SectionKind::Warning => "Warning",
            SectionKind::SeeAlso => "See also",
            SectionKind::Other(label) => label,
        }
    }
}

/// A named thing in a section: `n_samples` `int = 100` — description.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The name (`n_samples`, `RangeError`); `None` for an unnamed return.
    pub name: Option<String>,
    /// Its type, as written (`int | None = 100`).
    pub ty: Option<String>,
    /// Qualifiers (`in`, `out`, `optional`).
    pub tags: Vec<String>,
    pub description: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Code(CodeBlock),
    Heading {
        level: u8,
        content: Vec<Inline>,
    },
    List {
        ordered: bool,
        items: Vec<Vec<Block>>,
    },
    Quote(Vec<Block>),
    Table {
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Rule,
    /// Plain text shown as sent (a `PlainText` doc, or text that must keep its layout).
    Preformatted(String),
    /// Display math (TeX: reST's `.. math::`, as ty sends it), drawn as a
    /// formula.
    Math(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Code(String),
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    Link(Link),
    LineBreak,
    /// Inline math (TeX: reST's `:math:` role), drawn in its flow: see
    /// [`tex_to_unicode`].
    Math(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub text: Vec<Inline>,
    pub target: LinkTarget,
}

/// Where a link goes. Unsafe or unresolvable targets never become links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// `http(s)`: the app's browser.
    Web(String),
    /// A file, at a 1-based line and column when the link says
    /// (`#L12,5`, `#12,5-12,10`, `#12`: VS Code's fragment forms).
    File { path: std::path::PathBuf, line: Option<u32>, column: Option<u32> },
    /// A server-specific URI the app may resolve (`jdt://…`).
    Server(String),
}

/// A hover reply's `contents` (MarkupContent, MarkedString, or an array of
/// them) from `source`, as a structured doc. `language` is the code's (the
/// buffer's language id), for unlabelled code blocks.
pub fn from_hover(contents: &Value, source: Source, language: &str) -> Doc {
    let mut parts = Vec::new();
    lift::hover_parts(contents, &mut parts);
    lift::lift(parts, source, language)
}

/// Completion-item or signature docs (`documentation`: a string is plain
/// text, a MarkupContent says its kind), as a structured doc.
pub fn from_markup(markup: &Markup, source: Source, language: &str) -> Doc {
    let part = match markup {
        Markup::Markdown(text) => lift::Part::Markdown(text.clone()),
        Markup::PlainText(text) => lift::Part::Plain(text.clone()),
    };
    lift::lift(vec![part], source, language)
}

/// Gives parameters documented without a type the type `signature` declares
/// (docs that came apart from their declaration: a completion item's, the
/// parameter hint's).
pub fn fill_parameter_types(doc: &mut Doc, signature: &CodeBlock) {
    lift::fill_parameter_types(&mut doc.sections, signature);
}

/// Inline TeX as Unicode text (`\text{out}_i \sim \mathcal{N}(0, \frac{1}{2})`
/// → `outᵢ ∼ 𝒩(0, ½)`), for math inside a line of prose; `None` when it
/// uses something that has no faithful Unicode form (a matrix, a
/// fraction of fractions…), which the caller shows as TeX source.
pub fn tex_to_unicode(tex: &str) -> Option<String> {
    tex::to_unicode(tex)
}

/// Where a link destination goes (`http(s)` → web, `file://…#12,5` → a file
/// at a line, `jdt://` → the server), or `None` for targets that must stay
/// text (`command:`, `data:`, `javascript:`, relative paths). The same rule
/// [`from_hover`] applies to the links it keeps.
pub fn link_target(url: &str) -> Option<LinkTarget> {
    links::target(url)
}

/// A file link fragment's 1-based line and column, in VS Code's forms
/// (`L12`, `12,5`, `L12,5`, `12,5-12,10`).
pub fn parse_link_fragment(fragment: &str) -> (Option<u32>, Option<u32>) {
    links::parse_fragment(fragment)
}
