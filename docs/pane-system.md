# Pane foundation — 0.2.1

The requirement in product-design.md §6 is one mixed-content workspace. Notes, Files, Search, Bookmarks, and Recent Files now use the same tabs, groups, nested splits, resizing, maximize, and restoration. This is the foundation for future conversations, readers, terminals, and annotations; those features are not implemented by this release.

## Boundaries

- `workspace/panes.ts` defines a pane descriptor: feature kind, optional resource identity, and serializable view state. Each instance has a UUID. A pane ID survives moving, rearranging, and restarting; two views of a note have different pane IDs and the same vault-relative resource path.
- `workspace/registry.tsx` maps kinds to icons and feature renderers. A renderer receives its ID, descriptor, visibility, and workspace services through `PaneContext`. Feature code does not import docking APIs or use a group's position as a source reference. Unknown kinds retain their descriptor and show an unavailable view.
- `workspace/docking.ts` owns placement and workspace actions. It translates open, split, move, close, maximize, and reset commands into Dockview operations. `workspace/geometry.ts` plans split, move, and close geometry. `workspace/drop-preview.ts` uses that plan for both the drop highlight and commit. Dockview 8.3.1 is pinned and MIT licensed. It renders the nested grid, handles sashes and native pointer hit testing, and reuses mounted panels when applying the planned layout. It does not own document content, file operations, or close policy.
- `use-workspace.ts` owns one shared in-memory draft per resource and the existing host API boundary. Duplicate views read and edit that draft; save/conflict status is shared. Closing a duplicate preserves its draft. Closing the final view of a dirty resource asks before discarding it. Vault switching and application closing retain their existing protection.
- `editor/shared-draft.ts` maps changes from another view into CodeMirror without adding them to that view's undo history. Local undo remains local to each view and is mapped across intervening remote edits. An entire file replacement is reduced to its changed range so unrelated history/caret positions survive.
- Explorer preferences are shared once per vault. Query, folder scope, and other view state belong to each Search pane, so splitting a search does not couple later queries.

Document baseline and draft content live outside layout JSON. Moving a view never changes a note path, future working directory, or explicit source relationship. Future feature adapters should store their own resource IDs and explicit context references; derive neither from the active group nor neighboring views.

## Behavior

Each group has at most one replaceable clean note preview. Double-clicking, editing, dragging, or explicitly moving a pane keeps it. A note link opens in the originating note's group. Explorer/search navigation uses the most recently active note group, creating a group when needed. Already-open destinations are reused within that group; other groups can show independent views of the same file. Modified-click/background rules remain unchanged.

Drag a tab along the strip to reorder, onto another strip to move, or onto a content edge to create a split. **Split right/down** duplicates the view; **Move to new split** relocates it. Kept tabs are not locked against movement. Empty groups disappear; the adjacent region absorbs their space while unrelated sibling sizes stay fixed. Impossible self-splits, unchanged arrangements, and splits below 180×140px are rejected without a preview. Content and outer-edge highlights account for the source group disappearing, rather than showing a fraction of stale target bounds. Restore a maximized pane before dragging it into another arrangement. Dragging and rearranging retain the mounted editor, its selection, history, and scroll. **Reset pane arrangement** consolidates existing views without closing them or discarding their drafts.

Every group has **Maximize** and **Pane actions** controls. Menus provide split, move, reorder, resize, and close actions without requiring a drag. The titlebar **Workspace views** menu reopens tools and resets the arrangement. Narrow navigation groups show icon tabs; note content wraps within its pane and keeps the established 700px maximum measure.

| Shortcut | Action |
| --- | --- |
| Command/Ctrl-Backslash | Split active view right |
| Shift-Command/Ctrl-Backslash | Split active view down |
| Shift-Command/Ctrl-M | Maximize/restore active group |
| F6 / Shift-F6 | Focus next/previous group |
| Command/Ctrl-W | Close active pane |
| Shift-Command/Ctrl-Enter | Keep active preview |
| Command/Ctrl-K | Open/focus Search |

In the native app these keys and the rest live in the shortcut registry ([keymaps.md](keymaps.md)). Since November 3, 2026, ⌥⌘ arrows focus the pane in that direction, ⌃⌘ arrows resize it, ⌥⇧⌘ arrows swap it, and ⇧⌘W closes a whole pane; ⌃⌘= (⌃W = in Vim mode) equalizes every split ([keymaps.md → Panes](keymaps.md#panes)).

## Persistence and recovery

A versioned, per-vault workspace preference stores pane IDs, resources, view state, group order, active views, and nested split sizes. The decoder checks structure, duplicate/stranded pane identities, finite sizes, and bounded depth/count before passing a clean layout to the geometry engine. Unreadable layout preferences fall back to a usable initial arrangement. Missing notes retain a retryable pane instead of silently disappearing. Existing 0.1.10 tab preferences migrate when no pane layout exists.

Explicit saves remain authoritative. Layout restoration is not unsaved crash recovery, a local revision store, or sync. Selection/undo are retained in mounted views during the session; the layout stores view mode and resources, not CodeMirror history across launches. The workspace also remembers tool-column widths while the final note is closed, restoring the chosen width when a note reopens. Maximize is temporary. Detached windows are deferred as specified.

The existing Electron/Effect host boundary is unchanged. No T3 implementation was imported in this increment; the previously inspected reference remains commit `371b52d9dad76876f84609a4cd0f80eaa757b69c` (see version-0.1.md). Dockview licenses are included in THIRD_PARTY_NOTICES.md.

## Validation

`npm run test:panes` uses a temporary synthetic vault and an isolated desktop process. It exercises shared drafts and mapped undo, origin-group link navigation, native pointer docking across groups and at edges, mounted editor identity, tool-pane splits, resizing, maximize/restore, keyboard group focus, final-view close protection, restart, independent view state, and reset without changing pane identities. Layout decoder and shared-draft behavior also have unit coverage. Existing link, explorer, editor, and file-service checks remain regression gates.

Completed September 21, 2026: 61 unit tests and the type/build gates passed. The final packaged Apple Silicon app passed the pane workflow. Tabs/links, explorer, desktop editing/conflict recovery, live preview, table editing, and Properties regressions passed in isolated fixtures. The fresh finish review returned ship at the pane-foundation scope. No VoiceOver session or large-vault stress benchmark was performed.

### 0.2.1 geometry regression

The original fixture reproduced a false half-pane preview for a sole tab dropped onto itself and a Files column expanding from 239.5px to 689.5px after splitting/closing notes. The cause was separate preview/move logic combined with Dockview's equal sibling redistribution during group creation/removal. The app now computes a complete prospective layout and applies it using `reuseExistingPanels`, preserving mounted editors and draft ownership.

`npm run test:pane-geometry` measures native drag previews against committed group bounds for source collapse, multi-tab tool moves, and outer workspace edges. It also checks invalid self/minimum-size targets, tab-strip merges, nested closes, user resizing, and closing/reopening the final note. Pure geometry checks exercise nested normalization, valid persistence data, identity retention, and repeated moves. Existing pane integration checks remain the editor-identity and undo regression gate.

Validated September 21, 2026: 67 unit tests, type checking, and packaging passed. The packaged 0.2.1 app passed both the geometry regression and the complete pane workflow. Tabs/links, explorer resizing/restoration, and desktop editing/conflict checks also passed. The reproduced Files width remains 239.5px before and after the split/close sequence.

## Outline tool (0.2.22)

`OutlinePane` registers through the same pane registry as Files and Note. `NoteViews` tracks the last focused note pane identity and its visible source position independently from the file's shared draft and the pane group's navigation history. Editor and reading views report viewport positions without moving the caret. Outline navigation sends a one-shot full-source position to the chosen NotePane; NoteDocument maps it past YAML for rendered-body views. Markdown syntax trees supply headings and exclude code/frontmatter. Duplicate headings retain distinct source positions and hierarchical folding identities.

`dockRightTool` reserves width from adjacent content rather than rescaling the entire workspace. The sidebar opens once on upgrade and on fresh vaults; deliberately closing it survives restart. Reopening uses the last closed width. Outline state travels with the pane and persists in normal layout storage. The existing split operation now leaves the source group's selected note in place while making its duplicate in a new group. No plugin source was reused; the visual/behavior reference was Quiet Outline 0.5.12 in Obsidian 1.13.7, inspected September 22, 2026.

## Trailing header drop (0.2.49)

The native pointer regression reproduced a visible insertion marker after the last tab with no pane move on release. In Dockview 8.3.1, void-header preview emits `header_space`, but the drop carries `tab` because its index is the tab count. The former application handler only searched for a tab under the pointer on a `tab` event, then vetoed the drop when none existed. The common preview/drop target resolver now recognizes the actual void-header bounds in either event variant. It preserves the existing precise insertion marker, planned cross-group geometry, native same-group reordering, and rejection of no-ops.

`npm run test:tab-tail-drop` uses real mouse drags in an isolated vault and checks the previously failing end insertion, removal of an emptied source group, multi-tab sources, within-group end reordering, Escape cancellation, no-op preview suppression and sidebar width preservation.

Validation: the regression failed before the fix and passed afterward. The production build, existing sidebar drag suite, and pane geometry suite passed. The latter confirmed the unrelated sidebar remains 239.5 px before and after note-pane closure. Temporary event tracing was removed.

## Reversible visibility and shared resizing (0.2.95)

`workspace/sizing.ts` separates durable split allocations from the displayed grid. A hidden group retains its slot and weight. Its immediate next visible sibling absorbs the vacant display space, falling back to the previous sibling; when a whole branch is hidden, its parent applies the same rule. Projection always starts from preferences, so hiding Files and then Outline cannot save Outline's temporary expansion as its new desired width. The validated `sizingIntent` preference accompanies the existing serialized layout; older layouts infer reservations from their cached hidden sizes. This cannot reconstruct preferences already lost by an older version.

Explicit size edits update preferences using the difference between the pre-edit and requested displayed layouts. Hidden weights stay unchanged. One clamp covers the entire nested edit, reserving room for hidden siblings and respecting visible minima; window size changes and rendering-rounding differences do not overwrite preferences. On restoration at a smaller viewport, displayed sizes can be constrained while the preferences remain intact. Showing an additional pane is refused if its visible minima cannot fit. Ordinary window shrinking below the minimum of an already-visible arrangement still follows the existing Dockview overflow behavior.

`geometry.resizeGroupEdge` changes only boundary-facing descendants. A perpendicular branch shares the changed boundary across its children. A parallel branch changes the boundary child while leaving its siblings fixed, until that child reaches its minimum; then the next sibling gives way, and so on (0.2.199). The same applies to siblings beside the divider, so a move stops only when every pane on that side is at its minimum. Growth goes to the pane beside the divider. `workspace/resize.ts` intercepts native divider pointer input and uses that same plan for preview and commit. Escape, blur, pointer cancellation and window resizing cancel the gesture. Layout-mode edges, Alt+arrow controls and menu resize commands use the same path. The existing Dockview renderer still supplies sashes, tabs, panel mounting and native hit testing.

Visibility changes choose a surviving active group before rendering, avoiding an active hidden pane being automatically revealed by the renderer. The two configured toggle buttons, layout-mode Show, and reopening an existing tool share the same visibility operation.

Validation: `npm run test:pane-sizing` covers all two-toggle permutations, nonadjacent width stability, native resizing while hidden, cancellation, mounted editor identity, restart while hidden, layout-mode Show and window resizing. `tests/pane-sizing.test.ts` additionally covers full hidden branches, nested horizontal/vertical edges, minimum clamps with hidden reservations, metadata changes, preference round trips and seeded repeated action sequences. Existing pane geometry, layout editing, configurable toggle, sidebar and pane workflow checks remain regression gates. Research provenance and the original failing measurements are in [the Hyprland report](research/hyprland-pane-layout.md).

Validated September 23, 2026: type checking, production build and all 262 unit tests passed. The sizing regression passed against the packaged 0.2.95 macOS app, including complete hidden nested branches across restart. Pane geometry, layout editing, configurable toggle targets, sidebar restoration and the full pane workflow passed in isolated temporary vaults. The older pane workflow fixture was corrected to explicitly close unused tools, target the Files divider by geometry, account for the ribbon width, and check the current save-before-close contract. No real vault content was modified by these checks.


## Destination-aware tab merges (0.2.96)

The source-removal helper previously always gave an empty group's space to its next visible sibling. For a middle note merged leftward, that expanded the unrelated right tool branch. Center merges now pass their destination to source removal. The receiving sibling branch grows toward that destination, and siblings are repositioned without changing their dimensions. Parallel descendants outside the receiving path retain their sizes; perpendicular descendants share the expanded boundary. If the destination is outside the local split, the existing local vacancy rule remains necessary to preserve rectangular tiling. Source groups with remaining tabs keep their geometry. Close and edge-drop callers keep their existing vacancy policy.

`npm run test:pane-merge` builds the screenshot's two-note-plus-stacked-tools arrangement in an isolated vault, performs a real tab-strip drag, and checks that the destination absorbs the source while both tools keep their bounds. It also checks mounted editor identity and restored geometry after reload. Unit regressions failed on the original implementation and cover both orientations, nonadjacent destinations in both directions, whole-group moves into nested destinations, occupied sources, and the sizing-intent reconciliation path.

Validated September 23, 2026: all 268 unit tests, type checking and production build passed. The new merge regression passed against the packaged 0.2.96 macOS app, including restoration and mounted editor identity. Existing pane geometry and reversible sizing desktop suites passed. All desktop checks used temporary vaults.


## Maximized header hit regions (0.2.97)

A hidden Files group below Calendar retained a mounted header with a full-width rectangle at y=0 while Calendar was maximized. The chrome observer classified that stale rectangle as a visible top-row header, so its later native drag region covered Calendar's Restore button. DOM hit testing still found the correct button, while a native center click did nothing. The observer now gates all title-row classes on group visibility and the currently maximized group. It retains the existing layout/maximize/resize updates and mounted panel state.

`archive/electron/scripts/test-pane-maximize.mjs` reproduces the stacked arrangement, hides Files, maximizes Calendar and asserts that only Calendar registers a drag region. That assertion failed before the fix. The suite checks the full restore target, repeated restoration and Calendar/hidden-Files state. `MAXIMIZE_NATIVE_REVIEW=1` pauses for a native coordinate click and confirms restoration before continuing. Native center input reproduced failure before the fix and succeeded afterward in the isolated test app.

Validated September 23, 2026: type checking and production build passed; the maximize regression passed on packaged 0.2.97. The window chrome suite also passed, including maximize/restore, resizing and sidebar controls. Native center-click verification used the isolated development build with the same compiled fix.

## Fast divider dragging (October 2, 2026)

Macklin reported that resizing panes lagged in a full layout (a note group with a dozen tabs, a chat, Calendar and a terminal) and asked that it "never produce any significant lag". Profiled in a hidden window with that layout, each pointer move cost about 30 ms: the custom boundary policy (`resizeGroupEdge`) was applied by rebuilding Dockview from JSON on every move, which re-created every group's tabs and panels and made each pane re-render.

- During a drag, `PaneWorkspace.resizeInPlace` writes the planned sizes straight into Dockview's split views (each branch's sizes and proportions), then lays out from the root once. The boundary policy is unchanged; releasing still renders the final layout in full and saves it. If the tree's shape or visibility differs from the plan, it falls back to the full render. This uses Dockview 8.3.1 internals (`gridview.root`, `splitview.viewItems`), so check it when upgrading Dockview.
- Editor preview blocks (tables, callouts) keep their measured heights while the width changes, and are measured again 150 ms after it settles (`src/editor/block-layout.ts`).
- The terminal fits itself at most every 100 ms during a drag, and again at the final size; the chat minimap measures at most once a frame, and not at all when there is no room to show it.

Result in the same layout: the drag's own script work fell from about 600 ms to about 20 ms over 40 moves, leaving about 3 ms each of layout and paint per move. The remaining cost is Dockview positioning its always-rendered panels (about 2 ms per frame).

- **The terminal jumped when its divider was dragged** (reported the same day). The workspace remembers each pane's intended size, to restore hidden panes, separately from the layout on screen. In Macklin's saved workspace the terminal was 299.5 px tall on screen but remembered as 463 px. A drag is planned from the remembered sizes, so the first movement snapped the terminal up about 160 px. Planning now first aligns the remembered sizes with the screen when they disagree, treating the difference as a resize (`src/workspace/sizing-align.ts`), and so does saving the finished drag. How the two drifted apart wasn't found. `tests/pane-sizing-drift.test.ts` replays that workspace, reduced to geometry and pane kinds: the jump without aligning, and with it a terminal that follows the pointer while the other column stays put.

Validation: `npm run test:pane-sizing` and `npm run test:pane-geometry` pass. `npm run test:panes` fails at "Restore panes" after Maximize: the practice pane keeps its maximized width. It fails the same way with the in-place resize and the other changes from this day switched off, so it predates them.

## Compact menus, submenus and closing icon tabs (October 3, 2026)

Macklin asked to "overhaul how we do all the context menus in the entire app": they should be more compact, and the pane menu "take[s] up everything", so it needed submenus or a better strategy. He also said "there is no easy way to close minimized versions of tabs".

- **Every menu is compact.** Context and overflow menus share `ExplorerMenu` (`src/components/ExplorerMenu.tsx`). Its rows are now 26 px with 12.5 px text and 14 px icons, with tighter separators. Shortcuts are plain muted text on the right.
- **Submenus.** `MenuSubmenu` puts a group of related commands beside its row.
  - It opens on hover after 120 ms, on click, or with →; ← and Escape return to the row. It flips to the left when there's no room on the right.
  - A row can show the current value, such as **View · Live preview**.
  - Moving from one submenu row to another opens the second and keeps it open (fixed October 3, 2026). The first row's close, scheduled when the pointer left it, used to fire after the second had opened and shut it. A close now applies only to its own submenu.
  - Arrow keys stay within one level. Clicks inside a submenu count as inside the menu.
- **The pane and tab menu** went from about 30 rows (taller than the window) to about 15:
  - The note's **View** submenu (Live preview, Reading view, Markdown source), then Insert template, Save and Reveal in Files.
  - Keep open (for a preview tab), Split right, Split down, Maximize pane.
  - **Move ▸**: tab left or right, to a new split right or below, to another pane, and the directional Swap pane and Move pane rows.
  - **Resize ▸**: Wider, Narrower, Taller, Shorter.
  - Close tab, plus the new **Close other tabs** and **Close tabs to the right**, then Delete note at the bottom.
  - The note's own ⋯ menu uses the same View submenu.
- **Other long menus:**
  - The Files menu's two copy-path commands are a **Copy path** submenu.
  - The note body's menu groups the three copy-block commands as **Copy block** and its fold commands as **Fold**.
- **Closing icon-only tabs:**
  - Hovering an icon tab shows a small close badge in its corner. Clicking the tab elsewhere still selects it, and middle-click still closes it.
  - **List tabs** now also appears when tabs shrink to icons ("active" and "icons" modes, with more than one tab), not only when they overflow. The tab-strip planner reserves its room, so tabs never clip.
  - Each row of the list has a close button, and the list stays open while you close tabs from it: its open state is kept outside the header, which Dockview rebuilds when a tab closes. It ends with Close other tabs.

Validation:
- `npm run test:context-menus` (hidden window):
  - the pane menu is under 460 px tall;
  - submenus open beside the menu on hover, stay open when the pointer moves from one submenu row to another, and work with → and ← from the keyboard;
  - View shows the current mode and switches it;
  - icon tabs close by their badge, from the list, and with Close other tabs.
- `tests/tab-strip.test.ts` covers the planner reserving List tabs.
- The desktop tests that click menu items were updated for the submenus and the "Close tab" name: pane, geometry, placement, tab move and close, folding, fold depth, delete note, navigation, explorer and the shared `archive/electron/scripts/note-actions.mjs`.
- Tests still failing for unrelated, older reasons:
  - `test-panes`: Restore after Maximize.
  - `test-explorer`: a "New note in inbox" item that no longer exists.
  - `test-delete-note`: a Trash error message.
  - `test-tabs-links`: expects block IDs to be shown in Reading view.
