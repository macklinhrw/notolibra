// Notolibra's driver for PDF.js's core (pdf.worker.mjs, loaded as a classic
// script that leaves its internals on `globalThis.__pdfjsCore`). It runs in
// QuickJS on a background thread (crates/app/src/pdf/model.rs) and answers
// what the native PDF pane needs of the document model: text items exactly
// as the Electron app's PDF.js text layer gets them (so source links'
// `selection=` tuples mean the same thing in both apps), the outline, page
// labels, link annotations and destinations. Pages are drawn natively.
//
// The host provides `__host.binary(kind, filename)` -> Uint8Array | null for
// CMaps and the two standard fonts PDF.js loads itself.
globalThis.notolibraPdf = (() => {
  const { LocalPdfManager, WorkerTask, setVerbosityLevel } = globalThis.__pdfjsCore;
  setVerbosityLevel(globalThis.__verbosity ?? 0);
  const handler = {
    sendWithPromise(name, data) {
      if (name === 'FetchBinaryData') {
        const bytes = __host.binary(data.kind, data.filename);
        return bytes ? Promise.resolve(bytes) : Promise.reject(new Error(`Missing ${data.filename}`));
      }
      return Promise.reject(new Error(`Unsupported request ${name}`));
    },
    send() {},
    on() {},
    sendWithStream() { throw new Error('Streams are not supported'); },
  };
  let manager = null;
  const isRef = value => value !== null && typeof value === 'object' && Number.isInteger(value.num) && Number.isInteger(value.gen);

  // The options the Electron app's `getDocument` gives a browser worker
  // (src/pdf/engine.ts): errors ignored, system fonts for the standard 14
  // (their metrics shape text items), no font extra properties.
  async function open(bytes) {
    manager = new LocalPdfManager({
      source: bytes, docId: 'd0', enableXfa: false, handler, password: undefined, docBaseUrl: null,
      evaluatorOptions: {
        maxImageSize: -1, disableFontFace: false, ignoreErrors: true, isOffscreenCanvasSupported: false,
        isImageDecoderSupported: false, canvasMaxAreaInBytes: -1, fontExtraProperties: false, useSystemFonts: true,
        useWasm: false, useWorkerFetch: false, cMapUrl: null, cMapPacked: true, iccUrl: null,
        standardFontDataUrl: null, wasmUrl: null, hasGPU: false,
      },
    });
    try {
      await manager.initDocument(false);
    } catch (error) {
      if (error?.name === 'PasswordException') throw error;
      await manager.initDocument(true);
    }
    const pages = await manager.ensureDoc('numPages');
    let labels = null;
    try { labels = await manager.ensureCatalog('pageLabels'); } catch { labels = null; }
    return JSON.stringify({ pages, labels });
  }

  // Text items as `[str, dir, a, b, c, d, e, f, width, height, hasEOL, fontName]`,
  // in PDF.js order (marked-content entries skipped, as the text layer does).
  async function text(index) {
    const page = await manager.getPage(index);
    const items = [];
    const styles = {};
    const sink = {
      desiredSize: Infinity,
      ready: Promise.resolve(),
      enqueue(chunk) {
        for (const item of chunk.items) {
          if (item.str === undefined) continue;
          const t = item.transform;
          items.push([item.str, item.dir, t[0], t[1], t[2], t[3], t[4], t[5], item.width, item.height, item.hasEOL, item.fontName]);
        }
        Object.assign(styles, chunk.styles);
      },
      close() {},
      error(reason) { throw reason; },
    };
    const task = new WorkerTask(`TextContent: page ${index}`);
    await page.extractTextContent({ handler, task, sink, includeMarkedContent: true, disableNormalization: true });
    return JSON.stringify({ view: page.view, rotate: page.rotate, items, styles });
  }

  // `explicitDest` and its page, as PDFLinkService.goToDestination resolves them.
  async function resolve(dest) {
    let explicit = dest;
    if (typeof dest === 'string') {
      explicit = await manager.ensureCatalog('getDestination', [dest]);
    }
    if (!Array.isArray(explicit) || explicit.length < 2) return null;
    const [target] = explicit;
    let page = null;
    if (isRef(target)) {
      try { page = (await manager.ensureCatalog('getPageIndex', [target])) + 1; } catch { page = null; }
    } else if (Number.isInteger(target)) {
      page = target + 1;
    }
    if (!page) return null;
    const kind = explicit[1]?.name ?? null;
    const args = explicit.slice(2).map(value => (typeof value === 'number' ? value : null));
    return { page, kind, args };
  }

  async function outline() {
    const root = await manager.ensureCatalog('documentOutline');
    if (!root) return JSON.stringify([]);
    const convert = async items => {
      const out = [];
      for (const item of items) {
        out.push({ title: item.title, bold: !!item.bold, italic: !!item.italic, dest: item.dest ? await resolve(item.dest) : null, url: item.url ?? null, items: await convert(item.items ?? []) });
      }
      return out;
    };
    return JSON.stringify(await convert(root));
  }

  // Link annotations: their rectangle (PDF user space), URL, destination or
  // named action.
  async function links(index) {
    const page = await manager.getPage(index);
    const annotations = await page._parsedAnnotations;
    const out = [];
    for (const annotation of annotations) {
      const data = annotation.data;
      if (data.annotationType !== 2 || !data.rect) continue;
      out.push({ rect: Array.from(data.rect), url: data.url ?? null, dest: data.dest ? await resolve(data.dest) : null, action: data.action ?? null, quadPoints: data.quadPoints ? Array.from(data.quadPoints) : null });
    }
    return JSON.stringify(out);
  }

  // Drops PDF.js's per-page and font caches (`PDFDocument.cleanup`).
  async function cleanup() {
    await manager.cleanup(true);
    return 'null';
  }

  return { open, text, outline, links, cleanup };
})();
