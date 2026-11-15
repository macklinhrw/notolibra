/* Notolibra explainer: the browser's rasterizer for 3D scenes.
 *
 * Draws a frame's `scene3d` shape (docs/learn-visuals.md → 3D → The frame) to
 * pixels, with nothing of a browser: no DOM, no canvas, no timers. It is the
 * app's rasterizer (native/crates/scene3d/src/raster.rs) line for line, in the
 * same order of arithmetic, so a page looks the same in both: change them
 * together. scripts/learn/scene3d_parity.mjs compares the two.
 *
 *   Scene3dRaster.render(shape, getBuffer, pixelWidth, pixelHeight, quality)
 *     -> { width, height, data: Uint8ClampedArray }
 *
 * `getBuffer(id)` gives a geometry buffer ({ positions, indices | null,
 * normals | null, colors | null }) or null; it is asked once per id, and what
 * is built from the answer is kept (ids are never reused). `quality` is
 * 'rest' (2 × 2 samples a pixel, the default) or 'interactive' (one). The
 * pixels are sRGB RGBA with straight alpha, rows top to bottom, as a canvas's
 * ImageData takes them: `new ImageData(out.data, out.width, out.height)`.
 *
 * `Scene3dRaster.create()` gives a renderer with a cache of its own
 * ({ render, forget(keep) }); `Scene3dRaster.forget(keep)` drops the shared
 * cache's buffers that `keep(id)` doesn't want.
 */
(function (global) {
  'use strict';

  const TILE = 64;            // a tile's side, in samples
  const SUB = 16, HALF = 8;   // screen positions are snapped to 1/16 of a sample
  const GUARD = 32;           // clipping keeps coordinates within this many viewports
  const SPECULAR = 0.1;       // the fixed highlight of lit materials (exponent 32)
  const BIAS = 1.5;           // lines and points are drawn this far towards the camera (see raster.rs)
  const W_MIN = 1e-9;
  const O_NEAR = 1, O_W = 2, O_L = 4, O_R = 8, O_B = 16, O_T = 32, O_BAD = 64;
  const PLANES = [O_NEAR, O_W, O_L, O_R, O_B, O_T];
  const ENCODE_STEPS = 16383, DECODE_STEPS = 4095;
  // A vertex: clip position, world position, normal, colour, then the screen's x, y (in 1/16 samples), depth, 1/w, and its outcode.
  const V = 18, CW = 3, WX = 4, NX = 7, COL = 10, SX = 13, SY = 14, SZ = 15, IW = 16, OUT = 17;
  const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];

  function srgbToLinear(v) {
    if (!(v > 0)) return 0;
    if (v >= 1) return 1;
    if (v <= 0.04045) return v / 12.92;
    return Math.pow((v + 0.055) / 1.055, 2.4);
  }
  function linearToSrgb(v) {
    if (!(v > 0)) return 0;
    if (v >= 1) return 1;
    if (v <= 0.0031308) return v * 12.92;
    return 1.055 * Math.pow(v, 1 / 2.4) - 0.055;
  }
  const clamp01 = v => (!(v > 0) ? 0 : v > 1 ? 1 : v);
  let ENCODE = null, DECODE = null;
  function tables() {
    if (ENCODE) return;
    ENCODE = new Uint8Array(ENCODE_STEPS + 1);
    for (let i = 0; i <= ENCODE_STEPS; i++) ENCODE[i] = Math.floor(linearToSrgb(i / ENCODE_STEPS) * 255 + 0.5);
    DECODE = new Float64Array(DECODE_STEPS + 1);
    for (let i = 0; i <= DECODE_STEPS; i++) DECODE[i] = srgbToLinear(i / DECODE_STEPS);
  }

  // ---------- the shape, read with the defaults the app's reader gives ----------
  const num = (v, d) => (typeof v === 'number' ? v : d);
  function list(v, n, d) {
    if (v == null || typeof v.length !== 'number' || v.length !== n) return d;
    const out = new Array(n);
    for (let i = 0; i < n; i++) out[i] = typeof v[i] === 'number' ? v[i] : NaN;
    return out;
  }
  function parseHex(s) {
    if (typeof s !== 'string') return null;
    const m = /^#([0-9a-fA-F]+)$/.exec(s.trim());
    if (!m) return null;
    const h = m[1];
    if (h.length === 3 || h.length === 4) return [parseInt(h[0], 16) / 15, parseInt(h[1], 16) / 15, parseInt(h[2], 16) / 15, h.length === 4 ? parseInt(h[3], 16) / 15 : 1];
    if (h.length === 6 || h.length === 8) return [parseInt(h.slice(0, 2), 16) / 255, parseInt(h.slice(2, 4), 16) / 255, parseInt(h.slice(4, 6), 16) / 255, h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1];
    return null;
  }
  const KINDS = { mesh: 1, lines: 1, segments: 1, points: 1 };
  function readObject(o) {
    o = o || {};
    return {
      geometry: typeof o.geometry === 'string' ? o.geometry : '',
      kind: o.kind == null ? 'mesh' : KINDS[o.kind] ? o.kind : 'unknown',
      matrix: list(o.matrix, 16, IDENTITY),
      color: list(o.color, 3, [1, 1, 1]),
      opacity: num(o.opacity, 1),
      lit: o.lit !== false, flat: o.flat === true, normalColors: o.normalColors === true, vertexColors: o.vertexColors === true,
      side: o.side === 'back' || o.side === 'double' ? o.side : 'front',
      wireframe: o.wireframe === true,
      width: num(o.width, 1), size: num(o.size, 1), sizeAttenuation: o.sizeAttenuation !== false,
      dash: list(o.dash, 2, null),
      depthTest: o.depthTest !== false, depthWrite: o.depthWrite !== false,
      order: num(o.order, 0),
    };
  }

  // ---------- a geometry buffer, prepared once ----------
  function prepare(g) {
    g = g || {};
    const src = g.positions || [];
    const n = Math.floor(src.length / 3);
    const pos = new Float32Array(n * 3);
    for (let i = 0; i < n * 3; i++) pos[i] = typeof src[i] === 'number' ? src[i] : NaN;
    let index = null;
    if (g.indices != null) {
      index = new Uint32Array(g.indices.length);
      for (let i = 0; i < index.length; i++) {
        const x = g.indices[i];
        index[i] = typeof x === 'number' && x >= 0 && x < 4294967295 && Math.floor(x) === x ? x : 4294967295;
      }
    }
    let given = null;
    if (g.normals != null && g.normals.length === n * 3) {
      given = new Float32Array(n * 3);
      for (let i = 0; i < n * 3; i++) given[i] = typeof g.normals[i] === 'number' ? g.normals[i] : NaN;
    }
    let colors = null;
    if (g.colors != null && g.colors.length === n * 3) {
      colors = new Float32Array(n * 3);
      for (let i = 0; i < n * 3; i++) colors[i] = srgbToLinear(Math.fround(typeof g.colors[i] === 'number' ? g.colors[i] : NaN));
    }
    const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
    for (let i = 0; i < n; i++) {
      const x = pos[i * 3], y = pos[i * 3 + 1], z = pos[i * 3 + 2];
      if (isFinite(x) && isFinite(y) && isFinite(z)) {
        lo[0] = Math.min(lo[0], x); hi[0] = Math.max(hi[0], x);
        lo[1] = Math.min(lo[1], y); hi[1] = Math.max(hi[1], y);
        lo[2] = Math.min(lo[2], z); hi[2] = Math.max(hi[2], z);
      }
    }
    const center = lo[0] <= hi[0] ? [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, (lo[2] + hi[2]) / 2] : [0, 0, 0];
    const p = { n, pos, index, given, colors, center, _order: null, _tris: null, _normals: null, _edges: null, _strip: null, _pairs: null };
    // The vertices drawn, in order: the index, or every position.
    p.order = () => {
      if (!p._order) {
        if (index) p._order = index;
        else { p._order = new Uint32Array(n); for (let i = 0; i < n; i++) p._order[i] = i; }
      }
      return p._order;
    };
    // Triangles; one that names a vertex that isn't there is dropped.
    p.tris = () => {
      if (!p._tris) {
        const o = p.order(), out = [];
        for (let i = 0; i + 3 <= o.length; i += 3) if (o[i] < n && o[i + 1] < n && o[i + 2] < n) out.push(o[i], o[i + 1], o[i + 2]);
        p._tris = Uint32Array.from(out);
      }
      return p._tris;
    };
    // A normal per vertex: the buffer's, or each vertex's triangles' normals summed by area.
    p.normals = () => {
      if (given) return given;
      if (!p._normals) {
        const sum = new Float64Array(n * 3), t = p.tris();
        for (let i = 0; i < t.length; i += 3) {
          const a = t[i] * 3, b = t[i + 1] * 3, c = t[i + 2] * 3;
          const ux = pos[b] - pos[a], uy = pos[b + 1] - pos[a + 1], uz = pos[b + 2] - pos[a + 2];
          const vx = pos[c] - pos[a], vy = pos[c + 1] - pos[a + 1], vz = pos[c + 2] - pos[a + 2];
          const nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
          if (isFinite(nx) && isFinite(ny) && isFinite(nz)) {
            for (const k of [a, b, c]) { sum[k] += nx; sum[k + 1] += ny; sum[k + 2] += nz; }
          }
        }
        const out = new Float32Array(n * 3);
        for (let i = 0; i < n * 3; i += 3) {
          const l = Math.sqrt(sum[i] * sum[i] + sum[i + 1] * sum[i + 1] + sum[i + 2] * sum[i + 2]);
          if (l > 0) { out[i] = sum[i] / l; out[i + 1] = sum[i + 1] / l; out[i + 2] = sum[i + 2] / l; }
        }
        p._normals = out;
      }
      return p._normals;
    };
    // The triangles' edges, each once (a wireframe), in the order of (lower vertex, higher vertex).
    p.edges = () => {
      if (!p._edges) {
        const t = p.tris(), keys = new Float64Array(t.length);
        for (let i = 0; i < t.length; i += 3) {
          for (let k = 0; k < 3; k++) {
            const a = t[i + k], b = t[i + (k + 1) % 3];
            keys[i + k] = a < b ? a * n + b : b * n + a;
          }
        }
        keys.sort();
        const out = [];
        for (let i = 0; i < keys.length; i++) {
          if (i > 0 && keys[i] === keys[i - 1]) continue;
          const a = Math.floor(keys[i] / n);
          out.push(a, keys[i] - a * n);
        }
        p._edges = Uint32Array.from(out);
      }
      return p._edges;
    };
    // A polyline's segments, in order; and separate segments.
    p.strip = () => {
      if (!p._strip) {
        const o = p.order(), out = new Uint32Array(Math.max(0, o.length - 1) * 2);
        for (let i = 0; i + 1 < o.length; i++) { out[i * 2] = o[i]; out[i * 2 + 1] = o[i + 1]; }
        p._strip = out;
      }
      return p._strip;
    };
    p.pairs = () => {
      if (!p._pairs) {
        const o = p.order();
        p._pairs = o.length % 2 ? o.slice(0, o.length - 1) : o;
      }
      return p._pairs;
    };
    return p;
  }

  // ---------- small maths ----------
  function mul(a, b) {
    const o = new Array(16);
    for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
    return o;
  }
  function normalize(x, y, z) {
    const l = Math.sqrt(x * x + y * y + z * z);
    return l > 0 && isFinite(l) ? [x / l, y / l, z / l] : [0, 0, 0];
  }
  function plane(v, o, bit) {
    switch (bit) {
      case O_NEAR: return v[o + 2] + v[o + 3];
      case O_W: return v[o + 3] - W_MIN;
      case O_L: return v[o] + GUARD * v[o + 3];
      case O_R: return GUARD * v[o + 3] - v[o];
      case O_B: return v[o + 1] + GUARD * v[o + 3];
      default: return GUARD * v[o + 3] - v[o + 1];
    }
  }
  function project(v, o, fr) {
    const iw = 1 / v[o + CW];
    v[o + IW] = iw;
    v[o + SX] = Math.floor((v[o] * iw * 0.5 + 0.5) * fr.sw * SUB + 0.5);
    v[o + SY] = Math.floor((0.5 - v[o + 1] * iw * 0.5) * fr.sh * SUB + 0.5);
    v[o + SZ] = v[o + 2] * iw;
  }
  function classify(v, o, fr) {
    if (!(isFinite(v[o]) && isFinite(v[o + 1]) && isFinite(v[o + 2]) && isFinite(v[o + 3]))) { v[o + OUT] = O_BAD; return; }
    let out = 0;
    for (const bit of PLANES) if (plane(v, o, bit) < 0) out |= bit;
    v[o + OUT] = out;
    if ((out & (O_NEAR | O_W)) === 0) project(v, o, fr);
  }
  // The point where the edge from a (inside a plane, at distance da) to b (outside, db) crosses it,
  // always from the inside end, so two triangles that share the edge get the same point.
  function cut(a, ao, b, bo, da, db, out, oo) {
    const t = da / (da - db);
    for (let k = 0; k < SX; k++) out[oo + k] = a[ao + k] + (b[bo + k] - a[ao + k]) * t;
    out[oo + SX] = 0; out[oo + SY] = 0; out[oo + SZ] = 0; out[oo + IW] = 0; out[oo + OUT] = 0;
  }
  // Stable counting sort of (tile, primitive) pairs by tile.
  function bins(pairTile, pairPrim, tiles) {
    const offsets = new Uint32Array(tiles + 1);
    for (let i = 0; i < pairTile.length; i++) offsets[pairTile[i] + 1]++;
    for (let i = 0; i < tiles; i++) offsets[i + 1] += offsets[i];
    const next = offsets.slice(), items = new Uint32Array(pairTile.length);
    for (let i = 0; i < pairTile.length; i++) items[next[pairTile[i]]++] = pairPrim[i];
    return [offsets, items];
  }

  // ---------- stage 1: an object's vertices ----------
  function drawObject(fr, o, prep) {
    const m = o.matrix;
    const wire = o.kind === 'mesh' && o.wireframe, mesh = o.kind === 'mesh' && !o.wireframe;
    const mode = !mesh ? 'unlit' : o.normalColors ? 'normal' : o.lit ? 'lit' : 'unlit';
    const flat = mesh && o.flat;
    const colors = o.vertexColors ? prep.colors : null;
    const normals = mode !== 'unlit' && !flat ? prep.normals() : null;
    // Normals turn by the inverse transpose: the cofactors, signed by the determinant.
    const a = m[0], b = m[4], c = m[8], d = m[1], e = m[5], f = m[9], g = m[2], h = m[6], i = m[10];
    const nm = [e * i - f * h, f * g - d * i, d * h - e * g, c * h - b * i, a * i - c * g, b * g - a * h, b * f - c * e, c * d - a * f, a * e - b * d];
    const det = a * nm[0] + b * nm[1] + c * nm[2];
    if (det < 0) for (let k = 0; k < 9; k++) nm[k] = -nm[k];
    const vp = fr.vp, n = prep.n, pos = prep.pos;
    const verts = new Float64Array(n * V);
    for (let k = 0; k < n; k++) {
      const q = k * V, x = pos[k * 3], y = pos[k * 3 + 1], z = pos[k * 3 + 2];
      const wx = m[0] * x + m[4] * y + m[8] * z + m[12], wy = m[1] * x + m[5] * y + m[9] * z + m[13], wz = m[2] * x + m[6] * y + m[10] * z + m[14];
      verts[q + WX] = wx; verts[q + WX + 1] = wy; verts[q + WX + 2] = wz;
      for (let r = 0; r < 4; r++) verts[q + r] = vp[r] * wx + vp[4 + r] * wy + vp[8 + r] * wz + vp[12 + r];
      if (normals) {
        const x1 = normals[k * 3], y1 = normals[k * 3 + 1], z1 = normals[k * 3 + 2];
        const nn = normalize(nm[0] * x1 + nm[1] * y1 + nm[2] * z1, nm[3] * x1 + nm[4] * y1 + nm[5] * z1, nm[6] * x1 + nm[7] * y1 + nm[8] * z1);
        verts[q + NX] = nn[0]; verts[q + NX + 1] = nn[1]; verts[q + NX + 2] = nn[2];
      }
      if (colors) { verts[q + COL] = colors[k * 3]; verts[q + COL + 1] = colors[k * 3 + 1]; verts[q + COL + 2] = colors[k * 3 + 2]; }
      classify(verts, q, fr);
    }
    const blend = o.opacity < 1;
    const dd = o.dash;
    const dash = dd && !mesh && dd[0] > 0 && dd[1] >= 0 && isFinite(dd[0]) && isFinite(dd[1]) && dd[0] + dd[1] > 0 ? [dd[0], dd[1]] : null;
    const src = { kind: 'points', tris: null, order: null, segs: null, dist: null, points: null };
    if (wire) { src.kind = 'segs'; src.segs = prep.edges(); }
    else if (o.kind === 'mesh') {
      const tris = prep.tris();
      src.kind = 'tris'; src.tris = tris;
      if (blend) {
        // Blended triangles go far to near, by the depth of their middles.
        const count = tris.length / 3, key = new Float64Array(count), k = fr.persp ? 3 : 2;
        for (let t = 0; t < count; t++) {
          const s = verts[tris[t * 3] * V + k] + verts[tris[t * 3 + 1] * V + k] + verts[tris[t * 3 + 2] * V + k];
          key[t] = isFinite(s) ? s : 0;
        }
        const order = new Array(count);
        for (let t = 0; t < count; t++) order[t] = t;
        order.sort((p, q) => (key[q] < key[p] ? -1 : key[q] > key[p] ? 1 : p - q));
        src.order = order;
      }
    } else if (o.kind === 'lines') {
      const segs = prep.strip();
      src.kind = 'segs'; src.segs = segs;
      if (dash) {
        const count = segs.length / 2, dist = new Float64Array(count + 1);
        let at = 0;
        for (let s = 0; s < count; s++) {
          const p = segs[s * 2], q = segs[s * 2 + 1];
          if (p < n && q < n) {
            const pa = p * V + WX, pb = q * V + WX;
            const l = Math.sqrt((verts[pb] - verts[pa]) * (verts[pb] - verts[pa]) + (verts[pb + 1] - verts[pa + 1]) * (verts[pb + 1] - verts[pa + 1]) + (verts[pb + 2] - verts[pa + 2]) * (verts[pb + 2] - verts[pa + 2]));
            if (isFinite(l)) at += l;
          }
          dist[s + 1] = at;
        }
        src.dist = dist;
      }
    } else if (o.kind === 'segments') { src.kind = 'segs'; src.segs = prep.pairs(); }
    else src.points = prep.order();
    const width = isFinite(o.width) ? Math.max(o.width, 0) : 1;
    return {
      verts, n, src,
      base: [srgbToLinear(o.color[0]), srgbToLinear(o.color[1]), srgbToLinear(o.color[2])],
      opacity: clamp01(o.opacity), mode, flat, vcol: !!colors, side: o.side, flip: det < 0,
      depthTest: o.depthTest, depthWrite: o.depthWrite && !blend,
      hw: width * fr.spu / 2, dash,
      size: isFinite(o.size) ? Math.max(o.size, 0) : 1, attenuate: o.sizeAttenuation && fr.persp,
    };
  }

  // ---------- stage 2: an object's primitives, clipped, culled and binned to tiles ----------
  function tileSpan(fr, x0, x1, y0, y1) {
    const xa = Math.max(Math.floor(x0), 0), xb = Math.min(Math.ceil(x1), fr.sw - 1);
    const ya = Math.max(Math.floor(y0), 0), yb = Math.min(Math.ceil(y1), fr.sh - 1);
    if (!(xa <= xb && ya <= yb)) return null;
    return [Math.floor(xa / TILE), Math.floor(xb / TILE), Math.floor(ya / TILE), Math.floor(yb / TILE)];
  }
  function chunk(fr, d) {
    const tiles = fr.tilesX * fr.tilesY;
    const pairTile = [], pairPrim = [], extras = [];
    const verts = d.verts, n = d.n, src = d.src;
    const ch = { d, kind: src.kind, tris: null, lines: null, points: null, extras, count: 0, offsets: null, items: null };
    // A triangle on the screen: culled by its facing, or kept with the tiles of its box.
    const emitTri = (out, i0, i1, i2, a, ao, b, bo, c, co) => {
      const area = (b[bo + SX] - a[ao + SX]) * (c[co + SY] - a[ao + SY]) - (c[co + SX] - a[ao + SX]) * (b[bo + SY] - a[ao + SY]);
      if (area === 0 || !isFinite(area)) return;
      // The screen's y runs down: a counter-clockwise (front) triangle has a negative area here.
      const front = (area < 0) !== d.flip;
      if (d.side === 'front' && !front) return;
      if (d.side === 'back' && front) return;
      const xa = Math.max(Math.ceil((Math.min(a[ao + SX], b[bo + SX], c[co + SX]) - HALF) / SUB), 0);
      const xb = Math.min(Math.floor((Math.max(a[ao + SX], b[bo + SX], c[co + SX]) - HALF) / SUB), fr.sw - 1);
      const ya = Math.max(Math.ceil((Math.min(a[ao + SY], b[bo + SY], c[co + SY]) - HALF) / SUB), 0);
      const yb = Math.min(Math.floor((Math.max(a[ao + SY], b[bo + SY], c[co + SY]) - HALF) / SUB), fr.sh - 1);
      if (!(xa <= xb && ya <= yb)) return;
      const index = out.length / 4;
      for (let ty = Math.floor(ya / TILE); ty <= Math.floor(yb / TILE); ty++) {
        for (let tx = Math.floor(xa / TILE); tx <= Math.floor(xb / TILE); tx++) { pairTile.push(ty * fr.tilesX + tx); pairPrim.push(index); }
      }
      out.push(i0, i1, i2, front ? 0 : 1);
    };
    if (src.kind === 'tris') {
      const out = [], tris = src.tris, count = tris.length / 3;
      let poly = new Float64Array(12 * V), tmp = new Float64Array(12 * V);
      for (let k = 0; k < count; k++) {
        const t = (src.order ? src.order[k] : k) * 3;
        const i0 = tris[t], i1 = tris[t + 1], i2 = tris[t + 2];
        const ao = i0 * V, bo = i1 * V, co = i2 * V;
        const any = verts[ao + OUT] | verts[bo + OUT] | verts[co + OUT];
        if ((any & O_BAD) !== 0 || (verts[ao + OUT] & verts[bo + OUT] & verts[co + OUT]) !== 0) continue;
        if (any === 0) { emitTri(out, i0, i1, i2, verts, ao, verts, bo, verts, co); continue; }
        poly.set(verts.subarray(ao, ao + V), 0); poly.set(verts.subarray(bo, bo + V), V); poly.set(verts.subarray(co, co + V), 2 * V);
        let len = 3;
        for (const bit of PLANES) {
          if ((any & bit) === 0) continue;
          let m = 0;
          for (let i = 0; i < len; i++) {
            const p = i * V, q = ((i + 1) % len) * V;
            const dp = plane(poly, p, bit), dq = plane(poly, q, bit);
            if (dp >= 0) { tmp.set(poly.subarray(p, p + V), m * V); m++; }
            if ((dp >= 0) !== (dq >= 0)) {
              if (dp >= 0) cut(poly, p, poly, q, dp, dq, tmp, m * V); else cut(poly, q, poly, p, dq, dp, tmp, m * V);
              m++;
            }
          }
          const swap = poly; poly = tmp; tmp = swap;
          len = m;
          if (len < 3) break;
        }
        if (len < 3) continue;
        let ok = true;
        for (let i = 0; i < len; i++) {
          const p = i * V;
          if (!(poly[p + CW] > 0) || !(isFinite(poly[p]) && isFinite(poly[p + 1]) && isFinite(poly[p + 2]) && isFinite(poly[p + 3]))) ok = false;
        }
        if (!ok) continue;
        for (let i = 0; i < len; i++) project(poly, i * V, fr);
        const base = n + extras.length / V;
        for (let i = 1; i < len - 1; i++) emitTri(out, base, base + i, base + i + 1, poly, 0, poly, i * V, poly, (i + 1) * V);
        for (let i = 0; i < len * V; i++) extras.push(poly[i]);
      }
      ch.tris = out; ch.count = out.length / 4;
    } else if (src.kind === 'segs') {
      const out = [], segs = src.segs, count = segs.length / 2, dist = src.dist;
      const r = d.hw + 0.5;
      const lift = fr.bias * (0.5 + Math.min(d.hw, 4 * fr.ss));
      const end = [0, 0, 0, 0, 0, 0, 0, 0];
      for (let k = 0; k < count; k++) {
        const i0 = segs[k * 2], i1 = segs[k * 2 + 1];
        if (!(i0 < n && i1 < n)) continue;
        const a = i0 * V, b = i1 * V;
        const any = verts[a + OUT] | verts[b + OUT];
        if ((any & O_BAD) !== 0 || (verts[a + OUT] & verts[b + OUT]) !== 0) continue;
        let t0 = 0, t1 = 1;
        if (any !== 0) {
          for (const bit of PLANES) {
            if ((any & bit) === 0) continue;
            const da = plane(verts, a, bit), db = plane(verts, b, bit);
            if (da < 0) t0 = Math.max(t0, da / (da - db));
            else if (db < 0) t1 = Math.min(t1, da / (da - db));
          }
          if (!(t0 < t1)) continue;
        }
        let da = 0, db = 0;
        if (dist) { da = dist[k]; db = dist[k + 1]; }
        else if (d.dash) db = Math.sqrt((verts[b + WX] - verts[a + WX]) * (verts[b + WX] - verts[a + WX]) + (verts[b + WX + 1] - verts[a + WX + 1]) * (verts[b + WX + 1] - verts[a + WX + 1]) + (verts[b + WX + 2] - verts[a + WX + 2]) * (verts[b + WX + 2] - verts[a + WX + 2]));
        // An end of the clipped segment: x, y (samples), depth, 1/w, the length along the line, its colour.
        const ends = [];
        let ok = true;
        for (const t of [t0, t1]) {
          const c0 = verts[a] + (verts[b] - verts[a]) * t, c1 = verts[a + 1] + (verts[b + 1] - verts[a + 1]) * t, c2 = verts[a + 2] + (verts[b + 2] - verts[a + 2]) * t, c3 = verts[a + 3] + (verts[b + 3] - verts[a + 3]) * t;
          if (!(c3 > 0)) { ok = false; break; }
          const iw = 1 / c3;
          const x = (c0 * iw * 0.5 + 0.5) * fr.sw;
          const y = (0.5 - c1 * iw * 0.5) * fr.sh;
          const z = Math.max(c2 * iw + lift * (fr.persp ? fr.proj[14] * iw : fr.proj[10]), -1);
          if (!(isFinite(x) && isFinite(y) && isFinite(z))) { ok = false; break; }
          end[0] = x; end[1] = y; end[2] = z; end[3] = iw; end[4] = da + (db - da) * t;
          if (d.vcol) {
            end[5] = d.base[0] * (verts[a + COL] + (verts[b + COL] - verts[a + COL]) * t);
            end[6] = d.base[1] * (verts[a + COL + 1] + (verts[b + COL + 1] - verts[a + COL + 1]) * t);
            end[7] = d.base[2] * (verts[a + COL + 2] + (verts[b + COL + 2] - verts[a + COL + 2]) * t);
          } else { end[5] = d.base[0]; end[6] = d.base[1]; end[7] = d.base[2]; }
          ends.push(end.slice());
        }
        if (!ok) continue;
        const p = ends[0], q = ends[1];
        // Its tiles: those of its box whose middle is near enough to the segment.
        const span = tileSpan(fr, Math.min(p[0], q[0]) - r, Math.max(p[0], q[0]) + r, Math.min(p[1], q[1]) - r, Math.max(p[1], q[1]) + r);
        if (!span) continue;
        const reach = r + TILE * 0.7072;
        const dx = q[0] - p[0], dy = q[1] - p[1];
        const len2 = dx * dx + dy * dy;
        const index = out.length / 16;
        for (let ty = span[2]; ty <= span[3]; ty++) {
          for (let tx = span[0]; tx <= span[1]; tx++) {
            const cx = tx * TILE + TILE / 2, cy = ty * TILE + TILE / 2;
            let t = len2 > 0 ? ((cx - p[0]) * dx + (cy - p[1]) * dy) / len2 : 0;
            t = clamp01(t);
            const ex = cx - (p[0] + t * dx), ey = cy - (p[1] + t * dy);
            if (ex * ex + ey * ey <= reach * reach) { pairTile.push(ty * fr.tilesX + tx); pairPrim.push(index); }
          }
        }
        // x0 y0 z0 iw0 x1 y1 z1 iw1 d0 d1 c0 c1
        out.push(p[0], p[1], p[2], p[3], q[0], q[1], q[2], q[3], p[4], q[4], p[5], p[6], p[7], q[5], q[6], q[7]);
      }
      ch.lines = out; ch.count = out.length / 16;
    } else {
      const out = [], points = src.points;
      for (let k = 0; k < points.length; k++) {
        if (!(points[k] < n)) continue;
        const v = points[k] * V;
        if (verts[v + OUT] !== 0 || verts[v + SZ] > 1) continue;
        const size = d.attenuate ? d.size * (fr.unitsH / 2) * verts[v + IW] : d.size;
        const r = size * fr.spu / 2;
        if (!(r > 0) || !isFinite(r)) continue;
        const lift = fr.bias * (0.5 + Math.min(r, 4 * fr.ss));
        const z = Math.max(verts[v + SZ] + lift * (fr.persp ? fr.proj[14] * verts[v + IW] : fr.proj[10]), -1);
        const x = verts[v + SX] / SUB, y = verts[v + SY] / SUB;
        const reach = Math.max(r, 0.5) + 0.5;
        const span = tileSpan(fr, x - reach, x + reach, y - reach, y + reach);
        if (!span) continue;
        const index = out.length / 7;
        for (let ty = span[2]; ty <= span[3]; ty++) for (let tx = span[0]; tx <= span[1]; tx++) { pairTile.push(ty * fr.tilesX + tx); pairPrim.push(index); }
        if (d.vcol) out.push(x, y, z, r, d.base[0] * verts[v + COL], d.base[1] * verts[v + COL + 1], d.base[2] * verts[v + COL + 2]);
        else out.push(x, y, z, r, d.base[0], d.base[1], d.base[2]);
      }
      ch.points = out; ch.count = out.length / 7;
    }
    const [offsets, items] = bins(pairTile, pairPrim, tiles);
    ch.offsets = offsets; ch.items = items;
    return ch;
  }

  // ---------- stage 3: a tile ----------
  // One sample: over what's there (premultiplied linear light), at alpha a.
  function put(color, i, r, g, b, a) {
    const q = i * 4;
    if (a >= 1) { color[q] = r; color[q + 1] = g; color[q + 2] = b; color[q + 3] = 1; }
    else {
      const k = 1 - a;
      color[q] = r * a + color[q] * k;
      color[q + 1] = g * a + color[q + 1] * k;
      color[q + 2] = b * a + color[q + 2] * k;
      color[q + 3] = a + color[q + 3] * k;
    }
  }

  // Depths this close (plus what a triangle's depth changes over TIE_SNAP of the steps its corners are snapped to) are
  // one surface: where two objects' surfaces coincide, the object later in the scene is drawn (raster.rs's TIE).
  const TIE = 4.0e-7, TIE_SNAP = 1.5, NOBODY = 4294967295;
  function rasterTri(fr, ch, t, tile, color, depth, owner) {
    const d = ch.d, n = d.n, tris = ch.tris;
    const i0 = tris[t], i1 = tris[t + 1], i2 = tris[t + 2], back = tris[t + 3] === 1;
    const A = i0 < n ? d.verts : ch.extras, a = (i0 < n ? i0 : i0 - n) * V;
    let B = i1 < n ? d.verts : ch.extras, b = (i1 < n ? i1 : i1 - n) * V;
    let C = i2 < n ? d.verts : ch.extras, c = (i2 < n ? i2 : i2 - n) * V;
    // One normal for the triangle, turned to the viewer.
    let fx = 0, fy = 0, fz = 0;
    if (d.flat && d.mode !== 'unlit') {
      const ux = B[b + WX] - A[a + WX], uy = B[b + WX + 1] - A[a + WX + 1], uz = B[b + WX + 2] - A[a + WX + 2];
      const vx = C[c + WX] - A[a + WX], vy = C[c + WX + 1] - A[a + WX + 1], vz = C[c + WX + 2] - A[a + WX + 2];
      const f = normalize(uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
      fx = f[0]; fy = f[1]; fz = f[2];
      if (d.flip !== back) { fx = -fx; fy = -fy; fz = -fz; }
    }
    let area = (B[b + SX] - A[a + SX]) * (C[c + SY] - A[a + SY]) - (C[c + SX] - A[a + SX]) * (B[b + SY] - A[a + SY]);
    if (area < 0) {
      const S = B, s = b;
      B = C; b = c; C = S; c = s;
      area = -area;
    }
    const x0 = A[a + SX], y0 = A[a + SY], x1 = B[b + SX], y1 = B[b + SY], x2 = C[c + SX], y2 = C[c + SY];
    const xmin = Math.max(Math.ceil((Math.min(x0, x1, x2) - HALF) / SUB), tile.x0);
    const xmax = Math.min(Math.floor((Math.max(x0, x1, x2) - HALF) / SUB), tile.x1 - 1);
    const ymin = Math.max(Math.ceil((Math.min(y0, y1, y2) - HALF) / SUB), tile.y0);
    const ymax = Math.min(Math.floor((Math.max(y0, y1, y2) - HALF) / SUB), tile.y1 - 1);
    if (xmin > xmax || ymin > ymax) return;
    // Edge functions E = a·X + b·Y + c over sample centres (X = 16x + 8), positive inside; e0 is v0's weight.
    const a0 = y1 - y2, b0 = x2 - x1, a1 = y2 - y0, b1 = x0 - x2, a2 = y0 - y1, b2 = x1 - x0;
    const c0 = -(a0 * x1 + b0 * y1), c1 = -(a1 * x2 + b1 * y2), c2 = -(a2 * x0 + b2 * y0);
    // A sample exactly on an edge belongs to the triangle whose left or top edge it is.
    const t0 = a0 > 0 || (a0 === 0 && b0 > 0) ? 0 : 1;
    const t1 = a1 > 0 || (a1 === 0 && b1 > 0) ? 0 : 1;
    const t2 = a2 > 0 || (a2 === 0 && b2 > 0) ? 0 : 1;
    const xl = xmin * SUB + HALF, xr = xmax * SUB + HALF, yt = ymin * SUB + HALF, yb = ymax * SUB + HALF;
    // No sample of this tile is inside an edge whose best corner is outside it.
    if (a0 * (a0 > 0 ? xr : xl) + b0 * (b0 > 0 ? yb : yt) + c0 < t0
      || a1 * (a1 > 0 ? xr : xl) + b1 * (b1 > 0 ? yb : yt) + c1 < t1
      || a2 * (a2 > 0 ? xr : xl) + b2 * (b2 > 0 ? yb : yt) + c2 < t2) return;
    const inv = 1 / area;
    const s0 = a0 * SUB, s1 = a1 * SUB, s2 = a2 * SUB;
    const sign = back ? -1 : 1;
    const view = fr.view, cam = fr.cam, base = d.base, vcol = d.vcol, mode = d.mode, flat = d.flat, persp = fr.persp;
    const depthTest = d.depthTest, depthWrite = d.depthWrite, opacity = d.opacity;
    const z0 = A[a + SZ], z1 = B[b + SZ], z2 = C[c + SZ], iw0 = A[a + IW], iw1 = B[b + IW], iw2 = C[c + IW];
    // How close another object's depth must be to count as this surface.
    let tie = Math.fround(TIE + TIE_SNAP * (Math.abs((a0 * z0 + a1 * z1 + a2 * z2) * inv) + Math.abs((b0 * z0 + b1 * z1 + b2 * z2) * inv)));
    if (!isFinite(tie)) tie = Math.fround(TIE);
    const me = d.index;
    const ambient = fr.ambient, ground = fr.ground, lights = fr.lights;
    for (let y = ymin; y <= ymax; y++) {
      const py = y * SUB + HALF;
      let e0 = a0 * xl + b0 * py + c0;
      let e1 = a1 * xl + b1 * py + c1;
      let e2 = a2 * xl + b2 * py + c2;
      const row = (y - tile.y0) * TILE;
      for (let x = xmin; x <= xmax; x++) {
        const f0 = e0, f1 = e1, f2 = e2;
        e0 += s0; e1 += s1; e2 += s2;
        if (!(f0 >= t0 && f1 >= t1 && f2 >= t2)) continue;
        const l0 = f0 * inv, l1 = f1 * inv, l2 = f2 * inv;
        const z = l0 * z0 + l1 * z1 + l2 * z2;
        const i = row + (x - tile.x0);
        if (!(z <= 1)) continue;
        if (depthTest) {
          const zf = Math.fround(z), at = depth[i], by = owner[i];
          // Another object's surface lying in this one: the later of the two in the scene is drawn.
          const tied = depthWrite && by !== NOBODY && by !== me && Math.abs(Math.fround(zf - at)) <= tie;
          if (tied ? by > me : !(zf <= at)) continue;
        }
        // Perspective-correct weights.
        const p0 = l0 * iw0, p1 = l1 * iw1, p2 = l2 * iw2;
        const r = 1 / (p0 + p1 + p2);
        const w0 = p0 * r, w1 = p1 * r, w2 = p2 * r;
        let ar = base[0], ag = base[1], ab = base[2];
        if (vcol) {
          ar *= w0 * A[a + COL] + w1 * B[b + COL] + w2 * C[c + COL];
          ag *= w0 * A[a + COL + 1] + w1 * B[b + COL + 1] + w2 * C[c + COL + 1];
          ab *= w0 * A[a + COL + 2] + w1 * B[b + COL + 2] + w2 * C[c + COL + 2];
        }
        let cr, cg, cb;
        if (mode === 'unlit') { cr = clamp01(ar); cg = clamp01(ag); cb = clamp01(ab); }
        else {
          let nx, ny, nz;
          if (flat) { nx = fx; ny = fy; nz = fz; }
          else {
            const ux = w0 * A[a + NX] + w1 * B[b + NX] + w2 * C[c + NX], uy = w0 * A[a + NX + 1] + w1 * B[b + NX + 1] + w2 * C[c + NX + 1], uz = w0 * A[a + NX + 2] + w1 * B[b + NX + 2] + w2 * C[c + NX + 2];
            const l = Math.sqrt(ux * ux + uy * uy + uz * uz);
            if (l > 0 && isFinite(l)) { nx = ux / l * sign; ny = uy / l * sign; nz = uz / l * sign; } else { nx = 0 * sign; ny = 0 * sign; nz = 0 * sign; }
          }
          if (mode === 'normal') {
            // Three.js's MeshNormalMaterial: the view-space normal, packed to 0–1, as the display's colour.
            cr = DECODE[Math.floor(clamp01((view[0] * nx + view[4] * ny + view[8] * nz) * 0.5 + 0.5) * DECODE_STEPS + 0.5)];
            cg = DECODE[Math.floor(clamp01((view[1] * nx + view[5] * ny + view[9] * nz) * 0.5 + 0.5) * DECODE_STEPS + 0.5)];
            cb = DECODE[Math.floor(clamp01((view[2] * nx + view[6] * ny + view[10] * nz) * 0.5 + 0.5) * DECODE_STEPS + 0.5)];
          } else {
            let tx, ty, tz;
            if (persp) {
              const qx = cam[0] - (w0 * A[a + WX] + w1 * B[b + WX] + w2 * C[c + WX]), qy = cam[1] - (w0 * A[a + WX + 1] + w1 * B[b + WX + 1] + w2 * C[c + WX + 1]), qz = cam[2] - (w0 * A[a + WX + 2] + w1 * B[b + WX + 2] + w2 * C[c + WX + 2]);
              const l = Math.sqrt(qx * qx + qy * qy + qz * qz);
              if (l > 0 && isFinite(l)) { tx = qx / l; ty = qy / l; tz = qz / l; } else { tx = 0; ty = 0; tz = 0; }
            } else { tx = fr.toward[0]; ty = fr.toward[1]; tz = fr.toward[2]; }
            // The sample's colour from its normal, the direction to the viewer and its albedo, in linear light.
            let mr = ambient[0], mg = ambient[1], mb = ambient[2];
            if (ground) {
              const k = 0.5 + 0.5 * ny;
              mr = ground[0] + (ambient[0] - ground[0]) * k; mg = ground[1] + (ambient[1] - ground[1]) * k; mb = ground[2] + (ambient[2] - ground[2]) * k;
            }
            cr = ar * mr; cg = ag * mg; cb = ab * mb;
            for (let li = 0; li < lights.length; li++) {
              const L = lights[li];
              const ndl = nx * L[0] + ny * L[1] + nz * L[2];
              if (ndl > 0) {
                const hx = L[0] + tx, hy = L[1] + ty, hz = L[2] + tz;
                const hl = Math.sqrt(hx * hx + hy * hy + hz * hz);
                let s = 0;
                if (hl > 0) {
                  const ndh = (nx * hx + ny * hy + nz * hz) / hl;
                  if (ndh > 0) {
                    const q2 = ndh * ndh, q4 = q2 * q2, q8 = q4 * q4, q16 = q8 * q8;
                    s = SPECULAR * (q16 * q16);
                  }
                }
                cr += L[3] * (ar * ndl + s);
                cg += L[4] * (ag * ndl + s);
                cb += L[5] * (ab * ndl + s);
              }
            }
            cr = clamp01(cr); cg = clamp01(cg); cb = clamp01(cb);
          }
        }
        put(color, i, cr, cg, cb, opacity);
        if (depthWrite) { depth[i] = z; owner[i] = me; }
      }
    }
  }

  function rasterLine(ch, k, tile, color, depth, owner) {
    const d = ch.d, L = ch.lines;
    const x0 = L[k], y0 = L[k + 1], z0 = L[k + 2], iw0 = L[k + 3], x1 = L[k + 4], y1 = L[k + 5], z1 = L[k + 6], iw1 = L[k + 7], d0 = L[k + 8], d1 = L[k + 9];
    const hw = d.hw, r = hw + 0.5;
    const dx = x1 - x0, dy = y1 - y0;
    const len2 = dx * dx + dy * dy, len = Math.sqrt(len2);
    const ymin = Math.max(Math.floor(Math.min(y0, y1) - r), tile.y0), ymax = Math.min(Math.ceil(Math.max(y0, y1) + r), tile.y1 - 1);
    const xlo = Math.max(Math.floor(Math.min(x0, x1) - r), tile.x0), xhi = Math.min(Math.ceil(Math.max(x0, x1) + r), tile.x1 - 1);
    const dash = d.dash, vcol = d.vcol, opacity = d.opacity;
    for (let y = ymin; y <= ymax; y++) {
      const py = y + 0.5;
      let xmin = xlo, xmax = xhi;
      if (Math.abs(dy) > 1e-9) {
        // The row's samples within r of the line through the segment.
        const m = (py - y0) * dx;
        const xa = x0 + (m - r * len) / dy, xb = x0 + (m + r * len) / dy;
        xmin = Math.max(xmin, Math.floor(Math.min(xa, xb) - 0.5));
        xmax = Math.min(xmax, Math.ceil(Math.max(xa, xb) - 0.5));
      }
      const row = (y - tile.y0) * TILE;
      for (let x = xmin; x <= xmax; x++) {
        const px = x + 0.5;
        const t = len2 > 0 ? clamp01(((px - x0) * dx + (py - y0) * dy) / len2) : 0;
        const ex = px - (x0 + t * dx), ey = py - (y0 + t * dy);
        const dist = Math.sqrt(ex * ex + ey * ey);
        // The part of the sample's width the stroke covers.
        const cov = Math.min(hw, dist + 0.5) - Math.max(-hw, dist - 0.5);
        if (!(cov > 0)) continue;
        const z = z0 + t * (z1 - z0);
        const i = row + (x - tile.x0);
        if (!(z <= 1) || (d.depthTest && !(Math.fround(z) <= depth[i]))) continue;
        // Along the segment in space, not on the screen.
        const q0 = (1 - t) * iw0, q1 = t * iw1;
        const tp = q1 / (q0 + q1);
        if (dash) {
          const at = d0 + tp * (d1 - d0), period = dash[0] + dash[1];
          if (at - Math.floor(at / period) * period >= dash[0]) continue;
        }
        let cr = L[k + 10], cg = L[k + 11], cb = L[k + 12];
        if (vcol) {
          cr = clamp01(cr + tp * (L[k + 13] - cr)); cg = clamp01(cg + tp * (L[k + 14] - cg)); cb = clamp01(cb + tp * (L[k + 15] - cb));
        }
        put(color, i, cr, cg, cb, cov < 1 ? cov * opacity : opacity);
        if (d.depthWrite && cov >= 0.5) { depth[i] = z; owner[i] = NOBODY; }
      }
    }
  }

  function rasterPoint(ch, k, tile, color, depth, owner) {
    const d = ch.d, P = ch.points;
    const x0 = P[k], y0 = P[k + 1], z = P[k + 2], pr = P[k + 3];
    // A disc under a sample across is a sample-wide disc, fainter.
    const r = Math.max(pr, 0.5);
    const faint = pr < 0.5 ? (pr / 0.5) * (pr / 0.5) : 1;
    const reach = r + 0.5;
    const ymin = Math.max(Math.floor(y0 - reach), tile.y0), ymax = Math.min(Math.ceil(y0 + reach), tile.y1 - 1);
    const xmin = Math.max(Math.floor(x0 - reach), tile.x0), xmax = Math.min(Math.ceil(x0 + reach), tile.x1 - 1);
    const cr = clamp01(P[k + 4]), cg = clamp01(P[k + 5]), cb = clamp01(P[k + 6]);
    for (let y = ymin; y <= ymax; y++) {
      const ey = y + 0.5 - y0;
      const row = (y - tile.y0) * TILE;
      for (let x = xmin; x <= xmax; x++) {
        const ex = x + 0.5 - x0;
        const cov = clamp01(reach - Math.sqrt(ex * ex + ey * ey));
        if (!(cov > 0)) continue;
        const i = row + (x - tile.x0);
        if (d.depthTest && !(Math.fround(z) <= depth[i])) continue;
        put(color, i, cr, cg, cb, cov * faint * d.opacity);
        if (d.depthWrite && cov >= 0.5) { depth[i] = z; owner[i] = NOBODY; }
      }
    }
  }

  // ---------- a frame ----------
  function renderScene(cache, shape, getBuffer, width, height, quality) {
    tables();
    shape = shape || {};
    width = Math.max(0, Math.floor(+width || 0)); height = Math.max(0, Math.floor(+height || 0));
    const data = new Uint8ClampedArray(width * height * 4);
    const image = { width, height, data };
    if (width === 0 || height === 0) return image;
    const ss = quality === 'interactive' ? 1 : 2;
    const sw = width * ss, sh = height * ss;
    const view = list(shape.view, 16, IDENTITY), proj = list(shape.projection, 16, IDENTITY);
    const bg = new Float32Array(4);
    const bgc = parseHex(shape.background);
    if (bgc && bgc.every(isFinite)) {
      const a = clamp01(bgc[3]);
      bg[0] = srgbToLinear(bgc[0]) * a; bg[1] = srgbToLinear(bgc[1]) * a; bg[2] = srgbToLinear(bgc[2]) * a; bg[3] = a;
    }
    const sceneW = num(shape.w, 0), sceneH = num(shape.h, 0);
    const spu = sceneW > 0 && isFinite(sceneW) ? sw / sceneW : ss;
    const bias = BIAS * 2 / (Math.abs(proj[5]) * sh);
    // The camera's place in the world: the view matrix is a rotation and a translation, so eye = −Rᵀ t.
    const tr = [view[12], view[13], view[14]];
    let cam = [-(view[0] * tr[0] + view[1] * tr[1] + view[2] * tr[2]), -(view[4] * tr[0] + view[5] * tr[1] + view[6] * tr[2]), -(view[8] * tr[0] + view[9] * tr[1] + view[10] * tr[2])];
    if (!cam.every(isFinite)) cam = [0, 0, 0];
    const lights = [];
    for (const l of Array.isArray(shape.lights) ? shape.lights : []) {
      const dir = list(l && l.direction, 3, [0, 1, 0]), col = list(l && l.color, 3, [1, 1, 1]);
      const nd = normalize(dir[0], dir[1], dir[2]);
      if ((nd[0] !== 0 || nd[1] !== 0 || nd[2] !== 0) && col.every(isFinite)) lights.push([nd[0], nd[1], nd[2], col[0], col[1], col[2]]);
    }
    const fr = {
      sw, sh, ss, tilesX: Math.ceil(sw / TILE), tilesY: Math.ceil(sh / TILE),
      vp: mul(proj, view), view, proj, persp: proj[11] !== 0, cam,
      toward: normalize(view[2], view[6], view[10]),
      ambient: list(shape.ambient, 3, [0.5, 0.5, 0.5]), ground: list(shape.ground, 3, null), lights,
      spu, unitsH: sceneH > 0 && isFinite(sceneH) ? sceneH : sh / spu,
      bias: isFinite(bias) ? bias : 0,
    };

    // The order objects are drawn in: opaque ones by `order`, meshes before lines and points (whose soft
    // edges blend over what's behind), near to far; then transparent ones by `order`, far to near.
    const slots = [];
    const objects = Array.isArray(shape.objects) ? shape.objects : [];
    for (let index = 0; index < objects.length; index++) {
      const o = readObject(objects[index]);
      let prep = cache.get(o.geometry);
      if (prep === undefined) {
        const g = getBuffer ? getBuffer(o.geometry) : null;
        // A buffer that isn't there is asked for again next frame; one that is, is kept.
        if (g == null) continue;
        prep = prepare(g);
        cache.set(o.geometry, prep);
      }
      if (o.kind === 'unknown' || !(o.opacity > 0) || !o.matrix.every(isFinite)) continue;
      const m = o.matrix, c = prep.center;
      const wx = m[0] * c[0] + m[4] * c[1] + m[8] * c[2] + m[12], wy = m[1] * c[0] + m[5] * c[1] + m[9] * c[2] + m[13], wz = m[2] * c[0] + m[6] * c[1] + m[10] * c[2] + m[14];
      const row = fr.persp ? 3 : 2;
      const depth = fr.vp[row] * wx + fr.vp[4 + row] * wy + fr.vp[8 + row] * wz + fr.vp[12 + row];
      slots.push({ o, prep, blend: o.opacity < 1, cls: o.kind !== 'mesh' || o.wireframe ? 1 : 0, depth: isFinite(depth) ? depth : 0, order: isFinite(o.order) ? o.order : 0, index });
    }
    slots.sort((a, b) => {
      if (a.blend !== b.blend) return a.blend ? 1 : -1;
      if (a.order !== b.order) return a.order < b.order ? -1 : 1;
      if (!a.blend && a.cls !== b.cls) return a.cls - b.cls;
      if (a.depth !== b.depth) return (a.depth < b.depth) !== a.blend ? -1 : 1;
      return a.index - b.index;
    });
    const chunks = slots.map(s => { const d = drawObject(fr, s.o, s.prep); d.index = s.index; return chunk(fr, d); });

    const color = new Float32Array(TILE * TILE * 4), depth = new Float32Array(TILE * TILE), owner = new Uint32Array(TILE * TILE);
    const clear = bg[3] > 0;
    const inv = 1 / (ss * ss);
    for (let ty = 0; ty < fr.tilesY; ty++) {
      for (let tx = 0; tx < fr.tilesX; tx++) {
        const t = ty * fr.tilesX + tx;
        let any = clear;
        for (let c = 0; c < chunks.length && !any; c++) if (chunks[c].offsets[t] !== chunks[c].offsets[t + 1]) any = true;
        if (!any) continue;
        const tile = { x0: tx * TILE, y0: ty * TILE, x1: Math.min((tx + 1) * TILE, sw), y1: Math.min((ty + 1) * TILE, sh) };
        for (let i = 0; i < color.length; i += 4) { color[i] = bg[0]; color[i + 1] = bg[1]; color[i + 2] = bg[2]; color[i + 3] = bg[3]; }
        depth.fill(1);
        owner.fill(NOBODY);
        for (const ch of chunks) {
          const from = ch.offsets[t], to = ch.offsets[t + 1], items = ch.items;
          if (ch.kind === 'tris') for (let k = from; k < to; k++) rasterTri(fr, ch, items[k] * 4, tile, color, depth, owner);
          else if (ch.kind === 'segs') for (let k = from; k < to; k++) rasterLine(ch, items[k] * 16, tile, color, depth, owner);
          else for (let k = from; k < to; k++) rasterPoint(ch, items[k] * 7, tile, color, depth, owner);
        }
        // The tile's samples averaged to pixels: sRGB bytes with straight alpha.
        const w = (tile.x1 - tile.x0) / ss, h = (tile.y1 - tile.y0) / ss;
        const ox = tile.x0 / ss, oy = tile.y0 / ss;
        for (let py = 0; py < h; py++) {
          for (let px = 0; px < w; px++) {
            let r = 0, g = 0, b = 0, a = 0;
            for (let sy = 0; sy < ss; sy++) {
              for (let sx = 0; sx < ss; sx++) {
                const i = ((py * ss + sy) * TILE + px * ss + sx) * 4;
                r += color[i]; g += color[i + 1]; b += color[i + 2]; a += color[i + 3];
              }
            }
            if (!(a > 0)) continue;
            const o = ((oy + py) * width + ox + px) * 4;
            data[o] = ENCODE[Math.floor(clamp01(r / a) * ENCODE_STEPS + 0.5)];
            data[o + 1] = ENCODE[Math.floor(clamp01(g / a) * ENCODE_STEPS + 0.5)];
            data[o + 2] = ENCODE[Math.floor(clamp01(b / a) * ENCODE_STEPS + 0.5)];
            data[o + 3] = Math.floor(clamp01(a * inv) * 255 + 0.5);
          }
        }
      }
    }
    return image;
  }

  function create() {
    const cache = new Map();
    return {
      render: (shape, getBuffer, pixelWidth, pixelHeight, quality) => renderScene(cache, shape, getBuffer, pixelWidth, pixelHeight, quality),
      // Drops the prepared buffers `keep(id)` doesn't want (all of them without a function).
      forget(keep) { for (const id of [...cache.keys()]) if (!keep || !keep(id)) cache.delete(id); },
      get size() { return cache.size; },
    };
  }
  const shared = create();
  global.Scene3dRaster = { render: shared.render, forget: shared.forget, create, srgbToLinear, linearToSrgb };
})(typeof globalThis !== 'undefined' ? globalThis : this);
