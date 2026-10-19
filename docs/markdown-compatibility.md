# Markdown and PDF++ compatibility

Implemented in 0.2.114, September 24, 2026. This records the four requested rendering additions; ordinary Markdown/PDF files remain authoritative and unchanged by viewing.

## Syntax

- `==highlighted text==` renders with a subtle gold background, including nested emphasis and links. Escapes, inline code, and fenced code remain literal. Live preview reveals delimiters for editing.
- Bare `https://example.com/path` and `http://example.com` render as links. GFM parsing determines boundaries/trailing punctuation. Click opens externally; Alt-click in live preview edits the address.
- `Paragraph text ^example`, `[[#^example|label]]`, and `![[#^example]]` identify, navigate to, and embed a same-note block. List-item IDs include their children. A standalone `^example` paragraph after a list, quote/callout, table, or fenced block identifies that preceding structure. IDs use letters, digits, and dashes. The current draft supplies embedded content without a file read. ID markers stay in Markdown but are hidden outside editing. Nested embeds in block previews are source links, avoiding recursive expansion; this increment does not implement cross-note transclusion.
- `![[paper.pdf#page=4&rect=308,397,535,558|p.4]]` renders the rectangular PDF region. `rect` is bottom-left X/Y and upper-right X/Y in PDF user units; PDF viewport conversion accounts for page rotation/crop boxes. `&width=300` or a numeric pipe label controls display width. Without a rectangle, a PDF embed previews the requested page. Click the crop to open the PDF at its page/region. Dark conversion includes raster content. Invalid/missing/ambiguous targets show an inline error rather than creating files or choosing arbitrarily.

## Performance and safety

PDF.js is imported only when a nearby PDF embed needs rendering. An intersection observer defers offscreen crops. A shared serialized render queue avoids concurrent page rendering spikes. Cache duplicate crops, retain at most two reusable documents, cap each canvas at two million pixels and rendered-image cache at 64 entries/24 MiB of encoded strings, and dispose idle documents after 20 seconds. Use asynchronous PNG encoding and release page/canvas resources after rendering. Displayed image URLs remain valid after cache eviction. Vault changes invalidate caches. No PDF scripting or external rendering service is enabled.

Same-note block lookup reuses the editor's incremental Markdown tree and caches its block index by tree identity. Unchanged embed content preserves widgets across updates. Ordinary reading content without `==` or `^` skips the compatibility transform. Source positions remain original for navigation and editing.

## References

Behavior follows [PDF++ rectangular selections](https://ryotaushio.github.io/obsidian-pdf-plus/embedding-rectangular-selections.html) and [Obsidian internal links and block references](https://obsidian.md/help/links). No upstream implementation was copied.

## Validation

- `npm run test:markdown-compatibility`: native Electron, disposable vault; live/read highlights and URLs, paragraph/list/quote block embeds, missing-block fallback, live edits and undo, exact four-color PDF crop pixels/dimensions, dark styling, cache reuse between views, PDF page navigation, unchanged source bytes.
- `tests/markdown-compatibility.test.ts`: parser escaping/code/nesting, URL boundaries, block identities/anchors, relative/rooted/ancestor/ambiguous PDF resolution.
- `npm run test:media`: existing image/audio/video/source and external-refresh regressions.

Verified in the packaged macOS app. The existing input-latency workload (10,000 files, 15,605-word note, 444 keystrokes) measured 17.3 ms p95 and 26.5 ms maximum input-to-frame latency, with no long tasks. All 303 unit tests passed across the full run and a rerun of the 40 watcher/settings tests outside the sandbox (the initial sandbox run hit filesystem watch errors). These finite checks do not promise zero delay for arbitrary PDFs/hardware.

## Typing stability correction (0.2.115)

The reported jump reproduced with a paragraph followed by a same-note block embed and PDF crop. Typing above them changed each widget's source offset, causing CodeMirror to destroy and recreate previews unnecessarily. The native regression recorded two original host removals, 55 loading frames, and block height falling from 100 pixels to zero. `MediaWidget.updateDOM` now retains unchanged previews and updates the mutable edit-action source position. The same workload records zero removals, zero loading frames, and a constant 100-pixel height. `npm run test:embed-stability` covers typing, autosave, undo/redo, and editing the moved embed syntax; actual content or attachment changes continue to refresh.

## Context-menu scroll correction (0.2.116)

Right-clicking a block embed in a long note, then clicking the blank note margin, reproduced a scroll change from 1947.5 pixels to zero. Opening the menu alone did not move the viewport. The shared menu's cleanup restored the previously focused editor using ordinary DOM focus, which revealed the offscreen caret. Focus entry/restoration now uses `preventScroll`; the first enabled action receives menu focus. The same regression preserves 1947.5 pixels through click-away and Escape and verifies unchanged Markdown. Run `npm run test:embed-menu-scroll` and `npm run test:menus`.

## Overlapping formatting (0.2.118)

The user's existing note contained `**==coherence** is important, **relevance** is very important==`. A nested-delimiter parse cannot represent those crossed bold/highlight boundaries, so the highlight was dropped. Highlight ranges now pair independently inside each text block and are shared by live and reading rendering. Bold remains parsed normally, escaped/code/URL markers remain literal, and highlights cannot join separate paragraphs or list items. Cached ranges reuse the incremental syntax tree. The exact nested-bullet source is covered by unit tests and the native compatibility script; no vault content was rewritten.

## Resizing embeds (0.2.191)

Right-click an image, drawing, PDF region or video embed in live preview and choose **Resize**. The handles on the right edge, bottom edge and corner all keep the aspect ratio. Arrow keys step the width (Shift for 50px), and Enter or Escape finishes. Each finished drag, or pause after arrow keys, rewrites only the size: `![[file|W]]`, `![[file|alias|W]]` or `![alt|W](url)`, with `WxH` kept proportional when the embed already had a height. **Reset size** removes it. The rendered element is updated in place (`MediaWidget.updateDOM` applies size-only changes through `src/media/sizing.ts`), so nothing reloads or flashes. Sizes are clamped to the line's width and the embed's maximum height. Validate with `npm run test:embed-resize`.

## Code block highlighting (October 2, 2026)

Fenced code is coloured by the language its info string names (```` ```python ````, ```` ```ts title="a.ts" ````, ```` ```{.rust} ````), in the editor's live preview and source mode, in Reading view and in chat replies. Languages come from CodeMirror's catalog (`@codemirror/language-data`) and load the first time a block needs one; until then, and for unknown languages or blocks over 200,000 characters, the code stays plain. Colours are the theme's syntax variables (`--syntax-keyword`, `--syntax-string`, `--syntax-function`, `--syntax-number`, `--syntax-name`, `--syntax-operator`, `--syntax-comment`), applied as `tok-*` classes (`src/lib/code-highlight.ts`).

- Each block is parsed separately rather than nested into the note's Markdown tree. A ```` ```markdown ```` example therefore never adds headings to the Outline or links and tags to the vault's indexes.
- Code inside quotes and callouts stays plain, because each of its lines starts with `>`.
- Typing doesn't wait for highlighting: colours move with the text as you type, and the edited block is coloured again 150 ms after typing pauses. Re-parsing the block on every keystroke made typing in code blocks lag (fixed October 2, 2026).
- Mermaid blocks still render as diagrams when diagram rendering is on.

Validation: `npx vitest run tests/code-highlight.test.ts` (language names, tokens after loading, caching) and `npm run test:terminal`, which checks that a Python block's keyword and comment are coloured in the editor.

## Typing under a table (October 3, 2026)

In Markdown, a line directly under a table is another row of it. Live preview draws the table as a widget, so the blank line separating it from what follows looked like free space: typing there turned that line into a table row. In Macklin's Coding Practice Log, typing above a code block put "1" into the table above.

In live preview, typing on the blank line right after a table now keeps that line blank and starts the text on the next line, as a new paragraph (`src/editor/table-boundary.ts`). Text that begins with `|` still adds a row. Source mode shows the Markdown as it is and is unchanged.

Validation: `npx vitest run tests/table-boundary.test.ts` (between a table and a code block, at the end of a note, rows that start with `|`, other lines untouched) and `npm run test:table-boundary` (in the hidden app, the saved file and the table).
