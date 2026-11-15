/* Notolibra explainer runtime, for browsers (format version 4).
 *
 * Built by scripts/learn/build_runtime.py from the figure engine (core.js and
 * its modules) and browser.js (the browser host), beside this file in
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
/* Notolibra explainer figure engine (format version 4): the core.
 *
 * The figure API (`figure`, `f`): shapes, controls, colour, events, in plain
 * JavaScript with nothing of a browser: no DOM, no timers, no clock. A
 * figure's setup and draw produce frames (plain data: shapes, controls,
 * parts, the readout), which a host draws: browser.js as SVG and HTML, the
 * app with gpui. The frame contract is in docs/learn-explainer-native.md;
 * the API in docs/learn-explainer-format.md.
 *
 * The engine is this file plus modules that register with
 * `ExplainerCore.extend` (motion.js, charts.js, kits.js, scene3d.js, in
 * that order): a new chart type or kit is a module, not a change here.
 */
(function (global) {
  'use strict';

  // ---------- the palette's names, the style keys and their defaults ----------
  const HUES = ['blue', 'green', 'red', 'cyan', 'pink', 'violet', 'orange', 'yellow'];
  const NEUTRALS = ['ink', 'muted', 'faint', 'edge', 'line', 'bg', 'card', 'raised'];
  const COLOURS = [...HUES, ...NEUTRALS, ...HUES.map(h => h + '-soft')];
  const COLOUR_SET = new Set(COLOURS);
  const HUE_SET = new Set(HUES);
  // Tailwind's steps. The plain hue sits at 400.
  const SHADES = [50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 950];
  const SHADE_SET = new Set(SHADES);
  // The house style's palette: what a host without `palette()` is taken to show.
  const HOUSE = {
    blue: '#60a5fa', green: '#4ade80', red: '#f87171', cyan: '#22d3ee', pink: '#f472b6', violet: '#c4b5fd', orange: '#fb923c', yellow: '#facc15',
    ink: '#e5e7eb', muted: '#94a3b8', faint: '#475569', edge: '#334155', line: '#263041', bg: '#0b1120', card: '#131a2a', raised: '#1a2234',
  };
  const HANDLER_KEYS = new Set(['drag', 'click', 'hover', 'wheel', 'title']);
  // Keys the engine acts on itself: they never reach a frame's `s`.
  // `key` and `transition` (React's key, CSS's transition) name a shape across draws: motion.js moves it between them.
  const ENGINE_KEYS = { 'marker-start': 'markerStart', 'marker-end': 'markerEnd', 'dominant-baseline': 'baseline', 'image-rendering': 'rendering', key: 'key', transition: 'transition' };
  const STYLE_KEYS = new Set([
    'fill', 'stroke', 'stroke-width', 'stroke-dasharray', 'stroke-dashoffset', 'stroke-linecap', 'stroke-linejoin', 'opacity', 'fill-opacity', 'stroke-opacity', 'rx',
    'font-size', 'font-weight', 'font-style', 'font-family', 'text-anchor', 'letter-spacing', 'head', 'cursor', 'shadow',
    ...HANDLER_KEYS, ...Object.keys(ENGINE_KEYS),
  ]);
  // A shape's resolved style, `s`, names the keys shortly (the host maps them back).
  const SHORT = {
    fill: 'fill', stroke: 'stroke', 'stroke-width': 'width', 'stroke-dasharray': 'dash', 'stroke-dashoffset': 'dashoffset', 'stroke-linecap': 'linecap', 'stroke-linejoin': 'linejoin',
    opacity: 'opacity', 'fill-opacity': 'fillOpacity', 'stroke-opacity': 'strokeOpacity', rx: 'rx',
    'font-size': 'size', 'font-weight': 'weight', 'font-style': 'style', 'font-family': 'font', 'text-anchor': 'anchor', 'letter-spacing': 'spacing', cursor: 'cursor',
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
    image: {},
  };
  // Spellings from CSS, the canvas and the DOM that mean a style key the format has: taken as that key.
  const STYLE_ALIASES = {
    'fill-style': 'fill', 'stroke-style': 'stroke', 'line-width': 'stroke-width', 'line-cap': 'stroke-linecap', 'line-join': 'stroke-linejoin', 'global-alpha': 'opacity',
    'border-radius': 'rx', 'text-align': 'text-anchor', 'alignment-baseline': 'dominant-baseline', 'text-baseline': 'dominant-baseline',
  };
  // What an SVG, CSS or canvas habit is written as here, where the format spells it another way.
  const GROUP_WAY = 'wrap the shape in f.group({ rotate: deg | [deg, cx, cy], translate: [x, y], scale }, () => { … }) (visual_format topic "shapes"); text in a turned group is drawn level';
  const ARGUMENTS_WAY = 'is one of the shape\'s arguments, before its style: f.rect(x, y, w, h, style), f.circle(cx, cy, r, style), f.line(x1, y1, x2, y2, style), f.path(d, style), f.text(x, y, content, style)';
  const HANDLER_WAY = 'pointer handlers are click: () => …, hover: (x, y) => …, drag: (x, y) => …, wheel: (dy, x, y) => … (visual_format topic "interaction")';
  const STYLE_INSTEAD = {
    transform: GROUP_WAY, rotate: GROUP_WAY, translate: GROUP_WAY, scale: GROUP_WAY, 'transform-origin': GROUP_WAY,
    style: 'write its declarations as keys of this object: { fill: \'blue\', \'stroke-width\': 2 }',
    class: 'shapes take no classes: colour one with fill and stroke (the palette\'s names)', 'class-name': 'shapes take no classes: colour one with fill and stroke (the palette\'s names)',
    'text-decoration': 'text in a drawing isn\'t underlined or struck through: draw an f.line under it, or mark it with font-weight or fill',
    background: 'a shape\'s inside is fill', 'background-color': 'a shape\'s inside is fill',
    border: 'a shape\'s outline is stroke and stroke-width', 'border-color': 'a shape\'s outline is stroke', 'border-width': 'a shape\'s outline is stroke-width', outline: 'a shape\'s outline is stroke and stroke-width',
    filter: 'there is no blur or glow: shadow: true is the one depth shadow', 'box-shadow': 'there is no blur or glow: shadow: true is the one depth shadow', 'text-shadow': 'there is no blur or glow', 'shadow-blur': 'there is no blur or glow: shadow: true is the one depth shadow', 'shadow-color': 'there is no coloured shadow: shadow: true is the one depth shadow',
    'clip-path': 'clipping is a group\'s: f.group({ clip: { rect: [x, y, w, h, rx] } }, () => { … })', mask: 'clipping is a group\'s: f.group({ clip: { rect: [x, y, w, h, rx] } }, () => { … })',
    id: 'key: \'name\' names a shape across draws (with transition, it moves between them)',
    onclick: HANDLER_WAY, 'on-click': HANDLER_WAY, onmouseover: HANDLER_WAY, 'on-mouse-over': HANDLER_WAY, onmousemove: HANDLER_WAY, 'on-mouse-move': HANDLER_WAY, onpointermove: HANDLER_WAY, 'on-pointer-move': HANDLER_WAY, onwheel: HANDLER_WAY, 'on-wheel': HANDLER_WAY, 'pointer-events': HANDLER_WAY,
    'z-index': 'shapes paint in the order drawn: draw it later to put it on top', display: 'draw the shape or don\'t (an if around the call)', visibility: 'draw the shape or don\'t (an if around the call)',
    'marker-mid': 'markers are marker-start and marker-end',
  };
  for (const k of ['x', 'y', 'width', 'height', 'w', 'h', 'cx', 'cy', 'r', 'ry', 'x1', 'y1', 'x2', 'y2', 'd', 'points', 'text', 'content']) STYLE_INSTEAD[k] = ARGUMENTS_WAY;
  // A number written with CSS's px ('12px').
  const px = v => typeof v === 'string' && /^\s*-?[\d.]+(px)?\s*$/.test(v) ? parseFloat(v) : v;
  const NUMERIC_KEYS = new Set(['stroke-width', 'font-size', 'rx', 'letter-spacing', 'opacity', 'fill-opacity', 'stroke-opacity', 'stroke-dashoffset']);
  const ANCHORS = { center: 'middle', centre: 'middle', left: 'start', right: 'end' };
  // CSS's and the canvas's font shorthand ('italic bold 14px sans-serif') as the format's keys.
  function fontShorthand(value) {
    const out = {}, m = /^\s*((?:(?:italic|oblique|normal|bold|bolder|lighter|[1-9]00)\s+)*)(\d+(?:\.\d+)?)(px|pt)?(?:\/\S+)?\s*(.*)$/i.exec(String(value));
    if (!m) return null;
    for (const word of m[1].trim().split(/\s+/).filter(Boolean)) {
      const w = word.toLowerCase();
      if (w === 'italic' || w === 'oblique') out['font-style'] = 'italic';
      else if (w === 'bold' || w === 'bolder') out['font-weight'] = 700;
      else if (/^[1-9]00$/.test(w)) out['font-weight'] = +w;
    }
    out['font-size'] = +m[2];
    const family = m[4].toLowerCase();
    if (family) out['font-family'] = /mono|courier|consolas|menlo|code/.test(family) ? 'mono' : /sans|arial|helvetica|inter|system|roboto|verdana/.test(family) ? 'sans' : /serif|times|georgia/.test(family) ? 'serif' : 'sans';
    return out;
  }
  // SVG's transform list ('translate(10 20) rotate(30)') as one matrix, or null where it isn't one.
  function transformList(text) {
    let m = [1, 0, 0, 1, 0, 0], any = false;
    const re = /([a-zA-Z]+)\s*\(([^)]*)\)/g;
    for (let hit; (hit = re.exec(String(text)));) {
      const v = hit[2].split(/[\s,]+/).filter(Boolean).map(Number), name = hit[1];
      if (v.some(n => !(n === n))) return null;
      let t;
      if (name === 'translate') t = [1, 0, 0, 1, v[0] || 0, v[1] || 0];
      else if (name === 'scale') t = [v[0] ?? 1, 0, 0, v[1] ?? v[0] ?? 1, 0, 0];
      else if (name === 'rotate') { const a = (v[0] || 0) * Math.PI / 180, c = Math.cos(a), sn = Math.sin(a), cx = v[1] || 0, cy = v[2] || 0; t = [c, sn, -sn, c, cx - c * cx + sn * cy, cy - sn * cx - c * cy]; }
      else if (name === 'skewX') t = [1, 0, Math.tan((v[0] || 0) * Math.PI / 180), 1, 0, 0];
      else if (name === 'skewY') t = [1, Math.tan((v[0] || 0) * Math.PI / 180), 0, 1, 0, 0];
      else if (name === 'matrix' && v.length === 6) t = v;
      else return null;
      m = [m[0] * t[0] + m[2] * t[1], m[1] * t[0] + m[3] * t[1], m[0] * t[2] + m[2] * t[3], m[1] * t[2] + m[3] * t[3], m[0] * t[4] + m[2] * t[5] + m[4], m[1] * t[4] + m[3] * t[5] + m[5]];
      any = true;
    }
    return any ? m : null;
  }
  const FONTS = new Set(['mono', 'sans', 'serif']);
  const MARKERS = ['arrow', 'dot', 'bar'];
  const CODE_MARKS = ['deleted', 'changed', 'added', 'pending'];
  const escape = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

  // ---------- names: what a mistyped one was probably meant to be ----------
  function distance(a, b) {
    let before = null, prev = Array.from({ length: b.length + 1 }, (_, j) => j);
    for (let i = 1; i <= a.length; i++) {
      const cur = [i];
      for (let j = 1; j <= b.length; j++) {
        cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
        // Two letters swapped count once (`lable` is one from `label`, as it is from `table`).
        if (before && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) cur[j] = Math.min(cur[j], before[j - 2] + 1);
      }
      before = prev; prev = cur;
    }
    return prev[b.length];
  }
  // The names nearest `name` by edit distance (one inside the other counts as near), nearest first.
  function nearest(name, names, count = 2) {
    const a = String(name).toLowerCase();
    const scored = [];
    for (const n of names) {
      const b = String(n).toLowerCase(), d = distance(a, b);
      const inside = a.length >= 3 && b.length >= 3 && (a.includes(b) || b.includes(a));
      scored.push([inside ? Math.min(d, 2.5) : d, n]);
    }
    scored.sort((x, y) => x[0] - y[0] || String(x[1]).length - String(y[1]).length);
    const limit = Math.max(2, Math.ceil(a.length * 0.4));
    return scored.filter(s => s[0] <= limit).slice(0, count).map(s => s[1]);
  }
  const nearestHint = (name, names) => { const n = nearest(name, names); return n.length ? `; nearest: ${n.join(', ')}` : ''; };
  // Which topic of the reference (`visual_format { topic }`) has each of f's methods.
  const TOPICS = {};
  for (const [topic, names] of Object.entries({
    shapes: 'line arrow bentArrow polyArrow rect circle ellipse path polyline polygon text math group image label textbox',
    colour: 'scale linearGradient radialGradient hatch',
    page: 'button slider choice toggle input stepper play readout code panel legend checked after every clearTimers ref measure size num width height',
    kits: 'callout chips axes curve',
  })) for (const n of names.split(' ')) TOPICS[n] = topic;
  // Names agents reach for from other libraries, and what the format has for them.
  const INSTEAD = {
    heatmap: [['image', 'plot'], 'charts'], imshow: [['image', 'plot'], 'charts'], histogram: [['plot', 'chart'], 'charts'], scatter: [['plot', 'chart'], 'charts'], bar: [['plot', 'chart'], 'charts'], pie: [['plot', 'chart'], 'charts'],
    img: [['image'], 'shapes'], picture: [['image'], 'shapes'], pixels: [['image'], 'shapes'], html: [['label'], 'shapes'], foreignObject: [['label'], 'shapes'], annotation: [['label', 'callout'], 'shapes'],
    gradient: [['linearGradient', 'radialGradient'], 'colour'], pattern: [['hatch'], 'colour'], colorscale: [['scale'], 'colour'], colourScale: [['scale'], 'colour'], colorScale: [['scale'], 'colour'],
    clip: [['group'], 'shapes'], clipPath: [['group'], 'shapes'], transform: [['group'], 'shapes'], g: [['group'], 'shapes'], tooltip: [['label'], 'interaction'],
    setTimeout: [['after'], 'page'], setInterval: [['every'], 'page'], requestAnimationFrame: [['play', 'every'], 'page'],
    array: [['tensor', 'cells', 'matrix'], 'kits'], ndarray: [['tensor'], 'kits'], numpy: [['tensor'], 'kits'], cube: [['tensor', 'three'], 'kits'], block: [['tensor'], 'kits'],
    fitCamera: [['fit'], '3d'], zoomToFit: [['fit'], '3d'], fitView: [['fit'], '3d'], frame: [['fit'], '3d'], sprite: [['faceText', 'label3d'], '3d'], text3d: [['faceText', 'label3d'], '3d'],
  };
  function missingMethod(f, name) {
    if (REFLEXES[name]) return `f.${name} isn't in the format: ${REFLEXES[name][0]} (visual_format topic "${REFLEXES[name][1]}")`;
    if (CANVAS_STATE[name]) return `f.${name} isn't in the format: there is no canvas state, and a style goes on each shape, as ${CANVAS_STATE[name]} (f.rect(x, y, w, h, { fill: 'blue', 'stroke-width': 2 }); visual_format topic "shapes")`;
    const own = Object.keys(f).filter(k => k[0] !== '_');
    const [names, topic] = INSTEAD[name] || [nearest(name, own), null];
    const where = topic || TOPICS[names[0]];
    return `f.${name} isn't in the format${names.length ? `; nearest: ${names.map(n => 'f.' + n).join(', ')}` : ''}${where ? ` (visual_format topic "${where}")` : ' (visual_format lists what is)'}`;
  }
  // Reflexes from the canvas, the DOM and d3: there is nothing of theirs to hold, and what the format has instead.
  const NO_CANVAS = 'there is no canvas context: f\'s own calls draw';
  const NO_DOM = 'there is no DOM or SVG tree to build: each shape is a call (f.rect, f.circle, f.line, f.path, f.text), and f.group is <g>';
  const ONE_PATH = 'a path is one call: f.path(\'M10,10 L50,40 Z\', { stroke, fill }), or f.polyline(points) and f.polygon(points)';
  const AS_GROUP = 'f.group({ translate: [x, y], rotate: deg, scale }, () => { … }) moves, turns and scales what is drawn inside';
  const REFLEXES = {};
  for (const [names, note, topic] of [
    ['ctx context canvas getContext', NO_CANVAS + ' (f.rect, f.circle, f.path, f.text)', 'shapes'],
    ['beginPath moveTo lineTo closePath stroke fill quadraticCurveTo bezierCurveTo arcTo', NO_CANVAS + '; ' + ONE_PATH, 'shapes'],
    ['fillRect strokeRect clearRect roundRect', NO_CANVAS + ': f.rect(x, y, w, h, { fill, stroke, rx })', 'shapes'],
    ['fillText strokeText measureText', NO_CANVAS + ': f.text(x, y, content, { fill, \'font-size\' }), and f.measure(content, style) for its width', 'shapes'],
    ['drawImage putImageData createImageData', NO_CANVAS + ': f.image(x, y, w, h, source) takes a vault picture\'s path, { data, scale } or { rgba, width, height }', 'shapes'],
    ['save restore translate rotate setTransform resetTransform', NO_CANVAS + ': ' + AS_GROUP, 'shapes'],
    ['svg append appendChild select selectAll attr createElement createElementNS innerHTML el element node root dom document', NO_DOM, 'shapes'],
    ['add addShape draw', 'a shape is drawn by its own call (f.rect, f.circle, f.line, f.path, f.text), in the order called', 'shapes'],
  ]) for (const n of names.split(' ')) REFLEXES[n] = [note, topic];
  // The canvas's state, set as properties: here a style goes on each shape.
  const CANVAS_STATE = { fillStyle: 'fill', strokeStyle: 'stroke', lineWidth: '\'stroke-width\'', font: '\'font-size\', \'font-weight\' and \'font-family\'', globalAlpha: 'opacity', textAlign: '\'text-anchor\'', textBaseline: '\'dominant-baseline\'', lineCap: '\'stroke-linecap\'', lineJoin: '\'stroke-linejoin\'', shadowBlur: 'shadow: true', shadowColor: 'shadow: true' };

  // ---------- colour: the theme's palette as RGB, and what is computed from it ----------
  const clamp01 = v => Math.max(0, Math.min(1, v));
  const toLinear = c => c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  const fromLinear = c => c <= 0.0031308 ? 12.92 * c : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
  // sRGB (0–1) to OKLab [L, a, b] and back (Björn Ottosson's matrices).
  function toOklab(rgb) {
    const r = toLinear(rgb[0]), g = toLinear(rgb[1]), b = toLinear(rgb[2]);
    const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    return [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s];
  }
  function fromOklab(lab) {
    const l = Math.pow(lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2], 3);
    const m = Math.pow(lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2], 3);
    const s = Math.pow(lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2], 3);
    return [fromLinear(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s), fromLinear(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s), fromLinear(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)];
  }
  const inGamut = rgb => rgb.every(c => c >= -0.0005 && c <= 1.0005);
  // OKLCH to sRGB, its chroma brought in until the screen can show it (the lightness kept).
  function fromOklch(L, C, h) {
    let rgb = fromOklab([L, C * Math.cos(h), C * Math.sin(h)]);
    if (!inGamut(rgb)) {
      let lo = 0, hi = C;
      for (let i = 0; i < 18; i++) {
        const mid = (lo + hi) / 2;
        if (inGamut(fromOklab([L, mid * Math.cos(h), mid * Math.sin(h)]))) lo = mid; else hi = mid;
      }
      rgb = fromOklab([L, lo * Math.cos(h), lo * Math.sin(h)]);
    }
    return rgb.map(clamp01);
  }
  // A shade's place on its ramp: how far its lightness is from the hue's towards
  // paper (above 400) or ink (below), and how much of the hue's chroma it keeps.
  const SHADE_LIGHT = { 50: 0.92, 100: 0.82, 200: 0.62, 300: 0.34 };
  const SHADE_DARK = { 500: 0.16, 600: 0.32, 700: 0.47, 800: 0.6, 900: 0.71, 950: 0.84 };
  const SHADE_CHROMA = { 50: 0.16, 100: 0.3, 200: 0.52, 300: 0.8, 400: 1, 500: 1.04, 600: 1, 700: 0.9, 800: 0.76, 900: 0.62, 950: 0.46 };
  function shadeOf(rgba, step) {
    if (step === 400) return rgba;
    const [L, a, b] = toOklab(rgba), C = Math.hypot(a, b), h = Math.atan2(b, a);
    const l = step < 400 ? L + (0.985 - L) * SHADE_LIGHT[step] : L + (0.13 - L) * SHADE_DARK[step];
    return [...fromOklch(l, C * SHADE_CHROMA[step], h), rgba[3]];
  }
  const byte = v => Math.round(clamp01(v) * 255);
  const hex2 = n => (n < 16 ? '0' : '') + n.toString(16);
  // [r, g, b, a] as a frame carries a computed colour: #rrggbb, or #rrggbbaa when it isn't opaque.
  const toHex = c => '#' + hex2(byte(c[0])) + hex2(byte(c[1])) + hex2(byte(c[2])) + (c[3] < 0.998 ? hex2(byte(c[3])) : '');
  const toHex8 = c => '#' + hex2(byte(c[0])) + hex2(byte(c[1])) + hex2(byte(c[2])) + hex2(byte(c[3]));
  function parseHex(v) {
    if (Array.isArray(v)) return v.length >= 3 ? [+v[0], +v[1], +v[2], v[3] == null ? 1 : +v[3]] : null;
    const m = typeof v === 'string' && /^#([0-9a-f]{3,8})$/i.exec(v.trim());
    if (!m || m[1].length === 5 || m[1].length === 7) return null;
    const h = m[1].length <= 4 ? m[1].split('').map(x => x + x).join('') : m[1];
    const at = i => parseInt(h.slice(i, i + 2), 16) / 255;
    return [at(0), at(2), at(4), h.length === 8 ? at(6) : 1];
  }
  // Plotly's sequential scales, as their own colours; the rest are made of the palette's.
  const FIXED_SCALES = {
    Viridis: ['#440154', '#482878', '#3e4989', '#31688e', '#26828e', '#1f9e89', '#35b779', '#6ece58', '#b5de2b', '#fde725'],
    Plasma: ['#0d0887', '#46039f', '#7201a8', '#9c179e', '#bd3786', '#d8576b', '#ed7953', '#fb9f3a', '#fdca26', '#f0f921'],
    Inferno: ['#000004', '#1b0c41', '#4a0c6b', '#781c6d', '#a52c60', '#cf4446', '#ed6925', '#fb9b06', '#f7d13d', '#fcffa4'],
    Magma: ['#000004', '#180f3d', '#440f76', '#721f81', '#9e2f7f', '#cd4071', '#f1605d', '#fd9668', '#feca8d', '#fcfdbf'],
    Cividis: ['#00224e', '#123570', '#3b496c', '#575d6d', '#707173', '#8a8678', '#a59c74', '#c3b369', '#e1cc55', '#fee838'],
    Turbo: ['#30123b', '#4145ab', '#4675ed', '#39a2fc', '#1bcfd4', '#24eca6', '#61fc6c', '#a4fc3b', '#d1e834', '#f3c63a', '#fe9b2d', '#f36315', '#d93806', '#b11901', '#7a0402'],
  };
  // From the page's background to the theme's hue, so they read in any theme; diverging ones pass through it.
  const PALETTE_SCALES = {
    Blues: ['bg', 'blue'], Greens: ['bg', 'green'], Reds: ['bg', 'red'], Greys: ['bg', 'ink'],
    RdBu: ['blue', 'bg', 'red'], PiYG: ['pink', 'bg', 'green'], Spectral: ['red', 'orange', 'yellow', 'green', 'blue'],
  };
  const SCALE_NAMES = [...Object.keys(FIXED_SCALES), ...Object.keys(PALETTE_SCALES)];
  const evenly = list => list.map((c, i) => [list.length > 1 ? i / (list.length - 1) : 0, c]);

  /** A paint for `fill` or `stroke` (f.linearGradient, f.radialGradient, f.hatch): kept as written, resolved when a shape takes it. */
  class Paint {
    constructor(kind, spec) { this.kind = kind; this.spec = spec; this.at = -1; this.made = null; Object.freeze(this.spec); }
  }
  const PAINT_KEYS = {
    linear: ['x1', 'y1', 'x2', 'y2', 'stops', 'units', 'gradientUnits'],
    radial: ['cx', 'cy', 'r', 'stops', 'units', 'gradientUnits'],
    hatch: ['angle', 'gap', 'stroke', 'stroke-width', 'strokeWidth'],
  };
  const fraction = v => typeof v === 'string' && v.trim().endsWith('%') ? parseFloat(v) / 100 : +v;

  // One page's colours: the host's palette read once per engine call, and everything computed from it kept until it changes.
  function colourContext(host) {
    let source = null, key = '', base = {}, cache = new Map();
    const issued = new Set();
    const ctx = { generation: 0 };
    ctx.refresh = () => {
      const p = (host.palette && host.palette()) || HOUSE;
      if (p === source) return;
      source = p;
      const k = JSON.stringify(p);
      if (k === key) return;
      key = k; base = {}; cache = new Map(); ctx.generation++;
      for (const name of [...HUES, ...NEUTRALS]) base[name] = parseHex(p[name]) || parseHex(HOUSE[name]);
    };
    function parse(v) {
      if (v === 'none') return { frame: 'none', rgba: null, computed: false };
      const slash = v.indexOf('/'), name = slash < 0 ? v : v.slice(0, slash);
      let alpha = 1;
      if (slash >= 0) {
        const t = v.slice(slash + 1);
        if (!/^\d+(\.\d+)?$/.test(t) || +t > 100) return null;
        alpha = +t / 100;
      }
      let rgba = null, plain = false, fixed = false;
      if (base[name]) { rgba = base[name]; plain = true; }
      else if (name.endsWith('-soft') && HUE_SET.has(name.slice(0, -5))) { const b = base[name.slice(0, -5)]; rgba = [b[0], b[1], b[2], b[3] * 0.16]; plain = true; }
      else {
        const m = /^([a-z]+)-(\d+)$/.exec(name);
        if (m && HUE_SET.has(m[1]) && SHADE_SET.has(+m[2])) rgba = shadeOf(base[m[1]], +m[2]);
        else if (issued.has(name)) { rgba = parseHex(name); fixed = true; }
      }
      if (!rgba) return null;
      // A palette name stays a name in the frame (the host knows it, as in version 3); anything else is computed here.
      if (plain && slash < 0) return { frame: v, rgba, computed: false };
      const out = [rgba[0], rgba[1], rgba[2], rgba[3] * alpha];
      return { frame: toHex(out), rgba: out, computed: !fixed };
    }
    /** A colour as the format writes it: { frame, rgba, computed }, or null when it isn't one. */
    ctx.lookup = v => {
      if (typeof v !== 'string') return null;
      let hit = cache.get(v);
      if (hit === undefined) { hit = parse(v); cache.set(v, hit); }
      return hit;
    };
    /** A computed colour handed to the page (a scale's): a style takes it back as written. */
    ctx.issue = rgba => { const h = toHex(rgba); issued.add(h); return h; };
    // f.scale: a named scale or the page's own stops, over [lo, hi].
    ctx.scale = (spec, domain) => {
      let stops, fixed = false, name = null;
      if (typeof spec === 'string') {
        name = SCALE_NAMES.find(n => n.toLowerCase() === spec.toLowerCase());
        if (!name) throw new Error(`"${spec}" isn't a colour scale the format has${nearestHint(spec, SCALE_NAMES)} (it has ${SCALE_NAMES.join(', ')}, or stops as [[0, 'blue'], [1, 'red']])`);
        fixed = !!FIXED_SCALES[name];
        stops = evenly(FIXED_SCALES[name] || PALETTE_SCALES[name]);
      } else if (Array.isArray(spec) && spec.length >= 2) {
        stops = spec.every(Array.isArray) ? spec.map(s => [fraction(s[0]), s[1]]) : evenly(spec);
        stops.sort((a, b) => a[0] - b[0]);
        for (const [, c] of stops) if (!ctx.lookup(c) || c === 'none') throw new Error(`a colour scale's stop "${c}" isn't a colour of the palette${nearestHint(c, COLOURS)}`);
      } else throw new Error(`f.scale takes a scale's name (${SCALE_NAMES.join(', ')}) or stops as [[0, 'blue'], [1, 'red']]`);
      const lo = domain && domain[0] != null ? +domain[0] : 0, hi = domain && domain[1] != null ? +domain[1] : 1;
      let at = -1, labs = null, memo = null;
      const prepare = () => {
        if (at === ctx.generation) return;
        at = ctx.generation; memo = new Map();
        labs = stops.map(([t, c]) => { const rgba = fixed ? parseHex(c) : ctx.lookup(c).rgba; return [t, toOklab(rgba), rgba[3]]; });
      };
      // The colour at v as [r, g, b, a]; null where v isn't a number.
      const rgbaAt = v => {
        const t = hi === lo ? 0.5 : (v - lo) / (hi - lo);
        if (v == null || !(t === t)) return null;
        prepare();
        const q = Math.round(clamp01(t) * 1023);
        let hit = memo.get(q);
        if (hit) return hit;
        const u = q / 1023;
        let i = 1;
        while (i < labs.length - 1 && labs[i][0] < u) i++;
        const [t0, a, aa] = labs[i - 1], [t1, b, ba] = labs[i];
        const k = t1 > t0 ? clamp01((u - t0) / (t1 - t0)) : 0;
        hit = [...fromOklab([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]).map(clamp01), aa + (ba - aa) * k];
        memo.set(q, hit);
        return hit;
      };
      const fn = v => { const c = rgbaAt(v); return c ? ctx.issue(c) : 'none'; };
      fn.rgba = rgbaAt; fn.domain = [lo, hi]; fn.scale = name;
      return fn;
    };
    // A paint as a frame carries it, made again when the palette changes.
    ctx.paint = p => {
      if (p.at === ctx.generation) return p.made;
      const o = p.spec, stop = c => { const e = ctx.lookup(c); return e && e.rgba ? toHex8(e.rgba) : '#00000000'; };
      const units = (o.units || o.gradientUnits) === 'userSpaceOnUse' || o.units === 'user' ? 'user' : 'box';
      const stops = () => (o.stops || []).map(s => [clamp01(fraction(s[0])), stop(s[1])]).sort((a, b) => a[0] - b[0]);
      if (p.kind === 'linear') p.made = { k: 'linear', x1: +(o.x1 ?? 0), y1: +(o.y1 ?? 0), x2: +(o.x2 ?? 1), y2: +(o.y2 ?? 0), units, stops: stops() };
      else if (p.kind === 'radial') p.made = { k: 'radial', cx: +(o.cx ?? 0.5), cy: +(o.cy ?? 0.5), r: +(o.r ?? 0.5), units, stops: stops() };
      else p.made = { k: 'hatch', angle: +(o.angle ?? 45), gap: Math.max(1, +(o.gap ?? 6)), stroke: stop(o.stroke ?? 'muted'), width: +(o['stroke-width'] ?? o.strokeWidth ?? 1) };
      p.at = ctx.generation;
      return p.made;
    };
    ctx.refresh();
    return ctx;
  }

  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  function base64(bytes) {
    const parts = [], n = bytes.length;
    let out = '', i = 0;
    for (; i + 2 < n; i += 3) {
      const v = bytes[i] << 16 | bytes[i + 1] << 8 | bytes[i + 2];
      out += B64[v >> 18] + B64[v >> 12 & 63] + B64[v >> 6 & 63] + B64[v & 63];
      if (out.length >= 8192) { parts.push(out); out = ''; }
    }
    if (i + 1 === n) { const v = bytes[i] << 16; out += B64[v >> 18] + B64[v >> 12 & 63] + '=='; }
    else if (i + 2 === n) { const v = bytes[i] << 16 | bytes[i + 1] << 8; out += B64[v >> 18] + B64[v >> 12 & 63] + B64[v >> 6 & 63] + '='; }
    parts.push(out);
    return parts.join('');
  }

  // ---------- geometry: transforms, and where a path starts and ends ----------
  const IDENTITY = [1, 0, 0, 1, 0, 0];
  // SVG's matrix(a b c d e f); `m · n` applies n first.
  const multiply = (m, n) => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
  const isIdentity = m => m.every((v, i) => Math.abs(v - IDENTITY[i]) < 1e-12);
  const NUMBER = /[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/y;
  // SVG path data as absolute segments: M, L, C, Q, A and Z, each with where it starts (px, py).
  function pathSegments(d) {
    const s = String(d), n = s.length, out = [];
    let i = 0, cmd = null, x = 0, y = 0, sx = 0, sy = 0, lastC = null, lastQ = null;
    const skip = () => { while (i < n && (s.charCodeAt(i) <= 32 || s[i] === ',')) i++; };
    const num = () => { skip(); NUMBER.lastIndex = i; const m = NUMBER.exec(s); if (!m) { i = n; return NaN; } i += m[0].length; return +m[0]; };
    const flag = () => { skip(); const c = s[i]; if (c === '0' || c === '1') { i++; return +c; } return num(); };
    const push = seg => { seg.px = x; seg.py = y; out.push(seg); if (seg.c !== 'Z') { x = seg.x; y = seg.y; } };
    while (i < n) {
      skip();
      if (i >= n) break;
      if (/[a-zA-Z]/.test(s[i])) cmd = s[i++];
      else if (cmd == null) break;
      const rel = cmd === cmd.toLowerCase(), C = cmd.toUpperCase(), ox = rel ? x : 0, oy = rel ? y : 0;
      if (C === 'Z') { push({ c: 'Z', x: sx, y: sy }); x = sx; y = sy; lastC = lastQ = null; cmd = null; continue; }
      const before = out.length;
      if (C === 'M') { const nx = num() + ox, ny = num() + oy; push({ c: 'M', x: nx, y: ny }); sx = nx; sy = ny; cmd = rel ? 'l' : 'L'; }
      else if (C === 'L') push({ c: 'L', x: num() + ox, y: num() + oy });
      else if (C === 'H') push({ c: 'L', x: num() + ox, y });
      else if (C === 'V') push({ c: 'L', x, y: num() + oy });
      else if (C === 'C') push({ c: 'C', x1: num() + ox, y1: num() + oy, x2: num() + ox, y2: num() + oy, x: num() + ox, y: num() + oy });
      else if (C === 'S') { const [rx, ry] = lastC ? [2 * x - lastC[0], 2 * y - lastC[1]] : [x, y]; push({ c: 'C', x1: rx, y1: ry, x2: num() + ox, y2: num() + oy, x: num() + ox, y: num() + oy }); }
      else if (C === 'Q') push({ c: 'Q', x1: num() + ox, y1: num() + oy, x: num() + ox, y: num() + oy });
      else if (C === 'T') { const [rx, ry] = lastQ ? [2 * x - lastQ[0], 2 * y - lastQ[1]] : [x, y]; push({ c: 'Q', x1: rx, y1: ry, x: num() + ox, y: num() + oy }); }
      else if (C === 'A') push({ c: 'A', rx: Math.abs(num()), ry: Math.abs(num()), rot: num(), large: flag(), sweep: flag(), x: num() + ox, y: num() + oy });
      else break;
      const seg = out[before];
      if (!seg || !(seg.x === seg.x) || !(seg.y === seg.y)) { out.length = before; break; }
      lastC = seg.c === 'C' ? [seg.x2, seg.y2] : null;
      lastQ = seg.c === 'Q' ? [seg.x1, seg.y1] : null;
    }
    return out;
  }
  // The direction of travel where an arc starts and ends (SVG's implementation notes, F.6.5).
  function arcDirections(seg) {
    const phi = seg.rot * Math.PI / 180, cos = Math.cos(phi), sin = Math.sin(phi);
    const dx = (seg.px - seg.x) / 2, dy = (seg.py - seg.y) / 2, x1 = cos * dx + sin * dy, y1 = -sin * dx + cos * dy;
    let rx = seg.rx, ry = seg.ry;
    if (!(rx > 0) || !(ry > 0)) return null;
    const lambda = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if (lambda > 1) { rx *= Math.sqrt(lambda); ry *= Math.sqrt(lambda); }
    const den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    if (!(den > 0)) return null;
    const co = (seg.large === seg.sweep ? -1 : 1) * Math.sqrt(Math.max(0, (rx * rx * ry * ry - den) / den));
    const cx = co * rx * y1 / ry, cy = -co * ry * x1 / rx;
    const dir = (ux, uy) => { const tx = -rx * uy, ty = ry * ux, k = seg.sweep ? 1 : -1; return [k * (cos * tx - sin * ty), k * (sin * tx + cos * ty)]; };
    return [dir((x1 - cx) / rx, (y1 - cy) / ry), dir((-x1 - cx) / rx, (-y1 - cy) / ry)];
  }
  const unit = (dx, dy) => { const len = Math.hypot(dx, dy); return len > 1e-9 ? [dx / len, dy / len] : null; };
  // The way a segment is heading where it ends, and where it starts.
  function endDirection(seg) {
    if (seg.c === 'A') { const d = arcDirections(seg); if (d) return unit(d[1][0], d[1][1]); }
    return (seg.c === 'C' && (unit(seg.x - seg.x2, seg.y - seg.y2) || unit(seg.x - seg.x1, seg.y - seg.y1))) || (seg.c === 'Q' && unit(seg.x - seg.x1, seg.y - seg.y1)) || unit(seg.x - seg.px, seg.y - seg.py);
  }
  function startDirection(seg) {
    if (seg.c === 'A') { const d = arcDirections(seg); if (d) return unit(d[0][0], d[0][1]); }
    return (seg.c === 'C' && (unit(seg.x1 - seg.px, seg.y1 - seg.py) || unit(seg.x2 - seg.px, seg.y2 - seg.py))) || (seg.c === 'Q' && unit(seg.x1 - seg.px, seg.y1 - seg.py)) || unit(seg.x - seg.px, seg.y - seg.py);
  }
  const r3 = v => +(+v).toFixed(3);
  function pathData(segments) {
    return segments.map(g => g.c === 'Z' ? 'Z'
      : g.c === 'C' ? `C${r3(g.x1)},${r3(g.y1)} ${r3(g.x2)},${r3(g.y2)} ${r3(g.x)},${r3(g.y)}`
      : g.c === 'Q' ? `Q${r3(g.x1)},${r3(g.y1)} ${r3(g.x)},${r3(g.y)}`
      : g.c === 'A' ? `A${r3(g.rx)},${r3(g.ry)} ${r3(g.rot)} ${g.large ? 1 : 0} ${g.sweep ? 1 : 0} ${r3(g.x)},${r3(g.y)}`
      : `${g.c}${r3(g.x)},${r3(g.y)}`).join('');
  }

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

  // ---------- modules ----------
  const modules = [];
  /** ExplainerCore.extend(install, { topic }?): install(f, kit) runs once per figure, before its setup, and adds methods to f. */
  function extend(install, about) {
    if (typeof install !== 'function') throw new Error('ExplainerCore.extend takes a function (f, kit) => …');
    modules.push({ install, topic: (about && about.topic) || null });
  }

  /** ExplainerCore.create(host): an engine for one page's figures (see the frame contract). */
  function create(host) {
    const figures = [];
    const colours = colourContext(host);
    const at = index => {
      const fig = figures[index];
      if (!fig) throw new Error(`no figure ${index}`);
      return fig;
    };
    return {
      define(options, setup) {
        if (typeof options === 'function') { setup = options; options = {}; }
        figures.push(makeFigure(host, colours, options || {}, setup));
        return figures.length - 1;
      },
      mount: index => at(index).mount(),
      event: (index, event) => at(index).event(event || {}),
      tick: index => at(index).tick(),
      pending: index => at(index).pending(),
      animating: index => at(index).animating(),
      due: index => at(index).due(),
      buffer: (index, id) => at(index).buffer(id),
      get count() { return figures.length; },
    };
  }

  // ---------- one figure ----------
  const FIGURE_OPTIONS = ['width', 'height', 'controls', 'transition'];
  const OPTION_INSTEAD = {
    title: 'a figure\'s words are its <figcaption>, after the script', caption: 'a figure\'s words are its <figcaption>, after the script',
    background: 'the card is the theme\'s: draw an f.rect first for a ground of your own', margin: 'a drawing has no margins: place shapes where they go', padding: 'a drawing has no padding: place shapes where they go',
    id: 'the id goes on the element: <figure id="…">', class: 'the class goes on the element: <figure class="wide">', responsive: 'a drawing wider than its column is scaled down, text and all', preserveAspectRatio: 'a drawing keeps its shape; f.view has preserveAspectRatio',
  };
  function makeFigure(host, colours, options, setup) {
    // SVG's viewBox from the origin is the drawing's size; any other is a view inside the drawing.
    let viewBox = null, viewBoxProblem = null;
    if (options.viewBox != null) {
      const vb = typeof options.viewBox === 'string' ? options.viewBox.trim().split(/[\s,]+/).map(Number) : options.viewBox;
      if (Array.isArray(vb) && vb.length === 4 && vb.every(v => typeof v === 'number' && v === v) && vb[0] === 0 && vb[1] === 0 && vb[2] > 0 && vb[3] > 0) viewBox = vb;
      else viewBoxProblem = 'figure\'s viewBox is taken as its size when it starts at 0 0 ("0 0 640 360"); for other coordinates draw inside f.view({ viewBox: [x, y, w, h] }, () => { … }) (visual_format topic "layout")';
    }
    let W = options.width || (viewBox ? viewBox[2] : 760), H = options.height || (viewBox ? viewBox[3] : 300);
    let root = [], stack = [root], handles = new Map(), grabs = new Map(), hovers = new Map(), handleSerial = 0, hoverSerial = 0, dragging = null, hovering = null;
    let draw = null, readoutHtml = null, failed = false, error = null, mounted = false;
    let problems = [];
    const controls = [], before = [], after = [], marks = [], plays = [];
    const timers = new Map(), animations = new Set(), buffers = new Map();
    let timerSerial = 0, controlSerial = 0, bufferSerial = 0;
    // This draw's keyed shapes (style key `key`): shape -> { key, transition }. Modules read them after a draw (kit.afterDraw).
    let keyed = null, keyNames = null;
    // What modules hang on a figure: called after each draw, and given a frame's shapes to show (kit.afterDraw, kit.present).
    const drawHooks = [], presenters = [];
    // The views being drawn in (kit.within), outermost first: each maps a point of its parent's coordinates to its own.
    const views = [];
    // Drawn again on the next tick (kit.redraw), once however often it's asked.
    let dirty = false;
    // A figure that only draws in setup can't draw again: its computed colours are put right when the palette changes.
    // `repaints` are a module's own (kit.recolour): what it placed, coloured again in place.
    let settingUp = false, recolour = [], recoloured = false, paletteAt = colours.generation;
    const repaints = [];
    const problem = what => { if (!problems.includes(what)) problems.push(what); };
    if (viewBoxProblem) problem(viewBoxProblem);
    for (const k of Object.keys(options)) if (!FIGURE_OPTIONS.includes(k) && k !== 'viewBox') problem(OPTION_INSTEAD[k] ? `"${k}" isn't a figure option: ${OPTION_INSTEAD[k]}` : `"${k}" isn't a figure option${nearestHint(k, FIGURE_OPTIONS)} (figure takes ${FIGURE_OPTIONS.join(', ')})`);
    const nextId = () => 'c' + controlSerial++;

    function fail(e) {
      if (failed) return;
      failed = true;
      problem(String(e && e.message || e));
      error = String(e && e.stack || e);
      timers.clear(); animations.clear();
      for (const p of plays) p.start = null;
    }
    function guard(fn) {
      try { fn && fn(); } catch (e) { fail(e); }
    }
    // A colour as written, as a frame carries it: a palette name, 'none', a computed #rrggbb[aa], or a paint.
    // `target[slot]` is where it goes, for a static figure's colours to follow the theme.
    function colour(v, key, target, slot) {
      if (v == null || v === 'none' || typeof v === 'number' || COLOUR_SET.has(v)) return v;
      if (v instanceof Paint) {
        if (key !== 'fill' && key !== 'stroke') { problem(`${key} takes a colour, not a gradient or hatch`); return 'none'; }
        if (settingUp && target) recolour.push(() => { target[slot] = colours.paint(v); });
        return colours.paint(v);
      }
      const c = colours.lookup(v);
      if (!c) { problem(`${key} "${v}" isn't a colour of the palette${nearestHint(String(v).split('/')[0], COLOURS)} (the palette's names, shades as blue-200, opacity as blue/40)`); return v; }
      if (c.computed && settingUp && target) recolour.push(() => { const again = colours.lookup(v); if (again) target[slot] = again.frame; });
      return c.frame;
    }
    // A style as written (SVG's names, or camelCase), with its kind's defaults:
    // [s, handlers, extras]. handlers: { drag, click, hover, wheel, title }; extras: what the engine acts on itself (markers, the baseline).
    function resolve(kind, style) {
      let shift = null;   // SVG's dx and dy on a text
      const s = Object.assign({}, DEFAULTS[kind]);
      if (style) for (const k0 of Object.keys(style)) {
        let k = kebab(k0), v = style[k0];
        // The familiar spellings of other libraries, taken as the format's keys.
        if (STYLE_ALIASES[k]) k = STYLE_ALIASES[k];
        else if (k === 'color' && kind === 'text') k = 'fill';
        else if (k === 'font' && typeof v === 'string') { const parts = fontShorthand(v); if (parts) { Object.assign(s, parts); continue; } }
        else if ((k === 'dx' || k === 'dy') && kind === 'text') { (shift || (shift = {}))[k] = +px(v) || 0; continue; }
        if (!STYLE_KEYS.has(k)) {
          const way = k === 'color' ? 'a shape has two colours: fill (its inside) and stroke (its outline)' : k === 'dx' || k === 'dy' ? 'dx and dy shift a text; move a shape by its own coordinates, or with f.group({ translate: [x, y] }, …)' : STYLE_INSTEAD[k];
          problem(way ? `"${k0}" isn't a style key here: ${way}` : `"${k0}" isn't a style the format has${nearestHint(k, [...STYLE_KEYS])}`);
          continue;
        }
        if (NUMERIC_KEYS.has(k)) v = px(v);
        else if (k === 'text-anchor' && ANCHORS[v]) v = ANCHORS[v];
        else if (k === 'dominant-baseline' && v === 'top') v = 'hanging';
        s[k] = v;
      }
      const out = {};
      let handlers = null, extras = shift ? { shift } : null;
      for (const k of Object.keys(s)) {
        const v = s[k];
        if (v == null || k === 'head') continue;
        if (k === 'fill' || k === 'stroke') out[k] = colour(v, k, out, k);
        else if (HANDLER_KEYS.has(k)) {
          if (k !== 'title' && typeof v !== 'function') problem(`${k} takes a function`);
          else (handlers || (handlers = {}))[k] = v;
        } else if (ENGINE_KEYS[k]) (extras || (extras = {}))[ENGINE_KEYS[k]] = v;
        else if (k === 'font-family') { if (!FONTS.has(v)) problem(`font-family "${v}" isn't mono, sans or serif`); out.font = v; }
        else if (k === 'shadow') { if (v) out.shadow = true; }
        else out[SHORT[k]] = v;
      }
      return [out, handlers, extras];
    }
    function add(k, kind, geometry, style) {
      const [s, handlers, extras] = resolve(kind, style);
      const shape = Object.assign({ k }, geometry, { s });
      if (extras && (extras.markerStart || extras.markerEnd)) return withMarkers(shape, handlers, extras);
      return named(place(shape, handlers), extras);
    }
    // A keyed shape (`key`, with `transition`): the same shape in the next draw. `part` names a piece drawn for it (an arrow's head).
    function named(shape, extras, part) {
      if (!extras || (extras.key == null && extras.transition == null)) return shape;
      if (extras.key == null) { problem('transition needs a key (key: \'name\'), to know the shape in the next draw'); return shape; }
      const key = part ? extras.key + ':' + part : String(extras.key);
      if (!keyed) { keyed = new Map(); keyNames = new Set(); }
      if (keyNames.has(key)) problem(`key "${key}" is on two shapes of one draw (a key names one shape)`);
      else { keyNames.add(key); keyed.set(shape, { key, transition: extras.transition }); }
      return shape;
    }
    // A handler placed inside views gets the pointer in the innermost view's coordinates.
    function inView(k, fn) {
      if (!views.length || typeof fn !== 'function') return fn;
      const maps = views.slice();
      const at = (x, y) => { if (x == null || y == null) return [x, y]; let p = [x, y]; for (const m of maps) if (m) p = m(p[0], p[1]); return p; };
      const out = k === 'wheel' ? (dy, x, y) => { const p = at(x, y); return fn(dy, p[0], p[1]); } : (x, y) => { const p = at(x, y); return fn(p[0], p[1]); };
      if (typeof fn.grab === 'function') out.grab = inView('grab', fn.grab);
      if (fn.still) out.still = true;
      return out;
    }
    // A shape into the drawing (or the group being drawn). Each handler makes it a hit target:
    // the shape carries the handler's id, the function stays here.
    function place(shape, handlers) {
      if (handlers) {
        // Version 3's `place(shape, drag)`.
        if (typeof handlers === 'function') handlers = { drag: handlers };
        for (const k of ['drag', 'click', 'wheel']) {
          if (handlers[k] == null) continue;
          const id = 'h' + handleSerial++;
          handles.set(id, inView(k, handlers[k]));
          shape[k] = id;
          // A module's `grab` (kit.place only): told where a drag of this shape begins.
          if (k === 'drag' && typeof handlers.grab === 'function') grabs.set(id, inView('grab', handlers.grab));
        }
        // A hover's id is its place among the draw's hovers, so it is the same shape's after a redraw.
        if (handlers.hover != null) { const id = 'v' + hoverSerial++; hovers.set(id, inView('hover', handlers.hover)); shape.hover = id; }
        if (handlers.title != null) shape.title = String(handlers.title);
        if (shape.drag != null) shape.cursor = 'grab';
        else if (shape.click != null) shape.cursor = (shape.s && shape.s.cursor) || 'pointer';
      }
      // A box a kit drew says so (`by`): the layout advice on hand-placed boxes passes it over.
      if (origin && shape.k === 'rect') shape.by = origin;
      stack[stack.length - 1].push(shape);
      return shape;
    }
    // Runs `inside` as the kit `name`: the boxes placed meanwhile are marked as its own.
    let origin = null;
    function by(name, inside) {
      if (origin) return inside();
      origin = name;
      try { return inside(); } finally { origin = null; }
    }
    function spans(content) {
      if (!Array.isArray(content)) return [{ t: String(content) }];
      return content.map(seg => {
        const [t, st] = Array.isArray(seg) ? seg : [seg, null];
        const span = { t: String(t) };
        for (const [k0, v] of Object.entries(st || {})) {
          const k = kebab(k0);
          if (k === 'fill') { if (v != null) span.fill = colour(v, k, span, 'fill'); }
          else if (k === 'font-weight' || k === 'font-style' || k === 'font-size') { if (v != null) span[SHORT[k]] = v; }
          else problem(`"${k0}" isn't a style a text span has (fill, font-weight, font-style, font-size)`);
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
      // A keyed arrow's head is keyed with it, so the two move together.
      add('polygon', 'polygon', { points: [[x2, y2], [bx + px, by + py], [bx - px, by - py]] }, { fill: s.stroke || 'faint', stroke: 'none', ...(s.opacity != null ? { opacity: s.opacity } : {}), ...(s.key != null ? { key: s.key + ':head', transition: s.transition } : {}) });
      return [bx + ux, by + uy];
    }
    const lineStyle = s => { const o = Object.assign({}, s); delete o.bend; delete o.label; delete o.labelStyle; delete o.labelAt; return o; };
    function groupShape(matrix, opacity, clip, inside) {
      const g = { k: 'group', matrix, opacity, clip, children: [] };
      stack[stack.length - 1].push(g);
      stack.push(g.children);
      try { inside(); } finally { stack.pop(); }
      return g;
    }
    const group = inside => groupShape(null, null, null, inside);

    // ----- markers (SVG's marker-start and marker-end), drawn from the shapes every host has
    // A marker at (x, y) on a line arriving along (ux, uy); gives how far the line is drawn short of its end.
    function marker(kind, x, y, ux, uy, s, extras, part) {
      const sw = +s.width || 2, own = { fill: s.stroke, stroke: 'none' };
      if (s.opacity != null) own.opacity = s.opacity;
      if (s.strokeOpacity != null) own.fillOpacity = s.strokeOpacity;
      if (kind === 'arrow') {
        const h = 8 + 3 * sw, bx = x - ux * h, by = y - uy * h, px = -uy * h / 2, py = ux * h / 2;
        named(place({ k: 'polygon', points: [[x, y], [bx + px, by + py], [bx - px, by - py]], s: own }, null), extras, part);
        return h - 1;
      }
      if (kind === 'dot') named(place({ k: 'circle', cx: x, cy: y, r: Math.max(3, 1.75 * sw), s: own }, null), extras, part);
      else if (kind === 'bar') {
        const half = 4 + sw, bar = { stroke: s.stroke, width: sw };
        if (s.opacity != null) bar.opacity = s.opacity;
        named(place({ k: 'line', x1: x - uy * half, y1: y + ux * half, x2: x + uy * half, y2: y - ux * half, s: bar }, null), extras, part);
      } else problem(`a marker "${kind}" isn't ${MARKERS.join(', ')}`);
      return 0;
    }
    function withMarkers(shape, handlers, extras) {
      const { markerStart, markerEnd } = extras, s = shape.s;
      if (shape.k !== 'line' && shape.k !== 'polyline' && shape.k !== 'path') {
        problem('marker-start and marker-end go on a line, a polyline or a path');
        return named(place(shape, handlers), extras);
      }
      // A keyed shape's markers are keyed with it (`key:start`, `key:end`), so they move together.
      const keys = extras.key != null ? extras : null;
      return group(() => {
        if (shape.k === 'line') {
          const u = unit(shape.x2 - shape.x1, shape.y2 - shape.y1);
          if (u && markerEnd) { const cut = marker(markerEnd, shape.x2, shape.y2, u[0], u[1], s, keys, 'end'); shape.x2 -= u[0] * cut; shape.y2 -= u[1] * cut; }
          if (u && markerStart) { const cut = marker(markerStart, shape.x1, shape.y1, -u[0], -u[1], s, keys, 'start'); shape.x1 += u[0] * cut; shape.y1 += u[1] * cut; }
        } else if (shape.k === 'polyline') {
          const p = shape.points, n = p.length;
          if (n >= 2) {
            const e = unit(p[n - 1][0] - p[n - 2][0], p[n - 1][1] - p[n - 2][1]), b = unit(p[0][0] - p[1][0], p[0][1] - p[1][1]);
            if (e && markerEnd) { const cut = marker(markerEnd, p[n - 1][0], p[n - 1][1], e[0], e[1], s, keys, 'end'); p[n - 1] = [p[n - 1][0] - e[0] * cut, p[n - 1][1] - e[1] * cut]; }
            if (b && markerStart) { const cut = marker(markerStart, p[0][0], p[0][1], b[0], b[1], s, keys, 'start'); p[0] = [p[0][0] - b[0] * cut, p[0][1] - b[1] * cut]; }
          }
        } else {
          const segs = pathSegments(shape.d), first = segs.findIndex(g => g.c !== 'M'), last = segs.length - 1;
          let changed = false;
          if (first >= 0) {
            const tail = segs[last], e = endDirection(tail);
            if (e && markerEnd) {
              const cut = marker(markerEnd, tail.x, tail.y, e[0], e[1], s, keys, 'end');
              // A straight or curved end is drawn short of an arrowhead's point; an arc or a closing line keeps its end.
              if (cut && tail.c !== 'A' && tail.c !== 'Z') { tail.x -= e[0] * cut; tail.y -= e[1] * cut; changed = true; }
            }
            const lead = segs[first], b = startDirection(lead);
            if (b && markerStart) {
              const cut = marker(markerStart, lead.px, lead.py, -b[0], -b[1], s, keys, 'start');
              const move = segs[first - 1];
              if (cut && lead.c !== 'A' && lead.c !== 'Z' && move && move.c === 'M') { move.x += b[0] * cut; move.y += b[1] * cut; changed = true; }
            }
          }
          if (changed) shape.d = pathData(segs);
        }
        named(place(shape, handlers), extras);
      });
    }
    // SVG's dominant-baseline: where `y` is on the text. The frame's y is always the baseline.
    function baselineY(y, baseline, size) {
      if (baseline === 'middle' || baseline === 'central') return y + 0.32 * size;
      if (baseline === 'hanging' || baseline === 'text-before-edge') return y + 0.8 * size;
      if (baseline !== 'alphabetic' && baseline !== 'auto') problem(`dominant-baseline "${baseline}" isn't middle, hanging or alphabetic`);
      return y;
    }
    // A group's transform as one matrix: `matrix`, then translate, scale, rotate and skewX, as SVG applies a list.
    function groupMatrix(s) {
      let m = IDENTITY;
      const pair = v => Array.isArray(v) ? [+v[0], +(v[1] ?? v[0])] : [+v, +v];
      if (s.matrix) {
        if (!Array.isArray(s.matrix) || s.matrix.length !== 6 || !s.matrix.every(v => typeof v === 'number' && v === v)) problem('a group\'s matrix is six numbers [a, b, c, d, e, f], as SVG\'s matrix()');
        else m = s.matrix.slice();
      }
      if (s.translate) { const [x, y] = Array.isArray(s.translate) ? [+s.translate[0], +(s.translate[1] ?? 0)] : [+s.translate, 0]; m = multiply(m, [1, 0, 0, 1, x, y]); }
      if (s.scale != null && s.scale !== 1) { const [kx, ky] = pair(s.scale); m = multiply(m, [kx, 0, 0, ky, 0, 0]); }
      if (s.rotate) {
        const [deg, cx, cy] = Array.isArray(s.rotate) ? s.rotate : [s.rotate, 0, 0], a = deg * Math.PI / 180, cos = Math.cos(a), sin = Math.sin(a);
        if (cx || cy) m = multiply(m, [1, 0, 0, 1, +cx, +cy]);
        m = multiply(m, [cos, sin, -sin, cos, 0, 0]);
        if (cx || cy) m = multiply(m, [1, 0, 0, 1, -cx, -cy]);
      }
      if (s.skewX) m = multiply(m, [1, 0, Math.tan(s.skewX * Math.PI / 180), 1, 0, 0]);
      if (s.skewY) m = multiply(m, [1, Math.tan(s.skewY * Math.PI / 180), 0, 1, 0, 0]);
      return isIdentity(m) ? null : m.map(v => +v.toFixed(6));
    }
    const GROUP_KEYS = ['translate', 'scale', 'rotate', 'skewX', 'skewY', 'matrix', 'opacity', 'clip', 'key', 'transition'];
    const INHERITED = 'a group passes no style down to its shapes (SVG\'s <g> does): give each shape its own';
    const GROUP_INSTEAD = {
      x: 'a group is moved with translate: [x, y]', y: 'a group is moved with translate: [x, y]', rotation: 'rotate: deg, or [deg, cx, cy] about a point', angle: 'rotate: deg, or [deg, cx, cy] about a point',
      fill: INHERITED, stroke: INHERITED, 'stroke-width': INHERITED, strokeWidth: INHERITED, 'font-size': INHERITED, fontSize: INHERITED, style: INHERITED, class: INHERITED, className: INHERITED,
      transform: 'a transform is its keys (translate: [x, y], rotate: deg, scale: k), or SVG\'s own string: transform: \'translate(10 20) rotate(30)\'',
      'clip-path': 'clip: { rect: [x, y, w, h, rx] }, { circle: [cx, cy, r] } or { path: d }', clipPath: 'clip: { rect: [x, y, w, h, rx] }, { circle: [cx, cy, r] } or { path: d }', id: 'key: \'name\' names a group across draws',
    };
    // SVG's clip-path, as one shape: { rect: [x, y, w, h, rx] }, { circle: [cx, cy, r] } or { path: d }.
    function clipOf(clip) {
      if (clip == null) return null;
      const numbers = (v, min, max) => Array.isArray(v) && v.length >= min && v.length <= max && v.every(n => typeof n === 'number' && n === n);
      if (numbers(clip.rect, 4, 5)) return { rect: clip.rect.slice() };
      if (numbers(clip.circle, 3, 3)) return { circle: clip.circle.slice() };
      if (typeof clip.path === 'string') return { path: clip.path };
      problem('a group\'s clip is { rect: [x, y, w, h, rx] }, { circle: [cx, cy, r] } or { path: d }');
      return null;
    }
    // Where a label's box sits on its point: 'top left', 'center', 'bottom', … or [ax, ay] from 0 to 1.
    function anchorOf(anchor) {
      if (Array.isArray(anchor)) return [clamp01(+anchor[0]), clamp01(+anchor[1])];
      let ax = 0.5, ay = 0.5;
      const words = String(anchor == null ? 'top left' : anchor).toLowerCase().split(/[\s-]+/).filter(Boolean);
      for (const w of words) {
        if (w === 'left' || w === 'start') ax = 0; else if (w === 'right' || w === 'end') ax = 1;
        else if (w === 'top') ay = 0; else if (w === 'bottom') ay = 1;
        else if (w !== 'center' && w !== 'middle') problem(`a label's anchor "${anchor}" isn't made of top, bottom, left, right and center`);
      }
      return [ax, ay];
    }
    const PLACES = { above: [0.5, 1, 0, -1], below: [0.5, 0, 0, 1], left: [1, 0.5, -1, 0], right: [0, 0.5, 1, 0], center: [0.5, 0.5, 0, 0] };
    const LABEL_KEYS = ['width', 'anchor', 'place', 'gap', 'font-size', 'fill', 'drag', 'click', 'hover', 'wheel', 'title', 'key', 'transition'];
    const IN_HTML = 'a label is styled in its HTML: <b>, <i>, <code>, a colour class as <b class="blue">, $math$';
    const LABEL_INSTEAD = { 'font-weight': IN_HTML, 'font-style': IN_HTML, 'font-family': IN_HTML, class: IN_HTML, 'class-name': IN_HTML, style: IN_HTML, transform: GROUP_WAY, height: 'a label is as tall as its text, wrapped to width' };
    // A picture's pixels as a frame carries them: { width, height, rgba: base64 }.
    function pixelsOf(source) {
      const flat = source.rgba || (source.data && !Array.isArray(source.data[0]) && source.width ? source.data : null);
      if (flat) {
        const width = source.width | 0, height = source.height | 0;
        if (!(width > 0) || !(height > 0) || flat.length !== width * height * 4) throw new Error('f.image\'s { rgba, width, height } needs width × height × 4 bytes, as a canvas ImageData has');
        return { width, height, rgba: base64(flat) };
      }
      const rows = source.data, height = rows.length, width = Math.max(0, ...rows.map(r => r.length));
      if (!(width > 0) || !(height > 0)) throw new Error('f.image\'s data is a grid of numbers: [[v, …], …]');
      let scale = source.scale;
      if (typeof scale !== 'function') {
        let lo = Infinity, hi = -Infinity;
        for (const row of rows) for (const v of row) if (typeof v === 'number' && isFinite(v)) { if (v < lo) lo = v; if (v > hi) hi = v; }
        scale = colours.scale(scale || 'Viridis', source.domain || [lo === Infinity ? 0 : lo, hi === -Infinity ? 1 : hi]);
      }
      const bytes = new Uint8Array(width * height * 4), seen = new Map();
      for (let y = 0; y < height; y++) {
        const row = rows[y];
        for (let x = 0; x < width; x++) {
          const v = row[x];
          let c;
          if (scale.rgba) c = v == null ? null : scale.rgba(v);
          else {
            // The page's own function: any colour of the format.
            const name = scale(v);
            c = seen.get(name);
            if (c === undefined) { const e = colours.lookup(name); if (!e) problem(`f.image's scale gave "${name}", which isn't a colour of the palette`); c = e ? e.rgba : null; seen.set(name, c); }
          }
          if (!c) continue;
          const i = (y * width + x) * 4;
          bytes[i] = byte(c[0]); bytes[i + 1] = byte(c[1]); bytes[i + 2] = byte(c[2]); bytes[i + 3] = byte(c[3]);
        }
      }
      return { width, height, rgba: base64(bytes) };
    }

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
        const [st, handlers, extras] = resolve('text', s);
        if (extras && extras.shift) { x += extras.shift.dx || 0; y += extras.shift.dy || 0; }
        if (extras && extras.baseline) y = baselineY(y, extras.baseline, +st.size || 14);
        return named(place({ k: 'text', x, y, spans: spans(content), s: st }, handlers), extras);
      },
      // Plain text wrapped to a width, its first line's baseline at y; gives back its height.
      textbox(x, y, width, content, s) {
        const [st] = resolve('text', s), size = +st.size || 14, lh = Math.round(size * 1.4);
        const fits = t => measure(t, s).width <= width;
        const lines = [];
        for (const para of String(content).split('\n')) {
          let line = '';
          for (const word of para.split(/\s+/).filter(Boolean)) {
            if (line && !fits(line + ' ' + word)) { lines.push(line); line = word; } else line = line ? line + ' ' + word : word;
          }
          lines.push(line);
        }
        const anchor = st.anchor || 'start', tx = anchor === 'middle' ? x + width / 2 : anchor === 'end' ? x + width : x;
        // A keyed textbox's lines are keyed by their place (`key:0`, `key:1`, …).
        const own = i => s && s.key != null ? Object.assign({}, s, { key: s.key + ':' + i }) : s;
        group(() => lines.forEach((line, i) => { if (line) f.text(tx, y + i * lh, line, own(i)); }));
        return lines.length * lh;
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
        const st = { size: s['font-size'] || s.fontSize || 16, fill: null, anchor: s['text-anchor'] || s.textAnchor || 'start' };
        st.fill = colour(s.fill || 'ink', 'fill', st, 'fill');
        return named(place({ k: 'math', x, y, tex: String(tex), s: st }, null), s);
      },
      // SVG's <g>: what's drawn inside is transformed, faded and clipped together.
      group(s, inside) {
        if (typeof s === 'function') { inside = s; s = null; }
        s = s || {};
        // SVG's transform attribute, as written there: 'translate(10 20) rotate(30)'.
        if (typeof s.transform === 'string') {
          const m = transformList(s.transform);
          if (!m) problem(`a group's transform "${s.transform}" isn't SVG's translate(), scale(), rotate(), skewX(), skewY() or matrix()`);
          s = Object.assign({}, s, m ? { matrix: s.matrix ? multiply(s.matrix, m) : m } : null);
          delete s.transform;
        }
        for (const k of Object.keys(s)) if (!GROUP_KEYS.includes(k)) problem(GROUP_INSTEAD[k] ? `"${k}" isn't something a group takes: ${GROUP_INSTEAD[k]}` : `"${k}" isn't something a group takes${nearestHint(k, GROUP_KEYS)} (it takes ${GROUP_KEYS.join(', ')})`);
        return named(groupShape(groupMatrix(s), s.opacity == null ? null : s.opacity, clipOf(s.clip), inside), s);
      },
      // SVG's <image>: a vault picture by its path, or pixels ({ data, scale } through a colour scale, { rgba, width, height } as a canvas ImageData).
      image(x, y, w, h, source, s) {
        const [st, handlers, extras] = resolve('image', s);
        const shape = { k: 'image', x, y, w, h, src: null, pixels: null, smooth: true, s: st };
        const grid = source && typeof source === 'object' && Array.isArray(source.data) && Array.isArray(source.data[0]);
        if (typeof source === 'string') shape.src = source;
        else if (source && typeof source === 'object' && (source.rgba || source.data)) {
          shape.pixels = pixelsOf(source);
          if (settingUp && grid) recolour.push(() => { shape.pixels = pixelsOf(source); });
        } else throw new Error('f.image takes a vault picture\'s path, { data: [[v, …], …], scale } or { rgba, width, height }');
        const rendering = extras && extras.rendering;
        if (rendering != null && !['pixelated', 'crisp-edges', 'auto', 'smooth'].includes(rendering)) problem(`image-rendering "${rendering}" isn't pixelated or auto`);
        shape.smooth = rendering == null ? !grid : rendering === 'auto' || rendering === 'smooth';
        return named(place(shape, handlers), extras);
      },
      // SVG's <foreignObject>, in its commonest use: a rich label in the format's inline HTML. Gives back its box.
      label(x, y, html, o) {
        o = o || {};
        const own = {};
        for (const k0 of Object.keys(o)) {
          let k = kebab(k0);
          if (k === 'color') k = 'fill'; else if (k === 'max-width') k = 'width';
          if (LABEL_KEYS.includes(k)) own[k] = k === 'font-size' || k === 'width' ? px(o[k0]) : o[k0];
          // SVG's dx and dy shift it; text-anchor is its anchor's side.
          else if (k === 'dx') x += +px(o[k0]) || 0; else if (k === 'dy') y += +px(o[k0]) || 0;
          else if (k === 'text-anchor' || k === 'text-align') { if (own.anchor == null && o.anchor == null) own.anchor = { middle: 'top', center: 'top', end: 'top right', right: 'top right' }[o[k0]] || 'top left'; }
          else problem(LABEL_INSTEAD[k] ? `"${k0}" isn't something a label takes: ${LABEL_INSTEAD[k]}` : `"${k0}" isn't something a label takes${nearestHint(k, LABEL_KEYS)} (it takes ${LABEL_KEYS.join(', ')})`);
        }
        let [ax, ay] = anchorOf(own.anchor);
        if (own.place != null) {
          const p = PLACES[own.place];
          if (!p) problem(`a label's place "${own.place}" isn't ${Object.keys(PLACES).join(', ')}`);
          else { const gap = own.gap ?? 6; ax = p[0]; ay = p[1]; x += p[2] * gap; y += p[3] * gap; }
        }
        const size = +own['font-size'] || 14, width = own.width == null ? null : +own.width;
        const shape = { k: 'label', x, y, width, anchor: [ax, ay], html: String(html), size, fill: null };
        shape.fill = colour(own.fill || 'ink', 'fill', shape, 'fill');
        let handlers = null;
        for (const k of HANDLER_KEYS) if (own[k] != null) (handlers || (handlers = {}))[k] = own[k];
        named(place(shape, handlers), own);
        const m = (host.measureHtml ? host.measureHtml(shape.html, width, size) : null) || measure(shape.html.replace(/<[^>]*>/g, ''), { 'font-size': size, 'font-family': 'sans' });
        const bw = +m.width || 0, bh = +m.height || 0;
        return { x: x - ax * bw, y: y - ay * bh, width: bw, height: bh };
      },
      measure,
      // ----- colour: scales and paints (the palette's names need no call)
      scale: (spec, domain) => colours.scale(spec, domain),
      linearGradient: o => paint('linear', o),
      radialGradient: o => paint('radial', o),
      hatch: o => paint('hatch', o),
      // ----- components drawn in the picture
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
          f.rect(x, y, w, h, { rx: gap > 0 ? 6 : 0, fill: item.fill || 'raised', stroke: on ? 'ink' : item.stroke || 'edge', 'stroke-width': on ? 2.5 : 1.3 });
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
        let shown = { label: base, playing: false, done: false, time: 0 };
        c.click = () => {
          if (p.start == null) { if (now() >= duration) p.held = 0; p.start = host.now(); p.step(); redraw(); }
          else { p.held = now(); p.start = null; }
          redraw();
        };
        // `scrub: true`: a track beside the button; dragging it pauses and goes to that second.
        if (o.scrub) c.input = v => { p.held = Math.max(0, Math.min(duration, +v || 0)); p.start = null; redraw(); };
        c.snap = () => Object.assign({ id: c.id, k: 'play', label: shown.label, playing: shown.playing, done: shown.done, duration }, o.scrub ? { scrub: { time: shown.time, duration } } : null);
        marks.push(() => {
          const done = now() >= duration && !loop;
          shown = { label: p.start != null ? '❚❚ Pause' : done ? '↺ Replay' : base, playing: p.start != null, done, time: Math.min(duration, now()) };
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
        for (const [c, text] of items) { const item = [c, text === null ? '' : String(text)]; item[0] = colour(c, 'legend', item, 0); shown.push(item); }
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
    };
    // Internal: modules draw through these.
    f._head = head; f._group = group; f._lineStyle = lineStyle;
    for (const name of ['callout', 'chips']) { const fn = f[name]; f[name] = (...args) => by(name, () => fn(...args)); }

    // A gradient or hatch, checked as it's made.
    function paint(kind, o) {
      o = Object.assign({}, o);
      for (const k of Object.keys(o)) if (!PAINT_KEYS[kind].includes(k)) problem(`"${k}" isn't something a ${kind === 'hatch' ? 'hatch' : kind + ' gradient'} takes${nearestHint(k, PAINT_KEYS[kind])} (it takes ${PAINT_KEYS[kind].join(', ')})`);
      if (kind === 'hatch') { if (o.stroke != null && !colours.lookup(o.stroke)) problem(`a hatch's stroke "${o.stroke}" isn't a colour of the palette${nearestHint(o.stroke, COLOURS)}`); }
      else {
        if (!Array.isArray(o.stops) || o.stops.length < 2 || !o.stops.every(Array.isArray)) throw new Error(`f.${kind}Gradient needs stops: [[0, 'blue'], [1, 'violet/0']]`);
        o.stops = o.stops.map(s => [s[0], s[1]]);
        for (const [, c] of o.stops) if (!colours.lookup(c)) problem(`a gradient's stop "${c}" isn't a colour of the palette${nearestHint(String(c).split('/')[0], COLOURS)}`);
        const units = o.units || o.gradientUnits;
        if (units != null && !['objectBoundingBox', 'userSpaceOnUse', 'box', 'user'].includes(units)) problem(`a gradient's units "${units}" isn't objectBoundingBox or userSpaceOnUse`);
      }
      return new Paint(kind, o);
    }

    // What a module gets beside f (ExplainerCore.extend).
    const kit = {
      place: (shape, handlers) => place(shape, handlers || null),
      // by(name, fn): runs fn as the kit `name`; the boxes it places carry `by: name` (advice on hand-placed boxes passes them over).
      by,
      problem,
      // [r, g, b, a] from 0 to 1, from any colour the format takes; null for 'none'.
      rgb(c) {
        const e = colours.lookup(c);
        if (!e) { problem(`"${c}" isn't a colour of the palette${nearestHint(String(c).split('/')[0], COLOURS)}`); return [0, 0, 0, 1]; }
        return e.rgba ? e.rgba.slice() : null;
      },
      // As a frame carries it: a palette name, 'none' or '#rrggbb[aa]'.
      hex: c => colour(c, 'colour'),
      resolve,
      measure,
      // Draw again on the next tick, once however often it's asked. A figure that drew only in setup keeps its
      // shapes: a module may change one it placed, in place, and the next frame carries the change; this asks for that frame.
      redraw() { dirty = true; },
      // Whether the figure has a draw function: then it draws again after every event and animation frame.
      draws: () => !!draw,
      // fn() when the theme's palette has changed in a figure that drew only in setup (one with a draw function
      // draws again instead): the module puts the colours of what it placed right, in place, and the frame is given again.
      recolour(fn) { if (typeof fn === 'function' && !repaints.includes(fn)) repaints.push(fn); },
      // fn(nowMs) every display frame, until it returns false or the function given back is called ('wait': not this frame). The figure draws
      // after each, unless `{ draw: false }`: then its frame is given again without drawing (what kit.present shows has changed).
      animate(fn, o) {
        const a = { fn, draw: !(o && o.draw === false) };
        animations.add(a);
        return () => { animations.delete(a); };
      },
      // fn(shapes, keyed) after every draw: the display list just drawn, and its keyed shapes (a Map shape -> { key, transition }, or null).
      afterDraw(fn) { drawHooks.push(fn); },
      // fn(shapes) -> shapes: what a frame shows in place of the display list as drawn (a transition between two draws).
      present(fn) { presenters.push(fn); },
      // Names a shape a module placed, as the style keys `key` and `transition` do.
      key: (shape, key, transition) => named(shape, { key, transition }),
      // A control of a module's own, in the frame's controls in the order made: `spec.snap()` is what a frame shows of it (its id added),
      // `spec.click(which)` and `spec.input(value)` what its events do (the figure draws after either, unless it returns false).
      control(spec) {
        const c = control({ id: nextId(), k: spec.k });
        c.snap = () => Object.assign({ id: c.id, k: spec.k }, spec.snap());
        if (spec.click) c.click = which => { let r; guard(() => { r = spec.click(which); }); if (r === false) return false; redraw(); };
        if (spec.input) c.input = v => { guard(() => spec.input(v)); redraw(); };
        return c.id;
      },
      // fn() after every draw, before its frame is made: a control marks what it shows.
      mark(fn) { marks.push(fn); },
      // [r, g, b, a] (0–1) as a colour a style takes back ('#rrggbb[aa]'): a tween's colour on its way.
      colour: rgba => colours.issue(rgba),
      // Draws `inside` as within a viewport: f.width and f.height are `width` and `height` meanwhile, and a handler placed
      // gets the pointer through `map(x, y) -> [x, y]` (the parent's coordinates to the viewport's).
      within(o, inside) {
        const w0 = W, h0 = H;
        W = +o.width; H = +o.height; views.push(typeof o.map === 'function' ? o.map : null);
        try { return inside(); } finally { views.pop(); W = w0; H = h0; }
      },
      // Data kept for the host to fetch by id (engine.buffer(index, id)): 3D geometry stays out of frames.
      buffer(data) { const id = 'g' + bufferSerial++; buffers.set(id, data); return id; },
      release(id) { buffers.delete(id); },
      host,
      // The figure's options; inside a view (kit.within), with the view's width and height.
      get options() { return views.length ? Object.assign({}, options, { width: W, height: H }) : options; },
    };
    for (const m of modules) {
      const had = m.topic ? new Set(Object.keys(f)) : null;
      try { m.install(f, kit); } catch (e) { fail(e); }
      if (had) for (const k of Object.keys(f)) if (!had.has(k) && !TOPICS[k]) TOPICS[k] = m.topic;
    }
    // What a page's program holds: f, where a method the format doesn't have says so and names the nearest.
    const api = new Proxy(f, {
      get(target, name) {
        if (name in target || typeof name !== 'string' || name[0] === '_' || name === 'then' || name === 'toJSON') return target[name];
        throw new Error(missingMethod(target, name));
      },
      set(target, name, value) {
        if (typeof name === 'string' && CANVAS_STATE[name] && !(name in target)) throw new Error(missingMethod(target, name));
        target[name] = value;
        return true;
      },
    });

    // Draw again (a static figure keeps what it drew), then mark what the controls and parts show.
    function redraw() {
      dirty = false;
      if (failed) return;
      if (draw) {
        root = []; stack = [root]; handles = new Map(); grabs = new Map(); hovers = new Map(); hoverSerial = 0;
        keyed = null; keyNames = null;
        try { draw(api); } catch (e) { fail(e); return; }
        // Asked for while drawing: this is that draw.
        dirty = false;
        if (drawHooks.length) try { for (const h of drawHooks) h(root, keyed); } catch (e) { fail(e); return; }
      }
      try { marks.forEach(m => m()); } catch (e) { fail(e); }
    }
    // The theme's palette, read once per call into the engine. Whether a static figure's colours were put right.
    function repalette() {
      colours.refresh();
      if (paletteAt === colours.generation) return false;
      paletteAt = colours.generation;
      if (draw || !(recolour.length || repaints.length)) return false;
      try { recolour.forEach(r => r()); repaints.forEach(r => r()); } catch (e) { fail(e); }
      recoloured = true;
      return true;
    }
    function frame() {
      const out = {
        width: W, height: H, controlsAbove: options.controls === 'above', drawing: root.length > 0 || !!options.width,
        shapes: presenters.length && !failed ? presenters.reduce((shapes, p) => p(shapes), root.slice()) : root.slice(), controls: controls.map(c => c.snap()), before: before.map(p => p.snap()), after: after.map(p => p.snap()),
        readout: readoutHtml == null ? null : String(readoutHtml), problems, error,
      };
      problems = [];
      recoloured = false;
      return out;
    }
    const findControl = id => controls.find(c => c.id === id);

    return {
      mount() {
        if (mounted) throw new Error('a figure mounts once');
        mounted = true;
        colours.refresh();
        paletteAt = colours.generation;
        settingUp = true;
        try {
          const result = failed ? null : setup(api);
          if (typeof result === 'function') draw = result;
        } catch (e) { fail(e); }
        settingUp = false;
        if (draw) recolour = [];
        if (failed) return frame();
        redraw();
        return frame();
      },
      event(ev) {
        if (failed || !mounted) return null;
        repalette();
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
          // The pointer went down on a handle: its drag function is kept for the whole drag, and a module's
          // `grab` is told where it began (so its first move is measured from there).
          const fn = handles.get(ev.handle);
          dragging = fn ? { handle: ev.handle, fn } : null;
          const grab = fn ? grabs.get(ev.handle) || fn.grab : null;
          if (typeof grab === 'function') guard(() => grab(ev.x == null ? null : +ev.x, ev.y == null ? null : +ev.y));
          return null;
        } else if (k === 'drag') {
          const fn = dragging && dragging.handle === ev.handle ? dragging.fn : handles.get(ev.handle);
          if (!fn) return null;
          guard(() => fn(ev.x, ev.y));
          redraw();
        } else if (k === 'press') {
          // A press and release on a shape with `click`.
          const fn = handles.get(ev.handle);
          if (!fn) return null;
          guard(() => fn(ev.x, ev.y));
          redraw();
        } else if (k === 'wheel') {
          const fn = handles.get(ev.handle);
          if (!fn) return null;
          guard(() => fn(+ev.dy || 0, ev.x, ev.y));
          redraw();
        } else if (k === 'hover') {
          // The pointer over a shape with `hover` (its place given), or off it (handle: null): the shape it left is told (null, null).
          const id = ev.handle == null ? null : String(ev.handle), fn = id == null ? null : hovers.get(id);
          // A module's handler marked `still` changed the shapes it placed in place (a chart's tooltip): the frame
          // is given again as it stands, without the figure's draw function running for a pointer's move.
          let ran = false, still = true;
          // The shape left is told by its handler of the newest draw (a hover's id is the same shape's after a redraw).
          if (hovering && hovering.id !== id) { const left = hovers.get(hovering.id) || hovering.fn; hovering = null; guard(() => left(null, null)); ran = true; still = still && !!left.still; }
          if (fn) { hovering = { id, fn }; guard(() => fn(ev.x, ev.y)); ran = true; still = still && !!fn.still; }
          if (!ran) return null;
          if (!still || failed) redraw();
        } else if (k === 'checked' || k === 'redraw') {
          if (!draw) return recoloured ? frame() : null;
          redraw();
        } else return null;
        return frame();
      },
      tick() {
        if (failed || !mounted) return null;
        repalette();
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
        let animated = playing.length > 0;
        if (animated && !failed) playing.forEach(p => p.step());
        let shown = false;
        for (const a of [...animations]) {
          if (failed || !animations.has(a)) continue;
          let more;
          guard(() => { more = a.fn(now); });
          if (more === false) animations.delete(a);
          // 'wait': kept, with nothing to show this frame (the figure has just drawn for another reason).
          else if (more === 'wait' && !failed) continue;
          // One that threw has stopped the figure: its frame says so.
          if (a.draw && !failed) animated = true; else shown = true;
        }
        if ((animated || dirty) && !failed) {
          redraw();
          changed = true;
        }
        return changed || shown || recoloured ? frame() : null;
      },
      // `dirty` (kit.redraw asked for a frame outside an event) counts as animating: the host's next tick gives the frame.
      pending: () => !failed && (dirty || timers.size > 0 || animations.size > 0 || plays.some(p => p.start != null)),
      animating: () => !failed && (dirty || animations.size > 0 || plays.some(p => p.start != null)),
      due() {
        if (failed || !timers.size) return null;
        let d = Infinity;
        for (const t of timers.values()) d = Math.min(d, t.due);
        return d;
      },
      buffer: id => (buffers.has(id) ? buffers.get(id) : null),
    };
  }

  // `path`: SVG path data to absolute segments and back, for modules (motion.js tweens a path between two draws).
  global.ExplainerCore = { create, extend, COLOURS: COLOURS.slice(), HUES: HUES.slice(), SHADES: SHADES.slice(), SCALES: SCALE_NAMES.slice(), nearest, path: { parse: pathSegments, format: pathData }, version: 4 };
})(typeof globalThis !== 'undefined' ? globalThis : this);

// ===== motion.js =====
/* Notolibra explainer figure engine: motion (a module of core.js).
 *
 * Tweens and timelines after GSAP (gsap.to, gsap.from, gsap.fromTo, gsap.set,
 * gsap.timeline, its position parameter and its eases' names), easing by
 * CSS's names too, and shapes that move between draws (React's keys with
 * CSS's `transition`). Time comes only from host.now(), through kit.animate:
 * a figure with nothing running isn't ticked.
 * docs/learn-explainer-format.md, Motion; docs/learn-visuals.md, Motion.
 */
(function (global) {
  'use strict';
  const Core = global.ExplainerCore;

  // ---------- easing: GSAP's names and CSS's ----------
  const power = n => ({ in: t => Math.pow(t, n), out: t => 1 - Math.pow(1 - t, n), inOut: t => t < 0.5 ? Math.pow(2 * t, n) / 2 : 1 - Math.pow(2 * (1 - t), n) / 2 });
  const fromIn = ein => ({ in: ein, out: t => 1 - ein(1 - t), inOut: t => t < 0.5 ? ein(2 * t) / 2 : 1 - ein(2 * (1 - t)) / 2 });
  const fromOut = out => ({ in: t => 1 - out(1 - t), out, inOut: t => t < 0.5 ? (1 - out(1 - 2 * t)) / 2 : 0.5 + out(2 * t - 1) / 2 });
  const linear = t => t;
  function bounceOut(t) {
    const n = 7.5625, d = 2.75;
    if (t < 1 / d) return n * t * t;
    if (t < 2 / d) { t -= 1.5 / d; return n * t * t + 0.75; }
    if (t < 2.5 / d) { t -= 2.25 / d; return n * t * t + 0.9375; }
    t -= 2.625 / d;
    return n * t * t + 0.984375;
  }
  // Each family gives { in, out, inOut } for its parameters (GSAP's `back.out(1.7)`, `elastic.out(1, 0.3)`).
  const FAMILIES = {
    none: () => ({ in: linear, out: linear, inOut: linear }),
    power1: () => power(2), power2: () => power(3), power3: () => power(4), power4: () => power(5),
    sine: () => ({ in: t => 1 - Math.cos(t * Math.PI / 2), out: t => Math.sin(t * Math.PI / 2), inOut: t => -(Math.cos(Math.PI * t) - 1) / 2 }),
    expo: () => fromIn(t => t ? Math.pow(2, 10 * (t - 1)) : 0),
    circ: () => fromIn(t => 1 - Math.sqrt(1 - t * t)),
    back: (overshoot = 1.70158) => fromOut(t => { if (!t) return 0; t -= 1; return t * t * ((overshoot + 1) * t + overshoot) + 1; }),
    bounce: () => fromOut(bounceOut),
    elastic(amplitude = 1, period, type) {
      const p1 = amplitude >= 1 ? amplitude : 1, p2 = (period || (type === 'inOut' ? 0.45 : 0.3)) / (amplitude < 1 ? amplitude : 1);
      const p3 = p2 / (2 * Math.PI) * (Math.asin(1 / p1) || 0);
      return fromOut(t => t === 1 ? 1 : t === 0 ? 0 : p1 * Math.pow(2, -10 * t) * Math.sin((t - p3) * (2 * Math.PI / p2)) + 1);
    },
  };
  // Names GSAP also answers to.
  const ALIASES = { linear: 'none', power0: 'none', quad: 'power1', cubic: 'power2', quart: 'power3', quint: 'power4', strong: 'power4' };
  const TYPES = { in: 'in', out: 'out', inout: 'inOut', easein: 'in', easeout: 'out', easeinout: 'inOut', easenone: 'out' };
  // CSS's cubic-bezier(x1, y1, x2, y2): y at x, by Newton's method then bisection.
  function bezier(x1, y1, x2, y2) {
    const cx = 3 * x1, bx = 3 * (x2 - x1) - cx, ax = 1 - cx - bx, cy = 3 * y1, by = 3 * (y2 - y1) - cy, ay = 1 - cy - by;
    const X = t => ((ax * t + bx) * t + cx) * t, Y = t => ((ay * t + by) * t + cy) * t, dX = t => (3 * ax * t + 2 * bx) * t + cx;
    return x => {
      if (x <= 0) return 0;
      if (x >= 1) return 1;
      let t = x;
      for (let i = 0; i < 8; i++) {
        const e = X(t) - x;
        if (Math.abs(e) < 1e-7) return Y(t);
        const d = dX(t);
        if (Math.abs(d) < 1e-6) break;
        t -= e / d;
      }
      let lo = 0, hi = 1;
      t = x;
      for (let i = 0; i < 40; i++) {
        const e = X(t) - x;
        if (Math.abs(e) < 1e-7) break;
        if (e > 0) hi = t; else lo = t;
        t = (lo + hi) / 2;
      }
      return Y(t);
    };
  }
  const CSS = { linear: [0, 0, 1, 1], ease: [0.25, 0.1, 0.25, 1], 'ease-in': [0.42, 0, 1, 1], 'ease-out': [0, 0, 0.58, 1], 'ease-in-out': [0.42, 0, 0.58, 1] };
  const EASE_NAMES = [...Object.keys(FAMILIES).filter(n => n !== 'none').flatMap(n => [n, n + '.in', n + '.out', n + '.inOut']), 'none', ...Object.keys(CSS), 'cubic-bezier(0.4, 0, 0.2, 1)', 'steps(4)'];
  const EASES_SAID = 'GSAP\'s none, power1 to power4, sine, expo, circ, back, elastic, bounce, each .in, .out or .inOut; CSS\'s linear, ease, ease-in, ease-out, ease-in-out, cubic-bezier(a, b, c, d), steps(n)';
  const easeCache = new Map();
  /** The easing function for a name of GSAP's or CSS's (a function is itself). */
  function ease(name) {
    if (typeof name === 'function') return name;
    const key = String(name).trim();
    const kept = easeCache.get(key);
    if (kept) return kept;
    const numbers = text => text.split(',').map(v => parseFloat(v)).filter(v => v === v);
    let fn = null, m;
    if (CSS[key]) fn = key === 'linear' ? linear : bezier(...CSS[key]);
    else if ((m = /^cubic-bezier\(([^)]*)\)$/i.exec(key))) { const n = numbers(m[1]); if (n.length === 4) fn = bezier(n[0], n[1], n[2], n[3]); }
    else if ((m = /^steps\(\s*(\d+)\s*(?:,\s*([a-z-]+)\s*)?\)$/i.exec(key))) {
      const n = Math.max(1, +m[1]), start = /start/.test(m[2] || '');
      fn = t => t >= 1 ? 1 : t <= 0 ? (start ? 1 / n : 0) : Math.min(1, (Math.floor(t * n) + (start ? 1 : 0)) / n);
    } else if ((m = /^([a-z]+\d?)(?:\.([a-z]+))?(?:\(([^)]*)\))?$/i.exec(key))) {
      const family = ALIASES[m[1].toLowerCase()] || m[1].toLowerCase(), type = m[2] == null ? 'out' : TYPES[m[2].toLowerCase()];
      const args = m[3] ? numbers(m[3]) : [];
      if (FAMILIES[family] && type) fn = (family === 'elastic' ? FAMILIES.elastic(args[0], args[1], type) : FAMILIES[family](...args))[type];
    }
    if (!fn) {
      const near = Core.nearest(key, EASE_NAMES);
      throw new Error(`"${key}" isn't an ease the format has${near.length ? `; nearest: ${near.join(', ')}` : ''} (${EASES_SAID})`);
    }
    easeCache.set(key, fn);
    return fn;
  }

  // ---------- colours on their way ----------
  const HUE = new Set(Core.HUES);
  function looksColour(v) {
    if (typeof v !== 'string') return false;
    if (v === 'none' || /^#[0-9a-f]{6}([0-9a-f]{2})?$/i.test(v)) return true;
    const name = v.split('/')[0];
    if (Core.COLOURS.includes(name)) return true;
    const m = /^([a-z]+)-(\d+)$/.exec(name);
    return !!m && HUE.has(m[1]);
  }
  const mix = (a, b, t) => a + (b - a) * t;
  // Two colours as [r, g, b, a] part of the way between them, as CSS does it (premultiplied by alpha).
  function mixRgba(a, b, t) {
    const alpha = mix(a[3], b[3], t);
    if (alpha <= 1e-6) return [b[0], b[1], b[2], 0];
    return [mix(a[0] * a[3], b[0] * b[3], t) / alpha, mix(a[1] * a[3], b[1] * b[3], t) / alpha, mix(a[2] * a[3], b[2] * b[3], t) / alpha, alpha];
  }
  const hex2 = v => { const n = Math.round(Math.max(0, Math.min(1, v)) * 255); return (n < 16 ? '0' : '') + n.toString(16); };
  const hexOf = c => '#' + hex2(c[0]) + hex2(c[1]) + hex2(c[2]) + (c[3] < 0.998 ? hex2(c[3]) : '');

  const SPECIAL = new Set(['duration', 'ease', 'delay', 'repeat', 'yoyo', 'repeatDelay', 'stagger', 'onStart', 'onUpdate', 'onComplete', 'onRepeat', 'onReverseComplete', 'paused', 'immediateRender', 'overwrite', 'id', 'defaults']);
  // A repeat of −1 runs for ever: as long as this, for a timeline's arithmetic.
  const FOREVER = 1e8;
  const POSITIONS = 'a number of seconds, \'<\' (the start of the one before), \'>\' (its end), \'<0.3\', \'>-0.1\', \'+=0.2\' (after the end of the timeline), \'-=0.1\', a label, \'label+=0.5\'';

  Core.extend((f, kit) => {
    const clock = () => kit.host.now();
    const reduced = () => !!(kit.host.reducedMotion && kit.host.reducedMotion());
    // [r, g, b, a] of a colour as written, or as a frame carries a computed one ('#rrggbb[aa]'); null for 'none'.
    const rgbOf = v => {
      if (v === 'none') return null;
      if (v[0] === '#') { const n = parseInt(v.slice(1, 7), 16); return [(n >> 16 & 255) / 255, (n >> 8 & 255) / 255, (n & 255) / 255, v.length > 7 ? parseInt(v.slice(7, 9), 16) / 255 : 1]; }
      return kit.rgb(v);
    };

    // ----- the ticker: the animations playing at the top level, advanced by the host's clock
    const playing = new Set();
    let stopTicker = null, last = 0;
    function wake() {
      if (stopTicker) return;
      last = clock();
      stopTicker = kit.animate(now => {
        const dt = Math.max(0, (now - last) / 1000);
        last = now;
        for (const a of [...playing]) if (playing.has(a)) a._advance(dt);
        if (!playing.size) { stopTicker = null; return false; }
      });
    }

    // ----- what tweens and timelines share: where the playhead is, repeats, the controls
    class Animation {
      constructor(vars) {
        this.vars = vars;
        this._dur = 0;
        this._repeat = vars.repeat == null ? 0 : +vars.repeat;
        this._yoyo = !!vars.yoyo;
        this._rdelay = Math.max(0, +vars.repeatDelay || 0);
        this._delay = Math.max(0, +vars.delay || 0);
        this._start = 0;            // in its timeline, the delay included
        this._parent = null;
        this._tt = null;            // the total time it was last drawn at (null: never)
        this._head = -this._delay;  // the playhead at the top level (seconds; negative while it waits out its delay)
        this._playing = false;
        this._reversed = false;
        this._scale = 1;
        this._iteration = 0;
      }
      duration() { return this._dur; }
      totalDuration() { return this._repeat < 0 ? FOREVER : this._dur * (this._repeat + 1) + this._rdelay * this._repeat; }
      // Where a total time falls: [which repeat, the time within it (run backwards on a yoyo's way back)].
      _local(t) {
        const dur = this._dur, cycle = dur + this._rdelay, total = this.totalDuration();
        if (!(dur > 0)) return [0, 0];
        let iteration, local;
        if (t >= total && this._repeat >= 0) { iteration = this._repeat; local = dur; }
        else { iteration = Math.floor(t / cycle); local = Math.min(dur, t - iteration * cycle); }
        if (this._yoyo && iteration % 2 === 1) local = dur - local;
        return [iteration, local];
      }
      // Draws it at total time `tt` (before its start below 0, past its end above its length). `quiet`: no callbacks (a seek).
      _render(tt, quiet) {
        const total = this.totalDuration(), was = this._state;
        // 'start': at or before its start; 'end': at or past its end (one of no length is at its end from its moment on).
        // (Sums of starts and lengths are a hair off: within a billionth of its end is its end.)
        if (total > 0 && tt > total - 1e-9) tt = Math.max(tt, total);
        const state = total > 0 ? (tt >= total ? 'end' : tt <= 0 ? 'start' : 'mid') : tt >= 0 ? 'end' : 'start';
        // Still before its start, or still at its end: what it wrote stands, and later tweens of the same numbers keep theirs.
        if (was === state && state !== 'mid') { this._tt = tt; return; }
        // Not reached yet: it reads where its numbers start only when the playhead gets to it (GSAP's lazy start).
        if (was == null && tt < 0) return;
        const t = Math.max(0, Math.min(total, tt));
        const [iteration, local] = this._local(t);
        const call = name => { if (!quiet && typeof this.vars[name] === 'function') this.vars[name].call(this); };
        if ((was == null || was === 'start') && state !== 'start') call('onStart');
        this._tt = tt; this._state = state;
        this._draw(local, iteration, quiet, tt < 0);
        if (was != null && iteration !== this._iteration && state === 'mid') call('onRepeat');
        this._iteration = iteration;
        call('onUpdate');
        if (state === 'end' && was !== 'end' && this._repeat >= 0) call('onComplete');
        if (state === 'start' && was != null && was !== 'start') call('onReverseComplete');
      }
      // ----- the controls (GSAP's), for an animation at the top level
      _root() { let a = this; while (a._parent) a = a._parent; return a; }
      _go(on) {
        const root = this._root();
        root._playing = !!on;
        if (on) stillPlaying(root); else playingOff(root);
        return this;
      }
      play(from) { this._root()._reversed = false; if (from != null) this.seek(from); return this._go(true); }
      pause(at) { if (at != null) this.seek(at); return this._go(false); }
      resume() { return this._go(true); }
      restart() { const root = this._root(); root._reversed = false; root._seek(0, true); return this._go(true); }
      reverse(from) { this._root()._reversed = true; if (from != null) this.seek(from); return this._go(true); }
      paused(value) { if (value == null) return !this._root()._playing; return this._go(!value); }
      reversed(value) { if (value == null) return this._root()._reversed; this._root()._reversed = !!value; return this; }
      timeScale(value) { if (value == null) return this._root()._scale; this._root()._scale = +value || 1; return this; }
      kill() { const root = this._root(); root._playing = false; playingOff(root); return this; }
      isActive() {
        const root = this._root(), total = root.totalDuration();
        if (!root._playing) return false;
        return root._reversed ? root._head > 0 : root._head >= 0 && root._head < total;
      }
      // The playhead: `seek(seconds | label)`, without callbacks unless `suppressEvents` is false, as GSAP's.
      seek(position, suppressEvents) {
        const t = typeof position === 'string' && this._labels ? this._labelTime(position) : +position;
        if (!(t === t)) throw new Error(`seek takes seconds${this._labels ? ' or a label' : ''}`);
        this._seek(t, suppressEvents !== false);
        return this;
      }
      _seek(t, quiet) {
        const root = this._root();
        if (root !== this) { root._seek(this._start + t, quiet); return; }
        this._head = Math.max(0, Math.min(this.totalDuration(), t));
        this._render(this._head, quiet);
        kit.redraw();
      }
      totalTime(value, suppressEvents) { if (value == null) return Math.max(0, Math.min(this.totalDuration(), this._root() === this ? this._head : this._tt == null ? 0 : this._tt)); return this.seek(value, suppressEvents); }
      time(value, suppressEvents) { if (value == null) return this._local(this.totalTime())[1]; return this.seek(value, suppressEvents); }
      progress(value, suppressEvents) { if (value == null) return this._dur > 0 ? this.time() / this._dur : this.totalTime() >= 0 && this._tt != null ? 1 : 0; return this.seek(Math.max(0, Math.min(1, +value)) * this._dur, suppressEvents); }
      totalProgress(value, suppressEvents) { const total = this.totalDuration(); if (value == null) return total > 0 ? this.totalTime() / total : 0; return this.seek(Math.max(0, Math.min(1, +value)) * total, suppressEvents); }
      eventCallback(name, fn) { if (fn === undefined) return this.vars[name]; this.vars[name] = fn; return this; }
      // A frame of the host's clock, for an animation at the top level.
      _advance(dt) {
        const still = reduced();
        // Under reduced motion it is at its end at once (one that repeats for ever runs once).
        if (still && this._repeat < 0) this._repeat = 0;
        const total = this.totalDuration();
        let head = still ? (this._reversed ? 0 : total) : this._head + dt * this._scale * (this._reversed ? -1 : 1);
        let more = !still;
        if (!this._reversed && head >= total) { head = total; more = false; }
        else if (this._reversed && head <= 0) { head = 0; more = false; }
        this._head = head;
        if (head >= 0) this._render(head, false);
        if (!more) { this._playing = false; playingOff(this); }
      }
    }
    function stillPlaying(root) { playing.add(root); wake(); }
    function playingOff(root) { playing.delete(root); }

    // ----- a tween: numbers (and colours) of plain objects, from where they are to where `vars` says
    class Tween extends Animation {
      constructor(targets, vars, fromVars, kind) {
        super(vars);
        this._targets = targets;
        this._kind = kind;          // 'to', 'from', 'fromTo' or 'set'
        this._from = fromVars;
        this._dur = kind === 'set' ? 0 : vars.duration == null ? 0.5 : Math.max(0, +vars.duration);
        this._ease = ease(vars.ease == null ? 'power1.out' : vars.ease);
        this._props = null;         // per target: [name, from, to, kind, as written at each end]
      }
      // Reads where each number starts, the first time the playhead reaches the tween (GSAP's lazy start).
      _init() {
        const vars = this.vars, from = this._from;
        this._props = this._targets.map(target => {
          const out = [];
          for (const name of Object.keys(vars)) {
            if (SPECIAL.has(name)) continue;
            let a = this._kind === 'fromTo' ? from[name] : target[name], b = vars[name];
            if (this._kind === 'from') { a = vars[name]; b = target[name]; }
            if (a === undefined && this._kind === 'fromTo') a = target[name];
            if (a === undefined) { kit.problem(`a tween's "${name}" isn't on its target: taken as 0 (a tween moves the numbers and colours an object already has)`); a = 0; }
            const relative = v => typeof v === 'string' && /^[+-]=/.test(v);
            if (relative(b)) b = +a + (b[0] === '-' ? -1 : 1) * parseFloat(b.slice(2));
            if (relative(a)) a = +b + (a[0] === '-' ? -1 : 1) * parseFloat(a.slice(2));
            if (looksColour(a) && looksColour(b)) {
              const ca = rgbOf(a), cb = rgbOf(b);
              // 'none' fades from or to the other end's colour, clear.
              const clear = c => [c[0], c[1], c[2], 0];
              out.push([name, ca || (cb ? clear(cb) : [0, 0, 0, 0]), cb || (ca ? clear(ca) : [0, 0, 0, 0]), 'colour', a, b]);
            } else if (typeof a === 'number' && typeof b === 'number' && a === a && b === b) out.push([name, a, b, 'number', a, b]);
            else if (a !== '' && b !== '' && a != null && b != null && isFinite(+a) && isFinite(+b)) out.push([name, +a, +b, 'number', +a, +b]);
            else throw new Error(`a tween moves numbers and the palette's colours: "${name}" goes from ${JSON.stringify(a)} to ${JSON.stringify(b)}`);
          }
          return out;
        });
      }
      _draw(local, iteration, quiet, before) {
        if (!this._props) this._init();
        const dur = this._dur, at = dur > 0 ? local / dur : before ? 0 : 1, ratio = at <= 0 ? 0 : at >= 1 ? 1 : this._ease(at);
        this._targets.forEach((target, i) => {
          for (const [name, a, b, kind, wroteA, wroteB] of this._props[i]) {
            // At its ends a value is as it was written (a colour's name, not its hex).
            if (at <= 0) target[name] = wroteA;
            else if (at >= 1) target[name] = wroteB;
            else target[name] = kind === 'number' ? mix(a, b, ratio) : kit.colour(mixRgba(a, b, ratio));
          }
        });
      }
    }

    // ----- a timeline: animations placed on one clock, by GSAP's position parameter
    class Timeline extends Animation {
      constructor(vars) {
        super(vars);
        this._children = [];
        this._labels = new Map();
        this._recent = null;
        this._was = 0;              // the local time its children were last drawn at
        this._defaults = vars.defaults || {};
      }
      // Its length is where its last child ends.
      _measure() {
        let end = 0;
        for (const c of this._children) end = Math.max(end, c._start + Math.min(FOREVER, c.totalDuration()));
        this._dur = Math.min(FOREVER, end);
        if (this._parent) this._parent._measure();
      }
      _labelTime(text) {
        const s = String(text).trim();
        if (this._labels.has(s)) return this._labels.get(s);
        const m = /^(.*?)\s*([+-])=\s*(\d*\.?\d+)$/.exec(s);
        if (m && this._labels.has(m[1])) return this._labels.get(m[1]) + (m[2] === '-' ? -1 : 1) * +m[3];
        return NaN;
      }
      // GSAP's position parameter, as seconds on this timeline.
      _at(position) {
        const end = this._dur;
        if (position == null) return end;
        if (typeof position === 'number') { if (!(position === position)) throw new Error(`a timeline position is ${POSITIONS}`); return Math.max(0, position); }
        const s = String(position).trim();
        let m;
        if ((m = /^([+-])=\s*(\d*\.?\d+)$/.exec(s))) return Math.max(0, end + (m[1] === '-' ? -1 : 1) * +m[2]);
        if ((m = /^([<>])\s*(?:([+-])=?)?\s*(\d*\.?\d+)?$/.exec(s))) {
          const r = this._recent, base = m[1] === '<' ? (r ? r._start : 0) : (r ? r._start + Math.min(FOREVER, r.totalDuration()) : end);
          if (m[2] && m[3] == null) throw new Error(`a timeline position "${position}" isn't one the format reads (${POSITIONS})`);
          return Math.max(0, base + (m[3] == null ? 0 : (m[2] === '-' ? -1 : 1) * +m[3]));
        }
        const labelled = this._labelTime(s);
        if (labelled === labelled) return Math.max(0, labelled);
        if (/^[A-Za-z_][\w .:-]*$/.test(s) && !/[+-]=/.test(s)) { this._labels.set(s, end); return end; }   // a new label goes at the end, as GSAP's
        throw new Error(`a timeline position "${position}" isn't one the format reads (${POSITIONS})`);
      }
      add(child, position) {
        if (typeof child === 'function') return this.call(child, null, position);
        if (typeof child === 'string') return this.addLabel(child, position);
        if (Array.isArray(child)) { child.forEach(c => this.add(c, position)); return this; }
        if (!(child instanceof Animation)) throw new Error('timeline.add takes a tween (f.to …), a timeline (f.timeline), a function or a label');
        if (child === this || child._parent) throw new Error('timeline.add: that animation is already on a timeline');
        // An animation made at the top level is this timeline's now: the timeline's clock moves it.
        child._playing = false; playingOff(child);
        const at = this._at(position);
        child._parent = this;
        child._start = at + child._delay;
        let i = this._children.length;
        while (i > 0 && this._children[i - 1]._start > child._start) i--;
        this._children.splice(i, 0, child);
        this._recent = child;
        this._measure();
        return this;
      }
      addLabel(name, position) { this._labels.set(String(name), this._at(position)); return this; }
      call(fn, params, position) {
        if (typeof fn !== 'function') throw new Error('timeline.call takes a function');
        const run = () => fn(...(params || []));
        return this.add(new Tween([], { onComplete: run, onReverseComplete: run }, null, 'set'), position);
      }
      to(targets, vars, position) { return this.add(tween('to', targets, Object.assign({}, this._defaults, vars), null, true), position); }
      from(targets, vars, position) { return this.add(tween('from', targets, Object.assign({}, this._defaults, vars), null, true), position); }
      fromTo(targets, fromVars, toVars, position) { return this.add(tween('fromTo', targets, Object.assign({}, this._defaults, toVars), fromVars, true), position); }
      set(targets, vars, position) { return this.add(tween('set', targets, vars, null, true), position); }
      _draw(local, iteration, quiet, before) {
        // A new repeat: the one before is finished first (to its end, or on a yoyo's way back to its start), then this one starts over.
        if (iteration !== this._iteration && this._drawn) {
          const backwards = this._yoyo && this._iteration % 2 === 1;
          this._children_at(backwards ? 0 : this._dur, quiet);
          if (!this._yoyo) this._children_at(-1e-9, true);
        }
        this._drawn = true;
        // Before its own start, its children are before theirs (one placed at 0 too).
        this._children_at(before ? -1e-9 : local, quiet);
      }
      _children_at(time, quiet) {
        const forward = time >= this._was, list = this._children, n = list.length;
        // Going back, the later children are drawn first, so the earlier one's numbers stand.
        for (let k = 0; k < n; k++) { const c = list[forward ? k : n - 1 - k]; c._render(time - c._start, quiet); }
        this._was = time;
      }
    }

    // Tween vars as GSAP reads them; `stagger` gives each target its own tween, one after another.
    function tween(kind, targets, vars, fromVars, child) {
      if (vars == null || typeof vars !== 'object') throw new Error(`f.${kind} takes a target and what to move: f.${kind}(state, { x: 100, duration: 0.6 })`);
      const list = Array.isArray(targets) ? targets : [targets];
      for (const t of list) if (t == null || typeof t !== 'object') throw new Error(`f.${kind} moves the numbers of a plain object (or an array of them) that the draw function reads: f.${kind}(state, { x: 100 }). There are no elements or selectors here`);
      let a;
      const each = kind === 'set' ? 0 : vars.stagger != null && typeof vars.stagger === 'object' ? +vars.stagger.each || 0 : +vars.stagger || 0;
      if (each && list.length > 1) {
        // One tween per target, `each` seconds apart, from the start, the end, the centre or an index.
        const origin = vars.stagger && typeof vars.stagger === 'object' ? vars.stagger.from : 'start', n = list.length;
        const order = i => origin === 'end' ? n - 1 - i : origin === 'center' ? Math.abs(i - (n - 1) / 2) - (n % 2 ? 0 : 0.5) : typeof origin === 'number' ? Math.abs(i - origin) : i;
        const own = Object.assign({}, vars);
        for (const k of ['stagger', 'delay', 'onStart', 'onComplete', 'paused']) delete own[k];
        a = new Timeline({ delay: vars.delay, onStart: vars.onStart, onComplete: vars.onComplete });
        list.forEach((target, i) => a.add(new Tween([target], own, fromVars, kind), order(i) * each));
      } else a = new Tween(list, vars, fromVars, kind);
      // from and fromTo put their targets at the start at once, as GSAP's immediateRender.
      if ((kind === 'from' || kind === 'fromTo') && vars.immediateRender !== false) (a instanceof Timeline ? a._children : [a]).forEach(t => { t._init(); t._draw(0, 0, true, true); });
      if (!child) {
        if (kind === 'set') a._render(0, false);
        else if (!vars.paused) { a._playing = true; stillPlaying(a); }
        if (kind === 'set' || !vars.paused) kit.redraw();
      }
      return a;
    }

    f.to = (targets, vars) => tween('to', targets, vars);
    f.from = (targets, vars) => tween('from', targets, vars);
    f.fromTo = (targets, fromVars, toVars) => {
      if (fromVars == null || typeof fromVars !== 'object') throw new Error('f.fromTo takes a target, where to start and where to end: f.fromTo(state, { x: 0 }, { x: 100, duration: 0.6 })');
      return tween('fromTo', targets, toVars, fromVars);
    };
    f.set = (targets, vars) => tween('set', targets, vars);
    f.timeline = vars => {
      const tl = new Timeline(Object.assign({}, vars));
      if (!(vars && vars.paused)) { tl._playing = true; stillPlaying(tl); }
      return tl;
    };
    f.ease = name => ease(name);

    // ----- f.play on a timeline: Play, Pause and Replay, and with `scrub` a track to drag through it
    const plainPlay = f.play;
    f.play = (label, o) => {
      if (!o || o.timeline == null) return plainPlay(label, o);
      const tl = o.timeline, base = label || '▶ Play';
      if (!(tl instanceof Animation)) throw new Error('f.play\'s timeline is what f.timeline() gave (or a tween from f.to): f.play(\'Play\', { timeline: tl, scrub: true })');
      // The track runs over one pass of a timeline that repeats for ever.
      const length = () => tl._repeat < 0 ? tl.duration() : tl.totalDuration();
      const at = () => tl._repeat < 0 ? tl.time() : tl.totalTime();
      const on = () => !tl.paused();
      const done = () => tl._repeat >= 0 && tl.totalTime() >= tl.totalDuration() && !on();
      let shown = { label: base, playing: false, done: false, time: 0, duration: 0 };
      kit.control({
        k: 'play',
        snap: () => Object.assign({ label: shown.label, playing: shown.playing, done: shown.done, duration: shown.duration }, o.scrub ? { scrub: { time: shown.time, duration: shown.duration } } : null),
        click() { if (on()) tl.pause(); else if (tl.totalTime() >= tl.totalDuration()) tl.restart(); else tl.play(); },
        input: o.scrub ? v => { tl.pause(); tl.seek(Math.max(0, Math.min(length(), +v || 0))); } : null,
      });
      kit.mark(() => {
        const active = on(), over = done();
        shown = { label: active ? '❚❚ Pause' : over ? '↺ Replay' : base, playing: active, done: over, time: Math.min(length(), at()), duration: length() };
      });
      return { get value() { return at(); }, set value(v) { tl.seek(v); }, get playing() { return on(); }, get duration() { return length(); }, timeline: tl };
    };

    // ---------- shapes that move between draws (React's keys, CSS's transition) ----------
    const HANDLERS = ['drag', 'click', 'hover', 'wheel', 'title', 'cursor', 'wheelMode'];
    const GEOMETRY = { rect: ['x', 'y', 'w', 'h'], circle: ['cx', 'cy', 'r'], ellipse: ['cx', 'cy', 'rx', 'ry'], line: ['x1', 'y1', 'x2', 'y2'], text: ['x', 'y'], math: ['x', 'y'], image: ['x', 'y', 'w', 'h'], label: ['x', 'y', 'width', 'size'], scene3d: ['x', 'y', 'w', 'h'], path: [], polyline: [], polygon: [], group: [] };
    const STYLE_NUMBERS = ['opacity', 'fillOpacity', 'strokeOpacity', 'width', 'size', 'rx', 'dashoffset', 'spacing'];
    const FADED_BY_STYLE = new Set(['rect', 'circle', 'ellipse', 'line', 'path', 'polyline', 'polygon', 'text', 'math', 'image']);
    const IDENTITY = [1, 0, 0, 1, 0, 0];
    const DEFAULT_TRANSITION = { duration: 0.3, ease: 'ease', delay: 0 };
    // `transition`: seconds, or { duration, ease, delay }; null when the shape isn't to move.
    const specs = new Map();
    function spec(value) {
      if (value == null || value === false || value === 0) return null;
      if (typeof value !== 'object') { let kept = specs.get(value); if (kept === undefined) { kept = specOf(value); specs.set(value, kept); } return kept; }
      return specOf(value);
    }
    function specOf(value) {
      const o = value === true ? DEFAULT_TRANSITION : typeof value === 'number' ? { duration: value } : value;
      if (typeof o !== 'object') { kit.problem('transition is seconds, or { duration, ease, delay }'); return null; }
      for (const k of Object.keys(o)) if (!['duration', 'ease', 'delay'].includes(k)) kit.problem(`"${k}" isn't something a transition takes (it takes duration, ease, delay)`);
      const duration = o.duration == null ? DEFAULT_TRANSITION.duration : +o.duration;
      if (!(duration > 0)) return null;
      return { ms: duration * 1000, ease: ease(o.ease == null ? DEFAULT_TRANSITION.ease : o.ease), delay: Math.max(0, +o.delay || 0) * 1000 };
    }
    const sameValue = (a, b) => a === b || (a != null && b != null && typeof a === 'object' && typeof b === 'object' && JSON.stringify(a) === JSON.stringify(b));
    // Whether two shapes are drawn alike (their handlers aside): then nothing is to move.
    function alike(a, b) {
      if (a === b) return true;
      if (a.k !== b.k) return false;
      for (const k of GEOMETRY[a.k] || []) if (a[k] !== b[k]) return false;
      if (a.k === 'path' && a.d !== b.d) return false;
      if ((a.k === 'polyline' || a.k === 'polygon') && !sameValue(a.points, b.points)) return false;
      if (a.k === 'group' && (!sameValue(a.matrix, b.matrix) || a.opacity !== b.opacity)) return false;
      if (a.k === 'label' && a.fill !== b.fill) return false;
      const sa = a.s, sb = b.s;
      if (sa === sb) return true;
      if (!sa || !sb) return false;
      const ka = Object.keys(sa), kb = Object.keys(sb);
      if (ka.length !== kb.length) return false;
      for (const k of ka) if (!sameValue(sa[k], sb[k])) return false;
      return true;
    }
    const colourPair = (a, b) => {
      if (a === b || typeof a !== 'string' || typeof b !== 'string' || !looksColour(a) || !looksColour(b)) return null;
      const ca = rgbOf(a), cb = rgbOf(b);
      if (!ca && !cb) return null;
      return [ca || [cb[0], cb[1], cb[2], 0], cb || [ca[0], ca[1], ca[2], 0]];
    };
    // from → to as a function of how far along (0 to 1): the shape to show, with `to`'s content, handlers and children.
    // Numbers and colours go smoothly; what can't (a path of another structure, points of another count) is `to`'s at once.
    function between(from, to) {
      if (from.k !== to.k) return () => to;
      const steps = [];
      for (const k of GEOMETRY[to.k] || []) if (typeof from[k] === 'number' && typeof to[k] === 'number' && from[k] !== to[k]) steps.push((out, e) => { out[k] = mix(from[k], to[k], e); });
      if (to.k === 'path' && from.d !== to.d) {
        const a = Core.path.parse(from.d), b = Core.path.parse(to.d);
        const alikeAt = i => a[i].c === b[i].c && (a[i].c !== 'A' || (a[i].large === b[i].large && a[i].sweep === b[i].sweep));
        if (a.length === b.length && a.every((_, i) => alikeAt(i))) {
          const keys = ['x', 'y', 'x1', 'y1', 'x2', 'y2', 'rx', 'ry', 'rot'];
          steps.push((out, e) => { out.d = Core.path.format(b.map((g, i) => { const seg = Object.assign({}, g); for (const k of keys) if (typeof g[k] === 'number') seg[k] = mix(a[i][k], g[k], e); return seg; })); });
        }
      }
      if ((to.k === 'polyline' || to.k === 'polygon') && from.points.length === to.points.length && !sameValue(from.points, to.points)) {
        steps.push((out, e) => { out.points = to.points.map((p, i) => [mix(from.points[i][0], p[0], e), mix(from.points[i][1], p[1], e)]); });
      }
      if (to.k === 'group') {
        const a = from.matrix || IDENTITY, b = to.matrix || IDENTITY;
        if (!sameValue(a, b)) steps.push((out, e) => { out.matrix = b.map((v, i) => mix(a[i], v, e)); });
        const oa = from.opacity == null ? 1 : from.opacity, ob = to.opacity == null ? 1 : to.opacity;
        if (oa !== ob) steps.push((out, e) => { out.opacity = mix(oa, ob, e); });
      }
      if (to.k === 'label') { const pair = colourPair(from.fill, to.fill); if (pair) steps.push((out, e) => { out.fill = hexOf(mixRgba(pair[0], pair[1], e)); }); }
      const style = [];
      if (from.s && to.s) {
        for (const k of STYLE_NUMBERS) {
          const opacity = k === 'opacity' || k === 'fillOpacity' || k === 'strokeOpacity';
          const a = from.s[k] == null && opacity ? 1 : from.s[k], b = to.s[k] == null && opacity ? 1 : to.s[k];
          if (typeof a === 'number' && typeof b === 'number' && a !== b) style.push((s, e) => { s[k] = mix(a, b, e); });
        }
        for (const k of ['fill', 'stroke']) { const pair = colourPair(from.s[k], to.s[k]); if (pair) style.push((s, e) => { s[k] = hexOf(mixRgba(pair[0], pair[1], e)); }); }
      }
      if (!steps.length && !style.length) return () => to;
      return e => {
        if (e >= 1) return to;
        const out = Object.assign({}, to);
        for (const step of steps) step(out, e);
        if (style.length) { out.s = Object.assign({}, to.s); for (const step of style) step(out.s, e); }
        return out;
      };
    }
    // A shape at an opacity: on its style where the host reads one, else through a group.
    function faded(shape, alpha) {
      if (alpha >= 0.999) return shape;
      if (shape.k === 'group') return Object.assign({}, shape, { opacity: (shape.opacity == null ? 1 : shape.opacity) * alpha });
      if (shape.s && FADED_BY_STYLE.has(shape.k)) return Object.assign({}, shape, { s: Object.assign({}, shape.s, { opacity: (shape.s.opacity == null ? 1 : shape.s.opacity) * alpha }) });
      return { k: 'group', matrix: null, opacity: alpha, clip: null, children: [shape] };
    }
    // A shape that has left: what it showed, answering to nothing.
    function ghost(shape) {
      const out = Object.assign({}, shape);
      for (const k of HANDLERS) delete out[k];
      if (out.k === 'group') out.children = out.children.map(ghost);
      return out;
    }

    let before = null;          // the last draw's keyed shapes: key -> { shape, spec }
    let beforeRoot = null, beforeKeys = null;   // … its display list, and shape -> { key }
    let running = null;         // { items: Map key -> item, end } while shapes are on their way
    let stopMoving = null;
    // An item: { key, from, to, tween, spec, t0, a0, a1, leaving, container, after, chain }.
    const progressOf = (item, now) => { const t = (now - item.t0 - item.spec.delay) / item.spec.ms; return t <= 0 ? 0 : t >= 1 ? 1 : item.spec.ease(t); };
    const doneAt = item => item.t0 + item.spec.delay + item.spec.ms;
    // What an item shows now: [the shape (not yet faded), its opacity].
    function stateOf(item, now) {
      const e = progressOf(item, now);
      return [item.tween ? item.tween(e) : item.to || item.from, mix(item.a0, item.a1, e)];
    }

    kit.afterDraw((root, keyed) => {
      if (!keyed && !before) return;
      const now = clock(), still = reduced();
      const cur = new Map(), fallback = kit.options.transition;
      if (keyed) for (const [shape, entry] of keyed) cur.set(entry.key, { shape, spec: spec(entry.transition === undefined ? fallback : entry.transition) });
      const items = new Map(), was = running ? running.items : null;
      // What each key shows at this moment: mid-way if it was moving.
      const showing = key => {
        const item = was && was.get(key);
        if (item) return stateOf(item, now);
        const b = before && before.get(key);
        return b ? [b.shape, 1] : null;
      };
      const known = key => !!((was && was.has(key)) || (before && before.has(key)));
      if (before && !still) {
        // Entering keyed groups bring their children with them: those don't fade in again inside.
        const inside = new Set();
        const enters = (list, under) => {
          for (const shape of list) {
            const entry = keyed && keyed.get(shape);
            const fresh = !!entry && !known(entry.key);
            if (under && entry) inside.add(entry.key);
            if (shape.k === 'group') enters(shape.children, under || fresh);
          }
        };
        enters(root, false);
        for (const [key, { shape, spec: sp }] of cur) {
          const shown = showing(key), item = was && was.get(key);
          if (item && !item.leaving && item.to && alike(item.to, shape)) {
            // Drawn again while on its way to the same place: it keeps going (the new shape's handlers and content).
            items.set(key, Object.assign({}, item, { to: shape, tween: item.from ? between(item.from, shape) : null }));
          } else if (shown) {
            const [from, alpha] = shown;
            if (sp && (alpha < 0.999 || !alike(from, shape))) items.set(key, { key, from, to: shape, tween: between(from, shape), spec: sp, t0: now, a0: alpha, a1: 1 });
          } else if (sp && !inside.has(key)) items.set(key, { key, from: null, to: shape, tween: null, spec: sp, t0: now, a0: 0, a1: 1 });
        }
        // Gone from this draw: each fades out where it was, in its old place in the order.
        const leaving = [];
        const gone = (list, container, chain, top, siblings) => {
          list.forEach((shape, i) => {
            const entry = beforeKeys && beforeKeys.get(shape), at = top == null ? i : top, among = siblings || list;
            if (entry && !cur.has(entry.key)) {
              const b = before.get(entry.key), shown = showing(entry.key);
              if (b && b.spec && shown) leaving.push({ key: entry.key, from: ghost(shown[0]), to: null, tween: null, spec: b.spec, t0: now, a0: shown[1], a1: 0, leaving: true, container, chain, old: at, among });
            } else if (shape.k === 'group') {
              if (entry) gone(shape.children, entry.key, [], null, null);
              else gone(shape.children, container, shape.matrix || shape.opacity != null || shape.clip ? chain.concat([shape]) : chain, at, among);
            }
          });
        };
        if (beforeRoot) gone(beforeRoot, null, [], null, null);
        // Where in the new order: after the nearest shape before it that is still drawn.
        const place = new Map();   // key -> [container key | null, index among the container's children]
        const index = (list, container, top) => list.forEach((shape, i) => {
          const entry = keyed && keyed.get(shape), at = top == null ? i : top;
          if (entry) { if (!place.has(entry.key)) place.set(entry.key, [container, at]); if (shape.k === 'group') index(shape.children, entry.key, null); }
          else if (shape.k === 'group') index(shape.children, container, at);
        });
        if (leaving.length) index(root, null, null);
        const firstKey = shape => {
          const entry = beforeKeys.get(shape);
          if (entry) return entry.key;
          if (shape.k === 'group') for (const child of shape.children) { const k = firstKey(child); if (k != null && place.has(k)) return k; }
          return null;
        };
        for (const item of leaving) {
          let after = -1;
          for (let j = item.old - 1; j >= 0 && after < 0; j--) { const k = firstKey(item.among[j]), p = k != null && place.get(k); if (p && p[0] === item.container) after = p[1]; }
          item.after = after; item.among = null;
          items.set(item.key, item);
        }
        // Still fading out from an earlier draw: kept where they were, while their container is still drawn.
        if (was) for (const [key, item] of was) if (item.leaving && !items.has(key) && !cur.has(key) && now < doneAt(item) && (item.container == null || cur.has(item.container))) items.set(key, item);
      }
      before = cur.size ? cur : null;
      beforeRoot = cur.size ? root : null;
      beforeKeys = keyed;
      if (!items.size) { running = null; return; }
      let end = 0;
      for (const item of items.values()) end = Math.max(end, doneAt(item));
      running = { items, end, keyed };
      if (!stopMoving) stopMoving = kit.animate(t => { if (!running || t >= running.end) { running = null; stopMoving = null; return false; } }, { draw: false });
    });

    // What a frame shows while shapes are on their way: the new draw's list, each moving shape where it is now.
    kit.present(shapes => {
      if (!running) return shapes;
      const now = clock();
      if (now >= running.end) return shapes;
      const { items, keyed } = running;
      const ghosts = new Map();   // container key | null -> items leaving there
      for (const item of items.values()) if (item.leaving && now < doneAt(item)) { const list = ghosts.get(item.container); if (list) list.push(item); else ghosts.set(item.container, [item]); }
      const shownGhost = item => {
        const [shape, alpha] = stateOf(item, now);
        let out = faded(shape, alpha);
        for (let i = item.chain.length - 1; i >= 0; i--) { const g = item.chain[i]; out = { k: 'group', matrix: g.matrix || null, opacity: g.opacity == null ? null : g.opacity, clip: g.clip || null, children: [out] }; }
        return out;
      };
      // Whether anything under a shape is moving (so its group is made again around it).
      const moving = new Map();
      const moves = shape => {
        let m = moving.get(shape);
        if (m !== undefined) return m;
        const entry = keyed && keyed.get(shape);
        m = !!(entry && (items.has(entry.key) || ghosts.has(entry.key))) || (shape.k === 'group' && shape.children.some(moves));
        moving.set(shape, m);
        return m;
      };
      // `container`: the keyed group (or null, the drawing) whose children these are; NESTED inside a group with no key, where nothing that left is put.
      const NESTED = ghosts;
      const walk = (list, container) => {
        const here = container === NESTED ? null : ghosts.get(container);
        if (!here && !list.some(moves)) return list;
        const out = [];
        if (here) for (const g of here) if (g.after < 0) out.push(shownGhost(g));
        list.forEach((shape, i) => {
          if (!moves(shape)) out.push(shape);
          else {
            const entry = keyed && keyed.get(shape), item = entry && items.get(entry.key);
            let shown = shape, alpha = 1;
            if (item && !item.leaving) [shown, alpha] = stateOf(item, now);
            if (shape.k === 'group') { const children = walk(shape.children, entry ? entry.key : NESTED); if (children !== shape.children || shown !== shape) shown = Object.assign({}, shown, { children }); }
            out.push(faded(shown, alpha));
          }
          if (here) for (const g of here) if (g.after === i) out.push(shownGhost(g));
        });
        if (here) for (const g of here) if (g.after >= list.length) out.push(shownGhost(g));
        return out;
      };
      return walk(shapes, null);
    });
  }, { topic: 'motion' });

  Core.EASES = EASE_NAMES.slice();
})(typeof globalThis !== 'undefined' ? globalThis : this);

// ===== charts.js =====
/* Notolibra explainer figure engine: charts (a module of core.js).
 *
 * f.plot takes Plotly.js's traces and layout (as Plotly.newPlot(el, data,
 * layout)); f.chart takes Chart.js's config (as new Chart(ctx, config)).
 * Both read what agents already write for those libraries: a Chart.js
 * config is turned into traces and a layout, and one plotter draws them
 * through the shapes every host draws, in the palette's colours.
 *
 * Nothing here is Plotly's, Chart.js's or d3's code: the behaviour is
 * written from their documentation. What each trace type, the layout and
 * a Chart.js config read is in READS (and docs/learn-explainer-format.md,
 * Charts); anything else a page passes is reported as ignored, once per
 * frame. Pure engine JavaScript: no DOM, no timers, no clock.
 */
(function (global) {
  'use strict';
  const Core = global.ExplainerCore;
  const COLOUR_SET = new Set(Core.COLOURS), HUE_SET = new Set(Core.HUES), SHADE_SET = new Set(Core.SHADES.map(String));
  const TOPIC = 'visual_format topic "charts"';
  // Series without a colour take these in turn.
  const CHART_HUES = ['blue', 'violet', 'green', 'red', 'cyan', 'pink', 'orange', 'yellow'];
  const MINUS = '−';

  // ---------- small things ----------
  const toNum = v => typeof v === 'number' ? v : v == null || v === '' || typeof v === 'boolean' ? NaN : +v;
  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  const isObj = v => v !== null && typeof v === 'object' && !Array.isArray(v) && !ArrayBuffer.isView(v);
  const isList = v => Array.isArray(v) || ArrayBuffer.isView(v);
  const list = v => v == null ? [] : isList(v) ? Array.from(v) : [v];
  const at = (v, i) => isList(v) ? v[i] : v;
  const r1 = v => Math.round(v * 10) / 10;
  const r2 = v => Math.round(v * 100) / 100;
  const titleText = t => t == null || t === false ? null : isObj(t) ? (t.text == null || t.text === '' ? null : String(t.text)) : t === '' ? null : String(t);
  // Plotly's pseudo-HTML in text: <br> breaks a line, other tags are dropped.
  const textLines = s => String(s).split(/<br\s*\/?>|\n/i).map(l => l.replace(/<[^>]*>/g, '').trim());
  const plainText = s => textLines(s).filter(Boolean).join(' ');
  const sum = a => { let s = 0; for (const v of a) s += v; return s; };

  // ---------- ticks: round values ----------
  // The first of 1, 2, 2.5, 5, 10 times a power of ten that is at least `raw`.
  function niceStep(raw, steps) {
    if (!(raw > 0) || !isFinite(raw)) return 1;
    const mag = Math.pow(10, Math.floor(Math.log10(raw)));
    for (const m of steps || [1, 2, 2.5, 5, 10]) if (m * mag >= raw * (1 - 1e-9)) return m * mag;
    return 10 * mag;
  }
  function stepTicks(lo, hi, step, tick0) {
    const out = [], t0 = tick0 || 0;
    if (!(step > 0) || !(hi >= lo)) return out;
    const first = Math.ceil((lo - t0) / step - 1e-9), last = Math.floor((hi - t0) / step + 1e-9);
    if (last - first > 1000) return out;
    for (let i = first; i <= last; i++) out.push(+(t0 + i * step).toFixed(12));
    return out;
  }
  // About `count` round values covering [lo, hi].
  function niceTicks(lo, hi, count) {
    if (!(hi > lo)) return [lo];
    return stepTicks(lo, hi, niceStep((hi - lo) / Math.max(1, count)));
  }

  // ---------- numbers as text: d3-format's specifiers ----------
  const trimZeros = s => s.indexOf('.') < 0 ? s : s.replace(/(\.\d*?)0+(?=$|e)/, '$1').replace(/\.(?=$|e)/, '');
  const group3 = s => { const i = s.indexOf('.'), int = i < 0 ? s : s.slice(0, i); return int.replace(/\B(?=(\d{3})+(?!\d))/g, ',') + (i < 0 ? '' : s.slice(i)); };
  // v (not negative) in decimal notation, rounded to p significant digits.
  function significant(v, p) {
    if (v === 0) return (0).toFixed(Math.max(0, p - 1));
    const r = +v.toPrecision(p), e = Math.floor(Math.log10(r));
    return r.toFixed(clamp(p - 1 - e, 0, 20));
  }
  const SI = ['y', 'z', 'a', 'f', 'p', 'n', 'µ', 'm', '', 'k', 'M', 'G', 'T', 'P', 'E', 'Z', 'Y'];
  function siParts(v, p) {
    if (v === 0) return [significant(0, p), ''];
    let e = clamp(Math.floor(Math.log10(v) / 3) * 3, -24, 24), body = significant(v / Math.pow(10, e), p);
    if (+body >= 1000 && e < 24) { e += 3; body = significant(v / Math.pow(10, e), p); }
    return [body, SI[(e + 24) / 3]];
  }
  /** d3-format's `[[fill]align][sign][symbol][0][width][,][.precision][~][type]`: a function of a number, or null for a specifier it doesn't read. */
  function d3format(spec) {
    const m = /^(?:(.)?([<>=^]))?([+\-( ])?([$#])?(0)?(\d+)?(,)?(?:\.(\d+))?(~)?([a-zA-Z%])?$/.exec(String(spec));
    if (!m) return null;
    const fill = m[1] || ' ', align = m[2] || '>', sign = m[3] || '-', symbol = m[4], zero = !!m[5], width = m[6] ? +m[6] : 0, comma = !!m[7];
    let precision = m[8] == null ? null : Math.min(20, +m[8]), trim = !!m[9], type = m[10] || '';
    if (type === 'n') type = 'g';
    if (type && !'efgrs%pdxXob'.includes(type)) return null;
    return value => {
      let v = +value;
      if (!isFinite(v)) return value == null || value === '' ? '' : String(value);
      const negative = v < 0;
      v = Math.abs(v);
      let body, suffix = '';
      if (type === 'f') body = v.toFixed(precision ?? 6);
      else if (type === '%') { body = (v * 100).toFixed(precision ?? 6); suffix = '%'; }
      else if (type === 'p') { body = significant(v * 100, Math.max(1, precision ?? 6)); suffix = '%'; }
      else if (type === 'e') body = v.toExponential(precision ?? 6);
      else if (type === 'd') body = Math.round(v) < 1e21 ? Math.round(v).toFixed(0) : String(Math.round(v));
      else if (type === 'r') body = significant(v, Math.max(1, precision ?? 6));
      else if (type === 's') { const [b, s] = siParts(v, Math.max(1, precision ?? 6)); body = b; suffix = s; }
      else if (type === 'x' || type === 'X') { body = Math.round(v).toString(16); if (type === 'X') body = body.toUpperCase(); }
      else if (type === 'o') body = Math.round(v).toString(8);
      else if (type === 'b') body = Math.round(v).toString(2);
      else { body = v.toPrecision(Math.max(1, precision ?? (type === 'g' ? 6 : 12))); if (type === '') trim = true; }
      if (trim) body = trimZeros(body);
      if (comma) body = group3(body);
      const nonzero = /[1-9]/.test(body);
      let head = negative && nonzero ? (sign === '(' ? '(' : MINUS) : sign === '+' ? '+' : sign === ' ' ? ' ' : '';
      if (symbol === '$') head += '$';
      let out = body + suffix + (negative && nonzero && sign === '(' ? ')' : '');
      const pad = Math.max(0, width - head.length - out.length), ch = zero ? '0' : fill;
      if (zero || align === '=') return head + ch.repeat(pad) + out;
      out = head + out;
      return align === '<' ? out + ch.repeat(pad) : align === '^' ? ch.repeat(pad >> 1) + out + ch.repeat(pad - (pad >> 1)) : ch.repeat(pad) + out;
    };
  }
  // A number for a tooltip or a value label: whole numbers grouped, others to four significant digits.
  function plainNumber(v) {
    if (typeof v !== 'number') v = toNum(v);
    if (!isFinite(v)) return '–';
    const a = Math.abs(v);
    let s;
    if (a !== 0 && (a < 1e-4 || a >= 1e12)) s = trimZeros(a.toExponential(2));
    else if (Number.isInteger(a)) s = a >= 10000 ? group3(String(a)) : String(a);
    else { s = trimZeros(significant(a, a >= 1000 ? Math.ceil(Math.log10(a)) + 1 : 4)); if (a >= 10000) s = group3(s); }
    return (v < 0 ? MINUS : '') + s;
  }
  // The text of ticks `step` apart: as many decimals as the step needs, thousands as k and M.
  function tickNumber(step, biggest) {
    if (biggest >= 10000 || (biggest > 0 && biggest < 0.001)) {
      return v => { if (v === 0) return '0'; const [b, s] = siParts(Math.abs(v), 4); return (v < 0 ? MINUS : '') + trimZeros(b) + s; };
    }
    const digits = step > 0 && isFinite(step) ? clamp(Math.ceil(-Math.log10(step) - 1e-9) + (/25$/.test(String(+(step / Math.pow(10, Math.floor(Math.log10(step)))).toFixed(6)).replace('.', '')) ? 1 : 0), 0, 10) : 3;
    return v => (v < 0 ? MINUS : '') + trimZeros(Math.abs(v).toFixed(digits));
  }

  // ---------- dates: UTC throughout (a page's dates are what it wrote, not the reader's zone) ----------
  const SECOND = 1000, MINUTE = 60000, HOUR = 3600000, DAY = 86400000;
  const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
  const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
  const DATE_RE = /^(\d{4})(?:-(\d{1,2})(?:-(\d{1,2})(?:[T ](\d{1,2})(?::(\d{2})(?::(\d{2})(?:\.(\d+))?)?)?)?)?)?\s*(Z|[+-]\d{2}:?\d{2})?$/;
  // An ISO date string, an epoch number (milliseconds) or a Date, as milliseconds; NaN when it's none.
  function parseDate(v) {
    if (typeof v === 'number') return v;
    if (v instanceof Date) return v.getTime();
    if (typeof v !== 'string') return NaN;
    const m = DATE_RE.exec(v.trim());
    if (!m) return NaN;
    let ms = Date.UTC(+m[1], m[2] ? +m[2] - 1 : 0, m[3] ? +m[3] : 1, m[4] ? +m[4] : 0, m[5] ? +m[5] : 0, m[6] ? +m[6] : 0, m[7] ? Math.round(+('0.' + m[7]) * 1000) : 0);
    if (m[8] && m[8] !== 'Z') { const z = m[8].replace(':', ''); ms -= (z[0] === '-' ? -1 : 1) * ((+z.slice(1, 3)) * HOUR + (+z.slice(3, 5)) * MINUTE); }
    return ms;
  }
  const looksLikeDate = v => v instanceof Date || (typeof v === 'string' && /^\d{4}-\d{1,2}/.test(v.trim()) && parseDate(v) === parseDate(v));
  /** d3-time-format's directives (%Y %m %d %b %B %a %A %H %I %M %S %L %p %y %e %j %q %Z %%, with the - _ 0 padding flags): a function of milliseconds. */
  function timeFormat(spec) {
    const pad = (n, w, flag, ch) => flag === '-' ? String(n) : String(n).padStart(w, flag === '_' ? ' ' : flag === '0' ? '0' : ch);
    return ms => {
      const d = new Date(ms);
      if (!(d.getTime() === d.getTime())) return '';
      return String(spec).replace(/%([-_0])?([a-zA-Z%])/g, (all, flag, c) => {
        switch (c) {
          case 'Y': return String(d.getUTCFullYear());
          case 'y': return pad(d.getUTCFullYear() % 100, 2, flag, '0');
          case 'm': return pad(d.getUTCMonth() + 1, 2, flag, '0');
          case 'd': return pad(d.getUTCDate(), 2, flag, '0');
          case 'e': return pad(d.getUTCDate(), 2, flag, ' ');
          case 'b': case 'h': return MONTHS[d.getUTCMonth()].slice(0, 3);
          case 'B': return MONTHS[d.getUTCMonth()];
          case 'a': return WEEKDAYS[d.getUTCDay()].slice(0, 3);
          case 'A': return WEEKDAYS[d.getUTCDay()];
          case 'H': return pad(d.getUTCHours(), 2, flag, '0');
          case 'I': return pad(d.getUTCHours() % 12 || 12, 2, flag, '0');
          case 'M': return pad(d.getUTCMinutes(), 2, flag, '0');
          case 'S': return pad(d.getUTCSeconds(), 2, flag, '0');
          case 'L': return pad(d.getUTCMilliseconds(), 3, flag, '0');
          case 'f': return pad(d.getUTCMilliseconds() * 1000, 6, flag, '0');
          case 'p': return d.getUTCHours() < 12 ? 'AM' : 'PM';
          case 'j': return pad(Math.floor((ms - Date.UTC(d.getUTCFullYear(), 0, 1)) / DAY) + 1, 3, flag, '0');
          case 'q': return String(Math.floor(d.getUTCMonth() / 3) + 1);
          case 'u': return String(d.getUTCDay() || 7);
          case 'w': return String(d.getUTCDay());
          case 's': return String(Math.floor(ms / 1000));
          case 'Z': return 'UTC';
          case 'x': return `${d.getUTCMonth() + 1}/${d.getUTCDate()}/${d.getUTCFullYear()}`;
          case 'X': return `${d.getUTCHours() % 12 || 12}:${pad(d.getUTCMinutes(), 2, '', '0')}:${pad(d.getUTCSeconds(), 2, '', '0')} ${d.getUTCHours() < 12 ? 'AM' : 'PM'}`;
          case '%': return '%';
          default: return all;
        }
      });
    };
  }
  // The steps date ticks fall on: [unit, count], smallest first.
  const DATE_STEPS = [
    [SECOND, 1], [SECOND, 2], [SECOND, 5], [SECOND, 10], [SECOND, 15], [SECOND, 30], [MINUTE, 1], [MINUTE, 2], [MINUTE, 5], [MINUTE, 10], [MINUTE, 15], [MINUTE, 30],
    [HOUR, 1], [HOUR, 2], [HOUR, 3], [HOUR, 6], [HOUR, 12], [DAY, 1], [DAY, 2], [DAY, 7], [DAY, 14], ['month', 1], ['month', 2], ['month', 3], ['month', 6],
    ['year', 1], ['year', 2], ['year', 5], ['year', 10], ['year', 20], ['year', 50], ['year', 100], ['year', 200], ['year', 500], ['year', 1000],
  ];
  const stepLength = ([unit, n]) => (unit === 'month' ? 30.4375 * DAY : unit === 'year' ? 365.25 * DAY : unit) * n;
  // Ticks on calendar boundaries: { values, unit } for at most about `count` of them.
  function dateTicks(lo, hi, count, dtick) {
    let step = null;
    if (dtick != null) {
      const m = /^M(\d+)$/.exec(String(dtick));
      if (m) step = +m[1] % 12 === 0 ? ['year', +m[1] / 12] : ['month', +m[1]];
      else if (+dtick > 0) step = +dtick % DAY === 0 ? [DAY, +dtick / DAY] : +dtick % HOUR === 0 ? [HOUR, +dtick / HOUR] : +dtick % MINUTE === 0 ? [MINUTE, +dtick / MINUTE] : [SECOND, +dtick / SECOND];
    }
    if (!step) step = DATE_STEPS.find(s => (hi - lo) / stepLength(s) <= Math.max(1, count)) || DATE_STEPS[DATE_STEPS.length - 1];
    const [unit, n] = step, values = [];
    if ((hi - lo) / stepLength(step) > 400) return { values, unit };
    if (unit === 'month' || unit === 'year') {
      const d = new Date(lo), months = unit === 'year' ? 12 * n : n;
      let index = d.getUTCFullYear() * 12 + (unit === 'year' ? 0 : d.getUTCMonth());
      index = Math.floor(index / months) * months;
      for (let k = 0; k < 500; k++, index += months) {
        const ms = Date.UTC(Math.floor(index / 12), index % 12, 1);
        if (ms > hi) break;
        if (ms >= lo) values.push(ms);
      }
    } else {
      // Weeks start on Mondays (the epoch was a Thursday).
      const size = unit * n, offset = unit === DAY && n % 7 === 0 ? 4 * DAY : 0;
      for (let ms = Math.ceil((lo - offset) / size) * size + offset; ms <= hi; ms += size) values.push(ms);
    }
    return { values, unit };
  }
  // How date ticks of a unit read, and the line under the first of each year or day.
  function dateTickFormats(unit, span) {
    if (unit === 'year') return [timeFormat('%Y'), null];
    if (unit === 'month') return [timeFormat('%b'), timeFormat('%Y')];
    if (unit === DAY) return [timeFormat('%b %-d'), timeFormat('%Y')];
    if (unit === HOUR || unit === MINUTE) return [timeFormat('%H:%M'), span > DAY * 0.9 ? timeFormat('%b %-d') : null];
    return [timeFormat('%H:%M:%S'), span > DAY * 0.9 ? timeFormat('%b %-d') : null];
  }

  // ---------- colours: what charting code writes, in the palette ----------
  const CSS_NAMES = {
    red: 'red', crimson: 'red', firebrick: 'red', darkred: 'red', indianred: 'red', tomato: 'red', orangered: 'red', salmon: 'red', maroon: 'red',
    orange: 'orange', darkorange: 'orange', coral: 'orange', sandybrown: 'orange', chocolate: 'orange', peru: 'orange', brown: 'orange',
    gold: 'yellow', yellow: 'yellow', khaki: 'yellow', goldenrod: 'yellow',
    green: 'green', lime: 'green', limegreen: 'green', olive: 'green', forestgreen: 'green', seagreen: 'green', mediumseagreen: 'green', darkgreen: 'green', lightgreen: 'green',
    teal: 'cyan', aqua: 'cyan', cyan: 'cyan', turquoise: 'cyan', skyblue: 'cyan', lightblue: 'cyan', deepskyblue: 'cyan', cadetblue: 'cyan',
    blue: 'blue', navy: 'blue', royalblue: 'blue', steelblue: 'blue', dodgerblue: 'blue', cornflowerblue: 'blue', darkblue: 'blue', midnightblue: 'blue', slateblue: 'blue',
    purple: 'violet', indigo: 'violet', violet: 'violet', rebeccapurple: 'violet', mediumpurple: 'violet', darkviolet: 'violet', orchid: 'violet', plum: 'violet',
    magenta: 'pink', fuchsia: 'pink', hotpink: 'pink', pink: 'pink', deeppink: 'pink',
    black: 'ink', white: 'ink', gray: 'muted', grey: 'muted', darkgray: 'muted', darkgrey: 'muted', dimgray: 'muted', slategray: 'muted', lightgray: 'faint', lightgrey: 'faint', silver: 'faint', gainsboro: 'faint',
    transparent: 'none', none: 'none',
  };
  function nearestHue(h) {
    const hues = { red: 2, orange: 30, yellow: 52, green: 130, cyan: 185, blue: 220, violet: 270, pink: 325 };
    let best = 'blue', d = 999;
    for (const name of Object.keys(hues)) { const x = Math.min(Math.abs(h - hues[name]), 360 - Math.abs(h - hues[name])); if (x < d) { d = x; best = name; } }
    return best;
  }
  const withAlpha = (name, a) => a == null || !(a < 0.995) || name === 'none' ? name : a <= 0.005 ? 'none' : `${name}/${Math.round(clamp(a, 0, 1) * 100)}`;
  /**
   * A colour as charting code writes it (a palette colour, #hex, rgb(), hsl() or a CSS name) as the
   * palette's nearest: the theme decides the colours, so code copied from Plotly or Chart.js
   * examples still draws in them. A colour a scale gave (`issued`) stays itself. null when it's no colour.
   */
  function chartColour(c, issued) {
    if (c == null || typeof c !== 'string') return null;
    const raw = c.trim(), v = raw.toLowerCase();
    if (COLOUR_SET.has(v)) return v;
    const slash = v.indexOf('/'), name = slash < 0 ? v : v.slice(0, slash);
    if (issued && issued.has(name)) return v;
    const shade = /^([a-z]+)-(\d+)$/.exec(name);
    if ((COLOUR_SET.has(name) || (shade && HUE_SET.has(shade[1]) && SHADE_SET.has(shade[2]))) && (slash < 0 || /^\d+(\.\d+)?$/.test(v.slice(slash + 1)))) return v;
    if (CSS_NAMES[v]) return CSS_NAMES[v];
    let r, g, b, a = null, m;
    if ((m = /^#([0-9a-f]{3,8})$/.exec(v))) {
      const short = m[1].length <= 4, h = short ? m[1].split('').map(x => x + x).join('') : m[1];
      if (h.length !== 6 && h.length !== 8) return null;
      [r, g, b] = [0, 2, 4].map(i => parseInt(h.slice(i, i + 2), 16) / 255);
      if (h.length === 8) a = parseInt(h.slice(6, 8), 16) / 255;
    } else if ((m = /^rgba?\(([^)]+)\)$/.exec(v))) {
      const parts = m[1].split(/[\s,/]+/).filter(Boolean);
      [r, g, b] = parts.slice(0, 3).map(x => x.endsWith('%') ? parseFloat(x) / 100 : parseFloat(x) / 255);
      if (parts[3] != null) a = parts[3].endsWith('%') ? parseFloat(parts[3]) / 100 : parseFloat(parts[3]);
    } else if ((m = /^hsla?\(([^)]+)\)$/.exec(v))) {
      const parts = m[1].split(/[\s,/]+/).filter(Boolean), sat = parseFloat(parts[1]), light = parseFloat(parts[2]);
      if (parts[3] != null) a = parts[3].endsWith('%') ? parseFloat(parts[3]) / 100 : parseFloat(parts[3]);
      if (sat < 12) return withAlpha(light > 60 ? 'ink' : 'muted', a);
      return withAlpha(nearestHue(parseFloat(parts[0])), a);
    } else return null;
    if (![r, g, b].every(x => x === x)) return null;
    const max = Math.max(r, g, b), min = Math.min(r, g, b);
    if (max - min < 0.12) return withAlpha(max > 0.6 || max < 0.2 ? 'ink' : 'muted', a);
    const h = max === r ? (g - b) / (max - min) : max === g ? 2 + (b - r) / (max - min) : 4 + (r - g) / (max - min);
    return withAlpha(nearestHue((h * 60 + 360) % 360), a);
  }
  // A colour at `percent` of its own opacity, as the format writes it.
  function tint(c, percent) {
    if (c === 'none' || c == null) return 'none';
    if (c.endsWith('-soft')) { c = c.slice(0, -5) + '/16'; }
    const slash = c.indexOf('/');
    if (slash < 0) return `${c}/${percent}`;
    return `${c.slice(0, slash)}/${Math.round(+c.slice(slash + 1) * percent) / 100}`;
  }
  // Plotly's colorscale names the format's scales don't have, as the nearest that it does (or stops between palette colours).
  const SCALE_ALIASES = {
    hot: 'Inferno', blackbody: 'Inferno', electric: 'Plasma', jet: 'Turbo', rainbow: 'Turbo', portland: 'Spectral', picnic: 'RdBu', bluered: [[0, 'blue'], [1, 'red']], earth: 'Cividis',
    ylgnbu: 'Viridis', ylorrd: [[0, 'bg'], [0.5, 'yellow'], [1, 'red']], ylorbr: [[0, 'bg'], [0.5, 'yellow'], [1, 'orange']], oranges: [[0, 'bg'], [1, 'orange']], purples: [[0, 'bg'], [1, 'violet']],
    rdylgn: [[0, 'red'], [0.5, 'yellow'], [1, 'green']], rdylbu: [[0, 'red'], [0.5, 'yellow'], [1, 'blue']], bugn: [[0, 'bg'], [1, 'green']], bupu: [[0, 'bg'], [1, 'violet']], gnbu: [[0, 'bg'], [1, 'cyan']],
    purd: [[0, 'bg'], [1, 'pink']], rdpu: [[0, 'bg'], [1, 'pink']], orrd: [[0, 'bg'], [1, 'red']], teal: [[0, 'bg'], [1, 'cyan']], mint: [[0, 'bg'], [1, 'green']], brbg: [[0, 'orange'], [0.5, 'bg'], [1, 'cyan']],
    prgn: [[0, 'violet'], [0.5, 'bg'], [1, 'green']], puor: [[0, 'orange'], [0.5, 'bg'], [1, 'violet']], rdgy: [[0, 'red'], [0.5, 'bg'], [1, 'muted']], balance: 'RdBu', icefire: 'RdBu', thermal: 'Inferno', ice: 'Blues', greys: 'Greys', grays: 'Greys', gray: 'Greys',
  };

  // ---------- statistics ----------
  function finite(values) {
    const out = [];
    for (const v of values || []) { const n = toNum(v); if (isFinite(n)) out.push(n); }
    return out;
  }
  const median = a => { const n = a.length; return n ? (n % 2 ? a[(n - 1) / 2] : (a[n / 2 - 1] + a[n / 2]) / 2) : NaN; };
  // A quantile of sorted values. 'linear' is Plotly's default (the value at n·p − 0.5, interpolated); 'exclusive' and 'inclusive' take the medians of the halves.
  function quantile(sorted, p, method) {
    const n = sorted.length;
    if (!n) return NaN;
    if ((method === 'exclusive' || method === 'inclusive') && p !== 0.5) {
      const half = method === 'exclusive' ? Math.floor(n / 2) : Math.ceil(n / 2);
      return median(p < 0.5 ? sorted.slice(0, half) : sorted.slice(n - half));
    }
    const i = clamp(n * p - 0.5, 0, n - 1), k = Math.floor(i);
    return sorted[k] + (sorted[Math.min(n - 1, k + 1)] - sorted[k]) * (i - k);
  }
  // A box plot's numbers: quartiles, the fences (the furthest values within 1.5 IQR of the box) and what lies past them.
  function boxStats(values, method) {
    const s = finite(values).sort((a, b) => a - b), n = s.length;
    if (!n) return null;
    const q1 = quantile(s, 0.25, method), med = quantile(s, 0.5, method), q3 = quantile(s, 0.75, method), iqr = q3 - q1;
    const mean = sum(s) / n, sd = Math.sqrt(sum(s.map(v => (v - mean) * (v - mean))) / n);
    let lf = s[0], uf = s[n - 1];
    for (const v of s) if (v >= q1 - 1.5 * iqr) { lf = v; break; }
    for (let i = n - 1; i >= 0; i--) if (s[i] <= q3 + 1.5 * iqr) { uf = s[i]; break; }
    lf = Math.min(lf, q1); uf = Math.max(uf, q3);
    return { n, sorted: s, min: s[0], max: s[n - 1], q1, med, q3, lf, uf, mean, sd, outliers: s.filter(v => v < lf || v > uf) };
  }
  // A Gaussian kernel density of sorted values at `count` points from lo to hi: [[value, density], …].
  function density(sorted, bandwidth, lo, hi, count) {
    const out = [], n = sorted.length, k = 1 / (n * bandwidth * Math.sqrt(2 * Math.PI));
    for (let i = 0; i < count; i++) {
      const v = lo + (hi - lo) * i / (count - 1);
      let d = 0;
      for (const x of sorted) { const u = (v - x) / bandwidth; if (u > -5 && u < 5) d += Math.exp(-0.5 * u * u); }
      out.push([v, d * k]);
    }
    return out;
  }
  // Silverman's rule of thumb.
  function silverman(st) {
    const spread = Math.min(st.sd, (st.q3 - st.q1) / 1.349) || st.sd || (st.max - st.min) / 4 || 1;
    return 1.06 * spread * Math.pow(st.n, -0.2);
  }
  // A jitter that is the same every draw: a hash of the point's place in its series, in [−0.5, 0.5).
  const jitterAt = i => { let x = (i + 1) * 2654435761 % 4294967296; x ^= x >>> 15; x = x * 2246822519 % 4294967296; x ^= x >>> 13; return (x >>> 0) / 4294967296 - 0.5; };

  // Bins for a histogram: { start, size, count }, from Plotly's xbins or about `wanted` round bins over the values.
  function binsFor(values, wanted, given, isDate) {
    let lo = Infinity, hi = -Infinity, whole = true;
    for (const v of values) { if (v < lo) lo = v; if (v > hi) hi = v; if (whole && v !== Math.round(v)) whole = false; }
    if (lo === Infinity) return { start: 0, size: 1, count: 0 };
    const g = given || {};
    let size = +g.size > 0 ? +g.size : null, start = g.start != null ? g.start : null, end = g.end != null ? g.end : null;
    if (size == null) {
      const n = values.length, mean = sum(values) / n, sd = Math.sqrt(sum(values.map(v => (v - mean) * (v - mean))) / n);
      let raw = hi > lo ? Math.max(2 * sd / Math.pow(n, 0.4), (hi - lo) / 60) : 1;
      if (wanted > 0) raw = Math.max(raw, (hi - lo) / wanted);
      if (isDate) { const s = DATE_STEPS.filter(x => typeof x[0] === 'number' || x[0] === 'month').map(stepLength).find(x => x >= raw); size = s || niceStep(raw / (365.25 * DAY), [1, 2, 5, 10]) * 365.25 * DAY; }
      else { size = niceStep(raw, [1, 2, 5, 10]); if (whole && size < 1) size = 1; }
      if (wanted > 0) while ((hi - lo) / size > wanted) size = isDate ? size * 2 : niceStep(size * 1.01, [1, 2, 5, 10]) > size ? niceStep(size * 1.01, [1, 2, 5, 10]) : size * 2;
    }
    if (start == null) {
      start = Math.floor(lo / size + 1e-9) * size;
      // Whole numbers sit in the middle of their bins, as Plotly puts them.
      if (!isDate && whole && Number.isInteger(size)) start -= 0.5;
      if (start > lo) start -= size;
    }
    if (end == null) end = hi;
    const count = clamp(Math.floor((end - start) / size + 1e-9) + (given && given.end != null && Math.abs((end - start) / size - Math.round((end - start) / size)) < 1e-9 ? 0 : 1), 1, 5000);
    return { start, size, count };
  }
  const binOf = (v, bins) => { let k = Math.floor((v - bins.start) / bins.size + 1e-9); if (k === bins.count && Math.abs(v - (bins.start + bins.count * bins.size)) < bins.size * 1e-9) k--; return k >= 0 && k < bins.count ? k : -1; };

  /**
   * Marching squares over a grid z[row][column] at one level. Gives the region at or above the
   * level as closed loops, and the level's lines, both in grid coordinates ([column, row],
   * fractions between samples). Cells' pieces are joined by cancelling the edges they share, so a
   * region is one outline, not a patchwork with seams; cells wholly above the level only add the
   * sides they share with a cell that isn't, so the work is the outline's, not the area's.
   */
  function contourLevel(z, rows, cols, level) {
    const total = rows * cols, flag = new Uint8Array(total);   // 0 below, 1 at or above, 2 no value
    for (let r = 0; r < rows; r++) { const row = z[r]; for (let c = 0; c < cols; c++) { const v = row[c]; flag[r * cols + c] = typeof v === 'number' && v === v ? (v >= level ? 1 : 0) : 2; } }
    // A cell by its top-left sample: 0 nothing of it above (or a sample missing), 1 partly above, 2 wholly above.
    const across = cols - 1, kind = new Uint8Array(Math.max(0, (rows - 1) * across));
    for (let r = 0; r + 1 < rows; r++) for (let c = 0; c < across; c++) {
      const i = r * cols + c, a = flag[i], b = flag[i + 1], d = flag[i + cols], e = flag[i + cols + 1];
      kind[r * across + c] = a === 2 || b === 2 || d === 2 || e === 2 ? 0 : a + b + d + e === 4 ? 2 : a + b + d + e ? 1 : 0;
    }
    const kindAt = (r, c) => r < 0 || c < 0 || r >= rows - 1 || c >= across ? 0 : kind[r * across + c];
    // Points are numbered: a sample by its place, a crossing by the edge it lies on (from its lower sample, across or down).
    const points = new Map(), space = total * 3;
    const corner = (r, c) => { const k = r * cols + c; if (!points.has(k)) points.set(k, [c, r]); return k; };
    const cross = (r1, c1, r2, c2) => {
      if (r2 < r1 || (r2 === r1 && c2 < c1)) { const tr = r1, tc = c1; r1 = r2; c1 = c2; r2 = tr; c2 = tc; }
      const k = total + (r1 * cols + c1) * 2 + (r2 === r1 ? 0 : 1);
      if (!points.has(k)) { const a = z[r1][c1], b = z[r2][c2], t = clamp((level - a) / (b - a), 0, 1); points.set(k, [c1 + (c2 - c1) * t, r1 + (r2 - r1) * t]); }
      return k;
    };
    const edges = new Map(), segments = [];
    const edge = (a, b) => {
      if (a === b) return;
      const back = b * space + a, n = edges.get(back);
      if (n) { if (n > 1) edges.set(back, n - 1); else edges.delete(back); }
      else { const k = a * space + b; edges.set(k, (edges.get(k) || 0) + 1); }
    };
    for (let r = 0; r + 1 < rows; r++) for (let c = 0; c < across; c++) {
      const what = kind[r * across + c];
      if (!what) continue;
      if (what === 2) {
        if (kindAt(r - 1, c) !== 2) edge(corner(r, c), corner(r, c + 1));
        if (kindAt(r, c + 1) !== 2) edge(corner(r, c + 1), corner(r + 1, c + 1));
        if (kindAt(r + 1, c) !== 2) edge(corner(r + 1, c + 1), corner(r + 1, c));
        if (kindAt(r, c - 1) !== 2) edge(corner(r + 1, c), corner(r, c));
        continue;
      }
      const ring = [[r, c], [r, c + 1], [r + 1, c + 1], [r + 1, c]], poly = [];
      for (let i = 0; i < 4; i++) {
        const [ra, ca] = ring[i], [rb, cb] = ring[(i + 1) % 4], a = flag[ra * cols + ca] === 1, b = flag[rb * cols + cb] === 1;
        if (a) poly.push([corner(ra, ca), false]);
        if (a !== b) poly.push([cross(ra, ca, rb, cb), true]);
      }
      for (let i = 0; i < poly.length; i++) {
        const p = poly[i], q = poly[(i + 1) % poly.length];
        edge(p[0], q[0]);
        // A piece's side between two crossings is the level's line through the cell.
        if (p[1] && q[1]) segments.push([p[0], q[0]]);
      }
    }
    const chain = (pairs, closedOnly) => {
      const next = new Map();
      for (const [a, b] of pairs) { const to = next.get(a); if (to) to.push(b); else next.set(a, [b]); }
      const out = [];
      const walk = first => {
        const line = [first];
        let cur = first;
        for (;;) {
          const tos = next.get(cur);
          if (!tos || !tos.length) break;
          cur = tos.pop();
          line.push(cur);
          if (cur === first) break;
        }
        return line;
      };
      // Open lines first (from points nothing leads to), then the loops left over.
      if (!closedOnly) {
        const ends = new Set();
        for (const [, b] of pairs) ends.add(b);
        for (const s of [...next.keys()]) if (!ends.has(s)) while (next.get(s).length) out.push(walk(s));
      }
      for (const s of next.keys()) while (next.get(s).length) out.push(walk(s));
      return out.filter(l => l.length > 1).map(l => l.map(k => points.get(k)));
    };
    const pairs = [];
    for (const [k, n] of edges) { const a = Math.floor(k / space), b = k - a * space; for (let i = 0; i < n; i++) pairs.push([a, b]); }
    return { loops: chain(pairs, true), lines: chain(segments, false) };
  }

  // ---------- what a chart draws with ----------
  const SIZE = { tick: 11, label: 12, title: 14, value: 11 };
  const SYMBOLS = ['circle', 'square', 'diamond', 'cross', 'x', 'triangle-up', 'triangle-down', 'triangle-left', 'triangle-right', 'star', 'hexagon'];
  // Plotly's symbol numbers, as far as the names above go.
  const SYMBOL_NUMBERS = { 0: 'circle', 1: 'square', 2: 'diamond', 3: 'cross', 4: 'x', 5: 'triangle-up', 6: 'triangle-down', 7: 'triangle-left', 8: 'triangle-right', 17: 'star', 14: 'hexagon' };
  const PLOTLY_DASH = { solid: null, dot: '2 4', dash: '8 5', longdash: '14 6', dashdot: '8 4 2 4', longdashdot: '14 5 2 5' };
  const dashOf = d => d == null ? null : isList(d) ? (d.length ? Array.from(d).join(' ') : null) : PLOTLY_DASH[d] !== undefined ? PLOTLY_DASH[d] : /\d/.test(String(d)) ? String(d).replace(/px/g, '').replace(/,/g, ' ') : null;

  function makeEnv(f, kit, state) {
    const widths = new Map(), contrast = new Map();
    const W = f.width, H = f.height;
    const env = {
      f, kit, state, W, H, box: [0, 0, W, H],
      // A marker's radius when a page gives none, by the drawing's size.
      dot: clamp(Math.min(W, H) / 75, 2.5, 4),
      small: W < 420 || H < 240,
      width(text, size, weight) {
        const k = (size || SIZE.tick) + '|' + (weight || '') + '|' + text;
        let w = widths.get(k);
        if (w === undefined) { w = kit.measure(String(text), weight ? { 'font-size': size || SIZE.tick, 'font-weight': weight } : { 'font-size': size || SIZE.tick }).width; widths.set(k, w); }
        return w;
      },
      // Text cut to a width, with an ellipsis.
      fit(text, max, size, weight) {
        text = String(text);
        if (env.width(text, size, weight) <= max) return text;
        let lo = 0, hi = text.length;
        while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (env.width(text.slice(0, mid).trimEnd() + '…', size, weight) <= max) lo = mid; else hi = mid - 1; }
        return lo > 0 ? text.slice(0, lo).trimEnd() + '…' : '';
      },
      // Words wrapped to at most `lines` lines of `max` width; null when they can't be.
      wrap(text, max, size, lines) {
        const words = String(text).split(/\s+/).filter(Boolean), out = [];
        let line = '';
        for (const w of words) {
          if (line && env.width(line + ' ' + w, size) > max) { out.push(line); line = w; } else line = line ? line + ' ' + w : w;
        }
        if (line) out.push(line);
        return out.length <= lines && out.every(l => env.width(l, size) <= max) ? out : null;
      },
      text(x, y, content, size, fill, anchor, weight) {
        const s = { 'font-size': size || SIZE.tick, fill: fill || 'muted' };
        if (anchor && anchor !== 'start') s['text-anchor'] = anchor;
        if (weight) s['font-weight'] = weight;
        return f.text(r1(x), r1(y), String(content), s);
      },
      colour: (c, fallback) => chartColour(c, state.issued) || fallback,
      // Ink or the background, whichever reads on a fill (over the figure's card).
      onFill(c) {
        let hit = contrast.get(c);
        if (hit) return hit;
        const lum = v => { const l = x => x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4); return 0.2126 * l(v[0]) + 0.7152 * l(v[1]) + 0.0722 * l(v[2]); };
        const rgb = c === 'none' ? null : kit.rgb(c), card = kit.rgb('card'), ink = kit.rgb('ink'), bg = kit.rgb('bg');
        const a = rgb ? rgb[3] : 0, over = rgb ? [0, 1, 2].map(i => rgb[i] * a + card[i] * (1 - a)) : card;
        const L = lum(over), ratio = other => { const o = lum(other); return (Math.max(L, o) + 0.05) / (Math.min(L, o) + 0.05); };
        hit = ratio(ink) >= ratio(bg) ? 'ink' : 'bg';
        contrast.set(c, hit);
        return hit;
      },
      // A colour for words on the figure's card: the colour itself where it reads there (3:1 or more), else ink
      // (a scale's dark end on a dark page, its pale end on a light one).
      readable(c) {
        const rgb = c == null || c === 'none' ? null : kit.rgb(c);
        if (!rgb) return 'ink';
        const lum = v => { const l = x => x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4); return 0.2126 * l(v[0]) + 0.7152 * l(v[1]) + 0.0722 * l(v[2]); };
        const card = kit.rgb('card'), a = rgb[3], over = [0, 1, 2].map(i => rgb[i] * a + card[i] * (1 - a)), p = lum(over), q = lum(card);
        return (Math.max(p, q) + 0.05) / (Math.min(p, q) + 0.05) >= 3 ? c : 'ink';
      },
      // A colour scale from Plotly's `colorscale` (a name or stops) over [lo, hi].
      scale(spec, lo, hi, reversed, fallback, marks) {
        let s = spec == null ? fallback || 'Viridis' : spec;
        if (typeof s === 'string') {
          const known = Core.SCALES.find(n => n.toLowerCase() === s.toLowerCase()), alias = SCALE_ALIASES[s.toLowerCase()];
          if (!known && !alias) { kit.problem(`colorscale "${s}" isn't one the charts have (they have ${Core.SCALES.join(', ')}, or stops as [[0, 'blue'], [1, 'red']]): drawn in ${fallback || 'Viridis'}`); s = fallback || 'Viridis'; }
          else s = known || alias;
        } else if (isList(s) && s.length >= 2) {
          const pairs = s.every(isList) ? s.map(p => [toNum(p[0]), p[1]]) : s.map((c, i) => [i / (s.length - 1), c]);
          s = pairs.map(([t, c]) => {
            let name = chartColour(c, state.issued);
            // In a scale, white and black are the low end: the page's background.
            if (name === 'ink' && !COLOUR_SET.has(String(c).trim().toLowerCase())) name = 'bg';
            return [t, name || 'muted'];
          });
        } else { kit.problem(`a colorscale is a name (${Core.SCALES.join(', ')}) or stops as [[0, 'blue'], [1, 'red']]`); s = fallback || 'Viridis'; }
        if (!(hi > lo)) { const m = isFinite(lo) ? lo : 0; lo = m - 0.5; hi = m + 0.5; }
        // A scale that starts at the page's background would hide its lowest marks: they start a little way up it.
        const fades = typeof s === 'string' ? ['Blues', 'Greens', 'Reds', 'Greys'].includes(s) : s[0][1] === 'bg';
        if (marks && fades) { if (reversed) hi += (hi - lo) * 0.3; else lo -= (hi - lo) * 0.3; }
        return f.scale(s, reversed ? [hi, lo] : [lo, hi]);
      },
      tips: [], regions: [],
    };
    return env;
  }

  // One marker, by Plotly's symbol names.
  function drawMarker(env, symbol, x, y, r, fill, stroke, strokeWidth, opacity) {
    const f = env.f;
    let name = typeof symbol === 'number' ? (SYMBOL_NUMBERS[symbol % 100] || 'circle') + (symbol >= 100 && symbol < 200 ? '-open' : '') : String(symbol || 'circle');
    const open = /-open/.test(name);
    name = name.replace(/-open|-dot/g, '');
    if (!SYMBOLS.includes(name) && name !== 'line-ew' && name !== 'line-ns') {
      env.kit.problem(`marker.symbol "${symbol}" isn't one the charts draw (${SYMBOLS.join(', ')}, each with -open): drawn as a circle`);
      name = 'circle';
    }
    const s = open ? { fill: 'none', stroke: fill, 'stroke-width': Math.max(1.5, strokeWidth || 0) } : { fill, stroke: stroke || 'none' };
    if (!open && stroke && stroke !== 'none') s['stroke-width'] = strokeWidth || 1;
    if (opacity != null && opacity < 1) s.opacity = opacity;
    x = r1(x); y = r1(y);
    const poly = pts => f.polygon(pts.map(([dx, dy]) => [r1(x + dx * r), r1(y + dy * r)]), s);
    switch (name) {
      case 'square': return f.rect(r1(x - r * 0.9), r1(y - r * 0.9), r1(r * 1.8), r1(r * 1.8), Object.assign({ rx: 0 }, s));
      case 'diamond': return poly([[0, -1.3], [1.3, 0], [0, 1.3], [-1.3, 0]]);
      case 'cross': return poly([[-0.4, -1.2], [0.4, -1.2], [0.4, -0.4], [1.2, -0.4], [1.2, 0.4], [0.4, 0.4], [0.4, 1.2], [-0.4, 1.2], [-0.4, 0.4], [-1.2, 0.4], [-1.2, -0.4], [-0.4, -0.4]]);
      case 'x': return poly([[0, -0.55], [0.6, -1.15], [1.15, -0.6], [0.55, 0], [1.15, 0.6], [0.6, 1.15], [0, 0.55], [-0.6, 1.15], [-1.15, 0.6], [-0.55, 0], [-1.15, -0.6], [-0.6, -1.15]]);
      case 'triangle-up': return poly([[0, -1.2], [1.15, 0.85], [-1.15, 0.85]]);
      case 'triangle-down': return poly([[0, 1.2], [1.15, -0.85], [-1.15, -0.85]]);
      case 'triangle-left': return poly([[-1.2, 0], [0.85, -1.15], [0.85, 1.15]]);
      case 'triangle-right': return poly([[1.2, 0], [-0.85, -1.15], [-0.85, 1.15]]);
      case 'star': return poly(Array.from({ length: 10 }, (_, i) => { const a = -Math.PI / 2 + i * Math.PI / 5, k = i % 2 ? 0.6 : 1.4; return [Math.cos(a) * k, Math.sin(a) * k]; }));
      case 'hexagon': return poly(Array.from({ length: 6 }, (_, i) => { const a = Math.PI / 6 + i * Math.PI / 3; return [Math.cos(a) * 1.15, Math.sin(a) * 1.15]; }));
      case 'line-ew': return f.line(r1(x - r * 1.3), y, r1(x + r * 1.3), y, { stroke: fill, 'stroke-width': 2 });
      case 'line-ns': return f.line(x, r1(y - r * 1.3), x, r1(y + r * 1.3), { stroke: fill, 'stroke-width': 2 });
      default: return f.circle(x, y, r1(r), s);
    }
  }

  // Path data through points, by Plotly's line.shape. `join` continues a path (a fill's other edge) instead of starting one.
  function pathThrough(pts, shape, smoothing, join) {
    if (!pts.length) return '';
    const p = (x, y) => r1(x) + ',' + r1(y);
    let d = (join ? 'L' : 'M') + p(pts[0][0], pts[0][1]);
    for (let i = 1; i < pts.length; i++) {
      const [x0, y0] = pts[i - 1], [x1, y1] = pts[i];
      if (shape === 'hv') d += 'L' + p(x1, y0) + 'L' + p(x1, y1);
      else if (shape === 'vh') d += 'L' + p(x0, y1) + 'L' + p(x1, y1);
      else if (shape === 'hvh') { const m = (x0 + x1) / 2; d += 'L' + p(m, y0) + 'L' + p(m, y1) + 'L' + p(x1, y1); }
      else if (shape === 'vhv') { const m = (y0 + y1) / 2; d += 'L' + p(x0, m) + 'L' + p(x1, m) + 'L' + p(x1, y1); }
      else if (shape === 'spline' && pts.length > 2) {
        // A Catmull–Rom spline as cubic Béziers; `smoothing` (Plotly's 0 to 1.3) scales the tangents.
        const k = clamp(smoothing == null ? 1 : +smoothing, 0, 1.3) / 6, a = pts[Math.max(0, i - 2)], b = pts[Math.min(pts.length - 1, i + 1)];
        d += 'C' + p(x0 + (x1 - a[0]) * k, y0 + (y1 - a[1]) * k) + ' ' + p(x1 - (b[0] - x0) * k, y1 - (b[1] - y0) * k) + ' ' + p(x1, y1);
      } else d += 'L' + p(x1, y1);
    }
    return d;
  }
  // An annular sector (a pie's slice, a sunburst's cell, a polar bar) as path data; angles in radians, clockwise on screen from the positive x axis.
  function sectorPath(cx, cy, r0, r1_, a0, a1) {
    const pt = (r, a) => r2(cx + r * Math.cos(a)) + ',' + r2(cy + r * Math.sin(a));
    if (Math.abs(a1 - a0) >= 2 * Math.PI - 1e-6) {
      const ring = r => `M${pt(r, 0)}A${r2(r)},${r2(r)} 0 1 1 ${pt(r, Math.PI)}A${r2(r)},${r2(r)} 0 1 1 ${pt(r, 0)}Z`;
      return ring(r1_) + (r0 > 0.01 ? ring(r0) : '');
    }
    const large = Math.abs(a1 - a0) > Math.PI ? 1 : 0, sweep = a1 > a0 ? 1 : 0;
    if (r0 <= 0.01) return `M${r2(cx)},${r2(cy)}L${pt(r1_, a0)}A${r2(r1_)},${r2(r1_)} 0 ${large} ${sweep} ${pt(r1_, a1)}Z`;
    return `M${pt(r0, a0)}L${pt(r1_, a0)}A${r2(r1_)},${r2(r1_)} 0 ${large} ${sweep} ${pt(r1_, a1)}L${pt(r0, a1)}A${r2(r0)},${r2(r0)} 0 ${large} ${1 - sweep} ${pt(r0, a0)}Z`;
  }
  // Whether a point is in a sector (for hover).
  function inSector(x, y, cx, cy, r0, r1_, a0, a1) {
    const d = Math.hypot(x - cx, y - cy);
    if (d < r0 || d > r1_) return false;
    const lo = Math.min(a0, a1), span = Math.abs(a1 - a0);
    if (span >= 2 * Math.PI - 1e-6) return true;
    let a = Math.atan2(y - cy, x - cx) - lo;
    a = ((a % (2 * Math.PI)) + 2 * Math.PI) % (2 * Math.PI);
    return a <= span;
  }

  // Plotly's text templates: %{x}, %{y:.2f}, %{customdata[0]}, with <br> and <extra> as Plotly reads them.
  function fillTemplate(template, vars) {
    return String(template).replace(/<extra>[\s\S]*?<\/extra>/g, '').replace(/%\{([^}:]+)(?::([^}]*))?\}/g, (all, key, spec) => {
      let v = vars;
      for (const part of key.trim().replace(/\[(\w+)\]/g, '.$1').split('.')) v = v == null ? undefined : v[part];
      if (v == null) return '';
      if (spec) {
        const number = d3format(spec);
        if (number && typeof v === 'number') return number(v);
        if (/%[-_0]?[a-zA-Z]/.test(spec)) { const ms = parseDate(v); if (ms === ms) return timeFormat(spec)(ms); }
        if (number && isFinite(toNum(v))) return number(toNum(v));
      }
      // A share reads as a percentage, as Plotly prints %{percent}.
      if (typeof v === 'number' && /^percent/i.test(key.trim())) return d3format(v > 0 && v < 0.1 ? '.1~%' : '.0%')(v);
      return typeof v === 'number' ? plainNumber(v) : String(v);
    });
  }

  // ---------- axes ----------
  const AXIS_TYPES = ['linear', 'log', 'date', 'category'];
  function makeAxis(P, id) {
    const letter = id[0], lay = P.layout[letter + 'axis' + id.slice(1)], env = P.env;
    const ax = {
      id, letter, lay: isObj(lay) ? lay : {}, name: letter + 'axis' + id.slice(1), type: null, raw: [], cats: new Map(), labels: [], frozen: false,
      ext: [], range: [0, 1], p0: 0, p1: 1, ticks: [], band: { size: 0, rotate: 0, width: 0 }, panels: [], home: null, base: null, side: null, positional: false, hidden: false, discrete: false,
    };
    // A value as the page wrote it, as the axis's own number: itself, its log, its milliseconds, or its category's index.
    ax.d2c = v => {
      if (ax.type === 'category') {
        if (v == null) return NaN;
        const k = String(v);
        let i = ax.cats.get(k);
        if (i === undefined) {
          if (ax.frozen) return typeof v === 'number' ? v : NaN;
          i = ax.labels.length; ax.cats.set(k, i); ax.labels.push(k);
        }
        return i;
      }
      if (ax.type === 'date') { const ms = parseDate(v); if (ms % DAY) ax.subday = true; return ms; }
      const n = toNum(v);
      return ax.type === 'log' ? (n > 0 ? Math.log10(n) : NaN) : n;
    };
    ax.c2p = c => ax.p0 + (c - ax.range[0]) / (ax.range[1] - ax.range[0]) * (ax.p1 - ax.p0);
    ax.p2c = p => ax.range[0] + (p - ax.p0) / (ax.p1 - ax.p0) * (ax.range[1] - ax.range[0]);
    ax.d2p = v => ax.c2p(ax.d2c(v));
    // A place on the axis back as a value: a number, a date's milliseconds, a category's (fractional) index.
    ax.p2d = p => { const c = ax.p2c(p); return ax.type === 'log' ? Math.pow(10, c) : c; };
    // The axis's number as text, for tooltips and value labels.
    ax.say = c => {
      if (c == null || c !== c) return '';
      if (ax.type === 'category') return ax.labels[Math.round(c)] != null ? ax.labels[Math.round(c)] : plainNumber(c);
      if (ax.type === 'date') return (ax.sayDate || timeFormat('%b %-d, %Y'))(c);
      const v = ax.type === 'log' ? Math.pow(10, c) : c;
      return (ax.lay.tickprefix || '') + (ax.format ? ax.format(v) : plainNumber(v)) + (ax.lay.ticksuffix || '');
    };
    ax.env = env;
    return ax;
  }
  // The axis's type, as Plotly would take it from the data: numbers are linear, ISO dates a date axis, other strings categories.
  function setAxisType(P, ax) {
    const asked = ax.lay.type;
    if (asked != null && asked !== '-') {
      const type = asked === 'multicategory' ? 'category' : asked;
      if (!AXIS_TYPES.includes(type)) throw new Error(`${ax.name}.type "${asked}" isn't an axis type the charts have (${AXIS_TYPES.join(', ')}; ${TOPIC})`);
      ax.type = type;
    } else {
      let strings = 0, dates = 0, numbers = 0, numeric = 0;
      for (const { values } of ax.raw) for (const v of values) {
        if (v == null || v === '') continue;
        if (typeof v === 'number') numbers++;
        else if (looksLikeDate(v)) dates++;
        else if (typeof v === 'string' && v.trim() !== '' && isFinite(+v)) numeric++;
        else strings++;
      }
      // Numbers with a few written as strings among them are still numbers; strings alone are names, even '2021'.
      if (numeric && !(numbers && !strings && !dates)) strings += numeric;
      ax.type = strings ? 'category' : dates ? (numbers ? 'category' : 'date') : 'linear';
      if (ax.discrete && ax.type === 'linear' && !numbers) ax.type = 'category';
    }
    if (ax.type === 'category') {
      // Categories in the order they first appear, or as categoryorder says.
      const lay = ax.lay, order = lay.categoryorder || (lay.categoryarray ? 'array' : 'trace'), seen = new Map();
      for (const { values, weights } of ax.raw) values.forEach((v, i) => { if (v == null || (typeof v === 'number' && !isFinite(v))) return; const k = String(v), w = weights ? toNum(weights[i]) : NaN; seen.set(k, (seen.get(k) || 0) + (isFinite(w) ? w : 0)); });
      let names = [...seen.keys()];
      const numeric = names.every(n => n !== '' && isFinite(+n));
      const byName = (a, b) => numeric ? +a - +b : a < b ? -1 : a > b ? 1 : 0;
      if (order === 'array') names = [...list(lay.categoryarray).map(String), ...names.filter(n => !list(lay.categoryarray).map(String).includes(n))];
      else if (order === 'category ascending') names.sort(byName);
      else if (order === 'category descending') names.sort((a, b) => byName(b, a));
      else if (order === 'total ascending' || order === 'sum ascending') names.sort((a, b) => seen.get(a) - seen.get(b));
      else if (order === 'total descending' || order === 'sum descending') names.sort((a, b) => seen.get(b) - seen.get(a));
      else if (order !== 'trace') P.env.kit.problem(`${ax.name}.categoryorder "${order}" isn't one the charts read (trace, category ascending, category descending, total ascending, total descending, array)`);
      for (const n of names) ax.d2c(n);
    }
  }
  // A range's end as layout.range writes it (a log axis's is already a power of ten, as Plotly has it).
  function rangeEnd(ax, v) {
    if (v == null) return null;
    if (ax.type === 'log') { const n = toNum(v); return ax.rangeInData ? (n > 0 ? Math.log10(n) : null) : (isFinite(n) ? n : null); }
    if (ax.type === 'category') { const c = typeof v === 'number' ? v : ax.cats.has(String(v)) ? ax.cats.get(String(v)) : toNum(v); return isFinite(c) ? c : null; }
    const c = ax.d2c(v);
    return isFinite(c) ? c : null;
  }
  const tickCount = (ax, length) => {
    const n = toNum(ax.lay.nticks);
    const auto = ax.letter === 'x' ? clamp(Math.round(length / 70), 2, 10) : clamp(Math.round(length / 42), 2, 8);
    return n > 0 ? Math.min(n, ax.letter === 'x' ? Math.max(2, Math.floor(length / 30)) : Math.max(2, Math.floor(length / 14))) : auto;
  };
  /**
   * The axis's range: the page's, or the data's.
   *
   * A value axis ends on round values (`nice`), so its end ticks are its ends. Room for what is
   * drawn at the data's ends is then added by what it is: nothing for a line (`soft`: it may touch
   * the frame; its markers get a step below them, to clear the axis line), a tick's step for marks alone (`airy`: points shouldn't sit
   * on an axis line), and the pixels asked for text, bubbles and bars' labels. An axis lines run
   * across (`tight`, or not `nice`) ends where its data does, plus those pixels.
   */
  function setRange(ax, length, count) {
    const lay = ax.lay;
    let lo = Infinity, hi = -Infinity;
    for (const e of ax.ext) { if (e.lo < lo) lo = e.lo; if (e.hi > hi) hi = e.hi; }
    let a, b;
    ax.rstep = null;
    const cells = ax.type === 'category' && (ax.positional || ax.cells || lo === Infinity || lo === hi);
    if (cells) { a = Math.min(-0.5, lo === Infinity ? 0 : lo); b = Math.max(Math.max(1, ax.labels.length) - 0.5, hi === -Infinity ? 0 : hi); }
    else if (lo === Infinity) { a = ax.type === 'date' ? Date.UTC(2000, 0, 1) : 0; b = ax.type === 'date' ? Date.UTC(2001, 0, 1) : 1; }
    else {
      const zero = ax.ext.some(e => e.zero), tight = ax.ext.some(e => e.tight), nice = ax.ext.some(e => e.nice) && !tight && (ax.type === 'linear' || ax.type === 'log');
      if (lo === hi) {
        if (zero && lo === 0 && ax.type === 'linear') hi = 1;
        else if (zero && ax.type === 'linear') { if (lo > 0) { hi = lo * 1.1; lo = 0; } else { lo = hi * 1.1; hi = 0; } }
        else { const d = ax.type === 'date' ? DAY : ax.type === 'log' ? 0.5 : Math.abs(lo) * 0.1 || 1; lo -= d; hi += d; }
      }
      a = lo; b = hi;
      let step = null;
      if (nice && ax.type === 'linear') {
        const round = () => { a = Math.floor(lo / step + 1e-9) * step; b = Math.ceil(hi / step - 1e-9) * step; if (a === b) b = a + step; };
        step = +lay.dtick > 0 ? +lay.dtick : niceStep((hi - lo) / count);
        round();
        // Rounding outwards can make the range wide enough to want a wider step.
        if (!(+lay.dtick > 0)) { const wider = niceStep((b - a) / (count * 1.5 + 1)); if (wider > step) { step = wider; round(); } }
        ax.rstep = step;
      } else if (nice && hi - lo >= 0.7) { a = Math.floor(lo + 1e-9); b = Math.ceil(hi - 1e-9); if (a === b) b = a + 1; step = 1; }
      const span = b - a;
      let needLo = 0, needHi = 0, airLo = false, airHi = false;
      for (const e of ax.ext) {
        const roomLo = (e.lo - a) / span * length, roomHi = (b - e.hi) / span * length, padLo = e.padLo || 0, padHi = e.padHi || 0;
        // (A line's markers: clear of the axis line under them, unless that line is zero.)
        if (nice && step && e.soft) { if (padLo > roomLo && a !== 0) airLo = true; continue; }
        if (nice && step && e.airy) { if (padLo > roomLo) airLo = true; if (padHi > roomHi) airHi = true; continue; }
        needLo = Math.max(needLo, padLo - roomLo); needHi = Math.max(needHi, padHi - roomHi);
      }
      // Marks alone: a step of air, but not below zero for values that are all above it.
      if (airLo && !(lo >= 0 && a - step < 0 && ax.type === 'linear')) a -= step;
      if (airHi && !(hi <= 0 && b + step > 0 && ax.type === 'linear')) b += step;
      needLo = Math.min(Math.max(0, needLo), length * 0.3); needHi = Math.min(Math.max(0, needHi), length * 0.3);
      if (needLo > 0 || needHi > 0) { const k = (b - a) / Math.max(20, length - needLo - needHi); a -= needLo * k; b += needHi * k; }
      // A bar's baseline stays on the axis.
      if (zero && ax.type === 'linear') { if (lo >= 0) a = 0; if (hi <= 0) b = 0; }
      if (lay.rangemode === 'tozero' && ax.type === 'linear') { a = Math.min(a, 0); b = Math.max(b, 0); }
      if (lay.rangemode === 'nonnegative' && ax.type === 'linear') { a = Math.max(a, 0); b = Math.max(b, a + 1e-9); }
      const softLo = toNum(lay._softMin), softHi = toNum(lay._softMax);
      if (isFinite(softLo)) a = Math.min(a, softLo);
      if (isFinite(softHi)) b = Math.max(b, softHi);
    }
    const given = isList(lay.range) ? lay.range : [];
    const g0 = rangeEnd(ax, given[0]), g1 = rangeEnd(ax, given[1]);
    if (g0 != null && g1 != null) { ax.range = g0 === g1 ? [g0 - 1, g1 + 1] : [g0, g1]; ax.fixed = true; }
    else {
      if (g0 != null) a = g0;
      if (g1 != null) b = g1;
      if (!(b > a)) b = a + 1;
      ax.range = [a, b];
      ax.fixed = g0 != null || g1 != null;
    }
    if (ax.fixed) ax.rstep = null;
    const reversed = lay.autorange === 'reversed' || lay.autorange === 'min reversed' || lay.autorange === 'max reversed' || lay._reverse;
    if (reversed && ax.range[0] < ax.range[1]) ax.range = [ax.range[1], ax.range[0]];
  }

  // The axis's ticks: { c, text, under } for each, in the axis's own numbers.
  function setTicks(ax, length, count) {
    const lay = ax.lay, env = ax.env, lo = Math.min(ax.range[0], ax.range[1]), hi = Math.max(ax.range[0], ax.range[1]), eps = (hi - lo) * 1e-9;
    let values, texts = null, under = null, step = null;
    ax.format = null; ax.sayDate = null;
    const format = lay.tickformat != null && lay.tickformat !== '' ? String(lay.tickformat) : null;
    if (ax.type === 'date') {
      ax.sayDate = format ? timeFormat(format) : timeFormat(ax.subday ? '%b %-d, %Y %H:%M' : '%b %-d, %Y');
    } else if (format && ax.type !== 'category') {
      const fn = d3format(format);
      if (fn) ax.format = fn;
      else env.kit.problem(`${ax.name}.tickformat "${format}" isn't a d3-format specifier the charts read (as .2f, .0%, ,d, .2s, $,.0f, +.1f, .3e)`);
    }
    if (lay.tickvals != null && lay.tickmode !== 'auto' && lay.tickmode !== 'linear') {
      const vals = list(lay.tickvals), given = lay.ticktext != null ? list(lay.ticktext) : null;
      values = []; texts = given ? [] : null;
      vals.forEach((v, i) => {
        const c = ax.type === 'log' ? (toNum(v) > 0 ? Math.log10(toNum(v)) : NaN) : ax.type === 'category' ? rangeEnd(ax, v) : ax.d2c(v);
        if (c == null || !(c >= lo - eps && c <= hi + eps)) return;
        values.push(c);
        if (given) texts.push(given[i] == null ? '' : plainText(given[i]));
      });
    } else if (ax.type === 'category') {
      values = [];
      for (let i = Math.ceil(lo - 1e-9); i <= hi + 1e-9 && i < ax.labels.length; i++) if (i >= 0) values.push(i);
      if (lay.ticktext != null) texts = values.map(i => { const t = list(lay.ticktext)[i]; return t == null ? ax.labels[i] : plainText(t); });
    } else if (ax.type === 'date') {
      const t = dateTicks(lo, hi, count, lay.dtick);
      values = t.values;
      if (!format) {
        const [main, context] = dateTickFormats(t.unit, hi - lo);
        texts = values.map(main);
        if (context) { let last = null; under = values.map(v => { const c = context(v); if (c === last) return null; last = c; return c; }); }
      }
    } else if (ax.type === 'log') {
      const decades = hi - lo, d = toNum(lay.dtick);
      if (d > 0) values = stepTicks(lo, hi, d, toNum(lay.tick0) || 0);
      else if (decades > count) values = stepTicks(lo, hi, Math.ceil(decades / count));
      else if (decades >= 1.5 || length < 140) values = stepTicks(lo, hi, 1);
      else {
        // Under a decade or so: 1, 2 and 5 of each power of ten, or round values of the data itself.
        values = [];
        for (let e = Math.floor(lo); e <= Math.ceil(hi); e++) for (const m of [1, 2, 5]) { const c = e + Math.log10(m); if (c >= lo - eps && c <= hi + eps) values.push(c); }
        if (values.length < 3) values = niceTicks(Math.pow(10, lo), Math.pow(10, hi), count).filter(v => v > 0).map(Math.log10);
      }
    } else {
      step = +lay.dtick > 0 ? +lay.dtick : ax.rstep && (hi - lo) / ax.rstep <= count * 1.5 + 1.01 ? ax.rstep : niceStep((hi - lo) / Math.max(1, count));
      values = stepTicks(lo, hi, step, toNum(lay.tick0) || 0);
      if (!values.length) values = [lo, hi];
    }
    if (!texts) {
      if (ax.type === 'category') texts = values.map(i => ax.labels[i]);
      else if (ax.type === 'date') texts = values.map(ax.sayDate);
      else {
        const real = values.map(c => ax.type === 'log' ? +Math.pow(10, c).toPrecision(12) : c);
        const fn = ax.format || (ax.type === 'log' ? v => { const a = Math.abs(v); if (a >= 10000 || a < 0.001) { const [body, s] = siParts(a, 3); return trimZeros(body) + s; } return trimZeros(significant(a, 3)); } : tickNumber(step || (real.length > 1 ? Math.abs(real[1] - real[0]) : 1), Math.max(Math.abs(lo), Math.abs(hi))));
        texts = real.map(v => fn(v));
      }
    }
    const say = lay._callback;
    ax.ticks = values.map((c, i) => {
      let text = texts[i];
      if (typeof say === 'function') {
        const v = ax.type === 'log' ? +Math.pow(10, c).toPrecision(12) : ax.type === 'category' ? ax.labels[c] : c;
        try { const out = say(v, i, values); if (out != null) text = String(out); else text = ''; } catch (e) { env.kit.problem(`a tick callback threw: ${e && e.message || e}`); }
      } else if (ax.type !== 'category' && (lay.tickvals == null || lay.ticktext == null)) text = (lay.tickprefix || '') + text + (lay.ticksuffix || '');
      return { c, text: String(text), under: under ? under[i] : null, lines: null };
    });
    ax.step = step;
  }

  // Room for the tick labels: thinned, wrapped or set on two rows until none overlaps its neighbour (text stays level: the app
  // doesn't turn it, so `tickangle` is a request for that room). Gives the band they need across the axis.
  function fitTicks(ax, length) {
    const env = ax.env, lay = ax.lay, shown = lay.showticklabels !== false && !ax.hidden;
    const band = { size: 0, rotate: 0, width: 0, first: 0, last: 0 };
    ax.band = band;
    if (!shown || !ax.ticks.length) { for (const t of ax.ticks) t.hide = !shown; return; }
    const size = SIZE.tick, px = t => ax.p0 + (t.c - ax.range[0]) / (ax.range[1] - ax.range[0]) * (ax.p1 - ax.p0);
    for (const t of ax.ticks) { t.hide = false; t.lines = null; t.row = 0; t.show = t.text; }
    const widthOf = t => Math.max(env.width(t.show, size), t.under ? env.width(t.under, size) : 0);
    if (ax.letter === 'y') {
      // Down the side: cut long names, and drop labels that would touch.
      const max = Math.max(40, Math.min(env.W * 0.3, 170));
      for (const t of ax.ticks) t.show = env.fit(t.text, max, size);
      const gap = Math.abs(length) / Math.max(1, ax.ticks.length - 1);
      const every = ax.ticks.length > 1 ? Math.ceil(13 / Math.max(1, Math.abs(px(ax.ticks[1]) - px(ax.ticks[0])) || gap)) : 1;
      ax.ticks.forEach((t, i) => { if (every > 1 && i % every) t.hide = true; });
      band.width = Math.max(0, ...ax.ticks.filter(t => !t.hide).map(t => env.width(t.show, size)));
      band.size = band.width;
      return;
    }
    const angle = toNum(lay.tickangle);
    const slots = ax.ticks.map(px), n = ax.ticks.length;
    const overlaps = () => {
      const kept = ax.ticks.map((t, i) => [t, slots[i]]).filter(([t]) => !t.hide).sort((p, q) => p[1] - q[1]);
      for (let i = 1; i < kept.length; i++) if ((widthOf(kept[i - 1][0]) + widthOf(kept[i][0])) / 2 + 7 > kept[i][1] - kept[i - 1][1]) return true;
      return false;
    };
    const asked = isFinite(angle) && angle !== 0;
    if (overlaps()) {
      const slot = n > 1 ? Math.abs(slots[1] - slots[0]) : length;
      if ((ax.type === 'category' && (ax.positional || n <= 10)) || (asked && n <= 16)) {
        // Names: on two or three lines if that fits, else on two rows, each cut to the room two slots give it.
        const wrapped = ax.ticks.map(t => env.wrap(t.text, Math.max(20, slot - 8), size, 3));
        if (wrapped.every(Boolean) && slot >= 34) ax.ticks.forEach((t, i) => { t.lines = wrapped[i]; });
        else if (2 * slot - 12 >= 40) ax.ticks.forEach((t, i) => { t.row = i % 2; t.show = env.fit(t.text, 2 * slot - 12, size); t.under = null; });
        else {
          // Too many for two rows: every second, third, … name, cut to the room that leaves it.
          for (let every = 2; every <= n; every++) {
            ax.ticks.forEach((t, i) => { t.hide = i % every !== 0; t.show = env.fit(t.text, Math.max(24, every * slot - 8), size); t.under = null; });
            if (!overlaps()) break;
          }
        }
      } else {
        // Values: every second, third, … label.
        for (let every = 2; every <= n; every++) {
          ax.ticks.forEach((t, i) => { t.hide = i % every !== 0; });
          if (!overlaps()) break;
        }
      }
    }
    const lines = Math.max(1, ...ax.ticks.filter(t => !t.hide).map(t => t.lines ? t.lines.length : t.under ? 2 : 1 + (t.row || 0)));
    band.size = lines * (size + 2) + 2;
    const kept = ax.ticks.map((t, i) => [t, slots[i]]).filter(([t]) => !t.hide);
    const half = ([t]) => (t.lines ? Math.max(...t.lines.map(l => env.width(l, size))) : widthOf(t)) / 2;
    const left = Math.min(ax.p0, ax.p1), right = Math.max(ax.p0, ax.p1);
    // How far the end labels reach past the axis's ends.
    band.first = Math.max(0, ...kept.map(k => left - (k[1] - half(k))));
    band.last = Math.max(0, ...kept.map(k => k[1] + half(k) - right));
  }

  // ---------- traces: what each type is, and its numbers ----------
  const CARTESIAN = ['scatter', 'bar', 'histogram', 'histogram2d', 'heatmap', 'contour', 'box', 'violin', 'candlestick', 'ohlc', 'waterfall', 'funnel'];
  const POLAR = ['scatterpolar', 'barpolar'];
  const DOMAIN = ['pie', 'sankey', 'treemap', 'sunburst', 'indicator', 'table'];
  const TRACE_TYPES = [...CARTESIAN, ...POLAR, ...DOMAIN];
  const TRACE_ALIASES = { scattergl: 'scatter', scatterpolargl: 'scatterpolar', heatmapgl: 'heatmap' };
  const TRACES_3D = ['scatter3d', 'surface', 'mesh3d', 'cone'];
  const BARLIKE = new Set(['bar', 'histogram', 'waterfall']);
  // Which is drawn under which, where traces share a plot.
  const LAYER = { heatmap: 0, histogram2d: 0, contour: 0, bar: 1, histogram: 1, waterfall: 1, funnel: 1, box: 2, violin: 2, candlestick: 2, ohlc: 2, scatter: 3 };

  const coords = (ax, values, n, start, step) => {
    if (values != null) return list(values).map(ax.d2c);
    const c0 = start != null ? ax.d2c(start) : 0, d = isFinite(toNum(step)) && toNum(step) !== 0 ? toNum(step) : 1;
    return Array.from({ length: n }, (_, i) => (isFinite(c0) ? c0 : 0) + i * d);
  };
  const extent = (ax, values, more) => {
    let lo = Infinity, hi = -Infinity;
    for (const v of values) if (typeof v === 'number' && isFinite(v)) { if (v < lo) lo = v; if (v > hi) hi = v; }
    if (lo !== Infinity) ax.ext.push(Object.assign({ lo, hi }, more));
  };

  // marker.size (a number or an array, with sizeref, sizemode and sizemin) as radii.
  function markerRadii(env, marker, fallback, exact) {
    const size = marker.size;
    if (size == null) return { r: fallback, rs: null, max: fallback };
    const ref = toNum(marker.sizeref) > 0 ? +marker.sizeref : 1, area = marker.sizemode === 'area', min = toNum(marker.sizemin) || 0;
    const radius = v => { const s = toNum(v); return s >= 0 ? Math.max(min, area ? Math.sqrt(s / ref) : s / ref) / 2 : 0; };
    if (!isList(size)) { const r = Math.max(0.5, radius(size)); return { r, rs: null, max: r }; }
    let rs = Array.from(size, radius);
    // Bubbles sized for a bigger plot are brought down to fit this one.
    const max = Math.max(0, ...rs), most = Math.min(env.W, env.H) / (exact ? 5 : 8);
    if (max > most) rs = rs.map(r => r * most / max);
    return { r: fallback, rs, max: Math.min(max, most) };
  }
  // marker.color: one colour, a colour per point, or numbers through a colour scale.
  function markerColours(env, marker, base, key) {
    const c = marker[key || 'color'];
    if (!isList(c)) return { colour: env.colour(c, base), colours: null, scale: null };
    const values = Array.from(c);
    if (values.length && values.every(v => v == null || typeof v === 'number' || (typeof v === 'string' && v.trim() !== '' && isFinite(+v)))) {
      const nums = values.map(toNum), known = nums.filter(isFinite);
      let lo = toNum(marker.cmin), hi = toNum(marker.cmax);
      if (!isFinite(lo)) lo = known.length ? Math.min(...known) : 0;
      if (!isFinite(hi)) hi = known.length ? Math.max(...known) : 1;
      if (isFinite(toNum(marker.cmid))) { const m = +marker.cmid, d = Math.max(Math.abs(hi - m), Math.abs(m - lo)); lo = m - d; hi = m + d; }
      const scale = env.scale(marker.colorscale, lo, hi, !!marker.reversescale, isFinite(toNum(marker.cmid)) ? 'RdBu' : 'Viridis', true);
      return { colour: base, colours: nums.map(v => isFinite(v) ? scale(v) : 'faint'), scale, lo, hi, values: nums };
    }
    return { colour: base, colours: values.map(v => env.colour(v, base)), scale: null };
  }
  // Plotly's error_x / error_y as [minus, plus] per point, in the data's units.
  function errorBars(spec, values) {
    if (!isObj(spec) || spec.visible === false) return null;
    const type = spec.type || (spec.array != null ? 'data' : 'percent');
    const symmetric = spec.symmetric != null ? !!spec.symmetric : !(spec.arrayminus != null || spec.valueminus != null);
    const value = isFinite(toNum(spec.value)) ? +spec.value : 10, valueminus = isFinite(toNum(spec.valueminus)) ? +spec.valueminus : value;
    const one = (v, i, minus) => {
      if (type === 'data') { const a = minus && !symmetric ? spec.arrayminus : spec.array; const e = toNum(at(a, i)); return isFinite(e) ? Math.abs(e) : 0; }
      const k = minus && !symmetric ? valueminus : value;
      return type === 'percent' ? Math.abs(v) * k / 100 : type === 'sqrt' ? Math.sqrt(Math.abs(v)) : type === 'constant' ? k : 0;
    };
    return values.map((v, i) => isFinite(v) ? [one(v, i, true), one(v, i, false)] : [0, 0]);
  }
  // The text a point carries: its `text`, or `texttemplate` filled in.
  function pointTexts(tr, n, vars) {
    const t = tr.t;
    if (t.texttemplate == null && t.text == null) return null;
    const out = [];
    for (let i = 0; i < n; i++) {
      const own = t.text == null ? null : at(t.text, i);
      if (t.texttemplate != null) out.push(plainText(fillTemplate(at(t.texttemplate, i), Object.assign({ text: own }, vars(i)))));
      else out.push(own == null ? '' : typeof own === 'number' ? plainNumber(own) : plainText(own));
    }
    return out;
  }

  function calcScatter(P, tr) {
    const t = tr.t, env = P.env, xa = tr.xa, ya = tr.ya, line = isObj(t.line) ? t.line : {}, marker = isObj(t.marker) ? t.marker : {};
    const n = Math.max(t.x != null ? list(t.x).length : 0, t.y != null ? list(t.y).length : 0);
    tr.x = coords(xa, t.x, n, t.x0, t.dx); tr.y = coords(ya, t.y, n, t.y0, t.dy);
    tr.x.length = tr.y.length = Math.min(tr.x.length, tr.y.length);
    const mode = String(t.mode != null ? t.mode : t.stackgroup != null ? 'lines' : n < 20 ? 'lines+markers' : 'lines');
    tr.lines = mode.includes('lines'); tr.markers = mode.includes('markers'); tr.withText = mode.includes('text');
    tr.colour = env.colour(line.color, null) || (typeof marker.color === 'string' ? env.colour(marker.color, null) : null) || tr.hue;
    tr.width = toNum(line.width) >= 0 ? +line.width : P.traces.length > 6 ? 2 : 2.5;
    tr.dash = dashOf(line.dash);
    tr.shape = line.shape || 'linear';
    if (!['linear', 'spline', 'hv', 'vh', 'hvh', 'vhv'].includes(tr.shape)) { env.kit.problem(`${tr.type}.line.shape "${tr.shape}" isn't linear, spline, hv, vh, hvh or vhv`); tr.shape = 'linear'; }
    tr.smoothing = line.smoothing;
    const sizes = markerRadii(env, marker, tr.lines ? env.dot * 0.88 : env.dot, tr.exactSizes);
    tr.r = sizes.r; tr.rs = sizes.rs; tr.rMax = tr.markers ? sizes.max : 0;
    tr.mc = markerColours(env, marker, env.colour(typeof marker.color === 'string' ? marker.color : null, tr.colour));
    const ml = isObj(marker.line) ? marker.line : {};
    tr.markerLine = toNum(ml.width) > 0 ? [env.colour(ml.color, 'card'), +ml.width] : null;
    tr.ex = errorBars(t.error_x, tr.x.map(c => xa.type === 'log' ? Math.pow(10, c) : c));
    tr.ey = errorBars(t.error_y, tr.y.map(c => ya.type === 'log' ? Math.pow(10, c) : c));
    tr.fill = t.fill != null && t.fill !== 'none' ? t.fill : t.stackgroup != null ? 'tonexty' : null;
    if (tr.fill && !['tozeroy', 'tozerox', 'tonexty', 'tonextx', 'toself', 'tonext'].includes(tr.fill)) { env.kit.problem(`${tr.type}.fill "${tr.fill}" isn't tozeroy, tozerox, tonexty, tonextx, toself or tonext`); tr.fill = null; }
    tr.texts = tr.withText ? pointTexts(tr, n, i => ({ x: t.x != null ? list(t.x)[i] : tr.x[i], y: t.y != null ? list(t.y)[i] : tr.y[i], customdata: at(t.customdata, i) })) : null;
    tr.legend = tr.lines && tr.width > 0 ? (tr.markers ? 'line+marker' : 'line') : tr.markers ? 'marker' : tr.fill ? 'bar' : 'line';
    if (tr.legend === 'bar') tr.legendColour = env.colour(t.fillcolor, tint(tr.colour, 45));
  }
  // Stacked areas: each trace of a stackgroup sits on the ones before it.
  function stackScatter(P, traces) {
    const groups = new Map();
    for (const tr of traces) {
      if (tr.t.stackgroup == null) continue;
      const k = tr.xa.id + tr.ya.id + '|' + tr.t.stackgroup;
      if (!groups.has(k)) groups.set(k, []);
      groups.get(k).push(tr);
    }
    for (const stack of groups.values()) {
      const norm = stack.map(tr => tr.t.groupnorm).find(Boolean), totals = new Map(), acc = new Map();
      if (norm) for (const tr of stack) tr.x.forEach((x, i) => { if (isFinite(tr.y[i])) totals.set(x, (totals.get(x) || 0) + tr.y[i]); });
      for (const tr of stack) {
        tr.own = tr.y.slice();
        tr.below = tr.x.map(x => acc.get(x) || 0);
        tr.y = tr.y.map((y, i) => {
          if (!isFinite(y)) return y;
          const v = norm ? y / (totals.get(tr.x[i]) || 1) * (norm === 'percent' ? 100 : 1) : y, top = tr.below[i] + v;
          acc.set(tr.x[i], top);
          return top;
        });
        tr.stacked = true;
      }
    }
  }
  function extentScatter(P, tr) {
    const xa = tr.xa, ya = tr.ya, pad = tr.markers ? tr.rMax + 3 : 0, textPad = tr.texts ? 16 : 0;
    const xs = [], ys = [];
    tr.x.forEach((x, i) => {
      const y = tr.y[i];
      if (!isFinite(x) || !isFinite(y)) return;
      xs.push(x); ys.push(y);
      const back = (ax, c, d) => ax.type === 'log' ? (Math.pow(10, c) + d > 0 ? Math.log10(Math.pow(10, c) + d) : c) : c + d;
      if (tr.ex) xs.push(back(xa, x, -tr.ex[i][0]), back(xa, x, tr.ex[i][1]));
      if (tr.ey) ys.push(back(ya, y, -tr.ey[i][0]), back(ya, y, tr.ey[i][1]));
    });
    if (tr.below) ys.push(...tr.below);
    const tozero = tr.fill === 'tozeroy' || tr.fillTo === 'origin' || !!tr.stacked;
    if (tozero && ya.type === 'linear') ys.push(0);
    if (tr.fill === 'tozerox' && xa.type === 'linear') xs.push(0);
    // Lines run edge to edge across; marks alone get air around them; text and bubbles get the room they take.
    const hard = !!(tr.rs || tr.texts), alone = tr.markers && !tr.lines, kind = hard ? {} : alone ? { airy: true } : { soft: true };
    const across = Math.max(pad, tr.texts ? textPad + 6 : 0), up = Math.max(pad, textPad, tr.ey ? 5 : 0, 3);
    extent(xa, xs, Object.assign({ padLo: across, padHi: across, nice: alone && xa.type !== 'date', zero: tr.fill === 'tozerox' }, kind));
    extent(ya, ys, Object.assign({ padLo: tozero || (kind.soft && !tr.markers) ? 0 : up, padHi: up, nice: true, zero: tozero }, kind));
  }

  function calcBar(P, tr) {
    const t = tr.t, env = P.env, marker = isObj(t.marker) ? t.marker : {};
    const pos = tr.horizontal ? t.y : t.x, val = tr.horizontal ? t.x : t.y;
    const n = Math.max(pos != null ? list(pos).length : 0, val != null ? list(val).length : 0);
    tr.p = coords(tr.pa, pos, n, tr.horizontal ? t.y0 : t.x0, tr.horizontal ? t.dy : t.dx);
    tr.v = val != null ? list(val).map(toNum) : tr.p.map(() => NaN);
    tr.p.length = tr.v.length = Math.min(tr.p.length, tr.v.length);
    tr.mc = markerColours(env, marker, env.colour(typeof marker.color === 'string' ? marker.color : null, tr.hue));
    tr.colour = tr.mc.colour;
    const ml = isObj(marker.line) ? marker.line : {};
    tr.markerLine = toNum(ml.width) > 0 ? [env.colour(ml.color, 'card'), +ml.width] : null;
    tr.legend = 'bar';
    if (tr.type === 'waterfall') {
      // A running total: relative steps add to it, totals show it, absolutes set it.
      let total = toNum(t.base) || 0;
      tr.spans = tr.v.map((v, i) => {
        const kind = at(t.measure, i) || 'relative';
        if (kind === 'total') { tr.v[i] = total; return [0, total, 'total']; }
        if (kind === 'absolute') { total = isFinite(v) ? v : total; return [0, total, 'total']; }
        if (!isFinite(v)) return [total, total, 'relative'];
        const from = total; total += v;
        return [from, total, v >= 0 ? 'up' : 'down'];
      });
      const pick = (o, fallback) => env.colour(isObj(o) && isObj(o.marker) ? o.marker.color : null, fallback);
      tr.fills = { up: pick(t.increasing, 'green'), down: pick(t.decreasing, 'red'), total: pick(t.totals, 'blue') };
    }
    tr.ev = errorBars(tr.horizontal ? t.error_x : t.error_y, tr.v);
  }
  function calcHistogram(P, tr) {
    const t = tr.t, env = P.env, marker = isObj(t.marker) ? t.marker : {};
    tr.sample = list(tr.horizontal ? t.y : t.x).map(tr.pa.d2c);
    tr.other = (tr.horizontal ? t.x : t.y) != null && t.histfunc && t.histfunc !== 'count' ? list(tr.horizontal ? t.x : t.y).map(toNum) : null;
    tr.mc = { colour: env.colour(typeof marker.color === 'string' ? marker.color : null, tr.hue), colours: null, scale: null };
    tr.colour = tr.mc.colour;
    const ml = isObj(marker.line) ? marker.line : {};
    tr.markerLine = toNum(ml.width) > 0 ? [env.colour(ml.color, 'card'), +ml.width] : null;
    tr.legend = 'bar';
  }
  // Histograms that share an axis share their bins, so their bars line up.
  function binHistograms(P, traces) {
    if (!traces.length) return;
    const pa = traces[0].pa, key = traces[0].horizontal ? 'y' : 'x';
    let bins;
    if (pa.type === 'category') bins = { start: -0.5, size: 1, count: Math.max(1, pa.labels.length) };
    else {
      const all = [];
      for (const tr of traces) for (const v of tr.sample) if (isFinite(v)) all.push(v);
      const given = traces.map(tr => tr.t[key + 'bins']).find(isObj), wanted = Math.max(0, ...traces.map(tr => toNum(tr.t['nbins' + key]) || 0));
      let g = null;
      if (given) {
        const month = /^M(\d+)$/.exec(String(given.size));
        g = { start: given.start != null ? pa.d2c(given.start) : null, end: given.end != null ? pa.d2c(given.end) : null, size: month ? +month[1] * 30.4375 * DAY : toNum(given.size) };
        if (pa.type === 'log') g = null;
      }
      bins = binsFor(all, wanted, g, pa.type === 'date');
    }
    for (const tr of traces) {
      const t = tr.t, fn = t.histfunc || 'count', counts = new Array(bins.count).fill(0), hits = new Array(bins.count).fill(0);
      if (!['count', 'sum', 'avg', 'min', 'max'].includes(fn)) P.env.kit.problem(`histogram.histfunc "${fn}" isn't count, sum, avg, min or max`);
      let total = 0;
      tr.sample.forEach((v, i) => {
        const k = isFinite(v) ? binOf(v, bins) : -1;
        if (k < 0) return;
        const w = tr.other ? tr.other[i] : 1;
        if (!isFinite(w)) return;
        if (fn === 'min') counts[k] = hits[k] ? Math.min(counts[k], w) : w;
        else if (fn === 'max') counts[k] = hits[k] ? Math.max(counts[k], w) : w;
        else counts[k] += w;
        hits[k]++; total += fn === 'count' || !tr.other ? 1 : w;
      });
      if (fn === 'avg') counts.forEach((c, k) => { counts[k] = hits[k] ? c / hits[k] : 0; });
      const norm = t.histnorm || '';
      let values = counts.map(c => norm === 'percent' ? 100 * c / (total || 1) : norm === 'probability' ? c / (total || 1) : norm === 'density' ? c / bins.size : norm === 'probability density' ? c / ((total || 1) * bins.size) : c);
      if (norm && !['percent', 'probability', 'density', 'probability density'].includes(norm)) P.env.kit.problem(`histogram.histnorm "${norm}" isn't percent, probability, density or probability density`);
      if (isObj(t.cumulative) && t.cumulative.enabled) {
        const down = t.cumulative.direction === 'decreasing';
        let run = 0;
        const order = values.map((_, k) => down ? values.length - 1 - k : k), out = values.slice();
        for (const k of order) { run += values[k] * (norm.includes('density') ? bins.size : 1); out[k] = run; }
        values = out;
      }
      tr.bins = bins; tr.counts = counts;
      tr.p = values.map((_, k) => bins.start + (k + 0.5) * bins.size);
      tr.v = values;
    }
  }
  // Bars that share a plot: side by side, stacked or overlaid, as layout.barmode says.
  function groupBars(P, traces) {
    if (!traces.length) return;
    const L = P.layout, pa = traces[0].pa, va = traces[0].va, binned = traces.every(tr => tr.type === 'histogram');
    const mode = traces.every(tr => tr.type === 'waterfall') ? (L.waterfallmode || 'group') : L.barmode || 'group';
    if (!['group', 'stack', 'relative', 'overlay'].includes(mode)) throw new Error(`layout.barmode "${mode}" isn't group, stack, relative or overlay (${TOPIC})`);
    const norm = L.barnorm || '';
    if (norm && norm !== 'percent' && norm !== 'fraction') P.env.kit.problem(`layout.barnorm "${norm}" isn't percent or fraction`);
    // The room each position has: the least distance between two of them.
    let slot = 1;
    if (binned) slot = traces[0].bins.size;
    else if (pa.type !== 'category') {
      const all = [...new Set(traces.flatMap(tr => tr.p.filter(isFinite)))].sort((a, b) => a - b);
      let least = Infinity;
      for (let i = 1; i < all.length; i++) least = Math.min(least, all[i] - all[i - 1]);
      slot = least !== Infinity ? least : pa.type === 'date' ? DAY : 1;
    }
    const gap = clamp(isFinite(toNum(L.bargap)) ? +L.bargap : binned ? 0 : 0.25, 0, 0.95), groupGap = clamp(toNum(L.bargroupgap) || 0, 0, 0.9);
    const keyOf = tr => tr.t.offsetgroup != null ? 'g' + tr.t.offsetgroup : mode === 'group' ? 't' + tr.i : 'all';
    const groups = [...new Set(traces.map(keyOf))], width = slot * (1 - gap) / groups.length;
    const totals = new Map(), up = new Map(), down = new Map();
    if (norm) for (const tr of traces) tr.p.forEach((p, i) => { if (isFinite(tr.v[i])) { const k = (mode === 'group' ? '' : keyOf(tr)) + '|' + p; totals.set(k, (totals.get(k) || 0) + Math.abs(tr.v[i])); } });
    const fade = mode === 'overlay' && traces.length > 1;
    for (const tr of traces) {
      const t = tr.t, g = groups.indexOf(keyOf(tr)), centre = (g - (groups.length - 1) / 2) * width, key = keyOf(tr);
      tr.slot = slot; tr.gapPx = binned && gap === 0 ? 1 : groups.length > 1 && !groupGap ? 2 : 0;
      if (fade && tr.opacity == null) tr.opacity = 0.6;
      tr.items = [];
      tr.p.forEach((p, i) => {
        let v = tr.v[i];
        if (!isFinite(p) || !isFinite(v)) return;
        if (norm) v = v / (totals.get((mode === 'group' ? '' : key) + '|' + p) || 1) * (norm === 'percent' ? 100 : 1);
        let lo, hi, kind = null;
        if (tr.spans) { [lo, hi, kind] = tr.spans[i]; }
        else if (mode === 'stack' || mode === 'relative') {
          const k = key + '|' + p, acc = mode === 'relative' && v < 0 ? down : up;
          lo = acc.get(k) || 0; hi = lo + v; acc.set(k, hi);
        } else { lo = toNum(at(t.base, i)) || 0; hi = lo + v; }
        const w = toNum(at(t.width, i)) > 0 ? +at(t.width, i) : width * (1 - groupGap);
        tr.items.push({ i, p, off: t.offset != null && isFinite(toNum(at(t.offset, i))) ? +at(t.offset, i) + w / 2 : centre, w, lo, hi, v, kind });
      });
      tr.stacked = mode === 'stack' || mode === 'relative';
      // What the bars say: text, or the value through texttemplate.
      const texts = pointTexts(tr, tr.p.length, i => { const it = tr.items.find(x => x.i === i), v = it ? it.v : tr.v[i]; return tr.horizontal ? { x: v, y: pa.say(tr.p[i]), value: v, label: pa.say(tr.p[i]) } : { x: pa.say(tr.p[i]), y: v, value: v, label: pa.say(tr.p[i]) }; });
      tr.texts = texts && t.textposition !== 'none' ? texts : null;
      const outside = tr.texts && !tr.stacked && t.textposition !== 'inside';
      const textPad = !outside ? 0 : tr.horizontal ? Math.max(0, ...tr.texts.map(s => P.env.width(s, SIZE.value))) + 10 : 18;
      if (pa.type !== 'category') extent(pa, tr.items.flatMap(it => [it.p + it.off - it.w / 2, it.p + it.off + it.w / 2]), { tight: !binned, padLo: binned ? 0 : 2, padHi: binned ? 0 : 2 });
      const ends = [];
      tr.items.forEach(it => {
        const e = tr.ev ? tr.ev[it.i] : [0, 0];
        ends.push(it.lo, it.hi, it.hi - e[0], it.hi + e[1]);
      });
      const baseline = t.base == null;
      if (va.type === 'log') extent(va, ends.filter(v => v > 0).map(Math.log10), { nice: true, padHi: textPad, zero: false });
      else extent(va, baseline ? [...ends, 0] : ends, { nice: true, zero: baseline, padHi: ends.some(v => v > 0) ? textPad : 0, padLo: ends.some(v => v < 0) ? textPad : baseline ? 0 : 4 });
    }
  }

  function calcFunnel(P, traces) {
    if (!traces.length) return;
    const pa = traces[0].pa, va = traces[0].va, env = P.env, L = P.layout, totals = new Map();
    for (const tr of traces) {
      const t = tr.t, marker = isObj(t.marker) ? t.marker : {};
      if (t.orientation === 'v') env.kit.problem('funnel.orientation "v" isn\'t drawn: a funnel\'s stages run down (orientation: "h")');
      const stages = t.y != null ? list(t.y) : list(t.x).map((_, i) => i);
      tr.p = stages.map(pa.d2c); tr.v = list(t.x).map(toNum);
      tr.mc = markerColours(env, marker, env.colour(typeof marker.color === 'string' ? marker.color : null, tr.hue));
      tr.colour = tr.mc.colour; tr.legend = 'bar';
      tr.p.forEach((p, i) => { if (isFinite(tr.v[i])) totals.set(p, (totals.get(p) || 0) + Math.max(0, tr.v[i])); });
    }
    const acc = new Map(), gap = clamp(isFinite(toNum(L.funnelgap)) ? +L.funnelgap : 0.22, 0, 0.9);
    let widest = 0;
    for (const tr of traces) {
      const t = tr.t, first = tr.v.find(isFinite) || 1, whole = sum(tr.v.filter(isFinite));
      tr.items = [];
      tr.p.forEach((p, i) => {
        const v = Math.max(0, tr.v[i]);
        if (!isFinite(p) || !isFinite(v)) return;
        const start = acc.has(p) ? acc.get(p) : -totals.get(p) / 2;
        acc.set(p, start + v);
        tr.items.push({ i, p, off: 0, w: 1 - gap, lo: start, hi: start + v, v });
        widest = Math.max(widest, totals.get(p));
      });
      const info = String(t.textinfo != null ? t.textinfo : 'value');
      tr.texts = t.textposition === 'none' || info === 'none' ? null : tr.p.map((p, i) => {
        const v = tr.v[i], prev = tr.v[i - 1], vars = { value: v, x: v, y: pa.say(p), label: pa.say(p), percentInitial: v / first, percentPrevious: i ? v / (prev || 1) : 1, percentTotal: v / (whole || 1), text: at(t.text, i) };
        if (!isFinite(v)) return '';
        if (t.texttemplate != null) return plainText(fillTemplate(at(t.texttemplate, i), vars));
        const parts = [];
        for (const part of info.split('+')) {
          if (part === 'value') parts.push(plainNumber(v));
          else if (part === 'label') parts.push(pa.say(p));
          else if (part === 'text' && vars.text != null) parts.push(String(vars.text));
          else if (part === 'percent initial') parts.push(d3format('.0%')(vars.percentInitial));
          else if (part === 'percent previous') parts.push(d3format('.0%')(vars.percentPrevious));
          else if (part === 'percent total') parts.push(d3format('.0%')(vars.percentTotal));
        }
        return parts.join(' · ');
      });
      tr.slot = 1; tr.gapPx = 0; tr.horizontal = true; tr.funnel = true;
    }
    extent(va, [-widest / 2, widest / 2], { tight: true, padLo: 4, padHi: 4 });
  }

  function calcBoxes(P, tr) {
    const t = tr.t, env = P.env, pa = tr.pa, va = tr.va, violin = tr.type === 'violin';
    const values = tr.horizontal ? t.x : t.y, places = tr.horizontal ? t.y : t.x, own = tr.horizontal ? t.y0 : t.x0;
    const marker = isObj(t.marker) ? t.marker : {}, line = isObj(t.line) ? t.line : {};
    tr.colour = env.colour(line.color, null) || env.colour(typeof marker.color === 'string' ? marker.color : null, null) || env.colour(t.fillcolor, null) || tr.hue;
    tr.fillColour = env.colour(t.fillcolor, tint(tr.colour, 22));
    tr.lineWidth = toNum(line.width) > 0 ? +line.width : 1.5;
    tr.legend = 'box';
    const groups = new Map();
    const group = p => { if (!groups.has(p)) groups.set(p, { p, values: [], stats: null }); return groups.get(p); };
    const single = () => pa.d2c(own != null ? own : tr.name != null ? tr.name : `trace ${tr.i}`);
    if (!violin && t.q1 != null && t.median != null && t.q3 != null) {
      // A box from its own numbers (q1, median, q3, the fences).
      list(t.q1).forEach((q1, i) => {
        const p = isList(places) ? pa.d2c(places[i]) : list(t.q1).length > 1 ? pa.d2c(i) : single();
        const c = k => { const v = at(t[k], i); return v == null ? NaN : va.d2c(v); };
        const st = { n: 0, sorted: [], q1: c('q1'), med: c('median'), q3: c('q3'), lf: c('lowerfence'), uf: c('upperfence'), mean: c('mean'), sd: toNum(at(t.sd, i)), outliers: [] };
        if (!isFinite(st.lf)) st.lf = st.q1; if (!isFinite(st.uf)) st.uf = st.q3;
        st.min = st.lf; st.max = st.uf;
        group(p).stats = st;
      });
    } else {
      const vals = list(values).map(va.d2c);
      if (isList(places)) vals.forEach((v, i) => { const p = pa.d2c(places[i]); if (isFinite(p) && isFinite(v)) group(p).values.push(v); });
      else { const g = group(single()); for (const v of vals) if (isFinite(v)) g.values.push(v); }
      for (const g of groups.values()) g.stats = boxStats(g.values, t.quartilemethod);
    }
    tr.groups = [...groups.values()].filter(g => g.stats);
    const pointsKey = violin ? t.points : t.boxpoints;
    tr.points = pointsKey === false || pointsKey === 'false' ? null : pointsKey || (violin ? null : 'outliers');
    if (tr.points && !['all', 'outliers', 'suspectedoutliers'].includes(tr.points)) { env.kit.problem(`${tr.type}.${violin ? 'points' : 'boxpoints'} "${tr.points}" isn't all, outliers, suspectedoutliers or false`); tr.points = 'outliers'; }
    const ends = [];
    for (const g of tr.groups) {
      const st = g.stats;
      if (violin) {
        const bw = toNum(t.bandwidth) > 0 ? +t.bandwidth : silverman(st);
        let lo = st.min, hi = st.max;
        const mode = t.spanmode || 'soft';
        if (mode === 'soft') { lo -= 2 * bw; hi += 2 * bw; }
        else if (mode === 'manual' && isList(t.span)) { const a = va.d2c(t.span[0]), b = va.d2c(t.span[1]); if (isFinite(a)) lo = a; if (isFinite(b)) hi = b; }
        if (!(hi > lo)) { lo -= 0.5; hi += 0.5; }
        g.kde = density(st.sorted, bw || 1, lo, hi, 48);
        g.peak = Math.max(...g.kde.map(k => k[1])) || 1;
        ends.push(lo, hi);
      } else ends.push(tr.points ? st.min : st.lf, tr.points ? st.max : st.uf, st.lf, st.uf);
      if (st.sorted.length) ends.push(tr.points ? st.min : st.lf, tr.points ? st.max : st.uf);
    }
    extent(va, ends, { nice: true, soft: true });
  }
  function groupBoxes(P, traces, key) {
    if (!traces.length) return;
    const L = P.layout, pa = traces[0].pa, mode = L[key + 'mode'] || 'overlay';
    if (mode !== 'group' && mode !== 'overlay') P.env.kit.problem(`layout.${key}mode "${mode}" isn't group or overlay`);
    let slot = 1;
    if (pa.type !== 'category') {
      const all = [...new Set(traces.flatMap(tr => tr.groups.map(g => g.p)))].sort((a, b) => a - b);
      let least = Infinity;
      for (let i = 1; i < all.length; i++) least = Math.min(least, all[i] - all[i - 1]);
      slot = least !== Infinity ? least : 1;
    }
    const gap = clamp(isFinite(toNum(L[key + 'gap'])) ? +L[key + 'gap'] : 0.3, 0, 0.9), groupGap = clamp(isFinite(toNum(L[key + 'groupgap'])) ? +L[key + 'groupgap'] : 0.3, 0, 0.9);
    const n = mode === 'group' ? traces.length : 1, room = slot * (1 - gap) / n;
    const biggest = Math.max(1, ...traces.flatMap(tr => tr.groups.map(g => g.stats.n)));
    traces.forEach((tr, k) => {
      tr.bw = toNum(tr.t.width) > 0 ? +tr.t.width : room * (1 - (n > 1 ? groupGap : key === 'violin' ? 0.1 : 0.3));
      tr.boff = mode === 'group' ? (k - (n - 1) / 2) * room : 0;
      tr.biggest = biggest;
      if (pa.type !== 'category') extent(pa, tr.groups.flatMap(g => [g.p - slot / 2, g.p + slot / 2]), { tight: true });
    });
  }

  function calcCandles(P, tr) {
    const t = tr.t, env = P.env, xa = tr.xa, ya = tr.ya;
    const n = Math.max(...['open', 'high', 'low', 'close'].map(k => t[k] != null ? list(t[k]).length : 0));
    tr.x = coords(xa, t.x, n, t.x0, t.dx);
    for (const k of ['open', 'high', 'low', 'close']) tr[k] = t[k] != null ? list(t[k]).map(ya.d2c) : tr.x.map(() => NaN);
    const xs = [...new Set(tr.x.filter(isFinite))].sort((a, b) => a - b);
    let least = Infinity;
    for (let i = 1; i < xs.length; i++) least = Math.min(least, xs[i] - xs[i - 1]);
    tr.slot = least !== Infinity ? least : xa.type === 'date' ? DAY : 1;
    const side = (o, fallback) => env.colour(isObj(o) && isObj(o.line) ? o.line.color : null, fallback);
    tr.up = side(t.increasing, 'green'); tr.down = side(t.decreasing, 'red');
    tr.colour = tr.up; tr.legend = 'box';
    if (xa.type !== 'category') extent(xa, xs.flatMap(x => [x - tr.slot / 2, x + tr.slot / 2]), { tight: true });
    extent(ya, [...tr.low, ...tr.high, ...tr.open, ...tr.close], { nice: true, soft: true });
  }

  // A grid of z values with the places of its columns and rows (a heat map's cells, a contour's samples).
  function gridOf(P, tr) {
    const t = tr.t, xa = tr.xa, ya = tr.ya;
    let z;
    if (tr.type === 'histogram2d') {
      const xs = list(t.x).map(xa.d2c), ys = list(t.y).map(ya.d2c), ok = xs.map((x, i) => isFinite(x) && isFinite(ys[i]));
      const bx = xa.type === 'category' ? { start: -0.5, size: 1, count: Math.max(1, xa.labels.length) } : binsFor(xs.filter((_, i) => ok[i]), toNum(t.nbinsx) || 0, isObj(t.xbins) ? { start: t.xbins.start != null ? xa.d2c(t.xbins.start) : null, end: t.xbins.end != null ? xa.d2c(t.xbins.end) : null, size: toNum(t.xbins.size) } : null, xa.type === 'date');
      const by = ya.type === 'category' ? { start: -0.5, size: 1, count: Math.max(1, ya.labels.length) } : binsFor(ys.filter((_, i) => ok[i]), toNum(t.nbinsy) || 0, isObj(t.ybins) ? { start: t.ybins.start != null ? ya.d2c(t.ybins.start) : null, end: t.ybins.end != null ? ya.d2c(t.ybins.end) : null, size: toNum(t.ybins.size) } : null, ya.type === 'date');
      z = Array.from({ length: by.count }, () => new Array(bx.count).fill(0));
      let total = 0;
      xs.forEach((x, i) => { if (!ok[i]) return; const c = binOf(x, bx), r = binOf(ys[i], by); if (c >= 0 && r >= 0) { z[r][c]++; total++; } });
      const norm = t.histnorm || '';
      if (norm) z = z.map(row => row.map(v => norm === 'percent' ? 100 * v / (total || 1) : norm === 'probability' ? v / (total || 1) : norm === 'density' ? v / (bx.size * by.size) : norm === 'probability density' ? v / ((total || 1) * bx.size * by.size) : v));
      tr.xe = Array.from({ length: bx.count + 1 }, (_, i) => bx.start + i * bx.size);
      tr.ye = Array.from({ length: by.count + 1 }, (_, i) => by.start + i * by.size);
      tr.counts2d = z;
    } else {
      z = list(t.z).map(row => list(row).map(v => { const n = toNum(v); return isFinite(n) ? n : null; }));
      if (t.transpose) { const cols = Math.max(0, ...z.map(r => r.length)); z = Array.from({ length: cols }, (_, c) => z.map(r => r[c] == null ? null : r[c])); }
    }
    const rows = z.length, cols = Math.max(0, ...z.map(r => r.length));
    if (!rows || !cols) throw new Error(`a ${tr.type} trace needs z as rows of numbers: [[1, 2], [3, 4]] (${TOPIC})`);
    for (const row of z) while (row.length < cols) row.push(null);
    tr.z = z; tr.rows = rows; tr.cols = cols;
    const centres = (ax, values, n, start, step) => {
      const c = coords(ax, values != null && list(values).length >= n ? values : null, n, start, step);
      return c.slice(0, values != null && list(values).length === n + 1 ? n + 1 : n);
    };
    const edges = c => {
      if (c.length === 1) return [c[0] - 0.5, c[0] + 0.5];
      const e = [c[0] - (c[1] - c[0]) / 2];
      for (let i = 1; i < c.length; i++) e.push((c[i - 1] + c[i]) / 2);
      e.push(c[c.length - 1] + (c[c.length - 1] - c[c.length - 2]) / 2);
      return e;
    };
    if (!tr.xe) {
      const xc = centres(xa, t.x, cols, t.x0, t.dx), yc = centres(ya, t.y, rows, t.y0, t.dy);
      // One more place than cells means the page gave the cells' edges.
      if (xc.length === cols + 1) { tr.xe = xc; tr.xc = xc.slice(0, cols).map((v, i) => (v + xc[i + 1]) / 2); } else { tr.xc = xc; tr.xe = edges(xc); }
      if (yc.length === rows + 1) { tr.ye = yc; tr.yc = yc.slice(0, rows).map((v, i) => (v + yc[i + 1]) / 2); } else { tr.yc = yc; tr.ye = edges(yc); }
    } else { tr.xc = tr.xe.slice(0, cols).map((v, i) => (v + tr.xe[i + 1]) / 2); tr.yc = tr.ye.slice(0, rows).map((v, i) => (v + tr.ye[i + 1]) / 2); }
    let lo = Infinity, hi = -Infinity;
    for (const row of z) for (const v of row) if (v != null) { if (v < lo) lo = v; if (v > hi) hi = v; }
    if (lo === Infinity) { lo = 0; hi = 1; }
    tr.dataLo = lo; tr.dataHi = hi;
    let zmin = isFinite(toNum(t.zmin)) ? +t.zmin : lo, zmax = isFinite(toNum(t.zmax)) ? +t.zmax : hi;
    const mid = toNum(t.zmid);
    if (isFinite(mid)) { const d = Math.max(Math.abs(zmax - mid), Math.abs(mid - zmin)); zmin = mid - d; zmax = mid + d; }
    tr.zmin = zmin; tr.zmax = zmax;
    tr.scale = P.env.scale(t.colorscale, zmin, zmax, !!t.reversescale, isFinite(mid) ? 'RdBu' : 'Viridis');
    tr.colour = tr.hue; tr.legend = null;
  }
  function calcHeatmap(P, tr) {
    gridOf(P, tr);
    if (tr.xa.type !== 'category') extent(tr.xa, tr.xe, { tight: true }); else tr.xa.cells = true;
    if (tr.ya.type !== 'category') extent(tr.ya, tr.ye, { tight: true }); else tr.ya.cells = true;
    tr.bar = tr.t.showscale !== false ? { scale: tr.scale, lo: tr.zmin, hi: tr.zmax, spec: tr.t.colorbar } : null;
  }
  function calcContour(P, tr) {
    gridOf(P, tr);
    const t = tr.t, c = isObj(t.contours) ? t.contours : {};
    extent(tr.xa, tr.xc, { tight: true }); extent(tr.ya, tr.yc, { tight: true });
    let size = toNum(c.size), start = toNum(c.start), end = toNum(c.end);
    const lo = tr.zmin, hi = tr.zmax;
    if (!(size > 0)) size = niceStep((hi - lo) / Math.max(1, toNum(t.ncontours) || 15), [1, 2, 5, 10]);
    if (!isFinite(start)) { start = Math.ceil(lo / size - 1e-9) * size; if (start <= lo + size * 1e-9) start += size; }
    if (!isFinite(end)) { end = Math.floor(hi / size + 1e-9) * size; if (end >= hi - size * 1e-9) end -= size; }
    tr.levels = [];
    for (let k = 0; k < 400 && start + k * size <= end + size * 1e-9; k++) tr.levels.push(+(start + k * size).toFixed(12));
    tr.levelSize = size;
    tr.coloring = c.coloring || 'fill';
    if (!['fill', 'heatmap', 'lines', 'none'].includes(tr.coloring)) { P.env.kit.problem(`contour.contours.coloring "${tr.coloring}" isn't fill, heatmap, lines or none`); tr.coloring = 'fill'; }
    // Unless the page gave zmin and zmax, the colours run over the levels (half a step past each end), as Plotly's do.
    if (t.zmin == null && t.zmax == null && t.zmid == null && tr.levels.length && tr.coloring !== 'heatmap') {
      tr.zmin = Math.max(lo, tr.levels[0] - size); tr.zmax = Math.min(hi, tr.levels[tr.levels.length - 1] + size);
      if (!(tr.zmax > tr.zmin)) { tr.zmin = lo; tr.zmax = hi; }
      tr.scale = P.env.scale(t.colorscale, tr.zmin, tr.zmax, !!t.reversescale, 'Viridis');
    }
    // Band k lies above level k (band −1 below the first); each takes the colour of its middle, in the plot and on the colour bar.
    const edges = [Math.min(tr.zmin, tr.levels.length ? tr.levels[0] : tr.zmin), ...tr.levels, Math.max(tr.zmax, tr.levels.length ? tr.levels[tr.levels.length - 1] : tr.zmax)];
    tr.bandColour = k => tr.scale((edges[k + 1] + edges[k + 2]) / 2);
    const banded = tr.coloring === 'fill';
    tr.bar = t.showscale !== false && tr.coloring !== 'none' ? { scale: tr.scale, lo: tr.zmin, hi: tr.zmax, spec: t.colorbar, bands: banded ? edges.map(v => clamp(v, tr.zmin, tr.zmax)) : null, fills: banded ? edges.slice(1).map((_, k) => tr.bandColour(k - 1)) : null } : null;
  }

  // ---------- drawing the cartesian traces ----------
  // A point's tooltip, kept for the plot's hover: where it is, what it says, and how far a pointer is from it.
  function tip(panel, o) { panel.tips.push(o); return o; }
  const hoverable = tr => tr.t.hoverinfo !== 'skip' && tr.t.hoverinfo !== 'none';
  // What a tooltip says of a point: hovertemplate, hovertext, or the rows the trace gives.
  function tipRows(tr, i, rows, vars) {
    const t = tr.t;
    if (t.hovertemplate != null) return textLines(fillTemplate(at(t.hovertemplate, i), vars)).filter(Boolean).map(l => ({ c: tr.colour, label: '', value: l }));
    const extra = t.hovertext != null ? at(t.hovertext, i) : t.text != null && !tr.texts ? at(t.text, i) : null;
    return extra != null && extra !== '' ? [...rows, { c: null, label: '', value: plainText(extra) }] : rows;
  }

  // A scatter trace's points in the drawing, in runs broken at its gaps: [[x, y, index], …] each.
  function scatterRuns(tr) {
    if (tr.runs) return tr.runs;
    const runs = [];
    let run = null;
    tr.x.forEach((xc, i) => {
      const x = tr.xa.c2p(xc), y = tr.ya.c2p(tr.y[i]);
      if (!isFinite(x) || !isFinite(y)) { if (!tr.t.connectgaps) run = null; return; }
      if (!run) { run = []; runs.push(run); }
      run.push([x, y, i]);
    });
    tr.runs = runs;
    return runs;
  }
  function drawScatter(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, xa = tr.xa, ya = tr.ya, [L, T, R, B] = panel.rect;
    const runs = scatterRuns(tr);
    const opacity = toNum(tr.opacity) < 1 ? +tr.opacity : null;
    const flip = { hv: 'vh', vh: 'hv' };
    // The fill, under the line.
    const fillTo = tr.fillTo != null ? tr.fillTo : tr.fill;
    if (fillTo != null && fillTo !== false) {
      const colour = env.colour(t.fillcolor, tint(tr.colour, 20)), s = { fill: colour, stroke: 'none' };
      if (opacity != null) s.opacity = opacity;
      const zeroY = clamp(ya.c2p(ya.type === 'log' ? ya.range[0] : clamp(0, Math.min(ya.range[0], ya.range[1]), Math.max(ya.range[0], ya.range[1]))), T, B);
      const zeroX = clamp(xa.c2p(xa.type === 'log' ? xa.range[0] : clamp(0, Math.min(xa.range[0], xa.range[1]), Math.max(xa.range[0], xa.range[1]))), L, R);
      let other = typeof fillTo === 'number' ? P.traces[fillTo] : (fillTo === 'tonexty' || fillTo === 'tonextx' || fillTo === 'tonext') && !tr.below ? panel.lastScatter : null;
      if (other && !(other.shown && other.type === 'scatter' && other.panel === panel)) other = null;
      if (other) scatterRuns(other);
      for (const pts of runs) {
        if (pts.length < 2 && fillTo !== 'toself') continue;
        let d = pathThrough(pts, tr.shape, tr.smoothing);
        if (fillTo === 'toself') d += 'Z';
        else if (tr.below && (fillTo === 'tonexty' || fillTo === 'tonext')) d += pathThrough(pts.map(p => [p[0], ya.c2p(tr.below[p[2]])]).reverse(), flip[tr.shape] || tr.shape, tr.smoothing, true) + 'Z';
        else if (other && other.runs && other.runs.length) d += pathThrough(other.runs.flat().slice().reverse(), flip[other.shape] || other.shape, other.smoothing, true) + 'Z';
        else if (fillTo === 'tozerox' || fillTo === 'tonextx') d += `L${r1(zeroX)},${r1(pts[pts.length - 1][1])}L${r1(zeroX)},${r1(pts[0][1])}Z`;
        else { const base = fillTo === 'start' ? B : fillTo === 'end' ? T : zeroY; d += `L${r1(pts[pts.length - 1][0])},${r1(base)}L${r1(pts[0][0])},${r1(base)}Z`; }
        f.path(d, s);
      }
    }
    if (tr.lines && tr.width > 0) {
      const s = { fill: 'none', stroke: tr.colour, 'stroke-width': tr.width, 'stroke-linejoin': 'round' };
      if (tr.dash) s['stroke-dasharray'] = tr.dash;
      if (opacity != null) s.opacity = opacity;
      const d = runs.filter(pts => pts.length > 1).map(pts => pathThrough(pts, tr.shape, tr.smoothing)).join('');
      if (d) f.path(d, s);
    }
    const all = runs.flat();
    // Error bars: a line with caps, in the data's units.
    const bars = (errors, spec, along) => {
      if (!errors) return;
      const colour = env.colour(spec.color, tr.colour), width = toNum(spec.thickness) > 0 ? +spec.thickness : 1.5, cap = isFinite(toNum(spec.width)) ? +spec.width : 4, s = { stroke: colour, 'stroke-width': width };
      const ax = along === 'y' ? ya : xa;
      for (const [x, y, i] of all) {
        const c = along === 'y' ? tr.y[i] : tr.x[i], v = ax.type === 'log' ? Math.pow(10, c) : c, [minus, plus] = errors[i];
        if (!minus && !plus) continue;
        const end = d => ax.c2p(ax.type === 'log' ? (v + d > 0 ? Math.log10(v + d) : ax.range[0]) : v + d);
        const a = end(-minus), b = end(plus);
        if (along === 'y') { f.line(r1(x), r1(a), r1(x), r1(b), s); if (cap) { f.line(r1(x - cap), r1(a), r1(x + cap), r1(a), s); f.line(r1(x - cap), r1(b), r1(x + cap), r1(b), s); } }
        else { f.line(r1(a), r1(y), r1(b), r1(y), s); if (cap) { f.line(r1(a), r1(y - cap), r1(a), r1(y + cap), s); f.line(r1(b), r1(y - cap), r1(b), r1(y + cap), s); } }
      }
    };
    bars(tr.ey, t.error_y || {}, 'y'); bars(tr.ex, t.error_x || {}, 'x');
    const marker = isObj(t.marker) ? t.marker : {};
    const radius = i => tr.rs ? tr.rs[i] || 0 : tr.r, colourAt = i => tr.mc.colours ? tr.mc.colours[i] || tr.mc.colour : tr.mc.colour;
    if (tr.markers) {
      const mo = isFinite(toNum(marker.opacity)) ? +marker.opacity : tr.rs ? 0.78 : null, alpha = mo != null && opacity != null ? mo * opacity : mo != null ? mo : opacity;
      const edge = tr.markerLine || (tr.rs ? ['card', 1] : null);
      // Big bubbles first, so small ones stay in view.
      const order = tr.rs ? all.slice().sort((a, b) => radius(b[2]) - radius(a[2])) : all;
      for (const [x, y, i] of order) {
        const r = radius(i);
        if (!(r > 0)) continue;
        drawMarker(env, at(marker.symbol, i), x, y, r, colourAt(i), edge && edge[0], edge && edge[1], alpha);
      }
    }
    if (tr.texts) {
      const font = isObj(t.textfont) ? t.textfont : {}, size = toNum(font.size) > 0 ? clamp(+font.size, 8, 20) : SIZE.value, fill = env.colour(font.color, 'ink');
      for (const [x, y, i] of all) {
        const text = tr.texts[i];
        if (!text) continue;
        const where = String(at(t.textposition, i) || (tr.markers ? 'top center' : 'middle center'));
        // Clear of the marker, and of an error bar's end.
        const reach = (errors, ax, c, k) => { if (!errors || !errors[i][k]) return 0; const v = ax.type === 'log' ? Math.pow(10, c) : c, d = v + (k ? 1 : -1) * errors[i][k]; return Math.abs(ax.c2p(ax.type === 'log' ? (d > 0 ? Math.log10(d) : c) : d) - ax.c2p(c)); };
        const r0 = tr.markers ? radius(i) : 0, r = Math.max(r0, where.includes('top') ? reach(tr.ey, ya, tr.y[i], 1) : where.includes('bottom') ? reach(tr.ey, ya, tr.y[i], 0) : !where.includes('center') ? reach(tr.ex, xa, tr.x[i], where.includes('right') ? 1 : 0) : 0);
        const tw = env.width(text, size);
        let tx = where.includes('left') ? x - r - 4 : where.includes('right') ? x + r + 4 : x, anchor = where.includes('left') ? 'end' : where.includes('right') ? 'start' : 'middle';
        const ty = where.includes('top') ? y - r - 4 : where.includes('bottom') ? y + r + size : y + size * 0.35;
        // Kept inside the drawing.
        const lo = anchor === 'middle' ? tw / 2 : anchor === 'end' ? tw : 0, hi = anchor === 'middle' ? tw / 2 : anchor === 'end' ? 0 : tw;
        tx = clamp(tx, lo + 2, env.W - hi - 2);
        env.text(tx, clamp(ty, size, env.H - 3), text, size, fill, anchor);
      }
    }
    if (hoverable(tr)) for (const [x, y, i] of all) {
      const own = tr.own ? tr.own[i] : tr.y[i], r = tr.markers ? radius(i) : 0;
      const rows = [{ c: colourAt(i), label: tr.name != null ? tr.name : P.single ? '' : `trace ${tr.i}`, value: ya.say(own) + (tr.ey && (tr.ey[i][0] || tr.ey[i][1]) ? ` ± ${plainNumber(tr.ey[i][1])}` : '') }];
      if (tr.rs && isList(marker.size)) rows.push({ c: null, label: 'size', value: plainNumber(toNum(marker.size[i])) });
      if (tr.mc.values) rows.push({ c: null, label: 'colour', value: plainNumber(tr.mc.values[i]) });
      tip(panel, { x, y, r: Math.max(r, 3), key: tr.x[i], title: xa.say(tr.x[i]), colour: colourAt(i), rows: tipRows(tr, i, rows, { x: xa.say(tr.x[i]), y: own, text: at(t.text, i), customdata: at(t.customdata, i), name: tr.name }) });
    }
    panel.lastScatter = tr;
  }

  // A value's pixel on an axis; a log axis's zero is its lower end.
  const valuePx = (va, v) => va.type === 'log' ? (v > 0 ? va.c2p(Math.log10(v)) : va.c2p(Math.min(va.range[0], va.range[1]))) : va.c2p(v);
  function drawBars(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, pa = tr.pa, va = tr.va, H = tr.horizontal, marker = isObj(t.marker) ? t.marker : {};
    const mo = isFinite(toNum(marker.opacity)) ? +marker.opacity : null, opacity = mo != null && toNum(tr.opacity) < 1 ? mo * tr.opacity : mo != null ? mo : toNum(tr.opacity) < 1 ? +tr.opacity : null;
    const where = t.textposition || 'auto', boxes = [];
    for (const it of tr.items) {
      const a = pa.c2p(it.p + it.off - it.w / 2), b = pa.c2p(it.p + it.off + it.w / 2), v0 = valuePx(va, it.lo), v1 = valuePx(va, it.hi);
      let across = Math.abs(b - a), along = Math.abs(v1 - v0), p0 = Math.min(a, b), q0 = Math.min(v0, v1);
      if (!isFinite(across) || !isFinite(along)) continue;
      const gap = Math.min(tr.gapPx, across * 0.3);
      p0 += gap / 2; across = Math.max(1, across - gap);
      // Stacked pieces keep a hairline between them.
      if (tr.stacked && along > 3) { along -= 1; if (v1 < v0) q0 += 1; }
      const colour = it.kind ? tr.fills[it.kind] : tr.mc.colours ? tr.mc.colours[it.i] || tr.mc.colour : tr.mc.colour;
      const s = { fill: colour, stroke: tr.markerLine ? tr.markerLine[0] : 'none', rx: tr.stacked || tr.funnel ? (tr.funnel ? 3 : 0) : Math.max(0, Math.min(tr.type === 'histogram' ? 1.5 : 3, across / 2, along / 2)) };
      if (tr.markerLine) s['stroke-width'] = tr.markerLine[1];
      if (opacity != null) s.opacity = opacity;
      const box = H ? [q0, p0, Math.max(along, 0.75), across] : [p0, q0, across, Math.max(along, 0.75)];
      f.rect(r1(box[0]), r1(box[1]), r1(box[2]), r1(box[3]), s);
      boxes.push([it, box, colour]);
    }
    if (tr.funnel && !(isObj(t.connector) && t.connector.visible === false)) {
      // The funnel's sides, between one stage and the next.
      for (let k = 1; k < boxes.length; k++) {
        const [, a, ca] = boxes[k - 1], [, b] = boxes[k], fill = env.colour(isObj(t.connector) ? t.connector.fillcolor : null, tint(ca, 28));
        const top = Math.min(a[1] + a[3], b[1] + b[3]) === a[1] + a[3] ? [a, b] : [b, a];
        f.polygon([[top[0][0], top[0][1] + top[0][3]], [top[0][0] + top[0][2], top[0][1] + top[0][3]], [top[1][0] + top[1][2], top[1][1]], [top[1][0], top[1][1]]].map(p => p.map(r1)), { fill, stroke: 'none' });
      }
    }
    if (tr.spans && !(isObj(t.connector) && t.connector.visible === false)) {
      // A waterfall's connectors: the running total carried to the next bar.
      const line = isObj(t.connector) && isObj(t.connector.line) ? t.connector.line : {}, s = { stroke: env.colour(line.color, 'faint'), 'stroke-width': toNum(line.width) > 0 ? +line.width : 1 };
      const dash = dashOf(line.dash);
      if (dash) s['stroke-dasharray'] = dash;
      for (let k = 1; k < boxes.length; k++) {
        const [ia, a] = boxes[k - 1], [, b] = boxes[k], level = valuePx(va, ia.hi);
        if (H) f.line(r1(level), r1(a[1] + a[3]), r1(level), r1(b[1]), s); else f.line(r1(a[0] + a[2]), r1(level), r1(b[0]), r1(level), s);
      }
    }
    if (tr.ev) {
      const spec = (H ? t.error_x : t.error_y) || {}, s = { stroke: env.colour(spec.color, 'ink'), 'stroke-width': toNum(spec.thickness) > 0 ? +spec.thickness : 1.5 }, cap = isFinite(toNum(spec.width)) ? +spec.width : 4;
      for (const [it, box] of boxes) {
        const [minus, plus] = tr.ev[it.i];
        if (!minus && !plus) continue;
        const a = valuePx(va, it.hi - minus), b = valuePx(va, it.hi + plus), mid = H ? box[1] + box[3] / 2 : box[0] + box[2] / 2;
        if (H) { f.line(r1(a), r1(mid), r1(b), r1(mid), s); if (cap) { f.line(r1(a), r1(mid - cap), r1(a), r1(mid + cap), s); f.line(r1(b), r1(mid - cap), r1(b), r1(mid + cap), s); } }
        else { f.line(r1(mid), r1(a), r1(mid), r1(b), s); if (cap) { f.line(r1(mid - cap), r1(a), r1(mid + cap), r1(a), s); f.line(r1(mid - cap), r1(b), r1(mid + cap), r1(b), s); } }
      }
    }
    if (tr.texts) {
      const font = isObj(t.textfont) ? t.textfont : {}, size = toNum(font.size) > 0 ? clamp(+font.size, 8, 18) : SIZE.value;
      for (const [it, box, colour] of boxes) {
        const text = tr.texts[it.i];
        if (!text) continue;
        const tw = env.width(text, size), [x, y, w, h] = box, up = it.hi >= it.lo;
        const fitsIn = H ? w >= tw + 10 && h >= size + 2 : w >= tw + 4 && h >= size + 6;
        const inside = where === 'inside' || tr.stacked ? fitsIn : where === 'outside' ? false : fitsIn;
        if ((where === 'inside' || tr.stacked) && !fitsIn && !tr.funnel) continue;
        const inFill = env.colour(font.color, env.onFill(colour)), outFill = env.colour(font.color, 'muted');
        if (tr.funnel) {
          if (fitsIn && where !== 'outside') env.text(x + w / 2, y + h / 2 + size * 0.35, text, size, inFill, 'middle');
          else if (x + w + 6 + tw < env.W - 2) env.text(x + w + 6, y + h / 2 + size * 0.35, text, size, outFill, 'start');
        } else if (H) {
          if (inside) env.text(up === (va.range[1] > va.range[0]) ? x + w - 5 : x + 5, y + h / 2 + size * 0.35, text, size, inFill, up === (va.range[1] > va.range[0]) ? 'end' : 'start');
          else if (h >= size - 2) { const right = up === (va.range[1] > va.range[0]); env.text(right ? Math.min(x + w + 5, env.W - tw - 2) : Math.max(x - 5, tw + 2), y + h / 2 + size * 0.35, text, size, outFill, right ? 'start' : 'end'); }
        } else {
          const top = up === (va.range[1] > va.range[0]);
          if (inside) env.text(x + w / 2, top ? y + size + 2 : y + h - 4, text, size, inFill, 'middle');
          else if (where === 'outside' || tw <= w + 10) env.text(clamp(x + w / 2, tw / 2 + 2, env.W - tw / 2 - 2), top ? Math.max(size, y - 4) : Math.min(env.H - 3, y + h + size + 1), text, size, outFill, 'middle');
        }
      }
    }
    if (hoverable(tr)) for (const [it, box, colour] of boxes) {
      const [x, y, w, h] = box, up = it.hi >= it.lo === (va.range[1] > va.range[0]);
      const px = H ? (up ? x + w : x) : x + w / 2, py = H ? y + h / 2 : (up ? y : y + h);
      const label = tr.name != null ? tr.name : tr.bins ? 'count' : P.single ? '' : `trace ${tr.i}`;
      let title = pa.say(it.p);
      if (tr.bins && pa.type !== 'category') { const lo = it.p - tr.bins.size / 2, hi = it.p + tr.bins.size / 2; title = Number.isInteger(tr.bins.size) && Math.abs(lo % 1) === 0.5 && pa.type === 'linear' ? (tr.bins.size === 1 ? pa.say(it.p) : `${pa.say(lo + 0.5)} – ${pa.say(hi - 0.5)}`) : `${pa.say(lo)} – ${pa.say(hi)}`; }
      const rows = [{ c: colour, label, value: tr.funnel ? plainNumber(it.v) : va.say(va.type === 'log' ? Math.log10(it.v) : it.v) }];
      if (it.kind && it.kind !== 'total') rows.push({ c: null, label: 'total', value: plainNumber(it.hi) });
      tip(panel, { x: px, y: py, rect: [x, y, w, h], r: 0, key: it.p, across: H ? 'y' : 'x', title, colour, rows: tipRows(tr, it.i, rows, { x: H ? it.v : pa.say(it.p), y: H ? pa.say(it.p) : it.v, value: it.v, label: pa.say(it.p), text: at(t.text, it.i), customdata: at(t.customdata, it.i), name: tr.name }) });
    }
  }

  function drawBoxes(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, pa = tr.pa, va = tr.va, H = tr.horizontal, violin = tr.type === 'violin';
    const marker = isObj(t.marker) ? t.marker : {}, stroke = { stroke: tr.colour, 'stroke-width': tr.lineWidth };
    const opacity = toNum(tr.opacity) < 1 ? +tr.opacity : null;
    if (opacity != null) stroke.opacity = opacity;
    // (place across, value) as a point of the drawing.
    const pt = (p, v) => H ? [r1(v), r1(p)] : [r1(p), r1(v)];
    const seg = (p0, v0, p1, v1, s) => { const a = pt(p0, v0), b = pt(p1, v1); f.line(a[0], a[1], b[0], b[1], s || stroke); };
    const dotR = toNum(marker.size) > 0 ? +marker.size / 2 : Math.max(2, env.dot * 0.72), dotFill = env.colour(typeof marker.color === 'string' ? marker.color : null, tr.colour);
    for (const g of tr.groups) {
      const st = g.stats, c = pa.c2p(g.p + tr.boff), half = Math.abs(pa.c2p(g.p + tr.boff + tr.bw / 2) - c), v = va.c2p;
      const side = violin ? t.side || 'both' : 'both';
      let reach = half;
      if (violin) {
        const k = half / g.peak * (t.scalemode === 'count' ? st.n / tr.biggest : 1), sign = Math.sign(pa.c2p(1) - pa.c2p(0)) || 1;
        const edge = dir => g.kde.map(([val, d]) => pt(c + dir * sign * d * k, v(val)));
        const pts = side === 'positive' ? [pt(c, v(g.kde[0][0])), ...edge(1), pt(c, v(g.kde[g.kde.length - 1][0]))] : side === 'negative' ? [pt(c, v(g.kde[0][0])), ...edge(-1), pt(c, v(g.kde[g.kde.length - 1][0]))] : [...edge(1), ...edge(-1).reverse()];
        f.polygon(pts, Object.assign({ fill: tr.fillColour, 'stroke-linejoin': 'round' }, stroke));
        const inner = isObj(t.box) && t.box.visible, bw = half * clamp(isObj(t.box) && toNum(t.box.width) > 0 ? +t.box.width : 0.22, 0.05, 1);
        const span = side === 'positive' ? [c, c + sign * bw] : side === 'negative' ? [c - sign * bw, c] : [c - bw / 2, c + bw / 2];
        if (inner) {
          seg(c, v(st.lf), c, v(st.uf), { stroke: tr.colour, 'stroke-width': 1 });
          const a = pt(span[0], v(st.q3)), b = pt(span[1], v(st.q1));
          f.rect(Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.abs(b[0] - a[0]), Math.abs(b[1] - a[1]), { fill: 'card', stroke: tr.colour, 'stroke-width': 1.2, rx: 1.5 });
          seg(span[0], v(st.med), span[1], v(st.med), { stroke: tr.colour, 'stroke-width': 2 });
        }
        if (isObj(t.meanline) && t.meanline.visible) {
          const d = g.kde.reduce((best, k2) => Math.abs(k2[0] - st.mean) < Math.abs(best[0] - st.mean) ? k2 : best, g.kde[0])[1] * k;
          seg(side === 'positive' ? c : c - sign * d, v(st.mean), side === 'negative' ? c : c + sign * d, v(st.mean), { stroke: tr.colour, 'stroke-width': 1.5, 'stroke-dasharray': '4 3' });
        }
        reach = half;
      } else {
        const ww = half * clamp(isFinite(toNum(t.whiskerwidth)) ? +t.whiskerwidth : 0.5, 0, 1);
        seg(c, v(st.q3), c, v(st.uf)); seg(c, v(st.q1), c, v(st.lf));
        if (ww) { seg(c - ww, v(st.uf), c + ww, v(st.uf)); seg(c - ww, v(st.lf), c + ww, v(st.lf)); }
        const a = pt(c - half, v(st.q3)), b = pt(c + half, v(st.q1));
        const s = Object.assign({ fill: tr.fillColour, rx: 2 }, stroke);
        f.rect(Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(1, Math.abs(b[0] - a[0])), Math.max(1, Math.abs(b[1] - a[1])), s);
        seg(c - half, v(st.med), c + half, v(st.med), { stroke: tr.colour, 'stroke-width': tr.lineWidth + 1 });
        if (t.boxmean && isFinite(st.mean)) {
          const dashed = { stroke: tr.colour, 'stroke-width': 1.2, 'stroke-dasharray': '3 3' };
          if (t.boxmean === 'sd' && isFinite(st.sd)) f.polygon([pt(c, v(st.mean + st.sd)), pt(c + half, v(st.mean)), pt(c, v(st.mean - st.sd)), pt(c - half, v(st.mean))], Object.assign({ fill: 'none' }, dashed));
          seg(c - half, v(st.mean), c + half, v(st.mean), dashed);
        }
      }
      // The points: beside the box when all are shown, on its line when only the outliers are.
      if (tr.points && st.sorted.length) {
        const every = tr.points === 'all', shown = every ? st.sorted : st.outliers;
        const jitter = isFinite(toNum(t.jitter)) ? clamp(+t.jitter, 0, 1) : every ? 0.3 : 0, where = isFinite(toNum(t.pointpos)) ? clamp(+t.pointpos, -2, 2) : every ? (violin ? 0 : -1.8) : 0;
        const s = { fill: dotFill, stroke: 'none', opacity: isFinite(toNum(marker.opacity)) ? +marker.opacity : every ? 0.7 : 0.9 };
        // (Kept inside the plot: a cloud beside the first box doesn't sit on the axis's labels.)
        const [pl, ptop, pr, pb] = panel.rect, across = p => H ? clamp(p, ptop + dotR + 1, pb - dotR - 1) : clamp(p, pl + dotR + 1, pr - dotR - 1);
        shown.forEach((val, i) => { const q = pt(across(c + where * half + jitterAt(i + tr.i * 977) * jitter * 2 * half), v(val)); f.circle(q[0], q[1], r1(dotR), s); });
        if (hoverable(tr) && !every) for (const val of shown) { const q = pt(c, v(val)); tip(panel, { x: q[0], y: q[1], r: dotR + 1, key: g.p, title: pa.say(g.p), colour: tr.colour, rows: [{ c: tr.colour, label: tr.name || 'outlier', value: va.say(val) }] }); }
      }
      if (hoverable(tr)) {
        const a = pt(c - reach, v(st.uf)), b = pt(c + reach, v(st.lf)), m = pt(c, v(st.med));
        const rows = [['max', st.uf], ['q3', st.q3], ['median', st.med], ['q1', st.q1], ['min', st.lf]].filter(r => isFinite(r[1])).map(([label, val]) => ({ c: null, label, value: va.say(val) }));
        if ((t.boxmean || (isObj(t.meanline) && t.meanline.visible)) && isFinite(st.mean)) rows.push({ c: null, label: 'mean', value: va.say(st.mean) });
        const head = pa.say(g.p), name = tr.name != null && tr.name !== head ? ` · ${tr.name}` : '';
        tip(panel, { x: m[0], y: m[1], rect: [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.abs(b[0] - a[0]), Math.abs(b[1] - a[1])], r: 3, key: g.p, across: H ? 'y' : 'x', title: head + name, colour: tr.colour, rows });
      }
    }
  }

  function drawCandles(P, panel, tr) {
    const env = P.env, f = env.f, xa = tr.xa, ya = tr.ya, t = tr.t, ohlc = tr.type === 'ohlc';
    const [, T, , B] = panel.rect;
    tr.x.forEach((xc, i) => {
      const o = ya.c2p(tr.open[i]), h = ya.c2p(tr.high[i]), l = ya.c2p(tr.low[i]), c = ya.c2p(tr.close[i]), x = xa.c2p(xc);
      if (![o, h, l, c, x].every(isFinite)) return;
      const half = clamp(Math.abs(xa.c2p(xc + tr.slot * 0.32) - x), 1, 14), up = tr.close[i] >= tr.open[i], colour = up ? tr.up : tr.down;
      if (ohlc) {
        const s = { stroke: colour, 'stroke-width': 1.5 };
        f.line(r1(x), r1(h), r1(x), r1(l), s); f.line(r1(x - half), r1(o), r1(x), r1(o), s); f.line(r1(x), r1(c), r1(x + half), r1(c), s);
      } else {
        f.line(r1(x), r1(h), r1(x), r1(l), { stroke: colour, 'stroke-width': 1.2 });
        f.rect(r1(x - half), r1(Math.min(o, c)), r1(half * 2), r1(Math.max(1, Math.abs(c - o))), { fill: colour, stroke: 'none', rx: Math.min(1.5, half / 2) });
      }
      if (hoverable(tr)) tip(panel, { x, y: c, rect: [x - half, Math.min(h, l), half * 2, Math.abs(l - h)], r: 0, key: xc, across: 'x', title: xa.say(xc) + (tr.name != null && !P.single ? ` · ${tr.name}` : ''), colour, rows: [['open', tr.open[i]], ['high', tr.high[i]], ['low', tr.low[i]], ['close', tr.close[i]]].map(([label, v]) => ({ c: null, label, value: ya.say(v) })) });
    });
  }

  // Which cell of sorted (either way) edges a place falls in; −1 outside.
  function cellAt(edges, c) {
    const n = edges.length - 1, up = edges[n] > edges[0];
    if (up ? c < edges[0] || c > edges[n] : c > edges[0] || c < edges[n]) return -1;
    let lo = 0, hi = n - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (up ? edges[mid] <= c : edges[mid] >= c) lo = mid; else hi = mid - 1; }
    return lo;
  }
  function drawHeatmap(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, xa = tr.xa, ya = tr.ya, { z, rows, cols, xe, ye } = tr;
    const xp = xe.map(xa.c2p), yp = ye.map(ya.c2p);
    const gapX = Math.max(0, toNum(t.xgap) || 0), gapY = Math.max(0, toNum(t.ygap) || 0), wordy = (t.text != null || t.texttemplate != null) && tr.type === 'heatmap';
    const even = e => { const d = (e[e.length - 1] - e[0]) / (e.length - 1); return e.every((v, i) => Math.abs(v - (e[0] + i * d)) <= Math.abs(d) * 1e-6); };
    const cells = rows * cols, picture = !wordy && !gapX && !gapY && even(xp) && even(yp) && (cells > 400 || t.zsmooth === 'best' || t.zsmooth === 'fast');
    if (picture || cells > 40000) {
      if (cells > 40000 && !picture) env.kit.problem(`a ${tr.type} of ${rows} × ${cols} cells is drawn as a picture: its text and gaps aren't`);
      // Pixels: the picture's first row is its top, its first column its left.
      const flipX = xp[cols] < xp[0], flipY = yp[rows] < yp[0];
      const data = Array.from({ length: rows }, (_, r) => { const row = z[flipY ? rows - 1 - r : r]; return flipX ? row.slice().reverse() : row; });
      const x = Math.min(xp[0], xp[cols]), y = Math.min(yp[0], yp[rows]);
      f.image(r1(x), r1(y), r1(Math.abs(xp[cols] - xp[0])), r1(Math.abs(yp[rows] - yp[0])), { data, scale: tr.scale }, t.zsmooth === 'best' || t.zsmooth === 'fast' ? { 'image-rendering': 'auto' } : undefined);
    } else {
      const font = isObj(t.textfont) ? t.textfont : {}, tight = !gapX && !gapY;
      for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) {
        const v = z[r][c];
        if (v == null) continue;
        const x0 = Math.min(xp[c], xp[c + 1]), y0 = Math.min(yp[r], yp[r + 1]), w = Math.abs(xp[c + 1] - xp[c]), h = Math.abs(yp[r + 1] - yp[r]);
        const colour = tr.scale(v);
        // Cells that touch overlap by a hair, so no seam shows between them.
        f.rect(r1(x0 + gapX / 2), r1(y0 + gapY / 2), r1(Math.max(1, w - gapX) + (tight && c < cols - 1 ? 0.6 : 0)), r1(Math.max(1, h - gapY) + (tight && r < rows - 1 ? 0.6 : 0)), { fill: colour, stroke: 'none', rx: tight ? 0 : Math.min(3, w / 4, h / 4) });
        if (wordy) {
          const own = t.text != null ? at(at(t.text, r), c) : null;
          const text = t.texttemplate != null ? plainText(fillTemplate(t.texttemplate, { z: v, text: own, x: xa.say(tr.xc[c]), y: ya.say(tr.yc[r]) })) : own == null ? '' : typeof own === 'number' ? plainNumber(own) : plainText(own);
          if (!text) continue;
          const size = toNum(font.size) > 0 ? clamp(+font.size, 7, 16) : clamp(Math.min(h * 0.45, 12), 8, 12);
          if (env.width(text, size) <= w - gapX - 4 && h - gapY >= size + 2) env.text(x0 + w / 2, y0 + h / 2 + size * 0.35, text, size, env.colour(font.color, env.onFill(colour)), 'middle');
        }
      }
    }
    if (hoverable(tr)) panel.finders.push((px, py) => {
      const c = cellAt(xp, px), r = cellAt(yp, py);
      if (c < 0 || r < 0 || z[r][c] == null) return null;
      const x0 = Math.min(xp[c], xp[c + 1]), y0 = Math.min(yp[r], yp[r + 1]), w = Math.abs(xp[c + 1] - xp[c]), h = Math.abs(yp[r + 1] - yp[r]);
      const colour = tr.scale(z[r][c]), sayEdge = (ax, e, i, centre) => ax.type === 'category' || tr.type !== 'histogram2d' ? ax.say(centre[i]) : `${ax.say(e[i])} – ${ax.say(e[i + 1])}`;
      const rows = [{ c: null, label: titleText(xa.lay.title) || 'x', value: sayEdge(xa, xe, c, tr.xc) }, { c: null, label: titleText(ya.lay.title) || 'y', value: sayEdge(ya, ye, r, tr.yc) }, { c: colour, label: tr.type === 'histogram2d' ? 'count' : 'z', value: plainNumber(z[r][c]) }];
      return { x: x0 + w / 2, y: y0 + h / 2, outline: [x0, y0, w, h], r: 0, title: tr.name != null ? tr.name : null, colour, rows: tipRows(tr, 0, rows, { x: xa.say(tr.xc[c]), y: ya.say(tr.yc[r]), z: z[r][c], text: t.text != null ? at(at(t.text, r), c) : null, name: tr.name }), dist: 0 };
    });
  }

  function drawContour(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, xa = tr.xa, ya = tr.ya, { z, rows, cols, xc, yc, levels } = tr;
    const c = isObj(t.contours) ? t.contours : {}, line = isObj(t.line) ? t.line : {};
    // Grid coordinates (a fraction between samples) to the drawing's.
    const along = (centres, ax) => g => { const i = clamp(Math.floor(g), 0, centres.length - 2), k = g - i; return ax.c2p(centres.length > 1 ? centres[i] + (centres[i + 1] - centres[i]) * k : centres[0]); };
    const gx = along(xc, xa), gy = along(yc, ya);
    const pathOf = (lines, close) => lines.map(l => 'M' + l.map(p => r1(gx(p[0])) + ',' + r1(gy(p[1]))).join('L') + (close ? 'Z' : '')).join('');
    const bandColour = tr.bandColour, traced = new Map();
    // Each level traced once, for its band and for its line.
    const trace = level => { let t = traced.get(level); if (!t) { t = contourLevel(z, rows, cols, level); traced.set(level, t); } return t; };
    if (tr.coloring === 'heatmap') {
      // The samples made finer between themselves, as a smooth picture exactly over the plot.
      const nx = Math.min(240, Math.max(48, (cols - 1) * 6 + 1)), ny = Math.min(240, Math.max(48, (rows - 1) * 6 + 1));
      const flipX = gx(cols - 1) < gx(0), flipY = gy(rows - 1) < gy(0);
      const data = Array.from({ length: ny }, (_, j) => {
        const gr = (flipY ? ny - 1 - j : j) / (ny - 1) * (rows - 1), r0 = Math.min(rows - 2, Math.floor(gr)), kr = gr - r0;
        return Array.from({ length: nx }, (_, i) => {
          const gc = (flipX ? nx - 1 - i : i) / (nx - 1) * (cols - 1), c0 = Math.min(cols - 2, Math.floor(gc)), kc = gc - c0;
          const a = z[r0][c0], b = z[r0][c0 + 1], d = z[r0 + 1][c0], e = z[r0 + 1][c0 + 1];
          return a == null || b == null || d == null || e == null ? null : (a * (1 - kc) + b * kc) * (1 - kr) + (d * (1 - kc) + e * kc) * kr;
        });
      });
      if (rows > 1 && cols > 1) f.image(r1(Math.min(gx(0), gx(cols - 1))), r1(Math.min(gy(0), gy(rows - 1))), r1(Math.abs(gx(cols - 1) - gx(0))), r1(Math.abs(gy(rows - 1) - gy(0))), { data, scale: tr.scale }, { 'image-rendering': 'auto' });
    } else if (tr.coloring === 'fill') {
      // Bands painted lowest first: each level's region covers the one below it.
      const base = contourLevel(z, rows, cols, -Infinity);
      if (base.loops.length) f.path(pathOf(base.loops, true), { fill: bandColour(-1), stroke: 'none' });
      levels.forEach((level, k) => { const region = trace(level); if (region.loops.length) f.path(pathOf(region.loops, true), { fill: bandColour(k), stroke: 'none' }); });
    }
    const labels = [], placed = [];
    if (c.showlines !== false || tr.coloring === 'lines' || tr.coloring === 'none') {
      const dash = dashOf(line.dash), own = env.colour(line.color, null);
      levels.forEach((level, k) => {
        const found = trace(level).lines;
        if (!found.length) return;
        const stroke = tr.coloring === 'lines' ? tr.scale(level) : own || (tr.coloring === 'none' ? tr.hue : 'card/55');
        const s = { fill: 'none', stroke, 'stroke-width': toNum(line.width) > 0 ? +line.width : tr.coloring === 'lines' || tr.coloring === 'none' ? 1.6 : 0.8, 'stroke-linejoin': 'round' };
        if (dash) s['stroke-dasharray'] = dash;
        f.path(pathOf(found, false), s);
        if (c.showlabels) labels.push([level, k, found, stroke]);
      });
    }
    // A level's number on its longest line, where there is room.
    const [L, T, R, B] = panel.rect, say = c.labelformat ? d3format(c.labelformat) || plainNumber : v => plainNumber(+v.toPrecision(6));
    const fontSize = isObj(c.labelfont) && toNum(c.labelfont.size) > 0 ? clamp(+c.labelfont.size, 8, 14) : 10;
    for (const [level, k, found, stroke] of labels) {
      const text = say(level), tw = env.width(text, fontSize);
      const longest = found.map(l => { const pts = l.map(p => [gx(p[0]), gy(p[1])]); let len = 0; for (let i = 1; i < pts.length; i++) len += Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]); return [len, pts]; }).sort((a, b) => b[0] - a[0])[0];
      if (!longest || longest[0] < tw * 2.5) continue;
      // Tried at the middle, then at a third and two thirds along.
      for (const frac of [0.5, 0.3, 0.7, 0.15, 0.85]) {
        let want = longest[0] * frac, x = null, y = null;
        const pts = longest[1];
        for (let i = 1; i < pts.length; i++) { const d = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]); if (want <= d) { const u = d ? want / d : 0; x = pts[i - 1][0] + (pts[i][0] - pts[i - 1][0]) * u; y = pts[i - 1][1] + (pts[i][1] - pts[i - 1][1]) * u; break; } want -= d; }
        if (x == null) continue;
        const box = [x - tw / 2 - 3, y - fontSize / 2 - 2, tw + 6, fontSize + 4];
        if (box[0] < L + 2 || box[0] + box[2] > R - 2 || box[1] < T + 2 || box[1] + box[3] > B - 2) continue;
        if (placed.some(q => box[0] < q[0] + q[2] + 4 && q[0] < box[0] + box[2] + 4 && box[1] < q[1] + q[3] + 2 && q[1] < box[1] + box[3] + 2)) continue;
        placed.push(box);
        if (tr.coloring === 'lines' || tr.coloring === 'none') { f.rect(r1(box[0]), r1(box[1]), r1(box[2]), r1(box[3]), { fill: 'card', stroke: 'none', rx: 2 }); env.text(x, y + fontSize * 0.35, text, fontSize, tr.coloring === 'lines' ? env.readable(stroke) : 'muted', 'middle'); }
        else env.text(x, y + fontSize * 0.35, text, fontSize, env.onFill(tr.coloring === 'fill' ? bandColour(k) : tr.scale(level)), 'middle', 600);
        break;
      }
    }
    if (hoverable(tr)) panel.finders.push((px, py) => {
      const near = (centres, ax, p) => { let best = 0, d = Infinity; centres.forEach((v, i) => { const q = Math.abs(ax.c2p(v) - p); if (q < d) { d = q; best = i; } }); return best; };
      const ci = near(xc, xa, px), ri = near(yc, ya, py);
      if (z[ri][ci] == null) return null;
      const colour = tr.scale(z[ri][ci]);
      return { x: xa.c2p(xc[ci]), y: ya.c2p(yc[ri]), r: 3, title: tr.name != null ? tr.name : null, colour, dist: Math.hypot(xa.c2p(xc[ci]) - px, ya.c2p(yc[ri]) - py) * 0.5,
        rows: tipRows(tr, 0, [{ c: null, label: titleText(xa.lay.title) || 'x', value: xa.say(xc[ci]) }, { c: null, label: titleText(ya.lay.title) || 'y', value: ya.say(yc[ri]) }, { c: colour, label: 'z', value: plainNumber(z[ri][ci]) }], { x: xa.say(xc[ci]), y: ya.say(yc[ri]), z: z[ri][ci], name: tr.name }) };
    });
  }
  const DRAW = { scatter: drawScatter, bar: drawBars, histogram: drawBars, waterfall: drawBars, funnel: drawBars, box: drawBoxes, violin: drawBoxes, candlestick: drawCandles, ohlc: drawCandles, heatmap: drawHeatmap, histogram2d: drawHeatmap, contour: drawContour };

  // ---------- traces with a place of their own: pies, polar plots, flows, hierarchies, gauges, tables ----------
  function drawPie(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, [L, T, R, B] = panel.rect, marker = isObj(t.marker) ? t.marker : {};
    const labels = t.labels != null ? list(t.labels) : list(t.values).map((_, i) => i), values = t.values != null ? list(t.values).map(toNum) : labels.map(() => 1);
    let items = labels.map((label, i) => ({ i, label: String(label), v: Math.max(0, isFinite(values[i]) ? values[i] : 0) }));
    const total = sum(items.map(s => s.v)) || 1;
    if (t.sort !== false && !tr.unsorted) items = items.slice().sort((a, b) => b.v - a.v);
    items.forEach((s, k) => { s.colour = env.colour(at(marker.colors, s.i), CHART_HUES[k % CHART_HUES.length]); s.share = s.v / total; });
    tr.slices = items;
    const title = titleText(t.title), titleH = title ? 20 : 0;
    const info = String(t.textinfo != null ? t.textinfo : tr.quiet ? 'none' : 'percent'), where = t.textposition || 'auto', size = SIZE.value;
    const say = s => {
      if (t.texttemplate != null) return plainText(fillTemplate(at(t.texttemplate, s.i), { label: s.label, value: s.v, percent: s.share, text: at(t.text, s.i) }));
      if (info === 'none' || where === 'none') return '';
      const parts = [];
      for (const part of info.split('+')) {
        if (part === 'label') parts.push(s.label);
        else if (part === 'value') parts.push(plainNumber(s.v));
        else if (part === 'percent') parts.push(d3format(s.share < 0.1 && s.share > 0 ? '.1~%' : '.0%')(s.share));
        else if (part === 'text' && t.text != null) parts.push(String(at(t.text, s.i)));
      }
      return parts.join(' ');
    };
    const hole = clamp(toNum(t.hole) || 0, 0, 0.92), w = R - L, h = B - T - titleH, pulls = items.map(s => clamp(toNum(at(t.pull, s.i)) || 0, 0, 1));
    const clockwise = t.direction === 'clockwise', rotation = (toNum(t.rotation) || 0) * Math.PI / 180;
    // Angles run clockwise from twelve o'clock, as Plotly's; on screen that is from −90°.
    const place = r => {
      let a = rotation + (clockwise ? 0 : (items.length ? items[0].share * 2 * Math.PI : 0));
      for (const s of items) {
        const da = s.share * 2 * Math.PI;
        if (clockwise) { s.a0 = a; s.a1 = a + da; a += da; } else { s.a1 = a; s.a0 = a - da; a -= da; }
        s.mid = (s.a0 + s.a1) / 2 - Math.PI / 2;
        s.text = say(s);
        const at_ = r * (hole > 0 ? (1 + hole) / 2 : 0.64), room = s.share >= 0.999 ? r * 1.2 : 2 * at_ * Math.sin(Math.min(Math.PI, da) / 2) * 0.92, deep = r * (1 - hole) - 8;
        s.inside = !!s.text && where !== 'outside' && env.width(s.text, size) <= Math.min(room, Math.max(deep, hole > 0 ? 0 : r)) && da * at_ >= size * 0.9;
        s.outside = !!s.text && !s.inside && where !== 'inside';
      }
    };
    let r = Math.max(8, Math.min(w, h) / 2 - 3 - Math.max(0, ...pulls) * Math.min(w, h) / 2 * 0.25);
    place(r);
    const outer = items.filter(s => s.outside);
    if (outer.length) { r = Math.max(8, Math.min(w / 2 - Math.max(...outer.map(s => env.width(s.text, size))) - 14, h / 2 - size - 8) / (1 + Math.max(0, ...pulls) * 0.25)); place(r); }
    const cx = (L + R) / 2, cy = T + titleH + h / 2;
    if (title) env.text(cx, T + 13, env.fit(title, w, SIZE.label), SIZE.label, 'muted', 'middle');
    const ml = isObj(marker.line) ? marker.line : {}, stroke = { stroke: env.colour(ml.color, 'card'), 'stroke-width': isFinite(toNum(ml.width)) ? +ml.width : 1.5, 'stroke-linejoin': 'round' };
    const opacity = toNum(tr.opacity) < 1 ? +tr.opacity : null;
    items.forEach((s, k) => {
      if (!(s.share > 0)) return;
      const pull = pulls[k] * r * 0.25, ox = Math.cos(s.mid) * pull, oy = Math.sin(s.mid) * pull;
      s.cx = cx + ox; s.cy = cy + oy;
      const style = Object.assign({ fill: s.colour }, stroke);
      if (opacity != null) style.opacity = opacity;
      f.path(sectorPath(s.cx, s.cy, r * hole, r, s.a0 - Math.PI / 2, s.a1 - Math.PI / 2), style);
    });
    const taken = [];
    for (const s of items) {
      if (!(s.share > 0) || !s.text) continue;
      if (s.inside) { const d = s.share >= 0.999 && !hole ? 0 : r * (hole > 0 ? (1 + hole) / 2 : 0.64); env.text(s.cx + Math.cos(s.mid) * d, s.cy + Math.sin(s.mid) * d + size * 0.35, s.text, size, env.onFill(s.colour), 'middle', 600); }
      else if (s.outside) {
        // Outside: beside the slice, on a short leader; moved down past a label already there.
        const right = Math.cos(s.mid) >= 0, tw = env.width(s.text, size), ex = s.cx + Math.cos(s.mid) * (r + 5), ey = s.cy + Math.sin(s.mid) * (r + 5);
        let x = ex + (right ? 5 : -5), y = ey + size * 0.35;
        const hit = () => taken.some(q => (right ? x : x - tw) < q[0] + q[2] + 3 && q[0] < (right ? x + tw : x) + 3 && y - size < q[1] + q[3] && q[1] < y + 2);
        for (let tries = 0; tries < 8 && hit(); tries++) y += Math.sin(s.mid) >= 0 ? size + 1 : -(size + 1);
        if (hit() || y < size || y > env.H - 2) continue;
        x = right ? Math.min(x, env.W - tw - 2) : Math.max(x, tw + 2);
        taken.push([right ? x : x - tw, y - size, tw, size + 2]);
        f.line(r1(s.cx + Math.cos(s.mid) * (r + 1)), r1(s.cy + Math.sin(s.mid) * (r + 1)), r1(ex), r1(ey), { stroke: 'faint', 'stroke-width': 1 });
        env.text(x, y, s.text, size, 'muted', right ? 'start' : 'end');
      }
    }
    if (hoverable(tr)) for (const s of items) {
      if (!(s.share > 0)) continue;
      const d = r * (1 + hole) / 2;
      tip(panel, { x: s.cx + Math.cos(s.mid) * d, y: s.cy + Math.sin(s.mid) * d, r: 3, title: s.label, colour: s.colour, hit: (px, py) => inSector(px, py, s.cx, s.cy, r * hole, r, s.a0 - Math.PI / 2, s.a1 - Math.PI / 2),
        rows: tipRows(tr, s.i, [{ c: s.colour, label: tr.name || 'value', value: plainNumber(s.v) }, { c: null, label: 'share', value: d3format('.1%')(s.share) }], { label: s.label, value: s.v, percent: s.share, text: at(t.text, s.i), name: tr.name }) });
    }
    return { cx, cy, r, box: panel.rect.slice(), slices: items.map(s => ({ label: s.label, value: s.v, start: s.a0 - Math.PI / 2, end: s.a1 - Math.PI / 2 })) };
  }

  function drawPolar(P, panel) {
    const env = P.env, f = env.f, [L, T, R, B] = panel.rect, lay = panel.lay, ang = isObj(lay.angularaxis) ? lay.angularaxis : {}, rad = isObj(lay.radialaxis) ? lay.radialaxis : {};
    const traces = panel.traces;
    // The angular axis: names around the circle, or degrees.
    const thetas = traces.flatMap(tr => tr.t.theta != null ? list(tr.t.theta) : []);
    const named = ang.type === 'category' || (ang.type == null && thetas.some(v => typeof v === 'string' && !isFinite(+v)));
    const cats = new Map(), names = [];
    if (named) { for (const v of [...list(ang.categoryarray), ...thetas]) { const k = String(v); if (!cats.has(k)) { cats.set(k, names.length); names.push(k); } } }
    const period = named ? Math.max(1, toNum(ang.period) || names.length) : 360;
    const radians = t => (t.thetaunit || ang.thetaunit) === 'radians';
    const degrees = (tr, v) => named ? (cats.has(String(v)) ? cats.get(String(v)) : toNum(v)) * 360 / period : toNum(v) * (radians(tr.t) ? 180 / Math.PI : 1);
    const turn = ang.direction === 'clockwise' ? -1 : 1, rotation = isFinite(toNum(ang.rotation)) ? +ang.rotation : turn < 0 ? 90 : 0;
    // A data angle (degrees) as the drawing's angle: clockwise from the positive x axis, as SVG's arcs run.
    const screen = deg => -(rotation + turn * deg) * Math.PI / 180;
    // The radial axis.
    const bars = traces.filter(tr => tr.type === 'barpolar'), stack = (lay.barmode || 'stack') !== 'overlay';
    const tops = new Map();
    for (const tr of traces) {
      const t = tr.t, n = Math.max(t.r != null ? list(t.r).length : 0, t.theta != null ? list(t.theta).length : 0);
      tr.rv = t.r != null ? list(t.r).map(toNum) : Array.from({ length: n }, (_, i) => (toNum(t.r0) || 0) + i * (toNum(t.dr) || 1));
      tr.deg = t.theta != null ? list(t.theta).map(v => degrees(tr, v)) : tr.rv.map((_, i) => (toNum(t.theta0) || 0) + i * (isFinite(toNum(t.dtheta)) ? +t.dtheta : 360 / Math.max(1, n)));
      if (tr.type === 'barpolar') {
        tr.spans = tr.rv.map((v, i) => { const k = Math.round(tr.deg[i] * 1000), base = toNum(at(t.base, i)); if (isFinite(base) || !stack) return [isFinite(base) ? base : 0, (isFinite(base) ? base : 0) + v]; const lo = tops.get(k) || 0; tops.set(k, lo + v); return [lo, lo + v]; });
      }
    }
    const all = traces.flatMap(tr => tr.spans ? tr.spans.flat() : tr.rv).filter(isFinite);
    let lo = Math.min(0, ...all), hi = Math.max(...all, lo + 1e-9);
    if (!all.length) { lo = 0; hi = 1; }
    const w = R - L, h = B - T;
    const given = isList(rad.range) ? rad.range.map(toNum) : [];
    const count = clamp(Math.round(Math.min(w, h) / 90), 2, 5);
    if (isFinite(given[0]) && isFinite(given[1])) { lo = given[0]; hi = given[1]; }
    else { const step = +rad.dtick > 0 ? +rad.dtick : niceStep((hi - lo) / count); hi = Math.ceil(hi / step - 1e-9) * step; lo = lo < 0 ? Math.floor(lo / step + 1e-9) * step : 0; if (isFinite(given[0])) lo = given[0]; if (isFinite(given[1])) hi = given[1]; }
    if (!(hi > lo)) hi = lo + 1;
    const rstep = +rad.dtick > 0 ? +rad.dtick : niceStep((hi - lo) / count);
    let rticks = rad.tickvals != null ? list(rad.tickvals).map(toNum).filter(v => v >= lo && v <= hi) : stepTicks(lo, hi, rstep, toNum(rad.tick0) || 0);
    const rformat = (rad.tickformat && d3format(rad.tickformat)) || tickNumber(rstep, Math.max(Math.abs(lo), Math.abs(hi)));
    const rsay = v => (rad.tickprefix || '') + (typeof rad._callback === 'function' ? String(rad._callback(v)) : rformat(v)) + (rad.ticksuffix || '');
    // The angular ticks and how much room their labels need around the circle.
    let aticks;
    if (named) aticks = names.map((name, i) => ({ deg: i * 360 / period, text: ang.ticktext != null && list(ang.ticktext)[i] != null ? plainText(list(ang.ticktext)[i]) : name }));
    else if (ang.tickvals != null) aticks = list(ang.tickvals).map((v, i) => ({ deg: toNum(v) * ((ang.thetaunit === 'radians') ? 180 / Math.PI : 1), text: ang.ticktext != null ? plainText(list(ang.ticktext)[i]) : plainNumber(toNum(v)) + '°' }));
    else {
      const step = +ang.dtick > 0 ? +ang.dtick : Math.min(w, h) < 220 ? 90 : 45;
      // Degrees, or with thetaunit: 'radians' fractions of π.
      const pi = d => { const n = Math.round(d / 15), g = (a, b) => b ? g(b, a % b) : a, k = g(n, 12) || 1, top = n / k, under = 12 / k; return Math.abs(d - n * 15) > 1e-6 ? plainNumber(d * Math.PI / 180) : n === 0 ? '0' : (top === 1 ? '' : top) + 'π' + (under === 1 ? '' : '/' + under); };
      aticks = stepTicks(0, 360 - 1e-6, step).map(d => ({ deg: d, text: ang.thetaunit === 'radians' ? pi(d) : plainNumber(d) + '°' }));
    }
    const showA = ang.showticklabels !== false && ang.visible !== false, showR = rad.showticklabels !== false && rad.visible !== false;
    const size = SIZE.tick, most = Math.max(40, w * 0.22);
    for (const a of aticks) { a.show = env.fit(a.text, most, size); a.w = env.width(a.show, size); a.s = screen(a.deg); }
    // The largest circle whose labels still fit in the box.
    let radius = Math.min(w, h) / 2 - 4;
    if (showA) for (const a of aticks) {
      const cos = Math.cos(a.s), sin = Math.sin(a.s);
      const sideways = Math.abs(cos) < 0.3 ? a.w / 2 : a.w + 8;
      if (Math.abs(cos) > 0.05) radius = Math.min(radius, (w / 2 - (Math.abs(cos) < 0.3 ? a.w / 2 : sideways)) / Math.abs(cos));
      if (Math.abs(sin) > 0.05) radius = Math.min(radius, (h / 2 - size - 6) / Math.abs(sin));
    }
    radius = Math.max(12, radius);
    const hole = clamp(toNum(lay.hole) || 0, 0, 0.9), cx = (L + R) / 2, cy = (T + B) / 2;
    const rpx = v => radius * (hole + (1 - hole) * clamp((v - lo) / (hi - lo), 0, 1.02));
    const point = (deg, v) => { const a = screen(deg), r = rpx(v); return [cx + r * Math.cos(a), cy + r * Math.sin(a)]; };
    const linear = lay.gridshape === 'linear' && named;
    const ring = (v, s) => {
      if (linear) f.polygon(aticks.map(a => { const r = rpx(v); return [r1(cx + r * Math.cos(a.s)), r1(cy + r * Math.sin(a.s))]; }), Object.assign({ fill: 'none' }, s));
      else f.circle(r1(cx), r1(cy), r1(rpx(v)), Object.assign({ fill: 'none' }, s));
    };
    // Grid: spokes and rings in the grid's colour, the rim as an axis.
    if (ang.showgrid !== false && ang.visible !== false) for (const a of aticks) f.line(r1(cx + radius * hole * Math.cos(a.s)), r1(cy + radius * hole * Math.sin(a.s)), r1(cx + radius * Math.cos(a.s)), r1(cy + radius * Math.sin(a.s)), { stroke: 'line', 'stroke-width': 1 });
    if (rad.showgrid !== false && rad.visible !== false) for (const v of rticks) if (v > lo && v < hi) ring(v, { stroke: 'line', 'stroke-width': 1 });
    if (ang.showline !== false) ring(hi, { stroke: 'faint', 'stroke-width': 1 });
    // The traces.
    const barDegrees = (() => { const ds = [...new Set(bars.flatMap(tr => tr.deg.filter(isFinite).map(d => Math.round(d * 1000) / 1000)))].sort((a, b) => a - b); let least = 360; for (let i = 1; i < ds.length; i++) least = Math.min(least, ds[i] - ds[i - 1]); if (ds.length > 1) least = Math.min(least, 360 - (ds[ds.length - 1] - ds[0])); return least; })();
    const bargap = clamp(isFinite(toNum(lay.bargap)) ? +lay.bargap : panel.flush ? 0 : 0.1, 0, 0.9);
    for (const tr of traces) {
      const t = tr.t, marker = isObj(t.marker) ? t.marker : {}, line = isObj(t.line) ? t.line : {};
      const opacity = toNum(tr.opacity) < 1 ? +tr.opacity : null;
      if (tr.type === 'barpolar') {
        tr.mc = markerColours(env, marker, env.colour(typeof marker.color === 'string' ? marker.color : null, tr.hue));
        tr.colour = tr.mc.colour; tr.legend = 'bar';
        const ml = isObj(marker.line) ? marker.line : {};
        tr.spans.forEach(([a, b], i) => {
          const deg = tr.deg[i];
          if (!isFinite(deg) || !isFinite(a) || !isFinite(b)) return;
          const width = (isFinite(toNum(at(t.width, i))) ? +at(t.width, i) * (radians(t) && !named ? 180 / Math.PI : 1) : barDegrees * (1 - bargap)), colour = tr.mc.colours ? tr.mc.colours[i] || tr.colour : tr.colour;
          const a0 = screen(deg - width / 2), a1 = screen(deg + width / 2), s = { fill: colour, stroke: env.colour(ml.color, 'card'), 'stroke-width': isFinite(toNum(ml.width)) ? +ml.width : 1, 'stroke-linejoin': 'round' };
          const mo = isFinite(toNum(marker.opacity)) ? +marker.opacity : opacity;
          if (mo != null) s.opacity = mo;
          f.path(sectorPath(cx, cy, rpx(Math.min(a, b)), rpx(Math.max(a, b)), a0, a1), s);
          const q = point(deg, (a + b) / 2);
          if (hoverable(tr)) tip(panel, { x: q[0], y: q[1], r: 3, title: named ? names[Math.round(deg * period / 360)] || '' : plainNumber(deg) + '°', colour, hit: (px, py) => inSector(px, py, cx, cy, rpx(Math.min(a, b)), rpx(Math.max(a, b)), a0, a1), rows: tipRows(tr, i, [{ c: colour, label: tr.name != null ? tr.name : 'r', value: rsay(tr.rv[i]) }], { r: tr.rv[i], theta: named ? names[Math.round(deg * period / 360)] : deg, name: tr.name, text: at(t.text, i) }) });
        });
        continue;
      }
      const mode = String(t.mode != null ? t.mode : tr.rv.length < 20 ? 'lines+markers' : 'lines');
      tr.lines = mode.includes('lines'); tr.markers = mode.includes('markers');
      tr.colour = env.colour(line.color, null) || env.colour(typeof marker.color === 'string' ? marker.color : null, null) || tr.hue;
      tr.legend = tr.lines ? (tr.markers ? 'line+marker' : 'line') : 'marker';
      const runs = [];
      let run = null;
      tr.rv.forEach((v, i) => { if (!isFinite(v) || !isFinite(tr.deg[i])) { if (!t.connectgaps) run = null; return; } if (!run) { run = []; runs.push(run); } const q = point(tr.deg[i], v); run.push([q[0], q[1], i]); });
      const closed = t.fill === 'toself' || t.fill === 'tonext' || tr.closed, width = toNum(line.width) >= 0 ? +line.width : 2.2, dash = dashOf(line.dash);
      const shape = line.shape === 'spline' ? 'spline' : 'linear';
      for (const pts of runs) {
        if (pts.length < 2) continue;
        // A closed spline wraps round, so its join is as smooth as the rest.
        let d;
        if (closed && shape === 'spline' && pts.length > 2) {
          const n = pts.length, k = clamp(line.smoothing == null ? 1 : +line.smoothing, 0, 1.3) / 6, q = i => pts[((i % n) + n) % n], xy = (x, y) => r1(x) + ',' + r1(y);
          d = 'M' + xy(pts[0][0], pts[0][1]);
          for (let i = 0; i < n; i++) { const a = q(i - 1), b = q(i), c = q(i + 1), e = q(i + 2); d += 'C' + xy(b[0] + (c[0] - a[0]) * k, b[1] + (c[1] - a[1]) * k) + ' ' + xy(c[0] - (e[0] - b[0]) * k, c[1] - (e[1] - b[1]) * k) + ' ' + xy(c[0], c[1]); }
        } else d = pathThrough(pts, shape, line.smoothing);
        if (closed) d += 'Z';
        const s = { fill: closed && t.fill != null && t.fill !== 'none' ? env.colour(t.fillcolor, tint(tr.colour, 22)) : 'none', stroke: tr.lines && width > 0 ? tr.colour : 'none', 'stroke-width': width, 'stroke-linejoin': 'round' };
        if (dash) s['stroke-dasharray'] = dash;
        if (opacity != null) s.opacity = opacity;
        if (s.fill !== 'none' || s.stroke !== 'none') f.path(d, s);
      }
      const sizes = markerRadii(env, marker, env.dot * 0.85), mc = markerColours(env, marker, env.colour(typeof marker.color === 'string' ? marker.color : null, tr.colour));
      const texts = mode.includes('text') ? pointTexts(tr, tr.rv.length, i => ({ r: tr.rv[i], theta: t.theta != null ? list(t.theta)[i] : tr.deg[i] })) : null;
      for (const [x, y, i] of runs.flat()) {
        const colour = mc.colours ? mc.colours[i] || mc.colour : mc.colour, r = sizes.rs ? sizes.rs[i] : sizes.r;
        if (tr.markers && r > 0) drawMarker(env, at(marker.symbol, i), x, y, r, colour, null, 0, isFinite(toNum(marker.opacity)) ? +marker.opacity : opacity);
        if (texts && texts[i]) { const tw = env.width(texts[i], SIZE.value); env.text(clamp(x, tw / 2 + 2, env.W - tw / 2 - 2), Math.max(SIZE.value, y - r - 4), texts[i], SIZE.value, 'ink', 'middle'); }
        if (hoverable(tr)) tip(panel, { x, y, r: Math.max(3, r), title: named ? names[Math.round(tr.deg[i] * period / 360)] || '' : plainNumber(tr.deg[i]) + '°', key: Math.round(tr.deg[i] * 1000), colour, rows: tipRows(tr, i, [{ c: colour, label: tr.name != null ? tr.name : 'r', value: rsay(tr.rv[i]) }], { r: tr.rv[i], theta: t.theta != null ? list(t.theta)[i] : tr.deg[i], name: tr.name, text: at(t.text, i) }) });
      }
    }
    // Labels, over the traces: the radial ones along their spoke, the angular ones outside the rim.
    if (showR) {
      const along = screen(isFinite(toNum(rad.angle)) ? +rad.angle : named ? aticks[0].deg : 0), ux = Math.cos(along), uy = Math.sin(along);
      // Beside the spoke: under it, or to its right where it runs up and down. The rim's label sits inside the rim.
      let nx = -uy, ny = ux;
      if (ny < -0.01 || (Math.abs(ny) <= 0.01 && nx < 0)) { nx = -nx; ny = -ny; }
      const widest = Math.max(0, ...rticks.map(v => env.width(rsay(v), 10)));
      const gap = rticks.length > 1 ? Math.abs(rpx(rticks[1]) - rpx(rticks[0])) : radius;
      const every = Math.max(1, Math.ceil((Math.abs(ux) * (widest + 6) + Math.abs(uy) * 13) / Math.max(1, gap)));
      rticks.forEach((v, i) => {
        if (v <= lo && hole === 0 || i % every) return;
        const text = rsay(v), tw = env.width(text, 10), r = rpx(v) - (rpx(v) > radius - tw / 2 - 4 ? Math.abs(ux) * (tw / 2 + 3) + Math.abs(uy) * 8 : 0), off = Math.abs(nx) * (tw / 2 + 5) + Math.abs(ny) * 9;
        const tx = cx + r * ux + nx * off, ty = cy + r * uy + ny * off;
        f.rect(r1(tx - tw / 2 - 2), r1(ty - 6.5), r1(tw + 4), 13, { fill: 'card/70', stroke: 'none', rx: 3 });
        env.text(tx, ty + 3.5, text, 10, 'muted', 'middle');
      });
    }
    if (showA) for (const a of aticks) {
      const cos = Math.cos(a.s), sin = Math.sin(a.s), x = cx + (radius + 7) * cos, y = cy + (radius + 7) * sin;
      const anchor = Math.abs(cos) < 0.3 ? 'middle' : cos > 0 ? 'start' : 'end';
      env.text(x, y + (sin < -0.5 ? -1 : sin > 0.5 ? size - 1 : size * 0.35), a.show, size, 'muted', anchor);
    }
    return { angle: v => screen(named ? (cats.has(String(v)) ? cats.get(String(v)) : toNum(v)) * 360 / period : toNum(v) * (ang.thetaunit === 'radians' ? 180 / Math.PI : 1)), radius: v => rpx(toNum(v)), point: (theta, v) => point(named ? (cats.has(String(theta)) ? cats.get(String(theta)) : toNum(theta)) * 360 / period : toNum(theta) * (ang.thetaunit === 'radians' ? 180 / Math.PI : 1), toNum(v)), cx, cy, r: radius, box: panel.rect.slice(), range: [lo, hi] };
  }

  function drawSankey(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, [L, T, R, B] = panel.rect, node = isObj(t.node) ? t.node : {}, link = isObj(t.link) ? t.link : {};
    if (t.orientation === 'v') env.kit.problem('sankey.orientation "v" isn\'t drawn: a sankey\'s flows run left to right (orientation: "h")');
    const labels = list(node.label), src = list(link.source).map(toNum), dst = list(link.target).map(toNum), val = list(link.value).map(toNum);
    const count = Math.max(labels.length, ...src.map(v => v + 1), ...dst.map(v => v + 1), 0);
    const nodes = Array.from({ length: count }, (_, i) => ({ i, label: labels[i] != null ? plainText(labels[i]) : '', ins: [], outs: [], depth: 0, colour: env.colour(at(node.color, i), CHART_HUES[i % CHART_HUES.length]) }));
    const links = [];
    src.forEach((s, k) => { const a = nodes[s], b = nodes[dst[k]]; if (a && b && a !== b && val[k] > 0) { const l = { k, s: a, t: b, v: val[k], label: at(link.label, k) }; links.push(l); a.outs.push(l); b.ins.push(l); } });
    // Columns: each node one past its furthest source; nodes nothing leaves go to the last.
    for (let pass = 0; pass < count; pass++) { let moved = false; for (const l of links) if (l.t.depth < l.s.depth + 1 && l.s.depth + 1 < count) { l.t.depth = l.s.depth + 1; moved = true; } if (!moved) break; }
    const used = nodes.filter(n => n.ins.length || n.outs.length), last = Math.max(0, ...used.map(n => n.depth));
    for (const n of used) { if (!n.outs.length && n.ins.length) n.depth = last; n.value = Math.max(sum(n.ins.map(l => l.v)), sum(n.outs.map(l => l.v))); }
    const columns = Array.from({ length: last + 1 }, (_, d) => used.filter(n => n.depth === d));
    const title = titleText(t.title), top = T + (title ? 18 : 2), height = B - top - 2;
    if (title) env.text(L, T + 12, env.fit(title, R - L, SIZE.label), SIZE.label, 'muted');
    const thick = clamp(toNum(node.thickness) || (R - L) * 0.028, 6, 30), pad = clamp(isFinite(toNum(node.pad)) ? +node.pad : 12, 2, Math.max(2, height / Math.max(1, Math.max(...columns.map(c => c.length)) * 1.5)));
    const scale = Math.min(...columns.filter(c => c.length).map(c => (height - (c.length - 1) * pad) / (sum(c.map(n => n.value)) || 1)));
    columns.forEach((col, d) => {
      const x = last ? L + (R - L - thick) * d / last : L;
      let y = top + (height - sum(col.map(n => n.value)) * scale - (col.length - 1) * pad) / 2;
      for (const n of col) { n.x0 = x; n.x1 = x + thick; n.h = Math.max(1, n.value * scale); n.y0 = y; y += n.h + pad; }
    });
    // Settle each column near its neighbours' flows, keeping nodes apart and in the box.
    const settle = col => {
      col.sort((a, b) => a.y0 - b.y0);
      let y = top;
      for (const n of col) { if (n.y0 < y) n.y0 = y; y = n.y0 + n.h + pad; }
      y = top + height;
      for (let i = col.length - 1; i >= 0; i--) { const n = col[i]; if (n.y0 + n.h > y) n.y0 = y - n.h; y = n.y0 - pad; }
    };
    const centre = n => n.y0 + n.h / 2;
    for (let pass = 0; pass < 8; pass++) {
      const forward = pass % 2 === 0, order = forward ? columns.slice(1) : columns.slice(0, -1).reverse();
      for (const col of order) {
        for (const n of col) { const ls = forward ? n.ins : n.outs, w = sum(ls.map(l => l.v)); if (w > 0) n.y0 += (sum(ls.map(l => centre(forward ? l.s : l.t) * l.v)) / w - centre(n)) * 0.6; }
        settle(col);
      }
    }
    for (const l of links) l.w = l.v * scale;
    for (const n of used) {
      n.outs.sort((a, b) => a.t.y0 - b.t.y0); n.ins.sort((a, b) => a.s.y0 - b.s.y0);
      let y = n.y0; for (const l of n.outs) { l.y0 = y + l.w / 2; y += l.w; }
      y = n.y0; for (const l of n.ins) { l.y1 = y + l.w / 2; y += l.w; }
    }
    const say = v => (t.valueformat && d3format(t.valueformat) ? d3format(t.valueformat)(v) : plainNumber(v)) + (t.valuesuffix || '');
    for (const l of links) {
      const x0 = l.s.x1, x1 = l.t.x0, xm = (x0 + x1) / 2, a = l.y0 - l.w / 2, b = l.y0 + l.w / 2, c = l.y1 - l.w / 2, d = l.y1 + l.w / 2;
      const colour = env.colour(at(link.color, l.k), tint(l.s.colour, 34));
      f.path(`M${r1(x0)},${r1(a)}C${r1(xm)},${r1(a)} ${r1(xm)},${r1(c)} ${r1(x1)},${r1(c)}L${r1(x1)},${r1(d)}C${r1(xm)},${r1(d)} ${r1(xm)},${r1(b)} ${r1(x0)},${r1(b)}Z`, { fill: colour, stroke: 'none' });
      // Where the ribbon's middle is at a place across: its curve, solved for x.
      const middle = px => { let lo = 0, hi = 1; for (let i = 0; i < 18; i++) { const u = (lo + hi) / 2, x = (1 - u) ** 3 * x0 + 3 * (1 - u) ** 2 * u * xm + 3 * (1 - u) * u * u * xm + u ** 3 * x1; if (x < px) lo = u; else hi = u; } const u = (lo + hi) / 2; return l.y0 + (l.y1 - l.y0) * (3 * u * u - 2 * u * u * u); };
      if (hoverable(tr)) tip(panel, { x: xm, y: (l.y0 + l.y1) / 2, r: 3, title: `${l.s.label} → ${l.t.label}`, colour: l.s.colour, hit: (px, py) => px >= x0 && px <= x1 && Math.abs(py - middle(px)) <= Math.max(2, l.w / 2), rows: tipRows(tr, l.k, [{ c: l.s.colour, label: l.label != null ? String(l.label) : 'flow', value: say(l.v) }], { value: l.v, label: l.label, source: { label: l.s.label }, target: { label: l.t.label } }) });
    }
    const ml = isObj(node.line) ? node.line : {}, lowest = new Map();
    for (const n of used) {
      f.rect(r1(n.x0), r1(n.y0), r1(thick), r1(n.h), { fill: n.colour, stroke: toNum(ml.width) > 0 ? env.colour(ml.color, 'card') : 'none', 'stroke-width': toNum(ml.width) || 0, rx: Math.min(2, n.h / 2) });
      if (hoverable(tr)) tip(panel, { x: n.x0 + thick / 2, y: centre(n), rect: [n.x0, n.y0, thick, n.h], r: 0, title: n.label, colour: n.colour, rows: [{ c: n.colour, label: 'total', value: say(n.value) }] });
    }
    // Names beside their nodes, towards the middle of the drawing; skipped where one would run into the one above.
    for (const col of columns) for (const n of col.slice().sort((a, b) => a.y0 - b.y0)) {
      if (!n.label) continue;
      const left = n.depth === last && last > 0, room = last ? (R - L - thick) / last - thick - 12 : R - L - thick - 8, y = centre(n) + 4;
      const key = n.depth, above = lowest.get(key);
      if (above != null && y - 11 < above) continue;
      lowest.set(key, y + 2);
      env.text(left ? n.x0 - 6 : n.x1 + 6, y, env.fit(n.label, Math.max(20, room), SIZE.tick), SIZE.tick, 'ink', left ? 'end' : 'start');
    }
    return { box: panel.rect.slice(), nodes: used.map(n => ({ label: n.label, index: n.i, x: n.x0, y: n.y0, width: thick, height: n.h, value: n.value })), links: links.map(l => ({ source: l.s.i, target: l.t.i, value: l.v, width: l.w, y0: l.y0, y1: l.y1 })) };
  }

  // labels/parents/values (Plotly's flat hierarchy) as a tree with totals.
  function hierarchyOf(tr) {
    const t = tr.t, labels = list(t.labels), ids = t.ids != null ? list(t.ids).map(String) : labels.map(String), parents = list(t.parents).map(p => p == null ? '' : String(p)), values = t.values != null ? list(t.values).map(toNum) : null;
    const nodes = ids.map((id, i) => ({ id, i, label: labels[i] != null ? plainText(labels[i]) : id, own: values ? (isFinite(values[i]) ? Math.max(0, values[i]) : 0) : 0, children: [], parent: null, depth: 0 }));
    const byId = new Map(nodes.map(n => [n.id, n])), roots = [];
    nodes.forEach((n, i) => { const p = byId.get(parents[i] || ''); if (p && p !== n) { n.parent = p; p.children.push(n); } else roots.push(n); });
    const whole = t.branchvalues === 'total';
    const total = (n, depth, seen) => {
      n.depth = depth;
      if (seen.has(n)) { n.children = []; }
      seen.add(n);
      const below = sum(n.children.map(c => total(c, depth + 1, seen)));
      n.total = !values ? (n.children.length ? below : 1) : whole && n.children.length ? Math.max(n.own, below) : n.own + below;
      return n.total;
    };
    const seen = new Set();
    for (const r of roots) total(r, 0, seen);
    return { roots: roots.filter(r => r.total > 0), nodes };
  }
  // Each top branch takes a hue; what's under it takes the same hue, lighter by its depth.
  function hierarchyColours(env, tr, roots) {
    const marker = isObj(tr.t.marker) ? tr.t.marker : {}, given = marker.colors;
    let scale = null;
    if (isList(given) && given.length && Array.from(given).every(v => v == null || typeof v === 'number')) {
      const nums = Array.from(given).filter(v => typeof v === 'number');
      scale = env.scale(marker.colorscale, isFinite(toNum(marker.cmin)) ? +marker.cmin : Math.min(...nums), isFinite(toNum(marker.cmax)) ? +marker.cmax : Math.max(...nums), !!marker.reversescale, null, true);
    }
    const tops = roots.length === 1 && roots[0].children.length ? roots[0].children : roots;
    const paint = (n, hue, level) => {
      const own = given != null ? at(given, n.i) : null;
      n.hue = hue;
      n.colour = scale && typeof own === 'number' ? scale(own) : env.colour(typeof own === 'string' ? own : null, null) || (hue ? tint(hue, [100, 72, 52, 38, 28][Math.min(4, level)]) : 'raised');
      n.children.forEach(c => paint(c, hue, level + 1));
    };
    if (tops !== roots) { const r = roots[0], own = given != null ? at(given, r.i) : null; r.hue = null; r.colour = scale && typeof own === 'number' ? scale(own) : env.colour(typeof own === 'string' ? own : null, 'raised'); }
    tops.forEach((n, k) => paint(n, CHART_HUES[k % CHART_HUES.length], 0));
  }
  const hierarchyText = (tr, n, root) => {
    const t = tr.t, info = String(t.textinfo != null ? t.textinfo : 'label');
    const vars = { label: n.label, value: n.total, percentParent: n.parent ? n.total / (n.parent.total || 1) : 1, percentRoot: n.total / (root.total || 1), text: at(t.text, n.i) };
    if (t.texttemplate != null) return textLines(fillTemplate(at(t.texttemplate, n.i), vars)).filter(Boolean);
    if (info === 'none') return [];
    const head = [], rest = [];
    for (const part of info.split('+')) {
      if (part === 'label') head.push(n.label);
      else if (part === 'value') rest.push(plainNumber(n.total));
      else if (part === 'text' && vars.text != null) rest.push(String(vars.text));
      else if (part === 'percent parent') rest.push(d3format('.0%')(vars.percentParent));
      else if (part === 'percent root' || part === 'percent entry') rest.push(d3format('.0%')(vars.percentRoot));
    }
    return [head.join(' '), rest.join(' · ')].filter(Boolean);
  };
  // A squarified treemap: rows of cells kept as near square as they can be.
  function squarify(items, x, y, w, h) {
    const total = sum(items.map(n => n.total));
    if (!(total > 0) || w <= 0 || h <= 0) return;
    const k = w * h / total, rest = items.slice().sort((a, b) => b.total - a.total);
    const worst = (row, side) => { const s = sum(row), big = Math.max(...row), small = Math.min(...row); return Math.max(side * side * big / (s * s), s * s / (side * side * small)); };
    while (rest.length) {
      const side = Math.min(w, h), row = [rest[0].total * k];
      let n = 1;
      while (n < rest.length && worst([...row, rest[n].total * k], side) <= worst(row, side)) { row.push(rest[n].total * k); n++; }
      const area = sum(row), thick = area / side;
      let offset = 0;
      for (let i = 0; i < n; i++) {
        const len = row[i] / thick;
        rest[i].box = w >= h ? [x, y + offset, thick, len] : [x + offset, y, len, thick];
        offset += len;
      }
      if (w >= h) { x += thick; w -= thick; } else { y += thick; h -= thick; }
      rest.splice(0, n);
    }
  }
  function drawTreemap(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, [L, T, R, B] = panel.rect, { roots } = hierarchyOf(tr);
    if (!roots.length) return { box: panel.rect.slice(), cells: [] };
    hierarchyColours(env, tr, roots);
    const tiling = isObj(t.tiling) ? t.tiling : {}, pad = clamp(isFinite(toNum(tiling.pad)) ? +tiling.pad : 3, 0, 12), depthMax = toNum(t.maxdepth) > 0 ? +t.maxdepth : Infinity;
    if (tiling.packing != null && tiling.packing !== 'squarify') env.kit.problem(`treemap.tiling.packing "${tiling.packing}" isn't drawn: cells are squarified`);
    const cells = [], ml = isObj(t.marker) && isObj(t.marker.line) ? t.marker.line : {};
    const lay = (items, x, y, w, h, root, level) => {
      squarify(items, x, y, w, h);
      for (const n of items) {
        if (!n.box) continue;
        const [bx, by, bw, bh] = n.box, inner = n.children.filter(c => c.total > 0), open = inner.length && level + 1 < depthMax && bw > 24 && bh > 30;
        const colour = open ? (n.hue ? tint(n.hue, 20) : 'raised') : n.colour;
        f.rect(r1(bx), r1(by), r1(Math.max(1, bw - 1)), r1(Math.max(1, bh - 1)), { fill: colour, stroke: open ? (n.hue ? tint(n.hue, 55) : 'edge') : toNum(ml.width) > 0 ? env.colour(ml.color, 'card') : 'none', 'stroke-width': open ? 1 : toNum(ml.width) || 0, rx: Math.min(4, bw / 4, bh / 4) });
        cells.push({ label: n.label, value: n.total, x: bx, y: by, width: bw - 1, height: bh - 1, depth: level });
        const lines = hierarchyText(tr, n, root), ink = open ? 'ink' : env.onFill(colour);
        if (open) {
          const head = env.fit(lines[0] || '', bw - 12, SIZE.tick, 600);
          if (head) env.text(bx + 6, by + 13, head, SIZE.tick, ink, 'start', 600);
          lay(inner, bx + pad, by + 18, bw - 1 - 2 * pad, bh - 1 - 18 - pad, root, level + 1);
        } else if (bw > 26 && bh > 16) {
          lines.slice(0, Math.max(1, Math.floor((bh - 6) / 13))).forEach((line, i) => { const text = env.fit(line, bw - 12, SIZE.tick, i ? null : 600); if (text) env.text(bx + 6, by + 14 + i * 13, text, SIZE.tick, ink, 'start', i ? null : 600); });
        }
        if (hoverable(tr)) tip(panel, { x: bx + bw / 2, y: by + bh / 2, rect: [bx, by, bw - 1, bh - 1], outline: [bx, by, bw - 1, bh - 1], r: 0, title: n.label, colour: n.colour, rows: tipRows(tr, n.i, [{ c: n.hue || 'muted', label: 'value', value: plainNumber(n.total) }, ...(n.parent ? [{ c: null, label: `of ${n.parent.label}`, value: d3format('.1%')(n.total / (n.parent.total || 1)) }] : [])], { label: n.label, value: n.total, percentParent: n.parent ? n.total / (n.parent.total || 1) : 1, percentRoot: n.total / (root.total || 1) }) });
      }
    };
    // Several roots share the box; each is its own tree.
    const top = { total: sum(roots.map(r => r.total)) };
    squarify(roots, L, T, R - L, B - T);
    for (const r of roots) { const b = r.box; r.box = null; lay([r], b[0], b[1], b[2], b[3], roots.length === 1 ? r : top, 0); }
    return { box: panel.rect.slice(), cells };
  }
  function drawSunburst(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, [L, T, R, B] = panel.rect, { roots } = hierarchyOf(tr);
    if (!roots.length) return { box: panel.rect.slice(), cx: (L + R) / 2, cy: (T + B) / 2, r: 0 };
    hierarchyColours(env, tr, roots);
    const depthMax = toNum(t.maxdepth) > 0 ? +t.maxdepth : Infinity, single = roots.length === 1;
    const deepest = n => n.children.length && n.depth + 1 < depthMax ? 1 + Math.max(...n.children.map(deepest)) : 1;
    const rings = Math.max(...roots.map(deepest)), cx = (L + R) / 2, cy = (T + B) / 2, radius = Math.max(10, Math.min(R - L, B - T) / 2 - 2);
    // One root is the disc in the middle; its rings are a little narrower than the disc is wide.
    const core = single ? radius / (rings + 0.35) * 0.9 : 0, band = single ? (radius - core) / Math.max(1, rings - 1) : radius / rings;
    const inner = d => single ? (d === 0 ? 0 : core + (d - 1) * band) : d * band, outerR = d => single ? (d === 0 ? core : core + d * band) : (d + 1) * band;
    const start = (toNum(t.rotation) || 0) * Math.PI / 180 - Math.PI / 2, ml = isObj(t.marker) && isObj(t.marker.line) ? t.marker.line : {};
    const whole = { total: sum(roots.map(r => r.total)) };
    const span = (items, a0, a1, parentTotal, root) => {
      const order = t.sort === false ? items : items.slice().sort((a, b) => b.total - a.total);
      let a = a0;
      for (const n of order) {
        const da = (a1 - a0) * n.total / (parentTotal || 1), r0 = inner(n.depth), r1_ = outerR(n.depth);
        if (da > 1e-5) {
          f.path(sectorPath(cx, cy, r0, r1_, a, a + da), { fill: n.colour, stroke: env.colour(ml.color, 'card'), 'stroke-width': isFinite(toNum(ml.width)) ? +ml.width : 1, 'stroke-linejoin': 'round' });
          const lines = hierarchyText(tr, n, root), mid = a + da / 2, rm = r0 === 0 && da >= 2 * Math.PI - 1e-6 ? 0 : (r0 + r1_) / 2, size = 10.5;
          // A name is set level where its cell has room for it both ways.
          // (Its box, lying level at the cell's middle, must fit across the ring and along the arc there.)
          const arc = rm === 0 ? 2 * r1_ : da >= Math.PI ? 2 * rm : 2 * rm * Math.sin(da / 2), deep = rm === 0 ? 2 * r1_ : r1_ - r0, cos = Math.abs(Math.cos(mid)), sin = Math.abs(Math.sin(mid));
          for (let count = Math.min(2, lines.length); count >= 1; count--) {
            const tall = count * (size + 2), wide = rm === 0 ? 2 * r1_ - 10 : Math.min(cos > 0.02 ? (deep - 5 - tall * sin) / cos : Infinity, sin > 0.02 ? (arc - 5 - tall * cos) / sin : Infinity);
            if (!(wide >= 16)) continue;
            const fits = lines.slice(0, count).map(l => env.fit(l, wide, size, 600));
            if (!fits[0] || fits[0].length < 2 || (fits[0] !== lines[0] && fits[0].length < 4)) continue;
            fits.forEach((line, i) => { if (line) env.text(cx + rm * Math.cos(mid), cy + rm * Math.sin(mid) + size * 0.35 + (i - (count - 1) / 2) * (size + 2), line, size, env.onFill(n.colour), 'middle', i ? null : 600); });
            break;
          }
          const from = a, to = a + da;
          if (hoverable(tr)) tip(panel, { x: cx + rm * Math.cos(mid), y: cy + rm * Math.sin(mid), r: 3, title: n.label, colour: n.colour, hit: (px, py) => inSector(px, py, cx, cy, r0, r1_, from, to), rows: tipRows(tr, n.i, [{ c: n.hue || 'muted', label: 'value', value: plainNumber(n.total) }, ...(n.parent ? [{ c: null, label: `of ${n.parent.label}`, value: d3format('.1%')(n.total / (n.parent.total || 1)) }] : [])], { label: n.label, value: n.total, percentParent: n.parent ? n.total / (n.parent.total || 1) : 1, percentRoot: n.total / (root.total || 1) }) });
          if (n.children.length && n.depth + 1 < depthMax) span(n.children.filter(c => c.total > 0), a, a + da * Math.min(1, sum(n.children.map(c => c.total)) / (n.total || 1)), sum(n.children.map(c => c.total)), root);
        }
        a += da;
      }
    };
    span(roots, start, start + 2 * Math.PI, whole.total, single ? roots[0] : whole);
    return { box: panel.rect.slice(), cx, cy, r: radius };
  }

  function drawIndicator(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, [L, T, R, B] = panel.rect, w = R - L, h = B - T;
    const mode = String(t.mode || 'number').split('+'), value = toNum(t.value), number = isObj(t.number) ? t.number : {}, delta = isObj(t.delta) ? t.delta : {}, gauge = isObj(t.gauge) ? t.gauge : {};
    for (const m of mode) if (!['number', 'delta', 'gauge'].includes(m)) env.kit.problem(`indicator.mode "${t.mode}" is made of number, delta and gauge (as "gauge+number+delta")`);
    const format = (spec, v) => (spec && d3format(spec) ? d3format(spec)(v) : plainNumber(v));
    const numberText = mode.includes('number') && isFinite(value) ? (number.prefix || '') + format(number.valueformat, value) + (number.suffix || '') : null;
    let deltaText = null, deltaColour = 'muted';
    if (mode.includes('delta') && isFinite(value) && isFinite(toNum(delta.reference))) {
      const ref = +delta.reference, d = delta.relative ? (value - ref) / (ref || 1) : value - ref;
      deltaText = (d > 0 ? '▲ ' : d < 0 ? '▼ ' : '') + (delta.prefix || '') + format(delta.valueformat || (delta.relative ? '.1%' : null), Math.abs(d)) + (delta.suffix || '');
      const pick = (o, fallback) => env.colour(isObj(o) ? o.color : null, fallback);
      deltaColour = d > 0 ? pick(delta.increasing, 'green') : d < 0 ? pick(delta.decreasing, 'red') : 'muted';
    }
    const title = titleText(t.title), colour = env.colour(isObj(gauge.bar) ? gauge.bar.color : null, tr.hue);
    const axis = isObj(gauge.axis) ? gauge.axis : {}, range = isList(axis.range) && isFinite(toNum(axis.range[0])) && isFinite(toNum(axis.range[1])) ? [+axis.range[0], +axis.range[1]] : [0, isFinite(value) && value > 0 ? niceStep(value * 1.2, [1, 2, 5, 10]) : 1];
    const frac = v => clamp((v - range[0]) / (range[1] - range[0] || 1), 0, 1), steps = list(gauge.steps).filter(isObj), threshold = isObj(gauge.threshold) ? gauge.threshold : null;
    const fitSize = (text, most, room) => { let s = most; while (s > 10 && env.width(text, s, 700) > room) s -= 1; return s; };
    if (mode.includes('gauge') && gauge.shape === 'bullet') {
      // A bullet: the title, then the bar, then the number.
      const tw = title ? Math.min(w * 0.3, env.width(title, SIZE.label) + 10) : 0, numSize = numberText ? fitSize(numberText, clamp(h * 0.4, 14, 30), w * 0.26) : 0, nw = numberText ? Math.max(env.width(numberText, numSize, 700), deltaText ? env.width(deltaText, SIZE.label) : 0) + 12 : deltaText ? env.width(deltaText, SIZE.label) + 12 : 0;
      const x0 = L + tw, x1 = R - nw, cy = (T + B) / 2 - 4, bh = clamp(h * 0.34, 10, 30);
      if (title) env.text(L, cy + 4, env.fit(title, tw - 4, SIZE.label), SIZE.label, 'muted');
      f.rect(r1(x0), r1(cy - bh / 2), r1(x1 - x0), r1(bh), { fill: 'line', stroke: 'none', rx: 3 });
      for (const s of steps) if (isList(s.range)) { const a = x0 + frac(+s.range[0]) * (x1 - x0), b = x0 + frac(+s.range[1]) * (x1 - x0); f.rect(r1(a), r1(cy - bh / 2), r1(Math.max(0, b - a)), r1(bh), { fill: tint(env.colour(s.color, 'muted'), 38), stroke: 'none', rx: 0 }); }
      if (isFinite(value)) f.rect(r1(x0), r1(cy - bh * 0.22), r1(frac(value) * (x1 - x0)), r1(bh * 0.44), { fill: colour, stroke: 'none', rx: 2 });
      if (threshold && isFinite(toNum(threshold.value))) { const x = x0 + frac(+threshold.value) * (x1 - x0); f.line(r1(x), r1(cy - bh / 2 - 2), r1(x), r1(cy + bh / 2 + 2), { stroke: env.colour(isObj(threshold.line) ? threshold.line.color : null, 'ink'), 'stroke-width': isObj(threshold.line) && toNum(threshold.line.width) > 0 ? +threshold.line.width : 2.5 }); }
      if (axis.visible !== false) for (const v of niceTicks(range[0], range[1], clamp(Math.round((x1 - x0) / 70), 2, 6))) env.text(x0 + frac(v) * (x1 - x0), cy + bh / 2 + 13, plainNumber(v), 10, 'muted', 'middle');
      if (numberText) env.text(R, cy + numSize * 0.35 - (deltaText ? 6 : 0), numberText, numSize, 'ink', 'end', 700);
      if (deltaText) env.text(R, cy + (numberText ? numSize * 0.35 + 10 : 4), deltaText, SIZE.label, deltaColour, 'end');
      if (hoverable(tr) && isFinite(value)) tip(panel, { x: x0 + frac(value) * (x1 - x0), y: cy, rect: [x0, cy - bh / 2, x1 - x0, bh], r: 0, title: title || tr.name || 'value', colour, rows: [{ c: colour, label: 'value', value: numberText || plainNumber(value) }] });
      return { box: panel.rect.slice() };
    }
    let top = T;
    if (title) { env.text((L + R) / 2, T + 13, env.fit(title, w, SIZE.label), SIZE.label, 'muted', 'middle'); top += 20; }
    if (mode.includes('gauge')) {
      // A half dial: the track, any steps, the bar, the threshold, and values round its rim.
      const ticks = axis.visible === false ? [] : (axis.tickvals != null ? list(axis.tickvals).map(toNum) : niceTicks(range[0], range[1], clamp(Math.round(w / 60), 2, 6))).filter(v => v >= range[0] && v <= range[1]);
      const labels = ticks.map(v => plainNumber(v)), side = Math.max(8, ...labels.map(s => env.width(s, 10))) + 8;
      const below = (deltaText ? 16 : 0) + 6, radius = Math.max(16, Math.min((w - 2 * side) / 2, B - below - top - (ticks.length ? 14 : 4)));
      const cx = (L + R) / 2, cy = Math.min(B - below, top + (ticks.length ? 14 : 4) + radius + Math.max(0, (B - below - top - (ticks.length ? 14 : 4) - radius) / 2)), r0 = radius * 0.7;
      const angle = v => Math.PI + frac(v) * Math.PI;
      f.path(sectorPath(cx, cy, r0, radius, Math.PI, 2 * Math.PI), { fill: 'line', stroke: 'none' });
      for (const s of steps) if (isList(s.range)) f.path(sectorPath(cx, cy, r0, radius, angle(+s.range[0]), angle(+s.range[1])), { fill: tint(env.colour(s.color, 'muted'), 38), stroke: 'none' });
      if (isFinite(value) && frac(value) > 0) {
        const thick = clamp(isObj(gauge.bar) && isFinite(toNum(gauge.bar.thickness)) ? +gauge.bar.thickness : steps.length ? 0.5 : 1, 0.1, 1), mid = (r0 + radius) / 2, half = (radius - r0) * thick / 2;
        f.path(sectorPath(cx, cy, mid - half, mid + half, Math.PI, angle(value)), { fill: colour, stroke: 'none' });
      }
      if (threshold && isFinite(toNum(threshold.value))) { const a = angle(+threshold.value); f.line(r1(cx + (r0 - 3) * Math.cos(a)), r1(cy + (r0 - 3) * Math.sin(a)), r1(cx + (radius + 3) * Math.cos(a)), r1(cy + (radius + 3) * Math.sin(a)), { stroke: env.colour(isObj(threshold.line) ? threshold.line.color : null, 'ink'), 'stroke-width': isObj(threshold.line) && toNum(threshold.line.width) > 0 ? +threshold.line.width : 2.5 }); }
      ticks.forEach((v, i) => { const a = angle(v), cos = Math.cos(a), sin = Math.sin(a); env.text(cx + (radius + 6) * cos, cy + (radius + 6) * sin + (sin > -0.3 ? 3 : 0), labels[i], 10, 'muted', Math.abs(cos) < 0.25 ? 'middle' : cos > 0 ? 'start' : 'end'); });
      if (numberText) { const size = fitSize(numberText, clamp(radius * 0.36, 13, 44), r0 * 1.7); env.text(cx, cy - 2, numberText, size, 'ink', 'middle', 700); }
      if (deltaText) env.text(cx, cy + 15, deltaText, SIZE.label, deltaColour, 'middle');
      if (hoverable(tr) && isFinite(value)) tip(panel, { x: cx + (r0 + radius) / 2 * Math.cos(angle(value)), y: cy + (r0 + radius) / 2 * Math.sin(angle(value)), r: 3, title: title || tr.name || 'value', colour, hit: (px, py) => inSector(px, py, cx, cy, r0, radius, Math.PI, 2 * Math.PI), rows: [{ c: colour, label: 'value', value: numberText || plainNumber(value) }, { c: null, label: 'of', value: `${plainNumber(range[0])} – ${plainNumber(range[1])}` }] });
      return { box: panel.rect.slice(), cx, cy, r: radius };
    }
    // A number, and its change under it.
    const room = B - top, size = numberText ? fitSize(numberText, clamp(room * (deltaText ? 0.45 : 0.6), 14, 56), w - 8) : 0;
    const under = deltaText ? Math.max(20, size * 0.25 + 15) : 0, blockH = size + under, y = top + (room - blockH) / 2 + size * 0.82;
    if (numberText) env.text((L + R) / 2, y, numberText, size, 'ink', 'middle', 700);
    if (deltaText) env.text((L + R) / 2, numberText ? y + under : top + room / 2 + 5, deltaText, numberText ? SIZE.label + 1 : 18, deltaColour, 'middle');
    return { box: panel.rect.slice() };
  }

  function drawTable(P, panel, tr) {
    const t = tr.t, env = P.env, f = env.f, [L, T, R, B] = panel.rect, header = isObj(t.header) ? t.header : {}, cells = isObj(t.cells) ? t.cells : {};
    const heads = list(header.values).map(v => isList(v) ? Array.from(v).map(plainText).join(' ') : plainText(v == null ? '' : v));
    let columns = list(cells.values);
    if (columns.length && !columns.some(isList)) columns = [columns];
    columns = columns.map(c => list(c));
    const ncols = Math.max(heads.length, columns.length), nrows = Math.max(0, ...columns.map(c => c.length));
    if (!ncols) return { box: panel.rect.slice(), columns: [], rows: 0 };
    const formats = c => { const spec = at(cells.format, c); return spec ? d3format(spec) : null; };
    const say = (c, r) => {
      const v = columns[c] ? columns[c][r] : null;
      if (v == null) return '';
      const fn = formats(c), body = typeof v === 'number' ? (fn ? fn(v) : plainNumber(v)) : plainText(v);
      return (at(cells.prefix, c) || '') + body + (at(cells.suffix, c) || '');
    };
    const size = SIZE.label, padX = 10, headH = heads.length ? clamp(toNum(header.height) || 28, 22, 40) : 0, rowH = clamp(toNum(cells.height) || 26, 20, 40);
    const fits = Math.max(0, Math.floor((B - T - headH) / rowH)), cut = nrows > fits, shown = cut ? Math.max(0, fits - 1) : nrows;
    const numeric = c => (columns[c] || []).length > 0 && columns[c].every(v => v == null || typeof v === 'number');
    // Columns as wide as their content wants, brought to the table's width.
    let widths = isList(t.columnwidth) && t.columnwidth.length ? Array.from({ length: ncols }, (_, c) => Math.max(0.01, toNum(t.columnwidth[c % t.columnwidth.length]) || 1))
      : Array.from({ length: ncols }, (_, c) => Math.max(env.width(heads[c] || '', size, 600), ...Array.from({ length: Math.min(shown, 60) }, (_, r) => env.width(say(c, r), size))) + 2 * padX);
    const k = (R - L) / sum(widths);
    widths = widths.map(v => v * k);
    const xs = [L];
    for (const v of widths) xs.push(xs[xs.length - 1] + v);
    const alignOf = (spec, c, fallback) => { const a = at(spec, c); return a === 'left' || a === 'center' || a === 'right' ? a : fallback; };
    const cell = (text, c, y, align, weight, fill) => {
      const shown_ = env.fit(text, widths[c] - 2 * padX, size, weight);
      if (!shown_) return;
      env.text(align === 'right' ? xs[c + 1] - padX : align === 'center' ? (xs[c] + xs[c + 1]) / 2 : xs[c] + padX, y, shown_, size, fill, align === 'right' ? 'end' : align === 'center' ? 'middle' : 'start', weight);
    };
    if (headH) {
      f.rect(r1(L), r1(T), r1(R - L), r1(headH), { fill: 'raised', stroke: 'none', rx: 6 });
      heads.forEach((text, c) => cell(text, c, T + headH / 2 + size * 0.35, alignOf(header.align, c, numeric(c) ? 'right' : 'left'), 600, 'ink'));
    }
    for (let r = 0; r < shown; r++) {
      const y = T + headH + r * rowH;
      for (let c = 0; c < ncols; c++) cell(say(c, r), c, y + rowH / 2 + size * 0.35, alignOf(cells.align, c, numeric(c) ? 'right' : 'left'), null, 'ink');
      f.line(r1(L), r1(y + rowH), r1(R), r1(y + rowH), { stroke: 'line', 'stroke-width': 1 });
    }
    if (cut) env.text(L + padX, T + headH + shown * rowH + rowH / 2 + size * 0.35, `… ${nrows - shown} more row${nrows - shown === 1 ? '' : 's'}`, size, 'muted');
    return { box: panel.rect.slice(), columns: xs, rows: shown, rowHeight: rowH, top: T + headH };
  }
  const DRAW_DOMAIN = { pie: drawPie, sankey: drawSankey, treemap: drawTreemap, sunburst: drawSunburst, indicator: drawIndicator, table: drawTable };

  // ---------- the plot: traces to panels, panels to places, then the drawing ----------
  // A colour bar's ticks and the room it needs beside its plot.
  function barInfo(P, panel, height) {
    const b = panel.bars[0], env = P.env;
    if (!b) return null;
    const spec = isObj(b.spec) ? b.spec : {}, lo = Math.min(b.lo, b.hi), hi = Math.max(b.lo, b.hi);
    const given = spec.tickvals != null;
    const values = given ? list(spec.tickvals).map(toNum) : b.bands && b.bands.length <= 14 && height / b.bands.length >= 12 ? b.bands.slice(1, -1) : niceTicks(lo, hi, clamp(Math.round(height / 45), 2, 7));
    const step = values.length > 1 ? Math.abs(values[1] - values[0]) : hi - lo;
    const say = (spec.tickformat && d3format(spec.tickformat)) || tickNumber(step, Math.max(Math.abs(lo), Math.abs(hi)));
    const ticks = [];
    values.forEach((v, i) => { if (v >= lo - 1e-9 && v <= hi + 1e-9) ticks.push([v, given && spec.ticktext != null ? plainText(list(spec.ticktext)[i] == null ? '' : list(spec.ticktext)[i]) : (spec.tickprefix || '') + say(v) + (spec.ticksuffix || '')]); });
    const thick = clamp(toNum(spec.thickness) || 10, 6, 24), labels = Math.max(0, ...ticks.map(t => env.width(t[1], 10)));
    return { b, ticks, thick, lo, hi, width: 12 + thick + 5 + labels + 2, title: titleText(spec.title) };
  }
  function drawBar(P, panel) {
    const info = panel.bar, env = P.env, f = env.f;
    if (!info) return;
    const [, T, , B] = panel.rect, x = panel.barX, h = B - T, { b, lo, hi, thick } = info, y = v => B - (v - lo) / (hi - lo || 1) * h;
    if (b.bands && b.fills) {
      for (let k = 0; k + 1 < b.bands.length; k++) { const y0 = y(Math.max(lo, b.bands[k])), y1 = y(Math.min(hi, b.bands[k + 1])); if (y0 > y1) f.rect(r1(x), r1(y1), thick, r1(y0 - y1 + (k ? 0.5 : 0)), { fill: b.fills[k], stroke: 'none', rx: 0 }); }
    } else {
      const n = 48;
      f.image(r1(x), r1(T), thick, r1(h), { data: Array.from({ length: n }, (_, i) => [hi - (hi - lo) * i / (n - 1)]), scale: b.scale }, { 'image-rendering': 'auto' });
    }
    let last = Infinity;
    for (const [v, text] of info.ticks.slice().sort((p, q) => q[0] - p[0])) {
      const py = y(v);
      if (Math.abs(last - py) < 11) continue;
      last = py;
      f.line(r1(x + thick), r1(py), r1(x + thick + 3), r1(py), { stroke: 'faint', 'stroke-width': 1 });
      env.text(x + thick + 5, clamp(py + 3.5, T + 8, B), text, 10, 'muted');
    }
    if (info.title) env.text(Math.min(env.W - 2, x + info.width - 12), T - 9, env.fit(info.title, Math.max(40, info.width + 60), SIZE.label), SIZE.label, 'muted', 'end');
  }

  // What a cartesian panel needs around its plot: its axes' labels and titles, a colour bar.
  function cartNeeds(P, panel) {
    let l = 8, r = 12, t = 8, b = 8;
    panel.barX = null;
    let rightAxis = 0;
    for (const ax of panel.axes) {
      if (ax.home !== panel) continue;
      const labels = !ax.hidden && ax.lay.showticklabels !== false, title = !ax.hidden && titleText(ax.lay.title);
      if (ax.letter === 'y') {
        const w = ax.hidden ? 4 : labels ? ax.band.width + 10 : 6;
        if (ax.side === 'right') { r = Math.max(r, w + 2); rightAxis = Math.max(rightAxis, w); } else l = Math.max(l, w + 2);
        if (title) t = Math.max(t, 24);
      } else {
        const h = ax.hidden ? 6 : (labels ? ax.band.size + 8 : 8) + (title ? 18 : 0);
        if (ax.side === 'top') t = Math.max(t, h + 4); else b = Math.max(b, h);
        if (labels) { l = Math.max(l, ax.band.first + 3); r = Math.max(r, ax.band.last + 4); }
      }
    }
    if (panel.inlineLegend) t = Math.max(t, 24);
    if (panel.bar) { panel.barOffset = rightAxis + 10; r = Math.max(r, rightAxis + panel.bar.width + 2); if (panel.bar.title) t = Math.max(t, 24); }
    return { l, t, r, b };
  }

  function drawGrid(P, panel) {
    const env = P.env, f = env.f, [L, T, R, B] = panel.rect, s = { stroke: 'line', 'stroke-width': 1 };
    for (const ax of panel.axes) {
      if (ax.hidden) continue;
      if (ax.grid) for (const t of ax.ticks) {
        const p = ax.c2p(t.c);
        // (A grid line beside an axis line would read as a doubled line.)
        if (ax.letter === 'x') { if (p > L + 5 && p < R - 0.25) f.line(r1(p), T, r1(p), B, s); }
        else if (p > T + 0.25 && p < B - 5) f.line(L, r1(p), R, r1(p), s);
      }
    }
    for (const ax of panel.axes) {
      // The zero line, where the axis crosses it.
      if (ax.hidden || ax.type !== 'linear' || ax.lay.zeroline === false || ax.base || panel.plain || (ax.positional && ax.lay.zeroline !== true)) continue;
      const lo = Math.min(ax.range[0], ax.range[1]), hi = Math.max(ax.range[0], ax.range[1]);
      if (!(lo < 0 && hi > 0) && ax.lay.zeroline !== true) continue;
      if (!(lo <= 0 && hi >= 0)) continue;
      const p = ax.c2p(0), z = { stroke: 'faint', 'stroke-width': 1 };
      if (ax.letter === 'x') { if (p > L + 5 && p < R - 0.25) f.line(r1(p), T, r1(p), B, z); }
      else if (p > T + 0.25 && p < B - 5) f.line(L, r1(p), R, r1(p), z);
    }
  }
  function drawAxes(P, panel) {
    const env = P.env, f = env.f, [L, T, R, B] = panel.rect, faint = { stroke: 'faint', 'stroke-width': 1 }, size = SIZE.tick;
    for (const ax of panel.axes) {
      if (ax.home !== panel || ax.hidden) continue;
      const lay = ax.lay, labels = lay.showticklabels !== false, marks = ax.type !== 'category' && lay.ticks !== '' && labels, title = titleText(lay.title);
      if (ax.letter === 'x') {
        const top = ax.side === 'top', y = top ? T : B, dir = top ? -1 : 1;
        if (lay.showline !== false) f.line(L, y, R, y, faint);
        for (const t of ax.ticks) {
          const x = ax.c2p(t.c);
          if (!(x >= L - 0.5 && x <= R + 0.5) || t.hide) continue;
          if (marks) f.line(r1(x), y, r1(x), y + 4 * dir, faint);
          if (!labels) continue;
          if (t.lines) t.lines.forEach((l, i) => env.text(x, top ? y - 8 - (t.lines.length - 1 - i) * 13 : y + 16 + i * 13, l, size, 'muted', 'middle'));
          else { const row = (t.row || 0) * 13; env.text(x, top ? y - 8 - (t.under ? 13 : 0) - row : y + 16 + row, t.show, size, 'muted', 'middle'); if (t.under) env.text(x, top ? y - 8 : y + 29, t.under, size, 'muted', 'middle'); }
        }
        if (title) env.text((L + R) / 2, top ? y - (labels ? ax.band.size + 12 : 10) : y + (labels ? ax.band.size + 8 : 8) + 13, env.fit(title, R - L + 40, SIZE.label), SIZE.label, 'muted', 'middle');
      } else {
        const right = ax.side === 'right', x = right ? R : L, dir = right ? 1 : -1;
        if (lay.showline !== false) f.line(x, T, x, B, faint);
        for (const t of ax.ticks) {
          const y = ax.c2p(t.c);
          if (!(y >= T - 0.5 && y <= B + 0.5) || t.hide) continue;
          if (marks) f.line(x, r1(y), x + 4 * dir, r1(y), faint);
          if (labels) env.text(x + 7 * dir, y + 4, t.show, size, 'muted', right ? 'start' : 'end');
        }
        if (title) env.text(x, T - 9, env.fit(title, Math.max(60, (R - L) * (panel.twoTitles ? 0.48 : 1)), SIZE.label), SIZE.label, 'muted', right ? 'end' : 'start');
      }
    }
  }
  // An axis as a page draws on it: data to the drawing and back.
  function axesOf(panel, xa, ya) {
    const c = (ax, v) => ax.type === 'category' ? (ax.cats.has(String(v)) ? ax.cats.get(String(v)) : toNum(v)) : ax.d2c(v);
    const range = ax => ax.type === 'log' ? ax.range.map(v => Math.pow(10, v)) : ax.range.slice();
    const ticks = ax => ax.ticks.map(t => ({ value: ax.type === 'log' ? +Math.pow(10, t.c).toPrecision(12) : ax.type === 'category' ? ax.labels[t.c] : t.c, text: t.text, at: r2(ax.c2p(t.c)) }));
    return {
      x: v => xa.c2p(c(xa, v)), y: v => ya.c2p(c(ya, v)), fromX: p => xa.p2d(p), fromY: p => ya.p2d(p),
      box: panel.rect.slice(), xRange: range(xa), yRange: range(ya), xType: xa.type, yType: ya.type, xTicks: ticks(xa), yTicks: ticks(ya),
    };
  }

  // The legend's entries, in rows that fit a width.
  function legendRows(env, items, room) {
    const rows = [[]];
    let x = 0;
    for (const it of items) {
      it.show = env.fit(it.name, Math.max(40, room - 24), SIZE.label);
      it.w = 18 + env.width(it.show, SIZE.label);
      if (x > 0 && x + it.w > room) { rows.push([]); x = 0; }
      rows[rows.length - 1].push(it); it.x = x; x += it.w + 14;
    }
    return rows;
  }
  function drawSwatch(env, it, x, y) {
    const f = env.f, o = it.off ? { opacity: 0.4 } : {};
    if (it.kind === 'line' || it.kind === 'line+marker') {
      const s = Object.assign({ stroke: it.colour, 'stroke-width': 2.5 }, o);
      if (it.dash) s['stroke-dasharray'] = it.dash;
      f.line(r1(x), r1(y - 4), r1(x + 12), r1(y - 4), s);
      if (it.kind === 'line+marker') f.circle(r1(x + 6), r1(y - 4), 3, Object.assign({ fill: it.colour, stroke: 'none' }, o));
    } else if (it.kind === 'none') return;
    else if (it.kind === 'marker') drawMarker(env, it.symbol, x + 6, y - 4, 4, it.colour, null, 0, it.off ? 0.4 : null);
    else if (it.kind === 'box') f.rect(r1(x), r1(y - 10), 12, 12, Object.assign({ fill: tint(it.colour, 24), stroke: it.colour, 'stroke-width': 1.5, rx: 3 }, o));
    else f.rect(r1(x), r1(y - 10), 12, 12, Object.assign({ fill: it.colour, stroke: 'none', rx: 3 }, o));
  }

  // layout.shapes and layout.annotations: places by axis or by the plot's whole area ('paper').
  function refPixel(P, ref, v, letter) {
    const paper = P.paper, name = String(ref == null ? letter : ref);
    if (name === 'paper' || (!P.axes.size && !/domain/.test(name))) { const t = toNum(v); return letter === 'x' ? paper[0] + t * (paper[2] - paper[0]) : paper[3] - t * (paper[3] - paper[1]); }
    const m = /^([xy]\d*)( domain)?$/.exec(name);
    const ax = m && P.axes.get(m[1] === letter + '1' ? letter : m[1]);
    if (!ax || ax.letter !== letter) { P.env.kit.problem(`a ${letter}ref of "${name}" names no axis of this plot (the charts read paper, ${[...P.axes.keys()].filter(k => k[0] === letter).join(', ')}, and "${letter} domain")`); return NaN; }
    if (m[2]) return ax.p0 + toNum(v) * (ax.p1 - ax.p0);
    const c = ax.type === 'category' ? (ax.cats.has(String(v)) ? ax.cats.get(String(v)) : toNum(v)) : ax.type === 'log' ? ax.d2c(v) : ax.d2c(v);
    return ax.c2p(c);
  }
  function drawShapes(P, layer) {
    const env = P.env, f = env.f;
    list(P.layout.shapes).forEach((sh, i) => {
      if (!isObj(sh) || sh.visible === false || (sh.layer === 'below') !== (layer === 'below')) return;
      const type = sh.type || 'line';
      if (!['line', 'rect', 'circle'].includes(type)) { env.kit.problem(`layout.shapes[${i}].type "${type}" isn't drawn (the charts draw line, rect and circle; draw a path with f.path on the axes f.plot gives back)`); return; }
      let x0 = refPixel(P, sh.xref, sh.x0, 'x'), x1 = refPixel(P, sh.xref, sh.x1, 'x'), y0 = refPixel(P, sh.yref, sh.y0, 'y'), y1 = refPixel(P, sh.yref, sh.y1, 'y');
      if (![x0, x1, y0, y1].every(isFinite)) return;
      const line = isObj(sh.line) ? sh.line : {}, width = isFinite(toNum(line.width)) ? +line.width : 1.5, colour = env.colour(line.color, 'muted'), dash = dashOf(line.dash);
      const s = { stroke: width > 0 ? colour : 'none', 'stroke-width': width };
      if (dash) s['stroke-dasharray'] = dash;
      if (isFinite(toNum(sh.opacity)) && +sh.opacity < 1) s.opacity = +sh.opacity;
      // Kept to the drawing: a band to an axis's end stops there.
      const [bx0, by0, bx1, by1] = P.paper, cx = v => clamp(v, bx0, bx1), cy = v => clamp(v, by0, by1);
      if (type === 'line') {
        const level = x0 === x1 || y0 === y1, inside = [x0, x1].every(v => v >= bx0 - 0.5 && v <= bx1 + 0.5) && [y0, y1].every(v => v >= by0 - 0.5 && v <= by1 + 0.5);
        if (level) { x0 = cx(x0); x1 = cx(x1); y0 = cy(y0); y1 = cy(y1); }
        // A slanted line that leaves the plots is cut at their edge.
        if (level || inside) f.line(r1(x0), r1(y0), r1(x1), r1(y1), s); else f.group({ clip: { rect: [r1(bx0), r1(by0), r1(bx1 - bx0), r1(by1 - by0)] } }, () => f.line(r1(x0), r1(y0), r1(x1), r1(y1), s));
      }
      else if (type === 'rect') { x0 = cx(x0); x1 = cx(x1); y0 = cy(y0); y1 = cy(y1); f.rect(r1(Math.min(x0, x1)), r1(Math.min(y0, y1)), r1(Math.abs(x1 - x0)), r1(Math.abs(y1 - y0)), Object.assign({ fill: env.colour(sh.fillcolor, 'none'), rx: 0 }, s)); }
      else if (sh._radius) f.circle(r1(x0), r1(y0), sh._radius, Object.assign({ fill: env.colour(sh.fillcolor, colour) }, s));
      else f.ellipse(r1((x0 + x1) / 2), r1((y0 + y1) / 2), r1(Math.abs(x1 - x0) / 2), r1(Math.abs(y1 - y0) / 2), Object.assign({ fill: env.colour(sh.fillcolor, 'none') }, s));
      const label = isObj(sh.label) ? sh.label : null, text = label && label.text != null ? plainText(label.text) : '';
      if (text) {
        const font = isObj(label.font) ? label.font : {}, size = toNum(font.size) > 0 ? clamp(+font.size, 9, 16) : SIZE.tick, tw = env.width(text, size), where = String(label.textposition || (type === 'line' ? 'middle' : 'top left'));
        const lo = Math.min(x0, x1), hi = Math.max(x0, x1), top = Math.min(y0, y1), bottom = Math.max(y0, y1);
        let x, y, anchor = 'middle';
        if (type === 'line') {
          const k = where.includes('start') ? 0 : where.includes('end') ? 1 : 0.5;
          x = x0 + (x1 - x0) * k; y = y0 + (y1 - y0) * k;
          if (Math.abs(x1 - x0) < 1) { anchor = 'start'; x += 5; y = k === 0.5 ? y + 4 : k ? Math.min(y0, y1) + size + 2 : Math.max(y0, y1) - 5; if (x + tw > env.W - 2) { anchor = 'end'; x -= 10; } }
          else { y -= 5; if (k === 0) { anchor = 'start'; x = lo + 4; } else if (k === 1) { anchor = 'end'; x = hi - 4; } }
        } else {
          anchor = where.includes('left') ? 'start' : where.includes('right') ? 'end' : 'middle';
          x = anchor === 'start' ? lo + 5 : anchor === 'end' ? hi - 5 : (lo + hi) / 2;
          y = where.includes('top') ? top + size + 3 : where.includes('bottom') ? bottom - 5 : (top + bottom) / 2 + size * 0.35;
        }
        const before = anchor === 'middle' ? tw / 2 : anchor === 'end' ? tw : 0;
        env.text(clamp(x, before + 2, env.W - (tw - before) - 2), clamp(y, size, env.H - 3), text, size, env.colour(font.color, colour === 'none' ? 'muted' : colour), anchor);
      }
    });
  }
  function drawAnnotations(P) {
    const env = P.env, f = env.f;
    list(P.layout.annotations).forEach(a => {
      if (!isObj(a) || a.visible === false || a.text == null) return;
      const x = refPixel(P, a.xref, a.x == null ? 0.5 : a.x, 'x') + (toNum(a.xshift) || 0), y = refPixel(P, a.yref, a.y == null ? 0.5 : a.y, 'y') - (toNum(a.yshift) || 0);
      if (!isFinite(x) || !isFinite(y)) return;
      // A point the plot's range leaves out isn't annotated, as Plotly leaves it.
      const onAxis = ref => ref !== 'paper' && !/domain/.test(String(ref)) && P.axes.size > 0, [px0, py0, px1, py1] = P.paper;
      if ((onAxis(a.xref) && (x < px0 - 1 || x > px1 + 1)) || (onAxis(a.yref) && (y < py0 - 1 || y > py1 + 1))) return;
      const font = isObj(a.font) ? a.font : {}, size = toNum(font.size) > 0 ? clamp(+font.size, 9, 20) : SIZE.label, fill = env.colour(font.color, 'ink'), bold = /<b>/i.test(String(a.text)) ? 700 : null;
      const lines = textLines(a.text).filter(Boolean);
      if (!lines.length) return;
      const tw = Math.max(...lines.map(l => env.width(l, size, bold))), lh = size + 3, th = lines.length * lh, arrow = a.showarrow !== false;
      let cx, cy;
      if (arrow) { cx = x + (isFinite(toNum(a.ax)) ? +a.ax : -10); cy = y + (isFinite(toNum(a.ay)) ? +a.ay : -30); }
      else {
        const xa = a.xanchor || 'center', ya = a.yanchor || 'middle';
        cx = xa === 'left' ? x + tw / 2 : xa === 'right' ? x - tw / 2 : x;
        cy = ya === 'top' ? y + th / 2 : ya === 'bottom' ? y - th / 2 : y;
      }
      cx = clamp(cx, tw / 2 + 3, env.W - tw / 2 - 3); cy = clamp(cy, th / 2 + 2, env.H - th / 2 - 2);
      if (arrow) {
        // From the edge of the text's box to the point.
        const dx = x - cx, dy = y - cy, hw = tw / 2 + 4, hh = th / 2 + 3, k = Math.min(Math.abs(dx) > 0.01 ? hw / Math.abs(dx) : Infinity, Math.abs(dy) > 0.01 ? hh / Math.abs(dy) : Infinity);
        if (k < 0.92) {
          const width = toNum(a.arrowwidth) > 0 ? +a.arrowwidth : 1.5, len = Math.hypot(dx, dy), stand = (toNum(a.standoff) || 0) + 2;
          f.arrow(r1(cx + dx * k), r1(cy + dy * k), r1(x - dx / len * stand), r1(y - dy / len * stand), { stroke: env.colour(a.arrowcolor, 'muted'), 'stroke-width': width, head: 6 + 2 * width });
        }
      }
      if (a.bgcolor != null || a.bordercolor != null) f.rect(r1(cx - tw / 2 - 5), r1(cy - th / 2 - 3), r1(tw + 10), r1(th + 6), { fill: 'card', stroke: a.bordercolor != null ? env.colour(a.bordercolor, 'edge') : 'none', 'stroke-width': 1, rx: 4 });
      const align = a.align === 'left' ? 'start' : a.align === 'right' ? 'end' : 'middle', tx = align === 'start' ? cx - tw / 2 : align === 'end' ? cx + tw / 2 : cx;
      lines.forEach((l, i) => env.text(tx, cy - th / 2 + (i + 1) * lh - 4, l, size, fill, align, bold));
    });
  }

  // ----- hover: a tooltip the chart draws itself, on a clear rectangle over each plot
  function tooltipShapes(P, panel, px, py) {
    const env = P.env, kit = env.kit, mode = P.hover, out = [];
    const raw = (kind, geometry, style) => Object.assign({ k: kind }, geometry, { s: kit.resolve(kind, style)[0] });
    const words = (x, y, text, style) => ({ k: 'text', x: r1(x), y: r1(y), spans: [{ t: String(text) }], s: kit.resolve('text', style)[0] });
    const distance = t => {
      if (t.hit) return t.hit(px, py) ? 0 : Infinity;
      if (t.rect) { const [x, y, w, h] = t.rect, dx = Math.max(x - px, 0, px - x - w), dy = Math.max(y - py, 0, py - y - h); return Math.hypot(dx, dy); }
      return Math.max(0, Math.hypot(t.x - px, t.y - py) - (t.r || 0));
    };
    let picked = [], title = null, rule = null;
    const unified = mode === 'x' || mode === 'x unified' ? 'x' : mode === 'y' || mode === 'y unified' ? 'y' : null;
    const keyed = panel.tips.filter(t => t.key != null);
    if (unified && keyed.length) {
      // Every series at the place nearest the pointer along the axis.
      let best = null, d = Infinity;
      for (const t of keyed) { const q = Math.abs((unified === 'x' ? t.x : t.y) - (unified === 'x' ? px : py)); if (q < d) { d = q; best = t; } }
      picked = keyed.filter(t => t.key === best.key);
      title = best.title;
      const at_ = sum(picked.map(t => unified === 'x' ? t.x : t.y)) / picked.length, [L, T, R, B] = panel.rect;
      rule = unified === 'x' ? [at_, T, at_, B] : [L, at_, R, at_];
    } else {
      let best = null, d = Infinity, area = Infinity;
      for (const t of panel.tips) { const q = distance(t), a = t.rect ? t.rect[2] * t.rect[3] : 0; if (q < d - 1e-9 || (Math.abs(q - d) < 1e-9 && a <= area)) { d = q; best = t; area = a; } }
      for (const find of panel.finders) { const t = find(px, py); if (t && t.dist < d) { d = t.dist; best = t; } }
      if (best && d <= 24) { picked = [best]; title = best.title; }
    }
    if (!picked.length) return out;
    if (rule) out.push(raw('line', { x1: r1(rule[0]), y1: r1(rule[1]), x2: r1(rule[2]), y2: r1(rule[3]) }, { stroke: 'muted', 'stroke-width': 1, 'stroke-dasharray': '3 3' }));
    for (const t of picked) {
      const box = t.outline || (t.rect && !rule ? t.rect : null);
      if (box) out.push(raw('rect', { x: r1(box[0]), y: r1(box[1]), w: r1(box[2]), h: r1(box[3]) }, { fill: 'none', stroke: 'ink', 'stroke-width': 1.5, rx: 2 }));
      else out.push(raw('circle', { cx: r1(t.x), cy: r1(t.y), r: r1((t.r || 3) + 2) }, { fill: t.colour || 'ink', stroke: 'ink', 'stroke-width': 1.5 }));
    }
    // The box: a title, then a row per value (a swatch, a name, the value).
    const rows = picked.flatMap(t => t.rows), size = 11, lh = 15, pad = 8;
    const named = rows.some(r => r.label), swatches = rows.some(r => r.c);
    const labelW = named ? Math.max(0, ...rows.map(r => r.label ? env.width(r.label, size) : 0)) : 0, valueW = Math.max(0, ...rows.map(r => env.width(r.value, size, 600)));
    const head = title != null && title !== '' ? env.fit(String(title), env.W * 0.6, size, 700) : null;
    const inner = Math.max(head ? env.width(head, size, 700) : 0, (swatches ? 13 : 0) + labelW + (labelW ? 10 : 0) + valueW);
    const w = Math.min(env.W - 4, inner + 2 * pad), h = pad + (head ? lh + 2 : 0) + rows.length * lh + pad - 4;
    const anchorX = rule && !picked[0].rect ? (rule[0] === rule[2] ? rule[0] : px) : picked.length === 1 ? picked[0].x : px, anchorY = picked.length === 1 ? picked[0].y : py;
    // Beside the point (or the bar, the cell), on the side with room.
    const one = picked.length === 1 && !rule ? picked[0].outline || picked[0].rect : null, wide = one && one[2] > env.W * 0.5;
    const right = one && !wide ? one[0] + one[2] + 8 : (wide ? px : anchorX) + 12, left = one && !wide ? one[0] - 8 - w : (wide ? px : anchorX) - 12 - w;
    let x = right + w > env.W - 2 && left >= 2 ? left : right, y = (one ? clamp(py, one[1], one[1] + one[3]) : anchorY) - h / 2;
    x = clamp(x, 2, Math.max(2, env.W - w - 2)); y = clamp(y, 2, Math.max(2, env.H - h - 2));
    out.push(raw('rect', { x: r1(x), y: r1(y), w: r1(w), h: r1(h) }, { fill: 'raised', stroke: 'edge', 'stroke-width': 1, rx: 6 }));
    let ty = y + pad + size - 1;
    if (head) { out.push(words(x + pad, ty, head, { 'font-size': size, 'font-weight': 700, fill: 'ink' })); ty += lh + 2; }
    for (const r of rows) {
      let tx = x + pad;
      if (swatches) { if (r.c) out.push(raw('rect', { x: r1(tx), y: r1(ty - 8), w: 8, h: 8 }, { fill: r.c, stroke: 'none', rx: 2 })); tx += 13; }
      if (r.label) out.push(words(tx, ty, env.fit(r.label, w - 2 * pad - valueW - 9 - (swatches ? 13 : 0), size), { 'font-size': size, fill: 'muted' }));
      out.push(words(x + w - pad, ty, env.fit(r.value, w - 2 * pad - (swatches ? 13 : 0) + 0.5, size, 600), { 'font-size': size, 'font-weight': 600, fill: 'ink', 'text-anchor': 'end' }));
      ty += lh;
    }
    return out;
  }
  function installHover(P) {
    const env = P.env, f = env.f, hover = env.state.hover;
    if (P.hover === false) return;
    for (const panel of P.panels) {
      if (!panel.tips.length && !panel.finders.length) continue;
      const [L, T, R, B] = panel.rect;
      // Points the plot's range cuts off aren't there to point at.
      if (panel.kind === 'cart') panel.tips = panel.tips.filter(t => t.x >= L - 1 && t.x <= R + 1 && t.y >= T - 1 && t.y <= B + 1);
      let layer = null, id = null;
      const paint = (x, y) => { layer.children.length = 0; if (x != null && y != null) for (const s of tooltipShapes(P, panel, x, y)) layer.children.push(s); };
      // The handler puts the tooltip in place, in the frame as it stands (`still`: the figure's draw function doesn't
      // run for a pointer's move, so a chart isn't worked out again), and keeps the pointer's place for the next draw.
      const onHover = (x, y) => { if (x == null || y == null) hover.delete(id); else hover.set(id, [x, y]); paint(x, y); };
      onHover.still = true;
      const zone = f.rect(r1(L), r1(T), r1(R - L), r1(B - T), { fill: 'bg', 'fill-opacity': 0, stroke: 'none', rx: 0, hover: onHover });
      id = zone.hover;
      layer = f._group(() => {});
      const was = hover.get(id);
      if (was) paint(was[0], was[1]);
    }
  }

  function plot(env, data, layout, extra) {
    const kit = env.kit, f = env.f, W = env.W, H = env.H;
    if (isObj(data) && layout == null && (data.data != null || data.layout != null)) { layout = data.layout; data = data.data; }
    layout = isObj(layout) ? layout : {};
    extra = extra || {};
    const P = { env, layout, extra, traces: [], axes: new Map(), panels: [], single: false, paper: [0, 0, W, H], hover: null };
    if (!extra.internal) checkAttrs(kit, layout, TRIES.layout, 'layout.');
    const hm = extra.hover !== undefined ? extra.hover : layout.hovermode;
    P.hover = hm === false || hm === 'false' ? false : hm == null ? 'closest' : String(hm);
    if (P.hover !== false && !['closest', 'x', 'y', 'x unified', 'y unified'].includes(P.hover)) { kit.problem(`layout.hovermode "${hm}" isn't closest, x, y, x unified, y unified or false`); P.hover = 'closest'; }
    const axis = id => { let a = P.axes.get(id); if (!a) { a = makeAxis(P, id); P.axes.set(id, a); } return a; };
    const axisId = (t, letter) => {
      const id = t[letter + 'axis'] == null ? letter : String(t[letter + 'axis']);
      if (!new RegExp('^' + letter + '\\d*$').test(id)) throw new Error(`a trace's ${letter}axis is "${letter}", "${letter}2", … (it names layout.${letter}axis2); "${id}" isn't one (${TOPIC})`);
      return id === letter + '1' ? letter : id;
    };
    // ----- the traces
    list(data).forEach((t, i) => {
      if (!isObj(t)) throw new Error(`f.plot takes traces as objects ({ x, y, type }); trace ${i} is ${t === null ? 'null' : typeof t} (${TOPIC})`);
      let type = t.type == null ? 'scatter' : String(t.type);
      type = TRACE_ALIASES[type] || type;
      if (TRACES_3D.includes(type)) throw new Error(`"${type}" is a 3D trace: it draws in a plot of its own, beside this one (visual_format topic "3d")`);
      if (!TRACE_TYPES.includes(type)) {
        const near = Core.nearest(type, TRACE_TYPES);
        throw new Error(`f.plot can't draw a trace of type "${type}"${near.length ? ` (nearest: ${near.join(', ')})` : ''}. It draws ${TRACE_TYPES.join(', ')} (${TOPIC})`);
      }
      if (!extra.internal) checkAttrs(kit, t, TRIES[type], type + '.');
      const tr = { t, i, type, hue: CHART_HUES[i % CHART_HUES.length], name: t.name == null ? null : plainText(t.name), opacity: isFinite(toNum(t.opacity)) ? +t.opacity : null, shown: t.visible !== false && t.visible !== 'legendonly' };
      if (extra.traces && extra.traces[i]) Object.assign(tr, extra.traces[i]);
      P.traces.push(tr);
      if (!tr.shown) { tr.colour = tr.hue; tr.legend = t.visible === 'legendonly' ? 'bar' : null; return; }
      if (CARTESIAN.includes(type)) {
        tr.xa = axis(axisId(t, 'x')); tr.ya = axis(axisId(t, 'y'));
        const given = k => t[k] != null;
        tr.horizontal = type === 'funnel' ? true : type === 'histogram' ? t.orientation === 'h' || (given('y') && !given('x')) : type === 'box' || type === 'violin' ? t.orientation === 'h' || (t.orientation == null && isList(t.x) && !given('y')) : (type === 'bar' || type === 'waterfall') && t.orientation === 'h';
        tr.pa = tr.horizontal ? tr.ya : tr.xa; tr.va = tr.horizontal ? tr.xa : tr.ya;
        const note = (ax, values, weights) => { if (values != null) ax.raw.push({ values: list(values), weights: weights != null ? list(weights) : null }); };
        if (type === 'bar' || type === 'waterfall' || type === 'funnel') { note(tr.pa, tr.horizontal ? t.y : t.x, tr.horizontal ? t.x : t.y); if (!tr.va.raw.length) note(tr.va, [0]); tr.pa.positional = true; }
        else if (type === 'histogram') { note(tr.pa, tr.horizontal ? t.y : t.x); note(tr.va, [0]); tr.pa.positional = true; }
        else if (type === 'box' || type === 'violin') {
          const places = tr.horizontal ? t.y : t.x, own = tr.horizontal ? t.y0 : t.x0;
          note(tr.va, tr.horizontal ? t.x : t.y != null ? t.y : t.median);
          if (isList(places)) note(tr.pa, places); else { note(tr.pa, [own != null ? own : tr.name != null ? tr.name : `trace ${i}`]); if (own == null || typeof own === 'string') tr.pa.discrete = true; }
          tr.pa.positional = true;
        } else if (type === 'candlestick' || type === 'ohlc') { note(tr.xa, t.x); note(tr.ya, t.close); tr.xa.positional = true; }
        else { note(tr.xa, t.x, type === 'scatter' ? t.y : null); note(tr.ya, t.y); }
      }
    });
    const shown = P.traces.filter(tr => tr.shown);
    P.single = shown.length <= 1;
    const cart = shown.filter(tr => CARTESIAN.includes(tr.type));
    // ----- axes: overlays, types, then every trace's numbers
    for (const ax of [...P.axes.values()]) {
      const over = ax.lay.overlaying;
      if (over != null && over !== 'free' && over !== false) {
        const id = String(over) === ax.letter + '1' ? ax.letter : String(over);
        if (id[0] !== ax.letter || id === ax.id || !/^[xy]\d*$/.test(id)) kit.problem(`${ax.name}.overlaying "${over}" names no ${ax.letter} axis to lie over (as "${ax.letter}")`);
        else ax.base = axis(id);
      }
    }
    for (const ax of P.axes.values()) {
      ax.side = ax.lay.side || (ax.letter === 'y' ? (ax.base ? 'right' : 'left') : (ax.base ? 'top' : 'bottom'));
      ax.hidden = ax.lay.visible === false;
      setAxisType(P, ax);
    }
    const byPanel = new Map();
    for (const tr of cart) {
      const bx = tr.xa.base || tr.xa, by = tr.ya.base || tr.ya, key = bx.id + by.id;
      let panel = byPanel.get(key);
      if (!panel) { panel = { kind: 'cart', key, xa: bx, ya: by, axes: new Set([bx, by]), traces: [], tips: [], finders: [], bars: [], bar: null }; byPanel.set(key, panel); P.panels.push(panel); }
      panel.traces.push(tr); panel.axes.add(tr.xa); panel.axes.add(tr.ya); tr.panel = panel;
      for (const ax of [tr.xa, tr.ya, bx, by]) if (!ax.panels.includes(panel)) ax.panels.push(panel);
    }
    for (const tr of cart) {
      if (tr.type === 'scatter') calcScatter(P, tr);
      else if (tr.type === 'bar' || tr.type === 'waterfall') calcBar(P, tr);
      else if (tr.type === 'histogram') calcHistogram(P, tr);
      else if (tr.type === 'box' || tr.type === 'violin') calcBoxes(P, tr);
      else if (tr.type === 'candlestick' || tr.type === 'ohlc') calcCandles(P, tr);
      else if (tr.type === 'heatmap' || tr.type === 'histogram2d') calcHeatmap(P, tr);
      else if (tr.type === 'contour') calcContour(P, tr);
    }
    for (const panel of P.panels) {
      const of = (test, split) => { const groups = new Map(); for (const tr of panel.traces) if (test(tr)) { const k = split ? tr.pa.id + tr.va.id + tr.horizontal : ''; if (!groups.has(k)) groups.set(k, []); groups.get(k).push(tr); } return [...groups.values()]; };
      for (const g of of(tr => tr.type === 'histogram', true)) binHistograms(P, g);
      for (const g of of(tr => BARLIKE.has(tr.type), true)) groupBars(P, g);
      for (const g of of(tr => tr.type === 'funnel', true)) calcFunnel(P, g);
      for (const g of of(tr => tr.type === 'box', true)) groupBoxes(P, g, 'box');
      for (const g of of(tr => tr.type === 'violin', true)) groupBoxes(P, g, 'violin');
      const lines = panel.traces.filter(tr => tr.type === 'scatter');
      stackScatter(P, lines);
      for (const tr of lines) extentScatter(P, tr);
      // What the panel is, for its defaults: a picture of cells has no grid; marks alone get one both ways.
      panel.plain = panel.traces.every(tr => LAYER[tr.type] === 0);
      const funnel = panel.traces.some(tr => tr.type === 'funnel'), scattered = panel.traces.every(tr => tr.type === 'scatter' && !tr.lines);
      for (const ax of panel.axes) {
        const lay = ax.lay, value = panel.traces.some(tr => tr.va === ax && (BARLIKE.has(tr.type) || tr.type === 'box' || tr.type === 'violin'));
        if (funnel) { if (ax.letter === 'x' && lay.visible !== true) ax.hidden = true; if (ax.letter === 'y' && lay.autorange == null && lay.range == null) ax.flip = true; }
        ax.grid = lay.showgrid != null ? !!lay.showgrid : !(ax.base || ax.type === 'category' || ax.positional || panel.plain || funnel) && (ax.letter === 'y' ? !panel.traces.some(tr => tr.horizontal && tr.pa === ax) : value || ax.type === 'log' || scattered);
      }
      for (const tr of panel.traces) for (const b of [tr.bar, tr.mc && tr.mc.scale && isObj(tr.t.marker) && tr.t.marker.showscale ? { scale: tr.mc.scale, lo: tr.mc.lo, hi: tr.mc.hi, spec: tr.t.marker.colorbar } : null]) if (b && !panel.bars.some(q => q.scale === b.scale)) panel.bars.push(b);
    }
    for (const ax of P.axes.values()) { ax.frozen = true; if (ax.flip) ax.lay = Object.assign({}, ax.lay, { _reverse: true }); if (extra.rangeInData) ax.rangeInData = true; }
    // ----- the other panels: polar plots, and each trace that has a place of its own
    const polar = new Map();
    for (const tr of shown) {
      if (POLAR.includes(tr.type)) {
        const name = tr.t.subplot == null ? 'polar' : String(tr.t.subplot);
        if (!/^polar\d*$/.test(name)) throw new Error(`a polar trace's subplot is "polar", "polar2", … (it names layout.polar2); "${name}" isn't one (${TOPIC})`);
        let panel = polar.get(name);
        if (!panel) { panel = { kind: 'polar', key: name, lay: isObj(layout[name]) ? layout[name] : {}, traces: [], tips: [], finders: [], flush: !!extra.flush }; polar.set(name, panel); P.panels.push(panel); }
        panel.traces.push(tr); tr.panel = panel;
        const marker = isObj(tr.t.marker) ? tr.t.marker : {}, line = isObj(tr.t.line) ? tr.t.line : {}, mode = String(tr.t.mode != null ? tr.t.mode : 'lines+markers');
        tr.colour = env.colour(line.color, null) || env.colour(typeof marker.color === 'string' ? marker.color : null, null) || tr.hue;
        tr.legend = tr.type === 'barpolar' ? 'bar' : mode.includes('lines') ? (mode.includes('markers') ? 'line+marker' : 'line') : 'marker';
      } else if (DOMAIN.includes(tr.type)) { const panel = { kind: 'domain', key: tr.type + (tr.i || ''), traces: [tr], tips: [], finders: [] }; tr.panel = panel; P.panels.push(panel); }
    }
    // ----- the legend's entries
    const items = [];
    for (const tr of P.traces) {
      const t = tr.t;
      if (t.showlegend === false || (!tr.shown && t.visible !== 'legendonly')) continue;
      if (tr.type === 'pie' && tr.shown) {
        const labels = t.labels != null ? list(t.labels) : [], values = t.values != null ? list(t.values).map(toNum) : labels.map(() => 1), marker = isObj(t.marker) ? t.marker : {};
        let slices = labels.map((label, i) => ({ i, name: String(label), v: Math.max(0, isFinite(values[i]) ? values[i] : 0) }));
        if (t.sort !== false && !tr.unsorted) slices = slices.slice().sort((a, b) => b.v - a.v);
        const total = sum(slices.map(s => s.v)) || 1, quiet = (t.textinfo != null ? t.textinfo === 'none' : !!tr.quiet) || t.textposition === 'none';
        slices.forEach((s, k) => { if (!items.some(it => it.name === s.name && it.kind === 'bar')) items.push({ name: s.name + (quiet && t.texttemplate == null ? ` (${f.num(100 * s.v / total, 1)}%)` : ''), colour: env.colour(at(marker.colors, s.i), CHART_HUES[k % CHART_HUES.length]), kind: 'bar' }); });
      } else if (tr.legend && tr.name != null) items.push({ name: tr.name, colour: tr.legendColour || tr.colour, kind: tr.legend, dash: tr.dash, symbol: isObj(t.marker) && !isList(t.marker.symbol) ? t.marker.symbol : null, off: !tr.shown });
    }
    if (extra.legendItems) items.push(...extra.legendItems);
    const lg = isObj(layout.legend) ? layout.legend : {};
    const showLegend = (layout.showlegend != null ? !!layout.showlegend : extra.legend != null ? extra.legend : items.length > 1) && items.length > 0;
    const piesOnly = P.panels.length > 0 && P.panels.every(p => p.kind === 'domain' && p.traces[0].type === 'pie');
    let side = null;
    if (showLegend) {
      const lx = toNum(lg.x), ly = toNum(lg.y);
      if (extra.legendSide) side = extra.legendSide;
      else if (lg.orientation === 'h') side = isFinite(ly) && ly >= 0.5 ? 'top' : 'bottom';
      else if (lg.orientation === 'v' || isFinite(lx) || isFinite(ly)) side = !isFinite(lx) || lx >= 1 ? 'right' : lx < 0 ? 'left' : 'inside';
      else side = piesOnly ? 'right' : 'top';
      if (!['top', 'bottom', 'left', 'right', 'inside'].includes(side)) side = 'top';
    }
    // ----- places
    const title = titleText(layout.title), subtitle = (isObj(layout.title) ? titleText(layout.title.subtitle) : null) || extra.subtitle || null;
    let top = 0, bottom = H, left = 0, right = W;
    if (title) top += 24;
    if (subtitle) top += title ? 17 : 20;
    let legend = null;
    if (side === 'top' || side === 'bottom') {
      // At most about two fifths of the drawing's height: the rest are counted, not listed.
      const most = Math.max(1, Math.floor(H * 0.4 / 19));
      let listed = items, rows = legendRows(env, listed, W - 4);
      while (rows.length > most && listed.length > 1) { listed = listed.slice(0, -1); rows = legendRows(env, [...listed, { name: `+${items.length - listed.length} more`, kind: 'none' }], W - 4); }
      legend = { side, rows, height: rows.length * 19 + 3, width: Math.max(...rows.map(r => r[r.length - 1].x + r[r.length - 1].w)) };
      // One row shares the line the y axis's title is on, when both fit.
      const cells = P.panels.filter(p => p.kind === 'cart');
      const lone = side === 'top' && rows.length === 1 && cells.length === 1 && P.panels.length === 1 && ![...cells[0].axes].some(ax => ax.side === 'right' && titleText(ax.lay.title)) && !cells[0].bars.length;
      const yTitle = lone ? titleText(cells[0].ya.lay.title) : null;
      if (lone && legend.width + (yTitle ? env.width(yTitle, SIZE.label) + 24 : 0) <= W - 64) { legend.inline = cells[0]; cells[0].inlineLegend = true; }
      else if (side === 'top') top += legend.height; else bottom -= legend.height + 2;
    } else if (side === 'left' || side === 'right') {
      const most = Math.max(60, W * (piesOnly ? 0.45 : 0.3));
      for (const it of items) { it.show = env.fit(it.name, most - 20, SIZE.label); it.w = 18 + env.width(it.show, SIZE.label); }
      const fits = Math.max(1, Math.floor((H - top - 6) / 19)), list_ = items.length > fits ? items.slice(0, fits - 1) : items;
      legend = { side, items: list_, more: items.length - list_.length, width: Math.max(...items.map(it => it.w)) + 6 };
      if (side === 'right') right -= legend.width + 8; else left += legend.width + 8;
    } else if (side === 'inside') {
      for (const it of items) { it.show = env.fit(it.name, W * 0.4, SIZE.label); it.w = 18 + env.width(it.show, SIZE.label); }
      legend = { side, items, width: Math.max(...items.map(it => it.w)) + 16 };
    }
    const margin = isObj(layout.margin) ? layout.margin : {}, m = k => Math.max(0, toNum(margin[k]) || 0);
    const grid = isObj(layout.grid) ? layout.grid : null;
    const free = P.panels.filter(p => p.kind !== 'cart' && !(isObj(p.kind === 'polar' ? p.lay.domain : p.traces[0].t.domain) && Object.keys(p.kind === 'polar' ? p.lay.domain : p.traces[0].t.domain).length));
    let rows = 1, cols = 1, automatic = false;
    if (grid) {
      const named = isList(grid.subplots) ? grid.subplots : null, count = P.panels.length;
      rows = Math.max(0, Math.floor(toNum(grid.rows) || 0)) || (named ? named.length : 0);
      cols = Math.max(0, Math.floor(toNum(grid.columns) || 0)) || (named && isList(named[0]) ? named[0].length : 0);
      if (!rows && !cols) { rows = 1; cols = Math.max(1, count); } else if (!rows) rows = Math.max(1, Math.ceil(count / cols)); else if (!cols) cols = Math.max(1, Math.ceil(count / rows));
    } else if (free.length > 1 && free.length === P.panels.length) {
      // Several pies (or gauges, …) with no places given: side by side, wrapped to the drawing.
      automatic = true;
      cols = Math.min(free.length, Math.max(1, Math.floor((right - left) / 150)));
      rows = Math.ceil(free.length / cols);
    }
    const axisPlace = ax => {
      const lay = ax.lay;
      if (isList(lay.domain) && lay.domain.length === 2 && isFinite(toNum(lay.domain[0])) && isFinite(toNum(lay.domain[1]))) return { domain: [clamp(+lay.domain[0], 0, 1), clamp(+lay.domain[1], 0, 1)] };
      if (!grid) return { cell: 0 };
      const n = +(ax.id.slice(1) || 1) - 1, x = ax.letter === 'x', own = grid[ax.letter + 'axes'];
      let k = n;
      if (isList(grid.subplots)) {
        k = 0;
        grid.subplots.forEach((row, r) => list(row).forEach((name, c) => { const mm = /^(x\d*)(y\d*)$/.exec(String(name)); if (mm && (x ? mm[1] : mm[2]) === ax.id) k = x ? c : r; }));
      } else if (isList(own)) k = Math.max(0, list(own).indexOf(ax.id));
      else if (grid.pattern === 'independent') k = x ? n % cols : Math.floor(n / cols);
      k = clamp(k, 0, (x ? cols : rows) - 1);
      if (!x && grid.roworder === 'bottom to top') k = rows - 1 - k;
      return { cell: k };
    };
    let next = 0;
    for (const p of P.panels) {
      if (p.kind === 'cart') {
        const px = axisPlace(p.xa), py = axisPlace(p.ya);
        p.place = px.domain || py.domain ? { dx: px.domain || [px.cell / cols, (px.cell + 1) / cols], dy: py.domain || [1 - (py.cell + 1) / rows, 1 - py.cell / rows] } : { row: py.cell, col: px.cell };
        continue;
      }
      const d = p.kind === 'polar' ? p.lay.domain : p.traces[0].t.domain, dom = isObj(d) ? d : {};
      if (isList(dom.x) || isList(dom.y)) p.place = { dx: isList(dom.x) ? [clamp(+dom.x[0], 0, 1), clamp(+dom.x[1], 0, 1)] : [0, 1], dy: isList(dom.y) ? [clamp(+dom.y[0], 0, 1), clamp(+dom.y[1], 0, 1)] : [0, 1] };
      else if (automatic) { p.place = { row: Math.floor(next / cols), col: next % cols }; next++; }
      else p.place = { row: clamp(Math.floor(toNum(dom.row) || 0), 0, rows - 1), col: clamp(Math.floor(toNum(dom.column) || 0), 0, cols - 1) };
    }
    const colOf = p => p.place.col != null ? p.place.col : p.place.dx[0], rowOf = p => p.place.row != null ? p.place.row : 1 - p.place.dy[0];
    for (const ax of P.axes.values()) {
      if (!ax.panels.length) continue;
      const better = (p, best) => ax.letter === 'x' ? (ax.side === 'top' ? rowOf(p) < rowOf(best) : rowOf(p) > rowOf(best)) : (ax.side === 'right' ? colOf(p) > colOf(best) : colOf(p) < colOf(best));
      ax.home = ax.panels.reduce((best, p) => better(p, best) ? p : best, ax.panels[0]);
    }
    for (const p of P.panels) if (p.kind === 'cart') p.twoTitles = [...p.axes].filter(ax => ax.letter === 'y' && ax.home === p && titleText(ax.lay.title)).length > 1 || !!p.inlineLegend;
    const solve = () => {
      for (const p of P.panels) p.needs = p.kind === 'cart' ? cartNeeds(P, p) : { l: 4, t: 4, r: 4, b: 4 };
      const inCells = P.panels.filter(p => p.place.row != null), byDomain = P.panels.filter(p => p.place.dx);
      const Ls = new Array(cols).fill(0), Rs = new Array(cols).fill(0), Ts = new Array(rows).fill(0), Bs = new Array(rows).fill(0);
      for (const p of inCells) { const c = p.place.col, r = p.place.row; Ls[c] = Math.max(Ls[c], p.needs.l); Rs[c] = Math.max(Rs[c], p.needs.r); Ts[r] = Math.max(Ts[r], p.needs.t); Bs[r] = Math.max(Bs[r], p.needs.b); }
      Ls[0] = Math.max(Ls[0], m('l')); Rs[cols - 1] = Math.max(Rs[cols - 1], m('r')); Ts[0] = Math.max(Ts[0], m('t') - top); Bs[rows - 1] = Math.max(Bs[rows - 1], m('b') - (H - bottom));
      const gapX = cols > 1 ? 10 : 0, gapY = rows > 1 ? 8 : 0;
      const pw = Math.max(16, (right - left - sum(Ls) - sum(Rs) - gapX * (cols - 1)) / cols), ph = Math.max(16, (bottom - top - sum(Ts) - sum(Bs) - gapY * (rows - 1)) / rows);
      const xs = [], ys = [];
      let x = left, y = top;
      for (let c = 0; c < cols; c++) { xs.push(x + Ls[c]); x += Ls[c] + pw + Rs[c] + gapX; }
      for (let r = 0; r < rows; r++) { ys.push(y + Ts[r]); y += Ts[r] + ph + Bs[r] + gapY; }
      for (const p of inCells) p.rect = [xs[p.place.col], ys[p.place.row], xs[p.place.col] + pw, ys[p.place.row] + ph];
      if (byDomain.length) {
        const l = Math.max(m('l'), ...byDomain.map(p => p.needs.l)), r = Math.max(m('r'), ...byDomain.map(p => p.needs.r)), t = Math.max(m('t') - top, ...byDomain.map(p => p.needs.t)), b = Math.max(m('b') - (H - bottom), ...byDomain.map(p => p.needs.b));
        const x0 = left + l, y1 = bottom - b, iw = Math.max(16, right - r - x0), ih = Math.max(16, y1 - top - t);
        for (const p of byDomain) p.rect = [x0 + p.place.dx[0] * iw, y1 - p.place.dy[1] * ih, x0 + p.place.dx[1] * iw, y1 - p.place.dy[0] * ih];
      }
      for (const p of P.panels) {
        if (p.kind !== 'cart') continue;
        for (const ax of p.axes) { if (ax.letter === 'x') { ax.p0 = p.rect[0]; ax.p1 = p.rect[2]; } else { ax.p0 = p.rect[3]; ax.p1 = p.rect[1]; } }
        if (p.bar) p.barX = p.rect[2] + p.barOffset;
      }
    };
    for (const ax of P.axes.values()) { if (ax.letter === 'x') { ax.p0 = 0; ax.p1 = Math.max(40, (right - left - 70) / cols); } else { ax.p0 = Math.max(30, (bottom - top - 50) / rows); ax.p1 = 0; } }
    for (let pass = 0; pass < 4; pass++) {
      for (const ax of P.axes.values()) { const len = Math.max(16, Math.abs(ax.p1 - ax.p0)), n = tickCount(ax, len); setRange(ax, len, n); setTicks(ax, len, n); fitTicks(ax, len); }
      for (const p of P.panels) if (p.kind === 'cart' && p.bars.length) p.bar = barInfo(P, p, p.rect ? p.rect[3] - p.rect[1] : (bottom - top - 50) / rows);
      solve();
    }
    // Equal scales: a unit of one axis as long as the other's (yaxis.scaleanchor: 'x').
    for (const p of P.panels) {
      if (p.kind !== 'cart') continue;
      const anchored = [p.ya, p.xa].find(ax => ax.lay.scaleanchor != null && (ax.lay.scaleanchor === (ax === p.ya ? p.xa.id : p.ya.id)));
      if (!anchored || p.xa.type !== 'linear' || p.ya.type !== 'linear') continue;
      const ratio = (toNum(anchored.lay.scaleratio) > 0 ? +anchored.lay.scaleratio : 1), k = anchored === p.ya ? ratio : 1 / ratio;
      const ux = (p.rect[2] - p.rect[0]) / Math.abs(p.xa.range[1] - p.xa.range[0]), uy = (p.rect[3] - p.rect[1]) / Math.abs(p.ya.range[1] - p.ya.range[0]);
      if (uy > ux * k) { const h = Math.abs(p.ya.range[1] - p.ya.range[0]) * ux * k, cut = (p.rect[3] - p.rect[1] - h) / 2; p.rect[1] += cut; p.rect[3] -= cut; }
      else { const w = Math.abs(p.xa.range[1] - p.xa.range[0]) * uy / k, cut = (p.rect[2] - p.rect[0] - w) / 2; p.rect[0] += cut; p.rect[2] -= cut; }
      for (const ax of p.axes) { if (ax.letter === 'x') { ax.p0 = p.rect[0]; ax.p1 = p.rect[2]; } else { ax.p0 = p.rect[3]; ax.p1 = p.rect[1]; } }
      if (p.bar) p.barX = p.rect[2] + p.barOffset;
    }
    for (const ax of P.axes.values()) fitTicks(ax, Math.max(16, Math.abs(ax.p1 - ax.p0)));
    if (P.panels.length) P.paper = [Math.min(...P.panels.map(p => p.rect[0])), Math.min(...P.panels.map(p => p.rect[1])), Math.max(...P.panels.map(p => p.rect[2])), Math.max(...P.panels.map(p => p.rect[3]))];
    // ----- the drawing, back to front
    if (title) { const xa = isObj(layout.title) ? layout.title : {}, centre = xa.xanchor === 'center' || toNum(xa.x) === 0.5 || extra.titleAlign === 'center', end = xa.xanchor === 'right' || toNum(xa.x) === 1 || extra.titleAlign === 'end'; env.text(centre ? W / 2 : end ? W : 0, 16, env.fit(title, W, SIZE.title, 700), SIZE.title, 'ink', centre ? 'middle' : end ? 'end' : 'start', 700); }
    if (subtitle) { const centre = extra.titleAlign === 'center', end = extra.titleAlign === 'end'; env.text(centre ? W / 2 : end ? W : 0, title ? 33 : 14, env.fit(subtitle, W, SIZE.label), SIZE.label, 'muted', centre ? 'middle' : end ? 'end' : 'start'); }
    const cartPanels = P.panels.filter(p => p.kind === 'cart');
    for (const p of cartPanels) drawGrid(P, p);
    drawShapes(P, 'below');
    const results = {};
    for (const p of P.panels) {
      if (p.kind === 'polar') { results[p.key] = drawPolar(P, p); continue; }
      if (p.kind === 'domain') { results[p.key] = DRAW_DOMAIN[p.traces[0].type](P, p, p.traces[0]); continue; }
      const [L, T, R, B] = p.rect;
      const spills = [...p.axes].some(ax => { const lo = Math.min(ax.range[0], ax.range[1]), hi = Math.max(ax.range[0], ax.range[1]), eps = (hi - lo) * 1e-6; return ax.fixed && ax.ext.some(e => e.lo < lo - eps || e.hi > hi + eps); });
      const traces = p.traces.slice().sort((a, b) => LAYER[a.type] - LAYER[b.type] || a.i - b.i);
      const inside = () => { for (const tr of traces) DRAW[tr.type](P, p, tr); };
      if (spills) f.group({ clip: { rect: [r1(L), r1(T), r1(R - L), r1(B - T)] } }, inside); else inside();
      drawAxes(P, p);
      drawBar(P, p);
      results[p.key] = axesOf(p, p.xa, p.ya);
      for (const xa of p.axes) for (const ya of p.axes) if (xa.letter === 'x' && ya.letter === 'y' && (xa !== p.xa || ya !== p.ya) && p.traces.some(tr => tr.xa === xa && tr.ya === ya)) results[xa.id + ya.id] = axesOf(p, xa, ya);
    }
    drawShapes(P, 'above');
    drawAnnotations(P);
    if (legend) {
      const y0 = legend.inline ? legend.inline.rect[1] - 9 : null;
      if (legend.rows) {
        legend.rows.forEach((row, k) => {
          const w = row[row.length - 1].x + row[row.length - 1].w, lx = toNum(lg.x), centre = lg.xanchor === 'center' || extra.legendAlign === 'center', start = extra.legendAlign === 'start' || lg.xanchor === 'left' || (isFinite(lx) && lx <= 0.1 && lg.xanchor !== 'right');
          // Above: at the right, over the plot's end. Below: centred under the plots. Either: where the page says.
          const mid = clamp((P.paper[0] + P.paper[2] - w) / 2, 0, Math.max(0, W - w));
          const x0 = legend.inline ? legend.inline.rect[2] - w : centre ? mid : start ? 0 : legend.side === 'bottom' && !extra.legendAlign && lg.xanchor !== 'right' ? mid : legend.rows.length > 1 ? 0 : W - w;
          const y = y0 != null ? y0 : legend.side === 'top' ? top - legend.height + 14 + k * 19 : bottom + 16 + k * 19;
          for (const it of row) { drawSwatch(env, it, x0 + it.x, y); env.text(x0 + it.x + 18, y, it.show, SIZE.label, 'muted'); }
        });
      } else {
        const inside = legend.side === 'inside', host = inside ? (cartPanels[0] || P.panels[0]).rect : null, lx = toNum(lg.x), ly = toNum(lg.y);
        const h = (legend.items.length + (legend.more ? 1 : 0)) * 19;
        let x = legend.side === 'right' ? right + 10 : 0, y = Math.max(top + 4, piesOnly ? (top + H - h) / 2 : (P.panels[0] ? P.panels[0].rect[1] : top));
        if (inside) {
          // In the plot, at layout.legend's x and y (fractions of the plot), by its anchors.
          const fx = isFinite(lx) ? clamp(lx, 0, 1) : 1, fy = isFinite(ly) ? clamp(ly, 0, 1) : 1, auto = (v, lo, mid, hi) => v < 1 / 3 ? lo : v > 2 / 3 ? hi : mid;
          const ax_ = lg.xanchor === 'left' ? 0 : lg.xanchor === 'center' ? 0.5 : lg.xanchor === 'right' ? 1 : auto(fx, 0, 0.5, 1), ay_ = lg.yanchor === 'top' ? 0 : lg.yanchor === 'middle' ? 0.5 : lg.yanchor === 'bottom' ? 1 : auto(fy, 1, 0.5, 0);
          x = clamp(host[0] + fx * (host[2] - host[0]) - ax_ * legend.width, host[0] + 6, Math.max(host[0] + 6, host[2] - legend.width - 6));
          y = clamp(host[3] - fy * (host[3] - host[1]) - ay_ * (h + 8), host[1] + 6, Math.max(host[1] + 6, host[3] - h - 14));
        }
        if (inside) { f.rect(r1(x), r1(y), r1(legend.width), r1(h + 8), { fill: 'card/90', stroke: 'line', 'stroke-width': 1, rx: 6 }); x += 8; y += 5; }
        legend.items.forEach((it, k) => { drawSwatch(env, it, x, y + 13 + k * 19); env.text(x + 18, y + 13 + k * 19, it.show, SIZE.label, 'muted'); });
        if (legend.more) env.text(x, y + 13 + legend.items.length * 19, `+${legend.more} more`, SIZE.label, 'faint');
      }
    }
    installHover(P);
    // ----- what the page gets back: the first plot's axes, and every plot's by its name
    const first = P.panels[0] ? results[P.panels[0].key] : { box: [0, 0, W, H] };
    const out = Object.assign({}, first);
    out.subplots = results;
    for (const k of Object.keys(results)) if (!(k in out)) out[k] = results[k];
    return out;
  }

  // ---------- Chart.js: f.chart(config), as new Chart(ctx, config), turned into traces and a layout ----------
  const CHART_TYPES = ['line', 'bar', 'scatter', 'bubble', 'pie', 'doughnut', 'polarArea', 'radar'];
  const SCALE_TYPES = { linear: 'linear', logarithmic: 'log', time: 'date', timeseries: 'date', category: 'category' };
  const POINT_STYLES = { circle: 'circle', rect: 'square', rectRounded: 'square', rectRot: 'diamond', triangle: 'triangle-up', cross: 'cross', crossRot: 'x', star: 'star', line: 'line-ew', dash: 'line-ew' };
  const TIME_UNITS = { millisecond: 1, second: SECOND, minute: MINUTE, hour: HOUR, day: DAY, week: 7 * DAY, month: 'M1', quarter: 'M3', year: 'M12' };
  function chart(env, config) {
    const kit = env.kit;
    config = isObj(config) ? config : {};
    const type = config.type == null ? 'line' : String(config.type);
    if (!CHART_TYPES.includes(type)) {
      const near = Core.nearest(type, CHART_TYPES);
      throw new Error(`f.chart can't draw a chart of type "${type}"${near.length ? ` (nearest: ${near.join(', ')})` : ''}. It draws ${CHART_TYPES.join(', ')} (${TOPIC})`);
    }
    checkAttrs(kit, config, TRIES.chartjs, '');
    const data = isObj(config.data) ? config.data : {}, options = isObj(config.options) ? config.options : {}, plugins = isObj(options.plugins) ? options.plugins : {}, scales = isObj(options.scales) ? options.scales : {};
    const datasets = list(data.datasets).filter(isObj), labels = data.labels != null ? list(data.labels) : null, elements = isObj(options.elements) ? options.elements : {};
    const horizontal = options.indexAxis === 'y';
    if (options.indexAxis != null && options.indexAxis !== 'x' && options.indexAxis !== 'y') kit.problem(`options.indexAxis "${options.indexAxis}" isn't x or y`);
    const layout = {}, traces = [], extras = [], extra = { internal: true, traces: extras, rangeInData: true };
    const shownTitle = t => isObj(t) && t.display !== false ? (isList(t.text) ? Array.from(t.text).join(' ') : t.text) : null;
    layout.title = shownTitle(plugins.title);
    extra.subtitle = titleText(shownTitle(plugins.subtitle));
    if (isObj(plugins.title) && plugins.title.align) extra.titleAlign = plugins.title.align;
    const legend = isObj(plugins.legend) ? plugins.legend : {};
    if (legend.display != null) extra.legend = !!legend.display;
    if (legend.position != null) { extra.legendSide = legend.position === 'chartArea' ? 'inside' : String(legend.position); if (!['top', 'bottom', 'left', 'right', 'inside'].includes(extra.legendSide)) { kit.problem(`options.plugins.legend.position "${legend.position}" isn't top, bottom, left, right or chartArea`); extra.legendSide = 'top'; } }
    if (legend.align != null) extra.legendAlign = String(legend.align);
    const tooltip = isObj(plugins.tooltip) ? plugins.tooltip : {}, mode = (isObj(options.interaction) ? options.interaction.mode : null) || tooltip.mode || 'nearest';
    if (tooltip.enabled === false) extra.hover = false;
    else if (mode === 'index') extra.hover = horizontal ? 'y unified' : 'x unified';
    else if (mode === 'x' || mode === 'y') extra.hover = mode + ' unified';
    else { if (!['nearest', 'point', 'dataset'].includes(mode)) kit.problem(`options.interaction.mode "${mode}" isn't nearest, index, point, x or y`); extra.hover = 'closest'; }
    const one = c => isList(c) ? null : c == null ? null : c;
    // A fill written opaque is an area's tint, not a slab.
    const soft = c => { const name = chartColour(one(c), env.state.issued); return name && name.includes('/') ? name : null; };
    const hidden = d => d.hidden === true ? { visible: false } : {};

    if (type === 'pie' || type === 'doughnut') {
      const d = datasets[0] || {};
      if (datasets.length > 1) kit.problem(`data.datasets[1] is ignored (a ${type} draws its first dataset)`);
      const cut = d.cutout != null ? d.cutout : options.cutout != null ? options.cutout : type === 'doughnut' ? '50%' : 0;
      const hole = typeof cut === 'string' && cut.trim().endsWith('%') ? parseFloat(cut) / 100 : toNum(cut) > 1 ? clamp(toNum(cut) / (Math.min(env.W, env.H) / 2), 0, 0.9) : toNum(cut) || 0;
      traces.push(Object.assign({ type: 'pie', labels: labels || list(d.data).map((_, i) => `${i + 1}`), values: d.data, name: d.label, hole, direction: 'clockwise', sort: false, rotation: toNum(options.rotation) || 0, marker: { colors: isList(d.backgroundColor) ? d.backgroundColor : null, line: toNum(d.borderWidth) >= 0 && d.borderWidth != null ? { width: +d.borderWidth, color: one(d.borderColor) } : undefined } }, hidden(d)));
      extras.push({ unsorted: true, quiet: true });
      return plot(env, traces, layout, extra);
    }
    const radial = isObj(scales.r) ? scales.r : {}, rticks = isObj(radial.ticks) ? radial.ticks : {};
    const radialAxis = values => {
      const a = { showticklabels: rticks.display !== false, showgrid: !(isObj(radial.grid) && radial.grid.display === false), visible: radial.display !== false };
      const known = values.map(toNum).filter(isFinite), lowest = known.length ? Math.min(...known) : 0, highest = known.length ? Math.max(...known) : 1;
      const lo = radial.min != null ? +radial.min : radial.suggestedMin != null ? Math.min(+radial.suggestedMin, lowest) : null, hi = radial.max != null ? +radial.max : radial.suggestedMax != null ? Math.max(+radial.suggestedMax, highest) : null;
      a.range = [lo, hi];
      if (toNum(rticks.stepSize) > 0) a.dtick = +rticks.stepSize;
      if (typeof rticks.callback === 'function') a._callback = rticks.callback;
      return a;
    };
    if (type === 'polarArea') {
      const d = datasets[0] || {}, names = labels || list(d.data).map((_, i) => `${i + 1}`), n = Math.max(1, names.length);
      if (datasets.length > 1) kit.problem('data.datasets[1] is ignored (a polarArea draws its first dataset)');
      const colours = names.map((_, i) => chartColour(at(d.backgroundColor, i), env.state.issued) || CHART_HUES[i % CHART_HUES.length]);
      traces.push(Object.assign({ type: 'barpolar', r: d.data, theta: names.map(String), name: d.label, showlegend: false, marker: { color: colours, line: { width: d.borderWidth != null ? +d.borderWidth : 1.5, color: one(d.borderColor) } } }, hidden(d)));
      extras.push({});
      // Chart.js starts its first slice at twelve o'clock and goes clockwise.
      layout.polar = { bargap: 0, radialaxis: radialAxis(list(d.data)), angularaxis: { type: 'category', direction: 'clockwise', rotation: 90 - 180 / n, showticklabels: false, showgrid: false } };
      extra.flush = true;
      extra.legendItems = d.hidden === true ? [] : names.map((name, i) => ({ name: String(name), colour: colours[i], kind: 'bar' }));
      if (extra.legend == null) extra.legend = true;
      return plot(env, traces, layout, extra);
    }
    const lineOf = (d, k, kind) => {
      const el = isObj(elements.line) ? elements.line : {}, tension = toNum(d.tension != null ? d.tension : el.tension) || 0, stepped = d.stepped;
      const line = { color: one(d.borderColor) || one(d.backgroundColor), dash: isList(d.borderDash) && d.borderDash.length ? Array.from(d.borderDash) : undefined };
      const width = d.borderWidth != null ? d.borderWidth : el.borderWidth;
      if (width != null && !isList(width)) line.width = +width;
      if (stepped) { line.shape = stepped === 'before' ? 'vh' : stepped === 'middle' ? 'hvh' : 'hv'; if (![true, 'before', 'after', 'middle'].includes(stepped)) kit.problem(`data.datasets[${k}].stepped "${stepped}" isn't true, before, after or middle`); }
      else if (tension > 0 && kind !== 'radar') { line.shape = 'spline'; line.smoothing = clamp(tension * 2.5, 0, 1.3); }
      return line;
    };
    const markerOf = (d, kind, radius) => {
      const style = d.pointStyle != null ? d.pointStyle : isObj(elements.point) ? elements.point.pointStyle : null, marker = { color: one(d.pointBackgroundColor) || (kind === 'line' || kind === 'radar' ? one(d.borderColor) || one(d.backgroundColor) : one(d.backgroundColor) || one(d.borderColor)) };
      if (isList(d.backgroundColor) && kind !== 'line' && kind !== 'radar') marker.color = Array.from(d.backgroundColor);
      if (radius != null) marker.size = 2 * radius;
      if (style != null && style !== false) { if (POINT_STYLES[style]) marker.symbol = POINT_STYLES[style]; else kit.problem(`pointStyle "${style}" isn't one the charts draw (${Object.keys(POINT_STYLES).join(', ')})`); }
      if (toNum(d.pointBorderWidth) > 0 && d.pointBorderColor != null) marker.line = { color: one(d.pointBorderColor), width: +d.pointBorderWidth };
      return marker;
    };
    const radiusOf = d => { const r = d.pointRadius != null ? d.pointRadius : isObj(elements.point) ? elements.point.radius : null; return r == null || isList(r) ? null : +r; };
    // fill: true, 'origin', 'start', 'end', '+1', '-1', an index, or { target }.
    const fillOf = (d, k, kind) => {
      let fill = isObj(d.fill) ? d.fill.target : d.fill;
      if (fill === undefined && kind === 'radar') fill = 'origin';
      if (fill == null || fill === false) return null;
      if (fill === true || fill === 'origin') return 'origin';
      if (fill === 'start' || fill === 'end') return fill;
      const rel = /^([+-])(\d+)$/.exec(String(fill));
      const target = rel ? k + (rel[1] === '-' ? -1 : 1) * +rel[2] : typeof fill === 'number' ? fill : NaN;
      if (Number.isInteger(target) && target >= 0 && target < datasets.length && target !== k) return target;
      kit.problem(`data.datasets[${k}].fill "${fill}" isn't true, 'origin', 'start', 'end', a dataset's index, or '+1' / '-1' for the one after or before`);
      return null;
    };
    if (type === 'radar') {
      const names = (labels || []).map(String);
      datasets.forEach((d, k) => {
        const radius = radiusOf(d), fill = fillOf(d, k, 'radar');
        traces.push(Object.assign({ type: 'scatterpolar', r: d.data, theta: names.length ? names : undefined, name: d.label, mode: radius === 0 ? 'lines' : 'lines+markers', line: lineOf(d, k, 'radar'), marker: markerOf(d, 'radar', radius), fill: fill == null ? 'none' : 'toself', fillcolor: soft(d.backgroundColor) || undefined, connectgaps: !!d.spanGaps }, hidden(d)));
        extras.push({ closed: true });
      });
      const circular = isObj(radial.grid) && radial.grid.circular;
      layout.polar = { gridshape: circular ? 'circular' : 'linear', radialaxis: radialAxis(datasets.flatMap(d => list(d.data))), angularaxis: { type: 'category', direction: 'clockwise', rotation: 90, categoryarray: names, showticklabels: !(isObj(radial.pointLabels) && radial.pointLabels.display === false), showgrid: !(isObj(radial.angleLines) && radial.angleLines.display === false) } };
      return plot(env, traces, layout, extra);
    }
    // ----- line, bar, scatter and bubble, on scales
    const letterOf = id => { const s = isObj(scales[id]) ? scales[id] : {}; return s.axis === 'x' || s.axis === 'y' ? s.axis : s.position === 'left' || s.position === 'right' ? 'y' : s.position === 'top' || s.position === 'bottom' ? 'x' : String(id)[0] === 'y' ? 'y' : 'x'; };
    const ids = { x: ['x'], y: ['y'] };
    for (const id of [...Object.keys(scales), ...datasets.flatMap(d => [d.xAxisID, d.yAxisID]).filter(v => v != null).map(String)]) { if (id === 'r') continue; const l = letterOf(id); if (!ids[l].includes(id)) ids[l].push(id); }
    const plotly = (id, letter) => { const k = Math.max(0, ids[letter].indexOf(String(id == null ? letter : id))); return letter + (k ? k + 1 : ''); };
    const useLabels = labels != null && type !== 'scatter' && type !== 'bubble';
    for (const letter of ['x', 'y']) ids[letter].forEach((id, k) => {
      const s = isObj(scales[id]) ? scales[id] : {}, a = {}, ticks = isObj(s.ticks) ? s.ticks : {}, grid = isObj(s.grid) ? s.grid : {};
      const index = (letter === 'x') !== horizontal;
      if (s.type != null) { if (!SCALE_TYPES[s.type]) throw new Error(`options.scales.${id}.type "${s.type}" isn't a scale the charts have (${Object.keys(SCALE_TYPES).join(', ')}; ${TOPIC})`); a.type = SCALE_TYPES[s.type]; }
      else if (index && k === 0) a.type = useLabels ? 'category' : undefined;
      if (isList(s.labels)) a.categoryarray = Array.from(s.labels);
      const title = shownTitle(s.title);
      if (title != null) a.title = title;
      if (s.min != null || s.max != null) a.range = [s.min != null ? s.min : null, s.max != null ? s.max : null];
      if (s.suggestedMin != null) a._softMin = a.type === 'log' ? Math.log10(+s.suggestedMin) : +s.suggestedMin;
      if (s.suggestedMax != null) a._softMax = a.type === 'log' ? Math.log10(+s.suggestedMax) : +s.suggestedMax;
      if (s.beginAtZero) a.rangemode = 'tozero';
      // (A horizontal chart's labels run from the top, as Chart.js lists them.)
      if (!!s.reverse !== (horizontal && letter === 'y' && k === 0)) a._reverse = true;
      if (grid.display != null) a.showgrid = !!grid.display;
      if (grid.drawOnChartArea === false) a.showgrid = false;
      if (toNum(ticks.stepSize) > 0) a.dtick = +ticks.stepSize;
      if (toNum(ticks.maxTicksLimit) > 0) a.nticks = +ticks.maxTicksLimit;
      if (ticks.display === false) a.showticklabels = false;
      if (typeof ticks.callback === 'function') a._callback = ticks.callback;
      if (s.display === false) a.visible = false;
      if (isObj(s.time) && s.time.unit != null) { if (TIME_UNITS[s.time.unit]) a.dtick = TIME_UNITS[s.time.unit]; else kit.problem(`options.scales.${id}.time.unit "${s.time.unit}" isn't ${Object.keys(TIME_UNITS).join(', ')}`); }
      if (s.position === 'right' || s.position === 'top' || s.position === 'left' || s.position === 'bottom') a.side = s.position;
      if (k > 0) { a.overlaying = letter; if (!a.side) a.side = letter === 'y' ? 'right' : 'top'; }
      layout[letter + 'axis' + (k ? k + 1 : '')] = a;
    });
    const valueLetter = horizontal ? 'x' : 'y', indexLetter = horizontal ? 'y' : 'x';
    const stackedOn = letter => ids[letter].some(id => isObj(scales[id]) && scales[id].stacked);
    const stackValues = stackedOn(valueLetter);
    layout.barmode = stackValues ? 'relative' : stackedOn(indexLetter) ? 'overlay' : 'group';
    const barDefaults = isObj(options.datasets) && isObj(options.datasets.bar) ? options.datasets.bar : {};
    const pick = key => { const v = datasets.map(d => (d.type || type) === 'bar' ? d[key] : null).find(x => x != null); return v != null ? v : barDefaults[key]; };
    if (pick('categoryPercentage') != null) layout.bargap = clamp(1 - toNum(pick('categoryPercentage')), 0, 0.95);
    if (pick('barPercentage') != null) layout.bargroupgap = clamp(1 - toNum(pick('barPercentage')), 0, 0.9);
    const stacks = [...new Set(datasets.filter(d => (d.type || type) === 'bar' && d.stack != null).map(d => String(d.stack)))];
    datasets.forEach((d, k) => {
      const kind = d.type == null ? type : String(d.type);
      if (!['line', 'bar', 'scatter', 'bubble'].includes(kind)) throw new Error(`data.datasets[${k}].type "${kind}" can't share a chart with ${type}: on scales the charts draw line, bar, scatter and bubble (${TOPIC})`);
      const points = list(d.data).map((v, j) => isObj(v) ? v : isList(v) ? { span: Array.from(v), j } : { j, v });
      const indexOf = p => p.span || 'v' in p ? (labels && labels[p.j] != null ? labels[p.j] : p.j) : p[indexLetter], valueOf = p => p.span ? toNum(p.span[1]) - toNum(p.span[0]) : 'v' in p ? p.v : p[valueLetter];
      const along = points.map(indexOf), values = points.map(valueOf);
      const base = { name: d.label, xaxis: plotly(d.xAxisID, 'x'), yaxis: plotly(d.yAxisID, 'y') };
      base[indexLetter] = along; base[valueLetter] = values;
      if (kind === 'bar') {
        const tr = Object.assign(base, { type: 'bar', marker: { color: isList(d.backgroundColor) ? Array.from(d.backgroundColor) : one(d.backgroundColor) || one(d.borderColor) } }, hidden(d));
        if (toNum(d.borderWidth) > 0 && one(d.borderColor)) tr.marker.line = { color: one(d.borderColor), width: +d.borderWidth };
        if (horizontal) tr.orientation = 'h';
        if (points.some(p => p.span)) tr.base = points.map(p => p.span ? toNum(p.span[0]) : 0);
        if (stacks.length > 1 || (stacks.length === 1 && d.stack == null && stackValues)) tr.offsetgroup = d.stack != null ? String(d.stack) : `dataset ${k}`;
        traces.push(tr); extras.push({});
        return;
      }
      const showLine = kind === 'line' ? d.showLine !== false : !!d.showLine, bubble = kind === 'bubble';
      let radius = radiusOf(d);
      const marker = markerOf(d, kind, bubble ? null : radius);
      if (bubble) { marker.size = points.map(p => 2 * (isFinite(toNum(p.r)) ? +p.r : 3)); marker.sizemode = 'diameter'; radius = null; }
      const fill = fillOf(d, k, kind), tr = Object.assign(base, { type: 'scatter', mode: (showLine ? 'lines' : '') + (radius === 0 && showLine ? '' : (showLine ? '+' : '') + 'markers'), line: lineOf(d, k, kind), marker, connectgaps: !!d.spanGaps }, hidden(d));
      const more = { exactSizes: bubble };
      if (fill != null) {
        if (soft(d.backgroundColor)) tr.fillcolor = soft(d.backgroundColor);
        if (stackValues && kind === 'line') tr.fill = 'tonexty'; else more.fillTo = fill;
      }
      if (stackValues && kind === 'line') tr.stackgroup = base.xaxis + base.yaxis;
      traces.push(tr); extras.push(more);
    });
    // The annotation plugin's lines, boxes, labels and points, as shapes and annotations.
    const ann = isObj(plugins.annotation) ? plugins.annotation.annotations : null;
    const notes = isList(ann) ? Array.from(ann) : isObj(ann) ? Object.keys(ann).map(k => ann[k]) : [];
    layout.shapes = []; layout.annotations = [];
    notes.forEach((a, k) => {
      if (!isObj(a) || a.display === false) return;
      checkAttrs(kit, a, TRIES.annotation, `options.plugins.annotation.annotations[${k}].`);
      const kind = a.type == null ? 'line' : String(a.type);
      if (!['line', 'box', 'ellipse', 'label', 'point'].includes(kind)) { kit.problem(`options.plugins.annotation.annotations[${k}].type "${kind}" isn't line, box, ellipse, label or point`); return; }
      const xid = plotly(a.xScaleID, 'x'), yid = plotly(a.yScaleID, 'y');
      const lab = isObj(a.label) && a.label.display !== false && a.label.content != null ? { text: isList(a.label.content) ? Array.from(a.label.content).join(' ') : String(a.label.content), textposition: a.label.position === 'start' ? 'start' : a.label.position === 'end' ? 'end' : kind === 'line' ? 'middle' : 'top left', font: { color: a.label.color } } : undefined;
      const line = { color: a.borderColor, width: a.borderWidth != null ? +a.borderWidth : kind === 'line' ? 2 : 1, dash: isList(a.borderDash) && a.borderDash.length ? Array.from(a.borderDash) : undefined };
      const layer = a.drawTime === 'beforeDatasetsDraw' || a.drawTime === 'beforeDraw' ? 'below' : 'above';
      const span = (lo, hi, id) => lo == null && hi == null ? { ref: id + ' domain', a: 0, b: 1 } : { ref: id, a: lo != null ? lo : hi, b: hi != null ? hi : lo };
      if (kind === 'label') { layout.annotations.push({ x: a.xValue != null ? a.xValue : 0.5, y: a.yValue != null ? a.yValue : 0.5, xref: a.xValue != null ? xid : xid + ' domain', yref: a.yValue != null ? yid : yid + ' domain', text: isList(a.content) ? Array.from(a.content).join('<br>') : String(a.content == null ? '' : a.content), showarrow: false, font: { color: a.color, size: isObj(a.font) ? a.font.size : undefined }, bgcolor: a.backgroundColor != null ? a.backgroundColor : undefined }); return; }
      if (kind === 'point') { layout.shapes.push({ type: 'circle', xref: xid, yref: yid, x0: a.xValue, x1: a.xValue, y0: a.yValue, y1: a.yValue, _radius: toNum(a.radius) > 0 ? +a.radius : 6, fillcolor: a.backgroundColor != null ? a.backgroundColor : a.borderColor, line, layer }); return; }
      let x, y;
      if (kind === 'line' && a.scaleID != null) {
        const letter = letterOf(a.scaleID), id = plotly(a.scaleID, letter), end = a.endValue != null ? a.endValue : a.value;
        x = letter === 'x' ? { ref: id, a: a.value, b: end } : { ref: xid + ' domain', a: 0, b: 1 };
        y = letter === 'y' ? { ref: id, a: a.value, b: end } : { ref: yid + ' domain', a: 0, b: 1 };
      } else { x = span(a.xMin, a.xMax, xid); y = span(a.yMin, a.yMax, yid); }
      layout.shapes.push({ type: kind === 'line' ? 'line' : kind === 'box' ? 'rect' : 'circle', xref: x.ref, yref: y.ref, x0: x.a, x1: x.b, y0: y.a, y1: y.b, line, fillcolor: kind === 'line' ? undefined : a.backgroundColor, layer, label: lab });
    });
    const out = plot(env, traces, layout, extra);
    // Each pair of scales' axes, by the scales' own names too (ax.xy1 for yAxisID: 'y1').
    for (const xid of ids.x) for (const yid of ids.y) { const k = plotly(xid, 'x') + plotly(yid, 'y'); if (out[k] && !(xid + yid in out)) out[xid + yid] = out[k]; }
    return out;
  }

  // ---------- what the charts read ----------
  // Every attribute a trace type, the layout and a Chart.js config read, as nested names; `name[]` is a list of objects.
  // Anything else a page passes is reported as ignored (checkAttrs). docs/learn-explainer-format.md, Charts, lists the same.
  const COMMON = 'type name visible showlegend opacity hoverinfo hovertemplate hovertext customdata';
  const COLORBAR = 'colorbar{title{text} tickformat tickvals ticktext tickprefix ticksuffix thickness}';
  const SCALED = `colorscale reversescale cmin cmax cmid showscale ${COLORBAR}`;
  const ERRORS = k => `${k}{type array arrayminus value valueminus symmetric visible color thickness width}`;
  const TEXT = 'text textposition texttemplate textfont{size color}';
  const XY = 'x y x0 dx y0 dy xaxis yaxis';
  const DOMAIN_KEYS = 'domain{row column x y}';
  const GRID_Z = `z x y x0 dx y0 dy xaxis yaxis transpose colorscale reversescale zmin zmax zmid showscale ${COLORBAR}`;
  const HIERARCHY = `labels parents values ids branchvalues text textinfo texttemplate maxdepth marker{colors colorscale reversescale cmin cmax line{color width}} ${DOMAIN_KEYS}`;
  const READS = {
    scatter: `${COMMON} ${XY} mode ${TEXT} line{color width dash shape smoothing} marker{color size symbol opacity sizeref sizemode sizemin ${SCALED} line{color width}} fill fillcolor connectgaps stackgroup groupnorm ${ERRORS('error_x')} ${ERRORS('error_y')}`,
    bar: `${COMMON} ${XY} orientation base width offset offsetgroup ${TEXT} marker{color opacity ${SCALED} line{color width}} ${ERRORS('error_x')} ${ERRORS('error_y')}`,
    histogram: `${COMMON} x y xaxis yaxis orientation nbinsx nbinsy xbins{start end size} ybins{start end size} histnorm histfunc cumulative{enabled direction} offsetgroup ${TEXT} marker{color opacity line{color width}}`,
    histogram2d: `${COMMON} x y xaxis yaxis nbinsx nbinsy xbins{start end size} ybins{start end size} histnorm colorscale reversescale zmin zmax zmid showscale ${COLORBAR} xgap ygap zsmooth`,
    heatmap: `${COMMON} ${GRID_Z} text texttemplate textfont{size color} xgap ygap zsmooth`,
    contour: `${COMMON} ${GRID_Z} ncontours contours{start end size coloring showlabels showlines labelformat labelfont{size}} line{color width dash}`,
    box: `${COMMON} x y x0 y0 xaxis yaxis orientation boxpoints boxmean jitter pointpos whiskerwidth width quartilemethod q1 median q3 lowerfence upperfence mean sd marker{color size opacity} line{color width} fillcolor`,
    violin: `${COMMON} x y x0 y0 xaxis yaxis orientation side points jitter pointpos bandwidth spanmode span scalemode width box{visible width} meanline{visible} marker{color size opacity} line{color width} fillcolor`,
    candlestick: `${COMMON} x x0 dx open high low close xaxis yaxis increasing{line{color}} decreasing{line{color}}`,
    ohlc: `${COMMON} x x0 dx open high low close xaxis yaxis increasing{line{color}} decreasing{line{color}}`,
    waterfall: `${COMMON} ${XY} orientation measure base width offset offsetgroup ${TEXT} connector{visible line{color width dash}} increasing{marker{color}} decreasing{marker{color}} totals{marker{color}}`,
    funnel: `${COMMON} x y xaxis yaxis orientation textinfo ${TEXT} marker{color opacity colorscale reversescale cmin cmax cmid} connector{visible fillcolor}`,
    scatterpolar: `${COMMON} r theta r0 dr theta0 dtheta thetaunit subplot mode text texttemplate line{color width dash shape smoothing} marker{color size symbol opacity sizeref sizemode sizemin colorscale reversescale cmin cmax cmid} fill fillcolor connectgaps`,
    barpolar: `${COMMON} r theta r0 dr theta0 dtheta thetaunit subplot width base text marker{color opacity colorscale reversescale cmin cmax cmid line{color width}}`,
    pie: `${COMMON} labels values hole text textinfo textposition texttemplate pull sort direction rotation title{text} marker{colors line{color width}} ${DOMAIN_KEYS}`,
    sankey: `${COMMON} orientation valueformat valuesuffix node{label color pad thickness line{color width}} link{source target value color label} ${DOMAIN_KEYS}`,
    treemap: `${COMMON} ${HIERARCHY} tiling{packing pad}`,
    sunburst: `${COMMON} ${HIERARCHY} rotation sort`,
    indicator: `${COMMON} mode value title{text} number{prefix suffix valueformat} delta{reference relative valueformat prefix suffix increasing{color} decreasing{color}} gauge{shape axis{range tickvals visible} bar{color thickness} steps[]{range color} threshold{value line{color width}}} ${DOMAIN_KEYS}`,
    table: `${COMMON} header{values align height} cells{values align height format prefix suffix} columnwidth ${DOMAIN_KEYS}`,
  };
  const AXIS = 'type title{text} range autorange rangemode tickformat tickprefix ticksuffix tickvals ticktext tickmode tickangle dtick tick0 nticks ticks showticklabels showgrid showline zeroline visible side overlaying anchor domain categoryorder categoryarray scaleanchor scaleratio automargin rangeslider{visible}';
  READS.layout = `title{text x xanchor subtitle{text}} showlegend legend{orientation x y xanchor yanchor} margin{l r t b} hovermode barmode barnorm bargap bargroupgap boxmode boxgap boxgroupgap violinmode violingap violingroupgap waterfallmode funnelgap grid{rows columns pattern roworder subplots xaxes yaxes} xaxis{${AXIS}} yaxis{${AXIS}} polar{${DOMAIN_KEYS} hole bargap barmode gridshape radialaxis{range dtick tick0 tickvals tickformat tickprefix ticksuffix showticklabels showgrid visible angle} angularaxis{type direction rotation period categoryarray thetaunit tickvals ticktext dtick showticklabels showgrid showline visible}} annotations[]{x y text xref yref showarrow ax ay xanchor yanchor xshift yshift align font{size color} arrowcolor arrowwidth standoff bgcolor bordercolor visible} shapes[]{type x0 y0 x1 y1 xref yref line{color width dash} fillcolor opacity layer visible label{text textposition font{size color}}}`;
  READS.chartjs = 'type data{labels datasets[]{label data type hidden borderColor backgroundColor borderWidth borderDash pointRadius pointStyle pointBackgroundColor pointBorderColor pointBorderWidth fill{target} tension stepped showLine spanGaps xAxisID yAxisID stack barPercentage categoryPercentage cutout}} options{indexAxis cutout rotation scales{*{type axis position display title{display text} min max suggestedMin suggestedMax beginAtZero reverse stacked labels grid{display drawOnChartArea circular} ticks{stepSize maxTicksLimit callback display} time{unit} angleLines{display} pointLabels{display}}} plugins{title{display text align} subtitle{display text} legend{display position align} tooltip{enabled mode} annotation{annotations}} interaction{mode} elements{line{tension borderWidth} point{radius pointStyle}} datasets{bar{barPercentage categoryPercentage}}}';
  READS.annotation = 'type display scaleID value endValue xMin xMax yMin yMax xValue yValue xScaleID yScaleID borderColor borderWidth borderDash backgroundColor radius content color font{size} drawTime label{content display position color}';
  // Names that are the theme's to decide, or the figure's: said so, instead of a nearest name.
  const THEMES = 'the theme sets fonts, colours and backgrounds';
  const SIZES = 'the figure\'s width and height set the size';
  const NOT_READ = {
    font: THEMES, tickfont: THEMES, titlefont: THEMES, paper_bgcolor: THEMES, plot_bgcolor: THEMES, bgcolor: THEMES, gridcolor: THEMES, gridwidth: THEMES, linecolor: THEMES, linewidth: THEMES, zerolinecolor: THEMES, zerolinewidth: THEMES,
    tickcolor: THEMES, ticklen: THEMES, tickwidth: THEMES, template: THEMES, colorway: THEMES, hoverlabel: THEMES, insidetextfont: THEMES, outsidetextfont: THEMES, bordercolor: THEMES, borderwidth: THEMES, family: THEMES,
    width: SIZES, height: SIZES, autosize: SIZES, responsive: SIZES, maintainAspectRatio: SIZES, aspectRatio: SIZES, devicePixelRatio: SIZES,
    animation: 'charts don\'t animate by themselves: draw from a slider, a stepper or f.play', animations: 'charts don\'t animate by themselves: draw from a slider, a stepper or f.play', transition: 'charts don\'t animate by themselves: draw from a slider, a stepper or f.play',
    hoverBackgroundColor: THEMES, hoverBorderColor: THEMES, hoverOffset: THEMES, pointHoverRadius: THEMES, pointHoverBackgroundColor: THEMES, borderRadius: THEMES, borderSkipped: THEMES,
  };
  function trieOf(spec) {
    const root = new Map(), stack = [root];
    let last = null;
    for (const token of spec.match(/[{}]|[^\s{}]+/g) || []) {
      if (token === '{') { last.kids = last.kids || new Map(); stack.push(last.kids); }
      else if (token === '}') stack.pop();
      else {
        const many = token.endsWith('[]'), name = many ? token.slice(0, -2) : token, level = stack[stack.length - 1];
        last = level.get(name) || { kids: null, many: false };
        last.many = last.many || many;
        level.set(name, last);
      }
    }
    return root;
  }
  const TRIES = {};
  for (const k of Object.keys(READS)) TRIES[k] = trieOf(READS[k]);
  const pathsOf = (trie, prefix) => [...trie].flatMap(([name, node]) => { const p = prefix + name + (node.many ? '[]' : ''); return node.kids ? [p, ...pathsOf(node.kids, p + '.')] : [p]; });
  // An attribute the charts don't read is said, once per frame, with the names nearest it that they do read.
  function checkAttrs(kit, object, trie, prefix) {
    if (!trie || !isObj(object)) return;
    for (const key of Object.keys(object)) {
      if (key[0] === '_') continue;
      const value = object[key];
      const name = prefix === 'layout.' ? (/^[xy]axis\d*$/.test(key) ? key.slice(0, 5) : /^polar\d*$/.test(key) ? 'polar' : key) : key;
      const node = trie.get(name) || trie.get('*');
      if (!node) {
        if (value === undefined) continue;
        const names = [...trie.keys()].filter(k => k !== '*');
        if (NOT_READ[key]) kit.problem(`${prefix}${key} is ignored (${NOT_READ[key]})`);
        else {
          const near = Core.nearest(key, names, 3), shown = near.length ? near : names.slice(0, 6);
          kit.problem(`${prefix}${key} is ignored (charts read: ${shown.map(n => prefix + n).join(', ')}${near.length || names.length <= 6 ? '' : ', …'})`);
        }
        continue;
      }
      if (!node.kids || value == null) continue;
      if (node.many) { if (isList(value)) Array.from(value).forEach((item, i) => checkAttrs(kit, item, node.kids, `${prefix}${key}[${i}].`)); }
      else if (isObj(value)) checkAttrs(kit, value, node.kids, `${prefix}${key}.`);
    }
  }

  Core.extend((f, kit) => {
    // Per figure: where the pointer is over each chart (by its hover zone's id), and the colours the figure's scales gave.
    const state = { hover: new Map(), issued: new Set() };
    const scale = f.scale;
    // A colour a scale gave is a colour a chart takes as written (any other #hex lands on its nearest hue).
    f.scale = function () {
      const fn = scale.apply(f, arguments);
      if (typeof fn !== 'function') return fn;
      const wrapped = v => { const c = fn(v); if (typeof c === 'string' && c[0] === '#') state.issued.add(c); return c; };
      return Object.assign(wrapped, fn);
    };
    // (kit.by: a chart's boxes are marked as its own.)
    f.plot = (data, layout) => kit.by('plot', () => plot(makeEnv(f, kit, state), data, layout, null));
    f.chart = config => kit.by('chart', () => chart(makeEnv(f, kit, state), config));
  }, { topic: 'charts' });

  const reads = {};
  for (const k of Object.keys(TRIES)) reads[k] = pathsOf(TRIES[k], '');
  // For tests and the reference: what is read, the types drawn, and the number and date formats.
  global.ExplainerCharts = { reads, traces: TRACE_TYPES.slice(), charts: CHART_TYPES.slice(), symbols: SYMBOLS.slice(), d3format, timeFormat, parseDate, niceTicks, quantile, boxStats, contourLevel, binsFor };
})(typeof globalThis !== 'undefined' ? globalThis : this);

// ===== kits.js =====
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

// ===== scene3d.js =====
/* Notolibra explainer: 3D scenes (format version 4).
 *
 * f.three takes Three.js's scene graph (`THREE.Mesh`, `THREE.BoxGeometry`,
 * `THREE.PerspectiveCamera`, …) and f.plot takes Plotly.js's 3D traces
 * (`scatter3d`, `surface`, `mesh3d`, `cone`); both end as one `scene3d` shape
 * in the frame (docs/learn-visuals.md → 3D → The frame), which the hosts
 * rasterize. Plain JavaScript with nothing of a browser: no DOM, no timers,
 * no clock.
 *
 * The classes here are written from Three.js's documented behaviour (the same
 * constructor arguments, defaults and conventions: right-handed, y up, a
 * camera looks down −z, matrices column-major), not from its source. What the
 * format's 3D doesn't have (textures, shadows, shaders, loaders) throws an
 * error that names what it does have.
 *
 * It registers with ExplainerCore.extend and adds f.three, f.render, f.orbit,
 * f.fit, f.project, f.unproject, f.label3d and f.faceText; it wraps f.plot to take the 3D traces
 * (ExplainerCore.plot3d).
 */
(function (global) {
  'use strict';

  const DEG = Math.PI / 180;
  const FrontSide = 0, BackSide = 1, DoubleSide = 2;
  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  const isNum = v => typeof v === 'number' && isFinite(v);

  // ================= vectors, matrices, rotations =================

  class Vector2 {
    constructor(x = 0, y = 0) { this.x = x; this.y = y; }
    get width() { return this.x; } set width(v) { this.x = v; }
    get height() { return this.y; } set height(v) { this.y = v; }
    set(x, y) { this.x = x; this.y = y; return this; }
    setScalar(s) { this.x = s; this.y = s; return this; }
    clone() { return new Vector2(this.x, this.y); }
    copy(v) { this.x = v.x; this.y = v.y; return this; }
    add(v) { this.x += v.x; this.y += v.y; return this; }
    addVectors(a, b) { this.x = a.x + b.x; this.y = a.y + b.y; return this; }
    addScaledVector(v, s) { this.x += v.x * s; this.y += v.y * s; return this; }
    sub(v) { this.x -= v.x; this.y -= v.y; return this; }
    subVectors(a, b) { this.x = a.x - b.x; this.y = a.y - b.y; return this; }
    multiply(v) { this.x *= v.x; this.y *= v.y; return this; }
    multiplyScalar(s) { this.x *= s; this.y *= s; return this; }
    divideScalar(s) { return this.multiplyScalar(1 / s); }
    negate() { this.x = -this.x; this.y = -this.y; return this; }
    dot(v) { return this.x * v.x + this.y * v.y; }
    cross(v) { return this.x * v.y - this.y * v.x; }
    lengthSq() { return this.x * this.x + this.y * this.y; }
    length() { return Math.sqrt(this.lengthSq()); }
    normalize() { return this.divideScalar(this.length() || 1); }
    setLength(l) { return this.normalize().multiplyScalar(l); }
    angle() { return Math.atan2(-this.y, -this.x) + Math.PI; }
    distanceTo(v) { return Math.sqrt(this.distanceToSquared(v)); }
    distanceToSquared(v) { const dx = this.x - v.x, dy = this.y - v.y; return dx * dx + dy * dy; }
    lerp(v, t) { this.x += (v.x - this.x) * t; this.y += (v.y - this.y) * t; return this; }
    lerpVectors(a, b, t) { this.x = a.x + (b.x - a.x) * t; this.y = a.y + (b.y - a.y) * t; return this; }
    rotateAround(center, angle) {
      const c = Math.cos(angle), s = Math.sin(angle), x = this.x - center.x, y = this.y - center.y;
      this.x = x * c - y * s + center.x; this.y = x * s + y * c + center.y;
      return this;
    }
    equals(v) { return v.x === this.x && v.y === this.y; }
    fromArray(a, o = 0) { this.x = a[o]; this.y = a[o + 1]; return this; }
    toArray(a = [], o = 0) { a[o] = this.x; a[o + 1] = this.y; return a; }
    *[Symbol.iterator]() { yield this.x; yield this.y; }
  }
  Vector2.prototype.isVector2 = true;

  class Vector3 {
    constructor(x = 0, y = 0, z = 0) { this.x = x; this.y = y; this.z = z; }
    set(x, y, z) { if (z === undefined) z = this.z; this.x = x; this.y = y; this.z = z; return this; }
    setScalar(s) { this.x = s; this.y = s; this.z = s; return this; }
    setX(x) { this.x = x; return this; }
    setY(y) { this.y = y; return this; }
    setZ(z) { this.z = z; return this; }
    setComponent(i, v) { this['xyz'[i]] = v; return this; }
    getComponent(i) { return this['xyz'[i]]; }
    clone() { return new Vector3(this.x, this.y, this.z); }
    copy(v) { this.x = v.x; this.y = v.y; this.z = v.z; return this; }
    add(v) { this.x += v.x; this.y += v.y; this.z += v.z; return this; }
    addScalar(s) { this.x += s; this.y += s; this.z += s; return this; }
    addVectors(a, b) { this.x = a.x + b.x; this.y = a.y + b.y; this.z = a.z + b.z; return this; }
    addScaledVector(v, s) { this.x += v.x * s; this.y += v.y * s; this.z += v.z * s; return this; }
    sub(v) { this.x -= v.x; this.y -= v.y; this.z -= v.z; return this; }
    subScalar(s) { this.x -= s; this.y -= s; this.z -= s; return this; }
    subVectors(a, b) { this.x = a.x - b.x; this.y = a.y - b.y; this.z = a.z - b.z; return this; }
    multiply(v) { this.x *= v.x; this.y *= v.y; this.z *= v.z; return this; }
    multiplyScalar(s) { this.x *= s; this.y *= s; this.z *= s; return this; }
    multiplyVectors(a, b) { this.x = a.x * b.x; this.y = a.y * b.y; this.z = a.z * b.z; return this; }
    divide(v) { this.x /= v.x; this.y /= v.y; this.z /= v.z; return this; }
    divideScalar(s) { return this.multiplyScalar(1 / s); }
    negate() { this.x = -this.x; this.y = -this.y; this.z = -this.z; return this; }
    min(v) { this.x = Math.min(this.x, v.x); this.y = Math.min(this.y, v.y); this.z = Math.min(this.z, v.z); return this; }
    max(v) { this.x = Math.max(this.x, v.x); this.y = Math.max(this.y, v.y); this.z = Math.max(this.z, v.z); return this; }
    clamp(lo, hi) { this.x = clamp(this.x, lo.x, hi.x); this.y = clamp(this.y, lo.y, hi.y); this.z = clamp(this.z, lo.z, hi.z); return this; }
    clampLength(lo, hi) { const l = this.length(); return this.divideScalar(l || 1).multiplyScalar(clamp(l, lo, hi)); }
    floor() { this.x = Math.floor(this.x); this.y = Math.floor(this.y); this.z = Math.floor(this.z); return this; }
    round() { this.x = Math.round(this.x); this.y = Math.round(this.y); this.z = Math.round(this.z); return this; }
    dot(v) { return this.x * v.x + this.y * v.y + this.z * v.z; }
    cross(v) { return this.crossVectors(this, v); }
    crossVectors(a, b) {
      const ax = a.x, ay = a.y, az = a.z, bx = b.x, by = b.y, bz = b.z;
      this.x = ay * bz - az * by; this.y = az * bx - ax * bz; this.z = ax * by - ay * bx;
      return this;
    }
    lengthSq() { return this.x * this.x + this.y * this.y + this.z * this.z; }
    length() { return Math.sqrt(this.lengthSq()); }
    manhattanLength() { return Math.abs(this.x) + Math.abs(this.y) + Math.abs(this.z); }
    normalize() { return this.divideScalar(this.length() || 1); }
    setLength(l) { return this.normalize().multiplyScalar(l); }
    lerp(v, t) { this.x += (v.x - this.x) * t; this.y += (v.y - this.y) * t; this.z += (v.z - this.z) * t; return this; }
    lerpVectors(a, b, t) { this.x = a.x + (b.x - a.x) * t; this.y = a.y + (b.y - a.y) * t; this.z = a.z + (b.z - a.z) * t; return this; }
    distanceTo(v) { return Math.sqrt(this.distanceToSquared(v)); }
    distanceToSquared(v) { const dx = this.x - v.x, dy = this.y - v.y, dz = this.z - v.z; return dx * dx + dy * dy + dz * dz; }
    angleTo(v) {
      const d = Math.sqrt(this.lengthSq() * v.lengthSq());
      return d === 0 ? Math.PI / 2 : Math.acos(clamp(this.dot(v) / d, -1, 1));
    }
    // A point by a matrix, with the perspective divide (as Three.js's).
    applyMatrix4(m) {
      const x = this.x, y = this.y, z = this.z, e = m.elements;
      const w = 1 / (e[3] * x + e[7] * y + e[11] * z + e[15]);
      this.x = (e[0] * x + e[4] * y + e[8] * z + e[12]) * w;
      this.y = (e[1] * x + e[5] * y + e[9] * z + e[13]) * w;
      this.z = (e[2] * x + e[6] * y + e[10] * z + e[14]) * w;
      return this;
    }
    // A direction by a matrix's rotation and scale, then normalized.
    transformDirection(m) {
      const x = this.x, y = this.y, z = this.z, e = m.elements;
      this.x = e[0] * x + e[4] * y + e[8] * z; this.y = e[1] * x + e[5] * y + e[9] * z; this.z = e[2] * x + e[6] * y + e[10] * z;
      return this.normalize();
    }
    applyQuaternion(q) {
      const vx = this.x, vy = this.y, vz = this.z, qx = q.x, qy = q.y, qz = q.z, qw = q.w;
      const tx = 2 * (qy * vz - qz * vy), ty = 2 * (qz * vx - qx * vz), tz = 2 * (qx * vy - qy * vx);
      this.x = vx + qw * tx + qy * tz - qz * ty; this.y = vy + qw * ty + qz * tx - qx * tz; this.z = vz + qw * tz + qx * ty - qy * tx;
      return this;
    }
    applyEuler(e) { return this.applyQuaternion(new Quaternion().setFromEuler(e)); }
    applyAxisAngle(axis, angle) { return this.applyQuaternion(new Quaternion().setFromAxisAngle(axis, angle)); }
    project(camera) { return this.applyMatrix4(camera.matrixWorldInverse).applyMatrix4(camera.projectionMatrix); }
    unproject(camera) { return this.applyMatrix4(camera.projectionMatrixInverse).applyMatrix4(camera.matrixWorld); }
    projectOnVector(v) { const d = v.lengthSq(); if (d === 0) return this.set(0, 0, 0); const k = this.dot(v) / d; return this.copy(v).multiplyScalar(k); }
    projectOnPlane(normal) { const p = this.clone().projectOnVector(normal); return this.sub(p); }
    reflect(normal) { return this.sub(normal.clone().multiplyScalar(2 * this.dot(normal))); }
    setFromMatrixPosition(m) { const e = m.elements; this.x = e[12]; this.y = e[13]; this.z = e[14]; return this; }
    setFromMatrixColumn(m, i) { return this.fromArray(m.elements, i * 4); }
    setFromMatrixScale(m) {
      const e = m.elements;
      return this.set(Math.hypot(e[0], e[1], e[2]), Math.hypot(e[4], e[5], e[6]), Math.hypot(e[8], e[9], e[10]));
    }
    // Three.js's spherical coordinates: phi from +y, theta around y from +z.
    setFromSphericalCoords(radius, phi, theta) {
      const s = Math.sin(phi) * radius;
      this.x = s * Math.sin(theta); this.y = Math.cos(phi) * radius; this.z = s * Math.cos(theta);
      return this;
    }
    setFromCylindricalCoords(radius, theta, y) { this.x = radius * Math.sin(theta); this.y = y; this.z = radius * Math.cos(theta); return this; }
    equals(v) { return v.x === this.x && v.y === this.y && v.z === this.z; }
    fromArray(a, o = 0) { this.x = a[o]; this.y = a[o + 1]; this.z = a[o + 2]; return this; }
    toArray(a = [], o = 0) { a[o] = this.x; a[o + 1] = this.y; a[o + 2] = this.z; return a; }
    fromBufferAttribute(attribute, i) { this.x = attribute.getX(i); this.y = attribute.getY(i); this.z = attribute.getZ(i); return this; }
    *[Symbol.iterator]() { yield this.x; yield this.y; yield this.z; }
  }
  Vector3.prototype.isVector3 = true;

  // A point as the API takes one: a Vector3, [x, y, z] or { x, y, z }.
  function vec3(v, what) {
    if (v && v.isVector3) return v;
    if (Array.isArray(v) && v.length >= 3) return new Vector3(+v[0], +v[1], +v[2]);
    if (v && typeof v === 'object' && 'x' in v && 'y' in v) return new Vector3(+v.x, +v.y, +(v.z || 0));
    throw new Error(`${what || 'A point'} is a THREE.Vector3 or [x, y, z]`);
  }

  class Matrix4 {
    constructor() {
      this.elements = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
      if (arguments.length === 16) this.set(...arguments);
    }
    // Row by row, as it is written on paper (Three.js's `set`); `elements` is column by column.
    set(n11, n12, n13, n14, n21, n22, n23, n24, n31, n32, n33, n34, n41, n42, n43, n44) {
      const e = this.elements;
      e[0] = n11; e[4] = n12; e[8] = n13; e[12] = n14;
      e[1] = n21; e[5] = n22; e[9] = n23; e[13] = n24;
      e[2] = n31; e[6] = n32; e[10] = n33; e[14] = n34;
      e[3] = n41; e[7] = n42; e[11] = n43; e[15] = n44;
      return this;
    }
    identity() { return this.set(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1); }
    clone() { return new Matrix4().fromArray(this.elements); }
    copy(m) { for (let i = 0; i < 16; i++) this.elements[i] = m.elements[i]; return this; }
    fromArray(a, o = 0) { for (let i = 0; i < 16; i++) this.elements[i] = a[o + i]; return this; }
    toArray(a = [], o = 0) { for (let i = 0; i < 16; i++) a[o + i] = this.elements[i]; return a; }
    equals(m) { return this.elements.every((v, i) => v === m.elements[i]); }
    multiply(m) { return this.multiplyMatrices(this, m); }
    premultiply(m) { return this.multiplyMatrices(m, this); }
    multiplyMatrices(a, b) {
      const x = a.elements, y = b.elements, o = new Array(16);
      for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) o[c * 4 + r] = x[r] * y[c * 4] + x[4 + r] * y[c * 4 + 1] + x[8 + r] * y[c * 4 + 2] + x[12 + r] * y[c * 4 + 3];
      for (let i = 0; i < 16; i++) this.elements[i] = o[i];
      return this;
    }
    multiplyScalar(s) { for (let i = 0; i < 16; i++) this.elements[i] *= s; return this; }
    determinant() {
      const e = this.elements;
      const a = e[0], b = e[4], c = e[8], d = e[12], f = e[1], g = e[5], h = e[9], i = e[13], j = e[2], k = e[6], l = e[10], m = e[14], n = e[3], o = e[7], p = e[11], q = e[15];
      return a * (g * (l * q - m * p) - h * (k * q - m * o) + i * (k * p - l * o))
        - b * (f * (l * q - m * p) - h * (j * q - m * n) + i * (j * p - l * n))
        + c * (f * (k * q - m * o) - g * (j * q - m * n) + i * (j * o - k * n))
        - d * (f * (k * p - l * o) - g * (j * p - l * n) + h * (j * o - k * n));
    }
    transpose() {
      const e = this.elements;
      for (const [i, j] of [[1, 4], [2, 8], [3, 12], [6, 9], [7, 13], [11, 14]]) { const t = e[i]; e[i] = e[j]; e[j] = t; }
      return this;
    }
    // The inverse by cofactors; a matrix with no inverse becomes all zeros (as Three.js's).
    invert() {
      const m = this.elements, inv = new Array(16);
      inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15] + m[9] * m[7] * m[14] + m[13] * m[6] * m[11] - m[13] * m[7] * m[10];
      inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15] - m[8] * m[7] * m[14] - m[12] * m[6] * m[11] + m[12] * m[7] * m[10];
      inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15] + m[8] * m[7] * m[13] + m[12] * m[5] * m[11] - m[12] * m[7] * m[9];
      inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14] - m[8] * m[6] * m[13] - m[12] * m[5] * m[10] + m[12] * m[6] * m[9];
      inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15] - m[9] * m[3] * m[14] - m[13] * m[2] * m[11] + m[13] * m[3] * m[10];
      inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15] + m[8] * m[3] * m[14] + m[12] * m[2] * m[11] - m[12] * m[3] * m[10];
      inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15] - m[8] * m[3] * m[13] - m[12] * m[1] * m[11] + m[12] * m[3] * m[9];
      inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14] + m[8] * m[2] * m[13] + m[12] * m[1] * m[10] - m[12] * m[2] * m[9];
      inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15] + m[5] * m[3] * m[14] + m[13] * m[2] * m[7] - m[13] * m[3] * m[6];
      inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15] - m[4] * m[3] * m[14] - m[12] * m[2] * m[7] + m[12] * m[3] * m[6];
      inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15] + m[4] * m[3] * m[13] + m[12] * m[1] * m[7] - m[12] * m[3] * m[5];
      inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14] - m[4] * m[2] * m[13] - m[12] * m[1] * m[6] + m[12] * m[2] * m[5];
      inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11] - m[5] * m[3] * m[10] - m[9] * m[2] * m[7] + m[9] * m[3] * m[6];
      inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11] + m[4] * m[3] * m[10] + m[8] * m[2] * m[7] - m[8] * m[3] * m[6];
      inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11] - m[4] * m[3] * m[9] - m[8] * m[1] * m[7] + m[8] * m[3] * m[5];
      inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10] + m[4] * m[2] * m[9] + m[8] * m[1] * m[6] - m[8] * m[2] * m[5];
      const det = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12];
      if (det === 0 || !isFinite(det)) { for (let i = 0; i < 16; i++) m[i] = 0; return this; }
      for (let i = 0; i < 16; i++) m[i] = inv[i] / det;
      return this;
    }
    makeTranslation(x, y, z) { if (x && x.isVector3) { z = x.z; y = x.y; x = x.x; } return this.set(1, 0, 0, x, 0, 1, 0, y, 0, 0, 1, z, 0, 0, 0, 1); }
    makeScale(x, y, z) { return this.set(x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1); }
    makeRotationX(t) { const c = Math.cos(t), s = Math.sin(t); return this.set(1, 0, 0, 0, 0, c, -s, 0, 0, s, c, 0, 0, 0, 0, 1); }
    makeRotationY(t) { const c = Math.cos(t), s = Math.sin(t); return this.set(c, 0, s, 0, 0, 1, 0, 0, -s, 0, c, 0, 0, 0, 0, 1); }
    makeRotationZ(t) { const c = Math.cos(t), s = Math.sin(t); return this.set(c, -s, 0, 0, s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1); }
    makeRotationAxis(axis, angle) {
      const c = Math.cos(angle), s = Math.sin(angle), t = 1 - c, x = axis.x, y = axis.y, z = axis.z;
      return this.set(t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0, t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0, t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0, 0, 0, 0, 1);
    }
    makeRotationFromQuaternion(q) { return this.compose(new Vector3(), q, new Vector3(1, 1, 1)); }
    makeRotationFromEuler(euler) { return this.makeRotationFromQuaternion(new Quaternion().setFromEuler(euler)); }
    // Position, rotation and scale as one matrix.
    compose(position, q, scale) {
      const x = q.x, y = q.y, z = q.z, w = q.w, sx = scale.x, sy = scale.y, sz = scale.z;
      const xx = x * (x + x), xy = x * (y + y), xz = x * (z + z), yy = y * (y + y), yz = y * (z + z), zz = z * (z + z), wx = w * (x + x), wy = w * (y + y), wz = w * (z + z);
      return this.set(
        (1 - (yy + zz)) * sx, (xy - wz) * sy, (xz + wy) * sz, position.x,
        (xy + wz) * sx, (1 - (xx + zz)) * sy, (yz - wx) * sz, position.y,
        (xz - wy) * sx, (yz + wx) * sy, (1 - (xx + yy)) * sz, position.z,
        0, 0, 0, 1);
    }
    decompose(position, quaternion, scale) {
      const e = this.elements;
      let sx = Math.hypot(e[0], e[1], e[2]);
      const sy = Math.hypot(e[4], e[5], e[6]), sz = Math.hypot(e[8], e[9], e[10]);
      if (this.determinant() < 0) sx = -sx;
      position.x = e[12]; position.y = e[13]; position.z = e[14];
      const r = new Matrix4().copy(this), m = r.elements;
      for (let i = 0; i < 3; i++) { m[i] /= sx || 1; m[4 + i] /= sy || 1; m[8 + i] /= sz || 1; }
      quaternion.setFromRotationMatrix(r);
      scale.x = sx; scale.y = sy; scale.z = sz;
      return this;
    }
    // The rotation that turns −z from `eye` towards `target` (a camera's); the position is left alone.
    lookAt(eye, target, up) {
      const z = new Vector3().subVectors(eye, target);
      if (z.lengthSq() === 0) z.z = 1;
      z.normalize();
      const x = new Vector3().crossVectors(up, z);
      if (x.lengthSq() === 0) {
        // Looking straight along `up`: nudge it.
        if (Math.abs(up.z) === 1) z.x += 0.0001; else z.z += 0.0001;
        z.normalize();
        x.crossVectors(up, z);
      }
      x.normalize();
      const y = new Vector3().crossVectors(z, x), e = this.elements;
      e[0] = x.x; e[4] = y.x; e[8] = z.x;
      e[1] = x.y; e[5] = y.y; e[9] = z.y;
      e[2] = x.z; e[6] = y.z; e[10] = z.z;
      return this;
    }
    extractRotation(m) {
      const e = this.elements, s = m.elements;
      const sx = 1 / (Math.hypot(s[0], s[1], s[2]) || 1), sy = 1 / (Math.hypot(s[4], s[5], s[6]) || 1), sz = 1 / (Math.hypot(s[8], s[9], s[10]) || 1);
      e[0] = s[0] * sx; e[1] = s[1] * sx; e[2] = s[2] * sx; e[3] = 0;
      e[4] = s[4] * sy; e[5] = s[5] * sy; e[6] = s[6] * sy; e[7] = 0;
      e[8] = s[8] * sz; e[9] = s[9] * sz; e[10] = s[10] * sz; e[11] = 0;
      e[12] = 0; e[13] = 0; e[14] = 0; e[15] = 1;
      return this;
    }
    setPosition(x, y, z) { if (x && x.isVector3) { z = x.z; y = x.y; x = x.x; } const e = this.elements; e[12] = x; e[13] = y; e[14] = z; return this; }
    scale(v) { const e = this.elements; for (let i = 0; i < 4; i++) { e[i] *= v.x; e[4 + i] *= v.y; e[8 + i] *= v.z; } return this; }
    getMaxScaleOnAxis() { const e = this.elements; return Math.max(Math.hypot(e[0], e[1], e[2]), Math.hypot(e[4], e[5], e[6]), Math.hypot(e[8], e[9], e[10])); }
    // Three.js's projections: the camera looks down −z; depth runs −1 (near) to 1 (far).
    makePerspective(left, right, top, bottom, near, far) {
      return this.set(2 * near / (right - left), 0, (right + left) / (right - left), 0, 0, 2 * near / (top - bottom), (top + bottom) / (top - bottom), 0, 0, 0, -(far + near) / (far - near), -2 * far * near / (far - near), 0, 0, -1, 0);
    }
    makeOrthographic(left, right, top, bottom, near, far) {
      const w = 1 / (right - left), h = 1 / (top - bottom), p = 1 / (far - near);
      return this.set(2 * w, 0, 0, -(right + left) * w, 0, 2 * h, 0, -(top + bottom) * h, 0, 0, -2 * p, -(far + near) * p, 0, 0, 0, 1);
    }
  }
  Matrix4.prototype.isMatrix4 = true;

  class Quaternion {
    constructor(x = 0, y = 0, z = 0, w = 1) { this._x = x; this._y = y; this._z = z; this._w = w; this._onChange = null; }
    get x() { return this._x; } set x(v) { this._x = v; this._changed(); }
    get y() { return this._y; } set y(v) { this._y = v; this._changed(); }
    get z() { return this._z; } set z(v) { this._z = v; this._changed(); }
    get w() { return this._w; } set w(v) { this._w = v; this._changed(); }
    _changed() { if (this._onChange) this._onChange(); }
    set(x, y, z, w) { this._x = x; this._y = y; this._z = z; this._w = w; this._changed(); return this; }
    identity() { return this.set(0, 0, 0, 1); }
    clone() { return new Quaternion(this._x, this._y, this._z, this._w); }
    copy(q) { return this.set(q.x, q.y, q.z, q.w); }
    setFromEuler(euler, update = true) {
      const c1 = Math.cos(euler._x / 2), c2 = Math.cos(euler._y / 2), c3 = Math.cos(euler._z / 2), s1 = Math.sin(euler._x / 2), s2 = Math.sin(euler._y / 2), s3 = Math.sin(euler._z / 2);
      // The sign of each cross term depends on the order the three turns are applied in.
      const sign = { XYZ: [1, -1, 1, -1], YXZ: [1, -1, -1, 1], ZXY: [-1, 1, 1, -1], ZYX: [-1, 1, -1, 1], YZX: [1, 1, -1, -1], XZY: [-1, -1, 1, 1] }[euler._order] || [1, -1, 1, -1];
      this._x = s1 * c2 * c3 + sign[0] * c1 * s2 * s3;
      this._y = c1 * s2 * c3 + sign[1] * s1 * c2 * s3;
      this._z = c1 * c2 * s3 + sign[2] * s1 * s2 * c3;
      this._w = c1 * c2 * c3 + sign[3] * s1 * s2 * s3;
      if (update) this._changed();
      return this;
    }
    setFromAxisAngle(axis, angle) {
      const s = Math.sin(angle / 2);
      return this.set(axis.x * s, axis.y * s, axis.z * s, Math.cos(angle / 2));
    }
    setFromRotationMatrix(m) {
      const e = m.elements, m11 = e[0], m12 = e[4], m13 = e[8], m21 = e[1], m22 = e[5], m23 = e[9], m31 = e[2], m32 = e[6], m33 = e[10], trace = m11 + m22 + m33;
      if (trace > 0) { const s = 0.5 / Math.sqrt(trace + 1); return this.set((m32 - m23) * s, (m13 - m31) * s, (m21 - m12) * s, 0.25 / s); }
      if (m11 > m22 && m11 > m33) { const s = 2 * Math.sqrt(1 + m11 - m22 - m33); return this.set(0.25 * s, (m12 + m21) / s, (m13 + m31) / s, (m32 - m23) / s); }
      if (m22 > m33) { const s = 2 * Math.sqrt(1 + m22 - m11 - m33); return this.set((m12 + m21) / s, 0.25 * s, (m23 + m32) / s, (m13 - m31) / s); }
      const s = 2 * Math.sqrt(1 + m33 - m11 - m22);
      return this.set((m13 + m31) / s, (m23 + m32) / s, 0.25 * s, (m21 - m12) / s);
    }
    // The shortest turn from one unit vector to another.
    setFromUnitVectors(from, to) {
      let r = from.dot(to) + 1;
      if (r < 1e-8) {
        r = 0;
        if (Math.abs(from.x) > Math.abs(from.z)) this.set(-from.y, from.x, 0, r); else this.set(0, -from.z, from.y, r);
      } else this.set(from.y * to.z - from.z * to.y, from.z * to.x - from.x * to.z, from.x * to.y - from.y * to.x, r);
      return this.normalize();
    }
    multiply(q) { return this.multiplyQuaternions(this, q); }
    premultiply(q) { return this.multiplyQuaternions(q, this); }
    multiplyQuaternions(a, b) {
      const ax = a._x, ay = a._y, az = a._z, aw = a._w, bx = b._x, by = b._y, bz = b._z, bw = b._w;
      return this.set(ax * bw + aw * bx + ay * bz - az * by, ay * bw + aw * by + az * bx - ax * bz, az * bw + aw * bz + ax * by - ay * bx, aw * bw - ax * bx - ay * by - az * bz);
    }
    conjugate() { return this.set(-this._x, -this._y, -this._z, this._w); }
    invert() { return this.conjugate(); }
    dot(q) { return this._x * q._x + this._y * q._y + this._z * q._z + this._w * q._w; }
    lengthSq() { return this.dot(this); }
    length() { return Math.sqrt(this.lengthSq()); }
    normalize() { const l = this.length(); return l === 0 ? this.set(0, 0, 0, 1) : this.set(this._x / l, this._y / l, this._z / l, this._w / l); }
    angleTo(q) { return 2 * Math.acos(Math.abs(clamp(this.dot(q), -1, 1))); }
    slerp(q, t) {
      if (t === 0) return this;
      if (t === 1) return this.copy(q);
      let cos = this.dot(q), bx = q._x, by = q._y, bz = q._z, bw = q._w;
      if (cos < 0) { cos = -cos; bx = -bx; by = -by; bz = -bz; bw = -bw; }
      if (cos >= 1) return this;
      const sinSq = 1 - cos * cos;
      let ka, kb;
      if (sinSq <= Number.EPSILON) { ka = 1 - t; kb = t; }
      else { const sin = Math.sqrt(sinSq), half = Math.atan2(sin, cos); ka = Math.sin((1 - t) * half) / sin; kb = Math.sin(t * half) / sin; }
      this.set(this._x * ka + bx * kb, this._y * ka + by * kb, this._z * ka + bz * kb, this._w * ka + bw * kb);
      return sinSq <= Number.EPSILON ? this.normalize() : this;
    }
    slerpQuaternions(a, b, t) { return this.copy(a).slerp(b, t); }
    equals(q) { return q._x === this._x && q._y === this._y && q._z === this._z && q._w === this._w; }
    fromArray(a, o = 0) { return this.set(a[o], a[o + 1], a[o + 2], a[o + 3]); }
    toArray(a = [], o = 0) { a[o] = this._x; a[o + 1] = this._y; a[o + 2] = this._z; a[o + 3] = this._w; return a; }
    *[Symbol.iterator]() { yield this._x; yield this._y; yield this._z; yield this._w; }
  }
  Quaternion.prototype.isQuaternion = true;

  const EULER_ORDERS = ['XYZ', 'YXZ', 'ZXY', 'ZYX', 'YZX', 'XZY'];
  class Euler {
    constructor(x = 0, y = 0, z = 0, order = 'XYZ') { this._x = x; this._y = y; this._z = z; this._order = order; this._onChange = null; }
    get x() { return this._x; } set x(v) { this._x = v; this._changed(); }
    get y() { return this._y; } set y(v) { this._y = v; this._changed(); }
    get z() { return this._z; } set z(v) { this._z = v; this._changed(); }
    get order() { return this._order; }
    set order(v) {
      if (!EULER_ORDERS.includes(v)) throw new Error(`Euler order "${v}" isn't one of ${EULER_ORDERS.join(', ')}`);
      this._order = v; this._changed();
    }
    _changed() { if (this._onChange) this._onChange(); }
    set(x, y, z, order = this._order) { this._x = x; this._y = y; this._z = z; this._order = order; this._changed(); return this; }
    clone() { return new Euler(this._x, this._y, this._z, this._order); }
    copy(e) { return this.set(e._x, e._y, e._z, e._order); }
    setFromRotationMatrix(m, order = this._order, update = true) {
      const e = m.elements, m11 = e[0], m12 = e[4], m13 = e[8], m21 = e[1], m22 = e[5], m23 = e[9], m31 = e[2], m32 = e[6], m33 = e[10];
      const lim = 0.9999999;
      let x, y, z;
      switch (order) {
        case 'YXZ':
          x = Math.asin(-clamp(m23, -1, 1));
          if (Math.abs(m23) < lim) { y = Math.atan2(m13, m33); z = Math.atan2(m21, m22); } else { y = Math.atan2(-m31, m11); z = 0; }
          break;
        case 'ZXY':
          x = Math.asin(clamp(m32, -1, 1));
          if (Math.abs(m32) < lim) { y = Math.atan2(-m31, m33); z = Math.atan2(-m12, m22); } else { y = 0; z = Math.atan2(m21, m11); }
          break;
        case 'ZYX':
          y = Math.asin(-clamp(m31, -1, 1));
          if (Math.abs(m31) < lim) { x = Math.atan2(m32, m33); z = Math.atan2(m21, m11); } else { x = 0; z = Math.atan2(-m12, m22); }
          break;
        case 'YZX':
          z = Math.asin(clamp(m21, -1, 1));
          if (Math.abs(m21) < lim) { x = Math.atan2(-m23, m22); y = Math.atan2(-m31, m11); } else { x = 0; y = Math.atan2(m13, m33); }
          break;
        case 'XZY':
          z = Math.asin(-clamp(m12, -1, 1));
          if (Math.abs(m12) < lim) { x = Math.atan2(m32, m22); y = Math.atan2(m13, m11); } else { x = Math.atan2(-m23, m33); y = 0; }
          break;
        default:
          y = Math.asin(clamp(m13, -1, 1));
          if (Math.abs(m13) < lim) { x = Math.atan2(-m23, m33); z = Math.atan2(-m12, m11); } else { x = Math.atan2(m32, m22); z = 0; }
      }
      this._x = x; this._y = y; this._z = z; this._order = order;
      if (update) this._changed();
      return this;
    }
    setFromQuaternion(q, order = this._order, update = true) { return this.setFromRotationMatrix(new Matrix4().makeRotationFromQuaternion(q), order, update); }
    setFromVector3(v, order = this._order) { return this.set(v.x, v.y, v.z, order); }
    reorder(order) { return this.setFromQuaternion(new Quaternion().setFromEuler(this), order); }
    equals(e) { return e._x === this._x && e._y === this._y && e._z === this._z && e._order === this._order; }
    fromArray(a) { return this.set(a[0], a[1], a[2], a[3] || this._order); }
    toArray(a = [], o = 0) { a[o] = this._x; a[o + 1] = this._y; a[o + 2] = this._z; a[o + 3] = this._order; return a; }
    *[Symbol.iterator]() { yield this._x; yield this._y; yield this._z; yield this._order; }
  }
  Euler.prototype.isEuler = true;

  class Box3 {
    constructor(min = new Vector3(Infinity, Infinity, Infinity), max = new Vector3(-Infinity, -Infinity, -Infinity)) { this.min = min; this.max = max; }
    set(min, max) { this.min.copy(min); this.max.copy(max); return this; }
    makeEmpty() { this.min.setScalar(Infinity); this.max.setScalar(-Infinity); return this; }
    isEmpty() { return this.max.x < this.min.x || this.max.y < this.min.y || this.max.z < this.min.z; }
    clone() { return new Box3(this.min.clone(), this.max.clone()); }
    copy(b) { return this.set(b.min, b.max); }
    expandByPoint(p) { this.min.min(p); this.max.max(p); return this; }
    expandByScalar(s) { this.min.addScalar(-s); this.max.addScalar(s); return this; }
    setFromPoints(points) { this.makeEmpty(); for (const p of points) this.expandByPoint(vec3(p)); return this; }
    setFromCenterAndSize(center, size) { const h = size.clone().multiplyScalar(0.5); this.min.copy(center).sub(h); this.max.copy(center).add(h); return this; }
    // The box around an object and its children, in the world.
    setFromObject(object) { this.makeEmpty(); return this.expandByObject(object); }
    expandByObject(object) {
      object.updateWorldMatrix(true, true);
      object.traverse(o => {
        const a = o.geometry && o.geometry.attributes && o.geometry.attributes.position;
        if (!a) return;
        const p = new Vector3();
        for (let i = 0; i < a.count; i++) this.expandByPoint(p.fromBufferAttribute(a, i).applyMatrix4(o.matrixWorld));
      });
      return this;
    }
    getCenter(target = new Vector3()) { return this.isEmpty() ? target.set(0, 0, 0) : target.addVectors(this.min, this.max).multiplyScalar(0.5); }
    getSize(target = new Vector3()) { return this.isEmpty() ? target.set(0, 0, 0) : target.subVectors(this.max, this.min); }
    containsPoint(p) { return !(p.x < this.min.x || p.x > this.max.x || p.y < this.min.y || p.y > this.max.y || p.z < this.min.z || p.z > this.max.z); }
    union(b) { this.min.min(b.min); this.max.max(b.max); return this; }
    getBoundingSphere(target = new Sphere()) { this.getCenter(target.center); target.radius = this.isEmpty() ? 0 : this.getSize(new Vector3()).length() / 2; return target; }
  }
  class Sphere {
    constructor(center = new Vector3(), radius = -1) { this.center = center; this.radius = radius; }
  }
  Box3.prototype.isBox3 = true;

  // A plane as Three.js writes one: the points p with normal · p + constant = 0.
  class Plane {
    constructor(normal = new Vector3(1, 0, 0), constant = 0) { this.normal = normal; this.constant = constant; }
    set(normal, constant) { this.normal.copy(normal); this.constant = constant; return this; }
    setFromNormalAndCoplanarPoint(normal, point) { this.normal.copy(normal); this.constant = -point.dot(this.normal); return this; }
    setFromCoplanarPoints(a, b, c) {
      const n = new Vector3().subVectors(c, b).cross(new Vector3().subVectors(a, b)).normalize();
      return this.setFromNormalAndCoplanarPoint(n, a);
    }
    distanceToPoint(p) { return this.normal.dot(p) + this.constant; }
    projectPoint(p, target = new Vector3()) { return target.copy(p).addScaledVector(this.normal, -this.distanceToPoint(p)); }
    clone() { return new Plane(this.normal.clone(), this.constant); }
  }
  Plane.prototype.isPlane = true;

  const MathUtils = {
    DEG2RAD: DEG, RAD2DEG: 1 / DEG,
    degToRad: d => d * DEG,
    radToDeg: r => r / DEG,
    clamp,
    lerp: (a, b, t) => (1 - t) * a + t * b,
    inverseLerp: (a, b, v) => (a !== b ? (v - a) / (b - a) : 0),
    mapLinear: (x, a1, a2, b1, b2) => b1 + (x - a1) * (b2 - b1) / (a2 - a1),
    damp: (a, b, lambda, dt) => a + (b - a) * (1 - Math.exp(-lambda * dt)),
    pingpong: (x, length = 1) => length - Math.abs(((x % (length * 2)) + length * 2) % (length * 2) - length),
    smoothstep: (x, lo, hi) => { if (x <= lo) return 0; if (x >= hi) return 1; x = (x - lo) / (hi - lo); return x * x * (3 - 2 * x); },
    smootherstep: (x, lo, hi) => { if (x <= lo) return 0; if (x >= hi) return 1; x = (x - lo) / (hi - lo); return x * x * x * (x * (x * 6 - 15) + 10); },
    euclideanModulo: (n, m) => ((n % m) + m) % m,
    randFloat: (lo, hi) => lo + Math.random() * (hi - lo),
    randFloatSpread: range => range * (0.5 - Math.random()),
    randInt: (lo, hi) => lo + Math.floor(Math.random() * (hi - lo + 1)),
    // Random numbers that are the same on every draw: seededRandom(seed) starts a sequence, seededRandom() continues it.
    seededRandom: (() => { let seed = 1234567; return s => { if (s !== undefined) seed = s; let t = seed += 0x6D2B79F5; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; })(),
    isPowerOfTwo: v => (v & (v - 1)) === 0 && v !== 0,
  };

  // ================= curves =================

  class Curve {
    constructor() { this.arcLengthDivisions = 200; this._lengths = null; }
    getPoint() { throw new Error('A Curve needs getPoint(t, target): use CatmullRomCurve3, LineCurve3, QuadraticBezierCurve3 or CubicBezierCurve3, or extend Curve with one'); }
    // By distance along the curve (u from 0 to 1), where getPoint goes by the curve's own parameter.
    getPointAt(u, target) { return this.getPoint(this.getUtoTmapping(u), target); }
    getPoints(divisions = 5) { const out = []; for (let i = 0; i <= divisions; i++) out.push(this.getPoint(i / divisions)); return out; }
    getSpacedPoints(divisions = 5) { const out = []; for (let i = 0; i <= divisions; i++) out.push(this.getPointAt(i / divisions)); return out; }
    getLength() { const l = this.getLengths(); return l[l.length - 1]; }
    getLengths(divisions = this.arcLengthDivisions) {
      if (this._lengths && this._lengths.length === divisions + 1) return this._lengths;
      const out = [0];
      let last = this.getPoint(0), sum = 0;
      for (let i = 1; i <= divisions; i++) { const p = this.getPoint(i / divisions); sum += p.distanceTo(last); out.push(sum); last = p; }
      return (this._lengths = out);
    }
    updateArcLengths() { this._lengths = null; this.getLengths(); }
    getUtoTmapping(u, distance) {
      const lengths = this.getLengths(), n = lengths.length, want = distance != null ? distance : u * lengths[n - 1];
      let lo = 0, hi = n - 1;
      while (lo <= hi) {
        const mid = Math.floor(lo + (hi - lo) / 2), d = lengths[mid] - want;
        if (d < 0) lo = mid + 1; else if (d > 0) hi = mid - 1; else { hi = mid; break; }
      }
      const i = Math.max(0, hi);
      if (lengths[i] === want) return i / (n - 1);
      const span = lengths[i + 1] - lengths[i];
      return (i + (span > 0 ? (want - lengths[i]) / span : 0)) / (n - 1);
    }
    getTangent(t, target = new Vector3()) {
      const d = 0.0001, a = this.getPoint(Math.max(0, t - d)), b = this.getPoint(Math.min(1, t + d));
      return target.copy(b).sub(a).normalize();
    }
    getTangentAt(u, target) { return this.getTangent(this.getUtoTmapping(u), target); }
    // Frames along the curve that turn as little as they can from one to the next (for tubes).
    computeFrenetFrames(segments, closed) {
      const tangents = [], normals = [], binormals = [];
      for (let i = 0; i <= segments; i++) tangents.push(this.getTangentAt(i / segments, new Vector3()));
      // Start with the normal across the axis the first tangent leans on least.
      const t0 = tangents[0], ax = Math.abs(t0.x), ay = Math.abs(t0.y), az = Math.abs(t0.z);
      const least = ax <= ay && ax <= az ? new Vector3(1, 0, 0) : ay <= az ? new Vector3(0, 1, 0) : new Vector3(0, 0, 1);
      const side = new Vector3().crossVectors(t0, least).normalize();
      normals.push(new Vector3().crossVectors(t0, side));
      binormals.push(new Vector3().crossVectors(t0, normals[0]));
      for (let i = 1; i <= segments; i++) {
        const n = normals[i - 1].clone(), axis = new Vector3().crossVectors(tangents[i - 1], tangents[i]);
        if (axis.length() > Number.EPSILON) {
          axis.normalize();
          n.applyAxisAngle(axis, Math.acos(clamp(tangents[i - 1].dot(tangents[i]), -1, 1)));
        }
        normals.push(n);
        binormals.push(new Vector3().crossVectors(tangents[i], n));
      }
      if (closed) {
        // Spread the twist left at the seam along the whole loop.
        let theta = Math.acos(clamp(normals[0].dot(normals[segments]), -1, 1)) / segments;
        if (tangents[0].dot(new Vector3().crossVectors(normals[0], normals[segments])) > 0) theta = -theta;
        for (let i = 1; i <= segments; i++) {
          normals[i].applyAxisAngle(tangents[i], theta * i);
          binormals[i].crossVectors(tangents[i], normals[i]);
        }
      }
      return { tangents, normals, binormals };
    }
  }
  Curve.prototype.isCurve = true;

  class LineCurve3 extends Curve {
    constructor(v1 = new Vector3(), v2 = new Vector3()) { super(); this.v1 = vec3(v1); this.v2 = vec3(v2); }
    getPoint(t, target = new Vector3()) { return target.lerpVectors(this.v1, this.v2, t); }
    getPointAt(u, target) { return this.getPoint(u, target); }
    getTangent(t, target = new Vector3()) { return target.subVectors(this.v2, this.v1).normalize(); }
  }
  class QuadraticBezierCurve3 extends Curve {
    constructor(v0 = new Vector3(), v1 = new Vector3(), v2 = new Vector3()) { super(); this.v0 = vec3(v0); this.v1 = vec3(v1); this.v2 = vec3(v2); }
    getPoint(t, target = new Vector3()) {
      const k = 1 - t, a = k * k, b = 2 * k * t, c = t * t;
      return target.set(a * this.v0.x + b * this.v1.x + c * this.v2.x, a * this.v0.y + b * this.v1.y + c * this.v2.y, a * this.v0.z + b * this.v1.z + c * this.v2.z);
    }
  }
  class CubicBezierCurve3 extends Curve {
    constructor(v0 = new Vector3(), v1 = new Vector3(), v2 = new Vector3(), v3 = new Vector3()) { super(); this.v0 = vec3(v0); this.v1 = vec3(v1); this.v2 = vec3(v2); this.v3 = vec3(v3); }
    getPoint(t, target = new Vector3()) {
      const k = 1 - t, a = k * k * k, b = 3 * k * k * t, c = 3 * k * t * t, d = t * t * t;
      return target.set(a * this.v0.x + b * this.v1.x + c * this.v2.x + d * this.v3.x, a * this.v0.y + b * this.v1.y + c * this.v2.y + d * this.v3.y, a * this.v0.z + b * this.v1.z + c * this.v2.z + d * this.v3.z);
    }
  }
  // A smooth curve through its points. `curveType`: 'centripetal' (the default), 'chordal', or 'catmullrom' with a `tension`.
  class CatmullRomCurve3 extends Curve {
    constructor(points = [], closed = false, curveType = 'centripetal', tension = 0.5) {
      super();
      this.points = points.map(p => vec3(p, 'A point of a CatmullRomCurve3'));
      this.closed = closed; this.curveType = curveType; this.tension = tension;
    }
    getPoint(t, target = new Vector3()) {
      const pts = this.points, l = pts.length;
      if (l === 0) return target.set(0, 0, 0);
      if (l === 1) return target.copy(pts[0]);
      const p = (l - (this.closed ? 0 : 1)) * t;
      let i = Math.floor(p), w = p - i;
      if (this.closed) i += i > 0 ? 0 : (Math.floor(Math.abs(i) / l) + 1) * l;
      else if (w === 0 && i === l - 1) { i = l - 2; w = 1; }
      // The four points around the span; past an open curve's ends, one mirrored through the end.
      const p1 = pts[i % l], p2 = pts[(i + 1) % l];
      const p0 = this.closed || i > 0 ? pts[(i - 1 + l) % l] : new Vector3().subVectors(pts[0], pts[1]).add(pts[0]);
      const p3 = this.closed || i + 2 < l ? pts[(i + 2) % l] : new Vector3().subVectors(pts[l - 1], pts[l - 2]).add(pts[l - 1]);
      const out = [0, 0, 0];
      if (this.curveType === 'catmullrom') {
        for (let k = 0; k < 3; k++) {
          const c = 'xyz'[k], x0 = p0[c], x1 = p1[c], x2 = p2[c], x3 = p3[c];
          out[k] = hermite(x1, x2, this.tension * (x2 - x0), this.tension * (x3 - x1), w);
        }
      } else {
        const pow = this.curveType === 'chordal' ? 0.5 : 0.25;
        let dt0 = Math.pow(p0.distanceToSquared(p1), pow), dt1 = Math.pow(p1.distanceToSquared(p2), pow), dt2 = Math.pow(p2.distanceToSquared(p3), pow);
        if (dt1 < 1e-4) dt1 = 1;
        if (dt0 < 1e-4) dt0 = dt1;
        if (dt2 < 1e-4) dt2 = dt1;
        for (let k = 0; k < 3; k++) {
          const c = 'xyz'[k], x0 = p0[c], x1 = p1[c], x2 = p2[c], x3 = p3[c];
          const t1 = ((x1 - x0) / dt0 - (x2 - x0) / (dt0 + dt1) + (x2 - x1) / dt1) * dt1;
          const t2 = ((x2 - x1) / dt1 - (x3 - x1) / (dt1 + dt2) + (x3 - x2) / dt2) * dt1;
          out[k] = hermite(x1, x2, t1, t2, w);
        }
      }
      return target.set(out[0], out[1], out[2]);
    }
  }
  // The cubic from x0 to x1 with slopes t0 and t1, at w.
  function hermite(x0, x1, t0, t1, w) {
    return x0 + t0 * w + (-3 * x0 + 3 * x1 - 2 * t0 - t1) * w * w + (2 * x0 - 2 * x1 + t0 + t1) * w * w * w;
  }

  // ================= the scene graph =================

  let objectSerial = 0;
  class Object3D {
    constructor() {
      this.id = ++objectSerial;
      this.name = ''; this.type = 'Object3D';
      this.parent = null; this.children = [];
      this.up = new Vector3(0, 1, 0);
      this._position = new Vector3(); this._rotation = new Euler(); this._quaternion = new Quaternion(); this._scale = new Vector3(1, 1, 1);
      // A turn written either way is the same turn: each follows the other, as in Three.js.
      this._rotation._onChange = () => this._quaternion.setFromEuler(this._rotation, false);
      this._quaternion._onChange = () => this._rotation.setFromQuaternion(this._quaternion, undefined, false);
      this.matrix = new Matrix4(); this.matrixWorld = new Matrix4(); this.matrixAutoUpdate = true;
      this.visible = true; this.renderOrder = 0; this.userData = {};
      this._shadow = false;
    }
    // Three.js keeps these four objects for an object's life; assigning one copies it in.
    get position() { return this._position; } set position(v) { this._position.copy(vec3(v, 'position')); }
    get scale() { return this._scale; } set scale(v) { if (typeof v === 'number') this._scale.setScalar(v); else this._scale.copy(vec3(v, 'scale')); }
    get rotation() { return this._rotation; } set rotation(v) { if (v && v.isEuler) this._rotation.copy(v); else { const p = vec3(v, 'rotation'); this._rotation.set(p.x, p.y, p.z); } }
    get quaternion() { return this._quaternion; } set quaternion(q) { this._quaternion.copy(q); }
    // Shadows aren't drawn; f.render says so once it sees these asked for.
    get castShadow() { return false; } set castShadow(v) { if (v) this._shadow = true; }
    get receiveShadow() { return false; } set receiveShadow(v) { if (v) this._shadow = true; }
    add(...objects) {
      for (const o of objects) {
        if (!(o instanceof Object3D)) throw new Error(`${this.type}.add takes objects of the scene (a Mesh, Line, Points, Group, light or helper), not ${describe(o)}`);
        if (o === this) throw new Error(`${this.type}.add: an object can't be its own child`);
        if (o.parent) o.parent.remove(o);
        o.parent = this;
        this.children.push(o);
      }
      return this;
    }
    remove(...objects) {
      for (const o of objects) {
        const i = this.children.indexOf(o);
        if (i >= 0) { this.children.splice(i, 1); o.parent = null; }
      }
      return this;
    }
    removeFromParent() { if (this.parent) this.parent.remove(this); return this; }
    clear() { for (const c of this.children) c.parent = null; this.children.length = 0; return this; }
    attach(object) {
      this.updateWorldMatrix(true, false);
      const m = new Matrix4().copy(this.matrixWorld).invert();
      if (object.parent) { object.parent.updateWorldMatrix(true, false); m.multiply(object.parent.matrixWorld); }
      object.applyMatrix4(m);
      return this.add(object);
    }
    traverse(fn) { fn(this); for (const c of this.children.slice()) c.traverse(fn); }
    traverseVisible(fn) { if (!this.visible) return; fn(this); for (const c of this.children.slice()) c.traverseVisible(fn); }
    getObjectByName(name) { let found; this.traverse(o => { if (!found && o.name === name) found = o; }); return found; }
    getObjectById(id) { let found; this.traverse(o => { if (!found && o.id === id) found = o; }); return found; }
    updateMatrix() { this.matrix.compose(this._position, this._quaternion, this._scale); return this; }
    updateMatrixWorld() {
      if (this.matrixAutoUpdate) this.updateMatrix();
      if (this.parent) this.matrixWorld.multiplyMatrices(this.parent.matrixWorld, this.matrix); else this.matrixWorld.copy(this.matrix);
      for (const c of this.children) c.updateMatrixWorld();
    }
    updateWorldMatrix(parents, children) {
      if (parents && this.parent) this.parent.updateWorldMatrix(true, false);
      if (this.matrixAutoUpdate) this.updateMatrix();
      if (this.parent) this.matrixWorld.multiplyMatrices(this.parent.matrixWorld, this.matrix); else this.matrixWorld.copy(this.matrix);
      if (children) for (const c of this.children) c.updateWorldMatrix(false, true);
    }
    applyMatrix4(m) {
      if (this.matrixAutoUpdate) this.updateMatrix();
      this.matrix.premultiply(m);
      this.matrix.decompose(this._position, this._quaternion, this._scale);
      return this;
    }
    applyQuaternion(q) { this._quaternion.premultiply(q); return this; }
    setRotationFromEuler(e) { this._quaternion.setFromEuler(e); return this; }
    setRotationFromAxisAngle(axis, angle) { this._quaternion.setFromAxisAngle(axis, angle); return this; }
    setRotationFromQuaternion(q) { this._quaternion.copy(q); return this; }
    setRotationFromMatrix(m) { this._quaternion.setFromRotationMatrix(m); return this; }
    rotateOnAxis(axis, angle) { this._quaternion.multiply(new Quaternion().setFromAxisAngle(axis, angle)); return this; }
    rotateOnWorldAxis(axis, angle) { this._quaternion.premultiply(new Quaternion().setFromAxisAngle(axis, angle)); return this; }
    rotateX(a) { return this.rotateOnAxis(new Vector3(1, 0, 0), a); }
    rotateY(a) { return this.rotateOnAxis(new Vector3(0, 1, 0), a); }
    rotateZ(a) { return this.rotateOnAxis(new Vector3(0, 0, 1), a); }
    translateOnAxis(axis, distance) { this._position.add(axis.clone().applyQuaternion(this._quaternion).multiplyScalar(distance)); return this; }
    translateX(d) { return this.translateOnAxis(new Vector3(1, 0, 0), d); }
    translateY(d) { return this.translateOnAxis(new Vector3(0, 1, 0), d); }
    translateZ(d) { return this.translateOnAxis(new Vector3(0, 0, 1), d); }
    localToWorld(v) { this.updateWorldMatrix(true, false); return v.applyMatrix4(this.matrixWorld); }
    worldToLocal(v) { this.updateWorldMatrix(true, false); return v.applyMatrix4(new Matrix4().copy(this.matrixWorld).invert()); }
    getWorldPosition(target = new Vector3()) { this.updateWorldMatrix(true, false); return target.setFromMatrixPosition(this.matrixWorld); }
    getWorldQuaternion(target = new Quaternion()) { this.updateWorldMatrix(true, false); this.matrixWorld.decompose(new Vector3(), target, new Vector3()); return target; }
    getWorldScale(target = new Vector3()) { this.updateWorldMatrix(true, false); this.matrixWorld.decompose(new Vector3(), new Quaternion(), target); return target; }
    getWorldDirection(target = new Vector3()) {
      this.updateWorldMatrix(true, false);
      const e = this.matrixWorld.elements;
      target.set(e[8], e[9], e[10]).normalize();
      return this.isCamera ? target.negate() : target;
    }
    // Turns the object's +z (a camera's or a light's −z) towards a point of the world.
    lookAt(x, y, z) {
      const target = x && typeof x === 'object' ? vec3(x, 'lookAt') : new Vector3(x, y, z);
      this.updateWorldMatrix(true, false);
      const here = new Vector3().setFromMatrixPosition(this.matrixWorld), m = new Matrix4();
      if (this.isCamera || this.isLight) m.lookAt(here, target, this.up); else m.lookAt(target, here, this.up);
      this._quaternion.setFromRotationMatrix(m);
      if (this.parent) {
        const q = new Quaternion().setFromRotationMatrix(new Matrix4().extractRotation(this.parent.matrixWorld));
        this._quaternion.premultiply(q.invert());
      }
      return this;
    }
    clone(recursive = true) { return new this.constructor().copy(this, recursive); }
    copy(source, recursive = true) {
      this.name = source.name;
      this.up.copy(source.up);
      this._position.copy(source._position); this._quaternion.copy(source._quaternion); this._scale.copy(source._scale);
      this.matrix.copy(source.matrix); this.matrixWorld.copy(source.matrixWorld); this.matrixAutoUpdate = source.matrixAutoUpdate;
      this.visible = source.visible; this.renderOrder = source.renderOrder; this.userData = Object.assign({}, source.userData);
      if (source.geometry !== undefined) this.geometry = source.geometry;
      if (source.material !== undefined) this.material = source.material;
      if (recursive) for (const c of source.children) this.add(c.clone());
      return this;
    }
  }
  Object3D.prototype.isObject3D = true;
  const describe = v => (v === null ? 'null' : v === undefined ? 'undefined' : typeof v === 'object' ? (v.constructor && v.constructor.name !== 'Object' ? `a ${v.constructor.name}` : 'a plain object') : `${typeof v} ${JSON.stringify(v)}`);

  class Group extends Object3D { constructor() { super(); this.type = 'Group'; } }
  Group.prototype.isGroup = true;
  class Scene extends Object3D {
    constructor() { super(); this.type = 'Scene'; this.background = null; this.fog = null; this.environment = null; }
    copy(source, recursive) { super.copy(source, recursive); this.background = source.background; return this; }
  }
  Scene.prototype.isScene = true;

  class Camera extends Object3D {
    constructor() {
      super(); this.type = 'Camera';
      this.matrixWorldInverse = new Matrix4(); this.projectionMatrix = new Matrix4(); this.projectionMatrixInverse = new Matrix4();
      this.zoom = 1;
      // Where f.render last drew with this camera (f.project and f.unproject measure in it), and its f.orbit.
      this._rect = null; this._orbit = null; this._auto = false;
    }
    updateMatrixWorld() { super.updateMatrixWorld(); this.matrixWorldInverse.copy(this.matrixWorld).invert(); }
    updateWorldMatrix(parents, children) { super.updateWorldMatrix(parents, children); this.matrixWorldInverse.copy(this.matrixWorld).invert(); }
    copy(source, recursive) {
      super.copy(source, recursive);
      this.matrixWorldInverse.copy(source.matrixWorldInverse); this.projectionMatrix.copy(source.projectionMatrix); this.projectionMatrixInverse.copy(source.projectionMatrixInverse);
      for (const k of ['zoom', 'fov', 'aspect', 'near', 'far', 'left', 'right', 'top', 'bottom']) if (source[k] !== undefined) this[k] = source[k];
      return this;
    }
  }
  Camera.prototype.isCamera = true;
  // `fov` is the vertical angle in degrees.
  class PerspectiveCamera extends Camera {
    constructor(fov = 50, aspect = 1, near = 0.1, far = 2000) {
      super(); this.type = 'PerspectiveCamera';
      this.fov = fov; this.aspect = aspect; this.near = near; this.far = far;
      this.updateProjectionMatrix();
    }
    updateProjectionMatrix() {
      const top = this.near * Math.tan(this.fov * DEG / 2) / this.zoom, height = 2 * top, width = this.aspect * height, left = -width / 2;
      this.projectionMatrix.makePerspective(left, left + width, top, top - height, this.near, this.far);
      this.projectionMatrixInverse.copy(this.projectionMatrix).invert();
    }
  }
  PerspectiveCamera.prototype.isPerspectiveCamera = true;
  class OrthographicCamera extends Camera {
    constructor(left = -1, right = 1, top = 1, bottom = -1, near = 0.1, far = 2000) {
      super(); this.type = 'OrthographicCamera';
      this.left = left; this.right = right; this.top = top; this.bottom = bottom; this.near = near; this.far = far;
      this.updateProjectionMatrix();
    }
    updateProjectionMatrix() {
      const dx = (this.right - this.left) / (2 * this.zoom), dy = (this.top - this.bottom) / (2 * this.zoom), cx = (this.right + this.left) / 2, cy = (this.top + this.bottom) / 2;
      this.projectionMatrix.makeOrthographic(cx - dx, cx + dx, cy + dy, cy - dy, this.near, this.far);
      this.projectionMatrixInverse.copy(this.projectionMatrix).invert();
    }
  }
  OrthographicCamera.prototype.isOrthographicCamera = true;

  // ================= geometry =================

  class BufferAttribute {
    constructor(array, itemSize, normalized = false) {
      if (array == null || typeof array.length !== 'number') throw new Error('new THREE.BufferAttribute(array, itemSize): array is a Float32Array (or an array of numbers)');
      if (!(itemSize >= 1)) throw new Error('new THREE.BufferAttribute(array, itemSize): itemSize is how many numbers a vertex has (3 for position, normal and color)');
      this.array = array; this.itemSize = itemSize; this.normalized = normalized; this.version = 0; this.name = '';
    }
    get count() { return Math.floor(this.array.length / this.itemSize); }
    // Three.js's signal that the array was edited: the scene's next frame carries the new data.
    set needsUpdate(v) { if (v) this.version++; }
    getX(i) { return this.array[i * this.itemSize]; }
    getY(i) { return this.array[i * this.itemSize + 1]; }
    getZ(i) { return this.array[i * this.itemSize + 2]; }
    setX(i, v) { this.array[i * this.itemSize] = v; this.version++; return this; }
    setY(i, v) { this.array[i * this.itemSize + 1] = v; this.version++; return this; }
    setZ(i, v) { this.array[i * this.itemSize + 2] = v; this.version++; return this; }
    setXY(i, x, y) { const o = i * this.itemSize; this.array[o] = x; this.array[o + 1] = y; this.version++; return this; }
    setXYZ(i, x, y, z) { const o = i * this.itemSize; this.array[o] = x; this.array[o + 1] = y; this.array[o + 2] = z; this.version++; return this; }
    set(values, offset = 0) { for (let i = 0; i < values.length; i++) this.array[offset + i] = values[i]; this.version++; return this; }
    copyArray(values) { return this.set(values); }
    clone() { return new BufferAttribute(this.array.slice(), this.itemSize, this.normalized); }
    setUsage() { return this; }
  }
  BufferAttribute.prototype.isBufferAttribute = true;
  const typedAttribute = Type => class extends BufferAttribute {
    constructor(array, itemSize, normalized) { super(typeof array === 'number' ? new Type(array) : array instanceof Type ? array : new Type(array), itemSize, normalized); }
  };
  const Float32BufferAttribute = typedAttribute(Float32Array), Uint16BufferAttribute = typedAttribute(Uint16Array), Uint32BufferAttribute = typedAttribute(Uint32Array);

  class BufferGeometry {
    constructor() {
      this.type = 'BufferGeometry'; this.name = '';
      this.attributes = {}; this.index = null;
      this.boundingBox = null; this.boundingSphere = null; this.userData = {};
      this.version = 0;
    }
    setAttribute(name, attribute) {
      if (!(attribute instanceof BufferAttribute)) throw new Error(`setAttribute('${name}', attribute): attribute is a THREE.BufferAttribute, as new THREE.BufferAttribute(new Float32Array([…]), 3)`);
      this.attributes[name] = attribute; this.version++;
      return this;
    }
    getAttribute(name) { return this.attributes[name]; }
    hasAttribute(name) { return this.attributes[name] !== undefined; }
    deleteAttribute(name) { delete this.attributes[name]; this.version++; return this; }
    setIndex(index) {
      if (index == null) this.index = null;
      else if (index instanceof BufferAttribute) this.index = index;
      else this.index = new BufferAttribute(Array.from(index), 1);
      this.version++;
      return this;
    }
    getIndex() { return this.index; }
    // One position per point (Vector3, Vector2 or [x, y, z]): a line's or a point cloud's vertices.
    setFromPoints(points) {
      const out = [];
      for (const p of points) { if (p && p.isVector2) out.push(p.x, p.y, 0); else { const v = vec3(p, 'A point of setFromPoints'); out.push(v.x, v.y, v.z); } }
      return this.setAttribute('position', new BufferAttribute(new Float32Array(out), 3));
    }
    // A normal per vertex from the triangles around it, weighted by their areas.
    computeVertexNormals() {
      const pos = this.attributes.position;
      if (!pos) return this;
      const p = pos.array, n = pos.count, out = new Float32Array(n * 3), ix = this.index ? this.index.array : null, count = ix ? ix.length : n;
      for (let t = 0; t + 2 < count; t += 3) {
        const a = (ix ? ix[t] : t) * 3, b = (ix ? ix[t + 1] : t + 1) * 3, c = (ix ? ix[t + 2] : t + 2) * 3;
        const ux = p[b] - p[a], uy = p[b + 1] - p[a + 1], uz = p[b + 2] - p[a + 2], vx = p[c] - p[a], vy = p[c + 1] - p[a + 1], vz = p[c + 2] - p[a + 2];
        const nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
        for (const k of [a, b, c]) { out[k] += nx; out[k + 1] += ny; out[k + 2] += nz; }
      }
      for (let i = 0; i < n * 3; i += 3) {
        const l = Math.hypot(out[i], out[i + 1], out[i + 2]) || 1;
        out[i] /= l; out[i + 1] /= l; out[i + 2] /= l;
      }
      return this.setAttribute('normal', new BufferAttribute(out, 3));
    }
    computeBoundingBox() {
      const box = new Box3(), pos = this.attributes.position, p = new Vector3();
      if (pos) for (let i = 0; i < pos.count; i++) box.expandByPoint(p.fromBufferAttribute(pos, i));
      this.boundingBox = box;
      return this;
    }
    computeBoundingSphere() {
      this.computeBoundingBox();
      const center = this.boundingBox.getCenter(), pos = this.attributes.position, p = new Vector3();
      let r = 0;
      if (pos) for (let i = 0; i < pos.count; i++) r = Math.max(r, center.distanceToSquared(p.fromBufferAttribute(pos, i)));
      this.boundingSphere = { center, radius: Math.sqrt(r) };
      return this;
    }
    applyMatrix4(m) {
      const pos = this.attributes.position, nor = this.attributes.normal, v = new Vector3();
      if (pos) { for (let i = 0; i < pos.count; i++) { v.fromBufferAttribute(pos, i).applyMatrix4(m); pos.setXYZ(i, v.x, v.y, v.z); } }
      if (nor) {
        // Normals turn by the inverse transpose.
        const k = new Matrix4().copy(m).invert().transpose();
        for (let i = 0; i < nor.count; i++) { v.fromBufferAttribute(nor, i).transformDirection(k); nor.setXYZ(i, v.x, v.y, v.z); }
      }
      this.boundingBox = null; this.boundingSphere = null; this.version++;
      return this;
    }
    translate(x, y, z) { return this.applyMatrix4(new Matrix4().makeTranslation(x, y, z)); }
    scale(x, y, z) { return this.applyMatrix4(new Matrix4().makeScale(x, y, z)); }
    rotateX(a) { return this.applyMatrix4(new Matrix4().makeRotationX(a)); }
    rotateY(a) { return this.applyMatrix4(new Matrix4().makeRotationY(a)); }
    rotateZ(a) { return this.applyMatrix4(new Matrix4().makeRotationZ(a)); }
    center() { this.computeBoundingBox(); const c = this.boundingBox.getCenter().negate(); return this.translate(c.x, c.y, c.z); }
    // Each triangle its own three vertices (so each can have its own normal and colour).
    toNonIndexed() {
      if (!this.index) return this.clone();
      const g = new BufferGeometry(), ix = this.index.array;
      for (const [name, a] of Object.entries(this.attributes)) {
        const out = new Float32Array(ix.length * a.itemSize);
        for (let i = 0; i < ix.length; i++) for (let k = 0; k < a.itemSize; k++) out[i * a.itemSize + k] = a.array[ix[i] * a.itemSize + k];
        g.setAttribute(name, new BufferAttribute(out, a.itemSize));
      }
      return g;
    }
    clone() {
      const g = new BufferGeometry();
      for (const [name, a] of Object.entries(this.attributes)) g.setAttribute(name, a.clone());
      if (this.index) g.setIndex(this.index.clone());
      if (this.parameters) g.parameters = Object.assign({}, this.parameters);
      return g;
    }
    copy(source) { const g = source.clone(); this.attributes = g.attributes; this.index = g.index; this.version++; return this; }
    setDrawRange() { return this; }
    computeTangents() { return this; }
    dispose() {}
    // Positions, normals and triangles as plain arrays (uvs are dropped: the format has no textures).
    _build(positions, normals, indices) {
      this.setAttribute('position', new BufferAttribute(new Float32Array(positions), 3));
      if (normals) this.setAttribute('normal', new BufferAttribute(new Float32Array(normals), 3));
      if (indices) this.setIndex(indices);
      return this;
    }
  }
  BufferGeometry.prototype.isBufferGeometry = true;

  const whole = (v, d, min) => Math.max(min, Math.floor(isNum(v) ? v : d));

  class BoxGeometry extends BufferGeometry {
    constructor(width = 1, height = 1, depth = 1, widthSegments = 1, heightSegments = 1, depthSegments = 1) {
      super(); this.type = 'BoxGeometry';
      this.parameters = { width, height, depth, widthSegments, heightSegments, depthSegments };
      const ws = whole(widthSegments, 1, 1), hs = whole(heightSegments, 1, 1), ds = whole(depthSegments, 1, 1);
      const positions = [], normals = [], indices = [];
      // A face: its grid runs along axes u and v (with their directions), at ±w.
      const face = (u, v, w, udir, vdir, width, height, depth, gridX, gridY) => {
        const base = positions.length / 3, p = [0, 0, 0], n = [0, 0, 0];
        for (let iy = 0; iy <= gridY; iy++) {
          for (let ix = 0; ix <= gridX; ix++) {
            p[u] = (ix / gridX - 0.5) * width * udir; p[v] = (iy / gridY - 0.5) * height * vdir; p[w] = depth / 2;
            n[u] = 0; n[v] = 0; n[w] = depth > 0 ? 1 : -1;
            positions.push(p[0], p[1], p[2]); normals.push(n[0], n[1], n[2]);
          }
        }
        for (let iy = 0; iy < gridY; iy++) {
          for (let ix = 0; ix < gridX; ix++) {
            const a = base + ix + (gridX + 1) * iy, b = base + ix + (gridX + 1) * (iy + 1), c = b + 1, d = a + 1;
            indices.push(a, b, d, b, c, d);
          }
        }
      };
      face(2, 1, 0, -1, -1, depth, height, width, ds, hs);   // +x
      face(2, 1, 0, 1, -1, depth, height, -width, ds, hs);   // −x
      face(0, 2, 1, 1, 1, width, depth, height, ws, ds);     // +y
      face(0, 2, 1, 1, -1, width, depth, -height, ws, ds);   // −y
      face(0, 1, 2, 1, -1, width, height, depth, ws, hs);    // +z
      face(0, 1, 2, -1, -1, width, height, -depth, ws, hs);  // −z
      this._build(positions, normals, indices);
    }
  }

  class SphereGeometry extends BufferGeometry {
    constructor(radius = 1, widthSegments = 32, heightSegments = 16, phiStart = 0, phiLength = Math.PI * 2, thetaStart = 0, thetaLength = Math.PI) {
      super(); this.type = 'SphereGeometry';
      this.parameters = { radius, widthSegments, heightSegments, phiStart, phiLength, thetaStart, thetaLength };
      const ws = whole(widthSegments, 32, 3), hs = whole(heightSegments, 16, 2), thetaEnd = Math.min(thetaStart + thetaLength, Math.PI);
      const positions = [], normals = [], indices = [];
      for (let iy = 0; iy <= hs; iy++) {
        const theta = thetaStart + iy / hs * thetaLength;
        for (let ix = 0; ix <= ws; ix++) {
          const phi = phiStart + ix / ws * phiLength;
          const x = -Math.cos(phi) * Math.sin(theta), y = Math.cos(theta), z = Math.sin(phi) * Math.sin(theta);
          positions.push(radius * x, radius * y, radius * z); normals.push(x, y, z);
        }
      }
      for (let iy = 0; iy < hs; iy++) {
        for (let ix = 0; ix < ws; ix++) {
          const a = iy * (ws + 1) + ix + 1, b = iy * (ws + 1) + ix, c = (iy + 1) * (ws + 1) + ix, d = (iy + 1) * (ws + 1) + ix + 1;
          // At a pole a band's quad is one triangle.
          if (iy !== 0 || thetaStart > 0) indices.push(a, b, d);
          if (iy !== hs - 1 || thetaEnd < Math.PI) indices.push(b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  class CylinderGeometry extends BufferGeometry {
    constructor(radiusTop = 1, radiusBottom = 1, height = 1, radialSegments = 32, heightSegments = 1, openEnded = false, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(); this.type = 'CylinderGeometry';
      this.parameters = { radiusTop, radiusBottom, height, radialSegments, heightSegments, openEnded, thetaStart, thetaLength };
      const rs = whole(radialSegments, 32, 3), hs = whole(heightSegments, 1, 1), half = height / 2, slope = (radiusBottom - radiusTop) / height;
      const positions = [], normals = [], indices = [];
      for (let y = 0; y <= hs; y++) {
        const v = y / hs, radius = v * (radiusBottom - radiusTop) + radiusTop;
        for (let x = 0; x <= rs; x++) {
          const theta = x / rs * thetaLength + thetaStart, sin = Math.sin(theta), cos = Math.cos(theta), l = Math.hypot(sin, slope, cos) || 1;
          positions.push(radius * sin, -v * height + half, radius * cos); normals.push(sin / l, slope / l, cos / l);
        }
      }
      for (let x = 0; x < rs; x++) {
        for (let y = 0; y < hs; y++) {
          const a = y * (rs + 1) + x, b = (y + 1) * (rs + 1) + x, c = b + 1, d = a + 1;
          // Where a radius is zero the side comes to a point: one triangle, not two.
          if (radiusTop > 0 || y !== 0) indices.push(a, b, d);
          if (radiusBottom > 0 || y !== hs - 1) indices.push(b, c, d);
        }
      }
      const cap = top => {
        const radius = top ? radiusTop : radiusBottom, sign = top ? 1 : -1, centre = positions.length / 3;
        for (let x = 1; x <= rs; x++) { positions.push(0, half * sign, 0); normals.push(0, sign, 0); }
        const rim = positions.length / 3;
        for (let x = 0; x <= rs; x++) {
          const theta = x / rs * thetaLength + thetaStart;
          positions.push(radius * Math.sin(theta), half * sign, radius * Math.cos(theta)); normals.push(0, sign, 0);
        }
        for (let x = 0; x < rs; x++) { if (top) indices.push(rim + x, rim + x + 1, centre + x); else indices.push(rim + x + 1, rim + x, centre + x); }
      };
      if (!openEnded) { if (radiusTop > 0) cap(true); if (radiusBottom > 0) cap(false); }
      this._build(positions, normals, indices);
    }
  }
  class ConeGeometry extends CylinderGeometry {
    constructor(radius = 1, height = 1, radialSegments = 32, heightSegments = 1, openEnded = false, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(0, radius, height, radialSegments, heightSegments, openEnded, thetaStart, thetaLength);
      this.type = 'ConeGeometry';
      this.parameters = { radius, height, radialSegments, heightSegments, openEnded, thetaStart, thetaLength };
    }
  }

  // In the plane z = 0, facing +z.
  class PlaneGeometry extends BufferGeometry {
    constructor(width = 1, height = 1, widthSegments = 1, heightSegments = 1) {
      super(); this.type = 'PlaneGeometry';
      this.parameters = { width, height, widthSegments, heightSegments };
      const gx = whole(widthSegments, 1, 1), gy = whole(heightSegments, 1, 1), positions = [], normals = [], indices = [];
      for (let iy = 0; iy <= gy; iy++) for (let ix = 0; ix <= gx; ix++) { positions.push((ix / gx - 0.5) * width, (0.5 - iy / gy) * height, 0); normals.push(0, 0, 1); }
      for (let iy = 0; iy < gy; iy++) {
        for (let ix = 0; ix < gx; ix++) {
          const a = ix + (gx + 1) * iy, b = ix + (gx + 1) * (iy + 1), c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  class CircleGeometry extends BufferGeometry {
    constructor(radius = 1, segments = 32, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(); this.type = 'CircleGeometry';
      this.parameters = { radius, segments, thetaStart, thetaLength };
      const n = whole(segments, 32, 3), positions = [0, 0, 0], normals = [0, 0, 1], indices = [];
      for (let s = 0; s <= n; s++) { const a = thetaStart + s / n * thetaLength; positions.push(radius * Math.cos(a), radius * Math.sin(a), 0); normals.push(0, 0, 1); }
      for (let i = 1; i <= n; i++) indices.push(i, i + 1, 0);
      this._build(positions, normals, indices);
    }
  }

  class RingGeometry extends BufferGeometry {
    constructor(innerRadius = 0.5, outerRadius = 1, thetaSegments = 32, phiSegments = 1, thetaStart = 0, thetaLength = Math.PI * 2) {
      super(); this.type = 'RingGeometry';
      this.parameters = { innerRadius, outerRadius, thetaSegments, phiSegments, thetaStart, thetaLength };
      const ts = whole(thetaSegments, 32, 3), ps = whole(phiSegments, 1, 1), positions = [], normals = [], indices = [];
      for (let j = 0; j <= ps; j++) {
        const r = innerRadius + (outerRadius - innerRadius) * j / ps;
        for (let i = 0; i <= ts; i++) { const a = thetaStart + i / ts * thetaLength; positions.push(r * Math.cos(a), r * Math.sin(a), 0); normals.push(0, 0, 1); }
      }
      for (let j = 0; j < ps; j++) {
        for (let i = 0; i < ts; i++) {
          const a = i + (ts + 1) * j, b = a + ts + 1, c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // Around the z axis: `radius` to the tube's middle, `tube` the tube's own radius.
  class TorusGeometry extends BufferGeometry {
    constructor(radius = 1, tube = 0.4, radialSegments = 12, tubularSegments = 48, arc = Math.PI * 2) {
      super(); this.type = 'TorusGeometry';
      this.parameters = { radius, tube, radialSegments, tubularSegments, arc };
      const rs = whole(radialSegments, 12, 2), ts = whole(tubularSegments, 48, 3), positions = [], normals = [], indices = [];
      for (let j = 0; j <= rs; j++) {
        for (let i = 0; i <= ts; i++) {
          const u = i / ts * arc, v = j / rs * Math.PI * 2;
          positions.push((radius + tube * Math.cos(v)) * Math.cos(u), (radius + tube * Math.cos(v)) * Math.sin(u), tube * Math.sin(v));
          normals.push(Math.cos(v) * Math.cos(u), Math.cos(v) * Math.sin(u), Math.sin(v));
        }
      }
      for (let j = 1; j <= rs; j++) {
        for (let i = 1; i <= ts; i++) {
          const a = (ts + 1) * j + i - 1, b = (ts + 1) * (j - 1) + i - 1, c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // The faces of the convex solid with these corners: each as its corners in order, counter-clockwise from outside.
  function hullFaces(corners) {
    const faces = [], seen = new Set(), n = corners.length;
    for (let a = 0; a < n; a++) for (let b = a + 1; b < n; b++) for (let c = b + 1; c < n; c++) {
      const normal = new Vector3().subVectors(corners[b], corners[a]).cross(new Vector3().subVectors(corners[c], corners[a]));
      if (normal.lengthSq() < 1e-12) continue;
      normal.normalize();
      const at = normal.dot(corners[a]);
      let above = 0, below = 0;
      const on = [];
      corners.forEach((p, i) => { const d = normal.dot(p) - at; if (Math.abs(d) < 1e-9) on.push(i); else if (d > 0) above++; else below++; });
      if (above && below) continue;
      const key = on.join(',');
      if (seen.has(key)) continue;
      seen.add(key);
      if (above) normal.negate();
      // Order the face's corners by angle around its middle.
      const mid = on.reduce((m, i) => m.add(corners[i]), new Vector3()).divideScalar(on.length);
      const u = new Vector3().subVectors(corners[on[0]], mid).normalize(), v = new Vector3().crossVectors(normal, u);
      const angle = i => { const d = new Vector3().subVectors(corners[i], mid); return Math.atan2(d.dot(v), d.dot(u)); };
      faces.push(on.slice().sort((i, j) => angle(i) - angle(j)));
    }
    return faces;
  }
  const PHI = (1 + Math.sqrt(5)) / 2;
  const SOLIDS = {
    Tetrahedron: [[1, 1, 1], [-1, -1, 1], [-1, 1, -1], [1, -1, -1]],
    Octahedron: [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]],
    Icosahedron: [[-1, PHI, 0], [1, PHI, 0], [-1, -PHI, 0], [1, -PHI, 0], [0, -1, PHI], [0, 1, PHI], [0, -1, -PHI], [0, 1, -PHI], [PHI, 0, -1], [PHI, 0, 1], [-PHI, 0, -1], [-PHI, 0, 1]],
    Dodecahedron: [[-1, -1, -1], [-1, -1, 1], [-1, 1, -1], [-1, 1, 1], [1, -1, -1], [1, -1, 1], [1, 1, -1], [1, 1, 1],
      [0, -1 / PHI, -PHI], [0, -1 / PHI, PHI], [0, 1 / PHI, -PHI], [0, 1 / PHI, PHI], [-1 / PHI, -PHI, 0], [-1 / PHI, PHI, 0], [1 / PHI, -PHI, 0], [1 / PHI, PHI, 0],
      [-PHI, 0, -1 / PHI], [PHI, 0, -1 / PHI], [-PHI, 0, 1 / PHI], [PHI, 0, 1 / PHI]],
  };
  // A regular solid on a sphere of `radius`; each `detail` splits every triangle's edges once more and rounds it out.
  class PolyhedronGeometry extends BufferGeometry {
    constructor(solid, radius = 1, detail = 0) {
      super(); this.type = solid + 'Geometry';
      this.parameters = { radius, detail };
      const corners = SOLIDS[solid].map(c => new Vector3(c[0], c[1], c[2]).normalize()), cols = whole(detail, 0, 0) + 1;
      const positions = [], normals = [];
      const push = (a, b, c) => { for (const p of [a, b, c]) positions.push(p.x * radius, p.y * radius, p.z * radius); return [a, b, c]; };
      for (const face of hullFaces(corners)) {
        // A face of more than three corners (the dodecahedron's pentagons) is a fan of triangles.
        for (let k = 1; k + 1 < face.length; k++) {
          const a = corners[face[0]], b = corners[face[k]], c = corners[face[k + 1]];
          // Rows of points from the edge a–b up to c, then the triangles between neighbouring rows.
          const rows = [];
          for (let i = 0; i <= cols; i++) {
            const aj = a.clone().lerp(c, i / cols), bj = b.clone().lerp(c, i / cols), count = cols - i, row = [];
            for (let j = 0; j <= count; j++) row.push((count === 0 ? aj.clone() : aj.clone().lerp(bj, j / count)).normalize());
            rows.push(row);
          }
          for (let i = 0; i < cols; i++) {
            for (let j = 0; j < 2 * (cols - i) - 1; j++) {
              const m = Math.floor(j / 2);
              const tri = j % 2 === 0 ? push(rows[i][m + 1], rows[i + 1][m], rows[i][m]) : push(rows[i][m + 1], rows[i + 1][m + 1], rows[i + 1][m]);
              if (cols === 1) {
                // No detail: flat faces.
                const n = new Vector3().subVectors(tri[1], tri[0]).cross(new Vector3().subVectors(tri[2], tri[0])).normalize();
                for (let q = 0; q < 3; q++) normals.push(n.x, n.y, n.z);
              } else for (const p of tri) normals.push(p.x, p.y, p.z);
            }
          }
        }
      }
      this._build(positions, normals, null);
    }
  }
  const solid = name => class extends PolyhedronGeometry { constructor(radius = 1, detail = 0) { super(name, radius, detail); } };
  const TetrahedronGeometry = solid('Tetrahedron'), OctahedronGeometry = solid('Octahedron'), IcosahedronGeometry = solid('Icosahedron'), DodecahedronGeometry = solid('Dodecahedron');

  // A tube of `radius` along a curve.
  class TubeGeometry extends BufferGeometry {
    constructor(path, tubularSegments = 64, radius = 1, radialSegments = 8, closed = false) {
      super(); this.type = 'TubeGeometry';
      if (!path || !path.isCurve) throw new Error('new THREE.TubeGeometry(path, …): path is a curve (CatmullRomCurve3, LineCurve3, QuadraticBezierCurve3, CubicBezierCurve3)');
      this.parameters = { path, tubularSegments, radius, radialSegments, closed };
      const ts = whole(tubularSegments, 64, 1), rs = whole(radialSegments, 8, 2), frames = path.computeFrenetFrames(ts, closed);
      this.tangents = frames.tangents; this.normals = frames.normals; this.binormals = frames.binormals;
      const positions = [], normals = [], indices = [];
      for (let i = 0; i <= ts; i++) {
        const k = closed && i === ts ? 0 : i, p = path.getPointAt(k / ts, new Vector3()), N = frames.normals[k], B = frames.binormals[k];
        for (let j = 0; j <= rs; j++) {
          const v = j / rs * Math.PI * 2, sin = Math.sin(v), cos = -Math.cos(v);
          const n = new Vector3(cos * N.x + sin * B.x, cos * N.y + sin * B.y, cos * N.z + sin * B.z).normalize();
          normals.push(n.x, n.y, n.z); positions.push(p.x + radius * n.x, p.y + radius * n.y, p.z + radius * n.z);
        }
      }
      for (let j = 1; j <= ts; j++) {
        for (let i = 1; i <= rs; i++) {
          const a = (rs + 1) * (j - 1) + (i - 1), b = (rs + 1) * j + (i - 1), c = b + 1, d = a + 1;
          indices.push(a, b, d, b, c, d);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // A surface from a function: func(u, v, target) sets target (a Vector3) for u and v from 0 to 1.
  class ParametricGeometry extends BufferGeometry {
    constructor(func, slices = 8, stacks = 8) {
      super(); this.type = 'ParametricGeometry';
      if (typeof func !== 'function') throw new Error('new THREE.ParametricGeometry(func, slices, stacks): func is (u, v, target) => target.set(x, y, z), with u and v from 0 to 1');
      this.parameters = { func, slices, stacks };
      const sl = whole(slices, 8, 1), st = whole(stacks, 8, 1), positions = [], normals = [], indices = [];
      const at = (u, v) => { const t = new Vector3(), r = func(u, v, t); return r && r.isVector3 ? r.clone() : t; };
      const d = 0.00001;
      for (let i = 0; i <= st; i++) {
        const v = i / st;
        for (let j = 0; j <= sl; j++) {
          const u = j / sl, p = at(u, v);
          positions.push(p.x, p.y, p.z);
          // The normal: across the surface's two slopes, measured a small step either way.
          const pu = u - d >= 0 ? p.clone().sub(at(u - d, v)) : at(u + d, v).sub(p), pv = v - d >= 0 ? p.clone().sub(at(u, v - d)) : at(u, v + d).sub(p);
          const n = pu.cross(pv).normalize();
          normals.push(n.x, n.y, n.z);
        }
      }
      for (let i = 0; i < st; i++) {
        for (let j = 0; j < sl; j++) {
          const a = i * (sl + 1) + j, b = a + 1, c = (i + 1) * (sl + 1) + j + 1, e = (i + 1) * (sl + 1) + j;
          indices.push(a, b, e, b, c, e);
        }
      }
      this._build(positions, normals, indices);
    }
  }

  // The edges of a mesh where its surface turns by more than `thresholdAngle` degrees (and its open borders), for LineSegments.
  class EdgesGeometry extends BufferGeometry {
    constructor(geometry, thresholdAngle = 1) {
      super(); this.type = 'EdgesGeometry';
      if (!geometry || !geometry.isBufferGeometry) throw new Error('new THREE.EdgesGeometry(geometry, thresholdAngle): geometry is a mesh geometry');
      this.parameters = { geometry, thresholdAngle };
      const pos = geometry.attributes.position, ix = geometry.index ? geometry.index.array : null, count = ix ? ix.length : pos ? pos.count : 0;
      const limit = Math.cos(thresholdAngle * DEG), key = v => `${Math.round(v.x * 1e4)},${Math.round(v.y * 1e4)},${Math.round(v.z * 1e4)}`;
      const edges = new Map(), out = [];
      for (let t = 0; t + 2 < count; t += 3) {
        const v = [0, 1, 2].map(k => new Vector3().fromBufferAttribute(pos, ix ? ix[t + k] : t + k));
        const n = new Vector3().subVectors(v[1], v[0]).cross(new Vector3().subVectors(v[2], v[0]));
        if (n.lengthSq() === 0) continue;
        n.normalize();
        const keys = v.map(key);
        if (keys[0] === keys[1] || keys[1] === keys[2] || keys[2] === keys[0]) continue;
        for (let k = 0; k < 3; k++) {
          const a = keys[k], b = keys[(k + 1) % 3], back = edges.get(`${b}_${a}`);
          if (back) {
            // The same edge from the triangle on its other side.
            if (n.dot(back.n) <= limit) out.push(v[k].x, v[k].y, v[k].z, v[(k + 1) % 3].x, v[(k + 1) % 3].y, v[(k + 1) % 3].z);
            edges.delete(`${b}_${a}`);
          } else if (!edges.has(`${a}_${b}`)) edges.set(`${a}_${b}`, { n, p: v[k], q: v[(k + 1) % 3] });
        }
      }
      for (const e of edges.values()) out.push(e.p.x, e.p.y, e.p.z, e.q.x, e.q.y, e.q.z);
      this._build(out, null, null);
    }
  }

  // ================= objects that are drawn =================

  const geometryCheck = (g, what) => {
    if (g != null && !(g instanceof BufferGeometry)) throw new Error(`new THREE.${what}(geometry, material): geometry is a THREE geometry (BoxGeometry, SphereGeometry, BufferGeometry, …), not ${describe(g)}`);
  };
  class Mesh extends Object3D {
    constructor(geometry, material) { super(); this.type = 'Mesh'; geometryCheck(geometry, 'Mesh'); this.geometry = geometry || new BufferGeometry(); this.material = material || null; }
  }
  Mesh.prototype.isMesh = true;
  class Line extends Object3D {
    constructor(geometry, material) { super(); this.type = 'Line'; geometryCheck(geometry, this.constructor.name); this.geometry = geometry || new BufferGeometry(); this.material = material || null; }
    // Dashes are measured by the rasterizer; Three.js needs this call, so it is here to be called.
    computeLineDistances() { return this; }
  }
  Line.prototype.isLine = true;
  class LineSegments extends Line { constructor(geometry, material) { super(geometry, material); this.type = 'LineSegments'; } }
  LineSegments.prototype.isLineSegments = true;
  class LineLoop extends Line { constructor(geometry, material) { super(geometry, material); this.type = 'LineLoop'; } }
  LineLoop.prototype.isLineLoop = true;
  class Points extends Object3D {
    constructor(geometry, material) { super(); this.type = 'Points'; geometryCheck(geometry, 'Points'); this.geometry = geometry || new BufferGeometry(); this.material = material || null; }
  }
  Points.prototype.isPoints = true;

  // ================= colour =================

  // three-spritetext's SpriteText: text that faces the camera, as an object of the scene. It moves and turns with its
  // parent, is hidden behind what is in front of it, and is sized in the scene's units (`textHeight`).
  class SpriteText extends Object3D {
    constructor(text = '', textHeight = 0.4, color = null) {
      super(); this.type = 'SpriteText';
      this.text = text; this.textHeight = textHeight; this.color = color; this.backgroundColor = false; this.fontWeight = 600;
      // Three.js's own way to keep a sprite on top: sprite.material.depthTest = false.
      this.material = { depthTest: true, opacity: 1, transparent: false };
      // f.faceText's: which face of its parent's box it sits on.
      this._face = null;
    }
  }
  SpriteText.prototype.isSpriteText = true;

  const srgbToLinear = v => (!(v > 0) ? 0 : v >= 1 ? 1 : v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4));
  const PALETTE = /^(blue|green|red|cyan|pink|violet|orange|yellow|ink|muted|faint|edge|line|bg|card|raised)(-(50|[1-9]00|950|soft))?(\/\d+(\.\d+)?)?$/;
  // CSS's names for colours agents write from habit, as sRGB: each lands on the palette's nearest (the palette's own eight hue names are read as the palette's).
  const CSS = { white: [1, 1, 1], black: [0, 0, 0], gray: [0.5, 0.5, 0.5], grey: [0.5, 0.5, 0.5], silver: [0.75, 0.75, 0.75], lightgray: [0.83, 0.83, 0.83], lightgrey: [0.83, 0.83, 0.83], darkgray: [0.66, 0.66, 0.66], darkgrey: [0.66, 0.66, 0.66], dimgray: [0.41, 0.41, 0.41],
    crimson: [0.86, 0.08, 0.24], tomato: [1, 0.39, 0.28], coral: [1, 0.5, 0.31], salmon: [0.98, 0.5, 0.45], maroon: [0.5, 0, 0], darkred: [0.55, 0, 0], orangered: [1, 0.27, 0], gold: [1, 0.84, 0], khaki: [0.94, 0.9, 0.55], brown: [0.65, 0.16, 0.16], tan: [0.82, 0.71, 0.55],
    lime: [0, 1, 0], olive: [0.5, 0.5, 0], darkgreen: [0, 0.39, 0], lightgreen: [0.56, 0.93, 0.56], seagreen: [0.18, 0.55, 0.34], teal: [0, 0.5, 0.5], aqua: [0, 1, 1], turquoise: [0.25, 0.88, 0.82], skyblue: [0.53, 0.81, 0.92], lightblue: [0.68, 0.85, 0.9],
    navy: [0, 0, 0.5], darkblue: [0, 0, 0.55], royalblue: [0.25, 0.41, 0.88], steelblue: [0.27, 0.51, 0.71], dodgerblue: [0.12, 0.56, 1], purple: [0.5, 0, 0.5], indigo: [0.29, 0, 0.51], magenta: [1, 0, 1], fuchsia: [1, 0, 1], hotpink: [1, 0.41, 0.71], orchid: [0.85, 0.44, 0.84] };
  const HUE_AT = { red: 0, orange: 27, yellow: 50, green: 135, cyan: 188, blue: 217, violet: 262, pink: 328 };
  function hueOf(r, g, b) {
    const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
    if (d === 0) return 0;
    const h = max === r ? (g - b) / d : max === g ? 2 + (b - r) / d : 4 + (r - g) / d;
    return (h * 60 + 360) % 360;
  }
  // The palette's colour nearest a colour from outside it: a hue by its angle, a grey by its lightness.
  function nearestName(r, g, b) {
    const max = Math.max(r, g, b), min = Math.min(r, g, b);
    if (max - min < 0.12) return max >= 0.75 ? 'ink' : max >= 0.45 ? 'muted' : max >= 0.2 ? 'faint' : 'edge';
    const h = hueOf(r, g, b);
    let best = 'blue', far = 999;
    for (const name in HUE_AT) { const d = Math.min(Math.abs(h - HUE_AT[name]), 360 - Math.abs(h - HUE_AT[name])); if (d < far) { far = d; best = name; } }
    return best;
  }
  // A colour written the web's way (#hex, rgb(), hsl(), a CSS name), as sRGB 0–1; null if it isn't one.
  function parseCss(text) {
    const v = String(text).trim().toLowerCase();
    let m;
    if ((m = /^#([0-9a-f]{3,8})$/.exec(v))) {
      const h = m[1].length <= 4 ? m[1].slice(0, 3).split('').map(x => x + x).join('') : m[1].slice(0, 6);
      if (h.length !== 6) return null;
      return [0, 2, 4].map(i => parseInt(h.slice(i, i + 2), 16) / 255);
    }
    if ((m = /^rgba?\(([^)]+)\)$/.exec(v))) {
      const c = m[1].split(/[\s,/]+/).filter(Boolean).slice(0, 3).map(x => (x.endsWith('%') ? parseFloat(x) / 100 : parseFloat(x) / 255));
      return c.length === 3 && c.every(isFinite) ? c : null;
    }
    if ((m = /^hsla?\(\s*([-\d.]+)(?:deg)?[\s,]+([\d.]+)%[\s,]+([\d.]+)%/.exec(v))) return hslToRgb(parseFloat(m[1]) / 360, parseFloat(m[2]) / 100, parseFloat(m[3]) / 100);
    return CSS[v] || null;
  }
  function hslToRgb(h, s, l) {
    h = ((h % 1) + 1) % 1; s = clamp(s, 0, 1); l = clamp(l, 0, 1);
    const q = l < 0.5 ? l * (1 + s) : l + s - l * s, p = 2 * l - q;
    const f = t => { t = ((t % 1) + 1) % 1; return t < 1 / 6 ? p + (q - p) * 6 * t : t < 1 / 2 ? q : t < 2 / 3 ? p + (q - p) * (2 / 3 - t) * 6 : p; };
    return [f(h + 1 / 3), f(h), f(h - 1 / 3)];
  }
  const toHex = (rgb, a) => '#' + [rgb[0], rgb[1], rgb[2]].concat(a == null || a >= 1 ? [] : [a]).map(v => Math.round(clamp(v, 0, 1) * 255).toString(16).padStart(2, '0')).join('');

  // Plotly's colour scales, for when the engine has no f.scale: samples of each, evenly spaced.
  const SCALES = {
    Viridis: ['#440154', '#482878', '#3e4989', '#31688e', '#26828e', '#1f9e89', '#35b779', '#6ece58', '#b5de2b', '#fde725'],
    Plasma: ['#0d0887', '#46039f', '#7201a8', '#9c179e', '#bd3786', '#d8576b', '#ed7953', '#fb9f3a', '#fdca26', '#f0f921'],
    Inferno: ['#000004', '#1b0c41', '#4a0c6b', '#781c6d', '#a52c60', '#cf4446', '#ed6925', '#fb9b06', '#f7d13d', '#fcffa4'],
    Magma: ['#000004', '#180f3d', '#440f76', '#721f81', '#9e2f7f', '#cd4071', '#f1605d', '#fd9668', '#feca8d', '#fcfdbf'],
    Cividis: ['#00224e', '#123570', '#3b496c', '#575d6d', '#707173', '#8a8678', '#a59c74', '#c3b369', '#e1cc55', '#fee838'],
    Turbo: ['#30123b', '#4145ab', '#4675ed', '#39a2fc', '#1bcfd4', '#24eca6', '#61fc6c', '#a4fc3b', '#d1e834', '#f3c63a', '#fe9b2d', '#f36315', '#d93806', '#b11901', '#7a0402'],
    Spectral: ['#9e0142', '#d53e4f', '#f46d43', '#fdae61', '#fee08b', '#ffffbf', '#e6f598', '#abdda4', '#66c2a5', '#3288bd', '#5e4fa2'],
    // These run between the page's own colours, so they read in any theme.
    Blues: ['bg', 'blue'], Greens: ['bg', 'green'], Reds: ['bg', 'red'], Greys: ['bg', 'ink'], RdBu: ['blue', 'bg', 'red'], PiYG: ['pink', 'bg', 'green'],
  };

  // ================= one figure's 3D =================

  const figures = new WeakMap();
  // Everything of a figure that needs its engine (`kit`): colours, materials, lights, helpers, and the f.* functions.
  function figure3d(f, kit) {
    let state = figures.get(kit);
    if (!state) { state = makeFigure3d(f, kit); figures.set(kit, state); }
    return state;
  }

  function makeFigure3d(f, kit) {
    const scaled = new Set();   // '#rrggbb' strings a scale gave: exact colours, not ones from outside the palette
    // A palette colour (or one a scale computed) as [r, g, b, a]; null if the engine doesn't know it.
    function paletteRgb(name) {
      let c = null;
      try { c = kit.rgb(name); } catch (e) { c = null; }
      if (!c || !(c.length >= 3)) return null;
      return [+c[0], +c[1], +c[2], c[3] == null ? 1 : +c[3]];
    }
    const fallback = () => paletteRgb('ink') || [0.9, 0.9, 0.9, 1];
    // What a colour as written means: { name } a palette colour (looked up again each frame, so a theme change shows),
    // { literal } one from outside the palette (drawn as its nearest palette colour), or { exact } numbers to use as they are.
    function readColour(v) {
      if (typeof v === 'number') { const h = Math.floor(v); const literal = [(h >> 16 & 255) / 255, (h >> 8 & 255) / 255, (h & 255) / 255]; return { name: nearestName(...literal), literal }; }
      if (typeof v !== 'string') return null;
      const s = v.trim();
      if (PALETTE.test(s)) return { name: s };
      if (scaled.has(s)) { const c = paletteRgb(s) || parseCss(s); return c ? { exact: [c[0], c[1], c[2]] } : null; }
      const literal = parseCss(s);
      return literal ? { name: nearestName(...literal), literal } : null;
    }

    // Three.js's Color. Its r, g, b are sRGB, 0–1: what the palette's colour is in the page's theme.
    class Color {
      constructor(r, g, b) {
        this.r = 1; this.g = 1; this.b = 1;
        this._name = null; this._literal = null; this._snap = false; this._alpha = 1;
        if (r !== undefined) this.set(r, g, b); else this._fromRead({ name: 'ink', literal: [1, 1, 1] }, 'ink');
      }
      _fromRead(read, written) {
        if (!read) {
          kit.problem(`"${written}" isn't a colour of the palette (blue, green, red, cyan, pink, violet, orange, yellow, their shades as blue-300, and ink, muted, faint, edge, line, bg, card, raised)`);
          read = { name: 'ink' };
        }
        this._name = read.name || null; this._literal = read.literal || null; this._snap = false;
        const c = read.exact || paletteRgb(read.name) || read.literal || fallback();
        this.r = c[0]; this.g = c[1]; this.b = c[2]; this._alpha = c[3] == null ? 1 : c[3];
        return this;
      }
      set(r, g, b) {
        if (g !== undefined && b !== undefined) return this.setRGB(r, g, b);
        if (r && r.isColor) return this.copy(r);
        if (typeof r === 'number' || typeof r === 'string') return this._fromRead(readColour(r), r);
        throw new Error(`A colour is a palette name ('blue', 'blue-300', 'muted'), a scale's colour or a THREE.Color, not ${describe(r)}`);
      }
      setHex(hex) { return this._fromRead(readColour(Math.floor(hex)), hex); }
      setStyle(style) { return this._fromRead(readColour(String(style)), style); }
      setColorName(name) { return this.setStyle(name); }
      // Numbers set directly are kept (so vertex colours built from them are those numbers); as a material's colour they land on the nearest hue.
      setRGB(r, g, b) { this.r = r; this.g = g; this.b = b; this._name = null; this._literal = [r, g, b]; this._snap = true; this._alpha = 1; return this; }
      setHSL(h, s, l) { const c = hslToRgb(h, s, l); return this.setRGB(c[0], c[1], c[2]); }
      setScalar(v) { return this.setRGB(v, v, v); }
      _numbers(r, g, b, snap) { this.r = r; this.g = g; this.b = b; this._name = null; this._literal = null; this._snap = snap; return this; }
      clone() { return new Color().copy(this); }
      copy(c) { this.r = c.r; this.g = c.g; this.b = c.b; this._name = c._name; this._literal = c._literal; this._snap = c._snap; this._alpha = c._alpha; return this; }
      lerp(c, t) { return this._numbers(this.r + (c.r - this.r) * t, this.g + (c.g - this.g) * t, this.b + (c.b - this.b) * t, this._snap || c._snap); }
      lerpColors(a, b, t) { return this._numbers(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, a._snap || b._snap); }
      multiplyScalar(s) { return this._numbers(this.r * s, this.g * s, this.b * s, this._snap); }
      multiply(c) { return this._numbers(this.r * c.r, this.g * c.g, this.b * c.b, this._snap || c._snap); }
      add(c) { return this._numbers(this.r + c.r, this.g + c.g, this.b + c.b, this._snap || c._snap); }
      getHSL(target = {}) {
        const max = Math.max(this.r, this.g, this.b), min = Math.min(this.r, this.g, this.b), l = (max + min) / 2, d = max - min;
        target.h = hueOf(this.r, this.g, this.b) / 360; target.s = d === 0 ? 0 : d / (l <= 0.5 ? max + min : 2 - max - min); target.l = l;
        return target;
      }
      offsetHSL(h, s, l) { const c = this.getHSL(), n = hslToRgb(c.h + h, c.s + s, c.l + l); return this._numbers(n[0], n[1], n[2], this._snap); }
      getHex() { return (Math.round(clamp(this.r, 0, 1) * 255) << 16) | (Math.round(clamp(this.g, 0, 1) * 255) << 8) | Math.round(clamp(this.b, 0, 1) * 255); }
      getHexString() { return this.getHex().toString(16).padStart(6, '0'); }
      getStyle() { return `rgb(${Math.round(this.r * 255)},${Math.round(this.g * 255)},${Math.round(this.b * 255)})`; }
      equals(c) { return c.r === this.r && c.g === this.g && c.b === this.b; }
      fromArray(a, o = 0) { return this.setRGB(a[o], a[o + 1], a[o + 2]); }
      toArray(a = [], o = 0) { a[o] = this.r; a[o + 1] = this.g; a[o + 2] = this.b; return a; }
      *[Symbol.iterator]() { yield this.r; yield this.g; yield this.b; }
      // As a surface's, line's or point's colour: [r, g, b, a] in the page's theme now.
      _surface() {
        if (this._name) return paletteRgb(this._name) || [this.r, this.g, this.b, this._alpha];
        if (this._snap) return paletteRgb(nearestName(this.r, this.g, this.b)) || [this.r, this.g, this.b, 1];
        return [this.r, this.g, this.b, this._alpha];
      }
      // As a light's colour: what was written (a white light is white in any theme).
      _light() { return this._literal || this._surface(); }
      // Written as white (or not written): under vertex colours, the base they multiply is white itself.
      _white() { return !!this._literal && Math.min(this._literal[0], this._literal[1], this._literal[2]) >= 0.9; }
    }
    Color.prototype.isColor = true;
    const asColor = v => (v && v.isColor ? v : new Color(v));

    // ---------- materials ----------
    // Options of Three.js's materials that change nothing here and are taken without a word (all lit materials are lit the same way).
    const QUIET = new Set(['metalness', 'roughness', 'shininess', 'specular', 'emissive', 'emissiveIntensity', 'fog', 'toneMapped', 'name', 'userData', 'dithering', 'envMapIntensity', 'reflectivity', 'refractionRatio',
      'clearcoat', 'clearcoatRoughness', 'ior', 'sheen', 'sheenRoughness', 'transmission', 'thickness', 'precision', 'polygonOffset', 'polygonOffsetFactor', 'polygonOffsetUnits', 'alphaTest', 'alphaToCoverage', 'premultipliedAlpha',
      'forceSinglePass', 'colorWrite', 'wireframeLinecap', 'wireframeLinejoin', 'linecap', 'linejoin', 'combine', 'shadowSide', 'needsUpdate']);
    const WHY = { map: 'textures aren\'t drawn', envMap: 'textures aren\'t drawn', normalMap: 'textures aren\'t drawn', bumpMap: 'textures aren\'t drawn', alphaMap: 'textures aren\'t drawn', aoMap: 'textures aren\'t drawn', lightMap: 'textures aren\'t drawn', emissiveMap: 'textures aren\'t drawn',
      roughnessMap: 'textures aren\'t drawn', metalnessMap: 'textures aren\'t drawn', displacementMap: 'textures aren\'t drawn', matcap: 'textures aren\'t drawn', gradientMap: 'textures aren\'t drawn',
      vertexShader: 'there are no custom shaders', fragmentShader: 'there are no custom shaders', uniforms: 'there are no custom shaders', onBeforeCompile: 'there are no custom shaders',
      blending: 'everything blends as THREE.NormalBlending', clippingPlanes: 'there are no clipping planes' };
    class Material {
      constructor(type, own, params) {
        this.type = type; this.name = '';
        this._color = new Color(); this._ignored = [];
        this.opacity = 1; this.transparent = false; this.visible = true; this.side = FrontSide;
        this.depthTest = true; this.depthWrite = true; this.vertexColors = false;
        Object.assign(this, own);
        if (params !== undefined) {
          if (params === null || typeof params !== 'object' || params.isColor) throw new Error(`new THREE.${type}({ color: 'blue', … }): the options are an object, not ${describe(params)}`);
          this.setValues(params);
        }
      }
      get color() { return this._color; }
      set color(v) { this._color.set(v); }
      get emissive() { return this._emissive || (this._emissive = new Color('bg')); }
      set emissive(v) {}
      setValues(params) {
        for (const [key, value] of Object.entries(params || {})) {
          if (value === undefined) continue;
          if (key === 'color') this.color = value;
          else if (key === 'blending') { if (value !== 1) this._ignored.push(key); }
          else if (key in this && key[0] !== '_') this[key] = value;
          else if (!QUIET.has(key)) this._ignored.push(key);
        }
        return this;
      }
      clone() { const m = new this.constructor(); for (const k of Object.keys(this)) if (k[0] !== '_') m[k] = this[k]; m._color.copy(this._color); m._ignored = this._ignored.slice(); return m; }
      copy(source) { for (const k of Object.keys(source)) if (k[0] !== '_') this[k] = source[k]; this._color.copy(source._color); return this; }
      set needsUpdate(v) {}
      dispose() {}
    }
    Material.prototype.isMaterial = true;
    const MESH = { wireframe: false, wireframeLinewidth: 1, flatShading: false };
    const material = (type, own, flag) => {
      const C = class extends Material { constructor(params) { super(type, own, params); } };
      Object.defineProperty(C, 'name', { value: type });
      C.prototype[flag] = true;
      return C;
    };
    const MeshStandardMaterial = material('MeshStandardMaterial', MESH, 'isMeshStandardMaterial');
    const MeshPhongMaterial = material('MeshPhongMaterial', MESH, 'isMeshPhongMaterial');
    const MeshLambertMaterial = material('MeshLambertMaterial', MESH, 'isMeshLambertMaterial');
    const MeshBasicMaterial = material('MeshBasicMaterial', MESH, 'isMeshBasicMaterial');
    const MeshNormalMaterial = material('MeshNormalMaterial', MESH, 'isMeshNormalMaterial');
    const LineBasicMaterial = material('LineBasicMaterial', { linewidth: 1 }, 'isLineBasicMaterial');
    const LineDashedMaterial = material('LineDashedMaterial', { linewidth: 1, dashSize: 3, gapSize: 1, scale: 1 }, 'isLineDashedMaterial');
    const PointsMaterial = material('PointsMaterial', { size: 1, sizeAttenuation: true }, 'isPointsMaterial');

    // ---------- lights ----------
    class Light extends Object3D {
      constructor(color = 0xffffff, intensity = 1) { super(); this.type = 'Light'; this._color = asColor(color); this.intensity = intensity; }
      get color() { return this._color; } set color(v) { this._color.set(v); }
      copy(source, recursive) { super.copy(source, recursive); if (source._color) this._color.copy(source._color); if (source._ground && this._ground) this._ground.copy(source._ground); if (source.intensity !== undefined) this.intensity = source.intensity; return this; }
      // Shadows aren't drawn; code that tunes them still runs.
      get shadow() { return this._shadowParts || (this._shadowParts = { mapSize: new Vector2(512, 512), camera: new OrthographicCamera(), bias: 0, normalBias: 0, radius: 1 }); }
    }
    Light.prototype.isLight = true;
    class AmbientLight extends Light { constructor(color, intensity) { super(color, intensity); this.type = 'AmbientLight'; } }
    AmbientLight.prototype.isAmbientLight = true;
    // Shines from its position towards its target (the origin, unless moved), on everything alike.
    class DirectionalLight extends Light {
      constructor(color, intensity) { super(color, intensity); this.type = 'DirectionalLight'; this.position.set(0, 1, 0); this.target = new Object3D(); }
    }
    DirectionalLight.prototype.isDirectionalLight = true;
    class HemisphereLight extends Light {
      constructor(skyColor, groundColor = 0xffffff, intensity) { super(skyColor, intensity); this.type = 'HemisphereLight'; this._ground = asColor(groundColor); this.position.set(0, 1, 0); }
      get groundColor() { return this._ground; } set groundColor(v) { this._ground.set(v); }
    }
    HemisphereLight.prototype.isHemisphereLight = true;
    // Lights with a place aren't in the format; these are drawn as a DirectionalLight from where they sit, and f.render says so.
    class PointLight extends Light { constructor(color, intensity, distance = 0, decay = 2) { super(color, intensity); this.type = 'PointLight'; this.distance = distance; this.decay = decay; } }
    PointLight.prototype.isPositionalLight = true;
    class SpotLight extends Light {
      constructor(color, intensity, distance = 0, angle = Math.PI / 3, penumbra = 0, decay = 2) { super(color, intensity); this.type = 'SpotLight'; this.position.set(0, 1, 0); this.target = new Object3D(); this.distance = distance; this.angle = angle; this.penumbra = penumbra; this.decay = decay; }
    }
    SpotLight.prototype.isPositionalLight = true;

    // ---------- helpers ----------
    // Vertex colours from palette colours, kept in step with the theme (f.render repaints before each frame).
    function paint(object, colours) {
      const flat = [];
      for (const c of colours) { const rgb = c._surface(); flat.push(rgb[0], rgb[1], rgb[2]); }
      const old = object.geometry.attributes.color;
      if (old && old.array.length === flat.length && flat.every((v, i) => Math.abs(old.array[i] - v) < 1e-6)) return;
      object.geometry.setAttribute('color', new BufferAttribute(new Float32Array(flat), 3));
    }
    // The x, y and z axes from the origin: red, green and blue.
    class AxesHelper extends LineSegments {
      constructor(size = 1) {
        super(new BufferGeometry()._build([0, 0, 0, size, 0, 0, 0, 0, 0, 0, size, 0, 0, 0, 0, 0, 0, size], null, null), new LineBasicMaterial({ vertexColors: true, linewidth: 2 }));
        this.type = 'AxesHelper';
        this._colours = [new Color('red'), new Color('green'), new Color('blue')];
        this._paint();
      }
      setColors(x, y, z) { this._colours = [asColor(x), asColor(y), asColor(z)]; this._paint(); return this; }
      _paint() { const c = this._colours; paint(this, [c[0], c[0], c[1], c[1], c[2], c[2]]); }
      dispose() {}
    }
    // A grid in the plane y = 0: `size` across, in `divisions` cells; the centre lines in the first colour.
    class GridHelper extends LineSegments {
      constructor(size = 10, divisions = 10, color1 = 'faint', color2 = 'line') {
        const n = whole(divisions, 10, 1), half = size / 2, positions = [];
        for (let i = 0; i <= n; i++) { const k = -half + size * i / n; positions.push(-half, 0, k, half, 0, k, k, 0, -half, k, 0, half); }
        super(new BufferGeometry()._build(positions, null, null), new LineBasicMaterial({ vertexColors: true }));
        this.type = 'GridHelper';
        this._divisions = n; this._colours = [asColor(color1), asColor(color2)];
        this._paint();
      }
      _paint() {
        const out = [], n = this._divisions;
        for (let i = 0; i <= n; i++) { const c = this._colours[i === n / 2 ? 0 : 1]; out.push(c, c, c, c); }
        paint(this, out);
      }
      dispose() {}
    }
    // An arrow from `origin` along `dir` (a unit vector).
    class ArrowHelper extends Object3D {
      constructor(dir = new Vector3(0, 0, 1), origin = new Vector3(), length = 1, color = 'yellow', headLength = length * 0.2, headWidth = headLength * 0.2) {
        super(); this.type = 'ArrowHelper';
        this.position.copy(vec3(origin, 'origin'));
        this.line = new Line(new BufferGeometry()._build([0, 0, 0, 0, 1, 0], null, null), new LineBasicMaterial({ color, linewidth: 1.5 }));
        const cone = new CylinderGeometry(0, 0.5, 1, 12, 1);
        cone.translate(0, -0.5, 0);
        this.cone = new Mesh(cone, new MeshBasicMaterial({ color }));
        this.add(this.line, this.cone);
        this.setDirection(vec3(dir, 'dir'));
        this.setLength(length, headLength, headWidth);
      }
      setDirection(dir) {
        if (dir.y > 0.99999) this.quaternion.set(0, 0, 0, 1);
        else if (dir.y < -0.99999) this.quaternion.set(1, 0, 0, 0);
        else this.quaternion.setFromAxisAngle(new Vector3(dir.z, 0, -dir.x).normalize(), Math.acos(dir.y));
        return this;
      }
      setLength(length, headLength = length * 0.2, headWidth = headLength * 0.2) {
        this.line.scale.set(1, Math.max(0.0001, length - headLength), 1);
        this.cone.scale.set(headWidth, headLength, headWidth);
        this.cone.position.y = length;
        return this;
      }
      setColor(color) { this.line.material.color = color; this.cone.material.color = color; return this; }
      dispose() {}
    }
    // The twelve edges of a THREE.Box3.
    class Box3Helper extends LineSegments {
      constructor(box, color = 'yellow') {
        if (!box || !box.isBox3) throw new Error('new THREE.Box3Helper(box, color): box is a THREE.Box3 (new THREE.Box3().setFromObject(mesh))');
        const g = new BufferGeometry()._build([1, 1, 1, -1, 1, 1, -1, -1, 1, 1, -1, 1, 1, 1, -1, -1, 1, -1, -1, -1, -1, 1, -1, -1], null, [0, 1, 1, 2, 2, 3, 3, 0, 4, 5, 5, 6, 6, 7, 7, 4, 0, 4, 1, 5, 2, 6, 3, 7]);
        super(g, new LineBasicMaterial({ color }));
        this.type = 'Box3Helper'; this.box = box;
      }
      updateMatrixWorld() {
        if (!this.box.isEmpty()) { this.box.getCenter(this.position); this.box.getSize(this.scale).multiplyScalar(0.5); }
        super.updateMatrixWorld();
      }
      dispose() {}
    }

    // ---------- the THREE an author gets ----------
    const api = {
      Object3D, Scene, Group, Mesh, Line, LineSegments, LineLoop, Points, SpriteText,
      PerspectiveCamera, OrthographicCamera,
      BufferGeometry, BufferAttribute, Float32BufferAttribute, Uint16BufferAttribute, Uint32BufferAttribute,
      BoxGeometry, SphereGeometry, CylinderGeometry, ConeGeometry, PlaneGeometry, CircleGeometry, RingGeometry, TorusGeometry,
      TetrahedronGeometry, OctahedronGeometry, IcosahedronGeometry, DodecahedronGeometry, TubeGeometry, ParametricGeometry, EdgesGeometry,
      MeshStandardMaterial, MeshPhongMaterial, MeshLambertMaterial, MeshBasicMaterial, MeshNormalMaterial, LineBasicMaterial, LineDashedMaterial, PointsMaterial,
      AmbientLight, DirectionalLight, HemisphereLight, PointLight, SpotLight,
      ArrowHelper, AxesHelper, GridHelper, Box3Helper,
      Vector3, Vector2, Matrix4, Quaternion, Euler, Color, Box3, Sphere, Plane, MathUtils,
      Curve, CatmullRomCurve3, LineCurve3, QuadraticBezierCurve3, CubicBezierCurve3,
      FrontSide, BackSide, DoubleSide, NormalBlending: 1, AdditiveBlending: 2,
    };
    // What agents reach for that isn't here, and what to write instead.
    const INSTEAD = [
      [/^(Sprite|SpriteMaterial|CanvasTexture|CSS2DObject|CSS2DRenderer|CSS3DObject|CSS3DRenderer|CSS3DSprite|TextGeometry|FontLoader|Font|TextSprite|Text)$/, 'text in a scene is written without a canvas, a font file or the DOM: new THREE.SpriteText(text, textHeight, color) is three-spritetext\'s sprite (add it to an object and it moves with it, hidden behind what is in front), f.faceText(mesh, text) puts a value on a mesh\'s face, and f.label3d(point, text) is a 2D label at a point'],
      [/Texture|Loader/, 'the format\'s 3D has no textures or loaders: colour with a material\'s color or vertex colours, and write on a mesh with f.faceText(mesh, text)'],
      [/^(WebGLRenderer|WebGL\w*|Renderer)$/, 'there is no renderer to make: f.render(scene, camera) draws the scene into the figure'],
      [/^(OrbitControls|TrackballControls|ArcballControls|FlyControls)$/, 'f.orbit(camera, { target }) is OrbitControls: drag turns, a pinch or ⌘-wheel zooms (zoom: \'wheel\' for the plain wheel)'],
      [/^(Clock|AnimationMixer|AnimationClip)$/, 'time comes from the figure: f.play, f.every or a tween (f.to), with the scene drawn in the figure\'s draw function'],
      [/^Raycaster$/, 'f.unproject(x, y, camera, plane) gives the 3D point under a 2D one, and f.project(point, camera) the 2D place of a 3D point'],
      [/^(ShaderMaterial|RawShaderMaterial)$/, 'there are no custom shaders: the materials are MeshStandardMaterial, MeshPhongMaterial, MeshLambertMaterial (lit), MeshBasicMaterial (unlit) and MeshNormalMaterial'],
      [/^Mesh\w+Material$/, 'the mesh materials are MeshStandardMaterial, MeshPhongMaterial, MeshLambertMaterial (all lit the same way), MeshBasicMaterial (unlit) and MeshNormalMaterial'],
      [/Light(Helper)?$/, 'the lights are AmbientLight, DirectionalLight and HemisphereLight (PointLight and SpotLight are drawn as directional ones)'],
      [/Shadow|^(Fog|FogExp2)$/, 'shadows cast by objects and fog aren\'t drawn'],
      [/^(ExtrudeGeometry|ShapeGeometry|LatheGeometry|CapsuleGeometry|TorusKnotGeometry|WireframeGeometry|Shape|Path)$/, 'build it from the geometries there are, from ParametricGeometry((u, v, target) => …), or from a BufferGeometry with your own positions'],
      [/^(InstancedMesh|SkinnedMesh|Bone|Skeleton|LOD)$/, 'there are no instanced or skinned meshes: add one Mesh per copy (they can share a geometry and a material)'],
      [/^(EffectComposer|\w+Pass)$/, 'there is no post-processing'],
      [/^(Spherical|Cylindrical)$/, 'new THREE.Vector3().setFromSphericalCoords(radius, phi, theta) and setFromCylindricalCoords place a point by angles'],
      [/^Matrix3$/, 'THREE.Matrix4 is the matrix here'],
      [/^Vector4$/, 'the vectors are Vector3 and Vector2'],
      [/ColorSpace$|Encoding$|ToneMapping$/, 'colours are the page\'s palette and are drawn as written: there is nothing to set'],
    ];
    const NAMES = Object.keys(api).filter(k => /^[A-Z]/.test(k) && typeof api[k] !== 'number').join(', ');
    const THREE = new Proxy(api, {
      get(target, key) {
        if (typeof key !== 'string' || key in target) return target[key];
        // Not errors: how JavaScript itself looks at an object.
        if (key === 'then' || key === 'toJSON' || key === 'constructor' || key === 'prototype' || key === 'default') return undefined;
        const hint = INSTEAD.find(([pattern]) => pattern.test(key));
        throw new Error(`THREE.${key} isn't in the format's 3D${hint ? ': ' + hint[1] : ''}. THREE has: ${NAMES} (visual_format topic "3d")`);
      },
    });

    // ---------- geometry buffers ----------
    const bufferIds = new Map();   // a buffer's content → its id, so geometry made again each draw keeps its id
    const live = new Map();        // a buffer's id → the render that last used it
    const contentOf = new Map();   // a buffer's id → its content's key
    const views = new Map();       // what each view last drew (its shape): those buffers are on the screen
    let renders = 0;
    // Buffers nothing draws any more are given back to the engine (where it takes them back), so a geometry
    // that changes every frame doesn't pile up. Not at once: a host may still be drawing the frame before.
    function sweep(view, shape) {
      views.delete(view);
      views.set(view, shape);
      if (views.size > 64) views.delete(views.keys().next().value);
      renders++;
      if (typeof kit.release !== 'function' || renders % 4) return;
      const shown = new Set();
      for (const s of views.values()) for (const o of s.objects) shown.add(o.geometry);
      const grace = 8 + 4 * views.size;
      for (const [id, at] of live) {
        if (shown.has(id)) live.set(id, renders);
        else if (renders - at > grace) { live.delete(id); bufferIds.delete(contentOf.get(id)); contentOf.delete(id); kit.release(id); }
      }
    }
    const words = new Float32Array(1), bits = new Uint32Array(words.buffer);
    function contentKey(data) {
      let h1 = 0x811c9dc5, h2 = 0x9e3779b9, lengths = '';
      for (const name of ['positions', 'indices', 'normals', 'colors']) {
        const a = data[name];
        lengths += (a ? a.length : -1) + ',';
        if (!a) continue;
        for (let i = 0; i < a.length; i++) {
          words[0] = a[i];
          const k = bits[0];
          h1 = Math.imul(h1 ^ k, 16777619);
          h2 = Math.imul(h2 + k, 0x85ebca6b); h2 ^= h2 >>> 13;
        }
      }
      return lengths + (h1 >>> 0) + ',' + (h2 >>> 0);
    }
    const triples = (attribute, count) => {
      const out = new Array(count * 3), a = attribute.array, size = attribute.itemSize;
      for (let i = 0; i < count; i++) for (let k = 0; k < 3; k++) out[i * 3 + k] = k < size ? +a[i * size + k] : 0;
      return out;
    };
    // The id of a geometry's buffer: a new one only when its data changed (setAttribute, setIndex, needsUpdate).
    function bufferOf(geometry, loop) {
      const at = geometry.attributes, pos = at.position;
      const stamp = `${geometry.version}:${pos.version}:${at.normal ? at.normal.version : '-'}:${at.color ? at.color.version : '-'}:${geometry.index ? geometry.index.version : '-'}`;
      const slot = loop ? '_loopBuffer' : '_buffer', kept = geometry[slot];
      if (kept && kept.stamp === stamp && kept.kit === kit && live.has(kept.id)) { live.set(kept.id, renders); return kept.id; }
      const count = pos.count;
      const data = {
        positions: triples(pos, count),
        indices: geometry.index ? Array.from(geometry.index.array, Number) : null,
        normals: at.normal && at.normal.count === count ? triples(at.normal, count) : null,
        colors: at.color && at.color.count === count ? triples(at.color, count) : null,
      };
      if (loop) {
        // A LineLoop is its line and one more segment, back to the start.
        if (!data.indices) { data.indices = []; for (let i = 0; i < count; i++) data.indices.push(i); }
        if (data.indices.length) data.indices.push(data.indices[0]);
      }
      const key = contentKey(data);
      let id = bufferIds.get(key);
      if (id === undefined) {
        id = kit.buffer(data);
        bufferIds.set(key, id);
        contentOf.set(id, key);
        if (bufferIds.size > 512) bufferIds.delete(bufferIds.keys().next().value);
      }
      live.set(id, renders);
      Object.defineProperty(geometry, slot, { value: { stamp, id, kit }, writable: true, configurable: true, enumerable: false });
      return id;
    }

    // ---------- a scene as the frame's shape ----------
    const defaults = { mesh: null, line: null, points: null };
    const SIDES = ['front', 'back', 'double'];
    const lin = c => [srgbToLinear(c[0]), srgbToLinear(c[1]), srgbToLinear(c[2])];
    const elements = m => Array.from(m.elements);
    // The default light when a scene has none: a little from everywhere, and one from the viewer's upper left,
    // turning with the camera so a box always shows three different faces.
    const DEFAULT_AMBIENT = 0.3, DEFAULT_KEY = 0.85, DEFAULT_FROM = [-0.45, 0.75, 0.5];
    // Light past this is scaled back, whatever a scene's intensities (Three.js's own have meant different things over its versions).
    const MAX_LIGHT = 1.25;

    function flatten(scene, camera, rect, options, report) {
      report = report || (() => {});
      if (camera._auto) {
        // A camera f.three made keeps the shape of what it draws into.
        const aspect = rect.w / rect.h || 1;
        if (camera.isPerspectiveCamera) { if (camera.aspect !== aspect) { camera.aspect = aspect; camera.updateProjectionMatrix(); } }
        else if (camera._height) { camera.top = camera._height / 2; camera.bottom = -camera.top; camera.right = camera.top * aspect; camera.left = -camera.right; camera.updateProjectionMatrix(); }
      }
      scene.updateMatrixWorld();
      camera.updateWorldMatrix(true, false);
      const ambient = [0, 0, 0], sky = [0, 0, 0], ground = [0, 0, 0], lights = [], objects = [];
      let hemisphere = false, anyLight = false, shadows = false;
      const here = new Vector3(), there = new Vector3();
      scene.traverseVisible(o => {
        if (o._shadow) shadows = true;
        if (o._paint) o._paint();
        if (o.isLight) {
          anyLight = true;
          const k = isNum(o.intensity) ? Math.max(0, o.intensity) : 1, c = lin(o.color._light());
          if (o.isAmbientLight) for (let i = 0; i < 3; i++) ambient[i] += c[i] * k;
          else if (o.isHemisphereLight) {
            hemisphere = true;
            const g = lin(o.groundColor._light());
            for (let i = 0; i < 3; i++) { sky[i] += c[i] * k; ground[i] += g[i] * k; }
          } else {
            if (o.isPositionalLight) report(`${o.type} is drawn as a DirectionalLight shining from its position: the lights are AmbientLight, DirectionalLight and HemisphereLight`);
            here.setFromMatrixPosition(o.matrixWorld);
            if (o.target) { if (!o.target.parent) o.target.updateMatrixWorld(); there.setFromMatrixPosition(o.target.matrixWorld); } else there.set(0, 0, 0);
            const d = here.clone().sub(there);
            if (d.lengthSq() === 0) d.set(0, 1, 0);
            d.normalize();
            lights.push({ direction: [d.x, d.y, d.z], color: [c[0] * k, c[1] * k, c[2] * k] });
          }
          return;
        }
        const kind = o.isMesh ? 'mesh' : o.isPoints ? 'points' : o.isLineSegments ? 'segments' : o.isLine ? 'lines' : null;
        if (!kind) return;
        const g = o.geometry;
        if (!g || !g.isBufferGeometry || !g.attributes.position || g.attributes.position.count === 0) return;
        let m = o.material;
        if (Array.isArray(m)) { report(`${o.type}: one material per object is drawn (the first of the ${m.length} given)`); m = m[0]; }
        if (m == null) {
          const slot = o.isMesh ? 'mesh' : o.isPoints ? 'points' : 'line';
          m = defaults[slot] || (defaults[slot] = o.isMesh ? new MeshBasicMaterial() : o.isPoints ? new PointsMaterial() : new LineBasicMaterial());
        }
        if (!m.isMaterial) throw new Error(`${o.type}.material is a THREE material (MeshStandardMaterial, MeshBasicMaterial, LineBasicMaterial, PointsMaterial, …), not ${describe(m)}`);
        if (m.visible === false) return;
        for (const key of m._ignored) report(`${m.type}.${key} is ignored: ${WHY[key] || 'the format\'s materials have color, opacity, transparent, wireframe, side, flatShading, vertexColors, linewidth, size, depthTest and depthWrite'}`);
        const vertexColors = !!m.vertexColors && !!g.attributes.color;
        const c = vertexColors && m._color._white() ? [1, 1, 1, 1] : m._color._surface();
        const lit = o.isMesh && (m.isMeshStandardMaterial || m.isMeshPhongMaterial || m.isMeshLambertMaterial);
        const dashed = !o.isMesh && m.isLineDashedMaterial && m.dashSize > 0;
        const scale = dashed && m.scale > 0 ? m.scale : 1;
        // Its place in the frame's list (a label inside it names it: the mesh doesn't hide its own label).
        o._at = objects.length;
        objects.push({
          geometry: bufferOf(g, !!o.isLineLoop), kind, matrix: elements(o.matrixWorld),
          color: [c[0], c[1], c[2]], opacity: clamp((m.transparent ? (isNum(m.opacity) ? m.opacity : 1) : 1) * (c[3] == null ? 1 : c[3]), 0, 1),
          lit: !!lit, flat: !!m.flatShading, normalColors: !!(o.isMesh && m.isMeshNormalMaterial), vertexColors,
          side: SIDES[m.side] || 'front', wireframe: !!(o.isMesh && m.wireframe),
          width: o.isMesh ? (isNum(m.wireframeLinewidth) ? m.wireframeLinewidth : 1) : isNum(m.linewidth) ? m.linewidth : 1,
          size: isNum(m.size) ? m.size : 1, sizeAttenuation: m.sizeAttenuation !== false,
          dash: dashed ? [m.dashSize / scale, Math.max(0, m.gapSize) / scale] : null,
          depthTest: m.depthTest !== false, depthWrite: m.depthWrite !== false, order: isNum(o.renderOrder) ? o.renderOrder : 0,
        });
      });
      if (shadows) report('castShadow and receiveShadow are ignored: shadows cast by objects aren\'t drawn');
      if (!anyLight) {
        for (let i = 0; i < 3; i++) ambient[i] = DEFAULT_AMBIENT;
        const d = new Vector3(DEFAULT_FROM[0], DEFAULT_FROM[1], DEFAULT_FROM[2]).transformDirection(camera.matrixWorld);
        lights.push({ direction: [d.x, d.y, d.z], color: [DEFAULT_KEY, DEFAULT_KEY, DEFAULT_KEY] });
      }
      // Sky and ground each take the ambient light too: ambient light is the same from every side.
      const up = hemisphere ? [ambient[0] + sky[0], ambient[1] + sky[1], ambient[2] + sky[2]] : ambient;
      const down = hemisphere ? [ambient[0] + ground[0], ambient[1] + ground[1], ambient[2] + ground[2]] : null;
      const lum = c => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
      const total = (down ? (lum(up) + lum(down)) / 2 : lum(up)) + lights.reduce((s, l) => s + lum(l.color), 0);
      if (total > MAX_LIGHT) {
        const k = MAX_LIGHT / total;
        for (let i = 0; i < 3; i++) { up[i] *= k; if (down) down[i] *= k; }
        for (const l of lights) l.color = l.color.map(v => v * k);
      }
      let background = null;
      const back = options.background !== undefined ? options.background : scene.background;
      if (back != null) {
        const colour = asColor(back);
        if (colour._literal) report(`A background from outside the palette is ignored (the page shows through): give a palette colour, as 'bg', 'card' or 'raised'`);
        else { const b = colour._surface(); background = toHex(b, b[3]).length === 7 ? toHex(b) + 'ff' : toHex(b, b[3]); }
      }
      // Where the camera is and what it looks at, in words a report can use (hosts draw from `view` and `projection`).
      const eye = here.setFromMatrixPosition(camera.matrixWorld), at = camera._orbit ? camera._orbit.target : camera._target || null;
      const round = v => +(+v).toFixed(3);
      const about = { position: [round(eye.x), round(eye.y), round(eye.z)], target: at ? [round(at.x), round(at.y), round(at.z)] : null, orthographic: !!camera.isOrthographicCamera };
      return { x: rect.x, y: rect.y, w: rect.w, h: rect.h, view: elements(camera.matrixWorldInverse), projection: elements(camera.projectionMatrix), background, ambient: up, ground: down, lights, objects, camera: about };
    }

    // ---------- f.three, f.render, f.orbit ----------
    const num = (v, d) => (isNum(v) ? v : d);
    const cameraCheck = (camera, call) => { if (!camera || !camera.isCamera) throw new Error(`${call}: camera is a THREE.PerspectiveCamera or THREE.OrthographicCamera (f.three gives one)`); };
    const wholeRect = () => ({ x: 0, y: 0, w: f.width, h: f.height });
    // After a handler moved a camera: what was drawn with it follows, even in a figure with no draw function.
    // Such a figure's shapes stay placed, so they are changed in place and the frame the engine gives next carries them
    // (the frame of the event that moved the camera; kit.redraw asks for one where there is no event).
    // A figure with a draw function draws again after the handler (and each animation frame), and that draw renders the
    // scene anew: following here too would lay the scene and its text out twice for every move of a drag.
    function refresh(camera) {
      if (typeof kit.draws === 'function' && kit.draws()) return;
      if (camera._views) for (const again of camera._views.values()) again();
    }
    // The cameras that have drawn: a theme change in a figure with no draw function colours their scenes again.
    const cameras = new Set();
    let watching = false;
    function watch(camera) {
      cameras.add(camera);
      if (cameras.size > 32) cameras.delete(cameras.values().next().value);
      if (watching || typeof kit.recolour !== 'function') return;
      watching = true;
      kit.recolour(() => { for (const c of cameras) refresh(c); });
    }
    // How an orbit's zoom is asked for: 'pinch' (a pinch or ⌘-wheel; a plain wheel scrolls the page) unless the page chose the plain wheel.
    function zoomHandlers(orbit, shape, handlers) {
      handlers.wheel = orbit._wheel;
      if (orbit._zoomWith !== 'wheel') shape.wheelMode = 'pinch';
    }

    function three(o) {
      o = o || {};
      for (const k of Object.keys(o)) if (!['fov', 'position', 'lookAt', 'near', 'far', 'orthographic', 'fit'].includes(k)) kit.problem(`f.three: "${k}" isn't an option (fov, position, lookAt, near, far, orthographic, fit)`);
      const aspect = f.width / f.height || 1, fov = num(o.fov, 45), near = num(o.near, 0.1), far = num(o.far, 1000);
      const position = vec3(o.position || [4, 3, 5], 'position'), target = vec3(o.lookAt || [0, 0, 0], 'lookAt');
      let camera;
      if (o.orthographic) {
        // As much of the scene as the perspective camera would show at its target (or `orthographic` units, top to bottom).
        const height = isNum(o.orthographic) && o.orthographic !== true ? o.orthographic : 2 * position.distanceTo(target) * Math.tan(fov * DEG / 2);
        camera = new OrthographicCamera(-height * aspect / 2, height * aspect / 2, height / 2, -height / 2, near, far);
        camera._height = height;
      } else camera = new PerspectiveCamera(fov, aspect, near, far);
      camera._auto = true;
      camera.position.copy(position);
      camera.lookAt(target);
      camera._target = target.clone();
      // `fit`: every render frames what the scene holds (f.fit), easing there when it changes.
      if (o.fit) camera._fit = { margin: o.fit === true ? FIT_MARGIN : num(o.fit.margin, FIT_MARGIN), at: null, want: null, stop: null, from: null };
      return { THREE, scene: new Scene(), camera };
    }

    function render(scene, camera, o) {
      o = o || {};
      if (!scene || !scene.isObject3D) throw new Error('f.render(scene, camera): scene is a THREE.Scene (f.three gives one)');
      cameraCheck(camera, 'f.render(scene, camera)');
      const x = num(o.x, 0), y = num(o.y, 0);
      const rect = { x, y, w: num(o.width, f.width - x), h: num(o.height, f.height - y) };
      if (!(rect.w > 0 && rect.h > 0)) throw new Error('f.render: width and height are positive (the drawing\'s size by default)');
      const seen = new Set();
      camera._rect = rect;
      if (camera._fit) autoFit(scene, camera);
      const shape = Object.assign({ k: 'scene3d' }, flatten(scene, camera, rect, o, text => { if (!seen.has(text)) { seen.add(text); kit.problem(text); } }));
      // Named, so the labels drawn over it can say which scene hides them (a group's `probe`).
      shape.id = 's' + sceneSerial++;
      camera._shape = shape; camera._scene = scene;
      const handlers = {}, orbit = camera._orbit;
      if (orbit && orbit.enabled) {
        if (orbit.enableRotate) { handlers.drag = orbit._drag; handlers.grab = orbit._grab; }
        if (orbit.enableZoom) zoomHandlers(orbit, shape, handlers);
      }
      // The page's own handlers, as any shape's: its wheel is an ordinary one (every wheel over the scene is its).
      for (const k of ['drag', 'click', 'hover', 'wheel']) if (typeof o[k] === 'function') { handlers[k] = o[k]; if (k === 'drag') delete handlers.grab; if (k === 'wheel') delete shape.wheelMode; }
      kit.place(shape, handlers);
      // The scene's text (SpriteText, f.faceText), over its picture and under what the page draws next.
      const texts = sprites(scene, camera, shape), overlay = texts.any ? { k: 'group', matrix: null, opacity: null, clip: null, children: texts.shapes } : null;
      if (overlay) kit.place(overlay);
      watch(camera);
      if (!camera._views) camera._views = new Map();
      const view = `${scene.id}:${rect.x},${rect.y},${rect.w},${rect.h}`;
      camera._views.set(view, () => { Object.assign(shape, flatten(scene, camera, rect, o, null)); if (overlay) overlay.children = sprites(scene, camera, shape).shapes; });
      if (camera._views.size > 8) camera._views.delete(camera._views.keys().next().value);
      sweep(`${camera.id}:${view}`, shape);
      return shape;
    }

    // Three.js's OrbitControls: dragging turns the camera about its target; zooming moves it nearer or farther.
    // A scene must not swallow the page's scroll, so by default a pinch (or ⌘-wheel) zooms and a plain wheel
    // scrolls the page; `zoom: 'wheel'` gives the plain wheel to the scene, as OrbitControls has it; `zoom: false` is none.
    function orbit(camera, o) {
      cameraCheck(camera, 'f.orbit(camera)');
      if (camera._orbit) return camera._orbit;
      o = o || {};
      for (const k of Object.keys(o)) if (!['target', 'zoom', 'rotate', 'autoRotate', 'autoRotateSpeed', 'minDistance', 'maxDistance', 'minPolarAngle', 'maxPolarAngle', 'minAzimuthAngle', 'maxAzimuthAngle', 'minZoom', 'maxZoom', 'rotateSpeed', 'zoomSpeed'].includes(k)) kit.problem(`f.orbit: "${k}" isn't an option (target, zoom, autoRotate, minDistance, maxDistance, minPolarAngle, maxPolarAngle, rotateSpeed, zoomSpeed)`);
      if (o.zoom != null && ![true, false, 'wheel', 'pinch'].includes(o.zoom)) kit.problem(`f.orbit: zoom is 'pinch' (the default: a pinch or ⌘-wheel zooms, a plain wheel scrolls the page), 'wheel' (a plain wheel zooms) or false, not ${describe(o.zoom)}`);
      const listeners = [];
      let last = null, stop = null, spinning = false;
      const c = {
        object: camera,
        target: vec3(o.target || camera._target || [0, 0, 0], 'target').clone(),
        // (A camera that keeps its scene framed, f.three({ fit: true }), sets its own distance: nothing to zoom.)
        enabled: true, enableRotate: o.rotate !== false, enableZoom: o.zoom !== false && !camera._fit, enablePan: false, enableDamping: false, dampingFactor: 0.05,
        rotateSpeed: num(o.rotateSpeed, 1), zoomSpeed: num(o.zoomSpeed, 1),
        minDistance: num(o.minDistance, 0), maxDistance: num(o.maxDistance, Infinity), minZoom: num(o.minZoom, 0), maxZoom: num(o.maxZoom, Infinity),
        minPolarAngle: num(o.minPolarAngle, 0), maxPolarAngle: num(o.maxPolarAngle, Math.PI), minAzimuthAngle: num(o.minAzimuthAngle, -Infinity), maxAzimuthAngle: num(o.maxAzimuthAngle, Infinity),
        autoRotateSpeed: num(o.autoRotateSpeed, 2),
        get autoRotate() { return spinning; },
        set autoRotate(v) { v = !!v; if (v === spinning) return; spinning = v; if (v) spin(); else if (stop) { stop(); stop = null; } },
        getDistance: () => camera.position.distanceTo(c.target),
        getPolarAngle: () => spherical().phi,
        getAzimuthalAngle: () => spherical().theta,
        // Turns by angles (radians) and scales the distance, within the limits; then the camera looks at the target.
        turn(dTheta, dPhi, scale) {
          const s = spherical();
          s.theta = clamp(s.theta + (dTheta || 0), c.minAzimuthAngle, c.maxAzimuthAngle);
          // Never over the pole: the camera would flip.
          s.phi = clamp(clamp(s.phi + (dPhi || 0), c.minPolarAngle, c.maxPolarAngle), 1e-6, Math.PI - 1e-6);
          if (scale && scale !== 1) {
            if (camera.isOrthographicCamera) { camera.zoom = clamp(camera.zoom / scale, Math.max(c.minZoom, 1e-6), c.maxZoom); camera.updateProjectionMatrix(); }
            else s.radius = clamp(s.radius * scale, Math.max(c.minDistance, 1e-6), c.maxDistance);
          }
          const offset = new Vector3().setFromSphericalCoords(s.radius, s.phi, s.theta).applyQuaternion(s.back);
          camera.position.copy(c.target).add(offset);
          camera.lookAt(c.target);
          for (const fn of listeners) fn({ type: 'change', target: c });
          return c;
        },
        update: () => { c.turn(0, 0, 1); return false; },
        reset() { camera.position.copy(home.position); c.target.copy(home.target); camera.zoom = home.zoom; if (camera.updateProjectionMatrix) camera.updateProjectionMatrix(); return c.turn(0, 0, 1); },
        saveState() { home.position.copy(camera.position); home.target.copy(c.target); home.zoom = camera.zoom; },
        addEventListener(type, fn) { if (type === 'change' && typeof fn === 'function') listeners.push(fn); },
        removeEventListener(type, fn) { const i = listeners.indexOf(fn); if (i >= 0) listeners.splice(i, 1); },
        dispose() { c.autoRotate = false; },
      };
      const home = { position: camera.position.clone(), target: c.target.clone(), zoom: camera.zoom };
      // The camera's place about the target as angles: phi down from the camera's up, theta around it.
      function spherical() {
        const toY = new Quaternion().setFromUnitVectors(camera.up.clone().normalize(), new Vector3(0, 1, 0));
        const v = camera.position.clone().sub(c.target).applyQuaternion(toY), radius = v.length() || 1e-6;
        return { radius, theta: Math.atan2(v.x, v.z), phi: Math.acos(clamp(v.y / radius, -1, 1)), back: toY.clone().invert() };
      }
      function spin() {
        if (stop || typeof kit.animate !== 'function') return;
        let before = null;
        stop = kit.animate(now => {
          if (!spinning) { stop = null; return false; }
          const dt = before == null ? 0 : Math.min(0.1, (now - before) / 1000);
          before = now;
          // OrbitControls' pace: a full turn in 60 / autoRotateSpeed seconds.
          c.turn(-2 * Math.PI / 60 * c.autoRotateSpeed * dt, 0, 1);
          refresh(camera);
          if (typeof kit.redraw === 'function') kit.redraw();
          return true;
        });
      }
      // The engine says where each drag begins (`grab`, with the pointer's place when the host gives it): moves turn
      // from there. Without a place, the drag's first move only says where it began.
      c._grab = (x, y) => { last = isNum(x) && isNum(y) ? [x, y] : null; if (last) c.autoRotate = false; };
      c._drag = (x, y) => {
        if (!c.enabled || !c.enableRotate || !isNum(x) || !isNum(y)) return;
        const h = (camera._rect ? camera._rect.h : f.height) || 1;
        if (last) {
          c.autoRotate = false;
          c.turn(-2 * Math.PI * (x - last[0]) / h * c.rotateSpeed, -2 * Math.PI * (y - last[1]) / h * c.rotateSpeed, 1);
          refresh(camera);
        }
        last = [x, y];
      };
      c._drag.grab = c._grab;
      c._zoomWith = o.zoom === 'wheel' ? 'wheel' : 'pinch';
      c._wheel = dy => {
        if (!c.enabled || !c.enableZoom || !isNum(dy) || dy === 0) return;
        // A notch of a wheel (100) is OrbitControls' step of 5%.
        c.turn(0, 0, Math.pow(0.95, -c.zoomSpeed * clamp(dy, -400, 400) / 100));
        refresh(camera);
      };
      Object.defineProperty(camera, '_orbit', { value: c, writable: true, configurable: true });
      c.turn(0, 0, 1);
      if (o.autoRotate) c.autoRotate = true;
      return c;
    }

    // ---------- between the drawing and the scene ----------
    // Where a point of the world is in the drawing, for pinning 2D shapes to it.
    function project(point, camera) {
      cameraCheck(camera, 'f.project(point, camera)');
      const p = vec3(point, 'f.project(point, camera): point'), rect = camera._rect || wholeRect();
      camera.updateWorldMatrix(true, false);
      const v = camera.matrixWorldInverse.elements, q = camera.projectionMatrix.elements;
      const ex = v[0] * p.x + v[4] * p.y + v[8] * p.z + v[12], ey = v[1] * p.x + v[5] * p.y + v[9] * p.z + v[13], ez = v[2] * p.x + v[6] * p.y + v[10] * p.z + v[14];
      const cx = q[0] * ex + q[4] * ey + q[8] * ez + q[12], cy = q[1] * ex + q[5] * ey + q[9] * ez + q[13], cz = q[2] * ex + q[6] * ey + q[10] * ez + q[14], cw = q[3] * ex + q[7] * ey + q[11] * ez + q[15];
      const w = Math.abs(cw) || 1e-12, nx = cx / w, ny = cy / w, nz = cz / w;
      return { x: rect.x + (nx * 0.5 + 0.5) * rect.w, y: rect.y + (0.5 - ny * 0.5) * rect.h, visible: cw > 0 && Math.abs(nx) <= 1 && Math.abs(ny) <= 1 && Math.abs(nz) <= 1, depth: -ez };
    }
    // f.project for many points of one picture: the camera's matrices read once (f.project reads them for each point).
    function projector(camera) {
      const rect = camera._rect || wholeRect();
      camera.updateWorldMatrix(true, false);
      const v = camera.matrixWorldInverse.elements, q = camera.projectionMatrix.elements;
      return (x, y, z) => {
        const ex = v[0] * x + v[4] * y + v[8] * z + v[12], ey = v[1] * x + v[5] * y + v[9] * z + v[13], ez = v[2] * x + v[6] * y + v[10] * z + v[14];
        const cx = q[0] * ex + q[4] * ey + q[8] * ez + q[12], cy = q[1] * ex + q[5] * ey + q[9] * ez + q[13], cz = q[2] * ex + q[6] * ey + q[10] * ez + q[14], cw = q[3] * ex + q[7] * ey + q[11] * ez + q[15];
        const w = Math.abs(cw) || 1e-12, nx = cx / w, ny = cy / w, nz = cz / w;
        return { x: rect.x + (nx * 0.5 + 0.5) * rect.w, y: rect.y + (0.5 - ny * 0.5) * rect.h, visible: cw > 0 && Math.abs(nx) <= 1 && Math.abs(ny) <= 1 && Math.abs(nz) <= 1, depth: -ez };
      };
    }
    // The point of the world under a point of the drawing, on a plane: 'xy', 'xz' or 'yz' (through the origin),
    // a THREE.Plane, { normal, point } or { normal, constant }; by default the plane through the orbit's target facing the camera.
    function unproject(x, y, camera, plane) {
      cameraCheck(camera, 'f.unproject(x, y, camera, plane)');
      const rect = camera._rect || wholeRect();
      camera.updateWorldMatrix(true, false);
      const nx = (x - rect.x) / rect.w * 2 - 1, ny = 1 - (y - rect.y) / rect.h * 2;
      const near = new Vector3(nx, ny, -1).unproject(camera), far = new Vector3(nx, ny, 1).unproject(camera), dir = far.clone().sub(near).normalize();
      let normal, constant;
      if (plane == null) {
        normal = camera.getWorldDirection(new Vector3()).negate();
        constant = -normal.dot(camera._orbit ? camera._orbit.target : camera._target || new Vector3());
      } else if (typeof plane === 'string') {
        normal = { xy: new Vector3(0, 0, 1), yx: new Vector3(0, 0, 1), xz: new Vector3(0, 1, 0), zx: new Vector3(0, 1, 0), yz: new Vector3(1, 0, 0), zy: new Vector3(1, 0, 0) }[plane.toLowerCase()];
        if (!normal) throw new Error(`f.unproject: a plane is 'xy', 'xz', 'yz', a THREE.Plane or { normal, point }, not "${plane}"`);
        constant = 0;
      } else if (plane.normal) {
        normal = vec3(plane.normal, 'plane.normal').clone().normalize();
        constant = plane.point ? -normal.dot(vec3(plane.point, 'plane.point')) : (num(plane.constant, 0)) / (vec3(plane.normal).length() || 1);
      } else throw new Error('f.unproject: a plane is \'xy\', \'xz\', \'yz\', a THREE.Plane or { normal, point }');
      const along = normal.dot(dir);
      if (Math.abs(along) < 1e-9) return null;
      const t = -(normal.dot(near) + constant) / along;
      return t < 0 || !isFinite(t) ? null : near.addScaledVector(dir, t);
    }
    // ---------- labels that belong to the scene ----------
    // What this draw's labels cover: one that would lie over a nearer label of its scene moves aside, or is left out.
    let placed = [], dropped = 0, sceneSerial = 0, labelCalls = new Map();
    let drewAt = -Infinity;
    if (typeof kit.afterDraw === 'function') kit.afterDraw(() => { placed = []; dropped = 0; sceneSerial = 0; labelCalls = new Map(); drewAt = kit.host && typeof kit.host.now === 'function' ? kit.host.now() : -Infinity; });
    // Where each label of a scene was moved to, kept between draws (by its camera, its text and which of that text it
    // is), so that as the camera turns a label keeps a place while it stays clear and glides to a new one when it must.
    const LABEL_EASE = 140;
    let labelsMovedAt = -Infinity, labelEasing = null;
    function labelMemo(camera, text) {
      if (!camera._labels) camera._labels = new Map();
      const n = (labelCalls.get(camera.id + '|' + text) || 0) + 1;
      labelCalls.set(camera.id + '|' + text, n);
      const key = text + '|' + n;
      let memo = camera._labels.get(key);
      if (!memo) {
        memo = { target: null, shown: null, at: null };
        camera._labels.set(key, memo);
        if (camera._labels.size > 64) camera._labels.delete(camera._labels.keys().next().value);
      }
      return memo;
    }
    // The offset shown now: eased towards `target` (from where it was shown) in a figure that draws again, at once otherwise.
    function easeLabel(memo, target) {
      const now = kit.host && typeof kit.host.now === 'function' ? kit.host.now() : null;
      const still = now == null || !(typeof kit.draws === 'function' && kit.draws()) || (kit.host.reducedMotion && kit.host.reducedMotion()) || typeof kit.animate !== 'function';
      if (still || !memo.shown || memo.at == null || now - memo.at > 500) memo.shown = target.slice();
      else {
        const k = 1 - Math.exp(-Math.max(0, now - memo.at) / LABEL_EASE);
        memo.shown = [memo.shown[0] + (target[0] - memo.shown[0]) * k, memo.shown[1] + (target[1] - memo.shown[1]) * k];
        if (Math.abs(target[0] - memo.shown[0]) < 0.4 && Math.abs(target[1] - memo.shown[1]) < 0.4) memo.shown = target.slice();
      }
      memo.target = target.slice();
      memo.at = now;
      if (!still && (memo.shown[0] !== target[0] || memo.shown[1] !== target[1])) {
        labelsMovedAt = now;
        // Frames keep coming while a label is on its way, though nothing else moves.
        // (Not while something else draws the figure at a display frame's pace, as a drag does: those draws move it on.)
        if (!labelEasing) labelEasing = kit.animate(t => { if (t - labelsMovedAt > 40) { labelEasing = null; return false; } return t - drewAt < 20 ? 'wait' : true; });
      }
      return memo.shown;
    }
    const LABEL_PLACES = { above: [0.5, 1, 0, -1], below: [0.5, 0, 0, 1], left: [1, 0.5, -1, 0], right: [0, 0.5, 1, 0], center: [0.5, 0.5, 0, 0] };
    function anchorOf(anchor) {
      if (Array.isArray(anchor)) return [clamp(+anchor[0], 0, 1), clamp(+anchor[1], 0, 1)];
      let ax = 0.5, ay = 0.5;
      for (const w of String(anchor).toLowerCase().split(/[\s-]+/)) { if (w === 'left' || w === 'start') ax = 0; else if (w === 'right' || w === 'end') ax = 1; else if (w === 'top') ay = 0; else if (w === 'bottom') ay = 1; }
      return [ax, ay];
    }
    // The meshes a point of the world is inside (by their boxes), as their places in the frame's objects: a label at a
    // mesh's middle is seen through the mesh itself, and hidden only by what is in front of it.
    // The scene's meshes with their boxes and inverse matrices, found once for each picture (`stamp`: the shape rendered).
    const solidsOf = new WeakMap();
    function solids(scene, stamp) {
      const kept = solidsOf.get(scene);
      if (kept && stamp && kept.stamp === stamp) return kept.list;
      const list = [];
      scene.traverseVisible(o => {
        if (!o.isMesh || !isNum(o._at) || !o.geometry || !o.geometry.isBufferGeometry) return;
        if (!o.geometry.boundingBox) o.geometry.computeBoundingBox();
        const box = o.geometry.boundingBox;
        if (box.isEmpty()) return;
        list.push({ at: o._at, box, inverse: new Matrix4().copy(o.matrixWorld).invert(), slack: 1e-6 + 1e-3 * box.getSize(new Vector3()).length() });
      });
      solidsOf.set(scene, { stamp, list });
      return list;
    }
    function around(scene, point, stamp) {
      const out = [], local = new Vector3();
      if (!scene) return out;
      for (const { at, box, inverse, slack } of solids(scene, stamp)) {
        local.copy(point).applyMatrix4(inverse);
        if (local.x >= box.min.x - slack && local.x <= box.max.x + slack && local.y >= box.min.y - slack && local.y <= box.max.y + slack && local.z >= box.min.z - slack && local.z <= box.max.z + slack) out.push(at);
      }
      return out;
    }
    // A label at a point of the world: plain text, or the format's inline HTML (through f.label, where the engine has it).
    // It is part of its scene: faded where geometry is in front of its point (`occlude`), on a small backing so it reads
    // over any surface (`plate`), kept inside the drawing and clear of the scene's other labels.
    function label3d(point, content, s) {
      s = Object.assign({}, s);
      const camera = s.camera || lastCamera;
      delete s.camera;
      if (!camera) throw new Error('f.label3d(point, text): draw the scene first (f.render), or give the camera: f.label3d(point, text, { camera })');
      const at = project(point, camera), dx = num(s.dx, 0), dy = num(s.dy, 0);
      const occlude = s.occlude === undefined ? true : s.occlude, plate = s.plate === undefined ? true : !!s.plate;
      delete s.dx; delete s.dy; delete s.occlude; delete s.plate;
      if (![true, false, 'fade', 'hide'].includes(occlude)) kit.problem(`f.label3d: occlude is true (the default: the label fades where geometry is in front of its point), 'hide' or false, not ${describe(occlude)}`);
      if (!at.visible) return at;
      const text = String(content), world = vec3(point, 'f.label3d(point, text): point');
      let rich = null;
      if (/[<$]/.test(text)) { try { rich = f.label; } catch (e) { rich = null; } }
      // Its box in the drawing, and how it is drawn with that box's corner at a point.
      let box, draw;
      if (typeof rich === 'function') {
        const size = +s['font-size'] || +s.fontSize || 14, width = s.width == null ? null : +s.width;
        const m = (kit.host && kit.host.measureHtml ? kit.host.measureHtml(text, width, size) : null) || kit.measure(text.replace(/<[^>]*>/g, ''), { 'font-size': size, 'font-family': 'sans' });
        let [ax, ay] = anchorOf(s.anchor == null ? 'bottom' : s.anchor), x = at.x + dx, y = at.y + dy;
        const side = s.place == null ? null : LABEL_PLACES[s.place];
        if (side) { const gap = s.gap == null ? 6 : +s.gap; ax = side[0]; ay = side[1]; x += side[2] * gap; y += side[3] * gap; }
        const own = Object.assign({}, s, { anchor: [ax, ay] }), bw = +m.width || 0, bh = +m.height || 0;
        delete own.place; delete own.gap;
        box = [x - ax * bw, y - ay * bh, bw, bh];
        draw = (bx, by) => rich.call(f, bx + ax * bw, by + ay * bh, text, own);
      } else {
        const style = Object.assign({ 'text-anchor': 'middle', 'font-size': 13 }, s), size = +style['font-size'] || 13, anchor = style['text-anchor'];
        const w = kit.measure(text, style).width, lead = anchor === 'middle' || anchor === 'center' ? w / 2 : anchor === 'end' || anchor === 'right' ? w : 0;
        box = [at.x + dx - lead, at.y + dy - size * 0.82, w, size * 1.12];
        draw = (bx, by) => f.text(bx + lead, by + size * 0.82, text, style);
      }
      const pad = plate ? [5, 2] : [0, 0];
      let outer = [box[0] - pad[0], box[1] - pad[1], box[2] + 2 * pad[0], box[3] + 2 * pad[1]];
      // Inside the drawing.
      const within = b => [clamp(b[0], 2, Math.max(2, f.width - 2 - b[2])), clamp(b[1], 2, Math.max(2, f.height - 2 - b[3])), b[2], b[3]];
      outer = within(outer);
      const home = outer, memo = labelMemo(camera, text);
      const hits = (a, b) => a[0] < b[0] + b[2] + 2 && b[0] < a[0] + a[2] + 2 && a[1] < b[1] + b[3] + 2 && b[1] < a[1] + a[3] + 2;
      // Off the scene's own text (a mesh's value on its face), with as little movement as it can: home when home is clear (by a few points more
      // than it needs, if it is elsewhere now, so it doesn't hop back and forth across an edge), else where it was if
      // that is still clear, else the clear place nearest where it was, out from the middle of that text or to a side.
      const written = camera._written;
      if (written) {
        // Clear: over no more than a fifth of any text (a label over the corner of a number leaves it readable, and
        // doesn't move for it); `more`: near no text at all, by that many points. Only text it could reach is asked about.
        const cx0 = home[0] + home[2] / 2, cy0 = home[1] + home[3] / 2, reachX = 250 + home[2], reachY = 250 + home[3];
        const near = written.boxes.filter(w => Math.abs(w[0] + w[2] / 2 - cx0) < reachX && Math.abs(w[1] + w[3] / 2 - cy0) < reachY);
        const over = (a, w) => Math.max(0, Math.min(a[0] + a[2], w[0] + w[2]) - Math.max(a[0], w[0])) * Math.max(0, Math.min(a[1] + a[3], w[1] + w[3]) - Math.max(a[1], w[1]));
        const clear = (b, more) => more ? !near.some(w => hits([b[0] - more, b[1] - more, b[2] + 2 * more, b[3] + 2 * more], w)) : !near.some(w => over(b, w) > 0.2 * w[2] * w[3]);
        const was = memo.target && (memo.target[0] || memo.target[1]) ? within([home[0] + memo.target[0], home[1] + memo.target[1], home[2], home[3]]) : null;
        if (was ? clear(home, 4) : clear(home)) outer = home;
        else if (was && clear(was)) outer = was;
        else {
          let ux = home[0] + home[2] / 2 - written.centre[0], uy = home[1] + home[3] / 2 - written.centre[1];
          const l = Math.hypot(ux, uy);
          if (l < 1e-6) { ux = 0; uy = -1; } else { ux /= l; uy /= l; }
          const from = was || home, ways = [[ux, uy], [uy, -ux], [-uy, ux], [0, -1], [0, 1], [1, 0], [-1, 0]];
          let best = null, cost = Infinity;
          for (const [wx, wy] of ways) {
            for (let step = 4; step <= 240; step += 4) {
              const moved = within([home[0] + wx * step, home[1] + wy * step, home[2], home[3]]);
              if (!clear(moved)) continue;
              // Near where it is shown now, and not far from its point.
              const c = Math.hypot(moved[0] - from[0], moved[1] - from[1]) + 0.35 * Math.hypot(moved[0] - home[0], moved[1] - home[1]);
              if (c < cost) { cost = c; best = moved; }
              break;
            }
          }
          if (best) outer = best;
        }
      }
      // Clear of the scene's other labels: of two that would overlap, the farther moves up or down, else is left out.
      const others = placed.filter(l => l.camera === camera);
      const free = (b, skip, also) => b[1] >= 2 && b[1] + b[3] <= f.height - 2 && !others.some(l => l !== skip && !l.gone && hits(b, l.box)) && !(also && hits(b, also));
      const aside = (b, from, skip, also) => {
        const up = [b[0], from[1] - b[3] - 3, b[2], b[3]], down = [b[0], from[1] + from[3] + 3, b[2], b[3]];
        return (Math.abs(up[1] - b[1]) <= Math.abs(down[1] - b[1]) ? [up, down] : [down, up]).find(c => free(c, skip, also)) || null;
      };
      const leaveOut = () => { dropped++; if (dropped === 3) kit.problem('Labels of a 3D scene would lie over nearer ones, and three or more are left out: use fewer or shorter labels, or put the text on the objects themselves (f.faceText, THREE.SpriteText)'); };
      for (const l of others) {
        if (l.gone || !hits(outer, l.box)) continue;
        if (at.depth >= l.depth) {
          const moved = aside(outer, l.box, null, null);
          if (!moved) { leaveOut(); return Object.assign(at, { dropped: true }); }
          outer = moved;
        } else {
          const moved = aside(l.box, outer, l, outer);
          if (moved) { l.group.matrix = [1, 0, 0, 1, (l.group.matrix ? l.group.matrix[4] : 0) + moved[0] - l.box[0], (l.group.matrix ? l.group.matrix[5] : 0) + moved[1] - l.box[1]]; l.box = moved; }
          else { l.gone = true; l.group.children.length = 0; leaveOut(); }
        }
      }
      if (others.some(l => !l.gone && hits(outer, l.box))) { leaveOut(); return Object.assign(at, { dropped: true }); }
      // Its place as shown: on its way to `outer` from where it was (other labels are kept clear of where it is going).
      const shownAt = easeLabel(memo, [outer[0] - home[0], outer[1] - home[1]]), target = outer;
      outer = within([home[0] + shownAt[0], home[1] + shownAt[1], home[2], home[3]]);
      // (An engine without groups draws the words alone.)
      let grouped = null;
      try { grouped = f.group; } catch (e) { grouped = null; }
      if (typeof grouped !== 'function') { draw(outer[0] + pad[0], outer[1] + pad[1]); return at; }
      const inside = () => grouped.call(f, () => {
        if (plate) f.rect(outer[0], outer[1], outer[2], outer[3], { fill: 'card/85', stroke: 'none', rx: 4 });
        draw(outer[0] + pad[0], outer[1] + pad[1]);
      });
      const group = typeof kit.by === 'function' ? kit.by('label3d', inside) : inside();
      // The host asks the scene's depth buffer whether geometry is in front of the point, and fades (or hides) the label.
      if (occlude !== false && camera._shape) {
        const inside = around(camera._scene, world, camera._shape);
        group.probe = Object.assign({ scene: camera._shape.id, point: [world.x, world.y, world.z], hidden: occlude === 'hide' ? 0 : 0.25 }, inside.length ? { inside } : null);
      }
      placed.push({ camera, box: target, depth: at.depth, group, gone: false });
      return at;
    }

    // ---------- text in the scene: SpriteText objects, drawn as 2D text over the scene's picture ----------
    const FACES = { '+x': [1, 0, 0], '-x': [-1, 0, 0], '+y': [0, 1, 0], '-y': [0, -1, 0], '+z': [0, 0, 1], '-z': [0, 0, -1] };
    const AXES = ['x', 'y', 'z'], FACE_NAMES = Object.keys(FACES);
    // A sprite's size as shown, in the drawing's units: no smaller than can be read, no larger than a heading.
    const SPRITE_LEAST = 9, SPRITE_MIN = 10, SPRITE_MAX = 30;
    const luminance = c => 0.2126 * srgbToLinear(c[0]) + 0.7152 * srgbToLinear(c[1]) + 0.0722 * srgbToLinear(c[2]);
    // Ink or the background, whichever stands out more against a surface's colour.
    function readableOn(surface) {
      const ink = paletteRgb('ink'), bg = paletteRgb('bg');
      if (!surface || !ink || !bg) return 'ink';
      const l = luminance(surface), ratio = c => (Math.max(l, luminance(c)) + 0.05) / (Math.min(l, luminance(c)) + 0.05);
      return ratio(ink) >= ratio(bg) ? 'ink' : 'bg';
    }
    // The shapes of a scene's sprites as its camera sees them now: each a group of text (on a backing, if it has one) that
    // carries the point the host tests against the scene's depth. `any`: whether the scene has sprites at all.
    // A sprite's text width at a size: measured once for each text and weight (at 100), then scaled.
    const widths = new Map();
    function widthOf(text, size, weight) {
      const key = (weight || '') + '|' + text;
      let w = widths.get(key);
      if (w === undefined) {
        w = kit.measure(text, { 'font-size': 100, 'font-weight': weight }).width / 100;
        if (widths.size > 2000) widths.clear();
        widths.set(key, w);
      }
      return w * size;
    }
    function sprites(scene, camera, shape) {
      const shapes = [];
      let any = false;
      const persp = !!camera.isPerspectiveCamera, rect = camera._rect, eye = new Vector3().setFromMatrixPosition(camera.matrixWorld), see = projector(camera);
      const back = new Vector3(0, 0, 1).transformDirection(camera.matrixWorld);   // from the scene towards the camera
      // The drawing's units a unit of the scene spans, that far along the view.
      const unitAt = depth => (persp ? rect.h / 2 / (Math.max(depth, 1e-9) * Math.tan(camera.fov * DEG / 2) / (camera.zoom || 1)) : rect.h * (camera.zoom || 1) / Math.max(1e-9, camera.top - camera.bottom));
      // Where each sprite's text is (its first choice), for the labels drawn after to keep off it.
      const boxes = [];
      const emit = (o, text, p, size, colour, point, unless, also) => {
        const w = widthOf(text, size, o.fontWeight), children = [];
        if (!unless || !unless.length) boxes.push([p.x - w / 2 - 1, p.y - size * 0.6, w + 2, size * 1.2]);
        if (o.backgroundColor) children.push({ k: 'rect', x: p.x - w / 2 - 4, y: p.y - size * 0.62 - 1, w: w + 8, h: size * 1.24 + 2, s: kit.resolve('rect', { fill: o.backgroundColor === true ? 'card/85' : o.backgroundColor, stroke: 'none', rx: 4 })[0], by: 'SpriteText' });
        children.push({ k: 'text', x: p.x, y: p.y + 0.34 * size, spans: [{ t: text }], s: kit.resolve('text', { fill: colour, 'font-size': +size.toFixed(2), 'font-weight': o.fontWeight, 'text-anchor': 'middle' })[0] });
        const m = o.material || {}, opacity = m.transparent && isNum(m.opacity) ? clamp(m.opacity, 0, 1) : 1;
        const group = { k: 'group', matrix: null, opacity: opacity < 1 ? opacity : null, clip: null, children };
        if (m.depthTest !== false) {
          const inside = unless ? [] : around(scene, point, shape);
          group.probe = Object.assign({ scene: shape.id, point: [point.x, point.y, point.z], hidden: 0 }, unless && unless.length ? { unless } : null, also && also.length ? { also } : null, inside.length ? { inside } : null);
        }
        shapes.push(group);
      };
      scene.traverseVisible(o => {
        if (!o.isSpriteText) return;
        any = true;
        const text = o.text == null ? '' : String(o.text), parent = o.parent;
        if (!text) return;
        const material = parent && parent.isMesh ? (Array.isArray(parent.material) ? parent.material[0] : parent.material) : null;
        const colour = o.color != null ? o.color : readableOn(material && material._color ? material._color._surface() : null);
        if (!o._face || !parent || !parent.geometry || !parent.geometry.isBufferGeometry) {
          // On its own point, facing the camera: sized by its distance, within what can be read.
          const point = new Vector3().setFromMatrixPosition(o.matrixWorld), p = project(point, camera);
          if (!p.visible) return;
          emit(o, text, p, clamp((isNum(o.textHeight) ? o.textHeight : 0.4) * unitAt(p.depth), SPRITE_MIN, SPRITE_MAX), colour, point, null);
          return;
        }
        // On a face of its parent's box: the face asked for, or ('front') the one turned most to the camera that can be
        // seen. The text is sized to fit the face as it is seen, and left out where the face is too thin to hold it.
        const g = parent.geometry;
        if (!g.boundingBox) g.computeBoundingBox();
        // The box's faces in the world: its middle, and each axis of the mesh's matrix scaled to half the box that way.
        const bb = g.boundingBox, e = parent.matrixWorld.elements;
        const lc = [(bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2, (bb.min.z + bb.max.z) / 2], half = [(bb.max.x - bb.min.x) / 2, (bb.max.y - bb.min.y) / 2, (bb.max.z - bb.min.z) / 2];
        const mid = [e[0] * lc[0] + e[4] * lc[1] + e[8] * lc[2] + e[12], e[1] * lc[0] + e[5] * lc[1] + e[9] * lc[2] + e[13], e[2] * lc[0] + e[6] * lc[1] + e[10] * lc[2] + e[14]];
        const axis = [0, 1, 2].map(i => [e[4 * i] * half[i], e[4 * i + 1] * half[i], e[4 * i + 2] * half[i]]);
        const found = [];
        for (const name of FACE_NAMES) {
          if (o._face.face !== 'front' && o._face.face !== name) continue;
          const n = FACES[name], a = n[0] ? 0 : n[1] ? 1 : 2, sign = n[a], off = axis[a];
          const at = [mid[0] + sign * off[0], mid[1] + sign * off[1], mid[2] + sign * off[2]], reach = Math.hypot(off[0], off[1], off[2]);
          if (!(reach > 0)) continue;
          const normal = [sign * off[0] / reach, sign * off[1] / reach, sign * off[2] / reach];
          let facing;
          if (persp) { const tx = eye.x - at[0], ty = eye.y - at[1], tz = eye.z - at[2], tl = Math.hypot(tx, ty, tz) || 1; facing = (normal[0] * tx + normal[1] * ty + normal[2] * tz) / tl; }
          else facing = normal[0] * back.x + normal[1] * back.y + normal[2] * back.z;
          if (!(facing > 0.1)) continue;
          const p = see(at[0], at[1], at[2]);
          if (!p.visible) continue;
          const u = axis[(a + 1) % 3], v = axis[(a + 2) % 3];
          const s0 = see(at[0] + u[0], at[1] + u[1], at[2] + u[2]), s1 = see(at[0] - u[0], at[1] - u[1], at[2] - u[2]);
          const s2 = see(at[0] + v[0], at[1] + v[1], at[2] + v[2]), s3 = see(at[0] - v[0], at[1] - v[1], at[2] - v[2]);
          const su = [s0.x - s1.x, s0.y - s1.y], sv = [s2.x - s3.x, s2.y - s3.y];
          const long = Math.max(Math.hypot(su[0], su[1]), Math.hypot(sv[0], sv[1])), thick = long > 0 ? Math.abs(su[0] * sv[1] - su[1] * sv[0]) / long : 0;
          const side = 2 * Math.min(Math.hypot(u[0], u[1], u[2]), Math.hypot(v[0], v[1], v[2]));
          let size = Math.min((isNum(o._face.size) ? o._face.size : 0.46 * side) * unitAt(p.depth), 0.62 * thick, SPRITE_MAX);
          const w = widthOf(text, size, o.fontWeight);
          if (w > 0.82 * long) size *= 0.82 * long / w;
          if (size < SPRITE_LEAST) continue;
          // Points across the part of the face its text covers: it is shown only where all of them are seen, so a face
          // glimpsed through a gap narrower than its text keeps its text hidden (its middle alone would show it).
          const lift = 0.02 * reach, reachOf = Math.min(0.8, Math.max(0.2, Math.max(widthOf(text, Math.max(size, SPRITE_MIN), o.fontWeight), size) / Math.max(long, 1e-9)));
          const also = [[1, 0], [-1, 0], [0, 1], [0, -1], [0.7, 0.7], [-0.7, 0.7], [0.7, -0.7], [-0.7, -0.7]].map(([a1, b1]) => [0, 1, 2].map(k => Math.round((at[k] + normal[k] * lift + (u[k] * a1 + v[k] * b1) * reachOf) * 1e4) / 1e4));
          found.push({ facing, p, size: Math.max(size, SPRITE_MIN), also, point: new Vector3(at[0] + normal[0] * lift, at[1] + normal[1] * lift, at[2] + normal[2] * lift) });
        }
        found.sort((x, y) => y.facing - x.facing);
        const better = [];
        for (const c of found.slice(0, 3)) { emit(o, text, c.p, c.size, colour, c.point, better.slice(), c.also); better.push([c.point.x, c.point.y, c.point.z]); }
      });
      camera._written = boxes.length ? { boxes, centre: [boxes.reduce((s, b) => s + b[0] + b[2] / 2, 0) / boxes.length, boxes.reduce((s, b) => s + b[1] + b[3] / 2, 0) / boxes.length] } : null;
      return { shapes, any };
    }
    // A value on a mesh: text on a face of its box, turning with it, hidden where the face can't be seen.
    function faceText(mesh, text, o) {
      if (!mesh || !mesh.isObject3D || !mesh.geometry || !mesh.geometry.isBufferGeometry) throw new Error('f.faceText(mesh, text, { face }): mesh is a THREE.Mesh; the text sits on a face of its box');
      o = o || {};
      for (const k of Object.keys(o)) if (!['face', 'size', 'color'].includes(k)) kit.problem(`f.faceText: "${k}" isn't an option (face, size, color)`);
      const face = o.face == null ? 'front' : String(o.face);
      if (face !== 'front' && !FACES[face]) throw new Error(`f.faceText: face is 'front' (the default: whichever face is turned most to the camera and can be seen) or one of ${Object.keys(FACES).join(', ')}, not ${describe(o.face)}`);
      // One a mesh: asked again, its text changes.
      let sprite = mesh.children.find(c => c.isSpriteText && c._face);
      if (!sprite) { sprite = new SpriteText(); mesh.add(sprite); }
      sprite.text = text == null ? '' : typeof text === 'number' ? f.num(text) : String(text);
      sprite._face = { face, size: isNum(o.size) ? o.size : null };
      if (o.color !== undefined) sprite.color = o.color;
      return sprite;
    }

    // ---------- framing: the camera moved so that something fills the view ----------
    const FIT_MARGIN = 0.1;
    function boxOf(target, call) {
      if (target && target.isBox3) return target;
      if (target && target.isObject3D) {
        // What is drawn of it: the world box of its visible meshes, lines and points.
        const box = new Box3(), p = new Vector3();
        target.updateWorldMatrix(true, true);
        target.traverseVisible(o => {
          const a = o.geometry && o.geometry.attributes && o.geometry.attributes.position;
          if (a && !o.isLight) for (let i = 0; i < a.count; i++) box.expandByPoint(p.fromBufferAttribute(a, i).applyMatrix4(o.matrixWorld));
        });
        return box;
      }
      if (Array.isArray(target) && target.length && (Array.isArray(target[0]) || (target[0] && target[0].isVector3))) return new Box3().setFromPoints(target);
      throw new Error(`${call}: what to frame is the scene, an object of it, a THREE.Box3 or a list of points, not ${describe(target)}`);
    }
    // Where the camera must stand, looking the way it looks now, for `box` to fill its view less `margin` of it on each side.
    // From what the camera looks at, towards the camera.
    function towards(camera) {
      const dir = camera.position.clone().sub(camera._orbit ? camera._orbit.target : camera._target || new Vector3());
      if (dir.lengthSq() < 1e-12) dir.set(0, 0, 1);
      return dir.normalize();
    }
    // `from`: the direction the box is framed along, looking the way the camera looks now (by default, from where it is).
    // A camera that keeps its scene framed (fit: true) is framed along the way it first looked, so turning it never moves
    // it in or out: framed from where it is, it would (a long box's outline is smaller seen end on than across it).
    function framing(camera, box, margin, from) {
      const center = box.getCenter(new Vector3()), aim = camera._orbit ? camera._orbit.target : camera._target || new Vector3();
      const dir = towards(camera), d = from || dir;
      const right = new Vector3().crossVectors(camera.up, d);
      if (right.lengthSq() < 1e-9) right.set(1, 0, 0);
      right.normalize();
      const up = new Vector3().crossVectors(d, right), rect = camera._rect || wholeRect(), aspect = rect.w / rect.h || 1, k = 1 - 2 * clamp(isNum(margin) ? margin : FIT_MARGIN, 0, 0.45);
      let across = 0, tall = 0, near = -Infinity, distance = 0;
      const ty = camera.isPerspectiveCamera ? Math.tan(camera.fov * DEG / 2) / (camera.zoom || 1) * k : 1, tx = ty * aspect, rel = new Vector3();
      for (let i = 0; i < 8; i++) {
        rel.set(i & 1 ? box.max.x : box.min.x, i & 2 ? box.max.y : box.min.y, i & 4 ? box.max.z : box.min.z).sub(center);
        const x = Math.abs(rel.dot(right)), y = Math.abs(rel.dot(up)), z = rel.dot(d);
        across = Math.max(across, x); tall = Math.max(tall, y); near = Math.max(near, z);
        distance = Math.max(distance, z + x / tx, z + y / ty);
      }
      // However it is turned, the camera stays clear of the box (its near plane outside the box's sphere).
      const clear = box.getSize(new Vector3()).length() / 2 + 2 * (camera.near || 0.1);
      if (camera.isPerspectiveCamera) return { center, dir, distance: Math.max(distance, from ? clear : near + 2 * (camera.near || 0.1)), zoom: null };
      const zoom = Math.min((camera.top - camera.bottom) / 2 * k / Math.max(tall, 1e-9), (camera.right - camera.left) / 2 * k / Math.max(across, 1e-9));
      return { center, dir, distance: Math.max(camera.position.distanceTo(aim), from ? clear : near + 2 * (camera.near || 0.1)), zoom };
    }
    function frame(camera, to) {
      camera.position.copy(to.center).addScaledVector(to.dir, to.distance);
      camera.lookAt(to.center);
      if (camera._target) camera._target.copy(to.center); else camera._target = to.center.clone();
      if (camera._orbit) camera._orbit.target.copy(to.center);
      if (to.zoom != null && camera.zoom !== to.zoom) { camera.zoom = to.zoom; camera.updateProjectionMatrix(); }
    }
    // f.fit(camera, scene | object | box, { margin }): Three.js's usual way to frame an object
    // (new THREE.Box3().setFromObject(object), then the distance from the camera's fov), keeping the way the camera looks.
    function fit(camera, target, o) {
      cameraCheck(camera, 'f.fit(camera, scene)');
      o = o || {};
      for (const k of Object.keys(o)) if (k !== 'margin') kit.problem(`f.fit: "${k}" isn't an option (margin: the share of the view left clear on each side, ${FIT_MARGIN} by default)`);
      const box = boxOf(target, 'f.fit(camera, scene)');
      if (!box.isEmpty()) { frame(camera, framing(camera, box, o.margin)); refresh(camera); }
      return camera;
    }
    // f.three({ fit: true }): before each render the camera is framed on what the scene holds now. A change is eased, so a
    // scene that shrinks or grows is followed, not jumped to.
    function autoFit(scene, camera) {
      const state = camera._fit, box = boxOf(scene, 'f.render');
      if (box.isEmpty()) return;
      if (!state.from) state.from = towards(camera).clone();
      const want = framing(camera, box, state.margin, state.from);
      const still = kit.host && kit.host.reducedMotion && kit.host.reducedMotion();
      if (!state.at || still || typeof kit.animate !== 'function') { state.at = { center: want.center.clone(), distance: want.distance, zoom: want.zoom }; state.want = want; frame(camera, want); return; }
      state.want = want;
      const apart = () => state.at.center.distanceTo(state.want.center) > 0.002 * state.want.distance || Math.abs(state.at.distance - state.want.distance) > 0.002 * state.want.distance || (state.want.zoom != null && Math.abs(state.at.zoom - state.want.zoom) > 0.002 * state.want.zoom);
      frame(camera, { center: state.at.center, dir: want.dir, distance: state.at.distance, zoom: state.at.zoom });
      if (!apart() || state.stop) return;
      let before = kit.host && typeof kit.host.now === 'function' ? kit.host.now() : null;
      state.stop = kit.animate(now => {
        const dt = before == null ? 16 : Math.max(0, now - before), k = 1 - Math.exp(-dt / 110), to = state.want;
        before = now;
        state.at.center.lerp(to.center, k);
        state.at.distance += (to.distance - state.at.distance) * k;
        if (to.zoom != null) state.at.zoom = (state.at.zoom == null ? to.zoom : state.at.zoom) + (to.zoom - (state.at.zoom == null ? to.zoom : state.at.zoom)) * k;
        const more = apart();
        if (!more) { state.at.center.copy(to.center); state.at.distance = to.distance; state.at.zoom = to.zoom; }
        frame(camera, { center: state.at.center, dir: towards(camera), distance: state.at.distance, zoom: state.at.zoom });
        refresh(camera);
        if (!more) { state.stop = null; return false; }
        return true;
      });
    }
    let lastCamera = null;

    return { THREE, Color, sweep, three, render: (scene, camera, o) => { const shape = render(scene, camera, o); lastCamera = camera; return shape; }, orbit, project, unproject, label3d, faceText, fit, flatten, refresh, watch, zoomHandlers, paletteRgb, readColour, scaled, materials: { MeshStandardMaterial, MeshBasicMaterial, LineBasicMaterial, PointsMaterial }, plots: new Map() };
  }

  // ================= Plotly's 3D traces =================

  const TRACES_3D = ['scatter3d', 'surface', 'mesh3d', 'cone'];
  const NOT_DRAWN_3D = ['isosurface', 'volume', 'streamtube'];
  const traceList = data => (Array.isArray(data) ? data : [data]).filter(t => t && typeof t === 'object');
  const has3d = data => traceList(data).some(t => TRACES_3D.includes(t.type) || NOT_DRAWN_3D.includes(t.type));
  const titleText = t => (t == null ? null : typeof t === 'object' ? (t.text == null ? null : String(t.text)) : String(t));
  // About `count` round values (1, 2, 2.5 or 5 times a power of ten) within [lo, hi].
  function niceTicks(lo, hi, count) {
    if (!(hi > lo)) return [lo];
    const raw = (hi - lo) / Math.max(1, count), mag = Math.pow(10, Math.floor(Math.log10(raw)));
    const step = [1, 2, 2.5, 5, 10].map(m => m * mag).find(s => s >= raw) || raw;
    const out = [];
    for (let v = Math.ceil(lo / step - 1e-9) * step; v <= hi + step * 1e-9; v += step) out.push(+v.toFixed(12));
    return out;
  }
  // What each trace reads; anything else written on a trace is listed in the frame's problems as ignored.
  const READ = {
    all: ['type', 'name', 'showlegend', 'visible', 'opacity', 'hoverinfo', 'hovertemplate', 'hovertext', 'legendgroup', 'uid', 'scene', 'meta', 'customdata', 'ids'],
    scatter3d: ['x', 'y', 'z', 'mode', 'marker', 'line', 'text', 'textposition', 'textfont', 'connectgaps'],
    surface: ['x', 'y', 'z', 'surfacecolor', 'colorscale', 'reversescale', 'cmin', 'cmax', 'showscale', 'colorbar', 'contours', 'lighting', 'lightposition'],
    mesh3d: ['x', 'y', 'z', 'i', 'j', 'k', 'intensity', 'intensitymode', 'color', 'vertexcolor', 'facecolor', 'colorscale', 'reversescale', 'cmin', 'cmax', 'showscale', 'colorbar', 'flatshading', 'lighting', 'lightposition'],
    cone: ['x', 'y', 'z', 'u', 'v', 'w', 'sizemode', 'sizeref', 'anchor', 'colorscale', 'reversescale', 'cmin', 'cmax', 'showscale', 'colorbar', 'lighting', 'lightposition'],
  };

  // f.plot(data, layout) for 3D traces: Plotly's boxed axes, z up, turned by dragging.
  function plot3d(f, kit, data, layout) {
    const fig = figure3d(f, kit), T = fig.THREE, M = fig.materials;
    layout = layout || {};
    const traces = traceList(data).filter(t => t.visible !== false && t.visible !== 'legendonly');
    for (const t of traces) {
      if (NOT_DRAWN_3D.includes(t.type)) throw new Error(`A trace of type "${t.type}" isn't drawn by the format's charts; the 3D traces are ${TRACES_3D.join(', ')} (visual_format topic "3d")`);
      if (!TRACES_3D.includes(t.type)) throw new Error(`f.plot draws 2D traces or 3D traces (${TRACES_3D.join(', ')}), not both in one plot: "${t.type || 'scatter'}" is 2D. Draw it in a plot of its own (f.grid places plots side by side)`);
      for (const key of Object.keys(t)) if (!READ.all.includes(key) && !READ[t.type].includes(key)) kit.problem(`${t.type}.${key} is ignored`);
    }
    const ls = layout.scene || {};
    for (const key of Object.keys(ls)) if (!['xaxis', 'yaxis', 'zaxis', 'camera', 'aspectmode', 'aspectratio', 'dragmode', 'bgcolor', 'domain'].includes(key)) kit.problem(`layout.scene.${key} is ignored`);
    const W = f.width, H = f.height, title = titleText(layout.title);
    const rgbOf = colour => {
      const read = typeof colour === 'string' || typeof colour === 'number' ? fig.readColour(colour) : null;
      if (!read) { if (colour != null) kit.problem(`"${colour}" isn't a colour the charts know`); return fig.paletteRgb('ink') || [1, 1, 1, 1]; }
      return read.exact || fig.paletteRgb(read.name) || read.literal;
    };
    // A colour scale as v => [r, g, b]: the engine's f.scale (Plotly's names), or the copies above when it has none.
    function scale(spec, lo, hi, reverse) {
      if (!(hi > lo)) { lo -= 0.5; hi = lo + 1; }
      const stops = Array.isArray(spec) ? spec.map(s => [+s[0], typeof s[1] === 'string' && PALETTE.test(s[1]) ? s[1] : (c => (c ? nearestName(c[0], c[1], c[2]) : 'ink'))(parseCss(s[1]))]) : null;
      const name = stops ? null : spec == null ? 'Viridis' : String(spec);
      let engine = null;
      try { engine = f.scale; } catch (e) { engine = null; }
      if (typeof engine === 'function') {
        const fn = engine.call(f, stops || name, reverse ? [hi, lo] : [lo, hi]), seen = new Map();
        return v => {
          const c = fn(v);
          if (typeof c !== 'string') return Array.isArray(c) ? c : [0.5, 0.5, 0.5];
          let rgb = seen.get(c);
          if (!rgb) { rgb = fig.paletteRgb(c) || parseCss(c) || [0.5, 0.5, 0.5]; seen.set(c, rgb); }
          return rgb;
        };
      }
      const found = stops ? null : Object.keys(SCALES).find(k => k.toLowerCase() === name.toLowerCase());
      if (!stops && !found) throw new Error(`colorscale "${name}" isn't one the charts have: ${Object.keys(SCALES).join(', ')}, or stops between palette colours as [[0, 'blue'], [1, 'red']]`);
      const colours = stops ? stops.map(s => s[1]) : SCALES[found], at = stops ? stops.map(s => s[0]) : colours.map((_, i) => i / (colours.length - 1));
      const rgb = colours.map(c => (c[0] === '#' ? parseCss(c) : fig.paletteRgb(c) || [0.5, 0.5, 0.5]));
      return v => {
        let t = clamp((v - lo) / (hi - lo), 0, 1);
        if (reverse) t = 1 - t;
        if (!(t >= 0)) return [0.5, 0.5, 0.5];
        let i = 0;
        while (i < at.length - 2 && t > at[i + 1]) i++;
        const k = clamp((t - at[i]) / ((at[i + 1] - at[i]) || 1), 0, 1), a = rgb[i], b = rgb[i + 1];
        return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
      };
    }
    const extent = values => { let lo = Infinity, hi = -Infinity; for (const v of values) if (isNum(v)) { if (v < lo) lo = v; if (v > hi) hi = v; } return lo <= hi ? [lo, hi] : [0, 1]; };
    const column = (t, key, n) => { const a = t[key]; if (a == null) throw new Error(`A ${t.type} trace needs ${key}: an array of numbers`); if (n != null && a.length !== n) throw new Error(`${t.type}: ${key} has ${a.length} values where x has ${n}`); return a; };
    const HUES = ['blue', 'violet', 'green', 'red', 'cyan', 'pink', 'orange', 'yellow'];

    // ----- read the traces: their points (for the axes' ranges), and how to build each once the ranges are known
    const parts = [];
    let bar = null;
    traces.forEach((t, index) => {
      const hue = HUES[index % HUES.length], part = { t, xs: [], ys: [], zs: [], build: null, swatch: hue, labels: null };
      const opacity = isNum(t.opacity) ? clamp(t.opacity, 0, 1) : 1;
      const see = { transparent: opacity < 1, opacity };
      const colourBar = (fn, range, on) => { if (on && !bar) bar = { fn, range, title: titleText(t.colorbar && t.colorbar.title) }; };
      if (t.type === 'surface') {
        const z = t.z;
        if (!Array.isArray(z) || !z.length || !(Array.isArray(z[0]) || ArrayBuffer.isView(z[0]))) throw new Error('A surface trace needs z as a grid of numbers: z: [[…], […], …], one row for each y');
        const rows = z.length, cols = Math.max(...z.map(r => r.length));
        const grid = a => a != null && a.length > 0 && (Array.isArray(a[0]) || ArrayBuffer.isView(a[0]));
        const xAt = (i, j) => (t.x == null ? j : grid(t.x) ? t.x[i][j] : t.x[j]), yAt = (i, j) => (t.y == null ? i : grid(t.y) ? t.y[i][j] : t.y[i]);
        const cAt = t.surfacecolor ? (i, j) => t.surfacecolor[i][j] : (i, j) => z[i][j];
        const cs = [];
        for (let i = 0; i < rows; i++) for (let j = 0; j < cols; j++) { part.xs.push(xAt(i, j)); part.ys.push(yAt(i, j)); part.zs.push(z[i][j]); cs.push(cAt(i, j)); }
        const auto = extent(cs), range = [isNum(t.cmin) ? t.cmin : auto[0], isNum(t.cmax) ? t.cmax : auto[1]], fn = scale(t.colorscale, range[0], range[1], !!t.reversescale);
        colourBar(fn, range, t.showscale !== false);
        part.swatch = toHex(fn((range[0] + range[1]) / 2));
        part.build = (world, scene) => {
          const positions = [], colors = [], indices = [], ok = [];
          for (let k = 0; k < rows * cols; k++) {
            const good = isNum(part.xs[k]) && isNum(part.ys[k]) && isNum(part.zs[k]);
            ok.push(good);
            const p = good ? world(part.xs[k], part.ys[k], part.zs[k]) : [0, 0, 0], c = fn(cs[k]);
            positions.push(p[0], p[1], p[2]); colors.push(c[0], c[1], c[2]);
          }
          for (let i = 0; i + 1 < rows; i++) {
            for (let j = 0; j + 1 < cols; j++) {
              const a = i * cols + j, b = a + 1, c = a + cols, d = c + 1;
              if (ok[a] && ok[b] && ok[c]) indices.push(a, b, c);
              if (ok[b] && ok[d] && ok[c]) indices.push(b, d, c);
            }
          }
          const g = new BufferGeometry()._build(positions, null, indices);
          g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
          scene.add(new Mesh(g, new M.MeshStandardMaterial(Object.assign({ vertexColors: true, side: DoubleSide }, see))));
          // Contour lines on the surface: where it crosses each level of an axis.
          const contours = t.contours || {};
          for (const axis of ['x', 'y', 'z']) {
            const spec = contours[axis];
            if (!spec || !spec.show) continue;
            const values = axis === 'x' ? part.xs : axis === 'y' ? part.ys : part.zs, span = extent(values);
            let levels;
            if (isNum(spec.size) && spec.size > 0) { levels = []; for (let v = isNum(spec.start) ? spec.start : span[0]; v <= (isNum(spec.end) ? spec.end : span[1]) + 1e-9; v += spec.size) levels.push(v); }
            else levels = niceTicks(span[0], span[1], 10);
            const segments = [];
            for (let q = 0; q + 2 < indices.length; q += 3) {
              const tri = [indices[q], indices[q + 1], indices[q + 2]];
              for (const level of levels) {
                const cut = [];
                for (let e = 0; e < 3; e++) {
                  const a = tri[e], b = tri[(e + 1) % 3], va = values[a] - level, vb = values[b] - level;
                  if ((va < 0) === (vb < 0)) continue;
                  const k = va / (va - vb);
                  cut.push(positions[a * 3] + (positions[b * 3] - positions[a * 3]) * k, positions[a * 3 + 1] + (positions[b * 3 + 1] - positions[a * 3 + 1]) * k, positions[a * 3 + 2] + (positions[b * 3 + 2] - positions[a * 3 + 2]) * k);
                }
                if (cut.length === 6) segments.push(...cut);
              }
            }
            if (segments.length) scene.add(new LineSegments(new BufferGeometry()._build(segments, null, null), new M.LineBasicMaterial({ color: spec.color == null ? 'bg' : spec.color, linewidth: isNum(spec.width) ? spec.width : 1, transparent: true, opacity: 0.7 })));
          }
        };
      } else if (t.type === 'scatter3d') {
        const x = column(t, 'x'), n = x.length, y = column(t, 'y', n), z = column(t, 'z', n);
        for (let i = 0; i < n; i++) { part.xs.push(x[i]); part.ys.push(y[i]); part.zs.push(z[i]); }
        const mode = t.mode || (n < 20 ? 'lines+markers' : 'lines'), marker = t.marker || {}, line = t.line || {};
        for (const key of Object.keys(marker)) if (!['size', 'color', 'colorscale', 'reversescale', 'cmin', 'cmax', 'opacity', 'showscale', 'colorbar', 'sizemode', 'sizeref', 'sizemin'].includes(key)) kit.problem(`scatter3d.marker.${key} is ignored`);
        for (const key of Object.keys(line)) if (!['width', 'color', 'colorscale', 'reversescale', 'cmin', 'cmax', 'dash'].includes(key)) kit.problem(`scatter3d.line.${key} is ignored`);
        // One colour (a palette's, or the trace's turn in the palette) or one per point (numbers through a scale, or colours).
        const perPoint = (spec, own) => {
          if (!Array.isArray(spec) && !ArrayBuffer.isView(spec)) return null;
          if (Array.from(spec).every(v => typeof v === 'number')) {
            const auto = extent(spec), range = [isNum(own.cmin) ? own.cmin : auto[0], isNum(own.cmax) ? own.cmax : auto[1]], fn = scale(own.colorscale, range[0], range[1], !!own.reversescale);
            colourBar(fn, range, !!own.showscale);
            return Array.from(spec, v => fn(v));
          }
          return Array.from(spec, v => rgbOf(v));
        };
        const markerColours = perPoint(marker.color, marker), lineColours = perPoint(line.color, line);
        const markerColour = markerColours ? null : marker.color != null ? marker.color : hue, lineColour = lineColours ? null : line.color != null ? line.color : markerColours ? hue : markerColour;
        const middle = list => toHex(list[Math.floor(list.length / 2)] || [0.5, 0.5, 0.5]);
        part.swatch = mode.includes('markers') ? (markerColours ? middle(markerColours) : markerColour) : lineColours ? middle(lineColours) : lineColour;
        part.build = (world, scene) => {
          const at = [], good = [];
          for (let i = 0; i < n; i++) { good.push(isNum(x[i]) && isNum(y[i]) && isNum(z[i])); at.push(good[i] ? world(x[i], y[i], z[i]) : [0, 0, 0]); }
          if (mode.includes('lines')) {
            const positions = [], colors = [];
            for (let i = 0; i + 1 < n; i++) {
              if (!good[i] || !good[i + 1]) continue;
              positions.push(...at[i], ...at[i + 1]);
              if (lineColours) colors.push(...lineColours[i].slice(0, 3), ...lineColours[i + 1].slice(0, 3));
            }
            if (positions.length) {
              const g = new BufferGeometry()._build(positions, null, null);
              if (lineColours) g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
              const dash = { dash: [0.05, 0.03], dot: [0.012, 0.03], dashdot: [0.05, 0.03], longdash: [0.09, 0.04] }[line.dash];
              const options = Object.assign({ linewidth: isNum(line.width) ? line.width : 2 }, lineColours ? { vertexColors: true } : { color: lineColour }, see);
              scene.add(new LineSegments(g, dash ? new T.LineDashedMaterial(Object.assign(options, { dashSize: dash[0], gapSize: dash[1] })) : new M.LineBasicMaterial(options)));
            }
          }
          if (mode.includes('markers')) {
            // Points of one size share an object; many sizes (a bubble chart) fall into at most twelve.
            const sizes = Array.isArray(marker.size) || ArrayBuffer.isView(marker.size) ? Array.from(marker.size, v => (isNum(v) ? Math.max(0, v) : 0)) : null;
            const ref = isNum(marker.sizeref) && marker.sizeref > 0 ? marker.sizeref : 1;
            const span = sizes ? extent(sizes) : null, many = sizes && new Set(sizes).size > 12, groups = new Map();
            for (let i = 0; i < n; i++) {
              if (!good[i]) continue;
              let size = sizes ? sizes[i] : isNum(marker.size) ? marker.size : 8;
              if (many) size = span[0] + Math.round((size - span[0]) / ((span[1] - span[0]) || 1) * 11) / 11 * (span[1] - span[0]);
              if (sizes) size /= ref;
              if (!(size > 0)) continue;
              let g = groups.get(size);
              if (!g) groups.set(size, (g = { positions: [], colors: [] }));
              g.positions.push(...at[i]);
              if (markerColours) g.colors.push(...markerColours[i].slice(0, 3));
            }
            const alpha = isNum(marker.opacity) ? clamp(marker.opacity, 0, 1) * opacity : opacity;
            for (const [size, g] of groups) {
              const geometry = new BufferGeometry()._build(g.positions, null, null);
              if (markerColours) geometry.setAttribute('color', new BufferAttribute(new Float32Array(g.colors), 3));
              scene.add(new Points(geometry, new M.PointsMaterial(Object.assign({ size, sizeAttenuation: false, transparent: alpha < 1, opacity: alpha }, markerColours ? { vertexColors: true } : { color: markerColour }))));
            }
          }
          if (mode.includes('text') && t.text != null) {
            part.labels = [];
            for (let i = 0; i < n; i++) if (good[i]) { const text = Array.isArray(t.text) ? t.text[i] : t.text; if (text != null) part.labels.push({ at: at[i], text: String(text), position: t.textposition || 'top center' }); }
          }
        };
      } else if (t.type === 'mesh3d') {
        const x = column(t, 'x'), n = x.length, y = column(t, 'y', n), z = column(t, 'z', n);
        if (t.i == null || t.j == null || t.k == null) throw new Error('A mesh3d trace needs its triangles: i, j and k, the three corners\' indices of each (triangulating bare points, Plotly\'s alphahull and delaunayaxis, isn\'t in the format)');
        for (let q = 0; q < n; q++) { part.xs.push(x[q]); part.ys.push(y[q]); part.zs.push(z[q]); }
        const faces = Math.min(t.i.length, t.j.length, t.k.length), perFace = t.intensitymode === 'cell' || t.facecolor != null;
        let colours = null;
        if (t.intensity != null) {
          const auto = extent(t.intensity), range = [isNum(t.cmin) ? t.cmin : auto[0], isNum(t.cmax) ? t.cmax : auto[1]], fn = scale(t.colorscale, range[0], range[1], !!t.reversescale);
          colourBar(fn, range, t.showscale !== false);
          colours = Array.from(t.intensity, v => fn(v));
          part.swatch = toHex(fn((range[0] + range[1]) / 2));
        } else if (t.facecolor != null) colours = Array.from(t.facecolor, c => rgbOf(c));
        else if (t.vertexcolor != null) colours = Array.from(t.vertexcolor, c => (Array.isArray(c) ? c.map(v => v / (Math.max(...c.slice(0, 3)) > 1 ? 255 : 1)) : rgbOf(c)));
        else part.swatch = t.color != null ? t.color : hue;
        part.build = (world, scene) => {
          const positions = [], colors = [], indices = [];
          const corner = q => (isNum(x[q]) && isNum(y[q]) && isNum(z[q]) ? world(x[q], y[q], z[q]) : null);
          if (perFace) {
            // A colour per triangle: each triangle its own three vertices.
            for (let q = 0; q < faces; q++) {
              const p = [corner(t.i[q]), corner(t.j[q]), corner(t.k[q])], c = colours && colours[q] ? colours[q] : [1, 1, 1];
              if (p.some(v => !v)) continue;
              for (const v of p) { positions.push(v[0], v[1], v[2]); colors.push(c[0], c[1], c[2]); }
            }
          } else {
            for (let q = 0; q < n; q++) { const p = corner(q) || [0, 0, 0], c = colours && colours[q] ? colours[q] : [1, 1, 1]; positions.push(p[0], p[1], p[2]); colors.push(c[0], c[1], c[2]); }
            for (let q = 0; q < faces; q++) { const a = t.i[q], b = t.j[q], c = t.k[q]; if (corner(a) && corner(b) && corner(c)) indices.push(a, b, c); }
          }
          const g = new BufferGeometry()._build(positions, null, perFace ? null : indices);
          if (colours) g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
          scene.add(new Mesh(g, new M.MeshStandardMaterial(Object.assign({ side: DoubleSide, flatShading: !!t.flatshading || perFace }, colours ? { vertexColors: true } : { color: part.swatch }, see))));
        };
      } else {
        const x = column(t, 'x'), n = x.length, y = column(t, 'y', n), z = column(t, 'z', n), u = column(t, 'u', n), v = column(t, 'v', n), w = column(t, 'w', n);
        const norms = [];
        for (let q = 0; q < n; q++) { part.xs.push(x[q]); part.ys.push(y[q]); part.zs.push(z[q]); norms.push(Math.hypot(u[q], v[q], w[q])); }
        const auto = extent(norms), range = [isNum(t.cmin) ? t.cmin : Math.min(0, auto[0]), isNum(t.cmax) ? t.cmax : auto[1]], fn = scale(t.colorscale, range[0], range[1], !!t.reversescale);
        colourBar(fn, range, t.showscale !== false);
        part.swatch = toHex(fn((range[0] + range[1]) / 2));
        part.build = (world, scene, direction, size) => {
          const positions = [], colors = [], indices = [], sides = 10, biggest = auto[1] || 1;
          // The longest arrow is `sizeref` of the room each has (the plot's volume shared out); the rest in proportion.
          const room = Math.cbrt(size[0] * size[1] * size[2] / Math.max(1, n)), sizeref = isNum(t.sizeref) && t.sizeref > 0 ? t.sizeref : 1;
          const anchor = { tail: 0, tip: 1, center: 0.5, cm: 0.5 }[t.anchor] == null ? 0.5 : { tail: 0, tip: 1, center: 0.5, cm: 0.5 }[t.anchor];
          for (let q = 0; q < n; q++) {
            if (!(isNum(x[q]) && isNum(y[q]) && isNum(z[q]) && norms[q] > 0)) continue;
            const d = new Vector3(...direction(u[q], v[q], w[q]));
            const length = t.sizemode === 'absolute' ? d.length() * sizeref : 0.9 * room * sizeref * norms[q] / biggest;
            if (!(length > 0) || !isFinite(length)) continue;
            d.normalize();
            const p = new Vector3(...world(x[q], y[q], z[q])), base = p.clone().addScaledVector(d, -anchor * length), tip = base.clone().addScaledVector(d, length);
            const side = Math.abs(d.y) < 0.9 ? new Vector3(0, 1, 0) : new Vector3(1, 0, 0), a = new Vector3().crossVectors(d, side).normalize(), b = new Vector3().crossVectors(d, a), c = fn(norms[q]);
            const first = positions.length / 3, radius = 0.24 * length;
            positions.push(tip.x, tip.y, tip.z, base.x, base.y, base.z);
            for (let s = 0; s < sides; s++) { const ang = s / sides * Math.PI * 2, r = base.clone().addScaledVector(a, Math.cos(ang) * radius).addScaledVector(b, Math.sin(ang) * radius); positions.push(r.x, r.y, r.z); }
            for (let s = 0; s < sides + 2; s++) colors.push(c[0], c[1], c[2]);
            for (let s = 0; s < sides; s++) { const i0 = first + 2 + s, i1 = first + 2 + (s + 1) % sides; indices.push(first, i0, i1, first + 1, i1, i0); }
          }
          if (!positions.length) return;
          const g = new BufferGeometry()._build(positions, null, indices);
          g.setAttribute('color', new BufferAttribute(new Float32Array(colors), 3));
          scene.add(new Mesh(g, new M.MeshStandardMaterial(Object.assign({ vertexColors: true, side: DoubleSide, flatShading: true }, see))));
        };
      }
      parts.push(part);
    });

    // ----- the axes: ranges, the box's proportions, ticks
    const axes = ['x', 'y', 'z'].map(name => {
      const spec = ls[name + 'axis'] || {}, auto = extent(parts.flatMap(p => p[name + 's']));
      let range = Array.isArray(spec.range) && isNum(spec.range[0]) && isNum(spec.range[1]) && spec.range[0] !== spec.range[1] ? [spec.range[0], spec.range[1]] : auto;
      if (range[0] === range[1]) range = [range[0] - 1, range[1] + 1];
      const lo = Math.min(range[0], range[1]), hi = Math.max(range[0], range[1]);
      const ticks = Array.isArray(spec.tickvals) ? spec.tickvals.filter(v => v >= lo && v <= hi) : niceTicks(lo, hi, isNum(spec.nticks) ? spec.nticks : 5);
      return { name, range, lo, hi, ticks, ticktext: Array.isArray(spec.ticktext) ? spec.ticktext : null, tickvals: spec.tickvals, title: spec.title === undefined ? name : titleText(spec.title), grid: spec.showgrid !== false, labels: spec.showticklabels !== false, visible: spec.visible !== false };
    });
    const spans = axes.map(a => a.hi - a.lo);
    let mode = ls.aspectmode || (ls.aspectratio ? 'manual' : 'auto');
    if (mode === 'auto') mode = Math.max(...spans) / Math.min(...spans) <= 4 ? 'data' : 'cube';
    let size = [1, 1, 1];
    if (mode === 'data') { const mean = Math.cbrt(spans[0] * spans[1] * spans[2]); size = spans.map(s => s / mean); }
    else if (mode === 'manual') { const r = ls.aspectratio || {}; size = [num3(r.x), num3(r.y), num3(r.z)]; }
    else if (mode !== 'cube') throw new Error(`layout.scene.aspectmode "${mode}" isn't cube, data, manual or auto`);
    // Plotly's z is up; the scene's y is. A point of the data in the scene: each axis scaled into the box, then (x, y, z) → (x, z, −y).
    const unit = (v, i) => ((v - axes[i].range[0]) / (axes[i].range[1] - axes[i].range[0]) - 0.5) * size[i];
    const world = (x, y, z) => [unit(x, 0), unit(z, 2), -unit(y, 1)];
    const direction = (u, v, w) => [u / (axes[0].range[1] - axes[0].range[0]) * size[0], w / (axes[2].range[1] - axes[2].range[0]) * size[2], -v / (axes[1].range[1] - axes[1].range[0]) * size[1]];
    const fromPlotly = p => new Vector3(num3(p && p.x, 0), num3(p && p.z, 0), -num3(p && p.y, 0));

    const scene = new Scene();
    for (const part of parts) part.build(world, scene, direction, size);

    // ----- the camera: kept between draws, so a plot stays where the learner turned it
    const top = title ? 26 : 0, barWidth = bar ? 62 : 0;
    const rect = { x: 0, y: top, w: Math.max(40, W - barWidth), h: Math.max(40, H - top) };
    const cam = ls.camera || {}, setup = JSON.stringify([cam, size, rect]);
    const key = JSON.stringify([traces.map(t => [t.type, t.name == null ? null : String(t.name), (t.x || t.z || []).length]), title, W, H]);
    let kept = fig.plots.get(key);
    if (!kept || kept.setup !== setup) {
      // Plotly's default eye: (1.25, 1.25, 1.25), looking at the box's middle.
      const e = cam.eye || {}, eye = new Vector3(num3(e.x, 1.25), num3(e.z, 1.25), -num3(e.y, 1.25)), centre = fromPlotly(cam.center);
      // Wide enough for the box and its labels at Plotly's default eye; taller when the plot is narrow.
      const aspect = rect.w / rect.h, fov = 2 * Math.atan(Math.tan(27 * DEG) * Math.max(1, 1.15 / aspect)) / DEG;
      const ortho = cam.projection && cam.projection.type === 'orthographic';
      let camera;
      if (ortho) { const h = 2 * eye.distanceTo(centre) * Math.tan(fov * DEG / 2); camera = new OrthographicCamera(-h * aspect / 2, h * aspect / 2, h / 2, -h / 2, 0.01, 100); camera._height = h; }
      else camera = new PerspectiveCamera(fov, aspect, 0.01, 100);
      camera._auto = true;
      camera.position.copy(eye);
      camera.lookAt(centre);
      const turn = layout.dragmode !== false && ls.dragmode !== false;
      kept = { setup, camera, orbit: turn ? fig.orbit(camera, { target: centre, minDistance: 0.4, maxDistance: 20 }) : null };
      fig.plots.set(key, kept);
    }
    const camera = kept.camera;

    // ----- the box: the three faces behind the data, as grids
    const half = size.map(s => s / 2);
    // A point given by its place along each Plotly axis (box units), in the scene.
    const P = (x, y, z) => [x, z, -y];
    let boxKey = null, boxObjects = [], labelAt = [];
    function box() {
      const e = camera.position.clone().sub(kept.orbit ? kept.orbit.target : new Vector3()), eye = [e.x, -e.z, e.y];
      // Per axis: −1 or 1, the side of the box away from the camera.
      const back = eye.map(v => (v >= 0 ? -1 : 1));
      // The z axis's labels go on the upright edge that is further left on the screen.
      const zEdges = [[-back[0], back[1]], [back[0], -back[1]]].map(s => ({ s, x: fig.project(P(s[0] * half[0], s[1] * half[1], 0), camera).x }));
      const zSide = zEdges[0].x <= zEdges[1].x ? zEdges[0].s : zEdges[1].s;
      const keyNow = back.join() + '|' + zSide.join();
      if (keyNow === boxKey) return;
      boxKey = keyNow;
      for (const o of boxObjects) scene.remove(o);
      const grid = [], frame = [];
      const at = (i, v) => clamp(unit(v, i), -half[i], half[i]);
      const point = c => P(c[0], c[1], c[2]);
      for (let k = 0; k < 3; k++) {
        // The face across axis k, on its far side: lines of the other two axes' ticks, and its outline.
        const i = (k + 1) % 3, j = (k + 2) % 3, c = [0, 0, 0];
        c[k] = back[k] * half[k];
        const line = (out, a, b) => { out.push(...point(a), ...point(b)); };
        for (const [p, q] of [[i, j], [j, i]]) {
          if (!axes[p].visible || !axes[p].grid) continue;
          for (const v of axes[p].ticks) {
            const a = c.slice(), b = c.slice();
            a[p] = b[p] = at(p, v); a[q] = -half[q]; b[q] = half[q];
            line(grid, a, b);
          }
        }
        for (const [p, q] of [[i, j], [j, i]]) for (const s of [-1, 1]) { const a = c.slice(), b = c.slice(); a[p] = b[p] = s * half[p]; a[q] = -half[q]; b[q] = half[q]; line(frame, a, b); }
      }
      // Where each axis's ticks and title go: along one edge of the box's outline, pointing away from the box.
      labelAt = [];
      const edges = [
        { axis: 0, fixed: [null, -back[1], back[2]], out: [0, -back[1], 0] },
        { axis: 1, fixed: [-back[0], null, back[2]], out: [-back[0], 0, 0] },
        { axis: 2, fixed: [zSide[0], zSide[1], null], out: zSide[0] === -back[0] ? [zSide[0], 0, 0] : [0, zSide[1], 0] },
      ];
      for (const edge of edges) {
        const a = axes[edge.axis];
        if (!a.visible) continue;
        const on = v => edge.fixed.map((s, i) => (s == null ? v : s * half[i])), out = edge.out;
        const off = (c, d) => c.map((v, i) => v + out[i] * d);
        let widest = 0;
        a.ticks.forEach((v, n) => {
          const c = on(at(edge.axis, v)), label = a.ticktext && a.tickvals ? String(a.ticktext[a.tickvals.indexOf(v)] ?? '') : number(v);
          frame.push(...point(c), ...point(off(c, 0.025)));
          if (a.labels) { labelAt.push({ from: point(c), at: point(off(c, 0.075)), text: label, size: 11 }); widest = Math.max(widest, width(label, 11)); }
        });
        // The title goes past the tick labels: `clear` is how wide they are.
        if (a.title) labelAt.push({ from: point(on(0)), at: point(off(on(0), 0.075)), text: a.title, size: 12, title: true, clear: widest });
      }
      boxObjects = [];
      if (grid.length) boxObjects.push(new LineSegments(new BufferGeometry()._build(grid, null, null), new M.LineBasicMaterial({ color: 'line', linewidth: 1 })));
      if (frame.length) boxObjects.push(new LineSegments(new BufferGeometry()._build(frame, null, null), new M.LineBasicMaterial({ color: 'faint', linewidth: 1 })));
      for (const o of boxObjects) { o.renderOrder = -1; scene.add(o); }
    }
    const number = v => { try { return f.num(v); } catch (e) { return String(+(+v).toFixed(3)); } };
    const width = (content, size) => { try { return +kit.measure(String(content), { 'font-size': size }).width || 0; } catch (e) { return String(content).length * size * 0.55; } };

    // ----- the words: tick labels, titles, text markers, the colour bar, the legend (2D shapes, placed by projecting)
    const resolved = (kind, style) => { const r = kit.resolve(kind, style); return Array.isArray(r) ? r[0] : r; };
    const text = (x, y, content, style) => ({ k: 'text', x, y, spans: [{ t: String(content) }], s: resolved('text', style) });
    const swatch = (x, y, w, h, colour, rx) => ({ k: 'rect', x, y, w, h, s: Object.assign(resolved('rect', { fill: 'none', stroke: 'none', rx }), { fill: colour }) });
    function words() {
      const out = [], taken = [];
      // A tick's label that would sit on one already placed (where two axes meet at a corner) is left out.
      const free = (x, y, content, size, anchor) => {
        const w = width(content, size), left = anchor === 'middle' ? x - w / 2 : anchor === 'end' ? x - w : x, box = [left - 2, y - size, left + w + 2, y + 2];
        if (taken.some(t => box[0] < t[2] && t[0] < box[2] && box[1] < t[3] && t[1] < box[3])) return false;
        taken.push(box);
        return true;
      };
      for (const l of labelAt) {
        const a = fig.project(l.from, camera), b = fig.project(l.at, camera);
        if (!isFinite(b.x) || !isFinite(b.y)) continue;
        // Which way the label leaves the box on the screen decides how it is anchored.
        const dx = b.x - a.x, dy = b.y - a.y, far = Math.hypot(dx, dy) || 1, flat = Math.abs(dx) < Math.abs(dy) * 0.6;
        if (l.title) {
          // A title: further the same way, past the tick labels (their width when they run sideways, a line when they sit below or above).
          const ux = dx / far, uy = dy / far, reach = 14 + Math.abs(ux) * (l.clear + width(l.text, l.size) / 2) + Math.abs(uy) * 16;
          out.push(text(b.x + ux * reach, b.y + uy * reach + 4, l.text, { 'font-size': l.size, fill: 'ink', 'text-anchor': 'middle' }));
        } else {
          const anchor = flat ? 'middle' : dx > 0 ? 'start' : 'end', y = b.y + (dy > 0 && flat ? 9 : 4);
          if (free(b.x, y, l.text, l.size, anchor)) out.push(text(b.x, y, l.text, { 'font-size': l.size, fill: 'muted', 'text-anchor': anchor }));
        }
      }
      for (const part of parts) {
        for (const l of part.labels || []) {
          const p = fig.project(l.at, camera);
          if (!p.visible) continue;
          const where = l.position, dy = where.includes('top') ? -8 : where.includes('bottom') ? 16 : 4;
          out.push(text(p.x + (where.includes('left') ? -8 : where.includes('right') ? 8 : 0), p.y + dy, l.text, { 'font-size': 12, 'text-anchor': where.includes('left') ? 'end' : where.includes('right') ? 'start' : 'middle' }));
        }
      }
      if (title) out.push(text(0, 16, title, { 'font-size': 14, 'font-weight': 700 }));
      if (bar) {
        const x = W - barWidth + 14, y0 = top + 24, height = Math.max(40, H - top - 48), steps = 32;
        if (bar.title) out.push(text(x, y0 - 9, bar.title, { 'font-size': 11, fill: 'muted' }));
        for (let i = 0; i < steps; i++) out.push(swatch(x, y0 + height * (1 - (i + 1) / steps), 12, height / steps + 0.5, toHex(bar.fn(bar.range[0] + (bar.range[1] - bar.range[0]) * (i + 0.5) / steps)), 0));
        for (const v of niceTicks(bar.range[0], bar.range[1], 5)) out.push(text(x + 17, y0 + height * (1 - (v - bar.range[0]) / ((bar.range[1] - bar.range[0]) || 1)) + 4, number(v), { 'font-size': 11, fill: 'muted' }));
      }
      const named = parts.filter(p => p.t.name != null && p.t.showlegend !== false);
      if (layout.showlegend === undefined ? named.length > 1 : layout.showlegend) {
        named.forEach((p, i) => {
          const y = top + 8 + i * 18;
          out.push(swatch(W - barWidth - 150, y, 12, 12, typeof p.swatch === 'string' && p.swatch[0] !== '#' ? toHex(rgbOf(p.swatch)) : p.swatch, 3));
          out.push(text(W - barWidth - 132, y + 10, p.t.name, { 'font-size': 12, fill: 'muted' }));
        });
      }
      return out;
    }

    // ----- place it; and keep it turning with the camera, even where nothing redraws
    camera._rect = rect;
    box();
    if (!kept.fitted) {
      // Once, from where the plot starts: open the lens until the box and the words around it are all in.
      kept.fitted = true;
      const points = labelAt.map(l => (l.title ? l.at.map((v, i) => v + (v - l.from[i]) * 3.2) : l.at));
      for (const sx of [-1, 1]) for (const sy of [-1, 1]) for (const sz of [-1, 1]) points.push(P(sx * half[0], sy * half[1], sz * half[2]));
      const roomX = 1 - 2 * 30 / rect.w, roomY = 1 - 2 * 16 / rect.h;
      let need = 0;
      for (const p of points) {
        const q = fig.project(p, camera);
        need = Math.max(need, Math.abs((q.x - rect.x) / rect.w * 2 - 1) / roomX, Math.abs((q.y - rect.y) / rect.h * 2 - 1) / roomY);
      }
      if (need > 0 && isFinite(need)) {
        if (camera.isPerspectiveCamera) camera.fov = clamp(2 * Math.atan(Math.tan(camera.fov * DEG / 2) * need) / DEG, 5, 120);
        else { camera._height *= need; camera.top = camera._height / 2; camera.bottom = -camera.top; camera.right = camera.top * rect.w / rect.h; camera.left = -camera.right; }
        camera.updateProjectionMatrix();
      }
    }
    const seen = new Set();
    const shape = Object.assign({ k: 'scene3d' }, fig.flatten(scene, camera, rect, {}, problem => { if (!seen.has(problem)) { seen.add(problem); kit.problem(problem); } }));
    const handlers = {};
    if (kept.orbit) { handlers.drag = kept.orbit._drag; handlers.grab = kept.orbit._grab; fig.zoomHandlers(kept.orbit, shape, handlers); }
    kit.place(shape, handlers);
    fig.watch(camera);
    const group = kit.place({ k: 'group', transform: null, matrix: null, opacity: null, clip: null, children: words() });
    camera._views = new Map([['plot', () => { box(); Object.assign(shape, fig.flatten(scene, camera, rect, {}, null)); group.children = words(); }]]);
    fig.sweep('plot:' + key, shape);
    return { scene, camera, orbit: kept.orbit, box: rect, project: (x, y, z) => fig.project(world(x, y, z), camera) };
  }
  const num3 = (v, d = 1) => (isNum(v) ? v : d);

  // ================= registration =================

  function install(f, kit) {
    const lazy = () => figure3d(f, kit);
    f.three = o => lazy().three(o);
    f.render = (scene, camera, o) => lazy().render(scene, camera, o);
    f.orbit = (camera, o) => lazy().orbit(camera, o);
    f.project = (point, camera) => lazy().project(point, camera);
    f.unproject = (x, y, camera, plane) => lazy().unproject(x, y, camera, plane);
    f.label3d = (point, content, s) => lazy().label3d(point, content, s);
    f.faceText = (mesh, text, o) => lazy().faceText(mesh, text, o);
    f.fit = (camera, target, o) => lazy().fit(camera, target, o);
    // Colours a scale gave are exact; any other #hex is from outside the palette and lands on its nearest hue.
    let scaleFn = null;
    try { scaleFn = f.scale; } catch (e) { scaleFn = null; }
    if (typeof scaleFn === 'function') {
      f.scale = function () {
        const fn = scaleFn.apply(f, arguments);
        if (typeof fn !== 'function') return fn;
        const wrapped = v => { const c = fn(v); if (typeof c === 'string' && c[0] === '#') lazy().scaled.add(c.trim()); return c; };
        return Object.assign(wrapped, fn);
      };
    }
    // f.plot hands the 3D traces over; everything else goes where it went.
    let plot = null;
    try { plot = f.plot; } catch (e) { plot = null; }
    f.plot = (data, layout) => {
      if (has3d(data)) return plot3d(f, kit, data, layout);
      if (typeof plot !== 'function') throw new Error('f.plot draws only 3D traces here (scatter3d, surface, mesh3d, cone): the charts module isn\'t loaded');
      return plot.call(f, data, layout);
    };
  }

  const Core = global.ExplainerCore;
  if (Core && typeof Core.extend === 'function') Core.extend(install, { topic: '3d' });
  if (Core) Core.plot3d = plot3d;
  // For the engine's hosts and tests: the installer, and whether a plot's data is 3D.
  global.ExplainerScene3d = { install, plot3d, has3d, traces: TRACES_3D.slice() };
})(typeof globalThis !== 'undefined' ? globalThis : this);

// ===== scene3d-raster.js =====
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

// ===== browser.js =====
/* Notolibra explainer runtime: the browser host (format version 4).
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
  const HUES = { blue: '#60a5fa', green: '#4ade80', red: '#f87171', cyan: '#22d3ee', pink: '#f472b6', violet: '#c4b5fd', orange: '#fb923c', yellow: '#facc15' };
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
.blue { color: var(--blue); } .green { color: var(--green); } .red { color: var(--red); } .cyan { color: var(--cyan); } .pink { color: var(--pink); } .violet { color: var(--violet); } .orange { color: var(--orange); } .yellow { color: var(--yellow); } .muted { color: var(--muted); }
hr { border: 0; border-top: 1px solid var(--line); margin: 28px 0; }
img { max-width: 100%; border-radius: 10px; }

.columns { display: grid; gap: 18px; margin: 20px 0; align-items: start; }
.grid { display: grid; gap: 18px; margin: 20px 0; align-items: start; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); }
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
figure svg .label, .label-ruler { font-family: var(--sans); line-height: 1.4; overflow-wrap: break-word; }
figure svg .label code, .label-ruler code { font-size: .85em; }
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
  const COLOUR_CLASSES = ['blue', 'green', 'red', 'cyan', 'pink', 'violet', 'orange', 'yellow', 'muted'];
  const TAGS = {
    header: [], section: [], h1: [], h2: [], h3: [], h4: [],
    p: ['kicker', 'byline', 'note', 'legend'], ul: ['checklist'], ol: [], li: [],
    aside: ['definition', 'remark', 'checkpoint'], div: ['columns', 'card', 'grid'],
    figure: ['small', 'wide'], figcaption: [], script: [],
    pre: ['output', 'mermaid'], table: ['numbers'], thead: [], tbody: [], tr: ['current'], th: COLOUR_CLASSES, td: COLOUR_CLASSES,
    details: [], summary: [], img: [], hr: [],
    'quiz-link': [], 'stop-watch': [], 'term-link': [],
    a: [], b: COLOUR_CLASSES, strong: COLOUR_CLASSES, i: COLOUR_CLASSES, em: COLOUR_CLASSES,
    code: COLOUR_CLASSES, span: COLOUR_CLASSES, sub: [], sup: [], br: [], kbd: [], s: [], u: [],
  };
  const ATTRIBUTES = {
    a: ['href', 'download', 'data-copy'], img: ['src', 'alt', 'width'], th: ['colspan', 'rowspan'], td: ['colspan', 'rowspan'],
    div: ['data-widths', 'data-columns', 'data-gap'], li: ['data-minutes'], details: ['open'],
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
  const SVG_NAMES = { width: 'stroke-width', dash: 'stroke-dasharray', dashoffset: 'stroke-dashoffset', linecap: 'stroke-linecap', linejoin: 'stroke-linejoin', opacity: 'opacity', fillOpacity: 'fill-opacity', strokeOpacity: 'stroke-opacity', rx: 'rx', size: 'font-size', weight: 'font-weight', style: 'font-style', anchor: 'text-anchor', spacing: 'letter-spacing', cursor: 'cursor' };
  const SVG = 'http://www.w3.org/2000/svg';
  const svgEl = (tag, attrs, parent) => {
    const e = document.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attrs || {})) if (v != null) e.setAttribute(k, v);
    if (parent) parent.appendChild(e);
    return e;
  };
  // A palette name as its CSS variable; a computed colour (#rrggbb[aa]) as written, as is
  // anything else (reported by the engine).
  const colourCss = v => typeof v === 'string' && COLOURS.has(v) ? `var(--${v})` : v;
  // The app's dark depth shadow (`shadow: true`): never coloured.
  const SHADOW = 'drop-shadow(0 3px 5px rgba(0, 0, 0, .5))';
  // A paint (a gradient or hatch) as an element in the drawing's <defs>; gives its url().
  function paintCss(p, ctx) {
    if (!ctx) return 'none';
    const id = `${ctx.id}-p${ctx.n++}`;
    if (p.k === 'hatch') {
      // Parallel lines `gap` apart, `angle` degrees anticlockwise from the horizontal.
      const pat = svgEl('pattern', { id, patternUnits: 'userSpaceOnUse', width: p.gap, height: p.gap, patternTransform: `rotate(${-p.angle})` }, ctx.defs);
      svgEl('line', { x1: 0, y1: p.gap / 2, x2: p.gap, y2: p.gap / 2, stroke: p.stroke, 'stroke-width': p.width }, pat);
    } else {
      const units = p.units === 'user' ? 'userSpaceOnUse' : 'objectBoundingBox';
      const g = p.k === 'radial'
        ? svgEl('radialGradient', { id, gradientUnits: units, cx: p.cx, cy: p.cy, r: p.r }, ctx.defs)
        : svgEl('linearGradient', { id, gradientUnits: units, x1: p.x1, y1: p.y1, x2: p.x2, y2: p.y2 }, ctx.defs);
      for (const [offset, colour] of p.stops) svgEl('stop', { offset, 'stop-color': colour }, g);
    }
    return `url(#${id})`;
  }
  function applyStyle(e, s, ctx) {
    for (const [k, v] of Object.entries(s || {})) {
      if (k === 'fill' || k === 'stroke') e.style.setProperty(k, v && typeof v === 'object' ? paintCss(v, ctx) : colourCss(v));
      else if (k === 'font') e.style.fontFamily = FONTS[v] || v;
      else if (k === 'shadow') { if (v) e.style.filter = SHADOW; }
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
    applyStyle(t, s, null);
    setSpans(t, spans);
    const box = t.getBBox();
    t.remove();
    return { width: box.width, height: box.height };
  }

  // A label's HTML (f.label) laid out off screen, `width` wide or as wide as it needs: its size.
  const labelSizes = new Map();
  function measureHtml(html, width, size) {
    const key = `${mathReady ? 1 : 0}|${size}|${width}|${html}`;
    const kept = labelSizes.get(key);
    if (kept) return kept;
    const div = document.createElement('div');
    div.className = 'label-ruler';
    div.style.cssText = `position:absolute;left:-9999px;top:0;visibility:hidden;font-size:${size}px;width:${width == null ? 'max-content' : width + 'px'}`;
    document.body.appendChild(div);
    showHtml(div, html);
    const box = div.getBoundingClientRect(), out = { width: width == null ? Math.ceil(box.width) : width, height: Math.ceil(box.height) };
    div.remove();
    if (labelSizes.size > 500) labelSizes.clear();
    labelSizes.set(key, out);
    return out;
  }
  // The theme's palette as the engine takes it (colours are computed there): the page's CSS variables.
  let shownPalette = null;
  function palette() {
    if (shownPalette) return shownPalette;
    const css = getComputedStyle(document.documentElement), out = {};
    for (const [name, house] of [...Object.entries(HUES), ...Object.entries(NEUTRALS)]) {
      const v = css.getPropertyValue('--' + name).trim(), m = /^rgba?\(([^)]+)\)$/.exec(v);
      out[name] = /^#[0-9a-f]{3,8}$/i.test(v) ? v : m ? '#' + m[1].split(/[\s,/]+/).slice(0, 3).map(n => Math.round(parseFloat(n)).toString(16).padStart(2, '0')).join('') : house;
    }
    return (shownPalette = out);
  }
  // A picture's pixels (a frame's { width, height, rgba }) as a data URL, through a canvas.
  const pictures = new Map();
  function pixelsUrl(pixels) {
    let url = pictures.get(pixels.rgba);
    if (url) return url;
    const canvas = document.createElement('canvas');
    canvas.width = pixels.width; canvas.height = pixels.height;
    const bytes = Uint8ClampedArray.from(atob(pixels.rgba), c => c.charCodeAt(0));
    canvas.getContext('2d').putImageData(new ImageData(bytes, pixels.width, pixels.height), 0, 0);
    url = canvas.toDataURL('image/png');
    if (pictures.size > 64) pictures.clear();
    pictures.set(pixels.rgba, url);
    return url;
  }

  const engine = ExplainerCore.create({
    measure: measureText,
    measureHtml,
    palette,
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

  // What a shape answers to: its handler ids (the engine keeps the functions), and its tooltip.
  function interactive(e, sh, ctx) {
    if (sh.drag != null || sh.click != null || sh.hover != null || sh.wheel != null) {
      e.__h = { drag: sh.drag, click: sh.click, hover: sh.hover, wheel: sh.wheel };
      // Which kinds the drawing has at all: it listens for no others.
      if (sh.hover != null) ctx.kinds.hover = true;
      if (sh.wheel != null) ctx.kinds.wheel = true;
    }
    if (sh.cursor) e.style.cursor = sh.cursor;
    if (sh.title != null) svgEl('title', {}, e).textContent = sh.title;
  }
  // ctx: { id, n, defs, kinds }: the drawing's <defs>, for paints and clips; the kinds of handler its shapes carry.
  function drawShapes(parent, shapes, ctx) {
    for (const sh of shapes) {
      let e;
      if (sh.k === 'group') {
        const tr = sh.transform, t = [];
        // Version 3's frames carried translate, scale and rotate apart.
        if (tr && tr.translate) t.push(`translate(${tr.translate[0]},${tr.translate[1]})`);
        if (tr && tr.scale) t.push(`scale(${tr.scale})`);
        if (tr && tr.rotate) t.push(`rotate(${tr.rotate})`);
        if (sh.matrix) t.push(`matrix(${sh.matrix.join(' ')})`);
        const g = svgEl('g', { transform: t.join(' ') || null, opacity: sh.opacity }, parent);
        if (sh.clip) {
          const id = `${ctx.id}-c${ctx.n++}`, clip = svgEl('clipPath', { id }, ctx.defs), c = sh.clip;
          if (c.rect) svgEl('rect', { x: c.rect[0], y: c.rect[1], width: c.rect[2], height: c.rect[3], rx: c.rect[4] }, clip);
          else if (c.circle) svgEl('circle', { cx: c.circle[0], cy: c.circle[1], r: c.circle[2] }, clip);
          else if (c.path) svgEl('path', { d: c.path }, clip);
          g.setAttribute('clip-path', `url(#${id})`);
        }
        drawShapes(g, sh.children, ctx);
        continue;
      }
      if (sh.k === 'math') { drawMath(parent, sh); continue; }
      if (sh.k === 'label') { drawLabel(parent, sh, ctx); continue; }
      if (sh.k === 'line') e = svgEl('line', { x1: sh.x1, y1: sh.y1, x2: sh.x2, y2: sh.y2 }, parent);
      else if (sh.k === 'rect') e = svgEl('rect', { x: sh.x, y: sh.y, width: sh.w, height: sh.h }, parent);
      else if (sh.k === 'circle') e = svgEl('circle', { cx: sh.cx, cy: sh.cy, r: sh.r }, parent);
      else if (sh.k === 'ellipse') e = svgEl('ellipse', { cx: sh.cx, cy: sh.cy, rx: sh.rx, ry: sh.ry }, parent);
      else if (sh.k === 'path') e = svgEl('path', { d: sh.d }, parent);
      else if (sh.k === 'polyline' || sh.k === 'polygon') e = svgEl(sh.k, { points: sh.points.map(p => p.join(',')).join(' ') }, parent);
      else if (sh.k === 'text') e = svgEl('text', { x: sh.x, y: sh.y }, parent);
      else if (sh.k === 'image') {
        e = svgEl('image', { x: sh.x, y: sh.y, width: sh.w, height: sh.h, preserveAspectRatio: 'none', href: sh.pixels ? pixelsUrl(sh.pixels) : sh.src }, parent);
        if (!sh.smooth) e.style.imageRendering = 'pixelated';
      } else continue;
      applyStyle(e, sh.s, ctx);
      if (sh.k === 'text') setSpans(e, sh.spans);
      interactive(e, sh, ctx);
    }
  }
  // A rich label: the format's inline HTML in a foreignObject, its box placed on (x, y) by its anchor.
  function drawLabel(parent, sh, ctx) {
    const m = measureHtml(sh.html, sh.width, sh.size), [ax, ay] = sh.anchor;
    const fo = svgEl('foreignObject', { x: sh.x - ax * m.width, y: sh.y - ay * m.height, width: m.width, height: m.height + 2 }, parent);
    const div = document.createElement('div');
    div.className = 'label';
    div.style.cssText = `font-size:${sh.size}px;text-align:${ax === 0 ? 'left' : ax === 1 ? 'right' : 'center'}`;
    div.style.color = colourCss(sh.fill);
    fo.appendChild(div);
    showHtml(div, sh.html);
    interactive(fo, sh, ctx);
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

    let shownReadout = null, dragging = null, timer = null, raf = null, shownKinds = {};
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
      shownKinds = {};
      drawShapes(svg, fr.shapes, { id: `fig${index}`, n: 0, defs: svgEl('defs', {}, svg), kinds: shownKinds });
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

    // The pointer in the drawing's coordinates, and the nearest shape under it that answers to `kind`.
    const pointerAt = ev => { const p = svg.createSVGPoint(); p.x = ev.clientX; p.y = ev.clientY; return p.matrixTransform(svg.getScreenCTM().inverse()); };
    // Each kind of handler goes to the topmost shape under the pointer that has one (as the app's does):
    // a click lands on a button drawn over a wheel's zone, and the wheel still reaches the zone.
    const target = (ev, kind) => {
      for (let e of document.elementsFromPoint(ev.clientX, ev.clientY)) {
        if (!svg.contains(e)) continue;
        while (e && e !== svg && !(e.__h && e.__h[kind] != null)) e = e.parentNode;
        if (e && e !== svg) return e.__h[kind];
      }
      return null;
    };
    // A press: a handle is grabbed (and dragged by the moves that follow); a release where it went down is a click.
    let pressed = null, hovered = null;
    svg.addEventListener('pointerdown', ev => {
      const drag = target(ev, 'drag'), click = target(ev, 'click');
      if (drag == null && click == null) return;
      pressed = { x: ev.clientX, y: ev.clientY };
      if (drag != null) {
        dragging = drag;
        engine.event(index, { k: 'grab', handle: dragging });
        svg.setPointerCapture(ev.pointerId);
      }
      ev.preventDefault();
    });
    svg.addEventListener('pointermove', ev => {
      const q = pointerAt(ev);
      if (dragging != null) { send({ k: 'drag', handle: dragging, x: q.x, y: q.y }); return; }
      // `hover`: told where the pointer is while it's over the shape, and (null, null) when it leaves.
      if (!shownKinds.hover && hovered == null) return;
      const over = target(ev, 'hover');
      if (over == null && hovered == null) return;
      hovered = over;
      send({ k: 'hover', handle: over, x: q.x, y: q.y });
    });
    svg.addEventListener('pointerleave', () => { if (hovered != null && dragging == null) { hovered = null; send({ k: 'hover', handle: null }); } });
    svg.addEventListener('pointerup', ev => {
      const was = pressed;
      dragging = pressed = null;
      if (!was || Math.hypot(ev.clientX - was.x, ev.clientY - was.y) > 4) return;
      // The drawing may have been drawn again since the press: the shape under the pointer now.
      const click = target(ev, 'click');
      if (click != null) { const q = pointerAt(ev); send({ k: 'press', handle: click, x: q.x, y: q.y }); }
    });
    svg.addEventListener('pointercancel', () => { dragging = pressed = null; });
    // `wheel`: the shape takes the scroll, so the page doesn't.
    svg.addEventListener('wheel', ev => {
      const wheel = shownKinds.wheel ? target(ev, 'wheel') : null;
      if (wheel == null) return;
      ev.preventDefault();
      const q = pointerAt(ev);
      send({ k: 'wheel', handle: wheel, dy: ev.deltaY, x: q.x, y: q.y });
    }, { passive: false });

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
