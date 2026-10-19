# Vault startup performance

Version 0.2.85, September 23, 2026.

Opening an existing vault and restoring it on launch must become usable promptly, with its complete metadata and search index available when the editor appears. Files remain authoritative; startup does not modify note bodies or reuse an unvalidated disk snapshot.

The initial scan previously awaited each file in sequence, retained all complete note bodies until the scan ended, repeatedly parsed YAML for different metadata consumers, and parsed Markdown separately for references and search. The scan now overlaps up to 16 independent safe reads, indexes each completed note, and retains only its metadata in the returned snapshot. Workers stop accepting work after an error and finish outstanding reads before the scan rejects. Path checks, symlink rejection, size limits, stable sorting and watcher behavior remain in place.

Frontmatter inspection and read-only CommonMark analysis each retain only their most recent input/result. The metadata and search consumers can share parsing for the same bytes. Changed input is re-parsed; neither cache grows with vault size. This version introduced no background partial index or persistent cache; since 0.2.122 the knowledge worker (`electron/knowledge-worker.ts`) indexes off the main and renderer threads and keeps a persistent SQLite cache of each note's analysis with its filesystem stamp (`electron/knowledge-cache.ts`), so a warm start reads only changed notes ([block system](block-system.md)). The native app's equivalent is the vault index ([vault-index.md](vault-index.md)).

## Local measurements

`npm run test:startup-speed` generates a disposable 10,001-note vault with YAML, aliases, tags, wiki links and searchable body text. It measures from the Open action to a visible editor, then closes and relaunches the app using isolated settings. Search must find the final numbered fixture immediately in both runs.

| Phase | Before | After |
| --- | ---: | ---: |
| Launch to welcome screen | 602 ms | 566 ms |
| Open vault to editor | 6,447 ms | 3,521 ms |
| Relaunch and restore vault to editor | 7,555 ms | 3,889 ms |

A second baseline measured 6,506 ms / 7,121 ms, and a preceding optimized run measured 3,479 ms / 3,860 ms. The reduction is roughly 45–49%, primarily in vault processing; the small welcome-screen difference is measurement noise. These are local Electron test runs with OS filesystem caches, not cold-disk guarantees or measurements of the user's private vault. An exploratory fixture with ten times more repeated wiki references terminated the test app and is not covered by this improvement claim.

The regression budgets are 4.5 seconds for opening and 5 seconds for complete app/vault restoration. `STARTUP_BUDGET_MS` and `RESTORE_BUDGET_MS` can accommodate slower test machines. An initial exploratory 2-second target was not reached; the final budget catches the measured former behavior while allowing machine variation. Further reductions for very large vaults may require moving indexing off the main process or a validated persistent derived index.

Validation: all 248 unit tests pass, including scan completeness, frontmatter invalidation, search/reference behavior, file safety and filesystem-watch reconciliation. The desktop benchmark passes with the full index available at first editor display.
