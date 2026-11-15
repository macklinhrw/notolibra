# Native editor: Markdown parsing approach (Rust / gpui)

Status: research, 2026-10-17. No code was run for this report except reading local crate sources. All throughput numbers are third-party and unverified for our corpus; the first implementation step is a benchmark spike (see "Decision gates").

## Requirements recap

- Re-parse on every keystroke for 15k-30k word notes (roughly 100-250 KB, 3-6k lines); p95 keystroke-to-frame well under 16 ms.
- Exact byte ranges for every node, including marker tokens, so live preview can hide/reveal syntax.
- CommonMark + GFM (tables, task lists, strikethrough, autolinks, footnotes) plus Obsidian: `[[a|alias]]`, `[[n#h]]`, `[[#^id]]`, `![[embed]]`, `==hl==`, `%%comment%%`, `#a/b` tags, `^block-id`, callouts (`> [!note]+ Title`), `$inline$`, `$$block$$`, YAML frontmatter.

## 1. tree-sitter-md

Sources: crate source in `~/.cargo/registry/src/*/tree-sitter-md-0.5.3`, [README](https://github.com/tree-sitter-grammars/tree-sitter-markdown), `gpui-component-0.7.3/Cargo.toml`.

Findings:

- gpui-component 0.7.3 (Apache-2.0, line 34) has features `tree-sitter-markdown = ["tree-sitter", "dep:tree-sitter-md"]` and `tree-sitter-markdown-inline`. It requires `tree-sitter = "0.26.13"` and `tree-sitter-md = "0.5.1"` (resolved locally to 0.5.3, MIT). tree-sitter 0.26.13 is MIT.
- Two grammars (block, inline). The Rust `MarkdownParser` (`bindings/rust/parser.rs`) parses blocks, then for each `inline` / `pipe_table_cell` node calls `set_included_ranges` (ranges exclude named child nodes such as nested block markers) and parses an inline tree. `MarkdownTree::edit` edits the block tree and every inline tree; reparse takes `old_tree`. So incremental edit API exists and is first-class (`InputEdit`, `parse(text, Some(&old))`).
- Caveat seen in source (lines ~378-430): old inline trees are matched to new inline nodes by sequential index `old_tree.inline_trees.get(i)`. Inserting or removing a block before position i shifts the pairing, so reuse for later inline trees may degrade (each still gets edited, so results stay correct, but reuse quality is unmeasured). Needs benchmarking on a 30k-word note.
- README: aims at CommonMark with GFM, intended for highlighting (neovim, helix); says there are "still lots of inaccuracies in the output" and it is "not recommended where correctness is important". MIT licence.
- Obsidian syntax: the grammar has compile-time flags `EXTENSION_WIKI_LINK` (`[[dest|text]]`, grammar.js l.179) and `EXTENSION_TAGS` (regex `#[0-9]*[a-zA-Z_\-\/][a-zA-Z_\-\/0-9]*`), both OFF by default. I verified the published 0.5.3 `node-types.json` contains neither `wiki_link` nor `tag`, so the crates.io build has none. Using them requires vendoring the repo, setting env vars (`EXTENSION_WIKI_LINK`, `EXTENSION_TAGS`) and regenerating `parser.c` with the tree-sitter CLI (Node toolchain in the build). Latex flag (`EXTENSION_LATEX`) exists in the inline grammar too. There is no `==highlight==`, `%%comment%%`, embeds, block ids, or Obsidian callouts; those would mean editing a grammar plus a ~59 KB hand-written C external scanner (`scanner.c`) for block structure.
- Frontmatter, pipe tables, task lists, strikethrough are default-on extensions. Footnotes and autolinks are not part of the grammar as far as README lists.
- Error behaviour: tree-sitter recovers from errors with ERROR nodes; a Zed commit mentions single ERROR nodes spanning thousands of lines causing query/highlight slowness ([Zed patch](https://git.secluded.site/zed/commit/6cdf954e2ce0e1a6b83ce116b81258d3b512adf1.patch)). Markdown has no real errors, but extension grammars can produce them.
- Obsidian-style semantics (a `%%` that swallows later markup, `$$` swallowing following lines) are context-dependent and a poor fit for LR-style grammar plus external scanner.

Verdict: great as-is for code-fence highlighting inside gpui-component (free), a poor base for the document model. Forking costs a C scanner plus grammar DSL we would own, and the maintainers say correctness is not the goal.

## 2. Rust Markdown parsers

| Crate | Version / licence | Offsets | Obsidian-relevant | Speed |
|---|---|---|---|---|
| [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) | 0.13.4, MIT, MSRV 1.71.1 | `into_offset_iter()` yields `(Event, Range)` | Options: `ENABLE_WIKILINKS` (`LinkType::WikiLink{has_pothole}` for `[[foo]]`/`[[foo\|bar]]`), `ENABLE_MATH` (`InlineMath`/`DisplayMath` events), `ENABLE_GFM` (only `[!NOTE]/TIP/IMPORTANT/WARNING/CAUTION` blockquote kinds), YAML and `+++` metadata blocks, tables, footnotes, tasklists, strikethrough, heading attributes, sub/superscript, definition lists ([Options](https://docs.rs/pulldown-cmark/latest/pulldown_cmark/struct.Options.html), [LinkType](https://docs.rs/pulldown-cmark/latest/pulldown_cmark/enum.LinkType.html)) | Fastest of the pure-Rust options: [ferromark's README benchmark](https://docs.rs/crate/ferromark/0.1.4/source/README.md) (a competitor's, self-published) reports 275 MiB/s vs comrak 71.8 MiB/s |
| [comrak](https://github.com/kivikakk/comrak) | BSD-2-Clause | `sourcepos` (line:col, on nodes) | wikilinks (both orders), math ($ / latex / code), alerts, front matter; arena AST with `RefCell` | Slower (authors say "not and will not be the fastest") |
| [markdown-rs](https://github.com/wooorm/markdown-rs) (`markdown` crate 1.0.0, MIT) | mdast with byte+line/col positions; "every byte accounted for" | GFM, math, frontmatter, MDX; no wikilinks, highlight, or callouts | No published numbers; README warns pathological inputs (many unclosed links/emphasis) can be very slow and suggests capping input around 500 KB |
| ferromark | 0.1.4 | - | - | New and unvetted; not considered |

No Rust Markdown parser in this list is incremental; none of their READMEs mention it. gpui-component itself renders Markdown with the `markdown` crate (markdown-rs 1.0.0) in its text-view, not for editing.

Facts relevant to us:

- pulldown-cmark at ~275 MiB/s would parse a 200 KB document in about 0.7 ms. Even a full reparse per keystroke is plausibly inside the budget; incremental per-segment parsing makes it comfortably so. Needs confirming on our machine and with our extension passes.
- pulldown-cmark does not know `==`, `%%`, tags, block ids, or arbitrary callout types. Its math and wikilink rules differ in detail from Obsidian's (not verified: how `![[x]]`, `[[a#b]]`, `[[#^id]]`, wikilinks inside table cells, and underscores inside wikilinks are treated). Obsidian-specific tokens therefore need our own scanner anyway.
- Zed (`crates/markdown`, GPL-3.0-or-later; when this was written the app was not open source, so it was not reused) uses pulldown-cmark with `into_offset_iter`, runs it on whole documents, handles frontmatter in a separate pass, and explicitly excludes math and wikilink options ([parser.rs](https://raw.githubusercontent.com/zed-industries/zed/main/crates/markdown/src/parser.rs)). Useful as behaviour precedent only.

## 3. How other editors / CodeMirror get incrementality

- Lezer: [guide](https://lezer.codemirror.net/docs/guide/) - parse caches `TreeFragment`s annotated with document changes; unchanged nodes are reused if their context hash matches. [@lezer/markdown source](https://raw.githubusercontent.com/lezer-parser/markdown/main/src/markdown.ts): `FragmentCursor` + `BlockContext.advance()` reuse whole block nodes when the composite-block context hash matches; reuse stops only after a node that is a safe boundary - `CodeBlock`, `ListItem`, `OrderedList`, `BulletList` are in `NotLast` ("Never stop directly after an indented code block, since those can continue after any number of blank lines"). Inline parsing runs per leaf block (`parseInline` in `finishLeaf`), so reuse is block-granular. Extension API: `MarkdownConfig { defineNodes, parseBlock, parseInline }` - this is how our current Electron extensions are written, so semantics to match already exist as MIT code (`@lezer/markdown` is MIT).
- Helix, Neovim, Zed's editor (not its preview crate): tree-sitter with markdown + markdown-inline injection for highlighting. None use it as a live-preview document model.
- Lapce: tree-sitter highlighting for Markdown source; no live preview I could find (not verified).
- Block-level reuse is therefore established practice (lezer's design is exactly "reuse closed top-level blocks"), but it works because the parser tracks context state; a naive "split on blank lines" is unsound.

### Is "split on blank lines, parse each block with pulldown-cmark" sound?

Not as stated. Counterexamples where a blank line does not end the construct:

1. Fenced code, `$$` math, `%%` comments, HTML blocks (types 1-5), frontmatter - blank lines are content; closing delimiters can be typed far below, flipping the state of everything between.
2. Lists (loose items separated by blank lines, list looseness), footnote definitions, indented code (continues after blanks), blockquotes with lazy continuation, callout bodies.
3. Global state: link reference definitions and footnote labels are resolved document-wide.
4. Edits at a boundary can merge or split segments (deleting a blank line, typing text on a blank line).

All are fixable with a line-level state machine (lezer-style context) and conservative merging, and the fix is cheap because a line scan of 5k lines is microseconds. So it is sound if the segmenter carries state and we verify with equivalence fuzzing (incremental == full parse).

## Recommendation

Adopt a layered, owned design; keep tree-sitter-md only for fenced-code highlighting (already free via gpui-component).

1. Block skeleton (own, incremental): hand-written line scanner producing top-level segments `(byte range, kind, entry state, exit state)`. State = {in fence(marker,len), in `$$`, in `%%`, in frontmatter, in HTML block kind, in list/quote/footnote container}. Conservative merge rules (list, footnote def, indented code, quote, callout stay one segment across blank lines). Port ideas from lezer's `NotLast` and context hash.
2. Segment content parsing: pulldown-cmark (MIT) per segment on the segment's text (offsets shifted by the segment start), GFM options on, WIKILINKS/MATH off so Obsidian rules stay ours.
3. Obsidian layer: own scanner, run per segment before pulldown, producing marker/content spans for wikilinks, embeds, `==`, `%%`, tags, block ids, `$`, and callout header. Tokens that pulldown would mis-parse are masked in the text fed to pulldown with same-byte-length ASCII filler so offsets stay exact (e.g. `[[a_b*c|x]]`, `$a_b$`, `%%...%%`, `|` inside a wikilink in a table cell). The scanner must skip code spans/fences itself (CommonMark backtick run rule) because pulldown has not run yet. This mask-and-reparse trick is the most fragile part; keep it small and test it against the Electron app's lezer output on real vault notes.
4. Output: per-segment `Vec<Node>` of `(kind, outer range, marker ranges, content range)`; the editor consumes flat span lists, never pulldown events.

Fallback if masking or CommonMark quirks make parity with Obsidian poor: write our own inline parser (port of `@lezer/markdown` inline logic, MIT) and drop pulldown for inline; the segmenter and storage layers stay the same. Option "fork tree-sitter-md" and option "comrak/markdown-rs whole-document" are rejected: the former for the C scanner/Node build cost and "correctness not a goal" statement; the latter for non-incremental whole-document AST rebuilds and (comrak) 3-4x lower speed.

### Update pipeline (per keystroke)

```
edit (byte range, new text) on rope
 1. shift: segments after the edit get offset += delta (Vec<Segment> of ~2-5k entries: microseconds)
 2. dirty window: segment(s) touching the edit, plus previous and next segment (blank-line / marker changes can merge/split)
 3. rescan lines of the window with the carried entry state of the first dirty segment -> new segments
 4. if the final new segment's exit state == old exit state at the same (shifted) boundary: stop
    else continue rescanning into following segments until states reconverge
    (typing an opening ``` or $$ or %% can legitimately swallow to EOF; line scan is cheap)
 5. mark the new segments' inline data dirty; drop their caches
 6. update global tables incrementally: link reference defs, footnote labels, heading list (outline/fold), wikilink targets (for index/backlinks, can be deferred to idle)
paint (visible lines +/- ~1 screen)
 7. for each visible segment lacking fresh inline data: Obsidian scan -> mask -> pulldown -> spans, cached by segment version
 8. off-screen segments keep only the block skeleton until scrolled to, or are filled on an idle task
```

Cursor-line reveal: nodes keep marker ranges; the layer hides markers unless the selection intersects the node's outer range.

### Risks

- Segmenter correctness (largest): mitigate with property tests - random edits on corpus notes must give a segment/node structure identical to a full parse; plus differential tests against lezer output (golden JSON exported from the Electron app) for the Obsidian features.
- Obsidian parity versus CommonMark parity: Obsidian uses lezer-based CM6; pulldown differs in some corners (HTML blocks, setext, tight/loose lists). Decide per case; the fallback above gives exact parity.
- Mask-and-parse hackiness; pulldown API churn (0.13 introduced wikilinks/math/GFM options recently; pin the version).
- A single huge segment (a 20k-word note without blank lines, one giant list, or a giant `%%`/code block) defeats segment granularity; set a segment size cap and an inline-parse time budget with fallback to unstyled text for oversize paragraphs.
- Pathological inline inputs (pulldown has not been fuzzed for us; markdown-rs's README documents this class of problem for itself).
- Measurements are third-party; verify.

### Licences

pulldown-cmark MIT; markdown-rs MIT; tree-sitter 0.26.13 MIT; tree-sitter-md 0.5.3 MIT; comrak BSD-2-Clause; gpui-component 0.7.3 Apache-2.0; `@lezer/markdown` MIT. Zed's `crates/markdown` is GPL-3.0-or-later, which Notolibra's licence now allows reusing with attribution. All candidate crates are GPL-compatible (include their notices in THIRD_PARTY_NOTICES.md).

### Decision gates (first spike, small)

1. Time pulldown-cmark full reparse of a 30k-word note on M3 Max with options on (target: < 2 ms) and a per-segment reparse (target: < 0.2 ms).
2. Verify pulldown behaviours listed as unverified (embeds, wikilinks in tables, `[[#^id]]`).
3. Build segmenter plus equivalence fuzz harness before any Obsidian layer; if it cannot be made sound in a few days, switch to the lezer-port fallback.
4. Optional: benchmark tree-sitter-md edit-reparse on the same note for a data-backed rejection (compare `MarkdownParser::parse` with `old_tree` on a 30k-word note, one-character insert near the top).
