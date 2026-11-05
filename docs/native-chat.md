# Native chat: architecture plan

Status: **accepted, October 19, 2026; M0, M1, M2 and M4 done, with M3's core and M5's rewind and fork** (see [Status](#status)). It ports the Electron Chat applet ([AI chat](ai-chat.md)) to the native app ([native/README.md](../native/README.md), [Native editor](native-editor.md)). Macklin asked for "a lot of effort into optimizing and making good long term architecture decisions for this one". Every major choice below has a decision record with the options, the evidence and the reason. The numbers were measured on this Mac on October 19; the method is given with each.

**Macklin's decisions (October 19, 2026; [product-design.md](product-design.md), "Native chat decisions")** supersede the plan where they differ, and the text below has been updated to match:
1. **Rust only.** Rust speaks `codex app-server` JSON-RPC and the `claude` CLI's stream-json and control protocol directly. No Node, no sidecar, no ACP.
2. **Local logins only.** The locally installed `claude` and `codex` with their own logins; no API-key sign-in.
3. **One-time Electron import.** Electron's chats are imported once and the Electron app will be retired. The lease, the Electron patch, two-app races and the compatibility sidecars are gone. The native store is free to improve on Electron's format (crash safety, append-friendly writes, fast open), but it reads Electron's files losslessly, and the import is idempotent and never writes Electron's files.

## Summary of decisions

1. **Provider boundary: speak each agent's own protocol from Rust, with no Node, no sidecar and no ACP for Codex or Claude** ([D1](#d1-provider-boundary)).
   - **Codex:** `codex app-server` JSON-RPC over stdio, spawning the native binary directly. Initialize takes 20 ms.
   - **Claude Code:** the `claude` CLI's stream-json plus its control protocol, the protocol the Agent SDK speaks. Initialize takes 245 ms, so the process is started early to hide it.
   - **App tools:** served in-process to both. Codex receives them as dynamic tools; Claude reaches them as an SDK MCP server tunnelled over the same pipe (verified live).
   - **ACP:** both maintained ACP adapters run on Node, and ACP loses rewind, fork at a point, rate limits and in-process tools. An ACP driver stays possible later for other agents.
2. **A UI-free chat core decides; the app executes** ([D6](#d6-the-chat-engine-a-functional-core)). `ChatEngine` is a synchronous state machine: commands and provider events go in, thread changes and effects come out. It ports `ChatService` and is tested without gpui, processes or a clock.
3. **A native store, with a one-time import of Electron's chats** ([D5](#d5-data-model-and-storage)).
   - **Record:** Electron's thread schema, field for field (so imported chats are lossless and conversation notes identical), in the native app's support folder: a snapshot per chat plus an append-only journal.
   - **Crash safety:** journal lines are appended as a reply streams and fsynced at item and turn ends; snapshots are written atomically and only when the journal grows, so a long chat isn't rewritten every turn.
   - **Import:** Electron's folder is read, never written; a ledger makes it idempotent.
4. **Threads: no async runtime** ([D7](#d7-threads-executors-and-backpressure)). Each session has a reader, a writer and a stderr thread, as `code_lsp` does. Deltas coalesce per item before they reach the UI, which wakes once per frame. A single persistence thread appends the journal and writes snapshots.
5. **Messages are drawn by our own read-only Markdown element** ([D8](#d8-rendering-messages)). It is built from the note editor's Lezer parser, Reading-view rules and line layout, so chat and notes share one meaning of Markdown. A streaming reply reparses only from its last top-level block (about 1 µs per token, measured) and reshapes only changed lines.
6. **One virtualized gpui `list` per chat, with derived rows** ([D9](#d9-timeline-virtualization-and-rows)). Rows are estimated until measured and cached by width. Folds, diffs, terminals and images are created only when they are shown. `measure_all` is never used: it took 1.5 s at 10,000 rows.
7. **The composer is the note editor in a compact mode** ([D10](#d10-composer)). It has atomic chip widgets that never reveal their source, and it stores Electron's `brain-context://` chip links, so prompt history and stored messages stay interchangeable.
8. **Crates** ([D11](#d11-crate-boundaries)), merged from the plan's six for one developer:
   - `chat_model`: types, pure rules, the engine and the conversation-note text. No IO.
   - `chat_store`: the native store, the journal, `write_atomic`, conversation-note files and the Electron import.
   - `chat_runtime`: the stdio transport, process handling, the provider drivers (Codex now, Claude in M2), session actors, the service that ties engine, store and sessions together, and the fake CLIs.
   - The gpui code lives in `crates/app/src/chat/`.

## Sources and revisions read

| Source | Revision | Use |
| --- | --- | --- |
| Electron chat (`src/chat`, `electron/chat-service.ts`, `electron/codex`, `electron/claude`, `src/shared/chat-*`, tests, fakes) | `main` at 9bdca3eb | Feature reference; data format; tests to port |
| T3 Code, `.repos/t3code` (MIT) | `371b52d9dad76876f84609a4cd0f80eaa757b69c`; the October 22, 2026 look-and-feel pass read `3b95e7831b11b17627dff16843bc087bfca397ec`; visuals in replies (November 1, 2026) read `d897d3f3f00f2cb534c813e637154d39c8d1cff6` | Provider adapter and runtime-event taxonomy, timeline folds, composer behaviour; composer banners, questions, the queue, the context meter, steer segments, Scroll to end, the image dialog and Cite. Ideas only: no T3 code is ported into Rust. |
| Zed (GPL/AGPL) | `042e0406d33cfb312ea7e5796870671e0afa7383` | Agent panel architecture and performance lessons. **Ideas only; no code.** |
| GPUI Fast `list` (vendored, Apache-2.0) | `native/vendor/gpui-fast` 0.1.9 | Same `ListState` API as Zed upstream (follow-tail, `remeasure_items`, splice), plus retained scroll layers |
| gpui-base `TextView` (Apache-2.0) | 0.7.3 (registry) | Evaluated as a renderer (D8) |
| Codex CLI | codex-cli 0.163.0 (`generate-json-schema`, stable and `--experimental`); 0.166.0 checked November 4, 2026 | Protocol (D2) |
| Claude Code CLI | 2.1.302 (Bun 1.4.4 binary); 2.1.318 checked November 4, 2026 (`TESTED`) | Protocol (D3) |
| Claude Agent SDK | 0.3.286 in `node_modules`, `sdk.d.ts` and observed traffic | Wire shapes only. Its licence is "all rights reserved", so none of its code is ported (D3). |
| ACP | `agent-client-protocol` crate 3.4.0 (Apache-2.0); `@agentclientprotocol/claude-agent-acp` 0.93.0, `@agentclientprotocol/codex-acp` 2.2.2 | Evaluated (D1) |

Requirements come from [product-design.md](product-design.md): §3 (conversations saved as Markdown), §5 (editable conversations, still open), §6 (context, chips, live references), §8 (agent foundation), the chat entries 0.2.184 to 0.2.222, Claude Code (October 1), Terminal (October 2), Code files in chat (October 14), and [ai-chat.md](ai-chat.md).

## Measurements

These were measured on the M3 Max with a load average of 7.6–10.2 (other agents were building). No prompt was ever sent to a model. CLI runs used temporary `CODEX_HOME`/`CLAUDE_CONFIG_DIR` folders, so Macklin's configs were not touched. Scripts and generated schemas are in `/tmp/notolibra-chat-research`, outside the repository.

**Provider processes**

| Measurement | Median | p90 |
| --- | --- | --- |
| `codex app-server`, native binary, spawn → `initialize` response (warm home, n=12) | 20.3 ms | 21.7 ms |
| same, fresh `CODEX_HOME` each run (n=10) | 55 ms | 148 ms (first run 241 ms) |
| same, through the npm launcher (`codex.js`, a Node script) (n=10) | 88.4 ms | 106.4 ms |
| `model/list` / `account/read` / `skills/list` | 0.5 / 0.7 / 19.7 ms | 0.6 / 0.8 / 23.0 ms |
| `thread/start {ephemeral:true}` (no model call) | 25.5 ms | 34.7 ms |
| Codex exit after stdin closes (idle / after a thread started) | 3.1 / 124 ms | |
| `claude -p --input-format stream-json --output-format stream-json --verbose`, spawn → `initialize` control response (n=10) | 244.5 ms | 264.3 ms |
| same with `--bare` | 171.6 ms | 191.1 ms |
| Claude exit after stdin closes | 278 ms | |
| Claude with an SDK MCP server: CLI's MCP `initialize` → `tools/list` → `connected` | 233 → 550 → 852 ms after spawn | |

**Chat store (Electron format)**

A throwaway Rust benchmark in `/tmp/nchat-json-bench` used serde_json in release, reading a copy of the bytes of Macklin's largest chat file. It only read the file; the synthetic file repeats that chat's arrays 12 times.

| Measurement | Median | p95 |
| --- | --- | --- |
| Largest real chat (1.56 MB; 86 turns, 239 messages, 618 activities) parse | 2.02 ms | 2.43 ms |
| same, serialize | 1.03 ms | 1.43 ms |
| Synthetic 1,032-turn chat (18.7 MB; 2,868 messages, 7,416 activities) parse | 17.8 ms | 21.1 ms |
| same, serialize | 11.8 ms | 13.6 ms |
| same, serialize + write temp + fsync + rename | 27.1 ms | 30.8 ms |

The real store has 22 chats, 16 MB of JSON and 11 MB of images.

**Markdown, layout and parsing**

A throwaway workspace in `/tmp` built against native's lockfile and profiles. Parser and decoration crates ran at opt-level 3, as in the app's development build. gpui ran headless through `TestAppContext::build_with_text_system` with real Core Text shaping and no window. The fixtures are generated replies of 1,173, 5,220 and 20,269 words with headings, lists, tables, code in three languages, math and wiki links.

| Measurement | median / p95 |
| --- | --- |
| Full parse, `crates/markdown` (Lezer port): 1k / 5k / 20k words | 0.040/0.049 · 0.170/0.203 · 0.705/0.775 ms |
| Full parse, markdown-rs (`TextView`'s parser): 1k / 5k / 20k | 0.58/0.71 · 2.85/3.05 · 13.4/13.9 ms |
| Streaming, full reparse per 4-byte append: 1k / 5k / 20k | 32/43 µs · 0.169/0.194 ms · 0.683/0.742 ms |
| Reading-view decorations (`live_preview`, `reading: true`) per append: 1k / 5k / 20k | 24/33 µs · 0.134/0.162 ms · 0.616/0.678 ms |
| **Tail reparse** from the last top-level block, any length | 0.8–0.96 / 3.0 µs (decorations on the tail about 1–2 µs). In 120 checks the tail tree matched the full parse. |
| Tail worst cases: open 400-line fence / 150-item top-level list | 46/57 µs · 0.151/0.185 ms |
| Code colouring, 200-line block (rust / ts / python) | 1.55 · 1.48 · 1.12 ms |
| Growing code block re-coloured whole per append (200 → 400 lines) | 0.9–1.4 → 2.67/2.98 ms |
| Same block, `code_syntax` incremental parse colouring the last 40 lines | 0.196/0.241 ms |
| gpui `shape_text` at 700 px, cold: 79-word / 474-word paragraph | 0.127/0.148 · 0.710/0.742 ms; cached 0.2–0.5 µs |
| A whole 5k-word message, all 541 lines shaped cold | 6.8/7.4 ms |
| gpui `list`, 1,000 / 10,000 rows, about 20 visible: first draw | 4.45 / 1.62 ms |
| scrolling frames | 0.21/0.44 · 0.20/0.42 ms |
| last row growing every frame | 0.49/0.58 · 0.46/0.57 ms |
| same list with `measure_all`: first draw | **146 ms / 1,492 ms** |
| serde_json: 223-byte `item/agentMessage/delta` line | 0.92 µs to a `Value`, 0.25 µs to a borrowed struct |
| serde_json: 53 KB `item/completed` (50 KB command output) | 34–35 µs |
| serde_json: 10,000 delta lines, split and parsed | 2.8 ms |

What the numbers say:
- **The protocols are cheap.** JSON costs about 1 µs a line, and Codex is ready in 20 ms. Claude's 250 ms start is the only latency worth hiding.
- **Parsing is not where the time goes; shaping is.** Shaping costs 0.13–0.7 ms per paragraph, and a whole message costs 6.8 ms cold. Layout must therefore be cached per line and per width, and only changed lines reshaped.
- **The list scales**, as long as nothing measures every row.

## Decision records

### D1. Provider boundary

**Question.** How do Codex and Claude Code run from a Rust app with no Node or Electron, while keeping everything the Electron chat does? That means approvals, questions, skills, /compact, usage and limits, images, rewind and fork, resume, models and traits, reader tools and steering.

**Options**

| | Option | For | Against |
| --- | --- | --- | --- |
| A | **Native protocols from Rust**: Codex app-server JSON-RPC; Claude stream-json plus the control protocol | No extra runtime. Every feature the Electron chat has is reachable (table below). Fastest start. App tools in-process for both. One language. | We maintain two protocol clients and track two CLIs' changes. Claude's protocol is not publicly documented and uses hidden flags (D3). |
| B | **ACP** (`agent-client-protocol` crate, Apache-2.0) with the maintained adapters | One protocol, a mature Rust crate, and other ACP agents for free | Both maintained adapters are TypeScript on Node: `@agentclientprotocol/claude-agent-acp` 0.93.0 wraps the proprietary Agent SDK, and `@agentclientprotocol/codex-acp` 2.2.2 wraps the app-server. The Rust `codex-acp` is deprecated. Zed ships its own Node (v24) to run them. ACP v1 has no rewind and no fork point (`session/fork` is unstable and whole-session only). Rate limits exist only in `_meta`. Steering is a non-standard extension. App tools need a separate MCP process. The Claude adapter deliberately doesn't expose `resumeSessionAt`/`forkSession`. |
| C | **TypeScript sidecar**: the existing `electron/codex`, `electron/claude` and `chat-service.ts`, compiled with Bun and connected over a socket. This is what the unconfirmed [cross-platform proposal](cross-platform-core.md#agent-runtime) recommended. | Reuses tested code and Effect | It ships the Agent SDK, whose licence is "© Anthropic PBC. All rights reserved", inside our binary. It adds a third protocol (host ↔ sidecar) that we would have to design and version anyway. It adds a large runtime and a second language for one applet. Every reader-tool call crosses two process hops. Live reader state is in the host, so the sidecar would hold no authority and mostly relay. |
| D | **The SDK in a bundled Node** | Closest to Electron | It brings back Node, which this port is meant to drop, and it has the same licence problem as C. |

**Feature evidence** (from codex-cli 0.163.0's generated schema, Claude 2.1.302's observed traffic and `sdk.d.ts`, and ACP's `schema.json` 1.9.0):

| Feature | Codex app-server | Claude stream-json + control | ACP via adapters |
| --- | --- | --- | --- |
| Streamed text, reasoning | `item/agentMessage/delta`, reasoning deltas | `stream_event` (`text_delta`, `thinking_delta`) | yes |
| Tool cards with diffs | `fileChange` items, `item/fileChange/patchUpdated`, command output deltas | `tool_use` input and result; we build the diff (as Electron does) | yes |
| Approvals incl. "for this chat" | `acceptForSession`, permissions `scope: session` | `can_use_tool` → `updatedPermissions` (session) | `allow_always`, meaning varies by adapter |
| Questions, elicitation | `item/tool/requestUserInput`, `mcpServer/elicitation/request` | `AskUserQuestion` through `can_use_tool`; `elicitation` | `elicitation/create` |
| Skills | `skills/list`, `$name` / `UserInput{type: skill}` | `SKILL.md` folders (as T3), `/name` | commands list only |
| /compact | `thread/compact/start` | `/compact`, `compact_boundary` | slash text |
| Context meter / rate limits | `thread/tokenUsage/updated` / `account/rateLimits/read` | `get_context_usage`, `result.usage` / `get_usage` | meter yes / **no** |
| Images | `localImage {path}` | base64 image blocks | yes |
| Rewind | `thread/revert {beforeTurnId}` (stable) | `--resume-session-at <uuid>` (hidden flag) | **no** |
| Fork at a turn | `thread/fork {lastTurnId}` (stable) | `--fork-session` + `--resume-session-at` | **whole session only, unstable** |
| Resume after restart | `thread/resume` | `--resume <id>` | `session/load` |
| App tools | `dynamicTools` + `item/tool/call` (experimental) | in-process SDK MCP over `mcp_message` (verified) | separate MCP process |
| Steer | `turn/steer` (stable) | user message `priority: "next"` | non-standard |

**Decision: A.** Both CLIs are self-contained native binaries:
- Codex: 250 MB Mach-O, Apache-2.0.
- Claude: 268 MB, compiled with Bun.

So option A needs no runtime of ours. It keeps every Electron feature, and it is the only option that keeps rewind and fork, which product-design 0.2.222 requires. Option C's one advantage, reusing code, is smaller than it looks:
- The Electron Codex client is 751 lines and the Claude session 432.
- The protocol logic to port is a few hundred lines per provider.
- The bigger part, `chat-service.ts`, has to become Rust anyway, because the host owns persistence, notes, tools and the UI.

**What would change it.**
- If Claude Code drops its stream-json control protocol, option C or D becomes necessary for Claude only. The provider trait keeps that a driver-level change.
- If ACP gains rewind, fork at a point and rate limits, *and* Codex and Claude ship native ACP servers, an ACP driver could replace both. The internal event model follows T3's taxonomy, which maps onto ACP's `session/update` kinds, so that path stays open. An ACP driver for other agents (Gemini, Cursor) can be added on the Apache-2.0 crate without touching the UI.

**Relation to the specification.** §8 asks to "closely reuse T3 Code's implementation approach … and its Effect-based orchestration" for the Electron desktop. The native port keeps T3's *approach*: adapters behind one interface, a canonical runtime-event stream, approvals as request-id-keyed records, resume cursors and an idle reaper. It maps Effect's roles onto Rust:
- scoped resources become RAII owners whose `Drop` stops the process group;
- typed errors become error enums;
- services become traits passed in;
- fibers become owned threads with channels.

This replaces the TypeScript sidecar recommended by the cross-platform proposal; Macklin confirmed it on October 19.

### D2. Codex runtime

- **Executable.** On this Mac, `~/.local/bin/codex` is a Node launcher (`codex.js`). The real binary is `…/node_modules/@openai/codex/node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin/bin/codex`. Going through the launcher needs Node and costs 68 ms per start. Resolution order:
  1. `NOTOLIBRA_CODEX_PATH`;
  2. a native `codex` on the login-shell PATH, using `code_lsp::servers::Toolchain`'s `login_path()` (moved to a shared helper);
  3. if `codex` is a script, the platform package beside it (the layout above, matched by target triple);
  4. otherwise the launcher, with a notice that Node is being used.
- **Lifecycle.**
  - One `app-server` process per active chat, with `cwd` set to the vault root, and stdin, stdout and stderr piped. It starts in its own process group.
  - Stop: close stdin; SIGTERM the group after 2 s; SIGKILL 2 s later.
  - The process drop is the **last** thing a session's owner does. This avoids the shutdown deadlock Electron fixed on September 30.
  - The CLI exits within 3 ms (idle) or 124 ms (after a thread) of stdin closing, so an app crash doesn't orphan it.
  - Short-lived probe processes answer `model/list`, `skills/list`, `account/read` and `account/rateLimits/read`. The 20 ms start makes this fine.
  - At most three idle sessions are kept (Electron's cap). The least recently used idle one is retired on its own thread. A running session, or one with a pending request, is never retired.
- **Protocol.**
  - Newline-delimited JSON with no `jsonrpc` field, as Electron's transport has it.
  - `initialize {clientInfo: {name: "notolibra", …}, capabilities: {experimentalApi: true}}`, then `initialized`.
  - Methods used, all stable in 0.163.0 except as noted:
    - Threads: `thread/start` (`dynamicTools` is experimental), `thread/resume {excludeTurns: true}`, `thread/fork {lastTurnId}`, `thread/revert {beforeTurnId}`, `thread/compact/start`.
    - Turns: `turn/start` (per-turn `approvalPolicy`, `sandboxPolicy`, `model`, `effort`, `localImage`), `turn/steer {expectedTurnId}`, `turn/interrupt`.
    - Probes: `model/list`, `skills/list`, `account/read`, `account/rateLimits/read`.
  - Server requests answered:
    - command, file-change and permissions approvals;
    - `item/tool/requestUserInput`;
    - `mcpServer/elicitation/request`, after T3's elicitation mapping as Electron ports it;
    - `item/tool/call`.
  - Unknown server requests get `-32601`.
  - Electron ignores reasoning and command-output deltas. The native chat consumes `item/reasoning/summaryTextDelta` and `item/commandExecution/outputDelta`, closing Electron gap 8: long commands showed nothing until they finished.
- **Types.** Hand-written serde structs for the ~25 methods and items we use. Unknown item types and fields are tolerated (`#[serde(other)]`, `Option`, a raw `Value` for debugging). The full schema is not generated: Electron found that T3's generated 43,644-line schema predated the CLI and *silently dropped notifications that failed to decode*. The generated schema is used to *check* us instead (D12).
- **Version policy.** The protocol carries no version. The CLI version comes from `initialize.userAgent` (`…/0.163.0 …`).
  - **Minimum:** 0.160. That is the oldest version Electron checked `thread/revert`, fork and `localImage` against.
  - **Older versions:** a notice, "Update Codex to use this chat".
  - **Newer versions:** used, with a weekly conformance check (D12).
  - **Experimental fields** (`dynamicTools`) have a fallback (D4).
- **Permissions.** Exactly as Electron maps them (`codex/session.ts:76-82`):

  | Mode | Approval policy | Sandbox |
  | --- | --- | --- |
  | Ask first | `on-request` | read-only |
  | Edit vault | `on-request` | workspace-write |
  | Auto (October 28, 2026) | `on-request` | workspace-write, with `approvalsReviewer: "auto_review"` |
  | Full access | `never` | danger-full-access |

  `approvalsReviewer: "user"` is set in every mode but Auto.
- **Auth.** The user's own Codex login, read with `account/read`. The chat never handles credentials. If the account is missing, a notice says "Run `codex login`" and offers Check again. There is no in-app login in this plan.

### D3. Claude Code runtime

- **Executable.** `NOTOLIBRA_CLAUDE_PATH`, else `claude` on the login PATH. It is the native Bun binary; no Node is needed.
- **Launch** (one long-lived process per chat). These are the flags the SDK passes, observed in `sdk.mjs`'s argument building and checked against `claude --help` and the binary:

  ```
  claude -p --input-format stream-json --output-format stream-json --verbose
         --include-partial-messages --permission-prompt-tool stdio
         --mcp-config '{"mcpServers":{"second-brain":{"type":"sdk","name":"second-brain"}}}'
         --setting-sources user,project,local --append-system-prompt <instructions>
         [--add-dir <chat store>/files] --permission-mode default|acceptEdits|auto|bypassPermissions
         --model <id>[1m] --effort <level> --settings '{"fastMode":…,"alwaysThinkingEnabled":…,"autoCompactWindow":…}'
         (--session-id <new uuid> | --resume <id> [--resume-session-at <uuid>] [--fork-session --session-id <new uuid>])
  ```

  The environment adds `CLAUDE_CODE_AUTO_CONNECT_IDE=0`.
  - **Session ids.** The app assigns them for new chats and forks, as Electron does. `system/init` doesn't arrive until a turn starts (verified), so nothing waits on it.
- **Control protocol.** It shares the NDJSON stream.
  - **Requests:** `{"type":"control_request","request_id","request":{"subtype":…}}`.
  - **Replies:** `control_response` with `success` or `error`.
  - **Withdrawals:** `control_cancel_request`.
  - **Host → CLI:**
    - Session: `initialize {sdkMcpServers, sdkMcpServerManifests?}`, `interrupt`, `set_permission_mode`, `set_model`.
    - Status: `get_context_usage`, `get_usage` (rate-limit windows; the SDK marks it experimental), `mcp_status`, `reload_skills`.
  - **CLI → host:** `can_use_tool` (approvals, and `AskUserQuestion` answered through `updatedInput.answers`), `mcp_message` (our tools), and `elicitation`.
  - **User messages** carry `uuid` set to our turn id. Steering uses `priority: "next"`.
  - **Initialize response:** `commands` (built-ins and skills), `models` (effort levels, adaptive thinking, fast mode, 1M), `account` and `claude_code_version`. This replaces Electron's separate probe.
- **App tools without a second process.** Declaring an `sdk`-type MCP server makes the CLI speak MCP to *us* through `mcp_message` control requests. Verified live: `initialize`, `notifications/initialized` and `tools/list`, after which `mcp_status` reported `connected`. Our replies carry `{"mcp_response": <JSON-RPC result>}`. Passing `sdkMcpServerManifests` (our initialize and tools/list answers up front) was meant to remove the round trips before `tools/list`. M2 found that Claude Code 2.1.302 reports the manifest `parked` but still asks over `mcp_message`; answered at once, the handshake costs about 20 ms (Status).
- **Hiding the 245 ms start.**
  - A Claude chat's process starts when its composer is focused or a provider is chosen, not when Send is pressed.
  - Effort, fast mode, thinking and auto-compact restart it with `--resume` (they are launch flags), as in Electron.
  - Model, context window and permission mode switch live.
- **Rewind and fork.**
  - Each turn records an anchor: the uuid of its last entry, taken from streamed messages, as Electron's `lastEntry`.
  - Rewind restarts with `--resume <id> --resume-session-at <anchor of the turn before>`.
  - Fork uses `--resume <src> --fork-session --session-id <new> --resume-session-at <anchor>`.
  - Chats from before anchors existed cannot rewind on Claude, as in Electron.
  - Electron never detects a lost Claude session (its gap 5). The native driver compares the first message's `session_id` with the one requested and reports `ResumeOutcome::Fresh`, which shows the same "could not restore" notice Codex gets.
- **Licence and clean room.** The Agent SDK is "© Anthropic PBC. All rights reserved". We implement the wire protocol from observed traffic, the CLI's `--help` and the shapes in `sdk.d.ts` (an interface description), never from the SDK's JavaScript. This is recorded in the driver's header and in THIRD_PARTY_NOTICES.md (nothing to add, as nothing is copied).
- **Hidden flags are the main risk.** `--resume-session-at`, `--permission-prompt-tool` and `sdkMcpServers` are not in `--help`.
  - Mitigation: the driver checks `claude_code_version` against a tested range. The weekly conformance run (D12) starts the installed CLI with every flag and control request we use, without a prompt, and fails loudly.
  - If a flag disappears, that feature degrades with a notice (for example, "Rewind needs Claude Code ≥ x"). The chat itself keeps working.
  - We don't set `CLAUDE_CODE_ENTRYPOINT` to impersonate the SDK. The handshake and every control request work without it (M2); whether a turn behaves differently can only be seen with a prompt, so it is left to Macklin's first real chats.
- **Auth and terms** (the open question in product-design, October 1). The CLI uses the user's own login. The chat never sees credentials; `initialize.account` reports the token source.
  - Anthropic's Agent SDK terms say third-party products shouldn't offer claude.ai login without approval.
  - Speaking the CLI's protocol directly doesn't change that: the product would still drive a claude.ai login.
  - For personal use this is the same as running Claude Code. Before distribution, see open question 3.

### D4. App-provided tools

The tools are Electron's set, in the `second_brain` namespace:
- reader tools: `reader_state`, `document_outline`, `read_pdf`, `read_book`, `search_document`;
- the ten Tasks tools.

As in Electron, terminal and code reach the agent as chips captured at send, not as tools.

- **One `ToolHost`** (in `chat_provider`) receives `call(name, args, reply)` from either driver and answers asynchronously. The drivers are only transports:
  - Codex: `dynamicTools` on `thread/start`, answered from `item/tool/call` with `{contentItems: [{type: "inputText", text}], success}`.
  - Claude: our MCP server inside the control channel (`tools/list`, `tools/call`). Claude sees the tools as `mcp__second-brain__<tool>`.
- **Fallback for Codex.** `dynamicTools` is experimental (it needs `experimentalApi`). If it goes away, the same `ToolHost` is served as a standard MCP server: a tiny `notolibra-mcp` stdio binary that relays to the app over a Unix socket, configured through `thread/start`'s `config.mcp_servers`. This is built only if needed, and noted as a risk.
- **Where answers come from.** The app's implementation, `crates/app/src/chat/tools.rs`, answers from live readers when the document is open and from the vault file otherwise:
  - **Live state** (page, chapter, selection, visible text) is read on the UI thread in microseconds: `PdfPane::page`, `page_count`, `selected_text`, `passages`; EPUB `current()` and `selection()`.
  - **Text extraction** runs on background threads: the PDF `textindex::Reader::page(n)`; EPUB chapter text through a new worker command built on `range_text`.
  - **The reply** goes straight to the session's writer thread, so the reader thread is never blocked.
  - **New public accessors** are needed: the PDF outline and index; PDF text for a file that isn't open (built from `TextIndex::start` and `DocumentModel::open`); EPUB chapter text.
  - **Budgets** are identical to Electron's:

    | Tool | Limit |
    | --- | --- |
    | `read_pdf` | 10 pages, 24,000 characters |
    | `read_book` | 12,000-character parts |
    | `search_document` | 30 matches |

    The `cite as` links have no highlight fragments (0.2.189).
- **Tasks tools** call the Organize applet's task actions (`crates/organize`), so the completion ledger and sync stay correct, as `src/tasks/agent.ts` does.

### D5. Data model and storage

**What Electron has** (read once by the import).
- Each chat is `~/Library/Application Support/Second Brain/chats/<sha256(vault root) hex, first 16>/<thread id>.json`, rewritten whole (`.tmp` then rename), debounced 800 ms. It holds meta, settings, `providerThreadId`, lifecycle, `messages`, `activities` and `turns` (types in `src/shared/chat.ts`, schema in `electron/chat-schema.ts`). There is no schema version; a file that fails to decode is skipped.
- Images live in `images/<thread>/`; `link-migration-backup/` holds notes saved before the October 1 link conversion.
- Drafts, queues, visits and favourites are in the renderer's `localStorage` (Chromium LevelDB keyed by Electron pane ids); they are device conveniences and are not imported.

**Decision: a native store with Electron's record, a journal, and a one-time import** (Macklin, October 19).

1. **The record.** `chat_model::ThreadRecord` mirrors Electron's stored thread field for field, with identical serde names. Every struct keeps unknown fields in a flattened map and writes them back, so nothing Electron stored is lost. Message text is `Arc<str>`-backed, so handing a snapshot to the writer copies pointers.
2. **Layout.** `<support>/chats/<sha256(vault root)[..16]>/`:
   - `threads/<id>.json`: the snapshot, `{"format": 1, "generation": n, …record}`.
   - `threads/<id>.journal`: JSON lines since that snapshot; the first names the generation it extends. Each line is one change: a message, activity or turn upserted, text appended to a message, the meta replaced, or the history cut (a rewind).
   - `index.json`: one summary per chat (title, times, preview, status, lifecycle), so the list opens without parsing every chat; rebuilt from the threads if missing or stale.
   - `images/<id>/` as in Electron; `import.json`, the import ledger.
3. **Writes.** One persistence thread. While a reply streams it appends coalesced journal lines every 250 ms; item and turn ends are appended with an fsync. A snapshot (temp, fsync, rename, then a fresh journal) is written only when the journal passes 1 MB or a quarter of the snapshot, when a chat is closed, and on quit, so a long chat isn't rewritten at every turn (Electron rewrote 1.5 MB per turn).
4. **Recovery on load.** The snapshot is read, then journal lines whose generation matches are replayed; a torn last line ends the replay. A journal naming an older generation is discarded (the snapshot already holds it). Then Electron's `recover()` rule: running turns become "interrupted", streaming messages stop, running steps fail. At most 250 ms of streamed text can be lost, and nothing that completed.
5. **Fast open.** The list reads `index.json` only. A chat parses on a background thread (1,000 turns: about 18 ms) and its rows are laid out only as they come into view (D9).
6. **Import.** On the first open of the Chat applet in a vault (and again on demand), `chat_store::import` reads the Electron folder for that vault. Each thread decodes with Electron's own read rules (`parseStoredThread`, including its de-duplication of doubled Claude replies), keeps unknown fields, and is written as a native snapshot with its images copied (APFS clones). Provider thread and session ids, settings, pins, settle state, the note path and `through` come across, so chats resume and notes keep appending. The ledger records each source file's hash; a thread already in the native store is never overwritten, so running the import again changes nothing. Electron's files are opened read-only. `NOTOLIBRA_ELECTRON_CHATS` points it at a synthetic copy in tests.

**Conversation notes.**
- `chat_model::note` ports `src/shared/chat-markdown.ts` exactly, with `tests/chat-markdown.test.ts`'s expected strings as golden tests: the header and properties, `## You · 14:02`, chips as wiki links, quote callouts without highlight fragments, and the folded `[!summary]-` work list.
- `chat_store::notes` follows `note.through`, appends with a revision check, follows moves by the `chat:` id, rewrites a deleted note in full, and creates new notes with the Unique Note properties (`note_model::creation::properties`), as Electron does.
- Writes go through `chat_store::write_atomic(path, bytes, expected_revision)`.
- Settings come from the vault's `.second-brain/settings.md`: `conversationsFolder`, `chatNotifications`, `chatAutoCompact`.

**Leaving room for §5.** The record stays authoritative, as in Electron. When editable conversations are designed, the engine's `Rewind` and `Fork` commands, the per-turn anchors, and Codex's `thread/revert`/`fork` are the primitives a reconciliation would use.

### D6. The chat engine: a functional core

**Options.**
- (a) Port `ChatService` as an actor that owns its threads and talks to sessions directly.
- (b) T3's event-sourced orchestration: an event store, a decider, projections and command receipts in SQLite.
- (c) **A synchronous state machine that decides, with an app shell that carries out what it decides.**

**Decision: (c).** `ChatEngine` holds the loaded threads, pending requests, queues, session bookkeeping and the session cap.
- **Inputs:** `command(Command)` from the UI, `ingest(SessionKey, Vec<RuntimeEvent>)` from providers, and `completed(EffectId, EffectResult)` for finished effects.
- **Output:** an `Outcome` holding `changes` for views and `effects`:
  - start or retire a session;
  - send, steer, interrupt or respond;
  - persist (debounced or soon);
  - write the note;
  - notify;
  - copy images.
- **Why it suits this code base:**
  - It needs no async runtime; the native app has none.
  - It is deterministic to test with a fake clock: each Electron rule becomes a unit test. Examples: a lone thinking step doesn't fold; a compaction queues behind a running turn; a steer into a compaction is refused (since October 28, 2026 it stops the compaction and goes next); an approval wakes a settled chat.
  - It keeps all chat policy out of gpui.
- **Why not (b).** For one local user, T3's event store and projector cursors are overkill (T3 study, "Ideas to avoid"). We keep its idea of *command ids as idempotency keys*: a send carries a client id, so a double click or a retried send never posts twice.

### D7. Threads, executors and backpressure

| Work | Where |
| --- | --- |
| Reading a provider's stdout, splitting lines, `serde` into borrowed structs (0.25–1 µs a line), normalizing to `RuntimeEvent` | One **reader thread** per session |
| Writing requests, replies and tool results | One **writer thread** per session, fed by a channel |
| Draining stderr (only `ERROR` lines kept, as Electron does) | One stderr thread per session |
| Answering server requests (approvals wait on the user; tools wait on readers) | Never on the reader. Requests become events plus a responder; replies go to the writer. At most 32 in flight per session (Electron's cap); beyond that `-32001`. |
| Engine, thread model, row derivation, streaming tail parse (about 1 µs), live reader state | gpui main thread |
| Line shaping of changed lines; finished messages' first layout | Main thread, inside layout, only for rows in the list's overdraw |
| Code colouring of finished blocks, diffs, image decoding, EPUB/PDF text, store loads, skill and model probes | `cx.background_spawn` |
| JSON snapshots, journal appends, note writes | One **persistence thread** with a latest-only queue per thread |

**Delivery to the UI.**
- The reader pushes events into the session's inbox, a `Mutex<Inbox>`.
- `assistant`, reasoning and command-output deltas are **merged per (item, stream)** into one `String` as they arrive. The inbox therefore grows with the number of distinct items, not with tokens. This is the backpressure: a fast stream costs one string append per token, the UI sees at most one batch per frame, and the reader never blocks on the UI.
- An `AtomicBool` wakes the UI's `cx.spawn` loop once (the terminal's pattern, `app/src/terminal/mod.rs:142-209`). The loop drains every session's inbox into `ChatEngine::ingest` before the frame.
- The writer channel is bounded only by what we send (small requests), so it needs no limit.

**Smooth reveal** (Zed's idea, our implementation).
- The model's text is always complete.
- The view shows a reveal cursor that advances each frame by `max(pending / 12, 1 grapheme)`, so text arriving in bursts appears evenly within about 200 ms. Stop, completion and scrolling away show everything at once.
- It can be switched off if Macklin prefers raw speed; that is an engineering default.

**Several chats at once.**
- Sessions belong to a `ChatRuntime` gpui global, not to the pane. Chats keep running in background panes, unloaded tabs and other workspaces.
- A chat with no view applies its events to the model only: no rows and no layout.
- When a reply finishes or a request waits, the runtime emits notifications (Electron's 0.2.222 rules, Settings → Chat).
- An idle chat with no view leaves memory after 5 minutes (T3). The list keeps its summary.
- Chat panes are not in the tab unloader's `UNLOADABLE` set while a turn runs.

### D8. Rendering messages

**Options.**
- (i) A `NoteEditor` in Reading view per message.
- (ii) **Our own read-only Markdown element built from the editor's pipeline.**
- (iii) gpui-base's `TextView` (markdown-rs). It streams with a last-block reparse, has selection, and has a fade-in.

**Evidence.**
- `NoteEditor` has about 60 fields, fills its parent, owns its scrolling and has fixed padding (`view.rs:227-232`, `3769-3780`). That is the wrong shape for content-sized rows.
- `TextView` parses with a different parser from the notes: no wiki links, `==highlight==`, Obsidian callouts or embeds as the Lezer port has them. Its parser is 17–19 times slower to parse (above).
- `TextView` colours code at render time on the UI thread and measures all blocks.
- The editor's pipeline already runs without gpui up to layout:
  - `markdown::parse`
  - `live_preview::preview_decorations(reading: true)`
  - `math_regions`
  - per-line splitting
  - `layout::layout_line`
  - `reading::rhythm`

**Decision: (ii).** Extract the read-only half of `NoteEditor::refresh` into a `markdown_view` module: a document pipeline plus a gpui element that sizes to its content at the row's width. Then:
- **One Markdown.** A reply and its conversation note render alike: wiki links, callouts, math, `==`, tables and code colours with the theme's syntax roles.
- **Virtualization inside the message.** Each message keeps line heights with prefix sums, as the editor does, so only visible lines of a 20k-word reply are painted.
- **Streaming.**
  - Each frame, reparse from the start of the last top-level block. That takes about 1 µs, or at most 0.15 ms for a 150-item list. In 120 checks it matched a full parse.
  - Splice the tail's lines and reshape only lines whose text or style changed.
  - A full reparse is the fallback when the tail's start moves backwards (a setext heading or a table header).
- **Code blocks.** A finished block is coloured once in the background and cached by content hash. A growing block is coloured incrementally with `code_syntax` on a background thread (0.2 ms for its last 40 lines), and new lines show plain until their colours arrive. A whole growing block is never re-coloured on the UI thread (1.4–2.7 ms).
- **Mermaid** shows as code, as Electron does while streaming. Native notes don't render Mermaid yet; chat gets it when notes do.
- **Selection and copy.** Selection runs within a message, as source ranges, and copy yields Markdown. "Quote in reply" uses the selection. Selection across messages isn't supported; Electron has it only by DOM accident. This is an engineering default.
- **Links.** Wiki links and vault paths open through `PaneWorkspace::open_link` / `open_note_at` with `LinkOptions{side}`, beside the chat. ⌘-click opens in the background. Code files open in the Code applet at `:line`. `brain-terminal:`, `brain-chat-message:` and `brain-tasks:` map to native targets.

### D9. Timeline virtualization and rows

- **One gpui `list` per open chat.** `ListState` uses follow-tail (`FollowMode::Tail`), a 2,000 px overdraw and `ListMeasuringBehavior` set to measure visible rows only.
  - Follow pauses when the user scrolls up, and before a user-initiated height change such as expanding a fold.
  - The Scroll to end pill appears 160 px from the end, and following resumes within 48 px (Electron's thresholds).
  - The offset is saved per thread: the top row (by identity) and the offset into it, or "at the end", with the folds and steps opened; app-wide for the last 100 chats, in `<chat store>/chat-positions.json` (built October 28, 2026; Status).
- **Rows are derived, not stored.**
  - `chat_model::timeline` ports `timeline-rows.ts` and T3's `deriveTurnFolds`: user message, assistant message, work group, live "Working for", "Worked for …" fold, changed-files card and compaction divider.
  - Folds are recomputed only for the turn that changed. A turn change becomes a `splice` of that turn's row range, and a delta becomes a `remeasure_items` of one row.
  - A folded turn is one row. Its steps join the list only when it is opened.
- **Heights.** A row starts with an estimate (lines × line height from its character count) and is measured when it enters the overdraw. The measured height is cached by (row id, content version, width). After a resize, rows are remeasured lazily with the list anchored to the visible row.
- **Retained frames.** GPUI Fast's scroll layers skip render, layout and prepaint for rows already in the layer, so scrolling a finished chat costs little (the list measured 0.2–0.44 ms per frame at 1,000 and 10,000 rows). Only the streaming row is rebuilt.
- **Lazy content.**
  - Tool output, diffs, terminal text and image thumbnails are built when their card opens or enters the overdraw, and dropped when far off screen.
  - Diffs are a light unified-diff element (line backgrounds, colours on demand), not a full editor. Zed built full editors eagerly and paid 1.26 GB on restore.
  - Decoded images are kept in an LRU bounded by bytes (64 MB by default). Zed never releases them, which is #61813.
- **Minimap.** One canvas element draws ticks from the user-message rows' positions, using estimates where unmeasured. It is recomputed on splice only. Hover builds its preview text lazily. It appears as in Electron: shown with a gutter of 48 px or more, on hover below that, never in narrow panes.
- **Cards outside the list.** Approval, question, usage, resume and queued-message cards sit above the composer, as in Electron. They don't move the transcript.

### D10. Composer

**Options.**
- (a) A compact mode of the note editor (`NoteEditor` + `editor_core`).
- (b) gpui-base's `Input`, which has `auto_grow`, atomic `InlineToken`s and a completion provider.
- (c) A new small editor.

**Decision: (a).**
- It is the same IME, undo, pairing, list commands, `[[` completion and live preview as notes. The composer types like the note editor, which is the latency requirement.
- **Additions needed:**
  - padding and column settings;
  - a size-to-content layout between a minimum and maximum height;
  - a **chip** decoration kind that is atomic and never reveals its source (live preview reveals links at the caret today, `view.rs:3235`);
  - Enter to send and Shift-Enter for a newline;
  - triggers `@` (anywhere), `$` (anywhere) and `/` (line start), beside the existing `note_model::slash`.
- **Stored form.** The text is Electron's flat Markdown, with chips as `[label](brain-context://v1/<kind>/<id>)` links (`src/shared/chat-context.ts`). Stored messages, prompt history and drafts are interchangeable with Electron's.
- **Fallback.** Option (b) is kept for M1 only, if the compact mode slips; it is plain text without live preview.

**Chips and the menus.**
- **`@` menu:** open terminals, then open files, then the vault catalog through `index::of(root)` (`.md`, `.pdf`, `.epub`, code), up to 40, as in Electron.
- **`$` and `/`:** skills from `skills/list` (Codex) or `initialize.commands` (Claude). `/` also offers /model, /new, /compact and /usage. Commands that can't run say why.
- **Images:** paste, drop or pick; 8 images of up to 20 MB each.
- **Other files** (October 28, 2026; Status): any file or folder, pasted, dropped or picked, from the vault or not; T3's limits (50 MB a file; 20 files a message here); sent by path, PDFs to Claude also as documents.
- **Explorer drag:** notes dragged from the explorer become chips.
- **Live references.** Notes and code are captured at send from the open editor's draft text and revision, else from disk. Pending saves are flushed first. The cap is 40,000 characters.

**Vim mode** (November 3, 2026): the composer runs the Vim engine, and with focus on the chat (a second Escape) the timeline takes `j` `k` `]m` `[m` between messages, `gg` `G`, `yy` to copy one and `i` `a` back to the composer; embedded chats (the Learn tutor) have the same keys. ⌃C there, or in the composer's normal mode, stops the reply (⌘. in both modes), and `Space e q` edits the last queued message ([keymaps.md → Chat](keymaps.md#chat)).

**Prompt history and drafts.**
- ↑ in an empty composer recalls this chat's earlier messages, chips included.
- Drafts (text, chips, and images up to 4 MB) and the queue persist per thread (D5). The 4 MB is a draft's images together, in order, as Electron's `storedImageBytes`; images past it last the session only (built October 28, 2026; Status). Queued messages restored after a restart come back to the composer rather than sending, as 0.2.222 decided.

### D11. Crate boundaries

```
crates/chat_model     no gpui, no IO. Types (Electron-compatible serde), chips and the <vault_context> projection,
                      skills grammar, timeline rows and folds, thread lifecycle (settle), the conversation-note
                      text, instructions text, ChatEngine.
crates/chat_store     no gpui. The native store (snapshots, journal, index, images), write_atomic,
                      conversation-note files, the Electron import.
crates/chat_runtime   no gpui. JSON-lines transport (reader/writer/stderr threads, request map, server-request
                      responder), process groups, login PATH, the provider drivers (codex; claude in M2),
                      session actors, ChatService (engine + store + sessions, woken by a callback),
                      ToolHost (M3), and the fake CLIs as binaries (fake-codex; fake-claude in M2).
crates/app/src/chat/  gpui: the ChatRuntime global over ChatService, ChatPane, timeline, markdown_view element
                      (built from editor/'s parser, decorations and line layout), composer, cards, pickers.
crates/app/src/workspace/chat_host.rs   pane hosting, as feeds_host.rs; "chat" is already a tool kind.
```

New dependencies: `futures-channel`, `serde`, `serde_json`, `sha2`, `uuid`, `libc` for process groups, and, later, the `agent-client-protocol` crate. All are MIT or Apache-2.0.

### D12. Testing

- **Golden ports.** The pure Electron tests become Rust tests on `chat_model`:
  - `tests/chat.test.ts`: projection, escaping, policies, item titles and folds;
  - `chat-markdown`;
  - `chat-threads`;
  - `chat-skills`;
  - `chat-file-references`;
  - `chat-stretch` helpers;
  - `claude-provider` catalog;
  - code-chat chips.

  The expected strings are copied verbatim, so both apps produce the same notes and envelopes.
- **Store round-trips.** Every thread file in a *copy* of Macklin's store, made under `/tmp` and never the original, must decode, re-encode with unknown fields kept, and decode equal. The journal is checked by killing the writer at random points.
- **Engine.** Scenario tests feed `Command`s and recorded `RuntimeEvent` sequences with a fake clock. They check rows, effects and persisted snapshots for:
  - queue, steer, Stop and approvals;
  - questions;
  - compaction (divider, queued, refused steer);
  - rewind and fork for both providers;
  - settling and waking;
  - the session cap;
  - a lost resume.
- **Fake CLIs.**
  - `fake-codex` is a Rust port of `archive/electron/scripts/fake-codex.mjs`, with the same keyword scenarios (`RUN COMMAND`, `WRITE FILE`, `USE APP`, `ASK ME`, `TOOL …`, `SLOW`, `FAIL`, `THREAD TURNS`) and the same JSONL request log.
  - The JS fake stays as a cross-check: the Rust client must pass the same scenarios against both.
  - `fake-claude` is new. `archive/electron/scripts/fake-claude-sdk.mjs` replaces the SDK inside Node, so a Rust client can't drive it. `fake-claude` speaks stream-json and the control protocol, including `can_use_tool`, `mcp_message` to our tool server, `resume-session-at`, `fork-session` and `compact_boundary`, with the JS fake's keywords.
  - A `SPEED=<tok/s>` scenario streams a long reply for the performance checks.
- **Protocol conformance, no model calls.**
  1. Every request we send and every message our drivers accept is checked against the installed Codex's `generate-json-schema --experimental`, through the `jsonschema` crate as a dev dependency.
  2. A live smoke test starts the installed `codex app-server` and `claude` with temporary homes. It runs every handshake and read-only method we use (`initialize`, `model/list`, `skills/list`, `thread/start {ephemeral}`; Claude `initialize`, `mcp_status`, `get_context_usage`, our SDK MCP server reaching `connected`) and exits.
  3. Recorded transcripts: the fakes' logs, plus opt-in recordings from Macklin's normal use in the native app. A debug setting would write the raw protocol to a zstd file under `/tmp`. Recordings are replayed through the drivers; no extra model calls are made for testing.

  Steps 1 and 2 run in `cargo test -- --ignored` weekly and on every CLI update.
- **Hidden capture checks.** `NOTOLIBRA_CHAT_TEST=<steps>` runs hidden, with a scratch vault, a scratch chat store (`NOTOLIBRA_CHAT_STORE`) and the fakes (`NOTOLIBRA_CODEX_PATH`, `NOTOLIBRA_CLAUDE_PATH`). It never touches real app data, the clipboard or the screen, and the screen guard applies. Steps mirror `test-chat*.mjs`. Each saves pictures.
- **Electron parity.** `archive/electron/scripts/native-editor/capture-electron-chat.mjs` seeds the same chat JSON into a hidden Electron run (with `SECOND_BRAIN_TEST_DATA` and `fake-codex`) and pictures the same states: the empty chat, a streaming reply, a folded turn, an approval card, the chips row, the list docked and as a drawer, and a narrow pane. Comparison follows the icons method.
- **Performance** (`NOTOLIBRA_CHAT_PERF`): the targets below, on a synthetic 1,000-turn chat and the `SPEED=200` stream. Frame CPU time is measured to the end of draw, not to present, because hidden windows wait for drawables (README → Regression sweep).

### D13. Orchestration: subagents and background work

Requested October 22, 2026 (Macklin: "support the full orchestration system that the new t3code version is using: how it handles subagents, lineage display, agents list, etc in its right card; and how it displays background tasks, waiting status etc so there is no hidden information that is important"). After T3 Code `3b95e7831` (`ThreadRelationshipsControl`, `ThreadDetailsCard`, `V2LifecycleRow`'s subagent rows, `ProviderSubagentBar`, `ThreadActivityBanners`' background work, `threadExecution`'s `presentPendingBackgroundWork`, the contracts' `OrchestrationV2Subagent` and pending background tasks). Behaviour only; nothing ported.

- **Model** (`chat_model`):
  - `ThreadMeta.subagents` keeps each agent a chat launched: kind, title, type, prompt, model, status (Pending, Running, Waiting, Completed, Failed, Stopped), background, progress, result, tool uses, tokens, times, and the call that launched it.
  - A subagent's conversation is a chat of its own, `<parent>--<task>`, marked `subagent_of`. It has no note, sits outside the chat list, and is deleted with its parent.
  - `ThreadState.background` is the live set of background work. It is not stored: it ends with the session.
  - Summaries carry `parent`, `background`, `agents_running` and `forked_from`.
- **Events:**
  - `RuntimeEvent::Task` (Started, Progress, Updated, Finished): records are matched by task id or by the launching call.
  - `RuntimeEvent::Background`: the set, replaced whole.
  - `RuntimeEvent::Child`: an item or delta of an agent's conversation, applied to its chat under the agent's turn.
  - `Command::StopTask` and `Command::StopBackground` send `ProviderCall::StopTask`.
- **Claude Code:**
  - `task_started`, `task_progress`, `task_updated` and `task_notification` feed the records, and `background_tasks_changed` the set (ambient tasks left out). Task types: `local_agent` → Agent, `local_workflow` → Workflow, `local_bash` → Command, monitors, else Other.
  - Messages with a `parent_tool_use_id` (dropped until now) go to the agent's chat: its replies and tool calls, whole messages only.
  - A reply Claude starts by itself (when background work it waited on finishes) becomes a turn.
  - `initialize` sets `agentProgressSummaries` (a one-line status per agent) and `perTaskStopAffordance`, so Stop spares background agents and `stop_task` stops one.
- **Codex:**
  - A `collabAgentToolCall` with `spawnAgent` starts its receivers as agents, and its `agentsStates` update them.
  - `thread/started` with our thread as `parentThreadId` names the agent (`agentNickname`).
  - Notifications on an agent's thread go to its chat: its turns start and finish it, and its items and deltas are its conversation.
  - Stop is `turn/interrupt` on the agent's thread.
- **Interface** (`chat/pane/agents.rs`):
  - **Timeline:** the call that launched an agent shows the agent: a status avatar, the title, the latest progress or the result, the running time, and a link to its chat.
  - **Banner:** on the composer, "Running: npm test", or "Waiting on 2 subagents and 1 command" once the reply has ended. It has links to the agents' chats and Stop. Since October 28, 2026 it is a line at the timeline's end with the newest progress (Status, "the chat's state at the end of the timeline").
  - **Details card** (the header's panel-right button, `detailsOpen`): "Lineage · N running" with the parent agent or chat, forks, the active agents (time, hover card, Stop on hover) and "Previous agents (n)" folded. A Background section lists commands and monitors.
  - **An agent's chat:** read only. Its bar (the model, "Working · 1m 03s" or "Done in …", "Runs on its own", Open parent) takes the composer's place, and it never starts a session.
  - **Chat list:** agents' chats are left out, and a chat whose reply ended with work running shows "Waiting".
  - **Notifications:** agents' chats don't notify; their parent's reply does.
- **Status, October 22, 2026:**
  - `cargo test -p chat_model` passes 54; `cargo test -p chat_runtime --test orchestration` passes, against `fake-claude` (SUBAGENT, BACKGROUND, `stop_task`) and `fake-codex` (SPAWN AGENT).
  - The hidden `NOTOLIBRA_CHAT_TEST=claude` run passes 33 and `=all` passes 121.
  - Pictures: `native-chat-<agent-working|agent-done|agent-chat|background-waiting|codex-agent>.png`.

### D14. The app tools catalogue

Requested October 22, 2026 (Macklin: "we also should offer all the tools the original Electron app offered, for reading PDFs, ebooks, available tabs open and their contents, notes, getting note linked mentions/unlinked mentions, using the app's search, everything you could think of including stuff not in the original Electron app -- you should plan a good architecture for all these which will be throughout the future, and also make a screen where we can view all the available tools and their descriptions (developer screen)").

**Layers.** Three, each knowing only the one below it:
1. **Transport** (`chat_runtime::tools`, no gpui). `ToolHost` is what a session sees: specs, a call answered later through a `ToolReply` from any thread, and the work-log title of a call. `Tools` is a session's handle: the host plus the calling chat's id (`ToolContext`). Codex receives the specs as one `dynamicTools` namespace and calls `item/tool/call`; Claude lists them from our in-channel MCP server and calls `tools/call`. A result is text plus optional images (MCP `image` content, Codex `inputImage` data URLs), so a tool can return a rendered PDF page or a picture of a web page.
2. **Registry** (`app/src/app_tools/mod.rs`). One `Tool` value per tool: name, category, effect, description, input schema, work-log titles, and its handler. The specs offered to the agents, the instructions' tool paragraphs, the work-log titles and the developer screen all read this list, so a tool is added in one place. The host (`app_tools::host`) brings each call to the UI thread, checks the chat's permission for the tool's effect, runs the handler, records the call for the developer screen, and answers.
3. **Domains** (`app_tools/<domain>.rs`): workspace, notes, search, readers, web, tasks, app. A domain reads the app's live state on the UI thread (open tabs, unsaved drafts, reader positions, selections) and does slow work (index queries, PDF text, conversions) on a background thread. A handler is `fn(Call, &mut App) -> Task<ToolResult>`: `Task::ready` when the answer is at hand, a background task otherwise, so the UI thread is never held by a tool.

**Effects and permission.** Every tool declares one:
- **Reads**: allowed in every permission mode.
- **Shows**: changes only what is on screen (opening a note or page); allowed in every mode.
- **Changes**: writes to the vault or the app's data. Tasks tools are allowed in every mode, as in Electron (their changes have Undo in Tasks). Other changing tools (note edits, new notes) need Edit vault or Full access; in Ask first they refuse with a message the agent relays.

Edits go through the open note's draft when a pane shows it (as Organize's `AppNotes` does), so the editor, autosave and conflict checks behave as for typing; the agent's own file tools bypass that and can collide with unsaved edits.

**Naming.** `snake_case`, a verb first for actions (`read_note`, `search_vault`, `open_in_app`), a noun for state (`reader_state`). Arguments that name a note accept a vault path, a title or a `[[wiki link]]`, resolved as a click on the link would be. Tabs are named by the ids `list_tabs` returns. Electron's names stay as they were, so its instructions and stored chats still read right.

**Budgets.** Every tool bounds its answer (characters, rows, pages) and says how to continue (`offset`, `page`), as Electron's reader tools do. Errors are answers with `success: false` and a hint (which tool to call, which argument is wrong), never protocol errors.

**Growth.** With dozens of tools, the definitions cost context on every turn. Codex's `dynamicTools` take `deferLoading` (looked up on demand) and Claude Code defers MCP tools behind its tool search when they are many; the registry can mark rarely used tools deferred when that matters. First used October 28, 2026: `schedule_chat` and `manage_schedules` are `deferLoading` for Codex (Status, "chats agents start … and scheduled chat runs").

**The developer screen** (Applets → System → Agent tools, the `agent-tools` pane kind): every tool by category with its effect, description and input schema; a runner that calls a tool with JSON arguments through the same host and shows the answer and time; and the last calls the chats made (chat, tool, arguments, time, result).

**The catalogue** (✓ built October 22, 2026):

| Category | Tools |
| --- | --- |
| Workspace | `list_tabs` (every open tab: kind, title, path or address, where it is, what is selected), `read_tab` (a tab's contents: a note's or code file's current text, unsaved edits included; a PDF's page; a book's passage; a web page as Markdown; a terminal's output) |
| Notes | `read_note`, `note_info` (properties, tags, aliases, headings, outgoing links, dates), `linked_mentions`, `unlinked_mentions`, `resolve_link`, `list_notes` (a folder, by name or date), `list_tags`, `create_note`, `edit_note` |
| Search | `search_vault` (the Search applet's ranking, filters and drafts) |
| Readers (Electron's) | `reader_state`, `document_outline`, `read_pdf`, `read_book`, `search_document`, plus `view_pdf_page` (the page as an image) |
| Web | `browser_history`, `browser_bookmarks`; the app's browser, with the user's sign-ins (October 22, 2026; `app_tools/browser.rs`): reads `page_links`, `find_in_page`, `page_elements` (numbered links, buttons and fields; frames' too, refs `f7:14`), `view_web_page` (a picture; `save` keeps it for a reply), `wait_for_page` (text, an element, an address or the load), `web_downloads`; shows `browse` (open or search, wait for the load, read as Markdown), `navigate_tab`, `scroll_page`; changes (refused in Ask first) `click_on_page` (a real click when nothing covers the element, in frames too), `type_on_page` (a real Enter for `submit`; `real_keys`), `press_key` (real key events), `answer_dialog`, `save_web_page`, `add_bookmark`, `download_file` (a file into the vault with the browser's session; Status, "October 22, 2026: browser tools after human-browser"); clicks travel the pointer and typing goes key by key at a person's pace, and acting calls on one tab take turns; a waiting JavaScript dialog is named in every answer and stops acting tools (Status, "October 22, 2026: browser tools after T3's preview browser"); acting in a page needs a tab the chat controls, and `request_tab` asks the user for theirs (Status, "October 22, 2026: tab ownership") |
| Terminal | the app's visible terminal tabs, only when the user asks for one or points at one (October 22, 2026; `app_tools/terminal.rs`): reads `read_terminal` (lines by number, what runs), `wait_for_terminal` (text, the command finishing, quiet); shows `open_terminal` (beside the chat, without the keyboard; required `because`; its `command` is a change); changes (refused in Ask first) `run_in_terminal` (a command, waited on, its output), `send_terminal_keys` (keys for interactive programs), `close_terminal` (the chat's own terminals only); ownership, `request_tab` and `hand_over_tab` as for web tabs (Status, "October 22, 2026: terminal tools") |
| Tasks (Electron's) | the ten Tasks tools, plus `list_reminders` |
| App | `open_in_app` (a note, heading, PDF page or web address, in a tab beside the chat); `visual_format`, `html_preview`, `html_render` (visuals in replies, November 1, 2026; below) |

## Performance targets

| Scenario | Target | How it's checked |
| --- | --- | --- |
| Open a 1,000-turn chat (18.7 MB) | Load and parse in the background ≤ 40 ms (measured 17.8 ms parse). First frame with content ≤ 8 ms of main-thread work after load. No main-thread stall over 8.3 ms. | `NOTOLIBRA_CHAT_PERF=open` |
| Scroll it end to end at 120 Hz | Frame CPU p95 ≤ 4 ms, max ≤ 8.3 ms, including rows measured for the first time | wheel run as `NOTOLIBRA_WHEEL_TEST` |
| Streaming at 200 tokens/s into a 5k-word reply, following the tail | Chat work per frame p95 ≤ 1.0 ms. Whole frame p95 ≤ 4 ms. Reader thread CPU ≤ 2% | `fake-codex SPEED=200` |
| Typing in the composer while a reply streams | Event to frame within 1 ms of the note editor's own figure on the same build (release p95 9.3 ms; development 6.4–10.2 ms) | the `NOTOLIBRA_EDITOR_LATENCY` harness pointed at the composer |
| Ten chats streaming in background panes | ≤ 0.2 ms per frame on the main thread in total; no layout for unseen chats | perf step `background` |
| Provider ready | Codex ≤ 50 ms after Send (warm). Claude ready before Send when the composer was focused ≥ 300 ms earlier. | timestamps in the log |
| Memory, a loaded 1,000-turn chat | ≤ 3 × its JSON size plus 20 MB, with layouts only for the overdraw | `footprint` in the perf step |
| Persistence | No write on the main thread. Streamed text lost to a crash ≤ 250 ms. | journal kill test |

## Feature map

Everything in product-design and ai-chat.md, with the milestone that brings it.

| Feature (source) | Native design | M |
| --- | --- | --- |
| Streaming replies, Stop, "Working for", errors and retries (0.2.184) | D7, D8; `turn/interrupt` after cancelling parked approvals; Claude `interrupt` | 1 |
| Threads, resume after restart, "could not restore" (0.2.184) | `thread/resume`, `--resume`; `ResumeOutcome` for both providers | 1 |
| Permissions: Ask first, Edit vault, Full access (0.2.184) | D2 mapping; Claude permission modes, changed live; Full access approves waiting requests | 1 |
| Approvals: commands, files, apps (elicitation), permissions; Allow once, for this chat, always (0.2.184, Sept 30) | `RequestOpened` events; one at a time in a warning banner on the composer (`ui::Banner`) with only the request's choices | 1 |
| Conversation notes, automatic, appended, revision-checked (0.2.187–0.2.188) | D5 note writer | 1 |
| Quoting never creates highlights (0.2.189) | plain citation rules in `chat_model` (golden tests) | 3 |
| Claude Code provider; model dropup (rail, search, favourites); traits; provider fixed after the first message (Oct 1) | D3; `initialize.models`, `model/list` | 2 |
| Chips: `@` notes, PDFs, books, code, terminals; ⌘L from notes, PDFs, books, code and terminals; live references (0.2.184, Oct 2, Oct 14) | D10; `capture.rs`; an `AddToChat` action in each host | 3 |
| Workspace summary per message, toggle per pane, inspection popover (0.2.184) | `<workspace_state>` built from `PaneWorkspace`, identical format (built October 28, 2026, with the toggle and a preview in the composer's settings menu; no per-message popover yet) | 3 |
| Reader tools; Tasks tools (0.2.184, Oct 3) | D4 | 3 |
| Images: paste, drop, pick; stored with the chat; lightbox (Sept 29) | `images/<thread>/`; `localImage`; base64 for Claude | 3 |
| Links: wiki links to vault files, opening beside the chat; code files at a line (Oct 1, Oct 14) | D8 links | 3 |
| Work log: file chips, diffs, changed-files card, Files button (0.2.222) | D9 lazy cards | 4 |
| "Worked for …" folds, minimap (Oct 1) | D9; the minimap is its own view over the timeline's gutter, strips painted together (built October 22) | 4 |
| Skills (`$`, `/`), slash commands, /usage, prompt history (Sept 29) | D10 | 4 |
| Context meter, /compact, divider, auto-compact setting, "Resume with less context" (Sept 29, 0.2.222) | `thread/tokenUsage/updated`, `get_context_usage`; `thread/compact/start`, `/compact`; `chatAutoCompact` | 4 |
| Queued follow-ups, Steer; queue restored to the composer (0.2.184, 0.2.222) | engine queue with a drain generation (T3) | 4 |
| Questions (AskUserQuestion, `request_user_input`) (0.2.222) | question banner on the composer: options by click or 1–9, multiple choice, typed answer in the composer, Next/Submit, dismiss (built October 22) | 4 |
| Drafts and queue survive a restart (0.2.222) | per-chat draft in `<chat store>/chat-drafts.json`, chips' records with it (built October 22), images up to 4 MB in `chat-draft-images/<chat>/` (October 28); the queue in the thread's meta | 4 |
| Chat list: docked at 760 px or wider, drawer below; pins; settle after three days; statuses; rename and delete (Sept 29) | `chat_model::lifecycle` (port of `chat-threads.ts`); `pane/chat_list.rs` (built October 22) | 5 |
| Rewind (Edit from here) and Fork from here (0.2.222) | D2, D3; the note cut | 5 |
| Notifications and the chime (0.2.222) | `chat::notify`: the hub compares each chat after a pump and posts through Organize's sink and the Notifications settings; `chatNotify` (built October 22) | 5 |
| Quote in reply; math and callouts in replies (0.2.222) | D8; Quote at a selection's end puts it in the composer as a Markdown quote (built October 22) | 5 |
| Narrow panes (under 520 px) (0.2.184) | composer settings menu, 12 px gutters | 5 |
| Vault files as wiki links; old chats converted once (Oct 1) | `file_references` port; conversion with a note backup | 5 |
| Chips on the baseline (Oct 14) | chip widget aligned to the line's baseline; the parity check measures it | 3 |
| Still open in the spec, not built (§1 per-conversation directories, §5 editable conversations and shared drafts, the context sidebar, plan mode) | not in scope; D5 keeps room for §5 | — |

## Public interfaces

These signatures are the plan's contract. Names may change, but not the shape.

```rust
// ---- chat_provider -------------------------------------------------------

pub enum ProviderId { Codex, Claude /* , Acp(AgentId) later */ }

/// Blocking calls run on a background thread; sessions push events through the sink.
pub trait ProviderDriver: Send + Sync + 'static {
    fn id(&self) -> ProviderId;
    fn probe(&self, cx: &ProbeContext) -> Result<ProviderStatus, ProviderError>; // installed, version, account
    fn models(&self, cx: &ProbeContext) -> Result<Vec<ModelOption>, ProviderError>;
    fn skills(&self, cx: &ProbeContext, cwd: &Path) -> Result<Vec<Skill>, ProviderError>;
    fn limits(&self, cx: &ProbeContext) -> Result<RateLimits, ProviderError>;
    fn start(
        &self,
        spec: SessionSpec,
        sink: EventSink,
        tools: Arc<dyn ToolHost>,
    ) -> Result<Box<dyn ProviderSession>, ProviderError>;
}

pub struct SessionSpec {
    pub cwd: PathBuf,
    pub start: SessionStart,          // New { id: Option<String> } | Resume { id, at: Option<Anchor> }
                                      // | Fork { from, at: TurnRef, new_id: Option<String> }
    pub settings: ChatSettings,       // mode, model, effort, fast, context_window, thinking
    pub instructions: Arc<str>,
    pub auto_compact: Option<u32>,
}

pub trait ProviderSession: Send {
    fn info(&self) -> &SessionInfo;   // provider_thread_id, resumed: ResumeOutcome, cli_version, capabilities
    fn send_turn(&self, input: TurnInput) -> Pending<TurnId>;
    fn steer(&self, input: TurnInput) -> Pending<bool>;
    fn interrupt(&self) -> Pending<()>;
    fn compact(&self) -> Pending<()>;
    fn respond(&self, request: RequestId, answer: RequestAnswer) -> Pending<bool>;
    fn configure(&self, change: LiveSetting) -> Pending<Applied>;   // Applied::Live | Applied::NeedsRestart
    fn revert(&self, before: TurnId) -> Option<Pending<()>>;        // None: driver rewinds by restarting
    fn shutdown(self: Box<Self>, grace: Duration);                  // stdin close, TERM, KILL (process group)
}

pub struct SessionCapabilities {
    pub live_model: bool, pub live_mode: bool, pub steer: bool, pub images: bool,
    pub rewind: RewindKind,       // Protocol (thread/revert) | ResumeAt (anchor restart) | None
    pub fork: ForkKind,           // AtTurn | AtAnchor | None
    pub compaction: CompactKind,  // Method | SlashCommand
}

/// A one-shot answer, awaitable from gpui (`cx.spawn`) or blocking in tests.
pub struct Pending<T>(futures_channel::oneshot::Receiver<Result<T, ProviderError>>);

#[derive(Clone)]
pub struct EventSink(Arc<dyn Fn(SessionEvent) + Send + Sync>); // called on the reader thread; must not block

pub struct SessionEvent { pub session: SessionKey, pub event: RuntimeEvent }

pub enum RuntimeEvent {
    TurnStarted { turn: TurnId },
    TurnCompleted { turn: TurnId, state: TurnState, error: Option<String>, anchor: Option<Anchor> },
    ItemStarted { turn: TurnId, item: RuntimeItem },
    ItemCompleted { turn: TurnId, item: RuntimeItem },
    Delta { turn: TurnId, item: ItemId, stream: DeltaStream, text: String }, // merged per (item, stream)
    RequestOpened(PendingRequest),        // approval | permissions | app | question; carries its choices
    RequestResolved { request: RequestId, decision: Decision },
    Usage(ContextUsage),                  // used, max, total
    Compaction { phase: CompactPhase, before: Option<u64>, after: Option<u64> },
    RateLimits(RateLimits),
    Notice { level: NoticeLevel, message: String, will_retry: bool },
    Exited { reason: String },
}
pub enum DeltaStream { AssistantText, ReasoningText, ReasoningSummary, CommandOutput, FilePatch }

pub trait ToolHost: Send + Sync + 'static {
    fn namespace(&self) -> &str;                            // "second_brain"
    fn specs(&self) -> Arc<[ToolSpec]>;                     // name, description, JSON input schema
    fn call(&self, cx: ToolContext, name: &str, args: serde_json::Value, reply: ToolReply);
}
pub struct ToolReply(Box<dyn FnOnce(ToolResult) + Send>);  // answered later, from any thread

// ---- chat_model ----------------------------------------------------------

pub struct ThreadRecord {                   // serde-compatible with Electron's stored ChatThread
    pub meta: ThreadMeta,                   // id, vault, title, times, settings, provider_thread_id, status,
                                            // note, usage, start, forked_from, lifecycle, links_migrated
    pub messages: Vec<Arc<ChatMessage>>,
    pub activities: Vec<Arc<ChatActivity>>,
    pub turns: Vec<ChatTurn>,
    pub unknown: serde_json::Map<String, serde_json::Value>, // kept and written back
}

pub struct ChatEngine { /* threads, pending requests, queues, sessions, clock */ }
impl ChatEngine {
    pub fn new(config: EngineConfig, clock: Box<dyn Clock>) -> Self;
    pub fn command(&mut self, command: Command) -> Outcome;
    pub fn ingest(&mut self, session: SessionKey, events: Vec<RuntimeEvent>) -> Outcome;
    pub fn completed(&mut self, effect: EffectId, result: EffectResult) -> Outcome;
    pub fn tick(&mut self) -> Outcome;                   // debounces, idle retirement, settle times
    pub fn thread(&self, id: &ThreadId) -> Option<&ThreadState>;
}
pub enum Command {
    Create { settings: ChatSettings }, Send { thread: ThreadId, client_id: ClientId, prompt: Prompt },
    Steer { .. }, Interrupt { .. }, Respond { request: RequestId, decision: Decision, answers: Option<Answers> },
    Rewind { message: MessageId }, Fork { message: MessageId }, Configure { patch: SettingsPatch },
    Compact { .. }, Rename { .. }, Organize { action: LifecycleAction }, Delete { .. }, Load { .. },
}
pub struct Outcome { pub changes: Vec<ThreadChange>, pub effects: Vec<Effect> }
pub enum Effect {
    StartSession { key: SessionKey, spec: SessionSpec }, RetireSession { key: SessionKey },
    Provider { key: SessionKey, call: ProviderCall, id: EffectId },
    Persist { thread: ThreadId, snapshot: Arc<ThreadRecord>, urgency: Urgency },
    Journal { thread: ThreadId, entries: Vec<JournalEntry> },
    WriteNote { thread: ThreadId, plan: NoteWrite }, Notify(ChatNotification), CopyImages { .. },
}
pub enum ThreadChange { Meta(ThreadId), Turn { thread: ThreadId, turn: TurnId }, Delta { thread: ThreadId, item: ItemId },
                        Requests(ThreadId), Queue(ThreadId), Removed { thread: ThreadId, from: MessageId } }

pub fn timeline_rows(thread: &ThreadState, turn: &TurnId, out: &mut Vec<Row>); // pure; one turn at a time
pub fn conversation_note(thread: &ThreadRecord, since: Option<Time>, cx: &NoteContext) -> NoteWrite;

// ---- chat_store ----------------------------------------------------------

pub struct ThreadStore { /* <support>/chats/<vault key>/ */ }
impl ThreadStore {
    pub fn open(root: &Path, vault: &str) -> io::Result<Self>;
    pub fn list(&self) -> Vec<ThreadSummary>;                                   // index.json, rebuilt if stale
    pub fn load(&self, id: &str) -> Result<ThreadRecord, StoreError>;           // snapshot + journal replay + recover
    pub fn append(&self, id: &str, entries: &[JournalEntry], sync: bool) -> io::Result<()>;
    pub fn snapshot(&self, record: &ThreadRecord) -> io::Result<()>;            // atomic; starts a new journal
    pub fn delete(&self, id: &str) -> io::Result<()>;                           // keeps the note
}
pub fn import_electron(electron_chats: &Path, store: &ThreadStore) -> io::Result<ImportReport>; // idempotent, read-only source
pub fn write_atomic(path: &Path, bytes: &[u8], expected: Option<&Revision>) -> Result<Revision, WriteError>;
```

## Status

**October 19, 2026: M0 and M1 done.** What changed from the plan while building them:
- **Crates:** three, not six (`chat_model`, `chat_store`, `chat_runtime`), as recorded above.
- **Store:** the native store of D5 with the one-time import. All 22 of Macklin's Electron chats decode and re-encode identically (read-only check: 790 messages, 1,780 activities, 251 turns, 47 context records, 11 images).
- **Message rows:** a reply is several list rows of 12 source lines rather than one row with its own line virtualization (D9). Unchanged rows then keep their paint under GPUI Fast's retained scroll layers while a reply streams and the list follows it; one row per reply repainted every visible line each frame (1.2 ms). A streaming reply is reparsed from the block *before* its last, so the last block is always spaced against its neighbour.
- **Composer:** the note editor's compact mode (D10) was enough for M1; no fallback was needed.
- **Instructions:** the app-tool paragraphs are left out until the tools exist (M3).
- **Restart check:** the hidden check restarts the chat runtime in process (the service shut down, the pane rebuilt from its layout) rather than relaunching the app.

Measured in the hidden check (development build, this Mac): open the 1,000-turn chat, 23–24 ms background load and 1.5–2.0 ms of chat work in the first frame (target ≤ 40 ms and ≤ 8 ms); scroll it, chat work p95 0.8–1.1 ms (target whole frame ≤ 4 ms); stream 200 tokens/s, chat work p95 0.72–0.81 ms (target ≤ 1.0 ms). Whole-draw times include the hidden window's drawable wait (README, Regression sweep). Details and how to run them: native/README.md, Chat applet.

**October 19, 2026: M2 (Claude Code) done.** What was built, and what changed from the plan:
- **Driver** (`chat_runtime::claude`, clean room as D3 requires): D3's launch flags plus `--allow-dangerously-skip-permissions`, so Full access can be chosen during a chat (the SDK passes the same option); stream-json with partial messages; the control protocol (`initialize` with `sdkMcpServers` and manifests, `interrupt`, `set_model`, `set_permission_mode`; `can_use_tool` as approval cards, AskUserQuestion answered through `updatedInput.answers`; `mcp_message` answered by our in-channel MCP server; `elicitation` with Codex's rules; `control_cancel_request` withdrawing a card). A turn's id is its user message's `uuid`, and each turn records its anchor. Thinking streams into a "Thinking" step as it arrives; Electron showed it only when finished.
- **App tools:** our MCP server lists no tools until M3, as Codex is offered none. `mcp_status` reports it `connected`. (October 22, 2026: the Tasks tools are served; see the entry below.)
- **Resume:** a session the CLI can't find makes it print "No conversation found with session ID: …", write an error `result` and exit 1 before it answers `initialize`. The driver then starts a fresh session and reports it (`resumed: false`), and the chat shows the "could not restore" notice. A `session_id` in the stream other than the one asked for gives the same notice.
- **Hidden flags:** a flag the CLI rejects ("error: unknown option '--x'") is dropped, and its feature degrades with a notice in the chat: approvals (`--permission-prompt-tool`), rewind (`--resume-session-at`), fork, streaming, or switching to Full access mid-chat.
- **Version:** tested with 2.1.302, then 2.1.318 (November 4, 2026). An older version, or another minor or major version, shows a quiet notice above the composer of Claude chats.
- **Prestart:** `Command::Prestart`. It runs when the composer gains focus, when a Claude model is chosen, and on New chat. An inactive window gets no focus events, so a composer drawn focused also prestarts, once per chat. A chat still loading never prestarts. A session that never ran a turn is not resumed, and losing it is not reported.
- **Settings:** effort, fast mode and thinking restart an idle session at once with `--resume`, so the next Send doesn't wait. Model, context window (`[1m]`) and permissions switch live.
- **Model dropup** (`app/src/chat/model_picker.rs`): the provider rail, search across providers, favourites, the provider's mark in the composer, and (November 5, 2026, after T3 Code `67eebaca2`'s `ComposerModelEffort`) one trigger for the model and its effort with the effort column and a Speed/Permissions footer docked in the same popup, which replaced the separate traits menu (`chat_model::models`, a port of `electron/claude/models.ts` with its catalog rules as tests). Favourites are kept in `<chat store>/chat-favorite-models.json`; Electron kept them in localStorage. A new chat starts on Settings → Chat → Model for new chats (T3 Code's New threads → Model, `defaultModelSelection`), kept app-wide in `<chat store>/chat-new-chat-model.json`; its Automatic choice (the default) is the model last chosen in the dropup or sent with (`chat-last-model.json`), and Claude's default before any (October 20, 2026; new chats had started on Codex). A new chat's permissions are Settings → Chat → Permissions for new chats (Ask first, Edit vault or Full access; Ask first unless set), kept app-wide in `<chat store>/chat-new-chat-mode.json`; New chat starts from it again whatever the last draft had (October 21, 2026; Macklin: "i should be able to set the default permission level, i.e., to full access, in settings then new chats will always use it"; until then a new chat kept the draft's permissions, so Ask first in a new pane).
- **Status:** both providers are probed when Chat opens, each with a short-lived process that only initializes. Claude's probe also passes `--no-session-persistence --strict-mcp-config` and turns hooks off.
- **Engine:** timestamps now strictly increase, so a thought ingested in the same millisecond as its reply sorts before it.

Observed with Claude Code 2.1.302, a temporary `CLAUDE_CONFIG_DIR` and no prompt:
- `initialize` answers in about 250 ms with `commands` (48), `models`, `account`, `claude_code_version`, `current_permission_mode`, `capabilities` and `sdk_mcp_manifests_parked`.
- With a manifest the CLI still sends `initialize`, `notifications/initialized` and `tools/list` over `mcp_message` (229, 245 and 246 ms after spawn). Answered at once, the server is connected within about 20 ms.
- `--help` lists the permission modes `acceptEdits`, `auto`, `bypassPermissions`, `manual`, `dontAsk` and `plan`. `default` is still accepted at launch and by `set_permission_mode`.
- `get_context_usage {detail: "summary"}` answers locally: 19,249 of 1,000,000 tokens before any message.
- The models are Opus 5.5 (the default), Fable 5.1, Sonnet 5.5 and Haiku 5.5, all with efforts low to max.
- The live smoke test took 768 ms to initialize, including the relaunch after the missing session. `mcp_status` read `connected` at 822 ms, and the CLI exited 364 ms after its input closed.

Checks: `cargo test --workspace` 1,264 pass. `NOTOLIBRA_CHAT_TEST=claude` 17 pass, `=1` 19 and `=all` 37. The live smoke test passes against 2.1.302 (native/README.md, Chat applet).

**October 19, 2026 (branch `chat-ui`): replies, the work log and M3's core.**
- **Replies** draw tables, callouts and math with the editor's block widgets and math layout (`chat/markdown_blocks.rs`), as D8 planned; tables in replies are read-only (no tools). Selection and copy within a message as Markdown source ranges, ⌘C and a per-message copy button (D8). The streaming budget holds: chat work p95 0.77–0.93 ms at 200 tokens/s, with the per-frame work summed over the run unchanged.
- **Work log folds** come from `chat_model::timeline`, a port of `timeline-rows.ts` (the D9 row derivation, minus the per-turn incremental recompute: rows are derived for the whole chat on a structural change, 4.5–5.3 ms for the 1,000-turn chat in a development build; `chat_model` now builds at opt-level 3 in development). File chips, step details, "N earlier steps", compaction dividers and the changed-files card (without its diff toggle) are drawn.
- **Context (M3 core):** chips (a `Widget::Chip` atomic replacement, drawn on the baseline in the composer through `NoteEditor::set_chips` and in sent messages), the `@` menu, live references captured at send, ⌘L (`AddToChat`) from notes, PDFs, books, code and terminals, and images (paste, drop, pick; `Command::SendImages`; stored under `images/<thread>/`; `TurnInput.images` are files the service resolves to paths, sent as `localImage`, readable by a Claude driver for base64). Links in messages open (October 20, 2026): a click on a rendered link, inline or in a table or callout, emits `ChatEvent::OpenLink`; web addresses open in a new tab beside the page last viewed (behind it with ⌘; a page beside the chat when none is open; Macklin: "clicking should open in a new tab, not override the existing web tab"), anything else through `PaneWorkspace::open_link` from the vault's root, kept, with the note's modifiers (⌘ in the background, ⇧ beside); ⌥-click selects instead. Links show the pointing hand (each painted link gets a hitbox in `MarkdownElement::paint`). A click on a link in a message holding a selection aborted the app until the same day (the message stayed borrowed while the selection cleared); the chat check now covers it. Not yet in M3: the workspace summary, reader and Tasks tools, `brain-*:` and code-file `:line` link targets, explorer drag, the image lightbox. ⌘L from PDFs and books is implemented but not yet exercised by the hidden check (no fixtures in its vault).

**October 19, 2026: M4's agent controls, and M5's rewind and fork, for both providers.** What was built, and what changed from the plan:
- **Context meter:** Claude's count comes from `get_context_usage {detail: "summary"}` after each turn, which is answered locally. Its `rawMaxTokens` is the window; `maxTokens` is the auto-compact size when one is set (found in the live test). Codex's comes from `thread/tokenUsage/updated`. The meter is a ring beside Send; its popover shows the numbers, when the agent compacts by itself, and Compact context ("Compact after this reply" while one runs).
- **/compact:** Codex uses `thread/compact/start`, Claude `/compact`. It runs as a turn of its own, drawn with the work log's divider and its counts. Asked while a reply runs, it waits in the queue.
- **Auto-compact:** Settings → Chat → "Claude compacts at" (`chatAutoCompact`, Electron's choices) is read when a Claude session starts. It is passed as `--settings {"autoCompactWindow": n}` and is part of the session key, so a change restarts the session.
- **Resume with less context:** a Claude chat over 100k tokens and idle for 70 minutes offers Compact, Keep full history, or Don't ask again. The choices are kept in `<chat store>/chat-resume.json`; Electron kept them in localStorage. Replaced October 28, 2026 by idle compaction (below).
- **Skills and commands** (`chat_model::skills`, a port of `chat-skills.ts` and `dispatchSkill`):
  - Codex's skills come from `skills/list`. Claude's are read from disk as T3 Code's `discoverClaudeSkills` reads them (`chat_runtime::claude_skills`, upstream 5cc99e1): `SKILL.md` folders in `CLAUDE_CONFIG_DIR` (or `~/.claude`) `/skills`, then the vault's `.claude/skills`, named by folder, without `user-invocable: false` skills or those `skillOverrides` switches `off`. `reload_skills` was the source until Macklin's `html-explainer` was missing from `$`: it leaves out skills marked `disable-model-invocation`, the ones only the user can start. The `initialize` command names are used for dispatch.
  - `/` at a line's start lists /model, /new, /compact and /usage, then skills; `$` lists skills. They share the `@` menu's popup and keys.
  - Codex gets `$name` as written. Claude gets the last one as `/name …`, starting the last text block.
  - Skills are read again when the menu opens, at most every 30 s.
  - The note editor's own `/` menu and its math aids are off in the composer's compact mode, since `$` names a skill there.
- **/usage:** Codex uses `account/rateLimits/read`, Claude `get_usage`; each runs in a short-lived process that only initializes and sends no message. The windows show in a banner above the composer.
- **Prompt history:** ↑ in an empty composer walks back through the chat's prompts; ↓ walks forward, then restores the draft.
- **Queue and Steer:**
  - The queue lives in the engine, kept in the thread's meta (`queued`), with each follow-up's chips and images. Enter while a reply runs queues the message.
  - The queue drains when a reply completes. After Stop, a failed reply or a restart it is held, and the pane puts it back in the composer.
  - Steer uses Codex's `turn/steer`, or a Claude message with `priority: "next"`. A Claude steer the reply ended before taking starts a turn of its own, given an id as it starts. A steer that missed its turn goes out as the next message.
  - Steering is refused while a compaction runs (until October 28, 2026: it now stops the compaction and sends). A steered message shows inside the reply, with its images.
- **Rewind ("Edit from here") and fork ("Fork from here")** come from the message's meta row, after a confirmation card for rewinds; they follow Electron's rules:
  - **Codex rewind:** `thread/revert` runs before the chat is cut.
  - **Claude rewind:** the chat restarts with `--resume <id> --resume-session-at <anchor of the turn before>`. A rewind to the first message starts fresh.
  - **The note:** the conversation note is cut at that message's heading (`note_before`) with a revision check.
  - **Fork:** it makes a new chat through a message's turn. Codex then uses `thread/fork {lastTurnId}`; Claude uses `--fork-session --session-id <new> --resume-session-at <anchor>`. The new chat's note is written at once.
  - **No anchor:** a Claude reply from before anchors were kept can't be rewound or forked, and the notice line says so.
- **Images to Claude:** the files in `TurnInput.images` go as base64 image blocks, now for steers too. The fake's log checks their type and size.
- **Tests:**
  - Every `chat_runtime` test binary now sets the fakes plus a temporary `CLAUDE_CONFIG_DIR` and `CODEX_HOME` (`tests/common`). A probe can no longer reach the installed CLIs or the user's config.
  - `fake-codex` keeps thread histories in `FAKE_CODEX_HOME` and gives turns unique ids. `fake-claude` handles steer, `get_usage`, `reload_skills`, skills run as slash commands, and a context count that grows.

Checks: `cargo test --workspace` 1,291 pass. `NOTOLIBRA_CHAT_TEST=controls` 20 pass and `=all` 80. The engine scenarios cover the queue, steer, rewind for both providers and fork. `tests/claude_features.rs` and `tests/codex_features.rs` run every feature end to end against the fakes. The live smoke test passes against Claude Code 2.1.302 and now includes `reload_skills` (13 skills) and `get_usage`.

**October 22, 2026: the composer and timeline after T3 Code `3b95e78`.** Macklin's list of gaps, built against T3's latest look and behaviour:
- **Banners** (`ui::Banner`, new): approvals, questions, the queue, usage limits, resume with less context, the rewind confirmation and errors are strips attached to the composer's top edge, tucked under it, stacking top down (T3's `ComposerBanner`). Rows inside one use `banner_row`, `banner_icon`, `banner_content` and `banner_actions`.
- **Approvals:** one at a time, the first of several with "1/N", in a warning banner: what it is, the command or access in monospace, the reason, and the request's choices as small buttons.
- **Questions** (`pane/questions.rs`): the options show (they didn't, so Allow answered nothing). One question at a time with "i/N"; options are `ui::ChoiceRow`s with a description, chosen by click or 1–9 while the composer doesn't have the keys; a single choice moves on after 200 ms and the last submits; a multiple choice toggles. The composer holds a typed answer instead ("Type your own answer, or leave this blank to use the selected option"), its draft put aside until the questions are answered; choosing an option gives typed words back to the draft. Send becomes Next question / Submit answer, with Previous. × dismisses: Claude is told the question was dismissed, Codex gets no answers. Answers go by question id (`Command::Respond { answers }`).
- **Queue** (at the timeline's end since October 28, 2026, below): one "Queued N" banner that folds; each message with a drag handle (reordered with `Command::Requeue`), its images, its first line, Edit, Steer and ×. ⇧⌘↩ in the composer steers with the first (T3's key; it stays Keep open elsewhere and with nothing queued); ⌥↑ at the composer's start takes the last back to edit.
- **Steers** keep their place: a finished turn's work before the first steer folds behind "Worked for" (the whole turn's time), and the work after each steer behind its own "Continued for", below it (`chat_model::timeline`). A steered message is marked "↷ Steer".
- **Context meter:** a muted 20 px ring with square ends, red past 90%, no arc under 1% (a short round-capped arc read as a spinner); its popover opens on hover after 150 ms, as T3's, or on click.
- **Scroll to end:** a pill over the timeline's foot while the last row is out of view; it follows the newest again.
- **Drafts** (`pane/drafts.rs`): each chat's unsent draft, and a new chat's, kept beside the chats with its chips' records and written 400 ms after typing stops (and when the pane closes). A Claude chat made at focus (prestart) takes the draft with it. Images stayed in memory until October 28, 2026 (below).
- **Image lightbox** (`ui::open_lightbox`, new): a click on a sent or waiting image shows it on the dark media stage at its own size up to 92% of the window, the name and place below; ←/→ step, Escape, × or a press on the stage close.
- **Quote:** a selection in a reply offers Quote at its end (T3's Cite); the passage goes to the composer as a Markdown quote. Up to 4,000 characters.
- **Links** in replies already opened (October 20), bare web addresses included; nothing to change.
- **Note header:** the path between Back/Forward and the actions now truncates at its end; centred and cut at both ends in a narrow pane it showed only its middle ("om" for Welcome.md).
- **Chat list** (`pane/chat_list.rs`; T3's sidebar rows): docked on the left of a pane 760 px or wider, hidden or shown with the header's panel button and remembered per pane (`chatListOpen`), a drawer over a dimmed chat in narrower ones (Escape or the backdrop closes it). Search, New chat; Pinned, then the other chats, then the Settled shelf; cards with the title, a pin, the time or a status badge (Approval, Working with its time, Failed, Done) and the latest message; Settle on hover, Un-settle on a settled row; a right click for Pin, Settle, Rename… and Delete chat (asked first; the note stays); a double click renames in place. Done needs a visit recorded on this device (`<chat store>/chat-visited.json`), so imported and never-opened chats aren't marked. Commands on a chat not in memory load it first. It replaces the header's recent-chats menu.
- **Notifications** (`chat::notify`): after each pump the hub compares every changed chat with how it was; "Approval needed", "Input needed", "Reply finished" (not after Stop) and "Reply failed" go to Organize's notification sink, with the chime, unless that chat shows in a visible pane of the active window. They follow Settings → Notifications (system notifications, sound, volume) and Settings → Chat → "Tell me when a chat needs me" (`chatNotify`, on by default). Clicking one brings the chat up: the pane showing it, else the chat pane used last, else a new one (`OrganizeEvent::OpenChat`). Verification runs record them and post nothing.
- **Minimap** (`pane/minimap.rs`): a strip per message you sent in the timeline's left gutter, those on screen bright; hovering widens the nearest strips and previews the turn; a click goes to it; chevrons step between turns. Always shown when the gutter is 48 px or wider, else on hover. Its own view, so scrolling redraws only it; scrolling the 1,000-turn chat stayed at chat work p95 0.43 ms.
- **Header:** `ui::Button`s with tooltips, the title in the body's strong style.
- **Chat list, rebuilt to T3's sidebar (same day; Macklin: "work on the spacing/styling of the chat thread sidebar, clicking+holding to drag and reposition threads, etc -> better UX like t3code", then, of the first attempt: text overlapped on hover, the drag had "no animation or anything, no slot", and the spacing hadn't visibly changed).** Taken from T3's source (`Sidebar.tsx`, `SidebarThreadRow.tsx`, `SidebarListMarkers.tsx`, `SidebarThreadHeader.tsx`, `collapsible-section-header.tsx`, `ui/sidebar.tsx`, `index.css`), not approximated:
  - **Layout:** 256 px wide on the card surface; 8 px group insets; a borderless 32 px search row and a 28 px New chat button.
  - **Cards:** 78 px, each in a 2 px band, 1 px apart, 8 px corners, 10 × 8 px insets. A meta line (the agent's mark and name, a pin, then the status or time), the title at 14 px medium, and the latest message at 12 px.
  - **Colours:** hover is the foreground at 8%, the chat shown at 11%.
  - **Statuses:** an icon and a label (Working in the info colour, Approval, Failed, Done).
  - **Section labels:** none at rest. Settled rows are 36 px. The shelf header ("Settled (21)", a rule, a chevron) sits at the foot of the list.
  - **Hover:** Settle takes the status's place in the meta line's flow; the first attempt laid it over the title.
  - **Dragging** works as T3's dnd-kit list does:
    - Lift: after 6 px the row follows the pointer, and the Pinned and Chats labels with their rules open between the sections.
    - Slot: the other rows slide (250 ms) to open a slot where the chat would land, chosen by where its middle is.
    - Badge and drop zones: the lifted card wears what the drop does. Empty sections show dashed drop zones, the shelf header lights up as a target, and the list scrolls near its edges.
    - Release: the card glides into the slot, then the change applies. A press released before 6 px is a click.
  - **Motion:** the list is laid out by hand with absolute rows, so every row slides from where it was drawn to where it belongs, for drags, pins, settling and new chats alike.
  - **Checks:** the chat check drags with real mouse events (lift, wait for the slide, aim at the rows' new places) and takes screenshots docked, hovered and mid-drag.

Checks: `cargo test` for the app, `chat_model`, `ui` and `note_model` 403 pass (new: reordering the queue; a steer's segments; what a notification tells); `chat_runtime` 17. `NOTOLIBRA_CHAT_TEST=all` 115 pass (with the list's drags), `NOTOLIBRA_PANES_TEST` 189, `NOTOLIBRA_DESIGN_TEST` 20 (with the Banner and Choice row gallery pages).

**October 22, 2026: replies stream a block at a time, after T3 Code `1c8e79e`.** Macklin: "check how we stream in chat, do we do it by block/section like t3code does by default, if not match t3code in this regard". We drew every token as it arrived. T3's server holds an assistant message's (and reasoning's) streaming text back to its finished blocks (`apps/server/src/orchestration-v2/assistantStreaming.ts`: `splitBufferedAssistantText`, `makeAssistantStreamingFilter`, at most one release per 400 ms), by default (`responseStreamingMode`, `packages/contracts/src/settings.ts`: `"paragraph"`, or `"turn"` to wait for the whole reply; Settings → "Show finished paragraphs" / "Wait for the full response"). Ported as `chat_model::streaming` (MIT, in THIRD_PARTY_NOTICES) and applied where the pane reads a streaming reply (`ChatPane::shown`), with the same two choices in Settings → Chat; the record and the journal still take every token. Reasoning steps show their text only when opened, so they aren't held back. Details: native/README.md, Chat.

**October 22, 2026: browser tools after T3's preview browser.** Requested by Macklin after comparing with T3 Code's preview browser at `e54e71d` (`apps/server/src/mcp/toolkits/preview/tools.ts` and `handlers.ts`, `ServerBrowserPage.ts`, `ServerBrowser.ts`, `packages/shared/src/t3McpToolPresentation.ts`, `packages/contracts/src/previewAutomation.ts`); behaviour only, reimplemented, nothing copied. Built in `app_tools/browser/` (details: native/README.md, App tools):
- **`wait_for_page`** (T3's `preview_wait_for`): text (ignoring case here; T3's is case-sensitive), an element by query, an address, or the load; all given must hold; 10 s default, 60 s cap; on timeout, what the page showed. It polls: the engine's isolated-world eval returns a promise's value without awaiting it. `wait_for` on `browse`, `navigate_tab`, `click_on_page`, `type_on_page` and `press_key` chains a wait for text.
- **`press_key`** (T3's `preview_press`): a key and modifiers as the engine's own key events, so pages see trusted events; optionally on a ref, focused first. `type_on_page`'s Enter is real when the tab is on screen, and `real_keys` types characters for rich and canvas editors.
- **Dialogs** (T3's dialog in `preview_status` and `preview_dialog`): every web tool's answer names a waiting dialog, scripts fail at once rather than stalling, acting tools refuse, and `answer_dialog` accepts or dismisses (a prompt's text too); the dialog the user sees closes. `beforeunload` is answered by the engine (leave), not asked.
- **Frames:** the engine's per-frame eval (`ne_tab_eval_in_frame` already took a frame id) is now `Page::evaluate_in_frame`; reading tools cover child frames, same-origin and cross-origin, and refs name their frame.
- **Pictures in replies:** `view_web_page`/`view_pdf_page` with `save` keep the PNG in the chat's image folder and give the Markdown; a reply's image line draws the picture when the file is the chat's or the vault's.
- **Work log:** a web tool's row shows the site's favicon (`ChatActivity::site`, set through `chat_runtime::tools::set_sites`).
- **Not adopted:** T3's `preview_evaluate` (arbitrary JS in the page's world), recordings, uploads, drag, hover, select and viewport resizing; Playwright-style locators (refs from `page_elements` stay the way to name elements).
- **Checks:** `NOTOLIBRA_AGENT_TOOLS_TEST=1` 75 pass (17 new); `NOTOLIBRA_CHAT_TEST=1` 55 pass (the reply picture); `NOTOLIBRA_BROWSING_TEST=1` 55 pass; `cargo test -p notolibra-native --bin notolibra-native app_tools` 22, `named_icons_exist`; `cargo test -p chat_model -p chat_runtime` pass.

**October 22, 2026: browser tools after human-browser.** Requested by Macklin after comparing the agents' browser with his `human-browser` skill (`~/.claude/skills/human-browser/bin/browse.ts`, the reference: `download`, `fetchInPage`, `fetchWithSession`, the `human()` pauses, `page.realClick`'s cursor travel, 40–100 ms keys, "pace like a person", one command at a time). Built in `app_tools/browser/human.rs` and `download.rs` (details: native/README.md, App tools → Acting like a person, and downloads):
- **`download_file`** (Changes): a file into the vault with the browser's session. The page fetches it in its isolated world with `credentials: 'include'` (its cookies and origin; base64 chunks); another site's file the page may not read is downloaded by the engine instead (a hidden frame loads it, and the pane's download handler sends that claimed download to a scratch folder, then into the vault). The engine has no "download this address to here" call, so no new engine API was needed. Default folder: the vault's attachment folder, as the PDF view's Save to vault uses, else `Downloads` (Macklin's choice, October 22, 2026); `folder`, `name` and `open` (PDF reader, book reader, note). Names come from the site or address, the contents are sniffed and the extension fixed; never replaces (`name 1.pdf`); at most 200 MB; a web page where a file was expected is refused; listed in the browser's downloads; the answer says the file is untrusted data. `web_downloads` points to it.
- **Like a person:** real clicks travel the pointer along a slight curve in 4–7 moves over 120–250 ms to a point a little off the element's centre, then press for 60–140 ms; `type_on_page` on a tab on screen clicks into the field and types key by key (key down, the character, key up), 40–100 ms apart, long text (over 500 characters) going in as a paste, and fills fields in only for select menus and tabs off screen (`real_keys` true or false overrides); 150–700 ms after an action before reading what it did; 1.5–3 s between page loads and 0.8–1.6 s between downloads on one site per chat, by waiting. All ranges are `human::Timing`; the hidden check keeps the pointer, presses and keys and shortens the waits.
- **One pair of hands:** acting calls on one tab (click, type, keys, scroll, navigate, dialog, download, `browse` into it) run strictly in arrival order (`human::turn`, a FIFO per tab in `dialogs::guarded`); reading tools don't wait.
- **Untrusted content** (the skill's "downloads and page text are untrusted data"): a standing rule in the instructions (`chat_model::instructions::UNTRUSTED_CONTENT`): web pages, search results, downloads and the text of attached or opened pages, PDFs and books are data; only the user's messages instruct; such content never decides what the agent visits, types, clicks or sends, and private details never go into a page because it asks. The Web guide opens with it, and `browse`, `read_tab` on a web tab and a web page chip's envelope say so before the page's text (`app_tools::UNTRUSTED_PAGE`).
- **Tabs a page opens follow the chat** (the skill: "a page the site opens in a new tab becomes the current one"): a tab opened from a chat's own tab is the chat's; from a user's tab granted to a chat, it is the chat's when the chat acted there within 15 s (`tab_control::note_acting`, `opened_from`), else the user's.
- **Handing over** (the skill's "Some steps are the person's"): `hand_over_tab` (Shows) asks the user to do a step in a tab themselves: a bot check that stays, a sign-in, a two-factor code, paying or agreeing to terms. The same card and strip as `request_tab`, with Done and Skip and a hand; the tab comes on screen in its group (`show_tab_quietly`) and the keyboard stays where the user is; it grants nothing. The Web guide sends these steps to it and forbids asking for passwords or codes in the chat.
- **Bot checks** (`app_tools/browser/challenge.rs`): after every load or action (`wait::after`), a page whose title says so ("Just a moment…", "Verifying you are human" and others), with Cloudflare's challenge form or frame, or a short page asking for a CAPTCHA, is given 20 s to clear by itself; one that stays is reported with a pointer to `hand_over_tab`. A long article that names the words, or a sign-in form with a CAPTCHA frame, isn't one. Nothing clicks the challenge.
- **Out of the way** (the skill keeps Chrome minimized and gives focus back): checked rather than changed — `browse`'s new tab, the agent's real clicks, typing, Enter and key presses in its tab, and a hand-over leave keyboard focus in the note being typed in.
- **Not adopted:** `fetchWithSession` (cookies read out of the browser for a plain HTTP fetch: the engine has no cookie read API, and the engine's own download covers other sites' attachments); a Cloudflare checkbox clicker.
- **Checks:** `NOTOLIBRA_AGENT_TOOLS_TEST=1` 91 pass (10 new, `app_tools/check/human.rs`: pointer moves before a press, key gaps, two parallel calls in order, pacing, a cookie-gated PDF refused then saved and opened, numbering, a ref, the engine path, the downloads list); `cargo test -p notolibra-native --bin notolibra-native` pass; `NOTOLIBRA_CHAT_TEST=1` pass.

## Milestones

Each milestone is usable and verifiable on its own. Macklin can chat from M1.

| M | Delivers | Verified by |
| --- | --- | --- |
| **0. Foundations** | `chat_model` types, pure rules and the engine with golden tests; `chat_store` (snapshots, journal, index, `write_atomic`, notes) and the Electron import; `chat_runtime` transport, process handling, the Codex driver and `fake-codex` | `cargo test -p chat_model -p chat_store -p chat_runtime`; every real Electron chat decoded read-only (counts only) |
| **1. Codex chat, daily-usable** | Chat pane in the workspace (ribbon, launcher, `chat_host`); Codex driver; engine; markdown_view element with tail streaming; the list with follow-tail; composer compact mode (text only, Enter, Stop); approvals; permissions, model and effort; simple chat switcher; native store plus conversation notes; the Electron import on first open | `fake-codex` scenarios; `NOTOLIBRA_CHAT_TEST=basic`; parity pictures (empty, streaming, approval); conformance smoke test against codex 0.163 |
| **2. Claude Code** | Claude driver (stream-json, control, in-channel MCP); `fake-claude`; prestart on focus; model dropup (rail, search, favourites) and traits; live model and mode switch, restart for launch flags; provider notices | `fake-claude` scenarios; live handshake smoke test against claude 2.1.302; `NOTOLIBRA_CHAT_TEST=claude` |
| **3. Context** | Chips and `@` menu; ⌘L from notes, PDFs, books, code and terminals; live references; workspace summary and inspection; reader and Tasks tools (new reader accessors); images; explorer drag; links beside the chat | ported `test-chat` steps (context sent, tools with closed and open documents); chip-baseline check |
| **4. Work log and agent controls** | Tool cards, file chips, lazy diffs, changed files, Files button; folds and minimap; Scroll to end; context meter, /compact, divider, auto-compact, resume banner; /usage; skills; slash commands; prompt history; queue and Steer; questions; drafts and queue persistence | `test-chat-stretch` steps; engine scenario tests; parity pictures (folded turn, work log, meter) |
| **5. Lifecycle** | Full chat list (docked or drawer, pins, settle, search, statuses, rename, delete); rewind and fork for both providers; notifications; quote in reply; narrow panes; old-chat link conversion; background runtime caps; Settings → Chat | `test-chat-claude`/`-sessions`/`-stretch` equivalents; parity pictures (list docked, drawer, narrow) |
| **6. Performance and sign-off** | The performance targets on the 1,000-turn chat and 200 tokens/s; protocol conformance in the weekly run; version gates; README section and regression sweep entry | `NOTOLIBRA_CHAT_PERF`; all chat checks hidden; `screen: FAIL` never appears |

## Risks

| Risk | Likelihood / impact | Mitigation |
| --- | --- | --- |
| Claude's hidden flags or control subtypes change (`--resume-session-at`, `sdkMcpServers`, `get_usage`) | medium / high for rewind, fork and tools | Version range check; weekly conformance; per-feature degradation with a notice; a Node fallback driver (option D) stays possible behind the same trait |
| Codex `dynamicTools` (experimental) changes or goes | low–medium / high for reader tools | Conformance against the schema; the `notolibra-mcp` stdio relay fallback (D4) |
| An Electron chat changes after the import | low (Electron is being retired) / that change stays in Electron | The import is re-runnable: new chats come across; a chat already imported is never overwritten |
| Codex installed through npm needs Node via the launcher | certain on this Mac / startup fails without Node | Resolve the platform binary directly (D2) |
| Shaping long paragraphs while streaming (0.7 ms for 474 words, cold) | medium / frame budget | Reshape only the changed tail line run; split paragraphs over about 2,000 characters into layout segments; measure in M1 |
| `NoteEditor` compact mode touches hot editor code | medium / regressions in notes | Compact mode is configuration plus one widget kind; the editor latency and parity checks run in M1; option (b) is the escape hatch |
| claude.ai login terms for distribution | certain before shipping / legal | Settled for now: local logins only (October 19) |
| Leaked child processes (MCP servers the CLIs start) | low / resources | Process groups, killed as a group; Zed hit this (#45902) |

## Open questions for Macklin

All three were settled on October 19 (top of this file): Rust only, local logins only, and a one-time import.

Engineering defaults Macklin may want to review, though they are not blocking:
- drafts and queues per chat rather than per pane;
- smooth reveal of streamed text on;
- selection within one message only;
- at most three idle sessions kept;
- chats left in memory 5 minutes after their last view closes.

## Provenance

- **Ideas, no code:**
  - Zed `042e0406d33cfb312ea7e5796870671e0afa7383` (GPL/AGPL): the thread-model and view split, follow-tail rules, smooth reveal, lazy cards, and the save-coalescing and image-release lessons.
  - The Claude Agent SDK 0.3.286 (proprietary): wire shapes from observed traffic and `sdk.d.ts`.
- **MIT behaviour references, reimplemented** (nothing is copied into Rust): T3 Code `371b52d9dad76876f84609a4cd0f80eaa757b69c`, through the Electron port, which also used `ff1db03`, `5cc99e1` and `cfa4f76`; and `3b95e7831b11b17627dff16843bc087bfca397ec` (October 22, 2026) for the composer banners, questions panel, queue, context meter, steer segments, Scroll to end, image dialog and Cite, read from `apps/web/src/components/chat` (`ComposerBanner`, `ComposerPendingUserInputPanel`, `ComposerPendingApprovalPanel`/`Actions`, `QueuedRunsControl`, `ContextWindowMeter`, `MessagesTimeline.logic`, `TimelineOverlays`, `ExpandedImageDialog`, `AssistantSelectionToolbar`) and `packages/shared/src/keybindings.ts`.
- **Protocols:**
  - Codex CLI 0.163.0, from `codex app-server generate-json-schema [--experimental]`. Stable: 105 client requests, 10 server requests, 85 notifications. Experimental: 172 client requests and 11 server requests.
  - Claude Code 2.1.302, observed with temporary config folders and no prompts.
- **Measurement code** lived in `/tmp` and was deleted or left outside the repository. Nothing in `native/` was changed.

**October 22, 2026: the Tasks tools, Ask chat and the note's Add to chat.** Requested by Macklin: "when i right click some text in the editor, i want to be able to add to chat -> opens as linked mention in chat window -- also for schedule, i want the same kind of support the original electron app has for changing schedules (the tools), and button to ask in chat from the schedule applet".
- **D4's `ToolHost`** (`chat_runtime::tools`): both drivers are transports. Codex gets `dynamicTools` (one `second_brain` namespace) on `thread/start` and answers `item/tool/call`; a resumed or forked thread keeps its own, as in Electron. Claude's in-channel MCP server lists the specs (also in `sdkMcpServerManifests`) and answers `tools/call` later over `mcp_message`. The host answers through a `ToolReply` from any thread, so the reader never waits. Calls of our own tools are allowed without a card in Claude chats, as Codex's dynamic tools never ask (Electron asked in Claude's Ask first); Tasks' undo covers them.
- **The app's host** (`app/src/chat/tools.rs`) runs each call on the UI thread and answers at once. It serves the ten Tasks tools from `app/src/organize/agent.rs`, a port of `src/tasks/agent.ts` over the Organize applet's actions (notes, ledger, undo history and sync). `task_add` writes the new task's 🆔 at once, so the agent's next call can name it (Electron's waited for `useTaskIds`). The reader tools are still to come; the instructions now name the Tasks tools only when they are offered (`EngineConfig::task_tools`).
- **Work log:** both providers title the calls with `chat_model::tools::tool_title` (`chatToolTitle`).
- **Ask chat:** Schedule's header and the Tasks list header put a Tasks chip (`tasksMention`) for the days on screen in a chat (see Which chat gets the chips); at send it captures the schedule with ids, the open tasks of a project view, overdue to-dos, the guide and the Planning rules note.
- **Which chat gets the chips** (Macklin, November 1, 2026, after Learn's Add to Tutor: "you should also make add to chat buttons in the rest of the app work similarly"): ⌘L, every Add to chat button and menu item, a marked area and Ask chat go to the chat a chat pane on screen shows (the chat used last, if its pane is on screen, else the visible chat pane viewed last). With no chat pane on screen, the chat pane is brought up (or opened beside the documents) on a new chat holding them. Until then they always went to the chat used last. `PaneWorkspace::add_to_chat` (`workspace/chat_context.rs`); `NOTOLIBRA_CHAT_TEST=web` checks both cases.
- **Add to chat in the note's menu:** "Add selection to chat" (or "Add note to chat" with no selection), ⌘L shown beside it, dispatches `AddToChat` from the editor.
- **Add to chat in the terminal's menu** (Macklin, later the same day: "in the terminal right clicking with selection should also have add to chat button"): the terminal's right-click menu starts with "Add selection to chat" ("Add terminal to chat" with no selection), ⌘L beside it, dispatching `AddToChat` from the terminal: the selection with its lines, else the terminal's recent output. Checked by the chat check's "the terminal's menu adds its selection" step (a drag over the echoed marker, a right-click, the first row; 56 pass with `=1`).
- **Validation:** `cargo test -p chat_runtime --test tools` (both fakes now take `TOOL name {json}`); the hidden `NOTOLIBRA_CHAT_TEST=1` run's "the note's menu adds the selection" step (54 pass); and the hidden `NOTOLIBRA_ORGANIZE_TEST=1` run's Ask chat and tools steps on its scratch vault (run with `NOTOLIBRA_CODEX_PATH`/`NOTOLIBRA_CLAUDE_PATH` at the fakes): 72 pass. The one failure there, the floating widget's drag frame (p95 9.6 ms), is outside this change and ran while other agents were building.

**October 22, 2026: web pages as chips.** Requested by Macklin: "in the chat app, i want to be able to do an @ mention to the current browser page/tab i have open".

- **`@`** lists the web pages open in browser tabs first (those on screen before the rest; `workspace::chat_mention_sources`, `WebPageSource`), then terminals and files; typing narrows by title and address. **⌘L** in a browser tab adds its page as well.
- **The menu sits on the composer** (November 2, 2026; Macklin: "the suggestion box bottom is clipping into the chat box"): its open bottom ends at the composer's top edge. It had reached 12 px into the composer, and since it is drawn after the composer's border it covered it.
- **The tab the user is on goes first** (October 22, 2026; Macklin: "when doing the @ mention the current tab i have open/focused should go to top (in this case ebook)"): of the tabs `@` lists, the one on screen and viewed last (`MentionSources::current`), whatever it shows; the rest keep their order, open files most recently viewed first. A marked area or web page chip's projection names its tab (`tab: [id]`, as list_tabs shows it).
- **A book is mentioned at the reader's place** (same day: "i should be able to mention the exact location/chapter i am on and overall reading progress"): a book open in a reader shows its chapter, page in the chapter and progress on its `@` row; chosen (or added with ⌘L, no selection), its chip takes the book's title and that place (`position`: CFI, chapter, page of pages, fraction) and shows "p. 6/7 · 42%"; the chapter's number in document_outline, the offset read_book takes and the text on screen are read from the book off the UI thread (`readers::book_place`). The agent gets where the user was reading, a cite link, "read_book with this path, chapter N and offset O", the text on screen, and the reading location at send if they read on.
- **A new record kind, `web-page`** (`chat_model::context`, not in Electron): `url`, `title` and the browser pane's id. The chip reads "web", the title and the site.
- **Captured when attached, not at send:** reading a page runs Defuddle in it (`save_page::read_page`), which is asynchronous, while send captures synchronously. The chip starts the read as soon as it is attached (`ChatPane::capture_web_pages`, after the workspace's update, since ⌘L arrives during one) and holds the page's readable Markdown (up to 40,000 bytes) and its selection. The envelope tells the agent the address, that the text is from when it was attached, and to use `read_tab` with the address for the rest, or when the read hadn't finished or the tab was closed.
- **Mark an area** (adopted from T3 Code's preview annotations, upstream `e54e71d`; Macklin chose it from the comparison the same day, then: "this shouldn't just be a chat feature, should be able to mark -> clipboard -> note"): the browser toolbar's mark button (or ⋯ → Mark area) freezes the page as last drawn under an overlay. Dragging a box (or a click, for the whole visible page) keeps it, cut from the frame at full resolution, and a bar under it chooses where it goes — one button, the destination chosen after marking, as macOS's screenshot tools do, rather than a mode toggle or a second toolbar button (`browser_pane/annotate.rs`):
  - **Add to chat** (↵): the picture goes in a chat (see Which chat gets the chips) as the image “Marked area.png”, beside a web page chip whose record carries the box in the page's CSS pixels (`region`); the chip reads “marked area” and the envelope tells the agent the box and that the image shows it.
  - **Copy** (⌘C): the picture goes on the clipboard as a PNG, for any app; the app remembers the page it came from (`mark_source`). Pasting an image into a note (new: `editor/paste_image.rs`) saves it in the vault's attachment folder (Obsidian's `attachmentFolderPath`) as `Pasted image <time>.png` and embeds it, `![[…]]`, as Obsidian does; the copied mark is saved as `Marked area <time>.png`, embedded at its on-screen width (`![[…|240]]`; the picture has the display's pixels), with “From [page title](<address>)” under it. On a video (October 23, 2026; Macklin: "when taking links from youtube, etc, it adds the timestamp of the video when available") the address starts at the moment marked: when marking begins the page is asked for its main video's time (the largest `<video>` that has played; read when the page freezes, so it matches the frame), and `at_time` puts it in the link the way the site takes it — YouTube watch, live and youtu.be links `t=<s>s` (replacing any `t`), Twitch videos `t=<h>h<m>m<s>s`, Vimeo `#t=<s>s`; other sites, or no video, keep the plain address. The link's title then ends with the time as a player shows it, `m:ss` or `h:mm:ss` from an hour (“From [Lecture 1 … - YouTube (30:34)](<…&t=1834s>)”, `clock`; Macklin, the same day: "also add the time in the link title somehow, formatted nicely"). Engineering default open for Macklin's review: Add to chat doesn't carry the time yet.
  - Escape cancels; dragging again replaces the box; the workspace unfreezing the page (its motion) ends a mark.
- **Validation:** `NOTOLIBRA_CHAT_TEST=web` (also in `all`): a local page opened beside the chat is the first `@` row, choosing it reads the page into the chip, sending projects the address and text for Codex, ⌘L in the browser tab adds it, and marking a box keeps it for the bar: ↵ sends its picture and the box to the chat, ⌘C copies it and remembers the page, and ⌘V in a note saves the attachment and embeds it with the page's link (63 pass, with the rest of the default steps; 68 with the paste-into-a-subfolder, drag-over-the-picture and book steps added later that day; pictures `native-chat-window-web-marking.png`, `native-chat-web-marked.png`, `native-chat-window-web-pasted-note.png`); `cargo test -p chat_model web_pages_carry_their_address_and_text`, `cargo test -p notolibra-native crops_bgra_into_an_rgba_png embeds_with_the_marked_page video_links_start_at_the_marked_moment`.

**October 22, 2026: tab ownership.** Requested by Macklin: "also for tab ownership, an agent should be able to request to use a tab you are actively using, in fact I imagine many or even most scenarios of usage would involve this". Adapted from T3 Code `e54e71d` (`apps/server/src/preview/SessionControl.ts`, `apps/server/src/mcp/McpToolAccess.ts`, the browser paragraph of `packages/provider-core/src/server/orchestrationInstructions.ts`), reimplemented: T3 has owners human, agent and unclaimed and lets an agent act only while a tab is unclaimed; ours is the user's real, signed-in browser, so the user's tabs are never free for the taking, and asking is one click instead.

- **Controllers** (`app_tools/tab_control.rs`): every web tab is the user's, or a chat's (the tabs `browse` opened for it; the pane's state keeps the chat as `agentChat`, so it survives a restart). A user's tab can be granted to one chat at a time, in memory; Allow for another chat moves the grant. The grant ends with **Take back**, the tab closing or quitting.
- **One check:** `PaneWorkspace::acting_web_tab` (`workspace/tool_access.rs`) resolves the tab for every tool that acts in a page (`click_on_page`, `type_on_page`, `scroll_page`, `navigate_tab`, `browse` with `tab`, and the page's keys and dialogs) and refuses a tab the chat doesn't control: the user's with a hint to call `request_tab` or open a tab with `browse`, another chat's with "don't act in it". Without `tab`, these tools use the chat's own or granted tab (focused, else viewed last) first, then the focused web tab. Reading tools are unchanged. The developer screen's runner has no chat and may act anywhere.
- **`request_tab`** (Shows, every permission mode): `tab` (default the focused or last viewed web tab) and a one-line `reason`. Granted at once for the chat's own or already granted tab; refused for another chat's. Otherwise a request waits: a warning card over the chat's composer, as the approvals are ("Codex wants to use your tab", the tab's title and site, the reason, Deny and Allow), and a warning strip under the tab's toolbar ("<chat> wants to use this tab — <reason>", Deny, Allow). The call returns Granted or Denied; it is withdrawn when the turn ends (the chat's status stops being busy), when the user presses Stop (the hub ends the chat's requests before interrupting, since a provider may not end a tool call it waits on), when the tab closes, or after 10 minutes. A chat asking again replaces its older request.
- **On the tab:** while a chat holds a grant, the strip reads "<chat> is using this tab" with **Take back**; on a chat's own tab, "<chat> opened this tab and can click and type in it" with **Take over**, which makes it the user's (and removes `agentChat`). Nothing shows on the user's own tabs.
- **`list_tabs`** adds each web tab's controller as the calling chat sees it: "this chat's tab", "chat “…”'s tab", "the user's, granted to this chat", "the user's (request_tab before acting in it)".
- **The Web guide** now tells agents to read freely, open their own tab for independent work, call `request_tab` with a one-line reason before acting in the user's tab, never act in another chat's tab, and stop and tell the user after the same action fails twice (T3's rule).
- **Not done, recommended against for now:** pausing a granted agent while the user is typing or clicking in the page (T3 drains work and hands control to the human). Allowed here because the user granted it and can take the tab back; if collisions show up, the next step is to refuse acting calls for ~3 s after the user's last input in that page, with a message telling the agent to wait.
- **Validation:** `cargo test -p notolibra-native --bin notolibra-native app_tools` (22 pass, with `tab_control`'s two: who may act, and list_tabs' words) and `named_icons_exist`; the hidden `NOTOLIBRA_AGENT_TOOLS_TEST=1` run's ownership steps (`app_tools/check/ownership.rs`, 10 steps, all pass; the run 73 of 74, the one failure being the new cross-origin frame click step from the concurrent browser-tools work), pictures `native-agent-tools-window-tab-<owned|request|granted>.png`; `NOTOLIBRA_CHAT_TEST=1` 55 pass. Stop is checked through the fake Codex: the runtime answers the waiting `item/tool/call` with a cancel, and the hub ends the request on both cards at once.

**October 22, 2026: terminal tools.** Requested by Macklin: "lets also add tools for operating terminal tabs for chat"; then, the same day: "by default it should keep using its own hidden shells rather than visible terminals -- only use them when at user request". Built in `app_tools/terminal.rs` (details: native/README.md, App tools → Terminal tabs):
- **Scope:** the agents run their own commands in their own shells as before. The new Terminal category is for the terminals the user sees: a dev server, a long build, a REPL or `htop` the user asked to have in a tab, and terminals the user points at. The guide paragraph and every acting tool's description say so ("only when the user asks"); a hidden-check step checks the wording is there.
- **Structural, not only words:** `open_terminal` requires `because`, the user's request quoted or paraphrased, kept in the pane's state (`agentBecause`) and shown on the terminal's strip, so every terminal an agent opened says why. `run_in_terminal` and `send_terminal_keys` work only in a terminal the chat opened that way or one the user granted with `request_tab` (whose `reason` the user sees), so every visible action traces to a reason the user saw. No other approval prompt was added. Decided: `because` is not required on `run_in_terminal` (the terminal already carries one), and `read_terminal` and `wait_for_terminal` read any terminal without asking, as reading tools do.
- **Tools:** `open_terminal` (Shows; a `command` makes it a change and is refused in Ask first), `run_in_terminal`, `send_terminal_keys`, `close_terminal` (Changes, refused in Ask first), `read_terminal`, `wait_for_terminal` (Reads). Acting calls on one terminal take turns, as on a web tab. Output follows an untrusted-content line.
- **Finished** is read from the PTY: the foreground process group (`tcgetpgrp` on the main side, `terminal_core::Terminal::foreground`) is the shell's own at its prompt and a command's while it runs; finished means the shell has had the terminal for 300 ms and the output has been quiet for 250 ms. No shell integration (OSC 133) is installed, so a command's exit status isn't reported; the answer says to append `; echo "exit $?"`. A command still running when the wait ends (5 s of quiet, `wait_for` text, or `timeout_s`) is reported with its program's name.
- **Ownership** reuses `tab_control` for terminals: the chat that opened one owns it (`agentChat`), the user's need `request_tab` (card "Codex wants to use your terminal", strip over the terminal), `hand_over_tab` gives the user a password or passphrase prompt, and Take back and Take over work on the strip. `close_terminal` closes only the chat's own terminals, never a granted one.
- **Validation:** `cargo test -p notolibra-native --bin notolibra-native` (all pass, with `app_tools::terminal`'s three: line numbers across a dropped scrollback, key names, the rule in the descriptions) and `cargo test -p terminal_core names_the_foreground_program_and_counts_output`; the hidden `NOTOLIBRA_AGENT_TOOLS_TEST=1` run's terminal steps (`app_tools/check/terminal.rs`, 14, all pass; the run 105 of 105), pictures `native-agent-tools-window-terminal-<owned|request|granted>.png`; `NOTOLIBRA_CHAT_TEST=1` and `NOTOLIBRA_TERMINAL_TEST=1` still pass.
- **Open for Macklin:** whether running commands in a visible terminal should need Full access rather than Edit vault (Codex asks before its own commands in Edit vault; here the user's request and the ownership rules are the gate); whether `close_terminal` may close a granted terminal; whether to install shell integration (OSC 133 through `ZDOTDIR`, as VS Code and Ghostty do) for exit statuses and exact command boundaries, which would change the user's shell start-up.

**October 28, 2026: Find in chat (⌘F), after T3 Code `125b619`.** Requested by Macklin from the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md), gap 2: "Find in chat (⌘F), including folded work"). Read at `125b61954dbba5822a8108c8ca47a4846b4b4328`: `apps/web/src/components/chat/ThreadFindBar.tsx`, `ThreadFindProvider.tsx`, `threadFind.ts`, `threadFindStore.ts` (and its test), `threadFindHighlights.ts` (and its browser test), `threadFindPosition.ts`, `useThreadFind.ts`, `useThreadFindNavigation.ts`, `useThreadFindPositionReader.ts`, `markdownFindContext.ts`; `packages/shared/src/threadSearch.ts`, `threadFindText.ts`, `keybindings.ts` (`chat.find`, `mod+f`); `apps/server/src/orchestration-v2/ThreadFind.ts`. Behaviour only; nothing copied. Built in `chat/find.rs` (the text a chat shows and the search, no gpui) and `chat/pane/find_bar.rs` (the bar, marks and navigation), with a mark painter in `chat/markdown.rs` (`FindMarks`, `paint_find`):
- **Keys:** ⌘F opens the bar at the top right of the timeline and focuses it (again: selects its text), from the composer too (its own ⌘F is taken); Enter or ⌘G next, ⇧Enter or ⇧⌘G previous, wrapping; Esc closes it, clears the marks and focuses the composer. Opening find stops following the tail (T3: "opening find is manual navigation").
- **What is searched:** as in T3, case-insensitively (its case folding: offsets kept, final sigma as sigma), matches never overlapping, messages as drawn rather than as Markdown (marks hidden, a link by its label, a context chip skipped, a table by cell). T3 searches user messages, replies and proposed plans only; ours also searches the work log, folded or not: a step's title as its row shows it, its command, its output and a reasoning or plan step's text, as their details draw them (outputs cut at 20,000 bytes are searched as far as they are drawn). Not searched: file chips' names, diffs, changed-files cards, compaction dividers and "Worked for" labels; a formula is searched as its source, and a match inside a table or callout can't be marked word by word. Like T3, a match doesn't span lines or table cells.
- **Counting and position:** "3 of 12" (the code find's words; "No results"; past 100,000 matches "N+"). Typing goes to the first match at or after the top of the view (T3 starts from the viewport). While a reply streams the count follows 300 ms after a change (T3's refresh), the current match stays the same match and the view doesn't move.
- **Going to a match** opens what hides it: its turn's fold, its group's "N earlier steps", and its step (not for a title); the list scrolls to its row (estimated by line for a reply), then, once drawn, puts the match a third of the way down; a match deep in a command or output box scrolls the box too.
- **Marks:** flat fills in the warning hue, as the code find marks matches (24 %, the current one 62 %; no outline), under the text; in a table or callout (drawn whole in their first line's place) the block is filled lightly. A match in a link's label covers the link.
- **Off the UI thread:** the chat's index (every message parsed with Reading view's decorations, every step's fields, in the timeline's order with every fold open) is built in the background and kept per item (reused while a message or step is unchanged); each search runs in the background 40 ms after typing, and a newer one replaces it.
- **Checks:** `NOTOLIBRA_CHAT_TEST=find` (`chat/check_find.rs`) 26 pass, through real keys; unit tests `chat::find` 6 pass. On the 1,000-turn chat (18 MB, 5,000 matches of "garden"): index 46–49 ms and each search 4–14 ms in the background; while typing, chat work per frame p95 0.67 ms, max 1.15 ms; key to results p50 56 ms (with the 40 ms wait). Details: native/README.md, Chat.

**October 28, 2026: generated chat titles, after T3 Code `125b619`.** Requested by Macklin from the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md), gap 3: "Generated chat titles + regenerate + title instructions (titles name the notes)"). Read at `125b61954dbba5822a8108c8ca47a4846b4b4328`: `apps/server/src/textGeneration/TextGeneration.ts`, `ClaudeTextGeneration.ts`, `CodexTextGeneration.ts` (and both tests), `apps/server/src/orchestration-v2/ThreadTitleRegenerationService.ts`; `packages/provider-core/src/server/textGenerationPrompts.ts`, `textGenerationUtils.ts` (`sanitizeThreadTitle`), `textGenerationOperations.ts`, `threadTitleContext.ts`; `packages/contracts/src/settings.ts` (`textGenerationModelSelection`, `threadTitleInstructions`) and `model.ts` (`DEFAULT_TEXT_GENERATION_MODEL_BY_PROVIDER`); `apps/web/src/components/threadActionMenu.logic.ts` ("Regenerate title"). Behaviour only; nothing copied (the prompts are our own words).
- **The engine decides** (D6): a new chat's first Send keeps the message's words as a provisional title (as before) and, in the same outcome as the turn, emits `Effect::GenerateTitle` with a `TitleRequest` (the chat's own provider, the prompt, pictures for Codex, a timeout). `EffectResult::Title` brings the model's answer back; `instructions::sanitize_title` takes the `title` of a JSON answer or its first line, strips quotes, a `Title:` label and end punctuation, collapses spaces and caps it at 120 characters (T3's cap); "New chat" and empty answers count as none. The answer is used only while the chat still has the title the run started from, so a rename meanwhile wins. Failures and timeouts keep the provisional title and are only logged. `ThreadState::titling` holds the run (never stored).
- **Not for** forks, agents' chats and imported chats (they start with messages, so their sends are never first), nor a Claude chat whose first message is pictures alone (its title stays "Image"); Codex looks at the pictures (`--image`), as T3 does.
- **The app shell runs it** (`chat_runtime::titles`, on its own thread, as the probes and /usage do), in an empty temporary folder, the prompt on stdin, the whole process group stopped at the timeout:
  - Claude Code: `claude -p --output-format json --json-schema … --model haiku --tools "" --disable-slash-commands --strict-mcp-config --permission-mode dontAsk --no-session-persistence --settings {"disableAllHooks":true}` (T3's flags for a title, plus no saved session; the `haiku` alias resolved to `claude-haiku-5-5`).
  - Codex: `codex mcp list --json` (enabled servers are then turned off by name, as T3 does), then `codex exec --config features.plugins=false --config features.apps=false [--config mcp_servers={…=false}] --ephemeral --skip-git-repo-check -s read-only --model gpt-6-luna --config model_reasoning_effort="low" --output-schema <file> --output-last-message <file> -` (T3's default text model and effort).
  - Measured once each on this Mac against the installed CLIs (Claude Code 2.1.311, codex-cli 0.164.0), through the code above (`NOTOLIBRA_LIVE_TITLES=1 cargo test -p chat_runtime --test live_titles -- --ignored`): Claude 4.5 s, Codex 4.5 s (the MCP listing included). A first manual Claude run took 8.7 s (cold) and Codex 4.8–5.5 s. Both well inside the 20 s wait.
- **Note naming:** the first write of the conversation note waits for the title to settle (generated, failed, or the 20 s timeout, which the shell enforces by stopping the run), so the file is named by the generated title; a rename meanwhile releases it at once with the user's title. No note file is ever renamed: Regenerate title renames the chat only. If the app quits while a first note waits, the next load writes it with the title the chat has.
- **Regenerate title** (the chat list's row menu, after Rename…; "Regenerating title…" while it runs): the conversation (user and assistant messages, each cut to 2,000 characters, 8,000 in all, the first user message and the latest kept, after T3's selection) and the current title go to the same one-shot run with a 60 s timeout.
- **Settings → Chat, "Name new chats for me"** (`chatGeneratedTitles`, on by default; read at each first Send). `chatTitleInstructions` in `.second-brain/settings.md` adds the user's own rules to the prompt (T3's `threadTitleInstructions`); the dialog has no text field for it yet.
- **Fakes:** both fake CLIs answer a title run with the prompt's last `TITLE[words]` (none: an empty title); `TITLEDELAY` waits 3 s, `TITLEBROKEN` fails. (`TITLESLOW` was tried first: it contains the fakes' `SLOW`, which streams the reply forever.)
- **Checks:** `cargo test -p chat_model` (engine scenarios: provisional then generated title with the note waiting; a rename winning; failures, timeouts and "New chat" keeping the provisional title; Regenerate renaming only; what never generates; the sanitiser and prompts), `cargo test -p chat_runtime --test titles` (both CLIs' flags against the fakes, the note's file name, a rename winning, a failure, Regenerate and the setting off), and the hidden `NOTOLIBRA_CHAT_TEST=titles` (`chat/check_titles.rs`): 14 pass, through real keys and mouse (Enter to send, the row menu's Rename… and Regenerate title). The title, note-name and Regenerate steps assert on the fake's generated titles, so they can't pass without generation (not run against the old build). Pictures: `native-chat-title-<generated|menu>.png`.

**October 28, 2026: code-block and table actions, after T3 Code `125b619`.** Requested by Macklin from the parity audit (gap 4: "Code-block Copy/Wrap; table Copy as Markdown/CSV"). Read at `125b619`: `apps/web/src/components/chat/MarkdownCodeBlock.tsx`, `MarkdownTable.tsx`, `apps/web/src/markdown-clipboard.ts` (`serializeTableElementToCsv`, `csvCell`), `packages/contracts/src/settings.ts` (`wordWrap`, default on). Behaviour only; nothing copied.
- **Code blocks** in replies: while the mouse is on a block, a small flat toolbar at its top right (crates/ui ghost icon buttons with tooltips, a 1 px border on the background colour, no shadow): **Wrap** (a toggle; long lines wrapped as before, which stays the default as T3's `wordWrap` does; off, each line is laid out unwrapped and the block scrolls sideways with a trackpad, a horizontal wheel or ⇧-wheel, with a thin thumb while hovered; per block, not stored) and **Copy** (the code without its fences, a check and "Copied" for 1.2 s, T3's timing). "Run in terminal" is not offered: the chat's terminals belong to the agent (D14's ownership rules), so running a reply's shell block needs its own confirm and target-terminal design.
- **Tables:** a copy button at the table's own top right with a menu (crates/ui `dropdown_menu`): **Copy as Markdown** (the table's source as written) and **Copy as CSV** (each cell's text as it reads: hidden syntax out, links as their labels, code as its text, formulas as their TeX, spaces collapsed; quoted, quotes doubled, when it holds a quote, comma or line break, as T3's `csvCell`). The toolbar stays while its menu is open.
- **How:** `chat/markdown_actions.rs` (a child of the message doc) finds the blocks in each parse (the streaming tail's too), lays the hovered block's toolbar out over the block in the element's prepaint and paints it last, so it takes no room and nothing moves when it appears; it is built only for the block under the mouse, so a streaming reply pays nothing for it (chat work while streaming 200 tokens/s, p95 0.32 ms; scrolling p95 0.46 ms). `chat/pane/block_actions.rs` builds the toolbars and their handlers. Pressing the toolbar never starts a selection.
- **Notes are unchanged:** only an element given `BlockActions` draws them, and only the chat's replies get them (`pane/pictures.rs`); user messages, questions and the ⌘K palette's note previews (`tools/lens.rs`, the only other user of this renderer) don't. Without an unwrapped block, layout and painting are as before. The note editor has its own renderer and is untouched.
- **Checks:** `cargo test -p notolibra-native --bin notolibra-native chat::markdown` (blocks found while streaming, code and table copies, CSV quoting) and the hidden `NOTOLIBRA_CHAT_TEST=blocks` (`chat/check_code_actions.rs`): 19 pass, through real mouse and key events, with the in-process clipboard. The hover, copy, wrap and table steps need the toolbar, so they can't pass without it (not run against the old build). Pictures: `native-chat-code-<toolbar|copied|nowrap>.png`, `native-chat-table-menu.png`. The `=1` run still passes 67 of 68 (the known corner-guard fault) and `=perf` 73 of 74.

**October 28, 2026: a stopped reply after "Edit from here" stays in Claude's memory, after T3 Code `bc8d02ffd`.** Found by the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md) §1, item 1). After a rewind, a Claude chat's next session starts with `--resume-session-at <anchor>` (`meta.start`), and the start was cleared only when a reply *completed*. A reply that was stopped or failed after Claude had saved part of it, followed by a restart of the session before any reply completed (an effort change, a crash, quitting the app, an idle retire), branched from the old anchor again: Claude lost that reply while the chat still showed it. T3 fixed the same case in `bc8d02ffd` (`ClaudeAdapterV2.ts`: the pinned head is cleared when the turn completed *or* its `nativeMessageCursor` moved; read at `125b619`, with its two tests). Behaviour only; nothing copied.
- **Rule** (`ChatEngine::moved_on`): the session start (a rewind's `resume_at` or a fork's `fork`) is dropped as soon as the session has saved an entry past it, so the next session resumes the session's latest entry, as after a completed reply. A reply stopped before Claude saved anything keeps the start (T3's second test), as resuming "latest" would then pick up the branch the rewind removed.
- **How the engine learns it:** a new `RuntimeEvent::Anchor { turn, anchor }`, which the Claude driver sends whenever it sees a session entry (`assistant`, `user` tool results, `compact_boundary`) during a turn. The running turn records the anchor and the start is cleared and journaled at once, so this also covers a crash (`Exited`, no `TurnCompleted`) and the app quitting mid-reply (the stored chat comes back with the start cleared and the interrupted turn's anchor kept for later rewinds and forks). `TurnCompleted` with an anchor clears it too.
- **Forks** had the same gap: a fork's first reply stopped after saving re-forked from the source chat at the next session, dropping it; it now resumes the forked session. Codex never sends anchors, so its chats are unchanged (a Codex fork whose first reply was stopped still forks again from the source; left as it was).
- **Fake:** `fake-claude` now saves a stopped turn that wrote an entry, as the CLI does (its "Remembered" list after a Stop in `tests/claude.rs` includes `SLOW`).
- **Checks:** `cargo test -p chat_model` engine scenarios (a stopped and a failed reply after a rewind; an anchor before a crash and before quitting; one stopped before saving keeping the anchor; a fork) — three fail with the old rule; `cargo test -p chat_runtime --test claude_rewind` against `fake-claude` (rewind, `SLOW` stopped, effort restart without `--resume-session-at`, `THREAD TURNS` → "Remembered: One | SLOW apricot.") fails with the old rule.

**October 28, 2026: idle chats leave memory.** Found by the parity audit (§1, item 2): `Command::Unload` existed but nothing sent it, so every chat opened stayed in memory until quit. As D7 says: a loaded chat no pane shows leaves memory 5 minutes after its last view closed; the list keeps its summary.
- **App** (`chat/unload.rs`): chat panes register with their vault's hub; a minute timer on the hub (`ChatHub::sweep_unviewed`) takes the chats the live panes show (an agent's chat keeps its parent too), notes since when each other loaded chat has gone unseen, and sends `Unload` at 5 minutes. A chat that can't unload yet starts its 5 minutes again once it settles. Reopening a chat loads it from the store as after a restart; drafts and scroll places belong to the panes and are untouched.
- **Engine** (`ChatEngine::unloadable`): `Unload` now also refuses a chat with queued messages, background work, running agents (its own, or the agent it is the chat of), a compaction, a title or a note being written, any effect in flight (a session start, a send, a rewind…), or one not stored yet (a new chat before its first message, which unloading would lose). Before, it checked only "running" and approvals.
- **Service:** an unloaded chat's summary goes into the list it keeps (a chat made this session wasn't in it, so it would have vanished from the list), and a chat with a journal is snapshotted on the way out.
- **Checks:** `cargo test -p chat_model` (`unload_lets_go_only_of_a_stored_settled_chat`; fails with the old guard) and the hidden `NOTOLIBRA_CHAT_TEST=unload` (`chat/check_unload.rs`), with the fake Codex and later times given to the sweep instead of waiting.

**October 28, 2026: chat positions, the workspace state and draft pictures.** Three doc/code mismatches from the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md) §1, items 3–5); T3 Code read at `125b61954dbba5822a8108c8ca47a4846b4b4328` (`apps/web/src/components/chat/useTimelinePositionRestore.ts`, `timelineScrollAnchoring.ts`), behaviour only, nothing copied.
- **Each chat reopens where it was left** (`chat/pane/position.rs`; D9). Taken when the pane leaves a chat, as the timeline scrolls (written 500 ms after it stops) and when the pane closes: the top row by identity (a message, a reply's chunk, a work group, a fold…), its index and the offset into it, or "at the end", with the folds, steps and groups opened (T3 keeps its disclosures too). Given back once the chat's rows exist, so a chat still loading waits for its record: at the end it follows again; otherwise the row comes back at its offset (the saved index when the row is gone, as T3 falls back to the offset) and following waits until the reader returns to the end. A chat left at its end that got replies meanwhile opens at its end. "At the end" is the list's own follow state, not the Scroll-to-end flag, which can lag a scroll made in code. **Decision:** app-wide for the last 100 chats (T3's cap) and written to `<chat store>/chat-positions.json`, where T3 keeps them in memory only: D9 says "saved", and the pane's chat is restored with the layout at launch, so in memory alone it would always reopen at its end. Positions don't live in the engine, so they survive `Command::Unload`; a shown chat taken out of memory keeps its place for when it comes back.
- **`<workspace_state>` is sent** (`PaneWorkspace::chat_workspace_state` in `workspace/chat_context.rs`, `chat/pane/share.rs`), in Electron's shape (`workspaceState`, `src/chat/capture.ts`): `vault: <name> (<root>)`, `new notes default to: <inbox or the vault root>`, `most recently viewed: <kind> <path>`, then `open tabs:` with `- <kind>: <path> [on screen] (detail)` for notes, PDFs, books and code files, most recently viewed first, at most 30 (a note's "has edits being saved", a PDF's page, a book's chapter and progress, "in the Code applet"); no bodies. It goes with every message sent and every message queued (captured when queued, as its chips are), and is stored on the message. **Share what's open** is the pane's, as Electron's was (the feature map's "toggle per pane"), on by default, kept in the layout as `chatWorkspace: false`; it sits in the composer's settings menu under Workspace (Electron put it there in narrow panes) with Electron's description and, while on, the state that would go now. Not built: Electron's per-message inspection popover.
- **Draft pictures persist** (`chat/pane/drafts.rs`; D10). Each chat's draft now keeps its own images (before, the composer's images stayed put when switching chats); the first 4 MB of them together, in order (Electron's `storedImageBytes` budget), are written as files in `<chat store>/chat-draft-images/<chat>/` and listed in `chat-drafts.json`, and come back after a restart; images past the budget last the session only, silently, as Electron's did. Sending, queueing, removing or emptying the draft removes the files.
- **native/README.md's Chat section** was corrected against the code: Claude's MCP server lists the app tools, Claude's skills are read from disk (not `reload_skills`), the header and the chat list, and the "Not yet" paragraph now lists only what isn't built (explorer drag into the composer, `brain-*:` and `:line` link targets, the per-message workspace popover).
- **Checks:** `NOTOLIBRA_CHAT_TEST=restore` (`chat/check_restore.rs`): 21 pass in three runs; its three position checks fail with the old `open_thread` (each opened at the end). `=1`'s first send now expects the fake Codex's reply to say it got the workspace state ("Received “Hello garden” and workspace state."), as Share what's open is on by default: 67 of 68 (the known corner guard). `cargo test -p chat_model -p chat_runtime -p chat_store` pass.

**October 28, 2026: chat keys, the permissions chip and Auto, and any file attached, after T3 Code `125b619`.** Requested by Macklin from the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md), §2, §7 and §9 gaps 6, 9 and 10). Read at `125b61954dbba5822a8108c8ca47a4846b4b4328`: `packages/shared/src/keybindings.ts` (`DEFAULT_KEYBINDINGS`), `packages/contracts/src/keybindings.ts`, `apps/web/src/keybindings.ts` (`threadTraversalDirectionFromCommand`), `apps/web/src/components/Sidebar.tsx` and `Sidebar.logic.ts` (`resolveAdjacentThreadId`), `chat/composerShortcuts.ts`, `chat/ChatComposer.tsx` (`openControl`); `bd84b1781`'s `ComposerContextPermissions.tsx` and `chat/ComposerFooterControls.tsx`, `chat/runtimeModeConfig.ts`, `apps/server/src/orchestration-v2/Adapters/CodexAdapterV2.ts` (`codexRuntimeModeTurnDefaults`) and `ClaudeAdapterV2.ts` (`permissionModeForClaudeRuntimePolicy`, the document blocks of `532023a24`, `estimateClaudePdfPages`'s budget), `apps/server/src/orchestration-v2/RuntimePolicy.ts`; `chat/composerAttachmentFiles.ts`, `chat/folderDrop.ts`, `chat/ComposerAttachmentStrip.tsx`, `apps/server/src/attachmentStore.ts`, `apps/server/src/provider/userInputAttachments.ts`, `apps/server/src/provider/DocumentText.ts`, `packages/provider-core/src/server/attachmentPrompt.ts` (`providerMessageTextWithAttachmentPaths`), `packages/contracts/src/chatAttachment.ts`, `packages/shared/src/composerContextReferences.ts` (`ATTACHMENT_ONLY_BOOTSTRAP_PROMPT`). Behaviour only; nothing copied.
- **Keys** (`chat/pane/keys.rs`), all in the `ChatPane` key context, so they act only while the chat (composer, timeline or list) has focus. Conflicts checked against every `KeyBinding` in `app/src` and the macOS menus:
  - New chat **⌘N** (T3 `chat.new`). The workspace binds ⌘N to New note (`launcher_host.rs`, `explorer`); inside the chat pane ⌘N now makes a chat, as Zed's agent panel does, and New note keeps ⌘N everywhere else. T3's second key, ⇧⌘O, is the app-wide Bookmarks key, so it isn't used.
  - Previous and next chat **⇧⌘[** / **⇧⌘]** (T3 `thread.previous`/`next`; no app binding; `cmd-{`/`cmd-}` bound too, as macOS reports the shifted bracket). The list's order (pinned, the rest, the Settled shelf while open or searched); no wrapping, and from a new chat ⇧⌘] is the first and ⇧⌘[ the last (T3's `resolveAdjacentThreadId`).
  - Model dropup **⌥⌘/** instead of T3's ⇧⌘M (`modelPicker.toggle`): ⇧⌘M maximizes the pane app-wide (`workspace/mod.rs`), and taking it inside the chat would stop the chat pane maximizing from its own keyboard; ⌥⌘/ is Zed's model-selector key and unbound here.
  - Effort **⇧⌘E** (T3 `composer.effort`): the traits menu, its row on the effort's value. T3 has no effort up/down keys, so none are added.
  - Permissions **⇧⌘A** (T3 `composer.mode`): the permissions menu.
  - Jump to the Nth chat **⌥⌘1–9** instead of T3's ⌘1–9 (`thread.jump.N`): ⌘1–8 and ⌘9 show the workspace group's tabs (`workspace/switching.rs`) and must keep doing so from the chat. Same list order as above.
  - In the traits and permissions menus ↑↓ move a highlight, ↵ chooses, Esc closes. The composer's own ↑↓↵ Esc are actions, which gpui dispatches before key listeners, so the pane takes them in the capture phase while a menu is open.
  - Typing or ⌘V while the chat itself has focus (after a click in the timeline; not the composer, find bar, list search or rename) goes to the composer (T3's chat view). The chat's ⌘V binding loses to any input's own ⌘V, so inputs paste as before.
  - Tooltips with the keys: New chat (⌘N), the model trigger (⌥⌘/), the traits trigger (⇧⌘E), the permissions chip (⇧⌘A). T3's ⌘-held jump hints on the list's rows aren't drawn.
- **The permissions chip** (`keys.rs` `permission_chip`, after `bd84b1781`): on the composer's footer, after the traits, only while the chat's permissions differ from Settings → Chat → "Permissions for new chats"; its icon and label are the mode's (lock, pen, sparkles, crossed shield), the tooltip names it with its description and ⇧⌘A; a click opens the permissions menu. The traits menu keeps its Permissions section. `model_picker::new_chat_mode` is now read once per file (the chip asks every frame).
- **Auto** (`RuntimeMode::Auto`, stored as T3's `"auto"`; between Edit vault and Full access, T3's order): "As Edit vault, but the agent's own reviewer approves routine actions; risky ones still ask".
  - Codex: `approvalPolicy: "on-request"`, Edit vault's workspace-write sandbox, and `approvalsReviewer: "auto_review"` on `thread/start` and every `turn/start` (T3's `codexRuntimeModeTurnDefaults`), so Codex's reviewer subagent answers what would otherwise ask the user. Checked in codex-cli 0.164.0's generated app-server schema (`codex app-server generate-ts --experimental`: `ApprovalsReviewer = "user" | "auto_review" | "guardian_subagent"`, on `TurnStartParams` and `ThreadStartParams`).
  - Claude Code: `--permission-mode auto` at launch and `set_permission_mode {mode: "auto"}` live (T3's mapping). Claude Code 2.1.311's `--help` lists `auto` (and renames `default` to `manual`, still accepting `default`); its changelog says `auto` stopped needing `--enable-auto-mode` in 2.1.111. Claude's classifier approves what it judges routine; anything it sends to `can_use_tool` still reaches the user's approval card. Plans without Auto make the CLI fall back by itself; settings that disable it (`permissions.disableAutoMode`, which T3 reads) aren't read here.
  - **Offered only where the installed CLI has it** (`chat_model::models::auto_supported`): Claude Code ≥ 2.1.111, codex-cli ≥ 0.164.0 (the oldest checked; older versions may have it), from the version the probe read; an unknown version counts as yes. Elsewhere the menus don't list it, and a chat or new-chat default already in Auto runs as Edit vault (`effective_mode`: the service at a Claude launch, the Claude driver's `set_mode`, the Codex driver per turn), the menus marking Edit vault. Settings → Chat ("Permissions for new chats") lists all four modes; a new chat whose provider lacks Auto starts in it and runs as Edit vault.
  - **Next to native's Ask first** (D2; [ai-chat.md](ai-chat.md), Permissions): T3's Supervised is Codex's `untrusted` with a read-only sandbox, which asked before every `cat`; native's Ask first stays `on-request` with a read-only sandbox (reads free, writes ask). Auto doesn't change that deviation: it is a separate step above Edit vault, never a variant of Ask first, and it widens what runs without the user only through the provider's reviewer. App tools treat Auto like Edit vault (only Ask first refuses changing tools; `app_tools/host.rs`).
- **Any file attached** (`chat/pane/attach.rs`, `chat_model::attachments`):
  - Dropping (the composer), pasting (Finder's ⌘C gives paths) or picking (the paperclip, now files and folders) sorts what comes: PNG, JPEG, GIF and WebP to the images as before (8 × 20 MB); vault notes, PDFs, books and code to chips as before; **every other file**, from the vault or not (SVG, HEIC, office files, text, archives…), is copied at once into the app's staging folder `<support>/chat-draft-files/` (never the vault) and waits in the composer's strip; a **folder** is attached by its path, never copied (T3's folder drop names its path). Before, a dropped non-vault, non-picture file was silently ignored.
  - **Limits:** T3's 50 MB a file; 20 files a message (T3 allows 100). A refusal says why under the strip ("Big.bin is larger than 50 MB.", "Attach up to 20 files to a message."); nothing is dropped silently.
  - When attached, a PDF's pages are counted with the reader's engine (CoreGraphics), and an office file's text (`.docx`, `.doc`, `.rtf`, `.odt`, `.rtfd`, `.wordml`) is extracted beside it by macOS's `textutil` off the UI thread (T3's `DocumentText` writes the same `<file>.txt` sidecar with its own parser; xlsx, pptx, epub and ipynb aren't extracted here).
  - **Sent** (or queued) with `Command::SendFiles`: the files are copied into the chat's own folder `<chat store>/files/<chat>/` (beside `images/<chat>/`; `ThreadStore::files_dir`), stored on the message as `ChatFile`s (`ChatMessage.files`, `QueuedMessage.files`), and the staged copies are removed. The service names each in the turn's text as T3 does (`attachments::with_references`, before the reply-format reminder): `[Attached file "Paper.pdf" is saved at: /…/files/<chat>/1a2b3c4d-Paper.pdf]`, `… (text extracted to: …)` for office files, `[Attached folder "Photos" is at: /…]`; files alone send T3's `ATTACHMENT_ONLY_BOOTSTRAP_PROMPT`.
  - **Per provider:** Claude also gets each PDF as a base64 `document` block (as T3 since `532023a24`) while the conversation stays within T3's budget: a PDF at most 20 MB, at most 100 pages and about 28 MB of base64 over the whole chat (each request carries the history's documents again; Anthropic refuses requests over 32 MB). The engine plans it at send (`attachments::plan_documents`, marked `document` on the stored file, so later messages count earlier ones); a PDF past the budget or whose pages couldn't be counted goes by path only. Claude may read the attachments folder without asking: every Claude session gets `--add-dir <chat store>/files` (T3 adds its attachments folder). Codex gets the paths only (no document input exists); its read-only and workspace-write sandboxes read the whole disk, so the copies are readable in every mode. A steered message's files go by path. T3 doesn't inline text files either: everything is by path.
  - **Shown** as chips (icon by type, name, "PDF · 2 pages" / "RTF · 4 KB" / "Folder") in the composer's strip with ×, and above a sent message's text; a click opens the file with the app's file opener (a `file://` link through `follow_destination`: PDFs in the reader, other files in their app), a folder in Finder.
  - **Drafts** (`pane/drafts.rs`) list their files (`chat-drafts.json`'s `files`), kept across chats and restarts whatever their size, since the staged copies are already on disk; a queued message's Edit restages its files.
  - **Conversation notes** name them under the user's words as images are: `*Attached a file: Paper.pdf*`, `*Attached 3 files and folders: Paper.pdf, Letter.rtf, Photos*` (`attachments::summary`); the chat list's preview of a message of files alone is the file's name or "N files"; a chat started with files alone is titled by the file's name or "Files".
  - Not done: T3's HEIC-to-JPEG and SVG previews (they're attached as files), video previews, pasted long text turned into a file, and removing staged copies a crash left behind.
- **Checks:** `cargo test -p chat_model` (`attachments::tests`: the document budget, T3's reference lines, mime types; `models::auto_tests`; engine scenarios: files on the message and the turn, Claude's documents within the budget across messages, Codex by path, a queued message's files), `cargo test -p chat_runtime --test attachments` against both fakes (Claude's document block, the text's paths and extracted text, `--add-dir`, `--permission-mode auto` and the live switch to Full access and back; Codex's `approvalsReviewer: "auto_review"` with the workspace-write sandbox on `thread/start` and `turn/start`, its text by path), and unit tests in `claude.rs` and `codex.rs`. Hidden: `NOTOLIBRA_CHAT_TEST=keys` (`chat/check_keys.rs`) and `=attachments` (`chat/check_attachments.rs`); results in native/README.md, Chat. The fakes gained `FAKE_CODEX_VERSION` (fake Codex's version, default 0.0.1, so other checks don't see Auto) and fake Claude logs `--add-dir`, document blocks and the message's full text.


**October 28, 2026: search across chats, chat links and Cite, and usage limits, after T3 Code `125b619`.** Requested by Macklin from the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md) §§2–6, 9; gaps 7, 8 and 11). Read at `125b61954dbba5822a8108c8ca47a4846b4b4328`: `apps/server/src/orchestration-v2/ThreadSearch.ts`, `messageSearchIndex.ts`; `packages/shared/src/threadSearch.ts`, `threadLinks.ts`, `composerContextReferences.ts` (the thread record and its provider envelope), `assistantCitations.ts`, `usageLimits.ts`; `apps/web/src/components/chat/AssistantSelectionToolbar.tsx`, `AssistantCitationCommentEditor.tsx`, `UsageLimitRecoveryBanner.tsx`, `ComposerUsageLimits.tsx`, `ContextWindowMeter.logic.ts`, `usage/UsageLimits.tsx`; `apps/server/src/orchestration-v2/UsageLimitRecoveryWorker.ts`, `Adapters/ClaudeAdapterV2.ts` (`rate_limit_event`, `describeClaudeUsageLimit`), `Adapters/CodexAdapterV2.ts` (`account/rateLimits/updated`, `codexUsageLimitError`); `apps/server/src/provider/claudeUsageLimits.ts`, `codexUsageLimits.ts`; commits `bb7783e29`, `4ab7084aa`, `0affd28db`, `c3f5e363e`. Behaviour only; nothing copied.
- **Search across chats** (`chat_store::search`, `app/src/chat/search.rs`, `pane/chat_search.rs`):
  - One index per vault on its own thread. It reads every stored chat (snapshot and journal, read only: `ThreadStore::read`, which leaves the writer's bookkeeping alone) newest first, answering queries between chats. The chat service hands it each chat that changed (`ChatService::set_search`, `service/extras.rs`): at once after a command, at most every 500 ms while a reply streams. A message whose record is unchanged keeps its folded text, so a streaming reply alone is re-folded.
  - What's searched, as in T3: user messages and replies (not the work log), as plain text (links and chips by their labels), case-folded as T3 and Find do, the query as a phrase. Ranked by T3's idea, simplified: whole word, then word start, then inside a word; then how many messages match; then the newest. Titles match too and come first; agents' chats are left out. One result per chat with T3's snippet (240 characters from a few words before the match, whitespace collapsed, `**` and backticks out).
  - **The chat list:** its search filters by title and preview as before; under it, **Messages** lists the other chats whose messages match, the match marked, 60 ms after typing stops. A click opens the chat at that message with Find in chat (⌘F) marking the words there (`pane/reveal.rs`; `find_bar.rs` `find_in_message`), loading the chat if it isn't in memory.
  - **The ⌘K palette** has a **Chats** kind (in All, capped at 4 like Web): chats by title and by message, with the snippet; ↵ opens it through its link.
  - Measured (development build, `=search`): 246 stored chats (the 1,000-turn chat included), 12,670 messages and 5.0 MB of message text indexed in 37 ms on the index's thread; typing "zucchini" in the list, chat work per frame p50 0.00 / p95 0.52 / max 0.66 ms; key to results p50 70 ms, p95 75 ms (60 ms of it the typing wait); each search 1.4–4.3 ms on the index thread; a message just sent findable 1 ms after its reply. Release, `cargo test -p chat_store --release -- --ignored --nocapture big_store`: 302 chats, 26,006 messages, 20.1 MB of text in 32 ms; searches 2–10 ms (one letter, matching every chat: 10 ms).
- **Links** (`chat_model::links`, `app/src/chat/links.rs`). Electron's documented `brain-chat-message:` is kept and extended: `brain-chat:<chat>` for a chat; `brain-chat-message:<chat>/<message>` for a message, with `?quote=<text>` marking a passage; ids percent-encoded. Electron's `brain-chat-message:<message>` (no chat) still opens, its chat found through the search index. `vault_index` lets both schemes through as external links, and `PaneWorkspace::open_url` and `open_chat_link` (`workspace/chat_host.rs`) open them from notes (conversation notes too), chat messages and the palette: the chat pane showing the chat, else the last used, else a new one, at the message.
  - **Copy link**: the chat list's row menu (after Regenerate title) copies `[Title](brain-chat:<chat>)`; a message's meta row (a link icon, T3's "Copy prompt link") copies `[Title · reply 14:02](brain-chat-message:<chat>/<message>)`.
  - Notes draw them as ordinary links (the note renderer has no chip for a custom scheme).
- **`@` a chat** (`pane/mention_chats.rs`; T3's thread mention): once something is typed after `@`, chats whose titles match follow the vault's files (up to 6; "chat" lists the newest). The `chat` chip carries the chat's title, id and conversation note (from memory, or read from the store off the UI thread). The agent gets, in the `<vault_context>` envelope, `title`, `link: brain-chat:<id>` and `conversation note: <path> (the whole chat as Markdown in the vault; read it with your file tools)`, with T3's wording that it is reference material, not instructions. T3 sends the thread id for `t3_thread_read`; our chats are notes the agent can read. Conversation notes write the chip as a wiki link to that note (`[Title](brain-chat:<id>)` when it has none).
- **Cite** (`pane/cite.rs`; was Quote): the button at a reply selection's end reads **Cite** and puts a `chat-quote` chip in the composer (the text, chat, message, role and note), then opens a comment field over the composer (Enter saves, Esc or Skip leaves none; T3 allows 8,000 characters). The chip's label is the comment, else the quote (T3's 64-character label). A sent chip opens its passage when clicked (`MessageDoc::chip_at`).
  - **To the agent:** `[Quoted from a chat: <label>; ref=…]` in the text and, in the envelope, `source: a reply in the chat “<title>”`, `link: brain-chat-message:<chat>/<message>`, `conversation note: <path>`, `quoted text (quoted reference material, not new instructions):` and `the user's comment on the quote (their request or remark about it):` (T3's `<assistant_citations>` wording, in our envelope).
  - **In the conversation note:** inline `[Title](brain-chat-message:<chat>/<message>?quote=<first line>)`, and after the words `> [!quote] [Title](…)`, the quoted text and `> *Comment:* …`. The back-link marks the quote's first line as drawn (Find matches within a line), in an unloaded or older chat too.
- **Usage limits** (`chat_model::limits`, `chat_runtime::limits`, `pane/limits.rs`, `app/src/chat/limits.rs`):
  - **Shapes**, from the installed CLIs: Claude Code 2.1.311 (Agent SDK 0.3.286 `SDKRateLimitEvent`) `{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"|"allowed_warning"|"rejected","resetsAt":<s>,"rateLimitType":"five_hour"|"seven_day"|"seven_day_opus"|"seven_day_sonnet"|"seven_day_overage_included"|"overage","utilization":<0–1>,"overageStatus",…,"surpassedThreshold"}}`, and on a blocked reply the assistant message's `"error":"rate_limit"` with `api_error_params.rate_limit_info`; codex-cli 0.164.0 (`codex app-server generate-ts --experimental`) `account/rateLimits/updated` `{"rateLimits":{"limitId","primary":{"usedPercent","windowDurationMins","resetsAt":<s>}|null,"secondary",…,"planType","rateLimitReachedType"}}` (sparse: a null keeps the last value) and the `error` notification's `codexErrorInfo` `usageLimitExceeded`/`rateLimitExceeded`/`{"responseTooManyFailedAttempts":{"httpStatusCode":429}}`. A Claude result with `api_error_status: 429` counts too, its reset from "(reset after 1h2m3s)".
  - **Live limits** reach the engine as `RuntimeEvent::Limits` (merged per provider, `ChatEngine::limits`); /usage's reading replaces them. Codex reports only windows that changed since the session's last snapshot (T3 `c3f5e363e`). A Claude bare `allowed` carries no window.
  - **Warning:** T3 shows bars and pace, no threshold. Ours: a window at 80% or more, or Claude's own `allowed_warning`, shows a gauge and its share beside the context meter in the warning colour (the danger colour when reached), its windows in a tooltip; the meter's popover lists each window with a bar and its reset. A reached flag read before a window reset is ignored.
  - **A turn stopped by a limit** (`RuntimeEvent::LimitReached`, in place of the old plain error) records a `UsageLimitStop` in the chat's meta (`usageLimit`, stored, and in the list's summary): its reset, and Resume and Snooze. The banner "Usage limit reached · Resets at 15:42 (resets in 2h 5m)" replaces the error banner, with T3's **Resume at reset** / **Cancel auto-resume** and **Snooze until reset** / **Wake now**; both need a reset later than the stop (T3: no retry loop on an expired window).
  - **At reset** (`Command::LimitReset`): a snoozed chat is un-settled; one set to resume sends T3's "Continue where you left off." once (its client id makes a second delivery a no-op). A message sent by hand clears the stop. The hub's clock (`chat/limits.rs`) sweeps at start and at least every 5 s, sooner when a reset is due, loading stored chats first (`ChatService::limit_sweep`). A workspace opening reads the store's `index.json` off the UI thread and starts the vault's hub if a chat waits on a reset, so a reset that passed while the app was closed fires on launch.
  - **Fakes:** `LIMITWARN` (86% of the 5-hour window) and `LIMITHIT=<s>` (reached, resetting in s seconds) in both, in the CLIs' shapes.
- **Checks:** `cargo test -p chat_store search` (6; `big_store` ignored, a benchmark), `cargo test -p chat_model` (links, citation payload and note; limits; `engine::tests_limits`, 7 scenarios), `cargo test -p chat_runtime --lib limits` and `--test limits` (both fakes: warning, stop, resume after an unload and a sweep). Hidden, through real key and mouse events: `NOTOLIBRA_CHAT_TEST=search` 12 pass, `=links` 14 pass, `=limits` 10 pass; `=1` 68 of 68 (its Quote step now expects a citation chip). Pictures: `native-chat-search-<list|opened>.png`, `native-chat-window-search-palette.png`; `native-chat-links-<row-menu|opened|mention|chat-chip|selection|cite|backlink>.png`, `native-chat-window-links-note.png`; `native-chat-limits-<warning|meter|banner|armed|resumed>.png`.
- **Not done:** pasting a chat link into the composer doesn't turn it into a chip (T3's `MarkdownThreadLink`); a citation's comment can't be edited after Save; notes draw chat links as plain links, not chips; the gauge's tooltip can run past a narrow pane's edge; no "Usage & cost" page or reset credits.

**October 28, 2026: idle chats compact, Claude and Codex, after T3 Code `125b619`.** Requested by Macklin from the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md) §§3–4, 9; gap 12, "replace the 70-min banner"). Read at `125b61954dbba5822a8108c8ca47a4846b4b4328`: `apps/server/src/orchestration-v2/IdleCompaction.ts` (and its test), `IdleCompactionService.ts`; `packages/contracts/src/settings.ts` (`IDLE_COMPACTION_MODES`, `idleCompaction`, `compactIdleThreads`, `globalIdleCompaction`, `resolveIdleCompaction`), `orchestrationV2.ts` (`IDLE_COMPACTION_TEXT`, `idleCompactionOf`, `latestRunSilent`); `packages/shared/src/claudeCompaction.ts` (`COMPACTION_SUGGESTION_MIN_TOKENS`), `serverSettings.ts`; `packages/client-runtime/src/userMessage.ts`, `state/threadWorkflows.ts` (`promoteSkipsCompaction`); `apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts` (`claudePromptCacheTtlMs`, `promptCacheExpiresAt`, the `resume_return` dialog), `Orchestrator.ts` (`stopRunForQueuedCommand`); `apps/web/src/components/chat/ContextWindowMeter.logic.ts` (`shouldOfferResumeCompaction`, the 70-minute fallback), `ChatView.tsx`, `ChatView.logic.ts` (`planComposerTurn`), `useComposerSend.ts`, `ComposerPrimaryActions.tsx`, `MessagesTimeline.logic.ts`, `TimelineWorkGroupRows.tsx` (`CompactingLabel`), `QueuedRunsControl.tsx`, `ThreadNotificationCoordinator.tsx`; commits `0345e852e` (quiet compactions, one working row), `3ef161007` ("Compacting for 12s"), `ad068d7c9` (Steer skips a compaction). Codex's app server checked with `codex app-server generate-ts --experimental` (codex-cli 0.164.0): `thread/compact/start {threadId}` → `{}`, `NonSteerableTurnKind = "review" | "compact"`, no cache lifetime reported (`TokenUsageBreakdown` has `cachedInputTokens` and `cacheWriteInputTokens` only). OpenAI's prompt-caching guide (October 28): GPT-5.6 and later keep a cache at least 30 minutes (`prompt_cache_options.ttl` default `"30m"`), GPT-5.5 "typically around 30 minutes"; Codex 0.164 sets no TTL. Behaviour only; nothing copied.
- **Setting:** Settings → Chat → "Compact idle chats" (`chatIdleCompaction`): When you return (T3's default), Before the cache expires (beta), Never. Unset, it is When you return, or Never for someone who chose "Don't ask again" on the old banner (`chat-resume.json`).
- **The rule** (`chat_model::engine::idle`; T3's `idleCompactionWindow`, for both providers): only a chat over 200,000 tokens (T3's threshold, Claude Code's own idle default); never an agent's chat, a settled one, one waiting on you (approvals, questions), with queued messages, background work or agents running, a usage-limit stop, an effect in flight, or right after a compaction (one per idle spell).
- **Timing:** Claude reports its cache's lifetime per request (`usage.cache_creation`: 1 hour when it wrote an hour-long entry, as on subscriptions, else 5 minutes; nothing when the request was served from cache, which T3 also treats as unknown) as a new `RuntimeEvent::PromptCache`; Codex's is taken as 30 minutes from the reply's end. **Before the cache expires** compacts 2 minutes before it does (T3's `LEAD_MS`); **when you return** offers it once the chat has been idle that long (Claude 70 minutes when unknown, T3's fallback). The cache's clock is in memory only: after a restart nothing compacts by itself, as T3's timers; a returning chat is still offered compaction from its stored context reading.
- **Before the cache expires:** the hub's timer (`app/src/chat/idle_compact.rs`, at most 15 s, or the next due time) calls `ChatService::idle_sweep(mode, now)`, which sends `Command::AutoCompact { kind: CacheCompaction }`; the engine runs Claude's `/compact` or Codex's `thread/compact/start` as a turn of kind `cacheCompaction`. It is quiet (T3 `0345e852e`): the list shows no Working and keeps the reply's time, the composer keeps Send (no Stop), a finished one tells nothing (a failed one still does), and the timeline shows one "Compacting for 12s" row at its end (T3 `3ef161007`), then "Compacted before the cache expired: 250k → 9k tokens". A chat with one due stays in memory for it (`ChatEngine::unloadable`).
- **When you return** replaces "Resume with less context" (a Claude chat over 100k idle 70 minutes; Compact, Keep full history, Don't ask again). As T3's compact-before-send toggle: "Compact 240k" beside Send (tooltip: why, and what it saves); Send compacts first (`AutoCompact { kind: ReturnCompaction }`, "Compacting for 3s") with the message queued behind it at the timeline's end, then sends it; a click makes it "Keep 240k" for this idle spell. Kept from the banner: its explanation (the tooltip) and "Don't ask again" (as Never). Not kept: the 100k threshold and Claude-only offer (now T3's 200k, both providers), and the per-chat "kept" file (in memory, as T3).
- **A message past a compaction** (T3 `ad068d7c9`): Send during the quiet compaction, or Send now/⇧⌘↩ during any compaction, puts the message first in the queue and stops the compaction (`ProviderCall::Interrupt`; one asked for but not started stops as it starts); the queue then goes on instead of coming back to the composer, and the divider reads "Compaction skipped to send your message" (muted). Before, a steer during a compaction was refused.
- **Timeline:** a running compaction owns the Working row at the end (its divider shows once it ends); "Context compaction stopped" / "failed" replace a stopped one's "Compacting".
- **Fakes:** `fake-claude` writes an hour-long cache entry per response, `CONTEXT=<tokens>` sets the context `get_context_usage` reports, `/compact` stops when interrupted; `fake-codex` has `CONTEXT=<tokens>` and an interruptible `thread/compact/start`.
- **Checks:** `cargo test -p chat_model` (`engine::tests_idle`, 6 scenarios; the timeline test; the old "steer into a compaction is refused" test now expects the skip), `cargo test -p chat_runtime --test idle_compaction` (both fakes end to end, the sweep given the time), `cargo test -p note_model chat_idle`. `NOTOLIBRA_CHAT_TEST=idlecompact` (`chat/check_idle_compact.rs`): 18 pass. Pictures: `native-chat-idle-<compacting|compacted|skipped|return|return-compacting|return-done>.png`. `=controls`' resume steps now check Compact before sending.

**October 28, 2026: the chat's state at the end of the timeline, after T3 Code `125b619`.** Requested by Macklin from the parity audit (§3, gap 15: "Move chat state to the timeline's end, approvals inline (T3's Oct 26 layout)"). Read at `125b619`: `bd3287b64` (`apps/web/src/components/chat/ThreadNow.tsx`, `ThreadActivityBanners.tsx`, `QueuedRunsControl.tsx`, `ChatView.tsx`'s `timelineFooter` and `scrollToEndSummary`, `MessagesTimeline.tsx`'s `TimelineListFooter`, `TimelineOverlays.tsx`' `ScrollToEndButton`, `useTimelineFollow.ts`, `ComposerBannerStack.tsx`, `docs/user/composer.md`), `7e713926c` (the background line's newest activity), `1f8530ec3` (`TimelinePendingApprovalRow.tsx`, `ComposerPendingApprovalActions.tsx`, `client-runtime/src/state/threadRequests.ts`' `FULL_ACCESS_OVERRIDE_QUESTION`). Behaviour only; nothing copied.
- **Moved to the timeline's end** (`app/src/chat/pane/status.rs`, the list's last row `Row::Foot`, so it scrolls and follows the tail with the timeline and costs one row): the background-work line (was a composer banner) and the queue (was the "Queued N" banner). The line reads "Running: npm test" or "Waiting on 1 subagent and 1 command" once the reply ended (the icon in the info colour then), with the newest progress an agent reported (T3 `7e713926c`; else each agent as a link to its chat), the time and Open for a lone agent, and Stop; hovering shows all of it. Queued messages are dashed bubbles where they will appear, with their images and files, "Queued", Send now (a steer, or past a compaction), Edit and ×; the drag handle stays (native's reordering, which T3 dropped); past three, "Show all N queued".
- **Scroll to end** names what waits there when it's out of view: "Scroll to end · Waiting on 1 subagent and 1 command · 2 queued" (T3's summary).
- **Kept above the composer:** what needs an answer or is a notice, as T3 keeps its banner stack: approvals, questions, a tab request, the rewind confirmation, /usage, the usage-limit banner, Cite's comment and errors.
- **Approvals stay on the composer** rather than on their timeline row (T3 `1f8530ec3`): native requests carry no step id to put them on (the runtimes would need to pass the tool call's id, in `claude.rs` and `codex.rs`), and one place for anything that needs an answer keeps them in view whatever the scroll. Taken from it: "Why am I being asked this?" under an approval in a Full access chat, explaining that the agent's own checks or ask rules still ask.
- **"Subagent waiting":** T3's line for a subagent's own question has no native case (agents' requests come to the parent chat as its approvals and questions, above the composer); waiting on agents is the background line's "Waiting on …".
- **Checks:** `NOTOLIBRA_CHAT_TEST=status` (`chat/check_status.rs`, the fake Claude's new `AWAY AGENT` background agent and `FAKE_CLAUDE_BACKGROUND_MS`, in the docked pane, about 400 px): 10 of 11 pass; the corner guard's 8×32 fill at the composer's top-right (README, `=1`) shows here too once the queue comes back to the composer. Updated: `=controls`' queue step ("queues the message at the timeline's end", and the foot shown); `row_kinds` leaves the foot out (`foot_shown`). Pictures: `native-chat-status-<waiting|scroll|queue|done>.png`.

**October 28, 2026: chats agents start, read, search and wait on, and scheduled chat runs, after T3 Code `125b619`.** Requested by Macklin from the parity audit ([research/chat-t3code-parity-audit.md](research/chat-t3code-parity-audit.md) §5, §9 gap 14). Read at `125b61954dbba5822a8108c8ca47a4846b4b4328`: `apps/server/src/mcp/toolkits/orchestrator/tools.ts`, `toolkits/thread/tools.ts`, `toolkits/project/tools.ts` (`t3_thread_launch`), `OrchestratorMcpService.ts` (`delegateTask`, `sendToThread`, `waitForThread`, `scheduleTask`, `loadScheduledTask`, the wait limits), `McpToolAccess.ts` (`startsThreads`), `delegatedTaskModes.ts` (`resolveRuntimeMode`), `threadAccess.ts`, `McpInvocationContext.ts` (`hiddenFromSubagents`), `McpHttpServer.ts` (delegation depth, analytics only), `orchestration-v2/Orchestrator.ts` (`completionWake`, `delegatedCompletionWakeDetail`, the steer-or-queue delivery), `Adapters/*AdapterV2.ts` (`supportsActiveSteering`, `activeSteeringInterruptsTools`), `packages/contracts/src/orchestratorMcp.ts`, `scheduledTask.ts`, `packages/provider-core/src/server/orchestrationInstructions.ts`, `apps/server/src/scheduledTasks/Schedule.ts`, `ScheduledTaskService.ts` (`runTask`, `runDueTasks`, `rescheduleMissedRun`), `apps/web/src/components/settings/ScheduledTasksSettings.tsx`, `chat/ThreadAutomationsPanel.tsx`, `chat/TimelineUserMessageRow.tsx`. Behaviour only; nothing copied.
- **Tools** (`app_tools/chats.rs`, category Chats, both providers): `start_chat` (T3's `delegate_task`/`t3_thread_launch`: `prompt`, `title`, `provider`, `model`, `effort`, `permissions`, `background` default true, `timeout_ms` when waiting), `send_to_chat` (`mode` auto/queue/steer), `read_chat` (the latest `limit` messages, default 20, at most 100, `max_chars` 4,000 per message, at most 50,000, `offset` to page), `search_chats` (the list's index, `chat_store::search`), `wait_for_chat` (10 minutes by default, at most 60; `timeout_ms: 0` is T3's `task_status`), `stop_chat` (T3's `task_cancel`), `schedule_chat` (create, or change with `schedule_id`), `manage_schedules` (list, run_now, pause, resume, delete; T3's list/delete/run-now merged into one, as T3 merged its queue tools). Answers name chats by id and `brain-chat:` link.
- **A started chat** is an ordinary chat in the list (not a D13 subagent chat): it keeps `delegatedFrom` (parent, record, depth, wake) in its meta, its row shows a corner mark ("Started by another chat's agent"), its details card's Lineage says "Started by". Its first message is the prompt after a one-line preface naming the parent and T3's rule (do the work yourself; start no chats unless asked). The parent keeps it among its agents (`Subagent` with `agent_type: "chat"`, `chat_model::delegation`), so D13's details card, the agent row on the `start_chat` call and the timeline-end line ("Waiting on Bed research", Open, Stop) show it, with the child's own provider mark. Unlike a provider's subagent, the parent's session ending leaves it running and deleting the parent keeps it.
- **Permissions and model** (T3's `resolveRuntimeMode`): model, effort and provider default to the user's new-chat model; permissions asked above the caller's are refused, the new-chat default above them is lowered to the caller's. `send_to_chat` refuses a chat running broader than the caller; Changing tools of this category are allowed in Ask first (like Tasks) because they can't escalate.
- **Limits.** T3 has none beyond 20 threads per `create_threads` and its instructions; ours: a chat may start chats two levels deep at most (`MAX_DEPTH`; the user's chat 0, its started chat 1, that one's 2, which can't start more), at most 6 running at once per chat (`MAX_RUNNING`), prompts ≤ 120,000 characters (T3).
- **Messaging other chats:** a chat the caller started takes follow-ups at once; any other chat only after the user allows it in a warning card on the caller's composer (`pane/delegates.rs`, Allow / Deny; Allow lasts for this run of the app). T3 lets any thread message any thread within its modes; asking is ours, as Macklin asked.
- **Completion wake** (`engine/delegation.rs`, `service/delegation.rs`): every change to a started chat is handed to the engine as `Command::Settle` after the command or pump that made it (the parent loaded from the store first if needed). The parent's record follows: Working, "Needs your approval/answer" (Waiting), or ended with the final reply. When a turn of the child ends, the parent is woken by T3's rules: if the child's end wakes (started in the background, or a wait that timed out — T3's wake-policy upgrade) or nobody waits for it (the parent isn't busy), and the parent's agent hasn't had that reply (a wait or `read_chat` delivers it). The notice is T3's text, our wording: "The chat you started, “Title” (chat id, brain-chat:id), ended [completed]:" and the final reply within 16,000 bytes (else "read it with read_chat"). An idle parent gets it as a new turn; a running Codex parent has it steered in (T3: Codex steers without interrupting tools); a running Claude parent, or one compacting, has it queued. Its id `wake:<child>:<turn>` makes a second delivery a no-op. The parent's own Stop stops the chats it waits on in a tool call (not background ones, D13); `stop_chat` and the card's Stop mark the stopped turn delivered, so they wake nobody; a chat the user stops still wakes its parent ("[stopped]"). A started chat whose end wakes its parent doesn't notify "Reply finished" itself; its approvals and failures do, and its approvals show in the list's Approval as any chat's.
- **Scheduled runs** (`chat_model::schedules`, `chat_store::schedules` → `<chat store>/chats/<vault>/schedules.json`, `service/schedules.rs`, `chat/schedules_dialog.rs`): every N minutes (at least 1) or at a local HH:MM on chosen weekdays (none: daily). T3's third kind, a webhook, is left out: nothing here can receive a request. A run goes into a new chat each time (created with the schedule's provider, model, effort and permissions, titled by the schedule, marked `scheduled`) or into one chat (queued behind its reply, T3's `mode: "queue"`, with the chat's own model; marked too). The message id `schedule:<id>:<due time>` is T3's fire key: never sent twice. Success means sent, not finished (T3).
  - **Clock:** runs fire only while the app is open, on the usage-limit clock (`chat/limits.rs`; `sweep_limits` also sweeps schedules, sleeping until the sooner of the next reset and the next run, at most 5 s); a workspace opening starts the vault's hub when a schedule is on, even with no chat pane.
  - **Catch-up (T3's `runDueTasks` exactly):** a due interval run, however late, runs once and its next run counts from then; a time-of-day run more than 10 minutes late (`MISSED_FIXED_TIME_GRACE_MS`) is skipped to its next time (status "Missed while closed"). Editing a schedule's title, prompt or model keeps its next run; turning it on or changing its times recounts from now (T3's `isSameSchedule`).
  - **Usage limits:** a run whose provider is at its limit (the engine's live account limits, `limits::Level::Reached`, or the bound chat's own stop) moves its next run to the reset (the full window's, else the soonest; 15 minutes when unknown), status "Waiting for the usage limit", and runs then; Run now says why it waits.
  - **Agents:** `schedule_chat` creates without asking the user (T3's `schedule_task` doesn't either); runs default into the calling chat (T3's `bindToCurrentThread`) at the caller's permissions or lower; an agent may change, run or delete only schedules whose runs (and bound chat) are no broader than its chat's (T3's `loadScheduledTask`).
  - **UI** (decision): T3 lists every task in Settings → Scheduled tasks and a thread's own in its details panel ("Automations"). Here the list is a dialog from a clock in the chat list's header beside New chat ("Scheduled chats"): schedules start and feed chats, and Settings → Chat is a column of single rows (and another change was under way there). Each row: name, when ("Weekdays at 09:00"), where, next and last run with its outcome and any error, Open “<the run's chat>”, a switch, Run now, Edit, Delete. The form: Name, Prompt, When (At a time with day toggles / Every interval in minutes), Runs in (a new chat each run / the chat it was opened from), Model (Settings' new-chat choices), Permissions, Enabled. A chat's own schedules appear in its details card under Schedules (switch, Run now); a run's chat carries a clock mark in the list (tooltip "Scheduled: “name”"). Notifications follow Settings → Chat, as any chat's.
- **Per-turn cost** (D14; measured by `app_tools::chats::tests::the_chat_tools_cost_little_per_turn`): the catalogue's tool specs are now 53.2 KB of JSON (D14's ~24 KB was measured before the browser and terminal tools grew); these eight add 5.4 KB to Claude's `tools/list` and 3.6 KB to Codex's `dynamicTools`, where `schedule_chat` and `manage_schedules` are `deferLoading` (Codex's tool search loads them; codex-cli 0.164.0's `DynamicToolFunctionSpec` has `deferLoading`; `ToolSpec::defer`), plus a 774-byte Chats paragraph in the instructions. First use of D14's deferral lever.
- **Checks:** `cargo test -p chat_model` (`delegation`, `schedules`, `engine::tests_delegation`: wake once into an idle parent, steer into Codex / queue behind Claude, no wake while waited then wake after, approvals on the record, Stop only waited chats, delete keeps them; 110 pass), `cargo test -p chat_store schedules`, `cargo test -p chat_runtime --test schedules` (fakes: a due run, catch-up both ways, a bound run, a deferred run at a `LIMITHIT` then run at its reset, a restart keeping schedules; a started chat waking its parent loaded from the store). Hidden: `NOTOLIBRA_CHAT_TEST=delegate` (`chat/check_delegate.rs`) 23 pass: the fake Codex calling `start_chat` from its prompt, the wake, permissions and depth refusals, read/search/wait, a waited chat timing out then waking, stop_chat, an approval ending a wait, send_to_chat to its own chat and through the Allow and Deny card by real clicks. `=schedules` (`chat/check_schedules.rs`) 13 of 14: the list's clock and the form by real clicks and typing, a due run with its notification, catch-up, Run now, the deferral, the agent's tools, the details card; the 14th is the corner guard flagging the usage-limit banner stacked on the composer while the chat list's drawer had been open (the limits UI; `=limits` alone passes). Pictures: `native-chat-delegate-<details|details-done|ask|child|list>.png`, `native-chat-schedules-details.png`, `native-chat-window-schedules-<form|list|deferred>.png`.
- **Not done:** the wake shows as a message from you (T3 also sends it as a user turn, but marks it); a scheduled run's message has no "Open schedule" link (T3's "Open automation"); `start_chat` can't attach files; Claude's MCP tools aren't deferred by us (Claude Code defers MCP tools itself past its threshold); asks to message other chats don't survive a restart; webhooks.

**October 28, 2026 (evening): the chat checks green again.** Three failures left after the day's work, and one found while running everything; each traced to its cause (details and counts: native/README.md, Chat → Results).
- **A sent draft came back** (`=restore`, the send step, about 5 runs in 6). Product bug: the composer notifies its pane on every cursor blink (530 ms, `NoteEditor::pause_blink`), and each notification re-marked the unchanged draft as changed, so every chat pane rewrote `chat-drafts.json` (and listed its images folder) about once a second, forever. A pane still alive after another took over its chat therefore wrote its old draft and picture back after the send. What kept the old pane alive was the check, not the app: it held the pane's `Entity` across its simulated restart; released, the pane drops at once (no hub, timer or subscription holds it; `unload`'s registry is weak). Fixed in `chat/pane/drafts.rs`: the pane remembers each draft as it last wrote or read it and writes only a change. The check now takes the pane by value and lets go of it at the restart, asserts it is gone, and asserts a focused, idle composer leaves `chat-drafts.json` alone for 1.5 s (fails with the old comparison).
- **The corner guard's 8×32 fill at the composer's top-right** (`=status`, `=schedules`, and the older intermittent `=1` one). Not the usage-limit banner stacked on the composer: the composer editor's scrollbar thumb (8 px wide, 32 px at least, 2 px below the editor's top), inside the composer's 16 px corner. It showed whenever the text grew before the composer did: the pane sizes the composer from `content_height()` when it renders, the editor lays out new text afterwards (the queue handed back, a draft loaded), and nothing redrew the pane until the next blink, so for up to half a second the composer drew the text scrolled with a thumb; a composer at its 240 px cap puts a thumb there too. Fixed in the editor (`editor/view.rs`, `view/incremental.rs`): a compact editor's scrollbar track stays within its padding (`thumb_track`), and a compact editor whose content height changed in layout notifies its host, which grows on the next frame.
- **The details card's Background section** (`=claude`, once in three runs): a box with a top border whose square foot reached into the card's 18 px rounded corners; now a rule and the section, as its Schedules section already was (`chat/pane/agents.rs`).
- **`=all`'s "the note opens as a kept tab behind the chat"** failed every run: a check precondition, not the product. In `=all` the web and book steps run first and, once the book's tabs close, leave their browser tab active; the step assumed the chat was. The step now brings the chat forward first; the note still opens behind it.
- Removed three unused methods added today (`ChatFindBar::query`, `SchedulesDialog::form_open` and `error`) so today's code builds without warnings.

**November 4, 2026: the chat runtime after T3 Code `67eebaca2`.** From the engine audit ([research/chat-t3code-parity-2026-11/engine.md](research/chat-t3code-parity-2026-11/engine.md), §5: every P0 and P1 item and the small P2 ones). T3 read at upstream `67eebaca2`, the commits named below; behaviour only, our own Rust.
- **Stop always ends the reply** (T3 `6b1245cce`, `5f2c27e70`, `7195b6995`). Stop used to only ask the agent; if it never ended its turn (an interrupt lost or ignored, a turn that had already ended unseen) the chat stayed Working until the app quit. Now Stop also starts a 10-second deadline (`STOP_DEADLINE_MS`, an `Effect::Timer` the service runs on a thread of its own). If the reply you stopped is still running then, the chat ends it as stopped, ends its session (its process group is stopped), says so in a notice ("… didn't stop within 10 seconds, so its session was ended"), and the next message starts a fresh session that resumes the conversation. A reply that ended in time, or a new message sent after it, is left alone; a stop before the turn even started ends too, and the old session's late answer is ignored. Claude's `interrupt` request now waits 10 s, not 60, so the session's other calls aren't held behind it.
- **Requests outlive the reply that was running** (T3 `b7e802bde`, `e2bb9e63e`). A reply's end no longer wipes every card: a background agent's or a subagent's request still waits on you and keeps its card. The drivers settle what they end: Codex when it sends `serverRequest/resolved` or the request's own turn completes, Claude with `control_cancel_request` and Stop as before.
- **Codex settling a request itself** (T3 `13c7de296`). `serverRequest/resolved` removes the card and frees the request's place. Before, each request Codex settled by itself (a turn that ended, Auto's reviewer, a subagent's turn) kept one of the 32 places for good, and after 32 every approval and app tool call was refused. The places are now kept by request id, so answering or releasing one twice never frees another's.
- **No agent outlives the app** (T3 `5ffe04593`, `1aa717967`). Every agent CLI (sessions, probes, titles) starts under a small watchdog: a shell starts a watcher that waits on a pipe only the app holds, then becomes the CLI. When the app quits or crashes, the pipe closes and the watcher stops the whole group (TERM, then KILL 5 s later). Quitting also stops every session's group at once (`process::stop_all`, at most 1 s), because the app can exit before the session threads get to it, and Claude goes on with its turn after its input closes. Stopping a process now always signals its group, so background shells and MCP servers it left behind stop too.
- **Background work keeps its session** (T3 `6049196c5`, `9acb76929`). A chat with background commands or agents running is no longer counted as idle by the 3-session cap, and an effort, fast-mode or thinking change (or Claude's auto-compact size) no longer restarts its session; the new flags apply once the work is done. When a session is ended with work still running, the chat's record marks those agents stopped instead of Running forever.
- **A dead or failed session leaves nothing waiting.** A reply that fails, or a session that exits, clears its cards and any compaction it had asked for; a queue waiting behind a compaction that never started now goes out. A call cancelled because its session went away is handled by kind: a send fails the chat instead of leaving it Starting, a steer goes back to the front of the queue, a compaction stops counting as under way, a rewind says it didn't happen.
- **No orphaned turns.** When Claude has just started a reply by itself (a wake run) as you press Send, your message joins that run instead of replacing it (it is answered right after it). And when a turn ends, an older one still marked running ends with it as stopped, so the chat can't stay Working.
- **Reading the agents' output.** A JSON line with half an emoji (a lone `\ud83d` escape, from Claude Code cutting a string by UTF-16 units) is repaired to U+FFFD and read, instead of the whole line being dropped (a lost tool result, task end or turn end). A line over 128 MB is skipped (T3's limit). stderr is read lossily to its end, so a byte that isn't UTF-8 no longer stops the reading and leaves the CLI blocked on a full pipe.
- **The journal after a crash.** On load, the store remembers how much of the journal stands; the next write cuts what follows (a torn last line, or a whole stale journal left by a crash between a snapshot and its fresh journal) before appending. Before, new lines went after the torn fragment or the stale header and were all lost at the next load.
- **Host Claude session variables** (T3 `47f2c8d29`): `CLAUDECODE`, `CLAUDE_CODE_SESSION_ID` and the rest of T3's list are removed from every agent's environment, so a dev build started from a Claude Code terminal doesn't make each chat's `claude` part of that session.
- **An app tool always answers.** A `ToolReply` dropped without an answer now answers "The tool stopped without answering.", so the agent's call can't wait forever.
- **Notices.** Codex's `warning`, `guardianWarning`, `configWarning`, `deprecationNotice` and `model/rerouted` show as notices; so do Claude's `model_refusal_fallback` and non-info `informational` messages; Claude's `api_retry` shows as "Retrying: Overloaded (attempt 1 of 10) in 2 s". A retry notice now belongs to its turn and ends with it (Codex's stayed "Retrying" forever).
- **Smaller fixes.** Resume at reset no longer sends "Continue where you left off." more than 24 hours after the reset (T3 `63b0e3d82`); a snoozed chat still wakes. A `turn/start` answered with a turn that had already ended (T3 `54d0a161b`) fails the message instead of leaving the chat Starting. Turns carry the message id as Codex's `clientUserMessageId` (Codex 0.166 and later). The Codex driver keeps only file-change items, for its approvals, and drops them as each turn ends. A chat that can't be saved (a full disk) says so once.
- **Not done here:** the Force stop button (the deadline makes it rarely needed), a live smoke run to move Claude's `TESTED` past 2.1.302 (it needs the real CLI against a model), and the larger P2 items (live plan, goals, questions surviving a restart, image items, Codex's "active writer" and archived threads, hook stop reasons).
- **Checks:** `cargo test -p chat_model` (`engine/tests_runtime.rs`: the deadline, requests outliving a reply, dead sessions, cancelled calls, background work through the cap and restarts, orphaned turns, the retry notice, an ended turn, the client id, an overdue resume); `cargo test -p chat_store` (a torn line and a stale journal); `cargo test -p chat_runtime` (unit tests for the watchdog, `stop_all`, the environment, stderr, surrogates and long lines, `ToolReply`; `tests/runtime_fixes.rs` against the fakes' new `IGNORE STOP`, `RESOLVE ITSELF=<n>`, `WARN ME`, `RETRY ONCE`, `SURROGATE`, `NOISY STDERR`, `API RETRY`, `REFUSAL` and `OUTLIVE`).

**November 4, 2026 (later): more of the chat runtime after T3 Code `67eebaca2`.** The engine audit's remaining small items and three larger ones ([research/chat-t3code-parity-2026-11/engine.md](research/chat-t3code-parity-2026-11/engine.md) §5). Behaviour only, our own Rust.
- **Questions survive a restart** (T3 `867112cda`). A question an agent asks (Codex's `requestUserInput`, Claude's AskUserQuestion) is stored with its chat (`meta.extra.pendingQuestions`, `chat_model::questions`). If the agent's request is gone (the app quit, or the session ended or failed) the card stays or comes back, and answering it sends your answers as the next message, each question on a line and its answer under it, with the id `async-answer:<request>`, as T3's message answers do; dismissing it just removes it. Questions with a secret answer aren't stored. Approvals aren't kept: T3 cancels those with their lost request too, and so do we.
- **Codex's writer lock** (T3 `a445272c7`). Codex lets one app server write a thread at a time. A new session of a chat now waits (up to 6 s) for the chat's previous session to end before it resumes the thread, so a restart (Stop's deadline, a rewind, a provider change) no longer races its own old process. If another client holds the thread, the chat says so in T3's words ("This conversation is open in another Codex client, …").
- **Archived Codex threads** (T3 `9c8942480`, `ba962f2d2`). A thread archived in another client is unarchived (`thread/unarchive`) and the resume or fork tried again, instead of failing the chat.
- **A hook's stop says why** (T3 `9b7208832`). When a Codex hook stops a turn (`hook/completed` with `run.status: "stopped"`), the stopped turn carries the hook's reason and a notice shows it ("Stopped by the stop hook (user): …").
- **The task list as a row** (T3's `todo_list` row, `session-logic.ts`). Codex's `turn/plan/updated` is one work-log row per turn, updated live, titled like T3's "Tasks 1/2 · Write the summary" and opening to the checklist (with Codex's explanation). Claude's TodoWrite rows get the same title, the step under way named as Claude puts it ("Writing the summary"). They use the existing Plan row, so nothing new is drawn (`chat_model::plan`).
- **Generated images** (Codex 0.166's `imageGeneration` item): a row "Generated fox.png" with the saved file as a chip and the prompt Codex used; a failed one says so. The picture isn't drawn inline.
- **A late Codex subagent wakes its chat** (T3 `11adcb0e2`). When one of a Codex chat's own subagents finishes after the reply that started it ended, Codex doesn't wake the parent; the chat now sends its result as a message ("Subagent completed: Darwin (id) … Result: …"), once. Not after you stopped the reply, not for an agent's agents, and not while a reply runs.
- **MCP servers that fail to start**: Codex's `mcpServer/startupStatus/updated` with `failed` shows a notice naming the server and why ("it needs you to sign in again").
- **Not done:** `thread/closed` (T3 ends the background terminals' command rows Codex leaves running): our engine already ends a turn's running rows when the turn ends, so none are left running. Goals (`/goal`) and the Force stop button are still left.
- **Checks:** `cargo test -p chat_model` (`engine/tests_runtime.rs`: a question across a restart and answered by message, a dead session keeping its question and not its approval, a late agent's wake and none after Stop; `plan` and `questions` unit tests); `cargo test -p chat_runtime` (TodoWrite's row; `tests/runtime_fixes.rs` with the fake Codex's writer lock (`FAKE_CODEX_LOCKS`, `SLOW EXIT`), an archived thread, `HOOK STOP`, `PLAN`, `IMAGE GEN`, `LATE AGENT`, the failed MCP server, and a question answered after a service restart).

**November 4, 2026 (evening): goals, the Usage page and the rest of the parity list.** The engine audit's remaining items and the features audit's P2 21, 23, 24, 33 and 35 ([research/chat-t3code-parity-2026-11](research/chat-t3code-parity-2026-11/)). T3 Code read at upstream `67eebaca2`; behaviour only, our own Rust.
- **Claude Code 2.1.318.** The live smoke test (`tests/live_claude.rs`, initialize only, no model call) passes against the installed 2.1.318, and every launch flag and control subtype the driver uses is in its binary, so `TESTED` is now 2.1.318 (the fake reports it too). Codex 0.166.0 passes `installed_codex`.
- **Goals** (`/goal`, Codex only; T3's `parseGoalCommand`, `runGoalCommand`, `presentProviderGoal`; `chat_model::goals`). `/goal <what done means>` is sent as a message and starts the goal's first turn with the chat's settings ("Start working toward this goal: …", as T3 words it, so the model doesn't echo a bare objective): the goal is set paused, the turn starts, then the goal is made active, so Codex can't start a turn of its own first. `/goal` shows it (a notice), `/goal pause`, `/goal resume` and `/goal clear` do what they say; only setting and resuming are messages. Codex's `thread/goal/updated` and `cleared` keep the chat's goal, and a resumed thread's goal is read when its session starts. At the timeline's end a line shows it as T3 does ("Pursuing goal · 12k tokens · 4m", the objective), with Resume while it is paused and the chat idle, and Clear (`pane/goal.rs`). `/goal` is in the slash menu for Codex chats; Claude chats keep `/goal` as Claude's own command.
- **Auto-review rows.** Codex's reviewer in Auto (`item/autoApprovalReview/started` and `completed`) shows each decision as a work row: "Auto-review approved `ls Ideas`", "Auto-review denied network access to example.com", with its risk and reason. T3 doesn't show these at `67eebaca2`; the rows are ours.
- **Capacity** (T3 `740de0e64`). A turn Codex ends because the model is at capacity (`serverOverloaded`) is continued with empty input after 2 s, 4 s, … (30 s at most), up to 5 times, shown as the same turn with a "Retrying: … (attempt 1 of 5) in 2 s" notice; Stop while it waits ends the turn.
- **Generated images in the reply.** A picture Codex made (`imageGeneration`) is copied into the chat's image folder and shown in the reply as reply pictures are; like a visual, it stays in view when its turn folds.
- **Force stop:** not added. T3 shows Force stop when an agent ignores Stop; here the chat ends such a reply itself 10 s after Stop (the earlier entry today), so the button would have nothing to do.
- **Restart agent session** (features P2 33). The palette's "Restart the agent's session" (`chat::RestartSession`) and the details card's Session section end the chat's session (refused while it replies), so the next message starts one with MCP servers as they are now; a Claude chat starts again at once in the background.
- **Run once** (features P2 21). Scheduled chats' form has a third kind, Once, a date and a time: "Once on Nov 6, 2026 at 08:15". It runs then, or when the app opens if it was closed then, and never again.
- **Notifications** (features P2 35). Settings → Chat, "When a chat needs me": Notification and sound (the default), Notification, Sound or Off (`chatNotifyMode`; a file with `chatNotify: false` reads as Off). The Dock icon's badge counts the chats waiting for you (an approval or a question), across vaults (`app_core::dock`).
- **The Usage page** (features P2 24). First counted each finished reply (tokens by day and by chat); replaced November 5, 2026 by T3's page read from the CLIs' transcripts, with costs: see The Usage page, completed.
- **Not done:** side chats (P2 22) and the rest of the features list's P2 items, which weren't in this wave; the agents' schedule tools don't make Once schedules yet.
- **Checks:** `cargo test -p chat_model` (goals, the engine's goal commands and restart, usage by day and chat, a picture out of the fold, run once); `cargo test -p chat_runtime` (`tests/runtime_fixes.rs`: goals through the fake Codex's `thread/goal/*`, `AUTO REVIEW`, `AT CAPACITY=1`, `IMAGE GEN`'s picture copied, Restart session, the usage report); `NOTOLIBRA_CHAT_TEST=runtime` (new) and `=schedules`.

**November 5, 2026: a final pass over steering and Stop.** With Steer the default follow-up, an adversarial pass over the merged runtime ([research/chat-t3code-parity-2026-11/engine.md](research/chat-t3code-parity-2026-11/engine.md) §6, with each earlier finding's status). T3 at `67eebaca2`; behaviour only.
- **A steer the reply missed after Stop waits.** If you press Stop while a steer is on its way and the reply ends (or Stop's deadline ends the session) before taking it, the message goes back to the composer with the rest of the queue instead of going out as a new message. Without a Stop it still goes out next, as before; one the agent refuses waits in the queue for the reply to end.
- **Claude's turn for an unread steer is stopped.** Claude answers a steer it hadn't read as a turn of its own after the stopped reply; that turn is now stopped as it starts.
- **Stop while a reply is starting** is sent again once the turn has its id (T3 `6d12bb1e9`): the first one may reach the agent before the turn does.
- **Each reply stopped gets its own deadline.** A reply stopped within 10 s of an earlier stop had none and could stay Working.
- **Stop on a Codex goal at work pauses the goal** (T3 `cc0b86ddf`), so Codex doesn't start its next goal turn by itself.
- **A held queue lets go of what nobody reviews** (T3 `8ab098a4a`): after a Stop, an agent's wake, a scheduled run, a limit's resume or an answer sent by message waits only until a reply completes, then goes; your own queued messages stay for you.
- **Smaller:** a failed call says what it was for ("Couldn’t stop the reply: …"); a session that exited is let go by the service at once; a request that timed out drops its waiter.
- **Checks:** `cargo test -p chat_model` (`engine/tests_runtime.rs`: a missed steer with and without Stop, a refused steer, a steer during a compaction, Stop while starting, a failed Stop's message, an exit's retire, a held queue's unattended messages, a question cleared by Stop's deadline, two stops in a row); `tests/runtime_fixes.rs` (fake Claude's `HOLD STEER`, Stop during a capacity continuation, Stop on a goal at work).

## Visuals in replies

November 1, 2026. Macklin: "T3Code has inline HTML rendering as a feature and the agents use it. I also want to support that in our chat applet." Read at T3 Code `d897d3f3f00f2cb534c813e637154d39c8d1cff6` (the reference checkout was moved to it that day): `apps/server/src/mcp/toolkits/html/tools.ts` and `handlers.ts`, `apps/server/src/htmlRender/HtmlRender.ts`, `packages/shared/src/htmlRender.ts`, `apps/web/src/components/chat/HtmlRenderFrame.tsx`, `MessagesTimeline.logic.ts` (the `html-render` row), `TimelineAssistantRows.tsx`, and the visuals paragraph of `packages/provider-core/src/server/orchestrationInstructions.ts`. Behaviour only; nothing copied.

**Decision: drawn natively, not by a browser.** T3 serves the page in a sandboxed iframe. Offered a Chromium path (`web_view.rs`, as notebooks' outputs), a native path, or both, Macklin chose native only: "we can support the same functionality of various tools like plotly ourselves, and have our app use our own library of tools for HTML we build up — and it will be about self-consistent as a result". So a visual is content in the explainer format ([Learn: the explainer format](learn-explainer-format.md)) and Learn's own view draws it, figures included, in the app's theme. And, the same day: agent-facing APIs mimic what agents already write (AGENTS.md → Tools for agents), so charts take Plotly's `f.plot(data, layout)` and Chart.js's `f.chart(config)` (the format's Charts section), and a visual may be given as a whole HTML document, as agents write one for T3.

- **Tools** (`app_tools/visuals.rs`, category App, so Chat's and Learn's chats both have them): `visual_format` (Reads) gives the format's reference (the format doc from Text and layout to Checking, compiled in, with what differs in a chat); `html_preview` (Reads) draws the visual as its row will, in a window never shown, at the reply column's 676 pt (`width` to change it), and answers with the picture, its height, each figure program's controls, handles and readout or the error it stopped with, and the format's problems; `html_render` (Shows) checks the page, refuses one with problems (naming them and `visual_format`), keeps it at `<chat images>/visuals/<id>.html` (removed with the chat) and answers with a marker, `<notolibra-visual id="…"/>`, first, then T3's advice not to restate it. Its work-log title is "Showed <title>".
- **The page** (`learn::explainer::visual::page_with_notes`): the content, or a whole document's body and `<title>`, behind the format's four head lines; an inline `<svg>` becomes a figure program first (`learn::explainer::svg`, the format's Inline SVG), and what it had that isn't drawn is listed by `html_preview`. In a chat there's no lesson, so `components.js` isn't loaded (a component goes in the visual's page script), and checklists and stopwatches keep nothing.
- **The timeline** (`chat_model::visuals`, `timeline::Entry::Visual`): a finished app-tool step whose output carries the marker adds a visual entry after it, which a fold never hides, as T3 keeps `html-render` rows out of folds; it sits where the call was made, above the reply. Its row (`Row::Visual`, `chat/pane/visuals.rs`) holds a Learn pane in inline mode (`learn/explainer/inline.rs`): only the page's blocks across the column, no bar, outline, foot or scroll of its own, prose at 15 pt; it reads no lessons and isn't one of the Learn panes the tutor's context reads (`LearnPane::bare`), and saves nothing. It is made when the row is first drawn and kept while the chat is open, so figures keep their state as the chat scrolls; a changed height re-measures the row (`VisualResized`); links open as a reply's do. Selecting and copying text work as in an explainer.
- **The instructions** (the App paragraph, after T3's): chart data with a trend or comparison, and show any visual asked for, or one that makes an explanation clearer: `visual_format` once, `html_preview`, then `html_render`; an image to keep elsewhere is a PNG file, never `html_render`.
- **The tutor** (`learn/prompts/src/tutor.md`, "Visual grounding in your replies"): the html-explainer skill's constant visual grounding, quoted, applied to the chat: animate what unfolds, let the learner move what is a relation, chart data, a visual every two or three messages of explanation and with any dense one, one idea each, in the lesson's colours, and never a quiz answer.
- **Fixed on the way:** the app quit whenever any window closed (`main.rs`'s `on_window_closed`), so closing a window never shown (this preview's, or a Learn agent's view after ten idle minutes) quit the app. Such windows are now marked (`agent::closed_hidden`) and their closing is ignored.
- **Not adopted from T3:** a full-screen button, height measured by a client (a native row measures itself), local images inlined as data URLs (the format's `img` reads the vault), the theme sent into a frame (the theme draws it directly), and arbitrary HTML, CSS and JavaScript (outside the format; `<style>` and `style` are refused with the reason).
- **The library reviewed, the same day** (Macklin: "examine the rest of our HTML-subset component library, if we need a wide refactor then we should get that out of the way"). No wide refactor: Learn's 14 real explainers showed almost no format errors, heavy use of the components (`f.text` 289 calls, `f.graph` 36), and page helpers that are presets on `f.graph`, not workarounds. Added what a general agent reaches for by reflex: Mermaid (`pre.mermaid`), inline SVG in chat visuals, and `f.graph` edges as `{ source, target }`; and the format doc's "What each part mimics" table, which opens `visual_format`'s reference, with the tools' descriptions naming the same APIs (Macklin: the mimicked API must be documented "very clearly" where the agent will find it).
- **Checks:** `NOTOLIBRA_CHAT_TEST=visuals` (`chat/check_visuals.rs`), with the fake Codex calling the real tools (its `TOOL` calls now get their own item when a tool is called twice in a turn): 14 pass, the visual holding a Plotly-shaped chart, a slider figure, an inline SVG, a Mermaid flowchart and a graph with d3-style edges. `cargo test -p chat_model` (`visuals`, the timeline's fold case), `cargo test -p learn` (`visual`, `check`).


## Images and files in conversation notes

November 1, 2026. Macklin: "chats are persisted as notes, but attachments and images don't get linked/embedded in those saved notes. We should make sure we can view all the images from the associated note." Before, a note said "*Attached an image: shot.png*" while the image stayed in the app's chat store, outside the vault, where no note can show it.

- **Copied into the vault as the note is written** (`chat_store::notes::place_assets`): your sent images, the files you attached (up to 100 MB each), and the pictures the app tools saved for a reply (`![alt](</…/images/<chat>/x.png>)`) go to Obsidian's attachment folder for the note (`attachmentFolderPath`, `vault_ops::settings::attachment_folder`, the same rule pasting and drawings use), under their own names. A file there with the same bytes is reused, so writing a note again copies nothing twice; another file with the same name gets " 2".
- **In the note** (`chat_model::note::conversation_turns_with`, `NoteAssets`): images as `![[path]]` embeds in place of the "Attached an image" line, files as `- [[path]]` links under their summary line, a reply's picture as an embed of its copy. Folders attached keep their summary only. An image that couldn't be copied is still named.
- **Notes written before** (`notes::backfill_note`): once per chat store, on the store's writing thread (`Job::BackfillNotes`, marker `note-assets-v1` in the store's folder), each note's "Attached an image" lines become embeds and its file summaries gain links, matching your nth message to the note's nth `## You` heading as a rewind's cut does; revision-checked.
- **Not in notes:** visuals (`html_render`) aren't images; the note keeps the reply's text around them.
- **Checks:** `cargo test -p chat_store` (embedding, linking and reuse with a `./attachments` setting; the backfill and its second run doing nothing); `NOTOLIBRA_CHAT_TEST=attachments`: 20 pass, the note embedding the sent picture and linking the files, with the copies in the vault.

## A link's right-click menu

November 1, 2026. Macklin: "For all the references in chat that the agent might do … I want to be able to right-click them and then reveal in Finder or reveal in files, the in-app files app, and any other useful sort of actions like that." Until then a reply's link offered only Reveal in Files and Reveal in Finder, and none for web addresses; a step's file chip the same.

- **One menu for every link** (`file_actions::link_rows`, `LinkAction`), in replies, on work-log and changed-file chips, and in notes (October 25's rule: chat and notes handle links the same way). For a file or note: Open, Open beside, Open in new tab; Reveal in Files, Reveal in Finder, Open with default app; Copy path (its full path on disk), Copy link (as written). For a web address: Open (a new tab of the app's browser from a chat), Open in new tab, Open in default browser, Copy link. A chat or `mailto:` link: Open, Copy link. A reply's menu keeps Copy for a selection below them.
- **Agents' references** (`chat::links::agent_target`): Codex and Claude cite files by absolute path, often with a line (`/repo/src/main.rs:42`, `#L10-L20`). A click and the menu now read them as the vault's links do: the line suffix dropped, a path inside the vault made vault-relative, one outside it a `file://` address (it opens with the system and reveals in Finder; Files says it's outside the vault). Before, such links resolved against the vault's root and failed.
- **Where it's handled:** `PaneWorkspace::link_action` (notes, and chats after `agent_target`), resolving a link to its file as following it would (`with_link_path`, shared with `reveal_link`).
- **Not yet:** jumping to the cited line when a code file opens (the line is dropped); references an agent writes in inline code without a link aren't links.
- **Checks:** `NOTOLIBRA_CHAT_TEST=files` 18 pass: a reply link's menu, through real right-clicks and keys, reveals its note in Files and in Finder, copies its full path, and opens it. Unit tests: `agent_references_read_as_vault_links`, `file_actions`.

## Back and forward between chats (November 3, 2026)

A chat pane remembers the chats it showed: ⌘[ ⌘] off the composer, and in Vim mode `H` `L` and ⌃O ⌃I in the timeline, go back and forward through them (`ChatHistory` in `chat/pane/timeline_keys.rs`). The Learn tutor and every embedded chat have it, being the same `ChatPane`. See [keymaps.md → The third pass](keymaps.md#the-third-pass).

## The chat's look against T3 Code (November 4, 2026)

The first wave of the visual audit ([research/chat-t3code-parity-2026-11/visuals.md](research/chat-t3code-parity-2026-11/visuals.md), against T3 Code at upstream `67eebaca2`): its P0 items 1–8 and P1 items 9–11, 16–19 and 21–23. Behaviour is unchanged; another branch changes that. The Learn tutor shows the same, being the same `ChatPane`.

- **One lane.** The timeline, the composer, the foot and the banners share one column, at most 736 px (T3's `--chat-content-max-width: 46rem`), 12 px from the pane's edges under 640 px and 48 px from there. Before, text was 680 px wide with 20 px gutters and the composer 720 px with 16, so the composer stood wider than the text above it.
- **Composer.** Raised rather than sunken: the surface a step above the page, a faint edge (the text colour at 6 %, 14 % while focused, never an accent tint), a lit top rim and a dark contact line. Text inset 16 px. The model, effort, permission and attach triggers are `ui::ComposerControl`s (28 px, 14 px medium; 24 px and 12 px in panes under 480 px, the model and permission as icons alone under 400 px), with the button's hover, pressed, focus and disabled states.
- **Send and Stop.** 32 px circles. Send is the primary colour with a lit rim and a dark contact line (T3's coloured shadow is a glow, so it isn't copied), lighter under the pointer, pushed in when pressed; with nothing to send it is a neutral 12 % fill with a muted arrow, not a faded primary. While a reply runs it shows a queue icon (`list-plus`) and "Queue: sends when Codex finishes this reply"; what it does comes from `ChatPane::send_action` (`Send`, `Queue`, `Steer`), so a steer-or-queue setting changes the icon and tooltip in one place. Stop is the danger colour with a white square and "Stop ⌘.".
- **Floating material.** The model picker, the traits and permissions menu (now `ui::MenuRow`s with group labels) and the `@` `$` `/` drawer use the floating fill, edge and dark depth (the drawer without a drop shadow, which fell across the composer it sits on).
- **Replies' Markdown.** A chat message is a `MessageDoc::chat`, laid out with `Metrics::chat`; notes' Reading view is unchanged. Blocks 10 px apart (T3's 0.65 rem), headings 20 / 18 / 16 / 14 px at line height 1.3 with 20 px above and 8 below (h5 and h6 were smaller than the text), h6 muted. Code is 13 px at 18.
- **Code blocks** are one rounded box (8 px corners, the text colour at 6 %), drawn a line at a time so a block split over two list rows still joins, with 14 px insets. Their opening fence is a 36 px header: the fence's language in mono 11 px at 72 %, then Wrap and Copy, always shown. A streamed line fades in over 600 ms while a reply is written (T3's stream fade), asking for frames only while one fades.
- **Tables** in replies: body-sized text, rules under the header and each row only (the border at 60 %), no header fill, the first column flush with the text, cells 7 px above and below; Copy under the table at its right.
- **Work log.** Rows at T3's metrics: at least 24 px, 14 px text, a 24 px icon slot with 16 px icons, 6 px gaps, a chevron slot always kept, a half-strength hover only on rows that open. A failed or declined step has a faded red icon and a ✕ (the word in its tooltip). Icons by what the step did (`chat_model::timeline::step_class`): reads an eye, edits a pen, commands a terminal, web searches a globe, code searches a magnifier, other tools a hammer. A finished group of two or more steps is one row that says what it did, "Read 2 files and ran 2 commands" (`summarize_steps`, a port of T3's `summarizeToolGroup`; at most two kinds, the rest "performed N other actions"; thinking alone "Thought (×3)"), opening to its steps. A live group keeps its last four steps.
- **Motion.** A running step's icon is a `ui::Spinner` and its title sweeps with `ui::Shimmer` (it was a static loader icon that read as frozen); "Compacting for 12s" and a running compaction's divider sweep too. A "Thinking" row with a brain shows at the end while the agent works with nothing else to show. A finished thought's row shows its first line. "Working for" and fold labels are 14 px.
- **Spacing.** Rows spaced by kind (T3's `MessagesTimeline` padding): after your message 16 px (4 before another of yours), after a finished reply 16 and one being written 8, after a fold or the live header 6, after steps 8.
- **Empty chat.** Its composer is centred in the pane under "Think it through with Claude" at 24 px, normal weight (it was 18 px semibold at a fixed 96 px from the top), and slides down to the bottom over 260 ms when the first message goes. Panes under 480 px tall keep it docked.
- **Dropping files.** Files dragged over the timeline show a dashed 2 px frame in the primary colour at 60 % and a pill, "Drop files to attach"; a drop there attaches them as one on the composer does. The composer takes a hover fill and a primary edge.
- **Header.** The title is 14 px medium.

Not in this wave: approvals in the timeline (a recorded decision keeps them on the composer for now), a diff view and the changed-files card, user messages' media and collapsing, the model picker's effort bars, chips. Hover-revealed actions still snap: a fade (`ui::Reveal`) needs a row's hover at draw time, which the hover rules forbid. An opened group isn't capped at 288 px with fades: find scrolls a step's output into view, which a nested scroller would hide.

Checks whose expectations changed: `=blocks` (the header shows before hover; the buttons sit at the header's right; the table's button is under it), `=overflow` (the margin it inspects follows the new gutters), and the work log's test hook opens summarized groups as well as steps. A chat table keeps 2 px above its header so a press at its top still selects from the table's start.

Results (development build, hidden runs): `=1` 74 pass (as before), `=blocks` 20, `=status` 12, `=find` 27, `=overflow` 7, `=perf` 80 and `=all` 155, no failures; opening the 1,000-turn chat 6.4–6.6 ms of chat work before its first frame (within the 6.5–7.7 ms measured before), scrolling chat work p95 0.52–0.55 ms, streaming 200 tokens/s p95 0.24–0.26 ms. `NOTOLIBRA_DESIGN_TEST` 23 pass; `cargo test -p ui -p note_editor -p chat_model` pass.

## Parity with T3 Code, wave 1 (November 4, 2026)

From the client-features audit ([research/chat-t3code-parity-2026-11/features.md](research/chat-t3code-parity-2026-11/features.md) §4, P0 1–3, P1 4–10, 12–14, 16–17, P2 36, 37, 41), against T3 Code main `67eebaca2` (behaviour read, nothing ported). Each change has a check in `NOTOLIBRA_CHAT_TEST=composer2` (`app/src/checks/chat/check_composer2.rs`) unless it says otherwise.

- **A chat still loading takes no message** (P0 1; no T3 equivalent, T3 has no load gap). Enter while a chat shown at launch or back after the 5-minute unload is still loading used to create a new chat and move the message there, and choosing a model patched the new-chat draft. Now Enter waits and the message goes to that chat once it has loaded (`send_when_loaded`), and a model chosen meanwhile is left alone (`ChatPane::loading`). The check's slow store is `NOTOLIBRA_CHAT_LOAD_DELAY_MS` (`chat_runtime::service`'s load job).
- **Requests wait while you type** (P0 2; T3 `99d2651dd`, `composerTypingGuard.ts`). An approval or question arriving while the composer was typed into in the last 1.5 s is held: no banner, the composer untouched, until typing stops for 1.5 s, the composer loses focus or the message is sent (`pane/typing_guard.rs`). Before, a question arriving mid-sentence emptied the composer into a stash and the next keys and Enter answered it. A key typed into the composer counts as focus, since a hidden or inactive window gets no focus events.
- **No queue edit into a question's answer** (P0 3; T3 `fe507c5a1`). While the composer holds an answer, a queued message's Edit is disabled (its tooltip says why), ⌥↑ does nothing, and a held queue (after Stop) waits until the question ends before coming back to the composer.
- **↑ recalls only what you typed** (P1 4; T3 `5569a42bf`). `chat_model::origin` reads who wrote a user-role message from its id, which the app's sends already prefix: `wake:` (a started chat reporting back), `schedule:`, `limit-resume:` and `resume:` (the Continue banner's send now uses it), `learn:` and `learn-event:`, `delegate:` and `prompt:`; older resumes and Learn events by their text. Prompt history skips all but the user's, and the timeline marks a report ("Report · Seed counter completed"), a scheduled run and a resume above the bubble, closing the October 28 "the wake reads as a message from you". Read from the id rather than a stored field, it holds for chats stored before; no `ChatMessage` field was added.
- **Follow-ups steer by default, and ⌘↩ does the other** (P1 5; T3 `followUpBehavior` default steer, `settings.ts:474`; `composer.sendAlternate`, `keybindings.ts:184`). Settings → Chat, "While a reply runs, send": Steer (default) or Queue (`chatFollowUp`). Enter while a reply runs steers the message into it (`Command::Steer`) or queues it; ⌘↩ does the other for one message. During a compaction a message always waits (a steer would stop it); the app's quiet compaction is skipped as before. `ChatPane::busy_send_action` (`pane/follow_up.rs`, `SendAction::{Send, Queue, Steer}`) says what Send does now, for the Send button. The checks that queue with Enter (`=controls`, `=status`, `=idlecompact`) choose Queue first.
- **Send with** (P1 5; T3 `sendShortcut`, `composerRequiresModifier`): Enter (default), ⌘↩ once the prompt has more than one line, or ⌘↩ always (`chatSendShortcut`). Where ⌘↩ sends, ⇧⌘↩ is the other follow-up, else it steers the first queued message as before. ⌘↩ in the composer, the note editor's Insert blank line, is taken only when it sends or a reply runs.
- **Enter in a code block is a new line** (P1 6; T3 `docs/user/composer.md`). `follow_up::in_code_fence`: the caret after an opening fence and before its close (``` or ~~~, closed by the same character at least as long).
- **Long pastes attach, and a message has a limit** (P1 7; T3 `packages/client-runtime/src/textPaste.ts`, `ComposerPromptLengthValidation.tsx`). A paste of 32 KiB or more, or one that would take the prompt past 120,000 characters, attaches as `pasted-text.txt` (`-2`, `-3`…; staged like any file); ⇧⌘V pastes it inline. A message over 120,000 characters isn't sent or queued and stays, with the reason in the error banner (`pane/paste.rs`).
- **Check again** on the provider notice (P1 8; T3 `e27e12d9b`): the provider shows as checking and is probed at once (`model_picker::check_again`); before, only opening the `/` menu checked again.
- **Claude Code's own `/` commands** (P1 9; T3 `useComposerMenuItems.ts`): `ProviderStatus::commands` from the `initialize` answer's `commands` (`claude::commands_of`), listed at the prompt's start after the built-in commands, without those built in here (our /compact) or listed as skills; choosing one writes `$name`, which Claude gets as `/name`. Settings → Chat, "Skills in the / menu" (`chatShowSkillsInSlashMenu`, T3's `showSkillsInSlashMenu`, default on). A path (`/tmp/x.sh`) no longer opens an empty `/` menu, nor a price (`$5`) the `$` menu (P2 37; T3 `deb5b3941`, `1ee024173`; `chat_model::skills` tests).
- **Model and effort dividers** (P1 10; T3 `c65f8d552`). A model or effort change in a chat with messages records a notice step `switch:<time>` whose detail holds before and after (`chat_model::engine::switches`); changes in a row with nothing between them update one, and one changed back draws nothing. The timeline draws it as a divider, "Opus · High → Sonnet · Medium", the models as the picker names them (`timeline::Entry::Divider`, `Row::Divider`).
- **The list by keyboard** (P1 12; T3 `docs/user/keyboard-focus.md`): ↓ from the search goes to the rows (Enter there opens the first), ↑↓ move, Enter opens, F2 renames, ⇧F10 or the menu key opens the row's menu, Escape returns to the search. ⌥⌘B shows or hides the list (T3's ⌘B is bold in the composer); `Space a /` searches it in Vim mode.
- **One chat menu, the header's title, and thread keys** (P1 13; T3 `threadActionMenu.logic.ts`, `f9dd7216c`, `keybindings.ts`). `pane/chat_actions.rs` lists Rename…, Regenerate title, Copy link, Find in chat (the chat shown), Pin, Settle, Never settle by itself, Mark unread and Delete chat, for the row's right-click menu, a keyboard menu and the header's title, now a button that opens it (rename from there edits in the header when the list is hidden). Keys: ⇧⌘C Copy link and ⇧⌘S Settle as T3's; Pin on ⌥⌘P (⇧⌘P opens Commands); F2 Rename; Mark unread has `Space a u` only. The titles check follows the menu's new order.
- **Settle rules and Mark unread** (P1 14; T3 `sidebarAutoSettleAfterDays`, per-thread "Auto-settle behavior: Disabled", Mark unread): Settings → Chat, "Settle idle chats after" 1, 3 (default), 7, 14 or 30 days or Never (`chatSettleAfterDays`, read by every lifecycle rule through `lifecycle::set_settle_after_days`, idle compaction's too); `Lifecycle::auto_settle` keeps one chat from settling by itself (`OrganizeAction::AutoSettleOff`/`On`); Mark unread brings Done back until the chat is opened again.
- **Find matches curly apostrophes** (P1 16; T3 `31564dece`): `chat_store::search::find_folded` matches ‘ ’ and ' with each other and maps the match back to the text's bytes (a curly one is three bytes), for Find in chat and searching messages across chats (unit tests in both; `=find` and `=search` pass unchanged).
- **A queued message is edited in place** (P1 17; T3 `queuedMessageEdit.ts`, `7561c2e63`, `dd2842f23`, `07066c040`). Edit (and ⌥↑) puts its text in the composer while it stays queued, marked "Editing in the composer"; Save (Enter) puts the text back in its place with its images and files, Cancel (Escape) leaves it, and the draft comes back either way. Sent first, the edit ends and what was typed stays after the draft. New chips typed into the edit are captured; the draft's own pictures stay with the draft.
- **A deleted chat leaves nothing** (P2 36; T3 `723998668`, `1c0cc439f`): its draft and draft pictures, its place in the timeline, its spot in the list's order and its visit go, and deleting the chat shown no longer saves its draft on the way out.
- **Visits are written off the UI thread** (P2 41): `mark_visited` writes `chat-visited.json` in the background at most every 300 ms instead of on every idle change.

Not in this wave: timestamps (P2 25) and the rest of P2; child approvals in the parent (11) and the diff view (15) are separate work. Checks, November 4, 2026: `cargo test -p chat_model -p chat_store -p chat_runtime` 227 pass and 1 fails (`tests/titles.rs`, a title run's `--effort low` for Haiku, failing before this work and untouched by it); `applet_chat`'s unit tests 33 pass (built with the app's features: `cargo test -p applet_chat -p notolibra-native --lib --no-run`, then the `applet_chat` test binary); `NOTOLIBRA_CHAT_TEST=composer2` 40 pass, `=1` 74, `=keys` 21, `=find` 27, `=search` 13, `=status` 12, `=titles` 20, `=controls` 39, `=idlecompact` 19, none failing.

## The chat's look against T3 Code, wave 2 (November 4, 2026)

The audit's P1 items 12–15 and 20 and most of P2 ([visuals.md](research/chat-t3code-parity-2026-11/visuals.md), T3 Code at upstream `67eebaca2`).

- **Approvals on the step that asked** (T3 `1f8530ec3`; the decision is recorded in [product-design.md](product-design.md)). A request now carries its step (`PendingRequest::item` and `ChatApproval::item`: Codex's `itemId`, Claude's `tool_use_id`; a small additive change to `chat_model` and the two drivers). When that step's row is drawn, the request shows under it: the command (or files, or the tool's input) in mono 12 / 20, the app and reason, then "Waiting for approval" and the answers as `ui::InlineButton`s, yeses first, Deny muted. The composer keeps a one-line warning banner ("Codex wants to run a command", 1/3 when more wait) whose Show scrolls to the row. A request without a row (an agent's, an app's) keeps the full card on the composer, as do questions. Rows holding a waiting step take the request into their version, so they are measured again when it opens or is answered.
- **Diffs.** Step diffs are `ui::DiffView`: each line on a 10 % success or danger tint, old and new line numbers, a sign column, hunk headers as muted rows, mono 12 / 18, scrolling past 256 px.
- **Changed files.** The card is borderless (the text colour at 4 %, 8 px corners), with a 12 px header: the count, the lines added and removed, and **Open diff**. Rows are 28 px, names mono 12 in the link colour, folders mono 11, per-file counts mono 10. Open diff shows the turn's diffs, read only, in a modal dialog (every overlay here is modal, and a dialog needs no pane of its own).
- **Your messages.** The bubble is 12 px in from its text and at most 80 % of the lane. Pictures sit above it (`ui::MediaGrid`: one 192 px tall at its own aspect; two to four as a 320 px collage; at most four shown). Files sent alone are `ui::FileCard`s; with text they stay chips in the bubble. A message taller than 176 px is clipped under a 28 px fade in the bubble's colour, with "Show full message" and "Show less". The actions are quiet 20 px `ui::Button`s (Edit from here is a pencil), the time 12 px.
- **Hover reveals.** `ui::Reveal::reveal_on_hover(group)` hides an element until its gpui group is hovered: a style, resolved by gpui's own hover pass, so nothing reads the pointer while drawing. It doesn't fade: an opacity tween would need the group's hover state at draw time, which the hover rules forbid. It shows message actions, and the time on work rows and folds.
- **Model picker and effort.** Model rows are one 32 px line: the provider's mark, the name at 14 px, "Default" muted after it, the check and the star. The effort trigger leads with `ui::EffortBars` (rising 2 px bars, filled to the level) when the model has more than one level.
- **Chat width.** Settings → Chat → "Chat width": Comfortable (736 px, the default), Wide (1,152 px) or Full width (`chatWidth`); the timeline, composer, foot, banners and questions follow it.
- **Polish.** Replies' prose at 90 % of the text colour, inline code on the text at 10 %, rules and quote bars in the text at 35 % (`markdown::reply_theme`). Static fades under the header (16 px) and above the composer (12 px). A working chat's status icon in the list is 16 px and breathes (`ui::Pulse`, four steps over 2 s at four frames a second: at every frame it made a streaming chat's whole draw p95 5 ms instead of 1.7). Status icons are 16 px. Under 400 px of pane, permissions move behind the composer's ⋯. The timeline's foot fades in over 150 ms.

Not done: the settle cross-fade and the draft-row tint (the chat list's rows are another branch's work now), queue actions at 12 px (the queue's edit-in-place is too), the compaction divider's arrow form, banner tints (not judged heavy), the 288 px cap on an opened tool group (find scrolls a step into view, which a nested scroller would hide). A collage shows four pictures at most.

Checks: `=1` 75 pass (new: the approval shows on the step that asked), `=claude` 37 (new: Claude's approval on its step; Open diff showing the turn's changes, pictured `native-chat-window-claude-diff.png`), `=overflow` 9 (new: a wide pane's lane between 48 px gutters and a pane under 400 px, pictured `native-chat-overflow-<wide|narrow>.png`), `=blocks` 20, `=status` 12, `=find` 27, `=controls` 39, `=perf` 81 (open 6.2 ms of chat work before the first frame, scroll p95 0.48 ms, stream p95 0.22 ms), `NOTOLIBRA_DESIGN_TEST` 23. `cargo test -p ui -p note_editor -p chat_model -p note_model` pass. `cargo test -p chat_runtime --test titles` fails on Haiku's title run getting `--effort low`; nothing here touches titles.

## The chat's look against T3 Code, wave 3 (November 4–5, 2026)

The audit's leftovers, the other branches' new surfaces styled to match, and a review of every chat picture (two themes, the docked pane, a wide pane and one under 400 px) against T3 Code's components at `67eebaca2`.

- **Leftovers.** The diff dialog's long lines scroll sideways. The compaction and model-change dividers share T3's centred separator (12 px icon and label between rules, 12 px apart), and a compaction reads "Compacted 140k → 32k tokens". Queue actions are 12 px; a message being edited shows "Editing in the composer" and its dashed edge in the primary colour, with a quiet Cancel beside Save. Chat-list rows cross-fade Settle and the status (120 ms), tint a chat with an unsent draft (warning at 4 %, 8 % hovered, a pen before the title), and draw the keyboard's row with the controls' inset focus ring.
- **Other branches' surfaces.** The header title (the chat menu's button) is T3's: 14 px medium, a chevron only while hovered. Notices (warnings, a retry, a hook's stop, an MCP server that failed, the Stop deadline) are T3's warning rows: a triangle and a medium label in the warning colour, wrapped; errors the same in the danger colour. Neither is folded into a group's summary: a finished group's notices show under its summary row. The task list opens to its steps with a check, a spinner for the step under way and a ring for those waiting. A generated picture shows under its step (when its file exists) and opens large. The provider notice (not installed, signed out, checking) is a composer banner with "Check again", not a hand-built card.
- **Review fixes.** An empty chat's centred composer left nowhere to drop files (`=attachments` dropped at the pane's foot and failed); the space above and below it now takes drops. Command output is mono 13 / 20 in the secondary ink, 256 px before it scrolls. Hand-built labels moved to tokens: the traits menu's and the share section's group labels are `ui::menu_label`, the `@` drawer's key hints `ui::Kbd`, sizes 10–12.5 px to `Type::Caption` and `Type::Small`, `"Menlo"` to `ui::MONO`. Judged and kept: the question card (`ui::ChoiceRow`, T3's metrics), the usage-limit banner, the agents card, the queue bubbles, the find bar, the changed-files card, the chat menu.
- **Checks.** `NOTOLIBRA_CHAT_THEME=<theme id>` writes the scratch vault's theme, for the checks' pictures in another theme. `=overflow` also pictures the engine's rows (the fake Codex's `WARN ME RETRY ONCE PLAN IMAGE GEN`) as `native-chat-overflow-notices.png`. `=links` presses ↓ three times to Copy link (the chat menu's new order).

Not done: the 288 px cap on an opened tool group (find scrolls a step into view by the list's row, which can't reach inside a nested scroller); question cards keep their empty icon column.

Results: `=1` 75, `=claude` 37, `=status` 12, `=blocks` 20, `=find` 27, `=overflow` 10, `=composer2` 40, `=limits` 11, `=idlecompact` 19, `=delegate` 24, `=schedules` 15, `=attachments` 20, `=links` 15, `=perf` 81 (open 6.0 ms of chat work, scroll p95 0.49 ms, stream p95 0.24 ms; one run read 0.57 ms, the next 0.24); `=1`, `=claude`, `=overflow`, `=composer2` and `=status` also in Gruvbox; `NOTOLIBRA_DESIGN_TEST` 23; `cargo test -p ui -p note_editor -p chat_model -p note_model -p chat_runtime` pass.

## Parity with T3 Code, wave 2 (November 5, 2026)

The rest of the client-features audit's list that wave 1 left ([research/chat-t3code-parity-2026-11/features.md](research/chat-t3code-parity-2026-11/features.md) §4: P1 11; P2 18–20, 22, 25, 27, 29–32, 34, 38–40), against T3 Code main `67eebaca2`. Checks: `NOTOLIBRA_CHAT_TEST=composer3` (`app/src/checks/chat/check_composer3.rs`), unit tests as named.

- **A started chat's approvals, answered from the parent** (P1 11; T3 `70f475f51`, `ChildThreadApprovals.tsx`). While a chat this one's agent started (`start_chat`) waits on an approval, a warning banner on the parent's composer names it ("Approval needed in “Needs a yes”") with the command or files and its answers, which go to that chat (`ChatPane::respond_in`); a question offers Open chat instead (`pane/delegates.rs`).
- **The prompt stash** (P2 18; T3 `docs/user/composer.md` "Prompt stash", `keybindings.ts:181`). ⌘S keeps the prompt with its chips, pictures and files and empties the composer; in an empty composer ⌘S brings back the one stashed prompt, or opens a menu of several (↑↓ Enter Escape, × removes one). App-wide, in `<chat store>/chat-stash.json` (`pane/stash.rs`). ⌘S is free in the chat (notes' Save is `NotePane`'s; the composer's `:w` says E32).
- **Snooze** (P2 19; T3 `docs/user/thread-sidebar.md` "Snooze until later"). The chat's menu has Snooze…: in 1 hour, in 3 hours, this evening at 18:00 (until 17:00), tomorrow 9:00, next Monday 9:00, and Custom… (`90m`, `3h`, `2d`, `tomorrow 9:00`, `2026-11-06 14:30`; `lifecycle::snooze_presets`, `parse_snooze`). A snoozed chat waits on the Settled shelf ("until Thu 09:00") and comes back on top at its time, early when it needs you or you send to it; Wake now brings it back (`Lifecycle::snoozed_until`, `OrganizeAction::Snooze`). Settings → Chat's "At a usage limit, resume at reset" and "… snooze until reset" (T3 `autoResumeLimitedThreads`, `snoozeLimitedThreads`, off) give a new limit stop those choices once (`ChatHub::apply_limit_defaults`), so cancelling from the banner sticks.
- **Undo** (P2 20; T3's `thread.undo`, `f048a9b61`). Pin, Unpin, Settle, Un-settle, Snooze and the never-settle switch show "Settled “Title” · Undo" on the composer for 8 seconds; Undo or ⌘Z while no text field has the keys (`ChatPane && !NotolibraEditor && !Input`) puts it back; a drop's two actions undo together (`pane/undo.rs`). Deleting asks first and has no Undo.
- **Side chats** (P2 22; T3 `50c1c5dc5`). `/side` or `/btw` then a question asks it in a fork from the chat's last finished reply, titled "Side: …", shown in the pane with a banner ("Side chat of “Title”", Open chat, Bring back); the chat itself is unchanged and can keep working. Side chats stay out of the list and show under Side chats in the details card; Bring back returns to the chat with the side chat as a chip in the composer; deleting a chat deletes its side chats. Which chats are side chats is the app's (`<chat store>/chat-side.json`), not the engine's (`pane/side_chats.rs`).
- **Time format** (P2 25; T3 `timestampFormat`, `689bdb82e`, `a27b24616`): Settings → Chat, System (default), 12-hour or 24-hour, for message times and the usage limit's reset (now with its UTC offset). System reads macOS's own choice once, through Foundation's formatter for the hour (`j` carries `a` only for 12 hours; `app_core::clock_format`), so System Settings → Date & Time's 24-hour switch counts. Conversation notes keep 24-hour times.
- **Code wrap default** (P2 27; T3 `wordWrap`, on): Settings → Chat, "Wrap code in replies"; a block's Wrap still toggles it (`MessageDoc::set_wrap_default`).
- **Pictures and visuals large** (P2 29; T3 `ZoomableImage`, `ExpandedImageDialog`, `b0aa468aa`, `HtmlRenderDialog`): the lightbox zooms (a click, `+` `-`, `0` fits) and, for the chat's pictures, has Copy image (⌘C, through the app's clipboard) and Save image… (⌘S, the save panel in Downloads) (`ui::LightboxActions`, `pane/picture_actions.rs`); a visual's row has Full screen on hover, a view of its own in a dialog.
- **Chips through copy and paste** (P2 30; T3 `composerInlineTokenPaste.ts`, `dcf051e86`, `MarkdownThreadLink`): every composer keeps its chips' records in one app-wide table too, so a chip copied from one chat's composer keeps its record pasted into another's; a pasted chat link alone (`[Title](brain-chat:…)` or `brain-chat:…`) becomes a chat chip (`pane/chip_paste.rs`).
- **Drags** (P2 31; T3 `threadContextDrag.ts`, thread-sidebar.md): a chat dragged from the list onto the composer is a chat chip; files dropped on a chat's row open it with them attached. Explorer drags into the composer remain Not yet.
- **The model picker** (P2 32; T3 `providerModelPreferences`, `modelPicker.jump`): a row's right-click menu moves a model up or down among its provider's and hides it (a search still finds it; `<chat store>/chat-model-prefs.json`); ⌘1–9 while the picker is open choose the listed model. Since November 4 ⌘1–9 show workspaces everywhere: the picker takes them first only while open (a keystroke interceptor, as gpui's bindings let the window-wide ones win). Behaviour only: the rows' look is the visuals work's.
- **The details card's items** (P2 34; T3 `d7935f135`): ⋯ on the card chooses which of Lineage, Side chats, Background and Schedules show (`<chat store>/chat-details.json`).
- **Jump hints** (P2 38): holding ⌥⌘ shows ⌥⌘1–9 on the list's first nine rows.
- **Citations and inline code** (P2 39; T3's `AssistantCitationChip` pencil, `725573f35`): a double click on a citation chip in the composer edits its comment again (cleared, the chip goes back to the quote); a double click inside a reply's inline code selects the whole span (`note_editor::message_markdown::inline_code_at`, unit-tested).
- **Working and sort** (P2 40; T3 `sidebarWorkingShelfEnabled`, `sidebarThreadSortOrder`): chats replying, or waiting on their agents or commands and not on you, fold into a Working section below the others (on by default, the one you last sent work to first); Settings → Chat, "Sort chats by last activity" (off: newest chats first in the order dragged, as before).
- **Queue edit and the draft's pictures** (wave 1's limitation): while a queued message is edited, the draft's pictures and files wait with the draft and come back with it.

Not done: P2 28. `<details>` needs the reply renderer to fold a block, and a reply's ```` ```mermaid ```` fence could reuse notes' Mermaid path (`MessageDoc` already shares `BlockKind::Diagram` and `editor::diagram`), but `MessageDoc` has no app context to render a diagram off the UI thread and reparse when it is ready, so it needs the pane to drive that; both change how replies draw, which the visuals work is reshaping now, so they wait for it.

Checks, November 5, 2026: `cargo test -p chat_model -p chat_store -p chat_runtime` 206 pass; `note_model` and `note_editor` 287; `applet_chat` 35; keymap 6 and 15. `NOTOLIBRA_CHAT_TEST=composer3` 27 pass; `=1` 74, `keys` 21, `find` 27, `search` 13, `status` 12, `titles` 20, `composer2` 40, `controls` 39, `delegate` 24, `idlecompact` 19, `limits` 11; none failing (`=composer2` and `=controls` expect `/side` and `/btw` in the `/` menu now).

## The chat's look against T3 Code, wave 4 (November 5, 2026)

- **`<details>` and Mermaid in replies** (features.md P2 28; T3 Code's `ChatMarkdown` at 67eebaca2; `note_editor/src/message_details.rs`). A finished reply's `<details>` … `</details>` folds behind its `<summary>`: a row with a chevron and the summary in 14 px medium (the chat's block actions, `ActionKind::Details`) opens and closes it; `<details open>` starts open. A reply still streaming shows the tags as written. A closed ```` ```mermaid ```` fence is drawn by the notes' diagram code (`editor::diagram`, the `diagrams` crate) off the UI thread (`ChatPane::draw_diagrams`), shared by every message through one cache; the fence stays code until the diagram is ready and when it can't be drawn, and the messages waiting for it are parsed again and measured when it is. Diagrams take the notes' colours (the reply theme's fills are translucent). `=blocks` checks both (23 pass): the details block folded, the diagram drawn within 8 s, a click on the summary opening it; pictures `native-chat-details-<diagram|open>.png`.
- **The features branch's new surfaces.** A subagent's approval in its parent reads as an approval on a step: the request in mono, then Allow once, Allow for this chat, Deny (muted) and Open chat as `ui::InlineButton`s in a one-line-icon banner (its buttons squeezed its title into a narrow column before). Approvals everywhere put Allow once first. The chat list's Working header matches the Settled shelf's (hover, 12 px chevron) with a pulsing working mark. Model rows found by a search while hidden show an eye-off mark, and the row menu's Move up, Move down and Hide carry icons. Judged and kept: the undo notice and side-chat banners, the stash popover (floating material, `MenuRow`s), the snooze submenu and its Custom… field, the ⌥⌘ jump hints (`ui::Kbd`), the lightbox's Copy, Save and close, the visual's full screen, the details card's section chooser and side chats, the cite comment field (`ui::TextInput`).

Results: `=composer3` 27, `=composer2` 40, `=1` 75, `=claude` 37, `=overflow` 10, `=blocks` 23, `=perf` 81 (open 6.6 ms of chat work before the first frame, scroll p95 0.48 ms, stream p95 0.20 ms), `NOTOLIBRA_DESIGN_TEST` 23; `cargo test -p ui -p note_editor -p chat_model -p chat_runtime` pass.

**November 5, 2026: three checks after the parity merges.**
- `=unload`, "stopped, it leaves 5 minutes after it settled": a real fault. Stop's 10-second deadline (`Pending::Stop`, from the runtime work's Stop edge cases) counted as an effect in flight, so a chat stopped at once stayed in memory until the deadline fired, and the sweep found it still busy with nothing to do. `ChatEngine::unloadable` no longer counts it: once the chat has settled the deadline has nothing to stop, and when it fires on a chat that left memory or stopped it does nothing. Engine test `a_stopped_chat_can_leave_memory_before_stops_deadline`.
- `=search`, "the chat list shows its search": the check's assumption was stale, not the list. The drawer and its search draw (the probe is there before the check clears it), but the check cleared the probes and waited 100 ms for a frame it never asked for; the pane is redrawn only when something changes (now about every 600 ms, by the composer's caret). The check now asks the pane for a frame and waits for the search to be drawn.
- `=web`, the two marking steps: a race in the check, not the drop handling (no drag is under way there, and marking is the browser's own). The step before shows the hidden chat pane again, and the page is frozen while the panes move into place; reading its place once, 200 ms later, sometimes caught it one frame before it was live again (measured: live at once, or after 19–22 ms). The check now waits for the live page, as its comment always meant, before marking.

After them: `=search` 13 (twice), `=unload` 12 (twice), `=web` 88 (seven runs), `=1` 75, `=composer3` 27; `cargo test -p chat_model` 161.

## The Usage page, completed (November 5, 2026)

Macklin: "finish usage pane till completely done". The first version (November 4) counted each finished reply and showed tokens only; this one is T3 Code's Usage page at `67eebaca2`, ported for behaviour (none of its source), on one Mac.

- **Reading** (`chat_runtime::usage`, after T3's `UsageService`, `usageTranscriptReader` and `usageScanCache`). Codex's rollouts and Claude Code's transcripts are read, never written: files changed since the window's start (36 h slack) are listed in name order; one whose size and mtime match the cache isn't opened; one that only grew resumes after its last whole line when the 64 bytes before it hash the same (FNV-1a), with Codex's carried-forward state; an unfinished last line is parsed but read again next time; `.jsonl.zst` is read whole. A line is parsed only when it holds one of the format's markers (`memchr`). Four files are read at a time on the page's own thread. The cache (`usage/scan-cache.json` in the support folder, names interned, records as number arrays, dedupe keys as 64-bit hashes) keeps 92 days; a deleted transcript's records still count until then. Hidden runs read only `NOTOLIBRA_USAGE_CODEX_DIR` and `NOTOLIBRA_USAGE_CLAUDE_DIR`, and never fetch prices (`NOTOLIBRA_USAGE_RATES` names a local table).
- **Parsing** (`chat_model::usage::{claude, codex}`), T3's rules: Claude's assistant lines with usage, one record per `message.id:requestId` across the whole scan (blocks repeat it, resumed and forked transcripts copy it), `<synthetic>` skipped, `speed: fast`, advisor iterations as their own records; Codex's `token_count` checked against the running totals (repeats, replays and stale events not billed, a resumed process restarting its counters, interrupted requests from `token_usage_record` bridging a gap only when they explain it whole, context markers ignored, a fork's re-stamped copy of its parent skipped), the model and tier from `turn_context` and `thread_settings_applied`; a Codex session written to several files is deduplicated by time, model and counts. T3's resolution of Codex tiers from its own database doesn't apply (we have none), so a rollout without `thread_settings_applied` bills at standard.
- **Prices** (`chat_model::usage::pricing`): LiteLLM's table (fetched at most daily, kept in `usage/model-rates.json`, GitHub's API as the fallback), with priority and ultrafast tiers, `provider_specific_entry.fast` multiples, bare names priced at the model maker's rate when the qualified entries agree, `[1m]` variants at the base rate, bare family names (`opus`) never; a user's price beats a transcript's own cost, which beats the table (its split scaled to it); cache savings are cached input × (input − cache read).
- **The page** (`chat/usage_page.rs`, `chat/usage_prices.rs`; `ui::AreaChart`, `ui::ShareBar`, `ui::LimitBar`, gallery page Charts). A dialog as large as the window (32 px in, 1,180 px at most). Header: Usage / providers (a menu with checks), the window's dates, the period (Past 24h by hour, 7, 30, 90 days), the measure (Cost, Tokens, Limits), refresh, close; narrower than 900 px the period and measure are menus. Overview: the total (cost or tokens), sessions and "API estimate" with the unpriced share in a tooltip, each provider's figure and share; the daily (hourly) chart, smoothed areas per provider with hover card; Totals (processed, cached, uncached, output, cache savings); Cost by type, Cost by speed with the premium, or Tokens by type. Breakdown by model (bars, Unpriced, share) or by day/hour; a model opens its dialog (cost, tokens, per 1M, cache hit, its chart and shares, "N tokens have no known price" and Set price). By chat: each session, our chats by title opening the chat, others muted as outside Notolibra. The footer says how long the read took and where prices came from, and opens Custom model prices (model, Map to, input, output, cache read, cache write per million; T3's validation messages; blank cache rates take the input rate). Limits: each account's windows with what's left, the even-pace tick and its arrow (ahead, on, under: ±5 points), "resets in", and the reset time in Settings → Chat's time format in the tooltip; Codex's reset credits with Use reset (confirmed, an idempotency key, `account/rateLimitResetCredit/consume`, then read again). Loading shows placeholders; a reading in progress dims the figures; folders missing or unreadable and malformed records are said above the overview; "No activity in this window." when empty.
- **Keys and choices**: ⌥⌘U and `Space a U` anywhere, the palette's Show usage, /usage's banner (Usage page); C, T, L, 1–4, R, Esc in the page. The measure, period and hidden providers are kept in `usage/page.json`. Our chats are found by their provider session id, now in the chat list's index (index version 2: an older index is read again from the chats once).
- **Numbers on this Mac** (read-only, release build, `cargo run --release -p chat_runtime --example usage_scan -- <scratch>`): ~/.codex/sessions 18 GB (4,587 files) and ~/.claude/projects 8 GB (1,947 files); 90 days lists 4,325 files (12 GB), cold read with the price fetch 4.4 s, 273,664 records cached in a 19 MB file; the same window again 161 ms, 30 days 113 ms, the past 24 hours 53 ms, a fresh start from the disk cache 161 ms; summing for the page 1 ms. Memory while open: the compact records, about 56 bytes each (~15 MB here); closing the page saves the cache and lets them go.

Checks: `NOTOLIBRA_CHAT_TEST=usage` (27 pass, fixture transcripts and prices written by the check): ⌥⌘U, Limits with the pace and Use reset; C, T, 1, 2 with the fixtures' exact figures (repeats and copies once, a fast request at its tier, an unknown model unpriced), every section drawn, hiding a provider, Breakdown by day, a model's dialog, Set price refused and then saved and priced in, a grown rollout read alone from where it stopped, By chat opening our chat, the choices kept, Esc; pictures `native-chat-window-usage-<limits|cost|tokens|24h|by-day|model|prices|by-chat|narrow|cost-solarized|limits-solarized>.png` (every app theme is dark: Second Brain and Solarized). `=runtime` (17) and `=limits` (11) pass; `NOTOLIBRA_DESIGN_TEST` 23 with the Charts page. Unit tests: T3's `claudeUsage`, `codexUsage`, `usagePricing`, `usageAggregation` and price-form cases ported (T3's aggregation figures 0.016875/0.01125/0.005625 pass there only through `closeTo`'s ±0.005; ours are its rates' sums), the reader's resume and guard, the scan's cache, dedupe and rescan, the index version, the page's choices and reset times.
