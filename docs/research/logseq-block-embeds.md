# Logseq block references and embeds

Researched September 24, 2026. Behavior research only; no Logseq implementation was imported and no product requirements were changed. Read against the current [product specification](../product-design.md). Findings below come from first-party documentation and source inspection, not a running-app interaction test.

## Versions inspected

- **Logseq OG / file graphs:** [`logseq/og`, `version/file`, commit `6e7afa8eb040686ff057156ee877193b581dd369`](https://github.com/logseq/og/tree/6e7afa8eb040686ff057156ee877193b581dd369). This is the relevant reference for a Markdown-authoritative vault. Its source is AGPL-3.0; this report describes behavior only.
- **Documentation:** [`logseq/docs`, commit `08f855f24d66e4509b7ea808554c13b4649e6ee1`](https://github.com/logseq/docs/tree/08f855f24d66e4509b7ea808554c13b4649e6ee1). Classic block documentation describes the OG workflow. The DB guide identifies its coverage as April 28, 2026. DB-specific claims below are documentation-verified; the DB application's implementation was not inspected.
- These are now separate product lines. The [DB changes guide](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/db-version-changes.md) explicitly points file-graph users to `logseq/og`. Do not present classic `(())` instructions as the current DB workflow.

## What the user creates in OG

| Choice | Saved form | What appears at the destination | Editing relationship |
| --- | --- | --- | --- |
| Block reference | `((UUID))` | Live content of one source block, normally visually marked as a link | Source edits update the reference; clicking follows the source |
| Named block link | `[label](((UUID)))` | Chosen label | Navigation to the source, rather than a live textual quote |
| Block embed | `{{embed ((UUID))}}` | The source block and its descendant tree | The embedded content is editable; edits change the original |
| Page embed | `{{embed [[Page name]]}}` | Blocks from the page | An editable view of that page's content |

The useful distinction is **live single-block quotation versus an editable view of a branch**. Neither is an independent copy. An ordinary text copy is a separate operation. References can appear inline in surrounding prose; an embed is presented as a block region. Sources: [reference/embed distinction](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/pages/The%20difference%20between%20block%20embeds%20and%20block%20references.md), [block/page embed distinction](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/pages/The%20difference%20between%20block%20embeds%20and%20page%20embeds.md), [renderers](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/block.cljs#L798-L945).

The UUID is an implementation detail the user need not type. Choosing or copying a source persists its `id:: UUID` property in the source file. This is a meaningful part of the workflow: assigning a durable address happens through normal UI actions, including when the source has never previously been referenced. [Selection and identity persistence](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/editor.cljs#L1943-L1966), [copy identity persistence](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/editor.cljs#L955-L974).

## Starting from the destination: choose a block by its content

1. Put the caret where the reference or embed should appear, in this note or another note in the graph.
2. For a live reference, type `((` or choose `/Block reference`. For an editable embed, choose `/Block embed`; Logseq inserts the embed wrapper and opens the same block search inside it.
3. Type words from the source block. The inline chooser searches the graph, so knowing a UUID or navigating to the source page first is unnecessary.
4. Choose a row with the pointer, or use Up/Down and Enter. Logseq replaces the search text with the source UUID, persists the source identity and returns focus to the editor.

Sources: [commands](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/commands.cljs#L103-L115), [command menu](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/commands.cljs#L220-L230), [chooser and result loading](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/editor.cljs#L171-L225), [keyboard bindings](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/modules/shortcut/config.cljs#L165-L178), [selection handler](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/editor.cljs#L1943-L1966).

### What the chooser actually shows and searches

- Each result shows a **page-and-ancestor breadcrumb above the matching block text**, with query highlighting in that text. The shared breadcrumb defaults to three ancestor levels and indicates omitted ancestry with an ellipsis. This supplies context for repeated or short block contents. [Result rendering](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/search.cljs#L6-L19), [breadcrumb construction](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/block.cljs#L2564-L2621).
- The inline picker only starts searching for nonblank text. It requests **at most 20 matches**, then excludes the currently edited block and its ancestors; blank source blocks are also removed. Consequently fewer than 20 visible results may remain. It does not expose a recent-block list for an empty query. [Picker](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/editor.cljs#L171-L205), [candidate exclusion](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/editor.cljs#L1654-L1668).
- The inline picker passes no page scope or current-page preference to search. Its result display is contextual, but that does **not** imply a page-first drilling interaction or a page filter in this picker. Both references and embeds use this same search path. The exclusion also means an ancestor cannot be chosen through this UI; it is not evidence of complete protection against every cycle that manually entered syntax could create. [Picker query and filters](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/editor.cljs#L1654-L1668).
- **Desktop ranking:** full-text `MATCH` results ordered by the search engine's rank, followed by a whitespace-separated substring `LIKE` fallback; duplicates are removed and the final list is limited. Some Boolean query operators are normalized. No explicit recent-use or same-page boost is present in this path. [Desktop search](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/electron/electron/search.cljs#L243-L289).
- **Browser ranking:** Fuse search over its configured fields, with sorting enabled and threshold `0.35`; desktop and browser matching are therefore not identical. [Platform selection](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/search/agency.cljs#L11-L19), [browser search](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/search/browser.cljs#L11-L32), [index settings](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/search/db.cljs#L82-L93).

Global search is a complementary source-discovery workflow. The documentation provides Pages/Blocks/Files/Commands filters and a separate **Search in the current page** command (`Cmd/Ctrl+Shift+K`). Those controls should not be attributed to the inline block chooser. A highlighted block in the global search modal can also be copied as a reference with `Cmd/Ctrl+C`; the implementation closes the modal afterward. [Search documentation](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/pages/Search.md), [copy selected search result](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/cmdk.cljs#L412-L416), [copy key handling](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/cmdk.cljs#L713-L715).

## Starting from the source: copy or drag

- Right-click the source bullet and choose **Copy block ref** or **Copy block embed**, then paste at the destination. Both actions are present in the source menu, alongside Open in sidebar. [Bullet menu](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/content.cljs#L184-L203).
- With the caret editing a block and no text selected, `Cmd/Ctrl+C` copies a block reference. Selecting text instead retains normal text copying. `Cmd/Ctrl+E` copies the current block as an embed. These are contextual shortcuts, not a claim that every copy operation creates references. [Copy behavior](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/editor.cljs#L3145-L3174), [embed shortcut](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/modules/shortcut/config.cljs#L261-L262).
- Multiple selected blocks have dedicated copy-reference and copy-embed operations. References retain relative outline indentation in the copied text; embeds are generated for selected block IDs. [Bulk copying](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/editor.cljs#L1016-L1066).
- Drag a source bullet while holding **Option/Alt** to insert a reference at the drop destination. The inspected implementation specifically applies reference creation to **one dragged block**; otherwise its ordinary path moves blocks. This is a reference gesture, not a verified embed gesture. A source open in the sidebar can support dragging between contexts. [Drag behavior](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/handler/dnd.cljs#L11-L32), [first-party source workflows](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/pages/The%20basics%20of%20block%20references.md).

Same-note and other-note reuse share the same global identity. There is no separate intra-note syntax or requirement to type a file path into the reference. This follows from the UUID-based insertion and lookup paths above; it does not imply references can cross separate graphs.

## Following the source, inspecting context, and seeing reuse

A normal click on a block reference opens its focused block view. Shift-click opens the source and its references in the right sidebar, preserving the main context. Desktop hover previews include the source's breadcrumb and its block subtree. Custom-label links navigate to the same source. These affordances make a live quotation inspectable without forcing it to include all children inline. [Reference interaction and hover renderer](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/block.cljs#L866-L945), [reference navigation documentation](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/pages/Page%20and%20block%20references.md).

Embeds reuse the actual block editor and tree; the OG renderer gives the embedded region a contrasting background. The page embed has a page-title header. The inspected block-embed wrapper does **not** provide an equivalent dedicated page-title header; do not infer that every embedded branch visibly labels its source page. Its regular block interactions remain available. [Embed renderers](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/block.cljs#L798-L842).

The source block displays a reference count. In the inspected OG implementation, clicking that count toggles inline references; Shift-click opens them in the sidebar. The documentation shows the inline references grouped by page. This closes the loop from source to every reuse location, rather than only allowing destination-to-source navigation. [Counter interaction](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/components/block.cljs#L2378-L2393), [grouped reference documentation](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/pages/Block%20Reference.md).

## What differs in Logseq DB

DB unifies pages and blocks under **nodes**. Both use `[[]]` references; blocks no longer use OG's `(())` reference syntax. `/Node embed` handles both kinds of node. The guide says nodes have Linked References and Unlinked References sections, with block sections visible when zoomed in. Embedded nodes resemble ordinary nodes, with an icon on the left as their main visual indicator. These are DB product behaviors, not evidence to change this application's Markdown storage model. [DB nodes](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/db-version.md#nodes), [DB changes](https://github.com/logseq/docs/blob/08f855f24d66e4509b7ea808554c13b4649e6ee1/db-version-changes.md#high-level-changes).

The OG picker ranking, exclusion rules, copy shortcuts and drag details in this report are **not verified for DB**. The DB guide's global-search recently updated pages behavior is likewise not evidence about inline embed-picker ordering.

## Implications for our proposal

These are research conclusions, not approved scope additions:

1. Provide a complete path from source discovery to insertion; rendering manually authored embed syntax alone misses the central interaction.
2. Make **reference/link**, **live quote**, **editable embed**, and **independent copy** distinguishable. A link with a fixed label is not the same output as Logseq's live block reference.
3. Offer both directions: a searchable destination-side picker and source-side Copy reference/Copy embed actions. Show page and ancestry beside snippets so users can choose the right repeated block.
4. Keep same-note and cross-note reuse conceptually consistent, with source navigation, context preview and backlinks completing the workflow.
5. Treat explicit page narrowing, same-note prioritization, duplicate disambiguation, cycle handling and failure states as decisions for our design. Some are useful improvements, but this investigation does not establish them as OG inline-picker behavior.

No screenshots were captured and no upstream code was copied into the product. Runtime details such as focus polish, long-list responsiveness, broken-source handling and editing/undo across simultaneous embeds would still need hands-on validation before claiming full behavioral parity.
