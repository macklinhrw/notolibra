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
