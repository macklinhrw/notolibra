# Themes and heading typography

Confirmed September 25, 2026 for 0.2.141. Macklin requested the restrained editing headings associated with Obsidian Minimal and familiar editor palettes. He clarified that reading view does **not** need to match live preview: editing convenience takes priority in live preview, while reading view keeps its full heading scale.

Live-preview H1–H6 use the note body size, line height, and semibold weight. Markdown heading levels, folding, outline structure, source text, and reading-view H1–H6 sizes are unchanged. The note filename title is a separate role. Existing font/size/line-height preferences still apply.

Appearance → Color theme offers Second Brain (the existing default), Tokyo Night, Gruvbox Dark, and Solarized Dark. Preferences persist per vault in `.second-brain/settings.md`; older settings use Second Brain automatically. Themes share layout, typography, and interaction metrics. CSS variables update the existing document and editor rather than remounting it. Portal menus inherit the palette from the document root. PDF page darkening and annotation colors remain independent document controls.

## Primary references

Consulted September 25, 2026:

- [Minimal Style Settings](https://minimal.guide/plugins/style-settings) and [Minimal Theme Settings](https://minimal.guide/plugins/minimal-theme-settings): configurable heading typography and understated editing environment. The compact rule here is the user's preference, not a claim that we clone every Minimal default.
- [Tokyo Night night palette](https://github.com/folke/tokyonight.nvim/blob/main/lua/tokyonight/colors/night.lua) and [storm base palette](https://github.com/folke/tokyonight.nvim/blob/main/lua/tokyonight/colors/storm.lua).
- [Gruvbox palette](https://github.com/morhetz/gruvbox/blob/master/colors/gruvbox.vim).
- [Solarized canonical palette](https://ethanschoonover.com/solarized/).

These are locally authored role mappings of the referenced palettes, not imported theme/plugin implementations. Gruvbox and Solarized use their upstream palettes as of 0.2.143, superseding earlier custom brightening. No external assets, fonts, or runtime downloads are required.

## Acceptance

- Switch all four palettes from Appearance; controls, panes, notes, menus, selections and code colors respond without replacing the editor.
- Restart the vault and retain the selected theme; reject unknown theme identifiers without changing preferences.
- H1–H6 stay body-sized in live preview at all supported font sizes. Reading H1/H2 remain 2em/1.5em; existing smaller ranks remain unchanged.
- Heading fold controls align to the first line in both views, including wrapped headings.
- Narrow settings remain usable; note bytes are unchanged by appearance changes.

Validation: `node archive/electron/scripts/test-themes.mjs`, `node archive/electron/scripts/test-settings.mjs`, `node archive/electron/scripts/test-heading-fold-alignment.mjs`, and `npx vitest run tests/settings.test.ts` after building. Desktop checks use hidden windows and disposable vaults.

## Tokyo Night fidelity (0.2.142)

Primary source: [Tokyo Night VS Code theme](https://github.com/tokyo-night/tokyo-night-vscode-theme/blob/7c0f11eaef322f293621ca7befe462214b7ea468/themes/tokyo-night-color-theme.json), revision `7c0f11eaef322f293621ca7befe462214b7ea468`. Its MIT license is included in THIRD_PARTY_NOTICES.md. The user also supplied [folke/tokyonight.nvim](https://github.com/folke/tokyonight.nvim); its Night background agrees with the chosen variant.

Use Night, not Storm: note surface `#1a1b26`, chrome `#16161e`, borders `#101014`, active text `#a9b1d6`, muted UI `#787c99`. Markdown prose is `#9aa5ce`, links `#73daca`, inline code `#bb9af7`, emphasis/caret `#c0caf5`, and selection `#515c7e4d`. H1–H6 colors follow the actual theme JSON: `#89ddff`, `#61bdf2`, `#7aa2f7`, `#6d91de`, `#9aa5ce`, `#747ca1`. These override color only; the two heading size systems are preserved. Upstream's intentionally subdued chrome is a user-pinned aesthetic; do not brighten it into a different palette.

This maps palette roles to the app's existing controls; it does not import VS Code or Neovim styling/layout behavior. Shared semantic fallbacks preserve all other palettes.

## Additional palette research

[Gruvbox and Solarized upstream comparison](gruvbox-solarized-research.md) records the original dark palettes, Markdown roles, current differences, and recommendations researched September 25, 2026. These findings do not change the shipped appearance mappings.

## Gruvbox and Solarized fidelity (0.2.143)

The user approved the research recommendations. Gruvbox now uses original medium-dark colors, including red `#fb4934`, green H1/H2, yellow H3–H6, aqua inline code, gray underlined rendered link labels and fg3 italic text. Link hover uses upstream purple as a browser adaptation; this is not a full Vim syntax-port claim. Syntax functions use green and operators normal foreground.

Solarized uses canonical base03/base0 for note background/body, base02 for raised surfaces and code, and original Vim/Pandoc orange headings, blue links and yellow code. Chrome secondary labels use base1 for legibility on base02; comments and note markers use base01. The original lower-contrast accents are intentional source fidelity, not an assertion of universal WCAG AA compliance.

Browser selections use Gruvbox bg1/fg0 and Solarized base02/base1 where native text painting permits. Hover/control surfaces use upstream neutrals; shared translucent feedback may still blend these palette colors. Browser caret and control mappings adapt upstream roles without changing editor behavior. Body-sized Write headings and larger Read headings remain independent. Exact source revisions and license details are in the research note; Solarized's license notice is included in THIRD_PARTY_NOTICES.md.


## Interaction contrast refinement (0.2.145)

The mention-hover correction separates reference UI from the original document-color mappings above. Tokyo Night secondary chrome uses `#9aa5ce` and highlighted reference text uses `#c0caf5`; Gruvbox reference metadata/links use `#bdae93`. Solarized chrome/reference text uses `#93a1a1`, matched text `#eee8d5`, and primary buttons cyan `#2aa198` (hover base1). All are semantic UI adaptations. Dedicated mention-hover tokens and a selector that wins over generic button hover prevent invisible states. Document syntax colors remain pinned with explicit measured exceptions, not a blanket accessibility claim. See [contrast checks](theme-contrast.md).


### Tool-pane roles (0.2.146)
Outline and Calendar now use interface text/accent roles instead of success green and document-link colors. Active backgrounds mix 10% theme accent into the sidebar; hover backgrounds mix 12% interface text into the sidebar. Active text defaults to accent; hover text defaults to interface text. Solarized overrides both to base2 (`#eee8d5`) for readable small text, retaining its blue accent borders/fill. Calendar's year and adjacent-month dates use interface secondary text at full opacity. These are UI adaptations; the upstream document palettes remain pinned.


### Tab-strip roles (0.2.149)
Active tabs use a subtle neutral surface (18% interface foreground mixed into sidebar; Solarized 22%) and semibold labels. Tokyo Night active text uses foreground `#c0caf5`; Solarized active text and keyboard focus use base2 `#eee8d5`. Other themes use interface text/accent focus. Hover uses the shared tool hover roles. These interface adaptations preserve document palettes and remove Tokyo Night's previous identical active/inactive tab backgrounds.


### List and generic hover roles (0.2.150)
List rows use `--list-hover` (14% interface text mixed into sidebar) and `--list-hover-text` (tool hover foreground). Search and suggestion matches use interface colors rather than document-link syntax. Hovered row metadata inherits its readable foreground. Solarized generic hover/quiet-hover use tool hover with base2 hover text; ribbon hover uses tool roles across palettes. The file tree shares list hover and tool selected colors. Document palettes remain unchanged.


### Interface links (0.2.210)
Links in applet UI and fetched articles use `--interface-link`, which defaults to the document link color. The two themes whose pinned document link is below 4.5:1 override it. Solarized mixes 60% of its blue `#268bd2` with 40% base2 `#eee8d5`, so links stay blue. Gruvbox uses bright blue `#83a598` rather than its gray document link. Note links, tags and headings keep the pinned document palette.
