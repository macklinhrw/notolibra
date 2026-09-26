# AI chat — first increment (0.2.184)

A **Chat** pane talks to the Codex CLI installed on this computer. It knows what is open in the workspace, attaches notes with `@`, quotes selections from notes, PDFs and books, and can read any PDF page or book chapter in the vault through app-provided tools. Codex is the only provider in this increment; the provider boundary follows T3 Code so another provider can be added later without changing the pane.

Open it from the ribbon (Chat), New tab → Applications → Chat, or by adding a selection with ⌘L. It opens beside the documents it discusses and behaves like any other pane (tabs, splits, persistence).

## What works

- **Conversation.** Streamed replies, Markdown with code blocks and tables, a work log of what Codex did (reads, searches, commands, file edits, tool calls, reasoning summaries) with expandable output and diffs, a live “Working for m:ss” row, Stop, and follow-ups typed while Codex replies are queued and sent when the turn ends.
- **Threads.** New chat, recent chats with delete, titles from the first message. History is restored after restart and Codex resumes its own thread (`thread/resume`), so earlier turns stay in the model’s context. If Codex cannot find the thread, it starts fresh and the chat says so.
- **Settings per chat.** Permissions (below), model and reasoning effort from `model/list`. The last choice becomes the default for new chats.
- **Availability.** Missing CLI, signed-out account and other failures show a notice with instructions and Check again. Notes keep working without Codex.

### Context the chat is aware of

Every message carries a short `<workspace_state>`: the vault, where new notes go, and each open note, PDF and book with what is on screen, the PDF page and the book chapter/progress. Bodies are not included. This can be turned off per chat pane (Workspace → Share what’s open). The exact state sent is inspectable from the paperclip beside each message.

**Chips** (T3 Code’s composer model) live inline in the message:

| Chip | Added by | Sent as |
|---|---|---|
| `note Title live` | `@` picker, note context menu, ⌘L with no selection | The note’s current text (including edits not yet saved) and revision, captured when the message is sent — a *live* reference |
| `pdf`/`book Title live` | `@` picker (open readers are listed first) | Path and current reading location at send |
| `note Title lines 12–18` | Select in Write, Source or Read view → ⌘L or right-click → Add selection to chat | The fixed text and its source range |
| `pdf Title p. 4` | Select in a PDF → ⌘L, toolbar Add to chat, or right-click | The fixed text, page (and printed label) and a `[[…#page=…&selection=…]]` source link |
| `book Title · Chapter` | Select in the Ebook reader → Add to chat in the selection menu, or ⌘L | The fixed text, chapter and a `[[…#cfi=…]]` source link |

Clicking a chip opens its source at the passage. Pending note edits are saved before a message is sent, so Codex reading the vault sees the same text.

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

Requests appear above the composer with Deny, Allow for this chat and Allow once. T3 Code maps its approval mode to Codex’s `untrusted` policy; with Codex 0.157.1 that asked before every `cat note.md`, which makes a notes assistant unusable, so Ask first uses a read-only sandbox instead (verified: reads ran without prompts, an append asked and a decline left the file unchanged). The shared draft/review workflow in the specification is not built yet, so in the edit modes Codex writes the working files directly; the file watcher and external-change protection handle those writes like any other editor’s.

## Architecture

Follows T3 Code’s server/client split, with the Electron main process as the server.

- `electron/codex/protocol.ts`, `errors.ts` — Effect JSON-RPC transport over stdio, adapted from T3’s `effect-codex-app-server` (newline-delimited messages without `jsonrpc`, a Deferred per request, server requests handled in a forked scope so a waiting approval never blocks reading).
- `electron/codex/process.ts` — spawns `codex app-server` per scope. A Finder-launched app has launchd’s PATH, so PATH is read once, asynchronously, from the login shell (T3’s `fixPath`) plus common install directories. `SECOND_BRAIN_CODEX_PATH` overrides the executable.
- `electron/codex/session.ts` — one app-server process per active thread (T3 `CodexSessionRuntime`): `initialize`, `thread/start` or `thread/resume` with fallback, `turn/start` with per-turn policy/model/effort, `turn/interrupt` after cancelling parked approvals, approvals, dynamic tools, and item normalization into work-log entries. Payloads are narrowed field by field rather than decoded with T3’s 43,644-line generated schema, which predates Codex 0.157.1 and silently drops notifications that fail to decode.
- `electron/chat-service.ts` — the `ChatService` Effect service: owns thread read models, ingests runtime events (T3 `ProviderRuntimeIngestion`, reduced to one provider), persists threads, retires idle sessions beyond three, probes status and models, and emits sequenced events. `electron/chat-schema.ts` validates IPC input and stored threads.
- `src/shared/chat.ts`, `chat-context.ts`, `chat-tools.ts` — the read model and sequenced event reducer, chip/record format and provider projection (`[Note: Title; ref=…]` markers plus one escaped `<vault_context>` envelope), and tool specs.
- `src/chat/` — the pane (`ChatPane`, `Timeline`, `ChatMarkdown`, `ContextChip`), the CodeMirror composer (`Composer`, `composer-editor`: the prompt is one flat Markdown string; `[label](brain-context://v1/<kind>/<id>)` links display as atomic chips), a frame-batched store, the add-to-chat bridge, capture helpers, link handling for Codex’s file citations, and `tools/` (live-reader registry, text extraction, tool host).

Chat history is operational state in the app data folder (`chats/<vault hash>/<thread>.json`), not vault Markdown.

## Specification status

Implemented from §§6 and 8: Codex through its supported app-server integration with streamed events, interruption, tool activity and approvals; `@` mentions with labelled chips backed by stable records; live references refreshed on send versus fixed captured selections; the context supplied with each turn kept inspectable, including note revisions; reader attachment with current location; Codex remains unavailable-but-harmless when the CLI is missing.

Not yet implemented, and not resolved by this increment:

- **Conversations as vault Markdown** (§3) and conversation authority (engineering question 2). History lives in app data; editing earlier messages, branching and Markdown reconciliation are future work.
- **Per-conversation working directory and bookmarks** (§1). Codex runs with the vault root as its working directory.
- **Shared drafts, baselines and review** (§5), inline AI edit actions (§4) and workflows (§7).
- **The context summary sidebar** (§6). Per-message context is inspectable; a pinned-sources panel is not.
- Other providers, remote hosts, image attachments, plan mode and Codex user-input questions.

## Provenance

T3 Code at `371b52d9dad76876f84609a4cd0f80eaa757b69c` (MIT, notice in THIRD_PARTY_NOTICES.md): the transport and errors are adapted source; the session runtime, event model, read model, composer chip and context-envelope formats are reduced reimplementations. Protocol shapes were checked against `codex app-server generate-ts` from Codex CLI 0.157.1 (including `--experimental` for `dynamicTools`), and the session, approvals and dynamic tools (including after `thread/resume` in a new process) were exercised against the real CLI.

## Validation

- `npx vitest run tests/chat.test.ts` — chip parsing and projection (including envelope escaping), sequenced events, stored-thread and IPC validation, policies, item and tool titles, stderr filtering, the transport with split chunks and server requests, citation links and search helpers.
- `npm run test:chat` — hidden temporary app against `scripts/fake-codex.mjs`, a deterministic app server: provider detection, `@` attachment, the exact context sent, ⌘L from a note and a PDF, book Add to chat, all reader tools with closed and open documents, approvals, queueing, Stop, restart and resume, history.
- `npm run test:ribbon` (catalog now includes Chat).
