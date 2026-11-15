#!/usr/bin/env node
// The examples of the visual reference agents read (`visual_format`:
// docs/learn-explainer-format.md and docs/learn-visual-reference.md; the
// contract is docs/learn-visuals.md → For the agent), run in the figure
// engine with a stub host. Every code block tagged ```html example or
// ```js example is a whole visual: each of its figures mounts, at two text
// widths, with no error and no problem, draws something, and still has none
// after every control is worked (steppers to their ends, sliders to both
// ends, every choice, buttons, a play run to its end) and every hover and
// drag handler is called. The app's Learn check draws the same examples
// with real text and looks at their layout (native/README.md).
//
//   node scripts/learn/explainer_reference.test.mjs [--verbose] [--only words-of-a-heading]
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '../..');
const source = execFileSync('python3', [join(here, 'build_runtime.py'), '--engine'], { encoding: 'utf8', maxBuffer: 64 << 20 });
const verbose = process.argv.includes('--verbose');
const only = process.argv.includes('--only') ? process.argv[process.argv.indexOf('--only') + 1].toLowerCase() : null;

let passed = 0;
const failures = [];
function test(name, fn) {
  try { fn(); passed++; } catch (e) { failures.push(`${name}: ${e.message}`); }
}

// ---------- the examples, as `learn::explainer::reference` finds them ----------
function examples(file) {
  const out = [];
  let heading = '', block = null;
  for (const line of fs.readFileSync(join(root, file), 'utf8').split('\n')) {
    const fence = /^\s*```(.*)$/.exec(line);
    if (fence && block) {
      if (block.tag === 'html example' || block.tag === 'js example') out.push({ file, heading, tag: block.tag, code: block.lines.join('\n') });
      block = null;
    } else if (fence) block = { tag: fence[1].trim(), lines: [] };
    else if (block) block.lines.push(line);
    else if (/^#{1,6} /.test(line)) heading = line.replace(/^#+\s*/, '');
  }
  return out;
}
// A visual's scripts, in order: [code, whether it is a figure's].
function scripts(example) {
  if (example.tag === 'js example') return example.code.split(/\n(?=figure\()/).map(code => [code, true]);
  const out = [], html = example.code;
  const figures = [...html.matchAll(/<figure[^>]*>[\s\S]*?<\/figure>/g)].map(m => [m.index, m.index + m[0].length]);
  for (const m of html.matchAll(/<script>([\s\S]*?)<\/script>/g)) out.push([m[1], figures.some(([a, b]) => m.index >= a && m.index < b)]);
  return out;
}

function engine(em) {
  const sandbox = {};
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox, { filename: 'engine.js' });
  const state = { now: 0 };
  const host = {
    measure: (spans, s) => { const size = +(s && s.size) || 14; return { width: spans.reduce((a, sp) => a + [...sp.t].length * (+sp.size || size) * em, 0), height: size * 1.2 }; },
    measureHtml: (html, width, size) => { const text = String(html).replace(/<[^>]*>/g, ''), w = [...text].length * (size || 14) * 0.55; return { width: width == null ? w : Math.min(w, width), height: (size || 14) * 1.4 * Math.max(1, width == null ? 1 : Math.ceil(w / width)) }; },
    now: () => state.now, label: () => null, checked: () => null, palette: () => null,
  };
  return { sandbox, state, core: sandbox.ExplainerCore.create(host) };
}
const flat = shapes => shapes.flatMap(s => s.k === 'group' ? [s, ...flat(s.children || [])] : [s]);
function sound(frame, what) {
  assert.ok(frame, `${what}: no frame`);
  assert.equal(frame.error, null, `${what}: ${frame.error && frame.error.split('\n')[0]}`);
  assert.deepEqual([...frame.problems], [], `${what}: problems`);
}

const all = [...examples('docs/learn-explainer-format.md'), ...examples('docs/learn-visual-reference.md')];
test('the reference has its examples', () => {
  const cookbook = all.filter(e => e.file.endsWith('learn-visual-reference.md')).length;
  assert.ok(all.length >= 30, `${all.length} examples`);
  assert.ok(cookbook >= 21, `${cookbook} in the core and the cookbook`);
});

let figuresDrawn = 0, actions = 0;
for (const example of all) {
  if (only && !example.heading.toLowerCase().includes(only)) continue;
  const parts = scripts(example);
  if (!parts.some(([, figure]) => figure)) continue;   // text alone (a Mermaid diagram): the app's check draws it
  for (const em of [0.6, 0.68]) {
    test(`${example.heading} (${example.file.split('/').pop()}, glyphs ${em} em wide)`, () => {
      const e = engine(em), made = [];
      e.sandbox.figure = (options, setup) => made.push([options, setup]);
      for (const [code] of parts) vm.runInContext(code, e.sandbox, { filename: example.heading });
      assert.ok(made.length >= 1, 'no figure() call');
      for (const [options, setup] of made) {
        const i = e.core.define(options, setup);
        let frame = e.core.mount(i);
        sound(frame, 'mounted');
        assert.ok(!frame.drawing || frame.shapes.length > 0, 'nothing drawn');
        figuresDrawn++;
        const event = (ev, what) => { const next = e.core.event(i, ev); actions++; if (next) { sound(next, what); frame = next; } };
        const settle = (ms, what) => { for (let t = 0; t < ms; t += 50) { e.state.now += 50; const next = e.core.tick(i); if (next) { sound(next, what); frame = next; } } };
        // Every control, worked.
        for (const c of frame.controls) {
          if (c.k === 'stepper') { for (let n = 1; n < c.count; n++) event({ k: 'click', control: `${c.id}:next` }, `step ${n + 1}`); settle(600, 'after the steps'); for (let n = 1; n < c.count; n++) event({ k: 'click', control: `${c.id}:back` }, `back ${n}`); }
          else if (c.k === 'slider') { for (const v of [c.min, c.max, (c.min + c.max) / 2, c.value]) event({ k: 'input', control: c.id, value: v }, `slider ${c.label} at ${v}`); }
          else if (c.k === 'choice') c.options.forEach(([value], option) => event({ k: 'choose', control: c.id, value, option }, `choice ${value}`));
          else if (c.k === 'toggle') { event({ k: 'input', control: c.id, value: !c.value }, 'toggle'); event({ k: 'input', control: c.id, value: c.value }, 'toggle back'); }
          else if (c.k === 'button') { event({ k: 'click', control: c.id }, `button ${c.label}`); settle(6000, `after ${c.label}`); }
          else if (c.k === 'play') { event({ k: 'click', control: c.id }, 'play'); settle(12000, 'playing'); if (c.scrub) event({ k: 'input', control: c.id, value: c.scrub.duration / 2 }, 'scrub'); }
          settle(600, 'settling');
        }
        // Every handler, called: a hover across its shape, a drag to three places, a click.
        const seen = new Set();
        for (const s of flat(frame.shapes)) {
          const box = s.k === 'circle' ? [s.cx - s.r, s.cy - s.r, 2 * s.r, 2 * s.r] : [s.x ?? 0, s.y ?? 0, s.w ?? 10, s.h ?? 10];
          if (s.hover != null && !seen.has('h' + s.hover)) { seen.add('h' + s.hover); for (const [u, v] of [[0.1, 0.1], [0.5, 0.5], [0.999, 0.999]]) event({ k: 'hover', handle: s.hover, x: box[0] + box[2] * u, y: box[1] + box[3] * v }, 'hover'); event({ k: 'hover', handle: null, x: 0, y: 0 }, 'hover left'); }
          if (s.drag != null && !seen.has('d' + s.drag)) { seen.add('d' + s.drag); event({ k: 'grab', handle: s.drag, x: box[0] + box[2] / 2, y: box[1] + box[3] / 2 }, 'grab'); for (const [x, y] of [[20, 20], [frame.width - 20, frame.height - 20], [frame.width / 2, frame.height / 3]]) event({ k: 'drag', handle: s.drag, x, y }, `drag to ${x}, ${y}`); event({ k: 'release' }, 'release'); }
          if (s.click != null && !seen.has('c' + s.click)) { seen.add('c' + s.click); event({ k: 'press', handle: s.click, x: box[0] + 1, y: box[1] + 1 }, 'click'); }
        }
        settle(600, 'at the end');
        assert.ok(!e.core.animating(i), 'still animating once everything is worked');
        if (verbose && em === 0.6) console.log(`${example.heading}: ${flat(frame.shapes).length} shapes, ${frame.controls.length} controls, ${seen.size} handlers`);
      }
    });
  }
}
test('every example was drawn', () => assert.ok(only || figuresDrawn >= 2 * 34, `${figuresDrawn} figures drawn`));

console.log(`explainer reference: ${passed} passed, ${failures.length} failed (${figuresDrawn} figures drawn, ${actions} actions)`);
for (const f of failures) console.log(`FAIL ${f}`);
process.exit(failures.length ? 1 : 0);
