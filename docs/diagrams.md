# Mermaid diagrams

Version 0.2.71, September 23, 2026.

Use a fenced Markdown block with `mermaid` as its language:

````markdown
```mermaid
flowchart LR
  Idea --> Draft --> Review
```
````

Write and Read render diagrams locally. In Write, **Edit diagram** reveals the source; moving the caret out or leaving the editor restores its preview. Standard Mermaid flowcharts, sequence diagrams, and the bundled engine's other diagram types are available. Callouts share the renderer; use **Edit callout** to edit a diagram inside one. **Diagram source** exposes a selectable source copy without changing the note. Source mode stays literal.

**Settings → Editor → Render Mermaid diagrams** persists per vault. Turning it off shows fenced code, including inside callouts. Incomplete fences in Write remain editable code. Syntax errors show their definition with a message. Previewing never rewrites Markdown.

## Rendering and limits

- Dynamic engine import only after a diagram approaches the viewport (600 px margin). Diagram types are separate build chunks; there is no CDN dependency.
- Shared renderer deduplicates concurrent requests, serializes Mermaid's mutable engine, and yields to idle scheduling before each uncached layout. Completed SVG images are cached in a bounded LRU (64 entries / 4 million characters, including failures).
- SVGs are sanitized and displayed as isolated SVG images; no interactive bindings, embedded HTML, external images, or click callbacks. Mermaid strict mode remains enabled. Document-supplied initialization/frontmatter configuration is rejected.
- Definitions are limited to 20,000 characters and 300 edges. Mermaid layout still runs on the renderer thread; unusually complex uncached diagrams can take longer than ordinary diagrams. This is not a guarantee of zero latency.
- Write previews retain their DOM when preceding document offsets change. Resize observation updates editor geometry after an async diagram loads. Folded/hidden branches do not create diagram widgets.

## Validation

`npm run test:diagrams` opens an isolated temporary vault and checks flowchart/sequence/callout rendering, invalid source, source editing/autosave, stable image DOM while typing, settings persistence, and offline rendering. `tests/diagrams.test.ts` checks fence recognition, cache eviction, deduplication, serialization, limits, and settings validation. Existing user notes are never test fixtures.

## Native app

October 28, 2026, after Macklin asked to "support mermaid rendering" in the native editor (a Mermaid flowchart in a References note showed as code).

- **Engine:** [Merman](https://github.com/Latias94/merman) 0.9.2 (MIT OR Apache-2.0), a headless Rust implementation of Mermaid 12.1.0, the backend Zed uses. `crates/diagrams` renders a definition to Merman's resvg-safe SVG (HTML labels become SVG text) with strict parsing, in the note's colours (Mermaid's `base` theme with `themeVariables` from the theme: background, text, code background for fills, muted for borders and lines, the link colour for notes). Author `classDef`/`style` colours still win. ELK layouts and math labels are left out for their licences, so `layout: elk` falls back to the default layout.
- **Editor** (`crates/app/src/editor/diagram.rs`): in Live preview and Reading view, a closed fenced `mermaid` block outside quotes and callouts becomes its diagram, centred at its own size (narrowed to the column, never enlarged), 12px above and below. The caret or a selection in the block reveals its source, as with `$$` math; a click on the diagram puts the caret on the definition's first line. Source mode stays literal.
- **Off the UI thread:** each diagram is drawn and rasterized (gpui's SVG renderer, at twice its size) on a background thread the first time it's needed; the fence stays code until then, and the editor redraws when it's ready. Diagrams are cached per editor by definition and palette, so typing elsewhere, revealing and hiding a diagram, or scrolling never draws it again; a theme change draws it in the new colours. A full refresh drops cached diagrams the note no longer uses beyond 32.
- **Limits:** 20,000 characters and 300 links (`--`, `==`, `-.`, `~~~`), as in the Electron app. A definition that fails to parse, or is over a limit, stays code (the reason is logged at debug level).
- **Not yet:** diagrams inside callouts, chat replies, the error message shown under the code, the Render Mermaid diagrams setting, and Diagram source.
- **Tests:** `cargo test -p diagrams` (flowchart with HTML labels and `classDef`, sequence, errors, limits). Off-screen: `NOTOLIBRA_CAPTURE=<png> NOTOLIBRA_EDITOR_TEST=1 NOTOLIBRA_EDITOR_VIEW=1 NOTOLIBRA_VAULT=<scratch> NOTOLIBRA_EDITOR_FILE=<scratch>/Compare.md`.

## References

Behavior/API reference: [Mermaid usage](https://mermaid.js.org/config/usage.html) and [configuration](https://mermaid.js.org/config/schema-docs/config.html), consulted September 23, 2026. Runtime pinned to Mermaid 11.17.2 (MIT); DOMPurify 3.4.15 (Apache-2.0 option). Dependency license texts are retained in THIRD_PARTY_NOTICES.md. The integration is original repository code.
