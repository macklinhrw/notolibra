//! Syntax colouring for fenced code blocks, matching the Electron editor's
//! (`src/lib/code-highlight.ts`; docs/markdown-compatibility.md, "Code block highlighting").
//!
//! - [`language_for_info`] reads a fence's info string (` ```python `, ` ```ts title="a.ts" `,
//!   ` ```{.rust} `) and finds its language in a port of `@codemirror/language-data`'s catalog,
//!   by name or alias only, as the Electron app does.
//! - [`highlight`] parses one block on its own with that language's tree-sitter grammar and
//!   returns coloured byte ranges in seven classes plus [`TokenClass::Invalid`]. Blocks over
//!   [`SIZE_LIMIT`] stay plain.
//!
//! What stays with the editor: skipping code inside quotes and callouts, parsing each block
//! separately, and recolouring the edited block 150 ms after typing pauses (moving the old
//! colours with the text until then).

mod catalog;
mod classes;
mod grammars;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::ops::Range;

pub use catalog::{
    CATALOG, LanguageDescription, description_for_filename, description_for_info, info_language_name,
    match_language_name,
};
use grammars::Grammar;
use tree_sitter_highlight::{HighlightEvent, Highlighter};

/// Code longer than this many UTF-16 code units (JavaScript's `string.length`, as in the Electron
/// app) stays plain.
pub const SIZE_LIMIT: usize = 200_000;

/// A token's colour role. Each maps to a `tok-*` class and a `--syntax-*` theme variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenClass {
    Keyword,
    Name,
    Function,
    Number,
    Operator,
    Comment,
    String,
    Invalid,
}

impl TokenClass {
    /// The Electron app's class for this role, such as `"tok-keyword"`.
    pub const fn class_name(self) -> &'static str {
        match self {
            TokenClass::Keyword => "tok-keyword",
            TokenClass::Name => "tok-name",
            TokenClass::Function => "tok-function",
            TokenClass::Number => "tok-number",
            TokenClass::Operator => "tok-operator",
            TokenClass::Comment => "tok-comment",
            TokenClass::String => "tok-string",
            TokenClass::Invalid => "tok-invalid",
        }
    }

    /// The theme variable that colours this role, such as `"--syntax-keyword"`. `Invalid` has
    /// none of its own.
    pub const fn theme_variable(self) -> Option<&'static str> {
        match self {
            TokenClass::Keyword => Some("--syntax-keyword"),
            TokenClass::Name => Some("--syntax-name"),
            TokenClass::Function => Some("--syntax-function"),
            TokenClass::Number => Some("--syntax-number"),
            TokenClass::Operator => Some("--syntax-operator"),
            TokenClass::Comment => Some("--syntax-comment"),
            TokenClass::String => Some("--syntax-string"),
            TokenClass::Invalid => None,
        }
    }
}

/// A language the native app can colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    C,
    Cpp,
    Css,
    Go,
    Html,
    Java,
    JavaScript,
    Json,
    Jsx,
    Markdown,
    Python,
    Ruby,
    Rust,
    Shell,
    /// SQL and its dialects (MySQL, PostgreSQL, SQLite, MariaDB, MS SQL, PL/SQL), one grammar.
    Sql,
    Swift,
    Toml,
    Tsx,
    TypeScript,
    Yaml,
}

impl Language {
    pub const ALL: [Language; 20] = [
        Language::C,
        Language::Cpp,
        Language::Css,
        Language::Go,
        Language::Html,
        Language::Java,
        Language::JavaScript,
        Language::Json,
        Language::Jsx,
        Language::Markdown,
        Language::Python,
        Language::Ruby,
        Language::Rust,
        Language::Shell,
        Language::Sql,
        Language::Swift,
        Language::Toml,
        Language::Tsx,
        Language::TypeScript,
        Language::Yaml,
    ];

    /// The catalog name, such as `"C++"`. Use [`description_for_info`] for a dialect's own name.
    pub const fn name(self) -> &'static str {
        match self {
            Language::C => "C",
            Language::Cpp => "C++",
            Language::Css => "CSS",
            Language::Go => "Go",
            Language::Html => "HTML",
            Language::Java => "Java",
            Language::JavaScript => "JavaScript",
            Language::Json => "JSON",
            Language::Jsx => "JSX",
            Language::Markdown => "Markdown",
            Language::Python => "Python",
            Language::Ruby => "Ruby",
            Language::Rust => "Rust",
            Language::Shell => "Shell",
            Language::Sql => "SQL",
            Language::Swift => "Swift",
            Language::Toml => "TOML",
            Language::Tsx => "TSX",
            Language::TypeScript => "TypeScript",
            Language::Yaml => "YAML",
        }
    }

    fn grammar(self) -> Grammar {
        match self {
            Language::C => Grammar::C,
            Language::Cpp => Grammar::Cpp,
            Language::Css => Grammar::Css,
            Language::Go => Grammar::Go,
            Language::Html => Grammar::Html,
            Language::Java => Grammar::Java,
            Language::JavaScript | Language::Jsx => Grammar::JavaScript,
            Language::Json => Grammar::Json,
            Language::Markdown => Grammar::Markdown,
            Language::Python => Grammar::Python,
            Language::Ruby => Grammar::Ruby,
            Language::Rust => Grammar::Rust,
            Language::Shell => Grammar::Bash,
            Language::Sql => Grammar::Sql,
            Language::Swift => Grammar::Swift,
            Language::Toml => Grammar::Toml,
            Language::Tsx => Grammar::Tsx,
            Language::TypeScript => Grammar::TypeScript,
            Language::Yaml => Grammar::Yaml,
        }
    }

    /// Compiles this language's queries (and those of languages it nests, such as HTML's
    /// scripts) if they aren't yet. [`highlight`] does this on first use; it takes from about a
    /// millisecond to a few tens, so an editor can call this off the UI thread first and
    /// recolour when it returns, as the Electron app does when a language finishes loading.
    pub fn preload(self) {
        for grammar in self.grammar().with_injections() {
            grammar.config();
        }
    }

    /// Whether [`Language::preload`] (or a [`highlight`]) has compiled this language's queries.
    pub fn is_loaded(self) -> bool {
        self.grammar().with_injections().iter().all(|grammar| grammar.is_loaded())
    }
}

/// The language a fence's info string names, or `None` for none, an unknown name, or a known
/// language without a native grammar (whose code stays plain). Matches names and aliases only:
/// ` ```python `, ` ```ts title="a.ts" `, ` ```{.rust} ` and ` ```sh ` have languages;
/// ` ```py ` and ` ```rs ` don't, as in the Electron app.
pub fn language_for_info(info: &str) -> Option<Language> {
    description_for_info(info)?.language
}

/// Whether `code` is short enough to colour: at most [`SIZE_LIMIT`] UTF-16 code units.
pub fn within_size_limit(code: &str) -> bool {
    // A UTF-8 string never has more UTF-16 units than bytes, so most code skips the count.
    code.len() <= SIZE_LIMIT || code.encode_utf16().count() <= SIZE_LIMIT
}

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
}

/// Colours one code block: byte ranges into `code`, in order and not overlapping, each with its
/// class. Uncoloured text (punctuation, plain identifiers' definitions, whitespace) has no range;
/// adjacent ranges of one class are merged. Code over [`SIZE_LIMIT`] gives no ranges.
pub fn highlight(language: &Language, code: &str) -> Vec<(Range<usize>, TokenClass)> {
    if !within_size_limit(code) {
        return Vec::new();
    }
    let grammar = language.grammar();
    let Some(config) = grammar.config() else { return Vec::new() };
    HIGHLIGHTER.with(|highlighter| {
        let mut highlighter = highlighter.borrow_mut();
        let Ok(events) = highlighter.highlight(config, code.as_bytes(), None, |name| {
            grammar.injection(name).and_then(Grammar::config)
        }) else {
            return Vec::new();
        };
        let mut tokens: Vec<(Range<usize>, TokenClass)> = Vec::new();
        let mut stack: Vec<Option<TokenClass>> = Vec::new();
        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(highlight)) => stack.push(classes::class(highlight.0)),
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    let Some(Some(class)) = stack.last().copied() else { continue };
                    if start >= end {
                        continue;
                    }
                    match tokens.last_mut() {
                        Some((range, last)) if range.end == start && *last == class => range.end = end,
                        _ => tokens.push((start..end, class)),
                    }
                }
                Err(_) => return Vec::new(),
            }
        }
        tokens
    })
}
