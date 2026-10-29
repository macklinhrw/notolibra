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

- **Seventh patch** (`src/fast/corner_guard.rs`, new; hooks in `src/style.rs` (`Style::paint`), `src/window.rs` (`paint_quad`, `paint_drop_shadows`), `src/fast/mod.rs` and the exports in `src/gpui.rs`; marked "Notolibra patch"): the corner guard, off unless `set_corner_guard(true)`. It finds two faults rounded surfaces hide (docs/design-system.md, Corners and shadows):
  - A quad within a rounded element that reaches past the element's curve, when the element has a fill or edge and doesn't clip its content. A rectangular clip's square corners count, so a scrolled list under a rounded edge is caught.
  - A drop shadow drawn inside a clip whose edges are each within 4 px of its element's, so it shows only in the element's corners.

  Each fault is logged once as `corners: FAIL …` with logical bounds (at most 32) and kept for `corner_faults()`. `capture::move_offscreen` turns it on for every hidden run. Found by the launcher popup's corners (October 22, 2026): its wrapper's shadow was clipped by the dialog's content box. With the old layout restored, the guard reports that fault; with the fix, it reports none. gpui-fast's own test suite doesn't build from this copy (missing example assets), so the geometry was checked separately.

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
- **Patch:** the Electron menus' metrics from `.explorer-menu` in `src/styles.css`: 12.5 px text, 14 px icons and check marks, a 13 px submenu chevron, an 8 px icon gap, 26 px rows with 5 px corners and no gap between them, 1 px separators with 3 px / 4 px margins, 4 px padding, at least 180 px wide; disabled rows at half opacity. A custom row (`PopupMenuItem::element`) may shrink below its content (`min_w_0`), so the menu's maximum width holds: List tabs' long titles ran past its right edge, close buttons with them, until October 22, 2026 (`NOTOLIBRA_PANES_TEST=tab-list`). Item, submenu and label rows keep their label on one line and ellipsize it (`menu_label`): rows are 26 px high and the label was a flex item at its full width, so a long page, workspace or pane title ran past the menu's edge, taking shortcuts, check marks and chevrons with it (October 22, 2026).

- **Second patch** (`src/button/button.rs`, `Button::icon_size`, marked "Notolibra patch"): a public setter for the icon's size. Upstream sizes a button's icon from the button (three quarters of an explicit size, so a 28 px pane-header button drew a 21 px icon), and the setter it has is crate-private. The Electron app sizes icons apart from their buttons (15 px icons in 28 px buttons); `crate::icons::button` sets both (native/README.md, Icons).

- **Third patch** (`src/input/state.rs`, `sync_focused_input_registry`, marked "Notolibra patch"): every text input, as it renders, reads the window state (through gpui-base's `Root`) to see whether its focus changed. GPUI Fast counted that as the drawing view reading `Root`, so every view holding an input (Files' filter, the browser's address field, the PDF toolbar), and the whole pane workspace around them, was built again whenever `Root` drew: on each redraw of a window layer (the Pomodoro widget's every tick and drag move, the ⌘K palette, dialogs, Settings). The read now goes through `App::untracked`; only a focus change updates the window state, as before. `NOTOLIBRA_PANES_TEST=idle` counts workspace renders while `Root` redraws: 40 in 40 frames before, 0 after (October 18, 2026).

- **Fourth patch** (`src/button/button.rs`, `Button::render`, marked "Notolibra patch"): every enabled button shows the pointing hand. Upstream keeps the arrow (the desktop convention) except on link and text buttons; the Electron app gives every `button` `cursor: pointer` (`src/styles.css`), and Macklin expects the hand on what can be clicked (October 20, 2026).

- **Fifth patch** (`src/dialog/entrance.rs` and `src/dialog/dialog.rs`, `DialogEntrance::Settle`, `settle_shadow`, the settle rim, marked "Notolibra patch"): a dialog entrance that fades in at its resting place while its shadow and a faint rim (the theme's foreground at 16%) contract onto it from 14 px outside, over the theme's normal duration (180 ms) and enter easing. It reads as macOS's centred entrance, which starts slightly larger and settles, without scaling the content: GPUI transforms only sprites and SVGs. Upstream's entrances slide down from the window's top (the default), fade, or settle from just above. `ui::open_dialog` uses it for every dialog (Macklin, October 22, 2026, of the launcher popup: not the animation from the top, rather macOS's). Reduced motion shows it at rest, as the others.

- **Sixth patch** (`src/dialog/dialog.rs`, marked "Notolibra patch"): the dialog's surface radius, when styled, drives two things. The settle rim follows it (upstream uses the theme's `radius_lg`). The content's clip, which upstream makes rectangular, is rounded to it, concentric inside the surface's edge and padding, and square at the bottom when there's a footer. Content that reaches the surface's edge now stops at the curve. `ui::Dialog::unframed(radius)` sets the radius for content that draws its own frame, such as the launcher popup (docs/design-system.md, Corners and shadows).

- **Seventh patch** (`src/root.rs`, `WindowState::style`, marked "Notolibra patch"; October 25, 2026): the window's root fills the window with the theme's background only while the window is opaque. Translucent panes make it transparent (native/README.md → Pane workspace → Translucency and blur), and the fill, on the base surface under every pane, showed through them as black. The workspace notifies the root when the window changes, since a cached root would replay its fill.

- **Eighth patch** (`src/menu/popup_menu.rs`, `PopupMenu::closed_by_press`, marked "Notolibra patch"; October 27, 2026): a menu dismissed by a press outside it remembers where that press landed. A menu closes in the press's capture phase, before the trigger under the pointer hears it, so a trigger that opens its menu on a click found it closed and opened it again: a second click on a trigger flashed its menu back open. Owners that open a `PopupMenu` themselves (the ribbon, a page's `<select>`) record that press for their trigger (`ui::press`; docs/design-system.md, Overlays → Triggers toggle). `DropdownMenu` and `Popover` triggers already toggled (gpui-base's popover acts only when its open state is the one it drew).

- **Ninth patch** (`src/root.rs`, `observe_dialogs`, exported from `lib.rs`, marked "Notolibra patch"; October 27, 2026): a view can observe the window's dialog state, so it hears dialogs open and close; `f` gets the number of open dialogs and runs only when it changes. A dialog drawn at the floating panes' opacity is blurred beneath by the workspace (native/README.md → Translucency and blur → Dialogs); closing a dialog runs no callback, so without this the blur stayed after it closed.

- **Tenth patch** (`src/dialog/dialog.rs`, `Dialog::overlay_tint`, marked "Notolibra patch"; October 27, 2026): a dialog's overlay can take its own colour instead of the theme's. A translucent dialog's is clear, so what is under it shows as under a floating pane; the overlay still takes presses.

- **Eleventh patch** (`src/floating.rs`, new; wrappers in `src/menu/popup_menu.rs`, `src/popover.rs` and `src/tooltip.rs`, marked "Notolibra patch"; October 28, 2026): every floating surface takes the app's floating opacity. `floating(child, corner)` wraps a surface. Drawn on the overlay at an opacity under 1, it fades the surface as one, hides its soft shadows and reports its bounds (`floating::frames`); gpui-fast's eleventh patch provides the hooks. After each draw it forgets surfaces no longer drawn and runs `on_frames`' hook when the list changed. Inside a pane, or inside something already faded, it changes nothing. `ui::Panel`, `ui::popover_at`, `ui`'s tooltips and toasts use it too, and `ui::dialog_frames` includes its frames, so the workspace blurs under them as under dialogs (Macklin, October 28, 2026: "standardize the background color of dialogs, popovers, anything floating -- same background colors, same transparency").
- **Twelfth patch** (`src/floating.rs`, `set_row_colors`, `row_hover`, `row_selected`; `src/menu/menu_item.rs`, `src/searchable_list/item.rs`, `src/input/popovers/completion_menu.rs` and `code_action_menu.rs`; `src/dialog/dialog.rs`, `Dialog::shadowless`; marked "Notolibra patch"; October 29, 2026): floating rows (menu items, dropdown list items, completion and code-action rows) light with the app's floating hover and selected colours (`ui::set_theme` sets them from `ui::Colors::floating_hover` and `floating_selected`), not the theme's `accent`, which in Tokyo Night sat barely above the menu's fill (Macklin: the ⋯ dropdown's highlight "looks bad and low contrast, especially with transparency"). A dialog can drop its drop shadow: under a translucent dialog the shadow showed through and darkened it, which is why the launcher read darker than the palette. docs/design-system.md → The floating material.

Remove this vendored copy if upstream makes menu metrics and button icon sizes configurable, keeps inputs from depending on the root, and offers a centred dialog entrance.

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

## libghostty-vt (Ghostty 15ff186f)

Ghostty's terminal library (MIT, https://github.com/ghostty-org/ghostty at `15ff186f65ca0bdbd1fa397ab03908d59de16463`, the revision in `libghostty-vt/VERSION`; licence in `libghostty-vt/LICENSE`), unmodified and prebuilt, as T3 Code vendors its WebAssembly build: `lib/aarch64-apple-darwin/libghostty-vt.a` (static, debug info stripped) and `include/`, built by `../scripts/build-libghostty-vt.sh` with Zig 0.16. `crates/terminal_core` links it (native/README.md, Terminal applet). Rebuild it with the script when the pin changes, and update `VERSION` first.
