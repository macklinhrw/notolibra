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
