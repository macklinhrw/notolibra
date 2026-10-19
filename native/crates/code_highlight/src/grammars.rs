//! Grammars and their highlight queries, compiled once per process on first use.
//!
//! Queries are each grammar crate's own (`tree-sitter-highlight` lets the last matching pattern
//! win, which is how they're written), composed the way each grammar's `tree-sitter.json` lists
//! them, plus a few edits so their colours land where the Electron app's do. Markdown uses this
//! crate's own queries (`queries/`), written against the Electron app's Lezer Markdown styles.

use std::sync::OnceLock;

use tree_sitter_highlight::HighlightConfiguration;

/// One tree-sitter grammar with its queries. `MarkdownInline` only appears injected into
/// Markdown; `JavaScript` serves both JavaScript and JSX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grammar {
    Bash,
    C,
    Cpp,
    Css,
    Go,
    Html,
    Java,
    JavaScript,
    Json,
    Markdown,
    MarkdownInline,
    Python,
    Ruby,
    Rust,
    Sql,
    Swift,
    Toml,
    Tsx,
    TypeScript,
    Yaml,
}

const COUNT: usize = Grammar::Yaml as usize + 1;
static CONFIGS: [OnceLock<Option<HighlightConfiguration>>; COUNT] = [const { OnceLock::new() }; COUNT];

/// C's preprocessor lines are `processingInstruction` in Lezer's C++ grammar (tok-string), not
/// keywords. Appended after C's and C++'s queries, so it wins.
const C_PREPROCESSOR: &str = r##"
["#define" "#elif" "#else" "#endif" "#if" "#ifdef" "#ifndef" "#include" (preproc_directive)] @processing
"##;

/// Rust attributes are `meta` in Lezer's Rust grammar (tok-comment); the names inside keep their
/// own colours.
const RUST_ATTRIBUTES: &str = "\n[(attribute_item) (inner_attribute_item)] @meta\n";

/// Java annotations are `annotation` in Lezer's Java grammar (tok-number).
const JAVA_ANNOTATIONS: &str = "
(annotation name: (identifier) @annotation)
(marker_annotation name: (identifier) @annotation)
";

/// TOML keys are names; upstream colours a bare key as a type unless it sits in a dotted key.
const TOML_KEYS: &str = "\n(pair (bare_key) @property)\n";

/// Go's query is written for the first match to win; its catch-all identifiers move to the front.
const GO_IDENTIFIERS: &str = "(type_identifier) @type\n(field_identifier) @property\n(identifier) @variable\n";

/// Lezer's CSS grammar: classes are classNames and pseudo-classes constant classNames (tok-number),
/// ids labelNames (tok-function), colours and keyword values atoms (tok-number), units units
/// (tok-keyword), `*` and `&` definitionOperators.
const CSS_SELECTORS: &str = r#"
(class_name) @type
(pseudo_class_selector (class_name) @constant)
(id_name) @label
(color_value) @number
((plain_value) @constant (#not-match? @constant "^--"))
(unit) @keyword
[(nesting_selector) (universal_selector)] @operator
"#;

/// Lezer's HTML grammar: the doctype is documentMeta (tok-comment), entities characters
/// (tok-name), and a quoted attribute value includes its quotes.
const HTML_EXTRAS: &str = "
(doctype) @meta
(entity) @character
(quoted_attribute_value) @string
";

/// Lezer's Python grammar: a decorator's `@` is meta (tok-comment) and its name a plain variable.
const PYTHON_DECORATORS: &str = r#"
(decorator) @none
(decorator "@" @meta)
(decorator (identifier) @variable)
(decorator (attribute attribute: (identifier) @property))
"#;

/// The SQL grammar's number patterns use Lua's `%d`, which tree-sitter's regexes don't know.
const SQL_NUMBERS: &str = r#"
((literal) @number (#match? @number "^[-+]?[0-9]+$"))
((literal) @number (#match? @number "^[-+]?[0-9]*[.][0-9]+$"))
"#;

/// JavaScript's query leaves escapes uncoloured; they're `escape` in Lezer (tok-operator).
const JS_ESCAPES: &str = "\n(escape_sequence) @string.escape\n";

/// JSON's query is written for the first match to win, so its strings would recolour keys.
const JSON_KEYS: &str = "\n(pair key: (_) @string.special.key)\n";

/// Replaces `from` in an upstream query. The crate's tests fail if a grammar update removes it.
fn edit(query: &str, from: &str, to: &str) -> String {
    debug_assert!(query.contains(from), "query edit no longer applies: {from:?}");
    query.replacen(from, to, 1)
}

impl Grammar {
    #[cfg(test)]
    pub(crate) const ALL: [Grammar; COUNT] = [
        Grammar::Bash,
        Grammar::C,
        Grammar::Cpp,
        Grammar::Css,
        Grammar::Go,
        Grammar::Html,
        Grammar::Java,
        Grammar::JavaScript,
        Grammar::Json,
        Grammar::Markdown,
        Grammar::MarkdownInline,
        Grammar::Python,
        Grammar::Ruby,
        Grammar::Rust,
        Grammar::Sql,
        Grammar::Swift,
        Grammar::Toml,
        Grammar::Tsx,
        Grammar::TypeScript,
        Grammar::Yaml,
    ];

    /// The compiled configuration, or `None` if its queries fail to compile (tests check they
    /// don't). The first call per grammar compiles the queries, which takes a few milliseconds.
    pub(crate) fn config(self) -> Option<&'static HighlightConfiguration> {
        CONFIGS[self as usize].get_or_init(|| self.build()).as_ref()
    }

    pub(crate) fn is_loaded(self) -> bool {
        CONFIGS[self as usize].get().is_some()
    }

    /// The grammar an injection query names, when highlighting a block of `self`: HTML's scripts
    /// and styles, Markdown's inline content and HTML (with that HTML's scripts and styles), and
    /// Rust's macro bodies. Other injections (JSDoc, regex, a Markdown example's own fenced code)
    /// stay as their host colours them, as in the Electron app, whose languages nest only these.
    pub(crate) fn injection(self, name: &str) -> Option<Grammar> {
        let target = match name {
            "javascript" | "js" => Grammar::JavaScript,
            "css" => Grammar::Css,
            "html" => Grammar::Html,
            "markdown_inline" => Grammar::MarkdownInline,
            "rust" => Grammar::Rust,
            _ => return None,
        };
        let allowed = match self {
            Grammar::Html => matches!(target, Grammar::JavaScript | Grammar::Css),
            Grammar::Markdown => {
                matches!(target, Grammar::MarkdownInline | Grammar::Html | Grammar::JavaScript | Grammar::Css)
            }
            Grammar::Rust => target == Grammar::Rust,
            _ => false,
        };
        allowed.then_some(target)
    }

    /// Every grammar a block of `self` can use, itself first.
    pub(crate) fn with_injections(self) -> &'static [Grammar] {
        match self {
            Grammar::Html => &[Grammar::Html, Grammar::JavaScript, Grammar::Css],
            Grammar::Markdown => &[Grammar::Markdown, Grammar::MarkdownInline, Grammar::Html, Grammar::JavaScript, Grammar::Css],
            Grammar::Bash => &[Grammar::Bash],
            Grammar::C => &[Grammar::C],
            Grammar::Cpp => &[Grammar::Cpp],
            Grammar::Css => &[Grammar::Css],
            Grammar::Go => &[Grammar::Go],
            Grammar::Java => &[Grammar::Java],
            Grammar::JavaScript => &[Grammar::JavaScript],
            Grammar::Json => &[Grammar::Json],
            Grammar::MarkdownInline => &[Grammar::MarkdownInline, Grammar::Html, Grammar::JavaScript, Grammar::Css],
            Grammar::Python => &[Grammar::Python],
            Grammar::Ruby => &[Grammar::Ruby],
            Grammar::Rust => &[Grammar::Rust],
            Grammar::Sql => &[Grammar::Sql],
            Grammar::Swift => &[Grammar::Swift],
            Grammar::Toml => &[Grammar::Toml],
            Grammar::Tsx => &[Grammar::Tsx],
            Grammar::TypeScript => &[Grammar::TypeScript],
            Grammar::Yaml => &[Grammar::Yaml],
        }
    }

    fn build(self) -> Option<HighlightConfiguration> {
        self.try_build().ok()
    }

    /// Compiles the queries, reporting why they don't compile.
    pub(crate) fn try_build(self) -> Result<HighlightConfiguration, tree_sitter::QueryError> {
        let js = || {
            format!(
                "{}\n{}{JS_ESCAPES}",
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY
            )
        };
        let js_locals = || format!("{}\n{}", tree_sitter_javascript::LOCALS_QUERY, tree_sitter_typescript::LOCALS_QUERY);
        let (language, highlights, injections, locals): (tree_sitter::Language, String, &str, String) = match self {
            Grammar::Bash => (tree_sitter_bash::LANGUAGE.into(), tree_sitter_bash::HIGHLIGHT_QUERY.into(), "", String::new()),
            Grammar::C => (
                tree_sitter_c::LANGUAGE.into(),
                format!("{}{C_PREPROCESSOR}", tree_sitter_c::HIGHLIGHT_QUERY),
                "",
                String::new(),
            ),
            Grammar::Cpp => (
                tree_sitter_cpp::LANGUAGE.into(),
                format!("{}\n{}{C_PREPROCESSOR}", tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY),
                "",
                String::new(),
            ),
            Grammar::Css => (
                tree_sitter_css::LANGUAGE.into(),
                format!("{}{CSS_SELECTORS}", tree_sitter_css::HIGHLIGHTS_QUERY),
                "",
                String::new(),
            ),
            Grammar::Go => (
                tree_sitter_go::LANGUAGE.into(),
                format!("{GO_IDENTIFIERS}{}", edit(tree_sitter_go::HIGHLIGHTS_QUERY, GO_IDENTIFIERS, "")),
                "",
                String::new(),
            ),
            Grammar::Html => (
                tree_sitter_html::LANGUAGE.into(),
                format!("{}{HTML_EXTRAS}", tree_sitter_html::HIGHLIGHTS_QUERY),
                tree_sitter_html::INJECTIONS_QUERY,
                String::new(),
            ),
            Grammar::Java => (
                tree_sitter_java::LANGUAGE.into(),
                format!("{}{JAVA_ANNOTATIONS}", tree_sitter_java::HIGHLIGHTS_QUERY),
                "",
                String::new(),
            ),
            Grammar::JavaScript => (tree_sitter_javascript::LANGUAGE.into(), js(), "", tree_sitter_javascript::LOCALS_QUERY.into()),
            Grammar::Json => (
                tree_sitter_json::LANGUAGE.into(),
                format!("{}{JSON_KEYS}", tree_sitter_json::HIGHLIGHTS_QUERY),
                "",
                String::new(),
            ),
            Grammar::Markdown => (
                tree_sitter_md::LANGUAGE.into(),
                include_str!("../queries/markdown/highlights.scm").into(),
                include_str!("../queries/markdown/injections.scm"),
                String::new(),
            ),
            Grammar::MarkdownInline => (
                tree_sitter_md::INLINE_LANGUAGE.into(),
                include_str!("../queries/markdown_inline/highlights.scm").into(),
                include_str!("../queries/markdown_inline/injections.scm"),
                String::new(),
            ),
            Grammar::Python => (
                tree_sitter_python::LANGUAGE.into(),
                format!("{}{PYTHON_DECORATORS}", tree_sitter_python::HIGHLIGHTS_QUERY),
                "",
                String::new(),
            ),
            Grammar::Ruby => (
                tree_sitter_ruby::LANGUAGE.into(),
                tree_sitter_ruby::HIGHLIGHTS_QUERY.into(),
                "",
                tree_sitter_ruby::LOCALS_QUERY.into(),
            ),
            Grammar::Rust => (
                tree_sitter_rust::LANGUAGE.into(),
                format!("{}{RUST_ATTRIBUTES}", tree_sitter_rust::HIGHLIGHTS_QUERY),
                tree_sitter_rust::INJECTIONS_QUERY,
                String::new(),
            ),
            Grammar::Sql => (
                tree_sitter_sequel::LANGUAGE.into(),
                format!("{}{SQL_NUMBERS}", tree_sitter_sequel::HIGHLIGHTS_QUERY),
                "",
                String::new(),
            ),
            Grammar::Swift => (tree_sitter_swift::LANGUAGE.into(), tree_sitter_swift::HIGHLIGHTS_QUERY.into(), "", String::new()),
            Grammar::Toml => (
                tree_sitter_toml_ng::LANGUAGE.into(),
                format!("{}{TOML_KEYS}", edit(tree_sitter_toml_ng::HIGHLIGHTS_QUERY, "(pair\n  (bare_key)) @property\n", "")),
                "",
                String::new(),
            ),
            Grammar::Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                format!("{}\n{}", js(), tree_sitter_typescript::HIGHLIGHTS_QUERY),
                "",
                js_locals(),
            ),
            Grammar::TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                format!(
                    "{}\n{}{JS_ESCAPES}",
                    tree_sitter_javascript::HIGHLIGHT_QUERY,
                    tree_sitter_typescript::HIGHLIGHTS_QUERY
                ),
                "",
                js_locals(),
            ),
            // Plain scalars are `content` in Lezer's YAML grammar (uncoloured); quoted ones are strings.
            Grammar::Yaml => (
                tree_sitter_yaml::LANGUAGE.into(),
                edit(tree_sitter_yaml::HIGHLIGHTS_QUERY, "  (string_scalar)\n] @string", "] @string"),
                "",
                String::new(),
            ),
        };
        // A second `@spell` capture (SQL's and Swift's comments) would win over the first and
        // leave the text plain; it only marks text for spell checkers.
        let highlights = highlights.replace(" @spell", "");
        let name = format!("{self:?}");
        let mut config = HighlightConfiguration::new(language, name, &highlights, injections, &locals)?;
        config.configure(&crate::classes::names());
        Ok(config)
    }
}
