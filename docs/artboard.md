# Artboard

**Requested October 13, 2026.** Macklin asked for an artboard applet with PureRef's features, built from the [PureRef teardown](research/teardowns/pureref/README.md). The teardown describes behaviour only. None of PureRef's code is used; the guillotine packer and every other algorithm here is our own implementation of the behaviour described there.

**Artboard** (New tab → Applets → Notes) is a reference board: an infinite canvas of images, Markdown notes, ink and groups. Images can be arranged, cropped, compared and stepped through.

## The board is a Markdown note

An artboard is a note in the Artboards folder named `Artboard YYYY-MM-DD HH.mm.ss.md`. The folder is set in Settings → Notes & templates, and defaults to `Artboards`. The note is laid out like a drawing:

````
---
artboard: v1          ← identifies the file; other properties are kept
---
Notes written here are kept.
%%
## Artboard text      ← generated: note text and image names, searchable
…
```artboard
{"version":1,"bounds":[x,y,w,h],"items":[
{"id":"…","type":"image","z":"a0","x":…,"y":…,"src":"[[Refs/Sky.png]]","w":320,"h":200,"crop":[…],…},
…one item per line…
]}
```
%%
````

- **Items.**
  - Images carry `src`, a natural size `w`/`h`, and an optional `crop` in image pixels, `gray` and `pixel`.
  - Notes carry Markdown `text`, a laid-out `w`/`h`, `fixed` (wrap at `w`), `compact` and `color`.
  - Strokes carry points in the drawings' compact encoding, `color`, `size` and `dash`.
  - Groups carry `name`, `color` and `open`.
  - Every item but a group has a centre `x`/`y`, `scale`, `rotation`, optional `flipX`/`flipY`, `opacity` and `locked`, plus a membership `parent`.
  - `z` is a fractional index for painting order, and `added` counts insertions.
  - Records this version can't read are kept as they are.
- **Images are vault files.**
  - Pasted, dropped or downloaded images are saved as attachments, following Obsidian's attachment-folder setting, as drawings do.
  - Images dragged from Files are linked where they are.
  - `src` is a `[[path]]`, so renaming or moving an image rewrites the board like any wiki link (`electron/rename-links.ts`).
  - Wiki links inside note text are rewritten too.
- **Saving.** The canvas writes to the shared draft 300 ms after edits settle, at most every 2 s, and never mid-gesture or mid-note. Autosave, conflicts and close protection work as for notes.
- **Search** indexes the note's Markdown plus the generated text (note text and `Image: name`), never the item data.
- **Views.** Edit artboard, View only, and Markdown source, in the note's View menu.
- **Embeds.** `![[Artboard …]]` in a note shows the whole board as a cached preview image, through the drawings' preview pipeline: sized from the header's bounds, rendered in the preview worker by `src/artboard/preview.ts`, stored by content hash. Clicking it opens the board. `/artboard` in a note creates a board, embeds it at the cursor and opens it alongside.

## Importing a PureRef board

`npx jiti archive/electron/scripts/artboard/import-pureref.ts <board.pur> <vault>` turns a PureRef 2.x board into a new artboard. The board goes in the Artboards folder, named after the board. Its images go in `<attachment folder>/PureRef <board>/`. Placement, crop, mirroring, opacity, sampling, grayscale, lock and stacking order carry over. The `.pur` is only read. Notes, groups and drawings in a board are reported but not yet imported. `--folder`, `--attachments` and `--name` override the defaults.

The format was read from our own boards. A `.pur` is a header of N bytes followed by a SQLite database whose first N bytes are moved to the end of the file. Item transforms and crop paths are Qt stream values (big-endian), stored as text one character per byte. The importer combines each item's transform with its image transform, so crops and mirrors land exactly. The first import (October 13, 2026, `40-49 Art/PureRef/Mon-May-11-2026.pur`) matched PureRef's saved thumbnail.

## Architecture (after PureRef)

- **One action registry** (`src/artboard/actions.ts`). Each action has an id, label, category, description, key bindings (`Mod+Alt+KeyN`, matched by key code with exact modifiers), the modes where its keys work (board, crop, draw, slideshow), an enabling test and a run function. The keyboard, the context menu, the main menu, the Organize menu, the command palette (⇧⌘P, fuzzy with word-start and run bonuses) and the shortcuts dialog all read it. A unit test checks that no two actions share a key in the same mode, PureRef's startup conflict check.
- **One gesture session at a time** (`src/artboard/editor.ts`). The session stores every affected item's starting state and applies the total change since the press. Dragging back to the start restores it exactly. ⇧ or Space pressed or released mid-drag rebases the session, so changing mode never jumps.
- **Undo** (`src/artboard/store.ts`). One drag, one layout command or one note edit is one step. A step whose items end as they started is dropped. History keeps 200 steps.
- **Item maths** (`geometry.ts`). world = translate · rotate · scale × flip. Mirroring across a world axis negates the rotation and toggles the flip, so rotating a mirrored item needs no special case. Groups have no transform; their box is their members' bounds plus 10. Rubber bands select by intersection, using a separating-axis test for rotated boxes.
- **Crop** keeps the picture fixed on the board. A crop is a region of image pixels, and changing it moves the item by the region's offset.
- **Rendering** (`render.ts`) uses one 2D canvas.
  - Image mip levels at 0.4ᵏ, stored 1.5× larger, are decoded from the file at the size the view needs (`images.ts`). The renderer picks the smallest level that still has a stored pixel per screen pixel. Decoded levels are capped at about 512 MB, oldest first.
  - Decoding runs in two workers (`decode.worker.ts`), newest request first, and levels zoomed past before their turn are dropped. On the page, a full-size decode of a large photo blocked it for 80–120 ms, and resizing a decoded bitmap also runs on the page.
  - Camera moves repaint the canvas and update only the zoom label, not the rest of the interface.
  - Measured October 13, 2026, zooming a 14-image imported board (photos up to 6240×4160): the first zoom-in had three 80–100 ms long tasks before these changes and none after; the slowest frame dropped from 117 ms to 16 ms. `npm run test:artboard` zooms across a 6000×4000 image and fails on any long task, or a 95th-percentile frame of 33 ms or more.
  - Notes and ink are painted by the drawing engine (`paintShape`): notes get the drawings' Markdown layout, ink gets perfect-freehand.
  - Selection borders, the transform box, guides and the rubber band are drawn in screen space at full opacity.

## What it does

**Getting images in**
- Paste images (⌘V), drop files from Finder, drop images from Files (linked, not copied), or Insert images (⌘I, or the button on an empty board).
- Pasting or dropping a web address downloads the image. For a page, it downloads the page's preview image (`og:image`). Images can be up to 25 MB, in PNG, JPEG, GIF or WebP.
- New images land at the pointer, or the view's centre. Large ones are scaled to fit the view. They are selected, and two or more are packed optimally around that point. All of this is one undo step.
- Other pasted text becomes a note. Copied board items paste as items, under the pointer.

**Gestures** (left button; on selected items, and an unselected item is selected first)

| Gesture | Effect |
| --- | --- |
| Drag | Move. With the grid's snap on, the selection's corner snaps to a zoom-adaptive power-of-two step (8 units at 100%). |
| ⇧ drag | Move along one axis, with 10 px hysteresis. ⇧-click adds or removes an item. ⇧-drag on empty canvas adds a rubber band to the selection. |
| ⇧ Space drag | Snap to neighbours. Edges snap flush, aligned, or one padding (10) apart, within 30 screen px, per axis, to items alongside. Pink guides show the snap. Always snap to items in the View menu makes this the default. |
| ⌘ drag, ⇧⌘ drag | Rotate about the selection centre, relative to where you grabbed. ⇧ snaps the item's angle to 45°. |
| ⌘⌥ drag | Uniform scale about the selection centre. |
| ⇧⌥ drag | Flip, horizontally or vertically, by the first 10 px of travel. |
| ⇧⌘⌥ drag | Opacity: 0.5% per pixel, left and right. |
| Transform box | Corner and edge handles (10 px) scale about the opposite side; ⌥ scales about the centre; ⇧⌥ scales each item about itself. The zone just outside a corner rotates, and ⇧ snaps it to 45°. |
| C drag | Crop the selected images to the dragged region (or the image under the pointer). |
| V drag, ⇧V drag | Pan the picture inside its crop; zoom the picture inside its crop while the frame stays the same size. |
| Z drag | Zoom: 100 px right doubles. |
| ⌥ drag, Space drag, middle drag | Pan. Two-finger scrolling pans. Pinch, ⌘-scroll or a notched mouse wheel zooms (×(1 + 0.002 per wheel unit)). |
| Hold S | Colour under the pointer (HEX, RGB, HSV). It reads the image's own pixel, ignoring opacity, and a click copies the HEX. |
| Hold D | Image pixel coordinates under the pointer (0, 0 is the top-left). Dragging measures a region in image pixels. |
| Double-click | Focus an image, and again to go back. Double-click edits a note, or reaches inside a group. |
| Right-click | Context menu. |

**Commands** (also in the menus and the palette; ⌘ is Ctrl elsewhere)

- **Edit:** undo and redo (⌘Z, ⇧⌘Z), cut, copy and duplicate (⌘X, ⌘C, ⌘D), delete (⌫), and edit note (↩).
- **Select:** select all (⌘A, or the group's members when inside one), clear (Esc), group and ungroup (⌘G, ⇧⌘G), lock (⌥L), unlock all, and bring to front or send to back (↑ ↓, or ⇧] ⇧[).
  - Locked items can't be picked on the canvas, and locking lets the selection go.
  - A group selects as one; double-click reaches inside. Turn off Select as one to make a group open.
  - Dropping a dragged selection onto a group puts it in the group.
- **Add:** note (N), draw (B), insert images (⌘I).
  - **Notes** are Markdown cards: Comfortable (16 margin) or Compact (4), coloured or plain, auto width up to 800 or fixed. A new note keeps its on-screen size at the current zoom, and a new note left empty disappears.
  - **Drawing:** in draw mode, ink is pulled 20% toward each new sample and keeps the on-screen width it was drawn with. ⇧ locks a stroke to horizontal or vertical after 10 px. E (or holding ⌘) erases whole strokes, and one sweep is one step. Esc finishes.
- **Image:**
  - Crop mode (⇧⌘⌥C): handles move the crop's edges in image pixels, ⇧ keeps the aspect ratio, and dragging inside pans the picture. Esc or ↩ finishes.
  - Reset crop (⇧⌘C), grayscale (⌥G), pixelated sampling (⌥T), flip (⇧⌥H, ⇧⌥V), reset transform (⇧⌥R), and reveal in Files (⇧⌘O).
- **Arrange** acts on the selection, or everything when nothing is selected. A lone selected group means its members, and locked items stay put unless selected.
  - **Optimally** (⌃⌘P; ⌘P is the app's Commands palette since November 3, 2026): guillotine bin packing. It uses best-short-side fit and minimize-area splits, with free-space merging. The bin is shaped to the pane's aspect ratio, about 5% larger than the items, and grows only in the blocked dimension. The layout is anchored at the old top-left.
  - **By name, by order or by time added** (⌘⌥N, ⌘⌥O, ⌘⌥A): rows as wide as the pane's shape suggests. Repeating reverses the order. **Randomly** (⌘⌥R) shuffles.
  - **Pack all and fit** (⌘⌥P), and **stack** (⌘⌥S).
- **Align:** push left, right, up or down (⌘ with an arrow key). Items slide toward the edge, nearest first, and stop one padding short of items already in their way. Row and column (⇧⌘⌥↑ / ↓) use even gaps.
- **Normalize:** same height, width, size, scale or area (⌘⌥ with an arrow key; area has no key). Each item scales uniformly about its centre to the average.
- **View:**
  - Focus the selection or everything (Space; again goes back) and fit everything (⇧1). Moves animate for 180 ms, or not at all with reduced motion.
  - Next and previous image in stacking order (→ ←), zoom (⌘=, ⌘−, ⌘0), and the grid (G: lines or dots that cross-fade between levels).
  - Grayscale view (⌘⌥G).
  - Slideshow (⌥S): the selected images, or all of them. It shows each for 3–120 s (10 s by default), in order, shuffled (each once) or at random, with a progress ring. Space pauses, ← → step and Esc stops.
  - Copy or export as PNG, at up to 8,192 px a side.
- **Window:** keep Notolibra on top of other apps (⇧⌘A), and window opacity in 5% steps (⇧⌘= / ⇧⌘−). These are for tracing over another app.

PureRef bindings that clash with Notolibra or macOS moved: add note is **N** (⌘N is New note), draw is **B** (⇧⌘D is the daily note), reset transform is **⇧⌥R** (⇧⌘T inserts a template), and fit everything is **⇧1** (⌘Space is Spotlight). ⌘⌥N no longer reaches New note, so the board can use it.

## Engineering defaults (open for review)

Macklin did not choose between these; they remain open:

- **Ordering.** Painting order is one fractional key, as in drawings, rather than PureRef's separate z value and hierarchy order. Groups hold no transform; transforming a group transforms its members.
- **Layout.**
  - Rows are as tall as their tallest item (PureRef uses the tallest item overall).
  - Row and column use even gaps (PureRef uses the widest item's pitch).
  - New images pack around the drop point (PureRef anchors them at its top-left).
- **View.** Focus animates and leaves a 4% margin (PureRef jumps, with no margin).
- **Preferences.** Grid style, grid snap, snap to items, the pen and the slideshow settings are per-device preferences, not saved in the board.
- **Not included.**
  - GIFs show their first frame.
  - There is no layers panel, comments or relink dialog; a missing image shows a placeholder until the file returns.
  - There are no click-through or overlay window modes and no pop-out board window.
  - Note text is edited as Markdown source, without live preview.

## Validation

- `npx vitest run tests/artboard.test.ts`: format round trip, link rewriting, undo grouping, geometry, every layout, snapping, the registry's conflict check, crop maths, mips and editor gestures.
- `npm run test:artboard`, in a hidden window, covers:
  - creating a board from New tab, and dropping vault images (linked and packed);
  - pasting an image (saved as an attachment), and arranging by name;
  - C-drag cropping and undoing the crop, and adding a note;
  - the palette and the shortcuts dialog;
  - reopening without rewriting the file, and an embed preview that opens the board.
- Screenshots are saved in `release/screenshots/artboard*.png`.

## Native app

The native app (Rust and gpui, `native/`) opens boards in the same note tab, from the same files: parsing then saving an Electron-written board gives its exact bytes, checked on fixtures the Electron code generates. The behaviour above is ported from these modules (`crates/artboard`), with the gestures, shortcuts and action registry unchanged. Images draw from a shared pipeline (`crates/image_cache`, `crates/app/src/images`) using the mip levels described above. Decoding runs on background threads under a 512 MB budget, and the GPU holds at most 512 MB; images of panes that unload are released. Notes and ink are drawn with the Drawing applet's renderer, and JSON and order keys are the shared canvas code's (`canvas_core`). `/artboard` in a note creates and embeds a board as here.

Embedded boards show a cached preview picture through the drawings' preview pipeline, as here (rendered off the UI thread, keyed by the board's SHA-256, sized from the header's bounds); a click opens the board. Library cards dragged onto a board are linked where they are. A note being edited follows its rotation, scale and mirroring, as the textarea's transform does here.

Differences: the note field is the Drawing applet's Markdown field, so lines away from the caret show rendered rather than as plain source; menus and tooltips are gpui's. Setup, the hidden checks (including 30 embedded boards and turned-note editing), the side-by-side capture with this app, and measurements (500 images, ten of them 6000 × 4000) are in [native/README.md](../native/README.md#artboard-and-library).


## Keys in the app's keymap (November 3, 2026)

The board's keys show in Settings → Hotkeys, `?` and which-key from its action registry without being bound (`keymap/display.rs`). ⇧⌘P and the toolbar's Command palette open the app palette's Artboard scope (`:` too in Vim mode). In Vim mode a tapped Space is the leader (held, it pans), and a note's text has normal mode (Escape, then Escape again finishes). See [keymaps.md → Canvases](keymaps.md#canvases).
