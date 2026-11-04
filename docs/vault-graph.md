# Vault graph

Version 0.2.168 adds a graph applet to Applets → Explore and the pane tools menu. Launching replaces the initiating New tab. The graph supports the normal workspace's splitting, moving, maximizing, closing and restoration.

## Interaction

- Circles are notes. Larger circles have more connections in the displayed graph. Hover highlights direct connections; labels are collision-limited and become denser when zoomed in.
- Click a circle to open its note. Command/Ctrl-click opens in the background. Shift-click focuses a neighborhood. Drag a circle to reposition it, or drag the background to pan.
- Scroll or use +/− to zoom. Arrow keys pan a focused canvas (and `h` `j` `k` `l` in Vim mode, November 3, 2026, where `f` labels the most connected nodes in view and typing a label opens its note); `0` and Fit frame the graph. Escape cancels a pointer gesture.
- Filter notes by title/path. Tags adds tags without a Markdown note as square nodes; clicking these explores their neighborhood without creating a page. Tags backed by actual notes retain the app's normal page-reference semantics even when this option is off.
- Unlinked notes includes disconnected nodes. Around a note, select one, two or three connections of depth, or Whole vault to return.
- Show note list provides keyboard-accessible open/explore actions, ordered by visible degree then title, in pages of 40. In very narrow panes the list takes the available body width when open.
- Filters, local focus, and camera use ordinary pane state and survive restart. Temporary manual node positions and list visibility are session-only.

## 3D view (0.2.211)

The **2D / 3D** switch in the graph header chooses the view for that pane; the choice survives restart. Both views share the same filters, tags, unlinked notes, neighborhood depth and note list. Notes are spheres and tags without a note are cubes; size still follows connections, and distant parts of the graph fade into the background.

- **Crosshair:** a small crosshair sits at the centre of the view. A ray cast from it into the note meshes picks the note it covers (tiny notes a few pixels off still count). Only notes within reach can be aimed: about two and a half resting link lengths, a little further for larger notes, and the nearest note along the ray blocks those behind it. Aiming lights only that note and names it under the crosshair; nothing else changes.
- **Mouse look and selection:** clicking the view captures the mouse (pointer lock); moving the mouse then steers the crosshair. While captured, a click selects the aimed note: the rest of the graph dims and its connections are highlighted until you select another note or click empty space. Double-click opens the aimed note in a window (below), Command/Ctrl-click opens it in a background tab and stays captured, and Shift-click explores its neighborhood. Escape releases the mouse. Clicking before the mouse is captured never selects or opens a note.
- **Fly:** W and S fly toward and away from the crosshair, including up or down when you look up or down; A and D strafe; E or Space rise and Q sinks; Shift goes three times faster. The wheel also flies along the crosshair. Motion eases in and out, and speed scales with the size of the graph.
- **Keyboard:** without capturing the mouse, arrow keys turn the crosshair and Enter opens (or explores) the aimed note.
- **Overview:** `0` or Fit flies back to a view that frames most of the graph; outlying unlinked notes may sit outside it. `+` and `−` step forward and back. Until you move, the overview follows the settling layout.
- **Note windows:** double-click (or Enter) opens the aimed note as a window floating in the graph, 120 units in front of you, and frees the mouse so you can use it. The window is the app's own editor on the same shared draft as a tab: scroll, edit, use properties and links, and autosave, conflicts and other views of the note behave as they do in panes. It stays where it opened while you fly and turns to face you. Its title bar has **Open in a tab** and **Close**. A note link clicked inside a window opens that note as another window beside it (Command/Ctrl- or Shift-click opens a tab instead); PDFs and books open in tabs. Clicking the graph outside a window captures the mouse again. While the mouse is free and a window is open, the crosshair and its hints are hidden. Windows last for the session and close when the pane leaves 3D.
- The 3D layout is looser than the flat one: links rest at 150 units (65 in 2D), notes repel more strongly and keep more room around them, leaving space to fly between them.
- Nodes cannot be dragged in 3D. The 3D camera is saved separately from the 2D one.

## Architecture and boundaries

`src/graph/model.ts` creates an undirected, deduplicated graph using the same page resolver as note navigation. Wiki/Markdown links, aliases, page-backed tags and heading/block fragments map to note nodes. Self links, ambiguous/unresolved links and attachments are omitted. Excluded Markdown literals follow the existing reference index. This is a note graph, not a block graph, and does not add another authoritative data store.

`projection.ts` takes indexed catalog metadata plus existing background draft analysis, strips reference excerpts and offsets, and reuses the previous projection when graph-relevant data is unchanged. Ordinary prose edits do not restart the layout. Catalog and filter requests are coalesced; hidden graphs stop processing catalog changes and pause simulation/painting. Worker messages have version checks and workers are terminated when their pane/vault is disposed.

`graph.worker.ts` builds topology and runs D3's force layout off the renderer thread. Canvas paints bounded labels and batches edges; no per-node DOM element is created. `GraphCanvas` owns pointer capture, hover, camera, theme updates and resize behavior. An explicit Fit view adapts to resizing until manual pan/zoom overrides it.

The 3D view is `space.ts` (three.js), loaded only when a pane chooses 3D so the flat graph and app startup don't carry it. The same worker runs the layout with d3-force-3d instead of d3-force when a build asks for three dimensions; the flat layout is unchanged. Nodes are two instanced meshes and edges one line buffer; note windows are React portals into elements that three's CSS3D renderer places in the same world, above the WebGL canvas. They face the camera so the editor stays flat to the screen, which keeps CodeMirror's click and caret mapping exact, and open sized at one CSS pixel per screen pixel for sharp text. and names are painted on a 2D canvas overlay with the same collision-limited labelling as the flat graph, so there is still no per-node DOM. Theme colors are resolved by the browser, then applied to materials, fog and background. Hidden panes stop rendering and release mouse capture, and closing the view releases its WebGL context immediately. If WebGL can't start, the pane says so and offers the 2D graph. Mouse capture needs Electron's `pointerLock` permission: the main process grants it to the app's own window and still denies every other permission request. If the system refuses capture (for example, clicking again right after Escape), the pane says so.

Behavior reference: [Obsidian Graph view](https://obsidian.md/help/plugins/graph), consulted September 25, 2026. No Obsidian or Logseq implementation code was copied. D3 modules retain their license notice in THIRD_PARTY_NOTICES.md.

## Validation

`npx vitest run tests/graph.test.ts` covers alias/path/fragment resolution, duplicate/self/literal exclusion, ambiguous and absent destinations, tag-page semantics, bounded neighborhoods, filter counts, invalid camera state, unchanged prose projections and a 10,000-note ring graph.

`npm run test:graph` uses a temporary vault in a hidden Electron test window. It checks launcher replacement, topology, filters, depth, note-list navigation, real canvas drag versus click, camera controls, external file updates, reopening persisted filters, text contrast in all shipped themes, and compact layout. Captures live in `.impeccable/review/graph-*.png`. Tests do not touch the personal vault or focus the user's screen.

`npm run test:graph-3d` switches a temporary vault's graph to 3D and checks that it paints, flies with W, shows a crosshair, raycasts the aimed note, stops aiming notes out of reach, does not open a note when a click only captures the mouse, opens the aimed note in a window with Enter, edits it there and sees the edit autosaved, scrolls the window, opens it in a tab, closes it, captures and releases the mouse where pointer lock is available, persists the view across restart, follows themes and returns to 2D. Captures: `.impeccable/review/graph-3d*.png`. `tests/graph-camera.test.ts` also validates restored 3D cameras.

Limits: no attachment/unresolved nodes, directional arrows, custom node groups, exported images or force-settings panel. The 10,000-note unit workload validates topology construction, not a promise of arbitrary graph size or hardware frame rate.

Camera regression coverage in `tests/graph-camera.test.ts` also checks that keyboard panning survives tab reactivation/resizing and filter-triggered fitting replaces a previously saved manual camera. Automatic framing is persisted explicitly and recalculated for the reconstructed layout on reopen.
