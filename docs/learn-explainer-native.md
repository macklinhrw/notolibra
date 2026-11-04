# Learn: drawing explainers natively

Status: phases 1–3 built (October 30, 2026). Macklin chose to build the native view of the explainer format ([Learn: the explainer format](learn-explainer-format.md)) in phases, rather than show the page in the app's browser first:

1. **Text and layout, figures drawn but still:** Read explainer opens the page in Learn, full-pane with a back arrow, drawn by the app: text with its colours, code, math and links, sections, asides, columns and cards, tables, code listings, folded sections, and every figure's first drawing.
2. **Interactive figures:** controls, steppers, dragging, timers and animation.
3. **The app's components:** checklists and the stopwatch kept with the lesson, quiz and wiki links opening in Learn, term links showing their definitions, copy and download links.

The pieces:

- **The figure engine** (`native/crates/learn/explainer/core.js`): the figure API (`figure`, `f`) and the format's drawing components, in plain JavaScript with nothing of a browser. A figure's setup and draw produce a **frame**: a display list of shapes, its controls and parts, and its readout. The browser runtime (`explainer.js`, built from `core.js` and `browser.js` by `scripts/learn/build_runtime.py`) draws frames as SVG and HTML; the app runs the same engine in QuickJS (as the PDF reader runs PDF scripts) and draws frames with gpui. One engine means a figure looks and behaves the same in both.
- **The page model** (`learn::explainer::doc`, no gpui): an explainer parsed into blocks and inlines, numbered and with its references resolved, as the browser runtime builds the page.
- **The view** (`app/src/learn/explainer/`): the page model drawn in the app's theme, with figures from the engine.

## The frame contract

The engine is created with a host and gives back frames as plain JSON-able objects: no functions, no DOM nodes. A drag function stays in the engine; its shape carries a handle id.

```js
// core.js defines globalThis.ExplainerCore: { create, COLOURS (the palette's names), version }.
const engine = ExplainerCore.create(host);
// host: {
//   measure(spans, s) -> { width, height }     // text as spans (below), s its resolved text style (defaults included)
//   now() -> milliseconds                       // the clock for timers and f.play
//   label(id) -> "Figure 3" | "Section 2" | null    // f.ref; null: nothing has that id
//   checked(listId) -> [bool, …] | null             // f.checked; null: no checklist has that id
// }
engine.define(options, setup)           // figure(options, setup): returns the figure's index
engine.mount(index) -> Frame             // runs setup, then the first draw (once)
engine.event(index, Event) -> Frame | null   // null: nothing changed (a grab, a disabled button, …)
engine.tick(index) -> Frame | null       // timers and animation due by host.now(); null if nothing ran
engine.pending(index) -> bool            // a timer waits or an animation plays
engine.animating(index) -> bool          // an animation plays: tick every display frame
engine.due(index) -> ms | null           // host.now() time of the first timer, if any
engine.count                             // figures defined
```

`figure(options, setup)` is the page's call. The browser host finds the figure from `document.currentScript`; the app's host evaluates the page script first, then each figure's script in order with `globalThis.__figure` set to that figure's place, and `figure` defined to register it.

Setup runs once; draw runs again after every event, timer and tick (a figure without a draw function keeps what setup drew, and an event that would only redraw it gives null). The engine never waits: a host with `pending` true calls `tick` when `due` comes (every display frame while `animating`). The browser host does this with `setTimeout` and `requestAnimationFrame`.

**Frame**

```js
{
  width, height, controlsAbove,          // options and f.size
  drawing,                               // false: no drawing to show (nothing drawn, and no width in the options)
  shapes: [Shape],                       // paint order
  controls: [Control],                   // in the order made
  before: [Part], after: [Part],         // parts placed before the drawing and after the readout
  readout: string | null,                // HTML of the format
  problems: [string],                    // raised making this frame (colours, style keys, …), without the figure's place: the host adds it
  error: string | null,                  // the figure stopped (the error's stack): show it; the figure makes no more frames
}
```

When a figure throws, its frame has the error and shows the drawing as it stood (setup's shapes, or a draw's shapes up to the throw). The browser host then leaves the controls, parts and readout as they were (on mount: the controls as made, code panels empty).

**Shape** (styles resolved by the engine, defaults included; colours stay palette names, and a colour outside the palette is kept as written and reported):

```js
{ k: 'line', x1, y1, x2, y2, s }
{ k: 'rect', x, y, w, h, s }             // s.rx
{ k: 'circle', cx, cy, r, s }
{ k: 'ellipse', cx, cy, rx, ry, s }      // an s.rx overrides rx, as in SVG's attribute order
{ k: 'path', d, s }                      // SVG path data
{ k: 'polyline' | 'polygon', points: [[x, y], …], s }
{ k: 'text', x, y, spans: [{ t, fill?, weight?, style?, size? }], s }   // a string is one span
{ k: 'math', x, y, tex, s: { size, fill, anchor } }   // the host typesets
{ k: 'group', transform: { translate?: [x, y], scale?, rotate? } | null, opacity | null, children: [Shape] }
// s: { fill, stroke, width, dash, linecap, linejoin, opacity, fillOpacity, strokeOpacity, rx,
//      size, weight, style (font-style), font ('mono' | 'sans' | 'serif'), anchor, cursor }, only the keys set
// a shape that can be dragged carries drag: <handle id> and cursor: 'grab'
```

An arrow is a group of its head (a polygon) and its line. Handle ids are new on every draw; for a drag, the host sends the id from the frame the pointer went down on, and the engine keeps that drag function for the whole drag, as the browser always did.

**Control** (as last shown: a stepper's and a play button's state is marked after each draw)

```js
{ id, k: 'button', label /* HTML */, disabled, on }
{ id, k: 'slider', label, min, max, step /* a number or 'any' */, value }   // value kept as a range input keeps it: clamped, on a step from min
{ id, k: 'choice', label: string | null, options: [[value, label /* HTML */]], value }
{ id, k: 'toggle', label, value }
{ id, k: 'input', label /* '' for none */, value, placeholder }
{ id, k: 'stepper', value, count, word }          // "◀ Back" (disabled at 0), "Next ▶" (disabled at count − 1) and "<word> k of n"
{ id, k: 'play', label, playing, done }           // label as shown: '❚❚ Pause' playing, '↺ Replay' done, else its own
```

**Part**

```js
{ id, k: 'code', lines: [html], html: bool, language: string | null, current: [n], marks: { n: 'deleted' | 'changed' | 'added' | 'pending' | … } }
  // lines: each line's inline HTML: escaped (unless the source was html), its comment in <span class="comment"> (muted)
{ id, k: 'panel', html: string | null }           // null: not set yet (shows nothing)
{ id, k: 'legend', items: [[colour, html]] }
```

**Event**

```js
{ k: 'click', control }                     // a button or play; a stepper's Back/Next as control: id + ':back' / ':next'
{ k: 'choose', control, value }             // a choice
{ k: 'input', control, value }              // a slider (a number), toggle (a bool) or text field (a string)
{ k: 'grab', handle }                       // the pointer went down on a handle (gives null)
{ k: 'drag', handle, x, y }                 // in the drawing's coordinates
{ k: 'checked' }                            // a checklist changed (redraw)
{ k: 'redraw' }                             // draw again (the browser host's math arriving)
```

## The page model

`learn::explainer::doc::parse(html) -> Doc`: the file as the runtime builds it.

- **Doc:** the title; the header (kicker, title, byline); the blocks; the page script; whether it loads `components.js`; the figures' scripts in order.
- **Fragments:** `doc::parse_fragment(html, labels)` (and `parse_inline_fragment`) parse the HTML a figure gives (its readout, a panel, a button's or legend's label, a code panel's line) as the runtime's `showHtml` shows it, empty references filled from the page's `labels`.
- **Blocks:** sections (numbered, with their `h2`), headings (`h3`, `h4`), paragraphs (plain, `note`, `legend`), display math (`$$…$$` on its own), lists, checklists (with minutes), asides (definition, remark, checkpoint, with their `h4`), columns (with their widths) and cards, figures (numbered when captioned: a program, a table, a code listing or a picture, and the caption), tables (`numbers`; rows with `current`; cells with header, spans and colour), code (`language`, `output`, the id, lines of coloured spans), details (summary, open), rules, pictures, the quiz link, the stopwatch.
- **Inlines:** text (whitespace collapsed as HTML does), bold, italic, code, colour (the colour classes), links (web, vault file, a reference with its label filled in, a wiki link, a download, a copy), math (`$…$`, `\$` a dollar), sub, sup, line breaks, keys, strike, underline, term links.

## The view

Read explainer opens a page in the format in Learn (`Page::Explainer`, full-pane with a back arrow and the lesson list put away, as a test is), not a browser tab; other HTML still opens in the app's browser. The bar has the page's title and **Open in browser** (the same file in the app's browser, for comparing and as a fallback). Esc goes back.

**Phase 1 (built, October 30, 2026).** The page is read and parsed off the UI thread; the engine then runs on the UI thread (3–6 ms for a micrograd page). Its look is `browser.js`'s house style (sizes, spacing, boxes, margins collapsing as CSS's do) in the app's theme: the palette's neutrals from the theme (the page's background and text, the steps between them mixed as the house style's: card, raised, line, edge; October 30: the theme's own surfaces and translucent border had left boxes and their borders black on black), prose in the note font (the browser's serif), the rest in the interface font (`system-ui`), code in the monospace (SF Mono, the browser's `ui-monospace`).

- **Blocks:** the header (kicker, title, byline); sections with their numbers; `h3`/`h4`; paragraphs, notes and legends (a legend's items laid out as flex items); display math; lists (nested); asides (definition and remark with a left border and heading, checkpoint dashed violet); columns (`data-widths`, stacked under 760 pt) and cards; tables (header row, `numbers`, `tr.current`, colour cells, colspan; columns sized as an auto-layout table sizes them, scrolling sideways if their longest words don't fit); code listings (coloured spans; output wraps, code scrolls sideways); folded sections (the summary toggles them, remembered per file while the app runs); rules; pictures from the vault; the quiz link's card (opens the skill's quiz in Learn, by default the skill the file is named for). Prose is held to 720 pt, the page to 900.
- **Inline:** colours, bold, italic, code chips, math (KaTeX's size as a browser shows it, 1.21 em), sub and sup, links. Web addresses, vault files and wiki links open through the workspace, resolved from the explainer's path (`LearnEvent::OpenLink`; a lesson, atom or test then opens in Learn); `#id` references scroll to their target; term links are underlined, dotted as in the browser.
- **Figures:** a card with, in the frame's order, the controls above (if asked), the parts placed before, the drawing (scaled down to fit, never up), the controls, the readout (fragment-parsed, in a raised box), the parts placed after, and the caption with its bold "Figure N.". Controls are drawn as the browser draws them (buttons, choices with the chosen one highlighted, sliders, steppers with "Step k of n", play, toggles, text fields); they act from phase 2. Code panels show their current lines and marks; panels their HTML (tables included); legends their swatches. A figure that throws shows "This figure stopped: …" in place; problems the engine raises, and the file check's, are listed at the top as the browser lists them.
- **The engine's host** (`engine.rs`): one QuickJS runtime per open explainer, kept while it's shown (for phase 2's events). It evaluates `core.js` (built in with `include_str!`), the lesson's `components.js` if the page loads it, the page script, then each figure's script with `__figure` set to its place (figure *i* ↔ `Doc::figures[i]`), and mounts each. `measure` sums each character's advance in the resolved font (enclosed digits such as ① from Hiragino Sans, as the browser falls back) and takes the font's ascent plus descent for the height; `now` is milliseconds since the runtime started; `label` reads the page's labels; `checked` gives the page's checklists as ticked now (phase 3).

**Phase 2 (built, October 30, 2026): figures act.** `live.rs`, `figure.rs`, the host's `__event`/`__tick`/`__timing` in `engine.rs`; the engine is unchanged.

- **Controls:** buttons, choices, steppers (Back/Next disabled at the ends, "Step k of n"), play (Pause, then Replay) send `click`/`choose`; sliders (`ui::Slider`, 220 pt, its value put back on the step grid at full precision as a range input reads it; `step: 'any'` is a thousandth of the range), toggles (`ui::Checkbox`) and text fields (`ui::TextInput`, one entity per control, kept showing the engine's value) send `input`. The figure takes the frame the engine gives back, as `browser.js`'s `render` does: an error frame keeps the controls, parts and readout as they were; a frame without a readout keeps the last one. Only that figure's frame is computed again; the page's elements are built again (gpui draws the window whole): building them took 0.8 ms (4.2 ms at most) while dragging on the chain-rule page, in the check's build (`render_ms`; layout and paint not counted).
- **Dragging:** a press on a shape with a `drag` handle (hit-tested in `paint::handle_at`: the topmost handle, through group transforms, within 3 pt) sends `grab`; moves, captured window-wide, send `drag` in the drawing's coordinates (the scale undone); the release ends it. The pointer is an open hand over a handle, a closed one while dragging. The press doesn't start a text selection.
- **Time:** after every event and tick, `schedule_figure` asks the engine: animating, it's ticked on every display frame (`on_next_frame`, asked from the render); waiting for a timer, a task sleeps until `due`; nothing pending, nothing runs. Tasks belong to the open page, so closing it stops them. Timers started in setup run from the mount.
- **The readout's fade:** a changed readout fades up 6 pt over 300 ms (an ease-out curve near CSS's `ease`), skipped under reduced motion (`App::reduce_motion`).
- **`checked` and `redraw`:** every figure gets `checked` when a checklist changes (phase 3); `redraw` isn't needed (math is drawn natively from the start).

**Phase 3 (built, October 30, 2026): the format's components and selection.** `components.rs`, `store.rs`, `terms.rs`, `select.rs`.

- **Checklists:** a `ui::Checkbox` per item (green, 18 pt); a ticked item's border is green and its text muted. Ticks are kept in the app's support folder (`learn-explainers.json`, by vault, the explainer's vault path and `checklist:<id>`, the ticked indices as `browser.js` keeps them; never in the vault), read when the page opens, and `f.checked` reads them live, so figures that read them redraw on a tick.
- **Stopwatch:** Start, a button per lap, Stop, Reset, the clock (drawn again twice a second while it runs) and the laps line; kept in the same file under `stop-watch:<id or place>` as the browser's (start time on the epoch clock, so a running watch keeps running across restarts).
- **Copy and download:** every code listing but `pre.output` has a Copy button at its top right, shown on hover, reading "Copied" for 1.2 s; `<a data-copy href="#id">` copies that listing's text (a folded one or a figure's too) and reads "Copied"; `<a download="f.py" href="#id">` saves it through the save dialog, in Downloads by default. Copies go through `app_clipboard` (checks use its in-process clipboard).
- **Term links:** underlined in muted, dotted (1.5 px dots every 3 px, as the browser's `dotted`); hovering shows a card (`ui::floating_surface`) with the entry from the lesson's `Content/Terminology.md`, found by its bold label (`- **Term**: …`) or heading (`## Term`), ignoring case, a parenthesised aside, a plural "s", and naming each side of " / "; else "Not in the terminology." Clicking opens `Terminology.md`.
- **Selecting text, across blocks:** paragraphs, list and checklist items, headings, captions, table cells and code listings' lines are units, numbered in document order as the page is drawn, each registering its text and glyph places as it paints. A drag (from text; a press away from text clears), a double click (a word), a triple click (the unit) and shift-click (extend) select, in the theme's `selection` colour; ⌘C (the `LearnExplainer` key context, its own focus) copies plain text: units joined by a blank line, list items and code lines by a line break, table cells by a tab per cell and a line per row, math as its TeX in `$…$`. Figures' readouts, panels and code panels are selectable too (units of kind `readout`, `panel` and `code`); controls and summaries aren't. Links don't fire at the end of a drag that selected. **For "Add to Tutor":** `LearnPane::explainer_selection()` gives `Selected { text, start, end }`, each a `Location` (the numbered section and its title, the figure, the kind of unit).
- **Add to Tutor (October 30, 2026; [Learn](learn.md) → The tutor beside the lesson):** once a selection is made (not while dragging), a small floating toolbar with "Add to Tutor" hangs 6 pt under the selection's last line (`Selection::end_rect`, `view.rs` `tutor_toolbar`). It is a child of the page's content, placed from where the selection was last painted relative to the content's origin (`ExplainerPage::origin`), so it scrolls with the text; it is computed before the render clears the units. It takes the pointer (`occlude`), so pressing it doesn't clear the selection. Its button puts the passage in a Tutor pane as a quote chip (`explainer-selection`: the explainer, the section, figure and kind of the selection's start) and clears the selection. The browser runtime has the same toolbar (`browser.js`, `.tutor-bar`): on a mouse up or shift-key selection in the app's browser, its button sends `{ tutor: { text, title, section: { number, title }, figure, kind } }` through the explainer bridge, the text with formulas as their TeX (KaTeX's annotation) and blocks on their own lines.
- **Drawn again when it changes (October 30, 2026):** when the open explainer's file, or its lesson's `components.js`, changes on disk (the explainer agent rewrote it), the page is read and run again in place (`LearnPane::explainer_changed`, from the vault index's change): the old drawing, scroll position, ticks and stopwatches stay until the new page is ready.

**The leftovers, fixed (October 30, 2026; Macklin: "Fix all these"):**

- **Dragging past the page's edge** scrolls it: a drag's moves and release are heard window-wide (a canvas's `on_mouse_event`), so it carries on outside the page; past the top or bottom edge (24 px in), the page scrolls every 16 ms, a third of the distance past per frame (2 to 40 px), and the selection follows the pointer over the units scrolled into reach (`select::start_autoscroll`, `edge_speed`).
- **Find (⌘F)** (`find.rs`): a bar at the page's top right, seeded with a one-line selection; the query's matches in every unit's text, ignoring case, marked in the warning colour (stronger for the current one); Enter and ⇧Enter or the arrows step and scroll the match a third of the way down the view; "k of n"; Escape closes it (Learn's Escape closes Find before the page).
- **Readouts and panels** select and are found like the page's text; a code panel's lines are `CodeLine`s, as a listing's (a deleted line struck through in its runs).
- **A term card** follows its link when the page scrolls under a still pointer: a scroll clears it, and the hovered link reports where it's drawn after each repaint (`on_next_frame`), so the card shows again over whichever term link is under the pointer.
- **Speed while dragging a handle:** measured per real mouse move (the figure's script, the page's render, layout, prepaint and paint, and the hidden window's draw), on the longest micrograd page: median 10.4 ms, worst 11.5 ms at first. A profile of 1,500 moves showed 56% in paragraph layout: every paragraph laid out again on every frame, since layout measures a paragraph at more than one width a frame and only the last was kept. Paragraph layouts are now kept between frames, by content and style, at the last four widths (`Flow::laid_at`); words' shaped lines are shared rather than copied into the selection layer each paint (a `ShapedLine` carries about 1.5 KB of inline runs); text and drawings scrolled out of view aren't painted (they still register for selection and Find). Now: median 5.9 ms, worst 7.5 ms, about a third of which is the check waiting on the GPU; the page's render is about 1 ms.

**Reading it as a book (October 30, 2026; [Learn: the lesson dashboard and reading explainers](learn-dashboard.md)).** `reading.rs` here, `learn::explainer::reading` in the model, `crate::reading` shared with the ebook reader.

- **The bar and the foot, as the ebook reader's** (October 30, 2026; Macklin, in a vault note: "title in the center; back button as well as outline button on the left; scroll progress bar on the bottom hidden until area hovered; time left reading+progress number still show (similar to epub reader applet)"): Back and the outline on the bar's left, the title centred (the two sides share the width equally; a long title truncates), the reading settings and Open in browser on the right. The foot's track shows only while the foot is hovered or dragged (a group hover); the section, the percent and the time left always show.
- **Reading settings** (the bar's `Aa`; a popover that takes all input, closed by a click outside or Escape):
  - **Text size** 14–24 px (17 by default): prose at that size, and every other text on the page scaled by the same factor (`Draw::sz`, `ui_text`). Figure drawings keep their own scale.
  - **Line spacing:** Tight 1.5, Normal 1.7, Loose 1.9.
  - **Width:** the prose column at 600, 720 or 840 pt, with the page 180 pt wider.
  - **Font:** the note font, Charter, Iowan or Sans.
  - They are the app's, per vault (`learn-reading.json`).
  - **A change keeps the place, without a jump** (October 30, 2026; Macklin: "when i change the font size in a native explainer, the scroll jitters upwards after a short delay; it also jitters (a lot, even more) when changing line height, content container width, etc"). Before, the scroll kept its fraction of the page, applied once a frame after the new layout was drawn: text and figures don't scale together, so the same fraction landed elsewhere, and parts laid out later moved it again. Now the block at the view's top (a paragraph, heading or figure; each top-level block records its layout and place, `reading::Probe`) and how far into it the view's top was are held, as browsers anchor scrolling: the page's content (`reading::Hold`) finds after layout and before anything is placed how far that block moved, shifts the page back by that much in the same frame and moves the scroll there for the frames after, for 1.5 s after the last change (`Anchor`) or until the reader scrolls, uses the outline or the track. Checked: after each of four changes (size, line spacing, width, back), sampled from the first frame to 120 frames after, the text that was at the top stays there within 5% of its height; with the hold switched off the same check fails (the text 2.7 of its heights away).
- **The outline** (the bar's `list-tree` button; hidden by default, open for the session once shown):
  - **What:** the numbered sections, their `h3`s and `h4`s (`reading::outline`; not headings inside figures, cards, asides or folded sections).
  - **Where:** 248 pt beside the page in panes 980 pt or wider, else over it.
  - **Current:** the entry under the reading line is marked. Each entry's block records where it is drawn as the page paints (`Draw::marked`, keyed by the block's address).
  - **Click:** a row scrolls its heading to 16 pt below the top.
- **The foot:** the ebook reader's thin track (`crate::reading::paint_track`; a click or drag goes there), the current section, and "42% · 6 min left".
  - **Percent:** scrolled ÷ how far it scrolls.
  - **Reading line:** moves from the view's top at the start to its bottom at the end (`reading_line`), so the percent and the time left agree at both ends.
  - **Minutes:** each outline part's words at 200 a minute, code at 100, 20 s a figure, 6 s a display formula, running evenly from one heading to the next.
- **Kept** in `learn-explainers.json` under `reading` (`reading::Progress`):
  - **Fields:** where it was left (and how far it scrolled then), the furthest point, the time on the page (gaps over three minutes dropped), the estimate, when it was first and last opened, and read.
  - **Saved:** a second after scrolling stops, and on leaving.
  - **Restored in the first frame** (October 30, 2026; Macklin: "when i click the read explainer, it opens the explainer at the top, and there is some decent lag before it goes to the saved scroll position: there should be 0 lag and i should start at the correct scroll position"). The place is saved by content too: the top-level block at the view's top and how far into it (`Progress::block`, `into`). Reopening hands that to the same in-frame hold as a settings change (`reading::Hold`), so the first frame that draws the page is laid out there, never at the top, and it's held for 4 s (`OPEN_HOLD`) while figures and math finish laying out. The hold lets go as soon as anything else scrolls the page (the wheel, Find, the outline, a link, keys: `Anchor::last`). Places saved before blocks were recorded go back by their scroll, as before. The check samples the first frame that draws the page; with the old restore it shows the page's top and fails.
  - **Read:** the end reached with a third of the estimate spent.

Still open: the kicker's letter spacing.

**Checks (October 30, 2026).** The Learn check's example run (`NOTOLIBRA_LEARN_EXAMPLE`, micrograd) now drives every interactive figure of the eight explainers (`explainer/checks.rs`): each stepper to its end and back, every choice, each enabled button, each slider to its minimum, maximum and a point between, each handle dragged twice, each timer waited out, and each checklist ticked and unticked; real clicks on a stepper's Next and Back and a real drag of a handle through the window. It logs every action and the figure's readout and controls after it (`explainer-interactions.json`), and `scripts/learn/explainer_interactions.mjs` replays the log in headless Chrome (clicks on the page's buttons, input events on its sliders, a pointer drag on the drawing, clicks on the checklist boxes) and compares frames: 143 of 143 the same (16 interactive figures, 131 actions, 4 checklist ticks compared on every figure of the page). The check went from 130 passing to 165 (0 failing); the base run, with the sampler, has 121. A sampler page in every run checks play, a toggle, a typed text field, `f.every`, `f.checked`, the stopwatch, ticks and the stopwatch kept across reopening, copy and download links, the Copy button, term cards, and selection (a word, across blocks into a listing with ⌘C, math as TeX, a table as tab-separated rows, clearing).

**Module layout** (`native/crates/app/src/learn/explainer/`):

- `engine.rs`: the QuickJS host, the frame types (`Frame`, `Control`, `Part`, `Mounted`), the figure fonts.
- `page.rs`: `ExplainerPage` (an open explainer: path, the page it was opened from, the page model, figures as shown now, scroll, anchors for references, parsed fragments, ticks, stopwatches, the selection) and the Learn pane's methods (open, back, Open in browser, links, the quiz link, folded sections, verification helpers).
- `live.rs` (phase 2): events, drags, timers and animation, the readout's fade, text fields. `components.rs`, `store.rs`, `terms.rs`, `select.rs` (phase 3): checklists, the stopwatch, copy and download; what's kept across runs; term definitions; selection. `checks.rs`: the phase 2 and 3 checks the Learn check runs.
- `view.rs`: the page's blocks (`Draw`, one render: margins, text by place, inlines to `flow` pieces, lists, asides, columns, cards, tables, code, folded sections, the quiz card) and `LearnPane::render_explainer`.
- `figure.rs`: a figure's card, its controls and parts, and `Drawing` (a frame's shapes, centred and scaled to the room).
- `flow.rs`: a paragraph (styled words, code chips, inline math, links), wrapping only at spaces; `paint.rs`: a frame's shapes with gpui; `palette.rs`, `svg_path.rs`.
- `agent.rs`: agents' view of a page (`view_explainer`, `explainer_figure`; [Agents' view](#agents-view)).

**Compared with the browser** (the micrograd lesson's eight explainers, `NOTOLIBRA_LEARN_EXAMPLE`, against headless Chrome at 1000 px): every page draws the same blocks and figures in the same order; native pages are 1–3.5% shorter (the note font against the browser's serif). Figures, graphs, chips, callouts, code panels, steppers and readouts match closely; table columns can differ a little in width (the auto layout is approximated).

## Agents' view

November 1, 2026. Macklin asked that the Learn agents check explainers as Learn draws them, not in the app's browser. Two Learn tools give agents that view (`learn/explainer/agent.rs`; registered in `app_tools/learn.rs`):

- **`view_explainer`** (`file`, optional `at`, `width`, `fresh`, `save`): a picture of the part of the page in view, with where that is (points from the top, of the page's height), the outline marked above, in view and below, every figure program with its controls or the error it stopped with, and what is outside the format. A figure's report also names any box outline that boxes drawn after it paint over (`agent::covered_outlines`: a stroke straddles its edge, so a later filled neighbour with a thinner outline hides its outer half there; a highlighted grid cell drawn mid-grid looked thick on two sides and thin on two), and `html_preview` points at it before `html_render`. `at` scrolls first: top, bottom, down, up, a section's number or title, a figure ("Figure 3", "#id") or an element's id.
- **`explainer_figure`** (`file`, `figure`, `action`, …): acts on one figure as the learner would, through the same engine events Learn's controls send: look, click (a button, play button, toggle or stepper), next and back (a stepper), choose, set (a slider, toggle or text field), drag (a handle by number, to a point in the drawing's coordinates; moved there in eight steps) and wait (timers and animation). It answers with the figure's controls, handles (with where each is when its shape says), readout and error, and a picture of the figure's card.

How it works:

- **A window never shown:** each calling chat gets a Learn pane of its own (`LearnPane::agent_view`) in a window opened with `show: false`, 960 × 1100 points unless `width` asks otherwise. It is never ordered in, so nothing appears on screen.
- **Drawn by hand:** a window never shown gets no display frames, so the tool draws it itself (`Window::draw`), ticking animating figures first as the display would, and pictures gpui's scene (`Window::render_to_image`), at one pixel a point. That function was test-only upstream; the `scene-image` patch (native/vendor/README.md) keeps it in every build.
- **The learner's state is untouched:** an agent view starts each page as a first reading (no kept place, ticks or stopwatches) and saves nothing: no reading progress, ticks, stopwatches, reading settings or last lesson.
- **State between calls:** a chat's figures keep their state between its calls, so an action can be looked at again. The page is read and run again from its start when its file or the lesson's `components.js` changed, when `fresh` is set, or when the width changes.
- **Closed when idle:** a view unused for ten minutes closes its window.
- **Where things are:** figure cards record where they're drawn (`Live::cards`, by `Figure::index`), as the outline's entries and ids already did, so `at` and the figure's picture find them.

The explainer agent runs `view_explainer` after `check_explainer`, and both reviewers use the two tools instead of the browser (`prompts/src/explainer.md`, `reviewer-*.md`).

## In a chat's reply

November 1, 2026 ([native-chat.md](native-chat.md) → Visuals in replies). The same view draws visuals agents show in chats with `html_render`: a Learn pane in inline mode (`explainer/inline.rs`, `LearnPane::inline_visual`) draws only the page's blocks (`Draw::inline_page`: no margins, no header padding) across the reply column, at their own height, which it reports (`VisualResized`) so the chat's row is measured again. It has no bar, outline, foot, find or scroll of its own (selection doesn't autoscroll; the chat's list scrolls), reads no lessons, isn't registered as one of the Learn panes the tutor's context comes from (`LearnPane::bare`), and, as an agent's view, saves nothing. `html_preview` draws the same pane in a window never shown (`agent::preview_visual`) and reports its figures with `agent::visual_report`.

Windows never shown (agents' views and previews) are marked, so their closing doesn't quit the app (`agent::closed_hidden`; before, the app's quit-on-close took any window).

The engine gained the format's charts (`f.plot` after Plotly, `f.chart` after Chart.js; [the format](learn-explainer-format.md#charts)), drawn through one core (`drawChart`) with the shapes every host already draws.

**Diagrams** (`explainer/diagram.rs`, November 1, 2026): `pre.mermaid` blocks are drawn by the `diagrams` crate (Merman) as notes' Mermaid blocks are, in the page's palette (`diagram::colours`), rasterized off the UI thread and cached by definition and colours on the open page (`ExplainerPage::diagrams`); the browser runtime draws them with Mermaid from its CDN, themed from the page's variables.
