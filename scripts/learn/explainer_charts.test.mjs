#!/usr/bin/env node
// The format's charts (native/crates/learn/explainer/charts.js; the contract
// is docs/learn-visuals.md → Charts, the reference docs/learn-explainer-format.md
// → Charts), run in the figure engine with a stub host:
//
// - every figure of the gallery (fixtures/charts-gallery.html: each trace
//   type, layout feature and Chart.js option, written as for the library)
//   draws without a problem, inside its drawing, with no text over other
//   text, at two text widths (the app's glyphs aren't the browser's), and
//   answers the pointer with a tooltip that stays inside;
// - the numbers that matter are right: ticks, formats, histogram counts, box
//   quartiles, stacked sums, contour levels, sankey flows, the axes given back;
// - what isn't read is said, what can't be drawn stops the figure with the
//   list of what can, and the reference lists every attribute that is read.
//
//   node scripts/learn/explainer_charts.test.mjs [--verbose] [--only fig-id]
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '../..');
const source = execFileSync('python3', [join(here, 'build_runtime.py'), '--engine'], { encoding: 'utf8', maxBuffer: 64 << 20 });
const galleryPath = join(root, 'native/crates/learn/explainer/fixtures/charts-gallery.html');
const verbose = process.argv.includes('--verbose');
const only = process.argv.includes('--only') ? process.argv[process.argv.indexOf('--only') + 1] : null;

let passed = 0;
const failures = [];
function test(name, fn) {
  try { fn(); passed++; } catch (e) { failures.push(`${name}: ${e.message}`); }
}
// Values from the engine's own global, compared as plain data.
const plain = v => v === undefined ? null : JSON.parse(JSON.stringify(v));
const same = (a, b, message) => message === undefined ? assert.deepEqual(plain(a), plain(b)) : assert.deepEqual(plain(a), plain(b), message);
const near = (a, b, tolerance, message) => assert.ok(Math.abs(a - b) <= tolerance, `${message || 'value'}: ${a} isn't within ${tolerance} of ${b}`);

// ---------- the engine, with a host that measures text as a monospace font would ----------
// `em` is a glyph's width as a share of the font size (0.6 for most monospace fonts).
function engine(em = 0.6) {
  const sandbox = {};
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox, { filename: 'engine.js' });
  const state = { now: 0 };
  const host = {
    measure: (spans, s) => { const size = +(s && s.size) || 14; return { width: spans.reduce((a, sp) => a + [...sp.t].length * (+sp.size || size) * em, 0), height: size * 1.2 }; },
    measureHtml: (html, width) => ({ width: width ?? 120, height: 40 }),
    now: () => state.now, label: () => null, checked: () => null, palette: () => null,
  };
  const core = sandbox.ExplainerCore.create(host);
  return {
    core, sandbox, em, Charts: sandbox.ExplainerCharts,
    mount(options, setup) { const i = core.define(options, setup); return [i, core.mount(i)]; },
    // One figure's chart: the frame, and what the chart gave back.
    draw(width, height, make) { let out; const [i, frame] = this.mount({ width, height }, f => { out = make(f); }); return { i, frame, out }; },
  };
}

// ---------- a frame's geometry ----------
const apply = (m, [x, y]) => m ? [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]] : [x, y];
const compose = (m, n) => !m ? n : !n ? m : [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
// An SVG arc (endpoint form) as points along it.
function arcPoints(x1, y1, rx, ry, rotation, large, sweep, x2, y2) {
  if (!rx || !ry) return [[x2, y2]];
  const phi = rotation * Math.PI / 180, cos = Math.cos(phi), sin = Math.sin(phi);
  const dx = (x1 - x2) / 2, dy = (y1 - y2) / 2, xp = cos * dx + sin * dy, yp = -sin * dx + cos * dy;
  const lambda = xp * xp / (rx * rx) + yp * yp / (ry * ry);
  if (lambda > 1) { rx *= Math.sqrt(lambda); ry *= Math.sqrt(lambda); }
  const den = rx * rx * yp * yp + ry * ry * xp * xp, co = (large === sweep ? -1 : 1) * Math.sqrt(Math.max(0, (rx * rx * ry * ry - den) / (den || 1)));
  const cxp = co * rx * yp / ry, cyp = -co * ry * xp / rx, cx = cos * cxp - sin * cyp + (x1 + x2) / 2, cy = sin * cxp + cos * cyp + (y1 + y2) / 2;
  const angle = (ux, uy, vx, vy) => { const a = Math.atan2(ux * vy - uy * vx, ux * vx + uy * vy); return a; };
  const t1 = angle(1, 0, (xp - cxp) / rx, (yp - cyp) / ry);
  let dt = angle((xp - cxp) / rx, (yp - cyp) / ry, (-xp - cxp) / rx, (-yp - cyp) / ry);
  if (!sweep && dt > 0) dt -= 2 * Math.PI; else if (sweep && dt < 0) dt += 2 * Math.PI;
  const out = [];
  for (let i = 1; i <= 24; i++) { const t = t1 + dt * i / 24, ex = rx * Math.cos(t), ey = ry * Math.sin(t); out.push([cos * ex - sin * ey + cx, sin * ex + cos * ey + cy]); }
  return out;
}
// Points on a path (M, L, H, V, C, Q, A, Z; absolute, as the charts write them). A curve's are its ends and control points.
function pathPoints(d) {
  const out = [], re = /([MLHVCQAZ])([^MLHVCQAZ]*)/gi;
  let x = 0, y = 0, m;
  while ((m = re.exec(d))) {
    const c = m[1], n = (m[2].match(/-?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi) || []).map(Number);
    if (c === 'M' || c === 'L') for (let i = 0; i + 1 < n.length; i += 2) { x = n[i]; y = n[i + 1]; out.push([x, y]); }
    else if (c === 'H') { x = n[0]; out.push([x, y]); } else if (c === 'V') { y = n[0]; out.push([x, y]); }
    else if (c === 'C') for (let i = 0; i + 5 < n.length; i += 6) { out.push([n[i], n[i + 1]], [n[i + 2], n[i + 3]], [n[i + 4], n[i + 5]]); x = n[i + 4]; y = n[i + 5]; }
    else if (c === 'Q') for (let i = 0; i + 3 < n.length; i += 4) { out.push([n[i], n[i + 1]], [n[i + 2], n[i + 3]]); x = n[i + 2]; y = n[i + 3]; }
    else if (c === 'A') for (let i = 0; i + 6 < n.length; i += 7) { out.push(...arcPoints(x, y, n[i], n[i + 1], n[i + 2], n[i + 3], n[i + 4], n[i + 5], n[i + 6])); x = n[i + 5]; y = n[i + 6]; }
    else if (c !== 'Z' && c !== 'z') throw new Error(`a path command the test doesn't read: ${c} in ${d.slice(0, 60)}`);
  }
  return out;
}
// Every drawn thing of a frame as { shape, points (in the drawing), clip, text }.
function pieces(shapes, em, matrix = null, clip = null, out = []) {
  for (const s of shapes) {
    if (s.k === 'group') {
      const m = compose(matrix, s.matrix || null);
      let c = clip;
      if (s.clip && s.clip.rect) { const [x, y, w, h] = s.clip.rect, q = [[x, y], [x + w, y + h]].map(p => apply(m, p)), box = [Math.min(q[0][0], q[1][0]), Math.min(q[0][1], q[1][1]), Math.max(q[0][0], q[1][0]), Math.max(q[0][1], q[1][1])]; c = c ? [Math.max(c[0], box[0]), Math.max(c[1], box[1]), Math.min(c[2], box[2]), Math.min(c[3], box[3])] : box; }
      pieces(s.children, em, m, c, out);
      continue;
    }
    let pts, text = null;
    if (s.k === 'line') pts = [[s.x1, s.y1], [s.x2, s.y2]];
    else if (s.k === 'rect' || s.k === 'image') pts = [[s.x, s.y], [s.x + s.w, s.y], [s.x + s.w, s.y + s.h], [s.x, s.y + s.h]];
    else if (s.k === 'circle') pts = [[s.cx - s.r, s.cy - s.r], [s.cx + s.r, s.cy - s.r], [s.cx + s.r, s.cy + s.r], [s.cx - s.r, s.cy + s.r]];
    else if (s.k === 'ellipse') pts = [[s.cx - s.rx, s.cy - s.ry], [s.cx + s.rx, s.cy - s.ry], [s.cx + s.rx, s.cy + s.ry], [s.cx - s.rx, s.cy + s.ry]];
    else if (s.k === 'polygon' || s.k === 'polyline') pts = s.points;
    else if (s.k === 'path') pts = pathPoints(s.d);
    else if (s.k === 'text') {
      const size = +s.s.size || 14, w = s.spans.reduce((a, sp) => a + [...sp.t].length * (+sp.size || size) * em, 0), anchor = s.s.anchor || 'start';
      const x0 = anchor === 'middle' ? s.x - w / 2 : anchor === 'end' ? s.x - w : s.x;
      pts = [[x0, s.y - size * 0.78], [x0 + w, s.y - size * 0.78], [x0 + w, s.y + size * 0.22], [x0, s.y + size * 0.22]];
      text = s.spans.map(sp => sp.t).join('');
    } else throw new Error(`a shape the test doesn't measure: ${s.k}`);
    out.push({ shape: s, points: pts.map(p => apply(matrix, p)), clip, text });
  }
  return out;
}
function box(points, clip) {
  let b = [Infinity, Infinity, -Infinity, -Infinity];
  for (const [x, y] of points) { b[0] = Math.min(b[0], x); b[1] = Math.min(b[1], y); b[2] = Math.max(b[2], x); b[3] = Math.max(b[3], y); }
  if (clip) b = [Math.max(b[0], clip[0]), Math.max(b[1], clip[1]), Math.min(b[2], clip[2]), Math.min(b[3], clip[3])];
  return b;
}
// Whether two convex quads overlap by more than `slack` (the separating axis test).
function quadsOverlap(a, b, slack) {
  for (const quad of [a, b]) for (let i = 0; i < quad.length; i++) {
    const [x1, y1] = quad[i], [x2, y2] = quad[(i + 1) % quad.length], nx = y2 - y1, ny = x1 - x2, len = Math.hypot(nx, ny) || 1;
    const span = q => { let lo = Infinity, hi = -Infinity; for (const [x, y] of q) { const d = (x * nx + y * ny) / len; lo = Math.min(lo, d); hi = Math.max(hi, d); } return [lo, hi]; };
    const [a0, a1] = span(a), [b0, b1] = span(b);
    if (Math.min(a1, b1) - Math.max(a0, b0) <= slack) return false;
  }
  return true;
}
// What is wrong with a frame's layout: shapes past the drawing's edge, text over text.
function layoutFaults(frame, em) {
  const all = pieces(frame.shapes, em), faults = [], W = frame.width, H = frame.height;
  for (const p of all) {
    if (!p.points.length) continue;
    const b = box(p.points, p.clip);
    if (b[2] < b[0] || b[3] < b[1]) continue;
    if (b[0] < -1 || b[1] < -1 || b[2] > W + 1 || b[3] > H + 1) faults.push(`${p.text != null ? `text "${p.text}"` : `a ${p.shape.k}`} reaches [${b.map(v => Math.round(v)).join(', ')}], outside ${W} × ${H}`);
  }
  const texts = all.filter(p => p.text != null && p.text.trim() !== '');
  for (let i = 0; i < texts.length; i++) for (let j = i + 1; j < texts.length; j++) {
    if (quadsOverlap(texts[i].points, texts[j].points, 1)) faults.push(`text "${texts[i].text}" overlaps "${texts[j].text}"`);
  }
  return faults;
}
const flat = shapes => shapes.flatMap(s => s.k === 'group' ? [s, ...flat(s.children)] : [s]);
const kinds = (frame, k) => flat(frame.shapes).filter(s => s.k === k);
const textsOf = frame => kinds(frame, 'text').map(s => s.spans.map(sp => sp.t).join(''));
// The hover zones a frame has, and its tooltip's shapes after a hover at (x, y).
const zones = frame => flat(frame.shapes).filter(s => s.hover != null);
function hoverAt(e, i, frame, x, y, zone = zones(frame)[0]) {
  const next = e.core.event(i, { k: 'hover', handle: zone.hover, x, y });
  if (!next) return { frame: null, tip: [] };
  const shapes = next.shapes, at = shapes.findIndex(s => s.hover === zone.hover);
  const layer = shapes[at + 1];
  return { frame: next, tip: layer && layer.k === 'group' ? layer.children : [] };
}

// ---------- the gallery: every figure, as its page wrote it ----------
const page = fs.readFileSync(galleryPath, 'utf8');
const figures = [...page.matchAll(/<figure id="([^"]+)"[^>]*>\s*<script>([\s\S]*?)<\/script>/g)].map(m => ({ id: m[1], code: m[2] }));
const shared = /<\/section>\s*<script>([\s\S]*?)<\/script>\s*$/.exec(page);
function mountGallery(e, fig) {
  if (shared) vm.runInContext(shared[1], e.sandbox);
  let made = null;
  e.sandbox.figure = (options, setup) => { made = [options, setup]; };
  vm.runInContext(fig.code, e.sandbox, { filename: fig.id });
  return e.mount(made[0], made[1]);
}
test('the gallery has every trace type and every Chart.js type', () => {
  const e = engine();
  for (const type of e.Charts.traces) if (type !== 'scatter') assert.ok(page.includes(`type: '${type}'`), `no figure with a ${type} trace`);
  for (const type of e.Charts.charts) assert.ok(page.includes(`type: '${type}'`), `no figure with a ${type} chart`);
  assert.equal(figures.length, 74, `${figures.length} figures`);
});
for (const fig of figures) {
  if (only && fig.id !== only) continue;
  for (const em of [0.6, 0.68]) {
    test(`gallery ${fig.id} (glyphs ${em} em wide): no problems, inside the drawing, no text over text`, () => {
      const e = engine(em), [i, frame] = mountGallery(e, fig);
      assert.equal(frame.error, null, frame.error && frame.error.split('\n')[0]);
      same([...frame.problems], [], 'problems');
      assert.ok(frame.shapes.length > 0, 'nothing drawn');
      const faults = layoutFaults(frame, em);
      same(faults.slice(0, 6), [], `${faults.length} layout faults`);
      if (verbose && em === 0.6) console.log(`${fig.id}: ${flat(frame.shapes).length} shapes, ${zones(frame).length} hover zones`);
      // The pointer, across each hover zone: a tooltip that stays inside, and no error.
      for (const zone of zones(frame)) {
        let shown = 0;
        for (const [u, v] of Array.from({ length: 13 * 9 }, (_, k) => [0.01 + 0.98 * (k % 13) / 12, 0.01 + 0.98 * Math.floor(k / 13) / 8])) {
          const { frame: next, tip } = hoverAt(e, i, frame, zone.x + zone.w * u, zone.y + zone.h * v, zone);
          assert.ok(next, 'a hover gives a frame');
          assert.equal(next.error, null, next.error && next.error.split('\n')[0]);
          same([...next.problems], []);
          if (!tip.length) continue;
          shown++;
          for (const p of pieces(tip, em)) { const b = box(p.points, null); assert.ok(b[0] >= -1 && b[1] >= -1 && b[2] <= frame.width + 1 && b[3] <= frame.height + 1, `the tooltip's ${p.text != null ? `"${p.text}"` : p.shape.k} at [${b.map(Math.round)}] leaves the drawing`); }
          const panel = tip.find(s => s.k === 'rect' && s.s.fill === 'raised');
          assert.ok(panel && panel.s.stroke === 'edge', 'the tooltip is a raised box with an edge');
          // Its words stay in its box.
          for (const p of pieces(tip.filter(s => s.k === 'text'), em)) { const b = box(p.points, null); assert.ok(b[0] >= panel.x - 0.5 && b[2] <= panel.x + panel.w + 0.5, `"${p.text}" leaves the tooltip's box`); }
        }
        assert.ok(shown > 0, 'no tooltip anywhere over a hover zone');
        const left = e.core.event(i, { k: 'hover', handle: null });
        assert.ok(left && hoverAtRest(left, zone), 'leaving clears the tooltip');
      }
    });
  }
}
function hoverAtRest(frame, zone) {
  const at = frame.shapes.findIndex(s => s.hover === zone.hover), layer = frame.shapes[at + 1];
  return layer && layer.k === 'group' && layer.children.length === 0;
}

// ---------- numbers as text ----------
test('tickformat reads d3-format\'s specifiers', () => {
  const { d3format } = engine().Charts;
  const cases = [['.2f', 3.14159, '3.14'], ['.0%', 0.256, '26%'], [',d', 1234567, '1,234,567'], ['.2s', 1500, '1.5k'], ['.3s', 1500, '1.50k'], ['$,.0f', 1234.56, '$1,235'], ['+.1f', 2.34, '+2.3'], ['.1%', 0.1234, '12.3%'],
    ['.2e', 12345, '1.23e+4'], ['~s', 2500000, '2.5M'], [',.2f', 9876.5, '9,876.50'], ['.3r', 0.012345, '0.0123'], ['d', 41.7, '42'], ['.2f', -1.5, '−1.50'], ['~g', 0.5, '0.5'], ['.2s', 0.0042, '4.2m'], ['05d', 42, '00042'], ['.0f', 0.4, '0'], ['$.2f', -3, '−$3.00']];
  for (const [spec, value, want] of cases) assert.equal(d3format(spec)(value), want, `d3.format("${spec}")(${value})`);
  assert.equal(d3format('nonsense spec'), null);
});
test('date tick formats read d3-time-format\'s directives, in UTC', () => {
  const { timeFormat, parseDate } = engine().Charts;
  const t = parseDate('2024-03-05 14:07:09');
  assert.equal(t, Date.UTC(2024, 2, 5, 14, 7, 9));
  const cases = [['%b %Y', 'Mar 2024'], ['%H:%M', '14:07'], ['%Y-%m-%d', '2024-03-05'], ['%B %-d, %Y', 'March 5, 2024'], ['%a %e', 'Tue  5'], ['%I:%M %p', '02:07 PM'], ['%d/%m/%y', '05/03/24'], ['%j', '065'], ['Q%q', 'Q1'], ['%A', 'Tuesday'], ['%H:%M:%S', '14:07:09'], ['100%%', '100%']];
  for (const [spec, want] of cases) assert.equal(timeFormat(spec)(t), want, `d3.timeFormat("${spec}")`);
  assert.equal(parseDate('2024-03'), Date.UTC(2024, 2, 1));
  assert.equal(parseDate('2024-03-05T14:07:09+02:00'), Date.UTC(2024, 2, 5, 12, 7, 9));
  assert.equal(parseDate(1700000000000), 1700000000000);
  assert.ok(Number.isNaN(parseDate('March')));
});

// ---------- axes: ticks at round values, and the axes a chart gives back ----------
test('a linear axis has round ticks and maps data to its plot', () => {
  const e = engine(), { frame, out: ax } = e.draw(640, 280, f => f.plot([{ x: [0, 1, 2, 3, 4], y: [3, 18, 42, 61, 97], mode: 'markers' }]));
  assert.equal(frame.error, null);
  same(ax.yTicks.map(t => t.value), [0, 20, 40, 60, 80, 100]);
  same(ax.yTicks.map(t => t.text), ['0', '20', '40', '60', '80', '100']);
  const [L, T, R, B] = ax.box;
  near(ax.y(0), B, 1e-6); near(ax.y(100), T, 1e-6);
  near(ax.fromY(ax.y(37)), 37, 1e-9); near(ax.fromX(ax.x(2.5)), 2.5, 1e-9);
  assert.ok(L > 10 && R < 640 && T >= 0 && B < 280);
  // Each marker is where the axes say its point is.
  const dots = kinds(frame, 'circle');
  assert.equal(dots.length, 5);
  [[0, 3], [1, 18], [2, 42], [3, 61], [4, 97]].forEach(([x, y], k) => { near(dots[k].cx, ax.x(x), 0.11); near(dots[k].cy, ax.y(y), 0.11); });
  // Tick labels sit at their ticks.
  for (const t of ax.yTicks) near(t.at, ax.y(t.value), 0.02);
});
test('a log axis ticks at powers of ten and maps by the logarithm', () => {
  const e = engine(), { frame, out: ax } = e.draw(640, 300, f => f.plot([{ x: [1, 10, 100, 1000, 10000], y: [0.002, 0.03, 0.5, 8, 120] }], { xaxis: { type: 'log' }, yaxis: { type: 'log' } }));
  assert.equal(frame.error, null);
  same(ax.xTicks.map(t => t.value), [1, 10, 100, 1000, 10000]);
  same(ax.xTicks.map(t => t.text), ['1', '10', '100', '1000', '10k']);
  same(ax.yTicks.map(t => t.value), [0.001, 0.01, 0.1, 1, 10, 100, 1000]);
  same(ax.yTicks.map(t => t.text), ['0.001', '0.01', '0.1', '1', '10', '100', '1000']);
  near(ax.x(100) - ax.x(10), ax.x(1000) - ax.x(100), 1e-6, 'a decade is a decade');
  near(ax.fromX(ax.x(250)), 250, 1e-6);
  assert.equal(ax.xType, 'log');
});
test('a date axis ticks on calendar boundaries, from ISO strings or epoch numbers', () => {
  const e = engine();
  const days = Array.from({ length: 150 }, (_, i) => new Date(Date.UTC(2024, 0, 10 + i)).toISOString().slice(0, 10));
  const a = e.draw(640, 280, f => f.plot([{ x: days, y: days.map((_, i) => i) }])).out;
  assert.equal(a.xType, 'date');
  same(a.xTicks.map(t => t.value), [1, 2, 3, 4, 5].map(m => Date.UTC(2024, m, 1)));
  same(a.xTicks.map(t => t.text), ['Feb', 'Mar', 'Apr', 'May', 'Jun']);
  near(a.x('2024-03-01'), a.x(Date.UTC(2024, 2, 1)), 1e-9);
  const hours = Array.from({ length: 25 }, (_, i) => Date.UTC(2024, 4, 6, 6) + i * 3600000);
  const b = e.draw(640, 280, f => f.plot([{ x: hours, y: hours.map((_, i) => i) }], { xaxis: { type: 'date' } })).out;
  same(b.xTicks.map(t => t.text), ['06:00', '09:00', '12:00', '15:00', '18:00', '21:00', '00:00', '03:00', '06:00']);
  same(b.xTicks.map(t => t.value), [6, 9, 12, 15, 18, 21, 24, 27, 30].map(h => Date.UTC(2024, 4, 6, h)));
  const years = e.draw(640, 280, f => f.plot([{ x: ['2015-06-01', '2019-06-01', '2024-06-01'], y: [1, 2, 3] }], { xaxis: { tickformat: '%Y' } })).out;
  same(years.xTicks.map(t => t.text), ['2016', '2018', '2020', '2022', '2024']);
});
test('a category axis keeps the order of first appearance, and takes names or indices', () => {
  const e = engine(), { out: ax, frame } = e.draw(640, 280, f => f.plot([{ x: ['b', 'a', 'c'], y: [1, 2, 3], type: 'bar' }, { x: ['c', 'd'], y: [2, 1], type: 'bar' }]));
  assert.equal(frame.error, null);
  same(ax.xTicks.map(t => t.value), ['b', 'a', 'c', 'd']);
  near(ax.x('a'), ax.x(1), 1e-9);
  near(ax.x('d') - ax.x('c'), ax.x('a') - ax.x('b'), 1e-9);
  const ordered = e.draw(640, 280, f => f.plot([{ x: ['b', 'a', 'c'], y: [1, 2, 3], type: 'bar' }], { xaxis: { categoryorder: 'category ascending' } })).out;
  same(ordered.xTicks.map(t => t.value), ['a', 'b', 'c']);
});
test('ranges, reversal, tick0 and dtick, tickvals and ticktext are the page\'s', () => {
  const e = engine();
  const a = e.draw(640, 280, f => f.plot([{ x: [1, 2, 3], y: [10, 20, 30] }], { yaxis: { range: [0, 50], dtick: 25 }, xaxis: { autorange: 'reversed', tickvals: [1, 2, 3], ticktext: ['one', 'two', 'three'] } }));
  same(a.out.yTicks.map(t => t.value), [0, 25, 50]);
  same(a.out.yRange, [0, 50]);
  assert.ok(a.out.x(3) < a.out.x(1), 'reversed');
  same(a.out.xTicks.map(t => t.text), ['one', 'two', 'three']);
  const b = e.draw(640, 280, f => f.plot([{ x: [1, 2, 3], y: [0.1, 0.5, 0.9] }], { yaxis: { tickformat: '.0%', tick0: 0.1, dtick: 0.4 } })).out;
  same(b.yTicks.map(t => t.text), ['10%', '50%', '90%']);
});
test('subplots give their axes by name; a second y axis has its own scale', () => {
  const e = engine();
  const { out, frame } = e.draw(760, 460, f => f.plot([
    { x: [1, 2], y: [1, 2] }, { x: [10, 20], y: [100, 400], xaxis: 'x2', yaxis: 'y2' }, { x: [1, 2], y: [5, 6], xaxis: 'x3', yaxis: 'y3' }, { x: [1, 2], y: [7, 8], xaxis: 'x4', yaxis: 'y4' },
  ], { grid: { rows: 2, columns: 2, pattern: 'independent' } }));
  assert.equal(frame.error, null);
  same(Object.keys(out.subplots), ['xy', 'x2y2', 'x3y3', 'x4y4']);
  assert.equal(out.x2y2, out.subplots.x2y2);
  const [a, b, c, d] = ['xy', 'x2y2', 'x3y3', 'x4y4'].map(k => out[k].box);
  assert.ok(a[2] < b[0] && a[3] < c[1] && c[2] < d[0] && b[3] < d[1], 'a 2 × 2 grid');
  near(a[2] - a[0], d[2] - d[0], 1e-6, 'equal widths'); near(a[3] - a[1], d[3] - d[1], 1e-6, 'equal heights');
  near(out.x2y2.y(out.x2y2.yRange[1]), out.x2y2.box[1], 1e-6);
  // The first plot's axes are the result itself.
  assert.equal(out.x(1.5), out.xy.x(1.5));
  const two = e.draw(640, 300, f => f.plot([{ x: ['a', 'b'], y: [10, 30], type: 'bar' }, { x: ['a', 'b'], y: [0.2, 0.9], yaxis: 'y2' }], { yaxis2: { overlaying: 'y', side: 'right', range: [0, 1] } })).out;
  same(two.xy.box, two.xy2.box);
  near(two.xy2.y(1), two.xy2.box[1], 1e-6); near(two.xy.y(0), two.xy.box[3], 1e-6);
  same(two.xy2.yRange, [0, 1]);
  // A grid without a pattern shares x down a column.
  const shared = e.draw(640, 400, f => f.plot([{ x: [1, 2, 3], y: [1, 2, 3] }, { x: [1, 2, 3], y: [3, 1, 2], yaxis: 'y2' }], { grid: { rows: 2, columns: 1 } })).out;
  same(Object.keys(shared.subplots), ['xy', 'xy2']);
  assert.ok(shared.xy.box[3] < shared.xy2.box[1]);
  near(shared.xy.x(2), shared.xy2.x(2), 1e-9);
});

// ---------- numbers that must be right ----------
// Bars of a frame as [data value at their top, data value at their bottom], left to right.
const inPlot = (r, ax) => r.hover == null && r.x >= ax.box[0] - 1 && r.x + r.w <= ax.box[2] + 1 && r.y >= ax.box[1] - 1 && r.y + r.h <= ax.box[3] + 1;
const barValues = (frame, ax) => kinds(frame, 'rect').filter(r => inPlot(r, ax)).sort((a, b) => a.x - b.x).map(r => [ax.fromY(r.y), ax.fromY(r.y + r.h)]);
test('a histogram counts what falls in each bin', () => {
  const e = engine();
  const data = [1, 2, 2, 3, 3, 3, 4, 4, 4, 4, 9.9, 0, 10];
  const a = e.draw(640, 280, f => f.plot([{ x: data, type: 'histogram', xbins: { start: 0, end: 10, size: 2 } }]));
  assert.equal(a.frame.error, null);
  // [0,2): 0, 1 · [2,4): 2, 2, 3, 3, 3 · [4,6): 4 × 4 · [6,8): none · [8,10]: 9.9 and 10 (the last bin keeps its end).
  same(barValues(a.frame, a.out).map(v => Math.round(v[0])), [2, 5, 4, 0, 2]);
  // Whole numbers get bins centred on them.
  const b = e.draw(640, 280, f => f.plot([{ x: [1, 2, 2, 3, 3, 3, 4, 4, 4, 4], type: 'histogram' }]));
  same(barValues(b.frame, b.out).map(v => Math.round(v[0])), [1, 2, 3, 4]);
  const bars = kinds(b.frame, 'rect').filter(r => r.hover == null).sort((p, q) => p.x - q.x);
  near(bars[0].x + bars[0].w / 2, b.out.x(1), 0.6); near(bars[3].x + bars[3].w / 2, b.out.x(4), 0.6);
  // histnorm and cumulative.
  const c = e.draw(640, 280, f => f.plot([{ x: [1, 2, 2, 3, 3, 3, 4, 4, 4, 4], type: 'histogram', histnorm: 'probability' }]));
  barValues(c.frame, c.out).forEach((v, k) => near(v[0], (k + 1) / 10, 0.004));
  const d = e.draw(640, 280, f => f.plot([{ x: [1, 2, 2, 3, 3, 3, 4, 4, 4, 4], type: 'histogram', cumulative: { enabled: true } }]));
  same(barValues(d.frame, d.out).map(v => Math.round(v[0])), [1, 3, 6, 10]);
  // nbinsx is the most bins there may be.
  const many = Array.from({ length: 500 }, (_, i) => (i * 7919 % 1000) / 10);
  const n = e.draw(640, 280, f => f.plot([{ x: many, type: 'histogram', nbinsx: 10 }]));
  const count = kinds(n.frame, 'rect').filter(r => r.hover == null).length;
  assert.ok(count <= 10 && count >= 5, `${count} bins`);
  assert.equal(Math.round(barValues(n.frame, n.out).reduce((s, v) => s + v[0], 0)), 500);
});
test('a box plot\'s quartiles, fences and outliers are Plotly\'s', () => {
  const e = engine(), { boxStats, quantile } = e.Charts;
  const st = boxStats([9, 1, 8, 2, 7, 3, 6, 4, 5]);
  same([st.q1, st.med, st.q3], [2.75, 5, 7.25]);
  same([st.lf, st.uf, st.outliers.length], [1, 9, 0]);
  near(st.mean, 5, 1e-12); near(st.sd, Math.sqrt(60 / 9), 1e-12);
  const out = boxStats([1, 2, 3, 4, 5, 6, 7, 8, 9, 30]);
  // q1 = 3, q3 = 8, so the upper fence is the largest value within 8 + 1.5 × 5 = 15.5.
  same([out.q1, out.med, out.q3, out.uf, [...out.outliers]], [3, 5.5, 8, 9, [30]]);
  assert.equal(quantile([1, 2, 3, 4, 5, 6, 7, 8, 9], 0.25, 'exclusive'), 2.5);
  assert.equal(quantile([1, 2, 3, 4, 5, 6, 7, 8, 9], 0.25, 'inclusive'), 3);
  // Drawn: the box spans q1 to q3, the median line is at the median, the outlier is a dot.
  const d = e.draw(520, 300, f => f.plot([{ y: [1, 2, 3, 4, 5, 6, 7, 8, 9, 30], type: 'box', name: 'a' }]));
  assert.equal(d.frame.error, null);
  const body = kinds(d.frame, 'rect').find(r => r.hover == null);
  near(d.out.fromY(body.y), 8, 0.05); near(d.out.fromY(body.y + body.h), 3, 0.05);
  const lines = kinds(d.frame, 'line').map(l => [d.out.fromY(l.y1), d.out.fromY(l.y2)]);
  assert.ok(lines.some(([a, b]) => Math.abs(a - 5.5) < 0.05 && Math.abs(b - 5.5) < 0.05), 'a line at the median');
  assert.ok(lines.some(([a, b]) => Math.abs(Math.min(a, b) - 8) < 0.05 && Math.abs(Math.max(a, b) - 9) < 0.05), 'a whisker from q3 to the upper fence');
  const dot = kinds(d.frame, 'circle')[0];
  near(d.out.fromY(dot.cy), 30, 0.05);
  // A box from its own numbers.
  const given = e.draw(520, 300, f => f.plot([{ type: 'box', name: 'given', q1: [2], median: [3], q3: [5], lowerfence: [1], upperfence: [8] }]));
  const gb = kinds(given.frame, 'rect').find(r => r.hover == null);
  near(given.out.fromY(gb.y), 5, 0.05); near(given.out.fromY(gb.y + gb.h), 2, 0.05);
});
test('stacked bars add up; relative ones stack below zero; barnorm brings a stack to 100', () => {
  const e = engine();
  const traces = [{ x: ['a', 'b'], y: [1, 4], type: 'bar' }, { x: ['a', 'b'], y: [2, 5], type: 'bar' }, { x: ['a', 'b'], y: [3, 6], type: 'bar' }];
  const s = e.draw(640, 300, f => f.plot(traces, { barmode: 'stack' }));
  const tops = barValues(s.frame, s.out).map(v => Math.max(v[0], v[1]));
  near(Math.max(...tops.slice(0, 3)), 6, 0.12); near(Math.max(...tops.slice(3)), 15, 0.12);
  same(s.out.yRange, [0, 15]);
  // The three pieces of a stack share their column.
  const rects = kinds(s.frame, 'rect').filter(r => r.hover == null).sort((a, b) => a.x - b.x);
  near(rects[0].x, rects[2].x, 1e-6); near(rects[0].w, rects[2].w, 1e-6);
  const r = e.draw(640, 300, f => f.plot([{ x: ['a'], y: [5], type: 'bar' }, { x: ['a'], y: [-3], type: 'bar' }, { x: ['a'], y: [2], type: 'bar' }, { x: ['a'], y: [-1], type: 'bar' }], { barmode: 'relative' }));
  const spans = barValues(r.frame, r.out).map(v => [Math.min(...v), Math.max(...v)]);
  near(Math.max(...spans.map(v => v[1])), 7, 0.1); near(Math.min(...spans.map(v => v[0])), -4, 0.1);
  const n = e.draw(640, 300, f => f.plot(traces, { barmode: 'stack', barnorm: 'percent' }));
  const top = Math.max(...barValues(n.frame, n.out).map(v => Math.max(...v)));
  near(top, 100, 0.6);
  // Grouped: side by side in one slot, not overlapping.
  const g = e.draw(640, 300, f => f.plot(traces, { barmode: 'group' }));
  const gs = kinds(g.frame, 'rect').filter(q => q.hover == null).sort((a, b) => a.x - b.x);
  for (let k = 1; k < gs.length; k++) assert.ok(gs[k].x >= gs[k - 1].x + gs[k - 1].w - 0.01, 'bars don\'t overlap');
  near(g.out.x('a'), gs[1].x + gs[1].w / 2, 1.1, 'the middle bar is on its category');
});
test('horizontal bars put values along x', () => {
  const e = engine(), { frame, out: ax } = e.draw(640, 260, f => f.plot([{ y: ['one', 'two', 'three'], x: [10, 25, 40], type: 'bar', orientation: 'h' }]));
  assert.equal(frame.error, null);
  const bars = kinds(frame, 'rect').filter(r => r.hover == null).sort((a, b) => b.y - a.y);
  assert.equal(bars.length, 3);
  [10, 25, 40].forEach((v, k) => { near(ax.fromX(bars[k].x + bars[k].w), v, 0.1); near(bars[k].x, ax.x(0), 0.11); });
  assert.equal(ax.yType, 'category');
  near(bars[0].y + bars[0].h / 2, ax.y('one'), 0.6);
});
test('contour levels pass where the field has their value', () => {
  const e = engine(), { contourLevel } = e.Charts;
  // z = column + row: the level 5 line is the points with x + y = 5.
  const plane = Array.from({ length: 6 }, (_, r) => Array.from({ length: 6 }, (_, c) => c + r));
  const five = contourLevel(plane, 6, 6, 4.5);
  assert.equal(five.lines.length, 1);
  for (const [x, y] of five.lines[0]) near(x + y, 4.5, 1e-9);
  // The region at or above it is one closed loop through the grid's far corner.
  assert.equal(five.loops.length, 1);
  assert.ok(five.loops[0].some(([x, y]) => x === 5 && y === 5));
  // A bowl: the level r² ring is a closed line at radius r, to within the grid's step.
  const xs = Array.from({ length: 41 }, (_, i) => -2 + i * 0.1);
  const drawn = e.draw(520, 420, f => f.plot([{ type: 'contour', x: xs, y: xs, z: xs.map(b => xs.map(a => a * a + b * b)), contours: { start: 1, end: 3, size: 1, coloring: 'lines' }, showscale: false }]));
  assert.equal(drawn.frame.error, null);
  const paths = kinds(drawn.frame, 'path').filter(p => p.s.fill === 'none');
  assert.equal(paths.length, 3);
  paths.forEach((p, k) => { for (const [px, py] of pathPoints(p.d)) near(Math.hypot(drawn.out.fromX(px), drawn.out.fromY(py)), Math.sqrt(k + 1), 0.02, `level ${k + 1}`); });
  // Filled: a band per level, lowest first, each a closed path.
  const filled = e.draw(520, 420, f => f.plot([{ type: 'contour', x: xs, y: xs, z: xs.map(b => xs.map(a => a * a + b * b)), contours: { start: 1, end: 3, size: 1 } }]));
  const bands = kinds(filled.frame, 'path').filter(p => p.s.fill !== 'none');
  assert.equal(bands.length, 4);
  assert.ok(bands.every(p => /Z$/.test(p.d)));
  assert.equal(new Set(bands.map(p => p.s.fill)).size, 4);
});
test('a sankey\'s flows are conserved', () => {
  const e = engine(), { frame, out } = e.draw(640, 340, f => f.plot([{ type: 'sankey', node: { label: ['a', 'b', 'mid', 'x', 'y'] }, link: { source: [0, 1, 2, 2], target: [2, 2, 3, 4], value: [30, 20, 35, 15] } }]));
  assert.equal(frame.error, null);
  const node = name => out.nodes.find(n => n.label === name), mid = node('mid');
  assert.equal(mid.value, 50);
  const into = out.links.filter(l => l.target === 2), from = out.links.filter(l => l.source === 2), width = ls => ls.reduce((s, l) => s + l.width, 0);
  near(width(into), mid.height, 1e-6); near(width(from), mid.height, 1e-6);
  // One scale for every node and link: a pixel per unit.
  const k = mid.height / 50;
  for (const n of out.nodes) near(n.height, n.value * k, 1e-6);
  for (const l of out.links) near(l.width, l.value * k, 1e-6);
  // Columns left to right: sources, the middle, sinks.
  assert.ok(node('a').x < mid.x && mid.x < node('x').x && node('x').x === node('y').x);
  assert.ok(node('x').x + node('x').width <= 640);
});
test('a pie\'s slices are their shares, in Plotly\'s order or the page\'s', () => {
  const e = engine(), a = e.draw(400, 300, f => f.plot([{ type: 'pie', labels: ['a', 'b', 'c'], values: [10, 60, 30] }]));
  assert.equal(a.frame.error, null);
  same(a.out.slices.map(s => s.label), ['b', 'c', 'a']);
  a.out.slices.forEach((s, k) => near(Math.abs(s.end - s.start), [0.6, 0.3, 0.1][k] * 2 * Math.PI, 1e-9));
  // The largest starts at twelve o'clock and runs clockwise; the rest go the other way from there.
  near(a.out.slices[0].start, -Math.PI / 2, 1e-9);
  near(a.out.slices[1].end, -Math.PI / 2, 1e-9);
  const b = e.draw(400, 300, f => f.plot([{ type: 'pie', labels: ['a', 'b', 'c'], values: [10, 60, 30], sort: false, direction: 'clockwise', rotation: 90 }]));
  same(b.out.slices.map(s => s.label), ['a', 'b', 'c']);
  near(b.out.slices[0].start, 0, 1e-9);
  assert.ok(a.out.r > 50 && a.out.cx > 0 && a.out.cy > 0);
  assert.ok(textsOf(a.frame).includes('60%'));
});
test('a polar chart gives back its angles and radii', () => {
  const e = engine(), { frame, out } = e.draw(420, 340, f => f.plot([{ type: 'scatterpolar', r: [1, 2, 3, 4], theta: [0, 90, 180, 270], mode: 'markers' }], { polar: { radialaxis: { range: [0, 4] } } }));
  assert.equal(frame.error, null);
  const dots = kinds(frame, 'circle').filter(c => c.s.fill !== 'none');
  assert.equal(dots.length, 4);
  [[0, 1], [90, 2], [180, 3], [270, 4]].forEach(([theta, r], k) => { const [x, y] = out.point(theta, r); near(dots[k].cx, x, 0.11); near(dots[k].cy, y, 0.11); });
  // Anticlockwise from the right, as Plotly's polar axis runs: 90° is up.
  const up = out.point(90, 4);
  near(up[0], out.cx, 1e-6); near(up[1], out.cy - out.r, 1e-6);
  near(out.radius(2), out.r / 2, 1e-9);
  near(out.angle(90), -Math.PI / 2, 1e-9);
});
test('error bars, bubbles and filled areas are where their numbers say', () => {
  const e = engine();
  const a = e.draw(640, 300, f => f.plot([{ x: [1, 2], y: [10, 20], mode: 'markers', error_y: { type: 'data', array: [2, 4], arrayminus: [1, 3] } }]));
  const spans = kinds(a.frame, 'line').filter(l => l.x1 === l.x2 && l.s.stroke === 'blue').map(l => [a.out.fromY(l.y1), a.out.fromY(l.y2)].sort((p, q) => p - q));
  assert.ok(spans.some(([lo, hi]) => Math.abs(lo - 9) < 0.05 && Math.abs(hi - 12) < 0.05) && spans.some(([lo, hi]) => Math.abs(lo - 17) < 0.05 && Math.abs(hi - 24) < 0.05), JSON.stringify(spans));
  const pct = e.draw(640, 300, f => f.plot([{ x: [1, 2], y: [10, 20], mode: 'markers', error_y: { type: 'percent', value: 10 } }]));
  const p = kinds(pct.frame, 'line').filter(l => l.x1 === l.x2 && l.s.stroke === 'blue').map(l => Math.abs(pct.out.fromY(l.y1) - pct.out.fromY(l.y2)));
  near(Math.max(...p), 4, 0.05); near(Math.min(...p), 2, 0.05);
  // sizemode: 'area': a marker's area follows its size.
  const b = e.draw(640, 300, f => f.plot([{ x: [1, 2], y: [1, 2], mode: 'markers', marker: { size: [100, 400], sizemode: 'area', sizeref: 1 } }]));
  const rs = kinds(b.frame, 'circle').map(c => c.r).sort((x, y) => x - y);
  near(rs[1] / rs[0], 2, 0.02);
  near(rs[0], 5, 0.11);
  // marker.color numbers go through the colorscale: its ends are the scale's ends.
  const c = e.draw(640, 300, f => f.plot([{ x: [1, 2, 3], y: [1, 2, 3], mode: 'markers', marker: { color: [0, 5, 10], colorscale: 'Viridis' } }]));
  const fills = kinds(c.frame, 'circle').map(s => s.s.fill);
  same([fills[0], fills[2]], ['#440154', '#fde725']);
  // fill: 'tozeroy' closes down to zero.
  const d = e.draw(640, 300, f => f.plot([{ x: [0, 1, 2], y: [3, 5, 4], mode: 'lines', fill: 'tozeroy' }]));
  const area = kinds(d.frame, 'path').find(s => s.s.stroke === 'none');
  const ys = pathPoints(area.d).map(q => d.out.fromY(q[1]));
  near(Math.min(...ys), 0, 0.05);
  assert.match(area.s.fill, /^#[0-9a-f]{8}$/);
});
test('a heat map is rectangles when small or worded, one picture when large', () => {
  const e = engine();
  const small = e.draw(520, 320, f => f.plot([{ type: 'heatmap', z: [[1, 2, 3], [4, 5, 6]], texttemplate: '%{z}' }]));
  assert.equal(small.frame.error, null);
  assert.equal(kinds(small.frame, 'image').filter(i => i.w > 30).length, 0);
  const cells = kinds(small.frame, 'rect').filter(r => r.hover == null && /^#/.test(String(r.s.fill)));
  assert.equal(cells.length, 6);
  for (const v of ['1', '2', '3', '4', '5', '6']) assert.ok(textsOf(small.frame).includes(v));
  // Row 0 is at the bottom (y grows upwards), as Plotly draws z.
  const low = cells.find(r => r.s.fill === '#440154'), high = cells.find(r => r.s.fill === '#fde725');
  assert.ok(low.y > high.y && low.x < high.x);
  // The cell [row 1, column 2] is centred on (2, 1).
  near(high.x + high.w / 2, small.out.x(2), 0.6); near(high.y + high.h / 2, small.out.y(1), 0.6);
  const z = Array.from({ length: 30 }, (_, r) => Array.from({ length: 40 }, (_, c) => r + c));
  const large = e.draw(520, 320, f => f.plot([{ type: 'heatmap', z, zmin: 0, zmax: 100, colorbar: { title: 'v' } }]));
  const picture = kinds(large.frame, 'image').find(i => i.w > 100);
  assert.ok(picture && picture.pixels.width === 40 && picture.pixels.height === 30 && picture.smooth === false);
  near(picture.x, large.out.x(-0.5), 0.11); near(picture.x + picture.w, large.out.x(39.5), 0.11);
  // Its colour bar: a strip beside the plot with ticks from zmin to zmax.
  const strip = kinds(large.frame, 'image').find(i => i.w <= 24);
  assert.ok(strip && strip.x > large.out.box[2]);
  for (const v of ['0', '100']) assert.ok(textsOf(large.frame).includes(v), v);
});
test('a treemap\'s cells have areas in proportion; an indicator and a table say their numbers', () => {
  const e = engine();
  const t = e.draw(640, 340, f => f.plot([{ type: 'treemap', labels: ['a', 'b', 'c', 'd'], parents: ['', '', '', ''], values: [40, 30, 20, 10] }]));
  assert.equal(t.frame.error, null);
  const area = name => { const c = t.out.cells.find(q => q.label === name); return (c.width + 1) * (c.height + 1); };
  near(area('a') / area('d'), 4, 0.02); near(area('b') / area('c'), 1.5, 0.02);
  near(t.out.cells.reduce((s, c) => s + (c.width + 1) * (c.height + 1), 0), (t.out.box[2] - t.out.box[0]) * (t.out.box[3] - t.out.box[1]), 1);
  const i = e.draw(400, 220, f => f.plot([{ type: 'indicator', mode: 'number+delta', value: 450, number: { prefix: '$' }, delta: { reference: 400 } }]));
  assert.ok(textsOf(i.frame).includes('$450') && textsOf(i.frame).includes('▲ 50'), JSON.stringify(textsOf(i.frame)));
  const g = e.draw(400, 260, f => f.plot([{ type: 'indicator', mode: 'gauge+number', value: 25, gauge: { axis: { range: [0, 100] } } }]));
  assert.equal(g.frame.error, null);
  assert.ok(kinds(g.frame, 'path').length >= 2 && textsOf(g.frame).includes('25'));
  const tb = e.draw(520, 200, f => f.plot([{ type: 'table', header: { values: ['name', 'n'] }, cells: { values: [['x', 'y', 'z'], [1, 22, 333]] } }]));
  same(textsOf(tb.frame), ['name', 'n', 'x', '1', 'y', '22', 'z', '333']);
  assert.equal(tb.out.rows, 3);
  const long = e.draw(520, 120, f => f.plot([{ type: 'table', header: { values: ['n'] }, cells: { values: [Array.from({ length: 40 }, (_, k) => k)] } }]));
  assert.ok(textsOf(long.frame).some(s => /more rows$/.test(s)));
});

// ---------- colour ----------
test('series take the palette\'s hues in turn; a foreign colour lands on the nearest hue; a scale\'s colour stays', () => {
  const e = engine();
  const many = e.draw(640, 300, f => f.plot(Array.from({ length: 9 }, (_, k) => ({ x: [0, 1], y: [k, k + 1], mode: 'lines' }))));
  same(kinds(many.frame, 'path').map(p => p.s.stroke), ['blue', 'violet', 'green', 'red', 'cyan', 'pink', 'orange', 'yellow', 'blue']);
  const foreign = e.draw(640, 300, f => f.plot([
    { x: [0, 1], y: [0, 1], mode: 'lines', line: { color: '#ff7f0e' } }, { x: [0, 1], y: [1, 2], mode: 'lines', line: { color: 'rgb(44, 160, 44)' } },
    { x: [0, 1], y: [2, 3], mode: 'lines', line: { color: 'rgba(214, 39, 40, 0.5)' } }, { x: [0, 1], y: [3, 4], mode: 'lines', line: { color: 'hsl(280, 60%, 60%)' } }, { x: [0, 1], y: [4, 5], mode: 'lines', line: { color: 'teal' } },
    { x: [0, 1], y: [5, 6], mode: 'lines', line: { color: 'blue-300' } },
  ]));
  same([...foreign.frame.problems], []);
  const strokes = kinds(foreign.frame, 'path').map(p => p.s.stroke);
  same(strokes.slice(0, 2), ['orange', 'green']);
  assert.equal(strokes[2], '#f8717180');
  same(strokes.slice(3, 5), ['violet', 'cyan']);
  assert.match(strokes[5], /^#[0-9a-f]{6}$/);
  let given;
  const scaled = e.draw(640, 300, f => { const s = f.scale('Viridis', [0, 1]); given = s(0.5); return f.plot([{ x: [0, 1], y: [0, 1], mode: 'lines', line: { color: given } }]); });
  assert.equal(kinds(scaled.frame, 'path')[0].s.stroke, given);
  // An unknown colorscale is said, and Viridis drawn.
  const odd = e.draw(640, 300, f => f.plot([{ type: 'heatmap', z: [[1, 2], [3, 4]], colorscale: 'Sunsetdark' }]));
  assert.equal(odd.frame.error, null);
  assert.ok(odd.frame.problems.some(p => p.includes('colorscale "Sunsetdark"') && p.includes('Viridis')), JSON.stringify([...odd.frame.problems]));
});

// ---------- what isn't read, and what can't be drawn ----------
test('an attribute the charts don\'t read is reported once, with the nearest names that are', () => {
  const e = engine();
  const { frame } = e.draw(640, 300, f => {
    const spec = [{ x: [1, 2], y: [1, 2], marker: { symbl: 'x', gradient: { type: 'radial' } }, legendgroup: 'a', line: { colour: 'red' } }];
    const layout = { paper_bgcolor: '#fff', font: { family: 'Arial' }, width: 800, xaxis: { tickfont: { size: 9 }, rangebreaks: [], titel: 'x' }, updatemenus: [], annotations: [{ x: 1, y: 1, text: 'a', arrowhed: 2 }] };
    f.plot(spec, layout); f.plot(spec, layout);
  });
  assert.equal(frame.error, null);
  const has = text => assert.ok(frame.problems.some(p => p.includes(text)), `${text} in ${JSON.stringify([...frame.problems])}`);
  has('scatter.marker.symbl is ignored (charts read: scatter.marker.symbol');
  has('scatter.marker.gradient is ignored (charts read: ');
  has('scatter.legendgroup is ignored');
  has('scatter.line.colour is ignored (charts read: scatter.line.color');
  has('layout.paper_bgcolor is ignored (the theme sets fonts, colours and backgrounds)');
  has('layout.font is ignored (the theme');
  has('layout.width is ignored (the figure\'s width and height set the size)');
  has('layout.xaxis.tickfont is ignored (the theme');
  has('layout.xaxis.rangebreaks is ignored (charts read: layout.xaxis.range');
  has('layout.xaxis.titel is ignored (charts read: layout.xaxis.title');
  has('layout.updatemenus is ignored');
  has('layout.annotations[0].arrowhed is ignored (charts read: layout.annotations[0].arrow');
  // Twice drawn, once said.
  assert.equal(frame.problems.length, new Set(frame.problems).size);
  assert.equal(frame.problems.filter(p => p.startsWith('scatter.marker.symbl')).length, 1);
  // And the chart is still drawn.
  assert.ok(kinds(frame, 'path').length >= 2);
  const cj = e.draw(640, 300, f => f.chart({ type: 'bar', data: { labels: ['a'], datasets: [{ data: [1], borderSkipped: false, barThicknes: 4, hoverBackgroundColor: 'red' }] }, options: { responsive: true, maintainAspectRatio: false, animation: false, scales: { y: { grace: '5%', ticks: { color: 'red', precision: 0 } } }, plugins: { datalabels: { anchor: 'end' }, annotation: { annotations: { a: { type: 'line', yMin: 1, yMax: 1, borderColr: 'red' } } } } } }));
  assert.equal(cj.frame.error, null);
  const says = text => assert.ok(cj.frame.problems.some(p => p.includes(text)), `${text} in ${JSON.stringify([...cj.frame.problems])}`);
  says('data.datasets[0].barThicknes is ignored (charts read: ');
  says('data.datasets[0].borderSkipped is ignored (the theme');
  says('options.responsive is ignored (the figure\'s width and height set the size)');
  says('options.animation is ignored (charts don\'t animate by themselves');
  says('options.scales.y.grace is ignored (charts read: ');
  says('options.scales.y.ticks.color is ignored');
  says('options.plugins.datalabels is ignored (charts read: ');
  says('options.plugins.annotation.annotations[0].borderColr is ignored (charts read: options.plugins.annotation.annotations[0].borderColor');
});
test('a type that can\'t be drawn stops the figure with the list of those that can, and the reference', () => {
  const e = engine();
  const a = e.draw(640, 300, f => f.plot([{ type: 'scattergeo', lon: [1], lat: [2] }]));
  assert.match(a.frame.error, /f\.plot can't draw a trace of type "scattergeo"/);
  const said = a.frame.problems[0];
  for (const type of e.Charts.traces) assert.ok(said.includes(type), `${type} in ${said}`);
  assert.ok(said.includes('visual_format topic "charts"'));
  for (const type of ['scatter3d', 'surface', 'mesh3d', 'cone']) assert.ok(!said.includes(type), `${type} is named as unsupported`);
  const near_ = e.draw(640, 300, f => f.plot([{ type: 'histogramm', x: [1] }]));
  assert.ok(near_.frame.problems[0].includes('nearest: histogram'));
  const b = e.draw(640, 300, f => f.chart({ type: 'treemap', data: { datasets: [] } }));
  assert.match(b.frame.error, /f\.chart can't draw a chart of type "treemap"/);
  for (const type of e.Charts.charts) assert.ok(b.frame.problems[0].includes(type));
  assert.ok(b.frame.problems[0].includes('visual_format topic "charts"'));
  // The 3D traces are another module's: handed over, not refused here.
  const c = e.draw(640, 300, f => f.plot([{ type: 'surface', z: [[1, 2], [3, 4]] }]));
  assert.ok(!/can't draw a trace/.test(String(c.frame.error)), String(c.frame.error));
  // Values outside what an attribute takes name what it takes.
  const d = e.draw(640, 300, f => f.plot([{ x: [1], y: [1], type: 'bar' }], { barmode: 'stacked' }));
  assert.match(d.frame.problems[0], /layout\.barmode "stacked" isn't group, stack, relative or overlay/);
  const g = e.draw(640, 300, f => f.plot([{ x: [1], y: [1] }], { xaxis: { type: 'logarithmic' } }));
  assert.match(g.frame.problems[0], /xaxis\.type "logarithmic" isn't an axis type the charts have \(linear, log, date, category/);
  const h = e.draw(640, 300, f => f.plot([{ x: [1, 2], y: [1, 2], mode: 'markers', marker: { symbol: 'bowtie' } }]));
  assert.equal(h.frame.error, null);
  assert.ok(h.frame.problems.some(p => p.includes('marker.symbol "bowtie"') && p.includes('triangle-up')));
});

// ---------- hover ----------
const tooltipWords = tip => tip.filter(s => s.k === 'text').map(s => s.spans[0].t);
test('a static figure\'s chart answers the pointer: the nearest point\'s values, a mark on it, and nothing once it leaves', () => {
  const e = engine(), { i, frame, out: ax } = e.draw(640, 280, f => f.plot([{ x: [1, 2, 3], y: [10, 30, 20], name: 'a' }, { x: [1, 2, 3], y: [5, 15, 25], name: 'b' }], { xaxis: { title: 'x' } }));
  const zone = zones(frame)[0];
  assert.ok(zone && zone.k === 'rect' && zone.s.fillOpacity === 0 && zone.s.stroke === 'none', 'a clear rectangle over the plot');
  near(zone.x, ax.box[0], 0.11); near(zone.w, ax.box[2] - ax.box[0], 0.2);
  assert.equal(e.core.pending(i), false);
  const { frame: over, tip } = hoverAt(e, i, frame, ax.x(2) + 4, ax.y(30) + 5);
  same(tooltipWords(tip), ['2', 'a', '30']);
  const mark = tip.find(s => s.k === 'circle');
  near(mark.cx, ax.x(2), 0.11); near(mark.cy, ax.y(30), 0.11);
  assert.equal(mark.s.fill, 'blue');
  const panel = tip.find(s => s.k === 'rect' && s.s.fill === 'raised');
  assert.ok(panel.s.stroke === 'edge' && !panel.s.shadow, 'a raised box with an edge, no shadow');
  // The rest of the drawing is as it was.
  assert.equal(over.shapes.length, frame.shapes.length);
  const other = hoverAt(e, i, frame, ax.x(3), ax.y(25) + 2).tip;
  same(tooltipWords(other), ['3', 'b', '25']);
  assert.equal(other.find(s => s.k === 'circle').s.fill, 'violet');
  // Far from any point: nothing.
  assert.equal(hoverAt(e, i, frame, ax.x(1.5), ax.y(28)).tip.length, 0);
  const left = e.core.event(i, { k: 'hover', handle: null });
  assert.ok(left && hoverAtRest(left, zone));
});
test('hovermode: \'x unified\' shows every series at the pointer\'s x, with a rule; false shows nothing', () => {
  const e = engine(), { i, frame, out: ax } = e.draw(640, 280, f => f.plot([{ x: [1, 2, 3], y: [10, 30, 20], name: 'a' }, { x: [1, 2, 3], y: [5, 15, 25], name: 'b' }], { hovermode: 'x unified' }));
  const { tip } = hoverAt(e, i, frame, ax.x(2.2), ax.box[1] + 3);
  same(tooltipWords(tip), ['2', 'a', '30', 'b', '15']);
  const rule = tip.find(s => s.k === 'line');
  near(rule.x1, ax.x(2), 0.11); near(rule.y1, ax.box[1], 0.11); near(rule.y2, ax.box[3], 0.11);
  assert.equal(tip.filter(s => s.k === 'circle').length, 2);
  const none = e.draw(640, 280, f => f.plot([{ x: [1, 2], y: [1, 2] }], { hovermode: false }));
  assert.equal(zones(none.frame).length, 0);
  const skipped = e.draw(640, 280, f => f.plot([{ x: [1, 2], y: [1, 2], hoverinfo: 'skip' }]));
  assert.equal(zones(skipped.frame).length, 0);
});
test('a figure that draws again shows its tooltip without drawing again, and keeps it through a redraw', () => {
  const e = engine();
  let ax, draws = 0;
  const [i, frame] = e.mount({ width: 640, height: 280 }, f => () => { draws++; ax = f.plot([{ x: [1, 2, 3], y: [10, 30, 20], name: 'a' }]); });
  const { frame: over, tip } = hoverAt(e, i, frame, ax.x(2), ax.y(30));
  // The pointer's move put the tooltip into the frame as it stood: the chart wasn't worked out again.
  assert.equal(draws, 1);
  same(tooltipWords(tip), ['2', 'a', '30']);
  // A redraw (a slider's, say) with the pointer still there.
  const again = e.core.event(i, { k: 'redraw' }), zone = zones(again)[0];
  assert.equal(draws, 2);
  const layer = again.shapes[again.shapes.findIndex(s => s.hover === zone.hover) + 1];
  same(tooltipWords(layer.children), ['2', 'a', '30']);
  const left = e.core.event(i, { k: 'hover', handle: null });
  assert.ok(hoverAtRest(left, zones(left)[0]));
  assert.ok(over);
});
test('bars, heat map cells, slices and boxes answer under the pointer; templates and hovertext are read', () => {
  const e = engine();
  const bars = e.draw(640, 280, f => f.plot([{ x: ['a', 'b'], y: [3, 7], type: 'bar', name: 'n' }]));
  const b = hoverAt(e, bars.i, bars.frame, bars.out.x('b'), bars.out.y(2));
  same(tooltipWords(b.tip), ['b', 'n', '7']);
  assert.ok(b.tip.some(s => s.k === 'rect' && s.s.fill === 'none' && s.s.stroke === 'ink'), 'the bar is outlined');
  const heat = e.draw(520, 320, f => f.plot([{ type: 'heatmap', z: [[1, 2], [3, 4]], x: ['p', 'q'], y: ['r', 's'] }]));
  const h = hoverAt(e, heat.i, heat.frame, heat.out.x('q'), heat.out.y('s'));
  same(tooltipWords(h.tip), ['x', 'q', 'y', 's', 'z', '4']);
  const pie = e.draw(400, 300, f => f.plot([{ type: 'pie', labels: ['a', 'b'], values: [25, 75] }]));
  const p = hoverAt(e, pie.i, pie.frame, pie.out.cx + pie.out.r * 0.5, pie.out.cy);
  same(tooltipWords(p.tip), ['b', 'value', '75', 'share', '75.0%']);
  const box_ = e.draw(520, 300, f => f.plot([{ y: [1, 2, 3, 4, 5, 6, 7, 8, 9], type: 'box', name: 'k' }]));
  const q = hoverAt(e, box_.i, box_.frame, box_.out.x('k'), box_.out.y(6));
  same(tooltipWords(q.tip), ['k', 'max', '9', 'q3', '7.25', 'median', '5', 'q1', '2.75', 'min', '1']);
  const tpl = e.draw(640, 280, f => f.plot([{ x: [1, 2], y: [0.25, 0.5], hovertemplate: '%{x}: <b>%{y:.0%}</b><extra></extra>', name: 't' }, { x: [1, 2], y: [1, 2], hovertext: ['first', 'second'], name: 'u' }]));
  same(tooltipWords(hoverAt(e, tpl.i, tpl.frame, tpl.out.x(2), tpl.out.y(0.5)).tip), ['2', '2: 50%']);
  same(tooltipWords(hoverAt(e, tpl.i, tpl.frame, tpl.out.x(1), tpl.out.y(1)).tip), ['1', 'u', '1', 'first']);
});
test('Chart.js: interaction.mode and plugins.tooltip.enabled choose the hover', () => {
  const e = engine();
  const config = (options) => ({ type: 'line', data: { labels: ['a', 'b', 'c'], datasets: [{ label: 'p', data: [1, 2, 3] }, { label: 'q', data: [3, 2, 1] }] }, options });
  const nearest = e.draw(640, 280, f => f.chart(config({})));
  same(tooltipWords(hoverAt(e, nearest.i, nearest.frame, nearest.out.x('c'), nearest.out.y(3)).tip), ['c', 'p', '3']);
  const index = e.draw(640, 280, f => f.chart(config({ interaction: { mode: 'index' } })));
  same(tooltipWords(hoverAt(e, index.i, index.frame, index.out.x('c'), index.out.y(2)).tip), ['c', 'p', '3', 'q', '1']);
  const off = e.draw(640, 280, f => f.chart(config({ plugins: { tooltip: { enabled: false } } })));
  assert.equal(zones(off.frame).length, 0);
});

// ---------- Chart.js ----------
test('Chart.js: scales, stacks, a second axis and fills become the same drawing a Plotly spec would', () => {
  const e = engine();
  const stacked = e.draw(640, 300, f => f.chart({ type: 'bar', data: { labels: ['a', 'b'], datasets: [{ label: 'p', data: [1, 4] }, { label: 'q', data: [2, 5] }] }, options: { scales: { x: { stacked: true }, y: { stacked: true } } } }));
  assert.equal(stacked.frame.error, null);
  same([...stacked.frame.problems], []);
  near(Math.max(...barValues(stacked.frame, stacked.out).map(v => Math.max(...v))), 9, 0.1);
  // Two stack groups sit side by side.
  const groups = e.draw(640, 300, f => f.chart({ type: 'bar', data: { labels: ['a'], datasets: [{ data: [1], stack: 's' }, { data: [2], stack: 's' }, { data: [4], stack: 't' }] }, options: { scales: { x: { stacked: true }, y: { stacked: true } } } }));
  const rects = kinds(groups.frame, 'rect').filter(r => inPlot(r, groups.out)).sort((a, b) => a.x - b.x);
  near(rects[0].x, rects[1].x, 1e-6);
  assert.ok(rects[2].x > rects[0].x + rects[0].w - 0.01);
  const horizontal = e.draw(640, 260, f => f.chart({ type: 'bar', data: { labels: ['a', 'b'], datasets: [{ data: [10, 20] }] }, options: { indexAxis: 'y' } }));
  assert.equal(horizontal.out.yType, 'category');
  // Chart.js lists a horizontal chart's labels from the top.
  const hb = kinds(horizontal.frame, 'rect').filter(r => inPlot(r, horizontal.out)).sort((a, b) => a.y - b.y);
  assert.ok(horizontal.out.y('a') < horizontal.out.y('b'));
  near(horizontal.out.fromX(hb[1].x + hb[1].w), 20, 0.1);
  const two = e.draw(640, 300, f => f.chart({ data: { labels: ['a', 'b'], datasets: [{ type: 'bar', data: [10, 20] }, { type: 'line', data: [0.5, 0.9], yAxisID: 'right' }] }, options: { scales: { right: { position: 'right', min: 0, max: 1 } } } }));
  assert.equal(two.frame.error, null);
  assert.equal(two.out.xy2, two.out.xright);
  same(two.out.xright.yRange, [0, 1]);
  const log = e.draw(640, 300, f => f.chart({ type: 'line', data: { labels: [1, 2, 3], datasets: [{ data: [10, 1000, 100000] }] }, options: { scales: { y: { type: 'logarithmic', min: 1, max: 1000000 }, x: { type: 'linear' } } } }));
  assert.equal(log.out.yType, 'log');
  same(log.out.yRange, [1, 1000000]);
  near(log.out.y(1000), (log.out.box[1] + log.out.box[3]) / 2, 1e-6);
  const time = e.draw(640, 300, f => f.chart({ type: 'line', data: { datasets: [{ data: [{ x: '2024-01-01', y: 1 }, { x: '2024-03-01', y: 2 }] }] }, options: { scales: { x: { type: 'time', time: { unit: 'month' } } } } }));
  assert.equal(time.out.xType, 'date');
  same(time.out.xTicks.map(t => t.value), [0, 1, 2].map(m => Date.UTC(2024, m, 1)));
  // fill: '+1' closes on the next dataset's line; 'origin' on zero.
  const fill = e.draw(640, 300, f => f.chart({ type: 'line', data: { labels: ['a', 'b'], datasets: [{ data: [5, 6], fill: '+1' }, { data: [2, 3], fill: 'origin' }] } }));
  const areas = kinds(fill.frame, 'path').filter(p => p.s.stroke === 'none').map(p => pathPoints(p.d).map(q => Math.round(fill.out.fromY(q[1]))));
  same(areas.map(a => [Math.min(...a), Math.max(...a)]), [[2, 6], [0, 3]]);
  const reversed = e.draw(640, 300, f => f.chart({ type: 'line', data: { labels: ['a', 'b'], datasets: [{ data: [1, 2] }] }, options: { scales: { y: { reverse: true, ticks: { stepSize: 0.5, callback: v => `${v} m` } } } } }));
  assert.ok(reversed.out.y(2) > reversed.out.y(1));
  // (A step below the lowest marker keeps it clear of the axis line.)
  same(reversed.out.yTicks.map(t => t.text), ['0.5 m', '1 m', '1.5 m', '2 m']);
  const radar = e.draw(520, 340, f => f.chart({ type: 'radar', data: { labels: ['a', 'b', 'c', 'd'], datasets: [{ data: [1, 2, 3, 4] }] }, options: { scales: { r: { min: 0, max: 4 } } } }));
  // Chart.js's radar starts at the top and runs clockwise.
  const top = radar.out.point('a', 4), right = radar.out.point('b', 4);
  near(top[0], radar.out.cx, 1e-6); near(top[1], radar.out.cy - radar.out.r, 1e-6); near(right[0], radar.out.cx + radar.out.r, 1e-6);
});

// ---------- any size ----------
test('charts fit any drawing from 320 × 200 to 1200 × 600', () => {
  const specs = [
    f => f.plot([{ x: ['Alpha', 'Beta', 'Gamma', 'Delta', 'Epsilon', 'Zeta'], y: [12000, 18500, 16200, 24100, 9000, 14000], type: 'bar', name: 'this year' }, { x: ['Alpha', 'Beta', 'Gamma', 'Delta', 'Epsilon', 'Zeta'], y: [10100, 13900, 17000, 19800, 12000, 8000], type: 'bar', name: 'last year' }], { title: 'Sales by region', yaxis: { title: 'units' }, xaxis: { title: 'region' } }),
    f => f.plot([{ x: Array.from({ length: 50 }, (_, i) => i * 1000), y: Array.from({ length: 50 }, (_, i) => Math.sin(i / 5) * 1e6), name: 'signal' }, { x: Array.from({ length: 50 }, (_, i) => i * 1000), y: Array.from({ length: 50 }, (_, i) => Math.cos(i / 5) * 1e6), name: 'reference' }], { xaxis: { title: 'time (ms)' }, yaxis: { title: 'amplitude' } }),
    f => f.plot([{ type: 'heatmap', z: Array.from({ length: 12 }, (_, r) => Array.from({ length: 12 }, (_, c) => r * c)), colorbar: { title: 'product' } }], { xaxis: { title: 'a' }, yaxis: { title: 'b' } }),
    f => f.plot([{ type: 'pie', labels: ['One', 'Two', 'Three', 'Four', 'Five'], values: [40, 25, 20, 10, 5] }]),
    f => f.plot([{ x: Array.from({ length: 90 }, (_, i) => Date.UTC(2024, 0, 1 + i)), y: Array.from({ length: 90 }, (_, i) => i % 17), mode: 'lines', name: 'daily' }], { xaxis: { type: 'date', title: 'day' }, yaxis: { title: 'count' } }),
    f => f.chart({ type: 'line', data: { labels: ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'], datasets: [{ label: 'Rain', data: [5, 4, 6, 7, 9, 3, 2, 2, 4, 6, 8, 7] }, { label: 'Sun', data: [2, 3, 5, 7, 9, 11, 12, 11, 8, 5, 3, 2] }] }, options: { plugins: { title: { display: true, text: 'A year of weather' } } } }),
    f => f.plot([{ y: [1, 2, 3, 4, 5, 9], type: 'box', name: 'first group' }, { y: [2, 3, 4, 5, 6, 7], type: 'box', name: 'second group' }, { y: [0, 3, 3, 4, 8, 12], type: 'violin', name: 'third group' }]),
    f => f.plot([{ type: 'scatterpolar', r: [3, 4, 2, 5, 4, 3], theta: ['Reading', 'Writing', 'Arithmetic', 'Drawing', 'Singing', 'Reading'], fill: 'toself', name: 'pupil' }]),
  ];
  for (const [w, h] of [[320, 200], [480, 260], [760, 300], [1200, 600]]) specs.forEach((make, k) => {
    for (const em of [0.6, 0.68]) {
      const e = engine(em), { frame } = e.draw(w, h, make);
      assert.equal(frame.error, null, `spec ${k} at ${w} × ${h}: ${frame.error}`);
      same([...frame.problems], [], `spec ${k} at ${w} × ${h}`);
      same(layoutFaults(frame, em).slice(0, 4), [], `spec ${k} at ${w} × ${h}, glyphs ${em} em`);
    }
  });
});

// ---------- odd inputs ----------
// Nothing here may throw, leave the drawing, put text over text or write a number that isn't one.
const ODD = [
  ['no traces', 640, 280, f => f.plot([])],
  ['an empty trace', 640, 280, f => f.plot([{}])],
  ['empty arrays', 640, 280, f => f.plot([{ x: [], y: [] }])],
  ['all missing', 640, 280, f => f.plot([{ x: [1, 2, 3], y: [null, null, null] }])],
  ['one point', 640, 280, f => f.plot([{ x: [3], y: [7], mode: 'markers' }])],
  ['NaN and strings', 640, 280, f => f.plot([{ x: [1, 2, 3, 4], y: [1, NaN, '3', undefined] }])],
  ['y only', 640, 280, f => f.plot([{ y: [3, 1, 2] }])],
  ['log with zero and negatives', 640, 280, f => f.plot([{ x: [0, 1, 10, -5], y: [1, 0, 100, 5] }], { xaxis: { type: 'log' }, yaxis: { type: 'log' } })],
  ['a flat line', 640, 280, f => f.plot([{ x: [1, 2, 3], y: [5, 5, 5] }])],
  ['a flat line at zero', 640, 280, f => f.plot([{ x: [1, 2, 3], y: [0, 0, 0] }])],
  ['huge and tiny numbers', 640, 280, f => f.plot([{ x: [1e-9, 2e-9, 3e-9], y: [1e12, 2e12, 3.5e12] }])],
  ['one bar', 640, 280, f => f.plot([{ x: ['only'], y: [4], type: 'bar' }])],
  ['negative bars', 640, 280, f => f.plot([{ x: ['a', 'b'], y: [-4, -9], type: 'bar', text: ['-4', '-9'] }])],
  ['a bar on a date', 640, 280, f => f.plot([{ x: ['2024-05-01'], y: [4], type: 'bar' }])],
  ['bars on a log axis', 640, 280, f => f.plot([{ x: ['a', 'b', 'c'], y: [1, 100, 10000], type: 'bar' }], { yaxis: { type: 'log' } })],
  ['sixty categories', 640, 280, f => f.plot([{ x: Array.from({ length: 60 }, (_, i) => `category ${i}`), y: Array.from({ length: 60 }, (_, i) => i % 7), type: 'bar' }])],
  ['long labels in a small drawing', 320, 200, f => f.plot([{ x: ['A rather long label', 'Another long label here', 'And a third long one'], y: [1, 2, 3], type: 'bar' }], { title: 'A title that is longer than the drawing is wide, by some way', xaxis: { title: 'an axis title that is also long' }, yaxis: { title: 'and the y axis has a long title too' } })],
  ['thirty series in a small drawing', 320, 200, f => f.plot(Array.from({ length: 30 }, (_, k) => ({ x: [0, 1], y: [k, k + 1], name: `series number ${k}` })))],
  ['a tiny drawing', 160, 100, f => f.plot([{ x: [1, 2, 3], y: [1, 4, 9], name: 'a' }, { x: [1, 2, 3], y: [2, 3, 5], name: 'b' }], { xaxis: { title: 'x' }, yaxis: { title: 'y' } })],
  ['an empty histogram', 640, 280, f => f.plot([{ x: [], type: 'histogram' }])],
  ['a histogram of one value', 640, 280, f => f.plot([{ x: [5, 5, 5, 5], type: 'histogram' }])],
  ['a histogram of dates', 640, 280, f => f.plot([{ x: ['2024-01-01', '2024-01-03', '2024-01-03', '2024-02-10', '2024-03-01'], type: 'histogram' }])],
  ['a histogram of categories', 640, 280, f => f.plot([{ x: ['a', 'b', 'a', 'c', 'a'], type: 'histogram' }])],
  ['a horizontal histogram', 640, 280, f => f.plot([{ y: [1, 2, 2, 3, 3, 3], type: 'histogram', histfunc: 'count' }])],
  ['a box of one value', 640, 280, f => f.plot([{ y: [4], type: 'box' }])],
  ['a box of nothing', 640, 280, f => f.plot([{ y: [], type: 'box', name: 'empty' }])],
  ['a violin of equal values', 640, 280, f => f.plot([{ y: [2, 2, 2, 2], type: 'violin' }])],
  ['a violin of one value', 640, 280, f => f.plot([{ y: [2], type: 'violin', box: { visible: true }, points: 'all' }])],
  ['boxes on a number axis', 640, 280, f => f.plot([{ x: [1, 1, 1, 2, 2, 2, 5, 5, 5], y: [1, 2, 3, 2, 3, 4, 5, 6, 9], type: 'box' }])],
  ['a 1 × 1 heat map', 640, 280, f => f.plot([{ z: [[5]], type: 'heatmap' }])],
  ['a heat map with holes and ragged rows', 640, 280, f => f.plot([{ z: [[1, null, 3], [4, 5], [null, null, null]], type: 'heatmap', texttemplate: '%{z}' }])],
  ['a heat map of equal values', 640, 280, f => f.plot([{ z: [[2, 2], [2, 2]], type: 'heatmap' }])],
  ['a heat map by its edges, on dates', 640, 280, f => f.plot([{ z: [[1, 2], [3, 4]], x: ['2024-01-01', '2024-02-01', '2024-03-01'], y: [0, 1, 2], type: 'heatmap' }])],
  ['a flat contour', 640, 280, f => f.plot([{ z: [[1, 1, 1], [1, 1, 1], [1, 1, 1]], type: 'contour' }])],
  ['a 2 × 2 contour', 640, 280, f => f.plot([{ z: [[0, 1], [1, 2]], type: 'contour', contours: { showlabels: true } }])],
  ['a contour with a hole', 640, 280, f => f.plot([{ z: [[0, 1, 2, 3], [1, null, 3, 4], [2, 3, 4, 5], [3, 4, 5, 6]], type: 'contour' }])],
  ['a pie of zeros', 400, 280, f => f.plot([{ type: 'pie', labels: ['a', 'b'], values: [0, 0] }])],
  ['a pie of one slice', 400, 280, f => f.plot([{ type: 'pie', labels: ['all'], values: [10], textinfo: 'label+percent' }])],
  ['a pie with a negative and no labels', 400, 280, f => f.plot([{ type: 'pie', values: [5, -2, 3] }])],
  ['a pie of forty slices', 520, 300, f => f.plot([{ type: 'pie', labels: Array.from({ length: 40 }, (_, i) => `slice ${i}`), values: Array.from({ length: 40 }, (_, i) => i + 1), textinfo: 'label' }])],
  ['a sankey with a cycle', 640, 300, f => f.plot([{ type: 'sankey', node: { label: ['a', 'b', 'c'] }, link: { source: [0, 1, 2], target: [1, 2, 0], value: [3, 2, 1] } }])],
  ['a sankey with no links', 640, 300, f => f.plot([{ type: 'sankey', node: { label: ['a', 'b'] }, link: { source: [], target: [], value: [] } }])],
  ['a sankey of forty nodes', 640, 300, f => f.plot([{ type: 'sankey', node: { label: Array.from({ length: 41 }, (_, i) => `node ${i}`) }, link: { source: Array.from({ length: 40 }, () => 0), target: Array.from({ length: 40 }, (_, i) => i + 1), value: Array.from({ length: 40 }, (_, i) => 1 + i % 3) } }])],
  ['a treemap with an unknown parent and zeros', 640, 300, f => f.plot([{ type: 'treemap', labels: ['a', 'b', 'c', 'd'], parents: ['', 'a', 'nobody', 'a'], values: [0, 5, 3, 0] }])],
  ['a treemap with no values', 640, 300, f => f.plot([{ type: 'treemap', labels: ['root', 'x', 'y', 'z'], parents: ['', 'root', 'root', 'x'] }])],
  ['a treemap that is its own parent', 640, 300, f => f.plot([{ type: 'treemap', labels: ['a', 'b'], parents: ['b', 'a'], values: [1, 2] }])],
  ['a deep sunburst', 400, 300, f => f.plot([{ type: 'sunburst', labels: ['a', 'b', 'c', 'd', 'e', 'f'], parents: ['', 'a', 'b', 'c', 'd', 'e'], values: [1, 1, 1, 1, 1, 1], maxdepth: 4 }])],
  ['an indicator with no value', 400, 200, f => f.plot([{ type: 'indicator', mode: 'gauge+number+delta', title: { text: 'nothing' } }])],
  ['a small gauge', 200, 120, f => f.plot([{ type: 'indicator', mode: 'gauge+number', value: 123456, gauge: { axis: { range: [0, 200000] } } }])],
  ['an empty table', 400, 200, f => f.plot([{ type: 'table' }])],
  ['a table with no header and wide cells', 320, 200, f => f.plot([{ type: 'table', cells: { values: [['a very long cell of text that will not fit its column', 'b'], [1.23456789, 2]] }, columnwidth: [3, 1] }])],
  ['an empty polar plot', 400, 300, f => f.plot([{ type: 'scatterpolar', r: [], theta: [] }])],
  ['a polar plot of one name', 400, 300, f => f.plot([{ type: 'barpolar', r: [3], theta: ['only'] }])],
  ['polar in radians with a hole', 400, 300, f => f.plot([{ type: 'scatterpolar', r: [1, 2, 3, 2], theta: [0, 1.57, 3.14, 4.71], thetaunit: 'radians', mode: 'lines+markers+text', text: ['a', 'b', 'c', 'd'] }], { polar: { hole: 0.3, angularaxis: { thetaunit: 'radians' } } })],
  ['a grid with empty cells', 640, 400, f => f.plot([{ x: [1, 2], y: [1, 2] }, { x: [1, 2], y: [2, 1], xaxis: 'x5', yaxis: 'y5' }], { grid: { rows: 3, columns: 3, pattern: 'independent' } })],
  ['a grid by its subplots', 640, 400, f => f.plot([{ x: [1, 2], y: [1, 2] }, { x: [1, 2], y: [2, 1], xaxis: 'x2', yaxis: 'y2' }], { grid: { rows: 2, columns: 1, subplots: [['x2y2'], ['xy']] } })],
  ['pies and a plot in one grid', 760, 300, f => f.plot([{ x: [1, 2, 3], y: [2, 1, 3] }, { type: 'pie', labels: ['a', 'b'], values: [1, 2], domain: { row: 0, column: 1 } }, { type: 'indicator', value: 5, domain: { row: 0, column: 2 } }], { grid: { rows: 1, columns: 3 } })],
  ['an axis lying over nothing', 640, 280, f => f.plot([{ x: [1, 2], y: [1, 2], yaxis: 'y2' }], { yaxis2: { overlaying: 'y', side: 'right' } })],
  ['three y axes', 640, 280, f => f.plot([{ x: [1, 2], y: [1, 2] }, { x: [1, 2], y: [10, 20], yaxis: 'y2' }, { x: [1, 2], y: [100, 300], yaxis: 'y3' }], { yaxis2: { overlaying: 'y', side: 'right' }, yaxis3: { overlaying: 'y', side: 'left', showticklabels: false } })],
  ['shapes and annotations on dates and names', 640, 280, f => f.plot([{ x: ['2024-01-01', '2024-06-01'], y: [1, 2] }], { shapes: [{ type: 'rect', x0: '2024-02-01', x1: '2024-03-01', y0: 0, y1: 1, yref: 'paper', fillcolor: 'red', opacity: 0.2, line: { width: 0 }, label: { text: 'February' } }, { type: 'line', x0: '2024-04-01', x1: '2024-04-01', y0: 0, y1: 1, yref: 'y domain', label: { text: 'April', textposition: 'end' } }], annotations: [{ x: '2024-05-01', y: 1.8, text: 'late <b>spring</b>' }] })],
  ['an annotation far outside', 640, 280, f => f.plot([{ x: [1, 2], y: [1, 2] }], { annotations: [{ x: 50, y: -40, text: 'off the plot', ax: 300, ay: 300 }, { xref: 'paper', yref: 'paper', x: 1.4, y: 1.4, text: 'past the corner', showarrow: false }] })],
  ['tick text longer than the axis', 320, 200, f => f.plot([{ x: [1, 2, 3], y: [1, 2, 3] }], { xaxis: { tickvals: [1, 2, 3], ticktext: ['the first of them', 'the second of them', 'the third of them'] }, yaxis: { tickprefix: 'about ', ticksuffix: ' units' } })],
  ['every tick asked for', 640, 280, f => f.plot([{ x: [0, 100], y: [0, 1] }], { xaxis: { dtick: 1 }, yaxis: { dtick: 0.01 } })],
  ['a reversed log date mix', 640, 280, f => f.plot([{ x: ['2024-01-01', '2024-01-02', '2024-01-03'], y: [1, 10, 100] }], { xaxis: { autorange: 'reversed' }, yaxis: { type: 'log', autorange: 'reversed' } })],
  ['legend on the left, many', 640, 200, f => f.plot(Array.from({ length: 14 }, (_, k) => ({ x: [0, 1], y: [k, k], name: `series with a long name ${k}` })), { legend: { x: -0.2, orientation: 'v' } })],
  ['hover by x on bars', 640, 280, f => f.plot([{ x: ['a', 'b'], y: [1, 2], type: 'bar', name: 'p' }, { x: ['a', 'b'], y: [2, 1], type: 'bar', name: 'q' }], { hovermode: 'x unified' })],
  ['chart: empty', 640, 280, f => f.chart({})],
  ['chart: no datasets', 640, 280, f => f.chart({ type: 'bar', data: { labels: ['a', 'b'] } })],
  ['chart: data without labels', 640, 280, f => f.chart({ type: 'line', data: { datasets: [{ data: [3, 1, 2] }] } })],
  ['chart: an empty pie', 400, 280, f => f.chart({ type: 'pie', data: { labels: [], datasets: [{ data: [] }] } })],
  ['chart: an empty radar', 400, 280, f => f.chart({ type: 'radar', data: { labels: ['a', 'b', 'c'], datasets: [] } })],
  ['chart: horizontal stacked with negatives', 640, 280, f => f.chart({ type: 'bar', data: { labels: ['a', 'b'], datasets: [{ label: 'p', data: [3, -2] }, { label: 'q', data: [-1, 4] }] }, options: { indexAxis: 'y', scales: { x: { stacked: true }, y: { stacked: true } } } })],
  ['chart: floating bars and gaps', 640, 280, f => f.chart({ type: 'bar', data: { labels: ['a', 'b', 'c'], datasets: [{ label: 'range', data: [[1, 4], [2, 6], null] }, { type: 'line', label: 'gappy', data: [2, null, 5], spanGaps: true, showLine: true }] } })],
  ['chart: bubbles of size zero and huge', 400, 280, f => f.chart({ type: 'bubble', data: { datasets: [{ data: [{ x: 1, y: 1, r: 0 }, { x: 2, y: 2, r: 400 }] }] } })],
  ['chart: twelve datasets and a long title', 320, 200, f => f.chart({ type: 'line', data: { labels: ['a', 'b'], datasets: Array.from({ length: 12 }, (_, k) => ({ label: `dataset ${k}`, data: [k, k + 1] })) }, options: { plugins: { title: { display: true, text: ['A title', 'on two lines'] }, legend: { position: 'bottom' } } } })],
  ['chart: legend left and right of small charts', 320, 200, f => f.chart({ type: 'doughnut', data: { labels: ['one long label', 'another long label', 'a third'], datasets: [{ data: [1, 2, 3] }] }, options: { plugins: { legend: { position: 'left' } } } })],
];
for (const [name, w, h, make] of ODD) {
  test(`odd input: ${name}`, () => {
    for (const em of [0.6, 0.68]) {
      const e = engine(em), { frame, i } = e.draw(w, h, make);
      assert.equal(frame.error, null, frame.error && frame.error.split('\n')[0]);
      same(frame.problems, []);
      const text = JSON.stringify(frame.shapes);
      assert.ok(!/NaN|Infinity/.test(text), 'a shape has a number that isn\'t one');
      for (const s of flat(frame.shapes)) for (const k of ['x', 'y', 'w', 'h', 'x1', 'y1', 'x2', 'y2', 'cx', 'cy', 'r', 'rx', 'ry']) if (k in s && s.k !== 'group') assert.ok(typeof s[k] === 'number' && isFinite(s[k]), `${s.k}.${k} is ${s[k]}`);
      same(layoutFaults(frame, em).slice(0, 4), [], `glyphs ${em} em`);
      for (const zone of zones(frame)) for (const [u, v] of [[0.5, 0.5], [0.05, 0.9], [0.95, 0.1]]) {
        const { frame: next, tip } = hoverAt(e, i, frame, zone.x + zone.w * u, zone.y + zone.h * v, zone);
        assert.equal(next.error, null, next.error && next.error.split('\n')[0]);
        for (const p of pieces(tip, em)) { const b = box(p.points, null); assert.ok(b[0] >= -1 && b[1] >= -1 && b[2] <= w + 1 && b[3] <= h + 1, `the tooltip leaves the drawing: ${p.text != null ? p.text : p.shape.k} at [${b.map(Math.round)}]`); }
      }
    }
  });
}

// ---------- the reference lists what is read ----------
test('the reference (docs/learn-explainer-format.md, Charts) names every attribute the charts read', () => {
  const doc = fs.readFileSync(join(root, 'docs/learn-explainer-format.md'), 'utf8');
  const start = doc.indexOf('\n## Charts'), end = doc.indexOf('\n## ', start + 5);
  assert.ok(start > 0 && end > start);
  const charts = doc.slice(start, end), reads = engine().Charts.reads;
  assert.match(charts.split('\n').slice(2).find(l => l.trim()), /Plotly\.js.*Chart\.js/);
  const missing = [];
  // An attribute is named by its last name, in code, in the row of its type (or in a shared row the type's row points to).
  for (const [type, paths] of Object.entries(reads)) for (const path of paths) {
    const leaf = path.split('.').pop().replace('[]', '');
    if (leaf === '*') continue;
    if (!new RegExp('`[^`]*\\b' + leaf.replace(/[$]/g, '\\$') + '\\b[^`]*`').test(charts)) missing.push(`${type}: ${path}`);
  }
  same(missing, []);
  for (const type of [...engine().Charts.traces, ...engine().Charts.charts]) assert.ok(charts.includes('`' + type + '`'), `the type ${type}`);
});
test('the reference\'s own examples draw without a problem', () => {
  const doc = fs.readFileSync(join(root, 'docs/learn-explainer-format.md'), 'utf8');
  const start = doc.indexOf('\n## Charts'), charts = doc.slice(start, doc.indexOf('\n## ', start + 5));
  const blocks = [...charts.matchAll(/```js example\n([\s\S]*?)```/g)].map(m => m[1]);
  assert.ok(blocks.length >= 1);
  let drawn = 0;
  for (const code of blocks) for (const em of [0.6, 0.68]) {
    const e = engine(em), made = [];
    e.sandbox.figure = (options, setup) => made.push([options, setup]);
    vm.runInContext(code, e.sandbox);
    for (const [options, setup] of made) {
      const [, frame] = e.mount(options, setup);
      assert.equal(frame.error, null, frame.error && frame.error.split('\n')[0]);
      same(frame.problems, []);
      same(layoutFaults(frame, em).slice(0, 4), []);
      drawn++;
    }
  }
  assert.ok(drawn >= 4, `${drawn} figures`);
});

console.log(`explainer charts: ${passed} passed, ${failures.length} failed`);
for (const f of failures) console.log(`FAIL ${f}`);
process.exit(failures.length ? 1 : 0);
