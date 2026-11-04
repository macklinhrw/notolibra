/* Notolibra explainer runtime, for browsers (format version 3).
 *
 * Built by scripts/learn/build_runtime.py from core.js (the figure engine)
 * and browser.js (the browser host), beside this file in
 * native/crates/learn/explainer: edit those, not this.
 *
 * An explainer is a strict subset of HTML plus figure programs
 * (docs/learn-explainer-format.md). The app draws the same file natively;
 * this script draws it in any browser, in the house style, and lists
 * anything the format doesn't have at the top of the page. It sits beside
 * the explainers, in the lesson's Content folder, and the app keeps it
 * current there.
 */

// ===== core.js =====
/* Notolibra explainer figure engine (format version 3).
 *
 * The figure API (`figure`, `f`) and the format's drawing components, in
 * plain JavaScript with nothing of a browser: no DOM, no timers, no clock.
 * A figure's setup and draw produce frames (plain data: shapes, controls,
 * parts, the readout), which a host draws: browser.js as SVG and HTML, the
 * app with gpui. The frame contract is in docs/learn-explainer-native.md;
 * the API in docs/learn-explainer-format.md.
 */
(function (global) {
  'use strict';

  // ---------- the palette's names, the style keys and their defaults ----------
  const HUES = ['blue', 'green', 'red', 'cyan', 'pink', 'violet'];
  const NEUTRALS = ['ink', 'muted', 'faint', 'edge', 'line', 'bg', 'card', 'raised'];
  const COLOURS = [...HUES, ...NEUTRALS, ...HUES.map(h => h + '-soft')];
  const COLOUR_SET = new Set(COLOURS);
  const STYLE_KEYS = new Set(['fill', 'stroke', 'stroke-width', 'stroke-dasharray', 'stroke-linecap', 'stroke-linejoin', 'opacity', 'fill-opacity', 'stroke-opacity', 'rx', 'font-size', 'font-weight', 'font-style', 'font-family', 'text-anchor', 'head', 'drag', 'cursor']);
  // A shape's resolved style, `s`, names the keys shortly (the host maps them back).
  const SHORT = {
    fill: 'fill', stroke: 'stroke', 'stroke-width': 'width', 'stroke-dasharray': 'dash', 'stroke-linecap': 'linecap', 'stroke-linejoin': 'linejoin',
    opacity: 'opacity', 'fill-opacity': 'fillOpacity', 'stroke-opacity': 'strokeOpacity', rx: 'rx',
    'font-size': 'size', 'font-weight': 'weight', 'font-style': 'style', 'font-family': 'font', 'text-anchor': 'anchor', cursor: 'cursor',
  };
  const kebab = k => k.replace(/[A-Z]/g, m => '-' + m.toLowerCase());
  const DEFAULTS = {
    rect: { fill: 'raised', stroke: 'edge', 'stroke-width': 1.5, rx: 8 },
    circle: { fill: 'raised', stroke: 'edge', 'stroke-width': 1.5 },
    ellipse: { fill: 'raised', stroke: 'edge', 'stroke-width': 1.5 },
    polygon: { fill: 'raised', stroke: 'edge', 'stroke-width': 1.5 },
    line: { stroke: 'faint', 'stroke-width': 2 },
    arrow: { stroke: 'faint', 'stroke-width': 2 },
    path: { fill: 'none', stroke: 'faint', 'stroke-width': 2 },
    polyline: { fill: 'none', stroke: 'faint', 'stroke-width': 2, 'stroke-linejoin': 'round' },
    text: { fill: 'ink', 'font-size': 14 },
  };
  const FONTS = new Set(['mono', 'sans', 'serif']);
  const CODE_MARKS = ['deleted', 'changed', 'added', 'pending'];
  const escape = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

  // ---------- form values, as a browser's inputs keep them ----------
  // A valid floating-point number (HTML's), or null.
  const FLOAT = /^-?(?:\d+(?:\.\d+)?|\.\d+)(?:[eE][-+]?\d+)?$/;
  const parseFloatValue = v => { const s = String(v); return FLOAT.test(s) ? parseFloat(s) : null; };
  const decimals = x => { const m = /^-?\d*(?:\.(\d+))?(?:e([-+]\d+))?$/i.exec(String(x)); return m ? Math.max(0, (m[1] || '').length - +(m[2] || 0)) : 0; };
  // A range input's value: clamped to [min, max] and on a step from min (as a browser rounds it).
  function rangeInput(min0, max0, step0) {
    const min = parseFloatValue(min0) ?? 0;
    const max = Math.max(min, parseFloatValue(max0) ?? 100);
    const anyStep = String(step0).toLowerCase() === 'any';
    const parsedStep = parseFloatValue(step0);
    const step = anyStep ? null : parsedStep > 0 ? parsedStep : 1;
    const places = step == null ? 0 : Math.min(100, Math.max(decimals(min), decimals(step)));
    const onStep = n => +(min + n * step).toFixed(places);
    return v => {
      let x = v == null ? null : parseFloatValue(v);
      if (x == null) x = min + (max - min) / 2;
      x = Math.max(min, Math.min(max, x));
      if (step == null) return x;
      const n = Math.round((x - min) / step);
      let r = onStep(n);
      if (r > max) r = onStep(n - 1); else if (r < min) r = onStep(n + 1);
      return r;
    };
  }
  // A text field's value: a string without line breaks.
  const textValue = v => (v == null ? '' : String(v)).replace(/[\r\n]/g, '');

  // A line of HTML: its comment muted, if it starts outside any tag's span.
  function muteHtmlComment(line, comment) {
    const mark = comment.source.startsWith('(#') ? '#' : '//';
    let depth = 0;
    for (let i = 0; i < line.length; i++) {
      if (line[i] === '<') {
        const close = line[i + 1] === '/', end = line.indexOf('>', i);
        if (end < 0) break;
        depth += close ? -1 : (line[end - 1] === '/' ? 0 : 1);
        i = end;
      } else if (depth === 0 && line.startsWith(mark, i)) {
        return line.slice(0, i) + '<span class="comment">' + line.slice(i) + '</span>';
      }
    }
    return line;
  }

  /** ExplainerCore.create(host): an engine for one page's figures (see the frame contract). */
  function create(host) {
    const figures = [];
    const at = index => {
      const fig = figures[index];
      if (!fig) throw new Error(`no figure ${index}`);
      return fig;
    };
    return {
      define(options, setup) {
        if (typeof options === 'function') { setup = options; options = {}; }
        figures.push(makeFigure(host, options || {}, setup));
        return figures.length - 1;
      },
      mount: index => at(index).mount(),
      event: (index, event) => at(index).event(event || {}),
      tick: index => at(index).tick(),
      pending: index => at(index).pending(),
      animating: index => at(index).animating(),
      due: index => at(index).due(),
      get count() { return figures.length; },
    };
  }

  // ---------- one figure ----------
  function makeFigure(host, options, setup) {
    let W = options.width || 760, H = options.height || 300;
    let root = [], stack = [root], handles = new Map(), handleSerial = 0, dragging = null;
    let draw = null, readoutHtml = null, failed = false, error = null, mounted = false;
    let problems = [];
    const controls = [], before = [], after = [], marks = [], plays = [];
    const timers = new Map();
    let timerSerial = 0, controlSerial = 0;
    const problem = what => { problems.push(what); };
    const nextId = () => 'c' + controlSerial++;

    function fail(e) {
      if (failed) return;
      failed = true;
      problem(String(e && e.message || e));
      error = String(e && e.stack || e);
      timers.clear();
      for (const p of plays) p.start = null;
    }
    function guard(fn) {
      try { fn && fn(); } catch (e) { fail(e); }
    }
    function colour(v, key) {
      if (v == null || v === 'none' || typeof v === 'number') return v;
      if (!COLOUR_SET.has(v)) problem(`${key} "${v}" isn't a colour of the palette`);
      return v;
    }
    // A style as written (SVG's names, or camelCase), with its kind's defaults: [s, drag].
    function resolve(kind, style) {
      const s = Object.assign({}, DEFAULTS[kind]);
      for (const [k0, v] of Object.entries(style || {})) {
        const k = kebab(k0);
        if (!STYLE_KEYS.has(k)) { problem(`"${k0}" isn't a style the format has`); continue; }
        s[k] = v;
      }
      const out = {};
      let drag = null;
      for (const [k, v] of Object.entries(s)) {
        if (v == null || k === 'head') continue;
        if (k === 'drag') drag = v;
        else if (k === 'fill' || k === 'stroke') out[k] = colour(v, k);
        else if (k === 'font-family') { if (!FONTS.has(v)) problem(`font-family "${v}" isn't mono, sans or serif`); out.font = v; }
        else out[SHORT[k]] = v;
      }
      return [out, drag];
    }
    function add(k, kind, geometry, style) {
      const [s, drag] = resolve(kind, style);
      return place(Object.assign({ k }, geometry, { s }), drag);
    }
    // A shape into the drawing (or the group being drawn); one with a drag function becomes a handle.
    function place(shape, drag) {
      if (drag != null) {
        const id = 'h' + handleSerial++;
        handles.set(id, drag);
        shape.drag = id; shape.cursor = 'grab';
      }
      stack[stack.length - 1].push(shape);
      return shape;
    }
    function spans(content) {
      if (!Array.isArray(content)) return [{ t: String(content) }];
      return content.map(seg => {
        const [t, st] = Array.isArray(seg) ? seg : [seg, null];
        const span = { t: String(t) };
        for (const [k0, v] of Object.entries(st || {})) {
          const k = kebab(k0);
          if (k === 'fill') { colour(v, k); if (v != null) span.fill = v; }
          else if (k === 'font-weight' || k === 'font-style' || k === 'font-size') { if (v != null) span[SHORT[k]] = v; }
          else problem(`"${k0}" isn't a style a text span has`);
        }
        return span;
      });
    }
    function measure(content, style) {
      const [s] = resolve('text', style);
      const m = host.measure(spans(content), s) || {};
      return { width: +m.width || 0, height: +m.height || 0 };
    }
    const pointList = points => points.map(p => (p.join(','), Array.from(p)));
    // An arrowhead at (x2, y2), pointing along (ux, uy); gives the line's new end.
    function head(x2, y2, ux, uy, s) {
      const sw = s['stroke-width'] || s.strokeWidth || 2, h = s.head || 8 + 3 * sw;
      const bx = x2 - ux * h, by = y2 - uy * h, px = -uy * h / 2, py = ux * h / 2;
      add('polygon', 'polygon', { points: [[x2, y2], [bx + px, by + py], [bx - px, by - py]] }, { fill: s.stroke || 'faint', stroke: 'none', ...(s.opacity != null ? { opacity: s.opacity } : {}) });
      return [bx + ux, by + uy];
    }
    const lineStyle = s => { const o = Object.assign({}, s); delete o.bend; delete o.label; delete o.labelStyle; delete o.labelAt; return o; };
    function groupShape(transform, opacity, inside) {
      const g = { k: 'group', transform, opacity, children: [] };
      stack[stack.length - 1].push(g);
      stack.push(g.children);
      try { inside(); } finally { stack.pop(); }
      return g;
    }
    const group = inside => groupShape(null, null, inside);

    // ----- controls and parts: their state, and what a frame shows of it
    function control(c) { controls.push(c); return c; }
    function part(p, o) { ((o && o.place) === 'after' ? after : before).push(p); return p; }
    function button(label, onClick) {
      const c = control({ id: nextId(), k: 'button', label: label === null ? '' : String(label), disabled: false, on: false });
      c.click = () => { guard(onClick); redraw(); };
      c.snap = () => ({ id: c.id, k: 'button', label: c.label, disabled: c.disabled, on: c.on });
      return {
        get label() { return c.label; }, set label(v) { c.label = v === null ? '' : String(v); },
        get disabled() { return c.disabled; }, set disabled(v) { c.disabled = !!v; },
        get on() { return c.on; }, set on(v) { c.on = !!v; },
      };
    }

    const f = {
      get width() { return W; }, get height() { return H; },
      // A section's or figure's name for drawn text ("Figure 5"), as an empty link shows it.
      ref(href) {
        const id = String(href).replace(/^#/, '');
        const label = host.label(id);
        if (label) return label;
        problem(`f.ref("${href}") points at nothing on the page`);
        return '#' + id;
      },
      size(width, height) { W = width; H = height; },
      // ----- shapes
      line: (x1, y1, x2, y2, s) => add('line', 'line', { x1, y1, x2, y2 }, s),
      rect: (x, y, w, h, s) => add('rect', 'rect', { x, y, w, h }, s),
      circle: (cx, cy, r, s) => add('circle', 'circle', { cx, cy, r }, s),
      ellipse: (cx, cy, rx, ry, s) => add('ellipse', 'ellipse', { cx, cy, rx, ry }, s),
      path: (d, s) => add('path', 'path', { d }, s),
      polyline: (points, s) => add('polyline', 'polyline', { points: pointList(points) }, s),
      polygon: (points, s) => add('polygon', 'polygon', { points: pointList(points) }, s),
      text(x, y, content, s) {
        const [st, drag] = resolve('text', s);
        return place({ k: 'text', x, y, spans: spans(content), s: st }, drag);
      },
      arrow(x1, y1, x2, y2, s) {
        s = s || {};
        const len = Math.hypot(x2 - x1, y2 - y1) || 1, ux = (x2 - x1) / len, uy = (y2 - y1) / len;
        return group(() => {
          const [ex, ey] = head(x2, y2, ux, uy, s);
          add('line', 'arrow', { x1, y1, x2: ex, y2: ey }, s);
        });
      },
      polyArrow(points, s) {
        s = s || {};
        const [px, py] = points[points.length - 2], [x2, y2] = points[points.length - 1];
        const len = Math.hypot(x2 - px, y2 - py) || 1;
        return group(() => {
          const [ex, ey] = head(x2, y2, (x2 - px) / len, (y2 - py) / len, s);
          add('polyline', 'polyline', { points: pointList(points.slice(0, -1).concat([[ex, ey]])) }, s);
        });
      },
      bentArrow(x1, y1, cx, cy, x2, y2, s) {
        s = s || {};
        const len = Math.hypot(x2 - cx, y2 - cy) || 1;
        return group(() => {
          const [ex, ey] = head(x2, y2, (x2 - cx) / len, (y2 - cy) / len, s);
          add('path', 'path', { d: `M${x1},${y1} Q${cx},${cy} ${ex},${ey}` }, s);
        });
      },
      // TeX at (x, y), its baseline; the host typesets it.
      math(x, y, tex, s) {
        s = s || {};
        const size = s['font-size'] || s.fontSize || 16, anchor = s['text-anchor'] || s.textAnchor || 'start';
        return place({ k: 'math', x, y, tex: String(tex), s: { size, fill: colour(s.fill || 'ink', 'fill'), anchor } }, null);
      },
      group(s, inside) {
        const t = {};
        if (s && s.translate) t.translate = [s.translate[0], s.translate[1]];
        if (s && s.scale) t.scale = s.scale;
        if (s && s.rotate) t.rotate = s.rotate;
        const opacity = s && s.opacity;
        return groupShape(Object.keys(t).length ? t : null, opacity == null ? null : opacity, inside);
      },
      measure,
      // ----- components drawn in the picture
      graph: spec => drawGraph(f, spec, measure),
      callout(x, y, o) {
        o = o || {};
        const lines = o.lines || [], size = o.size || 16, lh = Math.round(size * 1.5), pad = 12;
        const titleH = o.title ? 26 : 6;
        const w = 2 * pad + Math.max(o.title ? measure(o.title, {}).width : 0, ...lines.map(l => measure(l, { 'font-size': size }).width), 10);
        const h = titleH + lh * lines.length + 8;
        const placeAt = o.place || 'above';
        const bx = Math.max(4, Math.min(W - w - 4, x - w / 2));
        const by = placeAt === 'top' ? 4 : placeAt === 'bottom' ? H - h - 4 : placeAt === 'below' ? y + (o.gap ?? 18) : y - h - (o.gap ?? 18);
        const down = placeAt === 'top' || placeAt === 'above';
        const stroke = o.stroke || 'violet';
        f.line(x, down ? by + h : by, x, y, { stroke, 'stroke-width': 1.5, 'stroke-dasharray': '3 3' });
        f.rect(bx, by, w, h, { stroke });
        if (o.title) f.text(bx + pad, by + 21, o.title, { fill: 'muted' });
        lines.forEach((l, i) => f.text(bx + pad, by + titleH + lh * (i + 1) - Math.round(lh * 0.3), l, { 'font-size': size }));
        return { x: bx, y: by, width: w, height: h };
      },
      chips(x, y, items, o) {
        o = o || {};
        const h = o.height || 30, gap = o.gap ?? 8, size = o.size || 14;
        if (!items.length) { f.text(x, y + h / 2 + 5, o.empty ?? '(empty)', { 'font-size': size, fill: 'muted' }); return x; }
        items.forEach((it, i) => {
          const item = typeof it === 'object' ? it : { text: String(it) };
          const w = Math.max(34, measure(item.text, { 'font-size': size }).width + 18), on = [].concat(o.current ?? []).includes(i);
          f.rect(x, y, w, h, { rx: 6, fill: item.fill || 'raised', stroke: on ? 'ink' : item.stroke || 'edge', 'stroke-width': on ? 2.5 : 1.3 });
          f.text(x + w / 2, y + h / 2 + 5, item.text, { 'text-anchor': 'middle', 'font-size': size, fill: item.color || 'ink', 'font-weight': item.bold ? 700 : null });
          x += w + gap;
        });
        return x - gap;
      },
      // ----- controls
      button,
      slider(label, o) {
        o = o || {};
        const min = o.min ?? 0, max = o.max ?? 1, step = o.step ?? 'any';
        const sanitize = rangeInput(min, max, step);
        const c = control({ id: nextId(), k: 'slider', value: sanitize(o.value ?? o.min ?? 0) });
        c.input = v => { c.value = sanitize(v); redraw(); };
        c.snap = () => ({ id: c.id, k: 'slider', label: String(label), min, max, step, value: c.value });
        return { get value() { return c.value; }, set value(v) { c.value = sanitize(v); } };
      },
      choice(options, o) {
        o = o || {};
        const items = options.map(x => Array.isArray(x) ? x : [x, x]);
        const shown = items.map(([v, l]) => [v, l === null ? '' : String(l)]);
        const c = control({ id: nextId(), k: 'choice', value: o.value ?? items[0][0] });
        c.choose = v => { c.value = v; redraw(); };
        c.snap = () => ({ id: c.id, k: 'choice', label: o.label ? String(o.label) : null, options: shown, value: c.value });
        return { get value() { return c.value; }, set value(v) { c.value = v; } };
      },
      input(label, o) {
        o = o || {};
        const c = control({ id: nextId(), k: 'input', value: textValue(o.value ?? '') });
        c.input = v => { c.value = textValue(v); redraw(); };
        c.snap = () => ({ id: c.id, k: 'input', label: label ? String(label) : '', value: c.value, placeholder: String(o.placeholder || '') });
        return { get value() { return c.value; }, set value(v) { c.value = textValue(v); } };
      },
      toggle(label, on) {
        const c = control({ id: nextId(), k: 'toggle', value: !!on });
        c.input = v => { c.value = !!v; redraw(); };
        c.snap = () => ({ id: c.id, k: 'toggle', label: String(label), value: c.value });
        return { get value() { return c.value; }, set value(v) { c.value = !!v; } };
      },
      // Back and Next with "Step 2 of 7". What it shows (and so which button is disabled) is marked after each draw.
      stepper(count, o) {
        o = o || {};
        let value = o.value || 0;
        count = Math.max(1, count);
        const word = o.label || 'Step';
        const c = control({ id: nextId(), k: 'stepper' });
        let shown = null;
        const mark = () => { shown = { value, count }; };
        c.click = which => {
          if (which === 'back' && shown.value !== 0) { if (value > 0) value--; }
          else if (which === 'next' && shown.value !== shown.count - 1) { if (value < count - 1) value++; }
          else return false;
          redraw();
        };
        c.snap = () => ({ id: c.id, k: 'stepper', value: shown.value, count: shown.count, word });
        mark();
        marks.push(mark);
        return {
          get value() { return value; }, set value(v) { value = Math.max(0, Math.min(count - 1, v)); },
          get count() { return count; }, set count(n) { count = Math.max(1, n); value = Math.min(value, count - 1); },
        };
      },
      play(label, o) {
        o = o || {};
        const duration = o.duration || 3, loop = !!o.loop, base = label || '▶ Play';
        const p = { start: null, held: 0 };
        const now = () => p.held + (p.start == null ? 0 : (host.now() - p.start) / 1000);
        // An animation frame: at the end, loop or stop.
        p.step = () => {
          if (p.start == null) return;
          if (now() >= duration) { if (loop) { p.held = 0; p.start = host.now(); } else { p.held = duration; p.start = null; } }
        };
        const c = control({ id: nextId(), k: 'play' });
        let shown = { label: base, playing: false, done: false };
        c.click = () => {
          if (p.start == null) { if (now() >= duration) p.held = 0; p.start = host.now(); p.step(); redraw(); }
          else { p.held = now(); p.start = null; }
          redraw();
        };
        c.snap = () => ({ id: c.id, k: 'play', label: shown.label, playing: shown.playing, done: shown.done });
        marks.push(() => {
          const done = now() >= duration && !loop;
          shown = { label: p.start != null ? '❚❚ Pause' : done ? '↺ Replay' : base, playing: p.start != null, done };
        });
        plays.push(p);
        return {
          get value() { return Math.min(duration, now()); }, set value(v) { p.held = v; if (p.start != null) p.start = host.now(); },
          get playing() { return p.start != null; }, duration,
        };
      },
      readout(html) { readoutHtml = html; },
      // ----- parts beside the drawing
      code(source, o) {
        o = o || {};
        let src = source, current = [], codeMarks = {}, key = null, shown = null;
        const comment = /^(python|py|sh|bash|ruby|r|toml|yaml)$/.test(o.language || 'python') ? /(#.*)$/ : /(\/\/.*)$/;
        const p = part({ id: nextId(), k: 'code' }, o);
        // Marked after each draw, as the browser panel used to render: problems once per change.
        marks.push(() => {
          const lines = Array.isArray(src) ? src : String(src).replace(/\n$/, '').split('\n');
          const cur = new Set([].concat(current));
          const k = JSON.stringify([lines, [...cur], codeMarks]);
          if (k === key) return;
          key = k;
          const m = Object.assign({}, codeMarks);
          shown = {
            id: p.id, k: 'code', language: o.language || null, html: !!o.html, current: [...cur], marks: m,
            lines: lines.map((l, i) => {
              if (m[i + 1] && !CODE_MARKS.includes(m[i + 1])) problem(`code mark "${m[i + 1]}" isn't deleted, changed, added or pending`);
              return o.html ? muteHtmlComment(l, comment) : escape(l).replace(comment, '<span class="comment">$1</span>');
            }),
          };
        });
        p.snap = () => shown || { id: p.id, k: 'code', language: o.language || null, html: !!o.html, current: [], marks: {}, lines: [] };
        return {
          get source() { return src; }, set source(v) { src = v; },
          get current() { return current; }, set current(v) { current = v == null ? [] : v; },
          get marks() { return codeMarks; }, set marks(v) { codeMarks = v || {}; },
        };
      },
      panel(o) {
        const p = part({ id: nextId(), k: 'panel' }, o);
        let html = null;
        p.snap = () => ({ id: p.id, k: 'panel', html: html == null ? null : String(html) });
        return { get html() { return html; }, set html(v) { html = v; } };
      },
      legend(items, o) {
        const p = part({ id: nextId(), k: 'legend' }, o);
        const shown = [];
        for (const [c, text] of items) { colour(c, 'legend'); shown.push([c, text === null ? '' : String(text)]); }
        p.snap = () => ({ id: p.id, k: 'legend', items: shown });
      },
      // ----- the page's state
      checked(listId) {
        const ticks = host.checked(String(listId));
        if (!ticks) { problem(`f.checked("${listId}") names no checklist`); return []; }
        return Array.from(ticks, Boolean);
      },
      // ----- time: run by tick() against host.now()
      after(ms, fn) { const id = ++timerSerial; timers.set(id, { due: host.now() + Math.max(0, +ms || 0), fn, every: null }); return id; },
      every(ms, fn) { const id = -(++timerSerial), every = Math.max(1, +ms || 0); timers.set(id, { due: host.now() + every, fn, every }); return id; },
      clearTimers() { timers.clear(); },
      // ----- helpers
      num(v, digits = 3) { return (+(+v).toFixed(digits)).toString().replace(/^-/, '−'); },
      axes(a) {
        const [x0, x1] = a.x, [y0, y1] = a.y;
        const [L, T, R, B] = a.box || [40, 20, W - 20, H - 30];
        const ax = {
          x: v => L + (v - x0) / (x1 - x0) * (R - L), y: v => B - (v - y0) / (y1 - y0) * (B - T),
          fromX: px => x0 + (px - L) / (R - L) * (x1 - x0), fromY: py => y0 + (B - py) / (B - T) * (y1 - y0),
          box: [L, T, R, B], xRange: a.x, yRange: a.y,
        };
        const lines = a.lines ?? 'frame';
        const ax0 = lines === 'zero' ? ax.y(Math.max(y0, Math.min(y1, 0))) : B;
        const ay0 = lines === 'zero' ? ax.x(Math.max(x0, Math.min(x1, 0))) : L;
        if (lines) { f.line(L, ax0, R, ax0, { stroke: 'faint', 'stroke-width': 1 }); f.line(ay0, T, ay0, B, { stroke: 'faint', 'stroke-width': 1 }); }
        for (const v of a.xTicks || []) { f.line(ax.x(v), ax0, ax.x(v), ax0 + 4, { stroke: 'faint', 'stroke-width': 1 }); f.text(ax.x(v), ax0 + 17, f.num(v), { 'font-size': 11, fill: 'muted', 'text-anchor': 'middle' }); }
        for (const v of a.yTicks || []) { f.line(ay0 - 4, ax.y(v), ay0, ax.y(v), { stroke: 'faint', 'stroke-width': 1 }); f.text(ay0 - 7, ax.y(v) + 4, f.num(v), { 'font-size': 11, fill: 'muted', 'text-anchor': 'end' }); }
        if (a.xLabel) f.text((L + R) / 2, B + 28, a.xLabel, { 'font-size': 12, fill: 'muted', 'text-anchor': 'middle' });
        if (a.yLabel) f.text(L, T - 8, a.yLabel, { 'font-size': 12, fill: 'muted' });
        return ax;
      },
      curve(fn, ax, s, samples = 200) {
        const [x0, x1] = ax.xRange, [y0, y1] = ax.yRange, pad = (y1 - y0) * 0.05;
        let d = '', open = false;
        for (let i = 0; i <= samples; i++) {
          const x = x0 + (x1 - x0) * i / samples, y = fn(x);
          if (!isFinite(y) || y > y1 + pad || y < y0 - pad) { open = false; continue; }
          d += (open ? 'L' : 'M') + ax.x(x).toFixed(1) + ',' + ax.y(y).toFixed(1);
          open = true;
        }
        return f.path(d, Object.assign({ stroke: 'violet', 'stroke-width': 2.5 }, s));
      },
      plot: (data, layout) => drawChart(f, fromPlotly(data, layout), measure, W, H),
      chart: config => drawChart(f, fromChartJs(config), measure, W, H),
    };
    // Internal: graph draws through these.
    f._head = head; f._group = group; f._lineStyle = lineStyle;

    // Draw again (a static figure keeps what it drew), then mark what the controls and parts show.
    function redraw() {
      if (failed) return;
      if (draw) {
        root = []; stack = [root]; handles = new Map();
        try { draw(f); } catch (e) { fail(e); return; }
      }
      try { marks.forEach(m => m()); } catch (e) { fail(e); }
    }
    function frame() {
      const out = {
        width: W, height: H, controlsAbove: options.controls === 'above', drawing: root.length > 0 || !!options.width,
        shapes: root.slice(), controls: controls.map(c => c.snap()), before: before.map(p => p.snap()), after: after.map(p => p.snap()),
        readout: readoutHtml == null ? null : String(readoutHtml), problems, error,
      };
      problems = [];
      return out;
    }
    const findControl = id => controls.find(c => c.id === id);

    return {
      mount() {
        if (mounted) throw new Error('a figure mounts once');
        mounted = true;
        try {
          const result = setup(f);
          if (typeof result === 'function') draw = result;
        } catch (e) { fail(e); return frame(); }
        redraw();
        return frame();
      },
      event(ev) {
        if (failed || !mounted) return null;
        const k = ev.k;
        if (k === 'click') {
          const [id, which] = String(ev.control).split(':');
          const c = findControl(id);
          if (!c || !c.click) return null;
          if (c.k === 'button' && c.disabled) return null;
          if (c.click(which) === false) return null;
        } else if (k === 'choose') {
          const c = findControl(ev.control);
          if (!c || !c.choose) return null;
          c.choose(ev.value);
        } else if (k === 'input') {
          const c = findControl(ev.control);
          if (!c || !c.input) return null;
          c.input(ev.value);
        } else if (k === 'grab') {
          const fn = handles.get(ev.handle);
          dragging = fn ? { handle: ev.handle, fn } : null;
          return null;
        } else if (k === 'drag') {
          const fn = dragging && dragging.handle === ev.handle ? dragging.fn : handles.get(ev.handle);
          if (!fn) return null;
          guard(() => fn(ev.x, ev.y));
          redraw();
        } else if (k === 'checked' || k === 'redraw') {
          if (!draw) return null;
          redraw();
        } else return null;
        return frame();
      },
      tick() {
        if (failed || !mounted) return null;
        const now = host.now();
        let changed = false;
        const due = [...timers.entries()].filter(([, t]) => t.due <= now).sort((a, b) => a[1].due - b[1].due);
        for (const [id, t] of due) {
          if (failed || timers.get(id) !== t) continue;
          if (t.every == null) timers.delete(id);
          else t.due = t.due + t.every > now ? t.due + t.every : now + t.every;
          guard(t.fn); redraw();
          changed = true;
        }
        const playing = plays.filter(p => p.start != null);
        if (playing.length && !failed) {
          playing.forEach(p => p.step());
          redraw();
          changed = true;
        }
        return changed ? frame() : null;
      },
      pending: () => !failed && (timers.size > 0 || plays.some(p => p.start != null)),
      animating: () => !failed && plays.some(p => p.start != null),
      due() {
        if (failed || !timers.size) return null;
        let d = Infinity;
        for (const t of timers.values()) d = Math.min(d, t.due);
        return d;
      },
    };
  }

  // ---------- the graph: values, operations and labels joined by arrows ----------
  // ---------- charts: f.plot (Plotly's shape) and f.chart (Chart.js's) ----------
  // Both read what agents already write for those libraries and draw through
  // one core (`drawChart`), in the palette's colours.
  // About `count` round values (1, 2, 2.5 or 5 times a power of ten) covering [lo, hi].
  function niceTicks(lo, hi, count) {
    if (!(hi > lo)) return [lo];
    const raw = (hi - lo) / Math.max(1, count), mag = Math.pow(10, Math.floor(Math.log10(raw)));
    const step = [1, 2, 2.5, 5, 10].map(m => m * mag).find(s => s >= raw) || raw;
    const out = [];
    for (let v = Math.ceil(lo / step - 1e-9) * step; v <= hi + step * 1e-9; v += step) out.push(+v.toFixed(12));
    return out;
  }
  // A range widened to round ends, as the ticks fall.
  function niceRange(lo, hi, count, zero) {
    if (zero) { lo = Math.min(lo, 0); hi = Math.max(hi, 0); }
    if (lo === hi) { lo -= 1; hi += 1; }
    const ticks = niceTicks(lo, hi, count), step = ticks.length > 1 ? ticks[1] - ticks[0] : 1;
    return [Math.floor(lo / step + 1e-9) * step, Math.ceil(hi / step - 1e-9) * step];
  }
  const CHART_HUES = ['blue', 'violet', 'green', 'red', 'cyan', 'pink'];
  // A colour as charting code writes it (a palette name, #hex, rgb(), hsl() or a CSS name),
  // as the palette's nearest: the theme decides the colours, so code copied from Plotly or
  // Chart.js examples still draws in them.
  const CSS_NAMES = { red: 'red', crimson: 'red', orange: 'red', tomato: 'red', coral: 'red', gold: 'red', yellow: 'red', orangered: 'red', green: 'green', lime: 'green', olive: 'green', teal: 'cyan', aqua: 'cyan', turquoise: 'cyan', skyblue: 'cyan', navy: 'blue', royalblue: 'blue', steelblue: 'blue', purple: 'violet', indigo: 'violet', magenta: 'pink', fuchsia: 'pink', hotpink: 'pink', black: 'ink', white: 'ink', gray: 'muted', grey: 'muted', silver: 'faint' };
  function chartColour(c) {
    if (c == null || typeof c !== 'string') return null;
    const v = c.trim().toLowerCase();
    if (COLOUR_SET.has(v)) return v;
    if (CSS_NAMES[v]) return CSS_NAMES[v];
    let r, g, b, m;
    if ((m = /^#([0-9a-f]{3,8})$/.exec(v))) {
      const h = m[1].length <= 4 ? m[1].slice(0, 3).split('').map(x => x + x).join('') : m[1].slice(0, 6);
      [r, g, b] = [0, 2, 4].map(i => parseInt(h.slice(i, i + 2), 16) / 255);
    } else if ((m = /^rgba?\(([^)]+)\)$/.exec(v))) {
      [r, g, b] = m[1].split(/[\s,/]+/).slice(0, 3).map(x => x.endsWith('%') ? parseFloat(x) / 100 : parseFloat(x) / 255);
    } else if ((m = /^hsla?\(\s*([\d.]+)/.exec(v))) {
      return nearestHue(parseFloat(m[1]));
    } else return null;
    const max = Math.max(r, g, b), min = Math.min(r, g, b);
    if (max - min < 0.12) return max > 0.6 ? 'ink' : 'muted';
    let h = max === r ? (g - b) / (max - min) : max === g ? 2 + (b - r) / (max - min) : 4 + (r - g) / (max - min);
    return nearestHue((h * 60 + 360) % 360);
  }
  function nearestHue(h) {
    const at = { red: 5, green: 130, cyan: 185, blue: 220, violet: 270, pink: 325 };
    let best = 'blue', d = 999;
    for (const [name, a] of Object.entries(at)) { const x = Math.min(Math.abs(h - a), 360 - Math.abs(h - a)); if (x < d) { d = x; best = name; } }
    return best;
  }
  // Light hues would vanish as text; a fill's soft tint needs a hue.
  const hueOnly = c => (HUES.includes(c) ? c : null);
  const PLOTLY_DASH = { solid: null, dot: '2 4', dash: '8 5', longdash: '14 6', dashdot: '8 4 2 4', longdashdot: '14 5 2 5' };
  const titleText = t => t == null ? null : typeof t === 'object' ? (t.text ?? null) : String(t);
  const unsupported = what => { throw new Error(`${what} isn't drawn by the format's charts (see docs/learn-explainer-format.md → Charts)`); };

  // Plotly: f.plot(data, layout), as Plotly.newPlot(el, data, layout).
  function fromPlotly(data, layout) {
    layout = layout || {};
    data = Array.isArray(data) ? data : [data];
    const pie = data.find(t => t.type === 'pie');
    if (pie) return { pie: { labels: pie.labels || [], values: (pie.values || []).map(Number), colors: (pie.marker && pie.marker.colors) || null, hole: +pie.hole || 0 }, title: titleText(layout.title), legend: layout.showlegend };
    const xs = data.flatMap(t => t.x || []);
    const categories = xs.some(v => typeof v === 'string') ? [...new Set(xs.map(String))] : null;
    const series = data.map((t, i) => {
      const type = t.type || 'scatter';
      if (!['scatter', 'bar', 'scattergl'].includes(type)) unsupported(`A trace of type "${type}"`);
      if (t.orientation === 'h') unsupported('A horizontal bar (orientation: "h")');
      const ys = (t.y || []).map(Number), x = t.x || ys.map((_, j) => j);
      const mode = t.mode || (ys.length < 20 ? 'lines+markers' : 'lines');
      const line = t.line || {}, marker = t.marker || {};
      return {
        kind: type === 'bar' ? 'bars' : t.fill === 'tozeroy' || t.fill === 'tonexty' ? 'area' : mode.includes('lines') ? 'line' : 'points',
        points: type !== 'bar' && mode.includes('markers'), name: t.name ?? null, showlegend: t.showlegend,
        color: line.color || (typeof marker.color === 'string' ? marker.color : null) || null,
        dash: PLOTLY_DASH[line.dash] ?? (line.dash && /\d/.test(line.dash) ? line.dash : null), width: line.width, r: marker.size ? marker.size / 2 : null,
        data: x.map((v, j) => [categories ? categories.indexOf(String(v)) : +v, ys[j]]),
      };
    });
    const ax = a => a || {};
    return {
      categories, series, stacked: layout.barmode === 'stack',
      x: ax(layout.xaxis).range, y: ax(layout.yaxis).range,
      xLabel: titleText(ax(layout.xaxis).title), yLabel: titleText(ax(layout.yaxis).title),
      title: titleText(layout.title), legend: layout.showlegend,
      xTicks: ax(layout.xaxis).tickvals, yTicks: ax(layout.yaxis).tickvals,
      grid: ax(layout.yaxis).showgrid,
    };
  }

  // Chart.js: f.chart(config), as new Chart(ctx, config).
  function fromChartJs(config) {
    config = config || {};
    const type = config.type || 'line', data = config.data || {}, options = config.options || {};
    const scales = options.scales || {}, sx = scales.x || {}, sy = scales.y || {}, plugins = options.plugins || {};
    const datasets = data.datasets || [];
    const colorOf = c => Array.isArray(c) ? null : c || null;
    if (type === 'pie' || type === 'doughnut') {
      const d = datasets[0] || {};
      return { pie: { labels: data.labels || [], values: (d.data || []).map(Number), colors: Array.isArray(d.backgroundColor) ? d.backgroundColor : null, hole: type === 'doughnut' ? +(String(options.cutout ?? '50%').replace('%', '')) / 100 : 0 }, title: titleText(plugins.title && plugins.title.display !== false ? plugins.title : null), legend: plugins.legend ? plugins.legend.display : undefined };
    }
    if (!['line', 'bar', 'scatter'].includes(type)) unsupported(`A chart of type "${type}"`);
    if (options.indexAxis === 'y') unsupported('A horizontal bar (indexAxis: "y")');
    const labels = data.labels || null;
    const categories = labels && type !== 'scatter' ? labels.map(String) : null;
    const series = datasets.map(d => {
      const t = d.type || type;
      const pts = (d.data || []).map((v, j) => v !== null && typeof v === 'object' ? [+v.x, +v.y] : [categories ? j : labels ? +labels[j] : j, +v]);
      return {
        kind: t === 'bar' ? 'bars' : t === 'scatter' ? 'points' : d.fill ? 'area' : 'line',
        points: t === 'line' && d.pointRadius !== 0, name: d.label ?? null, showlegend: true,
        color: colorOf(d.borderColor) || colorOf(d.backgroundColor), dash: Array.isArray(d.borderDash) && d.borderDash.length ? d.borderDash.join(' ') : null,
        width: d.borderWidth, r: d.pointRadius || null, data: pts,
      };
    });
    const range = s => s.min != null || s.max != null ? [s.min, s.max] : null;
    return {
      categories, series, stacked: !!(sy.stacked || sx.stacked),
      x: range(sx), y: range(sy), xLabel: titleText(sx.title && sx.title.display !== false ? sx.title : null), yLabel: titleText(sy.title && sy.title.display !== false ? sy.title : null),
      title: titleText(plugins.title && plugins.title.display !== false ? plugins.title : null), legend: plugins.legend ? plugins.legend.display : undefined,
      zero: sy.beginAtZero, grid: sy.grid ? sy.grid.display : undefined,
    };
  }

  function drawPie(f, m, measure, W, H) {
    const p = m.pie, total = p.values.reduce((a, b) => a + Math.max(0, b), 0) || 1;
    const legend = m.legend !== false;
    const titleH = m.title ? 26 : 0;
    const legendW = legend ? Math.max(0, ...p.labels.map(l => measure(String(l), { 'font-size': 12 }).width)) + 34 : 0;
    const r = Math.max(10, Math.min((W - legendW - 24) / 2, (H - titleH - 16) / 2)), cx = 12 + r, cy = titleH + 8 + r;
    if (m.title) f.text(0, 16, m.title, { 'font-size': 14, 'font-weight': 700 });
    let a = -Math.PI / 2;
    p.values.forEach((v, i) => {
      const color = chartColour(p.colors && p.colors[i]) || CHART_HUES[i % CHART_HUES.length], da = Math.max(0, v) / total * 2 * Math.PI;
      if (da <= 0) return;
      if (da >= 2 * Math.PI - 1e-9) { f.circle(cx, cy, r, { fill: color, stroke: 'bg', 'stroke-width': 2 }); a += da; return; }
      const x1 = cx + r * Math.cos(a), y1 = cy + r * Math.sin(a), x2 = cx + r * Math.cos(a + da), y2 = cy + r * Math.sin(a + da);
      f.path(`M${cx},${cy}L${x1.toFixed(2)},${y1.toFixed(2)}A${r},${r} 0 ${da > Math.PI ? 1 : 0} 1 ${x2.toFixed(2)},${y2.toFixed(2)}Z`, { fill: color, stroke: 'bg', 'stroke-width': 2 });
      a += da;
    });
    if (p.hole > 0) f.circle(cx, cy, r * Math.min(0.9, p.hole), { fill: 'card', stroke: 'none' });
    if (legend) p.labels.forEach((l, i) => {
      const y = cy - p.labels.length * 11 + i * 22, x = cx + r + 22;
      f.rect(x, y, 12, 12, { fill: chartColour(p.colors && p.colors[i]) || CHART_HUES[i % CHART_HUES.length], stroke: 'none', rx: 3 });
      f.text(x + 18, y + 11, `${l} (${f.num(100 * Math.max(0, p.values[i] || 0) / total, 1)}%)`, { 'font-size': 12, fill: 'muted' });
    });
    return { cx, cy, r };
  }

  function drawChart(f, m, measure, W, H) {
    if (m.pie) return drawPie(f, m, measure, W, H);
    const categories = m.categories || null;
    const series = m.series.map((s, i) => Object.assign({}, s, { color: chartColour(s.color) || CHART_HUES[i % CHART_HUES.length] }));
    const bars = series.filter(s => s.kind === 'bars');
    // Stacked bars: each series sits on the ones before it, per x.
    if (m.stacked) {
      const height = new Map();
      for (const s of bars) s.data = s.data.map(([x, y]) => { const b = height.get(x) || 0; height.set(x, b + y); return [x, b + y, b]; });
    }
    const xs = series.flatMap(s => s.data.map(d => d[0])), ys = series.flatMap(s => s.data.map(d => d[1])).filter(isFinite);
    const ticks = 5;
    let xr = m.x && m.x[0] != null && m.x[1] != null ? m.x : null, yr = m.y;
    if (!xr) xr = categories ? [-0.5, categories.length - 0.5] : xs.length ? [Math.min(...xs), Math.max(...xs)] : [0, 1];
    if (xr[0] === xr[1]) xr = [xr[0] - 1, xr[1] + 1];
    const auto = ys.length ? niceRange(Math.min(...ys), Math.max(...ys), ticks, bars.length > 0 || series.some(s => s.kind === 'area') || !!m.zero) : [0, 1];
    yr = yr ? [yr[0] ?? auto[0], yr[1] ?? auto[1]] : auto;
    const yTicks = m.yTicks === false ? [] : m.yTicks || niceTicks(yr[0], yr[1], ticks);
    const xTicks = categories || m.xTicks === false ? [] : m.xTicks || niceTicks(xr[0], xr[1], Math.max(2, Math.round((W - 80) / 90)));
    const tickW = Math.max(0, ...yTicks.map(v => measure(f.num(v), { 'font-size': 11 }).width));
    const named = series.filter(s => s.name != null && s.showlegend !== false);
    const legend = m.legend ?? named.length > 1;
    const top = (m.title ? 26 : 0) + (m.yLabel ? 26 : 12) + (legend && named.length ? 22 : 0);
    const box = [Math.ceil(tickW) + 14, top, W - 14, H - (m.xLabel ? 44 : 26)];
    if (m.title) f.text(0, 16, m.title, { 'font-size': 14, 'font-weight': 700 });
    const ax = f.axes({ x: xr, y: yr, box, lines: 'frame', xTicks, yTicks, xLabel: m.xLabel, yLabel: m.yLabel });
    const [L, T, R, B] = box;
    if (m.grid !== false) for (const v of yTicks) if (ax.y(v) < B - 0.5) f.line(L, ax.y(v), R, ax.y(v), { stroke: 'line', 'stroke-width': 1 });
    if (categories) categories.forEach((c, i) => f.text(ax.x(i), B + 17, String(c), { 'font-size': 11, fill: 'muted', 'text-anchor': 'middle' }));
    const clamp = y => Math.max(T, Math.min(B, y));
    const zero = clamp(ax.y(Math.max(yr[0], Math.min(yr[1], 0))));
    // Bars of several series sit side by side in each slot (one column when stacked).
    const gaps = bars.flatMap(s => s.data.slice(1).map((d, j) => Math.abs(ax.x(d[0]) - ax.x(s.data[j][0])))).filter(g => g > 0);
    const slot = categories ? ax.x(1) - ax.x(0) : gaps.length ? Math.min(...gaps) : (R - L) / 10;
    const columns = m.stacked ? 1 : Math.max(1, bars.length), barW = slot * 0.72 / columns;
    for (const s of series) {
      const pts = s.data.filter(d => isFinite(d[1])).map(d => [ax.x(d[0]), clamp(ax.y(d[1])), d[2] == null ? zero : clamp(ax.y(d[2]))]);
      const stroke = { stroke: s.color, 'stroke-width': s.width || 2.5 };
      if (s.dash) stroke['stroke-dasharray'] = s.dash;
      if (s.kind === 'bars') {
        const k = m.stacked ? 0 : bars.indexOf(s);
        for (const [x, y, b] of pts) f.rect(x - barW * columns / 2 + k * barW + 1, Math.min(y, b), Math.max(1, barW - 2), Math.max(1, Math.abs(b - y)), { fill: s.color, stroke: 'none', rx: 3 });
        continue;
      }
      if (s.kind === 'area' && pts.length && hueOnly(s.color)) f.polygon([[pts[0][0], zero], ...pts.map(p => [p[0], p[1]]), [pts[pts.length - 1][0], zero]], { fill: s.color + '-soft', stroke: 'none' });
      if (s.kind !== 'points') f.polyline(pts.map(p => [p[0], p[1]]), stroke);
      if (s.kind === 'points' || s.points) for (const [x, y] of pts) f.circle(x, y, s.r || (s.kind === 'points' ? 4 : 3.5), { fill: s.color, stroke: 'none' });
    }
    if (legend && named.length) {
      let x = R;
      const y = (m.title ? 26 : 0) + 14;
      for (const s of named.slice().reverse()) {
        x -= measure(String(s.name), { 'font-size': 12 }).width;
        f.text(x, y, String(s.name), { 'font-size': 12, fill: 'muted' });
        x -= 18;
        f.rect(x, y - 10, 12, 12, { fill: s.color, stroke: 'none', rx: 3 });
        x -= 16;
      }
    }
    return ax;
  }

  function drawGraph(f, spec, measure) {
    const nodes = {}, order = [];
    spec.nodes.forEach((n, i) => {
      const g = Object.assign({ id: n.id ?? 'n' + i }, n);
      if (n.op != null) { g.kind = 'op'; g.r = n.r || 24; g.w = g.h = 2 * g.r; }
      else if (n.text != null) { g.kind = 'text'; const m = measure(n.text, Object.assign({ 'font-size': 16 }, n.textStyle)); g.w = m.width + 16; g.h = 22; }
      else { g.kind = 'value'; g.w = n.w || 124; g.h = n.h || (n.sub != null ? 60 + 22 * (n.more || []).length : 40); }
      nodes[g.id] = g; order.push(g);
    });
    // A node placed by its top-left corner (`left`, `top`).
    for (const n of order) {
      if (n.x == null && n.left != null) n.x = n.left + n.w / 2;
      if (n.y == null && n.top != null) n.y = n.top + n.h / 2;
    }
    // A grid: nodes left to right, `columns` to a row, in cells the size of the largest.
    if (spec.grid) {
      const g = spec.grid, cols = g.columns || order.length, gx = g.gap ?? 12, gy = g.gapY ?? g.gap ?? 12;
      const cw = Math.max(...order.map(n => n.w)), ch = Math.max(...order.map(n => n.h));
      order.forEach((n, i) => {
        if (n.x == null) n.x = (g.x ?? 8) + (i % cols) * (cw + gx) + cw / 2;
        if (n.y == null) n.y = (g.y ?? 8) + Math.floor(i / cols) * (ch + gy) + ch / 2;
      });
    }
    // A row: nodes left to right in their order, centred on one line.
    if (spec.row) {
      let x = spec.row.x ?? 8;
      const y = spec.row.y ?? f.height / 2, gap = spec.row.gap ?? 34;
      for (const n of order) { if (n.x == null) n.x = x + n.w / 2; if (n.y == null) n.y = y; x = n.x + n.w / 2 + gap; }
    }
    const edges = (spec.edges || []).slice();
    if (spec.chain) for (let i = 1; i < order.length; i++) edges.push([order[i - 1].id, order[i].id, typeof spec.chain === 'object' ? spec.chain : {}]);
    // Where a line from (x, y) towards (tx, ty) leaves node n.
    function exit(n, tx, ty, off) {
      const cx = n.x + (off ? off[0] : 0), cy = n.y + (off ? off[1] : 0);
      const dx = tx - cx, dy = ty - cy, len = Math.hypot(dx, dy) || 1;
      if (n.kind === 'op') return [cx + dx / len * n.r, cy + dy / len * n.r];
      if (off) return [cx, cy];
      const s = Math.min((n.w / 2) / Math.abs(dx || 1e-9), (n.h / 2) / Math.abs(dy || 1e-9));
      return [cx + dx * s, cy + dy * s];
    }
    for (const e of edges) {
      // [from, to, style], or an object as vis-network ({ from, to }) and d3 ({ source, target }) write them.
      const [a, b, s0] = Array.isArray(e) ? e : [e.from ?? e.source, e.to ?? e.target, e];
      const A = nodes[a], B = nodes[b];
      if (!A || !B) throw new Error(`graph edge ${a} → ${b} names a node that isn't there`);
      const s = Object.assign({}, s0);
      delete s.from; delete s.to; delete s.source; delete s.target; delete s.id;
      // A routed edge: through waypoints (`via`), or at a right angle (`elbow`: 'hv' across then down, 'vh' down then across).
      const via = s.via || (s.elbow === 'hv' ? [[B.x, A.y]] : s.elbow === 'vh' ? [[A.x, B.y]] : null);
      if (via) {
        const start = exit(A, via[0][0], via[0][1], s.fromOffset), end = exit(B, via[via.length - 1][0], via[via.length - 1][1], s.toOffset);
        const style = f._lineStyle(s);
        delete style.fromOffset; delete style.toOffset; delete style.via; delete style.elbow;
        const points = [start, ...via, end];
        f.polyArrow(points, Object.assign({ 'stroke-linejoin': 'round' }, style));
        if (s.label != null) {
          const k = Math.floor((points.length - 1) / 2), [ax, ay] = points[k], [bx, by] = points[k + 1], at = s.labelAt || [0, -8];
          f.text((ax + bx) / 2 + at[0], (ay + by) / 2 + at[1], s.label, Object.assign({ 'text-anchor': 'middle', 'font-size': 13, 'font-weight': 700, fill: 'blue' }, s.labelStyle));
        }
        continue;
      }
      const bend = s.bend || 0;
      // The bend's control point: off the middle of the straight line, to its left.
      const mx = (A.x + B.x) / 2, my = (A.y + B.y) / 2, L = Math.hypot(B.x - A.x, B.y - A.y) || 1;
      const cx = mx - (B.y - A.y) / L * bend * 2, cy = my + (B.x - A.x) / L * bend * 2;
      const [x1, y1] = exit(A, bend ? cx : B.x, bend ? cy : B.y, s.fromOffset);
      const [x2, y2] = exit(B, bend ? cx : A.x, bend ? cy : A.y, s.toOffset);
      const style = f._lineStyle(s);
      delete style.fromOffset; delete style.toOffset;
      if (bend) f.bentArrow(x1, y1, cx, cy, x2, y2, style); else f.arrow(x1, y1, x2, y2, style);
      if (s.label != null) {
        const at = s.labelAt || [0, -8];
        const lx = bend ? (x1 + 2 * cx + x2) / 4 : (x1 + x2) / 2, ly = bend ? (y1 + 2 * cy + y2) / 4 : (y1 + y2) / 2;
        f.text(lx + at[0], ly + at[1], s.label, Object.assign({ 'text-anchor': 'middle', 'font-size': 13, 'font-weight': 700, fill: 'blue' }, s.labelStyle));
      }
    }
    for (const id in nodes) {
      const n = nodes[id];
      if (n.kind === 'op') {
        f.circle(n.x, n.y, n.r, { stroke: n.stroke || 'edge', 'stroke-width': n.width || 1.5, fill: n.fill || 'raised', 'stroke-dasharray': n.dash || null });
        const size = n.size || (String(n.op).length <= 1 ? 22 : String(n.op).length <= 3 ? 16 : 13);
        f.text(n.x, n.y + size * 0.36, n.op, Object.assign({ 'text-anchor': 'middle', 'font-size': size, 'font-weight': 700 }, n.labelStyle));
      } else if (n.kind === 'text') {
        f.text(n.x, n.y + 6, n.text, Object.assign({ 'text-anchor': 'middle', 'font-size': 16, fill: 'muted' }, n.textStyle));
      } else {
        f.rect(n.x - n.w / 2, n.y - n.h / 2, n.w, n.h, { stroke: n.stroke || 'edge', 'stroke-width': n.width || 1.5, fill: n.fill || 'raised', 'stroke-dasharray': n.dash || null });
        const left = n.align === 'left', tx = left ? n.x - n.w / 2 + 10 : n.x, anchor = left ? 'start' : 'middle';
        // Its lines, centred in the box: the label, `sub`, then `more`.
        const lines = [];
        if (n.label != null) lines.push([n.label, Object.assign({ 'text-anchor': anchor, 'font-size': 16, 'font-weight': 700 }, n.labelStyle)]);
        if (n.sub != null) lines.push([n.sub, Object.assign({ 'text-anchor': anchor, 'font-size': 16 }, n.subStyle)]);
        for (const m of n.more || []) lines.push([m, Object.assign({ 'text-anchor': anchor, 'font-size': 14, fill: 'muted' }, n.moreStyle)]);
        const lh = n.lineHeight || Math.min(26, (n.h - 12) / Math.max(1, lines.length));
        lines.forEach(([content, style], i) => f.text(tx, n.y + (i - (lines.length - 1) / 2) * lh + 6, content, style));
      }
      const half = n.kind === 'op' ? n.r : n.h / 2;
      if (n.above != null) f.text(n.x, n.y - half - 12, n.above, Object.assign({ 'text-anchor': 'middle', 'font-size': 15, 'font-weight': 700, fill: 'blue' }, n.aboveStyle));
      if (n.below != null) f.text(n.x, n.y + half + 22, n.below, Object.assign({ 'text-anchor': 'middle', 'font-size': 15, 'font-weight': 700, fill: 'blue' }, n.belowStyle));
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
      if (n.kind === 'op') g.r = n.r;
      bounds.left = Math.min(bounds.left, g.left); bounds.top = Math.min(bounds.top, g.top);
      bounds.right = Math.max(bounds.right, g.right); bounds.bottom = Math.max(bounds.bottom, g.bottom);
    }
    return { nodes: geometry, bounds };
  }

  global.ExplainerCore = { create, COLOURS: COLOURS.slice(), version: 3 };
})(typeof globalThis !== 'undefined' ? globalThis : this);

// ===== browser.js =====
/* Notolibra explainer runtime: the browser host (format version 3).
 *
 * An explainer is a strict subset of HTML plus figure programs
 * (docs/learn-explainer-format.md). This host draws a page in any browser,
 * in the house style, and lists anything the format doesn't have at the top
 * of the page. Figures run in the figure engine (core.js, ExplainerCore),
 * which gives back frames (docs/learn-explainer-native.md, The frame
 * contract); this host draws them as SVG and HTML and feeds the engine the
 * page's events, its clock and its text measurements.
 */
(function () {
  'use strict';

  const KATEX = 'https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/';

  // ---------- the palette: figure colours and the colour classes ----------
  const HUES = { blue: '#60a5fa', green: '#4ade80', red: '#f87171', cyan: '#22d3ee', pink: '#f472b6', violet: '#c4b5fd' };
  const NEUTRALS = { ink: '#e5e7eb', muted: '#94a3b8', faint: '#475569', edge: '#334155', line: '#263041', bg: '#0b1120', card: '#131a2a', raised: '#1a2234' };
  const COLOURS = new Set([...Object.keys(HUES), ...Object.keys(NEUTRALS), ...Object.keys(HUES).map(h => h + '-soft')]);
  const soft = hex => `rgba(${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)},.16)`;
  const VARS = [
    ...Object.entries(HUES).map(([k, v]) => `--${k}: ${v}; --${k}-soft: ${soft(v)};`),
    ...Object.entries(NEUTRALS).map(([k, v]) => `--${k}: ${v};`),
  ].join(' ');

  // ---------- the house style ----------
  const CSS = `
:root { color-scheme: dark; ${VARS}
  --serif: "Iowan Old Style", "Palatino Linotype", Palatino, Georgia, serif;
  --sans: system-ui, -apple-system, "Segoe UI", sans-serif;
  --mono: ui-monospace, SFMono-Regular, Menlo, monospace; }
* { box-sizing: border-box; }
body { margin: 0; font: 18px/1.7 var(--serif); color: var(--ink); background: var(--bg); }
main { max-width: 900px; margin: 0 auto; padding: 36px 26px 80px; }
main > p, section > p, section > ul, section > ol, section > h3, section > aside, section > details, section > .katex-display, main > .katex-display, section > .pre, section > stop-watch { max-width: 720px; }
header { border-bottom: 1px solid var(--line); padding-bottom: 18px; margin-bottom: 26px; }
header .kicker { font: 700 12px/1 var(--sans); letter-spacing: .1em; text-transform: uppercase; color: var(--muted); margin: 0; }
h1 { font: 700 32px/1.25 var(--sans); margin: 10px 0 8px; }
header .byline { font: 15px/1.55 var(--sans); color: var(--muted); margin: 0; }
h2 { font: 700 23px/1.3 var(--sans); margin: 52px 0 6px; padding-top: 10px; border-top: 1px solid var(--line); }
h2 .num { color: var(--muted); margin-right: 10px; }
h3 { font: 700 18px/1.35 var(--sans); margin: 28px 0 4px; }
h4 { font: 700 15px var(--sans); margin: 0 0 4px; }
p { margin: 12px 0; }
p.note { font: 14px/1.55 var(--sans); color: var(--muted); }
p.legend, .legend { font: 14px/1.5 var(--sans); color: var(--muted); display: flex; gap: 6px 16px; flex-wrap: wrap; margin: 4px 0 10px; }
.legend .key { display: inline-flex; align-items: center; gap: 6px; }
.legend .swatch { width: 14px; height: 4px; border-radius: 2px; display: inline-block; }
a { color: var(--blue); }
ul, ol { padding-left: 26px; } li { margin: 6px 0; padding-left: 2px; }
code { font-family: var(--mono); font-size: .8em; background: var(--raised); padding: 1px 5px; border-radius: 5px; }
.pre { position: relative; margin: 14px 0; }
figure .pre, details .pre { margin: 10px 0; }
figure > .pre:first-child { margin-top: 0; }
pre { margin: 0; font: 14px/1.6 var(--mono); background: var(--bg); border: 1px solid var(--line); border-radius: 10px; padding: 12px 14px; overflow-x: auto; }
pre code { background: none; padding: 0; font-size: inherit; }
pre.output { white-space: pre-wrap; }
.copy { position: absolute; top: 6px; right: 6px; font: 600 12px var(--sans); padding: 3px 9px; border-radius: 7px; opacity: 0; transition: opacity .15s; }
.pre:hover .copy, .copy:focus { opacity: 1; }
.code-panel { padding: 8px 10px; }
.code-panel .ln { display: block; padding: 0 6px; border-radius: 4px; white-space: pre; min-height: 1.6em; }
.code-panel .ln.current { background: var(--raised); outline: 1px solid var(--ink); }
.code-panel .ln.deleted { color: var(--red); text-decoration: line-through; }
.code-panel .ln.changed { color: var(--red); }
.code-panel .ln.added { color: var(--green); }
.code-panel .ln.pending { opacity: .4; }
.code-panel .comment, pre .comment { color: var(--muted); }
.blue { color: var(--blue); } .green { color: var(--green); } .red { color: var(--red); } .cyan { color: var(--cyan); } .pink { color: var(--pink); } .violet { color: var(--violet); } .muted { color: var(--muted); }
hr { border: 0; border-top: 1px solid var(--line); margin: 28px 0; }
img { max-width: 100%; border-radius: 10px; }

.columns { display: grid; gap: 18px; margin: 20px 0; align-items: start; }
@media (max-width: 760px) { .columns { grid-template-columns: 1fr !important; } }
.card { background: var(--card); border: 1px solid var(--line); border-radius: 12px; padding: 14px 18px; font: 15px/1.55 var(--sans); }
section > .card { max-width: 720px; margin: 14px 0; }
.card h4 { font-size: 12px; letter-spacing: .08em; text-transform: uppercase; color: var(--muted); margin-bottom: 6px; }
.card ol, .card ul { margin: 0; padding-left: 20px; } .card li { margin: 4px 0; }
.card p { margin: 6px 0; }

aside { border-left: 3px solid var(--blue); background: var(--card); padding: 10px 18px; margin: 18px 0; border-radius: 0 10px 10px 0; }
aside.remark { border-color: var(--faint); }
aside h4 { color: var(--blue); } aside.remark h4 { color: var(--muted); }
aside p { margin: 6px 0; } aside ol, aside ul { margin: 6px 0; padding-left: 20px; } aside li { margin: 4px 0; }
aside.checkpoint { border: 1px dashed var(--violet); border-radius: 10px; padding: 8px 14px; font: 600 15px/1.5 var(--sans); color: var(--violet); }
aside.checkpoint code { color: var(--ink); }

figure { margin: 26px 0; background: var(--card); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px 14px; font: 15px/1.55 var(--sans); }
figure.small { max-width: 720px; padding: 14px 18px 10px; }
figcaption { margin-top: 12px; padding-top: 10px; border-top: 1px solid var(--line); color: var(--muted); font-size: 14px; }
figcaption b { color: var(--ink); }
figure > svg { display: block; width: 100%; height: auto; margin: 0 auto; touch-action: none; }
figure svg text { font-family: var(--mono); }
figure svg .math { font-family: var(--serif); white-space: nowrap; line-height: 1; }
.controls { display: flex; gap: 10px; flex-wrap: wrap; align-items: center; margin: 10px 0 0; }
figure > .controls:first-child { margin: 0 0 10px; }
.controls label, .controls .label { font-size: 14px; color: var(--muted); display: flex; align-items: center; gap: 8px; }
.controls .count { font: 13px var(--mono); color: var(--muted); }
input[type=range] { accent-color: var(--blue); width: 220px; }
input[type=checkbox] { accent-color: var(--blue); }
button { font: 600 14px var(--sans); color: var(--ink); background: var(--raised); border: 1px solid var(--edge); border-radius: 9px; padding: 7px 13px; cursor: pointer; transition: border-color .15s, background .15s; }
button:hover { border-color: var(--ink); }
button.on { background: var(--blue-soft); border-color: var(--blue); color: var(--blue); }
button:disabled { opacity: .4; cursor: default; } button:disabled:hover { border-color: var(--edge); }
.readout, .panel { background: var(--raised); border-radius: 10px; padding: 10px 14px; margin-top: 8px; min-height: 48px; overflow-x: auto; }
.panel { background: none; padding: 0; min-height: 0; }
.readout.fade { animation: fadeUp .3s ease; }
@keyframes fadeUp { from { opacity: 0; transform: translateY(6px); } to { opacity: 1; transform: none; } }
.figure-error { color: var(--red); font: 14px var(--mono); white-space: pre-wrap; }

.table { overflow-x: auto; }
table { border-collapse: collapse; width: 100%; font: 14px/1.5 var(--sans); }
th, td { padding: 7px 9px; border-bottom: 1px dashed var(--line); text-align: left; vertical-align: top; }
th { color: var(--muted); font-weight: 600; }
tr.current td { background: var(--raised); }
table.numbers th, table.numbers td { text-align: right; white-space: nowrap; }
table.numbers th:first-child, table.numbers td:first-child { text-align: left; }
section > .table { max-width: 720px; margin: 18px 0; }
.readout .table, .panel .table { margin-top: 8px; }

details { background: var(--card); border: 1px solid var(--line); border-radius: 12px; padding: 10px 18px; margin: 10px 0 18px; font: 15px/1.55 var(--sans); }
details[open] { padding-bottom: 14px; }
summary { cursor: pointer; font: 600 15px var(--sans); color: var(--blue); }
details figure { margin: 12px 0; padding: 12px 14px 8px; background: var(--bg); }

ul.checklist { list-style: none; padding: 0; margin: 8px 0; }
ul.checklist li { display: grid; grid-template-columns: 28px 1fr; gap: 4px 8px; padding: 9px 12px; border-radius: 10px; margin: 6px 0; background: var(--card); border: 1px solid var(--line); font: 15px/1.55 var(--sans); }
ul.checklist li.done { border-color: var(--green); }
ul.checklist li.done .what { color: var(--muted); }
ul.checklist input { width: 18px; height: 18px; margin-top: 4px; accent-color: var(--green); }
ul.checklist .minutes { color: var(--muted); font-size: 14px; margin-left: 6px; white-space: nowrap; }

stop-watch { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; background: var(--card); border: 1px solid var(--line); border-radius: 12px; padding: 12px 16px; margin: 14px 0 4px; font: 15px var(--sans); }
stop-watch .clock { font: 600 26px var(--mono); min-width: 5.2em; }
stop-watch .laps { color: var(--muted); font-size: 14px; }

a.wiki { color: var(--violet); text-decoration: none; border-bottom: 1px solid var(--violet-soft); }
a.wiki:hover { border-bottom-color: var(--violet); }
.controls input[type=text] { font: 14px var(--sans); color: var(--ink); background: var(--bg); border: 1px solid var(--edge); border-radius: 8px; padding: 6px 10px; width: 200px; }
term-link a { color: inherit; text-decoration: underline dotted var(--muted); text-underline-offset: 3px; }
quiz-link { display: block; max-width: 720px; margin: 22px 0; }
quiz-link a { display: flex; align-items: center; gap: 14px; text-decoration: none; color: var(--ink); background: var(--card); border: 1px solid var(--edge); border-radius: 12px; padding: 14px 18px; font: 600 16px var(--sans); }
quiz-link a:hover { border-color: var(--blue); }
quiz-link .go { margin-left: auto; color: var(--blue); }
quiz-link .where { display: block; font: 400 13px var(--sans); color: var(--muted); }

.katex { font-size: 1.05em; }
.katex-display { margin: .8em 0; overflow-x: auto; overflow-y: hidden; padding: 2px 0; }
.problems { background: var(--red-soft); border: 1px solid var(--red); border-radius: 12px; padding: 12px 18px; margin: 0 0 26px; font: 14px/1.5 var(--sans); }
.problems h4 { color: var(--red); margin: 0 0 6px; }
.problems li { margin: 2px 0; }
.tutor-bar { position: absolute; z-index: 20; background: var(--raised); border: 1px solid var(--edge); border-radius: 10px; padding: 2px; box-shadow: 0 6px 18px rgba(0, 0, 0, .45); }
.tutor-bar button { font: 600 13px var(--sans); color: var(--ink); background: none; border: 0; border-radius: 8px; padding: 5px 10px; cursor: pointer; }
.tutor-bar button:hover { background: var(--line); }
`;
  const style = document.createElement('style');
  style.textContent = CSS;
  document.head.appendChild(style);

  // ---------- problems: anything the format doesn't have ----------
  const problems = [];
  const problem = (where, what) => { if (problems.length < 200) problems.push(`${where}: ${what}`); };

  // ---------- the app: links into the vault and Learn ----------
  // In Notolibra's browser (which sets __notolibraApp), a wiki link opens its
  // note and a quiz link the skill's quiz, as the app's own links do;
  // elsewhere a wiki link opens Obsidian.
  const APP_MESSAGE = '\u0001notolibra-explainer ';
  const inApp = () => !!window.__notolibraApp;
  function askApp(request) { console.log(APP_MESSAGE + JSON.stringify(Object.assign({ page: decodeURIComponent(location.pathname) }, request))); }
  document.addEventListener('click', ev => {
    const a = ev.target.closest && ev.target.closest('a.wiki, quiz-link a');
    if (!a || !inApp()) return;
    ev.preventDefault();
    if (a.classList.contains('wiki')) askApp({ link: a.dataset.target });
    else askApp({ quiz: a.dataset.skill });
  });

  // Add to Tutor: in the app, a selection shows a small toolbar by its end;
  // its button sends the passage and where it is (the numbered section, the
  // figure, the kind of block) to the lesson's tutor, as the app's own view does.
  let tutorBar = null;
  function hideTutorBar() { if (tutorBar) { tutorBar.remove(); tutorBar = null; } }
  // The selection's text, formulas as their TeX (as the app copies them).
  function selectedText(range) {
    const box = document.createElement('div');
    box.appendChild(range.cloneContents());
    for (const k of box.querySelectorAll('.katex')) {
      const tex = k.querySelector('annotation[encoding="application/x-tex"]');
      const display = k.parentElement && k.parentElement.classList.contains('katex-display');
      k.replaceWith(document.createTextNode(tex ? (display ? `$$${tex.textContent}$$` : `$${tex.textContent}$`) : k.textContent));
    }
    for (const b of box.querySelectorAll('p, li, h2, h3, h4, figcaption, tr, pre, div.katex-display')) b.append('\n');
    for (const c of box.querySelectorAll('td, th')) c.append('\t');
    return box.textContent.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
  }
  function selectionPlace(range) {
    const node = range.startContainer.nodeType === 1 ? range.startContainer : range.startContainer.parentElement;
    const place = { kind: 'paragraph' };
    if (!node || !node.closest) return place;
    const section = node.closest('main > section');
    const h2 = section && section.querySelector(':scope > h2');
    const num = h2 && h2.querySelector('.num');
    if (num) place.section = { number: Number(num.textContent), title: h2.textContent.slice(num.textContent.length).trim() };
    const fig = node.closest('figure');
    if (fig) {
      const b = fig.querySelector(':scope > figcaption > b.fig');
      place.figure = b ? b.textContent.replace(/\.\s*$/, '').trim() : `figure ${[...document.querySelectorAll('figure')].indexOf(fig) + 1}`;
    }
    const block = node.closest('figcaption, td, th, li, pre, h2, h3, h4');
    place.kind = block ? ({ FIGCAPTION: 'caption', TD: 'cell', TH: 'cell', LI: 'item', PRE: 'code', H2: 'heading', H3: 'heading', H4: 'heading' })[block.tagName] : 'paragraph';
    return place;
  }
  function showTutorBar() {
    hideTutorBar();
    const sel = window.getSelection();
    const main = document.querySelector('main');
    if (!inApp() || !main || !sel || sel.isCollapsed || !sel.rangeCount) return;
    const range = sel.getRangeAt(0);
    if (!main.contains(range.commonAncestorContainer)) return;
    const text = selectedText(range);
    if (!text) return;
    const rects = range.getClientRects();
    const last = rects[rects.length - 1] || range.getBoundingClientRect();
    const bar = document.createElement('div');
    bar.className = 'tutor-bar';
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = 'Add to Tutor';
    // Pressing it keeps the selection.
    button.addEventListener('mousedown', ev => ev.preventDefault());
    button.addEventListener('click', ev => {
      ev.preventDefault();
      askApp({ tutor: Object.assign({ text, title: document.title }, selectionPlace(range)) });
      hideTutorBar();
    });
    bar.appendChild(button);
    bar.style.left = Math.max(8, Math.min(document.documentElement.clientWidth - 140, last.right - 60)) + window.scrollX + 'px';
    bar.style.top = last.bottom + window.scrollY + 6 + 'px';
    document.body.appendChild(bar);
    tutorBar = bar;
  }
  document.addEventListener('mouseup', ev => { if (!(tutorBar && tutorBar.contains(ev.target))) setTimeout(showTutorBar, 0); });
  document.addEventListener('keyup', ev => { if (ev.shiftKey || ev.key === 'Shift') setTimeout(showTutorBar, 0); });
  document.addEventListener('selectionchange', () => { const sel = window.getSelection(); if (tutorBar && (!sel || sel.isCollapsed)) hideTutorBar(); });

  // `[[Target]]`, `[[Target|shown]]`, `[[Target#Heading]]`: as in the vault's notes.
  const WIKI = /(!?)\[\[([^\[\]|]+?)(?:\|([^\[\]]+?))?\]\]/g;
  function wikiLinks(root) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode: n => n.parentElement && n.parentElement.closest('pre, code, script, svg, a, button, .katex, .problems') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
    });
    const hits = [];
    while (walker.nextNode()) if (walker.currentNode.nodeValue.includes('[[')) hits.push(walker.currentNode);
    for (const node of hits) {
      const text = node.nodeValue, frag = document.createDocumentFragment();
      let last = 0;
      for (const m of text.matchAll(WIKI)) {
        frag.appendChild(document.createTextNode(text.slice(last, m.index)));
        last = m.index + m[0].length;
        const [, bang, target, shown] = m;
        if (bang) { problem(`![[${target}]]`, 'embeds aren\'t in the format (link with [[…]], or show a picture with <img>)'); }
        const a = document.createElement('a');
        a.className = 'wiki';
        a.dataset.target = target.trim();
        a.href = 'obsidian://open?file=' + encodeURIComponent(target.split('#')[0].trim());
        a.textContent = (shown || target.replace('#^', ' > ').replace('#', ' > ')).trim();
        frag.appendChild(a);
      }
      frag.appendChild(document.createTextNode(text.slice(last)));
      node.replaceWith(frag);
    }
  }

  // ---------- saved state (checklists, stopwatches), per page ----------
  const PAGE = decodeURIComponent(location.pathname);
  const store = {
    get(key, fallback) { try { const v = localStorage.getItem('explainer:' + PAGE + ':' + key); return v == null ? fallback : JSON.parse(v); } catch (e) { return fallback; } },
    set(key, value) { try { localStorage.setItem('explainer:' + PAGE + ':' + key, JSON.stringify(value)); } catch (e) { /* private browsing */ } },
  };

  // ---------- diagrams (Mermaid, loaded from its CDN in the browser) ----------
  const MERMAID = 'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs';
  function loadMermaid(diagrams) {
    for (const pre of diagrams) pre.style.cssText = 'background:none;border:0;text-align:center;font-family:var(--sans)';
    import(MERMAID).then(({ default: mermaid }) => {
      const v = n => getComputedStyle(document.documentElement).getPropertyValue('--' + n).trim();
      mermaid.initialize({ startOnLoad: false, securityLevel: 'strict', theme: 'base', themeVariables: {
        darkMode: true, background: v('bg'), primaryColor: v('raised'), primaryTextColor: v('ink'), primaryBorderColor: v('edge'),
        lineColor: v('muted'), textColor: v('ink'), fontFamily: v('sans') } });
      return mermaid.run({ nodes: diagrams });
    }).catch(e => problem('<pre class="mermaid">', 'could not be drawn: ' + (e && e.message || e)));
  }

  // ---------- math (KaTeX, loaded from its CDN in the browser) ----------
  let mathReady = false;
  const MATH = { delimiters: [{ left: '$$', right: '$$', display: true }, { left: '$', right: '$', display: false }], throwOnError: false, ignoredTags: ['script', 'pre', 'code', 'svg', 'button'] };
  function renderMath(node) { if (mathReady) { window.renderMathInElement(node, MATH); paletteMath(node); } }
  // `\textcolor{blue}{…}` is the palette's blue, not CSS's.
  function paletteMath(node) {
    for (const el of node.querySelectorAll('.katex [style*="color"]')) {
      const c = el.style.color;
      if (COLOURS.has(c)) el.style.color = `var(--${c})`;
    }
  }
  const redraws = new Set(), lateMath = [];
  function loadMath() {
    const css = document.createElement('link');
    css.rel = 'stylesheet'; css.href = KATEX + 'katex.min.css';
    document.head.appendChild(css);
    const core = document.createElement('script');
    core.src = KATEX + 'katex.min.js';
    core.onload = () => {
      const auto = document.createElement('script');
      auto.src = KATEX + 'contrib/auto-render.min.js';
      auto.onload = () => {
        mathReady = true;
        const main = document.querySelector('main');
        if (main) renderMath(main);
        lateMath.splice(0).forEach(t => t());
        redraws.forEach(r => r('redraw'));
      };
      document.head.appendChild(auto);
    };
    document.head.appendChild(core);
  }
  // `\$` is a literal dollar: give it its own text node, which math can't pair.
  function literalDollars(root) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const hits = [];
    while (walker.nextNode()) if (walker.currentNode.nodeValue.includes('\\$')) hits.push(walker.currentNode);
    for (const node of hits) {
      const parts = node.nodeValue.split('\\$');
      const frag = document.createDocumentFragment();
      parts.forEach((part, i) => {
        if (i) { const s = document.createElement('span'); s.textContent = '$'; frag.appendChild(s); }
        frag.appendChild(document.createTextNode(part));
      });
      node.replaceWith(frag);
    }
  }

  // ---------- the vocabulary ----------
  const COLOUR_CLASSES = ['blue', 'green', 'red', 'cyan', 'pink', 'violet', 'muted'];
  const TAGS = {
    header: [], section: [], h1: [], h2: [], h3: [], h4: [],
    p: ['kicker', 'byline', 'note', 'legend'], ul: ['checklist'], ol: [], li: [],
    aside: ['definition', 'remark', 'checkpoint'], div: ['columns', 'card'],
    figure: ['small'], figcaption: [], script: [],
    pre: ['output', 'mermaid'], table: ['numbers'], thead: [], tbody: [], tr: ['current'], th: COLOUR_CLASSES, td: COLOUR_CLASSES,
    details: [], summary: [], img: [], hr: [],
    'quiz-link': [], 'stop-watch': [], 'term-link': [],
    a: [], b: COLOUR_CLASSES, strong: COLOUR_CLASSES, i: COLOUR_CLASSES, em: COLOUR_CLASSES,
    code: COLOUR_CLASSES, span: COLOUR_CLASSES, sub: [], sup: [], br: [], kbd: [], s: [], u: [],
  };
  const ATTRIBUTES = {
    a: ['href', 'download', 'data-copy'], img: ['src', 'alt', 'width'], th: ['colspan', 'rowspan'], td: ['colspan', 'rowspan'],
    div: ['data-widths'], li: ['data-minutes'], details: ['open'],
    'quiz-link': ['skill'], 'stop-watch': ['laps'], 'term-link': ['term'],
  };
  const IDS = new Set(['section', 'figure', 'h3', 'aside', 'details', 'pre', 'ul', 'div', 'table', 'stop-watch']);
  const SCRIPT_BANS = [
    [/\bdocument\./, 'document (figures draw through f)'], [/\bwindow\./, 'window'],
    [/\binnerHTML\b|\bquerySelector|\bgetElementById\b|\bcreateElement/, 'the DOM (figures draw through f)'],
    [/\bsetTimeout\b|\bsetInterval\b|\brequestAnimationFrame\b/, 'browser timers (use f.after, f.every or f.play)'],
    [/\blocalStorage\b|\bsessionStorage\b/, 'browser storage'],
    [/\bfetch\s*\(|\bXMLHttpRequest\b|\bimport\s*\(/, 'the network'], [/\beval\s*\(|\bFunction\s*\(/, 'eval'],
  ];
  const name = el => el.tagName.toLowerCase();

  // Runs on the file as written, before the page is built.
  function validate(root) {
    for (const el of root.querySelectorAll('*')) {
      const tag = name(el);
      const allowed = TAGS[tag];
      if (!allowed) { problem(`<${tag}>`, 'isn\'t in the format'); continue; }
      for (const c of el.classList) if (!allowed.includes(c) && !(tag === 'code' && c.startsWith('language-'))) problem(`<${tag} class="${c}">`, 'isn\'t a class the format has');
      for (const a of el.getAttributeNames()) {
        if (a === 'class') continue;
        if (a === 'id' && IDS.has(tag)) continue;
        if ((ATTRIBUTES[tag] || []).includes(a)) continue;
        problem(`<${tag} ${a}>`, a === 'style' ? 'styles are the format\'s own (use its classes)' : 'isn\'t an attribute the format has');
      }
      if (tag === 'aside' && !el.classList.length) problem('<aside>', 'needs class="definition", "remark" or "checkpoint"');
      if (tag === 'ul' && el.classList.contains('checklist') && !el.id) problem('<ul class="checklist">', 'needs an id (its ticks are saved under it)');
      if (tag === 'a' && (el.hasAttribute('download') || el.hasAttribute('data-copy')) && !/^#/.test(el.getAttribute('href') || '')) problem(`<a ${el.hasAttribute('download') ? 'download' : 'data-copy'}>`, 'must point at the id of a <pre> on the page');
      if (tag === 'script' && el.textContent.trim()) {
        const where = el.parentElement && name(el.parentElement) === 'figure' ? 'a figure\'s script' : 'the page\'s script';
        for (const [re, what] of SCRIPT_BANS) if (re.test(el.textContent)) problem(where, `uses ${what}`);
      }
    }
  }

  // ---------- figures: the engine (core.js) makes frames; they're drawn here as SVG and HTML ----------
  const FONTS = { mono: 'var(--mono)', sans: 'var(--sans)', serif: 'var(--serif)' };
  // A frame's style keys, back to SVG's names (fill, stroke and font are set as CSS).
  const SVG_NAMES = { width: 'stroke-width', dash: 'stroke-dasharray', linecap: 'stroke-linecap', linejoin: 'stroke-linejoin', opacity: 'opacity', fillOpacity: 'fill-opacity', strokeOpacity: 'stroke-opacity', rx: 'rx', size: 'font-size', weight: 'font-weight', style: 'font-style', anchor: 'text-anchor', cursor: 'cursor' };
  const SVG = 'http://www.w3.org/2000/svg';
  const svgEl = (tag, attrs, parent) => {
    const e = document.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attrs || {})) if (v != null) e.setAttribute(k, v);
    if (parent) parent.appendChild(e);
    return e;
  };
  // A palette name as its CSS variable; anything else (reported by the engine) as written.
  const colourCss = v => typeof v === 'string' && COLOURS.has(v) ? `var(--${v})` : v;
  function applyStyle(e, s) {
    for (const [k, v] of Object.entries(s || {})) {
      if (k === 'fill' || k === 'stroke') e.style.setProperty(k, colourCss(v));
      else if (k === 'font') e.style.fontFamily = FONTS[v] || v;
      else if (SVG_NAMES[k]) e.setAttribute(SVG_NAMES[k], v);
    }
  }
  function setSpans(t, spans) {
    for (const sp of spans) {
      if (sp.fill == null && sp.weight == null && sp.style == null && sp.size == null) { t.appendChild(document.createTextNode(sp.t)); continue; }
      const span = svgEl('tspan', {}, t);
      span.textContent = sp.t;
      if (sp.fill != null) span.style.fill = colourCss(sp.fill);
      if (sp.weight != null) span.setAttribute('font-weight', sp.weight);
      if (sp.style != null) span.setAttribute('font-style', sp.style);
      if (sp.size != null) span.setAttribute('font-size', sp.size);
    }
  }

  // Off-screen, always rendered (even inside a closed <details>): for measuring.
  let ruler = null;
  function rulerSvg() {
    if (!ruler || !ruler.isConnected) {
      ruler = svgEl('svg', { width: 10, height: 10, class: 'ruler' }, document.body);
      ruler.style.cssText = 'position:absolute;left:-9999px;top:0;visibility:hidden;font-family:var(--mono)';
    }
    return ruler;
  }
  function measureText(spans, s) {
    const t = svgEl('text', { x: 0, y: 0 }, rulerSvg());
    applyStyle(t, s);
    setSpans(t, spans);
    const box = t.getBBox();
    t.remove();
    return { width: box.width, height: box.height };
  }

  const engine = ExplainerCore.create({
    measure: measureText,
    now: () => performance.now(),
    label: id => labels[id] || null,
    checked(listId) {
      const list = document.getElementById(listId);
      if (!list || !list.classList.contains('checklist')) return null;
      return [...list.querySelectorAll(':scope > li')].map(li => li.classList.contains('done'));
    },
  });
  const figures = [];
  /** figure(options, setup): see docs/learn-explainer-format.md, Figures. */
  window.figure = function (options, setup) {
    const script = document.currentScript;
    const el = script && script.closest('figure');
    if (!el) { problem('figure()', 'must be called from a <script> inside a <figure>'); return; }
    figures.push({ el, index: engine.define(options, setup) });
  };

  function drawShapes(parent, shapes) {
    for (const sh of shapes) {
      let e;
      if (sh.k === 'group') {
        const t = [], tr = sh.transform;
        if (tr && tr.translate) t.push(`translate(${tr.translate[0]},${tr.translate[1]})`);
        if (tr && tr.scale) t.push(`scale(${tr.scale})`);
        if (tr && tr.rotate) t.push(`rotate(${tr.rotate})`);
        drawShapes(svgEl('g', { transform: t.join(' ') || null, opacity: sh.opacity }, parent), sh.children);
        continue;
      }
      if (sh.k === 'math') { drawMath(parent, sh); continue; }
      if (sh.k === 'line') e = svgEl('line', { x1: sh.x1, y1: sh.y1, x2: sh.x2, y2: sh.y2 }, parent);
      else if (sh.k === 'rect') e = svgEl('rect', { x: sh.x, y: sh.y, width: sh.w, height: sh.h }, parent);
      else if (sh.k === 'circle') e = svgEl('circle', { cx: sh.cx, cy: sh.cy, r: sh.r }, parent);
      else if (sh.k === 'ellipse') e = svgEl('ellipse', { cx: sh.cx, cy: sh.cy, rx: sh.rx, ry: sh.ry }, parent);
      else if (sh.k === 'path') e = svgEl('path', { d: sh.d }, parent);
      else if (sh.k === 'polyline' || sh.k === 'polygon') e = svgEl(sh.k, { points: sh.points.map(p => p.join(',')).join(' ') }, parent);
      else if (sh.k === 'text') e = svgEl('text', { x: sh.x, y: sh.y }, parent);
      else continue;
      applyStyle(e, sh.s);
      if (sh.k === 'text') setSpans(e, sh.spans);
      if (sh.drag != null) { e.style.cursor = sh.cursor || 'grab'; e.__handle = sh.drag; }
    }
  }
  // TeX typeset by KaTeX in a foreignObject, placed so (x, y) is its baseline; typeset again when KaTeX arrives.
  function drawMath(parent, sh) {
    const { x, y, tex } = sh, anchor = sh.s.anchor;
    const span = document.createElement('span');
    span.className = 'math';
    span.style.fontSize = sh.s.size + 'px';
    span.style.color = colourCss(sh.s.fill);
    const fo = svgEl('foreignObject', {}, parent);
    const div = document.createElement('div');
    div.className = 'math';
    // Typeset and measure off screen, then place the box.
    const typeset = () => {
      if (mathReady && window.katex) { window.katex.render(tex, span, { throwOnError: false }); paletteMath(span); }
      else span.textContent = tex;
      const probe = document.createElement('div');
      probe.style.cssText = 'position:absolute;left:-9999px;top:0;visibility:hidden;display:inline-block;font-family:var(--serif)';
      probe.appendChild(span);
      document.body.appendChild(probe);
      const box = span.getBoundingClientRect(), w = Math.ceil(box.width) + 2, h = Math.ceil(box.height) + 2;
      probe.remove();
      div.appendChild(span);
      const left = anchor === 'middle' ? x - w / 2 : anchor === 'end' ? x - w : x;
      for (const [k, v] of Object.entries({ x: left, y: y - h * 0.78, width: w, height: h })) fo.setAttribute(k, v);
    };
    fo.appendChild(div);
    typeset();
    if (!mathReady) lateMath.push(typeset);
  }

  // HTML of the format in a figure's readout or panel: references and math too.
  function showHtml(node, html) {
    node.innerHTML = html;
    wikiLinks(node);
    for (const t of node.querySelectorAll('table')) { const w = document.createElement('div'); w.className = 'table'; t.replaceWith(w); w.appendChild(t); }
    fillRefs(node);
    renderMath(node);
  }

  function mountFigure(rec) {
    const { el, index } = rec;
    const where = el.id ? `figure #${el.id}` : 'a figure';
    const first = engine.mount(index);
    const svg = svgEl('svg', { viewBox: `0 0 ${first.width} ${first.height}`, class: 'drawn', role: 'img' });
    svg.style.maxWidth = first.width + 'px';
    const controls = document.createElement('div'); controls.className = 'controls';
    const readout = document.createElement('div'); readout.className = 'readout';
    const caption = el.querySelector(':scope > figcaption');
    const place = node => el.insertBefore(node, caption);
    // The parts, in order: [controls above], parts placed before, the drawing, controls, the readout, parts placed after.
    const before = document.createElement('div'), after = document.createElement('div');
    before.style.display = after.style.display = 'contents';
    if (first.controlsAbove) place(controls);
    place(before); place(svg);
    if (!first.controlsAbove) place(controls);
    place(readout); place(after);
    controls.hidden = true; readout.hidden = true;

    let shownReadout = null, dragging = null, timer = null, raf = null;
    const shownControls = new Map(), shownParts = new Map();
    const send = ev => { const fr = engine.event(index, ev); if (fr) render(fr, false); schedule(); };
    // Timers and animation: tick the engine when it's due.
    function schedule() {
      if (timer != null) clearTimeout(timer);
      if (raf != null) cancelAnimationFrame(raf);
      timer = raf = null;
      if (!engine.pending(index)) return;
      if (engine.animating(index)) raf = requestAnimationFrame(tick);
      else timer = setTimeout(tick, Math.max(0, engine.due(index) - performance.now()));
    }
    function tick() {
      timer = raf = null;
      const fr = engine.tick(index);
      if (fr) render(fr, false);
      schedule();
    }

    // ----- controls: made once, then updated in place (so focus and a slider's drag stay)
    const control = node => { controls.hidden = false; controls.appendChild(node); return node; };
    function button(onClick) {
      const b = control(document.createElement('button'));
      b.onclick = onClick;
      let label = null;
      return [b, l => { if (l !== label) { label = l; b.innerHTML = l; } }];
    }
    function makeControl(c) {
      const id = c.id;
      if (c.k === 'button' || c.k === 'play') {
        const [b, label] = button(() => send({ k: 'click', control: id }));
        return c => { label(c.label); b.disabled = !!c.disabled; b.classList.toggle('on', c.k === 'play' ? !!c.playing : !!c.on); };
      }
      if (c.k === 'slider') {
        const lab = control(document.createElement('label'));
        lab.textContent = c.label + ' ';
        const input = document.createElement('input');
        Object.assign(input, { type: 'range', min: c.min, max: c.max, step: c.step });
        input.value = c.value;
        input.oninput = () => send({ k: 'input', control: id, value: parseFloat(input.value) });
        lab.appendChild(input);
        return c => { if (parseFloat(input.value) !== c.value) input.value = c.value; };
      }
      if (c.k === 'choice') {
        if (c.label) { const l = control(document.createElement('span')); l.className = 'label'; l.textContent = c.label; }
        const buttons = c.options.map(([v, label]) => {
          const [b, setLabel] = button(() => send({ k: 'choose', control: id, value: v }));
          setLabel(label);
          return [v, b];
        });
        return c => buttons.forEach(([v, b]) => b.classList.toggle('on', v === c.value));
      }
      if (c.k === 'input') {
        const lab = control(document.createElement('label'));
        if (c.label) lab.textContent = c.label + ' ';
        const field = document.createElement('input');
        field.type = 'text'; field.value = c.value; field.placeholder = c.placeholder;
        field.spellcheck = false;
        field.oninput = () => send({ k: 'input', control: id, value: field.value });
        lab.appendChild(field);
        return c => { if (field.value !== c.value) field.value = c.value; };
      }
      if (c.k === 'toggle') {
        const lab = control(document.createElement('label'));
        const input = document.createElement('input');
        input.type = 'checkbox'; input.checked = c.value;
        input.onchange = () => send({ k: 'input', control: id, value: input.checked });
        lab.appendChild(input); lab.appendChild(document.createTextNode(' ' + c.label));
        return c => { input.checked = c.value; };
      }
      if (c.k === 'stepper') {
        const [back, backLabel] = button(() => send({ k: 'click', control: id + ':back' }));
        const [next, nextLabel] = button(() => send({ k: 'click', control: id + ':next' }));
        backLabel('◀ Back'); nextLabel('Next ▶');
        const shown = control(document.createElement('span'));
        shown.className = 'count';
        return c => { back.disabled = c.value === 0; next.disabled = c.value === c.count - 1; shown.textContent = `${c.word} ${c.value + 1} of ${c.count}`; };
      }
      return () => {};
    }
    // ----- parts: code panels, panels and legends
    function makePart(p) {
      if (p.k === 'code') {
        const wrap = document.createElement('div'); wrap.className = 'pre';
        const pre = document.createElement('pre'); pre.className = 'code-panel'; wrap.appendChild(pre);
        let shown = null;
        return [wrap, p => {
          const key = JSON.stringify([p.lines, p.current, p.marks]);
          if (key === shown) return;
          shown = key;
          pre.innerHTML = p.lines.map((l, i) => {
            const n = i + 1, cls = ['ln', p.current.includes(n) ? 'current' : '', p.marks[n] || ''].filter(Boolean).join(' ');
            return `<span class="${cls}">${l}</span>`;
          }).join('');
        }];
      }
      if (p.k === 'panel') {
        const div = document.createElement('div'); div.className = 'panel';
        let shown = null;
        return [div, p => { if (p.html !== shown) { shown = p.html; showHtml(div, p.html || ''); } }];
      }
      if (p.k === 'legend') {
        const div = document.createElement('div'); div.className = 'legend';
        for (const [c, text] of p.items) {
          const key = document.createElement('span'); key.className = 'key';
          const sw = document.createElement('span'); sw.className = 'swatch'; sw.style.background = colourCss(c);
          const t = document.createElement('span'); t.innerHTML = text;
          key.append(sw, t); div.appendChild(key);
        }
        renderMath(div);
        return [div, () => {}];
      }
      return [document.createElement('div'), () => {}];
    }

    // A frame: problems listed, the drawing redrawn, controls, parts and the readout updated.
    // A frame with an error shows it, as the drawing stood when the figure stopped.
    function render(fr, mounting) {
      for (const p of fr.problems) problem(where, p);
      const view = `0 0 ${fr.width} ${fr.height}`;
      if (svg.getAttribute('viewBox') !== view) svg.setAttribute('viewBox', view);
      svg.style.maxWidth = fr.width + 'px';
      while (svg.firstChild) svg.firstChild.remove();
      drawShapes(svg, fr.shapes);
      if (mounting || !fr.error) {
        for (const c of fr.controls) {
          if (!shownControls.has(c.id)) shownControls.set(c.id, makeControl(c));
          shownControls.get(c.id)(c);
        }
      }
      for (const [list, box] of [[fr.before, before], [fr.after, after]]) {
        for (const p of list) {
          if (!shownParts.has(p.id)) { const [node, update] = makePart(p); box.appendChild(node); shownParts.set(p.id, update); }
          if (!fr.error) shownParts.get(p.id)(p);
        }
      }
      if (fr.error) {
        const pre = document.createElement('div'); pre.className = 'figure-error';
        pre.textContent = 'This figure stopped: ' + fr.error;
        place(pre);
        return;
      }
      svg.style.display = fr.drawing ? '' : 'none';
      if (fr.readout != null && fr.readout !== shownReadout) {
        shownReadout = fr.readout;
        readout.hidden = false;
        showHtml(readout, fr.readout);
        if (!mounting) { readout.classList.remove('fade'); void readout.offsetWidth; readout.classList.add('fade'); }
      }
    }

    // Dragging a handle: the pointer in the drawing's coordinates.
    svg.addEventListener('pointerdown', ev => {
      let e = ev.target;
      while (e && e !== svg && e.__handle == null) e = e.parentNode;
      if (!e || e === svg) return;
      dragging = e.__handle;
      engine.event(index, { k: 'grab', handle: dragging });
      svg.setPointerCapture(ev.pointerId);
      ev.preventDefault();
    });
    svg.addEventListener('pointermove', ev => {
      if (dragging == null) return;
      const p = svg.createSVGPoint(); p.x = ev.clientX; p.y = ev.clientY;
      const q = p.matrixTransform(svg.getScreenCTM().inverse());
      send({ k: 'drag', handle: dragging, x: q.x, y: q.y });
    });
    const stop = () => { dragging = null; };
    svg.addEventListener('pointerup', stop); svg.addEventListener('pointercancel', stop);

    render(first, true);
    schedule();
    // A checklist ticked, or math arriving late: draw again.
    redraws.add(kind => send({ k: kind }));
  }


  // ---------- the page's structure ----------
  const labels = {};
  function fillRefs(root) {
    for (const a of root.querySelectorAll('a[href^="#"]')) {
      if (a.hasAttribute('download') || a.hasAttribute('data-copy') || a.textContent.trim()) continue;
      const id = decodeURIComponent(a.getAttribute('href').slice(1));
      if (labels[id]) a.textContent = labels[id];
      else { a.textContent = '#' + id; problem(`<a href="#${id}">`, 'points at nothing on the page'); }
    }
  }
  function copyText(text, button) {
    const done = () => { const was = button.textContent; button.textContent = 'Copied'; setTimeout(() => { button.textContent = was; }, 1200); };
    if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(done, () => fallbackCopy(text, done));
    else fallbackCopy(text, done);
  }
  function fallbackCopy(text, done) {
    const ta = document.createElement('textarea'); ta.value = text; document.body.appendChild(ta); ta.select();
    try { document.execCommand('copy'); done(); } catch (e) { /* nothing to do */ }
    ta.remove();
  }
  const mmss = ms => { const s = Math.floor(ms / 1000); return String(Math.floor(s / 60)).padStart(2, '0') + ':' + String(s % 60).padStart(2, '0'); };

  function stopwatch(el) {
    const key = 'stop-watch:' + (el.id || [...document.querySelectorAll('stop-watch')].indexOf(el));
    const lapNames = (el.getAttribute('laps') || '').split(';').map(s => s.trim()).filter(Boolean);
    let st = Object.assign({ start: null, acc: 0, laps: {}, end: null }, store.get(key, {}));
    const save = () => store.set(key, st);
    const elapsed = () => st.acc + (st.start ? Date.now() - st.start : 0);
    const clock = document.createElement('span'); clock.className = 'clock';
    const laps = document.createElement('span'); laps.className = 'laps';
    const btn = (label, fn) => { const b = document.createElement('button'); b.textContent = label; b.onclick = () => { fn(); save(); tick(); }; return b; };
    el.replaceChildren(clock,
      btn('Start', () => { if (!st.start) { st.start = Date.now(); st.end = null; } }),
      ...lapNames.map(n => btn(n, () => { if (st.start || st.acc) st.laps[n] = elapsed(); })),
      btn('Stop', () => { st.acc = elapsed(); st.start = null; st.end = st.acc; }),
      btn('Reset', () => { st = { start: null, acc: 0, laps: {}, end: null }; }),
      laps);
    function tick() {
      clock.textContent = mmss(elapsed());
      laps.textContent = [...lapNames.filter(n => st.laps[n] != null).map(n => `${n}: ${mmss(st.laps[n])}`), ...(st.end != null ? ['total: ' + mmss(st.end)] : [])].join(' · ');
    }
    tick(); setInterval(tick, 500);
  }

  function checklist(ul) {
    const key = 'checklist:' + ul.id;
    let done = new Set(store.get(key, []));
    [...ul.querySelectorAll(':scope > li')].forEach((li, i) => {
      const box = document.createElement('input'); box.type = 'checkbox';
      const what = document.createElement('div'); what.className = 'what';
      while (li.firstChild) what.appendChild(li.firstChild);
      if (li.dataset.minutes) { const m = document.createElement('span'); m.className = 'minutes'; m.textContent = li.dataset.minutes + ' min'; what.appendChild(m); }
      li.append(box, what);
      const paint = () => { box.checked = done.has(i); li.classList.toggle('done', done.has(i)); };
      box.onchange = () => { box.checked ? done.add(i) : done.delete(i); store.set(key, [...done]); paint(); redraws.forEach(r => r('checked')); };
      paint();
    });
  }

  function build() {
    const main = document.createElement('main');
    for (const node of [...document.body.childNodes]) main.appendChild(node);
    document.body.appendChild(main);
    validate(main);
    literalDollars(main);
    wikiLinks(main);

    let n = 0;
    for (const section of main.querySelectorAll(':scope > section')) {
      const h2 = section.querySelector(':scope > h2');
      if (!h2) continue;
      n++;
      const num = document.createElement('span'); num.className = 'num'; num.textContent = n;
      h2.prepend(num);
      if (section.id) labels[section.id] = `Section ${n}`;
    }
    let k = 0;
    for (const fig of main.querySelectorAll('figure')) {
      const cap = fig.querySelector(':scope > figcaption');
      if (!cap) continue;
      k++;
      const b = document.createElement('b'); b.className = 'fig'; b.textContent = `Figure ${k}. `;
      cap.prepend(b);
      if (fig.id) labels[fig.id] = `Figure ${k}`;
    }
    for (const el of main.querySelectorAll('h3[id], aside[id], details[id]')) labels[el.id] = (el.querySelector('h4, summary') || el).textContent.trim().slice(0, 60);
    fillRefs(main);

    for (const table of main.querySelectorAll('table')) {
      const wrap = document.createElement('div'); wrap.className = 'table';
      table.replaceWith(wrap); wrap.appendChild(table);
    }
    // Mermaid diagrams (`pre.mermaid`, as Mermaid's own pages embed them), drawn when Mermaid arrives.
    const diagrams = [...main.querySelectorAll('pre.mermaid')];
    if (diagrams.length) loadMermaid(diagrams);
    for (const pre of main.querySelectorAll('pre:not(.mermaid)')) {
      const wrap = document.createElement('div'); wrap.className = 'pre';
      pre.replaceWith(wrap); wrap.appendChild(pre);
      if (pre.classList.contains('output')) continue;
      const b = document.createElement('button'); b.className = 'copy'; b.textContent = 'Copy';
      b.onclick = () => copyText(pre.textContent, b);
      wrap.appendChild(b);
    }
    for (const a of main.querySelectorAll('a[download]')) {
      const target = document.getElementById(decodeURIComponent((a.getAttribute('href') || '').slice(1)));
      const file = a.getAttribute('download') || 'file.txt';
      if (!target) { problem(`<a download href="${a.getAttribute('href')}">`, 'points at nothing on the page'); continue; }
      if (!a.textContent.trim()) a.textContent = 'Download ' + file;
      a.addEventListener('click', ev => {
        ev.preventDefault();
        const link = document.createElement('a');
        link.href = URL.createObjectURL(new Blob([target.textContent], { type: 'text/plain' }));
        link.download = file; document.body.appendChild(link); link.click(); link.remove();
      });
    }
    for (const a of main.querySelectorAll('a[data-copy]')) {
      const target = document.getElementById(decodeURIComponent((a.getAttribute('href') || '').slice(1)));
      if (!target) { problem(`<a data-copy href="${a.getAttribute('href')}">`, 'points at nothing on the page'); continue; }
      if (!a.textContent.trim()) a.textContent = 'Copy';
      a.addEventListener('click', ev => { ev.preventDefault(); copyText(target.textContent, a); });
    }
    for (const cols of main.querySelectorAll('div.columns')) {
      const widths = cols.dataset.widths;
      cols.style.gridTemplateColumns = widths ? widths.trim().split(/\s+/).map(w => w + 'fr').join(' ') : `repeat(${cols.children.length}, 1fr)`;
    }
    for (const q of main.querySelectorAll('quiz-link')) {
      const skill = q.getAttribute('skill') || decodeURIComponent(location.pathname.split('/').pop()).replace(/\.html?$/, '');
      const a = document.createElement('a');
      a.href = 'notolibra://learn/quiz?skill=' + encodeURIComponent(skill);
      a.dataset.skill = skill;
      const text = document.createElement('span');
      text.innerHTML = q.innerHTML.trim() || 'Take the quiz on this skill';
      const where = document.createElement('span'); where.className = 'where'; where.textContent = 'Opens in Learn';
      text.appendChild(where);
      const go = document.createElement('span'); go.className = 'go'; go.textContent = '→';
      a.append(text, go);
      q.replaceChildren(a);
    }
    for (const t of main.querySelectorAll('term-link')) {
      const term = t.getAttribute('term') || t.textContent.trim();
      const a = document.createElement('a');
      a.href = 'Terminology.md';
      a.title = `${term}: defined in the lesson's Terminology`;
      while (t.firstChild) a.appendChild(t.firstChild);
      t.appendChild(a);
    }
    for (const ul of main.querySelectorAll('ul.checklist')) checklist(ul);
    for (const w of main.querySelectorAll('stop-watch')) stopwatch(w);

    for (const rec of figures) mountFigure(rec);

    if (problems.length) {
      const box = document.createElement('div'); box.className = 'problems';
      box.innerHTML = `<h4>This page uses ${problems.length === 1 ? 'something' : problems.length + ' things'} the explainer format doesn't have</h4>`;
      const ul = document.createElement('ul');
      for (const p of problems.slice(0, 20)) { const li = document.createElement('li'); li.textContent = p; ul.appendChild(li); }
      box.appendChild(ul);
      main.prepend(box);
      console.warn('Explainer format problems:\n' + problems.join('\n'));
    }
    document.documentElement.dataset.explainer = problems.length ? 'problems' : 'ok';
  }

  loadMath();
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', build);
  else build();
})();
