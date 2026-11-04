// Save page's script, run in the main frame's isolated app world
// (src/save_page.rs; native/README.md, Saving web pages). The placeholder
// below is replaced by the vendored Defuddle.
//
// Three readings of the page, all from the page as rendered:
// - Gmail (a thread, or a list of conversations): read from Gmail's own
//   structure, each message with its sender, recipients and date, hidden
//   preheaders and quoted history left out.
// - Articles: Defuddle, as before; also whenever one of its site extractors
//   recognises the page.
// - Other pages (dashboards, stats, listings: little prose in what
//   Defuddle keeps): the visible content in the order and grouping it is
//   drawn, so a row of label and value stays one line, label/value columns
//   and repeated cards become tables or lists, and icons stay as pictures.
// The answer is `{content, title, ..., method}`, or `{error}` if it threw.
(() => {
  try {
    if (!self.__notolibraDefuddle) {
      const holder = {};
      (function (module, exports, self) {
__DEFUDDLE__
      }).call(holder, undefined, undefined, holder);
      self.__notolibraDefuddle = holder.Defuddle.default || holder.Defuddle;
    }
    const Defuddle = self.__notolibraDefuddle;
    const started = performance.now();

    // ---- helpers -------------------------------------------------------

    const styles = new Map();
    const style = (el) => {
      let s = styles.get(el);
      if (!s) {
        s = getComputedStyle(el);
        styles.set(el, s);
      }
      return s;
    };
    const escapeHtml = (text) => text.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
    const words = (text) => (text.match(/[\p{L}\p{N}]+/gu) || []).length;
    const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'IFRAME', 'FRAME', 'OBJECT', 'EMBED', 'CANVAS', 'INPUT', 'TEXTAREA', 'BUTTON', 'SELECT', 'OPTION', 'DIALOG', 'LINK', 'META', 'HEAD', 'VIDEO', 'AUDIO', 'MAP', 'svg', 'SVG', 'MATH']);
    const CHROME_ROLES = new Set(['navigation', 'banner', 'contentinfo', 'search', 'dialog', 'alertdialog', 'menu', 'menubar', 'toolbar', 'tablist', 'tooltip', 'complementary']);
    const CLUTTER = /(^|[\s_-])(cookie|consent|gdpr|newsletter|advert|adsbygoogle|ad-slot|ad-container|sponsor|paywall|popup|modal|toast|skip-link)/i;

    // Whether an element is drawn at all.
    const hidden = (el) => {
      const s = style(el);
      if (s.display === 'none' || s.visibility === 'hidden' || s.visibility === 'collapse') return true;
      if (parseFloat(s.opacity) < 0.05) return true;
      if (el.getAttribute('aria-hidden') === 'true') return true;
      // Blurred past reading (a paywall's teaser).
      const blur = /blur\(\s*([\d.]+)px/.exec(s.filter);
      if (blur && parseFloat(blur[1]) >= 2) return true;
      if (s.display === 'contents') return false;
      const r = el.getBoundingClientRect();
      const clips = s.overflowX !== 'visible' || s.overflowY !== 'visible' || (s.clip && s.clip !== 'auto') || (s.clipPath && s.clipPath !== 'none');
      if ((r.width <= 1 || r.height <= 1) && clips) return true;
      return false;
    };
    // Text drawn at size zero (email templates zero a cell's font size to
    // close the gaps between its inline boxes, then size what's inside).
    const unseenText = (node) => node.parentElement && parseFloat(style(node.parentElement).fontSize) === 0;
    // An icon drawn dimmed or grey is an option not chosen (a rune not taken).
    const dimmed = (el) => {
      for (let e = el, depth = 0; e && e !== document.body && depth < 4; e = e.parentElement, depth++) {
        const s = style(e);
        if (parseFloat(s.opacity) < 0.5) return true;
        const grey = /grayscale\(\s*([\d.]+)(%?)\s*\)/.exec(s.filter);
        if (grey && parseFloat(grey[1]) / (grey[2] ? 100 : 1) >= 0.5) return true;
      }
      return false;
    };
    // Navigation, banners, toolbars and the like, unless they hold much of
    // the page (sites misuse roles: ESPN's standings sit in a tablist).
    let pageText = 0;
    const small = (el) => {
      if (!pageText) pageText = (document.body.innerText || '').length || 1;
      return (el.textContent || '').length < Math.max(400, pageText * 0.25);
    };
    const chrome = (el) => {
      const role = el.getAttribute('role');
      if (((role && CHROME_ROLES.has(role)) || el.tagName === 'NAV' || el.tagName === 'FOOTER') && small(el) && !el.querySelector('table, article, main, h1, h2')) return true;
      if (style(el).position === 'fixed') return true;
      const name = `${typeof el.className === 'string' ? el.className : ''} ${el.id}`;
      return CLUTTER.test(name) && (el.textContent || '').length < 3000;
    };

    // An image's address and a name for it when the page gives one (alt,
    // title, aria-label), never a number, an address or a file name.
    const meaningful = (text) => !!text && /\p{L}{2,}/u.test(text) && !/^(https?:|data:|\/)/.test(text) && !/\.\w{3,4}$/.test(text);
    const imageName = (el) => {
      for (const candidate of [el.getAttribute('alt'), el.getAttribute('title'), el.getAttribute('aria-label'), el.parentElement && el.parentElement.getAttribute('aria-label'), el.parentElement && el.parentElement.getAttribute('title')]) {
        if (meaningful(candidate && candidate.trim())) return candidate.trim();
      }
      return '';
    };
    const imageSource = (src) => {
      if (!src || src.startsWith('data:')) return '';
      // Gmail's image proxy keeps the original address after '#'.
      const proxied = /^https:\/\/[^/]*googleusercontent\.com\/(meips|proxy)\/[^#]*#(https?:\/\/.+)$/.exec(src);
      return proxied ? proxied[2] : src;
    };
    const imageHtml = (el) => {
      const r = el.getBoundingClientRect();
      if (r.width < 10 || r.height < 10 || dimmed(el)) return '';
      const src = imageSource(el.currentSrc || el.src);
      return src ? `<img src="${escapeHtml(src)}" alt="${escapeHtml(imageName(el))}">` : '';
    };
    // A small box drawn with a background picture and nothing else (an icon).
    const backgroundImage = (el) => {
      if (el.children.length > 1 || (el.textContent || '').trim()) return '';
      const r = el.getBoundingClientRect();
      if (r.width < 12 || r.height < 12 || r.width > 160 || r.height > 160) return '';
      const url = /url\(["']?([^"')]+)["']?\)/.exec(style(el).backgroundImage);
      if (!url || dimmed(el)) return '';
      const src = imageSource(new URL(url[1], location.href).href);
      return src ? `<img src="${escapeHtml(src)}" alt="${escapeHtml(imageName(el))}">` : '';
    };

    const INLINE_KEEP = { B: 'strong', STRONG: 'strong', I: 'em', EM: 'em', CODE: 'code', SUB: 'sub', SUP: 'sup', S: 's', DEL: 's', MARK: 'mark' };
    // An element's visible content as one line of inline HTML: text,
    // pictures and links; items drawn apart are kept apart by a space.
    const inlines = new Map();
    const inline = (node) => {
      if (node.nodeType === Node.TEXT_NODE) return unseenText(node) ? '' : escapeHtml(node.textContent.replace(/\s+/g, ' '));
      if (node.nodeType !== Node.ELEMENT_NODE) return '';
      let html = inlines.get(node);
      if (html === undefined) {
        html = inlineOf(node);
        inlines.set(node, html);
      }
      return html;
    };
    const inlineOf = (el) => {
      if (SKIP.has(el.tagName) || hidden(el)) return '';
      if (el.tagName === 'IMG') return imageHtml(el);
      if (el.tagName === 'BR') return ' ';
      const icon = backgroundImage(el);
      if (icon) return icon;
      let inner = '';
      for (const child of el.childNodes) {
        const part = inline(child);
        if (!part) continue;
        const separate = child.nodeType === Node.ELEMENT_NODE && !style(child).display.startsWith('inline');
        inner += separate && inner && !/\s$/.test(inner) ? ` ${part}` : part;
        if (separate) inner += ' ';
      }
      inner = inner.replace(/\s+/g, ' ');
      if (!inner.trim()) return '';
      if (el.tagName === 'A') {
        const href = el.href;
        if (/^https?:/.test(href) && inner.trim()) return `<a href="${escapeHtml(href)}">${inner.trim()}</a> `;
      }
      const tag = INLINE_KEEP[el.tagName];
      return tag ? `<${tag}>${inner.trim()}</${tag}> ` : inner;
    };
    const inlineText = (html) => html.replace(/<[^>]+>/g, '').replace(/&\w+;/g, ' ').trim();

    // The visible children that carry content: elements and text.
    const parts = (el) => {
      const out = [];
      for (const child of el.childNodes) {
        if (child.nodeType === Node.TEXT_NODE) {
          if (child.textContent.trim() && !unseenText(child)) out.push(child);
        } else if (child.nodeType === Node.ELEMENT_NODE && !SKIP.has(child.tagName) && !hidden(child) && !chrome(child)) {
          if (inline(child).trim()) out.push(child);
        }
      }
      return out;
    };
    // Single-child wrappers stepped through.
    const unwrap = (el) => {
      let e = el;
      for (let i = 0; i < 20; i++) {
        const p = parts(e);
        if (p.length !== 1 || p[0].nodeType !== Node.ELEMENT_NODE || SEMANTIC.has(p[0].tagName)) break;
        e = p[0];
      }
      return e;
    };
    const rect = (node) => {
      if (node.nodeType === Node.ELEMENT_NODE) return node.getBoundingClientRect();
      const range = document.createRange();
      range.selectNodeContents(node);
      return range.getBoundingClientRect();
    };
    // Whether everything in `el` is drawn on one line.
    const oneLine = (el) => {
      const r = el.getBoundingClientRect();
      if (r.height > 64) return false;
      // Its parts on more than one row (a small grid): not one line.
      const p = parts(el);
      for (let i = 1; i < p.length; i++) {
        const a = rect(p[i - 1]);
        const b = rect(p[i]);
        if (Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) < Math.min(a.height, b.height) * 0.5) return false;
      }
      if (el.querySelector('p, h1, h2, h3, h4, h5, h6, ul, ol, table, pre, blockquote, li')) {
        // Several lines of text inside: not one line.
        const tops = new Set();
        for (const leaf of el.querySelectorAll('p, li, h1, h2, h3, h4, h5, h6, td')) if (!hidden(leaf)) tops.add(Math.round(leaf.getBoundingClientRect().top / 8));
        if (tops.size > 1) return false;
      }
      return inlineText(inline(el)).length <= 240;
    };
    const flowInline = (el) => [...el.childNodes].every((c) => c.nodeType === Node.TEXT_NODE || (c.nodeType === Node.ELEMENT_NODE && (SKIP.has(c.tagName) || hidden(c) || style(c).display === 'inline' || c.tagName === 'BR' || c.tagName === 'IMG')));
    const sideBySide = (nodes) => {
      for (let i = 1; i < nodes.length; i++) {
        const a = rect(nodes[i - 1]);
        const b = rect(nodes[i]);
        const overlap = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
        if (overlap < Math.min(a.height, b.height) * 0.5 || b.left < a.right - 4) return false;
      }
      return true;
    };
    const stacked = (nodes) => {
      for (let i = 1; i < nodes.length; i++) if (rect(nodes[i]).top < rect(nodes[i - 1]).bottom - 4) return false;
      return true;
    };
    // An item's lines: its parts, each drawn on a line of its own.
    const lines = (item) => {
      const el = unwrap(item);
      if (el.nodeType !== Node.ELEMENT_NODE) return [inline(el)];
      const p = parts(el);
      if (p.length < 2 || !stacked(p)) return oneLine(el) ? [inline(el)] : null;
      const out = [];
      for (const part of p) {
        if (part.nodeType === Node.ELEMENT_NODE && !oneLine(part)) return null;
        out.push(inline(part).trim());
      }
      return out.filter(Boolean);
    };

    const SEMANTIC = new Set(['H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'P', 'UL', 'OL', 'TABLE', 'PRE', 'BLOCKQUOTE', 'HR', 'DL', 'FIGURE', 'IMG']);

    // ---- the page as drawn ---------------------------------------------

    let visited = 0;
    const blocks = (el, out) => {
      if (++visited > 40000 || performance.now() - started > 4000) throw new Error('page too large to read as drawn');
      if (el.nodeType === Node.TEXT_NODE) {
        const text = el.textContent.trim();
        if (text) out.push(`<p>${escapeHtml(text)}</p>`);
        return;
      }
      if (SKIP.has(el.tagName) || hidden(el) || chrome(el)) return;
      const tag = el.tagName;
      if (/^H[1-6]$/.test(tag)) {
        const text = inline(el).trim();
        if (text) out.push(`<${tag.toLowerCase()}>${text}</${tag.toLowerCase()}>`);
        return;
      }
      if (tag === 'IMG') {
        const img = imageHtml(el);
        if (img) out.push(`<p>${img}</p>`);
        return;
      }
      if (tag === 'HR') return;
      if (tag === 'PRE') {
        out.push(`<pre><code>${escapeHtml(el.innerText)}</code></pre>`);
        return;
      }
      if (tag === 'UL' || tag === 'OL') {
        const items = [...el.children].filter((li) => li.tagName === 'LI' && !hidden(li));
        const rendered = [];
        for (const li of items) {
          const nested = [];
          for (const sub of li.querySelectorAll(':scope > ul, :scope > ol')) blocks(sub, nested);
          let text = '';
          for (const c of li.childNodes) if (!(c.nodeType === 1 && (c.tagName === 'UL' || c.tagName === 'OL'))) text += inline(c);
          if (text.trim() || nested.length) rendered.push(`<li>${text.trim()}${nested.join('')}</li>`);
        }
        if (rendered.length) out.push(`<${tag.toLowerCase()}>${rendered.join('')}</${tag.toLowerCase()}>`);
        return;
      }
      if (tag === 'TABLE') return table(el, out);
      if (tag === 'DL') {
        const rows = [];
        for (const c of el.children) {
          if (hidden(c)) continue;
          const text = inline(c).trim();
          if (!text) continue;
          if (c.tagName === 'DT') rows.push(`<p><strong>${text}</strong></p>`);
          else rows.push(`<p>${text}</p>`);
        }
        out.push(...rows);
        return;
      }
      if (tag === 'BLOCKQUOTE') {
        const inner = [];
        for (const c of parts(el)) blocks(c, inner);
        if (inner.length) out.push(`<blockquote>${inner.join('')}</blockquote>`);
        return;
      }
      const icon = backgroundImage(el);
      if (icon) {
        out.push(`<p>${icon}</p>`);
        return;
      }
      const items = parts(el);
      if (!items.length) return;
      if (tag === 'P' || flowInline(el)) {
        const text = inline(el).trim();
        if (text) out.push(`<p>${text}</p>`);
        return;
      }
      if (items.length === 1) return blocks(items[0], out);
      if (splitTable(items, out) || columnsTable(items, out)) return;
      if (oneLine(el)) {
        const text = inline(el).trim();
        if (text) out.push(`<p>${text}</p>`);
        return;
      }
      if (rowsList(items, out) || gridRows(items, out)) return;
      for (const item of items) blocks(item, out);
    };

    // Items laid out in a grid (neither one column nor one row), each one
    // line: a line per row of the grid, its items joined.
    const gridRows = (items, out) => {
      if (items.length < 3 || stacked(items) || sideBySide(items)) return false;
      if (items.some((i) => i.nodeType === Node.ELEMENT_NODE && !oneLine(i))) return false;
      const rows = [];
      for (const item of items) {
        const r = rect(item);
        const row = rows.find((row) => Math.min(row.bottom, r.bottom) - Math.max(row.top, r.top) > Math.min(row.bottom - row.top, r.height) * 0.5);
        if (row) {
          row.items.push(item);
          row.top = Math.min(row.top, r.top);
          row.bottom = Math.max(row.bottom, r.bottom);
        } else rows.push({ top: r.top, bottom: r.bottom, items: [item] });
      }
      if (rows.length < 2 || rows.length === items.length) return false;
      rows.sort((a, b) => a.top - b.top);
      for (const row of rows) {
        row.items.sort((a, b) => rect(a).left - rect(b).left);
        const text = row.items.map((i) => inline(i).trim()).filter(Boolean).join(' · ');
        if (text) out.push(`<p>${text}</p>`);
      }
      return true;
    };

    // Items side by side, each a short stack of lines (a label over its
    // value): a table, the first lines as its header.
    const columnsTable = (items, out) => {
      if (items.length < 2 || items.length > 40 || !sideBySide(items)) return false;
      let columns = items.length <= 12 ? items.map(lines) : [];
      const even = (cols) => cols.length && cols.every((c) => c && c.length >= 2 && c.length <= 8 && c.length === cols[0].length);
      if (!even(columns)) columns = items.map(boxes);
      if (!even(columns)) return false;
      if (columns.some((c) => c.some((cell) => inlineText(cell).length > 80))) return false;
      const depth = columns[0].length;
      // A header when every column starts with a label.
      const header = columns.every((c) => /\p{L}/u.test(inlineText(c[0])));
      const row = (r, cell) => `<tr>${columns.map((c) => `<${cell}>${c[r]}</${cell}>`).join('')}</tr>`;
      const body = [];
      for (let r = header ? 1 : 0; r < depth; r++) body.push(row(r, 'td'));
      out.push(`<table>${header ? `<thead>${row(0, 'th')}</thead>` : ''}<tbody>${body.join('')}</tbody></table>`);
      return true;
    };
    // Tables drawn side by side with as many rows (a frozen first column
    // beside a scrolling one): one table, their rows joined.
    const splitTable = (items, out) => {
      if (items.length < 2 || !sideBySide(items)) return false;
      const tables = items.map((i) => (i.nodeType === Node.ELEMENT_NODE ? [...(i.tagName === 'TABLE' ? [i] : i.querySelectorAll('table'))].filter((t) => !hidden(t)) : []));
      if (tables.some((t) => t.length !== 1)) return false;
      const rows = tables.map(([t]) => [...t.rows].filter((r) => !hidden(r)));
      if (rows[0].length < 2 || rows.some((r) => r.length !== rows[0].length)) return false;
      const html = rows[0].map((_, i) => `<tr>${rows.map((r) => [...r[i].cells].filter((c) => !hidden(c)).map((c) => {
        const t = c.tagName.toLowerCase();
        return `<${t}>${inline(c).trim()}</${t}>`;
      }).join('')).join('')}</tr>`);
      out.push(`<table>${html.join('')}</table>`);
      return true;
    };
    // An item's boxes, stacked, empty ones included (a grid whose empty
    // cells say where its values fall: a skill order).
    const boxes = (item) => {
      if (item.nodeType !== Node.ELEMENT_NODE) return null;
      const kids = [...item.children].filter((c) => !SKIP.has(c.tagName) && !hidden(c));
      if (kids.length < 2 || !stacked(kids) || kids.some((k) => !oneLine(k))) return null;
      return kids.map((k) => inline(k).trim());
    };
    // Three or more alike items (cards in a list or grid), each a few short
    // lines: one list item each, its lines joined.
    const rowsList = (items, out) => {
      if (items.length < 3) return false;
      const rows = items.map(lines);
      const alike = rows.filter((r) => r && r.length >= 2 && r.length <= 6 && r.every((cell) => inlineText(cell).length <= 120 || /<img/.test(cell)));
      if (alike.length < items.length * 0.8) return false;
      const counts = new Map();
      for (const r of alike) counts.set(r.length, (counts.get(r.length) || 0) + 1);
      if (Math.max(...counts.values()) < alike.length * 0.6) return false;
      // A card that is a link stays one: its lines inside it.
      const link = (item) => {
        for (let e = item; e && e.nodeType === Node.ELEMENT_NODE; e = parts(e).length === 1 ? parts(e)[0] : null) if (e.tagName === 'A' && /^https?:/.test(e.href)) return e.href;
        return '';
      };
      const li = rows.map((r, i) => {
        if (!r) return inline(items[i]).trim();
        const text = r.map((cell) => cell.replace(/<\/?a\b[^>]*>/g, '')).join(' · ');
        const href = link(items[i]);
        return href ? `<a href="${escapeHtml(href)}">${text}</a>` : text;
      }).filter(Boolean).map((t) => `<li>${t}</li>`);
      out.push(`<ul>${li.join('')}</ul>`);
      return true;
    };

    const table = (el, out) => {
      const rows = [...el.rows].filter((r) => !hidden(r));
      const layout = el.getAttribute('role') === 'presentation' || !rows.length || rows.every((r) => r.cells.length <= 1) || [...el.querySelectorAll(':scope > tbody > tr > td, :scope > tr > td, :scope > thead > tr > th')].some((c) => c.querySelector('table, p, div > div, h1, h2, h3, ul, ol'));
      if (layout) {
        for (const r of rows) for (const c of r.cells) for (const p of parts(c)) blocks(p, out);
        return;
      }
      const html = rows.map((r) => `<tr>${[...r.cells].filter((c) => !hidden(c)).map((c) => {
        const t = c.tagName.toLowerCase();
        const span = (c.colSpan > 1 ? ` colspan="${c.colSpan}"` : '') + (c.rowSpan > 1 ? ` rowspan="${c.rowSpan}"` : '');
        return `<${t}${span}>${inline(c).trim()}</${t}>`;
      }).join('')}</tr>`);
      const caption = el.caption && !hidden(el.caption) ? `<caption>${inline(el.caption).trim()}</caption>` : '';
      out.push(`<table>${caption}${html.join('')}</table>`);
    };

    const asDrawn = () => {
      let root = document.body;
      const bodyWords = words(document.body.innerText || '');
      const mains = [...document.querySelectorAll('main, [role="main"]')].filter((m) => !hidden(m)).map((m) => [m, words(m.innerText || '')]).sort((a, b) => b[1] - a[1]);
      if (mains.length && mains[0][1] > bodyWords * 0.3) root = mains[0][0];
      const out = [];
      for (const part of parts(root)) {
        if (root === document.body && part.nodeType === 1 && (part.tagName === 'HEADER' || part.tagName === 'ASIDE')) continue;
        blocks(part, out);
      }
      // A block repeated straight after itself (responsive copies) once;
      // lines of nothing but pictures (rows of icons) joined into one.
      const merged = [];
      const pictures = /^<p>(\s*<img [^>]*>\s*)+<\/p>$/;
      for (const b of out) {
        const last = merged[merged.length - 1];
        if (b === last) continue;
        if (last && pictures.test(b) && pictures.test(last)) merged[merged.length - 1] = `${last.slice(0, -4)} ${b.slice(3)}`;
        else merged.push(b);
      }
      // Headings with nothing under them (over a chart that can't be kept).
      const level = (b) => (/^<h([1-6])>/.exec(b) || [])[1];
      return merged.filter((b, i) => !level(b) || (i + 1 < merged.length && !(level(merged[i + 1]) <= level(b)))).join('\n');
    };

    // ---- Gmail ---------------------------------------------------------

    const GMAIL_REMOVE = '.gmail_quote, .gmail_attr, .gmail_extra, blockquote[type="cite"], .moz-cite-prefix, .yahoo_quoted, .a6S, .adL, .h5, .adm, .ajR, .ajT, .yj6qo';
    // The message body as drawn: hidden parts (preheaders), quoted
    // history, tracking pixels and layout tables left out.
    const emailBody = (live) => {
      const copy = (node) => {
        if (node.nodeType === Node.TEXT_NODE) return unseenText(node) ? null : document.createTextNode(node.textContent);
        if (node.nodeType !== Node.ELEMENT_NODE) return null;
        const el = node;
        if (SKIP.has(el.tagName) || el.matches(GMAIL_REMOVE) || hidden(el)) return null;
        if (el.tagName === 'IMG') {
          const r = el.getBoundingClientRect();
          const src = imageSource(el.currentSrc || el.src);
          if (r.width <= 2 || r.height <= 2 || !src) return null;
          const img = document.createElement('img');
          img.setAttribute('src', src);
          img.setAttribute('alt', imageName(el));
          return img;
        }
        const out = document.createElement(el.tagName === 'FONT' || el.tagName === 'CENTER' ? 'span' : el.tagName.toLowerCase());
        for (const name of ['href', 'colspan', 'rowspan']) if (el.hasAttribute(name)) out.setAttribute(name, name === 'href' ? el.href : el.getAttribute(name));
        for (const child of el.childNodes) {
          const c = copy(child);
          if (c) out.appendChild(c);
        }
        return out;
      };
      const body = copy(live) || document.createElement('div');
      // Layout tables (newsletters are built of them) become their cells.
      const tables = [...body.querySelectorAll('table')].reverse();
      for (const t of tables) {
        const cells = [...t.querySelectorAll('td, th')];
        const rows = [...t.querySelectorAll('tr')];
        const data = t.querySelector('th') || (rows.length >= 2 && Math.max(...rows.map((r) => r.children.length)) >= 2 && cells.every((c) => !c.querySelector('table, p, div, img, h1, h2, h3, ul, ol')));
        if (data) continue;
        const holder = document.createElement('div');
        for (const c of cells) {
          if (c.closest('table') !== t) continue;
          const d = document.createElement('div');
          while (c.firstChild) d.appendChild(c.firstChild);
          holder.appendChild(d);
        }
        t.replaceWith(holder);
      }
      return body.innerHTML;
    };
    const person = (el) => {
      if (!el) return '';
      const name = (el.getAttribute('name') || el.textContent || '').trim();
      const email = (el.getAttribute('email') || '').trim();
      return email && email !== name ? `${name} <${email}>` : name;
    };
    const isoDate = (text) => {
      const d = new Date(text);
      return isNaN(d) ? '' : `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
    };
    const gmailThread = () => {
      const subject = document.querySelector('h2.hP');
      const items = [...document.querySelectorAll('[role="list"] > [role="listitem"]')].filter((i) => !hidden(i));
      if (!subject || !items.length) return null;
      const messages = [];
      for (const item of items) {
        const open = item.querySelector('.adn.ads');
        const closed = item.querySelector('.adf.ads');
        const holder = open || closed;
        if (!holder) {
          const more = (item.innerText || '').trim();
          if (/^\d+$/.test(more)) messages.push({ more: +more });
          continue;
        }
        const from = person(holder.querySelector('.gD'));
        const dateEl = holder.querySelector('.g3');
        const date = dateEl ? (dateEl.getAttribute('title') || dateEl.textContent).trim() : '';
        const to = [...holder.querySelectorAll('.hb [email], .g2[email]')].map(person).filter((p, i, all) => p && all.indexOf(p) === i);
        if (open) {
          const live = open.querySelector('.a3s');
          const attachments = [...open.querySelectorAll('.aV3')].map((a) => a.textContent.trim()).filter(Boolean);
          messages.push({ from, to, date, body: live ? emailBody(live) : '', attachments });
        } else {
          const preview = holder.querySelector('.iA, .snippet') || holder.querySelectorAll('tr')[1];
          messages.push({ from, to, date, preview: preview ? preview.textContent.trim() : '' });
        }
      }
      const real = messages.filter((m) => !m.more);
      if (!real.length) return null;
      const one = real.length === 1 && !messages.some((m) => m.more);
      const html = [];
      for (const m of messages) {
        if (m.more) {
          html.push(`<p><em>${m.more} more messages, collapsed in Gmail</em></p>`);
          continue;
        }
        const name = m.from.replace(/\s*<[^>]*>$/, '');
        if (!one) html.push(`<h2>${escapeHtml(name)}${m.date ? ` · ${escapeHtml(m.date)}` : ''}</h2>`);
        const head = [`<strong>From:</strong> ${escapeHtml(m.from)}`];
        if (m.to.length) head.push(`<strong>To:</strong> ${escapeHtml(m.to.join(', '))}`);
        if (one && m.date) head.push(`<strong>Date:</strong> ${escapeHtml(m.date)}`);
        html.push(`<p>${head.join('<br>')}</p>`);
        if (m.preview !== undefined) html.push(`<p><em>${escapeHtml(m.preview)}</em></p>`);
        if (m.body) html.push(m.body);
        if (m.attachments && m.attachments.length) html.push(`<p><strong>Attachments:</strong> ${m.attachments.map(escapeHtml).join(', ')}</p>`);
      }
      const first = real[0];
      const firstName = first.from.replace(/\s*<[^>]*>$/, '');
      const count = real.length + messages.filter((m) => m.more).reduce((n, m) => n + m.more, 0);
      return {
        content: html.join('\n'),
        title: subject.textContent.trim(),
        author: firstName,
        published: isoDate(first.date),
        site: 'Gmail',
        description: count === 1 ? `Email from ${firstName}` : `Email thread from ${firstName}, ${count} messages`,
        method: 'gmail',
      };
    };
    const gmailList = () => {
      const rows = [...document.querySelectorAll('tr.zA')].filter((r) => !hidden(r));
      if (!rows.length) return null;
      const body = rows.map((r) => {
        const senders = [...r.querySelectorAll('.yX [email], .yW [email]')].map((s) => (s.getAttribute('name') || s.textContent).trim()).filter((s, i, all) => s && all.indexOf(s) === i);
        const count = r.querySelector('.bx0');
        const subject = r.querySelector('.bog');
        const snippet = r.querySelector('.y2');
        const date = r.querySelector('.xW span[title], .xW [title]');
        const unread = r.classList.contains('zE');
        const subjectText = escapeHtml(subject ? subject.textContent.trim() : '');
        const snippetText = snippet ? escapeHtml(snippet.textContent.replace(/^\s*-\s*/, '').trim()) : '';
        return `<tr><td>${escapeHtml(senders.join(', '))}${count ? ` (${escapeHtml(count.textContent.trim())})` : ''}</td><td>${unread ? `<strong>${subjectText}</strong>` : subjectText}${snippetText ? ` — ${snippetText}` : ''}</td><td>${escapeHtml(date ? date.getAttribute('title') : '')}</td></tr>`;
      });
      const heading = (document.title || '').replace(/\s*-\s*[^-]*@[^-]*-\s*Gmail$/, '').trim();
      return {
        content: `<table><thead><tr><th>From</th><th>Subject</th><th>Date</th></tr></thead><tbody>${body.join('')}</tbody></table>`,
        title: heading || 'Gmail',
        site: 'Gmail',
        description: `${rows.length} conversations in Gmail`,
        method: 'gmail',
      };
    };

    // ---- choose --------------------------------------------------------

    let selection = null;
    const chosen = window.getSelection();
    if (chosen && !chosen.isCollapsed && chosen.toString().trim()) {
      const holder = document.createElement('div');
      for (let i = 0; i < chosen.rangeCount; i++) holder.appendChild(chosen.getRangeAt(i).cloneContents());
      selection = holder.innerHTML;
    }
    const base = { author: '', published: '', site: '', description: '', domain: location.hostname, wordCount: 0, parseTime: 0, selection };
    if (!selection && location.hostname === 'mail.google.com') {
      const mail = gmailThread() || gmailList();
      if (mail) return Object.assign(base, mail, { parseTime: performance.now() - started });
    }
    // `self.__notolibraDefuddleOptions`: extra options a caller sets first
    // (scripts/learn/readings.mjs turns off content-pattern removal, which
    // can cut an article's second half as "trailing non-content"). Unset
    // in the app.
    const r = new Defuddle(document, Object.assign({ url: location.href, useAsync: false }, self.__notolibraDefuddleOptions || {})).parse();
    const result = Object.assign(base, { content: r.content || '', title: r.title || document.title || '', author: r.author || '', published: r.published || '', site: r.site || '', description: r.description || '', domain: r.domain || location.hostname, wordCount: r.wordCount || 0, parseTime: r.parseTime || 0, method: r.extractorType ? `defuddle:${r.extractorType}` : 'defuddle' });
    // `self.__notolibraDefuddleOnly`: a caller reading articles only
    // (scripts/learn/readings.mjs) takes Defuddle's reading as it is. Unset
    // in the app.
    if (selection || r.extractorType || self.__notolibraDefuddleOnly) return result;
    // How much of what Defuddle kept is prose: paragraphs and items of a
    // dozen words or more. Little prose: the page as drawn reads better.
    const kept = new DOMParser().parseFromString(`<body>${r.content || ''}</body>`, 'text/html').body;
    const total = words(kept.textContent || '');
    let prose = 0;
    for (const p of kept.querySelectorAll('p, li, blockquote, dd')) {
      if (p.querySelector('p, li')) continue;
      const n = words(p.textContent || '');
      if (n >= 12) prose += n;
    }
    result.method += ` (prose ${total ? (prose / total).toFixed(2) : 0})`;
    if (total >= 60 && prose / total >= 0.4) return result;
    // An article on the page (a repository's README among its files).
    for (const article of document.querySelectorAll('article')) {
      if (hidden(article)) continue;
      let n = 0;
      for (const p of article.querySelectorAll('p, li')) if (!p.querySelector('p, li') && words(p.textContent || '') >= 12) n += words(p.textContent || '');
      if (n >= 250) {
        result.method += ' (article)';
        return result;
      }
    }
    let drawn = '';
    try {
      drawn = asDrawn();
    } catch (error) {
      result.asDrawn = String(error && error.message);
      return result;
    }
    const drawnWords = words(new DOMParser().parseFromString(`<body>${drawn}</body>`, 'text/html').body.textContent || '');
    // Much less than Defuddle kept: the page isn't drawn as its DOM says
    // (a canvas, closed shadow roots); Defuddle's reading is safer.
    if (drawnWords < total * 0.35) {
      result.method += ` (drawn ${drawnWords} of ${total} words)`;
      return result;
    }
    return Object.assign(result, { content: drawn, method: `as-drawn${result.method.slice(8)}`, parseTime: performance.now() - started });
  } catch (error) {
    return { error: String((error && (error.stack || error.message)) || error) };
  }
})()
