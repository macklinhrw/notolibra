# Vendored crates

## gpui-fast-macos 0.1.9

Copied from crates.io `gpui-fast-macos` 0.1.9 (Apache-2.0, https://github.com/longbridge/gpui-fast; licence in `gpui-fast-macos/LICENSE`) and patched in `src/fast/composition.rs` (`send_window_event`, marked "Notolibra patch") and `src/window.rs` (the fourth and fifth patches):

- **Upstream:** a mouse press that begins on GPUI content loses its drag and release events once the pointer moves over a composited native view. The native view under the pointer receives them instead.
- **Effect here:** a pane divider dragged across the embedded browser page stopped following the pointer.
- **Patch:** presses that begin on GPUI content keep their drag and release events with GPUI.

- **Second patch** (`send_window_event`, marked "Notolibra patch"): a mouse-moved event clears a native view's recorded owner. AppKit sends mouse-moved only while no button is held, so an owner still recorded then has lost its release, and the next click's release would otherwise go to the native view.

- **Third patch** (`send_window_event` and `frame_claims`, marked "Notolibra patch"): AppKit resizes a window from a band inside its frame along the edges and corners (on macOS 26 about 2 pt at the top, 3 to 4 pt at the other edges, 10 pt at the corners), and the window's frame view claims presses there in its hit test. Upstream routes a press by the content view's hit test, which can't see that band, so over a composited native view the press went to the view.
  - **Effect here:** the window couldn't be resized from an edge or corner over the embedded browser page, nor filled to the screen's edge by a double-click there. The page runs to the window's right and bottom edges, so the bottom-right corner never resized (Macklin, October 18, 2026).
  - **Patch:** a press the frame view claims (the resize band, the window buttons) goes to AppKit, as it would without native views.
  - **Check:** `NOTOLIBRA_WINDOW_TEST=1` (`crates/app/src/window_check.rs`; native/README.md, Pane workspace).
- **Fourth patch** (`src/window.rs`, `can_start_external_drag`, marked "Notolibra patch"): upstream lets any gpui drag that leaves the window become a system drag (`beginDraggingSessionWithItems:`), and the window server draws its image on the screen wherever the window is. A hidden verification run's window is off-screen and its events are synthetic, so such a drag would draw over the person's windows, as a page's drag did through the engine on October 18, 2026 (native/README.md, Background verification).
  - **Patch:** a system drag starts only from a window that is visible, on a screen and not occluded, with the left button really held (`NSEvent.pressedMouseButtons`). The app has no external drag payloads yet, so nothing else changes.
- **Fifth patch** (`src/fast/composition.rs`, `build_overlay_view_class`, and `src/window.rs`, `accepts_first_mouse` made crate-visible, marked "Notolibra patch"): GPUI's overlay views (`GPUIOverlayView`, which take deferred draws over native views) answer `acceptsFirstMouse:` as the base view does. Upstream's don't, so AppKit kept a click on an overlay in an inactive window to activate the window, while the same click on the base view went through.
  - **Effect here:** a menu, dialog or button drawn over the browser page took two clicks when the window wasn't active, and Zen mode's exit button, over the page, never took a click in the hidden checks (October 18, 2026).
  - **Check:** `NOTOLIBRA_ZEN_TEST=1` clicks the exit button with AppKit events (native/README.md, Pane workspace → Zen mode).

Remove this vendored copy when upstream fixes the routing (not yet reported upstream).

## gpui-fast 0.1.9

Copied from crates.io `gpui-fast` 0.1.9 (Apache-2.0, https://github.com/longbridge/gpui-fast; licence in `gpui-fast/LICENSE`) and patched in one place, `src/fast/composition.rs` (`release_stale_capture`, marked "Notolibra patch"):

- **Upstream:** a press on a composited native view captures the pointer until its release. When AppKit drops that release (a drag Chromium hands to the system, a menu that tracks the mouse, the window losing focus mid-press), the capture never ends, and every later click goes to the native view.
- **Effect here:** after using the embedded browser page, nothing outside it could be clicked (October 17, 2026).
- **Patch:** a pointer move with no button held, or the same button pressed again, ends a stale capture. The browser pane also sends Chromium the release it missed.
- **Check:** `NOTOLIBRA_EDITOR_TEST=1 NOTOLIBRA_EDITOR_VIEW=1 NOTOLIBRA_EDITOR_LOST_PRESS=1` presses on the page without releasing, moves over the note, clicks it, and logs where the caret went.

- **Second patch** (`src/fast/dependencies.rs`, `App::untracked`, marked "Notolibra patch"): runs a closure without recording what it reads as a dependency of the view being drawn. gpui-component's input uses it (below).

- **Fourth patch** (`src/fast/composition.rs`, `WindowComposition::set_input_insets`, marked "Notolibra patch"): a native surface can keep the pointer with GPUI content behind it within a margin of its edges while still drawing there. The browser page fills its pane and the pane divider's 4 pt grab area, half over the page's left edge, still drags (October 18, 2026; `NOTOLIBRA_EDGES_TEST`). The input area is the surface's bounds less the insets, in both GPUI's hit test and the native-input target.

- **Third patch** (`src/window.rs`, the `on_moved` callback, marked "Notolibra patch"): AppKit reports a window move synchronously, so a window moved inside a gpui update found App borrowed; the move was dropped and gpui logged "RefCell already borrowed". Every hidden check moves its window off-screen inside an update (`capture::move_offscreen`), so this happened once per verification run (October 18, 2026). The move is now applied once App is free.

- **Fifth patch** (`src/scene.rs`, `PolychromeSprite`; `src/window.rs`, `ImageQuad` and `Window::paint_image_quad`; the sprite constructors in `src/window.rs`, `src/fast/layers/paint.rs`, `src/fast/rounded_clip_scene.rs` and the tile hash in `src/fast/layers/tiles.rs`; marked "Notolibra patch"): upstream draws an image only as an axis-aligned rectangle of the whole texture, sampled linearly. The Artboard turns, mirrors, crops and shows pixel art crisp at any zoom, and draws large images as tiles of one mip level, so a sprite can now carry `flags` (`TRANSFORMED`, `NEAREST`, and which of its four edges are antialiased), a `transformation` (the parallelogram `origin + u·e₀ + v·e₁` it fills) and a `source` rectangle in texels. `paint_image_quad` draws one; every other sprite is unchanged (`flags: 0`). The shader half is in `gpui-fast-apple` (below). `NOTOLIBRA_IMAGES_TEST=1` draws turned, mirrored, cropped and nearest-sampled quads in a hidden window and checks their pixels (`crates/app/src/images/check.rs`; native/README.md, Artboard and Library).

- **Sixth patch** (`src/fast/retained.rs`, `Window::reuse_retained_prepaint`, marked "Notolibra patch"): a view's prepaint is reused by copying its range of the last frame, checked by shifting the range's end. When fonts change mid-frame (Reading view's heading sizes loaded the first time), the line layouts recorded so far are cleared, so a range spanning the change ends below its start: shifting it underflowed, a panic in development builds (dependencies keep overflow checks) and a wrong check in release ones. A range across font generations is now never copied whole, the fallback the check already had. Found by the editor's fuzz check (`NOTOLIBRA_EDITOR_FUZZ`, native/README.md; October 20, 2026): in Reading view, a blocked Backspace after a text change panicked 1 run in 2.

Remove this vendored copy when upstream fixes it (not yet reported upstream).

## gpui-fast-apple 0.1.9

Copied from crates.io `gpui-fast-apple` 0.1.9 (Apache-2.0, https://github.com/longbridge/gpui-fast; licence in `gpui-fast-apple/LICENSE`) for the shader half of gpui-fast's fifth patch, marked "Notolibra patch" in `src/shaders.metal`:

- **Vertex:** a `TRANSFORMED` polychrome sprite's corners are its parallelogram's, pushed out a pixel along the antialiased edges; the fragment gets each corner's u, v.
- **Fragment:** the texel at (u, v) within `source`, kept half a texel inside the tile so neighbouring atlas tiles never bleed in, sampled by a nearest sampler with `NEAREST`; coverage along antialiased edges from `fwidth`, so turned images have smooth edges and the seams between an image's tiles don't show. Untransformed sprites take upstream's path.
- `build.rs` generates the shader header from the scene types with cbindgen; `src/fast/release_gpui/src/scene.rs` is a copy of `gpui-fast/src/scene.rs` for it, and must match it.

Remove this copy with gpui-fast's fifth patch.

## gpui-component 0.7.3

Copied from crates.io `gpui-component` 0.7.3 (Apache-2.0, https://github.com/longbridge/gpui-component; licence in `gpui-component/LICENSE-APACHE`) and patched in `src/menu/popup_menu.rs` and `src/menu/menu_item.rs` (marked "Notolibra patch"):

- **Upstream:** menu rows use `text_sm` (14 px at the 16 px rem) with `xsmall` icons (12 px), a 4 px icon gap, 2 px separators and spacing between rows. None of it can be set per menu: the label inherits the row's size and the icon size is fixed.
- **Effect here:** every native context and dropdown menu (file explorer, note ⋯, pane menus, mentions sort) was larger and looser than the Electron app's.
- **Patch:** the Electron menus' metrics from `.explorer-menu` in `src/styles.css`: 12.5 px text, 14 px icons and check marks, a 13 px submenu chevron, an 8 px icon gap, 26 px rows with 5 px corners and no gap between them, 1 px separators with 3 px / 4 px margins, 4 px padding, at least 180 px wide; disabled rows at half opacity.

- **Second patch** (`src/button/button.rs`, `Button::icon_size`, marked "Notolibra patch"): a public setter for the icon's size. Upstream sizes a button's icon from the button (three quarters of an explicit size, so a 28 px pane-header button drew a 21 px icon), and the setter it has is crate-private. The Electron app sizes icons apart from their buttons (15 px icons in 28 px buttons); `crate::icons::button` sets both (native/README.md, Icons).

- **Third patch** (`src/input/state.rs`, `sync_focused_input_registry`, marked "Notolibra patch"): every text input, as it renders, reads the window state (through gpui-base's `Root`) to see whether its focus changed. GPUI Fast counted that as the drawing view reading `Root`, so every view holding an input (Files' filter, the browser's address field, the PDF toolbar), and the whole pane workspace around them, was built again whenever `Root` drew: on each redraw of a window layer (the Pomodoro widget's every tick and drag move, the ⌘K palette, dialogs, Settings). The read now goes through `App::untracked`; only a focus change updates the window state, as before. `NOTOLIBRA_PANES_TEST=idle` counts workspace renders while `Root` redraws: 40 in 40 frames before, 0 after (October 18, 2026).

- **Fourth patch** (`src/button/button.rs`, `Button::render`, marked "Notolibra patch"): every enabled button shows the pointing hand. Upstream keeps the arrow (the desktop convention) except on link and text buttons; the Electron app gives every `button` `cursor: pointer` (`src/styles.css`), and Macklin expects the hand on what can be clicked (October 20, 2026).

Remove this vendored copy if upstream makes menu metrics and button icon sizes configurable, and keeps inputs from depending on the root.

## blitz-dom 0.3.0-beta.4

Copied from crates.io `blitz-dom` 0.3.0-beta.4 (MIT OR Apache-2.0, https://github.com/DioxusLabs/blitz, `packages/blitz-dom` at 92b11f1b; the crate ships no licence file, its terms are in `Cargo.toml`) for the EPUB reader (`crates/epub_engine`), and patched in these places, each marked "Notolibra patch":

- **`src/hyphenation.rs`, `layout/construct.rs` (`build_inline_layout_into`):** a hook the reader sets (`epub_engine::hyphenate`) sees each inline formatting context's text before it is built and returns characters to insert: soft hyphens where Chromium would hyphenate, and word joiners where Chromium stops hyphenating a word. They go into the laid-out text only, never the DOM, so DOM offsets and EPUB CFIs are unchanged.
- **`src/small_caps.rs`, the same function:** `font-variant: small-caps` in a font without `smcp` is synthesized as Blink does (`SmallCapsIterator`): letters with an uppercase form in uppercase at 0.7 of the size.
- **`layout/inline.rs`:** `text-wrap: pretty` (another hook, `set_pretty_hook`): after greedy breaking, lines the vendored Parley's score breaker moves are broken again at the width that ends them there, then given back their real width for alignment.
- **`stylo_to_parley.rs` (`style`):** on macOS the generic families are Chromium's single defaults (Times, Helvetica, Courier, Apple Chancery, Papyrus). fontique adds Times New Roman to `serif`, which has Arabic and Hebrew glyphs that Times lacks, so right-to-left text in a serif stack took a different font (and different line breaks) from the Electron reader.

Remove the patches if Blitz gains hyphenation, small-caps synthesis and `text-wrap-style`.

## parley 0.12.0

Copied from crates.io `parley` 0.12.0 (Apache-2.0 OR MIT, https://github.com/linebender/parley at 6e1143dd; licences in `parley/LICENSE-APACHE` and `LICENSE-MIT`) and patched, each place marked "Notolibra patch":

- **Hyphenated breaks** (`layout/line_break.rs`, `layout/data.rs`, `builder.rs`): a break after a soft hyphen is an opportunity only when the hyphen fits too, and the line's advance then includes the hyphen, so justification leaves it room (CSS Text 3 § 6.1, as Chromium measures it). `hyphen_advance` is the advance of U+2010, or U+002D when the font lacks it (Chromium's `HyphenString`). Upstream breaks after a soft hyphen as if it had no width and shows nothing. A word joiner the embedder inserted ends a word's hyphenation once the text before it fits (Blink stops hyphenating a word once only its trailing punctuation overflows). The embedder draws the hyphen (`epub_engine::chapter::paint_hyphens`).
- **`text-wrap: pretty`** (`layout/pretty.rs`, `Layout::pretty_line_widths`): a port of Blink's `ScoreLineBreaker` and `LineBreakCandidateContext` (BSD-3-Clause, The Chromium Authors; notice in native/THIRD_PARTY_NOTICES.md): the last four lines of a paragraph are scored again when the greedy result ends in a short one-word line or two hyphenated lines.
- `Cargo.toml` adds `skrifa` 0.44 (already in the build through `parley_engine`).

Remove the copy if upstream gains hyphenation and `text-wrap-style`.
