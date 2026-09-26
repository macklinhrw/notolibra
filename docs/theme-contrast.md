# Theme contrast checks · 0.2.150

The September 25 report of invisible Solarized mention hover reproduced in the hidden desktop app. `button:hover:not(:disabled)` had greater specificity than `.mention-block:hover`, so Solarized used `--hover` (base03), exactly matching the note surface: **1.00:1**. The corrected selector gives mention rows their own hover surface, shared with keyboard focus. Focus also retains the existing two-pixel outline. Linked and unlinked mentions share these styles.

The audit also found mention metadata below 4.5:1 in Tokyo Night, Gruvbox and Solarized, and reduced readability of matched links once translucent highlighting was composited. Reference UI now separates its text, metadata, links, match text and hover colors from the deliberately muted document syntax roles. Solarized uses base1 for chrome and reference text, base2 for matched text, and cyan for primary buttons; Tokyo Night uses foreground dark for secondary chrome and pale text for matches. These are interface adaptations, superseding the corresponding 0.2.142–143 chrome mappings; document palettes, heading sizes and PDF colors stay unchanged.

## Regression contract

Run `npm run test:theme-contrast` or the combined `npm run test:themes`. Both build first. Desktop checks launch hidden with an isolated temporary vault, preserving real notes and native focus.

The test reads every option from the app's theme chooser, so new themes participate automatically. It measures computed CSS with ancestor alpha compositing, including real mention source labels, prose, context, folder, count, links, marked text and placeholders in normal, hovered and keyboard-focused states. It also checks semantic document/chrome text, selection, primary-button normal/hover colors, selected controls and focus-ring pairs. It verifies an actual visible focus outline, unchanged note bytes, and absence of renderer errors. Hover/focus screenshots are saved under `.impeccable/review/contrast/<theme>/`; the complete report, including exceptions, is `/tmp/brain-theme-contrast.json`.

- Normal UI text: minimum **4.5:1**.
- Focus rings: minimum **3:1** against the surrounding surface and at least two pixels for the tested mention control.
- Hover surface change: minimum **1.2:1**. This is an application regression threshold, **not** a WCAG hover requirement.
- Selection surface change: minimum **1.15:1**, with selected text at least **4.5:1**. This is also an application threshold.

| Theme | Lowest tested mention text contrast | Hover surface change | Mention focus ring |
| --- | ---: | ---: | ---: |
| Second Brain | 5.75:1 | 1.32:1 | 9.31:1 |
| Tokyo Night | 5.21:1 | 1.27:1 | 6.79:1 |
| Gruvbox Dark | 5.30:1 | 1.27:1 | 8.70:1 |
| Solarized Dark | 4.59:1 | 1.22:1 | 4.08:1 |

The final run evaluated 884 pairs/state checks. All UI checks passed; 12 deliberately pinned document-color checks remain explicit exceptions below.

## Pinned document colors

The user previously requested original upstream palettes. These existing document-role exceptions are printed in the report with fixed lower bounds so their contrast cannot silently regress. They do not excuse reference UI or new themes:

| Theme / role | Current contrast against note surface |
| --- | ---: |
| Tokyo Night syntax muted and H6 | 4.18:1 |
| Gruvbox original gray document links and syntax muted | 4.02:1 |
| Solarized original blue document links | 4.08:1 |
| Solarized syntax muted | 2.79:1 |
| Solarized original orange H1–H6 | 3.26:1 |

These are below the test's 4.5:1 small-text target. This is not a universal WCAG AA claim or a whole-app accessibility certification. The test covers the named roles, not every component, custom CSS snippet, disabled control, or PDF canvas. Add real component-state probes whenever a new themed surface is introduced; token-only checks cannot catch CSS cascade mistakes like the original defect. Never add a blanket theme exemption. Preserve the document palette unless a further contrast adjustment is approved.

## Outline and Calendar (0.2.146)

Both panes use shared `--tool-active-text`, `--tool-active-surface`, `--tool-hover` and `--tool-hover-text` roles. The accent marks active headings, outline depth, selected days, today and focus. Ordinary labels remain neutral. Solarized active/hover text uses base2 rather than low-contrast blue text; its indicators remain blue. Adjacent-month dates are actionable and retain full text opacity. Today uses bold theme text, while selection has a border, so the states are distinct without relying on color alone.

Actual Outline current labels/depth color mappings, hover surface and focus ring are checked. Calendar checks month/year, weekdays, ordinary/adjacent/today/selected dates and Today action, plus active color mappings and selected-day hover/focus. All four themes pass; screenshots are `outline.png` and `calendar.png` alongside mention captures. Existing pinned document exceptions do not apply to these controls.

## Tab strip (0.2.149)

The previous Tokyo Night active-tab background equaled the tab strip, and Dockview's group selectors overrode inactive hover styling. Active tabs now have theme-derived neutral surfaces and semibold labels in both focused and unfocused groups. The active surface mixes 18% interface text into the sidebar (22% for Solarized), softened at the user’s request from 22%/26%. Tokyo Night active text is `#c0caf5`; Solarized active text and focus use `#eee8d5`. Active icons/close controls inherit foreground; hover uses shared tool surface/text roles.

The desktop test measures each visible tab's text and icon, active surface distinction (minimum 1.35:1), label weight, inactive hover (1.2:1), and keyboard focus (3:1). It repeats with focus in another pane; compact tool tabs participate. Screenshots `tabs-normal.png` and `tabs.png` show ordinary selection and keyboard focus respectively. No selection stripe or underline is introduced.

| Theme | Lowest tab text contrast | Active surface difference | Focus ring contrast |
| --- | ---: | ---: | ---: |
| Second Brain | 6.85:1 | 1.66:1 | 5.04:1 |
| Tokyo Night | 6.83:1 | 1.42:1 | 5.04:1 |
| Gruvbox Dark | 5.30:1 | 1.62:1 | 5.38:1 |
| Solarized Dark | 4.86:1 | 1.43:1 | 7.42:1 |

All tab UI checks pass without exceptions. The 12 pinned document-color exceptions remain confined to document roles.


## Search and list hover (0.2.150)

Solarized’s former generic hover was identical to the References/Recent notes background. Its quiet-hover was identical to picker surfaces. Search also reused deliberately muted document-link colors for result matches. Shared list hover now mixes 14% interface text into sidebar and uses the theme’s readable tool-hover foreground; hovered result metadata inherits that foreground. Normal search prose/matches use interface/tool colors. Solarized generic hover uses tool-hover with base2 foreground; file-tree hover/selection and ribbon hover use shared interface roles. Quiet active-tab styling remains unchanged.

Expanded hidden checks measure actual search results, References and Recent notes rows, note-link suggestions, file-tree rows and ribbon buttons across every chooser theme. Text requires 4.5:1, icons 3:1, and hovered background difference 1.2:1. All measurements must be finite; unavailable/invalid measurements cannot pass. The isolated fixture’s search-dialog sequence waits for its scheduled focus restoration before opening another pane.

| Theme | Lowest added text contrast | Lowest added hover difference |
| --- | ---: | ---: |
| second-brain | 6.85:1 | 1.36:1 |
| tokyo-night | 6.12:1 | 1.24:1 |
| gruvbox | 5.30:1 | 1.29:1 |
| solarized | 4.86:1 | 1.21:1 |

All added UI checks pass. Existing document-only exceptions remain 12. Captures per theme in `.impeccable/review/contrast/`: `search-hover.png`, `list-references.png`, and `list-recent.png`. This expands coverage of common interactive surfaces; it is not a claim that every component/state in the app has been certified.
