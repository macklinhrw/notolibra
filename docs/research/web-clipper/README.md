# Saving web pages as notes: extraction and Markdown

Research for the browser's "save this page as a note" feature (Macklin, October 21, 2026: "something similar to Instapaper, but in our own system … a good system that converts HTML to Markdown that works across any kind of website … performant and optimized"). He chose, provisionally, "Defuddle + Rust" (Defuddle finds the content in the page, our Rust converts it to Markdown), and asked that the options be researched properly before going ahead. This note records what was measured, how, and the recommendation.

Measured October 21, 2026, on the Mac (M3 Max), with Google Chrome headless as a stand-in for our engine (both are Chromium; Blink does the DOM work).

## The question in two parts

1. **Extraction:** finding a page's main content and dropping navigation, ads, comments and the rest, across every kind of page.
2. **Conversion:** turning that content into Markdown our editor reads correctly, keeping its structure: headings, lists, links, images, code with its language, tables, math and footnotes.

## Candidates

| | Kind | Runs on | License | Activity |
| --- | --- | --- | --- | --- |
| [Defuddle](https://github.com/kepano/defuddle) 0.19.5 | extractor + standardizer (footnotes, math, code), 28 site extractors | the live page (JS) | MIT | released Oct 10, 2026; 229 fixture pages in its tests |
| [Mozilla Readability](https://github.com/mozilla/readability) 0.6.0 | extractor (Firefox Reader View) | any DOM (JS) | Apache-2.0 | active |
| [dom_smoothie](https://github.com/niklak/dom_smoothie) 0.18 | Readability port | HTML (Rust) | MIT | active, 734k downloads |
| [rs-trafilatura](https://github.com/Murrough-Foley/rs-trafilatura) 0.2.2 | Trafilatura port + page-type classifier | HTML (Rust) | Apache-2.0 | last push April 2026; by the author of the WCXB benchmark below |
| [trafilatura-rs](https://github.com/nchapman/trafilatura-rs) 0.5 | Trafilatura port | HTML (Rust) | Apache-2.0 | active |
| [htmd](https://github.com/letmutex/htmd) 0.5, [html-to-markdown-rs](https://github.com/xberg-io/html-to-markdown) 3.18, [fast_html2md](https://github.com/spider-rs/html2md) 0.0.63, [mdka](https://github.com/nabbisen/mdka-rs) 3.3 | HTML → Markdown | Rust | Apache-2.0 / MIT / MIT / Apache-2.0 | active |
| [Turndown](https://github.com/mixmark-io/turndown) 7.2.4 (in Defuddle's full bundle) | HTML → Markdown | JS | MIT | active |

Left out: `html2md` (GPL-3.0), Postlight Parser (no release since 2024), Chrome's DOM Distiller (Chromium's old reader mode, unmaintained), neural extractors (MinerU-HTML, ReaderLM-v2: 1.5–10 s per page on the WCXB leaderboard).

## 1. Text extraction across page types (WCXB)

[WCXB](https://github.com/Murrough-Foley/web-content-extraction-benchmark) (CC-BY-4.0, 2026) is 2,008 hand-checked pages of seven types with their main content as text. Its [leaderboard](https://webcontentextraction.org/) doesn't include Defuddle and reports the development split, which rs-trafilatura's author may have tuned on; so everything was run here on the **held-out test split (511 pages)** with WCXB's own `evaluate.py` (word-overlap F1).

Defuddle needs a real browser: under jsdom its selectors exceed jsdom's length limit (4,266 errors) and it falls back to the whole page (F1 0.721, boilerplate on 96% of pages), so it was run in Chrome: each page answered from its saved HTML at its real address, every other request blocked, page scripts off (the same document every extractor sees).

| Extractor | F1 | Precision | Recall | Article | Forum | Product | Collection | Listing | Docs | Service | Time p50 / p95 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| rs-trafilatura | **0.884** | 0.890 | 0.921 | 0.951 | 0.787 | 0.755 | 0.775 | 0.745 | 0.973 | 0.832 | 14 / 43 ms |
| Defuddle (in Chrome) | 0.871 | 0.874 | 0.912 | 0.945 | **0.821** | 0.778 | 0.713 | 0.699 | 0.958 | 0.783 | 27 / 66 ms |
| Readability (in Chrome) | 0.828 | 0.874 | 0.840 | 0.935 | 0.715 | 0.637 | 0.593 | 0.616 | 0.880 | 0.796 | 6 / 19 ms |
| dom_smoothie | 0.822 | 0.876 | 0.829 | 0.931 | 0.700 | 0.638 | 0.585 | 0.616 | 0.860 | 0.786 | 2.4 / 7 ms |
| trafilatura-rs | 0.808 | 0.892 | 0.808 | 0.937 | 0.505 | 0.681 | 0.600 | 0.625 | 0.954 | 0.702 | 6 / 16 ms |

Times: Defuddle and Readability in the page (the DOM already parsed), the Rust extractors including parsing.

On the pages people save (articles, documentation) the top two are within 1.5 points. Text overlap says nothing about structure, though, which is what decides a note.

## 2. Structure kept (21 real pages)

Twenty-one pages of the kinds Macklin saves and the hard cases: Wikipedia (math, tables, references), MDN, the Rust book, Python docs, a GitHub README, an arXiv HTML paper, Lilian Weng and Simon Willison's blogs, gwern.net, Paul Graham, Julia Evans, Steph Ango, the Rust blog, Tailwind's docs, two Substacks, a Hacker News thread, delta.dev, and bagerbach.com (from his `82.02 Articles`). `bench/structure-pages.json` lists them with a hand-picked selector for each page's content area (the reference). Stack Overflow (an empty page to headless Chrome), Distill and LessWrong (no clean content element) were left out.

Each page was rendered in headless Chrome with its scripts and network on, as our browser shows it. Defuddle and Readability ran in the page; the Rust extractors got the rendered HTML (`outerHTML`), which is what the app would hand them, with links, images and tables switched on where those are options. Every output was counted the same way as the reference. Mean share kept:

| | Headings | Lists | Links | Images | Code | Code language | Tables | Math | Footnotes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Defuddle | **0.91** | 0.79 | 0.62 | 0.68 | **0.92** | **1.00** | 0.80 | **0.92** | **0.98** |
| dom_smoothie | 0.77 | 0.93 | 0.83 | 0.93 | 0.92 | 0.75 | 0.69 | 0.57 | 0.67 |
| Readability | 0.77 | 0.93 | 0.83 | 0.91 | 0.90 | 0.75 | 0.69 | 0.24 | 0.67 |
| rs-trafilatura | 1.00 | 0.99 | 0.92 | **0.00** | 0.92 | 0.50 | 0.98 | **0.00** | **0.00** |
| trafilatura-rs | 0.81 | 0.75 | 0.45 | 0.58 | **0.17** | 0.00 | 0.85 | 0.00 | 0.00 |

Pages with each: headings 17, lists 13, links 20, images 14, code 12, code language 4, tables 6, math 3, footnotes 3.

- **Both Trafilatura ports are unusable for notes**, whatever their text score: they rebuild content from an allow-list of tags, and drop every image (rs-trafilatura, with images on), all math and all footnotes, and most code blocks (trafilatura-rs).
- **Defuddle keeps what makes a note good** (math, footnotes, code with its language, headings) and keeps fewer links, images and list items. Checked page by page, nearly all of those are clutter inside the reference area: formula images on Wikipedia it turns into real math, Wikipedia's link sections and logos, Hacker News's spacer images and comment-header links, the Rust book's Ferris icons, Simon Willison's month archive. Arguable losses: MDN's "See also" list and compatibility table, Wikipedia's infobox, one screenshot on Simon Willison's post. These are tunable (`removeLowScoring`, `removeSmallImages`, per-site extractors).
- Defuddle took 13–82 ms per page here, up to 395 ms on Wikipedia's 31,000-word Fourier article. It runs in the page's renderer process, not the app's.

## 3. Markdown conversion

Defuddle's cleaned HTML (the 21 pages and the 511 WCXB pages) through each converter, counting what reaches the Markdown:

| | Headings | Code | Code language | Tables | Images | Links | Math | Footnotes | Raw HTML left / page | Time p50 / max |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| htmd | 0.96 | 0.98 | 0.99 | 0.48 | 0.98 | 0.99 | 0 | 0 | 0.43 | 0.13 / 10 ms |
| html-to-markdown-rs | 0.95 | 0.98 | 0.99 | 0.94 | 0.93 | 0.97 | 0 | 0 | 0.43 | 0.30 / 11 ms |
| fast_html2md | 0.88 | 1.00 | 0 | 0 | 1.00 | 0.99 | 0 | 0 | 0.43 | 0.14 / 7 ms |
| mdka | 0.96 | 0.98 | 1.00 | 0.95 | 0.99 | 0.99 | 0 | 0.22 | 0.43 | 0.21 / 9 ms |
| Defuddle's own (Turndown, WCXB pages) | 0.95 | 1.00 | 0.99 | 0.91 | 0.98 | 0.96 | – | 1.00 | 1.90 | in the page |

Pages with each: headings 450, code 55, code language 31, tables 59, images 273, links 483, math 3, footnotes 8.

- Speed doesn't separate them: all well under a millisecond per page.
- None of the Rust converters understands Defuddle's standardized math (`<math data-latex>`) or footnotes; Defuddle's Turndown does footnotes but leaves the most raw HTML.
- None escapes for the vault's Markdown: a page's `#tag`, `[[`, `==`, `%%`, a leading `#`, or `$5 and $10` would become tags, links, highlights, comments, headings or math in our editor.

## Recommendation

**Defuddle in the page, our own converter in Rust.**

- **Extraction: Defuddle**, injected into the page's isolated world when Save is clicked (pinned version, bundled with its MIT notice; `useAsync: false`, so it fetches nothing from third parties). It sees the page as rendered (single-page apps, lazy content, what CSS hides), has the best structure retention by a wide margin, matches the best text extraction on articles and docs, and its site extractors (Wikipedia, GitHub, Hacker News, Reddit, Substack, Medium, YouTube, X…) are maintained by the Obsidian Web Clipper's author. Its metadata (title, author, published date, site, description, image, language, schema.org) fills the note's properties. Readability-style extraction is the closest alternative, with clearly weaker math, footnotes and code; the Trafilatura ports lose images, math and footnotes.
- **Conversion: our own Rust converter** on html5ever (already in the app), off the UI thread. Defuddle standardizes its output to a small set of elements, so the converter is focused: GFM tables (falling back for spans), fenced code with its language, `$…$`/`$$…$$` from `data-latex`, `[^n]` footnotes with their definitions, images and links resolved, and escaping for the vault's own syntax. Expected cost: under a millisecond for a typical article. Defuddle's 229 fixtures, the 511 WCXB outputs and the 21 pages above are its test corpus.
- **Fallbacks:** a selection, when there is one, saves just that; an extraction with almost no text offers the whole page.

## Built

October 21, 2026, as recommended: `native/crates/app/src/save_page.rs` (Defuddle in the page) and `native/crates/web_note` (the converter); native/README.md, Saving web pages. Over the corpus below, `web_note` keeps headings 0.95, code 0.98, code language 0.99, tables 0.98, math 1.00 and footnotes 1.00 of what Defuddle gives it (images 0.83 and links 0.92: lazy-load placeholders and same-page anchors, dropped on purpose, the latter kept as `[[#Heading]]` when they name a heading). After tuning (same output on every page), in one benchmark with the others (`bench/rust`, `markdown` mode, which now includes `web_note` and html5ever's parse alone): web_note p50 0.15 / p95 0.70 / max 7.6 ms, 130 ms for the 532 pages; htmd 0.13 / 0.62 / 7.2, 117 ms; fast_html2md 0.14 / 0.64 / 7.3, 121 ms; mdka 0.21 / 0.95 / 8.8, 179 ms; html-to-markdown-rs 0.31 / 1.41 / 11.5, 262 ms; parsing alone 0.08 / 0.40 / 4.3, 73 ms. Before tuning web_note took 0.25 ms / 215 ms.

## Reproducing

Data lives in `data/` (gitignored, about 800 MB, most of it the Rust build):

```sh
cd docs/research/web-clipper
git clone --depth 1 --filter=blob:none --sparse https://github.com/Murrough-Foley/web-content-extraction-benchmark.git data/wcxb
(cd data/wcxb && git sparse-checkout set --no-cone /test/ /evaluate.py /metadata.json /LICENSE /README.md)
(mkdir -p data/js && cd data/js && npm init -y && npm install defuddle@0.19.5 @mozilla/readability jsdom puppeteer-core)
node --max-old-space-size=8192 bench/run-js.mjs data              # jsdom (shows why Defuddle needs a browser)
node --max-old-space-size=8192 bench/run-chrome.mjs data          # Defuddle and Readability in headless Chrome
(cd bench/rust && CARGO_TARGET_DIR=../../data/rust-target cargo build --release)
data/rust-target/release/wcxb-rust data                           # the Rust extractors
python3 data/wcxb/evaluate.py --split test --results data/out/<name>.json --per-type
node bench/run-structure.mjs render data                          # the 21 pages (fetches them)
data/rust-target/release/wcxb-rust data structure
node bench/run-structure.mjs count data
data/rust-target/release/wcxb-rust data markdown                  # the converters
python3 -I bench/score-markdown.py data
```

Headless Chrome runs with a fresh temporary profile, never the user's.

## Limits

- WCXB scores word overlap, not structure or Markdown quality; the structure set is 21 pages with hand-picked reference areas, coarse on Wikipedia and Hacker News (they include references, navigation boxes and comment headers).
- Chrome headless stands in for our engine; both are Chromium, but timings in the app will differ somewhat.
- Only Defuddle's core bundle was timed; its full bundle (math conversion fallbacks, Turndown) is 769 KB against the core's 340 KB.
