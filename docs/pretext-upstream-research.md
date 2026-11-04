# Pretext upstream research

Researched September 25, 2026. Source pinned to [`48980bb39c87d7886ddf21a759911f6a5004564f`](https://github.com/chenglou/pretext/tree/48980bb39c87d7886ddf21a759911f6a5004564f), downloaded to a temporary checkout for inspection. This section is upstream research, not an adoption decision or an application benchmark. Application requirements remain in [product-design.md](product-design.md).


## Recommendation for this app

**Promising for bounded, cached text-size prediction; not a drop-in cure for EPUB reflow or a replacement for CodeMirror.** Keep the current readers/editors. A small read-only, plain-prose sizing experiment is justified if profiling finds meaningful hidden measurement cost. No runtime dependency, renderer switch or product behavior change is approved or implemented by this investigation.

## What it provides

Pretext is a text measurement and line-breaking library. It can predict line counts and heights or return line ranges for a caller to paint. It is not an EPUB engine, Markdown editor, HTML/CSS layout engine, or rendering replacement by itself. Its two stages are materially different:

- `prepare(text, font, options)` analyzes text and measures segments with Canvas; the returned handle caches that work.
- `layout(prepared, width, lineHeight)` computes line count and height from prepared widths. Width-only changes can reuse preparation. This avoids asking a DOM element for its height on every resize, but does not paint the text or remove the browser's eventual painting work.

The alternative segmented APIs return line text or segment/grapheme cursors; a caller can vary available width line by line. The caller owns placement, rendering, line height, and block geometry. [Core implementation](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/src/layout.ts#L663-L876).

The current advertised plain-text subset is normal or preserved whitespace, normal or keep-all word breaking, break-word overflow, automatic line breaking, pixel letter spacing, and default eight-space tabs. Soft hyphens must already be present; it does not choose linguistic hyphenation points. Empty text reports zero lines, which differs from an empty native block. [API and caveats](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/README.md).

`@chenglou/pretext/rich-inline` supports a **flat array** of styled text items, each with a Canvas font and optional letter spacing, atomic wrapping, and extra horizontal width. Its result retains item ownership and fragment ranges, including which item owns a collapsed space. It supports normal whitespace only. There is no general nested CSS box model, mixed inline vertical alignment, image decoding/sizing, table layout, or automatic rich-block height in this interface. These must be supplied or measured elsewhere. [Rich-inline types and implementation](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/src/rich-inline.ts).

The Markdown chat demo illustrates the integration cost: application code parses Markdown, maps runs to styles, computes block padding/indentation/heights, and paints lines. Fenced code, tables, and HTML are handled as pre-wrapped text there; that does not demonstrate arbitrary rendered Markdown tables or HTML compatibility. Images without known dimensions, embeds, and math still need mounted measurement. [Demo model](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/demos/markdown-chat.model.ts), [demo integration notes](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/demos/markdown-chat.md).

## Fonts, CSS, languages, and workers

For native DOM text and predictions to agree, the same effective fonts, font sizes, spacing, line height, width and inline padding must reach both systems. Upstream's own chat once measured links at one weight and painted another. Web-font completion requires clearing caches and preparing affected text again; existing handles retain previous measurements. This is an invalidation obligation, not a benefit obtained by installing the package. [Demo typography and late-font discussion](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/demos/markdown-chat.md).

Separate CSS optical sizing, feature settings and variation settings are unsupported, except variation expressible through the Canvas font shorthand. Nondefault kerning or word spacing can disagree. Upstream recommends named fonts covering the text, pixel sizes, and explicit page language; macOS system font aliases and some fallback fonts can differ between Canvas and DOM. Per-element language is not modeled by simply reading the root language. Browser-specific line-breaking and font behavior remains tracked as known gaps, including Safari 26 versus 27 and unusual mixed-direction cases. [README caveats](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/README.md#caveats), [platform evidence](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/PLATFORM_BUGS.md), [engine follow-ups](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/ENGINE_FOLLOWUPS.md).

Worker support has two distinct cases:

1. **Prepare on the document thread, then lay out in a worker:** opaque prepared data survives `structuredClone()`/`postMessage()`, according to upstream's follow-up notes. It does not survive a naive JSON round trip. The arithmetic can therefore be moved, subject to transfer/clone cost, cache lifetime, and keeping typography consistent. This is source-supported feasibility, not a measured app integration.
2. **Prepare in a worker too:** measurement uses `OffscreenCanvas` when available, otherwise DOM Canvas. Without either, it throws. However, `getDocumentLanguage()` returns null in a worker, and the emoji correction conditionally creates a hidden DOM span and reads its rectangle. A worker cannot take that correction path. Upstream explicitly calls worker layout inexact today. Font availability also has to match the rendering document; this research did not establish parity for document-loaded EPUB fonts in workers.

[Canvas creation and root-language handling](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/src/measurement.ts#L222-L248), [conditional DOM emoji probe](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/src/measurement.ts#L354-L384), [serialization decision](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/ENGINE_FOLLOWUPS.md#decisions), [worker limitation](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/demos/markdown-chat.md#not-covered).

Thus “no DOM measurement” accurately describes the prepared layout hot path, but is too broad as a description of every preparation path at this revision.

## Selection, editing, and bidirectional text

Pretext's cursors identify prepared segments and graphemes, not source-string offsets. Whitespace normalization makes source mapping an explicit unresolved editor concern; upstream also leaves caret positions and bidi selection/copy behavior open. It does not supply editable document state, IME handling, hit-testing, selection persistence, or native accessibility behavior. [Editor-related follow-ups](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/ENGINE_FOLLOWUPS.md#decisions), [public API types](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/src/layout.ts).

The pinned checkout removed the earlier approximate bidi-level output. It does not expose visual ordering. Upstream recommends one DOM paragraph with direction set for mixed bidi; painting each line separately can reorder numbers, punctuation, or cross-line bidi controls differently. Segment widths are not sufficient for positioning individual Arabic characters. [Unreleased bidi change](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/CHANGELOG.md#removed), [README bidi notes](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/README.md#api-glossary).

Keeping native paragraph DOM can preserve its native text behavior, but requires browser wrapping to agree with predicted heights. Painting/virtualizing individual lines adds responsibilities: upstream's chat has no verified screen-reader support or selection/find/keyboard behavior across unmounted rows, and wraps links as separate anchors per fragment. Its demos demonstrate layout techniques, not completion of those interaction requirements. [Chat painting and omissions](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/demos/markdown-chat.md).

## Performance evidence and its limits

The checked-in benchmark is substantive, reproducible source evidence of a fast prepared-measurement path. It is **not evidence that complete document rendering, editing, or EPUB pagination becomes the same multiple faster**.

The primary benchmark uses 500 logical texts repeated from a shared corpus, two warmups and ten measured iterations. Prepared layout repeats 200 batches and cycles five widths, reporting normalized median throughput; DOM paths perform real width changes, read rectangles, then reset width and force layout again inside the timed function. It includes both batched DOM writes/reads and the much worse interleaved pattern. Thus the denominator is neither a whole paint nor necessarily a single optimized application reflow, and the hottest number excludes preparation. [Benchmark source](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/benchmark.ts#L774-L863).

| Upstream recorded 500-text batch | Chrome | Safari |
| --- | ---: | ---: |
| Cold preparation | 2.80 ms | 3.00 ms |
| Prepared layout, normalized | 0.0215 ms | 0.0225 ms |
| Batched DOM resize/reset/read | 2.20 ms | 22.00 ms |
| Interleaved DOM resize/reset/read | 27.65 ms | 65.00 ms |

These are upstream's saved medians, not measurements on this application or independent verification. Browser/environment details are embedded in each report; results depend on corpus, font, runtime and machine. The benchmark also contains richer runs, long-text workloads and preparation-shape measurements; its simplest row should not stand in for all content. [Chrome report](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/benchmarks/chrome.json), [Safari report](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/benchmarks/safari.json), [shape workloads](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/benchmark-shapes.ts).

The demo's broader self-reported measurement is useful precisely because it exposes preparation and scale: on an M5 Max with installed Chrome 153, 10,000 messages took 0.65–0.74 seconds to first message, 48 MB heap, and 7.9–13.1 ms worst resize tasks; 100,000 took 4.9–5.4 seconds, 402 MB, and 54.9–55.2 ms. These are main-thread task timings from a particular demo before a stated painting change, not input latency guarantees or a benchmark of this app. [Demo measurement conditions](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/pages/demos/markdown-chat.md#what-it-costs).

Correctness evidence is also bounded. Saved Chrome/Firefox/Safari sweeps report 7,680/7,680 matches each, but identify source revision `83621eaa9f018e2739f79578d0f14a973a02762d`, not the researched HEAD. The larger harness has explicit accepted failures and history-dependent cases; its pass condition checks line count and visible-character boundaries, not every painted glyph, soft-hyphen appearance, source selection, or full CSS. Its honest gap ledger is stronger evidence than a blanket claim of exactness. [Saved accuracy report](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/accuracy/chrome.json), [harness contract](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/harness/README.md), [accepted failures](https://github.com/chenglou/pretext/tree/48980bb39c87d7886ddf21a759911f6a5004564f/harness/accepted).

## Version and licensing boundary

The checkout manifest declares `@chenglou/pretext` version **0.0.9**, ESM entry points for core and rich-inline, and no runtime dependencies. The changelog dates 0.0.9 to September 7, 2026, but has extensive **Unreleased** changes above it. This report describes the pinned source, not an assurance that `npm install @chenglou/pretext@0.0.9` contains the same APIs, correctness fixes, or performance. [Manifest](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/package.json), [changelog](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/CHANGELOG.md).

The root package is declared **MIT**, with the copyright/permission notice preservation requirement. No application dependency or source was imported here. This research is not a separate provenance/license audit of all incorporated data: the current engine explicitly describes ports of browser line breakers and generated browser/ICU tables. If adopting this unreleased revision, inspect those origins and distribution notices as part of normal dependency review, rather than treating the root manifest as an audit of third-party material. [License](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/LICENSE), [Blink/WebKit port provenance](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/src/line-breaks.ts#L1-L34), [Gecko port provenance](https://github.com/chenglou/pretext/blob/48980bb39c87d7886ddf21a759911f6a5004564f/src/gecko-line-breaks.ts#L1-L23).

## Our current rendering paths

These are source observations and engineering inferences, separate from upstream claims:

| Surface | Current work | Fit for Pretext |
| --- | --- | --- |
| EPUB | Foliate changes CSS columns, sizes media, reads chapter/DOM ranges, and restores the reading anchor. | Not a drop-in substitution. Predicted paragraph heights would not stop the existing full chapter DOM from reflowing. Avoiding that requires a different block/page rendering strategy plus CSS, source/CFI and interaction compatibility. |
| Live Markdown editor | CodeMirror owns wrapped lines, viewport geometry, cursor/selection and editable document state. | Do not replace its layout based on this research. This is an editor integration, not a helper-library installation. |
| Offscreen tables/callouts | `BlockLayout` batches real rendered markup into a hidden container, reads sizes and caches them until content/width/typography changes. | The most direct measurement seam, but these rich blocks include geometry Pretext does not compute. Only a deliberately restricted prose subset could bypass DOM measurement; keep fallback. |
| Search results | 88px fixed rows, at most 18 mounted results. | Little reason to introduce variable-height measurement here for performance alone. |
| Graph labels | Canvas measures short labels and paints text. | Caching existing single-line widths is the simpler first experiment. Pretext would become more relevant if multiline wrapped labels are a product requirement. |
| Future long read-only feeds | Not an adopted implementation in this task. | Strongest conceptual fit: predict offscreen plain-text heights, mount native paragraphs near the viewport, and preserve browser text behavior. |

Local sources: [EPUB paginator](../archive/electron/src/epub/vendor/paginator.js) (`columnize`, `expand`, `render`), [reader resize scheduling](../archive/electron/src/epub/resize.ts), [Markdown editor](../archive/electron/src/components/MarkdownEditor.tsx), [rich-block measurement](../archive/electron/src/editor/block-layout.ts), [fixed search rows](../archive/electron/src/search/SearchView.tsx), [graph labels](../archive/electron/src/graph/canvas.ts).

The prior EPUB diagnosis already established repeated chapter repagination as the resize problem. The 0.2.171 fix reduced the recorded synthetic workload from 32 passes / 2,608ms total to one 62ms pass after settling, with responsive divider movement. Those are **historical, different-workload measurements**, not results of this Pretext experiment. Pretext cannot be said to remove the remaining 62ms merely because its measurement benchmark is faster. See [resize evidence](epub-reader.md#resize-performance-02171).

Likewise, prior typing bottlenecks involved parsing, derived indexing and reconfiguration. Pretext does not address those. See [input performance](input-performance.md). Editor typography uses a named Inter font, but other UI uses system aliases; font fallback, per-element styling and font-ready invalidation would still need attention.

## Local isolated measurement experiment

Ran in the project's Electron 44.4.3 / Chromium 152 runtime on September 25, 2026, without opening the real app or user vault. Temporary source was bundled for the experiment only. The retained report pins its upstream revision.

- 500 synthetic English paragraphs, 139,392 characters; repeated prose with distinct passage numbers (shared vocabulary, not a diverse book corpus).
- 19px Georgia, 31.35px line height, normal whitespace and break-word overflow.
- 32 widths from 320 to 692 CSS pixels. Both paths warmed once before resize timings; preparation measured separately.
- Browser baseline batches the width write before all rectangle reads; it intentionally avoids an unfair read/write-per-paragraph layout-thrashing baseline.
- DOM is hidden and measurements exclude paint. Pretext predicts heights only. There is no CSS column pagination, CFI restoration, image layout, selection handling, mixed inline styles, or real EPUB test in this experiment.

| Operation | Recorded timing |
| --- | ---: |
| Initial Pretext preparation, all 500 paragraphs | 20.6ms |
| Cached Pretext measurement per width, median / p95 | 0.10 / 0.20ms |
| Batched DOM reflow + measurement per width, median / p95 | 1.90 / 2.90ms |
| Cached Pretext total over 32 widths | 2.3ms |
| Batched DOM total over 32 widths | 65.8ms |

All 16,000 height comparisons agreed within 1px; maximum difference was 0.022px. This verifies this simple fixture only. Initial preparation is itself long enough to miss a frame; bulk preparation must be budgeted, cached and invalidated deliberately. Warm sub-millisecond results have timer-resolution noise and must not become a claimed whole-app speed multiplier.

Reproduce with an independently fetched checkout at the recorded revision:

```sh
node archive/electron/scripts/research/pretext-measurement.mjs /path/to/pretext-checkout /tmp/pretext-results.json
```

[Retained results](research/pretext/measurement.json), [isolated harness](../archive/electron/scripts/research/pretext-measurement.mjs). The harness requires existing project dependencies, bundles source into a temporary directory, uses a hidden window and temporary user data, and cleans up afterward.

## Bounded next step

A future prototype should target one read-only prose measurement seam, keeping native paragraph DOM for visible text and a browser-measured fallback for unsupported content. Compare cached predictions against actual geometry at multiple widths before allowing predictions to control scroll positions. Measure cold preparation, warm resize work, memory, p95/max input-to-frame delay and anchor stability, rather than only the library call duration. Cover Inter/Georgia, loaded and fallback fonts, theme/text-size changes, CJK, Arabic/mixed direction, emoji, long unbroken text and inline emphasis/links. Confirm selection, copy, find and accessibility across any virtualization boundary.

For EPUB specifically, profile the remaining settled-size pagination pass first. A custom simplified reading mode using Pretext could be an exploratory project, but supporting publisher layout, tables, images, vertical text, hyphenation and stable CFI mapping makes it a substantial separate renderer. Keep current drag-time resize stabilization regardless; it prevents redundant work independently of the measurement engine.
