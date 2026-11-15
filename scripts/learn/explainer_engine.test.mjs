#!/usr/bin/env node
// The figure engine alone (core.js and its modules, as build_runtime.py
// orders them), run with a stub host: the colour maths, the `f` Proxy's
// errors, group matrices, and the frame shapes and events version 4 added
// (docs/learn-explainer-native.md, The frame contract).
//
//   node scripts/learn/explainer_engine.test.mjs
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const here = dirname(fileURLToPath(import.meta.url));
const source = execFileSync('python3', [join(here, 'build_runtime.py'), '--engine'], { encoding: 'utf8', maxBuffer: 64 << 20 });

// Values from the engine's own global, compared as the plain data hosts get.
const plain = v => v === undefined ? null : JSON.parse(JSON.stringify(v, (k, x) => x === undefined ? null : x));
const same = (a, b, message) => assert.deepEqual(plain(a), plain(b), message);
let passed = 0;
const failures = [];
function test(name, fn) {
  try { fn(); passed++; } catch (e) { failures.push(`${name}: ${e.message}`); }
}

const HOUSE = {
  blue: '#60a5fa', green: '#4ade80', red: '#f87171', cyan: '#22d3ee', pink: '#f472b6', violet: '#c4b5fd', orange: '#fb923c', yellow: '#facc15',
  ink: '#e5e7eb', muted: '#94a3b8', faint: '#475569', edge: '#334155', line: '#263041', bg: '#0b1120', card: '#131a2a', raised: '#1a2234',
};
const LIGHT = Object.assign({}, HOUSE, { ink: '#111827', bg: '#ffffff', blue: '#2563eb' });

// A fresh engine: its own global, so a test's module stays its own.
function engine(overrides = {}) {
  const sandbox = {};
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox, { filename: 'engine.js' });
  const state = { now: 0, palette: HOUSE, kit: null };
  sandbox.ExplainerCore.extend((f, kit) => { f._kit = kit; state.kit = kit; });
  const host = Object.assign({
    measure: (spans) => ({ width: spans.reduce((a, s) => a + s.t.length * 8, 0), height: 16 }),
    measureHtml: (html, width) => ({ width: width ?? 120, height: 40 }),
    now: () => state.now,
    label: () => null,
    checked: () => null,
    palette: () => state.palette,
  }, overrides);
  const core = sandbox.ExplainerCore.create(host);
  return {
    core, state, Core: sandbox.ExplainerCore,
    mount(options, setup) { const i = core.define(options, setup); return [i, core.mount(i)]; },
  };
}
const flat = shapes => shapes.flatMap(s => s.k === 'group' ? [s, ...flat(s.children)] : [s]);
const find = (frame, k) => flat(frame.shapes).filter(s => s.k === k);
const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255);
// OKLab lightness of an sRGB colour.
function lightness([r, g, b]) {
  const lin = c => c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  const [R, G, B] = [lin(r), lin(g), lin(b)];
  const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B), m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B), s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
  return 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
}

// ---------- colour ----------
test('every hue has a ramp of shades, lightest first, and the plain name is its 400', () => {
  const e = engine();
  e.mount({ width: 100, height: 100 }, () => {});
  const kit = e.state.kit;
  same(e.Core.HUES, ['blue', 'green', 'red', 'cyan', 'pink', 'violet', 'orange', 'yellow']);
  for (const hue of e.Core.HUES) {
    const ramp = e.Core.SHADES.map(s => lightness(kit.rgb(`${hue}-${s}`)));
    for (let i = 1; i < ramp.length; i++) assert.ok(ramp[i] < ramp[i - 1] - 0.005, `${hue}-${e.Core.SHADES[i]} isn't darker than ${hue}-${e.Core.SHADES[i - 1]} (${ramp[i]} vs ${ramp[i - 1]})`);
    same(kit.rgb(`${hue}-400`), kit.rgb(hue), `${hue}-400 is ${hue}`);
    assert.equal(kit.hex(`${hue}-400`), HOUSE[hue]);
    assert.ok(ramp[0] > 0.93 && ramp[ramp.length - 1] < 0.4, `${hue}'s ramp runs from near paper to near ink`);
  }
});
test('a palette name stays a name in the frame; shades and opacity are computed', () => {
  const e = engine();
  const [, fr] = e.mount({ width: 100, height: 100 }, f => {
    f.rect(0, 0, 10, 10, { fill: 'blue', stroke: 'blue-soft' });
    f.rect(0, 0, 10, 10, { fill: 'blue/40', stroke: 'ink/50' });
    f.rect(0, 0, 10, 10, { fill: 'orange', stroke: 'yellow-700' });
    f.rect(0, 0, 10, 10, { fill: 'blue-soft/50', stroke: 'none' });
  });
  const [a, b, c, d] = find(fr, 'rect');
  same([a.s.fill, a.s.stroke], ['blue', 'blue-soft']);
  same([b.s.fill, b.s.stroke], ['#60a5fa66', '#e5e7eb80']);
  assert.equal(c.s.fill, 'orange');
  assert.match(c.s.stroke, /^#[0-9a-f]{6}$/);
  assert.equal(d.s.fill, '#60a5fa14');
  same(fr.problems, []);
});
test('f.scale runs from its first stop to its last, clamped', () => {
  const e = engine();
  let out;
  const [, fr] = e.mount({ width: 100, height: 100 }, f => {
    const own = f.scale([[0, 'blue'], [0.5, 'bg'], [1, 'red']], [0, 10]);
    const viridis = f.scale('Viridis'), blues = f.scale('blues', [-1, 1]);
    out = { lo: own(0), mid: own(5), hi: own(10), under: own(-99), over: own(99), nan: own(NaN), v0: viridis(0), v1: viridis(1), b0: blues(-1), b1: blues(1), domain: own.domain };
    // A colour a scale gave is a colour a style takes.
    f.rect(0, 0, 10, 10, { fill: own(2.5) });
  });
  same([out.lo, out.mid, out.hi], [HOUSE.blue, HOUSE.bg, HOUSE.red]);
  same([out.under, out.over, out.nan], [HOUSE.blue, HOUSE.red, 'none']);
  same([out.v0, out.v1], ['#440154', '#fde725']);
  same([out.b0, out.b1], [HOUSE.bg, HOUSE.blue]);
  same(Array.from(out.domain), [0, 10]);
  same(fr.problems, []);
  assert.match(find(fr, 'rect')[0].s.fill, /^#[0-9a-f]{6}$/);
});
test('an unknown scale, colour, style key and font each name what the format has', () => {
  const e = engine();
  const [, fr] = e.mount({ width: 100, height: 100 }, f => {
    f.rect(0, 0, 1, 1, { fill: 'bleu', strokeWidht: 2 });
    f.rect(0, 0, 1, 1, { fill: '#ff0000' });
    f.text(0, 0, 'x', { 'font-family': 'arial' });
    f.group({ rotat: 3 }, () => {});
  });
  const has = s => assert.ok(fr.problems.some(p => p.includes(s)), `${s} in ${JSON.stringify(fr.problems)}`);
  has('fill "bleu" isn\'t a colour of the palette; nearest: blue');
  has('"strokeWidht" isn\'t a style the format has; nearest: stroke-width');
  has('fill "#ff0000" isn\'t a colour of the palette');
  has('font-family "arial" isn\'t mono, sans or serif');
  has('"rotat" isn\'t something a group takes; nearest: rotate');
  const [, bad] = engine().mount({}, f => { f.scale('Viridos'); });
  assert.match(bad.error, /"Viridos" isn't a colour scale the format has; nearest: Viridis/);
});
test('gradients and hatching are paints with computed stops', () => {
  const e = engine();
  const [, fr] = e.mount({ width: 100, height: 100 }, f => {
    const g = f.linearGradient({ x1: 0, y1: 0, x2: 0, y2: 1, stops: [[0, 'blue'], [1, 'violet/0']] });
    f.rect(0, 0, 50, 50, { fill: g, stroke: f.hatch({ angle: 30, gap: 5 }) });
    f.circle(50, 50, 20, { fill: f.radialGradient({ stops: [['0%', 'yellow-200'], ['100%', 'orange']], units: 'userSpaceOnUse', cx: 50, cy: 50, r: 20 }), shadow: true });
  });
  const rect = find(fr, 'rect')[0], circle = find(fr, 'circle')[0];
  same(rect.s.fill, { k: 'linear', x1: 0, y1: 0, x2: 0, y2: 1, units: 'box', stops: [[0, '#60a5faff'], [1, '#c4b5fd00']] });
  same(rect.s.stroke, { k: 'hatch', angle: 30, gap: 5, stroke: '#94a3b8ff', width: 1 });
  assert.equal(circle.s.fill.k, 'radial');
  same([circle.s.fill.units, circle.s.fill.cx, circle.s.fill.r, circle.s.fill.stops[1]], ['user', 50, 20, [1, '#fb923cff']]);
  assert.equal(circle.s.shadow, true);
  same(fr.problems, []);
});
test('a theme change recolours on the next draw, and a static figure in place', () => {
  const e = engine();
  const [live] = e.mount({ width: 100, height: 100 }, f => () => { f.rect(0, 0, 1, 1, { fill: 'blue/50', stroke: f.linearGradient({ stops: [[0, 'ink'], [1, 'bg']] }) }); });
  const [fixed, first] = e.mount({ width: 100, height: 100 }, f => { f.rect(0, 0, 1, 1, { fill: 'blue-700' }); f.text(0, 0, ['a', ['b', { fill: 'ink/50' }]]); f.image(0, 0, 2, 1, { data: [[0, 1]], scale: 'Greys' }); });
  const before = find(first, 'image')[0].pixels.rgba;
  const shade = find(first, 'rect')[0].s.fill;
  assert.equal(e.core.event(fixed, { k: 'redraw' }), null, 'nothing changed: a static figure gives no frame');
  e.state.palette = LIGHT;
  const a = e.core.event(live, { k: 'redraw' }), b = e.core.event(fixed, { k: 'redraw' });
  assert.equal(find(a, 'rect')[0].s.fill, '#2563eb80');
  same(find(a, 'rect')[0].s.stroke.stops, [[0, '#111827ff'], [1, '#ffffffff']]);
  assert.notEqual(find(b, 'rect')[0].s.fill, shade, 'the static figure\'s shade follows the theme');
  assert.equal(find(b, 'text')[0].spans[1].fill, '#11182780');
  assert.notEqual(find(b, 'image')[0].pixels.rgba, before);
});

// ---------- the Proxy ----------
test('a method f doesn\'t have names the nearest and its topic', () => {
  const e = engine();
  const said = {};
  e.mount({}, f => {
    for (const name of ['heatmap', 'rectangle', 'plott', 'grap', 'lable', 'zzzzzzzz']) { try { f[name]; } catch (err) { said[name] = err.message; } }
    assert.equal(typeof f.rect, 'function');
    assert.equal(f.then, undefined);
    assert.doesNotThrow(() => JSON.stringify({ a: 1, f: f.width }));
  });
  assert.equal(said.heatmap, 'f.heatmap isn\'t in the format; nearest: f.image, f.plot (visual_format topic "charts")');
  // (The kits' f.angle is inside the name too: the nearer, shorter name comes first, and its topic is the one named.)
  assert.equal(said.rectangle, 'f.rectangle isn\'t in the format; nearest: f.rect, f.angle (visual_format topic "shapes")');
  assert.equal(said.plott, 'f.plott isn\'t in the format; nearest: f.plot (visual_format topic "charts")');
  assert.match(said.grap, /^f\.grap isn't in the format; nearest: f\.graph, f\.grid \(visual_format topic "kits"\)$/);
  assert.match(said.lable, /nearest: f\.label/);
  assert.equal(said.zzzzzzzz, 'f.zzzzzzzz isn\'t in the format (visual_format lists what is)');
  const [, fr] = engine().mount({}, f => { f.heatmap([[1]]); });
  assert.match(fr.error, /f\.heatmap isn't in the format/);
});

test('habits from SVG, CSS and the canvas: the unambiguous ones are taken, the rest are told the format\'s way', () => {
  const e = engine();
  const said = {};
  const [, fr] = e.mount({ viewBox: '0 0 400 200', title: 'A title', colour: 1 }, f => {
    // Taken as written: the canvas's and CSS's names for a style key, px, CSS's font shorthand, dx and dy on a text, CSS's text-align.
    f.rect(10, 10, 80, 40, { fillStyle: 'blue', strokeStyle: 'ink', lineWidth: '3px', borderRadius: 0 });
    f.text(100, 50, 'shifted', { dx: 5, dy: -10, font: 'italic bold 18px sans-serif', textAlign: 'center', color: 'orange' });
    f.group({ transform: 'translate(10 20) scale(2)' }, () => f.circle(0, 0, 5));
    f.label(20, 20, 'a <b>label</b>', { dx: 4, dy: 6, color: 'muted', 'text-anchor': 'middle' });
    // Told the format's way.
    f.rect(0, 0, 10, 10, { transform: 'rotate(45)', style: 'fill: red', class: 'box', 'text-decoration': 'underline', x: 4, color: 'red', onclick: () => {} });
    f.group({ x: 10, fill: 'blue' }, () => {});
    f.label(0, 0, 'x', { 'font-weight': 700 });
    for (const name of ['ctx', 'fillRect', 'beginPath', 'fillText', 'translate', 'append', 'svg', 'fillStyle']) { try { f[name]; } catch (err) { said[name] = err.message; } }
    try { f.lineWidth = 2; } catch (err) { said.set = err.message; }
    try { f.grid([[1, 2], [3, 4]]); } catch (err) { said.grid = err.message; }
  });
  assert.equal(fr.error, null, fr.error);
  assert.equal(fr.width, 400); assert.equal(fr.height, 200);
  const rect = find(fr, 'rect')[0], text = find(fr, 'text')[0], group = find(fr, 'group')[0], label = find(fr, 'label')[0];
  const eq = (a, b) => assert.equal(JSON.stringify(a), JSON.stringify(b));
  eq([rect.s.fill, rect.s.stroke, rect.s.width, rect.s.rx], ['blue', 'ink', 3, 0]);
  eq([text.x, text.y, text.s.size, text.s.weight, text.s.style, text.s.font, text.s.anchor, text.s.fill], [105, 40, 18, 700, 'italic', 'sans', 'middle', 'orange']);
  eq(group.matrix, [2, 0, 0, 2, 10, 20]);
  eq([label.x, label.y, label.fill, label.anchor], [24, 26, 'muted', [0.5, 0]]);
  const problems = fr.problems.join('\n');
  for (const pattern of [
    /"transform" isn't a style key here: wrap the shape in f\.group\(\{ rotate: deg \| \[deg, cx, cy\], translate: \[x, y\], scale \}, \(\) => \{ … \}\) \(visual_format topic "shapes"\)/,
    /"style" isn't a style key here: write its declarations as keys/, /"class" isn't a style key here: shapes take no classes/, /"text-decoration" isn't a style key here: text in a drawing isn't underlined/,
    /"x" isn't a style key here: is one of the shape's arguments/, /"color" isn't a style key here: a shape has two colours: fill \(its inside\) and stroke/, /"onclick" isn't a style key here: pointer handlers are click/,
    /"x" isn't something a group takes: a group is moved with translate: \[x, y\]/, /"fill" isn't something a group takes: a group passes no style down/, /"font-weight" isn't something a label takes: a label is styled in its HTML/,
    /"title" isn't a figure option: a figure's words are its <figcaption>/, /"colour" isn't a figure option/,
  ]) assert.match(problems, pattern);
  assert.equal(fr.problems.length, 12, problems);
  assert.match(said.ctx, /^f\.ctx isn't in the format: there is no canvas context: f's own calls draw \(f\.rect, f\.circle, f\.path, f\.text\) \(visual_format topic "shapes"\)$/);
  assert.match(said.fillRect, /f\.rect\(x, y, w, h, \{ fill, stroke, rx \}\)/); assert.match(said.beginPath, /a path is one call: f\.path/); assert.match(said.fillText, /f\.text\(x, y, content/);
  assert.match(said.translate, /f\.group\(\{ translate: \[x, y\], rotate: deg, scale \}/); assert.match(said.append, /there is no DOM or SVG tree/); assert.match(said.svg, /f\.group is <g>/);
  assert.match(said.fillStyle, /there is no canvas state, and a style goes on each shape, as fill/); assert.match(said.set, /f\.lineWidth isn't in the format.*'stroke-width'/);
  assert.match(said.grid, /a grid of numbers is f\.matrix\(rows\), f\.tensor\(data\) or f\.cells\(values\)/);
  // A viewBox that doesn't start at the origin is a view's, not the figure's.
  const [, off] = engine().mount({ viewBox: '10 10 100 100' }, f => { f.rect(0, 0, 10, 10); });
  assert.match(off.problems.join(), /f\.view\(\{ viewBox: \[x, y, w, h\] \}/);
});

test('a box a kit draws says so, and one a page places doesn\'t', () => {
  const [, fr] = engine().mount({ width: 400, height: 200 }, f => { f.rect(0, 0, 10, 10); f.chips(10, 40, ['a', 'b']); f.cells([1, 2, 3], { y: 100 }); });
  const rects = find(fr, 'rect');
  assert.equal(rects.map(r => r.by || '-').join(' '), '- chips chips cells cells cells');
});

// ---------- shapes ----------
const near = (a, b) => a.length === b.length && a.every((v, i) => Math.abs(v - b[i]) < 1e-5);
test('a group\'s transform is one matrix, in SVG\'s order', () => {
  const e = engine();
  const [, fr] = e.mount({ width: 100, height: 100 }, f => {
    f.group({}, () => {});
    f.group({ translate: [10, 20] }, () => {});
    f.group({ translate: [10, 20], scale: 2, rotate: 90 }, () => {});
    f.group({ rotate: [90, 5, 5] }, () => {});
    f.group({ scale: [2, 3], skewX: 45 }, () => {});
    f.group({ matrix: [1, 0, 0, 1, 7, 8], translate: [1, 1], opacity: 0.5, clip: { rect: [0, 0, 10, 10, 2] } }, () => { f.rect(0, 0, 1, 1); });
    f.group(() => { f.rect(0, 0, 1, 1); });
  });
  const g = find(fr, 'group');
  assert.equal(g[0].matrix, null);
  assert.ok(near(g[1].matrix, [1, 0, 0, 1, 10, 20]));
  // translate(10 20) scale(2) rotate(90): a point (1, 0) goes to (10, 22).
  assert.ok(near(g[2].matrix, [0, 2, -2, 0, 10, 20]), JSON.stringify(g[2].matrix));
  assert.ok(near(g[3].matrix, [0, 1, -1, 0, 10, 0]), JSON.stringify(g[3].matrix));
  assert.ok(near(g[4].matrix, [2, 0, 2, 3, 0, 0]), JSON.stringify(g[4].matrix));
  assert.ok(near(g[5].matrix, [1, 0, 0, 1, 8, 9]));
  same([g[5].opacity, g[5].clip, g[5].children.length], [0.5, { rect: [0, 0, 10, 10, 2] }, 1]);
  same([g[6].matrix, g[6].clip, g[6].children.length], [null, null, 1]);
  assert.ok(!('transform' in g[1]), 'version 3\'s transform object is gone');
  same(fr.problems, []);
});
test('markers are drawn from shapes, the line short of an arrowhead\'s point', () => {
  const e = engine();
  const [, fr] = e.mount({ width: 200, height: 100 }, f => {
    f.line(0, 50, 100, 50, { 'marker-end': 'arrow', 'marker-start': 'dot', stroke: 'blue' });
    f.polyline([[0, 0], [10, 0], [10, 40]], { markerEnd: 'bar' });
    f.path('M10,10 C40,10 60,40 90,40', { 'marker-end': 'arrow', 'marker-start': 'arrow' });
    f.path('M0 0 h 20 v 20', { 'marker-end': 'arrow' });
    f.rect(0, 0, 1, 1, { 'marker-end': 'arrow' });
  });
  const [line, poly, curve, steps] = fr.shapes;
  same(line.children.map(c => c.k), ['polygon', 'circle', 'line']);
  same(line.children[0].points[0], [100, 50]);
  assert.equal(line.children[0].s.fill, 'blue');
  assert.equal(line.children[2].x2, 100 - (8 + 3 * 2 - 1));
  same([line.children[1].cx, line.children[2].x1], [0, 0]);
  same(poly.children.map(c => c.k), ['line', 'polyline']);
  same([poly.children[0].y1, poly.children[0].y2], [40, 40]);
  same(curve.children.map(c => c.k), ['polygon', 'polygon', 'path']);
  same(curve.children[0].points[0], [90, 40]);
  same(curve.children[1].points[0], [10, 10]);
  assert.match(curve.children[2].d, /^M23,10C40,10 60,40 77,40$/);
  assert.equal(steps.children[1].d, 'M0,0L20,0L20,7');
  assert.ok(fr.problems.some(p => p.includes('go on a line, a polyline or a path')));
  assert.ok(!JSON.stringify(fr.shapes).includes('marker'), 'markers never reach a frame');
});
test('an image carries its pixels, a label its HTML, a textbox its lines', () => {
  const e = engine();
  let box, height;
  const [, fr] = e.mount({ width: 200, height: 100 }, f => {
    f.image(0, 0, 40, 20, { data: [[0, 1], [0.5, null]], scale: f.scale([[0, 'bg'], [1, 'ink']]) });
    f.image(0, 0, 10, 10, { rgba: new Uint8ClampedArray([255, 0, 0, 255, 0, 0, 255, 128]), width: 2, height: 1 }, { opacity: 0.5 });
    f.image(0, 0, 10, 10, 'Pictures/cat.png', { 'image-rendering': 'pixelated', title: 'A cat' });
    box = f.label(100, 50, 'the <b class="blue">slope</b> $m$', { width: 80, anchor: 'center', fill: 'muted' });
    f.label(100, 50, 'above', { place: 'above' });
    height = f.textbox(0, 20, 64, 'one two three four five', { 'font-size': 10 });
    f.text(5, 50, 'mid', { 'dominant-baseline': 'middle', 'font-size': 10, 'letter-spacing': 2 });
  });
  const [grid, raw, file] = find(fr, 'image');
  const bytes = Buffer.from(grid.pixels.rgba, 'base64');
  same([grid.pixels.width, grid.pixels.height, bytes.length, grid.smooth, grid.src], [2, 2, 16, false, null]);
  same([...bytes.subarray(0, 8)], [0x0b, 0x11, 0x20, 255, 0xe5, 0xe7, 0xeb, 255]);
  same([...bytes.subarray(12, 16)], [0, 0, 0, 0], 'a missing cell is clear');
  same([...Buffer.from(raw.pixels.rgba, 'base64')], [255, 0, 0, 255, 0, 0, 255, 128]);
  same([raw.smooth, raw.s.opacity], [true, 0.5]);
  same([file.src, file.pixels, file.smooth, file.title], ['Pictures/cat.png', null, false, 'A cat']);
  const [label, above] = find(fr, 'label');
  same(label, { k: 'label', x: 100, y: 50, width: 80, anchor: [0.5, 0.5], html: 'the <b class="blue">slope</b> $m$', size: 14, fill: 'muted' });
  same(box, { x: 60, y: 30, width: 80, height: 40 });
  same([above.anchor, above.y, above.width], [[0.5, 1], 44, null]);
  const lines = find(fr, 'text').filter(t => t.s.size === 10 && t.spans[0].t !== 'mid').map(t => [t.spans[0].t, t.y]);
  same(lines, [['one two', 20], ['three', 34], ['four', 48], ['five', 62]]);
  assert.equal(height, 56);
  const mid = find(fr, 'text').find(t => t.spans[0].t === 'mid');
  same([mid.y, mid.s.spacing, 'baseline' in mid.s], [53.2, 2, false]);
  same(fr.problems, []);
});

// ---------- interaction ----------
test('click, hover, wheel and title make hit targets, and their events are answered', () => {
  const e = engine();
  const seen = [];
  const [i, fr] = e.mount({ width: 200, height: 100 }, f => {
    let on = false, at = null, zoom = 1;
    return () => {
      f.rect(0, 0, 50, 50, { click: () => { on = !on; seen.push('click'); }, title: 'Press me' });
      f.circle(100, 50, 20, { hover: (x, y) => { at = x == null ? null : [x, y]; seen.push(['hover', x, y]); }, fill: at ? 'blue' : 'raised' });
      f.rect(150, 0, 50, 50, { wheel: (dy, x, y) => { zoom += dy; seen.push(['wheel', dy, x, y]); }, drag: () => {}, click: () => {} });
      f.readout(`${on} ${zoom}`);
    };
  });
  const [a, c, w] = fr.shapes;
  same([typeof a.click, a.title, a.cursor, a.hover], ['string', 'Press me', 'pointer', undefined]);
  same([c.hover, c.cursor], ['v0', undefined]);
  same([typeof w.wheel, typeof w.drag, typeof w.click, w.cursor], ['string', 'string', 'string', 'grab']);
  assert.equal(new Set([a.click, w.wheel, w.drag, w.click]).size, 4);
  const pressed = e.core.event(i, { k: 'press', handle: a.click });
  assert.equal(pressed.readout, 'true 1');
  assert.equal(e.core.event(i, { k: 'press', handle: 'h999' }), null);
  // A hover's id stays the same shape's across draws; leaving tells it (null, null).
  const over = e.core.event(i, { k: 'hover', handle: 'v0', x: 101, y: 52 });
  assert.equal(over.shapes[1].s.fill, 'blue');
  assert.equal(over.shapes[1].hover, 'v0');
  e.core.event(i, { k: 'hover', handle: 'v0', x: 102, y: 52 });
  const left = e.core.event(i, { k: 'hover', handle: null });
  assert.equal(left.shapes[1].s.fill, 'raised');
  assert.equal(e.core.event(i, { k: 'hover', handle: null }), null, 'nothing is hovered: nothing changes');
  const turned = e.core.event(i, { k: 'wheel', handle: left.shapes[2].wheel, dy: 3, x: 160, y: 10 });
  assert.equal(turned.readout, 'true 4');
  same(seen, ['click', ['hover', 101, 52], ['hover', 102, 52], ['hover', null, null], ['wheel', 3, 160, 10]]);
});

// ---------- modules ----------
test('a module adds methods through extend, and its kit draws, animates and keeps buffers', () => {
  const e = engine();
  const ticks = [];
  e.Core.extend((f, kit) => {
    f.star = (x, y, s) => { const [st, handlers] = kit.resolve('polygon', s); return kit.place({ k: 'polygon', points: [[x, y], [x + 4, y + 8], [x - 4, y + 8]], s: st }, handlers); };
    f.spin = () => kit.animate(now => { ticks.push(now); return now < 30; });
    f.mesh = data => kit.buffer(data);
  }, { topic: 'kits' });
  let stop, id, id2;
  const [i, fr] = e.mount({ width: 100, height: 100 }, f => {
    stop = f.spin; id = f.mesh({ positions: [0, 0, 0] }); id2 = f.mesh({ positions: [1, 1, 1] });
    let n = 0;
    return () => { f.star(10, 10, { fill: 'orange-300', click: () => {} }); f.readout(String(n++)); };
  });
  const kit = e.state.kit;
  for (const k of ['place', 'problem', 'rgb', 'hex', 'resolve', 'measure', 'redraw', 'animate', 'buffer', 'host', 'options']) assert.ok(k in kit, `kit.${k}`);
  same(kit.rgb('none'), null);
  same(kit.rgb('blue').map(v => +v.toFixed(3)), [...rgb(HOUSE.blue).map(v => +v.toFixed(3)), 1]);
  same([kit.hex('blue'), kit.hex('none'), kit.hex('blue/50')], ['blue', 'none', '#60a5fa80']);
  same(kit.options, { width: 100, height: 100 });
  assert.ok(fr.shapes[0].k === 'polygon' && typeof fr.shapes[0].click === 'string' && /^#/.test(fr.shapes[0].s.fill));
  assert.notEqual(id, id2);
  same(e.core.buffer(i, id2), { positions: [1, 1, 1] });
  assert.equal(e.core.buffer(i, 'g99'), null);
  // An animation makes the figure animate: its function runs each tick until it says false.
  assert.equal(e.core.animating(i), false);
  assert.equal(e.core.tick(i), null);
  stop();
  same([e.core.animating(i), e.core.pending(i)], [true, true]);
  e.state.now = 16;
  assert.equal(e.core.tick(i).readout, '1');
  e.state.now = 32;
  assert.equal(e.core.tick(i).readout, '2');
  same([ticks, e.core.animating(i)], [[16, 32], false]);
  // kit.redraw draws once on the next tick.
  kit.redraw(); kit.redraw();
  assert.equal(e.core.tick(i).readout, '3');
  assert.equal(e.core.tick(i), null);
  try { e.mount({}, f => { f.sta; }); } catch (err) { assert.fail(err); }
});
test('a module is told where a drag begins; a static figure\'s frame is given again, and coloured again on a theme change', () => {
  const e = engine();
  const log = [];
  let placed = null;
  e.Core.extend((f, kit) => {
    f.knob = () => {
      placed = kit.place({ k: 'rect', x: 0, y: 0, w: 10, h: 10, s: { fill: kit.hex('ink/50') } }, { drag: (x, y) => { log.push(['drag', x, y]); placed.x = x; }, grab: (x, y) => { log.push(['grab', x, y]); } });
      kit.recolour(() => { placed.s.fill = kit.hex('ink/50'); });
    };
  });
  // No draw function: what setup placed stays.
  const [i, fr] = e.mount({ width: 100, height: 100 }, f => { f.knob(); });
  const handle = fr.shapes[0].drag, fill = fr.shapes[0].s.fill;
  assert.equal(e.core.event(i, { k: 'grab', handle, x: 3, y: 4 }), null);
  const moved = e.core.event(i, { k: 'drag', handle, x: 9, y: 4 });
  same(log, [['grab', 3, 4], ['drag', 9, 4]]);
  assert.equal(moved.shapes[0].x, 9, 'a shape changed in place is in the event\'s frame');
  // kit.redraw, outside an event: the next tick gives the frame, once.
  same([e.core.animating(i), e.core.pending(i)], [false, false]);
  placed.y = 5; e.state.kit.redraw();
  same([e.core.animating(i), e.core.pending(i)], [true, true]);
  assert.equal(e.core.tick(i).shapes[0].y, 5);
  same([e.core.animating(i), e.core.tick(i)], [false, null]);
  // A theme change: the module's colours are put right in place, and the frame given again.
  e.state.palette = LIGHT;
  const again = e.core.event(i, { k: 'redraw' });
  assert.ok(again && /^#[0-9a-f]{8}$/.test(again.shapes[0].s.fill) && again.shapes[0].s.fill !== fill, `${fill} → ${again && again.shapes[0].s.fill}`);
  assert.equal(e.core.event(i, { k: 'redraw' }), null);
});
test('version 3\'s figures make the frames they made', () => {
  const e = engine();
  const [i, fr] = e.mount({ width: 300, height: 200, controls: 'above' }, f => {
    const s = f.slider('x', { min: 0, max: 10, step: 1, value: 3 });
    return () => {
      f.arrow(0, 0, 100, 0, { stroke: 'blue' });
      f.circle(s.value * 10, 50, 7, { fill: 'blue', drag: px => { s.value = px / 10; } });
      f.group({ translate: [5, 5], opacity: 0.5 }, () => f.text(0, 0, ['a', ['b', { fill: 'green' }]], { 'text-anchor': 'middle' }));
      f.graph({ nodes: [{ id: 'a', x: 60, y: 120, label: 'a' }, { id: 'm', op: '×', x: 200, y: 120 }], edges: [['a', 'm']] });
      f.plot([{ x: [1, 2, 3], y: [2, 1, 3], name: 'a', line: { color: '#ffa500' } }, { x: [1, 2, 3], y: [1, 2, 2], name: 'b' }]);
      f.readout(`x = ${s.value}`);
    };
  });
  assert.equal(fr.error, null);
  same(fr.problems, []);
  same([fr.width, fr.height, fr.controlsAbove, fr.readout], [300, 200, true, 'x = 3']);
  same(fr.shapes[0].children.map(c => c.k), ['polygon', 'line']);
  const handle = fr.shapes[1];
  same([handle.cx, handle.cursor, handle.s], [30, 'grab', { fill: 'blue', stroke: 'edge', width: 1.5 }]);
  same(fr.shapes[2].matrix, [1, 0, 0, 1, 5, 5]);
  // A foreign colour lands on the nearest of the eight hues.
  assert.ok(JSON.stringify(fr.shapes).includes('"stroke":"orange"'));
  e.core.event(i, { k: 'grab', handle: handle.drag });
  const moved = e.core.event(i, { k: 'drag', handle: handle.drag, x: 72, y: 0 });
  assert.equal(moved.readout, 'x = 7');
});

console.log(`explainer engine: ${passed} passed, ${failures.length} failed`);
for (const f of failures) console.log(`FAIL ${f}`);
process.exit(failures.length ? 1 : 0);
