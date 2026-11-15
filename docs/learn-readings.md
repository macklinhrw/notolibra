# Learn: readings from web pages

A lesson's web readings (a handbook page, a docs page, a blog post) are made into source notes in `Research/Sources/` by one process, `scripts/learn/readings.mjs`, the same way every time. Asked for on November 3, 2026, after the Technical interview fundamentals lesson: "a lot of the readings were scraped web pages … the formatting does not look [right] in the rendering in our app and it is hard to read … lets refine the process so it is a repeatable deterministic process that always produces pages that are readable, render perfectly, and are a good learning experience to read."

## What was wrong

The lesson's librarian had converted its pages ad hoc (trafilatura or pandoc to Markdown, pages saved by hand in the app browser), and nothing checked the result. In the app:

- **Code examples were paragraphs.** The Python docs' `>>>` examples came out as escaped text with hard breaks (`\>\>\> c\['bacon'\]\`), drawn as prose with every backslash showing.
- **Backslash escapes showed everywhere.** The app draws an escape's backslash in live and reading view (`\[Optional\]`, `\<`, `\*\*kwargs`); converters escape every character that could be syntax.
- **Pictures were dropped**, leaving orphan captions ("Recommended system design interview structure"), and Hello Interview's Excalidraw diagrams (inline SVG) were lost without a trace.
- **Text was silently cut.** Defuddle's heuristics removed real content: a whole second half of Hello Interview's Data Modeling page ("trailing non-content"), its tip boxes (a Tailwind class `border-error` matched a clutter pattern), a paragraph ending in ":" (low score), single words in sentences (`code.xref` cross-references in the Python docs, a bare `<span>` in the SRE book: "failing due to .").
- **Site chrome stayed**: "Next: How to Prepare", "Reading Progress", "On This Page", comments, author boxes, ads.
- **Raw HTML and footnotes showed as text**: `<sup>78</sup>`, `<br>` in table cells, `[^1]` (the app draws no footnotes).
- **Lesson links broke** when a heading's punctuation differed (`#What We Measure  Three Baseline Signals` for `What We Measure: Three Baseline Signals`).

## The process

```sh
node scripts/learn/readings.mjs capture <source.md>...   # network: freeze each page
node scripts/learn/readings.mjs build <source.md>...     # offline: the note, or its problems
node scripts/learn/readings.mjs check <note.md>...       # the checks alone, for any note
node scripts/learn/readings.mjs extract <source.md> --page N   # what the reading sees (debugging)
```

`build --fix-links` and `check --fix-links` rewrite links elsewhere in the vault that mean one of the note's headings but don't match it (case, quote style, punctuation and spacing aside; links inside double-quoted YAML values keep their escaping). Needs playwright-core (the repo's) and Google Chrome; `build` builds the `reading` program (`cargo build --release -p web_note --bin reading`, `CARGO_BUILD_JOBS=4`).

1. **Capture** is the only step that uses the network. Headless Chrome (a fresh temporary profile, never the user's) loads each page, opens every `<details>`, presses what `click` names, scrolls through so lazy content loads, then freezes the page as drawn: its DOM after scripts (style rules scripts inserted written out, each image pinned to the file it shows with its drawn size, MathJax 3's TeX kept on each formula as `data-tex` since MathJax replaces it in the page, scripts removed except MathJax 2's `math/tex` ones), its style sheets, fonts and images, and any picture it names but never fetched (fetched with its cookies and referrer). Parts are stored zstd-compressed by SHA-256 in `.web/` beside the note; the page's entry gets `snapshot` (the bundle's hash) and `retrieved`. Parts no note uses any more are removed.
2. **Build** replays each snapshot in Chrome with scripts off and every other request refused, prepares it (below), and reads it with the app's own Save page script (`native/crates/applets/browser/assets/save_page/page.js`, the pinned Defuddle), so a reading and the browser's Save page see a page the same way. Readings always take Defuddle's reading: Save page's as-drawn reading, for dashboards, merged a code-heavy docs page's paragraphs with its sidebar (PyTorch's `nn.Sequential`); `reading: as-drawn` asks for it. The `reading` program (`native/crates/web_note/src/reading.rs`) converts each page with the app's converter (`web_note::convert`), lays the note out, and checks it. A note with an error is not written; the problems are printed with what fixes each. The same snapshots always give the same note, byte for byte (checked over the twelve notes below).

### The note

Everything above `## Contents` is the librarian's (properties, title, what the source is, its use in the lesson) and is kept as written, except the `- **Converted:**` line, which build writes. From `## Contents` on the note is rebuilt:

- `## Contents`: each page and its `###` headings, as heading links shown as their text.
- Each page as `## <its title>`, then a `> [!quote] Source` callout (the page's title linked, site, author, published, retrieved), then its content: the page's own title and "eyebrow" headings dropped, its headings moved under `###` without skipping a level, so a range is still cited as `[[S20 …#1. Learn the STAR answer format]]`.
- Code blocks labelled: their own language, else one the first lines leave no doubt about (HTTP request or response, JSON, GraphQL, Protocol Buffers, SQL, a Python prompt or definition, Go, a shell command), else the page's `code`.
- Pictures stored as `attachments/<alias> <hash>.<ext>` and embedded; a picture with alt text and no caption gets it as its caption, and a page's own caption under a captioned picture isn't repeated.
- Footnotes as the app draws them: each mark a superscript linking to its note (`[[#^p4-fn1|¹]]`), the notes under **Notes** at the page's end, each a block with that id.
- Escapes only where the app's parser needs them: each backslash is dropped when the editor's parser (the `markdown` crate) reads the block the same without it and it can't start the vault's own syntax (`#tag`, `[[`, `%%`, `^id`). Citation links lose their escaped brackets (`[All12](…)`), `\<role>` placeholders become code, link text loses code's backticks (the app draws them), entities a site encoded twice are decoded.
- Navigation links between a site's pages ("Next: …", "← Previous") dropped.

### Preparing a page

Before reading, in the replayed page: `select` keeps only those parts, `drop` removes parts (both CSS selectors), and these, which every page gets:

- same-page links around code become their code, other same-page links lose their classes (Defuddle's clutter selectors took the Python docs' `a.reference.internal` with its words), footnote references excepted;
- inline `<code>` loses its classes; attribute-less `<span>`s are unwrapped;
- permalink anchors (`¶`, `#`) are removed;
- a picture in a `role="img"` wrapper becomes a `<figure>` with its label as caption (Defuddle keeps any block with a figure);
- large inline SVG drawings become pictures, stored with the snapshot;
- buttons are removed (a picture's zoom button scored its figure out);
- formulas become `<math data-latex>` with their TeX (MathJax 2's `math/tex` scripts, MathJax 3's captured `data-tex`; KaTeX's MathML carries its own TeX annotation), so the note has real `$…$` math;
- pictures written into the page as `data:` URLs (a notebook's plots) are stored like its images;
- a code block takes its language from its wrapper's class (`div.highlight-ipynb.hl-python`) where its own markup has none;
- a type written a token per italic element (Sphinx's `(<em>Literal</em><em>[</em><em>'linear'</em>…)`) becomes one code span, and Sphinx's "[source]" links are removed;
- the outermost element drawn in a monospace font without `<code>` (a code chip `span.mdx-code`, an API signature built of a span per token) becomes one code span; of blocks, only `dt` (a quote set in a typewriter font isn't code).
- Aquascope blocks (`div.aquascope`, the Brown Rust Book's memory and permission diagrams, drawn by its scripts into CodeMirror and tables) become the program as the reader sees it, as a `rust` code block (hidden lines, step markers and permission widgets left out), then a picture of the block as drawn; pages with them need `defuddle: {removeSmallImages: false}`, since the picture's stored address isn't loadable while Defuddle reads;
- angle brackets in a heading's or a link's code (`Box<T>`) become the look-alike quotes ‹ › (U+2039, U+203A): the contents list and link text lose code's backticks, and a bare `<T>` there reads as HTML and breaks the heading link;
- a quote holding only a code block (sqlite.org indents its examples so) becomes the code block, so the note can label it;
- a list whose every item opens with a heading (serde.rs's attribute reference: `li > h5`) is replaced by its items' contents, so the headings join the outline;
- an accordion panel hidden "until found" (`hidden="until-found"`, Base UI's on the Claude docs) is shown, and a button that is a heading's title becomes its text (buttons are removed).

Defuddle runs with `removeContentPatterns: false` (its "trailing non-content" rule cut real articles), and a page's `defuddle` options are passed under Defuddle's own names.

The converter (`web_note::markdown`, shared with Save page) also changed: superscripts and subscripts become Unicode where every character has one (`10⁹`, `H₂O`), else plain text; a table cell's paragraphs and items are joined on one line (`One. Two · • x`) instead of `<br>`; a one-line `<pre>` in the middle of a sentence is a code span (Defuddle wraps some inline code in `<pre>`).

### A source note's pages

```yaml
pages:
  - url: https://docs.python.org/3/library/collections.html
    title: collections — Counter, deque, defaultdict   # the page's `##` heading
    code: python             # language for code blocks still unlabelled
    select: "#counter-objects, #deque-objects"          # optional: only these parts
    drop: ["#comments", ".footer"]                       # optional: parts left out
    drop_text: ["On This Page"]                          # optional: lines left out, by their visible text
    click: ["button[aria-expanded=false]"]              # optional: pressed before capture
    defuddle: {removeLowScoring: false}                  # optional: Defuddle's own options
    allow: ["figure-dropped:logo.png"]                   # optional: problems accepted, by rule (and part of the message)
    snapshot: <sha256>       # written by capture
    retrieved: 2026-11-03    # written by capture
```

A `drop` or `select` that matches nothing is an error, so a site's redesign is noticed at the next capture rather than reintroducing its clutter.

### The checks

Errors stop the note being written; `check` runs the note-level ones on any note.

| Rule | What it catches |
| --- | --- |
| `prose-dropped` | a paragraph of 15+ words, visible in the part of the page Defuddle took as the content or in the page's main element (so a wrong pick by Defuddle can't hide a loss), that the reading lacks in whole or part (compared by words; formulas and footnote numbers left out); names where it is, for `drop` or `select` |
| `figure-dropped` | a picture of 240 × 120 or more in that part that the reading left out |
| `text-lost` | the Markdown holds under 97% of the words the reading found, formulas aside (a converter bug) |
| `prepare` | a `select` or `drop` matching nothing |
| `html` | raw HTML, which the app draws as text |
| `footnote-syntax` | `[^1]`, which the app draws as text |
| `code-as-text` | a paragraph that is code (`>>>`, `$ `, three hard breaks) |
| `code-language` | a code block with no language |
| `heading-skip`, `heading-empty` | an outline that skips a level, an empty heading |
| `link-anchor`, `inbound-anchor` | a heading link in the note, or into it from anywhere in the vault, that matches no heading (as `note_model::anchors` resolves it) |
| `site-chrome` | a short paragraph that is a site's controls ("Ask Tutor", "On This Page", "Sign up") |
| `text-gap` | `( )`, ` ()`, `(using )`: something inside was dropped |
| warnings | `visible-escape` (a backslash the app will show), `code-in-link`, `image-remote` (a picture not in the snapshot), `table-wide` (over six columns) |

## Fixing what a build reports

- **`prose-dropped`** in comments, author boxes, ads, newsletter forms, related posts: `drop` their container (the message names where the paragraph is; `extract --page N` shows everything). In the article: find which Defuddle step removed it (its `debug` option lists removals) and turn that step off with `defuddle` (`removePartialSelectors`, `removeLowScoring`), or `select` the article body.
- **`figure-dropped`**: the same; an ad picture is dropped with its container or allowed.
- **`code-language`**: give the page `code` (`text` for pseudo-notation and output).
- **`inbound-anchor`**: `--fix-links`, or keep the page's title as the section title the lesson links to.

## The Technical interview fundamentals lesson

November 3, 2026: its twelve web sources (S02, S03, S04, S05, S11, S12, S16, S17, S18, S20, S22, S24; 35 pages) were captured and built this way, with no errors or warnings; S11's hand-written rubric moved into its header. Site rules learned: Hello Interview (`#comments`, `.footer`, `.print-hide`, `.underbody`, its inline Guided Practice promo; `removePartialSelectors` and `removeLowScoring` off), Tech Interview Handbook (the author shout-out and ad blocks), Canva (`select: "[data-page-content=true]"`), CoderPad (`select: "article.single-post .the-content"`), Coinbase (`removePartialSelectors` off), the Python docs (`removeLowScoring` off). Pictures went from none to 68 (Hello Interview's diagrams among them); the snapshots take 13 MB and the pictures 4.6 MB. `--fix-links` repaired 16 lesson links whose headings' punctuation differed. Before, the notes were kept in a scratch copy; nothing in the lesson linked to the removed text.

The same day the other two lessons' web readings were made this way too (Macklin: "double check my other lessons as well"): Makemore's 23 docs pages (CS231n, PyTorch 2.15, NumPy, Hugging Face, einops, The Annotated Transformer, tiktoken) and Probability's 3 Tim Vieira posts, with no errors or warnings. Their old notes had been made by hand-run converters (pandoc); the header above the content rule was kept and each page titled by the note's name. What they needed: formulas (CS231n is MathJax 2, Vieira MathJax 3, PyTorch KaTeX; before, CS231n's came out as empty MathML and Vieira's as `$u i ∼ Uniform (0,1)$`), notebook plots (5 in Vieira 2019), code languages from notebook cells, Defuddle's reading for PyTorch's code-heavy pages, and rules: CS231n drops its table of contents (`article.post-content > ul:first-of-type`), The Annotated Transformer its (`body > ul:first-of-type`), einops its notebook's clipboard copies and prompts (`.clipboard-copy-txt`, `.jp-InputPrompt`, `.jp-OutputPrompt`), the Hugging Face course its chapter `nav`; CS231n's linear classification page allows its own literal "( f )". Rebuilding the interview course with the final pipeline changed six notes slightly (S02 now Defuddle's reading; TIH's ad cards and SRE's footer dropped wherever they sit). All 38 web notes rebuild byte-identically. `--fix-links` also repaired six Probability links into "PyTorch GitHub history of torch.multinomial", whose headings had `#` in them (`Issue #11931 — …`, which a link reads as a heading path); the headings lost the `#`.

November 9, 2026: the Rust with Rustlings lesson's web readings (19 Brown Rust Book chapter notes, 75 pages; 14 other notes: 100 Exercises, Comprehensive Rust, Cargo and matklad, serde, rusqlite and the Rust Cookbook, sqlite.org, cj.rs, thiserror/anyhow, the Rust blog, Tokio, reqwest, the Claude docs, clap) were made this way, after the asset paths followed the Browser applet's move to `native/crates/applets/browser/assets/` and the last five preparation rules above were added. Site rules learned: Brown (`.quiz-placeholder`; the quizzes' questions are in the book's repository), sqlite.org (`.fancy_toc`), cj.rs (`.comment-box`), docs.rs (the trait and auto-trait implementation lists where their blanket impls lose text: `#trait-implementations`, `#synthetic-implementations`, `#blanket-implementations` and their `-list`s), the Claude API reference (`removeLowScoring` and `removePartialSelectors` off; the structured outputs guide also `removeHiddenElements` and `removeExactSelectors` off, and "Was this page helpful?" dropped). Accepted: Defuddle splitting a word from its bold or linked part ("**g** lobally", "ArgGroup s") reads as `prose-dropped`; reqwest's `cookies` feature reads as `site-chrome`. Not possible: GitHub renders a wiki's math to MathML without its TeX, so the FSRS wiki page was copied from the wiki's own Markdown source instead. Open: the Aquascope screenshots aren't always byte-identical between builds, so two chapters can rewrite their pictures.

Not covered: the lessons' PDF transcripts (BCtCI, MIT 6.006, the Makemore papers, SLP3, Blitzstein and Hwang, Devroye, Stat 110 handouts; the `transcribe` skill) still fail `check` on heading-level skips and OCR tables written as raw `<table>` HTML; the repository copies under Makemore's `Repos/` (minbpe, ng-video-lecture) on heading skips and unlabelled code; S01's index tables are wider than a note (warnings).

## Open

- **The app shows escapes.** Hiding an escape's backslash unless the caret is on it, as Obsidian and CommonMark renderers do, would fix every note in the vault, not only readings; `live_preview` follows the Electron editor's decorations, whose golden tests include 1,647 cases with escapes. Readings avoid escapes until that is decided.
- **Footnotes** in the editor (`[^1]`) would let readings keep the standard syntax.
- **Save page in the browser** could use the same preparation and layout; today it shares only the converter and the page script.
