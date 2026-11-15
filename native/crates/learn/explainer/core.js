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
