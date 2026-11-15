//! The Code applet's syntax highlighting, as the Electron app's syntax worker
//! does it (`src/code/syntax.worker.ts`, `src/code/grammars.ts`,
//! `src/code/paint.ts`, `src/code/syntax.css`), without gpui.
//!
//! - [`Syntax`] keeps one document's tree-sitter tree. Edits are applied to
//!   the old tree ([`Syntax::edit`]) and the next [`Syntax::parse`] reuses
//!   everything else, so typing in a large file reparses only what changed.
//!   The text is read from a [`ropey::Rope`] in chunks; no contiguous copy
//!   is made. Parsing belongs on a background thread (`Syntax` is `Send`).
//! - [`Syntax::highlight`] runs the language's highlight query over a byte
//!   range and paints its captures as `paintRuns` does: inner nodes over the
//!   nodes around them, later patterns over earlier ones on the same node.
//! - Capture names map to styles through the cascade of `syntax.css`
//!   ([`style_for`]): `function.method` has the classes `t-function` and
//!   `t-function-method`, and each rule that names one of them applies, in
//!   the stylesheet's order.
//!
//! The queries are the grammar crates' own, joined in `grammars.ts`' order
//! with its `extra` text, so colours land where the Electron applet puts
//! them. (`code_highlight` serves fenced code in notes instead, with the
//! `tok-*` classes of the note editor.)

use std::ops::Range;
use std::sync::OnceLock;

use ropey::Rope;
use streaming_iterator::StreamingIterator as _;
pub use tree_sitter::InputEdit;
use tree_sitter::{Language, Parser, Point, Query, QueryCursor, Tree};

/// A colour role from the theme, as `syntax.css` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    /// `.code-pane .editor { color: var(--note-text) }`: no rule applies.
    Text,
    /// `var(--syntax-comment, var(--note-muted))`.
    Comment,
    Keyword,
    String,
    Operator,
    Number,
    Function,
    Name,
    /// `color-mix(in srgb, var(--note-text) 70%, var(--note-surface))`.
    Punctuation,
    /// `var(--danger)`.
    Danger,
}

/// How a run of text is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    pub color: Color,
    pub italic: bool,
}

impl Style {
    /// Plain text: what text outside every capture gets.
    pub const PLAIN: Style = Style { color: Color::Text, italic: false };
}

/// One rule of `syntax.css`: the class it selects (without `t-`), the colour
/// it sets and the font style it sets, if any.
struct Rule {
    class: &'static str,
    color: Option<Color>,
    italic: Option<bool>,
}

const fn rule(class: &'static str, color: Option<Color>, italic: Option<bool>) -> Rule {
    Rule { class, color, italic }
}

/// `src/code/syntax.css`, in its order (equal specificity: later wins).
static RULES: &[Rule] = &[
    rule("comment", Some(Color::Comment), Some(true)),
    rule("keyword", Some(Color::Keyword), None),
    rule("string", Some(Color::String), None),
    rule("string-special", Some(Color::Operator), None),
    rule("escape", Some(Color::Operator), None),
    rule("string-escape", Some(Color::Operator), None),
    rule("string-regex", Some(Color::Operator), None),
    rule("number", Some(Color::Number), None),
    rule("constant", Some(Color::Number), None),
    rule("constant-builtin", Some(Color::Number), None),
    rule("boolean", Some(Color::Number), None),
    rule("function", Some(Color::Function), None),
    rule("function-method", Some(Color::Function), None),
    rule("function-builtin", Some(Color::Operator), None),
    rule("function-macro", Some(Color::Operator), None),
    rule("type", Some(Color::Number), None),
    rule("constructor", Some(Color::Number), None),
    rule("type-builtin", Some(Color::Keyword), None),
    rule("variable-parameter", Some(Color::Name), None),
    rule("variable-builtin", Some(Color::Name), Some(true)),
    rule("property", Some(Color::Name), None),
    rule("variable-member", Some(Color::Name), None),
    rule("operator", Some(Color::Operator), None),
    rule("punctuation", Some(Color::Punctuation), None),
    rule("tag", Some(Color::Name), None),
    rule("attribute", Some(Color::Number), None),
    rule("label", Some(Color::Number), None),
    rule("module", Some(Color::Function), None),
    rule("namespace", Some(Color::Function), None),
    // Compound names come after the general ones they refine.
    rule("comment-documentation", None, Some(false)),
    rule("charset", Some(Color::Keyword), None),
    rule("import", Some(Color::Keyword), None),
    rule("keyframes", Some(Color::Keyword), None),
    rule("media", Some(Color::Keyword), None),
    rule("supports", Some(Color::Keyword), None),
    rule("function-special", Some(Color::Operator), None),
    rule("string-special-key", Some(Color::Name), None),
    rule("punctuation-special", Some(Color::Operator), None),
    rule("delimiter", Some(Color::Punctuation), None),
    rule("tag-error", Some(Color::Danger), None),
];

/// The style a capture name gets: `classOf(name)`'s classes, through the
/// stylesheet's rules in order.
pub fn style_for(name: &str) -> Style {
    let parts: Vec<&str> = name.split('.').collect();
    let classes: Vec<String> = (1..=parts.len()).map(|n| parts[..n].join("-")).collect();
    let mut style = Style::PLAIN;
    for rule in RULES {
        if classes.iter().any(|class| class == rule.class) {
            if let Some(color) = rule.color {
                style.color = color;
            }
            if let Some(italic) = rule.italic {
                style.italic = italic;
            }
        }
    }
    style
}

/// A grammar and its joined query (`grammarSpecs`).
pub struct Grammar {
    pub id: &'static str,
    language: Language,
    query: Query,
    /// Each capture's style, by capture index.
    styles: Vec<Style>,
}

/// The ids `grammars.ts` has a grammar for, in its order.
pub const LANGUAGES: [&str; 13] =
    ["typescript", "tsx", "javascript", "python", "java", "c", "cpp", "go", "rust", "json", "css", "html", "bash"];

/// Go's query lists its catch-all `@variable` last, which hides functions;
/// `grammars.ts` appends these.
const GO_EXTRA: &str = r#"
(function_declaration name: (identifier) @function)
(call_expression function: (identifier) @function)
(call_expression function: (identifier) @function.builtin (#match? @function.builtin "^(append|cap|close|complex|copy|delete|imag|len|make|new|panic|print|println|real|recover)$"))
"#;
const RUST_EXTRA: &str = "[(integer_literal) (float_literal)] @number";
const JSON_EXTRA: &str = "(pair key: (string) @string.special.key)";

fn spec(id: &str) -> Option<(Language, Vec<&'static str>, &'static str)> {
    let js = tree_sitter_javascript::HIGHLIGHT_QUERY;
    let jsx = tree_sitter_javascript::JSX_HIGHLIGHT_QUERY;
    let ts = tree_sitter_typescript::HIGHLIGHTS_QUERY;
    Some(match id {
        "typescript" => (tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), vec![js, ts], ""),
        "tsx" => (tree_sitter_typescript::LANGUAGE_TSX.into(), vec![js, jsx, ts], ""),
        "javascript" => (tree_sitter_javascript::LANGUAGE.into(), vec![js, jsx], ""),
        "python" => (tree_sitter_python::LANGUAGE.into(), vec![tree_sitter_python::HIGHLIGHTS_QUERY], ""),
        "java" => (tree_sitter_java::LANGUAGE.into(), vec![tree_sitter_java::HIGHLIGHTS_QUERY], ""),
        "c" => (tree_sitter_c::LANGUAGE.into(), vec![tree_sitter_c::HIGHLIGHT_QUERY], ""),
        "cpp" => (tree_sitter_cpp::LANGUAGE.into(), vec![tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY], ""),
        "go" => (tree_sitter_go::LANGUAGE.into(), vec![tree_sitter_go::HIGHLIGHTS_QUERY], GO_EXTRA),
        "rust" => (tree_sitter_rust::LANGUAGE.into(), vec![tree_sitter_rust::HIGHLIGHTS_QUERY], RUST_EXTRA),
        "json" => (tree_sitter_json::LANGUAGE.into(), vec![tree_sitter_json::HIGHLIGHTS_QUERY], JSON_EXTRA),
        "css" => (tree_sitter_css::LANGUAGE.into(), vec![tree_sitter_css::HIGHLIGHTS_QUERY], ""),
        "html" => (tree_sitter_html::LANGUAGE.into(), vec![tree_sitter_html::HIGHLIGHTS_QUERY], ""),
        "bash" => (tree_sitter_bash::LANGUAGE.into(), vec![tree_sitter_bash::HIGHLIGHT_QUERY], ""),
        _ => return None,
    })
}

impl Grammar {
    /// Compiles the joined query, reporting why it doesn't compile.
    pub fn build(id: &'static str) -> Result<Grammar, String> {
        let (language, queries, extra) = spec(id).ok_or_else(|| format!("no grammar for {id}"))?;
        let mut source = queries.join("\n");
        source.push('\n');
        source.push_str(extra);
        let query = Query::new(&language, &source).map_err(|error| format!("{id}: {error}"))?;
        let styles = query.capture_names().iter().map(|name| style_for(name)).collect();
        Ok(Grammar { id, language, query, styles })
    }

    /// The capture names, by index.
    pub fn capture_names(&self) -> &[&str] {
        self.query.capture_names()
    }
}

const COUNT: usize = LANGUAGES.len();
static GRAMMARS: [OnceLock<Option<Grammar>>; COUNT] = [const { OnceLock::new() }; COUNT];

/// The compiled grammar for a Code applet language id (`python`, `tsx`…),
/// compiled on first use (a few milliseconds; TypeScript's is the largest).
/// `None` for languages without one (plain text).
pub fn grammar(id: &str) -> Option<&'static Grammar> {
    let index = LANGUAGES.iter().position(|known| *known == id)?;
    GRAMMARS[index]
        .get_or_init(|| match Grammar::build(LANGUAGES[index]) {
            Ok(grammar) => Some(grammar),
            Err(error) => {
                eprintln!("code_syntax: {error}");
                None
            }
        })
        .as_ref()
}

/// Whether `id`'s grammar is compiled already (so [`grammar`] won't block).
pub fn grammar_ready(id: &str) -> bool {
    LANGUAGES.iter().position(|known| *known == id).is_some_and(|index| GRAMMARS[index].get().is_some())
}

/// The language id for a Markdown fence's info string (`py`, `ts`,
/// `c++`, `shell`…), when it has a grammar here.
pub fn language_for_fence(info: &str) -> Option<&'static str> {
    let word = info.trim().split(|c: char| c.is_whitespace() || c == '{' || c == ',').next().unwrap_or("").to_ascii_lowercase();
    let id = match word.as_str() {
        "py" | "python" | "python3" | "py3" | "ipython" => "python",
        "ts" | "typescript" | "mts" | "cts" => "typescript",
        "tsx" | "jsx" => "tsx",
        "js" | "javascript" | "mjs" | "cjs" | "node" => "javascript",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "c++" | "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "go" | "golang" => "go",
        "rs" | "rust" => "rust",
        "json" | "jsonc" | "json5" => "json",
        "css" => "css",
        "html" | "htm" | "xhtml" => "html",
        "sh" | "bash" | "shell" | "zsh" => "bash",
        _ => return None,
    };
    Some(id)
}

/// Colours a whole snippet (a code block): its tokens, plain text left out.
pub fn highlight_snippet(language_id: &str, code: &str) -> Vec<Token> {
    let Some(mut syntax) = Syntax::new(language_id) else { return Vec::new() };
    let rope = Rope::from_str(code);
    syntax.parse(&rope);
    syntax.highlight(&rope, 0..rope.len_bytes())
}

/// A coloured run of text: byte offsets into the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub style: Style,
}

/// One document's syntax tree.
pub struct Syntax {
    grammar: &'static Grammar,
    parser: Parser,
    tree: Option<Tree>,
    /// The tree is older than the text: edits have arrived since the parse.
    stale: bool,
}

impl Syntax {
    /// A document in `language_id`, or `None` when it has no grammar.
    pub fn new(language_id: &str) -> Option<Syntax> {
        let grammar = grammar(language_id)?;
        let mut parser = Parser::new();
        parser.set_language(&grammar.language).ok()?;
        Some(Syntax { grammar, parser, tree: None, stale: true })
    }

    pub fn grammar(&self) -> &'static Grammar {
        self.grammar
    }

    /// Tells the old tree what changed, so the next parse reuses the rest.
    pub fn edit(&mut self, edit: &InputEdit) {
        if let Some(tree) = self.tree.as_mut() {
            tree.edit(edit);
        }
        self.stale = true;
    }

    /// Whether the tree is behind the text.
    pub fn is_stale(&self) -> bool {
        self.stale || self.tree.is_none()
    }

    /// Parses `text` (all of it, the first time; afterwards what the edits
    /// touched).
    pub fn parse(&mut self, text: &Rope) {
        let mut read = |byte: usize, _: Point| -> &[u8] {
            if byte >= text.len_bytes() {
                return &[];
            }
            let (chunk, start, _, _) = text.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - start..]
        };
        self.tree = self.parser.parse_with_options(&mut read, self.tree.as_ref(), None);
        self.stale = false;
    }

    /// The painted runs over `range` of `text` (which the tree must have
    /// been parsed from): `paintRuns` over the query's captures there.
    /// Runs in the plain style are left out; adjacent runs of one style
    /// are joined.
    pub fn highlight(&self, text: &Rope, range: Range<usize>) -> Vec<Token> {
        let mut tokens: Vec<Token> = Vec::new();
        for (start, end, capture) in self.painted(text, range) {
            let style = self.grammar.styles.get(capture as usize).copied().unwrap_or(Style::PLAIN);
            if style == Style::PLAIN {
                continue;
            }
            match tokens.last_mut() {
                Some(last) if last.end == start && last.style == style => last.end = end,
                _ => tokens.push(Token { start, end, style }),
            }
        }
        tokens
    }

    /// The painted runs with their capture names, as the Electron tests
    /// read them.
    pub fn runs(&self, text: &Rope, range: Range<usize>) -> Vec<(Range<usize>, &'static str)> {
        let names = self.grammar.query.capture_names();
        self.painted(text, range).into_iter().map(|(start, end, capture)| (start..end, names[capture as usize])).collect()
    }

    fn painted(&self, text: &Rope, range: Range<usize>) -> Vec<(usize, usize, u16)> {
        let Some(tree) = &self.tree else { return Vec::new() };
        let end = range.end.min(text.len_bytes());
        let start = range.start.min(end);
        if start == end {
            return Vec::new();
        }
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(start..end);
        let provider = |node: tree_sitter::Node| {
            let range = node.byte_range();
            let range = range.start.min(text.len_bytes())..range.end.min(text.len_bytes());
            text.byte_slice(range).chunks().map(str::as_bytes)
        };
        let mut captures: Vec<(usize, usize, usize, u32)> = Vec::new();
        let mut iter = cursor.captures(&self.grammar.query, tree.root_node(), provider);
        while let Some((found, index)) = iter.next() {
            let capture = found.captures[*index];
            let node = capture.node.byte_range();
            captures.push((node.start, node.end, found.pattern_index, capture.index));
        }
        paint(&captures, start, end)
    }
}

/// `paintRuns`: paints each capture over `start..end` in order (by start,
/// then the wider node first, then pattern), so inner nodes cover outer ones
/// and later patterns cover earlier ones on the same node. Returns runs of
/// one capture index; unpainted text has none.
fn paint(captures: &[(usize, usize, usize, u32)], start: usize, end: usize) -> Vec<(usize, usize, u16)> {
    let mut sorted = captures.to_vec();
    sorted.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    const NONE: u16 = u16::MAX;
    let mut painted = vec![NONE; end - start];
    for (from, to, _, capture) in sorted {
        let (from, to) = (from.clamp(start, end) - start, to.clamp(start, end) - start);
        if from < to {
            painted[from..to].fill(capture as u16);
        }
    }
    let mut runs = Vec::new();
    let mut i = 0;
    while i < painted.len() {
        let mut j = i + 1;
        while j < painted.len() && painted[j] == painted[i] {
            j += 1;
        }
        if painted[i] != NONE {
            runs.push((start + i, start + j, painted[i]));
        }
        i = j;
    }
    runs
}

/// The point (row, byte column) of `offset` in `text`.
pub fn point_at(text: &Rope, offset: usize) -> Point {
    let offset = offset.min(text.len_bytes());
    let row = text.byte_to_line(offset);
    Point { row, column: offset - text.line_to_byte(row) }
}

/// The tree-sitter edits for a change from `old` to `new`, given as
/// `(from_a, to_a, from_b, to_b)` ranges in ascending order (ChangeSet's
/// `iter_changes`: `a` in the old text, `b` in the new). Each edit is in
/// the coordinates left by the ones before it, as `Tree::edit` applies them.
pub fn edits(old: &Rope, new: &Rope, changes: &[(usize, usize, usize, usize)]) -> Vec<InputEdit> {
    changes
        .iter()
        .map(|&(from_a, to_a, from_b, to_b)| {
            // Everything before this change already reads as the new text.
            let start_position = point_at(new, from_b);
            let deleted = old.byte_slice(from_a.min(old.len_bytes())..to_a.min(old.len_bytes()));
            let breaks = deleted.len_lines() - 1;
            let old_end_position = if breaks == 0 {
                Point { row: start_position.row, column: start_position.column + (to_a - from_a) }
            } else {
                let last = deleted.line_to_byte(breaks);
                Point { row: start_position.row + breaks, column: deleted.len_bytes() - last }
            };
            InputEdit {
                start_byte: from_b,
                old_end_byte: from_b + (to_a - from_a),
                new_end_byte: to_b,
                start_position,
                old_end_position,
                new_end_position: point_at(new, to_b),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
