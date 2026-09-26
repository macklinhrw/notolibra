# Drawings (0.2.185–0.2.186)

**0.2.185, requested September 26, 2026.** Macklin asked for a tldraw-style drawing app with these properties:

- Drawings save as Markdown files.
- Drawings embed in notes as a preview; clicking the preview opens the drawing, like the Obsidian Excalidraw plugin.
- Previews must stay fast with **a lot of previews in one note**. With the Excalidraw plugin, many drawings in one note became unusably laggy on his iPad.

**0.2.186.** Macklin set the goal of core feature parity with tldraw, using tldraw (and Excalidraw) only as inspiration. It must also feel smooth in use and be fully integrated with notes and embeds.

## Engine decision

**Licensing.** Research on September 26, 2026 used primary sources: the npm registry, the `tldraw@5.4.2` package, github.com/tldraw/tldraw at `49daf36a417b`, and tldraw.dev.

- The tldraw SDK 5.x requires a license key in production.
- Since 5.3.2 (PR #10021), an Electron app on `file://` or a custom scheme counts as production.
- Without a native-license key, the canvas blanks after five seconds.
- The Hobby key is non-commercial only, and commercial pricing is unpublished.

**Decision.** Macklin chose to **build our own engine, with tldraw's architecture as the main inspiration**. No tldraw or Excalidraw source is copied; `@tldraw/*` packages were considered and not adopted. What is borrowed are ideas:

- one store of immutable records with batched undo steps;
- tools as pointer state machines;
- a per-shape "paint" description consumed by both the canvas and SVG export (tldraw's component/`toSvg` pair);
- named, theme-resolved styles;
- fractional z-order;
- arrow bindings that follow shapes;
- tldraw's toolbar, style panel and keyboard layout.

**Libraries used directly:**

- perfect-freehand 1.2.3 (MIT), for pressure-sensitive ink and the hand-drawn outline style;
- fractional-indexing 4.0.0 (CC0), for z-order;
- the Shantell Sans webfont (OFL 1.1, vendored in `public/fonts`), the handwriting font tldraw also uses.

## What the app does

**Tools** (tldraw keys):

- **Select** `V` and **Hand** `H` (or Space-drag).
- **Draw** `D` with pen pressure, and **Highlighter** `⇧D`.
- **Eraser** `E`, which sweeps whole shapes.
- **Arrow** `A` and **Line** `L` (multi-point, straight or smooth).
- **Text** `T`: click for auto-width text, or drag for a wrapping box.
- **Note** `N`: sticky notes.
- **Geo shapes** `R`/`O`/`G`, in 19 kinds: rectangle, ellipse, triangle, diamond, pentagon, hexagon, octagon, star, rhombus, trapezoid, oval, cloud, heart, x-box, check-box and four block arrows.
- **Frame** `F`, **Laser pointer** `K`, and **Image** (insert, paste or drop).
- **Tool lock** `Q` keeps the current tool after creating a shape.

**Styles:**

- 12 named colors and opacity.
- Fill: none, tinted, solid or hatch pattern.
- Stroke: hand-drawn (the default wobbly ink outline), solid, dashed or dotted.
- Size: S/M/L/XL.
- Font: hand-drawn, sans, serif or mono.
- Horizontal and vertical text alignment, and geo kind.
- Arrowheads for start and end: none, arrow, triangle, square, dot, diamond, bar.
- Line type: straight or smooth.

The style panel shows only the styles the active tool or selection uses. It applies changes to the selection as one undo step.

**Selection and editing:**

- Click, Shift-click, marquee, select all, and hover indicators that trace each shape's outline.
- Resize on corners and edges; Shift keeps the aspect ratio. Images, notes and text scale uniformly, and text edge handles set a wrap width.
- Rotate from the handle or just outside a corner; Shift snaps to 15°.
- Connectors expose handles instead of a resize box:
  - arrows have start, end and bend handles;
  - lines have vertices, midpoint handles to insert a vertex, and double-click to remove one.
- Double-click or Enter edits text, shape labels, sticky notes, arrow labels and frame names.
- Double-clicking inside a hollow shape edits its label; double-clicking empty canvas adds text.

**Arrows:**

- Starting or ending over a shape binds that end.
- Loose bindings aim at the shape's center and stop at its outline with a gap; holding ⌥ binds precisely at the pointer.
- Bound ends follow when targets move, resize or rotate, and unbind when a target is deleted.
- Arrows can curve through a bend handle and carry a label, which masks the line behind it.

**Organizing:**

- Group `⌘G`, ungroup `⇧⌘G`. Click selects the outermost group; double-click enters it; Esc leaves.
- Lock `⇧L`, and unlock all.
- Bring forward or send backward `]`/`[`, to front or back `⇧]`/`⇧[`.
- Align `⌥A/H/D/W/V/S`, distribute, flip `⇧H`/`⇧V`, duplicate `⌘D` or ⌥-drag, and nudge with the arrow keys.

**Frames:**

- A frame clips its contents and adopts shapes drawn inside it or dropped into it.
- Moving a frame moves its contents; resizing it crops rather than scales them.
- Deleting a frame deletes its contents.
- Frames can be embedded on their own.

**Pages:** add, rename, switch, delete (undoable), and move a selection to another page.

**Canvas:**

- Trackpad or wheel pan, pinch or ⌘-wheel zoom around the pointer, two-finger touch pinch, and pen mode (resting fingers don't draw once a pen is used).
- Zoom to fit `⇧1`, to selection `⇧2`, and to 100% `⇧0`.
- Grid `⌘'` (with grid snapping), and object snapping with pink guides (hold ⌘, or turn on Always snap).
- Edge auto-pan while dragging.
- A context menu, a main menu and a shortcuts dialog `?`.

**Links:**

- Any shape can link to a note (`Note`, `[[Note]]`) or a URL, set with **Add link…** in the context or main menu.
- A chain badge beside the shape opens the link: ⌘-click for a background tab, Shift for a split. In View only, clicking the shape itself opens it.
- Pasting a URL creates linked text.
- Wiki links are stored as `[[…]]`, so renaming the target note rewrites them inside the drawing data too (JSON-escaped). They are also listed in the searchable text, so the drawing shows up in the target's linked mentions.

**Clipboard and export:**

- Copy, cut and paste shapes. Groups, frames and bindings are remapped inside the copied set.
- Paste plain text as a text shape.
- Paste, drop or insert PNG/JPEG/GIF/WebP images. They are saved as vault attachments following Obsidian's attachment-folder setting and served to the canvas through `brain-drawing://asset/`.
- Copy as PNG or SVG, and export PNG or SVG through a save dialog. The selection is exported if there is one, otherwise the page.

**Undo:** per gesture. Creating a text shape and typing its text is one step.

## File format

A drawing is an ordinary Markdown note marked `drawing: v1` in frontmatter; other properties and notes above the generated block are kept.

- **Data block.** A ```` ```drawing ```` block holds one canonical record per line: fixed key order, with defaults and styles a type ignores omitted. It is wrapped in `%%` so Obsidian hides it.
- **Header line.** The first line carries first-page `bounds`, `pages` (when there is more than one) and `frames` sizes. The vault scan reads it without parsing shapes. Files written elsewhere without a header are measured from their shapes.
- **Compact ink.** Freehand points are stored as `b64:` strings: Int16 deltas in tenths of a unit plus a pressure byte. That is 5 bytes per point against about 18 characters of JSON, more than 2.5× smaller, which keeps heavy handwriting well under the 5 MB note limit. Arrays still parse.
- **Links.** `link` is a `[[wiki link]]` or a URL, repeated as `Link: [[…]]` in the searchable text.
- **Relations are flat, like Excalidraw.** `groups` lists enclosing group ids, innermost first; `frame` names the clipping frame; `page` is omitted on the first page. Arrow bindings are `{ id, nx, ny, precise }`, and bound endpoints are stored resolved, so previews and exports never need to resolve bindings.
- **Searchable text.** `## Drawing text` holds the text from text shapes, notes, labels and frame names. It is escaped so it never forms links, tags or structure.
- **Forward and backward compatibility.** Records this version can't draw are carried through unchanged. Files from a newer format version refuse to open. First-increment records (`rect`, `ellipse`, two-point `line`) upgrade on load.

## Architecture

| Module | Responsibility |
|---|---|
| `model.ts` | Records, validation, canonical JSON, compact ink encoding, palette |
| `text.ts` | Font faces, measured and wrapped text layout (shared by all renderers) |
| `geometry.ts` | Rotation-aware outlines, bounds, hit, marquee, eraser, resize/rotate, geo polygons, arrow arcs, splines |
| `arrows.ts` | Binding anchors, endpoint resolution and outline clipping |
| `paint.ts` | Shape → paint operations (SVG path data, text, images), cached per record |
| `render.ts` / `svg.ts` | Canvas 2D and SVG renderers of the same operations; frames clip their contents |
| `snapping.ts` | Edge/center snaps with guides, grid |
| `store.ts` | Shapes and pages, batched undo history |
| `editor.ts` | Camera, tools, selection, handles, pages, clipboard, export, two-layer canvas rendering |
| `DrawingView.tsx` | Persistence through the shared draft; toolbar, style panel, menus, text field |
| `previews.ts`, `preview.worker.ts`, `embed.ts` | Embed catalog, worker rendering, image embeds |

**Canvas rendering:**

- A scene layer holds every shape, and an overlay holds the shape being created plus the selection UI.
- Drawing a stroke therefore repaints one shape per pointer move, however large the drawing.
- Paint operations and their `Path2D` objects are cached per immutable record.
- The editor runs headless for tests: `PointerInput` drives the same tool state machines as DOM events.

## Why previews stay fast

We don't have Excalidraw's code in this repo, but its likely cost pattern is clear: each embed separately parses and decompresses its scene, then exports an SVG on the main thread whenever it renders. We avoid that cost at every layer:

1. **No editor in notes.** Every embed is a plain `<img>`. The drawing engine loads only when a canvas opens; perfect-freehand is absent from the main bundle.
2. **Layout without I/O.** The vault scan records each drawing's size, frame sizes and content revision (`NoteInfo.drawing`). Embeds set `width`/`height` synchronously, and CodeMirror receives `estimatedHeight`, so offscreen lines already have their real height.
3. **Content-addressed cache served natively.**
   - Previews are PNGs in app data (`drawing-previews/`), named `<content sha256>-d<renderer>-<tier>[-f<frame>]`.
   - They are served by the `brain-drawing:` protocol with immutable caching, bounded at 384 MB, oldest pruned first.
   - A cache hit sends no bytes over IPC and keeps nothing in the JS heap.
4. **Misses render off the main thread.**
   - One or two workers render misses on OffscreenCanvas with the editor's own renderer and fonts, including attachments.
   - The queue is newest-first, and concurrent requests for one image share a job.
   - The main process only validates and stores.
5. **Sized for display.** Tiers of 480, 960 and 1920 device pixels are capped at 4 megapixels. `![[Drawing|400]]` decodes small bitmaps.
6. **Warm and stable.** The next save of a drawing renders its likely preview in the background. An embed keeps the previous picture until the new revision has decoded.

## Integration

- **Opening.** Drawing notes open on the canvas in their normal note tab: Edit drawing, View only, or Markdown source. Tabs, history, rename, move, delete, bookmarks, search and links all work unchanged.
- **Saving.** The canvas serializes 300 ms after edits settle (at most every 2 s, never mid-gesture) into the **shared draft**. Autosave, conflicts and close protection therefore behave as for notes. The autosave `prepare` port commits buffered canvas edits before any flush.
- **Creating.** **New tab → Drawing** creates `Drawing YYYY-MM-DD HH.mm.ss.md` in the inbox. **`/drawing`** in a note creates one, inserts `![[…]]` at the cursor and opens it in a split.
- **Embedding.**
  - Syntax: `![[Drawing]]`, `![[Drawing.md]]`, `![[Drawing|400]]`, and `![[Drawing#Frame name]]` (just that frame, cropped to its edges).
  - Clicking or pressing Enter opens the drawing. ⌘/Ctrl or middle click opens a background tab; Shift opens a split.
  - Embeds work in live preview and Read, and **Edit embed** exposes the source.
- **Indexing.** Search, blocks, mentions, tags and draft analysis index the note's Markdown plus the canvas text, never the shape data.

## Limits

- **Theme.** Dark palette only (all current themes are dark). The preview key has a renderer/palette slot for light themes.
- **Text and connectors.** Text is plain, with no inline bold or italic. There are no elbow arrows, draggable arrow-label positions, image cropping, or embed/bookmark shapes.
- **No explorer icon for drawings.** Drawings show as ordinary notes in Files.
- **Obsidian cannot edit these files.** Obsidian's Excalidraw and tldraw plugins can't edit them; Obsidian shows the notes and hides the data.

## Validation

**Unit tests:** `npx vitest run tests/drawings.test.ts` (27 tests) covers:

- the format round-trip and escaping, first-increment upgrades, the compact ink encoding, and knowledge text;
- rotation-aware geometry, every geo outline, arcs, resize, flip and rotate;
- arrow binding resolution and history;
- headless editor flows: creation with every tool, arrow binding that follows moves, groups (entering a group, align, distribute, flip), frame adoption and crop, rotation with 15° snapping, alt-drag duplicate, paste remapping, pages with undo, ⌘ snapping, and SVG export;
- shape links: text-section references, rename rewriting inside drawing data, badge following, URL paste;
- embed and frame resolution, inbox creation, attachments (Obsidian folder setting, magic-byte validation), and the preview cache.

**Desktop test:** `npm run test:drawings` runs the hidden Electron app on a temporary vault:

- a reserved embed size before load, and a stored preview;
- click-to-open, drawing, and first-increment upgrade on save;
- undo and redo, and a refreshed preview after navigating back;
- on a new page: bound arrows that follow a moved shape, label editing, rotation from the handle, grouping, frame adoption, image insertion into the vault, and Copy as PNG onto the system clipboard;
- launcher creation;
- `![[Sketch#Frame 1]]` embeds, and `/drawing` inserting and opening a new drawing in a split;
- a 160-embed gallery scrolled cold and warm, a cached relaunch, and a 3,000-stroke canvas panned and zoomed.

**Measured September 26, 2026** (hidden window). The regression ceilings are the spec's 33 ms p95 and 50 ms max.

| Workload | Frame p95 | Frame max |
|---|---|---|
| Gallery, cold (40 previews rendering) | 10.1 ms | 11.5 ms |
| Gallery, warm | 11.0 ms | 14.2 ms |
| 3,000-stroke canvas pan | 10.1 ms | 10.4 ms |
| 3,000-stroke canvas zoom | 9.8 ms | 10.5 ms |
| 10,000 strokes, everything in view (probe) | 14.6 ms | 17.6 ms |

**Visual review:** `node scripts/capture-drawings.mjs` writes screenshots of every shape type, handles, menus, the shortcuts dialog, label editing, embeds and the narrow layout.
