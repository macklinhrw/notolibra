# Vault index (native app)

October 18, 2026. Macklin asked whether the native app indexes notes as the Electron app does; it didn't. Every feature kept its own index, walked the vault on its own timer and parsed notes again: the reference index (mentions, 1.5 s), the tools index (search, activity, graph, calendar, 2 s), the block index, PDF and EPUB annotations, Organize's reminders (4 s) and tasks (1.5 s), the Files listing (1.5 s), each note pane's watch (1.5 s), and full-vault reads on every note open (the tag catalog) and every rename. Links resolved by a rule of their own in note panes (no aliases, no current-folder preference, the shortest path silently on ambiguity), and a link clicked before the tools index's first scan could create a duplicate note.

The native app now has one index per vault, the counterpart of the Electron app's knowledge worker (`electron/knowledge.ts`, `knowledge-worker.ts`, `vault-files.ts`, `knowledge-cache.ts`), and every feature reads it.

## Where

| Piece | What |
| --- | --- |
| `native/crates/vault_index` (no gpui) | `VaultIndex`: the catalog, the records, the derived indexes, the worker thread, the watcher, the cache. `cargo test -p vault_index` |
| `catalog.rs` | every visible file and folder with its stat stamp (`scanVault`'s walk), entries shared between copies, edits recorded |
| `relink.rs` | which links a catalog change can re-resolve: link keys and the notes holding them |
| `record.rs` | one note read and analysed once (`readNote`'s metadata, `search.update`, `blocks.update`) and its cache encoding |
| `links.rs` | `resolveLink` (`electron/vault-links.ts`) over the catalog; `createReferencedPage`'s naming (`electron/page-links.ts`) |
| `blocks.rs` | the block index (`src/blocks/index.ts`) |
| `watch.rs` | the file watcher and its settling |
| `cache.rs`, `codec.rs` | the SQLite cache (`KnowledgeCache`) and its encoding |
| `native/crates/app/src/index.rs` | `crate::index`: the open vault's index and `IndexService`, the gpui entity that brings change events to the UI thread; `note_catalog` (completion), `create_referenced_page` |
| `note_model::rename::PageResolver` | `pageResolver` (`src/notes/pages.ts`), unchanged; now the only resolver |
| `vault_ops::links` | the one rename/move link planner (`FileOperations` and `moveFile`) |

## What the index holds

- **The catalog:** every visible file and folder, not only notes, with `dev:ino:size:mtime:ctime:birthtime` (nanoseconds; `ctime` moves with every write and rename). Visible as Electron's walk decides: no component starting with `.` or named `node_modules`; symbolic links skipped, never followed. Attachment, PDF, book, code-file and embed lookups read it instead of walking.
- **Notes** are files ending in `.md` in any case, of at most 5 MB (`readNote`'s limit); larger ones stay in the catalog as files, as in Electron's `linkPaths`. Until now some walkers matched `.md` case-sensitively, followed links, missed `node_modules`, or capped notes inconsistently.
- **Per note, from one read and one analysis** (`NoteRecord`): title, revision (SHA-256 prefix), aliases, tags (`extractTags(knowledgeText)`), references (incl. `[[ ]]` in properties), prose blocks for unlinked mentions with a trigram set each, the block page (`BlockIndex`), the search page, reminders (none for drawings, artboards and libraries, as `readNote`), the frontmatter text (Properties, web bookmarks' `url`/`source`), and the rename link targets (`renameLinkTargets`). Each analysis is the one its feature used before, run once per version of the note instead of once per feature.
- **Derived:** `SearchIndex`, `MentionIndex` (now sharing the records' references and building a destination's groups when first asked for, where it used to copy every excerpt twice), `ActivityIndex` with its history, the page resolver, kept page by page (and, lazily, the rename, PDF and book resolvers), the block snapshot, the page options (`pageOptions`, cached per change; a source's targets recomputed only for names more than one note has).

## Links

`VaultIndex::link(from, raw)` is `vault.link`: a generated block id goes to the one block that carries it; everything else is `resolveLink` over the catalog: a wiki link goes to the page resolver first (current folder, then its parents, a unique path suffix, case-insensitive names, aliases; ambiguous is an error, "More than one note matches this page. Use its full vault path."), then the link's path candidates as notes, PDFs and books, code files and other files, then a unique note path ending in the link, then the one file with that name. Note panes, tool panes (Activity's tags), PDFs, books and code links all follow links through it; embeds take their PDF list and file-name lookups from the catalog (they keep Electron's `resolveEmbedPath`/`readAttachment` rules); renames and moves use the rename resolver; completion and Properties use the page options. An unresolved wiki or tag link creates its page in the inbox (`createReferencedPage`: a name that can't be a file name keeps its spelling as an alias; a taken name gets ` - ` and a hash), as Electron's `vault.link` does; until now the native note pane said "No note named …".

A destination's fragment (`#Heading`, `#A#B`, `#^id`) is shown where the note opens (`note_model::anchors`, `anchorPosition`); see native/README.md → Pane workspace → Links to headings and blocks.

Before the first scan finishes, `link` waits for it (up to 2 s, off the UI thread), then resolves against a fresh walk of the vault (paths, no aliases yet), and no page is created while the index isn't ready, so a click never creates a note that exists.

Tests: `crates/vault_index/tests/links.rs` ports the cases of `tests/links.test.ts` and `tests/page-tags.test.ts` (nearest folder, explicit paths without fallback, encoded and Unicode names, attachments and folders, native app URLs, blocked protocols, ambiguity, aliases over a folder of that name, page-option targets resolving back, `createReferencedPage`'s names).

## Following the disk

- **Watcher:** `notify` 8.2 (CC0-1.0), FSEvents on macOS through `fsevent-sys` (MIT), recursive on the vault folder. Events name paths only; a batch is delivered once events stop for 180 ms (Electron's `awaitWriteFinish` threshold), or after 1.5 s of continuous events. The index stats each path and compares it with the catalog (a new folder is walked, a folder's children are reconciled, a missing path leaves with everything under it), then reads only notes whose stamp differs from their record's. Hidden paths are ignored, except `.second-brain/settings.md`, which the app applies (it used to be re-read by every note pane every 1.5 s). When FSEvents reports dropped events (`MustScanSubDirs`) or the watcher errors, the whole vault is compared again (stats only). If no watcher can start, the vault is compared every 10 s instead; that is the only timer left.
- **The app's own writes** go to the index at once: saves (`note_saved`: the bytes on disk are checked against the text, as Electron's `update` checks the digest, and the stamp is recorded), file operations (`moved`, which keeps reference history, and `touched` with every path the operation wrote, created or removed), created pages and notes, Organize's and the bookmarks' writes. The watcher's echo of such a write finds the stamp it already has: one stat, no read.
- **No polling:** the per-feature loops are gone; views subscribe to `IndexService` and look at the change (`Change`: the first scan, structure, any entry with its path, notes changed and removed with their analysis in the index, mention destinations touched, resolution, settings). Draft overlays (Organize, the graph) hear `DraftsChanged` instead of polling drafts. Code documents in the catalog follow its events (others are still looked at every second). Kept: the Bookmarks and Recent files panes' 3 s read of the Electron app's LevelDB (another app's database), the History and Web bookmarks panes' 500–700 ms check of in-memory revision counters, timers that are clocks (Calendar's day, Pomodoro, the unload tick).

## Cache

`<support>/knowledge/<sha256(vault root)>.sqlite` (a verification run's temporary profile), WAL, `synchronous=NORMAL`, `PRAGMA user_version` 1. One row per note: path, the record version (`record::VERSION`, bumped when an analysis or the encoding changes), the stamp, a SHA-256 digest of the payload, and the payload (the record and search page, LZ4-compressed; about 6.7 KB a note). A row whose version or digest doesn't match, or that doesn't decode, or whose stamp differs, is a miss and the note is read; a file that isn't a readable database is moved aside (`.corrupt-<ms>`) and started again; a failed write drops the cache for the session. Reference history lives in the same database (`reference_activity`, `reference_activity_state`, Electron's tables and baseline rule); the tools index's old `activity/<hash>.json` is imported once and renamed `.json.migrated`.

A warm start decodes the rows on a few threads, walks the catalog, and reads only notes whose stamp changed.

## Changes, incrementally

Until the evening of October 18, 2026, adding, removing or renaming a note, or changing an alias, rebuilt the page resolver and resolved every reference in the vault again for mentions (as Electron's `useMentions` does when its resolver changes): 0.6 s at 20,000 notes and 1.8 s at 50,000, on the index's thread, for one file. Macklin asked for it to be incremental. Now a change costs about what it touches:

- **The resolver follows the catalog page by page** (`PageResolver::insert_page`, `remove_page`, `insert_entry`, `remove_entry`): a name more than one page claims keeps its claimants, so removing one gives the name back to the other, and the result is what `PageResolver::new` builds for the changed catalog (`incremental_changes_match_a_fresh_build`). `resolve_state`, Electron's rules, is unchanged.
- **Only links a change can affect are resolved again** (`relink.rs`). The resolver looks a link up only under names ending in the link's last path component (its candidates in the current folder and each parent, with and without `.md`; its path as a unique suffix; the same in any case; aliases). So each link has a key, its last component lowercased; each page has keys, its file name with and without `.md` and its aliases' last components; files and folders, which occupy names, the same. An inverted index from keys to the notes holding such links gives exactly the notes a change can affect; only they are resolved again (`MentionIndex::apply`). Links whose last component the resolver normalizes away (`..`, `.`, a trailing `/`) are resolved again after every catalog change; web links never.
- **When the change set is large** (more than half the notes to resolve again), every reference is resolved at once, on the index's threads, which is then as fast.
- **The rest is proportional to the change too:** the catalog's entries are shared between the copy the index changes and the one views read (a copy costs pointers, not strings), its edits are recorded instead of comparing the two catalogs, search keeps its ranks with gaps so a page joins between its neighbours instead of the whole vault being ranked again, the activity index resolves with the index's resolver instead of building its own, and a note's link keys move only where they changed.
- **Checked:** `incremental_relinking_matches_a_fresh_index` makes every kind of change (a nearer note, an ambiguity resolved and made, an alias added and removed, a missing page created, a folder and an extensionless file occupying names, a folder renamed, a note moved) and compares every link's resolution and every note's mentions with a fresh index of the same vault; the link parity tests are unchanged.

| From hearing of the change to it applied (`cargo test -p vault_index --test timings changes -- --ignored --nocapture`) | 20,000 notes, before | after | 50,000 notes, before | after |
| --- | --- | --- | --- | --- |
| A prose edit | 10–23 ms | 0.6–1.3 ms | 35–43 ms | 1.2–4.9 ms |
| A new link in a note | 10–13 ms | 0.6–0.8 ms | 36 ms | 1.2–1.5 ms |
| A new note | 594–596 ms | 0.3–0.4 ms | 1,775–1,818 ms | 0.8–1.0 ms |
| An alias added | 599–606 ms | 1.0–1.2 ms | 1,785–1,787 ms | 1.7–1.8 ms |
| A note deleted | 584–601 ms | 1.0–1.2 ms | 1,778–1,810 ms | 1.4–1.5 ms |
| A note renamed | 581 ms | 1.2–1.6 ms | 1,807–1,823 ms | 2.0–2.4 ms |
| A folder moved (500 notes at 20,000; 1,250 at 50,000) | ≥ 590 ms (72 notes) | 246–254 ms | ≥ 1,873 ms (179 notes) | 712–737 ms |
| 5,000 notes rewritten (a checkout), and reverted | 555–560 ms | 561–595 ms | 611–651 ms | 614–640 ms |

The first and warm scans are unchanged within measurement (3.0 s cold and 1.3 s warm at 20,000 notes; 7.4 s and 3.9 s at 50,000); keying every link adds 60–150 ms to them.

## Threads and the UI thread

One worker thread per vault applies changes in order (the scan, watcher batches, saves, moves), reading and analysing notes on up to eight threads, and holds the state's write lock only to apply results. Queries run on any thread under the read lock. The UI thread never waits on it: link following, mentions, tags, completion, Organize, PDFs and books query off the UI thread; views on the UI thread read the catalog the latest change event brought (`Index::shown_catalog`) or `catalog_now()` (no wait), and `IndexService` takes nothing from the index under its lock.

Indexes wait to start until the browser engine has initialised (`vault_index::hold`/`release` around `browser_engine::initialize`): Chromium installs its allocator shim into the running process, and threads allocating meanwhile crashed it (`allocator_shim_apple.cc: No zone found`), which the index's first scan, starting during app launch, did on its first try.

The open vault's index lives until another vault opens (`crate::index::open`); short-lived handles don't close it.

## Measurements

Development build, hidden window (`NOTOLIBRA_CAPTURE` with `NOTOLIBRA_HOVER_TEST=hold` on `about:blank`), M3 Max, load average 10–12 from other builds. Vaults from `archive/electron/scripts/native-editor/index-vault.py` (folders, frontmatter tags and aliases, wiki and Markdown links with repeated names, block ids, reminders, attachments); deleted afterwards.

**In the app** (main process; "before" is the build of October 18 before this change, which ran only the reference index and Files with the default layout; idle is CPU time over 30 s once startup settled):

| | Before | After |
| --- | --- | --- |
| 20,000 notes: first scan (mentions only before; everything after) | 5.6–5.75 s | 4.1–4.3 s cold, 1.9–2.0 s warm (cache) |
| 20,000 notes: idle CPU over 30 s | 4.3–4.35 s (14 %) | 0.75–1.35 s (3–4 %; an empty vault's is 0.75 s; the index does nothing: no reads, no events) |
| 20,000 notes: RSS | 2,015 MB | 1,754–1,919 MB cold, 1,508–1,552 MB warm |
| 50,000 notes: first scan | 14.7 s | 10.6 s cold, 5.1 s warm |
| 50,000 notes: idle CPU over 30 s | 8.4 s (28 %) | 1.3–1.4 s |
| 50,000 notes: RSS | 4,550 MB | 3,884 MB cold, 3,245 MB warm |
| Demo vault: idle CPU / RSS | 0.70 s / 301 MB | 0.75 s / 295 MB |
| Opening a note, background work (20,000 notes) | the tag catalog read every note (1.3–1.4 s), plus walks for blocks and mentions | 3 ms of tags, 5 ms of mentions |
| A note written by another program, to the open note's linked mentions | up to 1.5 s (the next watch) | 195 ms (180 ms of it settling) |

**The index alone** (`VAULT_INDEX_VAULT=<vault> cargo test -p vault_index --test timings -- --ignored --nocapture`):

| | 20,000 notes | 50,000 notes |
| --- | --- | --- |
| Cold scan (read, analyse, index, write cache) | 3.4–4.2 s | 8.0–9.6 s |
| Warm scan (from the cache) | 1.3–1.4 s | 3.6 s |
| Rescan with nothing changed | 60–70 ms, nothing read | 160–170 ms |
| Cache on disk | 131 MB | 329 MB |
| Tag catalog for `#` completion, per note open | 3 ms (before: every note read, 1,330–1,400 ms) | 7–9 ms (before: 3,550–3,700 ms) |
| Rename candidates (only they are read) | 30 ms, 13 notes (before: every note read on the UI thread) | 80 ms |
| Linked mentions of a note | < 0.01 ms | < 0.01 ms |
| Unlinked mentions of a note | 4–6 ms (before: 39–52 ms) | 13–21 ms |
| Search query | 10–17 ms | 28–47 ms |
| Following a link | 0.002 ms | 0.002 ms |
| RSS added by the index | 1.3–1.45 GB | 3.2–3.5 GB |

Unlinked mentions and search look only at blocks whose 512-bit trigram set holds the query's trigrams (Electron narrows with trigram postings; a set per block finds the same candidates in 64 bytes); the remaining search time is page scoring, which matches every note's names and path as `pageScore` does.

## Deliberate deviations from Electron

- Stamps include nanosecond `ctime` and the inode, and the watcher's echo of an app save is suppressed by the stamp the save recorded (Electron re-reads the note and compares its revision). App saves still read the bytes back once to confirm them.
- Watcher batches settle as a whole (180 ms of quiet, 1.5 s at most) rather than per file (`awaitWriteFinish`) followed by a 150 ms notification debounce.
- The catalog holds every visible file (Electron's watcher ignores most non-note files); the explorer, attachments and code files need them.
- Mentions, tags (page options) and the graph's catalog are built in the index rather than the renderer, from the same inputs.
- The Files explorer re-lists the disk at once after its own operations (as before), and follows the index for everything else.
- `createReferencedPage`'s 90-character cut counts characters, not UTF-16 units.

## Not yet

Linux (inotify) and Windows watchers are untested. Memory: excerpts' previews are computed eagerly (as Electron's), and paths are stored per index rather than interned; computing previews on demand would save about a fifth. Search's page scoring is linear in the vault.
