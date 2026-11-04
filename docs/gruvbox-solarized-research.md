# Gruvbox Dark and Solarized Dark: upstream research

Researched September 25, 2026. Research only; no appearance changes were implemented. The current product contract remains [product-design.md](product-design.md), with the existing mappings documented in [theme-references.md](theme-references.md).

## Source identity

These are the original authors' projects, rather than later editor ports:

- **Gruvbox:** morhetz/gruvbox, revision [`ef8864bb42bf244f0295d1c5a403b27e3d139695`](https://github.com/morhetz/gruvbox/commit/ef8864bb42bf244f0295d1c5a403b27e3d139695). Inspected the revision-pinned `colors/gruvbox.vim`, README and package metadata. The repository's [configuration wiki](https://github.com/morhetz/gruvbox/wiki/Configuration) supplements the implementation; the wiki is not pinned by that repository revision.
- **Solarized:** Ethan Schoonover's [canonical project page](https://ethanschoonover.com/solarized/) and altercation/vim-colors-solarized, revision [`528a59f26d12278698bb946f8fb82a63711eec21`](https://github.com/altercation/vim-colors-solarized/commit/528a59f26d12278698bb946f8fb82a63711eec21). Inspected revision-pinned `colors/solarized.vim` and `doc/solarized.txt`. The canonical website has no revision identifier recorded here.

Repository revisions were resolved through GitHub's commits API; the source files were then retrieved using those immutable revisions. This matters because cached views of moving branch URLs need not match the current files.

## Gruvbox Dark

### Exact GUI palette

The dark foreground/accent assignments use the bright colors. These are sRGB hex values, not terminal-index approximations. [Palette and dark assignment](https://github.com/morhetz/gruvbox/blob/ef8864bb42bf244f0295d1c5a403b27e3d139695/colors/gruvbox.vim#L89-L200).

| Role | Hex | Role | Hex |
| --- | --- | --- | --- |
| bg0, medium | `#282828` | fg0 | `#fbf1c7` |
| bg0, hard | `#1d2021` | fg1, body | `#ebdbb2` |
| bg0, soft | `#32302f` | fg2 | `#d5c4a1` |
| bg1 | `#3c3836` | fg3 | `#bdae93` |
| bg2 | `#504945` | fg4 | `#a89984` |
| bg3 | `#665c54` | gray | `#928374` |
| bg4 | `#7c6f64` | red | `#fb4934` |
| green | `#b8bb26` | yellow | `#fabd2f` |
| blue | `#83a598` | purple | `#d3869b` |
| aqua | `#8ec07c` | orange | `#fe8019` |

### Original Markdown mapping

| Markdown role | Upstream result |
| --- | --- |
| H1–H2 | green, bold |
| H3–H4 | yellow, bold |
| H5–H6 | yellow |
| Heading markers | orange |
| Inline/block code and delimiters | aqua |
| Link labels | gray, underlined |
| URLs | purple |
| Link delimiters | fg3 |
| Italic | fg3 |
| Quote/list/rule markers | gray |

The Markdown section has no explicit `markdownBold` assignment. HTML bold uses normal foreground/background; inferring Markdown bold inheritance requires the syntax provider. [Markdown groups](https://github.com/morhetz/gruvbox/blob/ef8864bb42bf244f0295d1c5a403b27e3d139695/colors/gruvbox.vim#L1328-L1358), [HTML groups](https://github.com/morhetz/gruvbox/blob/ef8864bb42bf244f0295d1c5a403b27e3d139695/colors/gruvbox.vim#L947-L955).

### Defaults and other roles

Medium contrast is the default; hard and soft change the main background. Bold, underline, undercurl and inverted selection are enabled. Italics default on in GUI; terminal support varies. Improved strings/warnings default off. These are options of the Vim implementation, not app requirements. [Configuration](https://github.com/morhetz/gruvbox/wiki/Configuration).

Normal uses fg1/bg0; comments gray; keywords red; identifiers blue; functions green; strings green; numbers purple; operators normal foreground. Cursor uses reverse video. Selection uses bg3 with optional inversion, so copying only its background value does not reproduce Vim's selected text. [UI/syntax definitions](https://github.com/morhetz/gruvbox/blob/ef8864bb42bf244f0295d1c5a403b27e3d139695/colors/gruvbox.vim#L465-L634).

## Solarized Dark

### Canonical sRGB palette

| Monotone | Hex | Accent | Hex |
| --- | --- | --- | --- |
| base03 | `#002b36` | yellow | `#b58900` |
| base02 | `#073642` | orange | `#cb4b16` |
| base01 | `#586e75` | red | `#dc322f` |
| base00 | `#657b83` | magenta | `#d33682` |
| base0 | `#839496` | violet | `#6c71c4` |
| base1 | `#93a1a1` | blue | `#268bd2` |
| base2 | `#eee8d5` | cyan | `#2aa198` |
| base3 | `#fdf6e3` | green | `#859900` |

Canonical dark body/background is **base0/base03**. Highlighted foreground/background can use **base1/base02**. The website's CSS example gives all headings base1, with optional accent coloring; it does not prescribe a different color for each heading rank. Solarized is a palette with usage guidance, not one universal Markdown token map. [Canonical values and usage](https://ethanschoonover.com/solarized/).

### Original Vim/Pandoc mapping

The original theme explicitly supports Pandoc Markdown. These roles describe that implementation:

| Role | Color / style |
| --- | --- |
| All headings | orange, bold |
| Heading markers | yellow, bold |
| Link text | blue, bold + underline |
| Link labels | blue, underline |
| URLs / titles | base00, underline / underline + italic |
| Inline/plain block code | yellow |
| Ordinary emphasis / strong | base0, italic / bold |
| Style/link delimiters | base01 |

Code has no assigned background. Context-specific styles exist for tables, headings and definitions. No per-level heading rainbow is defined. [Pandoc groups](https://github.com/altercation/vim-colors-solarized/blob/528a59f26d12278698bb946f8fb82a63711eec21/colors/solarized.vim#L851-L958).

Normal uses base0/base03; comments base01; constants cyan; identifiers blue; statements green; preprocessing orange; types yellow; special tokens red. Cursor uses base03/base0. Visual selection reverses base01/base03. Specific language groups can override generic syntax. [Core groups](https://github.com/altercation/vim-colors-solarized/blob/528a59f26d12278698bb946f8fb82a63711eec21/colors/solarized.vim#L539-L675).

Contrast and visibility default to normal; bold, underline and italic are enabled, with environment-dependent italic support. High contrast shifts neutral roles to lighter existing palette entries; low contrast changes the background to base02. Visibility controls special/nontext markers. Terminal palette modes and transparency are environment choices, not alternate Electron hex palettes. [Options documentation](https://github.com/altercation/vim-colors-solarized/blob/528a59f26d12278698bb946f8fb82a63711eec21/doc/solarized.txt#L143-L240), [option implementation](https://github.com/altercation/vim-colors-solarized/blob/528a59f26d12278698bb946f8fb82a63711eec21/colors/solarized.vim#L209-L218).

## Findings for Second Brain

These comparisons come from the current [theme CSS](../archive/electron/src/settings/themes.css); proposed directions below are recommendations, not accepted product decisions.

- **Gruvbox is mostly palette-accurate but role-adapted.** Its note body/background matches medium dark. Chrome combines the hard, medium and soft backgrounds, which is an app composition choice. Current aqua links differ from upstream's gray labels/purple URLs. Current `#ff8170` keyword/error red and `#50432b` accent-soft are custom. Yellow functions and aqua operators differ from generic upstream syntax. There are no explicit theme-specific Markdown heading, inline-code-text or emphasis overrides in its block.
- **Solarized has substantial brightening.** Body `#b0bdbd`, muted UI `#a4b3b4`, links `#69b6e5`, green `#a1ad44`, yellow `#d0aa43`, red `#f27970`, number pink `#cf8db5` and string cyan `#54b5a9` are outside the canonical palette. Chrome values `#00212b`, `#0a3e49`, `#144854` and `#31555f` are also custom. The note background and code background already use base03/base02. There are no explicit theme-specific Markdown heading, inline-code-text or emphasis overrides in its block.

The parallel local audit calculated relative-luminance contrast using linearized sRGB and `(Llighter + 0.05) / (Ldarker + 0.05)`. These comparisons quantify the existing brightening; they are not a rendered-interface accessibility audit:

| Foreground/background pair | Original foreground | Current foreground |
| --- | --- | --- |
| Solarized body on `#002b36` | `#839496`: 4.75:1 | `#b0bdbd`: 7.76:1 |
| Solarized blue on `#002b36` | `#268bd2`: 4.08:1 | `#69b6e5`: 6.74:1 |
| Gruvbox red on current code `#32302f` | `#fb4934`: 3.82:1 | `#ff8170`: 5.39:1 |

**Recommended fidelity direction:** use original palette values first, then choose and document the Markdown reference. For Gruvbox, the original Markdown groups supply a clear heading/code/link model. For Solarized, choose explicitly between neutral canonical-web headings and orange original Vim/Pandoc headings; for editor-token fidelity, the original Vim/Pandoc implementation is the more concrete reference. A blue rendered link is faithful to that implementation. App selection, hover, sidebar and button mappings still need deliberate adaptation and visual inspection because Vim's reverse-video roles and syntax groups are not browser controls.

Keep the confirmed body-sized editing headings and separate reading scale. Heading color research provides no reason to change typography, folding or semantics. Keep contrast adjustments explicit if retained; do not describe custom brightened colors as exact upstream defaults. No implementation or rendering validation was performed in this research.

## Licenses and provenance

Gruvbox's [README](https://github.com/morhetz/gruvbox/blob/ef8864bb42bf244f0295d1c5a403b27e3d139695/README.md#L115-L119) declares MIT/X11; [package metadata](https://github.com/morhetz/gruvbox/blob/ef8864bb42bf244f0295d1c5a403b27e3d139695/package.json) identifies Pavel Pertsev and MIT. The inspected root tree has no standalone LICENSE file; the inspected theme file has an author header but no full license text.

Solarized's [theme-file license](https://github.com/altercation/vim-colors-solarized/blob/528a59f26d12278698bb946f8fb82a63711eec21/colors/solarized.vim#L1093-L1117) is MIT, copyright 2011 Ethan Schoonover, with the copyright/permission-notice retention condition. Any later source reuse should preserve applicable notices and record the exact source and chosen role mapping. This research imports no upstream implementation into the application.
