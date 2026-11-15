/* Notolibra explainer runtime: the browser host (format version 4).
 *
 * An explainer is a strict subset of HTML plus figure programs
 * (docs/learn-explainer-format.md). This host draws a page in any browser,
 * in the house style, and lists anything the format doesn't have at the top
 * of the page. Figures run in the figure engine (core.js, ExplainerCore),
 * which gives back frames (docs/learn-explainer-native.md, The frame
 * contract); this host draws them as SVG and HTML and feeds the engine the
 * page's events, its clock and its text measurements.
 */
(function () {
  'use strict';

  const KATEX = 'https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/';

  // ---------- the palette: figure colours and the colour classes ----------
  const HUES = { blue: '#60a5fa', green: '#4ade80', red: '#f87171', cyan: '#22d3ee', pink: '#f472b6', violet: '#c4b5fd', orange: '#fb923c', yellow: '#facc15' };
  const NEUTRALS = { ink: '#e5e7eb', muted: '#94a3b8', faint: '#475569', edge: '#334155', line: '#263041', bg: '#0b1120', card: '#131a2a', raised: '#1a2234' };
  const COLOURS = new Set([...Object.keys(HUES), ...Object.keys(NEUTRALS), ...Object.keys(HUES).map(h => h + '-soft')]);
  const soft = hex => `rgba(${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)},.16)`;
  const VARS = [
    ...Object.entries(HUES).map(([k, v]) => `--${k}: ${v}; --${k}-soft: ${soft(v)};`),
    ...Object.entries(NEUTRALS).map(([k, v]) => `--${k}: ${v};`),
  ].join(' ');

  // ---------- the house style ----------
  const CSS = `
:root { color-scheme: dark; ${VARS}
  --serif: "Iowan Old Style", "Palatino Linotype", Palatino, Georgia, serif;
  --sans: system-ui, -apple-system, "Segoe UI", sans-serif;
  --mono: ui-monospace, SFMono-Regular, Menlo, monospace; }
* { box-sizing: border-box; }
body { margin: 0; font: 18px/1.7 var(--serif); color: var(--ink); background: var(--bg); }
main { max-width: 900px; margin: 0 auto; padding: 36px 26px 80px; }
main > p, section > p, section > ul, section > ol, section > h3, section > aside, section > details, section > .katex-display, main > .katex-display, section > .pre, section > stop-watch { max-width: 720px; }
header { border-bottom: 1px solid var(--line); padding-bottom: 18px; margin-bottom: 26px; }
header .kicker { font: 700 12px/1 var(--sans); letter-spacing: .1em; text-transform: uppercase; color: var(--muted); margin: 0; }
h1 { font: 700 32px/1.25 var(--sans); margin: 10px 0 8px; }
header .byline { font: 15px/1.55 var(--sans); color: var(--muted); margin: 0; }
h2 { font: 700 23px/1.3 var(--sans); margin: 52px 0 6px; padding-top: 10px; border-top: 1px solid var(--line); }
h2 .num { color: var(--muted); margin-right: 10px; }
h3 { font: 700 18px/1.35 var(--sans); margin: 28px 0 4px; }
h4 { font: 700 15px var(--sans); margin: 0 0 4px; }
p { margin: 12px 0; }
p.note { font: 14px/1.55 var(--sans); color: var(--muted); }
p.legend, .legend { font: 14px/1.5 var(--sans); color: var(--muted); display: flex; gap: 6px 16px; flex-wrap: wrap; margin: 4px 0 10px; }
.legend .key { display: inline-flex; align-items: center; gap: 6px; }
.legend .swatch { width: 14px; height: 4px; border-radius: 2px; display: inline-block; }
a { color: var(--blue); }
ul, ol { padding-left: 26px; } li { margin: 6px 0; padding-left: 2px; }
code { font-family: var(--mono); font-size: .8em; background: var(--raised); padding: 1px 5px; border-radius: 5px; }
.pre { position: relative; margin: 14px 0; }
figure .pre, details .pre { margin: 10px 0; }
figure > .pre:first-child { margin-top: 0; }
pre { margin: 0; font: 14px/1.6 var(--mono); background: var(--bg); border: 1px solid var(--line); border-radius: 10px; padding: 12px 14px; overflow-x: auto; }
pre code { background: none; padding: 0; font-size: inherit; }
pre.output { white-space: pre-wrap; }
.copy { position: absolute; top: 6px; right: 6px; font: 600 12px var(--sans); padding: 3px 9px; border-radius: 7px; opacity: 0; transition: opacity .15s; }
.pre:hover .copy, .copy:focus { opacity: 1; }
.code-panel { padding: 8px 10px; }
.code-panel .ln { display: block; padding: 0 6px; border-radius: 4px; white-space: pre; min-height: 1.6em; }
.code-panel .ln.current { background: var(--raised); outline: 1px solid var(--ink); }
.code-panel .ln.deleted { color: var(--red); text-decoration: line-through; }
.code-panel .ln.changed { color: var(--red); }
.code-panel .ln.added { color: var(--green); }
.code-panel .ln.pending { opacity: .4; }
.code-panel .comment, pre .comment { color: var(--muted); }
.blue { color: var(--blue); } .green { color: var(--green); } .red { color: var(--red); } .cyan { color: var(--cyan); } .pink { color: var(--pink); } .violet { color: var(--violet); } .orange { color: var(--orange); } .yellow { color: var(--yellow); } .muted { color: var(--muted); }
hr { border: 0; border-top: 1px solid var(--line); margin: 28px 0; }
img { max-width: 100%; border-radius: 10px; }

.columns { display: grid; gap: 18px; margin: 20px 0; align-items: start; }
.grid { display: grid; gap: 18px; margin: 20px 0; align-items: start; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); }
@media (max-width: 760px) { .columns { grid-template-columns: 1fr !important; } }
.card { background: var(--card); border: 1px solid var(--line); border-radius: 12px; padding: 14px 18px; font: 15px/1.55 var(--sans); }
section > .card { max-width: 720px; margin: 14px 0; }
.card h4 { font-size: 12px; letter-spacing: .08em; text-transform: uppercase; color: var(--muted); margin-bottom: 6px; }
.card ol, .card ul { margin: 0; padding-left: 20px; } .card li { margin: 4px 0; }
.card p { margin: 6px 0; }

aside { border-left: 3px solid var(--blue); background: var(--card); padding: 10px 18px; margin: 18px 0; border-radius: 0 10px 10px 0; }
aside.remark { border-color: var(--faint); }
aside h4 { color: var(--blue); } aside.remark h4 { color: var(--muted); }
aside p { margin: 6px 0; } aside ol, aside ul { margin: 6px 0; padding-left: 20px; } aside li { margin: 4px 0; }
aside.checkpoint { border: 1px dashed var(--violet); border-radius: 10px; padding: 8px 14px; font: 600 15px/1.5 var(--sans); color: var(--violet); }
aside.checkpoint code { color: var(--ink); }

figure { margin: 26px 0; background: var(--card); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px 14px; font: 15px/1.55 var(--sans); }
figure.small { max-width: 720px; padding: 14px 18px 10px; }
figcaption { margin-top: 12px; padding-top: 10px; border-top: 1px solid var(--line); color: var(--muted); font-size: 14px; }
figcaption b { color: var(--ink); }
figure > svg { display: block; width: 100%; height: auto; margin: 0 auto; touch-action: none; }
figure svg text { font-family: var(--mono); }
figure svg .math { font-family: var(--serif); white-space: nowrap; line-height: 1; }
figure svg .label, .label-ruler { font-family: var(--sans); line-height: 1.4; overflow-wrap: break-word; }
figure svg .label code, .label-ruler code { font-size: .85em; }
.controls { display: flex; gap: 10px; flex-wrap: wrap; align-items: center; margin: 10px 0 0; }
figure > .controls:first-child { margin: 0 0 10px; }
.controls label, .controls .label { font-size: 14px; color: var(--muted); display: flex; align-items: center; gap: 8px; }
.controls .count { font: 13px var(--mono); color: var(--muted); }
input[type=range] { accent-color: var(--blue); width: 220px; }
input[type=checkbox] { accent-color: var(--blue); }
button { font: 600 14px var(--sans); color: var(--ink); background: var(--raised); border: 1px solid var(--edge); border-radius: 9px; padding: 7px 13px; cursor: pointer; transition: border-color .15s, background .15s; }
button:hover { border-color: var(--ink); }
button.on { background: var(--blue-soft); border-color: var(--blue); color: var(--blue); }
button:disabled { opacity: .4; cursor: default; } button:disabled:hover { border-color: var(--edge); }
.readout, .panel { background: var(--raised); border-radius: 10px; padding: 10px 14px; margin-top: 8px; min-height: 48px; overflow-x: auto; }
.panel { background: none; padding: 0; min-height: 0; }
.readout.fade { animation: fadeUp .3s ease; }
@keyframes fadeUp { from { opacity: 0; transform: translateY(6px); } to { opacity: 1; transform: none; } }
.figure-error { color: var(--red); font: 14px var(--mono); white-space: pre-wrap; }

.table { overflow-x: auto; }
table { border-collapse: collapse; width: 100%; font: 14px/1.5 var(--sans); }
th, td { padding: 7px 9px; border-bottom: 1px dashed var(--line); text-align: left; vertical-align: top; }
th { color: var(--muted); font-weight: 600; }
tr.current td { background: var(--raised); }
table.numbers th, table.numbers td { text-align: right; white-space: nowrap; }
table.numbers th:first-child, table.numbers td:first-child { text-align: left; }
section > .table { max-width: 720px; margin: 18px 0; }
.readout .table, .panel .table { margin-top: 8px; }

details { background: var(--card); border: 1px solid var(--line); border-radius: 12px; padding: 10px 18px; margin: 10px 0 18px; font: 15px/1.55 var(--sans); }
details[open] { padding-bottom: 14px; }
summary { cursor: pointer; font: 600 15px var(--sans); color: var(--blue); }
details figure { margin: 12px 0; padding: 12px 14px 8px; background: var(--bg); }

ul.checklist { list-style: none; padding: 0; margin: 8px 0; }
ul.checklist li { display: grid; grid-template-columns: 28px 1fr; gap: 4px 8px; padding: 9px 12px; border-radius: 10px; margin: 6px 0; background: var(--card); border: 1px solid var(--line); font: 15px/1.55 var(--sans); }
ul.checklist li.done { border-color: var(--green); }
ul.checklist li.done .what { color: var(--muted); }
ul.checklist input { width: 18px; height: 18px; margin-top: 4px; accent-color: var(--green); }
ul.checklist .minutes { color: var(--muted); font-size: 14px; margin-left: 6px; white-space: nowrap; }

stop-watch { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; background: var(--card); border: 1px solid var(--line); border-radius: 12px; padding: 12px 16px; margin: 14px 0 4px; font: 15px var(--sans); }
stop-watch .clock { font: 600 26px var(--mono); min-width: 5.2em; }
stop-watch .laps { color: var(--muted); font-size: 14px; }

a.wiki { color: var(--violet); text-decoration: none; border-bottom: 1px solid var(--violet-soft); }
a.wiki:hover { border-bottom-color: var(--violet); }
.controls input[type=text] { font: 14px var(--sans); color: var(--ink); background: var(--bg); border: 1px solid var(--edge); border-radius: 8px; padding: 6px 10px; width: 200px; }
term-link a { color: inherit; text-decoration: underline dotted var(--muted); text-underline-offset: 3px; }
quiz-link { display: block; max-width: 720px; margin: 22px 0; }
quiz-link a { display: flex; align-items: center; gap: 14px; text-decoration: none; color: var(--ink); background: var(--card); border: 1px solid var(--edge); border-radius: 12px; padding: 14px 18px; font: 600 16px var(--sans); }
quiz-link a:hover { border-color: var(--blue); }
quiz-link .go { margin-left: auto; color: var(--blue); }
quiz-link .where { display: block; font: 400 13px var(--sans); color: var(--muted); }

.katex { font-size: 1.05em; }
.katex-display { margin: .8em 0; overflow-x: auto; overflow-y: hidden; padding: 2px 0; }
.problems { background: var(--red-soft); border: 1px solid var(--red); border-radius: 12px; padding: 12px 18px; margin: 0 0 26px; font: 14px/1.5 var(--sans); }
.problems h4 { color: var(--red); margin: 0 0 6px; }
.problems li { margin: 2px 0; }
.tutor-bar { position: absolute; z-index: 20; background: var(--raised); border: 1px solid var(--edge); border-radius: 10px; padding: 2px; box-shadow: 0 6px 18px rgba(0, 0, 0, .45); }
.tutor-bar button { font: 600 13px var(--sans); color: var(--ink); background: none; border: 0; border-radius: 8px; padding: 5px 10px; cursor: pointer; }
.tutor-bar button:hover { background: var(--line); }
`;
  const style = document.createElement('style');
  style.textContent = CSS;
  document.head.appendChild(style);

  // ---------- problems: anything the format doesn't have ----------
  const problems = [];
  const problem = (where, what) => { if (problems.length < 200) problems.push(`${where}: ${what}`); };

  // ---------- the app: links into the vault and Learn ----------
  // In Notolibra's browser (which sets __notolibraApp), a wiki link opens its
  // note and a quiz link the skill's quiz, as the app's own links do;
  // elsewhere a wiki link opens Obsidian.
  const APP_MESSAGE = '\u0001notolibra-explainer ';
  const inApp = () => !!window.__notolibraApp;
  function askApp(request) { console.log(APP_MESSAGE + JSON.stringify(Object.assign({ page: decodeURIComponent(location.pathname) }, request))); }
  document.addEventListener('click', ev => {
    const a = ev.target.closest && ev.target.closest('a.wiki, quiz-link a');
    if (!a || !inApp()) return;
    ev.preventDefault();
    if (a.classList.contains('wiki')) askApp({ link: a.dataset.target });
    else askApp({ quiz: a.dataset.skill });
  });

  // Add to Tutor: in the app, a selection shows a small toolbar by its end;
  // its button sends the passage and where it is (the numbered section, the
  // figure, the kind of block) to the lesson's tutor, as the app's own view does.
  let tutorBar = null;
  function hideTutorBar() { if (tutorBar) { tutorBar.remove(); tutorBar = null; } }
  // The selection's text, formulas as their TeX (as the app copies them).
  function selectedText(range) {
    const box = document.createElement('div');
    box.appendChild(range.cloneContents());
    for (const k of box.querySelectorAll('.katex')) {
      const tex = k.querySelector('annotation[encoding="application/x-tex"]');
      const display = k.parentElement && k.parentElement.classList.contains('katex-display');
      k.replaceWith(document.createTextNode(tex ? (display ? `$$${tex.textContent}$$` : `$${tex.textContent}$`) : k.textContent));
    }
    for (const b of box.querySelectorAll('p, li, h2, h3, h4, figcaption, tr, pre, div.katex-display')) b.append('\n');
    for (const c of box.querySelectorAll('td, th')) c.append('\t');
    return box.textContent.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
  }
  function selectionPlace(range) {
    const node = range.startContainer.nodeType === 1 ? range.startContainer : range.startContainer.parentElement;
    const place = { kind: 'paragraph' };
    if (!node || !node.closest) return place;
    const section = node.closest('main > section');
    const h2 = section && section.querySelector(':scope > h2');
    const num = h2 && h2.querySelector('.num');
    if (num) place.section = { number: Number(num.textContent), title: h2.textContent.slice(num.textContent.length).trim() };
    const fig = node.closest('figure');
    if (fig) {
      const b = fig.querySelector(':scope > figcaption > b.fig');
      place.figure = b ? b.textContent.replace(/\.\s*$/, '').trim() : `figure ${[...document.querySelectorAll('figure')].indexOf(fig) + 1}`;
    }
    const block = node.closest('figcaption, td, th, li, pre, h2, h3, h4');
    place.kind = block ? ({ FIGCAPTION: 'caption', TD: 'cell', TH: 'cell', LI: 'item', PRE: 'code', H2: 'heading', H3: 'heading', H4: 'heading' })[block.tagName] : 'paragraph';
    return place;
  }
  function showTutorBar() {
    hideTutorBar();
    const sel = window.getSelection();
    const main = document.querySelector('main');
    if (!inApp() || !main || !sel || sel.isCollapsed || !sel.rangeCount) return;
    const range = sel.getRangeAt(0);
    if (!main.contains(range.commonAncestorContainer)) return;
    const text = selectedText(range);
    if (!text) return;
    const rects = range.getClientRects();
    const last = rects[rects.length - 1] || range.getBoundingClientRect();
    const bar = document.createElement('div');
    bar.className = 'tutor-bar';
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = 'Add to Tutor';
    // Pressing it keeps the selection.
    button.addEventListener('mousedown', ev => ev.preventDefault());
    button.addEventListener('click', ev => {
      ev.preventDefault();
      askApp({ tutor: Object.assign({ text, title: document.title }, selectionPlace(range)) });
      hideTutorBar();
    });
    bar.appendChild(button);
    bar.style.left = Math.max(8, Math.min(document.documentElement.clientWidth - 140, last.right - 60)) + window.scrollX + 'px';
    bar.style.top = last.bottom + window.scrollY + 6 + 'px';
    document.body.appendChild(bar);
    tutorBar = bar;
  }
  document.addEventListener('mouseup', ev => { if (!(tutorBar && tutorBar.contains(ev.target))) setTimeout(showTutorBar, 0); });
  document.addEventListener('keyup', ev => { if (ev.shiftKey || ev.key === 'Shift') setTimeout(showTutorBar, 0); });
  document.addEventListener('selectionchange', () => { const sel = window.getSelection(); if (tutorBar && (!sel || sel.isCollapsed)) hideTutorBar(); });

  // `[[Target]]`, `[[Target|shown]]`, `[[Target#Heading]]`: as in the vault's notes.
  const WIKI = /(!?)\[\[([^\[\]|]+?)(?:\|([^\[\]]+?))?\]\]/g;
  function wikiLinks(root) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode: n => n.parentElement && n.parentElement.closest('pre, code, script, svg, a, button, .katex, .problems') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
    });
    const hits = [];
    while (walker.nextNode()) if (walker.currentNode.nodeValue.includes('[[')) hits.push(walker.currentNode);
    for (const node of hits) {
      const text = node.nodeValue, frag = document.createDocumentFragment();
      let last = 0;
      for (const m of text.matchAll(WIKI)) {
        frag.appendChild(document.createTextNode(text.slice(last, m.index)));
        last = m.index + m[0].length;
        const [, bang, target, shown] = m;
        if (bang) { problem(`![[${target}]]`, 'embeds aren\'t in the format (link with [[…]], or show a picture with <img>)'); }
        const a = document.createElement('a');
        a.className = 'wiki';
        a.dataset.target = target.trim();
        a.href = 'obsidian://open?file=' + encodeURIComponent(target.split('#')[0].trim());
        a.textContent = (shown || target.replace('#^', ' > ').replace('#', ' > ')).trim();
        frag.appendChild(a);
      }
      frag.appendChild(document.createTextNode(text.slice(last)));
      node.replaceWith(frag);
    }
  }

  // ---------- saved state (checklists, stopwatches), per page ----------
  const PAGE = decodeURIComponent(location.pathname);
  const store = {
    get(key, fallback) { try { const v = localStorage.getItem('explainer:' + PAGE + ':' + key); return v == null ? fallback : JSON.parse(v); } catch (e) { return fallback; } },
    set(key, value) { try { localStorage.setItem('explainer:' + PAGE + ':' + key, JSON.stringify(value)); } catch (e) { /* private browsing */ } },
  };

  // ---------- diagrams (Mermaid, loaded from its CDN in the browser) ----------
  const MERMAID = 'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs';
  function loadMermaid(diagrams) {
    for (const pre of diagrams) pre.style.cssText = 'background:none;border:0;text-align:center;font-family:var(--sans)';
    import(MERMAID).then(({ default: mermaid }) => {
      const v = n => getComputedStyle(document.documentElement).getPropertyValue('--' + n).trim();
      mermaid.initialize({ startOnLoad: false, securityLevel: 'strict', theme: 'base', themeVariables: {
        darkMode: true, background: v('bg'), primaryColor: v('raised'), primaryTextColor: v('ink'), primaryBorderColor: v('edge'),
        lineColor: v('muted'), textColor: v('ink'), fontFamily: v('sans') } });
      return mermaid.run({ nodes: diagrams });
    }).catch(e => problem('<pre class="mermaid">', 'could not be drawn: ' + (e && e.message || e)));
  }

  // ---------- math (KaTeX, loaded from its CDN in the browser) ----------
  let mathReady = false;
  const MATH = { delimiters: [{ left: '$$', right: '$$', display: true }, { left: '$', right: '$', display: false }], throwOnError: false, ignoredTags: ['script', 'pre', 'code', 'svg', 'button'] };
  function renderMath(node) { if (mathReady) { window.renderMathInElement(node, MATH); paletteMath(node); } }
  // `\textcolor{blue}{…}` is the palette's blue, not CSS's.
  function paletteMath(node) {
    for (const el of node.querySelectorAll('.katex [style*="color"]')) {
      const c = el.style.color;
      if (COLOURS.has(c)) el.style.color = `var(--${c})`;
    }
  }
  const redraws = new Set(), lateMath = [];
  function loadMath() {
    const css = document.createElement('link');
    css.rel = 'stylesheet'; css.href = KATEX + 'katex.min.css';
    document.head.appendChild(css);
    const core = document.createElement('script');
    core.src = KATEX + 'katex.min.js';
    core.onload = () => {
      const auto = document.createElement('script');
      auto.src = KATEX + 'contrib/auto-render.min.js';
      auto.onload = () => {
        mathReady = true;
        const main = document.querySelector('main');
        if (main) renderMath(main);
        lateMath.splice(0).forEach(t => t());
        redraws.forEach(r => r('redraw'));
      };
      document.head.appendChild(auto);
    };
    document.head.appendChild(core);
  }
  // `\$` is a literal dollar: give it its own text node, which math can't pair.
  function literalDollars(root) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const hits = [];
    while (walker.nextNode()) if (walker.currentNode.nodeValue.includes('\\$')) hits.push(walker.currentNode);
    for (const node of hits) {
      const parts = node.nodeValue.split('\\$');
      const frag = document.createDocumentFragment();
      parts.forEach((part, i) => {
        if (i) { const s = document.createElement('span'); s.textContent = '$'; frag.appendChild(s); }
        frag.appendChild(document.createTextNode(part));
      });
      node.replaceWith(frag);
    }
  }

  // ---------- the vocabulary ----------
  const COLOUR_CLASSES = ['blue', 'green', 'red', 'cyan', 'pink', 'violet', 'orange', 'yellow', 'muted'];
  const TAGS = {
    header: [], section: [], h1: [], h2: [], h3: [], h4: [],
    p: ['kicker', 'byline', 'note', 'legend'], ul: ['checklist'], ol: [], li: [],
    aside: ['definition', 'remark', 'checkpoint'], div: ['columns', 'card', 'grid'],
    figure: ['small', 'wide'], figcaption: [], script: [],
    pre: ['output', 'mermaid'], table: ['numbers'], thead: [], tbody: [], tr: ['current'], th: COLOUR_CLASSES, td: COLOUR_CLASSES,
    details: [], summary: [], img: [], hr: [],
    'quiz-link': [], 'stop-watch': [], 'term-link': [],
    a: [], b: COLOUR_CLASSES, strong: COLOUR_CLASSES, i: COLOUR_CLASSES, em: COLOUR_CLASSES,
    code: COLOUR_CLASSES, span: COLOUR_CLASSES, sub: [], sup: [], br: [], kbd: [], s: [], u: [],
  };
  const ATTRIBUTES = {
    a: ['href', 'download', 'data-copy'], img: ['src', 'alt', 'width'], th: ['colspan', 'rowspan'], td: ['colspan', 'rowspan'],
    div: ['data-widths', 'data-columns', 'data-gap'], li: ['data-minutes'], details: ['open'],
    'quiz-link': ['skill'], 'stop-watch': ['laps'], 'term-link': ['term'],
  };
  const IDS = new Set(['section', 'figure', 'h3', 'aside', 'details', 'pre', 'ul', 'div', 'table', 'stop-watch']);
  const SCRIPT_BANS = [
    [/\bdocument\./, 'document (figures draw through f)'], [/\bwindow\./, 'window'],
    [/\binnerHTML\b|\bquerySelector|\bgetElementById\b|\bcreateElement/, 'the DOM (figures draw through f)'],
    [/\bsetTimeout\b|\bsetInterval\b|\brequestAnimationFrame\b/, 'browser timers (use f.after, f.every or f.play)'],
    [/\blocalStorage\b|\bsessionStorage\b/, 'browser storage'],
    [/\bfetch\s*\(|\bXMLHttpRequest\b|\bimport\s*\(/, 'the network'], [/\beval\s*\(|\bFunction\s*\(/, 'eval'],
  ];
  const name = el => el.tagName.toLowerCase();

  // Runs on the file as written, before the page is built.
  function validate(root) {
    for (const el of root.querySelectorAll('*')) {
      const tag = name(el);
      const allowed = TAGS[tag];
      if (!allowed) { problem(`<${tag}>`, 'isn\'t in the format'); continue; }
      for (const c of el.classList) if (!allowed.includes(c) && !(tag === 'code' && c.startsWith('language-'))) problem(`<${tag} class="${c}">`, 'isn\'t a class the format has');
      for (const a of el.getAttributeNames()) {
        if (a === 'class') continue;
        if (a === 'id' && IDS.has(tag)) continue;
        if ((ATTRIBUTES[tag] || []).includes(a)) continue;
        problem(`<${tag} ${a}>`, a === 'style' ? 'styles are the format\'s own (use its classes)' : 'isn\'t an attribute the format has');
      }
      if (tag === 'aside' && !el.classList.length) problem('<aside>', 'needs class="definition", "remark" or "checkpoint"');
      if (tag === 'ul' && el.classList.contains('checklist') && !el.id) problem('<ul class="checklist">', 'needs an id (its ticks are saved under it)');
      if (tag === 'a' && (el.hasAttribute('download') || el.hasAttribute('data-copy')) && !/^#/.test(el.getAttribute('href') || '')) problem(`<a ${el.hasAttribute('download') ? 'download' : 'data-copy'}>`, 'must point at the id of a <pre> on the page');
      if (tag === 'script' && el.textContent.trim()) {
        const where = el.parentElement && name(el.parentElement) === 'figure' ? 'a figure\'s script' : 'the page\'s script';
        for (const [re, what] of SCRIPT_BANS) if (re.test(el.textContent)) problem(where, `uses ${what}`);
      }
    }
  }

  // ---------- figures: the engine (core.js) makes frames; they're drawn here as SVG and HTML ----------
  const FONTS = { mono: 'var(--mono)', sans: 'var(--sans)', serif: 'var(--serif)' };
  // A frame's style keys, back to SVG's names (fill, stroke and font are set as CSS).
  const SVG_NAMES = { width: 'stroke-width', dash: 'stroke-dasharray', dashoffset: 'stroke-dashoffset', linecap: 'stroke-linecap', linejoin: 'stroke-linejoin', opacity: 'opacity', fillOpacity: 'fill-opacity', strokeOpacity: 'stroke-opacity', rx: 'rx', size: 'font-size', weight: 'font-weight', style: 'font-style', anchor: 'text-anchor', spacing: 'letter-spacing', cursor: 'cursor' };
  const SVG = 'http://www.w3.org/2000/svg';
  const svgEl = (tag, attrs, parent) => {
    const e = document.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attrs || {})) if (v != null) e.setAttribute(k, v);
    if (parent) parent.appendChild(e);
    return e;
  };
  // A palette name as its CSS variable; a computed colour (#rrggbb[aa]) as written, as is
  // anything else (reported by the engine).
  const colourCss = v => typeof v === 'string' && COLOURS.has(v) ? `var(--${v})` : v;
  // The app's dark depth shadow (`shadow: true`): never coloured.
  const SHADOW = 'drop-shadow(0 3px 5px rgba(0, 0, 0, .5))';
  // A paint (a gradient or hatch) as an element in the drawing's <defs>; gives its url().
  function paintCss(p, ctx) {
    if (!ctx) return 'none';
    const id = `${ctx.id}-p${ctx.n++}`;
    if (p.k === 'hatch') {
      // Parallel lines `gap` apart, `angle` degrees anticlockwise from the horizontal.
      const pat = svgEl('pattern', { id, patternUnits: 'userSpaceOnUse', width: p.gap, height: p.gap, patternTransform: `rotate(${-p.angle})` }, ctx.defs);
      svgEl('line', { x1: 0, y1: p.gap / 2, x2: p.gap, y2: p.gap / 2, stroke: p.stroke, 'stroke-width': p.width }, pat);
    } else {
      const units = p.units === 'user' ? 'userSpaceOnUse' : 'objectBoundingBox';
      const g = p.k === 'radial'
        ? svgEl('radialGradient', { id, gradientUnits: units, cx: p.cx, cy: p.cy, r: p.r }, ctx.defs)
        : svgEl('linearGradient', { id, gradientUnits: units, x1: p.x1, y1: p.y1, x2: p.x2, y2: p.y2 }, ctx.defs);
      for (const [offset, colour] of p.stops) svgEl('stop', { offset, 'stop-color': colour }, g);
    }
    return `url(#${id})`;
  }
  function applyStyle(e, s, ctx) {
    for (const [k, v] of Object.entries(s || {})) {
      if (k === 'fill' || k === 'stroke') e.style.setProperty(k, v && typeof v === 'object' ? paintCss(v, ctx) : colourCss(v));
      else if (k === 'font') e.style.fontFamily = FONTS[v] || v;
      else if (k === 'shadow') { if (v) e.style.filter = SHADOW; }
      else if (SVG_NAMES[k]) e.setAttribute(SVG_NAMES[k], v);
    }
  }
  function setSpans(t, spans) {
    for (const sp of spans) {
      if (sp.fill == null && sp.weight == null && sp.style == null && sp.size == null) { t.appendChild(document.createTextNode(sp.t)); continue; }
      const span = svgEl('tspan', {}, t);
      span.textContent = sp.t;
      if (sp.fill != null) span.style.fill = colourCss(sp.fill);
      if (sp.weight != null) span.setAttribute('font-weight', sp.weight);
      if (sp.style != null) span.setAttribute('font-style', sp.style);
      if (sp.size != null) span.setAttribute('font-size', sp.size);
    }
  }

  // Off-screen, always rendered (even inside a closed <details>): for measuring.
  let ruler = null;
  function rulerSvg() {
    if (!ruler || !ruler.isConnected) {
      ruler = svgEl('svg', { width: 10, height: 10, class: 'ruler' }, document.body);
      ruler.style.cssText = 'position:absolute;left:-9999px;top:0;visibility:hidden;font-family:var(--mono)';
    }
    return ruler;
  }
  function measureText(spans, s) {
    const t = svgEl('text', { x: 0, y: 0 }, rulerSvg());
    applyStyle(t, s, null);
    setSpans(t, spans);
    const box = t.getBBox();
    t.remove();
    return { width: box.width, height: box.height };
  }

  // A label's HTML (f.label) laid out off screen, `width` wide or as wide as it needs: its size.
  const labelSizes = new Map();
  function measureHtml(html, width, size) {
    const key = `${mathReady ? 1 : 0}|${size}|${width}|${html}`;
    const kept = labelSizes.get(key);
    if (kept) return kept;
    const div = document.createElement('div');
    div.className = 'label-ruler';
    div.style.cssText = `position:absolute;left:-9999px;top:0;visibility:hidden;font-size:${size}px;width:${width == null ? 'max-content' : width + 'px'}`;
    document.body.appendChild(div);
    showHtml(div, html);
    const box = div.getBoundingClientRect(), out = { width: width == null ? Math.ceil(box.width) : width, height: Math.ceil(box.height) };
    div.remove();
    if (labelSizes.size > 500) labelSizes.clear();
    labelSizes.set(key, out);
    return out;
  }
  // The theme's palette as the engine takes it (colours are computed there): the page's CSS variables.
  let shownPalette = null;
  function palette() {
    if (shownPalette) return shownPalette;
    const css = getComputedStyle(document.documentElement), out = {};
    for (const [name, house] of [...Object.entries(HUES), ...Object.entries(NEUTRALS)]) {
      const v = css.getPropertyValue('--' + name).trim(), m = /^rgba?\(([^)]+)\)$/.exec(v);
      out[name] = /^#[0-9a-f]{3,8}$/i.test(v) ? v : m ? '#' + m[1].split(/[\s,/]+/).slice(0, 3).map(n => Math.round(parseFloat(n)).toString(16).padStart(2, '0')).join('') : house;
    }
    return (shownPalette = out);
  }
  // A picture's pixels (a frame's { width, height, rgba }) as a data URL, through a canvas.
  const pictures = new Map();
  function pixelsUrl(pixels) {
    let url = pictures.get(pixels.rgba);
    if (url) return url;
    const canvas = document.createElement('canvas');
    canvas.width = pixels.width; canvas.height = pixels.height;
    const bytes = Uint8ClampedArray.from(atob(pixels.rgba), c => c.charCodeAt(0));
    canvas.getContext('2d').putImageData(new ImageData(bytes, pixels.width, pixels.height), 0, 0);
    url = canvas.toDataURL('image/png');
    if (pictures.size > 64) pictures.clear();
    pictures.set(pixels.rgba, url);
    return url;
  }

  const engine = ExplainerCore.create({
    measure: measureText,
    measureHtml,
    palette,
    now: () => performance.now(),
    label: id => labels[id] || null,
    checked(listId) {
      const list = document.getElementById(listId);
      if (!list || !list.classList.contains('checklist')) return null;
      return [...list.querySelectorAll(':scope > li')].map(li => li.classList.contains('done'));
    },
  });
  const figures = [];
  /** figure(options, setup): see docs/learn-explainer-format.md, Figures. */
  window.figure = function (options, setup) {
    const script = document.currentScript;
    const el = script && script.closest('figure');
    if (!el) { problem('figure()', 'must be called from a <script> inside a <figure>'); return; }
    figures.push({ el, index: engine.define(options, setup) });
  };

  // What a shape answers to: its handler ids (the engine keeps the functions), and its tooltip.
  function interactive(e, sh, ctx) {
    if (sh.drag != null || sh.click != null || sh.hover != null || sh.wheel != null) {
      e.__h = { drag: sh.drag, click: sh.click, hover: sh.hover, wheel: sh.wheel };
      // Which kinds the drawing has at all: it listens for no others.
      if (sh.hover != null) ctx.kinds.hover = true;
      if (sh.wheel != null) ctx.kinds.wheel = true;
    }
    if (sh.cursor) e.style.cursor = sh.cursor;
    if (sh.title != null) svgEl('title', {}, e).textContent = sh.title;
  }
  // ctx: { id, n, defs, kinds }: the drawing's <defs>, for paints and clips; the kinds of handler its shapes carry.
  function drawShapes(parent, shapes, ctx) {
    for (const sh of shapes) {
      let e;
      if (sh.k === 'group') {
        const tr = sh.transform, t = [];
        // Version 3's frames carried translate, scale and rotate apart.
        if (tr && tr.translate) t.push(`translate(${tr.translate[0]},${tr.translate[1]})`);
        if (tr && tr.scale) t.push(`scale(${tr.scale})`);
        if (tr && tr.rotate) t.push(`rotate(${tr.rotate})`);
        if (sh.matrix) t.push(`matrix(${sh.matrix.join(' ')})`);
        const g = svgEl('g', { transform: t.join(' ') || null, opacity: sh.opacity }, parent);
        if (sh.clip) {
          const id = `${ctx.id}-c${ctx.n++}`, clip = svgEl('clipPath', { id }, ctx.defs), c = sh.clip;
          if (c.rect) svgEl('rect', { x: c.rect[0], y: c.rect[1], width: c.rect[2], height: c.rect[3], rx: c.rect[4] }, clip);
          else if (c.circle) svgEl('circle', { cx: c.circle[0], cy: c.circle[1], r: c.circle[2] }, clip);
          else if (c.path) svgEl('path', { d: c.path }, clip);
          g.setAttribute('clip-path', `url(#${id})`);
        }
        drawShapes(g, sh.children, ctx);
        continue;
      }
      if (sh.k === 'math') { drawMath(parent, sh); continue; }
      if (sh.k === 'label') { drawLabel(parent, sh, ctx); continue; }
      if (sh.k === 'line') e = svgEl('line', { x1: sh.x1, y1: sh.y1, x2: sh.x2, y2: sh.y2 }, parent);
      else if (sh.k === 'rect') e = svgEl('rect', { x: sh.x, y: sh.y, width: sh.w, height: sh.h }, parent);
      else if (sh.k === 'circle') e = svgEl('circle', { cx: sh.cx, cy: sh.cy, r: sh.r }, parent);
      else if (sh.k === 'ellipse') e = svgEl('ellipse', { cx: sh.cx, cy: sh.cy, rx: sh.rx, ry: sh.ry }, parent);
      else if (sh.k === 'path') e = svgEl('path', { d: sh.d }, parent);
      else if (sh.k === 'polyline' || sh.k === 'polygon') e = svgEl(sh.k, { points: sh.points.map(p => p.join(',')).join(' ') }, parent);
      else if (sh.k === 'text') e = svgEl('text', { x: sh.x, y: sh.y }, parent);
      else if (sh.k === 'image') {
        e = svgEl('image', { x: sh.x, y: sh.y, width: sh.w, height: sh.h, preserveAspectRatio: 'none', href: sh.pixels ? pixelsUrl(sh.pixels) : sh.src }, parent);
        if (!sh.smooth) e.style.imageRendering = 'pixelated';
      } else continue;
      applyStyle(e, sh.s, ctx);
      if (sh.k === 'text') setSpans(e, sh.spans);
      interactive(e, sh, ctx);
    }
  }
  // A rich label: the format's inline HTML in a foreignObject, its box placed on (x, y) by its anchor.
  function drawLabel(parent, sh, ctx) {
    const m = measureHtml(sh.html, sh.width, sh.size), [ax, ay] = sh.anchor;
    const fo = svgEl('foreignObject', { x: sh.x - ax * m.width, y: sh.y - ay * m.height, width: m.width, height: m.height + 2 }, parent);
    const div = document.createElement('div');
    div.className = 'label';
    div.style.cssText = `font-size:${sh.size}px;text-align:${ax === 0 ? 'left' : ax === 1 ? 'right' : 'center'}`;
    div.style.color = colourCss(sh.fill);
    fo.appendChild(div);
    showHtml(div, sh.html);
    interactive(fo, sh, ctx);
  }
  // TeX typeset by KaTeX in a foreignObject, placed so (x, y) is its baseline; typeset again when KaTeX arrives.
  function drawMath(parent, sh) {
    const { x, y, tex } = sh, anchor = sh.s.anchor;
    const span = document.createElement('span');
    span.className = 'math';
    span.style.fontSize = sh.s.size + 'px';
    span.style.color = colourCss(sh.s.fill);
    const fo = svgEl('foreignObject', {}, parent);
    const div = document.createElement('div');
    div.className = 'math';
    // Typeset and measure off screen, then place the box.
    const typeset = () => {
      if (mathReady && window.katex) { window.katex.render(tex, span, { throwOnError: false }); paletteMath(span); }
      else span.textContent = tex;
      const probe = document.createElement('div');
      probe.style.cssText = 'position:absolute;left:-9999px;top:0;visibility:hidden;display:inline-block;font-family:var(--serif)';
      probe.appendChild(span);
      document.body.appendChild(probe);
      const box = span.getBoundingClientRect(), w = Math.ceil(box.width) + 2, h = Math.ceil(box.height) + 2;
      probe.remove();
      div.appendChild(span);
      const left = anchor === 'middle' ? x - w / 2 : anchor === 'end' ? x - w : x;
      for (const [k, v] of Object.entries({ x: left, y: y - h * 0.78, width: w, height: h })) fo.setAttribute(k, v);
    };
    fo.appendChild(div);
    typeset();
    if (!mathReady) lateMath.push(typeset);
  }

  // HTML of the format in a figure's readout or panel: references and math too.
  function showHtml(node, html) {
    node.innerHTML = html;
    wikiLinks(node);
    for (const t of node.querySelectorAll('table')) { const w = document.createElement('div'); w.className = 'table'; t.replaceWith(w); w.appendChild(t); }
    fillRefs(node);
    renderMath(node);
  }

  function mountFigure(rec) {
    const { el, index } = rec;
    const where = el.id ? `figure #${el.id}` : 'a figure';
    const first = engine.mount(index);
    const svg = svgEl('svg', { viewBox: `0 0 ${first.width} ${first.height}`, class: 'drawn', role: 'img' });
    svg.style.maxWidth = first.width + 'px';
    const controls = document.createElement('div'); controls.className = 'controls';
    const readout = document.createElement('div'); readout.className = 'readout';
    const caption = el.querySelector(':scope > figcaption');
    const place = node => el.insertBefore(node, caption);
    // The parts, in order: [controls above], parts placed before, the drawing, controls, the readout, parts placed after.
    const before = document.createElement('div'), after = document.createElement('div');
    before.style.display = after.style.display = 'contents';
    if (first.controlsAbove) place(controls);
    place(before); place(svg);
    if (!first.controlsAbove) place(controls);
    place(readout); place(after);
    controls.hidden = true; readout.hidden = true;

    let shownReadout = null, dragging = null, timer = null, raf = null, shownKinds = {};
    const shownControls = new Map(), shownParts = new Map();
    const send = ev => { const fr = engine.event(index, ev); if (fr) render(fr, false); schedule(); };
    // Timers and animation: tick the engine when it's due.
    function schedule() {
      if (timer != null) clearTimeout(timer);
      if (raf != null) cancelAnimationFrame(raf);
      timer = raf = null;
      if (!engine.pending(index)) return;
      if (engine.animating(index)) raf = requestAnimationFrame(tick);
      else timer = setTimeout(tick, Math.max(0, engine.due(index) - performance.now()));
    }
    function tick() {
      timer = raf = null;
      const fr = engine.tick(index);
      if (fr) render(fr, false);
      schedule();
    }

    // ----- controls: made once, then updated in place (so focus and a slider's drag stay)
    const control = node => { controls.hidden = false; controls.appendChild(node); return node; };
    function button(onClick) {
      const b = control(document.createElement('button'));
      b.onclick = onClick;
      let label = null;
      return [b, l => { if (l !== label) { label = l; b.innerHTML = l; } }];
    }
    function makeControl(c) {
      const id = c.id;
      if (c.k === 'button' || c.k === 'play') {
        const [b, label] = button(() => send({ k: 'click', control: id }));
        return c => { label(c.label); b.disabled = !!c.disabled; b.classList.toggle('on', c.k === 'play' ? !!c.playing : !!c.on); };
      }
      if (c.k === 'slider') {
        const lab = control(document.createElement('label'));
        lab.textContent = c.label + ' ';
        const input = document.createElement('input');
        Object.assign(input, { type: 'range', min: c.min, max: c.max, step: c.step });
        input.value = c.value;
        input.oninput = () => send({ k: 'input', control: id, value: parseFloat(input.value) });
        lab.appendChild(input);
        return c => { if (parseFloat(input.value) !== c.value) input.value = c.value; };
      }
      if (c.k === 'choice') {
        if (c.label) { const l = control(document.createElement('span')); l.className = 'label'; l.textContent = c.label; }
        const buttons = c.options.map(([v, label]) => {
          const [b, setLabel] = button(() => send({ k: 'choose', control: id, value: v }));
          setLabel(label);
          return [v, b];
        });
        return c => buttons.forEach(([v, b]) => b.classList.toggle('on', v === c.value));
      }
      if (c.k === 'input') {
        const lab = control(document.createElement('label'));
        if (c.label) lab.textContent = c.label + ' ';
        const field = document.createElement('input');
        field.type = 'text'; field.value = c.value; field.placeholder = c.placeholder;
        field.spellcheck = false;
        field.oninput = () => send({ k: 'input', control: id, value: field.value });
        lab.appendChild(field);
        return c => { if (field.value !== c.value) field.value = c.value; };
      }
      if (c.k === 'toggle') {
        const lab = control(document.createElement('label'));
        const input = document.createElement('input');
        input.type = 'checkbox'; input.checked = c.value;
        input.onchange = () => send({ k: 'input', control: id, value: input.checked });
        lab.appendChild(input); lab.appendChild(document.createTextNode(' ' + c.label));
        return c => { input.checked = c.value; };
      }
      if (c.k === 'stepper') {
        const [back, backLabel] = button(() => send({ k: 'click', control: id + ':back' }));
        const [next, nextLabel] = button(() => send({ k: 'click', control: id + ':next' }));
        backLabel('◀ Back'); nextLabel('Next ▶');
        const shown = control(document.createElement('span'));
        shown.className = 'count';
        return c => { back.disabled = c.value === 0; next.disabled = c.value === c.count - 1; shown.textContent = `${c.word} ${c.value + 1} of ${c.count}`; };
      }
      return () => {};
    }
    // ----- parts: code panels, panels and legends
    function makePart(p) {
      if (p.k === 'code') {
        const wrap = document.createElement('div'); wrap.className = 'pre';
        const pre = document.createElement('pre'); pre.className = 'code-panel'; wrap.appendChild(pre);
        let shown = null;
        return [wrap, p => {
          const key = JSON.stringify([p.lines, p.current, p.marks]);
          if (key === shown) return;
          shown = key;
          pre.innerHTML = p.lines.map((l, i) => {
            const n = i + 1, cls = ['ln', p.current.includes(n) ? 'current' : '', p.marks[n] || ''].filter(Boolean).join(' ');
            return `<span class="${cls}">${l}</span>`;
          }).join('');
        }];
      }
      if (p.k === 'panel') {
        const div = document.createElement('div'); div.className = 'panel';
        let shown = null;
        return [div, p => { if (p.html !== shown) { shown = p.html; showHtml(div, p.html || ''); } }];
      }
      if (p.k === 'legend') {
        const div = document.createElement('div'); div.className = 'legend';
        for (const [c, text] of p.items) {
          const key = document.createElement('span'); key.className = 'key';
          const sw = document.createElement('span'); sw.className = 'swatch'; sw.style.background = colourCss(c);
          const t = document.createElement('span'); t.innerHTML = text;
          key.append(sw, t); div.appendChild(key);
        }
        renderMath(div);
        return [div, () => {}];
      }
      return [document.createElement('div'), () => {}];
    }

    // A frame: problems listed, the drawing redrawn, controls, parts and the readout updated.
    // A frame with an error shows it, as the drawing stood when the figure stopped.
    function render(fr, mounting) {
      for (const p of fr.problems) problem(where, p);
      const view = `0 0 ${fr.width} ${fr.height}`;
      if (svg.getAttribute('viewBox') !== view) svg.setAttribute('viewBox', view);
      svg.style.maxWidth = fr.width + 'px';
      while (svg.firstChild) svg.firstChild.remove();
      shownKinds = {};
      drawShapes(svg, fr.shapes, { id: `fig${index}`, n: 0, defs: svgEl('defs', {}, svg), kinds: shownKinds });
      if (mounting || !fr.error) {
        for (const c of fr.controls) {
          if (!shownControls.has(c.id)) shownControls.set(c.id, makeControl(c));
          shownControls.get(c.id)(c);
        }
      }
      for (const [list, box] of [[fr.before, before], [fr.after, after]]) {
        for (const p of list) {
          if (!shownParts.has(p.id)) { const [node, update] = makePart(p); box.appendChild(node); shownParts.set(p.id, update); }
          if (!fr.error) shownParts.get(p.id)(p);
        }
      }
      if (fr.error) {
        const pre = document.createElement('div'); pre.className = 'figure-error';
        pre.textContent = 'This figure stopped: ' + fr.error;
        place(pre);
        return;
      }
      svg.style.display = fr.drawing ? '' : 'none';
      if (fr.readout != null && fr.readout !== shownReadout) {
        shownReadout = fr.readout;
        readout.hidden = false;
        showHtml(readout, fr.readout);
        if (!mounting) { readout.classList.remove('fade'); void readout.offsetWidth; readout.classList.add('fade'); }
      }
    }

    // The pointer in the drawing's coordinates, and the nearest shape under it that answers to `kind`.
    const pointerAt = ev => { const p = svg.createSVGPoint(); p.x = ev.clientX; p.y = ev.clientY; return p.matrixTransform(svg.getScreenCTM().inverse()); };
    // Each kind of handler goes to the topmost shape under the pointer that has one (as the app's does):
    // a click lands on a button drawn over a wheel's zone, and the wheel still reaches the zone.
    const target = (ev, kind) => {
      for (let e of document.elementsFromPoint(ev.clientX, ev.clientY)) {
        if (!svg.contains(e)) continue;
        while (e && e !== svg && !(e.__h && e.__h[kind] != null)) e = e.parentNode;
        if (e && e !== svg) return e.__h[kind];
      }
      return null;
    };
    // A press: a handle is grabbed (and dragged by the moves that follow); a release where it went down is a click.
    let pressed = null, hovered = null;
    svg.addEventListener('pointerdown', ev => {
      const drag = target(ev, 'drag'), click = target(ev, 'click');
      if (drag == null && click == null) return;
      pressed = { x: ev.clientX, y: ev.clientY };
      if (drag != null) {
        dragging = drag;
        engine.event(index, { k: 'grab', handle: dragging });
        svg.setPointerCapture(ev.pointerId);
      }
      ev.preventDefault();
    });
    svg.addEventListener('pointermove', ev => {
      const q = pointerAt(ev);
      if (dragging != null) { send({ k: 'drag', handle: dragging, x: q.x, y: q.y }); return; }
      // `hover`: told where the pointer is while it's over the shape, and (null, null) when it leaves.
      if (!shownKinds.hover && hovered == null) return;
      const over = target(ev, 'hover');
      if (over == null && hovered == null) return;
      hovered = over;
      send({ k: 'hover', handle: over, x: q.x, y: q.y });
    });
    svg.addEventListener('pointerleave', () => { if (hovered != null && dragging == null) { hovered = null; send({ k: 'hover', handle: null }); } });
    svg.addEventListener('pointerup', ev => {
      const was = pressed;
      dragging = pressed = null;
      if (!was || Math.hypot(ev.clientX - was.x, ev.clientY - was.y) > 4) return;
      // The drawing may have been drawn again since the press: the shape under the pointer now.
      const click = target(ev, 'click');
      if (click != null) { const q = pointerAt(ev); send({ k: 'press', handle: click, x: q.x, y: q.y }); }
    });
    svg.addEventListener('pointercancel', () => { dragging = pressed = null; });
    // `wheel`: the shape takes the scroll, so the page doesn't.
    svg.addEventListener('wheel', ev => {
      const wheel = shownKinds.wheel ? target(ev, 'wheel') : null;
      if (wheel == null) return;
      ev.preventDefault();
      const q = pointerAt(ev);
      send({ k: 'wheel', handle: wheel, dy: ev.deltaY, x: q.x, y: q.y });
    }, { passive: false });

    render(first, true);
    schedule();
    // A checklist ticked, or math arriving late: draw again.
    redraws.add(kind => send({ k: kind }));
  }


  // ---------- the page's structure ----------
  const labels = {};
  function fillRefs(root) {
    for (const a of root.querySelectorAll('a[href^="#"]')) {
      if (a.hasAttribute('download') || a.hasAttribute('data-copy') || a.textContent.trim()) continue;
      const id = decodeURIComponent(a.getAttribute('href').slice(1));
      if (labels[id]) a.textContent = labels[id];
      else { a.textContent = '#' + id; problem(`<a href="#${id}">`, 'points at nothing on the page'); }
    }
  }
  function copyText(text, button) {
    const done = () => { const was = button.textContent; button.textContent = 'Copied'; setTimeout(() => { button.textContent = was; }, 1200); };
    if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(done, () => fallbackCopy(text, done));
    else fallbackCopy(text, done);
  }
  function fallbackCopy(text, done) {
    const ta = document.createElement('textarea'); ta.value = text; document.body.appendChild(ta); ta.select();
    try { document.execCommand('copy'); done(); } catch (e) { /* nothing to do */ }
    ta.remove();
  }
  const mmss = ms => { const s = Math.floor(ms / 1000); return String(Math.floor(s / 60)).padStart(2, '0') + ':' + String(s % 60).padStart(2, '0'); };

  function stopwatch(el) {
    const key = 'stop-watch:' + (el.id || [...document.querySelectorAll('stop-watch')].indexOf(el));
    const lapNames = (el.getAttribute('laps') || '').split(';').map(s => s.trim()).filter(Boolean);
    let st = Object.assign({ start: null, acc: 0, laps: {}, end: null }, store.get(key, {}));
    const save = () => store.set(key, st);
    const elapsed = () => st.acc + (st.start ? Date.now() - st.start : 0);
    const clock = document.createElement('span'); clock.className = 'clock';
    const laps = document.createElement('span'); laps.className = 'laps';
    const btn = (label, fn) => { const b = document.createElement('button'); b.textContent = label; b.onclick = () => { fn(); save(); tick(); }; return b; };
    el.replaceChildren(clock,
      btn('Start', () => { if (!st.start) { st.start = Date.now(); st.end = null; } }),
      ...lapNames.map(n => btn(n, () => { if (st.start || st.acc) st.laps[n] = elapsed(); })),
      btn('Stop', () => { st.acc = elapsed(); st.start = null; st.end = st.acc; }),
      btn('Reset', () => { st = { start: null, acc: 0, laps: {}, end: null }; }),
      laps);
    function tick() {
      clock.textContent = mmss(elapsed());
      laps.textContent = [...lapNames.filter(n => st.laps[n] != null).map(n => `${n}: ${mmss(st.laps[n])}`), ...(st.end != null ? ['total: ' + mmss(st.end)] : [])].join(' · ');
    }
    tick(); setInterval(tick, 500);
  }

  function checklist(ul) {
    const key = 'checklist:' + ul.id;
    let done = new Set(store.get(key, []));
    [...ul.querySelectorAll(':scope > li')].forEach((li, i) => {
      const box = document.createElement('input'); box.type = 'checkbox';
      const what = document.createElement('div'); what.className = 'what';
      while (li.firstChild) what.appendChild(li.firstChild);
      if (li.dataset.minutes) { const m = document.createElement('span'); m.className = 'minutes'; m.textContent = li.dataset.minutes + ' min'; what.appendChild(m); }
      li.append(box, what);
      const paint = () => { box.checked = done.has(i); li.classList.toggle('done', done.has(i)); };
      box.onchange = () => { box.checked ? done.add(i) : done.delete(i); store.set(key, [...done]); paint(); redraws.forEach(r => r('checked')); };
      paint();
    });
  }

  function build() {
    const main = document.createElement('main');
    for (const node of [...document.body.childNodes]) main.appendChild(node);
    document.body.appendChild(main);
    validate(main);
    literalDollars(main);
    wikiLinks(main);

    let n = 0;
    for (const section of main.querySelectorAll(':scope > section')) {
      const h2 = section.querySelector(':scope > h2');
      if (!h2) continue;
      n++;
      const num = document.createElement('span'); num.className = 'num'; num.textContent = n;
      h2.prepend(num);
      if (section.id) labels[section.id] = `Section ${n}`;
    }
    let k = 0;
    for (const fig of main.querySelectorAll('figure')) {
      const cap = fig.querySelector(':scope > figcaption');
      if (!cap) continue;
      k++;
      const b = document.createElement('b'); b.className = 'fig'; b.textContent = `Figure ${k}. `;
      cap.prepend(b);
      if (fig.id) labels[fig.id] = `Figure ${k}`;
    }
    for (const el of main.querySelectorAll('h3[id], aside[id], details[id]')) labels[el.id] = (el.querySelector('h4, summary') || el).textContent.trim().slice(0, 60);
    fillRefs(main);

    for (const table of main.querySelectorAll('table')) {
      const wrap = document.createElement('div'); wrap.className = 'table';
      table.replaceWith(wrap); wrap.appendChild(table);
    }
    // Mermaid diagrams (`pre.mermaid`, as Mermaid's own pages embed them), drawn when Mermaid arrives.
    const diagrams = [...main.querySelectorAll('pre.mermaid')];
    if (diagrams.length) loadMermaid(diagrams);
    for (const pre of main.querySelectorAll('pre:not(.mermaid)')) {
      const wrap = document.createElement('div'); wrap.className = 'pre';
      pre.replaceWith(wrap); wrap.appendChild(pre);
      if (pre.classList.contains('output')) continue;
      const b = document.createElement('button'); b.className = 'copy'; b.textContent = 'Copy';
      b.onclick = () => copyText(pre.textContent, b);
      wrap.appendChild(b);
    }
    for (const a of main.querySelectorAll('a[download]')) {
      const target = document.getElementById(decodeURIComponent((a.getAttribute('href') || '').slice(1)));
      const file = a.getAttribute('download') || 'file.txt';
      if (!target) { problem(`<a download href="${a.getAttribute('href')}">`, 'points at nothing on the page'); continue; }
      if (!a.textContent.trim()) a.textContent = 'Download ' + file;
      a.addEventListener('click', ev => {
        ev.preventDefault();
        const link = document.createElement('a');
        link.href = URL.createObjectURL(new Blob([target.textContent], { type: 'text/plain' }));
        link.download = file; document.body.appendChild(link); link.click(); link.remove();
      });
    }
    for (const a of main.querySelectorAll('a[data-copy]')) {
      const target = document.getElementById(decodeURIComponent((a.getAttribute('href') || '').slice(1)));
      if (!target) { problem(`<a data-copy href="${a.getAttribute('href')}">`, 'points at nothing on the page'); continue; }
      if (!a.textContent.trim()) a.textContent = 'Copy';
      a.addEventListener('click', ev => { ev.preventDefault(); copyText(target.textContent, a); });
    }
    for (const cols of main.querySelectorAll('div.columns')) {
      const widths = cols.dataset.widths;
      cols.style.gridTemplateColumns = widths ? widths.trim().split(/\s+/).map(w => w + 'fr').join(' ') : `repeat(${cols.children.length}, 1fr)`;
    }
    for (const q of main.querySelectorAll('quiz-link')) {
      const skill = q.getAttribute('skill') || decodeURIComponent(location.pathname.split('/').pop()).replace(/\.html?$/, '');
      const a = document.createElement('a');
      a.href = 'notolibra://learn/quiz?skill=' + encodeURIComponent(skill);
      a.dataset.skill = skill;
      const text = document.createElement('span');
      text.innerHTML = q.innerHTML.trim() || 'Take the quiz on this skill';
      const where = document.createElement('span'); where.className = 'where'; where.textContent = 'Opens in Learn';
      text.appendChild(where);
      const go = document.createElement('span'); go.className = 'go'; go.textContent = '→';
      a.append(text, go);
      q.replaceChildren(a);
    }
    for (const t of main.querySelectorAll('term-link')) {
      const term = t.getAttribute('term') || t.textContent.trim();
      const a = document.createElement('a');
      a.href = 'Terminology.md';
      a.title = `${term}: defined in the lesson's Terminology`;
      while (t.firstChild) a.appendChild(t.firstChild);
      t.appendChild(a);
    }
    for (const ul of main.querySelectorAll('ul.checklist')) checklist(ul);
    for (const w of main.querySelectorAll('stop-watch')) stopwatch(w);

    for (const rec of figures) mountFigure(rec);

    if (problems.length) {
      const box = document.createElement('div'); box.className = 'problems';
      box.innerHTML = `<h4>This page uses ${problems.length === 1 ? 'something' : problems.length + ' things'} the explainer format doesn't have</h4>`;
      const ul = document.createElement('ul');
      for (const p of problems.slice(0, 20)) { const li = document.createElement('li'); li.textContent = p; ul.appendChild(li); }
      box.appendChild(ul);
      main.prepend(box);
      console.warn('Explainer format problems:\n' + problems.join('\n'));
    }
    document.documentElement.dataset.explainer = problems.length ? 'problems' : 'ok';
  }

  loadMath();
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', build);
  else build();
})();
