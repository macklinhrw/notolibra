//! The language catalog and info-string parsing, ported from the Electron app.
//!
//! `CATALOG` is `@codemirror/language-data` 6.5.2's `languages` array, in its order, with each
//! entry's `alias` list exactly as `LanguageDescription.of` builds it (the given aliases, then the
//! name, lowercased). It was generated from the installed package; regenerate it rather than
//! editing entries by hand when that package changes. `language` is the tree-sitter grammar the
//! native app colours the language with, or `None` where it has none yet (that code stays plain).

use crate::Language;

/// One entry of the language catalog: CodeMirror's `LanguageDescription` without the loader.
#[derive(Debug)]
pub struct LanguageDescription {
    /// The catalog's display name, such as `"C++"` or `"Shell"`.
    pub name: &'static str,
    /// Lowercased names an info string may use, including the name itself.
    pub alias: &'static [&'static str],
    /// File extensions, without the dot, compared case-sensitively.
    pub extensions: &'static [&'static str],
    filename: Option<Filename>,
    /// The grammar that colours this language natively, if there is one.
    pub language: Option<Language>,
}

/// The catalog's `filename` patterns. Every one but Nginx's is anchored to the whole string.
#[derive(Debug, Clone, Copy)]
enum Filename {
    /// `^(A|B)$`.
    Exact(&'static [&'static str]),
    /// `nginx.*\.conf$`.
    Nginx,
}

impl Filename {
    fn test(self, filename: &str) -> bool {
        match self {
            Filename::Exact(names) => names.contains(&filename),
            Filename::Nginx => filename.find("nginx").is_some_and(|start| filename[start + 5..].ends_with(".conf")),
        }
    }
}

const fn d(
    name: &'static str,
    alias: &'static [&'static str],
    extensions: &'static [&'static str],
    filename: Option<Filename>,
    language: Option<Language>,
) -> LanguageDescription {
    LanguageDescription { name, alias, extensions, filename, language }
}

/// `@codemirror/language-data` 6.5.2's catalog, in order (the order decides ties).
pub static CATALOG: &[LanguageDescription] = &[
    d("C", &["c"], &["c", "h", "ino"], None, Some(Language::C)),
    d("C++", &["cpp", "c++"], &["cpp", "c++", "cc", "cxx", "hpp", "h++", "hh", "hxx"], None, Some(Language::Cpp)),
    d("CQL", &["cassandra", "cql"], &["cql"], None, None),
    d("CSS", &["css"], &["css"], None, Some(Language::Css)),
    d("Go", &["go"], &["go"], None, Some(Language::Go)),
    d("HTML", &["xhtml", "html"], &["html", "htm", "handlebars", "hbs"], None, Some(Language::Html)),
    d("Java", &["java"], &["java"], None, Some(Language::Java)),
    d("JavaScript", &["ecmascript", "js", "node", "javascript"], &["js", "mjs", "cjs"], None, Some(Language::JavaScript)),
    d("Jinja", &["jinja"], &["j2", "jinja", "jinja2"], None, None),
    d("JSON", &["json5", "json"], &["json", "map"], None, Some(Language::Json)),
    d("JSX", &["jsx"], &["jsx"], None, Some(Language::Jsx)),
    d("LESS", &["less"], &["less"], None, None),
    d("Liquid", &["liquid"], &["liquid"], None, None),
    d("MariaDB SQL", &["mariadb sql"], &[], None, Some(Language::Sql)),
    d("Markdown", &["markdown"], &["md", "markdown", "mkd"], None, Some(Language::Markdown)),
    d("MS SQL", &["ms sql"], &[], None, Some(Language::Sql)),
    d("MySQL", &["mysql"], &[], None, Some(Language::Sql)),
    d("PHP", &["php"], &["php", "php3", "php4", "php5", "php7", "phtml"], None, None),
    d("PLSQL", &["plsql"], &["pls"], None, Some(Language::Sql)),
    d("PostgreSQL", &["postgresql"], &[], None, Some(Language::Sql)),
    d("Python", &["python"], &["BUILD", "bzl", "py", "pyw"], Some(Filename::Exact(&["BUCK", "BUILD"])), Some(Language::Python)),
    d("Rust", &["rust"], &["rs"], None, Some(Language::Rust)),
    d("Sass", &["sass"], &["sass"], None, None),
    d("SCSS", &["scss"], &["scss"], None, None),
    d("SQL", &["sql"], &["sql"], None, Some(Language::Sql)),
    d("SQLite", &["sqlite"], &[], None, Some(Language::Sql)),
    d("TSX", &["tsx"], &["tsx"], None, Some(Language::Tsx)),
    d("TypeScript", &["ts", "typescript"], &["ts", "mts", "cts"], None, Some(Language::TypeScript)),
    d("WebAssembly", &["webassembly"], &["wat", "wast"], None, None),
    d("XML", &["rss", "wsdl", "xsd", "xml"], &["xml", "xsl", "xsd", "svg"], None, None),
    d("YAML", &["yml", "yaml"], &["yaml", "yml"], None, Some(Language::Yaml)),
    d("APL", &["apl"], &["dyalog", "apl"], None, None),
    d("PGP", &["asciiarmor", "pgp"], &["asc", "pgp", "sig"], None, None),
    d("ASN.1", &["asn.1"], &["asn", "asn1"], None, None),
    d("Asterisk", &["asterisk"], &[], Some(Filename::Exact(&["extensions.conf"])), None),
    d("Brainfuck", &["brainfuck"], &["b", "bf"], None, None),
    d("Cobol", &["cobol"], &["cob", "cpy"], None, None),
    d("C#", &["csharp", "cs", "c#"], &["cs"], None, None),
    d("Clojure", &["clojure"], &["clj", "cljc", "cljx"], None, None),
    d("ClojureScript", &["clojurescript"], &["cljs"], None, None),
    d("Closure Stylesheets (GSS)", &["closure stylesheets (gss)"], &["gss"], None, None),
    d("CMake", &["cmake"], &["cmake", "cmake.in"], Some(Filename::Exact(&["CMakeLists.txt"])), None),
    d("CoffeeScript", &["coffee", "coffee-script", "coffeescript"], &["coffee"], None, None),
    d("Common Lisp", &["lisp", "common lisp"], &["cl", "lisp", "el"], None, None),
    d("Cypher", &["cypher"], &["cyp", "cypher"], None, None),
    d("Cython", &["cython"], &["pyx", "pxd", "pxi"], None, None),
    d("Crystal", &["crystal"], &["cr"], None, None),
    d("D", &["d"], &["d"], None, None),
    d("Dart", &["dart"], &["dart"], None, None),
    d("diff", &["diff"], &["diff", "patch"], None, None),
    d("Dockerfile", &["dockerfile"], &[], Some(Filename::Exact(&["Dockerfile"])), None),
    d("DTD", &["dtd"], &["dtd"], None, None),
    d("Dylan", &["dylan"], &["dylan", "dyl", "intr"], None, None),
    d("EBNF", &["ebnf"], &[], None, None),
    d("ECL", &["ecl"], &["ecl"], None, None),
    d("edn", &["edn"], &["edn"], None, None),
    d("Eiffel", &["eiffel"], &["e"], None, None),
    d("Elm", &["elm"], &["elm"], None, None),
    d("Erlang", &["erlang"], &["erl"], None, None),
    d("Esper", &["esper"], &[], None, None),
    d("Factor", &["factor"], &["factor"], None, None),
    d("FCL", &["fcl"], &[], None, None),
    d("Forth", &["forth"], &["forth", "fth", "4th"], None, None),
    d("Fortran", &["fortran"], &["f", "for", "f77", "f90", "f95"], None, None),
    d("F#", &["fsharp", "f#"], &["fs"], None, None),
    d("Gas", &["gas"], &["s"], None, None),
    d("Gherkin", &["gherkin"], &["feature"], None, None),
    d("Groovy", &["groovy"], &["groovy", "gradle"], Some(Filename::Exact(&["Jenkinsfile"])), None),
    d("Haskell", &["haskell"], &["hs"], None, None),
    d("Haxe", &["haxe"], &["hx"], None, None),
    d("HXML", &["hxml"], &["hxml"], None, None),
    d("HTTP", &["http"], &[], None, None),
    d("IDL", &["idl"], &["pro"], None, None),
    d("JSON-LD", &["jsonld", "json-ld"], &["jsonld"], None, Some(Language::Json)),
    d("Julia", &["julia"], &["jl"], None, None),
    d("Kotlin", &["kotlin"], &["kt", "kts"], None, None),
    d("LiveScript", &["ls", "livescript"], &["ls"], None, None),
    d("Lua", &["lua"], &["lua"], None, None),
    d("mIRC", &["mirc"], &["mrc"], None, None),
    d("Mathematica", &["mathematica"], &["m", "nb", "wl", "wls"], None, None),
    d("Modelica", &["modelica"], &["mo"], None, None),
    d("MUMPS", &["mumps"], &["mps"], None, None),
    d("Mbox", &["mbox"], &["mbox"], None, None),
    d("Nginx", &["nginx"], &[], Some(Filename::Nginx), None),
    d("NSIS", &["nsis"], &["nsh", "nsi"], None, None),
    d("NTriples", &["ntriples"], &["nt", "nq"], None, None),
    d("Objective-C", &["objective-c", "objc", "objective-c"], &["m"], None, None),
    d("Objective-C++", &["objective-c++", "objc++", "objective-c++"], &["mm"], None, None),
    d("OCaml", &["ocaml"], &["ml", "mli", "mll", "mly"], None, None),
    d("Octave", &["octave"], &["m"], None, None),
    d("Oz", &["oz"], &["oz"], None, None),
    d("Pascal", &["pascal"], &["p", "pas"], None, None),
    d("Perl", &["perl"], &["pl", "pm"], None, None),
    d("Pig", &["pig"], &["pig"], None, None),
    d("PowerShell", &["powershell"], &["ps1", "psd1", "psm1"], None, None),
    d("Properties files", &["ini", "properties", "properties files"], &["properties", "ini", "in"], None, None),
    d("ProtoBuf", &["protobuf"], &["proto"], None, None),
    d("Pug", &["jade", "pug"], &["pug", "jade"], None, None),
    d("Puppet", &["puppet"], &["pp"], None, None),
    d("Q", &["q"], &["q"], None, None),
    d("R", &["rscript", "r"], &["r", "R"], None, None),
    d("RPM Changes", &["rpm changes"], &[], None, None),
    d("RPM Spec", &["rpm spec"], &["spec"], None, None),
    d(
        "Ruby",
        &["jruby", "macruby", "rake", "rb", "rbx", "ruby"],
        &["rb"],
        Some(Filename::Exact(&["Gemfile", "Rakefile"])),
        Some(Language::Ruby),
    ),
    d("SAS", &["sas"], &["sas"], None, None),
    d("Scala", &["scala"], &["scala"], None, None),
    d("Scheme", &["scheme"], &["scm", "ss"], None, None),
    d("Shell", &["bash", "sh", "zsh", "shell"], &["sh", "ksh", "bash"], Some(Filename::Exact(&["PKGBUILD"])), Some(Language::Shell)),
    d("Sieve", &["sieve"], &["siv", "sieve"], None, None),
    d("Smalltalk", &["smalltalk"], &["st"], None, None),
    d("Solr", &["solr"], &[], None, None),
    d("SML", &["sml"], &["sml", "sig", "fun", "smackspec"], None, None),
    d("SPARQL", &["sparul", "sparql"], &["rq", "sparql"], None, None),
    d("Spreadsheet", &["excel", "formula", "spreadsheet"], &[], None, None),
    d("Squirrel", &["squirrel"], &["nut"], None, None),
    d("Stylus", &["stylus"], &["styl"], None, None),
    d("Swift", &["swift"], &["swift"], None, Some(Language::Swift)),
    d("sTeX", &["stex"], &[], None, None),
    d("LaTeX", &["tex", "latex"], &["text", "ltx", "tex"], None, None),
    d("SystemVerilog", &["systemverilog"], &["v", "sv", "svh"], None, None),
    d("Tcl", &["tcl"], &["tcl"], None, None),
    d("Textile", &["textile"], &["textile"], None, None),
    d("TiddlyWiki", &["tiddlywiki"], &[], None, None),
    d("Tiki wiki", &["tiki wiki"], &[], None, None),
    d("TOML", &["toml"], &["toml"], None, Some(Language::Toml)),
    d("Troff", &["troff"], &["1", "2", "3", "4", "5", "6", "7", "8", "9"], None, None),
    d("TTCN", &["ttcn"], &["ttcn", "ttcn3", "ttcnpp"], None, None),
    d("TTCN_CFG", &["ttcn_cfg"], &["cfg"], None, None),
    d("Turtle", &["turtle"], &["ttl"], None, None),
    d("Web IDL", &["web idl"], &["webidl"], None, None),
    d("VB.NET", &["vb.net"], &["vb"], None, None),
    d("VBScript", &["vbscript"], &["vbs"], None, None),
    d("Velocity", &["velocity"], &["vtl"], None, None),
    d("Verilog", &["verilog"], &["v"], None, None),
    d("VHDL", &["vhdl"], &["vhd", "vhdl"], None, None),
    d("XQuery", &["xquery"], &["xy", "xquery", "xq", "xqm", "xqy"], None, None),
    d("Yacas", &["yacas"], &["ys"], None, None),
    d("Z80", &["z80"], &["z80"], None, None),
    d("MscGen", &["mscgen"], &["mscgen", "mscin", "msc"], None, None),
    d("Xù", &["xù"], &["xu"], None, None),
    d("MsGenny", &["msgenny"], &["msgenny"], None, None),
    d("Vue", &["vue"], &["vue"], None, None),
    d("Angular Template", &["angular template"], &[], None, None),
];

/// JavaScript's `\s` (and `String.prototype.trim`): Unicode `White_Space` without U+0085, plus
/// U+FEFF.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// The language name an info string starts with, lowercased: `python` for ` ```python `,
/// `ts` for ` ```ts title="a.ts" `, `rust` for ` ```{.rust} `. Ports
/// `info.trim().replace(/^\{?\.?/, '').split(/[\s{},]/)[0].toLowerCase()` from
/// `src/lib/code-highlight.ts`; `None` when that is empty.
pub fn info_language_name(info: &str) -> Option<String> {
    let info = info.trim_matches(is_js_space);
    let info = info.strip_prefix('{').unwrap_or(info);
    let info = info.strip_prefix('.').unwrap_or(info);
    let end = info.find(|c| is_js_space(c) || matches!(c, '{' | '}' | ',')).unwrap_or(info.len());
    let name = info[..end].to_lowercase();
    (!name.is_empty()).then_some(name)
}

/// `LanguageDescription.matchLanguageName(languages, name, false)`: the first catalog entry with
/// `name` (case-insensitively) among its aliases. Not fuzzy, as in the Electron app.
pub fn match_language_name(name: &str) -> Option<&'static LanguageDescription> {
    let name = name.to_lowercase();
    CATALOG.iter().find(|description| description.alias.contains(&name.as_str()))
}

/// The catalog entry an info string names, whether or not it has a native grammar. This is the
/// Electron app's `codeLanguage(info)`.
pub fn description_for_info(info: &str) -> Option<&'static LanguageDescription> {
    match_language_name(&info_language_name(info)?)
}

/// `LanguageDescription.matchFilename(languages, filename)`: first the catalog's filename
/// patterns, then the extension after the last dot. Code blocks don't use this (the Electron app
/// matches info strings by name only, so ` ```py ` stays plain); it's here for embeds and code
/// files.
pub fn description_for_filename(filename: &str) -> Option<&'static LanguageDescription> {
    if let Some(description) = CATALOG.iter().find(|d| d.filename.is_some_and(|f| f.test(filename))) {
        return Some(description);
    }
    let dot = filename.rfind('.')?;
    let extension = &filename[dot + 1..];
    if extension.is_empty() {
        return None;
    }
    CATALOG.iter().find(|d| d.extensions.contains(&extension))
}
