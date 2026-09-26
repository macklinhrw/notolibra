# Filename rename responsiveness — 0.2.108

The September 24 report reproduced with an isolated Electron vault: committing the filename took 1,535 / 1,476 / 1,471 ms with 1,000 unrelated notes and one backlink. The old path scanned the vault, reread every note, parsed every body again, and resolved ordinary Markdown destinations through the filesystem. Each missing destination could enumerate the vault again. The renderer waited for this work before changing its tab, breadcrumb and explorer filename.

## Changes

- Keep metadata and rename target lists in a vault-scoped scan cache. Each reconciliation still enumerates disk and validates device, inode, size, modification time, change time and birth time. Read/parse changed or newly added files; remove deleted entries. Cache entries contain metadata and link targets, not full note bodies.
- Share candidate extraction with the destination rewriter, including unused reference definitions, wiki links, embeds and page-backed tags. Check open drafts independently of disk candidates so unsaved-only references are not missed.
- Resolve against one freshly reconciled page catalog instead of doing filesystem lookup for every link. Only candidate notes and drafts enter the rewrite planner. Preserve revision checks, exclusive destination creation, rollback on failure, collision rejection and unsaved content.
- Keep the rename reconciliation cache separate from the search-index refresh cache, so an external change discovered while planning cannot be incorrectly skipped by the next search refresh.
- Apply returned changes directly to renderer and host catalogs, including attachment/completion paths. Acknowledge exact locally written revisions and the old-path removal instead of starting another vault refresh for the same rename. Unrelated external edits still notify the renderer and refresh search.

Enter or blur still commits; Escape cancels. The displayed new path corresponds to a completed disk rename, not an optimistic label. No user vault was used or modified by these tests.

## Measurements

Same machine, temporary vaults, three consecutive renames. Each filler note has a different heading, roughly 1 KB of text, and an unresolved Markdown link. One other note links to the renamed file. The timer runs from Enter through the next frame containing the new note path, tab title and explorer filename. The final harness also requires the breadcrumb to match. After every measurement it verifies the actual file body and repaired backlink on disk.

| Workload | Commit to updated UI |
| --- | --- |
| 1,002 notes, before | 1,535 / 1,476 / 1,471 ms |
| 1,002 notes, after | 48 / 40 / 42 ms |
| 10,002 notes, after | 245 / 228 / 220 ms |
| Packaged 0.2.108, 1,002 notes (including breadcrumb assertion) | 46 / 40 / 40 ms |
| Packaged 0.2.108, 10,002 notes | 239 / 223 / 218 ms |

Run `npm run test:rename-speed`; `RENAME_FILES=1000` selects the comparison workload. `SECOND_BRAIN_EXECUTABLE` can point to the packaged executable. The 300 ms ceiling at 10,000 surrounding notes is a regression guard, not an ideal interaction target or a universal guarantee. Very large numbers of actual backlinks still require safe writes proportional to the affected files.

## Correctness verification

All 293 unit tests passed. New regressions cover unchanged metadata reuse, same-length external edits with restored timestamps, inode replacement, deletion, new aliases and backlinks before a watcher refresh, unused definitions, draft-only references and external conflicts. A live filesystem watcher check verifies that local rename events do not trigger redundant refreshes while later external edits/deletion still do.

The desktop filename-editing suite passed cancellation, empty names, collisions, Unicode, dirty text, real disk rename, backlinks, history, saving, Read mode, stable split-pane identities and persisted layout. The TypeScript/production build passed.

Startup verification also passed: opening the 10,001-note fully indexed fixture took 4.35 seconds; relaunch and restore took 4.98 seconds, within the existing 4.5/5-second guards. Search included the final fixture note immediately on editor readiness.
