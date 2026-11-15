# Hover, completion and signature docs: what servers send, how editors draw it

Status: research, 2026-10-31. Primary sources only (LSP spec, editor and server source at the commits listed under "Revisions read"). Nothing was run except fetching and reading files; no server output was captured live, so example output below is taken from each project's own tests or read from its formatting code. Unverified points are marked **(unverified)** and collected at the end.

Scope: the native code editor's hover popup (`hover_markdown` / `inline_markdown` in `native/crates/app/src/code/popups.rs:195,319`, drawn by `hover_block` in `native/crates/app/src/code/element.rs:1469`), the completion docs pane (`element.rs:1285,1369`) and the signature hint (`element.rs:1391`), fed by `text_of` / `documentation_of` in `native/crates/code_lsp/src/convert.rs:207,224`. Servers: ty, Pyright, typescript-language-server / tsgo, gopls, rust-analyzer, clangd, jdtls.

## Summary: recommendations

### What the app does today, and where it breaks

- `text_of` drops `MarkupContent.kind`, so `plaintext` hovers (ty and gopls when asked for plaintext, clangd plaintext, any server that ignores the preference) go through the Markdown path: `*`, `_`, `#`, indentation and line breaks get reinterpreted. `documentation_of` also drops the kind, and a bare `string` in completion or signature `documentation` means plain text (that is how the reference client treats it, see §1).
- Completion docs and signature docs are drawn as raw strings, not parsed at all (`element.rs:1285,1369-1371,1391`): `**`, `&nbsp;`, fences and `\_` escapes show literally. They are also cut at 700 and 300 characters.
- `hover_markdown` closes a fence on any line that starts with three backticks, and takes everything after the first three backticks as the info string. ty opens its doctest and literal blocks with 11 backticks (`ty_ide/src/docstring/markdown/general.rs:14`), ty, tsgo, Zed and VS Code all lengthen fences when the code contains backticks, so: the language lookup fails (no colour) and a ```` ``` ```` line inside the block ends it early.
- No CommonMark indented code blocks. gopls emits every doc-comment code block as a tab-indented block with no fence (`go/doc/comment/markdown.go:58-68`); today those lines get joined into a paragraph.
- No headings, lists, tables, block quotes, italics or HTML handling. Servers rely on all of these: ty `## Parameters` (`structured.rs:324`), clangd `### Parameters` and bullet lists (`Hover.cpp:1633-1645`), gopls `###` headings, jdtls and Pyright pipe tables, TypeScript `*@param*` italics, rust-analyzer `___` rules.
- The client doesn't do `completionItem/resolve`. Several servers only send completion documentation from resolve (VS Code's TS provider fetches details lazily, `completions.ts:197-204`), so the docs pane is often empty.

### Parse with the workspace's Markdown parser, not a second hand-written one

The repo already has a CommonMark + GFM parser (`native/crates/markdown`, a Rust port of `@lezer/markdown` with tables, task lists, strikethrough and autolinks) and a read-only Markdown drawing path used by chat (`native/crates/app/src/chat/markdown.rs`). Hover docs are ordinary GFM plus a few server quirks, so: normalize the string per server, parse it with `markdown::parse`, and map the tree onto a small set of popup blocks (below). Every editor surveyed uses a real CommonMark parser: VS Code uses marked, Zed and Helix use pulldown-cmark, Neovim uses tree-sitter-markdown. noice.nvim and lspsaga add string substitutions in front (fences, rules, entities, `<pre>`) and still hand the result to tree-sitter.

### What to trust from servers

- **The kind.** Keep `MarkupContent.kind` through `code_lsp` (an enum, not a `String`). `plaintext` is drawn verbatim: keep line breaks and leading spaces, wrap long lines, no Markdown. VS Code does this by escaping every Markdown token and turning space runs into `&nbsp;` and newlines into paragraphs (`htmlContent.ts:73-80`). Neovim shows a single plaintext hover raw with no syntax, and wraps it in a bare fence when it's combined with other hovers (`buf.lua:153-165`). noice.nvim always wraps plaintext in a fence (`noice/lsp/format.lua:28-29`). Zed and Helix treat plaintext as Markdown (`hover_popover.rs:830`, `completion.rs:504-511`, which has a `TODO`); don't copy that.
- **Fence labels.** Servers label their signature blocks: `python` (Pyright, ty), `xml` (ty, for `<class 'X'>`-style types, `ty_ide/src/hover.rs:424-435`), `typescript` (TS), `tsx` (TS `@example`), `go`, `rust` (every untagged rustdoc fence is rewritten to `rust`, `rust_doc.rs:40-73`), `text`, `cpp` / `objective-c` / `objective-cpp` (clangd, `Hover.cpp:160-165`), `java`. Take the first word of the info string, the way VS Code (`markdownRenderer.ts:651-661`) and Zed (`markdown.rs:1329-1334`) do. With no label, use the buffer's language (VS Code `editorMarkdownCodeBlockRenderer.ts:42-49`, Zed `markdown.rs:1664`). Indented code blocks: Zed leaves them uncoloured (`markdown.rs:1665`), but for gopls they are always Go, so colour them with the buffer language.
- **Structure the server already built.** ty restructures Google, NumPy and reST docstrings into `## Parameters` / `**name**: \`type\`` sections. clangd's Doxygen mode emits `### Brief` / `### Parameters` / `### Returns` / `### Details`. TS emits `*@tag*` lines, and jdtls turns Javadoc `<dl>` blocks into `Parameters:` blocks. Draw the Markdown faithfully and don't parse docstrings a second time on the client, except for the gaps listed next.

### What to normalize client-side, per server

| Server | Normalize before parsing |
|---|---|
| all | Hover `contents` shapes: `MarkupContent` keeps its kind. A `MarkedString` that's a plain string is Markdown. `{language, value}` is a fenced code block. An array is one block each, separated by a rule. jdtls uses the array form. |
| all | Decode HTML entities in text, not in code: `&nbsp;` `&lt;` `&gt;` `&amp;` `&quot;` `&#39;` `&#x27;` `&apos;` `&ensp;` `&emsp;` plus numeric `&#NN;`/`&#xNN;`. Neovim conceals the same list (`markdown_inline/highlights.scm:105-128`); noice and lspsaga substitute them. A full CommonMark parser decodes entities in text and leaves them alone in code spans and blocks, which is correct. |
| Pyright | Lines ending in two spaces are hard breaks, and indentation comes as leading `&nbsp;` runs (`docStringConversion.ts:91,297-300`). `<`/`>` are pre-escaped, and `_ * ~ [ ]` are backslash-escaped (`:80,86-89,381-389`). Doctest and `::` literal blocks become ```` ``` ```` fences with **no** language (`:422-426`), so the Python fallback applies. reST tables become pipe tables followed by `\n<br/>\n` (`:656`), so allow `<br>`/`<br/>` as a line break. `.. note::`, `.. warning::`, `.. deprecated::` etc. bodies are **dropped** by Pyright (`:787-833`) and can't be recovered from its Markdown. |
| ty | 11-backtick fences, `xml` fences, `&nbsp;` indentation plus `  \n` hard breaks (`general.rs:271,439-451`). Admonitions arrive as `**Note:**`, `**Deprecated since version 1.2:**` etc. (`general.rs:192-238`). `## Parameters` etc. are h2. Draw headings in hovers small (clangd uses h3 for the same reason, `Hover.cpp:1561-1563`). Signature-help docs are plaintext strings (`ty_server/.../signature_help.rs:116,132-133`). |
| TypeScript | `*@param* \`x\` — text` and `*@returns* — text` lines joined with `  \n\n` (`textRendering.ts:80-106,220`, tsgo `hover.go:274-341`). Links: typescript-language-server sends `file:///…#L12,5` (`previewer.ts:173-176`), tsgo sends `file:///…#12,5-12,10` (`hover.go:1032-1034`), and VS Code's own extension uses `command:_typescript.openJsDocLink?…` (`textRendering.ts:158-166`). |
| gopls | Indented (tab) code blocks with no fence, `###` headings, paragraphs already joined onto one line, aggressive backslash escapes (`markdown.go:58-68,96-121,160-186`). Sections are separated by `---` (`hover.go:1781-1786`), and the footer is a `[\`Name\` on pkg.go.dev](https://pkg.go.dev/…)` link (`hover.go:1900-1902`). |
| rust-analyzer | `___` as a rule (`render.rs:1139-1143`). Intra-doc links are already resolved to `https://docs.rs/…` or `https://doc.rust-lang.org/…` (`doc_links.rs:52-99,553-630`). With `hover.links.enable=false`, non-URL links are stripped (`doc_links.rs:102-120`). Hidden `# ` doctest lines are already removed (`rust_doc.rs:46-47,75-78`). Completion and signature docs are always `markdown`, whatever the client asked for (`to_proto.rs:124-127,562-567`). |
| clangd | The default `CommentFormat: Plaintext` sends *escaped* Markdown, so Doxygen commands such as `@param` show up as literal text (`Hover.cpp:1791-1794`, `config.md:615`). Doxygen mode (clangd 22, `config.md:599-617`) passes raw comment HTML through as text (`SymbolDocumentation.cpp:116-130`). Optional client-side Doxygen lift for the plaintext mode: the pretty_hover.nvim approach (§12). |
| jdtls | Deprecated `MarkedString[]`: a `{language:"java"}` signature, then a Markdown Javadoc string, then `Source: *Java 21 (module: java.base)*` (`HoverInfoProvider.java:145-160`). Javadoc HTML goes through flexmark html2md: pipe tables, `<dl>` as label lines ending in two spaces with indented definitions (`HtmlToMarkdownConverter.java:363-393`), and `jdt://contents/…` or `file:///…#<line>` link targets (`JavadocContentAccess2.java:738-747`). |

### Block model to support

Block level, from what the servers above emit:

- **Code block** `{lang, text, fenced|indented}`. Follow CommonMark fence rules: a closing fence uses the same character and is at least as long as the opener. `~~~` fences count too (rustdoc, Pyright `docStringConversion.ts:83-84`). An unterminated fence runs to the end. Colour with tree-sitter by language. The first code block is the **signature** for six of the seven servers; clangd's default layout opens with a `### kind \`name\`` heading and puts the definition block last (`Hover.cpp:1701-1781`), while its Doxygen layout puts it right after the heading (`:1583-1586`).
- **Heading** h1-h6, drawn as bold body-size or slightly larger text; never large. h2 (ty) and h3 (clangd, gopls) are the common levels.
- **Paragraph** with inline runs: text, `code`, *emphasis*, **strong**, ~~strike~~, link, autolink, hard break (two trailing spaces, backslash, `<br>`), soft break (a space).
- **Rule** `---` / `***` / `___`, used as the section separator by every server. Collapse runs of rules and drop a leading or trailing one (clangd does the same, `Markup.cpp:325-342`).
- **List**, ordered (with a start number) or bullet, nested, tight or loose. Used by clangd's parameter lists, Pyright lists, gopls `  - ` items and Javadoc `<ul>`.
- **Table** with GFM alignment (Pyright reST tables, Javadoc tables, Rust docs). Min-content columns and horizontal scroll, like Zed's `table_columns_min_size` (`hover_popover.rs:1083`).
- **Block quote**, plus `> [!NOTE]`-style alerts if wanted. VS Code only turns alert syntax on behind an internal flag (`htmlContent.ts:23`, `markdownRenderer.ts:526-528`), and render-markdown.nvim draws callouts (README:755).
- **HTML**: no general HTML. Render a safe inline subset as styling: `<code>`/`<tt>` as code (Helix `markdown.rs:209-223`, Zed `markdown.rs:3360-3380`), `<b>/<strong>`, `<i>/<em>`, `<br>`, `<sub>/<sup>`, `<kbd>`, and `<pre>` as a code block (noice `text/markdown.lua:67`, lspsaga `hover.lua:90-94`). Hide comments (Zed `markdown.rs:3346-3357`) and show other tags as literal text (Zed does this for HTML blocks; VS Code with `supportHtml=false` drops them, `markdownRenderer.ts:550-562`).
- **Semantic overlays (optional)**: a deprecation banner when the docs contain `*@deprecated*` (TS), `**Deprecated since version` (ty) or `@deprecated`/`\deprecated` (raw clangd), or when the completion item has `tags:[1]`. To get that tag the client has to advertise `completionItem.tagSupport` (spec `completion.md:74-78,433-440`; the app currently sends `deprecatedSupport:false` and no `tagSupport`, `service.rs:1118-1119`).

### Layout patterns worth copying

- Signature block first, in the editor font with syntax colours; docs below in the UI font; a rule between them. Every server except clangd (default layout) already sends this order.
- Width: VS Code defaults to 500 px (`hoverWidget.css:33-36`) and widens to the window width when content overflows (`contentHoverWidget.ts:217-235`); the widget is resizable. Zed uses 120 em, at most half the editor width and at least 20 em, by 16 lines, at most half the editor height and at least 4 lines (`element.rs:4462-4469`). Helix uses 120 columns (`markdown.rs:387`). Height is always capped and the content scrolls.
- Code in hovers wraps in VS Code (`white-space: pre-wrap`, `hoverWidget.css:111-113`). Prefer wrapping signatures and scrolling tables.
- Size cap: VS Code truncates Markdown over 100,000 characters (`markdownRenderer.ts:568-571`). Zed keeps a 100,000-byte budget and never cuts inside a fence marker (`hover_popover.rs:43,813-945`). Use a large byte cap plus scrolling instead of the 300/700-character cuts.
- Hover range: highlight `Hover.range` (spec `hover.md:77-81`; Neovim marks it with `LspReferenceTarget`, `buf.lua:167-178`).
- Multiple servers: Neovim puts a `# name` heading per client (`buf.lua:150-152`), Helix uses `**[1/2] name**` (`hover.rs:35`), and hover.nvim cycles through sources (README:70-75).
- Expand / collapse verbosity: VS Code draws a +/- column (`markdownHoverParticipant.ts:305-317`) and re-requests with `verbosityDelta` (`:432-442`). TypeScript supports this from 5.9 (`hover.ts:36-40,54-60`), typescript-language-server passes `verbosityLevel` (`lsp-server.ts:698-735`), and tsgo replies `canIncreaseVerbosity` when the client sets the experimental `hoverVerbosityLevel` capability (`hover.go:93-95`).
- Copy button on code blocks: Zed shows one on hover (`markdown.rs:1796-1801`).
- rust-analyzer hover actions (Run / Debug / Implementations / Go to type) arrive under the experimental `hoverActions` capability, as command-link groups drawn under the hover (`lsp-extensions.md:825-856`).

### Pitfalls

1. **Plaintext with significant whitespace.** Docstrings and Doxygen in plaintext rely on indentation and line structure. Don't reflow. Pyright and ty do the reverse conversion when sending Markdown (`&nbsp;` indents plus two-space breaks), so honour both.
2. **Fences.** Fences can be longer than three backticks, can use `~~~`, can have info strings like `rust,no_run` or `{.cpp}` (clangd strips the `.`, `SymbolDocumentation.cpp:266-290`), can be indented inside list items, or can be unterminated. Pyright only recognises fences of exactly three backticks or tildes (`docStringConversion.ts:83-84`) and only closes one at the opener's indent (`:444-456`); ty strips fence indentation but keeps the body's (`general.rs:121-140`).
3. **Indented code blocks** (gopls, and any Markdown docstring indented four or more spaces). ty encodes indentation as `&nbsp;` precisely so that Markdown doesn't treat it as code (`general.rs:16-22,58-74`).
4. **HTML in docs.** Javadoc is HTML before conversion. clangd Doxygen and Python docstrings can contain raw tags, and Pyright emits `<br/>`. The spec says clients may strip HTML (`markupContent.md:53-54`); `general.markdown.allowedTags` exists to advertise what's kept (`markupContent.md:69-97`), but none of the servers here read it (grepped ty, gopls, rust-analyzer and clangd capability code).
5. **Entities and escapes.** Decode entities in text only. Remove backslash escapes on ASCII punctuation (CommonMark); gopls escapes `` ` _ * [ < \ `` everywhere and `+ - * #` / `1.` at line start.
6. **Huge docs.** Module docstrings and rustdoc crate docs can be tens of KB. Use a byte budget, lazy layout, and highlight code only below the size limit (the app's `code_highlight::within_size_limit` already exists).
7. **Link targets.**
   - `file://` with a fragment: parse it with VS Code's regex `^L?(\d+)(?:,(\d+))?(-L?(\d+)(?:,(\d+))?)?` (1-based line and column, optional range; `opener.ts:154-167`). That one regex covers typescript-language-server `#L12,5`, tsgo `#12,5-12,10` and jdtls `#12`. Zed takes the first number only (`hover_popover.rs:1179-1196`).
   - `jdt://contents/…` needs jdtls's `java/classFileContents` request (`JDTLanguageServer.java:1036`).
   - `command:` URIs only run from trusted content: VS Code drops them unless `isTrusted` (`markdownRenderer.ts:491-497`) and TS allow-lists a single command (`textRendering.ts:232`). Drop them, or map the known ones.
   - `http(s)`: open in the browser.
   - No scheme (relative, unresolved intra-doc `[Foo]`): show as text.
   - `data:` and `javascript:`: drop (`markdownRenderer.ts:493`).
8. **Hard-break heuristics.** clangd adds two-space hard breaks after lines ending in `.:,;!?` and before lines starting with `@` or `\` (`Markup.cpp:611-656`). Helix turns every soft break into a line break (`markdown.rs:333-340`), which keeps docstring layout but breaks reflow; CommonMark's soft break becomes a space. Keep CommonMark semantics; the servers already insert hard breaks where layout matters.
9. **Duplicate detail.** A completion `detail` often repeats a code block inside `documentation`; blink.cmp removes the duplicate (`sources/lsp/hacks/docs.lua:40-84`).

### Suggested order of work

1. Carry `kind` through `code_lsp` for hover, completion and signature docs; draw plaintext verbatim.
2. Normalize hover shapes (arrays, `MarkedString`), parse with `markdown::parse`, and map to blocks. That gives correct fences, indented code, headings, lists, tables, emphasis and entities.
3. Use the same renderer in the completion docs pane and the signature hint; replace the character cuts with a height cap and scrolling.
4. Links: build the fragment parser and the scheme handlers (file, http(s), jdt, command allow-list).
5. Add `completionItem/resolve` (with `resolveSupport.properties: ["documentation","detail"]`) and `tagSupport`.
6. Optional: a clangd raw-Doxygen lift, a deprecation banner, verbosity +/-, rust-analyzer hover actions.

---

## 1. LSP specification (3.17; 3.18 draft identical on these points)

- `MarkupKind` is `'plaintext' | 'markdown'`. Markdown "should follow the GitHub Flavored Markdown Specification" ([markupContent.md:3,13-24][lsp-markup]). Clients "might sanitize the returned markdown… could decide to remove HTML" ([markupContent.md:53-54][lsp-markup]).
- `general.markdown` (3.16): `{parser, version?, allowedTags?}`; `allowedTags` was added in 3.17 ([markupContent.md:69-97][lsp-markup]). Known parsers listed: marked 1.1.0 and Python-Markdown 3.2.2 ([:100-105][lsp-markup]). Declared under client capabilities ([initialize.md:538-542][lsp-init]).
- Hover: `contentFormat?: MarkupKind[]`, "the order describes the preferred format" ([hover.md:14-26][lsp-hover]). `contents: MarkedString | MarkedString[] | MarkupContent` and `range?: Range` "used to visualize a hover" ([hover.md:71-82][lsp-hover]). `MarkedString` is deprecated: a string is Markdown, `{language, value}` equals a fenced block, and "markdown strings will be sanitized — that means html will be escaped" ([hover.md:89-107][lsp-hover]).
- Completion and signature `documentation?: string | MarkupContent` ([completion.md:573-576][lsp-compl], [signatureHelp.md:245-251][lsp-sig]). The spec doesn't spell out what a bare string means. The reference client returns it as a plain string, which VS Code shows as plain text ([protocolConverter.ts:459-472][vlsn-pc]), while a bare `MarkedString` in a hover becomes Markdown ([:436-457][vlsn-pc]). `ParameterInformation.label` may be `[start, end]` offsets with `labelOffsetSupport` ([signatureHelp.md:39,286-296][lsp-sig]).
- `CompletionItemTag.Deprecated = 1` needs `completionItem.tagSupport` ([completion.md:74-78,433-440][lsp-compl]).
- 3.18 differs from 3.17 only in wording for these sections (diffed).

## 2. VS Code core (microsoft/vscode @ 11ba54a)

- **Model.** `MarkdownString {value, isTrusted?: boolean | {enabledCommands}, supportThemeIcons?, supportHtml?, baseUri?, uris?}` ([htmlContent.ts:13-41][vsc-hc]). `appendText` escapes Markdown tokens, replaces each space or tab with `&nbsp;`, escapes `>`, and turns `\n` into a paragraph break ([:73-80][vsc-hc]); this is how plaintext reaches the screen. `appendCodeblock` picks a fence longer than any backtick run in the code ([:87-90,175-188][vsc-hc]).
- **Plaintext from servers.** vscode-languageclient maps `plaintext` MarkupContent to `appendText` and `MarkedString {language}` to `appendCodeblock`, and sets `isTrusted`/`supportHtml` from client options ([protocolConverter.ts:436-497][vlsn-pc]). Completion and signature `string` docs stay plain strings ([:459-472][vlsn-pc]).
- **Renderer** ([base/browser/markdownRenderer.ts][vsc-mdr]): marked plus DOMPurify. Values over 100,000 characters are cut with "…" ([:568-571][vsc-mdr]). The optional `fillInIncompleteTokens` repairs streaming Markdown ([:233-246][vsc-mdr]). Links: escapes are stripped, the title defaults to the decoded file path for `file:` and is empty for `command:` ([:120-155][vsc-mdr]). After rendering, every `<a>` keeps its target in `data-href`. `data:`, `javascript:`, untrusted `command:` and `_workbench.downloadResource` links are unwrapped to text ([:488-509][vsc-mdr]). Allowed link schemes: http, https, mailto, file, vscode-file, vscode-remote, vscode-remote-resource, vscode-notebook-cell, internal, plus `command` when trusted ([:768-790][vsc-mdr]).
- **HTML.** Without `supportHtml`, raw HTML tokens render as nothing (trusted content may keep `<span>`) ([:550-562][vsc-mdr]). With it, DOMPurify keeps `basicMarkupHtmlTags` (a, abbr, b, blockquote, br, code, details/summary, dl/dt/dd, em, h1-h6, hr, i, img, kbd, li, ol, p, pre, s, sub, sup, table…, ul, …; [domSanitize.ts:15-80][vsc-ds]) plus `input` ([markdownRenderer.ts:705-708][vsc-mdr]). `style` is allowed only on `<span>`, as color / background-color with hex or theme variables ([:740-752][vsc-mdr]).
- **Code blocks.** The info string is cut at the first whitespace, `+`, `|`, `:`, `,`, `{` or `?` ([:651-661][vsc-mdr]). It's resolved through `getLanguageIdByLanguageName`; with no alias the editor's own language is used, then plaintext; blocks are tokenized with the editor's tokenizer and font ([editorMarkdownCodeBlockRenderer.ts:36-65][vsc-ecb]).
- **Hover widget.** Each hover part is its own `div.markdown-hover` ([markdownHoverParticipant.ts:516-546][vsc-mhp]). Max width comes from `--vscode-hover-maxWidth`, default 500px, with `word-wrap: break-word`, and code uses `pre-wrap` ([hoverWidget.css:33-36,111-113][vsc-hwcss]). The widget measures overflow with wrapping off and widens to the body width minus 14px if needed; height is capped to the available space ([contentHoverWidget.ts:189-235][vsc-chw]). It's a resizable content widget ([resizableContentWidget.ts:87-95][vsc-rcw]). Settings: `editor.hover.enabled/delay/sticky/hidingDelay/above` ([editorOptions.ts:2409-2443][vsc-eo]).
- **Verbosity.** Hovers expose `canIncreaseVerbosity` / `canDecreaseVerbosity`; +/- icons are drawn in a side column, and a click re-requests with `HoverContext.verbosityRequest {verbosityDelta, previousHover}` ([markdownHoverParticipant.ts:39-40,70-77,305-317,432-442][vsc-mhp]).
- **Link opening** uses `extractSelection`, which reads `#L12`, `#12,5` or `#L1,2-L3,4` (1-based) ([opener.ts:154-167][vsc-op]).
- **(unverified)** marked's defaults are `gfm: true` and `breaks: false`; VS Code passes `markedOptions` through without setting them at the hover call site.

## 3. TypeScript

### VS Code's TypeScript extension (same commit)

- Hover = `appendCodeblock(displayString, 'typescript')`, prefixed `(loading...)` while the syntax server answers, then `documentationToMarkdown(documentation, tags)` ([hover.ts:71-95][vsc-tshover]). Verbosity is used from TS 5.9 ([hover.ts:36-40,54-60][vsc-tshover]).
- Tags ([textRendering.ts][vsc-tr]):
  - `@param` / `@template` / `@extends` / `@augments`: `*@param* \`name\` — doc`, or `  \n` + doc when the doc is multi-line ([:71-86][vsc-tr]).
  - `@returns`: dropped when empty ([:88-95][vsc-tr]).
  - Every other tag (`@deprecated`, `@see`, `@throws`, `@since`, …): `*@tag* — text` ([:100-106][vsc-tr]); no special treatment for deprecation in the hover.
  - `@example`: plain text (no `{@link}`), wrapped in ```` ```tsx ```` unless it already contains a fence; a leading `<caption>…</caption>` becomes a line above ([:26-48][vsc-tr]).
  - `@default`: code block ([:58-60][vsc-tr]); `@author` un-obfuscates `<email>` ([:49-57][vsc-tr]).
  - Tags are joined with `  \n\n` ([:216-221][vsc-tr]).
- `{@link}` / `{@linkcode}` / `{@linkplain}`:
  - With a target: `[text](command:_typescript.openJsDocLink?<json> "Open symbol link")`; `linkcode` puts the text in backticks ([:153-166][vsc-tr]).
  - URL with no target: `<url>` or `[text](url)` ([:167-181][vsc-tr]).
  - Content is trusted for that one command only ([:232,253][vsc-tr]).
- Signature help: the label is plain text, prefix + params joined by separators + suffix. Parameters are `[start, end]` offsets with their own Markdown docs. Signature docs exclude `@param` tags ([signatureHelp.ts:64-89][vsc-tssig]). Completion docs come from lazy `completionEntryDetails` ([completions.ts:197-204,265-271][vsc-tscompl]).

### typescript-language-server (@ 7b28f10, 2026-10-09)

- Same formatter ported. Hover: ```` ```typescript ```` block + docs as `MarkupContent`, and `verbosityLevel` / `canIncreaseVerbosityLevel` when the client supports it ([lsp-server.ts:698-735][tsls-srv]).
- Links become `file:///path#L<line>,<offset>` (1-based) instead of command URIs ([previewer.ts:173-176][tsls-prev]); bare URLs are emitted unbracketed ([:181-185][tsls-prev]). Signature help as in VS Code ([hover.ts:53-71][tsls-hover]; that file holds the signature-help conversion).

### tsgo (microsoft/typescript-go @ 89d5d5b, 2026-08-20)

- Honours `hover.contentFormat`. In Markdown: `formatQuickInfo` wraps the quick info in a ```` ```typescript ```` fence lengthened past any backticks, then docs ([hover.go:28-30,75-80,350-355,954-973][tsgo-hover]).
- Tags are `*@name*` with `` `param` `` names. `@example` goes in a `tsx` fence (caption with ` — `). `@see` links to the named symbol and `@throws` writes the type, each after ` — ` ([hover.go:260-347,1055-1060][tsgo-hover]).
- Symbol links: `uri#L,C-L,C` (1-based, no `L` prefix) ([hover.go:1020-1041][tsgo-hover]). Experimental `canIncreaseVerbosity` ([:93-95][tsgo-hover]).
- Signature help uses comment text only, no tags ([signaturehelp.go:295,460,672][tsgo-sig]).

## 4. Python

### Pyright (@ 74743ab)

- **Hover format.** Python parts become ```` ```python ```` fences in Markdown, or text + blank line in plaintext ([hoverProvider.ts:72-100][pyr-hover]). Labels look like `(function) def f(...)`, `(variable) x: int`, `(class) C`, `(module) m`, `(parameter) p`, `(type) T = …` ([:225-244,383,432,501,530,573,581][pyr-hover]). Docs come after a `---` separator ([:102-116,172-213][pyr-hover]). Hovering a parameter or a return arrow shows only the extracted parameter or return doc ([:118-170][pyr-hover]).
- **Conversion** ([docStringConversion.ts][pyr-dsc]) is a line state machine and does not restructure Google or NumPy sections:
  - Plain text: `<`/`>` → `&lt;`/`&gt;` outside inline code; `_ * ~ [ ]` backslash-escaped except inside `[..](..)` links ([:302-398][pyr-dsc]). ``` ``x`` ``` → `` `x` ``, and reST roles such as `:class:\`X\`` become `` `X` `` ([:94-101,400-410][pyr-dsc]).
  - Indentation changes force `  \n` breaks, and leading spaces become `&nbsp;` ([:265-300][pyr-dsc]).
  - Field-list lines (`:param x:`, `@param`, `name: desc`, `name (type): desc`) get a forced break and `&nbsp;` indent ([:565-611][pyr-dsc]).
  - Code: backtick fences pass through, closing only at the opener's indent ([:428-456][pyr-dsc]). Doctest `>>>` blocks and `::` literal blocks become unlabelled ```` ``` ```` fences ([:422-426,459-548][pyr-dsc]).
  - Directives: `.. code-block::` becomes a fence, `.. class::` a fence of its argument, and every other directive (note, warning, deprecated, versionadded, …) is dropped together with its body ([:550-560,787-833][pyr-dsc]).
  - Headers: `~~~` and `+++` underlines become `---` ([:340-355][pyr-dsc]). Lists: indents of four or more spaces are halved so the item isn't read as code ([:721-768][pyr-dsc]).
  - reST simple tables become pipe tables ending with `\n<br/>\n`; multi-line headers are joined with `<br>` ([:613-718][pyr-dsc]).
- Plaintext docs: `cleandoc`-style dedent with duplicate blank lines removed ([:29-43][pyr-dsc]).
- Parameter docs for signature help come from a substring search for `@param x`, `:param x`, `x: ` or `x (` ([docStringUtils.ts:61-110][pyr-dsu]). They're used for the active parameter only, and the signature docs are converted to Markdown ([signatureHelpProvider.ts:371-415][pyr-sh]).
- **Pylance.** Pyright's `DocStringService` takes `forceLiteral` and `sourceFileUri` arguments that Pyright ignores ([docStringService.ts:18-60][pyr-dss]), and builtins are flagged `forceLiteral` ([hoverProvider.ts:186-190][pyr-hover]). That's a seam for Pylance's own converter. **(unverified)** what Pylance does differently; it's closed source and not documented in primary sources found.

### ty (astral-sh/ruff @ 23a16fa)

- Server: Markdown if the client prefers it for hover, else plaintext ([ty_server hover.rs:55-76][ty-srvhover], [capabilities.rs:138-139,337-349][ty-caps]). Completion docs follow the completion preference ([completion.rs:118-131][ty-srvcompl]). **Signature-help docs are always plaintext strings** ([signature_help.rs:116,132-133][ty-srvsig]).
- Hover parts (signature, type, docstring) are joined by `\n---\n` in Markdown or a 45-dash line in plaintext ([markup.rs:60-76][ty-markup], [ty_ide hover.rs:330-347][ty-hover]). Code goes in fences lengthened past any backtick run, minimum 3 ([markup.rs:37-58][ty-markup]). Types beginning with `<` (`<class 'C'>`) are fenced as `xml` ([hover.rs:424-435][ty-hover]).
- Docstrings: PEP 257 trim, then Markdown ([docstring.rs:29-35][ty-ds]). reST field lists, Google and NumPy sections are parsed into `## Parameters` / `## Arguments` / `## Keyword Arguments` / `## Other Parameters` / `## Attributes` / `## Returns` / `## Yields` / `## Raises`. Each item is `**name**: \`type\`` + `  \n` + description; types are normalized and reST roles stripped ([structured.rs:22-27,128-140,310-330,555-630,694-790][ty-struct]). Example from ty's own test: `:param str value: The input value.` / `:rtype: str` → `## Parameters\n**value**: \`str\`  \nThe input value.\n\n## Returns\n\`str\`` ([hover.rs:706-760][ty-hover]).
- Unstructured text ([general.rs][ty-gen]): indentation becomes `&nbsp;` with hard breaks, so layout survives without Markdown reading it as code ([:16-74,271,439-451][ty-gen]). Doctests and `::` / `.. code-block::` blocks become 11-backtick fences labelled `python`, or the directive's language ([:14,117-118,240,330-352][ty-gen]). Existing Markdown fences pass through ([:121-150][ty-gen]). Admonitions and version directives become bold labels such as `**Warning:**`, `**Added in version 3.0:**`, `**Deprecated since version 1.2.3:**` ([:162-238][ty-gen]); see the test output in [docstring.rs:469-537][ty-ds]. Dunder names are escaped (`\_\_value\_\_`).

## 5. rust-analyzer (@ 9e0d1ec)

- Kind follows the client; for PlainText the server runs `remove_markdown` ([hover.rs:153-154][ra-hover], [to_proto.rs:2090-2100][ra-tp]). Completion and signature docs are always `markdown` ([to_proto.rs:124-127,562-567][ra-tp]).
- Layout: an optional ```` ```rust ```` module-path block, ```` ```rust ```` signature, extras (memory layout, drop glue, separated by `\n---\n`), `\n___\n` substituted generic types, `\n___\n\n` docs ([render.rs:1118-1160,1019,1088][ra-render]). Lints show a bare fence with `---` ([:334][ra-render]). `Markup::fenced_block` always uses three backticks ([markup.rs:37-42][ra-markup]).
- `format_docs`: untagged fences and rustdoc attributes (`no_run`, `should_panic`, `ignore`, `edition…`, `E0123`) become ```` ```rust ````. Other languages are kept. Hidden `# ` lines are dropped and `##` is unescaped to `#` ([rust_doc.rs:6-78][ra-rd]).
- Links: with `hover.links.enable` (default true), intra-doc links (`[Vec]`, ``[`crate::x`]``) and path links are resolved to `https://docs.rs/{crate}/{version}/…` or `https://doc.rust-lang.org/{channel}/…`, and the Markdown is re-serialized with pulldown-cmark-to-cmark ([doc_links.rs:52-99,553-630][ra-dl]). Disabled: only inline links containing `://` are kept ([doc_links.rs:102-120][ra-dl]). **(unverified)** the exact serialization of an intra-doc link that fails to resolve; the code keeps its original target ([doc_links.rs:82-88][ra-dl]).
- Settings: `hover.documentation.enable`, `hover.documentation.keywords.enable`, `hover.links.enable`, `hover.actions.*`, `hover.memoryLayout.*`, `hover.show.enumVariants/fields/traitAssocItems`, `hover.maxSubstitutionLength` ([configuration_generated.md:739-895][ra-cfg]).
- Extensions: `hoverActions` (`Hover.actions: CommandLinkGroup[]`, drawn as rows of links under the hover) and `hoverRange` (send a selection `Range` to get the type of an expression) ([lsp-extensions.md:825-856,906-920][ra-ext]).

## 6. gopls (golang/tools @ 0f43377; go/doc/comment @ golang/go 67ced03)

- `hoverKind` is one of `FullDocumentation` (default), `SynopsisDocumentation`, `NoDocumentation`, `SingleLine` (for plugin authors), or `Structured` (JSON, "misguided", to be removed). `linksInHover` is `true` (links to `linkTarget`, default `pkg.go.dev`), `false`, or `"gopls"` (its own doc viewer) ([settings.md:495-544][gopls-set]). The format is the first `hover.contentFormat` entry ([settings.go:1092][gopls-setgo]).
- `formatHover`: the signature or type declaration in ```` ```go ```` (Markdown only), then the doc, promoted fields and methods (fenced), then the footer and link. Sections are separated by `\n\n---\n\n` in Markdown and `\n` in plaintext ([hover.go:1705-1797][gopls-hover]). Link: ``[`Name` on pkg.go.dev](url)``, or nothing in plaintext ([:1872-1907][gopls-hover]).
- `DocCommentToMarkdown` uses `go/doc/comment` with heading IDs suppressed (VS Code would show `{#…}`), and doc links become `https://<linkTarget>/<importpath>#Recv.Name` ([comment.go:35-58][gopls-comment]).
- The printer ([markdown.go][go-md]):
  - Headings are `### ` (default level 3, [print.go:18-22,58-63][go-print]).
  - Paragraph newlines become spaces ([:160-172][go-md]), and `` ` _ * [ < \ `` are always escaped ([:174-183][go-md]), plus `+ - * #` and `N.`/`N)` at line start ([:96-121][go-md]).
  - **Code blocks are tab-indented with no fence** ([:58-68][go-md]).
  - Lists: `  - ` or ` N. `, with loose lists separated by blank lines ([:70-91][go-md]).

## 7. clangd (llvm-project @ 24ea9d2; clangd-www @ ae5866d)

- `Documentation.CommentFormat` (clangd 22): `Plaintext` (default, Markdown syntax escaped), `Markdown` (rendered, HTML escaped), or `Doxygen` (parsed with Clang's Doxygen parser and extended with parameter and return sections) ([config.md:599-617][clangd-cfg], [Config.h:213-224][clangd-configh]). It affects hover and completion. Hover kind comes from `contentFormat` ([ClangdLSPServer.cpp:521-524,541,1284-1289][clangd-lsp]). `present()` picks `presentDefault().asMarkdown()`, `presentDoxygen().asMarkdown()`, `presentDefault().asEscapedMarkdown()` or `asPlainText()` ([Hover.cpp:1783-1798][clangd-hover]).
- Default layout: `### <kind> \`name\``, ruler, `→ \`ret\``, `Parameters:` + bullets of `` `type name = default` ``, `Type: \`T\``, value / offset / size / passed-as lines, then the comment, ruler, and the definition in a ```` ```cpp ```` block (or `objective-c` / `objective-cpp`) ([Hover.cpp:1701-1781,160-165][clangd-hover]). h3 is chosen because VS Code draws h1/h2 huge ([:1561-1563][clangd-hover]).
- Doxygen layout ([Hover.cpp:1549-1699][clangd-hover]): header, definition, `### Brief`, `### Template Parameters` and `### Parameters` as bullets `` `type name` - doc ``, `### Returns` `` `T` - doc `` plus `\retval` lines, `### Details`, then type, value and size lines.
- Doxygen inline commands ([SymbolDocumentation.cpp][clangd-sd]):
  - `\c` / `\p` become code, `\b` bold, `\e` / `\a` / `\em` italic; other inline commands become `**@cmd**` + code arguments; `\n` becomes `  \n` ([:33-40,82-112][clangd-sd]).
  - `\li` / `\arg` become bullets. `\note` / `\warning` become `**Note:**  \n…`. `\throws` and other block commands: `**@cmd** \`arg\` text` ([:212-262,343-350][clangd-sd]).
  - `\code{.lang}` becomes a fence labelled `lang`; `\verbatim` becomes an unlabelled fence ([:266-330][clangd-sd]).
  - HTML tags in comments are re-emitted as raw text ([:116-138][clangd-sd]).
- Markdown writer ([Markup.cpp][clangd-markup]):
  - The ruler is `\n---\n` ([:366-381][clangd-markup]), and consecutive or edge rulers are collapsed ([:325-342][clangd-markup]).
  - Code blocks use a fence marker chosen against their content ([:300-317,383-397][clangd-markup]).
  - Paragraph line breaks: in Markdown output a line gets `  ` when it ends in `.:,;!?` or the next line starts with `@` or `\`; plaintext has more triggers (`- * @ \ > # \``, `1.`) ([:478-504,611-656][clangd-markup]).

## 8. jdtls (eclipse.jdt.ls @ 713dcb1)

- Hover returns `List<Either<String, MarkedString>>`: a `MarkedString("java", signature)`, then the Markdown Javadoc as a bare string, then `Source: *…*` ([HoverInfoProvider.java:84,95-160,224-249][jdt-hip]). For annotation methods a `Default:` value is appended ([:272-295][jdt-hip]).
- Javadoc goes to HTML (Eclipse `CoreJavadocAccess`) and then to Markdown through `HtmlToMarkdownConverter` (jsoup + flexmark html2md with tables) ([JavaDoc2MarkdownConverter.java:22-37][jdt-j2m], [JavadocContentAccess2.java:96-114][jdt-jca]). Java 23 `///` Markdown doc comments are passed through as Markdown when they're "plain markdown" ([:100-105][jdt-jca]).
- The converter ([HtmlToMarkdownConverter.java][jdt-h2m]):
  - `<tt>` becomes code and `<dfn>` italic ([:90-104][jdt-h2m]).
  - Tables are normalized so `<th>` only appears in the header row ([:106-143][jdt-h2m]).
  - `eclipse-javadoc:` and `#` anchors are unwrapped to text, and `(` `)` in `jdt://` hrefs are percent-encoded ([:156-170][jdt-h2m], [JDTUtils.java:2244-2256][jdt-utils]).
  - `<dl>` becomes a `<dt>` line with two trailing spaces and then indented `<dd>` content ([:363-410][jdt-h2m]); this is how "Parameters:", "Returns:" and "Throws:" arrive.
  - `@snippet` markers are cleaned up ([:452-470][jdt-h2m]).
- `{@link}` targets: `<location uri>#<line+1>`, where the URI is `file://` or `jdt://contents/…` ([JavadocContentAccess2.java:738-747][jdt-jca]). Opening `jdt://` needs `java/classFileContents` ([JDTLanguageServer.java:1036][jdt-ls]).

## 9. Zed (@ ba63a02)

- LSP to blocks: a `MarkedString` string becomes Markdown and `{language}` becomes Code; `MarkupContent` becomes Markdown or PlainText by kind ([lsp_command.rs:2975-3012][zed-lspc]).
- `combine_hover_blocks` joins blocks with `\n\n` under a 100,000-byte budget. **PlainText is passed through as Markdown.** Code blocks get a fence longer than any backtick run. Truncation backs off so it never cuts inside a fence marker ([hover_popover.rs:43,813-945][zed-hp]).
- Parsing: pulldown-cmark with tables, footnotes, strikethrough, task lists, smart punctuation, heading attributes, GFM, superscript and subscript ([parser.rs:13-23][zed-parser]). Hover uses `MarkdownOptions::default()`, so `parse_html` is off ([markdown.rs:522-530,657-668][zed-md]). HTML blocks are drawn as literal text and comments are hidden; inline `<code>` becomes code ([markdown.rs:3346-3384][zed-md]).
- Code blocks: language by name or extension, retried with the first word; with no label, the buffer's language (fallback); indented blocks get no language ([markdown.rs:1326-1351,1664-1665][zed-md]). Copy button shown on hover ([:1796-1801][zed-md]).
- Style: UI font for text, buffer font for code, link underlined, headings bold at base size with a top margin, tables at minimum column width ([hover_popover.rs:1028-1090][zed-hp]).
- Size: max 120 em (≤ half the editor width, ≥ 20 em) × 16 lines (≤ half the height, ≥ 4 lines) ([element.rs:4462-4469][zed-el], [hover_popover.rs:39-42][zed-hp]).
- Links: `file` links open in the workspace, and the first number in the fragment is used as the line ("Ruby LSP uses URLs with #L1,1-4,4"); other links go to `open_url_or_file` ([hover_popover.rs:1157-1215][zed-hp]).
- Signature help: the label is coloured with the buffer's grammar, and signature and parameter docs are Markdown entities ([signature_help.rs:234-243,360-363][zed-sig]).

## 10. Helix (@ ba40e54, 2026-09-29)

- Hover: `MarkedString {language}` becomes a fence (unless the language is `markdown`), arrays are joined with `\n\n`, and `MarkupContent` uses its value whatever the kind ([ui/lsp/hover.rs:161-183][hx-hover]). Multiple servers are labelled `**[i/n] name**` ([:35][hx-hover]).
- Renderer: pulldown-cmark with only strikethrough enabled, so no tables ([markdown.rs:172-182][hx-md]). `<code>…</code>` becomes code ([:209-223][hx-md]). Fenced blocks are coloured by language; indented blocks aren't ([:296-305,31-60][hx-md]). Headings use theme styles, inline code and **raw HTML are shown in the code style**, every soft or hard break becomes a newline, and rules are `───` ([:310-343][hx-md]). Width is at most 120 columns, with scrolling ([:371-390][hx-md], cap at :387).
- Completion docs: `detail` goes in a fence in the buffer's language, then the docs; **plaintext is treated as Markdown** (`TODO: convert to wrapped text`) ([completion.rs:492-525][hx-compl]).

## 11. Neovim core (@ cc917b9)

- `vim.lsp.buf.hover` collects every client's result. With more than one client, each gets a `# client.name` heading. A single plaintext result is shown with no Markdown; with several clients, plaintext is wrapped in a bare fence ([buf.lua:81-180][nv-buf]). `Hover.range` is highlighted with `LspReferenceTarget` ([:167-178][nv-buf]).
- `convert_input_to_markdown_lines`: a string goes in as is; `MarkupContent` uses its value (plaintext not escaped); `{language}` becomes a fence; arrays recurse ([util.lua:630-676][nv-util]).
- `open_floating_preview(contents, 'markdown')` normalizes first: removes `\r`, collapses blank lines, and replaces thematic breaks with a `─` line as wide as the window ([util.lua:1358-1375][nv-util]). It then opens a scratch buffer with `filetype=markdown`, `conceallevel=2`, wrap / linebreak / breakindent, and `vim.treesitter.start`. The window shrinks once concealed fence lines are hidden ([util.lua:1585-1729][nv-util]).
- Code fences are coloured through tree-sitter injection by info string ([markdown/injections.scm:1-4][nv-inj]). `&nbsp; &lt; &gt; &amp; &quot; &ensp; &emsp;` are concealed as their characters ([markdown_inline/highlights.scm:103-128][nv-mdi]).
- `stylize_markdown` (regex, entity table at [util.lua:1240-1256][nv-util]) is deprecated in favour of treesitter + `conceallevel=2` ([deprecated.txt:78-79][nv-dep]).

## 12. Neovim plugins

- **pretty_hover.nvim** (Fildo7525 @ 934df97): rewrites Doxygen- and Javadoc-style text before showing it. Defaults: `@class` → `###`, `@brief` → bold, `@li` → ` - `, `@ref` / `@c` / `@name` / `@a` → bold or code, and `@param` / `@tparam` / `@see` / `@retval` lines grouped under "Parameters" / "Types" / "See" / "Return Value" headings. `@code…@endcode` becomes a fence. `@return` is handled separately. `@error` / `@bug`, `@warning` / `@throw` and `@note` / `@remark` get colours ([config.lua:5-60][ph-cfg]). There's also an API to reuse the parser, e.g. for blink.cmp ([README.md:184-204][ph-readme]). Solves: servers (clangd in its default mode, older jdtls) that pass doc commands through raw.
- **hover.nvim** (lewis6991 @ e73c00d): a framework of hover providers (LSP per client, diagnostics, man, dictionary, GitHub, Jira, DAP, fold preview) with `switch('next'|'previous')` between sources and mouse hover ([README.md:30-82][hn-readme]). LSP content goes through `convert_input_to_markdown_lines` with filetype markdown ([providers/lsp.lua:61-65,73-90][hn-lsp]). Solves: several sources in one popup, one at a time.
- **noice.nvim** (folke @ 7bfd942, 2025-11-03): overrides `convert_input_to_markdown_lines`, `stylize_markdown` and `cmp.entry.get_documentation` so that everything goes through its renderer ([README.md:66-70][noice-readme]). Plaintext is wrapped in a bare fence ([lsp/format.lua:14-37][noice-fmt]). It turns `<pre>` into fences, decodes entities, collapses blank lines, colours each fence by language, and conceals backslash escapes ([text/markdown.lua:25-125][noice-md]). Solves: consistent treesitter rendering across hover, signature help and cmp docs.
- **render-markdown.nvim** (MeanderingProgrammer @ 8e87953): decorates Markdown buffers with heading backgrounds, code block backgrounds, bordered pipe tables, callouts and checkboxes, HTML comment concealing and custom tag icons ([README.md:702,755,926-951][rm-readme]). A `buftype=nofile` override covers LSP floats ([:982-987][rm-readme]), and it integrates with blink.cmp and nvim-cmp ([:152][rm-readme]). Solves: hover docs that look like a rendered document instead of concealed source.
- **blink.cmp** (Saghen @ d4318ec): the docs window shows `detail` (deduplicated, coloured with the buffer filetype), then a `─` separator virtual line, then the documentation coloured as Markdown via treesitter. A string `documentation` is treated as plaintext ([lib/window/docs.lua:22-75][blink-docs]). If `detail` repeats a code block from the docs, that block is moved into `detail` and removed from the docs ([sources/lsp/hacks/docs.lua:40-84][blink-hack]). Solves: duplicated signatures, completion docs that look like hovers.
- **lspsaga hover** (nvimdev @ cf6fc94): its own float sized as a fraction of the screen (`hover.max_width/max_height`) ([hover.lua:58-60][saga-hover]). It cleans lines by removing stray backslashes, decoding `&nbsp; &lt; &gt;` and mapping `<pre>` to fences ([:70-104][saga-hover]), then shows them with markdown treesitter and extra conceal rules ([:131-158][saga-hover]), with a key to open the link under the cursor ([:19-30,206][saga-hover]). Solves: the same entity and escape noise, with link following.

---

## Conventions per language

| Language / server | Doc comment style | What the server sends (Markdown requested) | Client-side handling |
|---|---|---|---|
| Python / Pyright | PEP 257 docstrings: reST/Sphinx (`:param:`), Google (`Args:`), NumPy (`Parameters\n----------`), Epytext (`@param`) | ```` ```python ```` label (`(function) def …`), `---`, docstring converted line by line: escapes, `&lt;`/`&gt;`, `&nbsp;` indents, `  \n` breaks, unlabelled fences for doctest and literal blocks, pipe tables + `<br/>`; sections not restructured; admonition bodies dropped | CommonMark parse, decode entities, honour hard breaks, unlabelled fence = Python, allow `<br>`; parameter/return docs on param hover are fragments |
| Python / ty | same | ```` ```python ```` or ```` ```xml ```` signature, `\n---\n`, structured `## Parameters` / `## Returns` / `## Raises` with `**name**: \`type\``, 11-backtick python fences, `**Note:**` / `**Deprecated since version …:**`, `&nbsp;` indents; signature-help docs plaintext | Full fence rules (length, info first word), small h2, plaintext signature docs drawn verbatim |
| TS / JS (tsserver via typescript-language-server, tsgo) | JSDoc / TSDoc: `@param`, `@returns`, `@example`, `@deprecated`, `@see`, `@throws`, `{@link}` / `{@linkcode}` | ```` ```typescript ```` quick info, Markdown docs, `*@tag* \`name\` — text` lines joined with `  \n\n`, `@example` in ```` ```tsx ````, links `file:///…#L12,5` (ts-ls) or `#12,5-12,10` (tsgo) | Italic support, `tsx` alias, fragment parser, deprecation from `*@deprecated*` or completion tag, verbosity +/- (optional) |
| Go / gopls | Go doc comments (`go/doc/comment`: paragraphs, `# Heading`, indented code, lists, `[Name]` doc links) | ```` ```go ```` signature, `---`, doc with `###` headings, tab-indented code, escapes, `---`, `[\`Name\` on pkg.go.dev](…)` | CommonMark indented code (colour as Go), remove backslash escapes |
| Rust / rust-analyzer | rustdoc Markdown, intra-doc links, doctest fences with attributes | ```` ```rust ```` path + signature, `___`, docs with fences normalized to `rust`, hidden lines removed, links resolved to docs.rs / doc.rust-lang.org | `___` rule, `text` / `toml` fences, external links to the browser; optional hover actions |
| C / C++ / ObjC / clangd | Doxygen (`@brief`, `@param`, `@return`, `@retval`, `@note`, `\code`), plain `//` comments | Default: escaped plaintext doc under `### kind \`name\``, `→ \`ret\``, `Parameters:` bullets, definition in ```` ```cpp ````. Doxygen mode: `### Brief` / `### Parameters` / `### Returns` / `### Details`, `**Note:**`, `\code{.lang}` fences, raw HTML tags as text | Headings and lists; optional client-side Doxygen lift (pretty_hover-style) when raw `@param` / `\param` lines appear; show HTML tags as text |
| Java / jdtls | Javadoc (HTML + block tags), Java 23 `///` Markdown comments | `MarkedString[]`: java signature, Markdown Javadoc (html2md: pipe tables, `Parameters:  ` + indented items, code spans), `Source: *…*`; links `jdt://contents/…` or `file:///…#<line>` | Array-to-blocks normalization, tables, `jdt://` via `java/classFileContents`, line fragment |

## Not verified

- Pylance's docstring rendering. The Pyright seam is confirmed, but the Pylance converter is closed source.
- marked's default `gfm` / `breaks` options as they apply in VS Code's hover.
- The exact text rust-analyzer emits for an intra-doc link that doesn't resolve.
- typescript-language-server's handling of `completionItem/resolve` for documentation (only VS Code's extension was read).
- jdtls deprecation output (`@deprecated`): not traced through Eclipse's `CoreJavadocAccess`.
- Whether VS Code's `vscode-languageclient` sets `supportHtml` for a given extension; it's an option passed in by the client ([protocolConverter.ts:284][vlsn-pc]), and the default wasn't checked.
- Live output of any server; everything above comes from code and tests.

## Revisions read

| Repo | Commit (date) |
|---|---|
| microsoft/language-server-protocol | 112d978951f2223a962bf19516637862f587bf55 (2026-10-27) |
| microsoft/vscode | 11ba54a90a0ff8720cf47c086f5a9948eef9cf2c (2026-10-31) |
| microsoft/vscode-languageserver-node | a0981e3d9c68397553696b0fb2bebb9dd024e4ba |
| typescript-language-server/typescript-language-server | 7b28f104e741feba092045550738e8549e4ccb11 (2026-10-09) |
| microsoft/typescript-go | 89d5d5b2849a0db0957065889ca58536fa6d2e4a (2026-08-20, default-branch HEAD) |
| microsoft/pyright | 74743ab17950a6bd205935e21808102a610d40a1 (2026-10-29) |
| astral-sh/ruff (ty) | 23a16fa018cf3b219c2edc7a2b739881e023a874 (2026-10-31) |
| rust-lang/rust-analyzer | 9e0d1ec24eb81de12160ecfa7f31c89735bda951 (2026-10-30) |
| golang/tools (gopls) | 0f433775b36d0f73ebb153029747fd4fa5318de3 (2026-10-30) |
| golang/go | 67ced031087a7dfe99211535fc923fdc80e8bd9f |
| llvm/llvm-project (clangd) | 24ea9d257831ee5d6f827511b35ddb09036859b8 (2026-10-31) |
| llvm/clangd-www | ae5866d4552e30a173b8e9c3cec872a82e4c0120 (2026-09-18) |
| eclipse-jdtls/eclipse.jdt.ls | 713dcb1f789071779a695177072bfd937524e0ad (2026-10-30) |
| zed-industries/zed | ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d (2026-10-31) |
| helix-editor/helix | ba40e547426b0f9896c8bdc699a4ab11f2b37dbc (2026-09-29) |
| neovim/neovim | cc917b90adf3f32c76dc7338396435d0416bd200 (2026-10-31) |
| Fildo7525/pretty_hover | 934df974ef6158b100fe910e8556e6c4a66614c2 (2026-05-22) |
| lewis6991/hover.nvim | e73c00da3a9c87a21d2a8ddf7ab4a39824bd5d56 (2026-03-20) |
| folke/noice.nvim | 7bfd942445fb63089b59f97ca487d605e715f155 (2025-11-03) |
| MeanderingProgrammer/render-markdown.nvim | 8e8795368391036643b622875a6da6a51bcd33f4 (2026-10-10) |
| Saghen/blink.cmp | d4318ec75309a37e09757de0f16faa67bf22b890 (2026-10-30) |
| nvimdev/lspsaga.nvim | cf6fc9473bba1d332eda9887855ea29ed9b37701 (2026-07-16) |

Licensing note (AGENTS.md: reused code must be GPL-3.0-or-later compatible): this note records behaviour only and copies no implementation. Licences were not checked for this note; check each project's licence file at the commit above before porting any code.

[lsp-markup]: https://github.com/microsoft/language-server-protocol/blob/112d978951f2223a962bf19516637862f587bf55/_specifications/lsp/3.17/types/markupContent.md
[lsp-hover]: https://github.com/microsoft/language-server-protocol/blob/112d978951f2223a962bf19516637862f587bf55/_specifications/lsp/3.17/language/hover.md
[lsp-init]: https://github.com/microsoft/language-server-protocol/blob/112d978951f2223a962bf19516637862f587bf55/_specifications/lsp/3.17/general/initialize.md?plain=1#L538-L542
[lsp-compl]: https://github.com/microsoft/language-server-protocol/blob/112d978951f2223a962bf19516637862f587bf55/_specifications/lsp/3.17/language/completion.md
[lsp-sig]: https://github.com/microsoft/language-server-protocol/blob/112d978951f2223a962bf19516637862f587bf55/_specifications/lsp/3.17/language/signatureHelp.md
[vlsn-pc]: https://github.com/microsoft/vscode-languageserver-node/blob/a0981e3d9c68397553696b0fb2bebb9dd024e4ba/client/src/common/protocolConverter.ts#L436-L497
[vsc-hc]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/base/common/htmlContent.ts
[vsc-mdr]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/base/browser/markdownRenderer.ts
[vsc-ds]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/base/browser/domSanitize.ts#L15-L80
[vsc-ecb]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/editor/browser/widget/markdownRenderer/browser/editorMarkdownCodeBlockRenderer.ts#L36-L65
[vsc-mhp]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/editor/contrib/hover/browser/markdownHoverParticipant.ts
[vsc-hwcss]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/base/browser/ui/hover/hoverWidget.css
[vsc-chw]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/editor/contrib/hover/browser/contentHoverWidget.ts#L189-L235
[vsc-rcw]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/editor/contrib/hover/browser/resizableContentWidget.ts#L87-L95
[vsc-eo]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/editor/common/config/editorOptions.ts#L2409-L2443
[vsc-op]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/src/vs/platform/opener/common/opener.ts#L154-L167
[vsc-tshover]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/extensions/typescript-language-features/src/languageFeatures/hover.ts
[vsc-tr]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/extensions/typescript-language-features/src/languageFeatures/util/textRendering.ts
[vsc-tssig]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/extensions/typescript-language-features/src/languageFeatures/signatureHelp.ts#L64-L89
[vsc-tscompl]: https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/extensions/typescript-language-features/src/languageFeatures/completions.ts#L197-L271
[tsls-srv]: https://github.com/typescript-language-server/typescript-language-server/blob/7b28f104e741feba092045550738e8549e4ccb11/src/lsp-server.ts#L698-L735
[tsls-prev]: https://github.com/typescript-language-server/typescript-language-server/blob/7b28f104e741feba092045550738e8549e4ccb11/src/utils/previewer.ts#L160-L200
[tsls-hover]: https://github.com/typescript-language-server/typescript-language-server/blob/7b28f104e741feba092045550738e8549e4ccb11/src/hover.ts#L53-L71
[tsgo-hover]: https://github.com/microsoft/typescript-go/blob/89d5d5b2849a0db0957065889ca58536fa6d2e4a/internal/ls/hover.go
[tsgo-sig]: https://github.com/microsoft/typescript-go/blob/89d5d5b2849a0db0957065889ca58536fa6d2e4a/internal/ls/signaturehelp.go
[pyr-hover]: https://github.com/microsoft/pyright/blob/74743ab17950a6bd205935e21808102a610d40a1/packages/pyright-internal/src/languageService/hoverProvider.ts
[pyr-dsc]: https://github.com/microsoft/pyright/blob/74743ab17950a6bd205935e21808102a610d40a1/packages/pyright-internal/src/analyzer/docStringConversion.ts
[pyr-dsu]: https://github.com/microsoft/pyright/blob/74743ab17950a6bd205935e21808102a610d40a1/packages/pyright-internal/src/analyzer/docStringUtils.ts#L61-L110
[pyr-sh]: https://github.com/microsoft/pyright/blob/74743ab17950a6bd205935e21808102a610d40a1/packages/pyright-internal/src/languageService/signatureHelpProvider.ts#L371-L415
[pyr-dss]: https://github.com/microsoft/pyright/blob/74743ab17950a6bd205935e21808102a610d40a1/packages/pyright-internal/src/common/docStringService.ts#L18-L60
[ty-srvhover]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_server/src/server/api/requests/hover.rs#L55-L76
[ty-caps]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_server/src/capabilities.rs#L138-L349
[ty-srvcompl]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_server/src/server/api/requests/completion.rs#L118-L131
[ty-srvsig]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_server/src/server/api/requests/signature_help.rs#L116-L133
[ty-markup]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_ide/src/markup.rs
[ty-hover]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_ide/src/hover.rs
[ty-ds]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_ide/src/docstring.rs
[ty-struct]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_ide/src/docstring/markdown/structured.rs
[ty-gen]: https://github.com/astral-sh/ruff/blob/23a16fa018cf3b219c2edc7a2b739881e023a874/crates/ty_ide/src/docstring/markdown/general.rs
[ra-hover]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/crates/ide/src/hover.rs#L153-L154
[ra-tp]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/crates/rust-analyzer/src/lsp/to_proto.rs
[ra-render]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/crates/ide/src/hover/render.rs
[ra-markup]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/crates/ide/src/markup.rs#L37-L42
[ra-rd]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/crates/ide-db/src/rust_doc.rs#L6-L78
[ra-dl]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/crates/ide/src/doc_links.rs
[ra-cfg]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/docs/book/src/configuration_generated.md?plain=1#L739-L895
[ra-ext]: https://github.com/rust-lang/rust-analyzer/blob/9e0d1ec24eb81de12160ecfa7f31c89735bda951/docs/book/src/contributing/lsp-extensions.md?plain=1#L825-L920
[gopls-set]: https://github.com/golang/tools/blob/0f433775b36d0f73ebb153029747fd4fa5318de3/gopls/doc/settings.md?plain=1#L495-L544
[gopls-setgo]: https://github.com/golang/tools/blob/0f433775b36d0f73ebb153029747fd4fa5318de3/gopls/internal/settings/settings.go#L1092
[gopls-hover]: https://github.com/golang/tools/blob/0f433775b36d0f73ebb153029747fd4fa5318de3/gopls/internal/golang/hover.go#L1705-L1907
[gopls-comment]: https://github.com/golang/tools/blob/0f433775b36d0f73ebb153029747fd4fa5318de3/gopls/internal/golang/comment.go#L35-L58
[go-md]: https://github.com/golang/go/blob/67ced031087a7dfe99211535fc923fdc80e8bd9f/src/go/doc/comment/markdown.go
[go-print]: https://github.com/golang/go/blob/67ced031087a7dfe99211535fc923fdc80e8bd9f/src/go/doc/comment/print.go#L18-L63
[clangd-cfg]: https://github.com/llvm/clangd-www/blob/ae5866d4552e30a173b8e9c3cec872a82e4c0120/config.md?plain=1#L599-L617
[clangd-configh]: https://github.com/llvm/llvm-project/blob/24ea9d257831ee5d6f827511b35ddb09036859b8/clang-tools-extra/clangd/Config.h#L213-L224
[clangd-lsp]: https://github.com/llvm/llvm-project/blob/24ea9d257831ee5d6f827511b35ddb09036859b8/clang-tools-extra/clangd/ClangdLSPServer.cpp
[clangd-hover]: https://github.com/llvm/llvm-project/blob/24ea9d257831ee5d6f827511b35ddb09036859b8/clang-tools-extra/clangd/Hover.cpp
[clangd-sd]: https://github.com/llvm/llvm-project/blob/24ea9d257831ee5d6f827511b35ddb09036859b8/clang-tools-extra/clangd/SymbolDocumentation.cpp
[clangd-markup]: https://github.com/llvm/llvm-project/blob/24ea9d257831ee5d6f827511b35ddb09036859b8/clang-tools-extra/clangd/support/Markup.cpp
[jdt-hip]: https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/713dcb1f789071779a695177072bfd937524e0ad/org.eclipse.jdt.ls.core/src/org/eclipse/jdt/ls/core/internal/HoverInfoProvider.java
[jdt-j2m]: https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/713dcb1f789071779a695177072bfd937524e0ad/org.eclipse.jdt.ls.core/src/org/eclipse/jdt/ls/core/internal/javadoc/JavaDoc2MarkdownConverter.java
[jdt-jca]: https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/713dcb1f789071779a695177072bfd937524e0ad/org.eclipse.jdt.ls.core/src/org/eclipse/jdt/ls/core/internal/javadoc/JavadocContentAccess2.java
[jdt-h2m]: https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/713dcb1f789071779a695177072bfd937524e0ad/org.eclipse.jdt.ls.core/src/org/eclipse/jdt/ls/core/internal/javadoc/HtmlToMarkdownConverter.java
[jdt-utils]: https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/713dcb1f789071779a695177072bfd937524e0ad/org.eclipse.jdt.ls.core/src/org/eclipse/jdt/ls/core/internal/JDTUtils.java#L2244-L2256
[jdt-ls]: https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/713dcb1f789071779a695177072bfd937524e0ad/org.eclipse.jdt.ls.core/src/org/eclipse/jdt/ls/core/internal/handlers/JDTLanguageServer.java#L1036
[zed-lspc]: https://github.com/zed-industries/zed/blob/ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d/crates/project/src/lsp_command.rs#L2975-L3012
[zed-hp]: https://github.com/zed-industries/zed/blob/ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d/crates/editor/src/hover_popover.rs
[zed-parser]: https://github.com/zed-industries/zed/blob/ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d/crates/markdown/src/parser.rs#L13-L23
[zed-md]: https://github.com/zed-industries/zed/blob/ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d/crates/markdown/src/markdown.rs
[zed-el]: https://github.com/zed-industries/zed/blob/ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d/crates/editor/src/element.rs#L4462-L4469
[zed-sig]: https://github.com/zed-industries/zed/blob/ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d/crates/editor/src/signature_help.rs
[hx-hover]: https://github.com/helix-editor/helix/blob/ba40e547426b0f9896c8bdc699a4ab11f2b37dbc/helix-term/src/ui/lsp/hover.rs
[hx-md]: https://github.com/helix-editor/helix/blob/ba40e547426b0f9896c8bdc699a4ab11f2b37dbc/helix-term/src/ui/markdown.rs
[hx-compl]: https://github.com/helix-editor/helix/blob/ba40e547426b0f9896c8bdc699a4ab11f2b37dbc/helix-term/src/ui/completion.rs#L492-L525
[nv-buf]: https://github.com/neovim/neovim/blob/cc917b90adf3f32c76dc7338396435d0416bd200/runtime/lua/vim/lsp/buf.lua#L81-L180
[nv-util]: https://github.com/neovim/neovim/blob/cc917b90adf3f32c76dc7338396435d0416bd200/runtime/lua/vim/lsp/util.lua
[nv-inj]: https://github.com/neovim/neovim/blob/cc917b90adf3f32c76dc7338396435d0416bd200/runtime/queries/markdown/injections.scm#L1-L4
[nv-mdi]: https://github.com/neovim/neovim/blob/cc917b90adf3f32c76dc7338396435d0416bd200/runtime/queries/markdown_inline/highlights.scm#L103-L128
[nv-dep]: https://github.com/neovim/neovim/blob/cc917b90adf3f32c76dc7338396435d0416bd200/runtime/doc/deprecated.txt#L78-L79
[ph-cfg]: https://github.com/Fildo7525/pretty_hover/blob/934df974ef6158b100fe910e8556e6c4a66614c2/lua/pretty_hover/config.lua#L5-L60
[ph-readme]: https://github.com/Fildo7525/pretty_hover/blob/934df974ef6158b100fe910e8556e6c4a66614c2/README.md?plain=1#L184-L237
[hn-readme]: https://github.com/lewis6991/hover.nvim/blob/e73c00da3a9c87a21d2a8ddf7ab4a39824bd5d56/README.md?plain=1#L30-L82
[hn-lsp]: https://github.com/lewis6991/hover.nvim/blob/e73c00da3a9c87a21d2a8ddf7ab4a39824bd5d56/lua/hover/providers/lsp.lua#L61-L90
[noice-readme]: https://github.com/folke/noice.nvim/blob/7bfd942445fb63089b59f97ca487d605e715f155/README.md?plain=1#L66-L70
[noice-fmt]: https://github.com/folke/noice.nvim/blob/7bfd942445fb63089b59f97ca487d605e715f155/lua/noice/lsp/format.lua#L14-L37
[noice-md]: https://github.com/folke/noice.nvim/blob/7bfd942445fb63089b59f97ca487d605e715f155/lua/noice/text/markdown.lua#L25-L125
[rm-readme]: https://github.com/MeanderingProgrammer/render-markdown.nvim/blob/8e8795368391036643b622875a6da6a51bcd33f4/README.md?plain=1
[blink-docs]: https://github.com/Saghen/blink.cmp/blob/d4318ec75309a37e09757de0f16faa67bf22b890/lua/blink/cmp/lib/window/docs.lua#L22-L75
[blink-hack]: https://github.com/Saghen/blink.cmp/blob/d4318ec75309a37e09757de0f16faa67bf22b890/lua/blink/cmp/sources/lsp/hacks/docs.lua#L40-L84
[saga-hover]: https://github.com/nvimdev/lspsaga.nvim/blob/cf6fc9473bba1d332eda9887855ea29ed9b37701/lua/lspsaga/hover.lua
