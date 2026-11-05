# Workspaces and tab unloading

Requested October 3, 2026: "the idea comes from Zen-style workspaces, and also stale tab unloading from memory (chrome/firefox do this) … it can be an icon in the ribbon (active workspace -> hover -> shows active + all -> click to swap to different workspace)."

## Workspaces

Modelled on [Zen Browser's workspaces](https://docs.zen-browser.app/user-manual/workspaces): separate sets of tabs, each with a name and an icon, switched from the sidebar or with shortcuts ([Zen shortcuts](https://docs.zen-browser.app/user-manual/shortcuts)). Zen's Essentials (tabs shared across workspaces), containers and per-workspace themes aren't included.

- **The ribbon button** shows the active workspace's emoji, or the first letter of its name. Hovering lists every workspace, with the active one checked; clicking one switches to it. Added to the bottom group of the ribbon, as in Zen.
- **Each workspace has its own panes:** tabs, splits, sizes, and which tools are open. Switching saves the current layout and restores the other's. The layout from before workspaces is the **Default** workspace, which can't be deleted.
- **Creating:** "New workspace" asks for a name and an emoji, with 12 suggestions or any emoji you type. A new workspace starts with Files and a new tab.
- **Managing:** each row has move up, move down and edit (rename, change the emoji, delete). Deleting a workspace closes its tabs and returns to the one before it.
- **Shortcuts:** ⌃⌥Q goes to the previous workspace and ⌃⌥E to the next, wrapping around, as in Zen (Alt+Ctrl+Q / E).
- **Terminals in other workspaces keep running.** Their output is there when you come back. A deleted workspace's terminals end.
- **Storage:** workspaces are kept per vault on this device, like the layout (`workspaces:v1:<vault>` in local storage). Each workspace's layout is stored under its own key; Default keeps the vault's original key, so nothing moves.
- **Implementation:**
  - `src/workspace/workspaces.ts` holds the store and scopes.
  - `WorkspaceSwitcher.tsx` is the ribbon button and list.
  - `PaneWorkspace` takes a `scope` for its layout keys.
  - `App.tsx` remounts the pane host under the active workspace's scope.

- **Moving a tab to another workspace:** the tab menu's Move ▸ To workspace lists your other workspaces. The tab leaves this one and joins the main pane of the one you chose, behind its current tab; you stay where you are. A note is saved first, as when closing it, and a moved terminal keeps running. Moved tabs wait in local storage (`workspace-incoming:v1:<scope>`) until that workspace opens.
- **The list opens on the current workspace** (fixed October 3, 2026). It used to focus the first one: Base UI focuses the popup itself when hovering opens it, so the switcher moves that focus to the current workspace's row. It never takes focus from elsewhere.

## Instant switching (October 3, 2026)

Macklin asked to make switching "feel instantaneous". Switching used to tear the workspace down and build the other: 85–150 ms of script work for a workspace of 13 notes. Each workspace now has its own pane host. Every one you've visited stays mounted, hidden, and the others are prepared one at a time when the app is idle after launch. Switching only changes which one shows. On the same workspace it now takes about 20–30 ms of script work and 15 ms of style and layout, within one or two frames.

- **What the hidden ones do:** a hidden workspace's panes count as hidden. They don't take focus, they don't set the app's current note, and their tabs unload after the usual time. The tabs a prepared workspace will show are built while the app is idle, so they're ready when you switch.
- **Scroll positions are kept:** the workspaces stay in the order they were first built (fixed October 3, 2026). They used to be reordered by recent use, which moved their elements in the page and sent every chat and note in them back to the top.
- **Tab lists open one at a time** (fixed October 4, 2026, 0.2.214). Every mounted workspace has its own dock, and their group ids repeat. Opening a pane's tab list (the ⌄ in its header) used to open the list of the same-numbered pane in each hidden workspace as well, pinned to the window's corner. The open state is now kept per dock (`PaneHost.tsx`), and `archive/electron/scripts/test-workspaces.mjs` covers it.
- **Limits:** up to six workspaces stay mounted; the least recently used beyond that are unmounted, saving their layout.
- **Moving a tab:** a tab moved to a mounted workspace goes straight into it.
- **Deleting:** a deleted workspace's terminals end once its panes have gone.
- **How it's built:**
  - `App.tsx` stacks the hosts in `.workspace-stack`, with hidden ones under `visibility: hidden` and `inert`.
  - `PaneHost` takes `shown`.
  - Pane resizing finds its own dock rather than the first one on the page.
  - Hidden workspaces' headers take no part in dragging the window.
  - `PaneWorkspace.shownAgain()` re-syncs the current note when a workspace comes on screen.

## Unloading tabs

Like Chrome's Memory Saver and Firefox's tab unloading. Hidden tabs stay mounted (Dockview's "always" renderer keeps every editor, reader, chat and terminal view alive), so a long session held a lot in memory.

- **Settings → General → "Unload tabs not viewed for":** Never, 15 minutes, 30 minutes (the default), 1 hour or 4 hours.
- **What unloads:** a hidden tab you haven't seen for that long lets go of its content and keeps its tab, dimmed. Selecting it loads it again where you left it; a note returns to its scroll position.
- **Only the heavy kinds unload:** notes, PDFs, books, the ebook library, chats, the vault graph, feeds and terminals. A terminal's shell keeps running.
- **Never unloaded:** a note with unsaved edits, as Firefox spares tabs with something going on. Tool panes such as Files, Search, Outline and Calendar stay loaded.
- **Checking:** happens once a minute and when the window regains focus.
- **Native app** (October 18, 2026, Macklin: "we want to have a system where we unload tabs if they have not been used recently enough so we can save memory usage/etc"): the same setting and rules, plus web pages, which are discarded as Chrome discards tabs and reload at their address and scroll; hidden tabs also unload early under macOS memory pressure; the time counts from when a tab was last on screen; a terminal never unloads, since its shell would end with it. Switching to an unloaded or never-shown tab shows it on the next frame and builds it after. See native/README.md, "Tab switching and unloading".
- **Implementation:** `src/workspace/unloading.ts`. A note's place is kept by `NoteViewScroll`, which now remembers its last viewport while shown, since a hidden note can't measure one.
- **Switching workspaces** unloads the other workspace's tabs entirely; they load again when you return.
- **Hidden tabs load when first shown** (October 3, 2026, after switching to a heavy workspace lagged). When a workspace opens, at launch or on switching, its heavy tabs that aren't on screen wait to load until you select them, as browsers restore background tabs. These aren't dimmed, since they were never unloaded.
  - Measured on a workspace of 13 notes, one of them long with tables: the script work of switching fell from about 150 ms to about 85 ms.
  - What remains is mostly building the visible note itself.
  - Light tools (Files, Search, Outline, Calendar, Pomodoro and so on) still load at once.

## Fixes found on the way

- **Workspace cleanup order:** switching remounts the pane host. Its cleanup now runs as a layout effect, before Dockview takes its panels down. Otherwise the workspace saved an empty layout and ended its terminals.
- **Preview-block measuring:** the October 2 change that delays re-measuring editor preview blocks (`block-layout.ts`) now applies only while a pane divider is dragged. Applied to every width change, it let a window resize leave stale heights that snapped content while scrolling (caught by `test-note-scrolling`).

## Validation

`npm run test:workspaces` runs in a hidden window:
- creating a workspace with an emoji, and that it starts with its own tabs;
- a note and a terminal in it;
- switching to Default from the ribbon list, and that Default's tabs return without the new workspace's tabs;
- the terminal still running away from it;
- the list opening on the current workspace;
- moving a note to the other workspace, where it appears;
- switching back showing the same, still-built panes rather than rebuilding them, with a note's scroll position kept;
- ⌃⌥E back, with the terminal's output intact, and the moved note's hidden tab not yet built and not dimmed;
- renaming, then deleting, which returns to Default and ends the terminal;
- a hidden note unloading after 30 minutes (the clock moved forward), dimmed, then reloading at the same scroll position.

## Native app (October 18, 2026)

Macklin: "lets build workspaces first, like the electron app has (optimize the speed of swapping between them to be fast as possible, and also memory efficient, etc)". The native app (`native/`) has the same workspaces, built on its pane workspace; see native/README.md, Pane workspace → Workspaces, for the implementation and its checks.

- **The same behaviour:** the ribbon's Workspaces button shows the active workspace's emoji or initial; hovering opens the list (after 150 ms; it closes 250 ms after the pointer leaves, unless its form is open) with the active one checked, each row with Move up, Move down and Edit (rename, emoji, Delete); New workspace asks for a name and an emoji (the same 12 suggestions, or any emoji typed, its last four characters kept). A new workspace starts with Files and a new tab; Default is the layout from before workspaces and can't be deleted; deleting a workspace closes its tabs (its terminals end) and shows the one before it. ⌃⌥Q and ⌃⌥E go to the previous and next, wrapping. The tab menu's Move ▸ To workspace sends a tab to another workspace's main pane, behind its current tab, kept, saving a note first; you stay where you are. Names keep 40 characters, at most 30 workspaces (the Electron decoder's limits).
- **Storage:** beside the native layouts (never in the vault, and never the Electron app's local storage, so the two apps' workspaces are separate): `workspaces/<hash>.workspaces.json` holds the list in the Electron shape (`{ list: [{ id, name, icon }], active }`), each other workspace's layout is `<hash>.workspace-<id>.json`, and Default's stays the vault's `<hash>.json`, so a layout saved before workspaces is Default, unchanged, and nothing migrates.
- **Switching is a swap, not a rebuild.** The shown workspace's pane state (layout, sizes, views, titles, history, toggles, motion) is swapped with the other's: no layout is rebuilt, no view made, no file read. Every visited workspace keeps its views, as the Electron app keeps six hosts mounted, so notes keep their scroll, selection and undo, pages stay loaded and terminals keep running. The other workspaces' layouts are read while the app is idle after launch; on a first visit their visible tabs show their pane surface in the switch frame and are built the frame after.
- **Memory:** a hidden workspace's tabs are hidden tabs and follow "Unload tabs not viewed for" from when they were last on screen (its visible tabs too); under macOS memory pressure hidden workspaces' pages unload first, least recently shown workspace first, then their other tabs, then the shown workspace's hidden tabs. Beyond the six most recently shown workspaces, a workspace's tabs unload at once (the Electron app unmounts it).
- **Added:** ⌘1–⌘8 show a workspace by its place and ⌘9 the last, as Super+N does in a tiling window manager (tabs by position are ⌃1–⌃9; until November 4, 2026 the two were the other way round); a moved tab keeps its view (a page isn't reloaded, a terminal keeps its shell), where the Electron app re-creates it there; Zen mode stays on across a switch, showing the other workspace's active pane; an imported Zen space becomes a workspace (docs/browser-data.md).
- **Every scroll is kept** (fixed November 4, 2026): a hidden workspace's panes aren't drawn, and gpui dropped the state of anything not drawn, so a scroll area that kept no handle of its own came back at its top (Macklin: a Learn skill page). gpui-fast now keeps a hidden view's element state until it's drawn again (its twenty-fourth patch, native/vendor/README.md).
- **Not included,** as in the Electron app: Zen's Essentials shared by every workspace, containers and per-workspace themes; gestures (Zen's swipe between workspaces); one workspace per window (the app has one window).
