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
