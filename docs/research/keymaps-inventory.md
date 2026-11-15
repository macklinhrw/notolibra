# Keymaps inventory: every key binding in the native app

> **Since November 3, 2026 the bindings live in the shortcut registry** (`native/crates/app/src/keymap/defaults.rs`; [../keymaps.md](../keymaps.md)), with the decided changes. The file:line references and tables below are the historical snapshot from before that move.

2026-11-03. Appendix to [keymaps.md](keymaps.md). Read from the working tree at commit `e2df2bf5` (with the uncommitted changes present that day), under `native/crates`. Nothing was changed.

## How this was collected

- **Keymap bindings.** Every `KeyBinding::new(…)` call was read with its full arguments by a small script (balanced parentheses, so calls that span lines count once). That gives 390 bindings in 32 files; `grep` counts 386 lines because some lines hold two calls. Each binding's key context was resolved from the file's `CONTEXT` constant or the literal `Some("…")`. `(global)` means the binding has no context (`None`), so it matches anywhere in the window.
- **Keys handled outside the keymap.** Some keys are read directly in `on_key_down`, `capture_key_down` or `intercept_keystrokes` handlers, or in an applet's own registry. They are listed after the tables, from reading each handler.
- **Actions with no key.** These are menu items, ⋯-menu rows and buttons with no binding, from `workspace/menus.rs`, the app menus (`appearance.rs`, `browsing/mod.rs`, `workspace/zen.rs`) and the applet registries.
- **gpui precedence.** It decides which binding wins when two match (see [Zed's key-bindings doc](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/docs/src/key-bindings.md#precedence), which describes the same dispatcher that `vendor/gpui-fast` forks). A binding in a deeper context, such as `CodeEditor` inside `PaneWorkspace`, beats one in an ancestor. A binding with no context matches at the lowest level. Between bindings at the same level, the one bound later wins. Bindings run before a view's own `on_key_down`, so a global or workspace binding takes a key before the terminal's or a canvas's key handler sees it. Multi-key sequences such as `ctrl-w h` are supported. `KeyBinding::load` splits on whitespace, and pending input times out after 1 s (`vendor/gpui-fast/src/window.rs`, `PENDING_INPUT_TIMEOUT`). The app binds no sequences today.

Notation: ⌃ Control, ⌥ Option, ⇧ Shift, ⌘ Command. The gpui column is the string as written in the source.

## 1. Keymap bindings by domain

### Global and app (3)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⌘, | `cmd-,` | OpenSettings | (global) | native/crates/app/src/appearance.rs:325 |
| ⌘Q | `cmd-q` | Quit | (global) | native/crates/app/src/appearance.rs:326 |
| Esc | `escape` | CloseSettings | SettingsDialog | native/crates/app/src/settings_dialog.rs:567 |

### Window, pane, tab, workspace (37)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⌘N | `cmd-n` | NewNote | PaneWorkspace | native/crates/app/src/workspace/launcher_host.rs:41 |
| ⇧⌘N | `cmd-shift-n` | NewNoteOptions | PaneWorkspace | native/crates/app/src/workspace/launcher_host.rs:42 |
| ⇧⌘D | `cmd-shift-d` | DailyNote | PaneWorkspace | native/crates/app/src/workspace/launcher_host.rs:43 |
| ⇧⌘T | `cmd-shift-t` | InsertTemplate | PaneWorkspace | native/crates/app/src/workspace/launcher_host.rs:44 |
| ⌘\ | `cmd-\` | SplitRight | PaneWorkspace | native/crates/app/src/workspace/mod.rs:124 |
| ⌘\| | `cmd-\|` | SplitDown | PaneWorkspace | native/crates/app/src/workspace/mod.rs:126 |
| ⇧⌘M | `cmd-shift-m` | ToggleMaximize | PaneWorkspace | native/crates/app/src/workspace/mod.rs:127 |
| ⌃⌘V | `ctrl-cmd-v` | ToggleFloat | PaneWorkspace | native/crates/app/src/workspace/mod.rs:130 |
| F6 | `f6` | FocusNextGroup | PaneWorkspace | native/crates/app/src/workspace/mod.rs:131 |
| ⇧F6 | `shift-f6` | FocusPreviousGroup | PaneWorkspace | native/crates/app/src/workspace/mod.rs:132 |
| ⌘W | `cmd-w` | CloseTab | PaneWorkspace | native/crates/app/src/workspace/mod.rs:133 |
| ⌥⌘T | `alt-cmd-t` | ReopenClosedTab | PaneWorkspace | native/crates/app/src/workspace/mod.rs:135 |
| ⇧⌘↵ | `cmd-shift-enter` | KeepOpen | PaneWorkspace | native/crates/app/src/workspace/mod.rs:136 |
| ⌘T | `cmd-t` | NewTab | PaneWorkspace | native/crates/app/src/workspace/mod.rs:137 |
| ⌃⌘Z | `ctrl-cmd-z` | ToggleZenMode | (global) | native/crates/app/src/workspace/mod.rs:141 |
| ⌃⌥E | `ctrl-alt-e` | NextWorkspace | (global) | native/crates/app/src/workspace/spaces.rs:76 |
| ⌃⌥Q | `ctrl-alt-q` | PreviousWorkspace | (global) | native/crates/app/src/workspace/spaces.rs:77 |
| ⌃1 | `ctrl-1` | ShowWorkspace1 | (global) | native/crates/app/src/workspace/spaces.rs:78 |
| ⌃2 | `ctrl-2` | ShowWorkspace2 | (global) | native/crates/app/src/workspace/spaces.rs:79 |
| ⌃3 | `ctrl-3` | ShowWorkspace3 | (global) | native/crates/app/src/workspace/spaces.rs:80 |
| ⌃4 | `ctrl-4` | ShowWorkspace4 | (global) | native/crates/app/src/workspace/spaces.rs:81 |
| ⌃5 | `ctrl-5` | ShowWorkspace5 | (global) | native/crates/app/src/workspace/spaces.rs:82 |
| ⌃6 | `ctrl-6` | ShowWorkspace6 | (global) | native/crates/app/src/workspace/spaces.rs:83 |
| ⌃7 | `ctrl-7` | ShowWorkspace7 | (global) | native/crates/app/src/workspace/spaces.rs:84 |
| ⌃8 | `ctrl-8` | ShowWorkspace8 | (global) | native/crates/app/src/workspace/spaces.rs:85 |
| ⌃9 | `ctrl-9` | ShowLastWorkspace | (global) | native/crates/app/src/workspace/spaces.rs:86 |
| ⌘1 | `cmd-1` | ShowTab1 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:14 |
| ⌘2 | `cmd-2` | ShowTab2 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:15 |
| ⌘3 | `cmd-3` | ShowTab3 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:16 |
| ⌘4 | `cmd-4` | ShowTab4 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:17 |
| ⌘5 | `cmd-5` | ShowTab5 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:18 |
| ⌘6 | `cmd-6` | ShowTab6 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:19 |
| ⌘7 | `cmd-7` | ShowTab7 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:20 |
| ⌘8 | `cmd-8` | ShowTab8 | PaneWorkspace | native/crates/app/src/workspace/switching.rs:21 |
| ⌘9 | `cmd-9` | ShowLastTab | PaneWorkspace | native/crates/app/src/workspace/switching.rs:22 |
| ⌃⇥ | `ctrl-tab` | NextTab | PaneWorkspace | native/crates/app/src/workspace/switching.rs:23 |
| ⌃⇧⇥ | `ctrl-shift-tab` | PreviousTab | PaneWorkspace | native/crates/app/src/workspace/switching.rs:24 |

### Navigation and search (22)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ↑ | `up` | OutlineUp | OutlineTree | native/crates/app/src/tools/outline.rs:42 |
| ↓ | `down` | OutlineDown | OutlineTree | native/crates/app/src/tools/outline.rs:43 |
| Home | `home` | OutlineHome | OutlineTree | native/crates/app/src/tools/outline.rs:44 |
| End | `end` | OutlineEnd | OutlineTree | native/crates/app/src/tools/outline.rs:45 |
| ← | `left` | OutlineLeft | OutlineTree | native/crates/app/src/tools/outline.rs:46 |
| → | `right` | OutlineRight | OutlineTree | native/crates/app/src/tools/outline.rs:47 |
| ↵ | `enter` | OutlineEnter | OutlineTree | native/crates/app/src/tools/outline.rs:48 |
| Space | `space` | OutlineSpace | OutlineTree | native/crates/app/src/tools/outline.rs:49 |
| / | `/` | OutlineSearch | OutlineTree | native/crates/app/src/tools/outline.rs:50 |
| ⌘K | `cmd-k` | SearchNotes | (global) | native/crates/app/src/tools/palette.rs:310 |
| ⇧⌘K | `cmd-shift-k` | SearchTabs | (global) | native/crates/app/src/tools/palette.rs:311 |
| ⇥ | `tab` | NextKind | SearchPalette | native/crates/app/src/tools/palette.rs:312 |
| ⇧⇥ | `shift-tab` | PreviousKind | SearchPalette | native/crates/app/src/tools/palette.rs:313 |
| ⌘1 | `cmd-1` | OpenResult1 | SearchPalette | native/crates/app/src/tools/palette.rs:314 |
| ⌘2 | `cmd-2` | OpenResult2 | SearchPalette | native/crates/app/src/tools/palette.rs:315 |
| ⌘3 | `cmd-3` | OpenResult3 | SearchPalette | native/crates/app/src/tools/palette.rs:316 |
| ⌘4 | `cmd-4` | OpenResult4 | SearchPalette | native/crates/app/src/tools/palette.rs:317 |
| ⌘5 | `cmd-5` | OpenResult5 | SearchPalette | native/crates/app/src/tools/palette.rs:318 |
| ⌘6 | `cmd-6` | OpenResult6 | SearchPalette | native/crates/app/src/tools/palette.rs:319 |
| ⌘7 | `cmd-7` | OpenResult7 | SearchPalette | native/crates/app/src/tools/palette.rs:320 |
| ⌘8 | `cmd-8` | OpenResult8 | SearchPalette | native/crates/app/src/tools/palette.rs:321 |
| ⌘9 | `cmd-9` | OpenResult9 | SearchPalette | native/crates/app/src/tools/palette.rs:322 |

### Note editor (text, blocks, outline) (81)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ← | `left` | CharLeft | NotolibraEditor | native/crates/app/src/editor/view.rs:115 |
| → | `right` | CharRight | NotolibraEditor | native/crates/app/src/editor/view.rs:116 |
| ↑ | `up` | LineUp | NotolibraEditor | native/crates/app/src/editor/view.rs:117 |
| ↓ | `down` | LineDown | NotolibraEditor | native/crates/app/src/editor/view.rs:118 |
| ⌥← | `alt-left` | GroupLeft | NotolibraEditor | native/crates/app/src/editor/view.rs:119 |
| ⌥→ | `alt-right` | GroupRight | NotolibraEditor | native/crates/app/src/editor/view.rs:120 |
| ⌘← | `cmd-left` | Home | NotolibraEditor | native/crates/app/src/editor/view.rs:121 |
| ⌘→ | `cmd-right` | End | NotolibraEditor | native/crates/app/src/editor/view.rs:122 |
| Home | `home` | Home | NotolibraEditor | native/crates/app/src/editor/view.rs:123 |
| End | `end` | End | NotolibraEditor | native/crates/app/src/editor/view.rs:124 |
| ⌃A | `ctrl-a` | LineStart | NotolibraEditor | native/crates/app/src/editor/view.rs:125 |
| ⌃E | `ctrl-e` | LineEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:126 |
| ⌘↑ | `cmd-up` | DocStart | NotolibraEditor | native/crates/app/src/editor/view.rs:127 |
| ⌘↓ | `cmd-down` | DocEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:128 |
| ⌘Home | `cmd-home` | DocStart | NotolibraEditor | native/crates/app/src/editor/view.rs:129 |
| ⌘End | `cmd-end` | DocEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:130 |
| PgUp | `pageup` | PageUp | NotolibraEditor | native/crates/app/src/editor/view.rs:131 |
| PgDn | `pagedown` | PageDown | NotolibraEditor | native/crates/app/src/editor/view.rs:132 |
| ⌃↑ | `ctrl-up` | PageUp | NotolibraEditor | native/crates/app/src/editor/view.rs:133 |
| ⌃↓ | `ctrl-down` | PageDown | NotolibraEditor | native/crates/app/src/editor/view.rs:134 |
| ⇧← | `shift-left` | SelectCharLeft | NotolibraEditor | native/crates/app/src/editor/view.rs:135 |
| ⇧→ | `shift-right` | SelectCharRight | NotolibraEditor | native/crates/app/src/editor/view.rs:136 |
| ⇧↑ | `shift-up` | SelectLineUp | NotolibraEditor | native/crates/app/src/editor/view.rs:137 |
| ⇧↓ | `shift-down` | SelectLineDown | NotolibraEditor | native/crates/app/src/editor/view.rs:138 |
| ⌥⇧← | `alt-shift-left` | SelectGroupLeft | NotolibraEditor | native/crates/app/src/editor/view.rs:139 |
| ⌥⇧→ | `alt-shift-right` | SelectGroupRight | NotolibraEditor | native/crates/app/src/editor/view.rs:140 |
| ⇧⌘← | `cmd-shift-left` | SelectHome | NotolibraEditor | native/crates/app/src/editor/view.rs:141 |
| ⇧⌘→ | `cmd-shift-right` | SelectEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:142 |
| ⇧Home | `shift-home` | SelectHome | NotolibraEditor | native/crates/app/src/editor/view.rs:143 |
| ⇧End | `shift-end` | SelectEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:144 |
| ⌃⇧A | `ctrl-shift-a` | SelectLineStart | NotolibraEditor | native/crates/app/src/editor/view.rs:145 |
| ⌃⇧E | `ctrl-shift-e` | SelectLineEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:146 |
| ⇧⌘↑ | `cmd-shift-up` | SelectDocStart | NotolibraEditor | native/crates/app/src/editor/view.rs:147 |
| ⇧⌘↓ | `cmd-shift-down` | SelectDocEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:148 |
| ⇧PgUp | `shift-pageup` | SelectPageUp | NotolibraEditor | native/crates/app/src/editor/view.rs:149 |
| ⇧PgDn | `shift-pagedown` | SelectPageDown | NotolibraEditor | native/crates/app/src/editor/view.rs:150 |
| ⌘A | `cmd-a` | SelectAll | NotolibraEditor | native/crates/app/src/editor/view.rs:151 |
| ⌃L | `ctrl-l` | SelectLine | NotolibraEditor | native/crates/app/src/editor/view.rs:152 |
| Esc | `escape` | SimplifySelection | NotolibraEditor | native/crates/app/src/editor/view.rs:153 |
| ⌫ | `backspace` | Backspace | NotolibraEditor | native/crates/app/src/editor/view.rs:154 |
| ⇧⌫ | `shift-backspace` | Backspace | NotolibraEditor | native/crates/app/src/editor/view.rs:155 |
| ⌦ | `delete` | Delete | NotolibraEditor | native/crates/app/src/editor/view.rs:156 |
| ⌃D | `ctrl-d` | Delete | NotolibraEditor | native/crates/app/src/editor/view.rs:157 |
| ⌃H | `ctrl-h` | DeleteCharBackward | NotolibraEditor | native/crates/app/src/editor/view.rs:158 |
| ⌥⌫ | `alt-backspace` | DeleteGroupBackward | NotolibraEditor | native/crates/app/src/editor/view.rs:159 |
| ⌃⌥H | `ctrl-alt-h` | DeleteGroupBackward | NotolibraEditor | native/crates/app/src/editor/view.rs:160 |
| ⌥⌦ | `alt-delete` | DeleteGroupForward | NotolibraEditor | native/crates/app/src/editor/view.rs:161 |
| ⌘⌫ | `cmd-backspace` | DeleteLineBoundaryBackward | NotolibraEditor | native/crates/app/src/editor/view.rs:162 |
| ⌘⌦ | `cmd-delete` | DeleteLineBoundaryForward | NotolibraEditor | native/crates/app/src/editor/view.rs:163 |
| ⌃K | `ctrl-k` | DeleteToLineEnd | NotolibraEditor | native/crates/app/src/editor/view.rs:164 |
| ↵ | `enter` | Enter | NotolibraEditor | native/crates/app/src/editor/view.rs:165 |
| ⇧↵ | `shift-enter` | ShiftEnter | NotolibraEditor | native/crates/app/src/editor/view.rs:166 |
| ⌘↵ | `cmd-enter` | InsertBlankLine | NotolibraEditor | native/crates/app/src/editor/view.rs:167 |
| ⇥ | `tab` | Tab | NotolibraEditor | native/crates/app/src/editor/view.rs:168 |
| ⇧⇥ | `shift-tab` | ShiftTab | NotolibraEditor | native/crates/app/src/editor/view.rs:169 |
| ⌘] | `cmd-]` | IndentMore | NotolibraEditor | native/crates/app/src/editor/view.rs:170 |
| ⌘[ | `cmd-[` | IndentLess | NotolibraEditor | native/crates/app/src/editor/view.rs:171 |
| ⌘C | `cmd-c` | Copy | NotolibraEditor | native/crates/app/src/editor/view.rs:172 |
| ⌘E | `cmd-e` | CopyBlockEmbed | NotolibraEditor | native/crates/app/src/editor/view.rs:173 |
| ⇧⌘B | `cmd-shift-b` | ChooseBlockReference | NotolibraEditor | native/crates/app/src/editor/view.rs:175 |
| ⌃⇧B | `ctrl-shift-b` | ChooseBlockReference | NotolibraEditor | native/crates/app/src/editor/view.rs:176 |
| ⌥⇧⌘B | `cmd-alt-shift-b` | ChooseBlockEmbed | NotolibraEditor | native/crates/app/src/editor/view.rs:177 |
| ⌃⌥⇧B | `ctrl-alt-shift-b` | ChooseBlockEmbed | NotolibraEditor | native/crates/app/src/editor/view.rs:178 |
| ⌘D | `cmd-d` | SelectNextOccurrence | NotolibraEditor | native/crates/app/src/editor/view.rs:180 |
| ⇧⌘L | `cmd-shift-l` | SelectSelectionMatches | NotolibraEditor | native/crates/app/src/editor/view.rs:181 |
| ⌘F | `cmd-f` | OpenSearch | NotolibraEditor | native/crates/app/src/editor/view.rs:182 |
| ⌘G | `cmd-g` | FindNext | NotolibraEditor | native/crates/app/src/editor/view.rs:183 |
| ⇧⌘G | `cmd-shift-g` | FindPrevious | NotolibraEditor | native/crates/app/src/editor/view.rs:184 |
| F3 | `f3` | FindNext | NotolibraEditor | native/crates/app/src/editor/view.rs:185 |
| ⇧F3 | `shift-f3` | FindPrevious | NotolibraEditor | native/crates/app/src/editor/view.rs:186 |
| ⌘F | `cmd-f` | OpenSearch | SearchPanel | native/crates/app/src/editor/view.rs:189 |
| ⌘G | `cmd-g` | FindNext | SearchPanel | native/crates/app/src/editor/view.rs:190 |
| ⇧⌘G | `cmd-shift-g` | FindPrevious | SearchPanel | native/crates/app/src/editor/view.rs:191 |
| ⌘X | `cmd-x` | Cut | NotolibraEditor | native/crates/app/src/editor/view.rs:192 |
| ⌘V | `cmd-v` | Paste | NotolibraEditor | native/crates/app/src/editor/view.rs:193 |
| ⌘Z | `cmd-z` | Undo | NotolibraEditor | native/crates/app/src/editor/view.rs:194 |
| ⇧⌘Z | `cmd-shift-z` | Redo | NotolibraEditor | native/crates/app/src/editor/view.rs:195 |
| ⌘Y | `cmd-y` | Redo | NotolibraEditor | native/crates/app/src/editor/view.rs:196 |
| ⌘U | `cmd-u` | UndoSelection | NotolibraEditor | native/crates/app/src/editor/view.rs:197 |
| ⇧⌘U | `cmd-shift-u` | RedoSelection | NotolibraEditor | native/crates/app/src/editor/view.rs:198 |
| ⌘S | `cmd-s` | SaveNote | NotePane | native/crates/app/src/note_pane.rs:90 |

### Code and notebooks (128)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ← | `left` | Left | CodeEditor | native/crates/app/src/code/editor.rs:47 |
| → | `right` | Right | CodeEditor | native/crates/app/src/code/editor.rs:48 |
| ↑ | `up` | Up | CodeEditor | native/crates/app/src/code/editor.rs:49 |
| ↓ | `down` | Down | CodeEditor | native/crates/app/src/code/editor.rs:50 |
| ⌥← | `alt-left` | WordLeft | CodeEditor | native/crates/app/src/code/editor.rs:51 |
| ⌥→ | `alt-right` | WordRight | CodeEditor | native/crates/app/src/code/editor.rs:52 |
| PgUp | `pageup` | PageUp | CodeEditor | native/crates/app/src/code/editor.rs:53 |
| PgDn | `pagedown` | PageDown | CodeEditor | native/crates/app/src/code/editor.rs:54 |
| Home | `home` | LineStart | CodeEditor | native/crates/app/src/code/editor.rs:55 |
| ⌘← | `cmd-left` | LineStart | CodeEditor | native/crates/app/src/code/editor.rs:56 |
| End | `end` | LineEnd | CodeEditor | native/crates/app/src/code/editor.rs:57 |
| ⌘→ | `cmd-right` | LineEnd | CodeEditor | native/crates/app/src/code/editor.rs:58 |
| ⌘Home | `cmd-home` | DocumentStart | CodeEditor | native/crates/app/src/code/editor.rs:59 |
| ⌘↑ | `cmd-up` | DocumentStart | CodeEditor | native/crates/app/src/code/editor.rs:60 |
| ⌘End | `cmd-end` | DocumentEnd | CodeEditor | native/crates/app/src/code/editor.rs:61 |
| ⌘↓ | `cmd-down` | DocumentEnd | CodeEditor | native/crates/app/src/code/editor.rs:62 |
| ⇧← | `shift-left` | SelectLeft | CodeEditor | native/crates/app/src/code/editor.rs:63 |
| ⇧→ | `shift-right` | SelectRight | CodeEditor | native/crates/app/src/code/editor.rs:64 |
| ⇧↑ | `shift-up` | SelectUp | CodeEditor | native/crates/app/src/code/editor.rs:65 |
| ⇧↓ | `shift-down` | SelectDown | CodeEditor | native/crates/app/src/code/editor.rs:66 |
| ⌥⇧← | `alt-shift-left` | SelectWordLeft | CodeEditor | native/crates/app/src/code/editor.rs:67 |
| ⌥⇧→ | `alt-shift-right` | SelectWordRight | CodeEditor | native/crates/app/src/code/editor.rs:68 |
| ⇧PgUp | `shift-pageup` | SelectPageUp | CodeEditor | native/crates/app/src/code/editor.rs:69 |
| ⇧PgDn | `shift-pagedown` | SelectPageDown | CodeEditor | native/crates/app/src/code/editor.rs:70 |
| ⇧Home | `shift-home` | SelectLineStart | CodeEditor | native/crates/app/src/code/editor.rs:71 |
| ⇧⌘← | `cmd-shift-left` | SelectLineStart | CodeEditor | native/crates/app/src/code/editor.rs:72 |
| ⇧End | `shift-end` | SelectLineEnd | CodeEditor | native/crates/app/src/code/editor.rs:73 |
| ⇧⌘→ | `cmd-shift-right` | SelectLineEnd | CodeEditor | native/crates/app/src/code/editor.rs:74 |
| ⇧⌘Home | `cmd-shift-home` | SelectDocumentStart | CodeEditor | native/crates/app/src/code/editor.rs:75 |
| ⇧⌘↑ | `cmd-shift-up` | SelectDocumentStart | CodeEditor | native/crates/app/src/code/editor.rs:76 |
| ⇧⌘End | `cmd-shift-end` | SelectDocumentEnd | CodeEditor | native/crates/app/src/code/editor.rs:77 |
| ⇧⌘↓ | `cmd-shift-down` | SelectDocumentEnd | CodeEditor | native/crates/app/src/code/editor.rs:78 |
| ⌘A | `cmd-a` | SelectAll | CodeEditor | native/crates/app/src/code/editor.rs:79 |
| ⌫ | `backspace` | DeleteLeft | CodeEditor | native/crates/app/src/code/editor.rs:80 |
| ⇧⌫ | `shift-backspace` | DeleteLeft | CodeEditor | native/crates/app/src/code/editor.rs:81 |
| ⌥⌫ | `alt-backspace` | DeleteWordLeft | CodeEditor | native/crates/app/src/code/editor.rs:82 |
| ⌦ | `delete` | DeleteRight | CodeEditor | native/crates/app/src/code/editor.rs:83 |
| ↵ | `enter` | Newline | CodeEditor | native/crates/app/src/code/editor.rs:84 |
| ⇥ | `tab` | Tab | CodeEditor | native/crates/app/src/code/editor.rs:85 |
| ⇧⇥ | `shift-tab` | Outdent | CodeEditor | native/crates/app/src/code/editor.rs:86 |
| ⌘Z | `cmd-z` | Undo | CodeEditor | native/crates/app/src/code/editor.rs:87 |
| ⇧⌘Z | `cmd-shift-z` | Redo | CodeEditor | native/crates/app/src/code/editor.rs:88 |
| ⌘Y | `cmd-y` | Redo | CodeEditor | native/crates/app/src/code/editor.rs:89 |
| ⌥⌘↑ | `cmd-alt-up` | AddCursorAbove | CodeEditor | native/crates/app/src/code/editor.rs:90 |
| ⌥⌘↓ | `cmd-alt-down` | AddCursorBelow | CodeEditor | native/crates/app/src/code/editor.rs:91 |
| ⌘D | `cmd-d` | AddNextOccurrence | CodeEditor | native/crates/app/src/code/editor.rs:92 |
| Esc | `escape` | SingleCursor | CodeEditor | native/crates/app/src/code/editor.rs:93 |
| ⌘S | `cmd-s` | Save | CodeEditor | native/crates/app/src/code/editor.rs:94 |
| F12 | `f12` | GoToDefinition | CodeEditor | native/crates/app/src/code/editor.rs:95 |
| ⌘/ | `cmd-/` | ToggleLineComment | CodeEditor | native/crates/app/src/code/editor.rs:96 |
| ⌥↑ | `alt-up` | MoveLinesUp | CodeEditor | native/crates/app/src/code/editor.rs:97 |
| ⌥↓ | `alt-down` | MoveLinesDown | CodeEditor | native/crates/app/src/code/editor.rs:98 |
| ⌥⇧↑ | `alt-shift-up` | CopyLinesUp | CodeEditor | native/crates/app/src/code/editor.rs:99 |
| ⌥⇧↓ | `alt-shift-down` | CopyLinesDown | CodeEditor | native/crates/app/src/code/editor.rs:100 |
| ⇧⌘K | `cmd-shift-k` | DeleteLines | CodeEditor | native/crates/app/src/code/editor.rs:101 |
| ⌘↵ | `cmd-enter` | InsertLineBelow | CodeEditor | native/crates/app/src/code/editor.rs:102 |
| ⌘F | `cmd-f` | Find | CodeEditor | native/crates/app/src/code/editor.rs:103 |
| ⌥⌘F | `cmd-alt-f` | Replace | CodeEditor | native/crates/app/src/code/editor.rs:104 |
| F3 | `f3` | FindNext | CodeEditor | native/crates/app/src/code/editor.rs:105 |
| ⌘G | `cmd-g` | FindNext | CodeEditor | native/crates/app/src/code/editor.rs:106 |
| ⇧F3 | `shift-f3` | FindPrevious | CodeEditor | native/crates/app/src/code/editor.rs:107 |
| ⇧⌘G | `cmd-shift-g` | FindPrevious | CodeEditor | native/crates/app/src/code/editor.rs:108 |
| ⌥⇧F | `alt-shift-f` | FormatDocument | CodeEditor | native/crates/app/src/code/editor.rs:109 |
| ⌃Space | `ctrl-space` | TriggerCompletion | CodeEditor | native/crates/app/src/code/editor.rs:110 |
| ⌃⇧Space | `ctrl-shift-space` | TriggerSignatureHelp | CodeEditor | native/crates/app/src/code/editor.rs:111 |
| ⌘C | `cmd-c` | Copy | CodeEditor | native/crates/app/src/code/editor.rs:112 |
| ⌘X | `cmd-x` | Cut | CodeEditor | native/crates/app/src/code/editor.rs:113 |
| ⌘V | `cmd-v` | Paste | CodeEditor | native/crates/app/src/code/editor.rs:114 |
| ⌥⌘[ | `cmd-alt-[` | Fold | CodeEditor | native/crates/app/src/code/editor.rs:116 |
| ⌥⌘] | `cmd-alt-]` | Unfold | CodeEditor | native/crates/app/src/code/editor.rs:117 |
| ⌥⇧⌘[ | `cmd-alt-shift-[` | FoldAll | CodeEditor | native/crates/app/src/code/editor.rs:118 |
| ⌥⇧⌘] | `cmd-alt-shift-]` | UnfoldAll | CodeEditor | native/crates/app/src/code/editor.rs:119 |
| ⌥⌘{ | `cmd-alt-{` | FoldAll | CodeEditor | native/crates/app/src/code/editor.rs:121 |
| ⌥⌘} | `cmd-alt-}` | UnfoldAll | CodeEditor | native/crates/app/src/code/editor.rs:122 |
| ⌥Z | `alt-z` | ToggleWordWrap | CodeEditor | native/crates/app/src/code/editor.rs:123 |
| ⌥L | `alt-l` | ToggleLanguageServers | CodeEditor | native/crates/app/src/code/editor.rs:124 |
| F8 | `f8` | NextProblem | CodeEditor | native/crates/app/src/code/editor.rs:125 |
| ⇧F8 | `shift-f8` | PreviousProblem | CodeEditor | native/crates/app/src/code/editor.rs:126 |
| ⌘U | `cmd-u` | UndoSelection | CodeEditor | native/crates/app/src/code/editor.rs:127 |
| ⇧⌘L | `cmd-shift-l` | SelectAllOccurrences | CodeEditor | native/crates/app/src/code/editor.rs:128 |
| ⌘] | `cmd-]` | IndentLines | CodeEditor | native/crates/app/src/code/editor.rs:129 |
| ⌘[ | `cmd-[` | OutdentLines | CodeEditor | native/crates/app/src/code/editor.rs:130 |
| ⌥⌦ | `alt-delete` | DeleteWordRight | CodeEditor | native/crates/app/src/code/editor.rs:131 |
| ⌃G | `ctrl-g` | GoToLine | CodeEditor | native/crates/app/src/code/editor.rs:132 |
| ⌘J | `cmd-j` | JoinLines | CodeEditor | native/crates/app/src/code/editor.rs:133 |
| ⌃T | `ctrl-t` | Transpose | CodeEditor | native/crates/app/src/code/editor.rs:134 |
| ⌘⌫ | `cmd-backspace` | DeleteToLineStart | CodeEditor | native/crates/app/src/code/editor.rs:135 |
| ⌃K | `ctrl-k` | DeleteToLineEnd | CodeEditor | native/crates/app/src/code/editor.rs:136 |
| ⌃⌥← | `ctrl-alt-left` | SubwordLeft | CodeEditor | native/crates/app/src/code/editor.rs:137 |
| ⌃⌥→ | `ctrl-alt-right` | SubwordRight | CodeEditor | native/crates/app/src/code/editor.rs:138 |
| ⌃⌥⇧← | `ctrl-alt-shift-left` | SelectSubwordLeft | CodeEditor | native/crates/app/src/code/editor.rs:139 |
| ⌃⌥⇧→ | `ctrl-alt-shift-right` | SelectSubwordRight | CodeEditor | native/crates/app/src/code/editor.rs:140 |
| ⇧⌘\ | `cmd-shift-\` | JumpToBracket | CodeEditor | native/crates/app/src/code/editor.rs:141 |
| ⌘\| | `cmd-\|` | JumpToBracket | CodeEditor | native/crates/app/src/code/editor.rs:142 |
| ⌃⇧⌘→ | `ctrl-shift-cmd-right` | ExpandSelection | CodeEditor | native/crates/app/src/code/editor.rs:143 |
| ⌃⇧⌘← | `ctrl-shift-cmd-left` | ShrinkSelection | CodeEditor | native/crates/app/src/code/editor.rs:144 |
| ⌥⇧I | `alt-shift-i` | AddCursorsToLineEnds | CodeEditor | native/crates/app/src/code/editor.rs:145 |
| F5 | `f5` | SortLines | CodeEditor | native/crates/app/src/code/editor.rs:146 |
| ⌃⇧U | `ctrl-shift-u` | UpperCase | CodeEditor | native/crates/app/src/code/editor.rs:147 |
| ⌃⇧L | `ctrl-shift-l` | LowerCase | CodeEditor | native/crates/app/src/code/editor.rs:148 |
| ⌃A | `ctrl-a` | LineStart | CodeEditor | native/crates/app/src/code/editor.rs:150 |
| ⌃E | `ctrl-e` | LineEnd | CodeEditor | native/crates/app/src/code/editor.rs:151 |
| ⌃F | `ctrl-f` | Right | CodeEditor | native/crates/app/src/code/editor.rs:152 |
| ⌃B | `ctrl-b` | Left | CodeEditor | native/crates/app/src/code/editor.rs:153 |
| ⌃N | `ctrl-n` | Down | CodeEditor | native/crates/app/src/code/editor.rs:154 |
| ⌃P | `ctrl-p` | Up | CodeEditor | native/crates/app/src/code/editor.rs:155 |
| ⌃D | `ctrl-d` | DeleteRight | CodeEditor | native/crates/app/src/code/editor.rs:156 |
| ⌃H | `ctrl-h` | DeleteLeft | CodeEditor | native/crates/app/src/code/editor.rs:157 |
| ⌃⇧A | `ctrl-shift-a` | SelectLineStart | CodeEditor | native/crates/app/src/code/editor.rs:158 |
| ⌃⇧E | `ctrl-shift-e` | SelectLineEnd | CodeEditor | native/crates/app/src/code/editor.rs:159 |
| ⇧↵ | `shift-enter` | FindPreviousMatch | CodeFindBar | native/crates/app/src/code/find.rs:24 |
| ⌥⌘↵ | `cmd-alt-enter` | ReplaceAllMatches | CodeFindBar | native/crates/app/src/code/find.rs:25 |
| ⌥⌘C | `cmd-alt-c` | ToggleCase | CodeFindBar | native/crates/app/src/code/find.rs:26 |
| ⌥⌘W | `cmd-alt-w` | ToggleWord | CodeFindBar | native/crates/app/src/code/find.rs:27 |
| ⌥⌘R | `cmd-alt-r` | ToggleRegex | CodeFindBar | native/crates/app/src/code/find.rs:28 |
| ⌘F | `cmd-f` | Find | CodeFindBar | native/crates/app/src/code/find.rs:29 |
| ⌥⌘F | `cmd-alt-f` | Replace | CodeFindBar | native/crates/app/src/code/find.rs:30 |
| F3 | `f3` | FindNext | CodeFindBar | native/crates/app/src/code/find.rs:31 |
| ⌘G | `cmd-g` | FindNext | CodeFindBar | native/crates/app/src/code/find.rs:32 |
| ⇧F3 | `shift-f3` | FindPrevious | CodeFindBar | native/crates/app/src/code/find.rs:33 |
| ⇧⌘G | `cmd-shift-g` | FindPrevious | CodeFindBar | native/crates/app/src/code/find.rs:34 |
| ⌘↵ | `cmd-enter` | RunCell | NotebookCell | native/crates/app/src/code/notebook.rs:58 |
| ⇧↵ | `shift-enter` | RunCellAndAdvance | NotebookCell | native/crates/app/src/code/notebook.rs:59 |
| ⌥↵ | `alt-enter` | RunCellAndInsert | NotebookCell | native/crates/app/src/code/notebook.rs:60 |
| ⌘S | `cmd-s` | SaveNotebook | NotebookCell | native/crates/app/src/code/notebook.rs:62 |
| ⌘S | `cmd-s` | SaveNotebook | Notebook | native/crates/app/src/code/notebook.rs:63 |
| ⌘Z | `cmd-z` | Undo | Notebook | native/crates/app/src/code/notebook.rs:65 |
| ⇧⌘Z | `cmd-shift-z` | Redo | Notebook | native/crates/app/src/code/notebook.rs:66 |

### Terminal (5)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⌘C | `cmd-c` | CopySelection | TerminalPane | native/crates/app/src/terminal/mod.rs:44 |
| ⌘V | `cmd-v` | PasteText | TerminalPane | native/crates/app/src/terminal/mod.rs:45 |
| ⌘K | `cmd-k` | Clear | TerminalPane | native/crates/app/src/terminal/mod.rs:46 |
| ⇥ | `tab` | SendTab | TerminalPane | native/crates/app/src/terminal/mod.rs:50 |
| ⇧⇥ | `shift-tab` | SendBacktab | TerminalPane | native/crates/app/src/terminal/mod.rs:51 |

### Chat (26)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⌘L | `cmd-l` | AddToChat | (global) | native/crates/app/src/chat/mod.rs:172 |
| ⌘F | `cmd-f` | FindInChat | ChatPane | native/crates/app/src/chat/pane/find_bar.rs:34 |
| ⌘G | `cmd-g` | FindNextInChat | ChatPane | native/crates/app/src/chat/pane/find_bar.rs:35 |
| ⇧⌘G | `cmd-shift-g` | FindPreviousInChat | ChatPane | native/crates/app/src/chat/pane/find_bar.rs:36 |
| ⌘F | `cmd-f` | FindInChat | ChatFindBar | native/crates/app/src/chat/pane/find_bar.rs:37 |
| ⌘G | `cmd-g` | FindNextInChat | ChatFindBar | native/crates/app/src/chat/pane/find_bar.rs:38 |
| ⇧⌘G | `cmd-shift-g` | FindPreviousInChat | ChatFindBar | native/crates/app/src/chat/pane/find_bar.rs:39 |
| ⌘N | `cmd-n` | NewChatKey | ChatPane | native/crates/app/src/chat/pane/keys.rs:38 |
| ⇧⌘[ | `cmd-shift-[` | PreviousChat | ChatPane | native/crates/app/src/chat/pane/keys.rs:40 |
| ⌘{ | `cmd-{` | PreviousChat | ChatPane | native/crates/app/src/chat/pane/keys.rs:41 |
| ⇧⌘] | `cmd-shift-]` | NextChat | ChatPane | native/crates/app/src/chat/pane/keys.rs:42 |
| ⌘} | `cmd-}` | NextChat | ChatPane | native/crates/app/src/chat/pane/keys.rs:43 |
| ⌥⌘/ | `alt-cmd-/` | ToggleModelPicker | ChatPane | native/crates/app/src/chat/pane/keys.rs:44 |
| ⇧⌘E | `cmd-shift-e` | OpenEffortMenu | ChatPane | native/crates/app/src/chat/pane/keys.rs:45 |
| ⇧⌘A | `cmd-shift-a` | OpenPermissionsMenu | ChatPane | native/crates/app/src/chat/pane/keys.rs:46 |
| ⌥⌘1 | `alt-cmd-1` | JumpToChat1 | ChatPane | native/crates/app/src/chat/pane/keys.rs:47 |
| ⌥⌘2 | `alt-cmd-2` | JumpToChat2 | ChatPane | native/crates/app/src/chat/pane/keys.rs:48 |
| ⌥⌘3 | `alt-cmd-3` | JumpToChat3 | ChatPane | native/crates/app/src/chat/pane/keys.rs:49 |
| ⌥⌘4 | `alt-cmd-4` | JumpToChat4 | ChatPane | native/crates/app/src/chat/pane/keys.rs:50 |
| ⌥⌘5 | `alt-cmd-5` | JumpToChat5 | ChatPane | native/crates/app/src/chat/pane/keys.rs:51 |
| ⌥⌘6 | `alt-cmd-6` | JumpToChat6 | ChatPane | native/crates/app/src/chat/pane/keys.rs:52 |
| ⌥⌘7 | `alt-cmd-7` | JumpToChat7 | ChatPane | native/crates/app/src/chat/pane/keys.rs:53 |
| ⌥⌘8 | `alt-cmd-8` | JumpToChat8 | ChatPane | native/crates/app/src/chat/pane/keys.rs:54 |
| ⌥⌘9 | `alt-cmd-9` | JumpToChat9 | ChatPane | native/crates/app/src/chat/pane/keys.rs:55 |
| ⌘V | `cmd-v` | PasteIntoComposer | ChatPane | native/crates/app/src/chat/pane/keys.rs:57 |
| ⌘C | `cmd-c` | CopySelection | ChatPane | native/crates/app/src/chat/pane/select.rs:17 |

### Web browsing (9)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⇥ | `tab` | PageTab | BrowserPane | native/crates/app/src/browser_pane.rs:1701 |
| ⇧⇥ | `shift-tab` | PageBacktab | BrowserPane | native/crates/app/src/browser_pane.rs:1702 |
| ⇧⌘S | `cmd-shift-s` | SavePage | BrowserPane | native/crates/app/src/browser_pane.rs:1704 |
| ← | `left` | NewerPage | BookmarksBrowser | native/crates/app/src/browsing/bookmarks_browser.rs:43 |
| → | `right` | OlderPage | BookmarksBrowser | native/crates/app/src/browsing/bookmarks_browser.rs:43 |
| Esc | `escape` | CloseImport | ImportDialog | native/crates/app/src/browsing/import_dialog.rs:35 |
| ⇧⌘H | `cmd-shift-h` | ShowHistory | (global) | native/crates/app/src/browsing/mod.rs:93 |
| ⇧⌘O | `cmd-shift-o` | ShowBookmarks | (global) | native/crates/app/src/browsing/mod.rs:94 |
| ⌘D | `cmd-d` | BookmarkPage | BrowserPane | native/crates/app/src/browsing/mod.rs:95 |

### Readers (17)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⌘F | `cmd-f` | Find | PdfPane | native/crates/app/src/pdf/mod.rs:77 |
| Esc | `escape` | Cancel | PdfPane | native/crates/app/src/pdf/mod.rs:78 |
| ⌘= | `cmd-=` | ZoomIn | PdfPane | native/crates/app/src/pdf/mod.rs:79 |
| ⌘+ | `cmd-+` | ZoomIn | PdfPane | native/crates/app/src/pdf/mod.rs:80 |
| ⌘- | `cmd--` | ZoomOut | PdfPane | native/crates/app/src/pdf/mod.rs:81 |
| ⌘0 | `cmd-0` | ZoomReset | PdfPane | native/crates/app/src/pdf/mod.rs:82 |
| ⌥⇧⌘Z | `cmd-alt-shift-z` | SaveTrace | PdfPane | native/crates/app/src/pdf/mod.rs:83 |
| PgDn | `pagedown` | NextPage | PdfPane | native/crates/app/src/pdf/mod.rs:84 |
| PgUp | `pageup` | PreviousPage | PdfPane | native/crates/app/src/pdf/mod.rs:85 |
| ⌘C | `cmd-c` | Copy | PdfPane | native/crates/app/src/pdf/mod.rs:86 |
| ⌘A | `cmd-a` | SelectAll | PdfPane | native/crates/app/src/pdf/mod.rs:87 |
| ↑ | `up` | LineUp | PdfPane | native/crates/app/src/pdf/mod.rs:88 |
| ↓ | `down` | LineDown | PdfPane | native/crates/app/src/pdf/mod.rs:89 |
| Space | `space` | ScreenDown | PdfPane | native/crates/app/src/pdf/mod.rs:90 |
| ⇧Space | `shift-space` | ScreenUp | PdfPane | native/crates/app/src/pdf/mod.rs:91 |
| Home | `home` | Top | PdfPane | native/crates/app/src/pdf/mod.rs:92 |
| End | `end` | Bottom | PdfPane | native/crates/app/src/pdf/mod.rs:93 |

### Artboard and library (2)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⌘V | `cmd-v` | PasteImages | Artboard | native/crates/app/src/artboard/chrome/mod.rs:30 |
| ⌘V | `cmd-v` | PasteFiles | Library | native/crates/app/src/library/mod.rs:48 |

### Tool panes (calendar, graph, explorer, launcher) (56)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ↑ | `up` | SelectPrevious | Explorer | native/crates/app/src/explorer/mod.rs:84 |
| ↓ | `down` | SelectNext | Explorer | native/crates/app/src/explorer/mod.rs:85 |
| ⇧↑ | `shift-up` | ExtendPrevious | Explorer | native/crates/app/src/explorer/mod.rs:86 |
| ⇧↓ | `shift-down` | ExtendNext | Explorer | native/crates/app/src/explorer/mod.rs:87 |
| Home | `home` | SelectFirst | Explorer | native/crates/app/src/explorer/mod.rs:88 |
| End | `end` | SelectLast | Explorer | native/crates/app/src/explorer/mod.rs:89 |
| ← | `left` | CollapseOrParent | Explorer | native/crates/app/src/explorer/mod.rs:90 |
| → | `right` | ExpandOrChild | Explorer | native/crates/app/src/explorer/mod.rs:91 |
| ↵ | `enter` | OpenSelected | Explorer | native/crates/app/src/explorer/mod.rs:92 |
| Space | `space` | OpenSelected | Explorer | native/crates/app/src/explorer/mod.rs:93 |
| ⌘A | `cmd-a` | SelectAllVisible | Explorer | native/crates/app/src/explorer/mod.rs:94 |
| F2 | `f2` | RenameSelected | Explorer | native/crates/app/src/explorer/mod.rs:95 |
| ⌦ | `delete` | TrashSelected | Explorer | native/crates/app/src/explorer/mod.rs:96 |
| ⌫ | `backspace` | TrashSelected | Explorer | native/crates/app/src/explorer/mod.rs:97 |
| ⌘⌫ | `cmd-backspace` | TrashSelected | Explorer | native/crates/app/src/explorer/mod.rs:98 |
| ⌘X | `cmd-x` | CutFiles | Explorer | native/crates/app/src/explorer/mod.rs:99 |
| ⌘C | `cmd-c` | CopyFiles | Explorer | native/crates/app/src/explorer/mod.rs:100 |
| ⌘V | `cmd-v` | PasteFiles | Explorer | native/crates/app/src/explorer/mod.rs:101 |
| ⌘Z | `cmd-z` | UndoFiles | Explorer | native/crates/app/src/explorer/mod.rs:102 |
| ⇧⌘Z | `cmd-shift-z` | RedoFiles | Explorer | native/crates/app/src/explorer/mod.rs:103 |
| ⌃Y | `ctrl-y` | RedoFiles | Explorer | native/crates/app/src/explorer/mod.rs:104 |
| ⌘N | `cmd-n` | NewNote | Explorer | native/crates/app/src/explorer/mod.rs:105 |
| Esc | `escape` | ClearSelection | Explorer | native/crates/app/src/explorer/mod.rs:106 |
| ⇥ | `tab` | NextControl | GraphPane | native/crates/app/src/graph/mod.rs:62 |
| ⇧⇥ | `shift-tab` | PreviousControl | GraphPane | native/crates/app/src/graph/mod.rs:63 |
| ↑ | `up` | ListUp | GraphList | native/crates/app/src/graph/mod.rs:64 |
| ↓ | `down` | ListDown | GraphList | native/crates/app/src/graph/mod.rs:65 |
| ↵ | `enter` | ListOpen | GraphList | native/crates/app/src/graph/mod.rs:66 |
| ⇧↵ | `shift-enter` | ListExplore | GraphList | native/crates/app/src/graph/mod.rs:67 |
| → | `right` | ListExplore | GraphList | native/crates/app/src/graph/mod.rs:68 |
| Home | `home` | ListHome | GraphList | native/crates/app/src/graph/mod.rs:69 |
| End | `end` | ListEnd | GraphList | native/crates/app/src/graph/mod.rs:70 |
| PgUp | `pageup` | ListPageUp | GraphList | native/crates/app/src/graph/mod.rs:71 |
| PgDn | `pagedown` | ListPageDown | GraphList | native/crates/app/src/graph/mod.rs:72 |
| ↵ | `enter` | SubmitCreation | CreationDialog | native/crates/app/src/launcher/creation_dialog.rs:30 |
| Esc | `escape` | CancelCreation | CreationDialog | native/crates/app/src/launcher/creation_dialog.rs:30 |
| ← | `left` | GridLeft | LauncherGrid | native/crates/app/src/launcher/mod.rs:160 |
| → | `right` | GridRight | LauncherGrid | native/crates/app/src/launcher/mod.rs:161 |
| ↑ | `up` | GridUp | LauncherGrid | native/crates/app/src/launcher/mod.rs:162 |
| ↓ | `down` | GridDown | LauncherGrid | native/crates/app/src/launcher/mod.rs:163 |
| Home | `home` | GridHome | LauncherGrid | native/crates/app/src/launcher/mod.rs:164 |
| End | `end` | GridEnd | LauncherGrid | native/crates/app/src/launcher/mod.rs:165 |
| ↵ | `enter` | Activate | LauncherButton | native/crates/app/src/launcher/mod.rs:166 |
| Space | `space` | Activate | LauncherButton | native/crates/app/src/launcher/mod.rs:167 |
| ⇥ | `tab` | NextControl | Launcher | native/crates/app/src/launcher/mod.rs:168 |
| ⇧⇥ | `shift-tab` | PreviousControl | Launcher | native/crates/app/src/launcher/mod.rs:169 |
| ← | `left` | CalendarLeft | CalendarGrid | native/crates/app/src/tools/calendar.rs:43 |
| → | `right` | CalendarRight | CalendarGrid | native/crates/app/src/tools/calendar.rs:44 |
| ↑ | `up` | CalendarUp | CalendarGrid | native/crates/app/src/tools/calendar.rs:45 |
| ↓ | `down` | CalendarDown | CalendarGrid | native/crates/app/src/tools/calendar.rs:46 |
| Home | `home` | CalendarHome | CalendarGrid | native/crates/app/src/tools/calendar.rs:47 |
| End | `end` | CalendarEnd | CalendarGrid | native/crates/app/src/tools/calendar.rs:48 |
| PgUp | `pageup` | CalendarPageUp | CalendarGrid | native/crates/app/src/tools/calendar.rs:49 |
| PgDn | `pagedown` | CalendarPageDown | CalendarGrid | native/crates/app/src/tools/calendar.rs:50 |
| ↵ | `enter` | CalendarOpen | CalendarGrid | native/crates/app/src/tools/calendar.rs:51 |
| Space | `space` | CalendarOpen | CalendarGrid | native/crates/app/src/tools/calendar.rs:52 |

### Learn (4)

| Key | gpui keystroke | Action | Context | Where |
|---|---|---|---|---|
| ⌘C | `cmd-c` | CopyExplainerSelection | LearnExplainer | native/crates/app/src/learn/explainer/select.rs:28 |
| ⌘F | `cmd-f` | FindInExplainer | LearnExplainer | native/crates/app/src/learn/explainer/select.rs:28 |
| ⌘C | `cmd-c` | CopyLearnSelection | LearnPane | native/crates/app/src/learn/text_select.rs:51 |
| Esc | `escape` | LeaveLearnBox | LearnPane > NotolibraEditor | native/crates/app/src/learn/text_select.rs:51 |

## 2. Keys handled outside the keymap

| Where | Keys | What they do |
|---|---|---|
| `workspace/mod.rs:437` (`intercept_keystrokes`, before every view) | ⌘[ ⌘] | Back and forward in the active group's history, **only when the active pane is a note or PDF**. This runs before the editor's own ⌘[ ⌘] (Indent less and more), so those two editor bindings are dead in notes. They still work in other `NotolibraEditor`s, such as the chat composer. |
| same | Esc | Cancels a pane drag, or closes Pane settings, before the focused view sees it. |
| same | every key but ⌘Q | Go to the layout editor while Edit layout is open (`workspace/layout_editor.rs`): ⇥ ⇧⇥ move between tiles, ⇧+arrows swap, ⌃+arrows move, ⌥+arrows resize by 32 px, Space or ↵ picks up, ↵ swaps, ⇧↵ adds tabs, ⌘Z ⇧⌘Z, Esc. |
| `terminal/mod.rs:452` (`on_key_down`) | everything not bound above it | Encoded for the shell (xterm, or Kitty protocol when asked). ⌘ keys other than ⌘C ⌘V ⌘K pass to the app. Because bindings run first, the global ⌃1–⌃9 and ⌃⌥E/⌃⌥Q, and the workspace's ⌃⇥ ⌃⇧⇥ F6, never reach the shell. |
| `browser_pane.rs:1722` (`forward_key`) | everything the keymap leaves | Sent to Chromium. ⌘C ⌘X ⌘V ⌘A ⌘Z ⇧⌘Z become the page's edit commands. ⇥ ⇧⇥ are bound in `BrowserPane` so the page gets them before the window's Tab. **No binding was found for back, forward, reload, address bar, find in page or page zoom.** The toolbar's buttons and ⋯ menu are the only way in; this was found by reading the code and not checked in the running app. |
| `browser_pane/annotate.rs:298` | Esc, ↵, ⌘C | Mark area: cancel, Add to chat, Copy. |
| `chat/pane.rs:1251–1272` (capture handlers on the composer) | ↵ send (or choose in an open @/menu), ⇧↵ newline, ⇧⌘↵ (`KeepOpen`, captured) steer the queued message now, ⌥↑ at the start take back the last queued message | Composer. |
| `chat/pane.rs:1514`, `chat/pane/keys.rs:140` | Esc closes the chat drawer or menus; ↑ ↓ ↵ Esc in the traits and permissions menus; typing or ⌘V while the timeline has focus goes to the composer | Chat. |
| `chat/model_picker.rs:491` | ↑ ↓ ↵ Esc | Model dropup. |
| `pdf/sidebar.rs` | list keys | PDF sidebar. |
| `epub/view.rs:249` | → PgDn next page, ← PgUp previous page; Esc closes, in order, the note editor, settings, the pinned bar, the sidebar | EPUB reader. |
| `graph/stage.rs:423` | Esc cancel, 0 fit, + = zoom in, − zoom out, arrows pan 40 px | Vault graph canvas (no modifiers). |
| `feeds/pane.rs:555` | j ↓ next, k ↑ previous, s star, m read/unread, o v open the link, ⇧A mark all read, r refresh | Feeds. Single-letter keys in the style of Google Reader, without modifiers, ignored while typing. |
| `learn/render.rs:515` and views | Esc, ↵, →, Space, letter keys shown in tooltips (H O R T P Q S B D) | Learn sessions, tests and explainers. |
| `library/grid.rs:430`, `library/viewer.rs:447` | the Eagle-style grid and viewer keys from `crates/library` (`grid_key`, `viewer_key`); hold Z to magnify | Library. |
| `drawing/canvas.rs:357` and `drawing/chrome.rs:617` | Tools: V select, H or hold Space hand, D draw, ⇧D highlighter, E eraser, A arrow, L line, T text, N note, R rectangle, O ellipse, G last shape, F frame, K laser, Q tool lock. Edit: ⌘Z ⇧⌘Z ⌘X ⌘C ⌘V, ⌘D duplicate, ⌫, ⌘A, ↵ edit, ⌘G ⇧⌘G group and ungroup, ⇧L lock, ⇧H ⇧V flip, arrows nudge. Arrange: ] ⇧] [ ⇧[, ⌥A ⌥H ⌥D ⌥W ⌥V ⌥S align. View: ⌘+ ⌘−, ⇧1 fit, ⇧2 selection, ⇧0 100%, ⌘' grid. ? or ⌘/ open shortcuts. | Drawing (tldraw's tool letters). |
| `artboard/canvas.rs:219` and `crates/artboard/src/actions.rs:132–210` | the action registry, listed in §3 | Artboard (PureRef's keys). |
| `organize/tasks.rs:1952` | q quick add, ⌘Z ⌃Z undo, ⌃Y redo | Tasks. |
| `organize/pomodoro.rs:594`, `organize/timer.rs:531` | Space start/pause | Pomodoro and timer. |
| `workspace/ribbon/mod.rs:853` | ↑ ↓ ⇥ move, ⌥↑ ⌥↓ reorder, ↵ Space press, ⇧F10 menu, Esc | Ribbon. |
| `block_picker.rs:292`, `tools/open_tabs.rs:449`, `tools/lens.rs:581`, `tools/search.rs:322`, `properties.rs`, `organize/*` dialogs | ↑ ↓ ↵ Space Esc | Pickers and dialogs. |
| `tools/palette.rs` | tapping ⌥ alone toggles the large preview | ⌘K palette. |

## 3. Artboard action registry (`crates/artboard/src/actions.rs`)

PureRef-style keys. One registry drives the keys, menus, the artboard's own command palette and its shortcuts sheet. `Mod` is ⌘ on macOS.

| Action | Keys |
|---|---|
| Undo, Redo | ⌘Z; ⇧⌘Z or ⌘Y |
| Cut, Copy, Duplicate, Select all | ⌘X, ⌘C, ⌘D, ⌘A |
| Delete, Edit note, Clear selection | ⌫ or ⌦, ↵, Esc |
| Group, Ungroup, Lock | ⌘G, ⇧⌘G, ⌥L |
| Bring to front, Send to back | ↑ or ⇧], ↓ or ⇧[ |
| Add note, Draw, Eraser, Finish drawing | N, B, E, Esc |
| Insert images | ⌘I |
| Crop, Finish crop, Reset crop | ⌥⇧⌘C, Esc or ↵, ⇧⌘C |
| Grayscale, Pixelated, Flip H, Flip V, Reset transform | ⌥G, ⌥T, ⌥⇧H, ⌥⇧V, ⌥⇧R |
| Reveal image in Files | ⇧⌘O |
| Arrange optimally, by name, order, time added, randomly; Pack and fit; Stack | ⌘P, ⌥⌘N, ⌥⌘O, ⌥⌘A, ⌥⌘R, ⌥⌘P, ⌥⌘S |
| Push left, right, up, down | ⌘←, ⌘→, ⌘↑, ⌘↓ |
| Row, Column | ⌥⇧⌘↑, ⌥⇧⌘↓ |
| Same height, width, size, scale | ⌥⌘←, ⌥⌘→, ⌥⌘↑, ⌥⌘↓ |
| Focus selection, Fit everything | Space or ⇧2, ⇧1 |
| Next and previous image | →, ← |
| Zoom in, out, 100% | ⌘=, ⌘−, ⌘0 or ⇧0 |
| Slideshow, pause, stop | ⌥S, Space, Esc |
| Grid, Grayscale view | G, ⌥⌘G |
| Command palette, Keyboard shortcuts | ⇧⌘P, ? |
| Keep window on top, Window more or less opaque | ⇧⌘A, ⇧⌘=, ⇧⌘− |
| No key: Unlock all, Same area, Snap to grid, Always snap to items, Copy as PNG, Export as PNG | — |

## 4. Actions with no key

| Surface | Actions without a shortcut |
|---|---|
| Tab menu (`workspace/menus.rs:85`) | Float tab (only ⌃⌘V on the active tab), Minimize tab, Move ▸ Tab left or right, To a new split right or below, To another pane, To workspace ▸; Close other tabs; Close tabs to the right |
| Pane menu (`workspace/menus.rs:116`) | Float pane, Dock, Minimize pane; Swap ▸ Left, Up, Down, Right; Move ▸ Left, Up, Down, Right; Resize ▸ Wider, Narrower, Taller, Shorter; Pane settings… |
| Recently closed ▸ (`workspace/menus.rs:25`) | the list (only ⌥⌘T reopens the last one) |
| Workspace views (`workspace/menus.rs:388–446`) | Files, Search, Bookmarks, Recent files, Outline, Calendar, Recent notes, References, Vault graph; Reset pane arrangement; Open vault; Reveal vault in Finder; New folder at vault root; new-tab target |
| Layout mode | Entering Edit layout (ribbon or menu only) |
| Directional pane commands | Focus left, right, up or down; swap; move; resize. These exist only in menus and in layout mode; F6 and ⇧F6 cycle groups in order. |
| Workspaces | Move tab to workspace N, new, rename and delete workspace (list only) |
| App menus | File → Open Vault…; History → Clear Recent History…, Import from Another Browser… |
| Browser toolbar and ⋯ | Back, Forward, Reload, Zen mode (⌃⌘Z exists), History, Web bookmarks, Downloads, Mark area, address bar |
| Ribbon | Minimized tabs list, Restore all; every applet button |
| Settings | Hotkeys is a hand-written list of 13 shortcuts (`settings_dialog.rs:195`), not read from the keymap |

## 5. Conflicts, duplicates and inconsistencies

Severity: **A** means a shortcut that is announced or expected does nothing, or does something else, where people will press it. **B** means the same key means different things in different panes. **C** means cosmetic or unlikely.

| # | Sev | Keys | Finding | Where |
|---|---|---|---|---|
| 1 | A | ⇧⌘\\ (⌘\|) | Split down is shadowed in Code: `CodeEditor` binds ⌘\| and ⇧⌘\\ to Jump to bracket (VS Code's key), and the deeper context wins. | `workspace/mod.rs:126`, `code/editor.rs:141–142` |
| 2 | A | ⇧⌘K | The Open tabs palette is shadowed in Code by Delete lines (VS Code's key). | `tools/palette.rs:311`, `code/editor.rs:101` |
| 3 | A | ⌘K | The search palette is shadowed in the terminal by Clear (Terminal.app's and Zed's key). The palette's own "invoke again to close" behaviour can't work there. | `tools/palette.rs:310`, `terminal/mod.rs:46` |
| 4 | A | ⌘[ ⌘] | History works only in notes and PDFs (the interceptor). Code uses them for outdent and indent. Browser, EPUB, chat, Learn and tool panes have no keyboard back or forward, although the browser keeps history and every browser uses ⌘[ ⌘]. | `workspace/mod.rs:459` |
| 5 | A | ⌘L, ⌘R, ⌘F, ⌘+ ⌘− ⌘0 in a page | ⌘L is Add to chat everywhere. In a browser tab, ⌘L, Chrome's and Safari's address bar, attaches the page instead. Reload, find in page and page zoom have no keys. | `chat/mod.rs:172` |
| 6 | A | ⌃↑ ⌃↓ | The note editor binds them to Page up and down, but macOS takes them for Mission Control and App Exposé by default, so they rarely arrive. | `editor/view.rs:133–134` |
| 7 | A | ⌘B ⌘I | No Bold or Italic in notes. Obsidian, Logseq and the HIG all define them. The Electron editor had none either. | — |
| 8 | B | ⇧⌘T | Insert template, where every browser, VS Code, Zed and Obsidian reopen a closed tab. Reopen is on ⌥⌘T. This was deliberate (README). | `workspace/launcher_host.rs:44`, `workspace/mod.rs:135` |
| 9 | B | ⌃1–⌃9 | Workspaces, bound globally. macOS's Switch to Desktop N takes them first when enabled. VS Code and Zed use them for tab N. The terminal never gets ⌃1–⌃9. | `workspace/spaces.rs:78–86` |
| 10 | B | ⌃⌥E ⌃⌥Q | Next and previous workspace (Zen browser's keys) collide with Rectangle's recommended preset: ⌃⌥E is First two thirds. | `workspace/spaces.rs:76–77` |
| 11 | B | ⇧⌘[ ⇧⌘] | Previous and next chat inside a chat. Safari, VS Code, kitty, WezTerm and Ghostty use them for previous and next tab. The app has no tab binding on them elsewhere. | `chat/pane/keys.rs:40–43` |
| 12 | B | ⌘N | New note, but New chat inside a chat (as Zed's agent panel does). | `chat/pane/keys.rs:38` |
| 13 | B | ⌘D | Bookmark page in the browser, Select next occurrence in editors, Duplicate in Artboard and Drawing. Each is its domain's convention. | several |
| 14 | B | ⌘E | Copy block embed in notes. The HIG's ⌘E is "Use selection for find", and Obsidian's toggles reading view. | `editor/view.rs:173` |
| 15 | B | ⌘P | Arrange optimally in Artboard. If ⌘P becomes the command palette, Artboard will shadow it. | `artboard/src/actions.rs:167` |
| 16 | B | ⇧⌘P | The Artboard's own in-pane command palette, separate from the app's. | `artboard/src/actions.rs:203` |
| 17 | B | ⇧⌘A | Chat permissions menu, and Keep window on top in Artboard. The HIG's ⇧⌘A is Deselect all. | `chat/pane/keys.rs:46` |
| 18 | B | Space | Means open (Explorer, Launcher, Calendar), keep focus (Outline), page down (PDF), hand tool (Drawing), focus selection or pause (Artboard), start (Pomodoro), reveal (Learn). This matters for a Space leader key. | several |
| 19 | B | Esc | Taken by the workspace interceptor (drag, pane settings) first, then by the editor (simplify selection), code (single cursor), terminal (shell), page (fullscreen video), chat (drawer, menus), PDF (cancel), Artboard (clear selection) and Drawing. Vim mode needs Esc for mode changes. | several |
| 20 | B | ⌥ + letter | Code uses ⌥Z (word wrap), ⌥L (language servers) and ⌥⇧F (format). Artboard uses ⌥L ⌥G ⌥T ⌥S ⌥⇧H ⌥⇧V ⌥⇧R. Drawing uses ⌥A ⌥H ⌥D ⌥W ⌥V ⌥S. AeroSpace's default config takes every ⌥-letter and ⌥⇧-letter for workspaces, so these never arrive for its users. In text they also block typing ⌥-characters (⌥Z is Ω). | several |
| 21 | C | ⌃⌘V | Float tab. The HIG lists ⌃⌘V as Apply formatting. | `workspace/mod.rs:130` |
| 22 | C | ⌘J | Join lines in Code (Sublime). VS Code toggles the panel; the HIG scrolls to the selection. | `code/editor.rs:133` |
| 23 | C | duplicates | ⇧⌘[ and ⌘{ (and the ] pair) are both bound, because macOS reports ⇧[ as {. ⌘S is bound in both `NotebookCell` and `Notebook`. ⌘F, ⌘G and ⇧⌘G are bound in both the editor and its find bar. Delete, ⌫ and ⌘⌫ all trash in Explorer. These are intentional and harmless. | several |
| 24 | C | tooltips | Shortcut text in tooltips and the Settings → Hotkeys list is typed by hand (`chat/pane/keys.rs:30–33`, `settings_dialog.rs:195`, `browser_pane.rs:1130`), so it can drift from the keymap. Hotkeys lists 13 of the 390 bindings. | several |
| 25 | C | ⌘1–⌘9 | Show tab N in the workspace, open result N in the palette, ⌥⌘1–9 jump to chat N. Consistent; noted only because Zed uses ⌘1–9 for pane N and ⌃1–9 for tab N. | `workspace/switching.rs` |
