# Third-party notices

Notolibra is licensed under the GNU General Public License v3.0 or later (see `LICENSE`).
It includes or is built from the following third-party components, each under its own license.
Full license texts are beside each component or in `native/LICENSES/` (see its README).

## 1. Vendored source (`native/vendor/`)

| Component | Version | License | Copyright | Notes |
|---|---|---|---|---|
| gpui-fast, gpui-fast-macos, gpui-fast-apple | 0.1.9 | Apache-2.0 | © 2022–2025 Zed Industries, Inc.; © 2026 Longbridge | Modified: see `native/vendor/README.md` ("Notolibra patch" 1–20 / 1–8). |
| gpui-component | 0.7.3 | Apache-2.0 | © 2024–2026 Longbridge | Modified (menu metrics, input). |
| parley | 0.12.0 (`6e1143dd`) | Apache-2.0 OR MIT | © The Parley Authors | `src/layout/pretty.rs` ports Blink's ScoreLineBreaker (BSD-3-Clause, © The Chromium Authors). |
| blitz-dom | 0.3.0-beta.4 (`92b11f1b`) | MIT OR Apache-2.0 | © DioxusLabs | `assets/default.css` MPL-2.0 (Mozilla); `small_caps.rs` follows Blink (BSD-3-Clause). |
| libghostty-vt (prebuilt) | Ghostty `15ff186f` | MIT | © 2024 Mitchell Hashimoto, Ghostty contributors | Statically includes simdutf (MIT), Highway (Apache-2.0), Wuffs (Apache-2.0). Built by `native/scripts/build-libghostty-vt.sh`. |
| llama.cpp / ggml (prebuilt) | `8642541b` | MIT | © 2023–2026 The ggml authors | Built by `native/scripts/build-llama-cpp.sh`. |
| Verovio | 6.5 (`892306fe`) | LGPL-3.0-or-later | © RISM Digital Center and contributors | Loaded at run time as `libverovio.dylib`; source: https://github.com/rism-digital/verovio at the pinned commit. Glyph data: Bravura (© Steinberg Media Technologies), Leipzig — SIL OFL-1.1. |

## 2. Bundled web assets and data (`native/crates/**/assets`)

| Component | Version | License | Copyright |
|---|---|---|---|
| PDF.js (`pdf.worker.mjs`) | 6.3.289 | Apache-2.0 | © Mozilla Foundation and contributors |
| Adobe CMaps (PDF.js `cmaps/`) | — | BSD-3-Clause | © 1990–2009 Adobe Systems Inc. |
| Foxit fonts (PDF.js `standard_fonts/`) | — | BSD-3-Clause | © 2014 PDFium Authors |
| Dark Reader | 4.9.133 | MIT | © Dark Reader Ltd. |
| Defuddle | 0.19.5 | MIT | © 2025 Steph Ango |
| TwitchAdSolutions `vaft` | v68.12.1 | MIT | © TwitchAdSolutions contributors |
| Paradee v2g voice, tokenizer | — | Apache-2.0 | Sahil Mahendrakar (Paradee-8M), distilled from Kokoro-82M (hexgrad) |
| misaki lexicons (`us_gold`, `us_silver`) | 0.9.4 | Apache-2.0 | hexgrad |
| CMUdict (subset) | `74790861` | BSD-2-Clause-style | © 1993–2015 Carnegie Mellon University |
| CommonMark spec examples (tests) | 0.31 | CC BY-SA 4.0 | John MacFarlane |

## 3. Fonts

| Font | License | Copyright |
|---|---|---|
| Inter | SIL OFL-1.1 | © The Inter Project Authors |
| Shantell Sans | SIL OFL-1.1 | © The Shantell Sans Project Authors |
| KaTeX fonts | SIL OFL-1.1 | © KaTeX contributors |

## 4. Code ported from other projects

| Notolibra code | Original | License |
|---|---|---|
| `crates/markdown` | @lezer/markdown (Marijn Haverbeke) | MIT |
| `crates/editor_core` | CodeMirror 6 state/commands/autocomplete/language | MIT |
| `crates/math` | KaTeX 0.18.7 (incl. font metrics) | MIT |
| `crates/math/src/mhchem.rs` | mhchem (MathJax Consortium, Martin Hensel) | Apache-2.0 |
| `note_model::natural_dates`, `note_model::yaml` | chrono-node 2.10.1; yaml 2.9.1 | MIT; ISC |
| `crates/epub`, `crates/epub_engine` | foliate-js `78914aef` (John Factotum) | MIT |
| `epub_engine::sanitize`, `feeds::sanitize` | DOMPurify 3.4.15 | Apache-2.0 (or MPL-2.0) |
| `epub_engine::hyphenate`, parley `pretty.rs`, blitz `small_caps.rs` | Blink | BSD-3-Clause |
| `terminal_core::input` | xterm.js | MIT |
| `canvas_core::freehand` | perfect-freehand 1.2.3 (Steve Ruiz) | MIT |
| `canvas_core::fractional` | fractional-indexing 4.0.0 | CC0-1.0 |
| `chat_model::streaming`; provider icons | T3 Code (`1c8e79e`, `5cc99e1`) | MIT |
| `app_core::icons::ANTIGRAVITY_SVG` (the mark's silhouette) | lobe-icons, through T3 Code (`f10e1eb`) | MIT |
| `chat_runtime::antigravity` (translation, permission and model rules, reworked) | Libra `libra-agent-core` (`903a608`, Macklin's own) | Apache-2.0 |
| `feeds::turndown` | Turndown 7.2.4 + collapse-whitespace | MIT |
| One Dark theme colours | @codemirror/theme-one-dark | MIT |
| `tts::phonemes`, `tts::text`, `tts::engine` | paradee-web-v2 (port of misaki `en.py`) | Apache-2.0 |

## 5. Distributed separately or downloaded at run time

- **NotolibraEngine.framework**: built from https://github.com/macklinhrw/notolibra-engine (GPL-3.0-or-later)
  over Chromium 156.0.8078.36 (BSD-3-Clause and the licenses in Chromium's `about:credits`).
  Includes FFmpeg (LGPL-2.1-or-later) built with a modified configuration; the configuration
  and source are in the engine repository and https://chromium.googlesource.com/chromium/third_party/ffmpeg.
- **TypeScript, Pyright** (Apache-2.0; MIT), installed into the app bundle by `cargo run -p bundle`.
- **Downloaded on first use, not distributed:** EasyList/EasyPrivacy and uBlock Origin filter lists and
  resources (GPL-3.0 / CC BY-SA), embedding models (EmbeddingGemma: Gemma Terms of Use; Qwen3-Embedding:
  Apache-2.0), KaTeX and Mermaid for explainers (MIT, jsDelivr), and the Japanese pack's data
  (JMdict/KANJIDIC2/Kanjium CC BY-SA 4.0, Tatoeba CC BY 2.0 FR, UniDic BSD-3-Clause, animCJK Arphic PL/LGPL,
  TUBELEX BSD-3-Clause), whose attributions are shown in the app (`crates/packs/japanese/CREDITS.md`).
- **Rust crates** from crates.io and Git: see `native/Cargo.lock` (about 1,140 packages). Almost all are MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, CC0 or Unlicense, or offer one of those. These need attention (section 6).

## 6. Crates that need attention

| Crate | Licence | Use |
| --- | --- | --- |
| `adblock` 0.13.3 (Brave) | MPL-2.0 | Ad blocking, unmodified. MPL-2.0 is file-level copyleft: if its files are modified, those files' source must be offered. Its notice ships with the app. |
| `option-ext`, `dwrote`, `cbindgen` | MPL-2.0 | Unmodified, as dependencies (`cbindgen` builds only). |
| Stylo 0.22 (`stylo`, `stylo_traits`, `stylo_dom`, `stylo_atoms`, `stylo_derive`, `stylo_static_prefs`), `selectors` 0.41, `cssparser` 0.38, `to_shmem`, `app_units`, `dtoa-short`, `uluru` | MPL-2.0 | Servo's CSS engine, through Blitz, for the EPUB reader (`crates/epub_engine`). Unmodified; the same file-level terms as `adblock`. `stylo_taffy` is MIT OR Apache-2.0 OR MPL-2.0, used under MIT. |
| `self_cell` | Apache-2.0 OR GPL-2.0-only | Used under Apache-2.0. |
| `r-efi` | MIT OR Apache-2.0 OR LGPL-2.1-or-later | Used under MIT. |
| `webpki-roots` | CDLA-Permissive-2.0 | Root certificates for `ureq`. |

Before distributing a build, generate the complete crate list with each license's text (for example with `cargo about generate`), and include Chromium's credits for NotolibraEngine (`tools/licenses/licenses.py credits` in the engine checkout).
