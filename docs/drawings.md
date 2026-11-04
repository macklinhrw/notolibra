# Drawings (0.2.185–0.2.201)

**0.2.185, requested September 26, 2026.** Macklin asked for a tldraw-style drawing app with these properties:

- Drawings save as Markdown files.
- Drawings embed in notes as a preview; clicking the preview opens the drawing, like the Obsidian Excalidraw plugin.
- Previews must stay fast with **a lot of previews in one note**. With the Excalidraw plugin, many drawings in one note became unusably laggy on his iPad.

**0.2.186.** Macklin set the goal of core feature parity with tldraw, using tldraw (and Excalidraw) only as inspiration. It must also feel smooth in use and be fully integrated with notes and embeds.

**0.2.200.** Macklin asked for text in drawings to get the Markdown rendering and live preview of the note editor. See [Text is Markdown](#text-is-markdown-02200).

**0.2.201.** Macklin asked for math rendering and editing in drawing text. See [Math](#math-02201).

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

- perfect-freehand 1.2.3 (MIT), for pressure-sensitive ink;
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
- Stroke: solid, dashed or dotted. There is one solid style (0.2.197), and it is inked rather than ruled, like tldraw's draw style (our own implementation). The line is a filled band. Its inner edge follows the drawn line at half the stroke width, so the shape stays true, while its outer edge sits half a width out plus a swell of up to half a width more. The swell eases between seeded knots about 70px apart, so the thickness varies. Open lines and arrows swell evenly on both sides and have round ends. The drawn line underneath has straight edges, corners within a fifth of a stroke width of true (capped at 1.2% of the shape's smaller side) and rounded with a radius of 1.6 stroke widths, and sampled curves smoothed with a drift of at most 0.15 stroke widths. Open paths keep their exact ends. A shape's fill follows the drawn line. Dashed and dotted are even strokes along the same line. Visual bounds pad lines by 1.6 stroke widths plus 3px to cover the swell. Earlier attempts: 0.2.193's ripple and nib variation looked lumpy and pinched corners; 0.2.194's sub-pixel bow was too faint to notice; 0.2.195 moved corners by up to half a stroke width, which skewed shapes into different ones; 0.2.196's curved edges could make shapes look squashed. It is stored as `"dash":"draw"`, and the retired `"solid"` reads as the same style, so existing files don't change. Previews re-render once because the renderer version changed.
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

### Text is Markdown (0.2.200)

Text shapes, sticky notes, shape labels and arrow labels are Markdown. Frame names stay plain.

**Rendering.** The canvas shows text the way the note editor's live preview shows a passage without the caret in it:

- bold, italic, strikethrough, `==highlight==` and inline code;
- headings (bold at the text size, as in notes), bullet, numbered and task lists (nested, with hanging indents), quotes, code blocks and rules;
- `[[wiki links]]`, Markdown links, bare URLs and `#tags`.

Every source line stays a line, as in the live preview, and escaping backslashes are hidden. Formatting derives its colors from the text color, so it follows the shape's color and reads on any fill:

- inline code, code blocks and tags get a tint of the text color;
- links are underlined;
- done tasks and strikethrough are dimmed.

Bold and italic use real faces: Shantell Sans bold and italic are vendored beside its medium face (`public/fonts`), and Inter's bundled semibold and italic faces load into the canvas and worker.

**Editing.** The text field is a CodeMirror editor running the note editor's own live preview:

- Syntax shows only around the caret.
- List continuation and indenting, Markdown auto-pairing (per the setting), and `[[` and `#` completion work as in notes.
- Escape or ⌘Enter finishes.
- A double-click puts the caret where it landed; Enter on a selected shape continues at the end.

The field uses the canvas's own metrics (`markdownMetrics` in `text.ts`, mirrored in `drawings.css`), so text stays in place when editing starts and ends.

**Clicking rendered text on the canvas:**

- A click on a task checkbox ticks or clears it, as one undo step.
- A link or tag opens when its shape is already selected, so selecting a shape, or double-clicking it to edit, never navigates away. The pointer cursor shows when a click would open something. ⌘-click opens a background tab.
- The second press of a double-click never opens a link.
- In View only, any click on a link opens it, and checkboxes don't change.

**Links in text are real links.** Wiki links, Markdown links, URLs and tags stay live in the searchable text (see [File format](#file-format)), so the drawing shows up in those notes' linked mentions and under those tags. Renaming a note rewrites its links in text and labels inside the shape data too: each text is renamed as the Markdown it is, then JSON-escaped.

### Math (0.2.201)

Drawing text renders TeX with the notes' syntax ([Math](math.md)):

- `$…$` is inline math, and `$$…$$` inside a sentence stays inline.
- `$$…$$` alone in its paragraph, and `$$` blocks on their own lines, are display math, centred with half a line of space above and below.
- Chemistry (`\ce`, `\pu`) works. So do the AMS, mathtools, cancel, color, boxes and arrows packages.
- Escaped and unpaired dollars stay text.
- An invalid formula shows its source in the note editor's error color.

**Why MathJax.** Notes typeset with KaTeX, which produces HTML that a canvas, the preview worker and SVG export can't draw. Drawings instead use MathJax 4 (Apache-2.0) with its TeX font, which is KaTeX's Computer Modern design. MathJax typesets without a DOM into SVG outlines. `mathjax.ts` flattens those into path data, and each formula paints as ordinary paths in the text color, with any `\color` kept. So the canvas, embed previews and SVG export are identical, stay sharp at any zoom, and need no font files. Formulas are 1.1 times the text size, as notes set KaTeX.

**Loading.** MathJax is a separate 1.9 MB chunk (about 700 KB gzipped). It loads only when some text contains math: on the canvas it loads on first use, and formulas are laid out again once it's ready; the preview worker loads it before rendering such a drawing. `vite.config.ts` maps MathJax's default font to the TeX font so the unused default isn't bundled. Workers build as ES modules so the worker can load the chunk on demand.

**Editing.** The text field renders formulas with the same outlines and sizes, so text stays in place:

- The caret on a formula reveals its source, as in notes.
- The equation tooltip previews the formula being edited.
- Math snippets, pairing and command suggestions follow the vault's Math settings.
- Formulas always render in drawings, whatever the rendering setting for notes, because previews are shared images.

## File format

A drawing is an ordinary Markdown note marked `drawing: v1` in frontmatter; other properties and notes above the generated block are kept.

- **Data block.** A ```` ```drawing ```` block holds one canonical record per line: fixed key order, with defaults and styles a type ignores omitted. It is wrapped in `%%` so Obsidian hides it.
- **Header line.** The first line carries first-page `bounds`, `pages` (when there is more than one) and `frames` sizes. The vault scan reads it without parsing shapes. Files written elsewhere without a header are measured from their shapes.
- **Compact ink.** Freehand points are stored as `b64:` strings: Int16 deltas in tenths of a unit plus a pressure byte. That is 5 bytes per point against about 18 characters of JSON, more than 2.5× smaller, which keeps heavy handwriting well under the 5 MB note limit. Arrays still parse.
- **Links.** `link` is a `[[wiki link]]` or a URL, repeated as `Link: [[…]]` in the searchable text.
- **Relations are flat, like Excalidraw.** `groups` lists enclosing group ids, innermost first; `frame` names the clipping frame; `page` is omitted on the first page. Arrow bindings are `{ id, nx, ny, precise }`, and bound endpoints are stored resolved, so previews and exports never need to resolve bindings.
- **Searchable text.** `## Drawing text` holds the text from text shapes, notes, labels and frame names. Headings, lists, emphasis and code are escaped so they never form structure. Wiki links, Markdown links, URLs and tags stay live (0.2.200), and renames rewrite this copy and the shape data together. Before 0.2.200 everything was escaped, because text was plain.
- **Forward and backward compatibility.** Records this version can't draw are carried through unchanged. Files from a newer format version refuse to open. First-increment records (`rect`, `ellipse`, two-point `line`) upgrade on load.

## Architecture

| Module | Responsibility |
|---|---|
| `model.ts` | Records, validation, canonical JSON, compact ink encoding, palette |
| `text.ts` | Font faces, measured and wrapped text layout (shared by all renderers) |
| `geometry.ts` | Rotation-aware outlines, bounds, hit, marquee, eraser, resize/rotate, geo polygons, arrow arcs, splines |
| `arrows.ts` | Binding anchors, endpoint resolution and outline clipping |
| `markdown.ts` | Markdown text as display lines: the live preview's rules with no caret, DOM-free for the canvas, worker and SVG export; task toggling; live reference ranges for the searchable text |
| `paint.ts` | Shape → paint operations (SVG path data, positioned text runs and their decorations, images), cached per record and font generation |
| `render.ts` / `svg.ts` | Canvas 2D and SVG renderers of the same operations; frames clip their contents |
| `snapping.ts` | Edge/center snaps with guides, grid |
| `store.ts` | Shapes and pages, batched undo history |
| `editor.ts` | Camera, tools, selection, handles, pages, clipboard, export, two-layer canvas rendering |
| `DrawingView.tsx` | Persistence through the shared draft; toolbar, style panel, menus, frame-name field |
| `DrawingTextField.tsx` | The Markdown text field: CodeMirror with the note editor's live preview, list commands, pairing, completion and math typing |
| `math.ts`, `mathjax.ts`, `field-math.ts` | Math: the lazy MathJax loader and bounded cache; TeX to flattened outlines; the text field's formula widgets |
| `previews.ts`, `preview.worker.ts`, `embed.ts` | Embed catalog, worker rendering, image embeds |

**Canvas rendering:**

- A scene layer holds every shape, and an overlay holds the shape being created plus the selection UI.
- Drawing a stroke therefore repaints one shape per pointer move, however large the drawing.
- Paint operations and their `Path2D` objects are cached per immutable record.
- The editor runs headless for tests: `PointerInput` drives the same tool state machines as DOM events.
- Text is laid out again once the real fonts load, and when a drawing loads. This refit isn't an undo step and doesn't save by itself; the next save includes it. The preview worker fits text the same way, so embeds match the canvas even for text stored by an earlier version.

## Why previews stay fast

We don't have Excalidraw's code in this repo, but its likely cost pattern is clear: each embed separately parses and decompresses its scene, then exports an SVG on the main thread whenever it renders. We avoid that cost at every layer:

1. **No editor in notes.** Every embed is a plain `<img>`. The drawing engine loads only when a canvas opens; perfect-freehand is absent from the main bundle.
2. **Layout without I/O.** The vault scan records each drawing's size, frame sizes and content revision (`NoteInfo.drawing`). Embeds set `width`/`height` synchronously, and CodeMirror receives `estimatedHeight`, so offscreen lines already have their real height.
3. **Content-addressed cache served natively.**
   - Previews are PNGs in app data (`drawing-previews/`), named `<content sha256>-d<renderer>-<tier>[-f<frame>]`.
   - They are served by the `brain-drawing:` protocol with immutable caching, bounded at 384 MB, oldest pruned first.
   - A cache hit sends no bytes over IPC and keeps nothing in the JS heap.
4. **Misses render off the main thread.**
   - One or two workers render misses on OffscreenCanvas with the editor's own renderer and fonts, including attachments. A drawing with math loads MathJax into the worker first; others never load it.
   - The queue is newest-first, and concurrent requests for one image share a job.
   - The main process only validates and stores.
5. **Sized for display.** Tiers of 480, 960 and 1920 device pixels are capped at 4 megapixels. `![[Drawing|400]]` decodes small bitmaps.
6. **Live updates without flicker or backlog.**
   - When a drawing's save lands, embeds near the viewport keep their current picture until the new revision has rendered and decoded, then swap picture and size together. Embeds elsewhere refresh when scrolled near the viewport.
   - Each drawing, size and frame has at most one running and one waiting render; later saves join the waiting one, because jobs read the file when they start.
   - The worker fetches the drawing (`brain-drawing://source/`) and hashes it itself, so large drawings never pass through the note's thread.
   - Saves re-serialize only changed shapes.
   - After a drawing view that had edits closes or hides, its likely preview size renders in the background.

## Integration

- **Opening.** Drawing notes open on the canvas in their normal note tab: Edit drawing, View only, or Markdown source. Tabs, history, rename, move, delete, bookmarks, search and links all work unchanged.
- **Saving.** The canvas serializes 300 ms after edits settle (at most every 2 s, never mid-gesture) into the **shared draft**. Autosave, conflicts and close protection therefore behave as for notes. The autosave `prepare` port commits buffered canvas edits before any flush.
- **Creating.** **New tab → Drawing** creates `Drawing YYYY-MM-DD HH.mm.ss.md` in the inbox. **`/drawing`** in a note creates one, inserts `![[…]]` at the cursor and opens it in a split. An opened drawing takes keyboard focus when its pane is active, so drawing can start at once and the note shows the new embed as a preview. Embeds resolve drawings by name, never by guessing an extension, because timestamped names end in what looks like one (`10.43.51`). Clicking an embed whose drawing is already open reveals and focuses that tab rather than opening another (the workspace-wide `reveal` open option).
- **Embedding.**
  - Syntax: `![[Drawing]]`, `![[Drawing.md]]`, `![[Drawing|400]]`, and `![[Drawing#Frame name]]` (just that frame, cropped to its edges).
  - Clicking or pressing Enter opens the drawing. ⌘/Ctrl or middle click opens a background tab; Shift opens a split.
  - Embeds work in live preview and Read, and **Edit embed** exposes the source.
- **Indexing.** Search, blocks, mentions, tags and draft analysis index the note's Markdown plus the canvas text, never the shape data.

## Limits

- **Theme.** Dark palette only (all current themes are dark). The preview key has a renderer/palette slot for light themes.
- **Text.** Tables, embeds, HTML and callouts show their Markdown source, in the code font for tables and HTML blocks. Links in text aren't followed with Shift, which toggles selection on the canvas.
- **Math.** Formulas don't wrap across lines. `\newcommand` and `\def` aren't available, so each formula depends only on its own source. Math inside tables shows its source. Characters the TeX font lacks (such as CJK) fall back to a system serif.
- **Connectors and shapes.** There are no elbow arrows, draggable arrow-label positions, image cropping, or embed/bookmark shapes.
- **No explorer icon for drawings.** Drawings show as ordinary notes in Files.
- **Obsidian cannot edit these files.** Obsidian's Excalidraw and tldraw plugins can't edit them; Obsidian shows the notes and hides the data.

## Validation

**Unit tests:** `npx vitest run tests/drawings.test.ts` (36 tests) covers:

- the format round-trip and escaping, first-increment upgrades, the compact ink encoding, and knowledge text with live links and tags but inert structure;
- rotation-aware geometry, every geo outline, arcs, resize, flip and rotate;
- arrow binding resolution and history;
- headless editor flows: creation with every tool, arrow binding that follows moves, groups (entering a group, align, distribute, flip), frame adoption and crop, rotation with 15° snapping, alt-drag duplicate, paste remapping, pages with undo, ⌘ snapping, and SVG export;
- shape links: text-section references, rename rewriting inside drawing data, badge following, URL paste;
- embed and frame resolution, inbox creation, attachments (Obsidian folder setting, magic-byte validation), and the preview cache;
- Markdown text: the line model against the live preview's rules, layout (headings, hanging list indents, words spanning styles), paint (bold and italic faces, tints beneath text, link and task spots), canvas clicks (links in selected text, checkboxes with undo, the double-click guard, View only), and renames inside text and labels;
- math: inline, display and block formulas in the line model (including formulas spanning lines), source shown until MathJax loads, outlines that grow rows and center display math, paint in the text color, SVG export, the error fallback, and inert TeX in the searchable text.

**Desktop test:** `npm run test:drawings` runs the hidden Electron app on a temporary vault:

- a reserved embed size before load, and a stored preview;
- click-to-open, drawing, and first-increment upgrade on save;
- undo and redo, and a refreshed preview after navigating back;
- Markdown text: the live-preview field hides syntax away from the caret, the text saves as typed with its wiki link live in the searchable text, a canvas click ticks its checkbox, and its link shows the pointer once the text is selected;
- math: a pasted formula renders in the field away from the caret and shows its source beside it, saves as typed, and stays inert in the searchable text; the refreshed embed preview then renders it in the worker;
- on a new page: bound arrows that follow a moved shape, label editing, rotation from the handle, grouping, frame adoption, image insertion into the vault, and Copy as PNG onto the system clipboard;
- launcher creation;
- `![[Sketch#Frame 1]]` embeds, and `/drawing` inserting and opening a new drawing in a split, with the timestamped embed rendering as a drawing;
- a 160-embed gallery scrolled cold and warm, a cached relaunch, and a 3,000-stroke canvas panned and zoomed.

**Measured September 26, 2026** (hidden window). The regression ceilings are the spec's 33 ms p95 and 50 ms max.

| Workload | Frame p95 | Frame max |
|---|---|---|
| Gallery, cold (40 previews rendering) | 10.1 ms | 11.5 ms |
| Gallery, warm | 11.0 ms | 14.2 ms |
| 3,000-stroke canvas pan | 10.1 ms | 10.4 ms |
| 3,000-stroke canvas zoom | 9.8 ms | 10.5 ms |
| 10,000 strokes, everything in view (probe) | 14.6 ms | 17.6 ms |

**Live embeds:** `npm run test:drawing-live-embeds` puts a note in Read view with 160 embeds of one drawing (all mounted) beside that drawing and draws continuously for 8 seconds. It samples every frame for timing and for any visible embed that is blank. Measured September 26, 2026:

| Drawing | Frame p95 | Frame max | Blank frames | Renders | Final save → embeds updated |
|---|---|---|---|---|---|
| 300 strokes | 9.3 ms | 9.4 ms | 0 | 3 | ~0.1 s |
| 3,000 strokes | 9.3 ms | 9.4 ms | 0 | 3 | ~0.2 s |

Before these changes the same scenario showed 6–8 frames with a blank embed during each refresh; drawing responsiveness was already unaffected.

**Visual review:** `node archive/electron/scripts/capture-drawings.mjs` writes screenshots of every shape type, handles, menus, the shortcuts dialog, label editing, embeds and the narrow layout.

## Native app (October 19, 2026)

The native app (`native/`, Rust and gpui) opens, edits and embeds the same drawing files; details, checks and measurements are in [native/README.md → Drawing applet](../native/README.md#drawing-applet). Decisions:

- **Same files, byte for byte.** `crates/drawing` ports `model.ts`, `format.ts` and the rest module by module, and `canvas_core::json` reproduces `JSON.parse`/`JSON.stringify` (key order, number printing, escaping), so either app can save a drawing the other wrote without changing a byte it didn't edit. A 286-drawing corpus generated with the Electron code (`archive/electron/scripts/native-editor/drawing-fixtures.ts`) checks both directions. Unpaired surrogates in text become U+FFFD, the one difference Rust strings force.
- **A shared canvas foundation.** What isn't specific to drawings (geometry, camera, spatial index, z-order keys, ink outlines, undo history, text shaping, rasterizing, tiles) is `crates/canvas_core`, for the Artboard and later canvases.
- **Same look.** Paint (`paint.ts`), the seeded inked stroke, hatching and text layout are ported rule for rule; the fonts are the same files (`public/fonts`' WOFF2 decompressed to TrueType with fontTools, `native/crates/canvas_core/fonts/README.md`), shaped with HarfRust through parley and rasterized by vello_cpu.
- **Tiles instead of a scene canvas.** Committed shapes render to 512-pixel tiles off the UI thread and draw as images; what a gesture changes draws as one picture above them. Frames cost the same with 50 shapes or 5,000.
- **Text field.** The note editor's `editor_core` commands over the shape's text, painted by the canvas's own renderer with the caret's lines showing their source, so text doesn't move when editing starts or ends.
- **Math** goes through the native KaTeX port (`crates/math`), flattened to outlines as `mathjax.ts` flattens MathJax's; KaTeX's fonts are the same Computer Modern design as the MathJax TeX font, with small metric differences.
- **Previews** keep the Electron cache's layout and key grammar (`<sha256>-d<renderer>-<tier>[-f<frame>]`) in the native app's own support folder, with renderer number 101 so its pictures never mix with the Electron app's; an Electron-cached picture of the same revision is used when there is one. The vault index records each drawing's size, frames and SHA-256, so embeds reserve their box before anything loads.

## Keys in the app's keymap (November 3, 2026)

The tool letters are one table (`drawing::editor::TOOL_KEYS`) that the key handler reads and Settings → Hotkeys, `?` and which-key list (never bound). In Vim mode a tapped Space is the leader and Space held while dragging pans; a shape's text has normal mode. See [keymaps.md → Canvases](keymaps.md#canvases).
