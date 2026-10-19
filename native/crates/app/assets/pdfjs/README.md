# PDF.js for the native PDF pane

The Electron app's PDF.js, so both apps read a PDF's text items, outline, page labels and links identically (a source link's `selection=a,b,c,d` counts PDF.js text items).

- `pdf.worker.mjs`: `pdfjs-dist` 6.3.289 (build 1c8020a7d), `build/pdf.worker.mjs`, unmodified. SHA-256 `f2870db902eaff8397442c912b69459980ac91f6f4b5ed827167b12cf7057930`. The pane's model thread (`src/pdf/model.rs`) turns its closing `export` into a global and disables its two Wasm image decoders' dynamic imports at load time; text extraction never decodes images.
- `cmaps/`: `pdfjs-dist/cmaps` (Adobe's packed CMaps, BSD-3-Clause, `cmaps/LICENSE`).
- `standard_fonts/`: the two standard fonts PDF.js loads itself with `useSystemFonts` on (Symbol, ZapfDingbats), and `LICENSE_FOXIT`.
- `LICENSE`: PDF.js's Apache-2.0 licence.
- `prelude.js`, `driver.js`: Notolibra's own. The prelude supplies what a bare JavaScript engine lacks and the worker uses (`TextDecoder`, `TextEncoder`, timers, `URL`, `crypto.getRandomValues`, `Math.sumPrecise`); the driver calls the worker's `LocalPdfManager` with the Electron app's `getDocument` options.

To update: copy the new `pdfjs-dist` files over these, update the hashes here, and run `cargo test -p notolibra-native pdf::` and the item comparison in native/README.md ("PDF pane").
