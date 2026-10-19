# code_highlight

Syntax colouring for fenced code blocks in the native editor, without gpui. It matches the Electron editor's `src/lib/code-highlight.ts` (see docs/markdown-compatibility.md, "Code block highlighting (October 2, 2026)").

```rust
use code_highlight::{highlight, language_for_info, TokenClass};

let language = language_for_info("ts title=\"a.ts\"").unwrap(); // Language::TypeScript
for (range, class) in highlight(&language, "const x = 1; // c\n") {
    // range: byte offsets into the code; class.class_name() == "tok-keyword", ...
}
```

## API

- `language_for_info(info: &str) -> Option<Language>` reads the fence's info string the way the Electron app does: `info.trim().replace(/^\{?\.?/, '').split(/[\s{},]/)[0].toLowerCase()`, then `LanguageDescription.matchLanguageName(languages, name, false)`. The match is by name or alias only, not by extension. It returns `None` for no name, an unknown name, or a catalogued language without a native grammar.
- `description_for_info(info) -> Option<&'static LanguageDescription>` is the catalog entry itself, grammar or not (`codeLanguage(info)` in the Electron app). `info_language_name` and `match_language_name` are the two steps on their own.
- `description_for_filename(name)` is a port of `LanguageDescription.matchFilename`: the catalog's filename patterns first, then the last extension. Code blocks don't use it. It's there for embeds and code files.
- `CATALOG` is `@codemirror/language-data` 6.5.2's 143 descriptions in order, each with its `alias` list (given aliases plus the lowercased name) and `extensions`. It was generated from the installed package, so regenerate it rather than hand-editing.
- `highlight(language: &Language, code: &str) -> Vec<(Range<usize>, TokenClass)>` parses one block on its own. It returns byte ranges into `code`, ordered and non-overlapping, with adjacent same-class ranges merged. Plain text has no range.
- `SIZE_LIMIT = 200_000`, counted in UTF-16 code units as JavaScript's `length` is. `within_size_limit(code)` checks it, and `highlight` returns nothing past it.
- `TokenClass` has `Keyword`, `Name`, `Function`, `Number`, `Operator`, `Comment`, `String` and `Invalid`. `class_name()` gives the `tok-*` class and `theme_variable()` the `--syntax-*` variable.
- `Language::preload()` and `Language::is_loaded()` cover query compilation. A language compiles its queries on first use, which takes 5–16 ms (TypeScript is the slowest), and that includes the languages it nests (HTML: JavaScript and CSS). An editor can preload off the UI thread and recolour when that finishes, the way the Electron app recolours once a language loads.

The rest stays with the editor, as in `src/editor/code-highlighting.ts`:
- leave code inside quotes and callouts plain;
- parse each block separately;
- while typing, move the old colours with the text, and call `highlight` again for the edited block 150 ms after typing pauses.

`highlight` is thread-safe. It keeps one `tree_sitter_highlight::Highlighter` per thread and one compiled configuration per grammar per process.

## Languages

| `Language` | Catalog names it serves (aliases that select it) | Grammar crate |
| --- | --- | --- |
| `C` | C (`c`) | tree-sitter-c 0.24.2 |
| `Cpp` | C++ (`cpp`, `c++`) | tree-sitter-cpp 0.23.4 (C's query, then C++'s) |
| `Css` | CSS (`css`) | tree-sitter-css 0.23.2 |
| `Go` | Go (`go`) | tree-sitter-go 0.23.4 |
| `Html` | HTML (`html`, `xhtml`); `<script>` as JavaScript, `<style>` as CSS | tree-sitter-html 0.23.2 |
| `Java` | Java (`java`) | tree-sitter-java 0.23.5 |
| `JavaScript` | JavaScript (`javascript`, `js`, `node`, `ecmascript`) | tree-sitter-javascript 0.23.1 (with its JSX query) |
| `Jsx` | JSX (`jsx`) | tree-sitter-javascript 0.23.1 |
| `Json` | JSON (`json`, `json5`), JSON-LD (`jsonld`, `json-ld`) | tree-sitter-json 0.24.8 |
| `Markdown` | Markdown (`markdown`) | tree-sitter-md 0.5.3, block and inline, with this crate's queries |
| `Python` | Python (`python`) | tree-sitter-python 0.23.6 |
| `Ruby` | Ruby (`ruby`, `rb`, `jruby`, `macruby`, `rake`, `rbx`) | tree-sitter-ruby 0.23.1 (with locals) |
| `Rust` | Rust (`rust`); macro bodies as Rust | tree-sitter-rust 0.24.2 |
| `Shell` | Shell (`bash`, `sh`, `zsh`, `shell`) | tree-sitter-bash 0.23.3 |
| `Sql` | SQL, MySQL, PostgreSQL, SQLite, PLSQL (`sql`, `mysql`, `postgresql`, `sqlite`, `plsql`) | tree-sitter-sequel 0.3.11 |
| `Swift` | Swift (`swift`) | tree-sitter-swift 0.7.4 |
| `Toml` | TOML (`toml`) | tree-sitter-toml-ng 0.7.0 |
| `Tsx` | TSX (`tsx`) | tree-sitter-typescript 0.23.2 (JS, JSX, then TS queries) |
| `TypeScript` | TypeScript (`typescript`, `ts`) | tree-sitter-typescript 0.23.2 (JS, then TS queries, with locals) |
| `Yaml` | YAML (`yaml`, `yml`) | tree-sitter-yaml 0.7.2 |

The versions match gpui-component 0.7.3's `tree-sitter-*` features (`Cargo.toml` requirements, resolved in the lock), so enabling those features in the app shares the grammar builds instead of adding second ones. tree-sitter 0.26.13 and tree-sitter-json and tree-sitter-md were already in the lock. Each catalogued language not in this table (C#, Kotlin, PHP, Lua, XML, CQL and the rest) stays plain natively. In the Electron app they're coloured, so adding grammars is a follow-up.

## Capture names to classes

`tree-sitter-highlight` resolves each capture to the entry in `src/classes.rs` with the most dot-separated parts it contains. For example, `function.method.builtin` → `function.method`, and an unlisted `keyword.foo` → `keyword`. The class is the one the nearest Lezer tag gets under the Electron app's `codeHighlighter`. A Lezer tag takes the class of its nearest mapped ancestor: `variableName` → `name` → tok-name, `tagName` → `typeName` → tok-number.

| Tree-sitter capture | Lezer tag it stands for | Class |
| --- | --- | --- |
| `keyword`, `conditional`, `repeat`, `include`, `exception`, `storageclass`, `type.qualifier` | keyword, controlKeyword, definitionKeyword, moduleKeyword, modifier, operatorKeyword | Keyword |
| `variable`, `parameter`, `variable.parameter`, `variable.member`, `property`, `field`, `attribute`, `string.special.key` | variableName, propertyName, attributeName | Name |
| `character`, `md.entity` | character | Name |
| `function.macro`, `constant.macro` | macroName, special(name) | Name |
| `function`, `method`, `function.call`, `function.method`, `function.builtin` | function(variableName), function(propertyName) | Function |
| `label`, `md.label` | labelName | Function |
| `number`, `float`, `boolean` | number, bool | Number |
| `constant`, `constant.builtin` | constant(name), standard(name), atom, null-as-atom | Number |
| `type`, `type.builtin`, `constructor`, `tag`, `annotation` | typeName, className, tagName, annotation | Number |
| `namespace`, `module` | namespace | Number |
| `variable.builtin`, `string.special.symbol` | self, atom | Number |
| `operator` | operator and its subtags | Operator |
| `escape`, `string.escape`, `character.special` | escape | Operator |
| `string.regex`, `string.regexp` | regexp | Operator |
| `string.special` | special(string) | Operator |
| `text.uri`, `md.url`, `md.link`, `md.escape` | url, link, escape | Operator |
| `comment` (incl. `comment.documentation`), `meta` | comment, lineComment, blockComment, docComment, meta | Comment |
| `string` (incl. `string.documentation`) | string, docString, attributeValue | String |
| `processing`, `md.mark` | processingInstruction | String |
| `error`, `tag.error` | invalid | Invalid |
| `punctuation.*`, `delimiter`, `embedded`, `none`, `spell`, `text.*` | punctuation, separator, brackets, definition(name), content, heading, emphasis, monospace | plain |

The `md.*`, `meta`, `processing` and `annotation` captures are this crate's own. Upstream queries are composed the way each grammar's `tree-sitter.json` lists them. In 0.26 the last matching pattern wins, and `src/grammars.rs` adds these edits so the colours land where Lezer's do:
- **C and C++:** `#include`, `#define` and other directives are processingInstruction (tok-string), not keywords.
- **Rust:** attributes are meta (tok-comment).
- **Java:** annotation names are annotation (tok-number).
- **Python:** a decorator's `@` is meta and its name a plain name.
- **CSS:** classes and pseudo-classes are tok-number, ids tok-function, colours and keyword values tok-number, units tok-keyword, and `*` and `&` operators.
- **HTML:** the doctype is tok-comment, entities are tok-name, and attribute values include their quotes.
- **JavaScript and TypeScript:** escapes are coloured.
- **JSON:** keys are names, not strings.
- **TOML:** bare keys are names, not types.
- **YAML:** plain scalars are uncoloured (Lezer's `content`), and only quoted ones are strings.
- **SQL:** numbers are coloured, because upstream's patterns used Lua's `%d`.
- **Go:** catch-all identifiers move first, because upstream is written for first-match-wins.
- **SQL and Swift:** the trailing `@spell` capture is dropped, because it left comments plain.

`every_grammar_compiles` fails if a grammar update breaks one of these edits.

Markdown uses `queries/markdown*/` and follows Lezer's CommonMark styles:
- header, list, quote, code and emphasis marks and hard breaks: tok-string;
- code info and link labels: tok-function;
- links and URLs: tok-operator;
- link titles: tok-string;
- escapes: tok-operator;
- entities: tok-name;
- heading text, emphasis, code and tables: plain.

Inline content goes to the inline grammar and HTML to HTML. A Markdown example's own fenced code stays plain.

## Differences from the Electron colouring

The grammars differ, so token boundaries and a few roles differ:
- **Definitions:** tree-sitter doesn't separate a variable's definition from its uses. Lezer colours JavaScript `let x` (definition) plain and `x` (use) tok-name. Here both are tok-name. Python, whose Lezer grammar has no definition tag for variables, matches.
- **Names that look like constants:** tree-sitter queries guess from capitalisation. Python and JavaScript `Foo` and `FOO` are constructors and constants (tok-number), where Lezer has plain names (tok-name). JavaScript's `console`, `window` and `document` are builtins (tok-number).
- **Shell, Ruby and Swift:** these are legacy stream modes in the Electron app, not Lezer grammars, so their token roles follow the tree-sitter queries more than CodeMirror. For example, Shell flags like `-v` are tok-number.
- **Python's `print`:** a keyword in Lezer, a builtin function here.
- **SQL:** dialects share one grammar, so dialect-only keywords may stay plain. Table names are tok-number (types), where Lezer has tok-name.
- **Markdown:** tree-sitter-md parses GFM tables and strikethrough, which stay plain, as in CommonMark-only Lezer. A Lezer link's marks carry both tok-operator and tok-string, and here they're tok-string.
- **Plain spans:** these are omitted, not emitted as `tok-plain`. CodeMirror doesn't inherit a parent's class into children, so the results agree.
- **Offsets:** ranges are UTF-8 byte offsets. The Electron app's are UTF-16.
- **Caching:** no token cache. The Electron app keeps 200 recent blocks. At about 1–3 ms per 200-line block the editor may not need one. If it does, key it on (language, code).

## Speed

`cargo test -p code_highlight colours_two_hundred_lines_quickly -- --nocapture` colours 200-line blocks 30 times each and asserts a median under 5 ms. On an M3 Max, October 17, 2026:

| Language | Bytes | Tokens | Median | Max | First compile |
| --- | --- | --- | --- | --- | --- |
| Python | 4,560 | 720 | 0.89 ms | 1.1 ms | 5–9 ms |
| TypeScript | 6,960 | 1,280 | 1.45 ms | 1.6 ms | 15–16 ms |
| Rust | 6,780 | 1,060 | 2.05 ms | 2.2 ms | 13–14 ms |
| Markdown | 5,100 | 400 | 2.8 ms | 3.0 ms | 9 ms (with HTML, JS, CSS) |
| HTML | 5,740 | 880 | 1.03 ms | 1.2 ms | (compiled with Markdown) |

The numbers are the same in the dev and release profiles, because dependencies already build at opt-level 2. Rust's macro-body injection costs about 0.7 ms of its 2 ms. Markdown's time is one inline parse per paragraph. Combining those into one layer measured slower (3.8 ms).

## Licences

All permissive. Grammars, highlight queries and tree-sitter are MIT:

| Crate | Licence | Source |
| --- | --- | --- |
| tree-sitter 0.26.13, tree-sitter-highlight 0.26.13, tree-sitter-language 0.1.9 | MIT | github.com/tree-sitter/tree-sitter |
| tree-sitter-bash, -c, -cpp, -css, -go, -html, -java, -javascript, -json, -python, -ruby, -rust, -typescript | MIT | github.com/tree-sitter/tree-sitter-* |
| tree-sitter-md 0.5.3, tree-sitter-toml-ng 0.7.0, tree-sitter-yaml 0.7.2 | MIT | github.com/tree-sitter-grammars |
| tree-sitter-sequel 0.3.11 | MIT | github.com/derekstride/tree-sitter-sql |
| tree-sitter-swift 0.7.4 | MIT | github.com/alex-pinkus/tree-sitter-swift |
| regex, streaming-iterator, thiserror, cc, serde_json and the rest of the tree | MIT or Apache-2.0 (memchr and aho-corasick also Unlicense; foldhash Zlib; unicode-ident adds Unicode-3.0) | crates.io |

The highlight queries are compiled into the binary from those crates, with the edits listed above. `CATALOG` is data ported from `@codemirror/language-data` (MIT, Marijn Haverbeke and others). The Markdown queries are this crate's own. A packaged app needs the MIT notices for tree-sitter, the grammars and language-data in THIRD_PARTY_NOTICES.md.

## Tests

`cd native && CARGO_TARGET_DIR=/tmp/nl-target-highlight CARGO_BUILD_JOBS=4 cargo test -p code_highlight`

The tests:
- every grammar's queries compile;
- info-string parsing follows the Electron regexes (trimming, `{.lang}`, separators, case, JS whitespace);
- names and aliases match, extensions don't (`py`, `rs` stay plain, as in Electron);
- the catalog is intact;
- filename matching;
- `tests/code-highlight.test.ts`'s cases: its info strings, and the Python block whose `def` and `# note` are one token each, with different classes;
- one snippet per language with expected classes;
- plain text stays plain;
- invalid end tags;
- tokens are ordered, disjoint and on char boundaries;
- unknown languages;
- the size limit, in UTF-16 units;
- use from several threads;
- the benchmark.

`cargo test -p code_highlight dump -- --ignored --nocapture` prints every token of a sample per language.
