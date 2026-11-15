# Learn: the visual library (format version 4)

Status: designed November 9, 2026; built that day in the four phases under [Build order](#build-order). This document is the contract the phases are built to. When a phase lands, its section moves into [the format's reference](learn-explainer-format.md) (what agents write) and [the native view's](learn-explainer-native.md) (how it's drawn), and this keeps the design and the record. What its first real use changed, the same day, is the last section: [From the first real use](#from-the-first-real-use-november-9-2026).

## Why

Macklin, November 9, 2026: the tutor's visuals feel limited; he wants the library "much more visually expressive", with "more variety", "an overall sturdy future proofed foundation", "3D diagrams for example", and "all … best optimized for use by AI (the tutor agent)". Asked which limits he feels, he chose all four offered: everything looks the same, kinds of picture are missing, motion is manual, layout is fixed. Asked how real 3D should be, he chose a real renderer (depth buffer, lighting) over 3D projected into 2D shapes.

Version 3 was a closed, flat vocabulary: SVG shapes in six hues, line, bar and pie charts, Mermaid, `f.graph`. It can't shade, blend, clip, show pixels, move by itself, react to the pointer, or draw depth.

## The shape of the answer

Nothing of version 3 is removed: every version 3 page draws as before. Version 4 adds layers, each mimicking a library agents already write (AGENTS.md → Tools for agents):

| Layer | Adds | Mimics |
|---|---|---|
| Colour | shades of each hue, two more hues, opacity, colour scales, gradients, hatching | **Tailwind** colour names (`blue-200`, `blue/40`), **Plotly** `colorscale` names, **SVG** `linearGradient` / `radialGradient` |
| Shapes | clipping, pixel images, markers, full transforms, rich labels (HTML and math in a drawing), drop shadows | **SVG** (`clip-path`, `<image>`, `marker-end`, `transform`, `<foreignObject>`) |
| Interaction | click, hover, tooltips, wheel | **DOM/SVG** (`onclick`, `onpointermove`, `<title>`, `onwheel`) |
| Motion | tweens, timelines, easing, shapes that move between draws | **GSAP** (`gsap.to`, `gsap.timeline`), **React** keys with **CSS** `transition` |
| Layout | viewports inside a drawing, small multiples, subplots, wide figures, grids of blocks | **SVG** nested `<svg viewBox>`, **Plotly** `layout.grid`, **CSS** grid by a class |
| Charts | heat maps, histograms, box and violin plots, contours, error bars, horizontal bars, bubble, radar and polar, log axes, annotations, second axes, hover | **Plotly.js** and **Chart.js**, as before |
| Kits | number lines, matrices, vector fields, trees and graphs laid out automatically, geometry marks, memory cells | d3 and vis-network data shapes where one exists |
| 3D | scenes of meshes, lines and points with a camera and lights; 3D charts | **Three.js** (`f.three`) and **Plotly.js** 3D traces (`scatter3d`, `surface`, `mesh3d`, `cone`) |

Three rules keep it sturdy:

1. **One engine, plain frames.** Everything is JavaScript in the figure engine producing a frame of plain data, drawn by two hosts (the app, the browser runtime). A feature is engine-only unless the hosts can't draw it from existing shapes. Version 4 adds exactly these to the frame: computed colours, paints (gradients, hatching), `clip` on a group, a full transform, and the shapes `image`, `label` and `scene3d`; and the events `press`, `hover`, `wheel`.
2. **Colours are resolved in the engine.** The host gives the theme's palette as RGB (`host.palette()`); the engine computes every shade, scale, gradient stop and lit 3D colour from it and writes computed colours into the frame as `#rrggbb` or `#rrggbbaa`. Authors still never write hex; a theme change redraws. Hosts need no colour maths.
3. **Modules.** The engine is `core.js` plus modules that register with `ExplainerCore.extend`; a new kit or chart type is a new module, not a change to the core.

## Engine modules

`native/crates/learn/explainer/`: `core.js` (figures, shapes, controls, colour, events), then `motion.js`, `charts.js`, `kits.js`, `scene3d.js`, in that order. `scripts/learn/build_runtime.py` concatenates them (with `browser.js`, and the browser's 3D rasterizer) into `explainer.js`; the app evaluates the same files in QuickJS.

```js
ExplainerCore.extend(install)
// install(f, kit) runs once per figure, before its setup, and adds methods to f.
// kit: {
//   place(shape, handlers?) -> shape   // into the drawing (or the group being drawn); handlers: { drag, click, hover, wheel } functions
//   problem(text)                      // a problem of this frame (the host shows them)
//   rgb(colour) -> [r, g, b, a]        // 0–1, from any colour the format takes; null for 'none'
//   hex(colour) -> '#rrggbb[aa]' | palette name | 'none'   // as a frame carries it
//   resolve(kind, style) -> [s, handlers]   // a style as written, to a shape's `s`
//   measure(content, style) -> { width, height }
//   redraw()                           // draw again (a tween's tick, a handler's change)
//   animate(fn) -> stop()              // fn(nowMs) every display frame until it returns false or stop() is called
//   buffer(data) -> id                 // a 3D geometry kept for the host to fetch; ids are never reused
//   host, options                      // the engine's host; the figure's options
// }
```

`f` is a Proxy: reading a method it doesn't have throws `f.heatmap isn't in the format; nearest: f.image, f.plot (visual_format topic "charts")`.

## Colour

- **Hues:** `blue`, `green`, `red`, `cyan`, `pink`, `violet`, and new `orange` (`#fb923c`) and `yellow` (`#facc15`); also as text colour classes.
- **Shades, as Tailwind names them:** `blue-50` (lightest) … `blue-950` (darkest), in Tailwind's steps (50, 100, 200 … 900, 950). The plain name is the house style's hue and sits where Tailwind's 400 does; the ramp is computed from it in OKLCH (lightness stepped, chroma eased off at the ends). Neutrals stay the theme's names (`ink`, `muted`, `faint`, `edge`, `line`, `bg`, `card`, `raised`).
- **Opacity:** `blue/40` (Tailwind's slash: 40%). `-soft` stays (`blue-soft` is `blue/16`).
- **Scales:** `f.scale(name | stops, [lo, hi])` gives `v => colour`. Names are Plotly's: sequential `Viridis`, `Plasma`, `Inferno`, `Magma`, `Cividis`, `Turbo`, `Blues`, `Greens`, `Reds`, `Greys`; diverging `RdBu`, `PiYG`, `Spectral`. A list of stops is the page's own scale between palette colours: `[[0, 'blue'], [0.5, 'bg'], [1, 'red']]`. `Blues`, `Greens`, `Reds` and `Greys` run from the page's background to the theme's hue, so they read in any theme.
- **Gradients (SVG's):** `f.linearGradient({ x1, y1, x2, y2, stops: [[0, 'blue'], [1, 'violet/0']] })` and `f.radialGradient({ cx, cy, r, stops })` give a paint for `fill` or `stroke`. Coordinates are fractions of the shape's box (`objectBoundingBox`, SVG's default), or the drawing's with `units: 'userSpaceOnUse'`.
- **Hatching:** `f.hatch({ angle: 45, gap: 6, stroke: 'muted', 'stroke-width': 1 })` gives a paint of parallel lines (SVG's `<pattern>` in its commonest use), for a second texture where colour is taken.
- **No glows.** No blur, no coloured shadows. `shadow: true` on a shape is the app's dark depth shadow, nothing else.

In a frame, a colour is a palette name (as written), `none`, or `#rrggbb[aa]`; a paint is

```js
{ k: 'linear', x1, y1, x2, y2, units: 'box' | 'user', stops: [[offset, '#rrggbbaa']] }
{ k: 'radial', cx, cy, r, units, stops }
{ k: 'hatch', angle, gap, stroke: '#rrggbbaa', width }
```

## Shapes

Additions to version 3's shapes; SVG's names throughout.

- **Style keys:** `stroke-dashoffset`, `marker-start` / `marker-end` (`'arrow'`, `'dot'`, `'bar'`, on `line`, `polyline` and `path`), `shadow`, `letter-spacing`, `dominant-baseline` (`middle`, `hanging`; `y` is then that line, not the baseline), `title` (a tooltip), and the handlers under [Interaction](#interaction).
- **Transforms:** `f.group({ translate, scale: k | [kx, ky], rotate: deg | [deg, cx, cy], skewX, matrix: [a, b, c, d, e, f], opacity, clip }, …)`. The frame carries one `matrix` per group.
- **Clipping:** `clip: { rect: [x, y, w, h, rx] } | { circle: [cx, cy, r] } | { path: d }` on a group clips what's drawn inside (SVG's `clip-path`). Text and labels inside clip to the clip's bounding box.
- **`f.image(x, y, w, h, source, s)`** (SVG's `<image>`): `source` is a vault picture's path, or pixels: `{ data: [[v, …], …], scale }` (a grid of numbers through a colour scale: heat maps, pixel grids, fields, at any size), or `{ rgba: Uint8ClampedArray, width, height }` as a canvas `ImageData`. `image-rendering: 'pixelated'` keeps cells sharp (the default for `data`); `'auto'` smooths.
- **`f.label(x, y, html, { width, anchor, place })`** (SVG's `<foreignObject>`, in the commonest use): a rich label in the format's inline HTML: bold, colours, `code`, `$math$`, wrapped to `width`. `anchor` is the point of the label's box that sits at `(x, y)` (`'top left'`, `'center'`, `'bottom'`, …). It gives back its box.
- **`f.textbox(x, y, width, content, s)`**: plain text wrapped to a width; gives back its height.

New frame shapes:

```js
{ k: 'image', x, y, w, h, src: 'vault/path.png' | null, pixels: { width, height, rgba: base64 } | null, smooth: bool, s }
{ k: 'label', x, y, width: number | null, anchor: [ax, ay] /* 0–1 */, html, size, fill }   // the host lays the HTML out and reports nothing back: the engine measures through host.measureHtml(html, width, size) -> { width, height }
{ k: 'scene3d', … }   // see 3D
// a group: { k: 'group', matrix: [a, b, c, d, e, f] | null, opacity, clip: { rect | circle | path } | null, children }
// any shape may carry: drag, click, hover, wheel (handler ids), title (text), cursor
```

**How the app draws them.** gpui paints solid paths and two-stop linear gradients. So a shape with a paint, and the non-text shapes of a clipped group, are rasterized by the app (`tiny-skia`) into a sprite at the display's scale, kept by content, and painted in place in the list's order; images are sprites too. Everything else keeps the GPU path it has.

## Interaction

Handlers are style keys, as DOM attributes; each makes the shape a hit target and redraws after it runs.

| Key | Called |
|---|---|
| `drag: (x, y) => …` | while dragged (version 3) |
| `click: () => …` | on a press and release without a drag (`onclick`) |
| `hover: (x, y) => …` | while the pointer is over it, with its place; `(null, null)` when it leaves (`onpointermove`, `onpointerleave`) |
| `wheel: (dy, x, y) => …` | on a scroll over it; the page doesn't scroll then (`onwheel`) |
| `title: 'text'` | no handler: the host shows the text beside the pointer (SVG's `<title>`) |

Events, beside version 3's: `{ k: 'press', handle }`, `{ k: 'hover', handle, x, y }` (`handle: null` on leaving), `{ k: 'wheel', handle, dy, x, y }`. Hover follows the app's hover rules (no pointer reads while drawing; only the figure under the pointer redraws).

## Motion

All in the engine (`motion.js`); hosts already tick animating figures.

- **GSAP's tweens:** `f.to(target, { x: 100, opacity: 0, duration: 0.6, ease: 'power2.out', delay, repeat, yoyo, onUpdate, onComplete })` tweens the numbers of a plain object, redrawing each frame; `f.fromTo`, `f.set`. `f.timeline({ repeat, paused })` chains `.to(target, vars, position)` with GSAP's position parameter (`'<'`, `'+=0.2'`, a label), and has `play()`, `pause()`, `seek(t)`, `progress(p)`, `duration()`. Durations are seconds, as GSAP's.
- **Easing:** GSAP's names (`none`, `power1`–`power4`, `sine`, `expo`, `circ`, `back`, `elastic`, `bounce`, each `.in`, `.out`, `.inOut`) and CSS's (`linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out`); `f.ease(name)` gives the function.
- **A play button on a timeline:** `f.play(label, { timeline })` plays, pauses and replays it; `scrub: true` adds a track the learner drags through it.
- **Shapes that move between draws (React's keys, CSS's `transition`):** a shape with `key: 'node-a'` is the same shape in the next draw; with `transition: 0.3` (or `{ duration, ease }`, or the figure option `transition`) its numbers, points and colours tween from where it was to where it is. A keyed shape that is new fades in; one that is gone fades out. So a stepper's draw function just draws each state, and the picture moves between them.
- **Reduced motion:** under the system's setting, tweens jump to their ends.

## Layout

- **`f.view({ x, y, width, height, viewBox: [x0, y0, w, h], clip }, () => …)`** (SVG's nested `<svg>`): a viewport with its own coordinates; `f.width` and `f.height` inside are the viewBox's. Charts and kits drawn inside fit it.
- **`f.grid({ rows, columns, gap, x, y, width, height }, (cell, i, row, column) => …)`**: small multiples; each cell is a view.
- **Plotly subplots:** `layout.grid: { rows, columns }` with `xaxis2`, `yaxis2`… and a second y axis (`yaxis2: { overlaying: 'y', side: 'right' }`).
- **In the page:** `figure.wide` (the page's width, past the prose column), `div.grid` with `data-columns="3"` (equal cells of any blocks, wrapping on narrow panes), figures inside `div.columns` (already).

## Charts

Through `f.plot` and `f.chart` as before (`charts.js`), now also:

- **Plotly traces:** `heatmap` (`z`, `x`, `y`, `colorscale`, `zmin`, `zmax`, `showscale`, `text`/`texttemplate`), `histogram` (`nbinsx`, `xbins`, `histnorm`, `cumulative`), `histogram2d`, `box`, `violin`, `contour`, `scatterpolar` and `barpolar`, `bar` with `orientation: 'h'`, `scatter` with `error_x` / `error_y`, `marker.size` as an array (bubbles), `marker.color` as an array with `colorscale`, `fill: 'tonexty'`, `text` and `textposition`, `candlestick`, `waterfall`, `funnel`, `sankey`, `treemap`, `sunburst`, `indicator`, `table`; and the 3D traces under 3D.
- **Plotly layout:** `xaxis.type: 'log' | 'date' | 'category'`, `tickformat`, `ticktext`, `annotations` (with arrows), `shapes` (`line`, `rect`, `circle`, with `xref: 'paper'`), `legend.orientation`, `barmode: 'group' | 'stack' | 'overlay' | 'relative'`, `hovermode`, subplots.
- **Chart.js:** `radar`, `polarArea`, `bubble`, `indexAxis: 'y'`, `scales.*.type: 'logarithmic' | 'time'`, `fill` between datasets, the annotation plugin's lines and boxes.
- **Hover:** the nearest point's values in a tooltip (`hovermode: 'closest'`, the default; `'x unified'` for all series at an x; `false` for none).
- **What isn't read is said, not fatal:** an attribute the charts don't read is listed in the frame's problems as ignored (`marker.symbol is ignored`); a trace type they can't draw stops the figure with the list of those they can.

## Kits

`kits.js`: components on the shapes, each returning the geometry it drew so a page can draw on top.

- **Graphs laid out for you:** `f.graph({ nodes, edges, layout: 'layered' | 'tree' | 'radial' | 'force' | 'circle' | 'grid', direction: 'LR' | 'TB' })` places nodes that have no `x` and `y` (layered after dagre's method, tree after d3's tidy tree, force run to rest before the first draw so it's still). `f.tree(root, { children, label })` takes d3's hierarchy shape.
- **Numbers and space:** `f.numberLine`, `f.matrix` (cells with values, highlights, brackets, row and column labels), `f.vectorField(fn, ax)`, `f.vector(ax, from, to)`, `f.grid2d(ax)` (a coordinate grid that can be transformed by a matrix), `f.contour(fn, ax, levels)`, `f.area(fn, ax, from, to)`, `f.parametric(fn, [t0, t1], ax)`, `f.polar`.
- **Geometry marks:** `f.angle`, `f.rightAngle`, `f.brace`, `f.dimension` (a measured span with ticks), `f.arc`, `f.tick` marks for equal lengths.
- **Data structures and machines:** `f.cells` (an array or memory with indices, pointers and ranges), `f.stack`, `f.queue`, `f.linkedList`, `f.table` (drawn, with highlighted cells), `f.timeAxis` (events on a time axis; designed as `f.timeline`, which is GSAP's name for the animation one), `f.sequence` (lanes and messages), `f.stateMachine`.
- **Physical:** `f.spring`, `f.pulley`-style parts are not kits; pages draw them from shapes and tweens.

## 3D

`scene3d.js` builds scenes; the hosts rasterize them: the app with a Rust software rasterizer (`native/crates/scene3d`: depth buffer, per-pixel lighting, antialiasing, no GPU surface, so it's identical on every platform and in agents' previews), the browser runtime with the same algorithm in JavaScript on a canvas.

**Three.js's shape.** `f.three` gives a `THREE` with the classes agents write, and a scene and camera sized to the drawing:

```js
figure({ width: 640, height: 400 }, f => {
  const { THREE, scene, camera } = f.three({ fov: 45, position: [4, 3, 5], lookAt: [0, 0, 0] });
  const box = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: 'blue' }));
  scene.add(box, new THREE.AxesHelper(2), new THREE.GridHelper(4, 8));
  const orbit = f.orbit(camera);             // OrbitControls: drag turns, wheel zooms
  return () => { box.rotation.y += 0; f.render(scene, camera); f.label3d(box.position, 'the box'); };
});
```

- **Classes:** `Scene`, `Group`, `Mesh`, `Line`, `LineSegments`, `LineLoop`, `Points`, `Sprite`-free; `PerspectiveCamera`, `OrthographicCamera`; `BoxGeometry`, `SphereGeometry`, `CylinderGeometry`, `ConeGeometry`, `PlaneGeometry`, `CircleGeometry`, `TorusGeometry`, `TetrahedronGeometry`, `OctahedronGeometry`, `IcosahedronGeometry`, `DodecahedronGeometry`, `TubeGeometry`, `ParametricGeometry` (`(u, v, target) => …`), `BufferGeometry` (`setAttribute('position' | 'normal' | 'color', new THREE.BufferAttribute(array, 3))`, `setIndex`, `setFromPoints`, `computeVertexNormals`); `MeshStandardMaterial`, `MeshPhongMaterial`, `MeshLambertMaterial` (all lit the same way), `MeshBasicMaterial` (unlit), `MeshNormalMaterial`, `LineBasicMaterial`, `LineDashedMaterial`, `PointsMaterial`, with `color`, `opacity`, `transparent`, `wireframe`, `side` (`THREE.DoubleSide`), `flatShading`, `vertexColors`, `linewidth`, `size`; `AmbientLight`, `DirectionalLight`, `HemisphereLight` (a default pair is added when a scene has none); `ArrowHelper`, `AxesHelper`, `GridHelper`, `Box3Helper`; `Vector3`, `Vector2`, `Matrix4`, `Quaternion`, `Euler`, `Color`, `MathUtils`, `Curve` classes (`CatmullRomCurve3`, `LineCurve3`, `QuadraticBezierCurve3`).
- **Objects:** `position`, `rotation`, `scale`, `quaternion`, `visible`, `add`, `remove`, `lookAt`, `traverse`, as Three.js's.
- **Colours** are the palette's names, shades and scales (a `#hex` or `0xrrggbb` lands on the nearest hue, as in charts).
- **`f.render(scene, camera, { x, y, width, height })`** draws the scene into the drawing (all of it by default) as one shape, in paint order with the 2D shapes around it. **`f.orbit(camera, { target, zoom, autoRotate })`** is OrbitControls. **`f.project(vector3, camera)`** gives `{ x, y, visible }` in the drawing, so 2D shapes, callouts and drag handles can be pinned to 3D points; **`f.label3d(point, text | html, s)`** is that for a label. **`f.unproject(x, y, camera, plane)`** gives the 3D point under a 2D one on a plane, for dragging a point in space.
- **Not there:** textures and maps, shadows cast by objects, custom shaders, post-processing, loaders, skinned meshes. The error for each names what is.

**Plotly's 3D traces**, through `f.plot`: `scatter3d` (markers, lines, text), `surface` (`z` grid, `x`, `y`, `colorscale`, `contours`), `mesh3d` (`x`, `y`, `z`, `i`, `j`, `k`, `intensity`), `cone` (vector fields); `layout.scene` with `xaxis` / `yaxis` / `zaxis` titles and ranges, `camera.eye`, `aspectmode`. They draw a boxed 3D axis with ticks, and orbit by dragging.

**The frame:**

```js
{ k: 'scene3d', x, y, w, h,                       // the viewport, in the drawing's coordinates
  view: [16], projection: [16],                   // column-major, as Three.js's matrixWorldInverse and projectionMatrix
  background: '#rrggbbaa' | null,
  ambient: [r, g, b],                             // linear, 0–1 (hemisphere light folded in as sky and ground terms)
  ground: [r, g, b] | null,
  lights: [{ direction: [x, y, z] /* world, towards the light */, color: [r, g, b] }],
  objects: [{
    geometry: 'g7',                               // a buffer id: engine.buffer(index, id) -> { positions: [x, y, z, …], indices | null, normals | null, colors | null }
    kind: 'mesh' | 'lines' | 'segments' | 'points',
    matrix: [16],                                 // the object's world matrix
    color: [r, g, b], opacity,                    // sRGB 0–1
    lit: bool, flat: bool, normalColors: bool, vertexColors: bool,
    side: 'front' | 'back' | 'double', wireframe: bool,
    width,                                        // lines and wireframe, in drawing units
    size, sizeAttenuation: bool,                  // points
    dash: [on, off] | null,
    depthTest: bool, depthWrite: bool, order,     // renderOrder
  }],
  drag, wheel, click, hover }                     // handler ids, as any shape (f.orbit sets drag and wheel)
```

Geometry stays out of frames: an object names a buffer, and a host fetches a buffer it hasn't seen (`engine.buffer(index, id)`) and keeps the triangles it built from it. Orbiting sends a new frame of sixteen-number matrices, not the mesh. The hosts draw opaque objects front to back with the depth buffer, then transparent ones back to front without writing depth; edges are antialiased by supersampling (2×2 at rest, 1× while a drag or animation runs, so turning stays smooth).

## For the agent

- **A reference in topics.** `visual_format` answers with the core (the file's shape, a figure program, the palette, five short examples) and an index; `visual_format { topic }` gives one topic whole: `page`, `shapes`, `colour`, `interaction`, `motion`, `layout`, `charts`, `kits`, `3d`, `examples`. Each topic's first line names what it mimics. The text is cut from the format's reference by heading, so the doc and the tool can't drift.
- **Errors that teach.** A missing method names its nearest and its topic; an unknown style key, colour, ease, trace type or class names what the format has; an attribute a chart ignores is listed, not fatal.
- **A preview that sees what the learner will.** `html_preview` (and `view_explainer`) add layout lints to the picture: text past the drawing's edge, text overlapping text, shapes wholly outside, text under 10 pt, a fill too close to what's behind it, a figure taller than the pane. `frames: [0, 0.5, 1]` pictures an animation at fractions of its length (a film strip), and a 3D scene from two more angles, since one still can't show motion or depth.
- **The tutor's prompt** names what each kind of picture is for: a relation the learner moves (a handle, a slider), a process (a timeline with a scrub track, keyed shapes), a quantity over a plane (a heat map, a surface), structure (a laid-out graph), space (a 3D scene to turn).

## Build order

1. **Foundation** (core, both hosts): modules and `extend`, colour, paints, clipping, transforms, `image`, `label`, markers, the new events and handlers, the `f` Proxy; the app's sprite path; the format's check and docs for these. **Built November 9, 2026**: what agents write is in [the format's reference](learn-explainer-format.md) (Shapes, Colour, Pointer handlers), the frame contract and the app's side in [the native view's](learn-explainer-native.md) (The frame contract; Version 4's foundation). Where it settled differently from the sections above:
   - `ExplainerCore.extend(install, { topic }?)`: the optional second argument names the reference's topic for the methods a module adds (the Proxy's error names it). `kit.resolve` gives `[s, handlers, extras]` (`handlers` holds `title` too; `extras` what the engine acts on itself: markers, the baseline, `image-rendering`), `kit.redraw()` draws on the next tick (once), and `kit.release(id)` lets a buffer go.
   - Markers and `dominant-baseline` are engine-only: a marker is drawn from the shapes hosts already have, a baseline moves the text's `y`. Neither is in a frame.
   - `f.group` also takes `skewY`; several keys apply in the order `matrix`, `translate`, `scale`, `rotate`, `skewX`, `skewY`.
   - `f.label`'s `place` is `'above' | 'below' | 'left' | 'right'` with `gap`: the label beside its point instead of on it. A label carries handler ids like any shape.
   - An image's `src` may be a `data:` URL (an inline svg's `<image>`).
   - A `press` event carries `x, y`. A hover's id is its place among the draw's hovers, so it survives the redraw its handler causes.
   - `RdBu`, `PiYG` and `Spectral` are made of the palette's hues, as `Blues` and its kin are; only the six sequential scales before them are Plotly's own colours.
   - A scale gives `#rrggbb[aa]` strings; a style takes back exactly the strings a scale gave, and still reports a hex colour a page wrote.
   - A figure that draws only in setup can't draw again, so on a theme change the engine puts its computed colours right in place.
   - Charts' series without a colour take orange and yellow after the six hues they took.
   - The Proxy's nearest names are by edit distance, with a short table for names from other libraries that no distance finds (`heatmap` → `f.image`, `f.plot`).
2. **3D** (in parallel with 1): the `scene3d` crate, `scene3d.js`, the browser rasterizer; then joined to the hosts once 1 has landed. **Built November 9, 2026, in the app**: what agents write is in [the format's reference → 3D](learn-explainer-format.md#3d), the frame's shape and how the app draws it in [the native view's → 3D](learn-explainer-native.md) (the paragraph "3D"). Where it settled differently from [3D](#3d) above:
   - **Only the app draws scenes.** Macklin, November 9, 2026: the browser runtime no longer needs parity; only the in-app view matters. `browser.js` skips a `scene3d` shape. `scene3d-raster.js` (the same algorithm in JavaScript, byte for byte the Rust one's pixels on the parity scenes) is built into `explainer.js` and tested, but joined to no page.
   - **Zooming doesn't take the page's scroll.** `f.orbit`'s zoom is a pinch or a ⌘-wheel by default; `zoom: 'wheel'` gives the scene the plain wheel, `zoom: false` none. The shape carries `wheelMode: 'pinch'`, and a pinch reaches a `wheel` handler as the wheel that zooms as far.
   - **The frame** also carries `camera: { position, target, orthographic }` (for agents' reports); a `grab` event carries `x, y`, and `kit.place`'s handlers take `grab` beside `drag`, so an orbit turns from where the press went down. `kit.recolour(fn)` lets a module colour what it placed again when the theme changes in a figure with no draw function, and `kit.redraw()` there gives the frame again (the module moves its placed scene in place).
   - `dash` is in world units along the line (Three.js's `dashSize` and `gapSize`), not drawing units.
   - A point's `size` is its diameter in drawing units; with `sizeAttenuation` (the default) under a perspective camera it is Three.js's `size × (h / 2) / distance`.
   - The default light (a scene with no light of its own) is fixed to the camera, from the viewer's upper left, so a box shows three different faces from every side; it isn't a pair fixed in the world.
   - A scene's lights are scaled back together when their total is over 1.25 (Three.js's intensities have meant different things over its versions), so nothing burns out.
   - `PointLight` and `SpotLight` exist, drawn as a `DirectionalLight` shining from their position, with a problem that says so.
   - A colour from outside the palette (`#hex`, `0xrrggbb`, a CSS name) lands on the palette's nearest colour: a hue by its angle, a grey by its lightness; a background from outside it is ignored.
   - Classes beyond the list above: `Object3D`, `BufferAttribute` and its typed kin, `RingGeometry`, `EdgesGeometry`, `Box3`, `Plane`, `CubicBezierCurve3`; `ArrowHelper` and the helpers are built from lines and meshes. Plotly's `isosurface`, `volume` and `streamtube` are named as not drawn.
   - Edges are antialiased 2 × 2 at rest as designed; the app draws at rest 100 ms after a scene's last change, off the UI thread, and draws a scene where it's painted while its pictures take 4 ms or less (so the 2D shapes over it are of the same frame), else off the UI thread behind the last ready frame.
   - A 3D scene from two more angles in a preview's film strip came with phase 4 (below).
3. **Motion, layout, charts, kits** (engine modules on 1).
   - **Motion, layout and kits: built November 9, 2026, in the app** (`motion.js`, `kits.js`, with hooks in `core.js`): what agents write is in [the format's reference → Motion, Layout, Components in the drawing](learn-explainer-format.md#motion), the frame contract's changes and the app's side in [the native view's](learn-explainer-native.md) (the paragraph "Motion, layout and kits"). Checked in Node (`scripts/learn/explainer_motion.test.mjs`, `explainer_kits.test.mjs`) and in the app (`sampler_motion`, `sampler_kits`; the samplers `fixtures/v4-motion-sampler.html` and `v4-kits-sampler.html` are the galleries). Where it settled differently from Motion, Layout and Kits above:
     - **Only the app.** The browser runtime runs the same engine but got nothing new of its own: no track on its play control, no rule for `figure.wide`.
     - **`f.timeAxis`, not `f.timeline`,** is the kit for events on a time axis: `f.timeline` is GSAP's, the animation one. It reads vis-timeline's items (`{ start, end, content }`).
     - **GSAP's eases as GSAP has them:** `power1` is the square and `power2` the cube, so `power1.out(0.5)` is 0.75 and `power2.out(0.5)` 0.875. Also read: GSAP's older spellings (`Power2.easeOut`, `quad`, `cubic`), `back.out(2)` and `elastic.out(1, 0.3)` with their parameters, CSS's `cubic-bezier(…)` and `steps(n)`.
     - **More of GSAP than listed:** `f.from`, `repeatDelay`, `onRepeat`, `stagger: { each, from }`, relative values (`'+=40'`), `timeScale`, `reversed`, `totalTime`, `kill`; `seek` and `progress` are silent unless asked, as GSAP's. Not there: function-based values, `yoyoEase`, percent positions (`'<50%'`), ScrollTrigger and the other plugins.
     - **Tweens target plain objects only** (the draw function reads them): there are no elements, so a selector or a shape is refused with what to pass instead.
     - **`f.play`'s frame:** the play control carries `scrub: { time, duration }`, and a track's drag is an `input` event with the second; the plain `f.play(label, { duration })` takes `scrub` too.
     - **Keyed shapes:** a key with no `transition` (its own or the figure's) doesn't move. `transition: true` is 0.3 s on CSS's `ease`. A text's words, a label's HTML and a picture change at once (no cross-fade). A shape that left keeps its old place in the order only among its container's children (the drawing, or a keyed group still drawn). An arrow's head and a line's markers are keyed with their shape (`key:head`, `key:start`, `key:end`). A redraw for another reason mid-way doesn't restart a transition.
     - **Modules' hooks** added to the kit: `animate(fn, { draw: false })`, `afterDraw`, `present`, `key`, `control`, `mark`, `colour`, `within`; `ExplainerCore.path` parses and writes path data.
     - **`f.view`'s `clip` is off unless asked** (SVG's nested svg clips): a clipped group goes through the app's sprite path. `f.grid` takes `count` and `titles`.
     - **`figure.wide` is the pane's width, 1280 pt at most**, since figures already had the page's width past the prose column; in a chat visual it changes nothing (the figure has the reply's column). **`div.grid`'s cells are at least 200 pt** (four fit the page's column), and `data-gap` is there.
     - **Layouts:** `layered` ranks by the longest path (not network simplex) and places by pooling neighbours' means (not Brandes and Köpf's method): dagre's steps, simpler inside. Groups keep their nodes side by side in a rank but aren't nested. A layout is kept while the graph is the same. `force` is O(n²) a step (a few hundred nodes at most). Edges of a layered graph leave a box side by side.
     - **Kits read known shapes where one exists:** `f.tree` d3-hierarchy, `f.stateMachine` XState's config, `f.sequence` Mermaid's sequence words, `f.timeAxis` vis-timeline's items, `f.arc` the canvas's `arc`, `f.numberLine` a range input's `min`, `max`, `step`, `f.table` an HTML table's head and rows. A kit with a `transition` and no `key` is keyed by its place among the draw's kits.
     - **Field and level-line colours** default to a scale of the palette's hues (violet to yellow), since Viridis's dark end can't be read on a dark page; a `colorscale` by name is still that scale.
     - **Not built:** charts' Plotly subplots are the charts'; kits have no icons; a stepped edge isn't routed round nodes in its way. (The preview's film strip of an animation came with phase 4.)
   - **Charts: built November 9, 2026** (`charts.js`): what agents write is in [the format's reference → Charts](learn-explainer-format.md#charts); `scripts/learn/explainer_charts.test.mjs` draws the gallery (`fixtures/charts-gallery.html`, `learn::explainer::CHARTS_GALLERY`) and checks the numbers. Where it settled differently from Charts above:
     - **One plotter.** `f.chart` turns a Chart.js config into Plotly-shaped traces and a layout, and `f.plot` draws both. What each trace type, the layout and a Chart.js config read is one table in `charts.js` (`ExplainerCharts.reads`): the ignored-attribute reports come from it, and the test holds the reference's lists to it.
     - **Ignored attributes** are named with their trace type and path, and the nearest names that are read: `scatter.marker.symbl is ignored (charts read: scatter.marker.symbol, …)`. Fonts, backgrounds, sizes and animation are said to be the theme's or the figure's. `marker.symbol` itself is read.
     - **Fatal** beside an unknown trace or chart type: an axis or scale `type` outside its four, and a `barmode` outside its four. An unknown `colorscale`, symbol or `line.shape` is a problem, with a fallback drawn.
     - **More than the list above:** `ohlc`, `stackgroup` (stacked areas), `scaleanchor` (equal units), `categoryorder`, `tickprefix` / `ticksuffix`, `rangemode`, subplots by axis `domain` and by a grid without a pattern (shared axes), a legend inside the plot, shape labels; Chart.js `ticks.callback` (called as written), floating bars, `stack` groups, `ellipse` annotations.
     - **Hover needed no core hook.** Each plot has a clear rectangle with a `hover` handler; the handler keeps the pointer's place by the rectangle's hover id (for a figure that draws again) and puts the tooltip's shapes into a group in place (for one that doesn't, whose frame is then given again as it is). `'x'` is drawn as `'x unified'`; `'y'` and `'y unified'` are there too. A figure that draws again computes its chart again on each pointer move.
     - **What a chart gives back:** the first plot's axes, with every plot's under its Plotly name (`ax.xy`, `ax.x2y2`, `ax.xy2`; all in `ax.subplots`; by the scales' ids too from `f.chart`), and `xTicks`, `yTicks`, `xType`, `yType` beside the mapping. Polar plots give `{ angle, radius, point, cx, cy, r, box }`; the other kinds their box and parts.
     - **The look's rules:** a value axis ends on round values, and room at its ends is by what is drawn there (none for a line, a step for marks alone, pixels for text and bubbles); a y title sits level above its axis; one legend row shares that line; `margin` is the least room, not the room; strings on an axis are categories even when they look like numbers; a colour scale that starts at the background starts a little way up for bars and markers, so the lowest stay in view; a contour's colours run over its levels, as Plotly's.
     - **`f.scale` is wrapped** by the charts module to remember the colours a figure's scales gave: a chart takes those as written, and lands any other `#hex` on its nearest hue.
     - **Not built:** `path` shapes; `sankey` and `funnel` with `orientation: 'v'`; three or more axes on one side (`position`, `anchor: 'free'`), `matches`, `rangebreaks`, `multicategory`; a log radial axis; Plotly's `histogram2dcontour`, `icicle`, `funnelarea`; `textangle`, `insidetextorientation`; Chart.js's time `displayFormats`, `barThickness`, `borderRadius`, a second pie dataset. Each is reported as ignored or stops with what is drawn.
     - **Looked at in Chrome first, then in the app** (phase 4, below, which drew all 74 in the Learn check and changed what the app showed wrong). The node test's bounds and overlap checks (at two glyph widths) remain the guard outside the app.
4. **For the agent:** the reference in topics, the lints and film strips, the prompts; checks that draw every example in the reference. **Built November 9, 2026, in the app.** What agents read is `visual_format` itself, cut from [the format's reference](learn-explainer-format.md) and [the visual reference](learn-visual-reference.md) (the core and the cookbook); the tools are in [native-chat.md → Visuals in replies](native-chat.md#visuals-in-replies), the advice and the film strips in [the native view's → Agents' view](learn-explainer-native.md#agents-view). Where it settled differently from [For the agent](#for-the-agent) above:
   - **Only the app.** Macklin's scope rule held: the examples are drawn by the app (and, for errors, in Node); nothing compares two hosts, and the browser runtime got nothing.
   - **The reference is two documents cut by headings** (`native/crates/learn/src/explainer/reference.rs`). The format's reference was reordered so that each topic is whole `##` sections: `page` is "Text and layout" (with Diagrams and Inline SVG under it) and "Figures" (with Controls, Parts beside the drawing, State and time, Your own components, What the format can't do); `shapes`, `colour`, `interaction` (Pointer handlers), `motion`, `layout`, `charts`, `kits` (Components in the drawing) and `3d` are a section each. The core's own sections and the cookbook (`examples`) are a sibling document, `docs/learn-visual-reference.md`, with the format's "What each part mimics" table set among the core's. The topic index is a table in that document, held to the code's list by a test.
   - **Sizes** (words): the core 2,625; `page` 2,469, `shapes` 954, `colour` 385, `interaction` 229, `motion` 1,056, `layout` 365, `charts` 3,128, `kits` 2,556, `3d` 1,087, `examples` 4,833. The format's reference whole is 14,509.
   - **Examples are tagged, not guessed.** A code block is ```` ```html example ````, ```` ```js example ```` (whole visuals) or ```` ```js fragment ````; a block with no tag fails `cargo test -p learn`. 35 examples (6 in the core, 19 in the cookbook, 10 in the topics), 38 figure programs. Each passes the format's check (`cargo test -p learn`), runs in Node with every control worked and every handler called (`scripts/learn/explainer_reference.test.mjs`), and is drawn by `html_preview`'s own path in the Learn check with no problem and no layout advice.
   - **Nine lints, not six:** text overflowing its box, text in a turned group and a mostly empty drawing joined the list; the contrast lint also asks that a shape be near in hue to what is behind it. What each keeps quiet about, and what the fixtures taught, is in the native view's document.
   - **Text stays level in the app.** The pictures showed that text in a turned group is drawn level (gpui doesn't turn text), which nothing had said: the reference says so now, a lint reports it, and the charts stopped turning tick labels (names too long for their slots wrap, else sit on two rows, cut; `tickangle` asks for that room).
   - **Film strips move the engine's clock** (`FigureEngine::skip`) instead of waiting: a timeline with a track is set to each moment, one without is started and skipped to it, a stepper is clicked through six steps past each transition, and a scene is dragged a fifth of its height (72°), then up. A play control's frame carries `duration` for it. A figure animated only by a button or a timer has no strip.
   - **A chart's tooltip no longer draws the chart again.** In the app a pointer's move over a chart of 4 × 2,000 points in a figure that draws again cost a median of 79.1 ms (the worst 86.4; Node had said 26): every move ran the page's draw function, and so the whole chart. A module's hover handler marked `still` (`hover.still = true`, kept through a view's wrapper) now tells the core that it changed the shapes it placed in place, and the frame is given again without the draw function running: 5.3–5.6 ms (the worst 12.9–19.3). The core tells a shape the pointer left by its handler of the newest draw, since the hovering one may be an older draw's.
   - **Fixed from the app's pictures** (all 74 charts, the samplers and the 35 examples were looked at): tick labels (above); a contour line's label takes ink where its level's colour can't be read on the card (`env.readable`); a box plot's points stay inside the plot (they sat on the axis's labels); `f.polar`'s labels are 11 pt (its ring labels were 9); `f.grid` counts its `titles` when rows or columns is left out (four titles and `columns: 2` drew one row); the format's own layered-graph example was cramped and is another graph.
   - **Seen and left:** edge labels of a dense layered graph and of a state machine sit close to their arrows (legible; the layout doesn't yet keep labels clear of other edges); Viridis's dark end is dim on a dark card (a bubble or dot near the scale's low end; the scale is Plotly's own colours by design); a time axis's leader lines can cross a span's label.
   - **The prompts:** the tutor's "Visual grounding in your replies" names which picture suits which idea, asks for variety and for something to move or play, keeps 3D for space, and reads the reference by topic. The explainer writer's prompt no longer carries the whole reference (about 14,000 words): it has the file's shape, the core and the topic `page` (8,600 words in all, with its other instructions), and reads the other topics with `visual_format`, which Learn's agents are offered like any chat's (`Category::offered_in`). The reviewers look for the advice, for stills where something should move, and for one kind of picture used for everything.
   - **Not built:** a film strip for a figure animated by a button or a timer alone; lints for an edge label over an edge or a shape over text; a lint's own check in a light theme (the advice is computed in whatever theme the app is in).

## From the first real use (November 9, 2026)

The library's first real use, the day it was built, by the Learn tutor. What it showed was wrong, what changed, and what wasn't built.

**The case.** A learner asked why `T.sum((1, 2), keepdim=True)` is right for a `(Y, Q, A)` tensor, "with a visual", then "can you make a 3D visual". The tutor read the reference's core and the topic `page`, never `kits` or `shapes`, and made two visuals (kept as written: `native/crates/learn/explainer/fixtures/case-tensor-2d-faulty.html` and `case-tensor-3d-faulty.html`).

- **The flat one** was 24 `f.rect` and `f.text` placed by hand. `f.rect`'s 8-point corners, packed edge to edge, read as "a blob of cells" (Macklin): notches where four corners met, doubled borders. Its first preview failed on a `transform` style key (SVG's habit) and two overlapping labels. Nothing moved.
- **The 3D one** was a block of blank cubes: the counts were gone. Its `f.label3d` labels were drawn over the picture whatever was in front of them, with no backing, so they sat on cubes and, after a turn, inside the block. Its end state was two small cubes in an empty 640 × 360 drawing. The tutor previewed a second time only to see the slider at 1 (changed the default, previewed, changed it back). No advice said anything, the film strip showed the labels on the cubes, and the tutor shipped it.

**What changed.**

1. **`f.tensor`** (`kits.js`), in **NumPy**'s words: `f.tensor(data, { shape, names, reduce: { axis, keepdims, op, progress }, broadcast, highlight, format, colorscale, layout, cell, x, y, key, transition })`. A 1-D to 4-D array as a grid of square cells, each value in its cell; a 3-D one as slabs set obliquely, each clear of the others so no value is hidden (2.5-D, drawn with the 2D shapes, not a scene); each axis along its edge with its indices, name, length and number; the shape as NumPy prints it. Cells are fills with no stroke, one hairline lies between neighbours, and the outer edge alone is coloured: the slab's, or with `reduce` each group's, so a group reads as one region. `progress` slides each group's cells along the reduced axes into its result, leaving the array's outline in dashes; `broadcast` stretches each result back over its cells. It gives back `shape`, `result` (nested as NumPy returns it), `resultShape`, `cell(i, j, k)`, `resultCell(…)`, `groups` and its boxes. Cells are 44 (or what the widest value needs), brought down to fit the drawing from 2 × 2 to 4 × 6 × 8 (14-point cells at 640 wide); values that don't fit at 10 pt are left out with a problem that says so, and an array that can't fit at 8-point cells says what it needs. Where it settled differently from the brief's sketch: no top-level `axis` or `groupBy` (`reduce` at `progress: 0` is the grouping), `keepdims` is false unless given (NumPy's default), and PyTorch's `dim` and `keepdim` are read.
2. **One rule for corners** (`kits.js`, `core.js`): boxes that touch are square with one line between them, a box that stands alone is rounded. `f.cells` with no gap, `f.chips` with no gap, a graph's plain boxes in a row or grid with no gap, `f.matrix`'s and `f.table`'s highlights that touch each other, and `f.timeAxis`'s spans that meet end to end are now square (`touching`); `f.stack`, `f.queue`, `f.linkedList` and `f.sequence` already stood apart and are as they were.
3. **Labels that belong to the scene** (`scene3d.js`, `native/crates/scene3d`, `explainer/scene.rs`, `paint.rs`). `f.label3d(point, text, { occlude, plate })`: a backing of the card's colour at 85% (`plate`, on by default; no blur, no glow), and `occlude` (on by default) **fades the label to a quarter** where geometry is in front of its point. Fading was chosen over hiding for labels: an axis's name behind the block still says an axis is there, and nothing pops as the scene turns; `occlude: 'hide'` hides, and text on meshes always hides (a number showing through the cube in front of it reads as that cube's). A point inside a mesh, as its middle, isn't hidden by that mesh. Labels are kept inside the drawing, slide outwards off the values written on meshes, and never overlap: of two that would, the farther moves up or down, else is left out (three or more left out is a problem). The answer comes from the depth buffer of the very picture shown (`Renderer::render_probed`), so a label and its scene are of one frame; the frame's side is in [the native view's](learn-explainer-native.md) "Labels that belong to a scene".
4. **Text on a mesh.** `THREE.SpriteText` is **three-spritetext**'s sprite (`text`, `textHeight`, `color`, `backgroundColor`, `fontWeight`, `material.depthTest`): of what a Three.js writer reaches for, `Sprite` wants a canvas texture, `TextGeometry` a font file and `CSS2DObject` a DOM element, and three-spritetext is the one that takes a string. `f.faceText(mesh, text, { face, size, color })` is the short way to a value on a mesh: on the face turned most to the camera that can be seen (`'front'`, up to three faces offered to the host, each yielding to the better one) or on a named face, sized to fit the face as the camera sees it (10 to 30 as shown), left out where the face is too thin, in ink or the background, whichever reads on the mesh's colour. **Text stays camera-facing**: `paint.rs` draws every text level (gpui shapes and paints lines of glyphs with no transform; a text in a turned group is moved, not turned, which the layout advice already says), so text in the plane of a face would need a glyph rasterizer, and none was built.
5. **Framing.** `f.fit(camera, scene | object | box | points, { margin })` frames by the box's corners, keeping the way the camera looks; Three.js's own idiom (`new THREE.Box3().setFromObject(object)`, `getSize`, `getCenter`, the distance from `fov`, `controls.target.copy(center)`, `controls.update()`) runs as written, and `Box3.getBoundingSphere` and `THREE.Sphere` were added for its other form. `f.three({ fit: true })` frames before every render and eases to a change (110 ms time constant; at once under reduced motion), with zooming off. Coincident opaque surfaces no longer fight: the object later in the scene is drawn (a per-sample owner beside the depth buffer; both rasterizers, still byte for byte the same on the parity scenes).
6. **The preview sees every state** (`explainer/agent.rs`, `learn/visual_tools.rs`). Each figure's other states are pictured unasked (a choice's other options, a slider's ends and middle, a toggle the other way), the advice is given for every state pictured, each piece once with its state, and `set` pictures one named state. `frames` strips are looked at the same way, at each moment and each angle.
7. **Advice that sees 3D and grids** (`explainer/lint.rs`): a 3D scene whose objects fill little of its viewport; rounded boxes that touch; a grid of boxes with text placed by hand. A label hidden behind a scene's geometry counts as hidden. Kit-drawn boxes are marked (`by`) and passed over. The five fixture pages and every reference example, in every state, stayed quiet but one: the format's own first figure put its handle outside the drawing on its second choice (`exp` on axes made for `tanh`), which the states found and which is fixed.
8. **Habits answered.** Taken as written, where a familiar spelling is unambiguous: the canvas's `fillStyle`, `strokeStyle`, `lineWidth`, `lineCap`, `lineJoin`, `globalAlpha`; CSS's `border-radius`, `text-align`, `color` on a text or label, a `font` shorthand, sizes as `'12px'`, `text-anchor: 'center'`; SVG's `dx` and `dy` on a text or label, `transform: '…'` as a string on a group, `viewBox: '0 0 w h'` as a figure's size, `alignment-baseline`. (`f.label3d`'s `dx` and `dy` were already read: the tutor's `dy: 5` did move its totals down 5.) Told the format's way instead: `transform`, `rotate`, `style`, `class`, `text-decoration`, `background`, `border`, `filter` and shadows, `clip-path`, `id`, `onclick` and its kin, `z-index`, `x`/`y`/`width`/`r`/`d`… as style keys, `color` on a shape; `x`, `y`, `fill`, `stroke` and `class` on a group; `font-weight` on a label; `title`, `margin`, `background` as figure options; `f.ctx`, `f.fillRect`, `f.beginPath`, `f.fillText`, `f.translate`, `f.svg`, `f.append`, `f.select` and the canvas's state set as properties (`f.fillStyle = …`); `f.grid` given an array; `THREE.Sprite`, `CanvasTexture`, `CSS2DObject`, `TextGeometry`, `FontLoader`; and the globals `THREE`, `gsap`, `Plotly`, `Chart`, `d3`, `OrbitControls` (the app's host only).
9. **The reference and the prompts.** The picker has a row for arrays and tensors; the core says a kit comes before boxes by hand, gives each control's call (so one figure doesn't need the topic `page`, which is why the tutor read it), and says the picture is the test, with what to reject; the index says which topics to read before drawing by hand. `shapes` has the corner rule and the spellings taken; `kits` has `f.tensor` with the case as its worked example; `3d` has labels, text on meshes, framing and "keep the data visible"; the cookbook has the case twice, flat and as a block of cubes. The tutor's, the explainer writer's and the experience reviewer's prompts and the App paragraph carry the same reject list.

**The case again.** Written from the reference alone, the flat visual is `f.tensor` with a choice of `sum((1, 2))`, `sum((2, 0))` and `sum(2)` and one timeline that pools, then broadcasts back; the 3D one is a block of cubes with `f.faceText` values, `f.label3d` axis names and `fit`. Both were clean on their first preview, in every state. The 2.5-D picture is the better one for an array (every number at once); the block hides the values behind its front slab until it is turned, which the `3d` topic says.

**Measured** (the check's build on the M3 Max).
- `html_preview` with its states: 0.7 s for the tutor's flat visual (two more states), 1.3 s for its block of cubes with `frames` (four states and two angles), 1.0 s and 1.8 s for the two the reference teaches, with `frames`.
- An orbit's move on the 3D sampler, handled, rendered and painted: median 4.3 ms (3.6 to 4.4 before). The depth query adds nothing that can be measured: the rasterizer's bench at 1,280 × 720 draws a sphere of 49,728 triangles in 1.85 ms without probes and 1.86 ms with 64, and at rest in 4.92 and 4.88 ms.
- Sizes (words): the core 2,941 (2,625 before; its limit is now 2,950); `shapes` 1,131, `kits` 3,424, `3d` 1,596, `examples` 5,731; the format's reference whole 16,378.
- Checks: the Learn check whole 505 pass, 0 fail (`visuals.rs` 53, of which `first_use` 19); `NOTOLIBRA_CHAT_TEST=visuals` 23 and 0; in Node the engine 16, kits 57, motion 30, charts 256, the reference 76, the browser host 13, the 3D module 33 (and 33 with `--stub`), parity the same bytes on all five scenes; `cargo test -p learn` 207, `-p scene3d` 23.

**Not built.**
- Advice for meshes that run through each other.
- Text in the plane of a face (above).
- The browser runtime draws none of this (Macklin's scope rule): `browser.js` ignores a group's `probe` and a rect's `by`.
- `f.label3d` in a figure that draws only in setup still doesn't follow a turn (`THREE.SpriteText` and `f.faceText` do).
- A preview's states are one control away from the state first pictured, not every combination; `set` reaches the rest.

### Turning a block of cubes (November 10, 2026)

Macklin, on a block a tutor made with the new pieces (`fit`, `f.faceText` on 24 cubes, eight `f.label3d`s; kept as `fixtures/case-tensor-3d-block.html`): "the 3D is laggy whenever I drag/move the camera, and the camera weirdly zooms in at certain angles". Measured in the app, a drag's move cost 29.6 ms (the scene's picture 1.2 ms of it; the figure's script in QuickJS the rest) and one move in five wasn't drawn; the camera's distance went from 12.7 to 10.8 over a turn.

- **The zoom.** `fit: true` framed the scene's box as seen from where the camera was, every render, so a long block seen end on brought the camera nearer. It is now framed along the way the camera first looked: turning keeps the distance, and only a change in what the scene holds moves it (eased, as before). Across a whole turn the block reaches at most 88% of the way to the view's edge. `f.fit` called once still frames from where the camera is. The preview's turned pictures no longer get the "mostly empty" advice (framing is the page's, judged as the scene opens); an empty view still is.
- **The lag.** A drag in a figure with a draw function laid the scene and its text out twice (the orbit's handler followed the camera, then the draw rendered again: `kit.draws()` now says when the handler can leave it to the draw); the easing toward a framing that changed with every angle drew more frames on top; `f.faceText` allocated and projected through `f.project` (which updates the camera's matrices each call) for all six faces of every cube, and measured its text through the host twice a face (widths are now measured once a text and scaled). A move now costs 6.5–6.6 ms, every move drawn (the script 3.3 ms of it).
- **Checks.** The Learn check's 3D part turns the block through the window (`tensor_block`; `NOTOLIBRA_LEARN_ONLY=3d-block` alone): its distance within 1% over a turn and a move at most 8 ms. `scene3d_test.mjs` turns a long box under `fit` and asks the same distance after each of 40 moves with no easing; its framing test now fails when the figure it draws in stops (an assertion inside a figure's setup had been caught by the engine and passed).

- **Numbers through the gaps** (the same day, from Macklin's picture of a "2" between the front slab's cubes). A face's text was shown when the middle of its face was seen, so a back cube's number showed through a gap narrower than the number. A face's text now also asks about eight points across the part of the face it covers (a probe's `also`: `scene.rs` shows the group only where all of them are seen), so text on a face that is partly hidden stays hidden. With `NOTOLIBRA_LEARN_BLOCK_SHOTS=1` the block check pictures each angle it turns to (`explainer-3d-block-turned-<n>`).
- **Labels that danced** (the same day: "the dimension labels 'dance' as i try to reposition the camera … it should be tuned to look more natural"). A label kept off the scene's text (the numbers on the cubes) by searching for a clear place anew every draw, from its home, so as numbers came and went under it, it hopped up to 156 points in a frame. Now (`label3d` in `scene3d.js`) it stays home while home is clear, stays where it was while that is clear (and comes home only once home is clear by 4 points, so it doesn't hop back and forth across an edge), and otherwise takes the clear place nearest where it is; it moves for a number only when it would cover more than a fifth of it; and it glides to a new place (eased, 140 ms) in a figure that draws again. In a scripted turn of the tutor's block (400 moves, five labels), frames where a label's offset from its point changed by more than 8 points fell from 205 to 42, and the largest change in a frame from 156 to 39 points (`kit.animate`'s function may return `'wait'`: the glide's frames aren't drawn twice while a drag draws the figure anyway). A drag's move: median 7.5 ms (the check's limit is 8).
