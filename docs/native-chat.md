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
| T3 Code, `.repos/t3code` (MIT) | `371b52d9dad76876f84609a4cd0f80eaa757b69c` | Provider adapter and runtime-event taxonomy, timeline folds, composer behaviour. Ideas only: no T3 code is ported into Rust. |
| Zed (GPL/AGPL) | `042e0406d33cfb312ea7e5796870671e0afa7383` | Agent panel architecture and performance lessons. **Ideas only; no code.** |
| GPUI Fast `list` (vendored, Apache-2.0) | `native/vendor/gpui-fast` 0.1.9 | Same `ListState` API as Zed upstream (follow-tail, `remeasure_items`, splice), plus retained scroll layers |
| gpui-base `TextView` (Apache-2.0) | 0.7.3 (registry) | Evaluated as a renderer (D8) |
| Codex CLI | codex-cli 0.163.0 (`generate-json-schema`, stable and `--experimental`) | Protocol (D2) |
| Claude Code CLI | 2.1.302 (Bun 1.4.4 binary) | Protocol (D3) |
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
| Skills | `skills/list`, `$name` / `UserInput{type: skill}` | `initialize.commands`, `reload_skills`, `/name` | commands list only |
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
  | Full access | `never` | danger-full-access |

  `approvalsReviewer: "user"` is set in every mode.
- **Auth.** The user's own Codex login, read with `account/read`. The chat never handles credentials. If the account is missing, a notice says "Run `codex login`" and offers Check again. There is no in-app login in this plan.

### D3. Claude Code runtime

- **Executable.** `NOTOLIBRA_CLAUDE_PATH`, else `claude` on the login PATH. It is the native Bun binary; no Node is needed.
- **Launch** (one long-lived process per chat). These are the flags the SDK passes, observed in `sdk.mjs`'s argument building and checked against `claude --help` and the binary:

  ```
  claude -p --input-format stream-json --output-format stream-json --verbose
         --include-partial-messages --permission-prompt-tool stdio
         --mcp-config '{"mcpServers":{"second-brain":{"type":"sdk","name":"second-brain"}}}'
         --setting-sources user,project,local --append-system-prompt <instructions>
         --permission-mode default|acceptEdits|bypassPermissions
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
  - It is deterministic to test with a fake clock: each Electron rule becomes a unit test. Examples: a lone thinking step doesn't fold; a compaction queues behind a running turn; a steer into a compaction is refused; an approval wakes a settled chat.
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
  - The offset is saved per thread.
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
- **Explorer drag:** notes dragged from the explorer become chips.
- **Live references.** Notes and code are captured at send from the open editor's draft text and revision, else from disk. Pending saves are flushed first. The cap is 40,000 characters.

**Prompt history and drafts.**
- ↑ in an empty composer recalls this chat's earlier messages, chips included.
- Drafts (text, chips, and images up to 4 MB) and the queue persist per thread (D5). Queued messages restored after a restart come back to the composer rather than sending, as 0.2.222 decided.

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
  - `fake-codex` is a Rust port of `scripts/fake-codex.mjs`, with the same keyword scenarios (`RUN COMMAND`, `WRITE FILE`, `USE APP`, `ASK ME`, `TOOL …`, `SLOW`, `FAIL`, `THREAD TURNS`) and the same JSONL request log.
  - The JS fake stays as a cross-check: the Rust client must pass the same scenarios against both.
  - `fake-claude` is new. `scripts/fake-claude-sdk.mjs` replaces the SDK inside Node, so a Rust client can't drive it. `fake-claude` speaks stream-json and the control protocol, including `can_use_tool`, `mcp_message` to our tool server, `resume-session-at`, `fork-session` and `compact_boundary`, with the JS fake's keywords.
  - A `SPEED=<tok/s>` scenario streams a long reply for the performance checks.
- **Protocol conformance, no model calls.**
  1. Every request we send and every message our drivers accept is checked against the installed Codex's `generate-json-schema --experimental`, through the `jsonschema` crate as a dev dependency.
  2. A live smoke test starts the installed `codex app-server` and `claude` with temporary homes. It runs every handshake and read-only method we use (`initialize`, `model/list`, `skills/list`, `thread/start {ephemeral}`; Claude `initialize`, `mcp_status`, `get_context_usage`, our SDK MCP server reaching `connected`) and exits.
  3. Recorded transcripts: the fakes' logs, plus opt-in recordings from Macklin's normal use in the native app. A debug setting would write the raw protocol to a zstd file under `/tmp`. Recordings are replayed through the drivers; no extra model calls are made for testing.

  Steps 1 and 2 run in `cargo test -- --ignored` weekly and on every CLI update.
- **Hidden capture checks.** `NOTOLIBRA_CHAT_TEST=<steps>` runs hidden, with a scratch vault, a scratch chat store (`NOTOLIBRA_CHAT_STORE`) and the fakes (`NOTOLIBRA_CODEX_PATH`, `NOTOLIBRA_CLAUDE_PATH`). It never touches real app data, the clipboard or the screen, and the screen guard applies. Steps mirror `test-chat*.mjs`. Each saves pictures.
- **Electron parity.** `scripts/native-editor/capture-electron-chat.mjs` seeds the same chat JSON into a hidden Electron run (with `SECOND_BRAIN_TEST_DATA` and `fake-codex`) and pictures the same states: the empty chat, a streaming reply, a folded turn, an approval card, the chips row, the list docked and as a drawer, and a narrow pane. Comparison follows the icons method.
- **Performance** (`NOTOLIBRA_CHAT_PERF`): the targets below, on a synthetic 1,000-turn chat and the `SPEED=200` stream. Frame CPU time is measured to the end of draw, not to present, because hidden windows wait for drawables (README → Regression sweep).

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
| Approvals: commands, files, apps (elicitation), permissions; Allow once, for this chat, always (0.2.184, Sept 30) | `RequestOpened` events, cards above the composer with only the request's choices | 1 |
| Conversation notes, automatic, appended, revision-checked (0.2.187–0.2.188) | D5 note writer | 1 |
| Quoting never creates highlights (0.2.189) | plain citation rules in `chat_model` (golden tests) | 3 |
| Claude Code provider; model dropup (rail, search, favourites); traits; provider fixed after the first message (Oct 1) | D3; `initialize.models`, `model/list` | 2 |
| Chips: `@` notes, PDFs, books, code, terminals; ⌘L from notes, PDFs, books, code and terminals; live references (0.2.184, Oct 2, Oct 14) | D10; `capture.rs`; an `AddToChat` action in each host | 3 |
| Workspace summary per message, toggle per pane, inspection popover (0.2.184) | `<workspace_state>` built from `PaneWorkspace`, identical format | 3 |
| Reader tools; Tasks tools (0.2.184, Oct 3) | D4 | 3 |
| Images: paste, drop, pick; stored with the chat; lightbox (Sept 29) | `images/<thread>/`; `localImage`; base64 for Claude | 3 |
| Links: wiki links to vault files, opening beside the chat; code files at a line (Oct 1, Oct 14) | D8 links | 3 |
| Work log: file chips, diffs, changed-files card, Files button (0.2.222) | D9 lazy cards | 4 |
| "Worked for …" folds, minimap (Oct 1) | D9 | 4 |
| Skills (`$`, `/`), slash commands, /usage, prompt history (Sept 29) | D10 | 4 |
| Context meter, /compact, divider, auto-compact setting, "Resume with less context" (Sept 29, 0.2.222) | `thread/tokenUsage/updated`, `get_context_usage`; `thread/compact/start`, `/compact`; `chatAutoCompact` | 4 |
| Queued follow-ups, Steer; queue restored to the composer (0.2.184, 0.2.222) | engine queue with a drain generation (T3) | 4 |
| Questions (AskUserQuestion, `request_user_input`) (0.2.222) | question card | 4 |
| Drafts and queue survive a restart (0.2.222) | per-thread draft in the native store (D5) | 4 |
| Chat list: docked at 760 px or wider, drawer below; pins; settle after three days; statuses; rename and delete (Sept 29) | `chat_model::lifecycle` (port of `chat-threads.ts`), list view | 5 |
| Rewind (Edit from here) and Fork from here (0.2.222) | D2, D3; the note cut | 5 |
| Notifications and the chime (0.2.222) | `ChatRuntime` notifications through the native Notifications settings | 5 |
| Quote in reply; math and callouts in replies (0.2.222) | D8 | 5 |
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
- **App tools:** our MCP server lists no tools until M3, as Codex is offered none. `mcp_status` reports it `connected`.
- **Resume:** a session the CLI can't find makes it print "No conversation found with session ID: …", write an error `result` and exit 1 before it answers `initialize`. The driver then starts a fresh session and reports it (`resumed: false`), and the chat shows the "could not restore" notice. A `session_id` in the stream other than the one asked for gives the same notice.
- **Hidden flags:** a flag the CLI rejects ("error: unknown option '--x'") is dropped, and its feature degrades with a notice in the chat: approvals (`--permission-prompt-tool`), rewind (`--resume-session-at`), fork, streaming, or switching to Full access mid-chat.
- **Version:** tested with 2.1.302. An older version, or another minor or major version, shows a quiet notice above the composer of Claude chats.
- **Prestart:** `Command::Prestart`. It runs when the composer gains focus, when a Claude model is chosen, and on New chat. An inactive window gets no focus events, so a composer drawn focused also prestarts, once per chat. A chat still loading never prestarts. A session that never ran a turn is not resumed, and losing it is not reported.
- **Settings:** effort, fast mode and thinking restart an idle session at once with `--resume`, so the next Send doesn't wait. Model, context window (`[1m]`) and permissions switch live.
- **Model dropup** (`app/src/chat/model_picker.rs`): the provider rail, search across providers, favourites, the provider's mark in the composer, and the traits menu (`chat_model::models`, a port of `electron/claude/models.ts` with its catalog rules as tests). Favourites are kept in `<chat store>/chat-favorite-models.json`; Electron kept them in localStorage. A new chat starts on Settings → Chat → Model for new chats (T3 Code's New threads → Model, `defaultModelSelection`), kept app-wide in `<chat store>/chat-new-chat-model.json`; its Automatic choice (the default) is the model last chosen in the dropup or sent with (`chat-last-model.json`), and Claude's default before any (October 20, 2026; new chats had started on Codex).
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
- **Resume with less context:** a Claude chat over 100k tokens and idle for 70 minutes offers Compact, Keep full history, or Don't ask again. The choices are kept in `<chat store>/chat-resume.json`; Electron kept them in localStorage.
- **Skills and commands** (`chat_model::skills`, a port of `chat-skills.ts` and `dispatchSkill`):
  - Codex's skills come from `skills/list` and Claude's from `reload_skills`; on 2.1.302 that returns the skill list. The `initialize` command names are used for dispatch.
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
  - Steering is refused while a compaction runs. A steered message shows inside the reply, with its images.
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
- **MIT behaviour references, reimplemented** (nothing is copied into Rust): T3 Code `371b52d9dad76876f84609a4cd0f80eaa757b69c`, through the Electron port, which also used `ff1db03`, `5cc99e1` and `cfa4f76`.
- **Protocols:**
  - Codex CLI 0.163.0, from `codex app-server generate-json-schema [--experimental]`. Stable: 105 client requests, 10 server requests, 85 notifications. Experimental: 172 client requests and 11 server requests.
  - Claude Code 2.1.302, observed with temporary config folders and no prompts.
- **Measurement code** lived in `/tmp` and was deleted or left outside the repository. Nothing in `native/` was changed.
