// Replays the Learn check's explainer interactions in headless Chrome and
// compares what each figure shows with what the app showed
// (docs/learn-explainer-native.md, phase 2's check).
//
//   node scripts/learn/explainer_interactions.mjs <lesson Content folder> <explainer-interactions.json> [out.json]
//
// The app's check (NOTOLIBRA_LEARN_EXAMPLE) drives every interactive figure
// and logs each action with the figure's readout and controls after it. This
// copies the lesson's Content folder to a temporary folder (never writing to
// the vault), puts the current explainer.js beside it, opens each page in
// headless Chrome, does each logged action through the page (clicks on its
// buttons, input events on its sliders, a real pointer drag on the drawing),
// and compares the frames the browser host showed with the app's.
//
// Needs playwright-core and Google Chrome: PLAYWRIGHT_FROM names a folder
// whose node_modules has playwright-core (default: this repo).

import { createRequire } from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(process.env.PLAYWRIGHT_FROM ? path.join(process.env.PLAYWRIGHT_FROM, 'package.json') : import.meta.url);
const { chromium } = require('playwright-core');

const [content, logFile, outFile] = process.argv.slice(2);
if (!content || !logFile) {
  console.error('usage: explainer_interactions.mjs <Content folder> <explainer-interactions.json> [out.json]');
  process.exit(2);
}
const log = JSON.parse(fs.readFileSync(logFile, 'utf8'));
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'explainer-replay-'));
fs.cpSync(content, work, { recursive: true });
fs.copyFileSync(path.join(here, '../../native/crates/learn/explainer/explainer.js'), path.join(work, 'explainer.js'));

// Captures every frame the engine gives, merged as the browser host shows them.
const CAPTURE = `(() => {
  const rec = { figs: [], frames: {} };
  window.__rec = rec;
  let core;
  Object.defineProperty(window, 'ExplainerCore', { configurable: true, get() { return core; }, set(v) {
    const create = v.create;
    core = Object.assign({}, v, { create(host) {
      const e = create(host);
      const merge = (i, fr) => {
        if (!fr) return;
        const prev = rec.frames[i] || {};
        const out = Object.assign({}, fr);
        if (fr.error && prev.controls) { out.controls = prev.controls; out.readout = prev.readout; }
        else if (fr.readout == null) out.readout = prev.readout;
        rec.frames[i] = out;
      };
      return {
        define(o, s) { const i = e.define(o, s); rec.figs[i] = document.currentScript && document.currentScript.closest('figure'); return i; },
        mount(i) { const fr = e.mount(i); merge(i, fr); return fr; },
        event(i, ev) { const fr = e.event(i, ev); merge(i, fr); return fr; },
        tick(i) { const fr = e.tick(i); merge(i, fr); return fr; },
        pending: i => e.pending(i), animating: i => e.animating(i), due: i => e.due(i),
        buffer: (i, id) => e.buffer(i, id),
        get count() { return e.count; },
      };
    } });
  } });
})();`;

// The same line per control as the app's check (checks.rs, summary).
const NUM = v => { const r = Math.round(v * 1e6) / 1e6; return String(r); };
const SUMMARY = c => ({
  button: () => `button ${c.label} disabled=${!!c.disabled} on=${!!c.on}`,
  slider: () => `slider ${NUM(c.value)}`,
  choice: () => `choice ${JSON.stringify(c.value)}`,
  toggle: () => `toggle ${c.value}`,
  input: () => `input ${c.value}`,
  stepper: () => `stepper ${c.word} ${c.value + 1} of ${c.count}`,
  play: () => `play ${c.label} playing=${!!c.playing}`,
}[c.k] || (() => 'unknown'))();

function snapshot(fr) {
  if (!fr) return null;
  return { readout: fr.readout ?? null, controls: (fr.controls || []).map(SUMMARY), error: fr.error ? String(fr.error).split('\n')[0] : null };
}

const browser = await chromium.launch({ channel: 'chrome', headless: true });
const page = await browser.newPage({ viewport: { width: 1000, height: 900 } });
await page.addInitScript(CAPTURE);

const files = [...new Set(log.map(e => e.file))];
const results = [];
let compared = 0, matched = 0;
for (const file of files) {
  await page.goto(pathToFileURL(path.join(work, file)).href);
  await page.waitForFunction(() => document.documentElement.dataset.explainer, null, { timeout: 15000 });
  // Math arriving redraws the figures; let it settle.
  await page.waitForTimeout(1500);
  for (const entry of log.filter(e => e.file === file)) {
    const { fig, action } = entry;
    if (action.k === 'tick') {
      // A checklist's item clicked; every figure compared.
      await page.evaluate(({ list, item }) => {
        const box = document.getElementById(list).querySelectorAll(':scope > li')[item].querySelector('input');
        box.click();
      }, action);
      await page.waitForTimeout(80);
      for (const [i, app] of Object.entries(entry.frames)) {
        const got = await page.evaluate(i => window.__rec.frames[i], Number(i));
        results.push(compare(file, Number(i), action, app, snapshot(got)));
      }
      continue;
    }
    if (action.k === 'mount') {
      const got = await page.evaluate(i => window.__rec.frames[i], fig);
      results.push(compare(file, fig, action, entry.frame, snapshot(got)));
      continue;
    }
    if (action.k === 'drag') {
      const box = await page.evaluate(({ i, from, to }) => {
        const svg = window.__rec.figs[i].querySelector('svg.drawn');
        svg.scrollIntoView({ block: 'center' });
        const at = ([x, y]) => { const p = svg.createSVGPoint(); p.x = x; p.y = y; const q = p.matrixTransform(svg.getScreenCTM()); return [q.x, q.y]; };
        return { from: at(from), to: at(to) };
      }, { i: fig, from: action.from, to: action.to });
      await page.mouse.move(box.from[0], box.from[1]);
      await page.mouse.down();
      for (let s = 1; s <= 4; s++) await page.mouse.move(box.from[0] + (box.to[0] - box.from[0]) * s / 4, box.from[1] + (box.to[1] - box.from[1]) * s / 4);
      await page.mouse.up();
    } else if (action.k !== 'wait') {
      await page.evaluate(({ i, action }) => {
        const el = window.__rec.figs[i];
        const frame = window.__rec.frames[i];
        // Each control's elements in the controls row, in the frame's order.
        const kids = [...el.querySelector('.controls').children];
        let at = 0;
        const take = () => kids[at++];
        let target = null;
        for (const c of frame.controls) {
          const [id, which] = String(action.control).split(':');
          if (c.k === 'button' || c.k === 'play') { const b = take(); if (c.id === id) target = b; }
          else if (c.k === 'stepper') { const back = take(), next = take(); take(); if (c.id === id) target = which === 'back' ? back : next; }
          else if (c.k === 'choice') {
            if (c.label) take();
            const buttons = c.options.map(() => take());
            if (c.id === id) target = buttons[action.option];
          } else { const label = take(); if (c.id === id) target = label.querySelector('input'); }
        }
        if (!target) throw new Error(`no control ${action.control}`);
        if (action.k === 'click' || action.k === 'choose') target.click();
        else if (target.type === 'checkbox') { target.checked = !!action.value; target.dispatchEvent(new Event('change')); }
        else { target.value = String(action.value); target.dispatchEvent(new Event('input')); }
      }, { i: fig, action });
    }
    await page.waitForTimeout(80 + (action.waited || 0) + (action.waited ? 300 : 0));
    const got = await page.evaluate(i => window.__rec.frames[i], fig);
    results.push(compare(file, fig, action, entry.frame, snapshot(got)));
  }
}
await browser.close();
fs.rmSync(work, { recursive: true, force: true });

function compare(file, fig, action, app, web) {
  compared++;
  const same = JSON.stringify({ r: app?.readout ?? null, c: app?.controls, e: app?.error ?? null }) === JSON.stringify({ r: web?.readout ?? null, c: web?.controls, e: web?.error ?? null });
  if (same) matched++;
  return { file, fig, action, same, app, web };
}

const byFile = {};
for (const r of results) {
  const f = (byFile[r.file] ||= { actions: 0, same: 0, figures: new Set() });
  f.actions++; if (r.same) f.same++; f.figures.add(r.fig);
}
for (const [file, f] of Object.entries(byFile)) console.log(`${f.same}/${f.actions} same  ${f.figures.size} figures  ${file}`);
const differ = results.filter(r => !r.same);
for (const r of differ.slice(0, 20)) console.log('DIFFERS', r.file, 'figure', r.fig, JSON.stringify(r.action), '\n  app:', JSON.stringify(r.app), '\n  web:', JSON.stringify(r.web));
console.log(`${matched} of ${compared} frames the same`);
if (outFile) fs.writeFileSync(outFile, JSON.stringify(results, null, 1));
process.exit(differ.length ? 1 : 0);
