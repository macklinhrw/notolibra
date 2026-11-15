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
