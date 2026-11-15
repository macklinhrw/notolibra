# Learn: the visual reference's core and cookbook

Status: written November 9, 2026, with phase 4 of [the visual library](learn-visuals.md) ("For the agent"); changed the same day after the tutor's first real use of it ([From the first real use](learn-visuals.md#from-the-first-real-use-november-9-2026): the picker's row for arrays, a kit before boxes by hand, what to reject in a preview, two cookbook entries). This document and [the explainer format's reference](learn-explainer-format.md) are what the `visual_format` tool reads to agents: `native/crates/learn/src/explainer/reference.rs` cuts the answers from the two by their headings, so the documents and the tool can't drift.

- `visual_format` with no topic answers with **the core**: the sections of [Core](#core) below, with the format's table ["What each part mimics"](learn-explainer-format.md#what-each-part-mimics) after "Colours".
- `visual_format { topic }` answers with one topic whole. Nine topics are sections of the format's reference; the tenth, `examples`, is [Examples](#examples) below.
- A code block tagged ```` ```html example ```` or ```` ```js example ```` is a whole visual. Every one is drawn by the app's Learn check (`reference`, [native/README.md](../native/README.md)) and by `scripts/learn/explainer_reference.test.mjs`, which ask for no problem and no layout advice. A block tagged `fragment` isn't a whole figure and isn't drawn. `cargo test -p learn` fails on a block with neither tag. The tags are taken off what an agent reads.
- The explainer writer's prompt carries the core too (`scripts/learn/build_prompts.py`).

Written for an agent about to write a visual: exact names, defaults, one example per idea. How the library came to be is in [learn-visuals.md](learn-visuals.md).

## Core

### A visual

A visual is a small page in the explainer format: text and layout in a strict subset of **HTML**, and figures, each a `<figure>` holding one program that draws. The app draws it natively, in its theme: no browser, so no `<style>`, `style` attributes or scripts that touch a page. Every part mimics a library you already write (the table below): write it as for that library, and read its topic for where the format differs.

- **In a chat reply** (`html_preview`, then `html_render`): give the content alone, such as a paragraph, a figure with its caption, a table. No `<header>`; sections are optional. One idea, a few hundred points high.
- **In an explainer file:** the same content inside the page's skeleton, which the explainer writer's instructions give.

### A figure program

```html example
<figure>
<script>
figure({ width: 640, height: 280 }, f => {
  // Setup runs once: controls and state.
  const rate = f.slider('learning rate', { min: 0.05, max: 1.05, step: 0.05, value: 0.3 });
  // The returned function draws; it runs again after every change.
  return () => {
    const ax = f.axes({ x: [-3, 3], y: [0, 9], lines: 'zero', xLabel: 'w', yLabel: 'loss' });
    f.curve(w => w * w, ax, { stroke: 'faint' });
    let w = -2.6;
    const path = [[ax.x(w), ax.y(w * w)]];
    for (let i = 0; i < 12 && Math.abs(w) <= 3; i++) { w -= rate.value * 2 * w; if (Math.abs(w) <= 3) path.push([ax.x(w), ax.y(w * w)]); }
    f.polyline(path, { stroke: 'orange' });
    path.forEach(([x, y]) => f.circle(x, y, 4, { fill: 'orange', stroke: 'none' }));
    f.readout(Math.abs(w) > 3 ? `At rate ${f.num(rate.value)} each step overshoots further: it climbs out.` : `At rate ${f.num(rate.value)}, twelve steps end at w = ${f.num(w)}.`);
  };
});
</script>
<figcaption>Gradient descent on $w^2$: a small rate creeps, a rate past 1 climbs out.</figcaption>
</figure>
```

- **`figure(options, setup)`**, once per `<figure>`. Options: `width` and `height` (the drawing's coordinates), `controls: 'above'`, `transition` (seconds: keyed shapes move between draws).
- **Setup, then draw.** Setup runs once: it makes controls, keeps state in its own variables and returns the draw function. Draw runs again, from a clear drawing, after every change: a control, a drag, a timer, a tween's frame. A still figure draws in setup and returns nothing.
- **Controls**, each read as `.value` in draw: `f.slider(label, { min, max, step, value })`, `f.choice(['a', 'b'], { label })`, `f.toggle(label, on)`, `f.stepper(count)`, `f.button(label, onClick)`, `f.play(label, { timeline, scrub: true })` (topic `motion`). `f.readout(html)` sets the line under the drawing.
- **Size.** A drawing is shown at its `width` where the column allows, else scaled down with its text. A chat reply gives a drawing 634 points: write `width: 640` there, and text at `font-size: 12` or more.
- **Coordinates are SVG's:** y grows downwards, a text's `y` is its baseline, and shapes paint in the order drawn.
- **Only through `f`:** plain JavaScript and `Math`. No `document`, `window`, `setTimeout` (`f.after` and `f.every` are the timers) or network.

### Colours

Colours are the theme's palette by name, never hex: the theme decides them, light or dark.

- **Neutrals:** `ink` (text), `muted`, `faint`, `edge` (outlines), `line` (rules), `bg`, `card`, `raised` (the house box).
- **Hues:** `blue`, `green`, `red`, `cyan`, `pink`, `violet`, `orange`, `yellow`. **Tailwind**'s shades `blue-50` … `blue-950` (`blue` is `blue-400`) and opacity `blue/40`. `blue-soft` is the tint for a box's fill under a `blue` outline.
- **Scales and paints** (topic `colour`): `f.scale('Viridis', [lo, hi])` gives `v => colour`; `f.linearGradient`, `f.radialGradient` and `f.hatch` give a paint for `fill` or `stroke`.
- **In text:** `<b class="blue">`, and `\textcolor{blue}{…}` in math. Give a quantity one colour in the prose, the math and the figure.
- Charts and Three.js materials also take the libraries' own colours (`#hex`, CSS names), which land on the palette's nearest hue.
- No glows: no blur, no coloured shadows. `shadow: true` is the one dark depth shadow.

### Which picture for which idea

| The idea is | Show | With (topic) |
|---|---|---|
| a relation the learner can vary | a handle to drag or a slider, and a readout that follows | `drag:` on a shape, `f.slider`, `f.readout` (`interaction`, `page`) |
| a process, an algorithm's steps | a stepper over keyed shapes; a timeline with a scrub track | `f.stepper`, `key`, `transition`; `f.timeline`, `f.play` (`motion`) |
| a quantity over a plane | a heat map, level lines, a surface | `f.plot` `heatmap`, `contour`, `surface`; `f.image`; `f.contour` (`charts`, `shapes`, `kits`, `3d`) |
| structure: parts and what joins them | a graph laid out for you, a tree, a state machine | `f.graph`, `f.tree`, `f.stateMachine`; Mermaid for a still one (`kits`, `page`) |
| space: geometry, vectors, surfaces | a 3D scene the learner turns | `f.three`, `f.orbit`; Plotly's 3D traces (`3d`) |
| a distribution | a histogram, a box or violin plot | `f.plot` `histogram`, `box`, `violin` (`charts`) |
| a comparison across categories | bars: grouped, stacked, lying down | `f.plot` `bar`, `f.chart` (`charts`) |
| a trend, a function | lines with annotations; a curve on axes | `f.plot`; `f.axes`, `f.curve` (`charts`, `kits`) |
| parts of a whole | a stacked bar, a treemap, a pie for a few parts | `f.plot`, `f.chart` (`charts`) |
| an array or a tensor: its numbers, its shape and axes, a sum or mean along an axis, a broadcast | the array as a grid, every number in its cell, the cells sliding into their totals | `f.tensor`; `f.matrix` and `f.cells` for a plain grid or row (`kits`) |
| a data structure | cells with pointers, a stack, a queue, a linked list | `f.cells`, `f.stack`, `f.queue`, `f.linkedList` (`kits`) |
| numbers, intervals, steps along them | a number line with points, ranges and hops | `f.numberLine` (`kits`) |
| linear algebra | a matrix, vectors on axes, a grid a matrix moves | `f.matrix`, `f.vector`, `f.grid2d` (`kits`) |
| who tells whom, in order; when | a sequence diagram; events on a time axis | `f.sequence`, `f.timeAxis` (`kits`) |
| one thing under several conditions | small multiples | `f.grid`; `div.grid` of cards (`layout`, `page`) |
| code as it runs | a code panel stepping beside the drawing | `f.code`, `f.stepper` (`page`) |
| exact values to look up | a table | `<table class="numbers">` (`page`) |

**A kit before boxes by hand.** Most pictures are a kit plus a few shapes: read `kits` before placing boxes and text yourself, and `shapes` before drawing anything by hand.

Prefer what the learner moves or plays to a still when the idea is a relation or a process. Use 3D when the idea is spatial or the learner asks for it, and keep every number visible in it (`3d`): a flat picture is read faster.

### Check, then show

1. **`html_preview { html }`** draws the visual as the reply will show it: a picture, its height, each figure's controls and what the learner can do with it, and layout advice measured as the app draws it (text past an edge, over other text or out of its box; a colour too close to what is behind it; a mostly empty drawing or 3D scene; rounded boxes that touch; a grid placed by hand).
2. **Every state is pictured.** Film strips follow the first picture: each figure at every other option of a choice, a slider's ends and middle, a toggle the other way, with the advice for each state. `frames: [0, 0.5, 1]` adds motion and depth: an animation at those fractions of its length, a stepper's steps, a 3D scene from two more angles. `set: { c0: 'max', c1: 1 }` pictures one state you name, by a control's id or label.
3. **The picture is the test**, not the words "No problems found". Reject and fix: labels that overlap or can't be read; numbers the idea needs that aren't shown (a block of blank cubes); a drawing that is mostly empty in any state; boxes run together into a blob.
4. **`html_render { html, title }`** shows it above your reply. Reply with what the visual doesn't already say.

What stops what:

- **`html_render` refuses the page** for a format problem: a tag, class or attribute outside the format, a `<style>`, a script touching the page.
- **A figure stops**, its error shown in its place, when its program throws, calls a method `f` lacks (the error names the nearest, and its topic) or asks for a chart type that isn't drawn.
- **Listed, still drawn:** a style key or colour that isn't one (its nearest is named), an attribute a chart doesn't read (`scatter.marker.symbl is ignored`).

An explainer file is checked with `check_explainer`, `view_explainer` and `explainer_figure` instead.

### Five examples

Each is a whole visual: what `html_preview` takes as `html`.

A comparison is bars. `f.chart` takes a **Chart.js** config:

```html example
<figure>
<script>
figure({ width: 640, height: 280 }, f => {
  f.chart({
    type: 'bar',
    data: { labels: ['bubble', 'insertion', 'merge', 'quick'], datasets: [
      { label: 'already sorted', data: [3, 2, 11, 9] },
      { label: 'shuffled', data: [61, 28, 12, 8] },
    ] },
    options: { scales: { y: { title: { display: true, text: 'ms for 10,000 items' } } } },
  });
});
</script>
<figcaption>The simple sorts win on sorted input and lose badly on shuffled input.</figcaption>
</figure>
```

A relation is something to drag. A shape with `drag` is a handle; draw reads the state it changes:

```html example
<figure>
<script>
figure({ width: 320, height: 270 }, f => {
  let angle = 0.9;
  return () => {
    const cx = 160, cy = 135, r = 105, x = cx + r * Math.cos(angle), y = cy - r * Math.sin(angle);
    f.line(cx - r - 16, cy, cx + r + 16, cy, { stroke: 'line' });
    f.line(cx, cy - r - 16, cx, cy + r + 16, { stroke: 'line' });
    f.circle(cx, cy, r, { fill: 'none', stroke: 'faint' });
    f.line(cx, cy, x, y, { stroke: 'ink' });
    f.line(cx, cy, x, cy, { stroke: 'blue', 'stroke-width': 4 });
    f.line(x, cy, x, y, { stroke: 'green', 'stroke-width': 4 });
    f.circle(x, y, 9, { fill: 'orange', stroke: 'none', drag: (px, py) => { angle = Math.atan2(cy - py, px - cx); } });
    f.readout(`<b class="blue">cos θ = ${f.num(Math.cos(angle), 2)}</b> · <b class="green">sin θ = ${f.num(Math.sin(angle), 2)}</b>`);
  };
});
</script>
<figcaption>Drag the orange point round the circle.</figcaption>
</figure>
```

A process is a stepper over keyed shapes. With `transition`, what has a `key` slides to its new place:

```html example
<figure>
<script>
figure({ width: 640, height: 150, transition: 0.35 }, f => {
  // A bubble sort's states, one per swap. Draw shows the one the stepper is on.
  const states = [[5, 2, 8, 1], [2, 5, 8, 1], [2, 5, 1, 8], [2, 1, 5, 8], [1, 2, 5, 8]];
  const step = f.stepper(states.length);
  return () => {
    const now = states[step.value], next = states[step.value + 1];
    const swapping = next ? now.flatMap((v, i) => v === next[i] ? [] : [i]) : [];
    f.cells(now.map(value => ({ value, key: value })), { cell: [64, 52], highlight: swapping });
    f.readout(next ? `${now[swapping[0]]} is larger than ${now[swapping[1]]}: swap them.` : 'No pair is out of order: sorted.');
  };
});
</script>
<figcaption>Bubble sort: swap neighbours that are out of order until none are.</figcaption>
</figure>
```

Structure is a kit that lays itself out. `f.tree` takes **d3-hierarchy**'s nested data:

```html example
<figure>
<script>
figure({ width: 640, height: 300 }, f => {
  const fib = n => n < 2 ? { name: `fib(${n})` } : { name: `fib(${n})`, children: [fib(n - 1), fib(n - 2)] };
  f.tree(fib(4), { shape: 'pill', node: d => d.name === 'fib(2)' ? { stroke: 'orange', fill: 'orange-soft' } : null });
});
</script>
<figcaption>The calls <code>fib(4)</code> makes: <b class="orange">fib(2)</b> is worked out twice.</figcaption>
</figure>
```

Space is a 3D scene the learner turns. `f.plot` takes **Plotly.js**'s 3D traces:

```html example
<figure>
<script>
figure({ width: 640, height: 380 }, f => {
  const xs = [...Array(25)].map((_, i) => -2 + i / 6), z = xs.map(y => xs.map(x => x * x - y * y));
  f.plot([{ type: 'surface', x: xs, y: xs, z, colorscale: 'RdBu' }], { scene: { zaxis: { title: 'x² − y²' } } });
});
</script>
<figcaption>A saddle: it rises along x and falls along y. Drag to turn it.</figcaption>
</figure>
```

### Topics

`visual_format { topic: "charts" }` gives a topic whole; `"charts, 3d"` gives several. Read each topic a visual needs once. For one figure, that is `kits` and `shapes` before `page`: `page` is the page round a figure.

| Topic | What it has |
|---|---|
| `page` | the page round a figure: HTML elements and classes, math, tables, columns and grids, Mermaid, inline `<svg>`; every control's options, code panels, timers, your own components |
| `shapes` | read before drawing by hand: every shape and its defaults, style keys (and the SVG, CSS and canvas spellings taken), text and rich labels, pictures and pixel grids, groups, transforms, clipping, markers, corners |
| `colour` | shades, opacity, colour scales, gradients, hatching |
| `interaction` | `drag`, `click`, `hover`, `wheel` and `title` on shapes |
| `motion` | tweens, timelines, eases, a play button with a scrub track, keyed shapes that move between draws |
| `layout` | views with their own coordinates, small multiples |
| `charts` | every Plotly trace and layout attribute and Chart.js option that is read, hover, what a chart gives back |
| `kits` | read before placing boxes and text by hand: arrays and tensors (`f.tensor`), matrices, cells, tables, graph layouts, trees, state machines, sequences, number lines, vectors and fields, geometry marks, data structures, axes and curves, callouts |
| `3d` | `f.three` and its Three.js classes, `f.render`, `f.orbit`, `f.fit`, labels and text that belong to a scene (`f.label3d`, `f.faceText`, `THREE.SpriteText`), `f.project`, `f.unproject`, Plotly's 3D traces |
| `examples` | a cookbook of 21 whole visuals to adapt |

## Examples

Twenty-one whole visuals to adapt, each written as for the library its part mimics (**SVG** shapes, **Plotly.js** and **Chart.js** charts, **GSAP** timelines, **Three.js** scenes, **d3**, **XState** and **NumPy** data). Each is what `html_preview` and `html_render` take as `html`. Copy the nearest, change its data, preview it.

### A draggable tangent

A relation to vary: the handle's `drag` moves a number, and draw works everything else out from it.

```html example
<figure>
<script>
figure({ width: 640, height: 320 }, f => {
  const fn = x => 0.25 * x * x * x - 1.2 * x, slope = x => 0.75 * x * x - 1.2;
  let at = 1.5;
  return () => {
    const ax = f.axes({ x: [-3, 3], y: [-2.5, 2.5], lines: 'zero', xTicks: [-2, -1, 1, 2], yTicks: [-2, -1, 1, 2] });
    f.curve(fn, ax);
    // The tangent, 150 points long at any slope: its direction in the drawing's units.
    const m = slope(at), ux = ax.x(1) - ax.x(0), uy = ax.y(1) - ax.y(0), k = 75 / Math.hypot(ux, m * uy), px = ax.x(at), py = ax.y(fn(at));
    const colour = m >= 0 ? 'green' : 'red';
    f.line(px - k * ux, py - k * m * uy, px + k * ux, py + k * m * uy, { stroke: colour, 'stroke-width': 3, 'stroke-linecap': 'round' });
    f.circle(px, py, 8, { fill: 'orange', stroke: 'card', 'stroke-width': 2, drag: x => { at = Math.max(-2.8, Math.min(2.8, ax.fromX(x))); } });
    f.readout(`At x = ${f.num(at, 2)} the slope is <b class="${colour}">${f.num(m, 2)}</b>.`);
  };
});
</script>
<figcaption>Drag the point. The tangent is <b class="green">green</b> where the curve rises and <b class="red">red</b> where it falls.</figcaption>
</figure>
```

### A keyed stepper through an algorithm

A process in steps: work every state out in setup, and let draw show the one the stepper is on. Items carry a `key`, so with `transition` a swap slides.

```html example
<figure>
<script>
figure({ width: 640, height: 170, transition: 0.35 }, f => {
  // Lomuto's partition: `i` is the boundary of the smaller values, `j` scans, the pivot is last.
  let a = [7, 2, 9, 4, 1, 8, 5].map((value, key) => ({ value, key }));
  const last = a.length - 1, steps = [];
  let i = 0;
  for (let j = 0; j < last; j++) {
    const smaller = a[j].value < a[last].value;
    steps.push({ a, i, j, say: smaller ? `${a[j].value} is smaller than the pivot ${a[last].value}: swap it to the boundary.` : `${a[j].value} is not smaller than the pivot ${a[last].value}: leave it.` });
    if (smaller) { a = a.slice(); [a[i], a[j]] = [a[j], a[i]]; i++; }
  }
  a = a.slice(); [a[i], a[last]] = [a[last], a[i]];
  steps.push({ a, i, done: true, say: 'The pivot swaps to the boundary: smaller values on its left, the rest on its right.' });
  const step = f.stepper(steps.length);
  return () => {
    const s = steps[step.value], marks = { [s.done ? s.i : last]: 'orange' };
    for (let k = 0; k < s.i; k++) marks[k] = 'blue';
    f.cells(s.a, { cell: [64, 52], y: 40, pointers: s.done ? { pivot: s.i } : s.i === s.j ? { 'i, j': s.i } : { i: s.i, j: s.j }, highlight: marks });
    f.readout(s.say);
  };
});
</script>
<figcaption>Partitioning round a pivot: <b class="blue">blue</b> is smaller than the <b class="orange">pivot</b>.</figcaption>
</figure>
```

### A timeline with a scrub track

A process in time: tween plain objects on a **GSAP** timeline, read them in draw. `f.play` with `scrub: true` gives the learner Play and a track to drag.

```html example
<figure>
<script>
figure({ width: 640, height: 230 }, f => {
  const stops = [['browser', 100], ['server', 320], ['database', 540]];
  const dot = { x: 100, opacity: 0, fill: 'orange' }, box = stops.map(() => ({ fill: 'raised', stroke: 'edge' }));
  const on = { fill: 'blue-soft', stroke: 'blue', duration: 0.25 }, off = { fill: 'raised', stroke: 'edge', duration: 0.4 };
  const tl = f.timeline({ paused: true, defaults: { ease: 'power2.inOut', duration: 0.7 } });
  tl.to(dot, { opacity: 1, duration: 0.2 }).to(box[0], on, '<')
    .to(dot, { x: 320 }).to(box[1], on, '>-0.15').to(box[0], off, '<')
    .to(dot, { x: 540 }).to(box[2], on, '>-0.15').to(box[1], off, '<')
    .to(dot, { fill: 'green', duration: 0.3 }, '+=0.3')        // the answer travels back green
    .to(dot, { x: 320 }).to(box[1], on, '>-0.15').to(box[2], off, '<')
    .to(dot, { x: 100 }).to(box[0], { fill: 'green-soft', stroke: 'green', duration: 0.25 }, '>-0.15').to(box[1], off, '<');
  f.play('▶ Send a request', { timeline: tl, scrub: true });
  return () => {
    stops.forEach(([name, x], i) => {
      f.rect(x - 70, 40, 140, 76, { fill: box[i].fill, stroke: box[i].stroke });
      f.text(x, 84, name, { 'text-anchor': 'middle', 'font-family': 'sans', 'font-weight': 600, 'font-size': 15 });
      f.line(x, 116, x, 166, { stroke: 'line' });
    });
    f.line(100, 166, 540, 166, { stroke: 'line', 'stroke-width': 3, 'stroke-linecap': 'round' });
    f.circle(dot.x, 166, 9, { fill: dot.fill, stroke: 'none', opacity: dot.opacity });
    f.text(dot.x, 196, dot.fill === 'orange' ? 'request' : 'response', { 'text-anchor': 'middle', 'font-size': 12, fill: 'muted', opacity: dot.opacity });
  };
});
</script>
<figcaption>One request: out to the database in orange, back with the answer in green.</figcaption>
</figure>
```

### A dependency graph with groups

Structure: give `f.graph` nodes with no places and it lays them out in ranks (after **dagre**). A group draws a labelled box behind its nodes.

```html example
<figure>
<script>
figure({ width: 640, height: 320 }, f => {
  f.graph({
    layout: 'layered', direction: 'LR',
    nodes: [
      { id: 'lexer.c', label: 'lexer.c' }, { id: 'parser.c', label: 'parser.c' }, { id: 'ast.h', label: 'ast.h', shape: 'note' },
      { id: 'lexer.o', label: 'lexer.o', stroke: 'blue' }, { id: 'parser.o', label: 'parser.o', stroke: 'blue' },
      { id: 'cc', label: 'compiler', shape: 'pill', stroke: 'green', fill: 'green-soft' },
      { id: 'tests', label: 'tests', shape: 'hexagon', stroke: 'violet' },
    ],
    edges: [
      ['lexer.c', 'lexer.o'], ['parser.c', 'parser.o'], ['ast.h', 'lexer.o', { 'stroke-dasharray': '4 4' }], ['ast.h', 'parser.o', { 'stroke-dasharray': '4 4' }],
      ['lexer.o', 'cc'], ['parser.o', 'cc'], ['cc', 'tests', { label: 'runs' }],
    ],
    groups: [{ id: 'src', label: 'sources', nodes: ['lexer.c', 'parser.c', 'ast.h'] }, { id: 'obj', label: 'objects', nodes: ['lexer.o', 'parser.o'] }],
  });
});
</script>
<figcaption>What must be rebuilt when a file changes: follow the arrows out of it. Dashed arrows are includes.</figcaption>
</figure>
```

### A matrix moving a grid

Linear algebra: `f.grid2d` draws the plane as a matrix moves it, with where the unit vectors land. A slider blends from the identity, so the learner watches it happen.

```html example
<figure>
<script>
figure({ width: 640, height: 350, controls: 'above' }, f => {
  const kinds = { shear: [[1, 1], [0, 1]], rotate: [[0, -1], [1, 0]], squash: [[1.5, 0], [0, 0.5]], flip: [[-1, 0], [0, 1]] };
  const kind = f.choice(Object.keys(kinds)), far = f.slider('how far', { min: 0, max: 1, step: 0.05, value: 1 });
  return () => {
    const M = kinds[kind.value].map((row, r) => row.map((v, c) => (r === c ? 1 : 0) * (1 - far.value) + v * far.value));
    const ax = f.axes({ x: [-4, 4], y: [-3, 3], box: [16, 16, 416, 316], lines: false });
    f.grid2d(ax, { stroke: 'line', axes: false });
    const moved = f.grid2d(ax, { matrix: M, basis: true });
    f.matrix(M.map(row => row.map(v => f.num(v, 2))), { x: 500, y: 120, cell: [54, 40], label: 'M =' });
    f.label(532, 240, `det M = <b>${f.num(moved.det, 2)}</b>`, { anchor: 'top' });
    f.readout(Math.abs(moved.det) < 0.01 ? 'The determinant is 0: the plane is flattened onto a line.' : `Every area is multiplied by ${f.num(Math.abs(moved.det), 2)}${moved.det < 0 ? ', and the plane is turned over' : ''}.`);
  };
});
</script>
<figcaption>The grey grid is the plane before, the coloured one after. Slide “flip” through the middle to see the plane collapse.</figcaption>
</figure>
```

### A heat map with a hover readout

A quantity over a grid: `f.image` with `data` and a scale draws any number of cells as one picture; its `hover` gives the pointer's place, from which draw finds the cell.

```html example
<figure>
<script>
figure({ width: 640, height: 360 }, f => {
  const words = ['the', 'cat', 'sat', 'on', 'the', 'mat'], cell = 46, x0 = 150, y0 = 56;
  // Made-up attention weights: each row sums to 1.
  const weights = words.map((_, r) => { const row = words.map((_, c) => Math.exp(-Math.abs(r - c) * 0.8) * (0.5 + 0.5 * Math.sin(r * 2.1 + c * 1.3) ** 2)), sum = row.reduce((a, b) => a + b); return row.map(v => v / sum); });
  const scale = f.scale('Blues', [0, 0.6]);
  let over = null;
  return () => {
    f.image(x0, y0, cell * 6, cell * 6, { data: weights, scale }, { hover: (x, y) => { over = x == null ? null : [Math.min(5, Math.floor((y - y0) / cell)), Math.min(5, Math.floor((x - x0) / cell))]; } });
    words.forEach((word, i) => {
      f.text(x0 - 12, y0 + i * cell + cell / 2 + 5, word, { 'text-anchor': 'end', fill: over && over[0] === i ? 'orange' : 'ink' });
      f.text(x0 + i * cell + cell / 2, y0 - 12, word, { 'text-anchor': 'middle', fill: over && over[1] === i ? 'orange' : 'ink' });
    });
    if (over) f.rect(x0 + over[1] * cell, y0 + over[0] * cell, cell, cell, { fill: 'none', stroke: 'orange', 'stroke-width': 2.5, rx: 2 });
    // A key for the scale: the same scale as a five-row picture, smoothed.
    f.image(470, y0, 14, cell * 6, { data: [[0.6], [0.45], [0.3], [0.15], [0]], scale }, { 'image-rendering': 'auto' });
    f.text(492, y0 + 10, '60%', { 'font-size': 12, fill: 'muted' });
    f.text(492, y0 + cell * 6, '0%', { 'font-size': 12, fill: 'muted' });
    f.readout(over ? `“${words[over[0]]}” gives ${f.num(weights[over[0]][over[1]] * 100, 0)}% of its attention to “${words[over[1]]}”.` : 'Point at a cell.');
  };
});
</script>
<figcaption>Each row is a word, and the row's colours are where that word looks.</figcaption>
</figure>
```

### Small multiples

One thing under several conditions: `f.grid` runs the same drawing code in each cell, in the cell's own coordinates.

```html example
<figure>
<script>
figure({ width: 640, height: 400 }, f => {
  const fns = [['sigmoid', x => 1 / (1 + Math.exp(-x))], ['tanh', Math.tanh], ['ReLU', x => Math.max(0, x)], ['softplus', x => Math.log(1 + Math.exp(x))]];
  f.grid({ columns: 2, gap: 28, titles: fns.map(d => d[0]) }, (cell, i) => {   // four titles, two columns: two rows
    const fn = fns[i][1], ax = f.axes({ x: [-4, 4], y: [-1.5, 2.5], lines: 'zero', box: [8, 8, f.width - 8, f.height - 8] });
    f.curve(x => (fn(x + 1e-3) - fn(x - 1e-3)) / 2e-3, ax, { stroke: 'orange', 'stroke-width': 2, 'stroke-dasharray': '5 4' });
    f.curve(fn, ax, { stroke: 'blue' });
  });
});
</script>
<figcaption>Four activation functions on the same axes: <b class="blue">the function</b> and <b class="orange">its slope</b> (dashed).</figcaption>
</figure>
```

### Subplots and a second axis

Several series with different units: **Plotly**'s `layout.grid` stacks plots that share an x axis, and an axis `overlaying` another puts a second scale on the right.

```html example
<figure>
<script>
figure({ width: 640, height: 420 }, f => {
  const epoch = [...Array(12)].map((_, i) => i + 1);
  f.plot([
    { x: epoch, y: epoch.map(e => 2.4 * Math.exp(-e / 3) + 0.25), name: 'training loss' },
    { x: epoch, y: epoch.map(e => 2.5 * Math.exp(-e / 3.4) + 0.38 + 0.004 * e * e), name: 'validation loss', line: { dash: 'dash' } },
    { x: epoch, y: epoch.map(e => 91 - 60 * Math.exp(-e / 3)), name: 'accuracy', yaxis: 'y3', mode: 'lines+markers', line: { color: 'green' } },
    { x: epoch, y: epoch.map(e => e <= 4 ? 0.01 : e <= 8 ? 0.003 : 0.001), name: 'learning rate', yaxis: 'y2', line: { shape: 'hv', color: 'violet' } },
  ], {
    grid: { rows: 2, columns: 1 },
    xaxis: { title: 'epoch', dtick: 1 },
    yaxis: { title: 'loss', domain: [0.38, 1], rangemode: 'tozero' },
    yaxis2: { title: 'learning rate', domain: [0, 0.24], type: 'log' },
    yaxis3: { title: 'accuracy', overlaying: 'y', side: 'right', ticksuffix: '%', range: [0, 100], showgrid: false },
    hovermode: 'x unified',
  });
});
</script>
<figcaption>One training run: validation loss turns up after epoch 8 while accuracy flattens.</figcaption>
</figure>
```

### A histogram with a bin slider

A distribution, and a choice the learner should feel: the same sample at any bin width.

```html example
<figure>
<script>
figure({ width: 640, height: 320, controls: 'above' }, f => {
  // 400 values from two humps, the same every time (a small generator in place of Math.random).
  let seed = 7;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const normal = () => Math.sqrt(-2 * Math.log(random())) * Math.cos(2 * Math.PI * random());
  const sample = [...Array(400)].map((_, i) => i % 5 < 3 ? 62 + 6 * normal() : 84 + 4 * normal());
  const bins = f.slider('bins', { min: 4, max: 60, step: 1, value: 20 });
  return () => {
    f.plot([{ type: 'histogram', x: sample, xbins: { start: 40, end: 100, size: 60 / bins.value }, marker: { color: 'blue' } }],
      { xaxis: { title: 'score', range: [40, 100] }, yaxis: { title: 'students' }, bargap: 0.06 });
    f.readout(bins.value < 8 ? 'Too few bins: the two groups merge into one hump.' : bins.value > 40 ? 'Too many bins: the shape breaks up into noise.' : 'Two groups show: one round 62, one round 84.');
  };
});
</script>
<figcaption>The same 400 scores at any bin width.</figcaption>
</figure>
```

### A violin plot of three groups

A distribution compared across groups: **Plotly**'s `violin` with its inner box shows shape, median and spread at once.

```html example
<figure>
<script>
figure({ width: 640, height: 320 }, f => {
  let seed = 11;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const normal = () => Math.sqrt(-2 * Math.log(random())) * Math.cos(2 * Math.PI * random());
  const draw = (n, make) => [...Array(n)].map(make);
  f.plot([
    { type: 'violin', name: 'cache hit', y: draw(120, () => 12 + 3 * Math.abs(normal())), box: { visible: true }, line: { color: 'green' } },
    { type: 'violin', name: 'database', y: draw(120, () => 48 + 9 * normal()), box: { visible: true }, line: { color: 'blue' } },
    { type: 'violin', name: 'cold start', y: draw(120, (_, i) => i % 4 ? 70 + 8 * normal() : 130 + 12 * normal()), box: { visible: true }, line: { color: 'orange' } },
  ], { yaxis: { title: 'response time', ticksuffix: ' ms', rangemode: 'tozero' }, showlegend: false });
});
</script>
<figcaption>Three kinds of request. The cold starts have two humps, which a mean or a bar would hide.</figcaption>
</figure>
```

### A surface with a point to drag

Space, and a relation in it: a **Three.js** surface the learner turns, with a 2D handle pinned to a 3D point (`f.project`) and dragged across the surface (`f.unproject` gives the point of space under the pointer).

```html example
<figure>
<script>
figure({ width: 640, height: 420 }, f => {
  const { THREE, scene, camera } = f.three({ position: [5.5, 4.6, 7], lookAt: [0, 0.3, 0] });
  const height = (x, z) => 1.4 * Math.exp(-(x * x + z * z) / 3) + 0.25 * Math.sin(1.5 * x) * Math.cos(1.5 * z);
  // Geometry is made once, in setup; draw only moves things. A coarse wireframe over the lit surface shows its shape.
  const surface = n => new THREE.ParametricGeometry((u, v, target) => { const x = u * 6 - 3, z = v * 6 - 3; target.set(x, height(x, z), z); }, n, n);
  const hill = new THREE.Mesh(surface(48), new THREE.MeshStandardMaterial({ color: 'blue-500', side: THREE.DoubleSide }));
  const mesh = new THREE.Mesh(surface(16), new THREE.MeshBasicMaterial({ color: 'blue-200', wireframe: true, transparent: true, opacity: 0.35 }));
  mesh.position.y = 0.01;
  const ball = new THREE.Mesh(new THREE.SphereGeometry(0.13, 20, 12), new THREE.MeshStandardMaterial({ color: 'orange' }));
  const downhill = new THREE.ArrowHelper(new THREE.Vector3(1, 0, 0), new THREE.Vector3(), 1, 'orange', 0.3, 0.18);
  scene.add(hill, mesh, ball, downhill);
  f.orbit(camera, { target: [0, 0.3, 0] });
  let at = [1.3, 0.9];
  return () => {
    const [x, z] = at, y = height(x, z), e = 1e-3;
    const gx = (height(x + e, z) - height(x - e, z)) / (2 * e), gz = (height(x, z + e) - height(x, z - e)) / (2 * e), steep = Math.hypot(gx, gz);
    ball.position.set(x, y, z);
    downhill.visible = steep > 0.02;
    downhill.position.set(x, y + 0.12, z);     // a little above the surface, so the arrow isn't buried in it
    if (downhill.visible) { downhill.setDirection(new THREE.Vector3(-gx, -steep * steep, -gz).normalize()); downhill.setLength(0.7 + steep, 0.3, 0.18); }
    f.render(scene, camera);
    const p = f.project(ball.position, camera);
    // The handle: dragged over the level plane through the ball, so it stays under the pointer.
    f.circle(p.x, p.y, 13, { fill: 'orange/25', stroke: 'orange', drag: (px, py) => {
      const hit = f.unproject(px, py, camera, { normal: [0, 1, 0], point: [0, y, 0] });
      if (hit) at = [Math.max(-2.8, Math.min(2.8, hit.x)), Math.max(-2.8, Math.min(2.8, hit.z))];
    } });
    f.readout(`height ${f.num(y, 2)} · steepness ${f.num(steep, 2)}. The arrow points straight downhill.`);
  };
});
</script>
<figcaption>Drag the ball over the hill, and drag anywhere else to turn the scene.</figcaption>
</figure>
```

### Vectors and a plane in 3D

Space: arrows, a grid and labels in a **Three.js** scene. The parallelogram is a 2D polygon through `f.project`, so it follows the scene as it turns.

```html example
<figure>
<script>
figure({ width: 640, height: 400, controls: 'above' }, f => {
  const { THREE, scene, camera } = f.three({ position: [4.2, 3.4, 5.2], lookAt: [0, 0.8, 0] });
  const angle = f.slider('angle between a and b', { min: 0, max: 180, step: 5, value: 60 });
  const arrow = colour => new THREE.ArrowHelper(new THREE.Vector3(1, 0, 0), new THREE.Vector3(), 1, colour, 0.3, 0.16);
  const a = arrow('blue'), b = arrow('green'), n = arrow('orange');
  scene.add(new THREE.GridHelper(6, 6), a, b, n);
  f.orbit(camera, { target: [0, 0.8, 0] });
  return () => {
    const t = angle.value * Math.PI / 180, A = new THREE.Vector3(1.6, 0, 0), B = new THREE.Vector3(1.6 * Math.cos(t), 0, -1.6 * Math.sin(t)), N = new THREE.Vector3().crossVectors(A, B);
    for (const [arrow, v] of [[a, A], [b, B], [n, N]]) { arrow.visible = v.length() > 0.05; if (arrow.visible) { arrow.setDirection(v.clone().normalize()); arrow.setLength(v.length(), 0.3, 0.16); } }
    f.render(scene, camera);
    const corners = [new THREE.Vector3(), A, A.clone().add(B), B].map(p => f.project(p, camera));
    f.polygon(corners.map(p => [p.x, p.y]), { fill: 'orange/25', stroke: 'orange', 'stroke-width': 1, 'stroke-dasharray': '4 3' });
    f.label3d(A, '<b class="blue">a</b>', { dy: -6 });
    f.label3d(B, '<b class="green">b</b>', { dy: -6 });
    if (n.visible) f.label3d(N, '<b class="orange">a × b</b>', { dy: -8 });
    f.readout(`|a × b| = ${f.num(N.length(), 2)}: the area of the parallelogram, largest at a right angle.`);
  };
});
</script>
<figcaption>The cross product stands at right angles to both vectors, as long as their parallelogram is large.</figcaption>
</figure>
```

### A tensor's sum, pooled and broadcast back

An array's shape and axes, and a reduction along them: `f.tensor` takes **NumPy**'s nested lists, `axis` and `keepdims`. One timeline pools the cells into their totals, then stretches each total back over its cells, as the division that follows broadcasts it.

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

### A block of cubes that keeps its numbers

The same array when the learner asks for 3D: a cube a cell, its value on its face (`f.faceText`), axis labels that belong to the scene (`f.label3d`), and a camera that keeps the block framed as it shrinks (`fit`). The flat picture above shows every number at once; here those behind the front slab wait for a turn.

```html example
<figure>
<script>
figure({ width: 640, height: 380, controls: 'above' }, f => {
  // Counts of answers: 2 years × 3 questions × 4 options, as a block of cubes.
  const T = [[[1, 2, 3, 4], [2, 1, 1, 1], [3, 0, 1, 1]], [[3, 1, 0, 2], [4, 4, 1, 1], [6, 2, 2, 4]]];
  const sums = { 'sum((1, 2))': [1, 2], 'sum((2, 0))': [2, 0], 'sum(2)': [2] };
  const pick = f.choice(Object.keys(sums), { label: 'keepdim=True, with' });
  const at = { pool: 0 };
  const tl = f.timeline({ paused: true });
  tl.to(at, { pool: 1, duration: 1.6, ease: 'power2.inOut' });
  f.play('▶ Sum', { timeline: tl, scrub: true });
  const { THREE, scene, camera } = f.three({ position: [5, 3.4, 8], fit: { margin: 0.16 } });
  const materials = ['blue', 'orange', 'green', 'pink', 'violet', 'cyan'].map(color => new THREE.MeshStandardMaterial({ color }));
  const box = new THREE.BoxGeometry(0.92, 0.92, 0.92);
  // x is the option (axis 2), y the question (axis 1, downwards), z the year (axis 0), its two slabs set apart.
  const cubes = [];
  T.forEach((year, y) => year.forEach((row, q) => row.forEach((value, a) => {
    const mesh = new THREE.Mesh(box, materials[0]);
    scene.add(mesh);
    cubes.push({ mesh, index: [y, q, a], value, home: new THREE.Vector3(a - 1.5, 1 - q, 1.5 - 3 * y) });
  })));
  f.orbit(camera);
  return () => {
    const axis = sums[pick.value], p = at.pool;
    // The result a cube pools into: its index with the summed axes at 0.
    const into = c => c.index.map((i, k) => (axis.includes(k) ? 0 : i)).join();
    const results = [...new Set(cubes.map(into))];
    const totals = results.map(r => cubes.filter(c => into(c) === r).reduce((sum, c) => sum + c.value, 0));
    for (const c of cubes) {
      const g = results.indexOf(into(c)), first = cubes.find(o => into(o) === into(c));
      c.mesh.material = materials[g];
      c.mesh.position.copy(c.home).lerp(first.home, p);
      // Its count on its face; the group's total once the cubes have met; nothing while they move through each other.
      f.faceText(c.mesh, p < 0.04 ? c.value : p > 0.96 ? totals[g] : '');
    }
    f.render(scene, camera);
    if (p < 0.5) {
      f.label3d([0, 1.75, 1.96], 'option (axis 2) →');
      f.label3d([-2.2, 0, 1.96], 'question (axis 1) ↓', { 'text-anchor': 'end' });
      f.label3d([2.2, -1.4, 0], 'year (axis 0) ↗', { 'text-anchor': 'start' });
    }
    const shape = [0, 1, 2].map(k => (axis.includes(k) ? 1 : [2, 3, 4][k])).join(', ');
    f.readout(p < 0.5 ? `<code>T</code> has shape (2, 3, 4). Cubes of one colour are added into one total.`
      : `The totals have shape (${shape}): a summed axis is squeezed to length 1, an axis you didn't name keeps its length.`);
  };
});
</script>
<figcaption>Drag to turn the block. Choose the axes to sum, then play: the cubes of one colour slide together into their total.</figcaption>
</figure>
```

### A state machine that runs

Structure and a process: `f.stateMachine` takes **XState**'s config and lights the `current` state. A timer feeds it input, one symbol at a time.

```html example
<figure>
<script>
figure({ width: 640, height: 230, controls: 'above', transition: 0.3 }, f => {
  const machine = { initial: 'start', states: {
    start: { on: { a: 'seen a' } },
    'seen a': { on: { b: 'seen a', c: 'accept' } },
    accept: { type: 'final' },
  } };
  const input = ['a', 'b', 'b', 'c'];
  let read = 0, state = 'start';
  f.button('▶ Read “abbc”', () => {
    f.clearTimers(); read = 0; state = 'start';
    f.every(800, () => { if (read < input.length) state = machine.states[state].on[input[read++]]; else f.clearTimers(); });
  });
  return () => {
    f.text(214, 42, 'input', { 'text-anchor': 'end', fill: 'muted', 'font-size': 13 });
    f.chips(228, 22, input.map((text, i) => ({ text, color: i < read ? 'muted' : 'ink' })), { current: read < input.length ? read : [] });
    f.view({ x: 0, y: 64, width: 640, height: 166 }, () => f.stateMachine(machine, { current: state }));
    f.readout(read === input.length ? 'All of the input is read and the machine is in its final state: “abbc” is accepted.' : `Next to read: “${input[read]}”.`);
  };
});
</script>
<figcaption>A machine for <code>ab*c</code>: an <code>a</code>, any number of <code>b</code>s, then a <code>c</code>.</figcaption>
</figure>
```

### A number line with hops

Numbers and steps along them: `f.numberLine` with `jumps`, driven by a slider.

```html example
<figure>
<script>
figure({ width: 640, height: 180, controls: 'above', transition: 0.25 }, f => {
  const hops = f.slider('hops of 3', { min: 1, max: 5, step: 1, value: 3 });
  return () => {
    const end = -6 + 3 * hops.value;
    f.numberLine({
      min: -8, max: 10, y: 118,
      jumps: [...Array(hops.value)].map((_, i) => ({ from: -6 + 3 * i, to: -3 + 3 * i, label: '+3' })),
      points: [{ value: -6, label: 'start', color: 'blue' }, { value: end, label: 'end', color: 'orange' }],
    });
    f.readout(`$-6 + ${hops.value} \\times 3 = ${end}$`);
  };
});
</script>
<figcaption>Adding 3 is a hop to the right, wherever you start, on either side of zero.</figcaption>
</figure>
```

### A diagram with gradients and hatching

A still diagram with more than outlines: a gradient fades where a region grows, hatching marks what is unused, a clip rounds the whole, and one depth shadow lifts it.

```html example
<figure>
<script>
figure({ width: 640, height: 400 }, f => {
  const x = 210, w = 220, top = 30;
  const fade = (colour, up) => f.linearGradient({ x1: 0, y1: up ? 1 : 0, x2: 0, y2: up ? 0 : 1, stops: [[0, colour + '/70'], [1, colour + '/5']] });
  // Top to bottom, high addresses first: [name, height, fill, note].
  const regions = [
    ['stack', 80, fade('violet', false), 'grows down with each call'],
    ['', 90, f.hatch({ angle: 45, gap: 7, stroke: 'faint' }), 'unused'],
    ['heap', 80, fade('blue', true), 'grows up with each allocation'],
    ['globals', 44, 'green/30', 'fixed size'],
    ['code', 46, 'cyan/30', 'read only'],
  ];
  f.rect(x, top, w, 340, { fill: 'raised', stroke: 'none', rx: 14, shadow: true });
  f.group({ clip: { rect: [x, top, w, 340, 14] } }, () => {
    let y = top;
    for (const [name, h, fill] of regions) {
      f.rect(x, y, w, h, { fill, stroke: 'none', rx: 0 });
      if (name) f.text(x + w / 2, y + h / 2 + 5, name, { 'text-anchor': 'middle', 'font-family': 'sans', 'font-weight': 600, 'font-size': 15 });
      y += h;
    }
  });
  f.rect(x, top, w, 340, { fill: 'none', stroke: 'edge', rx: 14 });
  let y = top;
  for (const [, h, , note] of regions) {
    f.line(x + w + 10, y + h / 2, x + w + 26, y + h / 2, { stroke: 'faint', 'stroke-width': 1 });
    f.text(x + w + 32, y + h / 2 + 4, note, { 'font-family': 'sans', 'font-size': 13, fill: 'muted' });
    y += h;
  }
  f.line(x - 24, top + 16, x - 24, top + 64, { stroke: 'violet', 'marker-end': 'arrow' });
  f.line(x - 24, top + 234, x - 24, top + 186, { stroke: 'blue', 'marker-end': 'arrow' });
  f.text(x - 44, top + 12, 'high addresses', { 'text-anchor': 'end', 'font-size': 12, fill: 'muted' });
  f.text(x - 44, top + 336, 'address 0', { 'text-anchor': 'end', 'font-size': 12, fill: 'muted' });
});
</script>
<figcaption>A process's memory. The <b class="violet">stack</b> and the <b class="blue">heap</b> grow towards each other through the unused space between them.</figcaption>
</figure>
```

### A grid of small figures

Several small things side by side: `div.grid` lays out its children in equal cells, here three figures with their captions. A page script holds what the figures share. A cell is narrow (about 170 points of drawing, three to a reply), so each drawing is that wide and its text is 12 or more.

```html example
<script>
// The same seven values in every figure, and one way to draw them.
const pay = [21, 23, 23, 26, 28, 31, 96];
function payDots(f, mark, colour) {
  const line = f.numberLine({ min: 0, max: 100, step: 50, x: 14, width: 142, y: 84, 'font-size': 12 });
  pay.forEach((v, i) => f.circle(line.x(v), 72 - (pay.indexOf(v) < i ? 11 : 0), 4.5, { fill: 'faint', stroke: 'none' }));
  f.line(line.x(mark), 30, line.x(mark), 84, { stroke: colour, 'stroke-width': 2.5 });
  f.text(line.x(mark), 22, f.num(mark, 1), { 'text-anchor': mark > 80 ? 'end' : 'middle', fill: colour, 'font-weight': 700 });
}
</script>
<div class="grid" data-columns="3">
  <figure><script>figure({ width: 170, height: 116 }, f => payDots(f, pay.reduce((a, b) => a + b) / pay.length, 'orange'));</script>
    <figcaption><b class="orange">Mean.</b> The balance point: one large value drags it past almost everyone.</figcaption></figure>
  <figure><script>figure({ width: 170, height: 116 }, f => payDots(f, 26, 'blue'));</script>
    <figcaption><b class="blue">Median.</b> The middle value: half earn less, half earn more.</figcaption></figure>
  <figure><script>figure({ width: 170, height: 116 }, f => payDots(f, 23, 'green'));</script>
    <figcaption><b class="green">Mode.</b> The commonest value: the only one that appears twice.</figcaption></figure>
</div>
```

### A sequence, one message at a time

Who tells whom, in order: `f.sequence` in **Mermaid**'s sequence words, with a stepper drawing the first `upTo` messages.

```html example
<figure>
<script>
figure({ width: 640, height: 320, transition: 0.25 }, f => {
  const talk = { participants: ['Client', 'Server'], messages: [
    { from: 'Client', to: 'Server', text: 'SYN, seq = 100' },
    { from: 'Server', to: 'Client', text: 'SYN-ACK, seq = 300, ack = 101' },
    { from: 'Client', to: 'Server', text: 'ACK, ack = 301' },
    { note: 'the connection is open', over: 'Server' },
    { from: 'Client', to: 'Server', text: 'GET /' },
  ] };
  const says = ['The client asks to connect and names its starting number.', 'The server agrees, names its own, and acknowledges the client\'s (100 + 1).', 'The client acknowledges the server\'s number (300 + 1).', 'Both sides now know the other heard them.', 'Data can flow.'];
  const step = f.stepper(talk.messages.length, { label: 'Message' });
  return () => { f.sequence(talk, { upTo: step.value + 1, current: step.value }); f.readout(says[step.value]); };
});
</script>
<figcaption>TCP's three-way handshake.</figcaption>
</figure>
```

### Code stepping beside its stack

Code as it runs: `f.code` shows the listing with the current line lit, and the drawing shows the state at that line. Every step is worked out in setup.

```html example
<figure>
<script>
figure({ width: 640, height: 240, transition: 0.3 }, f => {
  const code = f.code(['def fact(n):', '    if n == 0:', '        return 1', '    return n * fact(n - 1)'], { language: 'python' });
  // [line, the calls on the stack, what happens]
  const steps = [
    [4, ['fact(3)'], 'fact(3) needs fact(2) before it can multiply.'],
    [4, ['fact(3)', 'fact(2)'], 'fact(2) needs fact(1).'],
    [4, ['fact(3)', 'fact(2)', 'fact(1)'], 'fact(1) needs fact(0).'],
    [3, ['fact(3)', 'fact(2)', 'fact(1)', 'fact(0)'], 'fact(0) is the base case: it returns 1.'],
    [4, ['fact(3)', 'fact(2)', 'fact(1) → 1'], 'fact(1) returns 1 × 1 = 1.'],
    [4, ['fact(3)', 'fact(2) → 2'], 'fact(2) returns 2 × 1 = 2.'],
    [4, ['fact(3) → 6'], 'fact(3) returns 3 × 2 = 6.'],
  ];
  const step = f.stepper(steps.length);
  return () => {
    const [line, calls, say] = steps[step.value];
    code.current = line;
    f.stack(calls.map((value, i) => ({ value, key: i, color: i === calls.length - 1 ? 'orange' : undefined })), { x: 230, y: 20, width: 180, cell: 40, capacity: 4, label: 'the call stack' });
    f.readout(say);
  };
});
</script>
<figcaption>Each call waits on the stack until the one above it returns.</figcaption>
</figure>
```

### Level lines and a path to drag

A quantity over a plane, and a relation: `f.contour` draws level lines of a function of two numbers; the handle is where a descent starts.

```html example
<figure>
<script>
figure({ width: 640, height: 400 }, f => {
  const fn = (x, y) => (x * x + y - 11) ** 2 + (x + y * y - 7) ** 2;      // Himmelblau's function: four minima
  const grad = (x, y) => [4 * x * (x * x + y - 11) + 2 * (x + y * y - 7), 2 * (x * x + y - 11) + 4 * y * (x + y * y - 7)];
  let start = [0.5, -0.5];
  return () => {
    const ax = f.axes({ x: [-5, 5], y: [-5, 5], box: [120, 14, 500, 366], xTicks: [-4, -2, 0, 2, 4], yTicks: [-4, -2, 0, 2, 4] });
    f.contour(fn, ax, [2, 12, 35, 80, 150, 260, 420]);
    let [x, y] = start;
    const path = [[ax.x(x), ax.y(y)]];
    for (let i = 0; i < 300; i++) { const [gx, gy] = grad(x, y); x -= 0.004 * gx; y -= 0.004 * gy; path.push([ax.x(x), ax.y(y)]); }
    f.polyline(path, { stroke: 'orange', 'stroke-width': 2.5, 'stroke-linejoin': 'round' });
    f.circle(ax.x(x), ax.y(y), 5, { fill: 'green', stroke: 'none' });
    f.circle(ax.x(start[0]), ax.y(start[1]), 8, { fill: 'orange', stroke: 'card', 'stroke-width': 2, drag: (px, py) => { start = [Math.max(-4.8, Math.min(4.8, ax.fromX(px))), Math.max(-4.8, Math.min(4.8, ax.fromY(py)))]; } });
    f.readout(`From (${f.num(start[0], 1)}, ${f.num(start[1], 1)}) the descent ends at (${f.num(x, 2)}, ${f.num(y, 2)}).`);
  };
});
</script>
<figcaption>Drag the orange start. The function has four valleys, and the start decides which one the descent finds.</figcaption>
</figure>
```
