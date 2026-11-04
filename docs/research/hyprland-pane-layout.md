# Hyprland references for predictable pane layout

Researched September 23, 2026. Behavioral research only; no upstream implementation imported. The working product contract remains [product-design.md §6 and the 0.2.92–0.2.94 corrections](../product-design.md), with implementation context in [pane-system.md](../pane-system.md).

## Revision and scope

Inspected Hyprland commit [`e368c13c27a42a173b9e08fa0bf413f9f7073187`](https://github.com/hyprwm/Hyprland/commit/e368c13c27a42a173b9e08fa0bf413f9f7073187), committed September 23, 2026 at 16:24:19 +02:00. Source was read from a temporary shallow clone. This is the exact source revision behind the findings, not a promise that current `main` behaves identically.

Current official documentation routes are [Dwindle layout](https://wiki.hypr.land/configuring/layouts/dwindle-layout/), [Master layout](https://wiki.hypr.land/configuring/layouts/master-layout/), and [Dispatchers](https://wiki.hypr.land/configuring/core/dispatchers/). The older unversioned `/Configuring/Dwindle-Layout/` and `/Configuring/Master-Layout/` routes should not be used. These wiki links track current documentation; implementation citations below are pinned.

## What upstream actually does

### Geometry belongs to the split tree

Dwindle stores a parent, two children, split orientation, ratio, rectangle, and target reference per node. Recalculation begins with the workspace rectangle and derives child rectangles recursively. A ratio of `1` means half for each child; the first child's fraction is `ratio / 2`. Targets receive the resulting rectangles. This gives layout intent an explicit home rather than recovering it from the currently rendered rectangles. [Node structure](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.hpp#L8-L25), [rectangle derivation](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.cpp#L28-L61), [workspace recalculation](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.cpp#L614-L627).

Orientation is not stable by default: recalculation can choose side-by-side or stacked placement from the parent's aspect ratio and width multiplier. `preserve_split`, `smart_split`, or `precise_mouse_move` suppress that automatic choice in the inspected implementation. For this editor, the useful reference is preserved orientation, because an ordinary resize must not reinterpret a deliberately arranged note layout. That last sentence is an application recommendation. [Source condition](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.cpp#L28-L42), [official configuration explanation](https://wiki.hypr.land/configuring/layouts/dwindle-layout/).

### Insertion and removal have local structural meaning

Insertion chooses a target, replaces it with a new parent, and installs the old and new targets as the parent's children. Removal promotes the deleted node's sibling into its parent's position and removes that now-redundant parent. Moving a target uses the insertion path with an optional focal point. These operations do not retain a removed leaf's former slot for later restoration. [Insertion](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.cpp#L67-L259), [move and removal](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.cpp#L262-L310).

### Resize identifies the boundary and compensates nested splits

Smart resizing walks upward from the target, matching split axis and which child lies beside the requested edge. It identifies an outer split and, when necessary, an intervening inner split. After changing the outer ratio, it recalculates the inner ratio using the original inner dimension. This compensation is the relevant reference for keeping the opposite edge stationary. It does not blindly scale every descendant in the affected direction. The code also suppresses movement on an axis when the target spans both workspace edges. [Boundary selection and compensation](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.cpp#L312-L398).

The inspected resize path clamps split ratios to `0.1–1.9`, equivalent to 5–95% of a parent. That is not a recursive minimum-size solver for our 180×140px pane requirement. A deeply nested leaf can still become too small with ratios inside that interval. The second sentence is an inference from the ratio calculation and our minimum-size contract, not a reported Hyprland defect. [Ratio clamps](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/algorithm/tiled/dwindle/DwindleAlgorithm.cpp#L370-L397).

### Tab selection, removal, and workspace visibility are distinct operations

A Hyprland group has one layout target. The target applies the same rectangle to its member windows. Selecting a member changes the active index and visibility; inactive members have input blocked and layout opacity zero. Selection does not remove and reinsert the group's tiling target. [Group target](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/layout/target/WindowGroupTarget.cpp#L23-L38), [selection](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/desktop/view/Group.cpp#L317-L342), [visibility](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/desktop/view/Group.cpp#L413-L432).

A special workspace is a separately toggleable workspace, called a scratchpad in the docs. Its toggle changes workspace visibility and the monitor's active-special-workspace reference; hiding it does not run Dwindle's leaf-removal operation. This is a useful separation of lifetime from visibility, but it is not the editor's requested behavior of hiding one group and reclaiming its area among the remaining groups in the same tree. [Official distinction](https://wiki.hypr.land/configuring/core/dispatchers/#special-workspaces), [toggle implementation](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/src/output/Monitor.cpp#L1470-L1564).

Master layout is a different policy: it gives one or more master windows a principal region and tiles other windows in a secondary region. Its configurable orientation and master fraction suit that policy. Our confirmed arbitrary mixed-content splits and content-independent toggle bindings make Dwindle's structural ideas the closer reference; this is an adaptation judgment, not an upstream recommendation. [Official Master layout](https://wiki.hypr.land/configuring/layouts/master-layout/).

## Recommended adaptation

The following are proposed engineering choices, not new confirmed product decisions and not claims that Hyprland already implements our pane-toggle behavior.

1. **Keep stable group identity separate from tab selection and visibility.** Preserve pane IDs, group IDs, selected tab, view state, and toggle bindings when hiding or resizing. A group's position or utility content must not define its identity. This follows our existing product contract and is reinforced by Hyprland's group-target boundary.
2. **Retain durable geometry intent while rendering a visible projection.** A hidden group should keep a reserved size or weight and its placement. Do not derive that remembered value from a zero-width rendered rectangle. A branch with no visible descendants contributes no space, hit targets, or minimum size; a branch with one visible descendant can render that descendant over the branch's area without permanently deleting hidden topology. Apply ancestor visibility when determining effective leaf visibility.
3. **Treat hide/show as an inverse pair until the user makes another layout change.** Hide/show at unchanged viewport size should restore exactly. Resizing or moving visible groups while others are hidden needs an explicit policy for preserving hidden placement and preferred size while retaining the intervening edits. Replaying a whole pre-hide snapshot would discard those edits. Ordinary removal/reinsertion would lose the hidden slot. Hyprland's special-workspace toggle does not answer this app-specific policy question.
4. **Resolve a resize edge geometrically before changing any sizes.** Ascend past splits whose outer edge is not the edge actually selected. At the owning split, affect only children touching that boundary. Within a parallel split, change the boundary-facing child and translate unchanged siblings as needed; within a perpendicular split, apply the edge change to each visible child touching it. Keep the opposite boundary and unrelated sibling dimensions fixed. This adapts the purpose of Dwindle's nested compensation to our existing multi-child grid, without requiring a binary-tree rewrite.
5. **Use a recursive capacity calculation for the same affected boundary.** Before previewing, determine how far both sides can move without violating visible descendant minima. Clamp once using the smaller capacity, then derive all rectangles from that clamped result. Hidden descendants are excluded from visible capacity, while their restoration metadata remains intact. If showing a hidden group cannot fit all minima, the behavior needs an explicit product decision instead of silent geometry corruption.
6. **Route native dividers, layout-mode handles, keyboard resize, and hide/show through the same geometry policy.** Preview and commit should use the same immutable starting layout and requested delta; canceled gestures should not update durable preferences. Dockview can continue to render and preserve mounted panels while the app owns these transformations.

## Local observations and validation targets

At inspection time, [geometry.ts](../../archive/electron/src/workspace/geometry.ts) reconstructed rectangles from serialized child sizes, stored a hidden node's size separately, and used proportional descendant resizing. [docking.ts](../../archive/electron/src/workspace/docking.ts) delegated hide/show directly to Dockview `setVisible`, whereas custom edge resizing applied a reconstructed layout. These are observations from static reading, not proof of the reported bug. The independent local reproduction should determine which changes are warranted.

Useful acceptance cases under the existing specification:

- With `A | B | C`, move B's right edge: A and B's left edge stay fixed, B grows by the allowed amount, and C gives up that amount. Repeat with same-axis splits separated by a perpendicular ancestor.
- Hide B, resize the surviving boundary, then show B: retain identity and selected tab; preserve the promised hidden size and the intended visible edit. Repeat in both hide orders with two independently bound toggles.
- Hide every descendant of a nested branch while another branch stays visible: no empty branch gutter, minimum-size contribution, focus target, or resize handle remains.
- Hide/show without other edits at the same window size: all visible bounds return to the initial bounds within pixel rounding tolerance.
- Resize to and beyond every visible descendant minimum, including hidden neighboring branches: no overlaps, gaps, nonfinite values, or change to the opposite boundary.
- Cancel after several preview updates and restart after a committed edit: cancellation restores the baseline; restart restores the committed layout and bindings.
- Check mounted editor identity, unsaved text, selection, scroll, and undo through each geometry operation using the existing pane integration harness.

## Source-use context

The inspected root [LICENSE](https://github.com/hyprwm/Hyprland/blob/e368c13c27a42a173b9e08fa0bf413f9f7073187/LICENSE) is BSD-3-Clause: redistribution is permitted subject to retaining copyright, conditions, and disclaimer; binary redistribution must reproduce those materials; endorsement using contributor names requires permission. No upstream code was copied into the application. Any future import must separately identify exact files, their notices and dependencies, and satisfy the repository's proprietary-product source-reuse requirement. This is a record of inspected license terms, not legal advice.


## Measured application failures (0.2.94)

The user clarified that the main symptom is: “hiding pane changes size of other panes unexpectedly.” Measurements below came from an isolated Electron app using a generated one-note vault, not the user's vault. Widths are CSS pixels; subpixel differences below one pixel are sash rounding.

| Sequence | Files | Note | Outline |
| --- | ---: | ---: | ---: |
| Initial | 239.3 | 795.3 | 299.3 |
| Hide Files | hidden | 795.5 | 539.5 |
| Show Files again | 239.3 | 795.3 | 299.3 |
| Hide Files, then Outline | hidden | 1336.0 | hidden |
| Show Files, then Outline | 239.3 | 555.3 | 539.3 |

Two distinct failures are demonstrated:

1. Hiding the leftmost group expands the far-right group, not its immediate neighbor.
2. Hiding that temporarily expanded group caches the expanded size as its return size. Showing both groups leaves the note 240px narrower. Hiding/showing in the reverse order produced different final widths despite the same final visible groups and viewport.

The causal path is direct: `PaneWorkspace.togglePane` calls `group.api.setVisible(show)`. In the installed **Dockview 8.3.1** `Splitview.setViewVisible`, the current size is cached on hide; `distributeEmptySpace` iterates from the last child toward the first (with priority exceptions), not by proximity to the hidden group. Thus default right-side hiding happens to look correct, while left-side hiding exposes the mismatch. These methods were inspected in the installed `node_modules/dockview-core/dist/package/main.cjs.js`: `ViewItem.setVisible` near line 759, `Splitview.setViewVisible` near line 1005, and `distributeEmptySpace` near line 1216. The installed version, rather than the moving upstream main branch, was used for diagnosis.

Reproduce with:

```sh
npm run build
node archive/electron/scripts/research-pane-visibility.mjs --check
```

The explicit `--check` mode is **expected to fail on 0.2.94** at “Hiding Files must not resize the nonadjacent Outline pane.” Without the flag it records observations and completes. It also records window shrinking while a group is hidden. The fixture app and vault are cleaned up afterward; a JSON observation file is written under `/tmp`. This diagnostic is not part of the green default test suite and is not a shipped fix.

### Nested edge resize failure

A separate pure-geometry reproduction used this tree, with a 1200×800 root:

```text
horizontal
├─ vertical (800 wide)
│  ├─ horizontal (400 high): A 400 | B 400
│  └─ C (800 wide, 400 high)
└─ D (400 wide, 800 high)
```

Resizing B's right edge +100px changed A from 400 to 450px and moved B's left edge from x=400 to x=450. B became 450px wide instead of 500px; C correctly grew to 900px and D shrank to 300px. This is the proportional `resize()` behavior in our geometry module: changing an ancestor's width scales every descendant. A focused assertion that B's left edge stays at 400 failed with an actual value of 450. The temporary test was removed after recording the fixture and result here.

### Why the existing checks missed this

The sidebar integration check predominantly hides the far-right default tool group. The toggle-target check verifies visibility, identity and bindings, but not all other groups' rectangles after multiple toggle orders. Existing edge checks cover flat neighbors and a perpendicular split without the intervening same-axis descendant shown above. Those cases all pass while these two broader invariants fail.

## Proposed implementation order and decisions

This is a recommendation for the next implementation, not an assertion that the app has already changed.

1. **Own hide/show geometry in the workspace layer.** Keep durable group slots and preferred allocation independent of displayed dimensions. Derive each visible layout from that model and the visible-group set so hide order cannot poison preferences. In a flat row, offer freed space to the immediate next visible sibling, then the previous one; when an entire nested branch disappears, apply that rule at its nearest surviving ancestor. Recompute from intent instead of repeatedly mutating the last temporary projection. This explicitly adapts our existing adjacent-closure policy to reversible hiding.
2. **Separate user edits from derived expansion.** Only an explicit divider/keyboard/layout-mode resize changes durable size preferences. Ordinary hide/show and renderer measurements do not. Preserve hidden allocation and keep edits made while hidden; never restore a whole obsolete pre-hide layout snapshot. Specify how a resize between visible neighbors spanning hidden slots maps back to their preferred sizes before implementing it.
3. **Fix nested boundary propagation.** Identify the actual split owning the selected boundary; change boundary-facing descendants and preserve others rather than proportionally scaling the whole branch. Compute min-size capacity over the same affected descendants before preview and commit.
4. **Converge every entry point.** Hide/show buttons, Show hidden pane, reopening a tool, layout-mode handles, keyboard resize, pane-menu resize, and ordinary dividers must all use the same policy. Currently some use custom geometry and others directly mutate Dockview. Keep Dockview initially for tabs, mounting, rendering and accessibility; replacing the rendering library is not justified by this research alone.
5. **Gate the change on invariants.** Test every hide/show permutation on flat and nested trees, resize while hidden, restart, and viewport changes. Check unaffected boundaries, full coverage/no overlap, finite dimensions, visible minima, hidden identity/bindings, focus, document DOM, selection, scroll and undo. Use seeded randomized action sequences in addition to the concrete failures above.

An unresolved product case is a viewport too small to show every group at its minimum size. Recommendation: preserve the hidden group's preferred allocation, clamp display sizes only when feasible, and otherwise leave the requested group hidden with a clear “not enough room” message. This behavior needs a deliberate decision; it must not emerge accidentally from Dockview clamping. A future small-window overflow policy can replace it without changing the durable layout model.

Scope of this turn: primary-source research, local reproduction, and an implementation proposal. Application behavior and packaged version remain 0.2.94.

## Implementation follow-up (0.2.95)

The user requested implementation after this report. Durable sizing, adjacent visibility projection, nested boundary propagation, and shared resizing/visibility entry points are now implemented; see [pane system](../pane-system.md#reversible-visibility-and-shared-resizing-0295). The original `archive/electron/scripts/research-pane-visibility.mjs --check` regression now passes. The maintained `npm run test:pane-sizing` additionally checks resizing while hidden and restoration across restart. The tables above remain the historical 0.2.94 evidence. No upstream implementation was copied.
