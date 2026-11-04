# PDF reading and source-linked capture

Confirmed September 24, 2026; shipped in 0.2.100.

PDFs in the active vault appear in Files and open in the same tab, split, hide/show, maximize and persistence system as notes. Markdown links, wiki links, and vault-local `file:` URLs resolve to the PDF pane, retaining fragments. Other native files and PDFs outside the active vault keep the existing external-opening behavior.

The toolbar provides previous/next page, a page field, fit width/page and percentage zoom, rotation, and search (Cmd/Ctrl+F when focused in the PDF). Page, zoom and rotation are per-pane. PDFs open in dark mode, including embedded images and scanned pages. The moon button toggles original colors; the choice is remembered per pane, including across app restarts. Dark mode changes the display only and may change photograph/chart colors; switch it off when inspecting original colors. Source links support `#page=N&selection=startItem,startOffset,endItem,endOffset`, matching Obsidian/PDF++ selection links. A valid selection is highlighted when followed, including a passage below the initial viewport. Invalid/outdated selections still open their page.

In Vim mode (November 3, 2026) the reader takes zathura's keys: `j` `k` `h` `l`, `J` `K` pages, `gg` `G`, `/`, zoom, `s` and `a` fit, and `Space e` for highlight, dark pages, two pages, the sidebar and rotation; since the same day's second pass also *N*`G` for page N, `f` link hints, ⇥ the outline, and `v` visual selection over the text layer with `y` to copy; ⌥⌘G opens Go to page in both modes ([keymaps.md → Readers](keymaps.md#readers)).

Select text, then use **Copy quote** or the selection context menu. Paste into a Markdown note to get a blockquote and source link. **Copy link** copies the selection link, or the current page link when nothing is selected. Selections spanning pages produce one quote/link pair per page. These highlights are navigation overlays, not annotations written into the PDF; copies live in ordinary Markdown. Textless scans can be read but require OCR elsewhere before text selection/search is available.

## Architecture and performance

- PDF.js `pdfjs-dist` **6.3.289**, build **1c8020a7d**, Apache-2.0. Core, viewer, worker and styles are loaded on first PDF use. Fonts, CMaps, image resources and Wasm decoders are bundled locally. No CDN or document upload.
- `src/pdf/engine.ts` owns PDF.js viewer/find/link services and teardown. The viewer renders visible/nearby pages and maintains its bounded page cache; each canvas is capped at 4,194,304 pixels. Search uses PDF.js worker text extraction. We do not rasterize the entire document in advance.
- Dark mode applies a CSS color filter to the existing page canvas wrapper, including detailed canvases and raster images. Toggling does not reload bytes, restart the worker, or rerender pages. Text-selection and search/source highlights remain separate, with dark-mode overlay colors.
- `src/pdf/selection.ts` maps DOM selections to PDF.js text-item indices, including nested search highlights, and creates source highlight overlays. `links.ts` owns the portable Markdown format and fragment validation.
- The host scans only PDF file metadata. A typed `vault:pdf` request reads one active-vault PDF, with the existing path/symlink boundary, an open-file size check, and active-vault checks before/after reading. PDFs never become Markdown drafts or search-index bodies. Reading does not hold the write semaphore or block autosave.
- Local files currently load as a single bounded byte buffer (maximum 128 MiB); range streaming is not implemented. PDF scripting, form editing, encrypted-document unlocking, PDF annotation writing, OCR, embedded-file extraction, thumbnails and inline PDF embeds are outside this increment.
- PDF file additions, changes and removals refresh Files through the existing watcher. A modified open PDF reloads while retaining page/zoom state. Closing/replacing panes aborts loading, page rendering and text-layer listeners, and destroys the worker.
- Clipboard writes use a bounded typed host command, rather than granting blanket renderer clipboard permissions. Links inside PDFs use the existing allowed-protocol host opener.

The host/preload/service division follows this repository's existing Electron/Effect boundary, previously grounded in T3 Code revision `371b52d9dad76876f84609a4cd0f80eaa757b69c` (see `version-0.1.md`). PDF++ is a behavior reference only; no plugin source was imported.

## References

- [PDF.js examples](https://mozilla.github.io/pdf.js/examples/) and installed component/type sources at the pinned revision.
- [PDF++ source-link highlighting](https://ryotaushio.github.io/obsidian-pdf-plus/backlink-highlighting-basics.html): the page/selection tuple and return-to-passage behavior.
- [PDF++ copy formats](https://ryotaushio.github.io/obsidian-pdf-plus/link-copy-formats.html): selected text as a Markdown quote plus source link. Arbitrary JavaScript format templates are not executed.

## Validation

`npm run test:pdf` runs against an isolated temporary vault and deterministic three-page PDF: lazy loading, vault links and Files, navigation, zoom, search, selection/copy/paste, source highlighting, split state, reload persistence, invalid-file recovery and source-byte preservation. `tests/pdf.test.ts` covers fragments, multi-page quote formatting and filesystem boundaries. `tests/links.test.ts` covers PDF path resolution without changing Markdown/native link behavior.

Validated September 24, 2026: all 271 unit tests passed with native filesystem watching enabled (sandboxed watcher tests report EMFILE); PDF workflow passed in both development-built and packaged 0.2.100 Electron apps, including exact highlight alignment. Existing tab/link desktop regression also passed after updating stale view-menu/folder-expansion assumptions and allowing one pixel of fractional display geometry. Packaged output: `release/mac-arm64/Second Brain.app`.

Dark mode validation (0.2.101): desktop regression samples actual page and embedded-image pixels in both modes, verifies canvas reuse, independent split preferences and reload persistence, and retains search/quote/source-link and unchanged-file checks. Visually checked dark/original pages and source highlights.

## Obsidian/PDF++ toolbar controls (0.2.102)

Reference: installed PDF++ 0.40.31 settings in the user's vault, inspected September 24, 2026; official PDF++ documentation linked above. Behavior was independently implemented; no plugin source was copied. This increment matches the screenshot's reading/capture controls, rather than claiming every PDF++ command or plugin integration.

- Toggle the internal sidebar between lazy page thumbnails, the document outline, and linked annotations. Outline destinations navigate within the PDF. Linked annotations open the source note at its reference.
- Editable zoom percentage (10–500%), zoom in/out, fit width/page, previous/next and first/last page, vertical/horizontal/wrapped/page scrolling, and odd/even/no spreads. Page Up/Down work when the PDF region has focus. View state remains per-pane.
- No-color plus Yellow, Red, Note (blue), and Important (purple) palette, matching the user's installed settings. Choosing a color with a selection copies its source with a portable `color` parameter. Note links produce persistent colored overlays, including after reopening the PDF.
- Copy options offer same-line quotes, blockquotes, links, callouts and quotes in callouts; link labels can use title/page, page, selected text, or no alias. Document page labels are used when available. Automatic copying on completed text selections defaults on, matching the installed plugin, and can be disabled. These preferences persist per pane. Arbitrary JavaScript copy templates are not evaluated.
- Rectangle selection converts screen coordinates through the current PDF viewport (zoom and rotation) to PDF++ `rect=x1,y1,x2,y2` source links. Following one highlights and reveals the area. These are source links; inline rectangular PDF embeds/image export are not included.
- The pen is **Annotate in note**, following the user's explicit choice to keep annotations in notes. It creates a unique note in the configured destination containing the passage/area source and space for a comment, then focuses editing there. This explicit capture content replaces the usual template body for that annotation note. Comments and colors live in Markdown; original PDF bytes are unchanged.

Validation extends `npm run test:pdf` through outline navigation, custom zoom, scroll/spread controls, palette copy, creation of an annotation note, persistent backlink highlights, linked-annotation sidebar, rectangular capture, copy-format options, Escape cancellation and page changes clearing temporary areas while preserving note-backed highlights. Unit coverage checks colored/rectangle source formats, invalid parameters, custom zoom restoration and relative/rooted annotation references. The isolated fixture has real raster imagery and an outline.

Additional references: [colors](https://ryotaushio.github.io/obsidian-pdf-plus/backlink-highlighting-colors.html), [rectangular selections](https://ryotaushio.github.io/obsidian-pdf-plus/embedding-rectangular-selections.html), and [PDF editing](https://ryotaushio.github.io/obsidian-pdf-plus/editing-pdfs.html). Direct PDF modification, page rearrangement, custom script templates, OCR, vim/citation plugins, and embed rendering remain outside this toolbar increment.

Release verification (0.2.102): the production build and packaged macOS app pass the isolated PDF workflow above; all 21 focused PDF/link/pane unit tests pass. The finish review scored the stale-area/incorrect-label finding resolved (`ship` for that fix).

## Highlight alignment and bounded updates (0.2.109)

### Annotation browser (0.2.111)

Click a note-backed highlight or rectangular area to open its sources. Matching is
by page and selection/rectangle, independently of display color. Overlapping
painted regions return all matching sources. The sidebar shows note names, paths,
heading context and indexed excerpts, with independent **Page** and **Open source
note** actions. It can search and group by page/source, filter by reference type
or current page, and return to all annotations. It does not imply that every
indexed excerpt contains the complete quote or the note's full commentary.

Pointer-transparent overlays preserve drag selection; a delegated click tests
only the clicked page's existing mark coordinates. There are no per-highlight
listeners or hover/scroll scans. Search/grouping is memoized and page changes do
not re-sort the list unless the current-page filter is active. Rows stay bounded
to 50 initially, with explicit additional batches. New/removed references use the
existing cache and watcher; no additional vault reads are introduced.

The full-height sidebar divider supports drag, Left/Right (20px), Home/End,
Escape cancellation and double-click reset (300px). Only the final drag size is
persisted; pointer moves update the width once per animation frame. The width
is pane-local and clamped to 220–600px and available space. Below a 560px PDF
pane width, it overlays the reader; passage jumps dismiss that overlay.

`npm run test:pdf-annotations` exercises multi-source and overlapping highlights,
source context, search/group/filter/reset, area/passage/source navigation,
external removal, drag selection, mouse/keyboard/cancel resizing and restart
persistence at wide and narrow desktop widths. Fixtures are disposable and PDF
bytes are checked unchanged. Browser-model unit tests cover same-title source
notes, location identity across colors, filtering and location round trips.

Release validation: production build, 21 PDF/link/browser-model unit tests, the
existing PDF workflow, and the packaged annotation browser workflow passed.
The packaged 1,500-reference fixture opened a passage with 1,000 sources in
17.9ms to the next frame while rendering 50 source rows. Its worst recorded
animation-frame interval across zoom, rotation, source browsing and unrelated
note updates was 16.9ms, with no 50ms long tasks. The source-build stress pass
recorded a 34.1ms zoom interval and no long tasks. These are local fixture results,
not a guarantee for every document. Coordinate-based interaction tests wait for
PDF.js fit-width geometry to settle after sidebar changes before dragging.

### Alignment implementation

The app's global `border-box` reset reduced the PDF canvas dimensions by its
18px decorative border while the text layer retained the full PDF viewport.
The offset grew down/across the page. PDF pages now explicitly use `content-box`.
Selection overlays measure individual selected text nodes, avoiding duplicate
element/text rectangles and darker doubled lines. Verified on a disposable copy
of the reported 21-page paper and legacy PDF++ links; no personal files are
included in the regression fixture.

`highlights.ts` groups locations per page, deduplicates identical visual locations,
skips unchanged pages on annotation updates, and responds to rendering events
only for the affected page. Work is queued in approximately 4ms batches with
geometry reads before batched DOM writes; zoom/rerender replaces stale queued
jobs, and closing aborts them. Only pages with rendered canvases receive overlays.
The selector caches per-note reference results and preserves result identity
across unrelated saves; catalog/path changes invalidate resolution. The linked
annotations sidebar initially renders 50 entries with a Show more action.

Run `PDF_GEOMETRY_STRESS=1 npm run test:pdf-highlights`: 1,000 repeated passage
references plus 500 distinct rectangle references, zoom 50%/150%/fit width,
rotation, dark/original colors, source-byte preservation and bounded sidebar
rendering. The local source build measured a worst frame of 16.5ms, no long tasks,
503 visual marks and no duplicate rectangles. These are finite workload results,
not a guarantee for arbitrarily large single selections or PDFs. The ordinary
PDF workflow and all 294 unit tests also passed. Optional `PDF_GEOMETRY_FILE`
and `PDF_GEOMETRY_NOTES` copy a local PDF and extract source links into an isolated
temporary vault; originals remain unchanged. Keep local diagnostic screenshots
outside the repository.

Packaged stress verification: two successive instrumented repeats measured
16.7ms and 17.5ms maximum frames, no long tasks, and retained existing highlight
DOM after an unrelated external note update. An earlier run recorded one 225ms
frame interval without a renderer long task; it did not recur and its cause was
not established. This remains a measurement limitation, not evidence of universal
zero stalls. The phase-tagged frame check retains the 50ms failure ceiling.


## Scrolling highlight continuity — 0.2.112

PDF.js 6.3.289 emits `pagerendered` with `isDetailView: true` when its
high-resolution detail canvas refreshes during scrolling. Treating this like a
full page render removed note overlays immediately, then repainted on the next
animation frame. The isolated repro observed 14–15 frames without highlights
over 150 scrolling frames at 150%/300% zoom. Both note-backed overlays and
source-link highlights now ignore these image-only events; full page/text
render events continue to refresh their geometry. This removes redundant
selection measurements and DOM replacement from the scrolling path without
disabling bounded/detail-canvas rendering.

`npm run test:pdf-highlight-scroll` exercises 50%, 150%, and 300% zoom with
continuous scroll, pauses, and reversals. It checks every animation frame,
requires actual canvas refreshes, verifies overlay identity/visibility for
text and area references plus the active source selection, and checks unchanged
PDF bytes. Use the geometry/stress test for zoom, rotation, and large reference
sets; use the annotation-browser test for live reference changes.

Verification: source-build scroll checks recorded zero missing frames and zero
overlay removals at all three zoom levels; high-zoom runs each refreshed ten
canvases. The 1,500-reference geometry/stress workload also passed, with a maximum
frame interval of 16.7ms and no 50ms long tasks on this machine.

## Reloads keep the text model (November 3, 2026)

After "changed on disk; reloading" a PDF used to get no text model, so find, link hints and visual mode stopped working: the model starts once the first page is drawn, which waited for the first opening's timing to be unset. `PdfPane::reload` clears it now; `NOTOLIBRA_CHAT_TEST=vim` reloads a PDF and checks visual mode. See [keymaps.md → The third pass](keymaps.md#the-third-pass).
