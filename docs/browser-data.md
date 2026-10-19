# Browser data: history, bookmarks and importing

**Status:** native app (`native/`), October 18, 2026. Macklin asked to import everything from Zen and for "the implementations [to be] sound and good foundations for future code". This document covers history, bookmarks, the import framework and Zen's history, bookmarks and open tabs. Cookies, site storage, passwords, autofill and form history are being built at the same time against the same framework; they add their own sections here.

The model and storage are in `native/crates/browser_data`, a crate without gpui, so every platform's app shares them (`cargo test -p browser_data`). The interface is in `native/crates/app/src/browsing/`.

## Where the data lives

One SQLite database, `browser-data.sqlite`, in the app's support folder (`~/Library/Application Support/Notolibra Native Prototype/`; a verification run's temporary profile). SQLite is the bundled build (`rusqlite`'s `bundled` feature), so every platform reads the same file.

- **History is not notes.** It is high-volume (Macklin's Zen profile has tens of thousands of pages), private, and changes on every page load; as files it would flood the vault, its search index and sync, and Markdown can't answer "most frecent pages matching `rus`" in a millisecond. It stays operational data, which [product-design.md §2](product-design.md#2-markdown-authority-and-operational-state) allows ("operational storage is allowed … synchronization history").
- **Bookmarks are notes** (decided by Macklin, October 18, 2026: "bookmarks should live as notes"; this replaced a first version that kept a bookmark tree in the store with a note export). The vault is where bookmarks live; the store keeps only a derived copy for ranking and import provenance ([Bookmarks](#bookmarks)).
- **The schema is versioned from day one** (`store.rs`): `PRAGMA user_version` is the version; `MIGRATIONS` holds one step per version, each in its own transaction, run in order at open. A database from a newer app is refused, not misread. Tests cover a fresh database, a reopen, an old database with unrelated tables, and a newer one.
- **Version 2** (October 18, 2026) retired the bookmark tree: its tables were renamed `legacy_bookmarks`/`legacy_bookmark_tags`; the app writes what they held into the open vault as notes once, then drops them. It added `bookmark_index` (the derived copy) and `places.key` (each place's normalized address), and turned bookmark provenance into source GUID → address. Migration steps can be SQL or Rust now.
- **Sync hooks:** every entry has a 12-character GUID (Firefox's format). Each change to a place's visits or an imported session writes `(entity, guid, seq, deleted)` to `changes`, one row per entity, so the log stays as small as the data. A future sync reads `Store::changes_since(seq)`. `Store::revision()` counts this process's changes; views poll it to refresh.

## History

- **Places and visits** (`history.rs`), as Firefox models them: a place per address (title, host, visit and typed counts, last visit, frecency, hidden, icon) and its visits (time, transition). Visits are unique per place and millisecond, which is what makes re-imports idempotent.
- **Recording** (`tracker.rs`, `browsing/recorder.rs`): the engine reports main-frame navigations starting and committing, and the page's address and title. A commit is a visit to the committed address; an address change with nothing loading is a same-document navigation (YouTube, `pushState`), also a visit, as Firefox records them; titles that arrive later update the place. Only `http`, `https`, `file` and `ftp` are kept. The app announces what it started itself: Enter in the address bar or a suggestion is **typed**, a bookmark opened from Web bookmarks is **bookmark**, the reload button is **reload**; anything else is a **link**.
- **Not recorded:** when Settings → Web pages → "Remember browsing history" is off; verification runs record into their own temporary store, never the real one; a future private window gets an in-memory store (`Store::in_memory`), or none.
- **Frecency** (`frecency.rs`): each visit is worth Firefox's bonus for its transition (typed 2000, link 100, bookmark 75, permanent redirect 50, others 0) and halves every 30 days; a bookmark adds 140 as if visited when it was made. Because every score decays at the same rate, the store keeps `ln(score at 2020-01-01)`: rankings never need recomputing as time passes (Firefox recomputes in idle time), a visit is one log-add, and the numbers stay small.
- **Suggestions** (`suggest.rs`): every typed word must appear in the address, title, a bookmark's title or tags. Candidates come from the frecency index in order, so common queries stop early; a title starting with the input counts double, and the most frecent page whose address starts with the input goes first, as Firefox's autofill puts it. On 100,000 places: 0.2–0.9 ms for queries with matches, 35 ms for one that matches nothing (it scans everything), so queries run off the UI thread.
- **The History view** (`browsing/history_view.rs`, ⇧⌘H, Applets → History): places by last visit, grouped by day, with a search field; opening, deleting an entry, forgetting a site, and Clear history… (the last hour, today, everything).

## Bookmarks

A bookmark is a note in the vault (`browser_data::bookmark_notes`, `app/src/browsing/notes.rs`), readable in Obsidian and the Electron app:

```markdown
---
url: "https://www.rust-lang.org/"
date: "2026-10-18"
tags:
  - lang
aliases: []
related:
  - "[[2026-10-18]]"
---
```

- **The note:** the page's title is the file name (filename punctuation and the characters that break `[[links]]`, `# ^ [ ] |`, removed; at most 100 characters, cut at a word; the host when the page has no title; `Title 2.md` and so on when the name is taken, never overwriting). `url` is the address. The other properties are the vault's new-note ones (docs/note-creation.md: `date`, `tags`, `aliases`, `related` to that day's daily note), as the Feeds applet's saved articles have them. Imported notes keep `url`, `date` (when the bookmark was made) and `tags` only: a `related` link to thousands of past daily notes would fill the vault with unresolved links. The body is the user's; the app leaves it empty.
- **The bookmarks folder:** `webBookmarksFolder` in `.second-brain/settings.md`, `Web bookmarks` by default (Settings → Web pages → Web bookmarks folder). Not `Bookmarks`, which would read as the Electron app's Bookmarks tool (saved notes and folders). Bookmarks don't start in the inbox ([product-design.md §3](product-design.md#3-creation-promotion-and-filing)): like Book notes, Feeds and Tasks, they are an applet's notes with a folder of their own. The Electron app ignores the key (its settings schema drops keys it doesn't know). A folder move in Files doesn't update this setting yet (the moved-keys list belongs to `vault_ops` and the Electron app).
- **Any note anywhere counts.** A note with a web `url` property (or a web `source` property: the Feeds applet's saved articles and Obsidian Web Clipper's notes) stars its page, wherever it is: a note written about a page is a bookmark of it, and moving a bookmark out of the folder doesn't un-bookmark it. `source` counts only when it's an `http(s)` address, since vaults also use it for `source: "[[Book]]"`. Only web addresses: bookmarklets (`javascript:`) and `place:` searches aren't pages.
- **Folders** are vault folders; separators are dropped; order is the vault's sort (Files' name order), not the source's. Firefox's positions can't survive as file names without numbering them.
- **The index** (`BookmarkIndex`) is derived, in memory: for each bookmark note its address, name, tags and date, and a lookup by normalized address (`url::normalize`: scheme and host lowercased, default port dropped, an empty path as `/`, an empty `#` dropped; path, query and fragment kept). It never walks the vault. The vault's shared reference index already stats every note on its 1.5 s walk; it now reports the notes each scan found changed or gone (`ReferenceIndex::subscribe`), and the bookmark index reads only those notes' first 64 KB. The app's own writes (the star, its editor, imports, Files' operations) update it at once, and notes the app wrote that go before the walk saw them are dropped each round. When a shared per-vault index with a file watcher arrives, it calls the same `notes_changed(changed, removed)`. So renames, moves and deletions in Files or Finder show within the walk's 1.5 s.
- **The store's copy** (`bookmark_index` table, `Store::sync_bookmarks`) follows the index: one row per address, so suggestions rank bookmarks with history in one query and a bookmarked place gets its frecency bonus. It is rebuildable and never read as the bookmarks.
- **The star** in the browser toolbar and ⌘D (while a page has focus): makes the page's note in the bookmarks folder and opens the editor, or opens the editor for the page's note. The editor (a popover; a dialog from Web bookmarks): name, folder (the bookmarks folder and its folders), tags, Open note, Move to Trash, Done. Tags are rewritten in the note's properties (every other byte kept); a new name or folder is a move through the vault's file operations, which rewrites links to the note. **Move to Trash** un-stars the page: the note goes to the system Trash through the same operations as Files' Move to Trash, so ⌘Z in Files undoes it (`explorer::operations`, now one per vault, shared). It asks first when the note has text of its own; an empty bookmark note goes at once, as un-starring does in browsers.
- **Web bookmarks** (`browsing/bookmarks_view.rs`, ⇧⌘O, Applets → Web bookmarks) is kept beside Files: bookmark notes can be anywhere in the vault, and here they open as pages (a bookmark visit; ⌘-click a new tab). Notes are grouped by folder (the bookmarks folder's first), folders fold, a search matches name, address and tags, and the menu has Open page, Open in new tab, Open note, Edit… and Move to Trash (with a confirmation naming the page it un-stars).
- **Export to a note** is gone: the bookmarks are notes.

## Importing

**Framework** (`browser_data::import`): one `Importer` per (browser family, data kind), registered in one `Registry`; `discover(home)` finds every profile of every known browser; `Registry::available(profile)` probes what each importer can bring; `Registry::run(request, …)` runs the chosen kinds in a fixed order (bookmarks, history, open tabs, passwords, cookies, site storage, autofill, form history) on a background thread and returns one report.

### The importer contract

The full text is the module documentation of `native/crates/browser_data/src/import/mod.rs`. In short:

1. **Registering:** `crates/app/src/browsing/import.rs`, `registry()`: `registry.register(Arc::new(MyImporter::new(destination)))`. The importer is built with its destination (the engine's profile, a password store) and keeps it. One per (`family()`, `kind()`); `DataKind` already has `Passwords`, `Cookies`, `SiteStorage`, `Autofill` and `FormHistory`.
2. **Never write the source profile.** Read through `ImportContext`: `sqlite("cookies.sqlite")` copies the database with its `-wal` into a private (0700) temporary folder, opens the copy and makes it query-only; `file("logins.json")`, `dir("storage/default")` copy other files. Copies are shared by the run's importers and removed when it ends. Use `browser_data::rusqlite` for the same SQLite.
3. **Idempotent:** key on the source's stable identifiers with `cx.source_key()` (`"zen:<profile folder>"`), or natural keys; update in place.
4. **Progress and cancelling:** `cx.progress(done, total)` every few hundred items; `cx.check_cancelled()?` between batches; write in transactions.
5. **Off the UI thread:** `import` runs on the import's thread; marshal main-thread work (engine calls) yourself and wait for it.
6. **Fail per kind:** return `ImportError` for your kind only; user-facing notes go in `Outcome::notes`.
7. **No secrets in logs or reports;** no page addresses either.
8. **Ask, don't guess:** `cx.ask(Question::Secret { … })` for a Firefox primary password; `None` means declined.

`Importer::probe` must be cheap and read-only too.

### Profiles

- **Firefox family** (Zen, Firefox, LibreWolf, Floorp, Waterfox): `profiles.ini` (`[ProfileN]` `Path`/`IsRelative`/`Name`; each `[Install…]` section's `Default` is the profile that installation opens, else the legacy `Default=1`) and `installs.ini`. Firefox 138's selectable profiles (`Profile Groups/*.sqlite`) aren't listed yet beyond the group's own profile.
- **Chromium family** (Chrome, Arc, Brave, Helium, Edge): `Local State`'s `profile.info_cache`. Discovered, with no importers yet; adding one is one more `Importer` with `Family::Chromium`.
- Discovery reads only these index files.

### Reading a running Zen

Zen keeps `places.sqlite` in WAL mode with an exclusive lock, and its latest writes are in `places.sqlite-wal`. The snapshot copies the database and its WAL (not the `-shm`, an index SQLite rebuilds), retries until neither file changed during the copy, requires `PRAGMA quick_check` to pass, and opens the private copy, where SQLite replays the WAL. The test `copies_a_live_wal_database_without_touching_it` checks rows that exist only in a live writer's WAL arrive and that the source's three files are byte for byte unchanged; the import tests check every file of the synthetic profile is unchanged.

### Firefox readers

- **History** (`moz_places`, `moz_historyvisits`; PRTime microseconds): every visit with its type; frames (`EMBED`, `FRAMED_LINK`) and downloads are left out, as Firefox's own History view leaves them; hidden places (redirect sources) stay hidden; `about:`, `place:` and other browser addresses are left out.
- **Bookmarks** (`moz_bookmarks`): the four roots by GUID (or `moz_bookmarks_roots` before Firefox 29), folders, separators and order; tags from the tags root's folders; `place:` saved searches ("Most visited") left out and counted in the report.
- **Bookmarks become notes** (`bookmark_notes::write_tree`, the same writer the old store's tree migrates through). The toolbar's and Other bookmarks' entries go straight into the bookmarks folder, where the star puts bookmarks too; the bookmarks menu (in Firefox mostly its own default folders) and mobile bookmarks into `Bookmarks menu/` and `Mobile bookmarks/` inside it; bookmark folders become vault folders. A page with a note already (anywhere, from an earlier import, the star, or written by hand) gets no second note, and isn't changed, so duplicates in the source collapse too. **Re-importing:** the store remembers the address each source bookmark became (`import_map`, `bookmark-url`), not the note's path, so a note renamed or moved since is still recognised; one deleted since stays deleted. The notes carry no hidden ID: provenance stays out of the vault. Notes are written one at a time with `create_new` (nothing is ever overwritten), progress every 100 and cancel between them; the index learns each one directly, so thousands don't wait for the walk, and the walk itself only reads them once.
- **Icons** (`favicons.sqlite`): for imported pages, the smallest PNG at least 32 px wide, else the largest; SVG and other formats are skipped, since the app draws PNG.
- **Defensive about versions:** optional columns are used only if `PRAGMA table_info` lists them; malformed session values are skipped, not fatal. Written against Zen 1.23b / Firefox places schema 87 (confirmed on a temporary copy of the real profile's schema, `PRAGMA user_version` and table list only, and on a fresh profile Zen made headless in its own temporary folder). Tested against that schema and a pre-Firefox 29 one.

### Open tabs and Zen's spaces

- **Files:** `zen-sessions.jsonlz4` (Zen's own: `spaces`, `tabs` naming their space, `folders`), and Firefox's `sessionstore-backups/recovery.jsonlz4`, `sessionstore.jsonlz4`, `recovery.baklz4`, `previous.jsonlz4`. The newest readable one wins (`lastCollected` against `session.lastUpdate`). mozLz4 is `mozLz40\0`, the size as a little-endian u32, and one LZ4 block (`lz4_flex`, MIT).
- **Mapping to Notolibra** (October 18, 2026, with the native app's [workspaces](workspaces.md); until then each space opened as a tab group): **each chosen Zen space becomes a workspace** with its name and emoji (an icon Zen keeps by name rather than as an emoji leaves the workspace's initial). The workspace has Files and the space's tabs in one group: pinned tabs first, as **kept** tabs (not previews), then the rest in Zen's order, and the tab that was selected in the space active. Zen's Essentials belong to every space, which the Electron app's workspaces have no equivalent for: they join the space that was showing in Zen (else the first chosen), first and kept. Folders keep their name in the tab's title until groups have sub-groups. Tabs aren't loaded: a workspace's tabs build when first shown, so importing many costs nothing until then. The shown workspace stays shown.
- **Choosing:** the dialog lists the profile's spaces under Open tabs and workspaces before anything is imported, with each one's emoji, name and tab count (`firefox::preview_session`, which reads the same private copies an import does and saves nothing), every one chosen; unchecking a space leaves it out. A space imported before says so ("imported before: new tabs join 💼 Work").
- **Importing again** makes no workspace or tab twice: an imported workspace remembers its source (`source`, `"<profile key>#<space id>"`, in the workspace list), so a space imported again gets only the tabs it doesn't have open (compared by address, without a trailing slash or fragment), and keeps its name, emoji and arrangement as you left them. A workspace you deleted is made again if its space is chosen. Each source's last imported session is still kept in the store.
- **Left out:** Zen's empty placeholder tabs, Glance previews, `about:` pages, split views (opened as separate tabs), and each tab's back/forward list (the engine can't restore a page's session yet).

### The dialog

Settings → Web pages → "Import from another browser" (Import…), History → Import from Another Browser…, or Applets → Import from another browser. It lists every profile of a browser with importers (the default first), then each kind with what the probe found, and under Open tabs and workspaces the profile's spaces with their emoji and tab counts, each a checkbox; Import runs in the background with a progress line per kind, then shows the report, with the workspaces made and the tabs added. Re-running is safe. (Until October 18, 2026 the spaces were listed only after importing, for an Open tabs button; Macklin's screenshot of the dialog showed the Open tabs and workspaces checkbox with no list or counts.)

## Engine gaps

What history would use from the engine that `ne_engine.h` doesn't expose yet (`on_navigation_state`, `on_load_event` and `on_favicon` are what it has):
- **The navigation's transition and redirect chain** (Chromium's `ui::PageTransition` and `NavigationHandle::GetRedirectChain()`), so links, form submissions, redirects and back/forward could be told apart and redirect sources marked hidden as Firefox does. Today the app infers typed, bookmark and reload from what it started itself.
- **Same-document navigations as events** (`NavigationHandle::IsSameDocument()`), instead of inferring them from address changes in the page state.
- **The HTTP status of the main document**, so error pages (404, 500) aren't ranked like pages that loaded.
- **Restoring a tab's back/forward list** (also listed under Pane workspace → Not yet), for imported tabs to keep their history.

## Tests and checks

- `cargo test -p browser_data` (63 tests, with the spaces preview's): store and migrations (version 2 included), history recording, listing, paging and deleting, frecency, suggestions (with a 100,000-place timing), bookmark notes (parsing, names, writing, tags, the fed index, renames and deletions, the store's copy), the tracker, sessions, the snapshot (a live WAL, permissions, nothing written), profile discovery (both families), mozLz4, the session parser, and the Firefox importers against a synthetic Zen profile (`fixtures.rs`): a full import into a scratch vault, re-import adding nothing, renamed notes followed and deleted ones staying deleted, a page that already has a note, the retired tree's migration, a pre-Firefox 29 schema, and cancelling.
- The hidden app check `NOTOLIBRA_BROWSING_TEST=1` (`browsing/check.rs`): visits, suggestions, the star making a note in the scratch vault (renamed in the editor and in "Finder", deleted, trashed undoably), the History pane, an import of the synthetic Zen profile through the dialog (notes written, re-import adds nothing, a deleted note stays deleted) and the Web bookmarks pane; see native/README.md → Browser data. 35 checks passed on October 18, 2026; 39 on October 19 with Zen's spaces becoming workspaces (the spaces listed with their tab counts before importing, two chosen, their tabs kept and active as in Zen, re-importing making no workspace or tab twice).
- `cargo test --workspace`: 899 passed, 7 ignored (October 18, 2026, with bookmarks as notes).
