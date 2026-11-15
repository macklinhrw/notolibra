// Readings: web pages made into a lesson's source notes, the same way every
// time (docs/learn-readings.md).
//
//   node scripts/learn/readings.mjs capture <source.md>... [--page N]
//   node scripts/learn/readings.mjs build <source.md>... [--keep-going] [--fix-links]
//   node scripts/learn/readings.mjs check <note.md>... [--fix-links]
//   node scripts/learn/readings.mjs extract <source.md> --page N   (what the reading sees, as JSON)
//
// A source note lists its pages in its properties:
//
//   pages:
//     - url: "https://docs.python.org/3/library/collections.html"
//       title: "collections — Counter, deque, defaultdict"  # its section heading
//       code: python             # language for code blocks the page leaves unlabelled
//       select: "#counter-objects, #deque-objects"  # optional: only these parts
//       drop: [".sidebar-ad"]    # optional: parts left out (CSS selectors)
//       drop_text: ["On This Page"]  # optional: paragraphs or headings left out, by their whole text
//       click: ["button[aria-expanded=false]"]  # optional: pressed before capture (collapsed answers)
//       allow: ["figure-dropped:logo.png"]  # optional: problems accepted, by rule (and part of the message)
//       defuddle: {removeLowScoring: false}  # optional: Defuddle's own options, by its names
//       reading: as-drawn        # optional: Save page's reading for dashboards (default: Defuddle's)
//       snapshot: "<sha256>"     # written by capture
//       retrieved: "2026-11-03"  # written by capture
//
// capture is the only step that uses the network. It opens each page in
// headless Google Chrome (a fresh temporary profile, never the user's),
// scrolls it so lazy images load, and freezes the page as drawn: its DOM
// after scripts, with its style sheets and images, stored by hash in
// `.web/` beside the note (zstd). build is offline and deterministic: it
// replays each snapshot with scripts off and every other request refused,
// reads it with the app's own Save page script (src/save_page.rs: the pinned
// Defuddle, then the as-drawn reading), and hands the result to
// `web_note`'s `reading` program, which converts it with the app's
// converter, lays the note out, and checks it. The same snapshots always
// give the same note, byte for byte. A note that fails a check is not
// written; the problems are printed with the rule that fixes each.
//
// Needs playwright-core and Google Chrome: PLAYWRIGHT_FROM names a folder
// whose node_modules has playwright-core (default: this repo).

import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '..', '..');
const require = createRequire(process.env.PLAYWRIGHT_FROM ? path.join(process.env.PLAYWRIGHT_FROM, 'package.json') : import.meta.url);
const { chromium } = require('playwright-core');
const YAML = require('yaml');

const CHROME = process.env.CHROME_PATH || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const VIEWPORT = { width: 1280, height: 1000 };
const SAVE_PAGE_JS = path.join(repo, 'native/crates/applets/browser/assets/save_page/page.js');
const DEFUDDLE_JS = path.join(repo, 'native/crates/applets/browser/assets/defuddle/defuddle.js');
const READING_BIN = path.join(repo, 'native/target/release/reading');

// ---- notes -----------------------------------------------------------

/** The note's properties, the YAML text they came from, and its body. */
function readNote(file) {
  const text = fs.readFileSync(file, 'utf8');
  const match = /^---\n([\s\S]*?)\n---\n/.exec(text);
  if (!match) throw new Error(`${file}: no properties block`);
  return { text, yaml: match[1], properties: YAML.parse(match[1]) || {}, body: text.slice(match[0].length) };
}

/** The vault holding `file`: the nearest folder with `.obsidian` or `.second-brain`. */
function vaultOf(file) {
  let dir = path.dirname(path.resolve(file));
  while (dir !== path.dirname(dir)) {
    if (fs.existsSync(path.join(dir, '.obsidian')) || fs.existsSync(path.join(dir, '.second-brain'))) return dir;
    dir = path.dirname(dir);
  }
  throw new Error(`${file} isn't in a vault`);
}

/** Sets `pages` in the note's properties, keeping every other line as written. */
function writePages(file, pages) {
  const { text, yaml } = readNote(file);
  const doc = YAML.parseDocument(yaml);
  doc.set('pages', doc.createNode(pages, { aliasDuplicateObjects: false }));
  const out = `---\n${doc.toString({ lineWidth: 0 }).trimEnd()}\n---\n${text.slice(yaml.length + 9)}`;
  fs.writeFileSync(file, out);
}

function pagesOf(file) {
  const { properties } = readNote(file);
  const pages = properties.pages;
  if (!Array.isArray(pages) || pages.length === 0) {
    throw new Error(`${file}: no pages in its properties. List them as pages: [{url, title}] (docs/learn-readings.md).`);
  }
  for (const [i, page] of pages.entries()) {
    if (!page || typeof page.url !== 'string' || !/^https?:\/\//.test(page.url)) throw new Error(`${file}: page ${i + 1} has no http(s) url.`);
    if (typeof page.title !== 'string' || !page.title.trim()) throw new Error(`${file}: page ${i + 1} (${page.url}) has no title; it becomes the page's section heading.`);
  }
  return pages;
}

// ---- snapshots -------------------------------------------------------

const sha256 = (bytes) => crypto.createHash('sha256').update(bytes).digest('hex');
const store = (file) => path.join(path.dirname(path.resolve(file)), '.web');

/** Writes `bytes` zstd-compressed under its hash; the hash. */
function putBlob(dir, bytes) {
  const hash = sha256(bytes);
  const target = path.join(dir, `${hash}.zst`);
  if (!fs.existsSync(target)) {
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(target, zlib.zstdCompressSync(bytes, { params: { [zlib.constants.ZSTD_c_compressionLevel]: 19 } }));
  }
  return hash;
}

function getBlob(dir, hash) {
  const target = path.join(dir, `${hash}.zst`);
  if (!fs.existsSync(target)) throw new Error(`snapshot part ${hash} is missing from ${dir}; capture the page again.`);
  const bytes = zlib.zstdDecompressSync(fs.readFileSync(target));
  if (sha256(bytes) !== hash) throw new Error(`snapshot part ${hash} in ${dir} is damaged; capture the page again.`);
  return bytes;
}

async function launch() {
  return chromium.launch({
    executablePath: CHROME,
    headless: true,
    args: ['--no-first-run', '--no-default-browser-check', '--disable-extensions', '--hide-scrollbars', '--mute-audio'],
  });
}

// What capture keeps of a page's requests: what drawing it needs.
const KEPT_TYPES = new Set(['stylesheet', 'image', 'font']);

async function capturePage(browser, page, dir) {
  // A headless browser says so in its user agent, and some sites refuse it.
  const version = browser.version().replace(/^HeadlessChrome\//, '');
  const userAgent = `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${version} Safari/537.36`;
  const context = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: 1, locale: 'en-US', timezoneId: 'UTC', userAgent });
  const tab = await context.newPage();
  const resources = new Map();
  tab.on('response', async (response) => {
    const request = response.request();
    if (!KEPT_TYPES.has(request.resourceType()) || response.status() !== 200) return;
    try {
      const body = await response.body();
      resources.set(response.url(), { type: response.headers()['content-type'] || '', body });
    } catch {
      // Redirected or gone before it was read: replay goes without it.
    }
  });
  const response = await tab.goto(page.url, { waitUntil: 'load', timeout: 60000 });
  if (!response || response.status() >= 400) throw new Error(`${page.url} answered ${response ? response.status() : 'nothing'}`);
  await tab.waitForLoadState('networkidle', { timeout: 15000 }).catch(() => {});
  // Collapsed parts opened: every <details>, and what `click` names (an
  // FAQ's answers), pressed once each.
  await tab.evaluate(() => document.querySelectorAll('details').forEach((d) => { d.open = true; }));
  for (const selector of [].concat(page.click || [])) {
    const targets = await tab.locator(selector).all();
    if (!targets.length) throw new Error(`${page.url}: click "${selector}" matches nothing`);
    for (const target of targets) await target.click({ timeout: 5000 }).catch(() => {});
    await tab.waitForTimeout(500);
  }
  // Scroll through, so lazy images and sections load, then back up.
  await tab.evaluate(async () => {
    const pause = (ms) => new Promise((r) => setTimeout(r, ms));
    let last = -1;
    for (let i = 0; i < 400 && scrollY !== last; i++) {
      last = scrollY;
      scrollBy(0, innerHeight * 0.7);
      await pause(120);
    }
    scrollTo(0, 0);
    await pause(300);
  });
  await tab.waitForLoadState('networkidle', { timeout: 15000 }).catch(() => {});
  await tab.waitForTimeout(1000);
  // Freeze the page as drawn: style rules scripts inserted (CSS-in-JS)
  // written out, each image pinned to the file it shows with its drawn
  // size, scripts and noscript (which a page without scripts would show)
  // removed.
  const html = await tab.evaluate(() => {
    // MathJax 3 replaces each formula's TeX with what it draws; its TeX is
    // only in MathJax's own list: kept on the formula as `data-tex`.
    try {
      const mathDocument = window.MathJax && window.MathJax.startup && window.MathJax.startup.document;
      for (const item of (mathDocument && mathDocument.math) || []) {
        const root = item.typesetRoot;
        if (root && root.setAttribute && typeof item.math === 'string') {
          root.setAttribute('data-tex', item.math);
          root.setAttribute('data-tex-display', item.display ? 'block' : 'inline');
        }
      }
    } catch {
      // Not MathJax 3: its scripts (MathJax 2) or KaTeX's annotations carry the TeX.
    }
    for (const style of document.querySelectorAll('style')) {
      const sheet = style.sheet;
      if (sheet && sheet.cssRules.length && !style.textContent.trim()) {
        style.textContent = [...sheet.cssRules].map((r) => r.cssText).join('\n');
      }
    }
    if (document.adoptedStyleSheets && document.adoptedStyleSheets.length) {
      const style = document.createElement('style');
      style.textContent = document.adoptedStyleSheets.flatMap((s) => [...s.cssRules].map((r) => r.cssText)).join('\n');
      document.head.appendChild(style);
    }
    for (const img of document.images) {
      if (img.currentSrc) img.setAttribute('src', img.currentSrc);
      img.removeAttribute('srcset');
      img.removeAttribute('loading');
      for (const key of ['data-src', 'data-srcset', 'data-lazy-src']) img.removeAttribute(key);
      const box = img.getBoundingClientRect();
      if (!img.getAttribute('width') && box.width) img.setAttribute('width', String(Math.round(box.width)));
      if (!img.getAttribute('height') && box.height) img.setAttribute('height', String(Math.round(box.height)));
    }
    for (const source of document.querySelectorAll('picture source')) source.remove();
    // (Math scripts stay: MathJax 2 keeps each formula's TeX in a
    // `<script type="math/tex">`, which never runs and Defuddle reads.)
    for (const node of document.querySelectorAll('script, noscript, iframe[src*="googletagmanager"]')) {
      if (!/^math\//i.test(node.getAttribute('type') || '')) node.remove();
    }
    const doctype = document.doctype ? `<!DOCTYPE ${document.doctype.name}>` : '<!DOCTYPE html>';
    return `${doctype}\n${document.documentElement.outerHTML}`;
  });
  const finalUrl = tab.url();
  // Pictures the page shows that it never fetched (lazy ones out of view,
  // or loaded only on zoom): fetched now, with the page's cookies and as its
  // referrer, so the snapshot holds every picture it names.
  const named = await tab.evaluate(() => [...new Set([...document.images].map((img) => img.src).filter((src) => /^https?:/.test(src)))]);
  for (const url of named) {
    if (resources.has(url)) continue;
    try {
      const response = await context.request.get(url, { headers: { referer: finalUrl }, timeout: 20000 });
      const type = response.headers()['content-type'] || '';
      if (response.ok() && /^image\//.test(type)) resources.set(url, { type, body: await response.body() });
    } catch {
      // Gone or refused: build reports it as a picture left on the web.
    }
  }
  await context.close();
  const kept = [];
  for (const [url, { type, body }] of [...resources.entries()].sort(([a], [b]) => (a < b ? -1 : 1))) {
    kept.push({ url, type, sha256: putBlob(dir, body) });
  }
  const bundle = { url: page.url, finalUrl, viewport: VIEWPORT, html: putBlob(dir, Buffer.from(html, 'utf8')), resources: kept };
  return putBlob(dir, Buffer.from(JSON.stringify(bundle, null, 1), 'utf8'));
}

async function capture(files, only) {
  const browser = await launch();
  try {
    for (const file of files) {
      const pages = pagesOf(file);
      const dir = store(file);
      const today = new Date().toISOString().slice(0, 10);
      for (const [i, page] of pages.entries()) {
        if (only && only !== i + 1) continue;
        process.stdout.write(`${path.basename(file)} · page ${i + 1} ${page.url} … `);
        const hash = await capturePage(browser, page, dir);
        if (hash === page.snapshot) {
          console.log('unchanged');
        } else {
          page.snapshot = hash;
          page.retrieved = today;
          console.log(`snapshot ${hash.slice(0, 12)}`);
        }
      }
      writePages(file, pages);
      pruneSnapshots(path.dirname(path.resolve(file)));
    }
  } finally {
    await browser.close();
  }
}

/**
 * Removes snapshot parts in `dir/.web` that no note in `dir` uses any more
 * (pages captured again), keeping every part a listed snapshot names.
 */
function pruneSnapshots(dir) {
  const web = path.join(dir, '.web');
  if (!fs.existsSync(web)) return;
  const keep = new Set();
  for (const entry of fs.readdirSync(dir)) {
    if (!entry.endsWith('.md')) continue;
    let pages;
    try {
      pages = readNote(path.join(dir, entry)).properties.pages;
    } catch {
      continue;
    }
    for (const page of Array.isArray(pages) ? pages : []) {
      if (!page || !page.snapshot || !fs.existsSync(path.join(web, `${page.snapshot}.zst`))) continue;
      keep.add(page.snapshot);
      const bundle = JSON.parse(getBlob(web, page.snapshot).toString('utf8'));
      keep.add(bundle.html);
      for (const resource of bundle.resources) keep.add(resource.sha256);
    }
  }
  let removed = 0;
  for (const entry of fs.readdirSync(web)) {
    if (entry.endsWith('.zst') && !keep.has(entry.slice(0, -4))) {
      fs.unlinkSync(path.join(web, entry));
      removed++;
    }
  }
  if (removed) console.log(`${path.relative(process.cwd(), web)}: ${removed} unused snapshot parts removed`);
}

// ---- reading a snapshot ----------------------------------------------

let saveScript;
function saveScriptSource() {
  if (!saveScript) {
    const page = fs.readFileSync(SAVE_PAGE_JS, 'utf8');
    const defuddle = fs.readFileSync(DEFUDDLE_JS, 'utf8');
    saveScript = page.replace('__DEFUDDLE__', () => defuddle);
  }
  return saveScript;
}

/**
 * Replays one snapshot with scripts off and reads it as Save page does.
 * Before reading: `select` keeps only those parts, `drop` removes parts,
 * and same-page links around code (an API docs' cross-references, which
 * Defuddle takes for permalinks and removes with their text) become their
 * code. Also lists the large pictures and the paragraphs of the part
 * Defuddle took as the content, so build can tell when the reading left a
 * figure or text out.
 */
async function readSnapshot(browser, file, page) {
  if (!page.snapshot) throw new Error(`${path.basename(file)}: page ${page.url} has no snapshot yet; run capture first.`);
  const dir = store(file);
  const bundle = JSON.parse(getBlob(dir, page.snapshot).toString('utf8'));
  const html = getBlob(dir, bundle.html);
  const resources = new Map(bundle.resources.map((r) => [r.url, r]));
  const context = await browser.newContext({ viewport: bundle.viewport || VIEWPORT, deviceScaleFactor: 1, javaScriptEnabled: false, locale: 'en-US', timezoneId: 'UTC' });
  const tab = await context.newPage();
  await tab.route('**/*', async (route) => {
    const request = route.request();
    const url = request.url();
    if (request.isNavigationRequest() && request.frame() === tab.mainFrame() && url === bundle.finalUrl) {
      return route.fulfill({ status: 200, contentType: 'text/html; charset=utf-8', body: html });
    }
    const resource = resources.get(url);
    if (resource) return route.fulfill({ status: 200, contentType: resource.type || undefined, body: getBlob(dir, resource.sha256) });
    return route.abort();
  });
  await tab.goto(bundle.finalUrl, { waitUntil: 'load', timeout: 60000 });
  // Aquascope blocks (the Brown Rust Book's memory and permission diagrams,
  // drawn by its scripts into CodeMirror and tables): the code the reader
  // sees as a Rust code block, then the diagram as drawn, as a picture.
  // Last to first: a replaced block no longer matches, and the blocks above
  // keep their places.
  const aquascopes = await tab.locator('div.aquascope').all();
  for (const block of aquascopes.reverse()) {
    if (!(await block.isVisible())) continue;
    const rect = await block.evaluate((node) => {
      const r = node.getBoundingClientRect();
      return { x: r.left + window.scrollX, y: r.top + window.scrollY, width: r.width, height: r.height };
    });
    if (rect.width < 1 || rect.height < 1) continue;
    const png = await tab.screenshot({ fullPage: true, clip: rect, animations: 'disabled', caret: 'hide', timeout: 60000 });
    await block.evaluate((node, b64) => {
      const lines = [...node.querySelectorAll('.cm-line')].filter((l) => !l.classList.contains('hidden-line') && getComputedStyle(l).display !== 'none');
      const text = lines.map((line) => {
        const walker = document.createTreeWalker(line, NodeFilter.SHOW_TEXT);
        let out = '';
        for (let t = walker.nextNode(); t; t = walker.nextNode()) {
          // Widgets inside the line (step markers, permission boxes) are
          // not the program's text.
          let widget = false;
          for (let el = t.parentElement; el && el !== line; el = el.parentElement) {
            if (el.getAttribute('contenteditable') === 'false' || el.classList.contains('step-marker')) widget = true;
          }
          if (widget) continue;
          out += t.textContent;
        }
        return out.replace(/\u200b/g, '');
      }).join('\n').replace(/\s+$/, '');
      const pre = document.createElement('pre');
      const code = document.createElement('code');
      code.className = 'language-rust';
      code.textContent = text;
      pre.appendChild(code);
      const figure = document.createElement('figure');
      const img = document.createElement('img');
      img.src = `data:image/png;base64,${b64}`;
      const box = node.getBoundingClientRect();
      img.width = Math.round(box.width);
      img.height = Math.round(box.height);
      img.alt = 'Aquascope diagram of the program above';
      figure.appendChild(img);
      const caption = document.createElement('figcaption');
      caption.textContent = 'Aquascope diagram of the program above, as drawn on the Brown site.';
      figure.appendChild(caption);
      node.replaceWith(pre, figure);
    }, png.toString('base64'));
  }
  // Angle brackets in a heading's or a link's code (`Box<T>`): the note's
  // contents list and link text lose code's backticks, and a bare `<T>` reads
  // as HTML there, so they become the look-alike quotes ‹ › (U+2039, U+203A).
  await tab.evaluate(() => {
    for (const code of document.querySelectorAll('h1 code, h2 code, h3 code, h4 code, h5 code, h6 code, a code')) {
      if (/[<>]/.test(code.textContent)) code.textContent = code.textContent.replace(/</g, '\u2039').replace(/>/g, '\u203a');
    }
  });
  // A quote holding only a code block (sqlite.org indents its examples so):
  // the code block, which the note can label. A list whose every item opens
  // with a heading (serde.rs's attribute reference): its items' contents in
  // place of the list, so the headings join the outline.
  await tab.evaluate(() => {
    for (const quote of [...document.querySelectorAll('blockquote')]) {
      const kids = [...quote.children];
      if (kids.length === 1 && kids[0].localName === 'pre' && !quote.textContent.replace(kids[0].textContent, '').trim()) quote.replaceWith(kids[0]);
    }
    for (const list of [...document.querySelectorAll('ul, ol')]) {
      const items = [...list.children];
      if (!items.length || !items.every((li) => li.localName === 'li' && li.firstElementChild && /^h[1-6]$/.test(li.firstElementChild.localName))) continue;
      const parts = [];
      for (const li of items) parts.push(...li.childNodes);
      list.replaceWith(...parts);
    }
  });
  // Accordions (Base UI's on the Claude docs): a panel hidden "until found"
  // is content the page's own search reveals, so it is shown; a button that
  // is a heading's title becomes its text, since buttons are removed below.
  await tab.evaluate(() => {
    for (const panel of document.querySelectorAll('[hidden="until-found"]')) {
      panel.removeAttribute('hidden');
      panel.style.height = 'auto';
    }
    for (const button of document.querySelectorAll('h1 button, h2 button, h3 button, h4 button, h5 button, h6 button')) {
      button.replaceWith(document.createTextNode(button.textContent.trim()));
    }
  });
  const prepared = await tab.evaluate(({ select, drop }) => {
    const problems = [];
    if (select) {
      const keep = [...document.querySelectorAll(select)];
      if (!keep.length) problems.push(`select "${select}" matches nothing`);
      else {
        const main = document.createElement('main');
        for (const node of keep) main.appendChild(node);
        document.body.replaceChildren(main);
      }
    }
    for (const selector of drop || []) {
      const nodes = document.querySelectorAll(selector);
      if (!nodes.length) problems.push(`drop "${selector}" matches nothing`);
      for (const node of nodes) node.remove();
    }
    for (const link of document.querySelectorAll('a[href^="#"]')) {
      if (link.querySelector('code') && link.textContent.trim()) link.replaceWith(...link.childNodes);
    }
    // Other same-page links (`a.reference.internal`, a cross-reference to
    // a section) can match Defuddle's clutter selectors by their classes and
    // go with their words; footnote references keep theirs, which Defuddle
    // reads.
    for (const link of document.querySelectorAll('a[href^="#"]')) {
      const footnote = link.closest('sup') || /foot|note|fn|cite/i.test(`${link.className} ${link.getAttribute('role') || ''} ${link.getAttribute('href')}`);
      if (!footnote && link.textContent.trim()) link.removeAttribute('class');
    }
    // Pictures in an accessible wrapper (`<span role="img" aria-label>`):
    // Defuddle scores the block by its words alone and can remove it
    // ("Recommended …" reads as a promotion). A figure, with the label as
    // its caption, is content to Defuddle.
    for (const wrapper of document.querySelectorAll('[role="img"]')) {
      const img = wrapper.querySelector('img');
      if (!img || wrapper.closest('figure')) continue;
      const label = (wrapper.getAttribute('aria-label') || wrapper.getAttribute('title') || '').trim();
      const figure = document.createElement('figure');
      img.alt = img.alt || label;
      figure.appendChild(img);
      if (label) {
        const caption = document.createElement('figcaption');
        caption.textContent = label;
        figure.appendChild(caption);
      }
      wrapper.replaceWith(figure);
    }
    // Large inline SVG drawings (diagrams drawn into the page): pictures,
    // stored with the snapshot's images under a made-up address.
    const drawings = [];
    for (const svg of document.querySelectorAll('svg')) {
      const box = svg.getBoundingClientRect();
      if (box.width < 240 || box.height < 120 || svg.parentElement.closest('svg')) continue;
      const copy = svg.cloneNode(true);
      copy.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
      if (!copy.getAttribute('width')) copy.setAttribute('width', String(Math.round(box.width)));
      if (!copy.getAttribute('height')) copy.setAttribute('height', String(Math.round(box.height)));
      const text = new XMLSerializer().serializeToString(copy);
      const url = `https://readings.invalid/drawing-${drawings.length + 1}.svg`;
      drawings.push({ url, text });
      const img = document.createElement('img');
      img.src = url;
      img.alt = svg.getAttribute('aria-label') || (svg.querySelector('title') || {}).textContent || '';
      img.width = Math.round(box.width);
      img.height = Math.round(box.height);
      const figure = document.createElement('figure');
      figure.appendChild(img);
      svg.replaceWith(figure);
    }
    // Controls are never content (a picture's zoom button, copy buttons).
    for (const button of document.querySelectorAll('button')) {
      if (!button.closest('pre, code, table')) button.remove();
    }
    // Inline code's classes (an API docs' `code.xref.py-mod`) can match
    // Defuddle's clutter selectors, which then take the word out of its
    // sentence; inline code needs none. Plain spans are only wrappers, and
    // Defuddle's standardizing can drop one with its word: unwrapped.
    for (const code of document.querySelectorAll('code')) {
      if (!code.closest('pre')) code.removeAttribute('class');
    }
    for (const span of document.querySelectorAll('span')) {
      if (!span.attributes.length && !span.closest('pre')) span.replaceWith(...span.childNodes);
    }
    // MathJax 2's formulas: each `<script type="math/tex">` (its TeX) as
    // `<math data-latex>`, Defuddle's own form, in place of what MathJax drew.
    // As KaTeX writes MathML: the TeX in an annotation (an empty <math> is
    // dropped).
    const texMath = (tex, display) => {
      const NS = 'http://www.w3.org/1998/Math/MathML';
      const math = document.createElementNS(NS, 'math');
      math.setAttribute('data-latex', tex);
      math.setAttribute('display', display ? 'block' : 'inline');
      const semantics = document.createElementNS(NS, 'semantics');
      const row = document.createElementNS(NS, 'mrow');
      const text = document.createElementNS(NS, 'mtext');
      text.textContent = tex;
      row.appendChild(text);
      const annotation = document.createElementNS(NS, 'annotation');
      annotation.setAttribute('encoding', 'application/x-tex');
      annotation.textContent = tex;
      semantics.append(row, annotation);
      math.appendChild(semantics);
      return math;
    };
    for (const script of document.querySelectorAll('script[type^="math/tex"]')) {
      const display = /mode\s*=\s*display/i.test(script.getAttribute('type'));
      for (let prev = script.previousElementSibling; prev && /\bMathJax/.test(prev.className || ''); prev = script.previousElementSibling) prev.remove();
      script.replaceWith(texMath(script.textContent.trim(), display));
    }
    // MathJax 3's formulas, with the TeX capture kept on each.
    for (const container of document.querySelectorAll('mjx-container[data-tex]')) {
      container.replaceWith(texMath(container.getAttribute('data-tex').trim(), container.getAttribute('data-tex-display') === 'block'));
    }
    // A code block's language from its wrapper (a notebook cell's
    // `div.highlight-ipynb.hl-python`), where its own markup has none.
    for (const pre of document.querySelectorAll('pre')) {
      let language = '';
      for (let el = pre; el && el !== document.body && !language; el = el.parentElement) {
        const m = /(?:^|\s)(?:hl|highlight|language|lang)-(?!ipynb\b|source\b|default\b|none\b)([a-z][a-z0-9+#]*)/i.exec(el.getAttribute('class') || '');
        if (m) language = m[1].toLowerCase();
      }
      if (!language) continue;
      let code = pre.querySelector('code');
      if (!code) {
        code = document.createElement('code');
        code.append(...pre.childNodes);
        pre.appendChild(code);
      }
      code.setAttribute('class', `language-${language}`);
      code.setAttribute('data-lang', language);
    }
    // Pictures written into the page (`data:` URLs: a notebook's plots),
    // stored like the page's images under a made-up address.
    for (const img of document.querySelectorAll('img[src^="data:image/"]')) {
      const box = img.getBoundingClientRect();
      if (box.width < 32 || box.height < 32) continue;
      const m = /^data:(image\/[a-z+.-]+);base64,(.*)$/i.exec(img.getAttribute('src'));
      if (!m) continue;
      const url = `https://readings.invalid/picture-${drawings.length + 1}.${m[1].split('/')[1].replace('svg+xml', 'svg').replace('jpeg', 'jpg')}`;
      drawings.push({ url, base64: m[2], type: m[1] });
      img.setAttribute('src', url);
      if (/^No description has been provided/i.test(img.alt)) img.alt = '';
    }
    // A type written a token per italic element (Sphinx's `(<a><em>Literal</em></a>
    // <em>[</em><em>'linear'</em><em>, </em>…<em>]</em>)`): one code span.
    const token = (node) => node.nodeType === 1
      ? (node.localName === 'em' && !node.querySelector('*')) || (node.localName === 'a' && (node.children.length === 0 || (node.children.length === 1 && node.firstElementChild.localName === 'em' && node.textContent === node.firstElementChild.textContent)))
      : node.nodeType === 3 && /^[\s,|\[\]]*$/.test(node.textContent) && node.textContent.length > 0;
    for (const p of document.querySelectorAll('dl.field-list p, dl.field-list dd, dd.field-odd p, dd.field-even p')) {
      let run = [];
      const flush = () => {
        while (run.length && run[run.length - 1].nodeType === 3 && /^[\s,|]*$/.test(run[run.length - 1].textContent)) run.pop();
        if (run.filter((n) => n.nodeType === 1).length >= 2) {
          const code = document.createElement('code');
          code.textContent = run.map((n) => n.textContent).join('');
          run[0].replaceWith(code);
          for (const n of run.slice(1)) n.remove();
        }
        run = [];
      };
      for (const node of [...p.childNodes]) {
        if (token(node) && (run.length || node.nodeType === 1)) run.push(node);
        else flush();
      }
      flush();
    }
    // A lone `*` set as a citation (`where <cite>*</cite> is the input
    // shape`): code.
    for (const cite of document.querySelectorAll('cite')) {
      if (/^[*_]+$/.test(cite.textContent.trim())) {
        const code = document.createElement('code');
        code.textContent = cite.textContent.trim();
        cite.replaceWith(code);
      }
    }
    // API docs' "[source]" links beside a definition (Sphinx's viewcode).
    for (const link of document.querySelectorAll('dt a, a.reference.external')) {
      if (/^\[?\s*source\s*\]?$/i.test(link.textContent.trim())) link.remove();
    }
    // Permalink anchors beside headings and definitions (`¶`, `#`).
    for (const link of document.querySelectorAll('a[href^="#"]')) {
      if (['¶', '#', '§', '🔗', ''].includes(link.textContent.trim()) && !link.querySelector('img, svg')) link.remove();
    }
    // Code drawn in a monospace font without <code> (`<span
    // class="mdx-code">users</span>`, an API's signature built of a span per
    // token): its outermost monospace element becomes one code span, so it
    // reads as code and as one piece.
    const mono = (el) => /mono|courier|consolas|menlo/i.test(getComputedStyle(el).fontFamily);
    const INLINE = new Set(['span', 'em', 'i', 'strong', 'b', 'kbd', 'samp', 'var', 'tt', 'cite', 'small', 'abbr']);
    const BLOCKISH = 'p, div, ul, ol, li, table, pre, blockquote, h1, h2, h3, h4, h5, h6, dl, dt, dd, section, figure';
    // (Of blocks, only definition terms: a page may set quotes or notes in a
    // typewriter font, and those aren't code.)
    for (const el of [...document.querySelectorAll('span, em, i, strong, b, kbd, samp, var, tt, cite, small, abbr, dt')]) {
      if (!el.isConnected || el.closest('pre, code, svg, a') || !el.textContent.trim() || el.querySelector(BLOCKISH)) continue;
      if (!mono(el) || (el.parentElement && mono(el.parentElement) && !el.parentElement.matches('body'))) continue;
      const code = document.createElement('code');
      code.textContent = el.textContent.replace(/\s+/g, ' ').trim();
      if (INLINE.has(el.localName)) el.replaceWith(code);
      else el.replaceChildren(code);
    }
    return { problems, drawings };
  }, { select: page.select || '', drop: [].concat(page.drop || []) });
  // Defuddle's content patterns ("trailing non-content", social counters)
  // cut real text from articles, so readings turn them off.
  // A page's `defuddle` options go to Defuddle under its own names.
  const options = Object.assign({ removeContentPatterns: false }, page.defuddle || {});
  const known = ['removeExactSelectors', 'removePartialSelectors', 'removeHiddenElements', 'removeLowScoring', 'removeSmallImages', 'removeImages', 'removeContentPatterns', 'standardize'];
  for (const name of Object.keys(options)) {
    if (!known.includes(name)) throw new Error(`${page.url}: defuddle option "${name}" isn't one readings pass on (${known.join(', ')}; Defuddle's README names them).`);
  }
  // Readings are articles and docs: Defuddle's reading, never the as-drawn
  // one Save page uses for dashboards (which merges a docs page's paragraphs
  // with its sidebar), unless the page says `reading: as-drawn`.
  if (page.reading && page.reading !== 'as-drawn' && page.reading !== 'defuddle') throw new Error(`${page.url}: reading "${page.reading}" isn't one of defuddle (the default), as-drawn.`);
  await tab.evaluate(({ options, only }) => { self.__notolibraDefuddleOptions = options; self.__notolibraDefuddleOnly = only; }, { options, only: page.reading !== 'as-drawn' });
  const answer = await tab.evaluate((source) => (0, eval)(source), saveScriptSource());
  // The page's prose in the part Defuddle took as the content (its debug
  // answer names it; Defuddle reads a copy, so the page is as it was):
  // visible leaf blocks of 15 words or more, to check the reading keeps them.
  const { prose, pictures } = await tab.evaluate(() => {
    let root = null;
    try {
      const debug = new self.__notolibraDefuddle(document, Object.assign({ url: location.href, useAsync: false, debug: true }, self.__notolibraDefuddleOptions)).parse().debug;
      if (debug && debug.contentSelector) root = document.querySelector(debug.contentSelector);
    } catch {}
    // Also the page's main part: when Defuddle picks the wrong part, the
    // article's paragraphs must still count.
    const mains = [...document.querySelectorAll('main, article, [role="main"]')].sort((a, b) => b.textContent.length - a.textContent.length);
    const roots = [root, mains[0]].filter(Boolean).filter((r, i, all) => !all.some((o, j) => j !== i && o !== r && o.contains(r)));
    root = roots.length ? null : document.body;
    // Its large pictures, for the figure check.
    const pictures = [];
    const within = (selector) => (root ? [...root.querySelectorAll(selector)] : roots.flatMap((r) => [...r.querySelectorAll(selector)]));
    for (const img of within('img')) {
      const box = img.getBoundingClientRect();
      const style = getComputedStyle(img);
      if (box.width >= 240 && box.height >= 120 && style.visibility !== 'hidden' && style.display !== 'none' && !img.closest('nav, header, footer, aside, form')) {
        pictures.push({ src: img.src, alt: img.alt || '', width: Math.round(box.width), height: Math.round(box.height) });
      }
    }
    const BLOCKS = 'p, li, dd, blockquote, td, h1, h2, h3, h4, h5, h6, pre, div, section, article, ul, ol, table';
    const MATH = 'math, .MathJax, .MathJax_Display, .MathJax_Preview, .MathJax_SVG, mjx-container, .katex, .katex-display, .math, script';
    // Where an element is, for a `drop` selector: its nearest ancestors with
    // an id or classes (`section#comments > div.comment-body`).
    const where = (el) => {
      const parts = [];
      for (let node = el; node && node !== document.body && parts.length < 3; node = node.parentElement) {
        const classes = [...node.classList].filter((c) => /^[a-z][\w-]*$/i.test(c) && c.length < 40).slice(0, 2);
        if (node.id || classes.length || node === el) parts.unshift(node.localName + (node.id ? `#${node.id}` : '') + classes.map((c) => `.${c}`).join(''));
      }
      return parts.join(' ');
    };
    const out = [];
    for (const el of within('p, li, dd, blockquote, div')) {
      if (el.querySelector(BLOCKS) || el.closest('nav, header, footer, aside, pre, svg, form') || el.closest(MATH)) continue;
      const box = el.getBoundingClientRect();
      if (!box.width || !box.height || getComputedStyle(el).visibility === 'hidden') continue;
      // Formulas left out: drawn as glyphs here, LaTeX in the reading.
      const copy = el.cloneNode(true);
      for (const m of copy.querySelectorAll(MATH)) m.remove();
      const text = copy.textContent.replace(/\s+/g, ' ').trim();
      if ((text.match(/[\p{L}\p{N}]+/gu) || []).length >= 15) out.push({ text, where: where(el) });
    }
    return { prose: out, pictures };
  });
  await context.close();
  const extracted = typeof answer === 'string' ? JSON.parse(answer) : answer;
  if (extracted.error) throw new Error(`${page.url}: the Save page script failed: ${extracted.error}`);
  // Prose the reading lost: compared by words alone, so formatting doesn't count.
  // Short bare numbers are left out: footnote marks, which Defuddle renumbers.
  const key = (text) => (text.toLowerCase().replace(/(\p{L})(\d)|(\d)(\p{L})/gu, '$1$3 $2$4').match(/[\p{L}\p{N}]+/gu) || []).filter((w) => !/^\d{1,3}$/.test(w)).join(' ');
  const entities = (t) => t.replace(/&nbsp;/g, ' ').replace(/&amp;/g, '&').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#39;/g, "'");
  // Inline tags may split a word (`n<sup>2</sup>`) or separate two: both readings.
  const content = extracted.content.replace(/<math[\s\S]*?<\/math>/g, ' ');
  const kept = [key(entities(content.replace(/<[^>]+>/g, ' '))), key(entities(content.replace(/<[^>]+>/g, '')))];
  const lostProse = prose.filter((p) => !kept.some((k) => k.includes(key(p.text))));
  // The drawings, stored like the page's images (by hash, so the same drawing
  // is the same file).
  for (const drawing of prepared.drawings) {
    const bytes = drawing.base64 ? Buffer.from(drawing.base64, 'base64') : Buffer.from(drawing.text, 'utf8');
    resources.set(drawing.url, { url: drawing.url, type: drawing.type || 'image/svg+xml', sha256: putBlob(dir, bytes) });
  }
  return { bundle, extracted, pictures, problems: prepared.problems, lostProse, proseCount: prose.length, resources };
}

// ---- build -----------------------------------------------------------

function ensureReadingBin() {
  execFileSync('cargo', ['build', '--release', '-q', '-p', 'web_note', '--bin', 'reading'], {
    cwd: path.join(repo, 'native'),
    stdio: 'inherit',
    env: { ...process.env, CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS || '4' },
  });
}

function runReading(command, input) {
  const out = execFileSync(READING_BIN, [command], { input: JSON.stringify(input), maxBuffer: 256 << 20 });
  return JSON.parse(out.toString('utf8'));
}

/** Every `[[<note>#heading]]` in the vault pointing into `file`, by fragment. */
function inboundFragments(vault, file) {
  const relative = path.relative(vault, file).replace(/\.md$/, '');
  const name = path.basename(relative);
  const fragments = new Map();
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (entry.name.startsWith('.')) continue;
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith('.md')) {
        const text = fs.readFileSync(full, 'utf8');
        if (!text.includes(name)) continue;
        for (const m of text.matchAll(/\[\[([^\]|#]+)#([^\]|]+)(?:\|[^\]]*)?\]\]/g)) {
          const target = m[1].trim();
          if (target === relative || target === name || relative.endsWith(`/${target}`)) {
            const from = path.relative(vault, full);
            // A link in a double-quoted YAML value has its quotes escaped
            // (`#Failure handling (\"what if X fails?\")`): read as YAML reads it.
            // In a table cell an alias's `|` is escaped (`[[n#h\|alias]]`).
            const fragment = m[2].replace(/\\"/g, '"').replace(/\\$/, '');
            const list = fragments.get(fragment) || [];
            if (!list.includes(from)) list.push(from);
            fragments.set(fragment, list);
          }
        }
      }
    }
  };
  walk(vault);
  return [...fragments.entries()].map(([fragment, from]) => ({ fragment, from })).sort((a, b) => (a.fragment < b.fragment ? -1 : 1));
}

/**
 * Rewrites links into `file` that match none of its headings to the heading
 * they mean (`[[S11 …#What We Measure  Three Baseline Signals]]` to `…#What
 * We Measure: Three Baseline Signals]]`), in the notes holding them.
 */
function applyLinkFixes(vault, file, fixes) {
  const relative = path.relative(vault, file).replace(/\.md$/, '');
  const name = path.basename(relative);
  const escape = (t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  for (const fix of fixes) {
    for (const from of fix.from) {
      const target = path.join(vault, from);
      const text = fs.readFileSync(target, 'utf8');
      // The fragment as written: a quote may be escaped (`\"`, in YAML),
      // and then the heading's quotes are escaped the same way.
      const written = escape(fix.fragment).replace(/"/g, '\\\\?"');
      const pattern = new RegExp(`(\\[\\[(?:[^\\]|#]*/)?${escape(name)}#)(${written})(?=[\\]|])`, 'g');
      const out = text.replace(pattern, (_, head, raw) => head + (raw.includes('\\"') ? fix.heading.replace(/\\/g, '\\\\').replace(/"/g, '\\"') : fix.heading));
      if (out !== text) {
        fs.writeFileSync(target, out);
        console.log(`${from}: #${fix.fragment} → #${fix.heading}`);
      }
    }
  }
}

async function build(files, keepGoing, fixLinks) {
  ensureReadingBin();
  const browser = await launch();
  let failed = 0;
  try {
    for (const file of files) {
      const vault = vaultOf(file);
      const pages = pagesOf(file);
      const note = readNote(file);
      const attachments = path.join(path.dirname(path.resolve(file)), 'attachments');
      const aliases = [].concat(note.properties.aliases || []).filter((a) => typeof a === 'string' && a.trim());
      const input = { name: path.basename(file, '.md'), prefix: aliases[0] || '', note: note.text, attachments: path.relative(vault, attachments), pages: [], inbound: inboundFragments(vault, path.resolve(file)) };
      const images = new Map();
      for (const page of pages) {
        const read = await readSnapshot(browser, file, page);
        // Images the snapshot holds, by address, to be stored by hash.
        const local = {};
        for (const [url, resource] of read.resources) {
          if (/^image\//.test(resource.type) || /\.(png|jpe?g|gif|webp|avif|svg)(\?|$)/i.test(url)) {
            local[url] = { sha256: resource.sha256, type: resource.type };
            images.set(resource.sha256, { dir: store(file), type: resource.type, url });
          }
        }
        input.pages.push({ ...page, extracted: read.extracted, pictures: read.pictures, prepare_problems: read.problems, lost_prose: read.lostProse, prose_count: read.proseCount, images: local });
      }
      let result = runReading('build', input);
      if (fixLinks && result.link_fixes.length) {
        applyLinkFixes(vault, path.resolve(file), result.link_fixes);
        input.inbound = inboundFragments(vault, path.resolve(file));
        result = runReading('build', input);
      }
      const name = path.relative(process.cwd(), file);
      const errors = result.problems.filter((p) => p.severity === 'error');
      for (const p of result.problems) console.log(`${name}: ${p.severity} [${p.rule}]${p.page ? ` page ${p.page}` : ''}${p.line ? ` line ${p.line}` : ''}: ${p.message}`);
      if (errors.length && !keepGoing) {
        failed++;
        console.log(`${name}: not written (${errors.length} problems).`);
        continue;
      }
      for (const image of result.images) {
        const target = path.join(vault, image.path);
        if (!fs.existsSync(target)) {
          const source = images.get(image.sha256);
          fs.mkdirSync(path.dirname(target), { recursive: true });
          fs.writeFileSync(target, getBlob(source.dir, image.sha256));
        }
      }
      if (result.text !== note.text) fs.writeFileSync(file, result.text);
      // This note's pictures it no longer shows (`<prefix> <hash>.<ext>`).
      const prefix = input.prefix || input.name;
      const used = new Set(result.images.map((image) => path.basename(image.path)));
      if (fs.existsSync(attachments)) {
        for (const entry of fs.readdirSync(attachments)) {
          if (entry.startsWith(`${prefix} `) && /^[0-9a-f]{12}\.\w+$/.test(entry.slice(prefix.length + 1)) && !used.has(entry)) fs.unlinkSync(path.join(attachments, entry));
        }
      }
      console.log(`${name}: ${result.text === note.text ? 'unchanged' : 'written'} (${result.words} words, ${result.images.length} images${errors.length ? `, ${errors.length} problems` : ''}).`);
      if (errors.length) failed++;
    }
  } finally {
    await browser.close();
  }
  return failed;
}

async function extract(file, n) {
  const pages = pagesOf(file);
  const page = pages[(n || 1) - 1];
  if (!page) throw new Error(`${file} has no page ${n}`);
  const browser = await launch();
  try {
    const read = await readSnapshot(browser, file, page);
    console.log(JSON.stringify({ extracted: read.extracted, pictures: read.pictures, problems: read.problems, lostProse: read.lostProse, proseCount: read.proseCount }, null, 1));
  } finally {
    await browser.close();
  }
}

async function check(files, fixLinks) {
  ensureReadingBin();
  let failed = 0;
  for (const file of files) {
    const vault = vaultOf(file);
    const input = { name: path.basename(file, '.md'), note: fs.readFileSync(file, 'utf8'), inbound: inboundFragments(vault, path.resolve(file)) };
    let result = runReading('check', input);
    if (fixLinks && result.link_fixes.length) {
      applyLinkFixes(vault, path.resolve(file), result.link_fixes);
      input.inbound = inboundFragments(vault, path.resolve(file));
      result = runReading('check', input);
    }
    const name = path.relative(process.cwd(), file);
    for (const p of result.problems) console.log(`${name}: ${p.severity} [${p.rule}]${p.line ? ` line ${p.line}` : ''}: ${p.message}`);
    if (result.problems.some((p) => p.severity === 'error')) failed++;
    else console.log(`${name}: ok`);
  }
  return failed;
}

// ---- main ------------------------------------------------------------

const [command, ...rest] = process.argv.slice(2);
const pageFlag = rest.indexOf('--page');
const only = pageFlag >= 0 ? Number(rest[pageFlag + 1]) : 0;
const keepGoing = rest.includes('--keep-going');
const files = rest.filter((arg, i) => !arg.startsWith('--') && !(pageFlag >= 0 && i === pageFlag + 1));
if (!['capture', 'build', 'check', 'extract'].includes(command) || !files.length) {
  console.error('usage: readings.mjs capture|build|check|extract <note.md>... [--page N] [--keep-going] [--fix-links]   (docs/learn-readings.md)');
  process.exit(2);
}
let failed = 0;
if (command === 'capture') await capture(files, only);
else if (command === 'build') failed = await build(files, keepGoing, rest.includes('--fix-links'));
else if (command === 'extract') await extract(files[0], only);
else failed = await check(files, rest.includes('--fix-links'));
process.exit(failed ? 1 : 0);
