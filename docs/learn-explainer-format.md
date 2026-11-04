# Learn: the explainer format

Status: version 3 (October 30, 2026). A browser draws it through `explainer.js`; Learn draws it natively ([Learn: drawing explainers natively](learn-explainer-native.md)): text and layout, interactive figures, the components (checklists and stopwatches kept with the app's state, copy and download, term definitions on hover) and text selection.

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

Every part copies an API agents already know (AGENTS.md → Tools for agents), so code written for that API works here as written. Where it differs, the section says so.

| Part | Mimics | Write it as |
|---|---|---|
| Text and layout | **HTML** (a strict subset) | `p`, `ul`, `table`, `figure`, `details`, `pre > code`… with the format's few classes |
| Math | **LaTeX** in `$…$` and `$$…$$`, as **KaTeX** renders it | `$\frac{a}{b}$` |
| Figure shapes | **SVG**: the same element names, coordinates and attribute names | `f.rect(x, y, w, h, { fill, stroke, 'stroke-width' })` for `<rect>` |
| Inline `<svg>` (chat visuals) | **SVG 1.1** static shapes, translated into a figure | `<svg viewBox="0 0 400 200">…</svg>` |
| Charts | **Plotly.js** (`f.plot(data, layout)`, as `Plotly.newPlot(el, data, layout)`) and **Chart.js** (`f.chart(config)`, as `new Chart(ctx, config)`) | the library's own traces, layout and config |
| Diagrams | **Mermaid**, embedded as Mermaid's own HTML pages do | `<pre class="mermaid">graph LR; A-->B</pre>` |
| Graphs of values and operations (`f.graph`) | node and edge lists as **vis-network** and **d3** write them | edges `{ from, to }`, `{ source, target }` or `[from, to, style]` |
| Controls | **HTML inputs** (`f.slider` takes a range input's `min`, `max`, `step`, `value`) | `f.slider('rate', { min: 0, max: 1, step: 0.1, value: 0.3 })` |
| Figure programs | a **render function**: setup once, then draw again after every change (as React re-renders) | `figure(o, f => { const s = f.slider(…); return () => { … }; })` |

## Text and layout

| Element | Use | Classes and attributes |
|---|---|---|
| `header` | the title block: `p.kicker`, `h1`, `p.byline` | |
| `section` | one numbered part, starting with its `h2` | `id` |
| `h2`, `h3`, `h4` | section title (numbered by the runtime), subheading, a card's or box's heading | `h3`: `id` |
| `p` | a paragraph | `kicker`, `byline` (in the header), `note` (small, muted), `legend` (a colour key: coloured `b`s in a row) |
| `ul`, `ol`, `li` | lists | `ul.checklist` (below) |
| `div.columns` | side-by-side columns, one per child, stacked on narrow panes | `data-widths="2 1"` (relative widths), `id` |
| `div.card` | a boxed block: in columns, or alone (a set-up box, an exercise) | `id` |
| `aside` | a definition, a remark (a trap, an aside) or a checkpoint, with an `h4` heading (a checkpoint has none) | `definition`, `remark` or `checkpoint` (required), `id` |
| `figure` | a figure: a program, a table or a code listing, then an optional `figcaption` | `small` (text width), `id` |
| `table` and its parts | a table (`thead`, `tbody`, `tr`, `th`, `td`), scrolling sideways if wide | `numbers` (right-aligned columns after the first); `tr.current` (highlighted); cells: `colspan`, `rowspan`, a colour class |
| `pre > code` | a code listing, with a Copy button | `language-python` and so on; `pre.output` for a program's output (no Copy); `pre.mermaid` for a diagram (below); `pre`: `id` |
| `details > summary` | folded content, such as an answer | `open`, `id` |
| `img` | a picture from the vault | `src`, `alt`, `width` |
| `hr` | a break | |
| inline | `a`, `b`, `strong`, `i`, `em`, `code`, `span`, `sub`, `sup`, `br`, `kbd`, `s`, `u` | colour classes on `b`, `strong`, `i`, `em`, `code`, `span` |

- **Colour classes:** `blue`, `green`, `red`, `cyan`, `pink`, `violet`, `muted`. They're the theme's colours, and figures use the same names, so prose and figures agree ("<b class="blue">local derivative</b>" is the blue arrow in the figure). Coloured spans inside `pre` colour code or output (`<span class="green">ok</span>`).
- **Nothing else:** no `style` attributes, `<style>` elements, other classes or other tags. The look is the format's.
- **Math:** LaTeX in `$…$` inline and `$$…$$` on its own line, as in the app's Markdown. `\$` is a literal dollar. `\textcolor{blue}{…}` (and `\color`) take the palette's colour names, so an equation's parts can match the figures'. Math isn't read inside `code`, `pre` or scripts.
- **Numbering and references:** sections with an `h2` and figures with a `figcaption` are numbered by the runtime. Write "Figure N." or a section's number nowhere. An empty link to an `id` on the page shows its name: `<a href="#procedure"></a>` reads "Section 2", and `<a href="#fig-slope"></a>` reads "Figure 6". Inserting a section no longer breaks references. A figure without a caption isn't numbered.
- **Wiki links:** `[[Note]]`, `[[Note|shown text]]` and `[[Note#Heading]]` in the text (and in readouts and panels) link to the vault's notes, as they do in Markdown notes. In the app they open the note as a note's link does, resolved from the explainer's place in the vault; in another browser they open Obsidian. Not inside `code` or `pre`. Embeds (`![[…]]`) aren't in the format: show a picture with `img`. `check_explainer` lists links that match no note.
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
| `<term-link term="upstream gradient">upstream gradient</term-link>` | a term from the lesson's `Terminology.md` (dotted underline; a link to the note in a browser, its definition in the app) |
| `<quiz-link>text</quiz-link>` | the skill's quiz: a card that opens the quiz in Learn (`skill="…"` names another skill; by default it's the skill the file is named for) |

## Figures

A figure's program is a `<script>` inside the `<figure>` that calls `figure` once:

```html
<figure id="fig-slope">
<script>
figure({ width: 760, height: 300, controls: 'above' }, f => {
  // Setup runs once: controls and state.
  const curve = f.choice(['tanh', 'exp']);
  const input = f.slider('input', { min: -2.5, max: 2.5, step: 0.01, value: 0.8 });
  // The returned function draws; it runs again after every change.
  return () => {
    const fn = curve.value === 'tanh' ? Math.tanh : Math.exp;
    const ax = f.axes({ x: [-2.5, 2.5], y: [-1.3, 1.3], lines: 'zero' });
    f.curve(fn, ax);
    f.circle(ax.x(input.value), ax.y(fn(input.value)), 7, { fill: 'blue', drag: px => { input.value = ax.fromX(px); } });
    f.readout(`slope = ${f.num(1 - fn(input.value) ** 2)}`);
  };
});
</script>
<figcaption>What the figure shows and what to notice.</figcaption>
</figure>
```

- **Setup, then draw.** `figure(options, setup)`: setup runs once, when the page is ready. It makes controls and parts, keeps state in its own variables, and returns a draw function. Draw clears the drawing and draws it again after any change: a control moved, a button pressed, a timer fired, a shape dragged, a checklist ticked. A static figure draws in setup and returns nothing.
- **Options:** `width` and `height` (the drawing's coordinates; it's shown at that size, smaller on a narrow pane) and `controls: 'above'` (by default, below). `f.size(width, height)` sets the size from setup. A figure that draws nothing (code and a stepper only) has no drawing.
- **The order of a figure's parts:** controls (if above), parts placed before (code panels, panels, legends, in the order made), the drawing, controls, the readout, parts placed after (`{ place: 'after' }`), the caption.
- **Only through `f`.** A program may use plain JavaScript and `Math`, and nothing of the page: no `document`, `window`, DOM, storage or network. Timers are `f.after`, `f.every` and `f.play`, not `setTimeout`.
- **One page script** at the top level holds what the page's figures share: data, HTML helpers for its colours, a function turning a step into a `f.graph` spec, and any component of the page's own. A component other pages of the lesson would use goes in `components.js` instead. Figure programs call these functions only inside setup or draw, since figures run once the whole page has loaded.

### Shapes

Shapes mirror SVG: the same names, coordinates (y grows downwards, text `y` is its baseline) and attribute names. Each takes a style object last.

| Call | Default style |
|---|---|
| `f.line(x1, y1, x2, y2, s)` | `stroke: 'faint'`, width 2 |
| `f.arrow(x1, y1, x2, y2, s)` | a line with a head at its end, coloured like the line; `head` sets its length |
| `f.bentArrow(x1, y1, cx, cy, x2, y2, s)` | an arrow curving through the control point `(cx, cy)` |
| `f.polyArrow(points, s)` | an arrow along `[[x, y], …]`, with its head on the last segment |
| `f.rect(x, y, w, h, s)` | the house box: `fill: 'raised'` (a step lighter than the figure's card), `stroke: 'edge'`, width 1.5, `rx: 8` |
| `f.circle(cx, cy, r, s)`, `f.ellipse(cx, cy, rx, ry, s)` | `fill: 'raised'`, `stroke: 'edge'`, width 1.5 |
| `f.path(d, s)` | SVG path data; `fill: 'none'`, `stroke: 'faint'`, width 2 |
| `f.polyline(points, s)`, `f.polygon(points, s)` | points as `[[x, y], …]` |
| `f.text(x, y, content, s)` | `fill: 'ink'`, size 14, monospace. `content` is a string, or spans: `['plain', ['coloured', { fill: 'green', 'font-weight': 700 }], …]` |
| `f.math(x, y, tex, s)` | TeX at `(x, y)` (its baseline), in the page's math font; `font-size`, `fill`, `text-anchor` |
| `f.group({ translate: [x, y], scale, rotate, opacity }, () => { … })` | shapes drawn inside are moved together |

- **Style keys** (SVG's names; camelCase works too): `fill`, `stroke`, `stroke-width`, `stroke-dasharray`, `stroke-linecap`, `stroke-linejoin`, `opacity`, `fill-opacity`, `stroke-opacity`, `rx`, `font-size`, `font-weight`, `font-style`, `font-family` (`mono`, `sans` or `serif`), `text-anchor`, `head` (arrows), `cursor`, and `drag`.
- **Colours** are the palette's names only: `ink`, `muted`, `faint`, `edge`, `line`, `bg`, `card`, `raised`, the six hues `blue`, `green`, `red`, `cyan`, `pink`, `violet`, and each hue's `-soft` (a 16% tint), or `none`. Never hex values: the theme decides the colours.
- **Drawing order:** shapes paint in the order they're drawn, as in SVG, and a stroke straddles its edge, so a filled shape drawn later covers the outer half of an earlier one's outline where they touch. Draw a highlight outline (a thicker or coloured border on one cell of a grid, one box of a row) after the shapes around it, in a second pass, or its covered sides look thinner. `html_preview` and the figure reports name any outline covered this way.
- **Dragging:** `drag: (x, y) => { … }` on a shape makes it a handle. The function gets the pointer in the drawing's coordinates while the shape is dragged, and the figure redraws after each call.

### Components in the drawing

**`f.graph(spec)`** draws values, operations and labels joined by arrows: expression graphs, data flow, call graphs, pipelines. It gives back `{ nodes, bounds }`: each node's `x`, `y`, `w`, `h`, `top`, `bottom`, `left`, `right` (and `r`), and the box around them all.

```js
f.graph({
  nodes: [
    { id: 'a', x: 70, y: 140, label: 'a = 0.5', sub: 'grad 1.2', stroke: 'green', width: 3 },  // a value box
    { id: 'mul', op: '×', x: 200, y: 140 },                                                     // an operation circle
    { id: 'rest', text: '… → L', x: 330, y: 140 },                                              // a bare label
  ],
  edges: [['a', 'mul', { stroke: 'blue', label: '2', labelAt: [0, -10] }], ['mul', 'rest', { 'stroke-dasharray': '5 4' }]],
  callout: { at: 'mul', title: 'local × upstream = grad', lines: ['a.grad = 2 × 0.6 = 1.2'] },
});
```

- **Value nodes:** `label` (bold), an optional second line `sub`, and further lines `more: [...]` (muted, smaller), as strings or spans, centred in the box; sized `w` × `h` (124 × 60, 22 taller per `more` line, or 40 high with no `sub`), `align: 'left'` for left-aligned lines, `labelStyle`, `subStyle`, `moreStyle`, `lineHeight`, and `stroke`, `width`, `fill` and `dash` (a dash pattern, `'6 4'`) for the box.
- **Operation nodes:** `op` (the symbol), `r` (24), `size` (the symbol's font size), `stroke`, `width`, `fill`, `dash`.
- **Text nodes:** `text`, `textStyle`.
- **On any node:** `above` and `below` (a blue bold note above or below it; `aboveStyle`, `belowStyle`), `mark` (a symbol in its corner, such as `'✓'`; `markColor`; beside the badge when there is one), `badge` (a number in a filled circle on its corner; `badgeColor`).
- **Edges:** `[from, to, style]`. They're clipped to the nodes' outlines and end in an arrowhead. Style keys as for a line, plus `bend` (curves the edge to its left by that much; negative to the right), `elbow` (a right angle: `'hv'` across then down, `'vh'` down then across), `via` (`[[x, y], …]`: through these points, for any route), `label`, `labelAt` (`[dx, dy]` from the edge's middle), `labelStyle`, and `fromOffset`/`toOffset` (`[dx, dy]` from a box's centre, where two edges would otherwise meet).
- **Layout:** nodes have `x` and `y` (their centre) or `left` and `top` (their corner); or `row: { x, y, gap }` lays them left to right in order, and `grid: { x, y, columns, gap, gapY }` in rows of `columns`, in cells the size of the largest node (a table of boxes). `chain: true` (or a style) joins each node to the next.
- **The callout:** `callout: { at, title, lines, place }` puts a callout at the top of the drawing (`place: 'bottom'` for the bottom) with a dashed leader to the node.

| Call | Draws |
|---|---|
| `f.callout(x, y, { title, lines, place, stroke, size })` | a box of text lines sized to fit, with a dashed leader to `(x, y)`. `place`: `'above'` the point (the default), `'below'`, or at the drawing's `'top'` or `'bottom'` |
| `f.chips(x, y, items, { current, height, gap, size, empty })` | a row of small labelled boxes: an array, a stack, an order. Items are strings or `{ text, color, stroke, fill, bold }`; `current` outlines one (an index) or several (a list). Gives the row's right end. |
| `f.axes({ x: [x0, x1], y: [y0, y1], box: [left, top, right, bottom], lines, xTicks, yTicks, xLabel, yLabel })` | maps data to the drawing: `ax.x(v)`, `ax.y(v)`, and back with `ax.fromX(px)`, `ax.fromY(py)`. Draws axis lines (`lines: 'frame'`, the default, `'zero'` through the origin, or `false`) and any ticks and labels |
| `f.curve(fn, ax, s, samples)` | `y = fn(x)` across the axes, broken where it leaves them; violet, width 2.5, by default |

### Charts

Charts take what you would write for Plotly or Chart.js, inside a figure's program, and draw it in the format's look (axes, round ticks, a grid, a legend for two or more named series). Both give back the axes (`ax.x(v)`, `ax.y(v)`, as `f.axes` does), so a figure can draw on top of its chart: a marker, a callout, a dragged point.

```js
figure({ width: 640, height: 280 }, f => {
  // Plotly: f.plot(data, layout), as Plotly.newPlot(el, data, layout).
  f.plot([
    { x: [1, 2, 3, 4], y: [2.3, 1.1, 0.7, 0.5], type: 'scatter', mode: 'lines+markers', name: 'train' },
    { x: [1, 2, 3, 4], y: [2.4, 1.4, 1.0, 0.9], name: 'validation', line: { dash: 'dash' } },
  ], { xaxis: { title: { text: 'epoch' } }, yaxis: { title: 'loss' } });
});
figure({ width: 640, height: 280 }, f => {
  // Chart.js: f.chart(config), as new Chart(ctx, config).
  f.chart({ type: 'bar', data: { labels: ['Mon', 'Tue', 'Wed'], datasets: [{ label: 'Runs', data: [3, 5, 2] }] },
            options: { scales: { y: { beginAtZero: true, title: { display: true, text: 'km' } } } } });
});
```

- **Plotly (`f.plot`):** traces of `type` `scatter` (`mode` `lines`, `markers` or `lines+markers`; `fill: 'tozeroy'` for an area), `bar` and `pie` (`labels`, `values`, `hole`); `x` as numbers, or strings for categories; `name`, `showlegend`, `line.color`, `line.dash` (`dash`, `dot`, `dashdot`, …), `line.width`, `marker.color`, `marker.size`. Layout: `title`, `xaxis`/`yaxis` with `title`, `range` and `tickvals`, `yaxis.showgrid`, `barmode: 'stack'` (else bars are grouped) and `showlegend`.
- **Chart.js (`f.chart`):** `type` `line`, `bar`, `scatter` (points as `{ x, y }`), `pie` and `doughnut`; `data.labels`; datasets with `label`, `data`, `type` (a line over bars), `borderColor`, `backgroundColor`, `borderDash`, `borderWidth`, `pointRadius` and `fill`. Options: `scales.x`/`scales.y` with `title`, `min`, `max`, `beginAtZero`, `stacked` and `grid.display`; `plugins.title` and `plugins.legend.display`; `cutout` for a doughnut.
- **Colours** may be written as the libraries take them (palette names, `#hex`, `rgb()`, `hsl()` or CSS names): each is drawn as the palette's nearest hue, since the theme decides the colours. Series without one take blue, violet, green, red, cyan and pink in turn.
- **Not drawn:** other trace and chart types (heat maps, 3D, radar, …) and horizontal bars stop the figure with an error naming what is; draw them from shapes instead (a heat map is rectangles). Hover tooltips aren't drawn: label what matters, or add a slider or stepper and a readout.

### Diagrams

`<pre class="mermaid">` holds a **Mermaid** definition (flowcharts, sequence, state, class and ER diagrams, Gantt charts, …), exactly as Mermaid's own pages embed one. It's drawn in the page's colours; on its own or as a figure's content, with a caption.

```html
<figure id="fig-flow">
<pre class="mermaid">
flowchart LR
  x[input] --> h[hidden layer] --> y[output]
</pre>
<figcaption>Data flows left to right.</figcaption>
</figure>
```

- Write the definition as for Mermaid; themes and `%%{init}%%` colours are the page's, not the definition's.
- In the app it's drawn by Merman (a Rust port of Mermaid 12.1), in a browser by Mermaid from its CDN. A definition it can't draw shows its source and why.
- For a diagram that moves or that the learner works with, draw a figure (`f.graph`) instead.

### Inline SVG (chat visuals)

In a chat visual (`html_render`), an `<svg>` is accepted as **SVG 1.1** writes it, and becomes a figure program drawing the same shapes; inside a `<figure>` it keeps its caption. Explainer files write the figure program themselves.

- **Drawn:** `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path`, `text` (with its `tspan`s joined), `g` with `translate`, `scale`, `rotate` and `opacity`; presentation attributes and `style="…"`, inherited from `g` as in SVG; `viewBox` (scaled to `width`); `marker-end` on a `line` or `polyline` as an arrowhead.
- **Colours** are written for a white page and land in the theme: black and dark text is ink, greys are the palette's greys, white and pale fills are raised boxes or a hue's soft tint, strong colours the nearest hue.
- **Not drawn** (and named by `html_preview`): `defs`, gradients, filters, `image`, `use`, `foreignObject`, `<style>` inside the svg, and arrowheads on a `path`.

### Controls

| Call | Gives |
|---|---|
| `f.button(label, onClick)` | `{ label, disabled, on }`, all settable |
| `f.slider(label, { min, max, step, value })` | `{ value }` |
| `f.choice(options, { value, label })` | buttons for one of `options` (strings, or `[value, label]`), after an optional label ("Show:"); `{ value }` |
| `f.toggle(label, on)` | a checkbox; `{ value }` |
| `f.input(label, { value, placeholder })` | a one-line text field; `{ value }`, redrawn as it's typed in |
| `f.stepper(count, { value, label })` | Back and Next with "Step 2 of 7"; `{ value }` from 0, and `{ count }`, settable (a choice that changes how many steps there are) |
| `f.play(label, { duration, loop })` | Play/Pause (then Replay); `{ value }` is the seconds played, redrawn every frame while playing |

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

```js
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

Anything a 2D picture, a control and some arithmetic can show, a page can draw. These it can't:
- **3D** (no WebGL), and **pixel images computed in the page** (a picture is an `img`; a heat map is rectangles, fine up to a few thousand);
- **sound and video**;
- **running real code** (Python, a shell): a page can show code and step through what it does, not execute it;
- **its own CSS**: layout is the format's (columns, cards, figures), so a page can't restyle text or invent a layout;
- **other pages inside it** (iframes) or anything from the network.

## Checking

The browser runtime checks the file as written: tags, classes and attributes outside the tables above, embeds, an `aside` without its class, a checklist without an id, a download link that names no `pre`, references to missing ids, and scripts that touch the page (`document`, `window`, the DOM, browser timers or storage, the network, `eval`). While figures run, it also checks style keys and colours outside the format, code marks it doesn't know, and any error a program throws. The page shows them at the top, under "This page uses things the explainer format doesn't have", and a figure that throws shows its error in place. `<html data-explainer="ok">` (or `"problems"`) tells a check which it was.

The `check_explainer` tool runs the file checks (not the figure ones) for the explainer agent, which fixes anything it reports before the page is shown. It also checks the lesson's `components.js` by the scripts' rules, and lists wiki links that match no note.

The figure checks need the page to run: `view_explainer` shows the page as Learn draws it for the learner (a picture of the part in view, the outline, every figure program with its controls or the error it stopped with, and what is outside the format), and `explainer_figure` works one figure through Learn's engine (steps, clicks, choices, sliders, drags, waiting). See [Learn: drawing explainers natively → Agents' view](learn-explainer-native.md#agents-view).

## Keeping the runtime current

The app writes `explainer.js` into each lesson's `Content` folder: when it makes a lesson, when Learn opens a lesson, and when an explainer opens. It writes only when the copy there differs from the app's, so a page always runs the runtime the app was built with.

## Drawing it natively

How it's built (phases 1–3; see [Learn: drawing explainers natively](learn-explainer-native.md) for what is and isn't):

- **Parsing:** html5ever (already in the app) into the element tree, checked against the tables above.
- **Layout and text:** each element maps to gpui's own flex and grid layout, in the house style's sizes and the app's theme. Paragraphs are rich text with inline math, drawn by the `math` crate (a port of KaTeX); code by the app's syntax highlighting. Selecting, copying and finding text across the page is the largest new piece.
- **Figures:** each program runs in QuickJS (already in the app, for PDF scripts), with `f` provided by the app. A draw produces a list of shapes, which the app paints with gpui paths and its text (or through resvg, which already draws Mermaid diagrams), and hit-tests for dragging. Controls, code panels and the text components are the `ui` crate's components. The components in the drawing (`graph`, `callout`, `chips`, `axes`) are written once, in JavaScript on the shapes, so the browser and the app share them.
- **App components:** `<quiz-link>` is a gpui component that starts the quiz (in the app's browser it already opens Learn on the skill's quiz, as a wiki link already opens its note), `<term-link>` shows the term's definition from `Terminology.md`, and checklists and stopwatches keep their state with the app's (its support folder, by the explainer's vault path; never in the vault).

## Not in the format

- **Quizzes inside an explainer.** A quiz is a test atom, taken once in Learn with the learner's thoughts recorded ([Learn applet](learn.md)); `<quiz-link>` opens it. Self-checks in an explainer are questions with their answers folded in `details`.
- **A term's definition in a browser.** A page opened from disk can't read `Terminology.md`, so in a browser `<term-link>` links to the note; Learn shows the definition.
- **Math in a browser without the network.** The runtime loads KaTeX from its CDN, as the house template did. Learn's view doesn't need it.
