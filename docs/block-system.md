# Blocks and the derived knowledge index

Implemented September 24, 2026, version 0.2.122. Implements the user's approved durable-ID proposal and Logseq-style reference workflow. Behavior research and upstream revisions are in [Logseq block research](research/logseq-block-embeds.md); no upstream implementation was imported.

## Using blocks

- Type `/` at a word boundary for commands. Search by name, use arrows, Enter/Tab, or click. Escape dismisses. Code spans/blocks do not open the menu.
- Choose **Block reference**, **Block embed**, or **Quote from a block**. Other initial commands insert a heading, task, fenced code block or divider.
- Type `((` or press Cmd/Ctrl+Shift+B to choose a reference. Cmd/Ctrl+Alt+Shift+B chooses an embed.
- Search by words in a passage. Scope to All notes, Open notes, or This note. Results show the note, ancestor headings/bullets, passage, file and direct-child count. The current block and its ancestors are excluded. Search is bounded to 60 results; narrow the query when needed.
- Right-click a source block (live preview, reading or source view) to copy its reference, embed or independent quote. Selected blocks can be copied through the same actions. With no selection, Cmd/Ctrl+C copies the current block reference; Cmd/Ctrl+E copies its embed. Normal selected-text copy remains normal copy.
- Option/Alt-drag a source bullet into another editor to insert a reference. The drag is confined to the same vault and verifies the source has not changed.
- A reference renders one live passage inline. Click it to navigate; Shift-click opens beside the current note. Hover/focus exposes source context and a branch preview.
- An embed renders the branch and provides source navigation and References. In Write, click the source text to edit it with the normal live-preview editor. Each edit updates the shared source draft and autosaves; the embedded editor owns ordinary undo/redo. Stale and externally conflicted source changes are rejected. Read remains non-editable.
- **Edit embed** edits the reference syntax at its destination, distinct from directly editing the source text.
- Source ID markers become reference-count controls outside active editing in live preview. The control shows incoming references and opens their source locations. Mention previews resolve block targets to passage text. Missing/duplicate targets show an error rather than silently selecting another block.

## Visual and interaction implementation

The block surfaces extend the existing compact dark editor. Slash rows use a left-aligned name/description hierarchy; chooser rows show note ancestry, passage, and file/child count beside a selected-passage preview. Keyboard scope and Close controls retain their native activation: Enter inserts only when used in search or on a result. Narrow viewport behavior hides the preview at 600px and below; the narrower desktop review capture still shows both columns.

Inline references occupy the surrounding prose line, while embeds retain a source-branch boundary and wrapping source toolbar. In Write, **Edit embed** sits beneath the branch, separate from the editable source and **References**. Since 0.2.124, Write embeds use the shared live-preview editor directly, without Apply/Cancel or an input-box border. The editor takes only its content height. Nested transclusions remain bounded previews. The source-count control and hover/focus previews keep provenance available without making raw IDs the resting presentation.

See the [recorded design rules](../archive/electron/DESIGN.md#block-references-and-slash-commands-02122) and [review captures](../archive/electron/.impeccable/review/block-system/chooser.png). The finish review's Ship disposition covers the requested fixes: native keyboard activation of chooser controls, readable passage labels in mention previews, and consistent source/close icons. Earlier visual checks also corrected inline reference flow and separation of Edit embed from source actions.

## Identity and portable serialization

Markdown remains authoritative. Creating the first reference adds `^sb-<32 hexadecimal characters>` to the source block; this is a 128-bit random address. No vault-wide ID rewrite occurs. Paragraphs, list items and ATX headings receive an inline trailing marker; structured blocks and Setext headings receive a standalone marker. Existing IDs such as `^abc123` remain scoped to their original note. Generated IDs resolve across the vault, so an old path hint can still lead to a moved block.

The three outputs are ordinary Markdown/Obsidian-compatible syntax:

```markdown
- Source thought ^sb-0123456789abcdef0123456789abcdef

[[/Notes/source#^sb-0123456789abcdef0123456789abcdef]]
![[/Notes/source#^sb-0123456789abcdef0123456789abcdef]]
> Independent quotation
> — [[/Notes/source#^sb-0123456789abcdef0123456789abcdef|Source]]
```

Unlabelled block links display live text in this app; a labelled link retains its label. Other apps can navigate the ordinary block syntax but need not render a live quotation. Generated global resolution is an app feature; external applications still depend on valid file paths.

Copies assign fresh generated IDs and retarget references inside the copied branch. App-local cut/paste carries identity when the source marker was actually removed. Ordinary edits and reorderings retain explicit IDs. Splitting retains the original ID on the first part. Merging referenced paragraphs preserves trailing ID aliases so both old addresses resolve here; external applications may recognize only one trailing ID. Delete removes the target; undo restores its original marker. Ambiguous IDs never resolve by content similarity or first-match heuristics. External tools must preserve markers for references to survive their edits.

The source-ID save completes before inserting/copying its reference. A failed source save leaves no newly inserted reference and reports the failure. This is ordered creation, not an atomic multi-file transaction or a crash-recovery move journal. Source and destination continue using existing atomic per-file writes, revision checks and autosave.

## Module boundaries and performance

`src/blocks/model.ts` owns parsing and portable identities. `BlockIndex` owns disposable block records, ID locations and trigram candidate narrowing. `BlockRuntime` coordinates draft overlays, lookup, source changes and reference actions; individual views do not own alternate note copies. The editor command catalog is shared by slash and keyboard entry points. Nested transclusions render as source links in previews, bounding recursion/cycles.

`electron/knowledge.ts` is an ordered asynchronous facade. Its worker owns block and full-text search indexes, vault reconciliation and SQLite. `knowledge-cache.ts` is the only synchronous SQLite adapter and runs off the Electron main/renderer threads. The SQLite database lives under the app's state directory, keyed by canonical vault root, outside the vault. It stores derived note metadata, reference/search data, block records and filesystem stamps. It contains note-derived text and is local application data, not encrypted storage.

Warm startup checks filesystem stamps and reuses unchanged rows. Changed, new, removed and renamed files reconcile with disk. Payload version and digest failures rebuild affected rows; database or cache-directory failures fall back to indexing Markdown. Original files never depend on the cache. Schema changes invalidate derived data rather than migrating user content. SQLite writes failing after a successful file operation do not fail the user's save.

Queries and mutations are ordered in the worker. Open dirty drafts override disk results immediately. UI lookups are bounded/debounced, parsed draft records cached, mounted embeds retained during unrelated typing, and excerpt-label lookup avoids loading full source documents. This is a foundation for future knowledge queries, not a replacement authoritative database or a sync conflict algorithm.

## Validation

- `npm test`: unit suite including parsing, identity scope/duplicates, copy/split/merge, cache reopening/external reconciliation/corruption and unavailable cache.
- `npm run test:blocks`: hidden Electron workflow with scoped slash chooser, keyboard scope/Close activation, cross-note and same-note insertion, source editing, readable references/counts, no orphan `))`, retained mounts during typing/undo and desktop/narrow screenshots.
- `npm run test:embed-stability`: existing block/PDF embeds, typing, autosave, undo/redo, zero remounts/loading frames/height change and correct Edit embed position.
- `npm run test:input-latency`: local hidden 10,000-note workload measured 444 keystrokes, input-to-next-frame p95 15.4 ms, maximum 23 ms, no long tasks. This is one synthetic workload, not a guarantee for arbitrary files or foreground compositor behavior.

Deliberate boundaries: this adds the reference interaction flow, not Logseq graph/database import. Nested transclusions inside the live source editor remain bounded previews. Deleting the root block identity requires opening its source note. Reference counts are inline in live preview; reading view provides source/embed References controls. Cross-file cut/paste is not a transactional move command. These can evolve behind the shared runtime without changing Markdown ownership.
