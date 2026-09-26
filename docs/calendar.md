# Calendar sidebar

Version 0.2.73, September 23, 2026.

Calendar is a dockable tab beside Outline, available from the existing workspace tool menu. The right-sidebar button hides/reopens both tools. Existing layouts gain the Calendar tab once; closing it stays respected. Month selection persists with the pane. Opening a different dated note brings its month into view, while scrolling that note does not rerender the calendar.

## Daily notes

- A six-week local-date grid with Sunday-first default, preceding/following month days, previous/next month and Today controls. Today changes only the calendar view, without creating a note.
- Daily note filenames follow the configured daily folder and Moment filename format. Files outside that destination are not selected just because their basenames resemble dates. Dates are calculated at local noon, avoiding UTC/DST day shifts.
- One dot means a daily note exists; it is a presence indicator, not a word-count meter. Today has accent text, and the active daily note has a selected background.
- Dates open existing notes without rewriting them. An existing configured path is opened unchanged. Cmd/Ctrl/middle-click uses the app's existing separate/background-tab behavior.
- A missing date offers a creation dialog with the configured destination. The host validates the date/vault, serializes creation, checks existing notes again, and incrementally updates indexes. Simultaneous opens do not create duplicate files. No vault-wide read is needed after initial indexing.
- Keyboard: arrows move by day/week, Home/End move within the week, Page Up/Down move months, Enter/Space opens the focused date. Controls fit a 180px sidebar.

## Settings → Calendar

Start week on Sunday or Monday; confirm before creating a daily note; show daily note indicators. Preferences persist in the vault's normal settings Markdown. Settings → Notes & templates configures daily/review folders, custom date formats and templates, with Obsidian defaults and Templater compatibility. Calendar includes Open today and enabled weekly/monthly/quarterly/yearly review buttons using the selected date. Writing-volume dots are not implemented.

## Reference and validation

Visual reference: user screenshot supplied September 23, 2026. Behavior reference: [Obsidian Calendar README](https://github.com/liamcain/obsidian-calendar-plugin), consulted September 23, 2026. Existing local Obsidian configuration was inspected read-only: journal folder, default date format, confirmation enabled, weekly calendar column disabled. No plugin source was imported.

`npm run test:calendar` uses an isolated temporary vault to check existing configured dates, ignored out-of-folder duplicates, cancellation, creation, keyboard month boundaries, indicators, settings, narrow layout, month restoration, and right-sidebar toggling. Unit tests cover leap years, invalid dates, index construction, settings validation, concurrent opens, unrelated I/O avoidance, and cross-vault rejection. `npm run test:outline` checks the existing sidebar's navigation, resizing and drag behavior alongside Calendar.
