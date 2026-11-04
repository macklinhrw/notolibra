# Math rendering and typing

Version 0.2.70, September 23, 2026. Implements the user's requested inline/block LaTeX and configurable LaTeX Suite-style typing assistance.

## Behavior

- `$E=mc^2$` is inline math. `$$E=mc^2$$` embedded in prose remains inline, matching the existing Roam notes. Double-dollar equations alone in a paragraph or with opening/closing delimiter lines render in display style.
- Write and Read share local KaTeX rendering, including tables, quotes and callouts. Chemistry (`\ce`, `\pu`) is available. No CDN or online typesetting.
- Clicking an equation in Write reveals only its source. Other equations stay rendered. An optional tooltip previews the active equation after a 180 ms typing pause without moving document text.
- Escaped dollars, code, frontmatter and ordinary prices stay literal. Invalid formulas show their source/error styling instead of breaking the note. Rendering never rewrites the stored Markdown.

## Settings → Math

Each behavior has an independent per-vault control: rendering, editing preview, command suggestions, snippets, automatic snippet expansion, delimiter pairing, slash fractions, numeric subscripts, matrix navigation, Tab-out, bracket matching, and selection shortcuts.

The shortcut browser lists built-ins. Customize one or add a rule with a trigger, replacement, scope, automatic/manual activation and enabled switch. Save shortcuts writes the vault's existing settings document. Custom entries override matching built-in triggers. `$0` through `$9` denote editable fields in order; Tab advances, Shift-Tab returns, Escape ends field navigation. Custom configuration is validated literal data; no JavaScript or regular-expression execution.

| Input | Result |
|---|---|
| `mk` in prose | Inline equation with caret between dollars |
| `dm` in prose | Display equation on new lines |
| `@a`, `@b`, `@t`, `@p` | Greek alpha, beta, theta, pi |
| `//` | Fraction with numerator and denominator fields |
| `x/`, `(a+b)/` | Previous atom becomes a fraction numerator |
| `sq`, `sr`, `cb`, `rd` | Root, square, cube, editable power |
| `x2`, `_`, `^` | Numeric subscript or editable sub/superscript |
| `sum`, `prod`, `lim`, `dint` | Operators with editable limits/arguments |
| `vec`, `hat`, `bar`, `text` | Vector/accent/text fields |
| `pmat`, `bmat`, `matrix`, `cases`, `align` | Environments; Tab adds columns and Enter adds rows after snippet fields |
| `lr(`, `lr[` | Automatically sized paired delimiters |
| `RR`, `NN`, `ZZ`, `CC` | Standard number sets |
| `cee`, `pu` | Chemistry and units |
| Backslash plus command prefix | Arrow-key/Enter command suggestions |
| Select math, then `S`, `C`, `U`, `O`, `B` | Root, cancel, underbrace, overbrace, box |

Automatic snippets run only in their intended context. Ordinary prose, code, links and `\text{…}` are protected. Paste and IME composition do not trigger expansions. Turn off automatic expansion to activate snippets with Tab. Tab fields precede Tab-out and matrix navigation.

This is a curated implementation, not a complete Obsidian plugin host: arbitrary plugin JavaScript/regex snippets, external TeX packages and full TeX documents are not supported. Explicit `lr(` / `lr[` provide growing brackets; existing formulas are not silently rewritten to add `\left` / `\right`.

## Drawings

Text in drawings uses the same syntax and typing assistance, but typesets with MathJax 4's TeX font into outlines rather than KaTeX HTML, so the canvas, embed previews and SVG export can draw it (0.2.201). See [drawings](drawings.md#math-02201).

## Performance and boundaries

- Shared bounded LRU stores typeset HTML by source and display mode, including errors. Limits: 512 entries and 2 million combined key/output characters. Macro state is not shared between formulas.
- Write creates widget DOM only as CodeMirror renders it. Region parsing is cached by immutable document identity; typing never triggers a vault scan for math.
- Shortcut candidates are grouped by their final character and matched against a bounded preceding window. Active-equation typesetting waits for an idle typing pause.
- Fonts and renderer are bundled locally. KaTeX runs with `trust: false`, expansion/size bounds, and accessible HTML + MathML. Formula input over 16,000 characters uses a source fallback.
- Measured on the development Mac in an isolated Electron vault: 70 sections, 210 equations, 11,625 words, 1,000 other notes, 228 keystrokes: next-frame median 15.5 ms, p95 18.2 ms, maximum 28.4 ms; zero recorded long tasks. Active-equation typing (80 characters) measured p95 8.6 ms and maximum 9 ms. These are measured results, not a promise of zero latency on every machine.

## Validation

`npm run test:math` exercises actual desktop typing, rendering, math-local source reveal, Read/Write, fractions and field navigation, matrix rows/columns, command completion, selection wrapping, custom snippet persistence, rendering controls and autosave source preservation. `tests/math.test.tsx` covers parsing boundaries, opaque TeX, invalid/untrusted formulas, cache reuse/eviction, context detection and configuration validation.

Typing benchmark (after build):

```sh
INPUT_MATH=1 INPUT_SECTIONS=70 INPUT_FILES=1000 INPUT_ROUNDS=6 node archive/electron/scripts/test-input-latency.mjs
```

All fixtures live in temporary vaults. The user's Obsidian notes and plugin settings are not modified. Desktop checks also caught and fixed collapsing callout margins that had made the editor underestimate later line positions by 32 px; the fixture asserts that End remains on the clicked row below rich blocks.

## Reference provenance

- Installed Obsidian **LaTeX Suite 1.11.5**, manifest and settings inspected read-only September 23, 2026. It had snippets, fractions, matrices, Tab-out and bracket highlighting enabled, Tab activation and IME suppression. Behavior references: [README](https://github.com/artisticat1/obsidian-latex-suite), [documentation](https://github.com/artisticat1/obsidian-latex-suite/blob/main/DOCS.md). Familiar shortcut vocabulary is independently implemented; plugin code was not imported or executed.
- [Logseq OG equation renderer](https://github.com/logseq/og/blob/6e7afa8eb040686ff057156ee877193b581dd369/src/main/frontend/extensions/latex.cljs), revision `6e7afa8eb040686ff057156ee877193b581dd369`: KaTeX with chemistry support and inline/display modes. Behavior reference only; no Logseq source reused.
- T3 Code checkout `371b52d9dad76876f84609a4cd0f80eaa757b69c`: inspected the chat Markdown renderer and searched for math integrations; this revision did not contain a KaTeX/remark-math integration to follow.
- [KaTeX options](https://katex.org/docs/options) and [supported functions](https://katex.org/docs/supported): renderer boundaries, accessible output, bounded expansion, chemistry and safe error behavior. Shipped KaTeX version **0.18.7**, remark-math **6.0.0**, CodeMirror autocomplete **6.20.3**. License notices are bundled in `THIRD_PARTY_NOTICES.md`.
