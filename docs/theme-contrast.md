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


## Feeds and the contrast sweep (0.2.210)

**Reported September 28, 2026.** Macklin sent a screenshot of Discover in Solarized. The Latest posts links were hard to read, and he asked for a fix plus a check that catches this kind of theme contrast problem.

**Cause.** Feeds drew its links with `--note-link`. That is Solarized's pinned blue: 4.08:1 on the note surface. Over a hovered Discover card it drops to 3.37:1. The pinned-color exception covers the note document only, but no check covered Feeds. Each earlier probe measured selectors chosen for one surface, and Feeds arrived without one.

**The sweep.** `archive/electron/scripts/test-theme-sweep.mjs` is part of `npm run test:theme-contrast` and `npm run test:themes`. It runs in a hidden window against a temporary vault, with the page clock fixed at September 24, 2026.

- **Coverage.** Every theme in the chooser, every section of Settings, the window, the launcher, and every applet the launcher offers. New themes, applets and controls are covered without writing a probe.
- **Hover.** Each surface is measured at rest, then with one control of each kind hovered. That control's row, list item or option is measured while hovered.
- **What it measures.** Every visible text element, each placeholder, and the icon of each icon-only control, against the background colors actually beneath it. It composites alpha and group opacity.
- **Thresholds.** 4.5:1 for text (3:1 for large text), and 3:1 for icons.
- **Feeds states.** A followed feed and a feed that fails to load; an expanded Discover preview, at rest and in a hovered card; an open, starred, unread article with a link, code block, quotation and caption; and the Mark all as read notice.
- **Not measured.** Rendered note content (`.cm-editor`, `.markdown`). `test-theme-contrast.mjs` covers that palette with its pinned exceptions. Text over a background image, such as the Schedule's hour lines, is measured against the colors beneath the image and noted in the report.
- **Outputs.** The report is `/tmp/brain-theme-sweep.json`. Feeds captures are `feeds-discover.png` and `feeds-notice.png` under `.impeccable/review/contrast/<theme>/`.

**Feeds fixes:**

- **Links.** Discover previews, "Read on …" and links inside articles use the new `--interface-link` role (see [theme references](theme-references.md#interface-links-02210)). The lowest Feeds link is now 7.60:1 in Second Brain, 9.74:1 in Tokyo Night, 4.73:1 in Gruvbox and 5.27:1 in Solarized, hovered cards included.
- **Resting fills.** Topic chips, badges, Following, Save as note, the Unread/All filter and code blocks rest on 60% of the hover fill, the fill that Discover cards already use on hover. On the full fill, Gruvbox and Solarized secondary text was 4.0–4.2:1. Labels over a hovered card take the hover foreground.
- **Rows.** Hovered and selected article rows give their metadata the row's foreground, as search results do. Sidebar rows use the list hover and tool active roles, as the Tasks sidebar does. In Solarized the current view was previously invisible, because its fill matched the sidebar.
- **Filled controls.** The selected topic chip uses the primary button fill. Tokyo Night's accent under white ink was 2.5:1.
- **Other elements.** The inactive-feed badge keeps a warning tint and ring with ordinary text, because Solarized yellow text is under 4.5:1 on any tint. The notice's Undo uses the tool active text role. Monogram feed icons are darker (32% lightness) so their white letter reads for any hue. The reader's keyboard hint loses its extra opacity.

**App-wide fixes.** These follow conventions the app already had:

- **Primary buttons on hover.** The generic button hover set their text to `--hover-text`, which is 1.0:1 (Gruvbox) to 4.36:1 (Tokyo Night) on the primary fill. Discover's Follow and Settings' Save note settings showed it. They now keep the accent ink.
- **Pomodoro Start.** It uses the primary button fill while focusing (Tokyo Night was 2.5:1, Solarized 4.08:1; now 6.44:1 and 4.75:1) and green with dark ink during breaks. The phase switcher uses the lighter resting fill.
- **Properties and Chat.** Note properties take `--note-secondary` for their muted role, as linked mentions do, so property names, Add property and placeholders are readable. Chat's empty-state hints use the same role.
- **Hover text.** Breadcrumb buttons use the hover foreground, and a hovered mentions heading gives its count the same color.
- **Drawing.** Pressed drawing tools and chips use the primary button fill. The canvas hint loses its extra opacity.

**Known failures (ledger).** The sweep found 56 more element/theme failures outside Feeds, each needing a palette decision. `test-theme-sweep.mjs` lists them with their measured floors. Every run prints them, a lower ratio fails, and an entry that stops failing must be deleted. Any failure not in the ledger fails the test, so they cannot hide new problems. By cause:

| Cause | Where | Themes | Lowest |
| --- | --- | --- | ---: |
| Red (`--danger`) as text, or as a fill under sidebar-colored text | Tasks: Add task, Overdue, overdue dates. Schedule: Overdue, today's weekday and date | Tokyo Night, Gruvbox, Solarized | 2.33:1 |
| Secondary text on hover-colored fills, chips and events | Settings → Notifications buttons, Ebook reader sort, Drawing options, Tasks counts and labels, Schedule chips and events | Gruvbox, Solarized (Tokyo Night: Schedule events) | 2.67:1 |
| Pinned document link on tinted property and tag chips | Note properties | Gruvbox, Solarized | 3.64:1 |
| Note text on the dialog surface | Settings → Appearance preview | Solarized | 4.11:1 |

Solarized is the hard case. Base1, its brightest ordinary text, reaches 4.5:1 only on surfaces within about 1.25:1 of base03; base02 is already 1.15:1. A visible fill on base02 therefore needs base2 text, a darker inset fill, or an outline instead of a fill. Solarized and Gruvbox reds need a lighter tint to be readable as text.

The final run made about 5,240 measurements across 4 themes. Every Feeds element passes, and outside the ledger nothing fails. This is coverage of what the fixture shows, not a certification of every state. Menus, dialogs other than Settings, drag states and error states other than Feeds' are not opened.
