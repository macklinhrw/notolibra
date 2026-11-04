# Typing feedback: squiggles and suggestions while you type

Research for the native Code editor (`native/crates/app/src/code/`, LSP client
`native/crates/code_lsp`). Question from Macklin: how do diagnostics
(squiggles) and completion suggestions behave while you are still typing or
have just stopped, what makes suggestions appear when they are not showing,
and which approach should we adopt. Written 2026-10-31.

Every behaviour claim cites the editor's own source at a pinned commit, its
official settings reference, or the LSP specification. Line anchors refer to
the pinned commit.

## Sources and revisions read

| Project | Revision | Main files |
|---|---|---|
| VS Code | `microsoft/vscode@11ba54a9` (main) | `editorOptions.ts`, `suggestModel.ts`, `suggestController.ts`, `suggestWidget.ts`, `parameterHintsModel.ts`, `markerDecorationsService.ts`, TS extension `bufferSyncSupport.ts`, `diagnostics.ts` |
| vscode-languageclient | `microsoft/vscode-languageserver-node@a0981e3d` | `client.ts`, `textSynchronization.ts`, `diagnostic.ts` |
| Zed | `zed-industries/zed@ba63a022` (main) | `assets/settings/default.json`, `editor/src/{completions,selection,input,signature_help,diagnostics,editor}.rs`, `project/src/lsp_store.rs`, `language/src/diagnostic_set.rs`, `diagnostics/src/diagnostics.rs` |
| Neovim | `neovim/neovim@aeb1e67d` (master) | `runtime/lua/vim/diagnostic/{_display,_store}.lua`, `vim/lsp/{completion,_changetracking}.lua`, `doc/options.txt` |
| blink.cmp / nvim-cmp | `saghen/blink.cmp@d4318ec7`, `hrsh7th/nvim-cmp@2ffe79f1` | default config files |
| Helix | `helix-editor/helix@ba40e547` (master) | `book/src/editor.md`, `helix-term/src/handlers/{completion,completion/request,signature_help}.rs`, `helix-view/src/{document,handlers/lsp}.rs` |
| Sublime LSP | `sublimelsp/LSP@0c570c5e` (main) | `LSP.sublime-settings`, `plugin/session_buffer.py`, `plugin/core/types.py` |
| Sublime Text | docs, fetched 2026-10-31 | <https://www.sublimetext.com/docs/completions.html> |
| JetBrains | `JetBrains/intellij-community@5a6acde8`; docs fetched 2026-10-31 | `DaemonCodeAnalyzerSettings.java`, `CodeInsightSettings.java`; <https://www.jetbrains.com/help/idea/settings-code-completion.html>, <https://www.jetbrains.com/help/idea/auto-completing-code.html> |
| Emacs | `joaotavora/eglot@1f98efd7`, `emacs-lsp/lsp-mode@aebc8755` | `eglot.el`, `lsp-mode.el` |
| Servers | gopls `golang/tools@0f433775`; rust-analyzer `@9e0d1ec2`; Pyright `@74743ab1`; ty `astral-sh/ruff@23a16fa0` | see citations |
| LSP 3.17 spec | `microsoft/language-server-protocol@112d9789` (gh-pages) | `publishDiagnostics.md`, `completion.md`, `signatureHelp.md` |

Short link prefixes used below:

- VSC = `https://github.com/microsoft/vscode/blob/11ba54a90a0ff8720cf47c086f5a9948eef9cf2c/`
- LC = `https://github.com/microsoft/vscode-languageserver-node/blob/a0981e3d9c68397553696b0fb2bebb9dd024e4ba/`
- ZED = `https://github.com/zed-industries/zed/blob/ba63a022c9a22ca66d68ef2a8f0bb9b5b0a9984d/`
- NV = `https://github.com/neovim/neovim/blob/aeb1e67d0feacc62d5a494766958bf04fb127558/`
- HX = `https://github.com/helix-editor/helix/blob/ba40e547426b0f9896c8bdc699a4ab11f2b37dbc/`
- SL = `https://github.com/sublimelsp/LSP/blob/0c570c5e4bda3696ac01537f2b8c7c6a4ce706c2/`
- JB = `https://github.com/JetBrains/intellij-community/blob/5a6acde8feaf0a8dc84493ab296b68353d68bd5d/`
- SPEC = `https://github.com/microsoft/language-server-protocol/blob/112d978951f2223a962bf19516637862f587bf55/_specifications/lsp/3.17/language/`

## Our current behaviour (read 2026-10-31)

- **Problems track edits.** `CodeDocument` maps each problem through every
  edit with start `Bias::Right`, end `Bias::Left`
  (`native/crates/app/src/code/document.rs:507-508`). Typing at either edge
  does not grow the range, the same as VS Code. A problem whose text was deleted
  collapses to zero width but stays.
- **Every publish applies immediately.** `set_problems` maps the publish from
  its version through the patch log and replaces all problems; it drops the
  publish if the log no longer reaches that version (`document.rs:705-718`).
  No hold near the cursor.
- **Version handling.** The client advertises `publishDiagnostics.versionSupport: true`
  and pull diagnostics (`code_lsp/src/service.rs:1169-1170`). Publishes without
  a version are taken as the current version (`service.rs:880`). Pulls run
  250 ms after the last change and are discarded if the text changed meanwhile
  (`service.rs:893-925`, `pull_delay` default `service.rs:130`).
- **didChange** is sent on every edit, without a debounce (`service.rs:536`).
- **Completion.** Any word character opens the list after 70 ms
  (`popups.rs:522`); an incomplete list re-requests after 60 ms
  (`popups.rs:518`); a one-character server trigger character requests
  immediately; any other character closes the list (`popups.rs:524-528`).
  Automatic requests are skipped when the word is empty or starts with a digit
  (`popups.rs:566`). While open, the list refilters on the client and closes
  when the cursor leaves the word (`popups.rs:658-668`). Only typed characters
  call `typed_hooks` (`editor.rs:806`), so backspace does not open a closed
  list. After accepting an item, if the accepted text ends in a non-word
  character, `typed_hooks` runs for that character (`popups.rs:801-807`). An
  item ending in `(` opens signature help, and one ending in a trigger
  character such as `.` or `/` opens completion again. Escape (the
  `SingleCursor` command) closes the list without suppressing the next one
  (`popups.rs:750`). There are no string or comment checks.
- **Signature help** opens immediately on a server signature trigger character
  (`editor.rs:829-831`, `popups.rs:998-1000`). While it is open, cursor moves
  re-ask after 40 ms (`editor.rs:505-507`). Retrigger characters are not used
  and we advertise `signatureHelp.contextSupport: false` (`service.rs:1168`).

---

## A. Diagnostics while typing and just after

### A1. What happens to existing squiggles when you edit

| Editor | Behaviour | Source |
|---|---|---|
| VS Code | Squiggles are model decorations that move with the text. Their stickiness is `NeverGrowsWhenTypingAtEdges`, so typing at either edge does not extend them. The marker data itself is only replaced when the provider publishes again. Empty ranges are widened to the word at that position. | VSC `src/vs/editor/common/services/markerDecorationsService.ts#L228-L262` (range), `#L324` (stickiness) |
| Zed | Diagnostics are stored as anchors (`anchor_before(start)..anchor_before(end)`), so they move with edits. With left-biased anchors at both ends, text inserted at the end stays outside the range and text inserted exactly at the start joins it. Empty ranges are widened by one character. | ZED `crates/language/src/diagnostic_set.rs#L202-L214`; `crates/project/src/lsp_store.rs#L3105-L3141` |
| Neovim | Each diagnostic gets an extmark with `invalidate = true`; displayed positions come from the extmark ("logical position"), so they move with edits and are invalidated when their text is deleted. | NV `runtime/lua/vim/diagnostic/_store.lua#L41-L106`; `_shared.lua#L38-L60` |
| Helix | Diagnostic start and end are mapped through every changeset. If the range starts or ends on a word boundary, the mapping uses `Assoc::BeforeWord` / `AfterWord`, so a squiggle grows to cover a word typed against its edge. Ranges that collapse (start ≥ end) are removed, except zero-width ones. | HX `helix-view/src/document.rs#L1533-L1563` |
| Sublime LSP | Drawn as Sublime regions, which Sublime moves with edits. | SL `plugin/session_buffer.py#L702-L760` (regions built from ranges) |
| JetBrains | Highlighting is recomputed by the daemon after typing stops (see A2). Range movement in between was not checked in source. | — |

**No editor clears or hides existing squiggles because you started typing.**
VS Code, Zed, Neovim and Helix keep them and move them. Helix and Neovim also
drop or invalidate a squiggle once its text is deleted.

### A2. When new diagnostics arrive mid-typing

| Editor | Shown when | Near-cursor suppression | Source |
|---|---|---|---|
| VS Code | Immediately. The language client queues each publish (latest per URI wins) and applies it on the next tick. | None found | LC `client/src/common/client.ts#L1787-L1830` |
| VS Code + TypeScript | The extension **asks** for diagnostics only after a quiet period: `geterr` waits `clamp(lineCount/20, 300, 800)` ms after the last change, and each change resets the wait (a `Delayer`). Per-kind results are coalesced over 50 ms before display. | None | VSC `extensions/typescript-language-features/src/tsServer/bufferSyncSupport.ts#L489`, `#L698-L713`; `src/languageFeatures/diagnostics.ts#L290`, `#L391-L392` |
| Zed | Immediately for underlines, gutter and scrollbar. Inline diagnostic text (off by default) waits `diagnostics.inline.update_debounce_ms` = 150 ms after the last diagnostic update. The project diagnostics panel debounces by 50 ms. | None found in the element's underline painting | ZED `assets/settings/default.json#L1768-L1780`; `crates/editor/src/diagnostics.rs#L455-L490`; `crates/diagnostics/src/diagnostics.rs#L93-L94` |
| Neovim | Default `update_in_insert = false`: a publish that arrives in Insert mode is **not drawn**. It is queued and drawn on `InsertLeave` or `CursorHoldI`, which fires after `'updatetime'` (default 4000 ms) of no typing. The old squiggles stay up and keep moving in the meantime. | Whole buffer, while in Insert mode | NV `runtime/lua/vim/diagnostic/_display.lua#L33`, `#L60-L80`, `#L159-L166`; `runtime/doc/options.txt#L7272-L7277` |
| Helix | Underlines are applied when the publish arrives. Inline diagnostic **text** on the cursor line "does not have any effect when in insert-mode and will only take effect 350ms after moving the cursor to a different line". | Cursor line, inline text only | HX `book/src/editor.md#L505` |
| Sublime LSP | `diagnostics_delay_ms` (default 0): when **no** diagnostics were visible, new ones wait until that long after the last text change. If some were already visible, updates apply immediately. There is an extra optional delay while the completion popup is open (default 0). | None | SL `LSP.sublime-settings#L113-L126`; `plugin/session_buffer.py#L743-L760` |
| JetBrains | The highlighting daemon re-runs after the "autoreparse delay", 300 ms after typing stops by default. | — | JB `platform/analysis-impl/src/com/intellij/codeInsight/daemon/DaemonCodeAnalyzerSettings.java#L15-L18` |
| Emacs eglot | Edits are sent after 0.5 s idle, so diagnostics follow. | — | `eglot.el#L477-L479` at `joaotavora/eglot@1f98efd7` |

**Summary.** VS Code and Zed apply publishes as soon as they arrive and do not
suppress anything near the cursor. Their calm comes from the **server**
waiting (TypeScript: at least 300 ms after the last change). Editors that do
hold back diagnostics do it client-side: Neovim (all of them while in Insert
mode), Helix (inline text on the cursor line), Sublime (the first appearance
after a change).

### A3. Debouncing of didChange and of server publishing

**Clients:**

| Client | didChange | Source |
|---|---|---|
| VS Code language client | Incremental sync: sent for each change event, with no delay. Full sync: queued as pending and flushed. | LC `client/src/common/textSynchronization.ts#L370-L395` |
| VS Code TypeScript | Changes are batched in a synchronizer and flushed before the next command. | VSC `bufferSyncSupport.ts#L111-L119`, `#L241-L246` |
| Zed | Sent on every buffer `Edited` event, with no delay. A snapshot per LSP version is kept. | ZED `crates/project/src/lsp_store.rs#L5243-L5244`, `#L9755-L9770` |
| Neovim | `flags.debounce_text_changes` defaults to 150 ms (rate-limited from the last flush). Pending changes are flushed before any request. | NV `runtime/lua/vim/lsp/_changetracking.lua#L136-L141`, `#L279-L298`; `vim/lsp/client.lua#L760` |
| Sublime LSP | Debounced by `FEATURES_TIMEOUT` = 300 ms, and purged before requests and before on-type formatting. | SL `plugin/session_buffer.py#L371-L401`; `plugin/core/types.py#L59` |
| eglot | `eglot-send-changes-idle-time` = 0.5 s | `eglot.el#L477` |
| lsp-mode | `lsp-idle-delay` = 0.5 s; full-sync debounce 1.0 s | `lsp-mode.el#L5126`, `#L492` at `emacs-lsp/lsp-mode@aebc8755` |

**Pull diagnostics:**

- **VS Code client:** pulls right after each sent didChange when
  `diagnosticPullOptions.onChange` is set; the background loop uses 500 ms
  (LC `client/src/common/diagnostic.ts#L1017-L1024`, `#L798-L813`).
- **Zed:** waits `lsp_pull_diagnostics.debounce_ms` = 50 ms
  (ZED `default.json#L1760-L1766`; `crates/editor/src/diagnostics.rs#L573-L605`).

**Servers:**

| Server | Behaviour | Source |
|---|---|---|
| TypeScript (via VS Code) | Client-requested after 300–800 ms of quiet (above). | — |
| gopls | `diagnosticsDelay` default `"1s"` for "deep" diagnostics. "Simple diagnostics (parsing and type-checking) are always run immediately on recently modified packages." | `gopls/doc/settings.md#L448-L460`; `gopls/internal/settings/default.go#L97` at `golang/tools@0f433775` |
| Pyright | Analysis is scheduled no sooner than `_userActivityBackoffTimeInMs = 250` after the last user interaction. Publishes carry the document version. | `packages/pyright-internal/src/analyzer/service.ts#L69`, `#L614-L652`; `languageServerBase.ts#L1352` at `microsoft/pyright@74743ab1` |
| rust-analyzer | Native diagnostics are recomputed whenever the loop sees changed state, with no debounce. A publish carries the document version current **at publish time**, not necessarily the version analysed. `cargo check` diagnostics come on save. | `crates/rust-analyzer/src/main_loop.rs#L567-L573`, `#L594-L604` at `rust-lang/rust-analyzer@9e0d1ec2` |
| ty | On every `didChange`, if the client does not support pull diagnostics, it **publishes immediately**, with the document version. It declares pull support (`interFileDependencies: true`). No debounce. | `crates/ty_server/src/server/api/notifications/did_change.rs#L40-L43`; `.../api/diagnostics.rs#L208-L270`; `crates/ty_server/src/capabilities.rs#L559-L563` at `astral-sh/ruff@23a16fa0` |

**Consequence for us.** With ty (we advertise pull, so ty waits for our pull
250 ms after the last change) or Pyright (250 ms backoff), a pause of about a
quarter second while typing a name is enough for "undefined name `pri`" to
appear under the half-typed word. VS Code + TypeScript avoids most of this
with a 300–800 ms quiet period. Zed has no such guard and shows whatever the
server sends.

### A4. Stale diagnostics (older document version)

- **LSP spec.** `PublishDiagnosticsParams.version` is "Optional the version
  number of the document the diagnostics are published for", and the client
  opts in with `versionSupport` (SPEC `publishDiagnostics.md#L41-L46`,
  `#L80-L85`).
- **VS Code language client** sets `versionSupport = false` and ignores the
  version (LC `client.ts#L2156`).
- **Zed** keeps a snapshot for each version it sent and resolves the
  publish's ranges against **that** snapshot, so stale publishes are mapped
  onto the current text. It retains the last 10 versions. A version with no
  snapshot is an error and the publish is dropped (ZED
  `crates/project/src/lsp_store.rs#L3079`, `#L3500-L3536`).
- **Helix** drops any publish whose version is not the current one ("Version
  … is out of date … dropping PublishDiagnostic notification") (HX
  `helix-view/src/handlers/lsp.rs#L296-L299`).
- **Sublime LSP** drops publishes whose version ≠ `view.change_count()`
  (SL `plugin/session_buffer.py#L708-L712`).
- **eglot** drops publishes whose version ≠ `eglot--docver` (`eglot.el#L3424-L3440`).
- **Ours** maps the publish like Zed, with a longer reach (the whole patch
  log). This is the best behaviour found: stale results land in the right
  place instead of vanishing. One caveat, from rust-analyzer: a version stamp
  can claim the current version for results computed earlier, so mapping
  cannot fully protect against servers that stamp the wrong version.

### A5. Underline vs gutter vs scrollbar vs counts

- **VS Code:** one marker change updates the decoration (underline +
  overview ruler + minimap) and the marker service (Problems panel, status
  counts) together (VSC `markerDecorationsService.ts#L46`, `#L305-L330`).
- **Zed:** underlines, gutter and scrollbar markers update together. Inline
  text is debounced by 150 ms, and the panel and summary by 50 ms and 30 ms
  (citations in A2).
- **Neovim:** the Insert-mode deferral skips `show()` entirely, so signs,
  underlines and virtual text are all deferred together
  (NV `_display.lua#L159-L166`).
- **Helix:** only the inline cursor-line text is held (A2).

**Pattern:** when an editor holds diagnostics back, it holds every surface
together, except for decorative extras such as inline text, which may lag
slightly.

---

## B. Completion suggestions while typing

### B1. What opens the list automatically

| Editor | Identifier characters | Trigger characters | Delay | Strings / comments | Source |
|---|---|---|---|---|---|
| VS Code | "Quick suggestions" open when the cursor is at the end of a word (or one character into a new word before an existing word), and the word is not a number | Server `triggerCharacters`, `editor.suggestOnTriggerCharacters` = true. Not gated by token type. | `editor.quickSuggestionsDelay` = **10 ms** | `quickSuggestions` defaults: `other: 'offWhenInlineCompletions'` (on unless an inline completion is showing), `comments: 'off'`, `strings: 'off'` | VSC `src/vs/editor/common/config/editorOptions.ts#L3815-L3820`, `#L6613-L6615`, `#L6801-L6802`; `suggestModel.ts#L67-L86`, `#L248-L300`, `#L387-L475` |
| Zed | Every typed word character (`show_completions_on_input` = true); requested immediately | Server `completion_triggers` | **None found** in the editor's trigger path | No string/comment check found in the trigger path | ZED `assets/settings/default.json#L381-L383`; `crates/editor/src/input.rs#L507-L530`; `crates/editor/src/completions.rs#L332-L400`, `#L1524-L1550` |
| Zed (document words) | `completions.words` = `"fallback"` (only when the LSP errors or times out); `words_min_length` = 3 | — | — | — | ZED `default.json#L2380-L2408` |
| Neovim built-in `vim.lsp.completion` | **Not** on identifier characters. Only server `triggerCharacters` with `autotrigger = true`. | Yes | 25 ms | — | NV `runtime/lua/vim/lsp/completion.lua#L4-L5`, `#L1207-L1252`; `doc/lsp.txt#L2220-L2225` |
| Neovim `'autocomplete'` (non-LSP) | Off by default; `'autocompletedelay'` = 0 | — | — | — | NV `runtime/doc/options.txt#L807-L828` |
| nvim-cmp | On `TextChanged`, `keyword_length` = 1 | Yes | `debounce` = 60 ms, `throttle` = 30 ms | — | `lua/cmp/config/default.lua#L19-L47` at `hrsh7th/nvim-cmp@2ffe79f1` |
| blink.cmp | `show_on_keyword` = true; `min_keyword_length` = 0 | `show_on_trigger_character` = true; blocks `' '`, `'\n'`, `'\t'` | `auto_show_delay_ms` = 0 | — | `lua/blink/cmp/config/completion/trigger.lua#L18-L32`, `menu.lua#L36-L38`, `sources.lua#L67` at `saghen/blink.cmp@d4318ec7` |
| Helix | `completion-trigger-len` = **2** word characters before the cursor | Server trigger characters and `/` for paths, within 5 ms | `completion-timeout` = **250 ms**; each keystroke pushes the deadline back | — | HX `book/src/editor.md#L44-L50`; `helix-term/src/handlers/completion.rs#L118-L171`; `handlers/completion/request.rs#L79-L148` |
| Sublime Text | `auto_complete` on; `auto_complete_delay` ("milliseconds to wait before showing the completions popup automatically"; the default is not stated in the online docs) | `auto_complete_triggers` | — | "By default … not within prose in comments, strings or markups." | sublimetext.com/docs/completions.html |
| JetBrains | "Show suggestions as you type", on by default | — | — | — | jetbrains.com/help/idea/settings-code-completion.html |

### B2. While the list is open and you keep typing

- **LSP spec:** "clients should be able to filter an already received
  completion list if the user continues typing. Servers can opt out of this
  using a `CompletionList` and mark it as `isIncomplete`"; `isIncomplete`
  means "Further typing should result in recomputing this list"; re-requests
  use `TriggerForIncompleteCompletions` (SPEC `completion.md#L9`,
  `#L288`, `#L327-L333`).
- **VS Code:**
  - Filters on the client.
  - When an incomplete provider's word grows, it re-requests **only the
    incomplete providers** and reuses the rest.
  - Starting a new word while the list shows re-requests and reuses the
    current items.
  - (VSC `suggestModel.ts#L719-L800`)
- **Zed:**
  - Filters the open menu.
  - Re-queries unless the previous result was complete **and** the new query
    extends the initial query at the same position.
  - (ZED `completions.rs#L436-L475`)
- **Neovim built-in:** re-requests on each character while incomplete, with
  an adaptive debounce: wait `max(rtt − time since last request, 0)`
  (NV `completion.lua#L144-L155`, `#L1207-L1229`).
- **Helix:** re-requests incomplete lists after each filter change
  (HX `handlers/completion.rs#L173-L190`).

### B3. When the list is closed: what reopens it

| Event | VS Code | Zed | Helix | blink.cmp |
|---|---|---|---|---|
| Another identifier character | Opens (quick suggest; cursor moved right by typing) — VSC `suggestModel.ts#L345-L372` | Opens (every input) — ZED `input.rs#L530` | Opens once ≥ 2 word characters, after 250 ms | Opens |
| Backspace | **Does not open**: quick suggest only fires when the cursor moved right — VSC `suggestModel.ts#L364-L369` | **Does not open**: `backspace` never calls the completion trigger — ZED `editor.rs#L5267-L5325` | Does not open (`DeleteText` only cancels when deleting before the trigger) — HX `request.rs#L126-L134` | `show_on_backspace` = false, `show_on_backspace_in_keyword` = false, but `show_on_backspace_after_accept` = true |
| After Escape, continue typing the same word | **Reopens on the next character** — `cancelSuggestWidget` only cancels the model; nothing suppresses the next quick suggest — VSC `suggestController.ts#L697-L701` | **Reopens** — `cancel` → `hide_context_menu`, with no suppression flag — ZED `editor.rs#L3547-L3600` | Escape leaves Insert mode (modal) | — |
| After accepting an item | Does not reopen, unless the item's command is `editor.action.triggerSuggest` — VSC `suggestController.ts#L459-L463`; insertion is not a keyboard cursor move, so `_onCursorChange` cancels instead of triggering (`#L353-L360`) | Not reopened by acceptance (no trigger in the confirm path read) | — | Not reopened, but backspacing into the word after accept does (`show_on_backspace_after_accept` = true) |
| Typing a trigger character such as `.` | Opens (trigger character listener) — VSC `suggestModel.ts#L248-L300` | Opens — ZED `completions.rs#L1524-L1550` | Opens almost instantly (5 ms) | Opens; blocks space/newline/tab |
| Space or `(` after a word | Closes; does not open (not a word end, unless a trigger character) | Closes (the character before the cursor is not a word character) | Closes, then re-checks for a trigger character | — |
| Manual ⌃Space | Opens; with no matches it shows "No suggestions." (manual) instead of hiding — VSC `suggestWidget.ts#L568-L574` | Opens | Opens with no debounce | — |

### B4. When the list closes

- **VS Code:**
  - **Nothing matches** (auto mode): closes. In manual mode the list freezes
    instead (VSC `suggestModel.ts#L812-L833`; `suggestWidget.ts#L570-L574`).
    Typing a non-word character makes the filter word include that
    character, so an auto list usually empties and closes.
  - **Line changes or leading whitespace changes:** closes
    (`suggestModel.ts#L726-L737`).
  - **Cursor moves left past the request column:** re-requests if still on a
    word, otherwise closes (`#L739-L747`).
  - **Mouse or other non-keyboard cursor moves:** closes (`#L353-L360`).
  - **Escape:** closes (`suggestController.ts#L912-L920`). **Blur:** closes
    (`#L285-L290`).
- **Zed:**
  - **Selection change:** keeps the menu only if the cursor is at the menu's
    tracked position and the character before it is a word character;
    otherwise hides (ZED `crates/editor/src/selection.rs#L1630-L1658`).
  - **Empty query:** hides (`completions.rs#L408-L412`).
- **Exact single match equal to the typed word:** no rule hiding the list in
  this case was found in VS Code's `suggestModel.ts`, `completionModel.ts`,
  `suggestWidget.ts`, or in Zed's `completions.rs`. **Unverified.** Do not
  copy it as a VS Code behaviour.
- **Commit characters:** VS Code accepts on item commit characters
  (`acceptSuggestionOnCommitCharacter` = true) and on Enter
  (`acceptSuggestionOnEnter` = `'on'`) (VSC `editorOptions.ts#L6031-L6037`).

### B5. Signature help

| Editor | Auto-open | While shown | Timing | Source |
|---|---|---|---|---|
| VS Code | On by default (`parameterHints.enabled` = true), on server trigger characters | Retrigger characters re-ask. **Every** content change or keyboard cursor move re-asks (`ContentChange`). Mouse moves close it. | `Delayer` of **120 ms** (debounced) | VSC `editorOptions.ts#L3720-L3735`; `parameterHintsModel.ts#L52`, `#L280-L308` |
| Zed | **Off** by default (`auto_signature_help` = false, `show_signature_help_after_edits` = false). When enabled it opens when the cursor enters a bracket pair and waits `hover_popover_delay` (300 ms). Never shown while the completion menu is visible. | Updates while the cursor stays inside the brackets | 300 ms when auto | ZED `default.json#L428-L434`, `#L153`; `crates/editor/src/signature_help.rs#L78-L160`, `#L177-L216` |
| Helix | On (`auto-signature-help` = true), Insert mode only | Retrigger characters are a TODO | 120 ms debounce | HX `book/src/editor.md#L171`; `handlers/signature_help.rs#L32`, `#L180-L187`, `#L310-L314` |
| JetBrains | "Show the parameter info popup in N ms" when an opening bracket is typed or a method is chosen | — | `PARAMETER_INFO_DELAY` = **1000 ms** | JB `platform/analysis-impl/src/com/intellij/codeInsight/CodeInsightSettings.java#L61-L65`; settings-code-completion docs |
| blink.cmp | Signature off by default (`enabled` = false) | — | — | `config/signature.lua#L31` |
| LSP spec | `retriggerCharacters` "are only active when signature help is already showing. All trigger characters are also counted as re-trigger characters." | — | — | SPEC `signatureHelp.md#L80-L87` |

### B6. Inline "ghost text"

- **VS Code:** `editor.inlineSuggest.enabled` = true, `minShowDelay` = 0, but
  only shows when an inline completion provider (e.g. Copilot) exists. With
  `quickSuggestions.other = 'offWhenInlineCompletions'`, the suggest list
  waits up to 750 ms for inline completions and is skipped if one shows (VSC
  `editorOptions.ts#L4592-L4605`; `suggestModel.ts#L478-L540`).
- **Zed:** `show_edit_predictions` = true (ZED `default.json#L552`).
- **Us:** not applicable now. If edit predictions are added later, the
  VS Code rule ("don't auto-open the list when ghost text is showing") is the
  one to copy.

---

## C. Recommendation

The aim is a calm editor with the same timing feel as VS Code and Zed. It
should never cover the word being typed with a red line, never reopen
something you just dismissed, and still show results promptly once you
pause.

### C1. Diagnostics policy

1. **Keep range tracking as is.** Start `Bias::Right`, end `Bias::Left`
   matches VS Code's `NeverGrowsWhenTypingAtEdges`.
   - *Add:* drop a non-zero-width problem whose range collapses to empty
     because its text was deleted (Helix removes these; Neovim invalidates
     them). This prevents leftover zero-width squiggles after you delete the
     offending code.
2. **Apply removals and moves immediately.** Every editor does. A fixed
   error should disappear the moment the server says so.
3. **Hold new problems at the word being typed** (the one client-side rule).
   VS Code and Zed have no such rule; they lean on server quiet periods
   (TypeScript 300–800 ms). Our main servers (ty via our 250 ms pull, Pyright
   250 ms, rust-analyzer with no debounce) give no such guard, so we add the
   narrowest hold the evidence supports: Neovim holds everything in Insert
   mode; Helix holds cursor-line inline text; Sublime holds first appearances
   after an edit. Rule:
   - A problem from a publish is **new** if no currently shown problem has
     the same severity and message with an overlapping mapped range.
   - A new problem is **held** if both of these are true:
     - the last edit was less than `SETTLE` ago;
     - its range intersects or touches the **typing span**: the identifier
       around the primary cursor, extended to the start of the last edit.
       Use whole lines if the edit spanned lines.
   - Held problems are released (drawn on every surface at once) when the
     first of these happens:
     - `SETTLE` passes with no edit (the "just finished" case);
     - the primary cursor leaves the typing span (arrow keys, click, Enter,
       or typing a non-identifier character such as `(`, `:`, space);
     - the document is saved.
   - A newer publish replaces the held set (recompute held vs shown).
   - Problems away from the typing span are never held.
   - **`SETTLE` = 500 ms.** This is the 0.5 s idle used by eglot and
     lsp-mode, inside TypeScript's 300–800 ms window, and above Pyright's
     250 ms and JetBrains' 300 ms. 300 ms (JetBrains) is the reasonable
     lower bound if 500 feels slow.
   - **Gutter, scrollbar and status counts use the same visible set,** so
     they never disagree with the squiggles (Neovim and VS Code keep
     surfaces together).
4. **Stale handling: keep ours** (map from the stated version through the
   patch log; drop if out of reach). Also drop a publish whose version is
   **older than the last applied publish** from the same server, so an
   out-of-order notification cannot roll problems back.
5. **didChange: keep sending on every edit,** as VS Code (incremental) and
   Zed do. Debouncing didChange (Neovim 150 ms, Sublime 300 ms) only
   matters for full-sync servers. If added, it must flush before every
   request, as theirs do.
6. **Pull delay: keep 250 ms.** Zed uses 50 ms and VS Code's client pulls on
   every change. With the hold rule in place, the pull delay could drop, but
   250 ms halves server load during bursts at no visible cost.

### C2. Completion policy

VS Code and Zed agree on most of this. Where they differ, the pick is noted.

1. **Open on the first identifier character** (VS Code and Zed both do).
   Keep our "not if the word starts with a digit" rule (VS Code
   `shouldAutoTrigger` rejects numeric words). Do **not** adopt Helix's
   2-character / 250 ms rule; it is the calm extreme but neither VS Code nor
   Zed does it.
2. **Delay: 60 ms debounce for both the first request and incomplete
   re-requests** (unify our 70/60). VS Code uses 10 ms, Zed none, nvim-cmp
   60 ms. A short debounce means a fast typing burst sends one request. The
   list only ever appears with results; no "Loading…" state for automatic
   triggers (VS Code shows loading only for manual invokes).
3. **Trigger characters: immediate** (VS Code and Zed), but never for
   space, newline or tab even if a server lists them (blink.cmp blocks these
   by default for exactly this reason).
4. **Strings and comments: no automatic list on identifier characters; trigger characters still work** (VS Code defaults `comments:'off'`, `strings:'off'`; Sublime Text the same). Zed does not gate these. VS Code's rule is the calm one and lets import-path trigger characters still work inside strings. Needs the token type at `cursor − 1` from our highlighter.
5. **While open:**
   - Filter on the client.
   - Re-request only when the list was `isIncomplete`, or the cursor moved
     left of the request's start (VS Code) or the query no longer extends
     the original (Zed).
   - Keep the old items on screen until the new answer arrives.
6. **Close when** any of these happen:
   - the filter leaves no matches (auto lists; VS Code);
   - a non-identifier character is typed that is not a trigger character;
   - the cursor moves by mouse or arrow keys out of the word;
   - the line changes;
   - focus is lost;
   - Escape;
   - backspace empties the word of a list opened by typing (VS Code: "moved
     cursor LEFT → retrigger if still on a word else cancel"; Zed: the
     character before the cursor is not a word character).

   A list opened by a trigger character or ⌃Space survives an empty word
   until the trigger character itself is deleted.

   **Manual (⌃Space) lists with no matches:** show "No suggestions" briefly
   instead of vanishing (VS Code `State.Empty`).
7. **Backspace never opens a closed list** (VS Code, Zed, Helix and blink
   defaults agree). While a list is open, backspace refilters (or
   re-requests per 5).
8. **Escape: close and suppress automatic reopening until the word ends.**
   **This deviates from VS Code and Zed,** which both reopen on the next
   identifier character. Pick it because it is the clearest "not trigger
   happy" win, and it is cheap to revert. Suppression ends when:
   - a non-identifier character is typed;
   - the cursor leaves the word;
   - the document changes elsewhere;
   - the user presses ⌃Space.

   Trigger characters typed after the word still open normally. If
   Macklin prefers strict VS Code/Zed parity, drop the suppression flag.
9. **After accepting an item: no automatic reopen on identifiers** (VS Code
   and Zed). The next typed character follows the normal rules. Do not follow
   blink's "backspace after accept reopens".
   - Keep our existing exception: when the accepted text **ends in** a server
     trigger character (`.`, `/`, `::`), the list opens for the next segment.
     blink.cmp does this by default (`show_on_accept_on_trigger_character` =
     true). In VS Code, providers get the same effect by attaching the
     `editor.action.triggerSuggest` command to the item (VSC
     `suggestController.ts#L459-L463`).
   - The same path opening signature help after an accepted `(` is fine and
     follows the C3 debounce.
10. **Commit characters: do not accept on them** for now. VS Code does by
    default, but it surprises people who type `.` or `(` with a list open.
    Enter and Tab accept. This is a deviation; low priority.

### C3. Signature help

VS Code: on, 120 ms debounce. Zed: off by default, 300 ms. Pick **VS Code's
"on"** (we already open on trigger characters), with two Zed-style calmers.

- **Open:** on the server's signature trigger characters, after a **120 ms**
  debounce (VS Code, Helix) instead of 0 ms.
- **While shown:**
  - re-ask on retrigger characters (advertise `contextSupport: true` and
    send `isRetrigger` / `activeSignatureHelp`; SPEC `signatureHelp.md`);
  - re-ask on content changes and keyboard cursor moves, through the same
    120 ms debounce (replacing our 40 ms).
- **Close:** when the cursor leaves the call's brackets (Zed) or the server
  returns nothing, on a mouse click (VS Code), on Escape, and on blur.
- **Hidden while the completion list is visible** (Zed); it comes back when
  the list closes.

### C4. Defaults table

| Setting | Value | Basis |
|---|---|---|
| Problem range tracking | start bias right, end bias left; drop collapsed non-zero-width | VS Code stickiness; Helix and Neovim removal |
| Removal and move of problems | immediate | all editors |
| New-problem hold (`SETTLE`) | 500 ms after the last edit, only in the typing span | eglot and lsp-mode 0.5 s; TypeScript 300–800 ms; Neovim, Helix and Sublime precedents |
| Hold release | `SETTLE` elapsed, cursor leaves span, non-identifier character typed, save | Neovim `InsertLeave`; Helix "different line" |
| Surfaces | underline, gutter, scrollbar, counts share one visible set | VS Code and Neovim |
| Stale publishes | map from version; drop if older than the last applied | Zed mapping; Helix, Sublime and eglot drop |
| didChange | every edit | VS Code, Zed |
| Pull diagnostics delay | 250 ms (keep) | between Zed 50 and VS Code's background 500 |
| Completion first request | first identifier character, 60 ms debounce, not numeric words | VS Code 10 ms, Zed 0, nvim-cmp 60 |
| Incomplete re-request | 60 ms debounce, keep old items shown | VS Code, Zed, spec |
| Trigger characters | immediate; never space, newline, tab | VS Code, Zed; blink blocklist |
| Strings and comments | no identifier auto-open; trigger characters allowed | VS Code, Sublime |
| Backspace | never opens; refilters an open list; closes when a typed word empties | VS Code, Zed, Helix |
| Escape | close and suppress until the word ends (deviation) | — (VS Code and Zed reopen) |
| After accept | no reopen, unless the accepted text ends in a trigger character (keep current) | VS Code, Zed; blink `show_on_accept_on_trigger_character` |
| Commit characters | off (deviation) | VS Code on |
| Signature help | on; 120 ms debounce; retrigger characters; hidden under completion | VS Code 120 ms; Zed hiding |
| Hover (already adopted) | 300 ms delay, 300 ms grace | VS Code, Zed |

### C5. State and timers to implement

On `CodeDocument` (or the editor, if problems stay per-document):

- `last_edit_at: Instant` and `typing_span: Option<Range<usize>>`, updated in
  `text_changed`. Map `typing_span` through each edit; extend it to cover the
  edit and the identifier at the new cursor.
- `shown: Vec<Problem>` (drawn everywhere) and `held: Vec<Problem>` (mapped
  through edits like `shown`).
- `settle_timer: Option<Task<()>>`. Restart it on each edit while `held` is
  non-empty; when it fires, move `held` into `shown` and notify.
- `last_applied_version: HashMap<server, u64>` for out-of-order drops.
- In `set_problems`:
  1. map the publish;
  2. split it into kept (matches a shown problem), new-outside-span and
     new-inside-span;
  3. `shown` = kept + new-outside-span;
  4. `held` = new-inside-span when within `SETTLE` of the last edit
     (otherwise straight into `shown`).
- On a selection change that leaves `typing_span`, flush `held`. Also flush
  on save.

On `Completion` (`popups.rs`):

- `suppressed_word: Option<usize>`: the word start where Escape was pressed.
  Clear it when the cursor's word start differs, on a non-identifier
  character, or on ⌃Space.
- `origin: Typed | TriggerChar | Manual`: decides whether an empty word
  closes the list.
- A context check in `completion_typed`: skip identifier auto-open when the
  highlight scope at `cursor − 1` is a string or comment.
- One `COMPLETION_DEBOUNCE = 60 ms` constant replacing the 70/60 pair.

On signature help:

- `SIGNATURE_DEBOUNCE = 120 ms`. Use it for trigger characters, retrigger
  characters and content or cursor changes while shown.
- Suppress drawing while `completion.visible()`.
