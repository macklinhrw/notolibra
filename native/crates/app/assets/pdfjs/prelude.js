// Minimal web APIs PDF.js's core reaches for text extraction, for a bare JS engine.
(() => {
  const g = globalThis;
  class TextDecoderShim {
    constructor(label = 'utf-8', options = {}) { this.encoding = String(label).toLowerCase().replace(/^utf8$/, 'utf-8'); this.fatal = !!options.fatal; this.ignoreBOM = !!options.ignoreBOM; }
    decode(input) {
      if (input === undefined) return '';
      const bytes = input instanceof Uint8Array ? input : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : new Uint8Array(input);
      let out = '', i = 0;
      const push = code => { out += code > 0xffff ? String.fromCharCode(0xd800 + ((code - 0x10000) >> 10), 0xdc00 + ((code - 0x10000) & 0x3ff)) : String.fromCharCode(code); };
      if (this.encoding === 'utf-16be' || this.encoding === 'utf-16le') {
        const be = this.encoding === 'utf-16be';
        if (!this.ignoreBOM && bytes.length >= 2 && ((be && bytes[0] === 0xfe && bytes[1] === 0xff) || (!be && bytes[0] === 0xff && bytes[1] === 0xfe))) i = 2;
        for (; i + 1 < bytes.length; i += 2) out += String.fromCharCode(be ? (bytes[i] << 8) | bytes[i + 1] : bytes[i] | (bytes[i + 1] << 8));
        return out;
      }
      if (this.encoding !== 'utf-8') { for (; i < bytes.length; i++) out += String.fromCharCode(bytes[i]); return out; }
      if (!this.ignoreBOM && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) i = 3;
      while (i < bytes.length) {
        const b = bytes[i];
        let need = 0, code = 0;
        if (b < 0x80) { code = b; } else if (b >= 0xc2 && b < 0xe0) { need = 1; code = b & 0x1f; } else if (b >= 0xe0 && b < 0xf0) { need = 2; code = b & 0x0f; } else if (b >= 0xf0 && b < 0xf5) { need = 3; code = b & 0x07; }
        else { if (this.fatal) throw new TypeError('invalid utf-8'); push(0xfffd); i++; continue; }
        let ok = i + need < bytes.length + (need ? 0 : 1) && i + need <= bytes.length - 1 + 1;
        for (let k = 1; ok && k <= need; k++) { const c = bytes[i + k]; if (c === undefined || (c & 0xc0) !== 0x80) ok = false; else code = (code << 6) | (c & 0x3f); }
        if (!ok) { if (this.fatal) throw new TypeError('invalid utf-8'); push(0xfffd); i++; continue; }
        push(code); i += need + 1;
      }
      return out;
    }
  }
  class TextEncoderShim {
    get encoding() { return 'utf-8'; }
    encode(text = '') {
      const out = [];
      for (let i = 0; i < text.length; i++) {
        let c = text.charCodeAt(i);
        if (c >= 0xd800 && c < 0xdc00 && i + 1 < text.length) { const d = text.charCodeAt(i + 1); if (d >= 0xdc00 && d < 0xe000) { c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00); i++; } }
        if (c < 0x80) out.push(c); else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
        else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
        else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      }
      return new Uint8Array(out);
    }
  }
  g.TextDecoder ??= TextDecoderShim;
  g.TextEncoder ??= TextEncoderShim;
  // Timers run as soon as the job queue drains; text extraction never waits on time.
  if (typeof g.setTimeout !== 'function') {
    let next = 1; const live = new Set();
    g.setTimeout = (fn, _ms, ...args) => { const id = next++; live.add(id); Promise.resolve().then(() => { if (live.delete(id)) fn(...args); }); return id; };
    g.clearTimeout = id => { live.delete(id); };
  }
  g.queueMicrotask ??= fn => { Promise.resolve().then(fn); };
  g.crypto ??= { getRandomValues(buffer) { for (let i = 0; i < buffer.length; i++) buffer[i] = (Math.random() * 256) | 0; return buffer; } };
  g.self ??= g;
  // `URL`, as far as PDF.js's link handling uses it (`URL.parse`,
  // `protocol`, `href`, `hash`): absolute URLs, special schemes normalized
  // as browsers normalize them (lower-case scheme and host, `/` path).
  if (typeof g.URL !== 'function') {
    class URLShim {
      constructor(url, base) {
        const parsed = URLShim.#parse(String(url), base === undefined ? undefined : String(base));
        if (!parsed) throw new TypeError('Invalid URL');
        Object.assign(this, parsed);
      }
      static #parse(url, base) {
        url = url.trim();
        const scheme = /^([a-zA-Z][a-zA-Z0-9+.-]*):/.exec(url);
        if (!scheme) {
          if (base === undefined) return null;
          const b = URLShim.#parse(base);
          if (!b || !b.host) return null;
          if (url.startsWith('//')) return URLShim.#parse(b.protocol + url);
          const path = url.startsWith('/') ? url : b.pathname.replace(/[^/]*$/, '') + url;
          return URLShim.#parse(`${b.protocol}//${b.host}${path}`);
        }
        const protocol = scheme[1].toLowerCase() + ':';
        let rest = url.slice(scheme[0].length);
        let hash = '';
        const at = rest.indexOf('#');
        if (at >= 0) { hash = rest.slice(at); rest = rest.slice(0, at); }
        const special = ['http:', 'https:', 'ftp:', 'ws:', 'wss:', 'file:'].includes(protocol);
        if (special) {
          const m = /^[/\\]*([^/\\?]*)(.*)$/.exec(rest);
          const host = m[1].toLowerCase();
          if (!host && protocol !== 'file:') return null;
          let tail = m[2] || '';
          if (!tail.startsWith('/') && !tail.startsWith('?')) tail = '/' + tail;
          if (tail.startsWith('?')) tail = '/' + tail;
          const q = tail.indexOf('?');
          const pathname = q >= 0 ? tail.slice(0, q) : tail;
          const search = q >= 0 ? tail.slice(q) : '';
          return { protocol, host, hostname: host.replace(/:\d+$/, ''), pathname, search, hashValue: hash };
        }
        return { protocol, host: '', hostname: '', pathname: rest, search: '', hashValue: hash };
      }
      static parse(url, base) {
        try { return new URLShim(url, base); } catch { return null; }
      }
      static canParse(url, base) { return URLShim.parse(url, base) !== null; }
      get hash() { return this.hashValue; }
      set hash(value) { value = String(value); this.hashValue = value ? (value.startsWith('#') ? value : '#' + value) : ''; }
      get origin() { return this.host ? `${this.protocol}//${this.host}` : 'null'; }
      get href() {
        const authority = this.host || this.protocol === 'file:' ? `//${this.host}` : '';
        return `${this.protocol}${authority}${this.pathname}${this.search}${this.hashValue}`;
      }
      toString() { return this.href; }
      toJSON() { return this.href; }
    }
    g.URL = URLShim;
  }
})();
Math.sumPrecise ??= values => { let sum = 0, c = 0; for (const v of values) { const t = sum + v; c += Math.abs(sum) >= Math.abs(v) ? (sum - t) + v : (v - t) + sum; sum = t; } return sum + c; };
