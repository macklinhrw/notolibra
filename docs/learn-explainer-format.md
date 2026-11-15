# Learn: the explainer format

Status: version 4 (November 9, 2026: colour, paints, clipping, pictures, labels, markers and pointer handlers, the first phase of [the visual library](learn-visuals.md), 3D scenes, its second, which only the app draws, and motion, layout in a drawing and on the page, and the kits, of its third; every version 3 page draws as before; its fourth phase made this document the reference agents read by topic: [What each part mimics](#what-each-part-mimics) is in the core `visual_format` gives, each `##` section from [Text and layout](#text-and-layout) to [3D](#3d) is a topic or part of one, and the core's own sections and the cookbook are in [the visual reference](learn-visual-reference.md); the same day, after the tutor's first real use of it, `f.tensor`, labels and text that belong to a 3D scene, `f.fit` and the familiar spellings taken as written: [the visual library → From the first real use](learn-visuals.md#from-the-first-real-use-november-9-2026)). Version 3: October 30, 2026. A browser draws it through `explainer.js`; Learn draws it natively ([Learn: drawing explainers natively](learn-explainer-native.md)): text and layout, interactive figures, the components (checklists and stopwatches kept with the app's state, copy and download, term definitions on hover) and text selection.

## Why

Explainers were HTML pages that opened in the app's browser. Macklin wanted them drawn natively in Learn instead, with app parts inside them (a link that opens the quiz first), without losing what HTML gives: free layout (columns, cards) and figures of any kind. Markdown can't lay out a page, and MDX would need React. The figures matter most: every explainer's figures are small programs that draw shapes and redraw them when a control changes.

So the format is **a strict subset of HTML, plus figure programs, plus a library of components**:

- Agents write what they already know: HTML tags, SVG shapes and attribute names, plain JavaScript.
- Every file is still a valid web page. `explainer.js` beside it (in the lesson's `Content` folder) draws it in any browser, in the house style.
- Learn draws the same file natively (see [Drawing it natively](#drawing-it-natively)). Tags with a hyphen are the app's own components, such as `<quiz-link>`.
- **Components are built once and reused.** The format has the common ones (graphs of values and operations, callouts, code that steps line by line, checklists, a stopwatch), so every explainer looks and behaves the same and no page rebuilds them (version 1's pages each carried their own copy of the house CSS, an arrow drawer and a stepper).
- **A page can make what it needs.** Figures are plain JavaScript drawing with SVG's shapes (in the app, the same scripts run in QuickJS), so any 2D figure can be drawn: when no component fits, the page writes its own from the shapes and controls. One that other pages would use goes in the lesson's `components.js`, where every explainer of the lesson can call it (see [Your own components](#your-own-components)).
- The vocabulary is closed, so a file can be checked. In a browser, anything outside it is listed at the top of the page; the `check_explainer` tool reports the same before a file is shown.

The browser runtime is `native/crates/learn/explainer/explainer.js`. The micrograd lesson's eight explainers are written in the format.

## The file

```html
<!doctype html>
<meta charset="utf-8">
<title>The page's title</title>
<script src="explainer.js"></script>

<header>
  <p class="kicker">Lesson · area</p>
  <h1>The page's title</h1>
  <p class="byline">What this page is, and its main source.</p>
</header>

<div class="columns">
  <div class="card"><h4>After this page you can</h4><ol>…</ol></div>
  <div class="card"><h4>What this page assumes</h4><ul>…</ul></div>
</div>

<p>An introduction.</p>

<section id="procedure">
<h2>A section title</h2>
…
</section>

<script>
// The page's shared content for its figures (optional, one script).
</script>
```

The four head lines are fixed; a page that uses its lesson's own components adds a fifth, `<script src="components.js"></script>`. Everything after them is the page's content; no `<html>`, `<head>`, `<body>` or `<main>` (the runtime adds them).

## What each part mimics

Every part copies an API agents already know (AGENTS.md → Tools for agents), so code written for that API works here as written. Where it differs, its section says so. The last column is the part's topic in the agents' reference (`visual_format { topic }`).

| Part | Mimics | Write it as | Topic |
|---|---|---|---|
| Text and layout | **HTML** (a strict subset) | `p`, `ul`, `table`, `figure`, `details`, `pre > code`… with the format's few classes | `page` |
| Math | **LaTeX** in `$…$` and `$$…$$`, as **KaTeX** renders it | `$\frac{a}{b}$` | `page` |
| Figure shapes | **SVG**: its element names, coordinates and attribute names (`clip-path`, `<image>`, `marker-end`, `transform`, `<foreignObject>` too) | `f.rect(x, y, w, h, { fill, stroke, 'stroke-width' })` for `<rect>` | `shapes` |
| Colour | **Tailwind**'s names for a hue's shades and opacity, **Plotly**'s `colorscale` names, **SVG**'s `linearGradient` and `radialGradient` | `'blue-200'`, `'blue/40'`, `f.scale('Viridis', [0, 1])`, `f.linearGradient({ stops })` | `colour` |
| Pointer handlers | **DOM** events as attributes (`onclick`, `onpointermove`, `onwheel`, SVG's `<title>`) | `f.circle(x, y, r, { click: () => …, title: 'What it is' })` | `interaction` |
| Inline `<svg>` (chat visuals) | **SVG 1.1** static shapes, translated into a figure | `<svg viewBox="0 0 400 200">…</svg>` | `page` |
| Charts | **Plotly.js** (`f.plot(data, layout)`, as `Plotly.newPlot(el, data, layout)`) and **Chart.js** (`f.chart(config)`, as `new Chart(ctx, config)`) | the library's own traces, layout and config | `charts` |
| 3D | **Three.js** (`f.three` gives its `THREE`; `f.orbit` is `OrbitControls`; `THREE.SpriteText` is **three-spritetext**'s) and **Plotly.js**'s 3D traces | `new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), material)`; `f.plot([{ type: 'surface', z }])` | `3d` |
| Diagrams | **Mermaid**, embedded as Mermaid's own HTML pages do | `<pre class="mermaid">graph LR; A-->B</pre>` | `page` |
| Motion | **GSAP** (`f.to`, `f.from`, `f.fromTo`, `f.set` and `f.timeline` are `gsap`'s, with its position parameter and its eases) | `f.to(state, { x: 100, duration: 0.6, ease: 'power2.out' })`; `tl.to(dot, { y: 40 }, '<0.2')` | `motion` |
| Shapes that move between draws | **React**'s `key` with **CSS**'s `transition` | `f.rect(x, y, w, h, { key: 'box', transition: 0.3 })` | `motion` |
| Layout in a drawing | **SVG**'s nested `<svg>` (`x`, `y`, `width`, `height`, `viewBox`, `preserveAspectRatio`) | `f.view({ x, y, width, height, viewBox: [0, 0, 100, 100] }, () => { … })` | `layout` |
| Graphs and trees (`f.graph`, `f.tree`) | node and edge lists as **vis-network** and **d3** write them, laid out after **dagre**, **d3**'s tidy tree and **d3-force**; **d3-hierarchy**'s nested data | `f.graph({ nodes, edges: [['a', 'b']], layout: 'layered' })`; `f.tree({ name: 'root', children: [{ name: 'a' }] })` | `kits` |
| Arrays and tensors (`f.tensor`) | **NumPy**'s words: `shape`, `axis`, `keepdims` (PyTorch's `dim` and `keepdim` too) | `f.tensor(data, { names: ['year', 'question'], reduce: { axis: 1, keepdims: true } })` | `kits` |
| Other kits | **XState**'s machine config (`f.stateMachine`), **Mermaid**'s sequence words (`f.sequence`), **vis-timeline**'s items (`f.timeAxis`), the **canvas**'s `arc` (`f.arc`) | `f.stateMachine({ initial: 'idle', states: { idle: { on: { GO: 'done' } }, done: { type: 'final' } } })` | `kits` |
| Controls | **HTML inputs** (`f.slider` takes a range input's `min`, `max`, `step`, `value`) | `f.slider('rate', { min: 0, max: 1, step: 0.1, value: 0.3 })` | `page` |
| Figure programs | a **render function**: setup once, then draw again after every change, as React re-renders | `figure(o, f => { const s = f.slider(…); return () => { … }; })` | `page` |

## Text and layout

The page mimics **HTML**: a strict subset of its tags, with the format's few classes and no CSS of its own. Math is **LaTeX** in `$…$`, as **KaTeX** renders it; a diagram is **Mermaid** in `<pre class="mermaid">`; in a chat visual an inline `<svg>` is **SVG 1.1**.

| Element | Use | Classes and attributes |
|---|---|---|
| `header` | the title block: `p.kicker`, `h1`, `p.byline` | |
| `section` | one numbered part, starting with its `h2` | `id` |
| `h2`, `h3`, `h4` | section title (numbered by the runtime), subheading, a card's or box's heading | `h3`: `id` |
| `p` | a paragraph | `kicker`, `byline` (in the header), `note` (small, muted), `legend` (a colour key: coloured `b`s in a row) |
| `ul`, `ol`, `li` | lists | `ul.checklist` (below) |
| `div.columns` | side-by-side columns, one per child, stacked on narrow panes | `data-widths="2 1"` (relative widths), `id` |
| `div.grid` | equal cells, one per child of any kind (a card, a figure, a list), in rows; fewer to a row on a narrow pane, a cell never narrower than 200 pt | `data-columns="3"` (how many to a row; three by default, two for two or four cells), `data-gap="tight"`, `"normal"` or `"loose"`, `id` |
| `div.card` | a boxed block: in columns, or alone (a set-up box, an exercise) | `id` |
| `aside` | a definition, a remark (a trap, an aside) or a checkpoint, with an `h4` heading (a checkpoint has none) | `definition`, `remark` or `checkpoint` (required), `id` |
| `figure` | a figure: a program, a table or a code listing, then an optional `figcaption` | `small` (text width), `wide` (past the page's column, as wide as the pane lets it be, 1280 pt at most; in a chat visual the reply's whole column, as any figure there), `id` |
| `table` and its parts | a table (`thead`, `tbody`, `tr`, `th`, `td`), scrolling sideways if wide | `numbers` (right-aligned columns after the first); `tr.current` (highlighted); cells: `colspan`, `rowspan`, a colour class |
| `pre > code` | a code listing, with a Copy button | `language-python` and so on; `pre.output` for a program's output (no Copy); `pre.mermaid` for a diagram (below); `pre`: `id` |
| `details > summary` | folded content, such as an answer | `open`, `id` |
| `img` | a picture from the vault | `src`, `alt`, `width` |
| `hr` | a break | |
| inline | `a`, `b`, `strong`, `i`, `em`, `code`, `span`, `sub`, `sup`, `br`, `kbd`, `s`, `u` | colour classes on `b`, `strong`, `i`, `em`, `code`, `span` |

- **Colour classes:** `blue`, `green`, `red`, `cyan`, `pink`, `violet`, `orange`, `yellow`, `muted`. They're the theme's colours, and figures use the same names, so prose and figures agree ("<b class="blue">local derivative</b>" is the blue arrow in the figure). Coloured spans inside `pre` colour code or output (`<span class="green">ok</span>`).
- **Nothing else:** no `style` attributes, `<style>` elements, other classes or other tags. The look is the format's.
- **Math:** LaTeX in `$…$` inline and `$$…$$` on its own line, as in the app's Markdown. `\$` is a literal dollar. `\textcolor{blue}{…}` (and `\color`) take the palette's colour names, so an equation's parts can match the figures'. Math isn't read inside `code`, `pre` or scripts.
- **Numbering and references:** sections with an `h2` and figures with a `figcaption` are numbered by the runtime. Write "Figure N." or a section's number nowhere. An empty link to an `id` on the page shows its name: `<a href="#procedure"></a>` reads "Section 2", and `<a href="#fig-slope"></a>` reads "Figure 6". A figure without a caption isn't numbered.
- **Wiki links:** `[[Note]]`, `[[Note|shown text]]` and `[[Note#Heading]]` in the text (and in readouts and panels) link to the vault's notes, as they do in Markdown notes, and open the note. Not inside `code` or `pre`. Embeds (`![[…]]`) aren't in the format: show a picture with `img`. `check_explainer` lists links that match no note.
- **Links:** web addresses open in the browser; relative links to vault files open as those files open.

### Components in the text

| Component | What it is |
|---|---|
| Copy buttons | every `pre` (not `pre.output`) gets one, shown on hover |
| `<a download="check.py" href="#check-src"></a>` | a link that saves the text of the `pre` with that id as a file; empty, it reads "Download check.py" |
| `<a data-copy href="#check-src">Copy check.py</a>` | a link that copies the text of the `pre` with that id, wherever the `pre` is (a folded one too); empty, it reads "Copy" |
| `<ul class="checklist" id="spec-a">` | items the reader ticks off, kept across visits; `<li data-minutes="8">` shows an estimate. A figure can read the ticks (`f.checked`). Needs an `id`. |
| `<stop-watch laps="Part A done"></stop-watch>` | a stopwatch with Start, a button per lap (`;` between names), Stop and Reset, kept across reloads |
| `<aside class="checkpoint">` | a dashed box marking a point to check before going on |
| `<term-link term="upstream gradient">upstream gradient</term-link>` | a term from the lesson's `Terminology.md` (dotted underline; its definition shows on hover) |
| `<quiz-link>text</quiz-link>` | the skill's quiz: a card that opens the quiz in Learn (`skill="…"` names another skill; by default it's the skill the file is named for) |

### Diagrams

`<pre class="mermaid">` holds a **Mermaid** definition (flowcharts, sequence, state, class and ER diagrams, Gantt charts, …), exactly as Mermaid's own pages embed one. It's drawn in the page's colours; on its own or as a figure's content, with a caption.

```html example
<figure id="fig-flow">
<pre class="mermaid">
flowchart LR
  x[input] --> h[hidden layer] --> y[output]
</pre>
<figcaption>Data flows left to right.</figcaption>
</figure>
```

- Write the definition as for Mermaid; themes and `%%{init}%%` colours are the page's, not the definition's.
- It's drawn by Merman (a Rust port of Mermaid 12.1). A definition it can't draw shows its source and why.
- For a diagram that moves or that the learner works with, draw a figure (`f.graph`) instead.

### Inline SVG (chat visuals)

In a chat visual (`html_render`), an `<svg>` is accepted as **SVG 1.1** writes it, and becomes a figure program drawing the same shapes; inside a `<figure>` it keeps its caption. Explainer files write the figure program themselves.

- **Drawn:** `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path`, `text` (with its `tspan`s joined), `g` with `opacity`; `transform` on any of them, in full (`translate`, `scale`, `rotate`, `skewX`, `skewY`, `matrix`); presentation attributes and `style="…"`, inherited from `g` as in SVG; `viewBox` (scaled to `width`); `linearGradient` and `radialGradient` from `defs` as a `fill` or `stroke`; `clip-path` naming a `clipPath` of one `rect`, `circle`, `ellipse`, `polygon` or `path`; `use` of a shape or `symbol` with an id; `image` with a vault path or a `data:` URL; `marker-start` and `marker-end` on a `line`, `polyline` or `path` as arrowheads.
- **Colours** are written for a white page and land in the theme: black and dark text is ink, greys are the palette's greys, white and pale fills are raised boxes or a hue's soft tint, strong colours the nearest of the eight hues. A gradient's stops land the same way, with their `stop-opacity`.
- **Not drawn** (and named by `html_preview`): filters (the format has no blur or glow), `pattern`, `mask`, `foreignObject`, `<style>` inside the svg, `gradientTransform`, a `clipPath` in `objectBoundingBox` units, and an `image` from the network.

## Figures

A figure's program is a `<script>` inside the `<figure>` that calls `figure` once:

```html example
<figure id="fig-slope">
<script>
figure({ width: 760, height: 300, controls: 'above' }, f => {
  // Setup runs once: controls and state.
  const curve = f.choice(['tanh', 'exp']);
  const input = f.slider('input', { min: -2.5, max: 2.5, step: 0.01, value: 0.8 });
  // The returned function draws; it runs again after every change.
  return () => {
    const tanh = curve.value === 'tanh', fn = tanh ? Math.tanh : Math.exp;
    const ax = f.axes({ x: [-2.5, 2.5], y: tanh ? [-1.3, 1.3] : [0, 13], lines: 'zero' });
    f.curve(fn, ax);
    f.circle(ax.x(input.value), ax.y(fn(input.value)), 7, { fill: 'blue', drag: px => { input.value = ax.fromX(px); } });
    f.readout(`slope = ${f.num(tanh ? 1 - fn(input.value) ** 2 : fn(input.value))}`);
  };
});
</script>
<figcaption>What the figure shows and what to notice.</figcaption>
</figure>
```

- **Setup, then draw.** `figure(options, setup)`: setup runs once, when the page is ready. It makes controls and parts, keeps state in its own variables, and returns a draw function. Draw clears the drawing and draws it again after any change: a control moved, a button pressed, a timer fired, a shape dragged, a checklist ticked. A static figure draws in setup and returns nothing.
- **Options:** `width` and `height` (the drawing's coordinates; it's shown at that size, smaller on a narrow pane) `controls: 'above'` (by default, below), and `transition` (seconds, or `{ duration, ease, delay }`: every keyed shape moves between draws, [Motion](#motion)). `f.size(width, height)` sets the size from setup, and SVG's `viewBox: '0 0 760 300'` is taken as the size. A figure in a column or a grid's cell is drawn as wide as its cell; a `figure.wide` may be given a `width` up to 1240. A figure that draws nothing (code and a stepper only) has no drawing.
- **The order of a figure's parts:** controls (if above), parts placed before (code panels, panels, legends, in the order made), the drawing, controls, the readout, parts placed after (`{ place: 'after' }`), the caption.
- **Only through `f`.** A program may use plain JavaScript and `Math`, and nothing of the page: no `document`, `window`, DOM, storage or network. Timers are `f.after`, `f.every` and `f.play`, not `setTimeout`.
- **One page script** at the top level holds what the page's figures share: data, HTML helpers for its colours, a function turning a step into a `f.graph` spec, and any component of the page's own. A component other pages of the lesson would use goes in `components.js` instead. Figure programs call these functions only inside setup or draw, since figures run once the whole page has loaded.

### Controls

| Call | Gives |
|---|---|
| `f.button(label, onClick)` | `{ label, disabled, on }`, all settable |
| `f.slider(label, { min, max, step, value })` | `{ value }` |
| `f.choice(options, { value, label })` | buttons for one of `options` (strings, or `[value, label]`), after an optional label ("Show:"); `{ value }` |
| `f.toggle(label, on)` | a checkbox; `{ value }` |
| `f.input(label, { value, placeholder })` | a one-line text field; `{ value }`, redrawn as it's typed in |
| `f.stepper(count, { value, label })` | Back and Next with "Step 2 of 7"; `{ value }` from 0, and `{ count }`, settable (a choice that changes how many steps there are) |
| `f.play(label, { duration, loop, scrub })` | Play/Pause (then Replay); `{ value }` is the seconds played, redrawn every frame while playing. `scrub: true` adds a track to drag through it. With `{ timeline }` it plays a timeline ([Motion](#motion)) |

Controls are made in setup, in the order they appear. A button's or a choice's label may hold inline HTML.

### Parts beside the drawing

| Call | Gives |
|---|---|
| `f.code(source, { language, place, html })` | a code panel (a string, or an array of lines), with comments muted. Set in draw: `code.current = 3` (or `[3, 4]`; 1-based lines) highlights lines, `code.marks = { 5: 'deleted', 6: 'changed', 7: 'added', 8: 'pending' }` marks them (`pending`: dimmed, not reached yet), `code.source = …` swaps the code. With `html: true` the lines are inline HTML of the format (colour `span`s for parts of a line; escape `<` and `&` yourself), a comment outside any span still muted |
| `f.panel({ place })` | `{ html }`: HTML of the format set in draw, such as a table with a `tr.current` row |
| `f.legend([[colour, text], …], { place })` | a colour key: a swatch and text per item |
| `f.readout(html)` | the text under the drawing, set while drawing, with math and references. It fades in when it changes. |

### State and time

| Call | Does |
|---|---|
| `f.checked(listId)` | the ticks of the page's `ul.checklist` with that id, one boolean per item; the figure redraws when one changes |
| `f.after(ms, fn)`, `f.every(ms, fn)`, `f.clearTimers()` | timers whose callbacks redraw |
| `f.ref('#id')` | a section's or figure's name for drawn text ("Figure 5"), as an empty link shows it |
| `f.measure(content, s)` | `{ width, height }` of text, in the drawing's font (monospace unless `font-family` says otherwise); the width of a prefix gives where a character falls |
| `f.num(v, digits)` | a number for display: at most `digits` decimals (3 by default), no trailing zeros, a real minus sign |
| `f.width`, `f.height` | the drawing's size |

### Your own components

When no component fits, make one: a function that draws with `f`'s shapes (and `f.measure`, `f.graph`, `f.callout`, …), taking its data and options. In the page script, it serves that page; in the lesson's `Content/components.js` (a plain script of such functions, loaded by `<script src="components.js"></script>` after the runtime), it serves every explainer of the lesson, so a later page reuses it instead of making it again.

```js fragment
// components.js: a horizontal bar per value, labelled, scaled to the widest.
function bars(f, x, y, items, o = {}) {
  const width = o.width || 300, height = o.height || 22, max = Math.max(...items.map(i => Math.abs(i.value)));
  items.forEach((item, i) => {
    const top = y + i * (height + 8);
    f.text(x - 8, top + height * 0.7, item.label, { 'text-anchor': 'end' });
    f.rect(x, top, width * Math.abs(item.value) / max, height, { fill: item.color || 'blue', stroke: 'none', rx: 4 });
    f.text(x + width * Math.abs(item.value) / max + 6, top + height * 0.7, f.num(item.value), { fill: 'muted' });
  });
}
```

- **Same rules as figures:** plain JavaScript and `Math`; colours from the palette; nothing of the page (`document`, `window`, timers, storage, network).
- **Name it for what it draws** (`bars`, `numberLine`, `matrix`), with its options in an object, and a one-line comment saying what it draws.
- **A component other lessons would want** is a candidate for the format itself: say so in the report.

### What the format can't do

Anything a 2D picture, a 3D scene, a control and some arithmetic can show, a page can draw. These it can't:
- **textures, cast shadows and shaders** in a scene: surfaces are lit colours;
- **blur, glows and filters**: `shadow: true` is the one shadow;
- **sound and video**;
- **running real code** (Python, a shell): a page can show code and step through what it does, not execute it;
- **its own CSS**: layout is the format's (columns, cards, figures), so a page can't restyle text or invent a layout;
- **other pages inside it** (iframes) or anything from the network.

## Shapes

Shapes mimic **SVG**: the same element names, coordinates (y grows downwards, text `y` is its baseline) and attribute names. Each takes a style object last.

| Call | Default style |
|---|---|
| `f.line(x1, y1, x2, y2, s)` | `stroke: 'faint'`, width 2 |
| `f.arrow(x1, y1, x2, y2, s)` | a line with a head at its end, coloured like the line; `head` sets its length |
| `f.bentArrow(x1, y1, cx, cy, x2, y2, s)` | an arrow curving through the control point `(cx, cy)` |
| `f.polyArrow(points, s)` | an arrow along `[[x, y], …]`, with its head on the last segment |
| `f.rect(x, y, w, h, s)` | the house box: `fill: 'raised'` (a step lighter than the figure's card), `stroke: 'edge'`, width 1.5, `rx: 8` (rounded: for a box that stands alone) |
| `f.circle(cx, cy, r, s)`, `f.ellipse(cx, cy, rx, ry, s)` | `fill: 'raised'`, `stroke: 'edge'`, width 1.5 |
| `f.path(d, s)` | SVG path data; `fill: 'none'`, `stroke: 'faint'`, width 2 |
| `f.polyline(points, s)`, `f.polygon(points, s)` | points as `[[x, y], …]` |
| `f.text(x, y, content, s)` | `fill: 'ink'`, size 14, monospace. `content` is a string, or spans: `['plain', ['coloured', { fill: 'green', 'font-weight': 700 }], …]` |
| `f.math(x, y, tex, s)` | TeX at `(x, y)` (its baseline), in the page's math font; `font-size`, `fill`, `text-anchor` |
| `f.textbox(x, y, width, content, s)` | plain text wrapped to `width`, its first line's baseline at `y`, lines 1.4 × the font size apart; gives back its height |
| `f.label(x, y, html, { width, anchor, place, 'font-size', fill })` | SVG's `<foreignObject>`, in its commonest use: a rich label in the format's inline HTML (bold, colour classes, `code`, `$math$`, `sub`, `sup`), wrapped to `width`, in the interface font at size 14. `anchor` is the point of its box that sits on `(x, y)`: `'top left'` (the default), `'center'`, `'bottom right'`, … or `[ax, ay]` from 0 to 1; `place: 'above' \| 'below' \| 'left' \| 'right'` puts it beside the point instead, `gap` (6) away. Gives back its box `{ x, y, width, height }`, to draw around it |
| `f.image(x, y, w, h, source, s)` | SVG's `<image>`, stretched to the box. `source` is a vault picture's path (as `img`'s `src`), or pixels: `{ data: [[v, …], …], scale }` (a grid of numbers through a colour scale: a heat map, a pixel grid, a field, at any size; `scale` is `f.scale`'s function or name, `Viridis` over the data's range by default; a missing cell is clear), or `{ rgba, width, height }` as a canvas `ImageData`. `'image-rendering': 'pixelated'` keeps pixels sharp (the default for `data`), `'auto'` smooths |
| `f.group({ translate, scale, rotate, skewX, matrix, opacity, clip }, () => { … })` | SVG's `<g>`: shapes drawn inside are transformed, faded and clipped together. SVG's own `transform: 'translate(10 20) rotate(30)'` is read too |

- **Style keys** (SVG's names; camelCase works too): `fill`, `stroke`, `stroke-width`, `stroke-dasharray`, `stroke-dashoffset`, `stroke-linecap`, `stroke-linejoin`, `opacity`, `fill-opacity`, `stroke-opacity`, `rx`, `font-size`, `font-weight`, `font-style`, `font-family` (`mono`, `sans` or `serif`), `text-anchor`, `letter-spacing`, `dominant-baseline` (`middle` or `hanging`: `y` is then that line of the text, not its baseline), `marker-start` and `marker-end`, `shadow`, `head` (arrows), `cursor`, the pointer's: `drag`, `click`, `hover`, `wheel`, `title` ([Pointer handlers](#pointer-handlers)), and `key` and `transition`, which name a shape across draws and move it between them ([Motion](#motion)).
- **Spellings from elsewhere, taken as written:** the canvas's `fillStyle`, `strokeStyle` and `lineWidth`; CSS's `border-radius` (`rx`), `text-align`, `color` on a text, a `font` shorthand (`'bold 14px sans-serif'`) and sizes as `'12px'`; SVG's `dx` and `dy` on a text or a label. A shape takes no `transform`, `style` or `class`: a transform is a group's (`f.group({ rotate: [deg, cx, cy] }, () => { … })`), a style's declarations are keys, colour is `fill` and `stroke`. Each of these, written on a shape, is answered with the format's way.
- **Boxes that touch are square.** Rounded corners are for a box that stands alone. Cells of a grid, a row of boxes with no gap, a part inside a box: `rx: 0`, so neighbours share one line (rounded corners that meet leave notches and doubled borders, and the cells read as a blob); or leave a gap. A kit draws such a grid whole: `f.tensor`, `f.matrix`, `f.cells`, `f.table` ([Components in the drawing](#components-in-the-drawing)).
- **Colours** are the palette's names: `ink`, `muted`, `faint`, `edge`, `line`, `bg`, `card`, `raised`, the eight hues `blue`, `green`, `red`, `cyan`, `pink`, `violet`, `orange`, `yellow`, each hue's shades and `-soft`, any of them with an opacity, or `none` ([Colour](#colour)). Never hex values: the theme decides the colours.
- **Transforms** (`f.group`): `translate: [x, y]`, `scale: k` or `[kx, ky]`, `rotate: deg` or `[deg, cx, cy]` (about a point), `skewX: deg`, `skewY: deg`, and `matrix: [a, b, c, d, e, f]` as SVG's `matrix()`. Several keys apply in that order (the matrix first), as SVG applies `matrix(…) translate(…) scale(…) rotate(…) skewX(…)`; for another order, nest groups or write the matrix.
- **Text stays level.** Text, formulas and labels in a group that turns, shears or stretches move with the group and are drawn level, at their own size along the group's scale: the app doesn't turn text. For a label along a slanted line, draw the text outside the turned group, at the point it belongs.
- **Clipping** (`clip`, SVG's `clip-path`): `{ rect: [x, y, w, h, rx] }`, `{ circle: [cx, cy, r] }` or `{ path: d }`, in the group's own coordinates. Shapes inside show only within it; text, math and labels inside are cut to the clip's bounding box.
- **Markers** (`marker-start`, `marker-end` on `f.line`, `f.polyline` and `f.path`): `'arrow'`, `'dot'` or `'bar'`, in the line's colour, pointing along the line's end (a curve's tangent). The line stops short of an arrowhead's point. `f.arrow` and its kin are still the short way to one arrow.
- **Shadow:** `shadow: true` gives a shape the app's dark depth shadow. There are no glows: no blur, no coloured shadows.
- **Drawing order:** shapes paint in the order they're drawn, as in SVG, and a stroke straddles its edge, so a filled shape drawn later covers the outer half of an earlier one's outline where they touch. Draw a highlight outline (a thicker or coloured border on one cell of a grid, one box of a row) after the shapes around it, in a second pass, or its covered sides look thinner. `html_preview` and the figure reports name any outline covered this way, beside their layout advice ([Checking](#checking)).
- **Dragging:** `drag: (x, y) => { … }` on a shape makes it a handle. The function gets the pointer in the drawing's coordinates while the shape is dragged, and the figure redraws after each call.

## Colour

Colours mimic **Tailwind**'s names, scales **Plotly**'s `colorscale` names, gradients **SVG**'s. All are made from the theme's palette, so a page reads in any theme.

| Write | For |
|---|---|
| `'blue'` | a hue as the house style has it. It sits where Tailwind's 400 does: `'blue-400'` is `'blue'` |
| `'blue-50'` … `'blue-950'` | Tailwind's shades of a hue (50, 100, 200 … 900, 950), lightest first: `blue-200` a pale blue, `blue-700` a deep one |
| `'blue/40'`, `'ink/60'`, `'red-700/50'` | Tailwind's slash: that colour at 40% opacity. `'blue-soft'` is `'blue/16'` |
| `f.scale(name \| stops, [lo, hi])` | a colour scale: gives `v => colour` (clamped to `[lo, hi]`; `[0, 1]` by default; `'none'` for a value that isn't a number). Names are Plotly's: sequential `Viridis`, `Plasma`, `Inferno`, `Magma`, `Cividis`, `Turbo`, `Blues`, `Greens`, `Reds`, `Greys`; diverging `RdBu`, `PiYG`, `Spectral`. Stops are the page's own, between palette colours: `[[0, 'blue'], [0.5, 'bg'], [1, 'red']]` |
| `f.linearGradient({ x1, y1, x2, y2, stops })` | SVG's `<linearGradient>`: a paint for `fill` or `stroke`. `stops: [[0, 'blue'], [1, 'violet/0']]`; left to right by default (`x1: 0, y1: 0, x2: 1, y2: 0`) |
| `f.radialGradient({ cx, cy, r, stops })` | SVG's `<radialGradient>`: from the centre out (`cx: 0.5, cy: 0.5, r: 0.5` by default) |
| `f.hatch({ angle, gap, stroke, 'stroke-width' })` | parallel lines (SVG's `<pattern>` in its commonest use), `gap` (6) apart, `angle` degrees (45) anticlockwise from the horizontal, in `stroke` (`muted`): a second texture where colour is taken |

- **Gradient coordinates** are fractions of the shape's box (SVG's `objectBoundingBox`, its default), or the drawing's own with `units: 'userSpaceOnUse'`.
- **`Blues`, `Greens`, `Reds` and `Greys`** run from the page's background to the theme's hue (ink for `Greys`), and `RdBu`, `PiYG` and `Spectral` are made of the palette's hues (the diverging ones passing through the background), so they read in any theme. The six sequential ones before them are Plotly's own colours.
- **A scale's colours are colours:** what `f.scale` gives goes in `fill`, `stroke`, a gradient's stop or a text span, like a name. Make a scale and a gradient once, in setup.
- **Heat maps and pixel grids** are `f.image` with `data` and a scale, at any size (a rectangle per cell is for a few hundred cells).

## Pointer handlers

Pointer handlers mimic the **DOM**'s event attributes (`onclick`, `onpointermove`, `onwheel`) and **SVG**'s `<title>`: they are style keys on a shape. Each makes its shape a hit target, and the figure draws again after it runs.

| Key | Called |
|---|---|
| `drag: (x, y) => …` | while the shape is dragged, with the pointer in the drawing's coordinates |
| `click: () => …` | on a press and release without a drag (`onclick`); the pointer is a hand over it |
| `hover: (x, y) => …` | while the pointer is over the shape, with its place; `(null, null)` when it leaves (`onpointermove`, `onpointerleave`) |
| `wheel: (dy, x, y) => …` | on a scroll over the shape (`dy` positive scrolls down, as `deltaY`); the page doesn't scroll then (`onwheel`) |
| `title: 'text'` | no handler: the text shows beside the pointer over the shape (SVG's `<title>`) |

- Keep what a handler changes in setup's variables, and draw from them: `hover: x => { over = x != null; }`, then `fill: over ? 'orange' : 'raised'`.
- Where shapes overlap, each kind of handler goes to the topmost shape that has one: a click lands on a button drawn over a wheel's zone, and the wheel still reaches the zone.
- `f.label` and `f.image` take the same keys.

## Motion

Motion mimics **GSAP**: `f.to` is `gsap.to`, `f.timeline` is `gsap.timeline`, with its position parameter and its eases' names (CSS's ease names work too). Shapes that move between draws mimic **React**'s `key` with **CSS**'s `transition`. Time is the app's clock: a figure is drawn every frame only while something runs.

| Call | Does |
|---|---|
| `f.to(target, vars)` | tweens the numbers and colours of a plain object (or of each object in an array) from where they are to `vars`, the figure drawing every frame meanwhile. It starts at once |
| `f.from(target, vars)`, `f.fromTo(target, fromVars, toVars)` | from `vars` to where they are; from one to the other. The target is put at its start at once |
| `f.set(target, vars)` | sets them at once (in a timeline: at that moment) |
| `f.timeline({ repeat, yoyo, repeatDelay, delay, paused, defaults, onStart, onUpdate, onComplete })` | a timeline: `.to`, `.from`, `.fromTo` and `.set` (each with a position last), `.add(tween \| timeline \| fn, position)`, `.addLabel(name, position)`, `.call(fn, params, position)`. It plays at once unless `paused` |
| `f.ease(name)` | the easing function `t => …`, from 0 to 1 |
| `f.play(label, { timeline, scrub })` | a Play / Pause / Replay button for a timeline (or a tween); `scrub: true` adds a track the learner drags through it. Gives `{ value, playing, duration, timeline }` |

- **Targets are plain objects** the draw function reads (`const dot = { x: 40, fill: 'blue' }`), not shapes: there are no elements or selectors here. A property that holds a colour (a palette name, a shade, an opacity, a scale's colour) tweens through the palette, and is its name again at each end.
- **Tween vars:** the properties to move, and `duration` (seconds; 0.5), `ease` (`'power1.out'`), `delay`, `repeat` (−1 for ever), `yoyo`, `repeatDelay`, `stagger` (seconds between an array's targets, or `{ each, from: 'start' \| 'center' \| 'end' \| index }`), `paused`, `onStart`, `onUpdate`, `onComplete`, `onRepeat`. A number may be relative: `x: '+=40'`.
- **Controls**, on a tween or a timeline: `play()`, `pause()`, `resume()`, `restart()`, `reverse()`, `seek(seconds \| label)`, `progress(p)`, `time(t)`, `totalTime()`, `duration()`, `totalDuration()`, `isActive()`, `paused()`, `reversed()`, `timeScale(k)`, `kill()`. `seek`, `progress` and `time` fire no callbacks unless their last argument is `false`, as GSAP's.
- **The position parameter** (the last argument of a timeline's `.to` and its kin), as GSAP's: a number of seconds; `'<'` the start of the one before, `'>'` its end, `'<0.3'`, `'>-0.1'`; `'+=0.2'` after the end of the timeline, `'-=0.1'` before it; a label, `'label+=0.5'`. Nothing: the end of the timeline.
- **Eases** by GSAP's names: `none`, `power1` to `power4`, `sine`, `expo`, `circ`, `back`, `elastic`, `bounce`, each with `.in`, `.out` or `.inOut` (a bare name is its `.out`; `back.out(2)` and `elastic.out(1, 0.3)` take GSAP's parameters). By CSS's: `linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out`, `cubic-bezier(a, b, c, d)`, `steps(n)`. As in GSAP, `power1` is the square and `power2` the cube: `power1.out` at 0.5 is 0.75, `power2.out` 0.875. A name that isn't one stops the figure with the nearest that is.
- **Make tweens in setup or in a handler**, never in the draw function: it runs on every frame of a tween.
- **Reduced motion:** under the system's setting tweens and transitions are at their ends at once; `seek` and a scrub track still work.

```js example
figure({ width: 640, height: 220 }, f => {
  // A timeline with a scrub track: bars rise one after another, then a marker crosses them.
  const bars = [0, 1, 2, 3].map(() => ({ h: 0 })), marker = { x: 60, opacity: 0 };
  const tl = f.timeline({ paused: true, defaults: { ease: 'power2.out' } });
  tl.to(bars, { h: 120, duration: 0.5, stagger: 0.15 })      // each bar 0.15 s after the one before
    .to(marker, { opacity: 1, duration: 0.2 }, '+=0.2')     // 0.2 s after the bars end
    .to(marker, { x: 580, duration: 1.2, ease: 'none' }, '<');   // with the fade
  f.play('▶ Play', { timeline: tl, scrub: true });
  return () => {
    bars.forEach((bar, i) => f.rect(100 + i * 120, 190 - bar.h, 80, bar.h, { fill: 'blue', stroke: 'none' }));
    f.line(marker.x, 40, marker.x, 190, { stroke: 'orange', opacity: marker.opacity });
  };
});
```

**Shapes that move between draws.** A shape with `key: 'name'` is the same shape in the next draw. With `transition` (seconds, or `{ duration, ease, delay }`; `true` is 0.3 s on CSS's `ease`), or with the figure's option `transition` for every keyed shape, it moves from where it was shown to where the new draw puts it. The draw function still runs once per change: the engine draws the frames between.

- **What moves:** positions and sizes (`x`, `y`, `w`, `h`, `cx`, `cy`, `r`, `rx`, `ry`, a line's ends), `points` of the same count, a path's `d` when its commands are the same (else the new path at once), a keyed group's transform and `opacity` (its children move with it), and a style's numbers and colours (`opacity`, `stroke-width`, `font-size`, `fill`, `stroke`).
- **A new keyed shape fades in; one gone from the draw fades out**, in its old place in the order. A text's words, a label's HTML and a picture's pixels are the new draw's at once.
- **Interrupted, a shape turns from where it is.** A draw for another reason (a hover, a timer) while shapes are on their way doesn't start them over.
- **A key names one shape of a draw** (two shapes with one key is a problem). `f.arrow` and a line with markers move whole. `transition: 0` holds one shape still under the figure's option.
- **Kits take `key` and `transition`** and key their parts under it; a list's item may carry its own `key`, so it slides to its new place.

```js example
figure({ width: 640, height: 200, transition: 0.35 }, f => {
  // A keyed stepper: each box is keyed by its value, so a swap slides the two boxes past each other.
  const orders = [[3, 1, 2], [1, 3, 2], [1, 2, 3]], step = f.stepper(orders.length);
  return () => orders[step.value].forEach((v, slot) => {
    f.rect(140 + slot * 130, 70, 100, 60, { key: 'box' + v, fill: v === 3 ? 'orange-soft' : 'raised' });
    f.text(190 + slot * 130, 106, String(v), { key: 'text' + v, 'text-anchor': 'middle' });
  });
});
```

## Layout

`f.view` mimics **SVG**'s nested `<svg>`: `x`, `y`, `width`, `height`, `viewBox` and `preserveAspectRatio` mean what they do there.

| Call | Does |
|---|---|
| `f.view({ x, y, width, height, viewBox, preserveAspectRatio, clip }, () => { … })` | draws what's inside in a viewport of the drawing. Inside, `f.width` and `f.height` are the viewBox's, shapes are in its coordinates, and handlers get the pointer in them. Gives `{ x, y, width, height, viewBox, scale, toDrawing(x, y), fromDrawing(x, y), result }` |
| `f.grid({ rows, columns, gap, x, y, width, height, titles }, (cell, i, row, column) => { … })` | small multiples: a view per cell, over the whole drawing unless `x`, `y`, `width` and `height` say otherwise. Give `rows` and `columns`, or one of them with `count` (or `titles`, one per cell): the other is worked out. `titles` puts a line over each cell; `gap` is 16. Gives the cells' boxes |

- **`viewBox`** is `[x, y, width, height]` (or SVG's string). Without one the view is its own size, moved to `(x, y)`. It keeps its shape and is centred (`'xMidYMid meet'`), as in SVG; `preserveAspectRatio: 'none'` stretches it, and `'xMinYMin slice'` and the rest are SVG's.
- **`clip: true`** hides what leaves the view (SVG's `overflow: hidden`). It is off unless asked for: a clipped group is drawn as a picture.
- **Everything fits its view:** `f.axes`, `f.plot`, `f.chart` and the kits size themselves from `f.width` and `f.height`, so a chart or a graph drawn in a view, or in a grid's cell, fits it. Views nest.
- **On the page**, layout is the page's: `figure.wide` and `div.grid` ([Text and layout](#text-and-layout)).

```js example
figure({ width: 720, height: 230 }, f => {
  // Small multiples: three cells, each drawn by the same code in its own view.
  const waves = [['sin x', Math.sin], ['sin 2x', x => Math.sin(2 * x)], ['sin 3x', x => Math.sin(3 * x)]];
  f.grid({ columns: 3, titles: waves.map(w => w[0]) }, (cell, i) => {
    const ax = f.axes({ x: [0, 2 * Math.PI], y: [-1.3, 1.3], lines: 'zero', box: [8, 8, f.width - 8, f.height - 8] });
    f.curve(waves[i][1], ax);
  });
});
```

## Components in the drawing

Kits are components drawn on the shapes, and where a library you know has the data's shape, the kit mimics it: **vis-network** and **d3** node and edge lists laid out after **dagre** (`f.graph`), **d3-hierarchy** (`f.tree`), **XState** (`f.stateMachine`), **Mermaid**'s sequence words (`f.sequence`), **vis-timeline** (`f.timeAxis`), the **canvas**'s `arc` (`f.arc`), an HTML range input (`f.numberLine`), an HTML table (`f.table`) and **NumPy**'s `shape`, `axis` and `keepdims` (`f.tensor`). Each gives back the geometry it drew, to draw on top of; takes the palette's colours; and takes `key` and `transition`, so its parts move between draws ([Motion](#motion); with a `transition` and no `key`, a kit is keyed by its place among the draw's kits). An option a kit doesn't take is named, with the nearest it does. Text that is too wide for its box is drawn smaller, then cut with an ellipsis. Cells that touch are square, with one line between them; a box that stands alone is rounded.

**Graphs.** `f.graph(spec)` mimics **vis-network**'s and **d3**'s node and edge lists, laid out after **dagre** (`layout: 'layered'`: `direction` is dagre's `rankdir`, with its `nodesep` and `ranksep`), **d3**'s tidy tree and **d3-force**. It draws values, operations and labels joined by arrows: expression graphs, data flow, call graphs, pipelines, flowcharts. It gives back `{ nodes, bounds, edges, groups }`: each node's `x`, `y`, `w`, `h`, `top`, `bottom`, `left`, `right` (and `r`), the box around them all, each edge's points and each group's box.

```js example
figure({ width: 640, height: 260 }, f => {
  // Laid out for you: nodes without x and y.
  f.graph({
    layout: 'layered', direction: 'LR',
    nodes: [
      { id: 'in', label: 'request', shape: 'pill' }, { id: 'ok', label: 'signed in?', shape: 'diamond' },
      { id: 'db', label: 'database', shape: 'cylinder' }, { id: 'login', label: 'log in', shape: 'hexagon', stroke: 'orange' },
      { id: 'out', label: 'response', shape: 'pill', stroke: 'green' },
    ],
    edges: [['in', 'ok'], ['ok', 'db', { label: 'yes' }], ['db', 'out'], ['ok', 'login', { label: 'no', stroke: 'orange' }], ['login', 'out']],
    groups: [{ id: 'server', label: 'On the server', nodes: ['ok', 'db', 'login'] }],
  });
});
```

```js fragment
f.graph({ layout: 'tree', nodes: [{ id: 'a' }, { id: 'b' }, { id: 'c' }], edges: [['a', 'b'], ['a', 'c']], arrow: 'none' });   // a tidy tree
f.graph({ layout: 'force', shape: 'circle', arrow: 'none', nodes: people, edges: knows });                                  // still, and the same every time
```

| `layout` | Places the nodes |
|---|---|
| `'layered'` (the default when nodes have no `x` and `y`) | in ranks, after dagre's method: every edge points to a later rank (a cycle's back edge is turned round for the ranks and drawn the way it points), crossings are reduced, and a long edge bends through the ranks between. `direction: 'LR'` (the default), `'RL'`, `'TB'` or `'BT'`; `nodesep` (24) between neighbours in a rank, `ranksep` (48, more when edges carry labels) between ranks |
| `'tree'` | as d3's tidy tree (Reingold and Tilford's): parents centred over their children, top to bottom unless `direction` says otherwise. Each node hangs from the first node that points at it |
| `'radial'` | the tidy tree turned round its root |
| `'force'` | as d3-force: links pull, nodes push apart, run to rest before the first draw. Nothing moves afterwards, and the same graph is the same picture every time. `ranksep` is a link's length (40), `charge` the push (420) |
| `'circle'`, `'grid'` | evenly round a circle, from the top; in rows of `columns` |

- **A layout fits the drawing** (or the view it's drawn in), centred inside `margin` (16) or `box: [left, top, right, bottom]`. Nodes are sized from their text. A graph too big for its room has its gaps shrunk; if its nodes then overlap, a problem says so. A layout is worked out once and kept while the graph is the same.
- **Node shapes:** `shape: 'rect'` (the default), `'pill'`, `'circle'`, `'diamond'`, `'hexagon'`, `'cylinder'`, `'note'` or `'none'`, on a node or for the whole graph.
- **Arrows and curves:** `arrow: 'end'` (the default), `'both'` or `'none'`; `curve: 'smooth'` (the default when layered), `'straight'` or `'step'`; on an edge or for the whole graph. An edge from a node to itself is a loop over it; two edges between a pair, one each way, are drawn apart.
- **Groups:** `groups: [{ id, label, nodes: [ids], stroke, fill }]` draws a labelled box behind its nodes; a layered layout keeps a group's nodes side by side.

Placed by hand, nodes carry `x` and `y`:

```js example
figure({ width: 420, height: 200 }, f => {
  f.graph({
    nodes: [
      { id: 'a', x: 80, y: 140, label: 'a = 0.5', sub: 'grad 1.2', stroke: 'green', width: 3 },  // a value box
      { id: 'mul', op: '×', x: 220, y: 140 },                                                     // an operation circle
      { id: 'rest', text: '… → L', x: 350, y: 140 },                                              // a bare label
    ],
    edges: [['a', 'mul', { stroke: 'blue', label: '2', labelAt: [0, -10] }], ['mul', 'rest', { 'stroke-dasharray': '5 4' }]],
    callout: { at: 'mul', title: 'local × upstream = grad', lines: ['a.grad = 2 × 0.6 = 1.2'] },
  });
});
```

- **Value nodes:** `label` (bold), an optional second line `sub`, and further lines `more: [...]` (muted, smaller), as strings or spans, centred in the box; sized `w` × `h` (placed by hand: 124 × 60, 22 taller per `more` line, or 40 high with no `sub`; laid out, or of another shape: from its text), `align: 'left'` for left-aligned lines, `labelStyle`, `subStyle`, `moreStyle`, `lineHeight`, and `stroke`, `width`, `fill` and `dash` (a dash pattern, `'6 4'`) for the box.
- **Operation nodes:** `op` (the symbol), `r` (24), `size` (the symbol's font size), `stroke`, `width`, `fill`, `dash`.
- **Text nodes:** `text`, `textStyle`.
- **On any node:** `above` and `below` (a blue bold note above or below it; `aboveStyle`, `belowStyle`), `mark` (a symbol in its corner, such as `'✓'`; `markColor`; beside the badge when there is one), `badge` (a number in a filled circle on its corner; `badgeColor`).
- **Edges:** `[from, to, style]`. They're clipped to the nodes' outlines and end in an arrowhead. Style keys as for a line, plus `bend` (curves the edge to its left by that much; negative to the right), `elbow` (a right angle: `'hv'` across then down, `'vh'` down then across), `via` (`[[x, y], …]`: through these points, for any route), `label`, `labelAt` (`[dx, dy]` from the edge's middle), `labelStyle`, and `fromOffset`/`toOffset` (`[dx, dy]` from a box's centre, where two edges would otherwise meet).
- **By hand:** nodes have `x` and `y` (their centre) or `left` and `top` (their corner); or `row: { x, y, gap }` lays them left to right in order, and `grid: { x, y, columns, gap, gapY }` in rows of `columns`, in cells the size of the largest node (a table of boxes). `chain: true` (or a style) joins each node to the next.
- **The callout:** `callout: { at, title, lines, place }` puts a callout at the top of the drawing (`place: 'bottom'` for the bottom) with a dashed leader to the node.

**Trees, machines and sequences.**

| Call | Draws |
|---|---|
| `f.tree(root, { children, label, node, edge, layout, direction, nodesep, ranksep, shape })` | **d3-hierarchy**'s nested data (`{ name, children: [...] }`) as a tidy tree. `children` and `label` are accessors (a function, or a field's name; `d.children` and `d.name` unless given); `node(d, id, depth)` and `edge(parent, child)` give one node's or edge's own style (`{ stroke, fill, width, shape, sub }`); `layout: 'radial'` turns it round its root. Short labels are circles. Gives what `f.graph` does, and `root` and `descendants`, each with `x`, `y`, `depth`, `data`, `parent` and `children`, as d3's nodes |
| `f.stateMachine(machine, { current, visited, layout, direction, shape })` | **XState**'s machine config (`{ initial: 'idle', states: { idle: { on: { FETCH: 'loading' } }, done: { type: 'final' } } }`), or `{ states: [id \| { id, label, accepting }], transitions: [{ from, to, label }], initial }`. The `current` state is lit, a final one has a second outline, a dot marks where it starts, and transitions between the same two states share an arrow. Gives what `f.graph` does |
| `f.sequence({ participants, messages }, { upTo, current, x, y, width, rowHeight })` | **Mermaid**'s sequenceDiagram words: a lane per participant (a name, or `{ id, label, color }`), and `messages` down the page: `{ from, to, text }`, a reply with `type: 'dashed'` (or Mermaid's `arrow: '-->>'`), a message to itself, a note as `{ note, over }`. `upTo: k` draws the first k (a stepper), `current: i` lights one. Gives `{ participants, messages }` with their places |

**Numbers and space.** Those drawn on axes take what `f.axes` (or `f.plot`) gave back.

| Call | Draws |
|---|---|
| `f.numberLine({ min, max, step, x, y, width, ticks, labels, minor, points, ranges, jumps, arrows })` | a number line, with an HTML range input's `min`, `max` and `step`. `points: [{ value, label, color, open }]`; `ranges: [{ from, to, label, color, open: [left, right] }]` (an interval: an open end is a hollow dot); `jumps: [{ from, to, label }]` (hops over the line). Gives `{ x(v), fromX(px), y, left, right }` |
| `f.matrix(rows, { x, y, cx, cy, cell, brackets, label, rowLabels, colLabels, highlight, format, fill, colorscale })` | a matrix in `brackets` (`'square'`, `'round'`, `'bar'` or `'none'`), with `label` before it (`'A ='`). `highlight: [{ row: 1 }, { col: 0 }, { cell: [r, c] }, { rows: [0, 1], cols: [1, 2] }]`, each with a `color`. Gives `{ x, y, width, height, cell(r, c), left, right, top, bottom }` |
| `f.vector(ax, from, to, { label, stroke, components, labelAt, drag })` | an arrow on axes between two points (`f.vector(ax, to)`: from the origin); `components: true` dashes its x and y parts |
| `f.vectorField((x, y) => [u, v], ax, { count, step, scale, normalize, stroke, colorscale })` | arrows on a grid of the axes, coloured by their length (one colour with `stroke`) |
| `f.grid2d(ax, { matrix: [[a, b], [c, d]], step, basis, axes, stroke })` | a coordinate grid, moved by a 2 × 2 matrix when given one; `basis: true` draws where the unit vectors land. Gives `{ apply([x, y]), point([x, y]), det }` |
| `f.contour((x, y) => z, ax, levels, { labels, stroke, colorscale, samples })` | level lines; `levels` is how many, or their values. Gives `{ levels, min, max, scale }`, `scale(level)` being that line's colour |
| `f.area(fn, ax, from, to, { fill, baseline })` | the region under `y = fn(x)` between two xs, down to `baseline` (0, a number or another function). Gives `{ value }`: its area |
| `f.parametric(t => [x, y], [t0, t1], ax, s)` | a curve by a parameter, styled as `f.curve` |
| `f.polar({ cx, cy, r, max, rings, spokes, labels })` | a polar grid (`labels: 'degrees'`, `'radians'` or `false`). Gives `{ point(θ, r), angle(x, y), radius(x, y), curve(θ => r, s) }`, angles in radians, anticlockwise from the right |

**Arrays and tensors.** `f.tensor(data, options)` takes an array as **NumPy** writes one and speaks its words: `shape`, `axis`, `keepdims` (PyTorch's `dim` and `keepdim` are read too). It draws a 1-D to 4-D array as a grid of square cells with every value in its cell: a 2-D one as rows and columns, a 3-D one as slabs set obliquely one behind another, a 4-D one as a row of such blocks. Each axis is labelled along its edge with its indices, its name, its length and which axis it is, and the shape is written as NumPy prints it: `(2, 3, 4)`.

| Option | Does |
|---|---|
| `data` | nested lists as `np.array` takes them (`[[1, 2], [3, 4]]`), or a flat array with `shape: [2, 3, 4]` |
| `names: ['year', 'question', 'option']` | a name an axis |
| `reduce: { axis, keepdims, op, progress }` | NumPy's reduction, as `a.sum(axis=(1, 2), keepdims=True)`. `axis` is one axis or a list (a negative one counts from the last; none: all of them); `op` is `'sum'` (the default), `'mean'`, `'max'`, `'min'` or `'prod'`. Cells are tinted by the result they pool into, and each group is edged in its colour. As `progress` goes from 0 to 1 they slide along the reduced axes into their result, leaving the array's outline in dashes. The result's shape is written after the array's: `(2, 1, 1)` with `keepdims`, `(2,)` without |
| `broadcast: 0–1` | with `reduce` at `progress: 1`: each result stretched back over the cells it came from, as broadcasting does when the array is divided by it |
| `highlight: [[1, null, 2], { at: [0], color: 'green' }]` | outlines cells as NumPy indexes them: `null` is `:`, so `[1, null, 2]` is `a[1, :, 2]` |
| `format` | decimals for the values (`2`), or `(value, index) => text` |
| `colorscale: 'Blues'` | tints cells by their value (without `reduce`) |
| `layout: 'flat'` | a 3-D array's slabs side by side and level (`'slabs'`, the default, sets them obliquely) |
| `cell`, `x`, `y` | a cell's side (else 44, or what the widest value needs, brought down until the array fits the drawing), and the kit's top left (else it is centred) |

- **Tween `progress` and `broadcast`** on a timeline for the learner to play (`f.timeline`, and `f.play` with `scrub: true`), or set them from a slider. With `transition` on the figure, a change of `axis` between draws is eased too.
- **It gives back** `{ shape, result, resultShape, cell(i, j, k), resultCell(i, j, k), groups, box, x, y, width, height }`. `result` is nested as NumPy would return it; `cell` and `resultCell` give `{ x, y, w, h, cx, cy }`, to draw on top; each of `groups` is `{ index, color, value, cells }`.
- **Values that don't fit** their cells are drawn smaller, then left out with a problem that says so: shorten them with `format`, draw fewer cells, or use `colorscale`. An array of more than four dimensions stops the figure, saying what is drawn: draw a slice of it.

```html example
<figure>
<script>
figure({ width: 640, height: 250, controls: 'above' }, f => {
  // Counts of answers: 2 years × 3 questions × 4 options.
  const T = [[[1, 2, 3, 4], [2, 1, 1, 1], [3, 0, 1, 1]], [[3, 1, 0, 2], [4, 4, 1, 1], [6, 2, 2, 4]]];
  const sums = {
    'sum((1, 2))': { axis: [1, 2], of: 'year', then: 'so each year\'s block sums to 1: this is the one that normalises a year' },
    'sum((2, 0))': { axis: [2, 0], of: 'question', then: 'pooled across both years, so a year\'s block no longer sums to 1' },
    'sum(2)': { axis: [2], of: '(year, question) row', then: 'so each row sums to 1 and a year sums to 3' },
  };
  const pick = f.choice(Object.keys(sums), { label: 'keepdim=True, with' });
  // One timeline: the cells pool into their totals, then each total is stretched back over its cells.
  const at = { pool: 0, spread: 0 };
  const tl = f.timeline({ paused: true, defaults: { ease: 'power2.inOut' } });
  tl.to(at, { pool: 1, duration: 1.4 }).to(at, { spread: 1, duration: 1.2 }, '+=0.4');
  f.play('▶ Sum, then divide', { timeline: tl, scrub: true });
  return () => {
    const sum = sums[pick.value];
    f.tensor(T, { names: ['year', 'question', 'option'], reduce: { axis: sum.axis, keepdims: true, progress: at.pool }, broadcast: at.spread });
    f.readout(at.spread > 0.5 ? `Each total is stretched back over the cells it came from: <code>T / T.${pick.value}</code> divides every cell by its own ${sum.of}'s total, ${sum.then}.`
      : at.pool > 0.5 ? `One total per <b>${sum.of}</b>. A summed axis keeps length 1, so the totals still line up with <code>T</code>.`
      : `Cells of one colour are added into one total: one per <b>${sum.of}</b>.`);
  };
});
</script>
<figcaption>Which cells a sum pools together. Choose the axes, then play: the cells of one colour slide into their total, and the total spreads back for the division.</figcaption>
</figure>
```

**Geometry marks.** Points are `[x, y]` in the drawing.

| Call | Draws |
|---|---|
| `f.angle(vertex, a, b, { label, r, stroke, reflex })` | the angle at `vertex` between the rays to `a` and `b`: an arc (a right angle: a small square) and its label. The smaller angle, unless `reflex`. Gives `{ degrees, radians, at }` |
| `f.rightAngle(vertex, a, b, { size })` | the small square alone |
| `f.brace(from, to, { label, side, depth })` | a curly brace along a span, its label at its point. `side` is `'above'` (the default) or `'below'`, or `'left'` or `'right'` of the way from → to |
| `f.dimension(from, to, { label, side, offset, arrows })` | a measured span: a line beside it with arrowheads (`arrows: false`: bars) and its measure |
| `f.arc(x, y, radius, startAngle, endAngle, { counterclockwise, …style })` | the **canvas**'s `arc`: radians, clockwise on the screen from the right. The style may add `'marker-end': 'arrow'` |
| `f.tick(from, to, count)` | tick marks across a segment's middle: equal sides carry the same count |

**Data structures.** Items are values, or `{ value, key, fill, stroke, color }`. An item's `key` names it across draws: with a `transition` it slides to its new place.

| Call | Draws |
|---|---|
| `f.cells(values, { x, y, cell, gap, indices, start, pointers, ranges, highlight, direction, label })` | an array or a stretch of memory: cells with their indices; `pointers: { lo: 0, hi: 7 }` (or `[{ at, label, color, side }]`) under them, `ranges: [{ from, to, label }]` over them, `highlight: [i]` or `{ i: colour }`; `direction: 'column'`. Gives `{ x, y, width, height, cell(i) }` |
| `f.stack(values, { x, y, width, cell, capacity, top, label })` | a stack, the last value on top |
| `f.queue(values, { x, y, cell, capacity, labels, label })` | a queue, the front on the left |
| `f.linkedList(values, { x, y, cell, gap, doubly, pointers, nil })` | nodes and their links (`pointers: { head: 0 }` unless given; `nil: false` for no end mark). Gives `{ node(i) }` |
| `f.table(rows, { head, x, y, width, widths, align, current, highlight })` | a table drawn in the picture, as an HTML table's head and rows: `current` is a row's index, `highlight: [{ row, col, color }]`. Gives `{ cell(r, c), row(r) }` |
| `f.timeAxis(events, { x, y, width, min, max, step, ticks, format })` | events on a time axis, as **vis-timeline**'s items: `{ start, content }` a moment, with `end` a span; numbers, or dates as `'2024-03-05'`. (GSAP's name `f.timeline` is the animation's.) Gives `{ x(v), fromX(px), y, events }` |

```js example
figure({ width: 640, height: 200, transition: 0.3 }, f => {
  // A binary search: the pointers and the range move between steps.
  const values = [2, 5, 8, 12, 16, 23, 38], steps = [{ lo: 0, mid: 3, hi: 6 }, { lo: 4, mid: 5, hi: 6 }], step = f.stepper(steps.length);
  return () => { const s = steps[step.value]; f.cells(values, { pointers: s, ranges: [{ from: s.lo, to: s.hi, label: 'still possible' }], highlight: [s.mid] }); };
});
```

**The rest.**

| Call | Draws |
|---|---|
| `f.callout(x, y, { title, lines, place, stroke, size })` | a box of text lines sized to fit, with a dashed leader to `(x, y)`. `place`: `'above'` the point (the default), `'below'`, or at the drawing's `'top'` or `'bottom'` |
| `f.chips(x, y, items, { current, height, gap, size, empty })` | a row of small labelled boxes: an array, a stack, an order. Items are strings or `{ text, color, stroke, fill, bold }`; `current` outlines one (an index) or several (a list). Gives the row's right end. |
| `f.axes({ x: [x0, x1], y: [y0, y1], box: [left, top, right, bottom], lines, xTicks, yTicks, xLabel, yLabel })` | maps data to the drawing: `ax.x(v)`, `ax.y(v)`, and back with `ax.fromX(px)`, `ax.fromY(py)`. Draws axis lines (`lines: 'frame'`, the default, `'zero'` through the origin, or `false`) and any ticks and labels |
| `f.curve(fn, ax, s, samples)` | `y = fn(x)` across the axes, broken where it leaves them; violet, width 2.5, by default |

## Charts

`f.plot(data, layout)` takes **Plotly.js**'s traces and layout, as `Plotly.newPlot(el, data, layout)`; `f.chart(config)` takes **Chart.js**'s config, as `new Chart(ctx, config)`. Write either as for its library, inside a figure's program. The chart is drawn in the format's look (the palette's colours, round ticks, margins measured from its labels) at any size from 320 × 200 to 1200 × 600, answers the pointer with a tooltip, and gives back its axes, so the figure can draw on top of it.

```js example
figure({ width: 640, height: 300 }, f => {
  // Plotly: f.plot(data, layout), as Plotly.newPlot(el, data, layout).
  const ax = f.plot([
    { x: [1, 2, 3, 4, 5], y: [2.3, 1.1, 0.7, 0.55, 0.5], mode: 'lines+markers', name: 'train' },
    { x: [1, 2, 3, 4, 5], y: [2.4, 1.4, 1.0, 0.95, 0.97], name: 'validation', line: { dash: 'dash' } },
  ], {
    xaxis: { title: { text: 'epoch' }, dtick: 1 }, yaxis: { title: 'loss', rangemode: 'tozero' },
    shapes: [{ type: 'line', xref: 'paper', x0: 0, x1: 1, y0: 1, y1: 1, line: { dash: 'dot' } }],
    annotations: [{ x: 4, y: 0.95, text: 'validation stops improving', ax: 0, ay: -40 }],
    hovermode: 'x unified',
  });
  f.circle(ax.x(4), ax.y(0.95), 7, { fill: 'none', stroke: 'orange' });   // on top, through the axes it gave back
});
figure({ width: 640, height: 300 }, f => {
  // Chart.js: f.chart(config), as new Chart(ctx, config).
  f.chart({
    type: 'bar',
    data: { labels: ['Mon', 'Tue', 'Wed', 'Thu'], datasets: [
      { label: 'Distance (km)', data: [3, 5, 2, 6] },
      { label: 'Pace (min/km)', data: [5.4, 5.1, 5.8, 4.9], type: 'line', yAxisID: 'y1', tension: 0.3 },
    ] },
    options: {
      scales: { y: { beginAtZero: true, title: { display: true, text: 'km' } }, y1: { position: 'right', min: 4, max: 6 } },
      plugins: { title: { display: true, text: 'A week of running' } },
    },
  });
});
```

**Reading the lists.** `marker{color size line{width}}` stands for `marker.color`, `marker.size` and `marker.line.width`; `steps[]{range}` is a list of objects with `range`. A list is everything that is read: anything else is reported, not fatal (see "What isn't read", below).

**Plotly traces.** Every trace reads `type name visible showlegend opacity hoverinfo hovertemplate hovertext customdata`, and by its `type`:

| `type` | Draws | Reads |
|---|---|---|
| `scatter` (the default; `scattergl` too) | lines, markers, text, areas, bubbles, error bars | `x y x0 dx y0 dy xaxis yaxis mode text textposition texttemplate textfont{size color} line{color width dash shape smoothing} marker{color size symbol opacity sizeref sizemode sizemin colorscale reversescale cmin cmax cmid showscale colorbar{…} line{color width}} fill fillcolor connectgaps stackgroup groupnorm error_x{…} error_y{…}` |
| `bar` | bars, upright or `orientation: 'h'` | `x y x0 dx y0 dy xaxis yaxis orientation base width offset offsetgroup text textposition texttemplate textfont{size color} marker{color opacity colorscale reversescale cmin cmax cmid showscale colorbar{…} line{color width}} error_x{…} error_y{…}` |
| `histogram` | counts in bins (of `x`, or of `y` lying down) | `x y xaxis yaxis orientation nbinsx nbinsy xbins{start end size} ybins{start end size} histnorm histfunc cumulative{enabled direction} offsetgroup text textposition texttemplate textfont{size color} marker{color opacity line{color width}}` |
| `histogram2d` | counts in a grid of bins, as a heat map | `x y xaxis yaxis nbinsx nbinsy xbins{start end size} ybins{start end size} histnorm colorscale reversescale zmin zmax zmid showscale colorbar{…} xgap ygap zsmooth` |
| `heatmap` | a grid of values through a colour scale: one picture when large, a rectangle per cell (with its text) when small, worded or gapped | `z x y x0 dx y0 dy xaxis yaxis transpose colorscale reversescale zmin zmax zmid showscale colorbar{…} text texttemplate textfont{size color} xgap ygap zsmooth` |
| `contour` | level lines and bands of a grid of values | `z x y x0 dx y0 dy xaxis yaxis transpose colorscale reversescale zmin zmax zmid showscale colorbar{…} ncontours contours{start end size coloring showlabels showlines labelformat labelfont{size}} line{color width dash}` |
| `box` | quartiles, whiskers at 1.5 IQR, outliers; grouped by `x` or by `name` | `x y x0 y0 xaxis yaxis orientation boxpoints boxmean jitter pointpos whiskerwidth width quartilemethod q1 median q3 lowerfence upperfence mean sd marker{color size opacity} line{color width} fillcolor` |
| `violin` | a kernel density, with an inner box, a mean line, points | `x y x0 y0 xaxis yaxis orientation side points jitter pointpos bandwidth spanmode span scalemode width box{visible width} meanline{visible} marker{color size opacity} line{color width} fillcolor` |
| `candlestick`, `ohlc` | open, high, low, close | `x x0 dx open high low close xaxis yaxis increasing{line{color}} decreasing{line{color}}` |
| `waterfall` | running totals | `x y x0 dx y0 dy xaxis yaxis orientation measure base width offset offsetgroup text textposition texttemplate textfont{size color} connector{visible line{color width dash}} increasing{marker{color}} decreasing{marker{color}} totals{marker{color}}` |
| `funnel` | stages narrowing downwards | `x y xaxis yaxis orientation textinfo text textposition texttemplate textfont{size color} marker{color opacity colorscale reversescale cmin cmax cmid} connector{visible fillcolor}` |
| `scatterpolar` (`scatterpolargl` too) | lines and markers round a centre; `fill: 'toself'` is a radar chart | `r theta r0 dr theta0 dtheta thetaunit subplot mode text texttemplate line{color width dash shape smoothing} marker{color size symbol opacity sizeref sizemode sizemin colorscale reversescale cmin cmax cmid} fill fillcolor connectgaps` |
| `barpolar` | bars round a centre (a wind rose) | `r theta r0 dr theta0 dtheta thetaunit subplot width base text marker{color opacity colorscale reversescale cmin cmax cmid line{color width}}` |
| `pie` | slices, with a `hole` for a doughnut | `labels values hole text textinfo textposition texttemplate pull sort direction rotation title{text} marker{colors line{color width}} domain{row column x y}` |
| `sankey` | flows between nodes, left to right | `orientation valueformat valuesuffix node{label color pad thickness line{color width}} link{source target value color label} domain{row column x y}` |
| `treemap` | a hierarchy as nested rectangles | `labels parents values ids branchvalues text textinfo texttemplate maxdepth marker{colors colorscale reversescale cmin cmax line{color width}} tiling{packing pad} domain{row column x y}` |
| `sunburst` | a hierarchy as rings | `labels parents values ids branchvalues text textinfo texttemplate maxdepth rotation sort marker{colors colorscale reversescale cmin cmax line{color width}} domain{row column x y}` |
| `indicator` | a number, its change, a gauge | `mode value title{text} number{prefix suffix valueformat} delta{reference relative valueformat prefix suffix increasing{color} decreasing{color}} gauge{shape axis{range tickvals visible} bar{color thickness} steps[]{range color} threshold{value line{color width}}} domain{row column x y}` |
| `table` | a header and rows | `header{values align height} cells{values align height format prefix suffix} columnwidth domain{row column x y}` |

- `colorbar{…}` is `colorbar{title{text} tickformat tickvals ticktext tickprefix ticksuffix thickness}`; `error_x{…}` and `error_y{…}` are `{type array arrayminus value valueminus symmetric visible color thickness width}`, with `type` one of `data`, `percent`, `constant`, `sqrt`.
- **`mode`:** `lines`, `markers` and `text` joined by `+`. **`line.shape`:** `linear`, `spline`, `hv`, `vh`, `hvh`, `vhv`. **`line.dash`:** `solid`, `dot`, `dash`, `longdash`, `dashdot`, `longdashdot`, or lengths as `'5 3'`. **`fill`:** `tozeroy`, `tozerox`, `tonexty`, `tonextx`, `toself`, `tonext`.
- **`marker.symbol`:** `circle`, `square`, `diamond`, `cross`, `x`, `triangle-up`, `triangle-down`, `triangle-left`, `triangle-right`, `star`, `hexagon`, each also with `-open`. **`marker.size`** is a diameter in pixels, or an array with `sizeref` and `sizemode: 'area'` for bubbles (bubbles too big for the drawing are brought down together). **`marker.color`** is a colour, a colour per point, or numbers through `colorscale`.
- **`colorscale`:** a scale's name as `f.scale` has them (`Viridis`, `Plasma`, `Inferno`, `Magma`, `Cividis`, `Turbo`, `Blues`, `Greens`, `Reds`, `Greys`, `RdBu`, `PiYG`, `Spectral`), or stops as `[[0, 'white'], [1, 'red']]`. Plotly's other names draw as the nearest of these (`Hot` as `Inferno`, `Jet` as `Turbo`, `YlOrRd` from the background through yellow to red); a name the charts don't know is said, and drawn in `Viridis`.
- **`text`** on points and bars: `textposition` is `top`/`middle`/`bottom` with `left`/`center`/`right` on a scatter; `inside`, `outside`, `auto` or `none` on bars, where `auto` puts the text inside a bar that has room and beside one that doesn't. **`texttemplate`** and **`hovertemplate`** read `%{x}`, `%{y:.2f}`, `%{z}`, `%{text}`, `%{label}`, `%{value}`, `%{percent}`, `%{customdata[0]}` (a d3-format or d3-time-format after the colon), `<br>` for a new line, and drop `<extra>`.
- **`textinfo`:** on a `pie`, `label`, `value`, `percent`, `text` joined by `+`, or `none`; on a `funnel`, `value`, `label`, `text`, `percent initial`, `percent previous`, `percent total`; on a `treemap` or `sunburst`, `label`, `value`, `text`, `percent parent`, `percent root`.
- **`histogram`:** `nbinsx` is the most bins there may be (as Plotly's); `histnorm` is `percent`, `probability`, `density` or `probability density`; `histfunc` is `count`, `sum`, `avg`, `min` or `max`; traces that share an axis share their bins. Overlay two with `layout.barmode: 'overlay'` and an `opacity`.
- **`box`:** `boxpoints` is `outliers` (the default), `all`, `suspectedoutliers` or `false`; `boxmean` is `true` or `'sd'`; `quartilemethod` is `linear` (Plotly's default), `exclusive` or `inclusive`. **`violin`:** `side` is `both`, `positive` or `negative`; `points` as `boxpoints`.
- **`contour`:** `contours.coloring` is `fill` (the default), `lines`, `heatmap` or `none`; levels are `contours{start end size}`, or about `ncontours` round ones.
- **`indicator`:** `mode` is `number`, `delta` and `gauge` joined by `+`; `gauge.shape` is `angular` or `bullet`.
- **`table`:** `cells.values` is a list of columns; `cells.format` a d3-format per column.

**Plotly layout.**

| Part | Reads |
|---|---|
| `layout` | `title{text x xanchor subtitle{text}} showlegend legend{orientation x y xanchor yanchor} margin{l r t b} hovermode barmode barnorm bargap bargroupgap boxmode boxgap boxgroupgap violinmode violingap violingroupgap waterfallmode funnelgap grid{rows columns pattern roworder subplots xaxes yaxes} xaxis yaxis polar annotations[] shapes[]` |
| `xaxis`, `yaxis` (and `xaxis2`, `yaxis3`, …) | `type title{text} range autorange rangemode tickformat tickprefix ticksuffix tickvals ticktext tickmode tickangle dtick tick0 nticks ticks showticklabels showgrid showline zeroline visible side overlaying anchor domain categoryorder categoryarray scaleanchor scaleratio automargin rangeslider{visible}` |
| `polar` (and `polar2`, …) | `domain{row column x y} hole bargap barmode gridshape radialaxis{range dtick tick0 tickvals tickformat tickprefix ticksuffix showticklabels showgrid visible angle} angularaxis{type direction rotation period categoryarray thetaunit tickvals ticktext dtick showticklabels showgrid showline visible}` |
| `annotations[]` | `x y text xref yref showarrow ax ay xanchor yanchor xshift yshift align font{size color} arrowcolor arrowwidth standoff bgcolor bordercolor visible` |
| `shapes[]` | `type x0 y0 x1 y1 xref yref line{color width dash} fillcolor opacity layer visible label{text textposition font{size color}}` |

- **Axis `type`:** `linear`, `log`, `date`, `category`. Without one it follows the data: numbers are linear, ISO date strings (`'2024-03-05'`, `'2024-03-05 14:30'`) a date axis, other strings categories in the order they first appear. A date may also be milliseconds since 1970 with `type: 'date'`; dates are read and shown in UTC.
- **`tickformat`:** d3-format on a number axis (`.2f`, `.0%`, `,d`, `.2s`, `$,.0f`, `+.1f`, `.3e`, `~s`), d3-time-format on a date axis (`%b %Y`, `%H:%M`, `%Y-%m-%d`, `%-d %B`). `dtick` is a step in the axis's units, on a date axis milliseconds or `'M1'`, `'M3'`, `'M12'`. `range` is `[low, high]` (a log axis's in powers of ten, as Plotly's); `autorange: 'reversed'` turns the axis round.
- **Subplots:** `grid: { rows, columns, pattern: 'independent' }` gives each cell its own `xaxisN` and `yaxisN`, row by row, and a trace names its pair with `xaxis: 'x2', yaxis: 'y2'`. Without `pattern`, a column shares its x axis and a row its y axis (`xaxis2` is the second column, `yaxis2` the second row). Axis `domain: [0, 0.45]` places plots by hand. Traces with no axes (`pie`, `sankey`, `treemap`, `sunburst`, `indicator`, `table`) and `polar` take `domain: { row, column }` in the grid, or `domain: { x: [0, 0.5] }`; several with no place given sit side by side.
- **A second y axis:** `yaxis2: { overlaying: 'y', side: 'right' }`, and `yaxis: 'y2'` on its traces.
- **`legend`:** above the plot by default; below it with `orientation: 'h'` (above again with `y` of 0.5 or more); on the right with `orientation: 'v'` or `x` of 1 or more; inside the plot at `x` and `y` between 0 and 1, by `xanchor` and `yanchor`. It wraps onto rows.
- **`barmode`:** `group` (the default), `stack`, `relative` (negative values below zero) or `overlay`; `barnorm` is `percent` or `fraction`. **`hovermode`:** see Hover.
- **`annotations`:** text at `x`, `y` on the axes (`xref: 'x2'`), on the whole plot area (`'paper'`, 0 to 1) or on one plot's (`'x2 domain'`); with an arrow by default, from the text `ax`, `ay` pixels away (`showarrow: false` for bare text). `<br>` breaks a line, `<b>` is bold. **`shapes`:** `type` is `line`, `rect` or `circle`, by the same refs; `layer: 'below'` draws under the traces.
- **`margin`** is the least room round the plots: the charts take more when their labels need it. `scaleanchor: 'x'` on `yaxis` gives the two axes equal units. `anchor`, `automargin` and `rangeslider.visible: false` are what the charts do anyway.

**Chart.js.**

| Part | Reads |
|---|---|
| `type` | `line`, `bar`, `scatter`, `bubble`, `pie`, `doughnut`, `polarArea`, `radar` (a dataset's own `type` mixes `line`, `bar`, `scatter`, `bubble`) |
| `data` | `labels datasets[]{label data type hidden borderColor backgroundColor borderWidth borderDash pointRadius pointStyle pointBackgroundColor pointBorderColor pointBorderWidth fill{target} tension stepped showLine spanGaps xAxisID yAxisID stack barPercentage categoryPercentage cutout}` |
| `options` | `indexAxis cutout rotation scales{…} plugins{title{display text align} subtitle{display text} legend{display position align} tooltip{enabled mode} annotation{annotations}} interaction{mode} elements{line{tension borderWidth} point{radius pointStyle}} datasets{bar{barPercentage categoryPercentage}}` |
| `options.scales.x`, `.y`, `.r`, or any id | `type axis position display title{display text} min max suggestedMin suggestedMax beginAtZero reverse stacked labels grid{display drawOnChartArea circular} ticks{stepSize maxTicksLimit callback display} time{unit} angleLines{display} pointLabels{display}` |
| each of `options.plugins.annotation.annotations` | `type display scaleID value endValue xMin xMax yMin yMax xValue yValue xScaleID yScaleID borderColor borderWidth borderDash backgroundColor radius content color font{size} drawTime label{content display position color}` |

- **A dataset's `data`:** numbers (one per label), points as `{ x, y }`, bubbles as `{ x, y, r }` (`r` in pixels), or `[low, high]` for a floating bar.
- **Scale `type`:** `linear`, `logarithmic`, `time` (with `time.unit`: `second`, `minute`, `hour`, `day`, `week`, `month`, `quarter`, `year`), `category`. `ticks.callback(value, index, ticks)` is called as written. A second axis is a dataset's `yAxisID: 'y1'` with `scales.y1: { position: 'right' }`. `indexAxis: 'y'` lays bars down.
- **Stacking:** `stacked: true` on the value scale stacks bars (and areas); a dataset's `stack` names its group, and groups stand side by side.
- **`fill`:** `true` or `'origin'`, `'start'`, `'end'`, a dataset's index, or `'+1'` and `'-1'` for the dataset after or before. `tension` above 0 curves a line; `stepped` is `true`, `'before'`, `'after'` or `'middle'`. **`pointStyle`:** `circle`, `rect`, `rectRounded`, `rectRot`, `triangle`, `cross`, `crossRot`, `star`, `line`, `dash`.
- **Annotations:** `type` is `line` (`yMin` and `yMax`, `xMin` and `xMax`, or `scaleID` with `value`), `box`, `ellipse`, `point` (`xValue`, `yValue`, `radius`) or `label` (`content`); a line's or box's own `label` shows with `display: true`.

**Hover.** A chart draws its own tooltip (a small box of the palette) with a mark on what it names; it stays inside the drawing, and works in a figure that draws once as in one that draws again.

| Write | For |
|---|---|
| `hovermode: 'closest'` (the default) | the nearest point's values; the bar, box, cell, slice, node or flow under the pointer |
| `hovermode: 'x unified'` or `'x'` (`'y unified'`, `'y'`) | a rule at the nearest x (or y) and every series' value there |
| `hovermode: false` | no tooltip; `hoverinfo: 'skip'` leaves one trace out |
| `hovertemplate`, `hovertext` | what a trace's tooltip says |
| Chart.js `interaction.mode` | `nearest` (the default) and `point` as `closest`; `index`, `x`, `y` as the unified ones |
| Chart.js `plugins.tooltip.enabled: false` | no tooltip |

**Colours** may be written as the libraries take them (palette colours, `#hex`, `rgb()`, `rgba()`, `hsl()` or CSS names): each is drawn as the palette's nearest of the eight hues, keeping its opacity, since the theme decides the colours. A colour that `f.scale` gave stays itself. Series without one take blue, violet, green, red, cyan, pink, orange and yellow in turn.

**What isn't read is said, not fatal.** An attribute outside the lists is ignored and named in the figure's problems with the nearest names that are read (`scatter.marker.symbl is ignored (charts read: scatter.marker.symbol, …)`); fonts, backgrounds, sizes and animation are named as the theme's or the figure's to decide. A value an attribute doesn't take is named with those it does. These stop the figure, with the list of what can be drawn: a trace `type` outside the table (`f.plot can't draw a trace of type "scattergeo" … It draws scatter, bar, …`), a Chart.js `type` outside its list, an axis or scale `type` outside its four, and a `barmode` outside its four. Plotly's 3D traces (`scatter3d`, `surface`, `mesh3d`, `cone`) are under [3D](#3d), in a plot of their own.

**What a chart gives back.**

| Chart | Gives |
|---|---|
| on x and y axes | `ax.x(v)`, `ax.y(v)` (a value as written: a number, a date, a category's name) to the drawing, `ax.fromX(px)`, `ax.fromY(py)` back; `ax.box` as `[left, top, right, bottom]`; `ax.xRange`, `ax.yRange`, `ax.xType`, `ax.yType`; `ax.xTicks`, `ax.yTicks` as `{ value, text, at }`. `f.curve(fn, ax)` draws on it |
| with subplots or a second axis | the first plot's axes as above, and every plot's by its Plotly name: `ax.xy`, `ax.x2y2`, `ax.xy2` (the second y axis over the first plot); all of them in `ax.subplots`. From `f.chart`, also by the scales' ids (`ax.xy1`) |
| `scatterpolar`, `barpolar`, Chart.js `radar` and `polarArea` | `{ angle(theta), radius(r), point(theta, r), cx, cy, r, box }`: `point` gives `[x, y]` in the drawing |
| `pie` | `{ cx, cy, r, box, slices }` (each slice's `label`, `value`, `start`, `end`) |
| `sankey`, `treemap` | `{ box, nodes, links }`; `{ box, cells }`: each with its place and size |
| `sunburst`, `indicator`, `table` | `{ box }`, with `cx`, `cy`, `r` for a sunburst or a dial, and a table's `columns`, `rows`, `rowHeight`, `top` |

**Where the look is the format's, not the library's.**
- A y axis's title sits level above its axis, not turned along it. Tick labels stay level too: names too long for their slots wrap onto lines, else sit on two rows, cut to fit; `tickangle` asks for that room and turns nothing. A value axis ends on round values. Fonts, backgrounds and grid colours are the theme's.
- Strings on an axis are categories even when they look like numbers (`'2021'`, `'2022'`); write numbers for a number axis.
- A pie from `f.plot` is in Plotly's order (largest first, anticlockwise from twelve o'clock) unless `sort: false` or `direction: 'clockwise'`; from `f.chart`, in Chart.js's (as written, clockwise), with each share in the legend.
- A legend shows for two or more named series unless `showlegend` (or `plugins.legend.display`) says otherwise. A Chart.js title shows when it has `text`, unless `display: false`. A radar's scale starts at zero unless `min` says otherwise.
- There is no zooming, panning, range slider or clicking a legend: a chart that should change takes a control (`f.slider`, `f.choice`) and draws again.

## 3D

3D mimics **Three.js** (`f.three` gives a `THREE` with the classes you would write; its text is **three-spritetext**'s `SpriteText`) and **Plotly.js**'s 3D traces (`scatter3d`, `surface`, `mesh3d`, `cone`, through `f.plot`). A scene is drawn by the app's own renderer (a depth buffer, lit surfaces, antialiased edges) as one shape among the figure's 2D shapes. The app draws it; a browser opening the file leaves the scene's place empty.

```js example
figure({ width: 640, height: 400 }, f => {
  // Three.js: a scene and a camera sized to the drawing, and THREE's classes.
  const { THREE, scene, camera } = f.three({ fov: 45, position: [4, 3, 5], lookAt: [0, 0, 0] });
  const box = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: 'blue' }));
  scene.add(box, new THREE.AxesHelper(2), new THREE.GridHelper(4, 8));
  f.orbit(camera);                          // OrbitControls: a drag turns the scene
  const turn = f.slider('turn', { min: 0, max: 360, step: 1, value: 30 });
  return () => {
    box.rotation.y = turn.value * Math.PI / 180;
    f.render(scene, camera);                // the scene, as one shape of the drawing
    f.label3d(box.position, 'the box');     // a label at a point of the scene
  };
});
figure({ width: 640, height: 400 }, f => {
  // Plotly: 3D traces through f.plot, in boxed axes with ticks, turned by dragging.
  const x = [-2, -1, 0, 1, 2], y = x, z = y.map(b => x.map(a => a * a - b * b));
  f.plot([{ type: 'surface', x, y, z, colorscale: 'Viridis' }], { scene: { zaxis: { title: 'height' } } });
});
```

| Call | Does |
|---|---|
| `f.three({ fov, position, lookAt, near, far, orthographic, fit })` | gives `{ THREE, scene, camera }`: a `Scene`, and a `PerspectiveCamera` (45°, at `[4, 3, 5]`, looking at the origin, by default) whose aspect follows the drawing. `orthographic: true` (or a height in the scene's units) gives an `OrthographicCamera`. `fit: true` (or `{ margin }`) keeps the scene framed: see `f.fit` |
| `f.render(scene, camera, { x, y, width, height, background })` | draws the scene into the drawing (all of it by default) as one shape, in paint order with the 2D shapes around it. Call it in draw; a figure that calls it only in setup still turns under `f.orbit`. It takes `click`, `hover`, `drag` and `wheel` as any shape does |
| `f.orbit(camera, { target, zoom, autoRotate, minDistance, maxDistance, minPolarAngle, maxPolarAngle, rotateSpeed, zoomSpeed })` | Three.js's `OrbitControls`: a drag turns the camera about `target`. Gives the controls (`target`, `autoRotate`, `getDistance()`, `getPolarAngle()`, `getAzimuthalAngle()`, `reset()`, `addEventListener('change', …)`) |
| `f.project(point, camera)` | `{ x, y, visible }`: where a point of the scene is in the drawing, for pinning 2D shapes, callouts and drag handles to it |
| `f.unproject(x, y, camera, plane)` | the point of the scene under a point of the drawing, on a plane (`'xy'`, `'xz'`, `'yz'`, a `THREE.Plane` or `{ normal, point }`; by default the plane through the orbit's target facing the camera): for dragging a point in space |
| `f.fit(camera, scene, { margin })` | moves the camera, looking the way it looks, so the scene (or one object, a `THREE.Box3`, a list of points) fills the view less `margin` of it on each side (0.1). It is Three.js's usual framing, `new THREE.Box3().setFromObject(object)` then the distance from the camera's `fov`, which also runs here as written |
| `f.label3d(point, text, { occlude, plate, dx, dy, camera, … })` | a label at a point of the scene: plain text (`f.text`'s style keys), or the format's inline HTML (`f.label`'s) when it has a tag or `$math$`. It belongs to the scene (below). Nothing is drawn when the point is out of view. Gives back what `f.project` does |
| `f.faceText(mesh, text, { face, size, color })` | a value on a mesh: text on a face of its box, moving and turning with it. `face` is `'front'` (the default: whichever face is turned most to the camera and can be seen) or one of `'+x'`, `'-x'`, `'+y'`, `'-y'`, `'+z'`, `'-z'`. Asked again for the same mesh, it changes its text. Gives the sprite |

- **Keep the data visible.** A 3D picture of data must still show its numbers: put each value on its mesh with `f.faceText`, and name the axes with `f.label3d`. A block of cubes hides the values behind its front, until the learner turns it; for an array of numbers, `f.tensor` ([Components in the drawing](#components-in-the-drawing)) shows every value at once and is the better picture unless the learner asked for 3D.
- **Labels belong to the scene.** `f.label3d` draws its label on a small backing of the card's colour, so it reads over any surface (`plate: false`: the words alone). Where geometry is in front of its point the label fades to a quarter (`occlude: 'hide'` hides it, `occlude: false` keeps it on top); a point inside a mesh, as its middle, isn't hidden by that mesh. Labels stay inside the drawing, slide off the values written on meshes, and never lie over each other: of two that would, the farther one moves up or down, or is left out.
- **Text in the scene.** `new THREE.SpriteText(text, textHeight, color)` is three-spritetext's sprite: add it to an object and it moves with it, facing the camera, hidden behind whatever is in front of it. It reads `text`, `textHeight` (in the scene's units; as shown it stays between 10 and 30), `color` (else ink or the background, whichever reads on its parent mesh), `backgroundColor` (`true`: a backing), `fontWeight`, and `material.depthTest = false` to stay on top. `f.faceText` is the short way to a value on a mesh: sized to fit its face as the camera sees it, and left out where the face is too thin to hold it. Text faces the camera (the app draws text level), so nothing is written along a slanted face.
- **Framing.** Frame a scene once it is built (`f.fit(camera, scene)`), or let the camera follow it: under `f.three({ fit: true })` every render frames what the scene holds as seen from where the camera first looks, easing to it, so a scene that shrinks or grows stays filled, and turning it with `f.orbit` keeps the camera's distance (zooming is then off). A scene that fills little of its viewport is named in the layout advice.
- **Zooming, and the page's scroll.** A scene never takes the page's scroll: by default a **pinch** (or a ⌘-wheel) zooms and a plain wheel scrolls the page. `f.orbit(camera, { zoom: 'wheel' })` gives the plain wheel to the scene, as OrbitControls has it (the page then doesn't scroll under the pointer there); `zoom: false` turns zooming off. A `wheel` handler of the page's own on `f.render` is an ordinary one.
- **Classes** (as Three.js's, the same constructors and properties): `Scene`, `Group`, `Object3D`, `Mesh`, `Line`, `LineSegments`, `LineLoop`, `Points`, `SpriteText`; `PerspectiveCamera`, `OrthographicCamera`; `BoxGeometry`, `SphereGeometry`, `CylinderGeometry`, `ConeGeometry`, `PlaneGeometry`, `CircleGeometry`, `RingGeometry`, `TorusGeometry`, `TetrahedronGeometry`, `OctahedronGeometry`, `IcosahedronGeometry`, `DodecahedronGeometry`, `TubeGeometry`, `ParametricGeometry` (`(u, v, target) => …`), `EdgesGeometry`, and `BufferGeometry` (`setAttribute('position' | 'normal' | 'color', new THREE.BufferAttribute(array, 3))`, `setIndex`, `setFromPoints`, `computeVertexNormals`; `Float32BufferAttribute` and its kin); `MeshStandardMaterial`, `MeshPhongMaterial`, `MeshLambertMaterial` (all lit the same way), `MeshBasicMaterial` (unlit), `MeshNormalMaterial`, `LineBasicMaterial`, `LineDashedMaterial`, `PointsMaterial`; `AmbientLight`, `DirectionalLight`, `HemisphereLight`; `ArrowHelper`, `AxesHelper`, `GridHelper`, `Box3Helper`; `Vector3`, `Vector2`, `Matrix4`, `Quaternion`, `Euler`, `Color`, `Box3`, `Sphere`, `Plane`, `MathUtils`; `Curve`, `CatmullRomCurve3`, `LineCurve3`, `QuadraticBezierCurve3`, `CubicBezierCurve3`; and the constants `FrontSide`, `BackSide`, `DoubleSide`.
- **Objects:** `position`, `rotation`, `scale`, `quaternion`, `visible`, `renderOrder`, `add`, `remove`, `lookAt`, `traverse`, as Three.js's.
- **Materials** read `color`, `opacity` with `transparent`, `wireframe`, `side`, `flatShading`, `vertexColors`, `linewidth` (lines; in the drawing's units), `dashSize` and `gapSize` (`LineDashedMaterial`; in the scene's units, as Three.js's), `size` and `sizeAttenuation` (`PointsMaterial`: with `sizeAttenuation: false` the size is in the drawing's units, else it shrinks with distance as Three.js's), `depthTest`, `depthWrite`. Anything else on a material is listed as ignored, not fatal.
- **Colours** are the palette's names, shades and scales, as everywhere (`'blue'`, `'blue-300'`, `'orange/50'`, what `f.scale` gives); a `#hex`, a number as `0xff0000` or a CSS name lands on the palette's nearest colour, as in charts.
- **Lights:** a scene with no light gets a soft light from the viewer's upper left that turns with the camera, so a box always shows three different faces. With your own lights, the total is scaled back when it would burn a surface out (Three.js's intensities have meant different things over its versions). `PointLight` and `SpotLight` are drawn as a `DirectionalLight` shining from their position, and say so.
- **Plotly's 3D traces** (`f.plot`): `scatter3d` (`mode` `markers`, `lines`, `text` or a sum of them; `marker.size`, `marker.color` as one colour or numbers through `colorscale`; `line.width`, `line.color`, `line.dash`), `surface` (`z` as a grid, `x`, `y`, `surfacecolor`, `colorscale`, `cmin`, `cmax`, `showscale`, `contours`), `mesh3d` (`x`, `y`, `z`, `i`, `j`, `k`, `intensity`, `color`, `vertexcolor`, `facecolor`, `flatshading`), `cone` (`x`, `y`, `z`, `u`, `v`, `w`, `sizeref`: a field of vectors); `layout.scene` with `xaxis` / `yaxis` / `zaxis` (`title`, `range`), `camera.eye`, `aspectmode`, `aspectratio`; `layout.title` and `showlegend`. z is up, as in Plotly. A plot gives back `{ scene, camera, orbit, project(x, y, z) }`, to draw on top of it. 2D and 3D traces don't share a plot.
- **Not there:** textures and maps (a `Sprite` with one, `CanvasTexture`), `TextGeometry`, `CSS2DObject`, shadows cast by objects, custom shaders, post-processing, loaders, skinned meshes, clipping planes, panning the camera; Plotly's `isosurface`, `volume` and `streamtube`. Reaching for one stops the figure with an error naming what the format has (`THREE.TextureLoader isn't in the format's 3D: … THREE has: …`).
- **Geometry is made once.** Build meshes in setup and move them in draw (`position`, `rotation`, the camera): turning sends the app sixteen numbers, not the mesh. A geometry made again on every draw is sent again on every draw.

## Checking

The browser runtime checks the file as written: tags, classes and attributes outside the tables above, embeds, an `aside` without its class, a checklist without an id, a download link that names no `pre`, references to missing ids, and scripts that touch the page (`document`, `window`, the DOM, browser timers or storage, the network, `eval`). While figures run, it also checks style keys, colours, fonts, markers and scale names outside the format, code marks it doesn't know, and any error a program throws. Each names what the format has: a method `f` lacks stops its figure with `f.heatmap isn't in the format; nearest: f.image, f.plot (visual_format topic "charts")` (the topic is one of `visual_format`'s), and a mistyped style key or colour is listed with its nearest (`"strokeWidht" isn't a style the format has; nearest: stroke-width`). The page shows them at the top, under "This page uses things the explainer format doesn't have", and a figure that throws shows its error in place. `<html data-explainer="ok">` (or `"problems"`) tells a check which it was.

The `check_explainer` tool runs the file checks (not the figure ones) for the explainer agent, which fixes anything it reports before the page is shown. It also checks the lesson's `components.js` by the scripts' rules, and lists wiki links that match no note. Where a script's text already shows what its figure would stop on or report, the file check says so too: a call to a method `f` doesn't have (`f.heatmap(`), a `fill` or `stroke` written as a string that isn't a colour (`fill: 'bleu'`; not in a script with charts, which take the libraries' colours), a `font-family` or a marker that isn't one, and `f.scale('…')` with a name that isn't a scale.

The figure checks need the page to run: `view_explainer` shows the page as Learn draws it for the learner (a picture of the part in view, the outline, every figure program with its controls or the error it stopped with, and what is outside the format), and `explainer_figure` works one figure through Learn's engine (steps, clicks, choices, sliders, drags, waiting). See [Learn: drawing explainers natively → Agents' view](learn-explainer-native.md#agents-view).

**Layout advice.** `html_preview`, `view_explainer` and `explainer_figure` also look at each figure's drawing as the app lays it out, with text measured as it is painted, and say what a learner would see wrong. Each line names the shape by its words or kind and its place, and says the fix. It is advice: nothing here stops a page from being shown.

| Advice | When |
|---|---|
| text past the drawing's edge | a text, formula or label reaches more than 2 units past an edge |
| text over text | two level texts overlap (by their capitals' height, so lines set close don't count) |
| text wider or taller than its box | a text centred in, or started inside, a rect (or a filled circle) reaches past it |
| a shape wholly outside the drawing | nothing of it shows |
| text in a turned group | the app draws it level |
| text under 10 pt as shown | its font size times the scale the drawing is shown at: a drawing wider than its column is scaled down, text and all |
| a colour too close to what is behind it | text under 3:1 against the box behind it or the card; a solid shape under 1.5:1 and near in hue (the theme's quiet colours, a scale's colours and marks over a neighbour of their own kind aside) |
| a mostly empty drawing | a still figure whose shapes cover under 35% of it, with the height (or, where it is shown scaled down, the width) that would fit them |
| a 3D scene that is mostly empty | its objects fill under a quarter of its viewport, and under half of it each way: `f.fit`, or a smaller viewport |
| rounded boxes that touch | three or more boxes the page placed, rounded, share an edge with a neighbour (cells that read as a blob): `rx: 0` or a gap, or the kit that draws the grid |
| a grid of boxes placed by hand | six or more boxes of one size, each with its text, in rows: `f.tensor`, `f.matrix`, `f.cells` or `f.table` draws it |
| a figure taller than the pane | it can't be seen whole |

A label that belongs to a 3D scene counts as it is painted: one hidden behind the scene's geometry isn't there to overlap anything.

**Film strips.** `html_preview` pictures more than the state a figure opens in. Without being asked, each figure's other states: every other option of a choice (four at most), a slider at its least, middle and greatest, a toggle the other way (six a figure, twelve a visual). With `frames: [0, 0.5, 1]`, what a still can't show: a figure with a play control at those fractions of its length, a figure with a stepper at its first six steps, and a 3D scene that turns from two more angles. The layout advice is given for every state pictured, each piece once, with the state it was seen in (`layout (with c1 = 1): …`), and a figure that stops with an error in another state is named. `set: { c0: 'sum(2)', c1: 1 }` pictures one state instead, by the controls' ids or labels.

## Keeping the runtime current

The app writes `explainer.js` into each lesson's `Content` folder: when it makes a lesson, when Learn opens a lesson, and when an explainer opens. It writes only when the copy there differs from the app's, so a page always runs the runtime the app was built with.

## Drawing it natively

How it's built (phases 1–3; see [Learn: drawing explainers natively](learn-explainer-native.md) for what is and isn't):

- **Parsing:** html5ever (already in the app) into the element tree, checked against the tables above.
- **Layout and text:** each element maps to gpui's own flex and grid layout, in the house style's sizes and the app's theme. Paragraphs are rich text with inline math, drawn by the `math` crate (a port of KaTeX); code by the app's syntax highlighting. Selecting, copying and finding text across the page is the largest new piece.
- **Figures:** each program runs in QuickJS (already in the app, for PDF scripts), with `f` provided by the app. A draw produces a list of shapes, which the app paints with gpui paths and its text, and hit-tests for the pointer. What gpui can't paint (a gradient, a hatch, a clip, a shadow, a picture) it rasterizes with tiny-skia into a picture kept by content; a 3D scene it rasterizes with its own renderer (the `scene3d` crate: no GPU surface, so a scene looks the same on screen and in an agent's preview). Controls, code panels and the text components are the `ui` crate's components. The components in the drawing (`graph`, `callout`, `chips`, `axes`) are written once, in JavaScript on the shapes, so the browser and the app share them.
- **App components:** `<quiz-link>` is a gpui component that starts the quiz (in the app's browser it already opens Learn on the skill's quiz, as a wiki link already opens its note), `<term-link>` shows the term's definition from `Terminology.md`, and checklists and stopwatches keep their state with the app's (its support folder, by the explainer's vault path; never in the vault).

## Not in the format

- **Quizzes inside an explainer.** A quiz is a test atom, taken once in Learn with the learner's thoughts recorded ([Learn applet](learn.md)); `<quiz-link>` opens it. Self-checks in an explainer are questions with their answers folded in `details`.
- **A term's definition in a browser.** A page opened from disk can't read `Terminology.md`, so in a browser `<term-link>` links to the note; Learn shows the definition.
- **Math in a browser without the network.** The runtime loads KaTeX from its CDN, as the house template did. Learn's view doesn't need it.
