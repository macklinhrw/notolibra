# Library

**Requested October 13, 2026.** Macklin asked for an applet "close to complete feature parity" with Eagle, "for the features that make sense in our overall app". He also asked for the Eagle library in his notes to be imported into it. The [Eagle teardown](research/teardowns/eagle/README.md) describes Eagle's behaviour in our own words. No Eagle code is used.

**Library** (New tab → Applets → Organize) collects images and other files. It offers folders, smart folders, tags, ratings, notes, source addresses, colours, search, filters and a viewer.

## A library is a Markdown note

The applet opens the first library in the Library folder (Settings → Notes & templates, default `Library`), or creates `Library/Library.md`. Any note with `library: v1` in its frontmatter opens as a library, so a vault can hold several. Its Markdown source stays available from the note's View menu.

````
---
library: v1
---
Notes written here are kept.
%%
## Library text          ← generated, searchable: each item's name, tags and notes
Doré plate · \#ink · \#engraving
Cross-hatching study

```library
{"version":1,"files":"Library/Learning Art",
"folders":[ …one per line… ],"smartFolders":[…],"tagGroups":[…],"quickAccess":[…],"starredTags":[…],
"items":[
{"id":"…","src":"[[Library/Learning Art/Doré plate.png]]","name":"Doré plate","ext":"png","size":22917792,"w":3840,"h":2977,"added":…,"modified":…,"tags":["ink"],"folders":["F1"],"rating":5,"url":"…","note":"…","palette":[["7d7a71",37],…]}
]}
```
%%
````

- **Files.** Files are ordinary vault files. Added files are copied into the library's `files` folder: a folder named after the note, beside it. Vault files dragged in from Files are linked where they are. `src` is a `[[path]]`, so renaming or moving a file rewrites the library like any wiki link. Wiki links in item notes are rewritten too.
- **Membership.** Folders are virtual, and an item can be in several. Tags are free text with a starred list and groups.
- **Times.** `added` is when the item joined the library and `modified` is when its record last changed (Eagle's `modificationTime` and `lastModified`).
- **Search.** Search, mentions and the vault scan index only the generated text, never the item data. Library tags stay plain text and don't create vault tags.
- **Saving.** Edits save through the shared draft 400 ms after they settle, at most every 2.5 s, so autosave, conflict and close protection behave as for notes.
- **Derived data.** Thumbnails are derived, never saved in the note. The main process makes them with the system's own previews (QuickLook on macOS), so images, video, PDFs and most other files get one. They are cached by path, size and modification time in four sizes, with a 768 MB cap. Media streams with range requests, so video can seek.

## What it does

- **Sidebar.**
  - Views: All, Uncategorized, Untagged, Recently added (7 days), Random, Trash, with counts (⌘1–⌘6).
  - Quick access.
  - Smart folders, which nest; a child narrows its parent.
  - The folder tree: nesting, drag to reorder or nest, colours, descriptions, rename by double-click. Deleting a folder keeps its items.
  - Tags, by group, with starred tags first.
  - A filter box for folders and tags.
- **Grid.**
  - Layouts: Justified (default), Waterfall, Grid and List, chosen with ⌥1–⌥4. A thumbnail size slider runs from 75 to 600.
  - Only cards near the view are mounted.
  - Selection: click, ⌘-click, ⇧-click range and rubber band with edge scrolling. Arrow keys move by geometry; ⇧ extends.
  - Hold Z to magnify the card under the pointer.
  - Drag cards onto a folder to move them out of the folder you're viewing (⌥ only adds). Drag them onto an artboard to link them, or into a note to embed them.
- **Search.** It covers names, tags, notes and addresses, ignoring accents. It supports `"phrases"`, `-exclusions`, `field:value` (name, tag, note, url, ext, folder) and `a OR b`.
- **Filters** (⇧⌘F): colour with accuracy, tags (any, all or none), minimum rating, type, shape (including panoramas), date added, minimum width, has address and has notes.
- **Sort** by date added, date modified, name, type, size, dimensions, rating or random, ascending or descending.
- **Inspector.**
  - Preview and palette; click a colour to find similar ones.
  - Name, rating, tags with suggestions (T focuses the tag field), folders, notes and source address.
  - Information: dimensions, duration, size, type, dates and file (click to reveal it in Files).
  - Actions: preview, open, copy embed, trash and restore.
  - With several items selected, edits apply to all of them and only values they share are shown. With nothing selected it shows the library or the folder.
- **Viewer** (↩ or Space), matching Eagle's detail view and Macklin's Eagle settings (read from Eagle's preferences on October 13, 2026):
  - **Placement.** It replaces the grid while the sidebar and inspector stay. Esc, ↩ or a double-click on empty space returns to the grid.
  - **Opening zoom.** Smart zoom: large images fit, small ones show at 100%, tall screenshots fit to width from the top, and `@2x`-style names open at their logical size.
  - **Scroll wheel** (setting; default zoom, as in his Eagle). It zooms about the pointer by Eagle's step: up to 20% a notch, finer for smaller deltas, ignoring tiny ones. It eases to the target, never zooms out past the fitted size, and stops at 800%. Pinch and ⌘/⌥/⌃-scroll always zoom. The other settings are pan (delta ÷ 1.2) and previous/next.
  - **Pan.** Dragging pans when the picture is larger than the panel, and it stays within the picture's edges. ↑/↓ and W/S pan 150 px.
  - **Navigation.** ←/→ and A/D step through the current order without wrapping ("First item" and "Last item"); Home and End jump to the ends. The next image is preloaded.
  - **Zoom keys.** + and − step 5, 10, 25, 50, 100, 200, 400, 800%. ⌘0 is actual size and ⌘9 fits. Backtick toggles fit-to-window, which enlarges small images and is remembered for the next items. The zoom % button offers the same presets.
  - **Memory.** Each item's zoom and pan are remembered for the session (setting).
  - **Other image tools.** A minimap navigator appears when zoomed in (⌥⌘8; drag it to pan). ⇧R rotates and ⇧F flips the view only. ⌥⌘G shows grayscale, and 0–5 rate.
  - **Video and audio.** Autoplay; clips up to 30 s loop; position is resumed. The wheel seeks (2% of the length up to 10 s, scaled by the scroll; setting: volume ±5% instead). Space plays and pauses, M mutes, `[` and `]` step a frame (⇧ for 10), ⇧. and ⇧, change speed, ⌘↑/↓ set volume, and ⌘←/→ seek.
  - **Grid hover.** Video cards play on hover and scrub with the pointer.
  - **Other files.** They show their system preview and open in the app.
- **Organizing.**
  - Rate with 0–5 and trash with ⌫. In the trash, ⌫ deletes permanently, with confirmation, sending the files to the system Trash through the vault's file history.
  - Restore keeps folders and tags.
  - ⌘Z and ⇧⌘Z undo and redo up to 100 steps.
  - Rename a tag (an existing name merges into it), star it, or remove it from every item. Tag renames also update tag groups, starred tags and smart-folder rules.
- **Smart folders.** Rules cover name, tags, folders, folder name, rating, type, shape, colour (similar, close or grayscale), notes, address, width, height, file size, duration, date added and date modified. A folder matches all or any of its rules. Rule groups imported from Eagle are kept, and negated groups still apply.
- **Adding files.** You can add files by:
  - choosing them;
  - dropping or pasting them;
  - pasting or dropping an image address (a page's preview image is used);
  - linking vault files.

  New items go into the folder you're viewing. A notice warns when items have the same size, dimensions and type as ones already in the library (Eagle's duplicate rule). Palettes (up to 8 colours with their shares) are computed in a worker from the thumbnail.
- **Importing from Eagle.** Import Eagle library… (Add menu, or the empty library) reads a `.library` folder without changing it and copies each original into the library's files folder. Folders (with nesting and colours), smart folders, tag groups, quick access, starred tags, ratings, notes, addresses, palettes and the trash all carry over, and Eagle's ids are kept unless they collide.

## Engineering defaults (open for review)

- One note holds a whole library. Notes have a 5 MB limit, which is roughly 20,000 items with palettes.
- Files go in a folder beside the library note. Items keep their own names; a clash adds a number.
- Library tags stay separate from vault tags.
- Thumbnails come from the system and are cached outside the vault. A missing file shows a placeholder until it returns.
- Undo covers library edits. Adding files copies them into the vault, and undoing an add removes the item but leaves the file.
- **Not included:**
  - rotating or flipping the file itself (the viewer only turns the view; Macklin's Eagle is set to write the file), and the GIF frame player;
  - region annotations and video time comments;
  - batch rename;
  - per-folder sort and manual order, folder covers, folder default tags and password folders;
  - copying and pasting tags;
  - creating tag groups (imported groups are shown);
  - watch folders, the browser extension and the local API;
  - library sync tools, plugins and AI search.

## Validation

`npx vitest run tests/library.test.ts` covers:
- the format round trip and rename rewriting;
- scopes, search, filters, sorting and smart-folder rules (including Eagle's mapping);
- palette extraction, the grid layouts, controller edits and undo;
- an Eagle import of a fake library.

`npm run test:library`, in a hidden window, covers:
- creating a library from New tab and importing an Eagle library, checking the files and the saved Markdown;
- thumbnails, folder scopes and subfolder content;
- rating, tagging and search;
- linking a vault image with its palette;
- the viewer, trashing and undoing, and a smart folder.

Screenshots are saved in `release/screenshots/library*.png`.

## Native app

The native app (Rust and gpui, `native/`) opens libraries in the same note tab, from the same files: parsing then saving an Electron-written library gives its exact bytes, checked on fixtures the Electron code generates. The controller, queries, smart-folder rules, layouts, palettes, viewer zoom model and Eagle import are ported module by module (`crates/library`). The grid draws only the cards in view. Thumbnails use the same tiers and 768 MB cap, cached in the native app's own folder (not shared with Electron's). Palettes are extracted off the UI thread. The viewer draws from the image pipeline the Artboard uses (`crates/image_cache`).

Files other than pictures get QuickLook's thumbnail (or icon) through the same cache. The viewer plays video and audio through AVFoundation with this app's autoplay, short-clip looping, remembered positions, keys and wheel, and video cards play under the pointer; other files show their preview and an Open button. Cards drag onto an artboard (linked) and into a note (embeds where dropped), as here, through an in-app drag that never becomes a system drag session.

Differences: the media controls are the app's own row (play, time, seek bar, mute) rather than Chromium's; menus and tooltips are gpui's. Setup, the hidden checks (drags, previews of each kind, muted playback), the side-by-side capture with this app, and measurements (10,000 items) are in [native/README.md](../native/README.md#artboard-and-library).


## Vim mode (November 3, 2026)

The grid takes `h` `j` `k` `l` (registry actions `library::GridLeft` … `GridDown`); Space is the leader in Vim mode, so Enter opens the viewer, and in the viewer `k` plays and pauses media as Space does. See [keymaps.md → One leader everywhere](keymaps.md#one-leader-everywhere).
