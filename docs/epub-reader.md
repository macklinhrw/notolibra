# EPUB reader — first increment (0.2.169)

The Ebook reader app opens from New tab → Applications and lists EPUB files already inside the vault. Search by filename/folder, then open a book in a normal document tab. Files and Markdown/wiki links use the same reader. No import database, moved originals, or cloud service is involved.

The first reader provides paginated reflow, chapter navigation, selectable text, previous/next buttons and arrow/PageUp/PageDown keys, a progress slider, theme colors and 14–30 px text sizes. Contents overlay in narrow panes. Save an EPUB CFI (a passage locator rather than a page number), per-pane font size and contents state. A per-vault/path local reading position also survives closing the tab; open-pane layout state remains independent. Source EPUB bytes are never changed. Advanced annotation capture, full-book search, dictionaries, TTS, sync, DRM and general ebook format conversion are outside this increment. Fixed-layout books use the engine's fixed renderer with text-size/progress controls disabled; they are not the primary acceptance fixture.

## Research and decision

Research on September 25, 2026 used these primary sources:

- [Readest](https://github.com/readest/readest), revision `8d76d3fc1f0e26f8c5dbe1fc343f9d69256eefc2`: its Next.js/Tauri application uses a separately maintained Foliate engine fork. Readest's AGPL application source is a behavior/architecture reference only; none was copied.
- [Foliate.js](https://github.com/johnfactotum/foliate-js), revision `78914aef4466eb960965702401634c2cb348e9b1`: MIT-licensed browser-native EPUB parsing, reflow and CFI modules. The upstream recommends pinning source because it does not offer stable releases. We vendor the needed modules, not Readest's fork. See `src/epub/vendor/README.md` for exact adaptations and licenses.
- The bundled ZIP reader is upstream Foliate's zip.js distribution, BSD-3-Clause. It uses Chromium's streaming decompressor without remote workers or codecs.

Use a small `EpubSession` adapter between React and the engine. EPUB parsing/rendering loads only when a reader tab is first visible. Vault scanning records only attachment metadata; book text never enters note drafts or the Markdown search index. Reuse the existing authorized VaultService IPC and pane registry rather than creating a second file/navigation system. This keeps a future engine replacement or note-backed annotation layer separate from the workspace.

## Untrusted content and resource bounds

Native reads require a visible in-vault `.epub` regular file, reject symlinks/out-of-vault paths, and cap input at 128 MB. The ZIP reader rejects duplicate/traversing paths, ZIP encryption, more than 10,000 entries, entries over 32 MB or declared expanded totals over 256 MB; streaming progress verifies entry expansion. Unknown EPUB DRM algorithms are rejected; standard font obfuscation remains supported.

Book frames retain same-origin access solely so the host can paginate and select text; **scripts are not allowed**. Sanitize generated chapter documents before loading them, remove active elements, and inject a restrictive CSP: no scripts, network connections, subframes, objects, forms or external media. Local blob/data images, styles and fonts are allowed. External http/https/mailto links leave through the existing approved native link handler only after a click. Host CSP permits blob frames/styles, without adding script permissions. The engine's generic network/file-format loader is removed. Closing/replacing a tab aborts archive work and releases frames, observers and object URLs.

## Validation

- `npx vitest run tests/epub.test.ts tests/pdf.test.ts tests/panes.test.ts`: attachment boundaries, link routing, scan separation and document pane identity, plus PDF/pane regressions.
- `npm run test:epub`: hidden Electron app with a temporary synthetic EPUB, launcher library, chapters, pagination, text size, contents, exact CFI restart restoration, local images, blocked unsafe content, no successful external network responses, close/reopen from Files, malformed-book recovery and narrow-pane layout.
- `node scripts/test-app-launcher.mjs`: existing launcher destinations and updated 14-app catalog.

Tests use their own vault and app data, do not focus a test window, and do not restart the user's running application.

## Bookshelf and chapter edges

The library now presents cover-led portrait cards rather than path rows. `BookCard` observes approaching viewport entries, `library.ts` limits metadata extraction to two concurrent books and caches at most 100 metadata/thumbnail results by vault, path, and modification time. Archives are released after extraction; only small raster thumbnail data URLs remain. PNG/JPEG/WebP/GIF covers up to 8 MB are supported here; missing, corrupt, or unsupported covers use the book-shaped fallback. Metadata supplies the title and author; the filename supplies a title when metadata cannot be read. Filtering remains by filename or folder, explicitly stated in the search placeholder. Reading-position events update visible library percentages. No EPUB is modified.

The reader reserves full-height 44px outer margin buttons (32px in narrow panes) for chapter navigation, visually represented by vertically centered chevrons. Contents order supplies chapter targets, deduplicated by href; books without contents use linear spine sections. First/last boundaries disable the corresponding button. These controls do not overlay text or links. Existing footer and keyboard controls still navigate individual pages.

Extended hidden Electron coverage checks embedded and fallback covers, progress after reopening, clicks away from the chapter chevron, chapter boundaries, page navigation, persisted positions, and narrow bookshelf geometry. Screenshot artwork and book content are generated test fixtures, not bundled reading material.

## Resize performance (0.2.171)

The engine previously repaginated the full current chapter on every container ResizeObserver notification. A generated long-chapter test measured 32 layout passes, 2,608 ms of synchronous pagination, and a worst frame of 154 ms for 32 small size changes. Theme updates were absent during this trigger.

`resize.ts` now isolates the reader from intermediate pane dimensions: the surrounding pane clips the last settled book layout while resizing, then commits final pixel dimensions after 120 ms of quiet. Active workspace divider gestures suppress commits until release/cancellation. Zero-size hidden panes retain their last layout. Disposal disconnects observers and cancels timers. The pinned engine still owns reflow and reading-anchor restoration; its source is unchanged by this fix.

The same fixture then measured one 62 ms pagination pass after resizing, a worst frame of 16 ms during movement and zero frames above 100 ms. A real workspace-divider gesture also performed zero pagination passes during movement and one afterward, with a worst movement interval of 24 ms and preserved reading fraction. These are local synthetic-fixture results, not universal latency guarantees.

`npm run test:epub-resize` exercises repeated dimensions, the actual docking-divider handler, final book dimensions, reading-position preservation, tab hiding/restoration and closing with pending layout work. `npm run test:epub` retains the complete reader workflow coverage.

## Shared-page chapter navigation (0.2.172)

A section heading and its first child may have different TOC hrefs but the same rendered-page CFI. The previous implementation repeatedly chose that parent, after which Foliate still reported the child as current. Chapter navigation now snapshots the ordered candidates, visits them in the requested direction, and continues until the CFI changes or candidates are exhausted. Concurrent chapter-button requests are ignored while navigation settles; normal page controls and TOC selection remain unchanged.

`npm run test:epub-chapters` creates a small EPUB with a section heading and nested chapter sharing a page, asserts Previous leaves that page and repeated navigation remains usable. Optional `SECOND_BRAIN_TEST_EPUB` tests a supplied Letters EPUB through a temporary copy, leaving the source and its saved position unchanged. The reported Letters from a Stoic case was verified: Letter II → Postscript to Introduction → Note on Translation and Text.

## Text tap zones (0.2.173)

The outer thirds of the reading area activate previous/next chapter on a plain click or tap, including on book text. The center remains neutral. Document listeners map iframe coordinates into the visible reading area; no overlay intercepts links or text selection. Mouse activation waits briefly for double-click selection; movement, existing/new selection, long presses, modifiers and interactive content suppress navigation. Each document registration is removed when replaced or disposed. The original narrow chevron buttons remain available.

`npm run test:epub-taps` verifies outer-third navigation, neutral center, drag selection, double-click selection and in-book links using a generated EPUB in a temporary vault.

## Reader chrome and settings (0.2.174)

Chrome floats in the paginator's 60px top and bottom margins, so revealing it never covers or reflows text. `EpubPane` reveals it when the pointer is within 76px of the top/bottom or 64px of the sides, hiding 900ms after leaving those bands. Book frames forward pointer movement through `tap-zones.ts`, because frame events never reach the host document. A plain centre-third tap toggles pinned chrome; outer thirds still navigate chapters. Contents, settings, loading and errors keep chrome shown; keyboard focus reveals a control via `:focus-within`, and Escape hides it. The footer page buttons were removed as redundant with keys and chapter margins.

`preferences.ts` stores one sanitized preference set per vault in local storage and broadcasts changes, so all open readers follow. The previous per-pane `epubSize` is no longer read. `book-styles.ts` turns preferences into frame CSS: size, line height, and colour always apply; font family, paragraph margins and justification are overridden only when chosen, and publisher class-level alignment still wins over justification. Page colours are pane-level CSS variables (`--reader-bg`, `--reader-text`, `--reader-link`, `--reader-selection`), which the engine resolves and re-applies on change. Text contrast mixes text toward the page in OKLab (74/88/100%). Column widths are 560/680/800px. Automatic spreads use two columns only when the settled reader width is at least 1.45 times the chosen column width, updated from the existing resize stabilizer rather than per frame.

Page-in-chapter counts come from the paginator's page and page count, minus its blank leading and trailing pages; chapter and book time use Foliate's size-based estimate. Only the CFI position is persisted.

`tests/epub-preferences.test.ts` covers preference sanitizing, spread thresholds and style overrides. `npm run test:epub` now also checks hidden and revealed chrome, the absent footer buttons, keyboard page turns, the page label, live page colour in the book frame, column width, Reset and preference persistence after restart. `node scripts/capture-epub-reader.mjs` (after a build) regenerates the review captures under `.impeccable/review/epub-reader-*.png`.

## Library refresh (0.2.174)

`BooksPane` groups Continue reading (up to three in-progress books, most recent first) above All books, sorted by Recent or Title (`booksOrder` pane state). `position.ts` stores an `updated` timestamp with each saved position; older positions read as 0. `book-names.ts` cleans filename-derived titles and authors. `library.ts` `contributors()` accepts a string, one contributor object or a list; single objects previously threw, dropping cover and metadata for affected books. Covers use `object-fit: contain` in a 2:3 bottom-aligned slot. `tests/epub-library.test.ts` covers filename parsing and contributor shapes; `npm run test:epub` checks New badges, Continue reading and percentage status.

## Highlights and book notes (0.2.175)

Markdown is the only store. `book-note.ts` performs line splices on the book note: `addHighlight` inserts a list item under its chapter heading in CFI order (Foliate's `compare`), creating the heading when needed and changing colour instead of duplicating an existing CFI; `setHighlightColor`, `setHighlightComment` (nested bullets) and `removeHighlight` (dropping an emptied heading) touch only the matching item. Quotes are Markdown-escaped. `highlights.ts` owns the link format: `[[path#cfi=epubcfi(…)&color=name|Chapter]]`, with brackets, pipes and escapes percent-encoded so wiki links stay intact. Existing EPUB href fragments still work.

`annotations.ts` derives a reader's highlights from note references that resolve to the book, using draft analysis for unsaved notes and caching per note. The book note is the note with a `book:` property linking to the EPUB (preferring the one with most highlights), otherwise the note with most highlight links. Pane edits go through the shared draft (`load` then `setContent`) and autosave, serialized per reader. The first edit creates the note through a new `book` creation kind: `readingNotesFolder` or the inbox, content supplied (no template), and a numbered suffix when an unrelated note already has the title. The folder setting is validated and moved with folder renames like the other creation folders. Optimistic colours cover the moment before draft analysis catches up.

The engine draws highlights with Foliate's overlayer (re-adding them as sections load), reports finished selections from pointer and keyboard gestures, and reports clicks on drawn highlights. Tap zones ignore a click that hit a highlight. Fixed-layout books do not offer highlighting. Links from the book note reuse the reader already open for that book in any group. Opening the book note from the reader reuses an open tab, then the nearest visible note pane, and splits beside the reader only when neither exists (0.2.178).

`tests/epub-book-note.test.ts` covers link round trips, ordering, chapter sections, comments, colours, removal, escaping and filenames. `npm run test:epub-highlights` covers note creation in a configured folder, painted colours (sampled pixels), inline comments, highlight clicks in a chapter-tap zone, recolouring, removal, opening the book note beside the reader, link navigation reusing the reader, and highlights returning after restart.
