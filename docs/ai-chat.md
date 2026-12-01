# AI chat — first increment (0.2.184)

A **Chat** pane talks to the Codex CLI installed on this computer. It knows what is open in the workspace, attaches notes with `@`, quotes selections from notes, PDFs and books, and can read any PDF page or book chapter in the vault through app-provided tools. Codex is the only provider in this increment; the provider boundary follows T3 Code so another provider can be added later without changing the pane.

Open it from the ribbon (Chat), New tab → Applets → Chat, or by adding a selection with ⌘L. It opens beside the documents it discusses and behaves like any other pane (tabs, splits, persistence).

## What works

- **Conversation.** Streamed replies, Markdown with code blocks and tables, a work log of what Codex did (reads, searches, commands, file edits, tool calls, reasoning summaries) with expandable output and diffs, a live “Working for m:ss” row, Stop, and follow-ups typed while Codex replies are queued and sent when the turn ends.
- **Threads.** New chat, the chat list (below), titles from the first message. History is restored after restart and Codex resumes its own thread (`thread/resume`), so earlier turns stay in the model’s context. If Codex cannot find the thread, it starts fresh and the chat says so.
- **Settings per chat.** Permissions (below), model and reasoning effort from `model/list`. The last choice becomes the default for new chats.
- **Narrow panes.** In a pane under 520px wide (a sidebar beside a reader), the gutters tighten to T3 Code's small-screen 12px and the composer keeps @, the model and Send on one row; Permissions, Reasoning and Share what's open move into one settings menu (T3's `CompactComposerControlsMenu`, inspected at [`ff1db03`](https://github.com/pingdotgg/t3code/tree/ff1db030b179ef712cacc0098366d976e2877f45)). Chips shorten their title and scope with ellipses rather than overflowing the message.
- **Availability.** Missing CLI, signed-out account and other failures show a notice with instructions and Check again. Notes keep working without Codex.

### Typing lag with a chat open (October 2, 2026)

Typing in a note lagged with a long chat open beside it. Every keystroke changes the workspace, which re-rendered the chat pane, and the chat handed its messages a new `open` callback each time. That defeated their memoisation, so every message's Markdown was parsed again on every key: about 40 ms per keystroke in Macklin's 23-message chat. `open` is now one stable function for the chat's life (`ChatPane.tsx`). Typing 40 keys in that layout fell from about 1.7 s of Markdown parsing to about 60 ms of React work in total.

### Folded work, the turn minimap, and links in new replies (October 1, 2026)

Macklin asked to "condense all the work once final answer is reached into a collapsible section" as T3 Code and Codex do, and for T3's minimap. Both follow T3 Code at [`5cc99e1`](https://github.com/pingdotgg/t3code/tree/5cc99e1c23980d7995a13c47f969b47cb68ed1be) (`MessagesTimeline.logic.ts` `deriveTurnFolds`, `TurnFoldTimelineRow`, `TimelineMinimap`, `timelineMinimapItems.ts`), in `src/chat/timeline-rows.ts` and `src/chat/Timeline.tsx`.

- **Working and Worked for.** While a turn runs, a "Working for 12s" header sits under your message, above the live steps. When the turn ends, its steps and the agent's earlier messages fold behind "Worked for 2m 19s ›". The final answer stays in view, and a click opens the fold. A stopped turn reads "You stopped after …".
  - One ordinary step after the answer joins the fold. Several steps, a failed step or an error stay below the answer, and errors always stay visible.
  - Thinking or a compaction notice alone doesn't fold, since the fold would hide nothing else.
  - Durations use T3's format: 120ms, 4.2s, 2m 19s.
- **Minimap.** A tick for each of your messages sits left of the chat column. Ticks for turns on screen are bright. Hovering previews the message and its final answer, and clicking goes to that turn; arrows above and below step between turns. It needs a gutter beside the 720px column: always shown when there is one of 48px or more, shown on hover when the gutter is smaller, hidden in narrow panes and on touch screens.
- **Links in new replies.** Claude still named vault files in code (`90-99 Health/log.md`, `Health Profile.md`), because Claude Code's own system prompt formats file paths as code, and that won over a rule appended at the end. Three changes:
  - The instruction is now a section that says it overrides that default and asks for vault-relative paths with a label, since names like today, log and curriculum repeat.
  - Every message now ends with a one-line `<reply_format>` reminder. It says it comes from the app and must not be repeated, and a reply that echoes it anyway has it removed when the reply completes (`instructions::strip_echoed_reminder`; October 22, 2026, after a reply about an attached web page ended with the reminder).
  - When a turn ends, any vault file its replies still name in code becomes a wiki link, by the same conversion as old chats.

### Vault files as wiki links, and a repeated Claude answer (October 1, 2026)

- **Agents link vault files.** Agents often named vault files as code: `curriculum.md`, `Courses/Interviews/today.md`, an absolute path. Macklin asked that they "properly link notes in the vaults as references like [[<note>]]" instead. Both agents' instructions now ask for an Obsidian wiki link whenever a reply mentions a vault file: `[[Note title]]`, `[[Folder/Note]]` when titles repeat, `[[Folder/Note|label]]` for other wording, and `[[Papers/Reading.pdf]]` for files that aren't notes. Code spans are kept for commands and code. These links open like any other link in a reply.
- **Old chats are converted once.** When a chat from before this opens, or the chat list first loads, its replies' code spans that name a vault note, PDF or book become wiki links. This happens in the stored chat and in the agent's sections of its conversation note. The note's original is first copied to `link-migration-backup/<chat id>.md` in the vault's chat folder in app data. The chat is then marked `linksMigrated`, so the conversion doesn't repeat. A name is matched by path, by name with or without `.md`, or as a partial path; a `:12` line suffix is ignored. A link is the bare title when that title is unique in the vault, and the path otherwise.
  - When several files share the name, a wrong link would be worse than code. A name written as a file (with `.md`, `.pdf` or `.epub`, or a folder) links only to a file the chat touched up to and during that reply, or to the one file of that name under a folder the chat worked in (`cd "…/52.25 Interview Prep"`). Working at the vault itself counts as the folder `/`, which holds only the root's files. The most recent wins; otherwise the name stays code. In Macklin's interview chat, `MISSION.md`, `today.md` and `curriculum.md` (one in each course folder) link to the 52.25 Interview Prep copies, while "the root `log.md`" links to the root log.
  - A bare title in code (`today`, `000 - Baseline Diagnostic`) links only when one file in the vault has it. Replies often name notes while talking about names ("the RL course also has a `today`"), and the chat's work can't tell which course is meant.
  - A name that matches a root file is still a shared name: `log.md` doesn't mean the root log just because one exists.
  - The conversation note takes each reply's own conversion paragraph by paragraph. Anything left in the agent's sections links only by unique titles and paths.
  - Re-run on October 1, 2026 after these fixes. The first run had linked one `log.md` to the root log; it was reverted to code and converted again. Copies from before the re-run are in `link-migration-backup/before-rerun-2026-10-01/`, and the discarded intermediate notes are in `link-migration-backup/discarded-rerun/`.
  - A Claude chat's note had its sections headed "Codex" by an older build; the conversion renames them "Claude". See `src/shared/file-references.ts` and `migrateLinks` in `electron/chat-service.ts`.
- **Claude repeated its final answer.** Claude Code streams a reply's text, then sends a snapshot of the message split into one message per block. When Claude thought first, the text was block 1 in the stream but block 0 in its snapshot, so the snapshot became a second copy. Snapshot text now completes the streamed block with the same text, or the next unfinished one. Replies already stored twice in one turn show once when a chat loads.

### Claude Code, and T3's model and settings dropups (October 1, 2026)

Macklin asked to "support claude code like how t3code does for models, match their model/settings little dropups too". Each chat now uses one of two agents: Codex or Claude Code. Both follow T3 Code at [`5cc99e1`](https://github.com/pingdotgg/t3code/tree/5cc99e1c23980d7995a13c47f969b47cb68ed1be): `ClaudeAdapter.ts`, `ClaudeProvider.ts`, `ClaudeSkills.ts`, `ClaudeSkillDispatch.ts`, the Claude model manifest, `ProviderModelPicker.tsx`, `ModelPickerContent.tsx` and `TraitsPicker.tsx`.

- **The model dropup** shows the provider's mark and the model's name. It opens to a rail of Favorites, Codex and Claude beside a "Search models..." field. Each model row shows its name and its provider, with "Default" on the default model, a check on the selected one and a star to favourite it; favourites are kept on this device. A search covers both providers. A chat keeps its provider once it has a message, so the other provider's rows are disabled with "Start a new chat to use …", as in T3. A new chat starts with the last choice.
- **The settings dropup** lists the chosen model's traits and is labelled with their values, for example "⚡ High · 1M":
  - Codex: Reasoning.
  - Claude: Effort (Low to Max, from the CLI), Context window (200k or 1M, where the model offers both), Fast mode, and Thinking for models without effort levels (Haiku).
  - The Permissions and Workspace dropups stay beside it. In narrow chats the settings fold into the composer's settings menu.
- **Claude's models** come from the installed CLI (`supportedModels()`), so new models appear without an app update. Aliases fold into the model they resolve to, and the CLI's recommended model is the default. Which models offer 1M by default (Fable and Opus 5) or as an option (Sonnet 5) follows T3's catalog, as does each model's default effort. The 1M window is requested by adding `[1m]` to the model id.
- **Sessions** use the Claude Agent SDK and the `claude` on your PATH; the SDK's own 230 MB CLI binary isn't shipped. Each chat has one long-lived `query()`, fed through a streaming prompt.
  - It loads your Claude settings (`user`, `project` and `local` sources) and Claude Code's system prompt, with this app's instructions appended.
  - The reader tools are offered as an in-process MCP server, `second-brain`.
  - Permissions map Ask first to `default`, Edit vault to `acceptEdits` and Full access to `bypassPermissions`.
  - Tool approvals arrive through `canUseTool` as the same cards as Codex's, for example "Claude wants to run a command". Allow for this chat adds session rules.
  - Changing the model, or the context window, switches it on the live session. Changing effort, fast mode or thinking restarts the session, and it resumes the conversation. Chats also resume after a restart.
  - Permissions change live, through `setPermissionMode` (fixed October 1, 2026). Before, permissions were fixed when the session started, so choosing Full access while Claude was working still showed approval cards. Full access also allows any request already waiting.
  - Images go as base64 blocks. `/compact` and `/usage` work; `/usage` shows Claude's five-hour and weekly plan windows.
  - Skills are the `SKILL.md` folders in `~/.claude/skills` and the vault's `.claude/skills`. A `$skill` mention is sent as `/skill`, as the last text block, as T3 does.
  - Claude's questions (AskUserQuestion) and plan mode aren't shown; Claude is asked to ask in its reply instead.
- **Check before distributing.** This build signs in through your own Claude Code login (claude.ai). Anthropic's Agent SDK terms say third-party products shouldn't offer claude.ai login or plan limits without approval and should use API keys. Using it yourself is like running Claude Code; shipping it to others needs API-key sign-in or Anthropic's approval.
- **Also fixed:** a long file chip made the composer scroll sideways. It now fits the line, and its title and scope end in an ellipsis.
- **Chips on the baseline** (October 14, 2026). Macklin noticed context chips weren't baseline-aligned with the text around them. Their labels sat 3.2 px below the prose's baseline, and a chip's badge, title and scope were 0.8 px apart. The chip was centred with a hand-tuned `vertical-align: -.2em`. It is now a baseline-aligned inline flex box sized by padding, so its words share the line's baseline exactly, in the composer and in sent messages. `npm run test:chat-chip-baseline` measures this with zero-size markers and allows 0.5 px.
- **Build:** the main-process bundle defines `import.meta.url` for the SDK. The sandboxed preload is built separately, without that banner.

### Computer Use and other app approvals (September 30, 2026)

Macklin asked Codex to read his Zen window, and Computer Use failed with "Computer Use was not approved to use Zen", though Any App was enabled. Codex's log showed the cause: Computer Use asked for consent through the app server's `mcpServer/elicitation/request`, and the chat answered "Method not found", which counts as a refusal. No prompt ever appeared. MCP elicitations now come to the user as approval cards, after T3 Code's `describeMcpElicitation` and `toMcpElicitationResponse` (`electron/codex/elicitation.ts`, upstream ff1db03).
- The card reads "Codex wants to use Zen".
- It offers only the answers the request accepts: Deny and Allow once, plus Allow for this chat and Always allow when the server allows lasting approval.
- Requests the chat can't complete, such as a URL to visit or a form asking for information, are declined, as in T3.
- Codex's `item/permissions/requestApproval`, extra sandbox access for a turn, gets the same treatment. The requested permissions are shown, and declining grants none.
- Always allow is a new decision value, `acceptAlways`. For command and file approvals it means Allow for this chat.

### Stuck at "Starting Codex" (September 30, 2026)

Macklin's fourth chat of the day sat at "Starting Codex…" indefinitely. The chat keeps at most three Codex sessions, and before starting a fourth it closes the least recently used idle one. That shutdown deadlocked. The protocol's reader waited for the process's output to end, but the process was only stopped after the protocol had closed, so the new chat waited forever and the old process kept running. The connection now stops its Codex process first, as its last-registered finalizer, with SIGKILL after 2 s. Retiring an old session also runs on its own fiber, so it can never hold up a new chat. The same stop runs for the short-lived status, skills and limits connections. `npm run test:chat-sessions` sends five chats in a row, checking that each starts promptly and that at most three Codex processes remain.

### The chat list (September 29, 2026)

Macklin asked for the recent-chats popover to be replaced: an overlay "like a mobile menu" in small panes, and in bigger ones T3 Code's thread sidebar, copying its approach (settled and unsettled threads, pins). The list follows T3 Code's sidebar and thread lifecycle at [`ff1db03`](https://github.com/pingdotgg/t3code/tree/ff1db030b179ef712cacc0098366d976e2877f45) (`apps/web/src/components/Sidebar.tsx`, `packages/client-runtime/src/state/threadSettled.ts` and `threadSort.ts`, `apps/server/src/orchestration/ThreadSettlementPolicy.ts`).

- **Where it shows.** In a chat pane 760px or wider, the list is docked on the left. The panel button at the left of the chat header hides or shows it, remembered per pane. In narrower panes the same button opens it as a drawer over the chat, with a dimmed backdrop. Choosing a chat, clicking the backdrop or pressing Escape closes it, and focus returns to the button.
- **Sections.** Pinned chats come first, newest pin first. Active chats follow in creation order, and a chat that returns from Settled goes to the top. As in T3, this order doesn't change as you work, so rows don't jump around. Last comes the collapsible **Settled** shelf, newest-settled first; the shelf remembers whether it's open. Search chats matches titles and previews across all three sections.
- **Rows.** Pinned and active chats are two-line cards: the title, a pin mark, and the time since the last activity (`now`, `5m`, `3h`, `2d`, `3w`, then the date), with the latest message as a plain-text preview. The time gives way to a status, as in T3: **Approval** when Codex is waiting for you, **Working** with its duration, **Failed**, or **Done** when a reply finished after you last looked at the chat on this device. Settled chats are slim rows with the time they wrapped up.
- **Lifecycle.**
  - **Settling.** Hovering a card offers **Settle**, and hovering a settled row offers **Un-settle**.
  - **Automatic settling.** A chat settles by itself after three days without activity, T3's default. Chats that are working, waiting for an approval or pinned never settle by themselves. The pinned exception is a deliberate departure from T3: "keep on top" shouldn't expire.
  - **Un-settling.** Un-settling by hand keeps a chat active until its next activity, which returns it to automatic handling.
  - **Waking.** Sending a message, or Codex asking for approval, wakes a settled chat.
  - **Pins.** Settling keeps the pin, so un-settling returns the chat to the top. Pinning a settled chat un-settles it.
- **Menu.** Right-click a row, or press Shift-F10 or the menu key, for Pin/Unpin, Settle/Un-settle, Rename… and Delete chat. Double-click or F2 renames in place when the list is docked. Deleting keeps the conversation note.
- **Not included.** T3's Snooze shelf, archive and per-chat auto-settle opt-out. Drag-to-reorder was added in the native app on October 22, 2026 (see [native chat](native-chat.md) → Status).
- **Storage.** The lifecycle is stored with each chat as `pinnedAt`, `settled` (`settled` or `active`), `settledAt` and `unsettledAt`. When you last looked at each chat, for Done, is device state in local storage, like T3's `lastVisitedAt`. Automatic settling is worked out when the list is shown, so nothing is written when a chat goes quiet.

### Skills, commands, images, context and usage (September 29, 2026)

Macklin asked for T3 Code's other important chat features, "like skills". He chose everything offered except plan mode. Each follows T3 Code at [`ff1db03`](https://github.com/pingdotgg/t3code/tree/ff1db030b179ef712cacc0098366d976e2877f45).

- **Skills.** The chat lists the Codex skills available in the vault with the app server's `skills/list`, as T3's `probeCodexSkillsForCwd` does. That covers `~/.codex/skills`, `~/.agents/skills`, plugins and the system skills. Only enabled skills appear, one per name. Type `$` for the skill menu, or `/` at the start of a line, where skills follow the commands. A chosen skill is written as `$name`, Codex's own mention syntax, and sent unchanged, so Codex loads the skill itself. In the composer and in sent messages it shows as a green **skill** chip with its display name. Hovering shows the description. The list is fetched once per session.
- **Commands.** Type `/` at the start of a message. **/model** opens the model picker, **/new** starts a chat, **/compact** summarizes the conversation (below) and **/usage** shows usage limits (below). A command that can't run says why in the menu, for example that there's nothing to compact yet.
- **Images.** Paste, drop or pick (the image button) up to 8 PNG, JPEG, GIF or WebP images of up to 20 MB each. They show as thumbnails in the composer, and each can be removed. Sent images are stored with the chat in app data (`chats/<vault>/images/<chat>/`). Codex receives them as `localImage` inputs. Messages show them, and a click opens one full size over the chat. An image-only message is sent with T3's attachment-only prompt. Deleting a chat deletes its images. The conversation note names the images but doesn't embed them, because they aren't in the vault. Queued messages and restored drafts keep their images.
- **Context meter.** After each reply, Codex reports how full its context window is (`thread/tokenUsage/updated`). A ring beside Send shows it, and turns amber at 70% and red at 90%. Click it for the numbers and **Compact context**, which calls `thread/compact/start`. Codex runs the compaction as a turn, and the work log notes it. The latest reading is saved with the chat.
- **Usage limits.** **/usage** asks Codex for the account's rate-limit windows (`account/rateLimits/read`). It shows them above the composer, each with the share used and when it resets, plus the plan and any free resets. The notice can be refreshed or dismissed.
- **Prompt history.** ↑ in an empty composer brings back this chat's earlier messages, newest first, chips included. ↓ goes forward, then back to the empty draft. Editing the recalled text ends browsing, as in T3.
- **Not included.** T3's plan mode (`/plan`, `/default`, proposed-plan cards) was left out at Macklin's choice. Also left out: Codex's `/feedback`, and T3's prompt stash and composer drafts across devices.

### Context the chat is aware of

Every message carries a short `<workspace_state>`: the vault, where new notes go, and each open note, PDF and book with what is on screen, the PDF page and the book chapter/progress. Bodies are not included. This can be turned off per chat pane (Workspace → Share what’s open). The exact state sent is inspectable from the paperclip beside each message.

**Chips** (T3 Code’s composer model) live inline in the message:

| Chip | Added by | Sent as |
|---|---|---|
| `note Title live` | `@` picker, note context menu, ⌘L with no selection | The note’s current text (including edits not yet saved) and revision, captured when the message is sent — a *live* reference |
| `pdf`/`book Title live` | `@` picker (open readers are listed first) | Path and current reading location at send |
| `note Title lines 12–18` | Select in Write, Source or Read view → ⌘L or right-click → Add selection to chat | The fixed text and its source range |
| `pdf Title p. 4` | Select in a PDF → ⌘L, toolbar Add to chat, or right-click | The fixed text, page (and printed label) and a plain page citation `[[…#page=4]]` |
| `code file.py lines 3–7` | Select in a Code tab or a notebook cell → ⌘L or right-click → Add selection to chat | The path, language, fixed text and line range; a notebook's also names its cell (`cell 2, line 2`, lines counted in the cell) |
| `book Title · Chapter` | Select in the Ebook reader → Add to chat in the selection menu, or ⌘L | The fixed text, chapter and a plain passage citation `[[…#epubcfi(…)]]` |

Clicking a chip opens its source at the passage. Pending note edits are saved before a message is sent, so Codex reading the vault sees the same text. After ⌘L, focus moves to the chat at once, so the next keystroke can never replace the selection that was quoted.

**Quoting never marks up a reader (0.2.189).** Readers draw highlights from links in notes (`#cfi=…&color=…` in books, `#page=…&selection=…` or `&rect=…` in PDFs, which Obsidian's PDF++ also draws), and conversations are saved as notes. So everything that leaves the chat cites without highlight fragments: PDF passages as page links (`[[Papers/A.pdf#page=4|A, page 4]]`), book passages as bare-CFI links (`[[Books/B.epub#epubcfi(…)|B, Chapter]]`, which open the exact passage but are not highlights). This applies to the context sent to Codex, the reader tools' “cite as” suggestions and the conversation note; highlight-style links Codex writes in a reply are rewritten to these forms when the reply is saved, and Codex's instructions reserve highlight links for when you ask for a highlight. Chips keep their precise link for navigating inside the app.

### Reader tools

Codex can call app tools during a turn (`second_brain` namespace, registered with Codex’s `dynamicTools` and answered through `item/tool/call`). The window answers from the live readers when a document is open and loads the file from the vault otherwise, so nothing needs to be open:

| Tool | Returns |
|---|---|
| `reader_state` | Open notes, PDFs and books: on screen or not, page/zoom or chapter/page-in-chapter/progress, citation links, current selection, and an excerpt of the visible page (longer for on-screen readers, capped per document) |
| `document_outline` | PDF metadata, page count and outline with page numbers; book title, author and numbered chapters with the reader’s position marked |
| `read_pdf` | Text of a page or range (default: the page the reader is on), up to 10 pages per call, with citation links |
| `read_book` | A chapter by number, or the passage around the reader’s position with a `⟦the reader’s page begins here⟧` marker; long chapters return 12,000-character parts with a continuation offset |
| `search_document` | Up to 30 case-insensitive matches in a PDF or book with page/chapter and snippet |

Each call appears in the work log with its answer expandable (“Read Deep Work, chapter 5”). Messages stay small; text is fetched only when Codex asks. EPUB parsing yields between sections to keep typing responsive.

### Permissions

| Mode | Codex policy | Behaviour |
|---|---|---|
| **Ask first** (default) | `on-request`, read-only sandbox | Reads and searches the vault freely; asks before any write, network access or command outside the sandbox |
| **Edit vault** | `on-request`, workspace-write | Changes files in the vault without asking; asks for anything else |
| **Full access** | `never`, full access | No prompts |

Requests appear above the composer with Deny, Allow for this chat and Allow once. T3 Code maps its approval mode to Codex’s `untrusted` policy; with Codex 0.157.1 that asked before every `cat note.md`, which makes a notes assistant unusable, so Ask first uses a read-only sandbox instead (verified: reads ran without prompts, an append asked and a decline left the file unchanged). The native chat keeps this Ask first and adds T3's Auto above Edit vault (Codex's `auto_review` reviewer, Claude Code's `auto` mode; [native-chat.md](native-chat.md), October 28, 2026). The shared draft/review workflow in the specification is not built yet, so in the edit modes Codex writes the working files directly; the file watcher and external-change protection handle those writes like any other editor’s.

## Architecture

Follows T3 Code’s server/client split, with the Electron main process as the server.

- `electron/codex/protocol.ts`, `errors.ts` — Effect JSON-RPC transport over stdio, adapted from T3’s `effect-codex-app-server` (newline-delimited messages without `jsonrpc`, a Deferred per request, server requests handled in a forked scope so a waiting approval never blocks reading).
- `electron/codex/process.ts` — spawns `codex app-server` per scope. A Finder-launched app has launchd’s PATH, so PATH is read once, asynchronously, from the login shell (T3’s `fixPath`) plus common install directories. `SECOND_BRAIN_CODEX_PATH` overrides the executable.
- `electron/codex/session.ts` — one app-server process per active thread (T3 `CodexSessionRuntime`): `initialize`, `thread/start` or `thread/resume` with fallback, `turn/start` with per-turn policy/model/effort, `turn/interrupt` after cancelling parked approvals, approvals, dynamic tools, and item normalization into work-log entries. Payloads are narrowed field by field rather than decoded with T3’s 43,644-line generated schema, which predates Codex 0.157.1 and silently drops notifications that fail to decode.
- `electron/chat-service.ts` — the `ChatService` Effect service: owns thread read models, ingests runtime events (T3 `ProviderRuntimeIngestion`, reduced to one provider), persists threads, retires idle sessions beyond three, probes status and models, and emits sequenced events. `electron/chat-schema.ts` validates IPC input and stored threads.
- `src/shared/chat.ts`, `chat-context.ts`, `chat-tools.ts` — the read model and sequenced event reducer, chip/record format and provider projection (`[Note: Title; ref=…]` markers plus one escaped `<vault_context>` envelope), and tool specs.
- `src/shared/chat-skills.ts` — the `$skill` mention grammar, skill labels and search.
- `src/shared/chat-threads.ts` — the chat list's lifecycle: sections, automatic settling, pin/settle/un-settle, waking, order, row times and previews.
- `src/chat/` — the pane (`ChatPane`, `ChatSidebar`, `Timeline`, `ChatMarkdown`, `ContextChip`), the CodeMirror composer (`Composer`, `composer-editor`: the prompt is one flat Markdown string; `[label](brain-context://v1/<kind>/<id>)` links display as atomic chips), a frame-batched store, the add-to-chat bridge, capture helpers, link handling for Codex’s file citations, and `tools/` (live-reader registry, text extraction, tool host).

Chat history is operational state in the app data folder (`chats/<vault hash>/<thread>.json`); each chat is also written to the vault as a note (below).

## Conversation notes (0.2.187–0.2.188)

Every chat is saved as an ordinary Markdown note, automatically, as the specification asks (§3); there is no switch and no save button. After the first reply, `ChatService` writes `Conversations/<date> <title>.md` (the folder is configurable in Settings → Notes & templates → Chat conversations and follows folder moves like the other note folders). The note has `chat: <id>` and `created` properties, the chat title as its heading, and each turn under `## You · 14:02` / `## Codex · 14:03`:

- chips become wiki links (`[[Ideas/Garden|Garden]]`, `[[Books/Deep Work.epub|…]]`) and quoted selections follow the message as `> [!quote]` callouts citing the page or passage without highlight fragments (see Quoting never marks up a reader);
- Codex's work is a folded `> [!summary]-` list (reads, commands, edited files as links, tool calls, declined or failed steps); reasoning summaries and the per-message workspace state are left out;
- absolute file links in replies are rewritten to vault-relative links, so they open in the app and in Obsidian.

Later turns are **appended** once each turn ends, with a revision check like the editor's own saves, so text added to the note is kept; a conflicting edit simply waits for the next turn. The chat record stays authoritative: editing the note does not change the chat or what Codex remembers. A note moved within the vault is followed by filename and `chat` id; if it was deleted or cannot be found, the next turn writes the whole conversation to a new note. Chats saved before 0.2.187 get their note when the chat history is first read. **Open conversation note** in the chat header opens it beside the chat. Deleting a chat from Recent chats keeps its note.

Turning chat material into notes of its own (“make notes from this”, promotion with links back to the source) is a separate, later feature.

The format is meant to be read back later (role headings, the `chat` id and time-ordered turns), which is what making conversations editable will need.

## Specification status

Implemented from §§6 and 8: Codex through its supported app-server integration with streamed events, interruption, tool activity and approvals; `@` mentions with labelled chips backed by stable records; live references refreshed on send versus fixed captured selections; the context supplied with each turn kept inspectable, including note revisions; reader attachment with current location; Codex remains unavailable-but-harmless when the CLI is missing.

Not yet implemented, and not resolved by this increment:

- **Conversation authority** (§5, engineering question 2). Chats are saved as vault notes (0.2.187), but the note is a copy: editing it does not change the chat or Codex's context. Editing earlier messages, “continue from here” branches and Markdown reconciliation are future work.
- **Per-conversation working directory and bookmarks** (§1). Codex runs with the vault root as its working directory.
- **Shared drafts, baselines and review** (§5), inline AI edit actions (§4) and workflows (§7).
- **The context summary sidebar** (§6). Per-message context is inspectable; a pinned-sources panel is not.
- Other providers, remote hosts, image attachments, plan mode and Codex user-input questions.

## Provenance

T3 Code at `371b52d9dad76876f84609a4cd0f80eaa757b69c` (MIT, notice in THIRD_PARTY_NOTICES.md): the transport and errors are adapted source; the session runtime, event model, read model, composer chip and context-envelope formats are reduced reimplementations. Protocol shapes were checked against `codex app-server generate-ts` from Codex CLI 0.157.1 (including `--experimental` for `dynamicTools`), and the session, approvals and dynamic tools (including after `thread/resume` in a new process) were exercised against the real CLI.

## Validation

- `npx vitest run tests/chat.test.ts` — chip parsing and projection (including envelope escaping), sequenced events, stored-thread and IPC validation, policies, item and tool titles, stderr filtering, the transport with split chunks and server requests, citation links and search helpers.
- `npx vitest run tests/chat-markdown.test.ts` — note names, header and id, roles, chip links, quotes, work summaries, dated turns, link rewriting, and a saved conversation producing no book highlights or PDF selection/area annotations through the readers' own selectors.
- `npx vitest run tests/chat.test.ts` — turn folds: work and earlier replies hidden behind "Worked for", one trailing step folded but not several, failures or errors, running turns open under "working", lone thinking unfolded; minimap items. `npm run test:chat-claude` also checks the fold, the minimap preview and jump, the per-message reminder and a code-span file linked at turn end.
- `npx vitest run tests/chat-file-references.test.ts` — the old-chat conversion: code spans resolved to vault files by path, title, absolute path and partial path; shared names settled only by touched files and folders (the vault itself as `/`), most recent first, and bare titles only when unique; a root file doesn't claim a shared name; non-files and code blocks left alone; links written as titles or paths. `npm run test:chat-claude` converts a seeded old Claude chat and checks its note, backup and the wiki-link instruction.
- `npx vitest run tests/claude-provider.test.ts` — Claude's catalog from the CLI's model list (aliases folded, windows, efforts, thinking), the `[1m]` model id, `$skill` → `/skill` dispatch and tool titles.
- `npm run test:chat-claude` — a stand-in SDK (`archive/electron/scripts/fake-claude-sdk.mjs`): the model dropup's rail and rows, traits reaching the SDK, the provider lock, a live model switch, resume after a new effort, a Bash approval, permissions changed mid-reply, /usage, skill dispatch, a reply after thinking shown once, a file-name code span opening its note, and no sideways scroll for a long chip.
- `npx vitest run tests/chat-skills.test.ts` — `$skill` mentions (a letter required, amounts left alone), skill labels and search, and the composer's `/`, `$` and `@` triggers.
- `npx vitest run tests/chat-threads.test.ts` — automatic settling and its exceptions, settle/un-settle keeping pins, pinning as promotion, waking, section order and search, row times, plain-text previews.
- `npm run test:chat` — hidden temporary app against `archive/electron/scripts/fake-codex.mjs`, a deterministic app server: conversation notes (created after the first reply, appended with edits kept, opened from the header, written again after deletion, older chats backfilled), provider detection, `@` attachment, the exact context sent, ⌘L from a note and a PDF, book Add to chat, all reader tools with closed and open documents, approvals, queueing, Stop, restart and resume, the chat list (rename, pin, settle, un-settle, waking on send, readable without Codex), skills (`$` menu, chips, `$name` sent), the `/` menu and /usage, a pasted image stored and sent as `localImage`, the context meter and Compact context, and ↑/↓ prompt recall.
- `npm run test:ribbon` (catalog now includes Chat).


## Tasks (October 3, 2026)

The Tasks applet's **Ask chat** button attaches a Tasks chip: the view's schedule and a guide to changing tasks. The `second_brain` namespace also carries task tools: `tasks_schedule`, `tasks_find`, `task_add`, `task_update`, `task_complete`, `task_skip`, `task_move_occurrence`, `task_change_following`, `day_reset` and `task_delete`. They change tasks through the applet's actions, so the completion ledger and Macklin Life sync stay correct. See [Tasks → Tasks in chat](tasks.md#tasks-in-chat-october-3-2026).

## The last stretch (October 5, 2026, 0.2.222)

Macklin asked for "a fuller list of features, the last stretch": context compaction and the files the agent looks at, as T3 Code does them, and "any other glaring holes". The holes came from a comparison with T3 Code, and he chose all four groups offered: rewind and fork; notifications and Scroll to end; richer replies; composer and questions. Behaviour follows T3 Code at [`cfa4f76`](https://github.com/pingdotgg/t3code/tree/cfa4f765ec05950a032b6c1cf9cdfff0c2391545) (its new orchestrator: `ClaudeAdapterV2.ts`, `CodexAdapterV2.ts`, `MessagesTimeline.tsx`, `ChangedFilesTree.tsx`, `ComposerPendingUserInputPanel.tsx`, `ThreadNotificationCoordinator.tsx`, `packages/shared/src/toolActivity.ts`). It is reimplemented here; no source was copied. Protocol shapes were checked against Codex CLI 0.160.0 (`codex app-server generate-ts --experimental`) and the Claude Agent SDK 0.3.286 types.

- **Compaction.**
  - **The divider.** A compaction is a divider in the conversation, never folded away, and it shimmers while running. It reads "Context compacted 180k → 42k tokens":
    - Claude reports both counts at its compact boundary, which also resets the meter.
    - For Codex, the count before comes from the meter and the count after from Codex's next reading.
  - **While it runs,** the turn's header reads "Compacting context…".
  - **Compact context waits for a reply under way,** shown as "Queued: compact context", rather than refusing. A message can't steer into a compaction; it waits behind it.
  - **Automatic compaction.** Codex and Claude both compact by themselves; their compactions show the same way. Settings → Chat → "Claude compacts at" sets Claude's `autoCompactWindow`. It can be Claude's default or 100k to 1M tokens, and the meter's popover says which.
  - **Resuming after a break.** A Claude chat holding at least 100k tokens and idle for at least 70 minutes offers "Resume with less context". Claude's prompt cache has expired by then, so the whole history would be sent again. The choices are Compact, Keep full history, or Don't ask again (T3's thresholds).
  - **Other details.** Compacting an empty chat says "Start a conversation before compacting this chat". If Claude stops because the context refilled right after compacting, the chat says so.
- **Files the agent looks at.**
  - **In the work log.** A step that read, searched or listed files shows them as chips: "Read [Welcome] [Garden]", or "Searched for “garden” in [Ideas]". A chip opens its note, PDF or book, and ⌘-click opens it in the background. T3 shows paths only as text in its read rows; here they open, since a notes chat is about the notes it read.
  - **Where the paths come from.** Codex's parsed command actions give them (read, search, list), as do Claude's Read, Grep, Glob and LS tools and the app's own reader tools. They are stored vault-relative.
  - **The header's Files button** lists every file the chat changed or looked at, newest first.
  - **Changed files.** Each finished turn that changed files gets a card under its answer, after T3's ChangedFilesCard. It reads "2 changed files" with lines added and removed, grouped by folder. Each file opens on click and shows its diff on request.
- **Edit from here (rewind).** Each of your messages has Edit from here. After a confirmation, that message and everything after it leave the chat, its conversation note and the agent's memory, and the message comes back to the composer with its chips and images. Files the agent changed stay as they are; the vault has no checkpoints, so T3's "Revert files too" has no counterpart.
  - Codex rewinds with `thread/revert {beforeTurnId}`.
  - Claude restarts its session and resumes at the last entry of the turn before (`resumeSessionAt`). The anchor is recorded for each turn from now on, so chats from before this can't rewind on Claude.
  - The note is cut at that message's `## You` heading.
- **Fork from here.** Each reply has Fork from here, which opens a new chat, "<title> (fork)", with the conversation through that reply. Its header links back to the original.
  - The agent's memory is forked too: Codex with `thread/fork {lastTurnId}`, Claude with `forkSession` at the turn's anchor. This happens in the new chat's own session, redone until its first reply, so an unsaved fork is never lost.
  - Images are copied, and the fork gets its own note.
- **Questions.** Claude's AskUserQuestion and Codex's `request_user_input` come to a card above the composer, after T3's ComposerPendingUserInputPanel. It shows one question at a time with its options, several where allowed, or a typed answer, and Skip. Claude was previously told to ask in its reply instead.
- **Notifications.** When a reply finishes or fails, or the agent waits for an approval or an answer, while the chat isn't on screen or the app is in the background, you get a system notification and the chime, following the Notifications settings. Clicking it brings the chat up. Settings → Chat → "Tell me when a chat needs me" turns it off.
- **Scroll to end.** Scrolled up during or after a reply, a pill brings you back to the end.
- **Richer replies.** Math, Mermaid diagrams and callouts render in chat replies as they do in notes. A diagram shows as code until its reply finishes streaming.
- **Quoting a reply.** Select text in a reply and choose Quote in reply. It becomes a `reply` chip, sent as a quotation from the agent's own earlier reply. The chip scrolls back to the reply, and the note quotes it.
- **The composer.**
  - **Drafts** (text, chips, and images up to 4 MB) and queued messages now survive a restart. Queued messages come back to the composer rather than sending by themselves.
  - **Dragging notes in.** Notes, PDFs and books dragged from the file explorer become chips.
- **Also:** a message's time shows its full date on hover.

Validation: `tests/chat-stretch.test.ts` (paths, chip titles, the Files list, changed-file sums, compaction titles, rewind's turns and note cut, the history event and reply quotes); `npm run test:chat-stretch` (everything above against the stand-in Codex and Claude, including revert, fork and resume-at reaching the agents, and a draft after a restart). `test:chat`, `test:chat-claude`, `test:chat-sessions`, `test:task-chat`, `test:settings`, `test:notifications` and the theme sweep pass.
