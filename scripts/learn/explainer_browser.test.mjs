#!/usr/bin/env node
// The browser host drawing format version 4 (docs/learn-explainer-native.md,
// The frame contract): the sampler page the app's Learn check draws
// (native/crates/learn/explainer/fixtures/v4-sampler.html), opened in
// headless Chrome with the current explainer.js. Checks what the page
// became (gradients, a hatch, a clip, a matrix, pictures, a label) and that
// a click, a hover, the wheel and a tooltip do what the app's do.
//
//   node scripts/learn/explainer_browser.test.mjs [folder for the picture]
//
// Needs playwright-core and Google Chrome: PLAYWRIGHT_FROM names a folder
// whose node_modules has playwright-core (default: this repo's scripts).
import { createRequire } from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(process.env.PLAYWRIGHT_FROM ? path.join(process.env.PLAYWRIGHT_FROM, 'package.json') : import.meta.url);
const { chromium } = require('playwright-core');
const runtime = path.join(here, '../../native/crates/learn/explainer');

const work = fs.mkdtempSync(path.join(os.tmpdir(), 'explainer-v4-'));
fs.copyFileSync(path.join(runtime, 'fixtures/v4-sampler.html'), path.join(work, 'page.html'));
fs.copyFileSync(path.join(runtime, 'explainer.js'), path.join(work, 'explainer.js'));
// The vault's picture: 2 × 2, red and blue (a PNG written by hand: no image library here).
fs.writeFileSync(path.join(work, 'pixel.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFklEQVR4nGN4pqHxX0Pj2X8GEAHiAABL+AjVfON4JAAAAABJRU5ErkJggg==', 'base64'));

let passed = 0;
const failures = [];
const ok = (name, held, detail = '') => { if (held) passed++; else failures.push(`${name}${detail ? `: ${detail}` : ''}`); };

const browser = await chromium.launch({ channel: 'chrome', headless: true });
const page = await browser.newPage({ viewport: { width: 1000, height: 900 } });
const errors = [];
page.on('pageerror', e => errors.push(String(e)));
await page.goto(pathToFileURL(path.join(work, 'page.html')).href);
await page.waitForFunction(() => document.documentElement.dataset.explainer, null, { timeout: 15000 });
// Math arriving redraws the figures; let it settle.
await page.waitForTimeout(1500);

const state = await page.evaluate(() => {
  const [paint, act] = [...document.querySelectorAll('figure svg.drawn')];
  const count = (root, selector) => root.querySelectorAll(selector).length;
  const css = el => getComputedStyle(el);
  const gradient = paint.querySelector('linearGradient');
  const filled = [...paint.querySelectorAll('rect')].find(r => /url\(/.test(r.style.fill));
  return {
    status: document.documentElement.dataset.explainer,
    problems: [...document.querySelectorAll('.problems li')].map(li => li.textContent),
    orange: css(document.querySelector('b.orange')).color, yellow: css(document.querySelector('span.yellow')).color,
    linear: count(paint, 'defs linearGradient'), radial: count(paint, 'defs radialGradient'), pattern: count(paint, 'defs pattern'), clips: count(paint, 'defs clipPath circle'),
    stops: gradient ? [...gradient.querySelectorAll('stop')].map(s => s.getAttribute('stop-color')) : [],
    units: gradient && gradient.getAttribute('gradientUnits'),
    shadow: filled ? filled.style.filter : '',
    clipped: count(paint, 'g[clip-path]'), matrix: [...paint.querySelectorAll('g[transform]')].map(g => g.getAttribute('transform')).filter(t => t.startsWith('matrix(')).length,
    images: [...paint.querySelectorAll('image')].map(i => [i.getAttribute('href').slice(0, 22), i.style.imageRendering, i.querySelector('title') ? i.querySelector('title').textContent : null]),
    spacing: [...paint.querySelectorAll('text')].some(t => t.getAttribute('letter-spacing') === '3'),
    shades: [...paint.querySelectorAll('rect')].map(r => r.style.fill).filter(f => /^rgb/.test(f)).length,
    label: (() => { const fo = act.querySelector('foreignObject .label'); return fo ? { text: fo.textContent.slice(0, 5), bold: !!fo.querySelector('b.blue'), math: !!fo.querySelector('.katex'), width: +fo.parentNode.getAttribute('width') } : null; })(),
    heads: count(act, 'polygon'), dashoffset: act.querySelector('path').getAttribute('stroke-dashoffset'),
    title: (() => { const t = act.querySelector('rect > title'); return t && t.textContent; })(),
    readout: document.querySelectorAll('.readout')[0] ? [...document.querySelectorAll('figure')][1].querySelector('.readout').textContent : null,
  };
});
ok('the page is in the format (no problems) and nothing threw', state.status === 'ok' && state.problems.length === 0 && errors.length === 0, JSON.stringify([state.problems, errors]));
ok('orange and yellow are text colours', state.orange === 'rgb(251, 146, 60)' && state.yellow === 'rgb(250, 204, 21)', `${state.orange} ${state.yellow}`);
ok('gradients are <linearGradient> and <radialGradient> in the box\'s units, with computed stops', state.linear === 1 && state.radial === 1 && state.units === 'objectBoundingBox' && state.stops.length === 2 && state.stops.every(s => /^#[0-9a-f]{8}$/.test(s)), JSON.stringify(state.stops));
ok('a hatch is a <pattern>, a clip a <clipPath>, the shadow a dark drop shadow', state.pattern === 1 && state.clips === 1 && state.clipped === 1 && /drop-shadow\(rgba\(0, 0, 0/.test(state.shadow), state.shadow);
ok('a group\'s transform is its matrix', state.matrix === 1);
ok('pictures are <image>: pixels as a data URL kept sharp, the vault\'s by its path with its tooltip', state.images.length === 2 && state.images[0][0] === 'data:image/png;base64,' && state.images[0][1] === 'pixelated' && state.images[1][0] === 'pixel.png' && state.images[1][2] === 'A picture from the vault', JSON.stringify(state.images));
ok('shades are computed colours, letter-spacing an attribute', state.shades >= 3 && state.spacing, String(state.shades));
ok('a label is a <foreignObject> of the format\'s HTML, with its math, as wide as asked', state.label && state.label.bold && state.label.math && state.label.width === 170, JSON.stringify(state.label));
ok('markers are shapes; a dash offset and a tooltip are SVG\'s own', state.heads === 2 && state.dashoffset === '3' && state.title === 'Press to count', JSON.stringify([state.heads, state.dashoffset, state.title]));

// The pointer, through the page.
const readout = () => page.evaluate(() => [...document.querySelectorAll('figure')][1].querySelector('.readout').textContent);
const at = (x, y) => page.evaluate(([x, y]) => {
  const svg = [...document.querySelectorAll('figure svg.drawn')][1];
  svg.scrollIntoView({ block: 'center' });
  const p = svg.createSVGPoint(); p.x = x; p.y = y;
  const q = p.matrixTransform(svg.getScreenCTM());
  return [q.x, q.y];
}, [x, y]);
let [x, y] = await at(90, 40);
await page.mouse.click(x, y);
await page.waitForTimeout(80);
ok('a click on a shape with `click` runs it', (await readout()).startsWith('clicks 1 '), await readout());
await page.mouse.move(x, y); await page.mouse.down(); await page.mouse.move(x + 40, y + 30, { steps: 3 }); await page.mouse.up();
await page.waitForTimeout(80);
ok('a press dragged away isn\'t a click', (await readout()).startsWith('clicks 1 '), await readout());
[x, y] = await at(260, 60);
await page.mouse.move(x, y); await page.mouse.move(x + 3, y);
await page.waitForTimeout(80);
const over = await readout();
await page.mouse.move(x, y + 140);
await page.waitForTimeout(80);
ok('`hover` is told where the pointer is, and that it left', over.includes('over yes') && (await readout()).includes('over no'), `${over} → ${await readout()}`);
[x, y] = await at(430, 40);
const scrolled = await page.evaluate(() => window.scrollY);
await page.mouse.move(x, y);
await page.mouse.wheel(0, 50);
await page.waitForTimeout(120);
ok('a wheel over a shape with `wheel` is the shape\'s: the page stays', (await readout()).includes('zoom 0.5') && (await page.evaluate(() => window.scrollY)) === scrolled, await readout());
const out = process.argv[2];
if (out) { fs.mkdirSync(out, { recursive: true }); await page.screenshot({ path: path.join(out, 'explainer-v4-browser.png'), fullPage: true }); }
await browser.close();
fs.rmSync(work, { recursive: true, force: true });

console.log(`explainer browser host: ${passed} passed, ${failures.length} failed`);
for (const f of failures) console.log(`FAIL ${f}`);
process.exit(failures.length ? 1 : 0);
