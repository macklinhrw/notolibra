# Input responsiveness — 0.2.42

The September 22 report was reproducible in a disposable 15,605-word note: keydown-to-next-animation-frame p95 was 154.7 ms with 1,000 other notes, and 158.7 ms without them. Almost every character produced a renderer long task. This isolated the bottleneck to per-edit editor and derived-state work, rather than vault size or disk writes.

CPU profiles identified repeated full-document Markdown parsing for folding/references, synchronous draft search indexing even when the Search pane was inactive, and editor extension reconfiguration caused by changing React callback/setup identities. Moving work into a React deferred render alone did not make synchronous parsing interruptible.

## Changes

- Reuse CodeMirror's incremental Markdown tree for folding; only parse a separate tree for Read or a requested bulk-fold menu.
- Keep editor callbacks and setup stable. Cache active selection line bounds instead of looking them up for every syntax node.
- Extract draft references, tags, aliases, and outline in a DOM-independent worker. One parse runs at a time; each path contributes only its latest draft. Obsolete/closed/renamed draft replies are discarded, and worker lifetime is scoped to the vault.
- Perform unsaved-draft search indexing in a separate worker only for active nonempty search. Its queue contains one running and one newest pending request, settling superseded callers and propagating worker errors. Disk and draft results retain the same merge/exclusion rules.
- Memoize unchanged outline labels, mention snippets, and rich Markdown. Background metadata updates must not recreate unchanged rendered content or remove destination highlights.
- Keep immediate document updates, shared-pane drafts, undo, and autosave scheduling independent of background analysis. Derived metadata catches up asynchronously; disk saves do not wait for it.
- Keep the best tag suggestion selected as asynchronous matches arrive, while preserving explicit keyboard selection.

No note content, spacing, virtualization limits, or save debounce was changed.

## Reproduce

`npm run test:input-latency` builds and opens an isolated Electron instance with a temporary vault. The fixture includes nested lists, headings, wiki links, callouts, and tables. It measures capture-phase keydown to the next renderer animation frame, records long tasks, checks saved bytes and page errors, and enforces p95 below 50 ms. This is a regression ceiling, not the desired latency or a guarantee for every document/device.

Use `INPUT_SEARCH=1 INPUT_DELAY=0 node scripts/test-input-latency.mjs` to exercise rapid typing with live docked search. `INPUT_SECTIONS=20` uses a 3,125-word note; the default 100 sections use 15,605 words. `INPUT_FILES` controls the surrounding vault size. `INPUT_PROFILE=/tmp/input-profile.json` saves a Chromium CPU profile. `SECOND_BRAIN_EXECUTABLE` selects a packaged executable.

Measurements are local synthetic keydown-to-frame timings after opening the vault; they exclude physical keyboard/display hardware latency. Literal zero input latency is not achievable. The purpose is to eliminate avoidable blocking work and catch regressions without disabling live editor features.

## Packaged validation

On this Apple Silicon machine, the final 0.2.42 package produced the following results with 1,000 surrounding notes and 48 sampled keys per run:

| Fixture | p50 | p95 | Maximum sampled delay |
|---|---:|---:|---:|
| 3,125 words | 6.7 ms | 9.6 ms | 14.9 ms |
| 15,605 words | 12.3 ms | 17.0 ms | 21.6 ms |
| 15,605 words, rapid typing + docked search | 12.5 ms | 17.1 ms | 22.0 ms |
| 31,205 words + docked search | 20.7 ms | 26.5 ms | 38.8 ms |

The comparable large-note p95 fell from 154.7 ms to 17.0 ms (89%). No renderer long tasks occurred in the first three runs. The largest fixture recorded one 101 ms background long task outside the sampled input delays, so this is not a claim that all work at arbitrary document sizes is frame-bounded.

All 151 unit tests passed, including worker coalescing, superseded results, disposal and error propagation. Desktop regressions covered search filters/live drafts, tags/page tags, linked mentions, outline, autosave, scrolling at 1380px and 940px, preview click/drag selection, folding, and table interaction. Scrolling measured zero gaps or anchor shifts at either width. These tests also exposed and fixed duplicate sibling React keys during rename, a stale automatic selection in tag suggestions, and Read highlight loss caused by unnecessary Markdown remounts. The outline test now locates the heading text independently of its existing fold button's accessible label.

Packaging used the installed runtime (`npx electron-builder --mac dir --config.electronDist=node_modules/electron/dist`) because the default download route was unavailable. Test runs use disposable vaults and never modify the user's live notes.

The final packaged 0.2.42 app also passed the tag, autosave, and search desktop workflows, including an already-open inline picker receiving a new external tag without another keystroke. Its bundle version was verified as 0.2.42.

## Intermittent spikes — 0.2.45

The follow-up report exposed a gap in the short benchmark: measuring from the
keydown handler omits time the event spends queued behind background work. The
regression now types 12 rounds (444 key events), includes both idle and continuous
save cycles, records event-timestamp-to-frame delay as well as handler-to-frame
delay, and verifies every inserted character and all original note bytes on disk.
The default surrounding vault now contains 10,000 notes. `INPUT_ROUNDS` controls
duration; `INPUT_UNLINKED=1` expands Unlinked mentions alongside `INPUT_SEARCH=1`.
The maximum event-to-frame regression ceiling is 80 ms, in addition to the
existing 50 ms handler-to-frame p95 ceiling. Neither ceiling is a UX target.

Reproduction: `INPUT_SEARCH=1 INPUT_UNLINKED=1 node scripts/test-input-latency.mjs`.
Before the fix it failed with 107.5 ms maximum event-to-frame delay and 82.6 ms
maximum input queue delay. Closing Search and Unlinked mentions still failed at
105.8 ms, isolating the issue from those features.

CPU profiles and successive runs identified:

- Draft-analysis results and save acknowledgements rebuilt the page/tag catalog
  even when names, aliases, tags and paths were unchanged. `TagCatalog` now
  compares those semantic inputs and preserves the picker function and per-folder
  choices. Actual metadata changes still update counts and local resolution.
- The watcher rebroadcast our own acknowledged saves as external changes. That
  caused full vault refreshes and editor extension/preview reconstruction. It now
  reads and compares the actual revision with the acknowledged save; it does not
  ignore events based on a time window. Different bytes, additions, deletions,
  and failures still notify. External edits clear the acknowledgement so a later
  external revert to older bytes is detected too.
- Outline computed an unused saved-text parse even after worker results existed.
  It now uses that fallback only until analysis is available.
- The file tree rebuilt and reset its paths when save timestamps changed, even
  under name sorting. Its invalidation now depends on the selected sort's inputs,
  and unchanged ordered paths retain identity. Time sorting remains responsive.

The same 15,605-word / 10,000-note scenario after these fixes measured 12.3 ms
handler-to-frame p50, 14.9 ms p95, 24.3 ms maximum event-to-frame delay, 4.8 ms
maximum input queue delay, and no renderer long tasks across 444 keys. These are
local synthetic observations, not a literal zero-latency guarantee. Autosave's
400 ms / 2-second schedule and external-conflict protection are unchanged.

Final packaged 0.2.45 validation repeated that scenario: 444 keys, 12.4 ms p50,
15.4 ms p95, 25.9 ms maximum event-to-frame delay, no renderer long tasks, and
exact saved-content verification. All 158 unit tests passed. Desktop checks
passed for autosave (including conflicts, failure/retry, undo and immediate quit),
tag completion, outline navigation/live edits, file reveal/sorting, and separate
linked/unlinked mentions with external updates and vault isolation. Bundle
version was verified as 0.2.45. No user's vault was modified by these tests.

## September 24 responsiveness investigation — 0.2.107

Macklin made immediate-feeling interaction the highest usability priority after
reporting slight input lag and occasional stalls, including scrolling. The
investigation used isolated vaults, not edits to the active personal vault.

The original typing fixture (10,000 notes, 15,605-word rich document, 444 keys,
Search and Unlinked mentions open, normal autosave) captured a 54.4 ms maximum
event-to-next-frame delay. Its old 80 ms ceiling incorrectly accepted this.
Adding a PDF in a second group, with a retained hidden copy of the same editor,
made the stalls repeat reliably: p50 22.6 ms, p95 27.7 ms, worst 99.8 ms and 16
renderer long tasks. CPU samples during the stalls identified repeated mention
sorting and PDF reference resolution during autosave. Profiles also identified
Calendar locale formatting, hidden editor preview rebuilding, and repeated
search/mention list traversal during typing.

Changes:

- Calendar caches month/day labels by displayed month and week-start preference.
- PDF annotation collection rejects fragment-free links before path resolution.
  Encoded source links and the normal relative/rooted resolver remain supported.
- Each note pane retains its sorted mentions when its sources, sort mode and
  relevant source timestamps are unchanged. Actual date/source/sort changes
  invalidate that result; unrelated save acknowledgements do not.
- Mounted hidden editors retain their state/history and reconcile shared content
  on activation, rather than reconstructing previews on every remote keystroke.
  Visible split copies still update immediately.
- Search caches its existing-page check; mentions cache counts and visible rows,
  and stop row construction as soon as the display limit is reached.

Successive controlled runs of the PDF workload measured worst input delays of
77.0 ms after the PDF filter, 57.5 ms after mention-order caching, 36.5 ms after
hidden-editor suspension, and 35.7 ms after the remaining search/list cleanup.
The final source-build run measured p50 13.7 ms, p95 16.2 ms and no renderer long
tasks. Every run checks exact saved content as well as responsiveness.

Scrolling through the rich document at 1380px and 940px window widths, with
10,000 linked source notes and autosave during scrolling, measured frame p95
9.4/9.5 ms and maximum 19.4/21.0 ms on the local high-refresh display. No empty
previews, scroll jumps or height changes were observed. Warm standalone scrolling
was already smooth before these changes; the fixes address measured background
work, not a claim that every possible scrolling issue has been reproduced.

Reproduce after building, with other desktop benchmarks stopped:

```sh
INPUT_PDF=1 INPUT_SEARCH=1 INPUT_UNLINKED=1 node scripts/test-input-latency.mjs
SCROLL_FILES=10000 SCROLL_BACKGROUND_SAVE=1 node scripts/test-note-scrolling.mjs
```

Use `INPUT_PROFILE=/tmp/input.cpuprofile` or
`SCROLL_PROFILE=/tmp/scroll.cpuprofile` for Chromium CPU profiles. The typing
profile includes input samples and long-task timing. Both scripts support
`SECOND_BRAIN_EXECUTABLE` for packaged-app verification. Typing now fails above
50 ms total event delay or 33 ms p95; scrolling fails above 50 ms for any sampled
frame or 33 ms p95. These ceilings are regression guards, not the desired latency.
Tests cover finite synthetic workloads and do not establish zero latency on all
hardware, arbitrary documents, cold PDF pages or simultaneous heavy system load.

Packaged 0.2.107 verification repeated the PDF workload: 444 keys, p50 13.3 ms,
p95 16.0 ms, maximum total input delay 33.7 ms and no renderer long tasks.
Packaged scrolling during autosave measured maximum frame intervals of 17.7 ms
and 20.3 ms, with no geometry changes or empty previews. All 289 unit tests
passed, as did desktop checks for panes (including hidden-editor undo/redo and
shared drafts), Calendar, linked/property mentions, search and PDF controls.
The packaged note-only repeat passed the stricter queued-input p95 and zero-long-
task assertions: total p95 16.6 ms, worst 30.0 ms, zero long tasks across 444 keys.

### Reported daily-note scrolling stalls: investigation still open

September 24: a copied real vault and daily note were exercised with continuous
wheel input in packaged 0.2.108. The reconstructed layout contained six retained
note editors, Calendar above Files, and expanded unlinked mentions. Six alternating
down/up passes measured frame p95 9.2 ms and maximum 9.4 ms when idle, or 25.1 ms
when saving during scrolling, with no 50 ms renderer long tasks. The inspected
live window still reported 0.2.107. This does **not** establish that the user's
reported stalls are fixed: process age, native trackpad/compositor behavior,
external vault writes and the live explorer state were not reproduced exactly.

`scripts/test-scroll-continuous.mjs` complements the stepped scroll test with
continuous wheel events (`SCROLL_WHEEL=1`) or frame-driven scrolling. It checks
frame stalls and that wheel input actually moves the document. `SCROLL_SAVE=1`
adds an edit during the run; `SCROLL_PROFILE` and `SCROLL_SCREENSHOT` optionally
capture local diagnostic artifacts. `SCROLL_VAULT` and `SCROLL_NOTE` select a
read-only source vault/note that are copied into a disposable test directory;
only Markdown/JSON files are copied. The source is never edited. Without these
options the script generates a synthetic note. `SCROLL_WORKSPACE=1` reconstructs
a note group and stacked Calendar/Files groups; `SCROLL_TABS` is an optional JSON
array of additional vault-relative note paths. Do not commit personal copied
content, screenshots or profiles. The script removes its copied vault on exit.
