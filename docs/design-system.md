# Design system

Notolibra's interface components, their tokens, and the gallery that shows them. Macklin asked (October 21, 2026) for one consolidated, reusable component library with flexible components and a standard design system across the whole app and all future code. They also asked for a demonstration applet showing every component in every state, to refine iteratively, built "similar to what shadcn aims to do for React, or Base UI, with the addition of Tailwind". The Electron app is not the model: its shared set (Tooltip, Popover, Kbd, IconButton) was incomplete too.

## What the app has now (audit, October 21, 2026)

`/tmp/nl-ds/audit.py` read 236 files and 117,483 lines in `native/crates/app/src`, excluding checks.

- **Two component sources, used unevenly.** gpui-component's styled `Button` (49 calls), `Input` (45), `Tooltip` (56), menus (39 imports), `Popover` (3), `DatePicker` (3), `Slider` (1) and `Checkbox` (1). Alongside them, hand-built `div`s: 16 toggles in 10 areas, 12 labels, 7 tabs, 5 buttons, 5 fields, 5 selects, 5 headings, 3 chips, 3 checkboxes, and one each of badge, card, kbd, toolbar, row, tooltip and empty state.
- **Most hand-built controls have no keyboard or accessibility behaviour.** `browsing/ui.rs`'s `button`, `primary` and `checkbox` are clickable `div`s. They have no focus, no Enter/Space activation, no focus ring and no accessibility role.
- **Fifteen palette copies.** Fifteen modules declare a `struct Pal` (plus four `Colors` and two `Palette`), each copying a different subset of the `appearance` palette roles.
- **No scales:**
  - About 26 text sizes (12 px ×282, 13 ×159, 11 ×110, 12.5 ×43, 14 ×27, 15 ×19, 11.5 ×16, …).
  - 17 corner radii (6 ×168, 4 ×48, 5 ×39, 8 ×35, 12 ×33, 7 ×33, 10 ×20, …).
  - About 25 spacing values.
  - Control heights 22, 28, 24, 36, 30, 20, 26, 33 and 38.
  - 158 literal `hsla`, 52 `rgb` and 30 `rgba` colours.
  - `UI_FONT` defined 10 times.

## The model: shadcn + Base UI + Tailwind, in gpui

| Web | Role | Here |
|---|---|---|
| Base UI | Unstyled behaviour: focus, keyboard, accessibility, dismissal, positioning, focus trapping | **gpui-base** (`gpui_kit::base`, already a dependency): `Button`, `Checkbox`, `Switch`, `Radio`/`RadioGroup`, `Toggle`/`ToggleGroup`, `Tabs`, `Slider`, `Popover`/`PopoverState`, `Positioner`, `Dialog`, `Tooltip`, `FocusTrapElement`, `Toast`, motion and reduced motion. Its primitives own interaction and expose semantic state styles (`selected`, `checked`, `disabled`) through gpui's `Styled`, and nothing visual. |
| Tailwind | Utility styling over a token scale | gpui's own `Styled` already is Tailwind (`p_2`, `gap_1p5`, `rounded_md`, `text_sm`, rem-based, 16 px rem). The design system adds the scales Tailwind's defaults don't fit for a dense desktop UI (type, control sizes, icons) and semantic colours, as tokens. |
| shadcn/ui | Owned, styled components with variants and sizes, built on the primitives, overridable per use (`className`) | **`native/crates/ui`** (`ui::`): our components. Each wraps a gpui-base primitive, styles it from tokens, and implements `Styled`, so a caller can still override anything (`ui::Button::new(..).w_full().mt_2()`). We own the code, so it is changed in place rather than configured. |

gpui-component, the styled layer gpui-kit ships, stays only behind `ui` wrappers where rebuilding it isn't worth it yet: text editing (`Input`/`InputState`, with our vendored patch), menus (`PopupMenu`, patched metrics) and the calendar. New app code doesn't import `gpui_kit::component` directly.

## Architecture

```
native/crates/ui/                 crate `ui` (depends on gpui-kit only)
  src/lib.rs                      prelude, init
  src/theme.rs                    Theme global: semantic colours + scales; set by the app
  src/tokens.rs                   TextStyle, ControlSize, IconSize, Radius, Shadow, Motion
  src/styled.rs                   StyledExt: .text_style(), .focus_ring(), .surface()
  src/components/<one per file>   styled components over gpui-base
  src/gallery/                    the stories: every component's states, shown by the app
```

- **Independent crate.** `ui` knows nothing about vaults, panes or `note_model`. The app maps its palette (`appearance::Colors`, the `Var` roles) to `ui::Theme` in one place, `app_theme.rs`, which also keeps gpui-component's theme in step. A separate crate builds separately, keeps the boundary enforced, and leaves the gallery's stories next to the components.
- **One theme read per render.** Components call `ui::theme(cx)` as they render. A theme change replaces the global, and every window redraws, as appearance changes do now.
- **Components are `RenderOnce` builders.** Stateful behaviour stays in gpui-base's keyed state. A component that needs an entity (a text field's `InputState`, a popover's `PopoverState`) takes it from the caller.
- **Controlled values.** The caller owns values (`checked`, `selected`, `value`) and gets changes back through `on_change`, as in Base UI.
- **Every component implements `Styled`** where a root element exists, applied after its own styles. A caller's override wins, like `className` in shadcn.

## Tokens

### Colour (semantic, from the theme palette)

Components read only these roles. Note typography and syntax colours stay in `appearance`; they style content, not interface chrome.

| Token | From | Use |
|---|---|---|
| `background` | `--window` | window, dialogs' outer surface |
| `surface` | `--pane` | panes, popovers, menus, cards |
| `surface_sunken` | `--sidebar` | sidebars, tab strips, wells |
| `foreground` | `--text` | text |
| `muted_foreground` | `--muted` | secondary text, icons at rest |
| `border` | `--border` | dividers, card edges |
| `input` | `--control-border` | control outlines |
| `hover` / `hover_foreground` | `--hover` / `--hover-text` | ghost hover |
| `list_hover` / `list_hover_foreground` | `--list-hover` / `--list-hover-text` | rows |
| `accent` / `accent_soft` / `accent_hover` / `accent_foreground` | `--accent`, `--accent-soft`, `--accent-hover`, `--accent-ink` | selection, checked controls, links in chrome |
| `primary` / `primary_hover` / `primary_foreground` | `--button-background`, `--button-hover`, `--accent-ink` | the primary button |
| `selected` / `selected_foreground` | `--tool-active-surface` / `--tool-active-text` | selected toolbar items, segments |
| `ring` | `--accent` | focus rings |
| `danger`, `success`, `warning` (+ `_soft`, derived) | `--danger`, `--green`, `--warning` | status |
| `selection`, `scrollbar`, `link` | `--selection`, `--scrollbar`, `--interface-link` | |

### Timed motion

`ui::motion::Clock` is a timed animation's clock: it counts each frame as at most `MAX_STEP` (34 ms), so a slow frame never makes a motion skip ahead. `NOTOLIBRA_MOTION_SCALE` slows every clock for checks that picture motion frame by frame. Things that move together share a duration and easing: the ⌘K palette's glide and filter indicator are both 180 ms ease-out.

### Scales

- **Spacing.** Tailwind's 4 px grid with half steps, through gpui's utilities (`p_1` 4, `p_1p5` 6, `p_2` 8, `p_2p5` 10, `p_3` 12, `p_4` 16, …). Odd values (5, 7, 9, 14) go to the nearest step as modules migrate.
- **Radius.** `sm` 4, `md` 6, `lg` 8, `xl` 12, `full`. 5, 7 and 10 migrate to the nearest.
- **Type.** A desktop-dense ramp, all in the system UI font (`ui::FONT`, once). Each style fixes size, line height and weight:

  | Style | Size / line | Weight | Replaces |
  |---|---|---|---|
  | `caption` | 11 / 16 | regular | 11, 11.5 |
  | `small` | 12 / 16 | regular | 12 |
  | `body` | 13 / 20 | regular | 12.5, 13 |
  | `body_strong` | 13 / 20 | semibold | |
  | `large` | 14 / 20 | regular | 14, 15 |
  | `title` | 16 / 24 | semibold | 16 |
  | `heading` | 20 / 28 | semibold | 21 (dialog headings) |
  | `display` | 24 / 32 | semibold | |

- **Control sizes.** Heights on the 4 px grid: `xs` 20, `sm` 24, `md` 28 (default), `lg` 32, `xl` 36. Each size also fixes horizontal padding, gap, text style and icon size, so a button, select and field of one size line up in a row.
- **Icons.** Lucide at stroke 1.7 (`crate::icons::Assets`): `xs` 12, `sm` 14, `md` 16, `lg` 18.
- **Shadow.** `sm` (tooltips, the current segment, key caps), `md` (menus, popovers, toasts), `lg` (dialogs). T3 Code's depth, in dark shadows only: a contact line, then a drop that falls below and is pulled in at the sides (`md` CSS 0 18px 44px -18px / 80%, `lg` 0 24px 72px -20px / 90%). GPUI's blur radius is the gaussian's deviation, half of CSS's, so the code halves CSS blurs. `Elevation::rim` adds a lit 1 px top edge (an inset band 2 px deep, since GPUI paints a border over inset shadows; `rim_flush` for borderless fills). A longer `lg` drop (32 / 80) ran past what GPUI draws and ended in a hard line.
- **Control weight and disabled.** Control labels (buttons, segments, filter tabs, toasts' titles) take `tokens::CONTROL_WEIGHT` (medium). A disabled control is the whole control at `tokens::DISABLED_OPACITY` (0.64, T3 Code's; half opacity put quiet labels near 2.5:1).
- **Focus rings.** Keyboard focus only. Controls and rows: `focus::inset_ring` (2 px on the element's own edge, then a 1 px line of the window's colour inside), so it reads on any fill, its own included, and never covers a neighbour; a button turns its border into the ring's outer pixel (`focus::ring_within_border`), and an xs button's ring is that border alone. Small parts (a checkbox's box, a switch, a swatch): `focus::ring`, 2 px, 2 px outside.
- **Motion.** `fast` 120 ms, `normal` 180 ms, `slow` 260 ms, ease-out. Components honour the system's reduced-motion setting through gpui-base.
- **Layers.** Popups use gpui-base's `POPUP_PRIORITY`. Dialogs sit above popups, and toasts above dialogs.

### Corners and shadows

Rounded surfaces go wrong in ways that show only up close (October 22, 2026: the launcher popup's corners showed a darker square where the window behind should have shown, and its right edge was clipped off). GPUI clips content to a rectangle unless told otherwise. A shadow paints outside its element. A transparent border still takes room. So:

1. **One element owns the surface.** A surface's fill, edge, corners and shadow go on the same element. Never round a wrapper and fill the child inside it.
2. **Round content with `rounded_clip`.** `StyledExt::rounded_clip(radius)` rounds the corners and clips the content to them. Children can then be square and flush with the edge: fills, images, hover rows, scrolled lists. GPUI Fast clips to the curve only when both axes clip. `overflow_y_scroll` alone lets content show square past the corners, so scroll inside a child of the clipping element. `Panel` and framed dialogs clip this way; `floating_surface` doesn't, so add `.overflow_hidden()` to it when its content reaches the edge.
3. **Nest corners with `radius::inside`.** Something drawn inside a rounded shape, inset by `d`, gets `radius::inside(outer, d)`, so the two curves share a centre. A selected segment 2 px inside its track: `radius::inside(radius::MD, px(2.))`. An inner shape flush with the edge but with tighter corners pokes out of the curve.
4. **Shadows go on a layer's outermost surface.** `elevation` belongs on `Panel`, a dialog, a toast or a tooltip: the element nothing clips. Inside a clipping ancestor, the shadow shows only within that ancestor's box. When the clip is the element's own size, that means as a dark fill in the corners.
5. **Content that draws its own frame tells its host the radius.** `Dialog::unframed(radius)` rounds the dialog's surface to the content's corners, so the dialog's shadow, settle rim and content clip follow them: the launcher popup passes 20 px, the lightbox 12 px.
6. **A border that never shows is `border_0`.** A transparent border still takes its width. Keep a transparent border only to hold layout steady for one that appears in another state (a selected tile).
7. **No glows.** Shadows are dark and fall below a surface to show depth. Never draw coloured light: no hue-tinted shadows, halos or blurred colour behind things (Macklin, October 22, 2026: "we will never use glow effects in the app basically"). Selection and emphasis use fills, edges and text colour.

**The corner guard** (gpui-fast, vendor/README.md) finds faults 1–4 as they are drawn. During verification runs it logs `corners: FAIL …` with the element's bounds for either fault:
- a fill within a rounded element that reaches past its curve, when the element has a fill or edge and doesn't clip its content;
- a shadow cut by a clip the size of its own element.

Every check that ends with `Driver::summary`, and the launcher check, counts any such fault as a failure.

### Scrolling

- **The innermost scroll area under the pointer takes the wheel** (November 5, 2026; Macklin, of the Cards tab's list inside the course page: "scrolling in this list also scrolls the page together — for scroll views like this they should always only scroll inside when my cursor is inside, not the outside; make this standard/future-proofed"). Upstream GPUI handed every wheel event to every scroll container under the pointer, so a list and the page around it moved together. Now the innermost one that can scroll along the wheel's axis takes that axis, even at its end, and the ones behind leave it alone (gpui-fast's twenty-fifth patch, native/vendor/README.md). Nothing opts in: `overflow_y_scroll`, `overflow_x_scroll`, `overflow_y_scrollbar`, `uniform_list` and `list` all follow it.
- **An area can pass the wheel on until it's clicked into.** `scroll_wheel_passthrough(true)` makes a scroll area neither move nor claim the wheel, so the page behind it scrolls; its scrollbar and handle still move it (gpui-fast's twenty-seventh patch). A notebook's output areas use it until clicked into, and a click outside sets it again (docs/code.md → Outputs that follow their end).
- **An area whose content fits passes the wheel on.** A short list with nothing to scroll doesn't stop the page.
- **A sideways area keeps vertical wheels moving the page.** A horizontal-only area (a tab strip, a wide code block) turns a vertical wheel sideways as before, but takes nothing, so the page around it still scrolls up and down.
- **Listeners that only watch the wheel still hear it.** `on_scroll_wheel` handlers that note a scroll (Learn's root, the explainer's term cards) run as before; don't use `cx.stop_propagation()` to keep a scroll in place.
- **A custom scroller** (an element that moves its own content in a wheel listener: a canvas, an editor) checks `window.scroll_wheel_claimed()` before scrolling an axis, and calls `window.claim_scroll_wheel(point(x, y))` for the axes it scrolls, so the page around it stays still. Zoom gestures (⌘-wheel) and canvases that never sit inside a scrolling page can keep stopping propagation.
- **Check:** `NOTOLIBRA_LEARN_TEST=1`'s "cards: a wheel over the list scrolls the list only, not the course page around it".

## Components

Every component has its variants, its sizes, and the states rest, hover, pressed, focus-visible, disabled, and, where it applies, selected/checked, indeterminate, loading, invalid and open.

- **Actions:**
  - `Button`: variants `primary`, `secondary`, `outline`, `ghost`, `quiet`, `danger`, `danger_outline`, `link`. It takes a leading or trailing icon or a filled one (`Icon::filled`), and can be icon-only, loading, selected or full width. `colors(fill, ink)` gives a feature's own colour (a timer's phase). `tab_stop(false)` keeps focus in a field, and it can trigger a popover or menu.
  - `Segmented`, with text or icon-only segments.
  - `FilterTabs`: filters with counts in a sunken track, the chosen one's raised indicator sliding to it (the ⌘K palette's kinds and tab scopes). The indicator is painted from the same frame's layout. It slides (180 ms) only to another tab and follows width changes at once, and labels brighten as it covers them.
  - `Toolbar`: groups split by rules, with a spacer.
- **Inputs:**
  - `TextField`: a state or a `TextInput`; leading and trailing slots, clear, invalid; `bare` and `input_text_size` for document fields.
  - `TextArea`, with the same frame, also `bare`.
  - `Select`, `Checkbox` and `Switch`. A checkbox can be round and coloured, as task checks are, and take a tooltip. A switch can be `trailing`, as settings rows are.
  - `RadioGroup` and `Slider` (change while dragged, commit when released).
  - `Stepper`, a value between − and +, with custom ends.
  - `ChoiceTile`, a radio card with a preview.
  - `ChoiceRow`, one answer in a list of choices: label, description, a check when chosen, else its 1–9 key (a chat question's options).
  - `Swatch`, for highlight, tag and ink colours.
  - `Calendar`, a month header with previous, next and Today over a `MonthGrid`.
  - `Field`: label, control, help or error, stacked or inline.
  - **Input treatments** (November 4, 2026; redesigned against T3 Code's input, checkbox, switch, radio, number field and calendar over five rounds of blind A/B judging by independent reviewers):
    - **Measured edges and dims (pass 2, November 4, 2026).** Edges and dimmed text are sized by measured contrast on the surface, not fixed alphas, so faint themes (Solarized's teal, Tokyo Night) keep them and crisp themes don't get louder: `checkbox::alpha_for(color, on, base, min)` raises a colour's opacity from `base` until it reads `min`:1; `checkbox::dim_to(color, on, target)` mixes a text colour toward the surface until it reads only `target`:1; `checkbox::danger_edge` is the theme's danger hue saturated to 70% at a mid lightness, for invalid edges (Solarized's danger is lifted toward pink for text contrast and read grey as an edge). Reason: in pass 2's head-to-heads against T3, contrast in Solarized and Tokyo Night was the dimension under 7 on most pages.
    - **Hover lifts, pressing sinks.** Hover moves a fill or accent toward the text colour; pressing moves it toward the window (or adds a dark inset top line), so the two read apart at a glance. Judges in both passes called hover and pressed "the same" when both stepped the same way.
    - **One input shell** (`text_field::shell`) for `TextField`, `TextArea`, the `Select` trigger and `Stepper`: a 1 px edge of the text colour (18%, raised until 1.8:1 on the surface) on a 3% lift of it, a 1 px inset rim of light at the top and a dark 1 px drop at rest. Hover raises the edge to 2.6:1 and lifts the fill to 6%. Focus turns the edge to `ring` with a 3 px wash of it *inside* the edge (an inset shadow; no outer glow); a light ring colour (Gruvbox's yellow) gets a 12% wash instead of 20%. An invalid value is a `danger_edge` at 3:1 at rest that turns solid on focus. Disabled is flat (no fill, no drop) with a dimmed edge; the text greys itself. Text areas take `radius::LG`.
    - **The select trigger** is its own element on that shell (not an outline `Button`): the choice in the text colour, the placeholder muted, a quiet chevron; hover lifts the edge and fills 11%; pressing sinks it (the surface mixed 24% toward black and a dark inset top line). Its open list is the shared menu (gpui-component's `PopupMenu`); the gallery draws the real one in place.
    - **Checkbox and radio:** a hairline of the text colour (45%, raised until 3:1 on the surface) on a 4% lift with a dark drop; checked, the accent under a stroke-3 tick (`bold-icons/`, an asset prefix in `app_core::icons`) or a 6 px dot; hover raises the edge to 4.5:1 or mixes the accent 26% toward the text colour, pressing fills 20% or mixes the accent 24% toward the window. Invalid edges and focus use `danger_edge`. Labels take `CONTROL_WEIGHT`. Ink on accent fills goes through `checkbox::ink_on` (the accent ink unless a caller's own colour reads better).
    - **Switch:** 30 × 18 (compact 26 × 14). Off, a track of the text colour at 22% inside a hairline raised to 3:1 on the surface, under a muted thumb; on, the accent under a white thumb with a dark hairline (it held no edge on Gruvbox's yellow). Hover lifts the track toward the text colour; pressing sinks it toward the window and stretches the thumb; focus is `focus::inset_ring` inside the track (T3's).
    - **Slider:** a 4 px track of the text colour raised to 3.4:1 on the surface, the accent fill, a solid white thumb with a dark edge and drop. Hover grows the thumb 4 px over a round plate of the text colour (12%, crisp); dragging grows it 6 px over a stronger plate (20%) with a deeper drop (gallery row "Dragging"). Disabled mixes track, fill and thumb toward the surface (opaque, so the fill never shows through the thumb). Track, fill, plate and thumb are elements, so hover is the element's own (no redraw, no pointer reads while drawing); the canvas only measures and drags.
    - **Stepper:** the shell with − and + as full-height cells inside it; a missing handler dims its end; `disabled` and `force_state((side, state))`.
    - **ChoiceTile:** every tile a card (a faint lift inside a hairline sized by contrast); the chosen one an accent edge over a 10% accent tint, a full-weight label and a 14 px accent check badge inside its top-right corner, so chosen never reads as focus (both are accent outlines). Hover fills 10%; pressing 18% with a dark inset top line.
    - **Swatch:** an 18 px dot with an inner hairline and a 1 px edge of the text colour (35%) in a 28 px round button. Hover fills the button with the text colour (10%); pressing darkens it (black 24%) and shrinks the dot 2 px. Chosen is a 2 px ring of the text colour lifted to 7:1 (26 px across); focus is a 2 px ring 2 px outside the button (32 px), clear of the chosen ring by a pixel.
    - **ChoiceRow:** a focusable `gpui-base` button (Tab focuses a row, Space or Return chooses; drawn as `focus::inset_ring` without its gap line). Hover and pressed fills of the text colour (6%, 12% with a dark top line); chosen an accent tint and an accent check lifted to 3:1 on it, the description a step brighter; unchosen rows show their number key as a `Kbd`, disabled rows none. The end slot is one 20 px column. All take `force_state` and `disabled`.
    - **MonthGrid:** chosen is the accent under its ink, today a short accent bar under its number (T3 marks today; a fill read as hover and an outline as focus), hover the only fill (10%), days around the month `dim_to` 3.2:1 on the surface (the theme's muted colour sat near its text colour in Tokyo Night and Solarized), dim days 4.6:1, an unavailable day struck through at `DISABLED_OPACITY`, a marked day a 4 px accent dot; a marked today puts the dot beside a shorter bar on the same line.
    - Small parts use `focus::ring` (2 px, 2 px off; A's foundation), disabled `DISABLED_OPACITY`.
- **Navigation:** `Tabs` (underline, pill), `ListItem` (icon, detail, description, trailing, hover action, tree, indent, selected), `Disclosure` (also as a section `heading`), `Pager`.
  - **Navigation and display treatments (November 4, 2026; judged blind against T3 Code, results in the redesign log).**
    - `Tabs`: underline tabs are padded so the hit area (and the inset focus ring, kept above the 4 px foot that holds the underline) isn't the glyphs; hover brightens the label and previews a faint underline. Pills sit in a track (foreground 6.5%, 2 px in, item corners nested with `radius::inside`); the current pill is a raised neutral step (surface + 13% text colour, `Elevation::Sm`, a lit rim), not an accent tint, so it reads in every theme; hover is a lighter wash. Disabled tabs use `DISABLED_OPACITY`.
    - `ListItem`: state by fill only (Macklin's rule for rows, product-design.md → File-tree highlighting): hover the theme's `list_hover`; selected `accent_soft` a step (8%) toward the accent, with an accent icon and a medium label; keyboard focus halfway between hover and selected, never brighter than selected (pass 2, November 4, 2026: a stronger neutral read as "a louder hover", a ring-tinted fill as "louder than selected"; the midpoint won both A/Bs). Where a theme's `accent_soft` barely differs from the pane (Gruvbox's and Solarized's are their neutral "current line": contrast under 1.15), selected is 15% accent mixed into the surface instead, so the current row never disappears. The detail shares the label's line box, centred (it sat 1–2 px low on the baseline). Residual: blind judges still rate focus vs selected 6/10 on state legibility; they all ask for a ring, which the fill-only rule rules out. One left inset from `Md` up (8 px), so two-line rows line up with one-line rows; a two-line row's icon centres on its first line.
    - `Disclosure`: the label rests a step below full strength and brightens with its chevron on hover over the `hover` wash; inset focus ring; `disabled` and `force_state` added. The count shares the label's line box so the two sit on one baseline (gpui aligns line boxes, not glyph baselines). `heading()` is 14/20 semibold with a 16 px chevron.
    - `Pager`: one centred cluster (newer, the range in tabular figures, older), 8 px apart, instead of buttons pinned to the pane's edges; default-size (28 px) outline buttons. `force_state` shows the next button hovered, pressed or focused (gallery). A fixed-width range slot was tried twice and lost both blind A/Bs (pass 1 r3, pass 2 r2). Residual: the outline button's hover is one level off rest in Second Brain (requests.md C5).
- **Overlays:**
  - `Tooltip` and `Tip`, with a shortcut and detail.
  - `Menu` and `DropdownMenu` (the patched `PopupMenu`), and `Popover` (any `Button` triggers it).
  - `Panel` (its content clipped to its corners) and `floating_surface`, holding `MenuRow`s. Both take the pointer (`occlude`), so clicks, hovers and the scroll wheel over a popup never reach what it covers. Since October 30, 2026 `floating_surface` does this itself (16 of its 24 callers had been adding `.occlude()` by hand, and hand-styled popups that didn't let the wheel scroll the code under the Code applet's suggestions). Every popover, menu, bar and card drawn over content is built on one of them. A row has an icon or prefix, detail, a hint, the active row, a check, danger, fuzzy `matches`, and `on_press` to keep a field's focus.
  - `popover_at` and `measure`. `popover_at` takes a key naming the popup; a press outside that closes it is recorded under the key (`ui::press`).
  - **Triggers toggle** (October 27, 2026): a trigger clicked again closes what it opened, with no flash back open. A popup closed by a press outside it records the press (`ui::press::closed_by_press`, done by `popover_at`), and its trigger, handed the same press, leaves it closed (`ui::press::reopens_click(key, event)` at the top of the trigger's handler). Keys name one popup (with the row for per-row popups), so a press on another trigger closes one popup and opens the other. `Popover` and `DropdownMenu` triggers toggle by themselves; a popup with a backdrop covers its trigger. Right-click menus open where the pointer is, so a right-click elsewhere reopens them there.
  - **A button held narrow ends its label with an ellipsis** (November 2, 2026; Macklin, of the unit popup's next-step button: "overflowing"). Given `max_w`, `ui::Button` keeps its label inside its edge (the label is `min_w_0().truncate()`); give such a button a tooltip with the whole label. The gallery's Button page shows one under Content ("Held narrow"), and the design check measures it.
  - **No tooltip on an open trigger** (October 28, 2026): while a trigger's menu, dropdown or popover is open, that trigger shows no tooltip; other elements still do. `ui::Button::open(true)` marks it (shown as selected, tooltip dropped); `Popover` and `DropdownMenu` set it on their trigger. An owner that opens its own popup (`popover_at`, a `PopupMenu` it builds) passes `.open(..)` itself, or leaves the tooltip off a plain element while its popup is open.
  - **Hover on popovers** (October 28, 2026): a `Panel::popover` blocks the pointer from everything under it, its own wrapper included, so `on_hover` on an element that wraps the panel never fires. Put it on the panel itself or on a clear layer drawn over it (the workspace switcher, `ribbon/switcher.rs`). Press-outside handlers (`on_mouse_down_out`) test bounds and work on a wrapper. `NOTOLIBRA_PANES_TEST=workspaces` moves from the button into the list and checks it stays open.

  - **One floating look** (October 28, 2026; Macklin: "standardize the background color of dialogs, popovers, anything floating"): every floating surface fills with `Colors::floating()`. That covers menus, popovers, tooltips, toasts, dialogs, the ⌘K palette, the block picker and the launcher popup (it was the launcher's own wash). Each also takes the floating panes' opacity (`ui::dialog_opacity`), with no soft shadow and a blur beneath (`ui::floating`; gpui-component's `floating`). New floating chrome uses `Panel`, `popover_at` or `floating(..)` rather than its own fill. Chrome drawn inside a pane (find bars, the minimap, the artboard's palette) keeps the fill but stays solid, since a blur can't sit under it. `NOTOLIBRA_PANES_TEST=look` checks that a popover is blurred and that its blur goes when it closes.
  - **The floating material** (October 29, 2026; Macklin: "standardize all these colors/systems so we don't have to guess in the future which to use"). A floating surface takes exactly four colours, all made from the theme's own (so each theme keeps its character):
    - `Colors::floating()`, the fill: halfway between the sunken surface lifted by a touch of the text colour and the window's background. It is as deep as the window behind it. This is the launcher's look, which until that day came from its dialog's drop shadow showing through it (Macklin: the launcher "has such a darker background than the search"; the palette, correctly shadowless, read lighter).
    - `floating_edge()`, its border and separators.
    - `floating_hover()`, a row or control under the pointer: the text colour at 7.5% (6% on light themes) over the fill, so it always reads lighter than the panel, opaque or translucent. The theme's `hover` is a solid colour that in Tokyo Night sits barely above the fill, which left menus' highlights dark and faint (Macklin, the same day: the ⋯ dropdown's highlight "looks bad and low contrast, especially with transparency").
    - `floating_selected()`, the chosen row (the keys' selection, the current item, a pressed chip): a step stronger.
  - **Where they apply:** `Panel`, `popover_anchored` and dialogs draw their content in `Colors::floating_scope()` (`ui::scope::floating_themed`), where `hover` and `list_hover` are the floating hover. Ghost buttons, list items and menu rows inside follow without choosing. `MenuRow` and its separator, gpui-component's menus, dropdown lists and completion lists (`floating::row_hover`, set from the theme by `ui::set_theme`), the palette (`Look::mini`, the gliding selection), the launcher's tiles and chips, the block picker, the chat model picker and the downloads popover use them directly. A translucent dialog draws no drop shadow (gpui-component `Dialog::shadowless`). New floating UI takes these, never `hover`, `list_hover`, `accent` or a hand-mixed wash. `NOTOLIBRA_PANES_TEST=look` pictures the launcher and the palette in every theme and checks that their fills match.
  - **Favicons** that would vanish on their tile or the tab strip (a dark mark on a dark theme, such as GitHub's; a light one on a light theme) sit on a light (or dark) backing made from the theme (`browsing::icon_backing`, from the icon's alpha-weighted ink, `icon_ink`).
  - `Dialog` and `open_dialog`. A dialog can be `bare`, `unframed(radius)` (content that draws its own frame, with corners of `radius`), positioned with `top`, and have `keyboard` off. A modal dialog draws at the floating panes' opacity (`set_dialog_opacity`) and reports its panel's bounds (`dialog_frames`) for the blur the app puts under it; `opaque()` keeps one solid (the lightbox). Translucent, a modal dims nothing behind it (`modal_scrim`). An overlay with its own panel (the search palette, the block picker) uses `dialog_opacity`, `modal_scrim` and `modal_frame`, and calls `forget_modal_frame` when it closes.
  - `confirm` with `Confirm`: a body, alert-only, `on_cancel`, `on_close`. It serves web pages' alert, confirm and prompt, permissions, sign-in and certificate errors.
  - `Toast`, `CommandInput` and `key_hints`.
  - `open_lightbox` with `LightboxItem`s: pictures large on the dark media stage, ←/→ between several.
  - `DragGhost`, what follows the pointer in a drag (an icon and a label).
- **Progress:** `StepMark` (November 2, 2026), where one step of a sequence stands as a 16 px mark: `Step::ToDo` (an empty ring), `Now` (a ring and dot in the accent), `Partly` (half filled, warning), `Done` (a filled success circle with a check) and `Credited` (a success ring with a check, for a placement). Learn's course page and unit popup; the gallery's Progress page.
- **Display:** `Banner`, a strip attached to the top of the surface below it (a composer's approvals, questions, queue and notices; T3 Code's `ComposerBanner`): tones, an icon column, content, actions, a collapsible body, a × , `row`s built from `banner_row`, `banner_icon`, `banner_content` and `banner_actions`, `stacked` under another; `Badge`; `Chip` (sizes, tones, own colours, removable, clickable); `Kbd`; `Card`; `Callout`; `IconTile` (`edged` for the palette's kind tiles); `Progress` and `ProgressRing`; `RangeMeter` (a value with its likely range as a thin bar against labelled marks, such as Learn's pass and mastery bars; November 2, 2026, on the gallery's Progress page); the tallies `SegmentBar` (a bar split by share: a day's planned hours by label), `Squares` (a row of day squares: full, half, missed, none; a routine's streak) and `ColumnBars` (columns on one scale with dashed planned outlines), added November 5, 2026 for Tasks' screens, on the Progress page; `Spinner`; `EmptyState`; `SectionHeader`; `separator`.
  - **Display treatments (November 4, 2026).**
    - `Badge`: every style has a 1 px edge (transparent unless outlined), so soft, solid and outline badges with one label are one size; solid ink is the window background on every tone (Tokyo Night's accent ink was white on light blue, ≈2.5:1). `Badge::count` stays the round corner pill (semibold 10 px).
    - `Chip`: 20/24/28/32/36 px, on the control heights; neutral chips have a faint fill and hairline edge, both a clear step stronger on hover (fill 13%, edge 22%, November 4, 2026); selected is a stronger accent step (26%) with an accent edge, so an active filter never reads as the Accent tone, and selected-hover goes to 40% with a full-accent edge; `disabled` (DISABLED_OPACITY, no click, the × drawn but inert); inset focus ring (`force_focus` for the gallery).
    - `Card`: three levels. Bordered: the surface and `border`. Raised: a step lighter, a lit rim and `Elevation::Sm` (November 4, 2026: the Md drop "smeared" 50 pt under an inline card; Md stays for what floats). Sunken: the surface mixed 32% toward black, a 9% edge and a dark inner lip. Where a theme's surface is its window colour (contrast under 1.05), the card takes 3% of the text colour so it still reads as a surface.
    - Lit rims on bordered surfaces use `layout::bordered_rim`: gpui paints an element's border over its inset shadows, so a 1 px rim at y = 1 is hidden under a 1 px border; the rim reaches 2 px to show 1 (measured; see results/requests.md C4).
    - `EmptyState`: a 36 px raised tile (rim, hairline, `Elevation::Md`), a 20 px heading, body-size description, 16 px above the actions. The glyph is 65% of the way from muted to text (November 4, 2026). `busy(true)` puts a spinner in the tile (indexing, loading). Where the theme's text and muted text are close (under 1.4× apart), the title is lifted toward the theme's extreme. In a pane, give empty states a fixed top inset rather than centring them, so pictures line up across panes. Ghost tiles behind the tile were tried and dropped: gpui can't rotate them, and unrotated they read as "a pill with ears" (blind judge, round 2).
    - `Callout`: body-size text; the tone mixed into the surface (not a translucent wash) with the edge at a third, ordered by severity (danger 18% fill / 52% edge, success 11%, info 9%); a titled callout's title is semibold in its tone and its body muted; a one-line callout keeps its actions at its end, a titled one stacks them.
    - `Banner`: the neutral strip is a step off the surface (it vanished where surface = background); spacious banners keep the compact icon column, so icons and text line up down a stack; a stacked banner keeps its top edge as the seam. The default inset is 16 px, the composer's corner radius, so the strip's sides land on the composer's straight top edge (at 10 px they met its rounded corners in a notch; November 4, 2026). Danger: 13% fill, 48% edge (≥3:1 on the page).
    - `IconTile`: tints at 16–18% with a faint lit rim; edged tiles' rim reaches past the border; the default glyph is 55% of the tile. November 4, 2026: the glyph keeps its hue but is lifted to 4.5:1 on its tile; a tone whose tint lands near the neutral tile (Solarized's danger over teal) takes more of the tone, up to a third. Mixing tints over a grey ground instead of the surface was tried and lost (warm, muddy tiles on Solarized). Residual: Gruvbox's accent and warning are one amber (requests.md C6).
    - `Progress`, `RangeMeter`, `ProgressRing`: a bar's or meter's track is the text colour 25% over the surface, lifted to 2.2:1 against it (November 4, 2026; it was 1.5–1.8:1); the range meter's band at 55%, its marks 1.5 px and 3 px past the lane at both ends, so one under the estimate's dot (ringed in the surface) still shows above and below it; `StepMark::Credited` is a check on a faint success fill inside a fainter ring, apart from Done's filled circle.

- **Composer and live work** (November 4, 2026, for the chat's parity with T3 Code at upstream 67eebaca2; gallery page "Composer controls"):
  - `ComposerControl`: the toolbar controls beside a composer's Send (model, effort, permissions, attach), as T3's `ComposerControl`. A ghost `Button` at the composer's metrics: `Size::Md` 28 px, 14 px medium at 80 % ink, muted 16 px icons that take the label's colour on hover, 8 px corners; `Size::Sm` (narrow panes) 24 px, 12 px normal at 70 %, 14 px icons. `leading` (a provider's mark), `icon`, `label` with `label_max`, `chevron`, `open`, `disabled`. A press keeps the composer focused (`tab_stop(false)` unless asked).
  - `Shimmer`: a light sweeping across a live label every 2.2 s in 30 steps (T3's `live-tool-shine` and `live-activity-focus`): a running step's title, "Thinking", "Compacting for 12s". Drawn once with per-character colours between `color` and `highlight`, so a step costs a text run, not a second layer; plain with reduced motion.
  - `Elevation::contact(alpha)` and `Elevation::pressed()`: the dark contact line under a filled control and the pressed inner line, for controls built outside `Button` (the chat's Send and Stop).
  - `Reveal::reveal_on_hover(group)` (wave 2): hidden until its gpui group is hovered, as a style (gpui's hover pass reads the pointer, never the draw). It snaps: a fade would need the group's hover at draw time, which the hover rules forbid.
  - Wave 2 (gallery page "Chat parts"): `InlineButton` (text buttons in a line, 12 px medium, `Default`, `Muted` and `Danger` tones, underlined under the pointer); `DiffView` (a unified diff on 10 % tints with old and new numbers and a sign column, mono 12 / 18; `diff_view::parse`); `EffortBars` (2 px bars rising to 14 px, filled to a level); `MediaGrid` (one picture 192 px tall at its aspect, or a 320 px collage of two to four); `FileCard` (256 px, a 36 px icon tile, name and detail); `Pulse` (a child's opacity stepping full–half over 2 s at four frames a second).

- **Gallery chrome** (November 4, 2026): a 16 px fade of the sidebar's colour under its pinned title, so a row scrolled half under it dissolves rather than being cut; the current breadcrumb is medium weight.

### Kind colours

Kinds of things (pages, drawings, web pages, applets…) take the theme's own roles: accent, muted text, warning, info, success. No feature brings colours of its own (Macklin, October 22, 2026: "daylight should match the theme colors, not have its own theme"). They're drawn as low-alpha fills and edges with the glyph in the colour, never as glows. `ui::tint` derives the few surfaces the ⌘K palette layers (`raised`, `sunken`, `floating_shadow`, `sheet_shadow`) from the theme.

### Theme scopes

`ui::themed(colors, subtree)` draws a subtree with its own colours, as CSS variables set on an element do.
- While the subtree lays out, prepaints and paints, `ui::colors` returns the scoped colours. Every component inside follows them.
- Each distinct palette is kept once, so there's nothing to allocate per frame.
- Popovers the subtree defers draw later, in the window's theme.
- Uses: the epub reader's Paper, Sepia and Night pages (`ReaderColors::ui`) and the media viewer's dark stage (`Colors::media`), which `open_lightbox` uses.

## The gallery

A **Design system** applet (launcher → System; pane kind `design-system`).

- **Navigation:** a sidebar lists Foundations (colours, type, spacing, radius, shadows, icons, motion) and every component.
- **Component page:** each shows a live, interactive example, then a state matrix: variants by states, with hover, pressed and focus-visible shown statically. Components take a `force_state` only the gallery and checks use. A size row and the builder code that produces the example follow.
- **Previews:** a theme menu previews every theme across the app without saving it. A density row shows every size side by side.
- **Code location:** the stories live in `ui::gallery`, so a new component and its story land together. The app's pane only hosts them.
- **Chrome (November 4, 2026):** the sidebar's title is pinned (44 px, level with the page's top bar) and the groups scroll under it; revealing a page scrolls its group's header to the top. Code samples colour strings, Capitalised names and comments in the theme's colours. Every navigation and display page shows its hover, focus and disabled states (pill tabs, chips, disclosures, the pager's ends, the banner's actions) and real content where a judge needs it (a heading's revealed rows, corner counts on icons).

## Hover and cursor performance (October 30, 2026)

A hover must redraw only the view whose look changes. gpui (GPUI Fast) draws unchanged views again from the last frame; anything that says "this changed" to more than one view makes every frame after a hover rebuild them (native/README.md → Interface hover latency).
- **Hover state in app code:** a handler that only changes how its view looks (a hovered row, a shown close button, a hover fade) calls `cx.notify_visual()`, never `cx.notify()`, which tells every view that read the entity its data changed. The design-debt rule counts `cx.notify()` in `on_hover` handlers.
- **Never `window.refresh()`** for a change one view shows: it builds every view in the window from scratch. The rule counts it; the existing uses only go down.
- **Don't read the pointer while drawing.** `window.mouse_position()` in `render`, `prepaint` or `paint` makes the view depend on the pointer, built again after every mouse move. A cursor that depends on what's under the pointer is registered with `window.set_cursor_style_with(hitbox, |pointer, cx| …)`, worked out as the pointer moves.
- **Cursors:** what can be clicked shows the pointing hand (`ui::Button` does, as do the ribbon's buttons); text, the I-beam. Over a native surface (a web page) the surface's own cursor shows (`WindowComposition::cursor_cell`).
- **Deferred draws** in a big view keep it from being drawn from the last frame around a changed child: add one only while it shows something.
- **Partial redraws keep their surfaces.** A view drawn from the last frame around a changed child keeps each piece on its composition surface (a floating pane's, translucency's `main`; vendor patch 19). Once the workspace could be redrawn that way, hovering under a translucent floating pane blanked the panes (October 31, 2026). Check it with `NOTOLIBRA_PANES_TEST=minimize`. A screenshot can't show this, because window captures leave out the blur.

## Verification

- **Unit tests** in `ui`: token maths (derived colours, sizes), style resolution order (component, then state, then caller override).
- **Hidden check `NOTOLIBRA_DESIGN_TEST=1`.**
  - It opens the gallery from the launcher and visits every page, capturing one picture each.
  - It checks behaviour:
    - Click, Enter and Space activate a button; a disabled one ignores all three.
    - Tab moves the focus ring through a page in order.
    - A switch, checkbox, radio and segmented control report changes.
    - A select chooses.
    - A tooltip appears on hover.
    - A popover and a dialog close on Escape, and the dialog keeps focus inside.
- **Corner guard.** Hidden runs turn on gpui-fast's corner guard (Corners and shadows, above). `Driver::summary` and the launcher check fail on any fault it found.
- **Floating guard** (October 31, 2026). Hidden runs also turn on gpui-fast's floating guard. Any surface drawn over the window that skips the floating material is a `floating: FAIL`; it then gets neither the floating panes' opacity nor their blur.
  - Build such surfaces with `ui::Panel`, `ui::popover_at`, `ui::floating` or `ui::Dialog`.
  - A dialog-like panel of its own reports `ui::modal_frame`.
  - A drag ghost or a drop target marks itself `ui::declared_floating`.
  - `NOTOLIBRA_FLOATING_TEST=1` opens every dropdown and picker in Settings at translucent floats and fails on any fault.
- **Where floating surfaces draw.** Dialogs draw on the overlay, blurred beneath it. Translucent menus, dropdowns, popovers and tooltips draw above it on `popups`, each blurred beneath, so one over a dialog blurs the dialog too (native/README.md → Translucency and blur).
- **Design-debt ratchet.** An app unit test (`cargo test -p notolibra-native design_debt`) counts what the audit counts (`struct Pal`, `UI_FONT` copies, literal colours, raw `gpui_kit::component` imports outside `ui`, hand-added shadows, which mean a hand-styled floating surface that may let input through, and `vertical_scrollbar` on the scrolling element itself, whose track then scrolls away with the content) against a checked-in budget. The budget can only go down, so new code can't add debt and each migration lowers it.

## Order

1. Foundations: the `ui` crate, the tokens, `Theme` from the palette (`app_theme.rs`), `StyledExt`.
2. Components and the gallery with its check.
3. Refine in the gallery with Macklin.
4. Migrate module by module (Macklin, October 21, 2026: "refactor the entire app to use this UI library universally, one off components should be very few … if there are one-off components needed put them in the UI library for re-use as a flexible component"), most-used first:
   - icon buttons and buttons;
   - tooltips;
   - fields;
   - toggles, checkboxes and switches;
   - selects and menus;
   - dialogs;
   - chips, badges and kbd;
   - then delete each module's `Pal`.

   Each migration keeps the module's hidden checks passing and lowers the ratchet.

## Redesign against T3 Code (November 4, 2026)

Macklin asked for every component's look, feel and UX to be improved and judged by independent, context-free reviewers against the latest T3 Code (upstream `7f6f47b`), looping until each was satisfactory. Each round was a blind A/B (previous vs candidate, coin-flipped) by fresh judges on an eight-dimension rubric; a candidate that scored lower was reverted. Records: the orchestrator's scratchpad (`results/A/log.md`, `scores.tsv`, `foundations.md`).
- **Theme bridge rules** (`app_theme::legible`): rules, not imported colours, so each theme keeps its palette. A dark theme's `border` that isn't lighter than its `surface` becomes the surface mixed 12% toward the text (Tokyo Night). Ink on the accent and the primary is the best-reading of the theme's ink, its window colour and white (Tokyo Night's white-on-blue was 2.5:1). `danger` is lightened, hue kept, to 4.8:1 on the pane and 4.5:1 on its own soft tint. `primary_hover` is the primary mixed 14% toward the text (Gruvbox's and Solarized's own hover colours left the primary's hue). Contrast helpers: `ui::tint::{contrast, best_ink, lift_to_contrast}`.
- **Button:** medium labels; filled variants carry a lit rim and a contact shadow, pressed drops the shadow for a dark inner top line; outline sits on a faint fill; a selected primary stays pushed in; danger outline keeps its hue when selected.
- **Segmented and filter tabs:** the chosen item rises out of a track (a lighter thumb with a rim and a small shadow; in dark themes the filter tabs' well is a shade, so it shows where panes are the window's colour); hover is a half step; inset focus ring.
- **Kbd:** one cap per key combination (`⇧⌘P`), at least 20 × 20, no border.
- **Menus:** `MenuRow` and the patched PopupMenu share one metric set (vendor/README.md): 28 px rows, 13 px text, a 16 px icon slot, 4 px corners nested in 8 px panels, separators inset 8 px, 11/500 group labels, T3's menu depth; `PopupMenu::highlighted` shows a row lit for the gallery's open-menu specimens.
- **Toast:** a title over a muted description, a dismiss button, actions on the first line, the info kind in `info`.
- **Dialog:** 20 px semibold titles; actions in a footer band (a hairline and a faint wash).
- **Tooltip:** one height with or without a shortcut; a small shadow and the rim.
- **Gallery:** foundation pages grouped and measured (colour roles with their contrast, weights, corners by size, elevation as real surfaces, icons in controls); open menus, an anchored popover and tooltips, toast kinds, toolbar states, kbd in context, dialogs with initial focus.
- **Inputs, pass 2:** in blind head-to-heads against T3's equivalents (two judges each, four themes), checkbox, switch, radio, text field, text area, select, field, stepper and calendar scored above T3 with no dimension under 7 (results: the orchestrator's scratchpad, `results/B2/`). Slider, choice tile, swatch and choice row have no T3 equivalent; after three rounds they reached a mean of about 7.3 with state legibility or contrast at 6 (residuals in `results/B2/log.md`).
- **Outcome:** against T3's own components in a blind head-to-head (two judges each), button, icon button, filter tabs, toolbar, dialog and popover scored above T3 with no dimension under 7. Segmented, tooltip, Kbd, menu and toast scored above T3 on the mean with one dimension under 7 (state coverage, or theme robustness, where the app has only dark themes).

### Calibration and overall outcome (November 4, 2026)

- **The bar was recalibrated after the first pass.** The first stopping rule asked for 8 or more on every dimension from two judges, and no page reached it. Fresh blind judges then scored T3 Code's own components on the same rubric: 6.0 for inputs and 6.4 for display and overlays. That made the absolute bar out of reach even for the reference. Acceptance became head-to-head: two judges each score ours at least at T3's mean, with no dimension under 7. Pages with no T3 equivalent need at least 7 on every dimension and a mean of 7.5. Judges score in all four themes.
- **Pages accepted:** 30 of 42 gallery pages, plus the gallery's own layout.
  - Actions, overlays and foundations (group A): 11 of 17.
  - Inputs (group B): 9 of 13.
  - Navigation and display (group C): 10 of 12, plus the layout.
- **Not accepted:** the other 12 pages stopped at the round limit. Each group's notes list what is left; most of it is theme facts or state coverage.
- **Whole gallery, blind:** one judge compared 12 pages before and after, in two themes. The redesign scored 7.29 and the baseline 6.57, higher on consistency, states, polish and density.
- **What that judge still flagged:**
  - List rows show focus as a fill close to the selected fill; a fill rather than an outline is Macklin's rule for rows.
  - A Select's open list and the menus look like two implementations.
  - Disabled text is faint in Tokyo Night.
  - Toast actions use more than one button style.
- **Measuring tool:** `NOTOLIBRA_DESIGN_SHOTS` (native/README.md → Design system) captures each page whole, in any theme, for these reviews.

### Pass 2 (November 4, 2026): foundations, actions and overlays from the merged branch

Same protocol, three more rounds: blind A/B of each change, then two fresh judges per page head-to-head against T3 (ours must score at least T3's mean with no dimension under 7; pages with no T3 equivalent need at least 7 on every dimension and a mean of 7.5). Records: `results/A2/` (`log.md`, `scores.tsv`).
- **More theme bridge rules** (`app_theme::legible`, still rules rather than palettes):
  - A dark theme's panes that are its window colour lift toward the text until they stand 1.08:1 off it. Only Tokyo Night is affected: its panes are now about #1d1e27, and its window and sidebar keep #16161e.
  - Primary text stands at least 1.5 times the muted text's contrast, by lifting the text colour with its hue kept. Tokyo Night was 1.15 and Solarized 1.0 (its text and muted text were one colour).
  - `document_muted` reaches 4.5:1 on the document.
  - A dark theme's primary button fill is made opaque and at least 3:1 off the pane. Tokyo Night's translucent dark blue made its disabled state read as enabled.
  - A dark theme's `hover` stands 1.2:1 off the pane. At 1.1:1 (Second Brain), judges could not tell hover from rest on any page that showed both.
  - Hover and active text roles are never dimmer than resting text.
  - gpui-component's theme takes the adjusted text and pane colours, so vendor menus and inputs match `ui`.
- **Menus:** group headings (`menu.label(..)`, `ui::menu_label`) are 11/500 in the muted colour at full strength, and disabled rows fade from the muted colour at .64, so a heading and a disabled row no longer share one grey. `ui::MENU_LABEL_INSET` puts a heading on the label column above rows with icons.
- **Selected choice in a menu or Select's open list: a check, not a row fill** (decided with evidence). Two pass-2 menu judges independently faulted T3's menu, which marks the current choice with the same fill as the hovered row: "selected and hover can't be told apart; show selection with the check alone". The fill means the keyboard or pointer row only.
- **Segmented:** hover and press move the label half way from muted to full text under a faint wash. The thumb is foreground 18%. Hover no longer reads as a second selection.
- **Toast:** `Toast::dismiss_state` for static specimens. The gallery shows the action's and the ×'s states, and a stack in a pane's corner (newest at the bottom, 8 px apart).
- **Gallery:**
  - Colour roles are shown as they're used: a state beside the rest it changes, edges as lines, the ring as a ring. An overview shows window › pane › well and a row through its states.
  - Typography: the ramp by size, the control weight in use, and text states.
  - Sizing: states at each size.
  - Elevation: three same-size surfaces with real content, on the window's colour.
  - Icons: a states matrix and the true size-to-control mapping (md, lg and xl controls all take 16 px; 18 px is for outside controls).
  - Scope: three scopes (window, Sepia, the media stage) with states.
  - Tooltip: its behaviour (hover only, after 500 ms; keyboard focus shows the ring).
  - Kbd: in rows and buttons by state.
  - Dialog: the form opens focused, with its confirm disabled.
- **Tried and reverted** (each lost its blind A/B):
  - A greyed (desaturated) disabled fill.
  - A disabled label faded into its fill.
  - A lightness-only primary hover.
  - Pressed and On chips in the scope cards (they overflowed).
- **Outcome on the final build** (two fresh judges, every page):
  - Accepted: icon button, segmented, filter tabs, toolbar, tooltip, Kbd, dialog, menu, popover, toast and sizing.
  - Button was accepted by both judges on the merged build. On the final build one judge put contrast at 6, for disabled filled labels at about 2.5:1 and the outline edge at 2.4:1, which is T3's own .64-opacity rule.
  - Not accepted: colour, typography, elevation, icons and scope. The remaining marks are state coverage and theme facts: Tokyo Night's sunken surfaces equal its window, the input outline is 2.4:1, and dark depth shadows are faint on a near-black window. Icons had passed both judges a round earlier.

## Decisions and their reasons

- **Normalised scales over measured Electron values.** The native app copied the Electron app's measured metrics (12.5 px menus, 15 px pane icons, 33 px selects). Macklin asked for a standard that goes beyond Electron, so values move to the scales above. Moving changes some controls by 1 to 2 px, visible in the gallery before migration.
- **gpui-base, not gpui-component, as the base.** gpui-component's styled components fix their own looks, sizes and colours, and needed patches to change them (menu metrics, icon size, cursor). gpui-base is designed to be styled by its user and already carries the accessibility, focus and keyboard behaviour the hand-built controls lack.

## Status

October 22, 2026: step 4 runs across the app.
- **Code:** the `ui` crate with tokens, 37 components, theme scopes and a gallery of 39 pages (November 4, 2026: 45 components and 44 pages, with `ComposerControl`, `Shimmer`, `InlineButton`, `DiffView`, `EffortBars`, `MediaGrid`, `FileCard` and `Pulse`); the theme bridge in `app_theme.rs`; the Design system applet.
- **Migrated:** the workspace, ribbon and launcher; Settings; Files; note Properties and Linked mentions; the block chooser; the editor's search panel; the dark-mode popover; the browser toolbar and page dialogs; browsing; the Organize applets (Tasks, Schedule, Pomodoro, Timer, date picker, quick add, task dialog); epub (sidebar, settings, menus, bookshelf); PDF; Library; Artboard; Drawing; Code; Feeds; Chat; Graph; Piano; tools.
  - Organize's helper module keeps only its own pieces (priority colours, task text, date chips, flags, a priority checkbox that configures `ui::Checkbox`).
  - `icons::icon` and `icons::button` are gone; icons are `ui::Icon`.
- **Tests:** `NOTOLIBRA_DESIGN_TEST` passes 20 checks. A unit test fails on any icon name missing from the Lucide set.
- **Ratchet:**

  | Pattern | Before | Now |
  |---|---|---|
  | Palette structs | 14 | 7 |
  | Hard-coded interface fonts | 9 | 3 |
  | Literal colours | 224 | 115 |
  | gpui-component paths | 120 | 72 |

  The structs that remain are domain palettes: the theme source, Dark Reader, syntax colours, the graph renderer, and the mentions' document roles. The fonts are note body typefaces. Most remaining gpui-component paths are the text engine (`InputState`), which `ui::TextField` wraps.
- **Editor popups:** completion, the `/` menu, reminders and math completion are `Panel`-style surfaces with `MenuRow`s (choosing on press keeps the caret).
- **Next:** the remaining literal colours (canvases, media, the reader's page colours) and the embed widgets (`editor/embed_ui.rs`).
