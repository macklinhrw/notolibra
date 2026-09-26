# Linked and unlinked mentions — version 0.2.44

Confirmed September 22, 2026: a footer below notes, followed by the clarification that the whole mention system should resemble Logseq and be efficient.

## Behavior reference

Logseq's [linking explanation](https://discuss.logseq.com/t/why-linking-matters-in-logseq/8434) and [page/block reference model](https://discuss.logseq.com/t/graphical-explanation-of-pages-blocks-and-references/15966), inspected September 22, describe backlinks as references from blocks to pages, displayed at the destination. The locally retained source snapshot at revision `50e184962fb5e28f20c0ec34013284ecd09db8db`, `src/main/frontend/components/block.cljs`, lines 5560–5575, groups reference blocks by page under foldable headings. These are behavior references only; no upstream implementation was imported.

## Implementation boundaries

- `notes/references.ts`: source-aware extraction using the same CommonMark parser as Read; block previews, heading/list ancestry, revision-local source locations. Inline aliases change the label, not the target. Multiple occurrences in one paragraph/list block are indexed individually and presented as one referring block.
- `shared/link-paths.ts`: shared explicit, current-directory, ancestor, rooted, and wiki-versus-Markdown candidate order. The catalog resolver also uses a prebuilt shortest-unique suffix map. Ambiguous links create no speculative backlinks.
- `electron/vault-files.ts`: reference metadata travels with normal note metadata, cached by content digest with the existing bounded metadata cache. No separate read-all-files request is added when a pane opens.
- `notes/mentions.ts`: source-to-target and target-to-source maps. Editing a source removes its old edges and adds its new ones; only touched target lists are replaced. Deleted sources lose their edges. Path catalog changes rebuild resolution to account for new local matches or ambiguity.
- `notes/use-mentions.ts`: one shared index per vault, with deferred unsaved-draft overlays and cached parsing for each draft version. Opening an already-indexed destination is a map lookup. A source identity/revision pass still occurs on workspace snapshots; unchanged sources are not parsed or resolved again. Ordinary external-file discovery is still provided by the existing watcher/list refresh.
- `components/LinkedMentions.tsx`: 40-block batches, filtering, per-source folding, rich inline previews, parent context, source paths for duplicate titles, and keyboard-accessible controls. The footer stays out of Markdown, saved file bytes, and the outline. Overall folding persists in pane state.
- `PaneWorkspace.openMention`: shared preview/kept/background-tab navigation and an exact source-position event. Editor navigation waits for tab visibility before placing focus.

The index is derived and rebuilt on application startup, not a new source of truth or persisted graph database. The metadata cache is bounded to 2,000 content revisions; eviction only causes reparsing, not incorrect results. Unsaved source edits stay unsaved. Hidden/symlink files and notes over the existing editor size limit remain outside the catalog.

Page-backed tags, including the Properties tags field, have counted as explicit linked mentions since 0.2.29. As of 0.2.103, explicit links in supported text/list properties also count, with Properties context and original YAML value-range navigation. Aliases name the source page rather than creating outgoing links; YAML comments and unsupported values are excluded. UUID block references, persisted block IDs, inline editing of transcluded blocks, and full Logseq query/filter parity remain outside this slice. Following a displayed block opens the original note for normal editing.

## Validation

124 unit tests pass, including actual source occurrence extraction, code/comment/metadata exclusion, duplicate-name and native-path shadowing parity with disk navigation, incremental edge removal, catalog invalidation, and a 5,000-note graph with a one-source update. Isolated desktop checks pass in development and the packaged app for source context, deduplicated blocks, filtering/folding, background tabs, exact caret navigation, unsaved-draft overlays, external file creation/deletion, bounded rendering, vault isolation, and narrow layout. Existing back/forward and pane navigation checks pass. Screenshots are in `release/screenshots/linked-mentions.png` and `linked-mentions-narrow.png`.

## Unlinked mentions (0.2.44)

A separate section matches a note’s filename and aliases in ordinary prose. Matching is literal, case-insensitive, and bounded by Unicode word characters; multiple occurrences or matching aliases in one block produce one row. Links, embeds, tags, code, comments, metadata and the target’s own text are excluded. A block with a link and a separate plain-text name may appear in both categories. Duplicate page names are candidates for each matching page, never speculative link edges.

`SearchIndex` retains eligible prose spans and heading/list context while indexing each changed note, sharing trigram postings with search. Formatting and entity spans map visible names back to exact Markdown positions. Name queries intersect postings and verify only candidate prose; they never read files or parse Markdown. The existing scan, watcher, save, rename and deletion paths update this index.

`useUnlinkedMentions` queries only visible, expanded sections after a 160 ms settling interval. Dirty/external drafts exclude corresponding disk entries and are indexed in a bounded `LatestWorker`; stale replies and previous-vault results are discarded. Opening a collapsed section starts lookup and displays its own count once ready. The shared footer presentation provides independent filtering/folding and 40-block rendering batches. Following a candidate navigates to the source with existing yellow feedback; it does not silently create a link.

Validation: dedicated parser/index tests cover exclusions, aliases, multiword and Unicode names, inline formatting/entities, source offsets, deduplication, edits, and removal. Isolated desktop checks cover separate counts and filtering/folding, exact source navigation, conversion to explicit links, external additions/deletions, and vault isolation. `test-search-speed` measures unlinked lookups alongside search, and `INPUT_UNLINKED=1` adds an expanded Unlinked section to the typing benchmark.

Measured in the isolated 1,001-note fixture: unlinked lookup was 1.3 ms for a rare name and 4.7 ms for a name appearing in 1,000 notes (including IPC). With search and Unlinked mentions expanded, the 15,605-word typing fixture measured 12.6 ms median, 15.6 ms p95 and 20.7 ms maximum across 48 input events, with no long tasks. These are fixture measurements, not a hardware-independent latency guarantee. All 155 unit tests pass.

## Empty-section visibility (0.2.47)

Unlinked mentions now queries for visible notes regardless of folding, using the existing deferred index/worker lookup. Its heading and divider are absent until a match is known, and disappear when the last match is removed. Collapsing preserves the discovery query so new matches can reveal the section automatically. Filtering to zero results retains controls; errors remain visible rather than being mistaken for an empty result. Hidden panes still suspend queries.

The desktop regression covers initially empty notes, the first new match, removal of the last match in both folded and expanded states, filter-only empty results, and vault isolation.

Validation: production build and the desktop mention regression passed. With automatic discovery enabled and Unlinked expanded, the 10,000-note / 15,605-word benchmark passed 444 keystrokes across autosaves: 14.7 ms p95 input-to-frame, 25.6 ms maximum including input queue time, and no long tasks. All typed content was saved and surrounding Markdown was unchanged.

## Linked mentions sorting (0.2.48)

The source-note groups default to modified time, newest first. A sort icon beside the heading offers filename, modification time, and creation time in either direction, using the same labels as Files. The selected order persists in the note pane. Existing metadata supplies timestamps; no additional filesystem reads are needed. Sorting is memoized outside the editor input path. Natural filenames and paths break date ties, missing dates sort last, and source occurrences keep their document order. Unlinked mention sorting is unchanged.

Validation: production build and eight targeted unit tests passed, covering all six sort modes, natural numeric names, deterministic ties, missing dates, metadata updates, and preserving index identity. The desktop mentions suite passed default ordering, menu toggling, both filename and modified-time directions, preference restoration after reload, external modification reorder, filtering, grouping/folding, bounded rendering, navigation and narrow layout.

## Property backlinks (0.2.103)

The missing daily-note backlink was caused by reference extraction skipping ordinary frontmatter properties. Text/list values now use the same Markdown reference parser as the body, after YAML decoding; each property supplies its original range for navigation and block deduplication. This covers Related links from unique-note templates without additional vault scans or note writes. `npm run test:property-mentions` exercises unique-note creation, returning to an already-open daily note, live link removal, external restoration and app reload in an isolated vault. Unit coverage includes quoted lists, scalar values, CRLF/BOM offsets, Markdown links, alias/comment/code exclusion and incremental removal.

## Precise preview highlighting (0.2.104)

Preview-relative source ranges travel with indexed excerpts. The shared preview builder accounts for trimming and ellipses; grouped references merge visible ranges without confusing decoded property values with raw YAML offsets. Unlinked queries collect repeated eligible occurrences using the existing whole-name matcher. A preview-only Markdown transform marks those ranges, preserving emphasis, entities, link labels, and embeds. The subtle background inherits text color and adds no layout-changing padding. Rendering remains limited to the existing 40-block batches.

Validation covers repeated names/aliases, unrelated links and word fragments, inline formatting/entities/escapes, cropped snippets, multiple linked labels, and property navigation. The desktop unlinked-mentions suite checks exact highlighted text for both categories alongside filtering, folding, navigation, live/external updates, and vault isolation.
