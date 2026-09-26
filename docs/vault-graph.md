# Vault graph

Version 0.2.168 adds a graph app to Applications → Explore and the pane tools menu. Launching replaces the initiating New tab. The graph supports the normal workspace's splitting, moving, maximizing, closing and restoration.

## Interaction

- Circles are notes. Larger circles have more connections in the displayed graph. Hover highlights direct connections; labels are collision-limited and become denser when zoomed in.
- Click a circle to open its note. Command/Ctrl-click opens in the background. Shift-click focuses a neighborhood. Drag a circle to reposition it, or drag the background to pan.
- Scroll or use +/− to zoom. Arrow keys pan a focused canvas; `0` and Fit frame the graph. Escape cancels a pointer gesture.
- Filter notes by title/path. Tags adds tags without a Markdown note as square nodes; clicking these explores their neighborhood without creating a page. Tags backed by actual notes retain the app's normal page-reference semantics even when this option is off.
- Unlinked notes includes disconnected nodes. Around a note, select one, two or three connections of depth, or Whole vault to return.
- Show note list provides keyboard-accessible open/explore actions, ordered by visible degree then title, in pages of 40. In very narrow panes the list takes the available body width when open.
- Filters, local focus, and camera use ordinary pane state and survive restart. Temporary manual node positions and list visibility are session-only.

## Architecture and boundaries

`src/graph/model.ts` creates an undirected, deduplicated graph using the same page resolver as note navigation. Wiki/Markdown links, aliases, page-backed tags and heading/block fragments map to note nodes. Self links, ambiguous/unresolved links and attachments are omitted. Excluded Markdown literals follow the existing reference index. This is a note graph, not a block graph, and does not add another authoritative data store.

`projection.ts` takes indexed catalog metadata plus existing background draft analysis, strips reference excerpts and offsets, and reuses the previous projection when graph-relevant data is unchanged. Ordinary prose edits do not restart the layout. Catalog and filter requests are coalesced; hidden graphs stop processing catalog changes and pause simulation/painting. Worker messages have version checks and workers are terminated when their pane/vault is disposed.

`graph.worker.ts` builds topology and runs D3's force layout off the renderer thread. Canvas paints bounded labels and batches edges; no per-node DOM element is created. `GraphCanvas` owns pointer capture, hover, camera, theme updates and resize behavior. An explicit Fit view adapts to resizing until manual pan/zoom overrides it.

Behavior reference: [Obsidian Graph view](https://obsidian.md/help/plugins/graph), consulted September 25, 2026. No Obsidian or Logseq implementation code was copied. D3 modules retain their license notice in THIRD_PARTY_NOTICES.md.

## Validation

`npx vitest run tests/graph.test.ts` covers alias/path/fragment resolution, duplicate/self/literal exclusion, ambiguous and absent destinations, tag-page semantics, bounded neighborhoods, filter counts, invalid camera state, unchanged prose projections and a 10,000-note ring graph.

`npm run test:graph` uses a temporary vault in a hidden Electron test window. It checks launcher replacement, topology, filters, depth, note-list navigation, real canvas drag versus click, camera controls, external file updates, reopening persisted filters, text contrast in all shipped themes, and compact layout. Captures live in `.impeccable/review/graph-*.png`. Tests do not touch the personal vault or focus the user's screen.

Limits: no attachment/unresolved nodes, directional arrows, custom node groups, exported images or force-settings panel. The 10,000-note unit workload validates topology construction, not a promise of arbitrary graph size or hardware frame rate.

Camera regression coverage in `tests/graph-camera.test.ts` also checks that keyboard panning survives tab reactivation/resizing and filter-triggered fitting replaces a previously saved manual camera. Automatic framing is persisted explicitly and recalculated for the reconstructed layout on reopen.
