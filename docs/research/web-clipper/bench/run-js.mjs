// Runs Defuddle 0.19.5 and Mozilla Readability 0.6.0 over the WCXB test
// split (jsdom as the DOM), writing {file_id: text} for evaluate.py, each
// extractor's Markdown or HTML, and per-page timings (extractor only; the
// page is parsed beforehand, as it is in a browser).
//
//   node bench/run-js.mjs <data dir>
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const data = path.resolve(process.argv[2]);
const require = createRequire(path.join(data, 'js', 'package.json'));
const { JSDOM, VirtualConsole } = require('jsdom');
const { Readability } = require('@mozilla/readability');
const { Defuddle } = await import(path.join(data, 'js', 'node_modules', 'defuddle', 'dist', 'node.js'));

const wcxb = path.join(data, 'wcxb', 'test');
const out = path.join(data, 'out');
fs.mkdirSync(out, { recursive: true });
const quiet = new VirtualConsole();
const dom = (html, url) => new JSDOM(html, { url, virtualConsole: quiet });
const text = (html) => (html ? JSDOM.fragment(html).textContent : '');

const results = { defuddle: {}, readability: {} };
const markdown = { defuddle: {}, readability: {} };
const times = { defuddle: {}, readability: {} };
const files = fs.readdirSync(path.join(wcxb, 'html')).filter((f) => f.endsWith('.html.gz')).sort();
for (const file of files) {
  const id = file.replace('.html.gz', '');
  const html = zlib.gunzipSync(fs.readFileSync(path.join(wcxb, 'html', file))).toString('utf8');
  const truth = JSON.parse(fs.readFileSync(path.join(wcxb, 'ground-truth', `${id}.json`), 'utf8'));
  const url = truth.url || 'https://example.com/';
  try {
    const window = dom(html, url).window;
    const started = performance.now();
    const result = await Defuddle(window.document, url, { separateMarkdown: true, useAsync: false });
    times.defuddle[id] = performance.now() - started;
    results.defuddle[id] = text(result.content);
    markdown.defuddle[id] = result.contentMarkdown || '';
    window.close();
  } catch (error) {
    results.defuddle[id] = '';
    console.error(`defuddle ${id}: ${error.message}`);
  }
  try {
    const window = dom(html, url).window;
    const started = performance.now();
    const article = new Readability(window.document).parse();
    times.readability[id] = performance.now() - started;
    results.readability[id] = article?.textContent || '';
    markdown.readability[id] = article?.content || '';
    window.close();
  } catch (error) {
    results.readability[id] = '';
    console.error(`readability ${id}: ${error.message}`);
  }
}
for (const name of Object.keys(results)) {
  fs.writeFileSync(path.join(out, `${name}.json`), JSON.stringify(results[name]));
  fs.writeFileSync(path.join(out, `${name}-output.json`), JSON.stringify(markdown[name]));
  fs.writeFileSync(path.join(out, `${name}-times.json`), JSON.stringify(times[name]));
  const t = Object.values(times[name]).sort((a, b) => a - b);
  const q = (p) => t[Math.min(t.length - 1, Math.floor(p * t.length))].toFixed(1);
  console.log(`${name}: ${t.length} pages, extract p50 ${q(0.5)} / p95 ${q(0.95)} / max ${q(1)} ms`);
}
