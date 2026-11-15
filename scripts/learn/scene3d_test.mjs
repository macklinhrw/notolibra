// Tests of the explainer format's 3D engine module (native/crates/learn/explainer/scene3d.js)
// and, through it, of the browser's rasterizer (scene3d-raster.js).
//
//   node scripts/learn/scene3d_test.mjs [--stub] [--pictures <directory>]
//
// The module is written against the engine's module interface (docs/learn-visuals.md →
// Engine modules). If core.js has `ExplainerCore.extend`, the tests run in the real engine;
// if it doesn't, or with --stub, in the small engine below, which is that interface and
// nothing more (a fixed dark palette, text measured by length): so the module is held to the
// contract, not to one engine. `--pictures` writes each test scene as an SVG (the rasterized
// 3D with the frame's 2D text over it) to look at.
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import zlib from 'node:zlib';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const dir = path.join(root, 'native/crates/learn/explainer');
const args = process.argv.slice(2);
const pictures = args.includes('--pictures') ? path.resolve(args[args.indexOf('--pictures') + 1]) : null;
if (pictures) fs.mkdirSync(pictures, { recursive: true });
const load = file => vm.runInThisContext(fs.readFileSync(path.join(dir, file), 'utf8'), { filename: file });

// ---------- the engine: the real one if it has modules, or the contract's interface alone (always, with --stub) ----------
load('core.js');
const real = typeof globalThis.ExplainerCore.extend === 'function' && !args.includes('--stub');
const PALETTE = { blue: '#60a5fa', green: '#4ade80', red: '#f87171', cyan: '#22d3ee', pink: '#f472b6', violet: '#a78bfa', orange: '#fb923c', yellow: '#facc15', ink: '#e8eaf0', muted: '#9aa3b2', faint: '#6b7385', edge: '#3a4152', line: '#2a3040', bg: '#14161c', card: '#1a1d25', raised: '#222733' };
// The palette the hosts show now (a test of a theme change swaps it).
let shown = PALETTE;
const hexRgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16) / 255);
function stubRgb(colour) {
  if (colour == null || colour === 'none') return null;
  const m = /^([a-z]+)(?:-(50|[1-9]00|950|soft))?(?:\/(\d+(?:\.\d+)?))?$/.exec(String(colour));
  if (m && shown[m[1]]) {
    let rgb = hexRgb(shown[m[1]]), alpha = m[3] != null ? +m[3] / 100 : 1;
    if (m[2] === 'soft') alpha = 0.16;
    else if (m[2]) { const k = (400 - +m[2]) / 600, to = k > 0 ? 1 : 0; rgb = rgb.map(v => v + (to - v) * Math.abs(k)); }
    return [...rgb, alpha];
  }
  const h = /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(String(colour));
  return h ? [...hexRgb('#' + h[1]), h[2] ? parseInt(h[2], 16) / 255 : 1] : null;
}
if (!real) {
  const installers = [];
  globalThis.ExplainerCore = { extend: install => { installers.push(install); }, installers };
}
load('scene3d-raster.js');
for (const file of ['motion.js', 'charts.js', 'kits.js']) if (real && fs.existsSync(path.join(dir, file))) load(file);
load('scene3d.js');
// The test's own module, last: it keeps each figure's kit and f for the tests to ask.
let made = null;
globalThis.ExplainerCore.extend((f, kit) => { made = { f, kit }; });

// One figure, mounted: its frames, its buffers, and events sent to it.
function figure(options, setup, extra) {
  if (real) {
    const buffers = new Map();
    const host = { measure: (spans, s) => ({ width: spans.reduce((n, sp) => n + sp.t.length, 0) * (s.size || 14) * 0.55, height: (s.size || 14) * 1.2 }), now: () => clock.now, label: () => null, checked: () => null, palette: () => shown, measureHtml: (html, width, size) => ({ width: width || html.length * 7, height: size * 1.3 }), reducedMotion: () => false };
    const clock = { now: 0 };
    const engine = globalThis.ExplainerCore.create(host);
    const index = engine.define(options, setup);
    const api = { frame: engine.mount(index), real: true, clock, kit: made.kit, f: made.f };
    api.event = ev => { const fr = engine.event(index, ev); if (fr) api.frame = fr; return fr; };
    api.redraw = () => api.event({ k: 'redraw' });
    api.buffer = id => { if (!buffers.has(id)) buffers.set(id, engine.buffer(index, id)); return buffers.get(id); };
    api.tick = ms => { clock.now += ms; const fr = engine.tick(index); if (fr) api.frame = fr; return fr; };
    api.animating = () => engine.animating(index);
    return api;
  }
  let W = options.width || 640, H = options.height || 400, root = [], stack = [root], problems = [], handlers = new Map(), serial = 0, draw = null;
  const buffers = new Map(), animations = new Set(), recolours = [];
  let bufferSerial = 0;
  const api = { frame: null, real: false, redraws: 0, now: 0 };
  const place = (shape, h) => {
    for (const k of ['drag', 'click', 'hover', 'wheel']) {
      if (h && typeof h[k] === 'function') { const id = 'h' + serial++; handlers.set(id, { fn: h[k], grab: k === 'drag' ? h.grab : null }); shape[k] = id; if (k === 'drag') shape.cursor = 'grab'; }
    }
    stack[stack.length - 1].push(shape);
    return shape;
  };
  const resolve = (kind, style) => {
    const s = kind === 'text' ? { fill: 'ink', size: 14 } : { fill: 'raised', stroke: 'edge', width: 1.5 };
    const short = { 'font-size': 'size', 'font-weight': 'weight', 'text-anchor': 'anchor', 'stroke-width': 'width' };
    for (const [k, v] of Object.entries(style || {})) if (v != null) s[short[k] || k] = v;
    return [s, {}];
  };
  const kit = {
    place, resolve,
    problem: text => { problems.push(String(text)); },
    rgb: stubRgb,
    hex: colour => colour,
    measure: (content, style) => ({ width: String(content).length * ((style && style['font-size']) || 14) * 0.55, height: 17 }),
    redraw: () => { api.redraws++; redraw(); },
    animate: fn => { animations.add(fn); return () => animations.delete(fn); },
    buffer: data => { const id = 'g' + bufferSerial++; buffers.set(id, data); return id; },
    release: id => { buffers.delete(id); },
    recolour: fn => { recolours.push(fn); },
    host: { now: () => api.now }, options,
  };
  const base = Object.assign({
    get width() { return W; }, get height() { return H; },
    size(w, h) { W = w; H = h; },
    text: (x, y, content, s) => place({ k: 'text', x, y, spans: [{ t: String(content) }], s: resolve('text', s)[0] }),
    num: v => String(+(+v).toFixed(3)).replace(/^-/, '−'),
    plot: (data, layout) => { place({ k: 'text', x: 0, y: 0, spans: [{ t: '2D plot' }], s: {} }); return 'flat'; },
    label: (x, y, html, o) => place({ k: 'label', x, y, html: String(html), width: (o && o.width) || null }),
  }, extra || {});
  // As the engine's f: a method that isn't there throws.
  const f = new Proxy(base, { get(t, k) { if (typeof k === 'symbol' || k in t) return t[k]; throw new Error(`f.${k} isn't in the format`); } });
  for (const install of globalThis.ExplainerCore.installers) install(f, kit);
  // As the engine: a figure that throws stops, and its frame carries the error.
  let error = null;
  const guard = fn => { if (error) return; try { fn(); } catch (e) { error = String(e && e.stack || e); problems.push(String(e && e.message || e)); } };
  function redraw() { if (!draw) return; root = []; stack = [root]; handlers = new Map(); guard(() => draw(f)); }
  const frame = () => { const out = { width: W, height: H, shapes: root.slice(), problems, error }; problems = []; api.frame = out; return out; };
  guard(() => { const result = setup(f); if (typeof result === 'function') draw = result; });
  redraw();
  frame();
  api.kit = kit; api.f = f;
  api.animating = () => animations.size > 0;
  api.redraw = () => { redraw(); return frame(); };
  api.event = ev => {
    const h = handlers.get(ev.handle);
    if (!h) return null;
    if (ev.k === 'grab') { if (h.grab) h.grab(ev.x, ev.y); return null; }
    guard(() => { if (ev.k === 'drag') h.fn(ev.x, ev.y); else if (ev.k === 'wheel') h.fn(ev.dy, ev.x, ev.y); else if (ev.k === 'hover') h.fn(ev.x, ev.y); else h.fn(); });
    redraw();
    return frame();
  };
  api.buffer = id => (buffers.has(id) ? buffers.get(id) : null);
  api.bufferCount = () => buffers.size;
  // As the engine on a theme change: a figure with no draw function has its modules colour what they placed again.
  api.recolour = () => { if (!draw) recolours.forEach(fn => fn()); return frame(); };
  api.tick = ms => { api.now += ms; for (const fn of [...animations]) if (fn(api.now) === false) animations.delete(fn); redraw(); return frame(); };
  return api;
}
const scene3d = frame => frame.shapes.filter(s => s.k === 'scene3d');
// The palette's colour as the engine has it.
let paletteKit = null;
const palette = name => { if (!paletteKit) paletteKit = figure({ width: 100, height: 100 }, () => {}).kit; return paletteKit.rgb(name).slice(0, 3); };
// A figure whose program throws stops with the error in its frame.
const stops = (setup, pattern, options) => { const fig = figure(options || { width: 400, height: 300 }, setup); assert.ok(fig.frame.error, `the figure stops (${pattern})`); assert.match(fig.frame.problems.join('\n') + '\n' + fig.frame.error, pattern); };
const flatShapes = shapes => shapes.flatMap(s => (s.k === 'group' ? [s, ...flatShapes(s.children)] : [s]));
const texts = frame => { const out = []; const walk = list => { for (const s of list) { if (s.k === 'text') out.push(s); if (s.children) walk(s.children); } }; walk(frame.shapes); return out; };

// ---------- pictures ----------
function png(width, height, rgba) {
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) Buffer.from(rgba.buffer, rgba.byteOffset + y * width * 4, width * 4).copy(raw, y * (width * 4 + 1) + 1);
  const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const body = Buffer.concat([Buffer.from(type), data]); const crc = Buffer.alloc(4); crc.writeUInt32BE(zlib.crc32(body)); return Buffer.concat([len, body, crc]); };
  const head = Buffer.alloc(13); head.writeUInt32BE(width, 0); head.writeUInt32BE(height, 4); head[8] = 8; head[9] = 6;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}
const rasterize = (fig, shape, scale = 2, quality = 'rest') => Scene3dRaster.create().render(shape, id => fig.buffer(id), Math.round(shape.w * scale), Math.round(shape.h * scale), quality);
// The frame as a picture: its 3D shapes rasterized, its text and rects drawn over, on the page's background.
function picture(name, fig) {
  if (!pictures) return;
  const fr = fig.frame, esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;');
  const colour = c => (PALETTE[c] ? PALETTE[c] : c || 'none');
  let body = `<rect width="${fr.width}" height="${fr.height}" fill="${PALETTE.card}"/>`;
  const walk = list => {
    for (const s of list) {
      if (s.k === 'scene3d') { const img = rasterize(fig, s); body += `<image x="${s.x}" y="${s.y}" width="${s.w}" height="${s.h}" href="data:image/png;base64,${png(img.width, img.height, img.data).toString('base64')}"/>`; }
      else if (s.k === 'text') body += `<text x="${s.x}" y="${s.y}" font-family="Helvetica" font-size="${s.s.size || 14}" font-weight="${s.s.weight || 400}" text-anchor="${s.s.anchor || 'start'}" fill="${colour(s.s.fill)}">${esc(s.spans.map(p => p.t).join(''))}</text>`;
      else if (s.k === 'rect') body += `<rect x="${s.x}" y="${s.y}" width="${s.w}" height="${s.h}" rx="${s.s.rx || 0}" fill="${colour(s.s.fill)}"/>`;
      else if (s.k === 'group') walk(s.children);
    }
  };
  walk(fr.shapes);
  fs.writeFileSync(path.join(pictures, name + '.svg'), `<svg xmlns="http://www.w3.org/2000/svg" width="${fr.width * 2}" height="${fr.height * 2}" viewBox="0 0 ${fr.width} ${fr.height}">${body}</svg>`);
}

// ---------- a little test runner ----------
const tests = [];
const test = (name, fn) => tests.push([name, fn]);
const near = (a, b, eps = 1e-9, what = '') => assert.ok(Math.abs(a - b) <= eps, `${what} ${a} is not ${b} (within ${eps})`);
const nearAll = (a, b, eps = 1e-9, what = '') => { assert.equal(a.length, b.length, what + ' length'); a.forEach((v, i) => near(v, b[i], eps, `${what}[${i}]`)); };
// THREE for tests of the classes alone.
let T;
figure({ width: 640, height: 400 }, f => { T = f.three().THREE; });

// What a geometry is, as the tests look at it.
function measure(g) {
  const p = g.attributes.position.array, n = g.attributes.normal ? g.attributes.normal.array : null, ix = g.index ? g.index.array : null;
  const count = p.length / 3, tri = ix ? ix.length / 3 : count / 3;
  const at = i => [p[i * 3], p[i * 3 + 1], p[i * 3 + 2]];
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < count; i++) at(i).forEach((v, k) => { lo[k] = Math.min(lo[k], v); hi[k] = Math.max(hi[k], v); });
  // Outward: each triangle's own normal (by its winding) points away from the middle, and agrees with its vertices' normals.
  let inward = 0, against = 0, open = 0;
  const edges = new Map(), key = v => v.map(x => Math.round(x * 1e5)).join(',');
  for (let t = 0; t < tri; t++) {
    const [a, b, c] = [0, 1, 2].map(k => (ix ? ix[t * 3 + k] : t * 3 + k)), A = at(a), B = at(b), C = at(c);
    const u = B.map((v, k) => v - A[k]), w = C.map((v, k) => v - A[k]);
    const fn = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
    if (Math.hypot(...fn) < 1e-12) continue;
    const mid = A.map((v, k) => (v + B[k] + C[k]) / 3 - (lo[k] + hi[k]) / 2);
    if (fn[0] * mid[0] + fn[1] * mid[1] + fn[2] * mid[2] < -1e-9) inward++;
    if (n) for (const i of [a, b, c]) if (fn[0] * n[i * 3] + fn[1] * n[i * 3 + 1] + fn[2] * n[i * 3 + 2] < -1e-6) against++;
    for (const [p0, p1] of [[A, B], [B, C], [C, A]]) { const k0 = key(p0), k1 = key(p1); if (k0 === k1) continue; const e = k0 < k1 ? k0 + '|' + k1 : k1 + '|' + k0; edges.set(e, (edges.get(e) || 0) + 1); }
  }
  for (const v of edges.values()) if (v !== 2) open++;
  let unit = true;
  if (n) for (let i = 0; i < count; i++) if (Math.abs(Math.hypot(n[i * 3], n[i * 3 + 1], n[i * 3 + 2]) - 1) > 1e-5) unit = false;
  return { vertices: count, indices: ix ? ix.length : null, lo, hi, inward, against, open, unitNormals: unit, radius: Math.max(...Array.from({ length: count }, (_, i) => Math.hypot(...at(i)))) };
}

// The frame's scene3d shape, checked against the contract (docs/learn-visuals.md → 3D → The frame).
function validate(shape) {
  const number = (v, what) => assert.ok(typeof v === 'number' && Number.isFinite(v), `${what} is a finite number, not ${v}`);
  const unit3 = (c, what) => { assert.ok(Array.isArray(c) && c.length === 3, `${what} is [r, g, b]`); c.forEach((v, i) => { number(v, `${what}[${i}]`); assert.ok(v >= 0 && v <= 1.0000001, `${what}[${i}] = ${v} is within 0–1`); }); };
  const matrix = (m, what) => { assert.ok(Array.isArray(m) && m.length === 16, `${what} is 16 numbers`); m.forEach((v, i) => number(v, `${what}[${i}]`)); };
  assert.equal(shape.k, 'scene3d');
  for (const k of ['x', 'y', 'w', 'h']) number(shape[k], k);
  assert.ok(shape.w > 0 && shape.h > 0);
  matrix(shape.view, 'view'); matrix(shape.projection, 'projection');
  assert.ok(shape.background === null || /^#[0-9a-f]{8}$/.test(shape.background), `background ${shape.background}`);
  assert.ok(Array.isArray(shape.ambient) && shape.ambient.length === 3 && shape.ambient.every(v => Number.isFinite(v) && v >= 0), 'ambient');
  assert.ok(shape.ground === null || (Array.isArray(shape.ground) && shape.ground.length === 3 && shape.ground.every(v => Number.isFinite(v) && v >= 0)), 'ground');
  assert.ok(Array.isArray(shape.lights));
  for (const l of shape.lights) {
    assert.deepEqual(Object.keys(l).sort(), ['color', 'direction']);
    assert.ok(l.direction.length === 3 && l.color.length === 3);
    near(Math.hypot(...l.direction), 1, 1e-9, 'a light\'s direction is a unit vector:');
    l.color.forEach(v => assert.ok(Number.isFinite(v) && v >= 0));
  }
  const fields = ['color', 'depthTest', 'depthWrite', 'dash', 'flat', 'geometry', 'kind', 'lit', 'matrix', 'normalColors', 'opacity', 'order', 'side', 'size', 'sizeAttenuation', 'vertexColors', 'width', 'wireframe'].sort();
  assert.ok(Array.isArray(shape.objects));
  for (const o of shape.objects) {
    assert.deepEqual(Object.keys(o).sort(), fields, 'an object has every field of the contract and no other');
    assert.equal(typeof o.geometry, 'string');
    assert.ok(['mesh', 'lines', 'segments', 'points'].includes(o.kind), o.kind);
    matrix(o.matrix, 'matrix'); unit3(o.color, 'color');
    number(o.opacity, 'opacity'); assert.ok(o.opacity >= 0 && o.opacity <= 1);
    for (const k of ['lit', 'flat', 'normalColors', 'vertexColors', 'wireframe', 'sizeAttenuation', 'depthTest', 'depthWrite']) assert.equal(typeof o[k], 'boolean', k);
    assert.ok(['front', 'back', 'double'].includes(o.side), o.side);
    number(o.width, 'width'); number(o.size, 'size'); number(o.order, 'order');
    assert.ok(o.dash === null || (Array.isArray(o.dash) && o.dash.length === 2 && o.dash.every(Number.isFinite)), 'dash');
  }
  // A frame is plain data: it survives JSON unchanged.
  assert.deepEqual(JSON.parse(JSON.stringify(shape)), shape);
  return shape;
}
function validateBuffer(b) {
  assert.ok(b && Array.isArray(b.positions) && b.positions.length % 3 === 0 && b.positions.length > 0, 'positions');
  const n = b.positions.length / 3;
  assert.ok(b.indices === null || (Array.isArray(b.indices) && b.indices.every(i => Number.isInteger(i) && i >= 0 && i < n)), 'indices');
  assert.ok(b.normals === null || (Array.isArray(b.normals) && b.normals.length === n * 3), 'normals');
  assert.ok(b.colors === null || (Array.isArray(b.colors) && b.colors.length === n * 3 && b.colors.every(v => v >= 0 && v <= 1.0000001)), 'colors');
  assert.deepEqual(Object.keys(b).sort(), ['colors', 'indices', 'normals', 'positions']);
  return b;
}

// =====================================================================================
test('geometries have Three.js\'s vertex and index counts, sizes and outward faces', () => {
  const check = (g, vertices, indices, expect = {}) => {
    const m = measure(g), name = g.type;
    assert.equal(m.vertices, vertices, `${name} vertices`);
    assert.equal(m.indices, indices, `${name} indices`);
    assert.equal(m.against, 0, `${name}: triangles wound against their normals`);
    assert.ok(m.unitNormals, `${name}: unit normals`);
    if (expect.hollow) m.inward = 0;
    assert.equal(m.inward, 0, `${name}: triangles facing inward`);
    if (expect.closed) assert.equal(m.open, 0, `${name}: every edge is shared by two triangles`);
    if (expect.lo) nearAll(m.lo, expect.lo, 1e-6, `${name} min`);
    if (expect.hi) nearAll(m.hi, expect.hi, 1e-6, `${name} max`);
    if (expect.radius) near(m.radius, expect.radius, 1e-6, `${name} radius`);
    return m;
  };
  check(new T.BoxGeometry(1, 1, 1), 24, 36, { closed: true, lo: [-0.5, -0.5, -0.5], hi: [0.5, 0.5, 0.5] });
  check(new T.BoxGeometry(2, 3, 4, 2, 3, 4), 2 * (3 * 4 + 5 * 4 + 3 * 5) + 0, 6 * 2 * (2 * 3 + 4 * 3 + 2 * 4), { closed: true, lo: [-1, -1.5, -2], hi: [1, 1.5, 2] });
  check(new T.SphereGeometry(1, 32, 16), 561, 2880, { closed: true, radius: 1 });
  check(new T.SphereGeometry(), 561, 2880, { radius: 1 });
  check(new T.SphereGeometry(2, 8, 6), 9 * 7, 6 * 8 * 5, { closed: true, radius: 2 });
  check(new T.CylinderGeometry(), 196, 384, { closed: true, lo: [-1, -0.5, -1], hi: [1, 0.5, 1] });
  check(new T.CylinderGeometry(1, 1, 2, 16, 1, true), 34, 96, { lo: [-1, -1, -1], hi: [1, 1, 1] });
  check(new T.ConeGeometry(), 131, 192, { closed: true, lo: [-1, -0.5, -1], hi: [1, 0.5, 1] });
  check(new T.PlaneGeometry(), 4, 6, { lo: [-0.5, -0.5, 0], hi: [0.5, 0.5, 0] });
  check(new T.PlaneGeometry(4, 2, 4, 2), 15, 48);
  check(new T.CircleGeometry(), 34, 96, { radius: 1 });
  check(new T.RingGeometry(), 66, 192, { radius: 1 });
  check(new T.TorusGeometry(), 13 * 49, 12 * 48 * 6, { closed: true, hollow: true, lo: [-1.4, -1.4, -0.4], hi: [1.4, 1.4, 0.4] });
  check(new T.TetrahedronGeometry(), 12, null, { closed: true, radius: 1 });
  check(new T.OctahedronGeometry(), 24, null, { closed: true, radius: 1 });
  check(new T.IcosahedronGeometry(), 60, null, { closed: true, radius: 1 });
  check(new T.DodecahedronGeometry(), 108, null, { closed: true, radius: 1 });
  check(new T.IcosahedronGeometry(2, 1), 240, null, { closed: true, radius: 2 });
  check(new T.IcosahedronGeometry(1, 3), 60 * 16 * 3 / 3, null, { closed: true, radius: 1 });
  const path3 = new T.CatmullRomCurve3([new T.Vector3(-2, 0, 0), new T.Vector3(0, 1, 0), new T.Vector3(2, 0, 1)]);
  const tube = check(new T.TubeGeometry(path3), 65 * 9, 64 * 8 * 6, { hollow: true });
  assert.ok(tube.lo[0] < -1.9 && tube.hi[0] > 1.9);
  check(new T.TubeGeometry(path3, 20, 0.2, 6), 21 * 7, 20 * 6 * 6, { hollow: true });
  const saddle = check(new T.ParametricGeometry((u, v, target) => target.set(u * 2 - 1, (u - 0.5) * (v - 0.5), v * 2 - 1)), 81, 384, { hollow: true });
  nearAll([saddle.lo[0], saddle.hi[0], saddle.lo[2], saddle.hi[2]], [-1, 1, -1, 1], 1e-6);
  // A box's twelve edges, though its triangles have eighteen.
  assert.equal(new T.EdgesGeometry(new T.BoxGeometry()).attributes.position.count, 24);
  assert.equal(new T.EdgesGeometry(new T.SphereGeometry(1, 8, 6), 60).attributes.position.count, 0);
  // Every geometry says what it was made with, as Three.js's do.
  assert.deepEqual(new T.SphereGeometry(2, 8, 6).parameters.radius, 2);
  assert.equal(new T.BoxGeometry().type, 'BoxGeometry');
});

test('BufferGeometry: attributes, an index, points and computed normals', () => {
  const g = new T.BufferGeometry();
  g.setAttribute('position', new T.BufferAttribute(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]), 3));
  g.computeVertexNormals();
  nearAll(Array.from(g.attributes.normal.array), [0, 0, 1, 0, 0, 1, 0, 0, 1]);
  g.setIndex([0, 1, 2]);
  assert.equal(g.index.count, 3);
  g.computeBoundingBox();
  nearAll(g.boundingBox.max.toArray(), [1, 1, 0]);
  g.translate(1, 2, 3);
  nearAll(Array.from(g.attributes.position.array), [1, 2, 3, 2, 2, 3, 1, 3, 3]);
  const line = new T.BufferGeometry().setFromPoints([new T.Vector3(1, 2, 3), [4, 5, 6], new T.Vector2(7, 8)]);
  nearAll(Array.from(line.attributes.position.array), [1, 2, 3, 4, 5, 6, 7, 8, 0]);
  assert.equal(new T.Float32BufferAttribute([1, 2, 3, 4, 5, 6], 3).count, 2);
  assert.throws(() => g.setAttribute('position', [1, 2, 3]), /THREE\.BufferAttribute/);
  assert.throws(() => new T.Mesh({ vertices: [] }), /geometry is a THREE geometry/);
});

test('vectors, matrices, quaternions and Euler angles agree with the arithmetic done by hand', () => {
  const v = new T.Vector3(1, 2, 3);
  nearAll(v.clone().add(new T.Vector3(1, 1, 1)).toArray(), [2, 3, 4]);
  nearAll(v.clone().sub(new T.Vector3(1, 1, 1)).multiplyScalar(2).toArray(), [0, 2, 4]);
  assert.equal(v.dot(new T.Vector3(4, -5, 6)), 12);
  nearAll(new T.Vector3(1, 0, 0).cross(new T.Vector3(0, 1, 0)).toArray(), [0, 0, 1]);
  near(new T.Vector3(3, 4, 12).length(), 13);
  near(new T.Vector3(3, 4, 12).normalize().length(), 1);
  nearAll(new T.Vector3(0, 0, 0).lerp(new T.Vector3(2, 4, 6), 0.25).toArray(), [0.5, 1, 1.5]);
  near(new T.Vector3(1, 1, 1).distanceTo(new T.Vector3(4, 5, 1)), 5);
  nearAll(new T.Vector3(1, 2, 3).projectOnVector(new T.Vector3(0, 2, 0)).toArray(), [0, 2, 0]);
  nearAll(new T.Vector3(1, 0, 0).applyAxisAngle(new T.Vector3(0, 0, 1), Math.PI / 2).toArray(), [0, 1, 0], 1e-12);
  nearAll(new T.Vector3().setFromSphericalCoords(2, Math.PI / 2, Math.PI / 2).toArray(), [2, 0, 0], 1e-12);
  assert.deepEqual([...new T.Vector3(7, 8, 9)], [7, 8, 9]);
  // Rotations: a quarter turn about y takes x to −z.
  nearAll(new T.Vector3(1, 0, 0).applyMatrix4(new T.Matrix4().makeRotationY(Math.PI / 2)).toArray(), [0, 0, -1], 1e-12);
  nearAll(new T.Vector3(0, 1, 0).applyMatrix4(new T.Matrix4().makeRotationX(Math.PI / 2)).toArray(), [0, 0, 1], 1e-12);
  nearAll(new T.Vector3(1, 0, 0).applyMatrix4(new T.Matrix4().makeRotationZ(Math.PI / 2)).toArray(), [0, 1, 0], 1e-12);
  // Elements are column by column: a translation's are the last column.
  assert.deepEqual(new T.Matrix4().makeTranslation(1, 2, 3).elements, [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 1, 2, 3, 1]);
  assert.deepEqual(new T.Matrix4().makeScale(2, 3, 4).elements, [2, 0, 0, 0, 0, 3, 0, 0, 0, 0, 4, 0, 0, 0, 0, 1]);
  // a · b applies b first.
  const m = new T.Matrix4().makeTranslation(1, 0, 0).multiply(new T.Matrix4().makeScale(2, 2, 2));
  nearAll(new T.Vector3(1, 1, 1).applyMatrix4(m).toArray(), [3, 2, 2]);
  nearAll(m.clone().invert().multiply(m).elements, new T.Matrix4().elements, 1e-12);
  near(m.determinant(), 8);
  // compose and back.
  const q = new T.Quaternion().setFromAxisAngle(new T.Vector3(0, 1, 0), 0.7), c = new T.Matrix4().compose(new T.Vector3(1, 2, 3), q, new T.Vector3(2, 3, 4));
  const p = new T.Vector3(), r = new T.Quaternion(), s = new T.Vector3();
  c.decompose(p, r, s);
  nearAll(p.toArray(), [1, 2, 3], 1e-12); nearAll(s.toArray(), [2, 3, 4], 1e-12); nearAll(r.toArray(), q.toArray(), 1e-12);
  // Euler angles in every order are the product of the three turns in that order.
  const turn = { X: a => new T.Matrix4().makeRotationX(a), Y: a => new T.Matrix4().makeRotationY(a), Z: a => new T.Matrix4().makeRotationZ(a) };
  for (const order of ['XYZ', 'YXZ', 'ZXY', 'ZYX', 'YZX', 'XZY']) {
    const e = new T.Euler(0.3, -0.5, 0.8, order), angle = { X: 0.3, Y: -0.5, Z: 0.8 };
    const want = turn[order[0]](angle[order[0]]).multiply(turn[order[1]](angle[order[1]])).multiply(turn[order[2]](angle[order[2]]));
    nearAll(new T.Matrix4().makeRotationFromEuler(e).elements, want.elements, 1e-12, order);
    const back = new T.Euler().setFromQuaternion(new T.Quaternion().setFromEuler(e), order);
    nearAll([back.x, back.y, back.z], [0.3, -0.5, 0.8], 1e-12, order + ' and back');
  }
  // The projections, by hand: 90° of view, square, near 1 and far 3.
  const cam = new T.PerspectiveCamera(90, 1, 1, 3);
  nearAll(cam.projectionMatrix.elements, [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -2, -1, 0, 0, -3, 0], 1e-12);
  nearAll(new T.OrthographicCamera(-2, 2, 1, -1, 0, 10).projectionMatrix.elements, [0.5, 0, 0, 0, 0, 1, 0, 0, 0, 0, -0.2, 0, 0, 0, -1, 1], 1e-12);
  // A camera looks down −z: from (0, 0, 5) at the origin, the origin is 5 ahead.
  cam.position.set(0, 0, 5); cam.lookAt(0, 0, 0); cam.updateMatrixWorld();
  nearAll(new T.Vector3(0, 0, 0).applyMatrix4(cam.matrixWorldInverse).toArray(), [0, 0, -5], 1e-12);
  cam.position.set(3, 4, 0); cam.lookAt(new T.Vector3(0, 4, 0)); cam.updateMatrixWorld();
  nearAll(cam.getWorldDirection(new T.Vector3()).toArray(), [-1, 0, 0], 1e-12);
  nearAll(new T.Vector3(0, 4, 0).project(cam).toArray().slice(0, 2), [0, 0], 1e-12);
  near(T.MathUtils.degToRad(180), Math.PI); near(T.MathUtils.radToDeg(Math.PI / 2), 90);
  assert.equal(T.MathUtils.clamp(5, 0, 2), 2); assert.equal(T.MathUtils.lerp(2, 4, 0.5), 3);
  near(new T.Quaternion().slerp(new T.Quaternion().setFromAxisAngle(new T.Vector3(0, 0, 1), 1), 0.5).angleTo(new T.Quaternion()), 0.5, 1e-12);
});

test('objects: a rotation written either way, parents, lookAt, traverse', () => {
  const a = new T.Group(), b = new T.Mesh(new T.BoxGeometry(), new T.MeshBasicMaterial());
  a.add(b);
  assert.equal(b.parent, a);
  a.position.set(1, 0, 0); a.rotation.y = Math.PI / 2; b.position.set(1, 0, 0);
  near(a.quaternion.y, Math.sin(Math.PI / 4), 1e-12, 'the quaternion follows the Euler angles');
  a.updateMatrixWorld();
  nearAll(b.getWorldPosition(new T.Vector3()).toArray(), [1, 0, -1], 1e-12);
  a.quaternion.setFromAxisAngle(new T.Vector3(1, 0, 0), 0.4);
  near(a.rotation.x, 0.4, 1e-12, 'and the Euler angles the quaternion');
  near(a.rotation.y, 0, 1e-12);
  a.scale.set(2, 2, 2); a.rotation.set(0, 0, 0);
  nearAll(b.getWorldPosition(new T.Vector3()).toArray(), [3, 0, 0], 1e-12);
  b.rotateY(0.5); near(b.rotation.y, 0.5, 1e-12);
  // An object's +z turns to what it looks at (a camera's −z does).
  const o = new T.Object3D();
  o.lookAt(5, 0, 0); o.updateMatrixWorld();
  nearAll(new T.Vector3(0, 0, 1).transformDirection(o.matrixWorld).toArray(), [1, 0, 0], 1e-12);
  const seen = [];
  const sc = new T.Scene(); sc.add(a, o);
  sc.traverse(x => seen.push(x.type));
  assert.deepEqual(seen, ['Scene', 'Group', 'Mesh', 'Object3D']);
  sc.remove(o); assert.equal(o.parent, null); assert.equal(sc.children.length, 1);
  const twin = a.clone();
  assert.ok(twin !== a && twin.children.length === 1 && twin.children[0].geometry === b.geometry);
  // Three.js's own objects stay; assigning to them copies in.
  const keep = b.position;
  b.position = new T.Vector3(9, 9, 9);
  assert.ok(b.position === keep && keep.x === 9);
  assert.throws(() => sc.add({ mesh: true }), /takes objects of the scene/);
  assert.throws(() => sc.add(new T.BoxGeometry()), /not a BoxGeometry/);
});

test('curves pass through their points and are measured along their length', () => {
  const pts = [[0, 0, 0], [1, 2, 0], [3, 2, 1], [4, 0, 0]].map(p => new T.Vector3(...p));
  for (const type of ['centripetal', 'chordal', 'catmullrom']) {
    const c = new T.CatmullRomCurve3(pts, false, type);
    pts.forEach((p, i) => nearAll(c.getPoint(i / 3).toArray(), p.toArray(), 1e-9, type));
  }
  const closed = new T.CatmullRomCurve3(pts, true);
  nearAll(closed.getPoint(0).toArray(), closed.getPoint(1).toArray(), 1e-9);
  const lineCurve = new T.LineCurve3(new T.Vector3(0, 0, 0), new T.Vector3(0, 3, 4));
  near(lineCurve.getLength(), 5, 1e-9);
  nearAll(lineCurve.getPointAt(0.5).toArray(), [0, 1.5, 2], 1e-9);
  const bez = new T.QuadraticBezierCurve3(new T.Vector3(0, 0, 0), new T.Vector3(1, 2, 0), new T.Vector3(2, 0, 0));
  nearAll(bez.getPoint(0.5).toArray(), [1, 1, 0], 1e-12);
  assert.equal(bez.getPoints(10).length, 11);
  // Evenly spaced along the curve.
  const spaced = bez.getSpacedPoints(8), d = spaced.slice(1).map((p, i) => p.distanceTo(spaced[i]));
  assert.ok(Math.max(...d) - Math.min(...d) < 0.01, `steps ${d}`);
});

test('what isn\'t in the format says what is', () => {
  assert.throws(() => new T.TextureLoader(), e => /THREE\.TextureLoader isn't in the format's 3D/.test(e.message) && /no textures/.test(e.message) && /BoxGeometry/.test(e.message) && /MeshStandardMaterial/.test(e.message) && /visual_format topic "3d"/.test(e.message));
  assert.throws(() => new T.OrbitControls(), /f\.orbit\(camera/);
  assert.throws(() => new T.WebGLRenderer({ antialias: true }), /f\.render\(scene, camera\)/);
  assert.throws(() => new T.ShaderMaterial({}), /no custom shaders/);
  assert.throws(() => new T.MeshPhysicalMaterial({}), /MeshStandardMaterial/);
  assert.throws(() => new T.Clock(), /f\.play/);
  assert.throws(() => new T.Raycaster(), /f\.unproject/);
  assert.throws(() => T.TorusKnotGeometry, /ParametricGeometry/);
  assert.throws(() => new T.MeshBasicMaterial('blue'), /options are an object/);
  assert.throws(() => new T.TubeGeometry([[0, 0, 0]]), /path is a curve/);
  // Looking at THREE as JavaScript does is not an error.
  assert.equal(T.then, undefined);
  assert.ok('Mesh' in T && !('TextureLoader' in T));
});

test('colours are the palette\'s; ones from outside it land on the nearest', () => {
  const fig = figure({ width: 300, height: 200 }, f => {
    const { THREE, scene, camera } = f.three();
    const g = new THREE.BoxGeometry();
    const add = (color, extra) => { const m = new THREE.Mesh(g, new THREE.MeshBasicMaterial(Object.assign({ color }, extra))); scene.add(m); return m; };
    add('blue'); add('violet-300'); add(0xff0000); add('#3b82f6'); add('rgb(34, 197, 94)'); add('hotpink'); add(0xffffff); add(0x222222); add('orange/50', { transparent: true });
    const numbers = add('blue'); numbers.material.color.setRGB(1, 0.9, 0);
    const mixed = add('blue'); mixed.material.color.lerp(new THREE.Color('red'), 0.5);
    return () => f.render(scene, camera);
  });
  const o = scene3d(fig.frame)[0].objects.map(x => x.color), rgb = palette;
  nearAll(o[0], rgb('blue')); nearAll(o[1], rgb('violet-300'));
  nearAll(o[2], rgb('red'), 1e-9, '0xff0000');
  nearAll(o[3], rgb('blue'), 1e-9, '#3b82f6');
  nearAll(o[4], rgb('green'), 1e-9, 'rgb()');
  nearAll(o[5], rgb('pink'), 1e-9, 'hotpink');
  nearAll(o[6], rgb('ink'), 1e-9, 'white'); nearAll(o[7], rgb('edge'), 1e-9, 'a grey near black');
  nearAll(o[8], rgb('orange')); near(scene3d(fig.frame)[0].objects[8].opacity, 0.5);
  nearAll(o[9], rgb('yellow'), 1e-9, 'numbers land on the nearest hue');
  nearAll(o[10], rgb('blue').map((v, i) => (v + rgb('red')[i]) / 2), 1e-9, 'a mix of two palette colours stays the mix');
  assert.deepEqual(fig.frame.problems, []);
  // A Color's r, g, b are the palette colour's numbers, for vertex colours.
  const c = new T.Color('green');
  nearAll([c.r, c.g, c.b], rgb('green'));
  nearAll([...new T.Color(0x00ff00)], rgb('green'));
  assert.equal(new T.Color('blue').getHexString(), rgb('blue').map(v => Math.round(v * 255).toString(16).padStart(2, '0')).join(''));
  // A name that is no colour is a problem of the frame, not a crash.
  const bad = figure({ width: 300, height: 200 }, f => { const { THREE, scene, camera } = f.three(); scene.add(new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshBasicMaterial({ color: 'chartreuse-ish' }))); f.render(scene, camera); });
  assert.ok(bad.frame.problems.some(p => /isn't a colour of the palette/.test(p)), bad.frame.problems.join('; '));
});

test('a scale\'s colours are used as they are', () => {
  const fig = figure({ width: 300, height: 200 }, f => {
    const { THREE, scene, camera } = f.three();
    const s = f.scale('Viridis', [0, 1]);
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshBasicMaterial({ color: s(0) })));
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshBasicMaterial({ color: '#fde725' })));
    return () => f.render(scene, camera);
  }, { scale: (name, [lo, hi]) => v => (v <= lo ? '#440154' : '#fde725') });
  const o = scene3d(fig.frame)[0].objects;
  nearAll(o[0].color, hexRgb('#440154'), 0.01, 'the scale\'s own colour');
  nearAll(o[1].color, palette('yellow'), 1e-9, 'the same kind of string, written by hand, is from outside the palette');
});

test('f.render writes the frame\'s shape: every field, as the contract has it', () => {
  const fig = figure({ width: 640, height: 400 }, f => {
    const { THREE, scene, camera } = f.three({ fov: 45, position: [4, 3, 5], lookAt: [0, 0, 0] });
    const box = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: 'blue' }));
    box.position.set(0, 0.5, 0);
    const glass = new THREE.Mesh(new THREE.SphereGeometry(0.6, 24, 12), new THREE.MeshPhongMaterial({ color: 'pink', transparent: true, opacity: 0.5, side: THREE.DoubleSide }));
    glass.position.set(1.5, 0.6, 0); glass.renderOrder = 2;
    const wire = new THREE.Mesh(new THREE.IcosahedronGeometry(0.6, 1), new THREE.MeshBasicMaterial({ color: 'green', wireframe: true }));
    wire.position.set(-1.5, 0.6, 0);
    const normal = new THREE.Mesh(new THREE.TorusGeometry(0.4, 0.15), new THREE.MeshNormalMaterial({ flatShading: true }));
    normal.position.set(0, 0.5, 1.6);
    const curve = new THREE.Line(new THREE.BufferGeometry().setFromPoints(new THREE.CatmullRomCurve3([new THREE.Vector3(-2, 0.2, -1), new THREE.Vector3(0, 1.5, -1.5), new THREE.Vector3(2, 0.2, -1)]).getPoints(40)), new THREE.LineDashedMaterial({ color: 'orange', linewidth: 2, dashSize: 0.2, gapSize: 0.1 }));
    const loop = new THREE.LineLoop(new THREE.BufferGeometry().setFromPoints([[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]].map(p => new THREE.Vector3(...p))), new THREE.LineBasicMaterial({ color: 'yellow' }));
    loop.position.set(-2.4, 0.01, 1);
    const cloud = new THREE.Points(new THREE.SphereGeometry(0.4, 12, 8), new THREE.PointsMaterial({ color: 'cyan', size: 4, sizeAttenuation: false }));
    cloud.position.set(1.4, 0.5, 1.6);
    scene.add(box, glass, wire, normal, curve, loop, cloud, new THREE.AxesHelper(2), new THREE.GridHelper(6, 12), new THREE.ArrowHelper(new THREE.Vector3(0, 1, 0), new THREE.Vector3(0, 1, 0), 1, 'red', 0.3, 0.2));
    scene.add(new THREE.Box3Helper(new THREE.Box3().setFromObject(box), 'violet'));
    const hidden = new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshBasicMaterial({ color: 'red' }));
    hidden.visible = false; scene.add(hidden);
    scene.add(new THREE.Mesh(new THREE.BufferGeometry(), new THREE.MeshBasicMaterial()));
    f.orbit(camera);
    return () => { f.render(scene, camera); f.label3d(box.position, 'the box'); };
  });
  const shapes = scene3d(fig.frame);
  assert.equal(shapes.length, 1);
  const s = validate(shapes[0]);
  nearAll([s.x, s.y, s.w, s.h], [0, 0, 640, 400]);
  assert.equal(s.background, null);
  // The default pair of lights: some from everywhere, one from the viewer's upper left.
  assert.equal(s.lights.length, 1); assert.equal(s.ground, null); assert.ok(s.ambient[0] > 0.1 && s.ambient[0] < 0.5);
  assert.deepEqual(s.objects.map(o => o.kind), ['mesh', 'mesh', 'mesh', 'mesh', 'lines', 'lines', 'points', 'segments', 'segments', 'lines', 'mesh', 'segments']);
  const [box, glass, wire, normal, curve, loop, cloud, axes, grid, shaft, head] = s.objects;
  assert.ok(box.lit && !box.wireframe && box.side === 'front' && box.opacity === 1 && !box.vertexColors);
  nearAll(box.matrix.slice(12), [0, 0.5, 0, 1]);
  assert.ok(glass.opacity === 0.5 && glass.side === 'double' && glass.order === 2 && glass.lit);
  assert.ok(wire.wireframe && !wire.lit);
  assert.ok(normal.normalColors && normal.flat && !normal.lit);
  assert.deepEqual(curve.dash, [0.2, 0.1]); assert.equal(curve.width, 2);
  assert.equal(loop.dash, null);
  assert.ok(cloud.size === 4 && cloud.sizeAttenuation === false);
  assert.ok(axes.vertexColors && grid.vertexColors);
  nearAll(axes.color, [1, 1, 1], 0, 'vertex colours multiply white');
  assert.ok(!head.lit && shaft.kind === 'lines');
  // Three.js's camera matrices: the view takes the camera's position to the origin.
  const view = new T.Matrix4().fromArray(s.view);
  nearAll(new T.Vector3(4, 3, 5).applyMatrix4(view).toArray(), [0, 0, 0], 1e-9);
  nearAll(new T.Vector3(0, 0, 0).applyMatrix4(view).toArray(), [0, 0, -Math.hypot(4, 3, 5)], 1e-9);
  near(s.projection[5], 1 / Math.tan(22.5 * Math.PI / 180), 1e-9); near(s.projection[0], s.projection[5] / 1.6, 1e-9); assert.equal(s.projection[11], -1);
  // Its buffers: one per geometry, plain arrays.
  const ids = s.objects.map(o => o.geometry);
  assert.equal(new Set(ids).size, ids.length);
  for (const id of ids) validateBuffer(fig.buffer(id));
  assert.equal(fig.buffer(box.geometry).positions.length, 72); assert.equal(fig.buffer(box.geometry).indices.length, 36);
  assert.deepEqual(fig.buffer(loop.geometry).indices, [0, 1, 2, 3, 0], 'a loop comes back to its start');
  assert.equal(fig.buffer(axes.geometry).colors.length, 18);
  // f.orbit made it a drag and wheel target; the label is 2D text at the box's place on the screen.
  assert.ok(typeof s.drag === 'string' && typeof s.wheel === 'string');
  const label = texts(fig.frame).find(t => t.spans[0].t === 'the box');
  assert.ok(label && label.x > 250 && label.x < 390 && label.y > 150 && label.y < 300, JSON.stringify(label));
  assert.deepEqual(fig.frame.problems, []);
  picture('three', fig);
});

test('buffer ids: the same across frames, new when a geometry\'s data changes', () => {
  let box, tri, scene3, cameraRef, THREE3;
  const fig = figure({ width: 320, height: 200 }, f => {
    const { THREE, scene, camera } = f.three();
    THREE3 = THREE; scene3 = scene; cameraRef = camera;
    box = new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshStandardMaterial({ color: 'blue' }));
    tri = new THREE.Mesh(new THREE.BufferGeometry().setAttribute('position', new THREE.BufferAttribute(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]), 3)), new THREE.MeshBasicMaterial({ color: 'red', side: THREE.DoubleSide }));
    scene.add(box, tri);
    return () => { box.rotation.y += 0.1; f.render(scene, camera); };
  });
  const ids = () => scene3d(fig.frame)[0].objects.map(o => o.geometry);
  const first = ids();
  fig.redraw(); fig.redraw();
  assert.deepEqual(ids(), first, 'turning an object changes its matrix, not its buffer');
  if (!fig.real) assert.equal(fig.bufferCount(), 2);
  // Edit the triangle in place, as Three.js code does.
  tri.geometry.attributes.position.array[4] = 2;
  fig.redraw();
  assert.deepEqual(ids(), first, 'without needsUpdate nothing is sent (as in Three.js)');
  tri.geometry.attributes.position.needsUpdate = true;
  fig.redraw();
  const second = ids();
  assert.equal(second[0], first[0]); assert.notEqual(second[1], first[1]);
  assert.equal(fig.buffer(second[1]).positions[4], 2);
  // setAttribute and setIndex are changes too; ids are never reused.
  tri.geometry.setIndex([0, 2, 1]);
  fig.redraw();
  assert.ok(!first.includes(ids()[1]) && ids()[1] !== second[1]);
  // A geometry made again with the same numbers (as a draw function that rebuilds its scene does) keeps the id.
  const before = ids()[0];
  box.geometry = new THREE3.BoxGeometry();
  fig.redraw();
  assert.equal(ids()[0], before);
  box.geometry = new THREE3.BoxGeometry(1, 1, 1.5);
  fig.redraw();
  assert.notEqual(ids()[0], before);
});

test('buffers nothing draws any more are given back; one drawn again is sent again', () => {
  let wave, still, THREE3, phase = 0;
  const fig = figure({ width: 320, height: 200 }, f => {
    const { THREE, scene, camera } = f.three();
    THREE3 = THREE;
    wave = new THREE.Mesh(new THREE.PlaneGeometry(2, 2, 8, 8), new THREE.MeshStandardMaterial({ color: 'blue', side: THREE.DoubleSide }));
    still = new THREE.Mesh(new THREE.SphereGeometry(0.5, 8, 6), new THREE.MeshStandardMaterial({ color: 'red' }));
    scene.add(wave, still);
    return () => {
      // A surface that moves every frame, Three.js's way: edit the positions, say so.
      const p = wave.geometry.attributes.position;
      for (let i = 0; i < p.count; i++) p.setZ(i, Math.sin(p.getX(i) * 3 + phase));
      phase += 0.1;
      f.render(scene, camera);
    };
  });
  const ids = () => scene3d(fig.frame)[0].objects.map(o => o.geometry);
  const first = ids();
  const seen = new Set(first);
  for (let i = 0; i < 300; i++) { fig.redraw(); ids().forEach(id => seen.add(id)); }
  assert.equal(seen.size, 302, 'the wave is a new buffer every frame, the sphere one for good');
  assert.equal(ids()[1], first[1]);
  for (const id of ids()) validateBuffer(fig.buffer(id));
  const kept = [...seen].filter(id => fig.kit.release ? fig.buffer(id) != null : true).length;
  if (fig.kit.release) assert.ok(kept < 40, `${kept} buffers are still held, of ${seen.size} made`);
  assert.equal(fig.buffer(first[0]), fig.kit.release ? null : fig.buffer(first[0]));
  // Hidden for a long while, the sphere's buffer goes too; shown again, it is sent again.
  still.visible = false;
  for (let i = 0; i < 100; i++) fig.redraw();
  still.visible = true;
  fig.redraw();
  const again = ids()[1];
  validateBuffer(fig.buffer(again));
  if (fig.kit.release) assert.notEqual(again, first[1], 'ids are never reused');
});

test('materials: what the format has is read, what it hasn\'t is a problem of the frame', () => {
  const fig = figure({ width: 320, height: 200 }, f => {
    const { THREE, scene, camera } = f.three();
    const m = new THREE.MeshStandardMaterial({ color: 'blue', metalness: 0.3, roughness: 0.6, map: { texture: true }, envMap: null, flatShading: true });
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(), m);
    mesh.castShadow = true;
    const g = new THREE.BoxGeometry();
    g.setAttribute('color', new THREE.BufferAttribute(new Float32Array(72).fill(0.5), 3));
    scene.add(mesh, new THREE.Mesh(g, new THREE.MeshLambertMaterial({ vertexColors: true, color: 0xffffff })), new THREE.Mesh(g, new THREE.MeshLambertMaterial({ vertexColors: true, color: 'red' })));
    scene.add(new THREE.Mesh(g, [new THREE.MeshBasicMaterial({ color: 'green' }), new THREE.MeshBasicMaterial({ color: 'red' })]));
    scene.add(new THREE.Mesh(g, new THREE.MeshBasicMaterial({ color: 'green', opacity: 0.3 })));
    scene.add(new THREE.PointLight(0xffffff, 1));
    return () => f.render(scene, camera);
  });
  const [a, white, red, multi, opaque] = scene3d(fig.frame)[0].objects;
  assert.ok(a.flat && a.lit);
  nearAll(white.color, [1, 1, 1]); assert.ok(white.vertexColors);
  nearAll(red.color, palette('red'));
  nearAll(multi.color, palette('green'));
  assert.equal(opaque.opacity, 1, 'opacity without transparent changes nothing, as in Three.js');
  const p = fig.frame.problems;
  assert.ok(p.some(x => /MeshStandardMaterial\.map is ignored: textures aren't drawn/.test(x)), p.join('\n'));
  assert.ok(p.some(x => /envMap is ignored/.test(x)) && !p.some(x => /metalness|roughness/.test(x)));
  assert.ok(p.some(x => /castShadow and receiveShadow are ignored/.test(x)));
  assert.ok(p.some(x => /one material per object/.test(x)));
  assert.ok(p.some(x => /PointLight is drawn as a DirectionalLight/.test(x)));
  assert.equal(new Set(p).size, p.length, 'each said once');
});

test('lights: Three.js\'s kinds, in linear light, never past what a surface can show', () => {
  const lit = build => { const fig = figure({ width: 320, height: 200 }, f => { const { THREE, scene, camera } = f.three(); build(THREE, scene); scene.add(new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshStandardMaterial({ color: 'blue' }))); f.render(scene, camera); }); return validate(scene3d(fig.frame)[0]); };
  let s = lit((THREE, scene) => { scene.add(new THREE.AmbientLight(0xffffff, 0.4)); const d = new THREE.DirectionalLight(0xffffff, 0.8); d.position.set(0, 10, 0); scene.add(d); });
  nearAll(s.ambient, [0.4, 0.4, 0.4], 1e-9); nearAll(s.lights[0].direction, [0, 1, 0], 1e-9); nearAll(s.lights[0].color, [0.8, 0.8, 0.8], 1e-9);
  // A light aimed at a target shines from its position towards it.
  s = lit((THREE, scene) => { const d = new THREE.DirectionalLight('ink', 1); d.position.set(5, 5, 0); d.target.position.set(5, 0, 0); scene.add(d, d.target); });
  nearAll(s.lights[0].direction, [0, 1, 0], 1e-9); nearAll(s.ambient, [0, 0, 0]);
  // Today's Three.js examples write intensities of 3 and π: the total is scaled back.
  s = lit((THREE, scene) => { scene.add(new THREE.AmbientLight(0xffffff, Math.PI), new THREE.DirectionalLight(0xffffff, 3)); });
  near(s.ambient[0] + s.lights[0].color[0], 1.25, 1e-9); near(s.ambient[0] / s.lights[0].color[0], Math.PI / 3, 1e-9);
  // A hemisphere: the sky's colour from above, the ground's from below (ambient light added to both).
  s = lit((THREE, scene) => { scene.add(new THREE.HemisphereLight(0xffffff, 0x000000, 0.6), new THREE.AmbientLight(0xffffff, 0.1)); });
  nearAll(s.ambient, [0.7, 0.7, 0.7], 1e-9); nearAll(s.ground, [0.1, 0.1, 0.1], 1e-9); assert.equal(s.lights.length, 0);
  // A coloured light is its colour, in linear light: sRGB 0.5 is 0.214.
  s = lit((THREE, scene) => { const c = new THREE.Color(); c.setRGB(0.5, 0.5, 0.5); const a = new THREE.AmbientLight(0xffffff, 1); a.color = c; scene.add(a); });
  near(s.ambient[0], 0.21404, 1e-4);
});

test('the default light shows a blue box as three different faces', () => {
  const fig = figure({ width: 320, height: 240 }, f => {
    const { THREE, scene, camera } = f.three({ position: [3, 2.4, 4] });
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(2, 2, 2), new THREE.MeshStandardMaterial({ color: 'blue' })));
    f.orbit(camera);
    return () => f.render(scene, camera);
  });
  const faces = () => {
    const s = scene3d(fig.frame)[0], img = rasterize(fig, s, 1);
    // Sample each visible face's middle: project it by the frame's own matrices.
    const vp = new T.Matrix4().fromArray(s.projection).multiply(new T.Matrix4().fromArray(s.view));
    const eye = new T.Vector3(0, 0, 0).applyMatrix4(new T.Matrix4().fromArray(s.view).invert());
    const out = [];
    for (const n of [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]) {
      if (eye.x * n[0] + eye.y * n[1] + eye.z * n[2] <= 1.05) continue;
      const p = new T.Vector3(...n).applyMatrix4(vp), x = Math.round((p.x * 0.5 + 0.5) * img.width), y = Math.round((0.5 - p.y * 0.5) * img.height), i = (y * img.width + x) * 4;
      assert.equal(img.data[i + 3], 255, 'a face is drawn');
      out.push(0.2126 * img.data[i] + 0.7152 * img.data[i + 1] + 0.0722 * img.data[i + 2]);
      assert.ok(img.data[i + 2] > img.data[i], 'and is blue');
    }
    return out.sort((a, b) => a - b);
  };
  const check = where => {
    const l = faces();
    assert.equal(l.length, 3, `three faces show ${where}`);
    assert.ok(l[1] - l[0] > 14 && l[2] - l[1] > 14, `the three faces are told apart ${where}: ${l.map(v => v.toFixed(0))}`);
    assert.ok(l[0] > 30 && l[2] < 235, `none is black or blown out ${where}: ${l.map(v => v.toFixed(0))}`);
  };
  check('at first');
  picture('default-light', fig);
  // The light turns with the camera: still three after turning the scene a third of the way round.
  const drag = scene3d(fig.frame)[0].drag;
  fig.event({ k: 'grab', handle: drag }); fig.event({ k: 'drag', handle: drag, x: 100, y: 100 });
  fig.event({ k: 'drag', handle: scene3d(fig.frame)[0].drag, x: 130, y: 100 }); fig.event({ k: 'drag', handle: scene3d(fig.frame)[0].drag, x: 160, y: 100 });
  check('after a quarter turn');
  picture('default-light-turned', fig);
});

test('f.orbit is OrbitControls: a drag turns about the target, the wheel moves in and out', () => {
  let camera, controls;
  const fig = figure({ width: 640, height: 400 }, f => {
    const three = f.three({ position: [4, 3, 5], lookAt: [0, 0.5, 0] });
    camera = three.camera;
    three.scene.add(new three.THREE.Mesh(new three.THREE.BoxGeometry(), new three.THREE.MeshStandardMaterial({ color: 'blue' })));
    controls = f.orbit(camera, { minDistance: 2, maxDistance: 20 });
    assert.equal(f.orbit(camera), controls, 'asking again gives the same controls');
    return () => f.render(three.scene, camera);
  });
  const handle = k => scene3d(fig.frame)[0][k];
  const target = new T.Vector3(0, 0.5, 0), distance = () => camera.position.distanceTo(target);
  nearAll(controls.target.toArray(), [0, 0.5, 0]);
  const d0 = distance(), az0 = controls.getAzimuthalAngle(), polar0 = controls.getPolarAngle();
  fig.event({ k: 'grab', handle: handle('drag') });
  fig.event({ k: 'drag', handle: handle('drag'), x: 300, y: 200 });
  near(controls.getAzimuthalAngle(), az0, 1e-12, 'the first move of a drag only says where it began:');
  fig.event({ k: 'drag', handle: handle('drag'), x: 340, y: 200 });
  near(distance(), d0, 1e-9, 'a drag keeps the distance:');
  // OrbitControls' pace: the drawing's height is a full turn.
  near(controls.getAzimuthalAngle(), az0 - 2 * Math.PI * 40 / 400, 1e-9, 'azimuth');
  near(controls.getPolarAngle(), polar0, 1e-9, 'a sideways drag leaves the height');
  // The camera still looks at the target.
  nearAll(camera.getWorldDirection(new T.Vector3()).toArray(), target.clone().sub(camera.position).normalize().toArray(), 1e-9);
  nearAll(new T.Vector3().copy(target).applyMatrix4(new T.Matrix4().fromArray(scene3d(fig.frame)[0].view)).toArray(), [0, 0, -d0], 1e-9, 'and the frame has the new view');
  // Dragging far down takes the camera over the top, and stops at the pole: it never flips.
  for (let y = 200; y <= 2000; y += 30) fig.event({ k: 'drag', handle: handle('drag'), x: 340, y });
  assert.ok(controls.getPolarAngle() > 0 && controls.getPolarAngle() < 1e-5, `polar ${controls.getPolarAngle()}`);
  near(distance(), d0, 1e-9);
  assert.ok(camera.position.y > 0 && new T.Vector3(0, 1, 0).applyQuaternion(camera.quaternion).y >= 0, 'the right way up');
  for (let y = 2000; y >= -2000; y -= 30) fig.event({ k: 'drag', handle: handle('drag'), x: 340, y });
  assert.ok(Math.PI - controls.getPolarAngle() < 1e-5 && controls.getPolarAngle() < Math.PI);
  // The wheel: away from the learner is nearer, by 5% a notch, within the limits.
  controls.turn(0, -1, 1);
  const d1 = distance();
  fig.event({ k: 'wheel', handle: handle('wheel'), dy: -100, x: 320, y: 200 });
  near(distance(), d1 * 0.95, 1e-9);
  fig.event({ k: 'wheel', handle: handle('wheel'), dy: 100, x: 320, y: 200 });
  near(distance(), d1, 1e-9);
  for (let i = 0; i < 200; i++) fig.event({ k: 'wheel', handle: handle('wheel'), dy: -300, x: 320, y: 200 });
  near(distance(), 2, 1e-9, 'minDistance');
  for (let i = 0; i < 200; i++) fig.event({ k: 'wheel', handle: handle('wheel'), dy: 300, x: 320, y: 200 });
  near(distance(), 20, 1e-9, 'maxDistance');
});

test('f.orbit is told where each drag begins: a new grab never turns the scene by the jump', () => {
  let camera, controls;
  const fig = figure({ width: 640, height: 400 }, f => { const three = f.three(); camera = three.camera; controls = f.orbit(camera); return () => f.render(three.scene, camera); });
  const handle = () => scene3d(fig.frame)[0].drag;
  const grab = (x, y) => fig.event({ k: 'grab', handle: handle(), x, y });
  const drag = (x, y) => fig.event({ k: 'drag', handle: handle(), x, y });
  // A grab with the pointer's place: the first move already turns, from there.
  const a0 = controls.getAzimuthalAngle();
  grab(100, 100); drag(110, 100);
  const a1 = controls.getAzimuthalAngle();
  near(a1, a0 - 2 * Math.PI * 10 / 400, 1e-9);
  // Let go, and down again at once, far away or a pixel away: no turn for the jump itself.
  grab(500, 300);
  near(controls.getAzimuthalAngle(), a1, 1e-12);
  drag(510, 300);
  const a2 = controls.getAzimuthalAngle();
  near(a2, a1 - 2 * Math.PI * 10 / 400, 1e-9);
  grab(511, 300); drag(511, 300);
  near(controls.getAzimuthalAngle(), a2, 1e-12);
  // A grab that doesn't say where: the first move only says where the drag began.
  fig.event({ k: 'grab', handle: handle() });
  drag(40, 40);
  near(controls.getAzimuthalAngle(), a2, 1e-12);
  drag(50, 40);
  near(controls.getAzimuthalAngle(), a2 - 2 * Math.PI * 10 / 400, 1e-9);
  // Options: zoom off leaves the wheel to the page; an orthographic camera zooms by its zoom.
  const still = figure({ width: 300, height: 200 }, f => { const three = f.three({ orthographic: true }); const c = f.orbit(three.camera, { zoom: false }); assert.equal(c.enableZoom, false); return () => f.render(three.scene, three.camera); });
  assert.equal(scene3d(still.frame)[0].wheel, undefined);
  let oc;
  const ortho = figure({ width: 300, height: 200 }, f => { const three = f.three({ orthographic: 6 }); oc = three.camera; f.orbit(oc); return () => f.render(three.scene, oc); });
  near(scene3d(ortho.frame)[0].projection[5], 2 / 6, 1e-12, 'six units, top to bottom');
  assert.equal(scene3d(ortho.frame)[0].projection[11], 0);
  ortho.event({ k: 'wheel', handle: scene3d(ortho.frame)[0].wheel, dy: -100, x: 0, y: 0 });
  near(oc.zoom, 1 / 0.95, 1e-9);
});

test('f.orbit autoRotate runs on the engine\'s animation and stops when the learner takes hold', () => {
  let controls;
  const fig = figure({ width: 300, height: 200 }, f => { const three = f.three(); controls = f.orbit(three.camera, { autoRotate: true }); return () => f.render(three.scene, three.camera); });
  assert.ok(fig.animating());
  const a0 = controls.getAzimuthalAngle(), view0 = scene3d(fig.frame)[0].view.slice();
  fig.tick(0); fig.tick(100);
  // OrbitControls' default pace: a turn in 30 seconds.
  near(controls.getAzimuthalAngle(), a0 - 2 * Math.PI / 30 * 0.1, 1e-9);
  assert.notDeepEqual(scene3d(fig.frame)[0].view, view0, 'and the frame after the tick shows it');
  const drag = (x, y) => fig.event({ k: 'drag', handle: scene3d(fig.frame)[0].drag, x, y });
  drag(10, 10); drag(20, 10);
  assert.equal(controls.autoRotate, false);
  fig.tick(100);
  assert.ok(!fig.animating());
});

test('f.project and f.unproject are each other\'s inverse', () => {
  let camera, f3;
  const fig = figure({ width: 640, height: 400 }, f => {
    f3 = f;
    const three = f.three({ position: [4, 3, 5], lookAt: [0, 0, 0] });
    camera = three.camera;
    f.orbit(camera);
    return () => f.render(three.scene, camera, { x: 40, y: 20, width: 500, height: 300 });
  });
  // What the camera looks at is in the middle of where it draws.
  const mid = f3.project([0, 0, 0], camera);
  nearAll([mid.x, mid.y], [290, 170], 1e-9); assert.ok(mid.visible); near(mid.depth, Math.hypot(4, 3, 5), 1e-9);
  assert.equal(f3.project(new T.Vector3(40, 30, 50), camera).visible, false, 'behind the camera');
  assert.equal(f3.project([100, 0, 0], camera).visible, false, 'off to the side');
  for (const p of [[1, 0, 2], [-1.5, 0, 0.5], [0.3, 0, -2]]) {
    const s = f3.project(p, camera);
    nearAll(f3.unproject(s.x, s.y, camera, 'xz').toArray(), p, 1e-9, 'on the ground');
  }
  const q = [0.7, 1.2, -0.4], s = f3.project(q, camera);
  nearAll(f3.unproject(s.x, s.y, camera, { normal: [0, 1, 0], point: [0, 1.2, 0] }).toArray(), q, 1e-9);
  nearAll(f3.unproject(s.x, s.y, camera, new T.Plane(new T.Vector3(0, 1, 0), -1.2)).toArray(), q, 1e-9);
  nearAll(f3.unproject(s.x, s.y, camera, 'yz').toArray().slice(0, 1), [0], 1e-9);
  // No plane: the one through the orbit's target facing the camera, so a drag moves a point across the screen.
  const flat = f3.unproject(mid.x + 50, mid.y, camera);
  near(flat.clone().sub(camera.position).dot(camera.getWorldDirection(new T.Vector3())), Math.hypot(4, 3, 5), 1e-9);
  const back = f3.project(flat, camera);
  nearAll([back.x, back.y], [mid.x + 50, mid.y], 1e-9);
  // A ray that never meets the plane.
  camera.position.set(0, 1, 5); camera.lookAt(0, 1, 0);
  assert.equal(f3.unproject(290, 170, camera, 'xz'), null);
  assert.throws(() => f3.unproject(0, 0, camera, 'ab'), /'xy', 'xz', 'yz'/);
  assert.throws(() => f3.project([0, 0, 0]), /camera is a THREE.PerspectiveCamera/);
  assert.equal(fig.frame.error, null);
});

test('f.label3d: plain text by f.text, the format\'s HTML by f.label where the engine has it', () => {
  const at = [];
  const fig = figure({ width: 640, height: 400 }, f => {
    const { THREE, scene, camera } = f.three({ position: [0, 0, 5] });
    return () => {
      f.render(scene, camera);
      at.length = 0;
      at.push(f.label3d([1, 0, 0], 'plain', { dy: -6, fill: 'muted' }));
      at.push(f.label3d(new THREE.Vector3(-1, 0, 0), 'with <b>bold</b> and $x^2$', { width: 120 }));
      at.push(f.label3d([0, 0, 50], 'behind'));
    };
  });
  assert.equal(fig.frame.error, null, fig.frame.error);
  const plain = texts(fig.frame).find(t => t.spans[0].t === 'plain');
  near(plain.x, at[0].x, 1e-9); near(plain.y, at[0].y - 6, 1e-9); assert.equal(plain.s.anchor, 'middle'); assert.equal(plain.s.fill, 'muted');
  assert.ok(plain.x > 320 && Math.abs(plain.y - 194) < 1e-6);
  const rich = flatShapes(fig.frame.shapes).find(s => s.k === 'label');
  assert.ok(rich, 'HTML goes to f.label');
  assert.equal(rich.html, 'with <b>bold</b> and $x^2$'); assert.ok(rich.x < 320 && rich.width === 120); near(rich.x, at[1].x, 1e-9);
  assert.ok(at[0].visible && at[1].visible && !at[2].visible);
  assert.ok(!texts(fig.frame).some(t => t.spans[0].t === 'behind'), 'a point out of view gets no label');
});

test('f.label3d belongs to its scene: a backing, a probe for the host\'s depth test, inside the drawing, clear of other labels', () => {
  if (!real) return;
  const fig = figure({ width: 640, height: 400 }, f => {
    const { THREE, scene, camera } = f.three({ position: [0, 0, 5] });
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshStandardMaterial({ color: 'blue' })));
    return () => {
      f.render(scene, camera);
      f.label3d([0, 0, 0.6], 'near');
      f.label3d([0, 0.02, -2], 'far, and it would lie over the near one');
      f.label3d([2.6, 0, 0], 'a label at the right edge that would run past it');
      f.label3d([-1, 1, 0], 'bare', { plate: false, occlude: false });
      f.label3d([1, 1, 0], 'hidden when behind', { occlude: 'hide' });
    };
  });
  assert.equal(fig.frame.error, null, fig.frame.error);
  assert.deepEqual(fig.frame.problems, []);
  const scene = scene3d(fig.frame)[0], groups = flatShapes(fig.frame.shapes).filter(s => s.k === 'group' && s.children.some(c => c.k === 'text'));
  assert.equal(scene.id, 's0');
  const of = word => groups.find(g => g.children.some(c => c.k === 'text' && c.spans[0].t.startsWith(word)));
  const near_ = of('near'), far = of('far'), edge = of('a label'), bare = of('bare'), hide = of('hidden');
  // A backing of the card's colour at 85%, marked as the label's own; the probe names the scene and the world point.
  assert.equal(near_.children[0].k, 'rect'); assert.equal(near_.children[0].by, 'label3d'); assert.match(near_.children[0].s.fill, /^#[0-9a-f]{6}d9$/);
  assert.deepEqual(near_.probe, { scene: 's0', point: [0, 0, 0.6], hidden: 0.25 });
  assert.equal(hide.probe.hidden, 0);
  assert.ok(!bare.probe && bare.children.length === 1, 'plate: false and occlude: false leave the words alone');
  // The farther of two that would overlap moved clear (its group is shifted, or its box drawn elsewhere).
  const box = g => { const r = g.children[0], m = g.matrix || [1, 0, 0, 1, 0, 0]; return [r.x + m[4], r.y + m[5], r.w, r.h]; };
  const a = box(near_), b = box(far);
  assert.ok(a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1], `the far label is clear of the near one: ${a} / ${b}`);
  const e = box(edge);
  assert.ok(e[0] >= 2 && e[0] + e[2] <= 638, `a label is kept inside the drawing: ${e}`);
});

test('f.label3d: labels that can\'t be cleared are left out, and many of them are a problem', () => {
  if (!real) return;
  const fig = figure({ width: 300, height: 60 }, f => {
    const { scene, camera } = f.three({ position: [0, 0, 5] });
    return () => { f.render(scene, camera); for (let i = 0; i < 6; i++) f.label3d([0, 0, -i], 'the same place ' + i); };
  });
  const shown = texts(fig.frame).length;
  assert.ok(shown >= 1 && shown <= 3, `${shown} labels fit a drawing 60 high`);
  assert.ok(fig.frame.problems.some(p => /left out/.test(p)), fig.frame.problems.join('; '));
});

test('THREE.SpriteText and f.faceText: text in the scene, on the face turned to the camera, sized to it', () => {
  if (!real) return;
  let cube, sprite, free, camera_;
  const fig = figure({ width: 640, height: 400 }, f => {
    const { THREE, scene, camera } = f.three({ position: [0, 0, 6] });
    camera_ = camera;
    cube = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: 'blue' }));
    scene.add(cube);
    sprite = f.faceText(cube, 42);
    assert.equal(f.faceText(cube, 7), sprite, 'asked again, the same sprite');
    free = new THREE.SpriteText('free', 0.5, 'orange');
    free.position.set(2, 1, 0);
    free.backgroundColor = true;
    scene.add(free);
    f.orbit(camera);
    f.render(scene, camera);
  });
  assert.equal(fig.frame.error, null, fig.frame.error);
  assert.deepEqual(fig.frame.problems, []);
  const groups = () => flatShapes(fig.frame.shapes).filter(s => s.k === 'group' && s.probe);
  const seven = groups().find(g => g.children.some(c => c.k === 'text' && c.spans[0].t === '7'));
  assert.ok(seven, 'the face\'s text is drawn');
  // Seen from the front: on the +z face, a little in front of it; dark on a blue face.
  nearAll(seven.probe.point, [0, 0, 0.51], 1e-6);
  assert.equal(seven.probe.hidden, 0);
  const text = seven.children.find(c => c.k === 'text');
  near(text.x, 320, 1e-6); assert.equal(text.s.fill, 'bg'); assert.ok(text.s.size >= 10 && text.s.size <= 30, `size ${text.s.size}`);
  const label = groups().find(g => g.children.some(c => c.k === 'text' && c.spans[0].t === 'free'));
  assert.equal(label.children[0].k, 'rect'); assert.equal(label.children.find(c => c.k === 'text').s.fill, 'orange');
  // Turned to the side (a figure with no draw function): the text is now on the +x face.
  const handle = scene3d(fig.frame)[0].drag;
  fig.event({ k: 'grab', handle, x: 320, y: 200 }); fig.event({ k: 'drag', handle, x: 320, y: 200 }); fig.event({ k: 'drag', handle, x: 220, y: 200 });
  const turned = groups().filter(g => g.children.some(c => c.k === 'text' && c.spans[0].t === '7'));
  assert.ok(turned.length >= 1 && Math.abs(turned[0].probe.point[0]) > 0.5, `after the turn the first choice is a side face: ${JSON.stringify(turned.map(g => g.probe))}`);
  if (turned.length > 1) assert.deepEqual(turned[1].probe.unless, [turned[0].probe.point], 'a second choice shows only where the first can\'t be seen');
  // What Three.js has for text names what the format has.
  stops(f => { const { THREE } = f.three(); new THREE.CSS2DObject(); }, /THREE\.SpriteText\(text, textHeight, color\).*f\.faceText.*f\.label3d/);
  stops(f => { const { THREE } = f.three(); new THREE.TextGeometry('a'); }, /THREE\.SpriteText/);
  stops(f => { const { THREE, scene } = f.three(); f.faceText(scene, 'x'); }, /mesh is a THREE\.Mesh/);
});

test('f.fit frames an object as Three.js\'s idiom does, and f.three({ fit: true }) follows a scene that changes, easing', () => {
  if (!real) return;
  // Three.js's own idiom runs as written.
  const idiom = figure({ width: 640, height: 360 }, f => {
    const { THREE, scene, camera } = f.three();
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(4, 2, 1), new THREE.MeshStandardMaterial({ color: 'green' }));
    scene.add(mesh);
    const controls = f.orbit(camera);
    const box = new THREE.Box3().setFromObject(mesh), size = box.getSize(new THREE.Vector3()), center = box.getCenter(new THREE.Vector3());
    const maxDim = Math.max(size.x, size.y, size.z), fov = camera.fov * (Math.PI / 180);
    const cameraZ = Math.abs(maxDim / 2 / Math.tan(fov / 2)) * 1.5;
    camera.position.set(center.x, center.y, center.z + cameraZ);
    camera.lookAt(center);
    controls.target.copy(center);
    controls.update();
    near(camera.position.z, 2 / Math.tan(22.5 * Math.PI / 180) * 1.5, 1e-9);
    near(box.getBoundingSphere(new THREE.Sphere()).radius, Math.hypot(4, 2, 1) / 2, 1e-9);
    // f.fit: the box's corners just inside the view less its margin, the way the camera looks kept.
    f.render(scene, camera);
    f.fit(camera, mesh, { margin: 0.1 });
    const corners = [[-2, -1, 0.5], [2, 1, 0.5], [-2, 1, -0.5], [2, -1, -0.5]].map(p => f.project(p, camera));
    const xs = corners.map(p => p.x), ys = corners.map(p => p.y);
    assert.ok(Math.min(...xs) >= 63.9 && Math.max(...xs) <= 576.1 && Math.min(...ys) >= 35.9 && Math.max(...ys) <= 324.1, `inside the margins: ${xs} ${ys}`);
    assert.ok(Math.min(...xs) <= 64.5 || Math.min(...ys) <= 36.5, 'and touching them on one axis');
    assert.throws(() => f.fit(camera, 'the scene'), /the scene, an object of it, a THREE.Box3 or a list of points/);
  }); { const e = idiom.frame.error; if (e != null) assert.fail('the idiom figure: ' + JSON.stringify(e)); }
  // fit: true: framed at once at first, eased after a change.
  let ball;
  const fig = figure({ width: 640, height: 360 }, f => {
    const { THREE, scene, camera } = f.three({ position: [0, 0, 20], fit: true });
    ball = new THREE.Mesh(new THREE.BoxGeometry(2, 2, 2), new THREE.MeshStandardMaterial({ color: 'blue' }));
    scene.add(ball);
    return () => f.render(scene, camera);
  });
  const distance = () => scene3d(fig.frame)[0].camera.position[2];
  const first = distance();
  assert.ok(first < 10 && !fig.animating(), `framed at once: ${first}`);
  ball.scale.setScalar(0.25);
  fig.redraw();
  assert.ok(fig.animating() && Math.abs(distance() - first) < 1e-6, 'a change starts an ease from where the camera is');
  fig.tick(60);
  const mid = distance();
  assert.ok(mid < first && mid > first * 0.3, `on its way: ${mid}`);
  fig.tick(3000);
  fig.tick(16);
  assert.ok(!fig.animating() && distance() < first * 0.4, `settled nearer: ${distance()}`);
  // fit: true on a camera the learner turns: framed along the way it first looked, so turning a long block never moves the
  // camera in or out (on the box's outline, it would come nearer seen end on), and no further redraws follow a move.
  let controls;
  const block = figure({ width: 640, height: 400 }, f => {
    const { THREE, scene, camera } = f.three({ position: [7.5, 4, 7], fit: { margin: 0.12 } });
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(4.4, 3.2, 9), new THREE.MeshStandardMaterial({ color: 'blue' })));
    controls = f.orbit(camera);
    return () => f.render(scene, camera);
  });
  const reach = () => { const c = scene3d(block.frame)[0].camera; return Math.hypot(...c.position.map((v, i) => v - c.target[i])); };
  const handle = scene3d(block.frame)[0].drag, at = reach(), r = Math.hypot(4.4, 3.2, 9) / 2, ty = Math.tan(22.5 * Math.PI / 180) * 0.76;
  // Framed as seen from where it first looks: nearer than the bounding sphere needs.
  assert.ok(at < r / Math.sin(Math.atan(ty)) && at > r, `framed from the first view: ${at}`);
  block.event({ k: 'grab', handle, x: 300, y: 200 });
  for (let i = 1; i <= 40; i++) { block.event({ k: 'drag', handle, x: 300 + 9 * i, y: 200 + (i % 7) }); near(reach(), at, 2e-3, `after move ${i}`); assert.ok(!block.animating(), 'no easing while turning'); }
});

test('a figure with no draw function still turns: the shape follows its camera', () => {
  const fig = figure({ width: 320, height: 200 }, f => {
    const { THREE, scene, camera } = f.three();
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshStandardMaterial({ color: 'blue' })));
    f.orbit(camera);
    f.render(scene, camera);
  });
  const shape = scene3d(fig.frame)[0], before = shape.view.slice(), handle = shape.drag;
  fig.event({ k: 'grab', handle }); fig.event({ k: 'drag', handle, x: 10, y: 10 }); fig.event({ k: 'drag', handle, x: 60, y: 30 });
  const after = scene3d(fig.frame)[0];
  assert.notDeepEqual(after.view, before);
  validate(after);
  assert.equal(after.drag, handle, 'the same shape, the same handle');
});

test('zooming is a pinch unless the page gives the scene the plain wheel', () => {
  const make = (o, own) => figure({ width: 320, height: 200 }, f => { const three = f.three(); f.orbit(three.camera, o); return () => f.render(three.scene, three.camera, own); });
  const pinch = scene3d(make().frame)[0];
  assert.ok(typeof pinch.wheel === 'string');
  assert.equal(pinch.wheelMode, 'pinch', 'by default a plain wheel is the page\'s');
  const wheel = scene3d(make({ zoom: 'wheel' }).frame)[0];
  assert.ok(typeof wheel.wheel === 'string');
  assert.equal(wheel.wheelMode, undefined, 'zoom: \'wheel\' is an ordinary wheel handler');
  const none = scene3d(make({ zoom: false }).frame)[0];
  assert.equal(none.wheel, undefined); assert.equal(none.wheelMode, undefined);
  // The page's own wheel handler on the scene is an ordinary one.
  const own = scene3d(make({}, { wheel: () => {} }).frame)[0];
  assert.ok(typeof own.wheel === 'string'); assert.equal(own.wheelMode, undefined);
  assert.match(make({ zoom: 'scroll' }).frame.problems.join('\n'), /zoom is 'pinch'/);
  // A plot orbits the same way.
  const plot = figure({ width: 320, height: 240 }, f => { f.plot([{ type: 'scatter3d', x: [0, 1], y: [0, 1], z: [0, 1], mode: 'markers' }]); });
  assert.equal(scene3d(plot.frame)[0].wheelMode, 'pinch');
});

test('the shape says where its camera is and what it looks at', () => {
  const fig = figure({ width: 320, height: 200 }, f => { const three = f.three({ position: [0, 0, 5], lookAt: [0, 0, 0] }); f.orbit(three.camera); return () => f.render(three.scene, three.camera); });
  const s = scene3d(fig.frame)[0];
  assert.deepEqual(s.camera, { position: [0, 0, 5], target: [0, 0, 0], orthographic: false });
  fig.event({ k: 'wheel', handle: s.wheel, dy: -100, x: 0, y: 0 });
  near(scene3d(fig.frame)[0].camera.position[2], 4.75, 1e-9);
});

test('a theme change colours a figure with no draw function again', () => {
  const fig = figure({ width: 320, height: 200 }, f => {
    const { THREE, scene, camera } = f.three();
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(), new THREE.MeshStandardMaterial({ color: 'ink' })), new THREE.GridHelper(4, 4));
    f.orbit(camera);
    f.render(scene, camera, { background: 'card' });
  });
  const first = scene3d(fig.frame)[0], colour = first.objects[0].color.slice(), background = first.background;
  shown = Object.assign({}, PALETTE, { ink: '#101418', card: '#f4f5f7', line: '#c0c4cc', faint: '#8a90a0' });
  try {
    const frame = fig.real ? fig.redraw() : fig.recolour();
    assert.ok(frame, 'the frame is given again');
    const now = scene3d(frame)[0];
    assert.notDeepEqual(now.objects[0].color, colour);
    nearAll(now.objects[0].color, hexRgb('#101418'), 1e-6);
    assert.notEqual(now.background, background);
    assert.equal(now.drag, first.drag, 'the same shape, changed in place');
    validate(now);
  } finally { shown = PALETTE; }
});

// ----- Plotly's 3D traces
const grid20 = () => { const x = [], y = [], z = []; for (let i = 0; i < 20; i++) { x.push(-2 + 4 * i / 19); y.push(-2 + 4 * i / 19); } for (let i = 0; i < 20; i++) { z.push(x.map(xv => Math.sin(xv * 1.5) * Math.cos(y[i] * 1.5))); } return { x, y, z }; };

test('Plotly: a surface of a 20 × 20 grid is one mesh in boxed axes', () => {
  const { x, y, z } = grid20();
  const fig = figure({ width: 640, height: 420 }, f => { f.plot([{ type: 'surface', x, y, z, colorscale: 'Viridis', contours: { z: { show: true } } }], { title: 'A surface', scene: { xaxis: { title: 'x₁' }, zaxis: { title: { text: 'height' } } } }); });
  const s = validate(scene3d(fig.frame)[0]);
  const meshes = s.objects.filter(o => o.kind === 'mesh'), lines = s.objects.filter(o => o.kind === 'segments');
  assert.equal(meshes.length, 1); assert.equal(lines.length, 3, 'the contour lines, the grid and the outline with its ticks');
  const m = meshes[0], b = validateBuffer(fig.buffer(m.geometry));
  assert.equal(b.positions.length, 400 * 3); assert.equal(b.indices.length, 19 * 19 * 6); assert.equal(b.colors.length, 400 * 3);
  assert.ok(m.vertexColors && m.lit && m.side === 'double'); nearAll(m.color, [1, 1, 1]);
  // In the box: Plotly's z is up (the scene's y), each axis filling its side.
  const span = k => { const v = b.positions.filter((_, i) => i % 3 === k); return [Math.min(...v), Math.max(...v)]; };
  const spans = [span(0), span(1), span(2)];
  for (const sp of spans) near(sp[0], -sp[1], 1e-9);
  near(spans[0][1] / spans[2][1], 1, 1e-9, 'x and y have the same range, so the same side');
  near(spans[1][1] / spans[0][1], 2 * Math.max(...z.flat()) / 4, 1e-2, 'aspectmode data: z\'s side is in proportion');
  // Viridis: the lowest point is its dark violet, the highest its yellow.
  const low = b.positions.reduce((best, v, i) => (i % 3 === 1 && v < b.positions[best] ? i : best), 1), high = b.positions.reduce((best, v, i) => (i % 3 === 1 && v > b.positions[best] ? i : best), 1);
  nearAll(b.colors.slice(low - 1, low + 2), hexRgb('#440154'), 0.02); nearAll(b.colors.slice(high - 1, high + 2), hexRgb('#fde725'), 0.02);
  // Plotly's default eye, (1.25, 1.25, 1.25) with z up, looking at the box's middle.
  const eye = new T.Vector3(0, 0, 0).applyMatrix4(new T.Matrix4().fromArray(s.view).invert());
  nearAll(eye.toArray(), [1.25, 1.25, -1.25], 1e-9);
  nearAll([s.x, s.y, s.w, s.h], [0, 26, 640 - 62, 420 - 26]);
  // Words: the title, each axis's title and ticks, the colour bar's numbers; all inside the drawing.
  const words = texts(fig.frame), said = words.map(t => t.spans[0].t);
  for (const w of ['A surface', 'x₁', 'y', 'height', '−2', '2', '0']) assert.ok(said.includes(w), `"${w}" is among ${said.join(' ')}`);
  for (const t of words) assert.ok(t.x >= 0 && t.x <= 640 && t.y >= 0 && t.y <= 420, `${t.spans[0].t} at ${t.x}, ${t.y}`);
  assert.ok(fig.frame.shapes.some(g => g.k === 'group' && g.children.filter(c => c.k === 'rect').length === 32), 'a colour bar');
  picture('plotly-surface', fig);
  // It turns by dragging though nothing redraws; the words follow, and the ids stay.
  const handle = s.drag, before = s.view.slice(), tick = words.find(t => t.spans[0].t === 'x₁'), ids = s.objects.map(o => o.geometry);
  assert.ok(handle && s.wheel);
  fig.event({ k: 'grab', handle }); fig.event({ k: 'drag', handle, x: 300, y: 200 }); fig.event({ k: 'drag', handle, x: 330, y: 190 });
  const now = validate(scene3d(fig.frame)[0]);
  assert.notDeepEqual(now.view, before);
  const moved = texts(fig.frame).find(t => t.spans[0].t === 'x₁');
  assert.ok(Math.hypot(moved.x - tick.x, moved.y - tick.y) > 3, 'the axis title moved with the box');
  assert.deepEqual(now.objects.filter(o => o.kind === 'mesh').map(o => o.geometry), [ids[0]]);
  assert.deepEqual(fig.frame.problems, []);
  picture('plotly-surface-turned', fig);
});

test('Plotly: the box\'s far faces carry the grid, whichever way it is turned', () => {
  const { x, y, z } = grid20();
  for (const eye of [{ x: 1.25, y: 1.25, z: 1.25 }, { x: -1.6, y: 0.8, z: 0.6 }, { x: 0.4, y: -1.8, z: -0.9 }, { x: -1, y: -1, z: 2 }]) {
    const fig = figure({ width: 480, height: 360 }, f => { f.plot([{ type: 'surface', x, y, z, showscale: false }], { scene: { camera: { eye }, aspectmode: 'cube' } }); });
    const s = scene3d(fig.frame)[0], grid = s.objects.filter(o => o.kind === 'segments')[0], b = fig.buffer(grid.geometry);
    // Every grid line lies on a face of the cube that is on the far side from the eye (Plotly → scene: x, z, −y).
    const far = [eye.x > 0 ? -0.5 : 0.5, eye.z > 0 ? -0.5 : 0.5, eye.y > 0 ? 0.5 : -0.5];
    for (let i = 0; i < b.positions.length; i += 6) {
      const on = [0, 1, 2].some(k => Math.abs(b.positions[i + k] - far[k]) < 1e-9 && Math.abs(b.positions[i + 3 + k] - far[k]) < 1e-9);
      assert.ok(on, `a grid line of eye ${JSON.stringify(eye)} is on a far face`);
    }
    assert.equal(s.w, 480, 'no colour bar, the whole width');
    for (const t of texts(fig.frame)) assert.ok(t.x > -5 && t.x < 485 && t.y > 0 && t.y < 365, `${t.spans[0].t} at ${t.x.toFixed(0)}, ${t.y.toFixed(0)} for eye ${JSON.stringify(eye)}`);
  }
});

test('Plotly: scatter3d as markers, lines and text', () => {
  const n = 60, t = Array.from({ length: n }, (_, i) => i / (n - 1) * 6 * Math.PI);
  const helix = { type: 'scatter3d', mode: 'lines', name: 'path', x: t.map(Math.cos), y: t.map(Math.sin), z: t.map(v => v / 6), line: { width: 4, color: 'violet' } };
  const dots = { type: 'scatter3d', mode: 'markers+text', name: 'samples', x: [1, 0, -1, 0], y: [0, 1, 0, -1], z: [0, 1, 2, 3], text: ['a', 'b', 'c', 'd'], marker: { size: 9, color: [0, 1, 2, 3], colorscale: 'Plasma', symbol: 'diamond' } };
  const bubbles = { type: 'scatter3d', mode: 'markers', x: [0.5, -0.5, 0.2], y: [0.5, 0.2, -0.6], z: [0.5, 1.5, 2.5], marker: { size: [6, 14, 6], color: '#ef4444', opacity: 0.8 }, showlegend: false };
  const fig = figure({ width: 600, height: 400 }, f => { f.plot([helix, dots, bubbles], { scene: { aspectmode: 'cube', zaxis: { range: [0, 4] } } }); });
  const s = validate(scene3d(fig.frame)[0]);
  const path3 = s.objects.find(o => o.kind === 'segments' && o.width === 4);
  assert.ok(path3); nearAll(path3.color, palette('violet'));
  assert.equal(fig.buffer(path3.geometry).positions.length, (n - 1) * 6);
  const points = s.objects.filter(o => o.kind === 'points');
  assert.equal(points.length, 3, 'one object for the four samples, one per bubble size');
  const samples = points.find(o => o.size === 9);
  assert.ok(samples.vertexColors && samples.sizeAttenuation === false);
  nearAll(fig.buffer(samples.geometry).colors.slice(0, 3), hexRgb('#0d0887'), 0.02, 'Plasma\'s first colour');
  // In a cube, with z from 0 to 4: the second sample (z = 1) is a quarter of the way up.
  near(fig.buffer(samples.geometry).positions[4], -0.25, 1e-9);
  const big = points.find(o => o.size === 14), small = points.find(o => o.size === 6);
  assert.equal(fig.buffer(big.geometry).positions.length, 3); assert.equal(fig.buffer(small.geometry).positions.length, 6);
  nearAll(big.color, palette('red')); near(big.opacity, 0.8);
  const said = texts(fig.frame).map(t => t.spans[0].t);
  for (const w of ['a', 'b', 'c', 'd', 'path', 'samples', 'x', 'y', 'z', '4']) assert.ok(said.includes(w), `"${w}" in ${said.join(' ')}`);
  assert.deepEqual(fig.frame.problems, ['scatter3d.marker.symbol is ignored']);
  picture('plotly-scatter3d', fig);
});

test('Plotly: mesh3d by its triangles, and cones for a field of vectors', () => {
  const fig = figure({ width: 520, height: 400 }, f => {
    f.plot([{ type: 'mesh3d', x: [0, 1, 0, 0], y: [0, 0, 1, 0], z: [0, 0, 0, 1], i: [0, 0, 0, 1], j: [1, 2, 3, 2], k: [2, 3, 1, 3], intensity: [0, 0.3, 0.6, 1], colorscale: 'Blues', opacity: 0.9, flatshading: true }], { scene: { camera: { eye: { x: 1.6, y: 1.2, z: 0.9 } } } });
  });
  const s = validate(scene3d(fig.frame)[0]), m = s.objects.find(o => o.kind === 'mesh'), b = validateBuffer(fig.buffer(m.geometry));
  assert.equal(b.positions.length, 12); assert.deepEqual(b.indices, [0, 1, 2, 0, 2, 3, 0, 3, 1, 1, 2, 3]);
  assert.ok(m.flat && m.vertexColors && m.opacity === 0.9);
  nearAll(b.colors.slice(0, 3), palette('bg'), 1e-6, 'Blues starts at the page\'s background'); nearAll(b.colors.slice(9, 12), palette('blue'), 1e-6);
  const eye = new T.Vector3(0, 0, 0).applyMatrix4(new T.Matrix4().fromArray(s.view).invert());
  nearAll(eye.toArray(), [1.6, 0.9, -1.2], 1e-9, 'camera.eye, z up');
  picture('plotly-mesh3d', fig);
  const pts = [];
  for (let i = 0; i < 4; i++) for (let j = 0; j < 4; j++) for (let k = 0; k < 3; k++) pts.push([i - 1.5, j - 1.5, k - 1]);
  const field = figure({ width: 520, height: 400 }, f => {
    f.plot([{ type: 'cone', x: pts.map(p => p[0]), y: pts.map(p => p[1]), z: pts.map(p => p[2]), u: pts.map(p => -p[1]), v: pts.map(p => p[0]), w: pts.map(() => 0.3), sizeref: 0.8, colorscale: 'Turbo' }], {});
  });
  const fs3 = validate(scene3d(field.frame)[0]), cones = fs3.objects.find(o => o.kind === 'mesh'), cb = validateBuffer(field.buffer(cones.geometry));
  assert.equal(cb.positions.length, pts.length * 12 * 3, 'a tip, a base middle and ten rim points each');
  assert.equal(cb.indices.length, pts.length * 20 * 3);
  // The first cone points along its vector: (u, v, w) = (1.5, −1.5, 0.3) in the data is (x, z up, −y) in the scene.
  const tip = cb.positions.slice(0, 3), base = cb.positions.slice(3, 6), d = tip.map((v, i) => v - base[i]);
  assert.ok(d[0] > 0 && d[2] > 0 && d[1] > 0 && Math.abs(d[0] - d[2]) < 0.35 * Math.abs(d[0]), `direction ${d}`);
  picture('plotly-cone', field);
});

test('Plotly: what isn\'t drawn says so, and 2D plots go where they went', () => {
  const run = (data, layout) => figure({ width: 400, height: 300 }, f => { f.plot(data, layout); });
  const fails = (data, pattern) => stops(f => { f.plot(data, {}); }, pattern);
  fails([{ type: 'surface', z: [[0, 1], [1, 0]] }, { type: 'bar', x: [1], y: [2] }], /not both in one plot: "bar" is 2D/);
  fails([{ type: 'isosurface', x: [0], y: [0], z: [0], value: [1] }], /"isosurface" isn't drawn.*scatter3d, surface, mesh3d, cone/);
  fails([{ type: 'mesh3d', x: [0, 1, 0], y: [0, 0, 1], z: [0, 0, 0] }], /needs its triangles: i, j and k/);
  fails([{ type: 'surface', z: [1, 2, 3] }], /z as a grid/);
  fails([{ type: 'scatter3d', x: [1, 2], y: [1], z: [1, 2] }], /y has 1 values where x has 2/);
  fails([{ type: 'surface', z: [[0, 1], [1, 0]], colorscale: 'Sunset' }], /Sunset.*Viridis/s);
  const odd = run([{ type: 'surface', z: [[0, 1], [1, 0]], hidesurface: true, colorscale: [[0, 'blue'], [1, '#ff0000']] }], { scene: { annotations: [] } });
  assert.equal(odd.frame.error, null, odd.frame.error);
  assert.deepEqual(odd.frame.problems.sort(), ['layout.scene.annotations is ignored', 'surface.hidesurface is ignored']);
  // A plot of 2D traces is the charts' still.
  const flat = run([{ type: 'scatter', x: [1, 2], y: [3, 4] }], {});
  assert.equal(flat.frame.error, null, flat.frame.error); assert.equal(scene3d(flat.frame).length, 0); assert.ok(flat.frame.shapes.length > 0);
  // A plot drawn again each draw keeps the camera the learner left it with.
  const { x, y, z } = grid20();
  const live = figure({ width: 400, height: 300 }, f => () => { f.plot([{ type: 'surface', x, y, z: z.map(r => r.slice()) }], {}); });
  const view0 = scene3d(live.frame)[0].view.slice(), handle = () => scene3d(live.frame)[0].drag;
  live.event({ k: 'grab', handle: handle() }); live.event({ k: 'drag', handle: handle(), x: 100, y: 100 }); live.event({ k: 'drag', handle: handle(), x: 150, y: 90 });
  const view1 = scene3d(live.frame)[0].view.slice(), ids1 = scene3d(live.frame)[0].objects.map(o => o.geometry);
  assert.notDeepEqual(view1, view0);
  live.redraw();
  assert.deepEqual(scene3d(live.frame)[0].view, view1, 'a redraw from anything else keeps the turn');
  assert.deepEqual(scene3d(live.frame)[0].objects.map(o => o.geometry), ids1, 'and the same buffers, though the data\'s arrays are new');
});

test('the frames this module writes are drawn by the rasterizer', () => {
  const fig = figure({ width: 320, height: 200 }, f => {
    const { THREE, scene, camera } = f.three({ position: [3, 2.5, 4] });
    scene.background = 'bg';
    scene.add(new THREE.Mesh(new THREE.SphereGeometry(1, 24, 12), new THREE.MeshStandardMaterial({ color: 'green' })), new THREE.GridHelper(4, 8), new THREE.AxesHelper(1.5));
    return () => f.render(scene, camera);
  });
  const s = validate(scene3d(fig.frame)[0]);
  assert.equal(s.background, '#14161cff');
  const img = rasterize(fig, s, 1, 'interactive'), mid = (100 * 320 + 160) * 4;
  assert.deepEqual([img.width, img.height, img.data.length], [320, 200, 320 * 200 * 4]);
  assert.ok(img.data[mid + 1] > img.data[mid] && img.data[mid + 1] > img.data[mid + 2] && img.data[mid + 3] === 255, 'the sphere is green in the middle');
  assert.deepEqual(Array.from(img.data.slice(0, 4)), [0x14, 0x16, 0x1c, 255], 'the background in the corner');
});

// ---------- run ----------
let failed = 0;
for (const [name, fn] of tests) {
  try { fn(); console.log(`ok    ${name}`); } catch (e) { failed++; console.log(`FAIL  ${name}\n      ${String(e && e.stack || e).split('\n').slice(0, 6).join('\n      ')}`); }
}
console.log(`\n${tests.length - failed} of ${tests.length} passed (${real ? 'in the engine: core.js and its modules' : 'in the test\'s own engine, which is the module interface of docs/learn-visuals.md and nothing more'})`);
if (failed) process.exit(1);
