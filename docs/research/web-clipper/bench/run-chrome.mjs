// Runs Defuddle 0.19.5 (core and full bundles) and Mozilla Readability 0.6.0
// in headless Google Chrome over the WCXB test split. Each page is answered
// from its saved HTML at its real address; every other request is blocked
// (nothing is fetched from the sites) and page scripts are off, so each
// extractor sees the same saved document, with the browser's real CSS
// cascade and selector engine. A fresh temporary profile, never the user's.
//
//   node bench/run-chrome.mjs <data dir> [limit]
import { createRequire } from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';

const data = path.resolve(process.argv[2]);
const limit = Number(process.argv[3] || 0);
const require = createRequire(path.join(data, 'js', 'package.json'));
const puppeteer = require('puppeteer-core');
const lib = (p) => fs.readFileSync(path.join(data, 'js', 'node_modules', p), 'utf8');
const core = lib('defuddle/dist/index.js');
const full = lib('defuddle/dist/index.full.js');
const readability = lib('@mozilla/readability/Readability.js');

const wcxb = path.join(data, 'wcxb', 'test');
const out = path.join(data, 'out');
fs.mkdirSync(out, { recursive: true });
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'wcxb-chrome-'));
const browser = await puppeteer.launch({
  executablePath: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: true,
  userDataDir: profile,
  args: ['--no-first-run', '--no-default-browser-check', '--disable-extensions'],
});

const names = ['defuddle', 'readability', 'defuddle-full'];
const results = Object.fromEntries(names.map((n) => [n, {}]));
const outputs = Object.fromEntries(names.map((n) => [n, {}]));
const times = Object.fromEntries(names.map((n) => [n, {}]));
let files = fs.readdirSync(path.join(wcxb, 'html')).filter((f) => f.endsWith('.html.gz')).sort();
if (limit) files = files.slice(0, limit);
const page = await browser.newPage();
await page.setJavaScriptEnabled(false);
await page.setRequestInterception(true);
let current = { url: '', html: '' };
page.on('request', (request) => {
  if (request.isNavigationRequest() && request.frame() === page.mainFrame() && request.url() === current.url) {
    request.respond({ status: 200, contentType: 'text/html; charset=utf-8', body: current.html });
  } else {
    request.abort();
  }
});
let n = 0;
for (const file of files) {
  const id = file.replace('.html.gz', '');
  const html = zlib.gunzipSync(fs.readFileSync(path.join(wcxb, 'html', file))).toString('utf8');
  const truth = JSON.parse(fs.readFileSync(path.join(wcxb, 'ground-truth', `${id}.json`), 'utf8'));
  current = { url: new URL(truth.url || 'https://example.com/').href, html };
  try {
    await page.goto(current.url, { waitUntil: 'load', timeout: 30000 });
  } catch (error) {
    console.error(`${id}: load ${error.message}`);
    continue;
  }
  for (const [name, source] of [['defuddle', core], ['readability', readability], ['defuddle-full', full]]) {
    try {
      const result = await page.evaluate((name, source, url) => {
        const scope = {};
        if (name === 'readability') {
          scope.Readability = new Function(source + '\n;return Readability;')();
        } else {
          new Function('module', 'exports', 'self', source).call(scope, undefined, undefined, scope);
        }
        const text = (html) => { const t = document.createElement('template'); t.innerHTML = html || ''; return t.content.textContent; };
        if (name === 'readability') {
          const Readability = scope.Readability;
          const clone = document.cloneNode(true);
          const started = performance.now();
          const article = new Readability(clone).parse();
          return { ms: performance.now() - started, text: article?.textContent || '', output: article?.content || '' };
        }
        const D = scope.Defuddle.default || scope.Defuddle;
        const started = performance.now();
        const r = new D(document, { url, useAsync: false, separateMarkdown: name === 'defuddle-full' }).parse();
        return { ms: performance.now() - started, text: text(r.content), output: name === 'defuddle-full' ? (r.contentMarkdown || '') : r.content };
      }, name, source, current.url);
      results[name][id] = result.text;
      outputs[name][id] = result.output;
      times[name][id] = result.ms;
    } catch (error) {
      results[name][id] = '';
      console.error(`${name} ${id}: ${String(error.message).slice(0, 200)}`);
    }
  }
  if (++n % 50 === 0) console.error(`${n} pages`);
}
await browser.close();
fs.rmSync(profile, { recursive: true, force: true });
for (const name of names) {
  fs.writeFileSync(path.join(out, `chrome-${name}.json`), JSON.stringify(results[name]));
  fs.writeFileSync(path.join(out, `chrome-${name}-output.json`), JSON.stringify(outputs[name]));
  fs.writeFileSync(path.join(out, `chrome-${name}-times.json`), JSON.stringify(times[name]));
  const t = Object.values(times[name]).sort((a, b) => a - b);
  const q = (p) => (t.length ? t[Math.min(t.length - 1, Math.floor(p * t.length))].toFixed(1) : '-');
  console.log(`${name}: ${t.length} pages, extract p50 ${q(0.5)} / p95 ${q(0.95)} / max ${q(1)} ms`);
}
