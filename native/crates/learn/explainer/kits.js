/* Notolibra explainer figure engine: layout and kits (modules of core.js).
 *
 * Layout: f.view is SVG's nested <svg> (x, y, width, height, viewBox,
 * preserveAspectRatio), f.grid small multiples of views.
 *
 * Kits: components drawn on the shapes, each giving back the geometry it
 * drew so a page can draw on top, taking the palette's colours, and passing
 * `key` and `transition` to its parts so they move between draws. Each reads
 * its data as a library agents know writes it:
 *   f.graph         node and edge lists as vis-network and d3 ({ from, to }, { source, target }, [from, to, style]);
 *                   laid out after dagre (`layout: 'layered'`: rankdir as `direction`, nodesep, ranksep), d3's tidy
 *                   tree, d3-force (run to rest), or on a circle or a grid
 *   f.tree          d3-hierarchy's nested shape ({ name, children })
 *   f.stateMachine  XState's machine config ({ initial, states: { idle: { on: { GO: 'busy' } } } })
 *   f.sequence      Mermaid's sequenceDiagram words (participants, messages, notes)
 *   f.timeAxis      vis-timeline's items ({ start, end, content })
 *   f.arc           the canvas's arc(x, y, radius, startAngle, endAngle, counterclockwise)
 *   f.numberLine    an HTML range input's min, max and step
 *   f.table         an HTML table's head and rows
 * docs/learn-explainer-format.md, Layout and Components in the drawing.
 */
(function (global) {
  'use strict';
  const Core = global.ExplainerCore;
  const TAU = Math.PI * 2;
  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  const r1 = v => Math.round(v * 10) / 10;
  const r2 = v => Math.round(v * 100) / 100;

  // ====================== layout: views ======================
  Core.extend((f, kit) => {
    const VIEW_KEYS = ['x', 'y', 'width', 'height', 'viewBox', 'clip', 'preserveAspectRatio', 'key', 'transition'];
    const said = (o, keys, what) => { for (const k of Object.keys(o)) if (!keys.includes(k)) kit.problem(`"${k}" isn't something ${what} takes${near(k, keys)} (it takes ${keys.join(', ')})`); };
    const near = (k, keys) => { const n = Core.nearest(k, keys); return n.length ? `; nearest: ${n.join(', ')}` : ''; };
    // SVG's nested <svg>: a viewport at (x, y) of width × height, drawn in its viewBox's coordinates.
    // Inside, f.width and f.height are the viewBox's, and handlers get the pointer in its coordinates.
    f.view = (o, inside) => {
      if (typeof o === 'function') { inside = o; o = {}; }
      o = o || {};
      if (typeof inside !== 'function') throw new Error('f.view takes a box and what to draw inside: f.view({ x, y, width, height, viewBox: [0, 0, 100, 100] }, () => { … })');
      said(o, VIEW_KEYS, 'f.view');
      const x = +o.x || 0, y = +o.y || 0, width = o.width == null ? f.width - x : +o.width, height = o.height == null ? f.height - y : +o.height;
      const vb = o.viewBox == null ? [0, 0, width, height] : typeof o.viewBox === 'string' ? o.viewBox.trim().split(/[\s,]+/).map(Number) : o.viewBox;
      if (!Array.isArray(vb) || vb.length !== 4 || !vb.every(v => typeof v === 'number' && v === v) || !(vb[2] > 0) || !(vb[3] > 0) || !(width > 0) || !(height > 0)) throw new Error('f.view needs a width and height above 0, and a viewBox of four numbers [x, y, width, height]');
      // preserveAspectRatio, as SVG reads it: 'none' stretches; else the viewBox keeps its shape, fitted (meet) or filling (slice), aligned.
      const par = String(o.preserveAspectRatio == null ? 'xMidYMid meet' : o.preserveAspectRatio).trim().split(/\s+/);
      let kx = width / vb[2], ky = height / vb[3], tx = x, ty = y;
      if (par[0] !== 'none') {
        const m = /^x(Min|Mid|Max)Y(Min|Mid|Max)$/.exec(par[0]);
        if (!m || (par[1] && par[1] !== 'meet' && par[1] !== 'slice')) kit.problem(`preserveAspectRatio "${o.preserveAspectRatio}" isn't one SVG has ('none', or xMinYMin … xMaxYMax with meet or slice)`);
        const k = par[1] === 'slice' ? Math.max(kx, ky) : Math.min(kx, ky), at = { Min: 0, Mid: 0.5, Max: 1 };
        tx += (width - vb[2] * k) * at[m ? m[1] : 'Mid']; ty += (height - vb[3] * k) * at[m ? m[2] : 'Mid'];
        kx = ky = k;
      }
      const matrix = [kx, 0, 0, ky, tx - vb[0] * kx, ty - vb[1] * ky];
      const fromDrawing = (px, py) => [(px - matrix[4]) / kx, (py - matrix[5]) / ky], toDrawing = (vx, vy) => [vx * kx + matrix[4], vy * ky + matrix[5]];
      const group = { matrix };
      if (o.clip) group.clip = { rect: [vb[0], vb[1], vb[2], vb[3]] };
      if (o.key != null) { group.key = o.key; group.transition = o.transition; }
      let result;
      f.group(group, () => { result = kit.within({ width: vb[2], height: vb[3], map: fromDrawing }, inside); });
      return { x, y, width, height, viewBox: vb.slice(), matrix, scale: [kx, ky], toDrawing, fromDrawing, result };
    };

    const GRID_KEYS = ['rows', 'columns', 'count', 'gap', 'x', 'y', 'width', 'height', 'titles', 'viewBox', 'clip', 'preserveAspectRatio'];
    // Small multiples: rows × columns cells, each a view; the callback draws one. Gives the cells' boxes.
    f.grid = (o, cell) => {
      if (Array.isArray(o)) throw new Error('f.grid is small multiples (a view per cell): a grid of numbers is f.matrix(rows), f.tensor(data) or f.cells(values) (visual_format topic "kits")');
      o = o || {};
      if (typeof cell !== 'function') throw new Error('f.grid takes its rows and columns and what to draw in a cell: f.grid({ rows: 2, columns: 3 }, (cell, i, row, column) => { … })');
      said(o, GRID_KEYS, 'f.grid');
      let columns = Math.max(1, Math.round(+o.columns || 0)), rows = Math.max(1, Math.round(+o.rows || 0));
      const titles = o.titles || null;
      // How many cells: `count`, else as many as there are titles when rows or columns is left out (the other is worked out).
      const count = o.count != null ? Math.max(0, Math.round(+o.count)) : (o.columns == null || o.rows == null) && titles ? titles.length : null;
      if (count != null) { if (o.columns == null) columns = o.rows == null ? Math.ceil(Math.sqrt(count)) : Math.ceil(count / rows); if (o.rows == null) rows = Math.max(1, Math.ceil(count / columns)); }
      const total = count == null ? rows * columns : Math.min(count, rows * columns);
      const [gx, gy] = Array.isArray(o.gap) ? [+o.gap[0], +(o.gap[1] ?? o.gap[0])] : [o.gap == null ? 16 : +o.gap, o.gap == null ? 16 : +o.gap];
      const x = +o.x || 0, y = +o.y || 0, width = o.width == null ? f.width - x : +o.width, height = o.height == null ? f.height - y : +o.height;
      const cw = (width - gx * (columns - 1)) / columns, ch = (height - gy * (rows - 1)) / rows, head = titles ? 22 : 0;
      if (!(cw > 0) || !(ch - head > 0)) throw new Error(`f.grid: ${rows} × ${columns} cells with a gap of ${gx} don't fit ${Math.round(width)} × ${Math.round(height)}`);
      const boxes = [];
      for (let i = 0; i < total; i++) {
        const row = Math.floor(i / columns), column = i % columns, bx = x + column * (cw + gx), by = y + row * (ch + gy);
        if (titles && titles[i] != null) f.text(bx + cw / 2, by + 13, String(titles[i]), { 'text-anchor': 'middle', 'font-size': 12, 'font-weight': 600, fill: 'muted', 'font-family': 'sans' });
        const box = { x: bx, y: by + head, width: cw, height: ch - head, row, column, index: i };
        const view = { x: box.x, y: box.y, width: box.width, height: box.height };
        if (o.viewBox) { view.viewBox = o.viewBox; view.preserveAspectRatio = o.preserveAspectRatio; }
        if (o.clip) view.clip = true;
        const drawn = f.view(view, () => cell(Object.assign({}, box, o.viewBox ? { width: o.viewBox[2], height: o.viewBox[3] } : null), i, row, column));
        boxes.push(Object.assign(box, { toDrawing: drawn.toDrawing, fromDrawing: drawn.fromDrawing, result: drawn.result }));
      }
      return boxes;
    };
  }, { topic: 'layout' });

  // ====================== graph layouts (pure: sizes in, places out) ======================

  // ---------- layered, after dagre's method: ranks, crossing reduction, coordinates, routes ----------
  // nodes: [{ w, h, group }], edges: [[a, b]] (indices). Gives { pos: [[x, y]], routes: Map edge index -> [[x, y], …] (the bends between its ends) }.
  function layered(nodes, edges, o) {
    const n = nodes.length, horizontal = o.direction === 'LR' || o.direction === 'RL', flip = o.direction === 'RL' || o.direction === 'BT';
    const nodesep = o.nodesep == null ? 24 : +o.nodesep, ranksep = o.ranksep == null ? 48 : +o.ranksep, edgesep = Math.max(8, nodesep / 2);
    // 1. Cycles: a depth-first walk turns round each edge that points back at the path it is on.
    const E = [];
    edges.forEach(([a, b], k) => { if (a !== b && a != null && b != null) E.push({ a, b, k, rev: false }); });
    const outs = Array.from({ length: n }, () => []);
    for (const e of E) outs[e.a].push(e);
    const mark = new Uint8Array(n);
    for (let s = 0; s < n; s++) {
      if (mark[s]) continue;
      const stack = [[s, 0]];
      mark[s] = 1;
      while (stack.length) {
        const top = stack[stack.length - 1], v = top[0];
        if (top[1] < outs[v].length) {
          const e = outs[v][top[1]++];
          if (mark[e.b] === 1) e.rev = true;
          else if (!mark[e.b]) { mark[e.b] = 1; stack.push([e.b, 0]); }
        } else { mark[v] = 2; stack.pop(); }
      }
    }
    for (const e of E) if (e.rev) { const t = e.a; e.a = e.b; e.b = t; }
    // 2. Ranks: the longest path from the sources; then each source sits beside its nearest follower.
    const ins = Array.from({ length: n }, () => []), down = Array.from({ length: n }, () => []);
    for (const e of E) { ins[e.b].push(e.a); down[e.a].push(e.b); }
    const rank = new Int32Array(n), deg = ins.map(l => l.length), queue = [];
    for (let v = 0; v < n; v++) if (!deg[v]) queue.push(v);
    for (let q = 0; q < queue.length; q++) { const v = queue[q]; for (const w of down[v]) { rank[w] = Math.max(rank[w], rank[v] + 1); if (--deg[w] === 0) queue.push(w); } }
    for (let q = queue.length - 1; q >= 0; q--) { const v = queue[q]; if (!ins[v].length && down[v].length) rank[v] = Math.min(...down[v].map(w => rank[w])) - 1; }
    let lowest = Infinity;
    for (let v = 0; v < n; v++) lowest = Math.min(lowest, rank[v]);
    for (let v = 0; v < n; v++) rank[v] -= lowest;
    // 3. Layers, with a dummy in each rank an edge passes through.
    const ext = [], thick = [], group = [], rk = [], up = [], dn = [];   // per vertex (nodes, then dummies)
    const add = (r, e, t, g) => { ext.push(e); thick.push(t); group.push(g); rk.push(r); up.push([]); dn.push([]); return ext.length - 1; };
    for (let v = 0; v < n; v++) add(rank[v], horizontal ? nodes[v].h : nodes[v].w, horizontal ? nodes[v].w : nodes[v].h, nodes[v].group == null ? null : nodes[v].group);
    const chains = new Map();
    for (const e of E) {
      let prev = e.a;
      const chain = [];
      for (let r = rank[e.a] + 1; r < rank[e.b]; r++) { const d = add(r, 0, 0, null); dn[prev].push(d); up[d].push(prev); chain.push(d); prev = d; }
      dn[prev].push(e.b); up[e.b].push(prev);
      chains.set(e.k, chain);
    }
    const V = ext.length, ranks = Math.max(0, ...rk) + 1, layers = Array.from({ length: ranks }, () => []);
    // The first order: a depth-first walk from the top, so a node's followers start out together.
    const seen = new Uint8Array(V);
    const visit = v => { if (seen[v]) return; seen[v] = 1; layers[rk[v]].push(v); for (const w of dn[v]) visit(w); };
    const starts = Array.from({ length: V }, (_, v) => v).sort((a, b) => rk[a] - rk[b] || a - b);
    for (const v of starts) visit(v);
    const at = new Float64Array(V);
    const place = () => { for (const layer of layers) layer.forEach((v, i) => { at[v] = i; }); };
    place();
    // 4. Crossings: sweeps down and up, each rank ordered by the mean place of its neighbours in the rank before; the best order is kept.
    const crossings = () => {
      let total = 0;
      for (let r = 0; r + 1 < ranks; r++) {
        const pairs = [];
        for (const v of layers[r]) for (const w of dn[v]) pairs.push([at[v], at[w]]);
        pairs.sort((p, q) => p[0] - q[0] || p[1] - q[1]);
        // Inversions among the lower ends, counted with a tree of partial sums.
        const size = layers[r + 1].length, tree = new Int32Array(size + 1);
        for (let i = pairs.length - 1; i >= 0; i--) {
          for (let j = pairs[i][1]; j > 0; j -= j & -j) total += tree[j];
          for (let j = pairs[i][1] + 1; j <= size; j += j & -j) tree[j]++;
        }
      }
      return total;
    };
    const grouped = group.some(g => g != null);
    const order = (r, side) => {
      const layer = layers[r], bary = new Map();
      for (const v of layer) { const near = side[v]; bary.set(v, near.length ? near.reduce((s, w) => s + at[w], 0) / near.length : at[v]); }
      // A group's members stay side by side: they are ordered as one, by their mean.
      if (grouped) {
        const sums = new Map();
        for (const v of layer) if (group[v] != null) { const s = sums.get(group[v]) || [0, 0]; s[0] += bary.get(v); s[1]++; sums.set(group[v], s); }
        const lead = v => group[v] == null ? bary.get(v) : sums.get(group[v])[0] / sums.get(group[v])[1];
        layer.sort((a, b) => lead(a) - lead(b) || (group[a] === group[b] ? bary.get(a) - bary.get(b) || at[a] - at[b] : String(group[a]) < String(group[b]) ? -1 : 1));
      } else layer.sort((a, b) => bary.get(a) - bary.get(b) || at[a] - at[b]);
      layer.forEach((v, i) => { at[v] = i; });
    };
    let best = crossings(), kept = layers.map(l => l.slice()), stale = 0;
    for (let sweep = 0; sweep < 24 && best > 0 && stale < 4; sweep++) {
      if (sweep % 2 === 0) for (let r = 1; r < ranks; r++) order(r, up); else for (let r = ranks - 2; r >= 0; r--) order(r, dn);
      const c = crossings();
      if (c < best) { best = c; kept = layers.map(l => l.slice()); stale = 0; } else stale++;
    }
    kept.forEach((l, r) => { layers[r] = l; });
    place();
    // 5. Places along each rank: every node as near the mean of its neighbours as its rank's order and gaps allow
    //    (the closest such places, by pooling neighbours that would overlap).
    const x = new Float64Array(V);
    const gap = (a, b) => (ext[a] + ext[b]) / 2 + (a >= n && b >= n ? edgesep : a >= n || b >= n ? Math.max(edgesep, nodesep / 2) : nodesep);
    for (const layer of layers) layer.forEach((v, i) => { x[v] = i ? x[layer[i - 1]] + gap(layer[i - 1], v) : 0; });
    const settle = (layer, wish) => {
      const m = layer.length, offset = new Float64Array(m), blocks = [];
      for (let i = 1; i < m; i++) offset[i] = offset[i - 1] + gap(layer[i - 1], layer[i]);
      for (let i = 0; i < m; i++) {
        const v = layer[i], weight = v >= n ? 2 : 1;
        let block = { sum: (wish(v) - offset[i]) * weight, weight, from: i, to: i };
        while (blocks.length && blocks[blocks.length - 1].sum / blocks[blocks.length - 1].weight > block.sum / block.weight) { const b = blocks.pop(); block = { sum: b.sum + block.sum, weight: b.weight + block.weight, from: b.from, to: i }; }
        blocks.push(block);
      }
      for (const b of blocks) for (let i = b.from; i <= b.to; i++) x[layer[i]] = b.sum / b.weight + offset[i];
    };
    const mean = (v, lists) => { let s = 0, c = 0; for (const list of lists) for (const w of list[v]) { s += x[w]; c++; } return c ? s / c : x[v]; };
    for (let pass = 0; pass < 12; pass++) {
      const both = pass >= 8;
      if (pass % 2 === 0) for (let r = both ? 0 : 1; r < ranks; r++) settle(layers[r], v => mean(v, both ? [up, dn] : [up]));
      else for (let r = ranks - (both ? 1 : 2); r >= 0; r--) settle(layers[r], v => mean(v, both ? [up, dn] : [dn]));
    }
    // 6. Ranks apart by their thickest node and ranksep.
    const depth = new Float64Array(ranks), widest = new Float64Array(ranks);
    for (let v = 0; v < n; v++) widest[rk[v]] = Math.max(widest[rk[v]], thick[v]);
    for (let r = 1; r < ranks; r++) depth[r] = depth[r - 1] + widest[r - 1] / 2 + ranksep + widest[r] / 2;
    const point = v => { const d = flip ? -depth[rk[v]] : depth[rk[v]]; return horizontal ? [d, x[v]] : [x[v], d]; };
    const pos = [], routes = new Map();
    for (let v = 0; v < n; v++) pos.push(point(v));
    for (const e of E) { const bends = chains.get(e.k).map(point); routes.set(e.k, e.rev ? bends.reverse() : bends); }
    return { pos, routes, rank: Array.from(rank), crossings: best };
  }

  // ---------- the tidy tree (Reingold and Tilford's, in Buchheim, Jünger and Leipert's linear form, as d3.tree) ----------
  // root: { children: [...] } nodes; gives each `.tx` (its place across the tree) and `.depth`, with `gap(a, b)` between neighbours.
  // Children left to right, each subtree pushed clear of those before it as it is placed.
  function tidyTree(root, gap) {
    const wrap = (node, parent, number, depth) => {
      const w = { node, parent, number, depth, children: [], prelim: 0, mod: 0, shift: 0, change: 0, thread: null, ancestor: null };
      w.ancestor = w;
      w.children = node.children.map((c, i) => wrap(c, w, i, depth + 1));
      return w;
    };
    const top = wrap(root, null, 0, 0);
    const left = v => v.children.length ? v.children[0] : v.thread, right = v => v.children.length ? v.children[v.children.length - 1] : v.thread;
    const move = (wm, wp, shift) => { const span = wp.number - wm.number; wp.change -= shift / span; wp.shift += shift; wm.change += shift / span; wp.prelim += shift; wp.mod += shift; };
    const shifts = v => { let shift = 0, change = 0; for (let i = v.children.length - 1; i >= 0; i--) { const w = v.children[i]; w.prelim += shift; w.mod += shift; change += w.change; shift += w.shift + change; } };
    const ancestor = (vim, v, fallback) => vim.ancestor.parent === v.parent ? vim.ancestor : fallback;
    function apportion(v, fallback) {
      const w = v.number ? v.parent.children[v.number - 1] : null;
      if (!w) return fallback;
      let vip = v, vop = v, vim = w, vom = vip.parent.children[0];
      let sip = vip.mod, sop = vop.mod, sim = vim.mod, som = vom.mod;
      while (right(vim) && left(vip)) {
        vim = right(vim); vip = left(vip); vom = left(vom); vop = right(vop);
        vop.ancestor = v;
        const shift = vim.prelim + sim - vip.prelim - sip + gap(vim.node, vip.node);
        if (shift > 0) { move(ancestor(vim, v, fallback), v, shift); sip += shift; sop += shift; }
        sim += vim.mod; sip += vip.mod; som += vom.mod; sop += vop.mod;
      }
      if (right(vim) && !right(vop)) { vop.thread = right(vim); vop.mod += sim - sop; }
      if (left(vip) && !left(vom)) { vom.thread = left(vip); vom.mod += sip - som; fallback = v; }
      return fallback;
    }
    // The first walk, children before their parent and left before right, kept off the call stack (a list is a deep tree).
    const walk = [[top, 0, null]];
    while (walk.length) {
      const frame = walk[walk.length - 1], v = frame[0];
      if (frame[1] === 0 && v.children.length) frame[2] = v.children[0];
      if (frame[1] < v.children.length) { walk.push([v.children[frame[1]++], 0, null]); continue; }
      walk.pop();
      const sibling = v.number ? v.parent.children[v.number - 1] : null;
      if (v.children.length) {
        shifts(v);
        const mid = (v.children[0].prelim + v.children[v.children.length - 1].prelim) / 2;
        if (sibling) { v.prelim = sibling.prelim + gap(sibling.node, v.node); v.mod = v.prelim - mid; } else v.prelim = mid;
      } else if (sibling) v.prelim = sibling.prelim + gap(sibling.node, v.node);
      // Its parent's walk: this child's subtree is pushed clear of the ones to its left.
      const above = walk[walk.length - 1];
      if (above) above[2] = apportion(v, above[2]);
    }
    const order = [top];
    top.sum = 0;
    for (let i = 0; i < order.length; i++) { const v = order[i]; v.node.tx = v.prelim + v.sum; v.node.depth = v.depth; for (const c of v.children) { c.sum = v.sum + v.mod; order.push(c); } }
    return root;
  }

  // A forest from a graph: each node under the first node that points at it, breadth first; edges left over join no tree.
  function forest(n, edges) {
    const kids = Array.from({ length: n }, () => []), parent = new Int32Array(n).fill(-1), indeg = new Int32Array(n), outs = Array.from({ length: n }, () => []);
    for (const [a, b] of edges) if (a !== b && a != null && b != null) { outs[a].push(b); indeg[b]++; }
    const seen = new Uint8Array(n), roots = [];
    const grow = root => { seen[root] = 1; roots.push(root); const q = [root]; for (let i = 0; i < q.length; i++) for (const w of outs[q[i]]) if (!seen[w]) { seen[w] = 1; parent[w] = q[i]; kids[q[i]].push(w); q.push(w); } };
    for (let v = 0; v < n; v++) if (!indeg[v] && !seen[v]) grow(v);
    for (let v = 0; v < n; v++) if (!seen[v]) grow(v);
    return { kids, roots, parent };
  }
  function treeLayout(nodes, edges, o) {
    const n = nodes.length, { kids, roots } = forest(n, edges);
    const horizontal = o.direction === 'LR' || o.direction === 'RL', flip = o.direction === 'RL' || o.direction === 'BT';
    const nodesep = o.nodesep == null ? 20 : +o.nodesep, ranksep = o.ranksep == null ? 44 : +o.ranksep;
    const make = v => ({ v, size: v < 0 ? 0 : horizontal ? nodes[v].h : nodes[v].w, children: (v < 0 ? roots : kids[v]).map(make) });
    // Several roots hang from one that isn't drawn.
    const root = roots.length === 1 ? make(roots[0]) : make(-1);
    tidyTree(root, (a, b) => (a.size + b.size) / 2 + nodesep);
    const all = [], depths = [];
    (function flat(t) { all.push(t); for (const c of t.children) flat(c); })(root);
    const shift = roots.length === 1 ? 0 : 1;
    for (const t of all) if (t.v >= 0) depths[t.depth - shift] = Math.max(depths[t.depth - shift] || 0, horizontal ? nodes[t.v].w : nodes[t.v].h);
    const level = [0];
    for (let d = 1; d < depths.length; d++) level[d] = level[d - 1] + depths[d - 1] / 2 + ranksep + depths[d] / 2;
    const pos = new Array(n);
    for (const t of all) if (t.v >= 0) { const d = (flip ? -1 : 1) * level[t.depth - shift]; pos[t.v] = horizontal ? [d, t.tx] : [t.tx, d]; }
    return { pos, routes: new Map(), depth: all.filter(t => t.v >= 0).reduce((m, t) => { m[t.v] = t.depth - shift; return m; }, []) };
  }
  // The tidy tree turned round its root: across the tree becomes the angle, depth the radius.
  function radialLayout(nodes, edges, o) {
    const n = nodes.length, { kids, roots } = forest(n, edges);
    const make = v => ({ v, size: v < 0 ? 0 : Math.max(nodes[v].w, nodes[v].h), children: (v < 0 ? roots : kids[v]).map(make) });
    const root = roots.length === 1 ? make(roots[0]) : make(-1);
    tidyTree(root, (a, b) => (a.size + b.size) / 2 + (o.nodesep == null ? 14 : +o.nodesep));
    const all = [];
    (function flat(t) { all.push(t); for (const c of t.children) flat(c); })(root);
    const shift = roots.length === 1 ? 0 : 1;
    let lo = Infinity, hi = -Infinity, deepest = 0;
    for (const t of all) { lo = Math.min(lo, t.tx - t.size / 2); hi = Math.max(hi, t.tx + t.size / 2); deepest = Math.max(deepest, t.depth - shift); }
    const span = Math.max(1, hi - lo + (o.nodesep == null ? 14 : +o.nodesep)), ranksep = o.ranksep == null ? 56 : +o.ranksep;
    // Each ring is wide enough that its nodes, spread over their share of the turn, don't touch.
    const ring = [0];
    for (let d = 1; d <= deepest; d++) ring[d] = Math.max(ring[d - 1] + ranksep + Math.max(...all.filter(t => t.depth - shift === d || t.depth - shift === d - 1).map(t => t.size), 0) / 2, span / TAU);
    const pos = new Array(n);
    for (const t of all) if (t.v >= 0) { const d = t.depth - shift, a = (t.tx - lo) / span * TAU - Math.PI / 2; pos[t.v] = d === 0 && roots.length === 1 ? [0, 0] : [ring[Math.max(d, roots.length === 1 ? 0 : 1)] * Math.cos(a), ring[Math.max(d, roots.length === 1 ? 0 : 1)] * Math.sin(a)]; }
    return { pos, routes: new Map() };
  }

  // ---------- force, after d3-force: links as springs, charges pushing apart, run until it rests; no randomness ----------
  function forceLayout(nodes, edges, o) {
    const n = nodes.length, px = new Float64Array(n), py = new Float64Array(n), vx = new Float64Array(n), vy = new Float64Array(n);
    // d3-force's starting spiral.
    for (let i = 0; i < n; i++) { const r = 10 * Math.sqrt(0.5 + i), a = i * Math.PI * (3 - Math.sqrt(5)); px[i] = r * Math.cos(a); py[i] = r * Math.sin(a); }
    const links = edges.filter(([a, b]) => a !== b && a != null && b != null), degree = new Int32Array(n);
    for (const [a, b] of links) { degree[a]++; degree[b]++; }
    const radius = nodes.map(d => Math.hypot(d.w, d.h) / 2), length = o.ranksep == null ? 40 : +o.ranksep, strength = -(o.charge == null ? 420 : Math.abs(+o.charge));
    const decay = 1 - Math.pow(0.001, 1 / 300);
    for (let alpha = 1; alpha > 0.001; alpha += -alpha * decay) {
      for (const [a, b] of links) {
        let dx = px[b] + vx[b] - px[a] - vx[a] || 1e-6, dy = py[b] + vy[b] - py[a] - vy[a] || 1e-6;
        const l = Math.hypot(dx, dy), want = radius[a] + radius[b] + length, k = (l - want) / l * alpha / Math.min(degree[a], degree[b]), bias = degree[a] / (degree[a] + degree[b]);
        dx *= k; dy *= k;
        vx[b] -= dx * bias; vy[b] -= dy * bias; vx[a] += dx * (1 - bias); vy[a] += dy * (1 - bias);
      }
      for (let i = 0; i < n; i++) for (let j = i + 1; j < n; j++) {
        let dx = px[j] - px[i], dy = py[j] - py[i], l2 = dx * dx + dy * dy;
        if (l2 < 1) { dx = (i % 2 ? 1 : -1) * 0.5 + (j - i) * 0.01; dy = 0.5; l2 = dx * dx + dy * dy; }
        const w = strength * alpha / l2;
        vx[i] += dx * w; vy[i] += dy * w; vx[j] -= dx * w; vy[j] -= dy * w;
      }
      for (let i = 0; i < n; i++) { vx[i] -= px[i] * 0.06 * alpha; vy[i] -= py[i] * 0.06 * alpha; vx[i] *= 0.6; vy[i] *= 0.6; px[i] += vx[i]; py[i] += vy[i]; }
    }
    const pos = [];
    for (let i = 0; i < n; i++) pos.push([px[i], py[i]]);
    apart(pos, nodes, o.nodesep == null ? 16 : +o.nodesep);
    return { pos, routes: new Map() };
  }
  // Boxes that overlap are pushed apart along the axis they overlap least on, until none do.
  function apart(pos, nodes, gap) {
    const n = pos.length;
    for (let round = 0; round < 60; round++) {
      let moved = false;
      for (let i = 0; i < n; i++) for (let j = i + 1; j < n; j++) {
        const dx = pos[j][0] - pos[i][0], dy = pos[j][1] - pos[i][1];
        const ox = (nodes[i].w + nodes[j].w) / 2 + gap - Math.abs(dx), oy = (nodes[i].h + nodes[j].h) / 2 + gap - Math.abs(dy);
        if (ox <= 0 || oy <= 0) continue;
        moved = true;
        if (ox < oy) { const s = (dx < 0 ? -1 : 1) * ox / 2; pos[i][0] -= s; pos[j][0] += s; } else { const s = (dy < 0 ? -1 : 1) * oy / 2; pos[i][1] -= s; pos[j][1] += s; }
      }
      if (!moved) break;
    }
  }
  function circleLayout(nodes, edges, o, box) {
    const n = nodes.length, pos = [];
    const around = nodes.reduce((s, d) => s + Math.max(d.w, d.h) + (o.nodesep == null ? 20 : +o.nodesep), 0);
    // As large as the box lets it be, and no smaller than its nodes side by side need.
    const big = Math.max(...nodes.map(d => Math.max(d.w, d.h)), 0);
    const rx = Math.max(around / TAU, Math.min((box[2] - box[0]) / 2 - big / 2, 260)), ry = Math.max(around / TAU, Math.min((box[3] - box[1]) / 2 - big / 2, 260));
    for (let i = 0; i < n; i++) { const a = i / Math.max(1, n) * TAU - Math.PI / 2; pos.push(n === 1 ? [0, 0] : [rx * Math.cos(a), ry * Math.sin(a)]); }
    return { pos, routes: new Map() };
  }
  function gridLayout(nodes, edges, o) {
    const n = nodes.length, columns = Math.max(1, Math.round(+o.columns) || Math.ceil(Math.sqrt(n)));
    const cw = Math.max(...nodes.map(d => d.w), 0) + (o.nodesep == null ? 28 : +o.nodesep), ch = Math.max(...nodes.map(d => d.h), 0) + (o.ranksep == null ? 36 : +o.ranksep);
    return { pos: nodes.map((d, i) => [(i % columns) * cw, Math.floor(i / columns) * ch]), routes: new Map() };
  }
  const LAYOUTS = { layered, tree: treeLayout, radial: radialLayout, force: forceLayout, circle: circleLayout, grid: gridLayout };
  const DIRECTIONS = ['LR', 'RL', 'TB', 'BT'];

  // Places brought into a box: centred, and drawn together about the centre when they don't fit (the nodes keep their size).
  function fitInto(placed, nodes, box, pads, uniform) {
    const { pos, routes } = placed;
    let l = Infinity, t = Infinity, r = -Infinity, b = -Infinity;
    pos.forEach((p, i) => { l = Math.min(l, p[0] - nodes[i].w / 2 - pads[i][0]); r = Math.max(r, p[0] + nodes[i].w / 2 + pads[i][2]); t = Math.min(t, p[1] - nodes[i].h / 2 - pads[i][1]); b = Math.max(b, p[1] + nodes[i].h / 2 + pads[i][3]); });
    if (!pos.length) return 1;
    for (const bends of routes.values()) for (const p of bends) { l = Math.min(l, p[0]); r = Math.max(r, p[0]); t = Math.min(t, p[1]); b = Math.max(b, p[1]); }
    const bw = box[2] - box[0], bh = box[3] - box[1];
    // Only the gaps shrink: the sizes at the edges are taken off first.
    const edgeW = Math.max(...nodes.map((d, i) => d.w + pads[i][0] + pads[i][2]), 0), edgeH = Math.max(...nodes.map((d, i) => d.h + pads[i][1] + pads[i][3]), 0);
    let kx = r - l > bw ? Math.max(0.05, (bw - edgeW) / Math.max(1, r - l - edgeW)) : 1, ky = b - t > bh ? Math.max(0.05, (bh - edgeH) / Math.max(1, b - t - edgeH)) : 1;
    // A ring, a wheel or a web keeps its shape: both ways by the smaller.
    if (uniform) kx = ky = Math.min(kx, ky);
    const cx = (l + r) / 2, cy = (t + b) / 2, ox = (box[0] + box[2]) / 2, oy = (box[1] + box[3]) / 2;
    const move = p => { p[0] = ox + (p[0] - cx) * kx; p[1] = oy + (p[1] - cy) * ky; };
    pos.forEach(move);
    for (const bends of routes.values()) bends.forEach(move);
    // Squeezed, the outermost nodes may still reach past the box: brought back in.
    let l2 = Infinity, t2 = Infinity, r2 = -Infinity, b2 = -Infinity;
    pos.forEach((p, i) => { l2 = Math.min(l2, p[0] - nodes[i].w / 2 - pads[i][0]); r2 = Math.max(r2, p[0] + nodes[i].w / 2 + pads[i][2]); t2 = Math.min(t2, p[1] - nodes[i].h / 2 - pads[i][1]); b2 = Math.max(b2, p[1] + nodes[i].h / 2 + pads[i][3]); });
    const dx = r2 - l2 > bw ? ox - (l2 + r2) / 2 : l2 < box[0] ? box[0] - l2 : r2 > box[2] ? box[2] - r2 : 0, dy = b2 - t2 > bh ? oy - (t2 + b2) / 2 : t2 < box[1] ? box[1] - t2 : b2 > box[3] ? box[3] - b2 : 0;
    if (dx || dy) { const slide = p => { p[0] += dx; p[1] += dy; }; pos.forEach(slide); for (const bends of routes.values()) bends.forEach(slide); }
    return Math.min(kx, ky);
  }

  // ====================== kits ======================
  Core.extend((f, kit) => {
    const before = new Set(Object.keys(f));
    const near = (k, keys) => { const n = Core.nearest(k, keys); return n.length ? `; nearest: ${n.join(', ')}` : ''; };
    // An option a kit doesn't take is said, with the nearest it does.
    const said = (o, keys, what) => { for (const k of Object.keys(o)) if (!keys.includes(k)) kit.problem(`"${k}" isn't something ${what} takes${near(k, keys)} (it takes ${keys.join(', ')})`); };
    const width = (content, style) => kit.measure(content, style).width;
    // Text that fits a width: its size brought down (to `least`), then cut short with an ellipsis.
    function fit(content, room, style, least) {
      const s = Object.assign({ 'font-size': 14 }, style);
      let w = width(content, s);
      if (w <= room || !(room > 0)) return { content, size: s['font-size'], width: w };
      const size = Math.max(least || 9, Math.floor(s['font-size'] * room / w * 10) / 10);
      s['font-size'] = size;
      w = width(content, s);
      if (w <= room || typeof content !== 'string') return { content, size, width: w };
      let lo = 0, hi = content.length;
      while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (width(content.slice(0, mid) + '…', s) <= room) lo = mid; else hi = mid - 1; }
      const cut = lo > 0 ? content.slice(0, lo) + '…' : '';
      return { content: cut, size, width: width(cut, s) };
    }
    // Text centred on (x, y) (its middle line), fitted to `room`.
    function centred(x, y, content, room, style, least) {
      const s = Object.assign({ 'font-size': 14 }, style), fitted = fit(content, room, s, least);
      f.text(x, y, fitted.content, Object.assign(s, { 'text-anchor': s['text-anchor'] || 'middle', 'dominant-baseline': 'middle', 'font-size': fitted.size }));
      return fitted;
    }
    const str = v => typeof v === 'number' ? f.num(v) : v == null ? '' : String(v);
    // A kit's parts are keyed under its `key` (`key:part`), so they move between draws. With a `transition` (its own or
    // the figure's) and no key, a kit is keyed by its place among the draw's kits.
    let serial = 0;
    kit.afterDraw(() => { serial = 0; });
    const keyOf = (o, kind) => o.key != null ? String(o.key) : o.transition != null || kit.options.transition != null ? '~' + kind + serial++ : null;
    const part = (key, o, name) => key == null ? null : { key: key + ':' + name, transition: o.transition };
    const soft = c => /^[a-z]+$/.test(c) && Core.HUES.includes(c) ? c + '-soft' : c + '/16';
    const unit = (dx, dy) => { const l = Math.hypot(dx, dy) || 1; return [dx / l, dy / l]; };
    // The house rule for corners: boxes that touch are square, with one line between them; a box that stands alone is rounded.
    // Which of `boxes` ([x, y, w, h]) share an edge with, or lie over, another of them.
    function touching(boxes, slack = 2.5) {
      return boxes.map((a, i) => boxes.some((b, j) => i !== j && a[0] < b[0] + b[2] + slack && b[0] < a[0] + a[2] + slack && a[1] < b[1] + b[3] + slack && b[1] < a[1] + a[3] + slack));
    }

    // ---------- the graph: values, operations and labels joined by arrows ----------
    const SHAPES = ['rect', 'pill', 'circle', 'diamond', 'hexagon', 'cylinder', 'note', 'none'];
    const GRAPH_KEYS = ['nodes', 'edges', 'layout', 'direction', 'nodesep', 'ranksep', 'box', 'margin', 'columns', 'charge', 'groups', 'row', 'grid', 'chain', 'callout', 'arrow', 'curve', 'shape', 'key', 'transition'];
    const placed = new Map();   // layouts kept by what was laid out: the same graph drawn again isn't laid out again
    // A node's outline as points, for the shapes that are polygons.
    function outline(n) {
      const l = n.x - n.w / 2, r = n.x + n.w / 2, t = n.y - n.h / 2, b = n.y + n.h / 2;
      if (n.shape === 'diamond') return [[n.x, t], [r, n.y], [n.x, b], [l, n.y]];
      if (n.shape === 'hexagon') { const c = Math.min(n.h / 2, n.w / 4); return [[l + c, t], [r - c, t], [r, n.y], [r - c, b], [l + c, b], [l, n.y]]; }
      if (n.shape === 'note') { const c = Math.min(12, n.h / 3); return [[l, t], [r - c, t], [r, t + c], [r, b], [l, b]]; }
      return null;
    }
    // Where a line from node n's centre towards (tx, ty) leaves its outline.
    function exit(n, tx, ty, off) {
      const cx = n.x + (off ? off[0] : 0), cy = n.y + (off ? off[1] : 0);
      const dx = tx - cx, dy = ty - cy, len = Math.hypot(dx, dy) || 1;
      if (n.kind === 'op' || n.shape === 'circle') return [cx + dx / len * n.r, cy + dy / len * n.r];
      if (off) return [cx, cy];
      const points = n.shape === 'diamond' || n.shape === 'hexagon' ? outline(n) : null;
      if (points) {
        // The nearest crossing of the ray with the outline's sides.
        let best = Infinity;
        for (let i = 0; i < points.length; i++) {
          const [x1, y1] = points[i], [x2, y2] = points[(i + 1) % points.length], ex = x2 - x1, ey = y2 - y1, den = dx * ey - dy * ex;
          if (Math.abs(den) < 1e-9) continue;
          const t = ((x1 - cx) * ey - (y1 - cy) * ex) / den, u = ((x1 - cx) * dy - (y1 - cy) * dx) / den;
          if (t > 0 && u >= -1e-9 && u <= 1 + 1e-9) best = Math.min(best, t);
        }
        if (best < Infinity) return [cx + dx * best, cy + dy * best];
      }
      const s = Math.min((n.w / 2) / Math.abs(dx || 1e-9), (n.h / 2) / Math.abs(dy || 1e-9));
      return [cx + dx * s, cy + dy * s];
    }
    // A node's size from its text, for a graph that is laid out (or a shape that isn't the plain box).
    function sized(g, n) {
      const label = { 'font-size': 14, 'font-weight': 700 }, sub = { 'font-size': 13 }, more = { 'font-size': 12 };
      const text = Math.max(g.label != null ? width(g.label, Object.assign(label, n.labelStyle)) : 0, g.sub != null ? width(g.sub, Object.assign(sub, n.subStyle)) : 0, ...(n.more || []).map(m => width(m, Object.assign({}, more, n.moreStyle))));
      const lines = (g.label != null ? 1 : 0) + (g.sub != null ? 1 : 0) + (n.more || []).length;
      let w = Math.max(56, Math.ceil(text) + 28), h = lines <= 1 ? 38 : 18 + lines * 20;
      if (g.shape === 'circle') { const r = n.r || Math.max(20, Math.ceil(Math.hypot(text / 2 + 6, lines * 9))); return [2 * r, 2 * r, r]; }
      if (g.shape === 'diamond') { w = Math.max(72, Math.ceil(text * 1.55) + 30); h = Math.max(52, h + 18); }
      else if (g.shape === 'hexagon') w += 16;
      else if (g.shape === 'cylinder') h += 10;
      else if (g.shape === 'pill') w += 6;
      else if (g.shape === 'none') { w = Math.ceil(text) + 12; h = Math.max(22, lines * 20); }
      return [n.w || w, n.h || h, null];
    }
    function drawGraph(spec) {
      if (!spec || !Array.isArray(spec.nodes)) throw new Error('f.graph takes { nodes: [{ id, label }], edges: [[from, to]] }');
      const key = keyOf(spec, 'graph');
      const nodes = {}, order = [];
      const wants = spec.layout != null || (!spec.row && !spec.grid && spec.nodes.some(n => (n.x == null && n.left == null) || (n.y == null && n.top == null)));
      const layout = wants ? (spec.layout == null ? 'layered' : String(spec.layout)) : null;
      // (A graph placed by hand may carry a page's own keys, as version 3's did.)
      if (layout) said(spec, GRAPH_KEYS, 'f.graph');
      if (layout && !LAYOUTS[layout]) throw new Error(`f.graph's layout "${spec.layout}" isn't one it has${near(layout, Object.keys(LAYOUTS))} (it has ${Object.keys(LAYOUTS).join(', ')})`);
      if (spec.direction != null && !DIRECTIONS.includes(spec.direction)) throw new Error(`f.graph's direction "${spec.direction}" isn't LR, RL, TB or BT (dagre's rankdir)`);
      const direction = spec.direction || (layout === 'tree' ? 'TB' : 'LR');
      spec.nodes.forEach((n, i) => {
        if (n == null || typeof n !== 'object') n = { id: n, label: String(n) };
        const g = Object.assign({ id: n.id ?? 'n' + i }, n);
        g.shape = n.shape || spec.shape || 'rect';
        if (!SHAPES.includes(g.shape)) { kit.problem(`a node's shape "${g.shape}" isn't one f.graph draws${near(g.shape, SHAPES)} (it draws ${SHAPES.join(', ')})`); g.shape = 'rect'; }
        if (n.op != null) { g.kind = 'op'; g.r = n.r || 24; g.w = g.h = 2 * g.r; }
        else if (n.text != null) { g.kind = 'text'; const m = kit.measure(n.text, Object.assign({ 'font-size': 16 }, n.textStyle)); g.w = m.width + 16; g.h = 22; }
        else {
          g.kind = 'value';
          if (g.label == null && n.name != null) g.label = n.name;
          if (g.label == null && layout) g.label = String(g.id);
          // The plain box of a graph placed by hand keeps the format's first size; anything else is sized from its text.
          if (layout || g.shape !== 'rect') { const [w, h, r] = sized(g, n); g.w = w; g.h = h; if (r) g.r = r; g.fitted = true; }
          else { g.w = n.w || 124; g.h = n.h || (n.sub != null ? 60 + 22 * (n.more || []).length : 40); }
        }
        if (nodes[g.id]) kit.problem(`two nodes of a graph have the id "${g.id}"`);
        nodes[g.id] = g; order.push(g);
      });
      // A node placed by its top-left corner (`left`, `top`).
      for (const n of order) {
        if (n.x == null && n.left != null) n.x = n.left + n.w / 2;
        if (n.y == null && n.top != null) n.y = n.top + n.h / 2;
      }
      // A grid: nodes left to right, `columns` to a row, in cells the size of the largest.
      if (spec.grid && !layout) {
        const g = spec.grid, cols = g.columns || order.length, gx = g.gap ?? 12, gy = g.gapY ?? g.gap ?? 12;
        const cw = Math.max(...order.map(n => n.w)), ch = Math.max(...order.map(n => n.h));
        order.forEach((n, i) => {
          if (n.x == null) n.x = (g.x ?? 8) + (i % cols) * (cw + gx) + cw / 2;
          if (n.y == null) n.y = (g.y ?? 8) + Math.floor(i / cols) * (ch + gy) + ch / 2;
        });
      }
      // A row: nodes left to right in their order, centred on one line.
      if (spec.row && !layout) {
        let x = spec.row.x ?? 8;
        const y = spec.row.y ?? f.height / 2, gap = spec.row.gap ?? 34;
        for (const n of order) { if (n.x == null) n.x = x + n.w / 2; if (n.y == null) n.y = y; x = n.x + n.w / 2 + gap; }
      }
      // Edges: [from, to, style], or an object as vis-network ({ from, to }) and d3 ({ source, target }) write them.
      const edges = [];
      for (const e of spec.edges || []) {
        const [a, b, s0] = Array.isArray(e) ? e : [e.from ?? e.source, e.to ?? e.target, e];
        if (!nodes[a] || !nodes[b]) throw new Error(`graph edge ${a} → ${b} names a node that isn't there`);
        const s = Object.assign({}, s0);
        delete s.from; delete s.to; delete s.source; delete s.target; delete s.id;
        edges.push({ a, b, s });
      }
      if (spec.chain) for (let i = 1; i < order.length; i++) edges.push({ a: order[i - 1].id, b: order[i].id, s: typeof spec.chain === 'object' ? Object.assign({}, spec.chain) : {} });
      const groups = (spec.groups || []).map((g, i) => ({ id: g.id ?? 'g' + i, label: g.label, nodes: (g.nodes || []).filter(id => nodes[id] || (kit.problem(`a group of the graph names "${id}", which isn't a node`), false)), stroke: g.stroke, fill: g.fill }));
      let routes = new Map(), ranked = false;
      if (layout) {
        const index = new Map(order.map((n, i) => [n.id, i]));
        const member = new Map();
        groups.forEach(g => g.nodes.forEach(id => { if (!member.has(id)) member.set(id, g.id); }));
        const margin = spec.margin == null ? 16 : +spec.margin, box = spec.box || [margin, margin, f.width - margin, f.height - margin];
        const sizes = order.map(n => ({ w: n.w, h: n.h, group: member.get(n.id) })), pairs = edges.map(e => [index.get(e.a), index.get(e.b)]);
        // Room round each node for what is written above and below it, and for its group's box.
        const pads = order.map(n => { const g = member.has(n.id) ? 12 : 0; return [g, (n.above != null ? 22 : 0) + (member.has(n.id) ? 26 : 0), g, (n.below != null ? 24 : 0) + g]; });
        // Ranks far enough apart for what is written on the edges between them.
        const widest = Math.max(0, ...edges.map(e => e.s.label == null ? 0 : width(e.s.label, Object.assign({ 'font-size': 13, 'font-weight': 700 }, e.s.labelStyle))));
        const sideways = direction === 'LR' || direction === 'RL';
        const ranksep = spec.ranksep != null ? spec.ranksep : (layout === 'layered' || layout === 'tree') && widest ? Math.max(48, sideways ? Math.ceil(widest) + 34 : 56) : undefined;
        const options = { direction, nodesep: spec.nodesep, ranksep, columns: spec.columns, charge: spec.charge };
        const signature = JSON.stringify([layout, options, box, sizes, pairs, pads]);
        let made = placed.get(signature);
        if (!made) {
          made = LAYOUTS[layout](sizes.map((s, i) => ({ w: s.w + pads[i][0] + pads[i][2], h: s.h + pads[i][1] + pads[i][3], group: s.group })), pairs, options, box);
          // The room above and below a node isn't the same: its box sits where its room leaves it.
          made.pos.forEach((p, i) => { p[0] += (pads[i][0] - pads[i][2]) / 2; p[1] += (pads[i][1] - pads[i][3]) / 2; });
          made.squeeze = fitInto(made, sizes, box, pads, layout === 'radial' || layout === 'force' || layout === 'circle');
          if (placed.size >= 16) placed.delete(placed.keys().next().value);
          placed.set(signature, made);
        }
        order.forEach((n, i) => { n.x = made.pos[i][0]; n.y = made.pos[i][1]; });
        if (made.squeeze < 0.999 && overlaps(order)) kit.problem(`f.graph: ${order.length} nodes don't fit ${Math.round(box[2] - box[0])} × ${Math.round(box[3] - box[1])} at their size (give the figure more room, or the graph fewer nodes or a smaller nodesep and ranksep)`);
        edges.forEach((e, k) => { if (made.routes.has(k)) routes.set(e, made.routes.get(k)); });
        ranked = layout === 'layered' || layout === 'tree';
      }
      for (const n of order) if (!(n.x === n.x) || !(n.y === n.y) || n.x == null || n.y == null) throw new Error(`graph node "${n.id}" has no place: give every node x and y, or the graph a layout (layered, tree, radial, force, circle, grid)`);
      // Groups: a labelled box behind its nodes.
      const groupBoxes = {};
      for (const g of groups) {
        if (!g.nodes.length) continue;
        let l = Infinity, t = Infinity, r = -Infinity, b = -Infinity;
        for (const id of g.nodes) { const n = nodes[id]; l = Math.min(l, n.x - n.w / 2); r = Math.max(r, n.x + n.w / 2); t = Math.min(t, n.y - n.h / 2 - (n.above != null ? 22 : 0)); b = Math.max(b, n.y + n.h / 2 + (n.below != null ? 24 : 0)); }
        const head = g.label != null ? 24 : 10, bx = l - 10, by = t - head, bw = r - l + 20, bh = b - t + head + 10;
        f.rect(bx, by, bw, bh, Object.assign({ fill: g.fill || 'ink/4', stroke: g.stroke || 'edge', 'stroke-width': 1.2, 'stroke-dasharray': '5 4', rx: 12 }, part(key, spec, 'g:' + g.id)));
        if (g.label != null) { const fitted = fit(str(g.label), bw - 20, { 'font-size': 12, 'font-weight': 600, 'font-family': 'sans' }); f.text(bx + 10, by + 16, fitted.content, Object.assign({ 'font-size': fitted.size, 'font-weight': 600, fill: g.stroke && g.stroke !== 'edge' ? g.stroke : 'muted', 'font-family': 'sans' }, part(key, spec, 'gl:' + g.id))); }
        groupBoxes[g.id] = { x: bx, y: by, width: bw, height: bh };
      }
      // Two edges between the same pair, one each way, are drawn apart.
      const both = new Set(edges.filter(e => e.a !== e.b && edges.some(o => o.a === e.b && o.b === e.a)).map(e => e));
      const horizontal = direction === 'LR' || direction === 'RL';
      const drawn = [];
      // Where an edge's label goes when the page doesn't say: over a line that runs across, beside one that runs up or down.
      const labelAt = (s, dx, dy, flip) => {
        if (s.labelAt) return s.labelAt;
        if (Math.abs(dy) > Math.abs(dx) * 1.2) { const w = width(s.label, Object.assign({ 'font-size': 13, 'font-weight': 700 }, s.labelStyle)); return [(flip ? -1 : 1) * (w / 2 + 8), 4]; }
        return [0, flip ? 18 : -8];
      };
      const line = (e, d, points, s, arrow, label) => {
        const style = f._lineStyle(s);
        for (const k of ['fromOffset', 'toOffset', 'via', 'elbow', 'arrow', 'curve']) delete style[k];
        Object.assign(style, part(key, spec, `e:${e.a}>${e.b}`));
        if (arrow !== 'none') style['marker-end'] = 'arrow';
        if (arrow === 'both') style['marker-start'] = 'arrow';
        if (d != null) f.path(d, style); else f.polyline(points, Object.assign({ 'stroke-linejoin': 'round' }, style));
        if (s.label != null && label) {
          const at = labelAt(s, label[2] || 1, label[3] || 0, label[4]);
          f.text(label[0] + at[0], label[1] + at[1], s.label, Object.assign({ 'text-anchor': 'middle', 'font-size': 13, 'font-weight': 700, fill: 'blue' }, s.labelStyle, part(key, spec, `el:${e.a}>${e.b}`)));
        }
      };
      // In ranks, the edges that share a side of a box leave it side by side, in the order of where they go.
      const ports = new Map();
      if (ranked && layout === 'layered') {
        const along = horizontal ? 0 : 1, across = 1 - along, sides = new Map();
        const join = (n, towards, e, end) => {
          const k = n.id + '\u0000' + Math.sign(towards[along] - (along ? n.y : n.x) || 1);
          if (!sides.has(k)) sides.set(k, { n, list: [] });
          sides.get(k).list.push({ e, end, to: towards[across] });
        };
        for (const e of edges) {
          if (e.a === e.b || e.s.via || e.s.elbow) continue;
          const A = nodes[e.a], B = nodes[e.b], bends = routes.get(e) || [];
          join(A, bends[0] || [B.x, B.y], e, 0); join(B, bends[bends.length - 1] || [A.x, A.y], e, 1);
        }
        for (const { n, list } of sides.values()) {
          if (list.length < 2 || n.kind !== 'value' || !['rect', 'note', 'cylinder', 'pill'].includes(n.shape)) continue;
          const side = (across ? n.h : n.w) * (n.shape === 'pill' ? 0.3 : 0.56), span = Math.min(side, 16 * (list.length - 1));
          list.sort((p, q) => p.to - q.to);
          list.forEach((p, i) => { const slot = ports.get(p.e) || [0, 0]; slot[p.end] = -span / 2 + span * i / (list.length - 1); ports.set(p.e, slot); });
        }
      }
      for (const e of edges) {
        const A = nodes[e.a], B = nodes[e.b], s = e.s;
        const arrow = s.arrow ?? spec.arrow ?? 'end', curve = s.curve ?? spec.curve ?? (ranked && layout === 'layered' ? 'smooth' : 'straight');
        if (!['end', 'both', 'none'].includes(arrow)) kit.problem(`an edge's arrow "${arrow}" isn't end, both or none`);
        if (!['straight', 'smooth', 'step'].includes(curve)) kit.problem(`an edge's curve "${curve}" isn't straight, smooth or step`);
        // An edge from a node to itself: a loop over its top.
        if (A === B) {
          const top = A.y - A.h / 2, reach = Math.min(16, A.w / 3), d = `M${r1(A.x - reach)},${r1(top)} C${r1(A.x - reach - 18)},${r1(top - 36)} ${r1(A.x + reach + 18)},${r1(top - 36)} ${r1(A.x + reach)},${r1(top)}`;
          line(e, d, null, s, arrow === 'none' ? 'none' : arrow, [A.x, top - 27 - 4]);
          drawn.push({ from: e.a, to: e.b, points: [[A.x - reach, top], [A.x, top - 27], [A.x + reach, top]] });
          continue;
        }
        // A routed edge: through waypoints (`via`), or at a right angle (`elbow`: 'hv' across then down, 'vh' down then across).
        const via = s.via || (s.elbow === 'hv' ? [[B.x, A.y]] : s.elbow === 'vh' ? [[A.x, B.y]] : null);
        if (via) {
          const start = exit(A, via[0][0], via[0][1], s.fromOffset), end = exit(B, via[via.length - 1][0], via[via.length - 1][1], s.toOffset);
          const points = [start, ...via, end], k = Math.floor((points.length - 1) / 2), mid = [(points[k][0] + points[k + 1][0]) / 2, (points[k][1] + points[k + 1][1]) / 2];
          if (arrow === 'end') {
            const style = f._lineStyle(s);
            for (const name of ['fromOffset', 'toOffset', 'via', 'elbow', 'arrow', 'curve']) delete style[name];
            f.polyArrow(points, Object.assign({ 'stroke-linejoin': 'round' }, style, part(key, spec, `e:${e.a}>${e.b}`)));
            if (s.label != null) { const at = s.labelAt || [0, -8]; f.text(mid[0] + at[0], mid[1] + at[1], s.label, Object.assign({ 'text-anchor': 'middle', 'font-size': 13, 'font-weight': 700, fill: 'blue' }, s.labelStyle)); }
          } else line(e, null, points, s, arrow, mid);
          drawn.push({ from: e.a, to: e.b, points });
          continue;
        }
        const bends = routes.get(e) || [];
        if (ranked && curve !== 'straight' || bends.length) {
          // Laid out in ranks: out of the side that faces the next rank, through the bends, into the facing side.
          const along = horizontal ? 0 : 1, across = 1 - along;
          const next = bends[0] || [B.x, B.y], last = bends[bends.length - 1] || [A.x, A.y];
          const side = (n, towards) => { const p = [n.x, n.y], half = (along === 0 ? n.w : n.h) / 2; p[along] += Math.sign(towards[along] - p[along] || 1) * half; return p; };
          const start = side(A, next), end = side(B, last), port = ports.get(e), twin = both.has(e);
          if (port) { start[across] += port[0]; end[across] += port[1]; }
          else if (twin) { const off = e.a < e.b ? 7 : -7; start[across] += off; end[across] += off; }
          const points = [start, ...bends.map(b => b.slice()), end];
          // A stepped edge runs straight through a bend that is nearly in line with the point before it (no small jog).
          if (curve === 'step') for (let i = 1; i < points.length - 1; i++) if (Math.abs(points[i][across] - points[i - 1][across]) < 12) points[i][across] = points[i - 1][across];
          let d = `M${r1(points[0][0])},${r1(points[0][1])}`;
          for (let i = 1; i < points.length; i++) {
            const p = points[i - 1], q = points[i], gap = q[along] - p[along];
            // A stepped edge turns far enough from its end for the arrowhead to stand on a straight piece.
            const m = curve === 'step' && i === points.length - 1 && arrow !== 'none' ? q[along] - Math.sign(gap || 1) * Math.max(Math.abs(gap) / 2, Math.min(Math.abs(gap) - 4, 20)) : (p[along] + q[along]) / 2;
            const c1 = along === 0 ? [m, p[1]] : [p[0], m], c2 = along === 0 ? [m, q[1]] : [q[0], m];
            if (curve === 'smooth') d += ` C${r1(c1[0])},${r1(c1[1])} ${r1(c2[0])},${r1(c2[1])} ${r1(q[0])},${r1(q[1])}`;
            else if (curve === 'step') d += ` L${r1(c1[0])},${r1(c1[1])} L${r1(c2[0])},${r1(c2[1])} L${r1(q[0])},${r1(q[1])}`;
            else d += ` L${r1(q[0])},${r1(q[1])}`;
          }
          const k = Math.floor((points.length - 1) / 2), mid = [(points[k][0] + points[k + 1][0]) / 2, (points[k][1] + points[k + 1][1]) / 2];
          // Its label: where the edge runs across its rank's gap, on the far side of its twin's.
          mid.push(along === 0 ? 1 : 0, along === 0 ? 0 : 1, twin && e.a > e.b);
          line(e, d, null, s, arrow, mid);
          drawn.push({ from: e.a, to: e.b, points });
          continue;
        }
        // (A graph placed by hand keeps its edges as written: a pair is drawn apart only in one laid out.)
        const bend = s.bend ?? (layout && both.has(e) ? 14 : 0);
        // The bend's control point: off the middle of the straight line, to its left.
        const mx = (A.x + B.x) / 2, my = (A.y + B.y) / 2, L = Math.hypot(B.x - A.x, B.y - A.y) || 1;
        const cx = mx - (B.y - A.y) / L * bend * 2, cy = my + (B.x - A.x) / L * bend * 2;
        const [x1, y1] = exit(A, bend ? cx : B.x, bend ? cy : B.y, s.fromOffset);
        const [x2, y2] = exit(B, bend ? cx : A.x, bend ? cy : A.y, s.toOffset);
        const mid = bend ? [(x1 + 2 * cx + x2) / 4, (y1 + 2 * cy + y2) / 4] : [(x1 + x2) / 2, (y1 + y2) / 2];
        if (arrow === 'end') {
          const style = f._lineStyle(s);
          for (const name of ['fromOffset', 'toOffset', 'arrow', 'curve']) delete style[name];
          Object.assign(style, part(key, spec, `e:${e.a}>${e.b}`));
          if (bend) f.bentArrow(x1, y1, cx, cy, x2, y2, style); else f.arrow(x1, y1, x2, y2, style);
          if (s.label != null) { const at = s.labelAt || [0, -8]; f.text(mid[0] + at[0], mid[1] + at[1], s.label, Object.assign({ 'text-anchor': 'middle', 'font-size': 13, 'font-weight': 700, fill: 'blue' }, s.labelStyle, part(key, spec, `el:${e.a}>${e.b}`))); }
        } else if (bend) line(e, `M${r1(x1)},${r1(y1)} Q${r1(cx)},${r1(cy)} ${r1(x2)},${r1(y2)}`, null, s, arrow, mid);
        else line(e, null, [[x1, y1], [x2, y2]], s, arrow, mid);
        drawn.push({ from: e.a, to: e.b, points: [[x1, y1], [x2, y2]] });
      }
      // Plain boxes that touch (a row or a grid with no gap) are square.
      const plainIds = Object.keys(nodes).filter(id => nodes[id].kind !== 'op' && (nodes[id].shape == null || nodes[id].shape === 'rect') && nodes[id].w > 0);
      const abut = new Set(touching(plainIds.map(id => [nodes[id].x - nodes[id].w / 2, nodes[id].y - nodes[id].h / 2, nodes[id].w, nodes[id].h])).flatMap((hit, i) => (hit ? [plainIds[i]] : [])));
      for (const id in nodes) {
        const n = nodes[id], box = { stroke: n.stroke || 'edge', 'stroke-width': n.width || 1.5, fill: n.fill || 'raised', 'stroke-dasharray': n.dash || null };
        const own = name => part(key, spec, name + ':' + id);
        if (n.kind === 'op') {
          f.circle(n.x, n.y, n.r, Object.assign(box, own('n')));
          const size = n.size || (String(n.op).length <= 1 ? 22 : String(n.op).length <= 3 ? 16 : 13);
          f.text(n.x, n.y + size * 0.36, n.op, Object.assign({ 'text-anchor': 'middle', 'font-size': size, 'font-weight': 700 }, n.labelStyle, own('t')));
        } else if (n.kind === 'text') {
          f.text(n.x, n.y + 6, n.text, Object.assign({ 'text-anchor': 'middle', 'font-size': 16, fill: 'muted' }, n.textStyle, own('t')));
        } else {
          const l = n.x - n.w / 2, t = n.y - n.h / 2, r = n.x + n.w / 2, b = n.y + n.h / 2, points = outline(n);
          if (n.shape === 'circle') f.circle(n.x, n.y, n.r, Object.assign(box, own('n')));
          else if (n.shape === 'cylinder') {
            const ry = Math.min(7, n.h / 5);
            f.path(`M${r1(l)},${r1(t + ry)} A${r1(n.w / 2)},${ry} 0 0 1 ${r1(r)},${r1(t + ry)} L${r1(r)},${r1(b - ry)} A${r1(n.w / 2)},${ry} 0 0 1 ${r1(l)},${r1(b - ry)} Z`, Object.assign(box, own('n')));
            f.path(`M${r1(l)},${r1(t + ry)} A${r1(n.w / 2)},${ry} 0 0 0 ${r1(r)},${r1(t + ry)}`, Object.assign({ fill: 'none', stroke: box.stroke, 'stroke-width': box['stroke-width'] }, own('n2')));
          } else if (points) {
            f.polygon(points, Object.assign({ 'stroke-linejoin': 'round' }, box, own('n')));
            if (n.shape === 'note') { const c = Math.min(12, n.h / 3); f.polyline([[r - c, t], [r - c, t + c], [r, t + c]], Object.assign({ stroke: box.stroke, 'stroke-width': Math.min(1.2, box['stroke-width']) }, own('n2'))); }
          } else if (n.shape !== 'none') f.rect(l, t, n.w, n.h, Object.assign(n.shape === 'pill' ? { rx: n.h / 2 } : abut.has(id) ? { rx: 0 } : {}, box, own('n')));
          // A second outline inside the first (a machine's accepting state).
          if (n.double) { if (n.shape === 'circle') f.circle(n.x, n.y, n.r - 4, { fill: 'none', stroke: box.stroke, 'stroke-width': 1.2 }); else f.rect(l + 4, t + 4, n.w - 8, n.h - 8, { fill: 'none', stroke: box.stroke, 'stroke-width': 1.2, rx: n.shape === 'pill' ? (n.h - 8) / 2 : 5 }); }
          const left = n.align === 'left', tx = left ? l + 10 : n.x, anchor = left ? 'start' : 'middle';
          // Its lines, centred in the box: the label, `sub`, then `more`. A box sized from its text (one laid out, or of a shape other than the plain box) has smaller text, brought down to fit when it is too wide.
          const sizes = n.fitted ? [14, 13, 12] : [16, 16, 14], lines = [];
          if (n.label != null) lines.push([n.label, Object.assign({ 'text-anchor': anchor, 'font-size': sizes[0], 'font-weight': 700 }, n.labelStyle), 'l']);
          if (n.sub != null) lines.push([n.sub, Object.assign({ 'text-anchor': anchor, 'font-size': sizes[1] }, n.fitted ? { fill: 'muted' } : null, n.subStyle), 's']);
          (n.more || []).forEach((m, i) => lines.push([m, Object.assign({ 'text-anchor': anchor, 'font-size': sizes[2], fill: 'muted' }, n.moreStyle), 'm' + i]));
          const lh = n.lineHeight || Math.min(n.fitted ? 20 : 26, (n.h - 12) / Math.max(1, lines.length));
          const room = (n.shape === 'diamond' ? n.w * 0.62 : n.shape === 'circle' ? n.w - 10 : n.shape === 'hexagon' ? n.w - 24 : n.w - 12);
          lines.forEach(([content, style, name], i) => {
            // (The plain box of a graph placed by hand draws its text as written, as version 3 did.)
            const fitted = n.fitted ? fit(content, room, style) : { content, size: style['font-size'] };
            f.text(tx, n.y + (i - (lines.length - 1) / 2) * lh + (n.fitted ? fitted.size * 0.36 : 6), fitted.content, Object.assign(style, { 'font-size': fitted.size }, own(name)));
          });
        }
        const half = n.kind === 'op' ? n.r : n.h / 2;
        if (n.above != null) f.text(n.x, n.y - half - 12, n.above, Object.assign({ 'text-anchor': 'middle', 'font-size': 15, 'font-weight': 700, fill: 'blue' }, n.aboveStyle, own('a')));
        if (n.below != null) f.text(n.x, n.y + half + 22, n.below, Object.assign({ 'text-anchor': 'middle', 'font-size': 15, 'font-weight': 700, fill: 'blue' }, n.belowStyle, own('b')));
        if (n.mark != null) {
          let [mx, my] = n.kind === 'op' ? [n.x + n.r * 0.7, n.y - n.r * 0.7] : [n.x + n.w / 2 - 14, n.y - n.h / 2 + 20];
          // Beside a badge, not under it.
          if (n.badge != null) mx -= n.kind === 'op' ? 18 : 22;
          f.text(mx, my, n.mark, { 'text-anchor': 'middle', 'font-size': 15, fill: n.markColor || 'cyan', 'font-weight': 700 });
        }
        if (n.badge != null) {
          const [bx, by] = n.kind === 'op' ? [n.x + n.r * 0.75, n.y - n.r * 0.75] : [n.x + n.w / 2 - 2, n.y - n.h / 2 + 2];
          f.circle(bx, by, 12, { fill: n.badgeColor || 'cyan', stroke: 'none' });
          f.text(bx, by + 5, n.badge, { 'text-anchor': 'middle', 'font-size': 14, 'font-weight': 700, fill: 'bg' });
        }
      }
      if (spec.callout) {
        const c = spec.callout, n = nodes[c.at];
        if (!n) throw new Error(`graph callout at "${c.at}", which isn't a node`);
        const half = n.h / 2;
        const below = c.place === 'bottom' || c.place === 'below';
        f.callout(n.x, below ? n.y + half : n.y - half, Object.assign({ place: 'top' }, c));
      }
      const geometry = {}, bounds = { left: Infinity, top: Infinity, right: -Infinity, bottom: -Infinity };
      for (const id in nodes) {
        const n = nodes[id];
        const g = geometry[id] = { x: n.x, y: n.y, w: n.w, h: n.h, top: n.y - n.h / 2, bottom: n.y + n.h / 2, left: n.x - n.w / 2, right: n.x + n.w / 2 };
        if (n.kind === 'op' || n.shape === 'circle') g.r = n.r;
        bounds.left = Math.min(bounds.left, g.left); bounds.top = Math.min(bounds.top, g.top);
        bounds.right = Math.max(bounds.right, g.right); bounds.bottom = Math.max(bounds.bottom, g.bottom);
      }
      return { nodes: geometry, bounds, edges: drawn, groups: groupBoxes };
    }
    function overlaps(order) {
      if (order.length > 400) return false;
      for (let i = 0; i < order.length; i++) for (let j = i + 1; j < order.length; j++) {
        const a = order[i], b = order[j];
        if (Math.abs(a.x - b.x) < (a.w + b.w) / 2 - 0.5 && Math.abs(a.y - b.y) < (a.h + b.h) / 2 - 0.5) return true;
      }
      return false;
    }
    f.graph = spec => drawGraph(spec);

    // d3-hierarchy's nested shape, as a tidy tree: f.tree({ name: 'root', children: [{ name: 'a' }, …] }, { children, label }).
    const TREE_KEYS = ['children', 'label', 'node', 'edge', 'layout', 'direction', 'nodesep', 'ranksep', 'box', 'margin', 'shape', 'arrow', 'curve', 'key', 'transition'];
    f.tree = (root, o) => {
      o = o || {};
      if (root == null || typeof root !== 'object') throw new Error('f.tree takes d3-hierarchy\'s nested shape: f.tree({ name: \'root\', children: [{ name: \'a\' }, { name: \'b\' }] })');
      said(o, TREE_KEYS, 'f.tree');
      const get = (accessor, fallback) => typeof accessor === 'function' ? accessor : typeof accessor === 'string' ? d => d[accessor] : fallback;
      const kids = get(o.children, d => d.children), text = get(o.label, d => d.name ?? d.label ?? d.id ?? d.value ?? d.key ?? '');
      if (o.layout != null && o.layout !== 'tree' && o.layout !== 'radial') throw new Error(`f.tree's layout "${o.layout}" isn't tree or radial`);
      const nodes = [], edges = [], all = [];
      const walk = (data, parent, id, depth) => {
        const label = str(text(data)), own = typeof o.node === 'function' ? o.node(data, id, depth) : null;
        const node = Object.assign({ id, label, shape: o.shape || (label.length <= 3 ? 'circle' : 'rect') }, ['fill', 'stroke', 'width', 'dash', 'sub', 'badge', 'mark', 'shape', 'above', 'below'].reduce((m, k) => { if (data != null && typeof data === 'object' && data[k] != null && typeof data[k] !== 'object' && k !== 'width') m[k] = data[k]; return m; }, {}), own);
        const h = { data, id, depth, parent, children: [] };
        nodes.push(node); all.push(h);
        if (parent) { parent.children.push(h); edges.push([parent.id, id, Object.assign({}, typeof o.edge === 'function' ? o.edge(parent.data, data) : o.edge)]); }
        const list = data == null ? null : kids(data);
        if (Array.isArray(list)) list.forEach((c, i) => walk(c, h, c != null && c.id != null && !nodes.some(n => n.id === c.id) ? c.id : id + '.' + i, depth + 1));
        return h;
      };
      const top = walk(root, null, root.id != null ? root.id : '0', 0);
      const drawn = drawGraph({ nodes, edges, layout: o.layout || 'tree', direction: o.direction, nodesep: o.nodesep, ranksep: o.ranksep, box: o.box, margin: o.margin, arrow: o.arrow || 'none', curve: o.curve || 'straight', key: o.key, transition: o.transition });
      // As d3's nodes: x, y, depth, data, parent and children.
      for (const h of all) { const g = drawn.nodes[h.id]; h.x = g.x; h.y = g.y; }
      return Object.assign(drawn, { root: top, descendants: all });
    };

    // XState's machine config, or { states, transitions }: states joined by labelled transitions.
    const MACHINE_KEYS = ['current', 'visited', 'layout', 'direction', 'nodesep', 'ranksep', 'box', 'margin', 'shape', 'curve', 'key', 'transition'];
    f.stateMachine = (spec, o) => {
      o = o || {};
      if (!spec || spec.states == null) throw new Error('f.stateMachine takes XState\'s config ({ initial: \'idle\', states: { idle: { on: { GO: \'busy\' } }, busy: { on: { DONE: \'idle\' } } } }) or { states: [...], transitions: [{ from, to, label }] }');
      said(o, MACHINE_KEYS, 'f.stateMachine');
      const states = [], moves = [];
      if (Array.isArray(spec.states)) {
        for (const s of spec.states) states.push(typeof s === 'object' ? Object.assign({}, s, { id: s.id ?? s.name ?? s.label }) : { id: s });
        for (const t of spec.transitions || spec.edges || []) moves.push(Array.isArray(t) ? { from: t[0], to: t[1], label: t[2] } : { from: t.from ?? t.source, to: t.to ?? t.target, label: t.label ?? t.on ?? t.event ?? t.text });
      } else {
        for (const [id, s] of Object.entries(spec.states)) {
          states.push({ id, label: s && s.label, final: !!(s && (s.type === 'final' || s.final)) });
          for (const [event, target] of Object.entries((s && s.on) || {})) for (const t of [].concat(target)) { const to = typeof t === 'string' ? t : t && t.target; if (to != null) moves.push({ from: id, to: String(to).replace(/^[#.]/, ''), label: event }); }
        }
      }
      const finals = new Set([].concat(spec.final ?? spec.accepting ?? [])), initial = spec.initial ?? (states.find(s => s.initial) || {}).id;
      const ids = new Set(states.map(s => s.id));
      for (const m of moves) if (!ids.has(m.from) || !ids.has(m.to)) throw new Error(`f.stateMachine: a transition from "${m.from}" to "${m.to}" names a state that isn't there (states: ${[...ids].join(', ')})`);
      // Transitions between the same two states share one arrow, their labels in a list.
      const joined = new Map();
      for (const m of moves) { const k = m.from + '\u0000' + m.to, had = joined.get(k); if (had) { if (m.label != null) had.label = had.label == null ? m.label : had.label + ', ' + m.label; } else joined.set(k, Object.assign({}, m)); }
      const visited = new Set([].concat(o.visited ?? [])), labels = states.map(s => str(s.label ?? s.id));
      const shape = o.shape || (labels.every(l => l.length <= 3) ? 'circle' : 'pill');
      const nodes = states.map((s, i) => {
        const on = o.current != null && s.id === o.current, final = s.final || s.accepting || s.type === 'final' || finals.has(s.id);
        return Object.assign({ id: s.id, label: labels[i], shape, double: !!final }, on ? { stroke: 'blue', width: 3, fill: 'blue-soft' } : visited.has(s.id) ? { stroke: 'green', fill: 'green-soft' } : null, s.fill ? { fill: s.fill } : null, s.stroke ? { stroke: s.stroke } : null);
      });
      // A marker where the machine starts: a dot with an arrow into the initial state.
      const start = initial != null && ids.has(initial) ? [{ id: '\u0001start' }] : [];
      const edges = [...joined.values()].map(m => [m.from, m.to, { label: m.label == null ? null : str(m.label), labelStyle: { 'font-size': 12, 'font-weight': 600, fill: 'muted', 'font-family': 'sans' }, stroke: o.current != null && m.from === o.current ? 'blue' : 'faint' }]);
      const drawn = drawGraph({ nodes: [...start.map(s => ({ id: s.id, shape: 'none', label: '', w: 14, h: 14 })), ...nodes], edges: [...start.map(s => [s.id, initial, { stroke: 'muted', 'marker-start': 'dot' }]), ...edges], layout: o.layout || 'layered', direction: o.direction || 'LR', nodesep: o.nodesep ?? 40, ranksep: o.ranksep ?? Math.max(64, Math.ceil(Math.max(0, ...edges.map(e => e[2].label == null ? 0 : width(e[2].label, e[2].labelStyle)))) + 40), box: o.box, margin: o.margin, curve: o.curve, key: o.key, transition: o.transition });
      delete drawn.nodes['\u0001start'];
      drawn.edges = drawn.edges.filter(e => e.from !== '\u0001start');
      return drawn;
    };

    // ---------- numbers and space ----------
    const dataBox = ax => ax && typeof ax.x === 'function' && typeof ax.y === 'function' && Array.isArray(ax.box) ? ax : null;
    const needAxes = (ax, what) => { if (!dataBox(ax)) throw new Error(`${what} is drawn on axes: give it what f.axes (or f.plot) gave back, as ${what}(…, ax)`); return ax; };
    // The part of a segment inside a box [left, top, right, bottom], or null.
    function clipSegment(x1, y1, x2, y2, box) {
      let t0 = 0, t1 = 1;
      const dx = x2 - x1, dy = y2 - y1;
      for (const [p, q] of [[-dx, x1 - box[0]], [dx, box[2] - x1], [-dy, y1 - box[1]], [dy, box[3] - y1]]) {
        if (Math.abs(p) < 1e-12) { if (q < 0) return null; continue; }
        const t = q / p;
        if (p < 0) { if (t > t1) return null; if (t > t0) t0 = t; } else { if (t < t0) return null; if (t < t1) t1 = t; }
      }
      return [x1 + dx * t0, y1 + dy * t0, x1 + dx * t1, y1 + dy * t1];
    }
    const NUMBER_LINE_KEYS = ['min', 'max', 'step', 'x', 'y', 'width', 'ticks', 'labels', 'minor', 'points', 'ranges', 'jumps', 'arrows', 'font-size', 'key', 'transition'];
    // A number line, with an HTML range input's min, max and step: ticks and labels, points, intervals and hops on it.
    f.numberLine = o => {
      o = o || {};
      said(o, NUMBER_LINE_KEYS, 'f.numberLine');
      const key = keyOf(o, 'numberLine'), own = name => part(key, o, name);
      const min = o.min == null ? 0 : +o.min, max = o.max == null ? 10 : +o.max, step = o.step == null ? niceStep(max - min, 10) : +o.step;
      if (!(max > min) || !(step > 0)) throw new Error('f.numberLine needs max above min and a step above 0');
      const x0 = o.x == null ? 40 : +o.x, w = o.width == null ? f.width - 2 * x0 : +o.width, y = o.y == null ? Math.round(f.height / 2) : +o.y, size = o['font-size'] || 11;
      const X = v => x0 + (v - min) / (max - min) * w, fromX = px => min + (px - x0) / w * (max - min);
      const arrows = o.arrows !== false, over = arrows ? 16 : 0;
      for (const r of o.ranges || []) {
        const from = Math.max(min, r.from ?? min), to = Math.min(max, r.to ?? max), c = r.color || 'blue', open = Array.isArray(r.open) ? r.open : [!!r.open, !!r.open];
        f.line(X(from), y, X(to), y, Object.assign({ stroke: c, 'stroke-width': 6, 'stroke-linecap': 'round', opacity: 0.55 }, own(`r:${from}:${to}`)));
        // An end that isn't in the interval is a hollow dot, one that is a filled one; an end off the line has none.
        [[r.from, open[0]], [r.to, open[1]]].forEach(([v, hollow], i) => { if (v != null && v >= min && v <= max) f.circle(X(v), y, 5.5, Object.assign({ fill: hollow ? 'card' : c, stroke: c, 'stroke-width': 2 }, own(`re:${from}:${to}:${i}`))); });
        if (r.label != null) centred((X(from) + X(to)) / 2, y - 16, str(r.label), X(to) - X(from) + 40, { 'font-size': 12, 'font-weight': 600, fill: c, 'font-family': 'sans' });
      }
      f.line(x0 - over, y, x0 + w + over, y, Object.assign({ stroke: 'faint', 'stroke-width': 2 }, arrows ? { 'marker-start': 'arrow', 'marker-end': 'arrow' } : null));
      if (o.minor) for (let k = 0, v = min; v <= max + 1e-9; v = min + ++k * o.minor) f.line(X(v), y - 3, X(v), y + 3, { stroke: 'faint', 'stroke-width': 1 });
      const ticks = Array.isArray(o.ticks) ? o.ticks : range(min, max, step);
      const text = v => typeof o.labels === 'function' ? o.labels(v) : f.num(v, 6);
      // Labels thinned until they don't touch.
      const widest = Math.max(0, ...ticks.map(v => width(str(text(v)), { 'font-size': size }))), apart = ticks.length > 1 ? Math.abs(X(ticks[1]) - X(ticks[0])) : w;
      const every = o.labels === false ? Infinity : Math.max(1, Math.ceil((widest + 8) / Math.max(1, apart)));
      ticks.forEach((v, i) => {
        if (v < min - 1e-9 || v > max + 1e-9) return;
        f.line(X(v), y - 6, X(v), y + 6, { stroke: 'faint', 'stroke-width': 1.5 });
        if (i % every === 0) f.text(X(v), y + 10 + size, str(text(v)), { 'font-size': size, fill: 'muted', 'text-anchor': 'middle' });
      });
      // Hops over the line (an addition, a step of a sequence), each an arc with its arrow.
      (o.jumps || []).forEach((j, i) => {
        const a = X(j.from), b = X(j.to), c = j.color || 'violet', lift = clamp(Math.abs(b - a) * 0.45, 14, 46);
        f.path(`M${r1(a)},${y - 9} Q${r1((a + b) / 2)},${r1(y - 9 - 2 * lift)} ${r1(b)},${y - 9}`, Object.assign({ stroke: c, 'stroke-width': 2, 'marker-end': 'arrow' }, own('j' + i)));
        if (j.label != null) centred((a + b) / 2, y - 9 - lift - 11, str(j.label), Math.max(40, Math.abs(b - a) + 30), { 'font-size': 12, 'font-weight': 600, fill: c });
      });
      (o.points || []).forEach((p, i) => {
        const point = typeof p === 'number' ? { value: p } : p, v = point.value ?? point.at ?? point.x, c = point.color || 'blue';
        f.circle(X(v), y, point.r || 6, Object.assign({ fill: point.open ? 'card' : c, stroke: c, 'stroke-width': 2 }, own('p' + (point.key ?? i)), point.drag ? { drag: point.drag } : null));
        const landed = (o.jumps || []).some(j => Math.abs(X(j.to) - X(v)) < 14 || Math.abs(X(j.from) - X(v)) < 14);
        if (point.label != null) f.text(X(v), landed ? y + 26 + size : y - 14, str(point.label), Object.assign({ 'font-size': 13, 'font-weight': 700, fill: c, 'text-anchor': 'middle' }, own('pl' + (point.key ?? i))));
      });
      return { x: X, fromX, y, left: x0, right: x0 + w, min, max, step };
    };
    // A round step that splits a span into about `count` parts.
    function niceStep(span, count) {
      const raw = span / Math.max(1, count), p = Math.pow(10, Math.floor(Math.log10(raw))), m = raw / p;
      return (m <= 1 ? 1 : m <= 2 ? 2 : m <= 5 ? 5 : 10) * p;
    }
    function range(min, max, step) {
      const out = [], first = Math.ceil(min / step - 1e-9);
      for (let k = first; k * step <= max + step * 1e-9 && out.length < 2000; k++) out.push(+(k * step).toFixed(10));
      return out;
    }

    const MATRIX_KEYS = ['x', 'y', 'cx', 'cy', 'cell', 'brackets', 'rowLabels', 'colLabels', 'label', 'highlight', 'format', 'fill', 'colorscale', 'font-size', 'key', 'transition'];
    // A matrix: rows of values in brackets, with labels and highlighted cells, rows or columns.
    f.matrix = (data, o) => {
      o = o || {};
      said(o, MATRIX_KEYS, 'f.matrix');
      if (!Array.isArray(data) || !data.length) throw new Error('f.matrix takes rows of values: f.matrix([[1, 2], [3, 4]])');
      const key = keyOf(o, 'matrix'), own = name => part(key, o, name);
      const rows = Array.isArray(data[0]) ? data : data.map(v => [v]), R = rows.length, C = Math.max(...rows.map(r => r.length));
      const size = o['font-size'] || 15, show = typeof o.format === 'function' ? o.format : typeof o.format === 'number' ? v => typeof v === 'number' ? f.num(v, o.format) : str(v) : str;
      const texts = rows.map((r, i) => Array.from({ length: C }, (_, j) => str(show(r[j], i, j))));
      const [cw, ch] = Array.isArray(o.cell) ? o.cell : [o.cell || Math.max(38, Math.ceil(Math.max(...texts.flat().map(t => width(t, { 'font-size': size })))) + 18), o.cell || 34];
      const W = C * cw, H = R * ch, bracket = o.brackets == null ? 'square' : o.brackets;
      if (!['square', 'round', 'bar', 'none'].includes(bracket)) kit.problem(`a matrix's brackets "${bracket}" aren't square, round, bar or none`);
      const lead = o.label != null ? width(str(o.label), { 'font-size': size + 1 }) + 14 : 0;
      const rowW = o.rowLabels ? Math.max(...o.rowLabels.map(l => width(str(l), { 'font-size': 12 }))) + 16 : 0, colH = o.colLabels ? 20 : 0;
      const x = o.cx != null ? o.cx - W / 2 : o.x != null ? +o.x : Math.round((f.width - W + lead + rowW) / 2), y = o.cy != null ? o.cy - H / 2 : o.y != null ? +o.y : Math.round((f.height - H + colH) / 2);
      const cell = (r, c) => ({ x: x + c * cw, y: y + r * ch, w: cw, h: ch, cx: x + c * cw + cw / 2, cy: y + r * ch + ch / 2 });
      const scale = o.colorscale ? f.scale(o.colorscale, [Math.min(...rows.flat().filter(v => typeof v === 'number')), Math.max(...rows.flat().filter(v => typeof v === 'number'))]) : null;
      for (let r = 0; r < R; r++) for (let c = 0; c < C; c++) {
        const fill = typeof o.fill === 'function' ? o.fill(rows[r][c], r, c) : scale && typeof rows[r][c] === 'number' ? scale(rows[r][c]) : null;
        if (fill && fill !== 'none') f.rect(x + c * cw + 2, y + r * ch + 2, cw - 4, ch - 4, Object.assign({ fill, stroke: 'none', rx: 5, opacity: scale ? 0.55 : 1 }, own(`f${r}:${c}`)));
      }
      // Highlights: a cell, a row, a column or a block, tinted and outlined behind the numbers.
      const lit = (o.highlight || []).map(h => {
        const span = v => v == null ? null : Array.isArray(v) ? v : [v, v];
        const [r0, r1b] = span(h.cell ? h.cell[0] : h.rows ?? h.row) || [0, R - 1], [c0, c1b] = span(h.cell ? h.cell[1] : h.cols ?? h.col ?? h.columns ?? h.column) || [0, C - 1];
        return [x + c0 * cw + 1, y + r0 * ch + 1, (c1b - c0 + 1) * cw - 2, (r1b - r0 + 1) * ch - 2];
      }), meet = touching(lit);
      // (Highlights that touch are square; one alone is rounded.)
      (o.highlight || []).forEach((h, i) => { const c = h.color || 'blue', b = lit[i]; f.rect(b[0], b[1], b[2], b[3], Object.assign({ fill: h.fill || soft(c), stroke: c, 'stroke-width': 2, rx: meet[i] ? 0 : 6 }, own('h' + (h.key ?? i)))); });
      for (let r = 0; r < R; r++) for (let c = 0; c < C; c++) {
        const at = cell(r, c), fitted = fit(texts[r][c], cw - 8, { 'font-size': size });
        f.text(at.cx, at.cy, fitted.content, Object.assign({ 'font-size': fitted.size, 'text-anchor': 'middle', 'dominant-baseline': 'middle' }, own(`t${r}:${c}`)));
      }
      const s = { stroke: 'muted', 'stroke-width': 2, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }, l = x - 6, rgt = x + W + 6, t = y - 2, b = y + H + 2;
      if (bracket === 'square') { f.polyline([[l + 7, t], [l, t], [l, b], [l + 7, b]], Object.assign({}, s, own('bl'))); f.polyline([[rgt - 7, t], [rgt, t], [rgt, b], [rgt - 7, b]], Object.assign({}, s, own('br'))); }
      else if (bracket === 'round') { const bow = Math.min(12, H / 6); f.path(`M${l + 4},${t} Q${l - bow},${(t + b) / 2} ${l + 4},${b}`, Object.assign({}, s, own('bl'))); f.path(`M${rgt - 4},${t} Q${rgt + bow},${(t + b) / 2} ${rgt - 4},${b}`, Object.assign({}, s, own('br'))); }
      else if (bracket === 'bar') { f.line(l + 2, t, l + 2, b, Object.assign({}, s, own('bl'))); f.line(rgt - 2, t, rgt - 2, b, Object.assign({}, s, own('br'))); }
      (o.rowLabels || []).forEach((text, r) => { if (r < R) f.text(x - 16 - (bracket === 'none' ? -6 : 0), y + r * ch + ch / 2, str(text), { 'font-size': 12, fill: 'muted', 'text-anchor': 'end', 'dominant-baseline': 'middle' }); });
      (o.colLabels || []).forEach((text, c) => { if (c < C) centred(x + c * cw + cw / 2, y - 12, str(text), cw + 6, { 'font-size': 12, fill: 'muted' }); });
      if (o.label != null) f.text(x - 14 - rowW, y + H / 2, str(o.label), { 'font-size': size + 1, 'text-anchor': 'end', 'dominant-baseline': 'middle', 'font-weight': 600 });
      return { x, y, width: W, height: H, rows: R, columns: C, cell, left: x - lead - rowW - 14, right: rgt, top: y - colH, bottom: b };
    };

    // ---------- f.tensor: an n-dimensional array, in NumPy's words (shape, axis, keepdims; PyTorch's dim and keepdim too) ----------
    const TENSOR_KEYS = ['shape', 'names', 'reduce', 'broadcast', 'highlight', 'format', 'cell', 'x', 'y', 'layout', 'colorscale', 'font-size', 'key', 'transition'];
    const REDUCE_KEYS = ['axis', 'keepdims', 'op', 'progress', 'dim', 'keepdim'];
    const REDUCERS = {
      sum: a => a.reduce((s, v) => s + v, 0), mean: a => a.reduce((s, v) => s + v, 0) / a.length, prod: a => a.reduce((s, v) => s * v, 1),
      max: a => a.reduce((s, v) => Math.max(s, v), -Infinity), min: a => a.reduce((s, v) => Math.min(s, v), Infinity),
    };
    const GROUP_HUES = ['blue', 'orange', 'green', 'pink', 'violet', 'cyan', 'yellow', 'red'];
    const TENSOR_USAGE = 'f.tensor takes an array as NumPy writes one, nested or flat with its shape: f.tensor([[1, 2], [3, 4]]), f.tensor(values, { shape: [2, 3, 4], names: [\'year\', \'question\', \'option\'], reduce: { axis: [1, 2], keepdims: true, progress: 0 } })';
    // A shape as NumPy prints one: (2, 3, 4), (4,), ().
    const shapeText = s => `(${s.join(', ')}${s.length === 1 ? ',' : ''})`;
    const smooth = (a, b, v) => { const t = clamp((v - a) / (b - a), 0, 1); return t * t * (3 - 2 * t); };
    // A 1-D to 4-D array as a grid of square cells: a 3-D one as slabs set obliquely one behind another, each value readable.
    // `reduce` colours the cells by the group they pool into and, as its `progress` goes from 0 to 1, slides them into
    // their result; `broadcast` (0 to 1) stretches each result back over its group.
    f.tensor = (data, o) => {
      o = o || {};
      said(o, TENSOR_KEYS, 'f.tensor');
      const key = keyOf(o, 'tensor'), own = name => part(key, o, name);
      if (data != null && ArrayBuffer.isView(data)) data = Array.from(data);
      if (!Array.isArray(data)) throw new Error(TENSOR_USAGE);
      let shape = o.shape == null ? null : Array.from(o.shape, Number);
      if (!shape) {
        shape = [];
        for (let a = data; Array.isArray(a); a = a[0]) shape.push(a.length);
        // Every row as long as the first, at every depth.
        const regular = (a, depth) => (depth === shape.length ? !Array.isArray(a) : Array.isArray(a) && a.length === shape[depth] && a.every(b => regular(b, depth + 1)));
        if (!regular(data, 0)) throw new Error(`f.tensor: the nested array doesn't fill the shape ${shapeText(shape)} its first rows have: every row of a nested array has the same length`);
      }
      const flat = data.flat(Infinity), nd = shape.length, size = shape.reduce((a, b) => a * b, 1);
      if (!nd || shape.some(n => !(Number.isInteger(n) && n > 0))) throw new Error(`f.tensor: a shape is whole numbers above 0, as (2, 3, 4), not ${shapeText(shape)}. ${TENSOR_USAGE}`);
      if (flat.length !== size) throw new Error(`f.tensor: ${flat.length} values don't fill the shape ${shapeText(shape)} (${size} values): every row of a nested array has the same length`);
      if (nd > 4) throw new Error(`f.tensor draws arrays of 1 to 4 dimensions (a 3-D one as slabs, a 4-D one as a row of 3-D blocks); this one has ${nd}, ${shapeText(shape)}: draw a slice of it`);
      const strides = shape.map((_, k) => shape.slice(k + 1).reduce((a, b) => a * b, 1));
      const unravel = n => shape.map((len, k) => Math.floor(n / strides[k]) % len), ravel = idx => idx.reduce((n, i, k) => n + i * strides[k], 0);
      const names = Array.isArray(o.names) ? o.names : [];

      // ----- the reduction (NumPy's axis and keepdims): which cells pool into which result
      const red = o.reduce == null || o.reduce === false ? null : Object.assign({}, o.reduce);
      let axes = [], keep = false, op = 'sum', p = 0;
      if (red) {
        said(red, REDUCE_KEYS, 'f.tensor\'s reduce');
        const given = red.axis ?? red.dim;
        // No axis reduces over them all; a negative one counts from the last, as NumPy's.
        axes = given == null ? shape.map((_, k) => k) : [].concat(given).map(a => (a < 0 ? a + nd : a));
        if (axes.some(a => !Number.isInteger(a) || a < 0 || a >= nd) || new Set(axes).size !== axes.length) throw new Error(`f.tensor: reduce's axis is one of 0 to ${nd - 1} (or a list of them, each once) for the shape ${shapeText(shape)}, not ${JSON.stringify(given)}`);
        keep = !!(red.keepdims ?? red.keepdim);
        op = red.op == null ? 'sum' : red.op;
        if (!REDUCERS[op]) throw new Error(`f.tensor: reduce's op "${op}" isn't ${Object.keys(REDUCERS).join(', ')}`);
        p = clamp(+red.progress || 0, 0, 1);
      }
      const reduced = k => axes.includes(k);
      const anchorOf = n => { const idx = unravel(n); for (const a of axes) idx[a] = 0; return ravel(idx); };
      const groups = [], groupOf = new Int32Array(size), anchors = new Int32Array(size);
      if (red) {
        const seen = new Map();
        for (let n = 0; n < size; n++) {
          const a = anchorOf(n);
          let g = seen.get(a);
          if (g === undefined) { g = groups.length; seen.set(a, g); groups.push({ anchor: a, cells: [], color: GROUP_HUES[g % GROUP_HUES.length], index: unravel(a) }); }
          groupOf[n] = g; anchors[n] = a; groups[g].cells.push(n);
        }
        for (const g of groups) g.value = REDUCERS[op](g.cells.map(n => +flat[n]));
      }
      const resultShape = red ? (keep ? shape.map((n, k) => (reduced(k) ? 1 : n)) : shape.filter((_, k) => !reduced(k))) : shape.slice();
      const nest = (values, dims) => { if (!dims.length) return values[0]; if (dims.length === 1) return values.slice(); const step = values.length / dims[0]; return Array.from({ length: dims[0] }, (_, i) => nest(values.slice(i * step, (i + 1) * step), dims.slice(1))); };
      const spread = red && p >= 1 ? clamp(+o.broadcast || 0, 0, 1) : 0;
      if (o.broadcast && !red) kit.problem('f.tensor: broadcast stretches a reduction\'s result back over the array: give reduce too (reduce: { axis, keepdims: true, progress: 1 })');
      // How far the cells are pooled: 0 at home, 1 in their result.
      const q = p * (1 - spread);

      // ----- what each cell says
      const show = typeof o.format === 'function' ? o.format : typeof o.format === 'number' ? v => (typeof v === 'number' ? f.num(v, o.format) : str(v)) : str;
      const texts = flat.map((v, n) => str(show(v, unravel(n)))), totals = groups.map(g => str(show(g.value, g.index)));

      // ----- sizes: square cells that fit the drawing
      const C = shape[nd - 1], R = nd >= 2 ? shape[nd - 2] : 1, S = nd >= 3 ? shape[nd - 3] : 1, B = nd >= 4 ? shape[0] : 1;
      const flatLayout = o.layout === 'flat';
      if (o.layout != null && o.layout !== 'flat' && o.layout !== 'slabs') kit.problem(`f.tensor: layout "${o.layout}" isn't 'slabs' (a 3-D array's slabs set obliquely one behind another) or 'flat' (side by side)`);
      const base = o['font-size'] || 14, sans = { 'font-family': 'sans' };
      const widest = Math.max(0, ...texts.map(t => width(t, { 'font-size': base })), ...totals.map(t => width(t, { 'font-size': base, 'font-weight': 700 })));
      const title = k => (names[k] != null ? `${str(names[k])} (${shape[k]})` : `axis ${k} (${shape[k]})`), under = k => (names[k] != null ? `axis ${k}` : null);
      const rowAxis = nd - 2, slabAxis = nd - 3, colAxis = nd - 1;
      const rowTitleW = nd >= 2 ? Math.max(width(title(rowAxis), Object.assign({ 'font-size': 12, 'font-weight': 600 }, sans)), under(rowAxis) ? width(under(rowAxis), Object.assign({ 'font-size': 11 }, sans)) : 0) : 0;
      const rowIndexW = nd >= 2 ? width(String(R - 1), { 'font-size': 11 }) : 0;
      const left = nd >= 2 ? Math.ceil(rowTitleW + 10 + rowIndexW + 8) : 0, bottom = (nd >= 3 ? 34 : 0) + 24;
      let [cw, ch] = Array.isArray(o.cell) ? o.cell : [o.cell, o.cell];
      const measure = () => {
        const gap = S > 1 ? Math.round(clamp(cw * 0.7, 8, 40)) : 0, rise = S > 1 && !flatLayout ? Math.round(ch * 0.5) : 0;
        const SW = C * cw, SH = R * ch, BW = S * SW + (S - 1) * gap, BH = SH + (S - 1) * rise, blockGap = B > 1 ? gap * 2 : 0;
        // Above the cells: the last axis's indices and name over the front slab (beside the slabs behind it, which stand higher).
        const top = Math.max(4, 32 - (S - 1) * rise) + (nd >= 4 ? 20 : 0);
        return { gap, rise, SW, SH, BW, BH, blockGap, top, W: left + B * BW + (B - 1) * blockGap, H: top + BH + bottom };
      };
      if (o.cell == null) {
        cw = ch = clamp(Math.ceil(widest) + 18, 44, 64);
        // Brought down until the whole array fits the drawing (or the view it is drawn in), from where it is put.
        const roomW = f.width - (o.x != null ? +o.x + 6 : 12), roomH = f.height - (o.y != null ? +o.y + 2 : 4);
        let m = measure();
        for (; (m.W > roomW || m.H > roomH) && cw > 8; m = measure()) cw = ch = cw - 1;
        if (m.W > roomW + 0.5 || m.H > roomH + 0.5) kit.problem(`f.tensor: an array of shape ${shapeText(shape)} needs ${Math.ceil(m.W)} × ${Math.ceil(m.H)} at its smallest cells, and has ${Math.floor(roomW)} × ${Math.floor(roomH)} of the drawing: draw a slice of it, or a larger figure`);
      }
      const { gap, rise, SW, SH, BW, BH, blockGap, top, W, H } = measure();
      // Values that fit their cells: made smaller, then left out (said once) rather than run over the grid.
      let valueSize = clamp(Math.floor(Math.min(cw, ch) * 0.42), 10, base + 1), values = true;
      if (widest * valueSize / base > cw - 5) valueSize = Math.floor(valueSize * (cw - 5) / (widest * valueSize / base) * 10) / 10;
      if (valueSize < 10 || ch < valueSize + 4) { values = false; kit.problem(`f.tensor: the values don't fit cells ${Math.round(cw)} wide, so they are left out: draw a smaller array or a larger figure, shorten them with format, or colour the cells by value with colorscale`); }
      const x0 = o.x != null ? +o.x : Math.round((f.width - W) / 2), y0 = o.y != null ? +o.y : Math.round((f.height - H) / 2);
      const gx = x0 + left, gy = y0 + top;

      // ----- where things are: a slab's corner, a cell at home, and a cell on its way to its result
      const slab = (b, s) => [gx + b * (BW + blockGap) + s * (SW + gap), gy + (S - 1 - s) * rise];
      const parts = idx => [nd >= 4 ? idx[0] : 0, nd >= 3 ? idx[nd - 3] : 0, nd >= 2 ? idx[nd - 2] : 0, idx[nd - 1]];
      const home = n => { const [b, s, r, c] = parts(unravel(n)), [sx, sy] = slab(b, s); return [sx + c * cw, sy + r * ch]; };
      const at = n => { const h = home(n); if (!red || q === 0) return h; const a = home(anchors[n]); return [h[0] + (a[0] - h[0]) * q, h[1] + (a[1] - h[1]) * q]; };
      const scale = o.colorscale && !red ? f.scale(o.colorscale, [Math.min(...flat.filter(v => typeof v === 'number')), Math.max(...flat.filter(v => typeof v === 'number'))]) : null;
      const gone = red ? smooth(0.6, 1, q) : 0;

      // The array as it was, in faint dashes, once its cells have left.
      if (red) for (let b = 0; b < B; b++) for (let s = 0; s < S; s++) { const [sx, sy] = slab(b, s); f.rect(sx, sy, SW, SH, Object.assign({ fill: 'none', stroke: 'faint', 'stroke-width': 1, 'stroke-dasharray': '3 3', rx: 0, opacity: 0.9 * smooth(0, 0.5, q) }, own(`ghost:${b}:${s}`))); }
      // The cells: fills alone, so neighbours share one hairline. A result's own cell is drawn last, over the cells pooled into it.
      const order = Array.from({ length: size }, (_, n) => n);
      if (red) order.sort((a, b) => (anchors[a] === a) - (anchors[b] === b) || a - b);
      for (const n of order) {
        const [x, y] = at(n), anchor = red && anchors[n] === n, v = flat[n];
        const fill = red ? soft(groups[groupOf[n]].color) : scale && typeof v === 'number' ? scale(v) : 'raised';
        f.rect(x, y, cw, ch, Object.assign({ fill, stroke: 'none', rx: 0, opacity: (scale ? 0.6 : 1) * (anchor ? 1 : 1 - gone) }, own('c:' + n)));
      }
      // One hairline between neighbours.
      const hair = 1 - clamp(3 * q, 0, 1);
      if (hair > 0) for (let b = 0; b < B; b++) for (let s = 0; s < S; s++) {
        const [sx, sy] = slab(b, s);
        for (let c = 1; c < C; c++) f.line(sx + c * cw, sy, sx + c * cw, sy + SH, Object.assign({ stroke: 'edge', 'stroke-width': 1, opacity: hair }, own(`v:${b}:${s}:${c}`)));
        for (let r = 1; r < R; r++) f.line(sx, sy + r * ch, sx + SW, sy + r * ch, Object.assign({ stroke: 'edge', 'stroke-width': 1, opacity: hair }, own(`h:${b}:${s}:${r}`)));
      }
      // The outer edge: each group's in its colour, so a group reads as one region; a plain array's in the house edge.
      if (!red) for (let b = 0; b < B; b++) for (let s = 0; s < S; s++) { const [sx, sy] = slab(b, s); f.rect(sx, sy, SW, SH, Object.assign({ fill: 'none', stroke: 'edge', 'stroke-width': 1.5, rx: 0 }, own(`o:${b}:${s}`))); }
      else groups.forEach((g, gi) => {
        const bySlab = new Map();
        for (const n of g.cells) { const [b, s] = parts(unravel(n)), k = b + ':' + s, [x, y] = at(n), box = bySlab.get(k); if (!box) bySlab.set(k, [x, y, x, y, n === g.anchor]); else { box[0] = Math.min(box[0], x); box[1] = Math.min(box[1], y); box[2] = Math.max(box[2], x); box[3] = Math.max(box[3], y); box[4] = box[4] || n === g.anchor; } }
        for (const [k, [l, t, r, btm, mine]] of bySlab) f.rect(l + 0.75, t + 0.75, r - l + cw - 1.5, btm - t + ch - 1.5, Object.assign({ fill: 'none', stroke: g.color, 'stroke-width': 1.75, rx: 0, opacity: mine ? 1 : 1 - gone }, own(`g:${gi}:${k}`)));
      });
      // Highlights, as NumPy indexes: [1, null, 2] is a[1, :, 2].
      if (q === 0 && spread === 0) (o.highlight || []).forEach((h, i) => {
        const want = Array.isArray(h) ? h : h.at ?? h.index ?? [], colour = (!Array.isArray(h) && h.color) || 'orange', boxes = new Map();
        for (let n = 0; n < size; n++) {
          const idx = unravel(n);
          if (!idx.every((v, k) => want[k] == null || want[k] === v || (want[k] < 0 && want[k] + shape[k] === v))) continue;
          const [b, s] = parts(idx), k = b + ':' + s, [x, y] = home(n), box = boxes.get(k);
          if (!box) boxes.set(k, [x, y, x, y]); else { box[0] = Math.min(box[0], x); box[1] = Math.min(box[1], y); box[2] = Math.max(box[2], x); box[3] = Math.max(box[3], y); }
        }
        for (const [k, [l, t, r, btm]] of boxes) f.rect(l + 1, t + 1, r - l + cw - 2, btm - t + ch - 2, Object.assign({ fill: soft(colour), stroke: colour, 'stroke-width': 2.25, rx: 0 }, own(`hl:${i}:${k}`)));
      });
      // The values; a result once its cells have pooled; the result again in every cell it is broadcast to.
      const centre = (x, y, text, style, name) => f.text(x + cw / 2, y + ch / 2, text, Object.assign({ 'font-size': valueSize, 'text-anchor': 'middle', 'dominant-baseline': 'middle' }, style, own(name)));
      if (values) {
        const fade = red ? (p >= 1 ? 0 : 1 - clamp(q / 0.45, 0, 1)) : 1;
        if (fade > 0.02) for (let n = 0; n < size; n++) { const [x, y] = at(n); centre(x, y, texts[n], fade < 1 ? { opacity: fade } : null, 't:' + n); }
        const told = clamp((p - 0.55) / 0.45, 0, 1), copies = clamp((spread - 0.35) / 0.65, 0, 1);
        if (red && told > 0.02) groups.forEach((g, gi) => { const [x, y] = home(g.anchor); centre(x, y, totals[gi], { 'font-weight': 700, opacity: told }, 'r:' + gi); });
        if (copies > 0.02) for (let n = 0; n < size; n++) if (anchors[n] !== n) { const [x, y] = at(n); centre(x, y, totals[groupOf[n]], { opacity: copies }, 'b:' + n); }
      }

      // ----- each axis along its edge: its indices, then its name, its length and which axis it is
      const quiet = { 'font-size': 11, fill: 'muted' }, front = slab(0, 0);
      const every = (n, room) => Math.max(1, Math.ceil((width(String(n - 1), quiet) + 4) / Math.max(1, room)));
      const named = (x, y, k, anchor, room) => {
        const spans = names[k] != null ? [[`${str(names[k])} (${shape[k]})`, { 'font-weight': 600 }], [`  axis ${k}`, { fill: 'muted' }]] : [[`axis ${k} (${shape[k]})`, { fill: 'muted' }]];
        const fitted = fit(spans, room, Object.assign({ 'font-size': 12 }, sans), 10);
        f.text(x, y, spans, Object.assign({ 'font-size': fitted.size, 'text-anchor': anchor }, sans));
      };
      for (let c = 0, step = every(C, cw); c < C; c += step) f.text(front[0] + c * cw + cw / 2, front[1] - 6, String(c), Object.assign({ 'text-anchor': 'middle' }, quiet));
      named(front[0] + SW / 2, front[1] - 21, colAxis, 'middle', Math.max(SW + gap - 8, 60));
      if (nd >= 2) {
        for (let r = 0, step = Math.max(1, Math.ceil(13 / ch)); r < R; r += step) f.text(front[0] - 7, front[1] + r * ch + ch / 2, String(r), Object.assign({ 'text-anchor': 'end', 'dominant-baseline': 'middle' }, quiet));
        const tx = front[0] - 7 - rowIndexW - 8, ty = front[1] + SH / 2;
        f.text(tx, ty - (under(rowAxis) ? 3 : -4), title(rowAxis), Object.assign({ 'font-size': 12, 'font-weight': names[rowAxis] != null ? 600 : null, fill: names[rowAxis] != null ? 'ink' : 'muted', 'text-anchor': 'end' }, sans));
        if (under(rowAxis)) f.text(tx, ty + 11, under(rowAxis), Object.assign({ 'font-size': 11, fill: 'muted', 'text-anchor': 'end' }, sans));
      }
      if (nd >= 3) {
        const baseY = gy + BH;
        for (let s = 0; s < S; s++) f.text(slab(0, s)[0] + SW / 2, slab(0, s)[1] + SH + 14, String(s), Object.assign({ 'text-anchor': 'middle' }, quiet));
        named(gx + BW / 2, baseY + 30, slabAxis, 'middle', BW);
      }
      if (nd >= 4) for (let b = 0; b < B; b++) f.text(gx + b * (BW + blockGap), y0 + 13, names[0] != null ? `${str(names[0])} ${b}${b ? '' : `  (axis 0, ${B})`}` : `axis 0: ${b}${b ? '' : ` of ${B}`}`, Object.assign({ 'font-size': 12, 'font-weight': 600 }, sans));
      // The shape, as NumPy prints it; with a reduction, what it does to the shape.
      const note = [['shape ', { fill: 'muted' }], [shapeText(shape), { 'font-weight': 600 }]];
      if (red) {
        note.push([`  →  ${op} over axis ${axes.length === 1 ? axes[0] : `(${axes.join(', ')})`}${keep ? ', keepdims' : ''}  →  `, { fill: 'muted' }], [shapeText(resultShape), { 'font-weight': 600, fill: p >= 0.5 ? 'ink' : 'muted' }]);
        if (spread > 0) note.push(['  →  broadcast to ', { fill: 'muted' }], [shapeText(shape), { 'font-weight': 600 }]);
      }
      const noted = fit(note, Math.max(W, f.width - x0 - 8), Object.assign({ 'font-size': 12 }, sans), 10);
      f.text(x0, y0 + H - 7, note, Object.assign({ 'font-size': noted.size }, sans));

      const cellAt = n => { const [x, y] = home(n); return { x, y, w: cw, h: ch, cx: x + cw / 2, cy: y + ch / 2 }; };
      const indexOf = (args, dims) => { const idx = Array.isArray(args[0]) ? args[0] : args; if (idx.length !== dims.length || idx.some((v, k) => !Number.isInteger(v) || v < 0 || v >= dims[k])) throw new Error(`f.tensor: an index into the shape ${shapeText(dims)} is ${dims.length} whole number${dims.length === 1 ? '' : 's'} within it, not (${idx.join(', ')})`); return idx; };
      return {
        x: x0, y: y0, width: W, height: H, left: x0, top: y0, right: x0 + W, bottom: y0 + H, box: { x: gx, y: gy, width: B * BW + (B - 1) * blockGap, height: BH },
        shape: shape.slice(), cellSize: [cw, ch],
        // A cell's home: cell(i, j, k).
        cell: (...index) => cellAt(ravel(indexOf(index, shape))),
        // The reduction's result, shaped as NumPy would return it, its shape, and where each of its cells is drawn.
        result: red ? nest(groups.map(g => g.value), resultShape) : null, resultShape,
        resultCell: (...index) => {
          if (!red) throw new Error('f.tensor: resultCell is a reduction\'s: give reduce');
          const idx = indexOf(index, resultShape);
          let j = 0;
          return cellAt(ravel(shape.map((_, k) => (reduced(k) ? (keep ? (j++, 0) : 0) : idx[j++]))));
        },
        groups: groups.map(g => ({ index: g.index, color: g.color, value: g.value, cells: g.cells.map(unravel) })),
      };
    };

    const VECTOR_KEYS = ['label', 'stroke', 'stroke-width', 'components', 'labelAt', 'head', 'opacity', 'stroke-dasharray', 'key', 'transition', 'drag'];
    // A vector on axes, from one point to another (from the origin when only one is given).
    f.vector = (ax, from, to, o) => {
      needAxes(ax, 'f.vector');
      if (!Array.isArray(to)) { o = to; to = from; from = [0, 0]; }
      o = o || {};
      said(o, VECTOR_KEYS, 'f.vector');
      const key = keyOf(o, 'vector'), c = o.stroke || 'blue';
      const x1 = ax.x(from[0]), y1 = ax.y(from[1]), x2 = ax.x(to[0]), y2 = ax.y(to[1]);
      if (o.components) {
        f.line(x1, y1, x2, y1, { stroke: c, 'stroke-width': 1.2, 'stroke-dasharray': '4 3', opacity: 0.7 });
        f.line(x2, y1, x2, y2, { stroke: c, 'stroke-width': 1.2, 'stroke-dasharray': '4 3', opacity: 0.7 });
      }
      const style = { stroke: c, 'stroke-width': o['stroke-width'] || 2.5 };
      for (const k of ['head', 'opacity', 'stroke-dasharray']) if (o[k] != null) style[k] = o[k];
      if (Math.hypot(x2 - x1, y2 - y1) < 1) f.circle(x1, y1, 3, { fill: c, stroke: 'none' });
      else f.arrow(x1, y1, x2, y2, Object.assign(style, part(key, o, 'v')));
      if (o.drag) f.circle(x2, y2, 9, { fill: c, 'fill-opacity': 0.01, stroke: 'none', drag: o.drag });
      if (o.label != null) {
        const [ux, uy] = unit(x2 - x1, y2 - y1), mid = o.labelAt === 'middle', style = Object.assign({ 'font-size': 13, 'font-weight': 700, fill: c }, part(key, o, 'l'));
        // Beside its middle (on the side that is up the screen), or just past its tip.
        if (mid) { const up = -ux < 0 || (-ux === 0 && uy > 0) ? 1 : -1; labelBeside((x1 + x2) / 2, (y1 + y2) / 2, uy * up, -ux * up, o.label, style); }
        else f.text(x2 + ux * 12, y2 + uy * 12, o.label, Object.assign(style, { 'text-anchor': Math.abs(ux) < 0.35 ? 'middle' : ux > 0 ? 'start' : 'end', 'dominant-baseline': 'middle' }));
      }
      return { x1, y1, x2, y2, length: Math.hypot(to[0] - from[0], to[1] - from[1]) };
    };

    // Cool to warm in the theme's own hues, every step of it readable on the page (Viridis's dark end isn't, on a dark page).
    const KIT_SCALE = [[0, 'violet'], [0.3, 'blue'], [0.55, 'cyan'], [0.8, 'green'], [1, 'yellow']];
    const FIELD_KEYS = ['step', 'count', 'scale', 'normalize', 'stroke', 'colorscale', 'stroke-width', 'opacity'];
    // A field of arrows: fn(x, y) gives [u, v] at each point of a grid on the axes.
    f.vectorField = (fn, ax, o) => {
      needAxes(ax, 'f.vectorField');
      o = o || {};
      said(o, FIELD_KEYS, 'f.vectorField');
      const [L, T, R, B] = ax.box, [x0, x1] = ax.xRange, [y0, y1] = ax.yRange;
      const nx = o.count ? [].concat(o.count)[0] : o.step ? Math.round(Math.abs(x1 - x0) / o.step) + 1 : clamp(Math.round((R - L) / 34), 3, 28);
      const ny = o.count ? [].concat(o.count)[1] ?? nx : o.step ? Math.round(Math.abs(y1 - y0) / o.step) + 1 : clamp(Math.round((B - T) / 34), 3, 28);
      const sx = (R - L) / Math.max(1, nx), sy = (B - T) / Math.max(1, ny), room = Math.min(sx, sy) * 0.82;
      const arrows = [];
      let longest = 0;
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
        // Points inset from the edges, so no arrow hangs out of the axes.
        const x = x0 + (x1 - x0) * (i + 0.5) / nx, y = y0 + (y1 - y0) * (j + 0.5) / ny, v = fn(x, y);
        if (!v || !isFinite(v[0]) || !isFinite(v[1])) continue;
        // On the drawing: the axes' units to pixels (y grows downwards there).
        const u = v[0] * Math.abs(ax.x(1) - ax.x(0)), w = -v[1] * Math.abs(ax.y(1) - ax.y(0)) * Math.sign(ax.y(0) - ax.y(1) || 1), m = Math.hypot(v[0], v[1]), len = Math.hypot(u, w);
        longest = Math.max(longest, len);
        arrows.push([ax.x(x), ax.y(y), u, w, m, len]);
      }
      const top = Math.max(...arrows.map(a => a[4]), 1e-12), scale = o.colorscale || !o.stroke ? f.scale(o.colorscale === true || !o.colorscale ? KIT_SCALE : o.colorscale, [0, top]) : null;
      const k = o.scale != null ? +o.scale : longest > 0 ? room / longest : 0, sw = o['stroke-width'] || 1.6;
      for (const [px, py, u, w, m, len] of arrows) {
        const c = scale ? scale(m) : o.stroke || 'blue', l = o.normalize ? room * 0.8 : len * k;
        if (l < 2.5) { f.circle(px, py, 1.3, { fill: c, stroke: 'none' }); continue; }
        const dx = u / len * l / 2, dy = w / len * l / 2;
        f.arrow(px - dx, py - dy, px + dx, py + dy, { stroke: c, 'stroke-width': sw, head: Math.min(7, l * 0.42), opacity: o.opacity ?? null });
      }
      return { max: top, scale: k, count: [nx, ny] };
    };

    const GRID2D_KEYS = ['matrix', 'step', 'stroke', 'stroke-width', 'axes', 'basis', 'opacity', 'key', 'transition'];
    // A coordinate grid on axes, moved by a 2 × 2 matrix [[a, b], [c, d]]: (x, y) goes to (ax + by, cx + dy).
    f.grid2d = (ax, o) => {
      needAxes(ax, 'f.grid2d');
      o = o || {};
      said(o, GRID2D_KEYS, 'f.grid2d');
      const m = o.matrix || [[1, 0], [0, 1]];
      if (!Array.isArray(m) || m.length !== 2 || !m.every(r => Array.isArray(r) && r.length === 2 && r.every(v => typeof v === 'number' && v === v))) throw new Error('f.grid2d\'s matrix is [[a, b], [c, d]]');
      const key = keyOf(o, 'grid2d'), [[a, b], [c, d]] = m, det = a * d - b * c, step = o.step || 1, stroke = o.stroke || 'blue';
      const apply = p => [a * p[0] + b * p[1], c * p[0] + d * p[1]];
      const [x0, x1] = ax.xRange, [y0, y1] = ax.yRange, box = [Math.min(ax.box[0], ax.box[2]), Math.min(ax.box[1], ax.box[3]), Math.max(ax.box[0], ax.box[2]), Math.max(ax.box[1], ax.box[3])];
      // How far the grid must run to cover the axes once it is moved: the corners of the axes, taken back through the matrix.
      const reach = Math.max(Math.abs(x0), Math.abs(x1), Math.abs(y0), Math.abs(y1));
      let N = Math.ceil(reach / step) + 1;
      if (Math.abs(det) > 1e-9) { const back = p => [(d * p[0] - b * p[1]) / det, (-c * p[0] + a * p[1]) / det]; N = Math.ceil(Math.max(...[[x0, y0], [x0, y1], [x1, y0], [x1, y1]].flatMap(p => back(p).map(Math.abs))) / step) + 1; }
      N = Math.min(N, 60);
      const seg = (p, q, style, name) => {
        const P = apply(p), Q = apply(q), cut = clipSegment(ax.x(P[0]), ax.y(P[1]), ax.x(Q[0]), ax.y(Q[1]), box);
        // Keyed lines stay in the list (clear when out of view), so each has its partner in the next draw.
        if (cut) f.line(cut[0], cut[1], cut[2], cut[3], Object.assign(style, part(key, o, name)));
        else if (key != null) f.line(ax.x(P[0]), ax.y(P[1]), ax.x(Q[0]), ax.y(Q[1]), Object.assign(style, { opacity: 0 }, part(key, o, name)));
      };
      const far = N * step;
      for (let k = -N; k <= N; k++) {
        if (k === 0 && o.axes !== false) continue;
        const thin = { stroke, 'stroke-width': o['stroke-width'] || 1, opacity: o.opacity ?? 0.45 };
        seg([k * step, -far], [k * step, far], Object.assign({}, thin), 'x' + k);
        seg([-far, k * step], [far, k * step], Object.assign({}, thin), 'y' + k);
      }
      if (o.axes !== false) { seg([0, -far], [0, far], { stroke, 'stroke-width': 2, opacity: 0.9 }, 'x0'); seg([-far, 0], [far, 0], { stroke, 'stroke-width': 2, opacity: 0.9 }, 'y0'); }
      if (o.basis) {
        const i = apply([1, 0]), j = apply([0, 1]);
        f.arrow(ax.x(0), ax.y(0), ax.x(i[0]), ax.y(i[1]), Object.assign({ stroke: 'green', 'stroke-width': 3 }, part(key, o, 'i')));
        f.arrow(ax.x(0), ax.y(0), ax.x(j[0]), ax.y(j[1]), Object.assign({ stroke: 'red', 'stroke-width': 3 }, part(key, o, 'j')));
      }
      return { apply, det, point: p => { const q = apply(p); return [ax.x(q[0]), ax.y(q[1])]; } };
    };

    const CONTOUR_KEYS = ['stroke', 'colorscale', 'stroke-width', 'labels', 'samples', 'opacity', 'stroke-dasharray'];
    // Level lines of fn(x, y) on axes, by marching squares. `levels`: how many, or their values.
    f.contour = (fn, ax, levels, o) => {
      needAxes(ax, 'f.contour');
      if (levels != null && typeof levels === 'object' && !Array.isArray(levels)) { o = levels; levels = null; }
      o = o || {};
      said(o, CONTOUR_KEYS, 'f.contour');
      const [x0, x1] = ax.xRange, [y0, y1] = ax.yRange, nx = clamp(Math.round(o.samples || 64), 4, 240), ny = clamp(Math.round(nx * Math.abs((ax.box[3] - ax.box[1]) / ((ax.box[2] - ax.box[0]) || 1))), 4, 240);
      const z = new Float64Array((nx + 1) * (ny + 1));
      let lo = Infinity, hi = -Infinity;
      for (let j = 0; j <= ny; j++) for (let i = 0; i <= nx; i++) { const v = +fn(x0 + (x1 - x0) * i / nx, y0 + (y1 - y0) * j / ny); z[j * (nx + 1) + i] = v; if (isFinite(v)) { lo = Math.min(lo, v); hi = Math.max(hi, v); } }
      if (!(hi > lo)) return { levels: [], min: lo, max: hi };
      const list = Array.isArray(levels) ? levels.slice() : (() => { const n = Math.max(1, Math.round(levels == null ? 8 : +levels)), step = niceStep(hi - lo, n); return range(lo, hi, step).filter(v => v > lo && v < hi); })();
      // A colour per level by its rank among them, so levels bunched at one end are still told apart.
      const ranked = list.slice().sort((a, b) => a - b), ramp = o.stroke ? null : f.scale(o.colorscale || KIT_SCALE, [0, Math.max(1, ranked.length - 1)]);
      const scale = o.stroke ? () => o.stroke : level => { let k = 0; while (k < ranked.length - 1 && ranked[k + 1] <= level) k++; return ramp(k); };
      const X = i => ax.x(x0 + (x1 - x0) * i / nx), Y = j => ax.y(y0 + (y1 - y0) * j / ny);
      const out = [];
      for (const level of list) {
        // Each square's crossings, joined end to end into lines.
        const segments = [];
        for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
          const a = z[j * (nx + 1) + i], b = z[j * (nx + 1) + i + 1], c = z[(j + 1) * (nx + 1) + i + 1], d = z[(j + 1) * (nx + 1) + i];
          if (!isFinite(a) || !isFinite(b) || !isFinite(c) || !isFinite(d)) continue;
          const code = (a > level ? 1 : 0) | (b > level ? 2 : 0) | (c > level ? 4 : 0) | (d > level ? 8 : 0);
          if (code === 0 || code === 15) continue;
          const t = (p, q) => (level - p) / (q - p);
          const top = [i + t(a, b), j], right = [i + 1, j + t(b, c)], bottom = [i + t(d, c), j + 1], left = [i, j + t(a, d)];
          const add = (p, q) => segments.push([p, q]);
          switch (code) {
            case 1: case 14: add(left, top); break;
            case 2: case 13: add(top, right); break;
            case 3: case 12: add(left, right); break;
            case 4: case 11: add(right, bottom); break;
            case 6: case 9: add(top, bottom); break;
            case 7: case 8: add(left, bottom); break;
            // A saddle: which pairs join is read from the square's middle.
            case 5: if ((a + b + c + d) / 4 > level) { add(left, bottom); add(top, right); } else { add(left, top); add(right, bottom); } break;
            case 10: if ((a + b + c + d) / 4 > level) { add(left, top); add(right, bottom); } else { add(left, bottom); add(top, right); } break;
          }
        }
        if (!segments.length) continue;
        const id = p => Math.round(p[0] * 4096) + ':' + Math.round(p[1] * 4096), ends = new Map();
        segments.forEach((s, k) => { for (const p of s) { const e = ends.get(id(p)); if (e) e.push(k); else ends.set(id(p), [k]); } });
        const used = new Uint8Array(segments.length), lines = [];
        const grow = (line, tail) => {
          for (;;) {
            const p = tail ? line[line.length - 1] : line[0], next = (ends.get(id(p)) || []).find(k => !used[k]);
            if (next == null) return;
            used[next] = 1;
            const [s, e] = segments[next], other = id(s) === id(p) ? e : s;
            if (tail) line.push(other); else line.unshift(other);
          }
        };
        segments.forEach((s, k) => { if (used[k]) return; used[k] = 1; const line = [s[0], s[1]]; grow(line, true); grow(line, false); lines.push(line); });
        const c = scale(level);
        const d = lines.map(line => line.map((p, i) => (i ? 'L' : 'M') + r1(X(p[0])) + ',' + r1(Y(p[1]))).join('')).join('');
        f.path(d, { stroke: c, 'stroke-width': o['stroke-width'] || 1.6, opacity: o.opacity ?? null, 'stroke-dasharray': o['stroke-dasharray'] || null, 'stroke-linejoin': 'round' });
        if (o.labels) {
          const longest = lines.reduce((m, l) => l.length > m.length ? l : m, lines[0]), p = longest[Math.floor(longest.length / 2)], text = f.num(level, 4), tw = width(text, { 'font-size': 10 });
          const lx = clamp(X(p[0]), Math.min(ax.box[0], ax.box[2]) + tw / 2 + 4, Math.max(ax.box[0], ax.box[2]) - tw / 2 - 4), ly = clamp(Y(p[1]), Math.min(ax.box[1], ax.box[3]) + 9, Math.max(ax.box[1], ax.box[3]) - 9);
          f.rect(lx - tw / 2 - 3, ly - 7, tw + 6, 14, { fill: 'card', stroke: 'none', rx: 3, opacity: 0.85 });
          f.text(lx, ly, text, { 'font-size': 10, fill: c, 'text-anchor': 'middle', 'dominant-baseline': 'middle' });
        }
        out.push({ level, lines: lines.length });
      }
      return { levels: out.map(l => l.level), min: lo, max: hi, scale };
    };

    const AREA_KEYS = ['fill', 'stroke', 'stroke-width', 'baseline', 'samples', 'opacity', 'key', 'transition'];
    // The region under y = fn(x) between two xs (down to 0, or to `baseline`: a number or another function). Gives its area.
    f.area = (fn, ax, from, to, o) => {
      needAxes(ax, 'f.area');
      o = o || {};
      said(o, AREA_KEYS, 'f.area');
      const [x0, x1] = ax.xRange, a = from == null ? x0 : Math.max(Math.min(x0, x1), +from), b = to == null ? x1 : Math.min(Math.max(x0, x1), +to);
      const base = typeof o.baseline === 'function' ? o.baseline : () => +o.baseline || 0, n = Math.max(2, Math.round(o.samples || 120)), key = keyOf(o, 'area');
      const [lo, hi] = [Math.min(...ax.yRange), Math.max(...ax.yRange)], inside = v => clamp(v, lo, hi), top = [], bottom = [];
      let area = 0, last = null;
      for (let i = 0; i <= n; i++) {
        const x = a + (b - a) * i / n, y = fn(x), g = base(x);
        if (!isFinite(y) || !isFinite(g)) continue;
        if (last) area += (x - last[0]) * ((y - g) + last[1]) / 2;
        last = [x, y - g];
        top.push([ax.x(x), ax.y(inside(y))]); bottom.push([ax.x(x), ax.y(inside(g))]);
      }
      if (top.length < 2 || !(b > a)) return { value: 0, from: a, to: b };
      const d = top.map((p, i) => (i ? 'L' : 'M') + r1(p[0]) + ',' + r1(p[1])).join('') + bottom.reverse().map(p => 'L' + r1(p[0]) + ',' + r1(p[1])).join('') + 'Z';
      f.path(d, Object.assign({ fill: o.fill || 'blue/25', stroke: o.stroke || 'none', 'stroke-width': o['stroke-width'] || 1.5, opacity: o.opacity ?? null }, part(key, o, 'a')));
      return { value: area, from: a, to: b };
    };

    // A curve [x(t), y(t)] for t across [t0, t1], on axes; styled as f.curve.
    f.parametric = (fn, domain, ax, s, samples) => {
      needAxes(ax, 'f.parametric');
      if (!Array.isArray(domain) || domain.length !== 2) throw new Error('f.parametric takes fn(t) -> [x, y], t\'s range and the axes: f.parametric(t => [Math.cos(t), Math.sin(t)], [0, 2 * Math.PI], ax)');
      const n = Math.max(2, Math.round(samples || 240));
      let d = '', open = false;
      for (let i = 0; i <= n; i++) {
        const p = fn(domain[0] + (domain[1] - domain[0]) * i / n);
        if (!p || !isFinite(p[0]) || !isFinite(p[1])) { open = false; continue; }
        d += (open ? 'L' : 'M') + r1(ax.x(p[0])) + ',' + r1(ax.y(p[1]));
        open = true;
      }
      return f.path(d, Object.assign({ stroke: 'violet', 'stroke-width': 2.5, 'stroke-linejoin': 'round' }, s));
    };

    const POLAR_KEYS = ['cx', 'cy', 'r', 'max', 'rings', 'spokes', 'labels', 'stroke', 'font-size'];
    // A polar grid: rings and spokes, angles as in maths (anticlockwise from the right, in radians). Gives its mapping, and curve(fn) for r = fn(θ).
    f.polar = o => {
      o = o || {};
      said(o, POLAR_KEYS, 'f.polar');
      const labels = o.labels == null ? 'degrees' : o.labels, size = o['font-size'] || 11, edge = labels ? 28 : 8;
      const cx = o.cx == null ? f.width / 2 : +o.cx, cy = o.cy == null ? f.height / 2 : +o.cy, r = o.r == null ? Math.max(10, Math.min(f.width, f.height) / 2 - edge) : +o.r, max = o.max == null ? 1 : +o.max;
      const rings = Math.max(1, Math.round(o.rings == null ? 4 : o.rings)), spokes = Math.max(0, Math.round(o.spokes == null ? 12 : o.spokes)), stroke = o.stroke || 'line';
      const point = (theta, radius) => [cx + radius / max * r * Math.cos(theta), cy - radius / max * r * Math.sin(theta)];
      for (let i = 1; i <= rings; i++) f.circle(cx, cy, r * i / rings, { fill: 'none', stroke: i === rings ? 'faint' : stroke, 'stroke-width': 1 });
      for (let i = 0; i < spokes; i++) { const [x, y] = point(i / spokes * TAU, max); f.line(cx, cy, x, y, { stroke, 'stroke-width': 1 }); }
      if (labels) {
        const pi = (n, dn) => { const g = (a, b) => b ? g(b, a % b) : a, k = g(n, dn), p = n / k, q = dn / k; return p === 0 ? '0' : (p === 1 ? '' : p) + 'π' + (q === 1 ? '' : '/' + q); };
        for (let i = 0; i < spokes; i++) {
          const a = i / spokes * TAU, [x, y] = [cx + (r + 13) * Math.cos(a), cy - (r + 13) * Math.sin(a)];
          f.text(x, y, labels === 'radians' ? pi(2 * i, spokes) : f.num(i / spokes * 360, 1) + '°', { 'font-size': size, fill: 'muted', 'text-anchor': 'middle', 'dominant-baseline': 'middle' });
        }
        for (let i = 1; i <= rings; i++) f.text(cx + r * i / rings - 3, cy - 4, f.num(max * i / rings), { 'font-size': size, fill: 'muted', 'text-anchor': 'end' });
      }
      return {
        cx, cy, r, max, point,
        angle: (x, y) => { const a = Math.atan2(cy - y, x - cx); return a < 0 ? a + TAU : a; },
        radius: (x, y) => Math.hypot(x - cx, y - cy) / r * max,
        // r = fn(θ), θ from 0 round once (or across `domain`).
        curve(fn, s, domain, samples) {
          const [t0, t1] = domain || [0, TAU], n = Math.max(8, Math.round(samples || 360));
          let d = '', open = false;
          for (let i = 0; i <= n; i++) {
            const t = t0 + (t1 - t0) * i / n, v = fn(t);
            if (!isFinite(v)) { open = false; continue; }
            const [x, y] = point(t, v);
            d += (open ? 'L' : 'M') + r1(x) + ',' + r1(y);
            open = true;
          }
          return f.path(d, Object.assign({ stroke: 'violet', 'stroke-width': 2.5, 'stroke-linejoin': 'round' }, s));
        },
      };
    };

    // ---------- geometry marks (points as [x, y], in the drawing's coordinates) ----------
    const pt = (p, what) => { if (!Array.isArray(p) || p.length < 2 || !isFinite(p[0]) || !isFinite(p[1])) throw new Error(`${what} takes points as [x, y]`); return p; };
    // The canvas's arc(x, y, radius, startAngle, endAngle, counterclockwise): radians, clockwise on the screen from the right.
    const arcPath = (cx, cy, r, a0, a1, ccw) => {
      let sweep = ccw ? a0 - a1 : a1 - a0;
      sweep = ((sweep % TAU) + TAU) % TAU;
      if (sweep < 1e-9 && Math.abs(a1 - a0) > 1e-9) sweep = TAU;
      const p = a => [cx + r * Math.cos(a), cy + r * Math.sin(a)], [x1, y1] = p(a0);
      if (sweep >= TAU - 1e-9) { const [xm, ym] = p(a0 + Math.PI); return `M${r2(x1)},${r2(y1)} A${r2(r)},${r2(r)} 0 1 ${ccw ? 0 : 1} ${r2(xm)},${r2(ym)} A${r2(r)},${r2(r)} 0 1 ${ccw ? 0 : 1} ${r2(x1)},${r2(y1)}`; }
      const [x2, y2] = p(ccw ? a0 - sweep : a0 + sweep);
      return `M${r2(x1)},${r2(y1)} A${r2(r)},${r2(r)} 0 ${sweep > Math.PI ? 1 : 0} ${ccw ? 0 : 1} ${r2(x2)},${r2(y2)}`;
    };
    f.arc = (cx, cy, r, start, end, s) => {
      if (![cx, cy, r, start, end].every(v => typeof v === 'number' && v === v)) throw new Error('f.arc is the canvas\'s arc: f.arc(x, y, radius, startAngle, endAngle, { counterclockwise }), angles in radians, clockwise from the right');
      const style = Object.assign({}, typeof s === 'boolean' ? { counterclockwise: s } : s), ccw = !!(style.counterclockwise ?? style.anticlockwise);
      delete style.counterclockwise; delete style.anticlockwise;
      return f.path(arcPath(cx, cy, r, start, end, ccw), style);
    };
    const ANGLE_KEYS = ['r', 'label', 'fill', 'stroke', 'stroke-width', 'reflex', 'square', 'font-size', 'key', 'transition'];
    // The angle at `vertex` between the rays to a and b: an arc with its label (the smaller angle, unless `reflex`).
    f.angle = (vertex, a, b, o) => {
      pt(vertex, 'f.angle'); pt(a, 'f.angle'); pt(b, 'f.angle');
      o = o || {};
      said(o, ANGLE_KEYS, 'f.angle');
      const key = keyOf(o, 'angle'), a0 = Math.atan2(a[1] - vertex[1], a[0] - vertex[0]), a1 = Math.atan2(b[1] - vertex[1], b[0] - vertex[0]);
      // Clockwise on the screen from a to b, in [0, 2π).
      let turn = ((a1 - a0) % TAU + TAU) % TAU;
      const clockwise = (turn <= Math.PI) !== !!o.reflex, size = clockwise ? turn : TAU - turn, c = o.stroke || 'orange', r = o.r || 26;
      const out = { radians: size, degrees: size * 180 / Math.PI };
      if (Math.abs(out.degrees - 90) < 0.5 && o.square !== false && !o.reflex) { f.rightAngle(vertex, a, b, { size: Math.min(14, r * 0.55), stroke: c, key: key == null ? undefined : key + ':sq', transition: o.transition }); }
      else {
        const d = arcPath(vertex[0], vertex[1], r, a0, a1, !clockwise);
        f.path(`M${r2(vertex[0])},${r2(vertex[1])} L${d.slice(1)} Z`, Object.assign({ fill: o.fill || c + '/22', stroke: 'none' }, part(key, o, 'f')));
        f.path(d, Object.assign({ stroke: c, 'stroke-width': o['stroke-width'] || 2 }, part(key, o, 'a')));
      }
      const mid = a0 + (clockwise ? 1 : -1) * size / 2, far = r + 8 + (o.label != null ? width(str(o.label), { 'font-size': o['font-size'] || 13 }) / 2 * Math.abs(Math.cos(mid)) + 6 * Math.abs(Math.sin(mid)) : 0);
      out.at = [vertex[0] + far * Math.cos(mid), vertex[1] + far * Math.sin(mid)];
      if (o.label != null) f.text(out.at[0], out.at[1], o.label, Object.assign({ 'font-size': o['font-size'] || 13, 'font-weight': 600, fill: c, 'text-anchor': 'middle', 'dominant-baseline': 'middle' }, part(key, o, 'l')));
      return out;
    };
    // The small square that marks a right angle at `vertex`, along the rays to a and b.
    f.rightAngle = (vertex, a, b, o) => {
      pt(vertex, 'f.rightAngle'); pt(a, 'f.rightAngle'); pt(b, 'f.rightAngle');
      o = o || {};
      said(o, ['size', 'stroke', 'stroke-width', 'key', 'transition'], 'f.rightAngle');
      const s = o.size || 12, [ux, uy] = unit(a[0] - vertex[0], a[1] - vertex[1]), [wx, wy] = unit(b[0] - vertex[0], b[1] - vertex[1]);
      return f.polyline([[vertex[0] + ux * s, vertex[1] + uy * s], [vertex[0] + (ux + wx) * s, vertex[1] + (uy + wy) * s], [vertex[0] + wx * s, vertex[1] + wy * s]], Object.assign({ stroke: o.stroke || 'muted', 'stroke-width': o['stroke-width'] || 1.5 }, o.key != null ? { key: o.key, transition: o.transition } : null));
    };
    // Which side of the way from → to a mark sits on: 'left' or 'right' of it (as walked), or towards 'above' or 'below' on the screen.
    function sideOf(from, to, side, fallback) {
      const [ux, uy] = unit(to[0] - from[0], to[1] - from[1]);
      let n = [uy, -ux];   // to the left of the direction of travel, on a screen whose y grows downwards
      const s = side == null ? fallback : side;
      if (s === 'right') n = [-uy, ux];
      else if (s === 'above') { if (n[1] > 1e-9 || (Math.abs(n[1]) <= 1e-9 && n[0] > 0)) n = [-n[0], -n[1]]; }
      else if (s === 'below') { if (n[1] < -1e-9 || (Math.abs(n[1]) <= 1e-9 && n[0] < 0)) n = [-n[0], -n[1]]; }
      else if (s !== 'left') kit.problem(`side "${s}" isn't left, right, above or below`);
      return [ux, uy, n[0], n[1]];
    }
    const labelBeside = (x, y, nx, ny, text, style) => {
      const size = style['font-size'] || 12, w = width(str(text), style), d = w / 2 * Math.abs(nx) + size * 0.55 * Math.abs(ny) + 5;
      f.text(x + nx * d, y + ny * d, text, Object.assign({ 'text-anchor': 'middle', 'dominant-baseline': 'middle' }, style));
      return [x + nx * d, y + ny * d];
    };
    const BRACE_KEYS = ['label', 'side', 'depth', 'gap', 'stroke', 'stroke-width', 'font-size', 'fill', 'key', 'transition'];
    // A curly brace along the span from → to, with a label at its point.
    f.brace = (from, to, o) => {
      pt(from, 'f.brace'); pt(to, 'f.brace');
      o = o || {};
      said(o, BRACE_KEYS, 'f.brace');
      const key = keyOf(o, 'brace'), [ux, uy, nx, ny] = sideOf(from, to, o.side, 'above'), h = o.depth || 10, gap = o.gap ?? 5, L = Math.hypot(to[0] - from[0], to[1] - from[1]), q = Math.min(h, L / 4);
      // Along the span (s) and away from it (t).
      const P = (s, t) => [r1(from[0] + ux * s + nx * (gap + t)), r1(from[1] + uy * s + ny * (gap + t))];
      const d = `M${P(0, 0)} Q${P(0, h / 2)} ${P(q, h / 2)} L${P(L / 2 - q, h / 2)} Q${P(L / 2, h / 2)} ${P(L / 2, h)} Q${P(L / 2, h / 2)} ${P(L / 2 + q, h / 2)} L${P(L - q, h / 2)} Q${P(L, h / 2)} ${P(L, 0)}`;
      const c = o.stroke || 'muted';
      f.path(d, Object.assign({ stroke: c, 'stroke-width': o['stroke-width'] || 1.8, 'stroke-linejoin': 'round', 'stroke-linecap': 'round' }, part(key, o, 'b')));
      const tip = [from[0] + ux * L / 2 + nx * (gap + h), from[1] + uy * L / 2 + ny * (gap + h)];
      const at = o.label != null ? labelBeside(tip[0], tip[1], nx, ny, o.label, Object.assign({ 'font-size': o['font-size'] || 12, 'font-weight': 600, fill: o.fill || (c === 'muted' ? 'ink' : c) }, part(key, o, 'l'))) : tip;
      return { tip, at };
    };
    const DIMENSION_KEYS = ['label', 'side', 'offset', 'stroke', 'stroke-width', 'arrows', 'font-size', 'fill', 'key', 'transition'];
    // A measured span: a line beside from → to with its ends marked and the measure written on it.
    f.dimension = (from, to, o) => {
      pt(from, 'f.dimension'); pt(to, 'f.dimension');
      o = o || {};
      said(o, DIMENSION_KEYS, 'f.dimension');
      const key = keyOf(o, 'dimension'), [ux, uy, nx, ny] = sideOf(from, to, o.side, 'above'), off = o.offset == null ? 16 : +o.offset, c = o.stroke || 'muted', sw = o['stroke-width'] || 1.4;
      const a = [from[0] + nx * off, from[1] + ny * off], b = [to[0] + nx * off, to[1] + ny * off], L = Math.hypot(b[0] - a[0], b[1] - a[1]);
      // Witness lines from the ends out past the measure's line.
      for (const [p, q, name] of [[from, a, 'w0'], [to, b, 'w1']]) f.line(p[0] + nx * 3, p[1] + ny * 3, q[0] + nx * 5, q[1] + ny * 5, Object.assign({ stroke: c, 'stroke-width': 1, opacity: 0.7 }, part(key, o, name)));
      const ends = o.arrows === false ? { 'marker-start': 'bar', 'marker-end': 'bar' } : { 'marker-start': 'arrow', 'marker-end': 'arrow' };
      const text = o.label == null ? null : str(o.label), size = o['font-size'] || 12, tw = text == null ? 0 : width(text, { 'font-size': size });
      const style = { stroke: c, 'stroke-width': sw };
      // The label sits in a break in the line when the line is long enough, else beside it.
      if (text != null && tw + 44 < L && Math.abs(uy) < 0.3) {
        const half = tw / 2 + 6, m = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
        f.line(m[0] - ux * half, m[1] - uy * half, a[0], a[1], Object.assign({ 'marker-end': ends['marker-start'] }, style, part(key, o, 'd0')));
        f.line(m[0] + ux * half, m[1] + uy * half, b[0], b[1], Object.assign({ 'marker-end': ends['marker-end'] }, style, part(key, o, 'd1')));
        f.text(m[0], m[1], text, Object.assign({ 'font-size': size, fill: o.fill || 'ink', 'text-anchor': 'middle', 'dominant-baseline': 'middle' }, part(key, o, 'l')));
      } else {
        f.line(a[0], a[1], b[0], b[1], Object.assign(ends, style, part(key, o, 'd0')));
        if (text != null) labelBeside((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, nx, ny, text, Object.assign({ 'font-size': size, fill: o.fill || 'ink' }, part(key, o, 'l')));
      }
      return { x1: a[0], y1: a[1], x2: b[0], y2: b[1], length: Math.hypot(to[0] - from[0], to[1] - from[1]) };
    };
    // Tick marks across a segment's middle: equal lengths carry the same count.
    f.tick = (from, to, o) => {
      pt(from, 'f.tick'); pt(to, 'f.tick');
      o = typeof o === 'number' ? { count: o } : o || {};
      said(o, ['count', 'size', 'gap', 'at', 'stroke', 'stroke-width', 'key', 'transition'], 'f.tick');
      const key = keyOf(o, 'tick'), [ux, uy] = unit(to[0] - from[0], to[1] - from[1]), n = Math.max(1, Math.round(o.count || 1)), size = o.size || 9, gap = o.gap || 4, at = o.at == null ? 0.5 : +o.at;
      const mx = from[0] + (to[0] - from[0]) * at, my = from[1] + (to[1] - from[1]) * at;
      return f.group(() => { for (let i = 0; i < n; i++) { const s = (i - (n - 1) / 2) * gap, x = mx + ux * s, y = my + uy * s; f.line(x - uy * size / 2, y + ux * size / 2, x + uy * size / 2, y - ux * size / 2, Object.assign({ stroke: o.stroke || 'muted', 'stroke-width': o['stroke-width'] || 1.8, 'stroke-linecap': 'round' }, part(key, o, 't' + i))); } });
    };

    // ---------- data structures and machines ----------
    // An item of a list as { value, … }, and what names it across draws (its own `key` or `id`, else its place).
    const item = v => v != null && typeof v === 'object' && !Array.isArray(v) ? v : { value: v };
    const nameOf = (it, i) => it.key ?? it.id ?? i;
    const marked = (highlight, i) => highlight == null ? null : Array.isArray(highlight) ? (highlight.includes(i) ? 'blue' : null) : typeof highlight === 'object' ? highlight[i] || null : highlight === i ? 'blue' : null;
    const pointerList = pointers => !pointers ? [] : Array.isArray(pointers) ? pointers.map(p => Object.assign({}, p, { at: p.at ?? p.index ?? p.i })) : Object.entries(pointers).map(([label, at]) => ({ label, at }));

    const CELLS_KEYS = ['x', 'y', 'cell', 'gap', 'indices', 'start', 'pointers', 'ranges', 'highlight', 'direction', 'label', 'font-size', 'key', 'transition'];
    // An array or a stretch of memory: cells with their indices, pointers under them and ranges over them.
    f.cells = (values, o) => {
      o = o || {};
      if (!Array.isArray(values)) throw new Error('f.cells takes an array of values: f.cells([3, 1, 4], { pointers: { i: 0 } })');
      said(o, CELLS_KEYS, 'f.cells');
      const key = keyOf(o, 'cells'), own = name => part(key, o, name), items = values.map(item), n = items.length, size = o['font-size'] || 15;
      const texts = items.map(it => str(it.value ?? it.text ?? it.label)), column = o.direction === 'column', gap = o.gap == null ? 0 : +o.gap;
      const [cw, ch] = Array.isArray(o.cell) ? o.cell : [o.cell || Math.max(42, Math.ceil(Math.max(0, ...texts.map(t => width(t, { 'font-size': size })))) + 20), o.cell || 40];
      const W = column ? cw : n * cw + Math.max(0, n - 1) * gap, H = column ? n * ch + Math.max(0, n - 1) * gap : ch;
      const pointers = pointerList(o.pointers), ranges = o.ranges || [], indices = o.indices == null ? true : o.indices, lead = o.label != null ? width(str(o.label), { 'font-size': 13 }) + 12 : 0;
      const above = (ranges.length ? 24 : 0) + (indices === 'above' ? 16 : 0) + (pointers.some(p => p.side === 'above') ? 34 : 0), below = (indices && indices !== 'above' && !column ? 16 : 0) + (pointers.some(p => p.side !== 'above') ? 36 : 0);
      const x = o.x != null ? +o.x : Math.round((f.width - W + lead) / 2), y = o.y != null ? +o.y : Math.round((f.height - H + above - below) / 2);
      const cell = i => { const cx = column ? x : x + i * (cw + gap), cy = column ? y + i * (ch + gap) : y; return { x: cx, y: cy, w: cw, h: ch, cx: cx + cw / 2, cy: cy + ch / 2 }; };
      if (o.label != null) f.text(x - 12, y + (column ? ch : H) / 2, str(o.label), { 'font-size': 13, fill: 'muted', 'text-anchor': 'end', 'dominant-baseline': 'middle' });
      if (!n) { f.rect(x, y, cw, ch, { 'stroke-dasharray': '4 4', fill: 'none', rx: gap ? 6 : 0 }); centred(x + cw / 2, y + ch / 2, 'empty', cw - 6, { 'font-size': 11, fill: 'muted' }); }
      const lit = i => items[i].stroke || marked(o.highlight, i);
      // Every box, then the highlighted ones again on top: a highlight's outline isn't covered by its neighbours.
      items.forEach((it, i) => { const c = cell(i); f.rect(c.x, c.y, cw, ch, Object.assign({ rx: gap ? 6 : 0, fill: it.fill || 'raised' }, own('c:' + nameOf(it, i)))); });
      items.forEach((it, i) => { const c = cell(i), colour = lit(i); if (colour) f.rect(c.x, c.y, cw, ch, Object.assign({ rx: gap ? 6 : 0, fill: it.fill || soft(colour), stroke: colour, 'stroke-width': 2.5 }, own('h:' + nameOf(it, i)))); });
      items.forEach((it, i) => {
        const c = cell(i), fitted = fit(texts[i], cw - 8, { 'font-size': size });
        f.text(c.cx, c.cy, fitted.content, Object.assign({ 'font-size': fitted.size, 'text-anchor': 'middle', 'dominant-baseline': 'middle', fill: it.color || 'ink', 'font-weight': lit(i) ? 700 : null }, own('t:' + nameOf(it, i))));
        if (indices) {
          const text = str((o.start || 0) + i);
          if (column) f.text(c.x - 8, c.cy, text, { 'font-size': 11, fill: 'muted', 'text-anchor': 'end', 'dominant-baseline': 'middle' });
          else f.text(c.cx, indices === 'above' ? c.y - 6 : c.y + ch + 13, text, { 'font-size': 11, fill: 'muted', 'text-anchor': 'middle' });
        }
      });
      // Ranges: a bracket over the cells from..to, with its label.
      ranges.forEach((r, i) => {
        const a = cell(clamp(r.from ?? 0, 0, Math.max(0, n - 1))), b = cell(clamp(r.to ?? n - 1, 0, Math.max(0, n - 1))), c = r.color || 'violet', top = y - (indices === 'above' ? 22 : 8);
        f.polyline([[a.x + 3, top], [a.x + 3, top - 6], [b.x + cw - 3, top - 6], [b.x + cw - 3, top]], Object.assign({ stroke: c, 'stroke-width': 1.8, 'stroke-linejoin': 'round' }, own('r' + (r.key ?? i))));
        if (r.label != null) centred((a.x + b.x + cw) / 2, top - 15, str(r.label), Math.max(60, b.x + cw - a.x + 40), Object.assign({ 'font-size': 12, 'font-weight': 600, fill: c }, own('rl' + (r.key ?? i))));
      });
      // Pointers: an arrow at a cell with its name; several at one cell stack their names.
      const stacked = new Map();
      pointers.forEach((p, k) => {
        if (p.at == null || !(p.at >= 0) || p.at >= Math.max(1, n)) return;
        const c = cell(p.at), up = p.side === 'above', colour = p.color || 'orange', slot = `${p.at}:${up}`, level = stacked.get(slot) || 0, id = p.key ?? p.label ?? k;
        stacked.set(slot, level + 1);
        if (column) {
          const px = c.x + cw + 8;
          if (!level) f.arrow(px + 22, c.cy, px, c.cy, Object.assign({ stroke: colour, 'stroke-width': 2, head: 8 }, own('p:' + id)));
          f.text(px + 28 + level * 4, c.cy + level * 14, str(p.label), Object.assign({ 'font-size': 12, 'font-weight': 700, fill: colour, 'dominant-baseline': 'middle' }, own('pl:' + id)));
          return;
        }
        const edge = up ? c.y - (indices === 'above' ? 18 : 4) - (ranges.length ? 24 : 0) : c.y + ch + (indices && indices !== 'above' ? 18 : 4), dir = up ? -1 : 1;
        if (!level) f.arrow(c.cx, edge + dir * 20, c.cx, edge, Object.assign({ stroke: colour, 'stroke-width': 2, head: 8 }, own('p:' + id)));
        if (p.label != null) f.text(c.cx, edge + dir * (28 + level * 14) + (up ? 0 : 4), str(p.label), Object.assign({ 'font-size': 12, 'font-weight': 700, fill: colour, 'text-anchor': 'middle' }, own('pl:' + id)));
      });
      return { x, y, width: W, height: H, cell, left: x - lead, right: x + W, top: y - above, bottom: y + H + below };
    };

    const STACK_KEYS = ['x', 'y', 'width', 'cell', 'capacity', 'top', 'highlight', 'label', 'font-size', 'key', 'transition'];
    // A stack: the last value on top, in a holder open at the top.
    f.stack = (values, o) => {
      o = o || {};
      if (!Array.isArray(values)) throw new Error('f.stack takes an array of values, the top last: f.stack([1, 2, 3])');
      said(o, STACK_KEYS, 'f.stack');
      const key = keyOf(o, 'stack'), own = name => part(key, o, name), items = values.map(item), n = items.length, size = o['font-size'] || 15, ch = o.cell || 34, gap = 5;
      const texts = items.map(it => str(it.value ?? it.text ?? it.label)), slots = Math.max(n, o.capacity || n + 1, 1);
      const w = o.width || Math.max(72, Math.ceil(Math.max(0, ...texts.map(t => width(t, { 'font-size': size })))) + 36), h = slots * (ch + gap) + gap + 6;
      const topLabel = o.top === false ? null : o.top == null ? 'top' : str(o.top), tag = topLabel == null ? 0 : width(topLabel, { 'font-size': 12 }) + 34;
      const x = o.x != null ? +o.x : Math.round((f.width - w + tag) / 2), y = o.y != null ? +o.y : Math.round((f.height - h - (o.label != null ? 20 : 0)) / 2);
      f.polyline([[x, y], [x, y + h], [x + w, y + h], [x + w, y]], { stroke: 'faint', 'stroke-width': 2.5, 'stroke-linejoin': 'round', 'stroke-linecap': 'round' });
      const cell = i => { const cy = y + h - gap - 2 - (i + 1) * (ch + gap) + gap; return { x: x + gap + 2, y: cy, w: w - 2 * gap - 4, h: ch, cx: x + w / 2, cy: cy + ch / 2 }; };
      items.forEach((it, i) => {
        const c = cell(i), colour = it.stroke || marked(o.highlight, i);
        f.rect(c.x, c.y, c.w, c.h, Object.assign({ rx: 6, fill: it.fill || (colour ? soft(colour) : 'raised'), stroke: colour || 'edge', 'stroke-width': colour ? 2.5 : 1.5 }, own('c:' + nameOf(it, i))));
        const fitted = fit(texts[i], c.w - 10, { 'font-size': size });
        f.text(c.cx, c.cy, fitted.content, Object.assign({ 'font-size': fitted.size, 'text-anchor': 'middle', 'dominant-baseline': 'middle', fill: it.color || 'ink' }, own('t:' + nameOf(it, i))));
      });
      if (topLabel != null && n) { const c = cell(n - 1); f.arrow(x - 26, c.cy, x - 5, c.cy, Object.assign({ stroke: 'orange', 'stroke-width': 2, head: 8 }, own('top'))); f.text(x - 31, c.cy, topLabel, Object.assign({ 'font-size': 12, 'font-weight': 700, fill: 'orange', 'text-anchor': 'end', 'dominant-baseline': 'middle' }, own('topl'))); }
      if (o.label != null) centred(x + w / 2, y + h + 15, str(o.label), w + 60, { 'font-size': 12, fill: 'muted' });
      return { x, y, width: w, height: h, cell, left: x - tag, right: x + w, top: y, bottom: y + h + (o.label != null ? 22 : 0) };
    };

    const QUEUE_KEYS = ['x', 'y', 'cell', 'capacity', 'labels', 'highlight', 'label', 'font-size', 'key', 'transition'];
    // A queue: the front on the left, between two rails open at both ends.
    f.queue = (values, o) => {
      o = o || {};
      if (!Array.isArray(values)) throw new Error('f.queue takes an array of values, the front first: f.queue([1, 2, 3])');
      said(o, QUEUE_KEYS, 'f.queue');
      const key = keyOf(o, 'queue'), own = name => part(key, o, name), items = values.map(item), n = items.length, size = o['font-size'] || 15, gap = 5;
      const texts = items.map(it => str(it.value ?? it.text ?? it.label)), slots = Math.max(n, o.capacity || n + 1, 1);
      const [cw, ch] = Array.isArray(o.cell) ? o.cell : [o.cell || Math.max(42, Math.ceil(Math.max(0, ...texts.map(t => width(t, { 'font-size': size })))) + 20), o.cell || 36];
      const w = slots * (cw + gap) + gap + 4, h = ch + 2 * gap + 4, ends = o.labels === false ? null : o.labels || ['front', 'back'];
      const x = o.x != null ? +o.x : Math.round((f.width - w) / 2), y = o.y != null ? +o.y : Math.round((f.height - h - (ends ? 22 : 0)) / 2);
      f.line(x, y, x + w, y, { stroke: 'faint', 'stroke-width': 2.5, 'stroke-linecap': 'round' });
      f.line(x, y + h, x + w, y + h, { stroke: 'faint', 'stroke-width': 2.5, 'stroke-linecap': 'round' });
      const cell = i => ({ x: x + gap + 2 + i * (cw + gap), y: y + gap + 2, w: cw, h: ch, cx: x + gap + 2 + i * (cw + gap) + cw / 2, cy: y + h / 2 });
      items.forEach((it, i) => {
        const c = cell(i), colour = it.stroke || marked(o.highlight, i);
        f.rect(c.x, c.y, c.w, c.h, Object.assign({ rx: 6, fill: it.fill || (colour ? soft(colour) : 'raised'), stroke: colour || 'edge', 'stroke-width': colour ? 2.5 : 1.5 }, own('c:' + nameOf(it, i))));
        const fitted = fit(texts[i], c.w - 8, { 'font-size': size });
        f.text(c.cx, c.cy, fitted.content, Object.assign({ 'font-size': fitted.size, 'text-anchor': 'middle', 'dominant-baseline': 'middle', fill: it.color || 'ink' }, own('t:' + nameOf(it, i))));
      });
      // Out at the front, in at the back.
      f.arrow(x - 6, y + h / 2, x - 30, y + h / 2, { stroke: 'muted', 'stroke-width': 2, head: 8 });
      f.arrow(x + w + 30, y + h / 2, x + w + 6, y + h / 2, { stroke: 'muted', 'stroke-width': 2, head: 8 });
      if (ends && n) {
        const first = cell(0), last = cell(n - 1);
        if (n === 1) centred(first.cx, y + h + 14, `${ends[0]} · ${ends[1]}`, cw + 80, { 'font-size': 12, 'font-weight': 600, fill: 'orange' });
        else { centred(first.cx, y + h + 14, str(ends[0]), cw + gap + 20, Object.assign({ 'font-size': 12, 'font-weight': 600, fill: 'orange' }, own('front'))); centred(last.cx, y + h + 14, str(ends[1]), cw + gap + 20, Object.assign({ 'font-size': 12, 'font-weight': 600, fill: 'violet' }, own('back'))); }
      }
      if (o.label != null) centred(x + w / 2, y - 12, str(o.label), w, { 'font-size': 12, fill: 'muted' });
      return { x, y, width: w, height: h, cell, left: x - 30, right: x + w + 30, top: y - (o.label != null ? 22 : 0), bottom: y + h + (ends ? 22 : 0) };
    };

    const LIST_KEYS = ['x', 'y', 'cell', 'gap', 'doubly', 'pointers', 'nil', 'highlight', 'font-size', 'key', 'transition'];
    // A linked list: each node its value and its link to the next; the last links to nothing.
    f.linkedList = (values, o) => {
      o = o || {};
      if (!Array.isArray(values)) throw new Error('f.linkedList takes an array of values, the head first: f.linkedList([1, 2, 3])');
      said(o, LIST_KEYS, 'f.linkedList');
      const key = keyOf(o, 'linkedList'), own = name => part(key, o, name), items = values.map(item), n = items.length, size = o['font-size'] || 15, slot = 18;
      const texts = items.map(it => str(it.value ?? it.text ?? it.label)), doubly = !!o.doubly;
      const [vw, ch] = Array.isArray(o.cell) ? o.cell : [o.cell || Math.max(40, Math.ceil(Math.max(0, ...texts.map(t => width(t, { 'font-size': size })))) + 18), o.cell || 36];
      const nw = vw + slot * (doubly ? 2 : 1), gap = o.gap == null ? (doubly ? 46 : 34) : +o.gap, nil = o.nil === false ? null : o.nil == null ? '∅' : str(o.nil), tail = nil == null ? 0 : gap + 14;
      const pointers = pointerList(o.pointers === undefined ? { head: 0 } : o.pointers), up = pointers.length ? 36 : 0;
      const W = n * nw + Math.max(0, n - 1) * gap + tail, x = o.x != null ? +o.x : Math.round((f.width - W) / 2), y = o.y != null ? +o.y : Math.round((f.height - ch + up) / 2);
      const node = i => { const nx = x + i * (nw + gap); return { x: nx, y, w: nw, h: ch, cx: nx + (doubly ? slot : 0) + vw / 2, cy: y + ch / 2, next: [nx + nw - slot / 2, y + ch / 2], prev: [nx + slot / 2, y + ch / 2] }; };
      items.forEach((it, i) => {
        const c = node(i), colour = it.stroke || marked(o.highlight, i), id = nameOf(it, i);
        f.rect(c.x, c.y, nw, ch, Object.assign({ rx: 7, fill: it.fill || (colour ? soft(colour) : 'raised'), stroke: colour || 'edge', 'stroke-width': colour ? 2.5 : 1.5 }, own('c:' + id)));
        f.line(c.x + nw - slot, c.y + 1, c.x + nw - slot, c.y + ch - 1, Object.assign({ stroke: colour || 'edge', 'stroke-width': 1.2 }, own('d:' + id)));
        if (doubly) f.line(c.x + slot, c.y + 1, c.x + slot, c.y + ch - 1, Object.assign({ stroke: colour || 'edge', 'stroke-width': 1.2 }, own('d2:' + id)));
        const fitted = fit(texts[i], vw - 8, { 'font-size': size });
        f.text(c.cx, c.cy, fitted.content, Object.assign({ 'font-size': fitted.size, 'text-anchor': 'middle', 'dominant-baseline': 'middle', fill: it.color || 'ink' }, own('t:' + id)));
        // Its link: from the dot in its last part to the next node (or to nothing).
        const last = i === n - 1, to = last ? c.x + nw + gap - 2 : c.x + nw + gap;
        if (!last || nil != null) f.line(c.next[0], c.next[1] - (doubly && !last ? 7 : 0), to - (last ? 4 : 0), c.cy - (doubly && !last ? 7 : 0), Object.assign({ stroke: 'faint', 'stroke-width': 2, 'marker-start': 'dot', 'marker-end': last ? null : 'arrow' }, own('n:' + id)));
        if (last && nil != null) f.text(to + 6, c.cy, nil, Object.assign({ 'font-size': 16, fill: 'muted', 'text-anchor': 'middle', 'dominant-baseline': 'middle' }, own('nil')));
        if (doubly && i > 0) f.line(c.prev[0], c.prev[1] + 7, c.x - gap, c.cy + 7, Object.assign({ stroke: 'faint', 'stroke-width': 2, 'marker-start': 'dot', 'marker-end': 'arrow' }, own('b:' + id)));
      });
      if (!n && nil != null) f.text(x + 8, y + ch / 2, nil, { 'font-size': 16, fill: 'muted', 'text-anchor': 'middle', 'dominant-baseline': 'middle' });
      const stacked = new Map();
      pointers.forEach((p, k) => {
        if (p.at == null || !(p.at >= 0) || p.at >= n) return;
        const c = node(p.at), colour = p.color || 'orange', level = stacked.get(p.at) || 0, id = p.key ?? p.label ?? k, px = c.x + nw / 2;
        stacked.set(p.at, level + 1);
        if (!level) f.arrow(px, y - 22, px, y - 4, Object.assign({ stroke: colour, 'stroke-width': 2, head: 8 }, own('p:' + id)));
        if (p.label != null) f.text(px, y - 27 - level * 14, str(p.label), Object.assign({ 'font-size': 12, 'font-weight': 700, fill: colour, 'text-anchor': 'middle' }, own('pl:' + id)));
      });
      return { x, y, width: W, height: ch, node, cell: node, left: x, right: x + W, top: y - up, bottom: y + ch };
    };

    const TABLE_KEYS = ['head', 'x', 'y', 'width', 'widths', 'align', 'rowHeight', 'highlight', 'current', 'font-size', 'key', 'transition'];
    // A table drawn in the picture, as an HTML table's head and rows: cells can be highlighted and pointed at.
    f.table = (rows, o) => {
      o = o || {};
      if (rows && !Array.isArray(rows) && Array.isArray(rows.rows)) { o = Object.assign({ head: rows.head }, o); rows = rows.rows; }
      if (!Array.isArray(rows)) throw new Error('f.table takes rows of cells: f.table([[1, \'one\'], [2, \'two\']], { head: [\'n\', \'word\'] })');
      said(o, TABLE_KEYS, 'f.table');
      const key = keyOf(o, 'table'), own = name => part(key, o, name), size = o['font-size'] || 13, rh = o.rowHeight || 30, head = o.head || null;
      const C = Math.max(head ? head.length : 0, ...rows.map(r => r.length)), pad = 12;
      const texts = rows.map(r => Array.from({ length: C }, (_, c) => str(r[c]))), heads = head ? Array.from({ length: C }, (_, c) => str(head[c])) : null;
      const natural = Array.from({ length: C }, (_, c) => Math.max(heads ? width(heads[c], { 'font-size': size, 'font-weight': 700 }) : 0, ...texts.map(r => width(r[c], { 'font-size': size }))) + 2 * pad);
      const x = o.x != null ? +o.x : null, total = natural.reduce((a, b) => a + b, 0), W = o.width != null ? +o.width : Math.min(total, f.width - 2 * (x ?? 16));
      // Columns share the width by `widths`, else by what their text needs.
      const shares = o.widths || natural, sum = shares.reduce((a, b) => a + b, 0), cols = shares.map(s => s / sum * W), lefts = cols.map((_, c) => cols.slice(0, c).reduce((a, b) => a + b, 0));
      const H = (rows.length + (head ? 1 : 0)) * rh, left = x ?? Math.round((f.width - W) / 2), top = o.y != null ? +o.y : Math.round((f.height - H) / 2);
      const alignOf = c => (Array.isArray(o.align) ? o.align[c] : o.align) || (rows.length && rows.every(r => typeof r[c] === 'number') ? 'right' : 'left');
      const cell = (r, c) => { const cy = top + (r + (head ? 1 : 0)) * rh; return { x: left + lefts[c], y: cy, w: cols[c], h: rh, cx: left + lefts[c] + cols[c] / 2, cy: cy + rh / 2 }; };
      const write = (content, c, cy, style, name) => {
        const a = alignOf(c), fitted = fit(content, cols[c] - 2 * pad + 6, style);
        f.text(a === 'right' ? left + lefts[c] + cols[c] - pad : a === 'center' ? left + lefts[c] + cols[c] / 2 : left + lefts[c] + pad, cy, fitted.content, Object.assign({}, style, { 'font-size': fitted.size, 'text-anchor': a === 'right' ? 'end' : a === 'center' ? 'middle' : 'start', 'dominant-baseline': 'middle' }, own(name)));
      };
      if (o.current != null && o.current >= 0 && o.current < rows.length) f.rect(left, top + (o.current + (head ? 1 : 0)) * rh, W, rh, Object.assign({ fill: 'raised', stroke: 'none', rx: 6 }, own('cur')));
      const marks = (o.highlight || []).map(h => {
        const r0 = h.row ?? 0, c0 = h.col ?? h.column ?? 0, whole = h.col == null && h.column == null, tall = h.row == null, a = cell(tall ? 0 : r0, whole ? 0 : c0);
        return [a.x + 2, a.y + 2, (whole ? W : a.w) - 4, (tall ? rows.length * rh : rh) - 4];
      }), meet = touching(marks, 4.5);
      // (Highlights that touch are square; one alone is rounded.)
      (o.highlight || []).forEach((h, i) => { const c = h.color || 'blue', b = marks[i]; f.rect(b[0], b[1], b[2], b[3], Object.assign({ fill: soft(c), stroke: c, 'stroke-width': 2, rx: meet[i] ? 0 : 6 }, own('h' + (h.key ?? i)))); });
      if (heads) { heads.forEach((t, c) => write(t, c, top + rh / 2, { 'font-size': size, 'font-weight': 700, fill: 'muted', 'font-family': 'sans' }, 'h:' + c)); f.line(left, top + rh, left + W, top + rh, { stroke: 'edge', 'stroke-width': 1.5 }); }
      texts.forEach((r, i) => {
        if (i) f.line(left, top + (i + (head ? 1 : 0)) * rh, left + W, top + (i + (head ? 1 : 0)) * rh, { stroke: 'line', 'stroke-width': 1 });
        r.forEach((t, c) => write(t, c, cell(i, c).cy, { 'font-size': size }, `t:${i}:${c}`));
      });
      return { x: left, y: top, width: W, height: H, cell, row: r => ({ x: left, y: top + (r + (head ? 1 : 0)) * rh, w: W, h: rh }), left, right: left + W, top, bottom: top + H };
    };

    const TIME_KEYS = ['x', 'y', 'width', 'min', 'max', 'ticks', 'step', 'format', 'font-size', 'key', 'transition'];
    // Events on a time axis, as vis-timeline's items: { start, end, content }. (GSAP's f.timeline is the animation one.)
    f.timeAxis = (events, o) => {
      o = o || {};
      if (!Array.isArray(events)) throw new Error('f.timeAxis takes events as vis-timeline writes its items: f.timeAxis([{ start: 1990, content: \'A\' }, { start: 1995, end: 2001, content: \'B\' }])');
      said(o, TIME_KEYS, 'f.timeAxis');
      const key = keyOf(o, 'timeAxis'), own = name => part(key, o, name), size = o['font-size'] || 12;
      // A date written as text is read as one; then the axis is labelled in dates.
      let dated = false;
      const value = v => { if (typeof v === 'string' && !/^\s*-?\d+(\.\d+)?\s*$/.test(v)) { const t = Date.parse(v); if (t === t) { dated = true; return t; } } return v instanceof Date ? (dated = true, +v) : +v; };
      const items = events.map((e, i) => ({ start: value(e.start ?? e.at ?? e.time ?? e.x), end: e.end == null ? null : value(e.end), text: str(e.content ?? e.label ?? e.text ?? e.title ?? ''), color: e.color || e.stroke || HUE_CYCLE[i % HUE_CYCLE.length], id: e.id ?? e.key ?? i }));
      for (const it of items) if (!(it.start === it.start)) throw new Error('f.timeAxis: every event needs a start (a number, or a date as \'2024-03-05\')');
      let lo = o.min != null ? value(o.min) : Math.min(...items.map(i => i.start)), hi = o.max != null ? value(o.max) : Math.max(...items.map(i => i.end ?? i.start));
      if (!items.length && o.min == null) { lo = 0; hi = 1; }
      if (!(hi > lo)) { lo -= 1; hi += 1; }
      if (o.min == null && o.max == null) { const pad = (hi - lo) * 0.06; lo -= pad; hi += pad; }
      const x0 = o.x == null ? 30 : +o.x, w = o.width == null ? f.width - 2 * x0 : +o.width, X = v => x0 + (v - lo) / (hi - lo) * w;
      const YEAR = 365.25 * 864e5, DAY = 864e5;
      const span = hi - lo, unit = dated ? (span > 3 * YEAR ? 'year' : span > 90 * DAY ? 'month' : 'day') : null;
      const ticks = Array.isArray(o.ticks) ? o.ticks.map(value) : dated ? dateTicks(lo, hi, unit) : range(lo, hi, o.step || niceStep(span, Math.max(3, Math.floor(w / 80))));
      const text = v => typeof o.format === 'function' ? str(o.format(dated ? new Date(v) : v)) : dated ? dateText(v, unit) : f.num(v, 6);
      // Each moment's label is a flag on a pole: to the right of it (to the left where the right has no room), in the lowest
      // row where it is clear of the other flags and no pole runs through a flag. Placed from the right, so a taller pole
      // stands to the left of the flags below it.
      const spans = items.filter(i => i.end != null), points = items.filter(i => i.end == null).sort((a, b) => b.start - a.start);
      const lh = size + 9, flag = { 'font-size': size, 'font-weight': 600 }, placed = [];
      for (const p of points) {
        p.px = X(p.start);
        p.fitted = fit(p.text, Math.max(60, w * 0.4), flag);
        p.w = p.fitted.width;
        const right = p.px + 6 + p.w <= x0 + w + 12 || p.px - 6 - p.w < x0 - 8;
        p.l = right ? p.px + 6 : p.px - 6 - p.w; p.r = p.l + p.w; p.right = right;
        const clear = row => !placed.some(q => (q.row === row && q.l < p.r + 10 && q.r > p.l - 10) || (q.row > row && q.px > p.l - 4 && q.px < p.r + 4) || (q.row < row && p.px > q.l - 4 && p.px < q.r + 4));
        p.row = 0;
        while (p.row < 12 && !clear(p.row)) p.row++;
        placed.push(p);
      }
      const rows = placed.reduce((m, p) => Math.max(m, p.row + 1), 0), bars = spans.length ? 28 : 0, up = rows * lh + 12 + bars, y = o.y == null ? Math.round((f.height + up - 22) / 2) : +o.y;
      f.line(x0 - 8, y, x0 + w + 12, y, { stroke: 'faint', 'stroke-width': 2, 'marker-end': 'arrow' });
      const widest = Math.max(0, ...ticks.map(v => width(text(v), { 'font-size': 11 }))), apart = ticks.length > 1 ? Math.abs(X(ticks[1]) - X(ticks[0])) : w, every = Math.max(1, Math.ceil((widest + 10) / Math.max(1, apart)));
      ticks.forEach((v, i) => { if (v < lo || v > hi) return; f.line(X(v), y, X(v), y + 6, { stroke: 'faint', 'stroke-width': 1.5 }); if (i % every === 0) f.text(clamp(X(v), x0 + widest / 2 - 8, x0 + w + 12 - widest / 2), y + 20, text(v), { 'font-size': 11, fill: 'muted', 'text-anchor': 'middle' }); });
      const drawn = [], base = p => y - 14 - bars - p.row * lh;
      // The poles first, so a span's bar lies over the ones that pass behind it.
      for (const p of points) f.line(p.px, y - 5, p.px, base(p) - size * 0.72, Object.assign({ stroke: p.color, 'stroke-width': 1.3, opacity: 0.75 }, own('pl:' + p.id)));
      // Spans: a bar just over the axis, its label inside when it fits.
      const spanBoxes = spans.map(sp => { const a = X(Math.max(lo, sp.start)), b = X(Math.min(hi, sp.end)); return [a, y - 8 - 18, Math.max(6, b - a), 18]; }), ends = touching(spanBoxes, 1.5);
      spans.forEach((sp, k) => {
        const [a, by, bw] = spanBoxes[k];
        // (Spans that meet end to end are square; one alone is rounded.)
        f.rect(a, by, bw, 18, Object.assign({ fill: soft(sp.color), stroke: sp.color, 'stroke-width': 1.5, rx: ends[k] ? 0 : 5 }, own('s:' + sp.id)));
        if (sp.text) centred(a + bw / 2, by + 9, sp.text, bw - 8, Object.assign({ 'font-size': size - 1, 'font-weight': 600, fill: sp.color }, own('sl:' + sp.id)));
        drawn.push({ id: sp.id, x: a, y: by, width: bw, height: 18 });
      });
      for (const p of points.slice().reverse()) {
        f.circle(p.px, y, 5, Object.assign({ fill: p.color, stroke: 'card', 'stroke-width': 2 }, own('p:' + p.id)));
        if (p.text) f.text(p.right ? p.l : p.r, base(p), p.fitted.content, Object.assign({ 'font-size': p.fitted.size, 'font-weight': 600, fill: p.color, 'text-anchor': p.right ? 'start' : 'end' }, own('pt:' + p.id)));
        drawn.push({ id: p.id, x: p.px, y, label: [p.l, base(p)] });
      }
      return { x: v => X(value(v)), fromX: px => lo + (px - x0) / w * (hi - lo), y, left: x0, right: x0 + w, top: y - up, bottom: y + 26, min: lo, max: hi, events: drawn };
    };
    const HUE_CYCLE = ['blue', 'violet', 'green', 'orange', 'cyan', 'pink', 'red', 'yellow'];
    const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
    function dateTicks(lo, hi, unit) {
      const out = [], a = new Date(lo), b = new Date(hi);
      if (unit === 'year') { const years = b.getUTCFullYear() - a.getUTCFullYear(), step = Math.max(1, niceStep(years, 7)); for (let yr = Math.ceil(a.getUTCFullYear() / step) * step; yr <= b.getUTCFullYear() + 1; yr += step) out.push(Date.UTC(yr, 0, 1)); }
      else if (unit === 'month') { const months = (b.getUTCFullYear() - a.getUTCFullYear()) * 12 + b.getUTCMonth() - a.getUTCMonth(), step = months > 18 ? 6 : months > 9 ? 3 : 1; for (let m = Math.ceil(a.getUTCMonth() / step) * step, yr = a.getUTCFullYear(); out.length < 60; m += step) { const t = Date.UTC(yr, m, 1); if (t > hi) break; out.push(t); } }
      else { const days = (hi - lo) / 864e5, step = Math.max(1, niceStep(days, 7)); for (let t = Math.ceil(lo / 864e5 / step) * step * 864e5; t <= hi && out.length < 100; t += step * 864e5) out.push(t); }
      return out.filter(t => t >= lo && t <= hi);
    }
    function dateText(v, unit) {
      const d = new Date(v);
      return unit === 'year' ? String(d.getUTCFullYear()) : unit === 'month' ? (d.getUTCMonth() === 0 ? String(d.getUTCFullYear()) : MONTHS[d.getUTCMonth()]) : `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]}`;
    }

    const SEQUENCE_KEYS = ['x', 'y', 'width', 'rowHeight', 'upTo', 'current', 'font-size', 'key', 'transition'];
    // Lanes and the messages between them, in Mermaid's sequenceDiagram words: { participants, messages: [{ from, to, text }] }.
    f.sequence = (spec, o) => {
      o = o || {};
      if (!spec || !Array.isArray(spec.messages)) throw new Error('f.sequence takes Mermaid\'s sequence words: f.sequence({ participants: [\'Client\', \'Server\'], messages: [{ from: \'Client\', to: \'Server\', text: \'GET /\' }, { from: \'Server\', to: \'Client\', text: \'200\', type: \'dashed\' }] })');
      said(o, SEQUENCE_KEYS, 'f.sequence');
      const key = keyOf(o, 'sequence'), own = name => part(key, o, name), size = o['font-size'] || 12, rh = o.rowHeight || 38;
      const lanes = [], byId = new Map();
      const lane = p => { const l = typeof p === 'object' && p ? { id: p.id ?? p.name ?? p.label, label: str(p.label ?? p.name ?? p.id), color: p.color } : { id: p, label: str(p) }; if (!byId.has(l.id)) { byId.set(l.id, l); lanes.push(l); } return byId.get(l.id); };
      for (const p of spec.participants || spec.actors || []) lane(p);
      const DASHED = new Set(['dashed', 'reply', 'dotted', '-->>', '-->', '--)', '--x']);
      const messages = spec.messages.map(m => {
        if (m.note != null) return { note: str(m.note), over: [].concat(m.over ?? m.from ?? []).map(id => lane(id)) };
        if (m.from == null || m.to == null) throw new Error('f.sequence: a message needs from and to (or is a note: { note, over })');
        return { from: lane(m.from), to: lane(m.to), text: str(m.text ?? m.label ?? m.message ?? ''), dashed: DASHED.has(m.type) || DASHED.has(m.arrow) || !!m.dashed, color: m.color };
      });
      if (!lanes.length) throw new Error('f.sequence needs participants');
      const x0 = o.x == null ? 16 : +o.x, W = o.width == null ? f.width - 2 * x0 : +o.width, top = o.y == null ? 12 : +o.y, n = lanes.length;
      // Lanes spread evenly; each head is as wide as its name needs, within its lane.
      const laneW = W / n, headH = 30;
      lanes.forEach((l, i) => { l.x = x0 + laneW * (i + 0.5); l.w = Math.min(laneW - 12, Math.max(64, width(l.label, { 'font-size': 13, 'font-weight': 700 }) + 24)); });
      const shown = o.upTo == null ? messages.length : clamp(Math.round(o.upTo), 0, messages.length);
      const ys = []; let y = top + headH + 26;
      messages.forEach(m => { ys.push(y); y += m.note != null ? rh + 4 : m.from === m.to ? rh + 8 : rh; });
      const bottom = y - rh / 2 + 8;
      lanes.forEach(l => {
        f.line(l.x, top + headH, l.x, bottom, Object.assign({ stroke: 'faint', 'stroke-width': 1.5, 'stroke-dasharray': '5 5' }, own('life:' + l.id)));
        f.rect(l.x - l.w / 2, top, l.w, headH, Object.assign({ rx: 8, stroke: l.color || 'edge', fill: l.color ? soft(l.color) : 'raised' }, own('head:' + l.id)));
        centred(l.x, top + headH / 2, l.label, l.w - 12, Object.assign({ 'font-size': 13, 'font-weight': 700, 'font-family': 'sans' }, own('name:' + l.id)));
      });
      const out = [];
      messages.forEach((m, i) => {
        const my = ys[i], on = o.current === i, dim = i >= shown;
        if (dim) { out.push({ y: my, hidden: true }); return; }
        if (m.note != null) {
          const xs = (m.over.length ? m.over : lanes).map(l => l.x), nw = Math.min(W, Math.max(Math.max(...xs) - Math.min(...xs) + 90, Math.min(W, width(m.note, { 'font-size': size }) + 24))), nx = clamp((Math.min(...xs) + Math.max(...xs)) / 2 - nw / 2, x0, x0 + W - nw);
          f.rect(nx, my - 14, nw, 26, Object.assign({ fill: 'yellow-soft', stroke: 'yellow', 'stroke-width': 1.2, rx: 4 }, own('note:' + i)));
          centred(nx + nw / 2, my - 1, m.note, nw - 14, Object.assign({ 'font-size': size, 'font-family': 'sans' }, own('notet:' + i)));
          out.push({ y: my, x1: nx, x2: nx + nw, note: true });
          return;
        }
        const c = m.color || (on ? 'blue' : 'muted'), style = { stroke: c, 'stroke-width': on ? 2.5 : 1.8, 'stroke-dasharray': m.dashed ? '6 4' : null, 'marker-end': 'arrow' };
        if (m.from === m.to) {
          // A message to itself: out to the right and back.
          const lx = m.from.x, reach = Math.min(44, laneW * 0.4);
          f.polyline([[lx, my - 6], [lx + reach, my - 6], [lx + reach, my + 12], [lx, my + 12]], Object.assign({ 'stroke-linejoin': 'round' }, style, own('m:' + i)));
          const room = Math.max(30, x0 + W - (lx + reach + 8));
          const fitted = fit(m.text, room, { 'font-size': size });
          f.text(lx + reach + 7, my + 3, fitted.content, Object.assign({ 'font-size': fitted.size, 'dominant-baseline': 'middle', 'font-weight': on ? 700 : null }, own('mt:' + i)));
          out.push({ y: my, x1: lx, x2: lx + reach });
          return;
        }
        const x1 = m.from.x, x2 = m.to.x;
        f.line(x1, my, x2, my, Object.assign(style, own('m:' + i)));
        if (m.text) centred((x1 + x2) / 2, my - 11, m.text, Math.abs(x2 - x1) - 16, Object.assign({ 'font-size': size, fill: 'ink', 'font-weight': on ? 700 : null }, own('mt:' + i)));
        out.push({ y: my, x1, x2 });
      });
      const where = {};
      lanes.forEach(l => { where[l.id] = { x: l.x, top, bottom, width: l.w }; });
      return { participants: where, messages: out, x: x0, y: top, width: W, height: bottom - top, left: x0, right: x0 + W, top, bottom };
    };

    // Every kit's boxes are marked as its own (kit.by).
    for (const name of Object.keys(f)) if (!before.has(name) && typeof f[name] === 'function' && name[0] !== '_') { const fn = f[name]; f[name] = (...args) => kit.by(name, () => fn(...args)); }
  }, { topic: 'kits' });

  // The layouts, for the checks that time and measure them.
  Core.layouts = { layered, tree: treeLayout, radial: radialLayout, force: forceLayout, circle: circleLayout, grid: gridLayout, tidy: tidyTree };
})(typeof globalThis !== 'undefined' ? globalThis : this);
