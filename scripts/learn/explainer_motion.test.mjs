#!/usr/bin/env node
// The figure engine's motion (motion.js), run in Node with a stub host whose
// clock the tests move: eases at known points, timeline arithmetic against
// values worked out by hand (GSAP's position parameter, repeats and yoyo,
// stagger, seek and progress), the play control on a timeline with its scrub
// track, shapes that move between draws (keys and transitions), reduced
// motion, and the figure no longer ticking once nothing runs.
//
//   node scripts/learn/explainer_motion.test.mjs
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
// Values from the engine's own global, compared as the plain data hosts get.
const plain = v => v === undefined ? null : JSON.parse(JSON.stringify(v, (k, x) => x === undefined ? null : x));
const same = (a, b, message) => assert.deepEqual(plain(a), plain(b), message);
const near = (a, b, message, eps = 1e-6) => assert.ok(Math.abs(a - b) <= eps, `${message || ''} ${a} isn't ${b}`);

// A fresh engine with a clock the test moves (milliseconds).
function engine(overrides = {}) {
  const sandbox = {};
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox, { filename: 'engine.js' });
  const state = { now: 0, reduced: false };
  const host = Object.assign({
    measure: spans => ({ width: spans.reduce((a, s) => a + s.t.length * 8, 0), height: 16 }),
    measureHtml: (html, width) => ({ width: width ?? 120, height: 40 }),
    now: () => state.now,
    label: () => null,
    checked: () => null,
    reducedMotion: () => state.reduced,
  }, overrides);
  const core = sandbox.ExplainerCore.create(host);
  return {
    core, state, Core: sandbox.ExplainerCore,
    mount(options, setup) { const i = core.define(options, setup); return [i, core.mount(i)]; },
    // Moves the clock by `ms` and ticks: the frame, or null.
    step(i, ms) { state.now += ms; return core.tick(i); },
    // Ticks every 1/60 s for `ms`; the frames it gave.
    run(i, ms) { const frames = []; for (let t = 0; t < ms - 1e-6; t += 1000 / 60) { const fr = this.step(i, Math.min(1000 / 60, ms - t)); if (fr) frames.push(fr); } return frames; },
  };
}
const flat = shapes => shapes.flatMap(s => s.k === 'group' ? [s, ...flat(s.children)] : [s]);
const find = (frame, k) => flat(frame.shapes).filter(s => s.k === k);

// ---------- easing ----------
test('GSAP\'s eases at known points', () => {
  const e = engine();
  let ease;
  e.mount({ width: 100, height: 100 }, f => { ease = f.ease; });
  near(ease('none')(0.3), 0.3);
  near(ease('power1.out')(0.5), 0.75);
  near(ease('power2.out')(0.5), 0.875);
  near(ease('power2.in')(0.5), 0.125);
  near(ease('power2.inOut')(0.25), 0.0625);
  near(ease('power2.inOut')(0.75), 0.9375);
  near(ease('power3.in')(0.5), 0.0625);
  near(ease('power4.out')(0.5), 1 - 0.5 ** 5);
  near(ease('sine.out')(0.5), Math.SQRT1_2);
  near(ease('sine.inOut')(0.5), 0.5);
  near(ease('expo.in')(0.5), 2 ** -5);
  near(ease('expo.out')(0.5), 1 - 2 ** -5);
  near(ease('circ.in')(0.6), 0.2);
  near(ease('back.in')(0.5), 0.25 * (2.70158 * 0.5 - 1.70158));
  near(ease('back.out(3)')(0.5), 1 + 0.25 * (4 * -0.5 + 3));
  near(ease('bounce.out')(0.5), 0.765625);
  near(ease('bounce.in')(0.5), 1 - 0.765625);
  // Each starts at 0 and ends at 1; the bare name is its .out, as in GSAP.
  for (const name of e.Core.EASES) { near(ease(name)(0), 0, name, 1e-9); near(ease(name)(1), 1, name, 1e-9); }
  for (const family of ['power2', 'sine', 'expo', 'circ', 'back', 'elastic', 'bounce']) near(ease(family)(0.37), ease(family + '.out')(0.37), family);
  assert.ok(ease('elastic.out')(0.1) > 1, 'elastic overshoots');
  assert.ok(ease('back.out')(0.6) > 1, 'back overshoots');
  // GSAP's other spellings.
  near(ease('Power2.easeOut')(0.5), 0.875);
  near(ease('quad.in')(0.5), 0.25);
  near(ease('cubic.inOut')(0.25), 0.0625);
  const own = t => t * t;
  assert.equal(ease(own), own, 'a function is itself');
});
test('CSS\'s eases: the named curves, cubic-bezier and steps', () => {
  const e = engine();
  let ease;
  e.mount({ width: 100, height: 100 }, f => { ease = f.ease; });
  near(ease('linear')(0.3), 0.3);
  near(ease('ease')(0.5), 0.8024, 'ease', 2e-4);
  near(ease('ease-in')(0.5), 0.3154, 'ease-in', 2e-4);
  near(ease('ease-out')(0.5), 0.6846, 'ease-out', 2e-4);
  near(ease('ease-in-out')(0.5), 0.5, 'ease-in-out', 1e-6);
  near(ease('cubic-bezier(0.25, 0.1, 0.25, 1)')(0.5), ease('ease')(0.5));
  near(ease('cubic-bezier(0, 0, 1, 1)')(0.42), 0.42, 'a straight bezier', 1e-6);
  near(ease('steps(4)')(0.3), 0.25);
  near(ease('steps(4)')(0.75), 0.75);
  near(ease('steps(4)')(0.999), 0.75);
  near(ease('steps(4, start)')(0.3), 0.5);
});
test('an ease the format lacks names the nearest', () => {
  const e = engine();
  const [, fr] = e.mount({ width: 100, height: 100 }, f => { f.ease('pwer2.out'); });
  assert.match(fr.error, /"pwer2\.out" isn't an ease the format has; nearest: power2\.out/);
  assert.match(fr.error, /GSAP's none, power1 to power4.*CSS's linear, ease/);
});

// ---------- tweens ----------
test('f.to tweens a plain object\'s numbers by the host\'s clock, and the figure stops ticking at the end', () => {
  const e = engine();
  const s = { x: 0, r: 10 }, calls = [];
  let draws = 0;
  const [i] = e.mount({ width: 100, height: 100 }, f => {
    f.to(s, { x: 100, r: 20, duration: 1, ease: 'none', onStart: () => calls.push('start'), onUpdate: () => calls.push('update'), onComplete: () => calls.push('complete') });
    return () => { draws++; f.circle(s.x, 50, s.r); };
  });
  assert.ok(e.core.pending(i) && e.core.animating(i), 'ticking while it runs');
  let fr = e.step(i, 250);
  near(find(fr, 'circle')[0].cx, 25); near(find(fr, 'circle')[0].r, 12.5);
  fr = e.step(i, 250);
  near(find(fr, 'circle')[0].cx, 50);
  assert.equal(calls[0], 'start');
  fr = e.step(i, 600);
  near(find(fr, 'circle')[0].cx, 100);
  same([calls.filter(c => c === 'start').length, calls.filter(c => c === 'complete').length, calls.at(-1)], [1, 1, 'complete']);
  assert.ok(!e.core.pending(i) && !e.core.animating(i), 'no longer ticking once it has ended');
  assert.equal(e.step(i, 100), null, 'a tick with nothing running gives no frame');
  assert.equal(draws, 4, 'the mount and one draw per tick');
});
test('the default tween is half a second on power1.out, as GSAP\'s; delay waits first', () => {
  const e = engine();
  const s = { x: 0 }, d = { x: 0 };
  const [i] = e.mount({ width: 100, height: 100 }, f => { f.to(s, { x: 100 }); f.to(d, { x: 100, delay: 0.2, duration: 0.2, ease: 'none' }); return () => {}; });
  e.step(i, 100);
  near(s.x, 100 * (1 - 0.8 ** 2)); near(d.x, 0);
  e.step(i, 150);
  near(s.x, 75); near(d.x, 25);
  e.step(i, 250);
  near(s.x, 100); near(d.x, 100);
});
test('repeat and yoyo', () => {
  const e = engine();
  const s = { x: 0 }, once = { x: 0 };
  let tw, back;
  e.mount({ width: 100, height: 100 }, f => {
    tw = f.to(s, { x: 100, duration: 1, ease: 'none', repeat: 2, yoyo: true, paused: true });
    back = f.to(once, { x: 100, duration: 1, ease: 'none', repeat: 1, yoyo: true, paused: true });
  });
  assert.equal(tw.duration(), 1); assert.equal(tw.totalDuration(), 3);
  tw.seek(0.5); near(s.x, 50);
  tw.seek(1.25); near(s.x, 75);      // on its way back
  tw.seek(1.75); near(s.x, 25);
  tw.seek(2.5); near(s.x, 50);       // forward again
  tw.seek(3); near(s.x, 100);
  near(tw.time(), 1); near(tw.totalTime(), 3); near(tw.totalProgress(), 1);
  back.seek(2); near(once.x, 0);     // an odd count of yoyos ends where it began
  // Without yoyo each repeat starts over; repeatDelay waits between them.
  const e2 = engine(), r = { x: 0 };
  let rep;
  e2.mount({ width: 100, height: 100 }, f => { rep = f.to(r, { x: 100, duration: 1, ease: 'none', repeat: 1, repeatDelay: 0.5, paused: true }); });
  assert.equal(rep.totalDuration(), 2.5);
  rep.seek(1.2); near(r.x, 100);     // waiting, at its end
  rep.seek(1.75); near(r.x, 25);
  rep.seek(2.5); near(r.x, 100);
});
test('repeat: -1 runs for ever, and keeps the figure ticking', () => {
  const e = engine();
  const s = { a: 0 };
  let tw;
  const [i] = e.mount({ width: 100, height: 100 }, f => { tw = f.to(s, { a: 360, duration: 2, ease: 'none', repeat: -1 }); return () => {}; });
  e.step(i, 500); near(s.a, 90);
  e.step(i, 2000); near(s.a, 90);
  e.step(i, 7000); near(s.a, 270);
  assert.ok(e.core.animating(i));
  tw.pause();
  e.step(i, 16);
  assert.ok(!e.core.animating(i) && !e.core.pending(i), 'paused: no ticks');
  tw.play(); assert.ok(e.core.animating(i));
  tw.kill(); e.step(i, 16);
  assert.ok(!e.core.animating(i));
});
test('from, fromTo and set; relative values', () => {
  const e = engine();
  const a = { x: 100 }, b = { x: 5 }, c = { x: 1, y: 2 }, d = { x: 10 };
  const [i] = e.mount({ width: 100, height: 100 }, f => {
    f.from(a, { x: 0, duration: 1, ease: 'none' });
    f.fromTo(b, { x: 20 }, { x: 40, duration: 1, ease: 'none' });
    f.set(c, { x: 7, y: 9 });
    f.to(d, { x: '+=30', duration: 1, ease: 'none' });
    return () => {};
  });
  same([a.x, b.x, c.x, c.y], [0, 20, 7, 9], 'from and fromTo start where they say at once; set is at once');
  e.step(i, 500);
  near(a.x, 50); near(b.x, 30); near(d.x, 25);
  e.step(i, 600);
  same([a.x, b.x, d.x], [100, 40, 40]);
});
test('stagger gives each target its own start', () => {
  const e = engine();
  const dots = [{ y: 0 }, { y: 0 }, { y: 0 }], mid = [{ y: 0 }, { y: 0 }, { y: 0 }, { y: 0 }];
  let tw, centre;
  e.mount({ width: 100, height: 100 }, f => {
    tw = f.to(dots, { y: 100, duration: 1, ease: 'none', stagger: 0.2, paused: true });
    centre = f.to(mid, { y: 100, duration: 1, ease: 'none', stagger: { each: 0.1, from: 'center' }, paused: true });
  });
  near(tw.duration(), 1.4);
  tw.seek(0.6);
  dots.forEach((d, k) => near(d.y, [60, 40, 20][k], `dot ${k}`));
  tw.seek(1.4);
  same(dots.map(d => d.y), [100, 100, 100]);
  centre.seek(0.5);
  mid.forEach((d, k) => near(d.y, [40, 50, 50, 40][k], `from the centre, ${k}`));
});
test('a colour tweens through the palette, and is its name again at each end', () => {
  const e = engine();
  const s = { fill: 'blue', stroke: 'none' };
  let tw, kit;
  const [i, first] = e.mount({ width: 100, height: 100 }, f => {
    kit = f._kit;
    tw = f.to(s, { fill: 'red', stroke: 'green', duration: 1, ease: 'none', paused: true });
    return () => f.rect(0, 0, 10, 10, { fill: s.fill, stroke: s.stroke });
  });
  assert.equal(find(first, 'rect')[0].s.fill, 'blue');
  tw.seek(0.5);
  const fr = e.core.event(i, { k: 'redraw' });
  // Half-way between #60a5fa and #f87171.
  assert.match(find(fr, 'rect')[0].s.fill, /^#ac8bb[56]$/);
  assert.match(find(fr, 'rect')[0].s.stroke, /^#4ade80[78]\w$/, 'none fades in as the colour, clear');
  same(fr.problems, [], 'a colour on its way is one a style takes');
  tw.seek(1);
  same([s.fill, s.stroke], ['red', 'green']);
  tw.seek(0);
  same([s.fill, s.stroke], ['blue', 'none']);
});
test('what a tween can\'t move is said', () => {
  const e = engine();
  let [, fr] = e.mount({ width: 100, height: 100 }, f => { f.to('.box', { x: 100 }); });
  assert.match(fr.error, /f\.to moves the numbers of a plain object.*no elements or selectors/);
  let i;
  [i, fr] = e.mount({ width: 100, height: 100 }, f => { f.to({ label: 'a' }, { label: 'b', duration: 1 }); return () => {}; });
  fr = e.step(i, 100);
  assert.match(fr.error, /a tween moves numbers and the palette's colours: "label" goes from "a" to "b"/);
  [i, fr] = e.mount({ width: 100, height: 100 }, f => { f.to({ x: 1 }, { y: 5, duration: 1 }); return () => {}; });
  fr = e.step(i, 100);
  assert.ok(fr.problems.some(p => /a tween's "y" isn't on its target/.test(p)), JSON.stringify(fr.problems));
  [, fr] = e.mount({ width: 100, height: 100 }, f => { f.zoomTo({}, {}); });
  assert.match(fr.error, /f\.zoomTo isn't in the format/);
});

// ---------- timelines ----------
test('GSAP\'s position parameter', () => {
  const e = engine();
  let tl;
  const o = { a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, h: 0, i: 0, j: 0 };
  e.mount({ width: 100, height: 100 }, f => {
    tl = f.timeline({ paused: true, defaults: { duration: 1, ease: 'none' } });
    tl.to(o, { a: 1 })                       // 0, at the end of an empty timeline
      .to(o, { b: 1 }, '+=0.5')              // 1.5: half a second after the end
      .to(o, { c: 1 }, '<')                  // 1.5: with the one before
      .to(o, { d: 1, duration: 0.5 }, '<0.3') // 1.8: 0.3 after the start of the one before
      .to(o, { e: 1 }, '>')                  // 2.3: at the end of the one before
      .to(o, { f: 1 }, '-=0.1')              // 3.2: overlapping the end by 0.1
      .addLabel('mid', 1)
      .to(o, { g: 1 }, 'mid')                // 1
      .to(o, { h: 1 }, 'mid+=0.25')          // 1.25
      .to(o, { i: 1 }, 4)                    // 4
      .to(o, { j: 1, duration: 0.5 }, '>-0.25');   // 4.75
  });
  const starts = Object.fromEntries(tl._children.map(c => [Object.keys(c.vars).find(k => k.length === 1), +c._start.toFixed(6)]));
  same(starts, { a: 0, b: 1.5, c: 1.5, d: 1.8, e: 2.3, f: 3.2, g: 1, h: 1.25, i: 4, j: 4.75 });
  near(tl.duration(), 5.25);
  // A label that isn't there yet goes at the end, as GSAP's; a position that reads as nothing is said.
  tl.to(o, { a: 0 }, 'later');
  near(tl._labels.get('later'), 5.25);
  assert.throws(() => tl.to(o, { a: 1 }, '50%'), /a timeline position "50%" isn't one the format reads \(a number of seconds, '<'/);
  assert.throws(() => tl.to(o, { a: 1 }, '<+='), /isn't one the format reads/);
});
test('a timeline draws its tweens at any time, forwards and back', () => {
  const e = engine();
  const s = { x: 0, y: 0 };
  let tl;
  e.mount({ width: 100, height: 100 }, f => {
    tl = f.timeline({ paused: true, defaults: { ease: 'none' } });
    tl.to(s, { x: 100, duration: 1 }).to(s, { y: 50, duration: 0.5 }, '<').to(s, { x: 20, duration: 2 }, '+=1');
  });
  near(tl.duration(), 4);
  tl.seek(0.25); same([s.x, s.y], [25, 25]);
  tl.seek(1.5); same([s.x, s.y], [100, 50]);
  tl.seek(3); near(s.x, 60);                      // half-way from 100 to 20
  tl.progress(0.125); same([s.x, s.y], [50, 50]);
  near(tl.time(), 0.5); near(tl.progress(), 0.125);
  tl.seek(4); near(s.x, 20);
  tl.seek(0.75); near(s.x, 75);                    // back into the first tween: the later one lets go
  tl.seek(0); same([s.x, s.y], [0, 0]);
  tl.time(2.5); near(s.x, 80);
});
test('a timeline plays, pauses, reverses and restarts by the clock, and its callbacks fire in order', () => {
  const e = engine();
  const s = { x: 0 }, log = [];
  let tl;
  const [i] = e.mount({ width: 100, height: 100 }, f => {
    tl = f.timeline({ onStart: () => log.push('start'), onComplete: () => log.push('complete') });
    tl.to(s, { x: 100, duration: 1, ease: 'none' }).call(() => log.push('half'), null, 0.5).call(n => log.push('end ' + n), [7]);
    return () => {};
  });
  assert.ok(tl.isActive());
  e.step(i, 400); near(s.x, 40); same(log, ['start']);
  e.step(i, 200); near(s.x, 60); same(log, ['start', 'half']);
  tl.pause(); assert.ok(!tl.isActive() && tl.paused());
  e.step(i, 16); e.step(i, 500); near(s.x, 60, 'paused: the clock passes it by');
  assert.ok(!e.core.animating(i));
  tl.play(); e.step(i, 500);
  near(s.x, 100); same(log, ['start', 'half', 'end 7', 'complete']);
  assert.ok(!tl.isActive() && !e.core.animating(i), 'ended: no ticks');
  tl.reverse(); e.step(i, 250); near(s.x, 75);
  assert.ok(tl.reversed() && tl.isActive());
  e.step(i, 1000); near(s.x, 0); assert.ok(!e.core.animating(i));
  tl.restart(); e.step(i, 500); near(s.x, 50);
  tl.timeScale(2); e.step(i, 100); near(s.x, 70);
  // A seek fires nothing unless it's asked to.
  const before = log.length;
  tl.pause(); tl.seek(0); tl.seek(1);
  assert.equal(log.length, before);
});
test('a timeline repeats and yoyos as a whole, and nests', () => {
  const e = engine();
  const s = { x: 0, y: 0 }, n = { v: 0 };
  let tl, outer;
  e.mount({ width: 100, height: 100 }, f => {
    tl = f.timeline({ paused: true, repeat: 1, yoyo: true, defaults: { ease: 'none', duration: 1 } });
    tl.to(s, { x: 10 }).to(s, { y: 10 });
    const inner = f.timeline({ defaults: { ease: 'none' } });
    inner.to(n, { v: 10, duration: 1 }).to(n, { v: 0, duration: 1 });
    outer = f.timeline({ paused: true });
    outer.add(inner, 1);
  });
  assert.equal(tl.duration(), 2); assert.equal(tl.totalDuration(), 4);
  tl.seek(1.5); same([s.x, s.y], [10, 5]);
  tl.seek(2.5); same([s.x, s.y], [10, 5]);      // half a second into the way back
  tl.seek(3.5); same([s.x, s.y], [5, 0]);
  tl.seek(4); same([s.x, s.y], [0, 0]);
  assert.equal(outer.duration(), 3);
  outer.seek(1.5); near(n.v, 5);
  outer.seek(2.5); near(n.v, 5);
  outer.seek(0.5); near(n.v, 0);
});
test('f.play on a timeline: Play, Pause and Replay, and a scrub track the learner drags', () => {
  const e = engine();
  const s = { x: 0 };
  let tl;
  const [i, first] = e.mount({ width: 100, height: 100 }, f => {
    tl = f.timeline({ paused: true });
    tl.to(s, { x: 100, duration: 2, ease: 'none' });
    f.play('Run', { timeline: tl, scrub: true });
    return () => f.circle(s.x, 50, 5);
  });
  const play = fr => fr.controls.find(c => c.k === 'play');
  same({ ...play(first), id: 0 }, { id: 0, k: 'play', label: 'Run', playing: false, done: false, duration: 2, scrub: { time: 0, duration: 2 } });
  assert.ok(!e.core.pending(i), 'paused: nothing ticks');
  const id = play(first).id;
  let fr = e.core.event(i, { k: 'click', control: id });
  same([play(fr).label, play(fr).playing], ['❚❚ Pause', true]);
  assert.ok(e.core.animating(i));
  fr = e.step(i, 500);
  near(find(fr, 'circle')[0].cx, 25); near(play(fr).scrub.time, 0.5);
  fr = e.core.event(i, { k: 'click', control: id });
  same([play(fr).label, play(fr).playing, play(fr).done], ['Run', false, false]);
  e.step(i, 16);
  assert.ok(!e.core.animating(i), 'paused again');
  // The track: an input goes to that second and pauses.
  fr = e.core.event(i, { k: 'input', control: id, value: 1.5 });
  near(find(fr, 'circle')[0].cx, 75); near(play(fr).scrub.time, 1.5); assert.equal(play(fr).playing, false);
  fr = e.core.event(i, { k: 'input', control: id, value: 0.2 });
  near(find(fr, 'circle')[0].cx, 10);
  fr = e.core.event(i, { k: 'click', control: id });
  e.run(i, 2000);
  fr = e.core.event(i, { k: 'redraw' });
  same([play(fr).label, play(fr).done, play(fr).scrub.time], ['↺ Replay', true, 2]);
  assert.ok(!e.core.animating(i) && !e.core.pending(i), 'ended: nothing ticks');
  fr = e.core.event(i, { k: 'click', control: id });
  assert.equal(play(fr).playing, true);
  fr = e.step(i, 1000);
  near(find(fr, 'circle')[0].cx, 50, 'Replay starts over');
});
test('the plain f.play takes scrub too', () => {
  const e = engine();
  let clock;
  const [i, first] = e.mount({ width: 100, height: 100 }, f => { clock = f.play('Go', { duration: 4, scrub: true }); return () => f.circle(clock.value * 10, 5, 2); });
  const play = fr => fr.controls.find(c => c.k === 'play');
  same(play(first).scrub, { time: 0, duration: 4 });
  const fr = e.core.event(i, { k: 'input', control: play(first).id, value: 3 });
  near(find(fr, 'circle')[0].cx, 30); same(play(fr).scrub, { time: 3, duration: 4 });
  assert.ok(!e.core.animating(i));
  // Without scrub the control is as it was.
  const [, plain] = e.mount({ width: 100, height: 100 }, f => { f.play('Go'); return () => {}; });
  assert.ok(!('scrub' in play(plain)));
});

// ---------- shapes that move between draws ----------
// A figure whose button moves a keyed box; `draws` counts calls of its draw function.
function stepper(e, style, more) {
  const st = { on: false, draws: 0 };
  const [i, first] = e.mount(Object.assign({ width: 400, height: 100 }, more), f => {
    f.button('Go', () => { st.on = !st.on; });
    return () => { st.draws++; (style.draw || (() => f.rect(st.on ? 100 : 0, 10, st.on ? 60 : 20, 20, Object.assign({ fill: st.on ? 'red' : 'blue', click: () => { st.clicked = (st.clicked || 0) + 1; } }, style))))(f, st); };
  });
  const id = first.controls[0].id;
  return { i, first, st, go: () => e.core.event(i, { k: 'click', control: id }) };
}
test('a keyed shape tweens from where it was: half-way after half its transition, settled after it, drawn once', () => {
  const e = engine();
  const fig = stepper(e, { key: 'box', transition: { duration: 1, ease: 'linear' } });
  let fr = fig.go();
  let box = find(fr, 'rect')[0];
  same([box.x, box.w, box.s.fill], [0, 20, '#60a5fa'], 'the frame of the change shows where it was');
  assert.ok(e.core.animating(fig.i), 'ticking while it moves');
  fr = e.step(fig.i, 500);
  box = find(fr, 'rect')[0];
  near(box.x, 50); near(box.w, 40);
  assert.match(box.s.fill, /^#ac8bb[56]$/, 'the colour half-way');
  fr = e.step(fig.i, 250);
  near(find(fr, 'rect')[0].x, 75);
  fr = e.step(fig.i, 250);
  box = find(fr, 'rect')[0];
  same([box.x, box.w, box.s.fill], [100, 60, 'red'], 'settled: the draw\'s own shape');
  assert.ok(!e.core.animating(fig.i) && !e.core.pending(fig.i), 'no longer ticking');
  assert.equal(e.step(fig.i, 100), null);
  assert.equal(fig.st.draws, 2, 'the draw function ran once for the mount and once for the change, not per frame');
});
test('transition as seconds, as the figure\'s option, and its ease and delay', () => {
  let e = engine(), fig = stepper(e, { key: 'box', transition: 0.4 });
  fig.go();
  let fr = e.step(fig.i, 200);
  near(find(fr, 'rect')[0].x, 80.24, 'seconds, on CSS\'s ease', 0.05);
  e = engine(); fig = stepper(e, { key: 'box' }, { transition: { duration: 1, ease: 'power2.in', delay: 0.5 } });
  fig.go();
  fr = e.step(fig.i, 500); near(find(fr, 'rect')[0].x, 0, 'waiting out its delay');
  fr = e.step(fig.i, 500); near(find(fr, 'rect')[0].x, 12.5, 'the figure\'s option, on power2.in');
  // A key with no transition anywhere doesn't move; `transition: 0` switches the figure's off for one shape.
  e = engine(); fig = stepper(e, { key: 'box' });
  fr = fig.go();
  assert.equal(find(fr, 'rect')[0].x, 100); assert.ok(!e.core.animating(fig.i));
  e = engine(); fig = stepper(e, { key: 'box', transition: 0 }, { transition: 1 });
  fr = fig.go();
  assert.equal(find(fr, 'rect')[0].x, 100); assert.ok(!e.core.animating(fig.i));
});
test('interrupted, a shape turns from where it is', () => {
  const e = engine();
  const fig = stepper(e, { key: 'box', transition: { duration: 1, ease: 'linear' } });
  fig.go();
  e.step(fig.i, 500);
  let fr = fig.go();                    // back towards 0, from 50
  near(find(fr, 'rect')[0].x, 50, 'no jump when interrupted');
  fr = e.step(fig.i, 500);
  near(find(fr, 'rect')[0].x, 25);
  fr = e.step(fig.i, 500);
  assert.equal(find(fr, 'rect')[0].x, 0);
  assert.ok(!e.core.animating(fig.i));
});
test('drawn again on its way (a hover, a timer), a shape keeps going', () => {
  const e = engine();
  const fig = stepper(e, { key: 'box', transition: { duration: 1, ease: 'linear' } });
  fig.go();
  e.step(fig.i, 400);
  let fr = e.core.event(fig.i, { k: 'redraw' });
  near(find(fr, 'rect')[0].x, 40);
  fr = e.step(fig.i, 200);
  near(find(fr, 'rect')[0].x, 60, 'not started over');
  fr = e.step(fig.i, 400);
  assert.equal(find(fr, 'rect')[0].x, 100);
  assert.ok(!e.core.animating(fig.i));
});
test('handler ids in a frame are the newest draw\'s', () => {
  const e = engine();
  const fig = stepper(e, { key: 'box', transition: { duration: 1, ease: 'linear' } });
  fig.go();
  const fr = e.step(fig.i, 500);
  const box = find(fr, 'rect')[0];
  assert.ok(box.click && box.cursor === 'pointer');
  e.core.event(fig.i, { k: 'press', handle: box.click, x: 55, y: 15 });
  assert.equal(fig.st.clicked, 1, 'a press mid-way reaches the shape\'s handler');
});
test('a new keyed shape fades in, one that is gone fades out in its old place, and both end', () => {
  const e = engine();
  const fig = stepper(e, { draw: (f, st) => {
    f.rect(0, 0, 10, 10, { key: 'a', transition: { duration: 1, ease: 'linear' } });
    if (!st.on) f.circle(50, 50, 5, { key: 'old', transition: { duration: 1, ease: 'linear' }, opacity: 0.8, click: () => {} });
    f.rect(20, 0, 10, 10, { key: 'b', transition: 1 });
    if (st.on) f.text(5, 80, 'new', { key: 'new', transition: { duration: 1, ease: 'linear' } });
    if (st.on) f.label(5, 90, '<b>new</b>', { key: 'label', transition: { duration: 1, ease: 'linear' } });
  } });
  assert.equal(find(fig.first, 'circle')[0].s.opacity, 0.8, 'the first draw shows everything at once');
  fig.go();
  let fr = e.step(fig.i, 250);
  same(fr.shapes.map(s => s.k), ['rect', 'circle', 'rect', 'text', 'group'], 'the leaving shape keeps its place in the order');
  near(fr.shapes[1].s.opacity, 0.8 * 0.75, 'fading out');
  assert.ok(!('click' in fr.shapes[1]) && !('cursor' in fr.shapes[1]), 'what has left answers to nothing');
  near(fr.shapes[3].s.opacity, 0.25, 'fading in');
  near(fr.shapes[4].opacity, 0.25, 'a label fades through a group');
  assert.equal(fr.shapes[4].children[0].k, 'label');
  fr = e.step(fig.i, 750);
  same(fr.shapes.map(s => s.k), ['rect', 'rect', 'text', 'label']);
  assert.ok(!('opacity' in fr.shapes[2].s));
  assert.ok(!e.core.animating(fig.i));
  // Back again mid-way: the one fading out comes back from the opacity it had.
  fig.go(); e.step(fig.i, 400);
  fr = fig.go();
  near(find(fr, 'text')[0].s.opacity, 0.6);
  fr = e.step(fig.i, 200);
  near(find(fr, 'text')[0].s.opacity, 0.6 + 0.4 * 0.2);
});
test('a path tweens when its commands match, and snaps when they don\'t; points likewise', () => {
  const e = engine();
  const fig = stepper(e, { draw: (f, st) => {
    f.path(st.on ? 'M0,0 L100,0 Q150,50 100,100' : 'M0,0 L50,0 Q50,50 0,100', { key: 'p', transition: { duration: 1, ease: 'linear' } });
    f.path(st.on ? 'M0,0 L10,10 L20,0' : 'M0,0 L10,10', { key: 'q', transition: { duration: 1, ease: 'linear' } });
    f.polygon(st.on ? [[0, 0], [20, 0], [20, 20]] : [[0, 0], [10, 0], [10, 10]], { key: 'tri', transition: { duration: 1, ease: 'linear' } });
    f.polyline(st.on ? [[0, 0], [20, 0], [20, 20], [0, 20]] : [[0, 0], [10, 0], [10, 10]], { key: 'line', transition: { duration: 1, ease: 'linear' } });
  } });
  fig.go();
  const fr = e.step(fig.i, 500);
  const [p, q] = find(fr, 'path');
  assert.equal(p.d, 'M0,0L75,0Q100,50 50,100');
  assert.equal(q.d, 'M0,0 L10,10 L20,0', 'another structure: the new path at once');
  same(find(fr, 'polygon')[0].points, [[0, 0], [15, 0], [15, 15]]);
  assert.equal(find(fr, 'polyline')[0].points.length, 4, 'another count of points: the new ones at once');
});
test('a keyed group moves its children with it; keyed children inside move too', () => {
  const e = engine();
  const fig = stepper(e, { draw: (f, st) => {
    f.group({ translate: [st.on ? 100 : 0, 0], opacity: st.on ? 1 : 0.5, key: 'g', transition: { duration: 1, ease: 'linear' } }, () => {
      f.rect(0, 0, 10, 10);
      f.circle(st.on ? 30 : 10, 5, 3, { key: 'dot', transition: { duration: 1, ease: 'linear' } });
    });
  } });
  fig.go();
  const fr = e.step(fig.i, 500);
  const g = fr.shapes[0];
  same(g.matrix, [1, 0, 0, 1, 50, 0]);
  near(g.opacity, 0.75);
  assert.equal(g.children[0].k, 'rect');
  near(g.children[1].cx, 20);
});
test('arrows, markers and text move whole; a text\'s content is the new one at once', () => {
  const e = engine();
  const fig = stepper(e, { draw: (f, st) => {
    f.arrow(0, 50, st.on ? 200 : 100, 50, { key: 'arrow', transition: { duration: 1, ease: 'linear' } });
    f.line(0, 80, st.on ? 200 : 100, 80, { 'marker-end': 'dot', key: 'marked', transition: { duration: 1, ease: 'linear' } });
    f.text(st.on ? 60 : 20, 20, st.on ? 'after' : 'before', { key: 'word', 'font-size': st.on ? 20 : 10, transition: { duration: 1, ease: 'linear' } });
  } });
  fig.go();
  const fr = e.step(fig.i, 500);
  const head = find(fr, 'polygon')[0], lines = find(fr, 'line'), dot = find(fr, 'circle')[0], word = find(fr, 'text')[0];
  near(head.points[0][0], 150, 'the arrow\'s head is half-way');
  near(lines[0].x2, (87 + 187) / 2, 'its line with it');
  near(dot.cx, 150, 'a marker moves with its line');
  near(lines[1].x2, 150);
  same([word.x, word.s.size, word.spans[0].t], [40, 15, 'after']);
  same(fr.problems, []);
});
test('one key on two shapes, and a transition with no key, are problems', () => {
  const e = engine();
  const [, fr] = e.mount({ width: 100, height: 100 }, f => () => {
    f.rect(0, 0, 1, 1, { key: 'a' }); f.rect(0, 0, 1, 1, { key: 'a' }); f.rect(0, 0, 1, 1, { transition: 0.3 });
    f.rect(0, 0, 1, 1, { key: 'b', transition: { duration: 1, easing: 'ease' } });
  });
  assert.ok(fr.problems.some(p => /key "a" is on two shapes of one draw/.test(p)), JSON.stringify(fr.problems));
  assert.ok(fr.problems.some(p => /transition needs a key/.test(p)), JSON.stringify(fr.problems));
  assert.ok(fr.problems.some(p => /"easing" isn't something a transition takes \(it takes duration, ease, delay\)/.test(p)), JSON.stringify(fr.problems));
});
test('a figure with no keys and no tweens costs what it did: nothing ticks, its frame\'s shapes are the draw\'s own', () => {
  const e = engine();
  let n = 0;
  const [i, first] = e.mount({ width: 100, height: 100 }, f => { const s = f.slider('x', { min: 0, max: 10, value: 1 }); return () => { n++; f.rect(s.value, 0, 10, 10); }; });
  assert.ok(!e.core.pending(i) && !e.core.animating(i));
  const fr = e.core.event(i, { k: 'input', control: first.controls[0].id, value: 4 });
  assert.equal(find(fr, 'rect')[0].x, 4);
  assert.ok(!e.core.pending(i) && !e.core.animating(i));
  assert.equal(e.step(i, 16), null);
  assert.equal(n, 2);
});

// ---------- reduced motion ----------
test('under reduced motion tweens and transitions jump to their ends, and a timeline\'s seek still works', () => {
  const e = engine();
  e.state.reduced = true;
  const s = { x: 0 }, t = { x: 0 }, loop = { a: 0 };
  let tl;
  const [i] = e.mount({ width: 100, height: 100 }, f => {
    f.to(s, { x: 100, duration: 5 });
    f.to(loop, { a: 360, duration: 2, repeat: -1, ease: 'none' });
    tl = f.timeline({ paused: true });
    tl.to(t, { x: 100, duration: 2, ease: 'none' });
    return () => {};
  });
  e.step(i, 16);
  assert.equal(s.x, 100, 'at its end on the first tick');
  assert.equal(loop.a, 360, 'one that repeats for ever stops at the end of its first run');
  assert.ok(!e.core.animating(i) && !e.core.pending(i));
  tl.seek(0.5); near(t.x, 25);
  tl.play(); e.step(i, 16);
  assert.equal(t.x, 100);
  assert.ok(!e.core.animating(i));
  const fig = stepper(e, { key: 'box', transition: 1 });
  const fr = fig.go();
  assert.equal(find(fr, 'rect')[0].x, 100, 'a keyed shape is where the draw put it');
  assert.ok(!e.core.animating(fig.i));
});

// ---------- cost ----------
test('a 60-shape keyed transition\'s frame is quick to make', () => {
  const e = engine();
  const fig = stepper(e, { draw: (f, st) => { for (let k = 0; k < 60; k++) f.rect(st.on ? 300 - k * 4 : k * 4, (k % 6) * 14, 12, 10, { key: 'r' + k, fill: st.on ? 'orange' : 'blue', transition: 0.5 }); } });
  fig.go();
  const times = [];
  for (let k = 0; k < 28; k++) { const at = process.hrtime.bigint(); const fr = e.step(fig.i, 1000 / 60); JSON.stringify(fr); times.push(Number(process.hrtime.bigint() - at) / 1e6); }
  times.sort((a, b) => a - b);
  const median = times[times.length >> 1];
  console.log(`  a 60-shape keyed transition: a frame made and serialised in ${median.toFixed(3)} ms (median), ${times.at(-1).toFixed(3)} ms (worst), in node`);
  assert.ok(median < 2, `median ${median} ms`);
  assert.equal(fig.st.draws, 2);
});

if (failures.length) {
  console.error(failures.map(f => 'FAIL ' + f).join('\n'));
  console.error(`${passed} passed, ${failures.length} failed`);
  process.exit(1);
}
console.log(`${passed} passed`);
