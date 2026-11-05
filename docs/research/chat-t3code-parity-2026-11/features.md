# Chat applet vs T3 Code: client features and interaction behaviour

November 4, 2026. Read-only audit of the native Chat applet's **client features and what happens when the user does X**, against T3 Code main **`67eebaca2`** (Nov 5, 2026). The previous audit (`~/.t3/worktrees/ai-second-brain/t3-fc7055de/docs/research/chat-t3code-parity-audit.md`, Oct 28) was against `125b61954`; T3 has 694 non-merge commits under `apps/web` and `packages` since. Visual styling and the provider/server runtime are covered by other audits and only touched where they change behaviour.

Paths: **T3** relative to the T3 checkout (`…/scratchpad/t3code`); **ours** relative to `native/crates/` in the worktree unless they start with `docs/`. Line numbers are as of today.

Legend: ✅ parity · 🟡 partial · ❌ missing · ⚪ deliberate deviation or not relevant to a notes vault · ➕ ours only.

Decisions respected (docs/product-design.md, docs/native-chat.md): approvals stay on the composer, not inline (native-chat.md Oct 28 "state at the end"); queued messages after a restart return to the composer rather than being held for Resume (product-design.md:923); rewind never reverts files (product-design.md:922); plan mode declined; visuals drawn natively, no full screen yet (product-design.md:1409, "open for review"); "Run in terminal" on code blocks not offered (native-chat.md Oct 28 code-block entry); ⌥⌘[ ⌥⌘] / ⌥⌘1–9 / ⌥⌘/ instead of T3's keys (keymap Q7, `app_core/src/keymap/defaults.rs:773-793`); math on (notes need it; T3 now defaults `mathRenderingEnabled: false`, `packages/contracts/src/settings.ts:526`); context meter on (T3 moved it to Labs → Legacy, off by default, `settings.ts:469`, `docs/user/composer.md` "Commands and skills").

---

## 1. The previous audit's ❌/🟡 items, re-verified

| Prev. item | Ours now | T3 now | Evidence |
|---|---|---|---|
| §1.6 `brain-terminal:` / `brain-tasks:` links | ❌ still | n/a | `native/README.md:1535` "Not yet" |
| `$` skill chip details popover | ❌ | ✅ unchanged | no popover in `applets/chat/src/chat/pane/context.rs`; T3 `apps/web/src/components/chat/SkillInlineText.tsx` |
| `/` commands: Claude's own commands | ❌ — commands are read only for `$name` dispatch, never listed | ✅ + **new** `/side`, `/btw` (side chats), `/goal`; provider commands filtered by `/compact` availability | ours `chat_runtime/src/claude.rs:721`, `applets/chat/src/chat/pane/composer_menu.rs:42-55`; T3 `apps/web/src/components/chat/useComposerMenuItems.ts:218-290` |
| Model picker keyboard, hide/reorder, badges, ⌘1–9 | 🟡 ↑↓↵Esc in the search now ✅; hide/reorder ❌, ⌘1–9 in picker ❌, ⇧⌘↑↓ provider ❌, new-model badges ❌ | ✅ + **new**: model and effort in one control (`c96c1b69f`), "Show more" row and stays open until dismissed (`2359643cf`), opens at final height (`cfe28f064`) | ours `applets/chat/src/chat/model_picker.rs:450-469`; T3 `ComposerModelEffort.tsx`, `packages/shared/src/keybindings.ts:213-214,227-231` |
| Follow-up behaviour setting, ⌘↩ opposite | 🟡 unchanged: Enter queues, Send now / ⇧⌘↩ steers; no setting; ⌘↩ in the composer is the note editor's Insert blank line | ✅ default **steer** (`settings.ts:474`), ⌘↩ opposite while running (`keybindings.ts:184`), send button shows queue vs steer icon, ⌘ held flips it | ours `pane.rs:617-631`, `pane/queue.rs:175-205`, `app_core/src/keymap/defaults.rs:557`; T3 `docs/user/composer.md` "Send while the agent is working", "Queued messages" |
| Prompt stash ⌘S | ❌ | ✅ (`ComposerStashMenu.tsx`, `useComposerStash.ts`, `keybindings.ts:181`) | ⌘S is free in `ChatPane` (`notes::Save` is `NotePane`-only, `defaults.rs:147`) |
| Multi-model send | ❌ | ✅ but now **Git projects only** (each model a worktree) | ⚪ mostly; T3 `docs/user/thread-sidebar.md` "Start in the background" |
| Send in background / send and new chat | ❌ (⌥⌘↩ is the note editor's Toggle task in the composer, `defaults.rs:592`) | ✅ `keybindings.ts:185-199` | — |
| Tables copy | ✅ fixed Oct 28 | ✅ (+ `9ceb949a0` formula pipes kept — ours copies the source, so ✅) | `applets/chat/src/chat/pane/block_actions.rs` |
| Code-block Copy/Wrap | ✅ fixed Oct 28 | ✅ (+ `b7ab02e0f` blank lines kept in lists/quotes/long fences — **verify ours**) | ours `chat/markdown_actions.rs` (per native-chat.md) |
| Mermaid | 🟡 visuals take `pre.mermaid` (Nov 1); a reply's ```` ```mermaid ```` fence is still code | ✅ `MarkdownMermaidCodeBlock.tsx` | docs/native-chat.md "Visuals in replies" |
| `<details>` in replies | ❌ | ✅ `MarkdownDetails.tsx` | — |
| HTML render full screen | ❌ (engineering default open for review) | ✅ `HtmlRenderDialog.tsx` | product-design.md:1409 |
| Lightbox zoom | 🟡 no zoom; no copy/save image | ✅ `ZoomableImage.tsx`, `ExpandedImageDialog.tsx`; copy/save data-URL images `b0aa468aa` | ours `pane/context.rs` (lightbox) |
| File links `:line` | 🟡 line dropped (Nov 1 link menu) | ✅ | docs/native-chat.md "A link's right-click menu" → Not yet |
| Pasted chat link → chip | 🟡 stays a link | ✅ `MarkdownThreadLink.tsx`, `composerInlineTokenPaste.ts` | native-chat.md Oct 28 search entry → Not done |
| Grouped work summaries | 🟡 "N earlier steps" | ✅ `packages/client-runtime/src/t3ToolSummary.ts` | `pane/work_log.rs:8` |
| Diff view for changed files / step diffs | 🟡 inline unified diff per step; changed-files card has none | ✅ diff panel ⌘D; Claude/ACP diffs open files `300101f7e` | `pane/work_log.rs` |
| 12/24 h timestamps | ❌ fixed 12 h in the timeline (`pane/select.rs:51-60`), 24 h in notes (`chat_model/src/note.rs:44`) | ✅ `timestampFormat` locale/12/24 (`settings.ts:55,507`); limit banner follows it (`a27b24616`) and shows the timezone (`689bdb82e`) | — |
| Cite comment editable after Save | 🟡 | ✅ pencil on the chip (`AssistantCitationChip.tsx`) | native-chat.md Oct 28 → Not done |
| Find in chat | ✅ fixed Oct 28 | ✅ + curly apostrophe folding `31564dece` (ours ❌, see §3) | `applets/chat/src/chat/find.rs:55` |
| Goals `/goal` | ❌ | ✅ goal line at timeline end, `/goal clear|pause|resume` | T3 `docs/user/composer.md` "Goals" |
| Questions survive restart | ❌ approvals live in `ThreadState` only | ✅ | `chat_model/src/engine.rs:70,596` (runtime audit's area) |
| Usage & cost page ⌘U | ❌ | ✅ + filter by provider/model `e6e2ab05c` | `keybindings.ts:177,232-238` |
| Custom instructions setting | 🟡 CLAUDE.md / AGENTS.md only | ✅ | no `customInstructions` anywhere in `native/crates` |
| Notifications: in-app toast, badge | 🟡 system + chime only | ✅ `notificationMode` off/notifications/sound/both (`settings.ts:260,354`); in-app toasts **off by default** (`settings.ts:357`); dock badge (`ThreadNotificationCoordinator.badge`) | `applets/chat/src/chat/notify.rs:1-8` |
| Settlement settings | 🟡 fixed 3 days (`chat_model/src/lifecycle.rs:9`), manual settle | ✅ `sidebarAutoSettleAfterDays` (`settings.ts:1250`), per-chat "Auto-settle behavior: Disabled", snooze presets, settle-drag ranges | `threadActionMenu.logic.ts:205-222` |
| Archive, mark unread, undo | ❌ | ✅ (+ `480eb8d21` unread sticks within 10 min; `f048a9b61` archiving expires older Undos) | `pane/chat_list.rs:1080-1117` (menu: Pin, Settle, Rename, Regenerate, Copy link, Delete) |
| Sort setting | 🟡 fixed (active by created/unsettled, `lifecycle.rs:116`) | ✅ `sidebarThreadSortOrder` updated/created (`settings.ts:67,504`) | — |
| Working shelf | ❌ | ✅ on by default (`settings.ts:493`) | — |
| Keyboard sidebar, F6 areas | ❌ chat list has no keyboard nav; F6 moves between panes app-wide (`defaults.rs:239`) | ✅ `docs/user/keyboard-focus.md` (↑↓ rows, Enter, F2 rename, ⇧F10 menu; F6 sidebar/conversation/composer/panels) | — |
| Plan checklist | 🟡 | ✅ | runtime audit |
| `t3_queue_*` tools | ❌ | ✅ | runtime audit |
| Held-queue wake case | 🟡 | — | runtime audit |

Previous §7 "still missing" keys, now: stash ❌, send-alternate ❌, send-and-new ❌, pin ❌, settle ❌, copy reference ❌, ⌘U ❌, F6 areas 🟡, **custom keybindings ✅** (`<support>/keymap.json`, `app_core/src/keymap/mod.rs:16,410-561`), ⌘-held jump hints ❌.

---

## 2. T3's current client surface, item by item

### 2.1 Composer

| Feature | T3 | Ours | Evidence (ours) |
|---|---|---|---|
| Rich Markdown editing | Tiptap; markers show at the caret; lists/quotes/headings; Shift+Enter continues a list; **Enter in a code block is a newline**; Tab/⇧Tab nest | 🟡 note editor compact mode (live preview, ⇧Enter = editor Enter so lists continue ✅); **Enter inside a fenced code block sends** | `pane.rs:1277-1298`; `note_editor/src/editor/view.rs:1094` |
| Send shortcut setting | `enter` / `mod-enter-multiline` / `mod-enter` (`settings.ts:471`) | ❌ Enter only | `pane.rs:1277` |
| Follow-up behaviour | steer default, opposite with ⌘↩, button shows the action | 🟡 see §1 | `pane/queue.rs:175` |
| Interrupt vs send button | Interrupt when draft empty and running; else send (queue/steer icon) | ✅ similar: Stop always while busy, Send (queue) when text | `pane/queue.rs:175-205` |
| `@` mentions | files, folders, threads, machines | ✅ ➕ notes/PDFs/books/code/terminals/web tabs/chats, meaning matches | `pane/context.rs:1-27`, `pane/mention_chats.rs` |
| Drag a thread into the composer; drop files on a sidebar row | ✅ (`threadContextDrag.ts`; thread-sidebar.md "Pin and reorder") | ❌ composer accepts Finder paths only; explorer drag ❌ (README:1535) | `pane/context.rs:960` |
| Copy/paste text with chips into another draft keeps them | ✅ `composerInlineTokenPaste.ts`, `dcf051e86` | ❌ a chip's record lives in the pane's map; pasted into another chat's draft it has none | `pane/context.rs:716-742` |
| Image chips at the cursor + shelf | ✅ (composer.md "Context in your message") | ❌ images only in the strip | `pane/context.rs` |
| `/` built-ins | /model, /plan, /default, /side, /btw, provider commands, skills | 🟡 /model, /new, /compact, /usage + skills | `pane/composer_menu.rs:42-55` |
| `/` doesn't open for paths, `$` not for prices | `deb5b3941`, `1ee024173` | 🟡 `/tmp/x.sh` opens an empty "No matching commands" menu (Enter still sends); `$5` opens "No matching skills" | `chat_model/src/skills.rs:124-146`, `pane/context.rs:401-404` |
| `showSkillsInSlashMenu` | ✅ (`settings.ts:478`) | ❌ always | — |
| Skill menu "loading" while skills arrive | `dc102e506` | 🟡 skills re-probed on menu open (`chat_runtime/src/service.rs:509`), no loading row | — |
| Attachments | 100 files, images 10 MiB/80 MiB total, others 50 MiB, HEIC→JPEG | ✅ 20 files, 8 images × 20 MB, 50 MB files; HEIC as file | native-chat.md Oct 28 attachments entry |
| **Large paste → text-file attachment** | ≥ 32 KiB (`packages/client-runtime/src/textPaste.ts:1`), or when it would exceed the limit; ⇧⌘V keeps it inline | ❌ any paste goes into the editor | — |
| **Message length cap** | 120,000 chars; longer drafts stay with a message (`ComposerPromptLengthValidation.tsx`) | ❌ no cap | `pane.rs:617` |
| Paste a Finder path / folder | `52d755f91` | ✅ | `pane/attach.rs` |
| Drafts per chat, survive restart | ✅ (`228e28950` old-format drafts load) | ✅ text, chips, ≤4 MB images, files | `pane/drafts.rs:1-13` |
| Prompt history ↑/↓ | ✅; **skips automation and agent user-role messages** (`composerPromptHistory.ts:126`, `5569a42bf`); only while the text is an unedited recall, caret on first/last visual line | 🟡 empty composer only ✅; **recalls wake notices, scheduled-run prompts and "Continue where you left off."** | `pane/composer_menu.rs:95-131` |
| Prompt stash ⌘S | ✅ | ❌ | — |
| Edit from here | prompt + attachments back, draft kept above | ✅ same (draft kept above, `pane/context.rs:723-726`) | `pane/message_menu.rs:83-101` |
| Queue rows | dashed at timeline end; Send now, **edit in place** (original stays queued, highlighted, ✓ saves, Cancel; ends if it starts) (`queuedMessageEdit.ts`, `7561c2e63`, `dd2842f23`, `07066c040`) | 🟡 at timeline end ✅, Send now/×/drag ✅; **Edit removes it from the queue at once and appends it to the composer** | `pane/queue.rs:74-85`, `pane/status.rs:221-260` |
| Queue edit blocked while a question is open | `fe507c5a1` | ❌ Edit (and a held queue's return) writes into the composer while it holds the question's answer | `pane/queue.rs:74-110`, `pane/questions.rs:53-69` |
| Requests wait while you type | `composerTypingGuard.ts` (1.5 s idle, focused composer) — `99d2651dd` | ❌ a question arriving mid-typing empties the composer into a stash and the next keystrokes/Enter answer it | `pane/questions.rs:53-69` |
| Held queue / Resume | held, Resume in an empty composer | ⚪ returns to the composer (product-design.md:923); "Continue" banner only for a reply cut off by quitting | `pane/queue.rs:97`, `pane/closed.rs` |
| Type/paste anywhere focuses composer | ✅ | ✅ | `pane/keys.rs:166-190` |
| Permission chip | ✅ | ✅ | `pane/keys.rs:236-280` |
| Model + effort one control | ✅ new | 🟡 two triggers (model, traits) | `pane.rs:1343-1354` |
| Effort labels/bars, hide Ultrathink (`85bd3f2a2`) | ✅ | ⚪/✅ no Ultrathink option in ours | `chat_model/src/models.rs` |
| Provider status banner with Refresh | `e27e12d9b` | ❌ the notice says "then check again" but has no button; re-probe only happens when the `/` menu opens | `applets/chat/src/chat/model_picker.rs:98-142`, `chat_runtime/src/service.rs:494-513` |
| Compact chip / compact-before-send | ✅ | ✅ | `pane/meter.rs`, native-chat.md idle compaction |
| Goals | ✅ | ❌ | — |
| Side chats `/side` `/btw`, Bring back | ✅ new `50c1c5dc5` | ❌ (Fork exists) | `pane/message_menu.rs:104-117` |
| Voice input | mobile | ⚪ | — |

### 2.2 Timeline

| Feature | T3 | Ours | Evidence |
|---|---|---|---|
| Markdown, code highlight, math | ✅ (math off by default) | ✅ ➕ wiki links, callouts | — |
| Code block Copy/Wrap; table copy | ✅ | ✅ | `pane/block_actions.rs` |
| `<details>`, Mermaid in replies | ✅ | ❌ / 🟡 | — |
| Visuals (html render) | iframe, full screen | ✅ native; ❌ full screen | `pane/visuals.rs` |
| Images in replies | any image link, MCP/tool images (`d51bc58f5`), gallery + zoom | 🟡 whole-line images from the chat folder or vault only; no zoom | `pane/pictures.rs:1-24` |
| Message copy button, timestamp, Copy link | ✅ | ✅ | `pane/select.rs:330-358`, `pane/message_menu.rs:58-69` |
| Fork / rewind | ✅ (+ file revert) | ✅ (⚪ no file revert) | `pane/message_menu.rs` |
| Cite with comment, back-link | ✅ + edit pencil | ✅ / 🟡 edit | `pane/cite.rs` |
| Find ⌘F | ✅ | ✅ ➕ work log searched | `pane/find_bar.rs` |
| Folds "Worked for", steps, groups | ✅; expanding at the bottom keeps the heading in place (`ec3ebdbb6`) | ✅ toggling sets `FollowMode::Normal` so the header stays | `pane/work_log.rs:163-181` |
| **Model / effort switch divider** | "Opus · High → Sonnet · Medium" (`c65f8d552`, `V2LifecycleRow.tsx:619`) | ❌ effort/model changes leave no trace in the timeline | — |
| Back-to-back user messages as one burst, single steer label | `f012fa210`, `d6d243360` | 🟡 visual audit | — |
| Steers split a finished turn's work | ✅ | ✅ "Continued for" folds | product-design.md:1084 |
| Compaction rows | ✅ | ✅ | — |
| Chat state at timeline end | ✅ | ✅ | `pane/status.rs` |
| Approvals inline | ✅ | ⚪ composer | decision |
| Child (delegated) thread approvals in the parent | ✅ new `70f475f51` (`ChildThreadApprovals.tsx`) | 🟡 a `start_chat` child's approval shows as "Needs your approval" on the parent's line, not answerable there | `chat_model/src/engine/delegation.rs:76` |
| Minimap; wheel over it glides (`ac10bb4ab`) | ✅ | ✅ minimap; wheel over it **verify** (no wheel handler in `pane/minimap.rs`) | — |
| Scroll to end with summary | ✅ | ✅ | `pane.rs:1474-1496` |
| Per-chat scroll restore | ✅ | ✅ | `pane/position.rs` |
| Double-click selects a whole inline code span (`725573f35`) | ✅ | 🟡 word/line only | `pane/select.rs:97-112` |
| Diff panel for a turn | ✅ | ❌ | — |

### 2.3 Thread lifecycle and the chat list

| Feature | T3 | Ours | Evidence |
|---|---|---|---|
| Generated titles, Regenerate, instructions | ✅ | ✅ | `pane/chat_list.rs:1075,1100`; settings_dialog.rs:89-170 |
| Rename | menu + inline + header (`f9dd7216c`) | 🟡 menu + double-click; header title is static | `pane.rs:1072-1090` |
| Pin, drag reorder, drag to settle | ✅ | ✅ | `pane/chat_list.rs:1-23` |
| Settle / Un-settle, shelf | ✅ + settle-drag ranges, per-chat auto-settle off, days setting | 🟡 manual + fixed 3 days | `chat_model/src/lifecycle.rs:9,34-43` |
| Snooze (presets, custom), Wake | ✅ | 🟡 only "Snooze until reset" at a usage limit (settles the chat) | `pane/limits.rs:134-172` |
| Archive | ✅ | ❌ (⚪ arguably: Settled shelf + delete keeps the note) | — |
| Mark unread / Done | ✅ unread dot, Mark unread | 🟡 "Done" for completed-unseen; no Mark unread | `pane/chat_list.rs:196-216` |
| Delete with confirm | ✅ `confirmThreadDelete` | ✅ always confirms | `pane/chat_list.rs:435-442` |
| Undo (unpin/settle/snooze/archive/discard draft, ⌘Z) | ✅ | ❌ | — |
| Deleting the open thread | doesn't open a snoozed/settled one (`723998668`); clears its panel/draft state (`1c0cc439f`) | 🟡 opens a new chat ✅, but `open_thread(None)` first **saves the deleted chat's draft and position** (`leave_draft`, `leave_position`), so `chat-drafts.json`, `chat-draft-images/<id>/`, positions and `chat-order.json` keep orphans | `pane.rs:523-526,444-458` |
| Deleted forks leave Lineage (`9bfecb8f1`) | ✅ | verify (details card builds lineage from live summaries) | `pane/agents.rs:284` |
| Search: titles + message hits | ✅ + frecency ranking in ⌘K | ✅ (no frecency) | `pane/chat_search.rs` |
| Keyboard nav in the list | ✅ | ❌ (search field has no ↓/Enter into results; no F2) | `pane/chat_list.rs:445-470` |
| Working shelf / sort setting / project folders | ✅ | ❌ / ❌ / ⚪ | — |
| Tags, hide tagged while recording | ✅ new | ⚪ | — |

### 2.4 Command palette

| T3 command | Ours | Evidence |
|---|---|---|
| Threads by title + "In messages" | ✅ Chats kind | native-chat.md Oct 28 search entry |
| Find in current thread, New thread | ✅ via the registry's actions (`chat::Find`, `chat::NewChat`) | `defaults.rs:776-779` |
| Restart agent session | ❌ | T3 `CommandPalette.tsx:1430` |
| Copy prompt link | ⚪ (no web URL); Copy link exists per message | `pane/message_menu.rs:58` |
| Open usage | ❌ | `CommandPalette.tsx:1584` |
| Closing the palette returns focus to the composer | ✅ verify | `docs/user/keyboard-focus.md` |

### 2.5 Notifications

| T3 | Ours |
|---|---|
| mode off / notifications / sound / both (`settings.ts:260`) | 🟡 one toggle (`chatNotify`) + Organize's notification settings (`settings_dialog.rs:88`) |
| in-app toasts (off by default) | ❌ ⚪ |
| dock/app badge count | ❌ |
| completion sound without delay (`a852de0b7`) | verify chime latency (`notify.rs`) |
| alerts missed during disconnect | ⚪ |

### 2.6 Settings (every chat-relevant key in `packages/contracts/src/settings.ts`)

Ours: `settings_dialog.rs:73-170` (chatNewChatModel, chatNewChatMode, chatNotify, chatGeneratedTitles, chatResponseStreaming, chatAutoCompact, chatIdleCompaction, Text generation model, chatTitleInstructions), `note_model/src/settings.rs:192-203`.

| T3 key (line) | Ours |
|---|---|
| `defaultModelSelection` (1224) | ✅ Model for new chats |
| `defaultRuntimeMode` (1230) | ✅ Permissions for new chats |
| `fallbackModelSelection` (1227) | ❌ (runtime audit) |
| `textGenerationModelSelection` (1320), `threadTitleInstructions` (1334) | ✅ |
| `responseStreamingMode` (1202) | ✅ |
| `idleCompaction` (1256) | ✅ |
| `autoResumeLimitedThreads` / `snoozeLimitedThreads` (1257-1258) | ❌ per-stop only |
| `sidebarAutoSettleAfterDays` (1250), `sidebarAutoSettleOnMerge` | ❌ / ⚪ |
| `snoozePresets` (1259) | ❌ |
| `enableAgentBrowserAccess` (1210) | ✅ Agent tools screen (D14) |
| `notificationMode` (354), `inAppNotificationsEnabled` (357) | 🟡 / ❌ |
| `chatWidth` comfortable/wide/full (329, 361) | ❌ fixed 680 px column (`pane.rs:937,1419,1577`) |
| `effortDisplay` (333, 362) | ❌ (visual) |
| `sendShortcut` (471) | ❌ |
| `followUpBehavior` (474, default steer) | ❌ |
| `showSkillsInSlashMenu` (478) | ❌ |
| `timestampFormat` (55, 507) | ❌ |
| `wordWrap` (523) | 🟡 per-block toggle only |
| `mathRenderingEnabled` (526) | ⚪ on |
| `contextWindowMeterEnabled` (469) | ⚪ on |
| `composerRichTextEnabled` (470) | ⚪ the note editor's live preview |
| `confirmThreadDelete/Archive/Unpin` (419-421) | ✅ / ⚪ / ⚪ |
| `favorites` / `providerModelPreferences` (457-458) | ✅ / ❌ hide/order |
| `sidebarWorkingShelfEnabled` (493), `sidebarThreadSortOrder` (504) | ❌ / ❌ |
| `threadDetailsItems` (487) | ❌ |
| `persistComposerContextStrip`, `fontSizePrompt`, `fontFamilyComposer` | ⚪ visual |
| `planModeEnabled` | ⚪ declined |
| `hideTaggedThreads`, `guestSharingEnabled`, worktree/git/PR keys | ⚪ |
| `customInstructions` (per provider instance) | ❌ |

### 2.7 Keybindings (`packages/shared/src/keybindings.ts:147-239` vs `app_core/src/keymap/defaults.rs:773-823`)

| T3 command, key | Ours |
|---|---|
| `chat.new` ⌘N | ✅ ⌘N in ChatPane (779) |
| `chat.find` ⌘F | ✅ (776-778, ⌘G/⇧⌘G) |
| `thread.previous/next` ⇧⌘[ ⇧⌘] | ✅ ⌥⌘[ ⌥⌘] (780-781) |
| `thread.jump.1–9` ⌘1–9 | ✅ ⌥⌘1–9 (785-793) |
| `modelPicker.toggle` ⇧⌘M | ✅ ⌥⌘/ (782) |
| `composer.effort` ⇧⌘E, `composer.mode` ⇧⌘A | ✅ (783-784) |
| `modelPicker.previous/nextProvider` ⇧⌘↑↓, `modelPicker.jump.N` ⌘1–9 | ❌ |
| `thread.steerQueuedMessage` ⇧⌘↩ | ✅ (`pane.rs:1285`, falls back to Keep open) |
| `thread.editQueuedMessage` ⌥↑ | ✅ (`pane/queue.rs:155-167`) |
| `composer.sendAlternate` ⌘↩ | ❌ (composer's ⌘↩ = Insert blank line, `defaults.rs:557`) |
| `composer.sendBackground` / `sendAndNewThread` ⌘↩ / ⌥⌘↩ | ❌ (⌥⌘↩ = Toggle task, `defaults.rs:592`) |
| `composer.stash` ⌘S | ❌ (free in ChatPane) |
| `thread.copyReference` ⇧⌘C | ❌ (free) |
| `thread.settle` ⇧⌘S | ❌ (⇧⌘S is Save page in browser only — free in chat) |
| `thread.pin` ⇧⌘P | ❌ (⇧⌘P = palette Commands, `defaults.rs:391`; needs another key) |
| `thread.undo` ⌘Z | ❌ (no undo) |
| `thread.stop` (no default) | ✅ ⌘. / ⌃C (797) |
| `navigation.back/forward` ⌘[ ⌘] | ✅ chat history (822-823) |
| `sidebar.toggle` ⌘B | ❌ header button only |
| `workspace.focusNext` F6 | 🟡 between panes (239), not within the chat |
| `usage.open` ⌘U | ❌ |
| `commandPalette.toggle` ⌘K | ✅ app |
| ⌘-held jump hints on rows | ❌ |
| custom keybindings | ✅ `keymap.json` |
| Vim timeline keys | ➕ (801-809) |

### 2.8 Orchestration

| Feature | T3 | Ours |
|---|---|---|
| Subagents, lineage, details card | ✅ | ✅ `pane/agents.rs` |
| Child approvals in parent | ✅ new | 🟡 (§2.2) |
| Delegated chats (start/send/read/wait/stop) | ✅ | ✅ `app_tools/chats.rs`; 🟡 the wake reads as a message from you (native-chat.md Oct 28 → Not done) |
| Background work line, Stop pending until tasks leave (`41b3b0b1b`) | ✅ | ✅ line; verify Stop's pending state |
| Scheduled tasks: interval, time of day, **once at a date/time** (`4ac97be2b`), webhook | ✅ | 🟡 interval + time of day (`chat_model/src/schedules.rs:35-60`); ❌ once; ⚪ webhook |
| Details card item chooser | ✅ new `d7935f135` | ❌ |
| Side chats | ✅ new | ❌ |
| Goals | ✅ | ❌ |

### 2.9 Usage and cost

| T3 | Ours |
|---|---|
| Usage page ⌘U: cost/tokens/limits, periods, filters | ❌ |
| Composer limit indicators, Labs keeps 5 h / weekly / context in view (`310c12855`) | 🟡 gauge from 80 % + meter popover windows (`pane/meter.rs`, `pane/limits.rs`) |
| Limit banner with Resume at reset / Snooze | ✅ |

---

## 3. Client behaviour fixes in T3 that apply to us

Status: **bug** = our code has the problem (by reading); **ok** = handled; **verify** = can't tell by reading, worth a hidden check.

| T3 fix | Case | Ours | Where |
|---|---|---|---|
| `99d2651dd` pending requests wait until you stop typing (`composerTypingGuard.ts`, 1.5 s) | a question arrives while you type | **bug**: `sync_question` stashes the draft and empties the composer; the next keys and Enter answer the question | `pane/questions.rs:53-69` |
| `fe507c5a1` queued messages can't be edited while a question is open | Edit on a queued row during a question | **bug**: `edit_queued` → `restore_draft` appends to the composer, which holds the answer; `restore_held` the same | `pane/queue.rs:74-110` |
| `5569a42bf` ↑ recall skips automation and agent messages | ↑ in an empty composer | **bug**: `prompt_history` takes every `Role::User` message: completion wakes, scheduled runs (`schedule:<id>:<due>`), "Continue where you left off." | `pane/composer_menu.rs:95-104`; `ChatMessage` has no origin field (`chat_model/src/types.rs:233-255`) |
| (no T3 equivalent: T3 has no async load gap) | Enter in a chat still loading (after the 5-min unload, or a pane restored at launch) | **bug**: `send` → `draft_thread` doesn't find the thread in the engine and **creates a new chat**, moving the message there; `configure` likewise patches the draft | `pane.rs:617-700,765-775`; `prestart` already guards `loading` (`pane.rs:703-717`) |
| composer.md "Enter in a code block starts a new line" | typing a fenced block | **bug-ish**: Enter sends mid-block | `pane.rs:1277-1284` |
| `textPaste.ts` (32 KiB → file), 120k cap | pasting a log / big note | **missing**: goes inline, no cap | — |
| `77b948e3e` big terminal selections no longer break sending | ⌘L on a huge terminal selection | verify: chip capture has no size cap visible; no message cap | `pane/context.rs` (terminal records) |
| `31564dece` find matches a straight apostrophe against a curly one | Find / list search for "don't" | **missing** | `applets/chat/src/chat/find.rs:55-70`, `chat_store/src/search.rs:46-60` |
| `1ee024173` a price doesn't open the skill menu; `deb5b3941` paths don't open `/` | "$5", "/tmp/x" | minor: an empty menu flashes; Enter still sends | `chat_model/src/skills.rs:131-146` |
| `723998668` / `1c0cc439f` deleting the open thread | delete the shown chat | **bug (leak)**: deleted chat's draft, draft images, position, order and visited entries are written/kept | `pane.rs:523-526`, `pane/drafts.rs:204-208`, `pane/chat_list.rs:381-387` |
| `ec3ebdbb6` expanding work details keeps the heading in place | open a fold at the bottom | ok | `pane/work_log.rs:163-171` |
| `c677d5fc4`, `fa1347daa` Scroll to end doesn't jump, lands on the real end | — | ok (gpui list Tail follow) | `pane.rs:837-842` |
| `48fcf90f1` expanding stacked notices doesn't scroll a working thread | composer banners grow | verify: banners shrink the list's viewport; Tail follow keeps the end, Normal keeps the top — likely ok | `pane.rs:1424-1466` |
| `7e101444a` scrolling over an inline render doesn't snap to the bottom | wheel over a visual | verify: the inline Learn pane has "no scroll of its own" | `pane/visuals.rs` |
| `ac10bb4ab` wheel over the minimap glides | wheel over the minimap | verify: no wheel handler | `pane/minimap.rs` |
| `6ca95bd92` Enter no longer skips an unanswered question | Enter with no answer | ok: `advance_question` returns when unresolved | `pane/questions.rs:154-165` |
| `955e2bfbb` questions move a thread out of Working | list status | ok: `waiting` is checked before busy | `pane/chat_list.rs:196-216` |
| `10e709c33` no duplicate queued entries | double Enter while busy | ok: the composer clears synchronously before a second Enter | `pane/queue.rs:34-67` |
| `3f695422a` a failed follow-up doesn't overwrite the next draft | async send failure restores text | ok: restores append (`restore_draft` joins with a blank line) | `pane/context.rs:716-727` |
| `bfd37b774` queued messages editable during compact-and-send | — | ok (queue rows offer Edit for non-compact items) | `pane/status.rs:221-260` |
| `7917ac895` Resume keeps its thread's model across thread switches | Resume at reset | ok (engine-side, chat's settings) | `chat_model/src/limits.rs` |
| `dd6c05ec3` agent browser use doesn't steal composer focus | agent opens/drives a tab | ok for new tabs (open minimized, product-design.md:1123); verify `request_tab` hand-over | `chat/tab_control.rs` |
| `54c1f1007`, `91f66f88d`, `d3315d26e`, `645df4541` Enter/Escape during IME composition | CJK input in the picker search, list search, rename, composer | verify: the note editor tracks `marked` (`note_editor/src/editor/view.rs:3274-3330`); `ui::TextInput` fields (picker search, rename) unclear | `model_picker.rs:450-469`, `pane/chat_list.rs:445-470` |
| `725573f35` double-click selects the whole inline code span | — | minor gap | `pane/select.rs:97-112` |
| `b7ab02e0f` copied code keeps blank lines in lists/quotes/long fences | Copy on a nested code block | verify | `chat/markdown_actions.rs` |
| `d05e4f8e8` a streamed list's code block renders as when finished | streaming | verify (we reparse from the block before the last) | `pane.rs:550-570` |
| `d1e5044c6`, `16f35ce29`, `2ad6712c6` truncation keeps emoji whole | labels/titles at caps | minor: ours cut by `char` (no panic) but can split ZWJ sequences | e.g. `pane/message_menu.rs:124` |
| `e27e12d9b` Refresh on provider banners | provider missing/signed out | **missing** button | `model_picker.rs:98-142` |
| `689bdb82e`, `a27b24616` limit reset time with timezone, follows Time format | — | minor | `pane/limits.rs:27,141` |
| `9bfecb8f1` deleted forks leave Lineage | — | verify | `pane/agents.rs` |
| `46e90bad0`, `e53672d8f` many automations/servers don't hide sections; page 4 at a time | details card with many schedules | verify | `pane/agents.rs:401-408` |
| `64f30421d` closing an invalid When editor leaves Save enabled | schedules form | verify | `chat/schedules_dialog.rs` |
| `8f778615f` queued follow-ups show the quoted text, not the citation link | queue row text | ok (`plain_prompt`) | `pane/status.rs:227` |
| `77f08e6b0` shortcuts wait while a confirm dialog is open | ⌘N etc. under Delete confirm | ok (overlays take all input) | memory: overlays modal |
| `f048a9b61`, `35b298a15` Undo expiry/placement | — | ⚪ no undo | — |

Also noted while reading (ours only): `mark_visited` rewrites the whole visited JSON synchronously on the UI thread on every idle Meta change (`pane/chat_list.rs:381-387`, called from `pane.rs:541-543`).

---

## 4. What to build, prioritized

Sizes: S ≤ ½ day, M 1–2 days, L more. Files are the ones that change.

### P0 — losing or misrouting what the user typed

1. **Send/configure while a chat is loading makes a new chat.** Hold the message (disable Send with "Loading…" or queue it until `loaded`), and keep `configure` from patching the draft. S. `applets/chat/src/chat/pane.rs` (`send`, `draft_thread`, `configure`, `render_composer`). **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
2. **Typing guard for questions** (T3 `composerTypingGuard.ts`): a request that arrives while the composer is focused and was typed into in the last 1.5 s is held (banner hidden, composer untouched) until idle, blur or send. S. `pane/questions.rs` (`sync_question`), `pane.rs` (`composer_changed`, banners). **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
3. **No queue edit (or held-queue restore) into a question's answer** (T3 `fe507c5a1`): disable Edit while answering; defer `restore_held` until the question ends. S. `pane/queue.rs`, `pane/status.rs`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).

### P1 — "primary features very similar"

4. **↑ recall only what you typed**: add `origin` (user / schedule / wake / resume) to `ChatMessage`, set it where the app sends; skip non-user in `prompt_history`; the same field marks wakes in the timeline (closes the Oct 28 "wake shows as a message from you"). S. `chat_model/src/types.rs`, `engine/delegation.rs`, `service/schedules.rs`, `chat/limits.rs` / resume text, `pane/composer_menu.rs`, timeline row. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
5. **Follow-up behaviour + send shortcut** (T3 default steer): Settings → Chat "While a reply runs: Queue / Steer" and "Send with: Enter / ⌘↩ for multi-line / ⌘↩"; ⌘↩ = opposite action in the composer while busy (override the note editor's Insert blank line in the chat composer's context); send button shows queue vs steer, tooltip names the key. S–M. `pane.rs` (Enter capture), `pane/queue.rs` (`render_send_buttons`), `app_core/src/keymap/defaults.rs`, `note_model/src/settings.rs`, `app/src/settings_dialog.rs`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
6. **Enter in an open fenced code block is a newline.** S. `pane.rs:1277` (ask the editor whether the caret is inside a fence; the note model already parses fences). **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
7. **Large paste → text-file attachment (≥ 32 KiB) with ⇧⌘V to keep it inline; 120,000-character cap** with a message under the composer. S–M. `pane/attach.rs` (stage a `Pasted text.txt`), `pane/context.rs` (paste path), `pane.rs` (`send`, `queue_composer`), keymap. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
8. **Provider notice "Check again"** button → `probe_provider`. S. `chat/model_picker.rs:98-142`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
9. **Claude's own `/` commands in the menu** (from `initialize.commands`, start-of-message only, `/compact` hidden when unavailable) and the `showSkillsInSlashMenu` switch. S–M. `chat_runtime/src/claude.rs:721` → `ProviderStatus`, `chat_model/src/skills.rs`, `pane/composer_menu.rs`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
10. **Model/effort change divider in the timeline** ("Opus · High → Sonnet · Medium"). S–M. `chat_model/src/engine.rs` (`Configure` records an entry on a chat with messages), `chat_model/src/timeline.rs`, `pane.rs` row. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
11. **Child approvals in the parent** for `start_chat` children: render the child's first approval as a parent banner ("Approval needed from “Title”") answering into the child. M. `chat_model/src/engine/delegation.rs`, `pane.rs` (`render_approval`), `pane/delegates.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
12. **Chat list keyboard**: ↓ from the search into rows, ↑↓ move, Enter opens, F2 renames, ⇧F10/menu key opens the row menu, Esc back to search; a key to toggle the list (T3 ⌘B is bold in the composer: use the registry, ChatPane-only). M. `pane/chat_list.rs`, `app_core/src/keymap/defaults.rs`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
13. **Thread keys**: Copy link ⇧⌘C, Settle ⇧⌘S, Pin (another key, ⇧⌘P is the palette), plus the header title as a menu (Rename, Regenerate title, Copy link, Find, Pin, Settle, Delete). S. `pane/keys.rs`, `defaults.rs`, `pane.rs:1072-1090`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
14. **Settle rules**: Settings → Chat "Settle idle chats after N days / Never", per-chat "Auto-settle: Disabled" in the row menu, and Mark unread. S–M. `chat_model/src/lifecycle.rs`, `chat_model/src/types.rs` (`Lifecycle`), `pane/chat_list.rs`, settings. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
15. **Diff view** for a turn's changed files and a step's diff (notes edited by the agent are the main case): open a read-only diff in a pane from the changed-files card. M. `pane/work_log.rs`, a diff component in `crates/ui` (design system rule).
16. **Find folds curly apostrophes** (‘ ’ → '). S. `chat/find.rs:55`, `chat_store/src/search.rs:46` (+ tests). **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
17. **Queue Edit in place** (T3's model: original stays queued and highlighted, ✓ saves, Cancel keeps it, the draft comes back after). M. `pane/queue.rs`, `pane/status.rs`, `chat_model/src/engine.rs` (`Requeue`/replace). **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).

### P2 — after the above

18. Prompt stash ⌘S (save prompt + chips + files; restore, menu for several). S–M. `pane/drafts.rs`, `pane/keys.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
19. Snooze presets and Custom… for any chat (Wake), defaults for limit stops (`autoResumeLimitedThreads`, `snoozeLimitedThreads`). M. `lifecycle.rs`, `chat_list.rs`, settings. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
20. Undo notice (unpin/settle/snooze/delete) with ⌘Z when not in a text field. M. `chat_list.rs`, keymap. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
21. Scheduled run once at a date/time. S. `chat_model/src/schedules.rs`, `chat/schedules_dialog.rs`. **Fixed November 4, 2026** (Scheduled chats' Once kind).
22. Side chats `/side` `/btw` (a fork that doesn't show in the list, Bring back into the parent's next message). M–L. engine fork + list filter + details card. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
23. Goals `/goal` (needs the runtime audit's provider work). M. **Fixed November 4, 2026** (Codex; docs/native-chat.md).
24. Usage page (tokens per chat/day from stored usage; limits). L. **Fixed November 4, 2026** (a first version: tokens by day and chat from replies since then, and limits).
25. Timestamp format setting (locale / 12 h / 24 h) for message meta, limit banner (with timezone) and notes. S. `pane/select.rs:51-60`, `pane/limits.rs:27`, `chat_model/src/note.rs:44`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
26. Chat width (comfortable / wide / full). S. `pane.rs:937,1419,1577`.
27. Global code word-wrap default. S. `block_actions.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
28. `<details>` blocks and ```` ```mermaid ```` fences in replies. S–M. chat markdown renderer. **Not done** (November 5, 2026): waits for the reply renderer's redesign; see docs/native-chat.md → Parity with T3 Code, wave 2.
29. Visual full screen; lightbox zoom, Copy image, Save image. S each. `pane/visuals.rs`, `pane/context.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
30. Chips survive copy/paste across drafts; a pasted `brain-chat:` link becomes a chip; inline image chips. M. `pane/context.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
31. Drag a chat from the list into the composer; drop files on a list row (opens it, attaches); explorer drag into the composer. S–M. `chat_list.rs`, `pane/context.rs:960`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
32. Model picker: hide/reorder models, ⌘1–9 in the picker, ⇧⌘↑↓ providers, one model+effort control. M. `chat/model_picker.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
33. Restart agent session (palette + details card), for changed MCP servers. S. `chat_model/src/engine.rs` (retire session), registry action. **Fixed November 4, 2026.**
34. Details card item chooser. S. `pane/agents.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
35. Notifications: mode (off / notification / sound / both), dock badge with the count of chats needing you. S. `chat/notify.rs`. **Fixed November 4, 2026.**
36. Clean up a deleted chat's draft, draft images, position, order and visited entries. S. `pane.rs:523`, `pane/drafts.rs`, `pane/position.rs`, `pane/chat_list.rs`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
37. `$` needs a letter after it; `/` not for paths with a second `/`. S. `chat_model/src/skills.rs:124-146`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).
38. ⌥⌘-held jump hints on the first nine rows. S. `chat_list.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
39. Cite comment editable after Save; double-click selects an inline code span. S each. `pane/cite.rs`, `pane/select.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
40. Working shelf and a sort setting (updated / created). M. `lifecycle.rs`, `chat_list.rs`. **Done November 5, 2026** (docs/native-chat.md → Parity with T3 Code, wave 2).
41. Move `mark_visited`'s file write off the UI thread / debounce. S. `pane/chat_list.rs:381`. **Done November 4, 2026** (docs/native-chat.md → Parity with T3 Code, wave 1).

### Hidden checks to add with the fixes

`NOTOLIBRA_CHAT_TEST=controls` (or new `=composer2`): Enter while a chat loads (fake `SLOWLOAD`), a question arriving mid-typing (fake `ASK ME` after a delay while keys are typed), Edit queued during a question, ↑ after a wake/scheduled message, Enter in a fence, a 40 KiB paste, ⌘↩ with each follow-up setting; `=find` curly apostrophe; `=restore` delete of the shown chat leaves no draft entry.
