# Keymaps: the shortcut registry, modes and keymap.json

The native app's keys are data in one registry, `native/crates/app/src/keymap/`. Menus, button tooltips, the Commands palette's key hints and Settings → Hotkeys all read it, so no shortcut text is typed by hand. The design is [research/keymaps.md](research/keymaps.md) (§4 Principles, §5 Draft keymaps, §6 decided November 3, 2026), recorded in [product-design.md](product-design.md) → Keymaps. The bindings as they were before the registry are [research/keymaps-inventory.md](research/keymaps-inventory.md).

## Where it lives, and why there

- `keymap/mod.rs`: the types, installing the keymap, the mode, and the lookups the interface uses.
- `keymap/defaults.rs`: the default keymap, every action with its keys. **This is the file to edit.**
- `keymap/user.rs`: reading `keymap.json`.
- `keymap/keys.rs`: checking key strings and writing them as macOS does (`cmd-shift-k` → `⇧⌘K`).
- `keymap/tests.rs`: the registry's tests.

It is a module of the app crate, not a crate of its own. Its entries name the app's gpui actions, which are declared across the app crate's modules, and installing them needs gpui's `App`, the support folder and the app's menus. The tests check every entry against the actions the app actually registers (`gpui::generate_list_of_all_registered_actions`), which only the app's own test binary can see. A separate crate would hold the same strings without being able to check them.

## An action

Each entry in `defaults::actions()` is built like this:

```rust
a("pane::FocusLeft", "pane_workspace::FocusLeft", "Focus pane left", Panes, WORKSPACE)
    .keys(&["cmd-alt-left"])
    .vim(&["ctrl-h", "ctrl-w h", "space w h"]),
```

- **id** (`pane::FocusLeft`): Zed's `namespace::Name` form. The palette, Hotkeys and `keymap.json` use it, and it stays stable when the code is renamed.
- **action** (`pane_workspace::FocusLeft`): the gpui action it dispatches, as `actions!(namespace, [Name])` registers it. The registry builds it by name, so the action's Rust type can stay private to its module.
- **title** and **group**: what Hotkeys and the palette show. Groups are Hotkeys' sections, in `Group`'s order.
- **context**: the gpui key context it works in (`PaneWorkspace`, `NotolibraEditor`, `BrowserPane` …), or `None` for the whole window.
- **keys**:
  - `.keys(..)` binds in both modes: the ⌘ layer, and regular keys Vim mode keeps. The first key listed is the one tooltips and the palette show.
  - `.also(context, ..)` binds the same action in another context, such as a find bar's field.
  - `.regular(..)` binds in regular mode only, for a key Vim mode gives to something else (Space in Files and the PDF reader, where it is the leader).
  - `.vim(..)` and `.vim_in(context, ..)` are Vim mode's additions, with `space` written for the leader. The app's Vim layer binds them, in normal-mode focus only ([The app's Vim layer](#the-apps-vim-layer)).
- **`.quiet()`** keeps an entry out of the Commands palette: cursor motions, and keys handed to a page or a shell.
- **Display-only entries** (`Layer::Display`, `Action::display_only`, an empty gpui name): keys a view reads itself, listed in Hotkeys, `?` and which-key and never bound. They are generated, not written here: `keymap/display.rs` makes them from the Artboard's action registry and the Drawing's tool letters ([Canvases](#canvases)).

Keys are written as gpui and Zed write them: modifiers `cmd`, `ctrl`, `alt`, `shift` and `fn` joined to a key with `-`, and sequences separated by spaces (`ctrl-w h`, with a one-second pending timeout). A shifted symbol arrives as the symbol itself, so ⇧⌘\ is `cmd-|` and ⇧⌘[ is `cmd-{`. Where the shifted symbol and the shift modifier could both arrive, both spellings are bound (`cmd-shift-[` and `cmd-{`).

### Adding one

1. Declare the gpui action next to its handler, `actions!(my_module, [DoThing])`, and handle it with `.on_action(cx.listener(...))` on the view that owns it.
2. Add an entry to `defaults::actions()` in the group it belongs to, with its id, its gpui name, a title, its context and its keys (and its Vim keys from §5, if there are any).
3. Run `cargo test -p notolibra-native keymap`. The tests fail on a duplicate id, a missing title, a gpui name nothing declares, a key that doesn't parse, two actions on one key in the same context and mode, a Hyper chord (⌃⌥⇧⌘), or a new ⌥+letter key.

Never call `KeyBinding::new` or `cx.bind_keys` elsewhere: `build.rs` stops the build if one appears outside the registry (`design_debt_rules.rs`, "key bindings outside the shortcut registry").

### Keys a view reads itself

Some views read keys in their own handlers rather than through the keymap: the terminal, a page, the canvases, Feeds' single letters, Learn. Bindings run before those handlers, so a workspace binding would take the key first. A `Release` in `defaults::releases()` gives a key back by binding gpui's `NoAction` in the view's context. The canvases' own keys are also listed, never bound, as display-only entries. The Artboard keeps its PureRef keys this way: its own palette (⇧⌘P), Reveal image in Files (⇧⌘O), Same height, width, size and scale (⌥⌘ arrows), and Row and Column (⌥⇧⌘↑↓).

The workspace's keystroke interceptor (`workspace/mod.rs`) still takes ⌘[ ⌘] before the note editor's own indent keys in notes and PDFs, and Escape for drags and pane settings. Its history keys are the registry's `pane::GoBack` and `pane::GoForward`.

## Precedence

This is gpui's precedence, which is also Zed's: the binding in the deeper context wins, and between bindings at the same depth, the one bound later wins. A binding with no context counts as the focused element's own depth. `keymap::plan` binds in this order:

1. the defaults with no context;
2. the rest of the defaults, in the table's order (so a notebook cell's ⌘↵ beats the code editor's, and Learn's Escape beats the note editor's on the same element);
3. the releases;
4. the user's `keymap.json`, section by section.

So a key in the focused view's own context beats a context-less one, and the user's bindings beat the defaults. Code keeps ⌥⌘↑↓ for Add cursor, for example, because `CodeEditor` is deeper than `PaneWorkspace`; from Code, F6 reaches the other panes. Bindings the registry didn't make (gpui-component's own) are kept as they are whenever the keymap is installed again.

## Modes

`keymap::Mode` is `Regular` or `Vim`. It is app-wide, saved as `{ "vimMode": true }` in `keyboard.json` in the support folder, and switched by Settings → Hotkeys → Vim mode or by Toggle Vim mode in the Commands palette. On purpose it has no key, so it can't be hit by accident (§5.1). Switching installs the keymap again, and the menus with it.

- Regular mode binds the `Both` and `Regular` layers.
- Vim mode binds `Both` with gpui, and gives `Vim` to the app's Vim layer ([`VIM_LAYER_BOUND`](../native/crates/app/src/keymap/mod.rs), `true` since stage 3a). It drops the `Regular` keys, so Space is the leader in Files and readers. The switch also turns on Vim editing in every text editor ([Vim mode in editors](#vim-mode-in-editors)).
- **Contexts carry the mode, as in Zed.** The note editor and the Code editor add `vim_mode` (`normal`, `insert`, `visual`, `replace`, `operator`; `read` in Reading view) to their key context. Bindings for one state use `.vim_in("NotolibraEditor && vim_mode == normal", ..)`. `keymap.json` can use the same predicates.
- **Insert mode, fields, the terminal and pages** keep the `Both` layer only: every ⌘ key and Escape work there, and ⌃hjkl, ⌃W and Space stay the text's, the shell's or the page's (§5.8).

## Vim mode in editors

Stage 2, November 3, 2026. With Vim mode on, every text editor runs `editor_core::vim` ([native-editor.md](native-editor.md#vim-engine)): the note editor, so also every note box another view embeds (Learn's answer boxes, Feeds), the chat composer (the Chat applet's and every embedded chat's, the Learn tutor's included, since they are the same `ChatPane`), and the Code editor, so also notebook cells, Learn's code questions and code in chat. With it off nothing runs and every editor behaves as before.

**Where it lives.**
- `native/crates/app/src/vim_mode.rs`: what the editors share. It has the keystroke interceptor, the gpui-key → engine-key mapping (`key_of`), the rules for which keys the engine sees (`engine_sees`, `escape_returns_focus`, `takes_text`), the clipboard seam, the host (`Host`), the prompt and message state (`VimUi`), the status line and badge, and the cursor geometry.
- `editor/view/vim.rs`: the note editor's side. The engine itself lives in `editor/model.rs` (`Model::vim`), because `Model::apply` is the one place every note transaction goes through.
- `code/vim.rs`: the Code editor's side. `CodeEditor::apply_tr` replaced its three direct `state.apply` calls.

**Keys.**
- `vim_mode::init` installs one keystroke interceptor for the app. Interceptors run before gpui matches bindings and before text input, so the engine sees a key before the editor's own bindings (Enter, Backspace, ⌃A, the arrows) can take it.
- The interceptor hands the key to the focused editor that registered itself (`vim_mode::register`, from each editor's constructor). If the engine takes the key, propagation stops. Otherwise the key goes on exactly as without Vim, to the editor's bindings, the app's keymap and then text input.
- In regular mode the interceptor returns at once.
- The engine never sees these keys:
  - ⌘ chords (the ⌘ layer is the same in both modes);
  - keys during an IME composition;
  - keys while one of the editor's popups is open: `[[` and `#` completion, the `/` menu, `@` mentions, math completion, a table cell being edited, an embed being resized, and Code's suggestions;
  - in the chat composer, Enter in normal mode with nothing pending, which sends (§5.6).
- Keys the engine passes on (`PassTo::Editor` or `PassTo::App`) propagate. In normal and visual modes the editors refuse text input (`accepts_text_input` is false, so input methods stay out, and `replace_text_in_range` drops the text), so a key the engine passed to the app, such as Space, `K`, ⌃W or `gt`, reaches the keymap without typing itself.
- **Escape.** In insert or visual mode, and with keys pending, Escape is the engine's. In normal mode with nothing pending, the engine passes it on. Bindings deeper than the editor take it first (Learn's Leave the answer box). Otherwise the editor's own Escape (`SimplifySelection`) runs. If that has nothing to do (one empty selection, no find bar, no popup), it focuses the editor's pane (`set_vim_escape_focus`): the note pane, or the chat (Zed's pattern, §4.3). Code passes it up as before, which is a notebook's or Learn's Escape.

**Transactions.** Every transaction goes through `Vim::apply`: the engine's (applied in order) and the editor's own (typing, IME, paste, mouse selections, undo, an external or a collaborator's edit, another Code pane's patches). For notes that happens in `Model::apply`, after the bullet-focus filter; the text CRDT's exact edits and the view's incremental layout follow from it unchanged. So a mouse selection enters visual mode, marks follow edits, and an insert session, IME included, is one undo step. Replacing a note's text (`set_text`) keeps the engine and its mode. It also marks the pending CRDT edits lost (`Model::replacing`), so the note pane diffs its next push: starting from no edits sent the next key's edit to the shared text's old, shorter text, past its end, and `text_crdt` panicked (fixed November 3, 2026; `NOTOLIBRA_CHAT_TEST=vim` step "replaced text" crashes without it).

**Modes and focus.**
- New editors start in normal mode. The chat composer starts in insert (`set_vim_starts_insert`), so typing a message just works.
- Focusing an editor with the mouse keeps its mode.
- The engine is made the first time the editor renders or gets a key in Vim mode, and dropped when Vim mode goes off.
- The note editor's key context carries `vim_mode` (`normal`, `insert`, `visual`, `replace`, `operator`), for `.vim_in(..)` predicates.
- Reading view has no engine.

**Drawing.**
- The cursor follows the outcome's shape: a block over the grapheme (the caret colour at 45%, so the letter shows through) in normal and visual modes, the usual bar in insert, and an underline in replace and operator-pending.
- Visual selections are the editor's own selection, in its selection colours.
- `/` matches use the find bar's match look until `:noh`.
- The mode badge (`ui::Badge`: neutral in normal, accent in insert, warning in visual, danger in replace) and the pending keys (`d2`, `recording @q`) show in one of three places:
  - the Code pane's status bar;
  - the chat composer's footer;
  - a status line at the note editor's foot, solid in-pane chrome like the find bar, below it, with the text's scroll room growing to match.
- Compact note boxes other than the composer show the line only for a prompt or a message.
- There are no glows. Nothing new redraws on hover.

**Prompts and requests.**
- `/`, `?` and `:` open a one-line prompt in that status line: a `ui::TextInput`, focused, with the mode unchanged. Enter answers with `submit_search` or `submit_command_line`, and Escape with `cancel_prompt`; either one returns focus to the editor. Errors (`E486: Pattern not found`) stay on the line until the next key.
- `SetClipboard` and puts use the system pasteboard through `app_clipboard`, which hidden checks replace with an in-process clipboard.
- `Save` dispatches the pane's ⌘S action (`notes::Save`; Code's own save). A composer says `E32` instead.
- `Close` dispatches `pane::CloseTab`.
- `Scroll` scrolls the editor.
- `Format` is ignored (Code formats whole files only, ⌥⇧F).
- `SetOption`: Code honours `wrap` and `number` per editor; everything else (all three in notes, `relativenumber` in Code) gets an `E518` message saying what works. The engine's own options (`:set tw=72`, `ic`, `scs`, `js`) are the app's: set in one editor, they apply in every editor and are saved in `vim.json` in the support folder (`crate::vim_app`), so `gq` wraps at the `textwidth` chosen anywhere (80 until changed).
- **The third pass** answers the rest, in one place for every editor (`vim_mode::handle_request`, with `crate::vim_app`):
  - `ConfirmPrompt` (`:s///c`): the question in the status line and the match drawn as the current find match; every key goes to the engine (`answer_confirm`) until it is answered, Enter included in the composer.
  - `Edit` (`:e file`): the file, relative to the editor's file's folder (else the vault), `~/` or absolute, opens in the focused pane's group; `:e` alone says the note is up to date (notes follow their file and save as you type), and in Code reads the file again, `:e!` dropping unsaved changes (Don't Save) and `:e` with changes saying `E37`.
  - `ReadFile` (`:r file`, `:r` the current file), `ReadCommand` (`:r !cmd`), `Filter` (`!{motion}cmd`, `:{range}!cmd`) and `Shell` (`:!cmd`): commands run with the user's shell (`$SHELL -c`, never interactive: standard input is the filtered lines or nothing, `TERM=dumb`) in the vault folder, off the UI thread, stopped after 10 s with a message saying why; output over 1 MB is cut. `:r` and filters answer with `read_text` and `filter_text`; `:!` shows one line in the status line and more in a list over the window's foot (the Vim layer's, modal, on the floating material: `j` `k` scroll, ↵ or Esc closes). A failure shows the shell's status and standard error.
  - `HistoryWindow` (`q:`, `q/`, `q?`): the same list as a picker of the history, the newest lit; `j` `k` (↓ ↑, ⌃N ⌃P), `gg`… `G`, ↵ runs the line as the prompt would, Esc closes.
  - `SetGlobalMark` and `JumpToGlobalMark` (`mA`, `'A`, `` `A ``): marks `A`–`Z` for the whole app, saved in `vim.json` in the support folder as a file and a line and column in it (a note's line counts its frontmatter, which its editor doesn't hold). A mark in the editor's own file is a jump (`jump_to`); in another file it opens the file in the focused pane's group at the mark (a code file through `reveal_code`). `'0`–`'9` and unset marks say `E20`; a composer has no file to mark.
  - The `/` `?` `:` prompts recall their history: Up and Down the entries that start with what was typed, ⌃P and ⌃N every entry (the engine's `recall`; `vim_mode::VimUi::set_recall`, through the interceptor, which sees the field's keys first).
  - The insert-mode completion menu (⌃X⌃L, ⌃X⌃N, ⌃X⌃P): the engine's candidates (`completion_menu()`) below the cursor's line, or above it without room (`editor::popup_place`), on the floating material with `ui::MenuRow`s, the inserted one lit and `2 of 5 · ⌃N ⌃P · ⌃Y accepts · ⌃E undoes` under them. It takes no keys of its own; the engine's ⌃N ⌃P ⌃Y ⌃E work it.
  - `Format` (`=`): in Code, the lines indented by the language's brackets (`code_model::indent::reindent_rows`: a line in an open bracket one unit in from its opener's line, a closer at its opener's; Python goes in after a `:` and keeps a dedent; Markdown, HTML, shell and plain text keep their indentation, blank lines lose their spaces); in a note, list items re-indented to their parent's text column, CommonMark's rule and where the editor puts a new child (`editor::line_ops::reindent_lists`), continuation lines moving with their item, top-level items to the list's first indent, code fences left alone.
- **Registers are the app's**: every engine shares one `editor_core::vim::RegisterStore` (`Vim::share_registers`), so `"ayy` in a note puts with `"ap` in Code, the composer or a canvas's text; the numbered ring and `"-` are shared too, as in one Vim with several buffers. `".`, `":` and `"/` stay each editor's.
- **The host's view side** (`Model::vim_run_in`): the note editor gives the engine its key commands with its collapsed folds, bullet focus and wrapped rows (and its math keys), so a macro's replayed Enter, Tab or Backspace continues a list or skips a fold as typing does; and `display_line_move` for `gj` `gk`, the wrapped row below or above at the same x (`Hooks::vertical_target`), on the laid-out text only.

**Keys the engine passes to the app** (Space and `\` with any count, ⌃W, ⌃O and ⌃I, `gt` and `gT`, the unbound `g`, `z`, `[` and `]` keys, `mA`–`mZ`, F keys and unbound letters) come back from `vim_keystroke` as `EditorKey::App(keys)` and go to the app's Vim layer ([The app's Vim layer](#the-apps-vim-layer)); what it doesn't bind propagates as before. A second Escape focuses the note pane, the chat or (since stage 3a) the Code pane. Registers are the app's and marks `A`–`Z` are global (the third pass); marks `a`–`z` are per editor, as in Vim.

**Single-line fields stay insert-only, by design**, as in Zed (its `Picker > Editor` and single-line editors have no Vim mode) and VSCodeVim (Vim mode only in text editors): `ui::TextInput` fields (the palette, dialogs, Settings, the address bar, filters, rename fields), a Drawing frame's one-line name, and the `/` `?` `:` prompts themselves. They take a line of text that ↵ submits, so a normal mode would only make each one a key slower; Escape still leaves them, and the prompts have Vim's Up and Down history (below). `text_files.rs` and `capture.rs` have no editor of their own: notes and the editor checks use the note editor.

**Built November 3, 2026 (the third pass, [The third pass](#the-third-pass)):** the multi-line text fields of the Artboard and the Drawing (`drawing/field.rs`), Reading view's keys, `gj`/`gk` over wrapped note lines, the note editor's view hooks in macro replays, `=`, and every host request the engine makes.

**Verification.**
- `cargo test -p notolibra-native --bin notolibra-native vim` runs 12 tests:
  - `vim_mode::tests`: the key mapping, which keys the engine sees, the Escape rule, text only in insert, and graphemes;
  - `editor::model::vim_tests`: typing, paste and an external edit going through the engine (marks follow, an insert is one undo step), a mouse selection being visual, the composer starting in insert, a replaced text keeping the mode, and off being untouched.
- `NOTOLIBRA_CHAT_TEST=vim` (`chat/check_vim.rs`) drives real key events in the hidden window, with the chat check's scratch vault, fake providers and in-process clipboard. It checks:
  - regular mode first;
  - the composer in insert, `hello world<Esc>0dw`, `d2` pending in the footer, Escape twice returning focus to the chat, and `x` in normal mode;
  - a note in normal mode: `ihello <Esc>0dw`, `wve` (visual) then `d` and `u`, `/gam<CR>` through the prompt, `:s/alpha/omega/`, `:w` saving, and Escape focusing the note pane;
  - a code file: `ihello <Esc>0dw`, `jdd`, `u`, `yyp`, the status bar's badge, `/return<CR>`, and `:set relativenumber`;
  - Vim mode off again.

  November 3, 2026: 24 pass. Pictures: `native-chat-window-vim-<composer-pending|note-visual|note-prompt|code>.png`.

  ```sh
  cargo build -p notolibra-native && cargo build -p chat_runtime --bins
  NOTOLIBRA_BACKGROUND=1 NOTOLIBRA_URL=about:blank NOTOLIBRA_CAPTURE=/tmp/vim-shots/native.png NOTOLIBRA_CHAT_TEST=vim \
    NOTOLIBRA_SUPPORT_DIR=/tmp/notolibra-vim-support target/debug/notolibra-native
  ```

## The app's Vim layer

Stage 3a, November 3, 2026. With Vim mode on, Vim's keys work across the whole app, not only in text: the leader and which-key, ⌃W and ⌃hjkl between panes, `gt` and `[b` `]b` for tabs, `:` and `?` in panes. Regular mode is unchanged: the layer returns at once there.

**Where it lives.**
- `native/crates/app/src/vim_layer/`: `table.rs` (the Vim keys as tokens, `classify`, `Table::lookup`; pure, no window), `view.rs` (the per-window state and what it draws: which-key, resize mode, the `:` prompt, messages; a `Root` plugin), `command.rs` (`:` commands), `mod.rs` (the entry points `vim_mode`'s interceptor calls), `tests.rs`.
- `workspace/vim_host.rs`: the actions it adds to the workspace (⌃W x, opening applets from the leader) and the panes' mode badge.

**How keys reach it.** gpui binds none of the Vim keys. `keymap::plan` marks them `Planned::vim_layer` (the defaults' `.vim(..)` and `.vim_in(..)`, and a `"mode": "vim"` section's keys without ⌘), `keymap::install` builds a `vim_layer::Table` from them, and `vim_mode`'s one keystroke interceptor feeds it, before gpui's bindings:
1. Edit layout open (`LayoutEditing`): nothing; layout mode takes every key in the workspace's own interceptor. In Vim mode it also takes h j k l as arrows.
2. A sequence pending, which-key or resize mode open: every key is the layer's (`modal_key`), so the `l` of ⌃W l never reaches an editor. A ⌘ chord ends the sequence and runs as usual.
3. A focused text editor: its engine first. What the engine passes to the app (`EditorKey::App`) goes to the layer (`passed`), judged as normal mode whatever the last frame's `vim_mode` says.
4. Any other focus: the key itself (`key`), if `classify` says the focus is normal.

**Scoping.** `table::classify(contexts)` reads the focused element's context stack from the deepest context out:
- **Text**: `Input` (every `ui::TextInput` and gpui-component field: palette, Settings, dialogs, rename fields), `TerminalPane` (terminal-normal hands its keys to the layer itself, [The terminal](#the-terminal)), an editor whose `vim_mode` is `insert` or `replace` or that has no `vim_mode`, and any view that adds `VimText` to its context while it takes text: a page whose field has focus or that is in passthrough ([Web pages](#web-pages)), the Drawing and the Artboard while a shape's or note's text is edited. Nothing of the layer fires: only ⌘ keys and Escape reach the app, and Space types a space.
- **Normal wherever embedded** (`NORMAL_VIEWS`): `ChatPane`, so the Learn tutor's timeline has the Chat applet's keys although Learn reads its own letters (stage 3b).
- **Own keys**: `Artboard`, `DrawingCanvas`, `Library`, `LibraryViewer`, `FeedsPane`, `LearnPane`, `Lightbox` read single letters themselves (§5.10, §5.11). The layer adds `VimOwnKeys` to the stack, so only the leader, `\`, ⌃W, ⌃hjkl and `:` (and keys bound in their own context) reach them. Since November 3, 2026 Space is the leader there too ([One leader everywhere](#one-leader-everywhere)); on the canvases (`table::TAP_LEADER_VIEWS`) it reaches the layer only as a tap.
- **Normal**: everything else, and editors in normal, visual, operator-pending or Reading view.
- Outside the pane workspace (no `PaneWorkspace` in the stack: dialogs, the palette, which-key itself) nothing fires.

In the registry, plain keys of navigation normal use `VIM_NAV` (`PaneWorkspace && !VimOwnKeys`: `x`, `X`, `gt`, `[b`, `H`, `L`, ⌃O, `?`); keys for every pane use `VIM_PANES` (`PaneWorkspace`: ⌃W, ⌃hjkl, `:`); a view's own keys use its context (`Explorer`'s `j`). Among bindings of one sequence the deeper context wins, then the later one, as in gpui; a `null` from `keymap.json` unbinds.

**The leader and which-key.**
- Space is the leader in normal mode everywhere, own-keys views included (on the canvases as a tap, [One leader everywhere](#one-leader-everywhere)); `\` is a second leader everywhere. The registry writes both as `space`.
- **⌃Space** opens the leader from any focus, text included: the terminal's shell, a field, a note's or the chat composer's insert mode, where Space types a space (November 4, 2026; Macklin: an opened terminal was "a dead end"). The Code editor keeps ⌃Space for its suggestions. It is handled before the focused view's own key handler (`vim_mode::is_leader_chord`, `vim_layer::leader_from_anywhere`). macOS's own ⌃Space shortcut (Select the previous input source) takes it first if it's turned on.
- which-key opens at once after the leader (Helix) and 200 ms after any other prefix (`g`, `[`, `]`, `z`, ⌃W, a count). It lists the next keys from `Table::lookup`, each with its action's registry title, or `+` and its group's name from `keymap::defaults::vim_groups` (placed by reach since November 3 ([Leader by reach](#leader-by-reach)): `a` AI and chat, `d` tabs, `e` this pane, `f` find, `g` go to an applet, `n` notes, `q` quit, `r` code, `s` search, `t` workspaces, `u` toggles, `w` panes, and ⌃W, `g`, `[`, `]`, `z`). The leader's own keys include `e` Files, `Space` Quick open, `,` open tabs, `/` search, `:` Commands, `?` keys here, `|` and `-` splits.
- It is modal: every key is its own, a press outside cancels it, Escape cancels, ⌫ goes back a key, and a key nothing binds cancels it with a message (`Space z isn’t bound here`). A command that can't run on the focus says so (`Format document doesn’t work here`).
- Keys that complete a command and also begin a longer one run it after 1 s (Vim's `timeoutlen`); the registry has none (a test checks).
- It draws on `ui::Panel` (the floating material) at the window's foot, with no glow.

**Panes and tabs.** ⌃W h j k l, ⌃h ⌃j ⌃k ⌃l (all five distributions), ⌃W s v (split), q c (close the tab), o z _ (maximize), w W p (next, previous), x (swap with the next pane, `pane::SwapNext`), ⇧H ⇧J ⇧K ⇧L (move), ⇧arrows (swap), `<` `>` `+` `-` (resize), and the same letters after `Space w`. `Space w r` is a sticky resize mode (i3's and Zellij's): h j k l, the arrows and `< > + -` resize until Escape, ↵ or `q`. `Space v` is a sticky media mode in the same way ([audio.md → Keys](audio.md#keys)). Tabs: `gt` `gT`, `]b` `[b`, `Space j` `Space k`, `Space l` the tab viewed before (Vim's alternate buffer), `{N}gt`, `g$`, `x` close and `X` reopen in normal panes. Workspaces: `Space t 1`–`9`, `]` `[`, `m N`. Equalize: ⌃W =, `Space w =` (stage 3b).

**Mode display.**
- The editors' badges (stage 2) stay. Every other pane shows `NORMAL` (neutral) in its header's free room in Vim mode. A page shows its own mode (`NORMAL`, `INSERT`, `PASSTHROUGH`, `HINTS`) and a terminal its own (`INSERT`, `NORMAL`, `VISUAL`), read when the header draws; their `VimMode` events redraw it when the mode changes, never on hover. It hides when the header has no room beside the tabs.
- The Commands palette shows a command's ⌘ key and, in Vim mode, its first Vim key beside it (`⌘\  ⌃W v`). Hotkeys writes Vim keys Vim's way (`⌃W h`, `g T`, `Space w v`; `keymap::label_of`).
- `?` in a normal pane, `Space ?`, `Space s k` and ⌘? (`app::KeysHere`) open Settings → Hotkeys listing only the actions with a key that works where focus was (`keymap::works_in` against the focus's context stack), with a Show all button.

**Escape.** A second Escape in normal mode focuses the pane: the note pane, the chat and, since 3a, the Code pane (`CodePane` tracks its own focus handle and takes the editor's propagated `SingleCursor` in Vim mode only). `i` or `a` from those panes (`vim::EnterText`) go back to the text.

**Command line.** `:` in a normal pane (`vim::CommandLine`; canvases too) opens stage 2's one-line prompt (`vim_mode::VimUi::open_prompt`) on the floating material. Enter returns focus where it was and runs, the first that can run of:
- Vim's names (`vim_layer::command::VIM_NAMES`): `:sp`/`:split` and `:new` Split down, `:vs`/`:vsplit` Split right, `:q`/`:close`/`:tabc`/`:bd` Close tab, `:qa` Quit, `:only` Maximize, `:tabnew`/`:enew` New tab, `:tabn`/`:bn` and `:tabp`/`:bp` next and previous tab, `:tabfirst`, `:tablast`, `:w` save (note, file or notebook), `:e` Quick open, `:help` keys here, `:Explore` Files, `:terminal`, `:tabmove`;
- a registry id (`:pane::SplitRight`) or title (`:split right`).

Anything else is `E492: Not a command: …` naming what is supported. An editor's own `:` runs these too when its engine doesn't own the name (`:split` from a note; `:w`, `:q`, `:s///`, ranges and `:set` stay the engine's).

**For stage 3b: an applet's keys.** An applet declares its normal-mode keys and its `Space e` menu in the registry, nothing else:
1. Declare the gpui actions and handle them on the view, as for any key ([Adding one](#adding-one)).
2. Put `.vim(..)` keys on the entries in the view's own context (`a("feeds::NextItem", …, Some("FeedsPane")).vim(&["j"])`), or `.vim_in(predicate, ..)` for a state (`"BrowserPane && vim_page == normal"`). Keys under `space e …` in that context make the applet's `Space e` menu; which-key shows them as "this pane".
3. If the view takes typed text at times, add `VimText` to its key context then; if it reads its own letters, add its context to `vim_layer::table::OWN_KEY_VIEWS` (and take it out once its keys are in the registry). A page that knows when a field has focus can leave `TEXT_VIEWS` and set `VimText` itself, which is how browser passthrough fits.
4. Run `cargo test -p notolibra-native --bin notolibra-native vim_layer keymap`: it fails on a ⌘ key in the Vim layer, a Vim key reachable from an insert context, a key that is both a command and a prefix in one context, or a named group with no members.

Stage 3b used exactly this: [Applets in Vim mode](#applets-in-vim-mode).

**Verification.**
- `cargo test -p notolibra-native --bin notolibra-native vim_layer` (10 tests): no Vim key fires in any insert or text context (every prefix of every key, against 12 stacks), no ⌘ key in the layer, focus classification, panes and tabs from Files, a note's and Code's normal mode, canvases' own letters, which-key groups generated, named and non-empty, no command that is also a prefix in one context, `keymap.json` Vim sections joining the layer, tokens and labels, and `:` commands. The keymap tests still check that no key means two things in one context and mode.
- `NOTOLIBRA_CHAT_TEST=vim` (the command under [Vim mode in editors](#vim-mode-in-editors)) adds the layer's steps after stage 2's: Space opens which-key at once and `z` cancels it with a message, Escape closes it, `Space w v` splits, ⌃W h and ⌃W l move focus, ⌃L from a note's normal mode moves focus without touching the text, `gt` from a note shows the next tab, a second Escape in Code focuses the Code pane and `i` goes back, `:split` from the pane splits and `:frobnicate` says what is supported, `?` lists the pane's keys, and Space in insert mode types a space. After Vim mode goes off, Space, ⌃W v and `x` on a pane do nothing new. November 3, 2026: 36 pass. Pictures: `native-chat-window-vim-<which-key|code-pane|command-line|keys-here>.png`.

## Smooth scrolling

November 4, 2026 (Macklin: holding `j` or `k` in Learn "is very obvious how the movement is not smooth"; make it nicer without making it unresponsive, the same on every surface). Every scroll key moves through one motion, `app_core::key_scroll`: Learn's page and map, the Chat timeline, a note's Reading view and its ⌃E ⌃Y ⌃D ⌃U ⌃F ⌃B `zt` `zz` `zb`, the same in Code, the PDF reader's arrows and `j` `k` ⌃D, the Vault graph's pans, and web pages (the same motion run in the page, `key_scroll::web_script`).

- Each press adds its distance to a target, and the view follows on a critically damped spring (`OMEGA` 25 rad/s, no overshoot). A press from rest moves on the very next frame, as an ease-out that lands in about 200 ms; a held key's repeats (less than 150 ms apart) keep the spring's speed, so it glides at a steady speed rather than stepping per repeat (`cargo test -p app_core key_scroll`: under 10% variation at macOS's fast repeat).
- The other direction turns at once; an edge stops the motion, so nothing piles up past the end.
- `gg` `G`, page jumps, links, search and zoom jump, and stop a motion in flight. A caret reveal measures from where the motion lands, so it doesn't fight it.
- With Reduce motion on, every press jumps its whole distance.

A new surface implements `key_scroll::KeyScrolled` (where its `KeyScroll` lives and how its view moves, returning how far it moved) and calls `key_scroll::scroll` from its keys. Moving the cursor (`j` `k` in an editor's normal mode, list selection) is not scrolling and stays instant.

## Applets in Vim mode

Stage 3b, November 3, 2026: navigation normal in every applet, per [research/keymaps.md](research/keymaps.md) §5 with §4.2, §4.3 and §6's decisions. Every key below is a registry entry (`keymap/defaults.rs`), so which-key, `?`, the palette's hints and Hotkeys show it, and `keymap.json` can change it. None fires in insert mode, a field, a focused page field, passthrough, the terminal's insert mode or a canvas's text edit (`vim_layer::tests`). Regular mode gains only the keys §5 gives it: Equalize's ⌃⌘=, and with the second pass ⇧⌘R and ⌘. on a page and ⌘← ⌘→ while no page field has focus, ⌥⌘G in the readers, ⌘F ⌘G ⇧⌘G and ⌘+ ⌘− ⌘0 in a book, ⌘. in a chat, and Files' Open to the right and Open below in the context menu; the page's, the readers' and the terminal's Vim handlers never run.

### Web pages

`browser_pane/vim.rs`. The page registers its focus with `vim_mode`'s interceptor (`vim_mode::register`), so its keys come to the pane before gpui's bindings and the page:
- **Normal** (nothing in the page takes text): the key goes to the Vim layer as a passed key (`EditorKey::App`); what the layer doesn't bind goes on to the page, as in Vimium.
- **Insert** is decided by focus, as in qutebrowser: a text field, a password field or editable content has focus. The engine reports it with Chromium's text input state (`PageState::editable`, set in `engine_notolibra::on_text_input_state`), so no page script is needed. Every key is the page's; Esc blurs the field in every frame (`BLUR_SCRIPT`) and is normal at once, before the engine reports the blur. A press on the page, `gi` and a followed hint decide again.
- **Passthrough**: `i` gives every key to the page until Esc (Vimium's `i`, qutebrowser's ⌃V). Settings → Web pages → **Pages that keep their keys** lists sites that start in passthrough (Vimium's excluded URLs): hosts, with their subdomains, or address prefixes without the scheme (`docs.google.com figma.com mail.google.com/mail`), separated by spaces, commas or lines. It is saved in the browser store's settings (`vim-passthrough`) and kept in memory, so a key never waits on the store. An Esc there holds until the address leaves the site.
- **Escape** is the app's only when it has something pending: hints, a sequence (the layer's), the find bar, insert or passthrough. Otherwise the page gets it, so a fullscreen video still leaves with Esc (§6 Q11). ⇧Esc always sends Esc to the page.
- While a field has focus or passthrough is on, the pane's key context is `BrowserPane VimText`, so `?` and the scoping tests see it as text.

| Keys | Action | Precedent |
|---|---|---|
| `j` `k` `h` `l` | Scroll (60 px, Vimium's step) | Vimium |
| `d` `u`, ⌃D ⌃U | Half a page down, up | Vim, Vimium |
| `gg` `G` | Top, bottom | Vim, Vimium |
| `f`, `F` | Link hints: follow (a real click; the page's pointer then goes back to the real one, or leaves the page, so no hover is left on what was clicked), or open the link in a new tab | Vimium, Tridactyl, qutebrowser |
| `H` `L`, ⌃O ⌃I | Back, forward | the three extensions |
| `yy`, `p` | Copy the page's address; open the copied address (or search for it) | Vimium |
| `gi` | Focus the first text field (insert) | Vimium |
| `i` | Passthrough until Esc | Vimium |
| `/` `n` `N` | Find in page (stage 1's find bar) | Vimium |
| `o`, `ge` | The address bar | Vimium |
| `t` | New tab | Vimium |
| `x` `X` | Close the tab, reopen it | Vimium (§4.2) |
| `r` | Reload | Vimium |
| `zi` `zo` `z0` | Zoom | Vimium |
| `Space e d`, `Space e s` | Bookmark, save the page as a note | §5.5 |
| `R`, ⌃C | Hard reload (⇧⌘R), stop loading (⌘.) | Vimium, Vim |
| `O` | The address bar, for a new tab (Open a web page) | Vimium |
| `yf` | Copy a link by its hint | Vimium |
| `ym` | Copy the page as a Markdown link, `[title](url)` | Tridactyl |
| `P` | Open the copied address in a new tab | Vimium |
| `]]` `[[` | Next and previous page: a `rel=next`/`prev` link, else the last link or button reading one of Vimium's `nextPatterns` (`next`, `more`, `newer`, `>`, `›`, `→`, `»` …) or `previousPatterns` (`prev`, `previous`, `back`, `older`, `<`, `‹` …) | Vimium |
| `gu` | Up one level of the address (the query and fragment first) | Vimium |
| `Space e m` | Mark an area (the toolbar's Mark button) | §5.5 |

The scroll keys move the scroller Vimium would: the focused element's nearest scrolling ancestor, else the page, else what is under the middle of the view (`scroll_script`). Hints come from one script (`HINTS_SCRIPT`) run in every frame, cross-origin ones too, each in its own isolated world (`evaluate_in_frame`): links and controls in view that nothing covers, and the frames in it with their content boxes. `place_hints` finds each frame's place from the frame holding it (matched by address, `about:srcdoc` for `srcdoc`), so nested frames work, keeps only hints where their frame shows, and takes the 300 nearest the top. They are labelled with equal-length labels from Vimium's `sadfjklewcmpgh` so none begins another. A click goes to the page's coordinates, which Chromium routes into the frame. The app draws them over the page on the floating material (`ui::floating_surface`, no glow); typing narrows them, the last letter follows, ⌫ takes a letter back, and any other key or Esc cancels. The pane header's badge says `NORMAL`, `INSERT`, `PASSTHROUGH` or `HINTS`.

Hard reload and Stop are the engine's `ne_tab_reload(tab, true)` and `ne_tab_stop` (`Page::hard_reload`, `Page::stop`). In both modes the pane's key context has `PageField` while a field in the page has focus (Chromium's text input state, as for insert mode), so ⌘← ⌘→ are Back and Forward on the page (`BrowserPane && !PageField`) and the field's own in a field.

**Space on pages** (November 3, 2026). Space is the leader on every page, and neither its press nor its release reaches the page: a release goes to the page only after its press did (`pressed_keys` in `browser_pane.rs`), since YouTube paused on Space's release. For a while a page with a player kept Space; Macklin then chose one leader everywhere ("inconsistency in the leader key depending on what tab you are in is a bad experience"), so media have keys of their own in normal mode: `m` play and pause, `M` mute, `<` `>` seek 10 s. Play, pause and mute go through the Audio panel's controls, so the panel shows the page muted or paused and can undo it from anywhere. A player (for the panel's list) is a media element still on the page that has played once, a video at least 200×120, or one shown with its own controls (`AUDIO_SCRIPT`'s fourth count).

**Volume** (November 3, 2026; [audio.md → Keys](audio.md#keys)). On a page in normal mode, `(` `)` step the pane's volume by 10% (mpv's `9` `0` shifted, since digits are counts; `-` `=` `+` stay zoom's), and `M` is the pane's mute (⌃M, Firefox's Mute Tab, in both modes). Everywhere, `Space v` opens media mode (November 4, 2026): `j` `k` step the pane's volume, `h` `l` its playback speed and `=` sets normal speed, all repeatable until Escape, ↵ or `q`; `m` mutes and leaves. ⌃. ⌃, ⌃/ step and reset the speed on pages and in the Library viewer, in both modes. `Space u k` `Space u j` `Space u m` are the master's (`j` `k` on the home row, Vim's down and up). Regular mode has no other volume chords: the free ⌘ chords clash with text navigation, pane keys, macOS Zoom or window managers. The master is left to the palette and the Audio panel, a pane's volume to ⋯ → Volume and the panel. The actions are in Hotkeys' Audio group.

**Pane keys from every mode** (November 3, 2026; Macklin: "swapping to a chat tab, my shortcuts for navigating panes stops working"). ⌃H ⌃J ⌃K ⌃L move between panes from every view and mode, insert included (`vim_mode::pane_key`, before the focused editor sees the key): a chat tab opens in its composer's insert mode, where they had been Vim's ⌃H and ⌃J and Cocoa's ⌃K. Insert gives those up (Backspace and Return do the same). The terminal (a full-screen program keeps them) and a page in passthrough decide for themselves (`register_own_pane_keys`); a page field is like insert. Pane commands move from the group keyboard focus is in, which each group names in its key context (`PaneGroup group=<id>`, `PaneWorkspace::keyboard_group`), not from the active group, which can differ.

**Focus that keys depend on.** Focusing a browser pane by keyboard or pointer focuses its page, as a click does (`focus_pane`). If Chromium's view makes itself the window's first responder, the pane's poll gives it back to gpui's view (`reclaim_key_view`), since keys must pass through the app. A key in Vim mode with nothing focused, or with a focus that's no longer drawn (Settings closing left its search field's handle alive), focuses the active pane first (`vim_mode::init`). None of this acts while a dialog or Settings is open (`vim_mode::modal_open`): overlays take all input, and a page's pointer hook sees moves under a dialog. The launcher and the address bar open at most once: opening one that is already open focuses it again (Macklin found two launchers stacked; the hidden check `the launcher keeps focus … and never stacks` passes with or without the guards, so the trigger he hit is not yet reproduced).

### Readers

| Keys | PDF (`pdf_pane`) | EPUB (`epub_pane`) |
|---|---|---|
| `j` `k` | Scroll | Next, previous page (the book is paginated) |
| `h` `l` | Scroll sideways | — |
| `J` `K` | Next, previous page (zathura) | Next, previous page |
| ⌃D ⌃U ⌃F ⌃B | Screen down, up | — |
| `gg` `G` | Start, end | Start, end |
| *N*`G`, *N*`gg`; ⌥⌘G | Page N; Go to page (the page balloon's field) | Page N of the chapter, as the footer counts (a fixed-layout book's page N); Go to page (a one-line prompt) |
| `]]` `[[` | — | Next, previous chapter |
| `/` `n` `N`, ⌘F ⌘G ⇧⌘G | Find | Find in the book |
| `+` `-` `=`, `zi` `zo` `z0` | Zoom in, out (10%), actual size (100%, zathura's `=`; ⌘0 fits the width) | `zi` `zo` `z0`, ⌘+ ⌘− ⌘0: text size larger, smaller, the default |
| `s`, `a` | Fit width, fit page (zathura) | — |
| `H` `L`, ⌃O ⌃I, ⌘[ ⌘] | Back, forward (the pane's history) | Back, forward: every jump that isn't a page turn |
| ⇥ | The outline (the sidebar on its Outline tab), and back | The contents |
| `f` | Link hints over the links in view | — |
| `v`, then `y` | Visual mode over the text layer, `y` copies | — |
| `Space e` | `h` highlight the selection, `c` dark pages, `d` two pages, `t` sidebar, `r` rotate | `b` bookmark, `t` contents, `n` notes, `,` settings, `r` read aloud or stop, `h` the highlights note |
| `f` | (above) | Hints over every control in the reader and the links and highlights on the page |
| Home End, ⌘D, ⇥ (regular mode) | — | Start, end of the book; bookmark the page; the contents |

**Counts.** The Vim layer keeps a count typed before a command in a normal view (`12G`), even where no key begins with its digits, and hands it to the command's handler (`vim_layer::take_count`, a global set just before the action is dispatched and cleared just after it runs). `{N}gt` still works: a count followed by keys that are bound with their digits (`1 g t`) runs those.

**PDF** (`pdf/vim.rs`). `f` labels the link annotations on the pages in view (the page's own link rectangles, `area_rect`), with the browser's hint labels and look, and typing one follows it as a click does (a destination, a page action or a web link). `v` starts visual mode from the mouse's selection, else from the first text on the first page in view (waiting for the page's text when it isn't read yet); `h` `l` move a character, `w` `b` `e` by words, `j` `k` a text line (a PDF.js text item), `0` `$` to its ends, `o` the other end, onto the next or previous page's text at a page's edge; `y` copies and leaves, Esc or `v` leaves. Both take every key while on (`vim_mode::register`); the header's badge says `VISUAL`. Copies go through `app_clipboard`.

**A PDF opened from the web** (November 4, 2026; Macklin: "`+` and `-` don't work in the PDF viewer for zoom in/out"). The browser pane shows it in its own PDF view over the hidden page, and the pane's focus now moves into that view when it appears (and back to the page when it goes), as does the workspace's focus on the pane (`BrowserPane::content_focus`). The keys had gone to the hidden page. A PDF from the vault always had them. `NOTOLIBRA_PDF_TEST=vimzoom` types each zoom key, also after a click on the page; `NOTOLIBRA_WEBPDF_TEST=1` types `+` and `-` straight after a PDF link's click.

**EPUB** (`epub/vim.rs`). Find runs in the book's worker (`Command::Find`, `Book::find`): what the pages show (each inline root's laid-out text, as for reading aloud) is searched a section at a time, from the current one round the book, when the worker is idle, so a page turn never waits on it; smart case. Each match is marked under the text and turned to as the sentence read aloud is (`Command::Speaking`; while reading aloud, a plain Go to). The field sits over the page's top on the floating material and says `2 of 7`. History remembers the position before every spread change that isn't a turn or a new layout (contents, links, find, `gg` `G`, the progress bar); `pane::GoBack` and `GoForward` reach it, as they reach a page's. *N*`G` is `Target::Spread(section, N − 1)`.

**EPUB panels by keyboard** (`epub/panel_keys.rs`, November 4, 2026; Macklin: "make the book reader applet completely navigable via vim mode and hotkeys"). While the drawer or settings is open the pane's context gains `EpubPanel` and `EpubDrawer` or `EpubSettings`, and the page keys (`j` `k` `J` `K` `gg` `G`, the arrows, Home End) are bound in `EpubPane && !EpubPanel`, so they stand aside. The **drawer** (⇥ opens the contents with the cursor on the chapter being read, and closes any tab; `Space e n` the notes): ↑ ↓ / `j` `k` rows, Home End / `gg` `G`, ← → / `h` `l` the Contents, Bookmarks and Notes tabs, ↵ (Space in regular mode) goes to the row's place, ⌫ / `D` removes a bookmark, ⌘↵ / `o` shows a bookmark or highlight in its note. **Settings** (`Space e ,`, or Commands → Reader settings): ↑ ↓ / `j` `k` choose a setting (Reset, size, page, font, emphasis and its strength, More options and what it holds), ← → / `h` `l` change it, ↵ switches or presses it. `f` hints (as Learn's, `app_core::hints::NativeHints`) label the toolbar, panels and edge controls, plus the page's links (followed) and drawn highlights (their editor opens); the chrome shows while they do. Not yet by keyboard: selecting text on the page (there is no visual mode as in a PDF).

### Books

The Books library (`epub/books_keys.rs`, November 4, 2026) has a focus of its own, which the workspace gives it with its tab.

| Keys (regular / Vim) | Does |
|---|---|
| ← → ↑ ↓ / `h` `l` `k` `j` | Move the cursor over the shelf: one item, or a row of the grid (Continue reading, folder tiles, then the books); past either end, the next or previous page of 50 |
| Home End / `gg` `G` | First, last item |
| ↵, Space / ↵ | Open the book or folder |
| ⇧↵ / `v` | Open the book in a split to the right |
| ⌘↑ / `-` | The folder above (Home from Continue reading and Recently added), the cursor on the folder left |
| PgDn PgUp / ⌃F ⌃B | Next, previous page of books |
| ⇥ | The cursor to the folders sidebar (shown if hidden) and back: ↑ ↓ rows, ← folds or goes to the parent, → unfolds or opens, ↵ opens |
| ⌘F / `/` | Search; ↵ or ↓ in the field moves to the results, Esc clears it |
| `Space e g` | Go to folder (its field's ↑ ↓ ↵ as before; ↵ moves to the shelf) |
| Esc | Leave the sidebar, then clear a search, then hide the cursor |
| `Space e o` `l` `s` `t` (Commands in regular mode) | Order (recent, title, added), grid or list, books in subfolders, the folders sidebar |
| `f` | Hints over every control in the library |

`NOTOLIBRA_EPUB_TEST=keys` drives the library and the reader with real key events in both modes (10 checks).

### Lists and trees

- **Files**: `j` `k`, `gg` `G`, `h` and `-` collapse or go up, `l` expands a folder or opens a file, Enter opens, `v` and `o` open in a new split to the right and below (netrw's; also **Open to the right** and **Open below** in the context menu: the file opens in a kept tab behind, then moves to a new split beside its group), `/` the filter field, `%` new note, `d` new folder, `R` rename, `D` Trash, `y` `p` copy and paste files, `u` ⌃R undo and redo. A first `gg` with no row chosen now starts at the top (Home did the same; it used to take the last row).
- **Outline**: `j` `k`, `gg` `G`, `h` `zc` collapse (or go to the parent), `-` the parent heading, `l` `zo`, `/`.
- **Calendar**: `h` `l` day, `j` `k` week, `H` `L` month, `t` today.
- **Graph**: `h` `j` `k` `l` pan; `f` labels the 80 most connected nodes in view and typing one opens its note; the canvas keeps `+` `=` `-` `0` (zoom in, out, fit) in both modes, and Vim adds the readers' `zi` `zo` `z0`. The graph's list: `j` `k`, `gg` `G`, ⌃D ⌃U.
- **Tasks**: a task cursor, an accent bar at the row's edge: `j` `k` move it (from the first or last task), `x` completes or reopens its task (an occurrence for a routine), Enter opens it; `o` adds a task (as `q` does). Only the two rows involved draw again.
- **Web bookmarks**: `h` `l` newer and older pages.
- **Launcher**: `h` `j` `k` `l` in the grid, `/` the search field.
- **Feeds** keeps its own letters (`OWN_KEY_VIEWS`), so `j` `k` there are its own, as §5.11 asks. **Learn** keeps its own letters too, and has the keys under [Learn](#learn) besides. Space is the leader in both in Vim mode ([One leader everywhere](#one-leader-everywhere)).

### The terminal

`terminal/vim.rs`. The terminal is always in insert: every key, Esc, ⌃W and Space included, is the shell's (§5.8), except ⌃Space, which opens the leader ([The leader and which-key](#the-apps-vim-layer)), and ⌃H ⌃J ⌃K ⌃L, which move to the next pane from the shell, as vim-tmux-navigator does, and are the program's while a full-screen program (Vim, `less`, `htop`) has the alternate screen. Decided November 3, 2026, after Macklin found leaving the terminal too hard ("we need to think of a better approach for terminal that doesn't make it so hard to navigate the app"); the shell gives up ⌃L (⌥⌘K clears) and ⌃K. ⌥⌘ arrows and F6 (Fn-F6 on a MacBook keyboard, whose F6 is Do Not Disturb) leave it in either mode. Only ⌃\ ⌃N, Neovim's escape hatch (§6 Q13), enters **terminal-normal**; ⌃\ followed by anything else sends both to the shell. Terminal-normal reads the scrollback with a block cursor of its own (the caret at 45%):
- `j` `k` `h` `l` and the arrows, `0` `^` `$`, ⌃D ⌃U ⌃F ⌃B, `gg` `G` (with counts, `5j`, `12G`); the view follows the cursor.
- `w` `b` `e` and `W` `B` `E`: Vim's word motions over the rows' text, across rows (a row's end is a blank), with counts (`terminal::word_motion`).
- `[[` `]]`: the previous and next prompt. Ghostty records OSC 133;A marks by row (`terminal_core::Vt::row_is_prompt`, `GHOSTTY_ROW_DATA_SEMANTIC_PROMPT`); a shell that sends none (zsh without shell integration) says so.
- `/` `?` search the scrollback through the Vim layer's prompt (`vim_layer::open_prompt`), `n` `N` again; case-insensitive unless the pattern has a capital.
- `v` `V` select by character and by line, `y` copies (`yy` the line), through `app_clipboard`.
- `i` `a` `I` `A` go back to the shell, at the bottom.
- The leader, `\`, `:`, `?`, ⌃W and ⌃hjkl go to the Vim layer; every other key is swallowed, so nothing types into the shell (and `x` closes no tab).

The pane header's badge says `INSERT`, `NORMAL` or `VISUAL`. Turning Vim mode off puts a terminal in terminal-normal back in the shell at its next key.

### Canvases

The Artboard and the Drawing keep their own letters (§5.10) in their own handlers, and stay in `OWN_KEY_VIEWS`: a tapped Space and `\` are their leader, and ⌃W, ⌃hjkl and `:` work (the layer tests check the Drawing's). Their keys aren't moved into the registry's bindings: the Artboard's 66 PureRef actions are a remappable registry of their own (`crates/artboard/src/actions.rs`, with its own hotkey editor), so a second copy here would be two keymaps for one key; the Drawing's tool letters live in its key handler with its tool state (tool lock, Space to pan, text editing), which bindings, deeper than handlers, would pre-empt in both modes.

**Shown, never bound** (the third pass). The registry has a display-only kind, `Layer::Display` (`keymap::display`): entries generated at startup from the Artboard's action registry (`board::…` ids, every action with a key, in context `Artboard`) and the Drawing's tool letters (`drawing::editor::TOOL_KEYS`, which the Drawing's own key handler now reads too; `drawing::…` ids in `DrawingCanvas`). `plan` never binds them, so the canvases' handlers keep every key; Settings → Hotkeys lists them in both modes (marked "its own key"), `?` and ⌘? list them on a canvas (`works_in`), and which-key after the leader on a canvas shows them under "This view's own keys" (24 of them, `Space ?` for the rest). The lists are generated from the canvases' own tables, so they can't drift; `keymap.json` refuses their ids with a message saying where they are remapped. The tests check each canvas key is listed once and that no mode plans one.

**The Artboard's palette is a scope of the app palette** (§5.10). ⇧⌘P on a board (its released key, and the toolbar's Command palette) opens the app palette's Commands mode in its Artboard scope (`tools::commands::Scope::Artboard`): the board's actions with their PureRef keys, run on the board that had focus (`RunBoardCommand`, which hands the chosen id to the board's `run_by_id`); ⇥ switches to the app's Commands and to Recently closed. In Vim mode `:` on a board opens it too (`palette::BoardCommands`). The board's own palette still opens where there is no workspace.

**Vim in their text** (the third pass). A shape's text in the Drawing and a note's in the Artboard are the note editor's model in `drawing::field::TextField`, so the engine drives them as it does a note box (`TextField::vim_key`, run from each canvas's key handler before its own field keys): editing starts in insert mode, Escape goes to normal mode (a block over the grapheme, the selection colour at 45%), and Escape there finishes the edit; typed text goes in only in insert and replace modes, and yanks reach the clipboard. A frame's one-line name stays insert-only. The fields have no `/` or `:` prompt (the requests are dropped); the app's Vim keys stay out while a field edits (`VimText`).

**Library.** The grid gains `h` `j` `k` `l` (`library_grid::GridLeft` … `GridDown`, the arrows' moves, in context `Library`), and keeps its Eagle keys; its viewer keeps its own.

### Learn

November 4, 2026 (Macklin: "I want to be able to navigate and use the learn applet completely with keyboard+vim mode"). The code is in `learn/vim_keys.rs`, and the shared hints are in `app_core::hints`. Learn stays in `OWN_KEY_VIEWS`, so its own letters are unchanged: a test's digits and `d`, a skill page's `d` `b` `p` `q` `t` and arrows, an assignment's `r` `o` `t` `h`, and a review's digits and Enter. The keys below avoid all of them. They are registry entries in `LearnPane && !LearnHints`, off its text boxes, its code questions and its tutor's chat.

| Keys | Action | Precedent |
|---|---|---|
| `f` | Hints over everything a click reaches in the pane: buttons, rows, tabs, chips, choices, menus' triggers, links in its text, the map's nodes, and text boxes (which take the focus). Typing a label clicks it, ⌫ takes a letter back, and Esc, any other key or a press cancels. | Vimium |
| `gi` | Focus the first text box in view | Vimium |
| `j` `k`, ⌃E ⌃Y | Scroll the page 60 pt (on the map: pan) | Vimium, Vim |
| ⌃D ⌃U | Half a page | Vim |
| `gg` `G` | The page's top and end (`gg` on the map: Fit) | Vim |
| `n` `N`, `]]` `[[` | The next and previous part: a test's question, a skill page's study item, an assignment's part | Vim's next and previous, its sections, the EPUB's chapters |
| `i` | Into the first text box (a test's answer) in insert mode | Vim's insert |
| Tab ⇧Tab | The next and previous text box (a test's answer, then its thinking; elsewhere the boxes in view), in insert mode. From the page in both modes, and from a box in Vim's normal mode (in insert and regular mode Tab stays the box's list indent) | a form's Tab |
| ⌘↵ | The forward button (Next, Finish, Results) from anywhere in a test, its boxes too; typing, it goes on into the next question's answer box | a form's submit |
| `h` `l` | Pan the map (only there: elsewhere `h` is Hand in) | the Vault graph |
| `+` `=` `zi`, `-` `zo`, `0` `z0` | Zoom the map in and out about its middle (by 1.25), fit it (only on the map) | the Vault graph, the readers |
| `H` `L`, ⌃O ⌃I | Back and forward through Learn's pages | as in chat |

November 5, 2026 (Macklin: keyboard navigation should not rely on `f` alone; consistent keys for the next and previous question and for going on to the next input). The rows for `n` `N`, `i`, Tab and ⌘↵ were added then. A test's flow without hints: `i`, type, ⌘↵ for the next question's answer; Esc then Tab for the thinking box.

**How the hints find controls.** gpui-fast marks a hitbox as a hint target when its element takes a click (click listeners) or tracks a focus handle (fields and editors). `Window::hint_targets` lists the ones a press in their middle would reach: nothing that blocks the mouse is over them there. The vendored gpui's twenty-third patch has the details ([native/vendor/README.md](../native/vendor/README.md)). So every control on every Learn page has a hint, including popups, the drawer, and controls added later, with no per-page code. `NativeHints::collect` drops containers (a focus target holding other targets), and keeps one of two click targets that are a single control. Learn adds what isn't a gpui click target: links in its drawn text (`MessageDoc::painted_links`, only in docs the last render drew and where a press reaches the text), and the map's nodes (`LessonGraph::node_points`, where a press reaches the stage).

A click is a press and release at the target's middle, dispatched with `Window::dispatch_events_in_place`. That puts the pointer back where it was without a move, so hover, the cursor and focus-follows-mouse don't change. It runs after the key (`window.defer`), because the target's listeners may update Learn. A focus target is focused by its handle (`Window::focus_id`), so its caret stays where it was. Scrolling is a wheel event sent the same way to the middle of the main column. Labels have the floating material's look but don't block the mouse: a label over a small button's middle would otherwise take the click meant for the button. A label sits at its target's top left, or in the middle when something covers that corner.

**Found on the way.** The narrow pane's lesson drawer didn't block the mouse, so clicking one of its rows also clicked the Today row underneath. Choosing a lesson could start an assignment. The drawer now occludes, as the overlay rule asks.

**Verification.** `vim_layer::tests::learn_is_usable_by_keyboard_and_keeps_its_own_letters` checks that every key above fires in Learn and on its map, that none of Learn's own letters is taken, that the hints get every letter while they show, and that the answer boxes, code questions and tutor keep their keys. `app_core::hints` tests the pruning and the label keys. `NOTOLIBRA_LEARN_TEST=1 NOTOLIBRA_LEARN_ONLY=vim` (`checks/learn/check_vim.rs`) drives real keys over the course fixture: `f` doing nothing in regular mode; the drawer's button, the lesson's row, and a course page tab chosen by their labels; Esc and a stray letter cancelling; `j`, `G` and `gg` scrolling; a map node selected by its label; `h` panning; and `gi` focusing New lesson's goal, which then takes typing. November 4, 2026: 15 pass. November 5, 2026, with a test driven by `i`, Tab, ⇧Tab, ⌘↵, `n` and `N` (`vim-test-keys`): 23 pass, 1 fail (the course page's tab row: 7 of its 9 tabs fit the check's window since the tabs added that day). Two of the 23 are about the answer box growing as you type: a new line no longer scrolls the text up for a frame and back (the box grows a frame after the text; `NoteEditor::set_grows_to` tells the editor so it waits), and once grown it fits its text with no scrollbar (`vim-test-answer-lines`). Pictures: `native-learn-window-vim-<today-hints|drawer-hints|course-hints|map-hints>.png`.

### Chat

`chat/pane/timeline_keys.rs`. ⌃C stops a running reply, from the timeline and from the composer's normal mode with nothing pending (the composer passes it to the app there instead of treating it as Escape; in insert it is still Vim's Escape), and ⌘. does in both modes (`chat::Stop`). `Space e q` takes the last queued message back to the composer to edit, as T3's ⌥↑ at the composer's start does (that key stays the composer's own). With focus on the chat rather than its composer (a second Escape from the composer's normal mode, or `k` on the composer's first line in normal mode, added November 3, 2026 after Macklin found he "can't actually use jk to scroll up down the chat"), `j` `k` scroll the chat (⌃E ⌃Y too; 60 px, Vimium's step) and `d` `u` (⌃D ⌃U) half a page, `]m` `[m` move between messages, `gg` `G` to the very top and bottom (`G` follows new messages again; from the composer's normal mode, `gg` on its first line and `G` on its last go to the chat, as `k` does: Macklin found them working "half the time" when focus was in the composer), `yy` copies the current message, else the one at the top of the view (the message menu's Copy), `/` `n` `N` find in the chat, and `i` `a` focus the composer. The current message has an accent bar beside it, and the list redraws only the two rows involved. The keys' context is `ChatPane && !NotolibraEditor`, so the composer's normal mode keeps its own `j`, `gg` and `yy`. The Learn tutor and every other embedded chat are this `ChatPane`, and `NORMAL_VIEWS` makes the timeline navigation normal inside Learn, so they have exactly these keys.

The chat list (`chat/pane/chat_list.rs`; November 6, 2026, after Macklin couldn't leave its search with Escape and asked for `j` `k` and Enter through the chats): Escape in the search goes to the rows, on the open chat if it is listed (else the first; with none listed, to the chat). On the rows, in Vim mode, `j` `k` move, `gg` `G` go to the first and last, Enter opens, `/` goes back to the search, and Escape goes to the chat. Their context is `ChatList && !Input`, deeper than the timeline's, so they win over its `j` `k` `gg` `G` `/` there. Without Vim, ↑↓ move and Escape returns to the search, as before.

Sending a message clears the composer with `set_text`, which keeps the engine; its automatic marks (`^`, `.`) were left past the new text's end, and the next key panicked. `Vim::text_replaced` now clamps them (`editor_core` test `a_replaced_text_keeps_no_positions_past_its_end`).

### Panes

Equalize pane sizes (`pane::Equalize`): ⌃W =, `Space w =`, and ⌃⌘= in regular mode (Ghostty's `equalize_splits`), also in the Commands palette. Every split of the workspace shares its room equally, all the way down the tree (`pane_layout::geometry::equalize`), through the durable sizes as a resize does; floating groups stay.

### Notebooks

November 3, 2026 ([code.md → Notebook keys](code.md#notebook-keys-november-3-2026), with the JupyterLab, classic Notebook and VS Code sources). A notebook has two modes. **Command mode** is the notebook itself holding the keys; its registry context is `Notebook && !CodeEditor && !Input`. **Edit mode** is a cell's editor (`NotebookCell`).
- **Regular mode.** Escape in a cell enters command mode, and Enter edits. gpui binds Jupyter's letters (`j` `k` `a` `b` `d d` `z` `x` `c` `v` `y` `m` `r` `o` ⇧O ⇧M ⇧J ⇧K `i i` `0 0`) in command mode only.
- **Vim mode.**
  - Escape in a cell's insert mode goes to the cell's normal mode. A second Escape goes to command mode, the "second Escape focuses the pane" rule; the cell's propagated `code::SingleCursor` reaches the notebook.
  - The Vim layer binds the same letters in command mode, and its deeper context beats the workspace's `x`. `i` edits in insert mode, ⌃C interrupts, and `[e` `]e` move cells (⇧J ⇧K stay Jupyter's extend-selection).
  - In a cell's normal mode, `j` and `k` past its last or first line continue into the next or previous cell (`EditorEvent::LeaveCell`, from `code/vim.rs`).
- **Both modes.** The run keys (⌘↵ ⌃↵ ⇧↵ ⌥↵), moving cells (⌥↑ ⌥↓, ⌃⇧↑ ⌃⇧↓) and ⌘. are gpui's.
- **`Space e`** is the notebook's menu from command mode and from a cell's normal mode: run, run all, above and below, restart, interrupt, clear outputs, hide input or outputs, split, and choose the kernel.
- **Kept.** ⌃H ⌃J ⌃K ⌃L stay pane keys, and Space stays the leader.
- **The footer** shows `COMMAND`, `EDIT` or the cell's Vim badge.

`vim_layer::tests::a_notebooks_command_mode_has_jupyters_keys_and_its_cells_keep_their_own` checks that no command-mode key waits on a longer one (so `m`, `z` and `0 0` run at once) and that none reaches a cell. `NOTOLIBRA_CODE_TEST=notebook-keys` drives both modes with real keys.

### What §5 still lists

Done on November 3, 2026, in the same day's second and third passes: every item above, the canvases' and the Library's included ([The third pass](#the-third-pass)). What remains, by design:
- The canvases' own keys stay their own handlers' and registries' (shown in the registry, never bound: above).
- Outline's `-` and the Tasks cursor's Enter are checked by the registry's tests only; the hidden run doesn't open the Outline tool.
- Hints leave out a frame they can't place for sure: several frames whose pages moved on from their `<iframe src>` at once (one such frame is placed, as the one left for the one place left). They are never placed wrongly.

### Verification

- `cargo test -p notolibra-native --bin notolibra-native vim_layer keymap browser_pane::vim terminal::vim pdf::vim` (41 tests). Added November 3, 2026 (second pass): the rest of §5's keys where they belong and nowhere else (`the_rest_of_section_5_has_its_keys_where_they_belong`, `the_rest_of_section_5_has_its_regular_keys`), the address's level up, Markdown links, frames' hints placed through their holders, terminal word motions and the PDF's visual motions; `cargo test -p epub_engine find_tests`.
- Before: New: a page in normal mode has Vimium's keys and none fires with `VimText`; the readers', Files', graph's, Tasks', Calendar's and Launcher's keys; nothing fires in the terminal; the chat timeline's keys are the same in the Chat applet and the Learn tutor and stay out of the composer's normal mode; hint labels; the passthrough list; terminal search and prompt jumps.
- `cargo test -p terminal_core prompt_marks` (OSC 133 rows, the scroll position, row text, selections between screen points) and `cargo test -p pane_layout equalize`.
- `NOTOLIBRA_CHAT_TEST=vim` (`chat/check_vim_applets.rs`, after the layer's steps; the command is under [Vim mode in editors](#vim-mode-in-editors)) drives real key events: the chat timeline's `gg` `j` `k`, `yy` and `i`; ⌃W = after four ⌃W >; Files' `gg` `j` `k` and `G` Enter opening the note; a PDF's `J` and `K`; the terminal typing `j` `k` and Space into the shell, ⌃\ ⌃N with the NORMAL badge and keys typing nothing, then `i` and typing again, ⌃Space opening the leader from the shell, ⌃Space `g v` opening Code, a hint's click on a button leaving no `:hover` behind (fails without the fix; 128 pass) (Esc closes it and typing reaches the shell; November 4, 2026: 126 pass for the whole run); on local pages, `f` showing hints and the link's label following it, `H` going back, `gi` then typed keys in the field, Esc back to normal where `j` scrolls, `i` passing `f` to the page until Esc, and Esc with nothing pending reaching the page (the page records the keys it sees in `data-` attributes, which the app's isolated scripts can read). After Vim mode goes off: `f` on a page shows no hints and ⌃\ ⌃N leaves the terminal in the shell. Pictures: `native-chat-window-vim-<chat-timeline|terminal-normal|page-hints>.png`.
- The second pass adds (`more_steps`, each step setting up its own focus): the chat's ⌃C from the composer's normal mode and from the timeline stopping the fake's SLOW reply, and `Space e q` taking a queued message back; Files' `v` and `o` each adding a split with the file; a PDF's `3G`, `2gg`, `G`, ⌥⌘G, ⇥ twice, `v` `e` `y` (copied text equal to the selection), and `f` on a linked PDF following a link to page 3; an EPUB's `zi` `z0`, `/` with Enter turning to the third chapter's match, `H` back, and `3G`; the Tasks cursor's `j` `k` `x` on a project note's tasks; the graph's `f` opening a note; terminal-normal's `w` `e` `W` `b`; on local pages `ym`, hints in an iframe followed inside it, `yf`, `R`, `]]`, `gu`, `P` and `Space e m`; and in regular mode ⌘← going back while ⌘→ in a focused field stays. November 3, 2026: 88 pass (the whole `NOTOLIBRA_CHAT_TEST=vim` run). Pictures: `native-chat-window-vim-<pdf-hints|epub-find|tasks-cursor|graph-hints|page-frame-hints>.png`.

## keymap.json

The user's keymap is `keymap.json` in the app's support folder (`~/Library/Application Support/Notolibra Native Prototype/keymap.json`; verification runs keep their own). It has Zed's shape:

```json
// Comments are allowed, as in Zed's keymap.json.
[
  { "context": "PaneWorkspace", "bindings": { "cmd-y": "pane::SplitRight", "ctrl-alt-e": null } },
  { "bindings": { "f13": "palette::Commands" } },
  { "mode": "vim", "bindings": { "ctrl-w h": "pane::FocusLeft" } }
]
```

- **`context`**: a gpui context predicate (names joined with `&&`, `||`, `!` and `>`). If there is none, the section applies to the whole window, as in Zed.
- **`bindings`**: from keys to an action id, or to `null` to unbind the key. A `null` in a context unbinds what that context and shallower ones bind. Without a context it unbinds the key everywhere: for example, `"ctrl-alt-e": null` turns off the workspace keys that Rectangle's recommended preset collides with (§6 Q8).
- **`mode`** (`"regular"` or `"vim"`) is this app's addition: the section applies in that mode only. A `"vim"` section's keys without ⌘ go to the app's Vim layer, scoped like the defaults' (never in insert mode or a field); its ⌘ keys are gpui's. Zed's `use_key_equivalents` is accepted and ignored.
- **Mistakes** leave out only the binding they affect. Each one is logged and shown in Settings → Hotkeys, and the message names what is supported and points here. An unknown id suggests the nearest ids, an unknown key lists the supported modifiers and keys, and an action with arguments explains that this app's actions take none.

To change it, use **Open keymap.json** in Settings → Hotkeys or **Open keymap file** in the palette, which writes a commented starter file if there is none, then **Reload**, or **Reload keymap** in the palette. The file is also read at launch. The support folder has no file watcher, so saving alone doesn't reload it.

## Where keys are shown

- **Menus**: AppKit takes each item's key from the keymap, and `keymap::install` installs the menus again every time.
- **Tooltips**: `keymap::tip(ui::Tip::new("Back"), "browser::Back", cx)` adds the action's first key in the active mode, if it has one. `keymap::hint(id, cx)` gives the label alone, and `keymap::keys_of(id, cx)` gives every bound key.
- **The Commands palette** (⌘P, ⇧⌘P; `tools/commands.rs`) is the ⌘K palette's Commands scope. It lists every non-quiet registry action that the focused pane can run, read from gpui's `available_actions` before the palette takes the focus. Each row shows its key, and the chosen command runs on the pane that had focus. ⌘O is Quick open: the same palette's search, scoped to notes and files.
- **Settings → Hotkeys** lists every action with keys in the chosen mode, by group, with its id. The settings search finds a row by its title, id, group or keys (`⇧⌘K` or `cmd-shift-k`).

## What shipped on November 3, 2026

- The registry: 383 actions. It holds all 390 bindings the inventory counted; the 13 that the decisions changed or retired (⌥⌘T, ⇧⌘T for templates, ⌘K in the terminal, chat's ⇧⌘[ ⇧⌘], Code's ⇧⌘\ ⇧⌘K, notes' ⌃↑ ⌃↓, and the global ⌘L, now bound in the workspace) carry their new keys. ⌘P and ⇧⌘P open Commands, ⌘O Quick open, and ⌘K stays search-everything. ⇧⌘T reopens a closed tab, and Insert template moved to ⌥⇧⌘T and `/template`. In pages, ⌘L focuses the address bar, ⇧⌘L adds the page to chat, ⌘[ ⌘] go back and forward, ⌘R reloads, ⌘F ⌘G ⇧⌘G find in the page, and ⌘+ ⌘− ⌘0 zoom. ⌘K in the terminal opens the palette, and Clear is ⌥⌘K. ⇧⌘[ ⇧⌘] switch tabs everywhere, and chats moved to ⌥⌘[ ⌥⌘].
- Panes use Ghostty's keys: ⌥⌘ arrows focus, ⌃⌘ arrows resize, ⌥⇧⌘ arrows swap, ⌘\ and ⇧⌘\ split, and ⇧⌘W closes the pane. F6 stays, and Code keeps ⌥⌘↑↓ for Add cursor.
- Tab moves: ⌥⌘\ and ⌥⇧⌘\ move the tab to a new split, ⌃⇧⌘[ ⌃⇧⌘] move it along the strip, and ⌃⇧1–9 send it to workspace N (⌃1–9 stayed workspaces until November 4; see [Workspaces on ⌘1–9](#workspaces-on-19)).
- Pane commands in the palette: Float pane (⌥⌘V), Edit layout (⌃⌘L), Reset pane arrangement, Close other tabs, Close tabs to the right, and Minimize tab.
- Dead keys fixed:
  - Code's Jump to bracket moved to ⌃M and Delete lines to ⌃⇧K, so Split down and Open tabs work in Code.
  - Notes gained ⌘B, ⌘I, ⇧⌘X (strikethrough) and ⌥⌘K (Insert link), and Highlight and Inline code are in the palette.
  - Notes' ⌃↑ ⌃↓, which Mission Control takes, are gone.
  - The Artboard's Arrange optimally moved to ⌃⌘P.
- The ⌥-letter keys that already existed (Code's ⌥Z, ⌥L, ⌥⇧F and ⌥⇧I) are kept and are in the palette. No new key uses ⌥+letter or Hyper.

What §5 proposed that needed a feature is built: Equalize panes (⌃⌘=) with stage 3b; Hard reload ⇧⌘R, Stop ⌘., ⌘← ⌘→ for page history, EPUB history, Go to page ⌥⌘G, EPUB find and zoom keys and the chat's Stop ⌘. with its second pass ([Applets in Vim mode](#applets-in-vim-mode)); and with the third pass ([The third pass](#the-third-pass)) back and forward in Code (⌃− ⌃⇧−), chat and Learn, the notes' Toggle task (⌥⌘↵), Move line (⌥↑ ⌥↓), Fold (⌥⌘[ ⌥⌘], ⌥⇧⌘[ ⌥⇧⌘]) and Comment (⌘/), the palette's Recently closed scope, and the Artboard's palette as a scope of the app palette. Nothing §5 lists is left unbuilt.

## Focus outline

In Vim mode the focused pane's content (not its tabs) has a soft 2 px outline, the border's colour moved 35% toward the `ring` colour, with rounded lower corners, as tiling window managers outline the focused window (requested November 3, 2026; made subtler and kept off the tabs, and so off the window's buttons, the same day). Every group's content keeps a 2 px margin in Vim mode, so moving focus resizes nothing, and the outline sits in the margin, never over a browser page's native surface, so it needs no deferred draw (which would cost hover redraws). It is hidden while a pane is maximized.

**Focus follows the mouse** in Vim mode: the pointer going into a pane focuses it (`on_hover`, on entering only, so a pane chosen with the keyboard keeps focus until the pointer goes into another), not while dragging or while the Vim layer holds keys. Over a web page, whose native surface stops gpui's hit test so the group's hover never fires, the page reports the pointer coming onto it (`BrowserPaneEvent::PointerEntered`, from a capture-phase move listener) and the workspace focuses that pane the same way (`PaneWorkspace::focus_on_hover`; Macklin found the browser often didn't take focus). Checked by `NOTOLIBRA_CHAT_TEST=vim` with gpui pointer moves. `workspace/render.rs` → `FOCUS_OUTLINE`.

## Leader by reach

Decided November 3, 2026 (Macklin: "i don't like b being such an important shortcut starter in vim mode, we should choose keys that are all within easy reach distance, the likely to be most used ones will be the closest ones to natural finger position"). Space is under the left thumb (his keyboard and the MacBook's are QWERTY), so the second key is placed by reach: the home row for the most used, the top row next, the bottom row and far keys for the rarest. `defaults::vim_groups`.

| After Space | Does | Row |
|---|---|---|
| Space | Quick open | thumb |
| `j` `k` | Next, previous tab | home |
| `l` | Last tab: the tab viewed before, in any pane (`pane::AlternateTab`, Vim's `⌃^`) | home |
| `;` | Commands | home |
| `h` | Keys for this pane | home |
| `f` | find: `f` quick open, `r` recent, `b` bookmarks, `e` Files, `s` save | home |
| `d` | tabs (was `b`): `d` close, `u` reopen, `U` recently closed (the palette's scope), `n` new, `o` close others, `r` close to the right, `f` float, `m` minimize, `p` keep open, `<` `>` move | home |
| `s` | search | home |
| `a` | AI and chat | home |
| `g` | go to an applet (was `o`): `a` new tab, `b` a web page, `c` Calendar, `C` Chat, `f` Feeds, `g` the graph, `l` Learn, `t` a terminal, `T` Tasks, `v` Code (its start page; November 4, 2026) | home |
| `w` | panes | top |
| `e` | this pane's own menu (was `m`) | top |
| `u` | toggles, and the master volume (`j` `k` `m`) | top |
| `v` | this pane's volume (`j` `k` `m`) | bottom |
| `r` | code (was `c`) | top |
| `t` | workspaces (was ⇥) | top |
| `n` | notes | bottom |
| `q` | quit | far |

`[b` `]b` stay as Vim-style extras beside `gt` `gT`.


## One leader everywhere

Decided November 3, 2026 (Macklin: the leader must never change with the tab, since re-adapting the hand per pane is bad when moving quickly between panes and tabs). Space is the leader in every pane in Vim mode, and `\` stays a second leader everywhere.
- **Drawing and Artboard.** A quick tap of Space (released within 300 ms, `vim_layer::TAP`, with no press of the pointer, and in the Drawing with the camera where it was) opens the leader: the canvas sees Space first (`table::TAP_LEADER_VIEWS` keeps the layer's interceptor off it) and calls `vim_layer::leader` on the release. Holding Space and dragging pans exactly as before, and opens nothing. The Artboard's own tap action (focus, or pause the slideshow) gives way to the leader in Vim mode (`ArtboardEditor::space_tapped` and `cancel_space_tap`); it is unchanged in regular mode. While a canvas's text is edited Space types a space, or in normal mode is the engine's.
- **Learn.** Space revealed a memory card's answer; in Vim mode it is the leader and **Enter** reveals (Anki's other "show answer" key; it already did). Regular mode keeps both. The review's main button (Show answer, a first look's Continue) shows ↵ in Vim mode and Space in regular mode (November 5, 2026).
- **Feeds** read no Space of their own (their letters are `j` `k` `s` `m` `o` `v` `r` `⇧A`), so nothing moved: Space is the leader there.
- **Library.** The grid's Space opened the viewer; **Enter** does (it already did). In the viewer, Space played and paused media; **`k`** now does too (YouTube's play/pause key; `m` is already the viewer's Mute), in both modes.
- Feeds, Learn, the Library and the canvases stay in `OWN_KEY_VIEWS`: they keep their own letters, and only the leader joined them.

Checked by `vim_layer::tests` (`canvases_keep_their_letters_and_space`: Space opens the leader's keys in a canvas's stack and in Feeds', Learn's and the Library's) and the hidden run (a tapped Space on a Drawing opens which-key with the Drawing's own keys; Space held while dragging pans and opens nothing).

## The third pass

November 3, 2026 (Macklin asked for everything still unimplemented). Where each piece lives:
- `vim_mode.rs`: `handle_request` (the requests every editor answers alike, through the `VimEditor` trait the note editor and Code implement), the prompts' history recall, the completion menu, and the host's view side (`Host::editor_command`, `Host::display_line_move`).
- `vim_app.rs`: the app's registers, options and global marks (`vim.json` in the support folder) and the shell (`run_shell`, `spawn_shell`).
- `vim_layer/view.rs`: the list over the window's foot (`vim_layer::open_list`) for `q:` and `:!` output, and which-key's "This view's own keys".
- `editor/line_ops.rs`: the notes' Toggle task, Move line, Comment and `=` for lists, as pure functions; `editor/view/vim.rs` applies them and has Reading view's keys and the folds.
- `code/history.rs`: Code's back and forward; `chat/pane/timeline_keys.rs` (`ChatHistory`) and `learn/history.rs` the chat's and Learn's.
- `tools/commands.rs`: the Commands palette's scopes (Commands, Artboard, Recently closed).
- `keymap/display.rs`: the canvases' keys, shown and never bound.
- `drawing/field.rs`: Vim in the canvases' text.
- `pdf/mod.rs`: the reload fix below.

**Keys** (all in the registry, so which-key, `?`, the palette and Hotkeys list them):

| Keys (regular; Vim) | Action | Where |
|---|---|---|
| ⌥⌘↵; `Space e x` | Toggle task: a task's box flips, a list item gets one, another line becomes `- [ ] ` | notes, not the composer (`NotolibraEditor && !ChatPane`) |
| ⌥↑ ⌥↓; `[e` `]e` | Move line or the selected lines | the same; the composer keeps ⌥↑ (edit the queued message) |
| ⌥⌘[ ⌥⌘]; `zc` `zo` `za` | Fold, unfold, toggle the heading or list item at the cursor | the same; the composer keeps ⌥⌘[ ⌥⌘] (chats) |
| ⌥⇧⌘[ ⌥⇧⌘]; `zM` `zR` | Fold all, unfold all | the same |
| ⌘/; `gcc`, visual `gc` | Comment: Obsidian's `%% … %%` per line (the vault's notes came from Obsidian, and §5.4 names `%%`), or uncomment when every line is | the same; visual `gc` ends in normal mode |
| `j` `k` (⌃E ⌃Y), `d` `u` (⌃D ⌃U), `gg` `G`, `/` | Scroll Reading view, find in it | `NotolibraEditor && vim_mode == read` |
| ⌃− ⌃⇧− (and ⌃_); ⌃O ⌃I | Back and forward in Code: where the cursor was before each move of ten lines or more | Code; the engine's ⌃O ⌃I go on to it past its jump list |
| ⌘[ ⌘]; `H` `L`, ⌃O ⌃I | Back and forward through the chats a pane showed | the chat's timeline, the Learn tutor's included |
| ⌘[ ⌘]; ⌃O ⌃I | Back and forward through Learn's pages (Today, a lesson, a course, an explainer, a skill; not a review or test, which start over) | Learn, off its text and its tutor |
| —; `Space d U` | Recently closed: the palette's scope of this session's closed tabs, newest first; ↵ reopens | the workspace |
| ⇧⌘P; `:` | The Artboard's commands in the app palette | a board |
| —; `h` `j` `k` `l` | Move in the Library's grid | the Library |

⌥↑ ⌥↓ were checked against what they replace: nothing in the note editor bound them (macOS's paragraph moves never reached it), Code already had them for the same command, and the composer and the Learn tutor keep their own ⌥↑.

**The PDF reload.** After "changed on disk; reloading" a PDF never got its text model, so find, link hints and visual mode stopped working: the model starts once the first page is drawn (`start_model`, from the canvas), which waited for `timing.first_page` to be unset, and a reload kept the first opening's. `PdfPane::reload` now clears it ([pdf.md](pdf.md)).

**Verification.**
- Unit tests: `editor_core` (`a_shared_store_is_one_set_of_registers`); `code_model` (`reindent`: brackets, a range's depth, strings and comments, Python's colons and dedents, other languages untouched); the app's `vim_app` (options and marks round trip, line and column offsets, paths, the shell's filters, failures, closed input and timeout), `vim_mode::tests::prompt_history_recall`, `editor::line_ops` (tasks, moved lines, comments, list re-indenting), `code::history`, `learn::history`, `tools::commands` (the Artboard and Recently closed scopes), `keymap::display` (every board action with a key and every tool letter listed, PureRef keys read as gpui's), `drawing::field::vim_tests` (insert, Escape, `0dw`, `u`, a second Escape finishing, one-line fields insert-only), and `vim_layer::tests` (`the_third_pass_keys_are_scoped`, `the_canvases_own_keys_are_listed_and_never_bound`, and the leader in every view).
- `NOTOLIBRA_CHAT_TEST=vim` (`chat/check_vim_final.rs`, after the applets' steps; the command is under [Vim mode in editors](#vim-mode-in-editors)), through real key events, each step with its own note or file: `:%!sort`, `:r !echo hi`, `:!printf` in a list, `:s/a/b/gc` with `y` `n` `y`, `q:` with `k` ↵, Up in the `:` prompt, `:set tw=20` then `gqq`, `:r` a file, `mA` then `'A` from another note, `:e` a file, `"qyy` in a note put with `"qp` in Code; `gg=G` on a list, ⌃X⌃N's menu, `gj` on a wrapped line, a macro's replayed Enter continuing a list; ⌥⌘↵ and `Space e x`, ⌥↓ and `[e`, ⌘/ and `gcc`, `zc` `zo` `zM` `zR`; Reading view's `j` `G` `gg`; Code's `=2j` and ⌃− after `G`; the chat's `H` and `L`; `Space d U` and ↵; a PDF reloaded getting its text model (visual mode works); and on a Drawing a tapped Space opening the leader with its own keys, Space held while dragging panning, and its text field's normal mode. Pictures: `native-chat-window-vim-<shell-output|confirm|history-window|completion|recently-closed|canvas-leader>.png`.

## Chat from anywhere (November 3, 2026)

- **A picture of the page to the chat:** `Space a s` in Vim mode, ⌥⇧⌘L in regular mode (`browser::CapturePageToChat`): the page as it shows, whole, joins the chat's composer with the page as a chip, as Mark area's Add to chat does after a click (Macklin: "just add an image of the web browser to the chat with the capture tool (no need to use mouse)"). On a web PDF it asks for a marked area instead.
- **The Usage page:** ⌥⌘U in regular mode, `Space a U` in Vim mode (`chat::ShowUsage`), from anywhere in the window (November 5, 2026; T3 Code's ⌘U is Undo selection here). In the page, single letters as T3's: C, T, L for the measure, 1–4 for the period (T3's ⇧⌘1–4 would take macOS's screenshot keys), R to refresh, Esc to close.
- **Where Add to chat goes** (⌘L, ⇧⌘L on a page, `Space a a`, and every Add to chat button: `PaneWorkspace::add_to_chat_view`): the chat on screen; else any chat tab, brought up even from behind another tab (`open_tool`'s `first_of_kind`); else, with no chat open at all, a new chat as a tab in the pane already on the documents' right, and a split only when there is none (Macklin: "only if one doesn't exist split the pane, and also be intelligent about splitting like add to an existing right split pane instead"). Opening Chat from the ribbon or the launcher still docks it beside the documents.
- **Tutor mode:** ⌥⌘L in regular mode, `Space a t` in Vim mode (`chat::ToggleTutorMode`): while it's on, every Add to chat goes to a lesson's tutor instead ([learn.md → Tutor mode](learn.md#the-tutor-beside-the-lesson)).
- **`@` menu:** ↑↓ keep the highlighted row in view (the list's `ScrollHandle`).
- **Escape in a page's address bar** closes its suggestions; with none open it puts the page's address back if it was edited, else returns to the page, so it never traps you (Macklin was stuck there in passthrough; `leave_address_bar`).

## Workspaces on ⌘1–9

November 4, 2026 (Macklin: "workspaces's hotkeys i think aren't as prioritized as they ought to be, they should be a two-button super easy combo, similar to how on linux usually you have your workspace swap on <Super>+1 through 9 … tabs switching for example can be secondary (though still important)"). ⌘ is the Mac's Super, so:

- ⌘1–⌘8 show workspace N and ⌘9 the last, for the whole window (`workspace::Show1`…`ShowLast`). As ⌘ keys they reach the app from a page and the terminal too.
- ⌃1–⌃8 show tab N in the focused group and ⌃9 its last (`pane::ShowTab1`…`ShowLastTab`), as Zed and VS Code bind ⌃N. macOS's "Switch to Desktop N" (off by default, Keyboard Shortcuts → Mission Control) takes ⌃1–⌃9 first when turned on.
- ⌃⇧1–9 still send the tab to workspace N: ⇧⌘3, ⇧⌘4 and ⇧⌘5 are macOS's screenshot keys, so the i3 grammar's ⇧+Super+N can't be used.
- Unchanged: the palette's ⌘1–9 open result N (its context is deeper), ⌥⌘1–9 show chat N, ⌃⌥E ⌃⌥Q cycle workspaces, `Space t 1`–`9` in Vim mode.


## The control centre (November 10, 2026)

- ⌃⌘B in regular mode, `Space b` in Vim mode (`workspace::ToggleControlCentre`), from anywhere in the workspace: opens the ribbon's control centre beside the bell, or closes it (native/README.md → Ribbon → The control centre). B for bell, beside Zen mode's ⌃⌘Z and Edit layout's ⌃⌘L. Both keys were free; the registry's conflict tests pass with them.
- Inside it, in Vim mode, each toggle and row shows its letter and the letter acts: `t` Tutor mode, `z` Zen mode, `v` Vim mode, `d` Dark pages, `l` Edit layout, `m` the Minimized tabs list, `p` Pomodoro's pause, resume or start, `n` Next up (Schedule), `a` the Audio panel. `b` closes it, so `Space b` closes it from inside too: the panel's context (`ControlCentre`) is one of the Vim layer's own-key views (`vim_layer::table::OWN_KEY_VIEWS`), which leaves its letters to it and gives it no leader. Escape closes it in both modes. In regular mode the letters do nothing and none show.
