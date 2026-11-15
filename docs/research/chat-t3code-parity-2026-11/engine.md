# Chat runtime / engine audit vs T3 Code server (Nov 4, 2026)

Read-only audit of the native Chat applet's agent runtime against T3 Code `main` at **`67eebaca2`** (Nov 5, 2026). T3 range read: `3b95e7831..67eebaca2` for `apps/server` and `packages` (1,140 commits; 571 matched the fix/protocol filter; ~90 Codex/Claude/orchestration fixes read in full). Previous audit: `docs/research/chat-t3code-parity-audit.md` (Oct 28, against `125b619`).

Native paths are relative to `native/crates/`. T3 paths are relative to the T3 checkout (`apps/server/src/...`, `packages/...`). Line numbers are as of this worktree (`t3/chat-applet-t3code-parity`, clean, HEAD `31dd3b2e`).

Legend: ✅ handled · ❌ bug or missing · 🟡 partial · ⚪ not applicable.

Installed CLIs: **codex-cli 0.166.0** (docs say 0.163.0) and **Claude Code 2.1.318** (`TESTED` = 2.1.302 in `chat_runtime/src/claude.rs:47`). The Codex 0.166 schema was generated into the scratchpad (`codex-schema/`) with `codex app-server generate-json-schema --experimental`.

---

## 0. Top findings (read this first)

| # | Pri | Finding | Size |
|---|---|---|---|
| 1 | P0 | **Stop can leave a chat Working forever.** Interrupt only sends `interrupt`/`turn/interrupt`; the turn ends only if the provider later sends `result`/`turn/completed`. No timeout, no local finish, no force stop. T3 fixed this three times (`7195b6995`, `6b1245cce`, `5f2c27e70`). **Fixed November 4, 2026** (no Force stop button: the 10 s deadline ends the reply itself). | M |
| 2 | P0 | **Approvals of background agents / subagents are wiped when the parent turn ends** (`engine.rs:1989` clears all approvals). The provider still waits on them → agent hangs forever, card gone. **Fixed November 4, 2026.** | S–M |
| 3 | P0 | **Codex `serverRequest/resolved` is not handled.** Cards Codex settled itself stay; worse, each one leaks a slot of the 32-request cap (`transport.rs:150,181`), so after enough stopped/failed turns **every** server request (approvals *and* `item/tool/call` app tools) is answered `-32001` (T3 `13c7de296`, same bug). **Fixed November 4, 2026.** | S |
| 4 | P1 | **Orphaned agents on quit/crash.** Claude finishes its turn after stdin closes (T3 `5ffe04593`); our quit never stops processes (`service.rs:756`, `mod.rs:130`), so an orphan keeps writing the session we `--resume` next launch. **Fixed November 4, 2026.** | M |
| 5 | P1 | **The idle-session cap (and Claude effort/thinking restarts) kill sessions running background agents/commands** and leave those agents "Running" in the record forever (`engine.rs:856`, `retire` never calls `end_tasks`). **Fixed November 4, 2026.** | S |
| 6 | P1 | **`fail_thread` and `Exited` never clear approvals or `compacting`** → dead cards, and a queue that never drains after a compaction whose session died. **Fixed November 4, 2026.** | S |
| 7 | P1 | **Claude `send_message` overwrites a running self-started (wake) turn** (`claude.rs:749`) → orphan Running turn → `turn_completed` sees "others running" → status stuck Running. **Fixed November 4, 2026.** | S |
| 8 | P1 | **Lone UTF-16 surrogates** (`"\ud83d"`) in Claude's JSON lines make `serde_json` reject the whole line (`claude.rs:106`); a dropped `task_notification`/`tool_result`/`result` leaves agents, rows or the turn running. **Fixed November 4, 2026.** | S |
| 9 | P1 | **stderr drain stops at the first non-UTF-8 byte** (`process.rs:178-179`); the CLI then blocks once the 64 KB pipe fills → session hangs. **Fixed November 4, 2026.** | S |
| 10 | P1 | **Journal data loss after a torn write or a stale journal**: appends go after the torn fragment / after a stale-generation header, so everything appended later is discarded on the next load (`chat_store/src/lib.rs:175-199, 230-262`). **Fixed November 4, 2026.** | S |
| 11 | P1 | **Host Claude session env leaks into chats**: a dev build launched from Claude Code passes `CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`, messaging socket etc. to every chat's `claude` (T3 `47f2c8d29`). **Fixed November 4, 2026.** | S |
| 12 | P1 | **`ToolReply` has no drop fallback** (`tools.rs:71`): any path that drops it leaves Codex/Claude waiting on the tool call forever. **Fixed November 4, 2026.** | S |

Full prioritized list with files: §5.

---

## 1. T3 server fixes since `3b95e78` / `125b619`, checked against our code

### 1.1 Process lifecycle, transport, framing

| T3 commit | Case | Ours | Evidence / failure / fix |
|---|---|---|---|
| `5ffe04593` "a Claude agent stops when the server that started it dies" (`ClaudeAdapterV2.ts:359` `CLAUDE_GROUP_WATCH_SCRIPT`; comment: "the CLI finishes its turn after its pipes close") | Parent dies mid-turn → CLI keeps working, then the next launch resumes the same session beside it | ❌ | Quit: `on_app_quit` (`applets/chat/src/chat/mod.rs:130`) → `ChatService::shutdown` (`chat_runtime/src/service.rs:756`) only *sends* `Message::Shutdown`; the app exits before session threads run `Process::stop` (`process.rs:204`), and `Drop for Process` (`process.rs:228`) doesn't run at exit. Crash: nothing. **Failure:** quit during a Claude reply → `claude` finishes the turn headless (tools run, files change) and appends to the transcript; next launch `recover()` marks the turn interrupted, the user sends, we `--resume` while the orphan may still write → forked/duplicated transcript, actions the user never saw. **Fix:** (a) a watchdog per spawned group: spawn via `/bin/sh -c '{ trap "" TERM; read -r _ <&3; kill -TERM 0; sleep 5; kill -KILL 0; } … & exec "$@" 3<&-'` with fd 3 a pipe only we hold (or a tiny Rust re-exec), so the group dies when our process does; (b) on quit, `kill(-pgid, SIGTERM)` every live session directly from `shutdown()` (bounded wait). Same treatment for Codex (verify whether `app-server` aborts on stdin EOF mid-turn; T3 only does it for Claude). |
| `1aa717967` agent-browser/Chrome no longer outlive the agent | Grandchildren survive | 🟡 | `Process::stop` returns as soon as the leader exits within the grace (`process.rs:216-218`) and never signals the group, so background shells/MCP servers left in the group survive. **Fix:** always `kill(-pgid, SIGTERM)` after the leader exits (the pgid can't be reused while members exist). |
| `34cfd2484` a failed write leaves requests hanging | Writer error | ✅/🟡 | Writer thread exits on EPIPE (`transport.rs:73`); pending requests then wait for reader EOF or `REQUEST_LIMIT` 60 s (`codex.rs:18`). Bounded, but up to 60 s. Could mark `closed` and drain `pending` from the writer on error. |
| `7769d709c` bound pending requests after stdout closes | stdout EOF while process lives | ✅ | Reader drains `pending` on EOF (`transport.rs:103-109`; `claude.rs:120-125`) after a fixed 50 ms exit-status wait. |
| `b88da9139` drain final notifications before retiring a dead process | Ordering of last events vs exit | ✅ | `Exited` is pushed by the reader after the last line (`transport.rs:109`). |
| `2ce31853d` say why the app-server exited | Exit reason | ✅ | `exit_reason` uses the code and last stderr line (`codex.rs:534`, `claude.rs:530`). |
| `060c332c4` warn when a notification fails to decode / `997e3f37f` turns with an unlisted error code stayed running (strict schema decode dropped `turn/completed`) | Decode failures | ✅ | We read field by field (`codex.rs` header); unknown `codexErrorInfo` can't drop events. But an *unparseable JSON line* is dropped with only a `log::warn` (`transport.rs:97`, `claude.rs:106`) – see §2.4 (lone surrogates). |
| `30b9c4a95` / `2ad6712c6` / `5e2a331bc` / `febd3777c` cutting text mid-emoji; "Codex rejects a turn/start with a lone surrogate and never answers it" (`CodexAdapterV2.ts:450`) | Unicode truncation | ✅ (outbound) / ❌ (inbound) | Our text is Rust `String` (always valid) and `clip` cuts by `char` (`codex.rs:57`, `claude.rs:193`). **Inbound** lone surrogates from Claude are a real gap (§2.4). |
| `6016aac5c` Claude's commands run Electron apps as Node | `ELECTRON_RUN_AS_NODE` | ✅ | `process.rs:158`, `titles.rs:259`. |
| `47f2c8d29` Claude threads joined the Claude session that launched T3 (`provider/Drivers/ClaudeHome.ts:50`) | Host session env inherited | ❌ | `process::spawn` removes only `ELECTRON_RUN_AS_NODE` (`process.rs:158`). **Failure:** Macklin or an agent runs the app from a Claude Code terminal (`cargo run`, `bundle` checks, `live_claude` tests) → every chat's `claude` inherits `CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_CODE_MESSAGING_SOCKET/TOKEN`, `CLAUDE_EFFORT`, … and acts as a child of that session (wrong session id, effort, messaging). **Fix:** `env_remove` T3's list (`CLAUDECODE, CLAUDE_CODE_SESSION_ID, CLAUDE_CODE_HOST_SESSION_ID, CLAUDE_CODE_CHILD_SESSION, CLAUDE_CODE_SESSION_ATTENDED, CLAUDE_CODE_MESSAGING_SOCKET, CLAUDE_CODE_MESSAGING_TOKEN, CLAUDE_CODE_EXECPATH, CLAUDE_CODE_DESKTOP_APP_VERSION, CLAUDE_EFFORT, CLAUDE_PID, CLAUDE_AGENT_SDK_VERSION`) in `process::spawn` and `titles::run`. Consider the analogous `CODEX_*` thread/sandbox vars when launched from Codex. |
| `ddfc4a92e` `CLAUDE_CODE_ENTRYPOINT` | Entry point id | ⚪ | D3 deliberately doesn't set it. |
| `24c80f34a` `ENABLE_TOOL_SEARCH=auto` costs 10× cache writes | Settings env | ⚪ | Only if the user's settings set it; our ~24 KB of tool schemas would be affected. Note only. |
| `8d94203c1` / `c9d3f7c9f` `--settings` merge, every `--add-dir` | Launch flags | ✅ | `launch_args` (`claude.rs:424-480`) builds one `--settings` and loops `read_dirs`. |
| `638947e7d` text generation saved throwaway transcripts | `--no-session-persistence` | ✅ | `titles.rs:140`; probes too (`claude.rs:1512`). |
| `65117965b`, `797bcb08e` version detection after failed probe | Version | ✅/⚪ | Version from `initialize` (`codex.rs:522`, `claude.rs:720`). |
| `da3f97299`, `123e5ba06` login-shell probe hangs | Startup | ✅ | `login_path` has a 4 s timeout and kills the shell (`process.rs:25,46`). |

### 1.2 Interrupts and Stop

| T3 commit | Case | Ours | Evidence / failure / fix |
|---|---|---|---|
| `7195b6995` stopping a Claude turn hung without an ack (`interrupt` now `timeoutOption("10 seconds")`) | No `control_response` to `interrupt` | ❌ | `ClaudeSession::call(Interrupt)` blocks the session thread up to 60 s (`claude.rs:816`); every other call (Respond, Steer, the next Send) waits behind it. |
| `6b1245cce` "Stop always completes, and an agent that ignores it can be force stopped" (`CLAUDE_STOP_CONFIRM_TIMEOUT_MS = 10_000` at `ClaudeAdapterV2.ts:350`; `PROVIDER_INTERRUPT_TIMEOUT_MS = 15s` at `ProviderSessionManager.ts:61`) | Provider acks but never ends the turn | ❌ **P0** | `ChatEngine::interrupt` (`chat_model/src/engine.rs:901-927`) only emits `ProviderCall::Interrupt` with `Pending::Other`; the turn ends solely on `TurnCompleted`. A `Done(Err)` just sets `out.error` (`engine.rs:1351`). **Failure:** Claude ignores/loses the interrupt (held tool call, MCP call our side never answers, compaction, a CLI bug) or Codex's turn already ended but we missed `turn/completed` → chat shows Working forever; pressing Stop again repeats the same no-op; only quitting recovers (`recover()` on reload). **Fix (M):** in the engine, arm a stop deadline when Interrupt is sent (via a `Pending::Stop { thread, turn }` and an app timer like `limits::start`): if no `TurnCompleted` within ~10 s, finish the turn locally as Interrupted (stream flags off, running steps failed, queue held) and retire the session (kills the process group) so the next Send resumes cleanly. Optionally show "Force stop" after 10 s as T3 does. |
| `5f2c27e70` Stop ends a run whose provider turn already finished | Engine running, provider idle | ❌ | Codex: `active_turn` is `None` → `Interrupt` returns `Done(Ok)` (`codex.rs:664-672`) and nothing ends the engine's turn. Covered by the same deadline fix. |
| `6d12bb1e9` Stop during a restart left the thread stuck | Stop while session starts | 🟡 | Interrupt queues behind the start on the session thread (`service.rs:174-180`); for Claude the queued `SendTurn` runs first, then `interrupt` reaches a CLI that may not have started the query yet → interrupt can be a no-op and the reply runs to the end. Same deadline fix; also skip a queued `SendTurn` when an Interrupt for that thread is queued behind it. |
| `6919aa4cf` late subagent interrupts froze other threads (requests on the reader) | Blocking reader | ✅ | Calls run on the session thread, never on the reader (`service.rs:174`). But a `turn/interrupt` to a child that never answers blocks that session's other calls for 60 s. |
| `fbc6a0815`, `725ada6ea` Stop stops subagents / ended roots leave turns | Stop scope | ⚪ | D13: Stop spares background agents by design. |
| `7d87be359` interrupts by an agent say "by user" | Wording | ⚪ | |

### 1.3 Approvals, questions, elicitations

| T3 commit | Case | Ours | Evidence / failure / fix |
|---|---|---|---|
| `13c7de296` "approvals still appear after many stopped Codex turns" (`packages/effect-codex-app-server/src/protocol.ts:360` `releaseResolvedRequest` on `serverRequest/resolved`) | Codex settles requests itself when a turn ends; handlers hold slots | ❌ **P0** | We ignore `serverRequest/resolved` (not in `handle`, `codex.rs:740-866`). `active_requests` is decremented only in `respond` (`transport.rs:150`). Requests Codex resolves itself (turn failed/aborted, non-blocking `requestUserInput` with `isBlocking: false`, auto-review decisions, child-thread turns ending) never decrement and stay in `State.waiting`. After 32 leaks, **every** server request gets `-32001` (`transport.rs:181-187`), including `item/tool/call` → app tools fail, approvals silently refused. Also the card stays (engine never gets `RequestResolved`). **Fix (S):** handle `serverRequest/resolved {threadId, requestId}`: find the `Waiting` whose `rpc == requestId`, remove it, `active_requests -= 1` (add `Connection::release(id)`), emit `RequestResolved { decision: Cancel }`. Also drop a turn's `waiting` entries at its `turn/completed`. |
| `41588d452` approval cards close when Claude withdraws the request | `control_cancel_request` | ✅ | `claude.rs:945-959`. |
| `b7e802bde`, `e2bb9e63e` approval feedback routed to the requesting agent; subagent questions reach a busy parent | Requests from agents | ❌ **P0** | `turn_completed` does `state.approvals.clear()` (`engine.rs:1989`). Requests from **background** Claude agents (their `can_use_tool` arrives while or after the parent turn runs, `turn` = parent's or `""`, `claude.rs:1402`) and from Codex **child threads** (`turn` = child's turnId, `codex.rs:869-874`) are wiped when the *parent's* turn ends, while the CLI still waits on them. **Failure:** a background agent asks to run a command; the main reply finishes; the card disappears; the agent hangs until the user presses Stop (which `settle_all(Cancel)`s). **Fix:** clear only approvals whose `turn_id == Some(turn)` and which the driver has actually settled; have drivers emit `RequestResolved` for what they cancel (Codex via `serverRequest/resolved`; Claude via `control_cancel_request`, already done). Keep others. |
| `ff55c19ba` Claude MCP elicitations on the approval card | Elicitation | ✅ | `claude.rs:1489-1500`. |
| `5eebf77b3` command approvals show the command | Display | ✅ | `claude.rs:1461-1466`. |
| `5927111c6` Codex glob permission requests shown as command approvals | Permissions kind | ✅ | Separate `ApprovalKind::Permissions` (`codex.rs:902`). Response defaults `scope: "turn"` for Accept – matches schema (`PermissionGrantScope` = turn/session). |
| `867112cda` agent questions answerable after a restart | Questions persisted | ❌ (known) | Approvals live in `ThreadState.approvals`, not stored. Still open from the Oct 28 audit. T3's model: a persisted question is answered by a new user message after restart. |
| `08a40a9d6`, `625b9ac5c`, `4524eeeaa` question/link-card edge cases | UI | ⚪ | |
| `0a455d725` fail Claude turns waiting for unsupported mod input (`system/ui_panes` with `focus_requested_id`) | Mod holds a tool call forever | ❌ P2 | Unhandled (`claude.rs` ignores `ui_panes`); a Claude Code mod that wants its terminal pane holds the turn forever (only matters if Macklin installs such mods). Fix: fail the turn with T3's message and close the process. |

### 1.4 Turns, streaming, items

| T3 commit | Case | Ours | Evidence / failure / fix |
|---|---|---|---|
| `54d0a161b` reject Codex turns owned by an earlier run (turn/start can return the active turn: in 0.166 `turn/start` on an active turn *steers* it; `TurnStartParams.turnTrigger` "ignored when this request steers an already-active turn") | turn/start returns an old turn id | 🟡 P2 | `Pending::Send` with an id of an already-finished turn leaves the chat in `Starting` (`engine.rs:1257-1262`: status set to Running only if not finished; nothing resets Starting). Rare (needs engine-idle/Codex-busy divergence). **Fix:** if the returned turn is already finished, `fail_thread` or set Idle; pass `clientUserMessageId` (new in 0.166) = our message id so retries are idempotent. |
| `87b36c77f` preserve partial answer messages (`MessagePhase`: `commentary` / `partial_answer` / `final_answer`) | Several agentMessages per turn | 🟡 | Every `agentMessage` becomes a reply message (`codex.rs:140-144`); `phase` is ignored. Fine for display; T3 treats `commentary` as interim. Matters for notifications/notes picking "the reply" and for `strip_echoed_reminder`. |
| `7a03a7418` messages cut by a restart stay marked streaming | Recovery | ✅ | `recover()` (`engine.rs:2246`), `Insert` (`engine.rs:601`). |
| `65aaf972a`, `647bd148b`, `553203c57` perf of streamed replies / history | Perf | ⚪ | |
| `f021c21da`, `028ed851d` tool-output images; generated images | `mcpToolCall` image content, `imageGeneration` item | ❌ P2 | `normalize_item` drops `imageGeneration` (and `subAgentActivity`, `sleep`, `hookPrompt`, `enteredReviewMode`) (`codex.rs:228`); `mcpToolCall` output/images not shown. |
| `9b7208832` show why Codex hooks stopped a turn (`hook/completed` with `run.status == "stopped"`, `CodexAdapterV2.ts:4583`) | Hook stop reason | ❌ P2 | `hook/completed` ignored; a turn a hook stopped ends "Completed"/"Interrupted" with no reason. |
| `4e08e9d14`, `a6aca345d` names/titles | ⚪ | | |
| `eee9525fe`, `86b7dc6bf` truncated task output / titles broken characters | ⚪ (T3's own truncation) | | |
| `3a9640c3e`, `eb565e13a`, `25dde99a5` NotebookEdit name; Claude edit diffs; failed advisor calls shown completed | Tool rows | ✅ / ✅ / 🟡 | `describe_tool` (`claude.rs:227`). `server_tool_use` results arrive inside the assistant message, never as a `user` `tool_result`, so those rows are finished only by `finish_turn` (as Completed even if they failed). |
| `469afd8b5` commands that exit 0 shown failed | Status | ✅ | Codex `status` field used. |

### 1.5 Resume, fork, rewind, compaction

| T3 commit | Case | Ours | Evidence / failure / fix |
|---|---|---|---|
| `bc8d02ffd` preserve interrupted Claude context after revert | Rewind then stop | ✅ | Fixed Oct 28 (`RuntimeEvent::Anchor`, `engine.rs:1427`). |
| `0c6c721ae` Claude threads revert to the message after a /compact | Rewind across a compaction | ✅ | The compaction turn records the `compact_boundary` uuid as its anchor (`claude.rs:1001-1013`), so "Edit from here" on the message after it resumes at the boundary. |
| `ff73c4c2e` forked Claude threads keep their compaction chain | CLI-side (SDK 0.3.284) | ✅ | Claude 2.1.318 ≥ that fix. |
| `3f4889658` native forks after an undo copied later turns | Fork after rewind | ✅ | Forks pass the turn's anchor as `--resume-session-at` (`claude.rs:473-480`). Chats without anchors can't fork (documented). |
| `5b55036f8` a fork's first /compact compacts inherited history | ✅ | Compact runs on the forked session. | |
| `a445272c7` Codex threads open in another client ("already has an active writer", -32600; `CodexAdapterV2.ts:352`) | Writer lock | 🟡 P2 | `thread/resume` error → `fail_thread` with Codex's raw text (`codex.rs:600-615`), never a silent fresh thread (good: `thread_missing` doesn't match it). But our own restart path can race: `StartSession` replaces a handle and the old app-server stops only after its queued calls + 2 s grace (`service.rs:174-182`, `apply` 620-631) while the new one already calls `thread/resume`. Map the error to T3's message; on retire→start of the same Codex thread, wait for the old process to exit first. |
| `9c8942480`, `ba962f2d2` fork/revert of a Codex thread archived outside T3 (`thread/unarchive` then retry) | Archived thread | ❌ P2 | Our `thread/resume`/`fork`/`revert` fail with "session … is archived" → chat error. Retry once after `thread/unarchive`. |
| `61c3794c3` imported Claude sessions; `--session-id` of an existing transcript fails "already in use" | ⚪ | No CLI-session import. `history` check (`engine.rs:869`) avoids `--session-id` reuse. | |
| `fe867b86c`, `572cf7427` Claude MCP registration timeouts; retry for resumed turns | 🟡 | Our SDK server answers at once; a user MCP server that stalls Claude's start hits `START_LIMIT` 30 s (`claude.rs:45`) → "didn't answer initialize in time" error, no retry. | |
| `b6c326d12`, `79f3ee139`, `7f17f5153`, `f0ec7398d`, `d5b921ce4` idle compaction edge cases | ✅ | Quiet compactions (`engine/idle.rs`); `prompt_cache` reset only on `TurnStarted` (`engine.rs:1378`); Unqueue clears `held` (`engine.rs:514`). | |
| `ad068d7c9` (pre-125b619) steer during compaction | ✅/❌ | `skip_compaction` (`engine/idle.rs:153`) – but if the compaction never starts (session died, see §2.2 `compacting`), the skipped message waits forever. | |

### 1.6 Subagents and background work

| T3 commit | Case | Ours | Evidence / failure / fix |
|---|---|---|---|
| `709cfb3a1` Claude subagents left by a stopped process no longer stay Running | Process gone | ✅ for `Exited` / ❌ for retire | `Exited` → `end_tasks(Stopped)` (`engine.rs:1508-1515`). But **`retire()` never ends tasks**, and a retired session's later events are ignored by generation (`engine.rs:1361`). |
| `6049196c5` a queued provider switch no longer ends background work; `9acb76929` follow-ups without killing background agents | Restarts with background work | ❌ **P1** | The idle cap counts a chat with background agents/commands as idle (`engine.rs:856` checks only `busy()` and approvals). Opening a 4th chat retires the LRU "idle" one → kills its running background agents (`Process::stop`) while `meta.subagents` stay `Running` forever ("Waiting on 2 subagents", unloadable never true, badge wrong). Same via `configure` restarting an idle Claude session on effort/fast/thinking change (`engine.rs:962-965`) and via the auto-compact key change. **Fix:** exclude chats with `!background.is_empty()` or active non-chat subagents from the cap; in `configure`, defer the restart while background work runs (as for busy); and make `retire` call `end_tasks(Stopped)` when it actually kills such a session. |
| `bb221f0e1`, `692dd9ce6`, `371e9451e`, `531cee6f1`, `4dff7de3f` Claude wake runs (absorbed wakes, cooldowns, held queue) | Self-started turns | ✅/🟡 | Self-started turns get an id on their first `stream_event`/`assistant` (`claude.rs:982-997`); a held queue isn't sent by a wake (`drain` checks `held`, `engine.rs:1012`). But see §2.1 #7 (send overwrites a self-started turn). |
| `4f8b6eef5` foreground forks shown finished at once (placeholder result) | Agent row | 🟡 | The `Agent` tool row completes on its immediate `tool_result`; the subagent record follows task events, so only the row's "Ran a subagent" is early. |
| `11adcb0e2` resume Codex parents after native children finish | Parent wake | ❌ P2 | When Codex background children finish after the parent turn ended, nothing wakes the parent (T3 starts a continuation). Parity item. |
| `ef515949d`, `b7add5a06`, `a27ec88bf` subagent effort; dev servers per thread | ⚪/🟡 | | |

### 1.7 Retries, limits, usage

| T3 commit | Case | Ours | Evidence / failure / fix |
|---|---|---|---|
| `740de0e64` retry Codex capacity failures with empty input (`CODEX_CAPACITY_MAX_RETRIES = 5`, `CodexAdapterV2.ts:159`) | `serverOverloaded` / capacity | ❌ P2 | The turn fails; the user re-sends. |
| Claude `system/api_retry` (`ClaudeAdapterV2.ts:9254`) | Retry notice | ❌ P2 | Ignored (`claude.rs:1165` handles only status/compact). The chat looks frozen during API retries. Map to the existing "Retrying: …" notice. |
| Codex `error` with `willRetry: true` | Retry notice | 🟡 **bug** | The notice is upserted with `turn: None` (`engine.rs:1446`), so `turn_completed` (which finishes only activities of that turn, `engine.rs:2028`) never completes it → a "Retrying: …" row stays Running forever (then "failed" after a reload). Pass `Some(last)` as its turn. |
| `c3f5e363e` stale usage limits | ✅ | `codex_merge` (`codex.rs` state `rate_limits`). | |
| `63b0e3d82` don't arm days-old recoveries (`MAX_OVERDUE_ARM_MS` 24 h, `UsageLimitRecoveryWorker.ts:15`) | Old resume-at-reset | ❌ P2 | `UsageLimitStop::due` has no cap (`chat_model/src/limits.rs:191`); opening the app a week later sends "Continue where you left off." Add the 24 h cap. |
| `e496db3a5` a task cancelled as its limit lands no longer resumes | Stop vs limit | ✅ | Resume is opt-in (`limit_recovery`); a manual send clears it (`engine.rs:667`). |
| `95414cf1a`, `935818e42`, `88f611368`, `d52ee1b23`, `84547b988`, `b8851fbc8` | Usage accounting / gateways | ⚪ | |

### 1.8 Persistence and recovery (T3's are SQLite; ours compared by case)

| T3 | Case | Ours | |
|---|---|---|---|
| `97548db62` retry writes after brief locks; `1a3f1459b` show the DB error | Write failures | 🟡 | `persist_loop` logs and drops on error (`service.rs:262-266`); nothing tells the user a chat stopped saving. |
| `eee8ed4f2`, `293669d75` partial backups | ⚪ | | |
| Torn writes (no T3 equivalent) | | ❌ P1 | §2.5. |

---

## 2. Independent review of our drivers and engine

### 2.1 State-machine holes

1. **Stop with no ending (P0).** See §1.2. Also `Pending::Other` hides which call failed, so a failed `StopTask` and a failed `Interrupt` look the same.
2. **`fail_thread` doesn't clear approvals (P1).** `engine.rs:2105-2165`. Paths: `Exited` while busy (`engine.rs:1508`), `Started(Err)`, `Turn(Err)`, `Compact` failure. Cards stay; answering says "no longer waiting" (`engine.rs:929-931`) and the card never goes away until some later turn completes. **Fix:** `state.approvals.clear()` + `ThreadChange::Requests` in `fail_thread`, and on `Exited` even when not busy.
3. **`compacting` never reset when the session dies (P1).** `compact_as` sets `state.compacting = true` (`engine.rs:1000`) and only `TurnStarted` or a `Compact` `Done(Err)` clear it. If the session exits (or the Compact effect is `Cancelled`, `engine.rs:1228`) between the request and `TurnStarted`: `drain` returns early forever (`engine.rs:1012`), `skip_compaction`'s message is never sent, `unloadable` stays false, and the **next user turn's `TurnStarted` is labelled a compaction** (`engine.rs:1375-1377`). **Fix:** reset `compacting`/`auto`/`skipping` in `fail_thread` and on `Exited`; treat `Cancelled` for `Pending::Compact` like `Done(Err)`.
4. **`Cancelled` is swallowed for every pending kind (P2).** `engine.rs:1228`. `Pending::Send` → status stays `Starting` forever; `Pending::Steer` → the steered message (already removed from the queue by `SteerQueued`) is lost; `Pending::Rewind` → nothing. `Cancelled` comes from `service.rs:633-636` when the handle is gone/mismatched and from a failed start (then `Started(Err)` covers Send). **Fix:** Send → `fail_thread`; Steer → requeue at 0; Compact → as #3.
5. **Claude send overwrites a self-started turn (P1).** `send_message` sets `active_turn = Some(new)` unconditionally (`claude.rs:745-760`). If a wake run (or a steer answered as its own turn) has just begun – driver emitted `TurnStarted{A}` but the engine was idle when the user pressed Send – turn A is never completed: `finish_turn` only finishes the current `active_turn`. `turn_completed(B)` then sees `others` running (`engine.rs:1980`) and keeps the chat **Running forever**; Stop finishes B only. **Fix:** in `send_message`, if `active_turn` is `Some(old)`, either reuse it (send the message with `priority: "next"`, return `old`) or `finish_turn(old, Interrupted)` first. Engine-side safety: `turn_completed` should not count turns that started before the completed one as "others".
6. **`/compact` for Claude** uses the same `send_message` (`claude.rs:819-822`) → same overwrite; also it doesn't check `is_closed()` before emitting `TurnStarted`, unlike `SendTurn` (`claude.rs:781`). If the CLI died ≥50 ms earlier, the `TurnStarted` is ignored (session already removed by `Exited`), but `Done(Ok)` leaves `compacting` set (#3).
7. **Interrupt ordering for Claude prestart/Send (P2).** §1.2 `6d12bb1e9`.
8. **Steer after Stop (P2, to verify).** A Claude steer sent with `priority: "next"` that the turn hadn't consumed may be answered as a new turn right after the interrupted `result` → the chat starts replying again after Stop. Verify with the CLI; if so, track un-consumed steers and interrupt the follow-up.
9. **Child approvals vs parent turn (P0).** §1.3.

### 2.2 Process exit and session lifecycle

- **Quit/crash orphans (P1)** – §1.1 `5ffe04593`.
- **`Process::stop` skips the group when the leader exits** – §1.1.
- **The service keeps a dead session's handle** after `Exited` (engine forgets it, `engine.rs:1509`; service `sessions` keeps it until the next `StartSession` replaces it, `service.rs:625-627`). Harmless (calls fail fast), but the session thread and its `Process` (zombie until `stop`) linger. Could retire on `Exited`.
- **Start blocking:** a Claude launch can loop (missing session → new; rejected flag → retry) each with `START_LIMIT` 30 s (`claude.rs:691-715`) – up to minutes with the chat in `Starting`; Stop can't cut it (queued behind the start). Acceptable, note only.

### 2.3 Cancellation races / double send

- Client ids dedupe sends (`engine.rs:627`) and limit resumes (`engine.rs:2214`) ✅.
- Codex steer race: "turn" in the error text → `Steered(Ok(false))` → requeued + drained (`codex.rs:650-660`, `engine.rs:1298-1307`) ✅; any other error mentioning "turn" is also treated as a miss (loose match, P2).
- `ensure_session` key change while busy defers the restart (`engine.rs:961`) ✅.

### 2.4 Framing, partial lines, encoding

- Partial last line at EOF is processed (`read_until`) ✅; no line-size cap (T3 caps at 128 MB, `protocol.ts` `MAX_INCOMING_MESSAGE_BYTES`) – a runaway line grows a `Vec` without bound (P2).
- **Lone surrogates (P1).** Claude Code is JavaScript; when it truncates a string by UTF-16 units (Bash/MCP tool output, task output tails, descriptions) `JSON.stringify` emits `"\ud83d"` alone. `serde_json` rejects lone surrogate escapes when decoding to `Value`, so the whole NDJSON line is dropped with a warning (`claude.rs:105-108`). Dropped `user` `tool_result` → row stays Running, output and anchor lost; dropped `task_notification` → agent Running forever; dropped `result` → turn never ends (Working forever). **Fix:** on a parse error, rewrite unpaired `\uD800–\uDFFF` escapes to `�` and parse again (a small byte scanner), in both `claude.rs` and `transport.rs`.
- **stderr reader (P1).** `BufReader::lines()` stops at the first invalid UTF-8 line (`process.rs:178-179`). From then on nobody reads stderr; once 64 KB more is written the CLI blocks in `write(2)` → the whole session hangs. Inherited stderr of MCP servers or hooks can carry arbitrary bytes. **Fix:** `read_until(b'\n')` + `String::from_utf8_lossy`, never break except on EOF.

### 2.5 Persistence write races / corruption

- **Torn journal line (P1).** `read_files` stops replay at the first bad line but records `journal_len` = the whole file (`chat_store/src/lib.rs:180-192`); `append` then writes *after the torn fragment* without a newline (`lib.rs:247-255`). The first new line is glued to the fragment, replay stops there next time, and **every line appended since is lost** on the next load (recovered on a clean quit only because `flush()` snapshots from memory). **Fix:** on load, if replay stopped early, truncate the journal to the last good offset (or snapshot at once).
- **Stale journal after a crash between snapshot and journal reset (P1).** Header generation ≠ snapshot → `journal_len = 0` (`lib.rs:193-196`), but the stale file isn't replaced; `append` (`known.journal_len == 0`) writes a fresh header *at the end of the stale file*. The next load reads the first (stale) header and discards the whole journal, new lines included. **Fix:** when the header mismatches, rewrite the journal with a fresh header before the first append (or `fs::write` instead of append when `journal_len == 0`).
- Persistence errors are only logged (`service.rs:262`, `289`): a full disk silently stops saving (P2: surface once per chat).
- Snapshot vs buffered appends is ordered correctly (`service.rs:282-288`) ✅.

### 2.6 Unbounded memory

- Codex `State.items` stores every item for the session's life, including 20 KB diffs and 6 KB outputs (`codex.rs:809`); only file-change approvals read it. Keep only `fileChange` items, and drop a turn's items at `turn/completed` (P2, S).
- Claude `child_tools` entries for agents that never return results (`claude.rs:1366`) are never cleared (small).
- `transport` `pending` waiters of timed-out requests stay in the map (`transport.rs:138-142`; `claude.rs:158`) (tiny).
- Codex `children` grows per spawned agent (tiny).

### 2.7 Tool calls

- **`ToolReply` without a drop fallback (P1).** `chat_runtime/src/tools.rs:71`. The app host spawns `reply.send(task.await)` (`app/src/app_tools/host.rs:65`); if the inner gpui task is dropped/cancelled, or a future tool path forgets to answer, Codex's `item/tool/call` / Claude's `mcp_message` waits forever (the agent's turn never ends; Stop may not help for Claude, which can wait on the call). **Fix:** `impl Drop for ToolReply` that answers `ToolResult::failed("The tool stopped without answering.")` if not sent (make `send` take the closure out of an `Option`).
- Tool calls in flight at Stop are not cancelled; Codex abandons them, Claude may wait (feeds P0 #1).

### 2.8 Error surfacing

- Unknown Claude control requests get an error (`claude.rs:1502`) ✅; unknown Codex server requests `-32601` (`codex.rs:947`) – note 0.166 adds `currentTime/read` and `attestation/generate` server requests (probably gated; `-32601` is fine but worth a log line).
- Codex `warning`, `configWarning`, `deprecationNotice`, `guardianWarning`, `mcpServer/startupStatus/updated` (failed MCP servers) are dropped silently (§3).

---

## 3. Protocol features since `125b619` relevant to chat parity

### Codex app-server (0.166 schema: 85 notifications, 11 server requests)

| Feature | Ours | Note |
|---|---|---|
| `serverRequest/resolved` | ❌ | P0 (§1.3). |
| `turn/plan/updated`, `item/plan/delta` (live plan checklist) | ❌ | We only show `plan` items. T3 renders a todo list (`CodexAdapterV2.ts` `turn/plan/updated`). |
| `thread/goal/updated` / `cleared`, `thread/goal/set/get/clear` (goals; `ThreadGoalStatus` active/paused/blocked/usageLimited/budgetLimited/complete) | ❌ | Parity feature (`/goal`), T3 `cc0b86ddf`, `42ca7c001`. |
| `model/rerouted {fromModel,toModel,reason: highRiskCyberActivity}` | ❌ | Reroute notice; T3 records the turn's actual model. |
| `model/safetyBuffering/updated`, `model/verification`, `turn/moderationMetadata` | ❌ | Safety buffering UI ("showBufferingUi"). |
| `warning`, `guardianWarning`, `configWarning`, `deprecationNotice` | ❌ | Show as notices (cheap). |
| `item/autoApprovalReview/started|completed`, `autoApprovalReview/strictReviewRequired` (Auto mode's reviewer) | ❌ | Auto mode decisions are invisible; T3 shows them. |
| `hook/started|completed` | ❌ | P2 (stop reason). |
| `thread/status/changed` (`active` + `waitingOnApproval`/`waitingOnUserInput`, `systemError`) | ❌ | Could cross-check stuck states; `systemError` currently unseen. |
| `thread/closed` (Codex unloads an idle thread and kills its terminals without completing their command items, `CodexAdapterV2.ts:4824`) | ❌ | Background-terminal command rows stay Running. |
| `thread/settings/updated` | ❌ | Model/effort changes Codex made. |
| `mcpServer/startupStatus/updated` | ❌ | MCP status view. |
| `item/reasoning/textDelta`, `summaryPartAdded` | 🟡 | Summary parts concatenate without a separator while streaming (`codex.rs:815-826`; fixed at completion). |
| `item/fileChange/outputDelta` / `patchUpdated` | ❌ | Live patch progress. |
| `item/commandExecution/terminalInteraction`, `process/*`, `thread/backgroundTerminals/*` | ❌ | Background terminals (T3 lists/terminates them). |
| New item types `subAgentActivity`, `sleep`, `imageGeneration`, `hookPrompt`, `enteredReviewMode/exitedReviewMode`, `functionCallOutput` | ❌ | Dropped by `normalize_item`. |
| `agentMessage.phase` (commentary/partial/final) | 🟡 | §1.4. |
| `turn/start.clientUserMessageId`, `additionalContext`, `turnTrigger`; `turn/steer.clientUserMessageId` | ❌ | Idempotent turns; context could go in `additionalContext` instead of text. |
| `requestUserInput.isBlocking` | ❌ | Non-blocking questions should not block; they resolve via `serverRequest/resolved`. |
| Permissions response `strictAutoReview`, `scope` default `turn` | ✅ | |
| `account/rateLimits/updated` | ✅ | |
| `thread/name/updated` | ⚪ | We generate titles. |

### Claude Code (2.1.318; strings checked in the binary)

| Feature | Ours | Note |
|---|---|---|
| `system/api_retry {attempt,max_retries,retry_delay_ms,error_status,error}` | ❌ | P2 notice. |
| `system/model_refusal_fallback` and `system/informational` (level ≠ info) (`ClaudeAdapterV2.ts:9216`) | ❌ | Refusal-fallback notice ("switched to …"). |
| `system/ui_panes` focus requests | ❌ | P2 (§1.3). |
| `--forward-subagent-text` (new flag: subagent text and thinking as `assistant`/`user` messages with `parent_tool_use_id`) | ❌ | Our agents' chats get whole messages only (`child_message`); this flag would stream subagent text. Check whether it changes what arrives today before adopting. |
| `--exclude-dynamic-system-prompt-sections` | ⚪ | Cache reuse across machines; not needed. |
| `--replay-user-messages` | ⚪ | Would give us the user message's saved uuid (better anchors for a reply stopped before output). |
| `control_cancel_request` | ✅ | |
| `stop_task`, `perTaskStopAffordance`, `agentProgressSummaries`, `background_tasks_changed` | ✅ | Present in 2.1.318. |
| `get_context_usage` window vs threshold (`159a914d6`, `7fd859aee`: 2.1.305 reports a 150k window as a 117k threshold) | 🟡 | We read `rawMaxTokens` as window (`claude.rs:1240`); check the popover's "compacts at" against `maxTokens`. |
| Questions surviving restart | ❌ | Known. |
| MCP status (`mcp_status`) | 🟡 | Requested only in tests; no UI. |

---

## 4. Installed CLI versions

- **codex-cli 0.166.0** (docs/D2 cite 0.163.0). `excludeTurns` still exists on `thread/resume`; `dynamicTools`, `approvalsReviewer`, `turn/steer {expectedTurnId}`, `thread/fork {lastTurnId}` unchanged. Behaviour change that matters: **`turn/start` on an active turn steers it** (returns the active turn); new `clientUserMessageId`; `serverRequest/resolved` is emitted (T3's recorded 0.156 transcripts already show it after approvals, `testkit/fixtures/tool_call_restricted_granular/codex_transcript.ndjson:47`); new server requests `currentTime/read`, `attestation/generate`. The minimum stays 0.160; nothing we send was removed.
- **Claude Code 2.1.318** vs `TESTED = "2.1.302"`: same minor, so `version_notice` (`claude.rs:215`) is silent. Hidden flags and control subtypes we rely on are still in the binary (`resume-session-at`, `permission-prompt-tool`, `sdkMcpServerManifests`, `perTaskStopAffordance`, `agentProgressSummaries`, `get_context_usage`, `stop_task`, `background_tasks_changed`). New: `--forward-subagent-text`, `--exclude-dynamic-system-prompt-sections`, `api_retry`, `model_refusal_fallback`, `ui_panes` events. T3 now builds against SDK 0.3.316 (`apps/server/package.json:37`). Recommend re-running the live smoke test (`tests/live_claude.rs`) on 2.1.318 and bumping `TESTED`; update D2's 0.163 → 0.166.

---

## 5. Prioritized fix list

| Pri | Item | Size | Files |
|---|---|---|---|
| **P0** | Stop deadline: after Interrupt, if no `TurnCompleted` in ~10 s, finish the turn locally (Interrupted) and retire the session; Claude `interrupt` request with a 10 s timeout instead of 60 s; optional Force stop **Fixed November 4, 2026** (no Force stop button). | M | `chat_model/src/engine.rs` (`interrupt`, new `Pending::Stop`, timer command), `chat_runtime/src/claude.rs:812-817`, `codex.rs:664-672`, app timer (`applets/chat/src/chat/limits.rs`-style), tests in `engine/tests.rs` + fakes (`bin/fake_claude.rs`: ignore interrupt) |
| **P0** | Don't blanket-clear approvals at turn end; clear only the completed turn's, keep agents'/children's **Fixed November 4, 2026.** | S–M | `engine.rs:1989`, `codex.rs:869-874` (record child thread), `claude.rs:1402` |
| **P0** | Handle Codex `serverRequest/resolved` (remove waiting, release the request slot, `RequestResolved`); drop a turn's waiting entries at `turn/completed` **Fixed November 4, 2026.** | S | `codex.rs` `handle`, `transport.rs` (add `release(id)`), `bin/fake_codex.rs` |
| P1 | Process-group watchdog (group dies with the app) + kill groups on quit; signal the group even when the leader exited **Fixed November 4, 2026.** | M | `chat_runtime/src/process.rs`, `service.rs:756` (`shutdown` waits/kills), `titles.rs` |
| P1 | Idle cap and restarts must not kill background work; `retire` ends tasks it kills **Fixed November 4, 2026.** | S | `engine.rs:842-899`, `engine.rs:937-977` |
| P1 | `fail_thread`/`Exited` clear approvals and `compacting`/`auto`/`skipping`; `Cancelled` handled per pending kind **Fixed November 4, 2026.** | S | `engine.rs:1228`, `1508-1515`, `2105-2165` |
| P1 | Claude `send_message`/`/compact` never orphan an active turn; engine "others running" ignores older orphans **Fixed November 4, 2026.** | S | `claude.rs:745-760`, `819-822`; `engine.rs:1980` |
| P1 | Tolerate lone surrogate escapes in NDJSON (sanitize and retry) **Fixed November 4, 2026.** | S | `claude.rs:105`, `transport.rs:97` (shared helper) |
| P1 | stderr: lossy line reading, never stop draining **Fixed November 4, 2026.** | S | `process.rs:175-189`, `titles.rs` |
| P1 | Journal: truncate after a torn line; rewrite a stale-generation journal before appending **Fixed November 4, 2026.** | S | `chat_store/src/lib.rs:175-262`, `chat_store/src/tests.rs` |
| P1 | Scrub Claude host-session env (T3's list) **Fixed November 4, 2026.** | S | `process.rs:151-165`, `titles.rs:250-260` |
| P1 | `ToolReply` answers on drop **Fixed November 4, 2026.** | S | `chat_runtime/src/tools.rs:71-81` |
| P2 | Codex retry notice gets its turn id (stale "Retrying" row) **Fixed November 4, 2026.** | S | `engine.rs:1446` |
| P2 | Claude `api_retry`, `model_refusal_fallback`, `informational`; Codex `warning`/`guardianWarning`/`configWarning`/`deprecationNotice`/`model/rerouted` as notices **Fixed November 4, 2026.** | S | `claude.rs:1165`, `codex.rs:740-866` |
| P2 | Usage-limit resume: 24 h overdue cap **Fixed November 4, 2026.** | S | `chat_model/src/limits.rs:191` |
| P2 | `Pending::Send` with an already-finished turn leaves `Starting`; pass `clientUserMessageId` **Fixed November 4, 2026.** | S | `engine.rs:1251-1276`, `codex.rs:626-648` |
| P2 | Codex items map: keep only file changes, clear per turn **Fixed November 4, 2026.** | S | `codex.rs:809` |
| P2 | Codex "active writer" message; wait for the old app-server before resuming the same thread; `thread/unarchive` retry **Fixed November 4, 2026.** | S | `codex.rs:600-615`, `service.rs:620-631` |
| P2 | Hook stop reasons (`hook/completed`), `thread/closed` terminalizing command rows **Hook reasons fixed November 4, 2026; `thread/closed` not needed (the engine ends a turn's running rows with it).** | S | `codex.rs` |
| P2 | Live plan (`turn/plan/updated`), goals, image items, auto-review rows, MCP startup status, capacity retry, parent wake after Codex children **Fixed November 4, 2026**: live plan, image items (inline in the reply too), MCP startup status, parent wake, goals, auto-review rows, capacity retry. | M–L | `codex.rs`, `chat_model` types/timeline, pane |
| P2 | Questions survive restart (persist; answer by next message, as T3) **Fixed November 4, 2026** (approvals not kept, as in T3). | M | `engine.rs`, `chat_model/src/types.rs`, store |
| P2 | Surface persistence failures once per chat; cap incoming line size (128 MB) **Fixed November 4, 2026.** | S | `service.rs:255-300`, `transport.rs:85`, `claude.rs:95` |
| P2 | Bump `TESTED` to 2.1.318 after a live smoke run; D2 → 0.166 **Fixed November 4, 2026** (the smoke run is initialize only, no model call; every flag and control subtype found in the binary). | S | `claude.rs:47`, `docs/native-chat.md` |

---

## 6. Final pass (November 5, 2026)

An adversarial pass over the merged engine and runtime after the features and visuals waves landed (steering is now the default follow-up, so its edge cases were re-checked). Each §2 item, as it stands:

| §2 item | Status |
|---|---|
| 2.1 #1 Stop with no ending; `Pending::Other` hides which call failed | Fixed (Stop's deadline). Failed calls now say what failed ("Couldn’t stop the reply: …", "…stop the task", "…change the goal"). |
| 2.1 #2 `fail_thread` keeps cards | Fixed November 4 (questions kept, answered by message). |
| 2.1 #3 `compacting` never reset | Fixed November 4. |
| 2.1 #4 `Cancelled` swallowed | Fixed November 4; a cancelled steer after Stop now waits in the composer. |
| 2.1 #5, #6 Claude send / `/compact` orphan a turn | Fixed November 4. |
| 2.1 #7 Stop while a reply is starting | Fixed: the interrupt is sent again once `turn/start` (or Claude's send) answers with the turn (T3 `6d12bb1e9`); the deadline backs it. A queued `SendTurn` isn't skipped. |
| 2.1 #8 Steer after Stop (Claude answers an unread steer as a new turn) | Fixed: that turn is stopped as it starts (`stop_follow_up`); a steer the reply missed after Stop waits in the composer for both providers. |
| 2.1 #9 Child approvals vs parent turn | Fixed November 4. |
| 2.2 Quit/crash orphans; group signalled after the leader exits | Fixed November 4. |
| 2.2 Service keeps a dead session's handle | Fixed: `Exited` retires it. |
| 2.2 Start blocking | Deferred (note only, as the audit says). |
| 2.3 Codex steer miss matched on "turn" | Deferred: a loose match only sends the message as the next one, which is what a miss needs. |
| 2.4, 2.5, 2.7 | Fixed November 4. |
| 2.6 Codex items; transport/Claude waiters of timed-out requests | Fixed (items November 4; waiters now). Claude `child_tools` of agents that never answer and Codex `children` stay: small, deferred. |
| 2.7 Tool calls in flight at Stop | Deferred: Codex abandons them; Claude's are covered by the deadline. |
| 2.8 Unknown Codex server requests | Unchanged (`-32601` is the right answer). |

New in this pass: **each reply stopped gets its own deadline** (a reply stopped within 10 s of an earlier stop had none, and could stay Working; found by the scenario test); **Stop on a Codex goal at work pauses the goal** (T3 `cc0b86ddf`).

T3 server fixes since `125b619` not classified above (`git log 125b619..67eebaca2` over `apps/server` and the provider packages, filtered for fixes and the providers, minus commits already named in these audits):

| T3 commit | Case | Ours |
|---|---|---|
| `8ab098a4a` held queues release agent and scheduled messages once a run completes | Wakes, scheduled runs, limit resumes and answers by message stuck behind a held queue | Fixed: the first goes once a reply completes. |
| `c15e49a77` older pending questions stay answerable | Cards outlive a paged history window | ⚪ Our cards aren't paged. |
| `251834c16` retain measured usage after a steered query exits | Claude usage across a steer | ✅ The meter reads `get_context_usage` after each result. |
| `737afe24b` retry unstarted runs after recovery | A message sent just before a crash | ⚪ The closed-mid-reply banner offers Continue. |
| `36dac688a` restart continuations respect a parent's stop | Delegated wakes after Stop | ✅ A wake into a held (stopped) chat waits until a reply completes. |
| `ce9e01640` interrupted scheduled runs stay busy | Schedule state | ✅ A run is "Ran" once sent. |
| `a732caa7d` Steer keeps the queued message's model | Per-message model | ⚪ Queued messages carry no model. |
| `ec9d994f0` changing Claude effort re-sent the model | Launch flags | ✅ An effort change restarts; the model isn't re-sent. |
| `4ce54d46e` turns started on a provider instance being replaced | Restart race | ✅ A new session waits for the old one (November 4). |
| `655766566`, `260297b55`, `fd63914c7`, `c0ec87a55`, `90f0158e6` | Deploy waits, managed Codex, running as root, instances, attribution | ⚪ |

