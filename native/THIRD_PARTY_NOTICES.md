# Third-party notices: native app

The native app (`native/`) is built from Rust crates, code ported from open-source JavaScript, bundled fonts and assets, and resources it downloads at run time. This file records what each comes from and under which licence, for the product decision that Notolibra is closed source. The Electron app's notices are in `../THIRD_PARTY_NOTICES.md`.

**Before packaging,** generate the complete crate list with each licence's text (for example with `cargo about generate`), and include Chromium's credits, generated for NotolibraEngine (below). CEF, the browser until October 18, 2026, no longer ships, so its `credits.html` and the `cef` crate are gone from this list. This file is the summary and the record of ports; it is not that list.

## Crates

On October 17, 2026, `cargo metadata` lists 903 third-party crates. Almost all are MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, CC0 or Unlicense, or offer one of those.

These need attention:

| Crate | Licence | Use |
| --- | --- | --- |
| `adblock` 0.13.3 (Brave) | MPL-2.0 | Ad blocking, unmodified. MPL-2.0 is file-level copyleft: if its files are modified, those files' source must be offered. Its notice ships with the app. |
| `option-ext`, `dwrote`, `cbindgen` | MPL-2.0 | Unmodified, as dependencies (`cbindgen` builds only). |
| Stylo 0.22 (`stylo`, `stylo_traits`, `stylo_dom`, `stylo_atoms`, `stylo_derive`, `stylo_static_prefs`), `selectors` 0.41, `cssparser` 0.38, `to_shmem`, `app_units`, `dtoa-short`, `uluru` | MPL-2.0 | Servo's CSS engine, through Blitz, for the EPUB reader (`crates/epub_engine`). Unmodified; the same file-level terms as `adblock`. `stylo_taffy` is MIT OR Apache-2.0 OR MPL-2.0, used under MIT. |
| `self_cell` | Apache-2.0 OR GPL-2.0-only | Used under Apache-2.0. |
| `r-efi` | MIT OR Apache-2.0 OR LGPL-2.1-or-later | Used under MIT. |
| `libbz2-rs-sys` | bzip2-1.0.6 | Permissive (bzip2's BSD-style licence). |
| `webpki-roots` | CDLA-Permissive-2.0 | Root certificates for `ureq`. |

Direct dependencies of note:

| Crate | Licence |
| --- | --- |
| `gpui-kit` 0.7.3 (gpui-pre, GPUI Fast, gpui-component) | Apache-2.0 |
| `tree-sitter`, `tree-sitter-highlight` and the 18 grammars | MIT |
| `rquickjs` 0.14 (QuickJS) | MIT |
| `image`, `ropey`, `regex`, `fancy-regex`, `chrono`, `ureq`, `serde`, `sha2`, `getrandom`, `libc`, `ruzstd` | MIT and/or Apache-2.0 |
| `objc2` crates | MIT, or Zlib OR Apache-2.0 OR MIT |
| `aho-corasick` (direct in `vault_ops` and `vault_index`; already `regex`'s) | Unlicense OR MIT |
| `notify` 8.2 (the vault index's file watcher; already gpui-component's), with `fsevent-sys` 4.1 (FSEvents), `notify-types` 2.1, `walkdir` 2.5 | CC0-1.0; MIT; MIT OR Apache-2.0; Unlicense OR MIT |
| `rusqlite` 0.40 with its bundled SQLite (the vault index's cache and the browser data store) | MIT; SQLite is public domain |
| `lz4_flex` 0.14 (the vault index's cache rows; Firefox session files) | MIT |
| `unicode-linebreak`, `unicode-segmentation`, `unicode-normalization` | Apache-2.0, MIT OR Apache-2.0, with Unicode-3.0 data |
| Blitz 0.3.0-beta.4 (`blitz-dom`, `blitz-html`, `blitz-traits`, `blitz-paint`; DioxusLabs), `anyrender` 0.14, `anyrender_vello_cpu` 0.18, `anyrender_svg`, `vello_cpu` 0.3, `parley` and `fontique` 0.12, `html5ever` 0.40, `skrifa` 0.44, `harfrust`, `kurbo`, `peniko`, `usvg`, `wuff`: the EPUB reader's layout and painting | MIT and/or Apache-2.0 (`taffy`, `harfrust`, `wuff`: MIT; `icu_*`: Unicode-3.0; `tiny-skia`: BSD-3-Clause) |
| `roxmltree`, `flate2`, `sha1`, `url`, `base64` (the EPUB crates) | MIT OR Apache-2.0 |
| `icu_segmenter` 2.3 (words for hyphenation) | Unicode-3.0 |
| `streaming-iterator` 0.1 (tree-sitter query captures, `crates/code_syntax`) | MIT OR Apache-2.0 |
| `quick-xml` 0.41 (feeds and OPML, `crates/feeds`), `html5ever` 0.27 with `markup5ever_rcdom` 0.3 (article HTML; the versions already in the tree) | MIT; MIT OR Apache-2.0 |
| `encoding_rs` 0.8 (a feed's declared charset) | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| `coremidi` 0.9.2 and `coremidi-sys` 3.2 (the Piano applet's MIDI input, `crates/piano`) | MIT |
| `fsrs` (fsrs-rs, Open Spaced Repetition; FSRS-7 scheduling for the Learn applet, `crates/learn`), from GitHub at `3be7d2af54fd186fc6a5cbb4e8c393bc9c19ca4e` (main, October 28, 2026; FSRS-7 isn't released on crates.io), unmodified; with `ndarray` 0.17, `rayon`, `rand` 0.9, `rand_distr` 0.5, `wide` 0.7, `snafu` 0.9, `itertools` 0.15, `bytemuck` | BSD-3-Clause (`fsrs`); MIT and/or Apache-2.0, `bytemuck` Zlib OR Apache-2.0 OR MIT |
| `wasmtime` 50 with Cranelift (runs the bundle's pdn engine in `crates/tts`'s comparison tests and benchmark only, feature `pdn-wasm`; not in the app) | Apache-2.0 WITH LLVM-exception |
| `cpal` 0.18 (read-aloud audio output, `crates/tts`) | Apache-2.0 |
| Merman 0.9.2 (`merman`, `merman-core`, `merman-render`, `dugong`, `dugong-graphlib`, `manatee`, `roughr-merman`; Mermaid diagrams, `crates/diagrams`) | MIT OR Apache-2.0 (`merman-unicode-linebreak`: Apache-2.0). Built without its ELK layout (`merman-elk-layered` is EPL-2.0) and math labels (OFL font data), so neither ships |
| tiny-skia 0.11.4 (`tiny-skia`, `tiny-skia-path`; the version resvg brings): Learn's explainer figures, for what gpui can't paint (gradients, hatching, clips, shadows, pictures; `crates/applets/chat/src/learn/explainer/sprite.rs`) | BSD-3-Clause |
| `blitz-dom` and `parley`, vendored with patches (`vendor/blitz-dom`, `vendor/parley`; vendor/README.md): hyphenation, small-caps synthesis, `text-wrap: pretty`, Chromium's generic font families. The modified files are marked "Notolibra patch" | MIT OR Apache-2.0 |

## Vendored libraries

| Library | Licence | Use |
| --- | --- | --- |
| Ghostty's libghostty-vt, upstream `15ff186f65ca0bdbd1fa397ab03908d59de16463` (Mitchell Hashimoto and Ghostty contributors), with its bundled simdutf (MIT OR Apache-2.0), Highway (Apache-2.0 OR BSD-3-Clause) and Wuffs (Apache-2.0 OR MIT) | MIT | The Terminal applet's emulator (`crates/terminal_core`), as T3 Code uses it. Built unmodified by `scripts/build-libghostty-vt.sh` and vendored prebuilt in `vendor/libghostty-vt/` (static library, headers, `LICENSE`, `VERSION`); its MIT notice ships with the app. Replaced `alacritty_terminal` 0.26 (Apache-2.0) and its PTY crates on October 22, 2026. |
| Verovio 6.5, upstream `892306fe3a939703adb6ba2a990b5cfd538e3dae` (RISM Digital Center and Verovio contributors; sheet music, `crates/score`, docs/sheet-music.md), with its bundled pugixml (MIT), jsonxx (MIT), libmei (MIT), miniz-cpp (MIT), tuning-library (MIT), humlib and midifile (Craig Stuart Sapp; BSD-2-Clause) and Michael Barr's CRC code (public domain) | LGPL-3.0-or-later | Built unmodified by `scripts/build-verovio.sh` as its own shared library, `libverovio.dylib`, in the app's Frameworks folder; the app loads it at run time (`libloading`, ISC) and calls only its C API, so it can be replaced. Offer Verovio's source (the pinned revision) with the app and ship its licence (`vendor/verovio/LICENSE` and `COPYING`). Its music fonts, Bravura and Leipzig, ship as glyph outlines in `Contents/Resources/verovio` under the SIL Open Font License 1.1 (`vendor/verovio/FONTS.md`). |

## NotolibraEngine (our Chromium build)

`NotolibraEngine.framework`, packaged into the app's Frameworks folder from the engine repository (`~/chromium/src/notolibra`, private; `native/README.md`, Browser engine), is Chromium 156.0.8078.36 with our own code and a short series of patches.

| Part | Licence | Notes |
| --- | --- | --- |
| Chromium (`//base`, `//content`, Blink, V8, Skia, ANGLE, Viz and their third-party code) | BSD-3-Clause for Chromium's own code; its third-party components under their own licences | Generate the full notice with Chromium's tool in the engine checkout, `python3 tools/licenses/licenses.py credits --gn-out-dir out/Official --target-os mac credits.html`, and ship it with the app. |
| FFmpeg (`libffmpeg.dylib`) | LGPL-2.1-or-later | Built as its own shared library, without its H.264 and AAC decoders; two of its configuration files are modified (`patches/ffmpeg-no-h264-aac-decoders/`). Offer the modified FFmpeg's source with the app. |
| The engine's own code (`engine/`, `api/ne_engine.h`) and patch hunks | Proprietary (Notolibra) | Patterns follow Chromium's `content_shell` (helper main, download delegate, network context paths), BSD-3-Clause, written fresh; no CEF code is copied. |
| `crates/engine_sys` | Proprietary (Notolibra) | Bindings to `ne_engine.h`. |

H.264, AAC and HEVC are decoded by macOS (VideoToolbox, AudioToolbox); the codec licensing question is open (docs/research/browser-engine/plan.md §3.7).

## Code ported from JavaScript

The ports keep the originals' behaviour, checked against them with golden tests. Each is a derivative work under its original licence; the notice must ship with the app.

| Port | Original | Licence |
| --- | --- | --- |
| `crates/markdown` | `@lezer/markdown` (Marijn Haverbeke and others) | MIT |
| `crates/editor_core` | `@codemirror/state`, `@codemirror/commands` (history), `@codemirror/autocomplete` (snippets), `@codemirror/language` (bracket matching) and `@codemirror/lang-markdown` commands | MIT |
| `crates/math` | KaTeX 0.18.7 | MIT |
| `crates/math` (mhchem) | KaTeX's mhchem extension (Martin Hensel) | Apache-2.0 |
| `note_model::natural_dates` | chrono-node 2.10.1 (Wanasit Tanakitrungruang) | MIT |
| `note_model::yaml` | `yaml` 2.9.1 (Eemeli Aro) | ISC |
| `editor/source_highlight.rs` colours | One Dark highlight style (`@codemirror/theme-one-dark`) | MIT |
| `crates/epub` (`cfi`, `package`, `progress`, the font deobfuscation in `archive`), `epub_engine::geometry` and the visible-range and pagination rules in `epub_engine::chapter` | foliate-js revision `78914aef4466eb960965702401634c2cb348e9b1` (`epubcfi.js`, `epub.js`, `progress.js`, `paginator.js`, `view.js`), Copyright (c) 2022 John Factotum; the Electron app's copy and notice are in `src/epub/vendor/` | MIT |
| `vendor/parley/src/layout/pretty.rs` (`text-wrap: pretty`) | Blink's `ScoreLineBreaker` and `LineBreakCandidateContext` (`third_party/blink/renderer/core/layout/inline`), Copyright The Chromium Authors | BSD-3-Clause |
| `epub_engine::hyphenate` rules, `vendor/blitz-dom/src/small_caps.rs` | Blink's `Hyphenation`, `HyphenationCF` and `ShapingLineBreaker::Hyphenate` limits, and `SmallCapsIterator`'s synthesis, Copyright The Chromium Authors (behaviour, constants) | BSD-3-Clause |
| `epub_engine::sanitize` element allow-lists | DOMPurify 3.4.15 (Cure53 and contributors), lists only | Apache-2.0 (DOMPurify is MPL-2.0 OR Apache-2.0) |
| `crates/code_model`, `crates/code_lsp`, `crates/code_syntax`, `crates/app/src/code` | The Electron app's Code applet (`src/code`, `electron/code`), itself Tessera, Macklin's own editor; no third-party code. Its find bar's behaviour follows VS Code's, reimplemented. | Notolibra's own |
| `terminal_core::input` key and mouse encodings | xterm.js's `Keyboard.ts` and `WebLinksAddon` link pattern (behaviour and escape sequences), and its default ANSI palette (Tango) | MIT |
| `canvas_core::freehand` | perfect-freehand 1.2.3 (Steve Ruiz) | MIT |
| `chat_model::streaming` (`ready_len`) | T3 Code's `splitBufferedAssistantText` (`apps/server/src/orchestration-v2/assistantStreaming.ts`, upstream `1c8e79e`), Copyright (c) 2026 T3 Tools Inc. | MIT |
| `feeds::turndown` | Turndown 7.2.4 (Dom Christie), with collapse-whitespace (Luc Thevenard) as Turndown embeds it | MIT |
| `feeds::sanitize` element and attribute rules | DOMPurify 3.4.15 (Cure53 and contributors), lists and rules only | Apache-2.0 (DOMPurify is MPL-2.0 OR Apache-2.0) |
| `feeds::parse`, `feeds::subscriptions`, `feeds::service`, `piano::model` | The Electron app's Feeds and Piano applets (`src/feeds`, `electron/feeds.ts`, `src/piano`); fast-xml-parser's text rules are reproduced, not its code | Notolibra's own |
| `canvas_core::fractional` | fractional-indexing 4.0.0 (David Greenspan's algorithm, Rocicorp) | CC0-1.0 |
| `ad_block.rs` scriptlet conversion | uBlock Origin's resource format, read with QuickJS at run time (no uBlock Origin code is shipped) | GPL-3.0 code stays downloaded, not bundled |
| `tts::native` (the engine) | The release ONNX graph `paradee_v2g.onnx` (mesmer.tools), its semantics reimplemented and checked against the pdn engine's renders; no pdn code (docs/research/paradee-engine.md) | Apache-2.0 |
| `tts::phonemes` (misaki-lite), `tts::engine` (pdn's loader, tests only), `tts::text` (sentences, tokenizer) | The paradee-web-v2 bundle's `frontend/misaki_lite.mjs` (itself a port of hexgrad's misaki 0.9 `en.py`), `engine/pdn.mjs`, `paradee.mjs` and `frontend/tokenizer.mjs` (mesmer.tools), downloaded October 23, 2026 (`crates/tts/assets/README.md`). eSpeak NG (GPL-3.0), misaki's fallback, is not used | Apache-2.0 |

## Bundled fonts and assets

| Asset | Licence |
| --- | --- |
| Inter (Regular, Italic, Medium, SemiBold, SemiBold Italic), `crates/app/assets/fonts` | SIL OFL 1.1 |
| KaTeX fonts (20 TTFs), `crates/math/fonts` | SIL OFL 1.1 |
| Shantell Sans 5.3.0 (Medium, Medium Italic, Bold, Bold Italic; Fontsource latin) and Inter Medium Italic, the Electron app's WOFF2 files decompressed to TrueType, `crates/canvas_core/fonts` (notices beside them) | SIL OFL 1.1 |
| Lucide icons (through `gpui-kit-assets`) | ISC |
| The chat's provider marks (OpenAI's for Codex, Claude's spark), `crates/app/src/chat/model_picker.rs`: SVG paths from T3 Code's `apps/web/src/components/Icons.tsx` (upstream 5cc99e1), as the Electron chat draws them. The marks are their owners' trademarks, shown to name the agent a model belongs to. Nothing from the Claude Agent SDK is used: the Claude driver speaks the CLI's protocol from observed traffic (docs/native-chat.md, D3) | MIT (T3 Code) |
| Dark Reader 4.9.133 (`darkreader` npm package's API build, and the extension's `dynamic-theme-fixes.config`, `detector-hints.config` and `dark-sites.config` from tag `v4.9.133`), unmodified, `crates/app/assets/darkreader` (provenance and hashes in its README.md); embedded in the app and its helper and run in web pages for dark mode. Copyright 2026 Dark Reader Ltd. Its MIT notice (`assets/darkreader/LICENSE`) ships with the app | MIT |
| Defuddle 0.19.5 (`defuddle` npm package's core browser bundle), unmodified, `crates/app/assets/defuddle` (provenance and hashes in its README.md); embedded in the app and run in a web page's isolated world when it is saved as a note. Copyright (c) 2025 Steph Ango (@kepano). Its MIT notice (`assets/defuddle/LICENSE`) ships with the app | MIT |
| TwitchAdSolutions `vaft` v68.5.7 (`vaft/vaft-ublock-origin.js` from ryanbr/TwitchAdSolutions at `e4dfb26`), unmodified, `crates/app/assets/twitch-ad-solutions` (provenance, review and hashes in its README.md); embedded in the app and run on twitch.tv pages by the ad blocker. Copyright (c) 2020-present TwitchAdSolutions Contributors. Its MIT notice (`assets/twitch-ad-solutions/LICENSE`) ships with the app | MIT |
| SF Mono | Not bundled: loaded at run time from the system's Terminal.app |
| PDF.js 6.3.289 (`pdfjs-dist` build 1c8020a7d, the Electron app's), `build/pdf.worker.mjs` unmodified in `crates/app/assets/pdfjs`; embedded in the app and run in the system's JavaScriptCore on macOS (QuickJS elsewhere) as the PDF pane's text, outline and link model and its text index (`src/pdf/model.rs`, `js.rs`, `textindex.rs`). Copyright Mozilla Foundation and the PDF.js contributors. Its notice (`assets/pdfjs/LICENSE`) ships with the app | Apache-2.0 |
| PDF.js's packed CMaps (`assets/pdfjs/cmaps`, 168 files): Adobe's CMap resources, Copyright 1990–2009 Adobe Systems Incorporated; their notice (`cmaps/LICENSE`) ships with the app | BSD-3-Clause |
| Foxit's Symbol and Dingbats fonts from PDF.js's `standard_fonts` (`FoxitSymbol.pfb`, `FoxitDingbats.pfb`), Copyright 2014 PDFium Authors; notice `standard_fonts/LICENSE_FOXIT` | BSD-3-Clause |
| `assets/pdfjs/prelude.js` and `driver.js` | Notolibra's own |
| Paradee v2g voice (`v2g.pdn`, 2.3 MB), `crates/tts/assets`, unmodified, embedded in the app for reading aloud (the pdn engine, `pdn.wasm` and `pdn_r.wasm`, stays in the repository for the comparison tests and is not embedded). The voice derives from Paradee-8M v1.1 by Sahil Mahendrakar (Apache-2.0), distilled from Kokoro-82M by hexgrad (Apache-2.0), whose af_heart voice it speaks; both credits must be kept. The bundle's `LICENSES.md` ships beside them | Apache-2.0 |
| misaki 0.9.4's `us_gold` and `us_silver` lexicons (hexgrad), as the bundle front-codes them, gzipped, and the model's `tokenizer.json`, `crates/tts/assets` | Apache-2.0 |
| CMUdict (cmusphinx/cmudict `74790861f652b15e4ac49015a90074ad62a27690`), the words misaki's lexicons lack, first pronunciations only (`crates/tts/assets/cmudict-extra.txt.gz`, made by `tools/cmudict_subset.py`), for names in read-aloud text. Copyright (C) 1993-2015 Carnegie Mellon University; its notice (`assets/CMUDICT-LICENSE`) ships with the app | BSD-2-Clause-style |

## Downloaded at run time (not shipped)

| Resource | Licence | Use |
| --- | --- | --- |
| EasyList, EasyPrivacy | GPL-3.0 / CC BY-SA 3.0 | Filter lists, cached in the user's Caches folder |
| uBlock Origin filter lists, scriptlets and redirect resources | GPL-3.0 | Filter lists and scriptlets, cached in the user's Caches folder |
