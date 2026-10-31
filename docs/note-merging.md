# Merging changes to notes

**Requested October 14, 2026.** Macklin asked to "apply the CRDT concept in tessera to the general markdown editor in our App, so we can merge changes that are happening simultaneously instead of requiring a file re-load/discard changes — though that can still appear when conflict is unresolvable". He added: "this should also serve as future ground work for collaboration with multiple people in the same editor".

**Decided the same day:** overlapping changes merge too. Asked whether the conflict banner was still needed, Macklin said "only agents need to be approved (with default accept all setting), collab with other people has no approval process". So every change merges, and approval belongs to the agent review that is still to be built (see [Approval](#approval)).

## What changes for you

- **Changes that merge.** Another program (a chat agent, Obsidian, a sync tool, git) may change a note's file while you have unsaved edits in it. The two now merge. Your edits stay where you typed them, and the caret and undo history stay with them. The merged note then saves as usual. A draft without unsaved edits takes the new file as before.
- **Every change merges.** Changes merge character by character, wherever they are:
  - Different lines, or different words on one line, combine.
  - Where both sides changed the same words, both sides' text is kept, the way two people typing in one place would see it. Typing " (mine)" after "Second" while the file changes "Second" to "Third" gives "Third (mine)".
  - Where one side wrote inside text the other deleted, the writing is kept and the rest stays deleted.
  - Two insertions at one place are both kept, in an order every replica agrees on.
- **The banner.** It now appears only when the file's new text can't be read, for example when the file was deleted. **Load disk version** and **Save edits as a new note** work as before.
- **Saving.** A save that finds the file changed since the draft last saw it merges that change too, then saves again. Before, it stopped with the banner.

## How it works

The text CRDT from Tessera (the Code applet's, see [code.md](code.md)) moved to `src/text`. Each open note gets two replicas of it (`src/text/replica.ts`):

```
 disk replica (0)      what the file holds; a change on disk becomes its ops
        │  every op the disk has, the draft has too
 draft replica (site)  the shared draft people edit; unsaved edits are its ops
```

- **Typing.** It becomes ops on the draft replica.
  - `MarkdownEditor` reports each edit's exact change set (`recordEdits`), so typed text is named where it was typed.
  - Other editors (Properties, tables, block embeds, task toggles, drawings) only give the new text, which is diffed.
  - `NoteReplicas.reconcile` sees every draft change, because it runs inside the workspace's single `update()`.
- **A disk change.**
  - The change is diffed word by word against the disk replica's text, so a replaced word is one change. The result becomes the disk replica's ops.
  - The draft applies them like any other replica's ops. CodeMirror views get the result as several small changes (`draftChange`), which map their caret and history.
- **Saving.**
  - Autosave notes how many unsaved ops the written text contains (`mark`).
  - When the write succeeds, the disk replica takes exactly those ops, so it names the saved characters as the draft does. Edits typed during the write stay unsaved.
- **Other changes.** Reloads, renames rewriting links, file operations and new notes set both texts outright (`force`), keeping the replicas when the note moves.
- **Cost.** Measured on a 210 KB note (October 14, 2026):

  | Path | Time |
  | --- | --- |
  | Typing with exact edits | 0.05 ms a keystroke |
  | Typing through a diff | 0.65 ms |
  | Merging a disk change | 5 ms |

## Groundwork for collaboration

The pieces a shared editor needs are already in place:

- **Ops name characters, not offsets.** An op means the same thing on every replica, whatever order ops arrive in. Concurrent insertions at one spot are ordered the same way everywhere.
- **Site ids are random (48-bit).** Independent sessions, and later people, never collide. The disk is always replica 0.
- **Replicas exchange ops directly.** `NoteReplica.onLocalOps` emits a replica's ops, and `receive` applies another person's. Tests run two people editing one note and converge in either delivery order.
- **One disk text, one naming.** The file's text is always the disk replica's first op. Every replica started from the same text therefore shares character ids.

**Online only for others (decided October 14, 2026).** Macklin: "when collaborating with multiple people whatever view is used *must* be online -- the document owner is the only one that can edit offline, and the server must be online for others to contribute to it and their connection must be online". That settles most of what was open:

- **Offline editing.** Only the owner edits offline. Everyone else's view accepts edits only while the server, the owner and their own connection are all online (Macklin confirmed the owner must be online too). When any drops, it stops taking edits; ops the server hasn't confirmed are resent when it reconnects. Other people's edits therefore never merge after a separation. The owner's offline edits, from any of their own devices, merge by the same rule as live typing, with no resolution view; version history undoes an unwanted merge.
- **Joining.** A collaborator starts from the server's replica state, never from a file. (A replica started from the file would name its characters differently after the disk's first change.)
- **One disk replica.** Only the owner's app turns file changes into disk ops (replica 0). Collaborators never read the file.
- **Transport and ordering.** The server relays ops and keeps the session's state, so ops reach everyone in order and without gaps, as Tessera's `apply` assumes. While the owner is offline the session pauses.

Still to decide before people share a note:

- **The server.** What hosts sessions, how the owner invites people, and how long the server keeps a session's ops.
- **Undo.** Undo is still CodeMirror's: undoing re-edits the text and makes new ops. Tessera's per-replica undo, which can take back just one person's ops, is there to adopt later.
- **Tombstones.** Deleted characters stay in the replica until the note closes. A long-lived shared session will need garbage collection.

## Approval

- Edits from people are never approved: they merge, as above.
- Agents' edits are to go through approval, with a setting that accepts everything by default. That review is the shared draft review in [product design](product-design.md#5-shared-drafts-approval-rejection-and-history), which isn't built yet.
- Until it is, an agent's writes reach the note as disk changes and merge, which is what the default setting does.
- The replicas are ready for the review: an agent's ops can come from a replica of its own, so its text can be shown, accepted, or taken back without touching anyone else's.

## Engineering defaults (open for review)

- Disk changes are diffed word by word, so a replaced word is replaced whole.
- Merges are silent: no notice says that a change from disk was merged.

## Native app

**Requested October 30, 2026.** Macklin: "CRDT should be the standard across our entire native app, like how it is in Zed" and "conflict banners shouldn't be a thing because of CRDT". Of a Learn code question and a Code pane on the same file: they must stay synchronized, "and it should be the same CRDT system that drives the app".

Until then the native app had no CRDT: views of a note shared a draft by diffing, and a file changed on disk under unsaved edits stopped autosave behind a conflict banner (notes and the Code applet alike). Now every editable text document in the native app is a text CRDT, the one described above.

### The crate

`native/crates/text_crdt` (no gpui, so the Android app can share it) is Tessera's CRDT ported from `src/text` to Rust. Zed's `text` crate was the design reference for the shape below; its code is GPL-3.0 and none of it is used. Ported from (SHA-256, October 30, 2026):

| File | SHA-256 |
| --- | --- |
| `src/text/buffer.ts` | `ed77d046f0b6e2f2334d0859214e3fe121ac24b369f3981daa0e7e316ea75a47` |
| `src/text/clock.ts` | `6f48435dc963b0cfbc262a416a7dfdd9a6c958a57698894a9d4b1724c8231d29` |
| `src/text/diff.ts` | `073520a926eb5ac35a2c31d902fc6ef9a6c0df1239145085a3a073b295f2e970` |
| `src/text/fragments.ts` | `88a1742bf55fd2159dabaccc45998f9d07dd7e18279840ac7c894272ac20b924` |
| `src/text/history.ts` | `3c73eaf7fa5e4035333e245fb0927bf094a86b4840437319cbcce8ecc8336feb` |
| `src/text/mirror.ts` | `b452e7c20f106a7bfa953336c0976a8a47ec4f303e3303addc7d7772f986d390` |
| `src/text/replica.ts` | `76cfcc8411d03f82b44aada3e3c073f5f5222ff6c1f9babd828055cd9f926c8e` |
| `tests/note-replica.test.ts` | `6dc20dc0eaeefa505c07f18782ab7c618ece9d2579f62659a9ed8d3afafbb52d` |
| Tessera `tests/buffer.test.ts` | `501b8008d518bf227c14cbd3d8b1ec0ebac9bf6f40a3fea46ec5df69f565219a` |

- `TextBuffer` is one replica (`buffer.ts`), over the two-level fragment list (`fragments.ts`). `History` is per-replica undo; `map_offset` and `apply_patches` follow its patches (`mirror.ts`).
- `FileText` is `NoteReplica`: the disk replica (0) and a draft replica with a random 48-bit site id, `ingest` for a disk change, `mark`/`saved` for saving, `force`, `restart`, and `receive` plus each local change's ops for the exchange collaborators will use.
- `merge3(base, ours, theirs)` applies the same rule to a writer that holds the text it started from.
- `diff` is `diff.ts` (it moved here from `editor_core`, which re-exports it). It trims the common prefix and suffix on bytes before cutting the rest into characters.
- **Offsets are UTF-8 bytes**, as the native editors count them, where the TypeScript counted UTF-16 units. A character id names a byte, and fragments are only cut at character boundaries (every cut is at an edit's edge or right after a named character). Native ops are never exchanged with the Electron app's, so the two needn't agree.
- **Tombstones** stay while the file is open. A save that leaves nothing unsaved, with more than 20,000 fragments, starts the replicas afresh from the text.

### One text per file

`crates/app/src/text_files.rs` keeps one `TextFile` entity per open file, found by path. This is Zed's shape: one buffer per file, shared in process by every editor on it.

- **Who holds it:**
  - every note view of the file (`NotePane`);
  - the file's `CodeDocument`, which every Code pane and every Learn code question on it already shares;
  - so a note view and a Code pane on one file share it too.
- **Typing** goes in as the editor's exact edits:
  - The note editor records each transaction's change set (`Model::record_text_edits`), and the pane passes it on, offset by the frontmatter it holds.
  - The code document passes its patches.
  - Properties, applets, Organize and agent edits only give a new text, which is diffed.
  - If the exact edits don't add up to the view's text, it falls back to diffing; a save checks once more.
- **Other holders** take each change outside their undo history, keeping carets: note views through `draft_update`, code editors through the patches. The workspace's shared-draft sync still passes save state between note views.
- **A change on disk** merges into the draft (`TextFile::ingest`), and a draft that still differs from the file saves as typing does. The same path covers:
  - the vault index's change events;
  - Files moving a note and rewriting its links;
  - a rename rewriting the note's own links.
- **Saving** reads the file first. If it changed since it was last read, that change merges, then the merged text is written. The disk replica takes the written ops.
- **Writers inside the app** that read a file, change it and write it back go through `text_files::write_merged` (or `write_file_merged` off the UI thread):
  - When the file is open, the change merges into the draft by `merge3`, against the text the writer read, and the views save it.
  - Otherwise, if the file changed since it was read, the change merges into its new text.
  - The writers: Learn's test, atom and lesson notes (`LearnPane::read_note` records what it read); a rename's link rewrites (`RenamePlan::run`); Files' link rewrites (`vault_ops`).
  - Agents' note tools and Organize already edit the open draft directly, so they merge as typing does.

### The banner

There are no conflict banners. A banner shows only when the file's new text can't be read:

- **Notes:** deleted outside the app, or no longer UTF-8. "Reload from disk" and "Keep my version" stay in the ⋯ menu for that case.
- **Code:** no longer UTF-8, or past 5 MB, with **Keep my edits**. A deleted code file is written again by the next save, as before.

### Structured notes

Artboards, libraries and drawings are notes whose body is serialized data: one JSON record per line, under a header line holding what embeds need (a board's bounds, a drawing's frame boxes), plus a generated searchable copy of their text. Merged as text, two edits to one record, or two edits that each move the board's extent, put both sides' characters in one line: the bounds came out as `10176.2` where `317.2` became `617.2` on one side and `1017.2` on the other, a shape deleted on one side and moved on the other vanished, and two new labels interleaved into `mintheirs` one way and `thmineirs` the other. Until October 30, 2026 a merge the applet's parser couldn't read kept the applet's version and dropped the disk's change, only logging it.

**Requested October 30, 2026.** Of that weakness and the next one, Macklin: "merges can stay silent, the other two you can attempt fixing". So these notes now merge by record (`text_crdt::records`), with no notice:

- **By record:** shapes by id (drawings), items by id (artboards, libraries), a drawing's pages by id, a library's folders, smart folders and tag groups by id, and its own settings (files folder, quick access, starred tags) as one record. Records an applet can't read are kept by their content. The frontmatter and the notes around the data merge as text, by the rule above.
- **By field:** a record is its JSON flattened to paths (`canvas_core::records`: `/start/x` for a nested key), so edits to different records, or to different fields of one record, all survive. Tags, an item's folders, a tag group's tags and the starred tags are sets: members added on both sides are all kept, a member removed on one side is removed.
- **The same field on both sides:** the value whose JSON text sorts last (byte order) wins. The rule needs no clocks and doesn't depend on which side is which, so the app and any other replica merging the same two versions, in either direction, write the same record. (Lamport order was the other candidate. Here it would always favour the draft, whose clock runs ahead of the disk replica's, and clocks aren't shared between devices that only exchange the file, so it wouldn't be the same on every replica.)
- **An edit beats a deletion:** a record or field deleted on one side and changed on the other is kept, changed, so nothing typed is lost.
- **Derived fields are written afresh:** the merged records go back through the applet's own parser and serializer, so a drawing's bounds and frame boxes, a board's bounds and every searchable text section are computed from the merged records, as a save computes them. A merged record the parser can't use is kept among the note's unknown records.
- **Order** follows the common version, with each side's new records after the record they followed (both sides' new records at one place: by id). Drawings and boards sort by their z-order keys anyway.
- **Where:** `TextFile::ingest` picks the record merge for a Markdown file whose draft is an applet note (`note_applet::record_format_of`), through `FileText::ingest_structured`; the in-app writers' merges (`text_files::write_merged`, `write_file_merged`, and Files' link rewrites through `FileOperations::set_merge`) go through `note_applet::merge3`. A draft the format can't read (the note edited as Markdown source) merges as text, as any note.
- **A disk text the applet can't read** doesn't merge at all: a text merge that happens to parse could still have lost records. The unsaved edits stay and the next save writes them over it; the disk's text is kept in the support folder's `Set aside` folder (`<time> <note name>.md`) and the log says where. The native app has no version history of notes, so a sidecar is what keeps it recoverable. A clean note (no unsaved edits) simply takes the disk's text and opens as Markdown source, as before.

### Cost

Measured October 30, 2026 on the M3 Max on a 210 KB note (`cargo test -p text_crdt --release --test perf -- --ignored --nocapture`; the development build compiles `text_crdt` at `opt-level = 3` and measures the same):

| Path | Native | Electron (October 14) |
| --- | --- | --- |
| Typing with exact edits | 0.002 ms a keystroke | 0.05 ms |
| Typing with exact edits and undo steps (as the editors type since the CRDT undo) | 0.0024–0.0027 ms | — |
| Undoing, then redoing, a 50-key step through the CRDT | 0.12–0.16 ms, 0.10–0.12 ms | — |
| Typing through a diff | 0.10 ms | 0.65 ms |
| Merging a disk change (three places) | 5.6 ms | 5 ms |
| Saving 2,300 unsaved edits (the disk replica takes them) | 4 ms | — |
| Record merge of a 432 KB drawing with 2,000 shapes (`cargo test -p drawing --release --test merge -- --ignored --nocapture`) | 65 ms | — |

The typing path adds one exact edit per keystroke and a length check, with no diff or copy of the note; remembering each key's undo step adds about 0.0003 ms. Before the byte-level trim, the diff cost 1.6 ms a keystroke. The record merge runs only when a disk change meets unsaved applet edits; it reads all three versions and writes the result through the applet's serializer, so a large drawing costs tens of milliseconds there.

In the app (development build, hidden window, `NOTOLIBRA_EDITOR_TEST=1 NOTOLIBRA_EDITOR_LATENCY=1` on the same 210 KB note, 43,013 words), 444 keystrokes from key to drawn frame took p50 2.2 to 2.6 ms, p95 2.8 to 5.5 ms and max 5.7 to 9.8 ms over three runs. A change on disk to the clean note showed 52 ms after the write, in the run where the vault index reported it. A change under unsaved typing merged, and the merge saved.

After the CRDT undo (October 30, 2026, same harness, the perf test's note, 43,011 words, with a load average of 9 to 14 from other jobs' builds and an app running beside it): p50 4.5 to 4.7 ms, p95 5.1 to 5.4 ms, max 8.2 to 10.7 ms over six runs. A build with the undo steps turned off, run interleaved with it under the same load, measured p50 4.5 to 4.6 ms, p95 5.2 to 5.3 ms, max 8.2 to 8.8 ms over three runs, so the steps cost nothing measurable; the rise from the earlier figures is the machine's load. Typing saved unchanged and a change under unsaved typing merged and saved in every run. The clean note's reload of an outside change wasn't reported by the vault index within 8 s in any of these runs (it depends only on the index's watcher, unchanged here; the earlier runs saw it in one run of three).

### Undo and naming

Until October 30, 2026 the editors' undo was their own: undoing re-edited the text, which made new ops. So a draft could read exactly as the file while naming some of its characters anew: typing undone or a line moved and moved back left the original characters as tombstones, and a disk change named against those originals landed beside the tombstones instead of the visible text. `FileText::settle` fixed the case where the draft read exactly as the disk; where the draft also differed elsewhere, text deleted and brought back by undo still took a disk change at the old characters' place (`alpha beta BETAgamma delta` for the file's `beta` → `BETA`).

**Now undo goes through the CRDT's own undo**, as Tessera's does (`~/Programming/tessera`'s `TextDocument.undo` calls `History.undo`, which flips the ops of the step rather than making new ones):

- **Steps:** the note and code editors keep their history (`editor_core::history`, the CodeMirror port): typing groups, isolation, the selection restored on undo and redo, and only that view's changes in it. Each change it records gets a number unique in the process, an event keeps the numbers of the changes it holds (joined typing keeps them all), and every applied transaction says where it stands (`HistoryStep`: recorded under its number, or undoing or redoing the numbers of the event it popped).
- **The ops:** the views hand each transaction to the shared text with its step (`TextFile::edit_steps`). A recorded change's ops are remembered under its number (`FileText::edit_step`, the last 20,000 steps). An undo or redo flips those ops through the CRDT (`FileText::undo_steps`, `TextBuffer::set_undone`: each op's undo count moves to the next odd or even number, so doing it twice changes nothing more), so the characters are the same ones again and other views' and the disk's edits stay.
- **Which text shows:** the editor's own undo already changed its text and restored its selection. Where the flip comes out differently (another view typed inside the text being taken back), the view takes the CRDT's text outside its undo history, keeping the caret (the note pane through `apply_external`, the code document by patching every editor).
- **When a step isn't known** (made before the file was shared, older than 20,000 steps, or after the replicas started afresh from plain text at a compaction), the undo is made as new edits, as before.
- **Applets** (drawings, boards, libraries) keep their own record-level undo; their notes reach the text as diffs.

### Validation (native)
### Validation (native)

- `cargo test -p text_crdt` (30 tests):
  - Tessera's buffer tests, with a mirror checking every patch;
  - `note-replica.test.ts`'s cases;
  - three-way merges and multi-byte text;
  - a convergence property test: four replicas making random edits (including multi-byte text) and undos, exchanging ops peer to peer in random interleavings, 400 seeds, all ending with the same text;
  - random typing, saves (some with typing during the write) and disk changes, where a draft reading as the disk must take a disk change exactly;
  - the undo-naming case above.
- `cargo test -p editor_core` covers the moved diff and `draft_update`.
- `NOTOLIBRA_PANES_TEST=merge` runs two views of a note:
  - a disk change under unsaved typing merges in both views, with the caret kept and no banner, and saves;
  - both sides changing the same words keeps both;
  - an in-app writer merges into the open draft;
  - a file that isn't text shows the banner in both views and keeps the text.
- `NOTOLIBRA_CODE_TEST=1`'s disk section covers the same for code files.
- `NOTOLIBRA_LEARN_TEST=1` checks a Code pane's edit reaching the Learn question's editor through the shared text.
- **Results, October 30, 2026** (development build, hidden windows, scratch vaults):
  - `cargo test -p text_crdt -p editor_core -p vault_ops`: 186 passed;
  - `NOTOLIBRA_PANES_TEST=drafts,merge,unload`: 28 passed;
  - `NOTOLIBRA_CODE_TEST=1`: 48 passed;
  - `NOTOLIBRA_LEARN_TEST=1`: 131 passed.
  - `NOTOLIBRA_PANES_TEST=all` had 285 passed and 14 failed. Every failure was a picture sample that got no pictures (dividers, tab fades, blur, launcher fills) or the pane drawer's button list, which now has a newer Search tabs button. None involved text.
- **Results, October 30, 2026, after the record merge and the CRDT undo** (development build, hidden windows, scratch vaults and support folders):
  - `cargo test -p text_crdt -p editor_core -p vault_ops`: 202 passed; `cargo test -p canvas_core -p drawing -p artboard -p library`: 194 passed;
  - `NOTOLIBRA_PANES_TEST=drafts,merge,unload`: 36 passed (8 new: the undo case and its undo/redo, and a drawing, an artboard and a library each merging by record and setting an unreadable disk text aside);
  - `NOTOLIBRA_CODE_TEST=1`: 51 passed (3 new: the undo case, undo/redo after it, set back);
  - `NOTOLIBRA_LEARN_TEST=1`: 169 passed; `NOTOLIBRA_DRAWING_TEST=1`: 34; `NOTOLIBRA_ARTBOARD_TEST=all`: 51; `NOTOLIBRA_LIBRARY_TEST=all`: 73 (a first run, during other jobs' builds, missed one dropped image within its 3 s and failed 13 checks that follow from it; two reruns passed all 73).
  - With both fixes turned off in `TextFile` (a temporary build), the new checks fail as the weaknesses predict: `- Read the source SOURCEtwice` in the note, `Return the indices positionsof` in the code file, a drawing's bounds written as `12123.2`, and the unreadable disk texts neither set aside nor kept out.

## Validation

- `npx vitest run tests/note-replica.test.ts` covers:
  - the word and character diffs, fuzzed;
  - merges on separate lines and words;
  - overlapping changes keeping both sides' text (same words, writing into deleted text in either direction, the same insertion point);
  - combined deletions;
  - saving with edits typed during the write;
  - forced texts;
  - exact editor edits versus diffing;
  - two people converging in either order.
- `npx vitest run tests/panes.test.ts` checks that a merged change landing on both sides of the caret keeps the caret and its undo history.
- `npm run test:note-merge` runs a hidden window:
  - typing at the end of a note while another program rewrites its heading, with both reaching the file and typing carrying on in place;
  - adjacent edits on one line merging;
  - a word changed by both sides merging, with no banner.
