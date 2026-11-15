#!/usr/bin/env node
// The figure engine's layout and kits (kits.js), run in Node with a stub
// host that measures text by its size: views mapping coordinates both ways,
// small multiples, the graph layouts (no overlaps, edges pointing forward,
// the same layout every time, inside the box, quick), and every kit drawing
// inside its drawing with its text inside its boxes.
//
//   node scripts/learn/explainer_kits.test.mjs
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const here = dirname(fileURLToPath(import.meta.url));
const source = execFileSync('python3', [join(here, 'build_runtime.py'), '--engine'], { encoding: 'utf8', maxBuffer: 64 << 20 });

let passed = 0;
const failures = [];
function test(name, fn) {
  try { fn(); passed++; } catch (e) { failures.push(`${name}: ${e.message}`); if (process.env.TRACE) console.error(e.stack); }
}
const plain = v => v === undefined ? null : JSON.parse(JSON.stringify(v, (k, x) => x === undefined ? null : x));
const same = (a, b, message) => assert.deepEqual(plain(a), plain(b), message);
const near = (a, b, message, eps = 1e-6) => assert.ok(Math.abs(a - b) <= eps, `${message || ''} ${a} isn't ${b}`);

// Text as a monospace font would set it: 0.6 of its size a character.
const textWidth = (spans, s) => spans.reduce((a, span) => a + [...span.t].length * (span.size || (s && s.size) || 14) * 0.6, 0);
function engine() {
  const sandbox = {};
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox, { filename: 'engine.js' });
  const state = { now: 0 };
  sandbox.ExplainerCore.extend((f, kit) => { f._kit = kit; });
  const core = sandbox.ExplainerCore.create({
    measure: (spans, s) => ({ width: textWidth(spans, s), height: ((s && s.size) || 14) * 1.2 }),
    measureHtml: (html, width) => ({ width: width ?? 120, height: 40 }),
    now: () => state.now, label: () => null, checked: () => null,
  });
  return {
    core, state, Core: sandbox.ExplainerCore,
    mount(options, setup) { const i = core.define(options, setup); return [i, core.mount(i)]; },
    step(i, ms) { state.now += ms; return core.tick(i); },
  };
}
const mul = (m, n) => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
const flat = shapes => shapes.flatMap(s => s.k === 'group' ? [s, ...flat(s.children)] : [s]);
const find = (frame, k) => flat(frame.shapes).filter(s => s.k === k);
// Every shape's box in the drawing: [kind, left, top, right, bottom, shape].
function boxes(Core, shapes, m = [1, 0, 0, 1, 0, 0], out = []) {
  for (const s of shapes) {
    if (s.k === 'group') { boxes(Core, s.children, s.matrix ? mul(m, s.matrix) : m, out); continue; }
    let pts = [];
    if (s.k === 'rect' || s.k === 'image') pts = [[s.x, s.y], [s.x + s.w, s.y + s.h]];
    else if (s.k === 'circle') pts = [[s.cx - s.r, s.cy - s.r], [s.cx + s.r, s.cy + s.r]];
    else if (s.k === 'ellipse') pts = [[s.cx - s.rx, s.cy - s.ry], [s.cx + s.rx, s.cy + s.ry]];
    else if (s.k === 'line') pts = [[s.x1, s.y1], [s.x2, s.y2]];
    else if (s.k === 'polyline' || s.k === 'polygon') pts = s.points;
    else if (s.k === 'path') {
      for (const g of Core.path.parse(s.d)) {
        if (g.c === 'Z') continue;
        pts.push([g.x, g.y]);
        // A curve's own points (not its control points, which it doesn't reach).
        const at = (t, a, b, c, d) => d === undefined ? (1 - t) ** 2 * a + 2 * (1 - t) * t * b + t * t * c : (1 - t) ** 3 * a + 3 * (1 - t) ** 2 * t * b + 3 * (1 - t) * t * t * c + t ** 3 * d;
        if (g.c === 'Q') for (const t of [0.25, 0.5, 0.75]) pts.push([at(t, g.px, g.x1, g.x), at(t, g.py, g.y1, g.y)]);
        if (g.c === 'C') for (const t of [0.25, 0.5, 0.75]) pts.push([at(t, g.px, g.x1, g.x2, g.x), at(t, g.py, g.y1, g.y2, g.y)]);
      }
    } else if (s.k === 'text') {
      if (!s.spans.some(span => span.t.trim())) continue;
      const w = textWidth(s.spans, s.s), size = s.s.size || 14, x0 = s.s.anchor === 'middle' ? s.x - w / 2 : s.s.anchor === 'end' ? s.x - w : s.x;
      pts = [[x0, s.y - size * 0.8], [x0 + w, s.y + size * 0.25]];
    } else continue;
    if (s.s && s.s.opacity === 0) continue;
    const moved = pts.flatMap(([x, y]) => [[m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]]);
    if (s.k === 'rect' || s.k === 'circle' || s.k === 'ellipse' || s.k === 'image' || s.k === 'text') { const [[x1, y1], [x2, y2]] = pts; moved.push([m[0] * x1 + m[2] * y2 + m[4], m[1] * x1 + m[3] * y2 + m[5]], [m[0] * x2 + m[2] * y1 + m[4], m[1] * x2 + m[3] * y1 + m[5]]); }
    if (!moved.length) continue;
    out.push([s.k, Math.min(...moved.map(p => p[0])), Math.min(...moved.map(p => p[1])), Math.max(...moved.map(p => p[0])), Math.max(...moved.map(p => p[1])), s]);
  }
  return out;
}
// Everything a frame draws is inside its drawing (a stroke's half-width of slack).
function inside(e, frame, what, slack = 2) {
  for (const [k, l, t, r, b, s] of boxes(e.Core, frame.shapes)) {
    assert.ok(l >= -slack && t >= -slack && r <= frame.width + slack && b <= frame.height + slack, `${what}: a ${k} reaches [${[l, t, r, b].map(v => Math.round(v))}] outside ${frame.width} × ${frame.height}${k === 'text' ? ` ("${s.spans.map(x => x.t).join('')}")` : ''}`);
  }
}
const noProblems = (frame, what) => { assert.equal(frame.error, null, `${what}: ${frame.error}`); same(frame.problems, [], what); };
// Boxes that don't overlap (touching is fine).
function apart(nodes, what) {
  const list = Object.entries(nodes);
  for (let i = 0; i < list.length; i++) for (let j = i + 1; j < list.length; j++) {
    const [ia, a] = list[i], [ib, b] = list[j];
    assert.ok(a.right <= b.left + 0.5 || b.right <= a.left + 0.5 || a.bottom <= b.top + 0.5 || b.bottom <= a.top + 0.5, `${what}: nodes ${ia} and ${ib} overlap`);
  }
}

// ---------- views ----------
test('f.view is SVG\'s nested svg: its own coordinates, both ways, and f.width and f.height are the viewBox\'s', () => {
  const e = engine();
  let v, seen, kitSeen;
  const [, fr] = e.mount({ width: 400, height: 300 }, f => {
    v = f.view({ x: 100, y: 50, width: 200, height: 100, viewBox: [0, 0, 20, 10] }, () => {
      seen = [f.width, f.height]; kitSeen = [f._kit.options.width, f._kit.options.height];
      f.rect(5, 2, 10, 4);
      return 'drawn';
    });
  });
  same(seen, [20, 10]); same(kitSeen, [20, 10], 'a module (a chart) reads the view\'s size too');
  same(fr.shapes[0].matrix, [10, 0, 0, 10, 100, 50]);
  same(v.toDrawing(5, 2), [150, 70]); same(v.fromDrawing(150, 70), [5, 2]);
  same([v.x, v.y, v.width, v.height, v.scale, v.result], [100, 50, 200, 100, [10, 10], 'drawn']);
  const [[, l, t, r, b]] = boxes(e.Core, fr.shapes);
  same([l, t, r, b], [150, 70, 250, 110], 'the rect lands where the view puts it');
  noProblems(fr, 'view');
});
test('a view keeps its viewBox\'s shape (xMidYMid meet) unless told otherwise; clip is SVG\'s overflow', () => {
  const e = engine();
  const out = {};
  const [, fr] = e.mount({ width: 400, height: 300 }, f => {
    out.meet = f.view({ x: 0, y: 0, width: 200, height: 100, viewBox: [0, 0, 10, 10] }, () => {});
    out.none = f.view({ x: 0, y: 0, width: 200, height: 100, viewBox: '0 0 10 10', preserveAspectRatio: 'none' }, () => {});
    out.slice = f.view({ x: 0, y: 0, width: 200, height: 100, viewBox: [0, 0, 10, 10], preserveAspectRatio: 'xMinYMax slice', clip: true }, () => {});
    out.whole = f.view({ x: 20, y: 30 }, () => { out.rest = [f.width, f.height]; });
  });
  same(out.meet.matrix, [10, 0, 0, 10, 50, 0], 'centred, at the smaller scale');
  same(out.none.matrix, [20, 0, 0, 10, 0, 0]);
  same(out.slice.matrix, [20, 0, 0, 20, 0, -100], 'filling, aligned to the left and bottom');
  same(fr.shapes[2].clip, { rect: [0, 0, 10, 10] });
  assert.equal(fr.shapes[0].clip, null, 'no clip unless asked (a clipped group is drawn as a picture)');
  same(out.rest, [380, 270], 'without a size, the rest of the drawing');
  noProblems(fr, 'views');
});
test('handlers inside a view get the pointer in the view\'s coordinates; views nest', () => {
  const e = engine();
  const got = {};
  const [i, fr] = e.mount({ width: 400, height: 300 }, f => () => {
    f.view({ x: 100, y: 50, width: 200, height: 100, viewBox: [0, 0, 20, 10] }, () => {
      f.rect(0, 0, 20, 10, { drag: (x, y) => { got.drag = [x, y]; }, click: (x, y) => { got.click = [x, y]; }, hover: (x, y) => { got.hover = [x, y]; }, wheel: (dy, x, y) => { got.wheel = [dy, x, y]; } });
      f.view({ x: 10, y: 5, width: 10, height: 5, viewBox: [100, 100, 100, 50] }, () => {
        got.inner = [f.width, f.height];
        f.circle(150, 125, 10, { click: (x, y) => { got.nested = [x, y]; } });
      });
    });
  });
  const rect = find(fr, 'rect')[0], circle = find(fr, 'circle')[0];
  e.core.event(i, { k: 'grab', handle: rect.drag, x: 150, y: 70 });
  e.core.event(i, { k: 'drag', handle: rect.drag, x: 150, y: 70 });
  same(got.drag, [5, 2]);
  let now = e.core.event(i, { k: 'press', handle: find(fr, 'rect')[0].click, x: 300, y: 150 }) || fr;
  // (Handler ids are a draw's own: each event names the newest frame's.)
  now = e.core.event(i, { k: 'redraw' });
  e.core.event(i, { k: 'press', handle: find(now, 'rect')[0].click, x: 300, y: 150 });
  same(got.click, [20, 10]);
  now = e.core.event(i, { k: 'redraw' });
  e.core.event(i, { k: 'wheel', handle: find(now, 'rect')[0].wheel, dy: 3, x: 100, y: 50 });
  same(got.wheel, [3, 0, 0]);
  now = e.core.event(i, { k: 'redraw' });
  e.core.event(i, { k: 'hover', handle: find(now, 'rect')[0].hover, x: 200, y: 100 });
  same(got.hover, [10, 5]);
  e.core.event(i, { k: 'hover', handle: null });
  same(got.hover, [null, null], 'leaving is still (null, null)');
  now = e.core.event(i, { k: 'redraw' });
  // The nested view: the drawing's (250, 125) is the outer view's (15, 7.5), the inner one's (150, 125).
  e.core.event(i, { k: 'press', handle: find(now, 'circle')[0].click, x: 250, y: 125 });
  same(got.nested, [150, 125]);
  same(got.inner, [100, 50]);
  assert.ok(circle.click);
});
test('f.axes and a chart drawn in a view fit it', () => {
  const e = engine();
  let ax, plot;
  const [, fr] = e.mount({ width: 600, height: 400 }, f => {
    f.view({ x: 300, y: 200, width: 300, height: 200 }, () => {
      ax = f.axes({ x: [0, 1], y: [0, 1] });
      plot = f.plot([{ x: [1, 2, 3], y: [2, 1, 3] }], {});
    });
  });
  same(ax.box, [40, 20, 280, 170], 'the axes\' box is the view\'s, not the drawing\'s');
  assert.ok(plot.box[2] <= 300 && plot.box[3] <= 200, `the chart's plot area ${plot.box} is inside 300 × 200`);
  inside(e, fr, 'a chart in a view');
});
test('f.grid: small multiples, each cell a view, with titles; it gives back the cells', () => {
  const e = engine();
  const seen = [];
  let cells;
  const [, fr] = e.mount({ width: 620, height: 420 }, f => {
    cells = f.grid({ rows: 2, columns: 3, gap: 10, x: 10, y: 10, width: 600, height: 400, titles: ['a', 'b', 'c', 'd', 'e', 'f'] }, (cell, i, row, column) => {
      seen.push([i, row, column, f.width, f.height, cell.width, cell.height]);
      f.rect(0, 0, f.width, f.height);
    });
  });
  assert.equal(cells.length, 6);
  const cw = (600 - 20) / 3, ch = (400 - 10) / 2 - 22;
  near(seen[4][3], cw); near(seen[4][4], ch); same(seen[4].slice(0, 3), [4, 1, 1]);
  near(cells[4].x, 10 + cw + 10); near(cells[4].y, 10 + (400 - 10) / 2 + 10 + 22);
  same(cells[4].toDrawing(0, 0), [cells[4].x, cells[4].y]);
  assert.equal(find(fr, 'text').length, 6, 'a title over each cell');
  const rects = boxes(e.Core, fr.shapes).filter(b => b[0] === 'rect');
  near(rects[5][3], 610); near(rects[5][4], 410);
  inside(e, fr, 'grid');
  // By count alone, near enough square; a grid that can't fit says so.
  const [, auto] = e.mount({ width: 300, height: 300 }, f => { same(f.grid({ count: 5 }, () => {}).map(c => [c.row, c.column]), [[0, 0], [0, 1], [0, 2], [1, 0], [1, 1]]); });
  noProblems(auto, 'grid by count');
  const [, bad] = e.mount({ width: 100, height: 100 }, f => { f.grid({ rows: 1, columns: 20, gap: 10 }, () => {}); });
  assert.match(bad.error, /f\.grid: 1 × 20 cells with a gap of 10 don't fit 100 × 100/);
  const [, wrong] = e.mount({ width: 100, height: 100 }, f => { f.view({ x: 0, widht: 50 }, () => {}); });
  assert.ok(wrong.problems.some(p => /"widht" isn't something f\.view takes; nearest: width/.test(p)), JSON.stringify(wrong.problems));
});

// ---------- graph layouts ----------
const PIPELINE = {
  nodes: ['load', 'parse', 'check', 'plan', 'run', 'cache', 'report', 'store', 'notify'].map(id => ({ id, label: id })),
  edges: [['load', 'parse'], ['parse', 'check'], ['parse', 'plan'], ['check', 'run'], ['plan', 'run'], ['load', 'cache'], ['cache', 'run'], ['run', 'report'], ['run', 'store'], ['store', 'notify'], ['report', 'notify'], ['load', 'report']],
};
const graphOf = (e, spec, size = { width: 760, height: 380 }) => { let g; const [, fr] = e.mount(size, f => { g = f.graph(spec); }); return [g, fr]; };
test('layered (after dagre): no overlaps, every edge points forward, inside the box, in every direction', () => {
  for (const direction of ['LR', 'RL', 'TB', 'BT']) {
    const e = engine(), [g, fr] = graphOf(e, { ...PIPELINE, layout: 'layered', direction }, { width: 760, height: direction === 'LR' || direction === 'RL' ? 380 : 620 });
    noProblems(fr, direction);
    apart(g.nodes, direction);
    inside(e, fr, 'layered ' + direction);
    for (const [a, b] of PIPELINE.edges) {
      const A = g.nodes[a], B = g.nodes[b];
      const forward = direction === 'LR' ? B.left > A.right : direction === 'RL' ? B.right < A.left : direction === 'TB' ? B.top > A.bottom : B.bottom < A.top;
      assert.ok(forward, `${direction}: ${a} → ${b} points forward`);
    }
    assert.equal(g.edges.length, PIPELINE.edges.length);
  }
});
test('layered: ranks are the longest path; a long edge is routed through the ranks between; crossings are taken out', () => {
  const e = engine(), [g, fr] = graphOf(e, { ...PIPELINE, layout: 'layered' });
  const rankX = id => Math.round(g.nodes[id].x);
  // load | parse cache | check plan | run | report store | notify
  assert.ok(rankX('parse') < rankX('check') && rankX('check') === rankX('plan') && rankX('plan') < rankX('run') && rankX('report') === rankX('store'));
  const long = g.edges.find(x => x.from === 'load' && x.to === 'report');
  assert.ok(long.points.length >= 4, `load → report bends through the ranks between (${long.points.length} points)`);
  for (let i = 1; i < long.points.length; i++) assert.ok(long.points[i][0] > long.points[i - 1][0], 'its bends go forward');
  // A ladder drawn twisted comes out untwisted.
  const twisted = { nodes: ['a1', 'a2', 'a3', 'b3', 'b2', 'b1'].map(id => ({ id })), edges: [['a1', 'b1'], ['a2', 'b2'], ['a3', 'b3']] };
  const placed = e.Core.layouts.layered(twisted.nodes.map(() => ({ w: 60, h: 30 })), [[0, 5], [1, 4], [2, 3]], { direction: 'LR' });
  assert.equal(placed.crossings, 0);
  noProblems(fr, 'layered');
  // Its smooth edges are paths that end in an arrowhead pointing along the ranks.
  const curve = find(fr, 'path')[0];
  assert.match(curve.d, /^M[\d.]+,[\d.]+ ?C/);
});
test('layered: cycles and self-loops are handled, and a node with no edges is placed', () => {
  const e = engine();
  const [g, fr] = graphOf(e, { nodes: ['a', 'b', 'c', 'd', 'alone'].map(id => ({ id })), edges: [['a', 'b'], ['b', 'c'], ['c', 'a'], ['c', 'd'], ['d', 'd'], ['b', 'a']], layout: 'layered' });
  noProblems(fr, 'cycle');
  apart(g.nodes, 'cycle');
  inside(e, fr, 'cycle');
  assert.equal(Object.keys(g.nodes).length, 5);
  assert.ok(g.nodes.a.x < g.nodes.b.x && g.nodes.b.x < g.nodes.c.x && g.nodes.c.x < g.nodes.d.x, 'the cycle is broken at its back edge');
  assert.equal(g.edges.length, 6);
});
test('nodes with no place are laid out (layered) without being asked; a layout the format lacks is named', () => {
  const e = engine();
  const [g, fr] = graphOf(e, { nodes: [{ id: 'x' }, { id: 'y' }], edges: [{ from: 'x', to: 'y' }] });
  noProblems(fr, 'default');
  assert.ok(g.nodes.x.right < g.nodes.y.left);
  const [, bad] = graphOf(e, { nodes: [{ id: 'x' }], layout: 'dagre' });
  assert.match(bad.error, /f\.graph's layout "dagre" isn't one it has.*\(it has layered, tree, radial, force, circle, grid\)/);
  const [, dir] = graphOf(e, { nodes: [{ id: 'x' }], layout: 'layered', direction: 'left' });
  assert.match(dir.error, /direction "left" isn't LR, RL, TB or BT/);
  const [, opt] = graphOf(e, { nodes: [{ id: 'x' }], layout: 'layered', rankdir: 'LR' });
  assert.ok(opt.problems.some(p => /"rankdir" isn't something f\.graph takes/.test(p)), JSON.stringify(opt.problems));
});
test('the tidy tree (as d3\'s): parents centred over their children, levels in rows, siblings in order', () => {
  const e = engine();
  const tree = { name: 'root', children: [{ name: 'a', children: [{ name: 'a1' }, { name: 'a2' }, { name: 'a3' }] }, { name: 'b' }, { name: 'c', children: [{ name: 'c1' }, { name: 'c2' }] }] };
  let t;
  const [, fr] = e.mount({ width: 640, height: 300 }, f => { t = f.tree(tree); });
  noProblems(fr, 'tree');
  apart(t.nodes, 'tree');
  inside(e, fr, 'tree');
  const by = Object.fromEntries(t.descendants.map(d => [d.data.name, d]));
  same(t.descendants.map(d => d.depth), [0, 1, 2, 2, 2, 1, 1, 2, 2]);
  near(by.a.x, by.a2.x, 'a over its middle child'); near(by.a.x, (by.a1.x + by.a3.x) / 2);
  near(by.c.x, (by.c1.x + by.c2.x) / 2);
  near(by.root.x, (by.a.x + by.c.x) / 2, 'the root over its first and last');
  assert.ok(by.a.x < by.b.x && by.b.x < by.c.x && by.a3.x < by.c1.x, 'left to right as written');
  near(by.a.y, by.b.y); near(by.a1.y, by.c2.y); assert.ok(by.root.y < by.a.y && by.a.y < by.a1.y);
  assert.equal(t.root.children[2].children[1].data.name, 'c2');
  assert.equal(find(fr, 'polygon').length, 0, 'a tree\'s edges have no arrowheads');
  // Its own accessors, a direction, and the same as a graph's layout.
  let lr;
  const [, fr2] = e.mount({ width: 640, height: 300 }, f => { lr = f.tree({ title: 'top', kids: [{ title: 'left leaf' }, { title: 'right leaf' }] }, { children: 'kids', label: d => d.title, direction: 'LR' }); });
  noProblems(fr2, 'tree LR');
  const names = Object.fromEntries(lr.descendants.map(d => [d.data.title, d]));
  assert.ok(names.top.x < names['left leaf'].x && names['left leaf'].y < names['right leaf'].y);
  const [g, fr3] = graphOf(e, { nodes: ['r', 'x', 'y', 'z'].map(id => ({ id })), edges: [['r', 'x'], ['r', 'y'], ['y', 'z']], layout: 'tree' });
  noProblems(fr3, 'graph tree');
  assert.ok(g.nodes.r.y < g.nodes.x.y && g.nodes.y.y < g.nodes.z.y);
});
test('radial, force, circle and grid: no overlaps, inside the box', () => {
  for (const layout of ['radial', 'force', 'circle', 'grid']) {
    const e = engine(), [g, fr] = graphOf(e, { ...PIPELINE, layout }, { width: 760, height: 520 });
    noProblems(fr, layout);
    apart(g.nodes, layout);
    inside(e, fr, layout);
  }
});
test('a layout is the same every time (force too: run to rest, nothing random)', () => {
  for (const layout of ['layered', 'tree', 'radial', 'force', 'circle', 'grid']) {
    const [a] = graphOf(engine(), { ...PIPELINE, layout }), [b] = graphOf(engine(), { ...PIPELINE, layout });
    same(a.nodes, b.nodes, layout);
  }
  // Drawn again, a graph isn't laid out again: its frame is the same, and quick.
  const e = engine();
  let draws = 0;
  const [i, first] = e.mount({ width: 760, height: 520 }, f => () => { draws++; f.graph({ ...PIPELINE, layout: 'force' }); });
  const again = e.core.event(i, { k: 'redraw' });
  same(again.shapes.map(s => JSON.stringify(s).replace(/"h\d+"/g, '')), first.shapes.map(s => JSON.stringify(s).replace(/"h\d+"/g, '')));
  assert.equal(draws, 2);
});
test('a 200-node layered graph lays out in under 50 ms', () => {
  // Ten ranks of twenty, each node joined to two or three in the next rank.
  const nodes = [], edges = [];
  for (let i = 0; i < 200; i++) nodes.push({ w: 80, h: 36 });
  for (let i = 0; i < 180; i++) { const r = Math.floor(i / 20) + 1; for (const k of [3, 7, 11].slice(0, 2 + (i % 2))) edges.push([i, r * 20 + (i * k + k) % 20]); }
  const e = engine();
  e.Core.layouts.layered(nodes, edges, { direction: 'LR' });   // warm
  const times = [];
  for (let k = 0; k < 7; k++) { const at = process.hrtime.bigint(); e.Core.layouts.layered(nodes, edges, { direction: 'LR' }); times.push(Number(process.hrtime.bigint() - at) / 1e6); }
  times.sort((a, b) => a - b);
  const placed = e.Core.layouts.layered(nodes, edges, { direction: 'LR' });
  // No two nodes of a rank overlap.
  const byRank = new Map();
  placed.pos.forEach((p, i) => { const k = Math.round(p[0]); if (!byRank.has(k)) byRank.set(k, []); byRank.get(k).push(p[1]); });
  assert.equal(byRank.size, 10);
  for (const ys of byRank.values()) { ys.sort((a, b) => a - b); for (let i = 1; i < ys.length; i++) assert.ok(ys[i] - ys[i - 1] >= 36 + 24 - 1e-6, 'nodes of a rank are a nodesep apart'); }
  // The whole of f.graph too: sizing, layout, fitting and drawing.
  const spec = { nodes: nodes.map((_, i) => ({ id: 'n' + i, label: 'n' + i })), edges: edges.map(([a, b]) => ['n' + a, 'n' + b]), layout: 'layered', nodesep: 6, ranksep: 30 };
  const at = process.hrtime.bigint();
  const [g, fr] = graphOf(e, spec, { width: 1600, height: 1400 });
  const whole = Number(process.hrtime.bigint() - at) / 1e6;
  console.log(`  a 200-node, ${edges.length}-edge layered graph: laid out in ${times[3].toFixed(1)} ms (median of 7; ${placed.crossings} crossings), f.graph whole ${whole.toFixed(1)} ms, in node`);
  assert.ok(times[3] < 50, `median ${times[3]} ms`);
  noProblems(fr, '200 nodes');
  apart(g.nodes, '200 nodes');
});
test('a graph too big for its box says so; one that fits is centred', () => {
  const e = engine();
  const many = { nodes: Array.from({ length: 40 }, (_, i) => ({ id: 'node number ' + i })), edges: Array.from({ length: 39 }, (_, i) => ['node number ' + i, 'node number ' + (i + 1)]), layout: 'layered' };
  const [, fr] = graphOf(e, many, { width: 300, height: 120 });
  assert.ok(fr.problems.some(p => /f\.graph: 40 nodes don't fit 268 × 88 at their size/.test(p)), JSON.stringify(fr.problems));
  const [g] = graphOf(e, { nodes: [{ id: 'a' }, { id: 'b' }], edges: [['a', 'b']], layout: 'layered' }, { width: 600, height: 200 });
  near((g.bounds.left + g.bounds.right) / 2, 300); near((g.bounds.top + g.bounds.bottom) / 2, 100);
});
test('node shapes, arrows, curves and groups', () => {
  const e = engine();
  const shapes = ['rect', 'pill', 'circle', 'diamond', 'hexagon', 'cylinder', 'note', 'none'];
  const [g, fr] = graphOf(e, {
    nodes: shapes.map(shape => ({ id: shape, label: shape, shape })),
    edges: [['rect', 'pill', { arrow: 'both' }], ['pill', 'circle', { arrow: 'none', curve: 'step' }], ['circle', 'diamond', { label: 'yes' }], ['diamond', 'hexagon', { curve: 'straight' }], ['hexagon', 'cylinder'], ['cylinder', 'note'], ['note', 'none'], ['rect', 'diamond']],
    groups: [{ id: 'first', label: 'The first two', nodes: ['rect', 'pill'] }],
    layout: 'layered',
  }, { width: 900, height: 300 });
  noProblems(fr, 'shapes');
  apart(g.nodes, 'shapes');
  inside(e, fr, 'shapes');
  assert.ok(g.nodes.circle.r > 0);
  assert.equal(find(fr, 'polygon').filter(p => p.points.length === 4).length, 1, 'a diamond');
  assert.equal(find(fr, 'polygon').filter(p => p.points.length === 6).length, 1, 'a hexagon');
  assert.ok(find(fr, 'path').some(p => /A/.test(p.d)), 'a cylinder\'s ends');
  // Arrowheads: one per edge, none for arrow: 'none', two for 'both'.
  assert.equal(find(fr, 'polygon').filter(p => p.points.length === 3).length, 8 - 1 + 1);
  const box = g.groups.first;
  for (const id of ['rect', 'pill']) assert.ok(g.nodes[id].left >= box.x && g.nodes[id].right <= box.x + box.width && g.nodes[id].top >= box.y + 20 && g.nodes[id].bottom <= box.y + box.height, `${id} is inside its group's box`);
  for (const id of shapes.slice(2)) assert.ok(g.nodes[id].left >= box.x + box.width || g.nodes[id].right <= box.x || g.nodes[id].top >= box.y + box.height || g.nodes[id].bottom <= box.y, `${id} is outside the group's box`);
  const [, bad] = graphOf(e, { nodes: [{ id: 'a', shape: 'star' }], layout: 'grid' });
  assert.ok(bad.problems.some(p => /shape "star" isn't one f\.graph draws/.test(p)));
});
test('a graph placed by hand draws as it did (version 3), and takes shapes and arrows too', () => {
  const e = engine();
  const [g, fr] = graphOf(e, {
    nodes: [{ id: 'a', x: 70, y: 140, label: 'a = 0.5', sub: 'grad 1.2' }, { id: 'mul', op: '×', x: 200, y: 140 }, { id: 'rest', text: '… → L', x: 330, y: 140 }],
    edges: [['a', 'mul', { stroke: 'blue', label: '2', labelAt: [0, -10] }], ['mul', 'rest', { 'stroke-dasharray': '5 4' }]],
    myOwnNote: 'kept by the page',
  });
  noProblems(fr, 'by hand');
  same([g.nodes.a.w, g.nodes.a.h, g.nodes.mul.r], [124, 60, 24]);
  same(fr.shapes.slice(0, 2).map(s => s.k), ['group', 'text'], 'an arrow (a group of its head and line), then its label');
  same(fr.shapes[0].children.map(s => s.k), ['polygon', 'line']);
  assert.equal(find(fr, 'text').find(t => t.spans[0].t === 'a = 0.5').s.size, 16);
});
test('a kit\'s parts are keyed under its key, so a graph moves between draws', () => {
  const e = engine();
  let wide = false;
  const [i] = e.mount({ width: 600, height: 200, transition: { duration: 1, ease: 'linear' } }, f => {
    f.button('Wider', () => { wide = true; });
    return () => f.graph({ nodes: [{ id: 'a' }, { id: 'b' }], edges: [['a', 'b']], layout: 'layered', ranksep: wide ? 200 : 40, key: 'g' });
  });
  const before = e.core.event(i, { k: 'redraw' });
  const x0 = find(before, 'rect')[0].x;
  e.core.event(i, { k: 'click', control: before.controls[0].id });
  const mid = e.step(i, 500), end = e.step(i, 600);
  const x1 = find(end, 'rect')[0].x;
  assert.ok(Math.abs(x1 - x0) > 50);
  near(find(mid, 'rect')[0].x, (x0 + x1) / 2, 'a node half-way');
  assert.ok(!e.core.animating(i));
});

// ---------- every kit: inside its drawing, its text inside its boxes ----------
const long = 'a remarkably long label that no cell could hold';
const KITS = {
  graph: f => f.graph({ ...PIPELINE, layout: 'layered', groups: [{ id: 'g', label: 'Workers', nodes: ['check', 'plan'] }] }),
  tree: f => f.tree({ name: 'root', children: [{ name: 'left', children: [{ name: '1' }, { name: '2' }] }, { name: 'right', children: [{ name: '3' }] }] }),
  radialTree: f => f.tree({ name: 'root', children: Array.from({ length: 6 }, (_, i) => ({ name: 'n' + i, children: [{ name: 'x' }, { name: 'y' }] })) }, { layout: 'radial' }),
  stateMachine: f => f.stateMachine({ initial: 'idle', states: { idle: { on: { FETCH: 'loading' } }, loading: { on: { RESOLVE: 'success', REJECT: 'failure' } }, success: { type: 'final' }, failure: { on: { RETRY: 'loading' } } } }, { current: 'loading' }),
  numberLine: f => f.numberLine({ min: -5, max: 5, points: [{ value: 2, label: 'x' }, { value: -3, open: true }], ranges: [{ from: -1, to: 3, label: 'between', open: [true, false] }], jumps: [{ from: -4, to: -1, label: '+3' }] }),
  matrix: f => f.matrix([[1, 2, 3], [4, 5, 6], [7, 8, 9]], { label: 'A =', rowLabels: ['r0', 'r1', 'r2'], colLabels: ['c0', 'c1', 'c2'], highlight: [{ row: 1 }, { cell: [0, 2], color: 'red' }] }),
  vector: f => { const ax = f.axes({ x: [-3, 3], y: [-2, 2], lines: 'zero' }); f.vector(ax, [2, 1], { label: 'v', components: true }); f.vector(ax, [-2, -1], [-1, 1.5], { label: 'w', stroke: 'green' }); },
  vectorField: f => { const ax = f.axes({ x: [-2, 2], y: [-2, 2] }); f.vectorField((x, y) => [-y, x], ax, { colorscale: 'Viridis' }); },
  grid2d: f => { const ax = f.axes({ x: [-4, 4], y: [-3, 3], lines: false }); f.grid2d(ax, { matrix: [[1, 1], [0, 1]], basis: true }); },
  contour: f => { const ax = f.axes({ x: [-2, 2], y: [-2, 2] }); f.contour((x, y) => x * x + y * y, ax, 6, { labels: true }); },
  area: f => { const ax = f.axes({ x: [0, 4], y: [0, 5] }); f.curve(x => x * x / 4 + 1, ax); f.area(x => x * x / 4 + 1, ax, 1, 3); },
  parametric: f => { const ax = f.axes({ x: [-1.5, 1.5], y: [-1.5, 1.5] }); f.parametric(t => [Math.cos(3 * t), Math.sin(2 * t)], [0, 2 * Math.PI], ax); },
  polar: f => { const p = f.polar({ max: 2, labels: 'radians' }); p.curve(t => 1 + Math.cos(t)); },
  angle: f => { f.line(100, 200, 300, 200); f.line(100, 200, 250, 60); f.angle([100, 200], [300, 200], [250, 60], { label: '43°' }); f.rightAngle([400, 200], [500, 200], [400, 100]); f.angle([400, 200], [500, 200], [400, 100], { label: '90°' }); },
  brace: f => { f.rect(100, 120, 300, 60); f.brace([100, 120], [400, 120], { label: 'width' }); f.brace([400, 180], [100, 180], { label: 'below', side: 'below' }); f.brace([100, 120], [100, 180], { label: 'h', side: 'left' }); },
  dimension: f => { f.rect(120, 100, 280, 80); f.dimension([120, 100], [400, 100], { label: '280 px' }); f.dimension([400, 100], [400, 180], { label: '80', side: 'right' }); f.tick([120, 100], [120, 180], 2); f.tick([120, 180], [400, 180], { count: 3 }); },
  arc: f => { f.arc(200, 150, 80, 0, Math.PI / 2, { stroke: 'blue' }); f.arc(200, 150, 60, 0, Math.PI / 2, { counterclockwise: true, 'marker-end': 'arrow' }); f.arc(450, 150, 50, 0, 2 * Math.PI); },
  cells: f => f.cells([3, 1, 4, 1, 5, 9, 2, 6], { pointers: { lo: 0, mid: 3, hi: 7, also: 3 }, ranges: [{ from: 2, to: 5, label: 'window' }], highlight: [3], label: 'a' }),
  cellsColumn: f => f.cells(['0x10', '0x14', '0x18'], { direction: 'column', pointers: { sp: 1 }, gap: 4 }),
  stack: f => f.stack(['main()', 'solve(3)', 'solve(2)'], { label: 'the call stack' }),
  queue: f => f.queue(['a', 'b', 'c'], { label: 'waiting' }),
  linkedList: f => f.linkedList([12, 99, 37], { pointers: { head: 0, cur: 1 } }),
  doublyLinked: f => f.linkedList(['a', 'b', 'c'], { doubly: true }),
  table: f => f.table([['alice', 31, 'admin'], ['bob', 27, 'editor'], ['carol', 44, 'viewer']], { head: ['name', 'age', 'role'], highlight: [{ row: 1, col: 2 }], current: 0 }),
  timeAxis: f => f.timeAxis([{ start: 1969, content: 'Unix begins' }, { start: 1972, content: 'C' }, { start: 1973, content: 'Unix in C' }, { start: 1983, end: 1991, content: 'GNU without a kernel' }, { start: 1991, content: 'Linux' }]),
  timeAxisDates: f => f.timeAxis([{ start: '2024-01-15', content: 'kickoff' }, { start: '2024-03-01', end: '2024-05-20', content: 'build' }, { start: '2024-06-10', content: 'launch' }]),
  sequence: f => f.sequence({ participants: ['Browser', 'Server', 'Database'], messages: [{ from: 'Browser', to: 'Server', text: 'GET /notes' }, { from: 'Server', to: 'Database', text: 'SELECT * FROM notes' }, { note: 'rows are read', over: 'Database' }, { from: 'Database', to: 'Server', text: 'rows', type: 'dashed' }, { from: 'Server', to: 'Server', text: 'render' }, { from: 'Server', to: 'Browser', text: '200 OK', type: 'dashed' }] }, { current: 1 }),
};
for (const [name, draw] of Object.entries(KITS)) {
  test(`${name}: draws inside its drawing, without problems, in a figure and in a view`, () => {
    const e = engine();
    const [, fr] = e.mount({ width: 640, height: 360 }, f => { draw(f); });
    noProblems(fr, name);
    assert.ok(fr.shapes.length > 0);
    inside(e, fr, name);
    // In a view of the drawing's lower right quarter: everything inside that quarter.
    const [, quarter] = e.mount({ width: 1280, height: 720 }, f => { f.view({ x: 640, y: 360, width: 640, height: 360 }, () => draw(f)); });
    noProblems(quarter, name + ' in a view');
    for (const [k, l, t, r, b] of boxes(e.Core, quarter.shapes)) assert.ok(l >= 638 && t >= 358 && r <= 1282 && b <= 722, `${name} in a view: a ${k} reaches [${[l, t, r, b].map(Math.round)}]`);
  });
}
test('text that is too wide for its box is brought down or cut, never left hanging out', () => {
  const e = engine();
  const out = {};
  const [, fr] = e.mount({ width: 640, height: 900 }, f => {
    out.cells = f.cells([long, 2], { cell: [70, 34], y: 30 });
    out.matrix = f.matrix([[long, 1]], { cell: [80, 30], y: 110 });
    out.stack = f.stack([long], { width: 90, y: 170 });
    out.queue = f.queue([long], { cell: [80, 30], y: 290 });
    out.list = f.linkedList([long], { cell: [70, 30], y: 380 });
    out.table = f.table([[long, long]], { head: [long, 'b'], width: 300, y: 440 });
    out.graph = f.graph({ nodes: [{ id: 'a', label: long, shape: 'pill', w: 110, x: 100, y: 560 }, { id: 'b', label: long, shape: 'diamond', w: 120, h: 60, x: 320, y: 560 }], edges: [] });
    out.sequence = f.sequence({ participants: [long, 'B', 'C', 'D', 'E', 'F'], messages: [{ from: 'B', to: 'C', text: long }] }, { y: 640, width: 600, x: 20 });
  });
  noProblems(fr, 'long text');
  const texts = boxes(e.Core, fr.shapes).filter(b => b[0] === 'text' && /remarkably|…/.test(b[5].spans[0].t));
  assert.ok(texts.length >= 9, `${texts.length} long texts drawn`);
  const within = (b, x, w, what) => assert.ok(b[1] >= x - 0.5 && b[3] <= x + w + 0.5, `${what}: text [${Math.round(b[1])}, ${Math.round(b[3])}] hangs out of its box [${Math.round(x)}, ${Math.round(x + w)}]`);
  const at = (y0, y1) => texts.filter(b => b[2] >= y0 && b[4] <= y1);
  within(at(20, 80)[0], out.cells.cell(0).x, 70, 'cells');
  within(at(100, 150)[0], out.matrix.cell(0, 0).x, 80, 'matrix');
  within(at(160, 280)[0], out.stack.x, out.stack.width, 'stack');
  within(at(280, 340)[0], out.queue.cell(0).x, 80, 'queue');
  within(at(370, 420)[0], out.list.node(0).x, out.list.node(0).w, 'linked list');
  for (const b of at(430, 520)) within(b, out.table.x, out.table.width, 'table');
  within(at(530, 600).find(b => b[1] < 200), out.graph.nodes.a.left, 110, 'graph pill');
  within(at(530, 600).find(b => b[1] > 200), out.graph.nodes.b.left, 120, 'graph diamond');
  for (const b of at(630, 760)) assert.ok(b[1] >= 19 && b[3] <= 621, 'sequence text inside its width');
  inside(e, fr, 'long text');
});

// ---------- what each kit gives back, and what it reads ----------
test('f.numberLine maps values both ways, thins its labels, and marks open and closed ends', () => {
  const e = engine();
  let n;
  const [, fr] = e.mount({ width: 500, height: 120 }, f => { n = f.numberLine({ min: 0, max: 100, step: 1, x: 50, width: 400, y: 60, ranges: [{ from: 20, to: 60, open: [true, false] }] }); });
  near(n.x(50), 250); near(n.fromX(250), 50); same([n.left, n.right, n.y], [50, 450, 60]);
  const labels = find(fr, 'text');
  assert.ok(labels.length < 60, `${labels.length} labels of 101 ticks: thinned so they don't touch`);
  const ends = find(fr, 'circle');
  same(ends.map(c => c.s.fill), ['card', 'blue'], 'an open end is hollow, a closed one filled');
  noProblems(fr, 'number line');
  const [, bad] = e.mount({ width: 500, height: 120 }, f => { f.numberLine({ min: 0, max: 10, stepSize: 2 }); });
  assert.ok(bad.problems.some(p => /"stepSize" isn't something f\.numberLine takes; nearest: step/.test(p)), JSON.stringify(bad.problems));
});
test('f.matrix gives each cell\'s box; f.cells its cells, with pointers under them', () => {
  const e = engine();
  let m, c;
  const [, fr] = e.mount({ width: 500, height: 300 }, f => {
    m = f.matrix([[1, 2], [3, 4], [5, 6]], { x: 100, y: 20, cell: [40, 30] });
    c = f.cells([7, 8, 9], { x: 100, y: 200, cell: [50, 40], pointers: { i: 1 } });
  });
  same([m.rows, m.columns, m.width, m.height], [3, 2, 80, 90]);
  same(m.cell(2, 1), { x: 140, y: 80, w: 40, h: 30, cx: 160, cy: 95 });
  same(c.cell(1), { x: 150, y: 200, w: 50, h: 40, cx: 175, cy: 220 });
  const arrow = find(fr, 'polygon').find(p => p.points.length === 3);
  near(arrow.points[0][0], 175, 'the pointer\'s arrow is under its cell');
  assert.ok(arrow.points[0][1] > 240);
  noProblems(fr, 'matrix and cells');
});
test('f.cells moves a keyed item to its new place (a swap animates)', () => {
  const e = engine();
  let order = [{ value: 5, key: 'five' }, { value: 2, key: 'two' }];
  const [i] = e.mount({ width: 400, height: 150 }, f => {
    f.button('Swap', () => { order = [order[1], order[0]]; });
    return () => f.cells(order, { x: 100, y: 40, cell: [50, 40], transition: { duration: 1, ease: 'linear' } });
  });
  const before = e.core.event(i, { k: 'redraw' });
  e.core.event(i, { k: 'click', control: before.controls[0].id });
  const mid = e.step(i, 500);
  const five = find(mid, 'text').find(t => t.spans[0].t === '5');
  near(five.x, 150, 'half-way from the first cell to the second');
  const end = e.step(i, 600);
  near(find(end, 'text').find(t => t.spans[0].t === '5').x, 175);
});
test('f.vector, f.area, f.contour, f.grid2d and f.polar give back what a page reads', () => {
  const e = engine();
  const out = {};
  const [, fr] = e.mount({ width: 440, height: 440 }, f => {
    const ax = f.axes({ x: [-2, 2], y: [-2, 2], box: [20, 20, 420, 420], lines: false });
    out.v = f.vector(ax, [1, 1]);
    out.area = f.area(x => x * x, ax, 0, 1);
    out.between = f.area(x => 2, ax, -1, 1, { baseline: x => 1 });
    out.contour = f.contour((x, y) => x * x + y * y, ax, [1]);
    out.grid = f.grid2d(ax, { matrix: [[2, 0], [0, 0.5]] });
    out.polar = f.polar({ cx: 220, cy: 220, r: 100, max: 2, labels: false });
  });
  noProblems(fr, 'numbers');
  same([out.v.x1, out.v.y1, out.v.x2, out.v.y2], [220, 220, 320, 120]); near(out.v.length, Math.SQRT2);
  near(out.area.value, 1 / 3, 'the area under x² from 0 to 1', 1e-3); near(out.between.value, 2, 'between two curves', 1e-9);
  same(out.contour.levels, [1]);
  // The level line x² + y² = 1 is a circle of radius 100 px about the middle.
  const ring = find(fr, 'path').find(p => (p.d.match(/L/g) || []).length > 40 && !/Z/.test(p.d));
  for (const g of e.Core.path.parse(ring.d)) near(Math.hypot(g.x - 220, g.y - 220), 100, 'on the circle', 1.5);
  same(out.grid.apply([1, 1]), [2, 0.5]); near(out.grid.det, 1); same(out.grid.point([1, 2]), [420, 120]);
  same(out.polar.point(0, 2), [320, 220]); near(out.polar.point(Math.PI / 2, 1)[1], 170); near(out.polar.angle(220, 120), Math.PI / 2); near(out.polar.radius(320, 220), 2);
  const [, need] = e.mount({ width: 100, height: 100 }, f => { f.vector([0, 0], [1, 1]); });
  assert.match(need.error, /f\.vector is drawn on axes: give it what f\.axes \(or f\.plot\) gave back/);
});
test('f.arc is the canvas\'s arc; f.angle measures the smaller angle, a right one as a square', () => {
  const e = engine();
  const out = {};
  const [, fr] = e.mount({ width: 400, height: 300 }, f => {
    f.arc(100, 100, 50, 0, Math.PI / 2);
    f.arc(100, 100, 50, 0, Math.PI / 2, { counterclockwise: true });
    out.acute = f.angle([200, 200], [300, 200], [300, 100]);
    out.reflex = f.angle([200, 200], [300, 200], [300, 100], { reflex: true });
    out.right = f.angle([50, 250], [100, 250], [50, 200]);
  });
  const [cw, ccw] = find(fr, 'path');
  assert.equal(cw.d, 'M150,100 A50,50 0 0 1 100,150', 'clockwise on the screen from the right, a quarter');
  assert.equal(ccw.d, 'M150,100 A50,50 0 1 0 100,150', 'the long way round');
  near(out.acute.degrees, 45); near(out.reflex.degrees, 315); near(out.right.degrees, 90);
  assert.equal(find(fr, 'polyline').length, 1, 'the right angle is a small square');
  noProblems(fr, 'arcs');
  const [, bad] = e.mount({ width: 100, height: 100 }, f => { f.arc(10, 10, 5); });
  assert.match(bad.error, /f\.arc is the canvas's arc/);
});
test('f.stateMachine reads XState\'s config and a plain list; f.sequence Mermaid\'s words', () => {
  const e = engine();
  const out = {};
  const [, fr] = e.mount({ width: 700, height: 300 }, f => {
    out.xstate = f.stateMachine({ initial: 'green', states: { green: { on: { TIMER: 'yellow' } }, yellow: { on: { TIMER: { target: 'red' } } }, red: { on: { TIMER: 'green', POWER_OUT: 'red' } } } }, { current: 'yellow' });
  });
  noProblems(fr, 'xstate');
  same(Object.keys(out.xstate.nodes), ['green', 'yellow', 'red']);
  assert.equal(out.xstate.edges.length, 4, 'three TIMERs and the loop');
  assert.ok(find(fr, 'text').some(t => t.spans[0].t === 'POWER_OUT'));
  const lit = find(fr, 'rect').find(r => r.s.stroke === 'blue');
  near(lit.x + lit.w / 2, out.xstate.nodes.yellow.x, 'the current state is outlined');
  const [, list] = e.mount({ width: 700, height: 300 }, f => { out.list = f.stateMachine({ states: ['q0', 'q1', { id: 'q2', accepting: true }], transitions: [{ from: 'q0', to: 'q1', label: 'a' }, { from: 'q1', to: 'q2', label: 'b' }, { from: 'q1', to: 'q2', label: 'c' }, ['q2', 'q0', 'ε']], initial: 'q0' }); });
  noProblems(list, 'plain machine');
  assert.ok(find(list, 'text').some(t => t.spans[0].t === 'b, c'), 'two transitions between the same states share an arrow');
  assert.ok(out.list.nodes.q2.r > 0, 'short names are circles');
  assert.equal(find(list, 'circle').filter(c => Math.abs(c.cx - out.list.nodes.q2.x) < 1 && Math.abs(c.cy - out.list.nodes.q2.y) < 1).length, 2, 'an accepting state has two outlines');
  const [, missing] = e.mount({ width: 700, height: 300 }, f => { f.stateMachine({ states: { a: { on: { GO: 'nowhere' } } } }); });
  assert.match(missing.error, /a transition from "a" to "nowhere" names a state that isn't there/);
  let seq;
  const [, s] = e.mount({ width: 600, height: 300 }, f => { seq = f.sequence({ participants: ['A', 'B'], messages: [{ from: 'A', to: 'B', text: 'hello' }, { from: 'B', to: 'A', text: 'hi', arrow: '-->>' }, { from: 'A', to: 'B', text: 'later' }] }, { upTo: 2 }); });
  noProblems(s, 'sequence');
  near(seq.participants.A.x, 16 + 568 / 4); near(seq.messages[0].x2, seq.participants.B.x);
  assert.ok(seq.messages[1].y > seq.messages[0].y && seq.messages[2].hidden, 'messages run down the page; those past upTo aren\'t drawn yet');
  assert.ok(find(s, 'line').some(l => l.s.dash === '6 4' && Math.abs(l.y1 - seq.messages[1].y) < 1), 'a reply is dashed');
  assert.ok(!find(s, 'text').some(t => t.spans[0].t === 'later'));
});
test('f.timeAxis reads vis-timeline\'s items, stacks labels that would collide, and reads dates', () => {
  const e = engine();
  let t;
  const [, fr] = e.mount({ width: 600, height: 240 }, f => { t = f.timeAxis([{ start: 10, content: 'first event' }, { start: 11, content: 'second event' }, { start: 12, content: 'third event' }, { start: 40, end: 60, content: 'an era' }], { min: 0, max: 100 }); });
  noProblems(fr, 'time axis');
  near(t.x(50), 300); near(t.fromX(300), 50);
  const labels = t.events.filter(ev => ev.label).map(ev => ev.label[1]);
  assert.equal(new Set(labels.map(Math.round)).size, 3, 'three labels close together sit in three rows');
  const texts = boxes(e.Core, fr.shapes).filter(b => b[0] === 'text' && /event/.test(b[5].spans[0].t));
  for (let i = 0; i < texts.length; i++) for (let j = i + 1; j < texts.length; j++) assert.ok(texts[i][3] <= texts[j][1] || texts[j][3] <= texts[i][1] || texts[i][4] <= texts[j][2] || texts[j][4] <= texts[i][2], 'labels don\'t overlap');
  const [, dated] = e.mount({ width: 600, height: 200 }, f => { t = f.timeAxis([{ start: '2020-06-01', content: 'a' }, { start: '2023-01-01', content: 'b' }]); });
  noProblems(dated, 'dates');
  assert.ok(find(dated, 'text').some(x => x.spans[0].t === '2021') && find(dated, 'text').some(x => x.spans[0].t === '2022'), 'the axis is labelled in years');
  const [, bad] = e.mount({ width: 600, height: 200 }, f => { f.timeAxis([{ content: 'when?' }]); });
  assert.match(bad.error, /every event needs a start/);
});
test('f.table, f.stack, f.queue and f.linkedList give back their cells', () => {
  const e = engine();
  const out = {};
  const [, fr] = e.mount({ width: 600, height: 500 }, f => {
    out.table = f.table({ head: ['k', 'v'], rows: [['a', 1], ['b', 22]] }, { x: 20, y: 20, width: 200 });
    out.stack = f.stack([1, 2, 3], { x: 300, y: 20, width: 80, cell: 30 });
    out.queue = f.queue([1, 2], { x: 60, y: 300, cell: [40, 30] });
    out.list = f.linkedList([1, 2, 3], { x: 300, y: 300, cell: [40, 30], gap: 30 });
  });
  noProblems(fr, 'structures');
  same([out.table.x, out.table.y, out.table.width, out.table.height], [20, 20, 200, 90]);
  const cell = out.table.cell(1, 1);
  near(cell.y, 80); near(cell.x + cell.w, 220);
  const number = find(fr, 'text').find(t => t.spans[0].t === '22');
  assert.equal(number.s.anchor, 'end', 'a column of numbers is right-aligned');
  assert.ok(out.stack.cell(2).y < out.stack.cell(0).y, 'the last value is on top');
  assert.ok(out.queue.cell(1).x > out.queue.cell(0).x, 'the front is on the left');
  near(out.list.node(1).x - out.list.node(0).x, 40 + 18 + 30);
  assert.equal(find(fr, 'text').filter(t => t.spans[0].t === '∅').length, 1, 'the last node links to nothing');
});

// ---------- f.tensor ----------
const T = [[[1, 2, 3, 4], [2, 1, 1, 1], [3, 0, 1, 1]], [[3, 1, 0, 2], [4, 4, 1, 1], [6, 2, 2, 4]]];
const rectsBy = (fr, by) => find(fr, 'rect').filter(r => r.by === by);
test('f.tensor reads NumPy\'s nested lists or a flat array with its shape, and draws square cells with one line between neighbours', () => {
  const e = engine(), out = {};
  const [, fr] = e.mount({ width: 640, height: 260 }, f => {
    out.t = f.tensor(T, { names: ['year', 'question', 'option'] });
  });
  assert.equal(fr.error, null, fr.error); same(fr.problems, []);
  same(out.t.shape, [2, 3, 4]);
  const [cw, ch] = out.t.cellSize;
  assert.equal(cw, ch, 'cells are square');
  // 24 fills with no stroke and no rounding, one hairline per shared edge, one outline a slab.
  const cells = rectsBy(fr, 'tensor').filter(r => r.s.stroke === 'none'), outlines = rectsBy(fr, 'tensor').filter(r => r.s.fill === 'none');
  assert.equal(cells.length, 24); assert.ok(cells.every(r => r.s.rx === 0 && r.w === cw && r.h === ch));
  assert.equal(outlines.length, 2); assert.ok(outlines.every(r => r.s.rx === 0));
  assert.equal(find(fr, 'line').length, 2 * (3 + 2), 'three lines between four columns and two between three rows, a slab');
  // The slabs are set obliquely: the second to the right of the first, and higher; no two overlap.
  const a = out.t.cell(0, 0, 0), b = out.t.cell(1, 0, 0);
  assert.ok(b.x >= a.x + 4 * cw && b.y < a.y, `slab 1 at (${b.x}, ${b.y}) is right of and above slab 0 at (${a.x}, ${a.y})`);
  near(out.t.cell(0, 2, 3).x, a.x + 3 * cw); near(out.t.cell(0, 2, 3).y, a.y + 2 * ch);
  // Every value is written, in its cell; each axis has its name, its length and which axis it is; the shape as NumPy prints it.
  const words = find(fr, 'text').map(t => t.spans.map(sp => sp.t).join(''));
  for (const v of T.flat(2)) assert.ok(words.includes(String(v)));
  for (const w of ['year (2)  axis 0', 'question (3)', 'axis 1', 'option (4)  axis 2', 'shape (2, 3, 4)']) assert.ok(words.includes(w), `${w} in ${JSON.stringify(words.filter(x => x.length > 2))}`);
  // Inside the drawing.
  for (const [k, l, t, r, btm] of boxes(e.Core, fr.shapes)) assert.ok(l >= -0.5 && t >= -0.5 && r <= 640.5 && btm <= 260.5, `${k} at ${[l, t, r, btm].map(Math.round)}`);
  // A flat array with its shape, 1-D and 2-D arrays, a 4-D one; what can't be drawn says what can.
  const [, more] = engine().mount({ width: 640, height: 420 }, f => {
    out.flat = f.tensor(Float32Array.from(T.flat(2)), { shape: [2, 3, 4], layout: 'flat', y: 0 });
    out.one = f.tensor([5, 6, 7], { y: 150 });
    out.two = f.tensor([[1, 2], [3, 4]], { x: 400, y: 150, highlight: [[1, null], { at: [0, 1], color: 'green' }] });
    out.four = f.tensor(Array.from({ length: 2 * 2 * 2 * 3 }, (_, i) => i), { shape: [2, 2, 2, 3], y: 260 });
  });
  assert.equal(more.error, null, more.error); same(more.problems, []);
  near(out.flat.cell(1, 0, 0).y, out.flat.cell(0, 0, 0).y, 'flat: the slabs stand level');
  same(out.one.shape, [3]); same(out.two.shape, [2, 2]); same(out.four.shape, [2, 2, 2, 3]);
  assert.equal(rectsBy(more, 'tensor').filter(r => r.s.stroke === 'green' || r.s.stroke === 'orange').length, 2, 'two highlights');
  for (const [bad, pattern] of [[() => [[1, 2], [3]], /doesn't fill the shape \(2, 2\)/], [() => 'x', /takes an array as NumPy writes one/]]) { const [, fr2] = engine().mount({}, f => { f.tensor(bad()); }); assert.match(fr2.error || '', pattern); }
  const [, five] = engine().mount({}, f => { f.tensor(Array(32).fill(0), { shape: [2, 2, 2, 2, 2] }); });
  assert.match(five.error, /f\.tensor draws arrays of 1 to 4 dimensions \(a 3-D one as slabs, a 4-D one as a row of 3-D blocks\); this one has 5, \(2, 2, 2, 2, 2\): draw a slice of it/);
});

test('f.tensor\'s reduce is NumPy\'s: axis, keepdims and the op; cells are coloured by the result they pool into and slide there', () => {
  const run = (reduce, broadcast) => { const out = {}; const [, fr] = engine().mount({ width: 640, height: 260 }, f => { out.t = f.tensor(T, { reduce, broadcast }); }); assert.equal(fr.error, null, fr.error); return [out.t, fr]; };
  // sum over (1, 2), keepdims: one total a year, shape (2, 1, 1).
  let [t, fr] = run({ axis: [1, 2], keepdims: true, progress: 0 });
  same(t.result, [[[20]], [[30]]]); same(t.resultShape, [2, 1, 1]);
  same(t.groups.map(g => [g.color, g.value, g.cells.length]), [['blue', 20, 12], ['orange', 30, 12]]);
  // At progress 0: every cell at home, tinted by its group; each group's outer edge alone in its colour.
  const fills = rectsBy(fr, 'tensor').filter(r => r.s.stroke === 'none');
  assert.equal(fills.filter(r => r.s.fill === 'blue-soft').length, 12); assert.equal(fills.filter(r => r.s.fill === 'orange-soft').length, 12);
  const edges = rectsBy(fr, 'tensor').filter(r => r.s.fill === 'none' && r.s.stroke !== 'faint');
  same(edges.map(r => r.s.stroke), ['blue', 'orange']);
  const words = fr2 => find(fr2, 'text').filter(x => (x.s.opacity ?? 1) > 0.5).map(x => x.spans.map(sp => sp.t).join(''));
  assert.ok(words(fr).some(w => /^shape \(2, 3, 4\) {2}→ {2}sum over axis \(1, 2\), keepdims {2}→ {2}\(2, 1, 1\)$/.test(w)), words(fr).join(' | '));
  // At progress 1: each group's cells are in its result's cell, which says the total; the array's outline is left in dashes.
  [t, fr] = run({ axis: [1, 2], keepdims: true, progress: 1 });
  const home = t.cell(0, 0, 0), shown = rectsBy(fr, 'tensor').filter(r => r.s.stroke === 'none' && (r.s.opacity ?? 1) > 0.5);
  assert.equal(shown.length, 2, 'two result cells show');
  near(shown[0].x, home.x); near(shown[0].y, home.y);
  same(t.resultCell(1, 0, 0), t.cell(1, 0, 0));
  assert.ok(words(fr).includes('20') && words(fr).includes('30') && !words(fr).includes('4'), words(fr).join(' | '));
  assert.equal(rectsBy(fr, 'tensor').filter(r => r.s.stroke === 'faint' && r.s.dash).length, 2, 'the ghost of each slab');
  // Half way: cells are between their home and their result.
  [t, fr] = run({ axis: [1, 2], keepdims: true, progress: 0.5 });
  const moving = rectsBy(fr, 'tensor').filter(r => r.s.stroke === 'none');
  const last = t.cell(0, 2, 3), far = moving.reduce((m, r) => (r.x < t.cell(1, 0, 0).x - 1 ? Math.max(m, r.x) : m), 0);
  near(far, (last.x + home.x) / 2, 'the farthest cell of slab 0 is half way');
  // Other axes, no keepdims, other ops, negative axes, PyTorch's words.
  same(run({ axis: [2, 0], keepdims: true }).at(0).resultShape, [1, 3, 1]);
  same(run({ axis: [2, 0], keepdims: true }).at(0).result, [[[16], [15], [19]]]);
  same(run({ axis: 2 }).at(0).result, [[10, 5, 5], [6, 10, 14]]);
  same(run({ axis: -1, op: 'max' }).at(0).result, [[4, 2, 3], [3, 4, 6]]);
  same(run({ dim: [1, 2], keepdim: true, op: 'mean' }).at(0).result, [[[20 / 12]], [[2.5]]]);
  assert.equal(run({ op: 'sum' }).at(0).result, 50, 'no axis: over them all, a scalar');
  same(run({ axis: 0, op: 'min' }).at(0).resultShape, [3, 4]);
  // Broadcast: the result stretched back over its group; every cell says its group's total.
  [t, fr] = run({ axis: [1, 2], keepdims: true, progress: 1 }, 1);
  assert.equal(rectsBy(fr, 'tensor').filter(r => r.s.stroke === 'none' && (r.s.opacity ?? 1) > 0.5).length, 24);
  assert.equal(words(fr).filter(w => w === '20').length, 12); assert.equal(words(fr).filter(w => w === '30').length, 12);
  assert.ok(words(fr).some(w => /broadcast to \(2, 3, 4\)$/.test(w)));
  // What it can't take names what it can.
  for (const [reduce, pattern] of [[{ axis: 3 }, /reduce's axis is one of 0 to 2/], [{ op: 'median' }, /reduce's op "median" isn't sum, mean, prod, max, min/]]) { const [, bad] = engine().mount({}, f => { f.tensor(T, { reduce }); }); assert.match(bad.error || '', pattern); }
  const [, odd] = engine().mount({ width: 640, height: 260 }, f => { f.tensor(T, { reduce: { axes: 1 }, axis: 2 }); });
  assert.ok(odd.problems.some(p => /"axes" isn't something f\.tensor's reduce takes; nearest: axis/.test(p)) && odd.problems.some(p => /"axis" isn't something f\.tensor takes/.test(p)), odd.problems.join(' | '));
});

test('f.tensor fits the drawing: cells shrink, then values are left out with a note; a keyed tensor\'s cells move between draws', () => {
  // 4 × 6 × 8 in 640 × 300: drawn whole, inside the drawing.
  const e = engine(), out = {};
  const [, fr] = e.mount({ width: 640, height: 300 }, f => { out.t = f.tensor(Array.from({ length: 4 * 6 * 8 }, (_, i) => i % 10), { shape: [4, 6, 8] }); });
  assert.equal(fr.error, null, fr.error);
  for (const [k, l, t, r, btm] of boxes(e.Core, fr.shapes)) assert.ok(l >= -0.5 && t >= -0.5 && r <= 640.5 && btm <= 300.5, `${k} at ${[l, t, r, btm].map(Math.round)}`);
  assert.ok(out.t.cellSize[0] >= 12 && out.t.cellSize[0] < 44);
  // Values wider than their cells: smaller first, then left out, said once; nothing overflows.
  const [, wide] = engine().mount({ width: 400, height: 200 }, f => { f.tensor(Array.from({ length: 2 * 4 * 8 }, (_, i) => 1000.25 + i), { shape: [2, 4, 8] }); });
  assert.ok(wide.problems.some(p => /the values don't fit cells \d+ wide, so they are left out/.test(p)), wide.problems.join(' | '));
  assert.ok(!find(wide, 'text').some(t => /^100\d/.test(t.spans[0].t)));
  // A 2 × 2 has cells of the natural size.
  const [, small] = engine().mount({ width: 640, height: 200 }, f => { out.s = f.tensor([[1, 2], [3, 4]]); });
  same(out.s.cellSize, [44, 44]); same(small.problems, []);
  // Keyed: the same cell is the same shape in the next draw.
  const eng = engine();
  const [i, first] = eng.mount({ width: 640, height: 260, transition: 0.3 }, f => { const pick = f.choice(['a', 'b']); return () => f.tensor(T, { reduce: { axis: pick.value === 'a' ? [1, 2] : 2, keepdims: true } }); });
  assert.equal(first.error, null, first.error);
  const second = eng.core.event(i, { k: 'choose', control: 'c0', value: 'b' });
  assert.equal(second.error, null, second.error);
  assert.ok(eng.core.animating(i), 'a change of axis is a transition');
});

test('the house rule for corners: boxes that touch are square, a box that stands alone is rounded', () => {
  const [, fr] = engine().mount({ width: 640, height: 500 }, f => {
    f.cells([1, 2, 3], { y: 10 });
    f.cells([1, 2, 3], { y: 70, gap: 6 });
    f.matrix([[1, 2], [3, 4]], { x: 60, y: 140, highlight: [{ row: 0, color: 'blue' }, { row: 1, color: 'orange' }] });
    f.matrix([[1, 2], [3, 4]], { x: 300, y: 140, highlight: [{ cell: [0, 0] }] });
    f.table([[1, 'a'], [2, 'b']], { x: 60, y: 240, width: 200, highlight: [{ row: 0 }, { row: 1, color: 'green' }] });
    f.timeAxis([{ start: 0, end: 4, content: 'a' }, { start: 4, end: 8, content: 'b' }, { start: 10, end: 12, content: 'c' }], { y: 400 });
    f.chips(400, 20, ['a', 'b'], { gap: 0 });
    f.graph({ nodes: [{ id: 'a', label: 'a' }, { id: 'b', label: 'b' }, { id: 'c', label: 'c' }], edges: [], row: { x: 380, y: 300, gap: 0 } });
  });
  assert.equal(fr.error, null, fr.error);
  const rx = by => rectsBy(fr, by).map(r => r.s.rx);
  same(rx('cells'), [0, 0, 0, 6, 6, 6]);
  same(rx('matrix'), [0, 0, 6]);
  same(rx('table'), [0, 0]);
  same(rx('timeAxis'), [0, 0, 5]);
  same(rx('chips'), [0, 0]);
  same(rx('graph'), [0, 0, 0]);
});

if (failures.length) {
  console.error(failures.map(f => 'FAIL ' + f).join('\n'));
  console.error(`${passed} passed, ${failures.length} failed`);
  process.exit(1);
}
console.log(`${passed} passed`);
