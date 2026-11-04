# Page and block search — 0.2.38

Confirmed September 22, 2026. Cmd/Ctrl+K opens a quick-search popup; the sidebar Search tab remains a dockable pane with independent query/folder state. Page names and aliases rank ahead of text blocks. Exact names, prefixes, term matches, and fuzzy subsequences rank in that order. Block terms can occur in any order. Matches show highlighted excerpts and open at their source offset. Arrow/Page keys select; Enter opens; modified clicks retain existing background/kept-tab behavior. Empty search offers recent pages. Creating a page is explicit and uses the configured inbox.

Behavior reference: [Logseq's official introduction to block references](https://discuss.logseq.com/t/the-basics-of-logseq-block-references/8458), inspected September 22, 2026, describes Cmd/Ctrl+K page-and-block search. This is a behavior adaptation, not an import of Logseq implementation or a claim of full query-language parity.

Search by meaning (November 3, 2026), the test set it was measured on, and the plan for the search by words: [vault-embeddings.md](vault-embeddings.md).

## Search controls

Both views use a collapsed-by-default **Refine** disclosure beside the result count. Its badge shows the number of active filters, and collapsing it does not reset the search. Expand it for All / Pages / Blocks, Match case, Whole words, and Exact phrase. Filters combine and update without retyping. Default behavior still uses case-insensitive terms in any order with fuzzy page-name fallback. Whole words treats Unicode letters, marks, numbers, and underscore as word characters; punctuation separates words. Exact phrase requires contiguous text in the given order, including spaces. Both strict modes disable fuzzy page fallback. Queries remain literal: regex punctuation is escaped. Highlights and source offsets use the same matching rules, including when an earlier partial/case-mismatched occurrence must be skipped.

Docked filters are saved in pane state. Popup filters survive reopening during the vault session and reset when switching vaults. Blocks-only hides recent pages and page creation. Pages-only skips block traversal. Indexed candidate case folding admits Unicode equivalents; final verification uses original text for precise boundaries and offsets. Filter changes are included in response identity so stale searches cannot replace new settings.

## Diagnosis and implementation

The previous query called `scanVault`, reading and parsing every note under the same semaphore used by file operations, then imposed a renderer typing delay of 180 ms. This made unrelated note reads/saves compete with searches.

`src/search/index.ts` owns a rebuildable in-memory index populated during the existing initial vault read. Revision checks skip unchanged Markdown; updates remove obsolete postings. An inverted trigram index narrows substring candidates before verifying all terms, including Unicode text. Short terms fall back to in-memory block inspection. Page titles and aliases have a separate ranked lookup. Queries perform no filesystem work and do not acquire the file-operation semaphore. They carry the expected vault identity across validated IPC boundaries.

Save/create/rename and filesystem watcher events update the index. Catalog refresh reconciles removals. The shared search hook overlays unsaved/conflicting documents and excludes their disk versions. Out-of-date responses cannot replace a newer query. The popup and docked pane use the same engine and virtual result view (at most 18 mounted rows). Initially return up to 100 pages and 100 blocks, with explicit load-more batches up to 5,000 of each kind; counts describe all matches.

## Validation

The baseline fixture with 1,001 notes took 234–342 ms per actual renderer-to-host search, before the 180 ms typing delay. The indexed implementation took 6–12 ms on that fixture. A 10,001-note fixture took 14–21 ms. Adding 8,140 bytes of repeated prose per note produced 6–16 ms for rare/common/multiword/one-letter searches. The packaged 0.2.35 app repeated the larger-content fixture at 12–18 ms per query and 42 ms from input to painted results (including automation overhead and two animation frames). The package passed the search interaction suite; all 138 unit tests and the explorer/navigation desktop suites passed. These are local synthetic measurements after vault loading, not startup timing or a guarantee for every corpus. The repeated prose fixture exercises larger content volume, not maximum vocabulary diversity.

Run `npm run test:search` for isolated Electron checks: fuzzy names, aliases, exact block jumps, draft replacement, keyboard/background opens, independent popup/docked state, external create/edit/delete, explicit inbox creation, bounded scrolling, scope/vault checks, and narrow layout. `npm run test:search-speed` measures real search IPC and fails above 100 ms per fixture query; use `SEARCH_NOTES=10000 SEARCH_PARAGRAPH_REPEATS=110` for the larger-content case. Pure index tests cover ranking, offsets, Japanese, revisions, directory boundaries, exclusions, removal, and result limits. Existing explorer checks cover scoped search and sidebar persistence.

Version 0.2.38 passed all 145 unit tests and the Electron search interaction suite, including combined filters, accurate filtered offsets, persistent independent settings, and collapsing Refine without changing results. The packaged 10,001-note fixture (8,140 extra bytes per note) measured 4–14 ms per indexed query; combined case/word/phrase block filtering took 9 ms, pages-only 4 ms, and input-to-painted results 44 ms. These measurements have the same synthetic-fixture limits described above.

## Deliberate limits

Until 0.2.122 the index was rebuilt at vault opening on the main process; since then it lives in the knowledge worker (`electron/knowledge-worker.ts`) and is persisted per note in its SQLite cache (`electron/knowledge-cache.ts`), so a warm start reads only notes whose filesystem stamp changed ([block system](block-system.md)). The native app's search index is part of its vault index ([vault-index.md](vault-index.md)). Search covers Markdown note names, aliases, and body blocks, including code; it excludes valid frontmatter from body results and does not index attachment contents. Blocks use parsed Markdown ranges, not permanent block identities. Default page matching supports fuzzy subsequences; body matching requires literal terms. Matching controls can narrow those defaults. Advanced operators, regex, and full Logseq query syntax are outside this increment. Very large common-result sets still require counting/sorting candidates in memory; this is separate from bounded IPC and DOM rendering.

Version 0.2.42 moves the unsaved-draft overlay into a DOM-independent worker and skips draft indexing for inactive/empty search. The worker retains its index, processes one request at a time, and replaces queued work with the latest request; stale results cannot overwrite the current query. Renderer typing no longer waits for full draft block parsing. See [input performance](input-performance.md).

## The ⌘K palette: Minimal (native app, October 22, 2026)

**History.** On October 22, 2026 Macklin chose the Lens design's Daylight variant (`docs/design/launcher/r3-b-lens-daylight.html`, built from `docs/design/launcher/src/`). Later that day they chose the Rail layout (`r4-c-rail.html`, from `src4/`; `round4.html` shows all four directions). Then they chose the Minimal direction of the macOS round (`r5-c-minimal.html`, from `src5/`; `round5.html` shows all four), cut to one column: "remove the leftmost column and the preview column, just one column, then a toggle (with keybind) in far right of search for searching tabs (or type "!t " prefix); also remove the "today" and "top hit"". They then asked for the search icon ("like in your finder direction") and for a Refine button that "expands the width, animates, and opens up a right section with filters". The native palette follows that last state. The docked Search pane is unchanged.

**Frame.** About 640 × 480, wider by the Refine section while it is open, clamped to the window and centred. It has 12 px corners, a hairline rim and a large soft shadow over a scrim. It enters with a settle: the panel fades in at its resting place while a faint rim and the shadow contract onto it from 14 px outside (180 ms, ease-out; reduced motion shows it at rest).

**Search (⌘K).**
- **Header:** a magnifier, the query field (17 px), and at the right the Refine button and the Tabs toggle (`lens_chrome::tabs_toggle`, showing ⇧⌘K). With Refine closed and something refined, a chip before the button names it ("Whole words", or "Pages +1" for more) and its ✕ clears it.
- **Refine:** the button widens the panel by a 230 px section at the right, easing over 180 ms, and the section fades in as it widens. It lists the kinds (All, Pages, Blocks, Drawings, Web, Applets) with counts, the selected one checked, then Match case, Whole words and Exact phrase as switches, then Clear filters when something is on. The section is drawn at its full width inside a widening clip, so it never reflows. Clicked again, the button closes it and the filters keep applying. Tab and ⇧Tab still cycle the kinds with it closed.
- **Results:**
  - All shows Pages, Drawings & boards, Blocks, Web and Applets. There is no Top hit: the best page leads Pages.
  - Each group is capped: 6 pages, 4 drawings, 20 blocks, 4 web pages, 4 applets. A capped group ends with "Show all N", which switches to its kind.
  - A kind shows all of its rows (the index returns up to 100 of each).
  - Drawings are notes the index knows as drawings or artboards.
  - Web is history and bookmarks (`Store::suggest`).
  - Rows are 42 px: a faint 15 px glyph for the kind, the title in the dim text colour with its matches in the full one, a faint subtitle, and its ⌘1–⌘9 shortcut. The first nine rows always show theirs, selected or not (Macklin, October 22, 2026: "the command shortcut things should never be hidden, should show them all"). Group headings are in sentence case.
  - The selection is one quiet grey fill whatever is selected. It glides between rows over 180 ms. The list scrolls with it when the selection leaves the view.
- **Tap ⌥:** tapping ⌥ on its own shows the selection's whole preview as a large sheet over the palette, about 780 × 820 and clamped to the window. Tapping it again closes it, and so do Escape and a click outside the sheet (Macklin, October 22, 2026: "you can see the full preview of the note overlayed over top", then "make it toggle so you toggle preview on then off"). ⌥ used with a key or another modifier (⌥↑, or ⌥A typing "å") is not a tap. While the preview shows it takes all input: it holds the focus, ↑↓, Page Up/Down, Space, Home and End scroll it, other keys are ignored, and clicks reach nothing behind it. The query, list and field wait until it closes (Macklin: "interacting with the search is no longer possible until you release the preview key -- you are only interacting with the preview pane"). It is the preview below, loaded only while shown, and works the same in Open tabs. The footer shows "⌥ preview".
- **Preview beside the list:** off (`lens::PREVIEW`). Its code stays, so it can be turned back on beside the list. With it on, it behaves as before: it cuts between previews once their data has loaded, scrolls a block result to its hit unseen first, and renders a note as read-only live preview.
- **Motion:** the glide and the Refine slide take 180 ms with an ease-out. Their clocks count each frame as at most 34 ms (`ui::motion::Clock`), so a slow frame doesn't make them skip. `NOTOLIBRA_LENS_MOTION=1 NOTOLIBRA_MOTION_SCALE=10` with the tools check pictures the glide frame by frame (`native-motion-*.png`).
- **Nothing typed:** the recent notes, then the applets used last. Today is not listed.
- **Keys:**
  - ↑↓ and Page Up/Down choose. Enter opens: ⌘Enter in the background, ⇧Enter beside. ⌘1–⌘9 open a row.
  - Enter on a web page opens a tab, on an applet launches it, and on Show all switches the kind.
  - With no rows, Enter creates the typed page in the inbox when no page has that name.
  - Escape closes, and so does ⌘K. ⇧⌘K, the Tabs toggle, or typing "!t " at the start of the query switches to Open tabs. With "!t ", what follows becomes the tabs query and the search is left empty.
- **Footer:** the keys as quiet hints, and the result count and time at the right. It has no action button.
- **Memory:** none. Each time the palette opens the search starts empty, with no query, All and no Refine filters (Macklin, October 22, 2026: "closing then re-opening the search should clear its query/state"). Until then the query, kind and filters lasted for the vault's session. Switching between search and Open tabs while it is open keeps both.

**Open tabs (⇧⌘K).** The same single column, with the Tabs toggle lit. Macklin, October 22, 2026: "we also need a separate mode for viewing active tabs, either in the current workspace or all workspaces".
- **Back to search:** ⇧⌘K, ⌘K, or the toggle.
- **Scope:** This workspace or All workspaces, as a chip before the toggle. Tab switches it, and so does a click. The choice lasts for the vault's session, the only thing the palette remembers.
- **All workspaces** groups the rows by workspace (its emoji and name, the shown one first), then by pane (the pane the palette was opened from first, then the others in order), keeping `matchOpenTabs`' order in each group. Pane ids can repeat across workspaces, so a tab is identified by its workspace and pane.
- **Loading:** only workspaces already shown, visited or prepared (they are prepared shortly after launch) are listed. The others are named as not loaded yet; nothing is read for them.
- **Rows:** the kind's glyph, the title, the path or address, Current, Hidden or Unloaded, and the row's ⌘1–⌘9 shortcut, always shown.
- **Enter** activates the tab. A tab in another workspace switches to that workspace first.

**Responsiveness.**
- Typing only sets the query. The search runs on the background executor against the shared index (with unsaved drafts) and the browsing store, one at a time, the latest query queued; the rows shown stay until the answer arrives.
- Nothing is loaded for a preview until ⌥ is held (or the preview beside the list is turned on). Previews read the index, the drawing preview cache and the store off the UI thread. No file is read on the UI thread.
- The list isn't virtualized: All is capped, and a kind holds at most 100 rows of fixed heights.

**Colours.** Every colour is the theme's (`ui::colors`); the palette has none of its own (Macklin, October 22, 2026: "daylight should match the theme colors, not have its own theme"). Since the Minimal direction the rows have no kind hues: glyphs are the faint text colour, the selection a low-alpha foreground fill, and only Refine's switches use the accent. The tools check pictures the palette in every theme (`native-lens-theme-<name>.png`).
