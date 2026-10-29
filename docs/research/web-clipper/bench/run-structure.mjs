// Structure fidelity: renders each page of structure-pages.json in headless
// Chrome (scripts on, network on, a fresh temporary profile), counts the
// structures of its hand-picked content element (the reference), saves the
// rendered HTML for the Rust extractors, and runs Defuddle (core) and
// Readability in the page. `count` then counts every extractor's output the
// same way, in a blank page.
//
//   node bench/run-structure.mjs render <data dir>
//   node bench/run-structure.mjs count <data dir>
import { createRequire } from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const [mode, dataArg] = process.argv.slice(2);
const data = path.resolve(dataArg);
const bench = path.dirname(new URL(import.meta.url).pathname);
const require = createRequire(path.join(data, 'js', 'package.json'));
const puppeteer = require('puppeteer-core');
const lib = (p) => fs.readFileSync(path.join(data, 'js', 'node_modules', p), 'utf8');
const pages = JSON.parse(fs.readFileSync(path.join(bench, 'structure-pages.json'), 'utf8'));
const dir = path.join(data, 'structure');
fs.mkdirSync(dir, { recursive: true });

// Counted the same way for the reference element and every output.
function counter() {
  return (root) => {
    const all = (s) => Array.from(root.querySelectorAll(s));
    const topLevel = (s) => all(s).filter((e) => !e.parentElement?.closest(s));
    const lang = /(^|\s)(language|lang|highlight-source|highlight)-[a-z0-9+#-]+|brush:/i;
    const hasLang = (pre) => [pre, ...pre.querySelectorAll('code')].some((e) => lang.test(e.className || '') || e.getAttribute('data-lang') || e.getAttribute('data-language'));
    const images = all('img').filter((i) => {
      const w = Number(i.getAttribute('width') || 0), h = Number(i.getAttribute('height') || 0);
      return !(w && h && w < 32 && h < 32) && (i.getAttribute('src') || i.getAttribute('data-src') || i.getAttribute('srcset'));
    });
    const tables = topLevel('table').filter((t) => t.querySelectorAll('tr').length >= 2);
    const pre = all('pre');
    return {
      headings: all('h1,h2,h3,h4,h5,h6').length,
      items: all('li').length,
      links: all('a[href]').length,
      images: images.length,
      code: pre.length,
      codeLang: pre.filter(hasLang).length,
      tables: tables.length,
      math: topLevel('math, mjx-container, .katex, .MathJax, .ltx_Math, span.math, div.math').length,
      footnotes: all('sup').filter((s) => s.querySelector('a[href*="#"]')).length + all('a.footnote-ref, a[data-footnote-ref]').filter((a) => !a.closest('sup')).length,
      words: (root.textContent || '').split(/\s+/).filter(Boolean).length,
    };
  };
}

const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'structure-chrome-'));
const browser = await puppeteer.launch({
  executablePath: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: true,
  userDataDir: profile,
  args: ['--no-first-run', '--no-default-browser-check', '--disable-extensions'],
});

if (mode === 'render') {
  const core = lib('defuddle/dist/index.js');
  const readability = lib('@mozilla/readability/Readability.js');
  const reference = {}, defuddle = {}, readable = {}, times = {};
  for (const [name, url, selector] of pages) {
    const page = await browser.newPage();
    await page.setViewport({ width: 1280, height: 900 });
    await page.setUserAgent('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36');
    try {
      await page.goto(url, { waitUntil: 'networkidle2', timeout: 45000 });
    } catch (error) {
      console.error(`${name}: ${error.message} (going on with what loaded)`);
    }
    await new Promise((r) => setTimeout(r, 1500));
    try {
      const result = await page.evaluate((count, selector, core, readability, url) => {
        const counts = new Function(`return (${count})()`)();
        const ref = selector.split(', ').map((s) => document.querySelector(s)).find((e) => e && e.textContent.trim().length > 200);
        if (!ref) return { missing: true };
        const reference = counts(ref);
        const html = '<!doctype html>' + document.documentElement.outerHTML;
        const scope = {};
        new Function('module', 'exports', 'self', core).call(scope, undefined, undefined, scope);
        const D = scope.Defuddle.default || scope.Defuddle;
        let started = performance.now();
        const d = new D(document, { url, useAsync: false }).parse();
        const defuddleMs = performance.now() - started;
        const R = new Function(readability + '\n;return Readability;')();
        const clone = document.cloneNode(true);
        started = performance.now();
        const r = new R(clone).parse();
        const readabilityMs = performance.now() - started;
        return { reference, html, defuddle: d.content, readability: r?.content || '', defuddleMs, readabilityMs };
      }, counter.toString(), selector, core, readability, url);
      if (result.missing) {
        console.error(`${name}: no content element for ${selector}; left out`);
      } else {
        reference[name] = result.reference;
        defuddle[name] = result.defuddle;
        readable[name] = result.readability;
        times[name] = { defuddle: result.defuddleMs, readability: result.readabilityMs };
        fs.writeFileSync(path.join(dir, `${name}.html`), result.html);
        console.error(`${name}: ${result.reference.words} words, defuddle ${result.defuddleMs.toFixed(0)} ms`);
      }
    } catch (error) {
      console.error(`${name}: ${String(error.message).slice(0, 200)}`);
    }
    await page.close();
  }
  fs.writeFileSync(path.join(dir, 'reference.json'), JSON.stringify(reference, null, 1));
  fs.writeFileSync(path.join(dir, 'out-defuddle.json'), JSON.stringify(defuddle));
  fs.writeFileSync(path.join(dir, 'out-readability.json'), JSON.stringify(readable));
  fs.writeFileSync(path.join(dir, 'times-js.json'), JSON.stringify(times, null, 1));
} else {
  const reference = JSON.parse(fs.readFileSync(path.join(dir, 'reference.json'), 'utf8'));
  const tools = fs.readdirSync(dir).filter((f) => f.startsWith('out-')).map((f) => f.slice(4, -5));
  const page = await browser.newPage();
  await page.setJavaScriptEnabled(true);
  await page.goto('about:blank');
  const kinds = ['headings', 'items', 'links', 'images', 'code', 'codeLang', 'tables', 'math', 'footnotes', 'words'];
  const table = {};
  for (const tool of tools) {
    const outputs = JSON.parse(fs.readFileSync(path.join(dir, `out-${tool}.json`), 'utf8'));
    const sums = Object.fromEntries(kinds.map((k) => [k, { kept: 0, ref: 0, pages: 0, extra: 0 }]));
    const perPage = {};
    for (const [name, ref] of Object.entries(reference)) {
      const counts = await page.evaluate((count, html) => {
        const t = document.createElement('template');
        t.innerHTML = html || '';
        const div = document.createElement('div');
        div.append(t.content);
        return new Function(`return (${count})()`)()(div);
      }, counter.toString(), outputs[name] || '');
      perPage[name] = counts;
      for (const k of kinds) {
        if (!ref[k]) continue;
        sums[k].kept += Math.min(counts[k], ref[k]) / ref[k];
        sums[k].extra += Math.max(0, counts[k] - ref[k]) / ref[k];
        sums[k].pages += 1;
      }
    }
    table[tool] = { perPage, retained: Object.fromEntries(kinds.map((k) => [k, sums[k].pages ? sums[k].kept / sums[k].pages : null])), extra: Object.fromEntries(kinds.map((k) => [k, sums[k].pages ? sums[k].extra / sums[k].pages : null])), pages: Object.fromEntries(kinds.map((k) => [k, sums[k].pages])) };
  }
  fs.writeFileSync(path.join(dir, 'scores.json'), JSON.stringify(table, null, 1));
  const pad = (s, n) => String(s).padEnd(n);
  console.log(pad('retained (mean of min(out,ref)/ref)', 38) + kinds.map((k) => pad(k, 10)).join(''));
  console.log(pad('pages with any', 38) + kinds.map((k) => pad(table[tools[0]].pages[k], 10)).join(''));
  for (const tool of tools) console.log(pad(tool, 38) + kinds.map((k) => pad(table[tool].retained[k] == null ? '-' : table[tool].retained[k].toFixed(2), 10)).join(''));
  console.log('\nextra (mean of max(0,out-ref)/ref; above 0 means more than the content area holds)');
  for (const tool of tools) console.log(pad(tool, 38) + kinds.map((k) => pad(table[tool].extra[k] == null ? '-' : table[tool].extra[k].toFixed(2), 10)).join(''));
}
await browser.close();
fs.rmSync(profile, { recursive: true, force: true });
