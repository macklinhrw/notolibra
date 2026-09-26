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

## References

Behavior/API reference: [Mermaid usage](https://mermaid.js.org/config/usage.html) and [configuration](https://mermaid.js.org/config/schema-docs/config.html), consulted September 23, 2026. Runtime pinned to Mermaid 11.17.2 (MIT); DOMPurify 3.4.15 (Apache-2.0 option). Dependency license texts are retained in THIRD_PARTY_NOTICES.md. The integration is original repository code.
