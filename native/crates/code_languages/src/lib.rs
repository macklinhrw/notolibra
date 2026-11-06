//! Port of `src/code/common/languages.ts`: the languages the Code applet
//! knows, which files are code, how they are commented and indented, what
//! each new file starts with, and which language server covers them.
//!
//! Its own crate (re-exported as `code_model::languages`), so what only
//! asks which files are code ([`is_code_path`]: the vault index, Vim's
//! `gf`) doesn't rebuild with the Code model.

use std::sync::OnceLock;

use fancy_regex::Regex;

/// How a file indents: tabs, or `size` spaces per level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IndentConfig {
    pub tabs: bool,
    pub size: usize,
}

/// One language's editing conventions.
#[derive(Debug)]
pub struct CodeLanguage {
    pub id: &'static str,
    pub name: &'static str,
    /// Extensions without the dot, the first being what new files get.
    pub extensions: &'static [&'static str],
    /// Whole file names that are this language, like "Makefile". (No
    /// language lists any yet, and [`language_of`] doesn't read them, as in
    /// the Electron app.)
    pub filenames: &'static [&'static str],
    pub line_comment: Option<&'static str>,
    pub block_comment: Option<(&'static str, &'static str)>,
    /// Default indentation for new files and files that don't show one.
    pub indent: IndentConfig,
    /// A line ending matching this pattern opens a new indentation level
    /// (after the bracket rule). JavaScript regular expression source.
    pub indent_after: Option<&'static str>,
    /// The language server id from `electron/code/servers.ts`, if any.
    pub server: Option<&'static str>,
    /// Has a starting template (the start page's New file offers every
    /// language; these start from [`CodeLanguage::template`]).
    pub creatable: bool,
    /// What a new file starts with. `$0` marks where the cursor goes.
    pub template: Option<&'static str>,
    /// Links and Files leave these to the system (a web page opens in the
    /// browser).
    pub system: bool,
    /// Where `indent_after` is compiled, once per process.
    compiled: Option<&'static OnceLock<Option<Regex>>>,
}

impl CodeLanguage {
    /// [`CodeLanguage::indent_after`] compiled, once per process.
    pub fn indent_after_regex(&self) -> Option<&'static Regex> {
        let (source, cell) = (self.indent_after?, self.compiled?);
        cell.get_or_init(|| Regex::new(source).ok()).as_ref()
    }

    /// Does a line (the text before the cursor) open a new indentation level?
    pub fn indent_after_matches(&self, before: &str) -> bool {
        self.indent_after_regex().is_some_and(|regex| regex.is_match(before).unwrap_or(false))
    }
}

const SPACES_2: IndentConfig = IndentConfig { tabs: false, size: 2 };
const SPACES_4: IndentConfig = IndentConfig { tabs: false, size: 4 };
const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));

const fn base(id: &'static str, name: &'static str, extensions: &'static [&'static str], indent: IndentConfig) -> CodeLanguage {
    CodeLanguage {
        id,
        name,
        extensions,
        filenames: &[],
        line_comment: None,
        block_comment: None,
        indent,
        indent_after: None,
        server: None,
        creatable: false,
        template: None,
        system: false,
        compiled: None,
    }
}

static PYTHON_INDENT_AFTER: OnceLock<Option<Regex>> = OnceLock::new();

/// Every language, in the Electron app's order.
pub static CODE_LANGUAGES: [CodeLanguage; 14] = [
    CodeLanguage {
        line_comment: Some("#"),
        indent_after: Some(r":\s*(#.*)?$"),
        compiled: Some(&PYTHON_INDENT_AFTER),
        server: Some("pyright"),
        creatable: true,
        template: Some("$0\n"),
        ..base("python", "Python", &["py", "pyi"], SPACES_4)
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("typescript"),
        creatable: true,
        template: Some("$0\n"),
        ..base("typescript", "TypeScript", &["ts", "mts", "cts"], SPACES_2)
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("typescript"),
        ..base("tsx", "TSX", &["tsx"], SPACES_2)
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("typescript"),
        creatable: true,
        template: Some("$0\n"),
        ..base("javascript", "JavaScript", &["js", "mjs", "cjs", "jsx"], SPACES_2)
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("jdtls"),
        creatable: true,
        template: Some("class Main {\n    public static void main(String[] args) {\n        $0\n    }\n}\n"),
        ..base("java", "Java", &["java"], SPACES_4)
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("clangd"),
        creatable: true,
        template: Some("#include <stdio.h>\n\nint main(void) {\n    $0\n    return 0;\n}\n"),
        ..base("c", "C", &["c", "h"], SPACES_4)
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("clangd"),
        creatable: true,
        template: Some("#include <iostream>\n\nint main() {\n    $0\n    return 0;\n}\n"),
        ..base("cpp", "C++", &["cpp", "cc", "cxx", "hpp", "hh", "hxx"], SPACES_4)
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("gopls"),
        creatable: true,
        template: Some("package main\n\nfunc main() {\n\t$0\n}\n"),
        ..base("go", "Go", &["go"], IndentConfig { tabs: true, size: 4 })
    },
    CodeLanguage {
        line_comment: Some("//"),
        block_comment: C_BLOCK,
        server: Some("rust-analyzer"),
        creatable: true,
        template: Some("fn main() {\n    $0\n}\n"),
        ..base("rust", "Rust", &["rs"], SPACES_4)
    },
    base("json", "JSON", &["json", "jsonc"], SPACES_2),
    CodeLanguage { block_comment: C_BLOCK, ..base("css", "CSS", &["css"], SPACES_2) },
    CodeLanguage { block_comment: Some(("<!--", "-->")), system: true, ..base("html", "HTML", &["html", "htm"], SPACES_2) },
    CodeLanguage {
        line_comment: Some("#"),
        creatable: true,
        template: Some("#!/usr/bin/env bash\nset -euo pipefail\n\n$0\n"),
        ..base("bash", "Shell", &["sh", "bash", "zsh"], SPACES_2)
    },
    base("plaintext", "Plain text", &["txt"], SPACES_4),
];

/// The lowercased extension of a path's file name, or `""` (a leading dot
/// alone isn't one).
pub fn extension_of(path: &str) -> String {
    let name = &path[path.rfind('/').map_or(0, |at| at + 1)..];
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// The language of a file by its extension, or `None` when it isn't a code
/// file (`codeLanguageOf`: plain text isn't code).
pub fn language_of(path: &str) -> Option<&'static CodeLanguage> {
    let ext = extension_of(path);
    if ext == "txt" {
        return None;
    }
    CODE_LANGUAGES.iter().find(|language| language.extensions.contains(&ext.as_str()))
}

/// A language by id, or plain text.
pub fn language(id: &str) -> &'static CodeLanguage {
    CODE_LANGUAGES
        .iter()
        .find(|language| language.id == id)
        .unwrap_or_else(|| CODE_LANGUAGES.iter().find(|language| language.id == "plaintext").unwrap())
}

/// Does this path open in the Code applet (when the setting allows it)?
/// Plain text and web pages stay with the system.
pub fn is_code_path(path: &str) -> bool {
    language_of(path).is_some_and(|language| !language.system) || is_notebook_path(path)
}

/// A Jupyter notebook (`.ipynb`), which the Code applet opens as cells.
pub fn is_notebook_path(path: &str) -> bool {
    // Bytes, not a `str` slice: a name ending in a wide character has no
    // char boundary six bytes from its end.
    let bytes = path.as_bytes();
    bytes.len() > 6 && bytes[bytes.len() - 6..].eq_ignore_ascii_case(b".ipynb")
}
