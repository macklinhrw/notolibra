# Chat applet vs T3 Code: parity audit

October 28, 2026. Read-only audit of the native Chat applet (`native/crates/app/src/chat`, `chat_model`, `chat_runtime`, `chat_store`) against T3 Code main at [`125b619`](https://github.com/pingdotgg/t3code/tree/125b61954dbba5822a8108c8ca47a4846b4b4328) (Oct 28). The native chat last read T3 at `3b95e78` (Oct 22); upstream has 767 commits since. `.repos/t3code` was moved to `125b619` for this audit.

Legend: ✅ parity · 🟡 partial · ❌ missing · ⚪ deliberate deviation / not relevant to a notes vault · ➕ native-only · **[NEW]** = landed in T3 after `3b95e78`. T3 paths are relative to `.repos/t3code`; native paths to `native/crates`.

## 1. Bugs and doc/code mismatches (verified)

1. **Claude rewind, then a stopped or failed turn, resumes at the wrong point.** After "Edit from here", `meta.start.resume_at` is cleared only when a turn *completes* (`chat_model/src/engine.rs:1634`). If the next turn is stopped or fails after Claude wrote to its transcript, and the session then restarts (effort change, crash, app restart) before any turn completes, `--resume-session-at` branches from the old anchor and the model loses that turn. T3 fixed the same case in `bc8d02ffd` [NEW]. Narrow, size S. **Fixed October 28, 2026** (docs/native-chat.md, dated entry): the start is dropped once the session saves an entry past it (`RuntimeEvent::Anchor`), forks included; a reply stopped before Claude saved anything keeps it.
2. **Idle chats never leave memory.** `Command::Unload` is handled in `engine.rs:366`, but nothing in `app/` sends it. docs/native-chat.md:364 and :924 say unviewed chats unload after 5 minutes. Only the 3-idle-session cap applies. **Fixed October 28, 2026:** the hub unloads a chat no pane has shown for 5 minutes (`app/src/chat/unload.rs`), and `Unload` refuses chats with anything under way (`ChatEngine::unloadable`); `NOTOLIBRA_CHAT_TEST=unload`.
3. **Fixed October 28, 2026** (`app/src/chat/pane/position.rs`; docs/native-chat.md, Status). **Scroll position is not kept per chat.** docs/native-chat.md:403 says "The offset is saved per thread"; `ChatPane::open_thread` always sets `FollowMode::Tail` (`app/src/chat/pane.rs:306`).
4. **Fixed October 28, 2026** (`workspace/chat_context.rs` `chat_workspace_state`, `app/src/chat/pane/share.rs`). **`<workspace_state>` is never sent.** `pane.rs:468` passes `workspace: None` for every send; the projection exists in `chat_model/src/context.rs:560`. `list_tabs` partly covers it.
5. **Fixed October 28, 2026** (`app/src/chat/pane/drafts.rs`). **Draft images aren't persisted**, though D10 says images up to 4 MB are kept with drafts (Status, line 838: "Images stay in memory").
6. **`brain-chat-message:`, `brain-terminal:`, `brain-tasks:` links** are not handled anywhere in `app/src` (already listed as not done under M3). **`brain-chat-message:` (and `brain-chat:`) fixed October 28, 2026** (`chat_model::links`); the other two remain.
7. **Fixed October 28, 2026.** **native/README.md is stale:** its Chat "Not yet" paragraph lists app tools, chat list and notifications as missing, and it says Claude skills come from `reload_skills` (they're read from disk, native-chat.md:805).

## 2. Composer

| Feature | T3 | Native |
|---|---|---|
| Editor | Tiptap, code-block language picker (`apps/web/src/components/ComposerPromptEditorTiptap.tsx`) | ✅ note editor in compact mode with live preview |
| `@` mentions | files, folders, **other threads** [NEW `4ab7084aa`], machines (`chat/useComposerMenuItems.ts`) | ✅ notes, PDFs, books, code, terminals, web tabs, **chats** (October 28, 2026: a chip with the chat's title, link and conversation note) |
| `$` skills | ✓; skill chip opens a details popover [NEW `278588a61`] | ✅ skills (`chat_model/src/skills.rs`); ❌ popover |
| `/` commands | /model, /plan, /goal, provider's own commands, `showSkillsInSlashMenu` | 🟡 /model, /new, /compact, /usage + skills; **Claude custom/plugin commands from `initialize.commands` not listed** |
| Attachments | images (HEIC, SVG [NEW]), any file, folders, PDFs to Claude as documents [NEW `532023a24`] | ✅ **Fixed October 28, 2026** (`app/src/chat/pane/attach.rs`, `chat_model/src/attachments.rs`): any file or folder dropped, pasted or picked, from the vault or not; copied to `files/<chat>/`, named by path; PDFs to Claude as documents within T3's budget; 50 MB a file, refusals shown. Was: images only, other drops silently ignored |
| Model picker | rail, search, favourites, hide/reorder models, new-model badges [NEW], ⌘1–9 / ⌘⇧↑↓ | 🟡 rail, search, favourites; no keyboard nav, hiding, ordering or badges |
| Traits | effort, fast, thinking, context window; effort as words/bars [NEW] | ✅ |
| Permission modes | Supervised, Auto-accept edits, **Auto** (Claude `auto`, Codex `auto_review`), Full access | ✅ **Auto added October 28, 2026** (Codex `auto_review` ≥ 0.164.0, Claude `auto` ≥ 2.1.111, offered only there); ⚪ Ask first = read-only sandbox (native-chat.md, D2) |
| Permission chip on composer [NEW `bd84b1781`] | shown when not the default | ✅ **October 28, 2026** (`app/src/chat/pane/keys.rs`): shown when it differs from the new-chat default; click or ⇧⌘A opens the choices |
| Plan mode | now "legacy", off by default | ⚪ declined (ai-chat.md:110) |
| Follow-ups | **steer by default** [NEW `b808f7fc6`], `followUpBehavior`, ⌘↩ sends the other way | 🟡 Enter queues; steer via queue row or ⇧⌘↩; no setting |
| Steer during compaction [NEW `ad068d7c9`] | skips the compaction | ✅ **October 28, 2026** (`chat_model/src/engine/idle.rs` `skip_compaction`): Send now/⇧⌘↩ during any compaction, or Send during the quiet idle one, stops it and sends next; was refused |
| Queue row [NEW `92e645032`] | Send now, Edit, Remove; reordering removed | ✅ Edit, Steer, ×; ➕ drag reorder kept |
| Drafts, prompt history ↑/↓ | ✓ | ✅ (`pane/drafts.rs`) |
| Prompt stash ⌘S (`ComposerStashMenu.tsx`) | ✓ | ❌ |
| Send to several models (`useMultipleModelSend.ts`) | ✓ | ❌ |
| Send in background / send and new chat | ⌘↩ / ⌥⌘↩ | ❌ |
| Type or paste anywhere focuses composer | ✓ | ✅ October 28, 2026 (while the chat itself has focus) |
| Narrow layout | grouped controls [NEW] | ✅ |

## 3. Timeline and messages

| Feature | T3 | Native |
|---|---|---|
| Markdown, highlighting, math | react-markdown, @pierre/highlights [NEW], math off by default | ✅ ➕ wiki links, callouts, `==` |
| **Code-block actions** Copy / Wrap / Run in terminal (`chat/MarkdownCodeBlock.tsx`) | ✓ | ❌ select + ⌘C only |
| Tables | Copy as Markdown/CSV | 🟡 no copy menu |
| Mermaid | ✓ with expand | ⚪ code until notes render Mermaid (native-chat.md:394) |
| `<details>`, inline HTML render dialog, MCP App frames | ✓ | Inline visuals ✓ (November 1, 2026: drawn natively in the explainer format, [native-chat.md](../native-chat.md) → Visuals in replies); `<details>`, the full-screen dialog and MCP App frames ❌ |
| Images in replies | gallery, zoom | 🟡 lightbox has no zoom |
| Audio, viewer for any shared file, office/epub/sqlite previews [NEW] | ✓ | ⚪ open in app readers or system app |
| File links | ✓ | ✅; 🟡 `:line` targets |
| Chat links, Copy prompt link, Copy thread chip [NEW `0affd28db`] | ✓ | ✅ October 28, 2026: `brain-chat:` / `brain-chat-message:` links open from notes, chats and ⌘K; Copy link in the row menu and a message's meta row; 🟡 a pasted link stays a link, not a chip |
| Work rows | grouped summaries ("Read 5 files") | 🟡 per-kind icons, but "N earlier steps" |
| Reasoning, turn folds, handoffs [NEW] | ✓ | ✅ |
| Compaction row "Compacting for 12s", quiet auto-compactions [NEW] | ✓ | ✅ **October 28, 2026**: one "Compacting for 12s" row at the end while any compaction runs; the app's own are quiet (no Working, no notification) and titled "Compacted before the cache expired" / "before sending" |
| Diffs | diff panel (⌘D, split/stacked); step diffs open in it [NEW `441a4ebd6`] | 🟡 inline unified diff per step; changed-files card has no diff view |
| Rewind with file revert | checkpoints restore files | ⚪ conversation only (product-design.md:904) |
| Fork, copy, timestamps | ✓ + `timestampFormat` | ✅; ❌ 12/24 h setting |
| Cite | chip with comment + back-link (`AssistantSelectionToolbar.tsx`) | ✅ October 28, 2026 (`pane/cite.rs`): citation chip, optional comment, back-link marking the passage; 🟡 comment not editable after saving |
| **Find in chat ⌘F** (`chat/ThreadFindBar.tsx`) | ✓ | ❌ |
| Minimap, Scroll to end | ✓ | ✅ |
| Chat state at timeline end (`ThreadNow.tsx`) [NEW `bd3287b64`] | status, background work, queue, waiting subagents move to the timeline's foot; only approvals/questions stay on composer | ✅ **October 28, 2026** (`app/src/chat/pane/status.rs`, the list's last row): background line and queue at the end, "Scroll to end · 2 queued"; approvals, questions, tab requests, rewind, /usage, limits, Cite, errors stay on the composer. No native "Subagent waiting" case (agents' requests reach the parent) |
| Approvals inline on their row [NEW `1f8530ec3`] | + "Why am I being asked this?" | ⚪ kept on the composer (requests carry no step id; one place for what needs an answer); ✅ "Why am I being asked this?" in Full access chats (October 28, 2026) |
| Questions with 1–9 keys | ✓ | ✅ |
| Background work shows newest activity [NEW] | ✓ | ✅ October 28, 2026: the agent's newest progress on the line |
| Goals line, `/goal` | ✓ | ❌ |
| Dev-servers panel [NEW `a27ec88bf`] | ✓ | 🟡 details card Background → Stop |

## 4. Providers and session runtime

| Feature | T3 | Native |
|---|---|---|
| Providers | 10 drivers (`apps/server/src/provider/builtInDrivers.ts`): Codex (+ hub), Claude, Cursor, Grok, Fx [NEW], OpenCode, Antigravity (Gemini), Pi, Muse, ACP Registry | 🟡 Codex + Claude; ACP left open (D1). Most useful additions: OpenCode (any/local model), Gemini via ACP |
| In-app sign-in | ✓ | ⚪ local CLI logins only |
| Health/version/updates | periodic refresh, advisories, "Update everything" | 🟡 one probe on open + version notice |
| Import CLI sessions started outside the app | `nativeSessions`, `claudeHistoryWorker.ts` | ❌ |
| Live rate limits | Codex `account/rateLimits/updated`, Claude usage events | ✅ October 28, 2026: both into the engine; gauge from 80% and windows in the meter's popover |
| Usage-limit recovery (Resume / Snooze at reset) | `UsageLimitRecoveryBanner.tsx`, worker | ✅ October 28, 2026: banner, Resume at reset, Snooze until reset, stored and fired at launch too |
| Usage & cost page ⌘U | ✓ | ❌ |
| Start/resume/fork/rewind, interrupt | ✓ | ✅ (see bug 1); 🟡 Stop spares background agents by design (D13) |
| Approvals, elicitations | ✓; feedback routed to the requesting subagent [NEW] | ✅ |
| Questions survive restart [NEW `867112cda`] | ✓ | ❌ lost on app restart |
| App tools | own MCP server; schemas cut ~⅓, tools merged, instructions −60% [NEW] | ✅ ➕ in-process tools; 🟡 ~24 KB of tool text every turn, no deferral |
| User MCP servers | passthrough + MCP Apps widgets | ✅ passthrough; ❌ MCP Apps, MCP status view |
| Compaction | manual + idle compaction before cache expiry [NEW] (`IdleCompactionService.ts`) | ✅ manual, meter; ✅ **October 28, 2026** idle compaction for Claude and Codex (`chat_model/src/engine/idle.rs`, `app/src/chat/idle_compact.rs`): Settings → Chat "Compact idle chats" (When you return default, Before the cache expires, Never), 200k threshold, Claude's reported cache lifetime, Codex 30 min; replaced the 70-minute banner |
| Plan checklist | live `turn/plan/updated` | 🟡 work-log steps only |
| Codex goals, background terminals | ✓ | ❌ |
| Reroute / refusal-fallback notices | ✓ | ❌ |
| Retries | Claude `api_retry`, Codex capacity retry [NEW], app-server recovery [NEW] | 🟡 next Send restarts with resume; no auto retry |
| Streaming | `responseStreamingMode` | ✅ |
| Custom instructions setting | ✓ | 🟡 CLAUDE.md / AGENTS.md only |

## 5. Orchestration

| Feature | T3 | Native |
|---|---|---|
| Subagents, lineage, details card | ✓ | ✅ D13 (`app/src/chat/pane/agents.rs`) |
| Workflows with phases | ✓ | 🟡 treated as one agent |
| Background work / waiting | ✓; Working counts only awaited work [NEW] | ✅; 🟡 held-queue wake case unchecked |
| **Agent-facing chat tools** (`delegate_task`, `t3_thread_*`, `t3_queue_*`, wait, completion wake) | ✓ | ✅ October 28, 2026 (`app_tools/chats.rs`; docs/native-chat.md, dated entry): `start_chat`, `send_to_chat` (others' chats after the user allows), `read_chat`, `search_chats`, `wait_for_chat`, `stop_chat`, completion wake by T3's rules; ❌ `t3_queue_*` |
| Switch provider mid-chat with handoff; merge fork back | ✓ | ⚪/❌ provider fixed after first message (native-chat.md:600) |
| Scheduled tasks | interval, fixed time, webhook | ✅ October 28, 2026: interval and time of day, new chat or one chat, T3's catch-up, deferred at usage limits, dialog from the chat list + details card, `schedule_chat`/`manage_schedules`; ⚪ webhooks (nothing receives them) |
| Notifications | mailbox, badge, 4 modes, in-app toasts | ✅ system + chime; 🟡 no in-app toast/badge |
| Settlement | auto-settle N days, per-chat toggle, snooze presets [NEW], settle on PR merge | 🟡 fixed 3 days, manual settle |

## 6. Chat list and threads

| Feature | T3 | Native |
|---|---|---|
| Pin, settle, rename, delete, search, statuses, drag reorder | ✓ | ✅ (`app/src/chat/pane/chat_list.rs`) |
| Archive, mark unread, undo | ✓ | ❌ |
| Sort setting | updated / created | 🟡 fixed |
| Working shelf on by default [NEW], project folders [NEW] | ✓ | ❌ shelf; ⚪ projects |
| **Generated titles**, regenerate, title instructions [NEW] | ✓ | ❌ first message (`chat_model/src/instructions.rs:63`); matters more here since titles name conversation notes |
| Search messages across chats, ⌘K [NEW `bb7783e29`] | ✓ | ✅ October 28, 2026: background index of every chat; list Messages section with snippets; ⌘K Chats kind |
| Keyboard sidebar, F6 areas [NEW] | ✓ | ❌ |
| Worktrees, git, PRs, source control | ✓ | ⚪ vault, not a repo |
| Terminal drawer, preview browser | ✓ | ✅ ➕ real signed-in browser with tab ownership, visible terminals |
| Export/share, remote, mobile | guest share [NEW], ssh/tailscale, mobile app | ⚪ conversation notes are the export; remote deferred |

## 7. Settings and keybindings

Native Settings → Chat has five rows (`app/src/settings_dialog.rs:226-263`): new-chat model, new-chat permissions, notifications, streaming mode, Claude auto-compact size.

Missing T3 chat settings (`packages/contracts/src/settings.ts`): `chatWidth` (native fixed at 680 px), `sendShortcut`, `followUpBehavior` [NEW default steer], `showSkillsInSlashMenu`, `timestampFormat`, `effortDisplay` [NEW], code `wordWrap`, `threadTitleInstructions` [NEW] / title model, `idleCompaction` [NEW] (✅ October 28, 2026, `chatIdleCompaction`), `notificationMode` / in-app notifications, `snoozePresets` [NEW], auto-settle days, `customInstructions`.

Native chat binds ⌘L, ⌘C and composer keys (Enter, ⇧Enter, ⇧⌘↩ steer, ⌥↑ edit queued, ↑/↓ history, 1–9 answers). Missing from `packages/shared/src/keybindings.ts`: new chat, ⌘F find, model picker ⌘⇧M, effort ⌘⇧E, mode ⌘⇧A, stash ⌘S, send-alternate ⌘↩, send-and-new ⌥⌘↩, previous/next chat ⌘⇧[ ], pin, settle, copy reference, ⌘1–9 jump, ⌘U usage, F6 areas, custom keybindings.

**October 28, 2026** (`app/src/chat/pane/keys.rs`; docs/native-chat.md, dated entry): ⌘F find (earlier that day), new chat ⌘N (inside the chat pane; New note elsewhere), previous/next ⇧⌘[ ⇧⌘], model picker ⌥⌘/ (⇧⌘M maximizes the pane), effort ⇧⌘E, permissions ⇧⌘A, jump ⌥⌘1–9 (⌘1–9 switch workspace tabs), ↑↓↵ Esc in those menus, type or paste into the composer. Still missing: stash, send-alternate, send-and-new, pin, settle, copy reference, ⌘U, F6, custom keybindings, ⌘-held jump hints.

## 8. Native-only (➕)

Notes, PDF and book chips with reading position; web pages and marked areas; ⌘L from every reader and the terminal; conversations as vault Markdown notes; Electron import; the app-tools catalogue (D14) with tab/terminal ownership and `request_tab`; Tasks tools and Ask chat; reorderable queue; notification chime; Settle shelf.

## 9. Ranked gaps for a daily notes assistant

| # | Gap | Size |
|---|---|---|
| 1 | Bug fixes: Claude rewind resume point (bug 1), wire `Unload`, per-chat scroll restore | S |
| 2 | Find in chat (⌘F), including folded work | M |
| 3 | Generated chat titles + regenerate + title instructions (titles name the notes) | S–M |
| 4 | Code-block Copy/Wrap; table Copy as Markdown/CSV | S |
| 5 | Follow-up behaviour setting (T3 now steers by default), ⌘↩ alternate, steer past compaction | S |
| 6 | ✅ Chat keyboard shortcuts: new, next/prev, model picker, effort, permissions, ⌘1–9, type-to-focus (October 28, 2026; ⌥⌘/ and ⌥⌘1–9 where T3's keys clash) | S–M |
| 7 | ~~Search messages across chats in the list and launcher~~ done October 28, 2026 | S–M |
| 8 | ~~Rate limits: live meter, near-limit warning, Resume/Snooze at reset~~ done October 28, 2026 | M |
| 9 | ✅ Permission chip on the composer + Auto mode (October 28, 2026) | S |
| 10 | ✅ Attach any file (PDF as document, SVG, outside the vault); stop silently dropping them (October 28, 2026) | M |
| 11 | ~~`@`-mention chats; Copy chat / prompt link; Cite as chip with back-link~~ done October 28, 2026 | M |
| 12 | ✅ Idle compaction for both providers (replace the 70-min banner) (October 28, 2026) | S–M |
| 13 | Diff view for a turn's changed files and step diffs | M |
| 14 | ✅ Agent-facing chat tools (delegate, read, search, wait on chats) and scheduled chat runs (October 28, 2026) | M–L |
| 15 | Move chat state to the timeline's end, approvals inline (T3's Oct 26 layout); grouped work summaries — ✅ state at the end (October 28, 2026); approvals kept on the composer by choice; grouped summaries not done | M |

Just below the cut: Claude custom `/` commands (S), questions/approvals surviving restart (S–M), list archive/snooze/undo/mark unread (S–M), smaller per-turn tool text (S–M), Claude `api_retry` notices (S), importing outside CLI sessions (M), usage and cost page (M), OpenCode or Gemini via an ACP driver (L).
